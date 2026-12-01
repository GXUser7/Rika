use serde::Serialize;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows_sys::Win32::Storage::FileSystem::{
    GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD, RegGetValueW,
};

const CREATE_NO_WINDOW: u32 = 0x08000000;
const DRIVE_REMOTE: u32 = 4;

#[derive(Debug, Clone, Serialize)]
pub struct DetectedCloudDrive {
    pub id: String,
    pub provider: String, // "gdrive" | "onedrive" | "dropbox" | "yandex"
    pub name: String,
    pub path: String,
    pub auto_detected: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct MappedNetworkDrive {
    pub letter: String,
    pub path: String,
    pub remote: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CloudEnvironment {
    pub detected_clouds: Vec<DetectedCloudDrive>,
    pub has_gdrive_desktop: bool,
    pub gdrive_exe: Option<String>,
    pub has_rclone: bool,
    pub rclone_remotes: Vec<String>,
}

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

pub fn detect_windows_light_theme() -> bool {
    let subkey = to_wide_null(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let value = to_wide_null("AppsUseLightTheme");
    let mut data: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let mut rtype: u32 = REG_DWORD;
    let res = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            &mut rtype,
            &mut data as *mut u32 as *mut _,
            &mut size,
        )
    };
    if res == 0 { data != 0 } else { false }
}

pub fn detect_windows_accent_hue() -> Option<u16> {
    let subkey = to_wide_null(r"Software\Microsoft\Windows\DWM");
    let value = to_wide_null("AccentColor");
    let mut abgr: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let mut rtype: u32 = REG_DWORD;
    let res = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            &mut rtype,
            &mut abgr as *mut u32 as *mut _,
            &mut size,
        )
    };
    if res != 0 {
        return None;
    }
    let r = (abgr & 0xFF) as f64 / 255.0;
    let g = ((abgr >> 8) & 0xFF) as f64 / 255.0;
    let b = ((abgr >> 16) & 0xFF) as f64 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    if delta < 1e-4 {
        return Some(250);
    }
    let mut h = if (max - r).abs() < 1e-6 {
        60.0 * (((g - b) / delta) % 6.0)
    } else if (max - g).abs() < 1e-6 {
        60.0 * (((b - r) / delta) + 2.0)
    } else {
        60.0 * (((r - g) / delta) + 4.0)
    };
    if h < 0.0 {
        h += 360.0;
    }
    Some(h.round() as u16)
}

pub fn available_drive_letters() -> Vec<String> {
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in (4..26u8).rev() {
        if (mask & (1 << i)) == 0 {
            let ch = (b'A' + i) as char;
            out.push(format!("{ch}:"));
        }
    }
    out
}

pub fn list_mapped_network_drives() -> Vec<MappedNetworkDrive> {
    let mut drives = Vec::new();
    let mut remote_map = std::collections::HashMap::<String, (String, String)>::new();

    if let Ok(out) = Command::new("net")
        .creation_flags(CREATE_NO_WINDOW)
        .arg("use")
        .output()
    {
        let stdout = String::from_utf8_lossy(&out.stdout);
        for line in stdout.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('-') {
                continue;
            }
            let parts: Vec<&str> = trimmed.split_whitespace().collect();
            for (idx, part) in parts.iter().enumerate() {
                if part.len() == 2
                    && part.ends_with(':')
                    && part.as_bytes()[0].is_ascii_alphabetic()
                {
                    let letter = part.to_uppercase();
                    if let Some(remote) = parts.get(idx + 1)
                        && (remote.starts_with(r"\\") || remote.starts_with("http"))
                    {
                        let status = if idx > 0 {
                            parts[..idx].join(" ")
                        } else {
                            "OK".to_string()
                        };
                        remote_map.insert(letter, (remote.to_string(), status));
                    }
                    break;
                }
            }
        }
    }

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
        if dtype == DRIVE_REMOTE || remote_map.contains_key(&letter) {
            let (remote, status) = remote_map
                .remove(&letter)
                .unwrap_or_else(|| (root.clone(), "Подключён".to_string()));
            drives.push(MappedNetworkDrive {
                letter,
                path: root,
                remote,
                status,
            });
        }
    }

    for (letter, (remote, status)) in remote_map {
        drives.push(MappedNetworkDrive {
            letter: letter.clone(),
            path: format!("{letter}\\"),
            remote,
            status,
        });
    }

    drives.sort_by(|a, b| a.letter.cmp(&b.letter));
    drives
}

