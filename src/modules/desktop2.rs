//! Desktop 2.0 module (`AetherSuite.exe --module desktop2`).
//! Translucent pull-down desktop curtain with 1:1 Windows Explorer icon sync, local PNG cache,
//! Grid auto-shift & Free drag modes, custom per-pixel alpha Aether Eclipse context menu,
//! live Ctrl+Wheel opacity, type-to-find quick search, and smart clean-desktop top-edge sensor.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use windows::core::{Interface, PCWSTR, PWSTR, VARIANT};
use windows::Win32::Foundation::{ HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, IServiceProvider, CLSCTX_ALL,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT, WM_MOUSELEAVE};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, UnregisterHotKey,
    HOT_KEY_MODIFIERS, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_DELETE, VK_DOWN, VK_ESCAPE, VK_F2,
    VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SPACE, VK_UP,
};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    DragAcceptFiles, DragFinish, DragQueryFileW, IFolderView, IShellBrowser, IShellWindows,
    SHGetFileInfoW, SHGetImageList, SHGetNameFromIDList, SHParseDisplayName, ShellWindows, HDROP,
    SHFILEINFOW, SHGFI_PIDL, SHGFI_SYSICONINDEX, SHIL_EXTRALARGE, SID_STopLevelBrowser,
    SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY, SVGIO_ALLVIEW, SVSI_POSITIONITEM,
    SWC_DESKTOP, SWFO_NEEDDISPATCH,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, KillTimer,
    LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassW, SetCursor, SetForegroundWindow,
    SetTimer, SetWindowPos, ShowWindow, TranslateMessage, CS_DBLCLKS, HWND_TOPMOST, IDC_ARROW, MSG,
    SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNOACTIVATE,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_ACTIVATE, WM_APP, WM_CHAR, WM_CLOSE,
    WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_DROPFILES, WM_HOTKEY, WM_KEYDOWN,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN,
    WM_SETCURSOR, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

use crate::gdip::{
    set_layered_bitmap, Bitmap, Color, Font, Graphics, GraphicsPath, LinearGradientBrush, Pen,
    PointI, RectF, RectI, SolidBrush, StringFormat, STRING_ALIGN_CENTER, STRING_ALIGN_FAR,
    STRING_ALIGN_NEAR,
};
use crate::i18n::tr;
use crate::md5::compute_icon_hash;
use crate::quick_preview::{
    classify_target, format_size, load_zip_image_bitmap, PreviewContent, PreviewJob, PreviewResult,
    PreviewTarget, QuickLookWorker,
};
use crate::suite_ipc::{
    is_suite_autostart_enabled, open_launcher_window, set_suite_autostart_enabled, SuiteConfig,
    VeilConfig, ACT_D2_RESTORE_BASELINE, ACT_D2_RESYNC, ACT_D2_SAVE_BASELINE, ACT_MODULE_QUIT,
    MSG_DESKTOP2_ACTION, MSG_DESKTOP2_RELOAD, MSG_SUITE_CONFIG_RELOAD, MSG_SUITE_QUIT_ALL,
    MSG_THEME_SYNC,
};
use crate::theme::{load_active_theme, SuiteTheme};
use crate::win_utils::{
    acquire_single_instance, apply_window_blur, cursor_pos, exe_dir, from_wide_nul,
    get_window_dpi_scale, is_clean_desktop_visible, is_ctrl_down, is_shift_down,
    public_desktop_dir, register_window_message, resolve_target_monitor, scale,
    send_to_recycle_bin, set_dpi_aware, shell_launch_item, shell_select_in_explorer,
    show_explorer_context_menu, spawn_dir_watcher, to_wide, toggle_classic_desktop_icons,
    user_desktop_dir, FrostedBackdrop,
};

const HOTKEY_ID: i32 = 9002;
const WA_INACTIVE: usize = 0;

// Timer IDs
const TIMER_ANIM: usize = 1;
const TIMER_TYPE_RESET: usize = 2;
const TIMER_TOAST: usize = 3;
const TIMER_BOOT_CHECK: usize = 4;
const TIMER_FSW_DEBOUNCE: usize = 5;
const TIMER_SENSOR_VIS: usize = 6;
const TIMER_SENSOR_DWELL: usize = 7;

// Custom App Messages
const WM_APP_FS_CHANGED: u32 = WM_APP + 10;
const WM_APP_WINEVENT: u32 = WM_APP + 11;
const WM_APP_COMMIT_POS: u32 = WM_APP + 12;
const WM_APP_PREVIEW_READY: u32 = WM_APP + 13;

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "PascalCase")]
struct SavedIconPos {
    key: String,
    phys_x: i32,
    phys_y: i32,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "PascalCase")]
struct CachedLayoutItem {
    key: String,
    display_name: String,
    parsing_path: String,
    phys_x: i32,
    phys_y: i32,
    icon_png_name: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "PascalCase")]
struct CachedLayoutFile {
    grid_origin_x: i32,
    grid_origin_y: i32,
    grid_step_x: i32,
    grid_step_y: i32,
    items: Vec<CachedLayoutItem>,
}

struct SpatialDesktopItem {
    key: String,
    display_name: String,
    parsing_path: String,
    phys_x: i32,
    phys_y: i32,
    icon_png_name: String,
    icon_bitmap: Option<Bitmap>,
    hit_rect: RectI,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MenuAction {
    OpenItem,
    OpenItemAdmin,
    TogglePinFavorite,
    RenameItem,
    DeleteItem,
    ShowInExplorer,
    NativeExplorerMenu,
    RestoreBaseline,
    SaveBaseline,
    ToggleSingleClick,
    ToggleTopEdge,
    ToggleStartup,
    CreateNewFolder,
    ResyncExplorer,
    ToggleClassicIcons,
    OpenLauncher,
    ExitApp,
}

#[derive(Clone)]
struct AetherMenuRow {
    kind: &'static str, // "header", "seg", "slider", "swatches", "sep", "action", "toggle"
    text: String,
    icon_glyph: &'static str,
    is_accent: bool,
    is_danger: bool,
    action: Option<MenuAction>,
    bounds: RectI,
}

impl AetherMenuRow {
    fn simple(kind: &'static str) -> Self {
        Self {
            kind,
            text: String::new(),
            icon_glyph: "",
            is_accent: false,
            is_danger: false,
            action: None,
            bounds: RectI::empty(),
        }
    }
}

struct MenuState {
    hwnd: HWND,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    menu_w: i32,
    menu_h: i32,
    shadow_pad: i32,
    rows: Vec<AetherMenuRow>,
    hover_row: i32,
    hover_sub: i32,
    dragging_slider: bool,
    tracking_mouse: bool,
    slider_track_rect: RectI,
    seg_left_rect: RectI,
    seg_right_rect: RectI,
    swatch_rects: [RectI; 3],
    bmp: Option<Bitmap>,
}

struct SensorState {
    hwnd: HWND,
    bounds: RectI,
    bmp_idle: Option<Bitmap>,
    bmp_hover: Option<Bitmap>,
    tracking_mouse: bool,
}

struct QuickLookState {
    item_idx: usize,
    current_path: PathBuf,
    history: Vec<(PathBuf, String)>,
    title: String,
    subtitle: String,
    content: PreviewContent,
    scroll: usize,
    hover_row: Option<usize>,
    hover_btn: i32,
    card_rect: RectI,
    back_btn_rect: RectI,
    open_btn_rect: RectI,
    close_btn_rect: RectI,
    pdf_prev_rect: RectI,
    pdf_next_rect: RectI,
    toggle_mode_rect: RectI,
    row_rects: Vec<(usize, RectI)>,
}

#[allow(dead_code)]
struct AppState {
    veil_hwnd: HWND,
    toggle_msg: u32,
    cfg_path: PathBuf,
    baseline_path: PathBuf,
    layout_cache_path: PathBuf,
    icon_cache_dir: PathBuf,

    cfg: VeilConfig,
    suite_cfg: SuiteConfig,
    theme: SuiteTheme,
    sensor: SensorState,
    menu: Option<MenuState>,
    context_item_idx: Option<usize>,

    grid_origin_x: i32,
    grid_origin_y: i32,
    grid_step_x: i32,
    grid_step_y: i32,
    grid_cols: i32,
    grid_rows: i32,

    mon_bounds: RectI,
    mon_work_x: i32,
    mon_work_y: i32,
    screen_w: i32,
    screen_h: i32,
    dpi: f32,

    is_open: bool,
    is_animating: bool,
    anim_opening: bool,
    menu_open: bool,
    anim_start: Instant,

    back_buffer: Option<Bitmap>,
    backdrop: FrostedBackdrop,
    items: Vec<SpatialDesktopItem>,
    hover_idx: Option<usize>,
    selected_idx: Option<usize>,
    selected_set: HashSet<usize>,

    // Lasso multi-selection
    lasso_down: bool,
    lasso_active: bool,
    lasso_start: PointI,
    lasso_cur: PointI,

    // Pinned favorites dock at top-center
    pin_hit_rects: Vec<(usize, RectI)>,
    pin_hover_idx: Option<usize>,

    // Inline F2 file rename
    rename_idx: Option<usize>,
    rename_buffer: String,

    drag_idx: Option<usize>,
    is_dragging: bool,
    drag_start_mouse: PointI,
    drag_orig_x: i32,
    drag_orig_y: i32,
    drag_cur_x: i32,
    drag_cur_y: i32,

    type_buffer: String,
    toast_text: String,
    quick_look: Option<QuickLookState>,
    ql_worker: QuickLookWorker,

    pending_commits: Vec<(String, i32, i32)>,
    hooks: Vec<HWINEVENTHOOK>,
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

// --- Explorer Shell COM Helpers ---

fn with_desktop_folder_view<F: FnOnce(&IFolderView)>(action: F) {
    unsafe {
        let Ok(sw): Result<IShellWindows, _> =
            CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)
        else {
            return;
        };
        let loc = VARIANT::from(0i32);
        let root = VARIANT::default();
        let mut hwnd_out: i32 = 0;
        let Ok(disp) = sw.FindWindowSW(
            &loc,
            &root,
            SWC_DESKTOP,
            &mut hwnd_out,
            SWFO_NEEDDISPATCH,
        ) else {
            return;
        };
        let Ok(sp): Result<IServiceProvider, _> = disp.cast() else {
            return;
        };
        let Ok(sb): Result<IShellBrowser, _> = sp.QueryService(&SID_STopLevelBrowser) else {
            return;
        };
        let Ok(sv) = sb.QueryActiveShellView() else {
            return;
        };
        if let Ok(fv) = sv.cast::<IFolderView>() {
            action(&fv);
        }
    }
}

fn sh_get_name(pidl: *const ITEMIDLIST, sigdn: windows::Win32::UI::Shell::SIGDN) -> String {
    unsafe {
        let Ok(pwstr): Result<PWSTR, _> = SHGetNameFromIDList(pidl, sigdn) else {
            return String::new();
        };
        if pwstr.is_null() {
            return String::new();
        }
        let mut len = 0usize;
        while *pwstr.0.add(len) != 0 {
            len += 1;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(pwstr.0, len));
        CoTaskMemFree(Some(pwstr.0 as *const c_void));
        s
    }
}

fn extract_from_image_list(icon_index: i32) -> Option<Bitmap> {
    unsafe {
        let img_list: IImageList = SHGetImageList(SHIL_EXTRALARGE as i32).ok()?;
        let hicon = img_list.GetIcon(icon_index, ILD_TRANSPARENT.0).ok()?;
        if hicon.is_invalid() {
            return None;
        }
        let bmp = Bitmap::from_hicon(hicon);
        crate::gdip::destroy_hicon(hicon);
        bmp
    }
}

fn extract_icon_bitmap_once(pidl: *const ITEMIDLIST, parse_path: &str) -> Option<Bitmap> {
    unsafe {
        if !parse_path.is_empty()
            && parse_path.to_lowercase().ends_with(".url")
            && std::path::Path::new(parse_path).exists()
        {
            if let Ok(text) = std::fs::read_to_string(parse_path) {
                for line in text.lines() {
                    if line.len() > 9 && line[..9].eq_ignore_ascii_case("IconFile=") {
                        let icon_file = line[9..].trim();
                        if std::path::Path::new(icon_file).exists() {
                            let mut info = SHFILEINFOW::default();
                            let w = to_wide(icon_file);
                            if SHGetFileInfoW(
                                PCWSTR(w.as_ptr()),
                                Default::default(),
                                Some(&mut info),
                                std::mem::size_of::<SHFILEINFOW>() as u32,
                                SHGFI_SYSICONINDEX,
                            ) != 0
                            {
                                if let Some(bmp) = extract_from_image_list(info.iIcon) {
                                    return Some(bmp);
                                }
                            }
                        }
                    }
                }
            }
        }

        let mut shfi = SHFILEINFOW::default();
        if SHGetFileInfoW(
            PCWSTR(pidl as *const u16),
            Default::default(),
            Some(&mut shfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_PIDL | SHGFI_SYSICONINDEX,
        ) != 0
        {
            if let Some(bmp) = extract_from_image_list(shfi.iIcon) {
                return Some(bmp);
            }
        }
    }
    None
}

fn render_sensor_bar(w: i32, h: i32, line_col: Color, line_w: i32) -> Option<Bitmap> {
    let bmp = Bitmap::new(w, h)?;
    let g = Graphics::from_bitmap(&bmp)?;
    g.clear_transparent_and_setup();
    let hit = SolidBrush::new(Color::argb(2, 0, 0, 0));
    g.fill_rect_i(&hit, RectI::new(0, 0, w, h));
    let bar = SolidBrush::new(line_col);
    g.fill_rect_i(&bar, RectI::new((w - line_w) / 2, 0, line_w, 3));
    Some(bmp)
}

impl AppState {
    fn s(&self, v: f32) -> i32 {
        scale(v, self.dpi)
    }

    fn load_config(&mut self) {
        if let Ok(raw) = std::fs::read_to_string(&self.cfg_path) {
            if let Ok(mut c) = serde_json::from_str::<VeilConfig>(&raw) {
                if c.backdrop_alpha <= 0 {
                    c.backdrop_alpha = 135;
                }
                c.backdrop_alpha = c.backdrop_alpha.clamp(2, 245);
                self.cfg = c;
                return;
            }
        }
        self.cfg = VeilConfig::default();
    }

    fn save_config(&self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.cfg) {
            let _ = std::fs::write(&self.cfg_path, json);
        }
    }

    fn show_toast(&mut self, msg: impl Into<String>) {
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
            self.backdrop.capture_monitor(self.mon_bounds);
        }
    }

