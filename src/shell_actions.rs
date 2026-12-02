//! Native Windows Shell actions for Rika:
//! 1. Real Windows "Open With" (`list_open_with_apps`, `launch_open_with_app`,
//!    `open_with_system_dialog`, `get_app_icon_png`).
//! 2. Elevated execution ("Run as Administrator": `can_run_as_admin`, `run_as_admin`,
//!    `open_terminal_as_admin`).
//! 3. Native Drive context-menu actions (`open_new_rika_window`, `show_drive_properties`,
//!    `open_format_drive_dialog`, `rename_volume_label`, `eject_drive`).

use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, c_void};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, HANDLE, HWND, INVALID_HANDLE_VALUE, S_OK,
};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDC, GetDIBits, GetObjectW, HDC, HGDIOBJ, ReleaseDC,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDriveTypeW, GetVolumeInformationW,
    OPEN_EXISTING, SetVolumeLabelW,
};
use windows_sys::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
    CoInitializeEx, CoUninitialize,
};
use windows_sys::core::GUID;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_EXPAND_SZ,
    REG_SZ, RegCloseKey, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW, RegQueryValueExW,
};
use windows_sys::Win32::UI::Shell::{
    ExtractIconExW, SEE_MASK_INVOKEIDLIST, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON,
    SHGetFileInfoW, SHELLEXECUTEINFOW, ShellExecuteExW, ShellExecuteW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, DestroyIcon, GetIconInfo, HICON, ICONINFO, IMAGE_ICON,
    IsWindow, LR_LOADFROMFILE, LoadImageW, SW_SHOWNORMAL,
};

// =========================================================================
// Win32 Constants & Direct DLL FFI (zero Cargo.toml dependency churn)
// =========================================================================

const DETACHED_PROCESS: u32 = 0x0000_0008;
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;

const DRIVE_UNKNOWN: u32 = 0;
const DRIVE_NO_ROOT_DIR: u32 = 1;
const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;

const OAIF_ALLOW_REGISTRATION: u32 = 0x0000_0001;
const OAIF_EXEC: u32 = 0x0000_0004;
const HRESULT_ERROR_CANCELLED: i32 = 0x8007_04C7u32 as i32;

const SHOP_FILEPATH: u32 = 0x0000_0002;
const SHFMT_ID_DEFAULT: u32 = 0x0000_FFFF;

const FSCTL_LOCK_VOLUME: u32 = 0x0009_0018;
const FSCTL_UNLOCK_VOLUME: u32 = 0x0009_001C;
const FSCTL_DISMOUNT_VOLUME: u32 = 0x0009_0020;
const IOCTL_STORAGE_MEDIA_REMOVAL: u32 = 0x002D_4804;
const IOCTL_STORAGE_EJECT_MEDIA: u32 = 0x002D_4808;

const ERROR_INVALID_FUNCTION: u32 = 1;
const ERROR_ACCESS_DENIED_WIN32: u32 = 5;
const ERROR_WRITE_PROTECT: u32 = 19;
const ERROR_SHARING_VIOLATION: u32 = 32;
const ERROR_INVALID_NAME: u32 = 123;
const ERROR_LABEL_TOO_LONG: u32 = 154;
const ERROR_NO_MORE_ITEMS: u32 = 259;
const ERROR_ELEVATION_REQUIRED: i32 = 740;
const SE_ERR_NOASSOC: isize = 31;

const MAX_ICON_CACHE_ENTRIES: usize = 512;
const ICON_TARGET_SIZE: u32 = 32;

#[repr(C)]
struct OpenAsInfo {
    pcsz_file: *const u16,
    pcsz_class: *const u16,
    oaif_in_flags: u32,
}

#[repr(C)]
struct PreventMediaRemoval {
    prevent_media_removal: u8,
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHOpenWithDialog(hwnd_parent: HWND, pov: *const OpenAsInfo) -> i32;
    fn SHObjectProperties(
        hwnd: HWND,
        shop_object_type: u32,
        psz_object_name: *const u16,
        psz_property_page: *const u16,
    ) -> i32;
    fn SHFormatDrive(hwnd: HWND, drive: u32, fmt_id: u32, options: u32) -> u32;
}

#[link(name = "shlwapi")]
unsafe extern "system" {
    fn SHLoadIndirectString(
        psz_source: *const u16,
        psz_out_buf: *mut u16,
        cch_out_buf: u32,
        ppv_reserved: *mut *mut c_void,
    ) -> i32;
}

#[link(name = "version")]
unsafe extern "system" {
    fn GetFileVersionInfoSizeW(lptstr_filename: *const u16, lpdw_handle: *mut u32) -> u32;
    fn GetFileVersionInfoW(
        lptstr_filename: *const u16,
        dw_handle: u32,
        dw_len: u32,
        lp_data: *mut c_void,
    ) -> i32;
    fn VerQueryValueW(
        p_block: *const c_void,
        lp_sub_block: *const u16,
        lplp_buffer: *mut *mut c_void,
        pu_len: *mut u32,
    ) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn PrivateExtractIconsW(
        sz_file_name: *const u16,
        n_icon_index: i32,
        cx_icon: i32,
        cy_icon: i32,
        phicon: *mut HICON,
        piconid: *mut u32,
        n_icons: u32,
        flags: u32,
    ) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn DeviceIoControl(
        h_device: HANDLE,
        dw_io_control_code: u32,
        lp_in_buffer: *const c_void,
        n_in_buffer_size: u32,
        lp_out_buffer: *mut c_void,
        n_out_buffer_size: u32,
        lp_bytes_returned: *mut u32,
        lp_overlapped: *mut c_void,
    ) -> i32;
}

// =========================================================================
// RAII Win32 Resource Guards
// =========================================================================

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

struct HandleGuard(HANDLE);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

struct IconGuard(HICON);

impl Drop for IconGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                DestroyIcon(self.0);
            }
        }
    }
}

struct GdiObjectGuard(HGDIOBJ);

impl Drop for GdiObjectGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                DeleteObject(self.0);
            }
        }
    }
}

struct ScreenDcGuard(HDC);

impl Drop for ScreenDcGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                ReleaseDC(std::ptr::null_mut(), self.0);
            }
        }
    }
}

struct CompatDcGuard(HDC);

impl Drop for CompatDcGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                DeleteDC(self.0);
            }
        }
    }
}

// =========================================================================
// Common String, Path & Environment Helpers
// =========================================================================

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn wide_slice_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

fn valid_hwnd_or_null(hwnd: isize) -> HWND {
    if hwnd == 0 {
        return std::ptr::null_mut();
    }
    let h = hwnd as HWND;
    if unsafe { IsWindow(h) } != 0 {
        h
    } else {
        std::ptr::null_mut()
    }
}

/// Safely expands `%VAR%` Windows environment variables without disturbing shell
/// placeholders such as `%1`, `%L`, `%*`, or `%~1`.
fn expand_env_vars(input: &str) -> String {
    if !input.contains('%') {
        return input.to_string();
    }
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(rel_end) = input[i + 1..].find('%')
        {
            let name = &input[i + 1..i + 1 + rel_end];
            let valid_var_name = !name.is_empty()
                && name.len() <= 64
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'(' | b')' | b' ' | b'-'));
            if valid_var_name && let Ok(val) = std::env::var(name) {
                out.push_str(&val);
                i += rel_end + 2;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn strip_verbatim_prefix(s: &str) -> String {
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        s.to_string()
    }
}

fn is_local_drive_path(path: &str) -> bool {
    let norm = strip_verbatim_prefix(&path.replace('/', "\\"));
    let b = norm.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\'
}

fn normalize_exe_path(path: &str) -> String {
    let clean = strip_verbatim_prefix(&path.trim().trim_matches('"').replace('/', "\\"));
    let canonical = std::fs::canonicalize(&clean)
        .ok()
        .map(|p| strip_verbatim_prefix(&p.to_string_lossy()))
        .unwrap_or(clean);

    // Unify %SystemRoot%\notepad.exe with %SystemRoot%\System32\notepad.exe so Windows
    // never yields duplicate entries for system tools.
    if let (Some(parent), Some(fname)) = (
        Path::new(&canonical).parent(),
        Path::new(&canonical).file_name(),
    ) {
        let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        if parent
            .to_string_lossy()
            .trim_end_matches('\\')
            .eq_ignore_ascii_case(sys_root.trim_end_matches('\\'))
        {
            let sys32_cand = PathBuf::from(&sys_root).join("System32").join(fname);
            if sys32_cand.is_file() {
                return sys32_cand.to_string_lossy().into_owned();
            }
        }
    }
    canonical
}

fn normalize_exe_key(exe_path: &str) -> String {
    normalize_exe_path(exe_path).to_lowercase()
}

fn fnv1a_32(bytes: &[u8]) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for &b in bytes {
        hash ^= b as u32;
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

fn extract_extension_with_dot(file_path: &str) -> Option<String> {
    let trimmed = file_path.trim().trim_matches('"').trim();
    if trimmed.is_empty() || trimmed.starts_with("__") {
        return None;
    }
    let file_name = Path::new(trimmed).file_name()?.to_str()?;
    // Handle direct extension inputs like ".txt" or dotfiles like ".env"
    if file_name.starts_with('.') && file_name.len() > 1 && !file_name[1..].contains('.') {
        return Some(file_name.to_ascii_lowercase());
    }
    let ext = Path::new(file_name).extension()?.to_str()?;
    if ext.is_empty() {
        return None;
    }
    Some(format!(".{}", ext.to_ascii_lowercase()))
}

fn find_in_path(exe_name: &str) -> Option<PathBuf> {
    let name = exe_name.trim().trim_matches('"');
    if name.is_empty() {
        return None;
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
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
    find_in_path(name)
}

fn current_exe_key() -> Option<String> {
    static SELF_KEY: OnceLock<Option<String>> = OnceLock::new();
    SELF_KEY
        .get_or_init(|| {
            std::env::current_exe()
                .ok()
                .map(|p| normalize_exe_key(&p.to_string_lossy()))
        })
        .clone()
}

fn is_blocked_open_with_exe(exe_path: &str) -> bool {
    let norm = normalize_exe_key(exe_path);
    if let Some(self_k) = current_exe_key()
        && norm == self_k
    {
        return true;
    }
    let fname = Path::new(exe_path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        fname.as_str(),
        "openwith.exe"
            | "launchwinapp.exe"
            | "pickerhost.exe"
            | "applicationframehost.exe"
            | "shellexperiencehost.exe"
            | "rika.exe"
    )
}

/// Parses a drive specifier (`"E"`, `"E:"`, `"E:\\"`, `"E:/"`, `"e:\\foo"`? No — only drive roots!)
/// into `(drive_letter_upper, "X:\\")`.
fn normalize_drive_root(raw: &str) -> Result<(char, String), String> {
    let trimmed = raw.trim().trim_matches('"').trim();
    let norm = strip_verbatim_prefix(&trimmed.replace('/', "\\"));
    let bytes = norm.as_bytes();
    let letter = if bytes.len() == 1 && bytes[0].is_ascii_alphabetic() {
        (bytes[0] as char).to_ascii_uppercase()
    } else if bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        (bytes[0] as char).to_ascii_uppercase()
    } else if bytes.len() == 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes[2] == b'\\'
    {
        (bytes[0] as char).to_ascii_uppercase()
    } else {
        return Err(format!("Некорректный путь диска: «{raw}»"));
    };
    Ok((letter, format!("{letter}:\\")))
}

fn system_drive_letter() -> Option<char> {
    for var in ["SystemDrive", "SystemRoot"] {
        if let Ok(val) = std::env::var(var) {
            let b = val.trim().as_bytes();
            if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
                return Some((b[0] as char).to_ascii_uppercase());
            }
        }
    }
    None
}

// =========================================================================
// Windows Registry & PE Version Info Helpers
// =========================================================================

fn read_reg_sz(root: HKEY, subkey: &str, value_name: Option<&str>) -> Option<String> {
    let sub_w = to_wide_null(subkey);
    let val_w = value_name.map(to_wide_null);
    let val_ptr = val_w
        .as_ref()
        .map(|v| v.as_ptr())
        .unwrap_or(std::ptr::null());

    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(root, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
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
        let u16_len = (byte_len as usize).div_ceil(2).max(1);
        let mut buf = vec![0u16; u16_len];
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
        let raw = wide_slice_to_string(&buf[..actual_u16]);
        if data_type == REG_EXPAND_SZ {
            Some(expand_env_vars(&raw))
        } else {
            Some(raw)
        }
    }
}

fn reg_value_exists(root: HKEY, subkey: &str, value_name: &str) -> bool {
    let sub_w = to_wide_null(subkey);
    let val_w = to_wide_null(value_name);
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(root, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return false;
        }
        let mut data_type: u32 = 0;
        let mut byte_len: u32 = 0;
        let rc = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            std::ptr::null_mut(),
            &mut data_type,
            std::ptr::null_mut(),
            &mut byte_len,
        );
        RegCloseKey(hkey);
        rc == 0
    }
}

fn enum_reg_value_names(root: HKEY, subkey: &str) -> Vec<String> {
    let sub_w = to_wide_null(subkey);
    let mut out = Vec::new();
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(root, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return out;
        }
        let mut idx: u32 = 0;
        let mut name_buf = vec![0u16; 512];
        loop {
            let mut name_len = name_buf.len() as u32;
            let rc = RegEnumValueW(
                hkey,
                idx,
                name_buf.as_mut_ptr(),
                &mut name_len,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            if rc == ERROR_NO_MORE_ITEMS {
                break;
            }
            if rc == 0 && name_len > 0 {
                let actual = (name_len as usize).min(name_buf.len());
                let name = String::from_utf16_lossy(&name_buf[..actual]);
                if !name.is_empty() {
                    out.push(name);
                }
            } else if rc != 0 {
                break;
            }
            idx += 1;
        }
        RegCloseKey(hkey);
    }
    out
}

