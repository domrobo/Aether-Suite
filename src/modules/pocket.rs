//! Aether Pocket / Drop Shelf (`AetherSuite.exe --module pocket`).
//! macOS Yoink / Dropover style translucent Liquid Glass shelf on the left edge of the screen:
//! - Drag any file towards the left edge of the monitor (or press `Alt + P`) to slide the shelf out
//! - Drop multiple files/screenshots from different folders (`WM_DROPFILES`)
//! - Drag individual items or ALL collected files together out into Telegram, Discord, Chrome, or Explorer
//!   using native Win32 OLE `DoDragDrop` (`CF_HDROP` `IDataObject` + `IDropSource`).

use std::cell::RefCell;
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::{copy_nonoverlapping, null_mut};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use windows::core::{GUID, HRESULT, Interface, PCWSTR};
use windows::Win32::Foundation::{
    BOOL, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, DV_E_FORMATETC,
    E_NOINTERFACE, E_NOTIMPL, E_POINTER, HGLOBAL, HWND, LPARAM, LRESULT, S_FALSE, S_OK, WPARAM,
};
use windows::Win32::Graphics::Gdi::HBITMAP;
use windows::Win32::System::Com::{
    IDataObject, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT,
};
use windows::Win32::System::Ole::{
    DoDragDrop, IDropSource, OleInitialize, OleUninitialize, CF_HDROP, DROPEFFECT, DROPEFFECT_COPY,
    DROPEFFECT_LINK, DROPEFFECT_MOVE,
};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, TrackMouseEvent, UnregisterHotKey, HOT_KEY_MODIFIERS,
    TME_LEAVE, TRACKMOUSEEVENT, VK_CONTROL, VK_ESCAPE, VK_LBUTTON, VK_V,
};
use windows::Win32::UI::Shell::{
    DragAcceptFiles, DragFinish, DragQueryFileW, SHGetFileInfoW, DROPFILES, HDROP, SHFILEINFOW,
    SHGFI_ICON, SHGFI_LARGEICON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyIcon, DispatchMessageW, GetMessageW, KillTimer,
    LoadCursorW, PostQuitMessage, RegisterClassW, SetCursor, SetForegroundWindow, SetTimer,
    SetWindowPos, ShowWindow, TranslateMessage, HWND_TOPMOST, IDC_ARROW, IDC_HAND, MSG,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED,
    WM_DROPFILES, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_RBUTTONUP, WM_SETCURSOR, WM_TIMER, WNDCLASSW, WS_EX_ACCEPTFILES, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::gdip::{
    set_layered_bitmap, Bitmap, Color, Font, Graphics, GraphicsPath, LinearGradientBrush, Pen,
    PointI, RectF, RectI, SolidBrush, StringFormat, COMBINE_MODE_REPLACE, STRING_ALIGN_CENTER,
    STRING_ALIGN_NEAR,
};
use crate::i18n::tr;
use crate::suite_ipc::{
    SuiteConfig, ACT_MODULE_QUIT, MSG_POCKET_ACTION, MSG_POCKET_RELOAD, MSG_POCKET_TOGGLE,
    MSG_SUITE_CONFIG_RELOAD, MSG_SUITE_QUIT_ALL, MSG_THEME_SYNC, MUTEX_POCKET,
};
use crate::theme::{load_active_theme, SuiteTheme};
use crate::win_utils::{
    acquire_single_instance, apply_window_blur, cursor_pos, from_wide_nul, get_window_dpi_scale,
    is_fullscreen_game_or_video_active, register_window_message, resolve_target_monitor, scale,
    set_dpi_aware, to_wide, unix_millis_stamp, FrostedBackdrop,
};

#[link(name = "user32")]
extern "system" {
    fn OpenClipboard(hwnd: HWND) -> BOOL;
    fn CloseClipboard() -> BOOL;
    fn IsClipboardFormatAvailable(format: u32) -> BOOL;
    fn GetClipboardData(format: u32) -> *mut c_void;
}

const CF_BITMAP_FMT: u32 = 2;
const CF_UNICODETEXT_FMT: u32 = 13;
const CF_HDROP_FMT: u32 = 15;

const HOTKEY_ID: i32 = 9088;
const TIMER_EDGE_POLL: usize = 1;

// ============================================================================
// Native Win32 OLE Drag-Out (`CF_HDROP` IDataObject + IDropSource COM VTables)
// ============================================================================

const MK_LBUTTON_FLAG: u32 = 0x0001;
const IID_IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_C000_000000000046);
const IID_IDROPSOURCE: GUID = GUID::from_u128(0x00000121_0000_0000_C000_000000000046);
const IID_IDATAOBJECT: GUID = GUID::from_u128(0x0000010E_0000_0000_C000_000000000046);

#[repr(C)]
struct DropSourceVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    query_continue_drag: unsafe extern "system" fn(*mut c_void, BOOL, u32) -> HRESULT,
    give_feedback: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
}

#[repr(C)]
struct RawDropSource {
    vtbl: &'static DropSourceVtbl,
    refs: AtomicU32,
}

static DROP_SOURCE_VTBL: DropSourceVtbl = DropSourceVtbl {
    query_interface: ds_qi,
    add_ref: ds_add_ref,
    release: ds_release,
    query_continue_drag: ds_query_continue,
    give_feedback: ds_give_feedback,
};

