use chrono::{DateTime, Local};
use rayon::prelude::*;
use serde::Serialize;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Storage::FileSystem::{
    CALLBACK_CHUNK_FINISHED, CALLBACK_STREAM_SWITCH, CopyFileExW, GetDiskFreeSpaceExW,
    GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW, LPPROGRESS_ROUTINE_CALLBACK_REASON,
};

const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;

#[derive(Debug, Clone, Serialize)]
pub struct DriveInfo {
    pub letter: String,
    pub path: String,
    pub label: String,
    pub fs_name: String,
    pub kind: String,
    pub is_removable: bool,
    pub is_network: bool,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub used_pct: u8,
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemFolder {
    pub key: String,
    pub label: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FsEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub ext: String,
    pub kind: String,
    pub size: u64,
    pub modified_ms: i64,
    pub modified_str: String,
    pub created_ms: i64,
    pub created_str: String,
    pub attributes_str: String,
    pub is_hidden: bool,
    pub readonly: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DirListing {
    pub path: String,
    pub name: String,
    pub parent: Option<String>,
    pub entries: Vec<FsEntry>,
    pub drive_free_bytes: Option<u64>,
    pub drive_letter: Option<String>,
}

fn to_wide_null(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn wide_buf_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len]).trim().to_string()
}

/// Validates a single local filename / folder name component for Windows.
/// Rejects path separators, `..`, `:`, illegal characters, control chars, and reserved device names.
pub fn validate_single_name(name: &str) -> Result<String, String> {
    let clean = name.trim();
    if clean.is_empty() {
        return Err("Имя не может быть пустым".into());
    }
    if clean == "." || clean == ".." {
        return Err("Недопустимое имя файла".into());
    }
    if clean.ends_with('.') {
        return Err("Имя не может заканчиваться точкой".into());
    }
    for ch in clean.chars() {
        if (ch as u32) < 0x20 || ch == '\x7f' {
            return Err("Имя содержит недопустимые управляющие символы".into());
        }
        if matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
            return Err(format!("Имя содержит недопустимый символ «{ch}»"));
        }
    }
    let stem = clean
        .split('.')
        .next()
        .unwrap_or("")
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    ) {
        return Err(format!("Зарезервированное системное имя Windows: «{clean}»"));
    }

    let mut comps = Path::new(clean).components();
    match (comps.next(), comps.next()) {
        (Some(Component::Normal(_)), None) => Ok(clean.to_string()),
        _ => Err("Имя должно состоять из одного элемента без пути".into()),
    }
}

fn list_drives_inner(probe_remote: bool) -> Vec<DriveInfo> {
    let mut drives = Vec::new();
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26u8 {
        if (mask & (1 << i)) == 0 {
            continue;
        }
        let ch = (b'A' + i) as char;
        let letter = format!("{ch}:");
        let root = format!("{ch}:\\");
        let wide = to_wide_null(&root);

        let dtype = unsafe { GetDriveTypeW(wide.as_ptr()) };
        let is_network = dtype == DRIVE_REMOTE;
        let (kind, is_removable) = match dtype {
            DRIVE_REMOVABLE => ("USB-накопитель".to_string(), true),
            DRIVE_REMOTE => ("Сетевой диск".to_string(), false),
            DRIVE_CDROM => ("Оптический привод".to_string(), true),
            _ => ("Локальный диск".to_string(), false),
        };

        // Never stall fast startup on offline DRIVE_REMOTE probes
        if is_network && !probe_remote {
            drives.push(DriveInfo {
                letter,
                path: root,
                label: "Сетевой диск".to_string(),
                fs_name: "SMB".to_string(),
                kind,
                is_removable,
                is_network,
                total_bytes: 0,
                free_bytes: 0,
                used_pct: 0,
            });
            continue;
        }

        let mut free_avail = 0u64;
        let mut total = 0u64;
        let mut total_free = 0u64;
        let ok_space = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut free_avail,
                &mut total,
                &mut total_free,
            )
        };
        if (ok_space == 0 || total == 0) && !is_network {
            // Skip empty removable/optical slots with no media inserted
            continue;
        }

        let mut vol_buf = [0u16; 128];
        let mut fs_buf = [0u16; 64];
        let mut max_comp = 0u32;
        let mut flags = 0u32;
        let ok_vol = unsafe {
            GetVolumeInformationW(
                wide.as_ptr(),
                vol_buf.as_mut_ptr(),
                vol_buf.len() as u32,
                std::ptr::null_mut(),
                &mut max_comp,
                &mut flags,
                fs_buf.as_mut_ptr(),
                fs_buf.len() as u32,
            )
        };

        let label = if ok_vol != 0 {
            let s = wide_buf_to_string(&vol_buf);
            if s.is_empty() {
                if is_network {
                    "Сетевой диск".to_string()
                } else if ch == 'C' {
                    "Система".to_string()
                } else {
                    "Локальный диск".to_string()
                }
            } else {
                s
            }
        } else if is_network {
            "Сетевой диск".to_string()
        } else {
            "Диск".to_string()
        };

        let fs_name = if ok_vol != 0 {
            let s = wide_buf_to_string(&fs_buf);
            if s.is_empty() {
                if is_network { "SMB".to_string() } else { "NTFS".to_string() }
            } else {
                s
            }
        } else if is_network {
            "SMB".to_string()
        } else {
            "NTFS".to_string()
        };

        let used_pct = if total > 0 {
            let used = total.saturating_sub(total_free);
            ((used as f64 / total as f64) * 100.0)
                .round()
                .clamp(0.0, 100.0) as u8
        } else {
            0
        };

        drives.push(DriveInfo {
            letter,
            path: root,
            label,
            fs_name,
            kind,
            is_removable,
            is_network,
            total_bytes: total,
            free_bytes: total_free,
            used_pct,
        });
    }
    drives
}

/// Fast drive list for startup bootstrap: queries local disks immediately and includes remote
/// drives without blocking on offline SMB `GetDiskFreeSpaceExW` timeouts.
pub fn list_drives_fast() -> Vec<DriveInfo> {
    list_drives_inner(false)
}

/// Full drive list including remote drive free/total capacity probes.
pub fn list_drives() -> Vec<DriveInfo> {
    list_drives_inner(true)
}

pub fn list_system_folders() -> Vec<SystemFolder> {
    let specs: [(&str, &str, Option<PathBuf>); 6] = [
        ("desktop", "Рабочий стол", dirs::desktop_dir()),
        ("downloads", "Загрузки", dirs::download_dir()),
        ("documents", "Документы", dirs::document_dir()),
        ("pictures", "Изображения", dirs::picture_dir()),
        ("music", "Музыка", dirs::audio_dir()),
        ("videos", "Видео", dirs::video_dir()),
    ];

    specs
        .into_iter()
        .filter_map(|(key, label, opt)| {
            let p = opt?;
            if p.exists() {
                Some(SystemFolder {
                    key: key.to_string(),
                    label: label.to_string(),
                    path: p.to_string_lossy().into_owned(),
                })
            } else {
                None
            }
        })
        .collect()
}

