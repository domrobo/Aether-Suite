//! Shared Win32 windowing, Per-Monitor DPI v2, multi-monitor enumeration, DWM Acrylic blur,
//! Z-order desktop detection, Explorer context menu, Recycle Bin, file dialogs, registry autostart,
//! single-instance mutex, file watching, hotkey formatting, and calendar utilities.

#![allow(dead_code)]

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, BOOL, ERROR_ALREADY_EXISTS, FILETIME, HANDLE, HWND, LPARAM,
    MAX_PATH, POINT, RECT, SYSTEMTIME, WAIT_OBJECT_0, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CLOAKED,
    DWMWA_COLOR_NONE, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_DONOTROUND,
};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EnumDisplayMonitors, GetDC,
    GetDeviceCaps, GetMonitorInfoW, MonitorFromPoint, ReleaseDC, SelectObject, SetStretchBltMode,
    SetWindowRgn, StretchBlt, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, COLORONCOLOR, DIB_RGB_COLORS,
    HDC, HMONITOR, HRGN, LOGPIXELSX, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST, SRCCOPY,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, MoveFileExW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_DIR_NAME,
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, MOVEFILE_REPLACE_EXISTING,
    MOVEFILE_WRITE_THROUGH, OPEN_EXISTING,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED,
};
use windows::Win32::System::IO::{CancelIo, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, ResetEvent, SetEvent, WaitForMultipleObjects, INFINITE,
};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime};
use windows::Win32::UI::HiDpi::{
    GetDpiForMonitor, GetDpiForWindow, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    keybd_event, GetAsyncKeyState, KEYEVENTF_KEYUP, VK_CONTROL, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
    VK_SHIFT,
};
use windows::Win32::UI::Shell::Common::{COMDLG_FILTERSPEC, ITEMIDLIST};
use windows::Win32::UI::Shell::{
    FileOpenDialog, FileSaveDialog, IContextMenu, IFileOpenDialog, IFileSaveDialog, IShellFolder,
    SHBindToParent, SHFileOperationW, SHGetFolderPathW, SHParseDisplayName,
    SHQueryUserNotificationState, ShellExecuteW, CMF_NORMAL, CMINVOKECOMMANDINFO,
    CSIDL_COMMON_DESKTOPDIRECTORY, CSIDL_DESKTOPDIRECTORY, CSIDL_MYPICTURES, FOF_ALLOWUNDO,
    FOF_NOCONFIRMATION, FOF_SILENT, FO_DELETE, QUNS_PRESENTATION_MODE,
    QUNS_RUNNING_D3D_FULL_SCREEN, SHFILEOPSTRUCTW, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyMenu, EnumChildWindows, EnumWindows, FindWindowExW, FindWindowW,
    GetClassNameW, GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindowLongW,
    GetWindowRect, GetWindowTextLengthW, IsIconic, IsWindowVisible, IsZoomed, PostMessageW,
    RegisterWindowMessageW, SendMessageW, SetForegroundWindow, SetProcessDPIAware,
    SystemParametersInfoW, TrackPopupMenu, GWL_EXSTYLE, GWL_STYLE, SM_CXSCREEN, SM_CYSCREEN,
    SPI_GETDESKWALLPAPER, SPI_GETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SW_SHOWNORMAL,
    TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_COMMAND, WM_NULL, WS_CAPTION,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_THICKFRAME,
};

use crate::gdip::{Bitmap, Graphics, LayeredSurface, PointI, RectI};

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

// --- Per-Monitor DPI v2 & Multi-Monitor ---

pub fn set_dpi_aware() {
    unsafe {
        if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_err() {
            let _ = SetProcessDPIAware();
        }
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

pub fn get_window_dpi_scale(hwnd: HWND) -> f32 {
    if hwnd.0.is_null() {
        return get_system_dpi_scale();
    }
    unsafe {
        let d = GetDpiForWindow(hwnd);
        if d > 0 {
            d as f32 / 96.0
        } else {
            get_system_dpi_scale()
        }
    }
}

#[inline]
pub fn scale(v: f32, dpi: f32) -> i32 {
    (v * dpi).round() as i32
}

#[derive(Clone, Debug)]
pub struct MonitorInfo {
    pub index: usize,
    pub bounds: RectI,
    pub work_area: RectI,
    pub dpi_scale: f32,
    pub is_primary: bool,
    pub hmon_raw: isize,
}

fn monitor_info_from_hmon(hmon: HMONITOR, index: usize) -> Option<MonitorInfo> {
    unsafe {
        let mut mi = MONITORINFOEXW::default();
        mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if !GetMonitorInfoW(hmon, &mut mi.monitorInfo).as_bool() {
            return None;
        }
        let r = mi.monitorInfo.rcMonitor;
        let w = mi.monitorInfo.rcWork;
        let mut dpi_x: u32 = 96;
        let mut dpi_y: u32 = 96;
        let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
        let dpi_scale = if dpi_x > 0 {
            dpi_x as f32 / 96.0
        } else {
            get_system_dpi_scale()
        };
        Some(MonitorInfo {
            index,
            bounds: RectI::new(r.left, r.top, r.right - r.left, r.bottom - r.top),
            work_area: RectI::new(w.left, w.top, w.right - w.left, w.bottom - w.top),
            dpi_scale,
            is_primary: (mi.monitorInfo.dwFlags & 1) != 0,
            hmon_raw: hmon.0 as isize,
        })
    }
}

pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    unsafe extern "system" fn enum_proc(
        hmon: HMONITOR,
        _hdc: HDC,
        _lprc: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let list = &mut *(lparam.0 as *mut Vec<MonitorInfo>);
        let idx = list.len();
        if let Some(info) = monitor_info_from_hmon(hmon, idx) {
            list.push(info);
        }
        BOOL(1)
    }

    let mut list: Vec<MonitorInfo> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(enum_proc),
            LPARAM(&mut list as *mut _ as isize),
        );
    }
    if list.is_empty() {
        list.push(MonitorInfo {
            index: 0,
            bounds: primary_screen_bounds(),
            work_area: primary_working_area(),
            dpi_scale: get_system_dpi_scale(),
            is_primary: true,
            hmon_raw: 0,
        });
    } else {
        // Put primary monitor first at index 0 for predictable numbering (Monitor0 = primary)
        if let Some(pos) = list.iter().position(|m| m.is_primary) {
            if pos > 0 {
                let prim = list.remove(pos);
                list.insert(0, prim);
            }
        }
        for (i, m) in list.iter_mut().enumerate() {
            m.index = i;
        }
    }
    list
}

/// Resolves target monitor:
/// - `target_idx < 0` (`-1`): monitor currently under the mouse cursor
/// - `target_idx >= 0`: specific monitor index (clamped to available monitors, 0 = primary)
pub fn resolve_target_monitor(target_idx: i32) -> MonitorInfo {
    let mons = enumerate_monitors();
    if target_idx < 0 {
        let pt = cursor_pos();
        let hmon = unsafe {
            MonitorFromPoint(POINT { x: pt.x, y: pt.y }, MONITOR_DEFAULTTONEAREST)
        };
        if let Some(found) = mons.iter().find(|m| m.hmon_raw == hmon.0 as isize) {
            return found.clone();
        }
        return mons[0].clone();
    }
    let idx = (target_idx as usize).min(mons.len().saturating_sub(1));
    mons[idx].clone()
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

// --- Hardware DWM Acrylic / BlurBehind ---

#[repr(C)]
struct AccentPolicy {
    accent_state: u32,
    accent_flags: u32,
    gradient_color: u32,
    animation_id: u32,
}

#[repr(C)]
struct WindowCompositionAttribData {
    attrib: u32,
    pv_data: *mut c_void,
    cb_data: usize,
}

type SetWindowCompositionAttributeFn =
    unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> BOOL;

/// Enforces clean frameless `WS_EX_LAYERED` DWM state on Windows 11 (suppresses DWM outer borders,
/// disables legacy `SetWindowCompositionAttribute` Acrylic which bleeds outside rounded layered cards,
/// and clears any window region so soft GDI+ drop shadows render cleanly).
/// Actual frosted glass blur is rendered in-app via `FrostedBackdrop` clipped to the exact rounded card path.
pub fn apply_window_blur(hwnd: HWND, _enabled: bool, _acrylic: bool, _tint_alpha: u8) {
    apply_window_blur_clipped(hwnd, false, false, 0, None);
}

pub fn apply_window_blur_clipped(
    hwnd: HWND,
    _enabled: bool,
    _acrylic: bool,
    _tint_alpha: u8,
    _clip_round_rect: Option<(RectI, i32)>,
) {
    if hwnd.0.is_null() {
        return;
    }
    unsafe {
        let pref = DWMWCP_DONOTROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const c_void,
            std::mem::size_of_val(&pref) as u32,
        );
        let no_border = DWMWA_COLOR_NONE;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &no_border as *const _ as *const c_void,
            std::mem::size_of_val(&no_border) as u32,
        );
        let _ = SetWindowRgn(hwnd, HRGN::default(), true);

        let user32_w = to_wide("user32.dll");
        let Ok(hmod) = GetModuleHandleW(PCWSTR(user32_w.as_ptr())) else {
            return;
        };
        let proc_name = b"SetWindowCompositionAttribute\0";
        let Some(fp) = GetProcAddress(hmod, windows::core::PCSTR(proc_name.as_ptr())) else {
            return;
        };
        let set_wca: SetWindowCompositionAttributeFn = std::mem::transmute(fp);
        let mut policy = AccentPolicy {
            accent_state: 0, // ACCENT_DISABLED
            accent_flags: 0,
            gradient_color: 0,
            animation_id: 0,
        };
        let mut data = WindowCompositionAttribData {
            attrib: 19, // WCA_ACCENT_POLICY
            pv_data: &mut policy as *mut _ as *mut c_void,
            cb_data: std::mem::size_of::<AccentPolicy>(),
        };
        let _ = set_wca(hwnd, &mut data);
    }
}

