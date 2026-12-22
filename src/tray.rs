//! Native Win32 System Tray Icon (`Shell_NotifyIconW`) and Native Popup Menu (`TrackPopupMenu`).

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, PostMessageW, SetForegroundWindow,
    TrackPopupMenu, HICON, HMENU, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, TPM_NONOTIFY,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_NULL,
};

use crate::gdip::destroy_hicon;
use crate::win_utils::to_wide;

pub struct TrayIcon {
    hwnd: HWND,
    uid: u32,
    hicon: HICON,
}

impl TrayIcon {
    pub fn new(hwnd: HWND, uid: u32, callback_msg: u32, tooltip: &str, hicon: HICON) -> Self {
        unsafe {
            let mut nid = NOTIFYICONDATAW::default();
            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = uid;
            nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
            nid.uCallbackMessage = callback_msg;
            nid.hIcon = hicon;

            let wide: Vec<u16> = tooltip.encode_utf16().collect();
            let copy_len = wide.len().min(nid.szTip.len() - 1);
            nid.szTip[..copy_len].copy_from_slice(&wide[..copy_len]);

            let _ = Shell_NotifyIconW(NIM_ADD, &nid);
        }
        Self { hwnd, uid, hicon }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        unsafe {
            let mut nid = NOTIFYICONDATAW::default();
            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = self.hwnd;
            nid.uID = self.uid;
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        }
        destroy_hicon(self.hicon);
    }
}

pub enum TrayMenuEntry {
    Item {
        id: u32,
        label: String,
        checked: bool,
    },
    Separator,
    SubMenu {
        label: String,
        items: Vec<(u32, String, bool)>,
    },
}

/// Displays a native Win32 tray context menu at the cursor position and returns the clicked command ID.
pub fn show_tray_popup_menu(hwnd: HWND, entries: &[TrayMenuEntry]) -> Option<u32> {
    unsafe {
        let hmenu: HMENU = CreatePopupMenu().ok()?;
        let mut submenus: Vec<HMENU> = Vec::new();

        for entry in entries {
            match entry {
                TrayMenuEntry::Item { id, label, checked } => {
                    let w = to_wide(label);
                    let mut flags = MF_STRING;
                    if *checked {
                        flags |= MF_CHECKED;
                    }
                    let _ = AppendMenuW(hmenu, flags, *id as usize, PCWSTR(w.as_ptr()));
                }
                TrayMenuEntry::Separator => {
                    let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
                }
                TrayMenuEntry::SubMenu { label, items } => {
                    if let Ok(sub) = CreatePopupMenu() {
                        for (id, sub_lbl, chk) in items {
                            let sw = to_wide(sub_lbl);
                            let mut flags = MF_STRING;
                            if *chk {
                                flags |= MF_CHECKED;
                            }
                            let _ = AppendMenuW(sub, flags, *id as usize, PCWSTR(sw.as_ptr()));
                        }
                        let lw = to_wide(label);
                        let _ = AppendMenuW(
                            hmenu,
                            MF_POPUP,
                            sub.0 as usize,
                            PCWSTR(lw.as_ptr()),
                        );
                        submenus.push(sub);
                    }
                }
            }
        }

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            hmenu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            pt.x,
            pt.y,
            0,
            hwnd,
            None,
        );
        let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));

        let _ = DestroyMenu(hmenu);
        drop(submenus);

        if cmd.0 > 0 {
            Some(cmd.0 as u32)
        } else {
            None
        }
    }
}
