//! Notification-area icon for the single Tao window. Only present while hidden.
use super::UserEvent;
use std::mem::{size_of, zeroed};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use tao::event_loop::EventLoopProxy;
use tao::platform::windows::WindowExtWindows;
use tao::window::Window;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::UI::Shell::{
    DefSubclassProc, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_ERROR, NIIF_INFO,
    NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_SELECT, NINF_KEY, NOTIFYICON_VERSION_4,
    NOTIFYICONDATAW, RemoveWindowSubclass, SetWindowSubclass, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyIcon, DestroyMenu, GCLP_HICON, GCLP_HICONSM,
    GetClassLongPtrW, GetCursorPos, GetSystemMetrics, HICON, ICON_BIG, ICON_SMALL,
    IDI_APPLICATION, IMAGE_ICON, LoadIconW, LoadImageW, MF_CHECKED, MF_GRAYED, MF_SEPARATOR,
    MF_STRING, MF_UNCHECKED, PostMessageW, RegisterWindowMessageW, SM_CXSMICON, SM_CYSMICON,
    SendMessageW, SetForegroundWindow, SetMenuDefaultItem, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TrackPopupMenu, WM_APP, WM_CONTEXTMENU, WM_GETICON, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL,
    WM_RBUTTONUP,
};
use windows_sys::w;

const CALLBACK: u32 = WM_APP + 17;
const ICON_ID: u32 = 1;
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(lp_module_name: *const u16) -> *mut std::ffi::c_void;
}

// No borrowed pointers in a re-entrant Win32 callback. Rika creates one event loop.
static PROXY: OnceLock<EventLoopProxy<UserEvent>> = OnceLock::new();
static TASKBAR_CREATED_MSG: AtomicU32 = AtomicU32::new(0);
static VERSION_4_ACTIVE: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Restore,
    Menu,
    ToggleExitWhenDone,
    ForceExit,
}

unsafe extern "system" fn subclass(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _ref_data: usize,
) -> LRESULT {
    let taskbar_created = TASKBAR_CREATED_MSG.load(Ordering::Relaxed);
    let action = if taskbar_created != 0 && msg == taskbar_created {
        // Explorer restarted, so the icon is gone. Never strand a hidden window.
        Action::Restore
    } else if msg == CALLBACK {
        let low = lparam as u32 & 0xffff;
        if VERSION_4_ACTIVE.load(Ordering::Relaxed) {
            // In NOTIFYICON_VERSION_4, Explorer sends BOTH WM_RBUTTONUP and WM_CONTEXTMENU
            // (and both WM_LBUTTONUP and NIN_SELECT). Handle only the v4 events so the
            // context menu never opens twice.
            match low {
                NIN_SELECT | NIN_KEYSELECT => Action::Restore,
                WM_CONTEXTMENU => Action::Menu,
                _ => return 0,
            }
        } else {
            match low {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK | NIN_SELECT | NIN_KEYSELECT => Action::Restore,
                WM_RBUTTONUP | WM_CONTEXTMENU => Action::Menu,
                _ => return 0,
            }
        }
    } else {
        return unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
    };
    if let Some(proxy) = PROXY.get() {
        let _ = proxy.send_event(UserEvent::Tray(action));
    }
    0
}

fn fill_utf16_buf(dst: &mut [u16], text: &str) {
    dst.fill(0);
    if dst.is_empty() {
        return;
    }
    let max_units = dst.len() - 1;
    for (slot, unit) in dst.iter_mut().take(max_units).zip(text.encode_utf16()) {
        *slot = unit;
    }
}

/// Resolve a guaranteed non-null HICON for the tray icon.
/// Returns `(hicon, owned)` where `owned == true` means `DestroyIcon` must be called on Drop.
unsafe fn resolve_tray_hicon(hwnd: HWND) -> (HICON, bool) {
    unsafe {
        let mut h = SendMessageW(hwnd, WM_GETICON, ICON_SMALL as usize, 0) as HICON;
        if !h.is_null() {
            return (h, false);
        }
        h = SendMessageW(hwnd, WM_GETICON, ICON_BIG as usize, 0) as HICON;
        if !h.is_null() {
            return (h, false);
        }
        h = GetClassLongPtrW(hwnd, GCLP_HICONSM) as HICON;
        if !h.is_null() {
            return (h, false);
        }
        h = GetClassLongPtrW(hwnd, GCLP_HICON) as HICON;
        if !h.is_null() {
            return (h, false);
        }
        // Fallback: load embedded resource ID 1 (assets/rika.rc) directly from our exe
        let hinst = GetModuleHandleW(std::ptr::null());
        if !hinst.is_null() {
            let cx = GetSystemMetrics(SM_CXSMICON).max(16);
            let cy = GetSystemMetrics(SM_CYSMICON).max(16);
            let loaded = LoadImageW(hinst, 1usize as *const u16, IMAGE_ICON, cx, cy, 0) as HICON;
            if !loaded.is_null() {
                return (loaded, true);
            }
        }
        // Ultimate Win32 stock fallback so tray icon creation never silently fails
        let stock = LoadIconW(std::ptr::null_mut(), IDI_APPLICATION);
        (stock, false)
    }
}