pub fn classify_kind(ext: &str) -> &'static str {
    match ext {
        "rs" | "c" | "cpp" | "h" | "hpp" | "go" | "py" | "js" | "ts" | "tsx" | "jsx" | "java"
        | "kt" | "kts" | "cs" | "swift" | "php" | "rb" | "lua" | "sql" | "html" | "css" | "scss" => "code",
        "json" | "toml" | "yaml" | "yml" | "xml" | "ini" | "env" | "cfg" | "conf" | "lock" => "config",
        "ps1" | "bat" | "cmd" | "sh" | "bash" | "zsh" => "script",
        "zip" | "rar" | "7z" | "tar" | "gz" | "xz" | "bz2" | "zst" => "archive",
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "ico" | "svg" | "avif" => "image",
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "mp3" | "flac" | "wav" | "ogg" | "m4a" => "media",
        "exe" | "msi" | "dll" | "sys" | "apk" | "iso" | "bin" | "ttf" | "otf" | "woff2" => "bin",
        _ => "doc",
    }
}

pub fn read_directory(path_str: &str, show_hidden: bool) -> Result<DirListing, String> {
    let path = PathBuf::from(path_str);
    if !path.exists() {
        return Err(format!("Путь не найден: {path_str}"));
    }
    if !path.is_dir() {
        return Err(format!("Это не папка: {path_str}"));
    }

    let raw_entries: Vec<fs::DirEntry> = fs::read_dir(&path)
        .map_err(|e| format!("Не удалось открыть папку: {e}"))?
        .filter_map(Result::ok)
        .collect();

    let entries: Vec<FsEntry> = raw_entries
        .into_par_iter()
        .filter_map(|de| {
            let meta = de.metadata().ok()?;
            let attrs = meta.file_attributes();
            let is_hidden = (attrs & FILE_ATTRIBUTE_HIDDEN) != 0;
            let is_system = (attrs & FILE_ATTRIBUTE_SYSTEM) != 0;
            if !show_hidden && (is_hidden || is_system) {
                return None;
            }

            let name = de.file_name().to_string_lossy().into_owned();
            let full = de.path();
            let is_dir = meta.is_dir();
            let ext = if is_dir {
                String::new()
            } else {
                full.extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_lowercase()
            };
            let kind = if is_dir {
                "folder".to_string()
            } else {
                classify_kind(&ext).to_string()
            };
            let size = if is_dir { 0 } else { meta.len() };

            let (modified_ms, modified_str) = meta
                .modified()
                .ok()
                .and_then(|st| st.duration_since(UNIX_EPOCH).ok())
                .map(|dur| {
                    let ms = dur.as_millis() as i64;
                    let dt: DateTime<Local> =
                        DateTime::from_timestamp_millis(ms).unwrap_or_default().into();
                    (ms, dt.format("%d.%m.%Y %H:%M").to_string())
                })
                .unwrap_or((0, String::new()));

            let (created_ms, created_str) = meta
                .created()
                .ok()
                .and_then(|st| st.duration_since(UNIX_EPOCH).ok())
                .map(|dur| {
                    let ms = dur.as_millis() as i64;
                    let dt: DateTime<Local> =
                        DateTime::from_timestamp_millis(ms).unwrap_or_default().into();
                    (ms, dt.format("%d.%m.%Y %H:%M").to_string())
                })
                .unwrap_or((0, String::new()));

            let readonly = meta.permissions().readonly();
            let mut attr_s = String::new();
            if is_dir { attr_s.push('D'); }
            if readonly { attr_s.push('R'); }
            if is_hidden { attr_s.push('H'); }
            if is_system { attr_s.push('S'); }
            if (attrs & 0x20) != 0 { attr_s.push('A'); }
            if attr_s.is_empty() { attr_s.push('—'); }

            Some(FsEntry {
                name,
                path: full.to_string_lossy().into_owned(),
                is_dir,
                ext,
                kind,
                size,
                modified_ms,
                modified_str,
                created_ms,
                created_str,
                attributes_str: attr_s,
                is_hidden,
                readonly,
            })
        })
        .collect();

    let canonical = path.to_string_lossy().into_owned();
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| canonical.trim_end_matches('\\').to_string());

    let parent = path
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .filter(|p| !p.is_empty() && p != &canonical);

    let (drive_letter, drive_free_bytes) = get_drive_free_for_path(&canonical);

    Ok(DirListing {
        path: canonical,
        name,
        parent,
        entries,
        drive_free_bytes,
        drive_letter,
    })
}

fn get_drive_free_for_path(path: &str) -> (Option<String>, Option<u64>) {
    let bytes = path.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' {
        let ch = (bytes[0] as char).to_ascii_uppercase();
        let letter = format!("{ch}:");
        let root = format!("{ch}:\\");
        let wide = to_wide_null(&root);
        let mut avail = 0u64;
        let mut total = 0u64;
        let mut free = 0u64;
        let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut total, &mut free) };
        if ok != 0 {
            return (Some(letter), Some(free));
        }
    }
    (None, None)
}

pub fn unique_target_path(dir: &Path, desired_name: &str) -> PathBuf {
    let direct = dir.join(desired_name);
    if !direct.exists() {
        return direct;
    }
    let p = Path::new(desired_name);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| desired_name.to_string());
    let ext = p
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();

    for idx in 1..10000 {
        let suffix = if idx == 1 {
            " — копия".to_string()
        } else {
            format!(" — копия ({idx})")
        };
        let cand = dir.join(format!("{stem}{suffix}{ext}"));
        if !cand.exists() {
            return cand;
        }
    }
    dir.join(format!("{stem}_copy{ext}"))
}

pub fn create_folder(parent: &str, name: &str) -> Result<String, String> {
    let clean = validate_single_name(name)?;
    let parent_path = Path::new(parent);
    if !parent_path.is_dir() {
        return Err("Родительская папка недоступна".into());
    }
    let target = unique_target_path(parent_path, &clean);
    fs::create_dir(&target).map_err(|e| format!("Не удалось создать папку: {e}"))?;
    Ok(target.to_string_lossy().into_owned())
}

pub fn create_file(parent: &str, name: &str, content: &str) -> Result<String, String> {
    let clean = validate_single_name(name)?;
    let parent_path = Path::new(parent);
    if !parent_path.is_dir() {
        return Err("Родительская папка недоступна".into());
    }
    let target = unique_target_path(parent_path, &clean);
    fs::write(&target, content).map_err(|e| format!("Не удалось создать файл: {e}"))?;
    Ok(target.to_string_lossy().into_owned())
}

