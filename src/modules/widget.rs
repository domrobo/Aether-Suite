//! Aether Media Widget module (`AetherSuite.exe --module widget`).
//! Draggable Liquid Glass desktop music player connected natively to Windows Media Controls (SMTC)
//! with album-art chromatic refraction aura, live equalizer, smooth marquee, compact mode,
//! smart desktop-only visibility (stays above Wallpaper Engine, hides under app windows),
//! and custom Liquid Glass context menu.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, UnregisterHotKey,
    HOT_KEY_MODIFIERS, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, KillTimer,
    LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassW, SetCursor, SetForegroundWindow,
    SetTimer, SetWindowPos, ShowWindow, TranslateMessage, HICON, HWND_TOPMOST, IDC_ARROW, IDC_HAND,
    MSG, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_ACTIVATE, WM_APP, WM_CLOSE, WM_DESTROY,
    WM_DISPLAYCHANGE, WM_DPICHANGED, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_TIMER, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::core::media_hub::{MediaCmd, MediaHub, MediaSubGuard};
use crate::core::render_cache::StaticLayerCache;
use crate::ecosystem::{fetch_synced_lyrics, LyricsTrack};
use crate::gdip::{
    set_layered_bitmap, Bitmap, Color, Font, Graphics, GraphicsPath, LinearGradientBrush,
    PathGradientBrush, Pen, PointF, PointI, RectF, RectI, SolidBrush, StringFormat,
    COMBINE_MODE_INTERSECT, COMBINE_MODE_REPLACE, STRING_ALIGN_CENTER, STRING_ALIGN_FAR,
    STRING_ALIGN_NEAR,
};
use crate::i18n::tr;
use crate::smtc::MediaSnapshot;
use crate::suite_ipc::{
    broadcast_msg, is_mutex_alive, is_suite_autostart_enabled, open_launcher_window,
    set_suite_autostart_enabled, SuiteConfig, WidgetConfig, ACT_MODULE_QUIT, ACT_WIDGET_RESET_POS,
    MSG_ISLAND_MANUAL_TRACK, MSG_SUITE_CONFIG_RELOAD, MSG_SUITE_QUIT_ALL, MSG_THEME_SYNC,
    MSG_WIDGET_ACTION, MSG_WIDGET_RELOAD, MUTEX_LAUNCHER,
};
use crate::theme::{load_active_theme, SuiteTheme};
use crate::sys_controls::{get_master_volume, set_master_volume};
use crate::tray::{show_tray_popup_menu, TrayIcon, TrayMenuEntry};
use crate::win_utils::{
    acquire_single_instance, apply_window_blur_clipped, cursor_pos, exe_dir, get_window_dpi_scale,
    is_widget_area_clear, register_window_message, resolve_target_monitor, scale, set_dpi_aware,
    to_wide, FrostedBackdrop,
};

const HOTKEY_ID: i32 = 9055;
const WA_INACTIVE: usize = 0;

// Timers
const TIMER_ANIM: usize = 2;
const TIMER_VIS_DEBOUNCE: usize = 3;
const TIMER_VOL_OSD: usize = 4;

// Custom messages
const WM_APP_TRAY: u32 = WM_APP + 20;
const WM_APP_SMTC_SNAP: u32 = WM_APP + 21;
const WM_APP_WINEVENT: u32 = WM_APP + 22;
const WM_APP_VOL_OSD: u32 = WM_APP + 23;
const WM_APP_LYRICS: u32 = WM_APP + 24;

#[derive(Clone, Copy, PartialEq, Eq)]
struct WidgetShellKey {
    width: i32,
    height: i32,
    card_alpha: i32,
    compact_mode: bool,
    lyrics_open: bool,
    blur_enabled: bool,
    blur_opacity: u8,
    blur_x: i32,
    blur_y: i32,
    backdrop_rev: u64,
    is_liquid_glass: bool,
    bg_top: u32,
    bg_bot: u32,
    rim_top: u32,
    rim_mid: u32,
    rim_bot: u32,
    cover_accent: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WidgetMenuAct {
    ToggleCompact,
    ToggleAlwaysOnTop,
    ToggleStartup,
    OpenLauncher,
    HideToTray,
    ExitWidget,
}

#[derive(Clone)]
struct WidgetMenuRow {
    kind: &'static str, // "slider", "toggle", "action", "sep"
    text: &'static str,
    glyph: &'static str,
    is_danger: bool,
    act: Option<WidgetMenuAct>,
    bounds: RectI,
}

struct WidgetMenuState {
    hwnd: HWND,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    menu_w: i32,
    menu_h: i32,
    pad: i32,
    rows: Vec<WidgetMenuRow>,
    hover_row: i32,
    dragging_slider: bool,
    tracking_mouse: bool,
    slider_track_rect: RectI,
    bmp: Option<Bitmap>,
}

#[allow(dead_code)]
struct WidgetApp {
    hwnd: HWND,
    toggle_msg: u32,
    cfg_path: std::path::PathBuf,
    cfg: WidgetConfig,
    suite_cfg: SuiteConfig,
    theme: SuiteTheme,

    dpi: f32,
    mon_bounds: RectI,
    work_area: RectI,
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    shadow_pad: i32,
    card_w: i32,
    card_h: i32,

    back_buffer: Option<Bitmap>,
    shell_cache: StaticLayerCache<WidgetShellKey>,
    backdrop: FrostedBackdrop,
    backdrop_rev: u64,
    was_visible_on_screen: bool,
    anim_timer_on: bool,
    cover_bmp: Option<Bitmap>,
    prev_cover_bmp: Option<Bitmap>,
    cover_fade: f32,
    cover_accent: Color,
    target_accent: Color,
    last_thumb_hash: u64,

    snap: MediaSnapshot,
    vol_tx: mpsc::Sender<i32>,
    _media_sub: Option<MediaSubGuard>,

    hover_btn: i32, // 0=none, 1=prev, 2=play, 3=next, 4=hide, 5=source, 6=progress
    btn_prev: RectI,
    btn_play: RectI,
    btn_next: RectI,
    btn_hide: RectI,
    btn_lyrics: RectI,
    source_badge_rect: RectI,
    progress_bar_rect: RectI,

    lyrics_open: bool,
    lyrics_loading: bool,
    lyrics_track: Option<LyricsTrack>,
    latest_lyrics: Arc<Mutex<Option<(String, Option<LyricsTrack>)>>>,

    seeking: bool,
    seek_preview_frac: Option<f64>,
    vol_osd_pct: Option<i32>,

    dragging: bool,
    tracking_mouse: bool,
    drag_start_screen: PointI,
    drag_orig_pos: PointI,

    eq_phase: f32,
    marquee_offset: f32,
    marquee_wait: i32,

    is_auto_hidden_by_app: bool,
    menu: Option<WidgetMenuState>,
    _tray: Option<TrayIcon>,
    hooks: Vec<HWINEVENTHOOK>,
}

static WIDGET_HWND_ATOMIC: AtomicIsize = AtomicIsize::new(0);
static TOGGLE_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static RELOAD_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static SUITE_RELOAD_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static ACTION_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static QUIT_ALL_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static THEME_SYNC_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static IS_DRAGGING_ATOMIC: AtomicBool = AtomicBool::new(false);
static USE_HAND_ATOMIC: AtomicBool = AtomicBool::new(false);
static LATEST_VOL_OSD: AtomicI32 = AtomicI32::new(-1);

thread_local! {
    static APP: RefCell<Option<WidgetApp>> = const { RefCell::new(None) };
}

fn with_app<R>(f: impl FnOnce(&mut WidgetApp) -> R) -> Option<R> {
    APP.with(|cell| {
        if let Ok(mut b) = cell.try_borrow_mut() {
            b.as_mut().map(f)
        } else {
            None
        }
    })
}

fn build_tray_icon() -> Option<HICON> {
    let bmp = Bitmap::new_argb(32, 32)?;
    let g = Graphics::from_bitmap(&bmp)?;
    g.clear_transparent_and_setup();
    let bg = SolidBrush::new(Color::rgb(18, 14, 30));
    g.fill_ellipse_i(&bg, RectI::new(1, 1, 30, 30));
    let ring = Pen::new(Color::rgb(245, 169, 66), 2.5);
    g.draw_ellipse_i(&ring, RectI::new(3, 3, 26, 26));
    let tri = SolidBrush::new(Color::rgb(245, 169, 66));
    let pts = [
        PointF::new(13.0, 10.0),
        PointF::new(23.0, 16.0),
        PointF::new(13.0, 22.0),
    ];
    g.fill_polygon(&tri, &pts);
    bmp.to_hicon()
}

fn extract_accent_color(bmp: &Bitmap) -> Color {
    let mut r_sum: i64 = 0;
    let mut g_sum: i64 = 0;
    let mut b_sum: i64 = 0;
    let mut count: i64 = 0;
    let step = (bmp.width() / 12).max(1);
    let mut y = 0;
    while y < bmp.height() {
        let mut x = 0;
        while x < bmp.width() {
            let c = bmp.get_pixel(x, y);
            let max = c.r().max(c.g()).max(c.b()) as i64;
            let min = c.r().min(c.g()).min(c.b()) as i64;
            if max >= 45 {
                let weight = 1 + (max - min) / 28;
                r_sum += (c.r() as i64) * weight;
                g_sum += (c.g() as i64) * weight;
                b_sum += (c.b() as i64) * weight;
                count += weight;
            }
            x += step;
        }
        y += step;
    }
    if count == 0 {
        return Color::rgb(245, 169, 66);
    }
    let r = (r_sum / count).clamp(90, 255) as u8;
    let g = (g_sum / count).clamp(70, 255) as u8;
    let b = (b_sum / count).clamp(90, 255) as u8;
    Color::rgb(r, g, b)
}

fn format_time(sec: f64) -> String {
    let total = sec.max(0.0).floor() as i32;
    let m = total / 60;
    let s = total % 60;
    format!("{}:{:02}", m, s)
}

impl WidgetApp {
    fn s(&self, v: f32) -> i32 {
        scale(v, self.dpi)
    }

    fn load_config(&mut self) {
        if let Ok(raw) = std::fs::read_to_string(&self.cfg_path) {
            if let Ok(mut c) = serde_json::from_str::<WidgetConfig>(&raw) {
                c.card_alpha = c.card_alpha.clamp(30, 230);
                self.cfg = c;
                return;
            }
        }
        self.cfg = WidgetConfig::default();
    }

    fn save_config(&self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.cfg) {
            let _ = std::fs::write(&self.cfg_path, json);
        }
    }

    fn apply_blur_now(&self) {
        let card = RectI::new(self.shadow_pad, self.shadow_pad, self.card_w, self.card_h);
        let rad = if self.cfg.compact_mode {
            self.s(22.0)
        } else {
            self.s(24.0)
        };
        apply_window_blur_clipped(
            self.hwnd,
            self.suite_cfg.acrylic_blur_enabled,
            true,
            self.suite_cfg.acrylic_blur_opacity,
            Some((card, rad)),
        );
    }

    fn update_dimensions(&mut self) {
        self.shadow_pad = self.s(14.0);
        self.card_w = if self.cfg.compact_mode {
            self.s(286.0)
        } else {
            self.s(346.0)
        };
        let base_h = if self.cfg.compact_mode {
            self.s(64.0)
        } else {
            self.s(116.0)
        };
        self.card_h = if self.lyrics_open {
            base_h + self.s(46.0)
        } else {
            base_h
        };
        self.width = self.card_w + self.shadow_pad * 2;
        self.height = self.card_h + self.shadow_pad * 2;
        self.back_buffer = None;
        self.apply_blur_now();
    }