fn enum_reg_sz_values(root: HKEY, subkey: &str) -> Vec<(String, String)> {
    let sub_w = to_wide_null(subkey);
    let mut out = Vec::new();
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(root, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return out;
        }
        let mut idx: u32 = 0;
        let mut name_buf = vec![0u16; 256];
        let mut data_buf = vec![0u8; 2048];
        loop {
            let mut name_len = name_buf.len() as u32;
            let mut data_len = data_buf.len() as u32;
            let mut data_type: u32 = 0;
            let rc = RegEnumValueW(
                hkey,
                idx,
                name_buf.as_mut_ptr(),
                &mut name_len,
                std::ptr::null_mut(),
                &mut data_type,
                data_buf.as_mut_ptr(),
                &mut data_len,
            );
            if rc == ERROR_NO_MORE_ITEMS {
                break;
            }
            if rc == 0 && (data_type == REG_SZ || data_type == REG_EXPAND_SZ) {
                let n_actual = (name_len as usize).min(name_buf.len());
                let name = String::from_utf16_lossy(&name_buf[..n_actual]);
                let u16_count = (data_len as usize) / 2;
                let mut wide = Vec::with_capacity(u16_count);
                for pair in data_buf[..u16_count * 2].chunks_exact(2) {
                    wide.push(u16::from_le_bytes([pair[0], pair[1]]));
                }
                let raw = wide_slice_to_string(&wide);
                let val = if data_type == REG_EXPAND_SZ {
                    expand_env_vars(&raw)
                } else {
                    raw
                };
                out.push((name, val));
            } else if rc != 0 && rc != 234 {
                break;
            }
            idx += 1;
        }
        RegCloseKey(hkey);
    }
    out
}

fn enum_reg_subkeys(root: HKEY, subkey: &str) -> Vec<String> {
    let sub_w = to_wide_null(subkey);
    let mut out = Vec::new();
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(root, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return out;
        }
        let mut idx: u32 = 0;
        let mut name_buf = vec![0u16; 256];
        loop {
            let mut name_len = name_buf.len() as u32;
            let rc = RegEnumKeyExW(
                hkey,
                idx,
                name_buf.as_mut_ptr(),
                &mut name_len,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            if rc == ERROR_NO_MORE_ITEMS {
                break;
            }
            if rc == 0 && name_len > 0 {
                let actual = (name_len as usize).min(name_buf.len());
                out.push(String::from_utf16_lossy(&name_buf[..actual]));
            } else if rc != 0 {
                break;
            }
            idx += 1;
        }
        RegCloseKey(hkey);
    }
    out
}

fn resolve_indirect_string(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if !trimmed.starts_with('@') {
        return Some(trimmed.to_string());
    }
    let src_w = to_wide_null(trimmed);
    let mut out_buf = vec![0u16; 512];
    let hr = unsafe {
        SHLoadIndirectString(
            src_w.as_ptr(),
            out_buf.as_mut_ptr(),
            out_buf.len() as u32,
            std::ptr::null_mut(),
        )
    };
    if hr == S_OK {
        let resolved = wide_slice_to_string(&out_buf).trim().to_string();
        if !resolved.is_empty() && !resolved.starts_with('@') {
            return Some(resolved);
        }
    }
    None
}

fn read_pe_version_app_name(exe_path: &str) -> Option<String> {
    let path_w = to_wide_null(exe_path);
    unsafe {
        let mut handle: u32 = 0;
        let size = GetFileVersionInfoSizeW(path_w.as_ptr(), &mut handle);
        if size == 0 || size > 4 * 1024 * 1024 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        if GetFileVersionInfoW(path_w.as_ptr(), 0, size, buf.as_mut_ptr() as *mut c_void) == 0 {
            return None;
        }

        // Gather (lang, codepage) pairs from \VarFileInfo\Translation plus common defaults.
        let mut lang_cps: Vec<(u16, u16)> = Vec::new();
        let trans_q = to_wide_null(r"\VarFileInfo\Translation");
        let mut lp_trans: *mut c_void = std::ptr::null_mut();
        let mut trans_bytes: u32 = 0;
        if VerQueryValueW(
            buf.as_ptr() as *const c_void,
            trans_q.as_ptr(),
            &mut lp_trans,
            &mut trans_bytes,
        ) != 0
            && !lp_trans.is_null()
            && trans_bytes >= 4
        {
            let count = (trans_bytes as usize) / 4;
            let pairs = std::slice::from_raw_parts(lp_trans as *const [u16; 2], count);
            for &[lang, cp] in pairs {
                lang_cps.push((lang, cp));
            }
        }
        for fallback in [
            (0x0419, 0x04B0), // ru-RU Unicode
            (0x0409, 0x04B0), // en-US Unicode
            (0x0409, 0x04E4), // en-US Windows-1252
            (0x0000, 0x04B0), // Neutral Unicode
        ] {
            if !lang_cps.contains(&fallback) {
                lang_cps.push(fallback);
            }
        }

        for field in ["FileDescription", "ProductName"] {
            for &(lang, cp) in &lang_cps {
                let query = to_wide_null(&format!(
                    r"\StringFileInfo\{lang:04X}{cp:04X}\{field}"
                ));
                let mut lp_val: *mut c_void = std::ptr::null_mut();
                let mut val_len: u32 = 0;
                if VerQueryValueW(
                    buf.as_ptr() as *const c_void,
                    query.as_ptr(),
                    &mut lp_val,
                    &mut val_len,
                ) != 0
                    && !lp_val.is_null()
                    && val_len > 1
                {
                    let slice =
                        std::slice::from_raw_parts(lp_val as *const u16, val_len as usize);
                    let text = wide_slice_to_string(slice).trim().to_string();
                    if is_usable_app_display_name(&text) {
                        return Some(text);
                    }
                }
            }
        }
    }
    None
}

fn is_usable_app_display_name(name: &str) -> bool {
    let t = name.trim();
    if t.is_empty() || t.starts_with('@') || t.starts_with("ms-resource:") {
        return false;
    }
    let low = t.to_ascii_lowercase();
    if low.contains("operating system") || low.contains("операционная система") {
        return false;
    }
    true
}

fn clean_exe_stem_name(exe_path: &str) -> String {
    let stem = Path::new(exe_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Приложение")
        .trim();
    if stem.is_empty() {
        return "Приложение".to_string();
    }
    let mut chars = stem.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => "Приложение".to_string(),
    }
}