pub fn rename_item(old_path: &str, new_name: &str) -> Result<String, String> {
    let clean = validate_single_name(new_name)?;
    let src = Path::new(old_path);
    if !src.exists() {
        return Err("Исходный файл или папка не найдены".into());
    }
    let parent = src.parent().ok_or("Невозможно переименовать корень")?;
    let dst = parent.join(&clean);
    let same_ci = dst
        .to_string_lossy()
        .eq_ignore_ascii_case(&src.to_string_lossy());
    if dst.exists() && !same_ci {
        return Err(format!("Элемент «{clean}» уже существует"));
    }
    fs::rename(src, &dst).map_err(|e| format!("Ошибка переименования: {e}"))?;
    Ok(dst.to_string_lossy().into_owned())
}

/// Unlike fs::rename, never replace an existing target, even if it appeared
/// after the preflight or while we were rolling back an earlier move.
fn move_without_replace(src: &Path, dst: &Path) -> std::io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;

    let from = to_wide_null(&src.to_string_lossy());
    let to = to_wide_null(&dst.to_string_lossy());
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

pub fn rename_batch(paths: &[String], base: &str) -> Result<Vec<PathBuf>, String> {
    rename_batch_with(paths, base, move_without_replace)
}

// The caller supplies pane order, never selection order. Plan every name
// before moving anything; only stage sources that block another target.
fn rename_batch_with(
    paths: &[String],
    base: &str,
    mut move_item: impl FnMut(&Path, &Path) -> std::io::Result<()>,
) -> Result<Vec<PathBuf>, String> {
    use std::collections::HashSet;
    let base = validate_single_name(base)?;
    let parent = paths
        .first()
        .and_then(|p| Path::new(p).parent())
        .filter(|p| p.is_absolute() && paths.len() >= 2)
        .ok_or("Выберите несколько элементов в одной папке")?;
    let sources: HashSet<&Path> = paths.iter().map(Path::new).collect();
    if sources.len() != paths.len() {
        return Err("Повторяющийся путь в выделении".into());
    }
    let mut targets = Vec::with_capacity(paths.len());
    for (i, path) in paths.iter().enumerate() {
        let src = Path::new(path);
        if path.contains('\0') || src.parent() != Some(parent) || src.file_name().is_none() {
            return Err("Выберите элементы из одной папки".into());
        }
        let meta =
            fs::symlink_metadata(src).map_err(|e| format!("Не удалось проверить «{path}»: {e}"))?;
        let mut name = format!("{base} ({})", i + 1);
        if !meta.is_dir()
            && let Some(ext) = src.extension()
        {
            name.push('.');
            name.push_str(&ext.to_string_lossy());
        }
        if name.encode_utf16().count() > 255 {
            return Err(format!("Слишком длинное имя: «{name}»"));
        }
        let dst = parent.join(validate_single_name(&name)?);
        if !sources.contains(dst.as_path()) {
            match fs::symlink_metadata(&dst) {
                Ok(_) => return Err(format!("Элемент «{name}» уже существует")),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("Не удалось проверить «{name}»: {e}")),
            }
        }
        targets.push(dst);
    }

    let target_set: HashSet<&Path> = targets.iter().map(PathBuf::as_path).collect();
    let mut moves = Vec::new();
    let mut final_moves = Vec::new();
    for (i, (path, dst)) in paths.iter().zip(&targets).enumerate() {
        let mut src = PathBuf::from(path);
        if &src == dst {
            continue;
        }
        if target_set.contains(src.as_path()) {
            let tmp = parent.join(format!(".rika-rename-{}-{i}.tmp", std::process::id()));
            moves.push((src, tmp.clone()));
            src = tmp;
        }
        final_moves.push((src, dst.clone()));
    }
    moves.extend(final_moves);
    for (i, (src, dst)) in moves.iter().enumerate() {
        if let Err(e) = move_item(src, dst) {
            let mut msg = format!("Не удалось переименовать «{}»: {e}", src.display());
            // Never undo a staging move if the preceding rollback failed:
            // that temporary path may now belong to an unrelated file.
            let mut blocked = HashSet::new();
            for (old, new) in moves[..i].iter().rev() {
                if blocked.contains(new) {
                    continue;
                }
                if move_item(new, old).is_err() {
                    blocked.insert(old);
                    msg.push_str(&format!(
                        " Не удалось вернуть «{}» в «{}».",
                        new.display(),
                        old.display()
                    ));
                }
            }
            return Err(msg);
        }
    }
    Ok(targets)
}

#[allow(dead_code)]
pub fn delete_to_trash(paths: &[String]) -> Result<usize, String> {
    if paths.is_empty() {
        return Ok(0);
    }
    trash::delete_all(paths).map_err(|e| format!("Не удалось удалить в корзину: {e}"))?;
    Ok(paths.len())
}

#[derive(Debug, Clone, Copy)]
pub struct TransferProgress<'a> {
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub current_name: &'a str,
}

const PROGRESS_CONTINUE: u32 = 0;
const MAX_MEASURE_DIR_DEPTH: usize = 256;

fn to_win_wide_path(path: &Path) -> Vec<u16> {
    let raw_wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    // Prepend \\?\ verbatim prefix for long absolute paths (>= 248 UTF-16 units)
    // so CopyFileExW handles >MAX_PATH paths just like std::fs::copy.
    if raw_wide.len() >= 248 {
        let s = path.to_string_lossy();
        if !s.starts_with(r"\\?\") && !s.starts_with(r"\\.\") {
            let norm = s.replace('/', "\\");
            let verbatim = if let Some(unc) = norm.strip_prefix(r"\\") {
                Some(format!(r"\\?\UNC\{unc}"))
            } else if norm.len() >= 3
                && norm.as_bytes()[0].is_ascii_alphabetic()
                && norm.as_bytes()[1] == b':'
                && norm.as_bytes()[2] == b'\\'
            {
                Some(format!(r"\\?\{norm}"))
            } else {
                None
            };
            if let Some(v) = verbatim {
                return std::ffi::OsStr::new(&v)
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();
            }
        }
    }
    raw_wide.into_iter().chain(std::iter::once(0)).collect()
}

fn measure_dir_bytes(dir: &Path, depth: usize) -> u64 {
    if depth >= MAX_MEASURE_DIR_DEPTH {
        return 1;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return 1;
    };
    let mut total = 0u64;
    let mut had_copied_child = false;
    for entry in entries.filter_map(Result::ok) {
        let Ok(ty) = entry.file_type() else {
            continue;
        };
        if ty.is_symlink() {
            continue;
        }
        if ty.is_dir() {
            had_copied_child = true;
            total = total.saturating_add(measure_dir_bytes(&entry.path(), depth + 1));
        } else if ty.is_file() {
            had_copied_child = true;
            let sz = entry.metadata().map(|m| m.len()).unwrap_or(0);
            total = total.saturating_add(sz.max(1));
        }
    }
    if !had_copied_child {
        total = total.saturating_add(1);
    }
    total
}

fn measure_path_bytes(path: &Path) -> u64 {
    // Follow top-level symlinks (matching `src.exists()` / `src.is_dir()` / `CopyFileExW`),
    // while `measure_dir_bytes` skips nested symlinks (matching `copy_dir_recursive_with_progress`).
    let Ok(meta) = fs::metadata(path) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len().max(1);
    }
    if meta.is_dir() {
        return measure_dir_bytes(path, 0).max(1);
    }
    0
}

