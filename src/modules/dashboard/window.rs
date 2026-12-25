//! Win32 Window Host, Hot-Zone, Low-Level Mouse Hook, Background Worker & Effect Executor.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, UnregisterHotKey,
    HOT_KEY_MODIFIERS, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    KillTimer, LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassW, SetCursor,
    SetForegroundWindow, SetTimer, SetWindowPos, SetWindowsHookExW, ShowWindow, TranslateMessage,
    UnhookWindowsHookEx, HHOOK, HWND_TOPMOST, IDC_ARROW, IDC_HAND, MSG, MSLLHOOKSTRUCT,
    SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE,
    WH_MOUSE_LL, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_ACTIVATE, WM_APP,
    WM_CAPTURECHANGED, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_HOTKEY, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_RBUTTONUP,
    WM_SETCURSOR, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

use crate::core::config_store::{ConfigRepository, JsonFileStore};
use crate::core::media_hub::{MediaHub, MediaSubGuard};
use crate::core::render_cache::PixelLayerCache;
use crate::ecosystem::{
    connect_wifi_network, disconnect_wifi, list_bluetooth_devices, list_wifi_networks,
    toggle_bt_device_audio,
};
use crate::gdip::{
    set_layered_bitmap, Bitmap, Color, Graphics, LayeredSurface, PointI, RectI, SolidBrush,
};
use crate::modules::dashboard::model::{
    DashHitMap, DashShellKey, DashboardState, LiveSample, WorkerCmd,
};
use crate::modules::dashboard::sections::{default_sections, DashboardSection};
use crate::modules::dashboard::view::{make_tray_icon, sample_accent};
use crate::modules::dashboard::viewmodel::{DashCmd, DashEffect, DashboardViewModel};
use crate::services::dev_env::{kill_process_by_pid, sample_dev_env};
use crate::services::theme_sync::{spawn_theme_ecosystem_sync, EcosystemSyncTargets};
use crate::services::wallpaper_sync::{find_wallpaper_engine_dir, WallpaperSyncService};
use crate::suite_ipc::{
    broadcast_msg, is_mutex_alive, is_suite_autostart_enabled, open_launcher_window,
    set_suite_autostart_enabled, DashboardConfig, SuiteConfig, ACT_MODULE_QUIT,
    MSG_DASHBOARD_ACTION, MSG_DASHBOARD_RELOAD, MSG_DESKTOP2_TOGGLE, MSG_ISLAND_MANUAL_TRACK,
    MSG_SUITE_CONFIG_RELOAD, MSG_SUITE_QUIT_ALL, MSG_THEME_SYNC, MUTEX_LAUNCHER,
};
use crate::sys_controls::{
    cycle_audio_output_device, fetch_weather_report, get_default_audio_device_name,
    get_laptop_brightness, get_master_volume, get_radios_state, lock_workstation,
    set_laptop_brightness, set_master_volume, suspend_system, toggle_master_mute, toggle_radio,
    SystemTelemetry, WeatherReport,
};
use crate::theme::{broadcast_theme_sync, load_all_themes_with_adaptive};
use crate::tray::{show_tray_popup_menu, TrayIcon, TrayMenuEntry};
use crate::win_utils::{
    acquire_single_instance, any_mouse_button_down, apply_window_blur_clipped, cursor_pos, exe_dir,
    get_window_dpi_scale, is_fullscreen_game_or_video_active, is_widget_area_clear,
    register_window_message, resolve_target_monitor, set_dpi_aware, shell_open_uri,
    spawn_dir_watcher, to_wide, ComInitGuard, FrostedBackdrop, HiResTimerGuard, LocalClock,
};

const HOTKEY_ID: i32 = 9077;
const WA_INACTIVE: usize = 0;

const TIMER_ANIM: usize = 1;
const TIMER_LIVE: usize = 2;
const TIMER_WEATHER: usize = 3;
const TIMER_WE_POLL: usize = 4;
const TIMER_WP_DEBOUNCE: usize = 5;
const TIMER_GAUGE_ANIM: usize = 6;
const TIMER_THEME_BROADCAST: usize = 7;
const TIMER_HZ_VIS: usize = 9;
const TIMER_CORNER_DWELL: usize = 10;

const WM_APP_TRAY: u32 = WM_APP + 40;
const WM_APP_LIVE_DATA: u32 = WM_APP + 41;
const WM_APP_WEATHER: u32 = WM_APP + 42;
const WM_APP_ADAPTIVE_THEME: u32 = WM_APP + 43;
const WM_APP_OUTSIDE_CLICK: u32 = WM_APP + 44;
const WM_APP_WE_FS_EVENT: u32 = WM_APP + 45;
const WM_APP_MEDIA_HUB: u32 = WM_APP + 46;
const WM_APP_WINEVENT: u32 = WM_APP + 47;

pub(super) struct HotZoneState {
    pub hwnd: HWND,
    pub bounds: RectI,
    pub hit_bmp: Option<Bitmap>,
    pub tracking_mouse: bool,
    pub corner_enter_at: Option<Instant>,
    pub corner_triggered: bool,
}

#[allow(dead_code)]
pub(super) struct DashApp {
    pub hwnd: HWND,
    pub toggle_msg: u32,
    pub cfg_repo: JsonFileStore<DashboardConfig>,
    pub vm: DashboardViewModel,
    pub hits: DashHitMap,
    pub sections: Vec<Box<dyn DashboardSection>>,

    pub hot_zone: HotZoneState,
    pub _tray: Option<TrayIcon>,

    pub anim_start: Instant,
    pub surface: Option<LayeredSurface>,
    pub shell_cache: PixelLayerCache<DashShellKey>,
    pub hires_timer: HiResTimerGuard,
    pub backdrop_rev: u64,
    pub cover_bmp: Option<Bitmap>,
    pub _media_sub: Option<MediaSubGuard>,

    pub worker_tx: mpsc::Sender<WorkerCmd>,
    pub latest_live: Arc<Mutex<Option<LiveSample>>>,
    pub latest_weather: Arc<Mutex<Option<Option<WeatherReport>>>>,

    pub on_slider_hover: bool,
    pub tracking_mouse: bool,

    pub we_cfg_path: Option<PathBuf>,
    pub last_we_cfg_mtime: Option<SystemTime>,
    pub wallpaper_sync: WallpaperSyncService,

    pub mouse_hook: HHOOK,
    pub win_hooks: Vec<HWINEVENTHOOK>,
    pub backdrop: FrostedBackdrop,
}

static DASH_HWND_ATOMIC: AtomicIsize = AtomicIsize::new(0);
static TOGGLE_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static RELOAD_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static SUITE_RELOAD_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static ACTION_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static QUIT_ALL_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static THEME_SYNC_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static DASH_OPEN_ATOMIC: AtomicBool = AtomicBool::new(false);
static DRAG_SLIDER_ATOMIC: AtomicBool = AtomicBool::new(false);
static USE_HAND_ATOMIC: AtomicBool = AtomicBool::new(false);
static LL_HOOK_ATOMIC: AtomicIsize = AtomicIsize::new(0);
static CARD_L_ATOMIC: AtomicI32 = AtomicI32::new(0);
static CARD_T_ATOMIC: AtomicI32 = AtomicI32::new(0);
static CARD_R_ATOMIC: AtomicI32 = AtomicI32::new(0);
static CARD_B_ATOMIC: AtomicI32 = AtomicI32::new(0);

