//! Shared Win32 windowing, DPI, Z-order desktop detection, registry autostart,
//! single-instance mutex, file watching, and local calendar utilities.

#![allow(dead_code)]

use std::ffi::c_void;
use std::path::{Path, PathBuf};

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, BOOL, ERROR_ALREADY_EXISTS, FILETIME, HANDLE, HWND, LPARAM,
    MAX_PATH, RECT, SYSTEMTIME, WPARAM,
};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, ReleaseDC, LOGPIXELSX};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY,
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FILE_NOTIFY_CHANGE_SIZE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    keybd_event, GetAsyncKeyState, KEYEVENTF_KEYUP, VK_CONTROL, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::Shell::{
    SHGetFolderPathW, SHQueryUserNotificationState, ShellExecuteW, CSIDL_COMMON_DESKTOPDIRECTORY,
    CSIDL_DESKTOPDIRECTORY, CSIDL_MYPICTURES, QUNS_BUSY, QUNS_PRESENTATION_MODE,
    QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, FindWindowW, GetClassNameW, GetCursorPos, GetForegroundWindow,
    GetSystemMetrics, GetWindowLongW, GetWindowRect, GetWindowTextLengthW, IsIconic,
    IsWindowVisible, PostMessageW, RegisterWindowMessageW, SendMessageW, SetProcessDPIAware,
    SystemParametersInfoW, GWL_EXSTYLE, HWND_BROADCAST, SM_CXSCREEN, SM_CYSCREEN, SPI_GETWORKAREA,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SW_SHOWNORMAL, WM_COMMAND, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW,
};

use crate::gdip::{PointI, RectI};