pub struct Icon {
    data: NOTIFYICONDATAW,
    owned_icon: bool,
}

impl Icon {
    pub fn add(window: &Window, proxy: &EventLoopProxy<UserEvent>, active_ops: usize) -> Option<Self> {
        PROXY.get_or_init(|| proxy.clone());
        let hwnd = window.hwnd() as HWND;
        unsafe {
            let (hicon, owned_icon) = resolve_tray_hicon(hwnd);
            if hicon.is_null() {
                return None;
            }
            let mut data: NOTIFYICONDATAW = zeroed();
            data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            data.hWnd = hwnd;
            data.uID = ICON_ID;
            data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
            data.uCallbackMessage = CALLBACK;
            data.hIcon = hicon;

            let initial_tip = if active_ops > 0 {
                format!("Rika — выполняется в фоне ({active_ops})")
            } else {
                "Rika — открыть окно".to_string()
            };
            fill_utf16_buf(&mut data.szTip, &initial_tip);

            let created = RegisterWindowMessageW(w!("TaskbarCreated"));
            TASKBAR_CREATED_MSG.store(created, Ordering::Relaxed);
            if SetWindowSubclass(hwnd, Some(subclass), ICON_ID as usize, 0) == 0 {
                if owned_icon {
                    DestroyIcon(hicon);
                }
                return None;
            }
            if Shell_NotifyIconW(NIM_ADD, &data) == 0 {
                RemoveWindowSubclass(hwnd, Some(subclass), ICON_ID as usize);
                if owned_icon {
                    DestroyIcon(hicon);
                }
                return None;
            }
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            let v4_ok = Shell_NotifyIconW(NIM_SETVERSION, &data) != 0;
            VERSION_4_ACTIVE.store(v4_ok, Ordering::Relaxed);
            Some(Self { data, owned_icon })
        }
    }

    pub fn set_tooltip(&mut self, text: &str) {
        let mut mod_data = self.data;
        mod_data.uFlags = NIF_TIP | NIF_SHOWTIP;
        fill_utf16_buf(&mut mod_data.szTip, text);
        self.data.szTip = mod_data.szTip;
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &mod_data);
        }
    }

    pub fn show_balloon(&mut self, title: &str, body: &str, is_error: bool) {
        let mut mod_data = self.data;
        mod_data.uFlags = NIF_INFO | NIF_TIP | NIF_SHOWTIP;
        mod_data.dwInfoFlags = if is_error { NIIF_ERROR } else { NIIF_INFO };
        fill_utf16_buf(&mut mod_data.szInfoTitle, title);
        fill_utf16_buf(&mut mod_data.szInfo, body);
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &mod_data);
        }
    }

    pub fn menu(&self, busy: bool, exit_when_done: bool) -> Option<UserEvent> {
        let hwnd = self.data.hWnd;
        unsafe {
            let mut cursor: POINT = zeroed();
            if GetCursorPos(&mut cursor) == 0 {
                return None;
            }
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return None;
            }
            AppendMenuW(menu, MF_STRING, 1, w!("Открыть Rika"));
            SetMenuDefaultItem(menu, 1, 0);
            AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            if busy {
                let flag = MF_STRING | if exit_when_done { MF_CHECKED } else { MF_UNCHECKED };
                AppendMenuW(menu, flag, 3, w!("Выйти после завершения"));
                AppendMenuW(menu, MF_GRAYED, 2, w!("Идёт фоновая операция…"));
            } else {
                AppendMenuW(menu, MF_STRING, 2, w!("Выйти"));
            }
            SetForegroundWindow(hwnd);
            let choice = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                cursor.x,
                cursor.y,
                0,
                hwnd,
                std::ptr::null(),
            );
            DestroyMenu(menu);
            PostMessageW(hwnd, WM_NULL, 0, 0);
            match choice {
                1 => Some(UserEvent::Tray(Action::Restore)),
                3 => Some(UserEvent::Tray(Action::ToggleExitWhenDone)),
                // Recheck the close policy on the event loop: new work may have started.
                2 if !busy => Some(UserEvent::Tray(Action::ForceExit)),
                _ => None,
            }
        }
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &self.data);
            RemoveWindowSubclass(self.data.hWnd, Some(subclass), ICON_ID as usize);
            if self.owned_icon && !self.data.hIcon.is_null() {
                DestroyIcon(self.data.hIcon);
            }
        }
    }
}