thread_local! {
    static APP: RefCell<Option<DashApp>> = const { RefCell::new(None) };
}

fn with_app<R>(f: impl FnOnce(&mut DashApp) -> R) -> Option<R> {
    APP.with(|cell| {
        if let Ok(mut b) = cell.try_borrow_mut() {
            b.as_mut().map(f)
        } else {
            None
        }
    })
}

impl DashApp {
    pub(super) fn s(&self, v: f32) -> i32 {
        self.vm.s(v)
    }

    pub(super) fn dispatch_cmd(&mut self, cmd: DashCmd) {
        let effects = self.vm.dispatch(cmd);
        self.execute_effects(effects);
    }

    fn execute_effects(&mut self, effects: Vec<DashEffect>) {
        for eff in effects {
            match eff {
                DashEffect::SaveConfig => {
                    self.cfg_repo.save(&self.vm.state.cfg);
                }
                DashEffect::BroadcastThemeSync => {
                    unsafe {
                        let _ = KillTimer(self.hwnd, TIMER_THEME_BROADCAST);
                        let _ = SetTimer(self.hwnd, TIMER_THEME_BROADCAST, 120, None);
                    }
                    let targets = EcosystemSyncTargets::from_suite_cfg(&self.vm.state.suite_cfg);
                    if targets.any() {
                        spawn_theme_ecosystem_sync(self.vm.state.current_theme(), targets);
                    }
                }
                DashEffect::SendWorker(wcmd) => {
                    let _ = self.worker_tx.send(wcmd);
                }
                DashEffect::SendMedia(mcmd) => {
                    MediaHub::global().send(mcmd);
                }
                DashEffect::BroadcastIslandTrack(code) => {
                    broadcast_msg(MSG_ISLAND_MANUAL_TRACK, code);
                }
                DashEffect::FetchWeather => {
                    self.spawn_weather_fetch();
                }
                DashEffect::UpdateCoverBitmap => {
                    let thumb = self.vm.state.media.thumb_bytes.clone();
                    self.update_cover(thumb.as_deref());
                }
                DashEffect::OpenUri(uri) => {
                    shell_open_uri(uri);
                }
                DashEffect::OpenUrl(url) => {
                    shell_open_uri(&url);
                }
                DashEffect::ResizeAndRedraw => {
                    self.resize_and_redraw_open();
                }
                DashEffect::Render => {
                    let ox = self.vm.state.open_x;
                    self.render_dashboard(ox);
                }
            }
        }
    }

    fn apply_blur_now(&self) {
        let st = &self.vm.state;
        let card = RectI::new(st.pad, st.pad, st.card_w, st.card_h);
        apply_window_blur_clipped(
            self.hwnd,
            st.suite_cfg.acrylic_blur_enabled,
            true,
            st.suite_cfg.acrylic_blur_opacity,
            Some((card, self.s(24.0))),
        );
    }

    fn recalc_dimensions(&mut self) {
        self.vm.recalc_dimensions(&self.sections);
        let st = &self.vm.state;
        CARD_L_ATOMIC.store(st.open_x + st.pad, Ordering::Relaxed);
        CARD_T_ATOMIC.store(st.top_y + st.pad, Ordering::Relaxed);
        CARD_R_ATOMIC.store(st.open_x + st.pad + st.card_w, Ordering::Relaxed);
        CARD_B_ATOMIC.store(st.top_y + st.pad + st.card_h, Ordering::Relaxed);
        self.surface = None;
        self.apply_blur_now();
    }

    fn refresh_monitor_layout(&mut self) {
        let mon = resolve_target_monitor(self.vm.state.suite_cfg.target_monitor);
        self.vm.state.mon_index = mon.index;
        self.vm.state.mon_bounds = mon.bounds;
        self.vm.state.mon_work_area = mon.work_area;
        self.vm.state.dpi = mon.dpi_scale;
        self.recalc_dimensions();

        let hz_w = self.s(18.0).max(12);
        let hz_h = self.s(14.0).max(10);
        self.hot_zone.bounds = RectI::new(mon.bounds.right() - hz_w, mon.bounds.y, hz_w, hz_h);
        if self
            .hot_zone
            .hit_bmp
            .as_ref()
            .is_none_or(|b| b.width() != hz_w || b.height() != hz_h)
        {
            let bmp = Bitmap::new(hz_w, hz_h);
            if let Some(ref b) = bmp {
                if let Some(g) = Graphics::from_bitmap(b) {
                    g.clear_transparent_and_setup();
                    let br = SolidBrush::new(Color::argb(1, 0, 0, 0));
                    g.fill_rect_i(&br, RectI::new(0, 0, hz_w, hz_h));
                }
            }
            self.hot_zone.hit_bmp = bmp;
        }
        if !self.hot_zone.hwnd.0.is_null() {
            if let Some(ref b) = self.hot_zone.hit_bmp {
                set_layered_bitmap(
                    self.hot_zone.hwnd,
                    b,
                    self.hot_zone.bounds.x,
                    self.hot_zone.bounds.y,
                );
            }
            self.update_hotzone_visibility_now();
        }
    }

    fn resize_and_redraw_open(&mut self) {
        self.recalc_dimensions();
        if self.vm.state.is_open && !self.vm.state.is_animating {
            let (ox, ty, w, h) = (
                self.vm.state.open_x,
                self.vm.state.top_y,
                self.vm.state.width,
                self.vm.state.height,
            );
            self.render_dashboard(ox);
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    ox,
                    ty,
                    w,
                    h,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
        }
    }

    fn apply_suite_settings(&mut self) {
        let prev_lang = self.vm.state.suite_cfg.language.clone();
        self.vm.state.suite_cfg = SuiteConfig::load();
        self.vm.state.cfg = self.cfg_repo.load();
        unsafe {
            let _ = UnregisterHotKey(self.hwnd, HOTKEY_ID);
            let hk = self.vm.state.suite_cfg.hotkey_dashboard;
            if hk.vk != 0 {
                let _ = RegisterHotKey(
                    self.hwnd,
                    HOTKEY_ID,
                    HOT_KEY_MODIFIERS(hk.mods),
                    hk.vk,
                );
            }
        }
        self.refresh_monitor_layout();
        if prev_lang != self.vm.state.suite_cfg.language {
            self.spawn_weather_fetch();
        }
        self.spawn_wallpaper_sync();
        if self.vm.state.is_open && !self.vm.state.is_animating {
            let ox = self.vm.state.open_x;
            self.render_dashboard(ox);
        }
    }

    fn request_live_sample(&self) {
        let read_brightness = self
            .vm
            .state
            .last_bright_write
            .map(|t| t.elapsed() > Duration::from_millis(800))
            .unwrap_or(true);
        let _ = self
            .worker_tx
            .send(WorkerCmd::Sample { read_brightness });
    }

