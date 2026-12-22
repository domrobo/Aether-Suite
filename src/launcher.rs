//! Aether Suite Launcher & Settings Hub (`AetherSuite.exe`).
//! Unified Liquid Glass / Aether Eclipse control hub for starting, stopping, and configuring
//! Desktop 2.0, Aether Media Widget, and Aether Control Center in real time.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, UnregisterHotKey,
    MOD_ALT, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, KillTimer, LoadCursorW,
    PostQuitMessage, RegisterClassW, SetCursor, SetForegroundWindow, SetTimer, SetWindowPos,
    ShowWindow, TranslateMessage, HICON, HWND_NOTOPMOST, HWND_TOP, IDC_ARROW, IDC_HAND, MSG,
    SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_SHOW, WM_APP,
    WM_DESTROY, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONUP,
    WM_SETCURSOR, WM_TIMER, WNDCLASSW, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_POPUP,
};

use crate::gdip::{
    set_layered_bitmap, Bitmap, Color, Font, Graphics, GraphicsPath, LinearGradientBrush,
    PathGradientBrush, Pen, PointF, PointI, RectF, RectI, SolidBrush, StringFormat,
    COMBINE_MODE_REPLACE, STRING_ALIGN_CENTER, STRING_ALIGN_FAR, STRING_ALIGN_NEAR,
};
use crate::suite_ipc::{
    apply_vscode_preset, broadcast_msg, create_desktop_shortcut, find_repo_asset_dir,
    is_suite_autostart_enabled, set_suite_autostart_enabled, stop_all_modules,
    sync_modules_with_config, DashboardConfig, SuiteConfig, SuiteModule, VeilConfig, WidgetConfig,
    ACT_D2_RESTORE_BASELINE, ACT_D2_RESYNC, ACT_D2_SAVE_BASELINE, ACT_WIDGET_RESET_POS,
    MSG_DASHBOARD_RELOAD, MSG_DESKTOP2_ACTION, MSG_DESKTOP2_RELOAD, MSG_LAUNCHER_SHOW,
    MSG_SUITE_QUIT_ALL, MSG_WIDGET_ACTION, MSG_WIDGET_RELOAD, MSG_WIDGET_TOGGLE, MUTEX_LAUNCHER,
};
use crate::tray::{show_tray_popup_menu, TrayIcon, TrayMenuEntry};
use crate::win_utils::{
    acquire_single_instance, cursor_pos, get_system_dpi_scale, primary_working_area,
    register_window_message, scale, set_dpi_aware, shell_open_uri, to_wide,
    toggle_classic_desktop_icons,
};

const HOTKEY_LAUNCHER_ID: i32 = 9090;
const VK_A: u32 = 0x41;

const TIMER_STATUS_POLL: usize = 1;
const TIMER_TOAST_CLEAR: usize = 2;
const WM_APP_TRAY: u32 = WM_APP + 40;

static SHOW_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static QUIT_ALL_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static USE_HAND_ATOMIC: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, PartialEq, Eq)]
enum HitId {
    WinMinimize,
    WinCloseToTray,
    NavTab(usize),
    StartAllModules,
    StopAllModules,
    QuitEntireSuite,

    // Tab 0: Modules & System
    ToggleModule(usize), // 0=Desktop2, 1=Widget, 2=Dashboard
    TriggerModule(usize),
    ToggleAutostart,
    ToggleLauncherHotkey,
    CreateDesktopShortcut,
    ToggleWindowsIcons,

    // Tab 1: Desktop 2.0
    D2Slider,
    D2GridMode(bool),
    D2Swatch(i32),
    D2ToggleTopBar,
    D2ToggleSingleClick,
    D2RestoreBaseline,
    D2SaveBaseline,
    D2ResyncExplorer,

    // Tab 2: Media Widget
    WidSlider,
    WidToggleCompact,
    WidToggleAlwaysOnTop,
    WidResetPos,
    WidToggleShow,

    // Tab 3: Control Center & Themes
    DashSelectTheme(usize),
    ApplyVsCode(&'static str),
    OpenWallpaperFolder,
}

#[derive(Clone, Copy)]
struct HitZone {
    id: HitId,
    rect: RectI,
}

#[derive(Clone, Copy)]
enum DragSlider {
    None,
    D2Backdrop(RectI),
    WidgetDensity(RectI),
}

struct LauncherApp {
    hwnd: HWND,
    dpi: f32,
    pad: i32,
    card_w: i32,
    card_h: i32,
    width: i32,
    height: i32,
    left: i32,
    top: i32,
    is_visible: bool,

    active_tab: usize,
    suite_cfg: SuiteConfig,
    veil_cfg: VeilConfig,
    widget_cfg: WidgetConfig,
    dash_cfg: DashboardConfig,

    mod_alive: [bool; 3],
    autostart_on: bool,

    hit_zones: Vec<HitZone>,
    hover_hit: Option<HitId>,
    drag_slider: DragSlider,

    dragging_win: bool,
    drag_start_cursor: PointI,
    drag_orig_pos: PointI,
    tracking_mouse: bool,

    toast: String,
    toast_is_err: bool,

    back_buffer: Option<Bitmap>,
    _tray: Option<TrayIcon>,
}

thread_local! {
    static APP: RefCell<Option<LauncherApp>> = const { RefCell::new(None) };
}

fn with_app<R>(f: impl FnOnce(&mut LauncherApp) -> R) -> Option<R> {
    APP.with(|cell| {
        if let Ok(mut b) = cell.try_borrow_mut() {
            b.as_mut().map(f)
        } else {
            None
        }
    })
}

fn build_suite_tray_icon() -> Option<HICON> {
    let bmp = Bitmap::new_argb(32, 32)?;
    let g = Graphics::from_bitmap(&bmp)?;
    g.clear_transparent_and_setup();

    let bg = LinearGradientBrush::new_i(
        PointI::new(0, 0),
        PointI::new(32, 32),
        Color::rgb(24, 18, 42),
        Color::rgb(12, 10, 22),
    );
    g.fill_ellipse_i(&bg, RectI::new(1, 1, 30, 30));

    let rim = LinearGradientBrush::new_i(
        PointI::new(2, 2),
        PointI::new(30, 30),
        Color::rgb(245, 169, 66),
        Color::rgb(168, 130, 255),
    );
    let pen = Pen::from_brush(&rim, 2.3);
    g.draw_ellipse_i(&pen, RectI::new(3, 3, 26, 26));

    // Aether diamond star in center
    let star = SolidBrush::new(Color::rgb(255, 215, 130));
    let pts = [
        PointF::new(16.0, 8.0),
        PointF::new(19.2, 13.8),
        PointF::new(24.0, 16.0),
        PointF::new(19.2, 18.2),
        PointF::new(16.0, 24.0),
        PointF::new(12.8, 18.2),
        PointF::new(8.0, 16.0),
        PointF::new(12.8, 13.8),
    ];
    g.fill_polygon(&star, &pts);
    bmp.to_hicon()
}

impl LauncherApp {
    fn s(&self, v: f32) -> i32 {
        scale(v, self.dpi)
    }

    fn refresh_live_states(&mut self) -> bool {
        let next = [
            SuiteModule::Desktop2.is_running(),
            SuiteModule::Widget.is_running(),
            SuiteModule::Dashboard.is_running(),
        ];
        let auto = is_suite_autostart_enabled();
        let changed = next != self.mod_alive || auto != self.autostart_on;
        self.mod_alive = next;
        self.autostart_on = auto;
        changed
    }

    fn reload_sub_configs(&mut self) {
        self.veil_cfg = VeilConfig::load();
        self.widget_cfg = WidgetConfig::load();
        self.dash_cfg = DashboardConfig::load();
        let _ = self.refresh_live_states();
    }