struct CopyProgressCtx<'a, F: FnMut(TransferProgress<'_>)> {
    base_done: u64,
    file_expected: u64,
    total_bytes: u64,
    name: &'a str,
    last_file_bytes: u64,
    emitted_any: bool,
    on_progress: &'a mut F,
}

unsafe extern "system" fn copy_progress_routine<F: FnMut(TransferProgress<'_>)>(
    _total_file_size: i64,
    total_bytes_transferred: i64,
    _stream_size: i64,
    _stream_bytes_transferred: i64,
    _dw_stream_number: u32,
    dw_callback_reason: LPPROGRESS_ROUTINE_CALLBACK_REASON,
    _h_source_file: HANDLE,
    _h_destination_file: HANDLE,
    lp_data: *const core::ffi::c_void,
) -> u32 {
    if lp_data.is_null() {
        return PROGRESS_CONTINUE;
    }
    if dw_callback_reason != CALLBACK_CHUNK_FINISHED
        && dw_callback_reason != CALLBACK_STREAM_SWITCH
    {
        return PROGRESS_CONTINUE;
    }
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let ctx = unsafe { &mut *(lp_data as *mut CopyProgressCtx<'_, F>) };
        let transferred = (total_bytes_transferred.max(0) as u64).min(ctx.file_expected);
        if transferred == 0 && ctx.emitted_any {
            return;
        }
        ctx.last_file_bytes = ctx.last_file_bytes.max(transferred);
        ctx.emitted_any = true;
        let cur_done = ctx
            .base_done
            .saturating_add(ctx.last_file_bytes)
            .min(ctx.total_bytes);
        (ctx.on_progress)(TransferProgress {
            done_bytes: cur_done,
            total_bytes: ctx.total_bytes,
            current_name: ctx.name,
        });
    }));
    PROGRESS_CONTINUE
}

fn copy_file_with_progress<F: FnMut(TransferProgress<'_>)>(
    src: &Path,
    dst: &Path,
    done_bytes: &mut u64,
    total_bytes: u64,
    on_progress: &mut F,
) -> Result<(), String> {
    let name = src
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let file_expected = fs::metadata(src).map(|m| m.len().max(1)).unwrap_or(1);
    let base_done = *done_bytes;

    let src_w = to_win_wide_path(src);
    let dst_w = to_win_wide_path(dst);

    let mut ctx = CopyProgressCtx {
        base_done,
        file_expected,
        total_bytes,
        name: &name,
        last_file_bytes: 0,
        emitted_any: false,
        on_progress,
    };
    let ctx_ptr: *mut CopyProgressCtx<'_, F> = &mut ctx;

    // Win32 CopyFileExW preserves LastWriteTime, file attributes (Hidden/ReadOnly/System), ADS,
    // sparse/compression flags, and kernel/SMB server-side copy optimizations; on failure Windows
    // closes its handles and removes the partial destination file automatically.
    let ok = unsafe {
        CopyFileExW(
            src_w.as_ptr(),
            dst_w.as_ptr(),
            Some(copy_progress_routine::<F>),
            ctx_ptr as *const core::ffi::c_void,
            std::ptr::null_mut(),
            0,
        )
    };
    if ok == 0 {
        let err = std::io::Error::last_os_error();
        let _ = fs::remove_file(dst);
        return Err(err.to_string());
    }

    *done_bytes = base_done.saturating_add(file_expected).min(total_bytes);
    if !ctx.emitted_any || ctx.last_file_bytes < file_expected {
        (ctx.on_progress)(TransferProgress {
            done_bytes: *done_bytes,
            total_bytes,
            current_name: &name,
        });
    }
    Ok(())
}

fn copy_dir_recursive_with_progress<F: FnMut(TransferProgress<'_>)>(
    src: &Path,
    dst: &Path,
    done_bytes: &mut u64,
    total_bytes: u64,
    on_progress: &mut F,
) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    let mut had_copied_child = false;
    for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let ty = entry.file_type().map_err(|e| e.to_string())?;
        if ty.is_symlink() {
            continue;
        }
        let target = dst.join(entry.file_name());
        if ty.is_dir() {
            had_copied_child = true;
            copy_dir_recursive_with_progress(
                &entry.path(),
                &target,
                done_bytes,
                total_bytes,
                on_progress,
            )?;
        } else if ty.is_file() {
            had_copied_child = true;
            copy_file_with_progress(&entry.path(), &target, done_bytes, total_bytes, on_progress)?;
        }
    }
    if !had_copied_child {
        let name = src
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        *done_bytes = done_bytes.saturating_add(1).min(total_bytes);
        on_progress(TransferProgress {
            done_bytes: *done_bytes,
            total_bytes,
            current_name: &name,
        });
    }
    Ok(())
}

fn normalize_path_key(p: &Path) -> String {
    let resolved = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let s = resolved.to_string_lossy().replace('/', "\\");
    let stripped = if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        s
    };
    let lower = stripped.to_lowercase();
    if lower.len() > 3 {
        lower.trim_end_matches('\\').to_string()
    } else {
        lower
    }
}

fn is_same_or_subpath_ci(ancestor: &Path, candidate: &Path) -> bool {
    let anc = normalize_path_key(ancestor);
    let cand = normalize_path_key(candidate);
    if cand == anc {
        return true;
    }
    let prefix = if anc.ends_with('\\') {
        anc
    } else {
        format!("{anc}\\")
    };
    cand.starts_with(&prefix)
}

fn copy_entry_to_dst<F: FnMut(TransferProgress<'_>)>(
    src: &Path,
    dst: &Path,
    fname: &str,
    is_move_label: bool,
    done_bytes: &mut u64,
    total_bytes: u64,
    on_progress: &mut F,
) -> Result<(), String> {
    if src.is_dir() {
        if let Err(e) =
            copy_dir_recursive_with_progress(src, dst, done_bytes, total_bytes, on_progress)
        {
            let _ = fs::remove_dir_all(dst);
            let verb = if is_move_label { "перенести" } else { "скопировать" };
            return Err(format!("Не удалось {verb} папку «{fname}»: {e}"));
        }
    } else if let Err(e) = copy_file_with_progress(src, dst, done_bytes, total_bytes, on_progress) {
        let _ = fs::remove_file(dst);
        if is_move_label {
            return Err(format!("Не удалось перенести файл «{fname}»: {e}"));
        }
        return Err(e);
    }
    Ok(())
}

#[allow(dead_code)]
pub fn copy_or_move_items(
    sources: &[String],
    target_dir: &str,
    is_move: bool,
) -> Result<Vec<String>, String> {
    copy_or_move_items_with_progress(sources, target_dir, is_move, |_| {})
}