    fn apply_suite_settings(&mut self) {
        self.suite_cfg = SuiteConfig::load();
        unsafe {
            let _ = UnregisterHotKey(self.hwnd, HOTKEY_ID);
            let hk = self.suite_cfg.hotkey_widget;
            if hk.vk != 0 {
                let _ = RegisterHotKey(
                    self.hwnd,
                    HOTKEY_ID,
                    HOT_KEY_MODIFIERS(hk.mods),
                    hk.vk,
                );
            }
        }
        let mon = resolve_target_monitor(self.suite_cfg.target_monitor);
        self.mon_bounds = mon.bounds;
        self.work_area = mon.work_area;
        self.dpi = mon.dpi_scale;
        self.update_dimensions();
        self.apply_initial_position();
        self.update_desktop_visibility_now();
    }

    fn apply_initial_position(&mut self) {
        let wa = self.work_area;
        if self.cfg.has_custom_pos {
            self.left = self
                .cfg
                .pos_x
                .clamp(wa.left() - self.shadow_pad, wa.right() - self.card_w - self.shadow_pad);
            self.top = self
                .cfg
                .pos_y
                .clamp(wa.top() - self.shadow_pad, wa.bottom() - self.card_h - self.shadow_pad);
        } else {
            self.left = wa.right() - self.card_w - self.shadow_pad - self.s(22.0);
            self.top = wa.bottom() - self.card_h - self.shadow_pad - self.s(22.0);
        }
    }

    fn request_poll(&self) {
        if !self.cfg.is_hidden && !self.is_auto_hidden_by_app {
            MediaHub::global().send(MediaCmd::Refresh);
        }
    }

    fn sync_anim_timer(&mut self) {
        if self.hwnd.0.is_null() {
            return;
        }
        let visible = !self.cfg.is_hidden && !self.is_auto_hidden_by_app;
        let fading = self.cover_fade < 1.0 || self.prev_cover_bmp.is_some();
        let need_anim = visible && (self.snap.is_playing || fading);
        unsafe {
            if need_anim && !self.anim_timer_on {
                let _ = SetTimer(self.hwnd, TIMER_ANIM, 55, None);
                self.anim_timer_on = true;
            } else if !need_anim && self.anim_timer_on {
                let _ = KillTimer(self.hwnd, TIMER_ANIM);
                self.anim_timer_on = false;
            }
        }
    }

    fn toggle_visibility(&mut self) {
        self.cfg.is_hidden = !self.cfg.is_hidden;
        self.save_config();
        self.update_desktop_visibility_now();
        if !self.cfg.is_hidden {
            self.request_poll();
        }
    }

    fn update_desktop_visibility_now(&mut self) {
        if self.hwnd.0.is_null() {
            return;
        }
        unsafe {
            if self.cfg.is_hidden {
                self.is_auto_hidden_by_app = false;
                self.was_visible_on_screen = false;
                let _ = ShowWindow(self.hwnd, SW_HIDE);
                self.sync_anim_timer();
                return;
            }
            if self.cfg.always_on_top {
                self.is_auto_hidden_by_app = false;
                if !self.was_visible_on_screen || !self.backdrop.has_capture() {
                    self.backdrop.capture_monitor(self.mon_bounds);
                    self.backdrop_rev = self.backdrop_rev.wrapping_add(1);
                }
                self.was_visible_on_screen = true;
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    self.left,
                    self.top,
                    self.width,
                    self.height,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                self.sync_anim_timer();
                self.render_widget();
                return;
            }

            let card_screen = RectI::new(
                self.left + self.shadow_pad,
                self.top + self.shadow_pad,
                self.card_w,
                self.card_h,
            );
            let clear = is_widget_area_clear(self.hwnd, card_screen);
            let was_hidden = self.is_auto_hidden_by_app;
            self.is_auto_hidden_by_app = !clear;
            if clear {
                if !self.was_visible_on_screen || was_hidden || !self.backdrop.has_capture() {
                    self.backdrop.capture_monitor(self.mon_bounds);
                    self.backdrop_rev = self.backdrop_rev.wrapping_add(1);
                }
                self.was_visible_on_screen = true;
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    self.left,
                    self.top,
                    self.width,
                    self.height,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                self.sync_anim_timer();
                self.render_widget();
                if was_hidden {
                    self.request_poll();
                }
            } else {
                self.was_visible_on_screen = false;
                let _ = ShowWindow(self.hwnd, SW_HIDE);
                self.sync_anim_timer();
            }
        }
    }

    fn apply_snapshot(&mut self, next: MediaSnapshot, thumb_hash: u64) {
        let track_changed = next.track_key != self.snap.track_key;
        let thumb_changed = thumb_hash != 0 && thumb_hash != self.last_thumb_hash;
        let thumb_bytes = next.thumb_bytes.clone();
        self.snap = next;

        if track_changed {
            self.marquee_offset = 0.0;
            self.marquee_wait = 45;
            self.last_thumb_hash = thumb_hash;
            self.update_cover_bitmap(thumb_bytes.as_deref());
            self.lyrics_track = None;
            if self.lyrics_open && self.snap.has_session {
                self.spawn_lyrics_fetch();
            }
        } else if thumb_changed || (self.cover_bmp.is_none() && thumb_bytes.is_some()) {
            self.last_thumb_hash = thumb_hash;
            self.update_cover_bitmap(thumb_bytes.as_deref());
        }

        self.sync_anim_timer();
        if !self.cfg.is_hidden && !self.is_auto_hidden_by_app {
            self.render_widget();
        }
    }

