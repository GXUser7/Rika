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

#[derive(Debug, Clone, Serialize)]
pub struct QuickCommandResult {
    pub launched: bool,
    pub label: String,
    pub cwd: String,
}

const CREATE_NEW_CONSOLE: u32 = 0x00000010;

fn resolve_working_dir(dir_path: &str) -> PathBuf {
    let trimmed = dir_path.trim();
    if !trimmed.is_empty() && !trimmed.starts_with("__") {
        let p = Path::new(trimmed);
        if p.is_dir() {
            return p.to_path_buf();
        }
        if let Some(parent) = p.parent()
            && parent.is_dir()
        {
            return parent.to_path_buf();
        }
    }
    dirs::home_dir()
        .filter(|d| d.is_dir())
        .unwrap_or_else(|| PathBuf::from(r"C:\"))
}

fn find_system_or_path_exe(name: &str, extra_candidates: &[String]) -> Option<PathBuf> {
    for c in extra_candidates {
        let p = PathBuf::from(c);
        if p.is_file() {
            return Some(p);
        }
    }
    let windir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    for base in [
        format!(r"{windir}\System32\{name}"),
        format!(r"{windir}\System32\WindowsPowerShell\v1.0\{name}"),
        format!(r"{windir}\{name}"),
    ] {
        let p = PathBuf::from(base);
        if p.is_file() {
            return Some(p);
        }
    }
    crate::archive::find_in_path(name)
}

fn shell_execute_in_dir(file: &str, params: Option<&str>, cwd: &Path) -> Result<(), String> {
    let _com = ComGuard::init_sta();
    let verb = to_wide_null("open");
    let file_w = to_wide_null(file);
    let params_w = params.map(to_wide_null);
    let dir_w = to_wide_null(&cwd.to_string_lossy());
    let res = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file_w.as_ptr(),
            params_w
                .as_ref()
                .map(|v| v.as_ptr())
                .unwrap_or(std::ptr::null()),
            dir_w.as_ptr(),
            SW_SHOWNORMAL,
        )
    };
    if (res as isize) <= 32 {
        return Err(format!("Не удалось запустить «{file}» (код {})", res as isize));
    }
    Ok(())
}

/// Splits a quick command input into `(lowercase_head, optional_trimmed_rest)`.
pub fn parse_quick_command_input(raw: &str) -> Option<(String, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') || trimmed.contains('\n') || trimmed.contains('\r')
    {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix('>') {
        let r = rest.trim();
        if r.is_empty() {
            return None;
        }
        return Some((">".to_string(), r.to_string()));
    }
    let mut parts = trimmed.splitn(2, char::is_whitespace);
    let head = parts.next()?.trim().to_ascii_lowercase();
    let rest = parts.next().map(|s| s.trim().to_string()).unwrap_or_default();
    if head.is_empty() {
        None
    } else {
        Some((head, rest))
    }
}

/// Launches recognized Windows quick commands (`cmd`, `powershell`, `pwsh`, `wt`, `wsl`, `bash`,
/// `code`, `cursor`, `explorer`, `notepad`, `calc`, `mspaint`, `taskmgr`, `regedit`, `.msc`/`.cpl`,
/// or explicit `> <shell command>`) in the current directory if the target executable exists.
/// Returns `Ok(QuickCommandResult { launched: false, .. })` when input is not a recognized/installed command.
pub fn run_quick_command(raw_command: &str, dir_path: &str) -> Result<QuickCommandResult, String> {
    let Some((head, rest)) = parse_quick_command_input(raw_command) else {
        return Ok(QuickCommandResult {
            launched: false,
            label: String::new(),
            cwd: String::new(),
        });
    };

    let working = resolve_working_dir(dir_path);
    let cwd_str = working.to_string_lossy().into_owned();
    let local_app = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let prog = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
    let prog86 =
        std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".into());

    // Explicit `> <command>` -> open interactive cmd.exe /K in current folder
    if head == ">" {
        let cmd_exe = find_system_or_path_exe("cmd.exe", &[])
            .ok_or_else(|| "Командная строка cmd.exe не найдена".to_string())?;
        Command::new(cmd_exe)
            .arg("/K")
            .raw_arg(&rest)
            .current_dir(&working)
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn()
            .map_err(|e| format!("Не удалось запустить команду: {e}"))?;
        return Ok(QuickCommandResult {
            launched: true,
            label: format!("cmd: {rest}"),
            cwd: cwd_str,
        });
    }

    match head.as_str() {
        "cmd" | "cmd.exe" => {
            let Some(exe) = find_system_or_path_exe("cmd.exe", &[]) else {
                return Ok(QuickCommandResult { launched: false, label: String::new(), cwd: cwd_str });
            };
            let mut cmd = Command::new(exe);
            cmd.current_dir(&working).creation_flags(CREATE_NEW_CONSOLE);
            if !rest.is_empty() {
                cmd.raw_arg(&rest);
            }
            cmd.spawn()
                .map_err(|e| format!("Не удалось запустить cmd: {e}"))?;
            Ok(QuickCommandResult {
                launched: true,
                label: "Командная строка (cmd)".into(),
                cwd: cwd_str,
            })
        }
        "powershell" | "powershell.exe" | "ps" => {
            if !rest.is_empty() && head == "ps" {
                return Ok(QuickCommandResult { launched: false, label: String::new(), cwd: cwd_str });
            }
            let Some(exe) = find_system_or_path_exe("powershell.exe", &[]) else {
                return Ok(QuickCommandResult { launched: false, label: String::new(), cwd: cwd_str });
            };
            let mut cmd = Command::new(exe);
            cmd.arg("-NoExit")
                .current_dir(&working)
                .creation_flags(CREATE_NEW_CONSOLE);
            if !rest.is_empty() {
                cmd.arg("-Command").arg(&rest);
            }
            cmd.spawn()
                .map_err(|e| format!("Не удалось запустить PowerShell: {e}"))?;
            Ok(QuickCommandResult {
                launched: true,
                label: "Windows PowerShell".into(),
                cwd: cwd_str,
            })
        }
        "pwsh" | "pwsh.exe" => {
            let Some(exe) = find_system_or_path_exe(
                "pwsh.exe",
                &[
                    format!(r"{prog}\PowerShell\7\pwsh.exe"),
                    format!(r"{prog}\PowerShell\7-preview\pwsh.exe"),
                ],
            ) else {
                return Ok(QuickCommandResult { launched: false, label: String::new(), cwd: cwd_str });
            };
            let mut cmd = Command::new(exe);
            cmd.arg("-NoExit")
                .current_dir(&working)
                .creation_flags(CREATE_NEW_CONSOLE);
            if !rest.is_empty() {
                cmd.arg("-Command").arg(&rest);
            }
            cmd.spawn()
                .map_err(|e| format!("Не удалось запустить PowerShell 7: {e}"))?;
            Ok(QuickCommandResult {
                launched: true,
                label: "PowerShell 7 (pwsh)".into(),
                cwd: cwd_str,
            })
        }
        "wt" | "wt.exe" | "terminal" => {
            if !rest.is_empty() && head == "terminal" {
                return Ok(QuickCommandResult { launched: false, label: String::new(), cwd: cwd_str });
            }
            let wt_arg = if cwd_str.ends_with('\\') {
                format!("{cwd_str}.")
            } else {
                cwd_str.clone()
            };
            let wt_exe = find_system_or_path_exe(
                "wt.exe",
                &[format!(r"{local_app}\Microsoft\WindowsApps\wt.exe")],
            );
            if let Some(exe) = wt_exe {
                let mut cmd = Command::new(exe);
                cmd.arg("-d").arg(&wt_arg);
                if !rest.is_empty() {
                    cmd.raw_arg(&rest);
                }
                cmd.spawn()
                    .map_err(|e| format!("Не удалось запустить Windows Terminal: {e}"))?;
                return Ok(QuickCommandResult {
                    launched: true,
                    label: "Windows Terminal".into(),
                    cwd: cwd_str,
                });
            }
            if head == "terminal" {
                open_in_terminal(&cwd_str)?;
                return Ok(QuickCommandResult {
                    launched: true,
                    label: "Терминал".into(),
                    cwd: cwd_str,
                });
            }
            Ok(QuickCommandResult { launched: false, label: String::new(), cwd: cwd_str })
        }
        "wsl" | "wsl.exe" => {
            let Some(exe) = find_system_or_path_exe("wsl.exe", &[]) else {
                return Ok(QuickCommandResult { launched: false, label: String::new(), cwd: cwd_str });
            };
            let mut cmd = Command::new(exe);
            cmd.arg("--cd")
                .arg(&working)
                .creation_flags(CREATE_NEW_CONSOLE);
            if !rest.is_empty() {
                cmd.raw_arg(&rest);
            }
            cmd.spawn()
                .map_err(|e| format!("Не удалось запустить WSL: {e}"))?;
            Ok(QuickCommandResult {
                launched: true,
                label: "WSL".into(),
                cwd: cwd_str,
            })
        }
        "bash" | "bash.exe" | "git-bash" => {
            if !rest.is_empty() {
                return Ok(QuickCommandResult { launched: false, label: String::new(), cwd: cwd_str });
            }
            for gb in [
                format!(r"{prog}\Git\git-bash.exe"),
                format!(r"{prog86}\Git\git-bash.exe"),
                format!(r"{local_app}\Programs\Git\git-bash.exe"),
            ] {
                if Path::new(&gb).is_file() {
                    Command::new(&gb)
                        .arg(format!("--cd={cwd_str}"))
                        .spawn()
                        .map_err(|e| format!("Не удалось запустить Git Bash: {e}"))?;
                    return Ok(QuickCommandResult {
                        launched: true,
                        label: "Git Bash".into(),
                        cwd: cwd_str,
                    });
                }
            }
            if let Some(exe) = find_system_or_path_exe(
                "bash.exe",
                &[format!(r"{prog}\Git\bin\bash.exe")],
            ) {
                Command::new(exe)
                    .current_dir(&working)
                    .creation_flags(CREATE_NEW_CONSOLE)
                    .spawn()
                    .map_err(|e| format!("Не удалось запустить Bash: {e}"))?;
                return Ok(QuickCommandResult {
                    launched: true,
                    label: "Bash".into(),
                    cwd: cwd_str,
                });
            }
            Ok(QuickCommandResult { launched: false, label: String::new(), cwd: cwd_str })
        }
        "code" => {
            if !rest.is_empty() && rest != "." {
                return Ok(QuickCommandResult { launched: false, label: String::new(), cwd: cwd_str });
            }
            let Some(exe) = find_system_or_path_exe(
                "Code.exe",
                &[
                    format!(r"{local_app}\Programs\Microsoft VS Code\Code.exe"),
                    format!(r"{prog}\Microsoft VS Code\Code.exe"),
                ],
            ) else {
                return Ok(QuickCommandResult { launched: false, label: String::new(), cwd: cwd_str });
            };
            Command::new(exe)
                .arg(&working)
                .spawn()
                .map_err(|e| format!("Не удалось запустить VS Code: {e}"))?;
            Ok(QuickCommandResult {
                launched: true,
                label: "VS Code".into(),
                cwd: cwd_str,
            })
        }
        "cursor" => {
            if !rest.is_empty() && rest != "." {
                return Ok(QuickCommandResult { launched: false, label: String::new(), cwd: cwd_str });
            }
            let Some(exe) = find_system_or_path_exe(
                "Cursor.exe",
                &[format!(r"{local_app}\Programs\cursor\Cursor.exe")],
            ) else {
                return Ok(QuickCommandResult { launched: false, label: String::new(), cwd: cwd_str });
            };
            Command::new(exe)
                .arg(&working)
                .spawn()
                .map_err(|e| format!("Не удалось запустить Cursor: {e}"))?;
            Ok(QuickCommandResult {
                launched: true,
                label: "Cursor".into(),
                cwd: cwd_str,
            })
        }
        "explorer" | "explorer.exe" => {
            if !rest.is_empty() && rest != "." {
                return Ok(QuickCommandResult { launched: false, label: String::new(), cwd: cwd_str });
            }
            Command::new("explorer.exe")
                .arg(&working)
                .spawn()
                .map_err(|e| format!("Не удалось открыть Проводник Windows: {e}"))?;
            Ok(QuickCommandResult {
                launched: true,
                label: "Проводник Windows".into(),
                cwd: cwd_str,
            })
        }
        "notepad++" => {
            if !rest.is_empty() {
                return Ok(QuickCommandResult { launched: false, label: String::new(), cwd: cwd_str });
            }
            let Some(exe) = find_system_or_path_exe(
                "notepad++.exe",
                &[
                    format!(r"{prog}\Notepad++\notepad++.exe"),
                    format!(r"{prog86}\Notepad++\notepad++.exe"),
                ],
            ) else {
                return Ok(QuickCommandResult { launched: false, label: String::new(), cwd: cwd_str });
            };
            Command::new(exe)
                .current_dir(&working)
                .spawn()
                .map_err(|e| format!("Не удалось запустить Notepad++: {e}"))?;
            Ok(QuickCommandResult {
                launched: true,
                label: "Notepad++".into(),
                cwd: cwd_str,
            })
        }
        // Standard Windows desktop & admin utilities (launched via ShellExecuteW so UAC works cleanly)
        "notepad" | "notepad.exe"
        | "calc" | "calc.exe"
        | "mspaint" | "mspaint.exe"
        | "taskmgr" | "taskmgr.exe"
        | "control" | "control.exe"
        | "regedit" | "regedit.exe"
        | "msconfig" | "msconfig.exe"
        | "dxdiag" | "dxdiag.exe"
        | "winver" | "winver.exe"
        | "resmon" | "resmon.exe"
        | "perfmon" | "perfmon.exe"
        | "mstsc" | "mstsc.exe"
        | "snippingtool" | "snippingtool.exe"
        | "charmap" | "charmap.exe" => {
            if !rest.is_empty() {
                return Ok(QuickCommandResult { launched: false, label: String::new(), cwd: cwd_str });
            }
            let exe_name = if head.ends_with(".exe") {
                head.clone()
            } else {
                format!("{head}.exe")
            };
            let Some(exe_path) = find_system_or_path_exe(&exe_name, &[]) else {
                return Ok(QuickCommandResult { launched: false, label: String::new(), cwd: cwd_str });
            };
            shell_execute_in_dir(&exe_path.to_string_lossy(), None, &working)?;
            Ok(QuickCommandResult {
                launched: true,
                label: head,
                cwd: cwd_str,
            })
        }
        "services.msc" | "devmgmt.msc" | "diskmgmt.msc" | "eventvwr.msc" | "gpedit.msc"
        | "taskschd.msc" | "appwiz.cpl" | "ncpa.cpl" | "sysdm.cpl" | "firewall.cpl"
        | "timedate.cpl" | "intl.cpl" => {
            if !rest.is_empty() {
                return Ok(QuickCommandResult { launched: false, label: String::new(), cwd: cwd_str });
            }
            let Some(file_path) = find_system_or_path_exe(&head, &[]) else {
                return Ok(QuickCommandResult { launched: false, label: String::new(), cwd: cwd_str });
            };
            shell_execute_in_dir(&file_path.to_string_lossy(), None, &working)?;
            Ok(QuickCommandResult {
                launched: true,
                label: head,
                cwd: cwd_str,
            })
        }
        _ => Ok(QuickCommandResult {
            launched: false,
            label: String::new(),
            cwd: cwd_str,
        }),
    }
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

#[derive(Debug, Clone, Serialize)]
pub struct NativeDragResult {
    pub dropped: bool,
    pub effect: String,
}

struct OleGuard {
    initialized: bool,
}

impl OleGuard {
    fn init() -> Result<Self, String> {
        let hr = unsafe { windows_sys::Win32::System::Ole::OleInitialize(std::ptr::null()) };
        if hr < 0 {
            return Err(format!("OleInitialize failed (0x{:08X})", hr as u32));
        }
        Ok(Self { initialized: true })
    }
}

impl Drop for OleGuard {
    fn drop(&mut self) {
        if self.initialized {
            unsafe {
                windows_sys::Win32::System::Ole::OleUninitialize();
            }
        }
    }
}

struct ComPtr(*mut core::ffi::c_void);

impl ComPtr {
    fn as_ptr(&self) -> *mut core::ffi::c_void {
        self.0
    }
}

impl Drop for ComPtr {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let vtbl = *(self.0 as *const *const *const core::ffi::c_void);
                let release: extern "system" fn(*mut core::ffi::c_void) -> u32 =
                    std::mem::transmute(*vtbl.add(2));
                release(self.0);
            }
        }
    }
}