unsafe extern "system" fn ds_qi(this: *mut c_void, riid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    let iid = *riid;
    if iid == IID_IUNKNOWN || iid == IID_IDROPSOURCE {
        *ppv = this;
        ds_add_ref(this);
        S_OK
    } else {
        *ppv = null_mut();
        E_NOINTERFACE
    }
}

unsafe extern "system" fn ds_add_ref(this: *mut c_void) -> u32 {
    (*(this as *const RawDropSource)).refs.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn ds_release(this: *mut c_void) -> u32 {
    let prev = (*(this as *const RawDropSource)).refs.fetch_sub(1, Ordering::AcqRel);
    if prev == 1 {
        drop(Box::from_raw(this as *mut RawDropSource));
    }
    prev - 1
}

unsafe extern "system" fn ds_query_continue(_this: *mut c_void, esc: BOOL, key_state: u32) -> HRESULT {
    if esc.as_bool() {
        DRAGDROP_S_CANCEL
    } else if (key_state & MK_LBUTTON_FLAG) == 0 {
        DRAGDROP_S_DROP
    } else {
        S_OK
    }
}

unsafe extern "system" fn ds_give_feedback(_this: *mut c_void, _effect: u32) -> HRESULT {
    DRAGDROP_S_USEDEFAULTCURSORS
}

#[repr(C)]
struct DataObjectVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    get_data: unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut STGMEDIUM) -> HRESULT,
    get_data_here: unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut STGMEDIUM) -> HRESULT,
    query_get_data: unsafe extern "system" fn(*mut c_void, *const FORMATETC) -> HRESULT,
    get_canonical: unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut FORMATETC) -> HRESULT,
    set_data: unsafe extern "system" fn(*mut c_void, *const FORMATETC, *const STGMEDIUM, BOOL) -> HRESULT,
    enum_format_etc: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> HRESULT,
    d_advise: unsafe extern "system" fn(*mut c_void, *const FORMATETC, u32, *mut c_void, *mut u32) -> HRESULT,
    d_unadvise: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
    enum_d_advise: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
struct RawFileDataObject {
    vtbl: &'static DataObjectVtbl,
    refs: AtomicU32,
    paths: Vec<String>,
}

static DATA_OBJ_VTBL: DataObjectVtbl = DataObjectVtbl {
    query_interface: do_qi,
    add_ref: do_add_ref,
    release: do_release,
    get_data: do_get_data,
    get_data_here: do_not_impl_2,
    query_get_data: do_query_get_data,
    get_canonical: do_get_canonical,
    set_data: do_not_impl_set,
    enum_format_etc: do_not_impl_enum,
    d_advise: do_not_impl_adv,
    d_unadvise: do_not_impl_unadv,
    enum_d_advise: do_not_impl_enum_adv,
};

fn build_hdrop_for_paths(paths: &[String]) -> Option<HGLOBAL> {
    let mut wide_chars: Vec<u16> = Vec::new();
    for p in paths {
        wide_chars.extend(p.encode_utf16());
        wide_chars.push(0);
    }
    wide_chars.push(0);

    let hdr_sz = std::mem::size_of::<DROPFILES>();
    let total = hdr_sz + wide_chars.len() * 2;
    unsafe {
        let hmem = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total).ok()?;
        let ptr = GlobalLock(hmem) as *mut u8;
        if ptr.is_null() {
            return None;
        }
        let df = DROPFILES {
            pFiles: hdr_sz as u32,
            pt: windows::Win32::Foundation::POINT { x: 0, y: 0 },
            fNC: BOOL(0),
            fWide: BOOL(1),
        };
        copy_nonoverlapping(&df as *const _ as *const u8, ptr, hdr_sz);
        copy_nonoverlapping(
            wide_chars.as_ptr() as *const u8,
            ptr.add(hdr_sz),
            wide_chars.len() * 2,
        );
        let _ = GlobalUnlock(hmem);
        Some(hmem)
    }
}

unsafe extern "system" fn do_qi(this: *mut c_void, riid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    let iid = *riid;
    if iid == IID_IUNKNOWN || iid == IID_IDATAOBJECT {
        *ppv = this;
        do_add_ref(this);
        S_OK
    } else {
        *ppv = null_mut();
        E_NOINTERFACE
    }
}

