use crate::archive::find_in_path;
use serde::Serialize;
use std::ffi::OsStr;
use std::io::Read;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;
use windows_sys::Win32::NetworkManagement::WNet::{
    CONNECT_TEMPORARY, CONNECT_UPDATE_PROFILE, NETRESOURCEW, RESOURCETYPE_DISK,
    WNetAddConnection2W, WNetCancelConnection2W, WNetGetConnectionW,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD, RegGetValueW,
};

const CREATE_NO_WINDOW: u32 = 0x08000000;
const DRIVE_REMOTE: u32 = 4;

const WIN_NO_ERROR: u32 = 0;
const WIN_ERROR_ACCESS_DENIED: u32 = 5;
const WIN_ERROR_BAD_NETPATH: u32 = 53;
const WIN_ERROR_NETWORK_ACCESS_DENIED: u32 = 65;
const WIN_ERROR_BAD_NET_NAME: u32 = 67;
const WIN_ERROR_ALREADY_ASSIGNED: u32 = 85;
const WIN_ERROR_INVALID_PASSWORD: u32 = 86;
const WIN_ERROR_MORE_DATA: u32 = 234;
const WIN_ERROR_CONNECTION_UNAVAIL: u32 = 1201;
const WIN_ERROR_SESSION_CREDENTIAL_CONFLICT: u32 = 1219;
const WIN_ERROR_NO_NETWORK: u32 = 1222;
const WIN_ERROR_LOGON_FAILURE: u32 = 1326;
const WIN_ERROR_NOT_CONNECTED: u32 = 2250;

static RCLONE_CHILDREN: OnceLock<Mutex<Vec<Child>>> = OnceLock::new();

fn rclone_pool() -> &'static Mutex<Vec<Child>> {
    RCLONE_CHILDREN.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn cleanup_rclone_mounts() {
    if let Ok(mut list) = rclone_pool().lock() {
        for child in list.iter_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        list.clear();
    }
}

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

#[derive(Debug, Clone, Serialize, Default)]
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

fn wide_buf_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len]).trim().to_string()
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

fn srgb_channel_to_linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Converts an 8-bit sRGB color into its perceptual OKLCH hue in `[0.0, 360.0)`.
/// Matches CSS `oklch(... var(--h))` accurately (unlike naive HSL hue).
pub fn srgb_to_oklch_hue(r: u8, g: u8, b: u8) -> f32 {
    let lr = srgb_channel_to_linear(r as f64 / 255.0);
    let lg = srgb_channel_to_linear(g as f64 / 255.0);
    let lb = srgb_channel_to_linear(b as f64 / 255.0);

    // Björn Ottosson sRGB linear -> LMS -> OKLab
    let l = 0.4122214708 * lr + 0.5363325363 * lg + 0.0514459929 * lb;
    let m = 0.2119034982 * lr + 0.6806995451 * lg + 0.1073969566 * lb;
    let s = 0.0883024619 * lr + 0.2817188376 * lg + 0.6299787005 * lb;

    let l_ = l.cbrt();
    let m_ = m.cbrt();
    let s_ = s.cbrt();

    let a = 1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_;
    let b_ok = 0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_;

    let chroma = (a * a + b_ok * b_ok).sqrt();
    if chroma < 1e-4 {
        return 272.0;
    }
    let mut hue = b_ok.atan2(a).to_degrees().rem_euclid(360.0);
    if hue >= 360.0 || !hue.is_finite() {
        hue = 0.0;
    }
    ((hue * 10.0).round() / 10.0) as f32 % 360.0
}

pub fn detect_windows_accent_hue() -> Option<f32> {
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
    let r = (abgr & 0xFF) as u8;
    let g = ((abgr >> 8) & 0xFF) as u8;
    let b = ((abgr >> 16) & 0xFF) as u8;
    Some(srgb_to_oklch_hue(r, g, b))
}

pub fn available_drive_letters() -> Vec<String> {
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in (3..26u8).rev() {
        if (mask & (1 << i)) == 0 {
            let ch = (b'A' + i) as char;
            out.push(format!("{ch}:"));
        }
    }
    out
}

/// Strictly validates a Windows mapped drive letter (`D:`..`Z:`, or `"AUTO"` when allowed).
/// Explicitly rejects `*`, `A:`..`C:`, flags, and arbitrary strings.
pub fn validate_drive_letter(letter: &str, allow_auto: bool) -> Result<String, String> {
    let cleaned = letter.trim().trim_end_matches('\\').to_ascii_uppercase();
    if allow_auto && (cleaned.is_empty() || cleaned == "AUTO") {
        return Ok("AUTO".to_string());
    }
    let bytes = cleaned.as_bytes();
    let ch = match bytes {
        [c] if (b'D'..=b'Z').contains(c) => *c as char,
        [c, b':'] if (b'D'..=b'Z').contains(c) => *c as char,
        _ => {
            return Err(format!(
                "Некорректная буква диска «{}» (допустимы только D:–Z:)",
                letter.trim()
            ));
        }
    };
    Ok(format!("{ch}:"))
}

