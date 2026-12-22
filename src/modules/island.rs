//! Aether Island (`AetherSuite.exe --module island`) — Top-centre Liquid Glass Dynamic Pill.
//! Appears unobtrusively for ~2.4s ONLY on:
//! - Manual track switches (`MSG_ISLAND_MANUAL_TRACK` or hardware media keys — never auto-advance!)
//! - System volume or brightness changes
//! - Bluetooth device connect / disconnect (with live battery %)
//! Expands smoothly on mouse hover with interactive media controls and auto-hides in fullscreen games/videos.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, TrackMouseEvent, UnregisterHotKey, HOT_KEY_MODIFIERS, TME_LEAVE,
    TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, KillTimer,
    LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassW, SetCursor, SetTimer, SetWindowPos,
    SetWindowsHookExW, ShowWindow, TranslateMessage, UnhookWindowsHookEx, HHOOK, HWND_TOPMOST,
    IDC_ARROW, IDC_HAND, KBDLLHOOKSTRUCT, MSG, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE,
    WH_KEYBOARD_LL, WM_APP, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_HOTKEY, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_SETCURSOR, WM_SYSKEYDOWN, WM_TIMER, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::ecosystem::list_bluetooth_devices;
use crate::gdip::{
    set_layered_bitmap, Bitmap, Color, Font, Graphics, GraphicsPath, LinearGradientBrush, Pen,
    PointI, RectF, RectI, SolidBrush, StringFormat, COMBINE_MODE_INTERSECT, COMBINE_MODE_REPLACE,
    STRING_ALIGN_CENTER, STRING_ALIGN_NEAR,
};
use crate::i18n::tr;
use crate::smtc::{MediaSnapshot, SmtcBridge};
use crate::suite_ipc::{
    SuiteConfig, ACT_MODULE_QUIT, MSG_ISLAND_ACTION, MSG_ISLAND_MANUAL_TRACK, MSG_ISLAND_RELOAD,
    MSG_ISLAND_TOGGLE, MSG_SUITE_CONFIG_RELOAD, MSG_SUITE_QUIT_ALL, MSG_THEME_SYNC, MUTEX_ISLAND,
};
use crate::theme::{load_active_theme, SuiteTheme};
use crate::win_utils::{
    acquire_single_instance, apply_window_blur, get_window_dpi_scale,
    is_fullscreen_game_or_video_active, register_window_message, resolve_target_monitor, scale,
    send_media_key, set_dpi_aware, to_wide, FrostedBackdrop, VK_MEDIA_NEXT_TRACK,
    VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK,
};

const HOTKEY_ID: i32 = 9089;
const TIMER_HIDE: usize = 1;
const TIMER_ANIM: usize = 2;
const WM_APP_ISLAND_EVENT: u32 = WM_APP + 60;
const WM_APP_MANUAL_MEDIA_KEY: u32 = WM_APP + 61;

#[derive(Clone)]
enum IslandPayload {
    Track(MediaSnapshot),
    Bluetooth { name: String, connected: bool, battery: Option<u8> },
}

struct IslandApp {
    hwnd: HWND,
    suite_cfg: SuiteConfig,
    theme: SuiteTheme,
    mon_bounds: RectI,
    dpi: f32,
    visible: bool,
    hovered: bool,
    tracking_mouse: bool,
    payload: Option<IslandPayload>,
    cover_bmp: Option<Bitmap>,
    last_cover_key: String,
    last_media: MediaSnapshot,
    anim_t: f32, // 0.0 = compact, 1.0 = expanded
    btn_prev: RectI,
    btn_play: RectI,
    btn_next: RectI,
    hover_btn: i32,
    back_buffer: Option<Bitmap>,
    backdrop: FrostedBackdrop,
    pending_event: Arc<Mutex<Option<IslandPayload>>>,
    manual_trigger_flag: Arc<Mutex<Option<Instant>>>,
    kb_hook: HHOOK,
}

