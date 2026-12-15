//! Notification-area icon for the single Tao window. Only present while hidden.
use super::UserEvent;
use std::mem::{size_of, zeroed};
use std::sync::OnceLock;
use tao::event_loop::EventLoopProxy;
use tao::platform::windows::WindowExtWindows;
use tao::window::Window;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::UI::Shell::{
    DefSubclassProc, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE,
    NIM_SETVERSION, NIN_SELECT, NINF_KEY, NOTIFYICON_VERSION_4, NOTIFYICONDATAW,
    RemoveWindowSubclass, SetWindowSubclass, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, HICON, ICON_BIG, ICON_SMALL,
    MF_GRAYED, MF_STRING, PostMessageW, RegisterWindowMessageW, SendMessageW, SetForegroundWindow,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP, WM_CONTEXTMENU, WM_GETICON,
    WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP,
};
use windows_sys::w;

const CALLBACK: u32 = WM_APP + 17;
const ICON_ID: u32 = 1;
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;

// No borrowed pointers in a re-entrant Win32 callback. Rika creates one event loop.
static PROXY: OnceLock<EventLoopProxy<UserEvent>> = OnceLock::new();

#[derive(Debug)]
pub enum Action {
    Restore,
    Menu,
}

unsafe extern "system" fn subclass(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    taskbar_created: usize,
) -> LRESULT {
    let action = if msg as usize == taskbar_created {
        // Explorer restarted, so the icon is gone. Never strand a hidden window.
        Action::Restore
    } else if msg == CALLBACK {
        // v4 uses the high word for uID. Also handle the legacy shell fallback.
        match lparam as u32 & 0xffff {
            NIN_SELECT | NIN_KEYSELECT | WM_LBUTTONUP => Action::Restore,
            WM_CONTEXTMENU | WM_RBUTTONUP => Action::Menu,
            _ => return 0,
        }
    } else {
        return unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
    };
    if let Some(proxy) = PROXY.get() {
        let _ = proxy.send_event(UserEvent::Tray(action));
    }
    0
}

pub struct Icon(NOTIFYICONDATAW);

impl Icon {
    pub fn add(window: &Window, proxy: &EventLoopProxy<UserEvent>) -> Option<Self> {
        PROXY.get_or_init(|| proxy.clone());
        let hwnd = window.hwnd() as HWND;
        // The icon is borrowed from the window and must not be destroyed here.
        unsafe {
            let mut data: NOTIFYICONDATAW = zeroed();
            data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            data.hWnd = hwnd;
            data.uID = ICON_ID;
            data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
            data.uCallbackMessage = CALLBACK;
            data.hIcon = SendMessageW(hwnd, WM_GETICON, ICON_SMALL as usize, 0) as HICON;
            if data.hIcon.is_null() {
                data.hIcon = SendMessageW(hwnd, WM_GETICON, ICON_BIG as usize, 0) as HICON;
            }
            let mut tip = [0; 128];
            for (dst, ch) in tip.iter_mut().zip("Rika — открыть окно".encode_utf16()) {
                *dst = ch;
            }
            data.szTip = tip;
            let created = RegisterWindowMessageW(w!("TaskbarCreated"));
            if data.hIcon.is_null()
                || created == 0
                || SetWindowSubclass(hwnd, Some(subclass), ICON_ID as usize, created as usize) == 0
            {
                return None;
            }
            if Shell_NotifyIconW(NIM_ADD, &data) == 0 {
                RemoveWindowSubclass(hwnd, Some(subclass), ICON_ID as usize);
                return None;
            }
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            Shell_NotifyIconW(NIM_SETVERSION, &data);
            Some(Self(data))
        }
    }

    pub fn menu(&self, busy: bool) -> Option<UserEvent> {
        let hwnd = self.0.hWnd;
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
            if busy {
                AppendMenuW(menu, MF_GRAYED, 2, w!("Выйти (идёт операция)"));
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
                // Recheck the close policy on the event loop: new work may have started.
                2 if !busy => Some(UserEvent::WindowAction("win_close".into())),
                _ => None,
            }
        }
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &self.0);
            RemoveWindowSubclass(self.0.hWnd, Some(subclass), ICON_ID as usize);
        }
    }
}