fn resolve_app_display_name(exe_path: &str, prog_id: Option<&str>) -> String {
    let exe_file_name = Path::new(exe_path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");

    // 1. ProgID-level friendly application names (never use ProgID default value, which is the file type!)
    if let Some(pid) = prog_id {
        for (sub, val) in [
            (format!(r"{pid}\Application"), "ApplicationName"),
            (pid.to_string(), "FriendlyAppName"),
            (format!(r"{pid}\shell\open"), "FriendlyAppName"),
        ] {
            if let Some(raw) = read_reg_sz(HKEY_CLASSES_ROOT, &sub, Some(val))
                && let Some(resolved) = resolve_indirect_string(&raw)
                && is_usable_app_display_name(&resolved)
            {
                return resolved;
            }
        }
    }

    // 2. HKCR\Applications\<exe>\FriendlyAppName
    if !exe_file_name.is_empty()
        && let Some(raw) = read_reg_sz(
            HKEY_CLASSES_ROOT,
            &format!(r"Applications\{exe_file_name}"),
            Some("FriendlyAppName"),
        )
        && let Some(resolved) = resolve_indirect_string(&raw)
        && is_usable_app_display_name(&resolved)
    {
        return resolved;
    }

    // 3. Windows Shell MuiCache (carries localized Russian names such as "Блокнот", "Google Chrome")
    const MUI_CACHE_KEY: &str =
        r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache";
    let norm_exe = normalize_exe_path(exe_path);
    for candidate_path in [exe_path, norm_exe.as_str()] {
        let key_name = format!("{candidate_path}.FriendlyAppName");
        if let Some(raw) = read_reg_sz(HKEY_CURRENT_USER, MUI_CACHE_KEY, Some(&key_name))
            && let Some(resolved) = resolve_indirect_string(&raw)
            && is_usable_app_display_name(&resolved)
            && !resolved.to_ascii_lowercase().ends_with(".exe")
        {
            return resolved;
        }
    }

    // 4. PE Version Info FileDescription / ProductName
    if let Some(desc) = read_pe_version_app_name(exe_path) {
        return desc;
    }

    // 5. Fallback: clean executable stem
    clean_exe_stem_name(exe_path)
}

// =========================================================================
// 1. Real Windows "Open With" Discovery, Launch, Dialog & Icon Extraction
// =========================================================================

#[derive(Debug, Clone, Serialize)]
pub struct OpenWithApp {
    pub id: String,
    pub name: String,
    pub exe_path: String,
    pub command: String,
    pub icon_key: String,
    pub is_recommended: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedCommand {
    exe_token: String,
    args_template: String,
}

/// Splits a Windows registry shell command string into `(exe_token, args_template)`.
/// Supports quoted paths, unquoted paths containing spaces, and bare executable names.
fn split_shell_command(raw_command: &str) -> Option<ParsedCommand> {
    let expanded = expand_env_vars(raw_command);
    let trimmed = expanded.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Case 1: Quoted executable path `"C:\Program Files\App\app.exe" "%1"`
    if let Some(rest) = trimmed.strip_prefix('"') {
        let close = rest.find('"')?;
        let exe = rest[..close].trim().to_string();
        let args = rest[close + 1..].trim().to_string();
        if exe.is_empty() {
            return None;
        }
        return Some(ParsedCommand {
            exe_token: exe,
            args_template: args,
        });
    }

    // Case 2: Unquoted path — check progressive space-separated prefixes for real files
    // (handles legacy registry keys like `C:\Program Files\My App\app.exe %1`),
    // falling back to an executable extension boundary or the first whitespace token.
    let bytes = trimmed.as_bytes();
    let mut split_positions = Vec::new();
    for (idx, &b) in bytes.iter().enumerate() {
        if b.is_ascii_whitespace() {
            split_positions.push(idx);
        }
    }
    split_positions.push(trimmed.len());

    // First pass: look for a prefix that actually exists as a file on disk.
    for &pos in &split_positions {
        let cand = &trimmed[..pos];
        if Path::new(cand).is_file() {
            return Some(ParsedCommand {
                exe_token: cand.to_string(),
                args_template: trimmed[pos..].trim().to_string(),
            });
        }
    }

    // Second pass: look for a prefix ending with a known executable extension.
    for &pos in &split_positions {
        let cand = &trimmed[..pos];
        let low = cand.to_ascii_lowercase();
        if low.ends_with(".exe")
            || low.ends_with(".com")
            || low.ends_with(".bat")
            || low.ends_with(".cmd")
        {
            return Some(ParsedCommand {
                exe_token: cand.to_string(),
                args_template: trimmed[pos..].trim().to_string(),
            });
        }
    }

    // Fallback: first whitespace-delimited token
    let first_end = split_positions[0];
    let exe = trimmed[..first_end].trim().to_string();
    if exe.is_empty() {
        return None;
    }
    Some(ParsedCommand {
        exe_token: exe,
        args_template: trimmed[first_end..].trim().to_string(),
    })
}

/// Resolves an executable path or bare executable filename (`notepad.exe`, `Photoshop.exe`,
/// `chrome.exe`) via direct path, `App Paths` (HKCU/HKLM), `System32`/`SystemRoot`, and `PATH`.
fn resolve_exe_path(raw: &str) -> Option<String> {
    let expanded = expand_env_vars(raw);
    let clean = expanded.trim().trim_matches('"').trim();
    if clean.is_empty() || clean.contains('\0') || clean.contains('!') {
        return None;
    }

    let p = Path::new(clean);
    if p.is_file() {
        return Some(normalize_exe_path(clean));
    }

    // Bare executable name (no directory separator): check App Paths, System32, SystemRoot, PATH.
    if !clean.contains('\\') && !clean.contains('/') {
        let exe_name = if clean.contains('.') {
            clean.to_string()
        } else {
            format!("{clean}.exe")
        };

        for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            let sub = format!(
                r"Software\Microsoft\Windows\CurrentVersion\App Paths\{exe_name}"
            );
            if let Some(app_path) = read_reg_sz(root, &sub, None) {
                let expanded_ap = expand_env_vars(&app_path);
                let ap_clean = expanded_ap.trim().trim_matches('"').trim();
                if !ap_clean.is_empty() && Path::new(ap_clean).is_file() {
                    return Some(normalize_exe_path(ap_clean));
                }
            }
        }

        if let Some(found) = find_system_or_path_exe(&exe_name, &[]) {
            return Some(normalize_exe_path(&found.to_string_lossy()));
        }
    }

    None
}

fn validate_icon_location(raw: &str) -> Option<String> {
    let expanded = expand_env_vars(raw);
    let trimmed = expanded.trim();
    if trimmed.is_empty() || trimmed.starts_with("@{") || trimmed.contains("ms-resource:") {
        return None;
    }
    let (file_part, index) = parse_icon_location(trimmed)?;
    let resolved = if Path::new(&file_part).is_file() {
        normalize_exe_path(&file_part)
    } else {
        resolve_exe_path(&file_part)?
    };
    if !is_local_drive_path(&resolved) {
        return None;
    }
    if index == 0 {
        Some(resolved)
    } else {
        Some(format!("{resolved},{index}"))
    }
}

fn resolve_app_icon_key(exe_path: &str, prog_id: Option<&str>) -> String {
    // Only use explicit `Application\ApplicationIcon` (application icon, never `DefaultIcon`
    // which Windows registers as the file-type document icon — e.g. VS Code's blank `default.ico`).
    if let Some(pid) = prog_id
        && let Some(raw) =
            read_reg_sz(HKEY_CLASSES_ROOT, &format!(r"{pid}\Application"), Some("ApplicationIcon"))
        && let Some(valid) = validate_icon_location(&raw)
    {
        return valid;
    }
    exe_path.to_string()
}

struct AppCandidate {
    app: OpenWithApp,
    norm_key: String,
    priority: u8,
    has_rich_command: bool,
    discovery_order: usize,
}

fn resolve_progid_candidate(
    prog_id: &str,
    priority: u8,
    is_recommended: bool,
    discovery_order: usize,
) -> Option<AppCandidate> {
    let pid_trim = prog_id.trim();
    if pid_trim.is_empty() {
        return None;
    }

    // Follow optional CurVer redirection (e.g. `AcroExch.Document` -> `AcroExch.Document.DC`)
    let effective_pid = read_reg_sz(HKEY_CLASSES_ROOT, &format!(r"{pid_trim}\CurVer"), None)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| pid_trim.to_string());

    // Read shell\open\command (or default verb if explicitly set and safe)
    let mut cmd_raw = read_reg_sz(
        HKEY_CLASSES_ROOT,
        &format!(r"{effective_pid}\shell\open\command"),
        None,
    );
    if cmd_raw.as_deref().map(str::trim).unwrap_or("").is_empty()
        && let Some(def_verb) =
            read_reg_sz(HKEY_CLASSES_ROOT, &format!(r"{effective_pid}\shell"), None)
    {
        let verb = def_verb.trim().to_ascii_lowercase();
        if matches!(verb.as_str(), "open" | "opennew" | "view" | "edit" | "play") {
            cmd_raw = read_reg_sz(
                HKEY_CLASSES_ROOT,
                &format!(r"{effective_pid}\shell\{verb}\command"),
                None,
            );
        }
    }

    // UWP / DelegateExecute-only placeholders have no launchable desktop command -> skip cleanly
    let cmd_str = expand_env_vars(cmd_raw.as_deref()?.trim());
    if cmd_str.is_empty() {
        return None;
    }

    let parsed = split_shell_command(&cmd_str)?;
    let exe_path = resolve_exe_path(&parsed.exe_token)?;
    if is_blocked_open_with_exe(&exe_path) {
        return None;
    }

    let norm_key = normalize_exe_key(&exe_path);
    let stem = Path::new(&exe_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("app")
        .to_ascii_lowercase();
    let id = format!("{stem}_{:08x}", fnv1a_32(norm_key.as_bytes()));
    let name = resolve_app_display_name(&exe_path, Some(&effective_pid));
    let icon_key = resolve_app_icon_key(&exe_path, Some(&effective_pid));
    let has_rich_command = parsed.args_template.contains('/') || parsed.args_template.contains('-');

    Some(AppCandidate {
        app: OpenWithApp {
            id,
            name,
            exe_path,
            command: cmd_str,
            icon_key,
            is_recommended,
        },
        norm_key,
        priority,
        has_rich_command,
        discovery_order,
    })
}

fn resolve_exe_list_candidate(
    raw_exe: &str,
    priority: u8,
    is_recommended: bool,
    discovery_order: usize,
) -> Option<AppCandidate> {
    let trimmed = raw_exe.trim().trim_matches('"').trim();
    if trimmed.is_empty() || trimmed.contains('!') || trimmed.starts_with("@{") {
        return None;
    }

    let exe_name_only = Path::new(trimmed)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(trimmed);

    // Honor Windows `NoOpenWith` exclusion flag on HKCR\Applications\<exe>
    if reg_value_exists(
        HKEY_CLASSES_ROOT,
        &format!(r"Applications\{exe_name_only}"),
        "NoOpenWith",
    ) {
        return None;
    }

    // 1. Prefer HKCR\Applications\<exe>\shell\open\command if registered
    let (exe_path, command, has_rich_command) = if let Some(app_cmd) = read_reg_sz(
        HKEY_CLASSES_ROOT,
        &format!(r"Applications\{exe_name_only}\shell\open\command"),
        None,
    ) {
        let expanded = expand_env_vars(app_cmd.trim());
        let parsed = split_shell_command(&expanded)?;
        let resolved = resolve_exe_path(&parsed.exe_token)?;
        let rich = parsed.args_template.contains('/') || parsed.args_template.contains('-');
        (resolved, expanded, rich)
    } else {
        // 2. Fallback: App Paths (HKCU / HKLM) or System32 / SystemRoot / PATH
        let resolved = resolve_exe_path(trimmed)?;
        let cmd = format!("\"{resolved}\" \"%1\"");
        (resolved, cmd, false)
    };

    if is_blocked_open_with_exe(&exe_path) {
        return None;
    }

    let norm_key = normalize_exe_key(&exe_path);
    let stem = Path::new(&exe_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("app")
        .to_ascii_lowercase();
    let id = format!("{stem}_{:08x}", fnv1a_32(norm_key.as_bytes()));
    let name = resolve_app_display_name(&exe_path, None);
    let icon_key = resolve_app_icon_key(&exe_path, None);

    Some(AppCandidate {
        app: OpenWithApp {
            id,
            name,
            exe_path,
            command,
            icon_key,
            is_recommended,
        },
        norm_key,
        priority,
        has_rich_command,
        discovery_order,
    })
}

fn push_candidate_dedup(
    map: &mut HashMap<String, AppCandidate>,
    cand: AppCandidate,
) {
    match map.get_mut(&cand.norm_key) {
        Some(existing) => {
            existing.app.is_recommended |= cand.app.is_recommended;
            if cand.priority < existing.priority {
                existing.priority = cand.priority;
                existing.discovery_order = cand.discovery_order;
                if cand.has_rich_command || !existing.has_rich_command {
                    existing.app.command = cand.app.command;
                    existing.has_rich_command = cand.has_rich_command;
                }
                if is_usable_app_display_name(&cand.app.name) {
                    existing.app.name = cand.app.name;
                }
            } else if !existing.has_rich_command && cand.has_rich_command {
                existing.app.command = cand.app.command;
                existing.has_rich_command = true;
            }
        }
        None => {
            map.insert(cand.norm_key.clone(), cand);
        }
    }
}

struct OpenWithCollector {
    found: HashMap<String, AppCandidate>,
    seq: usize,
    seen_progids: HashSet<String>,
    seen_exes: HashSet<String>,
}

impl OpenWithCollector {
    fn new() -> Self {
        Self {
            found: HashMap::new(),
            seq: 0,
            seen_progids: HashSet::new(),
            seen_exes: HashSet::new(),
        }
    }

    fn push(&mut self, cand: AppCandidate) {
        push_candidate_dedup(&mut self.found, cand);
    }

    fn add_progid(&mut self, pid: &str, priority: u8, rec: bool) {
        let p = pid.trim();
        if p.is_empty() || !self.seen_progids.insert(p.to_ascii_lowercase()) {
            return;
        }
        self.seq += 1;
        if let Some(c) = resolve_progid_candidate(p, priority, rec, self.seq) {
            self.push(c);
        }
    }

    fn add_exe(&mut self, exe: &str, priority: u8, rec: bool) {
        let e = exe.trim().trim_matches('"').trim();
        if e.is_empty() || !self.seen_exes.insert(e.to_ascii_lowercase()) {
            return;
        }
        self.seq += 1;
        if let Some(c) = resolve_exe_list_candidate(e, priority, rec, self.seq) {
            self.push(c);
        }
    }
}

/// Queries real Windows Registry handlers registered for `file_path`'s extension:
/// `HKCU\...\FileExts\.ext\{UserChoiceLatest,UserChoice,OpenWithProgids,OpenWithList}`,
/// `HKCR\.ext\{default,OpenWithProgids,OpenWithList}`, `HKCR\SystemFileAssociations`,
/// `HKCR\<ProgID>\shell\open\command`, `HKCR\Applications\<exe>`, and `App Paths`.
pub fn list_open_with_apps(file_path: &str) -> Result<Vec<OpenWithApp>, String> {
    let trimmed = file_path.trim();
    if trimmed.is_empty() {
        return Err("Не указан путь к файлу".into());
    }
    let Some(ext) = extract_extension_with_dot(trimmed) else {
        return Ok(Vec::new());
    };

    let mut col = OpenWithCollector::new();
    let file_exts_base =
        format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{ext}");

    // 1. UserChoiceLatest (Win11 24H2+) & UserChoice (highest priority default)
    if let Some(pid) = read_reg_sz(
        HKEY_CURRENT_USER,
        &format!(r"{file_exts_base}\UserChoiceLatest\ProgId"),
        Some("ProgId"),
    ) {
        col.add_progid(&pid, 0, true);
    }
    if let Some(pid) = read_reg_sz(
        HKEY_CURRENT_USER,
        &format!(r"{file_exts_base}\UserChoice"),
        Some("ProgId"),
    ) {
        col.add_progid(&pid, 0, true);
    }

    // 2. HKCR\.ext default ProgID
    if let Some(pid) = read_reg_sz(HKEY_CLASSES_ROOT, &ext, None) {
        col.add_progid(&pid, 1, true);
    }

    // 3. HKCU & HKCR OpenWithProgids
    for pid in enum_reg_value_names(
        HKEY_CURRENT_USER,
        &format!(r"{file_exts_base}\OpenWithProgids"),
    ) {
        col.add_progid(&pid, 2, true);
    }
    for pid in enum_reg_value_names(HKEY_CLASSES_ROOT, &format!(r"{ext}\OpenWithProgids")) {
        col.add_progid(&pid, 2, true);
    }

    // 4. HKCU FileExts\.ext\OpenWithList in MRUList order
    let owl_key = format!(r"{file_exts_base}\OpenWithList");
    let owl_vals = enum_reg_sz_values(HKEY_CURRENT_USER, &owl_key);
    if !owl_vals.is_empty() {
        let mut by_letter: HashMap<String, String> = HashMap::new();
        let mut mru = String::new();
        for (k, v) in owl_vals {
            if k.eq_ignore_ascii_case("MRUList") {
                mru = v;
            } else {
                by_letter.insert(k.to_ascii_lowercase(), v);
            }
        }
        let mut used_letters = HashSet::new();
        for ch in mru.chars() {
            let key = ch.to_ascii_lowercase().to_string();
            if let Some(exe) = by_letter.get(&key) {
                used_letters.insert(key);
                col.add_exe(exe, 3, true);
            }
        }
        let mut leftover: Vec<(String, String)> = by_letter
            .into_iter()
            .filter(|(k, _)| !used_letters.contains(k))
            .collect();
        leftover.sort_by(|a, b| a.0.cmp(&b.0));
        for (_, exe) in leftover {
            col.add_exe(&exe, 3, true);
        }
    }

    // 5. HKCR\.ext\OpenWithList (subkeys and string values)
    let hkcr_owl = format!(r"{ext}\OpenWithList");
    for sub in enum_reg_subkeys(HKEY_CLASSES_ROOT, &hkcr_owl) {
        col.add_exe(&sub, 4, true);
    }
    for (k, v) in enum_reg_sz_values(HKEY_CLASSES_ROOT, &hkcr_owl) {
        if !k.eq_ignore_ascii_case("MRUList") {
            col.add_exe(&v, 4, true);
        }
    }

    // 6. SystemFileAssociations (.ext and PerceivedType like "text" / "image" / "video" / "audio")
    let mut sfa_keys = vec![ext.clone()];
    if let Some(perceived) = read_reg_sz(HKEY_CLASSES_ROOT, &ext, Some("PerceivedType")) {
        let p = perceived.trim().to_ascii_lowercase();
        if !p.is_empty() && !sfa_keys.contains(&p) {
            sfa_keys.push(p);
        }
    }
    for sfa in sfa_keys {
        for pid in enum_reg_value_names(
            HKEY_CLASSES_ROOT,
            &format!(r"SystemFileAssociations\{sfa}\OpenWithProgids"),
        ) {
            col.add_progid(&pid, 5, false);
        }
        let sfa_owl = format!(r"SystemFileAssociations\{sfa}\OpenWithList");
        for sub in enum_reg_subkeys(HKEY_CLASSES_ROOT, &sfa_owl) {
            col.add_exe(&sub, 5, false);
        }
        for (k, v) in enum_reg_sz_values(HKEY_CLASSES_ROOT, &sfa_owl) {
            if !k.eq_ignore_ascii_case("MRUList") {
                col.add_exe(&v, 5, false);
            }
        }
        // Check direct SystemFileAssociations\<type>\shell\open\command (e.g. text -> notepad.exe)
        if let Some(sfa_cmd) = read_reg_sz(
            HKEY_CLASSES_ROOT,
            &format!(r"SystemFileAssociations\{sfa}\shell\open\command"),
            None,
        ) && let Some(parsed) = split_shell_command(&sfa_cmd)
            && let Some(exe_path) = resolve_exe_path(&parsed.exe_token)
            && !is_blocked_open_with_exe(&exe_path)
        {
            col.seq += 1;
            let norm_key = normalize_exe_key(&exe_path);
            let stem = Path::new(&exe_path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("app")
                .to_ascii_lowercase();
            let id = format!("{stem}_{:08x}", fnv1a_32(norm_key.as_bytes()));
            let name = resolve_app_display_name(&exe_path, None);
            let icon_key = resolve_app_icon_key(&exe_path, None);
            let order = col.seq;
            col.push(AppCandidate {
                app: OpenWithApp {
                    id,
                    name,
                    exe_path,
                    command: expand_env_vars(sfa_cmd.trim()),
                    icon_key,
                    is_recommended: false,
                },
                norm_key,
                priority: 5,
                has_rich_command: false,
                discovery_order: order,
            });
        }
    }

    let mut list: Vec<AppCandidate> = col.found.into_values().collect();
    // Sort: Default (priority 0/1) first -> other recommended alphabetically -> non-recommended alphabetically
    list.sort_by(|a, b| {
        let a_default_tier = if a.priority <= 1 { a.priority } else { 2 };
        let b_default_tier = if b.priority <= 1 { b.priority } else { 2 };
        a_default_tier
            .cmp(&b_default_tier)
            .then_with(|| b.app.is_recommended.cmp(&a.app.is_recommended))
            .then_with(|| a.app.name.to_lowercase().cmp(&b.app.name.to_lowercase()))
            .then_with(|| a.discovery_order.cmp(&b.discovery_order))
    });

    Ok(list.into_iter().map(|c| c.app).collect())
}

// ---------- Shell Command Expansion & Launch ----------

fn escape_inner_win_arg(arg: &str) -> String {
    // Double any trailing backslashes so a closing `"` is not escaped by CommandLineToArgvW.
    let trailing_bs = arg.chars().rev().take_while(|&c| c == '\\').count();
    if trailing_bs == 0 {
        arg.to_string()
    } else {
        let mut out = String::with_capacity(arg.len() + trailing_bs);
        out.push_str(arg);
        for _ in 0..trailing_bs {
            out.push('\\');
        }
        out
    }
}

fn quote_win_arg(arg: &str) -> String {
    format!("\"{}\"", escape_inner_win_arg(arg))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ExpandedLaunch {
    exe: String,
    raw_args: String,
}

/// Expands Windows shell placeholders (`%1`, `"%1"`, `%L`, `"%L"`, `%~1`, `%V`, `%D`, `%*`, `%2..%9`)
/// in `command`, respecting Chromium `--single-argument %1` and proper Windows quoting.
fn expand_shell_command_template(
    file_path: &str,
    exe_path: &str,
    command: &str,
) -> Result<ExpandedLaunch, String> {
    let target = file_path.trim();
    if target.is_empty() || target.contains('\0') || target.contains('"') {
        return Err("Некорректный путь к целевому файлу".into());
    }

    let parent_dir = Path::new(target)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| target.to_string());

    let cmd_trimmed = command.trim();
    if cmd_trimmed.is_empty() {
        let exe_clean = expand_env_vars(exe_path.trim()).trim_matches('"').to_string();
        if exe_clean.is_empty() {
            return Err("Не указан путь к приложению или команда запуска".into());
        }
        return Ok(ExpandedLaunch {
            exe: exe_clean,
            raw_args: quote_win_arg(target),
        });
    }

    let parsed = split_shell_command(cmd_trimmed)
        .ok_or_else(|| "Не удалось разобрать команду запуска приложения".to_string())?;
    let exe_clean = if !exe_path.trim().is_empty() {
        expand_env_vars(exe_path.trim()).trim_matches('"').to_string()
    } else {
        parsed.exe_token
    };

    let tmpl = parsed.args_template;
    if tmpl.is_empty() {
        return Ok(ExpandedLaunch {
            exe: exe_clean,
            raw_args: quote_win_arg(target),
        });
    }

    let mut out = String::with_capacity(tmpl.len() + target.len() + 16);
    let mut in_quotes = false;
    let mut substituted_target = false;
    let bytes = tmpl.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            in_quotes = !in_quotes;
            out.push('"');
            i += 1;
            continue;
        }
        if b == b'%' && i + 1 < bytes.len() {
            let next = bytes[i + 1];
            // Handle %~1 / %~L
            if next == b'~' && i + 2 < bytes.len() && matches!(bytes[i + 2], b'1' | b'L' | b'l') {
                substituted_target = true;
                if in_quotes {
                    out.push_str(&escape_inner_win_arg(target));
                } else {
                    out.push_str(&quote_win_arg(target));
                }
                i += 3;
                continue;
            }
            match next {
                b'1' | b'L' | b'l' | b'V' | b'v' => {
                    substituted_target = true;
                    if in_quotes {
                        out.push_str(&escape_inner_win_arg(target));
                    } else {
                        // Chromium/Edge `--single-argument %1` expects the unquoted verbatim tail!
                        let preceded_by_single_arg = out
                            .trim_end()
                            .to_ascii_lowercase()
                            .ends_with("--single-argument");
                        if preceded_by_single_arg {
                            out.push_str(target);
                        } else {
                            out.push_str(&quote_win_arg(target));
                        }
                    }
                    i += 2;
                    continue;
                }
                b'D' | b'd' | b'W' | b'w' => {
                    if in_quotes {
                        out.push_str(&escape_inner_win_arg(&parent_dir));
                    } else {
                        out.push_str(&quote_win_arg(&parent_dir));
                    }
                    i += 2;
                    continue;
                }
                b'*' | b'2'..=b'9' => {
                    // Drop unused multi-arg placeholders (`%*`, `%2`..`%9`)
                    i += 2;
                    continue;
                }
                b'%' => {
                    out.push('%');
                    i += 2;
                    continue;
                }
                _ => {}
            }
        }
        let ch = tmpl[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    let mut raw_args = out.trim().to_string();
    if !substituted_target {
        if !raw_args.is_empty() {
            raw_args.push(' ');
        }
        raw_args.push_str(&quote_win_arg(target));
    }

    Ok(ExpandedLaunch {
        exe: exe_clean,
        raw_args,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PeSubsystem {
    Gui,
    Console,
    Unknown,
}

fn detect_pe_subsystem(exe_path: &Path) -> PeSubsystem {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(exe_path) else {
        return PeSubsystem::Unknown;
    };
    let mut dos = [0u8; 64];
    if f.read_exact(&mut dos).is_err() || &dos[0..2] != b"MZ" {
        return PeSubsystem::Unknown;
    }
    let pe_off = u32::from_le_bytes([dos[60], dos[61], dos[62], dos[63]]) as u64;
    if pe_off > 64 * 1024 * 1024 || f.seek(SeekFrom::Start(pe_off)).is_err() {
        return PeSubsystem::Unknown;
    }
    let mut hdr = [0u8; 96];
    if f.read_exact(&mut hdr).is_err() || &hdr[0..4] != b"PE\0\0" {
        return PeSubsystem::Unknown;
    }
    let magic = u16::from_le_bytes([hdr[24], hdr[25]]);
    if magic != 0x010B && magic != 0x020B {
        return PeSubsystem::Unknown;
    }
    // OptionalHeader.Subsystem sits at offset 68 inside both PE32 and PE32+ OptionalHeaders.
    let subsystem = u16::from_le_bytes([hdr[24 + 68], hdr[24 + 69]]);
    match subsystem {
        2 => PeSubsystem::Gui,
        3 => PeSubsystem::Console,
        _ => PeSubsystem::Unknown,
    }
}

/// Launches `file_path` using an Open With `exe_path` and/or registry `command` template.
/// Expands `%1`/`%L`/`%*`/`"%1"`, sets working directory to the file's parent folder,
/// detaches GUI apps with zero black console flash, and falls back to UAC ShellExecute if required.
pub fn launch_open_with_app(
    file_path: &str,
    exe_path: &str,
    command: &str,
) -> Result<(), String> {
    let target = file_path.trim();
    if target.is_empty() || !Path::new(target).exists() {
        return Err("Целевой файл или папка не найдены".into());
    }

    let expanded = expand_shell_command_template(target, exe_path, command)?;
    let resolved_exe = resolve_exe_path(&expanded.exe)
        .ok_or_else(|| format!("Приложение не найдено: {}", expanded.exe))?;
    let exe_p = Path::new(&resolved_exe);

    let working_dir = {
        let tp = Path::new(target);
        if tp.is_dir() {
            tp.to_path_buf()
        } else {
            tp.parent()
                .filter(|d| d.is_dir())
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from(r"C:\"))
        }
    };

    let ext_low = exe_p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let mut cmd = Command::new(exe_p);
    cmd.current_dir(&working_dir);
    if !expanded.raw_args.is_empty() {
        cmd.raw_arg(&expanded.raw_args);
    }

    match ext_low.as_str() {
        "cmd" | "bat" => {
            cmd.creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
        }
        _ => match detect_pe_subsystem(exe_p) {
            PeSubsystem::Console => {
                // Console interpreters like py.exe / python.exe get their own interactive console.
                cmd.creation_flags(CREATE_NEW_CONSOLE);
            }
            PeSubsystem::Gui | PeSubsystem::Unknown => {
                // GUI apps launch completely detached without spawning or flashing a console window.
                cmd.creation_flags(DETACHED_PROCESS)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
            }
        },
    }

    match cmd.spawn() {
        Ok(_) => Ok(()),
        Err(e) if e.raw_os_error() == Some(ERROR_ELEVATION_REQUIRED) => {
            // Manifest requires elevation: hand off cleanly to ShellExecuteW so UAC can prompt.
            shell_execute_verb(
                std::ptr::null_mut(),
                Some("open"),
                &resolved_exe,
                if expanded.raw_args.is_empty() {
                    None
                } else {
                    Some(expanded.raw_args.as_str())
                },
                Some(&working_dir.to_string_lossy()),
            )
        }
        Err(e) => Err(format!("Не удалось запустить приложение: {e}")),
    }
}

/// Opens the native Windows "Open With" system picker (`SHOpenWithDialog` with
/// `OAIF_ALLOW_REGISTRATION | OAIF_EXEC`) on an STA background thread, with automatic
/// fallback to `rundll32.exe shell32.dll,OpenAs_RunDLL`.
pub fn open_with_system_dialog(hwnd: isize, file_path: &str) -> Result<(), String> {
    let trimmed = file_path.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err("Не указан путь к файлу".into());
    }
    if !Path::new(trimmed).exists() {
        return Err("Файл не найден".into());
    }

    let path_owned = trimmed.to_string();
    let owner_raw = hwnd;
    unsafe {
        AllowSetForegroundWindow(ASFW_ANY);
    }

    std::thread::Builder::new()
        .name("rika-open-with".into())
        .spawn(move || {
            let _com = ComGuard::init_sta();
            let file_w = to_wide_null(&path_owned);
            let info = OpenAsInfo {
                pcsz_file: file_w.as_ptr(),
                pcsz_class: std::ptr::null(),
                oaif_in_flags: OAIF_ALLOW_REGISTRATION | OAIF_EXEC,
            };
            let owner = valid_hwnd_or_null(owner_raw);
            let hr = unsafe { SHOpenWithDialog(owner, &info) };
            // Fallback to rundll32 only on genuine failure (never when the user clicked Cancel).
            if hr < 0 && hr != HRESULT_ERROR_CANCELLED {
                let rundll = find_system_or_path_exe("rundll32.exe", &[])
                    .unwrap_or_else(|| PathBuf::from("rundll32.exe"));
                let mut cmd = Command::new(rundll);
                if path_owned.contains('"') {
                    cmd.arg("shell32.dll,OpenAs_RunDLL").arg(&path_owned);
                } else {
                    cmd.raw_arg(format!("shell32.dll,OpenAs_RunDLL {path_owned}"));
                }
                let _ = cmd.spawn();
            }
        })
        .map_err(|e| format!("Не удалось открыть окно выбора программы: {e}"))?;

    Ok(())
}

// ---------- App Icon Extraction (32x32 RGBA PNG + In-Memory Cache) ----------

static APP_ICON_CACHE: OnceLock<Mutex<HashMap<String, Vec<u8>>>> = OnceLock::new();

fn icon_cache() -> &'static Mutex<HashMap<String, Vec<u8>>> {
    APP_ICON_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn parse_icon_location(raw: &str) -> Option<(String, i32)> {
    let expanded = expand_env_vars(raw);
    let trimmed = expanded.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }
    let (path_part, index) = if let Some(comma_pos) = trimmed.rfind(',') {
        let after = trimmed[comma_pos + 1..].trim();
        if let Ok(idx) = after.parse::<i32>() {
            (trimmed[..comma_pos].trim(), idx)
        } else {
            (trimmed, 0)
        }
    } else {
        (trimmed, 0)
    };
    let clean_path = path_part.trim_matches('"').trim();
    if clean_path.is_empty() {
        return None;
    }
    Some((clean_path.to_string(), index))
}

fn is_allowed_icon_ext(path: &str) -> bool {
    let Some(ext) = Path::new(path).extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "exe" | "dll" | "ico" | "icl" | "cpl" | "ocx" | "msc" | "scr" | "lnk"
    )
}

/// Validates whether an icon source string points to a safe local executable/DLL/ICO
/// (rejecting UNC paths to prevent SMB/NTLM leaks over custom protocol URLs).
pub fn is_safe_icon_source(icon_source: &str) -> bool {
    let Some((raw_path, _)) = parse_icon_location(icon_source) else {
        return false;
    };
    let resolved = if Path::new(&raw_path).is_file() {
        normalize_exe_path(&raw_path)
    } else if let Some(r) = resolve_exe_path(&raw_path) {
        r
    } else {
        return false;
    };
    is_local_drive_path(&resolved) && is_allowed_icon_ext(&resolved)
}

fn extract_hicon(file_path: &str, index: i32) -> Option<IconGuard> {
    let path_w = to_wide_null(file_path);

    // 1. Direct ExtractIconExW (handles .exe/.dll/.ico with index or negative resource ID)
    let mut large_icon: HICON = std::ptr::null_mut();
    let count = unsafe {
        ExtractIconExW(
            path_w.as_ptr(),
            index,
            &mut large_icon,
            std::ptr::null_mut(),
            1,
        )
    };
    if count > 0 && !large_icon.is_null() {
        return Some(IconGuard(large_icon));
    }

    // 2. Direct LoadImageW for standalone `.ico` files at 32x32
    if index == 0
        && Path::new(file_path)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("ico"))
    {
        let h = unsafe {
            LoadImageW(
                std::ptr::null_mut(),
                path_w.as_ptr(),
                IMAGE_ICON,
                ICON_TARGET_SIZE as i32,
                ICON_TARGET_SIZE as i32,
                LR_LOADFROMFILE,
            )
        };
        if !h.is_null() {
            return Some(IconGuard(h as HICON));
        }
    }

    // 3. Fallback: SHGetFileInfoW (SHGFI_ICON | SHGFI_LARGEICON)
    let _com = ComGuard::init_sta();
    let mut shfi: SHFILEINFOW = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        SHGetFileInfoW(
            path_w.as_ptr(),
            0,
            &mut shfi,
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        )
    };
    if ok != 0 && !shfi.hIcon.is_null() {
        return Some(IconGuard(shfi.hIcon));
    }

    None
}

fn resample_rgba_premultiplied(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> Vec<u8> {
    if src_w == dst_w && src_h == dst_h {
        return src.to_vec();
    }
    let mut dst = vec![0u8; (dst_w * dst_h * 4) as usize];
    let scale_x = src_w as f32 / dst_w as f32;
    let scale_y = src_h as f32 / dst_h as f32;

    for dy in 0..dst_h {
        let sy_f = ((dy as f32 + 0.5) * scale_y - 0.5).clamp(0.0, (src_h - 1) as f32);
        let y0 = sy_f.floor() as u32;
        let y1 = (y0 + 1).min(src_h - 1);
        let fy = sy_f - y0 as f32;

        for dx in 0..dst_w {
            let sx_f = ((dx as f32 + 0.5) * scale_x - 0.5).clamp(0.0, (src_w - 1) as f32);
            let x0 = sx_f.floor() as u32;
            let x1 = (x0 + 1).min(src_w - 1);
            let fx = sx_f - x0 as f32;

            let coords = [
                (x0, y0, (1.0 - fx) * (1.0 - fy)),
                (x1, y0, fx * (1.0 - fy)),
                (x0, y1, (1.0 - fx) * fy),
                (x1, y1, fx * fy),
            ];

            let (mut pr, mut pg, mut pb, mut pa) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for (sx, sy, w) in coords {
                let idx = ((sy * src_w + sx) * 4) as usize;
                let a = src[idx + 3] as f32 / 255.0;
                pr += (src[idx] as f32) * a * w;
                pg += (src[idx + 1] as f32) * a * w;
                pb += (src[idx + 2] as f32) * a * w;
                pa += a * w;
            }

            let out_idx = ((dy * dst_w + dx) * 4) as usize;
            if pa > 1e-4 {
                dst[out_idx] = (pr / pa).round().clamp(0.0, 255.0) as u8;
                dst[out_idx + 1] = (pg / pa).round().clamp(0.0, 255.0) as u8;
                dst[out_idx + 2] = (pb / pa).round().clamp(0.0, 255.0) as u8;
                dst[out_idx + 3] = (pa * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    dst
}

fn hicon_to_rgba_32x32(hicon: HICON) -> Option<Vec<u8>> {
    hicon_to_rgba_sized(hicon, ICON_TARGET_SIZE)
}

fn hicon_to_rgba_sized(hicon: HICON, target_size: u32) -> Option<Vec<u8>> {
    let mut info: ICONINFO = unsafe { std::mem::zeroed() };
    if unsafe { GetIconInfo(hicon, &mut info) } == 0 {
        return None;
    }
    let _color_guard = GdiObjectGuard(info.hbmColor as HGDIOBJ);
    let _mask_guard = GdiObjectGuard(info.hbmMask as HGDIOBJ);

    let has_color = !info.hbmColor.is_null();
    let measure_bm = if has_color {
        info.hbmColor
    } else {
        info.hbmMask
    };
    if measure_bm.is_null() {
        return None;
    }

    let mut bm: BITMAP = unsafe { std::mem::zeroed() };
    let got = unsafe {
        GetObjectW(
            measure_bm as HGDIOBJ,
            std::mem::size_of::<BITMAP>() as i32,
            &mut bm as *mut BITMAP as *mut c_void,
        )
    };
    if got == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
        return None;
    }

    let w = bm.bmWidth as u32;
    let h = if has_color {
        bm.bmHeight as u32
    } else {
        (bm.bmHeight as u32) / 2
    };
    if w == 0 || h == 0 || w > 512 || h > 512 {
        return None;
    }

    let screen_dc = ScreenDcGuard(unsafe { GetDC(std::ptr::null_mut()) });
    let mem_dc = CompatDcGuard(unsafe { CreateCompatibleDC(screen_dc.0) });
    if mem_dc.0.is_null() {
        return None;
    }

    let make_bmi = |bw: i32, bh: i32| BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: bw,
            biHeight: -bh, // Top-down scanlines
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [unsafe { std::mem::zeroed() }; 1],
    };

    let pixel_count = (w * h) as usize;
    let mut rgba = vec![0u8; pixel_count * 4];

    if has_color {
        let mut color_bgra = vec![0u8; pixel_count * 4];
        let mut bmi = make_bmi(w as i32, h as i32);
        let lines = unsafe {
            GetDIBits(
                mem_dc.0,
                info.hbmColor,
                0,
                h,
                color_bgra.as_mut_ptr() as *mut c_void,
                &mut bmi,
                DIB_RGB_COLORS,
            )
        };
        if lines == 0 {
            return None;
        }

        let has_alpha = color_bgra.chunks_exact(4).any(|px| px[3] != 0);
        if has_alpha {
            for (dst, src) in rgba.chunks_exact_mut(4).zip(color_bgra.chunks_exact(4)) {
                dst[0] = src[2];
                dst[1] = src[1];
                dst[2] = src[0];
                dst[3] = src[3];
            }
        } else {
            // Legacy icon with 0 alpha channel: reconstruct transparency from the AND mask bitmap.
            let mut mask_bgra = vec![0u8; pixel_count * 4];
            let has_mask = if !info.hbmMask.is_null() {
                let mut mask_bmi = make_bmi(w as i32, h as i32);
                unsafe {
                    GetDIBits(
                        mem_dc.0,
                        info.hbmMask,
                        0,
                        h,
                        mask_bgra.as_mut_ptr() as *mut c_void,
                        &mut mask_bmi,
                        DIB_RGB_COLORS,
                    ) != 0
                }
            } else {
                false
            };

            for i in 0..pixel_count {
                let b = color_bgra[i * 4];
                let g = color_bgra[i * 4 + 1];
                let r = color_bgra[i * 4 + 2];
                // In Windows icon AND mask: 0x00 = opaque, 0xFF = transparent.
                let is_transparent = has_mask && mask_bgra[i * 4] != 0;
                if is_transparent {
                    rgba[i * 4..i * 4 + 4].copy_from_slice(&[0, 0, 0, 0]);
                } else {
                    rgba[i * 4] = r;
                    rgba[i * 4 + 1] = g;
                    rgba[i * 4 + 2] = b;
                    rgba[i * 4 + 3] = 255;
                }
            }
        }
    } else {
        // Pure monochrome icon: hbmMask holds top half = AND mask, bottom half = XOR mask.
        let mut double_mask = vec![0u8; pixel_count * 2 * 4];
        let mut mask_bmi = make_bmi(w as i32, (h * 2) as i32);
        let lines = unsafe {
            GetDIBits(
                mem_dc.0,
                info.hbmMask,
                0,
                h * 2,
                double_mask.as_mut_ptr() as *mut c_void,
                &mut mask_bmi,
                DIB_RGB_COLORS,
            )
        };
        if lines == 0 {
            return None;
        }
        let xor_offset = pixel_count * 4;
        for i in 0..pixel_count {
            let and_bit = double_mask[i * 4] != 0;
            let xor_bit = double_mask[xor_offset + i * 4] != 0;
            let px = match (and_bit, xor_bit) {
                (false, false) => [0, 0, 0, 255],
                (false, true) => [255, 255, 255, 255],
                (true, false) => [0, 0, 0, 0],
                (true, true) => [255, 255, 255, 255],
            };
            rgba[i * 4..i * 4 + 4].copy_from_slice(&px);
        }
    }

    Some(resample_rgba_premultiplied(
        &rgba,
        w,
        h,
        target_size,
        target_size,
    ))
}

fn encode_rgba_png(rgba: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(2048);
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
    }
    Some(out)
}

/// Extracts a crisp 32x32 RGBA PNG icon from an `.exe`, `.dll`, `.ico`, or `path,index`
/// icon location, backed by a thread-safe in-memory cache.
pub fn get_app_icon_png(icon_source: &str) -> Option<Vec<u8>> {
    let (raw_path, index) = parse_icon_location(icon_source)?;
    let resolved = if Path::new(&raw_path).is_file() {
        normalize_exe_path(&raw_path)
    } else {
        resolve_exe_path(&raw_path)?
    };
    if !is_local_drive_path(&resolved) || !is_allowed_icon_ext(&resolved) {
        return None;
    }

    let cache_key = format!("{}|{index}", resolved.to_lowercase());
    if let Ok(guard) = icon_cache().lock()
        && let Some(cached) = guard.get(&cache_key)
    {
        return Some(cached.clone());
    }

    let icon_guard = extract_hicon(&resolved, index)?;
    let rgba = hicon_to_rgba_32x32(icon_guard.0)?;
    let png_bytes = encode_rgba_png(&rgba, ICON_TARGET_SIZE, ICON_TARGET_SIZE)?;

    if let Ok(mut guard) = icon_cache().lock() {
        if guard.len() >= MAX_ICON_CACHE_ENTRIES {
            guard.clear();
        }
        guard.insert(cache_key, png_bytes.clone());
    }

    Some(png_bytes)
}

// ---------- Per-File Embedded Icon Extraction (.exe/.scr/.ico/.lnk/.url) ----------

static FILE_ICON_CACHE: OnceLock<Mutex<HashMap<String, Option<Vec<u8>>>>> = OnceLock::new();

fn file_icon_cache() -> &'static Mutex<HashMap<String, Option<Vec<u8>>>> {
    FILE_ICON_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

const CLSID_SHELL_LINK: GUID = GUID {
    data1: 0x0002_1401,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

const IID_ISHELL_LINK_W: GUID = GUID {
    data1: 0x0002_14F9,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

const IID_IPERSIST_FILE: GUID = GUID {
    data1: 0x0000_010B,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

#[repr(C)]
struct ComObject {
    vtable: *const *const c_void,
}

struct ComReleaseGuard(*mut ComObject);

impl Drop for ComReleaseGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let release: unsafe extern "system" fn(*mut ComObject) -> u32 =
                    std::mem::transmute(*(*self.0).vtable.add(2));
                release(self.0);
            }
        }
    }
}

/// Validates whether `file_path` is a safe local file that can carry its own embedded icon.
/// Strictly blocks UNC paths (prevents SMB/NTLM leaks over `/file-icon` URLs).
pub fn is_safe_embedded_icon_file(file_path: &str) -> bool {
    let trimmed = file_path.trim().trim_matches('"').trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return false;
    }
    if !is_local_drive_path(trimmed) {
        return false;
    }
    let Some(ext) = Path::new(trimmed).extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "exe" | "scr" | "ico" | "lnk" | "url"
    )
}

fn pe_has_embedded_icons(file_path: &str) -> bool {
    let path_w = to_wide_null(file_path);
    let count = unsafe {
        ExtractIconExW(
            path_w.as_ptr(),
            -1,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        )
    };
    count > 0 && count != u32::MAX
}

fn extract_embedded_hicon_at_size(
    file_path: &str,
    index: i32,
    target_size: u32,
) -> Option<IconGuard> {
    let path_w = to_wide_null(file_path);
    let ext_lc = Path::new(file_path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if ext_lc == "ico" && index == 0 {
        let h = unsafe {
            LoadImageW(
                std::ptr::null_mut(),
                path_w.as_ptr(),
                IMAGE_ICON,
                target_size as i32,
                target_size as i32,
                LR_LOADFROMFILE,
            )
        };
        if !h.is_null() {
            return Some(IconGuard(h as HICON));
        }
    }

    // For PE containers (.exe/.scr/.dll/.icl/.ocx/.cpl), ensure an icon resource actually exists
    // so icon-less console tools fall back cleanly to Rika's M3E vector icons instead of a blank box.
    if ext_lc != "ico" && !pe_has_embedded_icons(file_path) {
        return None;
    }

    let mut hicon: HICON = std::ptr::null_mut();
    let mut icon_id: u32 = 0;
    let extracted = unsafe {
        PrivateExtractIconsW(
            path_w.as_ptr(),
            index,
            target_size as i32,
            target_size as i32,
            &mut hicon,
            &mut icon_id,
            1,
            0,
        )
    };
    if extracted > 0 && extracted != u32::MAX && !hicon.is_null() {
        return Some(IconGuard(hicon));
    }

    let mut large_icon: HICON = std::ptr::null_mut();
    let count = unsafe {
        ExtractIconExW(
            path_w.as_ptr(),
            index,
            &mut large_icon,
            std::ptr::null_mut(),
            1,
        )
    };
    if count > 0 && count != u32::MAX && !large_icon.is_null() {
        return Some(IconGuard(large_icon));
    }

    None
}

fn parse_url_shortcut_icon(file_path: &str) -> Option<(String, i32)> {
    let meta = std::fs::metadata(file_path).ok()?;
    if meta.len() > 64 * 1024 {
        return None;
    }
    let bytes = std::fs::read(file_path).ok()?;
    let text = if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE {
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else {
        String::from_utf8_lossy(&bytes).into_owned()
    };

    let mut icon_file: Option<String> = None;
    let mut icon_index: i32 = 0;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim();
            let val = v.trim().trim_matches('"').trim();
            if key.eq_ignore_ascii_case("IconFile") && !val.is_empty() {
                icon_file = Some(expand_env_vars(val));
            } else if key.eq_ignore_ascii_case("IconIndex")
                && let Ok(idx) = val.parse::<i32>()
            {
                icon_index = idx;
            }
        }
    }

    let path = icon_file?;
    if !is_local_drive_path(&path) || !Path::new(&path).is_file() {
        return None;
    }
    Some((path, icon_index))
}

fn resolve_lnk_icon_source(lnk_path: &str) -> Option<(String, i32)> {
    let _com = ComGuard::init_sta();
    unsafe {
        let mut sl_ptr: *mut c_void = std::ptr::null_mut();
        let hr = CoCreateInstance(
            &CLSID_SHELL_LINK,
            std::ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_ISHELL_LINK_W,
            &mut sl_ptr,
        );
        if hr != S_OK || sl_ptr.is_null() {
            return None;
        }
        let sl = ComReleaseGuard(sl_ptr as *mut ComObject);

        let qi: unsafe extern "system" fn(*mut ComObject, *const GUID, *mut *mut c_void) -> i32 =
            std::mem::transmute(*(*sl.0).vtable.add(0));
        let mut pf_ptr: *mut c_void = std::ptr::null_mut();
        if qi(sl.0, &IID_IPERSIST_FILE, &mut pf_ptr) != S_OK || pf_ptr.is_null() {
            return None;
        }
        let pf = ComReleaseGuard(pf_ptr as *mut ComObject);

        let load: unsafe extern "system" fn(*mut ComObject, *const u16, u32) -> i32 =
            std::mem::transmute(*(*pf.0).vtable.add(5));
        let lnk_w = to_wide_null(lnk_path);
        if load(pf.0, lnk_w.as_ptr(), 0 /* STGM_READ */) != S_OK {
            return None;
        }

        // 1. Explicit custom icon location set on the shortcut
        let get_icon_loc: unsafe extern "system" fn(
            *mut ComObject,
            *mut u16,
            i32,
            *mut i32,
        ) -> i32 = std::mem::transmute(*(*sl.0).vtable.add(16));
        let mut icon_buf = vec![0u16; 1024];
        let mut icon_idx: i32 = 0;
        if get_icon_loc(sl.0, icon_buf.as_mut_ptr(), icon_buf.len() as i32, &mut icon_idx) == S_OK
        {
            let raw_loc = wide_slice_to_string(&icon_buf);
            let expanded = expand_env_vars(&raw_loc);
            let clean = expanded.trim().trim_matches('"').trim();
            if !clean.is_empty() && is_local_drive_path(clean) && Path::new(clean).is_file() {
                let lc = clean.to_ascii_lowercase();
                // Skip generic blank shell32/imageres fallback icon index 0 so plain shortcuts keep M3E styling
                let is_generic_shell =
                    (lc.ends_with(r"\shell32.dll") || lc.ends_with(r"\imageres.dll"))
                        && icon_idx == 0;
                if !is_generic_shell && is_allowed_icon_ext(clean) {
                    return Some((clean.to_string(), icon_idx));
                }
            }
        }

        // 2. Fallback to shortcut target executable's own embedded icon
        let get_path: unsafe extern "system" fn(
            *mut ComObject,
            *mut u16,
            i32,
            *mut c_void,
            u32,
        ) -> i32 = std::mem::transmute(*(*sl.0).vtable.add(3));
        let mut target_buf = vec![0u16; 1024];
        if get_path(
            sl.0,
            target_buf.as_mut_ptr(),
            target_buf.len() as i32,
            std::ptr::null_mut(),
            0,
        ) == S_OK
        {
            let raw_target = wide_slice_to_string(&target_buf);
            let clean = raw_target.trim().trim_matches('"').trim();
            if !clean.is_empty() && is_local_drive_path(clean) && Path::new(clean).is_file() {
                let ext_lc = Path::new(clean)
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|s| s.to_ascii_lowercase())
                    .unwrap_or_default();
                if matches!(ext_lc.as_str(), "exe" | "scr" | "ico") {
                    return Some((clean.to_string(), 0));
                }
            }
        }
    }
    None
}