static ISLAND_HWND_ATOMIC: AtomicIsize = AtomicIsize::new(0);
static RELOAD_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static SUITE_RELOAD_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static ACTION_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static QUIT_ALL_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static MANUAL_TRACK_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static THEME_SYNC_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static USE_HAND_ATOMIC: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static APP: RefCell<Option<IslandApp>> = const { RefCell::new(None) };
}

fn with_app<F: FnOnce(&mut IslandApp)>(f: F) {
    APP.with(|c| {
        if let Some(ref mut a) = *c.borrow_mut() {
            f(a);
        }
    });
}

fn unpack_pt(lp: LPARAM) -> PointI {
    PointI::new((lp.0 & 0xFFFF) as i16 as i32, ((lp.0 >> 16) & 0xFFFF) as i16 as i32)
}

unsafe extern "system" fn kb_media_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && (wparam.0 as u32 == WM_KEYDOWN || wparam.0 as u32 == WM_SYSKEYDOWN) {
        let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        // Only trigger on physical/external key presses, never our own injected keys (LLKHF_INJECTED = 0x10)
        if (kb.flags.0 & 0x10) == 0 {
            let vk = kb.vkCode as u8;
            if vk == VK_MEDIA_NEXT_TRACK || vk == VK_MEDIA_PREV_TRACK || vk == VK_MEDIA_PLAY_PAUSE {
                let h = ISLAND_HWND_ATOMIC.load(Ordering::Relaxed);
                if h != 0 {
                    let _ = PostMessageW(HWND(h as *mut c_void), WM_APP_MANUAL_MEDIA_KEY, WPARAM(vk as usize), LPARAM(0));
                }
            }
        }
    }
    CallNextHookEx(HHOOK::default(), code, wparam, lparam)
}

impl IslandApp {
    fn s(&self, v: f32) -> i32 {
        scale(v, self.dpi)
    }

