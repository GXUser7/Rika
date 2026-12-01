use serde::Serialize;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalUnlock,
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

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

pub fn open_item(path: &str) -> Result<(), String> {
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
    let prog86 = std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".into());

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
        if let Some(p) = paths.into_iter().find(|p| Path::new(p).exists()) {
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
    Command::new(exe)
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

    if Command::new("wt.exe")
        .arg("-d")
        .arg(working)
        .spawn()
        .is_ok()
    {
        return Ok(());
    }

    Command::new("powershell.exe")
        .arg("-NoExit")
        .arg("-Command")
        .arg(format!("Set-Location -LiteralPath '{}'", working.to_string_lossy().replace('\'', "''")))
        .spawn()
        .map_err(|e| format!("Не удалось открыть терминал: {e}"))?;
    Ok(())
}

pub fn show_in_explorer(path: &str) -> Result<(), String> {
    Command::new("explorer.exe")
        .arg(format!("/select,{path}"))
        .spawn()
        .map_err(|e| format!("Не удалось открыть Проводник Windows: {e}"))?;
    Ok(())
}

pub fn show_win_properties(path: &str) -> Result<(), String> {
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
        .add_filter("Изображения", &["png", "jpg", "jpeg", "webp", "bmp"])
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
        if !ptr.is_null() {
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            GlobalUnlock(hmem);
        }
        SetClipboardData(CF_UNICODETEXT, hmem);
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
        if !ptr.is_null() {
            let df = ptr as *mut DROPFILES;
            (*df).pFiles = hdr_size as u32;
            (*df).fWide = 1;
            let data_ptr = ptr.add(hdr_size) as *mut u16;
            std::ptr::copy_nonoverlapping(wide_list.as_ptr(), data_ptr, wide_list.len());
            GlobalUnlock(hdrop);
        }
        SetClipboardData(CF_HDROP, hdrop);

        // Set Preferred DropEffect so Windows Explorer also knows Copy vs Cut
        let fmt_name = to_wide_null("Preferred DropEffect");
        let fmt_id = RegisterClipboardFormatW(fmt_name.as_ptr());
        if fmt_id != 0 {
            let heff = GlobalAlloc(GMEM_MOVEABLE, 4);
            if !heff.is_null() {
                let p = GlobalLock(heff) as *mut u32;
                if !p.is_null() {
                    *p = if is_cut { DROPEFFECT_MOVE } else { DROPEFFECT_COPY };
                    GlobalUnlock(heff);
                }
                SetClipboardData(fmt_id, heff);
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
    unsafe {
        if IsClipboardFormatAvailable(CF_HDROP) == 0 {
            return Ok(ClipboardFiles {
                paths: Vec::new(),
                is_cut: false,
            });
        }
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return Err("Буфер обмена занят".into());
        }

        let mut paths = Vec::new();
        let hdrop = GetClipboardData(CF_HDROP);
        if !hdrop.is_null() {
            let count = DragQueryFileW(hdrop as _, u32::MAX, std::ptr::null_mut(), 0);
            for i in 0..count {
                let len = DragQueryFileW(hdrop as _, i, std::ptr::null_mut(), 0);
                if len > 0 {
                    let mut buf = vec![0u16; (len + 1) as usize];
                    DragQueryFileW(hdrop as _, i, buf.as_mut_ptr(), len + 1);
                    let s = String::from_utf16_lossy(&buf[..len as usize]);
                    if PathBuf::from(&s).exists() {
                        paths.push(s);
                    }
                }
            }
        }

        let mut is_cut = false;
        let fmt_name = to_wide_null("Preferred DropEffect");
        let fmt_id = RegisterClipboardFormatW(fmt_name.as_ptr());
        if fmt_id != 0 {
            let heff = GetClipboardData(fmt_id);
            if !heff.is_null() {
                let p = GlobalLock(heff) as *const u32;
                if !p.is_null() {
                    is_cut = (*p & DROPEFFECT_MOVE) != 0;
                    GlobalUnlock(heff);
                }
            }
        }

        CloseClipboard();
        Ok(ClipboardFiles { paths, is_cut })
    }
}

pub fn has_winrar() -> bool {
    Path::new(r"C:\Program Files\WinRAR\Rar.exe").exists()
        || Path::new(r"C:\Program Files (x86)\WinRAR\Rar.exe").exists()
}

pub fn open_url(url: &str) -> Result<(), String> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("Некорректная ссылка".into());
    }
    open_item(url)
}
