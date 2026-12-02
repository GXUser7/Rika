use chrono::{DateTime, Local};
use rayon::prelude::*;
use serde::Serialize;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;
use walkdir::WalkDir;
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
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

pub fn delete_to_trash(paths: &[String]) -> Result<usize, String> {
    if paths.is_empty() {
        return Ok(0);
    }
    trash::delete_all(paths).map_err(|e| format!("Не удалось удалить в корзину: {e}"))?;
    Ok(paths.len())
}

#[derive(Debug, Clone)]
pub struct TransferProgress {
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub current_name: String,
}

const COPY_BUF_SIZE: usize = 256 * 1024;

fn measure_path_bytes(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.file_type().is_symlink() {
        return 0;
    }
    if meta.is_file() {
        return meta.len().max(1);
    }
    if meta.is_dir() {
        let mut total = 0u64;
        for entry in WalkDir::new(path)
            .follow_links(false)
            .into_iter()
            .filter_map(Result::ok)
        {
            if entry.file_type().is_file() {
                let sz = entry.metadata().map(|m| m.len()).unwrap_or(0);
                total = total.saturating_add(sz.max(1));
            }
        }
        return total.max(1);
    }
    0
}

fn copy_file_with_progress(
    src: &Path,
    dst: &Path,
    done_bytes: &mut u64,
    total_bytes: u64,
    on_progress: &mut dyn FnMut(TransferProgress),
) -> Result<(), String> {
    use std::io::{Read, Write};

    let name = src
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();

    let mut reader = fs::File::open(src).map_err(|e| e.to_string())?;
    let mut writer = fs::File::create(dst).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; COPY_BUF_SIZE];
    let mut copied_this_file = 0u64;

    loop {
        let n = reader.read(&mut buf).map_err(|e| {
            let _ = fs::remove_file(dst);
            e.to_string()
        })?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n]).map_err(|e| {
            let _ = fs::remove_file(dst);
            e.to_string()
        })?;
        copied_this_file = copied_this_file.saturating_add(n as u64);
        *done_bytes = done_bytes.saturating_add(n as u64);
        on_progress(TransferProgress {
            done_bytes: *done_bytes,
            total_bytes,
            current_name: name.clone(),
        });
    }
    writer.flush().map_err(|e| e.to_string())?;
    if copied_this_file == 0 {
        *done_bytes = done_bytes.saturating_add(1);
        on_progress(TransferProgress {
            done_bytes: *done_bytes,
            total_bytes,
            current_name: name,
        });
    }
    Ok(())
}