    fn show_payload(&mut self, payload: IslandPayload) {
        if !self.suite_cfg.enable_island
            || is_fullscreen_game_or_video_active(self.hwnd, self.hwnd, self.mon_bounds)
        {
            return;
        }
        if let IslandPayload::Track(ref snap) = payload {
            self.last_media = snap.clone();
            if snap.track_key != self.last_cover_key
                || (self.cover_bmp.is_none() && snap.thumb_bytes.is_some())
            {
                self.last_cover_key = snap.track_key.clone();
                self.cover_bmp = snap.thumb_bytes.as_deref().and_then(|bytes| {
                    let raw = Bitmap::from_bytes(bytes)?;
                    let sz = self.s(56.0).max(48);
                    let sq = Bitmap::new_argb(sz, sz)?;
                    if let Some(g) = Graphics::from_bitmap(&sq) {
                        g.clear_transparent_and_setup();
                        let m = raw.width().min(raw.height()).max(1);
                        g.draw_image_crop(
                            &raw,
                            RectI::new(0, 0, sz, sz),
                            RectI::new((raw.width() - m) / 2, (raw.height() - m) / 2, m, m),
                        );
                    }
                    Some(sq)
                });
            }
        }
        self.payload = Some(payload);
        let mon = resolve_target_monitor(self.suite_cfg.target_monitor);
        self.mon_bounds = mon.bounds;
        self.dpi = mon.dpi_scale;

        if !self.visible {
            self.backdrop.capture_monitor(self.mon_bounds);
            self.anim_t = 0.0;
            self.hovered = false;
        }
        self.visible = true;
        self.render();
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_HIDE);
            if !self.hovered {
                let _ = SetTimer(self.hwnd, TIMER_HIDE, 2400, None);
            }
        }
    }

    fn hide_now(&mut self) {
        self.visible = false;
        self.hovered = false;
        self.anim_t = 0.0;
        self.back_buffer = None;
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_HIDE);
            let _ = KillTimer(self.hwnd, TIMER_ANIM);
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    fn render(&mut self) {
        let Some(payload) = self.payload.clone() else {
            return;
        };
        let t = self.anim_t.clamp(0.0, 1.0);
        let can_expand = matches!(payload, IslandPayload::Track(_));
        let eff_t = if can_expand { t } else { 0.0 };

        let pad = self.s(12.0);
        let cw = self.s(268.0 + eff_t * 84.0);
        let ch = self.s(42.0 + eff_t * 44.0);
        let win_w = cw + pad * 2;
        let win_h = ch + pad * 2;
        let left = self.mon_bounds.x + (self.mon_bounds.width - win_w) / 2;
        let top = self.mon_bounds.y + self.s(10.0) - pad;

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

        self.btn_prev = RectI::empty();
        self.btn_play = RectI::empty();
        self.btn_next = RectI::empty();

        if let Some(g) = Graphics::from_bitmap(&bmp) {
            g.clear_transparent_and_setup();
            let card = RectI::new(pad, pad, cw, ch);
            let rad = (ch / 2).min(self.s(24.0));

            for i in (1..=3).rev() {
                let sp = self.s(i as f32 * 2.2);
                let sr = RectI::new(
                    card.x - sp / 2,
                    card.y + self.s(i as f32 * 1.2),
                    card.width + sp,
                    card.height + sp / 2,
                );
                if let Some(p) = GraphicsPath::round_rect(sr, rad + sp / 2) {
                    let sb = SolidBrush::new(Color::argb(24, 2, 4, 12));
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
                    SuiteTheme::with_alpha(th.bg_top, th.bg_top.a().min(182))
                } else {
                    SuiteTheme::with_alpha(th.bg_top, th.bg_top.a().max(218))
                };
                let bg_bot = if drew_blur {
                    SuiteTheme::with_alpha(th.bg_bot, th.bg_bot.a().min(202))
                } else {
                    SuiteTheme::with_alpha(th.bg_bot, th.bg_bot.a().max(232))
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
                    PointI::new(card.x, card.y + self.s(18.0)),
                    SuiteTheme::with_alpha(th.sub_top, 52),
                    Color::argb(0, th.sub_top.r(), th.sub_top.g(), th.sub_top.b()),
                );
                g.fill_rect_i(&sheen, RectI::new(card.x, card.y, card.width, self.s(18.0)));

                let lang = self.suite_cfg.lang();
                let f_pri = Font::new("Segoe UI Semibold", 8.6);
                let f_sub = Font::new("Segoe UI", 7.4);
                let f_sym = Font::new("Segoe UI Symbol", 10.5);
                let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);
                let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);
                let wb = SolidBrush::new(th.text_main);
                let sub_b = SolidBrush::new(th.text_sub);

                match payload {
                    IslandPayload::Track(ref snap) => {
                        let art_sz = self.s(26.0 + eff_t * 18.0);
                        let art_r = RectI::new(
                            card.x + self.s(10.0),
                            card.y + self.s(8.0),
                            art_sz,
                            art_sz,
                        );
                        if let Some(ap) = GraphicsPath::round_rect(art_r, self.s(7.0)) {
                            let st = g.save();
                            g.set_clip_path(&ap, COMBINE_MODE_INTERSECT);
                            if let Some(ref cbmp) = self.cover_bmp {
                                g.draw_image_rect(cbmp, art_r);
                            } else {
                                let fb = SolidBrush::new(SuiteTheme::with_alpha(th.accent1, 78));
                                g.fill_rect_i(&fb, art_r);
                                g.draw_string("♫", &f_sym, &wb, RectF::from_rect(art_r), &sf_c);
                            }
                            g.restore(st);
                        }

                        let tx = art_r.right() + self.s(10.0);
                        let tw = (card.right() - tx - self.s(14.0)).max(self.s(60.0));
                        g.draw_string(
                            &snap.title,
                            &f_pri,
                            &wb,
                            RectF::new(tx as f32, (card.y + self.s(5.0)) as f32, tw as f32, self.s(18.0) as f32),
                            &sf_l,
                        );
                        g.draw_string(
                            &snap.artist,
                            &f_sub,
                            &sub_b,
                            RectF::new(tx as f32, (card.y + self.s(21.0)) as f32, tw as f32, self.s(15.0) as f32),
                            &sf_l,
                        );

                        if eff_t > 0.45 {
                            let row_y = card.bottom() - self.s(30.0);
                            let btn_sz = self.s(24.0);
                            let cx = card.x + card.width / 2;
                            self.btn_play = RectI::new(cx - btn_sz / 2, row_y, btn_sz, btn_sz);
                            self.btn_prev = RectI::new(self.btn_play.left() - self.s(16.0) - btn_sz, row_y, btn_sz, btn_sz);
                            self.btn_next = RectI::new(self.btn_play.right() + self.s(16.0), row_y, btn_sz, btn_sz);

                            for (id, br, sym) in [
                                (1, self.btn_prev, "⏮"),
                                (2, self.btn_play, if snap.is_playing { "⏸" } else { "▶" }),
                                (3, self.btn_next, "⏭"),
                            ] {
                                if self.hover_btn == id {
                                    let hb = SolidBrush::new(SuiteTheme::with_alpha(th.accent1, 64));
                                    g.fill_ellipse_i(&hb, br);
                                }
                                g.draw_string(sym, &f_sym, &wb, RectF::from_rect(br), &sf_c);
                            }
                        }
                    }
                    IslandPayload::Bluetooth { ref name, connected, battery } => {
                        let col = if connected { th.accent2 } else { th.text_sub };
                        let bb = SolidBrush::new(col);
                        g.draw_string(
                            "ᛒ",
                            &f_sym,
                            &bb,
                            RectF::new((card.x + self.s(10.0)) as f32, card.y as f32, self.s(22.0) as f32, card.height as f32),
                            &sf_c,
                        );
                        let status = match (connected, battery) {
                            (true, Some(p)) => format!("{} • ⚡ {}%", tr(lang, "Підключено", "Connected"), p),
                            (true, None) => tr(lang, "Підключено", "Connected").to_string(),
                            (false, _) => tr(lang, "Відключено", "Disconnected").to_string(),
                        };
                        let tx = card.x + self.s(34.0);
                        let tw = card.width - self.s(46.0);
                        g.draw_string(
                            name,
                            &f_pri,
                            &wb,
                            RectF::new(tx as f32, (card.y + self.s(5.0)) as f32, tw as f32, self.s(18.0) as f32),
                            &sf_l,
                        );
                        g.draw_string(
                            &status,
                            &f_sub,
                            &sub_b,
                            RectF::new(tx as f32, (card.y + self.s(21.0)) as f32, tw as f32, self.s(15.0) as f32),
                            &sf_l,
                        );
                    }
                }

                g.reset_clip();
                let rim = Pen::new(SuiteTheme::with_alpha(th.rim_top, 165), (1.15 * self.dpi).max(1.0));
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

    fn hit_btn(&self, pt: PointI) -> i32 {
        if !self.btn_prev.is_empty() && self.btn_prev.contains_pt(pt) {
            1
        } else if !self.btn_play.is_empty() && self.btn_play.contains_pt(pt) {
            2
        } else if !self.btn_next.is_empty() && self.btn_next.contains_pt(pt) {
            3
        } else {
            0
        }
    }
}

