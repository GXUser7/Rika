use chrono::{DateTime, Local};
use rayon::prelude::*;
use serde::Serialize;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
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

pub fn list_drives() -> Vec<DriveInfo> {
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
        if ok_space == 0 || total == 0 {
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
            let len = vol_buf.iter().position(|&c| c == 0).unwrap_or(0);
            let s = String::from_utf16_lossy(&vol_buf[..len]).trim().to_string();
            if s.is_empty() {
                if ch == 'C' {
                    "Система".to_string()
                } else {
                    "Локальный диск".to_string()
                }
            } else {
                s
            }
        } else {
            "Диск".to_string()
        };

        let fs_name = if ok_vol != 0 {
            let len = fs_buf.iter().position(|&c| c == 0).unwrap_or(0);
            let s = String::from_utf16_lossy(&fs_buf[..len]).trim().to_string();
            if s.is_empty() { "NTFS".to_string() } else { s }
        } else {
            "NTFS".to_string()
        };

        let used = total.saturating_sub(total_free);
        let used_pct = ((used as f64 / total as f64) * 100.0).round().clamp(0.0, 100.0) as u8;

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
    let clean = name.trim();
    if clean.is_empty() {
        return Err("Имя папки не может быть пустым".into());
    }
    let target = unique_target_path(Path::new(parent), clean);
    fs::create_dir_all(&target).map_err(|e| format!("Не удалось создать папку: {e}"))?;
    Ok(target.to_string_lossy().into_owned())
}

pub fn create_file(parent: &str, name: &str, content: &str) -> Result<String, String> {
    let clean = name.trim();
    if clean.is_empty() {
        return Err("Имя файла не может быть пустым".into());
    }
    let target = unique_target_path(Path::new(parent), clean);
    fs::write(&target, content).map_err(|e| format!("Не удалось создать файл: {e}"))?;
    Ok(target.to_string_lossy().into_owned())
}

pub fn rename_item(old_path: &str, new_name: &str) -> Result<String, String> {
    let clean = new_name.trim();
    if clean.is_empty() {
        return Err("Пустое имя".into());
    }
    let src = Path::new(old_path);
    let parent = src.parent().ok_or("Невозможно переименовать корень")?;
    let dst = parent.join(clean);
    if dst.exists() && dst != src {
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

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let ty = entry.file_type().map_err(|e| e.to_string())?;
        let target = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

pub fn copy_or_move_items(
    sources: &[String],
    target_dir: &str,
    is_move: bool,
) -> Result<Vec<String>, String> {
    let dst_root = Path::new(target_dir);
    if !dst_root.is_dir() {
        return Err("Целевая папка недоступна".into());
    }
    let mut created = Vec::new();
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

        // Guard against copying/moving a folder into itself
        if src.is_dir() && dst_root.starts_with(src) {
            return Err(format!("Нельзя перенести «{fname}» внутрь самой себя"));
        }

        let dst = unique_target_path(dst_root, &fname);
        if is_move {
            if fs::rename(src, &dst).is_err() {
                if src.is_dir() {
                    copy_dir_recursive(src, &dst)?;
                    fs::remove_dir_all(src).map_err(|e| e.to_string())?;
                } else {
                    fs::copy(src, &dst).map_err(|e| e.to_string())?;
                    fs::remove_file(src).map_err(|e| e.to_string())?;
                }
            }
        } else if src.is_dir() {
            copy_dir_recursive(src, &dst)?;
        } else {
            fs::copy(src, &dst).map_err(|e| e.to_string())?;
        }
        created.push(dst.to_string_lossy().into_owned());
    }
    Ok(created)
}

pub fn duplicate_items(paths: &[String]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for s in paths {
        let p = Path::new(s);
        if let Some(parent) = p.parent() {
            let res = copy_or_move_items(&[s.clone()], &parent.to_string_lossy(), false)?;
            out.extend(res);
        }
    }
    Ok(out)
}

pub fn move_to_new_folder(paths: &[String], parent_dir: &str) -> Result<String, String> {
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
    copy_or_move_items(paths, &folder, true)?;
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

pub fn search_directory(
    root_str: &str,
    query: &str,
    show_hidden: bool,
    case_sensitive: bool,
) -> Result<Vec<FsEntry>, String> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let root = Path::new(root_str);
    if !root.is_dir() {
        return Err("Папка для поиска недоступна".into());
    }
    let q_cmp = if case_sensitive {
        q.to_string()
    } else {
        q.to_lowercase()
    };

    let mut out = Vec::new();
    for de in walkdir::WalkDir::new(root)
        .min_depth(1)
        .max_depth(6)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
    {
        if out.len() >= 300 {
            break;
        }
        let name = de.file_name().to_string_lossy().into_owned();
        let matched = if case_sensitive {
            name.contains(&q_cmp)
        } else {
            name.to_lowercase().contains(&q_cmp)
        };
        if !matched {
            continue;
        }
        let Ok(meta) = de.metadata() else {
            continue;
        };
        let attrs = meta.file_attributes();
        let is_hidden = (attrs & FILE_ATTRIBUTE_HIDDEN) != 0;
        let is_system = (attrs & FILE_ATTRIBUTE_SYSTEM) != 0;
        if !show_hidden && (is_hidden || is_system) {
            continue;
        }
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

        out.push(FsEntry {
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
        });
    }
    Ok(out)
}