    fn spawn_lyrics_fetch(&mut self) {
        if !self.snap.has_session || self.snap.title.is_empty() {
            self.lyrics_loading = false;
            self.lyrics_track = None;
            return;
        }
        self.lyrics_loading = true;
        let track_key = self.snap.track_key.clone();
        let artist = self.snap.artist.clone();
        let title = self.snap.title.clone();
        let slot = Arc::clone(&self.latest_lyrics);
        let hwnd_val = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let res = fetch_synced_lyrics(&track_key, &artist, &title);
            if let Ok(mut g) = slot.lock() {
                *g = Some((track_key, res));
            }
            let target = HWND(hwnd_val as *mut std::ffi::c_void);
            unsafe {
                let _ = PostMessageW(target, WM_APP_LYRICS, WPARAM(0), LPARAM(0));
            }
        });
    }

    fn toggle_lyrics(&mut self) {
        self.lyrics_open = !self.lyrics_open;
        self.update_dimensions();
        self.apply_initial_position();
        if self.lyrics_open {
            let need_fetch = match &self.lyrics_track {
                Some(lt) => lt.track_key != self.snap.track_key,
                None => true,
            };
            if need_fetch && self.snap.has_session {
                self.spawn_lyrics_fetch();
            }
        }
        self.update_desktop_visibility_now();
    }

    fn draw_lyrics_strip(&self, g: &Graphics, strip: RectI) {
        let sep = Pen::new(Color::argb(46, 255, 255, 255), 1.0);
        g.draw_line(
            &sep,
            (strip.x + self.s(14.0)) as f32,
            strip.y as f32,
            (strip.right() - self.s(14.0)) as f32,
            strip.y as f32,
        );
        let lang = self.suite_cfg.lang();
        let f_cur = Font::new("Segoe UI Semibold", 8.2);
        let f_next = Font::new("Segoe UI", 7.2);
        let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, true);
        let wb = SolidBrush::new(Color::rgb(250, 252, 255));
        let dim = SolidBrush::new(Color::argb(145, 200, 218, 240));

        if !self.snap.has_session {
            g.draw_string(
                tr(
                    lang,
                    "Запусти трек для синхронізації тексту",
                    "Play a track for live lyrics",
                ),
                &f_next,
                &dim,
                RectF::from_rect(strip),
                &sf_c,
            );
            return;
        }
        if self.lyrics_loading {
            g.draw_string(
                tr(
                    lang,
                    "Пошук тексту (lrclib.net)...",
                    "Searching lyrics (lrclib.net)...",
                ),
                &f_next,
                &dim,
                RectF::from_rect(strip),
                &sf_c,
            );
            return;
        }
        let Some(ref lt) = self.lyrics_track else {
            g.draw_string(
                tr(
                    lang,
                    "Текст для цього треку не знайдено",
                    "No lyrics found for this track",
                ),
                &f_next,
                &dim,
                RectF::from_rect(strip),
                &sf_c,
            );
            return;
        };
        if lt.lines.is_empty() {
            return;
        }

        let pos = self.snap.live_position_sec() + 0.25;
        let idx = if lt.is_synced {
            let mut cur_i = 0usize;
            for (i, line) in lt.lines.iter().enumerate() {
                if line.time_sec <= pos {
                    cur_i = i;
                } else {
                    break;
                }
            }
            cur_i
        } else if self.snap.duration_sec > 1.0 {
            let frac = (pos / self.snap.duration_sec).clamp(0.0, 0.999);
            ((frac * lt.lines.len() as f64) as usize).min(lt.lines.len() - 1)
        } else {
            0
        };

        let cur_text = &lt.lines[idx].text;
        let next_text = lt.lines.get(idx + 1).map(|l| l.text.as_str()).unwrap_or("");

        let pad_x = self.s(12.0);
        g.draw_string(
            cur_text,
            &f_cur,
            &wb,
            RectF::new(
                (strip.x + pad_x) as f32,
                (strip.y + self.s(5.0)) as f32,
                (strip.width - pad_x * 2) as f32,
                self.s(19.0) as f32,
            ),
            &sf_c,
        );
        if !next_text.is_empty() {
            g.draw_string(
                next_text,
                &f_next,
                &dim,
                RectF::new(
                    (strip.x + pad_x) as f32,
                    (strip.y + self.s(24.0)) as f32,
                    (strip.width - pad_x * 2) as f32,
                    self.s(16.0) as f32,
                ),
                &sf_c,
            );
        }
    }

    fn update_cover_bitmap(&mut self, bytes: Option<&[u8]>) {
        // Save previous cover for smooth crossfade animation
        if let Some(old) = self.cover_bmp.take() {
            self.prev_cover_bmp = Some(old);
            self.cover_fade = 0.0;
        }
        self.target_accent = Color::rgb(245, 169, 66);
        let Some(raw_bytes) = bytes else {
            self.cover_fade = 1.0;
            self.prev_cover_bmp = None;
            return;
        };
        let Some(raw) = Bitmap::from_bytes(raw_bytes) else {
            self.cover_fade = 1.0;
            self.prev_cover_bmp = None;
            return;
        };
        let sz = self.s(78.0);
        let Some(resized) = Bitmap::new_argb(sz, sz) else {
            return;
        };
        if let Some(g) = Graphics::from_bitmap(&resized) {
            g.clear_transparent_and_setup();
            let min_side = raw.width().min(raw.height());
            let sx = (raw.width() - min_side) / 2;
            let sy = (raw.height() - min_side) / 2;
            g.draw_image_crop(
                &raw,
                RectI::new(0, 0, sz, sz),
                RectI::new(sx, sy, min_side, min_side),
            );
        }
        self.target_accent = extract_accent_color(&resized);
        if self.prev_cover_bmp.is_none() {
            self.cover_accent = self.target_accent;
            self.cover_fade = 1.0;
        }
        self.cover_bmp = Some(resized);
    }

    fn step_crossfade(&mut self) -> bool {
        if self.cover_fade >= 1.0 && self.prev_cover_bmp.is_none() {
            return false;
        }
        self.cover_fade = (self.cover_fade + 0.14).min(1.0);
        let lerp_u8 = |a: u8, b: u8, t: f32| -> u8 {
            ((a as f32) + ((b as f32) - (a as f32)) * t).round().clamp(0.0, 255.0) as u8
        };
        self.cover_accent = Color::rgb(
            lerp_u8(self.cover_accent.r(), self.target_accent.r(), 0.22),
            lerp_u8(self.cover_accent.g(), self.target_accent.g(), 0.22),
            lerp_u8(self.cover_accent.b(), self.target_accent.b(), 0.22),
        );
        if self.cover_fade >= 1.0 {
            self.prev_cover_bmp = None;
            self.cover_accent = self.target_accent;
        }
        true
    }

    // --- Liquid Glass Widget Rendering ---

    fn render_widget(&mut self) {
        if self.hwnd.0.is_null() || self.cfg.is_hidden || self.is_auto_hidden_by_app {
            return;
        }
        let need_new = match &self.back_buffer {
            Some(b) => b.width() != self.width || b.height() != self.height,
            None => true,
        };
        if need_new {
            self.back_buffer = Bitmap::new(self.width, self.height);
        }

        let card = RectI::new(self.shadow_pad, self.shadow_pad, self.card_w, self.card_h);
        let rad = if self.cfg.compact_mode {
            self.s(22.0)
        } else {
            self.s(24.0)
        };
        let blur_x = if self.suite_cfg.acrylic_blur_enabled {
            self.left + self.shadow_pad
        } else {
            0
        };
        let blur_y = if self.suite_cfg.acrylic_blur_enabled {
            self.top + self.shadow_pad
        } else {
            0
        };
        let shell_key = WidgetShellKey {
            width: self.width,
            height: self.height,
            card_alpha: self.cfg.card_alpha.clamp(30, 230),
            compact_mode: self.cfg.compact_mode,
            lyrics_open: self.lyrics_open,
            blur_enabled: self.suite_cfg.acrylic_blur_enabled,
            blur_opacity: self.suite_cfg.acrylic_blur_opacity,
            blur_x,
            blur_y,
            backdrop_rev: self.backdrop_rev,
            is_liquid_glass: self.theme.is_liquid_glass,
            bg_top: self.theme.bg_top.0,
            bg_bot: self.theme.bg_bot.0,
            rim_top: self.theme.rim_top.0,
            rim_mid: self.theme.rim_mid.0,
            rim_bot: self.theme.rim_bot.0,
            cover_accent: self.cover_accent.0,
        };

        let dpi = self.dpi;
        let base_a = self.cfg.card_alpha.clamp(30, 230);
        let blur_on = self.suite_cfg.acrylic_blur_enabled;
        let blur_op = self.suite_cfg.acrylic_blur_opacity;
        let th_snap = self.theme.clone();
        let acc = self.cover_accent;
        let backdrop_ref = &mut self.backdrop;
        let w = self.width;
        let h = self.height;

        // Rebuild expensive static Liquid Glass shell ONLY when size/theme/alpha/blur/accent changed
        let shell_bmp = self.shell_cache.get_or_rebuild(shell_key, w, h, |sg| {
            // Soft floating glass ambient shadow
            for i in (1..=4).rev() {
                let sp = scale(i as f32 * 2.5, dpi);
                let sr = RectI::new(
                    card.x - sp / 2,
                    card.y + scale(i as f32 * 1.4, dpi),
                    card.width + sp,
                    card.height + sp / 2,
                );
                if let Some(p) = GraphicsPath::round_rect(sr, rad + sp / 2) {
                    let sb = SolidBrush::new(Color::argb(14, 4, 8, 16));
                    sg.fill_path(&sb, &p);
                }
            }

            let raw_tint_a = ((base_a as f64 * 0.68) as i32).clamp(22, 155);

            if let Some(card_path) = GraphicsPath::round_rect(card, rad) {
                sg.set_clip_path(&card_path, COMBINE_MODE_REPLACE);

                // 0. Pixel-perfect rounded Frosted Glass backdrop blur
                let mut drew_blur = false;
                if blur_on {
                    let screen_card = RectI::new(blur_x, blur_y, card.width, card.height);
                    drew_blur = backdrop_ref.draw_aligned(sg, card, screen_card, blur_op);
                }

                let tint_a = if drew_blur {
                    ((raw_tint_a as f64 * 0.56).round() as i32).clamp(22, 108)
                } else {
                    raw_tint_a
                };
                let sheen_top_a = ((base_a as f64 * 0.58) as i32 + 24).clamp(42, 120);
                let sheen_bot_a = ((base_a as f64 * 0.28) as i32 + 8).clamp(18, 65);

                // 1. Theme-synchronized adaptive glass scrim
                let scrim = LinearGradientBrush::new_i(
                    PointI::new(card.x, card.y),
                    PointI::new(card.right(), card.bottom()),
                    Color::argb(
                        if th_snap.is_liquid_glass {
                            tint_a as u8
                        } else {
                            (tint_a + 75).min(238) as u8
                        },
                        th_snap.bg_top.r(),
                        th_snap.bg_top.g(),
                        th_snap.bg_top.b(),
                    ),
                    Color::argb(
                        if th_snap.is_liquid_glass {
                            (tint_a + 24).min(220) as u8
                        } else {
                            (tint_a + 92).min(246) as u8
                        },
                        th_snap.bg_bot.r(),
                        th_snap.bg_bot.g(),
                        th_snap.bg_bot.b(),
                    ),
                );
                sg.fill_rect_i(&scrim, card);

                // 2. Dynamic liquid album-art chromatic refraction aura
                let glow_a = ((base_a as f64 * 0.34) as i32 + 12).clamp(20, 72) as u8;
                if let Some(gp) = GraphicsPath::ellipse(
                    card.x - scale(35.0, dpi),
                    card.y - scale(35.0, dpi),
                    scale(210.0, dpi),
                    card.height + scale(70.0, dpi),
                ) {
                    if let Some(pgb) = PathGradientBrush::from_path(
                        &gp,
                        Color::argb(glow_a, acc.r(), acc.g(), acc.b()),
                        Color::argb(0, acc.r(), acc.g(), acc.b()),
                    ) {
                        sg.fill_path(&pgb, &gp);
                    }
                }

                // 3. Curved convex liquid-glass surface gradient
                let liquid_grad = LinearGradientBrush::new_i(
                    PointI::new(card.x, card.y),
                    PointI::new(card.x, card.bottom()),
                    Color::argb(sheen_top_a as u8, 255, 255, 255),
                    Color::argb(sheen_bot_a as u8, 220, 240, 255),
                );
                liquid_grad.set_blend(
                    &[
                        Color::argb(sheen_top_a as u8, 255, 255, 255),
                        Color::argb((sheen_top_a / 4).max(10) as u8, 245, 252, 255),
                        Color::argb((sheen_bot_a / 3).max(6) as u8, 235, 245, 255),
                        Color::argb(sheen_bot_a as u8, 225, 242, 255),
                    ],
                    &[0.0, 0.28, 0.72, 1.0],
                );
                sg.fill_rect_i(&liquid_grad, card);

                // 4. Glossy top liquid meniscus specular highlight strip
                let gloss_arc = RectI::new(
                    card.x + scale(10.0, dpi),
                    card.y + scale(1.0, dpi),
                    card.width - scale(20.0, dpi),
                    scale(22.0, dpi),
                );
                if let Some(gloss_path) = GraphicsPath::round_rect(gloss_arc, scale(11.0, dpi)) {
                    let gloss_brush = LinearGradientBrush::new_i(
                        PointI::new(gloss_arc.x, gloss_arc.y),
                        PointI::new(gloss_arc.x, gloss_arc.bottom()),
                        Color::argb(62, 255, 255, 255),
                        Color::argb(0, 255, 255, 255),
                    );
                    sg.fill_path(&gloss_brush, &gloss_path);
                }

                sg.reset_clip();

                // 5. Inner caustic dispersion rim (1px inset)
                let inner_card =
                    RectI::new(card.x + 1, card.y + 1, card.width - 2, card.height - 2);
                if let Some(inner_path) = GraphicsPath::round_rect(inner_card, (rad - 1).max(4)) {
                    let inner_rim = LinearGradientBrush::new_i(
                        PointI::new(inner_card.x, inner_card.bottom()),
                        PointI::new(inner_card.right(), inner_card.y),
                        SuiteTheme::with_alpha(th_snap.rim_mid, 72),
                        SuiteTheme::with_alpha(th_snap.rim_top, 110),
                    );
                    let inner_pen = Pen::from_brush(&inner_rim, scale(1.0, dpi) as f32);
                    sg.draw_path(&inner_pen, &inner_path);
                }

                // 6. Signature Liquid Glass outer specular refraction border (theme-synced)
                let outer_rim = LinearGradientBrush::new_i(
                    PointI::new(card.x, card.y),
                    PointI::new(card.right(), card.bottom()),
                    th_snap.rim_top,
                    th_snap.rim_bot,
                );
                outer_rim.set_blend(
                    &[
                        th_snap.rim_top,
                        th_snap.rim_mid,
                        th_snap.rim_mid,
                        th_snap.rim_bot,
                    ],
                    &[0.0, 0.35, 0.65, 1.0],
                );
                let border_pen = Pen::from_brush(&outer_rim, (1.35 * dpi).max(1.0));
                sg.draw_path(&border_pen, &card_path);
            }
        });

        let Some(bmp) = self.back_buffer.take() else {
            return;
        };

        if let Some(g) = Graphics::from_bitmap(&bmp) {
            g.clear_transparent_and_setup();
            if let Some(shell) = shell_bmp {
                g.draw_image_rect(shell, RectI::new(0, 0, w, h));
            }

            if let Some(card_path) = GraphicsPath::round_rect(card, rad) {
                g.set_clip_path(&card_path, COMBINE_MODE_REPLACE);

                let base_h = if self.cfg.compact_mode {
                    self.s(64.0)
                } else {
                    self.s(116.0)
                };
                let main_card = RectI::new(card.x, card.y, card.width, base_h);
                if self.cfg.compact_mode {
                    self.draw_compact_content(&g, main_card);
                } else {
                    self.draw_full_content(&g, main_card);
                }
                if self.lyrics_open {
                    let strip =
                        RectI::new(card.x, card.y + base_h, card.width, card.height - base_h);
                    self.draw_lyrics_strip(&g, strip);
                }

                // Floating glass volume OSD pill when scrolling mouse wheel over widget
                if let Some(vp) = self.vol_osd_pct {
                    let osd_w = self.s(76.0);
                    let osd_h = self.s(24.0);
                    let osd_r = RectI::new(
                        card.right() - osd_w - self.s(12.0),
                        card.y + self.s(8.0),
                        osd_w,
                        osd_h,
                    );
                    if let Some(op) = GraphicsPath::round_rect(osd_r, osd_h / 2) {
                        let ob = SolidBrush::new(SuiteTheme::with_alpha(self.theme.bg_top, 232));
                        let open = Pen::new(SuiteTheme::with_alpha(self.theme.accent1, 185), 1.1);
                        g.fill_path(&ob, &op);
                        g.draw_path(&open, &op);
                    }
                    let emoji = if vp <= 0 { "🔇" } else { "🔊" };
                    let ico_r = RectI::new(
                        osd_r.x + self.s(6.0),
                        osd_r.y + self.s(3.0),
                        self.s(18.0),
                        self.s(18.0),
                    );
                    let fe = Font::new("Segoe UI Symbol", 8.5);
                    let eb = SolidBrush::new(Color::WHITE);
                    let sfc =
                        StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);
                    g.draw_string(emoji, &fe, &eb, RectF::from_rect(ico_r), &sfc);
                    let fv = Font::new("Segoe UI Semibold", 8.2);
                    let vb = SolidBrush::new(Color::WHITE);
                    let sfl =
                        StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, false);
                    g.draw_string(
                        &format!("{}%", vp),
                        &fv,
                        &vb,
                        RectF::new(
                            (ico_r.right() + self.s(3.0)) as f32,
                            osd_r.y as f32,
                            (osd_r.right() - ico_r.right() - self.s(6.0)) as f32,
                            osd_r.height as f32,
                        ),
                        &sfl,
                    );
                }

                g.reset_clip();
            }
        }

        set_layered_bitmap(self.hwnd, &bmp, self.left, self.top);
        self.back_buffer = Some(bmp);
    }

    fn draw_full_content(&mut self, g: &Graphics, card: RectI) {
        let art_sz = self.s(76.0);
        let art_r = RectI::new(card.x + self.s(16.0), card.y + self.s(16.0), art_sz, art_sz);
        self.draw_album_art(g, art_r, self.s(12.0));

        // Lyrics toggle button ('♪') next to Hide button
        self.btn_lyrics = RectI::new(
            card.right() - self.s(54.0),
            card.y + self.s(10.0),
            self.s(20.0),
            self.s(20.0),
        );
        if self.lyrics_open || self.hover_btn == 7 {
            let hb = SolidBrush::new(if self.lyrics_open {
                Color::argb(72, 255, 255, 255)
            } else {
                Color::argb(36, 255, 255, 255)
            });
            g.fill_ellipse_i(&hb, self.btn_lyrics);
        }
        let f_lyr = Font::new("Segoe UI Symbol", 9.0);
        let lyr_b = SolidBrush::new(if self.lyrics_open || self.hover_btn == 7 {
            Color::WHITE
        } else {
            Color::argb(135, 210, 222, 245)
        });
        let sf_lyr = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);
        g.draw_string(
            "♪",
            &f_lyr,
            &lyr_b,
            RectF::from_rect(self.btn_lyrics),
            &sf_lyr,
        );

        // Hide button ('—')
        self.btn_hide = RectI::new(
            card.right() - self.s(30.0),
            card.y + self.s(10.0),
            self.s(20.0),
            self.s(20.0),
        );
        if self.hover_btn == 4 {
            let hb = SolidBrush::new(Color::argb(36, 255, 255, 255));
            g.fill_ellipse_i(&hb, self.btn_hide);
        }
        let hp = Pen::new(
            if self.hover_btn == 4 {
                Color::rgb(245, 240, 255)
            } else {
                Color::argb(115, 195, 185, 225)
            },
            (1.6 * self.dpi).max(1.0),
        );
        g.draw_line(
            &hp,
            (self.btn_hide.x + self.s(5.0)) as f32,
            (self.btn_hide.y + self.s(10.0)) as f32,
            (self.btn_hide.right() - self.s(5.0)) as f32,
            (self.btn_hide.y + self.s(10.0)) as f32,
        );

        let info_x = art_r.right() + self.s(14.0);
        let info_w = card.right() - info_x - self.s(16.0);

        let f_badge = Font::new("Segoe UI Semibold", 7.2);
        let f_title = Font::new("Segoe UI Semibold", 10.2);
        let f_artist = Font::new("Segoe UI", 8.6);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);

        // Equalizer bars
        let eq_x = info_x;
        let eq_base_y = card.y + self.s(27.0);
        for b in 0..3 {
            let h_frac = if self.snap.is_playing {
                0.35 + 0.65 * (self.eq_phase + (b as f32) * 1.15).sin().abs()
            } else {
                0.28
            };
            let bh = ((self.s(10.0) as f32 * h_frac).round() as i32).max(self.s(3.0));
            let eb = SolidBrush::new(if self.snap.is_playing {
                self.theme.accent2
            } else {
                SuiteTheme::with_alpha(self.theme.accent1, 155)
            });
            g.fill_rect_f(
                &eb,
                RectF::new(
                    (eq_x + b * self.s(4.0)) as f32,
                    (eq_base_y - bh) as f32,
                    (2.4 * self.dpi).max(1.5),
                    bh as f32,
                ),
            );
        }

        let src_label = if self.snap.session_count > 1 {
            format!("{} ⇄", self.snap.source_app)
        } else {
            self.snap.source_app.clone()
        };
        let badge_r = RectI::new(
            eq_x + self.s(14.0),
            card.y + self.s(13.0),
            info_w - self.s(40.0),
            self.s(17.0),
        );
        self.source_badge_rect = if self.snap.session_count > 1 {
            badge_r
        } else {
            RectI::empty()
        };
        if self.hover_btn == 5 && self.snap.session_count > 1 {
            if let Some(sp) = GraphicsPath::round_rect(badge_r, self.s(6.0)) {
                let shb = SolidBrush::new(Color::argb(38, 255, 255, 255));
                g.fill_path(&shb, &sp);
            }
        }
        let bb = SolidBrush::new(if self.hover_btn == 5 {
            Color::WHITE
        } else {
            Color::argb(215, 232, 245, 255)
        });
        g.draw_string(
            &src_label,
            &f_badge,
            &bb,
            RectF::new(
                (eq_x + self.s(16.0)) as f32,
                (card.y + self.s(14.0)) as f32,
                (info_w - self.s(42.0)) as f32,
                self.s(16.0) as f32,
            ),
            &sf_l,
        );

        let title_clip = RectF::new(
            info_x as f32,
            (card.y + self.s(31.0)) as f32,
            info_w as f32,
            self.s(22.0) as f32,
        );
        self.draw_marquee_text(g, &self.snap.title.clone(), &f_title, Color::WHITE, title_clip);

        let artist_r = RectF::new(
            info_x as f32,
            (card.y + self.s(51.0)) as f32,
            info_w as f32,
            self.s(18.0) as f32,
        );
        let sh = SolidBrush::new(Color::argb(115, 5, 10, 18));
        g.draw_string(
            &self.snap.artist,
            &f_artist,
            &sh,
            RectF::new(artist_r.x, artist_r.y + 1.2, artist_r.width, artist_r.height),
            &sf_l,
        );
        let ab = SolidBrush::new(Color::argb(220, 234, 244, 255));
        g.draw_string(&self.snap.artist, &f_artist, &ab, artist_r, &sf_l);

        // Controls row
        let ctrl_y = card.y + self.s(73.0);
        let btn_sz = self.s(26.0);
        let play_sz = self.s(30.0);
        self.btn_prev = RectI::new(info_x, ctrl_y + self.s(2.0), btn_sz, btn_sz);
        self.btn_play = RectI::new(self.btn_prev.right() + self.s(8.0), ctrl_y, play_sz, play_sz);
        self.btn_next = RectI::new(
            self.btn_play.right() + self.s(8.0),
            ctrl_y + self.s(2.0),
            btn_sz,
            btn_sz,
        );

        self.draw_control_buttons(g);

        if self.snap.duration_sec > 1.0 {
            let live_pos = if let Some(sf) = self.seek_preview_frac {
                sf * self.snap.duration_sec
            } else {
                self.snap.live_position_sec()
            };
            let time_txt = format!(
                "{} / {}",
                format_time(live_pos),
                format_time(self.snap.duration_sec)
            );
            let f_time = Font::new("Segoe UI", 7.5);
            let tb = SolidBrush::new(Color::argb(142, 168, 160, 196));
            let sf_r = StringFormat::new(STRING_ALIGN_FAR, STRING_ALIGN_CENTER, true, false);
            g.draw_string(
                &time_txt,
                &f_time,
                &tb,
                RectF::new(
                    (self.btn_next.right() + self.s(4.0)) as f32,
                    ctrl_y as f32,
                    (card.right() - self.btn_next.right() - self.s(20.0)) as f32,
                    play_sz as f32,
                ),
                &sf_r,
            );
        }

        let bar_h = self.s(3.5).max(2);
        let bar_r = RectI::new(
            card.x + self.s(16.0),
            card.bottom() - self.s(10.0),
            card.width - self.s(32.0),
            bar_h,
        );
        self.progress_bar_rect = bar_r;
        self.draw_progress_bar(g, bar_r);
    }

    fn draw_compact_content(&mut self, g: &Graphics, card: RectI) {
        self.source_badge_rect = RectI::empty();
        let art_sz = self.s(42.0);
        let art_r = RectI::new(
            card.x + self.s(11.0),
            card.y + (card.height - art_sz) / 2,
            art_sz,
            art_sz,
        );
        self.draw_album_art(g, art_r, self.s(9.0));

        let btn_sz = self.s(24.0);
        let play_sz = self.s(28.0);
        let right_x = card.right() - self.s(12.0);
        self.btn_hide = RectI::empty();
        self.btn_next = RectI::new(
            right_x - btn_sz,
            card.y + (card.height - btn_sz) / 2,
            btn_sz,
            btn_sz,
        );
        self.btn_play = RectI::new(
            self.btn_next.left() - self.s(5.0) - play_sz,
            card.y + (card.height - play_sz) / 2,
            play_sz,
            play_sz,
        );
        self.btn_prev = RectI::new(
            self.btn_play.left() - self.s(5.0) - btn_sz,
            card.y + (card.height - btn_sz) / 2,
            btn_sz,
            btn_sz,
        );
        self.btn_lyrics = RectI::new(
            self.btn_prev.left() - self.s(4.0) - self.s(20.0),
            card.y + (card.height - self.s(20.0)) / 2,
            self.s(20.0),
            self.s(20.0),
        );
        if self.lyrics_open || self.hover_btn == 7 {
            let hb = SolidBrush::new(if self.lyrics_open {
                Color::argb(72, 255, 255, 255)
            } else {
                Color::argb(36, 255, 255, 255)
            });
            g.fill_ellipse_i(&hb, self.btn_lyrics);
        }
        let f_lyr = Font::new("Segoe UI Symbol", 8.8);
        let lyr_b = SolidBrush::new(if self.lyrics_open || self.hover_btn == 7 {
            Color::WHITE
        } else {
            Color::argb(135, 210, 222, 245)
        });
        let sf_lyr = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);
        g.draw_string(
            "♪",
            &f_lyr,
            &lyr_b,
            RectF::from_rect(self.btn_lyrics),
            &sf_lyr,
        );

        self.draw_control_buttons(g);

        let text_x = art_r.right() + self.s(10.0);
        let text_w = self.btn_lyrics.left() - text_x - self.s(6.0);
        let f_title = Font::new("Segoe UI Semibold", 9.0);
        let f_artist = Font::new("Segoe UI", 7.8);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);

        self.draw_marquee_text(
            g,
            &self.snap.title.clone(),
            &f_title,
            Color::rgb(246, 244, 252),
            RectF::new(
                text_x as f32,
                (card.y + self.s(12.0)) as f32,
                text_w as f32,
                self.s(20.0) as f32,
            ),
        );
        let ab = SolidBrush::new(Color::rgb(176, 168, 206));
        g.draw_string(
            &self.snap.artist,
            &f_artist,
            &ab,
            RectF::new(
                text_x as f32,
                (card.y + self.s(32.0)) as f32,
                text_w as f32,
                self.s(16.0) as f32,
            ),
            &sf_l,
        );

        let bar_h = self.s(2.5).max(2);
        let bar_r = RectI::new(
            card.x + self.s(12.0),
            card.bottom() - self.s(5.0),
            card.width - self.s(24.0),
            bar_h,
        );
        self.progress_bar_rect = bar_r;
        self.draw_progress_bar(g, bar_r);
    }

    fn draw_album_art(&self, g: &Graphics, art_r: RectI, rad: i32) {
        let Some(ap) = GraphicsPath::round_rect(art_r, rad) else {
            return;
        };
        let saved = g.save();
        g.set_clip_path(&ap, COMBINE_MODE_INTERSECT);
        if self.cover_fade < 1.0 {
            if let Some(ref prev) = self.prev_cover_bmp {
                g.draw_image_rect(prev, art_r);
            }
            if let Some(ref bmp) = self.cover_bmp {
                g.draw_image_with_alpha(bmp, art_r, self.cover_fade);
            }
        } else if let Some(ref bmp) = self.cover_bmp {
            g.draw_image_rect(bmp, art_r);
        } else {
            let fb = LinearGradientBrush::new_i(
                PointI::new(art_r.x, art_r.y),
                PointI::new(art_r.right(), art_r.bottom()),
                Color::argb(85, 255, 255, 255),
                Color::argb(28, 195, 225, 255),
            );
            g.fill_rect_i(&fb, art_r);
            let fn_sym = Font::new(
                "Segoe UI Symbol",
                if self.cfg.compact_mode { 14.0 } else { 22.0 },
            );
            let nb = SolidBrush::new(Color::argb(230, 255, 255, 255));
            let sf = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);
            g.draw_string("♫", &fn_sym, &nb, RectF::from_rect(art_r), &sf);
        }
        g.restore(saved);

        let ap_rim = LinearGradientBrush::new_i(
            PointI::new(art_r.x, art_r.y),
            PointI::new(art_r.right(), art_r.bottom()),
            Color::argb(190, 255, 255, 255),
            Color::argb(75, 220, 240, 255),
        );
        let border = Pen::from_brush(&ap_rim, (1.1 * self.dpi).max(1.0));
        g.draw_path(&border, &ap);
    }

    fn draw_control_buttons(&self, g: &Graphics) {
        if self.hover_btn == 1 {
            let hb = SolidBrush::new(Color::argb(52, 255, 255, 255));
            let hp = Pen::new(Color::argb(145, 255, 255, 255), 1.0);
            g.fill_ellipse_i(&hb, self.btn_prev);
            g.draw_ellipse_i(&hp, self.btn_prev);
        }
        self.draw_skip_icon(
            g,
            self.btn_prev,
            false,
            if self.hover_btn == 1 {
                Color::WHITE
            } else {
                Color::rgb(232, 242, 255)
            },
        );

        // Play / Pause Liquid Glass Crystal Orb
        let orb_bg = LinearGradientBrush::new_i(
            PointI::new(self.btn_play.x, self.btn_play.y),
            PointI::new(self.btn_play.x, self.btn_play.bottom()),
            if self.hover_btn == 2 {
                Color::argb(128, 255, 255, 255)
            } else {
                Color::argb(92, 255, 255, 255)
            },
            if self.hover_btn == 2 {
                Color::argb(58, 220, 242, 255)
            } else {
                Color::argb(36, 200, 228, 255)
            },
        );
        g.fill_ellipse_i(&orb_bg, self.btn_play);

        let dome = RectI::new(
            self.btn_play.x + self.s(4.0),
            self.btn_play.y + self.s(2.0),
            self.btn_play.width - self.s(8.0),
            (self.btn_play.height / 2 - self.s(2.0)).max(2),
        );
        let dome_b = LinearGradientBrush::new_i(
            PointI::new(dome.x, dome.y),
            PointI::new(dome.x, dome.bottom()),
            Color::argb(115, 255, 255, 255),
            Color::argb(0, 255, 255, 255),
        );
        g.fill_ellipse_i(&dome_b, dome);

        let orb_rim = LinearGradientBrush::new_i(
            PointI::new(self.btn_play.x, self.btn_play.y),
            PointI::new(self.btn_play.right(), self.btn_play.bottom()),
            Color::argb(225, 255, 255, 255),
            Color::argb(100, 220, 240, 255),
        );
        let orb_pen = Pen::from_brush(&orb_rim, (1.2 * self.dpi).max(1.0));
        g.draw_ellipse_i(&orb_pen, self.btn_play);

        let gb = SolidBrush::new(Color::WHITE);
        if self.snap.is_playing {
            let bw = self.s(3.2).max(2);
            let bh = self.s(10.5).max(4);
            let cy = self.btn_play.y + (self.btn_play.height - bh) / 2;
            let cx = self.btn_play.x + self.btn_play.width / 2;
            let gap = self.s(1.6).max(1);
            g.fill_rect_i(&gb, RectI::new(cx - bw - gap, cy, bw, bh));
            g.fill_rect_i(&gb, RectI::new(cx + gap, cy, bw, bh));
        } else {
            let cx = (self.btn_play.x + self.btn_play.width / 2) as f32;
            let cy = (self.btn_play.y + self.btn_play.height / 2) as f32;
            let tri = [
                PointF::new(cx - 3.0 * self.dpi, cy - 5.4 * self.dpi),
                PointF::new(cx + 5.6 * self.dpi, cy),
                PointF::new(cx - 3.0 * self.dpi, cy + 5.4 * self.dpi),
            ];
            g.fill_polygon(&gb, &tri);
        }

        if self.hover_btn == 3 {
            let hb = SolidBrush::new(Color::argb(52, 255, 255, 255));
            let hp = Pen::new(Color::argb(145, 255, 255, 255), 1.0);
            g.fill_ellipse_i(&hb, self.btn_next);
            g.draw_ellipse_i(&hp, self.btn_next);
        }
        self.draw_skip_icon(
            g,
            self.btn_next,
            true,
            if self.hover_btn == 3 {
                Color::WHITE
            } else {
                Color::rgb(232, 242, 255)
            },
        );
    }

    fn draw_skip_icon(&self, g: &Graphics, r: RectI, is_next: bool, col: Color) {
        let cx = (r.x + r.width / 2) as f32;
        let cy = (r.y + r.height / 2) as f32;
        let d = self.dpi;
        let b = SolidBrush::new(col);
        if is_next {
            let tri = [
                PointF::new(cx - 5.0 * d, cy - 4.5 * d),
                PointF::new(cx + 2.5 * d, cy),
                PointF::new(cx - 5.0 * d, cy + 4.5 * d),
            ];
            g.fill_polygon(&b, &tri);
            g.fill_rect_f(
                &b,
                RectF::new(cx + 3.0 * d, cy - 4.5 * d, 2.0 * d, 9.0 * d),
            );
        } else {
            let tri = [
                PointF::new(cx + 5.0 * d, cy - 4.5 * d),
                PointF::new(cx - 2.5 * d, cy),
                PointF::new(cx + 5.0 * d, cy + 4.5 * d),
            ];
            g.fill_polygon(&b, &tri);
            g.fill_rect_f(
                &b,
                RectF::new(cx - 5.0 * d, cy - 4.5 * d, 2.0 * d, 9.0 * d),
            );
        }
    }

    fn draw_marquee_text(
        &self,
        g: &Graphics,
        text: &str,
        font: &Font,
        color: Color,
        bounds: RectF,
    ) {
        if text.is_empty() {
            return;
        }
        let sf = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, false);
        let shadow = SolidBrush::new(Color::argb(125, 5, 10, 18));
        let brush = SolidBrush::new(color);
        let (tw, _) = g.measure_string(text, font, 2000.0, &sf);
        if tw <= bounds.width {
            g.draw_string(
                text,
                font,
                &shadow,
                RectF::new(bounds.x, bounds.y + 1.3, bounds.width, bounds.height),
                &sf,
            );
            g.draw_string(text, font, &brush, bounds, &sf);
            return;
        }

        let saved = g.save();
        g.set_clip_rect(bounds, COMBINE_MODE_INTERSECT);
        let gap = self.s(36.0) as f32;
        let cycle = tw + gap;
        let off = self.marquee_offset % cycle;
        g.draw_string(
            text,
            font,
            &shadow,
            RectF::new(bounds.x - off, bounds.y + 1.3, tw + 20.0, bounds.height),
            &sf,
        );
        g.draw_string(
            text,
            font,
            &brush,
            RectF::new(bounds.x - off, bounds.y, tw + 20.0, bounds.height),
            &sf,
        );
        g.draw_string(
            text,
            font,
            &shadow,
            RectF::new(
                bounds.x - off + cycle,
                bounds.y + 1.3,
                tw + 20.0,
                bounds.height,
            ),
            &sf,
        );
        g.draw_string(
            text,
            font,
            &brush,
            RectF::new(bounds.x - off + cycle, bounds.y, tw + 20.0, bounds.height),
            &sf,
        );
        g.restore(saved);
    }

    fn draw_progress_bar(&self, g: &Graphics, bar: RectI) {
        let rad = (bar.height / 2).max(1);
        if let Some(tp) = GraphicsPath::round_rect(bar, rad) {
            let tb = SolidBrush::new(Color::argb(48, 255, 255, 255));
            g.fill_path(&tb, &tp);
        }
        let frac = if let Some(sf) = self.seek_preview_frac {
            sf
        } else if self.snap.duration_sec > 1.0 {
            self.snap.live_position_sec() / self.snap.duration_sec
        } else {
            0.0
        };
        let clamped_frac = frac.clamp(0.0, 1.0);
        if clamped_frac > 0.005 {
            let fw = ((bar.width as f64 * clamped_frac).round() as i32).max(bar.height);
            let fr = RectI::new(bar.x, bar.y, fw, bar.height);
            if let Some(fp) = GraphicsPath::round_rect(fr, rad) {
                let fb = LinearGradientBrush::new_i(
                    PointI::new(bar.x, bar.y),
                    PointI::new(bar.right(), bar.y),
                    self.theme.accent1,
                    self.theme.accent2,
                );
                g.fill_path(&fb, &fp);
            }
        }
        // Interactive seek knob on hover or active drag
        if (self.seeking || self.hover_btn == 6) && self.snap.duration_sec > 1.0 {
            let kd = self.s(8.0).max(6);
            let kx = bar.x + ((bar.width as f64 * clamped_frac).round() as i32) - kd / 2;
            let ky = bar.y + (bar.height - kd) / 2;
            let kb = SolidBrush::new(Color::WHITE);
            g.fill_ellipse_i(&kb, RectI::new(kx, ky, kd, kd));
        }
    }

    fn progress_hit_rect(&self) -> RectI {
        if self.progress_bar_rect.is_empty() || self.snap.duration_sec <= 1.0 {
            return RectI::empty();
        }
        RectI::new(
            self.progress_bar_rect.x - self.s(4.0),
            self.progress_bar_rect.y - self.s(7.0),
            self.progress_bar_rect.width + self.s(8.0),
            self.progress_bar_rect.height + self.s(14.0),
        )
    }

    fn hit_button(&self, pt: PointI) -> i32 {
        if self.btn_play.contains_pt(pt) {
            return 2;
        }
        if self.btn_prev.contains_pt(pt) {
            return 1;
        }
        if self.btn_next.contains_pt(pt) {
            return 3;
        }
        if !self.btn_hide.is_empty() && self.btn_hide.contains_pt(pt) {
            return 4;
        }
        if !self.btn_lyrics.is_empty() && self.btn_lyrics.contains_pt(pt) {
            return 7;
        }
        if !self.source_badge_rect.is_empty() && self.source_badge_rect.contains_pt(pt) {
            return 5;
        }
        if !self.progress_hit_rect().is_empty() && self.progress_hit_rect().contains_pt(pt) {
            return 6;
        }
        0
    }

    // --- Custom Liquid Glass Context Menu ---

    fn close_menu(&mut self) {
        if let Some(m) = self.menu.take() {
            if !m.hwnd.0.is_null() {
                unsafe {
                    let _ = DestroyWindow(m.hwnd);
                }
            }
        }
    }

    fn show_context_menu(&mut self, pt: PointI) {
        self.close_menu();
        let pad = self.s(10.0);
        let menu_w = self.s(248.0);
        let mut rows = vec![
            WidgetMenuRow {
                kind: "slider",
                text: "",
                glyph: "",
                is_danger: false,
                act: None,
                bounds: RectI::empty(),
            },
            WidgetMenuRow {
                kind: "sep",
                text: "",
                glyph: "",
                is_danger: false,
                act: None,
                bounds: RectI::empty(),
            },
            WidgetMenuRow {
                kind: "toggle",
                glyph: "▤",
                text: "Компактний режим",
                is_danger: false,
                act: Some(WidgetMenuAct::ToggleCompact),
                bounds: RectI::empty(),
            },
            WidgetMenuRow {
                kind: "toggle",
                glyph: "◈",
                text: "Поверх усіх вікон",
                is_danger: false,
                act: Some(WidgetMenuAct::ToggleAlwaysOnTop),
                bounds: RectI::empty(),
            },
            WidgetMenuRow {
                kind: "toggle",
                glyph: "⚡",
                text: "Автозапуск із Windows",
                is_danger: false,
                act: Some(WidgetMenuAct::ToggleStartup),
                bounds: RectI::empty(),
            },
            WidgetMenuRow {
                kind: "sep",
                text: "",
                glyph: "",
                is_danger: false,
                act: None,
                bounds: RectI::empty(),
            },
            WidgetMenuRow {
                kind: "action",
                glyph: "⚙",
                text: "Лаунчер і налаштування",
                is_danger: false,
                act: Some(WidgetMenuAct::OpenLauncher),
                bounds: RectI::empty(),
            },
            WidgetMenuRow {
                kind: "action",
                glyph: "—",
                text: "Сховати в трей (Alt + M)",
                is_danger: false,
                act: Some(WidgetMenuAct::HideToTray),
                bounds: RectI::empty(),
            },
            WidgetMenuRow {
                kind: "action",
                glyph: "✕",
                text: "Закрити віджет",
                is_danger: true,
                act: Some(WidgetMenuAct::ExitWidget),
                bounds: RectI::empty(),
            },
        ];

        let mut y = pad + self.s(8.0);
        let inner_w = menu_w - self.s(16.0);
        for r in &mut rows {
            let h = match r.kind {
                "slider" => self.s(50.0),
                "sep" => self.s(9.0),
                _ => self.s(32.0),
            };
            r.bounds = RectI::new(pad + self.s(8.0), y, inner_w, h);
            y += h;
        }
        let menu_h = (y - pad) + self.s(8.0);
        let w = menu_w + pad * 2;
        let h = menu_h + pad * 2;

        let wa = self.work_area;
        let mut x = pt.x - pad;
        let mut py = pt.y - pad;
        if x + menu_w + pad > wa.right() - self.s(6.0) {
            x = pt.x - menu_w - pad;
        }
        if py + menu_h + pad > wa.bottom() - self.s(6.0) {
            py = pt.y - menu_h - pad;
        }
        if x < wa.left() - pad + self.s(6.0) {
            x = wa.left() - pad + self.s(6.0);
        }
        if py < wa.top() - pad + self.s(6.0) {
            py = wa.top() - pad + self.s(6.0);
        }

        let cls = to_wide("AetherMediaWidgetMenuClass");
        let title = to_wide("");
        let hwnd = unsafe {
            let hinst = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                PCWSTR(cls.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_POPUP,
                x,
                py,
                w,
                h,
                HWND::default(),
                None,
                hinst,
                None,
            )
            .unwrap_or_default()
        };
        if hwnd.0.is_null() {
            return;
        }

        self.menu = Some(WidgetMenuState {
            hwnd,
            x,
            y: py,
            w,
            h,
            menu_w,
            menu_h,
            pad,
            rows,
            hover_row: -1,
            dragging_slider: false,
            tracking_mouse: false,
            slider_track_rect: RectI::empty(),
            bmp: None,
        });
        self.render_menu();
        unsafe {
            let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, py, w, h, SWP_SHOWWINDOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(hwnd);
        }
    }

    fn render_menu(&mut self) {
        let dpi = self.dpi;
        let alpha = self.cfg.card_alpha;
        let chk_compact = self.cfg.compact_mode;
        let chk_top = self.cfg.always_on_top;
        let chk_start = is_suite_autostart_enabled();

        let Some(ref mut m) = self.menu else {
            return;
        };
        if m.hwnd.0.is_null() {
            return;
        }
        if m.bmp.is_none() {
            m.bmp = Bitmap::new(m.w, m.h);
        }
        let Some(ref bmp) = m.bmp else {
            return;
        };
        let Some(g) = Graphics::from_bitmap(bmp) else {
            return;
        };
        g.clear_transparent_and_setup();

        let s = |v: f32| scale(v, dpi);
        let card = RectI::new(m.pad, m.pad, m.menu_w, m.menu_h);
        let rad = s(12.0);
        for i in (1..=3).rev() {
            let sp = s(i as f32 * 2.0);
            let sr = RectI::new(
                card.x - sp / 2,
                card.y + s(i as f32),
                card.width + sp,
                card.height + sp / 2,
            );
            if let Some(p) = GraphicsPath::round_rect(sr, rad + sp / 2) {
                let sb = SolidBrush::new(Color::argb(26, 3, 2, 10));
                g.fill_path(&sb, &p);
            }
        }

        let th_menu = self.theme.clone();
        if let Some(cp) = GraphicsPath::round_rect(card, rad) {
            let base_scrim = LinearGradientBrush::new_i(
                PointI::new(card.x, card.y),
                PointI::new(card.right(), card.bottom()),
                SuiteTheme::with_alpha(th_menu.bg_top, 232),
                SuiteTheme::with_alpha(th_menu.bg_bot, 242),
            );
            g.fill_path(&base_scrim, &cp);

            let glass_frost = LinearGradientBrush::new_i(
                PointI::new(card.x, card.y),
                PointI::new(card.x, card.bottom()),
                SuiteTheme::with_alpha(th_menu.sub_top, 46),
                Color::argb(0, th_menu.sub_bot.r(), th_menu.sub_bot.g(), th_menu.sub_bot.b()),
            );
            g.fill_path(&glass_frost, &cp);

            let rim_grad = LinearGradientBrush::new_i(
                PointI::new(card.x, card.y),
                PointI::new(card.right(), card.bottom()),
                SuiteTheme::with_alpha(th_menu.rim_top, 185),
                SuiteTheme::with_alpha(th_menu.rim_bot, 115),
            );
            let pen = Pen::from_brush(&rim_grad, (1.15 * dpi).max(1.0));
            g.draw_path(&pen, &cp);
        }

        let f_main = Font::new("Segoe UI", 8.8);
        let f_bold = Font::new("Segoe UI Semibold", 8.8);
        let f_small = Font::new("Segoe UI Semibold", 7.8);
        let f_glyph = Font::new("Segoe UI Symbol", 9.0);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, false);
        let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);

        for i in 0..m.rows.len() {
            let r = m.rows[i].clone();
            let hov = (i as i32) == m.hover_row;

            match r.kind {
                "sep" => {
                    let ly = (r.bounds.y + r.bounds.height / 2) as f32;
                    let p = Pen::new(Color::argb(30, 210, 195, 255), 1.0);
                    g.draw_line(
                        &p,
                        (r.bounds.x + s(6.0)) as f32,
                        ly,
                        (r.bounds.right() - s(6.0)) as f32,
                        ly,
                    );
                }
                "slider" => {
                    let pct = ((((alpha - 30) as f64 / 200.0) * 100.0).round() as i32).clamp(0, 100);
                    let tb = SolidBrush::new(Color::rgb(242, 246, 255));
                    g.draw_string(
                        "Щільність скла",
                        &f_bold,
                        &tb,
                        RectF::new(
                            (r.bounds.x + s(8.0)) as f32,
                            (r.bounds.y + s(3.0)) as f32,
                            (r.bounds.width - s(58.0)) as f32,
                            s(18.0) as f32,
                        ),
                        &sf_l,
                    );
                    let br = RectI::new(
                        r.bounds.right() - s(46.0),
                        r.bounds.y + s(3.0),
                        s(38.0),
                        s(18.0),
                    );
                    if let Some(bp) = GraphicsPath::round_rect(br, s(5.0)) {
                        let bb = SolidBrush::new(Color::argb(46, 255, 255, 255));
                        let bt = SolidBrush::new(Color::rgb(245, 250, 255));
                        g.fill_path(&bb, &bp);
                        g.draw_string(
                            &format!("{}%", pct),
                            &f_small,
                            &bt,
                            RectF::from_rect(br),
                            &sf_c,
                        );
                    }

                    let ty = r.bounds.y + s(31.0);
                    let th = s(6.0);
                    m.slider_track_rect =
                        RectI::new(r.bounds.x + s(10.0), ty, r.bounds.width - s(20.0), th);
                    if let Some(tp) = GraphicsPath::round_rect(m.slider_track_rect, th / 2) {
                        let tb_tr = SolidBrush::new(Color::argb(48, 255, 255, 255));
                        g.fill_path(&tb_tr, &tp);
                    }

                    let fw =
                        ((m.slider_track_rect.width as f64 * (pct as f64 / 100.0)).round() as i32)
                            .max(th);
                    let fr = RectI::new(m.slider_track_rect.x, ty, fw, th);
                    if let Some(fp) = GraphicsPath::round_rect(fr, th / 2) {
                        let fb = LinearGradientBrush::new_i(
                            PointI::new(m.slider_track_rect.x, ty),
                            PointI::new(m.slider_track_rect.right(), ty),
                            th_menu.accent1,
                            th_menu.accent2,
                        );
                        g.fill_path(&fb, &fp);
                    }

                    let td = s(13.0);
                    let tx = m.slider_track_rect.x
                        + (((m.slider_track_rect.width - td) as f64 * (pct as f64 / 100.0)).round()
                            as i32);
                    let tr = RectI::new(tx, ty + (th - td) / 2, td, td);
                    let thb = SolidBrush::new(Color::WHITE);
                    let thp = Pen::new(Color::argb(160, 190, 225, 255), (1.4 * dpi).max(1.0));
                    g.fill_ellipse_i(&thb, tr);
                    g.draw_ellipse_i(&thp, tr);
                }
                _ => {
                    if hov {
                        let hc = if r.is_danger {
                            Color::argb(46, 244, 63, 94)
                        } else {
                            Color::argb(30, 210, 195, 255)
                        };
                        if let Some(hp) = GraphicsPath::round_rect(r.bounds, s(7.0)) {
                            let hb = SolidBrush::new(hc);
                            g.fill_path(&hb, &hp);
                        }
                    }
                    let mut tx = r.bounds.x + s(8.0);
                    if !r.glyph.is_empty() {
                        let gc = if r.is_danger {
                            Color::rgb(251, 113, 133)
                        } else {
                            Color::rgb(190, 170, 235)
                        };
                        let gb = SolidBrush::new(gc);
                        g.draw_string(
                            r.glyph,
                            &f_glyph,
                            &gb,
                            RectF::new(
                                (r.bounds.x + s(6.0)) as f32,
                                r.bounds.y as f32,
                                s(20.0) as f32,
                                r.bounds.height as f32,
                            ),
                            &sf_c,
                        );
                        tx = r.bounds.x + s(29.0);
                    }
                    let tc = if r.is_danger {
                        Color::rgb(244, 128, 146)
                    } else {
                        Color::rgb(234, 230, 245)
                    };
                    let rp = if r.kind == "toggle" { s(44.0) } else { s(8.0) };
                    let tb = SolidBrush::new(tc);
                    g.draw_string(
                        r.text,
                        &f_main,
                        &tb,
                        RectF::new(
                            tx as f32,
                            r.bounds.y as f32,
                            (r.bounds.right() - tx - rp) as f32,
                            r.bounds.height as f32,
                        ),
                        &sf_l,
                    );

                    if r.kind == "toggle" {
                        let on = match r.act {
                            Some(WidgetMenuAct::ToggleCompact) => chk_compact,
                            Some(WidgetMenuAct::ToggleAlwaysOnTop) => chk_top,
                            Some(WidgetMenuAct::ToggleStartup) => chk_start,
                            _ => false,
                        };
                        let sw_w = s(30.0);
                        let sw_h = s(16.0);
                        let sr = RectI::new(
                            r.bounds.right() - s(8.0) - sw_w,
                            r.bounds.y + (r.bounds.height - sw_h) / 2,
                            sw_w,
                            sw_h,
                        );
                        if let Some(sp) = GraphicsPath::round_rect(sr, sw_h / 2) {
                            let sb = SolidBrush::new(if on {
                                th_menu.accent1
                            } else {
                                SuiteTheme::with_alpha(th_menu.sub_rim, 56)
                            });
                            g.fill_path(&sb, &sp);
                        }
                        let kd = sw_h - s(4.0);
                        let kx = if on {
                            sr.right() - kd - s(2.0)
                        } else {
                            sr.x + s(2.0)
                        };
                        let kb = SolidBrush::new(if on {
                            Color::rgb(16, 12, 26)
                        } else {
                            Color::rgb(220, 215, 235)
                        });
                        g.fill_ellipse_i(&kb, RectI::new(kx, sr.y + s(2.0), kd, kd));
                    }
                }
            }
        }

        set_layered_bitmap(m.hwnd, bmp, m.x, m.y);
    }

    fn update_menu_slider(&mut self, mx: i32) {
        let track = match &self.menu {
            Some(m) => m.slider_track_rect,
            None => return,
        };
        if track.width <= 0 {
            return;
        }
        let ratio = (((mx - track.x) as f64) / (track.width as f64)).clamp(0.0, 1.0);
        let alpha = ((30.0 + ratio * 200.0).round() as i32).clamp(30, 230);
        self.cfg.card_alpha = alpha;
        self.save_config();
        self.render_widget();
        self.render_menu();
    }

    fn execute_menu_act(&mut self, act: WidgetMenuAct) {
        match act {
            WidgetMenuAct::ToggleCompact => {
                self.cfg.compact_mode = !self.cfg.compact_mode;
                self.save_config();
                self.update_dimensions();
                self.apply_initial_position();
                self.update_desktop_visibility_now();
            }
            WidgetMenuAct::ToggleAlwaysOnTop => {
                self.cfg.always_on_top = !self.cfg.always_on_top;
                self.save_config();
                self.update_desktop_visibility_now();
            }
            WidgetMenuAct::ToggleStartup => {
                let cur = is_suite_autostart_enabled();
                set_suite_autostart_enabled(!cur);
            }
            WidgetMenuAct::OpenLauncher => {
                open_launcher_window();
            }
            WidgetMenuAct::HideToTray => {
                self.toggle_visibility();
            }
            WidgetMenuAct::ExitWidget => unsafe {
                PostQuitMessage(0);
            },
        }
    }
}