unsafe extern "system" fn island_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            if wparam.0 as i32 == HOTKEY_ID {
                with_app(|app| {
                    if app.visible {
                        app.hide_now();
                    } else if let Ok(mut g) = app.manual_trigger_flag.lock() {
                        *g = Some(Instant::now() - Duration::from_millis(250));
                    }
                });
            }
            return LRESULT(0);
        }
        WM_APP_ISLAND_EVENT => {
            with_app(|app| {
                let ev = app.pending_event.lock().ok().and_then(|mut g| g.take());
                if let Some(payload) = ev {
                    app.show_payload(payload);
                }
            });
            return LRESULT(0);
        }
        WM_APP_MANUAL_MEDIA_KEY => {
            with_app(|app| {
                if let Ok(mut g) = app.manual_trigger_flag.lock() {
                    *g = Some(Instant::now());
                }
            });
            return LRESULT(0);
        }
        WM_TIMER => {
            with_app(|app| match wparam.0 {
                TIMER_HIDE => {
                    if !app.hovered {
                        app.hide_now();
                    }
                }
                TIMER_ANIM => {
                    let target = if app.hovered { 1.0 } else { 0.0 };
                    let diff = target - app.anim_t;
                    if diff.abs() < 0.04 {
                        app.anim_t = target;
                        let _ = KillTimer(hwnd, TIMER_ANIM);
                    } else {
                        app.anim_t += diff * 0.28;
                    }
                    if app.visible {
                        app.render();
                    }
                }
                _ => {}
            });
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
                if !app.hovered {
                    app.hovered = true;
                    let _ = KillTimer(hwnd, TIMER_HIDE);
                    let _ = SetTimer(hwnd, TIMER_ANIM, 15, None);
                }
                let hb = app.hit_btn(pt);
                USE_HAND_ATOMIC.store(if hb != 0 { 1 } else { 0 }, Ordering::Relaxed);
                if hb != app.hover_btn {
                    app.hover_btn = hb;
                    app.render();
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            USE_HAND_ATOMIC.store(0, Ordering::Relaxed);
            with_app(|app| {
                app.tracking_mouse = false;
                app.hovered = false;
                app.hover_btn = 0;
                let _ = SetTimer(hwnd, TIMER_ANIM, 15, None);
                let _ = KillTimer(hwnd, TIMER_HIDE);
                let _ = SetTimer(hwnd, TIMER_HIDE, 1500, None);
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
            with_app(|app| {
                let hb = app.hit_btn(pt);
                match hb {
                    1 => {
                        if let Ok(mut g) = app.manual_trigger_flag.lock() {
                            *g = Some(Instant::now());
                        }
                        send_media_key(VK_MEDIA_PREV_TRACK);
                    }
                    2 => {
                        if let Ok(mut g) = app.manual_trigger_flag.lock() {
                            *g = Some(Instant::now());
                        }
                        send_media_key(VK_MEDIA_PLAY_PAUSE);
                    }
                    3 => {
                        if let Ok(mut g) = app.manual_trigger_flag.lock() {
                            *g = Some(Instant::now());
                        }
                        send_media_key(VK_MEDIA_NEXT_TRACK);
                    }
                    _ => {}
                }
            });
            return LRESULT(0);
        }
        WM_DPICHANGED | WM_DISPLAYCHANGE => {
            with_app(|app| {
                app.dpi = get_window_dpi_scale(hwnd);
                let mon = resolve_target_monitor(app.suite_cfg.target_monitor);
                app.mon_bounds = mon.bounds;
                if app.visible {
                    app.render();
                }
            });
            return LRESULT(0);
        }
        WM_DESTROY => {
            let _ = UnregisterHotKey(hwnd, HOTKEY_ID);
            with_app(|app| {
                if !app.kb_hook.is_invalid() {
                    let _ = UnhookWindowsHookEx(app.kb_hook);
                    app.kb_hook = HHOOK::default();
                }
            });
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {
            let rm = RELOAD_MSG_ATOMIC.load(Ordering::Relaxed);
            let srm = SUITE_RELOAD_MSG_ATOMIC.load(Ordering::Relaxed);
            let am = ACTION_MSG_ATOMIC.load(Ordering::Relaxed);
            let qm = QUIT_ALL_MSG_ATOMIC.load(Ordering::Relaxed);
            let mtm = MANUAL_TRACK_MSG_ATOMIC.load(Ordering::Relaxed);
            let thm = THEME_SYNC_MSG_ATOMIC.load(Ordering::Relaxed);

            if thm != 0 && msg == thm {
                with_app(|app| {
                    app.theme = load_active_theme();
                    if app.visible {
                        app.render();
                    }
                });
                return LRESULT(0);
            }
            if (rm != 0 && msg == rm) || (srm != 0 && msg == srm) {
                with_app(|app| {
                    app.suite_cfg = SuiteConfig::load();
                    app.theme = load_active_theme();
                    let _ = UnregisterHotKey(hwnd, HOTKEY_ID);
                    let hk = app.suite_cfg.hotkey_island;
                    if app.suite_cfg.enable_island && hk.vk != 0 {
                        let _ = RegisterHotKey(hwnd, HOTKEY_ID, HOT_KEY_MODIFIERS(hk.mods), hk.vk);
                    }
                    if !app.suite_cfg.enable_island {
                        app.hide_now();
                    }
                });
                return LRESULT(0);
            }
            if mtm != 0 && msg == mtm {
                with_app(|app| {
                    if let Ok(mut g) = app.manual_trigger_flag.lock() {
                        *g = Some(Instant::now());
                    }
                });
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
    let Some(_guard) = acquire_single_instance(MUTEX_ISLAND, MSG_ISLAND_TOGGLE) else {
        return;
    };

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    RELOAD_MSG_ATOMIC.store(register_window_message(MSG_ISLAND_RELOAD), Ordering::Relaxed);
    SUITE_RELOAD_MSG_ATOMIC.store(register_window_message(MSG_SUITE_CONFIG_RELOAD), Ordering::Relaxed);
    ACTION_MSG_ATOMIC.store(register_window_message(MSG_ISLAND_ACTION), Ordering::Relaxed);
    QUIT_ALL_MSG_ATOMIC.store(register_window_message(MSG_SUITE_QUIT_ALL), Ordering::Relaxed);
    MANUAL_TRACK_MSG_ATOMIC.store(register_window_message(MSG_ISLAND_MANUAL_TRACK), Ordering::Relaxed);
    THEME_SYNC_MSG_ATOMIC.store(register_window_message(MSG_THEME_SYNC), Ordering::Relaxed);

    let suite_cfg = SuiteConfig::load();
    let mon = resolve_target_monitor(suite_cfg.target_monitor);

    unsafe {
        let hinst = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
        let cls = to_wide("AetherIslandPillClass");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(island_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(cls.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let title = to_wide("Aether Island");
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            PCWSTR(cls.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            mon.bounds.x,
            mon.bounds.y,
            10,
            10,
            HWND::default(),
            None,
            hinst,
            None,
        )
        .unwrap_or_default();
        if hwnd.0.is_null() {
            return;
        }
        apply_window_blur(hwnd, false, false, 0);
        let _ = ShowWindow(hwnd, SW_HIDE);
        ISLAND_HWND_ATOMIC.store(hwnd.0 as isize, Ordering::Relaxed);

        let hk = suite_cfg.hotkey_island;
        if suite_cfg.enable_island && hk.vk != 0 {
            let _ = RegisterHotKey(hwnd, HOTKEY_ID, HOT_KEY_MODIFIERS(hk.mods), hk.vk);
        }

        let kb_hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_media_hook), hinst, 0)
            .unwrap_or_default();

        let pending_event: Arc<Mutex<Option<IslandPayload>>> = Arc::new(Mutex::new(None));
        let manual_trigger_flag: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));

        let ev_writer = Arc::clone(&pending_event);
        let manual_reader = Arc::clone(&manual_trigger_flag);
        let hwnd_val = hwnd.0 as isize;

        std::thread::spawn(move || {
            // Keep worker in implicit MTA (like widget/dashboard) so WinRT thumbnail async ops never STA-deadlock!
            let mut smtc = SmtcBridge::new(false);
            let init_snap = smtc.poll();
            let mut prev_track_key = init_snap.track_key;
            let mut waiting_thumb_ticks: u8 = 0;
            let mut prev_bt: HashMap<String, bool> = list_bluetooth_devices()
                .into_iter()
                .map(|d| (d.name, d.connected))
                .collect();
            let mut tick: u32 = 0;

            loop {
                std::thread::sleep(Duration::from_millis(240));
                tick = tick.wrapping_add(1);

                // 1. Manual trigger (hotkey / widget controls / media keys)
                let manual_ready = manual_reader
                    .lock()
                    .ok()
                    .and_then(|mut g| {
                        if let Some(ts) = *g {
                            if ts.elapsed() >= Duration::from_millis(200) {
                                *g = None;
                                return Some(true);
                            }
                        }
                        None
                    })
                    .unwrap_or(false);

                // 2. Poll SMTC on manual trigger OR every ~480ms to catch EVERY track change & late thumbnails
                if manual_ready || tick % 2 == 0 {
                    let snap = smtc.poll();
                    let changed = snap.has_session
                        && !snap.track_key.is_empty()
                        && snap.track_key != prev_track_key;
                    if snap.has_session && !snap.track_key.is_empty() {
                        prev_track_key = snap.track_key.clone();
                    }
                    let got_late_thumb =
                        waiting_thumb_ticks > 0 && snap.has_session && snap.thumb_bytes.is_some();
                    if waiting_thumb_ticks > 0 {
                        waiting_thumb_ticks -= 1;
                    }
                    if (changed || manual_ready || got_late_thumb) && snap.has_session {
                        if snap.thumb_bytes.is_none() {
                            waiting_thumb_ticks = 6;
                        } else {
                            waiting_thumb_ticks = 0;
                        }
                        if let Ok(mut w) = ev_writer.lock() {
                            *w = Some(IslandPayload::Track(snap));
                        }
                        let _ = PostMessageW(
                            HWND(hwnd_val as *mut c_void),
                            WM_APP_ISLAND_EVENT,
                            WPARAM(0),
                            LPARAM(0),
                        );
                        continue;
                    }
                }

                // 3. Bluetooth device connect / disconnect (~3.6s interval)
                if tick % 15 == 0 {
                    let devs = list_bluetooth_devices();
                    for d in &devs {
                        if let Some(&was_conn) = prev_bt.get(&d.name) {
                            if was_conn != d.connected {
                                if let Ok(mut w) = ev_writer.lock() {
                                    *w = Some(IslandPayload::Bluetooth {
                                        name: d.name.clone(),
                                        connected: d.connected,
                                        battery: d.battery_pct,
                                    });
                                }
                                let _ = PostMessageW(
                                    HWND(hwnd_val as *mut c_void),
                                    WM_APP_ISLAND_EVENT,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            }
                        } else if d.connected {
                            if let Ok(mut w) = ev_writer.lock() {
                                *w = Some(IslandPayload::Bluetooth {
                                    name: d.name.clone(),
                                    connected: true,
                                    battery: d.battery_pct,
                                });
                            }
                            let _ = PostMessageW(
                                HWND(hwnd_val as *mut c_void),
                                WM_APP_ISLAND_EVENT,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                    prev_bt = devs.into_iter().map(|d| (d.name, d.connected)).collect();
                }
            }
        });

        let app = IslandApp {
            hwnd,
            suite_cfg,
            theme: load_active_theme(),
            mon_bounds: mon.bounds,
            dpi: mon.dpi_scale,
            visible: false,
            hovered: false,
            tracking_mouse: false,
            payload: None,
            cover_bmp: None,
            last_cover_key: String::new(),
            last_media: MediaSnapshot::default_widget(),
            anim_t: 0.0,
            btn_prev: RectI::empty(),
            btn_play: RectI::empty(),
            btn_next: RectI::empty(),
            hover_btn: 0,
            back_buffer: None,
            backdrop: FrostedBackdrop::new(),
            pending_event,
            manual_trigger_flag,
            kb_hook,
        };

        APP.with(|c| *c.borrow_mut() = Some(app));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