/// Extracts a crisp RGBA PNG (32x32 or 64x64) of a file's OWN embedded icon (`.exe`, `.scr`,
/// `.ico`, `.lnk`, `.url`). Returns `None` if the file has no embedded icon so callers keep
/// Rika's Material 3 Expressive vector icon instead of a generic Windows blank-app box.
pub fn get_embedded_file_icon_png(file_path: &str, requested_size: u32) -> Option<Vec<u8>> {
    let trimmed = file_path.trim().trim_matches('"').trim();
    if !is_safe_embedded_icon_file(trimmed) {
        return None;
    }
    let meta = std::fs::metadata(trimmed).ok()?;
    if !meta.is_file() {
        return None;
    }

    let target_size = if requested_size <= 36 { 32 } else { 64 };
    let mtime_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let cache_key = format!("{}|{mtime_ms}|{target_size}", trimmed.to_lowercase());

    if let Ok(guard) = file_icon_cache().lock()
        && let Some(cached) = guard.get(&cache_key)
    {
        return cached.clone();
    }

    let ext_lc = Path::new(trimmed)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let resolved_src: Option<(String, i32)> = match ext_lc.as_str() {
        "exe" | "scr" | "ico" => Some((trimmed.to_string(), 0)),
        "url" => parse_url_shortcut_icon(trimmed),
        "lnk" => resolve_lnk_icon_source(trimmed),
        _ => None,
    };

    let png_opt = resolved_src.and_then(|(src_path, idx)| {
        let guard = extract_embedded_hicon_at_size(&src_path, idx, target_size)?;
        let rgba = hicon_to_rgba_sized(guard.0, target_size)?;
        encode_rgba_png(&rgba, target_size, target_size)
    });

    if let Ok(mut guard) = file_icon_cache().lock() {
        if guard.len() >= MAX_ICON_CACHE_ENTRIES {
            guard.clear();
        }
        guard.insert(cache_key, png_opt.clone());
    }

    png_opt
}

