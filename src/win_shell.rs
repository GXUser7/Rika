use serde::Serialize;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows_sys::Win32::UI::Shell::{
    DROPFILES, DragQueryFileW, SEE_MASK_INVOKEIDLIST, SHELLEXECUTEINFOW, ShellExecuteExW,
    ShellExecuteW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;
const DROPEFFECT_COPY: u32 = 1;
const DROPEFFECT_MOVE: u32 = 2;

#[derive(Debug, Clone, Serialize)]
pub struct InstalledApp {
    pub name: String,
    pub exe: String,
    pub icon: String,
}

struct ComGuard {
    initialized: bool,
}

impl ComGuard {
    fn init_sta() -> Self {
        let hr = unsafe {
            CoInitializeEx(
                std::ptr::null(),
                (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
            )
        };
        // S_OK (0) or S_FALSE (1) both require a matching CoUninitialize
        Self {
            initialized: hr >= 0,
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.initialized {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

pub fn open_item(path: &str) -> Result<(), String> {
    let _com = ComGuard::init_sta();
    let verb = to_wide_null("open");
    let file = to_wide_null(path);
    let res = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if (res as isize) <= 32 {
        return Err(format!("Не удалось открыть файл (код {})", res as isize));
    }
    Ok(())
}

pub fn open_with_dialog(path: &str) -> Result<(), String> {
    Command::new("rundll32.exe")
        .arg("shell32.dll,OpenAs_RunDLL")
        .arg(path)
        .spawn()
        .map_err(|e| format!("Не удалось открыть диалог выбора программы: {e}"))?;
    Ok(())
}

pub fn detect_installed_apps() -> Vec<InstalledApp> {
    let local_app = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let prog = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
    let prog86 =
        std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".into());

    let candidates: Vec<(&str, &str, Vec<String>)> = vec![
        (
            "Visual Studio Code",
            "code",
            vec![
                format!(r"{local_app}\Programs\Microsoft VS Code\Code.exe"),
                format!(r"{prog}\Microsoft VS Code\Code.exe"),
            ],
        ),
        (
            "Antigravity IDE",
            "apps",
            vec![
                format!(r"{local_app}\Programs\Antigravity\Antigravity.exe"),
                format!(r"{local_app}\Antigravity\Antigravity.exe"),
            ],
        ),
        (
            "Notepad++",
            "text",
            vec![
                format!(r"{prog}\Notepad++\notepad++.exe"),
                format!(r"{prog86}\Notepad++\notepad++.exe"),
            ],
        ),
        (
            "Sublime Text",
            "text",
            vec![format!(r"{prog}\Sublime Text\sublime_text.exe")],
        ),
        (
            "WinRAR",
            "archive",
            vec![
                format!(r"{prog}\WinRAR\WinRAR.exe"),
                format!(r"{prog86}\WinRAR\WinRAR.exe"),
            ],
        ),
        (
            "7-Zip",
            "archive",
            vec![format!(r"{prog}\7-Zip\7zFM.exe")],
        ),
        (
            "Блокнот",
            "text",
            vec![r"C:\Windows\System32\notepad.exe".to_string()],
        ),
        (
            "Paint",
            "image",
            vec![r"C:\Windows\System32\mspaint.exe".to_string()],
        ),
    ];

    let mut found = Vec::new();
    for (name, icon, paths) in candidates {
        if let Some(p) = paths.into_iter().find(|p| Path::new(p).is_file()) {
            found.push(InstalledApp {
                name: name.to_string(),
                exe: p,
                icon: icon.to_string(),
            });
        }
    }
    found
}

pub fn open_with_app(exe: &str, target: &str) -> Result<(), String> {
    let exe_clean = exe.trim();
    if exe_clean.is_empty() {
        return Err("Не указан путь к приложению".into());
    }
    let exe_path = Path::new(exe_clean);
    let in_detected = detect_installed_apps()
        .iter()
        .any(|app| app.exe.eq_ignore_ascii_case(exe_clean));
    let valid_ext = exe_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "exe" | "cmd" | "bat"));

    if !exe_path.is_file() || (!in_detected && !valid_ext) {
        return Err("Указанный исполняемый файл недопустим или не найден".into());
    }
    if target.trim().is_empty() || !Path::new(target).exists() {
        return Err("Целевой файл или папка не найдены".into());
    }

    Command::new(exe_path)
        .arg(target)
        .spawn()
        .map_err(|e| format!("Не удалось запустить приложение: {e}"))?;
    Ok(())
}

pub fn open_in_terminal(dir_path: &str) -> Result<(), String> {
    let dir = Path::new(dir_path);
    let working = if dir.is_dir() {
        dir
    } else {
        dir.parent().unwrap_or(dir)
    };
    if !working.is_dir() {
        return Err("Папка для запуска терминала не найдена".into());
    }

    // Handle Windows Terminal `-d` trailing backslash quoting bug on drive roots (`C:\` -> `C:\.`)
    let wt_dir_str = working.to_string_lossy();
    let wt_arg = if wt_dir_str.ends_with('\\') {
        format!("{wt_dir_str}.")
    } else {
        wt_dir_str.into_owned()
    };

    if Command::new("wt.exe")
        .arg("-d")
        .arg(&wt_arg)
        .spawn()
        .is_ok()
    {
        return Ok(());
    }

    // Zero `-Command` string interpolation — set CWD directly to prevent PowerShell injection!
    Command::new("powershell.exe")
        .arg("-NoExit")
        .current_dir(working)
        .spawn()
        .map_err(|e| format!("Не удалось открыть терминал: {e}"))?;
    Ok(())
}

pub fn show_in_explorer(path: &str) -> Result<(), String> {
    if path.is_empty() || path.contains('"') || path.contains('\0') {
        return Err("Некорректный путь для Проводника Windows".into());
    }
    // Quote path cleanly via raw_arg so paths with commas `,` or spaces select accurately
    Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{path}\""))
        .spawn()
        .map_err(|e| format!("Не удалось открыть Проводник Windows: {e}"))?;
    Ok(())
}

pub fn show_win_properties(path: &str) -> Result<(), String> {
    let _com = ComGuard::init_sta();
    let verb = to_wide_null("properties");
    let file = to_wide_null(path);
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_INVOKEIDLIST;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.nShow = SW_SHOWNORMAL;

    let ok = unsafe { ShellExecuteExW(&mut info) };
    if ok == 0 {
        return Err("Не удалось открыть системные свойства Windows".into());
    }
    Ok(())
}

pub fn open_new_window(path: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Command::new(exe)
        .arg(path)
        .spawn()
        .map_err(|e| format!("Не удалось открыть новое окно Rika: {e}"))?;
    Ok(())
}

pub fn pick_background_photo() -> Option<String> {
    rfd::FileDialog::new()
        .set_title("Выберите фото для фона Rika")
        .add_filter("Изображения", &["png", "jpg", "jpeg", "webp", "bmp", "avif"])
        .pick_file()
        .map(|p| p.to_string_lossy().into_owned())
}

pub fn clipboard_set_text(text: &str) -> Result<(), String> {
    let wide = to_wide_null(text);
    let byte_len = wide.len() * 2;
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return Err("Буфер обмена занят".into());
        }
        EmptyClipboard();
        let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
        if hmem.is_null() {
            CloseClipboard();
            return Err("Не удалось выделить память для буфера".into());
        }
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            GlobalFree(hmem);
            CloseClipboard();
            return Err("Не удалось заблокировать память буфера".into());
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        GlobalUnlock(hmem);
        if SetClipboardData(CF_UNICODETEXT, hmem).is_null() {
            GlobalFree(hmem);
            CloseClipboard();
            return Err("Не удалось записать текст в буфер обмена".into());
        }
        CloseClipboard();
    }
    Ok(())
}

