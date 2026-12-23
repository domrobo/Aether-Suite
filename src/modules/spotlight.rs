//! Aether Spotlight (`AetherSuite.exe --module spotlight`, hotkey `Alt + Space`).
//!
//! Raycast / Spotlight-style Liquid Glass command palette rendered with Direct2D + DirectWrite:
//! - Instant search across installed apps (Start Menu) and user files (Desktop, Downloads, Documents,
//!   Pictures, Videos) with optional Voidtools Everything SDK acceleration (`Everything64.dll`).
//! - Keyboard-first workflow: `↑`/`↓` navigate, `Enter` launch/open, `Tab` or `Ctrl+P` (or click
//!   `+ Pocket`) sends the selected file straight into **Aether Pocket** ready for drag-and-drop!

use std::cell::RefCell;
use std::sync::atomic::{AtomicU32, Ordering};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, SetFocus, TrackMouseEvent, UnregisterHotKey,
    HOT_KEY_MODIFIERS, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_P,
    VK_RETURN, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, LoadCursorW, PostQuitMessage,
    RegisterClassW, SetCursor, SetForegroundWindow, SetWindowPos, ShowWindow, TranslateMessage,
    HWND_TOPMOST, IDC_ARROW, IDC_HAND, MSG, SWP_SHOWWINDOW, SW_HIDE, SW_SHOW, WM_ACTIVATE,
    WM_CHAR, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_MOUSEMOVE, WM_SETCURSOR, WM_SYSCHAR, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

use crate::gdip::{Color, LayeredSurface, PointF, PointI, RectF, RectI};
use crate::i18n::tr;
use crate::render::{draw_on_surface, CanvasExt, TextAlign, TextStyle};
use crate::services::share_prep::enqueue_pocket_inbox;
use crate::services::spotlight_search::{LocalSearchIndex, SpotlightItem, SpotlightKind};
use crate::suite_ipc::{
    broadcast_msg, SuiteConfig, SuiteModule, ACT_MODULE_QUIT, ACT_POCKET_INGEST_INBOX,
    MSG_POCKET_ACTION, MSG_SPOTLIGHT_ACTION, MSG_SPOTLIGHT_RELOAD, MSG_SPOTLIGHT_TOGGLE,
    MSG_SUITE_CONFIG_RELOAD, MSG_SUITE_QUIT_ALL, MSG_THEME_SYNC, MUTEX_SPOTLIGHT,
};
use crate::theme::{load_active_theme, SuiteTheme};
use crate::win_utils::{
    acquire_single_instance, get_window_dpi_scale, register_window_message, resolve_target_monitor,
    scale, set_dpi_aware, shell_launch_item, to_wide, FrostedBackdrop,
};

const HOTKEY_ID: i32 = 9091;
const MOD_NOREPEAT: u32 = 0x4000;
const WA_INACTIVE: usize = 0;

static TOGGLE_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static RELOAD_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static SUITE_RELOAD_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static ACTION_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static QUIT_ALL_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static THEME_SYNC_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static USE_HAND_ATOMIC: AtomicU32 = AtomicU32::new(0);

struct SpotlightApp {
    hwnd: HWND,
    suite_cfg: SuiteConfig,
    theme: SuiteTheme,
    mon_bounds: RectI,
    work_area: RectI,
    dpi: f32,
    visible: bool,
    query: String,
    index: LocalSearchIndex,
    results: Vec<SpotlightItem>,
    selected: usize,
    hover_row: Option<usize>,
    hover_pocket: Option<usize>,
    r_rows: Vec<(RectI, RectI)>, // (row_rect, pocket_btn_rect)
    status_hint: String,
    tracking_mouse: bool,
    surface: Option<LayeredSurface>,
    backdrop: FrostedBackdrop,
}

thread_local! {
    static APP: RefCell<Option<SpotlightApp>> = const { RefCell::new(None) };
}

fn with_app<R>(f: impl FnOnce(&mut SpotlightApp) -> R) -> Option<R> {
    APP.with(|c| {
        if let Ok(mut b) = c.try_borrow_mut() {
            b.as_mut().map(f)
        } else {
            None
        }
    })
}