unsafe extern "system" fn do_add_ref(this: *mut c_void) -> u32 {
    (*(this as *const RawFileDataObject)).refs.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn do_release(this: *mut c_void) -> u32 {
    let prev = (*(this as *const RawFileDataObject)).refs.fetch_sub(1, Ordering::AcqRel);
    if prev == 1 {
        drop(Box::from_raw(this as *mut RawFileDataObject));
    }
    prev - 1
}

unsafe extern "system" fn do_query_get_data(_this: *mut c_void, pfe: *const FORMATETC) -> HRESULT {
    if pfe.is_null() {
        return DV_E_FORMATETC;
    }
    let fe = &*pfe;
    if fe.cfFormat == CF_HDROP.0
        && fe.dwAspect == DVASPECT_CONTENT.0
        && (fe.tymed & (TYMED_HGLOBAL.0 as u32)) != 0
    {
        S_OK
    } else {
        DV_E_FORMATETC
    }
}

unsafe extern "system" fn do_get_data(
    this: *mut c_void,
    pfe: *const FORMATETC,
    pmed: *mut STGMEDIUM,
) -> HRESULT {
    if pfe.is_null() || pmed.is_null() {
        return E_POINTER;
    }
    if do_query_get_data(this, pfe) != S_OK {
        return DV_E_FORMATETC;
    }
    let obj = &*(this as *const RawFileDataObject);
    let Some(hmem) = build_hdrop_for_paths(&obj.paths) else {
        return DV_E_FORMATETC;
    };
    *pmed = STGMEDIUM {
        tymed: TYMED_HGLOBAL.0 as u32,
        u: STGMEDIUM_0 { hGlobal: hmem },
        pUnkForRelease: std::mem::ManuallyDrop::new(None),
    };
    S_OK
}

unsafe extern "system" fn do_get_canonical(
    _this: *mut c_void,
    _pin: *const FORMATETC,
    pout: *mut FORMATETC,
) -> HRESULT {
    if !pout.is_null() {
        (*pout).ptd = null_mut();
    }
    S_FALSE
}

unsafe extern "system" fn do_not_impl_2(_: *mut c_void, _: *const FORMATETC, _: *mut STGMEDIUM) -> HRESULT {
    E_NOTIMPL
}
unsafe extern "system" fn do_not_impl_set(_: *mut c_void, _: *const FORMATETC, _: *const STGMEDIUM, _: BOOL) -> HRESULT {
    E_NOTIMPL
}
unsafe extern "system" fn do_not_impl_enum(_: *mut c_void, _: u32, pp: *mut *mut c_void) -> HRESULT {
    if !pp.is_null() {
        *pp = null_mut();
    }
    E_NOTIMPL
}
unsafe extern "system" fn do_not_impl_adv(_: *mut c_void, _: *const FORMATETC, _: u32, _: *mut c_void, _: *mut u32) -> HRESULT {
    E_NOTIMPL
}
unsafe extern "system" fn do_not_impl_unadv(_: *mut c_void, _: u32) -> HRESULT {
    E_NOTIMPL
}
unsafe extern "system" fn do_not_impl_enum_adv(_: *mut c_void, pp: *mut *mut c_void) -> HRESULT {
    if !pp.is_null() {
        *pp = null_mut();
    }
    E_NOTIMPL
}

fn start_ole_drag_files(paths: Vec<String>) {
    if paths.is_empty() {
        return;
    }
    unsafe {
        let raw_do = Box::into_raw(Box::new(RawFileDataObject {
            vtbl: &DATA_OBJ_VTBL,
            refs: AtomicU32::new(1),
            paths,
        })) as *mut c_void;
        let raw_ds = Box::into_raw(Box::new(RawDropSource {
            vtbl: &DROP_SOURCE_VTBL,
            refs: AtomicU32::new(1),
        })) as *mut c_void;

        let data_obj = IDataObject::from_raw(raw_do);
        let drop_src = IDropSource::from_raw(raw_ds);
        let mut effect = DROPEFFECT(0);
        let _ = DoDragDrop(
            &data_obj,
            &drop_src,
            DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK,
            &mut effect,
        );
    }
}

// ============================================================================
// Pocket Shelf State & Liquid Glass UI
// ============================================================================

struct PocketItem {
    path: String,
    name: String,
    icon: Option<Bitmap>,
}

struct PocketApp {
    hwnd: HWND,
    suite_cfg: SuiteConfig,
    theme: SuiteTheme,
    mon_bounds: RectI,
    work_area: RectI,
    dpi: f32,
    is_open: bool,
    items: Vec<PocketItem>,
    r_close: RectI,
    r_paste: RectI,
    r_clear: RectI,
    r_drag_all: RectI,
    r_rows: Vec<(RectI, RectI)>, // (row_rect, remove_btn_rect)
    hover_id: i32,               // 1=close, 2=clear, 3=drag_all, 4=paste, 100+i=row, 200+i=remove
    drag_arm: Option<(i32, PointI)>, // (0=all, 1+idx=single)
    edge_drag_since: Option<Instant>,
    tracking_mouse: bool,
    back_buffer: Option<Bitmap>,
    backdrop: FrostedBackdrop,
}

static TOGGLE_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static RELOAD_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static SUITE_RELOAD_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static ACTION_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static QUIT_ALL_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static THEME_SYNC_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static USE_HAND_ATOMIC: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static APP: RefCell<Option<PocketApp>> = const { RefCell::new(None) };
}

fn with_app<F: FnOnce(&mut PocketApp)>(f: F) {
    APP.with(|c| {
        if let Some(ref mut a) = *c.borrow_mut() {
            f(a);
        }
    });
}

