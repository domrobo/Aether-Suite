//! Thin Win32 host window for Aether Suite Launcher & Settings Hub (`AetherSuite.exe`).
//!
//! Bridges Win32 messages, system tray, global hotkeys, DWM frosted blur, and OS dialogs
//! to the pure Rust `LauncherViewModel` and `view.rs` renderer.

use std::cell::RefCell;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent,
    UnregisterHotKey, HOT_KEY_MODIFIERS, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_CONTROL,
    VK_ESCAPE, VK_LWIN, VK_MENU, VK_RETURN, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, IsIconic,
    IsWindowVisible, KillTimer, LoadCursorW, LoadImageW, PostMessageW, PostQuitMessage,
    RegisterClassW, SendMessageW, SetCursor, SetForegroundWindow, SetTimer, SetWindowPos,
    ShowWindow, TranslateMessage, HICON, HWND_NOTOPMOST, HWND_TOP, ICON_BIG, ICON_SMALL, IDC_ARROW,
    IDC_HAND, IMAGE_ICON, LR_DEFAULTSIZE, LR_SHARED, MSG, SIZE_MINIMIZED, SIZE_RESTORED,
    SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_MINIMIZE, SW_RESTORE,
    SW_SHOW, WM_APP, WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_DESTROY,
    WM_DPICHANGED, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_RBUTTONUP, WM_SETCURSOR, WM_SETICON, WM_SIZE, WM_SYSKEYDOWN, WM_TIMER,
    WNDCLASSW, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU,
};

use crate::core::config_store::{ConfigRepository, JsonFileStore};
use crate::core::render_cache::PixelLayerCache;
use crate::ecosystem::{
    check_github_release, cleanup_old_update_binary, prepare_update_binary, ReleaseInfo,
    APP_VERSION,
};
use crate::gdip::{
    Bitmap, Color, Graphics, LayeredSurface, LinearGradientBrush, Pen, PointF, PointI, RectI,
    SolidBrush,
};
use crate::i18n::{tr, Lang};
use crate::services::theme_sync::{
    apply_theme_ecosystem_sync, spawn_theme_ecosystem_sync, themes_output_dir, EcosystemSyncTargets,
};
use crate::suite_ipc::{
    apply_vscode_preset, broadcast_msg, broadcast_suite_reload_all, create_desktop_shortcut,
    find_repo_asset_dir, is_suite_autostart_enabled, set_suite_autostart_enabled, stop_all_modules,
    sync_modules_with_config, wait_all_modules_stopped, DashboardConfig, SuiteConfig, SuiteModule,
    SuiteProfile, VeilConfig,
    WidgetConfig, ACT_D2_RESTORE_BASELINE, ACT_D2_RESYNC, ACT_D2_SAVE_BASELINE,
    ACT_WIDGET_RESET_POS, MSG_DASHBOARD_RELOAD, MSG_DESKTOP2_ACTION, MSG_DESKTOP2_RELOAD,
    MSG_LAUNCHER_SHOW, MSG_SUITE_CONFIG_RELOAD, MSG_SUITE_QUIT_ALL, MSG_THEME_SYNC,
    MSG_WIDGET_ACTION, MSG_WIDGET_RELOAD, MSG_WIDGET_TOGGLE, MUTEX_LAUNCHER,
};
use crate::theme::{
    broadcast_theme_sync, build_suite_themes, load_active_theme, load_adaptive_theme,
    load_all_themes_with_adaptive, SuiteTheme,
};
use crate::tray::{show_tray_popup_menu, TrayIcon, TrayMenuEntry};
use crate::win_utils::{
    acquire_single_instance, apply_window_blur_clipped, cursor_pos, decode_wm_char_utf16,
    enumerate_monitors, exe_dir, format_hotkey, get_window_dpi_scale, pick_open_profile_path,
    pick_save_profile_path, primary_screen_bounds, register_window_message,
    resolve_target_monitor, scale, set_dpi_aware, shell_open_uri, to_wide,
    toggle_classic_desktop_icons, ComInitGuard, FrostedBackdrop, MonitorInfo,
};

#[link(name = "winmm")]
extern "system" {
    fn timeBeginPeriod(u_period: u32) -> u32;
    fn timeEndPeriod(u_period: u32) -> u32;
}

use super::anim::LauncherAnim;
use super::model::{DragSlider, HitId, HitZone, LauncherState};
use super::viewmodel::{HotkeyValidation, LauncherCmd, LauncherEffect, LauncherViewModel};

const HOTKEY_LAUNCHER_ID: i32 = 9090;
const HOTKEY_TEST_ID: i32 = 9998;

const TIMER_STATUS_POLL: usize = 1;
const TIMER_TOAST_CLEAR: usize = 2;
const TIMER_ANIM: usize = 3;
const TIMER_THEME_BROADCAST: usize = 4;
const TIMER_SLIDER_COMMIT: usize = 5;
const TIMER_DRAG_RENDER: usize = 6;
const WM_APP_TRAY: u32 = WM_APP + 40;
const WM_APP_UPDATE_RES: u32 = WM_APP + 41;
const WM_APP_UPDATE_READY_RESTART: u32 = WM_APP + 42;
const WM_APP_MOD_SYNC_DONE: u32 = WM_APP + 43;

static PENDING_UPDATE_RESTART: Mutex<Option<std::path::PathBuf>> = Mutex::new(None);
static SINGLE_PROC_QUIT_WAIT: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy)]
enum DeferredLauncherOp {
    None,
    Minimize,
    ExportProfile,
    ImportProfile,
    QuitSuite,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct LauncherShellKey {
    pub width: i32,
    pub height: i32,
    pub surface_mode: u8,
    pub blur_strength: u8,
    pub blur_x: i32,
    pub blur_y: i32,
    pub backdrop_rev: u64,
    pub bg_top: u32,
    pub bg_bot: u32,
    pub accent1: u32,
    pub accent2: u32,
    pub rim_top: u32,
    pub rim_mid: u32,
    pub rim_bot: u32,
}

static SHOW_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static QUIT_ALL_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static THEME_SYNC_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static USE_HAND_ATOMIC: AtomicBool = AtomicBool::new(false);

pub(super) struct LauncherApp {
    pub(super) hwnd: HWND,
    pub(super) dpi: f32,
    pub(super) pad: i32,
    pub(super) card_w: i32,
    pub(super) card_h: i32,
    pub(super) width: i32,
    pub(super) height: i32,
    pub(super) left: i32,
    pub(super) top: i32,
    pub(super) is_visible: bool,

    pub(super) vm: LauncherViewModel,

    pub(super) content_viewport: RectI,
    pub(super) recording_in_scroll: bool,
    pub(super) pending_surrogate: Option<u16>,
    pub(super) theme: SuiteTheme,

    pub(super) update_slot: Arc<Mutex<Option<Result<ReleaseInfo, String>>>>,

    pub(super) hit_zones: Vec<HitZone>,
    pub(super) hover_hit: Option<HitId>,
    pub(super) drag_slider: DragSlider,

    pub(super) dragging_win: bool,
    pub(super) drag_start_cursor: PointI,
    pub(super) drag_orig_pos: PointI,
    pub(super) tracking_mouse: bool,

    pub(super) surface: Option<LayeredSurface>,
    pub(super) drag_fg_surf: Option<LayeredSurface>,
    pub(super) drag_card_mask: Vec<u8>,
    pub(super) drag_timer_period_on: bool,
    pub(super) shell_cache: PixelLayerCache<LauncherShellKey>,
    pub(super) cached_monitors: Vec<MonitorInfo>,
    pub(super) cached_auto_swatches: (Color, Color),
    pub(super) backdrop: FrostedBackdrop,
    pub(super) backdrop_rev: u64,
    pub(super) anim: LauncherAnim,
    pub(super) anim_timer_on: bool,
    pub(super) last_drag_render: Instant,
    pub(super) drag_render_pending: bool,
    pub(super) pending_save_suite: bool,
    pub(super) pending_save_veil: bool,
    pub(super) pending_save_widget: bool,
    pub(super) pending_bcast_suite: bool,
    pub(super) pending_bcast_d2: bool,
    pub(super) pending_bcast_widget: bool,
    pub(super) _tray: Option<TrayIcon>,