pub fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn from_wide_nul(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

pub fn exe_path_string() -> String {
    std::env::current_exe()
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub fn set_dpi_aware() {
    unsafe {
        let _ = SetProcessDPIAware();
    }
}

pub fn get_system_dpi_scale() -> f32 {
    unsafe {
        let hdc = GetDC(HWND::default());
        let dpi_x = GetDeviceCaps(hdc, LOGPIXELSX);
        let _ = ReleaseDC(HWND::default(), hdc);
        if dpi_x > 0 {
            dpi_x as f32 / 96.0
        } else {
            1.0
        }
    }
}

#[inline]
pub fn scale(v: f32, dpi: f32) -> i32 {
    (v * dpi).round() as i32
}

pub fn primary_screen_bounds() -> RectI {
    unsafe {
        let w = GetSystemMetrics(SM_CXSCREEN);
        let h = GetSystemMetrics(SM_CYSCREEN);
        RectI::new(0, 0, w.max(800), h.max(600))
    }
}

pub fn primary_working_area() -> RectI {
    unsafe {
        let mut rc = RECT::default();
        if SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut rc as *mut _ as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
        {
            let w = rc.right - rc.left;
            let h = rc.bottom - rc.top;
            if w > 0 && h > 0 {
                return RectI::new(rc.left, rc.top, w, h);
            }
        }
        primary_screen_bounds()
    }
}

pub fn cursor_pos() -> PointI {
    unsafe {
        let mut pt = windows::Win32::Foundation::POINT::default();
        let _ = GetCursorPos(&mut pt);
        PointI::new(pt.x, pt.y)
    }
}

pub fn any_mouse_button_down() -> bool {
    unsafe {
        (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0
            || (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0
            || (GetAsyncKeyState(VK_MBUTTON.0 as i32) as u16 & 0x8000) != 0
    }
}

pub fn is_ctrl_down() -> bool {
    unsafe { (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 }
}

/// Acquires single-instance named mutex. If another instance is already running,
/// broadcasts `toggle_msg_name` and returns `None`. Otherwise returns `(HANDLE, toggle_msg_id)`.
pub struct SingleInstanceGuard {
    pub handle: HANDLE,
    pub toggle_msg: u32,
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

pub fn acquire_single_instance(mutex_name: &str, toggle_msg_name: &str) -> Option<SingleInstanceGuard> {
    unsafe {
        let msg_w = to_wide(toggle_msg_name);
        let toggle_msg = RegisterWindowMessageW(PCWSTR(msg_w.as_ptr()));
        let mtx_w = to_wide(mutex_name);
        let handle = CreateMutexW(None, true, PCWSTR(mtx_w.as_ptr())).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = PostMessageW(HWND_BROADCAST, toggle_msg, WPARAM(0), LPARAM(0));
            let _ = CloseHandle(handle);
            return None;
        }
        Some(SingleInstanceGuard { handle, toggle_msg })
    }
}

pub fn register_window_message(name: &str) -> u32 {
    let w = to_wide(name);
    unsafe { RegisterWindowMessageW(PCWSTR(w.as_ptr())) }
}

pub fn window_class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    unsafe {
        let n = GetClassNameW(hwnd, &mut buf);
        if n > 0 {
            String::from_utf16_lossy(&buf[..n as usize])
        } else {
            String::new()
        }
    }
}

pub fn get_desktop_host_window() -> HWND {
    unsafe {
        let progman_w = to_wide("Progman");
        let defview_w = to_wide("SHELLDLL_DefView");
        let progman = FindWindowW(PCWSTR(progman_w.as_ptr()), PCWSTR::null()).unwrap_or_default();
        let dv = FindWindowExW(progman, HWND::default(), PCWSTR(defview_w.as_ptr()), PCWSTR::null())
            .unwrap_or_default();
        if !dv.0.is_null() {
            return progman;
        }

        struct Ctx {
            host: HWND,
        }
        let mut ctx = Ctx { host: progman };

        unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let defview_w = [
                b'S' as u16, b'H' as u16, b'E' as u16, b'L' as u16, b'L' as u16, b'D' as u16,
                b'L' as u16, b'L' as u16, b'_' as u16, b'D' as u16, b'e' as u16, b'f' as u16,
                b'V' as u16, b'i' as u16, b'e' as u16, b'w' as u16, 0,
            ];
            let x = FindWindowExW(hwnd, HWND::default(), PCWSTR(defview_w.as_ptr()), PCWSTR::null())
                .unwrap_or_default();
            if !x.0.is_null() {
                let ctx = &mut *(lparam.0 as *mut Ctx);
                ctx.host = hwnd;
                return BOOL(0);
            }
            BOOL(1)
        }

        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut _ as isize));
        ctx.host
    }
}

fn is_shell_or_cloaked_window(hwnd: HWND) -> Option<RectI> {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return None;
        }
        let mut cloaked: i32 = 0;
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as *mut c_void,
            std::mem::size_of::<i32>() as u32,
        )
        .is_ok()
            && cloaked != 0
        {
            return None;
        }

        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex & WS_EX_TOOLWINDOW.0) != 0 || (ex & WS_EX_NOACTIVATE.0) != 0 {
            return None;
        }

        let cls = window_class_name(hwnd);
        if matches!(
            cls.as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "Windows.UI.Core.CoreWindow"
                | "XamlExplorerHostIslandWindow"
        ) {
            return None;
        }

        if GetWindowTextLengthW(hwnd) == 0 {
            return None;
        }

        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err() {
            return None;
        }
        Some(RectI::new(r.left, r.top, r.right - r.left, r.bottom - r.top))
    }
}

/// Returns true ONLY when no normal user app window is open above the Desktop surface.
pub fn is_clean_desktop_visible(ignore1: HWND, ignore2: HWND, screen_w: i32, screen_h: i32) -> bool {
    struct Ctx {
        desk_host: HWND,
        ignore1: HWND,
        ignore2: HWND,
        screen_w: i32,
        screen_h: i32,
        blocked: bool,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut Ctx);
        if hwnd == ctx.desk_host {
            return BOOL(0);
        }
        if hwnd == ctx.ignore1 || hwnd == ctx.ignore2 {
            return BOOL(1);
        }
        let Some(rect) = is_shell_or_cloaked_window(hwnd) else {
            return BOOL(1);
        };
        if rect.width < 180 || rect.height < 140 {
            return BOOL(1);
        }
        if rect.right() <= 20
            || rect.bottom() <= 20
            || rect.left() >= ctx.screen_w - 20
            || rect.top() >= ctx.screen_h - 40
        {
            return BOOL(1);
        }
        ctx.blocked = true;
        BOOL(0)
    }

    let mut ctx = Ctx {
        desk_host: get_desktop_host_window(),
        ignore1,
        ignore2,
        screen_w,
        screen_h,
        blocked: false,
    };
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut _ as isize));
    }
    !ctx.blocked
}