/// Native Windows CF_HDROP + Preferred DropEffect clipboard (compatible with Windows Explorer!)
pub fn clipboard_set_files(paths: &[String], is_cut: bool) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }

    let mut wide_list: Vec<u16> = Vec::new();
    for p in paths {
        wide_list.extend(OsStr::new(p).encode_wide());
        wide_list.push(0);
    }
    wide_list.push(0); // double null terminator

    let hdr_size = std::mem::size_of::<DROPFILES>();
    let total_bytes = hdr_size + wide_list.len() * 2;

    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return Err("Буфер обмена Windows занят".into());
        }
        EmptyClipboard();

        let hdrop = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes);
        if hdrop.is_null() {
            CloseClipboard();
            return Err("Ошибка выделения памяти CF_HDROP".into());
        }
        let ptr = GlobalLock(hdrop) as *mut u8;
        if ptr.is_null() {
            GlobalFree(hdrop);
            CloseClipboard();
            return Err("Ошибка блокировки памяти CF_HDROP".into());
        }
        let df = ptr as *mut DROPFILES;
        (*df).pFiles = hdr_size as u32;
        (*df).fWide = 1;
        let data_ptr = ptr.add(hdr_size) as *mut u16;
        std::ptr::copy_nonoverlapping(wide_list.as_ptr(), data_ptr, wide_list.len());
        GlobalUnlock(hdrop);
        if SetClipboardData(CF_HDROP, hdrop).is_null() {
            GlobalFree(hdrop);
            CloseClipboard();
            return Err("Не удалось поместить файлы в буфер обмена".into());
        }

        // Set Preferred DropEffect so Windows Explorer also knows Copy vs Cut
        let fmt_name = to_wide_null("Preferred DropEffect");
        let fmt_id = RegisterClipboardFormatW(fmt_name.as_ptr());
        if fmt_id != 0 {
            let heff = GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of::<u32>());
            if !heff.is_null() {
                let p = GlobalLock(heff) as *mut u32;
                if p.is_null() {
                    GlobalFree(heff);
                } else {
                    *p = if is_cut {
                        DROPEFFECT_MOVE
                    } else {
                        DROPEFFECT_COPY
                    };
                    GlobalUnlock(heff);
                    if SetClipboardData(fmt_id, heff).is_null() {
                        GlobalFree(heff);
                    }
                }
            }
        }

        CloseClipboard();
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct ClipboardFiles {
    pub paths: Vec<String>,
    pub is_cut: bool,
}