fn normalize_local_drag_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with("__") {
        return None;
    }
    let normalized = trimmed.replace('/', "\\");
    let stripped = normalized.strip_prefix(r"\\?\").unwrap_or(&normalized);
    if Path::new(stripped).exists() {
        Some(stripped.to_string())
    } else {
        None
    }
}

fn build_hdrop_hglobal(paths: &[String]) -> Result<*mut core::ffi::c_void, String> {
    use windows_sys::Win32::Foundation::POINT;

    let mut wide_block: Vec<u16> = Vec::new();
    for p in paths {
        wide_block.extend(OsStr::new(p).encode_wide());
        wide_block.push(0);
    }
    wide_block.push(0);

    let header_size = std::mem::size_of::<DROPFILES>();
    let total_bytes = header_size + wide_block.len() * std::mem::size_of::<u16>();

    unsafe {
        let hmem = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes);
        if hmem.is_null() {
            return Err("GlobalAlloc failed for CF_HDROP".to_string());
        }
        let ptr = GlobalLock(hmem) as *mut u8;
        if ptr.is_null() {
            GlobalFree(hmem);
            return Err("GlobalLock failed for CF_HDROP".to_string());
        }
        let df = DROPFILES {
            pFiles: header_size as u32,
            pt: POINT { x: 0, y: 0 },
            fNC: 0,
            fWide: 1,
        };
        std::ptr::write_unaligned(ptr as *mut DROPFILES, df);
        std::ptr::copy_nonoverlapping(
            wide_block.as_ptr() as *const u8,
            ptr.add(header_size),
            wide_block.len() * std::mem::size_of::<u16>(),
        );
        GlobalUnlock(hmem);
        Ok(hmem)
    }
}

/* =====================================================================
   PURE CF_HDROP COM IDataObject + IDropSource (ZERO CFSTR_SHELLIDLIST!)
   Prevents Windows 10 Taskbar from hijacking file drags as "Pin to <app>"
   while keeping 100% native file drop into Telegram, Discord, Chrome,
   Desktop, Explorer, VS Code, Photoshop, Blender, etc.
   ===================================================================== */
const IID_IUNKNOWN: windows_sys::core::GUID =
    windows_sys::core::GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