pub fn validate_rclone_remote(remote: &str) -> Result<String, String> {
    let clean = remote.trim().trim_end_matches(':');
    if clean.is_empty()
        || clean.len() > 128
        || clean.starts_with('-')
        || !clean
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err("Некорректное имя rclone remote (разрешены латиница, цифры, . _ -)".into());
    }
    Ok(clean.to_string())
}

fn wnet_get_remote(letter: &str) -> (Option<String>, &'static str) {
    let local_w = to_wide_null(letter);
    let mut len: u32 = 512;
    let mut buf = vec![0u16; len as usize];
    let mut code = unsafe { WNetGetConnectionW(local_w.as_ptr(), buf.as_mut_ptr(), &mut len) };
    if code == WIN_ERROR_MORE_DATA && len > 0 && len <= 32768 {
        buf.resize(len as usize, 0);
        code = unsafe { WNetGetConnectionW(local_w.as_ptr(), buf.as_mut_ptr(), &mut len) };
    }
    match code {
        WIN_NO_ERROR => {
            let remote = wide_buf_to_string(&buf);
            (
                if remote.is_empty() { None } else { Some(remote) },
                "Подключён",
            )
        }
        WIN_ERROR_CONNECTION_UNAVAIL => {
            let remote = wide_buf_to_string(&buf);
            (
                if remote.is_empty() { None } else { Some(remote) },
                "Отключён",
            )
        }
        _ => (None, "Подключён"),
    }
}

pub fn list_mapped_network_drives() -> Vec<MappedNetworkDrive> {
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
        if dtype == DRIVE_REMOTE {
            let (remote_opt, status) = wnet_get_remote(&letter);
            drives.push(MappedNetworkDrive {
                letter,
                path: root.clone(),
                remote: remote_opt.unwrap_or(root),
                status: status.to_string(),
            });
        }
    }
    drives.sort_by(|a, b| a.letter.cmp(&b.letter));
    drives
}

fn format_wnet_error(code: u32, action: &str) -> String {
    match code {
        WIN_ERROR_ACCESS_DENIED | WIN_ERROR_NETWORK_ACCESS_DENIED => {
            format!("{action}: отказано в доступе (код {code})")
        }
        WIN_ERROR_BAD_NETPATH | WIN_ERROR_BAD_NET_NAME => {
            format!("{action}: сетевой путь не найден (код {code})")
        }
        WIN_ERROR_ALREADY_ASSIGNED => {
            format!("{action}: буква диска уже занята (код {code})")
        }
        WIN_ERROR_INVALID_PASSWORD | WIN_ERROR_LOGON_FAILURE => {
            format!("{action}: неверный логин или пароль (код {code})")
        }
        WIN_ERROR_SESSION_CREDENTIAL_CONFLICT => {
            format!("{action}: конфликт существующего подключения к этому серверу (код {code})")
        }
        WIN_ERROR_NO_NETWORK => format!("{action}: сеть недоступна (код {code})"),
        WIN_ERROR_NOT_CONNECTED => format!("{action}: диск не подключён (код {code})"),
        _ => format!("{action}: ошибка Windows WNet (код {code})"),
    }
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
    let remote_lower = remote.to_ascii_lowercase();
    let is_unc = remote.starts_with(r"\\");
    let is_https = remote_lower.starts_with("https://");
    let is_http = remote_lower.starts_with("http://");
    if !is_unc && !is_https && !is_http {
        return Err("Путь должен начинаться с \\\\ (SMB/UNC) или https:// (WebDAV)".into());
    }

    let user_clean = username.trim();
    if is_http && (!user_clean.is_empty() || !password.is_empty()) {
        return Err(
            "Передача учётных данных по незашифрованному HTTP запрещена — используйте https:// или \\\\server\\share"
                .into(),
        );
    }

    let validated = validate_drive_letter(letter, true)?;
    let target_letter = if validated == "AUTO" {
        available_drive_letters()
            .into_iter()
            .next()
            .ok_or_else(|| "Нет свободных букв диска (D:–Z:)".to_string())?
    } else {
        validated
    };

    let mut local_w = to_wide_null(&target_letter);
    let mut remote_w = to_wide_null(remote);
    let user_w = if user_clean.is_empty() {
        None
    } else {
        Some(to_wide_null(user_clean))
    };
    let pass_w = if password.is_empty() {
        None
    } else {
        Some(to_wide_null(password))
    };

    let nr = NETRESOURCEW {
        dwScope: 0,
        dwType: RESOURCETYPE_DISK,
        dwDisplayType: 0,
        dwUsage: 0,
        lpLocalName: local_w.as_mut_ptr(),
        lpRemoteName: remote_w.as_mut_ptr(),
        lpComment: std::ptr::null_mut(),
        lpProvider: std::ptr::null_mut(),
    };

    let flags = if persistent {
        CONNECT_UPDATE_PROFILE
    } else {
        CONNECT_TEMPORARY
    };

    let code = unsafe {
        WNetAddConnection2W(
            &nr,
            pass_w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            user_w.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            flags,
        )
    };

    if code != WIN_NO_ERROR {
        return Err(format_wnet_error(code, "Не удалось подключить сетевой диск"));
    }

    Ok(format!("{target_letter}\\"))
}

