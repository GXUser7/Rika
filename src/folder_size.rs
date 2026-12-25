//! Lightweight, cancellable, cached folder size totals for the file list.
//!
//! Improvements over naive recursive scans:
//! - Skips inaccessible subdirectories (Access Denied / disappeared temp files) instead of
//!   failing the whole folder with `—` (marking `partial: true` so the UI can show a note).
//! - Supports Windows `\\?\` extended-length paths (>248 chars, e.g. deep `node_modules`).
//! - Never traverses junctions, mount points, symlinks, or cloud reparse points.
//! - Maintains a bounded in-memory cache keyed by normalized path + root `mtime` with TTL
//!   and explicit invalidation on F5 / file mutations.

use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, UNIX_EPOCH};

const CACHE_MAX_ENTRIES: usize = 512;
const CACHE_TTL: Duration = Duration::from_secs(90);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FolderSizeResult {
    pub bytes: u64,
    pub partial: bool,
    pub skipped_dirs: u32,
}

#[derive(Debug, Clone)]
struct CacheEntry {
    mtime_ms: i64,
    result: FolderSizeResult,
    stored_at: Instant,
}

static FOLDER_SIZE_CACHE: OnceLock<Mutex<HashMap<String, CacheEntry>>> = OnceLock::new();

fn cache() -> &'static Mutex<HashMap<String, CacheEntry>> {
    FOLDER_SIZE_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn normalize_cache_key(path: &Path) -> String {
    let s = path.to_string_lossy().replace('/', "\\");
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

fn to_long_fs_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let s = path.to_string_lossy();
        if s.len() >= 240 && !s.starts_with(r"\\?\") && !s.starts_with(r"\\.\") {
            let norm = s.replace('/', "\\");
            if let Some(unc) = norm.strip_prefix(r"\\") {
                return PathBuf::from(format!(r"\\?\UNC\{unc}"));
            }
            let b = norm.as_bytes();
            if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' {
                return PathBuf::from(format!(r"\\?\{norm}"));
            }
        }
    }
    path.to_path_buf()
}

fn meta_mtime_ms(meta: &fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Includes junctions, mount points, symbolic links and cloud placeholders.
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    meta.file_type().is_symlink()
}

/// Clear all cached folder sizes (e.g. on manual F5 refresh).
pub fn clear_cache() {
    if let Ok(mut guard) = cache().lock() {
        guard.clear();
    }
}

/// Invalidate cached sizes for any path affected by a file mutation (the path itself,
/// all its ancestors up to the drive root, and any cached descendants).
pub fn invalidate_paths(paths: &[String]) {
    if paths.is_empty() {
        return;
    }
    let mut keys: Vec<String> = Vec::new();
    for raw in paths {
        if raw.is_empty() || raw.starts_with("__") {
            continue;
        }
        let mut cur = Some(Path::new(raw));
        while let Some(p) = cur {
            keys.push(normalize_cache_key(p));
            cur = p.parent();
        }
    }
    if keys.is_empty() {
        return;
    }
    if let Ok(mut guard) = cache().lock() {
        guard.retain(|cached_key, _| {
            !keys.iter().any(|k| {
                cached_key == k
                    || (cached_key.len() > k.len()
                        && cached_key.starts_with(k.as_str())
                        && cached_key.as_bytes().get(k.len()) == Some(&b'\\'))
            })
        });
    }
}

/// Measure logical bytes inside `root`, using cache unless `bypass_cache` is true.
/// Keeps at most one directory handle open at a time, skips reparse points/junctions,
/// and tolerates unreadable nested subdirectories instead of failing the entire folder.
pub fn measure_cached(
    root: &Path,
    bypass_cache: bool,
    cancelled: impl Fn() -> bool,
) -> Result<FolderSizeResult, String> {
    if cancelled() {
        return Err("cancelled".into());
    }
    let root_fs = to_long_fs_path(root);
    let root_meta = fs::symlink_metadata(&root_fs).map_err(|e| e.to_string())?;
    if !root_meta.is_dir() || is_link(&root_meta) {
        return Err("Недоступная папка или ссылка".into());
    }
    let mtime_ms = meta_mtime_ms(&root_meta);
    let key = normalize_cache_key(root);

    if !bypass_cache
        && let Ok(guard) = cache().lock()
        && let Some(entry) = guard.get(&key)
        && entry.mtime_ms == mtime_ms
        && entry.stored_at.elapsed() < CACHE_TTL
    {
        return Ok(entry.result);
    }

    let result = measure_uncached(&root_fs, cancelled)?;

    if let Ok(mut guard) = cache().lock() {
        if guard.len() >= CACHE_MAX_ENTRIES {
            let now = Instant::now();
            guard.retain(|_, v| now.duration_since(v.stored_at) < CACHE_TTL);
            if guard.len() >= CACHE_MAX_ENTRIES {
                guard.clear();
            }
        }
        guard.insert(
            key,
            CacheEntry {
                mtime_ms,
                result,
                stored_at: Instant::now(),
            },
        );
    }

    Ok(result)
}