pub fn clipboard_get_files() -> Result<ClipboardFiles, String> {
    let (raw_paths, is_cut) = unsafe {
        if IsClipboardFormatAvailable(CF_HDROP) == 0 {
            return Ok(ClipboardFiles {
                paths: Vec::new(),
                is_cut: false,
            });
        }
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return Err("Буфер обмена занят".into());
        }

        let mut raw_paths = Vec::new();
        let hdrop = GetClipboardData(CF_HDROP);
        if !hdrop.is_null() {
            let count = DragQueryFileW(hdrop as _, u32::MAX, std::ptr::null_mut(), 0);
            for i in 0..count {
                let len = DragQueryFileW(hdrop as _, i, std::ptr::null_mut(), 0);
                if len > 0 {
                    let mut buf = vec![0u16; (len + 1) as usize];
                    let copied = DragQueryFileW(hdrop as _, i, buf.as_mut_ptr(), len + 1);
                    if copied > 0 {
                        let actual = (copied as usize).min(buf.len());
                        let s = String::from_utf16_lossy(&buf[..actual]);
                        raw_paths.push(s);
                    }
                }
            }
        }

        let mut is_cut = false;
        let fmt_name = to_wide_null("Preferred DropEffect");
        let fmt_id = RegisterClipboardFormatW(fmt_name.as_ptr());
        if fmt_id != 0 {
            let heff = GetClipboardData(fmt_id);
            if !heff.is_null() && GlobalSize(heff) >= std::mem::size_of::<u32>() {
                let p = GlobalLock(heff) as *const u32;
                if !p.is_null() {
                    is_cut = (*p & DROPEFFECT_MOVE) != 0;
                    GlobalUnlock(heff);
                }
            }
        }

        // Release global clipboard lock BEFORE running any disk/SMB `.exists()` I/O!
        CloseClipboard();
        (raw_paths, is_cut)
    };

    let paths = raw_paths
        .into_iter()
        .filter(|s| PathBuf::from(s).exists())
        .collect();

    Ok(ClipboardFiles { paths, is_cut })
}