pub fn copy_or_move_items_with_progress<F: FnMut(TransferProgress<'_>)>(
    sources: &[String],
    target_dir: &str,
    is_move: bool,
    mut on_progress: F,
) -> Result<Vec<String>, String> {
    let dst_root = Path::new(target_dir);
    if !dst_root.is_dir() {
        return Err("Целевая папка недоступна".into());
    }
    let dst_key = normalize_path_key(dst_root);
    let mut created = Vec::new();

    let mut valid_items: Vec<(&Path, String)> = Vec::with_capacity(sources.len());
    for s in sources {
        let src = Path::new(s);
        if !src.exists() {
            continue;
        }
        let fname = src
            .file_name()
            .ok_or("Некорректный путь источника")?
            .to_string_lossy()
            .into_owned();

        // Case-insensitive guard against copying/moving a folder into itself or a descendant
        if src.is_dir() && is_same_or_subpath_ci(src, dst_root) {
            return Err(format!("Нельзя перенести «{fname}» внутрь самой себя"));
        }
        valid_items.push((src, fname));
    }

    if is_move {
        // Fast O(1) pass: try instant same-volume `fs::rename` BEFORE walking any directory trees.
        let mut cross_drive: Vec<(&Path, String, PathBuf)> = Vec::new();
        let total_items = valid_items.len().max(1) as u64;
        let mut instant_done = 0u64;
        let mut last_renamed_name = String::new();

        for (src, fname) in valid_items {
            // Skip no-op move into the item's own parent directory
            if let Some(src_parent) = src.parent()
                && normalize_path_key(src_parent) == dst_key
            {
                created.push(src.to_string_lossy().into_owned());
                instant_done += 1;
                last_renamed_name = fname;
                continue;
            }

            let dst = unique_target_path(dst_root, &fname);
            if fs::rename(src, &dst).is_ok() {
                created.push(dst.to_string_lossy().into_owned());
                instant_done += 1;
                last_renamed_name = fname;
            } else {
                cross_drive.push((src, fname, dst));
            }
        }

        if cross_drive.is_empty() {
            if instant_done > 0 {
                on_progress(TransferProgress {
                    done_bytes: instant_done.min(total_items),
                    total_bytes: total_items,
                    current_name: &last_renamed_name,
                });
            }
            return Ok(created);
        }

        // Only walk & measure items that actually require cross-volume copy + delete.
        let total_bytes: u64 = cross_drive
            .iter()
            .map(|(src, _, _)| measure_path_bytes(src))
            .sum::<u64>()
            .max(1);
        let mut done_bytes: u64 = 0;

        for (src, fname, dst) in cross_drive {
            let dst = if dst.exists() {
                unique_target_path(dst_root, &fname)
            } else {
                dst
            };
            copy_entry_to_dst(
                src,
                &dst,
                &fname,
                true,
                &mut done_bytes,
                total_bytes,
                &mut on_progress,
            )?;
            if src.is_dir() {
                fs::remove_dir_all(src).map_err(|e| {
                    format!("Скопировано, но не удалось удалить исходную папку «{fname}»: {e}")
                })?;
            } else {
                fs::remove_file(src).map_err(|e| {
                    format!("Скопировано, но не удалось удалить исходный файл «{fname}»: {e}")
                })?;
            }
            created.push(dst.to_string_lossy().into_owned());
        }
        return Ok(created);
    }

    let total_bytes: u64 = valid_items
        .iter()
        .map(|(src, _)| measure_path_bytes(src))
        .sum::<u64>()
        .max(1);
    let mut done_bytes: u64 = 0;

    for (src, fname) in valid_items {
        let dst = unique_target_path(dst_root, &fname);
        copy_entry_to_dst(
            src,
            &dst,
            &fname,
            false,
            &mut done_bytes,
            total_bytes,
            &mut on_progress,
        )?;
        created.push(dst.to_string_lossy().into_owned());
    }
    Ok(created)
}

#[allow(dead_code)]
pub fn duplicate_items(paths: &[String]) -> Result<Vec<String>, String> {
    duplicate_items_with_progress(paths, |_| {})
}

pub fn duplicate_items_with_progress<F: FnMut(TransferProgress<'_>)>(
    paths: &[String],
    mut on_progress: F,
) -> Result<Vec<String>, String> {
    let mut jobs: Vec<(&Path, &Path, String)> = Vec::with_capacity(paths.len());
    for s in paths {
        let src = Path::new(s);
        if !src.exists() {
            continue;
        }
        if let Some(parent) = src.parent() {
            if !parent.is_dir() {
                return Err("Целевая папка недоступна".into());
            }
            let fname = src
                .file_name()
                .ok_or("Некорректный путь источника")?
                .to_string_lossy()
                .into_owned();
            jobs.push((src, parent, fname));
        }
    }

    // Single measurement pass across all duplicated items (no double WalkDir).
    let total_bytes: u64 = jobs
        .iter()
        .map(|(src, _, _)| measure_path_bytes(src))
        .sum::<u64>()
        .max(1);
    let mut done_bytes: u64 = 0;
    let mut out = Vec::with_capacity(jobs.len());

    for (src, parent, fname) in jobs {
        let dst = unique_target_path(parent, &fname);
        copy_entry_to_dst(
            src,
            &dst,
            &fname,
            false,
            &mut done_bytes,
            total_bytes,
            &mut on_progress,
        )?;
        out.push(dst.to_string_lossy().into_owned());
    }
    Ok(out)
}

#[allow(dead_code)]
pub fn move_to_new_folder(paths: &[String], parent_dir: &str) -> Result<String, String> {
    move_to_new_folder_with_progress(paths, parent_dir, |_| {})
}

pub fn move_to_new_folder_with_progress<F: FnMut(TransferProgress<'_>)>(
    paths: &[String],
    parent_dir: &str,
    on_progress: F,
) -> Result<String, String> {
    if paths.is_empty() {
        return Err("Ничего не выбрано".into());
    }
    let base_name = if paths.len() == 1 {
        let stem = Path::new(&paths[0])
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Новая папка".into());
        format!("{stem} (папка)")
    } else {
        format!("Подборка ({})", paths.len())
    };
    let folder = create_folder(parent_dir, &base_name)?;
    copy_or_move_items_with_progress(paths, &folder, true, on_progress)?;
    Ok(folder)
}

#[derive(Debug, Clone, Serialize)]
pub struct UserHomeInfo {
    pub name: String,
    pub path: String,
}

pub fn get_user_home() -> Option<UserHomeInfo> {
    let p = dirs::home_dir()?;
    let name = p
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Пользователь".to_string());
    Some(UserHomeInfo {
        name,
        path: p.to_string_lossy().into_owned(),
    })
}

fn is_noisy_search_dir(name_lc: &str) -> bool {
    matches!(
        name_lc,
        "$recycle.bin"
            | "system volume information"
            | "winsxs"
            | "servicing"
            | "installer"
            | "assembly"
            | "node_modules"
            | ".git"
            | ".hg"
            | ".svn"
            | "__pycache__"
            | "cache"
            | "code cache"
            | "gpucache"
            | "shadercache"
            | "dawncache"
            | "crashpad"
            | "temp"
            | "tmp"
            | "inetcache"
    )
}