const IID_IDATAOBJECT: windows_sys::core::GUID =
    windows_sys::core::GUID::from_u128(0x0000010e_0000_0000_c000_000000000046);
const IID_IDROPSOURCE: windows_sys::core::GUID =
    windows_sys::core::GUID::from_u128(0x00000121_0000_0000_c000_000000000046);

fn guid_eq(a: &windows_sys::core::GUID, b: &windows_sys::core::GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

#[repr(C)]
struct IDataObjectVtbl {
    query_interface: extern "system" fn(
        *mut core::ffi::c_void,
        *const windows_sys::core::GUID,
        *mut *mut core::ffi::c_void,
    ) -> windows_sys::core::HRESULT,
    add_ref: extern "system" fn(*mut core::ffi::c_void) -> u32,
    release: extern "system" fn(*mut core::ffi::c_void) -> u32,
    get_data: extern "system" fn(
        *mut core::ffi::c_void,
        *const windows_sys::Win32::System::Com::FORMATETC,
        *mut windows_sys::Win32::System::Com::STGMEDIUM,
    ) -> windows_sys::core::HRESULT,
    get_data_here: extern "system" fn(
        *mut core::ffi::c_void,
        *const windows_sys::Win32::System::Com::FORMATETC,
        *mut windows_sys::Win32::System::Com::STGMEDIUM,
    ) -> windows_sys::core::HRESULT,
    query_get_data: extern "system" fn(
        *mut core::ffi::c_void,
        *const windows_sys::Win32::System::Com::FORMATETC,
    ) -> windows_sys::core::HRESULT,
    get_canonical_format_etc: extern "system" fn(
        *mut core::ffi::c_void,
        *const windows_sys::Win32::System::Com::FORMATETC,
        *mut windows_sys::Win32::System::Com::FORMATETC,
    ) -> windows_sys::core::HRESULT,
    set_data: extern "system" fn(
        *mut core::ffi::c_void,
        *const windows_sys::Win32::System::Com::FORMATETC,
        *const windows_sys::Win32::System::Com::STGMEDIUM,
        i32,
    ) -> windows_sys::core::HRESULT,
    enum_format_etc: extern "system" fn(
        *mut core::ffi::c_void,
        u32,
        *mut *mut core::ffi::c_void,
    ) -> windows_sys::core::HRESULT,
    d_advise: extern "system" fn(
        *mut core::ffi::c_void,
        *const windows_sys::Win32::System::Com::FORMATETC,
        u32,
        *mut core::ffi::c_void,
        *mut u32,
    ) -> windows_sys::core::HRESULT,
    d_unadvise: extern "system" fn(*mut core::ffi::c_void, u32) -> windows_sys::core::HRESULT,
    enum_d_advise: extern "system" fn(
        *mut core::ffi::c_void,
        *mut *mut core::ffi::c_void,
    ) -> windows_sys::core::HRESULT,
}

struct StoredExtraFormat {
    cf_format: u16,
    dw_aspect: u32,
    lindex: i32,
    data: Vec<u8>,
}

fn shell_idlist_cf() -> u16 {
    static CF: std::sync::OnceLock<u16> = std::sync::OnceLock::new();
    *CF.get_or_init(|| unsafe {
        RegisterClipboardFormatW(to_wide_null("Shell IDList Array").as_ptr()) as u16
    })
}

fn bytes_to_hglobal(bytes: &[u8]) -> Result<*mut core::ffi::c_void, ()> {
    let alloc_len = bytes.len().max(1);
    unsafe {
        let hmem = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, alloc_len);
        if hmem.is_null() {
            return Err(());
        }
        let ptr = GlobalLock(hmem) as *mut u8;
        if ptr.is_null() {
            GlobalFree(hmem);
            return Err(());
        }
        if !bytes.is_empty() {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
        }
        GlobalUnlock(hmem);
        Ok(hmem)
    }
}

#[repr(C)]
struct HdropDataObject {
    vtbl: *const IDataObjectVtbl,
    ref_count: std::sync::atomic::AtomicU32,
    paths: Vec<String>,
    extra_formats: std::sync::Mutex<Vec<StoredExtraFormat>>,
}

fn is_supported_hdrop_format(fmt: *const windows_sys::Win32::System::Com::FORMATETC) -> bool {
    use windows_sys::Win32::System::Com::{DVASPECT_CONTENT, TYMED_HGLOBAL};
    if fmt.is_null() {
        return false;
    }
    let f = unsafe { &*fmt };
    f.cfFormat == CF_HDROP as u16
        && (f.dwAspect == DVASPECT_CONTENT || f.dwAspect == 0)
        && (f.tymed & (TYMED_HGLOBAL as u32)) != 0
}

fn find_extra_format(
    obj: &HdropDataObject,
    fmt: *const windows_sys::Win32::System::Com::FORMATETC,
) -> Option<Vec<u8>> {
    use windows_sys::Win32::System::Com::TYMED_HGLOBAL;
    if fmt.is_null() {
        return None;
    }
    let f = unsafe { &*fmt };
    if f.cfFormat == shell_idlist_cf() || (f.tymed & (TYMED_HGLOBAL as u32)) == 0 {
        return None;
    }
    let guard = obj.extra_formats.lock().ok()?;
    guard
        .iter()
        .find(|e| {
            e.cf_format == f.cfFormat
                && (f.dwAspect == 0 || e.dw_aspect == 0 || e.dw_aspect == f.dwAspect)
                && (f.lindex == -1 || e.lindex == -1 || e.lindex == f.lindex)
        })
        .map(|e| e.data.clone())
}

extern "system" fn hdrop_qi(
    this: *mut core::ffi::c_void,
    riid: *const windows_sys::core::GUID,
    ppv: *mut *mut core::ffi::c_void,
) -> windows_sys::core::HRESULT {
    use windows_sys::Win32::Foundation::{E_INVALIDARG, E_NOINTERFACE, S_OK};
    if ppv.is_null() || riid.is_null() {
        return E_INVALIDARG;
    }
    let id = unsafe { &*riid };
    if guid_eq(id, &IID_IUNKNOWN) || guid_eq(id, &IID_IDATAOBJECT) {
        unsafe { *ppv = this };
        hdrop_add_ref(this);
        S_OK
    } else {
        unsafe { *ppv = std::ptr::null_mut() };
        E_NOINTERFACE
    }
}

extern "system" fn hdrop_add_ref(this: *mut core::ffi::c_void) -> u32 {
    let obj = unsafe { &*(this as *const HdropDataObject) };
    obj.ref_count
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        + 1
}

extern "system" fn hdrop_release(this: *mut core::ffi::c_void) -> u32 {
    let obj = unsafe { &*(this as *const HdropDataObject) };
    let prev = obj
        .ref_count
        .fetch_sub(1, std::sync::atomic::Ordering::Release);
    if prev == 1 {
        std::sync::atomic::fence(std::sync::atomic::Ordering::Acquire);
        unsafe {
            drop(Box::from_raw(this as *mut HdropDataObject));
        }
        0
    } else {
        prev - 1
    }
}

extern "system" fn hdrop_get_data(
    this: *mut core::ffi::c_void,
    pformatetc: *const windows_sys::Win32::System::Com::FORMATETC,
    pmedium: *mut windows_sys::Win32::System::Com::STGMEDIUM,
) -> windows_sys::core::HRESULT {
    use windows_sys::Win32::Foundation::{DV_E_FORMATETC, E_INVALIDARG, E_OUTOFMEMORY, S_OK};
    use windows_sys::Win32::System::Com::{STGMEDIUM_0, TYMED_HGLOBAL};
    if pmedium.is_null() {
        return E_INVALIDARG;
    }
    let obj = unsafe { &*(this as *const HdropDataObject) };
    if is_supported_hdrop_format(pformatetc) {
        return match build_hdrop_hglobal(&obj.paths) {
            Ok(hmem) => {
                unsafe {
                    (*pmedium).tymed = TYMED_HGLOBAL as u32;
                    (*pmedium).u = STGMEDIUM_0 { hGlobal: hmem };
                    (*pmedium).pUnkForRelease = std::ptr::null_mut();
                }
                S_OK
            }
            Err(_) => DV_E_FORMATETC,
        };
    }
    if let Some(bytes) = find_extra_format(obj, pformatetc) {
        return match bytes_to_hglobal(&bytes) {
            Ok(hmem) => {
                unsafe {
                    (*pmedium).tymed = TYMED_HGLOBAL as u32;
                    (*pmedium).u = STGMEDIUM_0 { hGlobal: hmem };
                    (*pmedium).pUnkForRelease = std::ptr::null_mut();
                }
                S_OK
            }
            Err(_) => E_OUTOFMEMORY,
        };
    }
    DV_E_FORMATETC
}

extern "system" fn hdrop_get_data_here(
    _this: *mut core::ffi::c_void,
    _pformatetc: *const windows_sys::Win32::System::Com::FORMATETC,
    _pmedium: *mut windows_sys::Win32::System::Com::STGMEDIUM,
) -> windows_sys::core::HRESULT {
    windows_sys::Win32::Foundation::E_NOTIMPL
}

extern "system" fn hdrop_query_get_data(
    this: *mut core::ffi::c_void,
    pformatetc: *const windows_sys::Win32::System::Com::FORMATETC,
) -> windows_sys::core::HRESULT {
    if is_supported_hdrop_format(pformatetc) {
        return windows_sys::Win32::Foundation::S_OK;
    }
    let obj = unsafe { &*(this as *const HdropDataObject) };
    if find_extra_format(obj, pformatetc).is_some() {
        windows_sys::Win32::Foundation::S_OK
    } else {
        windows_sys::Win32::Foundation::DV_E_FORMATETC
    }
}