pub fn has_winrar() -> bool {
    Path::new(r"C:\Program Files\WinRAR\Rar.exe").is_file()
        || Path::new(r"C:\Program Files (x86)\WinRAR\Rar.exe").is_file()
        || crate::archive::find_in_path("Rar.exe").is_some()
}

pub fn validate_http_url(url: &str) -> Result<&str, String> {
    let trimmed = url.trim();
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .ok_or_else(|| "Допустимы только ссылки http:// или https://".to_string())?;
    if rest.is_empty() || rest.starts_with('/') {
        return Err("Некорректный адрес ссылки".into());
    }
    if trimmed.chars().any(|c| {
        c.is_whitespace()
            || (c as u32) < 0x20
            || c == '\x7f'
            || matches!(c, '"' | '\'' | '`' | '<' | '>')
    }) {
        return Err("Ссылка содержит недопустимые символы".into());
    }
    Ok(trimmed)
}

pub fn open_url(url: &str) -> Result<(), String> {
    let valid = validate_http_url(url)?;
    open_item(valid)
}

#[derive(Debug, Clone, Serialize)]
pub struct DefaultFileManagerStatus {
    pub is_default: bool,
    pub registered_command: Option<String>,
    pub current_exe: String,
    pub needs_path_update: bool,
}

const DEFAULT_FM_SUBKEY: &str = r"Software\Classes\Folder\shell\open\command";

fn expected_default_fm_command(exe_path: &str) -> String {
    format!("\"{}\" \"%1\"", exe_path)
}

fn command_points_to_rika(cmd: &str) -> bool {
    cmd.to_ascii_lowercase().contains("rika.exe")
}

fn read_hkcu_sz(subkey: &str, value_name: Option<&str>) -> Option<String> {
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, REG_EXPAND_SZ, REG_SZ, RegCloseKey, RegOpenKeyExW,
        RegQueryValueExW,
    };
    let sub_w = to_wide_null(subkey);
    let val_w = value_name.map(to_wide_null);
    let val_ptr = val_w
        .as_ref()
        .map(|v| v.as_ptr())
        .unwrap_or(std::ptr::null());
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let mut data_type: u32 = 0;
        let mut byte_len: u32 = 0;
        let rc = RegQueryValueExW(
            hkey,
            val_ptr,
            std::ptr::null_mut(),
            &mut data_type,
            std::ptr::null_mut(),
            &mut byte_len,
        );
        if rc != 0 || (data_type != REG_SZ && data_type != REG_EXPAND_SZ) {
            RegCloseKey(hkey);
            return None;
        }
        let u16_len = (byte_len as usize).div_ceil(2);
        let mut buf = vec![0u16; u16_len.max(1)];
        let rc2 = RegQueryValueExW(
            hkey,
            val_ptr,
            std::ptr::null_mut(),
            &mut data_type,
            buf.as_mut_ptr() as *mut u8,
            &mut byte_len,
        );
        RegCloseKey(hkey);
        if rc2 != 0 {
            return None;
        }
        let actual_u16 = ((byte_len as usize) / 2).min(buf.len());
        let nul = buf[..actual_u16]
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(actual_u16);
        Some(String::from_utf16_lossy(&buf[..nul]))
    }
}

/// Inspects `HKCU\Software\Classes\Folder\shell\open\command` to check whether Rika is the
/// current user's default folder handler (safe HKCU override; never touches desktop/taskbar shell).
pub fn get_default_file_manager_status() -> DefaultFileManagerStatus {
    let current_exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.canonicalize().ok().or(Some(p)))
        .map(|p| {
            let s = p.to_string_lossy().into_owned();
            s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
        })
        .unwrap_or_default();

    let reg_cmd = read_hkcu_sz(DEFAULT_FM_SUBKEY, None);
    let delegate = read_hkcu_sz(DEFAULT_FM_SUBKEY, Some("DelegateExecute"));
    let is_rika = reg_cmd
        .as_deref()
        .is_some_and(command_points_to_rika)
        && delegate.as_deref().unwrap_or("") == "";
    let expected = expected_default_fm_command(&current_exe);
    let needs_path_update = is_rika
        && !current_exe.is_empty()
        && reg_cmd
            .as_deref()
            .is_some_and(|c| !c.eq_ignore_ascii_case(&expected));

    DefaultFileManagerStatus {
        is_default: is_rika,
        registered_command: reg_cmd,
        current_exe,
        needs_path_update,
    }
}