// =========================================================================
// 2. Run as Administrator (Files & Elevated Terminal)
// =========================================================================

/// Returns `true` if `file_path` has a Windows executable/script/admin-elevatable extension.
pub fn can_run_as_admin(file_path: &str) -> bool {
    let trimmed = file_path.trim().trim_matches('"').trim();
    if trimmed.is_empty()
        || trimmed.starts_with("__")
        || trimmed.ends_with('\\')
        || trimmed.ends_with('/')
    {
        return false;
    }
    let Some(ext) = Path::new(trimmed).extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "exe" | "msi" | "bat" | "cmd" | "ps1" | "msc" | "com" | "vbs" | "reg" | "lnk"
    )
}

fn shell_execute_verb(
    hwnd: HWND,
    verb: Option<&str>,
    file: &str,
    params: Option<&str>,
    directory: Option<&str>,
) -> Result<(), String> {
    let _com = ComGuard::init_sta();
    let verb_w = verb.map(to_wide_null);
    let file_w = to_wide_null(file);
    let params_w = params.map(to_wide_null);
    let dir_w = directory.map(to_wide_null);

    unsafe {
        AllowSetForegroundWindow(ASFW_ANY);
    }

    let res = unsafe {
        ShellExecuteW(
            hwnd,
            verb_w
                .as_ref()
                .map(|v| v.as_ptr())
                .unwrap_or(std::ptr::null()),
            file_w.as_ptr(),
            params_w
                .as_ref()
                .map(|v| v.as_ptr())
                .unwrap_or(std::ptr::null()),
            dir_w
                .as_ref()
                .map(|v| v.as_ptr())
                .unwrap_or(std::ptr::null()),
            SW_SHOWNORMAL,
        )
    };
    let code = res as isize;
    if code <= 32 {
        return Err(match code {
            2 | 3 => "Файл или программа не найдены".into(),
            5 => "Запуск отменён пользователем или отказано в доступе".into(),
            31 => "Для этого типа файла не зарегистрировано действие запуска".into(),
            _ => format!("Не удалось запустить файл (код ShellExecute {code})"),
        });
    }
    Ok(())
}