extern "system" fn hdrop_get_canonical(
    _this: *mut core::ffi::c_void,
    pformatetc_in: *const windows_sys::Win32::System::Com::FORMATETC,
    pformatetc_out: *mut windows_sys::Win32::System::Com::FORMATETC,
) -> windows_sys::core::HRESULT {
    if !pformatetc_out.is_null() {
        unsafe {
            if !pformatetc_in.is_null() {
                *pformatetc_out = *pformatetc_in;
            }
            (*pformatetc_out).ptd = std::ptr::null_mut();
        }
    }
    windows_sys::Win32::Foundation::DATA_S_SAMEFORMATETC
}

extern "system" fn hdrop_set_data(
    this: *mut core::ffi::c_void,
    pformatetc: *const windows_sys::Win32::System::Com::FORMATETC,
    pmedium: *const windows_sys::Win32::System::Com::STGMEDIUM,
    f_release: i32,
) -> windows_sys::core::HRESULT {
    use windows_sys::Win32::Foundation::{
        DV_E_FORMATETC, DV_E_TYMED, E_INVALIDARG, S_OK,
    };
    use windows_sys::Win32::System::Com::{STGMEDIUM, TYMED_HGLOBAL};
    use windows_sys::Win32::System::Memory::GlobalSize;
    use windows_sys::Win32::System::Ole::ReleaseStgMedium;

    if pformatetc.is_null() || pmedium.is_null() {
        return E_INVALIDARG;
    }
    let f = unsafe { &*pformatetc };
    let m = unsafe { &*pmedium };

    // Never allow Shell IDList Array or CF_HDROP override via SetData
    if f.cfFormat == shell_idlist_cf() || f.cfFormat == CF_HDROP as u16 {
        return DV_E_FORMATETC;
    }
    if (m.tymed & (TYMED_HGLOBAL as u32)) == 0 {
        return DV_E_TYMED;
    }

    let hmem = unsafe { m.u.hGlobal };
    let mut bytes = Vec::new();
    if !hmem.is_null() {
        let size = unsafe { GlobalSize(hmem) };
        if size > 0 && size <= 8 * 1024 * 1024 {
            let ptr = unsafe { GlobalLock(hmem) } as *const u8;
            if !ptr.is_null() {
                bytes.resize(size, 0);
                unsafe {
                    std::ptr::copy_nonoverlapping(ptr, bytes.as_mut_ptr(), size);
                    GlobalUnlock(hmem);
                }
            }
        }
    }

    let obj = unsafe { &*(this as *const HdropDataObject) };
    if let Ok(mut guard) = obj.extra_formats.lock() {
        if let Some(existing) = guard
            .iter_mut()
            .find(|e| e.cf_format == f.cfFormat && e.dw_aspect == f.dwAspect && e.lindex == f.lindex)
        {
            existing.data = bytes;
        } else {
            guard.push(StoredExtraFormat {
                cf_format: f.cfFormat,
                dw_aspect: f.dwAspect,
                lindex: f.lindex,
                data: bytes,
            });
        }
    }

    if f_release != 0 {
        unsafe {
            ReleaseStgMedium(pmedium as *mut STGMEDIUM);
        }
    }
    S_OK
}

extern "system" fn hdrop_enum_format_etc(
    this: *mut core::ffi::c_void,
    dw_direction: u32,
    ppenum: *mut *mut core::ffi::c_void,
) -> windows_sys::core::HRESULT {
    use windows_sys::Win32::Foundation::{E_INVALIDARG, E_NOTIMPL};
    use windows_sys::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
    use windows_sys::Win32::UI::Shell::SHCreateStdEnumFmtEtc;

    if ppenum.is_null() {
        return E_INVALIDARG;
    }
    // DATADIR_GET = 1
    if dw_direction != 1 {
        unsafe { *ppenum = std::ptr::null_mut() };
        return E_NOTIMPL;
    }
    let mut fmts = vec![FORMATETC {
        cfFormat: CF_HDROP as u16,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT,
        lindex: -1,
        tymed: TYMED_HGLOBAL as u32,
    }];
    let obj = unsafe { &*(this as *const HdropDataObject) };
    if let Ok(guard) = obj.extra_formats.lock() {
        for e in guard.iter() {
            fmts.push(FORMATETC {
                cfFormat: e.cf_format,
                ptd: std::ptr::null_mut(),
                dwAspect: if e.dw_aspect == 0 {
                    DVASPECT_CONTENT
                } else {
                    e.dw_aspect
                },
                lindex: e.lindex,
                tymed: TYMED_HGLOBAL as u32,
            });
        }
    }
    unsafe { SHCreateStdEnumFmtEtc(fmts.len() as u32, fmts.as_ptr(), ppenum) }
}

extern "system" fn hdrop_d_advise(
    _this: *mut core::ffi::c_void,
    _pformatetc: *const windows_sys::Win32::System::Com::FORMATETC,
    _advf: u32,
    _padvsink: *mut core::ffi::c_void,
    _pdwconnection: *mut u32,
) -> windows_sys::core::HRESULT {
    windows_sys::Win32::Foundation::OLE_E_ADVISENOTSUPPORTED
}

extern "system" fn hdrop_d_unadvise(
    _this: *mut core::ffi::c_void,
    _dwconnection: u32,
) -> windows_sys::core::HRESULT {
    windows_sys::Win32::Foundation::OLE_E_ADVISENOTSUPPORTED
}

extern "system" fn hdrop_enum_d_advise(
    _this: *mut core::ffi::c_void,
    _ppenum: *mut *mut core::ffi::c_void,
) -> windows_sys::core::HRESULT {
    windows_sys::Win32::Foundation::OLE_E_ADVISENOTSUPPORTED
}

static HDROP_DATA_OBJ_VTBL: IDataObjectVtbl = IDataObjectVtbl {
    query_interface: hdrop_qi,
    add_ref: hdrop_add_ref,
    release: hdrop_release,
    get_data: hdrop_get_data,
    get_data_here: hdrop_get_data_here,
    query_get_data: hdrop_query_get_data,
    get_canonical_format_etc: hdrop_get_canonical,
    set_data: hdrop_set_data,
    enum_format_etc: hdrop_enum_format_etc,
    d_advise: hdrop_d_advise,
    d_unadvise: hdrop_d_unadvise,
    enum_d_advise: hdrop_enum_d_advise,
};

fn create_hdrop_data_object(paths: &[String]) -> Result<ComPtr, String> {
    let valid: Vec<String> = paths
        .iter()
        .filter_map(|p| normalize_local_drag_path(p))
        .collect();
    if valid.is_empty() {
        return Err("Нет доступных локальных файлов для перетаскивания".to_string());
    }
    let boxed = Box::new(HdropDataObject {
        vtbl: &HDROP_DATA_OBJ_VTBL,
        ref_count: std::sync::atomic::AtomicU32::new(1),
        paths: valid,
        extra_formats: std::sync::Mutex::new(Vec::new()),
    });
    Ok(ComPtr(Box::into_raw(boxed) as *mut core::ffi::c_void))
}

#[repr(C)]
struct IDropSourceVtbl {
    query_interface: extern "system" fn(
        *mut core::ffi::c_void,
        *const windows_sys::core::GUID,
        *mut *mut core::ffi::c_void,
    ) -> windows_sys::core::HRESULT,
    add_ref: extern "system" fn(*mut core::ffi::c_void) -> u32,
    release: extern "system" fn(*mut core::ffi::c_void) -> u32,
    query_continue_drag:
        extern "system" fn(*mut core::ffi::c_void, i32, u32) -> windows_sys::core::HRESULT,
    give_feedback: extern "system" fn(*mut core::ffi::c_void, u32) -> windows_sys::core::HRESULT,
}

#[repr(C)]
struct SimpleDropSource {
    vtbl: *const IDropSourceVtbl,
    ref_count: std::sync::atomic::AtomicU32,
}

extern "system" fn ds_qi(
    this: *mut core::ffi::c_void,
    riid: *const windows_sys::core::GUID,
    ppv: *mut *mut core::ffi::c_void,
) -> windows_sys::core::HRESULT {
    use windows_sys::Win32::Foundation::{E_INVALIDARG, E_NOINTERFACE, S_OK};
    if ppv.is_null() || riid.is_null() {
        return E_INVALIDARG;
    }
    let id = unsafe { &*riid };
    if guid_eq(id, &IID_IUNKNOWN) || guid_eq(id, &IID_IDROPSOURCE) {
        unsafe { *ppv = this };
        ds_add_ref(this);
        S_OK
    } else {
        unsafe { *ppv = std::ptr::null_mut() };
        E_NOINTERFACE
    }
}

extern "system" fn ds_add_ref(this: *mut core::ffi::c_void) -> u32 {
    let obj = unsafe { &*(this as *const SimpleDropSource) };
    obj.ref_count
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        + 1
}

extern "system" fn ds_release(this: *mut core::ffi::c_void) -> u32 {
    let obj = unsafe { &*(this as *const SimpleDropSource) };
    let prev = obj
        .ref_count
        .fetch_sub(1, std::sync::atomic::Ordering::Release);
    if prev == 1 {
        std::sync::atomic::fence(std::sync::atomic::Ordering::Acquire);
        unsafe {
            drop(Box::from_raw(this as *mut SimpleDropSource));
        }
        0
    } else {
        prev - 1
    }
}