pub fn disconnect_network_drive(letter: &str) -> Result<(), String> {
    let valid_letter = validate_drive_letter(letter, false)?;
    let local_w = to_wide_null(&valid_letter);
    let code = unsafe { WNetCancelConnection2W(local_w.as_ptr(), CONNECT_UPDATE_PROFILE, 1) };
    if code == WIN_NO_ERROR {
        return Ok(());
    }
    if code == WIN_ERROR_NOT_CONNECTED {
        // Try cancelling non-persistent connection too
        let code2 = unsafe { WNetCancelConnection2W(local_w.as_ptr(), 0, 1) };
        if code2 == WIN_NO_ERROR {
            return Ok(());
        }
    }
    Err(format_wnet_error(
        code,
        &format!("Не удалось отключить {valid_letter}"),
    ))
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
        if direct.is_file() {
            return Some(direct.to_string_lossy().into_owned());
        }
        if let Ok(entries) = std::fs::read_dir(&root) {
            for ent in entries.filter_map(Result::ok) {
                let cand = ent.path().join("GoogleDriveFS.exe");
                if cand.is_file() {
                    return Some(cand.to_string_lossy().into_owned());
                }
            }
        }
    }
    None
}

pub fn find_rclone_exe() -> Option<PathBuf> {
    if let Some(p) = find_in_path("rclone.exe") {
        return Some(p);
    }
    let candidates = [
        r"C:\Program Files\rclone\rclone.exe",
        r"C:\rclone\rclone.exe",
    ];
    for c in candidates {
        let p = PathBuf::from(c);
        if p.is_file() {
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
        .filter(|l| validate_rclone_remote(l).is_ok())
        .collect()
}

pub fn rclone_mount_drive(remote: &str, letter: &str) -> Result<String, String> {
    let exe = find_rclone_exe().ok_or("rclone не найден в системе")?;
    let clean_remote = validate_rclone_remote(remote)?;
    let mount_point = validate_drive_letter(letter, false)?;

    let mut child = Command::new(exe)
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
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Не удалось запустить rclone mount: {e}"))?;

    // Briefly probe for immediate startup failure (e.g., missing WinFsp or bad remote)
    thread::sleep(Duration::from_millis(300));
    match child.try_wait() {
        Ok(Some(status)) => {
            let mut err_buf = String::new();
            if let Some(mut stderr) = child.stderr.take() {
                let _ = stderr.read_to_string(&mut err_buf);
            }
            let detail = err_buf.trim();
            if detail.is_empty() {
                return Err(format!("rclone mount завершился сразу (код {status})"));
            }
            return Err(format!("Ошибка rclone mount: {detail}"));
        }
        Ok(None) => {
            if let Ok(mut pool) = rclone_pool().lock() {
                // Reap any previously exited children first
                pool.retain_mut(|c| matches!(c.try_wait(), Ok(None)));
                pool.push(child);
            }
        }
        Err(_) => {}
    }

    Ok(format!("{mount_point}\\"))
}

fn collect_local_profile_clouds(
    detected: &mut Vec<DetectedCloudDrive>,
    seen_paths: &mut std::collections::HashSet<String>,
) {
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

    if let Some(home) = dirs::home_dir() {
        for sub in ["Google Drive", "Google Диск", "My Drive"] {
            let p = home.join(sub);
            if p.is_dir() {
                push_unique(
                    format!("gdrive-home-{}", sub.to_lowercase()),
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
}

/// Instant non-blocking cloud check for fast bootstrap (local profile folders + exe checks only;
/// skips slow `rclone listremotes` and remote volume queries).
pub fn detect_cloud_environment_fast() -> CloudEnvironment {
    let mut detected = Vec::new();
    let mut seen_paths = std::collections::HashSet::<String>::new();
    collect_local_profile_clouds(&mut detected, &mut seen_paths);

    let gdrive_exe = find_gdrive_desktop_exe();
    let has_rclone = find_rclone_exe().is_some();

    CloudEnvironment {
        detected_clouds: detected,
        has_gdrive_desktop: gdrive_exe.is_some(),
        gdrive_exe,
        has_rclone,
        rclone_remotes: Vec::new(),
    }
}

/// Full cloud environment scan (called asynchronously via `list_network_and_cloud`).
pub fn detect_cloud_environment() -> CloudEnvironment {
    let mut detected = Vec::new();
    let mut seen_paths = std::collections::HashSet::<String>::new();

    // 1. Detect Google Drive for Desktop virtual drives (skipping offline DRIVE_REMOTE)
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26u8 {
        if (mask & (1 << i)) == 0 {
            continue;
        }
        let ch = (b'A' + i) as char;
        let root = format!("{ch}:\\");
        let wide = to_wide_null(&root);
        let dtype = unsafe { GetDriveTypeW(wide.as_ptr()) };
        if dtype == DRIVE_REMOTE {
            continue;
        }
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
            let vol = wide_buf_to_string(&vol_buf);
            let fsn = wide_buf_to_string(&fs_buf);
            let vl = vol.to_lowercase();
            let fl = fsn.to_lowercase();
            if vl.contains("google")
                || vl.contains("мой диск")
                || vl.contains("my drive")
                || fl.contains("google")
                || (fl.contains("dokany") && vl.contains("drive"))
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
                let key = target.to_lowercase();
                if seen_paths.insert(key) {
                    detected.push(DetectedCloudDrive {
                        id: format!("gdrive-drive-{}", ch.to_ascii_lowercase()),
                        provider: "gdrive".to_string(),
                        name: label,
                        path: target,
                        auto_detected: true,
                    });
                }
            }
        }
    }

    // 2. Local profile cloud folders
    collect_local_profile_clouds(&mut detected, &mut seen_paths);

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_srgb_to_oklch_hue_accuracy() {
        let h_red = srgb_to_oklch_hue(255, 0, 0);
        assert!(
            (h_red - 29.2).abs() < 1.0,
            "pure red OKLCH hue expected ~29.2°, got {h_red}"
        );
        let h_green = srgb_to_oklch_hue(0, 255, 0);
        assert!(
            (h_green - 142.5).abs() < 1.0,
            "pure green OKLCH hue expected ~142.5°, got {h_green}"
        );
        let h_blue = srgb_to_oklch_hue(0, 0, 255);
        assert!(
            (h_blue - 264.1).abs() < 1.0,
            "pure blue OKLCH hue expected ~264.1°, got {h_blue}"
        );
        // Must always stay in [0.0, 360.0)
        for &(r, g, b) in &[(0, 0, 0), (255, 255, 255), (128, 128, 128), (255, 0, 1)] {
            let h = srgb_to_oklch_hue(r, g, b);
            assert!((0.0..360.0).contains(&h), "hue out of bounds: {h}");
        }
    }

    #[test]
    fn test_drive_letter_validation() {
        assert_eq!(validate_drive_letter("Z:", false).unwrap(), "Z:");
        assert_eq!(validate_drive_letter("d", false).unwrap(), "D:");
        assert_eq!(validate_drive_letter("g:\\", false).unwrap(), "G:");
        assert_eq!(validate_drive_letter("AUTO", true).unwrap(), "AUTO");
        assert_eq!(validate_drive_letter("", true).unwrap(), "AUTO");

        // Security rejections
        assert!(validate_drive_letter("*", false).is_err());
        assert!(validate_drive_letter("*", true).is_err());
        assert!(validate_drive_letter("C:", false).is_err());
        assert!(validate_drive_letter("A:", true).is_err());
        assert!(validate_drive_letter("AUTO", false).is_err());
        assert!(validate_drive_letter("Z: /delete", false).is_err());
    }

    #[test]
    fn test_http_cleartext_credentials_rejected() {
        let res = map_network_drive("Z:", "http://example.com/dav", "user", "pass", false);
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("HTTP"));
    }

    #[test]
    fn test_rclone_remote_validation() {
        assert_eq!(validate_rclone_remote("gdrive:").unwrap(), "gdrive");
        assert_eq!(validate_rclone_remote("my_drive-1.0").unwrap(), "my_drive-1.0");
        assert!(validate_rclone_remote("--config=/evil").is_err());
        assert!(validate_rclone_remote("a b").is_err());
        assert!(validate_rclone_remote("").is_err());
    }

    #[test]
    fn test_detected_cloud_ids_are_lowercase() {
        let env = detect_cloud_environment_fast();
        for cloud in &env.detected_clouds {
            assert_eq!(
                cloud.id,
                cloud.id.to_lowercase(),
                "cloud id must be lowercase to match sanitized hidden_clouds: {}",
                cloud.id
            );
        }
    }
}