    fn spawn_weather_fetch(&self) {
        let hwnd_val = self.hwnd.0 as isize;
        let slot = Arc::clone(&self.latest_weather);
        let manual_city = self.vm.state.cfg.weather_city.clone();
        let lang = self.vm.state.lang();
        std::thread::spawn(move || {
            let res = fetch_weather_report(&manual_city, lang);
            if let Ok(mut g) = slot.lock() {
                *g = Some(res);
            }
            let target = HWND(hwnd_val as *mut std::ffi::c_void);
            unsafe {
                let _ = PostMessageW(target, WM_APP_WEATHER, WPARAM(0), LPARAM(0));
            }
        });
    }

    fn spawn_wallpaper_sync(&self) {
        let st = &self.vm.state;
        let targets = EcosystemSyncTargets::from_suite_cfg(&st.suite_cfg);
        self.wallpaper_sync.spawn_sync(
            self.hwnd,
            WM_APP_ADAPTIVE_THEME,
            st.mon_index,
            targets,
            st.cfg.theme_index == 0,
        );
    }

    fn update_cover(&mut self, bytes: Option<&[u8]>) {
        self.cover_bmp = None;
        self.vm.state.cover_accent = Color::rgb(145, 200, 255);
        let Some(raw_bytes) = bytes else {
            return;
        };
        let Some(raw) = Bitmap::from_bytes(raw_bytes) else {
            return;
        };
        let sz = self.s(58.0);
        let Some(res) = Bitmap::new_argb(sz, sz) else {
            return;
        };
        if let Some(g) = Graphics::from_bitmap(&res) {
            g.clear_transparent_and_setup();
            let m = raw.width().min(raw.height());
            g.draw_image_crop(
                &raw,
                RectI::new(0, 0, sz, sz),
                RectI::new((raw.width() - m) / 2, (raw.height() - m) / 2, m, m),
            );
        }
        self.vm.state.cover_accent = sample_accent(&res);
        self.cover_bmp = Some(res);
    }

    fn install_outside_click_hook(&mut self) {
        if !self.mouse_hook.is_invalid() {
            return;
        }
        unsafe {
            let hmod = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
            if let Ok(h) = SetWindowsHookExW(WH_MOUSE_LL, Some(low_level_mouse_proc), hmod, 0) {
                self.mouse_hook = h;
                LL_HOOK_ATOMIC.store(h.0 as isize, Ordering::Relaxed);
            }
        }
    }

    fn remove_outside_click_hook(&mut self) {
        if !self.mouse_hook.is_invalid() {
            unsafe {
                let _ = UnhookWindowsHookEx(self.mouse_hook);
            }
            self.mouse_hook = HHOOK::default();
            LL_HOOK_ATOMIC.store(0, Ordering::Relaxed);
        }
    }

    fn toggle_open(&mut self) {
        if self.vm.state.is_open {
            self.slide_close();
        } else {
            self.slide_open();
        }
    }

    fn slide_open(&mut self) {
        if self.vm.state.is_open && !self.vm.state.is_animating {
            return;
        }
        self.refresh_monitor_layout();
        if !self.vm.state.is_open {
            if self.vm.state.suite_cfg.acrylic_blur_enabled {
                self.backdrop.capture_monitor(self.vm.state.mon_bounds);
                self.backdrop_rev = self.backdrop_rev.wrapping_add(1);
            } else {
                self.backdrop.clear();
            }
        }
        if self.vm.state.cover_dirty {
            let tb = self.vm.state.media.thumb_bytes.clone();
            self.update_cover(tb.as_deref());
            self.vm.state.cover_dirty = false;
        }

        self.vm.state.disp_cpu = 0.0;
        self.vm.state.disp_ram = 0.0;
        self.vm.state.disp_bat = 0.0;
        self.request_live_sample();

        let (ox, cx, ty, w, h) = (
            self.vm.state.open_x,
            self.vm.state.closed_x,
            self.vm.state.top_y,
            self.vm.state.width,
            self.vm.state.height,
        );
        self.render_dashboard_at(ox, cx, 1);
        self.hires_timer.acquire();
        unsafe {
            let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, cx, ty, w, h, SWP_SHOWWINDOW);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(self.hwnd);
            let _ = SetTimer(self.hwnd, TIMER_ANIM, 8, None);
            let _ = SetTimer(self.hwnd, TIMER_LIVE, 950, None);
        }