/// Pure-Rust real-time Gaussian Mica / Frosted Wallpaper backdrop engine for `WS_EX_LAYERED` windows.
/// Captures a 1/5-scale snapshot of the clean desktop wallpaper layer (`WorkerW` / `Progman` /
/// `SPI_GETDESKWALLPAPER` — never foreground apps like Discord or browsers) and runs a 2-pass
/// separable O(W*H) Gaussian box blur (~1–2 ms), rendering pixel-perfect rounded frosted glass
/// with zero DWM rectangular bleed, full drop shadows, and zero window hide/flash.
pub struct FrostedBackdrop {
    mon_bounds: RectI,
    w: i32,
    h: i32,
    raw_bgra: Vec<u32>,
    blur_buf: Vec<u32>,
    blur_tmp: Vec<u32>,
    blurred_bmp: Option<Bitmap>,
    last_radius: i32,
}

fn compute_wallpaper_crop(win_rc: RECT, mon: RectI) -> Option<(i32, i32, i32, i32)> {
    let win_w = win_rc.right - win_rc.left;
    let win_h = win_rc.bottom - win_rc.top;
    if win_w < 64 || win_h < 64 || win_w > 16384 || win_h > 16384 {
        return None;
    }
    if mon.x >= win_rc.right
        || mon.x + mon.width <= win_rc.left
        || mon.y >= win_rc.bottom
        || mon.y + mon.height <= win_rc.top
    {
        return None;
    }
    let src_x = (mon.x - win_rc.left).clamp(0, win_w - 1);
    let src_y = (mon.y - win_rc.top).clamp(0, win_h - 1);
    let src_w = mon.width.min(win_w - src_x).max(1);
    let src_h = mon.height.min(win_h - src_y).max(1);
    Some((src_x, src_y, src_w, src_h))
}

fn has_non_black_pixels(bgra: &[u32]) -> bool {
    if bgra.is_empty() {
        return false;
    }
    let step = (bgra.len() / 128).max(1);
    let mut i = 0;
    while i < bgra.len() {
        let px = bgra[i];
        let r = (px >> 16) & 0xFF;
        let g = (px >> 8) & 0xFF;
        let b = px & 0xFF;
        if r > 4 || g > 4 || b > 4 {
            return true;
        }
        i += step;
    }
    false
}

/// Finds Windows desktop wallpaper layer HWNDs in priority order (excluding foreground apps
/// and preferring icon-free `WorkerW` over `Progman`):
/// 1. Visible child `WorkerW` under `Progman` (Windows 11 24H2+ / Wallpaper Engine live layer).
/// 2. Visible top-level `WorkerW` immediately behind the `SHELLDLL_DefView` host (Win10 / Win11 21H2–23H2).
/// 3. Visible `Progman` fallback.
fn find_wallpaper_layer_candidates() -> Vec<HWND> {
    unsafe fn class_eq(hwnd: HWND, expected: &str) -> bool {
        let mut buf = [0u16; 64];
        let len = GetClassNameW(hwnd, &mut buf);
        if len <= 0 {
            return false;
        }
        String::from_utf16_lossy(&buf[..len as usize]) == expected
    }

    let mut out: Vec<HWND> = Vec::with_capacity(4);
    let push_unique = |list: &mut Vec<HWND>, h: HWND| {
        if !h.0.is_null() && !list.iter().any(|x| x.0 == h.0) {
            list.push(h);
        }
    };

    unsafe {
        let progman_w = to_wide("Progman");
        let workerw_w = to_wide("WorkerW");
        let defview_w = to_wide("SHELLDLL_DefView");

        let progman = FindWindowW(PCWSTR(progman_w.as_ptr()), PCWSTR::null()).unwrap_or_default();

        // 1. Windows 11 24H2+: visible child WorkerW inside Progman (holds Wallpaper Engine & desktop wallpaper without icons)
        if !progman.0.is_null() && IsWindowVisible(progman).as_bool() {
            unsafe extern "system" fn child_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
                let list = &mut *(lparam.0 as *mut Vec<HWND>);
                if IsWindowVisible(hwnd).as_bool() && class_eq(hwnd, "WorkerW") {
                    list.push(hwnd);
                }
                BOOL(1)
            }
            let mut children: Vec<HWND> = Vec::new();
            let _ = EnumChildWindows(
                progman,
                Some(child_proc),
                LPARAM(&mut children as *mut _ as isize),
            );
            for ch in children {
                push_unique(&mut out, ch);
            }
        }

        // 2. Windows 10 / 11 21H2-23H2: top-level WorkerW behind the WorkerW hosting SHELLDLL_DefView
        struct DefViewCtx {
            defview_w: *const u16,
            workerw_w: *const u16,
            found: HWND,
        }
        unsafe extern "system" fn top_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let ctx = &mut *(lparam.0 as *mut DefViewCtx);
            let dv = FindWindowExW(hwnd, HWND::default(), PCWSTR(ctx.defview_w), PCWSTR::null())
                .unwrap_or_default();
            if !dv.0.is_null() {
                let behind = FindWindowExW(
                    HWND::default(),
                    hwnd,
                    PCWSTR(ctx.workerw_w),
                    PCWSTR::null(),
                )
                .unwrap_or_default();
                if !behind.0.is_null() && IsWindowVisible(behind).as_bool() {
                    ctx.found = behind;
                    return BOOL(0);
                }
            }
            BOOL(1)
        }
        let mut ctx = DefViewCtx {
            defview_w: defview_w.as_ptr(),
            workerw_w: workerw_w.as_ptr(),
            found: HWND::default(),
        };
        let _ = EnumWindows(Some(top_proc), LPARAM(&mut ctx as *mut _ as isize));
        if !ctx.found.0.is_null() {
            push_unique(&mut out, ctx.found);
        }

        // 3. Progman itself as final window-layer fallback
        if !progman.0.is_null() && IsWindowVisible(progman).as_bool() {
            push_unique(&mut out, progman);
        }
    }

    out
}

fn try_capture_wallpaper_hwnd(hwnd: HWND, mon: RectI, w: i32, h: i32) -> Option<Vec<u32>> {
    const PW_RENDERFULLCONTENT: u32 = 0x0000_0002;
    #[link(name = "user32")]
    extern "system" {
        fn PrintWindow(hwnd: HWND, hdc_blt: HDC, n_flags: u32) -> i32;
    }

    unsafe {
        let mut win_rc = RECT::default();
        if GetWindowRect(hwnd, &mut win_rc).is_err() {
            return None;
        }
        let (src_x, src_y, src_w, src_h) = compute_wallpaper_crop(win_rc, mon)?;
        let win_w = win_rc.right - win_rc.left;
        let win_h = win_rc.bottom - win_rc.top;

        let screen_dc = GetDC(HWND::default());
        if screen_dc.0.is_null() {
            return None;
        }
        let full_dc = CreateCompatibleDC(screen_dc);
        let small_dc = CreateCompatibleDC(screen_dc);
        if full_dc.0.is_null() || small_dc.0.is_null() {
            if !full_dc.0.is_null() {
                let _ = DeleteDC(full_dc);
            }
            if !small_dc.0.is_null() {
                let _ = DeleteDC(small_dc);
            }
            let _ = ReleaseDC(HWND::default(), screen_dc);
            return None;
        }

        let mut full_bmi = BITMAPINFO::default();
        full_bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: win_w,
            biHeight: -win_h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let mut full_bits: *mut c_void = null_mut();
        let full_bmp = CreateDIBSection(full_dc, &full_bmi, DIB_RGB_COLORS, &mut full_bits, None, 0);

        let mut small_bmi = BITMAPINFO::default();
        small_bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let mut small_bits: *mut c_void = null_mut();
        let small_bmp =
            CreateDIBSection(small_dc, &small_bmi, DIB_RGB_COLORS, &mut small_bits, None, 0);

        let mut captured: Option<Vec<u32>> = None;
        if let (Ok(fb), Ok(sb)) = (&full_bmp, &small_bmp) {
            if !fb.is_invalid() && !sb.is_invalid() && !full_bits.is_null() && !small_bits.is_null()
            {
                let old_full = SelectObject(full_dc, *fb);
                let old_small = SelectObject(small_dc, *sb);
                let printed = PrintWindow(hwnd, full_dc, PW_RENDERFULLCONTENT) != 0
                    || PrintWindow(hwnd, full_dc, 0) != 0;
                if printed {
                    let _ = SetStretchBltMode(small_dc, COLORONCOLOR);
                    if StretchBlt(
                        small_dc, 0, 0, w, h, full_dc, src_x, src_y, src_w, src_h, SRCCOPY,
                    )
                    .as_bool()
                    {
                        let count = (w as usize) * (h as usize);
                        let src = std::slice::from_raw_parts(small_bits as *const u32, count);
                        let mut out = Vec::with_capacity(count);
                        for &px in src {
                            out.push(px | 0xFF00_0000);
                        }
                        if has_non_black_pixels(&out) {
                            captured = Some(out);
                        }
                    }
                }
                let _ = SelectObject(small_dc, old_small);
                let _ = SelectObject(full_dc, old_full);
            }
        }
        if let Ok(fb) = full_bmp {
            if !fb.is_invalid() {
                let _ = DeleteObject(fb);
            }
        }
        if let Ok(sb) = small_bmp {
            if !sb.is_invalid() {
                let _ = DeleteObject(sb);
            }
        }

        let _ = DeleteDC(small_dc);
        let _ = DeleteDC(full_dc);
        let _ = ReleaseDC(HWND::default(), screen_dc);
        captured
    }
}