pub fn map_network_drive(
    letter: &str,
    remote_path: &str,
    username: &str,
    password: &str,
    persistent: bool,
) -> Result<String, String> {
    let remote = remote_path.trim();
    if remote.is_empty() {
        return Err("Укажите сетевой путь, например \\\\server\\share".into());
    }
    if !remote.starts_with(r"\\")
        && !remote.starts_with("http://")
        && !remote.starts_with("https://")
    {
        return Err("Путь должен начинаться с \\\\ (SMB/UNC) или https:// (WebDAV)".into());
    }

    let clean_letter = letter.trim().to_uppercase();
    let letter_arg = if clean_letter.is_empty() || clean_letter == "AUTO" {
        "*".to_string()
    } else if clean_letter.ends_with(':') {
        clean_letter
    } else {
        format!("{clean_letter}:")
    };

    let mut cmd = Command::new("net");
    cmd.creation_flags(CREATE_NO_WINDOW)
        .arg("use")
        .arg(&letter_arg)
        .arg(remote);

    let pass_clean = password;
    let user_clean = username.trim();
    if !user_clean.is_empty() {
        if !pass_clean.is_empty() {
            cmd.arg(pass_clean);
        }
        cmd.arg(format!("/user:{user_clean}"));
    }

    cmd.arg(if persistent {
        "/persistent:yes"
    } else {
        "/persistent:no"
    });

    let output = cmd
        .output()
        .map_err(|e| format!("Не удалось запустить net use: {e}"))?;

    if !output.status.success() {
        let stderr = decode_oem_or_utf8(&output.stderr);
        let stdout = decode_oem_or_utf8(&output.stdout);
        let msg = if !stderr.trim().is_empty() {
            stderr.trim().to_string()
        } else if !stdout.trim().is_empty() {
            stdout.trim().to_string()
        } else {
            "Не удалось подключить сетевой диск. Проверьте путь и учётные данные.".to_string()
        };
        return Err(msg);
    }

    if letter_arg == "*" {
        let stdout = decode_oem_or_utf8(&output.stdout);
        for tok in stdout.split_whitespace() {
            if tok.len() == 2 && tok.ends_with(':') && tok.as_bytes()[0].is_ascii_alphabetic() {
                return Ok(format!("{}\\", tok.to_uppercase()));
            }
        }
        Ok(remote.to_string())
    } else {
        Ok(format!("{letter_arg}\\"))
    }
}

pub fn disconnect_network_drive(letter: &str) -> Result<(), String> {
    let clean = letter.trim().trim_end_matches('\\').to_uppercase();
    if clean.is_empty() {
        return Err("Не указан диск".into());
    }
    let output = Command::new("net")
        .creation_flags(CREATE_NO_WINDOW)
        .args(["use", &clean, "/delete", "/yes"])
        .output()
        .map_err(|e| format!("Ошибка отключения диска: {e}"))?;

    if !output.status.success() {
        let err = decode_oem_or_utf8(&output.stderr);
        return Err(if err.trim().is_empty() {
            format!("Не удалось отключить {clean}")
        } else {
            err.trim().to_string()
        });
    }
    Ok(())
}

fn decode_oem_or_utf8(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    let (decoded, _, _) = encoding_rs::IBM866.decode(bytes);
    decoded.into_owned()
}

pub fn find_gdrive_desktop_exe() -> Option<String> {
    let prog = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
    let prog86 =
        std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".into());
    let roots = [
        PathBuf::from(&prog).join("Google").join("Drive File Stream"),
        PathBuf::from(&prog86)
            .join("Google")
            .join("Drive File Stream"),
    ];
    for root in roots {
        if !root.is_dir() {
            continue;
        }
        let direct = root.join("GoogleDriveFS.exe");
        if direct.exists() {
            return Some(direct.to_string_lossy().into_owned());
        }
        if let Ok(entries) = std::fs::read_dir(&root) {
            for ent in entries.filter_map(Result::ok) {
                let cand = ent.path().join("GoogleDriveFS.exe");
                if cand.exists() {
                    return Some(cand.to_string_lossy().into_owned());
                }
            }
        }
    }
    None
}

