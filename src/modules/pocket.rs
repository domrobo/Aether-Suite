//! Aether Pocket / Drop Shelf (`AetherSuite.exe --module pocket`).
//! macOS Yoink / Dropover style translucent Liquid Glass shelf on the left edge of the screen:
//! - Drag any file towards the left edge of the monitor (or press `Alt + P`) to slide the shelf out
//! - Drop multiple files/screenshots from different folders (`WM_DROPFILES`)
//! - Drag individual items or ALL collected files together out into Telegram, Discord, Chrome, or Explorer
//!   using native Win32 OLE `DoDragDrop` (`CF_HDROP` `IDataObject` + `IDropSource`).

use std::cell::RefCell;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{BOOL, HGLOBAL, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::HBITMAP;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, TrackMouseEvent, UnregisterHotKey, HOT_KEY_MODIFIERS,
    TME_LEAVE, TRACKMOUSEEVENT, VK_CONTROL, VK_ESCAPE, VK_LBUTTON, VK_V,
};
use windows::Win32::UI::Shell::{
    DragAcceptFiles, DragFinish, DragQueryFileW, SHGetFileInfoW, HDROP, SHFILEINFOW, SHGFI_ICON,
    SHGFI_LARGEICON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow, DispatchMessageW, GetMessageW,
    KillTimer, LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassW, SetCursor,
    SetForegroundWindow, SetTimer, SetWindowPos, ShowWindow, TranslateMessage, HWND_TOPMOST,
    IDC_ARROW, IDC_HAND, MSG, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE, WM_APP,
    WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_DROPFILES, WM_HOTKEY, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONUP, WM_SETCURSOR,
    WM_TIMER, WNDCLASSW, WS_EX_ACCEPTFILES, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

use crate::gdip::{
    Bitmap, Color, Font, Graphics, GraphicsPath, LayeredSurface, LinearGradientBrush, Pen, PointI,
    RectF, RectI, SolidBrush, StringFormat, COMBINE_MODE_REPLACE, STRING_ALIGN_CENTER,
    STRING_ALIGN_NEAR,
};
use crate::i18n::tr;
use crate::services::ole_drop::{
    register_file_drop_target, revoke_file_drop_target, start_ole_drag_files,
};
use crate::services::share_prep::{
    cleanup_stale_pocket_temp_files, convert_image_to_jpeg_temp, drain_pocket_inbox,
    is_supported_image_ext, pack_pocket_items_to_temp_zip, strip_image_metadata_to_temp,
};
use crate::suite_ipc::{
    SuiteConfig, ACT_MODULE_QUIT, ACT_POCKET_INGEST_INBOX, MSG_POCKET_ACTION, MSG_POCKET_RELOAD,
    MSG_POCKET_TOGGLE, MSG_SUITE_CONFIG_RELOAD, MSG_SUITE_QUIT_ALL, MSG_THEME_SYNC, MUTEX_POCKET,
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
const WM_APP_FILE_DRAG_ENTER: u32 = WM_APP + 70;
const WM_APP_STRIP_FILES_DROPPED: u32 = WM_APP + 71;
const WM_APP_PREP_DONE: u32 = WM_APP + 72;

enum PocketPrepResult {
    ZipDone(Result<(String, usize), ()>),
    ReplacedPaths {
        paths: Vec<String>,
        changed_count: usize,
        is_jpg: bool,
    },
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
    strip_hwnd: HWND,
    strip_visible: bool,
    strip_dropped: Arc<Mutex<Vec<String>>>,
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
    r_prep_zip: RectI,
    r_prep_jpg: RectI,
    r_prep_exif: RectI,
    r_rows: Vec<(usize, RectI, RectI)>, // (item_index, row_rect, remove_btn_rect)
    scroll_offset: usize,
    status_msg: String,
    prep_busy: bool,
    prep_slot: Arc<Mutex<Option<PocketPrepResult>>>,
    hover_id: i32,               // 1=close, 2=clear, 3=drag_all, 4=paste, 5=zip, 6=jpg, 7=exif, 100+i=row, 200+i=remove
    drag_arm: Option<(i32, PointI)>, // (0=all, 1+idx=single)
    tracking_mouse: bool,
    surface: Option<LayeredSurface>,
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

fn with_app<R>(f: impl FnOnce(&mut PocketApp) -> R) -> Option<R> {
    APP.with(|c| {
        if let Ok(mut b) = c.try_borrow_mut() {
            b.as_mut().map(f)
        } else {
            None
        }
    })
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

    fn set_strip_visible(&mut self, show: bool) {
        if self.strip_hwnd.0.is_null() || self.strip_visible == show {
            return;
        }
        self.strip_visible = show;
        unsafe {
            if show {
                let sh = (self.work_area.height - 80).max(120);
                let sx = self.mon_bounds.x;
                let sy = self.work_area.top() + 40;
                let sw = 8;
                if let Some(surf) = LayeredSurface::new(sw, sh) {
                    if let Some(g) = surf.graphics() {
                        g.clear_transparent_and_setup();
                        let b = SolidBrush::new(Color::argb(1, 0, 0, 0));
                        g.fill_rect_i(&b, RectI::new(0, 0, sw, sh));
                    }
                    surf.present(self.strip_hwnd, sx, sy, 255);
                }
                let _ = SetWindowPos(
                    self.strip_hwnd,
                    HWND_TOPMOST,
                    sx,
                    sy,
                    sw,
                    sh,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                let _ = ShowWindow(self.strip_hwnd, SW_SHOWNOACTIVATE);
            } else {
                let _ = ShowWindow(self.strip_hwnd, SW_HIDE);
            }
        }
    }

    fn open_shelf(&mut self) {
        self.set_strip_visible(false);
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
            if self.suite_cfg.acrylic_blur_enabled {
                self.backdrop.capture_monitor(self.mon_bounds);
            } else {
                self.backdrop.clear();
            }
        }
        self.is_open = true;
        self.render();
    }

    fn close_shelf(&mut self) {
        self.is_open = false;
        self.drag_arm = None;
        self.surface = None;
        self.backdrop.clear();
        crate::render::release_render_caches();
        if !self.suite_cfg.single_process_mode {
            crate::win_utils::trim_process_working_set();
        }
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
        if self.items.len() > 6 {
            self.scroll_offset = self.items.len() - 6;
        } else {
            self.scroll_offset = 0;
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
                    let max_u16 = (GlobalSize(HGLOBAL(raw)) / 2).min(1024);
                    if max_u16 > 0 {
                        let ptr = GlobalLock(HGLOBAL(raw)) as *const u16;
                        if !ptr.is_null() {
                            let mut len = 0usize;
                            while len < max_u16 && *ptr.add(len) != 0 {
                                len += 1;
                            }
                            let s =
                                String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
                            let _ = GlobalUnlock(HGLOBAL(raw));
                            let trimmed = s.trim().trim_matches('"');
                            if !trimmed.is_empty() && PathBuf::from(trimmed).exists() {
                                added_paths.push(trimmed.to_string());
                            }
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
            self.status_msg.clear();
            if self.is_open {
                self.render();
            } else {
                self.open_shelf();
            }
        }
        changed
    }

    fn ingest_inbox_files(&mut self) {
        let queued = drain_pocket_inbox();
        if queued.is_empty() {
            return;
        }
        for p in queued {
            self.add_file(p);
        }
        self.status_msg = tr(self.suite_cfg.lang(), "Додано зі Spotlight", "Added from Spotlight").to_string();
        if self.is_open {
            self.render();
        } else {
            self.open_shelf();
        }
    }

    fn action_pack_zip(&mut self) {
        if self.items.is_empty() || self.prep_busy {
            return;
        }
        let paths: Vec<String> = self.items.iter().map(|i| i.path.clone()).collect();
        let count = paths.len();
        let lang = self.suite_cfg.lang();
        self.prep_busy = true;
        self.status_msg = tr(lang, "Пакування ZIP...", "Packing ZIP...").to_string();
        self.render();

        let slot = Arc::clone(&self.prep_slot);
        let hwnd_val = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let outcome = match pack_pocket_items_to_temp_zip(&paths) {
                Ok(zip_path) => Ok((zip_path.to_string_lossy().into_owned(), count)),
                Err(_) => Err(()),
            };
            if let Ok(mut g) = slot.lock() {
                *g = Some(PocketPrepResult::ZipDone(outcome));
            }
            unsafe {
                let _ = PostMessageW(
                    HWND(hwnd_val as *mut c_void),
                    WM_APP_PREP_DONE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        });
    }

    fn action_convert_jpg(&mut self) {
        if self.items.is_empty() || self.prep_busy {
            return;
        }
        let paths: Vec<String> = self.items.iter().map(|i| i.path.clone()).collect();
        let lang = self.suite_cfg.lang();
        self.prep_busy = true;
        self.status_msg = tr(lang, "Конвертація JPG...", "Converting JPG...").to_string();
        self.render();

        let slot = Arc::clone(&self.prep_slot);
        let hwnd_val = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let mut changed_count = 0usize;
            let mut out_paths = Vec::with_capacity(paths.len());
            for src in paths {
                let p = PathBuf::from(&src);
                if is_supported_image_ext(&p) {
                    if let Some(jpg_path) = convert_image_to_jpeg_temp(&p, 82) {
                        out_paths.push(jpg_path.to_string_lossy().into_owned());
                        changed_count += 1;
                        continue;
                    }
                }
                out_paths.push(src);
            }
            if let Ok(mut g) = slot.lock() {
                *g = Some(PocketPrepResult::ReplacedPaths {
                    paths: out_paths,
                    changed_count,
                    is_jpg: true,
                });
            }
            unsafe {
                let _ = PostMessageW(
                    HWND(hwnd_val as *mut c_void),
                    WM_APP_PREP_DONE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        });
    }

    fn action_strip_exif(&mut self) {
        if self.items.is_empty() || self.prep_busy {
            return;
        }
        let paths: Vec<String> = self.items.iter().map(|i| i.path.clone()).collect();
        let lang = self.suite_cfg.lang();
        self.prep_busy = true;
        self.status_msg = tr(lang, "Очищення EXIF...", "Stripping EXIF...").to_string();
        self.render();

        let slot = Arc::clone(&self.prep_slot);
        let hwnd_val = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let mut changed_count = 0usize;
            let mut out_paths = Vec::with_capacity(paths.len());
            for src in paths {
                let p = PathBuf::from(&src);
                if is_supported_image_ext(&p) {
                    if let Some(clean_path) = strip_image_metadata_to_temp(&p) {
                        out_paths.push(clean_path.to_string_lossy().into_owned());
                        changed_count += 1;
                        continue;
                    }
                }
                out_paths.push(src);
            }
            if let Ok(mut g) = slot.lock() {
                *g = Some(PocketPrepResult::ReplacedPaths {
                    paths: out_paths,
                    changed_count,
                    is_jpg: false,
                });
            }
            unsafe {
                let _ = PostMessageW(
                    HWND(hwnd_val as *mut c_void),
                    WM_APP_PREP_DONE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        });
    }

    fn apply_prep_result(&mut self) {
        self.prep_busy = false;
        let Some(res) = self.prep_slot.lock().ok().and_then(|mut g| g.take()) else {
            return;
        };
        let lang = self.suite_cfg.lang();
        match res {
            PocketPrepResult::ZipDone(Ok((zip_path, count))) => {
                self.items.clear();
                self.add_file(zip_path);
                self.status_msg = format!("ZIP ({} {})", count, tr(lang, "файл.", "files"));
            }
            PocketPrepResult::ZipDone(Err(())) => {
                self.status_msg = tr(lang, "Помилка ZIP", "ZIP error").to_string();
            }
            PocketPrepResult::ReplacedPaths {
                paths,
                changed_count,
                is_jpg,
            } => {
                if changed_count > 0 {
                    self.items.clear();
                    for p in paths {
                        self.add_file(p);
                    }
                    self.status_msg = if is_jpg {
                        format!("{} → JPG (82%)", changed_count)
                    } else {
                        format!("{} {}", changed_count, tr(lang, "без EXIF", "EXIF stripped"))
                    };
                } else {
                    self.status_msg = tr(lang, "Немає зображень", "No images").to_string();
                }
            }
        }
        if self.is_open {
            self.render();
        }
    }

    fn render(&mut self) {
        let pad = self.s(14.0);
        let cw = self.s(262.0);
        let ch = self.s(368.0);
        let win_w = cw + pad * 2;
        let win_h = ch + pad * 2;
        let left = self.work_area.left() + self.s(12.0) - pad;
        let top = self.work_area.top() + (self.work_area.height - win_h) / 2;

        let need_new = match &self.surface {
            Some(s) => s.width() != win_w || s.height() != win_h,
            None => true,
        };
        if need_new {
            self.surface = LayeredSurface::new(win_w, win_h);
        }
        let Some(surf) = self.surface.take() else {
            return;
        };

        self.r_rows.clear();
        self.r_drag_all = RectI::empty();
        self.r_clear = RectI::empty();
        self.r_prep_zip = RectI::empty();
        self.r_prep_jpg = RectI::empty();
        self.r_prep_exif = RectI::empty();

        if let Some(g) = surf.graphics() {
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
                    let frost_alpha = 0.22 + (self.suite_cfg.acrylic_blur_opacity as f32 / 220.0) * 0.34;
                    drew_blur = self.backdrop.draw_aligned_alpha(
                        &g,
                        card,
                        scr,
                        self.suite_cfg.acrylic_blur_opacity,
                        frost_alpha,
                    );
                }

                let th = &self.theme;
                let bg_top = if drew_blur {
                    SuiteTheme::with_alpha(th.bg_top, th.bg_top.a().min(136))
                } else {
                    SuiteTheme::with_alpha(th.bg_top, th.bg_top.a().clamp(155, 196))
                };
                let bg_bot = if drew_blur {
                    SuiteTheme::with_alpha(th.bg_bot, th.bg_bot.a().min(154))
                } else {
                    SuiteTheme::with_alpha(th.bg_bot, th.bg_bot.a().clamp(172, 210))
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
                let title = if !self.status_msg.is_empty() {
                    self.status_msg.clone()
                } else if self.items.is_empty() {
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
                let has_items = !self.items.is_empty();
                let list_bot = if has_items {
                    card.bottom() - self.s(84.0)
                } else {
                    card.bottom() - self.s(52.0)
                };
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
                    let row_step = row_h + self.s(4.0);
                    let max_vis = (((list_bot - list_top + self.s(4.0)) / row_step).max(1)) as usize;
                    let max_scroll = self.items.len().saturating_sub(max_vis);
                    if self.scroll_offset > max_scroll {
                        self.scroll_offset = max_scroll;
                    }
                    let show_sb = self.items.len() > max_vis;
                    let row_w = card.width - self.s(if show_sb { 32.0 } else { 24.0 });
                    let mut ry = list_top;
                    for (i, it) in self
                        .items
                        .iter()
                        .enumerate()
                        .skip(self.scroll_offset)
                        .take(max_vis)
                    {
                        if ry + row_h > list_bot {
                            break;
                        }
                        let rr = RectI::new(card.x + self.s(12.0), ry, row_w, row_h);
                        let rm_r = RectI::new(rr.right() - self.s(24.0), rr.y + self.s(7.0), self.s(20.0), self.s(20.0));
                        self.r_rows.push((i, rr, rm_r));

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
                        ry += row_step;
                    }
                    if show_sb {
                        let sb_x = card.right() - self.s(14.0);
                        let sb_w = self.s(4.0).max(3);
                        let track_h = (list_bot - list_top - self.s(4.0)).max(24);
                        let track_r = RectI::new(sb_x, list_top, sb_w, track_h);
                        if let Some(tp) = GraphicsPath::round_rect(track_r, sb_w) {
                            let tb = SolidBrush::new(SuiteTheme::with_alpha(th.sub_rim, 40));
                            g.fill_path(&tb, &tp);
                        }
                        let thumb_h = ((track_h * max_vis as i32) / (self.items.len() as i32))
                            .clamp(self.s(18.0), track_h);
                        let travel = (track_h - thumb_h).max(0);
                        let thumb_y = list_top
                            + if max_scroll > 0 {
                                (travel * self.scroll_offset as i32) / (max_scroll as i32)
                            } else {
                                0
                            };
                        let thumb_r = RectI::new(sb_x, thumb_y, sb_w, thumb_h);
                        if let Some(thp) = GraphicsPath::round_rect(thumb_r, sb_w) {
                            let thb = SolidBrush::new(SuiteTheme::with_alpha(th.accent1, 165));
                            g.fill_path(&thb, &thp);
                        }
                    }
                }

                // Share-Prep toolbar: ZIP | -> JPG | NoEXIF (shown when shelf has items)
                if has_items {
                    let prep_y = card.bottom() - self.s(74.0);
                    let prep_h = self.s(24.0);
                    let gap = self.s(6.0);
                    let bw = (card.width - self.s(24.0) - gap * 2) / 3;
                    let r_zip = RectI::new(card.x + self.s(12.0), prep_y, bw, prep_h);
                    let r_jpg = RectI::new(r_zip.right() + gap, prep_y, bw, prep_h);
                    let r_exif = RectI::new(r_jpg.right() + gap, prep_y, card.right() - self.s(12.0) - (r_jpg.right() + gap), prep_h);
                    self.r_prep_zip = r_zip;
                    self.r_prep_jpg = r_jpg;
                    self.r_prep_exif = r_exif;

                    for (hid, br, lbl) in [
                        (5, r_zip, "ZIP"),
                        (6, r_jpg, "→ JPG"),
                        (7, r_exif, "NoEXIF"),
                    ] {
                        if let Some(p) = GraphicsPath::round_rect(br, self.s(8.0)) {
                            let bg = SolidBrush::new(SuiteTheme::with_alpha(
                                if self.hover_id == hid { th.accent1 } else { th.sub_top },
                                if self.hover_id == hid { 88 } else { 36 },
                            ));
                            let rim = Pen::new(SuiteTheme::with_alpha(th.sub_rim, 85), 1.0);
                            g.fill_path(&bg, &p);
                            g.draw_path(&rim, &p);
                        }
                        g.draw_string(lbl, &f_sub, &wb, RectF::from_rect(br), &sf_c);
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

        surf.present(self.hwnd, left, top, 255);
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
        self.surface = Some(surf);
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
        if !self.r_prep_zip.is_empty() && self.r_prep_zip.contains_pt(pt) {
            return 5;
        }
        if !self.r_prep_jpg.is_empty() && self.r_prep_jpg.contains_pt(pt) {
            return 6;
        }
        if !self.r_prep_exif.is_empty() && self.r_prep_exif.contains_pt(pt) {
            return 7;
        }
        for &(real_idx, rr, rm) in &self.r_rows {
            if rm.contains_pt(pt) {
                return 200 + real_idx as i32;
            }
            if rr.contains_pt(pt) {
                return 100 + real_idx as i32;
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
                        app.set_strip_visible(false);
                        return;
                    }
                    let lbtn_down = (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0;
                    if !lbtn_down {
                        app.set_strip_visible(false);
                        return;
                    }
                    // Arm the invisible 8px OLE `IDropTarget` edge strip ONLY while LMB is held
                    // near the left screen edge. Plain mouse drags / window snaps never trigger
                    // `IDropTarget::DragEnter(CF_HDROP)` — only genuine file drags open Pocket!
                    let cur = cursor_pos();
                    let near_left = cur.x <= app.mon_bounds.x + 28
                        && cur.y >= app.work_area.top() + 40
                        && cur.y <= app.work_area.bottom() - 40;
                    if near_left
                        && !is_fullscreen_game_or_video_active(
                            app.hwnd,
                            app.strip_hwnd,
                            app.mon_bounds,
                        )
                    {
                        app.set_strip_visible(true);
                    } else {
                        app.set_strip_visible(false);
                    }
                });
            }
            return LRESULT(0);
        }
        WM_APP_FILE_DRAG_ENTER => {
            with_app(|app| {
                app.set_strip_visible(false);
                if app.suite_cfg.enable_pocket && !app.is_open {
                    app.open_shelf();
                }
            });
            return LRESULT(0);
        }
        WM_APP_STRIP_FILES_DROPPED => {
            with_app(|app| {
                app.set_strip_visible(false);
                let dropped: Vec<String> = app
                    .strip_dropped
                    .lock()
                    .ok()
                    .map(|mut v| v.drain(..).collect())
                    .unwrap_or_default();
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
        WM_APP_PREP_DONE => {
            with_app(|app| app.apply_prep_result());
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
                        app.scroll_offset = 0;
                        app.status_msg.clear();
                        app.render();
                    }
                    3 => {
                        app.drag_arm = Some((0, pt));
                    }
                    4 => {
                        app.paste_from_clipboard();
                    }
                    5 => app.action_pack_zip(),
                    6 => app.action_convert_jpg(),
                    7 => app.action_strip_exif(),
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
                            let max_s = app.items.len().saturating_sub(6);
                            if app.scroll_offset > max_s {
                                app.scroll_offset = max_s;
                            }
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
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
            with_app(|app| {
                if !app.is_open || app.items.len() <= 6 {
                    return;
                }
                let max_scroll = app.items.len().saturating_sub(6);
                let next = if delta > 0 {
                    app.scroll_offset.saturating_sub(1)
                } else {
                    (app.scroll_offset + 1).min(max_scroll)
                };
                if next != app.scroll_offset {
                    app.scroll_offset = next;
                    app.render();
                }
            });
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
            with_app(|app| {
                if !app.strip_hwnd.0.is_null() {
                    revoke_file_drop_target(app.strip_hwnd);
                    let _ = DestroyWindow(app.strip_hwnd);
                    app.strip_hwnd = HWND::default();
                }
            });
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
                    let next = load_active_theme();
                    if next == app.theme {
                        return;
                    }
                    app.theme = next;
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
            if am != 0 && msg == am && wparam.0 == ACT_POCKET_INGEST_INBOX {
                with_app(|app| app.ingest_inbox_files());
                return LRESULT(0);
            }
            if (am != 0 && msg == am && wparam.0 == ACT_MODULE_QUIT) || (qm != 0 && msg == qm) {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn strip_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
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

        let strip_cls = to_wide("AetherPocketEdgeStripClass");
        let strip_wc = WNDCLASSW {
            lpfnWndProc: Some(strip_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(strip_cls.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&strip_wc);
        let strip_hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            PCWSTR(strip_cls.as_ptr()),
            PCWSTR::null(),
            WS_POPUP,
            mon.bounds.x,
            mon.work_area.top() + 40,
            8,
            (mon.work_area.height - 80).max(120),
            HWND::default(),
            None,
            hinst,
            None,
        )
        .unwrap_or_default();
        let strip_dropped: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        if !strip_hwnd.0.is_null() {
            let _ = ShowWindow(strip_hwnd, SW_HIDE);
            let _ = register_file_drop_target(
                strip_hwnd,
                hwnd,
                WM_APP_FILE_DRAG_ENTER,
                WM_APP_STRIP_FILES_DROPPED,
                Arc::clone(&strip_dropped),
            );
        }

        let hk = suite_cfg.hotkey_pocket;
        if hk.vk != 0 {
            let _ = RegisterHotKey(hwnd, HOTKEY_ID, HOT_KEY_MODIFIERS(hk.mods), hk.vk);
        }

        let app = PocketApp {
            hwnd,
            strip_hwnd,
            strip_visible: false,
            strip_dropped,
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
            r_prep_zip: RectI::empty(),
            r_prep_jpg: RectI::empty(),
            r_prep_exif: RectI::empty(),
            r_rows: Vec::new(),
            scroll_offset: 0,
            status_msg: String::new(),
            prep_busy: false,
            prep_slot: Arc::new(Mutex::new(None)),
            hover_id: 0,
            drag_arm: None,
            tracking_mouse: false,
            surface: None,
            backdrop: FrostedBackdrop::new(),
        };

        APP.with(|c| *c.borrow_mut() = Some(app));
        with_app(|app| app.ingest_inbox_files());
        std::thread::spawn(|| {
            let empty = std::collections::HashSet::new();
            cleanup_stale_pocket_temp_files(&empty);
        });
        let _ = SetTimer(hwnd, TIMER_EDGE_POLL, 80, None);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        // Revoke OLE IDropTarget, destroy windows, and drop GDI+/surface state BEFORE OleUninitialize!
        let _ = KillTimer(hwnd, TIMER_EDGE_POLL);
        let _ = UnregisterHotKey(hwnd, HOTKEY_ID);
        APP.with(|c| {
            if let Some(mut app) = c.borrow_mut().take() {
                if !app.strip_hwnd.0.is_null() {
                    revoke_file_drop_target(app.strip_hwnd);
                    let _ = DestroyWindow(app.strip_hwnd);
                    app.strip_hwnd = HWND::default();
                }
            }
        });
        let _ = DestroyWindow(hwnd);
        OleUninitialize();
    }
}
