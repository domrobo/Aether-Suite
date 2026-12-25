//! Desktop 2.0 Win32 Window Host, Sensor Bar, FSW, Drag-and-Drop & Lifecycle.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, UnregisterHotKey,
    HOT_KEY_MODIFIERS, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_DELETE, VK_DOWN, VK_ESCAPE, VK_F2,
    VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SPACE, VK_UP,
};
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, KillTimer,
    LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassW, SetCursor, SetForegroundWindow,
    SetTimer, SetWindowPos, ShowWindow, TranslateMessage, CS_DBLCLKS, HWND_NOTOPMOST, HWND_TOPMOST,
    IDC_ARROW, MSG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE,
    SW_SHOWNOACTIVATE, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_ACTIVATE, WM_APP,
    WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED,
    WM_DROPFILES, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_SETCURSOR, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::core::config_store::{ConfigRepository, JsonFileStore};
use crate::core::render_cache::PixelLayerCache;
use crate::gdip::{set_layered_bitmap, Bitmap, Color, LayeredSurface, PointI, RectI};
use crate::i18n::tr;
use crate::modules::desktop2::grid::{
    compute_align_all_positions, compute_auto_shift_positions, compute_lasso_rect,
    find_arrow_nav_target, GridMetrics,
};
use crate::modules::desktop2::model::{
    CachedLayoutFile, CachedLayoutItem, D2BgKey, MenuAction, MenuState, QuickLookState,
    SavedIconPos, SensorState, SpatialDesktopItem,
};
use crate::modules::desktop2::view::render_sensor_bar;
use crate::modules::desktop2::viewmodel::compute_renamed_path;
use crate::services::preview::{
    classify_target, format_size, PreviewContent, PreviewJob, PreviewResult, PreviewTarget,
    QuickLookWorker,
};
use crate::services::explorer_sync::{
    commit_desktop_item_positions, query_desktop_item_count, query_desktop_spacing,
    read_desktop_snapshot, ExplorerSnapshot,
};
use crate::suite_ipc::{
    SuiteConfig, VeilConfig, ACT_D2_RESTORE_BASELINE, ACT_D2_RESYNC, ACT_D2_SAVE_BASELINE,
    ACT_MODULE_QUIT, MSG_DESKTOP2_ACTION, MSG_DESKTOP2_RELOAD, MSG_SUITE_CONFIG_RELOAD,
    MSG_SUITE_QUIT_ALL, MSG_THEME_SYNC,
};
use crate::theme::{load_active_theme, SuiteTheme};
use crate::win_utils::{
    acquire_single_instance, apply_window_blur, cursor_pos, decode_wm_char_utf16,
    enumerate_monitors, exe_dir, from_wide_nul, get_window_dpi_scale, is_clean_desktop_visible,
    is_ctrl_down, is_shift_down, public_desktop_dir, register_window_message,
    resolve_target_monitor, scale, send_to_recycle_bin, set_dpi_aware, shell_launch_item,
    show_explorer_context_menu, spawn_dir_watcher, to_wide, user_desktop_dir, FrostedBackdrop,
    HiResTimerGuard,
};

const HOTKEY_ID: i32 = 9002;
const WA_INACTIVE: usize = 0;

// Timer IDs
const TIMER_ANIM: usize = 1;
const TIMER_TYPE_RESET: usize = 2;
pub(super) const TIMER_TOAST: usize = 3;
const TIMER_BOOT_CHECK: usize = 4;
pub(super) const TIMER_FSW_DEBOUNCE: usize = 5;
const TIMER_SENSOR_VIS: usize = 6;
const TIMER_SENSOR_DWELL: usize = 7;

// Custom App Messages
const WM_APP_FS_CHANGED: u32 = WM_APP + 10;
const WM_APP_WINEVENT: u32 = WM_APP + 11;
const WM_APP_COMMIT_POS: u32 = WM_APP + 12;
const WM_APP_PREVIEW_READY: u32 = WM_APP + 13;
const WM_APP_EXPLORER_SNAP: u32 = WM_APP + 14;

#[allow(dead_code)]
pub(super) struct AppState {
    pub(super) veil_hwnd: HWND,
    pub(super) toggle_msg: u32,
    pub(super) cfg_path: PathBuf,
    pub(super) baseline_path: PathBuf,
    pub(super) layout_cache_path: PathBuf,
    pub(super) icon_cache_dir: PathBuf,

    pub(super) cfg: VeilConfig,
    pub(super) suite_cfg: SuiteConfig,
    pub(super) theme: SuiteTheme,
    pub(super) sensor: SensorState,
    pub(super) menu: Option<MenuState>,
    pub(super) context_item_idx: Option<usize>,

    pub(super) grid_origin_x: i32,
    pub(super) grid_origin_y: i32,
    pub(super) grid_step_x: i32,
    pub(super) grid_step_y: i32,
    pub(super) grid_cols: i32,
    pub(super) grid_rows: i32,

    pub(super) mon_bounds: RectI,
    pub(super) mon_work_x: i32,
    pub(super) mon_work_y: i32,
    pub(super) screen_w: i32,
    pub(super) screen_h: i32,
    pub(super) dpi: f32,

    pub(super) is_open: bool,
    pub(super) is_animating: bool,
    pub(super) anim_opening: bool,
    pub(super) menu_open: bool,
    pub(super) anim_start: Instant,

    pub(super) surface: Option<LayeredSurface>,
    pub(super) bg_cache: PixelLayerCache<D2BgKey>,
    pub(super) backdrop: FrostedBackdrop,
    pub(super) backdrop_rev: u64,
    pub(super) hires_timer: HiResTimerGuard,
    pub(super) last_drag_redraw: Instant,
    pub(super) items: Vec<SpatialDesktopItem>,
    pub(super) hover_idx: Option<usize>,
    pub(super) selected_idx: Option<usize>,
    pub(super) selected_set: HashSet<usize>,

    // Lasso multi-selection
    pub(super) lasso_down: bool,
    pub(super) lasso_active: bool,
    pub(super) lasso_start: PointI,
    pub(super) lasso_cur: PointI,

    // Pinned favorites dock at top-center
    pub(super) pin_hit_rects: Vec<(usize, RectI)>,
    pub(super) pin_hover_idx: Option<usize>,

    // Inline F2 file rename
    pub(super) rename_idx: Option<usize>,
    pub(super) rename_buffer: String,

    pub(super) drag_idx: Option<usize>,
    pub(super) is_dragging: bool,
    pub(super) drag_start_mouse: PointI,
    pub(super) drag_orig_x: i32,
    pub(super) drag_orig_y: i32,
    pub(super) drag_cur_x: i32,
    pub(super) drag_cur_y: i32,

    pub(super) type_buffer: String,
    pub(super) pending_surrogate: Option<u16>,
    pub(super) monitor_count: usize,
    pub(super) toast_text: String,
    pub(super) quick_look: Option<QuickLookState>,
    pub(super) ql_worker: QuickLookWorker,

    pub(super) pending_commits: Vec<(String, i32, i32)>,
    pub(super) explorer_sync_busy: Arc<AtomicBool>,
    pub(super) explorer_snap_slot: Arc<Mutex<Option<(ExplorerSnapshot, bool)>>>,
    pub(super) hooks: Vec<HWINEVENTHOOK>,
}

static VEIL_HWND_ATOMIC: AtomicIsize = AtomicIsize::new(0);
static TOGGLE_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static RELOAD_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static SUITE_RELOAD_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static ACTION_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static QUIT_ALL_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static THEME_SYNC_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static APP: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

fn with_app<R>(f: impl FnOnce(&mut AppState) -> R) -> Option<R> {
    APP.with(|cell| {
        if let Ok(mut borrow) = cell.try_borrow_mut() {
            borrow.as_mut().map(f)
        } else {
            None
        }
    })
}

impl AppState {
    pub(super) fn s(&self, v: f32) -> i32 {
        scale(v, self.dpi)
    }

    fn load_config(&mut self) {
        let mut c = JsonFileStore::<VeilConfig>::new(&self.cfg_path).load();
        if c.backdrop_alpha <= 0 {
            c.backdrop_alpha = 135;
        }
        c.backdrop_alpha = c.backdrop_alpha.clamp(2, 245);
        self.cfg = c;
    }

    pub(super) fn save_config(&self) {
        JsonFileStore::<VeilConfig>::new(&self.cfg_path).save(&self.cfg);
    }