pub fn find_rclone_exe() -> Option<PathBuf> {
    if let Ok(out) = Command::new("where")
        .creation_flags(CREATE_NO_WINDOW)
        .arg("rclone.exe")
        .output()
        && out.status.success()
    {
        let s = String::from_utf8_lossy(&out.stdout);
        if let Some(first) = s.lines().next() {
            let p = PathBuf::from(first.trim());
            if p.exists() {
                return Some(p);
            }
        }
    }
    let candidates = [
        r"C:\Program Files\rclone\rclone.exe",
        r"C:\rclone\rclone.exe",
    ];
    for c in candidates {
        let p = PathBuf::from(c);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

pub fn list_rclone_remotes() -> Vec<String> {
    let Some(exe) = find_rclone_exe() else {
        return Vec::new();
    };
    let Ok(out) = Command::new(exe)
        .creation_flags(CREATE_NO_WINDOW)
        .arg("listremotes")
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().trim_end_matches(':').to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

pub fn rclone_mount_drive(remote: &str, letter: &str) -> Result<String, String> {
    let exe = find_rclone_exe().ok_or("rclone не найден в системе")?;
    let clean_remote = remote.trim().trim_end_matches(':');
    if clean_remote.is_empty() {
        return Err("Укажите имя rclone remote".into());
    }
    let clean_letter = letter.trim().trim_end_matches('\\').to_uppercase();
    let mount_point = if clean_letter.ends_with(':') {
        clean_letter
    } else {
        format!("{clean_letter}:")
    };

    Command::new(exe)
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "mount",
            &format!("{clean_remote}:"),
            &mount_point,
            "--vfs-cache-mode",
            "writes",
            "--volname",
            &format!("Google Drive ({clean_remote})"),
        ])
        .spawn()
        .map_err(|e| format!("Не удалось запустить rclone mount: {e}"))?;

    Ok(format!("{mount_point}\\"))
}

pub fn detect_cloud_environment() -> CloudEnvironment {
    let mut detected = Vec::new();
    let mut seen_paths = std::collections::HashSet::<String>::new();

    let mut push_unique = |id: String, provider: &str, name: String, path: String| {
        let key = path.to_lowercase();
        if seen_paths.insert(key) {
            detected.push(DetectedCloudDrive {
                id,
                provider: provider.to_string(),
                name,
                path,
                auto_detected: true,
            });
        }
    };

    // 1. Detect Google Drive for Desktop virtual drives (GoogleFS / Google Drive volume label)
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26u8 {
        if (mask & (1 << i)) == 0 {
            continue;
        }
        let ch = (b'A' + i) as char;
        let root = format!("{ch}:\\");
        let wide = to_wide_null(&root);
        let mut vol_buf = [0u16; 128];
        let mut fs_buf = [0u16; 64];
        let mut max_comp = 0u32;
        let mut flags = 0u32;
        let ok = unsafe {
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
        if ok != 0 {
            let vlen = vol_buf.iter().position(|&c| c == 0).unwrap_or(0);
            let flen = fs_buf.iter().position(|&c| c == 0).unwrap_or(0);
            let vol = String::from_utf16_lossy(&vol_buf[..vlen]).trim().to_string();
            let fsn = String::from_utf16_lossy(&fs_buf[..flen]).trim().to_string();
            let vl = vol.to_lowercase();
            let fl = fsn.to_lowercase();
            if vl.contains("google")
                || vl.contains("мой диск")
                || vl.contains("my drive")
                || fl.contains("google")
                || fl.contains("dokany") && vl.contains("drive")
            {
                let target = {
                    let my_drive_en = PathBuf::from(&root).join("My Drive");
                    let my_drive_ru = PathBuf::from(&root).join("Мой диск");
                    if my_drive_en.is_dir() {
                        my_drive_en.to_string_lossy().into_owned()
                    } else if my_drive_ru.is_dir() {
                        my_drive_ru.to_string_lossy().into_owned()
                    } else {
                        root.clone()
                    }
                };
                let label = if vol.is_empty() {
                    format!("Google Диск ({ch}:)")
                } else {
                    format!("{vol} ({ch}:)")
                };
                push_unique(format!("gdrive-drive-{ch}"), "gdrive", label, target);
            }
        }
    }

    // 2. Check user profile cloud folders (Google Drive, OneDrive, Dropbox, YandexDisk)
    if let Some(home) = dirs::home_dir() {
        for sub in ["Google Drive", "Google Диск", "My Drive"] {
            let p = home.join(sub);
            if p.is_dir() {
                push_unique(
                    format!("gdrive-home-{sub}"),
                    "gdrive",
                    "Google Диск".to_string(),
                    p.to_string_lossy().into_owned(),
                );
            }
        }
        let dropbox = home.join("Dropbox");
        if dropbox.is_dir() {
            push_unique(
                "dropbox-home".into(),
                "dropbox",
                "Dropbox".into(),
                dropbox.to_string_lossy().into_owned(),
            );
        }
        let yandex = home.join("YandexDisk");
        if yandex.is_dir() {
            push_unique(
                "yandex-home".into(),
                "yandex",
                "Яндекс Диск".into(),
                yandex.to_string_lossy().into_owned(),
            );
        }
    }

    for env_key in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
        if let Ok(val) = std::env::var(env_key) {
            let p = Path::new(&val);
            if p.is_dir() {
                let label = if env_key == "OneDriveCommercial" {
                    "OneDrive — Работа".to_string()
                } else {
                    "OneDrive — Личный".to_string()
                };
                push_unique(env_key.to_lowercase(), "onedrive", label, val);
            }
        }
    }

    let gdrive_exe = find_gdrive_desktop_exe();
    let has_rclone = find_rclone_exe().is_some();
    let rclone_remotes = if has_rclone {
        list_rclone_remotes()
    } else {
        Vec::new()
    };

    CloudEnvironment {
        detected_clouds: detected,
        has_gdrive_desktop: gdrive_exe.is_some(),
        gdrive_exe,
        has_rclone,
        rclone_remotes,
    }
}

pub fn pick_folder(title: &str) -> Option<String> {
    rfd::FileDialog::new()
        .set_title(title)
        .pick_folder()
        .map(|p| p.to_string_lossy().into_owned())
}

pub fn open_recycle_bin() -> Result<(), String> {
    Command::new("explorer.exe")
        .arg("shell:RecycleBinFolder")
        .spawn()
        .map_err(|e| format!("Не удалось открыть Корзину: {e}"))?;
    Ok(())
}

pub fn launch_gdrive_desktop() -> Result<(), String> {
    let exe = find_gdrive_desktop_exe()
        .ok_or("Google Drive для компьютера не установлен")?;
    Command::new(exe)
        .spawn()
        .map_err(|e| format!("Не удалось запустить Google Диск: {e}"))?;
    Ok(())
}