fn dir_search_priority(name_lc: &str) -> u8 {
    match name_lc {
        "users" | "projects" | "desktop" | "downloads" | "documents" | "pictures" | "videos"
        | "music" => 0,
        "windows" | "program files" | "program files (x86)" | "programdata" | "msys64"
        | "appdata" => 2,
        _ => 1,
    }
}

fn matches_search_tokens(name: &str, tokens: &[String], case_sensitive: bool) -> bool {
    if case_sensitive {
        tokens.iter().all(|t| name.contains(t.as_str()))
    } else {
        let lc = name.to_lowercase();
        tokens.iter().all(|t| lc.contains(t.as_str()))
    }
}

#[cfg(test)]
pub fn search_directory(
    root_str: &str,
    query: &str,
    show_hidden: bool,
    case_sensitive: bool,
) -> Result<Vec<FsEntry>, String> {
    let dummy = std::sync::atomic::AtomicU64::new(1);
    search_directory_cancelable(root_str, query, show_hidden, case_sensitive, &dummy, 1)
}

pub fn search_directory_cancelable(
    root_str: &str,
    query: &str,
    show_hidden: bool,
    case_sensitive: bool,
    cancel_gen: &std::sync::atomic::AtomicU64,
    my_gen: u64,
) -> Result<Vec<FsEntry>, String> {
    use std::collections::{HashSet, VecDeque};
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }

    let tokens: Vec<String> = q
        .split_whitespace()
        .map(|part| {
            if case_sensitive {
                part.to_string()
            } else {
                part.to_lowercase()
            }
        })
        .filter(|s| !s.is_empty())
        .collect();
    if tokens.is_empty() {
        return Ok(Vec::new());
    }

    let mut queue: VecDeque<(PathBuf, usize)> = VecDeque::new();
    let mut seen_dirs: HashSet<String> = HashSet::new();

    if root_str == "__PC__" {
        // Prioritize user's primary folders first, then all local fixed drives
        let mut seeds: Vec<PathBuf> = Vec::new();
        if let Some(d) = dirs::desktop_dir() { seeds.push(d); }
        if let Some(d) = dirs::download_dir() { seeds.push(d); }
        if let Some(d) = dirs::document_dir() { seeds.push(d); }
        if let Some(d) = dirs::picture_dir() { seeds.push(d); }
        if let Some(d) = dirs::home_dir() { seeds.push(d); }
        for drv in list_drives_fast() {
            if !drv.is_network {
                seeds.push(PathBuf::from(drv.path));
            }
        }
        for seed in seeds {
            if seed.is_dir() {
                let key = seed.to_string_lossy().to_ascii_lowercase();
                if seen_dirs.insert(key) {
                    queue.push_back((seed, 0));
                }
            }
        }
    } else {
        let root = PathBuf::from(root_str);
        if !root.is_dir() {
            return Err("Папка для поиска недоступна".into());
        }
        seen_dirs.insert(root.to_string_lossy().to_ascii_lowercase());
        queue.push_back((root, 0));
    }

    let mut out = Vec::new();
    let mut seen_results: HashSet<String> = HashSet::new();
    let mut visited = 0usize;
    const MAX_DEPTH: usize = 10;
    const MAX_VISITED: usize = 250_000;
    const MAX_RESULTS: usize = 300;
    let deadline = Instant::now() + Duration::from_millis(4000);

    while let Some((dir, depth)) = queue.pop_front() {
        if out.len() >= MAX_RESULTS || visited >= MAX_VISITED || Instant::now() >= deadline {
            break;
        }
        if cancel_gen.load(Ordering::Relaxed) != my_gen {
            break;
        }

        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };

        let mut child_dirs: Vec<(u8, PathBuf)> = Vec::new();
        for entry_res in rd {
            visited += 1;
            if visited & 255 == 0
                && (cancel_gen.load(Ordering::Relaxed) != my_gen || Instant::now() >= deadline)
            {
                break;
            }
            if visited > MAX_VISITED || out.len() >= MAX_RESULTS {
                break;
            }
            let Ok(entry) = entry_res else {
                continue;
            };
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }

            let name = entry.file_name().to_string_lossy().into_owned();
            let name_lc = name.to_lowercase();
            let full = entry.path();
            let is_dir = ft.is_dir();

            let matched = matches_search_tokens(&name, &tokens, case_sensitive);

            // Only fetch metadata when needed (matched, or checking hidden attrs on subdirs)
            if is_dir && depth < MAX_DEPTH && !is_noisy_search_dir(&name_lc) {
                let mut skip_dir = false;
                if !show_hidden {
                    if name.starts_with('.') {
                        skip_dir = true;
                    } else if let Ok(meta) = entry.metadata() {
                        let attrs = meta.file_attributes();
                        if (attrs & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM)) != 0 {
                            skip_dir = true;
                        }
                    }
                }
                if !skip_dir {
                    let key = full.to_string_lossy().to_ascii_lowercase();
                    if seen_dirs.insert(key) {
                        let prio = if depth <= 1 {
                            dir_search_priority(&name_lc)
                        } else {
                            1
                        };
                        child_dirs.push((prio, full.clone()));
                    }
                }
            }

            if !matched {
                continue;
            }

            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let attrs = meta.file_attributes();
            let is_hidden = (attrs & FILE_ATTRIBUTE_HIDDEN) != 0;
            let is_system = (attrs & FILE_ATTRIBUTE_SYSTEM) != 0;
            if !show_hidden && (is_hidden || is_system) {
                continue;
            }

            let full_str = full.to_string_lossy().into_owned();
            if !seen_results.insert(full_str.to_ascii_lowercase()) {
                continue;
            }

            let ext = if is_dir {
                String::new()
            } else {
                full.extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_lowercase()
            };
            let kind = if is_dir {
                "folder".to_string()
            } else {
                classify_kind(&ext).to_string()
            };
            let size = if is_dir { 0 } else { meta.len() };
            let (modified_ms, modified_str) = meta
                .modified()
                .ok()
                .and_then(|st| st.duration_since(UNIX_EPOCH).ok())
                .map(|dur| {
                    let ms = dur.as_millis() as i64;
                    let dt: DateTime<Local> =
                        DateTime::from_timestamp_millis(ms).unwrap_or_default().into();
                    (ms, dt.format("%d.%m.%Y %H:%M").to_string())
                })
                .unwrap_or((0, String::new()));
            let (created_ms, created_str) = meta
                .created()
                .ok()
                .and_then(|st| st.duration_since(UNIX_EPOCH).ok())
                .map(|dur| {
                    let ms = dur.as_millis() as i64;
                    let dt: DateTime<Local> =
                        DateTime::from_timestamp_millis(ms).unwrap_or_default().into();
                    (ms, dt.format("%d.%m.%Y %H:%M").to_string())
                })
                .unwrap_or((0, String::new()));
            let readonly = meta.permissions().readonly();
            let mut attr_s = String::new();
            if is_dir { attr_s.push('D'); }
            if readonly { attr_s.push('R'); }
            if is_hidden { attr_s.push('H'); }
            if is_system { attr_s.push('S'); }
            if (attrs & 0x20) != 0 { attr_s.push('A'); }
            if attr_s.is_empty() { attr_s.push('—'); }

            out.push(FsEntry {
                name,
                path: full_str,
                is_dir,
                ext,
                kind,
                size,
                modified_ms,
                modified_str,
                created_ms,
                created_str,
                attributes_str: attr_s,
                is_hidden,
                readonly,
            });
        }

        if depth <= 1 && child_dirs.len() > 1 {
            child_dirs.sort_by_key(|(prio, _)| *prio);
        }
        for (_, sub) in child_dirs {
            queue.push_back((sub, depth + 1));
        }
    }

    Ok(out)
}