    suite_store: JsonFileStore<SuiteConfig>,
    veil_store: JsonFileStore<VeilConfig>,
    widget_store: JsonFileStore<WidgetConfig>,
    dash_store: JsonFileStore<DashboardConfig>,
}

impl Deref for LauncherApp {
    type Target = LauncherState;

    fn deref(&self) -> &Self::Target {
        &self.vm.state
    }
}

impl DerefMut for LauncherApp {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.vm.state
    }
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
    pub(super) fn s(&self, v: f32) -> i32 {
        scale(v, self.dpi)
    }

    pub(super) fn lang(&self) -> Lang {
        self.vm.state.lang()
    }

    fn refresh_live_states(&mut self) -> bool {
        let next = [
            SuiteModule::Desktop2.is_running(),
            SuiteModule::Widget.is_running(),
            SuiteModule::Dashboard.is_running(),
            SuiteModule::Island.is_running(),
            SuiteModule::Pocket.is_running(),
            SuiteModule::Spotlight.is_running(),
        ];
        let auto = is_suite_autostart_enabled();
        let changed = next != self.vm.state.mod_alive || auto != self.vm.state.autostart_on;
        self.vm.state.mod_alive = next;
        self.vm.state.autostart_on = auto;
        changed
    }

    pub(super) fn push_hit(&mut self, id: HitId, rect: RectI) {
        self.hit_zones.push(HitZone {
            id,
            rect,
            in_scroll_view: self.recording_in_scroll,
        });
    }

    fn reload_sub_configs(&mut self) {
        let suite_cfg = self.suite_store.load();
        let mut veil_cfg = self.veil_store.load();
        if veil_cfg.backdrop_alpha <= 0 {
            veil_cfg.backdrop_alpha = 135;
        }
        veil_cfg.backdrop_alpha = veil_cfg.backdrop_alpha.clamp(2, 245);

        let mut widget_cfg = self.widget_store.load();
        widget_cfg.card_alpha = widget_cfg.card_alpha.clamp(30, 230);

        let mut dash_cfg = self.dash_store.load();
        dash_cfg.theme_index = dash_cfg.theme_index.min(5);
        dash_cfg.normalize_blocks();

        self.vm
            .sync_configs(suite_cfg, veil_cfg, widget_cfg, dash_cfg);
        let _ = self.refresh_live_states();
    }

    pub(super) fn refresh_cached_meta(&mut self) {
        self.cached_monitors = enumerate_monitors();
        let live = load_all_themes_with_adaptive();
        self.cached_auto_swatches = (
            live[0].swatch_color,
            SuiteTheme::with_alpha(live[0].accent2, 255),
        );
    }

    /// Returns `true` only when the Launcher window is actually visible on screen (not hidden to tray
    /// and not minimized to the taskbar). Prevents `UpdateLayeredWindow` from pulling a minimized
    /// window back onto the desktop during background broadcasts such as `MSG_THEME_SYNC`.
    pub(super) fn is_shown_on_screen(&self) -> bool {
        self.is_visible
            && !self.hwnd.0.is_null()
            && unsafe { IsWindowVisible(self.hwnd).as_bool() && !IsIconic(self.hwnd).as_bool() }
    }

    pub(super) fn sync_anim_timer(&mut self) {
        if self.hwnd.0.is_null() {
            return;
        }
        let need = self.is_shown_on_screen() && self.anim.is_active();
        unsafe {
            if need && !self.anim_timer_on {
                let _ = timeBeginPeriod(1);
                self.anim.last_tick = std::time::Instant::now();
                let _ = SetTimer(self.hwnd, TIMER_ANIM, 8, None);
                self.anim_timer_on = true;
            } else if !need && self.anim_timer_on {
                let _ = KillTimer(self.hwnd, TIMER_ANIM);
                let _ = timeEndPeriod(1);
                self.anim_timer_on = false;
            }
        }
    }