        self.vm.state.is_open = true;
        DASH_OPEN_ATOMIC.store(true, Ordering::Relaxed);
        self.update_hotzone_visibility_now();
        self.vm.state.anim_opening = true;
        self.anim_start = Instant::now();
        self.vm.state.is_animating = true;
        self.install_outside_click_hook();
    }

    fn slide_close(&mut self) {
        if !self.vm.state.is_open {
            return;
        }
        self.vm.state.is_open = false;
        DASH_OPEN_ATOMIC.store(false, Ordering::Relaxed);
        DRAG_SLIDER_ATOMIC.store(false, Ordering::Relaxed);
        self.vm.state.anim_opening = false;
        self.vm.state.drag_slider = 0;
        self.vm.state.hover_id = 0;
        self.remove_outside_click_hook();
        self.hires_timer.acquire();
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_LIVE);
            let _ = KillTimer(self.hwnd, TIMER_GAUGE_ANIM);
            let _ = SetTimer(self.hwnd, TIMER_ANIM, 8, None);
        }
        self.anim_start = Instant::now();
        self.vm.state.is_animating = true;
        if self.hot_zone.bounds.contains_pt(cursor_pos()) {
            self.hot_zone.corner_triggered = true;
            self.hot_zone.corner_enter_at = None;
        }
        self.update_hotzone_visibility_now();
    }

    /// Event-driven corner hot-zone visibility: keeps `hot_zone.hwnd` active only when the top-right
    /// corner is not covered by a maximized/fullscreen window (preserving maximized `✕` close buttons)
    /// and while Control Center is closed — zero background polling timers (`0%` idle CPU).
    fn update_hotzone_visibility_now(&self) {
        if self.hot_zone.hwnd.0.is_null() {
            return;
        }
        let should_show = !self.vm.state.is_open
            && is_widget_area_clear(self.hwnd, self.hot_zone.bounds)
            && !is_fullscreen_game_or_video_active(
                self.hwnd,
                self.hot_zone.hwnd,
                self.vm.state.mon_bounds,
            );
        unsafe {
            let _ = ShowWindow(
                self.hot_zone.hwnd,
                if should_show { SW_SHOWNOACTIVATE } else { SW_HIDE },
            );
        }
    }

    fn sync_gauge_anim_timer(&self) {
        if self.hwnd.0.is_null() {
            return;
        }
        let st = &self.vm.state;
        let need = st.is_open
            && !st.is_animating
            && ((st.disp_cpu - st.cpu_pct as f32).abs() > 0.25
                || (st.disp_ram - st.ram_pct as f32).abs() > 0.25
                || (st.disp_bat - st.bat_pct as f32).abs() > 0.25);
        unsafe {
            if need {
                let _ = SetTimer(self.hwnd, TIMER_GAUGE_ANIM, 16, None);
            } else {
                let _ = KillTimer(self.hwnd, TIMER_GAUGE_ANIM);
            }
        }
    }

    fn step_gauge_anim(&mut self) {
        let st = &mut self.vm.state;
        if !st.is_open || st.is_animating {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_GAUGE_ANIM);
            }
            return;
        }
        let step = |cur: &mut f32, target: i32| -> bool {
            let tgt = target as f32;
            let diff = tgt - *cur;
            if diff.abs() <= 0.25 {
                if (*cur - tgt).abs() > 0.001 {
                    *cur = tgt;
                    true
                } else {
                    false
                }
            } else {
                *cur += diff * 0.24;
                true
            }
        };
        let c1 = step(&mut st.disp_cpu, st.cpu_pct);
        let c2 = step(&mut st.disp_ram, st.ram_pct);
        let c3 = step(&mut st.disp_bat, st.bat_pct);
        if c1 || c2 || c3 {
            let ox = st.open_x;
            self.render_dashboard(ox);
        }
        self.sync_gauge_anim_timer();
    }

    fn on_anim_tick(&mut self) {
        let opening = self.vm.state.anim_opening;
        let dur = if opening { 180.0 } else { 135.0 };
        let t = ((self.anim_start.elapsed().as_secs_f64() * 1000.0) / dur).min(1.0);
        let (ox, cx, ty) = (self.vm.state.open_x, self.vm.state.closed_x, self.vm.state.top_y);
        let (cur_x, const_alpha) = if opening {
            let inv = 1.0 - t;
            let eased = 1.0 - (inv * inv * inv * inv);
            let x = (cx as f64 + ((ox - cx) as f64) * eased).round() as i32;
            let a = (eased * 255.0).round().clamp(1.0, 255.0) as u8;
            (x, a)
        } else {
            let eased = t * t * t;
            let x = (ox as f64 + ((cx - ox) as f64) * eased).round() as i32;
            let a = ((1.0 - eased) * 255.0).round().clamp(1.0, 255.0) as u8;
            (x, a)
        };

        if let Some(ref surf) = self.surface {
            surf.present_pos_alpha(self.hwnd, cur_x, ty, const_alpha);
        } else {
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND::default(),
                    cur_x,
                    ty,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }

        if t >= 1.0 {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_ANIM);
            }
            self.hires_timer.release();
            self.vm.state.is_animating = false;
            if !opening {
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                }
                self.surface = None;
                self.shell_cache.clear();
                self.backdrop.clear();
                crate::render::release_render_caches();
                if !self.vm.state.suite_cfg.single_process_mode {
                    crate::win_utils::trim_process_working_set();
                }
            } else {
                if let Some(ref surf) = self.surface {
                    surf.present_pos_alpha(self.hwnd, ox, ty, 255);
                }
                self.sync_gauge_anim_timer();
            }
        }
    }

    fn apply_slider_at(&mut self, slider_id: i32, mx: i32) {
        let tr = if slider_id == 1 {
            self.hits.r_vol_track
        } else {
            self.hits.r_bright_track
        };
        if tr.width <= 0 {
            return;
        }
        let ratio = (((mx - tr.x) as f64) / (tr.width as f64)).clamp(0.0, 1.0);
        let pct = (ratio * 100.0).round() as i32;
        if slider_id == 1 {
            self.dispatch_cmd(DashCmd::SetVolume(pct));
        } else if slider_id == 2 {
            self.dispatch_cmd(DashCmd::SetBrightness(pct));
        }
    }
}