// --- WinEvent Hook & Window Procs ---

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    id_obj: i32,
    _id_child: i32,
    _thr: u32,
    _time: u32,
) {
    if id_obj != 0 || hwnd.0.is_null() || IS_DRAGGING_ATOMIC.load(Ordering::Relaxed) {
        return;
    }
    let w = WIDGET_HWND_ATOMIC.load(Ordering::Relaxed);
    if w != 0 {
        let _ = PostMessageW(
            HWND(w as *mut std::ffi::c_void),
            WM_APP_WINEVENT,
            WPARAM(0),
            LPARAM(0),
        );
    }
}

fn unpack_pt(lparam: LPARAM) -> PointI {
    let x = (lparam.0 & 0xFFFF) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    PointI::new(x, y)
}

unsafe extern "system" fn widget_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            if wparam.0 as i32 == HOTKEY_ID {
                with_app(|app| app.toggle_visibility());
                return LRESULT(0);
            }
        }
        WM_TIMER => {
            let tid = wparam.0;
            with_app(|app| match tid {
                TIMER_ANIM => {
                    if !app.cfg.is_hidden && !app.is_auto_hidden_by_app {
                        let fading = app.step_crossfade();
                        if app.snap.is_playing {
                            app.eq_phase += 0.28;
                            if app.marquee_wait > 0 {
                                app.marquee_wait -= 1;
                            } else {
                                app.marquee_offset += 1.3;
                            }
                        }
                        if app.snap.is_playing || fading {
                            app.render_widget();
                        }
                        app.sync_anim_timer();
                    } else {
                        app.sync_anim_timer();
                    }
                }
                TIMER_VIS_DEBOUNCE => {
                    let _ = KillTimer(hwnd, TIMER_VIS_DEBOUNCE);
                    app.update_desktop_visibility_now();
                }
                TIMER_VOL_OSD => {
                    let _ = KillTimer(hwnd, TIMER_VOL_OSD);
                    app.vol_osd_pct = None;
                    app.render_widget();
                }
                _ => {}
            });
            return LRESULT(0);
        }
        WM_APP_VOL_OSD => {
            let v = LATEST_VOL_OSD.load(Ordering::Relaxed);
            if v >= 0 {
                with_app(|app| {
                    app.vol_osd_pct = Some(v);
                    let _ = KillTimer(hwnd, TIMER_VOL_OSD);
                    let _ = SetTimer(hwnd, TIMER_VOL_OSD, 1200, None);
                    app.render_widget();
                });
            }
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let step = if delta > 0 { 4 } else { -4 };
            with_app(|app| {
                let _ = app.vol_tx.send(step);
            });
            return LRESULT(0);
        }
        WM_DPICHANGED | WM_DISPLAYCHANGE => {
            with_app(|app| {
                app.dpi = get_window_dpi_scale(hwnd);
                let mon = resolve_target_monitor(app.suite_cfg.target_monitor);
                app.work_area = mon.work_area;
                app.update_dimensions();
                app.apply_initial_position();
                app.update_desktop_visibility_now();
            });
            return LRESULT(0);
        }
        WM_APP_WINEVENT => {
            let _ = KillTimer(hwnd, TIMER_VIS_DEBOUNCE);
            let _ = SetTimer(hwnd, TIMER_VIS_DEBOUNCE, 65, None);
            return LRESULT(0);
        }
        WM_APP_LYRICS => {
            with_app(|app| {
                let res = app.latest_lyrics.lock().ok().and_then(|mut g| g.take());
                if let Some((tk, opt_track)) = res {
                    if tk == app.snap.track_key {
                        app.lyrics_loading = false;
                        app.lyrics_track = opt_track;
                        if !app.cfg.is_hidden && !app.is_auto_hidden_by_app {
                            app.render_widget();
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_APP_SMTC_SNAP => {
            with_app(|app| {
                let shared = MediaHub::global().latest();
                app.apply_snapshot(shared.snap.clone(), shared.thumb_hash);
            });
            return LRESULT(0);
        }
        WM_APP_TRAY => {
            let ev = (lparam.0 & 0xFFFF) as u32;
            if ev == WM_LBUTTONUP {
                with_app(|app| app.toggle_visibility());
            } else if ev == WM_RBUTTONUP {
                let entries = vec![
                    TrayMenuEntry::Item {
                        id: 1,
                        label: "Показати / Сховати віджет (Alt + M)".to_string(),
                        checked: false,
                    },
                    TrayMenuEntry::Item {
                        id: 2,
                        label: "Скинути позицію (правий нижній кут)".to_string(),
                        checked: false,
                    },
                    TrayMenuEntry::Separator,
                    TrayMenuEntry::Item {
                        id: 3,
                        label: "Вийти з віджета".to_string(),
                        checked: false,
                    },
                ];
                if let Some(cmd) = show_tray_popup_menu(hwnd, &entries) {
                    with_app(|app| match cmd {
                        1 => app.toggle_visibility(),
                        2 => {
                            app.cfg.has_custom_pos = false;
                            app.cfg.is_hidden = false;
                            app.apply_initial_position();
                            app.save_config();
                            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                            app.update_desktop_visibility_now();
                            app.render_widget();
                        }
                        3 => PostQuitMessage(0),
                        _ => {}
                    });
                }
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let pt = unpack_pt(lparam);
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
                if app.seeking {
                    if app.progress_bar_rect.width > 0 {
                        let frac = ((pt.x - app.progress_bar_rect.x) as f64
                            / app.progress_bar_rect.width as f64)
                            .clamp(0.0, 1.0);
                        app.seek_preview_frac = Some(frac);
                        app.render_widget();
                    }
                    return;
                }
                if app.dragging {
                    let cur = cursor_pos();
                    let wa = app.work_area;
                    let nx = (app.drag_orig_pos.x + (cur.x - app.drag_start_screen.x)).clamp(
                        wa.left() - app.shadow_pad,
                        wa.right() - app.card_w - app.shadow_pad,
                    );
                    let ny = (app.drag_orig_pos.y + (cur.y - app.drag_start_screen.y)).clamp(
                        wa.top() - app.shadow_pad,
                        wa.bottom() - app.card_h - app.shadow_pad,
                    );
                    app.left = nx;
                    app.top = ny;
                    let _ = SetWindowPos(
                        hwnd,
                        HWND::default(),
                        nx,
                        ny,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    if app.suite_cfg.acrylic_blur_enabled {
                        app.render_widget();
                    }
                    return;
                }
                let h = app.hit_button(pt);
                USE_HAND_ATOMIC.store(h != 0, Ordering::Relaxed);
                if h != app.hover_btn {
                    app.hover_btn = h;
                    app.render_widget();
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            USE_HAND_ATOMIC.store(false, Ordering::Relaxed);
            with_app(|app| {
                app.tracking_mouse = false;
                if !app.dragging && app.hover_btn != 0 {
                    app.hover_btn = 0;
                    app.render_widget();
                }
            });
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            let hand = USE_HAND_ATOMIC.load(Ordering::Relaxed);
            if let Ok(cur) = LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }) {
                let _ = SetCursor(cur);
            }
            return LRESULT(1);
        }
        WM_LBUTTONDOWN => {
            let pt = unpack_pt(lparam);
            with_app(|app| {
                let h = app.hit_button(pt);
                match h {
                    1 => {
                        broadcast_msg(MSG_ISLAND_MANUAL_TRACK, 1);
                        MediaHub::global().send(MediaCmd::Prev);
                        return;
                    }
                    2 => {
                        app.snap.is_playing = !app.snap.is_playing;
                        app.sync_anim_timer();
                        app.render_widget();
                        broadcast_msg(MSG_ISLAND_MANUAL_TRACK, 2);
                        MediaHub::global().send(MediaCmd::TogglePlay);
                        return;
                    }
                    3 => {
                        broadcast_msg(MSG_ISLAND_MANUAL_TRACK, 3);
                        MediaHub::global().send(MediaCmd::Next);
                        return;
                    }
                    4 => {
                        app.toggle_visibility();
                        return;
                    }
                    7 => {
                        app.toggle_lyrics();
                        return;
                    }
                    5 => {
                        MediaHub::global().send(MediaCmd::CycleSession);
                        return;
                    }
                    6 => {
                        if app.progress_bar_rect.width > 0 && app.snap.duration_sec > 1.0 {
                            let frac = ((pt.x - app.progress_bar_rect.x) as f64
                                / app.progress_bar_rect.width as f64)
                                .clamp(0.0, 1.0);
                            app.seeking = true;
                            app.seek_preview_frac = Some(frac);
                            let _ = SetCapture(hwnd);
                            app.render_widget();
                        }
                        return;
                    }
                    _ => {}
                }
                app.dragging = true;
                IS_DRAGGING_ATOMIC.store(true, Ordering::Relaxed);
                app.drag_start_screen = cursor_pos();
                app.drag_orig_pos = PointI::new(app.left, app.top);
                let _ = SetCapture(hwnd);
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            IS_DRAGGING_ATOMIC.store(false, Ordering::Relaxed);
            with_app(|app| {
                if app.seeking {
                    app.seeking = false;
                    if let Some(frac) = app.seek_preview_frac.take() {
                        let target_sec = (frac * app.snap.duration_sec).clamp(0.0, app.snap.duration_sec);
                        app.snap.position_sec = target_sec;
                        app.snap.snapshot_instant = std::time::Instant::now();
                        MediaHub::global().send(MediaCmd::Seek(target_sec));
                    }
                    app.render_widget();
                    return;
                }
                if app.dragging {
                    app.dragging = false;
                    app.cfg.has_custom_pos = true;
                    app.cfg.pos_x = app.left;
                    app.cfg.pos_y = app.top;
                    app.save_config();
                }
            });
            return LRESULT(0);
        }
        WM_RBUTTONDOWN => {
            let screen_pt = cursor_pos();
            with_app(|app| app.show_context_menu(screen_pt));
            return LRESULT(0);
        }
        WM_DESTROY => {
            let _ = UnregisterHotKey(hwnd, HOTKEY_ID);
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {
            let tm = TOGGLE_MSG_ATOMIC.load(Ordering::Relaxed);
            if tm != 0 && msg == tm {
                with_app(|app| app.toggle_visibility());
                return LRESULT(0);
            }
            let rm = RELOAD_MSG_ATOMIC.load(Ordering::Relaxed);
            if rm != 0 && msg == rm {
                with_app(|app| {
                    app.load_config();
                    app.update_dimensions();
                    app.apply_initial_position();
                    app.update_desktop_visibility_now();
                    if !app.cfg.is_hidden {
                        app.render_widget();
                    }
                });
                return LRESULT(0);
            }
            let srm = SUITE_RELOAD_MSG_ATOMIC.load(Ordering::Relaxed);
            if srm != 0 && msg == srm {
                with_app(|app| {
                    app.theme = load_active_theme();
                    app.apply_suite_settings();
                });
                return LRESULT(0);
            }
            let thm = THEME_SYNC_MSG_ATOMIC.load(Ordering::Relaxed);
            if thm != 0 && msg == thm {
                with_app(|app| {
                    app.theme = load_active_theme();
                    if !app.cfg.is_hidden && !app.is_auto_hidden_by_app {
                        app.render_widget();
                    }
                });
                return LRESULT(0);
            }
            let am = ACTION_MSG_ATOMIC.load(Ordering::Relaxed);
            if am != 0 && msg == am {
                match wparam.0 {
                    ACT_WIDGET_RESET_POS => {
                        with_app(|app| {
                            app.cfg.has_custom_pos = false;
                            app.cfg.is_hidden = false;
                            app.apply_initial_position();
                            app.save_config();
                            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                            app.update_desktop_visibility_now();
                            app.render_widget();
                        });
                    }
                    ACT_MODULE_QUIT => {
                        PostQuitMessage(0);
                    }
                    _ => {}
                }
                return LRESULT(0);
            }
            let qm = QUIT_ALL_MSG_ATOMIC.load(Ordering::Relaxed);
            if qm != 0 && msg == qm {
                PostQuitMessage(0);
                return LRESULT(0);
            }
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn menu_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEMOVE => {
            let pt = unpack_pt(lparam);
            with_app(|app| {
                let dragging = match app.menu.as_mut() {
                    Some(m) => {
                        if !m.tracking_mouse {
                            let mut tme = TRACKMOUSEEVENT {
                                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                                dwFlags: TME_LEAVE,
                                hwndTrack: hwnd,
                                dwHoverTime: 0,
                            };
                            let _ = TrackMouseEvent(&mut tme);
                            m.tracking_mouse = true;
                        }
                        m.dragging_slider
                    }
                    None => return,
                };
                if dragging {
                    app.update_menu_slider(pt.x);
                    return;
                }
                let mut changed = false;
                if let Some(ref mut m) = app.menu {
                    let mut f = -1i32;
                    for (i, r) in m.rows.iter().enumerate() {
                        if r.bounds.contains_pt(pt) {
                            f = i as i32;
                            break;
                        }
                    }
                    if f != m.hover_row {
                        m.hover_row = f;
                        changed = true;
                    }
                }
                if changed {
                    app.render_menu();
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            with_app(|app| {
                let mut changed = false;
                if let Some(ref mut m) = app.menu {
                    m.tracking_mouse = false;
                    if !m.dragging_slider && m.hover_row != -1 {
                        m.hover_row = -1;
                        changed = true;
                    }
                }
                if changed {
                    app.render_menu();
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let pt = unpack_pt(lparam);
            with_app(|app| {
                let mut kind = "";
                let mut act = None;
                if let Some(ref mut m) = app.menu {
                    for r in &m.rows {
                        if r.bounds.contains_pt(pt) {
                            kind = r.kind;
                            act = r.act;
                            if r.kind == "slider" {
                                m.dragging_slider = true;
                                let _ = SetCapture(hwnd);
                            }
                            break;
                        }
                    }
                }
                match kind {
                    "slider" => app.update_menu_slider(pt.x),
                    "toggle" => {
                        if let Some(a) = act {
                            app.execute_menu_act(a);
                            app.render_menu();
                        }
                    }
                    "action" => {
                        app.close_menu();
                        if let Some(a) = act {
                            app.execute_menu_act(a);
                        }
                    }
                    _ => {}
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            with_app(|app| {
                if let Some(ref mut m) = app.menu {
                    m.dragging_slider = false;
                }
            });
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            if wparam.0 as u16 == VK_ESCAPE.0 {
                let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            return LRESULT(0);
        }
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) == WA_INACTIVE {
                let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            return LRESULT(0);
        }
        WM_CLOSE => {
            with_app(|app| app.close_menu());
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub fn run() {
    set_dpi_aware();
    let Some(instance_guard) = acquire_single_instance(
        "Local\\AetherMediaWidgetMutex",
        "WM_AETHER_MEDIA_WIDGET_TOGGLE",
    ) else {
        return;
    };
    RELOAD_MSG_ATOMIC.store(register_window_message(MSG_WIDGET_RELOAD), Ordering::Relaxed);
    THEME_SYNC_MSG_ATOMIC.store(register_window_message(MSG_THEME_SYNC), Ordering::Relaxed);
    SUITE_RELOAD_MSG_ATOMIC.store(
        register_window_message(MSG_SUITE_CONFIG_RELOAD),
        Ordering::Relaxed,
    );
    ACTION_MSG_ATOMIC.store(register_window_message(MSG_WIDGET_ACTION), Ordering::Relaxed);
    QUIT_ALL_MSG_ATOMIC.store(register_window_message(MSG_SUITE_QUIT_ALL), Ordering::Relaxed);

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    let suite_cfg = SuiteConfig::load();
    let mon = resolve_target_monitor(suite_cfg.target_monitor);
    let dpi = mon.dpi_scale;
    let base_dir = exe_dir();

    unsafe {
        let hinst = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();

        let cls = to_wide("AetherMediaWidgetClass");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(widget_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(cls.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let menu_cls = to_wide("AetherMediaWidgetMenuClass");
        let wc_menu = WNDCLASSW {
            lpfnWndProc: Some(menu_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(menu_cls.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc_menu);

        let title = to_wide("Aether Media Widget");
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            PCWSTR(cls.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            0,
            0,
            100,
            100,
            HWND::default(),
            None,
            hinst,
            None,
        )
        .unwrap_or_default();
        if hwnd.0.is_null() {
            return;
        }

        WIDGET_HWND_ATOMIC.store(hwnd.0 as isize, Ordering::Relaxed);
        TOGGLE_MSG_ATOMIC.store(instance_guard.toggle_msg, Ordering::Relaxed);

        let hk = suite_cfg.hotkey_widget;
        if hk.vk != 0 {
            let _ = RegisterHotKey(hwnd, HOTKEY_ID, HOT_KEY_MODIFIERS(hk.mods), hk.vk);
        }

        let (vol_tx, vol_rx) = mpsc::channel::<i32>();
        let hwnd_val = hwnd.0 as isize;
        std::thread::spawn(move || {
            while let Ok(mut delta) = vol_rx.recv() {
                while let Ok(d) = vol_rx.try_recv() {
                    delta += d;
                }
                let (cur, _) = get_master_volume();
                let next = (cur + delta).clamp(0, 100);
                set_master_volume(next);
                LATEST_VOL_OSD.store(next, Ordering::Relaxed);
                let target = HWND(hwnd_val as *mut std::ffi::c_void);
                let _ = PostMessageW(target, WM_APP_VOL_OSD, WPARAM(0), LPARAM(0));
            }
        });

        let media_sub = MediaHub::global().subscribe(hwnd, WM_APP_SMTC_SNAP);

        let tray = if !is_mutex_alive(MUTEX_LAUNCHER) {
            build_tray_icon()
                .map(|hic| TrayIcon::new(hwnd, 1, WM_APP_TRAY, "Aether Media Widget (Alt + M)", hic))
        } else {
            None
        };

        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        let hooks = vec![
            SetWinEventHook(0x0003, 0x0003, None, Some(win_event_proc), 0, 0, flags),
            SetWinEventHook(0x0016, 0x0017, None, Some(win_event_proc), 0, 0, flags),
            SetWinEventHook(0x8002, 0x8003, None, Some(win_event_proc), 0, 0, flags),
            SetWinEventHook(0x800B, 0x800B, None, Some(win_event_proc), 0, 0, flags),
        ];

        let mut app = WidgetApp {
            hwnd,
            toggle_msg: instance_guard.toggle_msg,
            cfg_path: base_dir.join("widget_config.json"),
            cfg: WidgetConfig::default(),
            suite_cfg,
            theme: load_active_theme(),
            dpi,
            mon_bounds: mon.bounds,
            work_area: mon.work_area,
            left: 0,
            top: 0,
            width: 100,
            height: 100,
            shadow_pad: 28,
            card_w: 346,
            card_h: 116,
            back_buffer: None,
            shell_cache: StaticLayerCache::new(),
            backdrop: FrostedBackdrop::new(),
            backdrop_rev: 0,
            was_visible_on_screen: false,
            anim_timer_on: false,
            cover_bmp: None,
            prev_cover_bmp: None,
            cover_fade: 1.0,
            cover_accent: Color::rgb(245, 169, 66),
            target_accent: Color::rgb(245, 169, 66),
            last_thumb_hash: 0,
            snap: MediaSnapshot::default_widget(),
            vol_tx,
            _media_sub: Some(media_sub),
            hover_btn: 0,
            btn_prev: RectI::empty(),
            btn_play: RectI::empty(),
            btn_next: RectI::empty(),
            btn_hide: RectI::empty(),
            btn_lyrics: RectI::empty(),
            source_badge_rect: RectI::empty(),
            progress_bar_rect: RectI::empty(),
            lyrics_open: false,
            lyrics_loading: false,
            lyrics_track: None,
            latest_lyrics: Arc::new(Mutex::new(None)),
            seeking: false,
            seek_preview_frac: None,
            vol_osd_pct: None,
            dragging: false,
            tracking_mouse: false,
            drag_start_screen: PointI::default(),
            drag_orig_pos: PointI::default(),
            eq_phase: 0.0,
            marquee_offset: 0.0,
            marquee_wait: 45,
            is_auto_hidden_by_app: false,
            menu: None,
            _tray: tray,
            hooks,
        };

        app.load_config();
        app.update_dimensions();
        app.apply_initial_position();
        app.update_desktop_visibility_now();
        app.request_poll();

        APP.with(|cell| {
            *cell.borrow_mut() = Some(app);
        });

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        WIDGET_HWND_ATOMIC.store(0, Ordering::Relaxed);
        with_app(|app| {
            app.close_menu();
            for h in app.hooks.drain(..) {
                if !h.is_invalid() {
                    let _ = UnhookWinEvent(h);
                }
            }
        });
        APP.with(|cell| {
            *cell.borrow_mut() = None;
        });
    }
}