    fn show_toast(&mut self, msg: impl Into<String>, is_err: bool) {
        self.vm.state.toast = msg.into();
        self.vm.state.toast_is_err = is_err;
        self.anim.set_toast_visible(true);
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_TOAST_CLEAR);
            let _ = SetTimer(self.hwnd, TIMER_TOAST_CLEAR, 2600, None);
        }
        if self.is_visible {
            self.render();
            self.sync_anim_timer();
        }
    }

    fn apply_hotkey_registration(&self) {
        unsafe {
            let _ = UnregisterHotKey(self.hwnd, HOTKEY_LAUNCHER_ID);
            let hk = self.vm.state.suite_cfg.hotkey_launcher;
            if self.vm.state.suite_cfg.launcher_hotkey_alt_a && hk.vk != 0 {
                let _ = RegisterHotKey(
                    self.hwnd,
                    HOTKEY_LAUNCHER_ID,
                    HOT_KEY_MODIFIERS(hk.mods),
                    hk.vk,
                );
            }
        }
    }

    fn apply_blur_now(&mut self) {
        let card = RectI::new(self.pad, self.pad, self.card_w, self.card_h);
        apply_window_blur_clipped(
            self.hwnd,
            self.vm.state.suite_cfg.launcher_surface_mode == 2,
            true,
            self.vm.state.suite_cfg.launcher_blur_strength,
            Some((card, self.s(14.0))),
        );
        // Capture clean wallpaper layer (Mica) without hiding/flashing the Launcher window.
        if self.vm.state.suite_cfg.launcher_surface_mode == 2 {
            let mon = self.current_monitor_bounds();
            if !self.backdrop.has_capture() || self.backdrop.mon_bounds() != mon {
                self.backdrop.capture_monitor(mon);
                self.backdrop_rev = self.backdrop_rev.wrapping_add(1);
            }
        }
    }

    fn flush_deferred_slider_commits(&mut self) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_SLIDER_COMMIT);
        }
        if self.pending_save_suite {
            self.pending_save_suite = false;
            self.suite_store.save(&self.vm.state.suite_cfg);
        }
        if self.pending_save_veil {
            self.pending_save_veil = false;
            self.veil_store.save(&self.vm.state.veil_cfg);
        }
        if self.pending_save_widget {
            self.pending_save_widget = false;
            self.widget_store.save(&self.vm.state.widget_cfg);
        }
        if self.pending_bcast_suite {
            self.pending_bcast_suite = false;
            broadcast_msg(MSG_SUITE_CONFIG_RELOAD, 0);
        }
        if self.pending_bcast_d2 {
            self.pending_bcast_d2 = false;
            broadcast_msg(MSG_DESKTOP2_RELOAD, 0);
        }
        if self.pending_bcast_widget {
            self.pending_bcast_widget = false;
            broadcast_msg(MSG_WIDGET_RELOAD, 0);
        }
    }

    fn request_throttled_drag_render(&mut self) {
        if self.last_drag_render.elapsed() >= Duration::from_millis(8) {
            self.last_drag_render = Instant::now();
            self.drag_render_pending = false;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_DRAG_RENDER);
            }
            self.render_drag_blur_frame();
        } else {
            // Instant ~0.01ms GPU window position track between 120Hz blur composites (keeps 1000Hz mice locked)
            self.present_only();
            if !self.drag_render_pending {
                self.drag_render_pending = true;
                unsafe {
                    let _ = SetTimer(self.hwnd, TIMER_DRAG_RENDER, 8, None);
                }
            }
        }
    }

    fn end_drag_blur_session(&mut self) {
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_DRAG_RENDER);
            if self.drag_timer_period_on {
                let _ = timeEndPeriod(1);
                self.drag_timer_period_on = false;
            }
        }
        self.drag_render_pending = false;
        self.clear_drag_blur_cache();
    }

    fn current_monitor_bounds(&self) -> RectI {
        let cx = self.left + self.width / 2;
        let cy = self.top + self.height / 2;
        for m in &self.cached_monitors {
            if cx >= m.bounds.x
                && cx < m.bounds.right()
                && cy >= m.bounds.y
                && cy < m.bounds.bottom()
            {
                return m.bounds;
            }
        }
        primary_screen_bounds()
    }

    fn dispatch_vm(&mut self, cmd: LauncherCmd) {
        let effects = self.vm.dispatch(cmd);
        self.execute_effects(effects);
    }

    fn execute_effects(&mut self, effects: Vec<LauncherEffect>) {
        let mut need_render = false;
        let mut pending_toast: Option<(String, bool)> = None;
        let is_slider_drag = !matches!(self.drag_slider, DragSlider::None);
        let mut schedule_slider_commit = false;

        for effect in effects {
            match effect {
                LauncherEffect::SaveSuiteConfig => {
                    if is_slider_drag {
                        self.pending_save_suite = true;
                        schedule_slider_commit = true;
                    } else {
                        self.suite_store.save(&self.vm.state.suite_cfg);
                    }
                }
                LauncherEffect::SaveVeilConfig => {
                    if is_slider_drag {
                        self.pending_save_veil = true;
                        schedule_slider_commit = true;
                    } else {
                        self.veil_store.save(&self.vm.state.veil_cfg);
                    }
                }
                LauncherEffect::SaveWidgetConfig => {
                    if is_slider_drag {
                        self.pending_save_widget = true;
                        schedule_slider_commit = true;
                    } else {
                        self.widget_store.save(&self.vm.state.widget_cfg);
                    }
                }
                LauncherEffect::SaveDashboardConfig => {
                    self.dash_store.save(&self.vm.state.dash_cfg);
                }
                LauncherEffect::ReloadSubConfigs => {
                    self.reload_sub_configs();
                }
                LauncherEffect::ReloadActiveTheme => {
                    let idx = self.vm.state.dash_cfg.theme_index.min(5);
                    if idx == 0 {
                        let live = load_all_themes_with_adaptive();
                        self.cached_auto_swatches = (
                            live[0].swatch_color,
                            SuiteTheme::with_alpha(live[0].accent2, 255),
                        );
                        self.theme = live[0].clone();
                    } else {
                        let presets = build_suite_themes();
                        self.theme = presets[idx].clone();
                    }
                }
                LauncherEffect::ApplyHotkeyRegistration => {
                    self.apply_hotkey_registration();
                }
                LauncherEffect::ApplyBlurNow => {
                    if !is_slider_drag {
                        self.apply_blur_now();
                    }
                }
                LauncherEffect::BroadcastSuiteConfigReload => {
                    if is_slider_drag {
                        self.pending_bcast_suite = true;
                        schedule_slider_commit = true;
                    } else {
                        broadcast_msg(MSG_SUITE_CONFIG_RELOAD, 0);
                    }
                }
                LauncherEffect::BroadcastSuiteReloadAll => {
                    broadcast_suite_reload_all();
                }
                LauncherEffect::BroadcastDesktop2Reload => {
                    if is_slider_drag {
                        self.pending_bcast_d2 = true;
                        schedule_slider_commit = true;
                    } else {
                        broadcast_msg(MSG_DESKTOP2_RELOAD, 0);
                    }
                }
                LauncherEffect::BroadcastWidgetReload => {
                    if is_slider_drag {
                        self.pending_bcast_widget = true;
                        schedule_slider_commit = true;
                    } else {
                        broadcast_msg(MSG_WIDGET_RELOAD, 0);
                    }
                }
                LauncherEffect::BroadcastDashboardReload => {
                    broadcast_msg(MSG_DASHBOARD_RELOAD, 0);
                }
                LauncherEffect::BroadcastThemeSync => unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_THEME_BROADCAST);
                    let _ = SetTimer(self.hwnd, TIMER_THEME_BROADCAST, 120, None);
                },
                LauncherEffect::SyncEcosystem(targets) => {
                    spawn_theme_ecosystem_sync(self.theme.clone(), targets);
                }
                LauncherEffect::ShowToast { msg, is_err } => {
                    pending_toast = Some((msg, is_err));
                }
                LauncherEffect::Render => {
                    need_render = true;
                }
            }
        }

        if schedule_slider_commit {
            unsafe {
                let _ = SetTimer(self.hwnd, TIMER_SLIDER_COMMIT, 140, None);
            }
        }

        if let Some((msg, is_err)) = pending_toast {
            self.show_toast(msg, is_err);
        } else if need_render && self.is_visible {
            if is_slider_drag {
                self.request_throttled_drag_render();
            } else {
                self.render();
                self.sync_anim_timer();
            }
        }
    }

    fn read_async_modifiers() -> u32 {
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
        mods
    }

    fn try_record_hotkey(&mut self, vk: u32) {
        let mods = Self::read_async_modifiers();
        let lang = self.lang();
        match self.vm.validate_hotkey_input(mods, vk) {
            HotkeyValidation::Inactive | HotkeyValidation::IgnorePureModifier => {}
            HotkeyValidation::Cancelled => {
                self.show_toast(
                    tr(lang, "Запис хоткея скасовано", "Hotkey recording cancelled"),
                    false,
                );
            }
            HotkeyValidation::Rejected(reason) => {
                self.show_toast(reason, true);
            }
            HotkeyValidation::Ready {
                slot,
                candidate,
                changed,
            } => {
                // Probe OS-level conflict via RegisterHotKey when changing Launcher or a non-same key
                if changed {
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
                                format!(
                                    "{} {} {}",
                                    tr(lang, "Комбінація", "Shortcut"),
                                    format_hotkey(candidate.mods, candidate.vk),
                                    tr(
                                        lang,
                                        "зайнята іншою програмою",
                                        "is already in use by another app"
                                    )
                                ),
                                true,
                            );
                            return;
                        }
                    }
                }

                let mut fx = self.vm.commit_hotkey(slot, candidate);
                fx.push(LauncherEffect::ShowToast {
                    msg: format!(
                        "{}: {}",
                        tr(lang, "Хоткей збережено", "Hotkey saved"),
                        format_hotkey(candidate.mods, candidate.vk)
                    ),
                    is_err: false,
                });
                self.execute_effects(fx);
            }
        }
    }

    fn show_window(&mut self) {
        self.reload_sub_configs();
        self.refresh_cached_meta();
        let was_iconic = unsafe { IsIconic(self.hwnd).as_bool() };
        if !self.is_visible || was_iconic {
            if self.vm.state.suite_cfg.launcher_surface_mode == 2 {
                let mon = self.current_monitor_bounds();
                self.backdrop.capture_monitor(mon);
                self.backdrop_rev = self.backdrop_rev.wrapping_add(1);
            } else {
                self.backdrop.clear();
            }
            self.anim.tab_pos = self.vm.state.active_tab as f32;
            self.anim.tab_target = self.vm.state.active_tab as f32;
            self.anim.scroll_cur = self.vm.state.scroll_y as f32;
            self.anim.scroll_target = self.vm.state.scroll_y as f32;
            let lblur_init = if self.vm.state.suite_cfg.launcher_surface_mode == 2 {
                1.0
            } else {
                0.0
            };
            self.anim.launcher_blur_expand = lblur_init;
            self.anim.launcher_blur_expand_target = lblur_init;
            let blur_init = if self.vm.state.suite_cfg.acrylic_blur_enabled {
                1.0
            } else {
                0.0
            };
            self.anim.blur_expand = blur_init;
            self.anim.blur_expand_target = blur_init;
            self.anim.begin_open();
        } else if self.anim.hiding_pending {
            self.anim.hiding_pending = false;
            self.anim.win_alpha_target = 1.0;
        } else if self.anim.win_alpha < 0.99 {
            self.anim.win_alpha_target = 1.0;
        }
        self.is_visible = true;
        unsafe {
            if was_iconic {
                let _ = ShowWindow(self.hwnd, SW_RESTORE);
            } else {
                let _ = ShowWindow(self.hwnd, SW_SHOW);
            }
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOP,
                self.left,
                self.top + self.anim.window_y_offset(self.dpi),
                self.width,
                self.height,
                SWP_SHOWWINDOW,
            );
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(self.hwnd);
            let _ = SetTimer(self.hwnd, TIMER_STATUS_POLL, 1500, None);
        }
        self.render();
        self.sync_anim_timer();
    }

    fn prepare_minimize_to_taskbar(&mut self) -> bool {
        if !self.is_visible {
            return false;
        }
        self.hover_hit = None;
        self.drag_slider = DragSlider::None;
        self.dragging_win = false;
        self.end_drag_blur_session();
        self.anim.hiding_pending = false;
        self.anim.win_alpha = 1.0;
        self.anim.win_alpha_target = 1.0;
        self.sync_anim_timer();
        true
    }

    fn hide_to_tray(&mut self) {
        if !self.is_visible || self.anim.hiding_pending {
            return;
        }
        self.hover_hit = None;
        self.drag_slider = DragSlider::None;
        self.dragging_win = false;
        self.end_drag_blur_session();
        self.anim.begin_close();
        self.sync_anim_timer();
    }

    fn finish_hide_now(&mut self) {
        self.is_visible = false;
        self.hover_hit = None;
        self.drag_slider = DragSlider::None;
        self.dragging_win = false;
        self.end_drag_blur_session();
        self.anim.hiding_pending = false;
        self.anim.win_alpha = 0.0;
        self.anim.win_alpha_target = 0.0;
        self.sync_anim_timer();
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_STATUS_POLL);
            let _ = KillTimer(self.hwnd, TIMER_DRAG_RENDER);
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.flush_deferred_slider_commits();
        self.drag_render_pending = false;
        self.surface = None;
        self.shell_cache.clear();
        self.backdrop.clear();
    }

    fn toggle_window(&mut self) {
        let iconic = unsafe { IsIconic(self.hwnd).as_bool() };
        if self.is_visible && !iconic && !self.anim.hiding_pending {
            self.hide_to_tray();
        } else {
            self.show_window();
        }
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
                let ratio = ((mx - track.x) as f64) / (track.width as f64);
                self.dispatch_vm(LauncherCmd::SetD2BackdropRatio(ratio));
            }
            DragSlider::WidgetDensity(track) => {
                if track.width <= 0 {
                    return;
                }
                let ratio = ((mx - track.x) as f64) / (track.width as f64);
                self.dispatch_vm(LauncherCmd::SetWidgetDensityRatio(ratio));
            }
            DragSlider::LauncherBlur(track) => {
                if track.width <= 0 {
                    return;
                }
                let ratio = ((mx - track.x) as f64) / (track.width as f64);
                self.dispatch_vm(LauncherCmd::SetLauncherBlurRatio(ratio));
            }
            DragSlider::AcrylicOpacity(track) => {
                if track.width <= 0 {
                    return;
                }
                let ratio = ((mx - track.x) as f64) / (track.width as f64);
                self.dispatch_vm(LauncherCmd::SetAcrylicOpacityRatio(ratio));
            }
        }
    }

    fn handle_click(&mut self, id: HitId, hit_rect: RectI, pt: PointI) -> DeferredLauncherOp {
        match id {
            HitId::WinMinimize => {
                if self.prepare_minimize_to_taskbar() {
                    return DeferredLauncherOp::Minimize;
                }
            }
            HitId::WinCloseToTray => {
                self.hide_to_tray();
            }
            HitId::NavTab(idx) => {
                if self.vm.state.active_tab != idx {
                    self.anim.on_tab_changed(idx);
                }
                self.dispatch_vm(LauncherCmd::SelectTab(idx));
                self.sync_anim_timer();
            }
            HitId::QuitEntireSuite => {
                if self.vm.state.suite_cfg.single_process_mode {
                    SINGLE_PROC_QUIT_WAIT.store(true, Ordering::Relaxed);
                    stop_all_modules();
                } else {
                    broadcast_msg(MSG_SUITE_QUIT_ALL, 0);
                }
                return DeferredLauncherOp::QuitSuite;
            }
            HitId::ToggleModule(idx) => {
                let module = match idx {
                    0 => SuiteModule::Desktop2,
                    1 => SuiteModule::Widget,
                    2 => SuiteModule::Dashboard,
                    3 => SuiteModule::Island,
                    4 => SuiteModule::Pocket,
                    _ => SuiteModule::Spotlight,
                };
                let turn_on = !self.vm.state.mod_alive[idx];
                match idx {
                    0 => self.vm.state.suite_cfg.enable_desktop2 = turn_on,
                    1 => self.vm.state.suite_cfg.enable_widget = turn_on,
                    2 => self.vm.state.suite_cfg.enable_dashboard = turn_on,
                    3 => self.vm.state.suite_cfg.enable_island = turn_on,
                    4 => self.vm.state.suite_cfg.enable_pocket = turn_on,
                    _ => self.vm.state.suite_cfg.enable_spotlight = turn_on,
                }
                self.suite_store.save(&self.vm.state.suite_cfg);
                if turn_on {
                    module.start();
                } else {
                    module.stop();
                }
                self.vm.state.mod_alive[idx] = turn_on;
                self.render();
            }
            HitId::TriggerModule(idx) => {
                let module = match idx {
                    0 => SuiteModule::Desktop2,
                    1 => SuiteModule::Widget,
                    2 => SuiteModule::Dashboard,
                    3 => SuiteModule::Island,
                    4 => SuiteModule::Pocket,
                    _ => SuiteModule::Spotlight,
                };
                match idx {
                    0 => self.vm.state.suite_cfg.enable_desktop2 = true,
                    1 => self.vm.state.suite_cfg.enable_widget = true,
                    2 => self.vm.state.suite_cfg.enable_dashboard = true,
                    3 => self.vm.state.suite_cfg.enable_island = true,
                    4 => self.vm.state.suite_cfg.enable_pocket = true,
                    _ => self.vm.state.suite_cfg.enable_spotlight = true,
                }
                self.suite_store.save(&self.vm.state.suite_cfg);
                self.vm.state.mod_alive[idx] = true;
                self.render();
                module.trigger_ui();
            }
            HitId::ToggleAutostart => {
                let next = !self.vm.state.autostart_on;
                self.vm.state.autostart_on = next;
                std::thread::spawn(move || {
                    set_suite_autostart_enabled(next);
                });
                let lang = self.lang();
                self.show_toast(
                    if next {
                        tr(
                            lang,
                            "Автозапуск із Windows увімкнено",
                            "Launch with Windows enabled",
                        )
                    } else {
                        tr(
                            lang,
                            "Автозапуск із Windows вимкнуто",
                            "Launch with Windows disabled",
                        )
                    },
                    false,
                );
            }
            HitId::ToggleLauncherHotkey => {
                self.dispatch_vm(LauncherCmd::ToggleLauncherHotkey);
            }
            HitId::ToggleSingleProcess => {
                self.vm.state.suite_cfg.single_process_mode =
                    !self.vm.state.suite_cfg.single_process_mode;
                self.suite_store.save(&self.vm.state.suite_cfg);
                let cfg_snapshot = self.vm.state.suite_cfg.clone();
                let hwnd_val = self.hwnd.0 as isize;
                std::thread::spawn(move || {
                    stop_all_modules();
                    wait_all_modules_stopped(900);
                    sync_modules_with_config(&cfg_snapshot);
                    unsafe {
                        let _ = PostMessageW(
                            HWND(hwnd_val as *mut std::ffi::c_void),
                            WM_APP_MOD_SYNC_DONE,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                });
                let lang = self.lang();
                self.show_toast(
                    if self.vm.state.suite_cfg.single_process_mode {
                        tr(
                            lang,
                            "Однопроцесний режим увімкнено (усі модулі в одному AetherSuite.exe)",
                            "Single-process mode enabled (all modules inside one AetherSuite.exe)",
                        )
                    } else {
                        tr(
                            lang,
                            "Мультипроцесний режим увімкнено (ізольовані процеси модулів)",
                            "Multi-process mode enabled (isolated module processes)",
                        )
                    },
                    false,
                );
            }
            HitId::ToggleLanguage => {
                self.dispatch_vm(LauncherCmd::ToggleLangPicker);
            }
            HitId::SelectLanguage(lang) => {
                self.dispatch_vm(LauncherCmd::SelectLanguage(lang));
            }
            HitId::CheckUpdate => {
                if self.vm.state.update_checking {
                    return DeferredLauncherOp::None;
                }
                self.vm.state.update_checking = true;
                self.vm.state.update_status = tr(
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
                let Some(info) = self.vm.state.update_info.clone() else {
                    return DeferredLauncherOp::None;
                };
                if let Some(url) = info.exe_download_url {
                    if self.vm.state.update_checking {
                        return DeferredLauncherOp::None;
                    }
                    self.vm.state.update_checking = true;
                    let lang = self.lang();
                    self.vm.state.update_status = tr(
                        lang,
                        "Завантаження оновлення AetherSuite.exe...",
                        "Downloading AetherSuite.exe update...",
                    )
                    .to_string();
                    self.show_toast(
                        tr(
                            lang,
                            "Завантаження оновлення AetherSuite.exe...",
                            "Downloading AetherSuite.exe update...",
                        ),
                        false,
                    );
                    let slot = Arc::clone(&self.update_slot);
                    let hwnd_val = self.hwnd.0 as isize;
                    std::thread::spawn(move || match prepare_update_binary(&url) {
                        Ok(new_exe_path) => {
                            if let Ok(mut restart_slot) = PENDING_UPDATE_RESTART.lock() {
                                *restart_slot = Some(new_exe_path);
                            }
                            unsafe {
                                let _ = PostMessageW(
                                    HWND(hwnd_val as *mut std::ffi::c_void),
                                    WM_APP_UPDATE_READY_RESTART,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            }
                        }
                        Err(err) => {
                            if let Ok(mut g) = slot.lock() {
                                *g = Some(Err(err));
                            }
                            unsafe {
                                let _ = PostMessageW(
                                    HWND(hwnd_val as *mut std::ffi::c_void),
                                    WM_APP_UPDATE_RES,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            }
                        }
                    });
                } else {
                    shell_open_uri(&info.html_url);
                }
            }
            HitId::LauncherSurfaceMode(mode) => {
                self.dispatch_vm(LauncherCmd::SetLauncherSurfaceMode(mode));
            }
            HitId::LauncherBlurSlider => {
                let track = RectI::new(
                    hit_rect.x + self.s(6.0),
                    hit_rect.y + self.s(10.0),
                    hit_rect.width - self.s(12.0),
                    hit_rect.height - self.s(20.0),
                );
                self.drag_slider = DragSlider::LauncherBlur(track);
                unsafe {
                    let _ = SetCapture(self.hwnd);
                }
                self.apply_slider_drag(pt.x);
            }
            HitId::ToggleAcrylicBlur => {
                self.dispatch_vm(LauncherCmd::ToggleAcrylicBlur);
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
                self.dispatch_vm(LauncherCmd::CycleTargetMonitor {
                    monitor_count: mons.len(),
                });
            }
            HitId::RecordHotkey(slot) => {
                self.dispatch_vm(LauncherCmd::ToggleRecordHotkey(slot));
            }
            HitId::ResetHotkeys => {
                self.dispatch_vm(LauncherCmd::ResetHotkeys);
            }
            HitId::ExportProfile => {
                return DeferredLauncherOp::ExportProfile;
            }
            HitId::ImportProfile => {
                return DeferredLauncherOp::ImportProfile;
            }
            HitId::CreateDesktopShortcut => {
                let lang = self.lang();
                if create_desktop_shortcut() {
                    self.show_toast(
                        tr(
                            lang,
                            "Ярлик Aether Suite створено на робочому столі",
                            "Aether Suite shortcut created on Desktop",
                        ),
                        false,
                    );
                } else {
                    self.show_toast(
                        tr(
                            lang,
                            "Не вдалося створити ярлик",
                            "Failed to create Desktop shortcut",
                        ),
                        true,
                    );
                }
            }
            HitId::ToggleWindowsIcons => {
                toggle_classic_desktop_icons();
                self.show_toast(
                    tr(
                        self.lang(),
                        "Видимість стандартних іконок Windows перемкнуто",
                        "Classic Windows desktop icons toggled",
                    ),
                    false,
                );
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
                self.dispatch_vm(LauncherCmd::SetD2GridMode(grid));
            }
            HitId::D2Swatch(tint) => {
                self.dispatch_vm(LauncherCmd::SetD2GlassTint(tint));
            }
            HitId::D2ToggleTopBar => {
                self.dispatch_vm(LauncherCmd::ToggleD2TopBar);
            }
            HitId::D2ToggleSingleClick => {
                self.dispatch_vm(LauncherCmd::ToggleD2SingleClick);
            }
            HitId::D2RestoreBaseline => {
                broadcast_msg(MSG_DESKTOP2_ACTION, ACT_D2_RESTORE_BASELINE);
                self.show_toast(
                    tr(
                        self.lang(),
                        "Іконки повернуто на базові місця",
                        "Icons restored to baseline layout",
                    ),
                    false,
                );
            }
            HitId::D2SaveBaseline => {
                broadcast_msg(MSG_DESKTOP2_ACTION, ACT_D2_SAVE_BASELINE);
                self.show_toast(
                    tr(
                        self.lang(),
                        "Поточну розкладку збережено як базову",
                        "Current layout saved as baseline",
                    ),
                    false,
                );
            }
            HitId::D2ResyncExplorer => {
                broadcast_msg(MSG_DESKTOP2_ACTION, ACT_D2_RESYNC);
                self.show_toast(
                    tr(
                        self.lang(),
                        "Іконки синхронізовано з Windows Explorer",
                        "Icons resynced with Windows Explorer",
                    ),
                    false,
                );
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
                self.dispatch_vm(LauncherCmd::ToggleWidgetCompact);
            }
            HitId::WidToggleAlwaysOnTop => {
                self.dispatch_vm(LauncherCmd::ToggleWidgetAlwaysOnTop);
            }
            HitId::WidResetPos => {
                if SuiteModule::Widget.is_running() {
                    broadcast_msg(MSG_WIDGET_ACTION, ACT_WIDGET_RESET_POS);
                } else {
                    self.vm.state.widget_cfg.has_custom_pos = false;
                    self.vm.state.widget_cfg.is_hidden = false;
                    self.widget_store.save(&self.vm.state.widget_cfg);
                    SuiteModule::Widget.start();
                }
                self.show_toast(
                    tr(
                        self.lang(),
                        "Позицію віджета скинуто в правий нижній кут",
                        "Widget position reset to bottom-right corner",
                    ),
                    false,
                );
            }
            HitId::WidToggleShow => {
                if SuiteModule::Widget.is_running() {
                    broadcast_msg(MSG_WIDGET_TOGGLE, 0);
                } else {
                    self.vm.state.widget_cfg.is_hidden = false;
                    self.widget_store.save(&self.vm.state.widget_cfg);
                    SuiteModule::Widget.start();
                }
            }

            // Tab 3: Control Center & Extras
            HitId::DashSelectTheme(idx) => {
                self.dispatch_vm(LauncherCmd::SelectTheme(idx));
            }
            HitId::DashEditCity => {
                self.dispatch_vm(LauncherCmd::BeginEditCity);
            }
            HitId::DashSaveCity => {
                self.dispatch_vm(LauncherCmd::SaveCity);
            }
            HitId::DashClearCity => {
                self.dispatch_vm(LauncherCmd::ClearCity);
            }
            HitId::DashToggleWeatherPill => {
                self.dispatch_vm(LauncherCmd::ToggleWeatherPill);
            }
            HitId::DashToggleBlock(idx) => {
                self.dispatch_vm(LauncherCmd::ToggleDashBlock(idx));
            }
            HitId::DashMoveBlock(idx, delta) => {
                self.dispatch_vm(LauncherCmd::MoveDashBlock { idx, delta });
            }
            HitId::ToggleSyncWinAccent => {
                self.dispatch_vm(LauncherCmd::ToggleSyncWinAccent);
            }
            HitId::ToggleSyncTerminal => {
                self.dispatch_vm(LauncherCmd::ToggleSyncTerminal);
            }
            HitId::ToggleSyncVsCode => {
                self.dispatch_vm(LauncherCmd::ToggleSyncVsCode);
            }
            HitId::ToggleSyncObsidian => {
                self.dispatch_vm(LauncherCmd::ToggleSyncObsidian);
            }
            HitId::ToggleSyncDiscord => {
                self.dispatch_vm(LauncherCmd::ToggleSyncDiscord);
            }
            HitId::ToggleSyncFirefoxZen => {
                self.dispatch_vm(LauncherCmd::ToggleSyncFirefoxZen);
            }
            HitId::SyncEcosystemNow => {
                let mut targets = EcosystemSyncTargets::from_suite_cfg(&self.vm.state.suite_cfg);
                if !targets.any() {
                    // If no toggles are enabled yet, generate Obsidian, Discord, and Firefox/Zen themes
                    targets.obsidian = true;
                    targets.discord = true;
                    targets.firefox_zen = true;
                }
                let sum = apply_theme_ecosystem_sync(&self.theme, targets);
                self.show_toast(sum.format_toast(self.lang()), false);
            }
            HitId::OpenThemesFolder => {
                let dir = themes_output_dir();
                let _ = std::fs::create_dir_all(&dir);
                shell_open_uri(&dir.to_string_lossy());
            }
            HitId::ApplyVsCode(preset) => match apply_vscode_preset(preset) {
                Ok(msg) => self.show_toast(msg, false),
                Err(err) => self.show_toast(err, true),
            },
            HitId::OpenWallpaperFolder => {
                if let Some(dir) = find_repo_asset_dir("wallpaper") {
                    shell_open_uri(&dir.to_string_lossy());
                } else {
                    self.show_toast(
                        tr(
                            self.lang(),
                            "Папку wallpaper/ поруч не знайдено",
                            "Nearby wallpaper/ folder not found",
                        ),
                        true,
                    );
                }
            }
        }
        DeferredLauncherOp::None
    }
}

fn run_deferred_launcher_op(hwnd: HWND, op: DeferredLauncherOp) {
    match op {
        DeferredLauncherOp::None => {}
        DeferredLauncherOp::Minimize => unsafe {
            let _ = ShowWindow(hwnd, SW_MINIMIZE);
        },
        DeferredLauncherOp::QuitSuite => unsafe {
            let _ = DestroyWindow(hwnd);
        },
        DeferredLauncherOp::ExportProfile => {
            if let Some(path) = pick_save_profile_path(hwnd) {
                with_app(|app| {
                    let lang = app.lang();
                    let prof = app.vm.capture_profile();
                    match prof.export_to(&path) {
                        Ok(()) => app.show_toast(
                            tr(lang, "Профіль експортовано", "Profile exported"),
                            false,
                        ),
                        Err(e) => app.show_toast(
                            format!("{}: {}", tr(lang, "Помилка експорту", "Export error"), e),
                            true,
                        ),
                    }
                });
            }
        }
        DeferredLauncherOp::ImportProfile => {
            if let Some(path) = pick_open_profile_path(hwnd) {
                match SuiteProfile::import_from(&path) {
                    Ok(_) => {
                        with_app(|app| {
                            let repo = JsonFileStore::<SuiteProfile>::new(&path);
                            let fx = app.vm.import_profile_from_repo(&repo);
                            app.execute_effects(fx);
                        });
                    }
                    Err(e) => {
                        with_app(|app| {
                            let lang = app.lang();
                            app.show_toast(
                                format!("{}: {}", tr(lang, "Помилка імпорту", "Import error"), e),
                                true,
                            );
                        });
                    }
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
                    if app.is_visible
                        && !app.anim.hiding_pending
                        && !IsIconic(hwnd).as_bool()
                        && app.refresh_live_states()
                    {
                        app.render();
                    }
                }
                TIMER_TOAST_CLEAR => {
                    let _ = KillTimer(hwnd, TIMER_TOAST_CLEAR);
                    if !app.vm.state.toast.is_empty() {
                        app.anim.set_toast_visible(false);
                        app.sync_anim_timer();
                    }
                }
                TIMER_ANIM => {
                    let (changed, finished_close) = app.anim.step_now();
                    if finished_close {
                        app.finish_hide_now();
                    } else {
                        if app.anim.toast_target <= 0.0 && app.anim.toast_t <= 0.01 {
                            app.vm.state.toast.clear();
                        }
                        app.vm.state.scroll_y = app.anim.scroll_cur.round() as i32;
                        if changed && app.is_visible {
                            // Fast-path: pure window fade-out only updates DWM constant alpha & Y offset (0.05ms, zero redraw!)
                            if app.anim.hiding_pending && app.surface.is_some() {
                                app.present_only();
                            } else {
                                app.render();
                            }
                        }
                        app.sync_anim_timer();
                    }
                }
                TIMER_THEME_BROADCAST => {
                    let _ = KillTimer(hwnd, TIMER_THEME_BROADCAST);
                    broadcast_theme_sync();
                }
                TIMER_SLIDER_COMMIT => {
                    app.flush_deferred_slider_commits();
                }
                TIMER_DRAG_RENDER => {
                    let _ = KillTimer(hwnd, TIMER_DRAG_RENDER);
                    app.drag_render_pending = false;
                    app.last_drag_render = Instant::now();
                    if app.is_visible {
                        if app.dragging_win && app.drag_fg_surf.is_some() {
                            app.render_drag_blur_frame();
                        } else {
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
                app.vm.state.update_checking = false;
                let res = app.update_slot.lock().ok().and_then(|mut g| g.take());
                let lang = app.lang();
                match res {
                    Some(Ok(info)) => {
                        if info.is_newer {
                            app.vm.state.update_status = format!(
                                "{}: {} ({})",
                                tr(lang, "Доступне оновлення", "Update available"),
                                info.tag_name,
                                tr(lang, "натисни «Оновити зараз»", "click 'Update Now'")
                            );
                        } else {
                            app.vm.state.update_status = format!(
                                "{} (v{} — {})",
                                tr(lang, "Встановлено останню версію", "Up to date"),
                                APP_VERSION,
                                info.tag_name
                            );
                        }
                        app.vm.state.update_info = Some(info);
                    }
                    Some(Err(err)) => {
                        app.vm.state.update_status =
                            format!("{}: {}", tr(lang, "Оновлення", "Updater"), err);
                    }
                    None => {}
                }
                if app.is_visible {
                    app.render();
                }
            });
            return LRESULT(0);
        }
        WM_APP_UPDATE_READY_RESTART => {
            let _ = DestroyWindow(hwnd);
            return LRESULT(0);
        }
        WM_APP_MOD_SYNC_DONE => {
            with_app(|app| {
                if app.refresh_live_states() && app.is_visible {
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
                let lang = with_app(|app| app.lang()).unwrap_or(Lang::Uk);
                let entries = vec![
                    TrayMenuEntry::Item {
                        id: 1,
                        label: tr(
                            lang,
                            "Лаунчер і налаштування (Alt + A)",
                            "Launcher & settings (Alt + A)",
                        )
                        .to_string(),
                        checked: false,
                    },
                    TrayMenuEntry::Separator,
                    TrayMenuEntry::Item {
                        id: 2,
                        label: tr(
                            lang,
                            "Desktop 2.0 — шторка (Alt + ~)",
                            "Desktop 2.0 — curtain (Alt + ~)",
                        )
                        .to_string(),
                        checked: SuiteModule::Desktop2.is_running(),
                    },
                    TrayMenuEntry::Item {
                        id: 3,
                        label: tr(
                            lang,
                            "Медіа віджет — плеєр (Alt + M)",
                            "Media widget — player (Alt + M)",
                        )
                        .to_string(),
                        checked: SuiteModule::Widget.is_running(),
                    },
                    TrayMenuEntry::Item {
                        id: 4,
                        label: tr(
                            lang,
                            "Control Center — панель (Alt + S)",
                            "Control Centre — panel (Alt + S)",
                        )
                        .to_string(),
                        checked: SuiteModule::Dashboard.is_running(),
                    },
                    TrayMenuEntry::Separator,
                    TrayMenuEntry::Item {
                        id: 9,
                        label: tr(
                            lang,
                            "Вийти з Aether Suite",
                            "Quit Aether Suite",
                        )
                        .to_string(),
                        checked: false,
                    },
                ];

                if let Some(cmd) = show_tray_popup_menu(hwnd, &entries) {
                    let mut quit_now = false;
                    with_app(|app| match cmd {
                        1 => app.show_window(),
                        2 => SuiteModule::Desktop2.trigger_ui(),
                        3 => SuiteModule::Widget.trigger_ui(),
                        4 => SuiteModule::Dashboard.trigger_ui(),
                        9 => {
                            if app.vm.state.suite_cfg.single_process_mode {
                                SINGLE_PROC_QUIT_WAIT.store(true, Ordering::Relaxed);
                                stop_all_modules();
                            } else {
                                broadcast_msg(MSG_SUITE_QUIT_ALL, 0);
                            }
                            quit_now = true;
                        }
                        _ => {}
                    });
                    if quit_now {
                        let _ = DestroyWindow(hwnd);
                    }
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
                    if app.vm.state.suite_cfg.launcher_surface_mode == 2
                        && app.drag_fg_surf.is_some()
                    {
                        app.request_throttled_drag_render();
                    } else {
                        let _ = SetWindowPos(
                            hwnd,
                            HWND_NOTOPMOST,
                            app.left,
                            app.top,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                        );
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
            let mut deferred = DeferredLauncherOp::None;
            with_app(|app| {
                if !app.is_visible {
                    return;
                }
                if let Some((id, rect)) = app.hit_at(pt) {
                    deferred = app.handle_click(id, rect, pt);
                    return;
                }
                // Dragging from top bar / sidebar brand area
                let header_bottom = app.pad + app.s(46.0);
                if pt.y >= app.pad && pt.y <= header_bottom {
                    app.dragging_win = true;
                    app.drag_start_cursor = cursor_pos();
                    app.drag_orig_pos = PointI::new(app.left, app.top);
                    if app.vm.state.suite_cfg.launcher_surface_mode == 2 {
                        app.hover_hit = None;
                        app.prepare_drag_blur_cache();
                        if !app.drag_timer_period_on {
                            let _ = timeBeginPeriod(1);
                            app.drag_timer_period_on = true;
                        }
                    }
                    let _ = SetCapture(hwnd);
                }
            });
            run_deferred_launcher_op(hwnd, deferred);
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            with_app(|app| {
                let was_win_drag = app.dragging_win;
                let was_dragging = was_win_drag || !matches!(app.drag_slider, DragSlider::None);
                app.dragging_win = false;
                app.drag_slider = DragSlider::None;
                if was_dragging {
                    app.flush_deferred_slider_commits();
                    let had_blur_drag = app.drag_fg_surf.is_some() || app.drag_render_pending;
                    app.end_drag_blur_session();
                    if (had_blur_drag || (was_win_drag && app.vm.state.suite_cfg.launcher_surface_mode == 2))
                        && app.is_visible
                    {
                        app.last_drag_render = Instant::now();
                        app.render();
                    }
                }
            });
            let _ = ReleaseCapture();
            return LRESULT(0);
        }
        WM_CAPTURECHANGED => {
            with_app(|app| {
                let was_dragging = app.dragging_win || !matches!(app.drag_slider, DragSlider::None);
                app.dragging_win = false;
                app.drag_slider = DragSlider::None;
                let had_blur_session =
                    app.drag_timer_period_on || app.drag_fg_surf.is_some() || app.drag_render_pending;
                if was_dragging || had_blur_session {
                    app.flush_deferred_slider_commits();
                    app.end_drag_blur_session();
                    if app.is_visible {
                        app.render();
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
            with_app(|app| {
                if !app.is_visible || app.anim.hiding_pending {
                    return;
                }
                // Proportional smooth impulse (supports high-res touchpads + mouse wheels)
                let notches = (delta as f32) / 120.0;
                let impulse = -notches * (app.s(76.0) as f32);
                app.anim.add_scroll_impulse(impulse, app.vm.state.max_scroll);
                app.sync_anim_timer();
            });
            return LRESULT(0);
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let vk = wparam.0 as u32;
            let mut handled = false;
            with_app(|app| {
                if app.vm.state.recording_hotkey.is_some() {
                    app.try_record_hotkey(vk);
                    handled = true;
                    return;
                }
                if app.vm.state.editing_city {
                    if vk == VK_ESCAPE.0 as u32 {
                        app.dispatch_vm(LauncherCmd::CancelEditCity);
                    } else if vk == VK_RETURN.0 as u32 {
                        app.dispatch_vm(LauncherCmd::SaveCity);
                    } else if vk == VK_BACK.0 as u32 {
                        app.dispatch_vm(LauncherCmd::PopCityChar);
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
            with_app(|app| {
                if let Some(ch) = decode_wm_char_utf16(&mut app.pending_surrogate, wparam.0) {
                    if !ch.is_control() {
                        app.dispatch_vm(LauncherCmd::PushCityChar(ch));
                    }
                }
            });
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            with_app(|app| {
                app.dpi = get_window_dpi_scale(hwnd);
                app.pad = app.s(16.0);
                app.card_w = app.s(784.0);
                app.card_h = app.s(564.0);
                app.width = app.card_w + app.pad * 2;
                app.height = app.card_h + app.pad * 2;
                if lparam.0 != 0 {
                    let suggested = &*(lparam.0 as *const windows::Win32::Foundation::RECT);
                    app.left = suggested.left;
                    app.top = suggested.top;
                }
                let _ = SetWindowPos(
                    hwnd,
                    HWND_NOTOPMOST,
                    app.left,
                    app.top,
                    app.width,
                    app.height,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                app.surface = None;
                app.shell_cache.clear();
                app.refresh_cached_meta();
                app.apply_blur_now();
                if app.is_visible {
                    app.render();
                }
            });
            return LRESULT(0);
        }
        WM_CLOSE => {
            // Closing from taskbar / Alt+F4 hides Launcher to system tray instead of killing the process
            with_app(|app| app.hide_to_tray());
            return LRESULT(0);
        }
        WM_SIZE => {
            let kind = wparam.0 as u32;
            with_app(|app| {
                if kind == SIZE_MINIMIZED {
                    let _ = KillTimer(hwnd, TIMER_STATUS_POLL);
                    app.hover_hit = None;
                    app.drag_slider = DragSlider::None;
                    app.dragging_win = false;
                    app.end_drag_blur_session();
                    app.sync_anim_timer();
                } else if kind == SIZE_RESTORED && app.is_visible {
                    let _ = SetTimer(hwnd, TIMER_STATUS_POLL, 1500, None);
                    app.anim.hiding_pending = false;
                    app.anim.win_alpha = 1.0;
                    app.anim.win_alpha_target = 1.0;
                    app.render();
                }
            });
            return LRESULT(0);
        }
        WM_DESTROY => {
            with_app(|app| {
                app.end_drag_blur_session();
                if app.anim_timer_on {
                    let _ = KillTimer(hwnd, TIMER_ANIM);
                    let _ = timeEndPeriod(1);
                    app.anim_timer_on = false;
                }
            });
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
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
            let thm = THEME_SYNC_MSG_ATOMIC.load(Ordering::Relaxed);
            if thm != 0 && msg == thm {
                with_app(|app| {
                    let mut dash_cfg = app.dash_store.load();
                    dash_cfg.theme_index = dash_cfg.theme_index.min(5);
                    dash_cfg.normalize_blocks();
                    let next_theme = if dash_cfg.theme_index == 0 {
                        let adaptive = load_adaptive_theme()
                            .unwrap_or_else(|| build_suite_themes()[0].clone());
                        app.cached_auto_swatches = (
                            adaptive.swatch_color,
                            SuiteTheme::with_alpha(adaptive.accent2, 255),
                        );
                        adaptive
                    } else {
                        build_suite_themes()[dash_cfg.theme_index].clone()
                    };
                    let changed = dash_cfg.theme_index != app.vm.state.dash_cfg.theme_index
                        || next_theme != app.theme;
                    app.vm.state.dash_cfg = dash_cfg;
                    app.theme = next_theme;
                    let mut backdrop_refreshed = false;
                    if app.vm.state.suite_cfg.launcher_surface_mode == 2 && app.is_shown_on_screen()
                    {
                        let mon = app.current_monitor_bounds();
                        app.backdrop.capture_monitor(mon);
                        app.backdrop_rev = app.backdrop_rev.wrapping_add(1);
                        backdrop_refreshed = true;
                    }
                    if (changed || backdrop_refreshed) && app.is_shown_on_screen() {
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
    cleanup_old_update_binary();
    let Some(guard) = acquire_single_instance(MUTEX_LAUNCHER, MSG_LAUNCHER_SHOW) else {
        // Launcher is already running in tray — `acquire_single_instance` just broadcasted MSG_LAUNCHER_SHOW!
        return;
    };
    SHOW_MSG_ATOMIC.store(guard.toggle_msg, Ordering::Relaxed);
    QUIT_ALL_MSG_ATOMIC.store(
        register_window_message(MSG_SUITE_QUIT_ALL),
        Ordering::Relaxed,
    );
    THEME_SYNC_MSG_ATOMIC.store(register_window_message(MSG_THEME_SYNC), Ordering::Relaxed);

    let com_guard = ComInitGuard::init_sta();

    let suite_store = JsonFileStore::<SuiteConfig>::new(SuiteConfig::path());
    let veil_store = JsonFileStore::<VeilConfig>::new(VeilConfig::path());
    let widget_store = JsonFileStore::<WidgetConfig>::new(WidgetConfig::path());
    let dash_store = JsonFileStore::<DashboardConfig>::new(DashboardConfig::path());

    let suite_cfg = SuiteConfig::load_or_init_first_launch();
    // Ensure enabled modules are spawned right away
    sync_modules_with_config(&suite_cfg);

    let init_mon = resolve_target_monitor(suite_cfg.target_monitor);
    let dpi = init_mon.dpi_scale;
    let wa = init_mon.work_area;

    let pad = scale(16.0, dpi);
    let card_w = scale(784.0, dpi);
    let card_h = scale(564.0, dpi);
    let width = card_w + pad * 2;
    let height = card_h + pad * 2;
    let left = wa.left() + (wa.width - width) / 2;
    let top = wa.top() + (wa.height - height) / 2;

    unsafe {
        let hinst = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
        let mut app_icon_big = LoadImageW(
            hinst,
            PCWSTR(std::ptr::without_provenance::<u16>(1)),
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTSIZE | LR_SHARED,
        )
        .ok()
        .map(|h| HICON(h.0))
        .unwrap_or_default();
        if app_icon_big.is_invalid() {
            app_icon_big = build_suite_tray_icon().unwrap_or_default();
        }
        let app_icon_sm = LoadImageW(
            hinst,
            PCWSTR(std::ptr::without_provenance::<u16>(1)),
            IMAGE_ICON,
            16,
            16,
            LR_SHARED,
        )
        .ok()
        .map(|h| HICON(h.0))
        .filter(|h| !h.is_invalid())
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

        let init_lang = suite_cfg.lang();
        let title = to_wide(tr(
            init_lang,
            "Aether Suite — Лаунчер та Налаштування",
            "Aether Suite — Launcher & Settings",
        ));
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_APPWINDOW,
            PCWSTR(cls.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP | WS_MINIMIZEBOX | WS_SYSMENU,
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
            let _ = SendMessageW(
                hwnd,
                WM_SETICON,
                WPARAM(ICON_BIG as usize),
                LPARAM(app_icon_big.0 as isize),
            );
        }
        if !app_icon_sm.is_invalid() {
            let _ = SendMessageW(
                hwnd,
                WM_SETICON,
                WPARAM(ICON_SMALL as usize),
                LPARAM(app_icon_sm.0 as isize),
            );
        }

        let tray = build_suite_tray_icon().map(|hic| {
            TrayIcon::new(
                hwnd,
                1,
                WM_APP_TRAY,
                tr(
                    init_lang,
                    "Aether Suite — Лаунчер та Налаштування (Alt + A)",
                    "Aether Suite — Launcher & Settings (Alt + A)",
                ),
                hic,
            )
        });

        let mut veil_cfg = veil_store.load();
        if veil_cfg.backdrop_alpha <= 0 {
            veil_cfg.backdrop_alpha = 135;
        }
        veil_cfg.backdrop_alpha = veil_cfg.backdrop_alpha.clamp(2, 245);

        let mut widget_cfg = widget_store.load();
        widget_cfg.card_alpha = widget_cfg.card_alpha.clamp(30, 230);

        let mut dash_cfg = dash_store.load();
        dash_cfg.theme_index = dash_cfg.theme_index.min(5);
        dash_cfg.normalize_blocks();

        let state = LauncherState::new(
            suite_cfg,
            veil_cfg,
            widget_cfg,
            dash_cfg,
            is_suite_autostart_enabled(),
        );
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
            vm: LauncherViewModel::new(state),
            content_viewport: RectI::empty(),
            recording_in_scroll: false,
            pending_surrogate: None,
            theme: load_active_theme(),
            update_slot: Arc::new(Mutex::new(None)),
            hit_zones: Vec::with_capacity(48),
            hover_hit: None,
            drag_slider: DragSlider::None,
            dragging_win: false,
            drag_start_cursor: PointI::default(),
            drag_orig_pos: PointI::default(),
            tracking_mouse: false,
            surface: None,
            drag_fg_surf: None,
            drag_card_mask: Vec::new(),
            drag_timer_period_on: false,
            shell_cache: PixelLayerCache::new(),
            cached_monitors: enumerate_monitors(),
            cached_auto_swatches: {
                let live = load_all_themes_with_adaptive();
                (
                    live[0].swatch_color,
                    SuiteTheme::with_alpha(live[0].accent2, 255),
                )
            },
            backdrop: FrostedBackdrop::new(),
            backdrop_rev: 0,
            anim: LauncherAnim::new(),
            anim_timer_on: false,
            last_drag_render: Instant::now(),
            drag_render_pending: false,
            pending_save_suite: false,
            pending_save_veil: false,
            pending_save_widget: false,
            pending_bcast_suite: false,
            pending_bcast_d2: false,
            pending_bcast_widget: false,
            _tray: tray,
            suite_store,
            veil_store,
            widget_store,
            dash_store,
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

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        // Cleanly drop LauncherApp (removing TrayIcon from Windows shell) and release COM & mutex
        // BEFORE spawning the updated binary so there is zero self-kill race or mutex collision.
        APP.with(|cell| {
            if let Some(mut app) = cell.borrow_mut().take() {
                app.flush_deferred_slider_commits();
                app.end_drag_blur_session();
                if app.anim_timer_on {
                    let _ = KillTimer(hwnd, TIMER_ANIM);
                    let _ = timeEndPeriod(1);
                    app.anim_timer_on = false;
                }
            }
        });
        let _ = UnregisterHotKey(hwnd, HOTKEY_LAUNCHER_ID);
        let _ = DestroyWindow(hwnd);
    }

    drop(com_guard);
    drop(guard);

    if SINGLE_PROC_QUIT_WAIT.swap(false, Ordering::Relaxed) {
        wait_all_modules_stopped(1500);
    }

    let restart_exe = PENDING_UPDATE_RESTART
        .lock()
        .ok()
        .and_then(|mut slot| slot.take());
    if let Some(cur_exe) = restart_exe {
        let spawned = std::process::Command::new(&cur_exe)
            .current_dir(exe_dir())
            .spawn();
        if spawned.is_err() {
            // Automatic rollback if the newly written binary fails OS process creation
            let old_exe = cur_exe.with_extension("exe.old");
            if old_exe.is_file() {
                let _ = std::fs::remove_file(&cur_exe);
                if std::fs::rename(&old_exe, &cur_exe).is_ok() {
                    let _ = std::process::Command::new(&cur_exe)
                        .current_dir(exe_dir())
                        .spawn();
                }
            }
        }
    }
}