fn try_capture_spi_wallpaper_file(w: i32, h: i32) -> Option<Vec<u32>> {
    let mut path_buf = [0u16; 520];
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            path_buf.len() as u32,
            Some(path_buf.as_mut_ptr() as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
    };
    if !ok {
        return None;
    }
    let wp_path = from_wide_nul(&path_buf);
    let trimmed = wp_path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = Path::new(trimmed);
    if !path.is_file() {
        return None;
    }
    let max_dim = (w.max(h) * 2).clamp(512, 1280);
    let (bmp, _, _) = Bitmap::from_file_scaled(path, max_dim)?;
    let surf = LayeredSurface::new(w, h)?;
    if let Some(g) = surf.graphics() {
        g.clear_transparent_and_setup();
        let bw = bmp.width().max(1) as f64;
        let bh = bmp.height().max(1) as f64;
        let sc = (w as f64 / bw).max(h as f64 / bh);
        let dw = (bw * sc).round() as i32;
        let dh = (bh * sc).round() as i32;
        let dx = (w - dw) / 2;
        let dy = (h - dh) / 2;
        g.draw_image_rect(&bmp, RectI::new(dx, dy, dw, dh));
    }
    let mut out = Vec::with_capacity((w as usize) * (h as usize));
    for &px in surf.pixels() {
        out.push(px | 0xFF00_0000);
    }
    Some(out)
}

fn solid_desktop_color_bgra() -> u32 {
    const COLOR_DESKTOP: i32 = 1;
    #[link(name = "user32")]
    extern "system" {
        fn GetSysColor(n_index: i32) -> u32;
    }
    let cr = unsafe { GetSysColor(COLOR_DESKTOP) };
    let r = cr & 0xFF;
    let g = (cr >> 8) & 0xFF;
    let b = (cr >> 16) & 0xFF;
    0xFF00_0000 | (r << 16) | (g << 8) | b
}

impl Default for FrostedBackdrop {
    fn default() -> Self {
        Self::new()
    }
}

impl FrostedBackdrop {
    pub fn new() -> Self {
        Self {
            mon_bounds: RectI::empty(),
            w: 0,
            h: 0,
            raw_bgra: Vec::new(),
            blur_buf: Vec::new(),
            blur_tmp: Vec::new(),
            blurred_bmp: None,
            last_radius: -1,
        }
    }

    pub fn has_capture(&self) -> bool {
        self.w > 0 && self.h > 0 && self.raw_bgra.len() == (self.w as usize) * (self.h as usize)
    }

    pub fn mon_bounds(&self) -> RectI {
        self.mon_bounds
    }

    /// Releases raw & blurred pixel buffers to reclaim RAM when blur is disabled or overlay is closed.
    pub fn clear(&mut self) {
        self.raw_bgra.clear();
        self.raw_bgra.shrink_to_fit();
        self.blur_buf.clear();
        self.blur_buf.shrink_to_fit();
        self.blur_tmp.clear();
        self.blur_tmp.shrink_to_fit();
        self.blurred_bmp = None;
        self.w = 0;
        self.h = 0;
        self.last_radius = -1;
    }

    /// Captures a 1/5-resolution Mica snapshot of the clean desktop wallpaper layer for `mon`
    /// (`WorkerW` / `Progman` via `PrintWindow(PW_RENDERFULLCONTENT)`, falling back to the
    /// Windows wallpaper image file or desktop solid color — never foreground apps like Discord).
    /// Safe to call while the host window is already visible with zero window hide/flash.
    pub fn capture_monitor(&mut self, mon: RectI) {
        if mon.width <= 0 || mon.height <= 0 {
            return;
        }
        let w = (mon.width / 5).clamp(64, 768);
        let h = (mon.height / 5).clamp(64, 768);

        let mut pixels: Option<Vec<u32>> = None;

        for hwnd in find_wallpaper_layer_candidates() {
            if let Some(cap) = try_capture_wallpaper_hwnd(hwnd, mon, w, h) {
                pixels = Some(cap);
                break;
            }
        }

        if pixels.is_none() {
            pixels = try_capture_spi_wallpaper_file(w, h);
        }

        let final_pixels = pixels.unwrap_or_else(|| {
            let count = (w as usize) * (h as usize);
            vec![solid_desktop_color_bgra(); count]
        });

        self.raw_bgra = final_pixels;
        self.mon_bounds = mon;
        self.w = w;
        self.h = h;
        self.blurred_bmp = None;
        self.last_radius = -1;
    }

    fn ensure_blurred(&mut self, strength: u8) -> Option<&Bitmap> {
        if !self.has_capture() {
            return None;
        }
        // Map slider 0..220 to 1/5-scale blur radius 2..20 (= 10..100 physical px Gaussian frost)
        let radius = ((strength as i32) * 18 / 220 + 2).clamp(2, 20);
        if self.blurred_bmp.is_some() && self.last_radius == radius {
            return self.blurred_bmp.as_ref();
        }

        let w = self.w as usize;
        let h = self.h as usize;
        let len = w * h;
        self.blur_buf.clear();
        self.blur_buf.extend_from_slice(&self.raw_bgra);
        self.blur_tmp.resize(len, 0);
        let buf = &mut self.blur_buf;
        let tmp = &mut self.blur_tmp;
        let r = radius as usize;
        let div = (2 * r + 1) as i32;
        // Fixed-point 16-bit reciprocal eliminates slow integer division in inner pixel loops (~3x faster).
        let inv_div = ((1i32 << 16) + div / 2) / div;

        for _ in 0..2 {
            // Horizontal sliding-window box blur
            for y in 0..h {
                let row = y * w;
                let src_row = &buf[row..row + w];
                let dst_row = &mut tmp[row..row + w];
                let mut sr: i32 = 0;
                let mut sg: i32 = 0;
                let mut sb: i32 = 0;
                let first = src_row[0];
                let fr = ((first >> 16) & 0xFF) as i32;
                let fg = ((first >> 8) & 0xFF) as i32;
                let fb = (first & 0xFF) as i32;
                sr += fr * (r as i32 + 1);
                sg += fg * (r as i32 + 1);
                sb += fb * (r as i32 + 1);
                for dx in 1..=r {
                    let px = src_row[dx.min(w - 1)];
                    sr += ((px >> 16) & 0xFF) as i32;
                    sg += ((px >> 8) & 0xFF) as i32;
                    sb += (px & 0xFF) as i32;
                }
                for x in 0..w {
                    let cr = ((sr * inv_div) >> 16).min(255) as u32;
                    let cg = ((sg * inv_div) >> 16).min(255) as u32;
                    let cb = ((sb * inv_div) >> 16).min(255) as u32;
                    dst_row[x] = 0xFF00_0000 | (cr << 16) | (cg << 8) | cb;

                    let p_sub = src_row[x.saturating_sub(r)];
                    let p_add = src_row[(x + r + 1).min(w - 1)];
                    sr += (((p_add >> 16) & 0xFF) as i32) - (((p_sub >> 16) & 0xFF) as i32);
                    sg += (((p_add >> 8) & 0xFF) as i32) - (((p_sub >> 8) & 0xFF) as i32);
                    sb += ((p_add & 0xFF) as i32) - ((p_sub & 0xFF) as i32);
                }
            }

            // Vertical sliding-window box blur
            for x in 0..w {
                let mut sr: i32 = 0;
                let mut sg: i32 = 0;
                let mut sb: i32 = 0;
                let first = tmp[x];
                let fr = ((first >> 16) & 0xFF) as i32;
                let fg = ((first >> 8) & 0xFF) as i32;
                let fb = (first & 0xFF) as i32;
                sr += fr * (r as i32 + 1);
                sg += fg * (r as i32 + 1);
                sb += fb * (r as i32 + 1);
                for dy in 1..=r {
                    let px = tmp[dy.min(h - 1) * w + x];
                    sr += ((px >> 16) & 0xFF) as i32;
                    sg += ((px >> 8) & 0xFF) as i32;
                    sb += (px & 0xFF) as i32;
                }
                for y in 0..h {
                    let cr = ((sr * inv_div) >> 16).min(255) as u32;
                    let cg = ((sg * inv_div) >> 16).min(255) as u32;
                    let cb = ((sb * inv_div) >> 16).min(255) as u32;
                    buf[y * w + x] = 0xFF00_0000 | (cr << 16) | (cg << 8) | cb;

                    let p_sub = tmp[y.saturating_sub(r) * w + x];
                    let p_add = tmp[(y + r + 1).min(h - 1) * w + x];
                    sr += (((p_add >> 16) & 0xFF) as i32) - (((p_sub >> 16) & 0xFF) as i32);
                    sg += (((p_add >> 8) & 0xFF) as i32) - (((p_sub >> 8) & 0xFF) as i32);
                    sb += ((p_add & 0xFF) as i32) - ((p_sub & 0xFF) as i32);
                }
            }
        }

        // Subtle vibrancy lift (+14% saturation) using shift instead of division
        for px in buf.iter_mut() {
            let r = ((*px >> 16) & 0xFF) as i32;
            let g = ((*px >> 8) & 0xFF) as i32;
            let b = (*px & 0xFF) as i32;
            let luma = (r * 77 + g * 150 + b * 29) >> 8;
            let nr = (luma + (((r - luma) * 292) >> 8)).clamp(0, 255) as u32;
            let ng = (luma + (((g - luma) * 292) >> 8)).clamp(0, 255) as u32;
            let nb = (luma + (((b - luma) * 292) >> 8)).clamp(0, 255) as u32;
            *px = 0xFF00_0000 | (nr << 16) | (ng << 8) | nb;
        }

        self.blurred_bmp = Bitmap::from_pargb_slice(self.w, self.h, &self.blur_buf);
        self.last_radius = radius;
        self.blurred_bmp.as_ref()
    }

    /// Draws the world-locked blurred backdrop crop corresponding to `screen_rect`
    /// into `dst_in_win` on `g` (respects `g`'s active rounded clip path).
    pub fn draw_aligned(
        &mut self,
        g: &Graphics,
        dst_in_win: RectI,
        screen_rect: RectI,
        strength: u8,
    ) -> bool {
        self.draw_aligned_alpha(g, dst_in_win, screen_rect, strength, 1.0)
    }