fn measure_uncached(root_fs: &Path, cancelled: impl Fn() -> bool) -> Result<FolderSizeResult, String> {
    // Verify the root directory itself is readable; only nested access errors become partial.
    let first_rd = fs::read_dir(root_fs).map_err(|e| e.to_string())?;
    let mut pending: Vec<PathBuf> = Vec::new();
    let mut bytes = 0u64;
    let mut skipped_dirs = 0u32;
    let mut visited: u32 = 0;

    let mut process_entries = |rd: fs::ReadDir,
                               pending: &mut Vec<PathBuf>,
                               bytes: &mut u64,
                               skipped_dirs: &mut u32|
     -> Result<(), String> {
        for item in rd {
            visited = visited.wrapping_add(1);
            if (visited & 63) == 0 && cancelled() {
                return Err("cancelled".into());
            }
            let Ok(entry) = item else {
                *skipped_dirs = skipped_dirs.saturating_add(1);
                continue;
            };
            // DirEntry::metadata does not follow links; on Windows its attributes and length
            // come directly from FindNextFileW without an extra syscall.
            let Ok(meta) = entry.metadata() else {
                *skipped_dirs = skipped_dirs.saturating_add(1);
                continue;
            };
            if is_link(&meta) {
                continue;
            }
            if meta.is_dir() {
                pending.push(entry.path());
            } else if meta.is_file() {
                *bytes = bytes.saturating_add(meta.len());
            }
        }
        Ok(())
    };

    process_entries(first_rd, &mut pending, &mut bytes, &mut skipped_dirs)?;

    while let Some(dir) = pending.pop() {
        if cancelled() {
            return Err("cancelled".into());
        }
        let fs_dir = to_long_fs_path(&dir);
        match fs::read_dir(&fs_dir) {
            Ok(rd) => {
                process_entries(rd, &mut pending, &mut bytes, &mut skipped_dirs)?;
            }
            Err(_) => {
                skipped_dirs = skipped_dirs.saturating_add(1);
            }
        }
    }

    Ok(FolderSizeResult {
        bytes,
        partial: skipped_dirs > 0,
        skipped_dirs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::time::SystemTime;

    #[test]
    fn sums_logical_bytes_caches_invalidates_and_handles_links_and_cancel() {
        clear_cache();
        let root = std::env::temp_dir().join(format!(
            "rika-size-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        assert!(measure_cached(&root, false, || false).is_err());
        let sub = root.join("тест").join("a");
        fs::create_dir_all(&sub).unwrap();
        let empty_res = measure_cached(&root, false, || false).unwrap();
        assert_eq!(empty_res.bytes, 0);
        assert!(!empty_res.partial);

        fs::write(root.join(".hidden"), b"abc").unwrap();
        fs::write(root.join("empty"), b"").unwrap();
        fs::write(sub.join("file"), b"12345").unwrap();
        invalidate_paths(&[sub.join("file").to_string_lossy().into_owned()]);

        let res = measure_cached(&root, false, || false).unwrap();
        assert_eq!(res.bytes, 8);
        assert!(!res.partial);
        assert!(measure_cached(&root.join("empty"), false, || false).is_err());

        // Cached hit returns identical result
        let cached = measure_cached(&root, false, || false).unwrap();
        assert_eq!(cached, res);

        // Cancellation returns "cancelled"
        let checks = Cell::new(0);
        let stopped = measure_cached(&root, true, || {
            checks.set(checks.get() + 1);
            checks.get() > 1
        });
        assert_eq!(stopped.unwrap_err(), "cancelled");

        // Junctions inside root are skipped and root-level junction is rejected
        let link = root.join("alias");
        #[cfg(windows)]
        assert!(
            std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&link)
                .arg(&sub)
                .status()
                .unwrap()
                .success()
        );
        assert_eq!(measure_cached(&root, true, || false).unwrap().bytes, 8);
        assert!(measure_cached(&link, true, || false).is_err());
        #[cfg(windows)]
        fs::remove_dir(link).unwrap();
        fs::remove_dir_all(root).unwrap();
    }
}