/// Returns true when no open normal app window covers `card_screen_rect` (works with Wallpaper Engine & Win+D).
pub fn is_widget_area_clear(self_hwnd: HWND, card_screen_rect: RectI) -> bool {
    struct Ctx {
        desk_host: HWND,
        self_hwnd: HWND,
        card_rect: RectI,
        covered: bool,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut Ctx);
        if hwnd == ctx.desk_host {
            return BOOL(0);
        }
        if hwnd == ctx.self_hwnd {
            return BOOL(1);
        }
        let Some(rect) = is_shell_or_cloaked_window(hwnd) else {
            return BOOL(1);
        };
        if rect.width < 160 || rect.height < 120 {
            return BOOL(1);
        }
        if rect.intersects(&ctx.card_rect) {
            ctx.covered = true;
            return BOOL(0);
        }
        BOOL(1)
    }

    let mut ctx = Ctx {
        desk_host: get_desktop_host_window(),
        self_hwnd,
        card_rect: card_screen_rect,
        covered: false,
    };
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut _ as isize));
    }
    !ctx.covered
}

/// Returns true during fullscreen games (D3D/OpenGL/borderless) or fullscreen video (YouTube/Twitch/VLC).
pub fn is_fullscreen_game_or_video_active(ignore1: HWND, ignore2: HWND) -> bool {
    unsafe {
        if let Ok(quns) = SHQueryUserNotificationState() {
            if quns == QUNS_BUSY
                || quns == QUNS_RUNNING_D3D_FULL_SCREEN
                || quns == QUNS_PRESENTATION_MODE
            {
                return true;
            }
        }

        let fg = GetForegroundWindow();
        if fg.0.is_null() || fg == ignore1 || fg == ignore2 {
            return false;
        }
        let cls = window_class_name(fg);
        if matches!(
            cls.as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        ) {
            return false;
        }
        let mut r = RECT::default();
        if GetWindowRect(fg, &mut r).is_err() {
            return false;
        }
        let mon = primary_screen_bounds();
        r.left <= mon.left() + 2
            && r.top <= mon.top() + 2
            && r.right >= mon.right() - 2
            && r.bottom >= mon.bottom() - 2
    }
}

pub fn toggle_classic_desktop_icons() {
    unsafe {
        let progman_w = to_wide("Progman");
        let defview_w = to_wide("SHELLDLL_DefView");
        let progman = FindWindowW(PCWSTR(progman_w.as_ptr()), PCWSTR::null()).unwrap_or_default();
        let mut dv =
            FindWindowExW(progman, HWND::default(), PCWSTR(defview_w.as_ptr()), PCWSTR::null())
                .unwrap_or_default();
        if dv.0.is_null() {
            struct Ctx {
                dv: HWND,
            }
            let mut ctx = Ctx {
                dv: HWND::default(),
            };
            unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
                let defview_w = [
                    b'S' as u16, b'H' as u16, b'E' as u16, b'L' as u16, b'L' as u16, b'D' as u16,
                    b'L' as u16, b'L' as u16, b'_' as u16, b'D' as u16, b'e' as u16, b'f' as u16,
                    b'V' as u16, b'i' as u16, b'e' as u16, b'w' as u16, 0,
                ];
                let x = FindWindowExW(
                    hwnd,
                    HWND::default(),
                    PCWSTR(defview_w.as_ptr()),
                    PCWSTR::null(),
                )
                .unwrap_or_default();
                if !x.0.is_null() {
                    let ctx = &mut *(lparam.0 as *mut Ctx);
                    ctx.dv = x;
                    return BOOL(0);
                }
                BOOL(1)
            }
            let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut _ as isize));
            dv = ctx.dv;
        }
        if !dv.0.is_null() {
            let _ = SendMessageW(dv, WM_COMMAND, WPARAM(0x7402), LPARAM(0));
        }
    }
}

// --- Registry Helpers ---

const RUN_REG_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

pub fn reg_read_hkcu_string(subkey: &str, value_name: &str) -> Option<String> {
    unsafe {
        let sk = to_wide(subkey);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sk.as_ptr()), 0, KEY_READ, &mut hkey).is_err() {
            return None;
        }
        let vn = to_wide(value_name);
        let mut val_type = REG_VALUE_TYPE::default();
        let mut byte_len: u32 = 0;
        let res = RegQueryValueExW(
            hkey,
            PCWSTR(vn.as_ptr()),
            None,
            Some(&mut val_type),
            None,
            Some(&mut byte_len),
        );
        if res.is_err() || byte_len == 0 {
            let _ = RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u16; ((byte_len as usize) + 1) / 2 + 1];
        let mut actual = (buf.len() * 2) as u32;
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(vn.as_ptr()),
            None,
            Some(&mut val_type),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut actual),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if ok {
            Some(from_wide_nul(&buf))
        } else {
            None
        }
    }
}