    /// Same as `draw_aligned`, but composites the frosted backdrop with translucent `alpha` (`0.0..=1.0`)
    /// so `WS_EX_LAYERED` windows keep genuine live see-through transparency over desktop/video/apps.
    pub fn draw_aligned_alpha(
        &mut self,
        g: &Graphics,
        dst_in_win: RectI,
        screen_rect: RectI,
        strength: u8,
        alpha: f32,
    ) -> bool {
        if alpha <= 0.005
            || !self.has_capture()
            || self.mon_bounds.width <= 0
            || self.mon_bounds.height <= 0
            || dst_in_win.width <= 0
            || dst_in_win.height <= 0
            || screen_rect.width <= 0
            || screen_rect.height <= 0
        {
            return false;
        }
        let mon = self.mon_bounds;
        let w = self.w;
        let h = self.h;
        let Some(bmp) = self.ensure_blurred(strength) else {
            return false;
        };

        let il = screen_rect.x.max(mon.x);
        let it = screen_rect.y.max(mon.y);
        let ir = screen_rect.right().min(mon.right());
        let ib = screen_rect.bottom().min(mon.bottom());
        if ir <= il || ib <= it {
            return false;
        }

        let scale_dx = dst_in_win.width as f64 / screen_rect.width as f64;
        let scale_dy = dst_in_win.height as f64 / screen_rect.height as f64;
        let dx = dst_in_win.x + ((il - screen_rect.x) as f64 * scale_dx).round() as i32;
        let dy = dst_in_win.y + ((it - screen_rect.y) as f64 * scale_dy).round() as i32;
        let dw = ((ir - il) as f64 * scale_dx).round() as i32;
        let dh = ((ib - it) as f64 * scale_dy).round() as i32;

        let sx = (((il - mon.x) as f64 / mon.width as f64) * w as f64).floor() as i32;
        let sy = (((it - mon.y) as f64 / mon.height as f64) * h as f64).floor() as i32;
        let sx2 = (((ir - mon.x) as f64 / mon.width as f64) * w as f64).ceil() as i32;
        let sy2 = (((ib - mon.y) as f64 / mon.height as f64) * h as f64).ceil() as i32;

        let sx = sx.clamp(0, w - 1);
        let sy = sy.clamp(0, h - 1);
        let sw = (sx2.clamp(sx + 1, w) - sx).max(1);
        let sh = (sy2.clamp(sy + 1, h) - sy).max(1);

        g.draw_image_crop_alpha(
            bmp,
            RectI::new(dx, dy, dw.max(1), dh.max(1)),
            RectI::new(sx, sy, sw, sh),
            alpha,
        );
        true
    }

    /// Draws the blurred monitor backdrop onto any `Canvas` (`Direct2DCanvas` or `GdiPlusCanvas`),
    /// aligned to `screen_rect` inside `dst_in_win` with opacity `alpha`.
    pub fn draw_aligned_alpha_canvas(
        &mut self,
        c: &mut dyn crate::render::Canvas,
        dst_in_win: RectI,
        screen_rect: RectI,
        strength: u8,
        alpha: f32,
    ) -> bool {
        if alpha <= 0.005
            || !self.has_capture()
            || self.mon_bounds.width <= 0
            || self.mon_bounds.height <= 0
            || dst_in_win.width <= 0
            || dst_in_win.height <= 0
            || screen_rect.width <= 0
            || screen_rect.height <= 0
        {
            return false;
        }
        let mon = self.mon_bounds;
        let w = self.w;
        let h = self.h;
        let Some(bmp) = self.ensure_blurred(strength) else {
            return false;
        };

        let il = screen_rect.x.max(mon.x);
        let it = screen_rect.y.max(mon.y);
        let ir = screen_rect.right().min(mon.right());
        let ib = screen_rect.bottom().min(mon.bottom());
        if ir <= il || ib <= it {
            return false;
        }

        let scale_dx = dst_in_win.width as f64 / screen_rect.width as f64;
        let scale_dy = dst_in_win.height as f64 / screen_rect.height as f64;
        let dx = dst_in_win.x as f32 + ((il - screen_rect.x) as f64 * scale_dx) as f32;
        let dy = dst_in_win.y as f32 + ((it - screen_rect.y) as f64 * scale_dy) as f32;
        let dw = ((ir - il) as f64 * scale_dx).max(1.0) as f32;
        let dh = ((ib - it) as f64 * scale_dy).max(1.0) as f32;

        let sx = (((il - mon.x) as f64 / mon.width as f64) * w as f64).floor() as i32;
        let sy = (((it - mon.y) as f64 / mon.height as f64) * h as f64).floor() as i32;
        let sx2 = (((ir - mon.x) as f64 / mon.width as f64) * w as f64).ceil() as i32;
        let sy2 = (((ib - mon.y) as f64 / mon.height as f64) * h as f64).ceil() as i32;

        let sx = sx.clamp(0, w - 1);
        let sy = sy.clamp(0, h - 1);
        let sw = (sx2.clamp(sx + 1, w) - sx).max(1);
        let sh = (sy2.clamp(sy + 1, h) - sy).max(1);

        c.draw_bitmap(
            bmp,
            crate::gdip::RectF::new(dx, dy, dw, dh),
            Some(crate::gdip::RectF::new(sx as f32, sy as f32, sw as f32, sh as f32)),
            alpha,
        );
        true
    }

    /// Pre-warms the blurred backdrop buffer for `strength` so subsequent drag composites
    /// run in sub-millisecond time without triggering a box-blur pass on the first frame.
    pub fn prewarm_blur(&mut self, strength: u8) -> bool {
        self.ensure_blurred(strength).is_some()
    }