fn unpack_pt(lp: LPARAM) -> PointI {
    PointI::new((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32)
}

fn load_file_icon(path: &str) -> Option<Bitmap> {
    let w = to_wide(path);
    unsafe {
        let mut sfi = SHFILEINFOW::default();
        let res = SHGetFileInfoW(
            PCWSTR(w.as_ptr()),
            windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if res != 0 && !sfi.hIcon.is_invalid() {
            let bmp = Bitmap::from_hicon(sfi.hIcon);
            let _ = DestroyIcon(sfi.hIcon);
            return bmp;
        }
    }
    None
}

impl PocketApp {
    fn s(&self, v: f32) -> i32 {
        scale(v, self.dpi)
    }

    fn apply_suite_settings(&mut self) {
        self.suite_cfg = SuiteConfig::load();
        self.theme = load_active_theme();
        unsafe {
            let _ = UnregisterHotKey(self.hwnd, HOTKEY_ID);
            let hk = self.suite_cfg.hotkey_pocket;
            if hk.vk != 0 {
                let _ = RegisterHotKey(self.hwnd, HOTKEY_ID, HOT_KEY_MODIFIERS(hk.mods), hk.vk);
            }
        }
        let mon = resolve_target_monitor(self.suite_cfg.target_monitor);
        self.mon_bounds = mon.bounds;
        self.work_area = mon.work_area;
        self.dpi = mon.dpi_scale;
        if !self.suite_cfg.enable_pocket {
            self.close_shelf();
        } else if self.is_open {
            self.render();
        }
    }

    fn open_shelf(&mut self) {
        if !self.suite_cfg.enable_pocket
            || is_fullscreen_game_or_video_active(self.hwnd, self.hwnd, self.mon_bounds)
        {
            return;
        }
        let mon = resolve_target_monitor(self.suite_cfg.target_monitor);
        self.mon_bounds = mon.bounds;
        self.work_area = mon.work_area;
        self.dpi = mon.dpi_scale;
        if !self.is_open {
            self.backdrop.capture_monitor(self.mon_bounds);
        }
        self.is_open = true;
        self.render();
    }

    fn close_shelf(&mut self) {
        self.is_open = false;
        self.drag_arm = None;
        self.back_buffer = None;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    fn toggle_shelf(&mut self) {
        if self.is_open {
            self.close_shelf();
        } else {
            self.open_shelf();
        }
    }

    fn add_file(&mut self, path_str: String) {
        self.add_file_with_icon(path_str, None);
    }

    fn add_file_with_icon(&mut self, path_str: String, custom_icon: Option<Bitmap>) {
        if path_str.is_empty() || self.items.iter().any(|i| i.path.eq_ignore_ascii_case(&path_str)) {
            return;
        }
        let p = PathBuf::from(&path_str);
        if !p.exists() {
            return;
        }
        let name = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&path_str)
            .to_string();
        let icon = custom_icon.or_else(|| load_file_icon(&path_str));
        self.items.push(PocketItem {
            path: path_str,
            name,
            icon,
        });
        if self.items.len() > 24 {
            self.items.remove(0);
        }
    }

    /// Pastes copied files (`CF_HDROP`), screenshots/images (`CF_BITMAP`), or file path text
    /// directly from the Windows clipboard into Aether Pocket.
    fn paste_from_clipboard(&mut self) -> bool {
        let mut added_paths: Vec<String> = Vec::new();
        let mut saved_screenshot: Option<(String, Option<Bitmap>)> = None;

        unsafe {
            if !OpenClipboard(self.hwnd).as_bool() {
                return false;
            }

            if IsClipboardFormatAvailable(CF_HDROP_FMT).as_bool() {
                let raw = GetClipboardData(CF_HDROP_FMT);
                if !raw.is_null() {
                    let hdrop = HDROP(raw);
                    let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
                    for i in 0..count {
                        let len = DragQueryFileW(hdrop, i, None);
                        if len > 0 {
                            let mut buf = vec![0u16; (len as usize) + 2];
                            DragQueryFileW(hdrop, i, Some(&mut buf));
                            added_paths.push(from_wide_nul(&buf));
                        }
                    }
                }
            } else if IsClipboardFormatAvailable(CF_BITMAP_FMT).as_bool() {
                let raw = GetClipboardData(CF_BITMAP_FMT);
                if !raw.is_null() {
                    let hbmp = HBITMAP(raw);
                    if let Some(bmp) = Bitmap::from_hbitmap(hbmp) {
                        let dir = std::env::temp_dir().join("AetherPocket");
                        let _ = std::fs::create_dir_all(&dir);
                        let fname = format!("screenshot_{}.png", unix_millis_stamp());
                        let out_path = dir.join(fname);
                        if bmp.save_png(&out_path) {
                            // Build crisp square thumbnail icon for the shelf row
                            let thumb_sz = 32;
                            let thumb = Bitmap::new_argb(thumb_sz, thumb_sz).map(|tb| {
                                if let Some(g) = Graphics::from_bitmap(&tb) {
                                    g.clear_transparent_and_setup();
                                    let m = bmp.width().min(bmp.height()).max(1);
                                    g.draw_image_crop(
                                        &bmp,
                                        RectI::new(0, 0, thumb_sz, thumb_sz),
                                        RectI::new(
                                            (bmp.width() - m) / 2,
                                            (bmp.height() - m) / 2,
                                            m,
                                            m,
                                        ),
                                    );
                                }
                                tb
                            });
                            saved_screenshot =
                                Some((out_path.to_string_lossy().into_owned(), thumb));
                        }
                    }
                }
            } else if IsClipboardFormatAvailable(CF_UNICODETEXT_FMT).as_bool() {
                let raw = GetClipboardData(CF_UNICODETEXT_FMT);
                if !raw.is_null() {
                    let ptr = GlobalLock(HGLOBAL(raw)) as *const u16;
                    if !ptr.is_null() {
                        let mut len = 0usize;
                        while len < 1024 && *ptr.add(len) != 0 {
                            len += 1;
                        }
                        let s = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
                        let _ = GlobalUnlock(HGLOBAL(raw));
                        let trimmed = s.trim().trim_matches('"');
                        if !trimmed.is_empty() && PathBuf::from(trimmed).exists() {
                            added_paths.push(trimmed.to_string());
                        }
                    }
                }
            }

            let _ = CloseClipboard();
        }

        let mut changed = false;
        for p in added_paths {
            self.add_file(p);
            changed = true;
        }
        if let Some((path, thumb)) = saved_screenshot {
            self.add_file_with_icon(path, thumb);
            changed = true;
        }
        if changed {
            if self.is_open {
                self.render();
            } else {
                self.open_shelf();
            }
        }
        changed
    }

    fn render(&mut self) {
        let pad = self.s(14.0);
        let cw = self.s(252.0);
        let ch = self.s(336.0);
        let win_w = cw + pad * 2;
        let win_h = ch + pad * 2;
        let left = self.work_area.left() + self.s(12.0) - pad;
        let top = self.work_area.top() + (self.work_area.height - win_h) / 2;

        let need_new = match &self.back_buffer {
            Some(b) => b.width() != win_w || b.height() != win_h,
            None => true,
        };
        if need_new {
            self.back_buffer = Bitmap::new(win_w, win_h);
        }
        let Some(bmp) = self.back_buffer.take() else {
            return;
        };

        self.r_rows.clear();
        self.r_drag_all = RectI::empty();
        self.r_clear = RectI::empty();

        if let Some(g) = Graphics::from_bitmap(&bmp) {
            g.clear_transparent_and_setup();
            let card = RectI::new(pad, pad, cw, ch);
            let rad = self.s(20.0);

            for i in (1..=4).rev() {
                let sp = self.s(i as f32 * 2.5);
                let sr = RectI::new(
                    card.x - sp / 2,
                    card.y + self.s(i as f32 * 1.4),
                    card.width + sp,
                    card.height + sp / 2,
                );
                if let Some(p) = GraphicsPath::round_rect(sr, rad + sp / 2) {
                    let sb = SolidBrush::new(Color::argb(22, 3, 5, 14));
                    g.fill_path(&sb, &p);
                }
            }

            if let Some(cp) = GraphicsPath::round_rect(card, rad) {
                g.set_clip_path(&cp, COMBINE_MODE_REPLACE);

                let mut drew_blur = false;
                if self.suite_cfg.acrylic_blur_enabled {
                    let scr = RectI::new(left + pad, top + pad, cw, ch);
                    drew_blur = self.backdrop.draw_aligned(
                        &g,
                        card,
                        scr,
                        self.suite_cfg.acrylic_blur_opacity,
                    );
                }

                let th = &self.theme;
                let bg_top = if drew_blur {
                    SuiteTheme::with_alpha(th.bg_top, th.bg_top.a().min(176))
                } else {
                    SuiteTheme::with_alpha(th.bg_top, th.bg_top.a().max(216))
                };
                let bg_bot = if drew_blur {
                    SuiteTheme::with_alpha(th.bg_bot, th.bg_bot.a().min(196))
                } else {
                    SuiteTheme::with_alpha(th.bg_bot, th.bg_bot.a().max(230))
                };
                let bg = LinearGradientBrush::new_i(
                    PointI::new(card.x, card.y),
                    PointI::new(card.right(), card.bottom()),
                    bg_top,
                    bg_bot,
                );
                g.fill_rect_i(&bg, card);

                let sheen = LinearGradientBrush::new_i(
                    PointI::new(card.x, card.y),
                    PointI::new(card.x, card.y + self.s(42.0)),
                    SuiteTheme::with_alpha(th.sub_top, 46),
                    Color::argb(0, th.sub_top.r(), th.sub_top.g(), th.sub_top.b()),
                );
                g.fill_rect_i(&sheen, RectI::new(card.x, card.y, card.width, self.s(42.0)));

                let lang = self.suite_cfg.lang();
                let f_hdr = Font::new("Segoe UI Semibold", 9.6);
                let f_item = Font::new("Segoe UI Semibold", 8.0);
                let f_sub = Font::new("Segoe UI", 7.4);
                let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);
                let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);
                let wb = SolidBrush::new(th.text_main);
                let sub_b = SolidBrush::new(th.text_sub);

                // Header
                let title = if self.items.is_empty() {
                    tr(lang, "Aether Pocket", "Aether Pocket").to_string()
                } else {
                    format!("Pocket ({})", self.items.len())
                };
                self.r_close = RectI::new(
                    card.right() - self.s(32.0),
                    card.y + self.s(10.0),
                    self.s(22.0),
                    self.s(22.0),
                );
                let paste_w = self.s(82.0);
                self.r_paste = RectI::new(
                    self.r_close.left() - paste_w - self.s(6.0),
                    card.y + self.s(9.0),
                    paste_w,
                    self.s(23.0),
                );
                g.draw_string(
                    &title,
                    &f_hdr,
                    &wb,
                    RectF::new(
                        (card.x + self.s(14.0)) as f32,
                        (card.y + self.s(10.0)) as f32,
                        (self.r_paste.left() - card.x - self.s(18.0)).max(self.s(60.0)) as f32,
                        self.s(24.0) as f32,
                    ),
                    &sf_l,
                );
                if let Some(pp) = GraphicsPath::round_rect(self.r_paste, self.s(8.0)) {
                    let pb = SolidBrush::new(SuiteTheme::with_alpha(
                        th.sub_top,
                        if self.hover_id == 4 { 92 } else { 44 },
                    ));
                    let ppen = Pen::new(SuiteTheme::with_alpha(th.sub_rim, 115), 1.0);
                    g.fill_path(&pb, &pp);
                    g.draw_path(&ppen, &pp);
                }
                g.draw_string(
                    tr(lang, "+ Вставити", "+ Paste"),
                    &f_sub,
                    &wb,
                    RectF::from_rect(self.r_paste),
                    &sf_c,
                );
                if self.hover_id == 1 {
                    let hb = SolidBrush::new(SuiteTheme::with_alpha(th.sub_top, 64));
                    g.fill_ellipse_i(&hb, self.r_close);
                }
                g.draw_string("✕", &f_sub, &wb, RectF::from_rect(self.r_close), &sf_c);

                let sep = Pen::new(SuiteTheme::with_alpha(th.sub_rim, 55), 1.0);
                g.draw_line(
                    &sep,
                    (card.x + self.s(12.0)) as f32,
                    (card.y + self.s(40.0)) as f32,
                    (card.right() - self.s(12.0)) as f32,
                    (card.y + self.s(40.0)) as f32,
                );

                // Drop body
                let list_top = card.y + self.s(48.0);
                let list_bot = card.bottom() - self.s(52.0);
                if self.items.is_empty() {
                    let dz = RectI::new(
                        card.x + self.s(14.0),
                        list_top + self.s(8.0),
                        card.width - self.s(28.0),
                        list_bot - list_top - self.s(16.0),
                    );
                    if let Some(dp) = GraphicsPath::round_rect(dz, self.s(14.0)) {
                        let dpen = Pen::new(SuiteTheme::with_alpha(th.sub_rim, 95), 1.2);
                        g.draw_path(&dpen, &dp);
                    }
                    g.draw_string(
                        tr(
                            lang,
                            "Перетягни файли сюди\nабо натисни «+ Вставити»\n(скрін із буфера / Ctrl+V)\n\nПотім тягни купою у Telegram",
                            "Drop files here\nor click '+ Paste'\n(clipboard screenshot / Ctrl+V)\n\nThen drag into Telegram",
                        ),
                        &f_sub,
                        &sub_b,
                        RectF::from_rect(dz),
                        &sf_c,
                    );
                } else {
                    let row_h = self.s(34.0);
                    let mut ry = list_top;
                    for (i, it) in self.items.iter().take(6).enumerate() {
                        if ry + row_h > list_bot {
                            break;
                        }
                        let rr = RectI::new(card.x + self.s(12.0), ry, card.width - self.s(24.0), row_h);
                        let rm_r = RectI::new(rr.right() - self.s(24.0), rr.y + self.s(7.0), self.s(20.0), self.s(20.0));
                        self.r_rows.push((rr, rm_r));

                        let hov_row = self.hover_id == (100 + i as i32);
                        let hov_rm = self.hover_id == (200 + i as i32);
                        if let Some(rp) = GraphicsPath::round_rect(rr, self.s(9.0)) {
                            let rb = SolidBrush::new(SuiteTheme::with_alpha(
                                if hov_row { th.accent1 } else { th.sub_top },
                                if hov_row { 64 } else { 32 },
                            ));
                            g.fill_path(&rb, &rp);
                        }
                        let isz = self.s(22.0);
                        let ir = RectI::new(rr.x + self.s(6.0), rr.y + (rr.height - isz) / 2, isz, isz);
                        if let Some(ref ic) = it.icon {
                            g.draw_image_rect(ic, ir);
                        }
                        g.draw_string(
                            &it.name,
                            &f_item,
                            &wb,
                            RectF::new(
                                (ir.right() + self.s(8.0)) as f32,
                                rr.y as f32,
                                (rm_r.left() - ir.right() - self.s(10.0)) as f32,
                                rr.height as f32,
                            ),
                            &sf_l,
                        );
                        if hov_rm {
                            let rmb = SolidBrush::new(Color::argb(72, 240, 95, 110));
                            g.fill_ellipse_i(&rmb, rm_r);
                        }
                        g.draw_string("✕", &f_sub, if hov_rm { &wb } else { &sub_b }, RectF::from_rect(rm_r), &sf_c);
                        ry += row_h + self.s(4.0);
                    }
                }

                // Bottom action bar: Drag All + Clear
                let bar_y = card.bottom() - self.s(42.0);
                let btn_h = self.s(30.0);
                let clear_w = self.s(68.0);
                self.r_drag_all = RectI::new(
                    card.x + self.s(12.0),
                    bar_y,
                    card.width - clear_w - self.s(30.0),
                    btn_h,
                );
                self.r_clear = RectI::new(card.right() - self.s(12.0) - clear_w, bar_y, clear_w, btn_h);

                if let Some(p) = GraphicsPath::round_rect(self.r_drag_all, self.s(10.0)) {
                    let enabled = !self.items.is_empty();
                    let bg = LinearGradientBrush::new_i(
                        PointI::new(self.r_drag_all.x, self.r_drag_all.y),
                        PointI::new(self.r_drag_all.right(), self.r_drag_all.bottom()),
                        SuiteTheme::with_alpha(
                            th.accent1,
                            if !enabled { 32 } else if self.hover_id == 3 { 185 } else { 135 },
                        ),
                        SuiteTheme::with_alpha(
                            th.accent2,
                            if !enabled { 22 } else if self.hover_id == 3 { 155 } else { 105 },
                        ),
                    );
                    g.fill_path(&bg, &p);
                }
                let drag_lbl = format!(
                    "⠿ {}",
                    tr(lang, "Тягнути все", "Drag All")
                );
                g.draw_string(
                    &drag_lbl,
                    &f_item,
                    if self.items.is_empty() { &sub_b } else { &wb },
                    RectF::from_rect(self.r_drag_all),
                    &sf_c,
                );

                if let Some(p) = GraphicsPath::round_rect(self.r_clear, self.s(10.0)) {
                    let bg = SolidBrush::new(SuiteTheme::with_alpha(
                        th.sub_top,
                        if self.hover_id == 2 { 74 } else { 36 },
                    ));
                    g.fill_path(&bg, &p);
                }
                g.draw_string(
                    tr(lang, "Очист.", "Clear"),
                    &f_sub,
                    &wb,
                    RectF::from_rect(self.r_clear),
                    &sf_c,
                );

                g.reset_clip();
                let rim = Pen::new(SuiteTheme::with_alpha(th.rim_top, 165), (1.25 * self.dpi).max(1.0));
                g.draw_path(&rim, &cp);
            }
        }

        set_layered_bitmap(self.hwnd, &bmp, left, top);
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                left,
                top,
                win_w,
                win_h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        self.back_buffer = Some(bmp);
    }

    fn hit_test(&self, pt: PointI) -> i32 {
        if self.r_close.contains_pt(pt) {
            return 1;
        }
        if self.r_paste.contains_pt(pt) {
            return 4;
        }
        if self.r_clear.contains_pt(pt) {
            return 2;
        }
        if self.r_drag_all.contains_pt(pt) && !self.items.is_empty() {
            return 3;
        }
        for (i, (rr, rm)) in self.r_rows.iter().enumerate() {
            if rm.contains_pt(pt) {
                return 200 + i as i32;
            }
            if rr.contains_pt(pt) {
                return 100 + i as i32;
            }
        }
        0
    }
}