extern "system" fn ds_query_continue_drag(
    _this: *mut core::ffi::c_void,
    f_escape_pressed: i32,
    grf_key_state: u32,
) -> windows_sys::core::HRESULT {
    use windows_sys::Win32::Foundation::{DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, S_OK};
    use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    const MK_LBUTTON: u32 = 0x0001;
    if f_escape_pressed != 0 {
        return DRAGDROP_S_CANCEL;
    }
    if (grf_key_state & MK_LBUTTON) == 0 {
        return DRAGDROP_S_DROP;
    }
    // Windows resets AllowSetForegroundWindow on every mouse move; refresh it while dragging
    // so explorer.exe (Windows 10/11 Taskbar) always retains foreground-switch permission!
    unsafe {
        AllowSetForegroundWindow(ASFW_ANY);
    }
    S_OK
}

extern "system" fn ds_give_feedback(
    _this: *mut core::ffi::c_void,
    _dw_effect: u32,
) -> windows_sys::core::HRESULT {
    windows_sys::Win32::Foundation::DRAGDROP_S_USEDEFAULTCURSORS
}

static SIMPLE_DROP_SOURCE_VTBL: IDropSourceVtbl = IDropSourceVtbl {
    query_interface: ds_qi,
    add_ref: ds_add_ref,
    release: ds_release,
    query_continue_drag: ds_query_continue_drag,
    give_feedback: ds_give_feedback,
};

fn create_simple_drop_source() -> ComPtr {
    let boxed = Box::new(SimpleDropSource {
        vtbl: &SIMPLE_DROP_SOURCE_VTBL,
        ref_count: std::sync::atomic::AtomicU32::new(1),
    });
    ComPtr(Box::into_raw(boxed) as *mut core::ffi::c_void)
}

/* =====================================================================
   WINDOWS 10/11 TASKBAR HOVER-TO-RESTORE WATCHDOG DURING OLE DRAG
   Works even with ForegroundLockTimeout=200000 or EnableLUA=0 where
   explorer.exe refuses to auto-unminimize hovered taskbar icons.
   ===================================================================== */

#[repr(C)]
struct IAccessibleVtbl {
    query_interface: *const core::ffi::c_void,
    add_ref: *const core::ffi::c_void,
    release: extern "system" fn(*mut core::ffi::c_void) -> u32,
    get_type_info_count: *const core::ffi::c_void,
    get_type_info: *const core::ffi::c_void,
    get_ids_of_names: *const core::ffi::c_void,
    invoke: *const core::ffi::c_void,
    get_acc_parent: *const core::ffi::c_void,
    get_acc_child_count: *const core::ffi::c_void,
    get_acc_child: *const core::ffi::c_void,
    get_acc_name: extern "system" fn(
        *mut core::ffi::c_void,
        windows_sys::Win32::System::Variant::VARIANT,
        *mut windows_sys::core::BSTR,
    ) -> windows_sys::core::HRESULT,
    get_acc_value: *const core::ffi::c_void,
    get_acc_description: *const core::ffi::c_void,
    get_acc_role: extern "system" fn(
        *mut core::ffi::c_void,
        windows_sys::Win32::System::Variant::VARIANT,
        *mut windows_sys::Win32::System::Variant::VARIANT,
    ) -> windows_sys::core::HRESULT,
    get_acc_state: extern "system" fn(
        *mut core::ffi::c_void,
        windows_sys::Win32::System::Variant::VARIANT,
        *mut windows_sys::Win32::System::Variant::VARIANT,
    ) -> windows_sys::core::HRESULT,
    get_acc_help: *const core::ffi::c_void,
    get_acc_help_topic: *const core::ffi::c_void,
    get_acc_keyboard_shortcut: *const core::ffi::c_void,
    get_acc_focus: *const core::ffi::c_void,
    get_acc_selection: *const core::ffi::c_void,
    get_acc_default_action: *const core::ffi::c_void,
    acc_select: *const core::ffi::c_void,
    acc_location: extern "system" fn(
        *mut core::ffi::c_void,
        *mut i32,
        *mut i32,
        *mut i32,
        *mut i32,
        windows_sys::Win32::System::Variant::VARIANT,
    ) -> windows_sys::core::HRESULT,
    acc_navigate: *const core::ffi::c_void,
    acc_hit_test: *const core::ffi::c_void,
    acc_do_default_action: extern "system" fn(
        *mut core::ffi::c_void,
        windows_sys::Win32::System::Variant::VARIANT,
    ) -> windows_sys::core::HRESULT,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TaskbarHoverZone {
    None,
    TaskList,
    Thumbnail,
}

fn get_hwnd_class_name(hwnd: windows_sys::Win32::Foundation::HWND) -> String {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetClassNameW;
    if hwnd.is_null() {
        return String::new();
    }
    let mut buf = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buf[..len as usize])
    }
}

fn get_hwnd_title(hwnd: windows_sys::Win32::Foundation::HWND) -> String {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowTextW;
    if hwnd.is_null() {
        return String::new();
    }
    let mut buf = [0u16; 512];
    let len = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buf[..len as usize])
    }
}

fn classify_taskbar_hover_zone(pt: windows_sys::Win32::Foundation::POINT) -> TaskbarHoverZone {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GA_ROOT, GetAncestor, GetParent, WindowFromPoint,
    };

    let hwnd = unsafe { WindowFromPoint(pt) };
    if hwnd.is_null() {
        return TaskbarHoverZone::None;
    }

    let cls = get_hwnd_class_name(hwnd);
    if cls == "TaskListThumbnailWnd" {
        return TaskbarHoverZone::Thumbnail;
    }
    if cls == "MSTaskListWClass" || cls == "MSTaskSwWClass" {
        return TaskbarHoverZone::TaskList;
    }

    let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
    let root_cls = get_hwnd_class_name(root);
    if root_cls == "TaskListThumbnailWnd" {
        return TaskbarHoverZone::Thumbnail;
    }

    if root_cls == "Shell_TrayWnd" || root_cls == "Shell_SecondaryTrayWnd" {
        // Walk up parent chain to see if cursor is inside the task buttons area
        // (avoids triggering on Start button, Search box, System Tray, or Clock).
        let mut cur = hwnd;
        for _ in 0..8 {
            if cur.is_null() {
                break;
            }
            let c = get_hwnd_class_name(cur);
            if c == "MSTaskListWClass" || c == "MSTaskSwWClass" {
                return TaskbarHoverZone::TaskList;
            }
            if c == "DesktopWindowXamlSource"
                || c == "Windows.UI.Composition.DesktopWindowContentBridge"
            {
                return TaskbarHoverZone::TaskList;
            }
            cur = unsafe { GetParent(cur) };
        }
    }

    TaskbarHoverZone::None
}

/// Parse Windows 10/11 taskbar accessible button names such as:
/// - `"Telegram — 1 работающее окно"` -> `("Telegram", Some(1))`
/// - `"Google Chrome — 3 работающих окна"` -> `("Google Chrome", Some(3))`
/// - `"Telegram - 1 running window"` -> `("Telegram", Some(1))`
/// - `"Telegram (2294)"` -> `("Telegram (2294)", None)`
fn parse_taskbar_button_name(raw: &str) -> (String, Option<usize>) {
    let trimmed = raw.trim();
    for sep in [" — ", " – ", " - "] {
        if let Some(idx) = trimmed.rfind(sep) {
            let base = trimmed[..idx].trim();
            let tail = trimmed[idx + sep.len()..].trim();
            let tail_low = tail.to_lowercase();
            let has_running_marker = tail_low.contains("running window")
                || tail_low.contains("работающ")
                || tail_low.contains("окно")
                || tail_low.contains("окна")
                || tail_low.contains("окон");
            if has_running_marker && !base.is_empty() {
                let count = tail
                    .split_whitespace()
                    .find_map(|tok| tok.parse::<usize>().ok());
                if let Some(n) = count {
                    return (base.to_string(), Some(n));
                }
            }
        }
    }
    (trimmed.to_string(), None)
}

fn normalize_app_token(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn get_process_exe_stem(pid: u32) -> String {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };

    if pid == 0 {
        return String::new();
    }
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(h);
        if ok == 0 || len == 0 {
            return String::new();
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        Path::new(&full)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string()
    }
}

fn is_window_cloaked(hwnd: windows_sys::Win32::Foundation::HWND) -> bool {
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    let mut cloaked: u32 = 0;
    let hr = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            &mut cloaked as *mut u32 as *mut core::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        )
    };
    hr == 0 && cloaked != 0
}

fn score_window_match(
    base_name: &str,
    base_norm: &str,
    title: &str,
    cls: &str,
    exe_stem: &str,
) -> i32 {
    let base_low = base_name.to_lowercase();
    let title_low = title.to_lowercase();
    let exe_norm = normalize_app_token(exe_stem);

    // Special case for Windows File Explorer ("Проводник" / "File Explorer")
    if (base_low == "проводник"
        || base_low == "file explorer"
        || base_low == "windows explorer")
        && cls == "CabinetWClass"
    {
        return 100;
    }

    if title_low == base_low {
        return 120;
    }
    if !base_low.is_empty() && title_low.contains(&base_low) {
        return 90;
    }
    if !base_norm.is_empty() && !exe_norm.is_empty() {
        if exe_norm == base_norm {
            return 85;
        }
        if base_norm.len() >= 3 && (exe_norm.contains(base_norm) || base_norm.contains(&exe_norm)) {
            return 70;
        }
    }
    // Check significant words in multi-word names (e.g. "Google Chrome" -> "chrome", "Telegram Desktop" -> "telegram")
    for word in base_low.split_whitespace() {
        let w = normalize_app_token(word);
        if w.len() >= 4 {
            if exe_norm == w {
                return 65;
            }
            if title_low.contains(word) && word != "window" && word != "windows" {
                return 55;
            }
        }
    }
    0
}

