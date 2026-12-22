//! Aether Suite Launcher & Settings Hub (`AetherSuite.exe`).
//! Unified Liquid Glass / Aether Eclipse control hub for starting, stopping, and configuring
//! Desktop 2.0, Aether Media Widget, and Aether Control Center in real time.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent,
    UnregisterHotKey, HOT_KEY_MODIFIERS, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_CONTROL,
    VK_ESCAPE, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_RCONTROL, VK_RETURN,
    VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, KillTimer, LoadCursorW,
    LoadImageW, PostMessageW, PostQuitMessage, RegisterClassW, SendMessageW, SetCursor,
    SetForegroundWindow, SetTimer, SetWindowPos, ShowWindow, TranslateMessage, HICON,
    HWND_NOTOPMOST, HWND_TOP, ICON_BIG, ICON_SMALL, IDC_ARROW, IDC_HAND, IMAGE_ICON,
    LR_DEFAULTSIZE, LR_SHARED, MSG, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW,
    SW_HIDE, SW_SHOW, WM_APP, WM_CHAR, WM_DESTROY, WM_DPICHANGED, WM_HOTKEY, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONUP, WM_SETCURSOR,
    WM_SETICON, WM_SYSKEYDOWN, WM_TIMER, WNDCLASSW, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_POPUP,
};

use crate::ecosystem::{
    check_github_release, download_and_apply_update, ReleaseInfo, APP_VERSION,
};
use crate::gdip::{
    set_layered_bitmap, Bitmap, Color, Font, Graphics, GraphicsPath, LinearGradientBrush,
    PathGradientBrush, Pen, PointF, PointI, RectF, RectI, SolidBrush, StringFormat,
    COMBINE_MODE_INTERSECT, COMBINE_MODE_REPLACE, STRING_ALIGN_CENTER, STRING_ALIGN_FAR,
    STRING_ALIGN_NEAR,
};
use crate::i18n::{dash_block_title, tr, Lang};
use crate::suite_ipc::{
    apply_vscode_preset, broadcast_msg, broadcast_suite_reload_all, create_desktop_shortcut,
    find_repo_asset_dir, is_suite_autostart_enabled, set_suite_autostart_enabled, stop_all_modules,
    sync_modules_with_config, DashboardConfig, HotkeyBinding, SuiteConfig, SuiteModule,
    SuiteProfile, VeilConfig, WidgetConfig, ACT_D2_RESTORE_BASELINE, ACT_D2_RESYNC,
    ACT_D2_SAVE_BASELINE, ACT_WIDGET_RESET_POS, MSG_DASHBOARD_RELOAD, MSG_DESKTOP2_ACTION,
    MSG_DESKTOP2_RELOAD, MSG_LAUNCHER_SHOW, MSG_SUITE_CONFIG_RELOAD, MSG_SUITE_QUIT_ALL,
    MSG_THEME_SYNC, MSG_WIDGET_ACTION, MSG_WIDGET_RELOAD, MSG_WIDGET_TOGGLE, MUTEX_LAUNCHER,
};
use crate::theme::{
    broadcast_theme_sync, load_active_theme, load_all_themes_with_adaptive, SuiteTheme,
};
use crate::tray::{show_tray_popup_menu, TrayIcon, TrayMenuEntry};
use crate::win_utils::{
    acquire_single_instance, apply_window_blur_clipped, cursor_pos, enumerate_monitors,
    format_hotkey, get_system_dpi_scale, get_window_dpi_scale, pick_open_profile_path,
    pick_save_profile_path, primary_screen_bounds, primary_working_area, register_window_message,
    scale, set_dpi_aware, shell_open_uri, to_wide, toggle_classic_desktop_icons, FrostedBackdrop,
};

const HOTKEY_LAUNCHER_ID: i32 = 9090;
const HOTKEY_TEST_ID: i32 = 9998;

const TIMER_STATUS_POLL: usize = 1;
const TIMER_TOAST_CLEAR: usize = 2;
const WM_APP_TRAY: u32 = WM_APP + 40;
const WM_APP_UPDATE_RES: u32 = WM_APP + 41;

static SHOW_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static QUIT_ALL_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static THEME_SYNC_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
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
    ToggleModule(usize), // 0=Desktop2, 1=Widget, 2=Dashboard, 3=Island, 4=Pocket
    TriggerModule(usize),
    ToggleAutostart,
    ToggleLauncherHotkey,
    ToggleSingleProcess,
    ToggleLanguage,
    ToggleAcrylicBlur,
    AcrylicSlider,
    CycleTargetMonitor,
    RecordHotkey(usize), // 0=Launcher, 1=Desktop2, 2=Widget, 3=Dashboard
    ResetHotkeys,
    ExportProfile,
    ImportProfile,
    CheckUpdate,
    ApplyUpdate,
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
    DashEditCity,
    DashSaveCity,
    DashClearCity,
    DashToggleWeatherPill,
    DashToggleBlock(usize),
    DashMoveBlock(usize, i32),
    ToggleSyncWinAccent,
    ToggleSyncTerminal,
    ToggleSyncVsCode,
    ApplyVsCode(&'static str),
    OpenWallpaperFolder,
}

#[derive(Clone, Copy)]
struct HitZone {
    id: HitId,
    rect: RectI,
    in_scroll_view: bool,
}

#[derive(Clone, Copy)]
enum DragSlider {
    None,
    D2Backdrop(RectI),
    WidgetDensity(RectI),
    AcrylicOpacity(RectI),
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
    scroll_y: i32,
    max_scroll: i32,
    content_viewport: RectI,
    recording_in_scroll: bool,

    recording_hotkey: Option<usize>,
    editing_city: bool,
    city_input_buf: String,

    suite_cfg: SuiteConfig,
    veil_cfg: VeilConfig,
    widget_cfg: WidgetConfig,
    dash_cfg: DashboardConfig,
    theme: SuiteTheme,

    mod_alive: [bool; 5],
    autostart_on: bool,
    update_checking: bool,
    update_status: String,
    update_info: Option<ReleaseInfo>,
    update_slot: Arc<Mutex<Option<Result<ReleaseInfo, String>>>>,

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
    backdrop: FrostedBackdrop,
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

    fn lang(&self) -> Lang {
        self.suite_cfg.lang()
    }

    fn refresh_live_states(&mut self) -> bool {
        let next = [
            SuiteModule::Desktop2.is_running(),
            SuiteModule::Widget.is_running(),
            SuiteModule::Dashboard.is_running(),
            SuiteModule::Island.is_running(),
            SuiteModule::Pocket.is_running(),
        ];
        let auto = is_suite_autostart_enabled();
        let changed = next != self.mod_alive || auto != self.autostart_on;
        self.mod_alive = next;
        self.autostart_on = auto;
        changed
    }

    fn push_hit(&mut self, id: HitId, rect: RectI) {
        self.hit_zones.push(HitZone {
            id,
            rect,
            in_scroll_view: self.recording_in_scroll,
        });
    }