    /// Ultra-fast (~0.5ms) live-blur drag compositor in pure integer BGRA arithmetic.
    /// Composites a pre-rendered premultiplied foreground (`fg_pargb`, shadow + matte UI)
    /// over the world-locked blurred monitor backdrop inside `card` (masked by `card_mask`),
    /// writing directly into `dst_pargb` with zero GDI+ calls or allocations.
    #[allow(clippy::too_many_arguments)]
    pub fn composite_fg_over_backdrop(
        &mut self,
        dst_pargb: &mut [u32],
        fg_pargb: &[u32],
        card_mask: &[u8],
        win_w: i32,
        win_h: i32,
        card: RectI,
        screen_card: RectI,
        strength: u8,
        frost_alpha: f32,
    ) -> bool {
        let total = (win_w.max(0) as usize) * (win_h.max(0) as usize);
        if total == 0
            || dst_pargb.len() < total
            || fg_pargb.len() < total
            || card_mask.len() < total
            || !self.has_capture()
            || self.mon_bounds.width <= 0
            || self.mon_bounds.height <= 0
            || card.width <= 0
            || card.height <= 0
            || screen_card.width <= 0
            || screen_card.height <= 0
        {
            return false;
        }
        if self.ensure_blurred(strength).is_none() || self.blur_buf.is_empty() {
            return false;
        }

        let frost_a = (frost_alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
        if frost_a == 0 {
            dst_pargb[..total].copy_from_slice(&fg_pargb[..total]);
            return true;
        }

        let w_u = win_w as usize;
        let bw = self.w as usize;
        let bh = self.h as usize;
        let mon = self.mon_bounds;
        let blur_buf = &self.blur_buf;

        let y0 = card.y.clamp(0, win_h) as usize;
        let y1 = card.bottom().clamp(0, win_h) as usize;
        let x0 = card.x.clamp(0, win_w) as usize;
        let x1 = card.right().clamp(0, win_w) as usize;

        // Top & bottom shadow margins outside card: direct memcpy
        if y0 > 0 {
            let end = y0 * w_u;
            dst_pargb[..end].copy_from_slice(&fg_pargb[..end]);
        }
        if y1 < win_h as usize {
            let start = y1 * w_u;
            dst_pargb[start..total].copy_from_slice(&fg_pargb[start..total]);
        }

        // Fixed-point 16.16 mapping from window pixel (x, y) -> blurred backdrop pixel (u, v)
        let scale_x_scr = screen_card.width as f64 / card.width as f64;
        let scale_y_scr = screen_card.height as f64 / card.height as f64;
        let scr_to_bw = (bw as f64) / (mon.width as f64);
        let scr_to_bh = (bh as f64) / (mon.height as f64);

        let u_step_f = scale_x_scr * scr_to_bw;
        let v_step_f = scale_y_scr * scr_to_bh;
        let u_origin_f = ((screen_card.x - mon.x) as f64) * scr_to_bw
            + ((x0 as i32 - card.x) as f64) * u_step_f;
        let v_origin_f = ((screen_card.y - mon.y) as f64) * scr_to_bh
            + ((y0 as i32 - card.y) as f64) * v_step_f;

        let u_step_fp = (u_step_f * 65536.0).round() as i64;
        let max_u_fp = ((bw.saturating_sub(1)) as i64) << 16;
        let max_v_fp = ((bh.saturating_sub(1)) as i64) << 16;

        #[inline(always)]
        fn div255(v: u32) -> u32 {
            ((v + 128) * 257) >> 16
        }

        for y in y0..y1 {
            let row_off = y * w_u;
            // Left & right shadow margins
            if x0 > 0 {
                dst_pargb[row_off..row_off + x0]
                    .copy_from_slice(&fg_pargb[row_off..row_off + x0]);
            }
            if x1 < w_u {
                dst_pargb[row_off + x1..row_off + w_u]
                    .copy_from_slice(&fg_pargb[row_off + x1..row_off + w_u]);
            }

            let v_fp = ((v_origin_f + ((y - y0) as f64) * v_step_f) * 65536.0)
                .round() as i64;
            let v_clamped = v_fp.clamp(0, max_v_fp);
            let iy0 = (v_clamped >> 16) as usize;
            let iy1 = (iy0 + 1).min(bh - 1);
            let fy = ((v_clamped >> 8) & 0xFF) as u32;
            let inv_fy = 256 - fy;
            let br0 = &blur_buf[iy0 * bw..(iy0 + 1) * bw];
            let br1 = &blur_buf[iy1 * bw..(iy1 + 1) * bw];

            let mut u_fp = (u_origin_f * 65536.0).round() as i64;
            let dst_row = &mut dst_pargb[row_off..row_off + w_u];
            let fg_row = &fg_pargb[row_off..row_off + w_u];
            let mask_row = &card_mask[row_off..row_off + w_u];

            for x in x0..x1 {
                let m = mask_row[x] as u32;
                let fg = fg_row[x];
                if m == 0 {
                    dst_row[x] = fg;
                    u_fp += u_step_fp;
                    continue;
                }

                let fg_a = fg >> 24;
                if fg_a == 255 {
                    dst_row[x] = fg;
                    u_fp += u_step_fp;
                    continue;
                }

                let u_clamped = u_fp.clamp(0, max_u_fp);
                let ix0 = (u_clamped >> 16) as usize;
                let ix1 = (ix0 + 1).min(bw - 1);
                let fx = ((u_clamped >> 8) & 0xFF) as u32;
                let inv_fx = 256 - fx;

                let p00 = br0[ix0];
                let p10 = br0[ix1];
                let p01 = br1[ix0];
                let p11 = br1[ix1];

                let w00 = inv_fx * inv_fy;
                let w10 = fx * inv_fy;
                let w01 = inv_fx * fy;
                let w11 = fx * fy;

                let br = (((p00 >> 16) & 0xFF) * w00
                    + ((p10 >> 16) & 0xFF) * w10
                    + ((p01 >> 16) & 0xFF) * w01
                    + ((p11 >> 16) & 0xFF) * w11)
                    >> 16;
                let bg = (((p00 >> 8) & 0xFF) * w00
                    + ((p10 >> 8) & 0xFF) * w10
                    + ((p01 >> 8) & 0xFF) * w01
                    + ((p11 >> 8) & 0xFF) * w11)
                    >> 16;
                let bb = ((p00 & 0xFF) * w00
                    + (p10 & 0xFF) * w10
                    + (p01 & 0xFF) * w01
                    + (p11 & 0xFF) * w11)
                    >> 16;

                let ba = if m == 255 { frost_a } else { div255(frost_a * m) };
                let inv_fg_a = 255 - fg_a;
                let k = div255(ba * inv_fg_a);

                let out_a = (fg_a + k).min(255);
                let out_r = (((fg >> 16) & 0xFF) + div255(br * k)).min(255);
                let out_g = (((fg >> 8) & 0xFF) + div255(bg * k)).min(255);
                let out_b = ((fg & 0xFF) + div255(bb * k)).min(255);

                dst_row[x] = (out_a << 24) | (out_r << 16) | (out_g << 8) | out_b;
                u_fp += u_step_fp;
            }
        }
        true
    }
}

pub fn cursor_pos() -> PointI {
    unsafe {
        let mut pt = POINT::default();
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

pub fn is_shift_down() -> bool {
    unsafe { (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0 }
}

pub fn format_hotkey(mods: u32, vk: u32) -> String {
    let mut parts: Vec<String> = Vec::new();
    if (mods & 0x0002) != 0 {
        parts.push("Ctrl".to_string());
    }
    if (mods & 0x0001) != 0 {
        parts.push("Alt".to_string());
    }
    if (mods & 0x0004) != 0 {
        parts.push("Shift".to_string());
    }
    if (mods & 0x0008) != 0 {
        parts.push("Win".to_string());
    }
    let key_name = match vk {
        0xC0 => "~".to_string(),
        0x20 => "Space".to_string(),
        0x09 => "Tab".to_string(),
        0x30..=0x39 => ((vk as u8) as char).to_string(),
        0x41..=0x5A => ((vk as u8) as char).to_string(),
        0x70..=0x7B => format!("F{}", vk - 0x6F),
        0xBD => "-".to_string(),
        0xBB => "=".to_string(),
        0xDB => "[".to_string(),
        0xDD => "]".to_string(),
        0xBA => ";".to_string(),
        0xDE => "'".to_string(),
        0xBC => ",".to_string(),
        0xBE => ".".to_string(),
        0xBF => "/".to_string(),
        _ => format!("0x{:02X}", vk),
    };
    parts.push(key_name);
    parts.join(" + ")
}

/// Acquires single-instance named mutex. If another instance is already running,
/// broadcasts `toggle_msg_name` and returns `None`.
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
        let toggle_msg = if toggle_msg_name.is_empty() {
            0
        } else {
            let msg_w = to_wide(toggle_msg_name);
            RegisterWindowMessageW(PCWSTR(msg_w.as_ptr()))
        };
        let mtx_w = to_wide(mutex_name);
        let handle = CreateMutexW(None, true, PCWSTR(mtx_w.as_ptr())).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if toggle_msg != 0 {
                post_to_aether_windows(toggle_msg, 0, 0);
            }
            let _ = CloseHandle(handle);
            return None;
        }
        Some(SingleInstanceGuard { handle, toggle_msg })
    }
}

/// Posts a window message ONLY to top-level windows belonging to Aether Suite
/// (whose Win32 class name starts with `"Aether"`), avoiding `HWND_BROADCAST` pollution
/// across unrelated Windows shell or third-party application windows.
pub fn post_to_aether_windows(msg: u32, wparam: usize, lparam: isize) {
    if msg == 0 {
        return;
    }
    struct Ctx {
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    }
    unsafe extern "system" fn enum_cb(hwnd: HWND, lp: LPARAM) -> BOOL {
        let mut buf = [0u16; 64];
        let n = GetClassNameW(hwnd, &mut buf);
        if n >= 6 {
            // Fast UTF-16 prefix check for "Aether"
            const PREFIX: [u16; 6] = [
                'A' as u16, 'e' as u16, 't' as u16, 'h' as u16, 'e' as u16, 'r' as u16,
            ];
            if buf[..6] == PREFIX {
                let ctx = &*(lp.0 as *const Ctx);
                let _ = PostMessageW(hwnd, ctx.msg, ctx.wparam, ctx.lparam);
            }
        }
        BOOL(1)
    }
    let ctx = Ctx {
        msg,
        wparam: WPARAM(wparam),
        lparam: LPARAM(lparam),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&ctx as *const Ctx as isize));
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

pub fn is_clean_desktop_visible(ignore1: HWND, ignore2: HWND, mon_bounds: RectI) -> bool {
    struct Ctx {
        desk_host: HWND,
        ignore1: HWND,
        ignore2: HWND,
        mon: RectI,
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
        if rect.right() <= ctx.mon.left() + 20
            || rect.bottom() <= ctx.mon.top() + 20
            || rect.left() >= ctx.mon.right() - 20
            || rect.top() >= ctx.mon.bottom() - 40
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
        mon: mon_bounds,
        blocked: false,
    };
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut _ as isize));
    }
    !ctx.blocked
}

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