fn find_matching_top_window(
    base_name: &str,
    rika_hwnd: windows_sys::Win32::Foundation::HWND,
    fg_hwnd: windows_sys::Win32::Foundation::HWND,
) -> Option<windows_sys::Win32::Foundation::HWND> {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GWL_EXSTYLE, GetWindowLongW, GetWindowThreadProcessId, IsWindowVisible,
        WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    };

    struct SearchCtx {
        base_name: String,
        base_norm: String,
        rika_hwnd: HWND,
        fg_hwnd: HWND,
        best_hwnd: HWND,
        best_score: i32,
    }

    extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = unsafe { &mut *(lparam as *mut SearchCtx) };
        if hwnd.is_null() || hwnd == ctx.rika_hwnd || hwnd == ctx.fg_hwnd {
            return 1;
        }
        if unsafe { IsWindowVisible(hwnd) } == 0 {
            return 1;
        }
        let ex = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        if (ex & WS_EX_TOOLWINDOW) != 0 && (ex & WS_EX_APPWINDOW) == 0 {
            return 1;
        }
        if is_window_cloaked(hwnd) {
            return 1;
        }
        let cls = get_hwnd_class_name(hwnd);
        if cls == "Shell_TrayWnd"
            || cls == "Shell_SecondaryTrayWnd"
            || cls == "Progman"
            || cls == "WorkerW"
            || cls == "TaskListThumbnailWnd"
        {
            return 1;
        }
        let title = get_hwnd_title(hwnd);
        if title.is_empty() {
            return 1;
        }
        let mut pid: u32 = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
        }
        let exe_stem = get_process_exe_stem(pid);
        let score = score_window_match(&ctx.base_name, &ctx.base_norm, &title, &cls, &exe_stem);
        if score > ctx.best_score {
            ctx.best_score = score;
            ctx.best_hwnd = hwnd;
        }
        1
    }

    let trimmed = base_name.trim();
    if trimmed.is_empty() {
        return None;
    }

    let mut ctx = SearchCtx {
        base_name: trimmed.to_string(),
        base_norm: normalize_app_token(trimmed),
        rika_hwnd,
        fg_hwnd,
        best_hwnd: std::ptr::null_mut(),
        best_score: 0,
    };
    unsafe {
        EnumWindows(Some(enum_cb), &mut ctx as *mut SearchCtx as LPARAM);
    }
    if !ctx.best_hwnd.is_null() && ctx.best_score >= 55 {
        Some(ctx.best_hwnd)
    } else {
        None
    }
}

fn bring_window_to_front_for_drop(target: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        ASFW_ANY, AllowSetForegroundWindow, BringWindowToTop, GetForegroundWindow,
        GetWindowThreadProcessId, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindowAsync,
    };

    if target.is_null() {
        return;
    }
    unsafe {
        // Only call SW_RESTORE if the window is actually minimized so maximized windows stay maximized!
        if IsIconic(target) != 0 {
            ShowWindowAsync(target, SW_RESTORE);
        }
        AllowSetForegroundWindow(ASFW_ANY);
        let ok = SetForegroundWindow(target);
        if ok == 0 || GetForegroundWindow() != target {
            // Secondary hop fallback (e.g. user hovered Telegram first, then moved to Discord):
            // briefly attach our thread to the current foreground thread to transfer focus cleanly.
            let fg = GetForegroundWindow();
            let fg_tid = if fg.is_null() {
                0
            } else {
                GetWindowThreadProcessId(fg, std::ptr::null_mut())
            };
            let my_tid = GetCurrentThreadId();
            if fg_tid != 0 && fg_tid != my_tid && AttachThreadInput(my_tid, fg_tid, 1) != 0 {
                BringWindowToTop(target);
                SetForegroundWindow(target);
                AttachThreadInput(my_tid, fg_tid, 0);
            } else {
                BringWindowToTop(target);
                SetForegroundWindow(target);
            }
        }
    }
}

fn read_bstr_and_free(bstr: windows_sys::core::BSTR) -> String {
    use windows_sys::Win32::Foundation::{SysFreeString, SysStringLen};
    if bstr.is_null() {
        return String::new();
    }
    let s = unsafe {
        let len = SysStringLen(bstr) as usize;
        let slice = std::slice::from_raw_parts(bstr, len);
        String::from_utf16_lossy(slice)
    };
    unsafe {
        SysFreeString(bstr);
    }
    s
}

fn variant_as_u32(v: &windows_sys::Win32::System::Variant::VARIANT) -> Option<u32> {
    use windows_sys::Win32::System::Variant::VT_I4;
    unsafe {
        if v.Anonymous.Anonymous.vt == VT_I4 {
            Some(v.Anonymous.Anonymous.Anonymous.lVal as u32)
        } else {
            None
        }
    }
}

fn rect_contains(r: &windows_sys::Win32::Foundation::RECT, pt: windows_sys::Win32::Foundation::POINT) -> bool {
    pt.x >= r.left && pt.x <= r.right && pt.y >= r.top && pt.y <= r.bottom
}

fn activate_hovered_taskbar_item(
    pt: windows_sys::Win32::Foundation::POINT,
    zone: TaskbarHoverZone,
    rika_hwnd: windows_sys::Win32::Foundation::HWND,
    fg_at_start: windows_sys::Win32::Foundation::HWND,
) -> Option<windows_sys::Win32::Foundation::RECT> {
    use windows_sys::Win32::Foundation::{RECT, S_OK};
    use windows_sys::Win32::System::Variant::{VARIANT, VariantClear};
    use windows_sys::Win32::UI::Accessibility::{
        AccessibleObjectFromPoint, ROLE_SYSTEM_BUTTONDROPDOWN, ROLE_SYSTEM_PUSHBUTTON,
        STATE_SYSTEM_HASPOPUP,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

    const ROLE_SYSTEM_MENUITEM: u32 = 12;
    const ROLE_SYSTEM_LISTITEM: u32 = 34;
    const ROLE_SYSTEM_GRAPHIC: u32 = 40;
    const ROLE_SYSTEM_MENUBUTTON: u32 = 57;
    const STATE_SYSTEM_UNAVAILABLE: u32 = 0x0000_0001;
    const STATE_SYSTEM_PRESSED: u32 = 0x0000_0008;

    let mut pacc: *mut core::ffi::c_void = std::ptr::null_mut();
    let mut var_child: VARIANT = unsafe { std::mem::zeroed() };
    let hr = unsafe { AccessibleObjectFromPoint(pt, &mut pacc, &mut var_child) };
    if hr != S_OK || pacc.is_null() {
        unsafe {
            VariantClear(&mut var_child);
        }
        return None;
    }

    struct AccGuard(*mut core::ffi::c_void);
    impl Drop for AccGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let vtbl = *(self.0 as *const *const IAccessibleVtbl);
                    ((*vtbl).release)(self.0);
                }
            }
        }
    }
    let _acc_guard = AccGuard(pacc);
    let vtbl = unsafe { &**(pacc as *const *const IAccessibleVtbl) };

    // Read element screen rect so we trigger at most once per taskbar button
    let (mut lx, mut ly, mut lw, mut lh) = (0i32, 0i32, 0i32, 0i32);
    let hr_loc = (vtbl.acc_location)(pacc, &mut lx, &mut ly, &mut lw, &mut lh, var_child);
    let btn_rect = if hr_loc == S_OK && lw >= 12 && lw <= 520 && lh >= 12 && lh <= 340 {
        RECT {
            left: lx,
            top: ly,
            right: lx + lw,
            bottom: ly + lh,
        }
    } else {
        // Container/whole taskbar hit rather than an individual icon
        unsafe {
            VariantClear(&mut var_child);
        }
        return None;
    };

    // Read role & state
    let mut var_role: VARIANT = unsafe { std::mem::zeroed() };
    let role = if (vtbl.get_acc_role)(pacc, var_child, &mut var_role) == S_OK {
        let r = variant_as_u32(&var_role).unwrap_or(0);
        unsafe {
            VariantClear(&mut var_role);
        }
        r
    } else {
        0
    };

    let mut var_state: VARIANT = unsafe { std::mem::zeroed() };
    let state = if (vtbl.get_acc_state)(pacc, var_child, &mut var_state) == S_OK {
        let s = variant_as_u32(&var_state).unwrap_or(0);
        unsafe {
            VariantClear(&mut var_state);
        }
        s
    } else {
        0
    };

    // Never click disabled or already-active (pressed) buttons — clicking an active button minimizes it!
    if (state & STATE_SYSTEM_UNAVAILABLE) != 0 || (state & STATE_SYSTEM_PRESSED) != 0 {
        unsafe {
            VariantClear(&mut var_child);
        }
        return Some(btn_rect);
    }

    let valid_role = matches!(
        role,
        ROLE_SYSTEM_PUSHBUTTON
            | ROLE_SYSTEM_MENUBUTTON
            | ROLE_SYSTEM_BUTTONDROPDOWN
            | ROLE_SYSTEM_MENUITEM
            | ROLE_SYSTEM_LISTITEM
            | ROLE_SYSTEM_GRAPHIC
    );
    if !valid_role {
        unsafe {
            VariantClear(&mut var_child);
        }
        return None;
    }

    let mut bstr_name: windows_sys::core::BSTR = std::ptr::null_mut();
    let acc_name = if (vtbl.get_acc_name)(pacc, var_child, &mut bstr_name) == S_OK {
        read_bstr_and_free(bstr_name)
    } else {
        String::new()
    };

    let (base_name, running_count) = parse_taskbar_button_name(&acc_name);

    // Never click Rika's own taskbar button while Rika is foreground
    if fg_at_start == rika_hwnd && normalize_app_token(&base_name) == "rika" {
        unsafe {
            VariantClear(&mut var_child);
        }
        return Some(btn_rect);
    }

    let is_confirmed_running = zone == TaskbarHoverZone::Thumbnail
        || running_count.is_some()
        || role == ROLE_SYSTEM_MENUBUTTON
        || role == ROLE_SYSTEM_BUTTONDROPDOWN
        || (state & STATE_SYSTEM_HASPOPUP) != 0;

    // 1) For a single running window (or thumbnail preview), bring its HWND directly to foreground
    //    from OUR foreground process — immune to ForegroundLockTimeout & EnableLUA=0!
    if running_count.unwrap_or(1) <= 1
        && let Some(target_hwnd) = find_matching_top_window(&base_name, rika_hwnd, fg_at_start)
    {
        bring_window_to_front_for_drop(target_hwnd);
        unsafe {
            VariantClear(&mut var_child);
        }
        return Some(btn_rect);
    }

    // 2) For multi-window groups (e.g. 2 Chrome windows -> opens Windows 10 thumbnail preview)
    //    or confirmed-running UWP apps whose window title didn't match, invoke MSAA default action.
    //    Unlaunched pinned shortcuts are skipped so we never accidentally launch apps!
    if is_confirmed_running {
        unsafe {
            AllowSetForegroundWindow(ASFW_ANY);
        }
        let _ = (vtbl.acc_do_default_action)(pacc, var_child);
    }

    unsafe {
        VariantClear(&mut var_child);
    }
    Some(btn_rect)
}