    fn show_toast(&mut self, msg: impl Into<String>, is_err: bool) {
        self.toast = msg.into();
        self.toast_is_err = is_err;
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_TOAST_CLEAR);
            let _ = SetTimer(self.hwnd, TIMER_TOAST_CLEAR, 2600, None);
        }
        if self.is_visible {
            self.render();
        }
    }

    fn apply_hotkey_registration(&self) {
        unsafe {
            let _ = UnregisterHotKey(self.hwnd, HOTKEY_LAUNCHER_ID);
            if self.suite_cfg.launcher_hotkey_alt_a {
                let _ = RegisterHotKey(self.hwnd, HOTKEY_LAUNCHER_ID, MOD_ALT, VK_A);
            }
        }
    }

    fn show_window(&mut self) {
        self.reload_sub_configs();
        self.is_visible = true;
        self.render();
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOP,
                self.left,
                self.top,
                self.width,
                self.height,
                SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(self.hwnd);
        }
    }

    fn hide_to_tray(&mut self) {
        if !self.is_visible {
            return;
        }
        self.is_visible = false;
        self.hover_hit = None;
        self.drag_slider = DragSlider::None;
        self.dragging_win = false;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.back_buffer = None;
    }

    fn toggle_window(&mut self) {
        if self.is_visible {
            self.hide_to_tray();
        } else {
            self.show_window();
        }
    }

    // --- Rendering ---

    fn render(&mut self) {
        if !self.is_visible || self.hwnd.0.is_null() {
            return;
        }
        let need_new = match &self.back_buffer {
            Some(b) => b.width() != self.width || b.height() != self.height,
            None => true,
        };
        if need_new {
            self.back_buffer = Bitmap::new(self.width, self.height);
        }
        let Some(bmp) = self.back_buffer.take() else {
            return;
        };

        self.hit_zones.clear();

        if let Some(g) = Graphics::from_bitmap(&bmp) {
            g.clear_transparent_and_setup();

            let card = RectI::new(self.pad, self.pad, self.card_w, self.card_h);
            let rad = self.s(22.0);

            // Multi-layer soft ambient shadow
            for i in (1..=5).rev() {
                let sp = self.s(i as f32 * 2.8);
                let sr = RectI::new(
                    card.x - sp / 2,
                    card.y + self.s(i as f32 * 1.4),
                    card.width + sp,
                    card.height + sp / 2,
                );
                if let Some(p) = GraphicsPath::round_rect(sr, rad + sp / 2) {
                    let sb = SolidBrush::new(Color::argb(20, 3, 2, 10));
                    g.fill_path(&sb, &p);
                }
            }

            if let Some(card_path) = GraphicsPath::round_rect(card, rad) {
                g.set_clip_path(&card_path, COMBINE_MODE_REPLACE);

                // Deep Aether Eclipse glass shell
                let bg = LinearGradientBrush::new_i(
                    PointI::new(card.x, card.y),
                    PointI::new(card.right(), card.bottom()),
                    Color::argb(246, 18, 15, 30),
                    Color::argb(250, 10, 9, 18),
                );
                g.fill_rect_i(&bg, card);

                // Top-left warm amber & top-right violet ambient glow
                if let Some(gp1) = GraphicsPath::ellipse(
                    card.x - self.s(80.0),
                    card.y - self.s(90.0),
                    self.s(360.0),
                    self.s(240.0),
                ) {
                    if let Some(pgb) = PathGradientBrush::from_path(
                        &gp1,
                        Color::argb(32, 245, 169, 66),
                        Color::argb(0, 245, 169, 66),
                    ) {
                        g.fill_path(&pgb, &gp1);
                    }
                }
                if let Some(gp2) = GraphicsPath::ellipse(
                    card.right() - self.s(280.0),
                    card.y - self.s(60.0),
                    self.s(360.0),
                    self.s(260.0),
                ) {
                    if let Some(pgb) = PathGradientBrush::from_path(
                        &gp2,
                        Color::argb(28, 148, 118, 248),
                        Color::argb(0, 148, 118, 248),
                    ) {
                        g.fill_path(&pgb, &gp2);
                    }
                }

                let header_h = self.s(58.0);
                let sidebar_w = self.s(208.0);

                // Left sidebar subtle dark tint
                let sb_rect =
                    RectI::new(card.x, card.y + header_h, sidebar_w, card.height - header_h);
                let sb_bg = SolidBrush::new(Color::argb(95, 6, 5, 12));
                g.fill_rect_i(&sb_bg, sb_rect);

                // Hairline dividers
                let div_pen = Pen::new(Color::argb(30, 210, 195, 255), 1.0);
                g.draw_line(
                    &div_pen,
                    card.x as f32,
                    (card.y + header_h) as f32,
                    card.right() as f32,
                    (card.y + header_h) as f32,
                );
                g.draw_line(
                    &div_pen,
                    (card.x + sidebar_w) as f32,
                    (card.y + header_h) as f32,
                    (card.x + sidebar_w) as f32,
                    card.bottom() as f32,
                );

                // 1. Header
                self.draw_header(&g, RectI::new(card.x, card.y, card.width, header_h));

                // 2. Sidebar
                self.draw_sidebar(&g, sb_rect);

                // 3. Active Tab Content
                let content_r = RectI::new(
                    card.x + sidebar_w + self.s(22.0),
                    card.y + header_h + self.s(18.0),
                    card.width - sidebar_w - self.s(44.0),
                    card.height - header_h - self.s(36.0),
                );
                match self.active_tab {
                    0 => self.draw_tab_modules(&g, content_r),
                    1 => self.draw_tab_desktop2(&g, content_r),
                    2 => self.draw_tab_widget(&g, content_r),
                    _ => self.draw_tab_dashboard(&g, content_r),
                }

                // Toast feedback banner at bottom of content area
                if !self.toast.is_empty() {
                    let f_toast = Font::new("Segoe UI Semibold", 8.6);
                    let sf_c =
                        StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, true);
                    let tr = RectI::new(
                        content_r.x + self.s(24.0),
                        card.bottom() - self.s(44.0),
                        content_r.width - self.s(48.0),
                        self.s(30.0),
                    );
                    if let Some(tp) = GraphicsPath::round_rect(tr, self.s(15.0)) {
                        let bg_col = if self.toast_is_err {
                            Color::argb(235, 68, 18, 28)
                        } else {
                            Color::argb(235, 22, 34, 30)
                        };
                        let rim_col = if self.toast_is_err {
                            Color::argb(190, 248, 113, 113)
                        } else {
                            Color::argb(190, 110, 231, 183)
                        };
                        let tb = SolidBrush::new(bg_col);
                        let tpen = Pen::new(rim_col, 1.2);
                        g.fill_path(&tb, &tp);
                        g.draw_path(&tpen, &tp);
                    }
                    let txt_b = SolidBrush::new(Color::WHITE);
                    g.draw_string(&self.toast, &f_toast, &txt_b, RectF::from_rect(tr), &sf_c);
                }

                g.reset_clip();

                // Outer specular glass border
                let rim = LinearGradientBrush::new_i(
                    PointI::new(card.x, card.y),
                    PointI::new(card.right(), card.bottom()),
                    Color::argb(175, 245, 185, 95),
                    Color::argb(135, 165, 138, 248),
                );
                rim.set_blend(
                    &[
                        Color::argb(185, 245, 185, 95),
                        Color::argb(58, 210, 195, 255),
                        Color::argb(52, 180, 155, 245),
                        Color::argb(145, 168, 140, 250),
                    ],
                    &[0.0, 0.35, 0.65, 1.0],
                );
                let border_pen = Pen::from_brush(&rim, (1.3 * self.dpi).max(1.0));
                g.draw_path(&border_pen, &card_path);
            }
        }

        set_layered_bitmap(self.hwnd, &bmp, self.left, self.top);
        self.back_buffer = Some(bmp);
    }

    fn draw_header(&mut self, g: &Graphics, r: RectI) {
        // Emblem circle + diamond star
        let orb_sz = self.s(30.0);
        let orb = RectI::new(
            r.x + self.s(18.0),
            r.y + (r.height - orb_sz) / 2,
            orb_sz,
            orb_sz,
        );
        let orb_bg = LinearGradientBrush::new_i(
            PointI::new(orb.x, orb.y),
            PointI::new(orb.right(), orb.bottom()),
            Color::argb(95, 245, 169, 66),
            Color::argb(70, 168, 130, 250),
        );
        let orb_pen = Pen::new(Color::argb(200, 245, 185, 92), 1.3);
        g.fill_ellipse_i(&orb_bg, orb);
        g.draw_ellipse_i(&orb_pen, orb);

        let cx = (orb.x + orb.width / 2) as f32;
        let cy = (orb.y + orb.height / 2) as f32;
        let rs = self.s(8.0) as f32;
        let ri = self.s(2.8) as f32;
        let star_b = SolidBrush::new(Color::rgb(255, 226, 160));
        g.fill_polygon(
            &star_b,
            &[
                PointF::new(cx, cy - rs),
                PointF::new(cx + ri, cy - ri),
                PointF::new(cx + rs, cy),
                PointF::new(cx + ri, cy + ri),
                PointF::new(cx, cy + rs),
                PointF::new(cx - ri, cy + ri),
                PointF::new(cx - rs, cy),
                PointF::new(cx - ri, cy - ri),
            ],
        );

        let f_title = Font::new("Segoe UI Semibold", 11.5);
        let f_badge = Font::new("Segoe UI Semibold", 7.6);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, false);
        let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);

        let tb = SolidBrush::new(Color::rgb(248, 245, 255));
        g.draw_string(
            "Aether Suite",
            &f_title,
            &tb,
            RectF::new(
                (orb.right() + self.s(11.0)) as f32,
                r.y as f32,
                self.s(120.0) as f32,
                r.height as f32,
            ),
            &sf_l,
        );

        // Native Rust pill badge
        let badge_r = RectI::new(
            orb.right() + self.s(124.0),
            r.y + (r.height - self.s(21.0)) / 2,
            self.s(98.0),
            self.s(21.0),
        );
        if let Some(bp) = GraphicsPath::round_rect(badge_r, self.s(10.0)) {
            let bb = SolidBrush::new(Color::argb(34, 245, 169, 66));
            let bpen = Pen::new(Color::argb(95, 245, 169, 66), 1.0);
            let bt = SolidBrush::new(Color::rgb(248, 194, 104));
            g.fill_path(&bb, &bp);
            g.draw_path(&bpen, &bp);
            g.draw_string(
                "RUST EDITION",
                &f_badge,
                &bt,
                RectF::from_rect(badge_r),
                &sf_c,
            );
        }

        // Running count pill
        let active_cnt = self.mod_alive.iter().filter(|&&x| x).count();
        let st_r = RectI::new(
            badge_r.right() + self.s(10.0),
            badge_r.y,
            self.s(138.0),
            badge_r.height,
        );
        if let Some(sp) = GraphicsPath::round_rect(st_r, self.s(10.0)) {
            let on = active_cnt > 0;
            let sb = SolidBrush::new(if on {
                Color::argb(30, 52, 211, 153)
            } else {
                Color::argb(26, 200, 195, 225)
            });
            let st_txt = SolidBrush::new(if on {
                Color::rgb(110, 231, 183)
            } else {
                Color::rgb(168, 162, 192)
            });
            g.fill_path(&sb, &sp);
            g.draw_string(
                &format!("● Активно: {} з 3", active_cnt),
                &f_badge,
                &st_txt,
                RectF::from_rect(st_r),
                &sf_c,
            );
        }

        // Window buttons (Minimize to tray & Close to tray)
        let btn_sz = self.s(30.0);
        let by = r.y + (r.height - btn_sz) / 2;
        let r_close = RectI::new(r.right() - self.s(16.0) - btn_sz, by, btn_sz, btn_sz);
        let r_min = RectI::new(r_close.x - self.s(6.0) - btn_sz, by, btn_sz, btn_sz);

        self.hit_zones.push(HitZone {
            id: HitId::WinMinimize,
            rect: r_min,
        });
        self.hit_zones.push(HitZone {
            id: HitId::WinCloseToTray,
            rect: r_close,
        });

        if self.hover_hit == Some(HitId::WinMinimize) {
            let hb = SolidBrush::new(Color::argb(36, 255, 255, 255));
            g.fill_ellipse_i(&hb, r_min);
        }
        let mp = Pen::new(Color::rgb(210, 205, 230), 1.6);
        g.draw_line(
            &mp,
            (r_min.x + self.s(9.0)) as f32,
            (r_min.y + btn_sz / 2) as f32,
            (r_min.right() - self.s(9.0)) as f32,
            (r_min.y + btn_sz / 2) as f32,
        );

        let hov_close = self.hover_hit == Some(HitId::WinCloseToTray);
        if hov_close {
            let hb = SolidBrush::new(Color::argb(180, 225, 48, 76));
            g.fill_ellipse_i(&hb, r_close);
        }
        let cp = Pen::new(
            if hov_close {
                Color::WHITE
            } else {
                Color::rgb(210, 205, 230)
            },
            1.6,
        );
        let pad_x = self.s(10.0) as f32;
        g.draw_line(
            &cp,
            r_close.x as f32 + pad_x,
            r_close.y as f32 + pad_x,
            r_close.right() as f32 - pad_x,
            r_close.bottom() as f32 - pad_x,
        );
        g.draw_line(
            &cp,
            r_close.right() as f32 - pad_x,
            r_close.y as f32 + pad_x,
            r_close.x as f32 + pad_x,
            r_close.bottom() as f32 - pad_x,
        );
    }

    fn draw_sidebar(&mut self, g: &Graphics, r: RectI) {
        const TABS: [(&str, &str); 4] = [
            ("⚡", "Лаунчер і Модулі"),
            ("⊞", "Desktop 2.0"),
            ("♫", "Медіа Віджет"),
            ("◈", "Control Center"),
        ];

        let f_tab = Font::new("Segoe UI Semibold", 9.2);
        let f_glyph = Font::new("Segoe UI Symbol", 10.2);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, false);
        let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);

        let pad_x = self.s(12.0);
        let mut y = r.y + self.s(16.0);
        let item_h = self.s(40.0);

        for (i, &(glyph, label)) in TABS.iter().enumerate() {
            let tr = RectI::new(r.x + pad_x, y, r.width - pad_x * 2, item_h);
            self.hit_zones.push(HitZone {
                id: HitId::NavTab(i),
                rect: tr,
            });
            let active = self.active_tab == i;
            let hov = self.hover_hit == Some(HitId::NavTab(i));

            if active {
                if let Some(p) = GraphicsPath::round_rect(tr, self.s(10.0)) {
                    let bg = LinearGradientBrush::new_i(
                        PointI::new(tr.x, tr.y),
                        PointI::new(tr.right(), tr.bottom()),
                        Color::argb(56, 245, 169, 66),
                        Color::argb(38, 168, 130, 250),
                    );
                    let pen = Pen::new(Color::argb(120, 245, 178, 82), 1.0);
                    g.fill_path(&bg, &p);
                    g.draw_path(&pen, &p);
                }
                let bar = SolidBrush::new(Color::rgb(245, 175, 76));
                g.fill_rect_i(
                    &bar,
                    RectI::new(tr.x, tr.y + self.s(10.0), self.s(3.0), tr.height - self.s(20.0)),
                );
            } else if hov {
                if let Some(p) = GraphicsPath::round_rect(tr, self.s(10.0)) {
                    let hb = SolidBrush::new(Color::argb(22, 255, 255, 255));
                    g.fill_path(&hb, &p);
                }
            }

            let gc = SolidBrush::new(if active {
                Color::rgb(248, 184, 86)
            } else {
                Color::rgb(168, 158, 205)
            });
            let tc = SolidBrush::new(if active {
                Color::WHITE
            } else {
                Color::rgb(198, 192, 224)
            });

            g.draw_string(
                glyph,
                &f_glyph,
                &gc,
                RectF::new(
                    (tr.x + self.s(8.0)) as f32,
                    tr.y as f32,
                    self.s(26.0) as f32,
                    tr.height as f32,
                ),
                &sf_c,
            );
            g.draw_string(
                label,
                &f_tab,
                &tc,
                RectF::new(
                    (tr.x + self.s(36.0)) as f32,
                    tr.y as f32,
                    (tr.width - self.s(42.0)) as f32,
                    tr.height as f32,
                ),
                &sf_l,
            );

            y += item_h + self.s(6.0);
        }

        // Bottom Master Suite Controls
        let btn_h = self.s(34.0);
        let r_quit = RectI::new(
            r.x + pad_x,
            r.bottom() - self.s(14.0) - btn_h,
            r.width - pad_x * 2,
            btn_h,
        );
        let r_stop = RectI::new(
            r.x + pad_x,
            r_quit.y - self.s(7.0) - btn_h,
            r.width - pad_x * 2,
            btn_h,
        );
        let r_start = RectI::new(
            r.x + pad_x,
            r_stop.y - self.s(7.0) - btn_h,
            r.width - pad_x * 2,
            btn_h,
        );

        self.draw_pill_button(
            g,
            r_start,
            HitId::StartAllModules,
            "▶  Запустити всі",
            true,
            false,
        );
        self.draw_pill_button(
            g,
            r_stop,
            HitId::StopAllModules,
            "■  Зупинити модулі",
            false,
            false,
        );
        self.draw_pill_button(
            g,
            r_quit,
            HitId::QuitEntireSuite,
            "✕  Вийти зі Suite",
            false,
            true,
        );
    }

    // --- Tab 0: Modules & System Integration ---

    fn draw_tab_modules(&mut self, g: &Graphics, r: RectI) {
        self.draw_section_heading(
            g,
            r.x,
            r.y,
            "Керування модулями Aether Suite",
            "Вмикай потрібні віджети або відкривай їх у 1 клік. При закритті вікна лаунчер згортається в трей.",
        );

        let cards: [(&str, &str, &str, bool); 3] = [
            (
                "Desktop 2.0 — Прозора шторка столу",
                "Alt + ~  •  Верхній край екрана",
                "Відкрити",
                self.suite_cfg.enable_desktop2,
            ),
            (
                "Aether Media Widget — Музичний плеєр",
                "Alt + M  •  Spotify / YouTube / Браузери",
                "Показати",
                self.suite_cfg.enable_widget,
            ),
            (
                "Aether Control Center — Панель керування",
                "Alt + S  •  Правий верхній кут",
                "Відкрити",
                self.suite_cfg.enable_dashboard,
            ),
        ];

        let mut y = r.y + self.s(50.0);
        let card_h = self.s(74.0);
        let f_name = Font::new("Segoe UI Semibold", 9.6);
        let f_sub = Font::new("Segoe UI", 8.0);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);

        for (i, &(title, sub, btn_lbl, enabled)) in cards.iter().enumerate() {
            let cr = RectI::new(r.x, y, r.width, card_h);
            self.draw_glass_card(g, cr, self.s(13.0));

            let alive = self.mod_alive[i];
            let dot_sz = self.s(9.0);
            let dot_r = RectI::new(
                cr.x + self.s(16.0),
                cr.y + self.s(18.0),
                dot_sz,
                dot_sz,
            );
            let dot_b = SolidBrush::new(if alive {
                Color::rgb(52, 211, 153)
            } else {
                Color::argb(90, 180, 175, 205)
            });
            g.fill_ellipse_i(&dot_b, dot_r);

            let tb = SolidBrush::new(Color::WHITE);
            g.draw_string(
                title,
                &f_name,
                &tb,
                RectF::new(
                    (cr.x + self.s(32.0)) as f32,
                    (cr.y + self.s(10.0)) as f32,
                    (cr.width - self.s(185.0)) as f32,
                    self.s(24.0) as f32,
                ),
                &sf_l,
            );

            let status_txt = if alive { "Активний" } else { "Зупинено" };
            let sb = SolidBrush::new(Color::rgb(168, 162, 198));
            g.draw_string(
                &format!("{}  •  {}", status_txt, sub),
                &f_sub,
                &sb,
                RectF::new(
                    (cr.x + self.s(32.0)) as f32,
                    (cr.y + self.s(36.0)) as f32,
                    (cr.width - self.s(185.0)) as f32,
                    self.s(22.0) as f32,
                ),
                &sf_l,
            );

            // Quick open button
            let trig_r = RectI::new(
                cr.right() - self.s(146.0),
                cr.y + (cr.height - self.s(30.0)) / 2,
                self.s(80.0),
                self.s(30.0),
            );
            self.draw_pill_button(g, trig_r, HitId::TriggerModule(i), btn_lbl, false, false);

            // Enable/Disable switch
            let sw_r = RectI::new(
                cr.right() - self.s(52.0),
                cr.y + (cr.height - self.s(20.0)) / 2,
                self.s(38.0),
                self.s(20.0),
            );
            self.draw_switch(g, sw_r, HitId::ToggleModule(i), enabled && alive);

            y += card_h + self.s(10.0);
        }

        // System integration card
        y += self.s(4.0);
        let sys_r = RectI::new(r.x, y, r.width, self.s(134.0));
        self.draw_glass_card(g, sys_r, self.s(13.0));

        self.draw_toggle_row(
            g,
            RectI::new(
                sys_r.x + self.s(14.0),
                sys_r.y + self.s(8.0),
                sys_r.width - self.s(28.0),
                self.s(36.0),
            ),
            "⚡  Автозапуск Aether Suite разом із Windows (тихий старт у треї)",
            self.autostart_on,
            HitId::ToggleAutostart,
        );
        self.draw_toggle_row(
            g,
            RectI::new(
                sys_r.x + self.s(14.0),
                sys_r.y + self.s(46.0),
                sys_r.width - self.s(28.0),
                self.s(36.0),
            ),
            "⌨  Глобальна гаряча клавіша Лаунчера (Alt + A)",
            self.suite_cfg.launcher_hotkey_alt_a,
            HitId::ToggleLauncherHotkey,
        );

        let btn_y = sys_r.y + self.s(90.0);
        let half_w = (sys_r.width - self.s(38.0)) / 2;
        self.draw_pill_button(
            g,
            RectI::new(sys_r.x + self.s(14.0), btn_y, half_w, self.s(32.0)),
            HitId::CreateDesktopShortcut,
            "📌  Створити ярлик на Столі",
            true,
            false,
        );
        self.draw_pill_button(
            g,
            RectI::new(
                sys_r.x + self.s(24.0) + half_w,
                btn_y,
                half_w,
                self.s(32.0),
            ),
            HitId::ToggleWindowsIcons,
            "⊞  Сховати/показати іконки ОС",
            false,
            false,
        );
    }

    // --- Tab 1: Desktop 2.0 Settings ---

    fn draw_tab_desktop2(&mut self, g: &Graphics, r: RectI) {
        self.draw_section_heading(
            g,
            r.x,
            r.y,
            "Налаштування Desktop 2.0",
            "Усі зміни застосовуються миттєво. Виклик шторки: Alt + ~ або верхній край чистого столу.",
        );

        let mut y = r.y + self.s(54.0);
        let c1 = RectI::new(r.x, y, r.width, self.s(178.0));
        self.draw_glass_card(g, c1, self.s(14.0));

        // Opacity slider
        let pct = (((1.0 - (self.veil_cfg.backdrop_alpha as f64 / 245.0)) * 100.0).round() as i32)
            .clamp(0, 100);
        let track = self.draw_labeled_slider(
            g,
            RectI::new(
                c1.x + self.s(16.0),
                c1.y + self.s(12.0),
                c1.width - self.s(32.0),
                self.s(52.0),
            ),
            "Прозорість фону шторки",
            pct,
            HitId::D2Slider,
        );
        if matches!(self.drag_slider, DragSlider::D2Backdrop(_)) {
            self.drag_slider = DragSlider::D2Backdrop(track);
        }

        // Grid vs Free mode
        let f_lbl = Font::new("Segoe UI", 9.0);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, false);
        let lb = SolidBrush::new(Color::rgb(226, 222, 242));
        let row2_y = c1.y + self.s(74.0);
        g.draw_string(
            "Режим розташування іконок",
            &f_lbl,
            &lb,
            RectF::new(
                (c1.x + self.s(16.0)) as f32,
                row2_y as f32,
                self.s(210.0) as f32,
                self.s(32.0) as f32,
            ),
            &sf_l,
        );

        let seg_w = self.s(108.0);
        let r_grid = RectI::new(
            c1.right() - self.s(16.0) - seg_w * 2 - self.s(8.0),
            row2_y,
            seg_w,
            self.s(32.0),
        );
        let r_free = RectI::new(r_grid.right() + self.s(8.0), row2_y, seg_w, self.s(32.0));
        self.draw_pill_button(
            g,
            r_grid,
            HitId::D2GridMode(true),
            "▦  Сітка",
            self.veil_cfg.grid_snap_mode,
            false,
        );
        self.draw_pill_button(
            g,
            r_free,
            HitId::D2GridMode(false),
            "✦  Вільно",
            !self.veil_cfg.grid_snap_mode,
            false,
        );

        // Glass tint swatches
        let row3_y = c1.y + self.s(122.0);
        g.draw_string(
            "Відтінок димчастого скла",
            &f_lbl,
            &lb,
            RectF::new(
                (c1.x + self.s(16.0)) as f32,
                row3_y as f32,
                self.s(220.0) as f32,
                self.s(34.0) as f32,
            ),
            &sf_l,
        );
        let tints = [
            (0, Color::rgb(34, 38, 56), "Обсидіан"),
            (2, Color::rgb(128, 72, 118), "Аметист"),
            (3, Color::rgb(28, 86, 132), "Сапфір"),
        ];
        let chip_w = self.s(90.0);
        for (k, &(tid, col, name)) in tints.iter().enumerate() {
            let cr = RectI::new(
                c1.right() - self.s(16.0) - (3 - k as i32) * chip_w - (2 - k as i32) * self.s(8.0),
                row3_y + self.s(2.0),
                chip_w,
                self.s(30.0),
            );
            self.hit_zones.push(HitZone {
                id: HitId::D2Swatch(tid),
                rect: cr,
            });
            let active = self.veil_cfg.glass_tint_index == tid;
            let hov = self.hover_hit == Some(HitId::D2Swatch(tid));
            if let Some(p) = GraphicsPath::round_rect(cr, self.s(8.0)) {
                let b = SolidBrush::new(if active {
                    Color::argb(55, 245, 169, 66)
                } else if hov {
                    Color::argb(32, 255, 255, 255)
                } else {
                    Color::argb(20, 255, 255, 255)
                });
                let pen = Pen::new(
                    if active {
                        Color::rgb(245, 169, 66)
                    } else {
                        Color::argb(55, 210, 195, 255)
                    },
                    if active { 1.4 } else { 1.0 },
                );
                g.fill_path(&b, &p);
                g.draw_path(&pen, &p);
            }
            let dot = SolidBrush::new(col);
            let dsz = self.s(12.0);
            g.fill_ellipse_i(
                &dot,
                RectI::new(cr.x + self.s(9.0), cr.y + (cr.height - dsz) / 2, dsz, dsz),
            );
            let f_sm = Font::new("Segoe UI Semibold", 8.0);
            let tb = SolidBrush::new(Color::WHITE);
            g.draw_string(
                name,
                &f_sm,
                &tb,
                RectF::new(
                    (cr.x + self.s(26.0)) as f32,
                    cr.y as f32,
                    (cr.width - self.s(28.0)) as f32,
                    cr.height as f32,
                ),
                &sf_l,
            );
        }

        // Behavior toggles card
        y += c1.height + self.s(12.0);
        let c2 = RectI::new(r.x, y, r.width, self.s(92.0));
        self.draw_glass_card(g, c2, self.s(14.0));
        self.draw_toggle_row(
            g,
            RectI::new(
                c2.x + self.s(16.0),
                c2.y + self.s(8.0),
                c2.width - self.s(32.0),
                self.s(36.0),
            ),
            "▔  Показувати верхню сенсорну плашку на чистому робочому столі",
            self.veil_cfg.top_edge_trigger_enabled,
            HitId::D2ToggleTopBar,
        );
        self.draw_toggle_row(
            g,
            RectI::new(
                c2.x + self.s(16.0),
                c2.y + self.s(48.0),
                c2.width - self.s(32.0),
                self.s(36.0),
            ),
            "◉  Відкривати іконки та папки одним кліком миші",
            self.veil_cfg.single_click_launch,
            HitId::D2ToggleSingleClick,
        );

        // Layout action buttons
        y += c2.height + self.s(14.0);
        let bw = (r.width - self.s(20.0)) / 3;
        self.draw_pill_button(
            g,
            RectI::new(r.x, y, bw, self.s(36.0)),
            HitId::D2RestoreBaseline,
            "↩  Базові місця",
            true,
            false,
        );
        self.draw_pill_button(
            g,
            RectI::new(r.x + bw + self.s(10.0), y, bw, self.s(36.0)),
            HitId::D2SaveBaseline,
            "◈  Запам'ятати",
            false,
            false,
        );
        self.draw_pill_button(
            g,
            RectI::new(
                r.x + (bw + self.s(10.0)) * 2,
                y,
                r.width - (bw + self.s(10.0)) * 2,
                self.s(36.0),
            ),
            HitId::D2ResyncExplorer,
            "↻  Оновити з ОС",
            false,
            false,
        );
    }

    // --- Tab 2: Media Widget Settings ---

    fn draw_tab_widget(&mut self, g: &Graphics, r: RectI) {
        self.draw_section_heading(
            g,
            r.x,
            r.y,
            "Налаштування Aether Media Widget",
            "Liquid Glass плеєр автоматично підхоплює Spotify, YouTube Music, браузери й Telegram.",
        );

        let mut y = r.y + self.s(54.0);
        let c1 = RectI::new(r.x, y, r.width, self.s(172.0));
        self.draw_glass_card(g, c1, self.s(14.0));

        let pct = ((((self.widget_cfg.card_alpha - 30) as f64 / 200.0) * 100.0).round() as i32)
            .clamp(0, 100);
        let track = self.draw_labeled_slider(
            g,
            RectI::new(
                c1.x + self.s(16.0),
                c1.y + self.s(12.0),
                c1.width - self.s(32.0),
                self.s(52.0),
            ),
            "Щільність скла музичної картки",
            pct,
            HitId::WidSlider,
        );
        if matches!(self.drag_slider, DragSlider::WidgetDensity(_)) {
            self.drag_slider = DragSlider::WidgetDensity(track);
        }

        self.draw_toggle_row(
            g,
            RectI::new(
                c1.x + self.s(16.0),
                c1.y + self.s(76.0),
                c1.width - self.s(32.0),
                self.s(38.0),
            ),
            "▤  Компактний міні-режим плеєра",
            self.widget_cfg.compact_mode,
            HitId::WidToggleCompact,
        );
        self.draw_toggle_row(
            g,
            RectI::new(
                c1.x + self.s(16.0),
                c1.y + self.s(118.0),
                c1.width - self.s(32.0),
                self.s(38.0),
            ),
            "◈  Закріпити поверх усіх вікон (інакше — тільки на чистому столі)",
            self.widget_cfg.always_on_top,
            HitId::WidToggleAlwaysOnTop,
        );

        y += c1.height + self.s(16.0);
        let half_w = (r.width - self.s(12.0)) / 2;
        self.draw_pill_button(
            g,
            RectI::new(r.x, y, half_w, self.s(38.0)),
            HitId::WidResetPos,
            "⌖  Скинути позицію в правий кут",
            true,
            false,
        );
        self.draw_pill_button(
            g,
            RectI::new(r.x + half_w + self.s(12.0), y, half_w, self.s(38.0)),
            HitId::WidToggleShow,
            "👁  Показати / Сховати (Alt + M)",
            false,
            false,
        );
    }

    // --- Tab 3: Control Center & Visual Themes ---

    fn draw_tab_dashboard(&mut self, g: &Graphics, r: RectI) {
        self.draw_section_heading(
            g,
            r.x,
            r.y,
            "Control Center та Оформлення системи",
            "Обери живу тему панелі керування (Alt + S) або застосуй фірмовий стиль для VS Code.",
        );

        let themes: [(&str, &str, Color); 6] = [
            (
                "Авто (шпалери)",
                "Адаптивна з Wallpaper Engine",
                Color::rgb(128, 224, 186),
            ),
            (
                "Liquid Glass",
                "Прозора кришталева лінза",
                Color::rgb(224, 240, 255),
            ),
            (
                "Aether Eclipse",
                "Бурштиново-фіолетове затемнення",
                Color::rgb(245, 169, 66),
            ),
            (
                "Misty Forest",
                "Смарагдовий туманний ліс",
                Color::rgb(110, 205, 152),
            ),
            (
                "Catppuccin Mocha",
                "М'яка пастельна класика",
                Color::rgb(203, 166, 247),
            ),
            (
                "Tokyo Night",
                "Неонова нічна палітра",
                Color::rgb(122, 162, 247),
            ),
        ];

        let mut y = r.y + self.s(52.0);
        let gap = self.s(10.0);
        let col_w = (r.width - gap) / 2;
        let row_h = self.s(56.0);

        let f_t = Font::new("Segoe UI Semibold", 9.0);
        let f_s = Font::new("Segoe UI", 7.6);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);

        for (i, &(name, desc, swatch)) in themes.iter().enumerate() {
            let col = (i % 2) as i32;
            let row = (i / 2) as i32;
            let tr = RectI::new(
                r.x + col * (col_w + gap),
                y + row * (row_h + gap),
                col_w,
                row_h,
            );
            self.hit_zones.push(HitZone {
                id: HitId::DashSelectTheme(i),
                rect: tr,
            });

            let active = self.dash_cfg.theme_index == i;
            let hov = self.hover_hit == Some(HitId::DashSelectTheme(i));

            if let Some(p) = GraphicsPath::round_rect(tr, self.s(12.0)) {
                let bg = SolidBrush::new(if active {
                    Color::argb(46, swatch.r(), swatch.g(), swatch.b())
                } else if hov {
                    Color::argb(30, 255, 255, 255)
                } else {
                    Color::argb(18, 210, 198, 255)
                });
                let pen = Pen::new(
                    if active {
                        swatch
                    } else {
                        Color::argb(48, 210, 198, 255)
                    },
                    if active { 1.6 } else { 1.0 },
                );
                g.fill_path(&bg, &p);
                g.draw_path(&pen, &p);
            }

            let orb_d = self.s(22.0);
            let orb_r = RectI::new(
                tr.x + self.s(14.0),
                tr.y + (tr.height - orb_d) / 2,
                orb_d,
                orb_d,
            );
            let ob = SolidBrush::new(swatch);
            let open = Pen::new(Color::argb(180, 255, 255, 255), 1.2);
            g.fill_ellipse_i(&ob, orb_r);
            g.draw_ellipse_i(&open, orb_r);

            let tb = SolidBrush::new(Color::WHITE);
            let sb = SolidBrush::new(Color::rgb(175, 168, 204));
            g.draw_string(
                name,
                &f_t,
                &tb,
                RectF::new(
                    (orb_r.right() + self.s(11.0)) as f32,
                    (tr.y + self.s(7.0)) as f32,
                    (tr.width - self.s(54.0)) as f32,
                    self.s(20.0) as f32,
                ),
                &sf_l,
            );
            g.draw_string(
                desc,
                &f_s,
                &sb,
                RectF::new(
                    (orb_r.right() + self.s(11.0)) as f32,
                    (tr.y + self.s(28.0)) as f32,
                    (tr.width - self.s(54.0)) as f32,
                    self.s(18.0) as f32,
                ),
                &sf_l,
            );
        }

        // VS Code & Wallpaper extras card
        y += 3 * (row_h + gap) + self.s(6.0);
        let ex_r = RectI::new(r.x, y, r.width, self.s(108.0));
        self.draw_glass_card(g, ex_r, self.s(13.0));

        let lbl_b = SolidBrush::new(Color::rgb(228, 224, 244));
        g.draw_string(
            "Швидке застосування пресетів VS Code (з автобекапом settings.json):",
            &f_s,
            &lbl_b,
            RectF::new(
                (ex_r.x + self.s(14.0)) as f32,
                (ex_r.y + self.s(8.0)) as f32,
                (ex_r.width - self.s(28.0)) as f32,
                self.s(20.0) as f32,
            ),
            &sf_l,
        );

        let bw = (ex_r.width - self.s(44.0)) / 3;
        let by = ex_r.y + self.s(32.0);
        self.draw_pill_button(
            g,
            RectI::new(ex_r.x + self.s(14.0), by, bw, self.s(30.0)),
            HitId::ApplyVsCode("aether_eclipse"),
            "Aether Eclipse",
            true,
            false,
        );
        self.draw_pill_button(
            g,
            RectI::new(ex_r.x + self.s(22.0) + bw, by, bw, self.s(30.0)),
            HitId::ApplyVsCode("tokyo_night"),
            "Tokyo Night",
            false,
            false,
        );
        self.draw_pill_button(
            g,
            RectI::new(ex_r.x + self.s(30.0) + bw * 2, by, bw, self.s(30.0)),
            HitId::ApplyVsCode("catppuccin_mocha"),
            "Catppuccin",
            false,
            false,
        );

        self.draw_pill_button(
            g,
            RectI::new(
                ex_r.x + self.s(14.0),
                ex_r.y + self.s(69.0),
                ex_r.width - self.s(28.0),
                self.s(29.0),
            ),
            HitId::OpenWallpaperFolder,
            "📂  Відкрити папку інтерактивних WebGL-шпалер Aether Nocturne",
            false,
            false,
        );
    }

    // --- Reusable UI Components ---

    fn draw_section_heading(&self, g: &Graphics, x: i32, y: i32, title: &str, subtitle: &str) {
        let f_h = Font::new("Segoe UI Semibold", 12.0);
        let f_s = Font::new("Segoe UI", 8.3);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);
        let tb = SolidBrush::new(Color::WHITE);
        let sb = SolidBrush::new(Color::rgb(172, 165, 202));
        g.draw_string(
            title,
            &f_h,
            &tb,
            RectF::new(x as f32, y as f32, self.s(500.0) as f32, self.s(24.0) as f32),
            &sf_l,
        );
        g.draw_string(
            subtitle,
            &f_s,
            &sb,
            RectF::new(
                x as f32,
                (y + self.s(24.0)) as f32,
                self.s(510.0) as f32,
                self.s(18.0) as f32,
            ),
            &sf_l,
        );
    }

    fn draw_glass_card(&self, g: &Graphics, r: RectI, rad: i32) {
        if let Some(p) = GraphicsPath::round_rect(r, rad) {
            let bg = LinearGradientBrush::new_i(
                PointI::new(r.x, r.y),
                PointI::new(r.x, r.bottom()),
                Color::argb(30, 215, 205, 255),
                Color::argb(14, 165, 145, 235),
            );
            let pen = Pen::new(Color::argb(42, 215, 202, 255), 1.0);
            g.fill_path(&bg, &p);
            g.draw_path(&pen, &p);
        }
    }

    fn draw_pill_button(
        &mut self,
        g: &Graphics,
        r: RectI,
        id: HitId,
        label: &str,
        accent: bool,
        danger: bool,
    ) {
        self.hit_zones.push(HitZone { id, rect: r });
        let hov = self.hover_hit == Some(id);

        if let Some(p) = GraphicsPath::round_rect(r, self.s(9.0)) {
            let bg_col = if danger {
                if hov {
                    Color::argb(72, 244, 63, 94)
                } else {
                    Color::argb(32, 244, 63, 94)
                }
            } else if accent {
                if hov {
                    Color::argb(85, 245, 169, 66)
                } else {
                    Color::argb(52, 245, 169, 66)
                }
            } else if hov {
                Color::argb(46, 255, 255, 255)
            } else {
                Color::argb(22, 215, 205, 255)
            };

            let rim_col = if danger {
                Color::argb(135, 251, 113, 133)
            } else if accent {
                Color::argb(165, 245, 179, 82)
            } else {
                Color::argb(68, 215, 205, 255)
            };

            let b = SolidBrush::new(bg_col);
            let pen = Pen::new(rim_col, 1.0);
            g.fill_path(&b, &p);
            g.draw_path(&pen, &p);
        }

        let f = Font::new("Segoe UI Semibold", 8.4);
        let sf = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, true);
        let txt_col = if danger {
            Color::rgb(253, 164, 175)
        } else if accent {
            Color::rgb(255, 232, 185)
        } else {
            Color::rgb(236, 233, 248)
        };
        let tb = SolidBrush::new(txt_col);
        g.draw_string(label, &f, &tb, RectF::from_rect(r), &sf);
    }

    fn draw_switch(&mut self, g: &Graphics, r: RectI, id: HitId, on: bool) {
        self.hit_zones.push(HitZone { id, rect: r });
        if let Some(p) = GraphicsPath::round_rect(r, r.height / 2) {
            let b = SolidBrush::new(if on {
                Color::argb(238, 245, 169, 66)
            } else {
                Color::argb(56, 200, 190, 240)
            });
            g.fill_path(&b, &p);
        }
        let kd = r.height - self.s(4.0);
        let kx = if on {
            r.right() - kd - self.s(2.0)
        } else {
            r.x + self.s(2.0)
        };
        let kb = SolidBrush::new(if on {
            Color::rgb(18, 13, 28)
        } else {
            Color::rgb(225, 220, 240)
        });
        g.fill_ellipse_i(&kb, RectI::new(kx, r.y + self.s(2.0), kd, kd));
    }

    fn draw_toggle_row(&mut self, g: &Graphics, r: RectI, label: &str, on: bool, id: HitId) {
        self.hit_zones.push(HitZone { id, rect: r });
        if self.hover_hit == Some(id) {
            if let Some(hp) = GraphicsPath::round_rect(r, self.s(8.0)) {
                let hb = SolidBrush::new(Color::argb(18, 255, 255, 255));
                g.fill_path(&hb, &hp);
            }
        }
        let f = Font::new("Segoe UI", 8.9);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);
        let tb = SolidBrush::new(Color::rgb(235, 232, 246));
        g.draw_string(
            label,
            &f,
            &tb,
            RectF::new(
                (r.x + self.s(8.0)) as f32,
                r.y as f32,
                (r.width - self.s(62.0)) as f32,
                r.height as f32,
            ),
            &sf_l,
        );

        let sw_w = self.s(36.0);
        let sw_h = self.s(19.0);
        let sw_r = RectI::new(
            r.right() - self.s(8.0) - sw_w,
            r.y + (r.height - sw_h) / 2,
            sw_w,
            sw_h,
        );
        if let Some(p) = GraphicsPath::round_rect(sw_r, sw_h / 2) {
            let b = SolidBrush::new(if on {
                Color::argb(238, 245, 169, 66)
            } else {
                Color::argb(56, 200, 190, 240)
            });
            g.fill_path(&b, &p);
        }
        let kd = sw_h - self.s(4.0);
        let kx = if on {
            sw_r.right() - kd - self.s(2.0)
        } else {
            sw_r.x + self.s(2.0)
        };
        let kb = SolidBrush::new(if on {
            Color::rgb(18, 13, 28)
        } else {
            Color::rgb(225, 220, 240)
        });
        g.fill_ellipse_i(&kb, RectI::new(kx, sw_r.y + self.s(2.0), kd, kd));
    }

    fn draw_labeled_slider(
        &mut self,
        g: &Graphics,
        r: RectI,
        label: &str,
        pct: i32,
        id: HitId,
    ) -> RectI {
        let f_b = Font::new("Segoe UI Semibold", 9.0);
        let f_v = Font::new("Segoe UI Semibold", 8.2);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, false);
        let sf_r = StringFormat::new(STRING_ALIGN_FAR, STRING_ALIGN_CENTER, true, false);

        let tb = SolidBrush::new(Color::rgb(238, 235, 250));
        let vb = SolidBrush::new(Color::rgb(248, 188, 92));
        g.draw_string(
            label,
            &f_b,
            &tb,
            RectF::new(
                r.x as f32,
                r.y as f32,
                (r.width - self.s(64.0)) as f32,
                self.s(20.0) as f32,
            ),
            &sf_l,
        );
        g.draw_string(
            &format!("{}%", pct),
            &f_v,
            &vb,
            RectF::new(
                (r.right() - self.s(56.0)) as f32,
                r.y as f32,
                self.s(56.0) as f32,
                self.s(20.0) as f32,
            ),
            &sf_r,
        );

        let th = self.s(7.0);
        let ty = r.y + self.s(32.0);
        let track = RectI::new(r.x, ty, r.width, th);
        let hit_rect = RectI::new(
            track.x - self.s(6.0),
            ty - self.s(10.0),
            track.width + self.s(12.0),
            th + self.s(20.0),
        );
        self.hit_zones.push(HitZone { id, rect: hit_rect });

        if let Some(tp) = GraphicsPath::round_rect(track, th / 2) {
            let tr_b = SolidBrush::new(Color::argb(50, 210, 195, 255));
            g.fill_path(&tr_b, &tp);
        }

        let fw = ((track.width as f64 * (pct as f64 / 100.0)).round() as i32).max(th);
        if let Some(fp) = GraphicsPath::round_rect(RectI::new(track.x, ty, fw, th), th / 2) {
            let fb = LinearGradientBrush::new_i(
                PointI::new(track.x, ty),
                PointI::new(track.right(), ty),
                Color::rgb(172, 136, 246),
                Color::rgb(245, 169, 66),
            );
            g.fill_path(&fb, &fp);
        }

        let td = self.s(15.0);
        let tx = track.x + (((track.width - td) as f64 * (pct as f64 / 100.0)).round() as i32);
        let thumb = RectI::new(tx, ty + (th - td) / 2, td, td);
        let th_b = SolidBrush::new(Color::rgb(255, 246, 228));
        let th_p = Pen::new(Color::rgb(245, 169, 66), 1.8);
        g.fill_ellipse_i(&th_b, thumb);
        g.draw_ellipse_i(&th_p, thumb);

        track
    }

    // --- Interaction Logic ---

    fn hit_at(&self, pt: PointI) -> Option<(HitId, RectI)> {
        for hz in self.hit_zones.iter().rev() {
            if hz.rect.contains_pt(pt) {
                return Some((hz.id, hz.rect));
            }
        }
        None
    }

    fn apply_slider_drag(&mut self, mx: i32) {
        match self.drag_slider {
            DragSlider::None => {}
            DragSlider::D2Backdrop(track) => {
                if track.width <= 0 {
                    return;
                }
                let ratio = (((mx - track.x) as f64) / (track.width as f64)).clamp(0.0, 1.0);
                let pct = (ratio * 100.0).round();
                let alpha = ((245.0 * (1.0 - pct / 100.0)).round() as i32).clamp(2, 245);
                if self.veil_cfg.backdrop_alpha != alpha {
                    self.veil_cfg.backdrop_alpha = alpha;
                    self.veil_cfg.save();
                    broadcast_msg(MSG_DESKTOP2_RELOAD, 0);
                    self.render();
                }
            }
            DragSlider::WidgetDensity(track) => {
                if track.width <= 0 {
                    return;
                }
                let ratio = (((mx - track.x) as f64) / (track.width as f64)).clamp(0.0, 1.0);
                let alpha = ((30.0 + ratio * 200.0).round() as i32).clamp(30, 230);
                if self.widget_cfg.card_alpha != alpha {
                    self.widget_cfg.card_alpha = alpha;
                    self.widget_cfg.save();
                    broadcast_msg(MSG_WIDGET_RELOAD, 0);
                    self.render();
                }
            }
        }
    }

    fn handle_click(&mut self, id: HitId, hit_rect: RectI, pt: PointI) {
        match id {
            HitId::WinMinimize | HitId::WinCloseToTray => {
                self.hide_to_tray();
            }
            HitId::NavTab(idx) => {
                self.active_tab = idx;
                self.reload_sub_configs();
                self.render();
            }
            HitId::StartAllModules => {
                self.suite_cfg.enable_desktop2 = true;
                self.suite_cfg.enable_widget = true;
                self.suite_cfg.enable_dashboard = true;
                self.suite_cfg.save();
                sync_modules_with_config(&self.suite_cfg);
                self.mod_alive = [true, true, true];
                self.show_toast("Усі 3 модулі Aether Suite запущено!", false);
            }
            HitId::StopAllModules => {
                self.suite_cfg.enable_desktop2 = false;
                self.suite_cfg.enable_widget = false;
                self.suite_cfg.enable_dashboard = false;
                self.suite_cfg.save();
                stop_all_modules();
                self.mod_alive = [false, false, false];
                self.show_toast("Фонові модулі зупинено", false);
            }
            HitId::QuitEntireSuite => {
                broadcast_msg(MSG_SUITE_QUIT_ALL, 0);
                unsafe {
                    PostQuitMessage(0);
                }
            }
            HitId::ToggleModule(idx) => {
                let module = match idx {
                    0 => SuiteModule::Desktop2,
                    1 => SuiteModule::Widget,
                    _ => SuiteModule::Dashboard,
                };
                let turn_on = !self.mod_alive[idx];
                match idx {
                    0 => self.suite_cfg.enable_desktop2 = turn_on,
                    1 => self.suite_cfg.enable_widget = turn_on,
                    _ => self.suite_cfg.enable_dashboard = turn_on,
                }
                self.suite_cfg.save();
                if turn_on {
                    module.start();
                } else {
                    module.stop();
                }
                self.mod_alive[idx] = turn_on;
                self.render();
            }
            HitId::TriggerModule(idx) => {
                let module = match idx {
                    0 => SuiteModule::Desktop2,
                    1 => SuiteModule::Widget,
                    _ => SuiteModule::Dashboard,
                };
                match idx {
                    0 => self.suite_cfg.enable_desktop2 = true,
                    1 => self.suite_cfg.enable_widget = true,
                    _ => self.suite_cfg.enable_dashboard = true,
                }
                self.suite_cfg.save();
                self.mod_alive[idx] = true;
                self.render();
                module.trigger_ui();
            }
            HitId::ToggleAutostart => {
                let next = !self.autostart_on;
                set_suite_autostart_enabled(next);
                self.autostart_on = next;
                self.show_toast(
                    if next {
                        "Автозапуск із Windows увімкнено"
                    } else {
                        "Автозапуск із Windows вимкнено"
                    },
                    false,
                );
            }
            HitId::ToggleLauncherHotkey => {
                self.suite_cfg.launcher_hotkey_alt_a = !self.suite_cfg.launcher_hotkey_alt_a;
                self.suite_cfg.save();
                self.apply_hotkey_registration();
                self.render();
            }
            HitId::CreateDesktopShortcut => {
                if create_desktop_shortcut() {
                    self.show_toast("Ярлик 'Aether Suite' створено на Робочому столі!", false);
                } else {
                    self.show_toast("Не вдалося створити ярлик", true);
                }
            }
            HitId::ToggleWindowsIcons => {
                toggle_classic_desktop_icons();
                self.show_toast("Видимість стандартних іконок Windows перемкнуто", false);
            }

            // Tab 1: Desktop 2.0
            HitId::D2Slider => {
                let track = RectI::new(
                    hit_rect.x + self.s(6.0),
                    hit_rect.y + self.s(10.0),
                    hit_rect.width - self.s(12.0),
                    hit_rect.height - self.s(20.0),
                );
                self.drag_slider = DragSlider::D2Backdrop(track);
                unsafe {
                    let _ = SetCapture(self.hwnd);
                }
                self.apply_slider_drag(pt.x);
            }
            HitId::D2GridMode(grid) => {
                self.veil_cfg.grid_snap_mode = grid;
                self.veil_cfg.save();
                broadcast_msg(MSG_DESKTOP2_RELOAD, 0);
                self.render();
            }
            HitId::D2Swatch(tint) => {
                self.veil_cfg.glass_tint_index = tint;
                self.veil_cfg.save();
                broadcast_msg(MSG_DESKTOP2_RELOAD, 0);
                self.render();
            }
            HitId::D2ToggleTopBar => {
                self.veil_cfg.top_edge_trigger_enabled = !self.veil_cfg.top_edge_trigger_enabled;
                self.veil_cfg.save();
                broadcast_msg(MSG_DESKTOP2_RELOAD, 0);
                self.render();
            }
            HitId::D2ToggleSingleClick => {
                self.veil_cfg.single_click_launch = !self.veil_cfg.single_click_launch;
                self.veil_cfg.save();
                broadcast_msg(MSG_DESKTOP2_RELOAD, 0);
                self.render();
            }
            HitId::D2RestoreBaseline => {
                broadcast_msg(MSG_DESKTOP2_ACTION, ACT_D2_RESTORE_BASELINE);
                self.show_toast("Іконки повернуто на базові місця", false);
            }
            HitId::D2SaveBaseline => {
                broadcast_msg(MSG_DESKTOP2_ACTION, ACT_D2_SAVE_BASELINE);
                self.show_toast("Поточну розкладку збережено як базову", false);
            }
            HitId::D2ResyncExplorer => {
                broadcast_msg(MSG_DESKTOP2_ACTION, ACT_D2_RESYNC);
                self.show_toast("Іконки синхронізовано з Windows Explorer", false);
            }

            // Tab 2: Media Widget
            HitId::WidSlider => {
                let track = RectI::new(
                    hit_rect.x + self.s(6.0),
                    hit_rect.y + self.s(10.0),
                    hit_rect.width - self.s(12.0),
                    hit_rect.height - self.s(20.0),
                );
                self.drag_slider = DragSlider::WidgetDensity(track);
                unsafe {
                    let _ = SetCapture(self.hwnd);
                }
                self.apply_slider_drag(pt.x);
            }
            HitId::WidToggleCompact => {
                self.widget_cfg.compact_mode = !self.widget_cfg.compact_mode;
                self.widget_cfg.save();
                broadcast_msg(MSG_WIDGET_RELOAD, 0);
                self.render();
            }
            HitId::WidToggleAlwaysOnTop => {
                self.widget_cfg.always_on_top = !self.widget_cfg.always_on_top;
                self.widget_cfg.save();
                broadcast_msg(MSG_WIDGET_RELOAD, 0);
                self.render();
            }
            HitId::WidResetPos => {
                SuiteModule::Widget.start();
                broadcast_msg(MSG_WIDGET_ACTION, ACT_WIDGET_RESET_POS);
                self.show_toast("Позицію віджета скинуто в правий нижній кут", false);
            }
            HitId::WidToggleShow => {
                SuiteModule::Widget.start();
                broadcast_msg(MSG_WIDGET_TOGGLE, 0);
            }

            // Tab 3: Control Center & Extras
            HitId::DashSelectTheme(idx) => {
                self.dash_cfg.theme_index = idx;
                self.dash_cfg.save();
                broadcast_msg(MSG_DASHBOARD_RELOAD, 0);
                self.show_toast("Тему Control Center оновлено", false);
            }
            HitId::ApplyVsCode(preset) => match apply_vscode_preset(preset) {
                Ok(msg) => self.show_toast(msg, false),
                Err(err) => self.show_toast(err, true),
            },
            HitId::OpenWallpaperFolder => {
                if let Some(dir) = find_repo_asset_dir("wallpaper") {
                    shell_open_uri(&dir.to_string_lossy());
                } else {
                    self.show_toast("Папку wallpaper/ поруч не знайдено", true);
                }
            }
        }
    }
}