pub fn is_fullscreen_game_or_video_active(ignore1: HWND, ignore2: HWND, mon: RectI) -> bool {
    unsafe {
        if let Ok(quns) = SHQueryUserNotificationState() {
            // Only exclusive D3D fullscreen or presentation mode — never QUNS_BUSY, which Windows
            // also reports for normal maximized windows with auto-hide taskbar or Wallpaper Engine.
            if quns == QUNS_RUNNING_D3D_FULL_SCREEN || quns == QUNS_PRESENTATION_MODE {
                return true;
            }
        }

        let fg = GetForegroundWindow();
        if fg.0.is_null()
            || fg == ignore1
            || fg == ignore2
            || !IsWindowVisible(fg).as_bool()
            || IsIconic(fg).as_bool()
        {
            return false;
        }
        let cls = window_class_name(fg);
        if cls.starts_with("Aether")
            || matches!(
                cls.as_str(),
                "Progman"
                    | "WorkerW"
                    | "Shell_TrayWnd"
                    | "Shell_SecondaryTrayWnd"
                    | "DV2ControlHost"
                    | "TopLevelWindowForOverflowXamlIsland"
                    | "TaskListThumbnailWnd"
                    | "NotifyIconOverflowWindow"
            )
        {
            return false;
        }

        // Standard maximized desktop windows (browser, IDE, Explorer, etc.) have a title bar or
        // sizing frame even when the taskbar is set to auto-hide; true fullscreen games and F11 /
        // HTML5 fullscreen videos strip standard window chrome.
        let style = GetWindowLongW(fg, GWL_STYLE) as u32;
        if IsZoomed(fg).as_bool()
            && ((style & WS_CAPTION.0) == WS_CAPTION.0 || (style & WS_THICKFRAME.0) != 0)
        {
            return false;
        }

        let mut r = RECT::default();
        let got_bounds = DwmGetWindowAttribute(
            fg,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut RECT as *mut c_void,
            std::mem::size_of::<RECT>() as u32,
        )
        .is_ok()
            || GetWindowRect(fg, &mut r).is_ok();
        if !got_bounds {
            return false;
        }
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

// --- Native Recycle Bin & Explorer Shell Context Menu ---

pub fn send_to_recycle_bin(paths: &[String]) -> bool {
    let valid: Vec<&String> = paths
        .iter()
        .filter(|p| !p.is_empty() && !p.starts_with("::") && Path::new(p).exists())
        .collect();
    if valid.is_empty() {
        return false;
    }
    // Double-null-terminated list of UTF-16 paths
    let mut wide_list: Vec<u16> = Vec::new();
    for p in valid {
        wide_list.extend(p.encode_utf16());
        wide_list.push(0);
    }
    wide_list.push(0);

    unsafe {
        let mut op = SHFILEOPSTRUCTW {
            hwnd: HWND::default(),
            wFunc: FO_DELETE,
            pFrom: PCWSTR(wide_list.as_ptr()),
            pTo: PCWSTR::null(),
            fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT).0 as u16,
            fAnyOperationsAborted: BOOL(0),
            hNameMappings: null_mut(),
            lpszProgressTitle: PCWSTR::null(),
        };
        SHFileOperationW(&mut op) == 0 && !op.fAnyOperationsAborted.as_bool()
    }
}

/// Opens the native Windows Explorer right-click shell context menu (`IContextMenu`) for `path`.
pub fn show_explorer_context_menu(hwnd: HWND, path: &str, screen_pt: PointI) -> bool {
    if path.is_empty() {
        return false;
    }
    unsafe {
        let _com = ComInitGuard::init_sta();
        let pw = to_wide(path);
        let mut pidl_full: *mut ITEMIDLIST = null_mut();
        if SHParseDisplayName(PCWSTR(pw.as_ptr()), None, &mut pidl_full, 0, None).is_err()
            || pidl_full.is_null()
        {
            return false;
        }

        let mut child_pidl: *mut ITEMIDLIST = null_mut();
        let parent_res: windows::core::Result<IShellFolder> =
            SHBindToParent(pidl_full, Some(&mut child_pidl));

        let ok = if let Ok(parent_folder) = parent_res {
            if !child_pidl.is_null() {
                let apidl = [child_pidl as *const ITEMIDLIST];
                let cm_res: windows::core::Result<IContextMenu> =
                    parent_folder.GetUIObjectOf(hwnd, &apidl, None);
                if let Ok(cm) = cm_res {
                    if let Ok(hmenu) = CreatePopupMenu() {
                        let _ = cm.QueryContextMenu(hmenu, 0, 1, 0x7FFF, CMF_NORMAL);
                        let _ = SetForegroundWindow(hwnd);
                        let cmd = TrackPopupMenu(
                            hmenu,
                            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                            screen_pt.x,
                            screen_pt.y,
                            0,
                            hwnd,
                            None,
                        );
                        let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
                        if cmd.0 > 0 {
                            let id_offset = (cmd.0 as usize).saturating_sub(1);
                            let ici = CMINVOKECOMMANDINFO {
                                cbSize: std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32,
                                fMask: 0,
                                hwnd,
                                lpVerb: windows::core::PCSTR(id_offset as *const u8),
                                lpParameters: windows::core::PCSTR::null(),
                                lpDirectory: windows::core::PCSTR::null(),
                                nShow: SW_SHOWNORMAL.0,
                                dwHotKey: 0,
                                hIcon: HANDLE::default(),
                            };
                            let _ = cm.InvokeCommand(&ici);
                        }
                        let _ = DestroyMenu(hmenu);
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            false
        };

        CoTaskMemFree(Some(pidl_full as *const c_void));
        ok
    }
}

// --- Native File Open / Save Dialogs (for Profile Export / Import) ---

pub fn pick_save_profile_path(owner: HWND) -> Option<PathBuf> {
    unsafe {
        let _com = ComInitGuard::init_sta();
        let dlg: IFileSaveDialog =
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let name_w = to_wide("Aether Suite Profile (*.json)");
        let spec_w = to_wide("*.json");
        let filter = [COMDLG_FILTERSPEC {
            pszName: PCWSTR(name_w.as_ptr()),
            pszSpec: PCWSTR(spec_w.as_ptr()),
        }];
        let _ = dlg.SetFileTypes(&filter);
        let ext_w = to_wide("json");
        let _ = dlg.SetDefaultExtension(PCWSTR(ext_w.as_ptr()));
        let def_name = to_wide("aether_profile.json");
        let _ = dlg.SetFileName(PCWSTR(def_name.as_ptr()));
        let lang = crate::suite_ipc::SuiteConfig::load().lang();
        let title_w = to_wide(crate::i18n::tr(
            lang,
            "Експорт профілю Aether Suite",
            "Export Aether Suite Profile",
        ));
        let _ = dlg.SetTitle(PCWSTR(title_w.as_ptr()));

        dlg.Show(owner).ok()?;
        let item = dlg.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path_str = pwstr_to_string(pwstr);
        CoTaskMemFree(Some(pwstr.0 as *const c_void));
        if path_str.is_empty() {
            None
        } else {
            Some(PathBuf::from(path_str))
        }
    }
}

pub fn pick_open_profile_path(owner: HWND) -> Option<PathBuf> {
    unsafe {
        let _com = ComInitGuard::init_sta();
        let dlg: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let name_w = to_wide("Aether Suite Profile (*.json)");
        let spec_w = to_wide("*.json");
        let filter = [COMDLG_FILTERSPEC {
            pszName: PCWSTR(name_w.as_ptr()),
            pszSpec: PCWSTR(spec_w.as_ptr()),
        }];
        let _ = dlg.SetFileTypes(&filter);
        let lang = crate::suite_ipc::SuiteConfig::load().lang();
        let title_w = to_wide(crate::i18n::tr(
            lang,
            "Імпорт профілю Aether Suite",
            "Import Aether Suite Profile",
        ));
        let _ = dlg.SetTitle(PCWSTR(title_w.as_ptr()));

        dlg.Show(owner).ok()?;
        let item = dlg.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path_str = pwstr_to_string(pwstr);
        CoTaskMemFree(Some(pwstr.0 as *const c_void));
        if path_str.is_empty() {
            None
        } else {
            Some(PathBuf::from(path_str))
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
                let bytes =
                    std::slice::from_raw_parts(data_w.as_ptr() as *const u8, data_w.len() * 2);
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
        let file = to_wide(path);
        let work_dir = Path::new(path)
            .parent()
            .filter(|d| d.exists())
            .map(|d| to_wide(&d.to_string_lossy()));
        let dir_ptr = work_dir
            .as_ref()
            .map(|w| PCWSTR(w.as_ptr()))
            .unwrap_or(PCWSTR::null());
        if as_admin {
            let verb = to_wide("runas");
            let _ = ShellExecuteW(
                HWND::default(),
                PCWSTR(verb.as_ptr()),
                PCWSTR(file.as_ptr()),
                PCWSTR::null(),
                dir_ptr,
                SW_SHOWNORMAL,
            );
        } else {
            // Use the default Shell verb (NULL) first to match Explorer double-click for files,
            // folders, .lnk shortcuts, and UWP/Store associations; fall back to explicit "open".
            let res = ShellExecuteW(
                HWND::default(),
                PCWSTR::null(),
                PCWSTR(file.as_ptr()),
                PCWSTR::null(),
                dir_ptr,
                SW_SHOWNORMAL,
            );
            if (res.0 as isize) <= 32 {
                let verb = to_wide("open");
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

/// RAII handle for an asynchronous `ReadDirectoryChangesW` watcher thread.
/// Dropping `DirWatcherGuard` signals `stop_event`, cancels pending overlapped directory I/O,
/// joins the background thread immediately, and closes all Win32 handles (critical for `SingleProcessMode`).
pub struct DirWatcherGuard {
    stop_event_raw: isize,
    join_handle: Option<std::thread::JoinHandle<()>>,
}

impl Drop for DirWatcherGuard {
    fn drop(&mut self) {
        unsafe {
            if self.stop_event_raw != 0 {
                let ev = HANDLE(self.stop_event_raw as *mut c_void);
                let _ = SetEvent(ev);
            }
        }
        if let Some(jh) = self.join_handle.take() {
            let _ = jh.join();
        }
        unsafe {
            if self.stop_event_raw != 0 {
                let ev = HANDLE(self.stop_event_raw as *mut c_void);
                let _ = CloseHandle(ev);
                self.stop_event_raw = 0;
            }
        }
    }
}

pub fn spawn_dir_watcher(
    dir: PathBuf,
    hwnd_val: isize,
    notify_msg: u32,
    include_writes: bool,
) -> Option<DirWatcherGuard> {
    if !dir.exists() {
        return None;
    }
    let stop_event = unsafe { CreateEventW(None, true, false, PCWSTR::null()).ok()? };
    if stop_event.is_invalid() {
        return None;
    }
    let stop_raw = stop_event.0 as isize;

    let jh = std::thread::spawn(move || unsafe {
        let path_w = to_wide(&dir.to_string_lossy());
        let Ok(handle) = CreateFileW(
            PCWSTR(path_w.as_ptr()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
            HANDLE::default(),
        ) else {
            return;
        };
        if handle.is_invalid() {
            return;
        }
        let Ok(io_event) = CreateEventW(None, true, false, PCWSTR::null()) else {
            let _ = CloseHandle(handle);
            return;
        };
        if io_event.is_invalid() {
            let _ = CloseHandle(handle);
            return;
        }

        let stop_ev = HANDLE(stop_raw as *mut c_void);
        let mut filter = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME;
        if include_writes {
            filter |= FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE;
        }
        let mut buf = vec![0u8; 4096];
        loop {
            let _ = ResetEvent(io_event);
            let mut ov = OVERLAPPED {
                hEvent: io_event,
                ..Default::default()
            };
            let issued = ReadDirectoryChangesW(
                handle,
                buf.as_mut_ptr() as *mut c_void,
                buf.len() as u32,
                false,
                filter,
                None,
                Some(&mut ov),
                None,
            );
            if issued.is_err() {
                break;
            }

            let waits = [io_event, stop_ev];
            let wait_res = WaitForMultipleObjects(&waits, false, INFINITE);
            if wait_res != WAIT_OBJECT_0 {
                let _ = CancelIo(handle);
                let mut transferred = 0u32;
                let _ = GetOverlappedResult(handle, &ov, &mut transferred, true);
                break;
            }

            let mut bytes_ret: u32 = 0;
            if GetOverlappedResult(handle, &ov, &mut bytes_ret, false).is_err() || bytes_ret == 0 {
                break;
            }
            let hwnd = HWND(hwnd_val as *mut c_void);
            if !IsWindowVisible(hwnd).as_bool() && !window_exists(hwnd) {
                break;
            }
            let _ = PostMessageW(hwnd, notify_msg, WPARAM(0), LPARAM(0));
        }
        let _ = CloseHandle(io_event);
        let _ = CloseHandle(handle);
    });

    Some(DirWatcherGuard {
        stop_event_raw: stop_raw,
        join_handle: Some(jh),
    })
}

fn window_exists(hwnd: HWND) -> bool {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r).is_ok() }
}

// --- Local Date/Time, Week & Month Calendar ---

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
            let dow_mon0 = ((self.day_of_week as u64) + 6) % 7;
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

pub fn add_months(year: i32, month: i32, delta: i32) -> (i32, i32) {
    let total = (year * 12 + (month - 1)) + delta;
    let ny = total.div_euclid(12).clamp(1970, 2100);
    let nm = total.rem_euclid(12) + 1;
    (ny, nm)
}

pub fn uk_month_full_name(month: i32) -> &'static str {
    const NAMES: [&str; 13] = [
        "",
        "Січень",
        "Лютий",
        "Березень",
        "Квітень",
        "Травень",
        "Червень",
        "Липень",
        "Серпень",
        "Вересень",
        "Жовтень",
        "Листопад",
        "Грудень",
    ];
    NAMES[(month.clamp(1, 12)) as usize]
}

fn days_in_month(year: i32, month: i32) -> u16 {
    let leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => if leap { 29 } else { 28 },
        _ => 30,
    }
}

/// Returns 42 cells (6 weeks x 7 days Mon..Sun) of `(day, in_target_month, is_today)`.
pub fn month_calendar_grid(year: i32, month: i32) -> Vec<(u16, bool, bool)> {
    let today = LocalClock::now();
    let first_dow_mon0 = unsafe {
        let st = SYSTEMTIME {
            wYear: year as u16,
            wMonth: month as u16,
            wDayOfWeek: 0,
            wDay: 1,
            wHour: 12,
            wMinute: 0,
            wSecond: 0,
            wMilliseconds: 0,
        };
        let mut ft = FILETIME::default();
        let _ = SystemTimeToFileTime(&st, &mut ft);
        let mut out_st = SYSTEMTIME::default();
        let _ = FileTimeToSystemTime(&ft, &mut out_st);
        ((out_st.wDayOfWeek as usize) + 6) % 7
    };

    let (py, pm) = add_months(year, month, -1);
    let prev_days = days_in_month(py, pm);
    let cur_days = days_in_month(year, month);

    let mut cells = Vec::with_capacity(42);
    for i in 0..first_dow_mon0 {
        let d = prev_days - (first_dow_mon0 - 1 - i) as u16;
        cells.push((d, false, false));
    }
    for d in 1..=cur_days {
        let is_today =
            year == today.year as i32 && month == today.month as i32 && d == today.day;
        cells.push((d, true, is_today));
    }
    let mut next_d = 1u16;
    while cells.len() < 42 {
        cells.push((next_d, false, false));
        next_d += 1;
    }
    cells
}

pub fn unix_millis_stamp() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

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

#[link(name = "winmm")]
extern "system" {
    fn timeBeginPeriod(u_period: u32) -> u32;
    fn timeEndPeriod(u_period: u32) -> u32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> HANDLE;
    fn SetProcessWorkingSetSize(h_process: HANDLE, min_size: usize, max_size: usize) -> BOOL;
}

/// Hints Windows to reclaim freed pages (e.g., after closing Spotlight Fast Preview or hiding
/// an overlay module) so working-set RAM drops immediately instead of staying parked.
pub fn trim_process_working_set() {
    unsafe {
        let proc_h = GetCurrentProcess();
        let _ = SetProcessWorkingSetSize(proc_h, usize::MAX, usize::MAX);
    }
}

/// Scoped 1ms Windows multimedia timer resolution guard.
/// Call `acquire()` ONLY while a slide/fade animation is actively running and `release()` as soon
/// as it ends — gives silky 120Hz+ timer pacing during animations with zero idle battery/CPU impact.
pub struct HiResTimerGuard {
    active: bool,
}

impl Default for HiResTimerGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl HiResTimerGuard {
    pub const fn new() -> Self {
        Self { active: false }
    }

    pub fn acquire(&mut self) {
        if !self.active {
            unsafe {
                timeBeginPeriod(1);
            }
            self.active = true;
        }
    }

    pub fn release(&mut self) {
        if self.active {
            unsafe {
                timeEndPeriod(1);
            }
            self.active = false;
        }
    }
}

impl Drop for HiResTimerGuard {
    fn drop(&mut self) {
        self.release();
    }
}

// --- RAII COM Apartment Guard, Table-Driven CRC-32, Atomic File Write & JSONC ---

/// RAII guard balancing `CoInitializeEx` (`S_OK` / `S_FALSE`) with `CoUninitialize`.
pub struct ComInitGuard {
    should_uninit: bool,
}

impl ComInitGuard {
    pub fn init_sta() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        // S_OK (0) or S_FALSE (1) both increment the per-thread COM refcount and MUST be balanced.
        let should_uninit = hr.is_ok();
        Self { should_uninit }
    }

    pub fn init_mta() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let should_uninit = hr.is_ok();
        Self { should_uninit }
    }
}

impl Drop for ComInitGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                CoUninitialize();
            }
            self.should_uninit = false;
        }
    }
}