fn copy_dir_recursive_with_progress(
    src: &Path,
    dst: &Path,
    done_bytes: &mut u64,
    total_bytes: u64,
    on_progress: &mut dyn FnMut(TransferProgress),
) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    let mut had_files = false;
    for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let ty = entry.file_type().map_err(|e| e.to_string())?;
        if ty.is_symlink() {
            continue;
        }
        let target = dst.join(entry.file_name());
        if ty.is_dir() {
            had_files = true;
            copy_dir_recursive_with_progress(&entry.path(), &target, done_bytes, total_bytes, on_progress)?;
        } else if ty.is_file() {
            had_files = true;
            copy_file_with_progress(&entry.path(), &target, done_bytes, total_bytes, on_progress)?;
        }
    }
    if !had_files {
        let name = src
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        *done_bytes = done_bytes.saturating_add(1);
        on_progress(TransferProgress {
            done_bytes: *done_bytes,
            total_bytes,
            current_name: name,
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

#[allow(dead_code)]
pub fn copy_or_move_items(
    sources: &[String],
    target_dir: &str,
    is_move: bool,
) -> Result<Vec<String>, String> {
    copy_or_move_items_with_progress(sources, target_dir, is_move, |_| {})
}

pub fn copy_or_move_items_with_progress<F: FnMut(TransferProgress)>(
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

    let source_sizes: Vec<u64> = sources
        .iter()
        .map(|s| measure_path_bytes(Path::new(s)))
        .collect();
    let total_bytes: u64 = source_sizes.iter().copied().sum::<u64>().max(1);
    let mut done_bytes: u64 = 0;

    for (idx, s) in sources.iter().enumerate() {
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

        let item_bytes = source_sizes.get(idx).copied().unwrap_or(1);

        // Skip no-op move into the item's own parent directory
        if is_move
            && let Some(src_parent) = src.parent()
            && normalize_path_key(src_parent) == dst_key
        {
            created.push(src.to_string_lossy().into_owned());
            done_bytes = done_bytes.saturating_add(item_bytes);
            on_progress(TransferProgress {
                done_bytes: done_bytes.min(total_bytes),
                total_bytes,
                current_name: fname,
            });
            continue;
        }

        let dst = unique_target_path(dst_root, &fname);
        if is_move {
            if fs::rename(src, &dst).is_ok() {
                done_bytes = done_bytes.saturating_add(item_bytes);
                on_progress(TransferProgress {
                    done_bytes: done_bytes.min(total_bytes),
                    total_bytes,
                    current_name: fname,
                });
            } else if src.is_dir() {
                if let Err(e) = copy_dir_recursive_with_progress(
                    src,
                    &dst,
                    &mut done_bytes,
                    total_bytes,
                    &mut on_progress,
                ) {
                    let _ = fs::remove_dir_all(&dst);
                    return Err(format!("Не удалось перенести папку «{fname}»: {e}"));
                }
                fs::remove_dir_all(src).map_err(|e| {
                    format!("Скопировано, но не удалось удалить исходную папку «{fname}»: {e}")
                })?;
            } else {
                if let Err(e) = copy_file_with_progress(
                    src,
                    &dst,
                    &mut done_bytes,
                    total_bytes,
                    &mut on_progress,
                ) {
                    let _ = fs::remove_file(&dst);
                    return Err(format!("Не удалось перенести файл «{fname}»: {e}"));
                }
                fs::remove_file(src).map_err(|e| {
                    format!("Скопировано, но не удалось удалить исходный файл «{fname}»: {e}")
                })?;
            }
        } else if src.is_dir() {
            if let Err(e) = copy_dir_recursive_with_progress(
                src,
                &dst,
                &mut done_bytes,
                total_bytes,
                &mut on_progress,
            ) {
                let _ = fs::remove_dir_all(&dst);
                return Err(format!("Не удалось скопировать папку «{fname}»: {e}"));
            }
        } else {
            copy_file_with_progress(src, &dst, &mut done_bytes, total_bytes, &mut on_progress)?;
        }
        created.push(dst.to_string_lossy().into_owned());
    }
    Ok(created)
}

#[allow(dead_code)]
pub fn duplicate_items(paths: &[String]) -> Result<Vec<String>, String> {
    duplicate_items_with_progress(paths, |_| {})
}

pub fn duplicate_items_with_progress<F: FnMut(TransferProgress)>(
    paths: &[String],
    mut on_progress: F,
) -> Result<Vec<String>, String> {
    let source_sizes: Vec<u64> = paths
        .iter()
        .map(|s| measure_path_bytes(Path::new(s)))
        .collect();
    let total_bytes: u64 = source_sizes.iter().copied().sum::<u64>().max(1);
    let mut completed_prefix = 0u64;
    let mut out = Vec::new();
    for (idx, s) in paths.iter().enumerate() {
        let p = Path::new(s);
        let item_bytes = source_sizes.get(idx).copied().unwrap_or(1);
        if let Some(parent) = p.parent() {
            let prefix = completed_prefix;
            let res = copy_or_move_items_with_progress(
                std::slice::from_ref(s),
                &parent.to_string_lossy(),
                false,
                |tp| {
                    on_progress(TransferProgress {
                        done_bytes: prefix.saturating_add(tp.done_bytes).min(total_bytes),
                        total_bytes,
                        current_name: tp.current_name,
                    });
                },
            )?;
            out.extend(res);
        }
        completed_prefix = completed_prefix.saturating_add(item_bytes);
    }
    Ok(out)
}

#[allow(dead_code)]
pub fn move_to_new_folder(paths: &[String], parent_dir: &str) -> Result<String, String> {
    move_to_new_folder_with_progress(paths, parent_dir, |_| {})
}

pub fn move_to_new_folder_with_progress<F: FnMut(TransferProgress)>(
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
        let base = std::env::temp_dir().join(format!("rika_prog_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let src_dir = base.join("src");
        let dst_dir = base.join("dst");
        fs::create_dir_all(&src_dir).unwrap();
        fs::create_dir_all(&dst_dir).unwrap();

        let big_file = src_dir.join("payload.bin");
        fs::write(&big_file, vec![0xABu8; 600 * 1024]).unwrap();

        let mut events = Vec::new();
        let copied = copy_or_move_items_with_progress(
            &[big_file.to_string_lossy().into_owned()],
            &dst_dir.to_string_lossy(),
            false,
            |tp| events.push((tp.done_bytes, tp.total_bytes, tp.current_name)),
        )
        .unwrap();
        assert_eq!(copied.len(), 1);
        assert!(events.len() >= 2, "expected multiple chunked progress events");
        let last = events.last().unwrap();
        assert_eq!(last.0, last.1);
        assert_eq!(last.2, "payload.bin");

        let _ = fs::remove_dir_all(&base);
    }
}
