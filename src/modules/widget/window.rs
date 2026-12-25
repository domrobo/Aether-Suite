//! Win32 Window Host, Effect Executor, WinEventHook, Tray & Context Menu for the Media Widget.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent,
    UnregisterHotKey, HOT_KEY_MODIFIERS, TME_LEAVE, TRACKMOUSEEVENT, VK_CONTROL, VK_ESCAPE,
    VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW,
    GetMessageW, KillTimer, LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassW, SetCursor,
    SetForegroundWindow, SetTimer, SetWindowPos, SetWindowsHookExW, ShowWindow, TranslateMessage,
    UnhookWindowsHookEx, HHOOK, HWND_TOPMOST, IDC_ARROW, IDC_HAND, KBDLLHOOKSTRUCT, MSG,
    SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE,
    WH_KEYBOARD_LL, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_ACTIVATE, WM_APP,
    WM_CAPTURECHANGED, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_HOTKEY,
    WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::core::config_store::{ConfigRepository, JsonFileStore};
use crate::core::media_hub::{MediaCmd, MediaHub, MediaSubGuard};
use crate::core::render_cache::PixelLayerCache;
use crate::ecosystem::{fetch_synced_lyrics, LyricsTrack};
use crate::gdip::{Bitmap, Graphics, LayeredSurface, PointI, RectI};
use crate::modules::widget::model::{
    WidgetHitMap, WidgetMenuAct, WidgetMenuRow, WidgetShellKey, WidgetState,
};
use crate::modules::widget::view::{build_tray_icon, extract_accent_color};
use crate::modules::widget::viewmodel::{WidgetCmd, WidgetEffect, WidgetViewModel};
use crate::suite_ipc::{
    broadcast_msg, is_mutex_alive, is_suite_autostart_enabled, open_launcher_window,
    set_suite_autostart_enabled, HotkeyBinding, SuiteConfig, WidgetConfig, ACT_MODULE_QUIT,
    ACT_WIDGET_RESET_POS, ACT_WIDGET_SHOW_PEEK, MSG_ISLAND_MANUAL_TRACK, MSG_SUITE_CONFIG_RELOAD,
    MSG_SUITE_QUIT_ALL, MSG_THEME_SYNC, MSG_WIDGET_ACTION, MSG_WIDGET_RELOAD, MSG_WIDGET_TOGGLE,
    MUTEX_LAUNCHER, MUTEX_WIDGET,
};
use crate::sys_controls::{get_master_volume, set_master_volume};
use crate::theme::load_active_theme;
use crate::tray::{show_tray_popup_menu, TrayIcon, TrayMenuEntry};
use crate::win_utils::{
    acquire_single_instance, apply_window_blur_clipped, cursor_pos, exe_dir, get_window_dpi_scale,
    is_widget_area_clear, register_window_message, resolve_target_monitor, set_dpi_aware, to_wide,
    ComInitGuard, FrostedBackdrop,
};

const HOTKEY_ID: i32 = 9055;
const MOD_NOREPEAT: u32 = 0x4000;
const WA_INACTIVE: usize = 0;

const TIMER_ANIM: usize = 2;
const TIMER_VIS_DEBOUNCE: usize = 3;
const TIMER_VOL_OSD: usize = 4;

const WM_APP_TRAY: u32 = WM_APP + 20;
const WM_APP_SMTC_SNAP: u32 = WM_APP + 21;
const WM_APP_WINEVENT: u32 = WM_APP + 22;
const WM_APP_VOL_OSD: u32 = WM_APP + 23;
const WM_APP_LYRICS: u32 = WM_APP + 24;
const WM_APP_HOTKEY_FALLBACK: u32 = WM_APP + 25;

pub(super) struct WidgetMenuState {
    pub hwnd: HWND,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub menu_w: i32,
    pub menu_h: i32,
    pub pad: i32,
    pub rows: Vec<WidgetMenuRow>,
    pub hover_row: i32,
    pub dragging_slider: bool,
    pub tracking_mouse: bool,
    pub slider_track_rect: RectI,
    pub bmp: Option<Bitmap>,
}

#[allow(dead_code)]
pub(super) struct WidgetApp {
    pub hwnd: HWND,
    pub toggle_msg: u32,
    pub cfg_repo: JsonFileStore<WidgetConfig>,
    pub vm: WidgetViewModel,
    pub hits: WidgetHitMap,

    pub surface: Option<LayeredSurface>,
    pub shell_cache: PixelLayerCache<WidgetShellKey>,
    pub anim_interval_ms: u32,
    pub backdrop: FrostedBackdrop,
    pub backdrop_rev: u64,
    pub was_visible_on_screen: bool,
    pub cover_bmp: Option<Bitmap>,
    pub prev_cover_bmp: Option<Bitmap>,