const CRC32_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            if (c & 1) != 0 {
                c = (c >> 1) ^ 0xEDB8_8320;
            } else {
                c >>= 1;
            }
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
};

#[inline]
pub fn crc32_ieee_init() -> u32 {
    0xFFFF_FFFF
}

#[inline]
pub fn crc32_ieee_update(mut state: u32, chunk: &[u8]) -> u32 {
    for &b in chunk {
        let idx = ((state ^ (b as u32)) & 0xFF) as usize;
        state = (state >> 8) ^ CRC32_TABLE[idx];
    }
    state
}

#[inline]
pub fn crc32_ieee_finalize(state: u32) -> u32 {
    !state
}

#[inline]
pub fn crc32_ieee(data: &[u8]) -> u32 {
    crc32_ieee_finalize(crc32_ieee_update(crc32_ieee_init(), data))
}

/// Atomically writes `bytes` to `path` by writing + flushing a sibling `.tmp` file and
/// replacing the destination via `MoveFileExW(MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)`.
pub fn atomic_write_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let base_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("config.json");
    let tmp_name = format!(".{}.{}.{}.tmp", base_name, pid, seq);
    let tmp_path = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.join(tmp_name),
        _ => PathBuf::from(tmp_name),
    };

    {
        let mut f = std::fs::File::create(&tmp_path)?;
        if let Err(e) = f.write_all(bytes).and_then(|_| f.sync_all()) {
            drop(f);
            let _ = std::fs::remove_file(&tmp_path);
            return Err(e);
        }
    }

    let src_w = to_wide(&tmp_path.to_string_lossy());
    let dst_w = to_wide(&path.to_string_lossy());
    let mut last_err = None;
    for attempt in 0..4 {
        let res = unsafe {
            MoveFileExW(
                PCWSTR(src_w.as_ptr()),
                PCWSTR(dst_w.as_ptr()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        match res {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = Some(std::io::Error::other(e.to_string()));
                if attempt < 3 {
                    std::thread::sleep(std::time::Duration::from_millis(12));
                }
            }
        }
    }
    let _ = std::fs::remove_file(&tmp_path);
    Err(last_err.unwrap_or_else(|| std::io::Error::other("MoveFileExW failed")))
}

/// Strips UTF-8 BOM, `//` line comments, `/* ... */` block comments, and trailing commas
/// (`,` before `}` or `]`) outside JSON string literals.
pub fn strip_jsonc(raw: &str) -> String {
    let src = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let bytes = src.as_bytes();
    let mut no_comments = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    let mut in_str = false;

    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            no_comments.push(b);
            if b == b'\\' {
                if i + 1 < bytes.len() {
                    no_comments.push(bytes[i + 1]);
                    i += 2;
                    continue;
                }
            } else if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }

        if b == b'"' {
            in_str = true;
            no_comments.push(b);
            i += 1;
        } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                if bytes[i] == b'\n' {
                    no_comments.push(b'\n');
                }
                i += 1;
            }
            if i + 1 < bytes.len() {
                i += 2;
            } else {
                break;
            }
        } else {
            no_comments.push(b);
            i += 1;
        }
    }

    // Second pass: remove trailing commas `,` followed only by ASCII whitespace and `}` or `]`.
    let mut clean = Vec::with_capacity(no_comments.len());
    let mut j = 0usize;
    in_str = false;
    while j < no_comments.len() {
        let b = no_comments[j];
        if in_str {
            clean.push(b);
            if b == b'\\' {
                if j + 1 < no_comments.len() {
                    clean.push(no_comments[j + 1]);
                    j += 2;
                    continue;
                }
            } else if b == b'"' {
                in_str = false;
            }
            j += 1;
            continue;
        }
        if b == b'"' {
            in_str = true;
            clean.push(b);
            j += 1;
            continue;
        }
        if b == b',' {
            let mut k = j + 1;
            while k < no_comments.len() && no_comments[k].is_ascii_whitespace() {
                k += 1;
            }
            if k < no_comments.len() && (no_comments[k] == b'}' || no_comments[k] == b']') {
                j += 1;
                continue;
            }
        }
        clean.push(b);
        j += 1;
    }

    String::from_utf8(clean).unwrap_or_else(|_| src.to_string())
}

/// Parses a JSON or JSONC document into `serde_json::Value`.
pub fn parse_jsonc_value(raw: &str) -> Result<serde_json::Value, String> {
    let stripped = strip_jsonc(raw);
    serde_json::from_str::<serde_json::Value>(&stripped).map_err(|e| e.to_string())
}

/// Decodes Win32 `WM_CHAR` UTF-16 code units, pairing high (`0xD800..=0xDBFF`) and
/// low (`0xDC00..=0xDFFF`) surrogates into a full Unicode scalar `char` (e.g. emoji / SMP symbols).
pub fn decode_wm_char_utf16(pending_hi: &mut Option<u16>, wparam_val: usize) -> Option<char> {
    let unit = (wparam_val & 0xFFFF) as u16;
    if (0xD800..=0xDBFF).contains(&unit) {
        *pending_hi = Some(unit);
        return None;
    }
    if (0xDC00..=0xDFFF).contains(&unit) {
        if let Some(hi) = pending_hi.take() {
            return char::decode_utf16([hi, unit]).next().and_then(|r| r.ok());
        }
        return None;
    }
    *pending_hi = None;
    char::from_u32(unit as u32)
}