/// Runs `file_path` elevated via Windows UAC (`ShellExecuteW` with verb `"runas"`).
/// Handles `.ps1` via elevated `powershell.exe -NoProfile -ExecutionPolicy Bypass -File "<path>"`
/// and gracefully handles `.msi`/`.reg`/`.vbs` when Windows lacks a direct `runas` ProgID verb.
pub fn run_as_admin(file_path: &str) -> Result<(), String> {
    let trimmed = file_path.trim();
    if trimmed.is_empty() || trimmed.contains('\0') || trimmed.contains('"') {
        return Err("Некорректный путь к файлу".into());
    }
    let path = Path::new(trimmed);
    if !path.is_file() {
        return Err("Файл не найден".into());
    }
    if !can_run_as_admin(trimmed) {
        return Err("Этот тип файла нельзя запустить от имени администратора".into());
    }

    let parent_dir = path
        .parent()
        .filter(|d| d.is_dir())
        .map(|d| d.to_string_lossy().into_owned());
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    if ext == "ps1" {
        let ps = find_system_or_path_exe("powershell.exe", &[])
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| "powershell.exe".to_string());
        let params = format!(
            "-NoProfile -ExecutionPolicy Bypass -File {}",
            quote_win_arg(trimmed)
        );
        return shell_execute_verb(
            std::ptr::null_mut(),
            Some("runas"),
            &ps,
            Some(&params),
            parent_dir.as_deref(),
        );
    }

    let _com = ComGuard::init_sta();
    let verb_w = to_wide_null("runas");
    let file_w = to_wide_null(trimmed);
    let dir_w = parent_dir.as_deref().map(to_wide_null);
    unsafe {
        AllowSetForegroundWindow(ASFW_ANY);
    }
    let res = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb_w.as_ptr(),
            file_w.as_ptr(),
            std::ptr::null(),
            dir_w.as_ref().map(|v| v.as_ptr()).unwrap_or(std::ptr::null()),
            SW_SHOWNORMAL,
        )
    } as isize;

    if res > 32 {
        return Ok(());
    }

    // Fallback for extensions whose ProgID lacks a `runas` verb on standard Windows installs.
    if res == SE_ERR_NOASSOC {
        let fallback = match ext.as_str() {
            "msi" => Some(("msiexec.exe", format!("/i {}", quote_win_arg(trimmed)))),
            "reg" => Some(("regedit.exe", quote_win_arg(trimmed))),
            "vbs" => Some(("wscript.exe", quote_win_arg(trimmed))),
            _ => None,
        };
        if let Some((host, params)) = fallback {
            let host_exe = find_system_or_path_exe(host, &[])
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| host.to_string());
            return shell_execute_verb(
                std::ptr::null_mut(),
                Some("runas"),
                &host_exe,
                Some(&params),
                parent_dir.as_deref(),
            );
        }
    }

    Err(match res {
        5 => "Запуск от имени администратора отменён или отказано в доступе".into(),
        _ => format!("Не удалось запустить от имени администратора (код {res})"),
    })
}

/// Formats a directory path for `wt.exe -d`:
/// - Appends `.` after trailing `\` (`E:\` -> `E:\.`) so closing quotes are not escaped.
/// - Escapes `;` as `\;` because Windows Terminal treats `;` as a subcommand delimiter.
fn format_wt_dir_arg(dir: &Path) -> String {
    let raw = dir.to_string_lossy();
    let with_dot = if raw.ends_with('\\') {
        format!("{raw}.")
    } else {
        raw.into_owned()
    };
    with_dot.replace(';', r"\;")
}

/// Builds safe `-NoExit -Command "Set-Location -LiteralPath '...'"` args for elevated PowerShell
/// (necessary because UAC resets an elevated process's initial CWD to `System32`).
fn build_elevated_powershell_dir_args(dir: &Path) -> String {
    let raw = dir.to_string_lossy();
    let ps_single_escaped = raw.replace('\'', "''");
    format!("-NoExit -Command \"Set-Location -LiteralPath '{ps_single_escaped}'\"")
}

fn resolve_terminal_dir(dir_path: &str) -> Result<PathBuf, String> {
    let trimmed = dir_path.trim().trim_matches('"').trim();
    if trimmed.is_empty() || trimmed.starts_with("__") {
        let fallback = dirs::home_dir()
            .filter(|d| d.is_dir())
            .unwrap_or_else(|| PathBuf::from(r"C:\"));
        return Ok(fallback);
    }
    let normalized = if trimmed.len() == 2
        && trimmed.as_bytes()[0].is_ascii_alphabetic()
        && trimmed.as_bytes()[1] == b':'
    {
        format!("{trimmed}\\")
    } else {
        trimmed.to_string()
    };
    let p = Path::new(&normalized);
    let working = if p.is_dir() {
        p.to_path_buf()
    } else if let Some(parent) = p.parent()
        && parent.is_dir()
    {
        parent.to_path_buf()
    } else {
        return Err("Папка для запуска терминала не найдена".into());
    };
    Ok(working)
}

/// Launches Windows Terminal (`wt.exe -d "<dir>"`) or PowerShell/CMD elevated (`"runas"`)
/// in `dir_path` (including drive roots like `E:\`).
pub fn open_terminal_as_admin(dir_path: &str) -> Result<(), String> {
    let working = resolve_terminal_dir(dir_path)?;
    let working_str = working.to_string_lossy().into_owned();
    if working_str.contains('"') || working_str.contains('\0') {
        return Err("Некорректный путь папки для терминала".into());
    }

    let local_app = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let mut wt_candidates = Vec::new();
    if !local_app.is_empty() {
        wt_candidates.push(format!(r"{local_app}\Microsoft\WindowsApps\wt.exe"));
    }
    if let Some(wt_exe) = find_system_or_path_exe("wt.exe", &wt_candidates) {
        let wt_arg = format_wt_dir_arg(&working);
        let params = format!("-d \"{wt_arg}\"");
        return shell_execute_verb(
            std::ptr::null_mut(),
            Some("runas"),
            &wt_exe.to_string_lossy(),
            Some(&params),
            Some(&working_str),
        );
    }

    if let Some(ps_exe) = find_system_or_path_exe("powershell.exe", &[]) {
        let params = build_elevated_powershell_dir_args(&working);
        return shell_execute_verb(
            std::ptr::null_mut(),
            Some("runas"),
            &ps_exe.to_string_lossy(),
            Some(&params),
            Some(&working_str),
        );
    }

    let cmd_exe = find_system_or_path_exe("cmd.exe", &[])
        .ok_or_else(|| "Не удалось найти терминал (wt.exe / powershell.exe / cmd.exe)".to_string())?;
    let cmd_params = format!("/K cd /d {}", quote_win_arg(&working_str));
    shell_execute_verb(
        std::ptr::null_mut(),
        Some("runas"),
        &cmd_exe.to_string_lossy(),
        Some(&cmd_params),
        Some(&working_str),
    )
}

// =========================================================================
// 3. Drive Context Menu Win32 Actions
// =========================================================================

/// Spawns a new instance of Rika opened at `path` (supports drive roots like `E:\`, folders, and virtual pages).
pub fn open_new_rika_window(path: &str) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.contains('\0') {
        return Err("Некорректный путь для нового окна".into());
    }
    let normalized = if trimmed.len() == 2
        && trimmed.as_bytes()[0].is_ascii_alphabetic()
        && trimmed.as_bytes()[1] == b':'
    {
        format!("{trimmed}\\")
    } else {
        trimmed.to_string()
    };

    if !normalized.is_empty() && !normalized.starts_with("__") && !Path::new(&normalized).exists() {
        return Err(format!("Путь не найден: {normalized}"));
    }

    let exe = std::env::current_exe()
        .map_err(|e| format!("Не удалось определить путь к rika.exe: {e}"))?;
    let mut cmd = Command::new(exe);
    if !normalized.is_empty() {
        cmd.arg(&normalized);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Не удалось открыть новое окно Rika: {e}"))?;
    Ok(())
}

/// Opens the native Windows Properties dialog for a drive root (e.g. `E:\`) via
/// `SHObjectProperties(hwnd, SHOP_FILEPATH, "E:\\", NULL)` with fallback to `ShellExecuteExW`.
pub fn show_drive_properties(hwnd: isize, drive_root: &str) -> Result<(), String> {
    let (_letter, root) = normalize_drive_root(drive_root)?;
    if !Path::new(&root).exists() {
        return Err(format!("Диск {root} недоступен"));
    }

    let _com = ComGuard::init_sta();
    let root_w = to_wide_null(&root);
    let owner = valid_hwnd_or_null(hwnd);
    unsafe {
        AllowSetForegroundWindow(ASFW_ANY);
    }

    let ok = unsafe { SHObjectProperties(owner, SHOP_FILEPATH, root_w.as_ptr(), std::ptr::null()) };
    if ok != 0 {
        return Ok(());
    }

    // Fallback to ShellExecuteExW("properties") with SEE_MASK_INVOKEIDLIST
    let verb_w = to_wide_null("properties");
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_INVOKEIDLIST;
    info.hwnd = owner;
    info.lpVerb = verb_w.as_ptr();
    info.lpFile = root_w.as_ptr();
    info.nShow = SW_SHOWNORMAL;

    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        return Err(format!("Не удалось открыть свойства диска {root}"));
    }
    Ok(())
}

/// Validates a drive letter before opening the native Windows Format Drive dialog.
/// Strictly blocks `C:` and `%SystemDrive%` and returns the 0-based Win32 drive index (`A=0..Z=25`).
fn validate_format_drive_target(
    drive_root: &str,
    sys_drive_override: Option<char>,
) -> Result<(char, String, u32), String> {
    let (letter, root) = normalize_drive_root(drive_root)?;
    let sys_letter = sys_drive_override.or_else(system_drive_letter);
    if letter == 'C' || sys_letter == Some(letter) {
        return Err(format!(
            "Форматирование системного диска {root} запрещено из соображений безопасности"
        ));
    }
    let idx = (letter as u8 - b'A') as u32;
    Ok((letter, root, idx))
}

/// Opens the native Windows Format Drive dialog (`SHFormatDrive`) on a background thread.
/// Strictly refuses `C:` / `%SystemDrive%` and NEVER auto-formats without user confirmation.
pub fn open_format_drive_dialog(hwnd: isize, drive_root: &str) -> Result<(), String> {
    let (_letter, root, drive_idx) = validate_format_drive_target(drive_root, None)?;

    let root_w = to_wide_null(&root);
    let dtype = unsafe { GetDriveTypeW(root_w.as_ptr()) };
    match dtype {
        DRIVE_UNKNOWN | DRIVE_NO_ROOT_DIR => {
            return Err(format!("Диск {root} не найден или недоступен"));
        }
        DRIVE_REMOTE => {
            return Err(format!("Сетевой диск {root} нельзя отформатировать"));
        }
        DRIVE_CDROM => {
            return Err(format!("Оптический привод {root} нельзя отформатировать"));
        }
        _ => {}
    }

    let owner_raw = hwnd;
    unsafe {
        AllowSetForegroundWindow(ASFW_ANY);
    }

    std::thread::Builder::new()
        .name("rika-format-drive".into())
        .spawn(move || {
            let _com = ComGuard::init_sta();
            let owner = valid_hwnd_or_null(owner_raw);
            let _ = unsafe { SHFormatDrive(owner, drive_idx, SHFMT_ID_DEFAULT, 0) };
        })
        .map_err(|e| format!("Не удалось открыть окно форматирования: {e}"))?;

    Ok(())
}

/// Validates a Windows volume label for the target filesystem (NTFS <= 32 chars, FAT/exFAT <= 11 chars,
/// no control or illegal punctuation characters). Empty string clears the label to default.
fn validate_volume_label(new_label: &str, fs_name: Option<&str>) -> Result<String, String> {
    let trimmed = new_label.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }

    let fs_upper = fs_name.unwrap_or("NTFS").to_ascii_uppercase();
    let is_fat_family = matches!(fs_upper.as_str(), "FAT" | "FAT32" | "EXFAT");
    let max_chars = if is_fat_family { 11 } else { 32 };

    if trimmed.chars().count() > max_chars {
        return Err(format!(
            "Метка тома {fs_upper} не может быть длиннее {max_chars} символов"
        ));
    }

    for ch in trimmed.chars() {
        if (ch as u32) < 0x20 || ch == '\x7f' {
            return Err("Метка тома содержит недопустимые управляющие символы".into());
        }
        if matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
            return Err(format!("Метка тома содержит недопустимый символ «{ch}»"));
        }
        if is_fat_family && matches!(ch, '+' | ',' | '.' | ';' | '=' | '[' | ']') {
            return Err(format!(
                "Символ «{ch}» недопустим в метке тома файловой системы {fs_upper}"
            ));
        }
    }

    Ok(trimmed.to_string())
}

