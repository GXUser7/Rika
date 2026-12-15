//! Lightweight, cancellable totals for the file list. Unlike Properties, don't run
//! parallel scans, classify files, hash data, or retain names of the largest files.
use std::fs;
use std::path::Path;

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

/// Return logical bytes, never a partial total on error. Keep at most one directory
/// handle open, even on very deep trees. No file contents are opened.
pub fn measure(root: &Path, cancelled: impl Fn() -> bool) -> Result<u64, String> {
    let mut pending = vec![root.to_path_buf()];
    let mut bytes = 0u64;
    while let Some(dir) = pending.pop() {
        if cancelled() {
            return Err("cancelled".into());
        }
        let meta = fs::symlink_metadata(&dir).map_err(|e| e.to_string())?;
        if !meta.is_dir() || is_link(&meta) {
            return Err("Недоступная папка или ссылка".into());
        }
        for item in fs::read_dir(dir).map_err(|e| e.to_string())? {
            if cancelled() {
                return Err("cancelled".into());
            }
            let entry = item.map_err(|e| e.to_string())?;
            // DirEntry::metadata does not follow links; on Windows its data is
            // already available from directory enumeration.
            let meta = entry.metadata().map_err(|e| e.to_string())?;
            if is_link(&meta) {
                continue;
            }
            if meta.is_dir() {
                pending.push(entry.path());
            } else if meta.is_file() {
                bytes = bytes.saturating_add(meta.len());
            }
        }
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn sums_logical_bytes_and_handles_empty_missing_and_cancelled() {
        let root = std::env::temp_dir().join(format!(
            "rika-size-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        assert!(measure(&root, || false).is_err());
        let sub = root.join("тест").join("a");
        fs::create_dir_all(&sub).unwrap();
        assert_eq!(measure(&root, || false).unwrap(), 0);
        fs::write(root.join(".hidden"), b"abc").unwrap();
        fs::write(root.join("empty"), b"").unwrap();
        fs::write(sub.join("file"), b"12345").unwrap();
        assert_eq!(measure(&root, || false).unwrap(), 8);
        assert!(measure(&root.join("empty"), || false).is_err());

        let checks = Cell::new(0);
        let stopped = measure(&root, || {
            checks.set(checks.get() + 1);
            checks.get() > 2
        });
        assert_eq!(stopped.unwrap_err(), "cancelled");

        let link = root.join("alias");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&sub, &link).unwrap();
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
        assert_eq!(measure(&root, || false).unwrap(), 8);
        assert!(measure(&link, || false).is_err());
        #[cfg(windows)]
        fs::remove_dir(link).unwrap();
        fs::remove_dir_all(root).unwrap();
    }
}
