//! Reliable Windows deletion pipeline for Rika (Recycle Bin + permanent deletion).
//!
//! Handles real-world Windows edge cases that cause naive `trash::delete_all` or
//! `std::fs::remove_dir_all` calls to fail silently or opaquely:
//! - Recycle Bin quota exceeded / Recycle Bin disabled / USB / network / deep paths ->
//!   cleanly reported in [`DeleteResult::needs_permanent_confirm`] so UI can offer
//!   permanent deletion.
//! - `\\?\` and `\\?\UNC\` extended-length paths (>260 chars, trailing dots/spaces).
//! - `FILE_ATTRIBUTE_READONLY` stripping on nested files & directories (e.g. `.git/objects`).
//! - Safe removal of NTFS directory junctions, directory symlinks, and volume mount points
//!   via `IsReparseTagNameSurrogate` (`0x2000_0000`) WITHOUT ever recursing into link targets,
//!   while still recursing into non-surrogate cloud placeholder directories (OneDrive).
//! - Transient sharing/lock and `STATUS_DELETE_PENDING` (`ERROR_DIR_NOT_EMPTY`) retries with
//!   exponential backoff.
//! - Clear Russian diagnostics including exact locked filename and locking process names via
//!   Windows Restart Manager (`rstrtmgr.dll`, loaded dynamically at runtime).

use serde::Serialize;
use std::collections::HashSet;
#[cfg(any(not(target_os = "windows"), test))]
use std::path::Path;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeleteFailure {
    pub path: String,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DeleteResult {
    pub deleted: usize,
    pub failed: Vec<DeleteFailure>,
    pub needs_permanent_confirm: Vec<String>,
}

/// Retry delays for transient locks (antivirus scan, Windows Search Indexer,
/// Rika's own cancelling preview scan, or NTFS `STATUS_DELETE_PENDING`).
const RETRY_BACKOFF_MS: [u64; 3] = [60, 140, 260];

/// Upper bounds for diagnostic lock probing inside a directory when `IFileOperation`
/// reports a sharing violation on a folder without naming the specific child file.
const LOCK_PROBE_MAX_FILES: usize = 2_000;
const LOCK_PROBE_DEADLINE_MS: u64 = 150;

/// Returns `true` if `candidate` is identical to `ancestor` or a strict descendant of it
/// (case-insensitive on Windows, tolerant of `/` vs `\`, trailing slashes, and `\\?\` prefixes).
#[allow(dead_code)]
pub fn is_same_or_descendant(ancestor: &str, candidate: &str) -> bool {
    let anc = normalize_compare_key(ancestor);
    let cand = normalize_compare_key(candidate);
    if anc.is_empty() || cand.is_empty() {
        return false;
    }
    if cand == anc {
        return true;
    }
    if anc.ends_with('\\') {
        cand.starts_with(&anc)
    } else {
        cand.len() > anc.len()
            && cand.as_bytes()[anc.len()] == b'\\'
            && cand.starts_with(&anc)
    }
}

/// Returns `true` if `candidate` equals or lies inside ANY path in `targets`.
///
/// Designed for `main.rs` to check whether `DirWatchState.watched_path` or the process's
/// current working directory overlaps paths about to be deleted.
#[allow(dead_code)]
pub fn path_overlaps_targets(candidate: &str, targets: &[String]) -> bool {
    if candidate.trim().is_empty() {
        return false;
    }
    targets.iter().any(|t| is_same_or_descendant(t, candidate))
}

/// Moves `paths` to the Windows Recycle Bin with per-item outcome reporting.
///
/// Items that cannot be moved to the Recycle Bin (too large for Recycle Bin quota,
/// Recycle Bin disabled on the drive, USB/network share without Recycle Bin, or
/// paths too deep for Shell/`$Recycle.Bin`) are placed into
/// [`DeleteResult::needs_permanent_confirm`] instead of failing with a raw HRESULT.
pub fn delete_to_trash_checked(paths: &[String]) -> Result<DeleteResult, String> {
    if paths.is_empty() {
        return Ok(DeleteResult::default());
    }

    #[cfg(target_os = "windows")]
    {
        Ok(win_impl::delete_to_trash_checked_win(paths))
    }

    #[cfg(not(target_os = "windows"))]
    {
        Ok(non_win_impl::delete_to_trash_checked_unix(paths))
    }
}

/// Permanently deletes `paths` from disk (bypassing Recycle Bin).
///
/// Supports `\\?\` extended-length paths (>260 chars), clears `FILE_ATTRIBUTE_READONLY`
/// on nested files and directories, removes directory junctions/symlinks without touching
/// their targets, retries transient sharing/delete-pending errors, and reports exact
/// Russian diagnostics (with locking process names via Windows Restart Manager).
pub fn delete_permanently(paths: &[String]) -> Result<DeleteResult, String> {
    if paths.is_empty() {
        return Ok(DeleteResult::default());
    }

    #[cfg(target_os = "windows")]
    {
        Ok(win_impl::delete_permanently_win(paths))
    }

    #[cfg(not(target_os = "windows"))]
    {
        Ok(non_win_impl::delete_permanently_unix(paths))
    }
}

fn is_virtual_path(path: &str) -> bool {
    path.is_empty()
        || path == "__PC__"
        || path == "__TRASH__"
        || path.starts_with("__TRASH__::")
        || path == "__SETTINGS__"
        || path == "__GDRIVE__"
        || path.starts_with("__GDRIVE__/")
        || path == "__RICO_BG__"
}

fn normalize_compare_key(raw: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }
    let replaced = raw.replace('/', "\\");
    let stripped = if let Some(rest) = replaced.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = replaced.strip_prefix(r"\\?\unc\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = replaced.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        replaced
    };
    let lower = stripped.to_lowercase();
    let bytes = lower.as_bytes();
    if bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return format!("{lower}\\");
    }
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes[2] == b'\\'
        && lower[3..].chars().all(|c| c == '\\')
    {
        return lower[..3].to_string();
    }
    if lower.starts_with(r"\\") {
        let trimmed = lower.trim_end_matches('\\');
        return trimmed.to_string();
    }
    lower.trim_end_matches('\\').to_string()
}

/// Returns `true` for drive roots (`C:`, `C:\`, `\\?\C:\`) and UNC server/share roots
/// (`\\server`, `\\server\share`, `\\?\UNC\server\share`).
fn is_protected_root(raw: &str) -> bool {
    let norm = raw.replace('/', "\\");
    let s = if let Some(rest) = norm.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = norm.strip_prefix(r"\\?\unc\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = norm.strip_prefix(r"\\?\") {
        rest.to_string()
    } else if let Some(rest) = norm.strip_prefix(r"\\.\") {
        rest.to_string()
    } else {
        norm
    };

    if s.is_empty() {
        return false;
    }

    // Drive root: `X:` or `X:\` (with any number of trailing slashes)
    let bytes = s.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let tail = &s[2..];
        if tail.is_empty() || tail.chars().all(|c| c == '\\') {
            return true;
        }
    }

    // Pure slashes
    if s.chars().all(|c| c == '\\') {
        return true;
    }

    // UNC root: `\\server` or `\\server\share` (no deeper component)
    if let Some(unc_body) = s.strip_prefix(r"\\") {
        let parts: Vec<&str> = unc_body.split('\\').filter(|p| !p.is_empty()).collect();
        if parts.len() <= 2 {
            return true;
        }
    }

    false
}

fn ends_with_dot_component(raw: &str) -> bool {
    let trimmed = raw.trim_end_matches(['\\', '/']);
    let last = trimmed.rsplit(['\\', '/']).next().unwrap_or(trimmed);
    last == "." || last == ".."
}