    fn reload_sub_configs(&mut self) {
        self.suite_cfg = SuiteConfig::load();
        self.veil_cfg = VeilConfig::load();
        self.widget_cfg = WidgetConfig::load();
        self.dash_cfg = DashboardConfig::load();
        if !self.editing_city {
            self.city_input_buf = self.dash_cfg.weather_city.clone();
        }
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
            let hk = self.suite_cfg.hotkey_launcher;
            if self.suite_cfg.launcher_hotkey_alt_a && hk.vk != 0 {
                let _ = RegisterHotKey(
                    self.hwnd,
                    HOTKEY_LAUNCHER_ID,
                    HOT_KEY_MODIFIERS(hk.mods),
                    hk.vk,
                );
            }
        }
    }

    fn apply_blur_now(&self) {
        let card = RectI::new(self.pad, self.pad, self.card_w, self.card_h);
        apply_window_blur_clipped(
            self.hwnd,
            self.suite_cfg.acrylic_blur_enabled,
            true,
            self.suite_cfg.acrylic_blur_opacity,
            Some((card, self.s(22.0))),
        );
    }

    fn try_record_hotkey(&mut self, vk: u32) {
        let Some(slot) = self.recording_hotkey else {
            return;
        };
        if vk == VK_ESCAPE.0 as u32 {
            self.recording_hotkey = None;
            self.show_toast("Запис хоткея скасовано", false);
            return;
        }
        // Ignore pure modifier keys
        if matches!(
            vk as u16,
            x if x == VK_SHIFT.0
                || x == VK_LSHIFT.0
                || x == VK_RSHIFT.0
                || x == VK_CONTROL.0
                || x == VK_LCONTROL.0
                || x == VK_RCONTROL.0
                || x == VK_MENU.0
                || x == VK_LMENU.0
                || x == VK_RMENU.0
                || x == VK_LWIN.0
                || x == VK_RWIN.0
        ) {
            return;
        }

        let mut mods = 0u32;
        unsafe {
            if (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0 {
                mods |= 0x0001; // MOD_ALT
            }
            if (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 {
                mods |= 0x0002; // MOD_CONTROL
            }
            if (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0 {
                mods |= 0x0004; // MOD_SHIFT
            }
            if ((GetAsyncKeyState(VK_LWIN.0 as i32) as u16 & 0x8000) != 0)
                || ((GetAsyncKeyState(VK_RWIN.0 as i32) as u16 & 0x8000) != 0)
            {
                mods |= 0x0008; // MOD_WIN
            }
        }
        let is_fn_key = (0x70..=0x7B).contains(&vk);
        if mods == 0 && !is_fn_key {
            self.show_toast("Додай модифікатор (Alt / Ctrl / Shift / Win) або F1–F12", true);
            return;
        }

        let candidate = HotkeyBinding::new(mods, vk);
        // Check duplicate within Aether Suite itself
        let existing = [
            self.suite_cfg.hotkey_launcher,
            self.suite_cfg.hotkey_desktop2,
            self.suite_cfg.hotkey_widget,
            self.suite_cfg.hotkey_dashboard,
        ];
        if existing
            .iter()
            .enumerate()
            .any(|(i, &b)| i != slot && b == candidate)
        {
            self.show_toast("Ця комбінація вже використовується іншим модулем Suite", true);
            return;
        }

        // Probe OS-level conflict via RegisterHotKey when changing Launcher or a non-same key
        if existing[slot] != candidate {
            unsafe {
                if slot == 0 {
                    let _ = UnregisterHotKey(self.hwnd, HOTKEY_LAUNCHER_ID);
                }
                let ok = RegisterHotKey(
                    self.hwnd,
                    HOTKEY_TEST_ID,
                    HOT_KEY_MODIFIERS(candidate.mods),
                    candidate.vk,
                )
                .is_ok();
                if ok {
                    let _ = UnregisterHotKey(self.hwnd, HOTKEY_TEST_ID);
                } else {
                    if slot == 0 {
                        self.apply_hotkey_registration();
                    }
                    self.show_toast(
                        format!("Комбінація {} зайнята іншою програмою!", format_hotkey(mods, vk)),
                        true,
                    );
                    return;
                }
            }
        }

        match slot {
            0 => self.suite_cfg.hotkey_launcher = candidate,
            1 => self.suite_cfg.hotkey_desktop2 = candidate,
            2 => self.suite_cfg.hotkey_widget = candidate,
            3 => self.suite_cfg.hotkey_dashboard = candidate,
            4 => self.suite_cfg.hotkey_pocket = candidate,
            _ => self.suite_cfg.hotkey_island = candidate,
        }
        self.recording_hotkey = None;
        self.suite_cfg.save();
        self.apply_hotkey_registration();
        broadcast_msg(MSG_SUITE_CONFIG_RELOAD, 0);
        self.show_toast(
            format!("Хоткей збережено: {}", format_hotkey(candidate.mods, candidate.vk)),
            false,
        );
    }

    fn show_window(&mut self) {
        self.reload_sub_configs();
        if !self.is_visible {
            self.backdrop.capture_monitor(primary_screen_bounds());
        }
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

                // Pixel-perfect rounded Frosted Glass backdrop blur
                let mut drew_blur = false;
                if self.suite_cfg.acrylic_blur_enabled {
                    let screen_card = RectI::new(
                        self.left + self.pad,
                        self.top + self.pad,
                        self.card_w,
                        self.card_h,
                    );
                    drew_blur = self.backdrop.draw_aligned(
                        &g,
                        card,
                        screen_card,
                        self.suite_cfg.acrylic_blur_opacity,
                    );
                }

                // Theme-synchronized glass shell (translucent frost tint when blur is active)
                let th = self.theme.clone();
                let (a_top, a_bot) = if drew_blur {
                    (165, 190)
                } else {
                    (246, 250)
                };
                let bg = LinearGradientBrush::new_i(
                    PointI::new(card.x, card.y),
                    PointI::new(card.right(), card.bottom()),
                    SuiteTheme::with_alpha(th.bg_top, a_top),
                    SuiteTheme::with_alpha(th.bg_bot, a_bot),
                );
                g.fill_rect_i(&bg, card);

                // Top-left & top-right theme ambient glow
                if let Some(gp1) = GraphicsPath::ellipse(
                    card.x - self.s(80.0),
                    card.y - self.s(90.0),
                    self.s(360.0),
                    self.s(240.0),
                ) {
                    if let Some(pgb) = PathGradientBrush::from_path(
                        &gp1,
                        SuiteTheme::with_alpha(th.accent1, 56),
                        Color::argb(0, th.accent1.r(), th.accent1.g(), th.accent1.b()),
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
                        SuiteTheme::with_alpha(th.accent2, 46),
                        Color::argb(0, th.accent2.r(), th.accent2.g(), th.accent2.b()),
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
                self.recording_in_scroll = false;
                self.draw_header(&g, RectI::new(card.x, card.y, card.width, header_h));

                // 2. Sidebar
                self.draw_sidebar(&g, sb_rect);

                // 3. Active Tab Content (scrollable clipped viewport)
                let content_r = RectI::new(
                    card.x + sidebar_w + self.s(22.0),
                    card.y + header_h + self.s(16.0),
                    card.width - sidebar_w - self.s(36.0),
                    card.height - header_h - self.s(30.0),
                );
                self.content_viewport = content_r;
                self.recording_in_scroll = true;

                let saved_clip = g.save();
                g.set_clip_rect(RectF::from_rect(content_r), COMBINE_MODE_INTERSECT);
                let draw_r = RectI::new(
                    content_r.x,
                    content_r.y - self.scroll_y,
                    content_r.width - self.s(10.0),
                    content_r.height,
                );
                let content_h = match self.active_tab {
                    0 => self.draw_tab_modules(&g, draw_r),
                    1 => self.draw_tab_desktop2(&g, draw_r),
                    2 => self.draw_tab_widget(&g, draw_r),
                    _ => self.draw_tab_dashboard(&g, draw_r),
                };
                g.restore(saved_clip);
                self.recording_in_scroll = false;

                self.max_scroll = (content_h - content_r.height).max(0);
                if self.scroll_y > self.max_scroll {
                    self.scroll_y = self.max_scroll;
                }

                // Sleek glass scrollbar when content overflows
                if self.max_scroll > 0 {
                    let sb_w = self.s(4.0).max(3);
                    let sb_x = content_r.right() - sb_w;
                    let track_r = RectI::new(sb_x, content_r.y, sb_w, content_r.height);
                    if let Some(tp) = GraphicsPath::round_rect(track_r, sb_w / 2) {
                        let tb = SolidBrush::new(Color::argb(30, 210, 198, 255));
                        g.fill_path(&tb, &tp);
                    }
                    let vis_ratio = (content_r.height as f64 / content_h.max(1) as f64).clamp(0.15, 1.0);
                    let thumb_h = ((content_r.height as f64 * vis_ratio).round() as i32).max(self.s(26.0));
                    let scroll_frac = self.scroll_y as f64 / self.max_scroll.max(1) as f64;
                    let thumb_y = content_r.y + (((content_r.height - thumb_h) as f64 * scroll_frac).round() as i32);
                    let thumb_r = RectI::new(sb_x, thumb_y, sb_w, thumb_h);
                    if let Some(hp) = GraphicsPath::round_rect(thumb_r, sb_w / 2) {
                        let hb = SolidBrush::new(SuiteTheme::with_alpha(th.accent1, 165));
                        g.fill_path(&hb, &hp);
                    }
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

                // Outer specular glass border (theme-synced)
                let rim = LinearGradientBrush::new_i(
                    PointI::new(card.x, card.y),
                    PointI::new(card.right(), card.bottom()),
                    th.rim_top,
                    th.rim_bot,
                );
                rim.set_blend(
                    &[th.rim_top, th.rim_mid, th.rim_mid, th.rim_bot],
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
            SuiteTheme::with_alpha(self.theme.accent1, 105),
            SuiteTheme::with_alpha(self.theme.accent2, 82),
        );
        let orb_pen = Pen::new(SuiteTheme::with_alpha(self.theme.rim_top, 200), 1.3);
        g.fill_ellipse_i(&orb_bg, orb);
        g.draw_ellipse_i(&orb_pen, orb);

        let cx = (orb.x + orb.width / 2) as f32;
        let cy = (orb.y + orb.height / 2) as f32;
        let rs = self.s(8.0) as f32;
        let ri = self.s(2.8) as f32;
        let star_b = SolidBrush::new(self.theme.accent2);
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
            let bb = SolidBrush::new(SuiteTheme::with_alpha(self.theme.accent1, 40));
            let bpen = Pen::new(SuiteTheme::with_alpha(self.theme.accent1, 110), 1.0);
            let bt = SolidBrush::new(Color::rgb(248, 194, 104));
            g.fill_path(&bb, &bp);
            g.draw_path(&bpen, &bp);
            g.draw_string(
                &format!("RUST v{}", APP_VERSION),
                &f_badge,
                &bt,
                RectF::from_rect(badge_r),
                &sf_c,
            );
        }

        // Running count pill
        let active_cnt = self.mod_alive.iter().filter(|&&x| x).count();
        let lang = self.lang();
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
                &format!(
                    "● {}: {} / 5",
                    tr(lang, "Активно", "Active"),
                    active_cnt
                ),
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

        self.push_hit(HitId::WinMinimize, r_min);
        self.push_hit(HitId::WinCloseToTray, r_close);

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
        let lang = self.lang();
        let tabs: [(&str, &str); 4] = [
            ("⚡", tr(lang, "Лаунчер і Модулі", "Launcher & Modules")),
            ("⊞", "Desktop 2.0"),
            ("♫", tr(lang, "Медіа Віджет", "Media Widget")),
            ("◈", tr(lang, "Control Center", "Control Centre")),
        ];

        let f_tab = Font::new("Segoe UI Semibold", 9.2);
        let f_glyph = Font::new("Segoe UI Symbol", 10.2);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, false);
        let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);

        let pad_x = self.s(12.0);
        let mut y = r.y + self.s(16.0);
        let item_h = self.s(40.0);

        for (i, &(glyph, label)) in tabs.iter().enumerate() {
            let tr = RectI::new(r.x + pad_x, y, r.width - pad_x * 2, item_h);
            self.push_hit(HitId::NavTab(i), tr);
            let active = self.active_tab == i;
            let hov = self.hover_hit == Some(HitId::NavTab(i));

            if active {
                if let Some(p) = GraphicsPath::round_rect(tr, self.s(10.0)) {
                    let bg = LinearGradientBrush::new_i(
                        PointI::new(tr.x, tr.y),
                        PointI::new(tr.right(), tr.bottom()),
                        SuiteTheme::with_alpha(self.theme.accent1, 58),
                        SuiteTheme::with_alpha(self.theme.accent2, 36),
                    );
                    let pen = Pen::new(SuiteTheme::with_alpha(self.theme.accent1, 128), 1.0);
                    g.fill_path(&bg, &p);
                    g.draw_path(&pen, &p);
                }
                let bar = SolidBrush::new(self.theme.accent1);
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
                self.theme.accent2
            } else {
                self.theme.text_sub
            });
            let tc = SolidBrush::new(if active {
                self.theme.text_main
            } else {
                self.theme.text_sub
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

    fn draw_tab_modules(&mut self, g: &Graphics, r: RectI) -> i32 {
        self.draw_section_heading(
            g,
            r.x,
            r.y,
            "Керування модулями Aether Suite",
            "Вмикай потрібні віджети, налаштовуй монітор, розмиття, хоткеї та профілі. Прокрути вниз для додаткових опцій.",
        );

        let lang = self.lang();
        let hk_d2 = format_hotkey(
            self.suite_cfg.hotkey_desktop2.mods,
            self.suite_cfg.hotkey_desktop2.vk,
        );
        let hk_wid = format_hotkey(
            self.suite_cfg.hotkey_widget.mods,
            self.suite_cfg.hotkey_widget.vk,
        );
        let hk_dash = format_hotkey(
            self.suite_cfg.hotkey_dashboard.mods,
            self.suite_cfg.hotkey_dashboard.vk,
        );
        let hk_pock = format_hotkey(
            self.suite_cfg.hotkey_pocket.mods,
            self.suite_cfg.hotkey_pocket.vk,
        );
        let d2_sub = format!(
            "{}  •  {}",
            hk_d2,
            tr(
                lang,
                "Верхній край екрана • Space Quick Look",
                "Top screen edge • Space Quick Look"
            )
        );
        let wid_sub = format!(
            "{}  •  {}",
            hk_wid,
            tr(
                lang,
                "Spotify / Браузери • Живі тексти ♪",
                "Spotify / Browsers • Live Lyrics ♪"
            )
        );
        let dash_sub = format!(
            "{}  •  {}",
            hk_dash,
            tr(
                lang,
                "Правий верхній кут • Wi-Fi / BT",
                "Top-right corner • Wi-Fi / BT"
            )
        );
        let hk_isl = format_hotkey(
            self.suite_cfg.hotkey_island.mods,
            self.suite_cfg.hotkey_island.vk,
        );
        let isl_sub = format!(
            "{}  •  {}",
            hk_isl,
            tr(
                lang,
                "Верхній центр • Зміна треку / BT",
                "Top centre • Track change / BT",
            )
        );
        let pock_sub = format!(
            "{}  •  {}",
            hk_pock,
            tr(
                lang,
                "Лівий край екрана • Drop Shelf",
                "Left screen edge • Drop Shelf"
            )
        );

        let cards: [(&str, &str, &str, bool); 5] = [
            (
                tr(
                    lang,
                    "Desktop 2.0 — Прозора шторка столу",
                    "Desktop 2.0 — Translucent Curtain",
                ),
                d2_sub.as_str(),
                tr(lang, "Відкрити", "Open"),
                self.suite_cfg.enable_desktop2,
            ),
            (
                tr(
                    lang,
                    "Aether Media Widget — Музичний плеєр",
                    "Aether Media Widget — Music Player",
                ),
                wid_sub.as_str(),
                tr(lang, "Показати", "Show"),
                self.suite_cfg.enable_widget,
            ),
            (
                tr(
                    lang,
                    "Aether Control Center — Панель керування",
                    "Aether Control Centre — Quick Panel",
                ),
                dash_sub.as_str(),
                tr(lang, "Відкрити", "Open"),
                self.suite_cfg.enable_dashboard,
            ),
            (
                tr(
                    lang,
                    "Aether Island — Динамічна капсула",
                    "Aether Island — Dynamic Pill",
                ),
                isl_sub.as_str(),
                tr(lang, "Активно", "Active"),
                self.suite_cfg.enable_island,
            ),
            (
                tr(
                    lang,
                    "Aether Pocket — Кишенька для файлів",
                    "Aether Pocket — Drop Shelf",
                ),
                pock_sub.as_str(),
                tr(lang, "Відкрити", "Open"),
                self.suite_cfg.enable_pocket,
            ),
        ];

        let mut y = r.y + self.s(50.0);
        let card_h = self.s(64.0);
        let f_name = Font::new("Segoe UI Semibold", 9.4);
        let f_sub = Font::new("Segoe UI", 7.8);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);

        for (i, &(title, sub, btn_lbl, enabled)) in cards.iter().enumerate() {
            let cr = RectI::new(r.x, y, r.width, card_h);
            self.draw_glass_card(g, cr, self.s(13.0));

            let alive = self.mod_alive[i];
            let dot_sz = self.s(9.0);
            let dot_r = RectI::new(
                cr.x + self.s(16.0),
                cr.y + self.s(15.0),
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
                    (cr.y + self.s(8.0)) as f32,
                    (cr.width - self.s(185.0)) as f32,
                    self.s(22.0) as f32,
                ),
                &sf_l,
            );

            let status_txt = if alive {
                tr(lang, "Активний", "Running")
            } else {
                tr(lang, "Зупинено", "Stopped")
            };
            let sb = SolidBrush::new(Color::rgb(168, 162, 198));
            g.draw_string(
                &format!("{}  •  {}", status_txt, sub),
                &f_sub,
                &sb,
                RectF::new(
                    (cr.x + self.s(32.0)) as f32,
                    (cr.y + self.s(31.0)) as f32,
                    (cr.width - self.s(185.0)) as f32,
                    self.s(22.0) as f32,
                ),
                &sf_l,
            );

            if i != 3 {
                let trig_r = RectI::new(
                    cr.right() - self.s(146.0),
                    cr.y + (cr.height - self.s(28.0)) / 2,
                    self.s(80.0),
                    self.s(28.0),
                );
                self.draw_pill_button(g, trig_r, HitId::TriggerModule(i), btn_lbl, false, false);
            }

            let sw_r = RectI::new(
                cr.right() - self.s(52.0),
                cr.y + (cr.height - self.s(20.0)) / 2,
                self.s(38.0),
                self.s(20.0),
            );
            self.draw_switch(g, sw_r, HitId::ToggleModule(i), enabled && alive);

            y += card_h + self.s(8.0);
        }

        // System integration & Multi-monitor + Single-Process card
        y += self.s(4.0);
        let sys_r = RectI::new(r.x, y, r.width, self.s(210.0));
        self.draw_glass_card(g, sys_r, self.s(13.0));

        self.draw_toggle_row(
            g,
            RectI::new(
                sys_r.x + self.s(14.0),
                sys_r.y + self.s(8.0),
                sys_r.width - self.s(28.0),
                self.s(34.0),
            ),
            "⚡  Автозапуск Aether Suite разом із Windows (тихий старт у треї)",
            self.autostart_on,
            HitId::ToggleAutostart,
        );
        self.draw_toggle_row(
            g,
            RectI::new(
                sys_r.x + self.s(14.0),
                sys_r.y + self.s(44.0),
                sys_r.width - self.s(28.0),
                self.s(34.0),
            ),
            &format!(
                "⌨  Глобальна гаряча клавіша Лаунчера ({})",
                format_hotkey(
                    self.suite_cfg.hotkey_launcher.mods,
                    self.suite_cfg.hotkey_launcher.vk
                )
            ),
            self.suite_cfg.launcher_hotkey_alt_a,
            HitId::ToggleLauncherHotkey,
        );
        self.draw_toggle_row(
            g,
            RectI::new(
                sys_r.x + self.s(14.0),
                sys_r.y + self.s(80.0),
                sys_r.width - self.s(28.0),
                self.s(34.0),
            ),
            "◈  Однопроцесний режим (Single-Process Mode — менше RAM)",
            self.suite_cfg.single_process_mode,
            HitId::ToggleSingleProcess,
        );

        // Target monitor selector row
        let mon_y = sys_r.y + self.s(120.0);
        let f_lbl = Font::new("Segoe UI", 8.9);
        let lb = SolidBrush::new(Color::rgb(235, 232, 246));
        g.draw_string(
            "▭  Цільовий монітор віджетів",
            &f_lbl,
            &lb,
            RectF::new(
                (sys_r.x + self.s(22.0)) as f32,
                mon_y as f32,
                self.s(220.0) as f32,
                self.s(30.0) as f32,
            ),
            &sf_l,
        );
        let mons = enumerate_monitors();
        let mon_label = if self.suite_cfg.target_monitor < 0 {
            "Активний (за курсором)".to_string()
        } else if let Some(m) = mons.get(self.suite_cfg.target_monitor as usize) {
            if m.is_primary {
                format!("Монітор {} (Основний)", m.index + 1)
            } else {
                format!("Монітор {} ({}×{})", m.index + 1, m.bounds.width, m.bounds.height)
            }
        } else {
            "Монітор 1 (Основний)".to_string()
        };
        self.draw_pill_button(
            g,
            RectI::new(
                sys_r.right() - self.s(214.0),
                mon_y,
                self.s(200.0),
                self.s(30.0),
            ),
            HitId::CycleTargetMonitor,
            &mon_label,
            false,
            false,
        );

        let btn_y = sys_r.y + self.s(164.0);
        let half_w = (sys_r.width - self.s(38.0)) / 2;
        self.draw_pill_button(
            g,
            RectI::new(sys_r.x + self.s(14.0), btn_y, half_w, self.s(32.0)),
            HitId::CreateDesktopShortcut,
            "✦  Створити ярлик на Столі",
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

        // Acrylic Backdrop Blur card
        y += sys_r.height + self.s(10.0);
        let blur_h = if self.suite_cfg.acrylic_blur_enabled {
            self.s(108.0)
        } else {
            self.s(52.0)
        };
        let blur_r = RectI::new(r.x, y, r.width, blur_h);
        self.draw_glass_card(g, blur_r, self.s(13.0));
        self.draw_toggle_row(
            g,
            RectI::new(
                blur_r.x + self.s(14.0),
                blur_r.y + self.s(8.0),
                blur_r.width - self.s(28.0),
                self.s(36.0),
            ),
            "✨  Розмиття фону (Frosted Glass Blur)",
            self.suite_cfg.acrylic_blur_enabled,
            HitId::ToggleAcrylicBlur,
        );
        if self.suite_cfg.acrylic_blur_enabled {
            let blur_pct =
                (((self.suite_cfg.acrylic_blur_opacity as f64 / 220.0) * 100.0).round() as i32)
                    .clamp(0, 100);
            let track = self.draw_labeled_slider(
                g,
                RectI::new(
                    blur_r.x + self.s(18.0),
                    blur_r.y + self.s(48.0),
                    blur_r.width - self.s(36.0),
                    self.s(50.0),
                ),
                "Сила розмиття скла",
                blur_pct,
                HitId::AcrylicSlider,
            );
            if matches!(self.drag_slider, DragSlider::AcrylicOpacity(_)) {
                self.drag_slider = DragSlider::AcrylicOpacity(track);
            }
        }

        // Custom Hotkeys card (all 6 modules)
        y += blur_r.height + self.s(10.0);
        let hk_r = RectI::new(r.x, y, r.width, self.s(194.0));
        self.draw_glass_card(g, hk_r, self.s(13.0));
        let f_hdr = Font::new("Segoe UI Semibold", 9.0);
        let hb = SolidBrush::new(Color::WHITE);
        g.draw_string(
            tr(
                lang,
                "Гарячі клавіші для всіх модулів (натисни, щоб записати нову)",
                "Hotkeys for all modules (click to record a new shortcut)",
            ),
            &f_hdr,
            &hb,
            RectF::new(
                (hk_r.x + self.s(16.0)) as f32,
                (hk_r.y + self.s(10.0)) as f32,
                (hk_r.width - self.s(105.0)) as f32,
                self.s(22.0) as f32,
            ),
            &sf_l,
        );
        self.draw_pill_button(
            g,
            RectI::new(hk_r.right() - self.s(86.0), hk_r.y + self.s(8.0), self.s(72.0), self.s(24.0)),
            HitId::ResetHotkeys,
            tr(lang, "Скинути", "Reset"),
            false,
            false,
        );

        let hk_defs = [
            (0usize, tr(lang, "Лаунчер", "Launcher"), self.suite_cfg.hotkey_launcher),
            (1usize, "Desktop 2.0", self.suite_cfg.hotkey_desktop2),
            (2usize, tr(lang, "Медіа Віджет", "Media Widget"), self.suite_cfg.hotkey_widget),
            (3usize, tr(lang, "Control Center", "Control Centre"), self.suite_cfg.hotkey_dashboard),
            (4usize, "Aether Pocket", self.suite_cfg.hotkey_pocket),
            (5usize, "Aether Island", self.suite_cfg.hotkey_island),
        ];
        let cell_w = (hk_r.width - self.s(38.0)) / 2;
        for (idx, lbl, bind) in hk_defs {
            let col = (idx % 2) as i32;
            let row = (idx / 2) as i32;
            let cx = hk_r.x + self.s(14.0) + col * (cell_w + self.s(10.0));
            let cy = hk_r.y + self.s(42.0) + row * self.s(46.0);
            let is_rec = self.recording_hotkey == Some(idx);
            let btn_txt = if is_rec {
                tr(lang, "Натисни клавішу…", "Press a key…").to_string()
            } else {
                format!("{}:  {}", lbl, format_hotkey(bind.mods, bind.vk))
            };
            self.draw_pill_button(
                g,
                RectI::new(cx, cy, cell_w, self.s(36.0)),
                HitId::RecordHotkey(idx),
                &btn_txt,
                is_rec,
                false,
            );
        }

        // Profiles Export / Import card
        y += hk_r.height + self.s(10.0);
        let prof_r = RectI::new(r.x, y, r.width, self.s(84.0));
        self.draw_glass_card(g, prof_r, self.s(13.0));
        g.draw_string(
            tr(
                lang,
                "Профілі налаштувань (експорт / імпорт усіх конфігів в 1 клік)",
                "Settings Profiles (1-click export / import of all configs)",
            ),
            &f_hdr,
            &hb,
            RectF::new(
                (prof_r.x + self.s(16.0)) as f32,
                (prof_r.y + self.s(10.0)) as f32,
                (prof_r.width - self.s(32.0)) as f32,
                self.s(20.0) as f32,
            ),
            &sf_l,
        );
        let pb_w = (prof_r.width - self.s(38.0)) / 2;
        self.draw_pill_button(
            g,
            RectI::new(prof_r.x + self.s(14.0), prof_r.y + self.s(38.0), pb_w, self.s(32.0)),
            HitId::ExportProfile,
            tr(lang, "↗  Експорт профілю (.json)", "↗  Export Profile (.json)"),
            true,
            false,
        );
        self.draw_pill_button(
            g,
            RectI::new(
                prof_r.x + self.s(24.0) + pb_w,
                prof_r.y + self.s(38.0),
                pb_w,
                self.s(32.0),
            ),
            HitId::ImportProfile,
            tr(lang, "↙  Імпорт профілю (.json)", "↙  Import Profile (.json)"),
            false,
            false,
        );

        // Language (uk / en-GB) & GitHub Releases Auto-Updater card
        y += prof_r.height + self.s(10.0);
        let upd_r = RectI::new(r.x, y, r.width, self.s(118.0));
        self.draw_glass_card(g, upd_r, self.s(13.0));
        g.draw_string(
            tr(
                lang,
                "Мова інтерфейсу та автооновлення (GitHub Releases)",
                "Interface Language & Auto-Updater (GitHub Releases)",
            ),
            &f_hdr,
            &hb,
            RectF::new(
                (upd_r.x + self.s(16.0)) as f32,
                (upd_r.y + self.s(10.0)) as f32,
                (upd_r.width - self.s(32.0)) as f32,
                self.s(20.0) as f32,
            ),
            &sf_l,
        );
        let lang_lbl = format!("{}:  {}", tr(lang, "Мова", "Language"), lang.display_name());
        self.draw_pill_button(
            g,
            RectI::new(upd_r.x + self.s(14.0), upd_r.y + self.s(36.0), pb_w, self.s(32.0)),
            HitId::ToggleLanguage,
            &lang_lbl,
            false,
            false,
        );
        let has_newer = self.update_info.as_ref().map(|u| u.is_newer).unwrap_or(false);
        if has_newer {
            let tag = self
                .update_info
                .as_ref()
                .map(|u| u.tag_name.as_str())
                .unwrap_or("new");
            self.draw_pill_button(
                g,
                RectI::new(upd_r.x + self.s(24.0) + pb_w, upd_r.y + self.s(36.0), pb_w, self.s(32.0)),
                HitId::ApplyUpdate,
                &format!("↓  {} ({})", tr(lang, "Оновити зараз", "Update Now"), tag),
                true,
                false,
            );
        } else {
            self.draw_pill_button(
                g,
                RectI::new(upd_r.x + self.s(24.0) + pb_w, upd_r.y + self.s(36.0), pb_w, self.s(32.0)),
                HitId::CheckUpdate,
                if self.update_checking {
                    tr(lang, "Перевірка...", "Checking...")
                } else {
                    tr(lang, "↻  Перевірити оновлення", "↻  Check for Updates")
                },
                false,
                false,
            );
        }
        let st_line = if self.update_status.is_empty() {
            format!(
                "{}: v{}  •  github.com/domrobo/Widgets",
                tr(lang, "Поточна версія", "Current version"),
                APP_VERSION
            )
        } else {
            self.update_status.clone()
        };
        let sub_b = SolidBrush::new(Color::rgb(168, 162, 198));
        g.draw_string(
            &st_line,
            &f_sub,
            &sub_b,
            RectF::new(
                (upd_r.x + self.s(16.0)) as f32,
                (upd_r.y + self.s(78.0)) as f32,
                (upd_r.width - self.s(32.0)) as f32,
                self.s(24.0) as f32,
            ),
            &sf_l,
        );

        (upd_r.bottom() - r.y) + self.s(24.0)
    }

    // --- Tab 1: Desktop 2.0 Settings ---

    fn draw_tab_desktop2(&mut self, g: &Graphics, r: RectI) -> i32 {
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
            self.push_hit(HitId::D2Swatch(tid), cr);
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
        (y + self.s(36.0) - r.y) + self.s(20.0)
    }

    // --- Tab 2: Media Widget Settings ---

    fn draw_tab_widget(&mut self, g: &Graphics, r: RectI) -> i32 {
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
            "◎  Показати / Сховати",
            false,
            false,
        );
        (y + self.s(38.0) - r.y) + self.s(20.0)
    }

    // --- Tab 3: Control Center & Visual Themes ---

    fn draw_tab_dashboard(&mut self, g: &Graphics, r: RectI) -> i32 {
        self.draw_section_heading(
            g,
            r.x,
            r.y,
            "Control Center та Оформлення системи",
            "Обери живу тему панелі керування (Alt + S) або застосуй фірмовий стиль для VS Code.",
        );

        let live_themes = load_all_themes_with_adaptive();
        let auto_swatch1 = live_themes[0].swatch_color;
        let auto_swatch2 = SuiteTheme::with_alpha(live_themes[0].accent2, 255);

        let themes: [(&str, &str, Color); 6] = [
            (
                "Авто (шпалери)",
                "Адаптивна з Wallpaper Engine",
                auto_swatch1,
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
            self.push_hit(HitId::DashSelectTheme(i), tr);

            let active = self.dash_cfg.theme_index == i;
            let hov = self.hover_hit == Some(HitId::DashSelectTheme(i));

            if let Some(p) = GraphicsPath::round_rect(tr, self.s(12.0)) {
                if active && i == 0 {
                    let bg = LinearGradientBrush::new_i(
                        PointI::new(tr.x, tr.y),
                        PointI::new(tr.right(), tr.bottom()),
                        SuiteTheme::with_alpha(auto_swatch1, 56),
                        SuiteTheme::with_alpha(auto_swatch2, 42),
                    );
                    let pen_g = LinearGradientBrush::new_i(
                        PointI::new(tr.x, tr.y),
                        PointI::new(tr.right(), tr.bottom()),
                        auto_swatch1,
                        auto_swatch2,
                    );
                    let pen = Pen::from_brush(&pen_g, 1.6);
                    g.fill_path(&bg, &p);
                    g.draw_path(&pen, &p);
                } else {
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
            }

            let orb_d = self.s(22.0);
            let orb_r = RectI::new(
                tr.x + self.s(14.0),
                tr.y + (tr.height - orb_d) / 2,
                orb_d,
                orb_d,
            );
            if i == 0 {
                let ob = LinearGradientBrush::new_i(
                    PointI::new(orb_r.x, orb_r.y),
                    PointI::new(orb_r.right(), orb_r.bottom()),
                    auto_swatch1,
                    auto_swatch2,
                );
                g.fill_ellipse_i(&ob, orb_r);
            } else {
                let ob = SolidBrush::new(swatch);
                g.fill_ellipse_i(&ob, orb_r);
            }
            let open = Pen::new(Color::argb(180, 255, 255, 255), 1.2);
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

        // Weather city selector card (Open-Meteo)
        y += 3 * (row_h + gap) + self.s(6.0);
        let w_r = RectI::new(r.x, y, r.width, self.s(82.0));
        self.draw_glass_card(g, w_r, self.s(13.0));
        let lbl_b = SolidBrush::new(Color::rgb(228, 224, 244));
        g.draw_string(
            "Місто для погоди Open-Meteo (залиш порожнім для автовизначення по IP):",
            &f_s,
            &lbl_b,
            RectF::new(
                (w_r.x + self.s(14.0)) as f32,
                (w_r.y + self.s(8.0)) as f32,
                (w_r.width - self.s(28.0)) as f32,
                self.s(20.0) as f32,
            ),
            &sf_l,
        );
        let btn_save_w = self.s(92.0);
        let btn_auto_w = self.s(74.0);
        let inp_w = w_r.width - self.s(44.0) - btn_save_w - btn_auto_w;
        let inp_r = RectI::new(w_r.x + self.s(14.0), w_r.y + self.s(36.0), inp_w, self.s(32.0));
        self.push_hit(HitId::DashEditCity, inp_r);
        if let Some(ip) = GraphicsPath::round_rect(inp_r, self.s(8.0)) {
            let ib = SolidBrush::new(if self.editing_city {
                Color::argb(235, 16, 14, 28)
            } else {
                Color::argb(175, 10, 9, 18)
            });
            let ipen = Pen::new(
                if self.editing_city {
                    Color::rgb(245, 179, 82)
                } else {
                    Color::argb(72, 210, 198, 255)
                },
                if self.editing_city { 1.5 } else { 1.0 },
            );
            g.fill_path(&ib, &ip);
            g.draw_path(&ipen, &ip);
        }
        let f_inp = Font::new("Segoe UI", 8.8);
        let shown_city = if self.editing_city {
            format!("{}│", self.city_input_buf)
        } else if self.dash_cfg.weather_city.is_empty() {
            "Автовизначення за IP (натисни, щоб ввести місто)".to_string()
        } else {
            self.dash_cfg.weather_city.clone()
        };
        let inp_col = SolidBrush::new(
            if self.editing_city || !self.dash_cfg.weather_city.is_empty() {
                Color::WHITE
            } else {
                Color::rgb(148, 142, 176)
            },
        );
        g.draw_string(
            &shown_city,
            &f_inp,
            &inp_col,
            RectF::new(
                (inp_r.x + self.s(10.0)) as f32,
                inp_r.y as f32,
                (inp_r.width - self.s(20.0)) as f32,
                inp_r.height as f32,
            ),
            &sf_l,
        );
        self.draw_pill_button(
            g,
            RectI::new(inp_r.right() + self.s(8.0), inp_r.y, btn_save_w, self.s(32.0)),
            HitId::DashSaveCity,
            "✓ Зберегти",
            true,
            false,
        );
        self.draw_pill_button(
            g,
            RectI::new(
                inp_r.right() + self.s(16.0) + btn_save_w,
                inp_r.y,
                btn_auto_w,
                self.s(32.0),
            ),
            HitId::DashClearCity,
            "Авто IP",
            false,
            false,
        );

        // VS Code & Wallpaper extras card
        y += w_r.height + self.s(10.0);
        let ex_r = RectI::new(r.x, y, r.width, self.s(108.0));
        self.draw_glass_card(g, ex_r, self.s(13.0));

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
            tr(
                self.lang(),
                "▤  Відкрити папку інтерактивних WebGL-шпалер Aether Nocturne",
                "▤  Open Aether Nocturne WebGL Wallpaper Folder",
            ),
            false,
            false,
        );

        // Ecosystem Palette Synchronisation card
        let lang = self.lang();
        y += ex_r.height + self.s(10.0);
        let eco_r = RectI::new(r.x, y, r.width, self.s(146.0));
        self.draw_glass_card(g, eco_r, self.s(13.0));
        let f_hdr = Font::new("Segoe UI Semibold", 8.8);
        let hb = SolidBrush::new(Color::rgb(236, 232, 248));
        g.draw_string(
            tr(
                lang,
                "Повна синхронізація палітри зі шпалерами Wallpaper Engine:",
                "Full Ecosystem Palette Synchronisation with Wallpaper Engine:",
            ),
            &f_hdr,
            &hb,
            RectF::new(
                (eco_r.x + self.s(14.0)) as f32,
                (eco_r.y + self.s(8.0)) as f32,
                (eco_r.width - self.s(28.0)) as f32,
                self.s(20.0) as f32,
            ),
            &sf_l,
        );
        self.draw_toggle_row(
            g,
            RectI::new(eco_r.x + self.s(14.0), eco_r.y + self.s(32.0), eco_r.width - self.s(28.0), self.s(34.0)),
            tr(lang, "Системний акцентний колір Windows 11 (DWM)", "Windows 11 System Accent Colour (DWM)"),
            self.suite_cfg.sync_windows_accent,
            HitId::ToggleSyncWinAccent,
        );
        self.draw_toggle_row(
            g,
            RectI::new(eco_r.x + self.s(14.0), eco_r.y + self.s(68.0), eco_r.width - self.s(28.0), self.s(34.0)),
            tr(lang, "Кольорова схема Windows Terminal (Aether Sync)", "Windows Terminal Colour Scheme (Aether Sync)"),
            self.suite_cfg.sync_terminal_palette,
            HitId::ToggleSyncTerminal,
        );
        self.draw_toggle_row(
            g,
            RectI::new(eco_r.x + self.s(14.0), eco_r.y + self.s(104.0), eco_r.width - self.s(28.0), self.s(34.0)),
            tr(lang, "Акцентна підсвітка VS Code (workbench.colorCustomizations)", "VS Code Accent Highlights (workbench.colorCustomizations)"),
            self.suite_cfg.sync_vscode_palette,
            HitId::ToggleSyncVsCode,
        );

        // Control Center Block Builder card (toggle visibility & reorder ↑/↓)
        y += eco_r.height + self.s(10.0);
        let blk_count = self.dash_cfg.blocks.len() as i32;
        let row_h_b = self.s(32.0);
        let bld_h = self.s(76.0) + blk_count * row_h_b;
        let bld_r = RectI::new(r.x, y, r.width, bld_h);
        self.draw_glass_card(g, bld_r, self.s(13.0));
        g.draw_string(
            tr(
                lang,
                "Конструктор блоків Control Center (порядок ↑/↓ та видимість):",
                "Control Centre Block Builder (order ↑/↓ & visibility):",
            ),
            &f_hdr,
            &hb,
            RectF::new(
                (bld_r.x + self.s(14.0)) as f32,
                (bld_r.y + self.s(8.0)) as f32,
                (bld_r.width - self.s(28.0)) as f32,
                self.s(20.0) as f32,
            ),
            &sf_l,
        );
        self.draw_toggle_row(
            g,
            RectI::new(bld_r.x + self.s(14.0), bld_r.y + self.s(32.0), bld_r.width - self.s(28.0), self.s(34.0)),
            tr(lang, "Погода в заголовку панелі (Open-Meteo)", "Header Weather Pill (Open-Meteo)"),
            self.dash_cfg.show_weather_pill,
            HitId::DashToggleWeatherPill,
        );

        let f_blk = Font::new("Segoe UI", 8.6);
        let blk_tb = SolidBrush::new(Color::rgb(232, 228, 246));
        let mut by_row = bld_r.y + self.s(70.0);
        let blocks_snap = self.dash_cfg.blocks.clone();
        for (i, blk) in blocks_snap.iter().enumerate() {
            let rr = RectI::new(bld_r.x + self.s(14.0), by_row, bld_r.width - self.s(28.0), row_h_b - self.s(3.0));
            let title = dash_block_title(lang, &blk.id);
            g.draw_string(
                &format!("{}.  {}", i + 1, title),
                &f_blk,
                &blk_tb,
                RectF::new(
                    (rr.x + self.s(8.0)) as f32,
                    rr.y as f32,
                    (rr.width - self.s(128.0)) as f32,
                    rr.height as f32,
                ),
                &sf_l,
            );
            let up_r = RectI::new(rr.right() - self.s(112.0), rr.y + self.s(2.0), self.s(26.0), rr.height - self.s(4.0));
            let dn_r = RectI::new(rr.right() - self.s(82.0), rr.y + self.s(2.0), self.s(26.0), rr.height - self.s(4.0));
            self.draw_pill_button(g, up_r, HitId::DashMoveBlock(i, -1), "↑", false, false);
            self.draw_pill_button(g, dn_r, HitId::DashMoveBlock(i, 1), "↓", false, false);
            let sw_r = RectI::new(rr.right() - self.s(44.0), rr.y + (rr.height - self.s(18.0)) / 2, self.s(36.0), self.s(18.0));
            self.draw_switch(g, sw_r, HitId::DashToggleBlock(i), blk.enabled);
            by_row += row_h_b;
        }

        (bld_r.bottom() - r.y) + self.s(24.0)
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
                SuiteTheme::with_alpha(self.theme.sub_top, 36),
                SuiteTheme::with_alpha(self.theme.sub_bot, 16),
            );
            let pen = Pen::new(SuiteTheme::with_alpha(self.theme.sub_rim, 58), 1.0);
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
        self.push_hit(id, r);
        let hov = self.hover_hit == Some(id);

        if let Some(p) = GraphicsPath::round_rect(r, self.s(9.0)) {
            let bg_col = if danger {
                if hov {
                    Color::argb(72, 244, 63, 94)
                } else {
                    Color::argb(32, 244, 63, 94)
                }
            } else if accent {
                SuiteTheme::with_alpha(self.theme.accent1, if hov { 95 } else { 58 })
            } else if hov {
                Color::argb(46, 255, 255, 255)
            } else {
                SuiteTheme::with_alpha(self.theme.sub_top, 26)
            };

            let rim_col = if danger {
                Color::argb(135, 251, 113, 133)
            } else if accent {
                SuiteTheme::with_alpha(self.theme.accent1, 170)
            } else {
                SuiteTheme::with_alpha(self.theme.sub_rim, 72)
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
            self.theme.accent2
        } else {
            self.theme.text_main
        };
        let tb = SolidBrush::new(txt_col);
        g.draw_string(label, &f, &tb, RectF::from_rect(r), &sf);
    }

    fn draw_switch(&mut self, g: &Graphics, r: RectI, id: HitId, on: bool) {
        self.push_hit(id, r);
        if let Some(p) = GraphicsPath::round_rect(r, r.height / 2) {
            let b = SolidBrush::new(if on {
                self.theme.accent1
            } else {
                SuiteTheme::with_alpha(self.theme.sub_rim, 62)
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
            SuiteTheme::with_alpha(self.theme.bg_bot, 255)
        } else {
            self.theme.text_main
        });
        g.fill_ellipse_i(&kb, RectI::new(kx, r.y + self.s(2.0), kd, kd));
    }

    fn draw_toggle_row(&mut self, g: &Graphics, r: RectI, label: &str, on: bool, id: HitId) {
        self.push_hit(id, r);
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
                self.theme.accent1
            } else {
                SuiteTheme::with_alpha(self.theme.sub_rim, 62)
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
            SuiteTheme::with_alpha(self.theme.bg_bot, 255)
        } else {
            self.theme.text_main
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

        let tb = SolidBrush::new(self.theme.text_main);
        let vb = SolidBrush::new(self.theme.accent2);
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
        self.push_hit(id, hit_rect);

        if let Some(tp) = GraphicsPath::round_rect(track, th / 2) {
            let tr_b = SolidBrush::new(Color::argb(50, 210, 195, 255));
            g.fill_path(&tr_b, &tp);
        }

        let fw = ((track.width as f64 * (pct as f64 / 100.0)).round() as i32).max(th);
        if let Some(fp) = GraphicsPath::round_rect(RectI::new(track.x, ty, fw, th), th / 2) {
            let fb = LinearGradientBrush::new_i(
                PointI::new(track.x, ty),
                PointI::new(track.right(), ty),
                self.theme.accent1,
                self.theme.accent2,
            );
            g.fill_path(&fb, &fp);
        }

        let td = self.s(15.0);
        let tx = track.x + (((track.width - td) as f64 * (pct as f64 / 100.0)).round() as i32);
        let thumb = RectI::new(tx, ty + (th - td) / 2, td, td);
        let th_b = SolidBrush::new(Color::WHITE);
        let th_p = Pen::new(self.theme.accent1, 1.8);
        g.fill_ellipse_i(&th_b, thumb);
        g.draw_ellipse_i(&th_p, thumb);

        track
    }

    // --- Interaction Logic ---

    fn hit_at(&self, pt: PointI) -> Option<(HitId, RectI)> {
        let in_vp = self.content_viewport.contains_pt(pt);
        for hz in self.hit_zones.iter().rev() {
            if hz.in_scroll_view && !in_vp {
                continue;
            }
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
            DragSlider::AcrylicOpacity(track) => {
                if track.width <= 0 {
                    return;
                }
                let ratio = (((mx - track.x) as f64) / (track.width as f64)).clamp(0.0, 1.0);
                let op = ((ratio * 220.0).round() as i32).clamp(0, 220) as u8;
                if self.suite_cfg.acrylic_blur_opacity != op {
                    self.suite_cfg.acrylic_blur_opacity = op;
                    self.suite_cfg.save();
                    self.apply_blur_now();
                    broadcast_msg(MSG_SUITE_CONFIG_RELOAD, 0);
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
                self.scroll_y = 0;
                self.recording_hotkey = None;
                self.editing_city = false;
                self.reload_sub_configs();
                self.render();
            }
            HitId::StartAllModules => {
                self.suite_cfg.enable_desktop2 = true;
                self.suite_cfg.enable_widget = true;
                self.suite_cfg.enable_dashboard = true;
                self.suite_cfg.enable_island = true;
                self.suite_cfg.enable_pocket = true;
                self.suite_cfg.save();
                sync_modules_with_config(&self.suite_cfg);
                self.mod_alive = [true; 5];
                self.show_toast(
                    tr(
                        self.lang(),
                        "Усі 5 модулів Aether Suite запущено!",
                        "All 5 Aether Suite modules started!",
                    ),
                    false,
                );
            }
            HitId::StopAllModules => {
                self.suite_cfg.enable_desktop2 = false;
                self.suite_cfg.enable_widget = false;
                self.suite_cfg.enable_dashboard = false;
                self.suite_cfg.enable_island = false;
                self.suite_cfg.enable_pocket = false;
                self.suite_cfg.save();
                stop_all_modules();
                self.mod_alive = [false; 5];
                self.show_toast(
                    tr(self.lang(), "Фонові модулі зупинено", "Background modules stopped"),
                    false,
                );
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
                    2 => SuiteModule::Dashboard,
                    3 => SuiteModule::Island,
                    _ => SuiteModule::Pocket,
                };
                let turn_on = !self.mod_alive[idx];
                match idx {
                    0 => self.suite_cfg.enable_desktop2 = turn_on,
                    1 => self.suite_cfg.enable_widget = turn_on,
                    2 => self.suite_cfg.enable_dashboard = turn_on,
                    3 => self.suite_cfg.enable_island = turn_on,
                    _ => self.suite_cfg.enable_pocket = turn_on,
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
                    2 => SuiteModule::Dashboard,
                    3 => SuiteModule::Island,
                    _ => SuiteModule::Pocket,
                };
                match idx {
                    0 => self.suite_cfg.enable_desktop2 = true,
                    1 => self.suite_cfg.enable_widget = true,
                    2 => self.suite_cfg.enable_dashboard = true,
                    3 => self.suite_cfg.enable_island = true,
                    _ => self.suite_cfg.enable_pocket = true,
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
            HitId::ToggleSingleProcess => {
                self.suite_cfg.single_process_mode = !self.suite_cfg.single_process_mode;
                self.suite_cfg.save();
                stop_all_modules();
                std::thread::sleep(std::time::Duration::from_millis(160));
                sync_modules_with_config(&self.suite_cfg);
                let _ = self.refresh_live_states();
                self.show_toast(
                    if self.suite_cfg.single_process_mode {
                        "Однопроцесний режим увімкнено (усі модулі в одному AetherSuite.exe)"
                    } else {
                        "Мультипроцесний режим увімкнено (ізольовані процеси модулів)"
                    },
                    false,
                );
            }
            HitId::ToggleLanguage => {
                let next = self.lang().toggle();
                self.suite_cfg.language = next.code().to_string();
                self.suite_cfg.save();
                broadcast_suite_reload_all();
                self.show_toast(
                    format!(
                        "{}: {}",
                        tr(next, "Мову змінено", "Language changed"),
                        next.display_name()
                    ),
                    false,
                );
            }
            HitId::CheckUpdate => {
                if self.update_checking {
                    return;
                }
                self.update_checking = true;
                self.update_status = tr(
                    self.lang(),
                    "Перевірка GitHub Releases...",
                    "Checking GitHub Releases...",
                )
                .to_string();
                self.render();
                let slot = Arc::clone(&self.update_slot);
                let hwnd_val = self.hwnd.0 as isize;
                std::thread::spawn(move || {
                    let res = check_github_release();
                    if let Ok(mut g) = slot.lock() {
                        *g = Some(res);
                    }
                    unsafe {
                        let _ = PostMessageW(
                            HWND(hwnd_val as *mut std::ffi::c_void),
                            WM_APP_UPDATE_RES,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                });
            }
            HitId::ApplyUpdate => {
                let Some(info) = self.update_info.clone() else {
                    return;
                };
                if let Some(url) = info.exe_download_url {
                    self.show_toast(
                        tr(
                            self.lang(),
                            "Завантаження оновлення AetherSuite.exe...",
                            "Downloading AetherSuite.exe update...",
                        ),
                        false,
                    );
                    std::thread::spawn(move || {
                        let _ = download_and_apply_update(&url);
                    });
                } else {
                    shell_open_uri(&info.html_url);
                }
            }
            HitId::ToggleAcrylicBlur => {
                self.suite_cfg.acrylic_blur_enabled = !self.suite_cfg.acrylic_blur_enabled;
                self.suite_cfg.save();
                self.apply_blur_now();
                broadcast_msg(MSG_SUITE_CONFIG_RELOAD, 0);
                self.show_toast(
                    if self.suite_cfg.acrylic_blur_enabled {
                        "Апаратне розмиття фону (DWM Acrylic) увімкнено"
                    } else {
                        "Апаратне розмиття фону вимкнено"
                    },
                    false,
                );
            }
            HitId::AcrylicSlider => {
                let track = RectI::new(
                    hit_rect.x + self.s(6.0),
                    hit_rect.y + self.s(10.0),
                    hit_rect.width - self.s(12.0),
                    hit_rect.height - self.s(20.0),
                );
                self.drag_slider = DragSlider::AcrylicOpacity(track);
                unsafe {
                    let _ = SetCapture(self.hwnd);
                }
                self.apply_slider_drag(pt.x);
            }
            HitId::CycleTargetMonitor => {
                let mons = enumerate_monitors();
                let count = mons.len().max(1) as i32;
                // Cycle: -1 (cursor) -> 0 -> 1 -> ... -> count-1 -> -1
                let next = if self.suite_cfg.target_monitor < 0 {
                    0
                } else if self.suite_cfg.target_monitor + 1 < count {
                    self.suite_cfg.target_monitor + 1
                } else {
                    -1
                };
                self.suite_cfg.target_monitor = next;
                self.suite_cfg.save();
                broadcast_msg(MSG_SUITE_CONFIG_RELOAD, 0);
                let msg = if next < 0 {
                    "Монітор: автоматично за активним курсором".to_string()
                } else {
                    format!("Цільовий монітор: Монітор {}", next + 1)
                };
                self.show_toast(msg, false);
            }
            HitId::RecordHotkey(slot) => {
                self.editing_city = false;
                if self.recording_hotkey == Some(slot) {
                    self.recording_hotkey = None;
                } else {
                    self.recording_hotkey = Some(slot);
                }
                self.render();
            }
            HitId::ResetHotkeys => {
                let def = SuiteConfig::default();
                self.suite_cfg.hotkey_launcher = def.hotkey_launcher;
                self.suite_cfg.hotkey_desktop2 = def.hotkey_desktop2;
                self.suite_cfg.hotkey_widget = def.hotkey_widget;
                self.suite_cfg.hotkey_dashboard = def.hotkey_dashboard;
                self.suite_cfg.hotkey_pocket = def.hotkey_pocket;
                self.suite_cfg.hotkey_island = def.hotkey_island;
                self.recording_hotkey = None;
                self.suite_cfg.save();
                self.apply_hotkey_registration();
                broadcast_msg(MSG_SUITE_CONFIG_RELOAD, 0);
                self.show_toast(
                    tr(
                        self.lang(),
                        "Усі гарячі клавіші скинуто до стандартних",
                        "All hotkeys reset to defaults",
                    ),
                    false,
                );
            }
            HitId::ExportProfile => {
                if let Some(path) = pick_save_profile_path(self.hwnd) {
                    let prof = SuiteProfile::capture_current();
                    match prof.export_to(&path) {
                        Ok(()) => self.show_toast("Профіль успішно експортовано!", false),
                        Err(e) => self.show_toast(format!("Помилка експорту: {}", e), true),
                    }
                }
            }
            HitId::ImportProfile => {
                if let Some(path) = pick_open_profile_path(self.hwnd) {
                    match SuiteProfile::import_from(&path) {
                        Ok(_) => {
                            self.reload_sub_configs();
                            self.apply_hotkey_registration();
                            self.apply_blur_now();
                            broadcast_suite_reload_all();
                            self.show_toast("Профіль імпортовано та застосовано!", false);
                        }
                        Err(e) => self.show_toast(format!("Помилка імпорту: {}", e), true),
                    }
                }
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
                self.theme = load_active_theme();
                broadcast_msg(MSG_DASHBOARD_RELOAD, 0);
                broadcast_theme_sync();
                let msg = tr(
                    self.lang(),
                    "Тему синхронізовано на всіх віджетах",
                    "Theme synced across all widgets",
                );
                self.show_toast(msg, false);
            }
            HitId::DashEditCity => {
                self.recording_hotkey = None;
                self.editing_city = true;
                self.city_input_buf = self.dash_cfg.weather_city.clone();
                self.render();
            }
            HitId::DashSaveCity => {
                let city = if self.editing_city {
                    self.city_input_buf.trim().to_string()
                } else {
                    self.dash_cfg.weather_city.trim().to_string()
                };
                self.editing_city = false;
                self.dash_cfg.weather_city = city.clone();
                self.dash_cfg.save();
                broadcast_msg(MSG_DASHBOARD_RELOAD, 0);
                if city.is_empty() {
                    self.show_toast("Погода: автовизначення за IP", false);
                } else {
                    self.show_toast(format!("Місто погоди збережено: {}", city), false);
                }
            }
            HitId::DashClearCity => {
                self.editing_city = false;
                self.city_input_buf.clear();
                self.dash_cfg.weather_city.clear();
                self.dash_cfg.save();
                broadcast_msg(MSG_DASHBOARD_RELOAD, 0);
                self.show_toast("Погода перемкнута на автовизначення за IP", false);
            }
            HitId::DashToggleWeatherPill => {
                self.dash_cfg.show_weather_pill = !self.dash_cfg.show_weather_pill;
                self.dash_cfg.save();
                broadcast_msg(MSG_DASHBOARD_RELOAD, 0);
                self.render();
            }
            HitId::DashToggleBlock(idx) => {
                if let Some(blk) = self.dash_cfg.blocks.get_mut(idx) {
                    blk.enabled = !blk.enabled;
                    self.dash_cfg.save();
                    broadcast_msg(MSG_DASHBOARD_RELOAD, 0);
                    self.render();
                }
            }
            HitId::DashMoveBlock(idx, delta) => {
                let len = self.dash_cfg.blocks.len();
                let target = (idx as i32 + delta).clamp(0, (len as i32 - 1).max(0)) as usize;
                if idx < len && target < len && idx != target {
                    self.dash_cfg.blocks.swap(idx, target);
                    self.dash_cfg.save();
                    broadcast_msg(MSG_DASHBOARD_RELOAD, 0);
                    self.render();
                }
            }
            HitId::ToggleSyncWinAccent => {
                self.suite_cfg.sync_windows_accent = !self.suite_cfg.sync_windows_accent;
                self.suite_cfg.save();
                broadcast_msg(MSG_SUITE_CONFIG_RELOAD, 0);
                self.render();
            }
            HitId::ToggleSyncTerminal => {
                self.suite_cfg.sync_terminal_palette = !self.suite_cfg.sync_terminal_palette;
                self.suite_cfg.save();
                broadcast_msg(MSG_SUITE_CONFIG_RELOAD, 0);
                self.render();
            }
            HitId::ToggleSyncVsCode => {
                self.suite_cfg.sync_vscode_palette = !self.suite_cfg.sync_vscode_palette;
                self.suite_cfg.save();
                broadcast_msg(MSG_SUITE_CONFIG_RELOAD, 0);
                self.render();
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
        WM_APP_UPDATE_RES => {
            with_app(|app| {
                app.update_checking = false;
                let res = app.update_slot.lock().ok().and_then(|mut g| g.take());
                let lang = app.lang();
                match res {
                    Some(Ok(info)) => {
                        if info.is_newer {
                            app.update_status = format!(
                                "{}: {} ({})",
                                tr(lang, "Доступне оновлення", "Update available"),
                                info.tag_name,
                                tr(lang, "натисни «Оновити зараз»", "click 'Update Now'")
                            );
                        } else {
                            app.update_status = format!(
                                "{} (v{} — {})",
                                tr(lang, "Встановлено останню версію", "Up to date"),
                                APP_VERSION,
                                info.tag_name
                            );
                        }
                        app.update_info = Some(info);
                    }
                    Some(Err(err)) => {
                        app.update_status = format!(
                            "{}: {}",
                            tr(lang, "Оновлення", "Updater"),
                            err
                        );
                    }
                    None => {}
                }
                if app.is_visible {
                    app.render();
                }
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
                    if app.suite_cfg.acrylic_blur_enabled {
                        app.render();
                    }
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
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
            with_app(|app| {
                if !app.is_visible || app.max_scroll <= 0 {
                    return;
                }
                let step = if delta > 0 { -app.s(46.0) } else { app.s(46.0) };
                let next = (app.scroll_y + step).clamp(0, app.max_scroll);
                if next != app.scroll_y {
                    app.scroll_y = next;
                    app.render();
                }
            });
            return LRESULT(0);
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let vk = wparam.0 as u32;
            let mut handled = false;
            with_app(|app| {
                if app.recording_hotkey.is_some() {
                    app.try_record_hotkey(vk);
                    handled = true;
                    return;
                }
                if app.editing_city {
                    if vk == VK_ESCAPE.0 as u32 {
                        app.editing_city = false;
                        app.city_input_buf = app.dash_cfg.weather_city.clone();
                        app.render();
                    } else if vk == VK_RETURN.0 as u32 {
                        let city = app.city_input_buf.trim().to_string();
                        app.editing_city = false;
                        app.dash_cfg.weather_city = city.clone();
                        app.dash_cfg.save();
                        broadcast_msg(MSG_DASHBOARD_RELOAD, 0);
                        app.show_toast(
                            if city.is_empty() {
                                "Погода: автовизначення за IP".to_string()
                            } else {
                                format!("Місто погоди збережено: {}", city)
                            },
                            false,
                        );
                    } else if vk == VK_BACK.0 as u32 {
                        app.city_input_buf.pop();
                        app.render();
                    }
                    handled = true;
                    return;
                }
                if vk == VK_ESCAPE.0 as u32 {
                    app.hide_to_tray();
                    handled = true;
                }
            });
            if handled {
                return LRESULT(0);
            }
        }
        WM_CHAR => {
            if let Some(ch) = char::from_u32(wparam.0 as u32) {
                if !ch.is_control() {
                    with_app(|app| {
                        if app.editing_city && app.city_input_buf.chars().count() < 42 {
                            app.city_input_buf.push(ch);
                            app.render();
                        }
                    });
                }
            }
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            with_app(|app| {
                app.dpi = get_window_dpi_scale(hwnd);
                app.pad = app.s(18.0);
                app.card_w = app.s(756.0);
                app.card_h = app.s(554.0);
                app.width = app.card_w + app.pad * 2;
                app.height = app.card_h + app.pad * 2;
                app.back_buffer = None;
                app.apply_blur_now();
                if app.is_visible {
                    app.render();
                }
            });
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
            let thm = THEME_SYNC_MSG_ATOMIC.load(Ordering::Relaxed);
            if thm != 0 && msg == thm {
                with_app(|app| {
                    app.dash_cfg = DashboardConfig::load();
                    app.theme = load_active_theme();
                    if app.is_visible {
                        app.render();
                    }
                });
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
    THEME_SYNC_MSG_ATOMIC.store(register_window_message(MSG_THEME_SYNC), Ordering::Relaxed);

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
        let app_icon_big = LoadImageW(
            hinst,
            PCWSTR(1 as *const u16),
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTSIZE | LR_SHARED,
        )
        .ok()
        .map(|h| HICON(h.0))
        .unwrap_or_default();
        let app_icon_sm = LoadImageW(
            hinst,
            PCWSTR(1 as *const u16),
            IMAGE_ICON,
            16,
            16,
            LR_SHARED,
        )
        .ok()
        .map(|h| HICON(h.0))
        .unwrap_or(app_icon_big);

        let cls = to_wide("AetherSuiteLauncherWindowClass");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(launcher_wnd_proc),
            hInstance: hinst.into(),
            hIcon: app_icon_big,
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
        if !app_icon_big.is_invalid() {
            let _ = SendMessageW(hwnd, WM_SETICON, WPARAM(ICON_BIG as usize), LPARAM(app_icon_big.0 as isize));
        }
        if !app_icon_sm.is_invalid() {
            let _ = SendMessageW(hwnd, WM_SETICON, WPARAM(ICON_SMALL as usize), LPARAM(app_icon_sm.0 as isize));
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

        let dash_cfg = DashboardConfig::load();
        let city_init = dash_cfg.weather_city.clone();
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
            scroll_y: 0,
            max_scroll: 0,
            content_viewport: RectI::empty(),
            recording_in_scroll: false,
            recording_hotkey: None,
            editing_city: false,
            city_input_buf: city_init,
            suite_cfg,
            veil_cfg: VeilConfig::load(),
            widget_cfg: WidgetConfig::load(),
            dash_cfg,
            theme: load_active_theme(),
            mod_alive: [false; 5],
            autostart_on: is_suite_autostart_enabled(),
            update_checking: false,
            update_status: String::new(),
            update_info: None,
            update_slot: Arc::new(Mutex::new(None)),
            hit_zones: Vec::with_capacity(48),
            hover_hit: None,
            drag_slider: DragSlider::None,
            dragging_win: false,
            drag_start_cursor: PointI::default(),
            drag_orig_pos: PointI::default(),
            tracking_mouse: false,
            toast: String::new(),
            toast_is_err: false,
            back_buffer: None,
            backdrop: FrostedBackdrop::new(),
            _tray: tray,
        };

        app.apply_hotkey_registration();
        app.apply_blur_now();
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