unsafe extern "system" fn low_level_mouse_proc(
    n_code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let next_hook = HHOOK(LL_HOOK_ATOMIC.load(Ordering::Relaxed) as *mut std::ffi::c_void);
    if n_code >= 0
        && DASH_OPEN_ATOMIC.load(Ordering::Relaxed)
        && !DRAG_SLIDER_ATOMIC.load(Ordering::Relaxed)
    {
        let msg = wparam.0 as u32;
        if msg == WM_LBUTTONDOWN || msg == WM_RBUTTONDOWN || msg == WM_MBUTTONDOWN {
            let info = &*(lparam.0 as *const MSLLHOOKSTRUCT);
            let l = CARD_L_ATOMIC.load(Ordering::Relaxed);
            let t = CARD_T_ATOMIC.load(Ordering::Relaxed);
            let r = CARD_R_ATOMIC.load(Ordering::Relaxed);
            let b = CARD_B_ATOMIC.load(Ordering::Relaxed);
            let inside = info.pt.x >= l && info.pt.x < r && info.pt.y >= t && info.pt.y < b;
            if !inside {
                let hw = DASH_HWND_ATOMIC.load(Ordering::Relaxed);
                if hw != 0 {
                    let _ = PostMessageW(
                        HWND(hw as *mut std::ffi::c_void),
                        WM_APP_OUTSIDE_CLICK,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
        }
    }
    CallNextHookEx(next_hook, n_code, wparam, lparam)
}

unsafe extern "system" fn dash_win_event_proc(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    id_obj: i32,
    _id_child: i32,
    _thr: u32,
    _time: u32,
) {
    if id_obj != 0 || hwnd.0.is_null() {
        return;
    }
    let target = DASH_HWND_ATOMIC.load(Ordering::Relaxed);
    if target != 0 && hwnd.0 as isize != target {
        let _ = PostMessageW(
            HWND(target as *mut std::ffi::c_void),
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

unsafe extern "system" fn hotzone_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEMOVE => {
            with_app(|app| {
                if !app.hot_zone.tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    app.hot_zone.tracking_mouse = true;
                    if !app.vm.state.is_open && !any_mouse_button_down() {
                        let _ = SetTimer(hwnd, TIMER_CORNER_DWELL, 180, None);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            let _ = KillTimer(hwnd, TIMER_CORNER_DWELL);
            with_app(|app| {
                app.hot_zone.tracking_mouse = false;
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let _ = KillTimer(hwnd, TIMER_CORNER_DWELL);
            with_app(|app| {
                if !app.vm.state.is_open {
                    app.slide_open();
                }
            });
            return LRESULT(0);
        }
        WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
            let _ = KillTimer(hwnd, TIMER_CORNER_DWELL);
            return LRESULT(0);
        }
        WM_TIMER => {
            if wparam.0 == TIMER_CORNER_DWELL {
                let _ = KillTimer(hwnd, TIMER_CORNER_DWELL);
                with_app(|app| {
                    if app.vm.state.is_open {
                        return;
                    }
                    if !app.hot_zone.bounds.contains_pt(cursor_pos()) {
                        return;
                    }
                    if any_mouse_button_down() {
                        return;
                    }
                    if is_fullscreen_game_or_video_active(app.hwnd, hwnd, app.vm.state.mon_bounds) {
                        return;
                    }
                    app.slide_open();
                });
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn dash_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            if wparam.0 as i32 == HOTKEY_ID {
                with_app(|app| app.toggle_open());
                return LRESULT(0);
            }
        }
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) == WA_INACTIVE {
                with_app(|app| {
                    if app.vm.state.is_open
                        && !app.vm.state.is_animating
                        && app.vm.state.drag_slider == 0
                    {
                        app.slide_close();
                    }
                });
            }
        }
        WM_APP_OUTSIDE_CLICK => {
            with_app(|app| {
                if app.vm.state.is_open && app.vm.state.drag_slider == 0 {
                    app.slide_close();
                }
            });
            return LRESULT(0);
        }
        WM_TIMER => {
            let tid = wparam.0;
            with_app(|app| match tid {
                TIMER_ANIM => app.on_anim_tick(),
                TIMER_LIVE => {
                    if app.vm.state.is_open && !app.vm.state.is_animating {
                        app.request_live_sample();
                    }
                }
                TIMER_WEATHER => app.spawn_weather_fetch(),
                TIMER_WE_POLL => {
                    if let Some(ref cfg_p) = app.we_cfg_path {
                        if let Ok(meta) = std::fs::metadata(cfg_p) {
                            if let Ok(wt) = meta.modified() {
                                if app.last_we_cfg_mtime != Some(wt) {
                                    app.last_we_cfg_mtime = Some(wt);
                                    let _ = KillTimer(hwnd, TIMER_WP_DEBOUNCE);
                                    let _ = SetTimer(hwnd, TIMER_WP_DEBOUNCE, 650, None);
                                }
                            }
                        }
                    }
                }
                TIMER_WP_DEBOUNCE => {
                    let _ = KillTimer(hwnd, TIMER_WP_DEBOUNCE);
                    app.spawn_wallpaper_sync();
                }
                TIMER_GAUGE_ANIM => app.step_gauge_anim(),
                TIMER_HZ_VIS => {
                    let _ = KillTimer(hwnd, TIMER_HZ_VIS);
                    app.update_hotzone_visibility_now();
                }
                TIMER_THEME_BROADCAST => {
                    let _ = KillTimer(hwnd, TIMER_THEME_BROADCAST);
                    broadcast_theme_sync();
                }
                _ => {}
            });
            return LRESULT(0);
        }
        WM_APP_WE_FS_EVENT => {
            let _ = KillTimer(hwnd, TIMER_WP_DEBOUNCE);
            let _ = SetTimer(hwnd, TIMER_WP_DEBOUNCE, 650, None);
            return LRESULT(0);
        }
        WM_APP_WINEVENT => {
            let _ = KillTimer(hwnd, TIMER_HZ_VIS);
            let _ = SetTimer(hwnd, TIMER_HZ_VIS, 65, None);
            return LRESULT(0);
        }
        WM_APP_LIVE_DATA => {
            with_app(|app| {
                if let Some(sample) = app.latest_live.lock().ok().and_then(|mut g| g.take()) {
                    app.dispatch_cmd(DashCmd::ApplyLiveSample(sample));
                    app.sync_gauge_anim_timer();
                }
            });
            return LRESULT(0);
        }
        WM_APP_MEDIA_HUB => {
            with_app(|app| {
                let shared = MediaHub::global().latest();
                let has_cover_bmp = app.cover_bmp.is_some();
                app.dispatch_cmd(DashCmd::ApplyMediaSnapshot {
                    snap: shared.snap.clone(),
                    thumb_hash: shared.thumb_hash,
                    has_cover_bmp,
                });
            });
            return LRESULT(0);
        }
        WM_APP_WEATHER => {
            with_app(|app| {
                if let Some(opt_rep) = app.latest_weather.lock().ok().and_then(|mut g| g.take()) {
                    app.dispatch_cmd(DashCmd::ApplyWeather(opt_rep));
                }
            });
            return LRESULT(0);
        }
        WM_APP_ADAPTIVE_THEME => {
            with_app(|app| {
                if let Some(theme) = app.wallpaper_sync.take_latest_adaptive() {
                    app.dispatch_cmd(DashCmd::ApplyAdaptiveTheme(theme));
                }
            });
            return LRESULT(0);
        }
        WM_APP_TRAY => {
            let ev = (lparam.0 & 0xFFFF) as u32;
            if ev == WM_LBUTTONUP {
                with_app(|app| app.toggle_open());
            } else if ev == WM_RBUTTONUP {
                let mut entries = Vec::new();
                with_app(|app| {
                    let lang = app.vm.state.lang();
                    entries.push(TrayMenuEntry::Item {
                        id: 1,
                        label: crate::i18n::tr(
                            lang,
                            "Відкрити панель (Alt + S)",
                            "Open panel (Alt + S)",
                        )
                        .to_string(),
                        checked: false,
                    });
                    let mut theme_items = Vec::new();
                    for (i, th) in app.vm.state.themes.iter().enumerate() {
                        let tname = if i == 0 {
                            crate::i18n::tr(lang, "Авто (шпалери)", "Auto (Wallpaper)").to_string()
                        } else {
                            th.name.to_string()
                        };
                        theme_items.push((
                            100 + i as u32,
                            tname,
                            app.vm.state.cfg.theme_index == i,
                        ));
                    }
                    entries.push(TrayMenuEntry::SubMenu {
                        label: crate::i18n::tr(lang, "Тема оформлення", "Appearance theme")
                            .to_string(),
                        items: theme_items,
                    });
                    entries.push(TrayMenuEntry::Item {
                        id: 2,
                        label: crate::i18n::tr(
                            lang,
                            "Автозапуск із Windows",
                            "Launch with Windows",
                        )
                        .to_string(),
                        checked: is_suite_autostart_enabled(),
                    });
                    entries.push(TrayMenuEntry::Item {
                        id: 4,
                        label: crate::i18n::tr(
                            lang,
                            "Лаунчер і налаштування Suite",
                            "Suite Launcher & Settings",
                        )
                        .to_string(),
                        checked: false,
                    });
                    entries.push(TrayMenuEntry::Separator);
                    entries.push(TrayMenuEntry::Item {
                        id: 3,
                        label: crate::i18n::tr(lang, "Вийти з панелі", "Quit Control Centre")
                            .to_string(),
                        checked: false,
                    });
                });

                if let Some(cmd) = show_tray_popup_menu(hwnd, &entries) {
                    let mut quit_now = false;
                    with_app(|app| match cmd {
                        1 => app.toggle_open(),
                        2 => {
                            std::thread::spawn(|| {
                                let cur = is_suite_autostart_enabled();
                                set_suite_autostart_enabled(!cur);
                            });
                        }
                        3 => quit_now = true,
                        4 => open_launcher_window(),
                        100..=105 => app.dispatch_cmd(DashCmd::SelectTheme((cmd - 100) as usize)),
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
                if !app.vm.state.is_open || app.vm.state.is_animating {
                    return;
                }
                if app.vm.state.drag_slider != 0 {
                    let ds = app.vm.state.drag_slider;
                    app.apply_slider_at(ds, pt.x);
                    return;
                }
                let dpi = app.vm.state.dpi;
                let h = app.hits.hit_test(pt, app.vm.state.themes.len());
                app.on_slider_hover = DashHitMap::expand_hit(app.hits.r_vol_track, dpi).contains_pt(pt)
                    || DashHitMap::expand_hit(app.hits.r_bright_track, dpi).contains_pt(pt);
                USE_HAND_ATOMIC.store(h != 0 || app.on_slider_hover, Ordering::Relaxed);
                if h != app.vm.state.hover_id {
                    app.vm.state.hover_id = h;
                    let ox = app.vm.state.open_x;
                    app.render_dashboard(ox);
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            USE_HAND_ATOMIC.store(false, Ordering::Relaxed);
            with_app(|app| {
                app.tracking_mouse = false;
                app.on_slider_hover = false;
                if app.vm.state.drag_slider == 0 && app.vm.state.hover_id != 0 {
                    app.vm.state.hover_id = 0;
                    if app.vm.state.is_open && !app.vm.state.is_animating {
                        let ox = app.vm.state.open_x;
                        app.render_dashboard(ox);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            let hand = USE_HAND_ATOMIC.load(Ordering::Relaxed)
                || DRAG_SLIDER_ATOMIC.load(Ordering::Relaxed);
            if let Ok(cur) = LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }) {
                let _ = SetCursor(cur);
            }
            return LRESULT(1);
        }
        WM_LBUTTONDOWN => {
            let pt = unpack_pt(lparam);
            with_app(|app| {
                if !app.vm.state.is_open || app.vm.state.is_animating {
                    return;
                }
                let dpi = app.vm.state.dpi;
                if DashHitMap::expand_hit(app.hits.r_vol_track, dpi).contains_pt(pt) {
                    app.vm.state.drag_slider = 1;
                    DRAG_SLIDER_ATOMIC.store(true, Ordering::Relaxed);
                    let _ = SetCapture(hwnd);
                    app.apply_slider_at(1, pt.x);
                    return;
                }
                if DashHitMap::expand_hit(app.hits.r_bright_track, dpi).contains_pt(pt) {
                    app.vm.state.drag_slider = 2;
                    DRAG_SLIDER_ATOMIC.store(true, Ordering::Relaxed);
                    let _ = SetCapture(hwnd);
                    app.apply_slider_at(2, pt.x);
                    return;
                }

                let h = app.hits.hit_test(pt, app.vm.state.themes.len());
                match h {
                    1 => app.dispatch_cmd(DashCmd::MediaPrev),
                    2 => app.dispatch_cmd(DashCmd::MediaTogglePlay),
                    3 => app.dispatch_cmd(DashCmd::MediaNext),
                    4 => app.dispatch_cmd(DashCmd::ToggleMute),
                    10 => {
                        app.slide_close();
                        std::thread::spawn(|| {
                            std::thread::sleep(Duration::from_millis(180));
                            shell_open_uri("ms-screenclip:");
                        });
                    }
                    11 => {
                        app.slide_close();
                        broadcast_msg(MSG_DESKTOP2_TOGGLE, 0);
                    }
                    12 => {
                        app.slide_close();
                        lock_workstation();
                    }
                    13 => {
                        app.slide_close();
                        suspend_system();
                    }
                    20..=25 => app.dispatch_cmd(DashCmd::SelectTheme((h - 20) as usize)),
                    30 => app.dispatch_cmd(DashCmd::ToggleForecast),
                    31 => {
                        let now = LocalClock::now();
                        app.dispatch_cmd(DashCmd::ToggleCalendar {
                            now_year: now.year as i32,
                            now_month: now.month as i32,
                        });
                    }
                    32 => app.dispatch_cmd(DashCmd::StepCalendarMonth(-1)),
                    33 => app.dispatch_cmd(DashCmd::StepCalendarMonth(1)),
                    40 => app.dispatch_cmd(DashCmd::ToggleWifiRadio),
                    41 => app.dispatch_cmd(DashCmd::ToggleBtRadio),
                    42 => app.dispatch_cmd(DashCmd::CycleAudioOutput),
                    43 => app.dispatch_cmd(DashCmd::ToggleWifiDrawer),
                    44 => app.dispatch_cmd(DashCmd::ToggleBtDrawer),
                    60..=75 => app.dispatch_cmd(DashCmd::ActivateDrawerItem((h - 60) as usize)),
                    79 => app.dispatch_cmd(DashCmd::OpenDrawerSettings),
                    80 => app.dispatch_cmd(DashCmd::ToggleDevBar),
                    90..=97 => app.dispatch_cmd(DashCmd::OpenDevPort((h - 90) as usize)),
                    100..=107 => app.dispatch_cmd(DashCmd::KillDevPort((h - 100) as usize)),
                    _ => {}
                }
            });
            return LRESULT(0);
        }
        WM_DPICHANGED | WM_DISPLAYCHANGE => {
            with_app(|app| {
                app.vm.state.dpi = get_window_dpi_scale(hwnd);
                app.refresh_monitor_layout();
                if app.vm.state.is_open && !app.vm.state.is_animating {
                    app.resize_and_redraw_open();
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            DRAG_SLIDER_ATOMIC.store(false, Ordering::Relaxed);
            with_app(|app| {
                app.vm.state.drag_slider = 0;
            });
            let _ = ReleaseCapture();
            return LRESULT(0);
        }
        WM_CAPTURECHANGED => {
            DRAG_SLIDER_ATOMIC.store(false, Ordering::Relaxed);
            with_app(|app| {
                app.vm.state.drag_slider = 0;
            });
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            if wparam.0 as u16 == VK_ESCAPE.0 {
                with_app(|app| {
                    if app.vm.state.is_open {
                        app.slide_close();
                    }
                });
            }
            return LRESULT(0);
        }
        WM_DESTROY => {
            with_app(|app| app.remove_outside_click_hook());
            let _ = UnregisterHotKey(hwnd, HOTKEY_ID);
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {
            let tm = TOGGLE_MSG_ATOMIC.load(Ordering::Relaxed);
            if tm != 0 && msg == tm {
                with_app(|app| app.toggle_open());
                return LRESULT(0);
            }
            let rm = RELOAD_MSG_ATOMIC.load(Ordering::Relaxed);
            if rm != 0 && msg == rm {
                with_app(|app| {
                    let cfg = app.cfg_repo.load();
                    app.dispatch_cmd(DashCmd::ReloadConfig(cfg));
                });
                return LRESULT(0);
            }
            let srm = SUITE_RELOAD_MSG_ATOMIC.load(Ordering::Relaxed);
            if srm != 0 && msg == srm {
                with_app(|app| {
                    app.apply_suite_settings();
                    if app.vm.state.is_open && !app.vm.state.is_animating {
                        app.resize_and_redraw_open();
                    }
                });
                return LRESULT(0);
            }
            let am = ACTION_MSG_ATOMIC.load(Ordering::Relaxed);
            if am != 0 && msg == am {
                if wparam.0 == ACT_MODULE_QUIT {
                    let _ = DestroyWindow(hwnd);
                }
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
                    let next_cfg = app.cfg_repo.load();
                    let next_themes = load_all_themes_with_adaptive().to_vec();
                    let changed = next_cfg.theme_index != app.vm.state.cfg.theme_index
                        || next_themes != app.vm.state.themes;
                    app.vm.state.cfg = next_cfg;
                    app.vm.state.themes = next_themes;
                    if changed && app.vm.state.is_open && !app.vm.state.is_animating {
                        let ox = app.vm.state.open_x;
                        app.render_dashboard(ox);
                    }
                });
                return LRESULT(0);
            }
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub fn run() {
    set_dpi_aware();
    let Some(instance_guard) = acquire_single_instance(
        "Local\\AetherDashboardMutex",
        "WM_AETHER_DASHBOARD_TOGGLE",
    ) else {
        return;
    };
    RELOAD_MSG_ATOMIC.store(register_window_message(MSG_DASHBOARD_RELOAD), Ordering::Relaxed);
    SUITE_RELOAD_MSG_ATOMIC.store(
        register_window_message(MSG_SUITE_CONFIG_RELOAD),
        Ordering::Relaxed,
    );
    ACTION_MSG_ATOMIC.store(register_window_message(MSG_DASHBOARD_ACTION), Ordering::Relaxed);
    QUIT_ALL_MSG_ATOMIC.store(register_window_message(MSG_SUITE_QUIT_ALL), Ordering::Relaxed);
    THEME_SYNC_MSG_ATOMIC.store(register_window_message(MSG_THEME_SYNC), Ordering::Relaxed);

    let _com = ComInitGuard::init_sta();

    let suite_cfg = SuiteConfig::load();
    let target_mon = resolve_target_monitor(suite_cfg.target_monitor);
    let dpi = target_mon.dpi_scale;
    let base_dir = exe_dir();
    let cfg_repo = JsonFileStore::<DashboardConfig>::new(base_dir.join("dashboard_config.json"));
    let themes = load_all_themes_with_adaptive();
    let mut cfg = cfg_repo.load();
    cfg.theme_index = cfg.theme_index.min(themes.len().saturating_sub(1));

    let wa = target_mon.work_area;
    let mon = target_mon.bounds;
    let now_clk = LocalClock::now();

    let sections = default_sections();
    let state = DashboardState::new(
        cfg,
        suite_cfg.clone(),
        themes.to_vec(),
        target_mon.index,
        mon,
        wa,
        dpi,
        now_clk.year as i32,
        now_clk.month as i32,
    );
    let mut vm = DashboardViewModel::new(state);
    vm.recalc_dimensions(&sections);

    let (closed_x, top_y, total_w, total_h) = (
        vm.state.closed_x,
        vm.state.top_y,
        vm.state.width,
        vm.state.height,
    );

    unsafe {
        let hinst = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();

        let dash_cls = to_wide("AetherDashboardMainClass");
        let wc_dash = WNDCLASSW {
            lpfnWndProc: Some(dash_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(dash_cls.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc_dash);

        let hz_cls = to_wide("AetherDashboardHotZoneClass");
        let wc_hz = WNDCLASSW {
            lpfnWndProc: Some(hotzone_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(hz_cls.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc_hz);

        let title = to_wide("Aether Control Center");
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            PCWSTR(dash_cls.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            closed_x,
            top_y,
            total_w,
            total_h,
            HWND::default(),
            None,
            hinst,
            None,
        )
        .unwrap_or_default();
        if hwnd.0.is_null() {
            return;
        }

        DASH_HWND_ATOMIC.store(hwnd.0 as isize, Ordering::Relaxed);
        TOGGLE_MSG_ATOMIC.store(instance_guard.toggle_msg, Ordering::Relaxed);

        let hk = suite_cfg.hotkey_dashboard;
        if hk.vk != 0 {
            let _ = RegisterHotKey(hwnd, HOTKEY_ID, HOT_KEY_MODIFIERS(hk.mods), hk.vk);
        }
        let _ = ShowWindow(hwnd, SW_HIDE);

        let hz_w = crate::win_utils::scale(18.0, dpi).max(12);
        let hz_h = crate::win_utils::scale(14.0, dpi).max(10);
        let hz_bounds = RectI::new(mon.right() - hz_w, mon.y, hz_w, hz_h);
        let hz_title = to_wide("");
        let hz_hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            PCWSTR(hz_cls.as_ptr()),
            PCWSTR(hz_title.as_ptr()),
            WS_POPUP,
            hz_bounds.x,
            hz_bounds.y,
            hz_bounds.width,
            hz_bounds.height,
            HWND::default(),
            None,
            hinst,
            None,
        )
        .unwrap_or_default();

        let hit_bmp = Bitmap::new(hz_w, hz_h);
        if let Some(ref b) = hit_bmp {
            if let Some(g) = Graphics::from_bitmap(b) {
                g.clear_transparent_and_setup();
                let br = SolidBrush::new(Color::argb(1, 0, 0, 0));
                g.fill_rect_i(&br, RectI::new(0, 0, hz_w, hz_h));
            }
            if !hz_hwnd.0.is_null() {
                set_layered_bitmap(hz_hwnd, b, hz_bounds.x, hz_bounds.y);
                let _ = ShowWindow(hz_hwnd, SW_SHOWNOACTIVATE);
            }
        }

        let init_lang = SuiteConfig::load().lang();
        let tray = if !is_mutex_alive(MUTEX_LAUNCHER) {
            make_tray_icon().map(|hic| {
                TrayIcon::new(
                    hwnd,
                    1,
                    WM_APP_TRAY,
                    crate::i18n::tr(
                        init_lang,
                        "Aether Control Center (Правий верхній кут / Alt + S)",
                        "Aether Control Centre (Top-right corner / Alt + S)",
                    ),
                    hic,
                )
            })
        } else {
            None
        };

        let (worker_tx, worker_rx) = mpsc::channel::<WorkerCmd>();
        let latest_live: Arc<Mutex<Option<LiveSample>>> = Arc::new(Mutex::new(None));
        let live_writer = Arc::clone(&latest_live);
        let hwnd_val = hwnd.0 as isize;

        std::thread::spawn(move || {
            let mut sys = SystemTelemetry::new();
            sys.sample();
            let mut last_radios = get_radios_state();
            let mut last_audio = get_default_audio_device_name();
            let mut sample_tick: u32 = 0;

            let mut pending_q: std::collections::VecDeque<WorkerCmd> =
                std::collections::VecDeque::with_capacity(16);

            loop {
                let cmd = if let Some(queued) = pending_q.pop_front() {
                    queued
                } else {
                    match worker_rx.recv() {
                        Ok(c) => c,
                        Err(_) => break,
                    }
                };
                while let Ok(extra) = worker_rx.try_recv() {
                    pending_q.push_back(extra);
                }

                let mut wifi_list = None;
                let mut bt_list = None;
                let mut dev_env = None;
                match &cmd {
                    WorkerCmd::SetVol(v) => {
                        let mut latest_v = *v;
                        pending_q.retain(|item| match item {
                            WorkerCmd::SetVol(newer) => {
                                latest_v = *newer;
                                false
                            }
                            _ => true,
                        });
                        set_master_volume(latest_v);
                        continue;
                    }
                    WorkerCmd::ToggleMute => {
                        toggle_master_mute();
                        continue;
                    }
                    WorkerCmd::SetBright(b) => {
                        // Coalesce all backlogged DDC/CI / WMI brightness writes into a single latest transaction!
                        let mut latest_b = *b;
                        pending_q.retain(|item| match item {
                            WorkerCmd::SetBright(newer) => {
                                latest_b = *newer;
                                false
                            }
                            _ => true,
                        });
                        set_laptop_brightness(latest_b);
                        continue;
                    }
                    WorkerCmd::ToggleWifi => {
                        toggle_radio(true);
                        std::thread::sleep(Duration::from_millis(240));
                        last_radios = get_radios_state();
                        wifi_list = Some(list_wifi_networks());
                    }
                    WorkerCmd::ToggleBt => {
                        toggle_radio(false);
                        std::thread::sleep(Duration::from_millis(240));
                        last_radios = get_radios_state();
                        bt_list = Some(list_bluetooth_devices());
                    }
                    WorkerCmd::CycleAudio => {
                        if let Some(next_name) = cycle_audio_output_device() {
                            last_audio = next_name;
                        } else {
                            last_audio = get_default_audio_device_name();
                        }
                    }
                    WorkerCmd::ScanWifi => {
                        wifi_list = Some(list_wifi_networks());
                    }
                    WorkerCmd::ConnectWifi { ssid, disconnect } => {
                        if *disconnect {
                            disconnect_wifi();
                        } else {
                            let _ = connect_wifi_network(ssid);
                        }
                        std::thread::sleep(Duration::from_millis(350));
                        wifi_list = Some(list_wifi_networks());
                    }
                    WorkerCmd::ScanBt => {
                        bt_list = Some(list_bluetooth_devices());
                    }
                    WorkerCmd::ToggleBtDev { address, connect } => {
                        let _ = toggle_bt_device_audio(*address, *connect);
                        std::thread::sleep(Duration::from_millis(350));
                        bt_list = Some(list_bluetooth_devices());
                    }
                    WorkerCmd::ScanDevEnv => {
                        dev_env = Some(sample_dev_env());
                    }
                    WorkerCmd::KillDevPid(pid) => {
                        let _ = kill_process_by_pid(*pid);
                        std::thread::sleep(Duration::from_millis(180));
                        dev_env = Some(sample_dev_env());
                    }
                    WorkerCmd::Sample { .. } => {
                        sample_tick = sample_tick.wrapping_add(1);
                        if sample_tick % 3 == 1 {
                            last_radios = get_radios_state();
                            last_audio = get_default_audio_device_name();
                            dev_env = Some(sample_dev_env());
                        }
                        if sample_tick % 5 == 1 {
                            bt_list = Some(list_bluetooth_devices());
                        }
                    }
                }

                let read_br = match cmd {
                    WorkerCmd::Sample { read_brightness } => read_brightness,
                    _ => false,
                };

                sys.sample();
                let (vol_pct, vol_muted) = get_master_volume();
                let bright_pct = if read_br {
                    Some(get_laptop_brightness())
                } else {
                    None
                };

                if let Ok(mut g) = live_writer.lock() {
                    *g = Some(LiveSample {
                        cpu_pct: sys.cpu_pct,
                        ram_pct: sys.ram_pct,
                        bat_pct: sys.bat_pct,
                        bat_charging: sys.bat_charging,
                        vol_pct,
                        vol_muted,
                        bright_pct,
                        radios: last_radios,
                        audio_device: last_audio.clone(),
                        wifi_list,
                        bt_list,
                        dev_env,
                    });
                }
                let target = HWND(hwnd_val as *mut std::ffi::c_void);
                let _ = PostMessageW(target, WM_APP_LIVE_DATA, WPARAM(0), LPARAM(0));
            }
        });

        let media_sub = MediaHub::global().subscribe(hwnd, WM_APP_MEDIA_HUB);

        let we_dir = find_wallpaper_engine_dir();
        let we_cfg_path = we_dir.as_ref().map(|d| d.join("config.json"));
        let last_we_cfg_mtime = we_cfg_path
            .as_ref()
            .and_then(|p| std::fs::metadata(p).ok())
            .and_then(|m| m.modified().ok());

        let we_flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        let win_hooks = vec![
            SetWinEventHook(0x0003, 0x0003, None, Some(dash_win_event_proc), 0, 0, we_flags),
            SetWinEventHook(0x0016, 0x0017, None, Some(dash_win_event_proc), 0, 0, we_flags),
            SetWinEventHook(0x8002, 0x8003, None, Some(dash_win_event_proc), 0, 0, we_flags),
            SetWinEventHook(0x800B, 0x800B, None, Some(dash_win_event_proc), 0, 0, we_flags),
        ];

        let mut app = DashApp {
            hwnd,
            toggle_msg: instance_guard.toggle_msg,
            cfg_repo,
            vm,
            hits: DashHitMap::default(),
            sections,
            hot_zone: HotZoneState {
                hwnd: hz_hwnd,
                bounds: hz_bounds,
                hit_bmp,
                tracking_mouse: false,
                corner_enter_at: None,
                corner_triggered: false,
            },
            _tray: tray,
            anim_start: Instant::now(),
            surface: None,
            shell_cache: PixelLayerCache::new(),
            hires_timer: HiResTimerGuard::new(),
            backdrop_rev: 0,
            cover_bmp: None,
            _media_sub: Some(media_sub),
            worker_tx,
            latest_live,
            latest_weather: Arc::new(Mutex::new(None)),
            on_slider_hover: false,
            tracking_mouse: false,
            we_cfg_path,
            last_we_cfg_mtime,
            wallpaper_sync: WallpaperSyncService::new(we_dir.clone()),
            mouse_hook: HHOOK::default(),
            win_hooks,
            backdrop: FrostedBackdrop::new(),
        };

        app.recalc_dimensions();
        app.update_hotzone_visibility_now();
        app.spawn_weather_fetch();
        app.spawn_wallpaper_sync();

        APP.with(|cell| {
            *cell.borrow_mut() = Some(app);
        });

        let _ = SetTimer(hwnd, TIMER_WEATHER, 20 * 60 * 1000, None);
        if we_dir.is_some() {
            let _ = SetTimer(hwnd, TIMER_WE_POLL, 5000, None);
        }
        let dir_watcher =
            we_dir.and_then(|d| spawn_dir_watcher(d, hwnd.0 as isize, WM_APP_WE_FS_EVENT, true));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        DASH_HWND_ATOMIC.store(0, Ordering::Relaxed);
        DASH_OPEN_ATOMIC.store(false, Ordering::Relaxed);
        DRAG_SLIDER_ATOMIC.store(false, Ordering::Relaxed);
        drop(dir_watcher);
        let _ = UnregisterHotKey(hwnd, HOTKEY_ID);
        with_app(|app| {
            app.remove_outside_click_hook();
            for h in app.win_hooks.drain(..) {
                if !h.is_invalid() {
                    let _ = UnhookWinEvent(h);
                }
            }
            if !app.hot_zone.hwnd.0.is_null() {
                let _ = DestroyWindow(app.hot_zone.hwnd);
                app.hot_zone.hwnd = HWND::default();
            }
        });
        let _ = DestroyWindow(hwnd);
        APP.with(|cell| {
            *cell.borrow_mut() = None;
        });
    }
}