    pub vol_tx: mpsc::Sender<i32>,
    pub _media_sub: Option<MediaSubGuard>,
    pub latest_lyrics: Arc<Mutex<Option<(String, Option<LyricsTrack>)>>>,

    pub dragging: bool,
    pub tracking_mouse: bool,
    pub drag_start_screen: PointI,
    pub drag_orig_pos: PointI,

    pub menu: Option<WidgetMenuState>,
    pub _tray: Option<TrayIcon>,
    pub hooks: Vec<HWINEVENTHOOK>,
    pub kb_fallback_hook: HHOOK,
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
static FALLBACK_HK_MODS: AtomicU32 = AtomicU32::new(0);
static FALLBACK_HK_VK: AtomicU32 = AtomicU32::new(0);
static FALLBACK_HK_DOWN: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn kb_hotkey_fallback_hook(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code >= 0 {
        let want_vk = FALLBACK_HK_VK.load(Ordering::Relaxed);
        if want_vk != 0 {
            let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            let msg = wparam.0 as u32;
            if (msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN) && (kb.flags.0 & 0x10) == 0 {
                if kb.vkCode == want_vk {
                    let want_mods = FALLBACK_HK_MODS.load(Ordering::Relaxed) & 0x0F;
                    let alt = (kb.flags.0 & 0x20) != 0
                        || (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;
                    let ctrl = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
                    let shift = (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0;
                    let win = ((GetAsyncKeyState(VK_LWIN.0 as i32) as u16 & 0x8000) != 0)
                        || ((GetAsyncKeyState(VK_RWIN.0 as i32) as u16 & 0x8000) != 0);
                    let cur_mods = (alt as u32)
                        | ((ctrl as u32) << 1)
                        | ((shift as u32) << 2)
                        | ((win as u32) << 3);
                    if cur_mods == want_mods {
                        if !FALLBACK_HK_DOWN.swap(true, Ordering::Relaxed) {
                            let w = WIDGET_HWND_ATOMIC.load(Ordering::Relaxed);
                            if w != 0 {
                                let _ = PostMessageW(
                                    HWND(w as *mut std::ffi::c_void),
                                    WM_APP_HOTKEY_FALLBACK,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            }
                        }
                        return LRESULT(1);
                    }
                }
            } else if (msg == WM_KEYUP || msg == WM_SYSKEYUP) && kb.vkCode == want_vk {
                FALLBACK_HK_DOWN.store(false, Ordering::Relaxed);
            }
        }
    }
    CallNextHookEx(HHOOK::default(), code, wparam, lparam)
}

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

impl WidgetApp {
    pub(super) fn s(&self, v: f32) -> i32 {
        self.vm.s(v)
    }

    pub(super) fn dispatch_cmd(&mut self, cmd: WidgetCmd) {
        let effects = self.vm.dispatch(cmd);
        self.execute_effects(effects);
    }

    fn execute_effects(&mut self, effects: Vec<WidgetEffect>) {
        for eff in effects {
            match eff {
                WidgetEffect::SaveConfig => {
                    self.cfg_repo.save(&self.vm.state.cfg);
                }
                WidgetEffect::SetAnimTimer(on) => {
                    self.sync_anim_timer_cadence(on);
                }
                WidgetEffect::UpdateCoverBitmap => {
                    let bytes = self.vm.state.snap.thumb_bytes.clone();
                    self.update_cover_bitmap(bytes.as_deref());
                    let mut timer_fx = Vec::new();
                    self.vm.sync_anim_timer_effect(&mut timer_fx);
                    if !timer_fx.is_empty() {
                        self.execute_effects(timer_fx);
                    }
                }
                WidgetEffect::ClearPrevCoverBitmap => {
                    self.prev_cover_bmp = None;
                }
                WidgetEffect::FetchLyrics {
                    track_key,
                    artist,
                    title,
                } => {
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
                WidgetEffect::SendMedia(cmd) => {
                    MediaHub::global().send(cmd);
                }
                WidgetEffect::BroadcastIslandTrack(code) => {
                    broadcast_msg(MSG_ISLAND_MANUAL_TRACK, code);
                }
                WidgetEffect::SetVolumeDelta(step) => {
                    let _ = self.vol_tx.send(step);
                }
                WidgetEffect::StartVolOsdTimer => unsafe {
                    let _ = KillTimer(self.hwnd, TIMER_VOL_OSD);
                    let _ = SetTimer(self.hwnd, TIMER_VOL_OSD, 1200, None);
                },
                WidgetEffect::UpdateDimensions => {
                    self.surface = None;
                    self.apply_blur_now();
                }
                WidgetEffect::ApplyBlur => {
                    self.apply_blur_now();
                }
                WidgetEffect::UpdateVisibility => {
                    self.update_desktop_visibility_now();
                }
                WidgetEffect::Render => {
                    if self.vm.state.anim_timer_on {
                        self.sync_anim_timer_cadence(true);
                    }
                    self.render_widget();
                }
                WidgetEffect::RedrawMenu => {
                    self.render_menu();
                }
            }
        }
    }

    fn sync_anim_timer_cadence(&mut self, on: bool) {
        if self.hwnd.0.is_null() {
            return;
        }
        unsafe {
            if !on {
                if self.anim_interval_ms != 0 {
                    let _ = KillTimer(self.hwnd, TIMER_ANIM);
                    self.anim_interval_ms = 0;
                }
                return;
            }
            let st = &self.vm.state;
            let fast = self.vm.has_pending_ui_anim() || st.cover_fade < 1.0 || st.has_prev_cover;
            let want_ms = if fast { 16 } else { 65 };
            if self.anim_interval_ms != want_ms {
                let _ = SetTimer(self.hwnd, TIMER_ANIM, want_ms, None);
                self.anim_interval_ms = want_ms;
            }
        }
    }

    fn apply_blur_now(&self) {
        let st = &self.vm.state;
        let card = RectI::new(st.shadow_pad, st.shadow_pad, st.card_w, st.card_h);
        let rad = if st.cfg.compact_mode {
            self.s(22.0)
        } else {
            self.s(24.0)
        };
        apply_window_blur_clipped(
            self.hwnd,
            st.suite_cfg.acrylic_blur_enabled,
            true,
            st.suite_cfg.acrylic_blur_opacity,
            Some((card, rad)),
        );
    }

    fn remove_kb_fallback_hook(&mut self) {
        FALLBACK_HK_MODS.store(0, Ordering::Relaxed);
        FALLBACK_HK_VK.store(0, Ordering::Relaxed);
        FALLBACK_HK_DOWN.store(false, Ordering::Relaxed);
        if !self.kb_fallback_hook.is_invalid() {
            unsafe {
                let _ = UnhookWindowsHookEx(self.kb_fallback_hook);
            }
            self.kb_fallback_hook = HHOOK::default();
        }
    }

    fn register_widget_hotkey(&mut self, hk: HotkeyBinding) {
        self.remove_kb_fallback_hook();
        unsafe {
            let _ = UnregisterHotKey(self.hwnd, HOTKEY_ID);
            if hk.vk == 0 {
                return;
            }
            if RegisterHotKey(
                self.hwnd,
                HOTKEY_ID,
                HOT_KEY_MODIFIERS(hk.mods | MOD_NOREPEAT),
                hk.vk,
            )
            .is_err()
            {
                // Another application (e.g. NVIDIA/AMD overlay or chat client) owns RegisterHotKey
                // for this combination — install a lightweight WH_KEYBOARD_LL fallback hook so
                // Alt+M still responds reliably.
                FALLBACK_HK_MODS.store(hk.mods, Ordering::Relaxed);
                FALLBACK_HK_VK.store(hk.vk, Ordering::Relaxed);
                FALLBACK_HK_DOWN.store(false, Ordering::Relaxed);
                let hinst = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
                if let Ok(h) = SetWindowsHookExW(
                    WH_KEYBOARD_LL,
                    Some(kb_hotkey_fallback_hook),
                    hinst,
                    0,
                ) {
                    self.kb_fallback_hook = h;
                }
            }
        }
    }

    fn is_area_clear_now(&self) -> bool {
        let st = &self.vm.state;
        let card_screen = RectI::new(
            st.left + st.shadow_pad,
            st.top + st.shadow_pad,
            st.card_w,
            st.card_h,
        );
        is_widget_area_clear(self.hwnd, card_screen)
    }

    fn toggle_visibility_now(&mut self) {
        let area_clear = self.is_area_clear_now();
        self.dispatch_cmd(WidgetCmd::ToggleVisibility { area_clear });
    }

    fn apply_suite_settings(&mut self) {
        let sc = SuiteConfig::load();
        self.register_widget_hotkey(sc.hotkey_widget);
        let mon = resolve_target_monitor(sc.target_monitor);
        self.vm.state.mon_bounds = mon.bounds;
        self.vm.state.work_area = mon.work_area;
        self.vm.state.dpi = mon.dpi_scale;
        self.surface = None;
        if !sc.acrylic_blur_enabled {
            self.backdrop.clear();
        }
        self.dispatch_cmd(WidgetCmd::ApplySuiteConfig(sc));
    }

    fn update_desktop_visibility_now(&mut self) {
        if self.hwnd.0.is_null() {
            return;
        }
        unsafe {
            if self.vm.state.cfg.is_hidden {
                self.vm.state.peek_on_top = false;
                self.was_visible_on_screen = false;
                let _ = ShowWindow(self.hwnd, SW_HIDE);
                self.surface = None;
                self.shell_cache.clear();
                self.backdrop.clear();
                crate::render::release_render_caches();
                self.dispatch_cmd(WidgetCmd::SetAutoHiddenByApp(false));
                return;
            }
            if self.vm.state.cfg.always_on_top || self.vm.state.peek_on_top {
                let becoming_visible = !self.was_visible_on_screen;
                if self.vm.state.suite_cfg.acrylic_blur_enabled {
                    if becoming_visible || !self.backdrop.has_capture() {
                        self.backdrop.capture_monitor(self.vm.state.mon_bounds);
                        self.backdrop_rev = self.backdrop_rev.wrapping_add(1);
                    }
                } else {
                    self.backdrop.clear();
                }
                self.vm.state.win_alpha = 1.0;
                self.was_visible_on_screen = true;
                let st = &self.vm.state;
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    st.left,
                    st.top,
                    st.width,
                    st.height,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                self.dispatch_cmd(WidgetCmd::SetAutoHiddenByApp(false));
                let mut fx = Vec::new();
                self.vm.sync_anim_timer_effect(&mut fx);
                self.execute_effects(fx);
                self.render_widget();
                return;
            }

            let st = &self.vm.state;
            let card_screen = RectI::new(
                st.left + st.shadow_pad,
                st.top + st.shadow_pad,
                st.card_w,
                st.card_h,
            );
            let clear = is_widget_area_clear(self.hwnd, card_screen);
            let was_hidden = self.vm.state.is_auto_hidden_by_app;
            if clear {
                let becoming_visible = !self.was_visible_on_screen || was_hidden;
                if self.vm.state.suite_cfg.acrylic_blur_enabled {
                    if becoming_visible || !self.backdrop.has_capture() {
                        self.backdrop.capture_monitor(self.vm.state.mon_bounds);
                        self.backdrop_rev = self.backdrop_rev.wrapping_add(1);
                    }
                } else {
                    self.backdrop.clear();
                }
                self.vm.state.win_alpha = 1.0;
                self.was_visible_on_screen = true;
                let st = &self.vm.state;
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    st.left,
                    st.top,
                    st.width,
                    st.height,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                self.dispatch_cmd(WidgetCmd::SetAutoHiddenByApp(false));
                let mut fx = Vec::new();
                self.vm.sync_anim_timer_effect(&mut fx);
                self.execute_effects(fx);
                self.render_widget();
            } else {
                self.was_visible_on_screen = false;
                let _ = ShowWindow(self.hwnd, SW_HIDE);
                self.surface = None;
                self.shell_cache.clear();
                self.backdrop.clear();
                crate::render::release_render_caches();
                self.dispatch_cmd(WidgetCmd::SetAutoHiddenByApp(true));
            }
        }
    }

    fn update_cover_bitmap(&mut self, bytes: Option<&[u8]>) {
        let had_old = if let Some(old) = self.cover_bmp.take() {
            self.prev_cover_bmp = Some(old);
            true
        } else {
            false
        };

        let Some(raw_bytes) = bytes else {
            self.prev_cover_bmp = None;
            self.vm.notify_cover_replaced(false, None);
            return;
        };
        let Some(raw) = Bitmap::from_bytes(raw_bytes) else {
            self.prev_cover_bmp = None;
            self.vm.notify_cover_replaced(false, None);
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
        let accent = extract_accent_color(&resized);
        self.cover_bmp = Some(resized);
        self.vm.notify_cover_replaced(had_old, Some(accent));
    }

    fn take_menu_hwnd(&mut self) -> Option<HWND> {
        self.menu
            .take()
            .map(|m| m.hwnd)
            .filter(|h| !h.0.is_null())
    }

    fn close_menu(&mut self) {
        if let Some(m_hwnd) = self.take_menu_hwnd() {
            unsafe {
                let _ = DestroyWindow(m_hwnd);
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
                text: crate::i18n::tr(
                    self.vm.state.suite_cfg.lang(),
                    "Компактний режим",
                    "Compact mode",
                ),
                is_danger: false,
                act: Some(WidgetMenuAct::ToggleCompact),
                bounds: RectI::empty(),
            },
            WidgetMenuRow {
                kind: "toggle",
                glyph: "◈",
                text: crate::i18n::tr(
                    self.vm.state.suite_cfg.lang(),
                    "Поверх усіх вікон",
                    "Always on top",
                ),
                is_danger: false,
                act: Some(WidgetMenuAct::ToggleAlwaysOnTop),
                bounds: RectI::empty(),
            },
            WidgetMenuRow {
                kind: "toggle",
                glyph: "⚡",
                text: crate::i18n::tr(
                    self.vm.state.suite_cfg.lang(),
                    "Автозапуск із Windows",
                    "Launch with Windows",
                ),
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
                text: crate::i18n::tr(
                    self.vm.state.suite_cfg.lang(),
                    "Лаунчер і налаштування",
                    "Launcher & Settings",
                ),
                is_danger: false,
                act: Some(WidgetMenuAct::OpenLauncher),
                bounds: RectI::empty(),
            },
            WidgetMenuRow {
                kind: "action",
                glyph: "—",
                text: crate::i18n::tr(
                    self.vm.state.suite_cfg.lang(),
                    "Сховати в трей (Alt + M)",
                    "Hide to tray (Alt + M)",
                ),
                is_danger: false,
                act: Some(WidgetMenuAct::HideToTray),
                bounds: RectI::empty(),
            },
            WidgetMenuRow {
                kind: "action",
                glyph: "✕",
                text: crate::i18n::tr(
                    self.vm.state.suite_cfg.lang(),
                    "Закрити віджет",
                    "Quit widget",
                ),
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

        let wa = self.vm.state.work_area;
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
        self.dispatch_cmd(WidgetCmd::SetCardAlpha(alpha));
    }

    fn execute_menu_act(&mut self, act: WidgetMenuAct) {
        match act {
            WidgetMenuAct::ToggleCompact => self.dispatch_cmd(WidgetCmd::ToggleCompact),
            WidgetMenuAct::ToggleAlwaysOnTop => self.dispatch_cmd(WidgetCmd::ToggleAlwaysOnTop),
            WidgetMenuAct::ToggleStartup => {
                std::thread::spawn(|| {
                    let cur = is_suite_autostart_enabled();
                    set_suite_autostart_enabled(!cur);
                });
            }
            WidgetMenuAct::OpenLauncher => open_launcher_window(),
            WidgetMenuAct::HideToTray => self.toggle_visibility_now(),
            WidgetMenuAct::ExitWidget => unsafe {
                let _ = DestroyWindow(self.hwnd);
            },
        }
    }
}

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
                with_app(|app| app.toggle_visibility_now());
                return LRESULT(0);
            }
        }
        WM_APP_HOTKEY_FALLBACK => {
            with_app(|app| app.toggle_visibility_now());
            return LRESULT(0);
        }
        WM_TIMER => {
            let tid = wparam.0;
            with_app(|app| match tid {
                TIMER_ANIM => app.dispatch_cmd(WidgetCmd::AnimTick),
                TIMER_VIS_DEBOUNCE => {
                    let _ = KillTimer(hwnd, TIMER_VIS_DEBOUNCE);
                    app.update_desktop_visibility_now();
                }
                TIMER_VOL_OSD => {
                    let _ = KillTimer(hwnd, TIMER_VOL_OSD);
                    app.dispatch_cmd(WidgetCmd::SetVolumeOsd(None));
                }
                _ => {}
            });
            return LRESULT(0);
        }
        WM_APP_VOL_OSD => {
            let v = LATEST_VOL_OSD.load(Ordering::Relaxed);
            if v >= 0 {
                with_app(|app| app.dispatch_cmd(WidgetCmd::SetVolumeOsd(Some(v))));
            }
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let step = if delta > 0 { 4 } else { -4 };
            with_app(|app| app.dispatch_cmd(WidgetCmd::AdjustVolume(step)));
            return LRESULT(0);
        }
        WM_DPICHANGED | WM_DISPLAYCHANGE => {
            with_app(|app| {
                app.vm.state.dpi = get_window_dpi_scale(hwnd);
                let mon = resolve_target_monitor(app.vm.state.suite_cfg.target_monitor);
                app.vm.state.mon_bounds = mon.bounds;
                app.vm.state.work_area = mon.work_area;
                app.vm.recalc_dimensions();
                app.vm.recalc_position();
                app.surface = None;
                app.apply_blur_now();
                app.update_desktop_visibility_now();
            });
            return LRESULT(0);
        }
        WM_APP_WINEVENT => {
            let _ = KillTimer(hwnd, TIMER_VIS_DEBOUNCE);
            let _ = SetTimer(hwnd, TIMER_VIS_DEBOUNCE, 15, None);
            return LRESULT(0);
        }
        WM_APP_LYRICS => {
            with_app(|app| {
                let res = app.latest_lyrics.lock().ok().and_then(|mut g| g.take());
                if let Some((track_key, track)) = res {
                    app.dispatch_cmd(WidgetCmd::ApplyLyricsResult { track_key, track });
                }
            });
            return LRESULT(0);
        }
        WM_APP_SMTC_SNAP => {
            with_app(|app| {
                let shared = MediaHub::global().latest();
                let has_cover_bmp = app.cover_bmp.is_some();
                app.dispatch_cmd(WidgetCmd::ApplySnapshot {
                    snap: shared.snap.clone(),
                    thumb_hash: shared.thumb_hash,
                    has_cover_bmp,
                });
            });
            return LRESULT(0);
        }
        WM_APP_TRAY => {
            let ev = (lparam.0 & 0xFFFF) as u32;
            if ev == WM_LBUTTONUP {
                with_app(|app| app.toggle_visibility_now());
            } else if ev == WM_RBUTTONUP {
                let lang = with_app(|app| app.vm.state.suite_cfg.lang())
                    .unwrap_or_else(|| SuiteConfig::load().lang());
                let entries = vec![
                    TrayMenuEntry::Item {
                        id: 1,
                        label: crate::i18n::tr(
                            lang,
                            "Показати / Сховати віджет (Alt + M)",
                            "Show / Hide widget (Alt + M)",
                        )
                        .to_string(),
                        checked: false,
                    },
                    TrayMenuEntry::Item {
                        id: 2,
                        label: crate::i18n::tr(
                            lang,
                            "Скинути позицію (правий нижній кут)",
                            "Reset position (bottom-right corner)",
                        )
                        .to_string(),
                        checked: false,
                    },
                    TrayMenuEntry::Separator,
                    TrayMenuEntry::Item {
                        id: 3,
                        label: crate::i18n::tr(lang, "Вийти з віджета", "Quit widget").to_string(),
                        checked: false,
                    },
                ];
                if let Some(cmd) = show_tray_popup_menu(hwnd, &entries) {
                    with_app(|app| match cmd {
                        1 => app.toggle_visibility_now(),
                        2 => {
                            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                            app.dispatch_cmd(WidgetCmd::ResetPosition);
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
                if app.vm.state.seeking {
                    if app.hits.progress_bar_rect.width > 0 {
                        let frac = ((pt.x - app.hits.progress_bar_rect.x) as f64
                            / app.hits.progress_bar_rect.width as f64)
                            .clamp(0.0, 1.0);
                        app.vm.state.seek_preview_frac = Some(frac);
                        app.render_widget();
                    }
                    return;
                }
                if app.dragging {
                    let cur = cursor_pos();
                    let wa = app.vm.state.work_area;
                    let nx = (app.drag_orig_pos.x + (cur.x - app.drag_start_screen.x)).clamp(
                        wa.left() - app.vm.state.shadow_pad,
                        wa.right() - app.vm.state.card_w - app.vm.state.shadow_pad,
                    );
                    let ny = (app.drag_orig_pos.y + (cur.y - app.drag_start_screen.y)).clamp(
                        wa.top() - app.vm.state.shadow_pad,
                        wa.bottom() - app.vm.state.card_h - app.vm.state.shadow_pad,
                    );
                    app.vm.state.left = nx;
                    app.vm.state.top = ny;
                    let _ = SetWindowPos(
                        hwnd,
                        HWND::default(),
                        nx,
                        ny,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    if app.vm.state.suite_cfg.acrylic_blur_enabled {
                        app.render_widget();
                    }
                    return;
                }
                let h = app
                    .hits
                    .hit_button(pt, app.vm.state.snap.duration_sec, app.vm.state.dpi);
                USE_HAND_ATOMIC.store(h != 0, Ordering::Relaxed);
                if h != app.vm.state.hover_btn {
                    app.vm.state.hover_btn = h;
                    let mut fx = Vec::new();
                    app.vm.sync_anim_timer_effect(&mut fx);
                    app.execute_effects(fx);
                    app.render_widget();
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            USE_HAND_ATOMIC.store(false, Ordering::Relaxed);
            with_app(|app| {
                app.tracking_mouse = false;
                if !app.dragging && app.vm.state.hover_btn != 0 {
                    app.vm.state.hover_btn = 0;
                    let mut fx = Vec::new();
                    app.vm.sync_anim_timer_effect(&mut fx);
                    app.execute_effects(fx);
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
                let h = app
                    .hits
                    .hit_button(pt, app.vm.state.snap.duration_sec, app.vm.state.dpi);
                match h {
                    1 => {
                        app.dispatch_cmd(WidgetCmd::PlaybackPrev);
                        return;
                    }
                    2 => {
                        app.dispatch_cmd(WidgetCmd::TogglePlayOptimistic);
                        return;
                    }
                    3 => {
                        app.dispatch_cmd(WidgetCmd::PlaybackNext);
                        return;
                    }
                    4 => {
                        app.toggle_visibility_now();
                        return;
                    }
                    7 => {
                        app.dispatch_cmd(WidgetCmd::ToggleLyrics);
                        return;
                    }
                    5 => {
                        app.dispatch_cmd(WidgetCmd::CycleSession);
                        return;
                    }
                    6 => {
                        if app.hits.progress_bar_rect.width > 0
                            && app.vm.state.snap.duration_sec > 1.0
                        {
                            let frac = ((pt.x - app.hits.progress_bar_rect.x) as f64
                                / app.hits.progress_bar_rect.width as f64)
                                .clamp(0.0, 1.0);
                            app.vm.state.seeking = true;
                            app.vm.state.seek_preview_frac = Some(frac);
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
                app.drag_orig_pos = PointI::new(app.vm.state.left, app.vm.state.top);
                let _ = SetCapture(hwnd);
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            IS_DRAGGING_ATOMIC.store(false, Ordering::Relaxed);
            with_app(|app| {
                if app.vm.state.seeking {
                    if let Some(frac) = app.vm.state.seek_preview_frac.take() {
                        app.dispatch_cmd(WidgetCmd::SeekCommit(frac));
                    } else {
                        app.vm.state.seeking = false;
                        app.render_widget();
                    }
                    return;
                }
                if app.dragging {
                    app.dragging = false;
                    let left = app.vm.state.left;
                    let top = app.vm.state.top;
                    app.dispatch_cmd(WidgetCmd::FinishDrag { left, top });
                }
            });
            let _ = ReleaseCapture();
            return LRESULT(0);
        }
        WM_CAPTURECHANGED => {
            IS_DRAGGING_ATOMIC.store(false, Ordering::Relaxed);
            with_app(|app| {
                if app.vm.state.seeking {
                    app.vm.state.seeking = false;
                    app.vm.state.seek_preview_frac = None;
                    app.render_widget();
                }
                if app.dragging {
                    app.dragging = false;
                    let left = app.vm.state.left;
                    let top = app.vm.state.top;
                    app.dispatch_cmd(WidgetCmd::FinishDrag { left, top });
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
            with_app(|app| app.remove_kb_fallback_hook());
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {
            let tm = TOGGLE_MSG_ATOMIC.load(Ordering::Relaxed);
            if tm != 0 && msg == tm {
                with_app(|app| app.toggle_visibility_now());
                return LRESULT(0);
            }
            let rm = RELOAD_MSG_ATOMIC.load(Ordering::Relaxed);
            if rm != 0 && msg == rm {
                with_app(|app| {
                    let cfg = app.cfg_repo.load();
                    app.dispatch_cmd(WidgetCmd::ReloadConfig(cfg));
                });
                return LRESULT(0);
            }
            let srm = SUITE_RELOAD_MSG_ATOMIC.load(Ordering::Relaxed);
            if srm != 0 && msg == srm {
                with_app(|app| {
                    app.vm.state.theme = load_active_theme();
                    app.apply_suite_settings();
                });
                return LRESULT(0);
            }
            let thm = THEME_SYNC_MSG_ATOMIC.load(Ordering::Relaxed);
            if thm != 0 && msg == thm {
                with_app(|app| {
                    if app.vm.state.suite_cfg.acrylic_blur_enabled && app.was_visible_on_screen {
                        app.backdrop.capture_monitor(app.vm.state.mon_bounds);
                        app.backdrop_rev = app.backdrop_rev.wrapping_add(1);
                    }
                    app.dispatch_cmd(WidgetCmd::ReloadTheme(load_active_theme()));
                });
                return LRESULT(0);
            }
            let am = ACTION_MSG_ATOMIC.load(Ordering::Relaxed);
            if am != 0 && msg == am {
                match wparam.0 {
                    ACT_WIDGET_RESET_POS => {
                        with_app(|app| {
                            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                            app.dispatch_cmd(WidgetCmd::ResetPosition);
                        });
                    }
                    ACT_WIDGET_SHOW_PEEK => {
                        with_app(|app| app.dispatch_cmd(WidgetCmd::ShowPeek));
                    }
                    ACT_MODULE_QUIT => {
                        let _ = DestroyWindow(hwnd);
                    }
                    _ => {}
                }
                return LRESULT(0);
            }
            let qm = QUIT_ALL_MSG_ATOMIC.load(Ordering::Relaxed);
            if qm != 0 && msg == qm {
                let _ = DestroyWindow(hwnd);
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
            let mut deferred_destroy: Option<HWND> = None;
            let mut quit_main: Option<HWND> = None;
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
                        deferred_destroy = app.take_menu_hwnd();
                        if let Some(a) = act {
                            if matches!(a, WidgetMenuAct::ExitWidget) {
                                quit_main = Some(app.hwnd);
                            } else {
                                app.execute_menu_act(a);
                            }
                        }
                    }
                    _ => {}
                }
            });
            if let Some(mh) = deferred_destroy {
                let _ = DestroyWindow(mh);
            }
            if let Some(main_h) = quit_main {
                let _ = DestroyWindow(main_h);
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            with_app(|app| {
                if let Some(ref mut m) = app.menu {
                    m.dragging_slider = false;
                }
            });
            let _ = ReleaseCapture();
            return LRESULT(0);
        }
        WM_CAPTURECHANGED => {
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
            let old_menu = with_app(|app| app.take_menu_hwnd()).flatten();
            if let Some(mh) = old_menu {
                let _ = DestroyWindow(mh);
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub fn run() {
    set_dpi_aware();
    let Some(_instance_guard) = acquire_single_instance(MUTEX_WIDGET, "") else {
        return;
    };
    let toggle_msg = register_window_message(MSG_WIDGET_TOGGLE);
    RELOAD_MSG_ATOMIC.store(register_window_message(MSG_WIDGET_RELOAD), Ordering::Relaxed);
    THEME_SYNC_MSG_ATOMIC.store(register_window_message(MSG_THEME_SYNC), Ordering::Relaxed);
    SUITE_RELOAD_MSG_ATOMIC.store(
        register_window_message(MSG_SUITE_CONFIG_RELOAD),
        Ordering::Relaxed,
    );
    ACTION_MSG_ATOMIC.store(register_window_message(MSG_WIDGET_ACTION), Ordering::Relaxed);
    QUIT_ALL_MSG_ATOMIC.store(register_window_message(MSG_SUITE_QUIT_ALL), Ordering::Relaxed);

    let _com = ComInitGuard::init_sta();

    let suite_cfg = SuiteConfig::load();
    let mon = resolve_target_monitor(suite_cfg.target_monitor);
    let dpi = mon.dpi_scale;
    let base_dir = exe_dir();
    let cfg_repo = JsonFileStore::<WidgetConfig>::new(base_dir.join("widget_config.json"));
    let mut cfg = cfg_repo.load();
    cfg.card_alpha = cfg.card_alpha.clamp(30, 230);

    unsafe {
        let hinst = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();

        let cls = to_wide("AetherMediaWidgetClass");
        // Hard desktop-level guard: never create a duplicate widget window if one already exists.
        if let Ok(existing) = FindWindowW(PCWSTR(cls.as_ptr()), PCWSTR::null()) {
            if !existing.0.is_null() {
                return;
            }
        }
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
        TOGGLE_MSG_ATOMIC.store(toggle_msg, Ordering::Relaxed);

        let initial_hk = suite_cfg.hotkey_widget;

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

        let state = WidgetState::new(
            cfg,
            suite_cfg,
            load_active_theme(),
            dpi,
            mon.bounds,
            mon.work_area,
        );
        let vm = WidgetViewModel::new(state);

        let mut app = WidgetApp {
            hwnd,
            toggle_msg,
            cfg_repo,
            vm,
            hits: WidgetHitMap::default(),
            surface: None,
            shell_cache: PixelLayerCache::new(),
            anim_interval_ms: 0,
            backdrop: FrostedBackdrop::new(),
            backdrop_rev: 0,
            was_visible_on_screen: false,
            cover_bmp: None,
            prev_cover_bmp: None,
            vol_tx,
            _media_sub: Some(media_sub),
            latest_lyrics: Arc::new(Mutex::new(None)),
            dragging: false,
            tracking_mouse: false,
            drag_start_screen: PointI::default(),
            drag_orig_pos: PointI::default(),
            menu: None,
            _tray: tray,
            hooks,
            kb_fallback_hook: HHOOK::default(),
        };

        app.register_widget_hotkey(initial_hk);
        app.apply_blur_now();
        app.update_desktop_visibility_now();
        if app.vm.is_visible() {
            MediaHub::global().send(MediaCmd::Refresh);
        }

        APP.with(|cell| {
            *cell.borrow_mut() = Some(app);
        });

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        WIDGET_HWND_ATOMIC.store(0, Ordering::Relaxed);
        IS_DRAGGING_ATOMIC.store(false, Ordering::Relaxed);
        let _ = UnregisterHotKey(hwnd, HOTKEY_ID);
        with_app(|app| {
            app.remove_kb_fallback_hook();
            app.close_menu();
            for h in app.hooks.drain(..) {
                if !h.is_invalid() {
                    let _ = UnhookWinEvent(h);
                }
            }
        });
        let _ = DestroyWindow(hwnd);
        APP.with(|cell| {
            *cell.borrow_mut() = None;
        });
    }
}