    fn refresh_monitor_layout(&mut self) {
        let mon = resolve_target_monitor(self.suite_cfg.target_monitor);
        self.mon_bounds = mon.bounds;
        self.mon_work_x = mon.work_area.x;
        self.mon_work_y = mon.work_area.y;
        self.screen_w = mon.work_area.width;
        self.screen_h = mon.work_area.height;
        self.dpi = mon.dpi_scale;
        self.recalc_grid_bounds();
        self.update_all_hit_rects();

        let sensor_w = 560;
        let sensor_h = 10;
        self.sensor.bounds = RectI::new(
            mon.bounds.x + (mon.bounds.width - sensor_w) / 2,
            mon.bounds.y,
            sensor_w,
            sensor_h,
        );
        if !self.sensor.hwnd.0.is_null() {
            if let Some(ref b) = self.sensor.bmp_idle {
                set_layered_bitmap(self.sensor.hwnd, b, self.sensor.bounds.x, self.sensor.bounds.y);
            }
        }
    }

    fn is_item_pinned(&self, idx: usize) -> bool {
        let Some(it) = self.items.get(idx) else {
            return false;
        };
        let kl = it.key.to_lowercase();
        self.cfg
            .pinned_keys
            .iter()
            .any(|k| k.to_lowercase() == kl)
    }

    fn toggle_pin_item(&mut self, idx: usize) {
        let Some(it) = self.items.get(idx) else {
            return;
        };
        let key = it.key.clone();
        let kl = key.to_lowercase();
        if let Some(pos) = self
            .cfg
            .pinned_keys
            .iter()
            .position(|k| k.to_lowercase() == kl)
        {
            self.cfg.pinned_keys.remove(pos);
            self.save_config();
            self.show_toast("Прибрано з Обраних");
        } else {
            self.cfg.pinned_keys.push(key);
            self.save_config();
            self.show_toast("★ Закріплено в Обраних");
        }
    }