struct TaskbarHoverWatchGuard {
    running: std::sync::Arc<std::sync::atomic::AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl TaskbarHoverWatchGuard {
    fn start(rika_hwnd: isize) -> Self {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::{Duration, Instant};
        use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
        use windows_sys::Win32::System::Com::{
            COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
        };
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            ASFW_ANY, AllowSetForegroundWindow, GetCursorPos, GetForegroundWindow,
        };

        let running = Arc::new(AtomicBool::new(true));
        let flag = Arc::clone(&running);

        let handle = std::thread::spawn(move || {
            let com_hr = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
            let rika = rika_hwnd as HWND;

            let mut dwell_origin: Option<(POINT, Instant, HWND, TaskbarHoverZone)> = None;
            let mut last_activated_rect: Option<RECT> = None;

            while flag.load(Ordering::Relaxed) {
                let lmb_down = unsafe { GetAsyncKeyState(VK_LBUTTON as i32) } < 0;
                if !lmb_down {
                    break;
                }

                let mut pt = POINT { x: 0, y: 0 };
                if unsafe { GetCursorPos(&mut pt) } == 0 {
                    std::thread::sleep(Duration::from_millis(40));
                    continue;
                }

                let zone = classify_taskbar_hover_zone(pt);
                if zone == TaskbarHoverZone::None {
                    dwell_origin = None;
                    last_activated_rect = None;
                    std::thread::sleep(Duration::from_millis(40));
                    continue;
                }

                // Keep granting foreground permission while cursor is over the taskbar
                unsafe {
                    AllowSetForegroundWindow(ASFW_ANY);
                }

                // Clear per-button lock once cursor moves off the previously activated button
                if let Some(ref r) = last_activated_rect {
                    if rect_contains(r, pt) {
                        std::thread::sleep(Duration::from_millis(40));
                        continue;
                    } else {
                        last_activated_rect = None;
                    }
                }

                let now = Instant::now();
                match dwell_origin {
                    Some((orig_pt, started, fg_at_start, orig_zone))
                        if orig_zone == zone
                            && (pt.x - orig_pt.x).abs() <= 12
                            && (pt.y - orig_pt.y).abs() <= 12 =>
                    {
                        let delay_ms = if zone == TaskbarHoverZone::Thumbnail {
                            300
                        } else {
                            400
                        };
                        if started.elapsed() >= Duration::from_millis(delay_ms) {
                            let fg_now = unsafe { GetForegroundWindow() };
                            if fg_now != fg_at_start {
                                // Native Windows 10 Taskbar already switched windows — do nothing!
                                last_activated_rect = Some(RECT {
                                    left: pt.x - 24,
                                    top: pt.y - 24,
                                    right: pt.x + 24,
                                    bottom: pt.y + 24,
                                });
                            } else if let Some(rect) =
                                activate_hovered_taskbar_item(pt, zone, rika, fg_at_start)
                            {
                                last_activated_rect = Some(rect);
                            } else {
                                // Prevent hot-looping over empty taskbar area
                                last_activated_rect = Some(RECT {
                                    left: pt.x - 16,
                                    top: pt.y - 16,
                                    right: pt.x + 16,
                                    bottom: pt.y + 16,
                                });
                            }
                            dwell_origin = None;
                        }
                    }
                    _ => {
                        let fg_now = unsafe { GetForegroundWindow() };
                        dwell_origin = Some((pt, now, fg_now, zone));
                    }
                }

                std::thread::sleep(Duration::from_millis(40));
            }

            if com_hr == 0 || com_hr == 1 {
                unsafe {
                    CoUninitialize();
                }
            }
        });

        Self {
            running,
            handle: Some(handle),
        }
    }
}