    pub(super) fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast_text = msg.into();
        unsafe {
            let _ = KillTimer(self.veil_hwnd, TIMER_TOAST);
            let _ = SetTimer(self.veil_hwnd, TIMER_TOAST, 1800, None);
        }
        if self.is_open {
            self.redraw_layered_surface(0);
        }
    }

    fn apply_suite_settings(&mut self) {
        self.suite_cfg = SuiteConfig::load();
        unsafe {
            let _ = UnregisterHotKey(self.veil_hwnd, HOTKEY_ID);
            let hk = self.suite_cfg.hotkey_desktop2;
            if hk.vk != 0 {
                let _ = RegisterHotKey(
                    self.veil_hwnd,
                    HOTKEY_ID,
                    HOT_KEY_MODIFIERS(hk.mods),
                    hk.vk,
                );
            }
        }
        apply_window_blur(
            self.veil_hwnd,
            self.suite_cfg.acrylic_blur_enabled,
            true,
            self.suite_cfg.acrylic_blur_opacity,
        );
        self.refresh_monitor_layout();
        if !self.is_open {
            if self.suite_cfg.acrylic_blur_enabled {
                self.backdrop.capture_monitor(self.mon_bounds);
                self.backdrop_rev = self.backdrop_rev.wrapping_add(1);
            } else {
                self.backdrop.clear();
            }
        }
    }

    fn refresh_monitor_layout(&mut self) {
        let mons = enumerate_monitors();
        self.monitor_count = mons.len().max(1);
        let mon = resolve_target_monitor(self.suite_cfg.target_monitor);
        self.mon_bounds = mon.bounds;
        self.mon_work_x = mon.work_area.x;
        self.mon_work_y = mon.work_area.y;
        self.screen_w = mon.work_area.width;
        self.screen_h = mon.work_area.height;
        self.dpi = mon.dpi_scale;
        self.recalc_grid_bounds();
        self.update_all_hit_rects();

        let sensor_w = scale(560.0, self.dpi).min((mon.bounds.width - 32).max(160));
        let sensor_h = scale(10.0, self.dpi).max(8);
        self.sensor.bounds = RectI::new(
            mon.bounds.x + (mon.bounds.width - sensor_w) / 2,
            mon.bounds.y,
            sensor_w,
            sensor_h,
        );
        let need_sensor_bmps = self
            .sensor
            .bmp_idle
            .as_ref()
            .is_none_or(|b| b.width() != sensor_w || b.height() != sensor_h);
        if need_sensor_bmps {
            self.sensor.bmp_idle =
                render_sensor_bar(sensor_w, sensor_h, Color::argb(75, 248, 250, 252), 240);
            self.sensor.bmp_hover = render_sensor_bar(
                sensor_w,
                sensor_h,
                SuiteTheme::with_alpha(self.theme.accent1, 215),
                340,
            );
        }
        if !self.sensor.hwnd.0.is_null() {
            unsafe {
                let _ = SetWindowPos(
                    self.sensor.hwnd,
                    HWND_TOPMOST,
                    self.sensor.bounds.x,
                    self.sensor.bounds.y,
                    sensor_w,
                    sensor_h,
                    SWP_NOACTIVATE,
                );
            }
            if let Some(ref b) = self.sensor.bmp_idle {
                set_layered_bitmap(self.sensor.hwnd, b, self.sensor.bounds.x, self.sensor.bounds.y);
            }
        }
    }

    pub(super) fn is_item_pinned(&self, idx: usize) -> bool {
        let Some(it) = self.items.get(idx) else {
            return false;
        };
        let kl = it.key.to_lowercase();
        self.cfg
            .pinned_keys
            .iter()
            .any(|k| k.to_lowercase() == kl)
    }

    pub(super) fn toggle_pin_item(&mut self, idx: usize) {
        let Some(it) = self.items.get(idx) else {
            return;
        };
        let key = it.key.clone();
        let kl = key.to_lowercase();
        let lang = self.suite_cfg.lang();
        if let Some(pos) = self
            .cfg
            .pinned_keys
            .iter()
            .position(|k| k.to_lowercase() == kl)
        {
            self.cfg.pinned_keys.remove(pos);
            self.save_config();
            self.show_toast(crate::i18n::tr(
                lang,
                "Прибрано з Обраних",
                "Removed from Favourites",
            ));
        } else {
            self.cfg.pinned_keys.push(key);
            self.save_config();
            self.show_toast(crate::i18n::tr(
                lang,
                "Закріплено в Обраних",
                "Pinned to Favourites",
            ));
        }
    }

    pub(super) fn start_rename_selected(&mut self) {
        let Some(idx) = self.selected_idx else {
            return;
        };
        let Some(it) = self.items.get(idx) else {
            return;
        };
        if it.parsing_path.is_empty() || it.parsing_path.starts_with("::") {
            self.show_toast(crate::i18n::tr(
                self.suite_cfg.lang(),
                "Системний ярлик не можна перейменувати",
                "System shortcut cannot be renamed",
            ));
            return;
        }
        self.rename_idx = Some(idx);
        self.rename_buffer = it.display_name.clone();
        self.type_buffer.clear();
        self.redraw_layered_surface(0);
    }

    fn commit_rename(&mut self) {
        let Some(idx) = self.rename_idx.take() else {
            return;
        };
        let new_name_raw = std::mem::take(&mut self.rename_buffer);
        let Some(it) = self.items.get(idx) else {
            self.redraw_layered_surface(0);
            return;
        };
        let lang = self.suite_cfg.lang();
        let src = PathBuf::from(&it.parsing_path);
        if let Some((dst, final_name)) = compute_renamed_path(&src, &new_name_raw) {
            match std::fs::rename(&src, &dst) {
                Ok(()) => {
                    self.sync_with_explorer_and_save_cache();
                    self.show_toast(format!(
                        "{}: {}",
                        crate::i18n::tr(lang, "Перейменовано", "Renamed"),
                        final_name
                    ));
                }
                Err(_) => {
                    self.show_toast(crate::i18n::tr(
                        lang,
                        "Помилка перейменування файлу",
                        "Failed to rename file",
                    ));
                }
            }
        } else {
            self.redraw_layered_surface(0);
        }
    }

    pub(super) fn collect_selected_recycle_paths(&self) -> Vec<String> {
        let mut indices: Vec<usize> = if !self.selected_set.is_empty() {
            self.selected_set.iter().copied().collect()
        } else if let Some(sel) = self.selected_idx {
            vec![sel]
        } else {
            return Vec::new();
        };
        indices.sort_unstable();
        indices
            .iter()
            .filter_map(|&i| self.items.get(i))
            .map(|it| it.parsing_path.clone())
            .filter(|p| !p.is_empty() && !p.starts_with("::"))
            .collect()
    }

    pub(super) fn lasso_rect(&self) -> RectI {
        compute_lasso_rect(self.lasso_start, self.lasso_cur)
    }

    fn navigate_arrow(&mut self, dir_x: i32, dir_y: i32) {
        let filtering = !self.type_buffer.is_empty();
        let q = self.type_buffer.to_lowercase();
        let candidates: Vec<usize> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, it)| !filtering || it.display_name.to_lowercase().contains(&q))
            .map(|(i, _)| i)
            .collect();
        let rects: Vec<RectI> = self.items.iter().map(|it| it.hit_rect).collect();
        if let Some(next_idx) =
            find_arrow_nav_target(&rects, &candidates, self.selected_idx, dir_x, dir_y)
        {
            self.selected_idx = Some(next_idx);
            self.selected_set.clear();
            self.selected_set.insert(next_idx);
            self.redraw_layered_surface(0);
        }
    }

    fn hit_test_pin_dock(&self, pt: PointI) -> Option<usize> {
        for &(item_idx, r) in &self.pin_hit_rects {
            if r.contains_pt(pt) {
                return Some(item_idx);
            }
        }
        None
    }

    fn is_item_on_target_monitor(&self, phys_x: i32, phys_y: i32) -> bool {
        if self.monitor_count <= 1 {
            return true;
        }
        let cx = phys_x + 32;
        let cy = phys_y + 32;
        let margin = 48;
        cx >= self.mon_bounds.left() - margin
            && cx < self.mon_bounds.right() + margin
            && cy >= self.mon_bounds.top() - margin
            && cy < self.mon_bounds.bottom() + margin
    }

    #[inline]
    fn phys_to_local(&self, phys_x: i32, phys_y: i32) -> (i32, i32) {
        (phys_x - self.mon_work_x, phys_y - self.mon_work_y)
    }

    #[inline]
    fn local_to_phys(&self, local_x: i32, local_y: i32) -> (i32, i32) {
        (local_x + self.mon_work_x, local_y + self.mon_work_y)
    }

    fn move_selected_group(&mut self, dx: i32, dy: i32) {
        let indices: Vec<usize> = self.selected_set.iter().copied().collect();
        let mut changed = Vec::new();
        let sw = self.screen_w;
        let sh = self.screen_h;
        let wx = self.mon_work_x;
        let wy = self.mon_work_y;
        for idx in indices {
            if let Some(it) = self.items.get_mut(idx) {
                if it.hit_rect.is_empty() {
                    continue;
                }
                let hw = it.hit_rect.width;
                let hh = it.hit_rect.height;
                let lx = (it.hit_rect.x + dx).clamp(0, (sw - hw).max(0));
                let ly = (it.hit_rect.y + dy).clamp(0, (sh - hh).max(0));
                let (nx, ny) = (lx + wx, ly + wy);
                it.phys_x = nx;
                it.phys_y = ny;
                it.hit_rect = RectI::new(lx, ly, hw, hh);
                changed.push((it.parsing_path.clone(), nx, ny));
            }
        }
        if self.cfg.grid_snap_mode {
            self.align_all_to_grid_now();
        } else {
            self.redraw_layered_surface(0);
            self.save_local_disk_cache();
            if !changed.is_empty() {
                self.queue_commit_positions(changed);
            }
        }
    }

    fn recalc_grid_bounds(&mut self) {
        let sx = self.grid_step_x.max(48);
        let sy = self.grid_step_y.max(48);
        self.grid_cols = ((self.screen_w - self.grid_origin_x + (sx / 3)) / sx).max(1);
        self.grid_rows = ((self.screen_h - self.grid_origin_y + (sy / 3)) / sy).max(1);
    }

    fn compute_hit_rect(&self, phys_x: i32, phys_y: i32) -> RectI {
        if !self.is_item_on_target_monitor(phys_x, phys_y) {
            return RectI::empty();
        }
        let (lx, ly) = self.phys_to_local(phys_x, phys_y);
        let tile_w = self.s(76.0);
        let tile_h = self.s(84.0);
        let cx = lx.clamp(0, (self.screen_w - tile_w - 4).max(0));
        let cy = ly.clamp(0, (self.screen_h - tile_h - 4).max(0));
        RectI::new(cx, cy, tile_w, tile_h)
    }

    fn update_all_hit_rects(&mut self) {
        for i in 0..self.items.len() {
            let hr = self.compute_hit_rect(self.items[i].phys_x, self.items[i].phys_y);
            self.items[i].hit_rect = hr;
        }
    }

    fn try_load_from_local_disk_cache(&mut self) -> bool {
        let Ok(raw) = std::fs::read_to_string(&self.layout_cache_path) else {
            return false;
        };
        let Ok(cache) = serde_json::from_str::<CachedLayoutFile>(&raw) else {
            return false;
        };
        if cache.items.is_empty() {
            return false;
        }
        let legacy_oversized = cache.grid_step_x >= 130 && cache.grid_step_y >= 130;
        if !legacy_oversized && cache.grid_step_x >= 48 && cache.grid_step_y >= 48 {
            self.grid_step_x = cache.grid_step_x;
            self.grid_step_y = cache.grid_step_y;
        } else if let Some((sx, sy)) = query_desktop_spacing() {
            self.grid_step_x = sx;
            self.grid_step_y = sy;
        } else {
            self.grid_step_x = scale(84.0, self.dpi).max(68);
            self.grid_step_y = scale(100.0, self.dpi).max(84);
        }
        self.grid_origin_x = cache.grid_origin_x;
        self.grid_origin_y = cache.grid_origin_y;
        self.recalc_grid_bounds();

        self.items.clear();
        for ci in cache.items {
            let bmp = if !ci.icon_png_name.is_empty() {
                let p = self.icon_cache_dir.join(&ci.icon_png_name);
                if p.exists() {
                    Bitmap::from_file(&p)
                } else {
                    None
                }
            } else {
                None
            };
            let hit_rect = self.compute_hit_rect(ci.phys_x, ci.phys_y);
            self.items.push(SpatialDesktopItem {
                key: ci.key,
                display_name: ci.display_name,
                parsing_path: ci.parsing_path,
                phys_x: ci.phys_x,
                phys_y: ci.phys_y,
                icon_png_name: ci.icon_png_name,
                icon_bitmap: bmp,
                hit_rect,
                tile_bmp: None,
                tile_dpi_bits: 0,
            });
        }
        !self.items.is_empty()
    }

    fn save_local_disk_cache(&self) {
        let cache = CachedLayoutFile {
            grid_origin_x: self.grid_origin_x,
            grid_origin_y: self.grid_origin_y,
            grid_step_x: self.grid_step_x,
            grid_step_y: self.grid_step_y,
            items: self
                .items
                .iter()
                .map(|it| CachedLayoutItem {
                    key: it.key.clone(),
                    display_name: it.display_name.clone(),
                    parsing_path: it.parsing_path.clone(),
                    phys_x: it.phys_x,
                    phys_y: it.phys_y,
                    icon_png_name: it.icon_png_name.clone(),
                })
                .collect(),
        };
        if let Ok(json) = serde_json::to_string(&cache) {
            let _ = crate::win_utils::atomic_write_file(&self.layout_cache_path, json.as_bytes());
        }
    }

    fn apply_explorer_snapshot(&mut self, snap: ExplorerSnapshot, append_baseline: bool) {
        let mut prev_icons: HashMap<String, Bitmap> = HashMap::new();
        for mut old in self.items.drain(..) {
            if let Some(bmp) = old.icon_bitmap.take() {
                prev_icons.entry(old.key.to_lowercase()).or_insert(bmp);
            }
        }
        self.hover_idx = None;
        self.selected_idx = None;
        self.drag_idx = None;

        self.grid_step_x = snap.step_x;
        self.grid_step_y = snap.step_y;
        self.items = snap
            .items
            .into_iter()
            .map(|r| {
                let key_low = r.key.to_lowercase();
                let icon_bitmap = r.icon_bitmap.or_else(|| prev_icons.remove(&key_low));
                SpatialDesktopItem {
                    key: r.key,
                    display_name: r.display_name,
                    parsing_path: r.parsing_path,
                    phys_x: r.phys_x,
                    phys_y: r.phys_y,
                    icon_png_name: r.icon_png_name,
                    icon_bitmap,
                    hit_rect: RectI::empty(),
                    tile_bmp: None,
                    tile_dpi_bits: 0,
                }
            })
            .collect();
        // Compute target-monitor-local grid origin from items belonging to this monitor
        let mut local_min_x = i32::MAX;
        let mut local_min_y = i32::MAX;
        for it in &self.items {
            if self.is_item_on_target_monitor(it.phys_x, it.phys_y) {
                let (lx, ly) = self.phys_to_local(it.phys_x, it.phys_y);
                if lx >= 0 && lx < local_min_x {
                    local_min_x = lx;
                }
                if ly >= 0 && ly < local_min_y {
                    local_min_y = ly;
                }
            }
        }
        if local_min_x < 300 {
            self.grid_origin_x = local_min_x;
        }
        if local_min_y < 300 {
            self.grid_origin_y = local_min_y;
        }
        self.recalc_grid_bounds();
        self.update_all_hit_rects();
        self.save_local_disk_cache();
        if append_baseline {
            self.append_new_items_to_baseline();
        }
    }

    pub(super) fn sync_with_explorer_and_save_cache(&mut self) {
        let mut prev_icons: HashMap<String, Bitmap> = HashMap::new();
        for mut old in self.items.drain(..) {
            if let Some(bmp) = old.icon_bitmap.take() {
                prev_icons.entry(old.key.to_lowercase()).or_insert(bmp);
            }
        }
        let snap = read_desktop_snapshot(
            &self.icon_cache_dir,
            &mut prev_icons,
            self.grid_step_x,
            self.grid_step_y,
        );
        self.apply_explorer_snapshot(snap, false);
    }

    pub(super) fn spawn_async_explorer_sync(&self, append_baseline: bool, check_count_only_first: bool) {
        if self.explorer_sync_busy.swap(true, Ordering::AcqRel) {
            return;
        }
        let busy = Arc::clone(&self.explorer_sync_busy);
        let slot = Arc::clone(&self.explorer_snap_slot);
        let cache_dir = self.icon_cache_dir.clone();
        let step_x = self.grid_step_x;
        let step_y = self.grid_step_y;
        let cur_len = self.items.len();
        let hwnd_val = self.veil_hwnd.0 as isize;

        std::thread::spawn(move || {
            let _com = crate::win_utils::ComInitGuard::init_sta();
            if check_count_only_first {
                if let Some(cnt) = query_desktop_item_count() {
                    if cnt == cur_len {
                        busy.store(false, Ordering::Release);
                        return;
                    }
                } else {
                    busy.store(false, Ordering::Release);
                    return;
                }
            }
            let mut empty_prev = HashMap::new();
            let snap = read_desktop_snapshot(&cache_dir, &mut empty_prev, step_x, step_y);
            if let Ok(mut g) = slot.lock() {
                *g = Some((snap, append_baseline));
            }
            busy.store(false, Ordering::Release);
            unsafe {
                let _ = PostMessageW(
                    HWND(hwnd_val as *mut c_void),
                    WM_APP_EXPLORER_SNAP,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        });
    }

    pub(super) fn save_current_as_baseline(&self) {
        let snap: Vec<SavedIconPos> = self
            .items
            .iter()
            .map(|it| SavedIconPos {
                key: it.key.clone(),
                phys_x: it.phys_x,
                phys_y: it.phys_y,
            })
            .collect();
        if let Ok(json) = serde_json::to_string(&snap) {
            let _ = crate::win_utils::atomic_write_file(&self.baseline_path, json.as_bytes());
        }
    }

    fn append_new_items_to_baseline(&self) {
        if !self.baseline_path.exists() {
            self.save_current_as_baseline();
            return;
        }
        let mut snap: Vec<SavedIconPos> =
            crate::win_utils::read_json_with_retry_and_corrupt_backup(&self.baseline_path)
                .unwrap_or_default();
        let mut seen: HashSet<String> = snap.iter().map(|p| p.key.to_lowercase()).collect();
        let mut added = false;
        for it in &self.items {
            if !it.key.is_empty() && seen.insert(it.key.to_lowercase()) {
                snap.push(SavedIconPos {
                    key: it.key.clone(),
                    phys_x: it.phys_x,
                    phys_y: it.phys_y,
                });
                added = true;
            }
        }
        if added {
            if let Ok(json) = serde_json::to_string(&snap) {
                let _ = crate::win_utils::atomic_write_file(&self.baseline_path, json.as_bytes());
            }
        }
    }

    pub(super) fn restore_baseline_positions(&mut self) {
        let Ok(raw) = std::fs::read_to_string(&self.baseline_path) else {
            return;
        };
        let Ok(snap) = serde_json::from_str::<Vec<SavedIconPos>>(&raw) else {
            return;
        };
        let mut map: HashMap<String, (i32, i32)> = HashMap::new();
        for p in snap {
            if !p.key.is_empty() {
                map.entry(p.key.to_lowercase())
                    .or_insert((p.phys_x, p.phys_y));
            }
        }
        let mut changed = Vec::new();
        for i in 0..self.items.len() {
            if let Some(&(sx, sy)) = map.get(&self.items[i].key.to_lowercase()) {
                if self.items[i].phys_x != sx || self.items[i].phys_y != sy {
                    self.items[i].phys_x = sx;
                    self.items[i].phys_y = sy;
                    self.items[i].hit_rect = self.compute_hit_rect(sx, sy);
                    changed.push((self.items[i].parsing_path.clone(), sx, sy));
                }
            }
        }
        if self.is_open {
            self.redraw_layered_surface(0);
        }
        self.save_local_disk_cache();
        if !changed.is_empty() {
            self.queue_commit_positions(changed);
        }
    }

    fn queue_commit_positions(&mut self, changed: Vec<(String, i32, i32)>) {
        self.pending_commits.extend(changed);
        unsafe {
            let _ = PostMessageW(self.veil_hwnd, WM_APP_COMMIT_POS, WPARAM(0), LPARAM(0));
        }
    }

    fn flush_pending_commits(&mut self) {
        if self.pending_commits.is_empty() {
            return;
        }
        let batch: Vec<(String, i32, i32)> = self.pending_commits.drain(..).collect();
        commit_desktop_item_positions(&batch);
    }

    // --- Grid Math & Auto-Shift (delegated to pure `grid.rs`) ---

    pub(super) fn current_grid_metrics(&self) -> GridMetrics {
        GridMetrics {
            origin_x: self.grid_origin_x,
            origin_y: self.grid_origin_y,
            step_x: self.grid_step_x.max(1),
            step_y: self.grid_step_y.max(1),
            cols: self.grid_cols.max(1),
            rows: self.grid_rows.max(1),
            screen_w: self.screen_w,
            screen_h: self.screen_h,
        }
    }

    fn place_on_grid_with_auto_shift(&mut self, moved_idx: usize, drop_local_x: i32, drop_local_y: i32) {
        let grid = self.current_grid_metrics();
        let mut active_indices: Vec<usize> = Vec::with_capacity(self.items.len());
        let mut local_positions: Vec<(i32, i32)> = Vec::with_capacity(self.items.len());
        let mut moved_sub_idx: Option<usize> = None;
        for (i, it) in self.items.iter().enumerate() {
            if i == moved_idx || self.is_item_on_target_monitor(it.phys_x, it.phys_y) {
                if i == moved_idx {
                    moved_sub_idx = Some(active_indices.len());
                }
                active_indices.push(i);
                local_positions.push(self.phys_to_local(it.phys_x, it.phys_y));
            }
        }
        let Some(sub_moved) = moved_sub_idx else {
            return;
        };
        let updates = compute_auto_shift_positions(
            &grid,
            &local_positions,
            sub_moved,
            drop_local_x,
            drop_local_y,
        );
        let mut changed = Vec::new();
        for (sub_idx, nlx, nly) in updates {
            let item_idx = active_indices[sub_idx];
            let (nx, ny) = self.local_to_phys(nlx, nly);
            self.items[item_idx].phys_x = nx;
            self.items[item_idx].phys_y = ny;
            self.items[item_idx].hit_rect = self.compute_hit_rect(nx, ny);
            changed.push((self.items[item_idx].parsing_path.clone(), nx, ny));
        }

        self.redraw_layered_surface(0);
        self.save_local_disk_cache();
        if !changed.is_empty() {
            self.queue_commit_positions(changed);
        }
    }

    pub(super) fn align_all_to_grid_now(&mut self) {
        let grid = self.current_grid_metrics();
        let mut active_indices: Vec<usize> = Vec::with_capacity(self.items.len());
        let mut local_positions: Vec<(i32, i32)> = Vec::with_capacity(self.items.len());
        for (i, it) in self.items.iter().enumerate() {
            if self.is_item_on_target_monitor(it.phys_x, it.phys_y) {
                active_indices.push(i);
                local_positions.push(self.phys_to_local(it.phys_x, it.phys_y));
            }
        }
        let updates = compute_align_all_positions(&grid, &local_positions);
        let mut changed = Vec::new();
        for (sub_idx, nlx, nly) in updates {
            let item_idx = active_indices[sub_idx];
            let (nx, ny) = self.local_to_phys(nlx, nly);
            self.items[item_idx].phys_x = nx;
            self.items[item_idx].phys_y = ny;
            self.items[item_idx].hit_rect = self.compute_hit_rect(nx, ny);
            changed.push((self.items[item_idx].parsing_path.clone(), nx, ny));
        }

        if self.is_open {
            self.redraw_layered_surface(0);
        }
        self.save_local_disk_cache();
        if !changed.is_empty() {
            self.queue_commit_positions(changed);
        }
    }

    // --- Top Sensor Visibility ---

    pub(super) fn update_sensor_visibility_now(&self) {
        if self.sensor.hwnd.0.is_null() {
            return;
        }
        unsafe {
            if !self.cfg.top_edge_trigger_enabled {
                let _ = ShowWindow(self.sensor.hwnd, SW_HIDE);
                return;
            }
            let clean = is_clean_desktop_visible(
                self.veil_hwnd,
                self.sensor.hwnd,
                self.mon_bounds,
            );
            let _ = ShowWindow(
                self.sensor.hwnd,
                if clean { SW_SHOWNOACTIVATE } else { SW_HIDE },
            );
        }
    }

    // --- Veil Rendering ---

    // --- Slide-Down / Slide-Up ---

    fn toggle_veil(&mut self) {
        if self.is_open {
            self.slide_up();
        } else {
            self.slide_down();
        }
    }

    fn slide_down(&mut self) {
        if self.is_open && !self.is_animating {
            return;
        }
        self.refresh_monitor_layout();
        if !self.is_open {
            if self.suite_cfg.acrylic_blur_enabled {
                self.backdrop.capture_monitor(self.mon_bounds);
                self.backdrop_rev = self.backdrop_rev.wrapping_add(1);
            } else {
                self.backdrop.clear();
            }
        }

        self.type_buffer.clear();
        self.toast_text.clear();
        self.selected_idx = None;
        self.selected_set.clear();
        self.rename_idx = None;
        self.rename_buffer.clear();
        self.lasso_down = false;
        self.lasso_active = false;
        self.pin_hover_idx = None;
        self.hover_idx = None;
        self.close_quick_look();

        self.redraw_layered_surface_with_alpha(-self.screen_h, 1);
        self.hires_timer.acquire();
        unsafe {
            let _ = SetWindowPos(
                self.veil_hwnd,
                HWND_TOPMOST,
                self.mon_work_x,
                self.mon_work_y - self.screen_h,
                self.screen_w,
                self.screen_h,
                SWP_SHOWWINDOW,
            );
            let _ = SetForegroundWindow(self.veil_hwnd);
            let _ = SetFocus(self.veil_hwnd);
            let _ = SetTimer(self.veil_hwnd, TIMER_ANIM, 8, None);
        }

        self.is_open = true;
        self.anim_opening = true;
        self.anim_start = Instant::now();
        self.is_animating = true;
    }

    fn close_quick_look(&mut self) {
        let had_ql = self.quick_look.take().is_some();
        self.ql_worker.cancel_pending();
        self.ql_worker.clear_cache();
        if had_ql {
            crate::render::release_render_caches();
            if !self.suite_cfg.single_process_mode {
                crate::win_utils::trim_process_working_set();
            }
        }
    }

    fn open_quick_look(&mut self, idx: usize) {
        let Some(it) = self.items.get(idx) else {
            return;
        };
        let lang = self.suite_cfg.lang();
        let title = it.display_name.clone();
        let raw_path = PathBuf::from(&it.parsing_path);

        let (current_path, subtitle, content, async_path) = match classify_target(&it.parsing_path)
        {
            PreviewTarget::Program => {
                self.ql_worker.cancel_pending();
                let ext = raw_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let size_str = std::fs::metadata(&raw_path)
                    .map(|m| format_size(m.len()))
                    .unwrap_or_else(|_| tr(lang, "Системний елемент", "System item").to_string());
                let subtitle = if ext.is_empty() {
                    size_str.clone()
                } else {
                    format!(".{}  •  {}", ext, size_str)
                };
                let lines = vec![
                    format!("{}: {}", tr(lang, "Шлях", "Path"), it.parsing_path),
                    size_str,
                    tr(lang, "Натисни Enter, щоб відкрити", "Press Enter to open").to_string(),
                ];
                (raw_path, subtitle, PreviewContent::Meta { lines }, None)
            }
            PreviewTarget::Folder(p) | PreviewTarget::File(p) => {
                let loading_lbl = tr(lang, "Завантаження прев'ю...", "Loading preview...").to_string();
                let sub = tr(lang, "Завантаження...", "Loading...").to_string();
                (
                    p.clone(),
                    sub,
                    PreviewContent::Loading { label: loading_lbl },
                    Some(p),
                )
            }
        };

        self.quick_look = Some(QuickLookState {
            item_idx: idx,
            current_path,
            history: Vec::new(),
            title,
            subtitle,
            content,
            scroll: 0,
            hover_row: None,
            hover_btn: 0,
            card_rect: RectI::empty(),
            back_btn_rect: RectI::empty(),
            open_btn_rect: RectI::empty(),
            close_btn_rect: RectI::empty(),
            pdf_prev_rect: RectI::empty(),
            pdf_next_rect: RectI::empty(),
            toggle_mode_rect: RectI::empty(),
            row_rects: Vec::new(),
        });
        if let Some(p) = async_path {
            let req_id = self.ql_worker.next_request_id();
            self.ql_worker.submit(PreviewJob::BuildPath {
                req_id,
                path: p,
                lang,
            });
        }
        self.redraw_layered_surface(0);
    }

    fn open_quick_look_subpath(&mut self, next_path: PathBuf, next_title: String) {
        let lang = self.suite_cfg.lang();
        let Some(ref mut ql) = self.quick_look else {
            return;
        };
        let prev = (ql.current_path.clone(), ql.title.clone());
        ql.history.push(prev);

        let path_str = next_path.to_string_lossy().into_owned();
        let (resolved_path, subtitle, content, async_path) = match classify_target(&path_str) {
            PreviewTarget::Program => {
                self.ql_worker.cancel_pending();
                let ext = next_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let size_str = std::fs::metadata(&next_path)
                    .map(|m| format_size(m.len()))
                    .unwrap_or_else(|_| tr(lang, "Програма", "Application").to_string());
                let sub = if ext.is_empty() {
                    size_str.clone()
                } else {
                    format!(".{}  •  {}", ext, size_str)
                };
                let lines = vec![
                    format!("{}: {}", tr(lang, "Шлях", "Path"), path_str),
                    size_str,
                    tr(lang, "Натисни Enter, щоб відкрити", "Press Enter to open").to_string(),
                ];
                (next_path, sub, PreviewContent::Meta { lines }, None)
            }
            PreviewTarget::Folder(p) | PreviewTarget::File(p) => {
                let loading_lbl = tr(lang, "Завантаження прев'ю...", "Loading preview...").to_string();
                let sub = tr(lang, "Завантаження...", "Loading...").to_string();
                (
                    p.clone(),
                    sub,
                    PreviewContent::Loading { label: loading_lbl },
                    Some(p),
                )
            }
        };

        ql.current_path = resolved_path;
        ql.title = next_title;
        ql.subtitle = subtitle;
        ql.content = content;
        ql.scroll = 0;
        ql.hover_row = None;
        ql.hover_btn = 0;
        if let Some(p) = async_path {
            let req_id = self.ql_worker.next_request_id();
            self.ql_worker.submit(PreviewJob::BuildPath {
                req_id,
                path: p,
                lang,
            });
        }
        self.redraw_layered_surface(0);
    }

    fn quick_look_go_back(&mut self) {
        let lang = self.suite_cfg.lang();
        let Some(ref mut ql) = self.quick_look else {
            return;
        };
        let Some((prev_path, prev_title)) = ql.history.pop() else {
            return;
        };
        ql.current_path = prev_path.clone();
        ql.title = prev_title;
        ql.subtitle = tr(lang, "Завантаження...", "Loading...").to_string();
        ql.content = PreviewContent::Loading {
            label: tr(lang, "Завантаження прев'ю...", "Loading preview...").to_string(),
        };
        ql.scroll = 0;
        ql.hover_row = None;
        ql.hover_btn = 0;
        let req_id = self.ql_worker.next_request_id();
        self.ql_worker.submit(PreviewJob::BuildPath {
            req_id,
            path: prev_path,
            lang,
        });
        self.redraw_layered_surface(0);
    }

    fn quick_look_prefetch_neighbors(&self, req_id: u64) {
        let Some(ref ql) = self.quick_look else {
            return;
        };
        match &ql.content {
            PreviewContent::Pdf {
                page_index,
                page_count,
                pdf_path,
                ..
            } => {
                if *page_index + 1 < *page_count {
                    self.ql_worker.submit(PreviewJob::PdfPage {
                        req_id,
                        pdf_path: pdf_path.clone(),
                        page_index: *page_index + 1,
                        max_dim: 960,
                        prefetch: true,
                    });
                }
            }
            PreviewContent::DocxGallery {
                img_index,
                img_entries,
                archive_path,
                ..
            } => {
                if *img_index + 1 < img_entries.len() {
                    let next_idx = *img_index + 1;
                    self.ql_worker.submit(PreviewJob::ZipImage {
                        req_id,
                        archive_path: archive_path.clone(),
                        entry_name: img_entries[next_idx].clone(),
                        img_index: next_idx,
                        prefetch: true,
                    });
                }
            }
            _ => {}
        }
    }

    fn handle_preview_results(&mut self) {
        let cur_req = self.ql_worker.current_request_id();
        let results = self.ql_worker.drain_results();
        let mut changed = false;
        let mut prefetch_for: Option<u64> = None;

        for res in results {
            match res {
                PreviewResult::Built {
                    req_id,
                    path,
                    subtitle,
                    content,
                } => {
                    if req_id != cur_req {
                        continue;
                    }
                    if let Some(ref mut ql) = self.quick_look {
                        ql.current_path = path;
                        ql.subtitle = subtitle;
                        ql.content = content.0;
                        ql.scroll = 0;
                        changed = true;
                        prefetch_for = Some(req_id);
                    }
                }
                PreviewResult::SpotlightBuilt { .. } => {}
                PreviewResult::PdfPageReady {
                    req_id,
                    page_index,
                    bmp,
                } => {
                    if req_id != cur_req {
                        continue;
                    }
                    if let Some(ref mut ql) = self.quick_look {
                        if let PreviewContent::Pdf {
                            bmp: ref mut cur_bmp,
                            page_index: ref mut cur_idx,
                            ..
                        } = ql.content
                        {
                            *cur_bmp = bmp.0;
                            *cur_idx = page_index;
                            changed = true;
                            prefetch_for = Some(req_id);
                        }
                    }
                }
                PreviewResult::ZipImageReady {
                    req_id,
                    img_index,
                    bmp,
                } => {
                    if req_id != cur_req {
                        continue;
                    }
                    if let Some(ref mut ql) = self.quick_look {
                        match &mut ql.content {
                            PreviewContent::DocxGallery {
                                bmp: cur_bmp,
                                img_index: cur_idx,
                                ..
                            } => {
                                *cur_bmp = bmp.0;
                                *cur_idx = img_index;
                                changed = true;
                                prefetch_for = Some(req_id);
                            }
                            PreviewContent::DocumentText {
                                lines,
                                alt_images,
                                archive_path,
                                ..
                            } => {
                                let caption = lines
                                    .iter()
                                    .find(|l| !l.trim().is_empty())
                                    .cloned()
                                    .unwrap_or_default();
                                let img_entries = std::mem::take(alt_images);
                                let arch = std::mem::take(archive_path);
                                let alt_lines = std::mem::take(lines);
                                ql.content = PreviewContent::DocxGallery {
                                    bmp: bmp.0,
                                    img_index,
                                    img_entries,
                                    archive_path: arch,
                                    caption,
                                    alt_text_lines: alt_lines,
                                };
                                changed = true;
                                prefetch_for = Some(req_id);
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        if let Some(req_id) = prefetch_for {
            self.quick_look_prefetch_neighbors(req_id);
        }
        if changed && self.is_open && !self.is_animating {
            self.redraw_layered_surface(0);
        }
    }

    fn quick_look_pdf_step(&mut self, delta: i32) {
        let job = {
            let Some(ref ql) = self.quick_look else {
                return;
            };
            match &ql.content {
                PreviewContent::Pdf {
                    page_index,
                    page_count,
                    pdf_path,
                    ..
                } => {
                    if *page_count <= 1 {
                        return;
                    }
                    let target =
                        ((*page_index as i32) + delta).clamp(0, (*page_count as i32) - 1) as u32;
                    if target == *page_index {
                        return;
                    }
                    let req_id = self.ql_worker.next_request_id();
                    PreviewJob::PdfPage {
                        req_id,
                        pdf_path: pdf_path.clone(),
                        page_index: target,
                        max_dim: 960,
                        prefetch: false,
                    }
                }
                PreviewContent::DocxGallery {
                    img_index,
                    img_entries,
                    archive_path,
                    ..
                } => {
                    if img_entries.len() <= 1 {
                        return;
                    }
                    let target = ((*img_index as i32) + delta)
                        .clamp(0, (img_entries.len() as i32) - 1)
                        as usize;
                    if target == *img_index {
                        return;
                    }
                    let req_id = self.ql_worker.next_request_id();
                    PreviewJob::ZipImage {
                        req_id,
                        archive_path: archive_path.clone(),
                        entry_name: img_entries[target].clone(),
                        img_index: target,
                        prefetch: false,
                    }
                }
                _ => return,
            }
        };
        self.ql_worker.submit(job);
    }

    fn quick_look_toggle_doc_mode(&mut self) {
        let lang = self.suite_cfg.lang();
        let Some(mut ql) = self.quick_look.take() else {
            return;
        };
        ql.content = match ql.content {
            PreviewContent::DocxGallery {
                img_entries,
                archive_path,
                alt_text_lines,
                ..
            } => {
                ql.scroll = 0;
                PreviewContent::DocumentText {
                    lines: if alt_text_lines.is_empty() {
                        vec![tr(lang, "(Немає тексту)", "(No text)").to_string()]
                    } else {
                        alt_text_lines
                    },
                    badge: tr(lang, "Документ", "Document").to_string(),
                    alt_images: img_entries,
                    archive_path,
                }
            }
            PreviewContent::DocumentText {
                lines,
                alt_images,
                archive_path,
                badge,
            } => {
                if let Some(first_entry) = alt_images.first().cloned() {
                    let req_id = self.ql_worker.next_request_id();
                    let arch_clone = archive_path.clone();
                    self.ql_worker.submit(PreviewJob::ZipImage {
                        req_id,
                        archive_path: arch_clone,
                        entry_name: first_entry,
                        img_index: 0,
                        prefetch: false,
                    });
                }
                PreviewContent::DocumentText {
                    lines,
                    badge,
                    alt_images,
                    archive_path,
                }
            }
            other => other,
        };
        ql.hover_btn = 0;
        self.quick_look = Some(ql);
        self.redraw_layered_surface(0);
    }

    fn quick_look_scroll(&mut self, delta_lines: i32) {
        let is_paged = self
            .quick_look
            .as_ref()
            .map(|q| {
                matches!(
                    q.content,
                    PreviewContent::Pdf { .. } | PreviewContent::DocxGallery { .. }
                )
            })
            .unwrap_or(false);
        if is_paged {
            self.quick_look_pdf_step(if delta_lines > 0 { 1 } else { -1 });
            return;
        }
        let Some(ref mut ql) = self.quick_look else {
            return;
        };
        let total = match &ql.content {
            PreviewContent::CodeText { lines, .. } => lines.len(),
            PreviewContent::DocumentText { lines, .. } => lines.len(),
            PreviewContent::FolderList { entries, .. } => entries.len(),
            _ => return,
        };
        if total == 0 {
            return;
        }
        let next = ((ql.scroll as i32) + delta_lines).clamp(0, (total.saturating_sub(1)) as i32)
            as usize;
        if next != ql.scroll {
            ql.scroll = next;
            self.redraw_layered_surface(0);
        }
    }

    fn launch_path_async(&mut self, path: String, as_admin: bool) {
        if path.is_empty() {
            return;
        }
        self.quick_look = None;
        self.slide_up();
        std::thread::spawn(move || {
            shell_launch_item(&path, as_admin);
        });
    }

    pub(super) fn slide_up(&mut self) {
        if !self.is_open {
            return;
        }
        self.is_open = false;
        self.anim_opening = false;
        self.is_dragging = false;
        self.drag_idx = None;
        self.lasso_down = false;
        self.lasso_active = false;
        self.rename_idx = None;
        self.rename_buffer.clear();
        self.type_buffer.clear();
        self.toast_text.clear();
        self.selected_idx = None;
        self.selected_set.clear();
        self.close_context_menu();

        self.anim_start = Instant::now();
        self.is_animating = true;
        self.hires_timer.acquire();
        unsafe {
            let _ = SetTimer(self.veil_hwnd, TIMER_ANIM, 8, None);
        }
    }

    fn on_anim_tick(&mut self) {
        let dur = if self.anim_opening { 175.0 } else { 135.0 };
        let t = ((self.anim_start.elapsed().as_secs_f64() * 1000.0) / dur).min(1.0);

        let (target_y, const_alpha) = if self.anim_opening {
            let inv = 1.0 - t;
            let eased = 1.0 - (inv * inv * inv * inv);
            let y = ((-self.screen_h as f64) * (1.0 - eased)).round() as i32;
            let a = (eased * 255.0).round().clamp(1.0, 255.0) as u8;
            (y, a)
        } else {
            let eased = t * t * t;
            let y = (((-self.screen_h - 20) as f64) * eased).round() as i32;
            let a = ((1.0 - eased) * 255.0).round().clamp(1.0, 255.0) as u8;
            (y, a)
        };

        if let Some(ref surf) = self.surface {
            surf.present_pos_alpha(
                self.veil_hwnd,
                self.mon_work_x,
                self.mon_work_y + target_y,
                const_alpha,
            );
        } else {
            unsafe {
                let _ = SetWindowPos(
                    self.veil_hwnd,
                    HWND::default(),
                    self.mon_work_x,
                    self.mon_work_y + target_y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }

        if t >= 1.0 {
            unsafe {
                let _ = KillTimer(self.veil_hwnd, TIMER_ANIM);
            }
            self.hires_timer.release();
            self.is_animating = false;
            if !self.anim_opening {
                unsafe {
                    let _ = ShowWindow(self.veil_hwnd, SW_HIDE);
                }
                self.close_quick_look();
                self.surface = None;
                self.bg_cache.clear();
                self.backdrop.clear();
                crate::render::release_render_caches();
                if !self.suite_cfg.single_process_mode {
                    crate::win_utils::trim_process_working_set();
                }
                self.update_sensor_visibility_now();
            } else if let Some(ref surf) = self.surface {
                surf.present_pos_alpha(self.veil_hwnd, self.mon_work_x, self.mon_work_y, 255);
            }
        }
    }

    fn hit_test(&self, pt: PointI) -> Option<usize> {
        for i in (0..self.items.len()).rev() {
            if self.items[i].hit_rect.contains_pt(pt) {
                return Some(i);
            }
        }
        None
    }

    fn update_quick_search_match(&mut self) {
        self.selected_idx = None;
        if self.type_buffer.is_empty() {
            return;
        }
        let q = self.type_buffer.to_lowercase();
        for (i, it) in self.items.iter().enumerate() {
            if it.display_name.to_lowercase().contains(&q) {
                self.selected_idx = Some(i);
                break;
            }
        }
    }

    pub(super) fn launch_item_async(&mut self, idx: usize, as_admin: bool) {
        let Some(it) = self.items.get(idx) else {
            return;
        };
        let path = it.parsing_path.clone();
        if path.is_empty() {
            return;
        }
        self.slide_up();
        std::thread::spawn(move || {
            shell_launch_item(&path, as_admin);
        });
    }
}

// --- WinEvent Hook Callback ---

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if id_object != 0 || hwnd.0.is_null() {
        return;
    }
    let v = VEIL_HWND_ATOMIC.load(Ordering::Relaxed);
    if v != 0 {
        let _ = PostMessageW(HWND(v as *mut c_void), WM_APP_WINEVENT, WPARAM(0), LPARAM(0));
    }
}

// --- Window Procedures ---

fn unpack_pt(lparam: LPARAM) -> PointI {
    let x = (lparam.0 & 0xFFFF) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    PointI::new(x, y)
}

unsafe extern "system" fn veil_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            if wparam.0 as i32 == HOTKEY_ID {
                with_app(|app| app.toggle_veil());
                return LRESULT(0);
            }
        }
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) == WA_INACTIVE {
                with_app(|app| {
                    if app.is_open && !app.is_animating && !app.menu_open {
                        app.slide_up();
                    }
                });
            }
        }
        WM_TIMER => {
            let tid = wparam.0;
            with_app(|app| match tid {
                TIMER_ANIM => app.on_anim_tick(),
                TIMER_TYPE_RESET => {
                    let _ = KillTimer(hwnd, TIMER_TYPE_RESET);
                    if !app.type_buffer.is_empty() {
                        app.type_buffer.clear();
                        app.selected_idx = None;
                        if app.is_open {
                            app.redraw_layered_surface(0);
                        }
                    }
                }
                TIMER_TOAST => {
                    let _ = KillTimer(hwnd, TIMER_TOAST);
                    if !app.toast_text.is_empty() {
                        app.toast_text.clear();
                        if app.is_open {
                            app.redraw_layered_surface(0);
                        }
                    }
                }
                TIMER_BOOT_CHECK => {
                    let _ = KillTimer(hwnd, TIMER_BOOT_CHECK);
                    if !app.is_open && app.drag_idx.is_none() {
                        app.spawn_async_explorer_sync(true, true);
                    }
                }
                TIMER_FSW_DEBOUNCE => {
                    let _ = KillTimer(hwnd, TIMER_FSW_DEBOUNCE);
                    if app.drag_idx.is_none() {
                        app.spawn_async_explorer_sync(true, false);
                    }
                }
                TIMER_SENSOR_VIS => {
                    let _ = KillTimer(hwnd, TIMER_SENSOR_VIS);
                    app.update_sensor_visibility_now();
                }
                _ => {}
            });
            return LRESULT(0);
        }
        WM_APP_FS_CHANGED => {
            let _ = KillTimer(hwnd, TIMER_FSW_DEBOUNCE);
            let _ = SetTimer(hwnd, TIMER_FSW_DEBOUNCE, 1200, None);
            return LRESULT(0);
        }
        WM_APP_WINEVENT => {
            let _ = KillTimer(hwnd, TIMER_SENSOR_VIS);
            let _ = SetTimer(hwnd, TIMER_SENSOR_VIS, 65, None);
            return LRESULT(0);
        }
        WM_APP_COMMIT_POS => {
            with_app(|app| app.flush_pending_commits());
            return LRESULT(0);
        }
        WM_APP_PREVIEW_READY => {
            with_app(|app| app.handle_preview_results());
            return LRESULT(0);
        }
        WM_APP_EXPLORER_SNAP => {
            with_app(|app| {
                if let Some((snap, append_base)) =
                    app.explorer_snap_slot.lock().ok().and_then(|mut g| g.take())
                {
                    if app.drag_idx.is_none() {
                        app.apply_explorer_snapshot(snap, append_base);
                        if app.is_open {
                            app.redraw_layered_surface(0);
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let pt = unpack_pt(lparam);
            let left_down = (wparam.0 & 0x0001) != 0;
            with_app(|app| {
                if !app.is_open || app.is_animating {
                    return;
                }
                if app.lasso_down && left_down {
                    let dx = pt.x - app.lasso_start.x;
                    let dy = pt.y - app.lasso_start.y;
                    if !app.lasso_active && (dx.abs() > 8 || dy.abs() > 8) {
                        app.lasso_active = true;
                    }
                    if app.lasso_active {
                        app.lasso_cur = pt;
                        let lr = app.lasso_rect();
                        app.selected_set.clear();
                        app.selected_idx = None;
                        for (i, it) in app.items.iter().enumerate() {
                            if it.hit_rect.intersects(&lr) {
                                app.selected_set.insert(i);
                                if app.selected_idx.is_none() {
                                    app.selected_idx = Some(i);
                                }
                            }
                        }
                        if app.last_drag_redraw.elapsed() >= Duration::from_millis(12) {
                            app.last_drag_redraw = Instant::now();
                            app.redraw_layered_surface(0);
                        }
                    }
                    return;
                }
                if let Some(d_idx) = app.drag_idx {
                    if left_down {
                        let dx = pt.x - app.drag_start_mouse.x;
                        let dy = pt.y - app.drag_start_mouse.y;
                        if !app.is_dragging && (dx.abs() > 8 || dy.abs() > 8) {
                            app.is_dragging = true;
                        }
                        if app.is_dragging {
                            let hw = app.items[d_idx].hit_rect.width;
                            let hh = app.items[d_idx].hit_rect.height;
                            app.drag_cur_x = (app.drag_orig_x + dx).clamp(0, app.screen_w - hw);
                            app.drag_cur_y = (app.drag_orig_y + dy).clamp(0, app.screen_h - hh);
                            if app.last_drag_redraw.elapsed() >= Duration::from_millis(12) {
                                app.last_drag_redraw = Instant::now();
                                app.redraw_layered_surface(0);
                            }
                        }
                        return;
                    }
                }
                if let Some(ref mut ql) = app.quick_look {
                    let next_btn = if ql.back_btn_rect.contains_pt(pt) {
                        1
                    } else if ql.open_btn_rect.contains_pt(pt) {
                        2
                    } else if ql.close_btn_rect.contains_pt(pt) {
                        3
                    } else if ql.pdf_prev_rect.contains_pt(pt) {
                        4
                    } else if ql.pdf_next_rect.contains_pt(pt) {
                        5
                    } else if ql.toggle_mode_rect.contains_pt(pt) {
                        6
                    } else {
                        0
                    };
                    let mut next_row = None;
                    for &(eidx, r) in &ql.row_rects {
                        if r.contains_pt(pt) {
                            next_row = Some(eidx);
                            break;
                        }
                    }
                    if next_btn != ql.hover_btn || next_row != ql.hover_row {
                        ql.hover_btn = next_btn;
                        ql.hover_row = next_row;
                        app.redraw_layered_surface(0);
                    }
                    return;
                }
                let pin_hit = app.hit_test_pin_dock(pt);
                let hit = if pin_hit.is_some() {
                    None
                } else {
                    app.hit_test(pt)
                };
                if hit != app.hover_idx || pin_hit != app.pin_hover_idx {
                    app.hover_idx = hit;
                    app.pin_hover_idx = pin_hit;
                    app.redraw_layered_surface(0);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let pt = unpack_pt(lparam);
            with_app(|app| {
                if !app.is_open {
                    return;
                }
                if app.rename_idx.is_some() {
                    app.commit_rename();
                }
                if app.quick_look.is_some() {
                    enum QlClick {
                        Close,
                        Back,
                        Open(String),
                        PdfStep(i32),
                        ToggleDocMode,
                        SubPath(PathBuf, String),
                        None,
                    }
                    let act = {
                        let ql = app.quick_look.as_ref().unwrap();
                        if !ql.card_rect.contains_pt(pt) || ql.close_btn_rect.contains_pt(pt) {
                            QlClick::Close
                        } else if ql.back_btn_rect.contains_pt(pt) {
                            QlClick::Back
                        } else if ql.open_btn_rect.contains_pt(pt) {
                            let p = if ql.current_path.as_os_str().is_empty() {
                                app.items
                                    .get(ql.item_idx)
                                    .map(|i| i.parsing_path.clone())
                                    .unwrap_or_default()
                            } else {
                                ql.current_path.to_string_lossy().into_owned()
                            };
                            QlClick::Open(p)
                        } else if ql.pdf_prev_rect.contains_pt(pt) {
                            QlClick::PdfStep(-1)
                        } else if ql.pdf_next_rect.contains_pt(pt) {
                            QlClick::PdfStep(1)
                        } else if ql.toggle_mode_rect.contains_pt(pt) {
                            QlClick::ToggleDocMode
                        } else {
                            let mut hit_entry = QlClick::None;
                            if let PreviewContent::FolderList {
                                ref entries,
                                is_archive: false,
                                ..
                            } = ql.content
                            {
                                for &(eidx, r) in &ql.row_rects {
                                    if r.contains_pt(pt) {
                                        if let Some(e) = entries.get(eidx) {
                                            hit_entry =
                                                QlClick::SubPath(e.path.clone(), e.name.clone());
                                        }
                                        break;
                                    }
                                }
                            }
                            hit_entry
                        }
                    };
                    match act {
                        QlClick::Close => {
                            app.close_quick_look();
                            app.redraw_layered_surface(0);
                        }
                        QlClick::Back => app.quick_look_go_back(),
                        QlClick::Open(p) => app.launch_path_async(p, false),
                        QlClick::PdfStep(d) => app.quick_look_pdf_step(d),
                        QlClick::ToggleDocMode => app.quick_look_toggle_doc_mode(),
                        QlClick::SubPath(p, name) => app.open_quick_look_subpath(p, name),
                        QlClick::None => {}
                    }
                    return;
                }
                if let Some(pin_idx) = app.hit_test_pin_dock(pt) {
                    app.launch_item_async(pin_idx, false);
                    return;
                }
                let hit = app.hit_test(pt);
                let Some(idx) = hit else {
                    // Begin potential lasso selection; plain click without drag closes curtain
                    app.lasso_down = true;
                    app.lasso_active = false;
                    app.lasso_start = pt;
                    app.lasso_cur = pt;
                    let _ = SetCapture(hwnd);
                    return;
                };
                if is_ctrl_down() {
                    if !app.selected_set.remove(&idx) {
                        app.selected_set.insert(idx);
                    }
                    app.selected_idx = Some(idx);
                    app.redraw_layered_surface(0);
                    return;
                }
                if !app.selected_set.contains(&idx) {
                    app.selected_set.clear();
                    app.selected_set.insert(idx);
                }
                app.selected_idx = Some(idx);
                app.drag_idx = Some(idx);
                app.is_dragging = false;
                app.drag_start_mouse = pt;
                app.drag_orig_x = app.items[idx].hit_rect.x;
                app.drag_orig_y = app.items[idx].hit_rect.y;
                app.drag_cur_x = app.drag_orig_x;
                app.drag_cur_y = app.drag_orig_y;
                let _ = SetCapture(hwnd);
                app.redraw_layered_surface(0);
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            with_app(|app| {
                if app.lasso_down {
                    app.lasso_down = false;
                    if app.lasso_active {
                        app.lasso_active = false;
                        app.redraw_layered_surface(0);
                    } else if !app.selected_set.is_empty() {
                        app.selected_set.clear();
                        app.selected_idx = None;
                        app.redraw_layered_surface(0);
                    } else {
                        app.slide_up();
                    }
                    return;
                }
                let Some(idx) = app.drag_idx.take() else {
                    return;
                };
                let was_drag = app.is_dragging;
                app.is_dragging = false;

                if was_drag {
                    let dx = app.drag_cur_x - app.drag_orig_x;
                    let dy = app.drag_cur_y - app.drag_orig_y;
                    if app.selected_set.len() > 1 && app.selected_set.contains(&idx) {
                        app.move_selected_group(dx, dy);
                    } else {
                        let cx = app.drag_cur_x;
                        let cy = app.drag_cur_y;
                        if app.cfg.grid_snap_mode {
                            app.place_on_grid_with_auto_shift(idx, cx, cy);
                        } else {
                            let (px, py) = app.local_to_phys(cx, cy);
                            app.items[idx].phys_x = px;
                            app.items[idx].phys_y = py;
                            app.items[idx].hit_rect = app.compute_hit_rect(px, py);
                            let ppath = app.items[idx].parsing_path.clone();
                            app.redraw_layered_surface(0);
                            app.save_local_disk_cache();
                            app.queue_commit_positions(vec![(ppath, px, py)]);
                        }
                    }
                } else if app.cfg.single_click_launch {
                    app.launch_item_async(idx, false);
                }
            });
            let _ = ReleaseCapture();
            return LRESULT(0);
        }
        WM_CAPTURECHANGED => {
            with_app(|app| {
                let was_active = app.lasso_down || app.lasso_active || app.drag_idx.is_some();
                app.lasso_down = false;
                app.lasso_active = false;
                app.drag_idx = None;
                app.is_dragging = false;
                if was_active && app.is_open {
                    app.redraw_layered_surface(0);
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDBLCLK => {
            let pt = unpack_pt(lparam);
            with_app(|app| {
                if app.quick_look.is_some() || app.cfg.single_click_launch {
                    return;
                }
                if let Some(idx) = app.hit_test(pt) {
                    app.drag_idx = None;
                    app.is_dragging = false;
                    app.launch_item_async(idx, false);
                }
            });
            return LRESULT(0);
        }
        WM_RBUTTONDOWN => {
            let pt = unpack_pt(lparam);
            let screen_pt = cursor_pos();
            let mut deferred = DeferredD2Op::None;
            with_app(|app| {
                if !app.is_open {
                    return;
                }
                if app.quick_look.is_some() {
                    app.close_quick_look();
                    app.redraw_layered_surface(0);
                    return;
                }
                let hit = app.hit_test(pt);
                if let Some(idx) = hit {
                    if is_shift_down() {
                        let ppath = app.items[idx].parsing_path.clone();
                        if !ppath.is_empty() && !ppath.starts_with("::") {
                            app.menu_open = true;
                            deferred = DeferredD2Op::ExplorerMenu {
                                path: ppath,
                                pt: screen_pt,
                            };
                            return;
                        }
                    }
                }
                app.show_custom_context_menu(hit, screen_pt);
            });
            run_deferred_d2_op(hwnd, deferred);
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
            with_app(|app| {
                if is_ctrl_down() {
                    let step = if delta > 0 { -12 } else { 12 };
                    app.cfg.backdrop_alpha = (app.cfg.backdrop_alpha + step).clamp(2, 245);
                    app.save_config();
                    let pct = ((1.0 - (app.cfg.backdrop_alpha as f64 / 245.0)) * 100.0).round() as i32;
                    let lang = app.suite_cfg.lang();
                    app.toast_text = format!(
                        "{}: {}%",
                        crate::i18n::tr(lang, "Прозорість фону", "Backdrop transparency"),
                        pct
                    );
                    let _ = KillTimer(hwnd, TIMER_TOAST);
                    let _ = SetTimer(hwnd, TIMER_TOAST, 1500, None);
                    app.redraw_layered_surface(0);
                } else if app.quick_look.is_some() {
                    let lines = if delta > 0 { -3 } else { 3 };
                    app.quick_look_scroll(lines);
                } else if delta > 0 && app.is_open {
                    app.slide_up();
                }
            });
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            let mut deferred = DeferredD2Op::None;
            with_app(|app| {
                if !app.is_open {
                    return;
                }
                if app.rename_idx.is_some() {
                    if vk == VK_ESCAPE.0 {
                        app.rename_idx = None;
                        app.rename_buffer.clear();
                        app.redraw_layered_surface(0);
                    } else if vk == VK_RETURN.0 {
                        app.commit_rename();
                    } else if vk == VK_BACK.0 {
                        app.rename_buffer.pop();
                        app.redraw_layered_surface(0);
                    }
                    return;
                }

                if vk == VK_SPACE.0 && app.type_buffer.is_empty() {
                    if app.quick_look.is_some() {
                        app.close_quick_look();
                        app.redraw_layered_surface(0);
                    } else if let Some(target_idx) = app.selected_idx.or(app.hover_idx) {
                        app.selected_idx = Some(target_idx);
                        app.open_quick_look(target_idx);
                    }
                    return;
                }

                if vk == VK_ESCAPE.0 {
                    if app.quick_look.is_some() {
                        app.close_quick_look();
                        app.redraw_layered_surface(0);
                    } else if !app.type_buffer.is_empty() {
                        app.type_buffer.clear();
                        app.selected_idx = None;
                        app.redraw_layered_surface(0);
                    } else if !app.selected_set.is_empty() {
                        app.selected_set.clear();
                        app.selected_idx = None;
                        app.redraw_layered_surface(0);
                    } else {
                        app.slide_up();
                    }
                } else if vk == VK_RETURN.0 {
                    if let Some(ql) = app.quick_look.take() {
                        let p = if !ql.current_path.as_os_str().is_empty() {
                            ql.current_path.to_string_lossy().into_owned()
                        } else {
                            app.items
                                .get(ql.item_idx)
                                .map(|i| i.parsing_path.clone())
                                .unwrap_or_default()
                        };
                        drop(ql);
                        app.ql_worker.cancel_pending();
                        app.ql_worker.clear_cache();
                        crate::render::release_render_caches();
                        app.launch_path_async(p, false);
                    } else if let Some(sel) = app.selected_idx {
                        app.launch_item_async(sel, false);
                    }
                } else if vk == VK_BACK.0 && app.quick_look.is_some() {
                    app.quick_look_go_back();
                } else if vk == VK_PRIOR.0 && app.quick_look.is_some() {
                    app.quick_look_scroll(-10);
                } else if vk == VK_NEXT.0 && app.quick_look.is_some() {
                    app.quick_look_scroll(10);
                } else if vk == VK_BACK.0 && !app.type_buffer.is_empty() {
                    app.type_buffer.pop();
                    app.update_quick_search_match();
                    app.redraw_layered_surface(0);
                } else if vk == VK_F2.0 {
                    app.close_quick_look();
                    app.start_rename_selected();
                } else if vk == VK_DELETE.0 {
                    app.close_quick_look();
                    let paths = app.collect_selected_recycle_paths();
                    if !paths.is_empty() {
                        deferred = DeferredD2Op::RecyclePaths(paths);
                    }
                } else if vk == VK_LEFT.0 {
                    app.navigate_arrow(-1, 0);
                    if app.quick_look.is_some() {
                        if let Some(sel) = app.selected_idx {
                            app.open_quick_look(sel);
                        }
                    }
                } else if vk == VK_RIGHT.0 {
                    app.navigate_arrow(1, 0);
                    if app.quick_look.is_some() {
                        if let Some(sel) = app.selected_idx {
                            app.open_quick_look(sel);
                        }
                    }
                } else if vk == VK_UP.0 {
                    app.navigate_arrow(0, -1);
                    if app.quick_look.is_some() {
                        if let Some(sel) = app.selected_idx {
                            app.open_quick_look(sel);
                        }
                    }
                } else if vk == VK_DOWN.0 {
                    app.navigate_arrow(0, 1);
                    if app.quick_look.is_some() {
                        if let Some(sel) = app.selected_idx {
                            app.open_quick_look(sel);
                        }
                    }
                }
            });
            run_deferred_d2_op(hwnd, deferred);
            return LRESULT(0);
        }
        WM_CHAR => {
            with_app(|app| {
                let Some(ch) = decode_wm_char_utf16(&mut app.pending_surrogate, wparam.0) else {
                    return;
                };
                if ch.is_control() || !app.is_open {
                    return;
                }
                if app.rename_idx.is_some() {
                    if !matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                        app.rename_buffer.push(ch);
                        app.redraw_layered_surface(0);
                    }
                    return;
                }
                if ch == ' ' && app.type_buffer.is_empty() {
                    return;
                }
                app.close_quick_look();
                app.type_buffer.push(ch);
                let _ = KillTimer(hwnd, TIMER_TYPE_RESET);
                let _ = SetTimer(hwnd, TIMER_TYPE_RESET, 2400, None);
                app.update_quick_search_match();
                app.redraw_layered_surface(0);
            });
            return LRESULT(0);
        }
        WM_DPICHANGED | WM_DISPLAYCHANGE => {
            with_app(|app| {
                app.dpi = get_window_dpi_scale(hwnd);
                app.refresh_monitor_layout();
                app.update_sensor_visibility_now();
                if app.is_open {
                    app.redraw_layered_surface(0);
                }
            });
            return LRESULT(0);
        }
        WM_DROPFILES => {
            let hdrop = HDROP(wparam.0 as *mut c_void);
            let mut copy_jobs: Vec<(PathBuf, PathBuf)> = Vec::new();
            if let Some(desk) = user_desktop_dir() {
                let count = DragQueryFileW(hdrop, 0xFFFF_FFFF, None);
                for i in 0..count {
                    let len = DragQueryFileW(hdrop, i, None);
                    if len > 0 {
                        let mut buf = vec![0u16; (len as usize) + 2];
                        DragQueryFileW(hdrop, i, Some(&mut buf));
                        let src_str = from_wide_nul(&buf);
                        let src_path = PathBuf::from(&src_str);
                        if let Some(name) = src_path.file_name() {
                            let dest = desk.join(name);
                            copy_jobs.push((src_path, dest));
                        }
                    }
                }
            }
            DragFinish(hdrop);
            if !copy_jobs.is_empty() {
                let hwnd_val = hwnd.0 as isize;
                std::thread::spawn(move || {
                    let mut copied_any = false;
                    for (src, dest) in copy_jobs {
                        if src.is_file() && !dest.exists() && std::fs::copy(&src, &dest).is_ok() {
                            copied_any = true;
                        }
                    }
                    if copied_any {
                        unsafe {
                            let _ = PostMessageW(
                                HWND(hwnd_val as *mut c_void),
                                WM_APP_FS_CHANGED,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                });
            }
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            if let Ok(cur) = LoadCursorW(None, IDC_ARROW) {
                let _ = SetCursor(cur);
            }
            return LRESULT(1);
        }
        WM_DESTROY => {
            let _ = UnregisterHotKey(hwnd, HOTKEY_ID);
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {
            let tm = TOGGLE_MSG_ATOMIC.load(Ordering::Relaxed);
            if tm != 0 && msg == tm {
                with_app(|app| app.toggle_veil());
                return LRESULT(0);
            }
            let rm = RELOAD_MSG_ATOMIC.load(Ordering::Relaxed);
            if rm != 0 && msg == rm {
                with_app(|app| {
                    let prev_grid = app.cfg.grid_snap_mode;
                    app.load_config();
                    if !prev_grid && app.cfg.grid_snap_mode {
                        app.align_all_to_grid_now();
                    }
                    app.update_sensor_visibility_now();
                    if app.is_open {
                        app.redraw_layered_surface(0);
                    }
                });
                return LRESULT(0);
            }
            let srm = SUITE_RELOAD_MSG_ATOMIC.load(Ordering::Relaxed);
            if srm != 0 && msg == srm {
                with_app(|app| {
                    app.theme = load_active_theme();
                    app.apply_suite_settings();
                    app.update_sensor_visibility_now();
                    if app.is_open {
                        app.redraw_layered_surface(0);
                    }
                });
                return LRESULT(0);
            }
            let thm = THEME_SYNC_MSG_ATOMIC.load(Ordering::Relaxed);
            if thm != 0 && msg == thm {
                with_app(|app| {
                    let next = load_active_theme();
                    if next == app.theme {
                        return;
                    }
                    let acc_changed = next.accent1 != app.theme.accent1;
                    app.theme = next;
                    if acc_changed {
                        let acc = app.theme.accent1;
                        app.sensor.bmp_hover = render_sensor_bar(
                            app.sensor.bounds.width,
                            app.sensor.bounds.height,
                            SuiteTheme::with_alpha(acc, 215),
                            340,
                        );
                    }
                    if app.is_open {
                        app.redraw_layered_surface(0);
                    }
                    if app.menu_open {
                        app.render_menu();
                    }
                });
                return LRESULT(0);
            }
            let am = ACTION_MSG_ATOMIC.load(Ordering::Relaxed);
            if am != 0 && msg == am {
                match wparam.0 {
                    ACT_D2_RESTORE_BASELINE => {
                        with_app(|app| app.restore_baseline_positions());
                    }
                    ACT_D2_SAVE_BASELINE => {
                        with_app(|app| app.save_current_as_baseline());
                    }
                    ACT_D2_RESYNC => {
                        with_app(|app| app.spawn_async_explorer_sync(false, false));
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

unsafe extern "system" fn sensor_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEMOVE => {
            with_app(|app| {
                if !app.sensor.tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    app.sensor.tracking_mouse = true;
                    if let Some(ref b) = app.sensor.bmp_hover {
                        set_layered_bitmap(hwnd, b, app.sensor.bounds.x, app.sensor.bounds.y);
                    }
                    if !app.is_open {
                        let _ = SetTimer(hwnd, TIMER_SENSOR_DWELL, 90, None);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            let _ = KillTimer(hwnd, TIMER_SENSOR_DWELL);
            with_app(|app| {
                app.sensor.tracking_mouse = false;
                if let Some(ref b) = app.sensor.bmp_idle {
                    set_layered_bitmap(hwnd, b, app.sensor.bounds.x, app.sensor.bounds.y);
                }
            });
            return LRESULT(0);
        }
        WM_TIMER => {
            if wparam.0 == TIMER_SENSOR_DWELL {
                let _ = KillTimer(hwnd, TIMER_SENSOR_DWELL);
                with_app(|app| {
                    if app.sensor.bounds.contains_pt(cursor_pos()) && !app.is_open {
                        app.slide_down();
                    }
                });
            }
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let _ = KillTimer(hwnd, TIMER_SENSOR_DWELL);
            with_app(|app| app.toggle_veil());
            return LRESULT(0);
        }
        _ => {}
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

                let mut need_render = false;
                if let Some(ref mut m) = app.menu {
                    let mut found_row = -1i32;
                    let mut found_sub = -1i32;
                    for (i, r) in m.rows.iter().enumerate() {
                        if r.bounds.contains_pt(pt) {
                            found_row = i as i32;
                            if r.kind == "seg" {
                                if m.seg_left_rect.contains_pt(pt) {
                                    found_sub = 0;
                                } else if m.seg_right_rect.contains_pt(pt) {
                                    found_sub = 1;
                                }
                            } else if r.kind == "swatches" {
                                for k in 0..3 {
                                    if m.swatch_rects[k].contains_pt(pt) {
                                        found_sub = k as i32;
                                        break;
                                    }
                                }
                            }
                            break;
                        }
                    }
                    if found_row != m.hover_row || found_sub != m.hover_sub {
                        m.hover_row = found_row;
                        m.hover_sub = found_sub;
                        need_render = true;
                    }
                }
                if need_render {
                    app.render_menu();
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            with_app(|app| {
                let mut need_render = false;
                if let Some(ref mut m) = app.menu {
                    m.tracking_mouse = false;
                    if !m.dragging_slider && (m.hover_row != -1 || m.hover_sub != -1) {
                        m.hover_row = -1;
                        m.hover_sub = -1;
                        need_render = true;
                    }
                }
                if need_render {
                    app.render_menu();
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let pt = unpack_pt(lparam);
            let mut menu_to_destroy: Option<HWND> = None;
            let mut focus_veil: Option<HWND> = None;
            let mut deferred = DeferredD2Op::None;
            with_app(|app| {
                let mut clicked_kind: &'static str = "";
                let mut clicked_act: Option<MenuAction> = None;
                let mut seg_choice: Option<bool> = None;
                let mut swatch_choice: Option<i32> = None;

                if let Some(ref mut m) = app.menu {
                    for r in &m.rows {
                        if !r.bounds.contains_pt(pt) {
                            continue;
                        }
                        clicked_kind = r.kind;
                        clicked_act = r.action;
                        if r.kind == "slider" {
                            m.dragging_slider = true;
                            let _ = SetCapture(hwnd);
                        } else if r.kind == "seg" {
                            if m.seg_left_rect.contains_pt(pt) {
                                seg_choice = Some(true);
                            } else if m.seg_right_rect.contains_pt(pt) {
                                seg_choice = Some(false);
                            }
                        } else if r.kind == "swatches" {
                            let tids = [0, 2, 3];
                            for k in 0..3 {
                                if m.swatch_rects[k].contains_pt(pt) {
                                    swatch_choice = Some(tids[k]);
                                    break;
                                }
                            }
                        }
                        break;
                    }
                }

                match clicked_kind {
                    "slider" => app.update_menu_slider(pt.x),
                    "seg" => {
                        if let Some(is_grid) = seg_choice {
                            app.cfg.grid_snap_mode = is_grid;
                            app.save_config();
                            if is_grid {
                                app.align_all_to_grid_now();
                            }
                            app.render_menu();
                        }
                    }
                    "swatches" => {
                        if let Some(t) = swatch_choice {
                            app.cfg.glass_tint_index = t;
                            app.save_config();
                            if app.is_open {
                                app.redraw_layered_surface(0);
                            }
                            app.render_menu();
                        }
                    }
                    "toggle" => {
                        if let Some(act) = clicked_act {
                            let _ = app.execute_menu_action(act);
                            app.render_menu();
                        }
                    }
                    "action" => {
                        let veil_hwnd = app.veil_hwnd;
                        menu_to_destroy = app.take_context_menu_hwnd();
                        if let Some(act) = clicked_act {
                            deferred = app.execute_menu_action(act);
                        }
                        if app.is_open && matches!(deferred, DeferredD2Op::None) {
                            focus_veil = Some(veil_hwnd);
                        }
                    }
                    _ => {}
                }
            });
            if let Some(mh) = menu_to_destroy {
                let _ = DestroyWindow(mh);
            }
            if let Some(vh) = focus_veil {
                let _ = SetForegroundWindow(vh);
                let _ = SetFocus(vh);
            }
            let vh_raw = VEIL_HWND_ATOMIC.load(Ordering::Relaxed);
            if vh_raw != 0 {
                run_deferred_d2_op(HWND(vh_raw as *mut c_void), deferred);
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            with_app(|app| {
                let mut finished_drag = false;
                if let Some(ref mut m) = app.menu {
                    if m.dragging_slider {
                        m.dragging_slider = false;
                        finished_drag = true;
                    }
                }
                if finished_drag {
                    app.save_config();
                }
            });
            let _ = ReleaseCapture();
            return LRESULT(0);
        }
        WM_CAPTURECHANGED => {
            with_app(|app| {
                let mut finished_drag = false;
                if let Some(ref mut m) = app.menu {
                    if m.dragging_slider {
                        m.dragging_slider = false;
                        finished_drag = true;
                    }
                }
                if finished_drag {
                    app.save_config();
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
            let mut menu_to_destroy: Option<HWND> = None;
            let mut focus_veil: Option<HWND> = None;
            with_app(|app| {
                let veil = app.veil_hwnd;
                menu_to_destroy = app.take_context_menu_hwnd();
                if app.is_open {
                    focus_veil = Some(veil);
                }
            });
            if let Some(mh) = menu_to_destroy {
                let _ = DestroyWindow(mh);
            }
            if let Some(vh) = focus_veil {
                let _ = SetForegroundWindow(vh);
                let _ = SetFocus(vh);
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub(super) enum DeferredD2Op {
    None,
    ExplorerMenu { path: String, pt: PointI },
    RecyclePaths(Vec<String>),
    QuitModule,
}

fn run_deferred_d2_op(veil_hwnd: HWND, op: DeferredD2Op) {
    match op {
        DeferredD2Op::None => {}
        DeferredD2Op::QuitModule => unsafe {
            let _ = DestroyWindow(veil_hwnd);
        },
        DeferredD2Op::ExplorerMenu { path, pt } => unsafe {
            show_explorer_context_menu(veil_hwnd, &path, pt);
            with_app(|app| {
                app.menu_open = false;
            });
            let _ = SetForegroundWindow(veil_hwnd);
            let _ = SetFocus(veil_hwnd);
            let _ = SetTimer(veil_hwnd, TIMER_FSW_DEBOUNCE, 600, None);
        },
        DeferredD2Op::RecyclePaths(paths) => unsafe {
            let cnt = paths.len();
            // Temporarily drop HWND_TOPMOST so any SHFileOperationW confirmation/error dialog
            // renders above the full-screen Desktop 2.0 curtain rather than trapped behind it.
            let _ = SetWindowPos(
                veil_hwnd,
                HWND_NOTOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            let ok = send_to_recycle_bin(&paths);
            let is_still_open = with_app(|app| app.is_open).unwrap_or(false);
            if is_still_open {
                let _ = SetWindowPos(
                    veil_hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
                let _ = SetForegroundWindow(veil_hwnd);
                let _ = SetFocus(veil_hwnd);
            }
            if ok {
                with_app(|app| {
                    app.selected_set.clear();
                    app.selected_idx = None;
                    app.sync_with_explorer_and_save_cache();
                    let lang = app.suite_cfg.lang();
                    app.show_toast(if cnt == 1 {
                        crate::i18n::tr(lang, "Переміщено в Кошик", "Moved to Recycle Bin")
                            .to_string()
                    } else {
                        format!(
                            "{}: {} {}",
                            crate::i18n::tr(lang, "Переміщено в Кошик", "Moved to Recycle Bin"),
                            cnt,
                            crate::i18n::tr(lang, "об'єктів", "items")
                        )
                    });
                });
            }
        },
    }
}

pub fn run() {
    set_dpi_aware();
    let Some(_instance_guard) = acquire_single_instance(
        "Local\\AetherDesktop2PortalMutex",
        "WM_AETHER_DESKTOP2_TOGGLE",
    ) else {
        return;
    };
    RELOAD_MSG_ATOMIC.store(register_window_message(MSG_DESKTOP2_RELOAD), Ordering::Relaxed);
    SUITE_RELOAD_MSG_ATOMIC.store(
        register_window_message(MSG_SUITE_CONFIG_RELOAD),
        Ordering::Relaxed,
    );
    ACTION_MSG_ATOMIC.store(register_window_message(MSG_DESKTOP2_ACTION), Ordering::Relaxed);
    QUIT_ALL_MSG_ATOMIC.store(register_window_message(MSG_SUITE_QUIT_ALL), Ordering::Relaxed);
    THEME_SYNC_MSG_ATOMIC.store(register_window_message(MSG_THEME_SYNC), Ordering::Relaxed);

    let _com = crate::win_utils::ComInitGuard::init_sta();

    let base_dir = exe_dir();
    let icon_cache_dir = base_dir.join("icon_cache");
    let _ = std::fs::create_dir_all(&icon_cache_dir);

    let suite_cfg = SuiteConfig::load();
    let mon = resolve_target_monitor(suite_cfg.target_monitor);
    let dpi = mon.dpi_scale;
    let wa = mon.work_area;
    let screen_bounds = mon.bounds;

    unsafe {
        let hinst = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();

        let veil_cls = to_wide("AetherDesktop2VeilClass");
        let wc_veil = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(veil_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(veil_cls.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc_veil);

        let sensor_cls = to_wide("AetherDesktop2SensorClass");
        let wc_sensor = WNDCLASSW {
            lpfnWndProc: Some(sensor_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(sensor_cls.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc_sensor);

        let menu_cls = to_wide("AetherDesktop2MenuClass");
        let wc_menu = WNDCLASSW {
            lpfnWndProc: Some(menu_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(menu_cls.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc_menu);

        let title = to_wide("Aether Translucent Desktop");
        let veil_hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            PCWSTR(veil_cls.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            wa.x,
            wa.y - wa.height - 20,
            wa.width,
            wa.height,
            HWND::default(),
            None,
            hinst,
            None,
        )
        .unwrap_or_default();
        if veil_hwnd.0.is_null() {
            return;
        }

        VEIL_HWND_ATOMIC.store(veil_hwnd.0 as isize, Ordering::Relaxed);
        TOGGLE_MSG_ATOMIC.store(_instance_guard.toggle_msg, Ordering::Relaxed);

        let hk = suite_cfg.hotkey_desktop2;
        if hk.vk != 0 {
            let _ = RegisterHotKey(veil_hwnd, HOTKEY_ID, HOT_KEY_MODIFIERS(hk.mods), hk.vk);
        }
        apply_window_blur(
            veil_hwnd,
            suite_cfg.acrylic_blur_enabled,
            true,
            suite_cfg.acrylic_blur_opacity,
        );
        DragAcceptFiles(veil_hwnd, true);
        let _ = ShowWindow(veil_hwnd, SW_HIDE);

        let sensor_w = scale(560.0, dpi).min((screen_bounds.width - 32).max(160));
        let sensor_h = scale(10.0, dpi).max(8);
        let sensor_bounds = RectI::new(
            screen_bounds.x + (screen_bounds.width - sensor_w) / 2,
            screen_bounds.y,
            sensor_w,
            sensor_h,
        );
        let sensor_title = to_wide("");
        let sensor_hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            PCWSTR(sensor_cls.as_ptr()),
            PCWSTR(sensor_title.as_ptr()),
            WS_POPUP,
            sensor_bounds.x,
            sensor_bounds.y,
            sensor_bounds.width,
            sensor_bounds.height,
            HWND::default(),
            None,
            hinst,
            None,
        )
        .unwrap_or_default();

        let init_theme = load_active_theme();
        let bmp_idle = render_sensor_bar(sensor_w, sensor_h, Color::argb(75, 248, 250, 252), 240);
        let bmp_hover = render_sensor_bar(
            sensor_w,
            sensor_h,
            SuiteTheme::with_alpha(init_theme.accent1, 215),
            340,
        );
        if !sensor_hwnd.0.is_null() {
            if let Some(ref b) = bmp_idle {
                set_layered_bitmap(sensor_hwnd, b, sensor_bounds.x, sensor_bounds.y);
            }
        }

        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        let hooks = vec![
            SetWinEventHook(0x0003, 0x0003, None, Some(win_event_proc), 0, 0, flags),
            SetWinEventHook(0x0016, 0x0017, None, Some(win_event_proc), 0, 0, flags),
            SetWinEventHook(0x8002, 0x8003, None, Some(win_event_proc), 0, 0, flags),
            SetWinEventHook(0x8017, 0x8018, None, Some(win_event_proc), 0, 0, flags),
        ];

        let mut state = AppState {
            veil_hwnd,
            toggle_msg: _instance_guard.toggle_msg,
            cfg_path: base_dir.join("veil_config.json"),
            baseline_path: base_dir.join("baseline_positions.json"),
            layout_cache_path: base_dir.join("layout_cache.json"),
            icon_cache_dir,
            cfg: VeilConfig::default(),
            suite_cfg,
            theme: init_theme,
            sensor: SensorState {
                hwnd: sensor_hwnd,
                bounds: sensor_bounds,
                bmp_idle,
                bmp_hover,
                tracking_mouse: false,
            },
            menu: None,
            context_item_idx: None,
            grid_origin_x: 14,
            grid_origin_y: 2,
            grid_step_x: scale(84.0, dpi).max(68),
            grid_step_y: scale(100.0, dpi).max(84),
            grid_cols: 24,
            grid_rows: 10,
            mon_bounds: screen_bounds,
            mon_work_x: wa.x,
            mon_work_y: wa.y,
            screen_w: wa.width,
            screen_h: wa.height,
            dpi,
            is_open: false,
            is_animating: false,
            anim_opening: false,
            menu_open: false,
            anim_start: Instant::now(),
            surface: None,
            bg_cache: PixelLayerCache::new(),
            backdrop: FrostedBackdrop::new(),
            backdrop_rev: 0,
            hires_timer: HiResTimerGuard::new(),
            last_drag_redraw: Instant::now(),
            items: Vec::new(),
            hover_idx: None,
            selected_idx: None,
            selected_set: HashSet::new(),
            lasso_down: false,
            lasso_active: false,
            lasso_start: PointI::default(),
            lasso_cur: PointI::default(),
            pin_hit_rects: Vec::new(),
            pin_hover_idx: None,
            rename_idx: None,
            rename_buffer: String::new(),
            drag_idx: None,
            is_dragging: false,
            drag_start_mouse: PointI::default(),
            drag_orig_x: 0,
            drag_orig_y: 0,
            drag_cur_x: 0,
            drag_cur_y: 0,
            type_buffer: String::new(),
            pending_surrogate: None,
            monitor_count: enumerate_monitors().len().max(1),
            toast_text: String::new(),
            quick_look: None,
            ql_worker: QuickLookWorker::spawn(veil_hwnd, WM_APP_PREVIEW_READY),
            pending_commits: Vec::new(),
            explorer_sync_busy: Arc::new(AtomicBool::new(false)),
            explorer_snap_slot: Arc::new(Mutex::new(None)),
            hooks,
        };

        state.load_config();
        if !state.try_load_from_local_disk_cache() {
            state.sync_with_explorer_and_save_cache();
        }
        if !state.baseline_path.exists() && !state.items.is_empty() {
            state.save_current_as_baseline();
        }
        state.update_sensor_visibility_now();

        APP.with(|cell| {
            *cell.borrow_mut() = Some(state);
        });

        let _ = SetTimer(veil_hwnd, TIMER_BOOT_CHECK, 8000, None);
        let dir_watcher_user = user_desktop_dir()
            .and_then(|d| spawn_dir_watcher(d, veil_hwnd.0 as isize, WM_APP_FS_CHANGED, false));
        let dir_watcher_public = public_desktop_dir()
            .and_then(|d| spawn_dir_watcher(d, veil_hwnd.0 as isize, WM_APP_FS_CHANGED, false));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        VEIL_HWND_ATOMIC.store(0, Ordering::Relaxed);
        drop(dir_watcher_user);
        drop(dir_watcher_public);
        let _ = UnregisterHotKey(veil_hwnd, HOTKEY_ID);
        with_app(|app| {
            app.close_context_menu();
            for h in app.hooks.drain(..) {
                if !h.is_invalid() {
                    let _ = UnhookWinEvent(h);
                }
            }
            if !app.sensor.hwnd.0.is_null() {
                let _ = DestroyWindow(app.sensor.hwnd);
                app.sensor.hwnd = HWND::default();
            }
        });
        let _ = DestroyWindow(veil_hwnd);
        APP.with(|cell| {
            *cell.borrow_mut() = None;
        });
    }
}