fn hide_spotlight_window(hwnd: HWND) {
    let should_hide = with_app(|app| app.prepare_hide()).unwrap_or(false);
    if should_hide {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

fn open_spotlight_window(hwnd: HWND) {
    let should_show = with_app(|app| app.prepare_open()).unwrap_or(false);
    if should_show {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(hwnd);
        }
    }
}

fn toggle_spotlight_window(hwnd: HWND) {
    let is_vis = with_app(|app| app.visible).unwrap_or(false);
    if is_vis {
        hide_spotlight_window(hwnd);
    } else {
        open_spotlight_window(hwnd);
    }
}

fn launch_spotlight_item(hwnd: HWND, idx: usize) {
    let target = with_app(|app| app.take_launch_target(idx)).flatten();
    if let Some(path) = target {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        shell_launch_item(&path, false);
    }
}

fn unpack_pt(lp: LPARAM) -> PointI {
    PointI::new(
        (lp.0 & 0xFFFF) as i16 as i32,
        ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
    )
}

impl SpotlightApp {
    fn s(&self, v: f32) -> i32 {
        scale(v, self.dpi)
    }

    /// Applies reloaded suite settings and returns `true` if the window should be hidden.
    fn apply_suite_settings(&mut self) -> bool {
        self.suite_cfg = SuiteConfig::load();
        self.theme = load_active_theme();
        unsafe {
            let _ = UnregisterHotKey(self.hwnd, HOTKEY_ID);
            let hk = self.suite_cfg.hotkey_spotlight;
            if self.suite_cfg.enable_spotlight && hk.vk != 0 {
                let _ = RegisterHotKey(
                    self.hwnd,
                    HOTKEY_ID,
                    HOT_KEY_MODIFIERS(hk.mods | MOD_NOREPEAT),
                    hk.vk,
                );
            }
        }
        let mon = resolve_target_monitor(self.suite_cfg.target_monitor);
        self.mon_bounds = mon.bounds;
        self.work_area = mon.work_area;
        self.dpi = mon.dpi_scale;
        if !self.suite_cfg.enable_spotlight {
            return self.prepare_hide();
        } else if self.visible {
            self.render();
        }
        false
    }

    fn refresh_results(&mut self) {
        self.results = self.index.search(&self.query, 7, true);
        if self.selected >= self.results.len() {
            self.selected = 0;
        }
    }

    fn prepare_open(&mut self) -> bool {
        if !self.suite_cfg.enable_spotlight {
            return false;
        }
        let mon = resolve_target_monitor(self.suite_cfg.target_monitor);
        self.mon_bounds = mon.bounds;
        self.work_area = mon.work_area;
        self.dpi = mon.dpi_scale;
        self.query.clear();
        self.status_hint.clear();
        self.selected = 0;
        self.hover_row = None;
        self.hover_pocket = None;
        self.index = LocalSearchIndex::build();
        self.refresh_results();
        if self.suite_cfg.acrylic_blur_enabled {
            self.backdrop.capture_monitor(self.mon_bounds);
        } else {
            self.backdrop.clear();
        }
        self.visible = true;
        self.render();
        true
    }

    fn prepare_hide(&mut self) -> bool {
        if !self.visible {
            return false;
        }
        self.visible = false;
        self.surface = None;
        self.backdrop.clear();
        true
    }

    fn take_launch_target(&mut self, idx: usize) -> Option<String> {
        let item = self.results.get(idx).cloned()?;
        let target = item.path.to_string_lossy().into_owned();
        let _ = self.prepare_hide();
        Some(target)
    }

    fn send_item_to_pocket(&mut self, idx: usize) {
        let Some(item) = self.results.get(idx).cloned() else {
            return;
        };
        let lang = self.suite_cfg.lang();
        if enqueue_pocket_inbox(&item.path) {
            if !SuiteModule::Pocket.is_running() {
                SuiteModule::Pocket.start();
                std::thread::spawn(|| {
                    std::thread::sleep(std::time::Duration::from_millis(320));
                    broadcast_msg(MSG_POCKET_ACTION, ACT_POCKET_INGEST_INBOX);
                });
            } else {
                broadcast_msg(MSG_POCKET_ACTION, ACT_POCKET_INGEST_INBOX);
            }
            self.status_hint = format!(
                "{} → Pocket",
                item.name
            );
            self.render();
        } else {
            self.status_hint = tr(lang, "Не вдалося додати у Pocket", "Failed to add to Pocket").to_string();
            self.render();
        }
    }

    fn render(&mut self) {
        if !self.visible || self.hwnd.0.is_null() {
            return;
        }
        let pad = self.s(18.0);
        let cw = self.s(620.0).min(self.work_area.width - self.s(40.0));
        let input_h = self.s(54.0);
        let row_h = self.s(44.0);
        let footer_h = self.s(28.0);
        let rows_count = self.results.len().min(7) as i32;
        let list_h = if rows_count == 0 {
            self.s(48.0)
        } else {
            rows_count * row_h + self.s(12.0)
        };
        let ch = input_h + list_h + footer_h;
        let win_w = cw + pad * 2;
        let win_h = ch + pad * 2;
        let left = self.work_area.left() + (self.work_area.width - win_w) / 2;
        let top = self.work_area.top() + (self.work_area.height / 5).max(self.s(40.0)) - pad;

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
        let card = RectI::new(pad, pad, cw, ch);
        let rad = self.s(18.0);
        let th = self.theme.clone();
        let lang = self.suite_cfg.lang();

        draw_on_surface(&surf, true, |c| {
            // Soft layered drop shadow
            for i in (1..=4).rev() {
                let sp = self.s(i as f32 * 3.0);
                let sr = RectI::new(
                    card.x - sp / 2,
                    card.y + self.s(i as f32 * 1.6),
                    card.width + sp,
                    card.height + sp / 2,
                );
                c.fill_round_rect_solid(sr, rad + sp / 2, Color::argb(26, 2, 4, 12));
            }

            c.push_clip_round_rect(RectF::from_rect(card), rad as f32);

            let mut drew_blur = false;
            if self.suite_cfg.acrylic_blur_enabled {
                let scr = RectI::new(left + pad, top + pad, cw, ch);
                let frost_alpha =
                    0.28 + (self.suite_cfg.acrylic_blur_opacity as f32 / 220.0) * 0.34;
                drew_blur = self.backdrop.draw_aligned_alpha_canvas(
                    c,
                    card,
                    scr,
                    self.suite_cfg.acrylic_blur_opacity,
                    frost_alpha,
                );
            }

            let bg_top = if drew_blur {
                SuiteTheme::with_alpha(th.bg_top, th.bg_top.a().min(165))
            } else {
                SuiteTheme::with_alpha(th.bg_top, 232)
            };
            let bg_bot = if drew_blur {
                SuiteTheme::with_alpha(th.bg_bot, th.bg_bot.a().min(182))
            } else {
                SuiteTheme::with_alpha(th.bg_bot, 244)
            };
            c.fill_linear_rect_i(
                card,
                PointF::new(card.x as f32, card.y as f32),
                PointF::new(card.right() as f32, card.bottom() as f32),
                bg_top,
                bg_bot,
            );

            // Search input row
            let st_ico = TextStyle::centered("Segoe UI Symbol", 13.0);
            let st_inp = TextStyle::single_line("Segoe UI Semibold", 12.5, TextAlign::Near);
            let st_row = TextStyle::single_line("Segoe UI Semibold", 9.4, TextAlign::Near);
            let st_sub = TextStyle::single_line("Segoe UI", 7.6, TextAlign::Near);
            let st_badge = TextStyle::centered("Segoe UI Semibold", 7.4);

            c.draw_text(
                "⌕",
                &st_ico,
                th.accent1,
                RectF::new(
                    (card.x + self.s(14.0)) as f32,
                    card.y as f32,
                    self.s(28.0) as f32,
                    input_h as f32,
                ),
            );

            let inp_rect = RectF::new(
                (card.x + self.s(46.0)) as f32,
                card.y as f32,
                (card.width - self.s(64.0)) as f32,
                input_h as f32,
            );
            if self.query.is_empty() {
                c.draw_text(
                    tr(
                        lang,
                        "Пошук програм і файлів... (Tab → в Pocket)",
                        "Search apps & files... (Tab → send to Pocket)",
                    ),
                    &st_inp,
                    Color::argb(135, 200, 212, 235),
                    inp_rect,
                );
            } else {
                let shown = format!("{}│", self.query);
                c.draw_text(&shown, &st_inp, Color::WHITE, inp_rect);
            }

            c.draw_line(
                (card.x + self.s(14.0)) as f32,
                (card.y + input_h) as f32,
                (card.right() - self.s(14.0)) as f32,
                (card.y + input_h) as f32,
                Color::argb(42, 255, 255, 255),
                1.0,
                false,
            );

            // Results list
            let list_top = card.y + input_h + self.s(6.0);
            if self.results.is_empty() {
                c.draw_text(
                    tr(lang, "Нічого не знайдено", "No matches found"),
                    &st_sub,
                    th.text_sub,
                    RectF::new(
                        (card.x + self.s(18.0)) as f32,
                        list_top as f32,
                        (card.width - self.s(36.0)) as f32,
                        self.s(36.0) as f32,
                    ),
                );
            } else {
                let pocket_w = self.s(76.0);
                let pocket_h = self.s(24.0);
                for (i, item) in self.results.iter().take(7).enumerate() {
                    let ry = list_top + (i as i32) * row_h;
                    let rr = RectI::new(
                        card.x + self.s(10.0),
                        ry,
                        card.width - self.s(20.0),
                        row_h - self.s(2.0),
                    );
                    let pr = RectI::new(
                        rr.right() - pocket_w - self.s(8.0),
                        rr.y + (rr.height - pocket_h) / 2,
                        pocket_w,
                        pocket_h,
                    );
                    self.r_rows.push((rr, pr));

                    let is_sel = self.selected == i;
                    let is_hov = self.hover_row == Some(i);
                    if is_sel {
                        c.fill_round_rect_solid(
                            rr,
                            self.s(10.0),
                            SuiteTheme::with_alpha(th.accent1, 78),
                        );
                        c.stroke_round_rect_solid(
                            rr,
                            self.s(10.0),
                            SuiteTheme::with_alpha(th.accent1, 165),
                            1.0,
                        );
                    } else if is_hov {
                        c.fill_round_rect_solid(rr, self.s(10.0), Color::argb(28, 255, 255, 255));
                    }

                    let (glyph, gcol) = match item.kind {
                        SpotlightKind::App => ("◆", th.accent1),
                        SpotlightKind::Folder => ("▤", Color::rgb(245, 190, 96)),
                        SpotlightKind::File => ("≡", Color::rgb(148, 206, 255)),
                    };
                    c.draw_text(
                        glyph,
                        &st_ico,
                        gcol,
                        RectF::new(
                            (rr.x + self.s(6.0)) as f32,
                            rr.y as f32,
                            self.s(26.0) as f32,
                            rr.height as f32,
                        ),
                    );

                    let tx = rr.x + self.s(36.0);
                    let tw = (pr.left() - tx - self.s(10.0)).max(self.s(80.0));
                    c.draw_text(
                        &item.name,
                        &st_row,
                        Color::WHITE,
                        RectF::new(
                            tx as f32,
                            (rr.y + self.s(4.0)) as f32,
                            tw as f32,
                            self.s(19.0) as f32,
                        ),
                    );
                    c.draw_text(
                        &item.subtitle,
                        &st_sub,
                        th.text_sub,
                        RectF::new(
                            tx as f32,
                            (rr.y + self.s(22.0)) as f32,
                            tw as f32,
                            self.s(15.0) as f32,
                        ),
                    );

                    // "+ Pocket" quick action pill
                    let hov_p = self.hover_pocket == Some(i);
                    c.fill_round_rect_solid(
                        pr,
                        self.s(8.0),
                        if hov_p {
                            SuiteTheme::with_alpha(th.accent2, 160)
                        } else if is_sel {
                            Color::argb(46, 255, 255, 255)
                        } else {
                            Color::argb(22, 255, 255, 255)
                        },
                    );
                    c.draw_text("+ Pocket", &st_badge, Color::WHITE, RectF::from_rect(pr));
                }
            }

            // Footer hints / status
            let fy = card.bottom() - footer_h;
            c.draw_line(
                (card.x + self.s(14.0)) as f32,
                fy as f32,
                (card.right() - self.s(14.0)) as f32,
                fy as f32,
                Color::argb(30, 255, 255, 255),
                1.0,
                false,
            );
            let footer_text = if !self.status_hint.is_empty() {
                self.status_hint.clone()
            } else {
                tr(
                    lang,
                    "Enter — відкрити  •  Tab / Ctrl+P — у Pocket  •  ↑↓ — вибір  •  Esc — закрити",
                    "Enter — Open  •  Tab / Ctrl+P — Send to Pocket  •  ↑↓ — Select  •  Esc — Close",
                )
                .to_string()
            };
            c.draw_text(
                &footer_text,
                &st_sub,
                if self.status_hint.is_empty() {
                    th.text_sub
                } else {
                    th.accent1
                },
                RectF::new(
                    (card.x + self.s(16.0)) as f32,
                    fy as f32,
                    (card.width - self.s(32.0)) as f32,
                    footer_h as f32,
                ),
            );

            c.pop_clip();
            c.stroke_round_rect_solid(
                card,
                rad,
                SuiteTheme::with_alpha(th.rim_top, 175),
                (1.25 * self.dpi).max(1.0),
            );
        });

        surf.present(self.hwnd, left, top, 255);
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                left,
                top,
                win_w,
                win_h,
                SWP_SHOWWINDOW,
            );
        }
        self.surface = Some(surf);
    }
}