impl Drop for TaskbarHoverWatchGuard {
    fn drop(&mut self) {
        self.running
            .store(false, std::sync::atomic::Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn release_foreign_mouse_capture() {
    use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GUITHREADINFO, GetGUIThreadInfo, GetWindowThreadProcessId, PostMessageW, WM_CANCELMODE,
    };

    unsafe {
        let mut gti: GUITHREADINFO = std::mem::zeroed();
        gti.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
        if GetGUIThreadInfo(0, &mut gti) != 0 && !gti.hwndCapture.is_null() {
            let cap_hwnd = gti.hwndCapture;
            PostMessageW(cap_hwnd, WM_CANCELMODE, 0, 0);
            let cap_tid = GetWindowThreadProcessId(cap_hwnd, std::ptr::null_mut());
            let my_tid = GetCurrentThreadId();
            if cap_tid != 0 && cap_tid != my_tid && AttachThreadInput(my_tid, cap_tid, 1) != 0 {
                ReleaseCapture();
                AttachThreadInput(my_tid, cap_tid, 0);
            }
        }
        ReleaseCapture();
    }
}

/// Check whether the mouse cursor is still holding LMB and has moved onto any window
/// outside `rika_hwnd` (including overlapping apps like Telegram/Discord, Desktop, or Taskbar).
/// Returns `None` if LMB is no longer pressed, `Some(true)` if over another window,
/// or `Some(false)` if still over Rika itself.
pub fn is_cursor_outside_window(rika_hwnd: isize) -> Option<bool> {
    use windows_sys::Win32::Foundation::{HWND, POINT};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GA_ROOT, GA_ROOTOWNER, GetAncestor, GetCursorPos, WindowFromPoint,
    };

    let lmb_down = unsafe { GetAsyncKeyState(VK_LBUTTON as i32) } < 0;
    if !lmb_down {
        return None;
    }

    let mut pt = POINT { x: 0, y: 0 };
    if unsafe { GetCursorPos(&mut pt) } == 0 {
        return Some(false);
    }

    let rika = rika_hwnd as HWND;
    let under = unsafe { WindowFromPoint(pt) };
    if under.is_null() {
        return Some(true);
    }
    if under == rika {
        return Some(false);
    }
    let root = unsafe { GetAncestor(under, GA_ROOT) };
    if root == rika {
        return Some(false);
    }
    let owner = unsafe { GetAncestor(under, GA_ROOTOWNER) };
    if owner == rika {
        return Some(false);
    }
    Some(true)
}

/// Start a pure `CF_HDROP` native Windows OLE drag-and-drop operation (`ole32::DoDragDrop`)
/// from the main STA UI thread so files drop cleanly into Telegram, Discord, Chrome,
/// Photoshop, VS Code, Desktop, Explorer, etc. AND hovering Windows 10/11 Taskbar restores
/// minimized/background windows instead of triggering "Pin to <app>" jump-list pinning!
pub fn start_native_file_drag(hwnd: isize, paths: &[String]) -> Result<NativeDragResult, String> {
    use windows_sys::Win32::Foundation::DRAGDROP_S_DROP;
    use windows_sys::Win32::System::Ole::{
        DROPEFFECT, DROPEFFECT_COPY as OLE_COPY, DROPEFFECT_MOVE as OLE_MOVE,
        DROPEFFECT_NONE as OLE_NONE, DoDragDrop,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
    use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

    if paths.is_empty() {
        return Ok(NativeDragResult {
            dropped: false,
            effect: "none".to_string(),
        });
    }

    // Abort immediately if the user already released the left mouse button
    let lmb_down = unsafe { GetAsyncKeyState(VK_LBUTTON as i32) } < 0;
    if !lmb_down {
        return Ok(NativeDragResult {
            dropped: false,
            effect: "none".to_string(),
        });
    }

    let _ole = OleGuard::init()?;
    let data_obj = create_hdrop_data_object(paths)?;
    let drop_source = create_simple_drop_source();

    // Hand mouse capture from WebView2 (msedgewebview2.exe) to Windows OLE AND grant foreground
    // activation rights so Windows 10/11 Taskbar can auto-restore & focus apps on hover!
    release_foreign_mouse_capture();
    unsafe {
        AllowSetForegroundWindow(ASFW_ANY);
    }

    let _tb_watch = TaskbarHoverWatchGuard::start(hwnd);

    let allowed: DROPEFFECT = OLE_COPY | OLE_MOVE;
    let mut performed: DROPEFFECT = OLE_NONE;
    let hr = unsafe {
        DoDragDrop(
            data_obj.as_ptr(),
            drop_source.as_ptr(),
            allowed,
            &mut performed,
        )
    };
    drop(_tb_watch);

    let dropped = hr == DRAGDROP_S_DROP;
    let effect = if !dropped {
        "none"
    } else if (performed & OLE_MOVE) != 0 {
        "move"
    } else if (performed & OLE_COPY) != 0 {
        "copy"
    } else {
        "none"
    };

    Ok(NativeDragResult {
        dropped,
        effect: effect.to_string(),
    })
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

    #[test]
    fn test_parse_taskbar_button_name_and_window_matching() {
        assert_eq!(
            parse_taskbar_button_name("Telegram — 1 работающее окно"),
            ("Telegram".to_string(), Some(1))
        );
        assert_eq!(
            parse_taskbar_button_name("Google Chrome — 3 работающих окна"),
            ("Google Chrome".to_string(), Some(3))
        );
        assert_eq!(
            parse_taskbar_button_name("Проводник — 5 работающих окон"),
            ("Проводник".to_string(), Some(5))
        );
        assert_eq!(
            parse_taskbar_button_name("Discord - 1 running window"),
            ("Discord".to_string(), Some(1))
        );
        assert_eq!(
            parse_taskbar_button_name("Telegram (2294)"),
            ("Telegram (2294)".to_string(), None)
        );
        assert_eq!(
            parse_taskbar_button_name("Калькулятор"),
            ("Калькулятор".to_string(), None)
        );

        assert!(score_window_match("Telegram", "telegram", "Telegram (2294)", "Qt51515QWindowIcon", "Telegram") >= 90);
        assert!(score_window_match("Проводник", "проводник", "Загрузки", "CabinetWClass", "explorer") >= 100);
        assert!(score_window_match("Discord", "discord", "#general - Discord", "Chrome_WidgetWin_1", "Discord") >= 90);
        assert!(score_window_match("Steam", "steam", "Steam", "SDL_app", "steamwebhelper") >= 90);
        assert_eq!(score_window_match("Telegram", "telegram", "Notepad", "Notepad", "notepad"), 0);
    }

    #[test]
    fn test_hdrop_data_object_provides_cf_hdrop_and_rejects_shell_idlist() {
        use windows_sys::Win32::Foundation::{DATA_S_SAMEFORMATETC, DV_E_FORMATETC, S_OK};
        use windows_sys::Win32::System::Com::{
            DVASPECT_CONTENT, FORMATETC, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
        };

        let _ole = OleGuard::init().expect("OleInitialize should succeed");
        let tmp = std::env::temp_dir().join("rika_drag_test_probe.txt");
        let _ = std::fs::write(&tmp, b"rika drag probe");
        let tmp_str = tmp.to_string_lossy().into_owned();

        let obj = create_hdrop_data_object(&[tmp_str.clone()])
            .expect("HDROP IDataObject should be created for existing local file");

        let fmt_hdrop = FORMATETC {
            cfFormat: CF_HDROP as u16,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT,
            lindex: -1,
            tymed: TYMED_HGLOBAL as u32,
        };
        let hr_q = hdrop_query_get_data(obj.as_ptr(), &fmt_hdrop);
        assert_eq!(hr_q, S_OK, "IDataObject must expose CF_HDROP");

        // Verify GetCanonicalFormatEtc returns DATA_S_SAMEFORMATETC
        let mut canon: FORMATETC = unsafe { std::mem::zeroed() };
        assert_eq!(
            hdrop_get_canonical(obj.as_ptr(), &fmt_hdrop, &mut canon),
            DATA_S_SAMEFORMATETC
        );
        assert!(canon.ptd.is_null());

        // Verify GetData actually returns a valid HDROP containing our exact file path
        let mut med = STGMEDIUM {
            tymed: 0,
            u: STGMEDIUM_0 {
                hGlobal: std::ptr::null_mut(),
            },
            pUnkForRelease: std::ptr::null_mut(),
        };
        let hr_get = hdrop_get_data(obj.as_ptr(), &fmt_hdrop, &mut med);
        assert_eq!(hr_get, S_OK);
        unsafe {
            let hdrop = med.u.hGlobal;
            let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, std::ptr::null_mut(), 0);
            assert_eq!(count, 1);
            let len = DragQueryFileW(hdrop, 0, std::ptr::null_mut(), 0);
            let mut buf = vec![0u16; (len + 1) as usize];
            DragQueryFileW(hdrop, 0, buf.as_mut_ptr(), len + 1);
            let decoded = String::from_utf16_lossy(&buf[..len as usize]);
            assert_eq!(decoded.to_lowercase(), tmp_str.to_lowercase());
            GlobalFree(hdrop);
        }

        // Verify shell helper SetData -> GetData roundtrip works (e.g. DragWindow / InShellDragLoop)
        let helper_cf =
            unsafe { RegisterClipboardFormatW(to_wide_null("InShellDragLoop").as_ptr()) as u16 };
        let fmt_helper = FORMATETC {
            cfFormat: helper_cf,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT,
            lindex: -1,
            tymed: TYMED_HGLOBAL as u32,
        };
        let h_in = bytes_to_hglobal(&1u32.to_le_bytes()).unwrap();
        let med_in = STGMEDIUM {
            tymed: TYMED_HGLOBAL as u32,
            u: STGMEDIUM_0 { hGlobal: h_in },
            pUnkForRelease: std::ptr::null_mut(),
        };
        assert_eq!(hdrop_set_data(obj.as_ptr(), &fmt_helper, &med_in, 1), S_OK);
        assert_eq!(hdrop_query_get_data(obj.as_ptr(), &fmt_helper), S_OK);
        let mut med_out = STGMEDIUM {
            tymed: 0,
            u: STGMEDIUM_0 {
                hGlobal: std::ptr::null_mut(),
            },
            pUnkForRelease: std::ptr::null_mut(),
        };
        assert_eq!(hdrop_get_data(obj.as_ptr(), &fmt_helper, &mut med_out), S_OK);
        unsafe {
            let ptr = GlobalLock(med_out.u.hGlobal) as *const u32;
            assert!(!ptr.is_null());
            assert_eq!(*ptr, 1u32);
            GlobalUnlock(med_out.u.hGlobal);
            GlobalFree(med_out.u.hGlobal);
        }

        // Verify Shell IDList Array is NOT exposed (and cannot be injected via SetData)
        // so Windows 10 Taskbar cannot hijack as "Pin to <app>"
        let fmt_idlist = FORMATETC {
            cfFormat: shell_idlist_cf(),
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT,
            lindex: -1,
            tymed: TYMED_HGLOBAL as u32,
        };
        let h_bad = bytes_to_hglobal(&[0u8; 8]).unwrap();
        let med_bad = STGMEDIUM {
            tymed: TYMED_HGLOBAL as u32,
            u: STGMEDIUM_0 { hGlobal: h_bad },
            pUnkForRelease: std::ptr::null_mut(),
        };
        assert_eq!(
            hdrop_set_data(obj.as_ptr(), &fmt_idlist, &med_bad, 0),
            DV_E_FORMATETC
        );
        unsafe {
            GlobalFree(h_bad);
        }
        assert_eq!(
            hdrop_query_get_data(obj.as_ptr(), &fmt_idlist),
            DV_E_FORMATETC,
            "Shell IDList Array must be rejected to avoid Windows 10 Taskbar jump-list pin hijack"
        );

        let _ = std::fs::remove_file(&tmp);
        assert!(create_hdrop_data_object(&["__TRASH__/1".to_string()]).is_err());
    }

    #[test]
    fn test_quick_command_parsing_and_unknown_rejection() {
        assert_eq!(
            parse_quick_command_input("  CMD  "),
            Some(("cmd".to_string(), String::new()))
        );
        assert_eq!(
            parse_quick_command_input("cmd /k dir"),
            Some(("cmd".to_string(), "/k dir".to_string()))
        );
        assert_eq!(
            parse_quick_command_input("> git status"),
            Some((">".to_string(), "git status".to_string()))
        );
        assert_eq!(parse_quick_command_input(">   "), None);
        assert_eq!(parse_quick_command_input(""), None);

        // Ordinary search words (even if System32 has find.exe/sort.exe) MUST NOT launch
        for word in ["find", "sort", "tree", "readme", "photo", "shutdown"] {
            let res = run_quick_command(word, r"C:\").unwrap();
            assert!(!res.launched, "search word `{word}` must not launch as quick command");
        }
    }
}