#[derive(Debug, Clone, Serialize)]
pub struct TrashEntry {
    pub trash_id: String,
    pub original_parent: String,
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub ext: String,
    pub kind: String,
    pub size: u64,
    pub modified_ms: i64,
    pub modified_str: String,
    pub created_ms: i64,
    pub created_str: String,
    pub attributes_str: String,
    pub is_hidden: bool,
    pub readonly: bool,
}

pub fn list_recycle_bin() -> Result<Vec<TrashEntry>, String> {
    let items = trash::os_limited::list()
        .map_err(|e| format!("Не удалось прочитать Корзину Windows: {e}"))?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let trash_id = item.id.to_string_lossy().into_owned();
        let name = item.name.to_string_lossy().into_owned();
        let original_parent = item.original_parent.to_string_lossy().into_owned();
        let meta = fs::metadata(Path::new(&item.id)).ok();
        let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
        let size = if is_dir {
            0
        } else {
            meta.as_ref().map(|m| m.len()).unwrap_or(0)
        };
        let ext = if is_dir {
            String::new()
        } else {
            Path::new(&name)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_lowercase()
        };
        let kind = if is_dir {
            "folder".to_string()
        } else {
            classify_kind(&ext).to_string()
        };
        let deleted_ms = item.time_deleted.saturating_mul(1000);
        let deleted_str = if deleted_ms > 0 {
            let dt: DateTime<Local> = DateTime::from_timestamp_millis(deleted_ms)
                .unwrap_or_default()
                .into();
            dt.format("%d.%m.%Y %H:%M").to_string()
        } else {
            String::new()
        };
        out.push(TrashEntry {
            path: format!("__TRASH__::{trash_id}"),
            trash_id,
            original_parent,
            name,
            is_dir,
            ext,
            kind,
            size,
            modified_ms: deleted_ms,
            modified_str: deleted_str.clone(),
            created_ms: deleted_ms,
            created_str: deleted_str,
            attributes_str: if is_dir { "D".into() } else { "—".into() },
            is_hidden: false,
            readonly: false,
        });
    }
    out.sort_by(|a, b| b.modified_ms.cmp(&a.modified_ms));
    Ok(out)
}

pub fn restore_recycle_bin(ids: &[String]) -> Result<usize, String> {
    if ids.is_empty() {
        return Ok(0);
    }
    let want: std::collections::HashSet<&str> = ids.iter().map(|s| s.as_str()).collect();
    let all = trash::os_limited::list()
        .map_err(|e| format!("Не удалось открыть Корзину: {e}"))?;
    let matched: Vec<trash::TrashItem> = all
        .into_iter()
        .filter(|it| want.contains(it.id.to_string_lossy().as_ref()))
        .collect();
    let count = matched.len();
    if count == 0 {
        return Err("Выбранные элементы уже удалены или восстановлены".into());
    }
    trash::os_limited::restore_all(matched)
        .map_err(|e| format!("Не удалось восстановить из Корзины: {e}"))?;
    Ok(count)
}

pub fn purge_recycle_bin(ids: &[String]) -> Result<usize, String> {
    if ids.is_empty() {
        return Ok(0);
    }
    let want: std::collections::HashSet<&str> = ids.iter().map(|s| s.as_str()).collect();
    let all = trash::os_limited::list()
        .map_err(|e| format!("Не удалось открыть Корзину: {e}"))?;
    let matched: Vec<trash::TrashItem> = all
        .into_iter()
        .filter(|it| want.contains(it.id.to_string_lossy().as_ref()))
        .collect();
    let count = matched.len();
    if count == 0 {
        return Ok(0);
    }
    trash::os_limited::purge_all(matched)
        .map_err(|e| format!("Не удалось удалить навсегда: {e}"))?;
    Ok(count)
}