fn query_drive_fs_name(drive_root: &str) -> Option<String> {
    let root_w = to_wide_null(drive_root);
    let mut fs_buf = [0u16; 64];
    let ok = unsafe {
        GetVolumeInformationW(
            root_w.as_ptr(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            fs_buf.as_mut_ptr(),
            fs_buf.len() as u32,
        )
    };
    if ok != 0 {
        let s = wide_slice_to_string(&fs_buf).trim().to_string();
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

/// Renames a local/removable drive's volume label via `SetVolumeLabelW` after strict validation.
pub fn rename_volume_label(drive_root: &str, new_label: &str) -> Result<(), String> {
    let (_letter, root) = normalize_drive_root(drive_root)?;
    let root_w = to_wide_null(&root);

    let dtype = unsafe { GetDriveTypeW(root_w.as_ptr()) };
    match dtype {
        DRIVE_UNKNOWN | DRIVE_NO_ROOT_DIR => {
            return Err(format!("Диск {root} не найден"));
        }
        DRIVE_REMOTE => {
            return Err(format!("Нельзя изменить метку сетевого диска {root}"));
        }
        DRIVE_CDROM => {
            return Err(format!("Нельзя изменить метку оптического привода {root}"));
        }
        _ => {}
    }

    let fs_name = query_drive_fs_name(&root);
    let clean_label = validate_volume_label(new_label, fs_name.as_deref())?;
    let label_w = to_wide_null(&clean_label);

    let ok = unsafe {
        SetVolumeLabelW(
            root_w.as_ptr(),
            if clean_label.is_empty() {
                std::ptr::null()
            } else {
                label_w.as_ptr()
            },
        )
    };
    if ok == 0 {
        let err = unsafe { GetLastError() };
        return Err(match err {
            ERROR_ACCESS_DENIED_WIN32 => {
                "Недостаточно прав для переименования диска (требуются права администратора)".into()
            }
            ERROR_WRITE_PROTECT => "Диск защищён от записи".into(),
            ERROR_LABEL_TOO_LONG => "Слишком длинная метка тома для этой файловой системы".into(),
            ERROR_INVALID_NAME => "Метка тома содержит недопустимые символы".into(),
            _ => format!(
                "Не удалось переименовать диск {root}: {}",
                std::io::Error::from_raw_os_error(err as i32)
            ),
        });
    }
    Ok(())
}

/// Safely locks, dismounts, unlocks media removal, and ejects a removable or optical drive
/// via Win32 `CreateFileW(\\.\X:)` + `FSCTL_LOCK_VOLUME` + `FSCTL_DISMOUNT_VOLUME` +
/// `IOCTL_STORAGE_MEDIA_REMOVAL(false)` + `IOCTL_STORAGE_EJECT_MEDIA`.
pub fn eject_drive(drive_root: &str) -> Result<(), String> {
    let (letter, root) = normalize_drive_root(drive_root)?;
    if letter == 'C' || system_drive_letter() == Some(letter) {
        return Err(format!("Нельзя извлечь системный диск {root}"));
    }

    let root_w = to_wide_null(&root);
    let dtype = unsafe { GetDriveTypeW(root_w.as_ptr()) };
    match dtype {
        DRIVE_UNKNOWN | DRIVE_NO_ROOT_DIR => {
            return Err(format!("Диск {root} не найден"));
        }
        DRIVE_REMOTE => {
            return Err(format!(
                "Сетевой диск {root} нельзя извлечь — используйте «Отключить сетевой диск»"
            ));
        }
        DRIVE_FIXED => {
            return Err(format!(
                "Локальный диск {root} не является съёмным носителем и не может быть извлечён"
            ));
        }
        DRIVE_REMOVABLE | DRIVE_CDROM => {}
        _ => {
            return Err(format!("Диск {root} не поддерживает безопасное извлечение"));
        }
    }

    let dev_path = format!(r"\\.\{letter}:");
    let dev_w = to_wide_null(&dev_path);
    let desired_access = if dtype == DRIVE_CDROM {
        GENERIC_READ
    } else {
        GENERIC_READ | GENERIC_WRITE
    };

    let mut handle = unsafe {
        CreateFileW(
            dev_w.as_ptr(),
            desired_access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE && desired_access != GENERIC_READ {
        handle = unsafe {
            CreateFileW(
                dev_w.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
    }
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        let err = unsafe { GetLastError() };
        return Err(match err {
            ERROR_ACCESS_DENIED_WIN32 => {
                format!("Нет доступа к устройству {root} (возможно, требуются права администратора)")
            }
            ERROR_SHARING_VIOLATION => {
                format!("Диск {root} занят другой программой — закройте открытые файлы")
            }
            _ => format!(
                "Не удалось открыть том {root} для извлечения: {}",
                std::io::Error::from_raw_os_error(err as i32)
            ),
        });
    }
    let _guard = HandleGuard(handle);

    let mut bytes_returned: u32 = 0;

    // 1. Lock volume with brief retries (standard Win32 pattern when shell/indexer holds a handle)
    let mut locked = false;
    let mut last_lock_err: u32 = 0;
    for attempt in 0..5 {
        let ok = unsafe {
            DeviceIoControl(
                handle,
                FSCTL_LOCK_VOLUME,
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                0,
                &mut bytes_returned,
                std::ptr::null_mut(),
            )
        };
        if ok != 0 {
            locked = true;
            break;
        }
        last_lock_err = unsafe { GetLastError() };
        if attempt + 1 < 5 {
            std::thread::sleep(Duration::from_millis(150));
        }
    }
    if !locked {
        return Err(match last_lock_err {
            ERROR_ACCESS_DENIED_WIN32 | ERROR_SHARING_VIOLATION => format!(
                "Диск {root} сейчас используется другой программой. Закройте открытые файлы и попробуйте снова."
            ),
            _ => format!(
                "Не удалось заблокировать том {root} для безопасного извлечения (код {last_lock_err})"
            ),
        });
    }

    // 2. Dismount filesystem volume
    let dismounted = unsafe {
        DeviceIoControl(
            handle,
            FSCTL_DISMOUNT_VOLUME,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            0,
            &mut bytes_returned,
            std::ptr::null_mut(),
        )
    };
    if dismounted == 0 {
        let err = unsafe { GetLastError() };
        let _ = unsafe {
            DeviceIoControl(
                handle,
                FSCTL_UNLOCK_VOLUME,
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                0,
                &mut bytes_returned,
                std::ptr::null_mut(),
            )
        };
        return Err(format!("Не удалось размонтировать том {root} (код {err})"));
    }

    // 3. Allow media removal (prevent = false)
    let pmr = PreventMediaRemoval {
        prevent_media_removal: 0,
    };
    let allow_ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_MEDIA_REMOVAL,
            &pmr as *const PreventMediaRemoval as *const c_void,
            std::mem::size_of::<PreventMediaRemoval>() as u32,
            std::ptr::null_mut(),
            0,
            &mut bytes_returned,
            std::ptr::null_mut(),
        )
    };
    if allow_ok == 0 {
        let err = unsafe { GetLastError() };
        // Some USB flash controllers return ERROR_INVALID_FUNCTION for media-lock IOCTL; ignore that.
        if err != ERROR_INVALID_FUNCTION {
            return Err(format!(
                "Не удалось разблокировать извлечение носителя {root} (код {err})"
            ));
        }
    }

    // 4. Eject media
    let ejected = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_EJECT_MEDIA,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            0,
            &mut bytes_returned,
            std::ptr::null_mut(),
        )
    };
    if ejected == 0 {
        let err = unsafe { GetLastError() };
        return Err(format!(
            "Не удалось извлечь носитель {root} (код {err})"
        ));
    }

    Ok(())
}

// =========================================================================
// Unit Tests
// =========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_command_parsing_and_placeholder_expansion() {
        // Quoted exe + "%1"
        let r1 = expand_shell_command_template(
            r"E:\Документы\Новая папка\отчёт 2026.py",
            r"C:\Users\000\AppData\Local\Programs\Microsoft VS Code\Code.exe",
            r#""C:\Users\000\AppData\Local\Programs\Microsoft VS Code\Code.exe" "%1""#,
        )
        .unwrap();
        assert_eq!(
            r1.raw_args,
            r#""E:\Документы\Новая папка\отчёт 2026.py""#
        );

        // Python launcher: "%L" %* -> drops %* cleanly and preserves quotes
        let r2 = expand_shell_command_template(
            r"E:\My Scripts\тест.py",
            r"C:\Windows\py.exe",
            r#""C:\Windows\py.exe" "%L" %*"#,
        )
        .unwrap();
        assert_eq!(r2.raw_args, r#""E:\My Scripts\тест.py""#);

        // Unquoted %1 (Notepad style) -> quotes paths safely
        let r3 = expand_shell_command_template(
            r"C:\Users\000\Documents\Новая папка\notes.txt",
            r"C:\Windows\System32\notepad.exe",
            r"C:\Windows\system32\NOTEPAD.EXE %1",
        )
        .unwrap();
        assert_eq!(
            r3.raw_args,
            r#""C:\Users\000\Documents\Новая папка\notes.txt""#
        );

        // Chrome/Edge --single-argument %1 -> keeps path unquoted after --single-argument
        let r4 = expand_shell_command_template(
            r"E:\Книги\Руководство Rust.pdf",
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            r#""C:\Program Files\Google\Chrome\Application\chrome.exe" --single-argument %1"#,
        )
        .unwrap();
        assert_eq!(
            r4.raw_args,
            r"--single-argument E:\Книги\Руководство Rust.pdf"
        );

        // WPS PDF flags + "%1"
        let r5 = expand_shell_command_template(
            r"E:\Docs\file.pdf",
            r"C:\WPS\wps.exe",
            r#""C:\WPS\wps.exe" /prometheus /pdf "%1""#,
        )
        .unwrap();
        assert_eq!(r5.raw_args, r#"/prometheus /pdf "E:\Docs\file.pdf""#);

        // No placeholder in template -> appends quoted target
        let r6 = expand_shell_command_template(
            r"E:\Pics\кот.png",
            r"C:\Tools\viewer.exe",
            r#""C:\Tools\viewer.exe" --fullscreen"#,
        )
        .unwrap();
        assert_eq!(r6.raw_args, r#"--fullscreen "E:\Pics\кот.png""#);

        // Empty command falls back to exe_path + quoted target
        let r7 = expand_shell_command_template(
            r"E:\Video\ролик 1.mp4",
            r"C:\Program Files\VLC\vlc.exe",
            "",
        )
        .unwrap();
        assert_eq!(r7.exe, r"C:\Program Files\VLC\vlc.exe");
        assert_eq!(r7.raw_args, r#""E:\Video\ролик 1.mp4""#);

        // Trailing backslash in directory path gets doubled before closing quote
        let r8 = expand_shell_command_template(
            r"E:\",
            r"C:\Tools\app.exe",
            r#""C:\Tools\app.exe" "%1""#,
        )
        .unwrap();
        assert_eq!(r8.raw_args, r#""E:\\""#);

        // Reject embedded quotes / NUL injection
        assert!(expand_shell_command_template(r#"C:\bad"file.txt"#, "notepad.exe", "").is_err());
        assert!(expand_shell_command_template("", "notepad.exe", "").is_err());
    }

    #[test]
    fn test_expand_env_vars_preserves_shell_placeholders() {
        let expanded = expand_env_vars(r#"%SystemRoot%\System32\notepad.exe "%L" %*"#);
        let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        assert!(
            expanded
                .to_ascii_lowercase()
                .starts_with(&sys_root.to_ascii_lowercase())
        );
        assert!(expanded.ends_with(r#"\System32\notepad.exe "%L" %*"#));
    }

    #[test]
    fn test_list_open_with_apps_on_real_extensions() {
        // .txt must resolve real handlers (at least Notepad / Блокнот)
        let txt_apps = list_open_with_apps("sample.txt").expect("list_open_with_apps(.txt) failed");
        assert!(
            !txt_apps.is_empty(),
            "expected at least one Open With handler for .txt"
        );
        assert!(
            txt_apps
                .iter()
                .any(|a| a.exe_path.to_ascii_lowercase().contains("notepad.exe")),
            "expected notepad.exe in .txt handlers, got: {txt_apps:?}"
        );

        // Every returned app must have an existing exe, non-empty name/id/command/icon_key,
        // and no case-insensitive duplicate exe_paths.
        for ext in ["sample.txt", "script.py", "image.png", "doc.pdf"] {
            let apps = list_open_with_apps(ext).expect("list_open_with_apps should succeed");
            let mut seen = HashSet::new();
            let mut saw_non_recommended = false;
            for app in &apps {
                assert!(!app.id.is_empty());
                assert!(!app.name.is_empty());
                assert!(!app.command.is_empty());
                assert!(!app.icon_key.is_empty());
                assert!(
                    Path::new(&app.exe_path).is_file(),
                    "exe_path must exist on disk: {}",
                    app.exe_path
                );
                let key = normalize_exe_key(&app.exe_path);
                assert!(
                    seen.insert(key.clone()),
                    "duplicate exe_path for {ext}: {key}"
                );
                if !app.is_recommended {
                    saw_non_recommended = true;
                } else {
                    assert!(
                        !saw_non_recommended,
                        "recommended apps must sort before non-recommended for {ext}"
                    );
                }
            }
        }

        // Extensionless file returns Ok(empty), empty path returns Err
        assert!(list_open_with_apps("Makefile").unwrap().is_empty());
        assert!(list_open_with_apps("").is_err());
    }

    #[test]
    fn test_get_app_icon_png_extracts_valid_non_transparent_png() {
        for target in [
            "notepad.exe",
            "explorer.exe",
            r"C:\Windows\System32\notepad.exe",
            r"C:\Windows\explorer.exe,0",
        ] {
            let bytes = get_app_icon_png(target)
                .unwrap_or_else(|| panic!("expected valid PNG icon for {target}"));
            assert!(
                bytes.len() > 64 && &bytes[..8] == b"\x89PNG\r\n\x1a\n",
                "invalid PNG signature for {target}"
            );

            // Decode with png crate and verify 32x32 RGBA with non-transparent pixels
            let decoder = png::Decoder::new(bytes.as_slice());
            let mut reader = decoder.read_info().expect("PNG header must decode");
            let mut buf = vec![0u8; reader.output_buffer_size()];
            let info = reader.next_frame(&mut buf).expect("PNG frame must decode");
            assert_eq!(info.width, 32, "icon width must be 32 for {target}");
            assert_eq!(info.height, 32, "icon height must be 32 for {target}");
            assert_eq!(info.color_type, png::ColorType::Rgba);

            let opaque_pixels = buf[..info.buffer_size()]
                .chunks_exact(4)
                .filter(|px| px[3] > 0)
                .count();
            assert!(
                opaque_pixels > 20,
                "icon for {target} had too few visible pixels ({opaque_pixels})"
            );
        }

        // Second lookup hits in-memory cache cleanly
        let cached = get_app_icon_png("notepad.exe").unwrap();
        assert_eq!(&cached[..8], b"\x89PNG\r\n\x1a\n");

        // Security checks: reject UNC paths, non-icon files, and missing paths
        assert!(!is_safe_icon_source(r"\\evil-server\share\app.exe"));
        assert!(!is_safe_icon_source(r"C:\Windows\win.ini"));
        assert!(get_app_icon_png(r"\\evil-server\share\app.exe").is_none());
        assert!(get_app_icon_png(r"C:\NonExistent\ghost.exe").is_none());
    }

    #[test]
    fn test_can_run_as_admin() {
        for ok in [
            r"C:\Tools\setup.exe",
            r"E:\Install\pkg.MSI",
            r"E:\Scripts\build.bat",
            r"E:\Scripts\deploy.CMD",
            r"E:\Scripts\audit.ps1",
            r"C:\Windows\System32\services.msc",
            r"C:\DOS\tool.com",
            r"E:\macro.vbs",
            r"E:\tweak.reg",
            r"C:\Users\Public\Desktop\App.lnk",
        ] {
            assert!(can_run_as_admin(ok), "expected can_run_as_admin=true for {ok}");
        }

        for no in [
            "",
            "__PC__",
            r"E:\",
            r"E:\folder\",
            r"E:\notes.txt",
            r"E:\script.py",
            r"E:\photo.png",
            r"E:\fake.exe.txt",
            ".exe",
        ] {
            assert!(!can_run_as_admin(no), "expected can_run_as_admin=false for {no}");
        }
    }

    #[test]
    fn test_terminal_arg_formatting() {
        assert_eq!(format_wt_dir_arg(Path::new(r"E:\")), r"E:\.");
        assert_eq!(format_wt_dir_arg(Path::new(r"C:\Projects\Rika")), r"C:\Projects\Rika");
        assert_eq!(format_wt_dir_arg(Path::new(r"E:\A;B\")), r"E:\A\;B\.");
        assert_eq!(
            build_elevated_powershell_dir_args(Path::new(r"E:\O'Reilly\Docs")),
            r#"-NoExit -Command "Set-Location -LiteralPath 'E:\O''Reilly\Docs'""#
        );
    }

    #[test]
    fn test_system_drive_format_guard() {
        // C: is always rejected regardless of %SystemDrive%
        assert!(validate_format_drive_target(r"C:\", Some('C')).is_err());
        assert!(validate_format_drive_target("c:", Some('D')).is_err());
        assert!(validate_format_drive_target("C", Some('C')).is_err());
        // Custom %SystemDrive% (e.g. D:) is also rejected
        assert!(validate_format_drive_target(r"D:\", Some('D')).is_err());
        // Open format API itself must reject C:\ immediately without opening any dialog
        assert!(open_format_drive_dialog(0, r"C:\").is_err());

        // Non-system drive passes validation and maps to 0-based Win32 drive index
        let (letter, root, idx) = validate_format_drive_target("e:", Some('C')).unwrap();
        assert_eq!(letter, 'E');
        assert_eq!(root, r"E:\");
        assert_eq!(idx, 4);

        // Invalid paths fail cleanly
        assert!(validate_format_drive_target(r"E:\Projects", Some('C')).is_err());
        assert!(validate_format_drive_target("", Some('C')).is_err());
    }

    #[test]
    fn test_launch_open_with_app_validation_and_silent_shim_execution() {
        // Missing file or missing app must return clear errors
        assert!(launch_open_with_app("", "notepad.exe", "").is_err());
        assert!(launch_open_with_app(r"C:\NonExistent\ghost_file.txt", "notepad.exe", "").is_err());

        // End-to-end silent .cmd shim launch verifying spaces in path, %L/%* expansion, and parent CWD
        let base = std::env::temp_dir().join(format!("rika shell test {}", std::process::id()));
        let sub = base.join("sub dir");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&sub).unwrap();

        let target_file = sub.join("my file.txt");
        std::fs::write(&target_file, "hello").unwrap();
        let out_file = base.join("captured.txt");
        let shim = base.join("echo_shim.cmd");
        let shim_script = format!(
            "@echo off\r\n>\"{}\" echo %~1\r\n>>\"{}\" echo %CD%\r\n",
            out_file.display(),
            out_file.display()
        );
        std::fs::write(&shim, shim_script).unwrap();

        let cmd_tmpl = format!("\"{}\" \"%L\" %*", shim.display());
        launch_open_with_app(
            &target_file.to_string_lossy(),
            &shim.to_string_lossy(),
            &cmd_tmpl,
        )
        .expect("silent shim launch should succeed");

        // Wait up to 3s for detached .cmd shim to flush output
        let mut content = String::new();
        for _ in 0..60 {
            if let Ok(s) = std::fs::read_to_string(&out_file)
                && s.lines().count() >= 2
            {
                content = s;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }

        let lines: Vec<&str> = content.lines().map(str::trim).collect();
        assert_eq!(lines.len(), 2, "expected captured arg + CWD, got: {content:?}");
        assert!(
            lines[0].eq_ignore_ascii_case(&target_file.to_string_lossy()),
            "expected expanded path {:?}, got {:?}",
            target_file,
            lines[0]
        );
        assert!(
            lines[1].eq_ignore_ascii_case(&sub.to_string_lossy()),
            "expected parent CWD {:?}, got {:?}",
            sub,
            lines[1]
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_volume_label_validation() {
        // Valid NTFS labels (Cyrillic, spaces, empty clear, exact 32 chars)
        assert_eq!(validate_volume_label("Мой диск", Some("NTFS")).unwrap(), "Мой диск");
        assert_eq!(validate_volume_label("   ", Some("NTFS")).unwrap(), "");
        let exact_32 = "A".repeat(32);
        assert_eq!(validate_volume_label(&exact_32, Some("NTFS")).unwrap(), exact_32);

        // Reject > 32 chars on NTFS
        let too_long_33 = "Б".repeat(33);
        assert!(validate_volume_label(&too_long_33, Some("NTFS")).is_err());

        // Reject illegal chars on NTFS
        for bad in [r"A\B", "A/B", "A:B", "A*B", "A?B", r#"A"B"#, "A<B", "A>B", "A|B", "A\nB"] {
            assert!(
                validate_volume_label(bad, Some("NTFS")).is_err(),
                "expected invalid volume label: {bad:?}"
            );
        }

        // FAT32 / exFAT: max 11 chars and stricter punctuation
        assert_eq!(validate_volume_label("USB_FLASH", Some("FAT32")).unwrap(), "USB_FLASH");
        assert!(validate_volume_label("TWELVE_CHARS", Some("FAT32")).is_err());
        assert!(validate_volume_label("BAD.LABEL", Some("FAT32")).is_err());
    }

    #[test]
    fn test_eject_drive_guards() {
        // System drive C:\ must be rejected immediately
        let err_c = eject_drive(r"C:\").unwrap_err();
        assert!(err_c.contains("системный"));
        // Invalid path rejected
        assert!(eject_drive(r"C:\Windows").is_err());
    }

    #[test]
    fn test_embedded_file_icon_safety_and_extraction() {
        // Safety guards: UNC and unsupported extensions must be rejected
        assert!(!is_safe_embedded_icon_file(r"\\server\share\game.exe"));
        assert!(!is_safe_embedded_icon_file(r"C:\Windows\win.ini"));
        assert!(!is_safe_embedded_icon_file(""));
        assert!(is_safe_embedded_icon_file(r"C:\Windows\explorer.exe"));
        assert!(is_safe_embedded_icon_file(r"E:\Games\Forza.lnk"));
        assert!(is_safe_embedded_icon_file(r"E:\Games\Steam.url"));

        // Real Windows PE with embedded icons extracts a valid 64x64 PNG with non-transparent pixels
        let explorer = r"C:\Windows\explorer.exe";
        let png = get_embedded_file_icon_png(explorer, 64)
            .expect("explorer.exe should produce 64x64 embedded PNG");
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let decoder = png::Decoder::new(png.as_slice());
        let mut reader = decoder.read_info().expect("valid PNG header");
        assert_eq!(reader.info().width, 64);
        assert_eq!(reader.info().height, 64);
        let mut buf = vec![0u8; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).expect("decode frame");
        assert!(
            buf[..info.buffer_size()].chunks_exact(4).any(|px| px[3] > 0),
            "extracted icon must contain non-transparent pixels"
        );

        // .url shortcut parsing pointing to explorer.exe extracts icon cleanly
        let tmp_url = std::env::temp_dir().join(format!("rika_url_ico_{}.url", std::process::id()));
        std::fs::write(
            &tmp_url,
            format!("[InternetShortcut]\r\nURL=steam://rungameid/1\r\nIconFile={explorer}\r\nIconIndex=0\r\n"),
        )
        .unwrap();
        let url_png = get_embedded_file_icon_png(tmp_url.to_str().unwrap(), 64)
            .expect(".url shortcut with IconFile should extract embedded PNG");
        assert_eq!(&url_png[..8], b"\x89PNG\r\n\x1a\n");
        let _ = std::fs::remove_file(&tmp_url);

        // Icon-less dummy .exe must return None (so Rika keeps M3E vector icon)
        let fake_exe = std::env::temp_dir().join(format!("rika_no_ico_{}.exe", std::process::id()));
        std::fs::write(&fake_exe, b"not-a-pe-with-icons").unwrap();
        assert!(get_embedded_file_icon_png(fake_exe.to_str().unwrap(), 64).is_none());
        let _ = std::fs::remove_file(&fake_exe);
    }
}