unsafe extern "system" fn pocket_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            if wparam.0 as i32 == HOTKEY_ID {
                with_app(|app| app.toggle_shelf());
            }
            return LRESULT(0);
        }
        WM_TIMER => {
            if wparam.0 == TIMER_EDGE_POLL {
                with_app(|app| {
                    if !app.suite_cfg.enable_pocket || app.is_open {
                        app.edge_drag_since = None;
                        return;
                    }
                    let lbtn_down = (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0;
                    if !lbtn_down {
                        app.edge_drag_since = None;
                        return;
                    }
                    let cur = cursor_pos();
                    let mon = resolve_target_monitor(app.suite_cfg.target_monitor);
                    let near_left = cur.x <= mon.bounds.x + 8
                        && cur.y >= mon.work_area.top() + 80
                        && cur.y <= mon.work_area.bottom() - 80;
                    if near_left {
                        match app.edge_drag_since {
                            Some(ts) if ts.elapsed().as_millis() >= 220 => {
                                app.edge_drag_since = None;
                                app.open_shelf();
                            }
                            None => app.edge_drag_since = Some(Instant::now()),
                            _ => {}
                        }
                    } else {
                        app.edge_drag_since = None;
                    }
                });
            }
            return LRESULT(0);
        }
        WM_DROPFILES => {
            let hdrop = HDROP(wparam.0 as *mut c_void);
            let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
            let mut dropped = Vec::new();
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, None);
                if len > 0 {
                    let mut buf = vec![0u16; (len as usize) + 2];
                    DragQueryFileW(hdrop, i, Some(&mut buf));
                    dropped.push(from_wide_nul(&buf));
                }
            }
            DragFinish(hdrop);
            with_app(|app| {
                for p in dropped {
                    app.add_file(p);
                }
                if app.is_open {
                    app.render();
                } else {
                    app.open_shelf();
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let pt = unpack_pt(lparam);
            let mut drag_paths: Option<Vec<String>> = None;
            with_app(|app| {
                if !app.tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    app.tracking_mouse = true;
                }
                if let Some((mode, start)) = app.drag_arm {
                    if (pt.x - start.x).abs() > 5 || (pt.y - start.y).abs() > 5 {
                        app.drag_arm = None;
                        if mode == 0 {
                            drag_paths = Some(app.items.iter().map(|i| i.path.clone()).collect());
                        } else if let Some(it) = app.items.get((mode - 1) as usize) {
                            drag_paths = Some(vec![it.path.clone()]);
                        }
                    }
                    return;
                }
                let h = app.hit_test(pt);
                USE_HAND_ATOMIC.store(if h != 0 { 1 } else { 0 }, Ordering::Relaxed);
                if h != app.hover_id {
                    app.hover_id = h;
                    app.render();
                }
            });
            if let Some(paths) = drag_paths {
                start_ole_drag_files(paths);
            }
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            USE_HAND_ATOMIC.store(0, Ordering::Relaxed);
            with_app(|app| {
                app.tracking_mouse = false;
                app.drag_arm = None;
                if app.hover_id != 0 {
                    app.hover_id = 0;
                    if app.is_open {
                        app.render();
                    }
                }
            });
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            let hand = USE_HAND_ATOMIC.load(Ordering::Relaxed) != 0;
            if let Ok(cur) = LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }) {
                let _ = SetCursor(cur);
            }
            return LRESULT(1);
        }
        WM_LBUTTONDOWN => {
            let pt = unpack_pt(lparam);
            let _ = SetForegroundWindow(hwnd);
            with_app(|app| {
                let h = app.hit_test(pt);
                match h {
                    1 => app.close_shelf(),
                    2 => {
                        app.items.clear();
                        app.render();
                    }
                    3 => {
                        app.drag_arm = Some((0, pt));
                    }
                    4 => {
                        app.paste_from_clipboard();
                    }
                    100..=199 => {
                        let idx = (h - 100) as usize;
                        if idx < app.items.len() {
                            app.drag_arm = Some((1 + idx as i32, pt));
                        }
                    }
                    200..=299 => {
                        let idx = (h - 200) as usize;
                        if idx < app.items.len() {
                            app.items.remove(idx);
                            app.render();
                        }
                    }
                    _ => {}
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            with_app(|app| app.drag_arm = None);
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            with_app(|app| {
                app.paste_from_clipboard();
            });
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            if vk == VK_ESCAPE.0 {
                with_app(|app| app.close_shelf());
            } else if vk == VK_V.0
                && (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0
            {
                with_app(|app| {
                    app.paste_from_clipboard();
                });
            }
            return LRESULT(0);
        }
        WM_DPICHANGED | WM_DISPLAYCHANGE => {
            with_app(|app| {
                app.dpi = get_window_dpi_scale(hwnd);
                let mon = resolve_target_monitor(app.suite_cfg.target_monitor);
                app.mon_bounds = mon.bounds;
                app.work_area = mon.work_area;
                if app.is_open {
                    app.render();
                }
            });
            return LRESULT(0);
        }
        WM_DESTROY => {
            let _ = KillTimer(hwnd, TIMER_EDGE_POLL);
            let _ = UnregisterHotKey(hwnd, HOTKEY_ID);
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {
            let tm = TOGGLE_MSG_ATOMIC.load(Ordering::Relaxed);
            let rm = RELOAD_MSG_ATOMIC.load(Ordering::Relaxed);
            let srm = SUITE_RELOAD_MSG_ATOMIC.load(Ordering::Relaxed);
            let am = ACTION_MSG_ATOMIC.load(Ordering::Relaxed);
            let qm = QUIT_ALL_MSG_ATOMIC.load(Ordering::Relaxed);
            let thm = THEME_SYNC_MSG_ATOMIC.load(Ordering::Relaxed);
            if thm != 0 && msg == thm {
                with_app(|app| {
                    app.theme = load_active_theme();
                    if app.is_open {
                        app.render();
                    }
                });
                return LRESULT(0);
            }
            if tm != 0 && msg == tm {
                with_app(|app| app.toggle_shelf());
                return LRESULT(0);
            }
            if (rm != 0 && msg == rm) || (srm != 0 && msg == srm) {
                with_app(|app| app.apply_suite_settings());
                return LRESULT(0);
            }
            if (am != 0 && msg == am && wparam.0 == ACT_MODULE_QUIT) || (qm != 0 && msg == qm) {
                PostQuitMessage(0);
                return LRESULT(0);
            }
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub fn run() {
    set_dpi_aware();
    let Some(_guard) = acquire_single_instance(MUTEX_POCKET, MSG_POCKET_TOGGLE) else {
        return;
    };

    unsafe {
        let _ = OleInitialize(None);
    }

    TOGGLE_MSG_ATOMIC.store(register_window_message(MSG_POCKET_TOGGLE), Ordering::Relaxed);
    RELOAD_MSG_ATOMIC.store(register_window_message(MSG_POCKET_RELOAD), Ordering::Relaxed);
    SUITE_RELOAD_MSG_ATOMIC.store(register_window_message(MSG_SUITE_CONFIG_RELOAD), Ordering::Relaxed);
    ACTION_MSG_ATOMIC.store(register_window_message(MSG_POCKET_ACTION), Ordering::Relaxed);
    QUIT_ALL_MSG_ATOMIC.store(register_window_message(MSG_SUITE_QUIT_ALL), Ordering::Relaxed);
    THEME_SYNC_MSG_ATOMIC.store(register_window_message(MSG_THEME_SYNC), Ordering::Relaxed);

    let suite_cfg = SuiteConfig::load();
    let mon = resolve_target_monitor(suite_cfg.target_monitor);

    unsafe {
        let hinst = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
        let cls = to_wide("AetherPocketShelfClass");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(pocket_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(cls.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let title = to_wide("Aether Pocket");
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_ACCEPTFILES,
            PCWSTR(cls.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            mon.work_area.left(),
            mon.work_area.top(),
            10,
            10,
            HWND::default(),
            None,
            hinst,
            None,
        )
        .unwrap_or_default();
        if hwnd.0.is_null() {
            OleUninitialize();
            return;
        }
        DragAcceptFiles(hwnd, true);
        apply_window_blur(hwnd, false, false, 0);
        let _ = ShowWindow(hwnd, SW_HIDE);

        let hk = suite_cfg.hotkey_pocket;
        if hk.vk != 0 {
            let _ = RegisterHotKey(hwnd, HOTKEY_ID, HOT_KEY_MODIFIERS(hk.mods), hk.vk);
        }

        let app = PocketApp {
            hwnd,
            suite_cfg,
            theme: load_active_theme(),
            mon_bounds: mon.bounds,
            work_area: mon.work_area,
            dpi: mon.dpi_scale,
            is_open: false,
            items: Vec::new(),
            r_close: RectI::empty(),
            r_paste: RectI::empty(),
            r_clear: RectI::empty(),
            r_drag_all: RectI::empty(),
            r_rows: Vec::new(),
            hover_id: 0,
            drag_arm: None,
            edge_drag_since: None,
            tracking_mouse: false,
            back_buffer: None,
            backdrop: FrostedBackdrop::new(),
        };

        APP.with(|c| *c.borrow_mut() = Some(app));
        let _ = SetTimer(hwnd, TIMER_EDGE_POLL, 90, None);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        OleUninitialize();
    }
}