pub fn is_startup_enabled(value_name: &str) -> bool {
    reg_read_hkcu_string(RUN_REG_KEY, value_name).is_some()
}

pub fn set_startup_enabled(value_name: &str, enable: bool) {
    unsafe {
        let sk = to_wide(RUN_REG_KEY);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sk.as_ptr()), 0, KEY_WRITE, &mut hkey).is_err()
        {
            return;
        }
        let vn = to_wide(value_name);
        if enable {
            let exe = exe_path_string();
            if !exe.is_empty() {
                let quoted = format!("\"{}\"", exe);
                let data_w = to_wide(&quoted);
                let bytes = std::slice::from_raw_parts(
                    data_w.as_ptr() as *const u8,
                    data_w.len() * 2,
                );
                let _ = RegSetValueExW(hkey, PCWSTR(vn.as_ptr()), 0, REG_SZ, Some(bytes));
            }
        } else {
            let _ = RegDeleteValueW(hkey, PCWSTR(vn.as_ptr()));
        }
        let _ = RegCloseKey(hkey);
    }
}

// --- Media Key & Shell Launch Helpers ---

pub const VK_MEDIA_NEXT_TRACK: u8 = 0xB0;
pub const VK_MEDIA_PREV_TRACK: u8 = 0xB1;
pub const VK_MEDIA_PLAY_PAUSE: u8 = 0xB3;

pub fn send_media_key(vk: u8) {
    unsafe {
        keybd_event(vk, 0, Default::default(), 0);
        keybd_event(vk, 0, KEYEVENTF_KEYUP, 0);
    }
}

pub fn special_folder(csidl: u32) -> Option<PathBuf> {
    unsafe {
        let mut buf = [0u16; MAX_PATH as usize];
        if SHGetFolderPathW(HWND::default(), csidl as i32, HANDLE::default(), 0, &mut buf).is_ok()
        {
            let s = from_wide_nul(&buf);
            if !s.is_empty() {
                return Some(PathBuf::from(s));
            }
        }
        None
    }
}

pub fn user_desktop_dir() -> Option<PathBuf> {
    special_folder(CSIDL_DESKTOPDIRECTORY)
}

pub fn public_desktop_dir() -> Option<PathBuf> {
    special_folder(CSIDL_COMMON_DESKTOPDIRECTORY)
}

pub fn my_pictures_dir() -> Option<PathBuf> {
    special_folder(CSIDL_MYPICTURES)
}

pub fn shell_launch_item(path: &str, as_admin: bool) {
    if path.is_empty() {
        return;
    }
    if path.starts_with("::") {
        let _ = std::process::Command::new("explorer.exe").arg(path).spawn();
        return;
    }
    unsafe {
        let verb = to_wide(if as_admin { "runas" } else { "open" });
        let file = to_wide(path);
        let work_dir = Path::new(path)
            .parent()
            .filter(|d| d.exists())
            .map(|d| to_wide(&d.to_string_lossy()));
        let dir_ptr = work_dir
            .as_ref()
            .map(|w| PCWSTR(w.as_ptr()))
            .unwrap_or(PCWSTR::null());
        let _ = ShellExecuteW(
            HWND::default(),
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            dir_ptr,
            SW_SHOWNORMAL,
        );
    }
}