fn unpack_pt(lparam: LPARAM) -> PointI {
    let x = (lparam.0 & 0xFFFF) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    PointI::new(x, y)
}

unsafe extern "system" fn launcher_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            if wparam.0 as i32 == HOTKEY_LAUNCHER_ID {
                with_app(|app| app.toggle_window());
                return LRESULT(0);
            }
        }
        WM_TIMER => {
            let tid = wparam.0;
            with_app(|app| match tid {
                TIMER_STATUS_POLL => {
                    if app.is_visible && app.refresh_live_states() {
                        app.render();
                    }
                }
                TIMER_TOAST_CLEAR => {
                    let _ = KillTimer(hwnd, TIMER_TOAST_CLEAR);
                    if !app.toast.is_empty() {
                        app.toast.clear();
                        if app.is_visible {
                            app.render();
                        }
                    }
                }
                _ => {}
            });
            return LRESULT(0);
        }
        WM_APP_TRAY => {
            let ev = (lparam.0 & 0xFFFF) as u32;
            if ev == WM_LBUTTONUP {
                with_app(|app| app.show_window());
            } else if ev == WM_RBUTTONUP {
                let entries = vec![
                    TrayMenuEntry::Item {
                        id: 1,
                        label: "⚙  Лаунчер і Налаштування (Alt + A)".to_string(),
                        checked: false,
                    },
                    TrayMenuEntry::Separator,
                    TrayMenuEntry::Item {
                        id: 2,
                        label: "⊞  Desktop 2.0 — шторка (Alt + ~)".to_string(),
                        checked: SuiteModule::Desktop2.is_running(),
                    },
                    TrayMenuEntry::Item {
                        id: 3,
                        label: "♫  Медіа Віджет — плеєр (Alt + M)".to_string(),
                        checked: SuiteModule::Widget.is_running(),
                    },
                    TrayMenuEntry::Item {
                        id: 4,
                        label: "◈  Control Center — панель (Alt + S)".to_string(),
                        checked: SuiteModule::Dashboard.is_running(),
                    },
                    TrayMenuEntry::Separator,
                    TrayMenuEntry::Item {
                        id: 5,
                        label: "▶  Запустити всі модулі".to_string(),
                        checked: false,
                    },
                    TrayMenuEntry::Item {
                        id: 6,
                        label: "■  Зупинити всі модулі".to_string(),
                        checked: false,
                    },
                    TrayMenuEntry::Separator,
                    TrayMenuEntry::Item {
                        id: 9,
                        label: "✕  Повністю вийти з Aether Suite".to_string(),
                        checked: false,
                    },
                ];

                if let Some(cmd) = show_tray_popup_menu(hwnd, &entries) {
                    with_app(|app| match cmd {
                        1 => app.show_window(),
                        2 => SuiteModule::Desktop2.trigger_ui(),
                        3 => SuiteModule::Widget.trigger_ui(),
                        4 => SuiteModule::Dashboard.trigger_ui(),
                        5 => {
                            app.suite_cfg.enable_desktop2 = true;
                            app.suite_cfg.enable_widget = true;
                            app.suite_cfg.enable_dashboard = true;
                            app.suite_cfg.save();
                            sync_modules_with_config(&app.suite_cfg);
                            if app.is_visible {
                                let _ = app.refresh_live_states();
                                app.render();
                            }
                        }
                        6 => {
                            app.suite_cfg.enable_desktop2 = false;
                            app.suite_cfg.enable_widget = false;
                            app.suite_cfg.enable_dashboard = false;
                            app.suite_cfg.save();
                            stop_all_modules();
                            if app.is_visible {
                                let _ = app.refresh_live_states();
                                app.render();
                            }
                        }
                        9 => {
                            broadcast_msg(MSG_SUITE_QUIT_ALL, 0);
                            PostQuitMessage(0);
                        }
                        _ => {}
                    });
                }
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let pt = unpack_pt(lparam);
            with_app(|app| {
                if !app.is_visible {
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
                if app.dragging_win {
                    let cur = cursor_pos();
                    app.left = app.drag_orig_pos.x + (cur.x - app.drag_start_cursor.x);
                    app.top = app.drag_orig_pos.y + (cur.y - app.drag_start_cursor.y);
                    let _ = SetWindowPos(
                        hwnd,
                        HWND_NOTOPMOST,
                        app.left,
                        app.top,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    return;
                }
                if !matches!(app.drag_slider, DragSlider::None) {
                    app.apply_slider_drag(pt.x);
                    return;
                }
                let hit = app.hit_at(pt).map(|(id, _)| id);
                USE_HAND_ATOMIC.store(hit.is_some(), Ordering::Relaxed);
                if hit != app.hover_hit {
                    app.hover_hit = hit;
                    app.render();
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            USE_HAND_ATOMIC.store(false, Ordering::Relaxed);
            with_app(|app| {
                app.tracking_mouse = false;
                if app.hover_hit.is_some() && matches!(app.drag_slider, DragSlider::None) {
                    app.hover_hit = None;
                    if app.is_visible {
                        app.render();
                    }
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
                if !app.is_visible {
                    return;
                }
                if let Some((id, rect)) = app.hit_at(pt) {
                    app.handle_click(id, rect, pt);
                    return;
                }
                // Dragging from header area
                let header_bottom = app.pad + app.s(58.0);
                if pt.y >= app.pad && pt.y <= header_bottom {
                    app.dragging_win = true;
                    app.drag_start_cursor = cursor_pos();
                    app.drag_orig_pos = PointI::new(app.left, app.top);
                    let _ = SetCapture(hwnd);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            with_app(|app| {
                app.dragging_win = false;
                app.drag_slider = DragSlider::None;
            });
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            if wparam.0 as u16 == VK_ESCAPE.0 {
                with_app(|app| app.hide_to_tray());
            }
            return LRESULT(0);
        }
        WM_DESTROY => {
            let _ = UnregisterHotKey(hwnd, HOTKEY_LAUNCHER_ID);
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {
            let sm = SHOW_MSG_ATOMIC.load(Ordering::Relaxed);
            if sm != 0 && msg == sm {
                with_app(|app| app.show_window());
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

pub fn run_launcher(start_minimized: bool) {
    set_dpi_aware();
    let Some(guard) = acquire_single_instance(MUTEX_LAUNCHER, MSG_LAUNCHER_SHOW) else {
        // Launcher is already running in tray — `acquire_single_instance` just broadcasted MSG_LAUNCHER_SHOW!
        return;
    };
    SHOW_MSG_ATOMIC.store(guard.toggle_msg, Ordering::Relaxed);
    QUIT_ALL_MSG_ATOMIC.store(register_window_message(MSG_SUITE_QUIT_ALL), Ordering::Relaxed);

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    let suite_cfg = SuiteConfig::load();
    // Ensure enabled modules are spawned right away
    sync_modules_with_config(&suite_cfg);

    let dpi = get_system_dpi_scale();
    let wa = primary_working_area();

    let pad = scale(18.0, dpi);
    let card_w = scale(756.0, dpi);
    let card_h = scale(554.0, dpi);
    let width = card_w + pad * 2;
    let height = card_h + pad * 2;
    let left = wa.left() + (wa.width - width) / 2;
    let top = wa.top() + (wa.height - height) / 2;

    unsafe {
        let hinst = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
        let cls = to_wide("AetherSuiteLauncherWindowClass");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(launcher_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(cls.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let title = to_wide("Aether Suite — Лаунчер та Налаштування");
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_APPWINDOW,
            PCWSTR(cls.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            left,
            top,
            width,
            height,
            HWND::default(),
            None,
            hinst,
            None,
        )
        .unwrap_or_default();
        if hwnd.0.is_null() {
            return;
        }

        let tray = build_suite_tray_icon().map(|hic| {
            TrayIcon::new(
                hwnd,
                1,
                WM_APP_TRAY,
                "Aether Suite — Лаунчер та Налаштування (Alt + A)",
                hic,
            )
        });

        let mut app = LauncherApp {
            hwnd,
            dpi,
            pad,
            card_w,
            card_h,
            width,
            height,
            left,
            top,
            is_visible: false,
            active_tab: 0,
            suite_cfg,
            veil_cfg: VeilConfig::load(),
            widget_cfg: WidgetConfig::load(),
            dash_cfg: DashboardConfig::load(),
            mod_alive: [false; 3],
            autostart_on: is_suite_autostart_enabled(),
            hit_zones: Vec::with_capacity(32),
            hover_hit: None,
            drag_slider: DragSlider::None,
            dragging_win: false,
            drag_start_cursor: PointI::default(),
            drag_orig_pos: PointI::default(),
            tracking_mouse: false,
            toast: String::new(),
            toast_is_err: false,
            back_buffer: None,
            _tray: tray,
        };

        app.apply_hotkey_registration();
        let _ = app.refresh_live_states();

        APP.with(|cell| {
            *cell.borrow_mut() = Some(app);
        });

        if start_minimized {
            let _ = ShowWindow(hwnd, SW_HIDE);
        } else {
            with_app(|a| a.show_window());
        }

        let _ = SetTimer(hwnd, TIMER_STATUS_POLL, 900, None);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