    fn start_rename_selected(&mut self) {
        let Some(idx) = self.selected_idx else {
            return;
        };
        let Some(it) = self.items.get(idx) else {
            return;
        };
        if it.parsing_path.is_empty() || it.parsing_path.starts_with("::") {
            self.show_toast("Системний ярлик не можна перейменувати");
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
        let new_name_raw = self.rename_buffer.trim().to_string();
        self.rename_buffer.clear();
        if new_name_raw.is_empty() {
            self.redraw_layered_surface(0);
            return;
        }
        let Some(it) = self.items.get(idx) else {
            self.redraw_layered_surface(0);
            return;
        };
        let src = PathBuf::from(&it.parsing_path);
        let Some(parent) = src.parent() else {
            self.redraw_layered_surface(0);
            return;
        };
        // Preserve original extension if user didn't explicitly supply one
        let final_name = if let Some(ext) = src.extension().and_then(|e| e.to_str()) {
            let dot_ext = format!(".{}", ext);
            if new_name_raw.to_lowercase().ends_with(&dot_ext.to_lowercase()) {
                new_name_raw
            } else {
                format!("{}{}", new_name_raw, dot_ext)
            }
        } else {
            new_name_raw
        };
        let dst = parent.join(&final_name);
        if dst != src {
            match std::fs::rename(&src, &dst) {
                Ok(()) => {
                    self.sync_with_explorer_and_save_cache();
                    self.show_toast(format!("Перейменовано: {}", final_name));
                }
                Err(_) => {
                    self.show_toast("Помилка перейменування файлу");
                }
            }
        } else {
            self.redraw_layered_surface(0);
        }
    }

    fn delete_selected_to_recycle_bin(&mut self) {
        let mut indices: Vec<usize> = if !self.selected_set.is_empty() {
            self.selected_set.iter().copied().collect()
        } else if let Some(sel) = self.selected_idx {
            vec![sel]
        } else {
            return;
        };
        indices.sort_unstable();
        let paths: Vec<String> = indices
            .iter()
            .filter_map(|&i| self.items.get(i))
            .map(|it| it.parsing_path.clone())
            .filter(|p| !p.is_empty() && !p.starts_with("::"))
            .collect();
        if paths.is_empty() {
            return;
        }
        let cnt = paths.len();
        if send_to_recycle_bin(&paths) {
            self.selected_set.clear();
            self.selected_idx = None;
            self.sync_with_explorer_and_save_cache();
            self.show_toast(if cnt == 1 {
                "Переміщено в Кошик".to_string()
            } else {
                format!("Переміщено в Кошик: {} об'єктів", cnt)
            });
        }
    }

    fn lasso_rect(&self) -> RectI {
        let x0 = self.lasso_start.x.min(self.lasso_cur.x);
        let y0 = self.lasso_start.y.min(self.lasso_cur.y);
        let x1 = self.lasso_start.x.max(self.lasso_cur.x);
        let y1 = self.lasso_start.y.max(self.lasso_cur.y);
        RectI::new(x0, y0, (x1 - x0).max(1), (y1 - y0).max(1))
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
        if candidates.is_empty() {
            return;
        }
        let Some(cur) = self.selected_idx.filter(|c| candidates.contains(c)) else {
            let first = candidates[0];
            self.selected_idx = Some(first);
            self.selected_set.clear();
            self.selected_set.insert(first);
            self.redraw_layered_surface(0);
            return;
        };
        let cx = self.items[cur].hit_rect.x + self.items[cur].hit_rect.width / 2;
        let cy = self.items[cur].hit_rect.y + self.items[cur].hit_rect.height / 2;

        let mut best: Option<(usize, i64)> = None;
        for &idx in &candidates {
            if idx == cur {
                continue;
            }
            let ix = self.items[idx].hit_rect.x + self.items[idx].hit_rect.width / 2;
            let iy = self.items[idx].hit_rect.y + self.items[idx].hit_rect.height / 2;
            let dx = ix - cx;
            let dy = iy - cy;
            let primary = dx * dir_x + dy * dir_y;
            if primary <= 12 {
                continue;
            }
            let cross = if dir_x != 0 { dy.abs() } else { dx.abs() };
            let score = (primary as i64) + (cross as i64) * 3;
            if best.map_or(true, |(_, bs)| score < bs) {
                best = Some((idx, score));
            }
        }
        if let Some((next_idx, _)) = best {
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

    fn move_selected_group(&mut self, dx: i32, dy: i32) {
        let indices: Vec<usize> = self.selected_set.iter().copied().collect();
        let mut changed = Vec::new();
        for idx in indices {
            if let Some(it) = self.items.get_mut(idx) {
                let hw = it.hit_rect.width;
                let hh = it.hit_rect.height;
                let nx = (it.phys_x + dx).clamp(0, (self.screen_w - hw).max(0));
                let ny = (it.phys_y + dy).clamp(0, (self.screen_h - hh).max(0));
                it.phys_x = nx;
                it.phys_y = ny;
                it.hit_rect = RectI::new(nx, ny, hw, hh);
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
        self.grid_cols = ((self.screen_w - self.grid_origin_x + (self.grid_step_x / 2))
            / self.grid_step_x.max(1))
        .max(1);
        self.grid_rows =
            ((self.screen_h - self.grid_origin_y + 40) / self.grid_step_y.max(1)).max(1);
    }

    fn compute_hit_rect(&self, phys_x: i32, phys_y: i32) -> RectI {
        let tile_w = self.s(76.0);
        let tile_h = self.s(84.0);
        let cx = phys_x.clamp(0, (self.screen_w - tile_w - 4).max(0));
        let cy = phys_y.clamp(0, (self.screen_h - tile_h - 4).max(0));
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
        if cache.grid_step_x >= 80 {
            self.grid_step_x = cache.grid_step_x;
        }
        if cache.grid_step_y >= 80 {
            self.grid_step_y = cache.grid_step_y;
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
            let _ = std::fs::write(&self.layout_cache_path, json);
        }
    }

    fn sync_with_explorer_and_save_cache(&mut self) {
        let mut prev_icons: HashMap<String, Bitmap> = HashMap::new();
        for mut old in self.items.drain(..) {
            if let Some(bmp) = old.icon_bitmap.take() {
                prev_icons.entry(old.key.to_lowercase()).or_insert(bmp);
            }
        }
        self.hover_idx = None;
        self.selected_idx = None;
        self.drag_idx = None;

        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let icon_cache_dir = self.icon_cache_dir.clone();
        let mut new_items: Vec<SpatialDesktopItem> = Vec::new();
        let mut step_x = self.grid_step_x;
        let mut step_y = self.grid_step_y;

        with_desktop_folder_view(|fv| unsafe {
            let mut sp = POINT::default();
            if fv.GetSpacing(&mut sp).is_ok() && sp.x >= 80 && sp.y >= 80 {
                step_x = sp.x;
                step_y = sp.y;
            }
            let Ok(count) = fv.ItemCount(SVGIO_ALLVIEW) else {
                return;
            };
            if count <= 0 {
                return;
            }

            for i in 0..count {
                let Ok(pidl) = fv.Item(i) else {
                    continue;
                };
                if pidl.is_null() {
                    continue;
                }
                let pt = fv.GetItemPosition(pidl).unwrap_or_default();
                if pt.x >= 0 && pt.x < min_x {
                    min_x = pt.x;
                }
                if pt.y >= 0 && pt.y < min_y {
                    min_y = pt.y;
                }

                let mut disp_name = sh_get_name(pidl, SIGDN_NORMALDISPLAY);
                let parse_path = sh_get_name(pidl, SIGDN_DESKTOPABSOLUTEPARSING);
                if disp_name.is_empty() {
                    disp_name = std::path::Path::new(&parse_path)
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default();
                }

                let key = if !parse_path.is_empty() {
                    parse_path.clone()
                } else {
                    format!("virtual:{}", disp_name)
                };
                let key_lower = key.to_lowercase();
                let png_name = compute_icon_hash(&key);
                let png_path = icon_cache_dir.join(&png_name);

                let mut icon_bmp = prev_icons.remove(&key_lower);
                if icon_bmp.is_none() && png_path.exists() {
                    icon_bmp = Bitmap::from_file(&png_path);
                }
                if icon_bmp.is_none() {
                    icon_bmp = extract_icon_bitmap_once(pidl, &parse_path);
                    if let Some(ref b) = icon_bmp {
                        let _ = b.save_png(&png_path);
                    }
                }

                new_items.push(SpatialDesktopItem {
                    key,
                    display_name: disp_name,
                    parsing_path: parse_path,
                    phys_x: pt.x,
                    phys_y: pt.y,
                    icon_png_name: png_name,
                    icon_bitmap: icon_bmp,
                    hit_rect: RectI::empty(),
                });

                CoTaskMemFree(Some(pidl as *const c_void));
            }
        });

        self.grid_step_x = step_x;
        self.grid_step_y = step_y;
        self.items = new_items;
        if min_x < 300 {
            self.grid_origin_x = min_x;
        }
        if min_y < 300 {
            self.grid_origin_y = min_y;
        }
        self.recalc_grid_bounds();
        self.update_all_hit_rects();
        self.save_local_disk_cache();
    }

    fn check_if_desktop_count_changed_quietly(&mut self) {
        let mut explorer_count: i32 = -1;
        with_desktop_folder_view(|fv| unsafe {
            if let Ok(c) = fv.ItemCount(SVGIO_ALLVIEW) {
                explorer_count = c;
            }
        });
        if explorer_count >= 0 && (explorer_count as usize) != self.items.len() {
            self.sync_with_explorer_and_save_cache();
            self.append_new_items_to_baseline();
        }
    }

    fn save_current_as_baseline(&self) {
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
            let _ = std::fs::write(&self.baseline_path, json);
        }
    }

    fn append_new_items_to_baseline(&self) {
        if !self.baseline_path.exists() {
            self.save_current_as_baseline();
            return;
        }
        let mut snap: Vec<SavedIconPos> = std::fs::read_to_string(&self.baseline_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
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
                let _ = std::fs::write(&self.baseline_path, json);
            }
        }
    }

    fn restore_baseline_positions(&mut self) {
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
        with_desktop_folder_view(|fv| unsafe {
            let mut pidls: Vec<*const ITEMIDLIST> = Vec::new();
            let mut pts: Vec<POINT> = Vec::new();
            for (path, px, py) in &batch {
                if path.is_empty() {
                    continue;
                }
                let pw = to_wide(path);
                let mut pidl: *mut ITEMIDLIST = null_mut();
                if SHParseDisplayName(PCWSTR(pw.as_ptr()), None, &mut pidl, 0, None).is_ok()
                    && !pidl.is_null()
                {
                    pidls.push(pidl as *const ITEMIDLIST);
                    pts.push(POINT { x: *px, y: *py });
                }
            }
            if !pidls.is_empty() {
                let _ = fv.SelectAndPositionItems(
                    pidls.len() as u32,
                    pidls.as_ptr(),
                    Some(pts.as_ptr()),
                    SVSI_POSITIONITEM.0 as u32,
                );
            }
            for p in pidls {
                CoTaskMemFree(Some(p as *const c_void));
            }
        });
    }

    // --- Grid Math & Auto-Shift ---

    fn phys_to_grid_col(&self, x: i32) -> i32 {
        let c = (((x - self.grid_origin_x) as f64) / (self.grid_step_x.max(1) as f64)).round() as i32;
        c.clamp(0, (self.grid_cols - 1).max(0))
    }

    fn phys_to_grid_row(&self, y: i32) -> i32 {
        let r = (((y - self.grid_origin_y) as f64) / (self.grid_step_y.max(1) as f64)).round() as i32;
        r.clamp(0, (self.grid_rows - 1).max(0))
    }

    fn grid_col_to_phys_x(&self, c: i32) -> i32 {
        self.grid_origin_x + c * self.grid_step_x
    }

    fn grid_row_to_phys_y(&self, r: i32) -> i32 {
        self.grid_origin_y + r * self.grid_step_y
    }

    fn find_nearest_free_slot(cells: &[Option<usize>], start: usize) -> Option<usize> {
        let len = cells.len();
        for d in 1..len {
            if start + d < len && cells[start + d].is_none() {
                return Some(start + d);
            }
            if start >= d && cells[start - d].is_none() {
                return Some(start - d);
            }
        }
        None
    }

    fn place_on_grid_with_auto_shift(&mut self, moved_idx: usize, drop_x: i32, drop_y: i32) {
        let orig_col = self.phys_to_grid_col(self.items[moved_idx].phys_x);
        let orig_row = self.phys_to_grid_row(self.items[moved_idx].phys_y);
        let target_col = self.phys_to_grid_col(drop_x);
        let target_row = self.phys_to_grid_row(drop_y);

        let rows = self.grid_rows.max(1) as usize;
        let total = (self.grid_cols.max(1) as usize) * rows;
        let mut cells: Vec<Option<usize>> = vec![None; total];

        for i in 0..self.items.len() {
            if i == moved_idx {
                continue;
            }
            let idx = (self.phys_to_grid_col(self.items[i].phys_x) as usize) * rows
                + (self.phys_to_grid_row(self.items[i].phys_y) as usize);
            if idx < total {
                if cells[idx].is_none() {
                    cells[idx] = Some(i);
                } else if let Some(free) = Self::find_nearest_free_slot(&cells, idx) {
                    cells[free] = Some(i);
                }
            }
        }

        let target_idx = ((target_col as usize) * rows + (target_row as usize)).min(total - 1);
        let orig_idx = ((orig_col as usize) * rows + (orig_row as usize)).min(total - 1);

        if cells[target_idx].is_none() {
            cells[target_idx] = Some(moved_idx);
        } else if target_col == orig_col && cells[orig_idx].is_none() && orig_row != target_row {
            let tc = target_col as usize;
            let tr = target_row as usize;
            let orow = orig_row as usize;
            if tr < orow {
                let mut gap_r = orow;
                for r in (tr + 1)..=orow {
                    if cells[tc * rows + r].is_none() {
                        gap_r = r;
                        break;
                    }
                }
                for r in ((tr + 1)..=gap_r).rev() {
                    cells[tc * rows + r] = cells[tc * rows + (r - 1)];
                }
            } else {
                let mut gap_r = orow;
                for r in (orow..tr).rev() {
                    if cells[tc * rows + r].is_none() {
                        gap_r = r;
                        break;
                    }
                }
                for r in gap_r..tr {
                    cells[tc * rows + r] = cells[tc * rows + (r + 1)];
                }
            }
            cells[target_idx] = Some(moved_idx);
        } else if let Some(free_fwd) = ((target_idx + 1)..total).find(|&idx| cells[idx].is_none()) {
            for idx in ((target_idx + 1)..=free_fwd).rev() {
                cells[idx] = cells[idx - 1];
            }
            cells[target_idx] = Some(moved_idx);
        } else if let Some(free_bwd) = (0..target_idx).rev().find(|&idx| cells[idx].is_none()) {
            for idx in free_bwd..target_idx {
                cells[idx] = cells[idx + 1];
            }
            cells[target_idx] = Some(moved_idx);
        }

        let mut changed = Vec::new();
        for (idx, slot) in cells.iter().enumerate() {
            let Some(item_idx) = *slot else {
                continue;
            };
            let nx = self.grid_col_to_phys_x((idx / rows) as i32);
            let ny = self.grid_row_to_phys_y((idx % rows) as i32);
            if item_idx == moved_idx
                || self.items[item_idx].phys_x != nx
                || self.items[item_idx].phys_y != ny
            {
                self.items[item_idx].phys_x = nx;
                self.items[item_idx].phys_y = ny;
                self.items[item_idx].hit_rect = self.compute_hit_rect(nx, ny);
                changed.push((self.items[item_idx].parsing_path.clone(), nx, ny));
            }
        }

        self.redraw_layered_surface(0);
        self.save_local_disk_cache();
        if !changed.is_empty() {
            self.queue_commit_positions(changed);
        }
    }

    fn align_all_to_grid_now(&mut self) {
        let rows = self.grid_rows.max(1) as usize;
        let total = (self.grid_cols.max(1) as usize) * rows;
        let mut cells: Vec<Option<usize>> = vec![None; total];
        let mut changed = Vec::new();

        for i in 0..self.items.len() {
            let mut idx = ((self.phys_to_grid_col(self.items[i].phys_x) as usize) * rows
                + (self.phys_to_grid_row(self.items[i].phys_y) as usize))
                .min(total - 1);
            if cells[idx].is_some() {
                let Some(free) = Self::find_nearest_free_slot(&cells, idx) else {
                    continue;
                };
                idx = free;
            }
            cells[idx] = Some(i);
            let nx = self.grid_col_to_phys_x((idx / rows) as i32);
            let ny = self.grid_row_to_phys_y((idx % rows) as i32);
            if self.items[i].phys_x != nx || self.items[i].phys_y != ny {
                self.items[i].phys_x = nx;
                self.items[i].phys_y = ny;
                self.items[i].hit_rect = self.compute_hit_rect(nx, ny);
                changed.push((self.items[i].parsing_path.clone(), nx, ny));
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

    // --- Top Sensor Visibility ---

    fn update_sensor_visibility_now(&self) {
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

    fn redraw_layered_surface(&mut self, current_top_y: i32) {
        if self.veil_hwnd.0.is_null() {
            return;
        }
        let need_new = match &self.back_buffer {
            Some(b) => b.width() != self.screen_w || b.height() != self.screen_h,
            None => true,
        };
        if need_new {
            self.back_buffer = Bitmap::new(self.screen_w, self.screen_h);
        }
        let Some(bmp) = self.back_buffer.take() else {
            return;
        };
        let Some(g) = Graphics::from_bitmap(&bmp) else {
            self.back_buffer = Some(bmp);
            return;
        };
        g.clear_transparent_and_setup();

        // 0. World-locked Frosted Glass backdrop blur when enabled
        if self.suite_cfg.acrylic_blur_enabled {
            let screen_rect = RectI::new(
                self.mon_work_x,
                self.mon_work_y + current_top_y,
                self.screen_w,
                self.screen_h,
            );
            let _ = self.backdrop.draw_aligned(
                &g,
                RectI::new(0, 0, self.screen_w, self.screen_h),
                screen_rect,
                self.suite_cfg.acrylic_blur_opacity,
            );
        }

        // 1. Translucent smoked-glass gradient backdrop (synchronized with active SuiteTheme)
        let a_top = self.cfg.backdrop_alpha.clamp(2, 245) as u8;
        let a_bot = (((a_top as f64) * 1.14).round() as i32).clamp(2, 252) as u8;
        let th = self.theme.clone();
        let (c_top, c_bot) = match self.cfg.glass_tint_index {
            2 => (
                Color::argb(a_top, 22, 13, 26),
                Color::argb(a_bot, 11, 8, 17),
            ),
            3 => (Color::argb(a_top, 6, 17, 32), Color::argb(a_bot, 5, 10, 21)),
            _ => (
                SuiteTheme::with_alpha(th.bg_top, a_top),
                SuiteTheme::with_alpha(th.bg_bot, a_bot),
            ),
        };
        let bg = LinearGradientBrush::new_i(
            PointI::new(0, 0),
            PointI::new(0, self.screen_h),
            c_top,
            c_bot,
        );
        g.fill_rect_i(&bg, RectI::new(0, 0, self.screen_w, self.screen_h));

        // 2. Grid ghost preview when dragging in Grid Mode
        if self.is_dragging && self.drag_idx.is_some() && self.cfg.grid_snap_mode {
            let gc = self.phys_to_grid_col(self.drag_cur_x);
            let gr = self.phys_to_grid_row(self.drag_cur_y);
            let gx = self
                .grid_col_to_phys_x(gc)
                .min(self.screen_w - self.s(78.0));
            let gy = self
                .grid_row_to_phys_y(gr)
                .min(self.screen_h - self.s(84.0));
            let ghost_rect = RectI::new(gx, gy, self.s(72.0), self.s(78.0));
            if let Some(gp) = GraphicsPath::round_rect(ghost_rect, self.s(8.0)) {
                let gb = SolidBrush::new(Color::argb(22, 255, 255, 255));
                let gpen = Pen::new(Color::argb(55, 255, 255, 255), 1.5);
                g.fill_path(&gb, &gp);
                g.draw_path(&gpen, &gp);
            }
        }

        // 3. Draw all Desktop Icons & Clean Unboxed White Labels
        let icon_px = self.s(44.0);
        let font = Font::new("Segoe UI", 8.75);
        let sf = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_NEAR, false, true);
        let white_brush = SolidBrush::new(Color::WHITE);
        let shadow_brush = SolidBrush::new(Color::argb(220, 0, 0, 0));
        let dim_white = SolidBrush::new(Color::argb(48, 255, 255, 255));
        let hover_brush = SolidBrush::new(Color::argb(24, 255, 255, 255));
        let match_brush = SolidBrush::new(Color::argb(46, 255, 255, 255));

        let filtering = !self.type_buffer.is_empty();
        let query_lower = self.type_buffer.to_lowercase();
        let group_drag = self.is_dragging
            && self
                .drag_idx
                .map_or(false, |d| self.selected_set.len() > 1 && self.selected_set.contains(&d));
        let group_dx = self.drag_cur_x - self.drag_orig_x;
        let group_dy = self.drag_cur_y - self.drag_orig_y;

        for (idx, it) in self.items.iter().enumerate() {
            if self.is_dragging
                && (self.drag_idx == Some(idx) || (group_drag && self.selected_set.contains(&idx)))
            {
                continue;
            }
            let dim = filtering && !it.display_name.to_lowercase().contains(&query_lower);
            let is_sel = self.selected_set.contains(&idx)
                || self.selected_idx == Some(idx)
                || self.rename_idx == Some(idx);
            let is_hov = !self.is_dragging && !self.lasso_active && self.hover_idx == Some(idx);

            Self::draw_single_item(
                &g,
                self.dpi,
                it,
                it.hit_rect,
                icon_px,
                &font,
                &sf,
                &white_brush,
                &shadow_brush,
                &dim_white,
                &hover_brush,
                &match_brush,
                dim,
                is_sel,
                is_hov,
            );
        }

        if self.is_dragging {
            if group_drag {
                for &idx in &self.selected_set {
                    if let Some(it) = self.items.get(idx) {
                        let drag_rect = RectI::new(
                            (it.hit_rect.x + group_dx).clamp(0, self.screen_w - it.hit_rect.width),
                            (it.hit_rect.y + group_dy).clamp(0, self.screen_h - it.hit_rect.height),
                            it.hit_rect.width,
                            it.hit_rect.height,
                        );
                        Self::draw_single_item(
                            &g,
                            self.dpi,
                            it,
                            drag_rect,
                            icon_px,
                            &font,
                            &sf,
                            &white_brush,
                            &shadow_brush,
                            &dim_white,
                            &hover_brush,
                            &match_brush,
                            false,
                            true,
                            false,
                        );
                    }
                }
            } else if let Some(d_idx) = self.drag_idx {
                if let Some(it) = self.items.get(d_idx) {
                    let drag_rect = RectI::new(
                        self.drag_cur_x,
                        self.drag_cur_y,
                        it.hit_rect.width,
                        it.hit_rect.height,
                    );
                    Self::draw_single_item(
                        &g,
                        self.dpi,
                        it,
                        drag_rect,
                        icon_px,
                        &font,
                        &sf,
                        &white_brush,
                        &shadow_brush,
                        &dim_white,
                        &hover_brush,
                        &match_brush,
                        false,
                        false,
                        false,
                    );
                }
            }
        }

        // 3b. Lasso selection translucent rectangle
        if self.lasso_active {
            let lr = self.lasso_rect();
            if let Some(lp) = GraphicsPath::round_rect(lr, self.s(6.0)) {
                let lb = SolidBrush::new(SuiteTheme::with_alpha(th.accent1, 46));
                let lpen = Pen::new(SuiteTheme::with_alpha(th.accent2, 195), 1.4);
                g.fill_path(&lb, &lp);
                g.draw_path(&lpen, &lp);
            }
        }

        // 3c. Pinned Favorites Glass Dock at top-center
        self.pin_hit_rects.clear();
        let mut pinned_indices: Vec<usize> = Vec::new();
        for pk in &self.cfg.pinned_keys {
            let pkl = pk.to_lowercase();
            if let Some(idx) = self.items.iter().position(|it| it.key.to_lowercase() == pkl) {
                pinned_indices.push(idx);
            }
        }
        let has_dock = !pinned_indices.is_empty();
        if has_dock {
            let tile_sz = self.s(40.0);
            let tile_gap = self.s(6.0);
            let pad_x = self.s(14.0);
            let dock_w = pad_x * 2
                + self.s(22.0)
                + (pinned_indices.len() as i32) * tile_sz
                + ((pinned_indices.len() as i32 - 1).max(0)) * tile_gap;
            let dock_h = self.s(50.0);
            let dock_r = RectI::new((self.screen_w - dock_w) / 2, self.s(12.0), dock_w, dock_h);

            if let Some(dp) = GraphicsPath::round_rect(dock_r, dock_h / 2) {
                let db = LinearGradientBrush::new_i(
                    PointI::new(dock_r.x, dock_r.y),
                    PointI::new(dock_r.x, dock_r.bottom()),
                    SuiteTheme::with_alpha(th.bg_top, 212),
                    SuiteTheme::with_alpha(th.bg_bot, 228),
                );
                let dpen = Pen::new(SuiteTheme::with_alpha(th.rim_top, 135), 1.2);
                g.fill_path(&db, &dp);
                g.draw_path(&dpen, &dp);
            }

            let star_f = Font::new("Segoe UI Symbol", 10.0);
            let star_b = SolidBrush::new(th.accent1);
            let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);
            g.draw_string(
                "★",
                &star_f,
                &star_b,
                RectF::new(
                    (dock_r.x + self.s(10.0)) as f32,
                    dock_r.y as f32,
                    self.s(18.0) as f32,
                    dock_h as f32,
                ),
                &sf_c,
            );

            let mut tx = dock_r.x + pad_x + self.s(20.0);
            let ty = dock_r.y + (dock_h - tile_sz) / 2;
            let p_ico = self.s(28.0);
            for idx in pinned_indices {
                let tr = RectI::new(tx, ty, tile_sz, tile_sz);
                self.pin_hit_rects.push((idx, tr));
                if self.pin_hover_idx == Some(idx) {
                    if let Some(hp) = GraphicsPath::round_rect(tr, self.s(10.0)) {
                        let hb = SolidBrush::new(SuiteTheme::with_alpha(th.accent1, 56));
                        g.fill_path(&hb, &hp);
                    }
                }
                if let Some(ref bmp) = self.items[idx].icon_bitmap {
                    let ir = RectI::new(
                        tr.x + (tile_sz - p_ico) / 2,
                        tr.y + (tile_sz - p_ico) / 2,
                        p_ico,
                        p_ico,
                    );
                    g.draw_image_rect(bmp, ir);
                }
                tx += tile_sz + tile_gap;
            }
        }

        // 4. Inline Rename, Type-to-find, or HUD toast pill at top-center
        let rename_badge = self
            .rename_idx
            .map(|_| format!("✎ Перейменування: {}│", self.rename_buffer));
        let hud_badge = if let Some(ref rb) = rename_badge {
            rb.as_str()
        } else if filtering {
            self.type_buffer.as_str()
        } else if let Some(pidx) = self.pin_hover_idx {
            self.items
                .get(pidx)
                .map(|i| i.display_name.as_str())
                .unwrap_or("")
        } else {
            self.toast_text.as_str()
        };
        if !hud_badge.is_empty() {
            let (tw, th) = g.measure_string(hud_badge, &font, 1600.0, &sf);
            let pw = (tw as i32) + self.s(32.0);
            let ph = (th as i32) + self.s(12.0);
            let pill_y = if has_dock { self.s(70.0) } else { self.s(20.0) };
            let pill_r = RectI::new((self.screen_w - pw) / 2, pill_y, pw, ph);
            if let Some(pp) = GraphicsPath::round_rect(pill_r, ph / 2) {
                let pb = SolidBrush::new(SuiteTheme::with_alpha(self.theme.bg_top, 232));
                let ppen = Pen::new(SuiteTheme::with_alpha(self.theme.accent1, 175), 1.5);
                g.fill_path(&pb, &pp);
                g.draw_path(&ppen, &pp);
            }
            g.draw_string(
                hud_badge,
                &font,
                &white_brush,
                RectF::new(
                    pill_r.x as f32,
                    (pill_r.y + self.s(5.0)) as f32,
                    pill_r.width as f32,
                    pill_r.height as f32,
                ),
                &sf,
            );
        }

        // 5. Quick Look floating Liquid Glass modal preview (`Space`)
        if let Some(mut ql) = self.quick_look.take() {
            let is_meta = matches!(ql.content, PreviewContent::Meta { .. });
            let mw = if is_meta {
                self.s(620.0).min(self.screen_w - self.s(80.0))
            } else {
                self.s(780.0).min(self.screen_w - self.s(80.0))
            };
            let mh = if is_meta {
                self.s(370.0).min(self.screen_h - self.s(110.0))
            } else {
                self.s(560.0).min(self.screen_h - self.s(100.0))
            };
            let mx = (self.screen_w - mw) / 2;
            let my = (self.screen_h - mh) / 2;
            let card = RectI::new(mx, my, mw, mh);
            ql.card_rect = card;
            ql.back_btn_rect = RectI::empty();
            ql.open_btn_rect = RectI::empty();
            ql.close_btn_rect = RectI::empty();
            ql.pdf_prev_rect = RectI::empty();
            ql.pdf_next_rect = RectI::empty();
            ql.toggle_mode_rect = RectI::empty();
            ql.row_rects.clear();

            let rad = self.s(18.0);
            for i in (1..=4).rev() {
                let sp = self.s(i as f32 * 3.0);
                let sr = RectI::new(
                    card.x - sp / 2,
                    card.y + self.s(i as f32 * 1.5),
                    card.width + sp,
                    card.height + sp / 2,
                );
                if let Some(p) = GraphicsPath::round_rect(sr, rad + sp / 2) {
                    let sb = SolidBrush::new(Color::argb(34, 2, 3, 10));
                    g.fill_path(&sb, &p);
                }
            }
            if let Some(cp) = GraphicsPath::round_rect(card, rad) {
                let bg = LinearGradientBrush::new_i(
                    PointI::new(card.x, card.y),
                    PointI::new(card.right(), card.bottom()),
                    SuiteTheme::with_alpha(th.bg_top, 242),
                    SuiteTheme::with_alpha(th.bg_bot, 248),
                );
                g.fill_path(&bg, &cp);
                let rim = Pen::new(SuiteTheme::with_alpha(th.rim_top, 160), 1.3);
                g.draw_path(&rim, &cp);
            }

            let hdr_h = self.s(48.0);
            let sep = Pen::new(Color::argb(38, 255, 255, 255), 1.0);
            g.draw_line(
                &sep,
                (card.x + self.s(16.0)) as f32,
                (card.y + hdr_h) as f32,
                (card.right() - self.s(16.0)) as f32,
                (card.y + hdr_h) as f32,
            );
            let f_hdr = Font::new("Segoe UI Semibold", 10.2);
            let f_sub = Font::new("Segoe UI", 7.8);
            let f_btn = Font::new("Segoe UI Symbol", 9.6);
            let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);
            let sf_r_align = StringFormat::new(STRING_ALIGN_FAR, STRING_ALIGN_CENTER, true, true);
            let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);
            let sub_b = SolidBrush::new(Color::argb(178, 195, 208, 235));
            let btn_bg_idle = SolidBrush::new(SuiteTheme::with_alpha(th.sub_top, 32));
            let btn_bg_hov = SolidBrush::new(SuiteTheme::with_alpha(th.accent1, 72));
            let btn_pen = Pen::new(SuiteTheme::with_alpha(th.sub_rim, 72), 1.0);

            let mut title_x = card.x + self.s(18.0);
            if !ql.history.is_empty() {
                let br = RectI::new(
                    card.x + self.s(14.0),
                    card.y + self.s(10.0),
                    self.s(28.0),
                    self.s(28.0),
                );
                ql.back_btn_rect = br;
                if let Some(bp) = GraphicsPath::round_rect(br, self.s(8.0)) {
                    g.fill_path(
                        if ql.hover_btn == 1 { &btn_bg_hov } else { &btn_bg_idle },
                        &bp,
                    );
                    g.draw_path(&btn_pen, &bp);
                }
                g.draw_string("←", &f_btn, &white_brush, RectF::from_rect(br), &sf_c);
                title_x = br.right() + self.s(10.0);
            }

            let close_r = RectI::new(
                card.right() - self.s(42.0),
                card.y + self.s(10.0),
                self.s(28.0),
                self.s(28.0),
            );
            ql.close_btn_rect = close_r;
            if let Some(bp) = GraphicsPath::round_rect(close_r, self.s(8.0)) {
                g.fill_path(
                    if ql.hover_btn == 3 { &btn_bg_hov } else { &btn_bg_idle },
                    &bp,
                );
                g.draw_path(&btn_pen, &bp);
            }
            g.draw_string("✕", &f_btn, &white_brush, RectF::from_rect(close_r), &sf_c);

            let open_r = RectI::new(
                close_r.x - self.s(34.0),
                card.y + self.s(10.0),
                self.s(28.0),
                self.s(28.0),
            );
            ql.open_btn_rect = open_r;
            if let Some(bp) = GraphicsPath::round_rect(open_r, self.s(8.0)) {
                g.fill_path(
                    if ql.hover_btn == 2 { &btn_bg_hov } else { &btn_bg_idle },
                    &bp,
                );
                g.draw_path(&btn_pen, &bp);
            }
            g.draw_string("↗", &f_btn, &white_brush, RectF::from_rect(open_r), &sf_c);

            let title_w = (open_r.x - title_x - self.s(12.0)).max(80);
            g.draw_string(
                &ql.title,
                &f_hdr,
                &white_brush,
                RectF::new(
                    title_x as f32,
                    (card.y + self.s(6.0)) as f32,
                    title_w as f32,
                    self.s(20.0) as f32,
                ),
                &sf_l,
            );
            g.draw_string(
                &ql.subtitle,
                &f_sub,
                &sub_b,
                RectF::new(
                    title_x as f32,
                    (card.y + self.s(26.0)) as f32,
                    title_w as f32,
                    self.s(16.0) as f32,
                ),
                &sf_l,
            );

            let lang = self.suite_cfg.lang();
            let body = RectI::new(
                card.x + self.s(18.0),
                card.y + hdr_h + self.s(10.0),
                card.width - self.s(36.0),
                card.height - hdr_h - self.s(22.0),
            );

            match &ql.content {
                PreviewContent::Loading { label } => {
                    let pill_w = self.s(260.0).min(body.width - self.s(24.0));
                    let pill_h = self.s(46.0);
                    let pr = RectI::new(
                        body.x + (body.width - pill_w) / 2,
                        body.y + (body.height - pill_h) / 2,
                        pill_w,
                        pill_h,
                    );
                    if let Some(pp) = GraphicsPath::round_rect(pr, self.s(14.0)) {
                        let pb = SolidBrush::new(Color::argb(38, 255, 255, 255));
                        let pen = Pen::new(SuiteTheme::with_alpha(self.theme.accent1, 140), 1.1);
                        g.fill_path(&pb, &pp);
                        g.draw_path(&pen, &pp);
                    }
                    g.draw_string(label, &f_sub, &white_brush, RectF::from_rect(pr), &sf_c);
                }
                PreviewContent::Image { bmp, dims } => {
                    let iw = bmp.width().max(1) as f64;
                    let ih = bmp.height().max(1) as f64;
                    let max_w = body.width as f64;
                    let max_h = (body.height - self.s(22.0)).max(40) as f64;
                    let sc = (max_w / iw).min(max_h / ih).min(1.0);
                    let dw = (iw * sc).round() as i32;
                    let dh = (ih * sc).round() as i32;
                    let dx = body.x + (body.width - dw) / 2;
                    let dy = body.y + ((body.height - self.s(22.0)) - dh) / 2;
                    g.draw_image_rect(bmp, RectI::new(dx, dy, dw, dh));
                    g.draw_string(
                        dims,
                        &f_sub,
                        &sub_b,
                        RectF::new(
                            body.x as f32,
                            (body.bottom() - self.s(18.0)) as f32,
                            body.width as f32,
                            self.s(18.0) as f32,
                        ),
                        &sf_c,
                    );
                }
                PreviewContent::Pdf {
                    bmp,
                    page_index,
                    page_count,
                    ..
                } => {
                    let footer_h = self.s(34.0);
                    let iw = bmp.width().max(1) as f64;
                    let ih = bmp.height().max(1) as f64;
                    let max_w = body.width as f64;
                    let max_h = (body.height - footer_h - self.s(8.0)).max(60) as f64;
                    let sc = (max_w / iw).min(max_h / ih).min(1.0);
                    let dw = (iw * sc).round() as i32;
                    let dh = (ih * sc).round() as i32;
                    let dx = body.x + (body.width - dw) / 2;
                    let dy = body.y + ((body.height - footer_h - self.s(6.0)) - dh) / 2;
                    let page_r = RectI::new(dx, dy, dw, dh);
                    let paper_b = SolidBrush::new(Color::WHITE);
                    g.fill_rect_i(&paper_b, page_r);
                    g.draw_image_rect(bmp, page_r);
                    let page_pen = Pen::new(Color::argb(95, 255, 255, 255), 1.0);
                    if let Some(pp) = GraphicsPath::round_rect(page_r, self.s(2.0)) {
                        g.draw_path(&page_pen, &pp);
                    }

                    let fy = body.bottom() - footer_h + self.s(4.0);
                    let btn_sz = self.s(26.0);
                    let cx = body.x + body.width / 2;
                    let prev_r = RectI::new(cx - self.s(88.0), fy, btn_sz, btn_sz);
                    let next_r = RectI::new(cx + self.s(62.0), fy, btn_sz, btn_sz);
                    ql.pdf_prev_rect = prev_r;
                    ql.pdf_next_rect = next_r;
                    for (r, bid, glyph) in [(prev_r, 4, "◀"), (next_r, 5, "▶")] {
                        if let Some(bp) = GraphicsPath::round_rect(r, self.s(7.0)) {
                            g.fill_path(
                                if ql.hover_btn == bid {
                                    &btn_bg_hov
                                } else {
                                    &btn_bg_idle
                                },
                                &bp,
                            );
                            g.draw_path(&btn_pen, &bp);
                        }
                        g.draw_string(glyph, &f_sub, &white_brush, RectF::from_rect(r), &sf_c);
                    }
                    let page_lbl = format!(
                        "{} {} / {}",
                        tr(lang, "Стор.", "Page"),
                        page_index + 1,
                        page_count
                    );
                    g.draw_string(
                        &page_lbl,
                        &f_sub,
                        &white_brush,
                        RectF::new(
                            (prev_r.right() + self.s(4.0)) as f32,
                            fy as f32,
                            (next_r.x - prev_r.right() - self.s(8.0)) as f32,
                            btn_sz as f32,
                        ),
                        &sf_c,
                    );
                }
                PreviewContent::DocxGallery {
                    bmp,
                    img_index,
                    img_entries,
                    caption,
                    alt_text_lines,
                    ..
                } => {
                    let footer_h = self.s(36.0);
                    let cap_h = if caption.is_empty() { 0 } else { self.s(20.0) };
                    let iw = bmp.width().max(1) as f64;
                    let ih = bmp.height().max(1) as f64;
                    let max_w = body.width as f64;
                    let max_h = (body.height - footer_h - cap_h - self.s(8.0)).max(60) as f64;
                    let sc = (max_w / iw).min(max_h / ih).min(1.0);
                    let dw = (iw * sc).round() as i32;
                    let dh = (ih * sc).round() as i32;
                    let dx = body.x + (body.width - dw) / 2;
                    let dy = body.y + cap_h + ((body.height - footer_h - cap_h - self.s(6.0)) - dh) / 2;
                    if !caption.is_empty() {
                        g.draw_string(
                            caption,
                            &f_sub,
                            &sub_b,
                            RectF::new(
                                body.x as f32,
                                body.y as f32,
                                body.width as f32,
                                cap_h as f32,
                            ),
                            &sf_c,
                        );
                    }
                    let page_r = RectI::new(dx, dy, dw, dh);
                    let paper_b = SolidBrush::new(Color::WHITE);
                    g.fill_rect_i(&paper_b, page_r);
                    g.draw_image_rect(bmp, page_r);
                    let page_pen = Pen::new(Color::argb(95, 255, 255, 255), 1.0);
                    if let Some(pp) = GraphicsPath::round_rect(page_r, self.s(2.0)) {
                        g.draw_path(&page_pen, &pp);
                    }

                    let fy = body.bottom() - footer_h + self.s(5.0);
                    let btn_sz = self.s(26.0);
                    let cx = body.x + body.width / 2;
                    if img_entries.len() > 1 {
                        let prev_r = RectI::new(cx - self.s(92.0), fy, btn_sz, btn_sz);
                        let next_r = RectI::new(cx + self.s(66.0), fy, btn_sz, btn_sz);
                        ql.pdf_prev_rect = prev_r;
                        ql.pdf_next_rect = next_r;
                        for (r, bid, glyph) in [(prev_r, 4, "◀"), (next_r, 5, "▶")] {
                            if let Some(bp) = GraphicsPath::round_rect(r, self.s(7.0)) {
                                g.fill_path(
                                    if ql.hover_btn == bid {
                                        &btn_bg_hov
                                    } else {
                                        &btn_bg_idle
                                    },
                                    &bp,
                                );
                                g.draw_path(&btn_pen, &bp);
                            }
                            g.draw_string(glyph, &f_sub, &white_brush, RectF::from_rect(r), &sf_c);
                        }
                        let page_lbl = format!(
                            "{} {} / {}",
                            tr(lang, "Зобр.", "Img"),
                            img_index + 1,
                            img_entries.len()
                        );
                        g.draw_string(
                            &page_lbl,
                            &f_sub,
                            &white_brush,
                            RectF::new(
                                (prev_r.right() + self.s(4.0)) as f32,
                                fy as f32,
                                (next_r.x - prev_r.right() - self.s(8.0)) as f32,
                                btn_sz as f32,
                            ),
                            &sf_c,
                        );
                    } else {
                        let lbl = format!("1 / 1  •  {} × {} px", bmp.width(), bmp.height());
                        g.draw_string(
                            &lbl,
                            &f_sub,
                            &sub_b,
                            RectF::new(body.x as f32, fy as f32, body.width as f32, btn_sz as f32),
                            &sf_c,
                        );
                    }

                    let has_real_text = alt_text_lines.iter().any(|l| !l.trim().is_empty());
                    if has_real_text {
                        let tw = self.s(88.0);
                        let tr_btn = RectI::new(body.right() - tw, fy, tw, btn_sz);
                        ql.toggle_mode_rect = tr_btn;
                        if let Some(bp) = GraphicsPath::round_rect(tr_btn, self.s(7.0)) {
                            g.fill_path(
                                if ql.hover_btn == 6 { &btn_bg_hov } else { &btn_bg_idle },
                                &bp,
                            );
                            g.draw_path(&btn_pen, &bp);
                        }
                        g.draw_string(
                            tr(lang, "≡ Текст", "≡ Text"),
                            &f_sub,
                            &white_brush,
                            RectF::from_rect(tr_btn),
                            &sf_c,
                        );
                    }
                }
                PreviewContent::CodeText { lines, truncated } => {
                    let f_code = Font::new("Cascadia Code", 8.4);
                    let code_b = SolidBrush::new(Color::rgb(228, 236, 250));
                    let ln_b = SolidBrush::new(Color::argb(110, 170, 185, 220));
                    let footer_h = self.s(18.0);
                    let view_h = (body.height - footer_h).max(40);
                    let lh = self.s(16.0);
                    let max_vis = (view_h / lh).max(1) as usize;
                    let max_scroll = lines.len().saturating_sub(max_vis);
                    if ql.scroll > max_scroll {
                        ql.scroll = max_scroll;
                    }
                    let sb_w = self.s(10.0);
                    let text_area_w = body.width - self.s(36.0) - sb_w;
                    for (i, line) in lines.iter().skip(ql.scroll).take(max_vis).enumerate() {
                        let ly = body.y + (i as i32) * lh;
                        g.draw_string(
                            &format!("{:>3}", ql.scroll + i + 1),
                            &f_code,
                            &ln_b,
                            RectF::new(body.x as f32, ly as f32, self.s(30.0) as f32, lh as f32),
                            &sf_r_align,
                        );
                        g.draw_string(
                            line,
                            &f_code,
                            &code_b,
                            RectF::new(
                                (body.x + self.s(36.0)) as f32,
                                ly as f32,
                                text_area_w as f32,
                                lh as f32,
                            ),
                            &sf_l,
                        );
                    }
                    if lines.len() > max_vis {
                        let track_x = body.right() - self.s(5.0);
                        let thumb_h = ((view_h as f64 * (max_vis as f64 / lines.len() as f64))
                            .round() as i32)
                            .max(self.s(24.0));
                        let ratio = ql.scroll as f64 / max_scroll.max(1) as f64;
                        let thumb_y = body.y + ((view_h - thumb_h) as f64 * ratio).round() as i32;
                        if let Some(tp) = GraphicsPath::round_rect(
                            RectI::new(track_x, thumb_y, self.s(4.0), thumb_h),
                            self.s(2.0),
                        ) {
                            let tb = SolidBrush::new(Color::argb(120, 210, 224, 255));
                            g.fill_path(&tb, &tp);
                        }
                    }
                    let footer_txt = if *truncated {
                        format!(
                            "{} {}-{} / {}+  •  {}",
                            tr(lang, "Рядки", "Lines"),
                            (ql.scroll + 1).min(lines.len().max(1)),
                            (ql.scroll + max_vis).min(lines.len()),
                            lines.len(),
                            tr(lang, "Колесо миші — прокрутка", "Scroll wheel to read")
                        )
                    } else {
                        format!(
                            "{} {}-{} / {}  •  {}",
                            tr(lang, "Рядки", "Lines"),
                            (ql.scroll + 1).min(lines.len().max(1)),
                            (ql.scroll + max_vis).min(lines.len()),
                            lines.len(),
                            tr(lang, "Space / Esc — закрити", "Space / Esc — Close")
                        )
                    };
                    g.draw_string(
                        &footer_txt,
                        &f_sub,
                        &sub_b,
                        RectF::new(
                            body.x as f32,
                            (body.bottom() - footer_h + self.s(2.0)) as f32,
                            body.width as f32,
                            footer_h as f32,
                        ),
                        &sf_c,
                    );
                }
                PreviewContent::DocumentText {
                    lines,
                    badge,
                    alt_images,
                    ..
                } => {
                    let f_doc = Font::new("Segoe UI", 9.4);
                    let doc_b = SolidBrush::new(Color::rgb(236, 240, 250));
                    let footer_h = if alt_images.is_empty() {
                        self.s(20.0)
                    } else {
                        self.s(30.0)
                    };
                    let view_h = (body.height - footer_h).max(40);
                    let lh = self.s(20.0);
                    let max_vis = (view_h / lh).max(1) as usize;
                    let max_scroll = lines.len().saturating_sub(max_vis);
                    if ql.scroll > max_scroll {
                        ql.scroll = max_scroll;
                    }
                    let sb_w = self.s(12.0);
                    let inner_r = RectI::new(body.x, body.y, body.width - sb_w, view_h);
                    if let Some(ip) = GraphicsPath::round_rect(inner_r, self.s(10.0)) {
                        let ib = SolidBrush::new(Color::argb(22, 255, 255, 255));
                        g.fill_path(&ib, &ip);
                    }
                    let pad = self.s(12.0);
                    let vis_rows = ((view_h - pad * 2) / lh).max(1) as usize;
                    for (i, line) in lines.iter().skip(ql.scroll).take(vis_rows).enumerate() {
                        let ly = body.y + pad + (i as i32) * lh;
                        g.draw_string(
                            line,
                            &f_doc,
                            &doc_b,
                            RectF::new(
                                (body.x + pad) as f32,
                                ly as f32,
                                (inner_r.width - pad * 2) as f32,
                                lh as f32,
                            ),
                            &sf_l,
                        );
                    }
                    if lines.len() > vis_rows {
                        let track_x = body.right() - self.s(5.0);
                        let max_sc = lines.len().saturating_sub(vis_rows);
                        if ql.scroll > max_sc {
                            ql.scroll = max_sc;
                        }
                        let thumb_h = ((view_h as f64 * (vis_rows as f64 / lines.len() as f64))
                            .round() as i32)
                            .max(self.s(24.0));
                        let ratio = ql.scroll as f64 / max_sc.max(1) as f64;
                        let thumb_y = body.y + ((view_h - thumb_h) as f64 * ratio).round() as i32;
                        if let Some(tp) = GraphicsPath::round_rect(
                            RectI::new(track_x, thumb_y, self.s(4.0), thumb_h),
                            self.s(2.0),
                        ) {
                            let tb = SolidBrush::new(Color::argb(120, 210, 224, 255));
                            g.fill_path(&tb, &tp);
                        }
                    }
                    let footer_txt = format!(
                        "{}  •  {}  •  {}",
                        badge,
                        tr(lang, "Колесо миші — прокрутка", "Scroll wheel to read"),
                        tr(lang, "Enter — відкрити", "Enter — Open")
                    );
                    let f_w = if alt_images.is_empty() {
                        body.width
                    } else {
                        body.width - self.s(134.0)
                    };
                    g.draw_string(
                        &footer_txt,
                        &f_sub,
                        &sub_b,
                        RectF::new(
                            body.x as f32,
                            (body.bottom() - footer_h + self.s(4.0)) as f32,
                            f_w as f32,
                            (footer_h - self.s(4.0)) as f32,
                        ),
                        if alt_images.is_empty() { &sf_c } else { &sf_l },
                    );
                    if !alt_images.is_empty() {
                        let bw = self.s(126.0);
                        let bh = self.s(24.0);
                        let br = RectI::new(body.right() - bw, body.bottom() - bh, bw, bh);
                        ql.toggle_mode_rect = br;
                        if let Some(bp) = GraphicsPath::round_rect(br, self.s(7.0)) {
                            g.fill_path(
                                if ql.hover_btn == 6 { &btn_bg_hov } else { &btn_bg_idle },
                                &bp,
                            );
                            g.draw_path(&btn_pen, &bp);
                        }
                        let lbl = format!(
                            "▣ {} ({})",
                            tr(lang, "Зображення", "Images"),
                            alt_images.len()
                        );
                        g.draw_string(&lbl, &f_sub, &white_brush, RectF::from_rect(br), &sf_c);
                    }
                }
                PreviewContent::FolderList {
                    entries,
                    total_count,
                    is_archive,
                } => {
                    let f_row = Font::new("Segoe UI", 9.0);
                    let f_ico = Font::new("Segoe UI Symbol", 10.0);
                    let footer_h = self.s(22.0);
                    let view_h = (body.height - footer_h).max(40);
                    let row_h = self.s(30.0);
                    let max_vis = (view_h / row_h).max(1) as usize;
                    let max_scroll = entries.len().saturating_sub(max_vis);
                    if ql.scroll > max_scroll {
                        ql.scroll = max_scroll;
                    }
                    let sb_w = if entries.len() > max_vis { self.s(12.0) } else { 0 };
                    let row_w = body.width - sb_w;
                    let row_hov_b = SolidBrush::new(Color::argb(38, 245, 185, 86));
                    let row_alt_b = SolidBrush::new(Color::argb(12, 255, 255, 255));
                    let col_dir = SolidBrush::new(Color::rgb(245, 190, 96));
                    let col_img = SolidBrush::new(Color::rgb(120, 214, 255));
                    let col_doc = SolidBrush::new(Color::rgb(172, 206, 255));
                    let col_arc = SolidBrush::new(Color::rgb(206, 165, 255));
                    let col_prg = SolidBrush::new(Color::rgb(175, 184, 205));
                    let col_dim = SolidBrush::new(Color::argb(150, 188, 200, 224));

                    if entries.is_empty() {
                        g.draw_string(
                            tr(lang, "Папка порожня", "Folder is empty"),
                            &f_row,
                            &sub_b,
                            RectF::new(
                                body.x as f32,
                                body.y as f32,
                                body.width as f32,
                                view_h as f32,
                            ),
                            &sf_c,
                        );
                    } else {
                        for (vis_i, entry) in
                            entries.iter().skip(ql.scroll).take(max_vis).enumerate()
                        {
                            let entry_idx = ql.scroll + vis_i;
                            let ry = body.y + (vis_i as i32) * row_h;
                            let rr = RectI::new(body.x, ry, row_w, row_h - self.s(2.0));
                            if !*is_archive {
                                ql.row_rects.push((entry_idx, rr));
                            }
                            if ql.hover_row == Some(entry_idx) && !*is_archive {
                                if let Some(rp) = GraphicsPath::round_rect(rr, self.s(7.0)) {
                                    g.fill_path(&row_hov_b, &rp);
                                }
                            } else if vis_i % 2 == 1 {
                                if let Some(rp) = GraphicsPath::round_rect(rr, self.s(7.0)) {
                                    g.fill_path(&row_alt_b, &rp);
                                }
                            }

                            let (glyph, g_brush) = if entry.is_dir {
                                ("▤", &col_dir)
                            } else if matches!(
                                entry.ext.as_str(),
                                "png" | "jpg" | "jpeg" | "bmp" | "gif" | "webp" | "ico" | "svg"
                            ) {
                                ("▣", &col_img)
                            } else if matches!(
                                entry.ext.as_str(),
                                "pdf" | "docx" | "doc" | "xlsx" | "pptx" | "txt" | "md" | "rtf"
                                    | "rs" | "py" | "js" | "ts" | "json" | "html" | "css" | "sql"
                            ) {
                                ("≡", &col_doc)
                            } else if matches!(
                                entry.ext.as_str(),
                                "zip" | "rar" | "7z" | "tar" | "gz" | "epub"
                            ) {
                                ("◈", &col_arc)
                            } else if entry.is_program {
                                ("⚙", &col_prg)
                            } else {
                                ("◻", &col_dim)
                            };

                            g.draw_string(
                                glyph,
                                &f_ico,
                                g_brush,
                                RectF::new(
                                    (rr.x + self.s(8.0)) as f32,
                                    rr.y as f32,
                                    self.s(22.0) as f32,
                                    rr.height as f32,
                                ),
                                &sf_c,
                            );

                            let right_w = self.s(96.0);
                            g.draw_string(
                                &entry.name,
                                &f_row,
                                &white_brush,
                                RectF::new(
                                    (rr.x + self.s(34.0)) as f32,
                                    rr.y as f32,
                                    (rr.width - self.s(44.0) - right_w).max(60) as f32,
                                    rr.height as f32,
                                ),
                                &sf_l,
                            );

                            let meta_txt = if entry.is_dir {
                                tr(lang, "Папка", "Folder").to_string()
                            } else {
                                format_size(entry.size_bytes)
                            };
                            let arrow_pad = if *is_archive { self.s(10.0) } else { self.s(22.0) };
                            g.draw_string(
                                &meta_txt,
                                &f_sub,
                                &col_dim,
                                RectF::new(
                                    (rr.right() - right_w - arrow_pad) as f32,
                                    rr.y as f32,
                                    right_w as f32,
                                    rr.height as f32,
                                ),
                                &sf_r_align,
                            );
                            if !*is_archive {
                                g.draw_string(
                                    "›",
                                    &f_row,
                                    &col_dim,
                                    RectF::new(
                                        (rr.right() - self.s(18.0)) as f32,
                                        rr.y as f32,
                                        self.s(14.0) as f32,
                                        rr.height as f32,
                                    ),
                                    &sf_c,
                                );
                            }
                        }
                    }

                    if entries.len() > max_vis {
                        let track_x = body.right() - self.s(5.0);
                        let thumb_h = ((view_h as f64 * (max_vis as f64 / entries.len() as f64))
                            .round() as i32)
                            .max(self.s(24.0));
                        let ratio = ql.scroll as f64 / max_scroll.max(1) as f64;
                        let thumb_y = body.y + ((view_h - thumb_h) as f64 * ratio).round() as i32;
                        if let Some(tp) = GraphicsPath::round_rect(
                            RectI::new(track_x, thumb_y, self.s(4.0), thumb_h),
                            self.s(2.0),
                        ) {
                            let tb = SolidBrush::new(Color::argb(120, 210, 224, 255));
                            g.fill_path(&tb, &tp);
                        }
                    }

                    let footer_txt = if *is_archive {
                        format!(
                            "{}: {}  •  {}",
                            tr(lang, "Елементів в архіві", "Archive items"),
                            total_count,
                            tr(lang, "Enter — відкрити", "Enter — Open")
                        )
                    } else {
                        tr(
                            lang,
                            "Клік по файлу/папці — перегляд вмісту  •  Backspace — назад  •  Enter — відкрити",
                            "Click file/folder to preview  •  Backspace — Back  •  Enter — Open",
                        )
                        .to_string()
                    };
                    g.draw_string(
                        &footer_txt,
                        &f_sub,
                        &sub_b,
                        RectF::new(
                            body.x as f32,
                            (body.bottom() - footer_h + self.s(4.0)) as f32,
                            body.width as f32,
                            footer_h as f32,
                        ),
                        &sf_c,
                    );
                }
                PreviewContent::Meta { lines } => {
                    if let Some(it) = self.items.get(ql.item_idx) {
                        if let Some(ref ic) = it.icon_bitmap {
                            let isz = self.s(64.0);
                            g.draw_image_rect(
                                ic,
                                RectI::new(
                                    body.x + (body.width - isz) / 2,
                                    body.y + self.s(18.0),
                                    isz,
                                    isz,
                                ),
                            );
                        }
                    }
                    let f_m = Font::new("Segoe UI", 9.0);
                    let mut ly = body.y + self.s(102.0);
                    for line in lines {
                        g.draw_string(
                            line,
                            &f_m,
                            &white_brush,
                            RectF::new(
                                body.x as f32,
                                ly as f32,
                                body.width as f32,
                                self.s(22.0) as f32,
                            ),
                            &sf,
                        );
                        ly += self.s(24.0);
                    }
                }
            }
            self.quick_look = Some(ql);
        }

        drop(g);
        set_layered_bitmap(
            self.veil_hwnd,
            &bmp,
            self.mon_work_x,
            self.mon_work_y + current_top_y,
        );
        self.back_buffer = Some(bmp);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_single_item(
        g: &Graphics,
        dpi: f32,
        it: &SpatialDesktopItem,
        rect: RectI,
        icon_px: i32,
        font: &Font,
        sf: &StringFormat,
        white_brush: &SolidBrush,
        shadow_brush: &SolidBrush,
        dim_white: &SolidBrush,
        hover_brush: &SolidBrush,
        match_brush: &SolidBrush,
        dim: bool,
        is_selected: bool,
        is_hovered: bool,
    ) {
        if is_selected {
            if let Some(gp) = GraphicsPath::round_rect(rect, scale(7.0, dpi)) {
                g.fill_path(match_brush, &gp);
            }
        } else if is_hovered {
            if let Some(gp) = GraphicsPath::round_rect(rect, scale(7.0, dpi)) {
                g.fill_path(hover_brush, &gp);
            }
        }

        let icon_x = rect.x + (rect.width - icon_px) / 2;
        let icon_y = rect.y + scale(4.0, dpi);
        let dst = RectI::new(icon_x, icon_y, icon_px, icon_px);

        if let Some(ref bmp) = it.icon_bitmap {
            if dim {
                g.draw_image_with_alpha(bmp, dst, 0.2);
            } else {
                g.draw_image_rect(bmp, dst);
            }
        }

        let text_top = icon_y + icon_px + scale(4.0, dpi);
        let extra_w = scale(6.0, dpi);
        let text_rect = RectF::new(
            (rect.x - extra_w) as f32,
            text_top as f32,
            (rect.width + extra_w * 2) as f32,
            scale(36.0, dpi) as f32,
        );
        let shadow_rect = RectF::new(
            text_rect.x + 1.5,
            text_rect.y + 1.5,
            text_rect.width,
            text_rect.height,
        );

        if !dim {
            g.draw_string(&it.display_name, font, shadow_brush, shadow_rect, sf);
        }
        g.draw_string(
            &it.display_name,
            font,
            if dim { dim_white } else { white_brush },
            text_rect,
            sf,
        );
    }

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
            self.backdrop.capture_monitor(self.mon_bounds);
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
        self.quick_look = None;

        self.redraw_layered_surface(-self.screen_h);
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
            let _ = SetTimer(self.veil_hwnd, TIMER_ANIM, 7, None);
        }

        self.is_open = true;
        self.anim_opening = true;
        self.anim_start = Instant::now();
        self.is_animating = true;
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
                        if let PreviewContent::DocxGallery {
                            bmp: ref mut cur_bmp,
                            img_index: ref mut cur_idx,
                            ..
                        } = ql.content
                        {
                            *cur_bmp = bmp.0;
                            *cur_idx = img_index;
                            changed = true;
                            prefetch_for = Some(req_id);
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
                if let Some(first_bmp) = alt_images
                    .first()
                    .and_then(|e| load_zip_image_bitmap(&archive_path, e))
                {
                    let caption = lines
                        .iter()
                        .find(|l| !l.trim().is_empty())
                        .cloned()
                        .unwrap_or_default();
                    PreviewContent::DocxGallery {
                        bmp: first_bmp,
                        img_index: 0,
                        img_entries: alt_images,
                        archive_path,
                        caption,
                        alt_text_lines: lines,
                    }
                } else {
                    PreviewContent::DocumentText {
                        lines,
                        badge,
                        alt_images,
                        archive_path,
                    }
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

    fn slide_up(&mut self) {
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
        unsafe {
            let _ = SetTimer(self.veil_hwnd, TIMER_ANIM, 7, None);
        }
    }

    fn on_anim_tick(&mut self) {
        let dur = if self.anim_opening { 155.0 } else { 125.0 };
        let t = ((self.anim_start.elapsed().as_secs_f64() * 1000.0) / dur).min(1.0);

        let target_y = if self.anim_opening {
            let inv = 1.0 - t;
            let eased = 1.0 - (inv * inv * inv * inv);
            ((-self.screen_h as f64) * (1.0 - eased)).round() as i32
        } else {
            let eased = t * t * t;
            (((-self.screen_h - 20) as f64) * eased).round() as i32
        };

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

        if t >= 1.0 {
            unsafe {
                let _ = KillTimer(self.veil_hwnd, TIMER_ANIM);
            }
            self.is_animating = false;
            if !self.anim_opening {
                unsafe {
                    let _ = ShowWindow(self.veil_hwnd, SW_HIDE);
                }
                self.back_buffer = None;
                self.update_sensor_visibility_now();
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

    fn launch_item_async(&mut self, idx: usize, as_admin: bool) {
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

    // --- Custom Per-Pixel Alpha Context Menu ---

    fn close_context_menu(&mut self) {
        if let Some(m) = self.menu.take() {
            self.menu_open = false;
            if !m.hwnd.0.is_null() {
                unsafe {
                    let _ = DestroyWindow(m.hwnd);
                }
            }
        }
    }

    fn show_custom_context_menu(&mut self, hit: Option<usize>, screen_pt: PointI) {
        self.close_context_menu();
        let mut rows: Vec<AetherMenuRow> = Vec::new();

        if let Some(idx) = hit {
            self.context_item_idx = Some(idx);
            let disp = self.items[idx].display_name.clone();
            let ppath = self.items[idx].parsing_path.clone();
            let pinned = self.is_item_pinned(idx);

            rows.push(AetherMenuRow {
                kind: "header",
                text: disp,
                ..AetherMenuRow::simple("header")
            });
            rows.push(AetherMenuRow {
                kind: "action",
                icon_glyph: "▶",
                text: "Відкрити".to_string(),
                is_accent: true,
                action: Some(MenuAction::OpenItem),
                ..AetherMenuRow::simple("action")
            });
            rows.push(AetherMenuRow {
                kind: "action",
                icon_glyph: "✦",
                text: "Запустити від адміністратора".to_string(),
                action: Some(MenuAction::OpenItemAdmin),
                ..AetherMenuRow::simple("action")
            });
            rows.push(AetherMenuRow {
                kind: "action",
                icon_glyph: if pinned { "☆" } else { "★" },
                text: if pinned {
                    "Прибрати з Обраних".to_string()
                } else {
                    "Закріпити в Обраних".to_string()
                },
                is_accent: !pinned,
                action: Some(MenuAction::TogglePinFavorite),
                ..AetherMenuRow::simple("action")
            });
            if !ppath.is_empty() && !ppath.starts_with("::") {
                rows.push(AetherMenuRow::simple("sep"));
                rows.push(AetherMenuRow {
                    kind: "action",
                    icon_glyph: "✎",
                    text: "Перейменувати (F2)".to_string(),
                    action: Some(MenuAction::RenameItem),
                    ..AetherMenuRow::simple("action")
                });
                rows.push(AetherMenuRow {
                    kind: "action",
                    icon_glyph: "❐",
                    text: "Показати в Провіднику".to_string(),
                    action: Some(MenuAction::ShowInExplorer),
                    ..AetherMenuRow::simple("action")
                });
                rows.push(AetherMenuRow {
                    kind: "action",
                    icon_glyph: "☰",
                    text: "Меню Windows (Shift+ПКМ)".to_string(),
                    action: Some(MenuAction::NativeExplorerMenu),
                    ..AetherMenuRow::simple("action")
                });
                rows.push(AetherMenuRow::simple("sep"));
                rows.push(AetherMenuRow {
                    kind: "action",
                    icon_glyph: "✕",
                    text: "Видалити в Кошик (Del)".to_string(),
                    is_danger: true,
                    action: Some(MenuAction::DeleteItem),
                    ..AetherMenuRow::simple("action")
                });
            }
        } else {
            self.context_item_idx = None;
            rows.push(AetherMenuRow::simple("seg"));
            rows.push(AetherMenuRow::simple("slider"));
            rows.push(AetherMenuRow::simple("swatches"));
            rows.push(AetherMenuRow::simple("sep"));

            rows.push(AetherMenuRow {
                kind: "action",
                icon_glyph: "↩",
                text: "Повернути іконки на початкові місця".to_string(),
                is_accent: true,
                action: Some(MenuAction::RestoreBaseline),
                ..AetherMenuRow::simple("action")
            });
            rows.push(AetherMenuRow {
                kind: "action",
                icon_glyph: "◈",
                text: "Запам'ятати поточну розкладку".to_string(),
                action: Some(MenuAction::SaveBaseline),
                ..AetherMenuRow::simple("action")
            });
            rows.push(AetherMenuRow::simple("sep"));

            rows.push(AetherMenuRow {
                kind: "toggle",
                icon_glyph: "◉",
                text: "Відкривати одним кліком".to_string(),
                action: Some(MenuAction::ToggleSingleClick),
                ..AetherMenuRow::simple("toggle")
            });
            rows.push(AetherMenuRow {
                kind: "toggle",
                icon_glyph: "▔",
                text: "Верхня плашка на столі".to_string(),
                action: Some(MenuAction::ToggleTopEdge),
                ..AetherMenuRow::simple("toggle")
            });
            rows.push(AetherMenuRow {
                kind: "toggle",
                icon_glyph: "⚡",
                text: "Автозапуск із Windows".to_string(),
                action: Some(MenuAction::ToggleStartup),
                ..AetherMenuRow::simple("toggle")
            });
            rows.push(AetherMenuRow::simple("sep"));

            rows.push(AetherMenuRow {
                kind: "action",
                icon_glyph: "+",
                text: "Створити папку на столі".to_string(),
                action: Some(MenuAction::CreateNewFolder),
                ..AetherMenuRow::simple("action")
            });
            rows.push(AetherMenuRow {
                kind: "action",
                icon_glyph: "↻",
                text: "Оновити іконки з Windows".to_string(),
                action: Some(MenuAction::ResyncExplorer),
                ..AetherMenuRow::simple("action")
            });
            rows.push(AetherMenuRow {
                kind: "action",
                icon_glyph: "⊞",
                text: "Показати/сховати іконки Windows".to_string(),
                action: Some(MenuAction::ToggleClassicIcons),
                ..AetherMenuRow::simple("action")
            });
            rows.push(AetherMenuRow::simple("sep"));
            rows.push(AetherMenuRow {
                kind: "action",
                icon_glyph: "⚙",
                text: "Лаунчер і налаштування Suite".to_string(),
                is_accent: true,
                action: Some(MenuAction::OpenLauncher),
                ..AetherMenuRow::simple("action")
            });
            rows.push(AetherMenuRow {
                kind: "action",
                icon_glyph: "✕",
                text: "Вийти з Desktop 2.0".to_string(),
                is_danger: true,
                action: Some(MenuAction::ExitApp),
                ..AetherMenuRow::simple("action")
            });
        }

        let shadow_pad = self.s(12.0);
        let menu_w = self.s(286.0);
        let pad_x = self.s(10.0);
        let mut y = shadow_pad + self.s(10.0);
        let inner_w = menu_w - pad_x * 2;

        for r in &mut rows {
            let h = match r.kind {
                "header" => self.s(26.0),
                "seg" => self.s(38.0),
                "slider" => self.s(54.0),
                "swatches" => self.s(36.0),
                "sep" => self.s(11.0),
                _ => self.s(34.0),
            };
            r.bounds = RectI::new(shadow_pad + pad_x, y, inner_w, h);
            y += h;
        }
        let menu_h = (y - shadow_pad) + self.s(10.0);
        let total_w = menu_w + shadow_pad * 2;
        let total_h = menu_h + shadow_pad * 2;

        let wa = RectI::new(self.mon_work_x, self.mon_work_y, self.screen_w, self.screen_h);
        let mut x = screen_pt.x - shadow_pad;
        let mut py = screen_pt.y - shadow_pad;
        if x + menu_w + shadow_pad > wa.right() - self.s(8.0) {
            x = screen_pt.x - menu_w - shadow_pad;
        }
        if py + menu_h + shadow_pad > wa.bottom() - self.s(8.0) {
            py = screen_pt.y - menu_h - shadow_pad;
        }
        if x < wa.left() - shadow_pad + self.s(8.0) {
            x = wa.left() - shadow_pad + self.s(8.0);
        }
        if py < wa.top() - shadow_pad + self.s(8.0) {
            py = wa.top() - shadow_pad + self.s(8.0);
        }

        let cls = to_wide("AetherDesktop2MenuClass");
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
                total_w,
                total_h,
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

        self.menu_open = true;
        self.menu = Some(MenuState {
            hwnd,
            x,
            y: py,
            w: total_w,
            h: total_h,
            menu_w,
            menu_h,
            shadow_pad,
            rows,
            hover_row: -1,
            hover_sub: -1,
            dragging_slider: false,
            tracking_mouse: false,
            slider_track_rect: RectI::empty(),
            seg_left_rect: RectI::empty(),
            seg_right_rect: RectI::empty(),
            swatch_rects: [RectI::empty(); 3],
            bmp: None,
        });

        self.render_menu();
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                x,
                py,
                total_w,
                total_h,
                SWP_SHOWWINDOW,
            );
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(hwnd);
        }
    }

    fn execute_menu_action(&mut self, act: MenuAction) {
        match act {
            MenuAction::OpenItem => {
                if let Some(idx) = self.context_item_idx {
                    self.launch_item_async(idx, false);
                }
            }
            MenuAction::OpenItemAdmin => {
                if let Some(idx) = self.context_item_idx {
                    self.launch_item_async(idx, true);
                }
            }
            MenuAction::TogglePinFavorite => {
                if let Some(idx) = self.context_item_idx {
                    self.toggle_pin_item(idx);
                }
            }
            MenuAction::RenameItem => {
                if let Some(idx) = self.context_item_idx {
                    self.selected_idx = Some(idx);
                    self.start_rename_selected();
                }
            }
            MenuAction::DeleteItem => {
                if let Some(idx) = self.context_item_idx {
                    if !self.selected_set.contains(&idx) {
                        self.selected_set.clear();
                        self.selected_set.insert(idx);
                    }
                    self.selected_idx = Some(idx);
                    self.delete_selected_to_recycle_bin();
                }
            }
            MenuAction::NativeExplorerMenu => {
                if let Some(idx) = self.context_item_idx {
                    if let Some(it) = self.items.get(idx) {
                        let p = it.parsing_path.clone();
                        let pt = cursor_pos();
                        if !p.is_empty() {
                            self.menu_open = true;
                            show_explorer_context_menu(self.veil_hwnd, &p, pt);
                            self.menu_open = false;
                            unsafe {
                                let _ = SetTimer(self.veil_hwnd, TIMER_FSW_DEBOUNCE, 600, None);
                            }
                        }
                    }
                }
            }
            MenuAction::ShowInExplorer => {
                if let Some(idx) = self.context_item_idx {
                    if let Some(it) = self.items.get(idx) {
                        let p = it.parsing_path.clone();
                        if !p.is_empty() {
                            self.slide_up();
                            std::thread::spawn(move || shell_select_in_explorer(&p));
                        }
                    }
                }
            }
            MenuAction::RestoreBaseline => {
                self.restore_baseline_positions();
            }
            MenuAction::SaveBaseline => {
                self.save_current_as_baseline();
                self.toast_text = "Розкладку збережено як базову".to_string();
                unsafe {
                    let _ = KillTimer(self.veil_hwnd, TIMER_TOAST);
                    let _ = SetTimer(self.veil_hwnd, TIMER_TOAST, 1500, None);
                }
                if self.is_open {
                    self.redraw_layered_surface(0);
                }
            }
            MenuAction::ToggleSingleClick => {
                self.cfg.single_click_launch = !self.cfg.single_click_launch;
                self.save_config();
            }
            MenuAction::ToggleTopEdge => {
                self.cfg.top_edge_trigger_enabled = !self.cfg.top_edge_trigger_enabled;
                self.save_config();
                self.update_sensor_visibility_now();
            }
            MenuAction::ToggleStartup => {
                let cur = is_suite_autostart_enabled();
                set_suite_autostart_enabled(!cur);
            }
            MenuAction::CreateNewFolder => {
                if let Some(desk) = user_desktop_dir() {
                    let mut target = desk.join("Нова папка");
                    let mut n = 2;
                    while target.exists() {
                        target = desk.join(format!("Нова папка ({})", n));
                        n += 1;
                    }
                    let _ = std::fs::create_dir_all(target);
                }
            }
            MenuAction::ResyncExplorer => {
                self.sync_with_explorer_and_save_cache();
                if self.is_open {
                    self.redraw_layered_surface(0);
                }
            }
            MenuAction::ToggleClassicIcons => {
                toggle_classic_desktop_icons();
            }
            MenuAction::OpenLauncher => {
                self.slide_up();
                open_launcher_window();
            }
            MenuAction::ExitApp => unsafe {
                PostQuitMessage(0);
            },
        }
    }

    fn render_menu(&mut self) {
        let dpi = self.dpi;
        let is_grid = self.cfg.grid_snap_mode;
        let cur_alpha = self.cfg.backdrop_alpha;
        let cur_tint = self.cfg.glass_tint_index;

        // Precompute toggle checked states to avoid borrow conflict
        let checked_single = self.cfg.single_click_launch;
        let checked_top = self.cfg.top_edge_trigger_enabled;
        let checked_startup = is_suite_autostart_enabled();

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
        let card = RectI::new(m.shadow_pad, m.shadow_pad, m.menu_w, m.menu_h);
        let rad = s(13.0);

        // Soft multi-layer ambient shadow
        for i in (1..=4).rev() {
            let spread = s(i as f32 * 2.2);
            let sr = RectI::new(
                card.x - spread / 2,
                card.y + s(i as f32 * 1.1),
                card.width + spread,
                card.height + spread / 2,
            );
            if let Some(sp) = GraphicsPath::round_rect(sr, rad + spread / 2) {
                let sb = SolidBrush::new(Color::argb(24, 3, 2, 10));
                g.fill_path(&sb, &sp);
            }
        }

        // Theme-synchronized glass panel background
        let th_menu = self.theme.clone();
        if let Some(card_path) = GraphicsPath::round_rect(card, rad) {
            let bg = LinearGradientBrush::new_i(
                PointI::new(card.x, card.y),
                PointI::new(card.x, card.bottom()),
                SuiteTheme::with_alpha(th_menu.bg_top, 242),
                SuiteTheme::with_alpha(th_menu.bg_bot, 248),
            );
            g.fill_path(&bg, &card_path);

            let sheen = LinearGradientBrush::new_i(
                PointI::new(card.x, card.y),
                PointI::new(card.right(), card.y + s(56.0)),
                SuiteTheme::with_alpha(th_menu.accent1, 28),
                Color::argb(0, th_menu.accent2.r(), th_menu.accent2.g(), th_menu.accent2.b()),
            );
            g.fill_path(&sheen, &card_path);

            let border_pen = Pen::new(SuiteTheme::with_alpha(th_menu.rim_top, 95), 1.2);
            g.draw_path(&border_pen, &card_path);
        }

        let f_main = Font::new("Segoe UI", 9.0);
        let f_bold = Font::new("Segoe UI Semibold", 9.0);
        let f_small = Font::new("Segoe UI Semibold", 8.0);
        let f_glyph = Font::new("Segoe UI Symbol", 9.5);
        let sf_left = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);
        let sf_center = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);

        for i in 0..m.rows.len() {
            let r = m.rows[i].clone();
            let is_hov = (i as i32) == m.hover_row;

            match r.kind {
                "header" => {
                    let hb = SolidBrush::new(Color::argb(150, 184, 174, 212));
                    g.draw_string(
                        &r.text,
                        &f_small,
                        &hb,
                        RectF::new(
                            (r.bounds.x + s(10.0)) as f32,
                            r.bounds.y as f32,
                            (r.bounds.width - s(20.0)) as f32,
                            r.bounds.height as f32,
                        ),
                        &sf_left,
                    );
                }
                "sep" => {
                    let ly = (r.bounds.y + r.bounds.height / 2) as f32;
                    let sp = Pen::new(Color::argb(30, 210, 195, 255), 1.0);
                    g.draw_line(
                        &sp,
                        (r.bounds.x + s(6.0)) as f32,
                        ly,
                        (r.bounds.right() - s(6.0)) as f32,
                        ly,
                    );
                }
                "seg" => {
                    let pill_bg = RectI::new(
                        r.bounds.x + s(4.0),
                        r.bounds.y + s(3.0),
                        r.bounds.width - s(8.0),
                        r.bounds.height - s(6.0),
                    );
                    if let Some(pp) = GraphicsPath::round_rect(pill_bg, s(9.0)) {
                        let pb = SolidBrush::new(Color::argb(200, 9, 7, 16));
                        let ppen = Pen::new(Color::argb(32, 210, 195, 255), 1.0);
                        g.fill_path(&pb, &pp);
                        g.draw_path(&ppen, &pp);
                    }
                    let half_w = (pill_bg.width - s(6.0)) / 2;
                    m.seg_left_rect = RectI::new(
                        pill_bg.x + s(3.0),
                        pill_bg.y + s(3.0),
                        half_w,
                        pill_bg.height - s(6.0),
                    );
                    m.seg_right_rect = RectI::new(
                        m.seg_left_rect.right(),
                        pill_bg.y + s(3.0),
                        pill_bg.width - s(6.0) - half_w,
                        pill_bg.height - s(6.0),
                    );

                    draw_seg_tab(
                        &g,
                        dpi,
                        m.seg_left_rect,
                        "▦  Сітка",
                        is_grid,
                        is_hov && m.hover_sub == 0,
                        &f_bold,
                        &sf_center,
                    );
                    draw_seg_tab(
                        &g,
                        dpi,
                        m.seg_right_rect,
                        "✦  Вільно",
                        !is_grid,
                        is_hov && m.hover_sub == 1,
                        &f_bold,
                        &sf_center,
                    );
                }
                "slider" => {
                    let pct = (((1.0 - (cur_alpha as f64 / 245.0)) * 100.0).round() as i32)
                        .clamp(0, 100);
                    let tb = SolidBrush::new(Color::rgb(228, 224, 240));
                    g.draw_string(
                        "Прозорість фону",
                        &f_bold,
                        &tb,
                        RectF::new(
                            (r.bounds.x + s(10.0)) as f32,
                            (r.bounds.y + s(4.0)) as f32,
                            (r.bounds.width - s(72.0)) as f32,
                            s(20.0) as f32,
                        ),
                        &sf_left,
                    );

                    let badge_r = RectI::new(
                        r.bounds.right() - s(52.0),
                        r.bounds.y + s(5.0),
                        s(42.0),
                        s(19.0),
                    );
                    if let Some(bp) = GraphicsPath::round_rect(badge_r, s(6.0)) {
                        let bb = SolidBrush::new(Color::argb(38, 245, 169, 66));
                        let bt = SolidBrush::new(Color::rgb(245, 185, 88));
                        g.fill_path(&bb, &bp);
                        g.draw_string(
                            &format!("{}%", pct),
                            &f_small,
                            &bt,
                            RectF::from_rect(badge_r),
                            &sf_center,
                        );
                    }

                    let track_y = r.bounds.y + s(34.0);
                    let track_h = s(6.0);
                    m.slider_track_rect = RectI::new(
                        r.bounds.x + s(12.0),
                        track_y,
                        r.bounds.width - s(24.0),
                        track_h,
                    );
                    if let Some(tp) = GraphicsPath::round_rect(m.slider_track_rect, track_h / 2) {
                        let tr_b = SolidBrush::new(Color::argb(50, 210, 195, 255));
                        g.fill_path(&tr_b, &tp);
                    }

                    let fill_w =
                        ((m.slider_track_rect.width as f64 * (pct as f64 / 100.0)).round() as i32)
                            .max(track_h);
                    let fill_r =
                        RectI::new(m.slider_track_rect.x, m.slider_track_rect.y, fill_w, track_h);
                    if let Some(fp) = GraphicsPath::round_rect(fill_r, track_h / 2) {
                        let fb = LinearGradientBrush::new_i(
                            PointI::new(m.slider_track_rect.x, track_y),
                            PointI::new(m.slider_track_rect.right(), track_y),
                            Color::rgb(180, 142, 242),
                            Color::rgb(245, 169, 66),
                        );
                        g.fill_path(&fb, &fp);
                    }

                    let thumb_d = s(14.0);
                    let thumb_x = m.slider_track_rect.x
                        + (((m.slider_track_rect.width - thumb_d) as f64 * (pct as f64 / 100.0))
                            .round() as i32);
                    let thumb_y = track_y + (track_h - thumb_d) / 2;
                    let thumb_r = RectI::new(thumb_x, thumb_y, thumb_d, thumb_d);
                    let glow = SolidBrush::new(Color::argb(70, 245, 169, 66));
                    g.fill_ellipse_i(
                        &glow,
                        RectI::new(
                            thumb_r.x - s(3.0),
                            thumb_r.y - s(3.0),
                            thumb_r.width + s(6.0),
                            thumb_r.height + s(6.0),
                        ),
                    );
                    let th = SolidBrush::new(Color::rgb(255, 245, 224));
                    let th_pen = Pen::new(Color::rgb(245, 169, 66), s(1.8) as f32);
                    g.fill_ellipse_i(&th, thumb_r);
                    g.draw_ellipse_i(&th_pen, thumb_r);
                }
                "swatches" => {
                    let tb = SolidBrush::new(Color::rgb(215, 210, 232));
                    g.draw_string(
                        "Відтінок скла",
                        &f_main,
                        &tb,
                        RectF::new(
                            (r.bounds.x + s(10.0)) as f32,
                            r.bounds.y as f32,
                            s(120.0) as f32,
                            r.bounds.height as f32,
                        ),
                        &sf_left,
                    );

                    let tids = [0, 2, 3];
                    let cols = [
                        Color::rgb(34, 38, 56),
                        Color::rgb(128, 72, 118),
                        Color::rgb(28, 86, 132),
                    ];
                    let dot_d = s(20.0);
                    let gap = s(10.0);
                    let start_x = r.bounds.right() - s(10.0) - (dot_d * 3 + gap * 2);
                    let dot_y = r.bounds.y + (r.bounds.height - dot_d) / 2;

                    for k in 0..3 {
                        let dr = RectI::new(start_x + (k as i32) * (dot_d + gap), dot_y, dot_d, dot_d);
                        m.swatch_rects[k] = RectI::new(
                            dr.x - s(3.0),
                            dr.y - s(3.0),
                            dr.width + s(6.0),
                            dr.height + s(6.0),
                        );
                        let active = cur_tint == tids[k];
                        let sub_hov = is_hov && m.hover_sub == (k as i32);

                        let cb = SolidBrush::new(cols[k]);
                        g.fill_ellipse_i(&cb, dr);
                        if active {
                            let ap = Pen::new(Color::rgb(245, 169, 66), s(2.0) as f32);
                            g.draw_ellipse_i(
                                &ap,
                                RectI::new(
                                    dr.x - s(2.0),
                                    dr.y - s(2.0),
                                    dr.width + s(4.0),
                                    dr.height + s(4.0),
                                ),
                            );
                        } else if sub_hov {
                            let hp = Pen::new(Color::argb(140, 255, 255, 255), s(1.4) as f32);
                            g.draw_ellipse_i(
                                &hp,
                                RectI::new(
                                    dr.x - s(1.0),
                                    dr.y - s(1.0),
                                    dr.width + s(2.0),
                                    dr.height + s(2.0),
                                ),
                            );
                        } else {
                            let bp = Pen::new(Color::argb(65, 255, 255, 255), 1.0);
                            g.draw_ellipse_i(&bp, dr);
                        }
                    }
                }
                _ => {
                    // "toggle" or "action"
                    if is_hov {
                        let hov_col = if r.is_danger {
                            Color::argb(46, 244, 63, 94)
                        } else if r.is_accent {
                            Color::argb(38, 245, 169, 66)
                        } else {
                            Color::argb(30, 210, 195, 255)
                        };
                        if let Some(hp) = GraphicsPath::round_rect(r.bounds, s(8.0)) {
                            let hb = SolidBrush::new(hov_col);
                            g.fill_path(&hb, &hp);
                        }
                    }

                    let mut text_left = r.bounds.x + s(10.0);
                    if !r.icon_glyph.is_empty() {
                        let glyph_col = if r.is_danger {
                            Color::rgb(251, 113, 133)
                        } else if r.is_accent {
                            Color::rgb(245, 169, 66)
                        } else {
                            Color::rgb(180, 162, 224)
                        };
                        let gb = SolidBrush::new(glyph_col);
                        g.draw_string(
                            r.icon_glyph,
                            &f_glyph,
                            &gb,
                            RectF::new(
                                (r.bounds.x + s(8.0)) as f32,
                                r.bounds.y as f32,
                                s(22.0) as f32,
                                r.bounds.height as f32,
                            ),
                            &sf_center,
                        );
                        text_left = r.bounds.x + s(33.0);
                    }

                    let txt_col = if r.is_danger {
                        if is_hov {
                            Color::rgb(255, 164, 178)
                        } else {
                            Color::rgb(244, 128, 146)
                        }
                    } else if r.is_accent {
                        Color::rgb(250, 215, 150)
                    } else {
                        Color::rgb(234, 230, 245)
                    };

                    let right_pad = if r.kind == "toggle" { s(48.0) } else { s(10.0) };
                    let tb = SolidBrush::new(txt_col);
                    g.draw_string(
                        &r.text,
                        if r.is_accent { &f_bold } else { &f_main },
                        &tb,
                        RectF::new(
                            text_left as f32,
                            r.bounds.y as f32,
                            (r.bounds.right() - text_left - right_pad) as f32,
                            r.bounds.height as f32,
                        ),
                        &sf_left,
                    );

                    if r.kind == "toggle" {
                        let on = match r.action {
                            Some(MenuAction::ToggleSingleClick) => checked_single,
                            Some(MenuAction::ToggleTopEdge) => checked_top,
                            Some(MenuAction::ToggleStartup) => checked_startup,
                            _ => false,
                        };
                        let sw_w = s(32.0);
                        let sw_h = s(18.0);
                        let sw_r = RectI::new(
                            r.bounds.right() - s(10.0) - sw_w,
                            r.bounds.y + (r.bounds.height - sw_h) / 2,
                            sw_w,
                            sw_h,
                        );
                        if let Some(sp) = GraphicsPath::round_rect(sw_r, sw_h / 2) {
                            let sb = SolidBrush::new(if on {
                                Color::argb(235, 245, 169, 66)
                            } else {
                                Color::argb(46, 210, 195, 255)
                            });
                            g.fill_path(&sb, &sp);
                        }
                        let kn_d = sw_h - s(4.0);
                        let kn_x = if on {
                            sw_r.right() - kn_d - s(2.0)
                        } else {
                            sw_r.x + s(2.0)
                        };
                        let kb = SolidBrush::new(if on {
                            Color::rgb(16, 12, 26)
                        } else {
                            Color::rgb(220, 215, 235)
                        });
                        g.fill_ellipse_i(&kb, RectI::new(kn_x, sw_r.y + s(2.0), kn_d, kn_d));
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
        let pct = (ratio * 100.0).round();
        let alpha = ((245.0 * (1.0 - (pct / 100.0))).round() as i32).clamp(2, 245);
        self.cfg.backdrop_alpha = alpha;
        self.save_config();
        if self.is_open {
            self.redraw_layered_surface(0);
        }
        self.render_menu();
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_seg_tab(
    g: &Graphics,
    dpi: f32,
    rect: RectI,
    label: &str,
    active: bool,
    hov: bool,
    f: &Font,
    sf: &StringFormat,
) {
    let rad = scale(7.0, dpi);
    if active {
        if let Some(gp) = GraphicsPath::round_rect(rect, rad) {
            let gb = LinearGradientBrush::new_i(
                PointI::new(rect.x, rect.y),
                PointI::new(rect.right(), rect.bottom()),
                Color::argb(62, 245, 169, 66),
                Color::argb(44, 180, 142, 242),
            );
            let gp_pen = Pen::new(Color::argb(115, 245, 169, 66), 1.0);
            g.fill_path(&gb, &gp);
            g.draw_path(&gp_pen, &gp);
        }
    } else if hov {
        if let Some(gp) = GraphicsPath::round_rect(rect, rad) {
            let hb = SolidBrush::new(Color::argb(22, 255, 255, 255));
            g.fill_path(&hb, &gp);
        }
    }
    let tb = SolidBrush::new(if active {
        Color::rgb(255, 240, 205)
    } else {
        Color::rgb(158, 150, 182)
    });
    g.draw_string(label, f, &tb, RectF::from_rect(rect), sf);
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
                        app.check_if_desktop_count_changed_quietly();
                    }
                }
                TIMER_FSW_DEBOUNCE => {
                    let _ = KillTimer(hwnd, TIMER_FSW_DEBOUNCE);
                    if app.drag_idx.is_none() {
                        app.sync_with_explorer_and_save_cache();
                        app.append_new_items_to_baseline();
                        if app.is_open {
                            app.redraw_layered_surface(0);
                        }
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
                        app.redraw_layered_surface(0);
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
                            app.redraw_layered_surface(0);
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
                            app.quick_look = None;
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
            let _ = ReleaseCapture();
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
                            app.items[idx].phys_x = cx;
                            app.items[idx].phys_y = cy;
                            app.items[idx].hit_rect = app.compute_hit_rect(cx, cy);
                            let ppath = app.items[idx].parsing_path.clone();
                            app.redraw_layered_surface(0);
                            app.save_local_disk_cache();
                            app.queue_commit_positions(vec![(ppath, cx, cy)]);
                        }
                    }
                } else if app.cfg.single_click_launch {
                    app.launch_item_async(idx, false);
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
            with_app(|app| {
                if !app.is_open {
                    return;
                }
                if app.quick_look.is_some() {
                    app.quick_look = None;
                    app.redraw_layered_surface(0);
                    return;
                }
                let hit = app.hit_test(pt);
                if let Some(idx) = hit {
                    if is_shift_down() {
                        let ppath = app.items[idx].parsing_path.clone();
                        if !ppath.is_empty() && !ppath.starts_with("::") {
                            app.menu_open = true;
                            show_explorer_context_menu(hwnd, &ppath, screen_pt);
                            app.menu_open = false;
                            let _ = SetForegroundWindow(hwnd);
                            let _ = SetFocus(hwnd);
                            let _ = SetTimer(hwnd, TIMER_FSW_DEBOUNCE, 600, None);
                            return;
                        }
                    }
                }
                app.show_custom_context_menu(hit, screen_pt);
            });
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
                    app.toast_text = format!("Прозорість фону: {}%", pct);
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
                        app.quick_look = None;
                        app.redraw_layered_surface(0);
                    } else if let Some(target_idx) = app.selected_idx.or(app.hover_idx) {
                        app.selected_idx = Some(target_idx);
                        app.open_quick_look(target_idx);
                    }
                    return;
                }

                if vk == VK_ESCAPE.0 {
                    if app.quick_look.is_some() {
                        app.quick_look = None;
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
                    app.quick_look = None;
                    app.start_rename_selected();
                } else if vk == VK_DELETE.0 {
                    app.quick_look = None;
                    app.delete_selected_to_recycle_bin();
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
            return LRESULT(0);
        }
        WM_CHAR => {
            if let Some(ch) = char::from_u32(wparam.0 as u32) {
                if !ch.is_control() {
                    with_app(|app| {
                        if !app.is_open {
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
                        app.quick_look = None;
                        app.type_buffer.push(ch);
                        let _ = KillTimer(hwnd, TIMER_TYPE_RESET);
                        let _ = SetTimer(hwnd, TIMER_TYPE_RESET, 2400, None);
                        app.update_quick_search_match();
                        app.redraw_layered_surface(0);
                    });
                }
            }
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
                            if src_path.is_file() && !dest.exists() {
                                let _ = std::fs::copy(&src_path, &dest);
                            }
                        }
                    }
                }
            }
            DragFinish(hdrop);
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
                    app.theme = load_active_theme();
                    let acc = app.theme.accent1;
                    app.sensor.bmp_hover = render_sensor_bar(
                        app.sensor.bounds.width,
                        app.sensor.bounds.height,
                        SuiteTheme::with_alpha(acc, 215),
                        340,
                    );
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
                        with_app(|app| {
                            app.sync_with_explorer_and_save_cache();
                            if app.is_open {
                                app.redraw_layered_surface(0);
                            }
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
                            app.execute_menu_action(act);
                            app.render_menu();
                        }
                    }
                    "action" => {
                        let veil_hwnd = app.veil_hwnd;
                        app.close_context_menu();
                        if let Some(act) = clicked_act {
                            app.execute_menu_action(act);
                        }
                        if app.is_open {
                            let _ = SetForegroundWindow(veil_hwnd);
                            let _ = SetFocus(veil_hwnd);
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
            with_app(|app| {
                let veil = app.veil_hwnd;
                app.close_context_menu();
                if app.is_open {
                    let _ = SetForegroundWindow(veil);
                    let _ = SetFocus(veil);
                }
            });
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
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

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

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

        let sensor_w = 560;
        let sensor_h = 10;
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
            grid_origin_x: 44,
            grid_origin_y: 3,
            grid_step_x: 150,
            grid_step_y: 164,
            grid_cols: 19,
            grid_rows: 9,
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
            back_buffer: None,
            backdrop: FrostedBackdrop::new(),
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
            toast_text: String::new(),
            quick_look: None,
            ql_worker: QuickLookWorker::spawn(veil_hwnd, WM_APP_PREVIEW_READY),
            pending_commits: Vec::new(),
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
        if let Some(d) = user_desktop_dir() {
            spawn_dir_watcher(d, veil_hwnd.0 as isize, WM_APP_FS_CHANGED, false);
        }
        if let Some(d) = public_desktop_dir() {
            spawn_dir_watcher(d, veil_hwnd.0 as isize, WM_APP_FS_CHANGED, false);
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        VEIL_HWND_ATOMIC.store(0, Ordering::Relaxed);
        with_app(|app| {
            app.close_context_menu();
            for h in app.hooks.drain(..) {
                if !h.is_invalid() {
                    let _ = UnhookWinEvent(h);
                }
            }
            if !app.sensor.hwnd.0.is_null() {
                let _ = DestroyWindow(app.sensor.hwnd);
            }
        });
        APP.with(|cell| {
            *cell.borrow_mut() = None;
        });
    }
}