pub fn shell_open_uri(uri: &str) {
    unsafe {
        let verb = to_wide("open");
        let file = to_wide(uri);
        let _ = ShellExecuteW(
            HWND::default(),
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn shell_select_in_explorer(path: &str) {
    let arg = format!("/select,\"{}\"", path);
    let _ = std::process::Command::new("explorer.exe").arg(arg).spawn();
}

/// Spawns a quiet background directory watcher thread using `ReadDirectoryChangesW`
/// and posts `notify_msg` to `hwnd` whenever files/folders change.
pub fn spawn_dir_watcher(dir: PathBuf, hwnd_val: isize, notify_msg: u32, include_writes: bool) {
    if !dir.exists() {
        return;
    }
    std::thread::spawn(move || unsafe {
        let path_w = to_wide(&dir.to_string_lossy());
        let Ok(handle) = CreateFileW(
            PCWSTR(path_w.as_ptr()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            HANDLE::default(),
        ) else {
            return;
        };
        if handle.is_invalid() {
            return;
        }
        let mut filter = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME;
        if include_writes {
            filter |= FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE;
        }
        let mut buf = vec![0u8; 4096];
        loop {
            let mut bytes_ret: u32 = 0;
            let ok = ReadDirectoryChangesW(
                handle,
                buf.as_mut_ptr() as *mut c_void,
                buf.len() as u32,
                false,
                filter,
                Some(&mut bytes_ret),
                None,
                None,
            )
            .is_ok();
            if !ok || bytes_ret == 0 {
                break;
            }
            let hwnd = HWND(hwnd_val as *mut c_void);
            let _ = PostMessageW(hwnd, notify_msg, WPARAM(0), LPARAM(0));
        }
        let _ = CloseHandle(handle);
    });
}

// --- Local Date/Time & Week Calendar ---

#[derive(Clone, Copy, Debug)]
pub struct LocalClock {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub day_of_week: u16, // 0=Sunday .. 6=Saturday
    pub hour: u16,
    pub minute: u16,
}

impl LocalClock {
    pub fn now() -> Self {
        unsafe {
            let st: SYSTEMTIME = GetLocalTime();
            Self {
                year: st.wYear,
                month: st.wMonth,
                day: st.wDay,
                day_of_week: st.wDayOfWeek,
                hour: st.wHour,
                minute: st.wMinute,
            }
        }
    }

    pub fn hh_mm(&self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }

    pub fn uk_date_label(&self) -> String {
        const DAYS_UK: [&str; 7] = [
            "Неділя",
            "Понеділок",
            "Вівторок",
            "Середа",
            "Четвер",
            "П'ятниця",
            "Субота",
        ];
        const MONTHS_UK: [&str; 13] = [
            "", "січ.", "лют.", "бер.", "квіт.", "трав.", "черв.", "лип.", "серп.", "вер.",
            "жовт.", "лист.", "груд.",
        ];
        let d_idx = (self.day_of_week as usize).min(6);
        let m_idx = (self.month as usize).min(12);
        format!("{}, {} {}", DAYS_UK[d_idx], self.day, MONTHS_UK[m_idx])
    }

    /// Returns `(day_of_month, is_today)` for Monday..Sunday of the current week.
    pub fn week_days_mon_to_sun(&self) -> [(u16, bool); 7] {
        unsafe {
            let st = SYSTEMTIME {
                wYear: self.year,
                wMonth: self.month,
                wDayOfWeek: self.day_of_week,
                wDay: self.day,
                wHour: 12,
                wMinute: 0,
                wSecond: 0,
                wMilliseconds: 0,
            };
            let mut ft = FILETIME::default();
            let _ = SystemTimeToFileTime(&st, &mut ft);
            let ticks_today = ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);
            let one_day: u64 = 86_400 * 10_000_000;
            let dow_mon0 = ((self.day_of_week as u64) + 6) % 7; // Mon=0..Sun=6
            let monday_ticks = ticks_today.saturating_sub(dow_mon0 * one_day);

            let mut out = [(1u16, false); 7];
            for i in 0..7u64 {
                let t = monday_ticks + i * one_day;
                let cur_ft = FILETIME {
                    dwLowDateTime: (t & 0xFFFF_FFFF) as u32,
                    dwHighDateTime: (t >> 32) as u32,
                };
                let mut cur_st = SYSTEMTIME::default();
                let _ = FileTimeToSystemTime(&cur_ft, &mut cur_st);
                let is_today = cur_st.wYear == self.year
                    && cur_st.wMonth == self.month
                    && cur_st.wDay == self.day;
                out[i as usize] = (cur_st.wDay, is_today);
            }
            out
        }
    }
}

/// Converts a C# `DateTime.Now.Ticks` style timestamp for unique lockscreen filenames.
pub fn unix_millis_stamp() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

#[allow(unused)]
pub fn pwstr_to_string(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe {
        let mut len = 0usize;
        while *p.0.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p.0, len))
    }
}