fn short_display_name(path: &str) -> String {
    let clean = path
        .strip_prefix(r"\\?\UNC\")
        .map(|r| format!(r"\\{r}"))
        .or_else(|| path.strip_prefix(r"\\?\").map(String::from))
        .unwrap_or_else(|| path.to_string());
    let trimmed = clean.trim_end_matches(['\\', '/']);
    let base = trimmed.rsplit(['\\', '/']).next().unwrap_or(trimmed);
    if base.is_empty() {
        clean
    } else {
        base.to_string()
    }
}

/// Validates, deduplicates, and collapses redundant descendant entries (when an ancestor
/// directory is also included in the same batch).
fn prepare_targets(paths: &[String]) -> (Vec<String>, Vec<DeleteFailure>) {
    let mut failures = Vec::new();
    let mut accepted: Vec<(String, String)> = Vec::with_capacity(paths.len());
    let mut seen_keys: HashSet<String> = HashSet::with_capacity(paths.len());

    for raw in paths {
        if raw.is_empty() || raw.contains('\0') || is_virtual_path(raw) {
            failures.push(DeleteFailure {
                path: raw.clone(),
                code: "invalid_path".to_string(),
                message: if is_virtual_path(raw) && !raw.is_empty() {
                    "Виртуальный элемент нельзя удалить как локальный файл".to_string()
                } else {
                    "Некорректный путь к файлу или папке".to_string()
                },
            });
            continue;
        }

        if is_protected_root(raw) {
            failures.push(DeleteFailure {
                path: raw.clone(),
                code: "root_protected".to_string(),
                message: format!(
                    "Нельзя удалить корневой каталог «{}»",
                    raw.trim_end_matches(['\\', '/'])
                ),
            });
            continue;
        }

        if ends_with_dot_component(raw) {
            failures.push(DeleteFailure {
                path: raw.clone(),
                code: "invalid_path".to_string(),
                message: "Недопустимый путь, оканчивающийся на «.» или «..»".to_string(),
            });
            continue;
        }

        let key = normalize_compare_key(raw);
        if key.is_empty() {
            failures.push(DeleteFailure {
                path: raw.clone(),
                code: "invalid_path".to_string(),
                message: "Некорректный путь к файлу или папке".to_string(),
            });
            continue;
        }

        if !seen_keys.insert(key.clone()) {
            continue;
        }
        accepted.push((raw.clone(), key));
    }

    // Collapse redundant descendants if an ancestor directory is already in this batch
    // (e.g., user selected both `E:\Foo` and `E:\Foo\Bar` from recursive search results).
    let mut filtered = Vec::with_capacity(accepted.len());
    for (i, (raw, key)) in accepted.iter().enumerate() {
        let covered_by_ancestor = accepted.iter().enumerate().any(|(j, (_, other_key))| {
            if i == j || other_key.len() >= key.len() {
                return false;
            }
            if other_key.ends_with('\\') {
                key.starts_with(other_key.as_str())
            } else {
                key.as_bytes().get(other_key.len()) == Some(&b'\\')
                    && key.starts_with(other_key.as_str())
            }
        });
        if !covered_by_ancestor {
            filtered.push(raw.clone());
        }
    }

    (filtered, failures)
}

#[cfg(target_os = "windows")]
mod win_impl {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::OnceLock;
    use std::thread;
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, ERROR_BAD_NETPATH, ERROR_DEV_NOT_EXIST,
        ERROR_DIR_NOT_EMPTY, ERROR_FILE_NOT_FOUND, ERROR_FILENAME_EXCED_RANGE,
        ERROR_INVALID_PARAMETER, ERROR_LOCK_VIOLATION, ERROR_MORE_DATA, ERROR_NETNAME_DELETED,
        ERROR_PATH_NOT_FOUND, ERROR_SHARING_VIOLATION, ERROR_SUCCESS, ERROR_WRITE_PROTECT,
        FILETIME, GetLastError, HANDLE, HMODULE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, DELETE, DeleteFileW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL,
        FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
        FIND_FIRST_EX_LARGE_FETCH, FindClose, FindExInfoBasic, FindExSearchNameMatch,
        FindFirstFileExW, FindNextFileW, GetFileAttributesW, GetFullPathNameW,
        INVALID_FILE_ATTRIBUTES, OPEN_EXISTING, RemoveDirectoryW, SetFileAttributesW,
        WIN32_FIND_DATAW,
    };

    /// Official Win32 `IsReparseTagNameSurrogate(tag)` bit: true for symlinks,
    /// NTFS junctions (`IO_REPARSE_TAG_MOUNT_POINT`), volume mount points, and WSL symlinks;
    /// false for non-surrogate reparse points such as OneDrive cloud folders.
    const REPARSE_TAG_NAME_SURROGATE_BIT: u32 = 0x2000_0000;

    // Shell `IFileOperation` copy-engine HRESULT constants (verified from Win32 `sherrors.h`
    // and `windows-sys` `Win32::UI::Shell`).
    const COPYENGINE_E_USER_CANCELLED: u32 = 0x8027_0000;
    const COPYENGINE_E_CANCELLED: u32 = 0x8027_0001;
    const COPYENGINE_E_REQUIRES_ELEVATION: u32 = 0x8027_0002;
    const COPYENGINE_E_MANY_SRC_1_DEST: u32 = 0x8027_0005;
    const COPYENGINE_E_SRC_IS_RO_CD: u32 = 0x8027_0015;
    const COPYENGINE_E_SRC_IS_R_DVD: u32 = 0x8027_001A;
    const COPYENGINE_E_PATH_TOO_DEEP_SRC: u32 = 0x8027_001D;
    const COPYENGINE_E_PATH_TOO_DEEP_DEST: u32 = 0x8027_001E;
    const COPYENGINE_E_ROOT_DIR_SRC: u32 = 0x8027_001F;
    const COPYENGINE_E_ACCESS_DENIED_SRC: u32 = 0x8027_0021;
    const COPYENGINE_E_ACCESS_DENIED_DEST: u32 = 0x8027_0022;
    const COPYENGINE_E_PATH_NOT_FOUND_SRC: u32 = 0x8027_0023;
    const COPYENGINE_E_NET_DISCONNECT_SRC: u32 = 0x8027_0025;
    const COPYENGINE_E_NET_DISCONNECT_DEST: u32 = 0x8027_0026;
    const COPYENGINE_E_SHARING_VIOLATION_SRC: u32 = 0x8027_0027;
    const COPYENGINE_E_SHARING_VIOLATION_DEST: u32 = 0x8027_0028;
    const COPYENGINE_E_RECYCLE_UNKNOWN_ERROR: u32 = 0x8027_0035;
    const COPYENGINE_E_RECYCLE_FORCE_NUKE: u32 = 0x8027_0036;
    const COPYENGINE_E_RECYCLE_SIZE_TOO_BIG: u32 = 0x8027_0037;
    const COPYENGINE_E_RECYCLE_PATH_TOO_LONG: u32 = 0x8027_0038;
    const COPYENGINE_E_RECYCLE_BIN_NOT_FOUND: u32 = 0x8027_003A;
    const COPYENGINE_E_DIR_NOT_EMPTY: u32 = 0x8027_003D;
    const COPYENGINE_E_ACCESSDENIED_READONLY: u32 = 0x8027_003F;

    // Standard Win32-as-HRESULT codes (`HRESULT_FROM_WIN32(err)` = `0x8007_0000 | err`)
    const HR_E_ABORT: u32 = 0x8000_4004;
    const HR_ERROR_FILE_NOT_FOUND: u32 = 0x8007_0002;
    const HR_ERROR_PATH_NOT_FOUND: u32 = 0x8007_0003;
    const HR_E_ACCESSDENIED: u32 = 0x8007_0005;
    const HR_ERROR_WRITE_PROTECT: u32 = 0x8007_0013;
    const HR_ERROR_SHARING_VIOLATION: u32 = 0x8007_0020;
    const HR_ERROR_LOCK_VIOLATION: u32 = 0x8007_0021;
    const HR_ERROR_DIR_NOT_EMPTY: u32 = 0x8007_0091;
    const HR_ERROR_FILENAME_EXCED_RANGE: u32 = 0x8007_00CE;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum TrashHresultKind {
        NeedsPermanentConfirm,
        InUse,
        ReadOnlyBlocked,
        RequiresElevation,
        AccessDenied,
        NotFound,
        DirNotEmpty,
        NetworkDisconnected,
        WriteProtected,
        RootProtected,
        Other,
    }

    pub(super) fn classify_trash_hresult(hr: u32, still_exists_ext: bool) -> TrashHresultKind {
        match hr {
            COPYENGINE_E_RECYCLE_SIZE_TOO_BIG
            | COPYENGINE_E_RECYCLE_FORCE_NUKE
            | COPYENGINE_E_RECYCLE_PATH_TOO_LONG
            | COPYENGINE_E_RECYCLE_BIN_NOT_FOUND
            | COPYENGINE_E_PATH_TOO_DEEP_SRC
            | COPYENGINE_E_PATH_TOO_DEEP_DEST => TrashHresultKind::NeedsPermanentConfirm,

            // Under `FOF_NO_UI | FOF_ALLOWUNDO | FOF_WANTNUKEWARNING`, Windows suppresses the
            // "too big / delete permanently?" confirmation prompt and aborts the operation.
            HR_E_ABORT
            | COPYENGINE_E_USER_CANCELLED
            | COPYENGINE_E_CANCELLED
            | COPYENGINE_E_MANY_SRC_1_DEST
            | COPYENGINE_E_RECYCLE_UNKNOWN_ERROR
            | HR_ERROR_FILENAME_EXCED_RANGE => {
                if still_exists_ext {
                    TrashHresultKind::NeedsPermanentConfirm
                } else {
                    TrashHresultKind::NotFound
                }
            }

            // Shell `SHCreateItemFromParsingName` returns FILE/PATH_NOT_FOUND for >260-char paths
            // and filenames ending in spaces/dots; if Win32 `\\?\` sees the item on disk, Recycle
            // Bin cannot address it -> offer permanent delete via `\\?\`.
            HR_ERROR_FILE_NOT_FOUND | HR_ERROR_PATH_NOT_FOUND | COPYENGINE_E_PATH_NOT_FOUND_SRC => {
                if still_exists_ext {
                    TrashHresultKind::NeedsPermanentConfirm
                } else {
                    TrashHresultKind::NotFound
                }
            }

            COPYENGINE_E_SHARING_VIOLATION_SRC
            | COPYENGINE_E_SHARING_VIOLATION_DEST
            | HR_ERROR_SHARING_VIOLATION
            | HR_ERROR_LOCK_VIOLATION => TrashHresultKind::InUse,

            COPYENGINE_E_ACCESSDENIED_READONLY => TrashHresultKind::ReadOnlyBlocked,
            COPYENGINE_E_REQUIRES_ELEVATION => TrashHresultKind::RequiresElevation,

            COPYENGINE_E_ACCESS_DENIED_SRC
            | COPYENGINE_E_ACCESS_DENIED_DEST
            | HR_E_ACCESSDENIED => TrashHresultKind::AccessDenied,

            COPYENGINE_E_DIR_NOT_EMPTY | HR_ERROR_DIR_NOT_EMPTY => TrashHresultKind::DirNotEmpty,

            COPYENGINE_E_NET_DISCONNECT_SRC | COPYENGINE_E_NET_DISCONNECT_DEST => {
                TrashHresultKind::NetworkDisconnected
            }

            COPYENGINE_E_SRC_IS_RO_CD..=COPYENGINE_E_SRC_IS_R_DVD | HR_ERROR_WRITE_PROTECT => {
                TrashHresultKind::WriteProtected
            }

            COPYENGINE_E_ROOT_DIR_SRC => TrashHresultKind::RootProtected,
            _ => TrashHresultKind::Other,
        }
    }

    struct FindHandleGuard(HANDLE);

    impl Drop for FindHandleGuard {
        fn drop(&mut self) {
            if self.0 != INVALID_HANDLE_VALUE && !self.0.is_null() {
                unsafe {
                    FindClose(self.0);
                }
            }
        }
    }

    fn utf16_until_nul(buf: &[u16]) -> &[u16] {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        &buf[..len]
    }

    #[inline]
    fn is_dot_or_dotdot(name: &[u16]) -> bool {
        (name.len() == 1 && name[0] == b'.' as u16)
            || (name.len() == 2 && name[0] == b'.' as u16 && name[1] == b'.' as u16)
    }

    fn wide_to_display_string(wide_with_opt_nul: &[u16]) -> String {
        let slice = utf16_until_nul(wide_with_opt_nul);
        let s = String::from_utf16_lossy(slice);
        if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{rest}")
        } else if let Some(rest) = s.strip_prefix(r"\\?\") {
            rest.to_string()
        } else {
            s
        }
    }

    /// Lexically resolves `.` and `..` segments inside an absolute Windows path body
    /// (without calling `GetFullPathNameW`, which strips trailing spaces/dots and may
    /// reject paths > 260 chars).
    fn lexical_normalize_segments(body: &str) -> String {
        let mut stack: Vec<&str> = Vec::new();
        for seg in body.split('\\') {
            if seg.is_empty() || seg == "." {
                continue;
            }
            if seg == ".." {
                stack.pop();
            } else {
                stack.push(seg);
            }
        }
        stack.join("\\")
    }

    /// Converts any path into an extended-length (`\\?\` or `\\?\UNC\`) UTF-16 vector
    /// WITHOUT a trailing backslash and WITH a terminating NUL.
    ///
    /// Preserves verbatim paths, handles paths > 260 chars, and preserves trailing spaces/dots
    /// in filenames so otherwise "undeletable" Windows entries can be removed cleanly.
    pub(super) fn to_extended_wide_nul(raw: &str) -> Vec<u16> {
        if raw.starts_with(r"\\?\") || raw.starts_with(r"\\.\") {
            let trimmed = raw.trim_end_matches('\\');
            let kept = if trimmed.len() <= 6 && raw.len() > trimmed.len() {
                // Keep root slash if ever passed
                raw
            } else {
                trimmed
            };
            return OsStr::new(kept)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
        }

        let norm = raw.replace('/', "\\");
        let bytes = norm.as_bytes();

        // Already an absolute drive path (`X:\...`)
        if bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && bytes[2] == b'\\'
        {
            let drive_prefix = &norm[..2];
            let rest = &norm[3..];
            let needs_dot_norm = rest
                .split('\\')
                .any(|seg| seg.is_empty() || seg == "." || seg == "..");
            let clean_rest = if needs_dot_norm {
                lexical_normalize_segments(rest)
            } else {
                rest.trim_end_matches('\\').to_string()
            };
            let full = if clean_rest.is_empty() {
                format!(r"\\?\{drive_prefix}\")
            } else {
                format!(r"\\?\{drive_prefix}\{clean_rest}")
            };
            return OsStr::new(&full)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
        }

        // Already a UNC path (`\\server\share\...`)
        if let Some(unc) = norm.strip_prefix(r"\\") {
            let clean_unc = lexical_normalize_segments(unc);
            let full = format!(r"\\?\UNC\{clean_unc}");
            return OsStr::new(&full)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
        }

        // Relative or drive-relative path -> resolve via `GetFullPathNameW`
        let input_wide: Vec<u16> = OsStr::new(&norm)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut buf = vec![0u16; 512];
        let needed = unsafe {
            GetFullPathNameW(
                input_wide.as_ptr(),
                buf.len() as u32,
                buf.as_mut_ptr(),
                std::ptr::null_mut(),
            )
        } as usize;
        let resolved_str = if needed == 0 {
            norm
        } else if needed < buf.len() {
            String::from_utf16_lossy(&buf[..needed])
        } else {
            buf.resize(needed + 1, 0);
            let n2 = unsafe {
                GetFullPathNameW(
                    input_wide.as_ptr(),
                    buf.len() as u32,
                    buf.as_mut_ptr(),
                    std::ptr::null_mut(),
                )
            } as usize;
            if n2 > 0 && n2 < buf.len() {
                String::from_utf16_lossy(&buf[..n2])
            } else {
                norm
            }
        };

        let resolved_trim = resolved_str.trim_end_matches('\\');
        let full = if resolved_trim.starts_with(r"\\?\") || resolved_trim.starts_with(r"\\.\") {
            resolved_trim.to_string()
        } else if let Some(unc) = resolved_trim.strip_prefix(r"\\") {
            format!(r"\\?\UNC\{unc}")
        } else {
            format!(r"\\?\{resolved_trim}")
        };
        OsStr::new(&full)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    /// Converts a user path into the non-verbatim form preferred by `trash` / Shell APIs.
    fn to_shell_input_path(raw: &str) -> PathBuf {
        let s = if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{rest}")
        } else if let Some(rest) = raw.strip_prefix(r"\\?\unc\") {
            format!(r"\\{rest}")
        } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
            rest.to_string()
        } else {
            raw.replace('/', "\\")
        };
        PathBuf::from(s)
    }

    /// Queries attributes without following symlinks or junctions.
    fn get_attrs_no_follow(ext_wide_nul: &[u16]) -> Result<u32, u32> {
        let attrs = unsafe { GetFileAttributesW(ext_wide_nul.as_ptr()) };
        if attrs == INVALID_FILE_ATTRIBUTES {
            Err(unsafe { GetLastError() })
        } else {
            Ok(attrs)
        }
    }

    fn entry_exists_extended(ext_wide_nul: &[u16]) -> bool {
        unsafe { GetFileAttributesW(ext_wide_nul.as_ptr()) != INVALID_FILE_ATTRIBUTES }
    }

    /// Queries the reparse tag (`WIN32_FIND_DATAW.dwReserved0`) for a single path without
    /// following symlinks or junctions. Requires `ext_wide_nul` WITHOUT trailing backslash.
    fn query_reparse_tag(ext_wide_nul: &[u16]) -> Option<u32> {
        let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
        let handle = unsafe {
            FindFirstFileExW(
                ext_wide_nul.as_ptr(),
                FindExInfoBasic,
                &mut data as *mut WIN32_FIND_DATAW as *mut core::ffi::c_void,
                FindExSearchNameMatch,
                std::ptr::null(),
                0,
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let _guard = FindHandleGuard(handle);
        if (data.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            Some(data.dwReserved0)
        } else {
            None
        }
    }

    /// Returns `true` if the directory entry is a name-surrogate reparse point
    /// (NTFS junction, directory symlink, volume mount point, WSL symlink) and therefore
    /// MUST be removed directly with `RemoveDirectoryW` rather than recursed into.
    fn is_dir_link_no_follow(ext_wide_nul: &[u16], attrs: u32) -> bool {
        if (attrs & FILE_ATTRIBUTE_REPARSE_POINT) == 0 {
            return false;
        }
        // Fail-safe: if we cannot read the reparse tag, treat as a link so we NEVER recurse
        // into an unknown reparse target and destroy files outside the deleted directory.
        query_reparse_tag(ext_wide_nul)
            .map(|tag| (tag & REPARSE_TAG_NAME_SURROGATE_BIT) != 0)
            .unwrap_or(true)
    }

    /// Clears `FILE_ATTRIBUTE_READONLY` on a file, directory, or reparse point (does not follow links).
    fn clear_readonly_if_needed(ext_wide_nul: &[u16], known_attrs: Option<u32>) {
        let attrs = match known_attrs {
            Some(a) => a,
            None => match get_attrs_no_follow(ext_wide_nul) {
                Ok(a) => a,
                Err(_) => return,
            },
        };
        if (attrs & FILE_ATTRIBUTE_READONLY) != 0 {
            let cleared = attrs & !FILE_ATTRIBUTE_READONLY;
            let next = if cleared == 0 {
                FILE_ATTRIBUTE_NORMAL
            } else {
                cleared
            };
            unsafe {
                let _ = SetFileAttributesW(ext_wide_nul.as_ptr(), next);
            }
        }
    }

    fn force_clear_readonly(ext_wide_nul: &[u16]) {
        match get_attrs_no_follow(ext_wide_nul) {
            Ok(attrs) if (attrs & FILE_ATTRIBUTE_READONLY) != 0 => {
                let cleared = attrs & !FILE_ATTRIBUTE_READONLY;
                let next = if cleared == 0 {
                    FILE_ATTRIBUTE_NORMAL
                } else {
                    cleared
                };
                unsafe {
                    let _ = SetFileAttributesW(ext_wide_nul.as_ptr(), next);
                }
            }
            _ => {}
        }
    }

    /// Recursively strips `FILE_ATTRIBUTE_READONLY` without ever following junctions/symlinks.
    /// Used when `IFileOperation` reports `COPYENGINE_E_ACCESSDENIED_READONLY`.
    fn strip_readonly_tree_safe(root_ext_nul: &[u16]) {
        let Ok(attrs) = get_attrs_no_follow(root_ext_nul) else {
            return;
        };
        clear_readonly_if_needed(root_ext_nul, Some(attrs));
        if (attrs & FILE_ATTRIBUTE_DIRECTORY) == 0 || is_dir_link_no_follow(root_ext_nul, attrs) {
            return;
        }

        let root_no_nul = utf16_until_nul(root_ext_nul).to_vec();
        let mut stack = vec![root_no_nul];
        while let Some(dir_no_nul) = stack.pop() {
            let mut pattern = Vec::with_capacity(dir_no_nul.len() + 3);
            pattern.extend_from_slice(&dir_no_nul);
            pattern.push(b'\\' as u16);
            pattern.push(b'*' as u16);
            pattern.push(0);

            let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
            let handle = find_first_dir_entry(&pattern, &mut data);
            if handle == INVALID_HANDLE_VALUE {
                continue;
            }
            let _guard = FindHandleGuard(handle);

            loop {
                let name = utf16_until_nul(&data.cFileName);
                if !name.is_empty() && !is_dot_or_dotdot(name) {
                    let c_attrs = data.dwFileAttributes;
                    let is_dir = (c_attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;
                    let is_reparse = (c_attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0;
                    let is_surrogate =
                        is_reparse && (data.dwReserved0 & REPARSE_TAG_NAME_SURROGATE_BIT) != 0;

                    let mut child_nul = Vec::with_capacity(dir_no_nul.len() + 2 + name.len());
                    child_nul.extend_from_slice(&dir_no_nul);
                    child_nul.push(b'\\' as u16);
                    child_nul.extend_from_slice(name);
                    child_nul.push(0);

                    if (c_attrs & FILE_ATTRIBUTE_READONLY) != 0 {
                        clear_readonly_if_needed(&child_nul, Some(c_attrs));
                    }
                    if is_dir && !is_surrogate {
                        child_nul.pop(); // strip NUL for stack
                        stack.push(child_nul);
                    }
                }
                if unsafe { FindNextFileW(handle, &mut data) } == 0 {
                    break;
                }
            }
        }
    }

    fn find_first_dir_entry(pattern_nul: &[u16], data: &mut WIN32_FIND_DATAW) -> HANDLE {
        let mut handle = unsafe {
            FindFirstFileExW(
                pattern_nul.as_ptr(),
                FindExInfoBasic,
                data as *mut WIN32_FIND_DATAW as *mut core::ffi::c_void,
                FindExSearchNameMatch,
                std::ptr::null(),
                FIND_FIRST_EX_LARGE_FETCH,
            )
        };
        if handle == INVALID_HANDLE_VALUE && unsafe { GetLastError() } == ERROR_INVALID_PARAMETER {
            handle = unsafe {
                FindFirstFileExW(
                    pattern_nul.as_ptr(),
                    FindExInfoBasic,
                    data as *mut WIN32_FIND_DATAW as *mut core::ffi::c_void,
                    FindExSearchNameMatch,
                    std::ptr::null(),
                    0,
                )
            };
        }
        handle
    }

    // -------------------------------------------------------------------------
    // Dynamic Windows Restart Manager (`rstrtmgr.dll`) for locking process info
    // -------------------------------------------------------------------------

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryW(lp_lib_file_name: *const u16) -> HMODULE;
        fn GetProcAddress(h_module: HMODULE, lp_proc_name: *const u8) -> *const core::ffi::c_void;
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct RmUniqueProcess {
        dw_process_id: u32,
        process_start_time: FILETIME,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct RmProcessInfo {
        process: RmUniqueProcess,
        str_app_name: [u16; 256],
        str_service_short_name: [u16; 64],
        application_type: i32,
        app_status: u32,
        ts_session_id: u32,
        b_restartable: i32,
    }

    impl Default for RmProcessInfo {
        fn default() -> Self {
            unsafe { core::mem::zeroed() }
        }
    }

    type FnRmStartSession = unsafe extern "system" fn(*mut u32, u32, *mut u16) -> u32;
    type FnRmRegisterResources = unsafe extern "system" fn(
        u32,
        u32,
        *const *const u16,
        u32,
        *const core::ffi::c_void,
        u32,
        *const *const u16,
    ) -> u32;
    type FnRmGetList =
        unsafe extern "system" fn(u32, *mut u32, *mut u32, *mut RmProcessInfo, *mut u32) -> u32;
    type FnRmEndSession = unsafe extern "system" fn(u32) -> u32;

    struct RestartManagerApi {
        start_session: FnRmStartSession,
        register_resources: FnRmRegisterResources,
        get_list: FnRmGetList,
        end_session: FnRmEndSession,
    }

    // Function pointers from a permanently loaded system DLL are thread-safe to share.
    unsafe impl Send for RestartManagerApi {}
    unsafe impl Sync for RestartManagerApi {}

    static RM_API: OnceLock<Option<RestartManagerApi>> = OnceLock::new();

    fn load_restart_manager() -> Option<&'static RestartManagerApi> {
        RM_API
            .get_or_init(|| unsafe {
                let dll_w: Vec<u16> = OsStr::new("rstrtmgr.dll")
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();
                let hmod = LoadLibraryW(dll_w.as_ptr());
                if hmod.is_null() {
                    return None;
                }
                let p_start = GetProcAddress(hmod, b"RmStartSession\0".as_ptr());
                let p_reg = GetProcAddress(hmod, b"RmRegisterResources\0".as_ptr());
                let p_list = GetProcAddress(hmod, b"RmGetList\0".as_ptr());
                let p_end = GetProcAddress(hmod, b"RmEndSession\0".as_ptr());
                if p_start.is_null() || p_reg.is_null() || p_list.is_null() || p_end.is_null() {
                    return None;
                }
                Some(RestartManagerApi {
                    start_session: core::mem::transmute::<*const core::ffi::c_void, FnRmStartSession>(p_start),
                    register_resources: core::mem::transmute::<*const core::ffi::c_void, FnRmRegisterResources>(p_reg),
                    get_list: core::mem::transmute::<*const core::ffi::c_void, FnRmGetList>(p_list),
                    end_session: core::mem::transmute::<*const core::ffi::c_void, FnRmEndSession>(p_end),
                })
            })
            .as_ref()
    }

    struct RmSessionGuard {
        api: &'static RestartManagerApi,
        handle: u32,
    }

    impl Drop for RmSessionGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = (self.api.end_session)(self.handle);
            }
        }
    }

    /// Queries Windows Restart Manager for processes currently holding an open handle
    /// to `file_path`. Returns formatted strings like `"Code.exe (PID 4120)"` (up to 4).
    pub(super) fn find_locking_processes(file_path: &str) -> Vec<String> {
        let Some(api) = load_restart_manager() else {
            return Vec::new();
        };

        // Restart Manager prefers normal Win32 paths over `\\?\` when < MAX_PATH.
        let clean_path = if let Some(rest) = file_path.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{rest}")
        } else if let Some(rest) = file_path.strip_prefix(r"\\?\") {
            rest.to_string()
        } else {
            file_path.to_string()
        };

        let mut session: u32 = 0;
        let mut session_key = [0u16; 64];
        let rc = unsafe { (api.start_session)(&mut session, 0, session_key.as_mut_ptr()) };
        if rc != ERROR_SUCCESS {
            return Vec::new();
        }
        let _guard = RmSessionGuard {
            api,
            handle: session,
        };

        let wide_path: Vec<u16> = OsStr::new(&clean_path)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let file_ptrs = [wide_path.as_ptr()];
        let rc_reg = unsafe {
            (api.register_resources)(
                session,
                1,
                file_ptrs.as_ptr(),
                0,
                std::ptr::null(),
                0,
                std::ptr::null(),
            )
        };
        if rc_reg != ERROR_SUCCESS {
            return Vec::new();
        }

        for _ in 0..2 {
            let mut needed: u32 = 0;
            let mut count: u32 = 0;
            let mut reboot_reasons: u32 = 0;
            let rc_probe = unsafe {
                (api.get_list)(
                    session,
                    &mut needed,
                    &mut count,
                    std::ptr::null_mut(),
                    &mut reboot_reasons,
                )
            };
            if rc_probe == ERROR_SUCCESS {
                return Vec::new();
            }
            if rc_probe != ERROR_MORE_DATA || needed == 0 {
                return Vec::new();
            }

            let alloc_len = (needed as usize).min(32);
            let mut infos = vec![RmProcessInfo::default(); alloc_len];
            count = alloc_len as u32;
            let rc_fill = unsafe {
                (api.get_list)(
                    session,
                    &mut needed,
                    &mut count,
                    infos.as_mut_ptr(),
                    &mut reboot_reasons,
                )
            };
            if rc_fill == ERROR_MORE_DATA {
                continue;
            }
            if rc_fill != ERROR_SUCCESS {
                return Vec::new();
            }

            let mut out = Vec::new();
            let mut seen = HashSet::new();
            for info in infos.iter().take(count as usize) {
                let app_name = String::from_utf16_lossy(utf16_until_nul(&info.str_app_name))
                    .trim()
                    .to_string();
                let svc_name =
                    String::from_utf16_lossy(utf16_until_nul(&info.str_service_short_name))
                        .trim()
                        .to_string();
                let label = if !app_name.is_empty() {
                    app_name
                } else if !svc_name.is_empty() {
                    svc_name
                } else {
                    "Процесс Windows".to_string()
                };
                let pid = info.process.dw_process_id;
                let entry = format!("{label} (PID {pid})");
                if seen.insert(entry.clone()) {
                    out.push(entry);
                    if out.len() >= 4 {
                        break;
                    }
                }
            }
            return out;
        }
        Vec::new()
    }

    /// Performs a fast, read-only, bounded scan inside a directory to locate a file currently
    /// held open with a sharing conflict (without following junctions/symlinks).
    fn probe_locked_file_in_dir(root_ext_nul: &[u16]) -> Option<(String, Vec<String>)> {
        let deadline = Instant::now() + Duration::from_millis(LOCK_PROBE_DEADLINE_MS);
        let mut checked = 0usize;
        let mut stack = vec![utf16_until_nul(root_ext_nul).to_vec()];

        while let Some(dir_no_nul) = stack.pop() {
            if checked >= LOCK_PROBE_MAX_FILES || Instant::now() >= deadline {
                break;
            }
            let mut pattern = Vec::with_capacity(dir_no_nul.len() + 3);
            pattern.extend_from_slice(&dir_no_nul);
            pattern.push(b'\\' as u16);
            pattern.push(b'*' as u16);
            pattern.push(0);

            let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
            let handle = find_first_dir_entry(&pattern, &mut data);
            if handle == INVALID_HANDLE_VALUE {
                continue;
            }
            let _guard = FindHandleGuard(handle);

            loop {
                if checked >= LOCK_PROBE_MAX_FILES || Instant::now() >= deadline {
                    break;
                }
                let name = utf16_until_nul(&data.cFileName);
                if !name.is_empty() && !is_dot_or_dotdot(name) {
                    let c_attrs = data.dwFileAttributes;
                    let is_dir = (c_attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;
                    let is_reparse = (c_attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0;
                    let is_surrogate =
                        is_reparse && (data.dwReserved0 & REPARSE_TAG_NAME_SURROGATE_BIT) != 0;

                    let mut child_nul = Vec::with_capacity(dir_no_nul.len() + 2 + name.len());
                    child_nul.extend_from_slice(&dir_no_nul);
                    child_nul.push(b'\\' as u16);
                    child_nul.extend_from_slice(name);
                    child_nul.push(0);

                    if is_dir {
                        if !is_surrogate {
                            child_nul.pop();
                            stack.push(child_nul);
                        }
                    } else {
                        checked += 1;
                        // Probe non-destructively: asking for DELETE with share=0 fails with
                        // ERROR_SHARING_VIOLATION if any handle prevents deletion, and leaves
                        // timestamps/contents completely untouched if it succeeds.
                        let h = unsafe {
                            CreateFileW(
                                child_nul.as_ptr(),
                                DELETE,
                                0,
                                std::ptr::null(),
                                OPEN_EXISTING,
                                FILE_FLAG_OPEN_REPARSE_POINT,
                                std::ptr::null_mut(),
                            )
                        };
                        if h != INVALID_HANDLE_VALUE {
                            unsafe {
                                CloseHandle(h);
                            }
                        } else {
                            let err = unsafe { GetLastError() };
                            if err == ERROR_SHARING_VIOLATION || err == ERROR_LOCK_VIOLATION {
                                let display = wide_to_display_string(&child_nul);
                                let procs = find_locking_processes(&display);
                                return Some((display, procs));
                            }
                        }
                    }
                }
                if unsafe { FindNextFileW(handle, &mut data) } == 0 {
                    break;
                }
            }
        }
        None
    }

    fn is_process_cwd_inside(target_path: &str) -> bool {
        std::env::current_dir()
            .ok()
            .map(|cwd| is_same_or_descendant(target_path, &cwd.to_string_lossy()))
            .unwrap_or(false)
    }

    fn format_in_use_message(
        top_path: &str,
        locked_path: Option<&str>,
        locked_is_dir: bool,
        procs: &[String],
    ) -> String {
        let top_name = short_display_name(top_path);
        let proc_suffix = if procs.is_empty() {
            String::new()
        } else {
            format!(": {}", procs.join(", "))
        };

        if let Some(lp) = locked_path {
            let same = normalize_compare_key(lp) == normalize_compare_key(top_path);
            let child_name = short_display_name(lp);
            if locked_is_dir {
                if is_process_cwd_inside(lp) {
                    return format!(
                        "Папка «{child_name}» используется текущим процессом как рабочая директория."
                    );
                }
                return if same {
                    format!(
                        "Папка «{top_name}» открыта в другой программе или терминале. Закройте её и повторите попытку."
                    )
                } else {
                    format!(
                        "Подпапка «{child_name}» внутри «{top_name}» открыта в другой программе или терминале. Закройте её и повторите попытку."
                    )
                };
            }
            if !procs.is_empty() {
                return if same {
                    format!(
                        "Файл «{top_name}» занят процессом{proc_suffix}. Закройте программу и повторите попытку."
                    )
                } else {
                    format!(
                        "Файл «{child_name}» в «{top_name}» занят процессом{proc_suffix}. Закройте программу и повторите попытку."
                    )
                };
            }
            return if same {
                format!(
                    "Файл «{top_name}» используется другой программой. Закройте её и повторите попытку."
                )
            } else {
                format!(
                    "Файл «{child_name}» в «{top_name}» используется другой программой. Закройте её и повторите попытку."
                )
            };
        }

        if is_process_cwd_inside(top_path) {
            return format!(
                "Папка «{top_name}» используется текущим процессом как рабочая директория."
            );
        }

        if !procs.is_empty() {
            format!(
                "Элемент «{top_name}» занят процессом{proc_suffix}. Закройте программу и повторите попытку."
            )
        } else {
            format!(
                "Папка или файл «{top_name}» используется другой программой или терминалом. Закройте её и повторите попытку."
            )
        }
    }

    // -------------------------------------------------------------------------
    // Permanent Win32 deletion (`delete_permanently`)
    // -------------------------------------------------------------------------

    #[derive(Debug)]
    struct WinDeleteError {
        os_code: u32,
        failing_path: String,
        is_dir: bool,
    }

    fn is_retryable_file_error(code: u32) -> bool {
        matches!(
            code,
            ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION | ERROR_ACCESS_DENIED
        )
    }

    fn is_retryable_dir_error(code: u32) -> bool {
        // `ERROR_DIR_NOT_EMPTY` happens transiently on NTFS when a just-deleted child
        // is still in `STATUS_DELETE_PENDING` while AV / SearchIndexer closes its handle.
        matches!(
            code,
            ERROR_SHARING_VIOLATION
                | ERROR_LOCK_VIOLATION
                | ERROR_ACCESS_DENIED
                | ERROR_DIR_NOT_EMPTY
        )
    }

    fn delete_file_with_retry(
        ext_wide_nul: &[u16],
        known_attrs: Option<u32>,
    ) -> Result<(), WinDeleteError> {
        clear_readonly_if_needed(ext_wide_nul, known_attrs);

        for attempt in 0..=RETRY_BACKOFF_MS.len() {
            if unsafe { DeleteFileW(ext_wide_nul.as_ptr()) } != 0 {
                return Ok(());
            }
            let err = unsafe { GetLastError() };
            if err == ERROR_FILE_NOT_FOUND || err == ERROR_PATH_NOT_FOUND {
                return Ok(());
            }
            if err == ERROR_ACCESS_DENIED {
                force_clear_readonly(ext_wide_nul);
                if unsafe { DeleteFileW(ext_wide_nul.as_ptr()) } != 0 {
                    return Ok(());
                }
            }
            let final_err = unsafe { GetLastError() };
            if final_err == ERROR_FILE_NOT_FOUND || final_err == ERROR_PATH_NOT_FOUND {
                return Ok(());
            }
            if attempt < RETRY_BACKOFF_MS.len() && is_retryable_file_error(final_err) {
                thread::sleep(Duration::from_millis(RETRY_BACKOFF_MS[attempt]));
                continue;
            }
            return Err(WinDeleteError {
                os_code: final_err,
                failing_path: wide_to_display_string(ext_wide_nul),
                is_dir: false,
            });
        }

        Err(WinDeleteError {
            os_code: ERROR_ACCESS_DENIED,
            failing_path: wide_to_display_string(ext_wide_nul),
            is_dir: false,
        })
    }

    fn remove_dir_with_retry(
        ext_wide_nul: &[u16],
        known_attrs: Option<u32>,
    ) -> Result<(), WinDeleteError> {
        clear_readonly_if_needed(ext_wide_nul, known_attrs);

        for attempt in 0..=RETRY_BACKOFF_MS.len() {
            if unsafe { RemoveDirectoryW(ext_wide_nul.as_ptr()) } != 0 {
                return Ok(());
            }
            let err = unsafe { GetLastError() };
            if err == ERROR_FILE_NOT_FOUND || err == ERROR_PATH_NOT_FOUND {
                return Ok(());
            }
            if err == ERROR_ACCESS_DENIED {
                force_clear_readonly(ext_wide_nul);
                if unsafe { RemoveDirectoryW(ext_wide_nul.as_ptr()) } != 0 {
                    return Ok(());
                }
            }
            let final_err = unsafe { GetLastError() };
            if final_err == ERROR_FILE_NOT_FOUND || final_err == ERROR_PATH_NOT_FOUND {
                return Ok(());
            }
            if attempt < RETRY_BACKOFF_MS.len() && is_retryable_dir_error(final_err) {
                thread::sleep(Duration::from_millis(RETRY_BACKOFF_MS[attempt]));
                continue;
            }
            return Err(WinDeleteError {
                os_code: final_err,
                failing_path: wide_to_display_string(ext_wide_nul),
                is_dir: true,
            });
        }

        Err(WinDeleteError {
            os_code: ERROR_ACCESS_DENIED,
            failing_path: wide_to_display_string(ext_wide_nul),
            is_dir: true,
        })
    }

    struct DirFrame {
        path_no_nul: Vec<u16>,
        attrs: u32,
        visited: bool,
    }

    /// Iterative post-order Win32 recursive delete using `\\?\` paths:
    /// - Zero recursion stack overflow on deeply nested trees.
    /// - Closes each `FindFirstFileExW` handle BEFORE descending or deleting children.
    /// - Strips `FILE_ATTRIBUTE_READONLY` on files, folders, and links.
    /// - Removes NTFS junctions, directory symlinks, and volume mount points directly via
    ///   `RemoveDirectoryW` without EVER entering their targets.
    fn delete_dir_tree_win32(root_ext_nul: &[u16], root_attrs: u32) -> Result<(), WinDeleteError> {
        let mut stack = vec![DirFrame {
            path_no_nul: utf16_until_nul(root_ext_nul).to_vec(),
            attrs: root_attrs,
            visited: false,
        }];

        while let Some(frame) = stack.pop() {
            if frame.visited {
                let mut dir_nul = Vec::with_capacity(frame.path_no_nul.len() + 1);
                dir_nul.extend_from_slice(&frame.path_no_nul);
                dir_nul.push(0);
                remove_dir_with_retry(&dir_nul, Some(frame.attrs))?;
                continue;
            }

            let mut dir_nul = Vec::with_capacity(frame.path_no_nul.len() + 1);
            dir_nul.extend_from_slice(&frame.path_no_nul);
            dir_nul.push(0);
            if (frame.attrs & FILE_ATTRIBUTE_READONLY) != 0 {
                clear_readonly_if_needed(&dir_nul, Some(frame.attrs));
            }

            let mut files: Vec<(Vec<u16>, u32)> = Vec::new();
            let mut dir_links: Vec<(Vec<u16>, u32)> = Vec::new();
            let mut subdirs: Vec<(Vec<u16>, u32)> = Vec::new();

            // Enumerate immediate children in a tight scope so `FindClose` runs BEFORE
            // any child deletion or descent.
            {
                let mut pattern = Vec::with_capacity(frame.path_no_nul.len() + 3);
                pattern.extend_from_slice(&frame.path_no_nul);
                pattern.push(b'\\' as u16);
                pattern.push(b'*' as u16);
                pattern.push(0);

                let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
                let handle = find_first_dir_entry(&pattern, &mut data);
                if handle == INVALID_HANDLE_VALUE {
                    let err = unsafe { GetLastError() };
                    if err != ERROR_FILE_NOT_FOUND && err != ERROR_PATH_NOT_FOUND {
                        return Err(WinDeleteError {
                            os_code: err,
                            failing_path: wide_to_display_string(&dir_nul),
                            is_dir: true,
                        });
                    }
                } else {
                    let _guard = FindHandleGuard(handle);
                    loop {
                        let name = utf16_until_nul(&data.cFileName);
                        if !name.is_empty() && !is_dot_or_dotdot(name) {
                            let c_attrs = data.dwFileAttributes;
                            let is_dir = (c_attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;
                            let is_reparse = (c_attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0;
                            let is_surrogate = is_reparse
                                && (data.dwReserved0 & REPARSE_TAG_NAME_SURROGATE_BIT) != 0;

                            let mut child = Vec::with_capacity(frame.path_no_nul.len() + 2 + name.len());
                            child.extend_from_slice(&frame.path_no_nul);
                            child.push(b'\\' as u16);
                            child.extend_from_slice(name);

                            if is_dir {
                                if is_surrogate {
                                    child.push(0);
                                    dir_links.push((child, c_attrs));
                                } else {
                                    subdirs.push((child, c_attrs));
                                }
                            } else {
                                child.push(0);
                                files.push((child, c_attrs));
                            }
                        }
                        if unsafe { FindNextFileW(handle, &mut data) } == 0 {
                            break;
                        }
                    }
                }
            }

            // Re-push this directory to be removed once all children are deleted.
            stack.push(DirFrame {
                path_no_nul: frame.path_no_nul,
                attrs: frame.attrs,
                visited: true,
            });

            // Delete immediate files and file symlinks.
            for (file_nul, f_attrs) in files {
                delete_file_with_retry(&file_nul, Some(f_attrs))?;
            }

            // Remove immediate directory junctions / directory symlinks WITHOUT recursing.
            for (link_nul, l_attrs) in dir_links {
                remove_dir_with_retry(&link_nul, Some(l_attrs))?;
            }

            // Schedule real subdirectories for traversal.
            for (sub_no_nul, s_attrs) in subdirs {
                stack.push(DirFrame {
                    path_no_nul: sub_no_nul,
                    attrs: s_attrs,
                    visited: false,
                });
            }
        }

        Ok(())
    }

    fn map_win_delete_error(top_path: &str, err: WinDeleteError) -> DeleteFailure {
        let top_name = short_display_name(top_path);
        let fail_name = short_display_name(&err.failing_path);
        let same = normalize_compare_key(&err.failing_path) == normalize_compare_key(top_path);

        match err.os_code {
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => DeleteFailure {
                path: top_path.to_string(),
                code: "not_found".to_string(),
                message: format!("Файл или папка «{top_name}» не найдены"),
            },
            ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION => {
                let procs = if err.is_dir {
                    Vec::new()
                } else {
                    find_locking_processes(&err.failing_path)
                };
                DeleteFailure {
                    path: top_path.to_string(),
                    code: "in_use".to_string(),
                    message: format_in_use_message(
                        top_path,
                        Some(&err.failing_path),
                        err.is_dir,
                        &procs,
                    ),
                }
            }
            ERROR_ACCESS_DENIED => {
                // On Windows, `ERROR_ACCESS_DENIED` can also occur when a file is held open
                // (e.g., mapped executable/DLL or delete-pending). Check Restart Manager first.
                let procs = if err.is_dir {
                    Vec::new()
                } else {
                    find_locking_processes(&err.failing_path)
                };
                if !procs.is_empty() {
                    return DeleteFailure {
                        path: top_path.to_string(),
                        code: "in_use".to_string(),
                        message: format_in_use_message(
                            top_path,
                            Some(&err.failing_path),
                            false,
                            &procs,
                        ),
                    };
                }
                let msg = if same {
                    format!(
                        "Нет прав на удаление «{top_name}» (возможно, требуются права администратора или файл защищён системой)"
                    )
                } else {
                    format!(
                        "Нет прав на удаление «{fail_name}» внутри «{top_name}» (возможно, требуются права администратора)"
                    )
                };
                DeleteFailure {
                    path: top_path.to_string(),
                    code: "access_denied".to_string(),
                    message: msg,
                }
            }
            ERROR_DIR_NOT_EMPTY => DeleteFailure {
                path: top_path.to_string(),
                code: "dir_not_empty".to_string(),
                message: if same {
                    format!(
                        "Папка «{top_name}» не освободилась — возможно, файл внутри занят другой программой"
                    )
                } else {
                    format!(
                        "Подпапка «{fail_name}» в «{top_name}» не освободилась — возможно, файл внутри занят другой программой"
                    )
                },
            },
            ERROR_FILENAME_EXCED_RANGE => DeleteFailure {
                path: top_path.to_string(),
                code: "path_too_long".to_string(),
                message: format!("Слишком длинный путь внутри «{top_name}»"),
            },
            ERROR_WRITE_PROTECT => DeleteFailure {
                path: top_path.to_string(),
                code: "write_protected".to_string(),
                message: format!("Диск с «{top_name}» защищён от записи"),
            },
            ERROR_BAD_NETPATH | ERROR_DEV_NOT_EXIST | ERROR_NETNAME_DELETED => DeleteFailure {
                path: top_path.to_string(),
                code: "network_disconnected".to_string(),
                message: format!("Сетевой ресурс для «{top_name}» недоступен"),
            },
            other => {
                let io_err = std::io::Error::from_raw_os_error(other as i32);
                DeleteFailure {
                    path: top_path.to_string(),
                    code: "io_error".to_string(),
                    message: if same {
                        format!("Не удалось удалить «{top_name}» (код {other}): {io_err}")
                    } else {
                        format!(
                            "Не удалось удалить «{fail_name}» в «{top_name}» (код {other}): {io_err}"
                        )
                    },
                }
            }
        }
    }

    pub(super) fn delete_permanently_win(paths: &[String]) -> DeleteResult {
        let (targets, mut failures) = prepare_targets(paths);
        let mut deleted = 0usize;

        for orig_path in targets {
            let ext_wide = to_extended_wide_nul(&orig_path);
            let attrs = match get_attrs_no_follow(&ext_wide) {
                Ok(a) => a,
                Err(os_code) => {
                    failures.push(map_win_delete_error(
                        &orig_path,
                        WinDeleteError {
                            os_code,
                            failing_path: orig_path.clone(),
                            is_dir: false,
                        },
                    ));
                    continue;
                }
            };

            let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;
            let op_res = if is_dir {
                if is_dir_link_no_follow(&ext_wide, attrs) {
                    // Top-level junction / directory symlink: remove ONLY the link!
                    remove_dir_with_retry(&ext_wide, Some(attrs))
                } else {
                    delete_dir_tree_win32(&ext_wide, attrs)
                }
            } else {
                delete_file_with_retry(&ext_wide, Some(attrs))
            };

            match op_res {
                Ok(()) => deleted += 1,
                Err(err) => failures.push(map_win_delete_error(&orig_path, err)),
            }
        }

        DeleteResult {
            deleted,
            failed: failures,
            needs_permanent_confirm: Vec::new(),
        }
    }

    // -------------------------------------------------------------------------
    // Recycle Bin deletion (`delete_to_trash_checked`)
    // -------------------------------------------------------------------------

    /// Runs a `trash` closure on a dedicated short-lived thread so `trash`'s TLS
    /// `CoInitializeEx(COINIT_APARTMENTTHREADED)` never panics with `RPC_E_CHANGED_MODE`
    /// when called from an MTA thread, and cleanly runs `CoUninitialize` on thread exit.
    fn run_trash_in_clean_sta<T, F>(f: F) -> Result<T, trash::Error>
    where
        T: Send + 'static,
        F: FnOnce() -> Result<T, trash::Error> + Send + 'static,
    {
        match thread::spawn(f).join() {
            Ok(res) => res,
            Err(_) => Err(trash::Error::Unknown {
                description: "Внутренний сбой потока Корзины Windows".to_string(),
            }),
        }
    }

    /// Extracts an inner file path embedded in `trash-rs` Windows error messages of the form
    /// `"windows error: C:\path\to\file: <reason> (0x80270027)"`.
    fn extract_path_from_trash_desc(desc: &str) -> Option<String> {
        let rest = desc.strip_prefix("windows error: ")?;
        // Find the last `: ` before the `(0x...)` suffix
        let before_hex = rest.rsplit_once(" (0x")?.0;
        let (candidate, _) = before_hex.rsplit_once(": ")?;
        let trimmed = candidate.trim();
        if trimmed.len() >= 3
            && ((trimmed.as_bytes()[1] == b':' && trimmed.as_bytes()[2] == b'\\')
                || trimmed.starts_with(r"\\"))
        {
            Some(trimmed.to_string())
        } else {
            None
        }
    }

    enum SingleTrashOutcome {
        Deleted,
        NeedsPermanentConfirm,
        Failed(DeleteFailure),
    }

    fn trash_single_with_retry(orig_path: &str, ext_wide: &[u16], is_dir: bool) -> SingleTrashOutcome {
        let shell_path = to_shell_input_path(orig_path);
        let mut stripped_readonly = false;

        for attempt in 0..=RETRY_BACKOFF_MS.len() {
            let p_for_thread = shell_path.clone();
            let res = run_trash_in_clean_sta(move || trash::delete(&p_for_thread));

            match res {
                Ok(()) => return SingleTrashOutcome::Deleted,
                Err(err) => {
                    let still_exists = entry_exists_extended(ext_wide);
                    if !still_exists {
                        return SingleTrashOutcome::Deleted;
                    }

                    match err {
                        trash::Error::Os { code, description } => {
                            let hr = code as u32;
                            match classify_trash_hresult(hr, still_exists) {
                                TrashHresultKind::NeedsPermanentConfirm => {
                                    return SingleTrashOutcome::NeedsPermanentConfirm;
                                }
                                TrashHresultKind::ReadOnlyBlocked => {
                                    if !stripped_readonly {
                                        stripped_readonly = true;
                                        strip_readonly_tree_safe(ext_wide);
                                        continue;
                                    }
                                    return SingleTrashOutcome::Failed(DeleteFailure {
                                        path: orig_path.to_string(),
                                        code: "access_denied".to_string(),
                                        message: format!(
                                            "Элемент «{}» защищён атрибутом «Только чтение»",
                                            short_display_name(orig_path)
                                        ),
                                    });
                                }
                                TrashHresultKind::InUse => {
                                    if attempt < RETRY_BACKOFF_MS.len() {
                                        thread::sleep(Duration::from_millis(
                                            RETRY_BACKOFF_MS[attempt],
                                        ));
                                        continue;
                                    }
                                    return SingleTrashOutcome::Failed(build_trash_in_use_failure(
                                        orig_path,
                                        ext_wide,
                                        is_dir,
                                        &description,
                                    ));
                                }
                                TrashHresultKind::AccessDenied => {
                                    // Brief retry for transient `STATUS_DELETE_PENDING` or scan release
                                    if attempt < 2 {
                                        thread::sleep(Duration::from_millis(
                                            RETRY_BACKOFF_MS[attempt],
                                        ));
                                        continue;
                                    }
                                    let embedded = extract_path_from_trash_desc(&description);
                                    let probe_target = embedded.as_deref().unwrap_or(orig_path);
                                    let procs = if !is_dir || embedded.is_some() {
                                        find_locking_processes(probe_target)
                                    } else {
                                        Vec::new()
                                    };
                                    if !procs.is_empty() {
                                        return SingleTrashOutcome::Failed(DeleteFailure {
                                            path: orig_path.to_string(),
                                            code: "in_use".to_string(),
                                            message: format_in_use_message(
                                                orig_path,
                                                Some(probe_target),
                                                false,
                                                &procs,
                                            ),
                                        });
                                    }
                                    return SingleTrashOutcome::Failed(DeleteFailure {
                                        path: orig_path.to_string(),
                                        code: "access_denied".to_string(),
                                        message: format!(
                                            "Нет прав на удаление «{}» (возможно, требуются права администратора)",
                                            short_display_name(orig_path)
                                        ),
                                    });
                                }
                                TrashHresultKind::RequiresElevation => {
                                    return SingleTrashOutcome::Failed(DeleteFailure {
                                        path: orig_path.to_string(),
                                        code: "access_denied".to_string(),
                                        message: format!(
                                            "Для удаления «{}» требуются права администратора",
                                            short_display_name(orig_path)
                                        ),
                                    });
                                }
                                TrashHresultKind::NotFound => {
                                    return SingleTrashOutcome::Failed(DeleteFailure {
                                        path: orig_path.to_string(),
                                        code: "not_found".to_string(),
                                        message: format!(
                                            "Файл или папка «{}» не найдены",
                                            short_display_name(orig_path)
                                        ),
                                    });
                                }
                                TrashHresultKind::DirNotEmpty => {
                                    if attempt < RETRY_BACKOFF_MS.len() {
                                        thread::sleep(Duration::from_millis(
                                            RETRY_BACKOFF_MS[attempt],
                                        ));
                                        continue;
                                    }
                                    return SingleTrashOutcome::Failed(DeleteFailure {
                                        path: orig_path.to_string(),
                                        code: "dir_not_empty".to_string(),
                                        message: format!(
                                            "Папка «{}» не может быть перемещена в Корзину — возможно, файл внутри занят",
                                            short_display_name(orig_path)
                                        ),
                                    });
                                }
                                TrashHresultKind::NetworkDisconnected => {
                                    return SingleTrashOutcome::Failed(DeleteFailure {
                                        path: orig_path.to_string(),
                                        code: "network_disconnected".to_string(),
                                        message: format!(
                                            "Сетевой ресурс для «{}» недоступен",
                                            short_display_name(orig_path)
                                        ),
                                    });
                                }
                                TrashHresultKind::WriteProtected => {
                                    return SingleTrashOutcome::Failed(DeleteFailure {
                                        path: orig_path.to_string(),
                                        code: "write_protected".to_string(),
                                        message: format!(
                                            "Носитель с «{}» защищён от записи",
                                            short_display_name(orig_path)
                                        ),
                                    });
                                }
                                TrashHresultKind::RootProtected => {
                                    return SingleTrashOutcome::Failed(DeleteFailure {
                                        path: orig_path.to_string(),
                                        code: "root_protected".to_string(),
                                        message: format!(
                                            "Нельзя удалить корневой каталог «{}»",
                                            orig_path
                                        ),
                                    });
                                }
                                TrashHresultKind::Other => {
                                    return SingleTrashOutcome::Failed(DeleteFailure {
                                        path: orig_path.to_string(),
                                        code: "trash_error".to_string(),
                                        message: format!(
                                            "Не удалось переместить «{}» в Корзину (код {:#010x})",
                                            short_display_name(orig_path),
                                            hr
                                        ),
                                    });
                                }
                            }
                        }
                        trash::Error::CanonicalizePath { .. } => {
                            // Item exists via Win32 `\\?\` (checked above), so canonicalize failed
                            // due to long path (>260 chars) or trailing space/dot -> offer permanent delete.
                            return SingleTrashOutcome::NeedsPermanentConfirm;
                        }
                        trash::Error::TargetedRoot => {
                            return SingleTrashOutcome::Failed(DeleteFailure {
                                path: orig_path.to_string(),
                                code: "root_protected".to_string(),
                                message: format!("Нельзя удалить корневой каталог «{}»", orig_path),
                            });
                        }
                        trash::Error::CouldNotAccess { .. } => {
                            // If path exceeds MAX_PATH while existing via `\\?\`, offer permanent delete.
                            if utf16_until_nul(ext_wide).len() >= 260 {
                                return SingleTrashOutcome::NeedsPermanentConfirm;
                            }
                            return SingleTrashOutcome::Failed(DeleteFailure {
                                path: orig_path.to_string(),
                                code: "access_denied".to_string(),
                                message: format!(
                                    "Нет доступа к «{}»",
                                    short_display_name(orig_path)
                                ),
                            });
                        }
                        trash::Error::Unknown { description } => {
                            if description.to_ascii_lowercase().contains("aborted") {
                                return SingleTrashOutcome::NeedsPermanentConfirm;
                            }
                            return SingleTrashOutcome::Failed(DeleteFailure {
                                path: orig_path.to_string(),
                                code: "trash_error".to_string(),
                                message: format!(
                                    "Не удалось переместить «{}» в Корзину: {description}",
                                    short_display_name(orig_path)
                                ),
                            });
                        }
                        other => {
                            return SingleTrashOutcome::Failed(DeleteFailure {
                                path: orig_path.to_string(),
                                code: "trash_error".to_string(),
                                message: format!(
                                    "Не удалось переместить «{}» в Корзину: {other}",
                                    short_display_name(orig_path)
                                ),
                            });
                        }
                    }
                }
            }
        }

        SingleTrashOutcome::Failed(DeleteFailure {
            path: orig_path.to_string(),
            code: "in_use".to_string(),
            message: format_in_use_message(orig_path, None, is_dir, &[]),
        })
    }

    fn build_trash_in_use_failure(
        orig_path: &str,
        ext_wide: &[u16],
        is_dir: bool,
        description: &str,
    ) -> DeleteFailure {
        // 1) Try path named directly by `IFileOperation` FailureSink
        if let Some(embedded) = extract_path_from_trash_desc(description) {
            let emb_ext = to_extended_wide_nul(&embedded);
            let emb_is_dir = get_attrs_no_follow(&emb_ext)
                .map(|a| (a & FILE_ATTRIBUTE_DIRECTORY) != 0)
                .unwrap_or(false);
            if !emb_is_dir {
                let procs = find_locking_processes(&embedded);
                return DeleteFailure {
                    path: orig_path.to_string(),
                    code: "in_use".to_string(),
                    message: format_in_use_message(orig_path, Some(&embedded), false, &procs),
                };
            }
        }

        // 2) If it's a single file, ask Restart Manager directly
        if !is_dir {
            let procs = find_locking_processes(orig_path);
            return DeleteFailure {
                path: orig_path.to_string(),
                code: "in_use".to_string(),
                message: format_in_use_message(orig_path, Some(orig_path), false, &procs),
            };
        }

        // 3) For a directory, run a fast bounded probe for a locked child file
        if let Some((locked_file, procs)) = probe_locked_file_in_dir(ext_wide) {
            return DeleteFailure {
                path: orig_path.to_string(),
                code: "in_use".to_string(),
                message: format_in_use_message(orig_path, Some(&locked_file), false, &procs),
            };
        }

        DeleteFailure {
            path: orig_path.to_string(),
            code: "in_use".to_string(),
            message: format_in_use_message(orig_path, Some(orig_path), true, &[]),
        }
    }

    pub(super) fn delete_to_trash_checked_win(paths: &[String]) -> DeleteResult {
        let (targets, mut failures) = prepare_targets(paths);
        let mut deleted = 0usize;
        let mut needs_permanent_confirm = Vec::new();

        // Pre-verify existence via Win32 `\\?\` (non-following) so nonexistent paths are reported
        // cleanly and don't poison a multi-item batch call.
        struct ExistingItem {
            orig_path: String,
            ext_wide: Vec<u16>,
            is_dir: bool,
        }
        let mut existing = Vec::with_capacity(targets.len());

        for orig_path in targets {
            let ext_wide = to_extended_wide_nul(&orig_path);
            match get_attrs_no_follow(&ext_wide) {
                Ok(attrs) => {
                    existing.push(ExistingItem {
                        orig_path,
                        ext_wide,
                        is_dir: (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0,
                    });
                }
                Err(os_code) => {
                    failures.push(map_win_delete_error(
                        &orig_path,
                        WinDeleteError {
                            os_code,
                            failing_path: orig_path.clone(),
                            is_dir: false,
                        },
                    ));
                }
            }
        }

        if existing.is_empty() {
            return DeleteResult {
                deleted,
                failed: failures,
                needs_permanent_confirm,
            };
        }

        // Fast path for multi-item selection: try one batched `IFileOperation` call first.
        // If every item succeeds we avoid N COM sessions; if any item fails we check which ones
        // were already recycled and run per-item retry + HRESULT classification on the remainder.
        if existing.len() > 1 {
            let batch_shell: Vec<PathBuf> = existing
                .iter()
                .map(|it| to_shell_input_path(&it.orig_path))
                .collect();
            if run_trash_in_clean_sta(move || trash::delete_all(&batch_shell)).is_ok() {
                let mut still_remaining = Vec::new();
                for item in existing {
                    if !entry_exists_extended(&item.ext_wide) {
                        deleted += 1;
                    } else {
                        still_remaining.push(item);
                    }
                }
                if still_remaining.is_empty() {
                    return DeleteResult {
                        deleted,
                        failed: failures,
                        needs_permanent_confirm,
                    };
                }
                existing = still_remaining;
            } else {
                let mut still_remaining = Vec::new();
                for item in existing {
                    if !entry_exists_extended(&item.ext_wide) {
                        deleted += 1;
                    } else {
                        still_remaining.push(item);
                    }
                }
                existing = still_remaining;
            }
        }

        for item in existing {
            match trash_single_with_retry(&item.orig_path, &item.ext_wide, item.is_dir) {
                SingleTrashOutcome::Deleted => deleted += 1,
                SingleTrashOutcome::NeedsPermanentConfirm => {
                    needs_permanent_confirm.push(item.orig_path);
                }
                SingleTrashOutcome::Failed(f) => failures.push(f),
            }
        }

        DeleteResult {
            deleted,
            failed: failures,
            needs_permanent_confirm,
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod non_win_impl {
    use super::*;
    use std::fs;

    pub(super) fn delete_to_trash_checked_unix(paths: &[String]) -> DeleteResult {
        let (targets, mut failures) = prepare_targets(paths);
        let mut deleted = 0usize;
        for p in targets {
            let path = Path::new(&p);
            if fs::symlink_metadata(path).is_err() {
                failures.push(DeleteFailure {
                    path: p.clone(),
                    code: "not_found".to_string(),
                    message: format!("Файл или папка «{}» не найдены", short_display_name(&p)),
                });
                continue;
            }
            match trash::delete(path) {
                Ok(()) => deleted += 1,
                Err(e) => failures.push(DeleteFailure {
                    path: p.clone(),
                    code: "trash_error".to_string(),
                    message: format!("Не удалось удалить «{}»: {e}", short_display_name(&p)),
                }),
            }
        }
        DeleteResult {
            deleted,
            failed: failures,
            needs_permanent_confirm: Vec::new(),
        }
    }

    pub(super) fn delete_permanently_unix(paths: &[String]) -> DeleteResult {
        let (targets, mut failures) = prepare_targets(paths);
        let mut deleted = 0usize;
        for p in targets {
            let path = Path::new(&p);
            let meta = match fs::symlink_metadata(path) {
                Ok(m) => m,
                Err(_) => {
                    failures.push(DeleteFailure {
                        path: p.clone(),
                        code: "not_found".to_string(),
                        message: format!("Файл или папка «{}» не найдены", short_display_name(&p)),
                    });
                    continue;
                }
            };
            let res = if meta.file_type().is_symlink() || !meta.is_dir() {
                fs::remove_file(path)
            } else {
                fs::remove_dir_all(path)
            };
            match res {
                Ok(()) => deleted += 1,
                Err(e) => failures.push(DeleteFailure {
                    path: p.clone(),
                    code: "io_error".to_string(),
                    message: format!("Не удалось удалить «{}»: {e}", short_display_name(&p)),
                }),
            }
        }
        DeleteResult {
            deleted,
            failed: failures,
            needs_permanent_confirm: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "rika_delops_{tag}_{}_{}",
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(target_os = "windows")]
    fn set_readonly(path: &Path) {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_READONLY, GetFileAttributesW, INVALID_FILE_ATTRIBUTES,
            SetFileAttributesW,
        };
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let attrs = unsafe { GetFileAttributesW(wide.as_ptr()) };
        assert_ne!(attrs, INVALID_FILE_ATTRIBUTES, "GetFileAttributesW failed for {path:?}");
        let ok = unsafe { SetFileAttributesW(wide.as_ptr(), attrs | FILE_ATTRIBUTE_READONLY) };
        assert_ne!(ok, 0, "SetFileAttributesW failed for {path:?}");
    }

    #[test]
    fn test_empty_nonexistent_virtual_and_root_guards() {
        let empty = delete_permanently(&[]).unwrap();
        assert_eq!(empty, DeleteResult::default());
        let empty_t = delete_to_trash_checked(&[]).unwrap();
        assert_eq!(empty_t, DeleteResult::default());

        let missing = std::env::temp_dir()
            .join(format!("rika_definitely_missing_{}", std::process::id()))
            .to_string_lossy()
            .into_owned();

        let res_perm = delete_permanently(&[
            missing.clone(),
            "__PC__".to_string(),
            "__TRASH__::abc".to_string(),
            "__GDRIVE__/root".to_string(),
            r"C:\".to_string(),
            r"E:".to_string(),
            r"\\?\C:\".to_string(),
            r"\\server\share".to_string(),
            r"\\server\share\".to_string(),
            "".to_string(),
        ])
        .unwrap();

        let find_code = |res: &DeleteResult, target: &str| -> String {
            res.failed
                .iter()
                .find(|f| f.path == target)
                .map(|f| f.code.clone())
                .unwrap_or_else(|| panic!("expected failure for `{target}`, got {res:?}"))
        };

        assert_eq!(res_perm.deleted, 0);
        assert!(res_perm.needs_permanent_confirm.is_empty());
        assert_eq!(res_perm.failed.len(), 10);
        assert_eq!(find_code(&res_perm, &missing), "not_found");
        assert_eq!(find_code(&res_perm, "__PC__"), "invalid_path");
        assert_eq!(find_code(&res_perm, "__TRASH__::abc"), "invalid_path");
        assert_eq!(find_code(&res_perm, "__GDRIVE__/root"), "invalid_path");
        assert_eq!(find_code(&res_perm, r"C:\"), "root_protected");
        assert_eq!(find_code(&res_perm, r"E:"), "root_protected");
        assert_eq!(find_code(&res_perm, r"\\?\C:\"), "root_protected");
        assert_eq!(find_code(&res_perm, r"\\server\share"), "root_protected");
        assert_eq!(find_code(&res_perm, r"\\server\share\"), "root_protected");
        assert_eq!(find_code(&res_perm, ""), "invalid_path");

        let res_trash = delete_to_trash_checked(&[missing.clone(), r"C:\".to_string()]).unwrap();
        assert_eq!(res_trash.deleted, 0);
        assert_eq!(res_trash.failed.len(), 2);
        assert_eq!(find_code(&res_trash, &missing), "not_found");
        assert_eq!(find_code(&res_trash, r"C:\"), "root_protected");
    }

    #[test]
    fn test_path_overlap_and_descendant_helpers() {
        assert!(is_same_or_descendant(r"E:\Projects\Foo", r"e:\projects\foo"));
        assert!(is_same_or_descendant(r"E:\Projects\Foo\", r"E:\Projects\Foo\Sub\a.txt"));
        assert!(is_same_or_descendant(r"\\?\E:\Projects\Foo", r"E:/Projects/Foo/bar"));
        // Sibling prefix MUST NOT match
        assert!(!is_same_or_descendant(r"E:\Projects\Foo", r"E:\Projects\FooBar"));
        assert!(!is_same_or_descendant(r"E:\Projects\Foo\Sub", r"E:\Projects\Foo"));

        let targets = vec![r"E:\Temp\Alpha".to_string(), r"E:\Temp\Beta\".to_string()];
        assert!(path_overlaps_targets(r"e:\temp\alpha\nested", &targets));
        assert!(path_overlaps_targets(r"E:\Temp\Beta", &targets));
        assert!(!path_overlaps_targets(r"E:\Temp\Alphabet", &targets));
    }

    #[test]
    fn test_empty_nested_and_deduplicated_folders_delete_permanently() {
        let root = make_temp_dir("empty_nested");
        let empty_dir = root.join("empty");
        let nested = root.join("parent").join("a").join("b").join("c");
        fs::create_dir_all(&empty_dir).unwrap();
        fs::create_dir_all(&nested).unwrap();
        fs::write(root.join("parent").join("root.txt"), b"hello").unwrap();
        fs::write(nested.join("leaf.txt"), b"world").unwrap();

        // Pass duplicates and redundant child alongside parent
        let res = delete_permanently(&[
            empty_dir.to_string_lossy().into_owned(),
            root.join("parent").to_string_lossy().into_owned(),
            root.join("parent").to_string_lossy().to_uppercase(),
            nested.to_string_lossy().into_owned(),
        ])
        .unwrap();

        assert_eq!(res.deleted, 2, "expected 2 unique top-level dirs deleted: {res:?}");
        assert!(res.failed.is_empty(), "unexpected failures: {:?}", res.failed);
        assert!(!empty_dir.exists());
        assert!(!root.join("parent").exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_readonly_git_style_nested_tree_permanent_delete() {
        let root = make_temp_dir("git_readonly");
        let repo = root.join("my_repo");
        let pack_dir = repo.join(".git").join("objects").join("pack");
        let sub_ro = repo.join("assets").join("locked_attrs");
        fs::create_dir_all(&pack_dir).unwrap();
        fs::create_dir_all(&sub_ro).unwrap();

        let pack_idx = pack_dir.join("pack-deadbeef.idx");
        let pack_dat = pack_dir.join("pack-deadbeef.pack");
        let head = repo.join(".git").join("HEAD");
        let asset = sub_ro.join("texture.dds");
        fs::write(&pack_idx, b"IDX").unwrap();
        fs::write(&pack_dat, vec![0x42u8; 4096]).unwrap();
        fs::write(&head, b"ref: refs/heads/main\n").unwrap();
        fs::write(&asset, b"DDS").unwrap();

        // Mark both files AND directories read-only (classic `.git` / game-asset failure case)
        set_readonly(&pack_idx);
        set_readonly(&pack_dat);
        set_readonly(&head);
        set_readonly(&asset);
        set_readonly(&pack_dir);
        set_readonly(&sub_ro);
        set_readonly(&repo.join(".git"));
        set_readonly(&repo);

        // Verify FILE_ATTRIBUTE_READONLY is actually set and raw Win32 DeleteFileW refuses it
        {
            use std::os::windows::ffi::OsStrExt;
            use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, GetLastError};
            use windows_sys::Win32::Storage::FileSystem::{
                DeleteFileW, FILE_ATTRIBUTE_READONLY, GetFileAttributesW,
            };
            let idx_w: Vec<u16> = pack_idx
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let attrs = unsafe { GetFileAttributesW(idx_w.as_ptr()) };
            assert_ne!(attrs & FILE_ATTRIBUTE_READONLY, 0);
            assert_eq!(unsafe { DeleteFileW(idx_w.as_ptr()) }, 0);
            assert_eq!(unsafe { GetLastError() }, ERROR_ACCESS_DENIED);
        }

        let res = delete_permanently(&[repo.to_string_lossy().into_owned()]).unwrap();
        assert_eq!(res.deleted, 1, "res={res:?}");
        assert!(res.failed.is_empty(), "unexpected failures: {:?}", res.failed);
        assert!(res.needs_permanent_confirm.is_empty());
        assert!(fs::symlink_metadata(&repo).is_err(), "repo folder must be completely gone");

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_long_path_over_260_chars_folder_permanent_delete() {
        let root = make_temp_dir("longpath");
        let victim = root.join("deep_tree");
        let mut deep = PathBuf::from(format!(r"\\?\{}", victim.display()));
        for i in 0..10 {
            deep.push(format!("long_segment_{i:02}_xxxxxxxxxxxxxxxxxxxxxxxxxxxx"));
        }
        fs::create_dir_all(&deep).unwrap();
        let leaf_file = deep.join("deep_readonly_payload.bin");
        assert!(
            leaf_file.to_string_lossy().len() > 360,
            "expected >360 char path, got {}",
            leaf_file.to_string_lossy().len()
        );
        fs::write(&leaf_file, b"deep data").unwrap();
        set_readonly(&leaf_file);

        // First test deleting a subfolder whose OWN path exceeds 260 chars (passed without `\\?\`)
        let deep_sub = deep.join("sub_over_260");
        fs::create_dir_all(&deep_sub).unwrap();
        fs::write(deep_sub.join("f.txt"), b"x").unwrap();
        let deep_sub_plain = deep_sub
            .to_string_lossy()
            .strip_prefix(r"\\?\")
            .unwrap()
            .to_string();
        assert!(deep_sub_plain.len() > 380);
        let sub_res = delete_permanently(&[deep_sub_plain]).unwrap();
        assert_eq!(sub_res.deleted, 1, "sub_res={sub_res:?}");
        assert!(sub_res.failed.is_empty(), "sub_res={sub_res:?}");
        assert!(fs::symlink_metadata(&deep_sub).is_err());

        // Now delete the entire >360-char tree from its normal root path
        let res = delete_permanently(&[victim.to_string_lossy().into_owned()]).unwrap();
        assert_eq!(res.deleted, 1, "res={res:?}");
        assert!(res.failed.is_empty(), "unexpected failures: {:?}", res.failed);
        assert!(fs::symlink_metadata(&victim).is_err());

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_directory_junction_inside_deleted_folder_leaves_target_untouched() {
        let root = make_temp_dir("junction");
        let outside_target = root.join("precious_outside");
        let outside_sub = outside_target.join("nested");
        fs::create_dir_all(&outside_sub).unwrap();
        let precious_file = outside_target.join("keep_me.txt");
        let precious_nested = outside_sub.join("important.bin");
        fs::write(&precious_file, b"DO NOT DELETE").unwrap();
        fs::write(&precious_nested, vec![0x5Au8; 1024]).unwrap();

        let victim = root.join("victim_folder");
        fs::create_dir_all(victim.join("normal_sub")).unwrap();
        fs::write(victim.join("normal_sub").join("trash.txt"), b"bye").unwrap();

        // 1) Nested junction inside victim folder
        let nested_junction = victim.join("link_to_outside");
        let st = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&nested_junction)
            .arg(&outside_target)
            .status()
            .unwrap();
        assert!(st.success(), "mklink /J for nested junction failed");

        // 2) Broken junction inside victim folder (target deleted before victim is deleted)
        let doomed_target = root.join("doomed_target");
        fs::create_dir_all(&doomed_target).unwrap();
        let broken_junction = victim.join("broken_link");
        let st2 = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&broken_junction)
            .arg(&doomed_target)
            .status()
            .unwrap();
        assert!(st2.success(), "mklink /J for broken junction failed");
        fs::remove_dir(&doomed_target).unwrap();

        // 3) Top-level junction passed directly to `delete_permanently`
        let top_junction = root.join("top_link_to_outside");
        let st3 = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&top_junction)
            .arg(&outside_target)
            .status()
            .unwrap();
        assert!(st3.success(), "mklink /J for top-level junction failed");

        let res = delete_permanently(&[
            victim.to_string_lossy().into_owned(),
            top_junction.to_string_lossy().into_owned(),
        ])
        .unwrap();

        assert_eq!(res.deleted, 2, "res={res:?}");
        assert!(res.failed.is_empty(), "unexpected failures: {:?}", res.failed);
        assert!(fs::symlink_metadata(&victim).is_err(), "victim folder must be deleted");
        assert!(
            fs::symlink_metadata(&top_junction).is_err(),
            "top-level junction must be deleted"
        );

        // CRITICAL INVARIANT: target directory and every file inside MUST survive untouched!
        assert!(outside_target.is_dir(), "outside target directory was deleted!");
        assert_eq!(fs::read(&precious_file).unwrap(), b"DO NOT DELETE");
        assert_eq!(fs::read(&precious_nested).unwrap(), vec![0x5Au8; 1024]);

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_locked_file_reports_in_use_and_transient_lock_recovers() {
        use std::os::windows::fs::OpenOptionsExt;

        // Part A: Persistent exclusive lock -> clean Russian `in_use` failure naming file & process
        let root = make_temp_dir("locked");
        let dir = root.join("busy_folder");
        fs::create_dir_all(&dir).unwrap();
        let locked_file = dir.join("busy_database.db");
        fs::write(&locked_file, b"active lock").unwrap();

        {
            let _guard = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .share_mode(0)
                .open(&locked_file)
                .unwrap();

            let res = delete_permanently(&[dir.to_string_lossy().into_owned()]).unwrap();
            assert_eq!(res.deleted, 0);
            assert_eq!(res.failed.len(), 1);
            assert_eq!(res.failed[0].code, "in_use", "res={res:?}");
            assert!(
                res.failed[0].message.contains("busy_database.db"),
                "expected filename in diagnostic message, got: {}",
                res.failed[0].message
            );
            assert!(
                res.failed[0]
                    .message
                    .contains(&format!("PID {}", std::process::id())),
                "expected Restart Manager PID in message, got: {}",
                res.failed[0].message
            );
        }

        // Part B: Transient lock released after 100ms -> backoff retry succeeds automatically!
        let lock_handle = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&locked_file)
            .unwrap();
        let releaser = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(lock_handle);
        });

        let res_retry = delete_permanently(&[dir.to_string_lossy().into_owned()]).unwrap();
        releaser.join().unwrap();

        assert_eq!(res_retry.deleted, 1, "expected retry to succeed: {res_retry:?}");
        assert!(res_retry.failed.is_empty(), "res_retry={res_retry:?}");
        assert!(fs::symlink_metadata(&dir).is_err());

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_trash_hresult_classification() {
        use win_impl::{TrashHresultKind, classify_trash_hresult};

        assert_eq!(
            classify_trash_hresult(0x8027_0037, true), // COPYENGINE_E_RECYCLE_SIZE_TOO_BIG
            TrashHresultKind::NeedsPermanentConfirm
        );
        assert_eq!(
            classify_trash_hresult(0x8027_0036, true), // COPYENGINE_E_RECYCLE_FORCE_NUKE
            TrashHresultKind::NeedsPermanentConfirm
        );
        assert_eq!(
            classify_trash_hresult(0x8027_0038, true), // COPYENGINE_E_RECYCLE_PATH_TOO_LONG
            TrashHresultKind::NeedsPermanentConfirm
        );
        assert_eq!(
            classify_trash_hresult(0x8027_003A, true), // COPYENGINE_E_RECYCLE_BIN_NOT_FOUND
            TrashHresultKind::NeedsPermanentConfirm
        );
        assert_eq!(
            classify_trash_hresult(0x8027_001D, true), // COPYENGINE_E_PATH_TOO_DEEP_SRC
            TrashHresultKind::NeedsPermanentConfirm
        );
        assert_eq!(
            classify_trash_hresult(0x8027_001E, true), // COPYENGINE_E_PATH_TOO_DEEP_DEST
            TrashHresultKind::NeedsPermanentConfirm
        );
        assert_eq!(
            classify_trash_hresult(0x8000_4004, true), // E_ABORT
            TrashHresultKind::NeedsPermanentConfirm
        );
        assert_eq!(
            classify_trash_hresult(0x8027_0005, true), // COPYENGINE_E_MANY_SRC_1_DEST / abort
            TrashHresultKind::NeedsPermanentConfirm
        );
        assert_eq!(
            classify_trash_hresult(0x8007_00CE, true), // ERROR_FILENAME_EXCED_RANGE
            TrashHresultKind::NeedsPermanentConfirm
        );
        assert_eq!(
            classify_trash_hresult(0x8007_0003, true), // PATH_NOT_FOUND while \\?\ sees it
            TrashHresultKind::NeedsPermanentConfirm
        );
        assert_eq!(
            classify_trash_hresult(0x8007_0003, false),
            TrashHresultKind::NotFound
        );
        assert_eq!(
            classify_trash_hresult(0x8027_0027, true), // SHARING_VIOLATION_SRC
            TrashHresultKind::InUse
        );
        assert_eq!(
            classify_trash_hresult(0x8027_003F, true), // ACCESSDENIED_READONLY
            TrashHresultKind::ReadOnlyBlocked
        );
        assert_eq!(
            classify_trash_hresult(0x8027_0002, true), // REQUIRES_ELEVATION
            TrashHresultKind::RequiresElevation
        );
        assert_eq!(
            classify_trash_hresult(0x8027_0021, true), // ACCESS_DENIED_SRC
            TrashHresultKind::AccessDenied
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_recycle_bin_delete_and_purge_cleanup() {
        let dir = make_temp_dir("recycle_live");
        let unique_name = dir
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("sub").join("hello.txt"), b"recycle test").unwrap();

        let dir_str = dir.to_string_lossy().into_owned();
        let res = delete_to_trash_checked(&[dir_str.clone()]).unwrap();

        if res.deleted == 1 {
            assert!(res.failed.is_empty(), "res={res:?}");
            assert!(res.needs_permanent_confirm.is_empty(), "res={res:?}");
            assert!(
                fs::symlink_metadata(&dir).is_err(),
                "folder should be gone from original location after recycling"
            );

            // Clean up our test folder from the user's Recycle Bin so we leave zero trace!
            let items = trash::os_limited::list().unwrap();
            let matching: Vec<_> = items
                .into_iter()
                .filter(|it| it.name.to_string_lossy() == unique_name)
                .collect();
            assert!(
                !matching.is_empty(),
                "expected recycled test folder `{unique_name}` in Recycle Bin"
            );
            trash::os_limited::purge_all(matching).unwrap();
        } else {
            // If Recycle Bin is disabled on the TEMP drive, we MUST get `needs_permanent_confirm`
            // cleanly rather than an opaque failure, then clean up via `delete_permanently`.
            assert_eq!(
                res.needs_permanent_confirm,
                vec![dir_str.clone()],
                "expected either deleted=1 or needs_permanent_confirm, got {res:?}"
            );
            let perm = delete_permanently(&[dir_str]).unwrap();
            assert_eq!(perm.deleted, 1);
            assert!(perm.failed.is_empty());
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_recycle_bin_locked_folder_reports_in_use_with_filename_and_pid() {
        use std::os::windows::fs::OpenOptionsExt;

        let root = make_temp_dir("recycle_locked");
        let dir = root.join("locked_trash_dir");
        fs::create_dir_all(&dir).unwrap();
        let locked_file = dir.join("held_open.log");
        fs::write(&locked_file, b"locked").unwrap();

        {
            let _guard = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .share_mode(0)
                .open(&locked_file)
                .unwrap();

            let res = delete_to_trash_checked(&[dir.to_string_lossy().into_owned()]).unwrap();
            assert_eq!(res.deleted, 0, "res={res:?}");
            assert!(res.needs_permanent_confirm.is_empty(), "res={res:?}");
            assert_eq!(res.failed.len(), 1, "res={res:?}");
            assert_eq!(res.failed[0].code, "in_use", "res={res:?}");
            assert!(
                res.failed[0].message.contains("held_open.log"),
                "expected locked filename in message, got: {}",
                res.failed[0].message
            );
            assert!(
                res.failed[0]
                    .message
                    .contains(&format!("PID {}", std::process::id())),
                "expected PID in message, got: {}",
                res.failed[0].message
            );
        }

        let clean = delete_permanently(&[root.to_string_lossy().into_owned()]).unwrap();
        assert_eq!(clean.deleted, 1);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_recycle_bin_long_path_and_trailing_space_route_to_permanent_confirm() {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::CreateDirectoryW;

        let root = make_temp_dir("recycle_edge");

        // 1) Folder whose path exceeds MAX_PATH (260 chars)
        let mut deep = PathBuf::from(format!(r"\\?\{}", root.display()));
        for i in 0..9 {
            deep.push(format!("seg_{i:02}_yyyyyyyyyyyyyyyyyyyyyyyyyyyy"));
        }
        fs::create_dir_all(&deep).unwrap();
        let deep_plain = deep
            .to_string_lossy()
            .strip_prefix(r"\\?\")
            .unwrap()
            .to_string();
        assert!(deep_plain.len() > 280);

        let res_deep = delete_to_trash_checked(&[deep_plain.clone()]).unwrap();
        assert!(
            res_deep.failed.is_empty(),
            "long path should either recycle or request permanent confirm, got: {res_deep:?}"
        );
        if res_deep.deleted == 0 {
            assert_eq!(res_deep.needs_permanent_confirm, vec![deep_plain.clone()]);
            let perm = delete_permanently(&[deep_plain]).unwrap();
            assert_eq!(perm.deleted, 1, "perm={perm:?}");
            assert!(perm.failed.is_empty());
        } else {
            // If Windows LongPathsEnabled recycled it, clean up from Recycle Bin
            let leaf_name = deep.file_name().unwrap().to_string_lossy().into_owned();
            if let Ok(items) = trash::os_limited::list() {
                let matching: Vec<_> = items
                    .into_iter()
                    .filter(|it| it.name.to_string_lossy() == leaf_name)
                    .collect();
                if !matching.is_empty() {
                    let _ = trash::os_limited::purge_all(matching);
                }
            }
        }

        // 2) Folder with trailing space (infamously undeletable in standard Windows Shell)
        let weird_display = format!(r"{}\trailing_space_dir ", root.display());
        let weird_ext = format!(r"\\?\{weird_display}");
        let weird_w: Vec<u16> = std::ffi::OsStr::new(&weird_ext)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        assert_ne!(unsafe { CreateDirectoryW(weird_w.as_ptr(), std::ptr::null()) }, 0);

        let res_weird = delete_to_trash_checked(&[weird_display.clone()]).unwrap();
        assert!(
            res_weird.failed.is_empty(),
            "trailing-space folder should route to needs_permanent_confirm, got: {res_weird:?}"
        );
        if res_weird.deleted == 0 {
            assert_eq!(res_weird.needs_permanent_confirm, vec![weird_display.clone()]);
            let perm = delete_permanently(&[weird_display]).unwrap();
            assert_eq!(perm.deleted, 1, "perm={perm:?}");
            assert!(perm.failed.is_empty());
        }

        let clean = delete_permanently(&[root.to_string_lossy().into_owned()]).unwrap();
        assert_eq!(clean.deleted, 1, "clean={clean:?}");
    }
}