/// Safely enables or disables Rika as the default Windows folder explorer via HKCU registry
/// (zero admin privileges needed, never modifies `explorer.exe` shell, 100% reversible).
pub fn set_default_file_manager(enable: bool) -> Result<DefaultFileManagerStatus, String> {
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
        RegCreateKeyExW, RegDeleteTreeW, RegSetValueExW,
    };

    if enable {
        let exe_path = std::env::current_exe()
            .map_err(|e| format!("Не удалось определить путь к rika.exe: {e}"))?;
        let exe_clean = exe_path
            .canonicalize()
            .unwrap_or(exe_path)
            .to_string_lossy()
            .into_owned();
        let exe_clean = exe_clean.strip_prefix(r"\\?\").unwrap_or(&exe_clean);
        let cmd = expected_default_fm_command(exe_clean);

        let sub_w = to_wide_null(DEFAULT_FM_SUBKEY);
        let cmd_w = to_wide_null(&cmd);
        let del_name_w = to_wide_null("DelegateExecute");
        let empty_w = to_wide_null("");

        unsafe {
            let mut hkey: HKEY = std::ptr::null_mut();
            let rc = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                sub_w.as_ptr(),
                0,
                std::ptr::null_mut(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                std::ptr::null(),
                &mut hkey,
                std::ptr::null_mut(),
            );
            if rc != 0 {
                return Err(format!("Не удалось открыть ветку реестра HKCU (код {rc})"));
            }
            let rc1 = RegSetValueExW(
                hkey,
                std::ptr::null(),
                0,
                REG_SZ,
                cmd_w.as_ptr() as *const u8,
                (cmd_w.len() * 2) as u32,
            );
            let rc2 = RegSetValueExW(
                hkey,
                del_name_w.as_ptr(),
                0,
                REG_SZ,
                empty_w.as_ptr() as *const u8,
                (empty_w.len() * 2) as u32,
            );
            RegCloseKey(hkey);
            if rc1 != 0 || rc2 != 0 {
                return Err(format!(
                    "Не удалось записать параметры реестра (коды {rc1}, {rc2})"
                ));
            }
        }
    } else {
        let sub_w = to_wide_null(DEFAULT_FM_SUBKEY);
        unsafe {
            let rc = RegDeleteTreeW(HKEY_CURRENT_USER, sub_w.as_ptr());
            if rc != 0 && rc != 2 && rc != 3 {
                return Err(format!(
                    "Не удалось удалить ключ реестра HKCU (код {rc})"
                ));
            }
        }
    }

    Ok(get_default_file_manager_status())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_http_url() {
        assert!(validate_http_url("https://github.com/GXUser7/Rika").is_ok());
        assert!(validate_http_url("http://127.0.0.1:8080/test?a=1").is_ok());
        assert!(validate_http_url("file:///C:/Windows/win.ini").is_err());
        assert!(validate_http_url("javascript:alert(1)").is_err());
        assert!(validate_http_url("https://example.com/foo bar").is_err());
        assert!(validate_http_url("https://example.com/\r\nInject").is_err());
        assert!(validate_http_url("https://").is_err());
    }

    #[test]
    fn test_default_fm_command_helpers() {
        let cmd = expected_default_fm_command(r"C:\Apps\Rika\rika.exe");
        assert_eq!(cmd, r#""C:\Apps\Rika\rika.exe" "%1""#);
        assert!(command_points_to_rika(&cmd));
        assert!(!command_points_to_rika(r"explorer.exe %1"));
    }
}