unsafe extern "system" fn spotlight_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            if wparam.0 as i32 == HOTKEY_ID {
                toggle_spotlight_window(hwnd);
            }
            return LRESULT(0);
        }
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) == WA_INACTIVE {
                hide_spotlight_window(hwnd);
            }
            return LRESULT(0);
        }
        WM_SYSCHAR => {
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            if vk == VK_ESCAPE.0 {
                hide_spotlight_window(hwnd);
                return LRESULT(0);
            }
            if vk == VK_RETURN.0 {
                let sel = with_app(|app| if app.visible { Some(app.selected) } else { None })
                    .flatten();
                if let Some(idx) = sel {
                    launch_spotlight_item(hwnd, idx);
                }
                return LRESULT(0);
            }
            with_app(|app| {
                if !app.visible {
                    return;
                }
                if vk == VK_UP.0 {
                    if !app.results.is_empty() {
                        app.selected = if app.selected == 0 {
                            app.results.len() - 1
                        } else {
                            app.selected - 1
                        };
                        app.render();
                    }
                } else if vk == VK_DOWN.0 {
                    if !app.results.is_empty() {
                        app.selected = (app.selected + 1) % app.results.len();
                        app.render();
                    }
                } else if vk == VK_TAB.0
                    || (vk == VK_P.0
                        && (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0)
                {
                    let sel = app.selected;
                    app.send_item_to_pocket(sel);
                } else if vk == VK_BACK.0 {
                    if app.query.pop().is_some() {
                        app.status_hint.clear();
                        app.refresh_results();
                        app.render();
                    }
                }
            });
            return LRESULT(0);
        }
        WM_CHAR => {
            if let Some(ch) = char::from_u32(wparam.0 as u32) {
                if !ch.is_control() {
                    with_app(|app| {
                        if app.visible && app.query.chars().count() < 64 {
                            app.query.push(ch);
                            app.status_hint.clear();
                            app.refresh_results();
                            app.render();
                        }
                    });
                }
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let pt = unpack_pt(lparam);
            with_app(|app| {
                if !app.visible {
                    return;
                }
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
                let mut h_row = None;
                let mut h_poc = None;
                for (i, (rr, pr)) in app.r_rows.iter().enumerate() {
                    if pr.contains_pt(pt) {
                        h_row = Some(i);
                        h_poc = Some(i);
                        break;
                    }
                    if rr.contains_pt(pt) {
                        h_row = Some(i);
                        break;
                    }
                }
                USE_HAND_ATOMIC.store(if h_row.is_some() { 1 } else { 0 }, Ordering::Relaxed);
                if h_row != app.hover_row || h_poc != app.hover_pocket {
                    app.hover_row = h_row;
                    app.hover_pocket = h_poc;
                    app.render();
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            USE_HAND_ATOMIC.store(0, Ordering::Relaxed);
            with_app(|app| {
                app.tracking_mouse = false;
                if app.hover_row.is_some() || app.hover_pocket.is_some() {
                    app.hover_row = None;
                    app.hover_pocket = None;
                    if app.visible {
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
            enum ClickAct {
                None,
                Pocket(usize),
                Launch(usize),
            }
            let act = with_app(|app| {
                for (i, (rr, pr)) in app.r_rows.iter().enumerate() {
                    if pr.contains_pt(pt) {
                        return ClickAct::Pocket(i);
                    }
                    if rr.contains_pt(pt) {
                        return ClickAct::Launch(i);
                    }
                }
                ClickAct::None
            })
            .unwrap_or(ClickAct::None);
            match act {
                ClickAct::Pocket(i) => {
                    with_app(|app| app.send_item_to_pocket(i));
                }
                ClickAct::Launch(i) => {
                    launch_spotlight_item(hwnd, i);
                }
                ClickAct::None => {}
            }
            return LRESULT(0);
        }
        WM_DPICHANGED | WM_DISPLAYCHANGE => {
            with_app(|app| {
                app.dpi = get_window_dpi_scale(hwnd);
                let mon = resolve_target_monitor(app.suite_cfg.target_monitor);
                app.mon_bounds = mon.bounds;
                app.work_area = mon.work_area;
                if app.visible {
                    app.render();
                }
            });
            return LRESULT(0);
        }
        WM_DESTROY => {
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
                    if app.visible {
                        app.render();
                    }
                });
                return LRESULT(0);
            }
            if tm != 0 && msg == tm {
                toggle_spotlight_window(hwnd);
                return LRESULT(0);
            }
            if (rm != 0 && msg == rm) || (srm != 0 && msg == srm) {
                let should_hide = with_app(|app| app.apply_suite_settings()).unwrap_or(false);
                if should_hide {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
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
    let Some(_guard) = acquire_single_instance(MUTEX_SPOTLIGHT, MSG_SPOTLIGHT_TOGGLE) else {
        return;
    };

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    TOGGLE_MSG_ATOMIC.store(register_window_message(MSG_SPOTLIGHT_TOGGLE), Ordering::Relaxed);
    RELOAD_MSG_ATOMIC.store(register_window_message(MSG_SPOTLIGHT_RELOAD), Ordering::Relaxed);
    SUITE_RELOAD_MSG_ATOMIC.store(
        register_window_message(MSG_SUITE_CONFIG_RELOAD),
        Ordering::Relaxed,
    );
    ACTION_MSG_ATOMIC.store(register_window_message(MSG_SPOTLIGHT_ACTION), Ordering::Relaxed);
    QUIT_ALL_MSG_ATOMIC.store(register_window_message(MSG_SUITE_QUIT_ALL), Ordering::Relaxed);
    THEME_SYNC_MSG_ATOMIC.store(register_window_message(MSG_THEME_SYNC), Ordering::Relaxed);

    let suite_cfg = SuiteConfig::load();
    let mon = resolve_target_monitor(suite_cfg.target_monitor);

    unsafe {
        let hinst = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
        let cls = to_wide("AetherSpotlightPaletteClass");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(spotlight_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(cls.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let title = to_wide("Aether Spotlight");
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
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
            return;
        }
        let _ = ShowWindow(hwnd, SW_HIDE);

        let hk = suite_cfg.hotkey_spotlight;
        if suite_cfg.enable_spotlight && hk.vk != 0 {
            let _ = RegisterHotKey(
                hwnd,
                HOTKEY_ID,
                HOT_KEY_MODIFIERS(hk.mods | MOD_NOREPEAT),
                hk.vk,
            );
        }

        let app = SpotlightApp {
            hwnd,
            suite_cfg,
            theme: load_active_theme(),
            mon_bounds: mon.bounds,
            work_area: mon.work_area,
            dpi: mon.dpi_scale,
            visible: false,
            query: String::new(),
            index: LocalSearchIndex::from_entries(Vec::new()),
            results: Vec::new(),
            selected: 0,
            hover_row: None,
            hover_pocket: None,
            r_rows: Vec::with_capacity(8),
            status_hint: String::new(),
            tracking_mouse: false,
            surface: None,
            backdrop: FrostedBackdrop::new(),
        };

        APP.with(|c| *c.borrow_mut() = Some(app));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