/// Reads and deserializes a JSON config file, retrying once after 15 ms if concurrent I/O
/// produced a transient parse failure, and preserving `<file>.corrupt.bak` if the file is
/// genuinely malformed so user customizations are never lost without a backup.
pub fn read_json_with_retry_and_corrupt_backup<T: serde::de::DeserializeOwned>(
    path: &Path,
) -> Option<T> {
    let raw1 = std::fs::read_to_string(path).ok()?;
    if raw1.trim().is_empty() {
        return None;
    }
    if let Ok(val) = serde_json::from_str::<T>(&raw1) {
        return Some(val);
    }
    std::thread::sleep(std::time::Duration::from_millis(15));
    let raw2 = std::fs::read_to_string(path).unwrap_or(raw1);
    if raw2.trim().is_empty() {
        return None;
    }
    match serde_json::from_str::<T>(&raw2) {
        Ok(val) => Some(val),
        Err(_) => {
            let mut bak_os = path.as_os_str().to_os_string();
            bak_os.push(".corrupt.bak");
            let bak_path = PathBuf::from(bak_os);
            let _ = atomic_write_file(&bak_path, raw2.as_bytes());
            None
        }
    }
}

/// Parses a Windows `REG_MULTI_SZ` / double-NUL-terminated UTF-16 string list.
fn parse_multi_sz_utf16(buf: &[u16]) -> Vec<String> {
    let mut out = Vec::new();
    for slice in buf.split(|&c| c == 0) {
        if slice.is_empty() {
            if !out.is_empty() {
                break;
            }
            continue;
        }
        let s = String::from_utf16_lossy(slice);
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            out.push(trimmed.to_string());
        }
    }
    out
}

/// Queries Windows for the user's preferred UI display languages in priority order
/// (`GetUserPreferredUILanguages(MUI_LANGUAGE_NAME)`), followed by the user's
/// regional locale (`GetUserDefaultLocaleName`) as a fallback.
pub fn detect_system_ui_locales() -> Vec<String> {
    const MUI_LANGUAGE_NAME: u32 = 0x08;
    const LOCALE_NAME_MAX_LENGTH: usize = 85;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserPreferredUILanguages(
            dwFlags: u32,
            pulNumLanguages: *mut u32,
            pwszLanguagesBuffer: *mut u16,
            pcchLanguagesBuffer: *mut u32,
        ) -> i32;
        fn GetUserDefaultLocaleName(lpLocaleName: *mut u16, cchLocaleName: i32) -> i32;
    }

    let mut locales = Vec::new();

    unsafe {
        let mut num_langs: u32 = 0;
        let mut buf_len: u32 = 0;
        if GetUserPreferredUILanguages(
            MUI_LANGUAGE_NAME,
            &mut num_langs,
            std::ptr::null_mut(),
            &mut buf_len,
        ) != 0
            && buf_len > 1
        {
            let mut buf = vec![0u16; buf_len as usize];
            if GetUserPreferredUILanguages(
                MUI_LANGUAGE_NAME,
                &mut num_langs,
                buf.as_mut_ptr(),
                &mut buf_len,
            ) != 0
            {
                locales.extend(parse_multi_sz_utf16(&buf));
            }
        }

        let mut locale_buf = [0u16; LOCALE_NAME_MAX_LENGTH];
        let written = GetUserDefaultLocaleName(locale_buf.as_mut_ptr(), locale_buf.len() as i32);
        if written > 1 {
            let loc = from_wide_nul(&locale_buf);
            let trimmed = loc.trim();
            if !trimmed.is_empty() && !locales.iter().any(|x| x.eq_ignore_ascii_case(trimmed)) {
                locales.push(trimmed.to_string());
            }
        }
    }

    locales
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composite_fg_over_backdrop_preserves_shadow_and_blends_premultiplied() {
        let mut bd = FrostedBackdrop::new();
        bd.mon_bounds = RectI::new(0, 0, 100, 100);
        bd.w = 4;
        bd.h = 4;
        bd.raw_bgra = vec![0xFF20_4080; 16];
        bd.blur_buf = vec![0xFF20_4080; 16];
        bd.blurred_bmp = Bitmap::from_pargb_slice(4, 4, &bd.blur_buf);
        bd.last_radius = 2; // matches strength = 0 -> radius 2

        let win_w = 4;
        let win_h = 4;
        let mut dst = vec![0u32; 16];
        let mut fg = vec![0u32; 16];
        let mut mask = vec![255u8; 16];

        // Pixel 0: outside mask (shadow pixel preserved untouched)
        mask[0] = 0;
        fg[0] = 0x4000_0000;
        // Pixel 1: opaque foreground preserved untouched
        fg[1] = 0xFFFF_1020;
        // Pixel 2: transparent foreground -> pure frosted backdrop
        fg[2] = 0x0000_0000;

        let card = RectI::new(0, 0, 4, 4);
        let ok = bd.composite_fg_over_backdrop(
            &mut dst,
            &fg,
            &mask,
            win_w,
            win_h,
            card,
            card,
            0,
            1.0,
        );
        assert!(ok);
        assert_eq!(dst[0], 0x4000_0000);
        assert_eq!(dst[1], 0xFFFF_1020);
        assert_eq!(dst[2], 0xFF20_4080);
    }

    #[test]
    fn crc32_ieee_matches_standard_check_value() {
        assert_eq!(crc32_ieee(b"123456789"), 0xCBF4_3926);
        let mut st = crc32_ieee_init();
        st = crc32_ieee_update(st, b"1234");
        st = crc32_ieee_update(st, b"56789");
        assert_eq!(crc32_ieee_finalize(st), 0xCBF4_3926);
    }

    #[test]
    fn parse_jsonc_handles_comments_urls_and_trailing_commas() {
        let doc = "\u{feff}{\n\
            // User proxy with // inside string must survive!\n\
            \"http.proxy\": \"http://127.0.0.1:7890\", /* inline block comment */\n\
            \"nested\": {\n\
                \"arr\": [1, 2, /* trailing */],\n\
            },\n\
        }";
        let val = parse_jsonc_value(doc).expect("valid JSONC");
        assert_eq!(
            val.get("http.proxy").and_then(|v| v.as_str()),
            Some("http://127.0.0.1:7890")
        );
        assert_eq!(
            val.pointer("/nested/arr")
                .and_then(|v| v.as_array())
                .map(|a| a.len()),
            Some(2)
        );
    }

    #[test]
    fn atomic_write_file_replaces_existing_file_cleanly() {
        let dir = std::env::temp_dir().join(format!("aether_atomic_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let target = dir.join("sample.json");
        atomic_write_file(&target, b"{\"v\":1}").expect("initial write");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "{\"v\":1}");
        atomic_write_file(&target, b"{\"v\":2}").expect("overwrite");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "{\"v\":2}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_json_reader_saves_corrupt_bak_before_falling_back() {
        let dir = std::env::temp_dir().join(format!("aether_corrupt_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let cfg = dir.join("broken.json");
        std::fs::write(&cfg, "{ malformed json").unwrap();
        let parsed: Option<serde_json::Value> = read_json_with_retry_and_corrupt_backup(&cfg);
        assert!(parsed.is_none());
        let bak = dir.join("broken.json.corrupt.bak");
        assert!(bak.is_file());
        assert_eq!(std::fs::read_to_string(&bak).unwrap(), "{ malformed json");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn decode_wm_char_utf16_pairs_surrogates_and_handles_bmp() {
        let mut pending = None;
        assert_eq!(decode_wm_char_utf16(&mut pending, 'Ї' as usize), Some('Ї'));
        assert_eq!(pending, None);

        // '🎨' (U+1F3A8) -> UTF-16 surrogate pair 0xD83C, 0xDFA8
        assert_eq!(decode_wm_char_utf16(&mut pending, 0xD83C), None);
        assert_eq!(pending, Some(0xD83C));
        assert_eq!(decode_wm_char_utf16(&mut pending, 0xDFA8), Some('🎨'));
        assert_eq!(pending, None);

        // Lone low surrogate is safely discarded
        assert_eq!(decode_wm_char_utf16(&mut pending, 0xDFA8), None);
    }

    #[test]
    fn parse_multi_sz_utf16_extracts_ordered_locales() {
        let mut raw: Vec<u16> = "uk-UA".encode_utf16().collect();
        raw.push(0);
        raw.extend("en-US".encode_utf16());
        raw.push(0);
        raw.push(0);
        raw.extend("de-DE".encode_utf16()); // past double-NUL terminator
        assert_eq!(parse_multi_sz_utf16(&raw), vec!["uk-UA", "en-US"]);

        let detected = detect_system_ui_locales();
        assert!(
            !detected.is_empty(),
            "Windows should report at least one UI/user locale"
        );
    }

    #[test]
    fn wallpaper_crop_handles_multi_monitor_and_rejects_disjoint_windows() {
        let virtual_desktop = RECT {
            left: -1920,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        assert_eq!(
            compute_wallpaper_crop(virtual_desktop, RectI::new(-1920, 0, 1920, 1080)),
            Some((0, 0, 1920, 1080))
        );
        assert_eq!(
            compute_wallpaper_crop(virtual_desktop, RectI::new(0, 0, 1920, 1080)),
            Some((1920, 0, 1920, 1080))
        );
        // Disjoint monitor returns None
        assert_eq!(
            compute_wallpaper_crop(
                RECT {
                    left: 0,
                    top: 0,
                    right: 1920,
                    bottom: 1080
                },
                RectI::new(1920, 0, 1920, 1080)
            ),
            None
        );

        assert!(!has_non_black_pixels(&[0xFF00_0000; 64]));
        assert!(has_non_black_pixels(&[0xFFCA_5200; 64]));
    }
}