pub fn empty_recycle_bin() -> Result<usize, String> {
    let all = trash::os_limited::list()
        .map_err(|e| format!("Не удалось открыть Корзину: {e}"))?;
    let count = all.len();
    if count == 0 {
        return Ok(0);
    }
    trash::os_limited::purge_all(all)
        .map_err(|e| format!("Не удалось очистить Корзину: {e}"))?;
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_single_name() {
        assert!(validate_single_name("hello.txt").is_ok());
        assert!(validate_single_name("Новая папка (2)").is_ok());
        assert!(validate_single_name("").is_err());
        assert!(validate_single_name("..").is_err());
        assert!(validate_single_name("../escape").is_err());
        assert!(validate_single_name(r"a\b").is_err());
        assert!(validate_single_name("C:\\Windows").is_err());
        assert!(validate_single_name("file:ads").is_err());
        assert!(validate_single_name("CON").is_err());
        assert!(validate_single_name("nul.txt").is_err());
        assert!(validate_single_name("trailing.").is_err());
    }

    #[test]
    fn batch_rename_keeps_pane_order_and_extensions_and_rejects_conflicts() {
        let dir = std::env::temp_dir().join(format!("rika_batch_{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let paths = ["z.JPG", ".env", "a.txt", "folder.v2"]
            .map(|name| dir.join(name).to_string_lossy().into_owned());
        for path in &paths[..3] {
            fs::write(path, path.as_bytes()).unwrap();
        }
        fs::create_dir(&paths[3]).unwrap();
        let occupied = dir.join("Кадр (3).txt");
        fs::write(&occupied, b"existing").unwrap();
        assert!(rename_batch(&paths, "../bad").is_err());
        assert!(rename_batch(&[paths[0].clone(), paths[0].clone()], "Кадр").is_err());
        assert!(rename_batch(&paths, "Кадр").is_err());
        assert_eq!(fs::read(&occupied).unwrap(), b"existing");
        fs::remove_file(&occupied).unwrap();

        // Simulate a file appearing between validation and the native move.
        let result = rename_batch_with(&paths, "Кадр", |src, dst| {
            if dst == occupied {
                fs::write(dst, b"external")?;
            }
            move_without_replace(src, dst)
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&occupied).unwrap(), b"external");
        assert!(paths.iter().all(|path| Path::new(path).exists()));
        fs::remove_file(occupied).unwrap();
        let result = rename_batch(&paths, "Кадр").unwrap();
        for (i, name) in ["Кадр (1).JPG", "Кадр (2)", "Кадр (3).txt"]
            .iter()
            .enumerate()
        {
            assert_eq!(result[i], dir.join(name));
            assert_eq!(fs::read(&result[i]).unwrap(), paths[i].as_bytes());
        }
        assert!(dir.join("Кадр (4)").is_dir());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn batch_rename_can_swap_numbers_and_roll_back_partial_moves() {
        let dir = std::env::temp_dir().join(format!("rika_swap_{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let paths = ["Photo (2).jpg", "Photo (1).jpg"]
            .map(|name| dir.join(name).to_string_lossy().into_owned());
        fs::write(&paths[0], b"A").unwrap();
        fs::write(&paths[1], b"B").unwrap();
        let mut moves = 0;
        let result = rename_batch_with(&paths, "Photo", |src, dst| {
            moves += 1;
            if moves == 4 {
                return Err(std::io::Error::other("simulated sharing violation"));
            }
            move_without_replace(src, dst)
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&paths[0]).unwrap(), b"A");
        assert_eq!(fs::read(&paths[1]).unwrap(), b"B");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);

        rename_batch(&paths, "Photo").unwrap();
        assert_eq!(fs::read(&paths[0]).unwrap(), b"B");
        assert_eq!(fs::read(&paths[1]).unwrap(), b"A");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn test_case_insensitive_self_move_and_noop_parent_move() {
        let tmp = std::env::temp_dir().join(format!("rika_move_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let dir_a = tmp.join("MyFolder");
        let sub = dir_a.join("Sub");
        fs::create_dir_all(&sub).unwrap();
        let file = tmp.join("sample.txt");
        fs::write(&file, "hi").unwrap();

        // Case-mismatched move of folder into its own subfolder must be rejected
        let sub_lower = sub.to_string_lossy().to_lowercase();
        assert!(
            copy_or_move_items(&[dir_a.to_string_lossy().into_owned()], &sub_lower, true).is_err()
        );

        // Moving a file into its own parent must be a no-op (NOT creating "— копия")
        let moved = copy_or_move_items(
            &[file.to_string_lossy().into_owned()],
            &tmp.to_string_lossy(),
            true,
        )
        .unwrap();
        assert_eq!(moved.len(), 1);
        assert!(file.exists());
        assert!(!tmp.join("sample — копия.txt").exists());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_bfs_search_multi_token_and_noise_pruning() {
        let base = std::env::temp_dir().join(format!("rika_search_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("Users").join("Docs")).unwrap();
        fs::create_dir_all(base.join("node_modules").join("pkg")).unwrap();
        fs::write(base.join("Users").join("Docs").join("ВайбЗюмэ_финал.pdf"), b"ok").unwrap();
        fs::write(base.join("node_modules").join("pkg").join("вайбзюмэ_noise.js"), b"no").unwrap();

        let res = search_directory(&base.to_string_lossy(), "вайб зюмэ", true, false).unwrap();
        assert_eq!(res.len(), 1, "should find user file and skip node_modules noise");
        assert_eq!(res[0].name, "ВайбЗюмэ_финал.pdf");

        let cs = search_directory(&base.to_string_lossy(), "вайбзюмэ", true, true).unwrap();
        assert!(cs.is_empty(), "case-sensitive mismatch should return empty");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_copy_and_move_progress_reporting() {
        use std::io::Write;
        use std::time::Duration;

        let base = std::env::temp_dir().join(format!("rika_prog_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let src_dir = base.join("src");
        let dst_dir = base.join("dst");
        fs::create_dir_all(&src_dir).unwrap();
        fs::create_dir_all(&dst_dir).unwrap();

        let big_file = src_dir.join("payload.bin");
        let old_mtime = UNIX_EPOCH + Duration::from_secs(1_600_000_000);
        {
            let mut f = fs::File::create(&big_file).unwrap();
            f.write_all(&vec![0xABu8; 600 * 1024]).unwrap();
            f.flush().unwrap();
            f.set_modified(old_mtime).unwrap();
        }

        let mut events = Vec::new();
        let copied = copy_or_move_items_with_progress(
            &[big_file.to_string_lossy().into_owned()],
            &dst_dir.to_string_lossy(),
            false,
            |tp| events.push((tp.done_bytes, tp.total_bytes, tp.current_name.to_string())),
        )
        .unwrap();
        assert_eq!(copied.len(), 1);
        assert!(events.len() >= 2, "expected multiple chunked progress events");
        assert!(events.iter().all(|(d, t, _)| *d <= *t), "done_bytes must never exceed total_bytes");
        let last = events.last().unwrap();
        assert_eq!(last.0, last.1);
        assert_eq!(last.2, "payload.bin");

        // Verify LastWriteTime (mtime) is preserved by CopyFileExW
        let dst_mtime = fs::metadata(&copied[0]).unwrap().modified().unwrap();
        let diff = dst_mtime
            .duration_since(old_mtime)
            .unwrap_or_else(|e| e.duration());
        assert!(
            diff <= Duration::from_secs(2),
            "expected copied file mtime to be preserved, delta={diff:?}"
        );

        // Verify empty subfolders + regular file byte accounting never overshoots total_bytes
        let tree = src_dir.join("tree");
        fs::create_dir_all(tree.join("empty_a")).unwrap();
        fs::create_dir_all(tree.join("empty_b").join("nested_empty")).unwrap();
        fs::write(tree.join("tiny.txt"), b"hello").unwrap();

        let mut tree_events = Vec::new();
        let tree_copied = copy_or_move_items_with_progress(
            &[tree.to_string_lossy().into_owned()],
            &dst_dir.to_string_lossy(),
            false,
            |tp| tree_events.push((tp.done_bytes, tp.total_bytes)),
        )
        .unwrap();
        assert_eq!(tree_copied.len(), 1);
        assert!(!tree_events.is_empty());
        assert!(
            tree_events.iter().all(|(d, t)| *d <= *t),
            "empty subdirs must not cause done_bytes > total_bytes"
        );
        let tree_last = tree_events.last().unwrap();
        assert_eq!(tree_last.0, tree_last.1);

        // Verify same-drive move succeeds and emits terminal progress
        let move_src = src_dir.join("quick_move.txt");
        fs::write(&move_src, b"move me").unwrap();
        let mut move_events = Vec::new();
        let moved = copy_or_move_items_with_progress(
            &[move_src.to_string_lossy().into_owned()],
            &dst_dir.to_string_lossy(),
            true,
            |tp| move_events.push((tp.done_bytes, tp.total_bytes, tp.current_name.to_string())),
        )
        .unwrap();
        assert_eq!(moved.len(), 1);
        assert!(!move_src.exists());
        assert!(Path::new(&moved[0]).exists());
        let mlast = move_events.last().unwrap();
        assert_eq!(mlast.0, mlast.1);
        assert_eq!(mlast.2, "quick_move.txt");

        let _ = fs::remove_dir_all(&base);
    }
}
