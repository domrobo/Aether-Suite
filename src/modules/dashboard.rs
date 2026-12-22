//! Aether Control Center module (`AetherSuite.exe --module dashboard`).
//! Slide-in Liquid Glass top-right dashboard (Alt + S or top-right corner hover with fullscreen game/video guard)
//! featuring Ukrainian clock & live weather, week calendar, WinRT SMTC media controls, CPU/RAM/Battery ring gauges,
//! CoreAudio volume & WMI brightness sliders, quick actions, 6 themes, and Wallpaper Engine `scene.pkg` + Lock Screen sync.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

use windows::core::{HSTRING, PCWSTR};
use windows::Foundation::{AsyncActionCompletedHandler, AsyncStatus, IAsyncAction};
use windows::Storage::StorageFile;
use windows::System::UserProfile::LockScreen;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, UnregisterHotKey,
    HOT_KEY_MODIFIERS, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    KillTimer, LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassW, SetCursor,
    SetForegroundWindow, SetTimer, SetWindowPos, SetWindowsHookExW, ShowWindow, TranslateMessage,
    UnhookWindowsHookEx, HHOOK, HICON, HWND_BROADCAST, HWND_TOPMOST, IDC_ARROW, IDC_HAND, MSG,
    MSLLHOOKSTRUCT, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE,
    SW_SHOWNOACTIVATE, WH_MOUSE_LL, WM_ACTIVATE, WM_APP, WM_DESTROY, WM_DISPLAYCHANGE,
    WM_DPICHANGED, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN,
    WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::core::media_hub::{MediaCmd, MediaHub, MediaSubGuard};
use crate::core::render_cache::StaticLayerCache;
use crate::ecosystem::{
    apply_ecosystem_palette_sync, connect_wifi_network, disconnect_wifi, list_bluetooth_devices,
    list_wifi_networks, toggle_bt_device_audio, BtDevice, WifiNetwork,
};
use crate::gdip::{
    set_layered_bitmap, Bitmap, Color, Font, Graphics, GraphicsPath, LinearGradientBrush,
    PathGradientBrush, Pen, PointF, PointI, RectF, RectI, SolidBrush, StringFormat,
    COMBINE_MODE_INTERSECT, COMBINE_MODE_REPLACE, SMOOTHING_HIGH_QUALITY, STRING_ALIGN_CENTER,
    STRING_ALIGN_FAR, STRING_ALIGN_NEAR,
};
use crate::i18n::{day_full, month_full, month_short, tr, week_headers_mon0, Lang};
use crate::smtc::{wait_winrt_op, MediaSnapshot};
use crate::suite_ipc::{
    broadcast_msg, is_mutex_alive, is_suite_autostart_enabled, open_launcher_window,
    set_suite_autostart_enabled, DashboardConfig, SuiteConfig, ACT_MODULE_QUIT,
    MSG_DASHBOARD_ACTION, MSG_DASHBOARD_RELOAD, MSG_ISLAND_MANUAL_TRACK, MSG_SUITE_CONFIG_RELOAD,
    MSG_SUITE_QUIT_ALL, MSG_THEME_SYNC, MUTEX_LAUNCHER,
};
use crate::theme::{
    broadcast_theme_sync, build_adaptive_theme_from_bitmap, load_all_themes_with_adaptive,
    save_adaptive_theme, SuiteTheme,
};
use crate::sys_controls::{
    cycle_audio_output_device, fetch_weather_report, get_default_audio_device_name,
    get_laptop_brightness, get_master_volume, get_radios_state, lock_workstation,
    set_laptop_brightness, set_master_volume, suspend_system, toggle_master_mute, toggle_radio,
    RadioSnapshot, SystemTelemetry, WeatherReport,
};
use crate::tray::{show_tray_popup_menu, TrayIcon, TrayMenuEntry};
use crate::win_utils::{
    acquire_single_instance, add_months, any_mouse_button_down, apply_window_blur_clipped,
    cursor_pos, exe_dir, get_window_dpi_scale, is_fullscreen_game_or_video_active,
    month_calendar_grid, my_pictures_dir, primary_screen_bounds, reg_read_hkcu_string,
    register_window_message, resolve_target_monitor, scale, set_dpi_aware, shell_open_uri,
    spawn_dir_watcher, to_wide, unix_millis_stamp, FrostedBackdrop, LocalClock,
};

const HOTKEY_ID: i32 = 9077;
const WA_INACTIVE: usize = 0;

// Timers
const TIMER_ANIM: usize = 1;
const TIMER_LIVE: usize = 2;
const TIMER_WEATHER: usize = 3;
const TIMER_WE_POLL: usize = 4;
const TIMER_WP_DEBOUNCE: usize = 5;
const TIMER_CORNER_DWELL: usize = 6;

// Custom messages
const WM_APP_TRAY: u32 = WM_APP + 30;
const WM_APP_LIVE_DATA: u32 = WM_APP + 31;
const WM_APP_WEATHER: u32 = WM_APP + 32;
const WM_APP_ADAPTIVE_THEME: u32 = WM_APP + 33;
const WM_APP_WE_FS_EVENT: u32 = WM_APP + 34;
const WM_APP_OUTSIDE_CLICK: u32 = WM_APP + 35;
const WM_APP_MEDIA_HUB: u32 = WM_APP + 36;

type DashTheme = SuiteTheme;

#[derive(Clone, Copy, PartialEq, Eq)]
struct DashShellKey {
    width: i32,
    height: i32,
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

struct LiveSample {
    cpu_pct: i32,
    ram_pct: i32,
    bat_pct: i32,
    bat_charging: bool,
    vol_pct: i32,
    vol_muted: bool,
    bright_pct: Option<i32>,
    radios: RadioSnapshot,
    audio_device: String,
    wifi_list: Option<Vec<WifiNetwork>>,
    bt_list: Option<Vec<BtDevice>>,
}

enum WorkerCmd {
    Sample { read_brightness: bool },
    SetVol(i32),
    ToggleMute,
    SetBright(i32),
    ToggleWifi,
    ToggleBt,
    CycleAudio,
    ScanWifi,
    ConnectWifi { ssid: String, disconnect: bool },
    ScanBt,
    ToggleBtDev { address: u64, connect: bool },
}

#[allow(dead_code)]
struct HotZoneState {
    hwnd: HWND,
    bounds: RectI,
    hit_bmp: Option<Bitmap>,
    tracking_mouse: bool,
}

#[allow(dead_code)]
struct DashApp {
    hwnd: HWND,
    toggle_msg: u32,
    cfg_path: PathBuf,
    cfg: DashboardConfig,
    suite_cfg: SuiteConfig,
    themes: [DashTheme; 6],

    hot_zone: HotZoneState,
    _tray: Option<TrayIcon>,

    mon_index: usize,
    mon_bounds: RectI,
    mon_work_area: RectI,
    dpi: f32,
    pad: i32,
    card_w: i32,
    card_h: i32,
    width: i32,
    height: i32,
    open_x: i32,
    closed_x: i32,
    top_y: i32,

    is_open: bool,
    is_animating: bool,
    anim_opening: bool,
    anim_start: Instant,

    back_buffer: Option<Bitmap>,
    shell_cache: StaticLayerCache<DashShellKey>,
    backdrop_rev: u64,
    cover_bmp: Option<Bitmap>,
    cover_accent: Color,
    last_thumb_hash: u64,
    cover_dirty: bool,
    media: MediaSnapshot,
    _media_sub: Option<MediaSubGuard>,

    cpu_pct: i32,
    ram_pct: i32,
    bat_pct: i32,
    bat_charging: bool,

    vol_pct: i32,
    vol_muted: bool,
    bright_pct: i32,
    radios: RadioSnapshot,
    audio_device: String,

    weather: WeatherReport,
    forecast_expanded: bool,
    cal_expanded: bool,
    cal_year: i32,
    cal_month: i32,

    last_bright_write: Option<Instant>,
    eq_phase: f32,

    worker_tx: mpsc::Sender<WorkerCmd>,
    latest_live: Arc<Mutex<Option<LiveSample>>>,
    latest_weather: Arc<Mutex<Option<Option<WeatherReport>>>>,
    latest_adaptive: Arc<Mutex<Option<DashTheme>>>,

    r_weather_pill: RectI,
    r_cal_area: RectI,
    r_cal_prev: RectI,
    r_cal_next: RectI,
    r_prev: RectI,
    r_play: RectI,
    r_next: RectI,
    r_vol_icon: RectI,
    r_vol_track: RectI,
    r_bright_track: RectI,
    r_sys_toggles: [RectI; 3], // 0=Wi-Fi toggle, 1=BT toggle, 2=Audio output
    r_sys_expand: [RectI; 2],  // 0=Wi-Fi drawer chevron, 1=BT drawer chevron
    wifi_drawer_open: bool,
    bt_drawer_open: bool,
    wifi_networks: Vec<WifiNetwork>,
    bt_devices: Vec<BtDevice>,
    r_drawer_items: Vec<RectI>,
    r_drawer_settings: RectI,
    r_actions: [RectI; 4],
    r_themes: [RectI; 6],
    hover_id: i32,
    drag_slider: i32, // 0=none, 1=vol, 2=bright
    on_slider_hover: bool,
    tracking_mouse: bool,

    we_cfg_path: Option<PathBuf>,
    last_we_cfg_mtime: Option<SystemTime>,
    last_synced_wallpaper: Arc<Mutex<String>>,
    wp_sync_busy: Arc<Mutex<bool>>,

    mouse_hook: HHOOK,
    backdrop: FrostedBackdrop,
}

static DASH_HWND_ATOMIC: AtomicIsize = AtomicIsize::new(0);
static TOGGLE_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static RELOAD_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static SUITE_RELOAD_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static ACTION_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static QUIT_ALL_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static THEME_SYNC_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static USE_HAND_ATOMIC: AtomicBool = AtomicBool::new(false);
static LL_HOOK_ATOMIC: AtomicIsize = AtomicIsize::new(0);
static DASH_OPEN_ATOMIC: AtomicBool = AtomicBool::new(false);
static DRAG_SLIDER_ATOMIC: AtomicBool = AtomicBool::new(false);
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

fn make_tray_icon() -> Option<HICON> {
    let bmp = Bitmap::new_argb(32, 32)?;
    let g = Graphics::from_bitmap(&bmp)?;
    g.clear_transparent_and_setup();
    let bg = SolidBrush::new(Color::argb(245, 22, 28, 40));
    g.fill_ellipse_i(&bg, RectI::new(1, 1, 30, 30));
    let rim = Pen::new(Color::argb(240, 220, 240, 255), 2.2);
    g.draw_ellipse_i(&rim, RectI::new(3, 3, 26, 26));
    let dot = SolidBrush::new(Color::WHITE);
    g.fill_ellipse_i(&dot, RectI::new(9, 10, 6, 6));
    g.fill_ellipse_i(&dot, RectI::new(17, 10, 6, 6));
    g.fill_ellipse_i(&dot, RectI::new(9, 17, 6, 6));
    g.fill_ellipse_i(&dot, RectI::new(17, 17, 6, 6));
    bmp.to_hicon()
}

fn sample_accent(bmp: &Bitmap) -> Color {
    let mut r: i64 = 0;
    let mut g: i64 = 0;
    let mut b: i64 = 0;
    let mut c: i64 = 0;
    let step = (bmp.width() / 10).max(1);
    let mut y = 0;
    while y < bmp.height() {
        let mut x = 0;
        while x < bmp.width() {
            let px = bmp.get_pixel(x, y);
            let mx = px.r().max(px.g()).max(px.b());
            if mx >= 45 {
                r += px.r() as i64;
                g += px.g() as i64;
                b += px.b() as i64;
                c += 1;
            }
            x += step;
        }
        y += step;
    }
    if c == 0 {
        return Color::rgb(145, 200, 255);
    }
    Color::rgb(
        (r / c).clamp(90, 255) as u8,
        (g / c).clamp(90, 255) as u8,
        (b / c).clamp(100, 255) as u8,
    )
}

// --- Wallpaper Engine Auto-Sync & Lock Screen Updater ---

fn find_wallpaper_engine_dir() -> Option<PathBuf> {
    if let Some(inst) = reg_read_hkcu_string("Software\\WallpaperEngine", "installDirectory") {
        let p = PathBuf::from(&inst);
        if p.is_dir() {
            return Some(p);
        }
        // installDirectory sometimes points to wallpaper32.exe/wallpaper64.exe
        if let Some(parent) = p.parent() {
            if parent.join("config.json").exists() {
                return Some(parent.to_path_buf());
            }
        }
    }
    if let Some(sp) = reg_read_hkcu_string("Software\\Valve\\Steam", "SteamPath") {
        let cand = PathBuf::from(sp.replace('/', "\\"))
            .join("steamapps")
            .join("common")
            .join("wallpaper_engine");
        if cand.is_dir() {
            return Some(cand);
        }
    }
    let def = PathBuf::from(r"C:\Program Files (x86)\Steam\steamapps\common\wallpaper_engine");
    if def.is_dir() {
        Some(def)
    } else {
        None
    }
}

fn find_ascii_ci(haystack: &str, needle: &str, from: usize) -> Option<usize> {
    if from >= haystack.len() {
        return None;
    }
    let sub = &haystack[from..];
    let n_lower = needle.to_ascii_lowercase();
    sub.to_ascii_lowercase()
        .find(&n_lower)
        .map(|off| from + off)
}

fn read_active_wallpaper_file_from_config(cfg_path: &Path, monitor_idx: usize) -> Option<String> {
    let raw = std::fs::read_to_string(cfg_path).ok()?;
    let sw_idx = find_ascii_ci(&raw, "\"selectedwallpapers\"", 0).unwrap_or(0);
    let mon_key = format!("\"Monitor{}\"", monitor_idx);
    let mon_idx = find_ascii_ci(&raw, &mon_key, sw_idx)
        .or_else(|| find_ascii_ci(&raw, "\"Monitor0\"", sw_idx))?;
    let f_idx = find_ascii_ci(&raw, "\"file\"", mon_idx)?;
    let after_file = &raw[f_idx + 6..];
    let colon = after_file.find(':')?;
    let after_colon = &after_file[colon + 1..];
    let s1 = after_colon.find('"')?;
    let rest = &after_colon[s1 + 1..];

    // Parse JSON string handling escaped backslashes/slashes
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(ch) = chars.next() {
        if ch == '"' {
            break;
        }
        if ch == '\\' {
            if let Some(esc) = chars.next() {
                match esc {
                    '\\' | '/' => out.push('\\'),
                    '"' => out.push('"'),
                    other => out.push(other),
                }
            }
        } else if ch == '/' {
            out.push('\\');
        } else {
            out.push(ch);
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn extract_largest_image_from_pkg(pkg_path: &Path) -> Option<Bitmap> {
    let meta = std::fs::metadata(pkg_path).ok()?;
    let file_len = meta.len();
    if file_len <= 64 || file_len > 180 * 1024 * 1024 {
        return None;
    }
    let b = std::fs::read(pkg_path).ok()?;
    if b.len() < 32 {
        return None;
    }

    let mut best_offset: Option<usize> = None;
    let mut best_len: usize = 0;
    let mut best_pixels: i64 = 0;

    let mut i = 0usize;
    while i + 24 < b.len() {
        // PNG signature: 89 50 4E 47 0D 0A
        if b[i] == 0x89
            && b[i + 1] == 0x50
            && b[i + 2] == 0x4E
            && b[i + 3] == 0x47
            && b[i + 4] == 0x0D
            && b[i + 5] == 0x0A
        {
            let decl_len = if i >= 4 {
                i32::from_le_bytes([b[i - 4], b[i - 3], b[i - 2], b[i - 1]]) as isize
            } else {
                0
            };
            let mut len = 0usize;
            if decl_len > 64
                && i + (decl_len as usize) <= b.len()
                && b[i + (decl_len as usize) - 8] == 0x49
                && b[i + (decl_len as usize) - 7] == 0x45
            {
                len = decl_len as usize;
            } else {
                let mut j = i + 32;
                while j + 8 < b.len() {
                    if b[j] == 0x49
                        && b[j + 1] == 0x45
                        && b[j + 2] == 0x4E
                        && b[j + 3] == 0x44
                        && b[j + 4] == 0xAE
                    {
                        len = (j + 8) - i;
                        break;
                    }
                    j += 1;
                }
            }
            if len > 4096 && i + len <= b.len() {
                let w = u32::from_be_bytes([b[i + 16], b[i + 17], b[i + 18], b[i + 19]]) as i64;
                let h = u32::from_be_bytes([b[i + 20], b[i + 21], b[i + 22], b[i + 23]]) as i64;
                let px = w.saturating_mul(h);
                if w >= 400 && h >= 400 && px > best_pixels {
                    best_pixels = px;
                    best_offset = Some(i);
                    best_len = len;
                }
                i += len;
                continue;
            }
        } else if b[i] == 0xFF
            && b[i + 1] == 0xD8
            && b[i + 2] == 0xFF
            && (b[i + 3] == 0xE0 || b[i + 3] == 0xE1 || b[i + 3] == 0xDB)
        {
            let decl_len = if i >= 4 {
                i32::from_le_bytes([b[i - 4], b[i - 3], b[i - 2], b[i - 1]]) as isize
            } else {
                0
            };
            if decl_len > 4096 && i + (decl_len as usize) <= b.len() {
                let dlen = decl_len as usize;
                if let Some(probe) = Bitmap::from_bytes(&b[i..i + dlen]) {
                    let px = (probe.width() as i64) * (probe.height() as i64);
                    if probe.width() >= 400 && probe.height() >= 400 && px > best_pixels {
                        best_pixels = px;
                        best_offset = Some(i);
                        best_len = dlen;
                    }
                    i += dlen;
                    continue;
                }
            }
        }
        i += 1;
    }

    let off = best_offset?;
    Bitmap::from_bytes(&b[off..off + best_len])
}

fn read_project_preview_file(dir: &Path) -> Option<PathBuf> {
    let proj = dir.join("project.json");
    if let Ok(raw) = std::fs::read_to_string(&proj) {
        if let Some(p_idx) = find_ascii_ci(&raw, "\"preview\"", 0) {
            let after = &raw[p_idx + 9..];
            if let Some(colon) = after.find(':') {
                let after_colon = &after[colon + 1..];
                if let Some(q1) = after_colon.find('"') {
                    let rest = &after_colon[q1 + 1..];
                    if let Some(q2) = rest.find('"') {
                        let rel = rest[..q2].trim().replace('/', "\\");
                        if !rel.is_empty() {
                            let cand = dir.join(rel);
                            if cand.is_file() {
                                return Some(cand);
                            }
                        }
                    }
                }
            }
        }
    }
    for name in ["preview.jpg", "preview.png", "preview.jpeg", "preview.gif"] {
        let cand = dir.join(name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

/// Loads the final composited preview image for adaptive theme color extraction.
/// Wallpaper Engine's `preview.jpg`/`preview.gif` captures all shader/gradient/layer effects,
/// whereas raw `scene.pkg` textures may be single transparent foreground cutouts.
fn load_wallpaper_preview_bitmap(active_file: &str) -> Option<Bitmap> {
    let active_path = Path::new(active_file);
    let lower = active_file.to_lowercase();
    if active_path.is_file()
        && (lower.ends_with(".jpg") || lower.ends_with(".jpeg") || lower.ends_with(".png"))
    {
        if let Some(bmp) = Bitmap::from_file(active_path) {
            return Some(bmp);
        }
    }
    if let Some(d) = active_path.parent() {
        if d.is_dir() {
            if let Some(prev) = read_project_preview_file(d) {
                if let Some(bmp) = Bitmap::from_file(&prev) {
                    return Some(bmp);
                }
            }
        }
    }
    None
}

fn load_best_wallpaper_bitmap(active_file: &str) -> Option<Bitmap> {
    let active_path = Path::new(active_file);
    let dir = active_path.parent();
    let lower = active_file.to_lowercase();

    let pkg_path = if lower.ends_with(".pkg") {
        Some(active_path.to_path_buf())
    } else {
        dir.map(|d| d.join("scene.pkg"))
    };

    if let Some(ref pkg) = pkg_path {
        if pkg.is_file() {
            if let Some(bmp) = extract_largest_image_from_pkg(pkg) {
                return Some(bmp);
            }
        }
    }

    if active_path.is_file()
        && (lower.ends_with(".jpg") || lower.ends_with(".jpeg") || lower.ends_with(".png"))
    {
        if let Some(bmp) = Bitmap::from_file(active_path) {
            return Some(bmp);
        }
    }

    if let Some(d) = dir {
        if d.is_dir() {
            let mut best_img: Option<PathBuf> = None;
            let mut best_len: u64 = 0;
            if let Ok(entries) = std::fs::read_dir(d) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if !p.is_file() {
                        continue;
                    }
                    let ext = p
                        .extension()
                        .map(|e| e.to_string_lossy().to_lowercase())
                        .unwrap_or_default();
                    if matches!(ext.as_str(), "jpg" | "jpeg" | "png") {
                        let len = entry.metadata().map(|m| m.len()).unwrap_or(0);
                        if len > best_len {
                            best_len = len;
                            best_img = Some(p);
                        }
                    }
                }
            }
            if best_img.is_none() {
                let gif = d.join("preview.gif");
                if gif.is_file() {
                    best_img = Some(gif);
                }
            }
            if let Some(img) = best_img {
                return Bitmap::from_file(&img);
            }
        }
    }
    None
}

fn wait_winrt_action(act: IAsyncAction, timeout_ms: u64) {
    if act.Status().ok() == Some(AsyncStatus::Completed) {
        return;
    }
    let pair = Arc::new((Mutex::new(false), Condvar::new()));
    let pair2 = Arc::clone(&pair);
    let _ = act.SetCompleted(&AsyncActionCompletedHandler::new(move |_, _| {
        if let Ok(mut d) = pair2.0.lock() {
            *d = true;
            pair2.1.notify_all();
        }
        Ok(())
    }));
    if act.Status().ok() == Some(AsyncStatus::Completed) {
        return;
    }
    if let Ok(guard) = pair.0.lock() {
        let _ = pair
            .1
            .wait_timeout_while(guard, Duration::from_millis(timeout_ms), |d| !*d);
    };
}

fn save_and_apply_lock_screen_bitmap(bmp: &Bitmap) {
    let Some(pics) = my_pictures_dir() else {
        return;
    };
    let ls_dir = pics.join("AetherLockScreen");
    let _ = std::fs::create_dir_all(&ls_dir);
    let out_path = ls_dir.join(format!("lockscreen_{}.jpg", unix_millis_stamp()));

    let mon = primary_screen_bounds();
    let target_w = mon.width.max(1920);
    let target_h = mon.height.max(1080);

    let Some(wide) = Bitmap::new_rgb24(target_w, target_h) else {
        return;
    };
    if let Some(g) = Graphics::from_bitmap(&wide) {
        g.clear_transparent_and_setup();
        g.set_smoothing(SMOOTHING_HIGH_QUALITY);
        let sc = (target_w as f64 / bmp.width().max(1) as f64)
            .max(target_h as f64 / bmp.height().max(1) as f64);
        let dw = (bmp.width() as f64 * sc).round() as i32;
        let dh = (bmp.height() as f64 * sc).round() as i32;
        let dx = (target_w - dw) / 2;
        let dy = (target_h - dh) / 2;
        g.draw_image_rect(bmp, RectI::new(dx, dy, dw, dh));
    }
    if !wide.save_jpeg(&out_path) {
        return;
    }

    if let Ok(entries) = std::fs::read_dir(&ls_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p != out_path {
                if let Some(name) = p.file_name().map(|n| n.to_string_lossy()) {
                    if name.starts_with("lockscreen_") && name.ends_with(".jpg") {
                        let _ = std::fs::remove_file(&p);
                    }
                }
            }
        }
    }

    let path_str = out_path.to_string_lossy().into_owned();
    if let Ok(op) = StorageFile::GetFileFromPathAsync(&HSTRING::from(path_str)) {
        if let Some(sf) = wait_winrt_op(op, 5000) {
            if let Ok(act) = LockScreen::SetImageFileAsync(&sf) {
                wait_winrt_action(act, 6000);
            }
        }
    }
}

impl DashApp {
    fn s(&self, v: f32) -> i32 {
        scale(v, self.dpi)
    }

    fn current_theme(&self) -> DashTheme {
        let idx = self.cfg.theme_index.min(self.themes.len() - 1);
        self.themes[idx].clone()
    }

    fn load_config(&mut self) {
        if let Ok(raw) = std::fs::read_to_string(&self.cfg_path) {
            if let Ok(mut c) = serde_json::from_str::<DashboardConfig>(&raw) {
                c.theme_index = c.theme_index.min(self.themes.len() - 1);
                self.cfg = c;
                return;
            }
        }
        self.cfg = DashboardConfig::default();
    }

    fn save_config(&self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.cfg) {
            let _ = std::fs::write(&self.cfg_path, json);
        }
    }

    fn apply_blur_now(&self) {
        let card = RectI::new(self.pad, self.pad, self.card_w, self.card_h);
        apply_window_blur_clipped(
            self.hwnd,
            self.suite_cfg.acrylic_blur_enabled,
            true,
            self.suite_cfg.acrylic_blur_opacity,
            Some((card, self.s(24.0))),
        );
    }

    fn lang(&self) -> Lang {
        self.suite_cfg.lang()
    }

    fn apply_suite_settings(&mut self) {
        let prev_lang = self.suite_cfg.language.clone();
        self.suite_cfg = SuiteConfig::load();
        self.cfg = DashboardConfig::load();
        unsafe {
            let _ = UnregisterHotKey(self.hwnd, HOTKEY_ID);
            let hk = self.suite_cfg.hotkey_dashboard;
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
        if prev_lang != self.suite_cfg.language {
            self.spawn_weather_fetch();
        }
        self.spawn_wallpaper_sync();
        if self.is_open && !self.is_animating {
            self.render_dashboard(self.open_x);
        }
    }

    fn recalc_dimensions(&mut self) {
        self.pad = self.s(16.0);
        self.card_w = self.s(374.0);
        let mut ch = self.s(84.0);
        if self.cfg.show_weather_pill && self.forecast_expanded && !self.weather.forecast.is_empty()
        {
            ch += self.s(82.0);
        }
        for blk in &self.cfg.blocks {
            if !blk.enabled {
                continue;
            }
            ch += match blk.id.as_str() {
                "calendar" => {
                    if self.cal_expanded {
                        self.s(186.0)
                    } else {
                        self.s(64.0)
                    }
                }
                "media" => self.s(106.0),
                "telemetry" => self.s(96.0),
                "sliders" => self.s(96.0),
                "toggles" => {
                    let mut h = self.s(44.0);
                    if self.wifi_drawer_open || self.bt_drawer_open {
                        h += self.s(154.0);
                    }
                    h
                }
                "actions" => self.s(76.0),
                "themes" => self.s(30.0),
                _ => 0,
            };
        }
        let max_ch = (self.mon_work_area.height - self.s(28.0)).max(self.s(340.0));
        self.card_h = ch.clamp(self.s(140.0), max_ch);
        self.width = self.card_w + self.pad * 2;
        self.height = self.card_h + self.pad * 2;
        self.open_x = self.mon_work_area.right() - self.card_w - self.pad - self.s(14.0);
        self.closed_x = self.mon_bounds.right() + self.s(12.0);
        self.top_y = self.mon_work_area.top() + self.s(12.0) - self.pad;
        CARD_L_ATOMIC.store(self.open_x + self.pad, Ordering::Relaxed);
        CARD_T_ATOMIC.store(self.top_y + self.pad, Ordering::Relaxed);
        CARD_R_ATOMIC.store(self.open_x + self.pad + self.card_w, Ordering::Relaxed);
        CARD_B_ATOMIC.store(self.top_y + self.pad + self.card_h, Ordering::Relaxed);
        self.back_buffer = None;
        self.apply_blur_now();
    }

    fn refresh_monitor_layout(&mut self) {
        let mon = resolve_target_monitor(self.suite_cfg.target_monitor);
        self.mon_index = mon.index;
        self.mon_bounds = mon.bounds;
        self.mon_work_area = mon.work_area;
        self.dpi = mon.dpi_scale;
        self.recalc_dimensions();

        let hz_w = 18;
        let hz_h = 14;
        self.hot_zone.bounds = RectI::new(mon.bounds.right() - hz_w, mon.bounds.y, hz_w, hz_h);
        if !self.hot_zone.hwnd.0.is_null() {
            if let Some(ref b) = self.hot_zone.hit_bmp {
                set_layered_bitmap(
                    self.hot_zone.hwnd,
                    b,
                    self.hot_zone.bounds.x,
                    self.hot_zone.bounds.y,
                );
            }
        }
    }

    fn resize_and_redraw_open(&mut self) {
        self.recalc_dimensions();
        if self.is_open && !self.is_animating {
            self.render_dashboard(self.open_x);
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    self.open_x,
                    self.top_y,
                    self.width,
                    self.height,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
        }
    }

    fn select_theme(&mut self, idx: usize) {
        self.cfg.theme_index = idx.min(self.themes.len() - 1);
        self.save_config();
        broadcast_theme_sync();
        if self.is_open && !self.is_animating {
            self.render_dashboard(self.open_x);
        }
    }

    fn request_live_sample(&self) {
        let read_brightness = self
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
        let manual_city = self.cfg.weather_city.clone();
        let lang = self.lang();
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
        let Some(cfg_path) = self.we_cfg_path.clone() else {
            return;
        };
        if let Ok(mut busy) = self.wp_sync_busy.lock() {
            if *busy {
                return;
            }
            *busy = true;
        }
        let busy_flag = Arc::clone(&self.wp_sync_busy);
        let last_wp = Arc::clone(&self.last_synced_wallpaper);
        let adaptive_slot = Arc::clone(&self.latest_adaptive);
        let hwnd_val = self.hwnd.0 as isize;
        let mon_idx = self.mon_index;
        let sync_win = self.suite_cfg.sync_windows_accent;
        let sync_term = self.suite_cfg.sync_terminal_palette;
        let sync_vsc = self.suite_cfg.sync_vscode_palette;

        std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            if let Some(active_file) = read_active_wallpaper_file_from_config(&cfg_path, mon_idx) {
                let changed = if let Ok(mut prev) = last_wp.lock() {
                    let diff = !prev.eq_ignore_ascii_case(&active_file);
                    *prev = active_file.clone();
                    diff
                } else {
                    false
                };

                let theme_bmp = load_wallpaper_preview_bitmap(&active_file)
                    .or_else(|| load_best_wallpaper_bitmap(&active_file));
                if let Some(bmp) = theme_bmp {
                    let adaptive = build_adaptive_theme_from_bitmap(&bmp);
                    let accent = adaptive.accent1;
                    save_adaptive_theme(&adaptive);
                    if let Ok(mut slot) = adaptive_slot.lock() {
                        *slot = Some(adaptive);
                    }
                    let target = HWND(hwnd_val as *mut std::ffi::c_void);
                    unsafe {
                        let _ = PostMessageW(target, WM_APP_ADAPTIVE_THEME, WPARAM(0), LPARAM(0));
                    }
                    broadcast_theme_sync();
                    if changed {
                        let lock_bmp = load_best_wallpaper_bitmap(&active_file).unwrap_or(bmp);
                        save_and_apply_lock_screen_bitmap(&lock_bmp);
                    }
                    if sync_win || sync_term || sync_vsc {
                        apply_ecosystem_palette_sync(accent, sync_win, sync_term, sync_vsc);
                    }
                }
            }
            if let Ok(mut b) = busy_flag.lock() {
                *b = false;
            }
        });
    }

    fn update_cover(&mut self, bytes: Option<&[u8]>) {
        self.cover_bmp = None;
        self.cover_accent = Color::rgb(145, 200, 255);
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
                &res_crop_target(&raw, sz),
                RectI::new(0, 0, sz, sz),
                RectI::new((raw.width() - m) / 2, (raw.height() - m) / 2, m, m),
            );
        }
        self.cover_accent = sample_accent(&res);
        self.cover_bmp = Some(res);
    }

    // --- Outside-Click Hook ---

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

    // --- Open / Close Animation ---

    fn toggle_open(&mut self) {
        if self.is_open {
            self.slide_close();
        } else {
            self.slide_open();
        }
    }

    fn slide_open(&mut self) {
        if self.is_open && !self.is_animating {
            return;
        }
        self.refresh_monitor_layout();
        if !self.is_open {
            self.backdrop.capture_monitor(self.mon_bounds);
            self.backdrop_rev = self.backdrop_rev.wrapping_add(1);
        }
        if self.cover_dirty {
            let tb = self.media.thumb_bytes.clone();
            self.update_cover(tb.as_deref());
            self.cover_dirty = false;
        }

        let (v, m) = get_master_volume();
        self.vol_pct = v;
        self.vol_muted = m;
        self.request_live_sample();

        self.render_dashboard(self.closed_x);
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                self.closed_x,
                self.top_y,
                self.width,
                self.height,
                SWP_SHOWWINDOW,
            );
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(self.hwnd);
            let _ = SetTimer(self.hwnd, TIMER_ANIM, 7, None);
            let _ = SetTimer(self.hwnd, TIMER_LIVE, 950, None);
        }

        self.is_open = true;
        DASH_OPEN_ATOMIC.store(true, Ordering::Relaxed);
        self.anim_opening = true;
        self.anim_start = Instant::now();
        self.is_animating = true;
        self.install_outside_click_hook();
    }

    fn slide_close(&mut self) {
        if !self.is_open {
            return;
        }
        self.is_open = false;
        DASH_OPEN_ATOMIC.store(false, Ordering::Relaxed);
        DRAG_SLIDER_ATOMIC.store(false, Ordering::Relaxed);
        self.anim_opening = false;
        self.drag_slider = 0;
        self.hover_id = 0;
        self.remove_outside_click_hook();
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_LIVE);
            let _ = SetTimer(self.hwnd, TIMER_ANIM, 7, None);
        }
        self.anim_start = Instant::now();
        self.is_animating = true;
    }

    fn on_anim_tick(&mut self) {
        let dur = if self.anim_opening { 165.0 } else { 125.0 };
        let t = ((self.anim_start.elapsed().as_secs_f64() * 1000.0) / dur).min(1.0);
        let cur_x = if self.anim_opening {
            let inv = 1.0 - t;
            let eased = 1.0 - (inv * inv * inv * inv);
            (self.closed_x as f64 + ((self.open_x - self.closed_x) as f64) * eased).round() as i32
        } else {
            let eased = t * t * t;
            (self.open_x as f64 + ((self.closed_x - self.open_x) as f64) * eased).round() as i32
        };

        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND::default(),
                cur_x,
                self.top_y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }

        if t >= 1.0 {
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_ANIM);
            }
            self.is_animating = false;
            if !self.anim_opening {
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                }
                self.back_buffer = None;
            }
        }
    }

    // --- Liquid Glass Dashboard Rendering ---

    fn render_dashboard(&mut self, win_x: i32) {
        if self.hwnd.0.is_null() {
            return;
        }
        let need_new = match &self.back_buffer {
            Some(b) => b.width() != self.width || b.height() != self.height,
            None => true,
        };
        if need_new {
            self.back_buffer = Bitmap::new(self.width, self.height);
        }

        let card = RectI::new(self.pad, self.pad, self.card_w, self.card_h);
        let rad = self.s(24.0);
        let th = self.current_theme();
        let blur_x = if self.suite_cfg.acrylic_blur_enabled {
            win_x + self.pad
        } else {
            0
        };
        let blur_y = if self.suite_cfg.acrylic_blur_enabled {
            self.top_y + self.pad
        } else {
            0
        };
        let shell_key = DashShellKey {
            width: self.width,
            height: self.height,
            blur_enabled: self.suite_cfg.acrylic_blur_enabled,
            blur_opacity: self.suite_cfg.acrylic_blur_opacity,
            blur_x,
            blur_y,
            backdrop_rev: self.backdrop_rev,
            is_liquid_glass: th.is_liquid_glass,
            bg_top: th.bg_top.0,
            bg_bot: th.bg_bot.0,
            rim_top: th.rim_top.0,
            rim_mid: th.rim_mid.0,
            rim_bot: th.rim_bot.0,
            cover_accent: self.cover_accent.0,
        };

        let dpi = self.dpi;
        let blur_on = self.suite_cfg.acrylic_blur_enabled;
        let blur_op = self.suite_cfg.acrylic_blur_opacity;
        let acc = self.cover_accent;
        let backdrop_ref = &mut self.backdrop;
        let th_s = th.clone();
        let w = self.width;
        let h = self.height;

        let shell_bmp = self.shell_cache.get_or_rebuild(shell_key, w, h, |sg| {
            for i in (1..=4).rev() {
                let sp = scale(i as f32 * 2.8, dpi);
                let sr = RectI::new(
                    card.x - sp / 2,
                    card.y + scale(i as f32 * 1.4, dpi),
                    card.width + sp,
                    card.height + sp / 2,
                );
                if let Some(p) = GraphicsPath::round_rect(sr, rad + sp / 2) {
                    let sb = SolidBrush::new(Color::argb(20, 3, 6, 14));
                    sg.fill_path(&sb, &p);
                }
            }

            if let Some(card_path) = GraphicsPath::round_rect(card, rad) {
                sg.set_clip_path(&card_path, COMBINE_MODE_REPLACE);

                // Pixel-perfect rounded Frosted Glass backdrop blur
                let mut drew_blur = false;
                if blur_on {
                    let screen_card = RectI::new(blur_x, blur_y, card.width, card.height);
                    drew_blur = backdrop_ref.draw_aligned(sg, card, screen_card, blur_op);
                }

                let (bg_top, bg_bot) = if drew_blur {
                    let at = ((th_s.bg_top.a() as f32 * 0.64).round() as u8).max(40);
                    let ab = ((th_s.bg_bot.a() as f32 * 0.64).round() as u8).max(52);
                    (
                        Color::argb(at, th_s.bg_top.r(), th_s.bg_top.g(), th_s.bg_top.b()),
                        Color::argb(ab, th_s.bg_bot.r(), th_s.bg_bot.g(), th_s.bg_bot.b()),
                    )
                } else {
                    (th_s.bg_top, th_s.bg_bot)
                };
                let scrim = LinearGradientBrush::new_i(
                    PointI::new(card.x, card.y),
                    PointI::new(card.right(), card.bottom()),
                    bg_top,
                    bg_bot,
                );
                sg.fill_rect_i(&scrim, card);

                // Album-art chromatic glow near middle
                if let Some(gp) = GraphicsPath::ellipse(
                    card.x - scale(40.0, dpi),
                    card.y + scale(90.0, dpi),
                    scale(280.0, dpi),
                    scale(220.0, dpi),
                ) {
                    let ca = if th_s.is_liquid_glass { 46 } else { 36 };
                    if let Some(pgb) = PathGradientBrush::from_path(
                        &gp,
                        Color::argb(ca, acc.r(), acc.g(), acc.b()),
                        Color::argb(0, acc.r(), acc.g(), acc.b()),
                    ) {
                        sg.fill_path(&pgb, &gp);
                    }
                }

                // Liquid Glass dome specular gradient
                let top_sheen_a: u8 = if th_s.is_liquid_glass { 64 } else { 26 };
                let bot_sheen_a: u8 = if th_s.is_liquid_glass { 26 } else { 10 };
                let l_grad = LinearGradientBrush::new_i(
                    PointI::new(card.x, card.y),
                    PointI::new(card.x, card.bottom()),
                    Color::argb(top_sheen_a, 255, 255, 255),
                    Color::argb(bot_sheen_a, 210, 235, 255),
                );
                l_grad.set_blend(
                    &[
                        Color::argb(top_sheen_a, 255, 255, 255),
                        Color::argb(top_sheen_a / 4, 240, 248, 255),
                        Color::argb(bot_sheen_a / 3, 220, 238, 255),
                        Color::argb(bot_sheen_a, 215, 236, 255),
                    ],
                    &[0.0, 0.22, 0.78, 1.0],
                );
                sg.fill_rect_i(&l_grad, card);

                if th_s.is_liquid_glass {
                    let gloss = RectI::new(
                        card.x + scale(14.0, dpi),
                        card.y + scale(2.0, dpi),
                        card.width - scale(28.0, dpi),
                        scale(24.0, dpi),
                    );
                    if let Some(gp) = GraphicsPath::round_rect(gloss, scale(12.0, dpi)) {
                        let gb = LinearGradientBrush::new_i(
                            PointI::new(gloss.x, gloss.y),
                            PointI::new(gloss.x, gloss.bottom()),
                            Color::argb(58, 255, 255, 255),
                            Color::argb(0, 255, 255, 255),
                        );
                        sg.fill_path(&gb, &gp);
                    }
                }

                sg.reset_clip();

                let rim = LinearGradientBrush::new_i(
                    PointI::new(card.x, card.y),
                    PointI::new(card.right(), card.bottom()),
                    th_s.rim_top,
                    th_s.rim_bot,
                );
                rim.set_blend(
                    &[th_s.rim_top, th_s.rim_mid, th_s.rim_mid, th_s.rim_bot],
                    &[0.0, 0.35, 0.65, 1.0],
                );
                let p = Pen::from_brush(&rim, (1.35 * dpi).max(1.0));
                sg.draw_path(&p, &card_path);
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

                // --- MODULES (Dynamic Block Builder Order & Visibility) ---
                self.r_weather_pill = RectI::empty();
                self.r_cal_area = RectI::empty();
                self.r_cal_prev = RectI::empty();
                self.r_cal_next = RectI::empty();
                self.r_prev = RectI::empty();
                self.r_play = RectI::empty();
                self.r_next = RectI::empty();
                self.r_vol_icon = RectI::empty();
                self.r_vol_track = RectI::empty();
                self.r_bright_track = RectI::empty();
                self.r_sys_toggles = [RectI::empty(); 3];
                self.r_sys_expand = [RectI::empty(); 2];
                self.r_drawer_items.clear();
                self.r_drawer_settings = RectI::empty();
                self.r_actions = [RectI::empty(); 4];
                self.r_themes = [RectI::empty(); 6];

                let mx = card.x + self.s(16.0);
                let mw = card.width - self.s(32.0);
                let mut y = card.y + self.s(16.0);

                self.draw_header_and_weather(&g, &th, mx, y, mw);
                y += self.s(54.0);

                if self.cfg.show_weather_pill
                    && self.forecast_expanded
                    && !self.weather.forecast.is_empty()
                {
                    self.draw_forecast_card(&g, &th, RectI::new(mx, y, mw, self.s(74.0)));
                    y += self.s(82.0);
                }

                let blocks = self.cfg.blocks.clone();
                for blk in &blocks {
                    if !blk.enabled {
                        continue;
                    }
                    match blk.id.as_str() {
                        "calendar" => {
                            if self.cal_expanded {
                                let cal_h = self.s(176.0);
                                self.draw_month_calendar(&g, &th, RectI::new(mx, y, mw, cal_h));
                                y += cal_h + self.s(10.0);
                            } else {
                                self.draw_week_calendar(&g, &th, RectI::new(mx, y, mw, self.s(54.0)));
                                y += self.s(64.0);
                            }
                        }
                        "media" => {
                            self.draw_media_card(&g, &th, RectI::new(mx, y, mw, self.s(96.0)));
                            y += self.s(106.0);
                        }
                        "telemetry" => {
                            self.draw_system_gauges(&g, &th, RectI::new(mx, y, mw, self.s(86.0)));
                            y += self.s(96.0);
                        }
                        "sliders" => {
                            self.draw_sliders_card(&g, &th, RectI::new(mx, y, mw, self.s(88.0)));
                            y += self.s(96.0);
                        }
                        "toggles" => {
                            self.draw_sys_toggles_row(&g, &th, RectI::new(mx, y, mw, self.s(36.0)));
                            y += self.s(44.0);
                            if self.wifi_drawer_open {
                                let dh = self.s(146.0);
                                self.draw_wifi_drawer(&g, &th, RectI::new(mx, y, mw, dh));
                                y += dh + self.s(8.0);
                            } else if self.bt_drawer_open {
                                let dh = self.s(146.0);
                                self.draw_bt_drawer(&g, &th, RectI::new(mx, y, mw, dh));
                                y += dh + self.s(8.0);
                            }
                        }
                        "actions" => {
                            self.draw_quick_actions(&g, RectI::new(mx, y, mw, self.s(68.0)));
                            y += self.s(76.0);
                        }
                        "themes" => {
                            self.draw_theme_bar(&g, &th, RectI::new(mx, y, mw, self.s(26.0)));
                            y += self.s(30.0);
                        }
                        _ => {}
                    }
                }

                g.reset_clip();
            }
        }

        set_layered_bitmap(self.hwnd, &bmp, win_x, self.top_y);
        self.back_buffer = Some(bmp);
    }

    fn draw_sub_glass(&self, g: &Graphics, th: &DashTheme, r: RectI, rad: i32) {
        if let Some(p) = GraphicsPath::round_rect(r, rad) {
            let b = LinearGradientBrush::new_i(
                PointI::new(r.x, r.y),
                PointI::new(r.x, r.bottom()),
                th.sub_top,
                th.sub_bot,
            );
            g.fill_path(&b, &p);
            let rim = LinearGradientBrush::new_i(
                PointI::new(r.x, r.y),
                PointI::new(r.right(), r.bottom()),
                th.sub_rim,
                Color::argb(28, th.sub_rim.r(), th.sub_rim.g(), th.sub_rim.b()),
            );
            let pen = Pen::from_brush(&rim, 1.0);
            g.draw_path(&pen, &p);
        }
    }

    fn draw_header_and_weather(&mut self, g: &Graphics, th: &DashTheme, x: i32, y: i32, w: i32) {
        let clock = LocalClock::now();
        let f_time = Font::new("Segoe UI Light", 21.0);
        let f_date = Font::new("Segoe UI", 8.5);
        let f_weath = Font::new("Segoe UI Semibold", 8.0);
        let wb = SolidBrush::new(Color::WHITE);
        let sub_b = SolidBrush::new(Color::argb(205, 224, 238, 255));
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, false);
        let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, true);

        g.draw_string(
            &clock.hh_mm(),
            &f_time,
            &wb,
            RectF::new(
                x as f32,
                (y - self.s(4.0)) as f32,
                self.s(130.0) as f32,
                self.s(34.0) as f32,
            ),
            &sf_l,
        );
        let lang = self.lang();
        let date_str = format!(
            "{}, {} {}",
            day_full(lang, clock.day_of_week as usize),
            clock.day,
            month_short(lang, clock.month as usize)
        );
        g.draw_string(
            &date_str,
            &f_date,
            &sub_b,
            RectF::new(
                (x + self.s(2.0)) as f32,
                (y + self.s(30.0)) as f32,
                self.s(165.0) as f32,
                self.s(18.0) as f32,
            ),
            &sf_l,
        );

        if !self.cfg.show_weather_pill {
            return;
        }
        let wp = RectI::new(
            x + w - self.s(166.0),
            y + self.s(6.0),
            self.s(166.0),
            self.s(30.0),
        );
        self.r_weather_pill = wp;
        self.draw_sub_glass(g, th, wp, self.s(15.0));
        if self.hover_id == 30 {
            if let Some(hp) = GraphicsPath::round_rect(wp, self.s(15.0)) {
                let hb = SolidBrush::new(Color::argb(32, 255, 255, 255));
                g.fill_path(&hb, &hp);
            }
        }
        let ico_r = RectI::new(wp.x + self.s(8.0), wp.y + self.s(5.0), self.s(20.0), self.s(20.0));
        let fe = Font::new("Segoe UI Symbol", 10.5);
        g.draw_string(&self.weather.emoji, &fe, &wb, RectF::from_rect(ico_r), &sf_c);
        let chevron = if self.weather.forecast.is_empty() {
            ""
        } else if self.forecast_expanded {
            " ▴"
        } else {
            " ▾"
        };
        g.draw_string(
            &format!("{}{}", self.weather.summary, chevron),
            &f_weath,
            &wb,
            RectF::new(
                (ico_r.right() + self.s(3.0)) as f32,
                wp.y as f32,
                (wp.right() - ico_r.right() - self.s(10.0)) as f32,
                wp.height as f32,
            ),
            &sf_l,
        );
    }

    fn draw_forecast_card(&self, g: &Graphics, th: &DashTheme, r: RectI) {
        self.draw_sub_glass(g, th, r, self.s(14.0));
        let f_hdr = Font::new("Segoe UI Semibold", 7.4);
        let f_day = Font::new("Segoe UI Semibold", 7.6);
        let f_val = Font::new("Segoe UI", 7.2);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);
        let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, true);
        let wb = SolidBrush::new(Color::WHITE);
        let sub = SolidBrush::new(th.text_sub);

        let lang = self.lang();
        let title = if self.weather.city.is_empty() {
            tr(
                lang,
                "Прогноз на 3 дні (Open-Meteo)",
                "3-Day Forecast (Open-Meteo)",
            )
            .to_string()
        } else {
            format!(
                "{} • {}",
                self.weather.city,
                tr(lang, "Прогноз на 3 дні", "3-Day Forecast")
            )
        };
        g.draw_string(
            &title,
            &f_hdr,
            &sub,
            RectF::new(
                (r.x + self.s(12.0)) as f32,
                (r.y + self.s(4.0)) as f32,
                (r.width - self.s(24.0)) as f32,
                self.s(15.0) as f32,
            ),
            &sf_l,
        );

        let n = self.weather.forecast.len().min(3);
        if n == 0 {
            return;
        }
        let col_w = (r.width - self.s(16.0)) / (n as i32);
        for (i, (day_lbl, em, desc)) in self.weather.forecast.iter().take(3).enumerate() {
            let cx = r.x + self.s(8.0) + (i as i32) * col_w;
            g.draw_string(
                day_lbl,
                &f_day,
                &wb,
                RectF::new(cx as f32, (r.y + self.s(20.0)) as f32, col_w as f32, self.s(14.0) as f32),
                &sf_c,
            );
            let er = RectI::new(cx + (col_w - self.s(18.0)) / 2, r.y + self.s(34.0), self.s(18.0), self.s(18.0));
            let f_em = Font::new("Segoe UI Symbol", 10.0);
            g.draw_string(em, &f_em, &wb, RectF::from_rect(er), &sf_c);
            g.draw_string(
                desc,
                &f_val,
                &sub,
                RectF::new(cx as f32, (r.y + self.s(54.0)) as f32, col_w as f32, self.s(15.0) as f32),
                &sf_c,
            );
        }
    }

    fn draw_week_calendar(&mut self, g: &Graphics, th: &DashTheme, r: RectI) {
        self.r_cal_area = r;
        self.r_cal_prev = RectI::empty();
        self.r_cal_next = RectI::empty();
        self.draw_sub_glass(g, th, r, self.s(14.0));
        if self.hover_id == 31 {
            if let Some(hp) = GraphicsPath::round_rect(r, self.s(14.0)) {
                let hb = SolidBrush::new(Color::argb(20, 255, 255, 255));
                g.fill_path(&hb, &hp);
            }
        }
        let days = LocalClock::now().week_days_mon_to_sun();
        let short_days = week_headers_mon0(self.lang());

        let col_w = (r.width - self.s(12.0)) / 7;
        let f_dow = Font::new("Segoe UI", 7.4);
        let f_day = Font::new("Segoe UI Semibold", 9.0);
        let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);

        for (i, &(day_num, is_today)) in days.iter().enumerate() {
            let cx = r.x + self.s(6.0) + (i as i32) * col_w;
            let cell = RectI::new(
                cx + self.s(2.0),
                r.y + self.s(5.0),
                col_w - self.s(4.0),
                r.height - self.s(10.0),
            );

            if is_today {
                if let Some(tp) = GraphicsPath::round_rect(cell, self.s(10.0)) {
                    let tb = LinearGradientBrush::new_i(
                        PointI::new(cell.x, cell.y),
                        PointI::new(cell.x, cell.bottom()),
                        Color::argb(115, 255, 255, 255),
                        Color::argb(48, 200, 230, 255),
                    );
                    let tpen = Pen::new(Color::argb(190, 255, 255, 255), 1.0);
                    g.fill_path(&tb, &tp);
                    g.draw_path(&tpen, &tp);
                }
            }

            let db = SolidBrush::new(if is_today {
                Color::WHITE
            } else {
                Color::argb(165, 210, 228, 250)
            });
            g.draw_string(
                short_days[i],
                &f_dow,
                &db,
                RectF::new(
                    cell.x as f32,
                    (cell.y + self.s(3.0)) as f32,
                    cell.width as f32,
                    self.s(15.0) as f32,
                ),
                &sf_c,
            );
            let nb = SolidBrush::new(if is_today {
                Color::WHITE
            } else {
                Color::argb(230, 238, 250, 255)
            });
            g.draw_string(
                &day_num.to_string(),
                &f_day,
                &nb,
                RectF::new(
                    cell.x as f32,
                    (cell.y + self.s(18.0)) as f32,
                    cell.width as f32,
                    self.s(22.0) as f32,
                ),
                &sf_c,
            );
        }
    }

    fn draw_month_calendar(&mut self, g: &Graphics, th: &DashTheme, r: RectI) {
        self.draw_sub_glass(g, th, r, self.s(14.0));
        let short_days = week_headers_mon0(self.lang());

        let hdr_h = self.s(26.0);
        let nav_w = self.s(28.0);
        self.r_cal_prev = RectI::new(r.x + self.s(8.0), r.y + self.s(4.0), nav_w, hdr_h - self.s(4.0));
        self.r_cal_next = RectI::new(r.right() - self.s(8.0) - nav_w, r.y + self.s(4.0), nav_w, hdr_h - self.s(4.0));
        self.r_cal_area = RectI::new(
            self.r_cal_prev.right() + self.s(4.0),
            r.y + self.s(4.0),
            self.r_cal_next.left() - self.r_cal_prev.right() - self.s(8.0),
            hdr_h - self.s(4.0),
        );

        let f_hdr = Font::new("Segoe UI Semibold", 8.6);
        let f_dow = Font::new("Segoe UI Semibold", 7.2);
        let f_day = Font::new("Segoe UI", 8.0);
        let f_day_b = Font::new("Segoe UI Semibold", 8.2);
        let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);
        let wb = SolidBrush::new(Color::WHITE);
        let sub = SolidBrush::new(th.text_sub);
        let dim = SolidBrush::new(Color::argb(95, 200, 218, 240));

        for (btn_id, br, lbl) in [(32, self.r_cal_prev, "‹"), (33, self.r_cal_next, "›")] {
            if self.hover_id == btn_id {
                if let Some(p) = GraphicsPath::round_rect(br, self.s(7.0)) {
                    let hb = SolidBrush::new(Color::argb(46, 255, 255, 255));
                    g.fill_path(&hb, &p);
                }
            }
            g.draw_string(lbl, &f_hdr, &wb, RectF::from_rect(br), &sf_c);
        }

        if self.hover_id == 31 {
            if let Some(p) = GraphicsPath::round_rect(self.r_cal_area, self.s(7.0)) {
                let hb = SolidBrush::new(Color::argb(30, 255, 255, 255));
                g.fill_path(&hb, &p);
            }
        }
        let title = format!(
            "{} {} ▴",
            month_full(self.lang(), self.cal_month as usize),
            self.cal_year
        );
        g.draw_string(&title, &f_hdr, &wb, RectF::from_rect(self.r_cal_area), &sf_c);

        let col_w = (r.width - self.s(14.0)) / 7;
        let dow_y = r.y + hdr_h + self.s(2.0);
        for (i, &lbl) in short_days.iter().enumerate() {
            let cx = r.x + self.s(7.0) + (i as i32) * col_w;
            g.draw_string(
                lbl,
                &f_dow,
                &sub,
                RectF::new(cx as f32, dow_y as f32, col_w as f32, self.s(15.0) as f32),
                &sf_c,
            );
        }

        let cells = month_calendar_grid(self.cal_year, self.cal_month);
        let grid_top = dow_y + self.s(16.0);
        let row_h = ((r.bottom() - grid_top - self.s(6.0)) / 6).max(self.s(18.0));
        for (idx, &(d, in_month, is_today)) in cells.iter().enumerate() {
            let row = (idx / 7) as i32;
            let col = (idx % 7) as i32;
            let cx = r.x + self.s(7.0) + col * col_w;
            let cy = grid_top + row * row_h;
            let cr = RectI::new(cx + self.s(4.0), cy + self.s(1.0), col_w - self.s(8.0), row_h - self.s(2.0));
            if is_today {
                if let Some(tp) = GraphicsPath::round_rect(cr, self.s(7.0)) {
                    let tb = LinearGradientBrush::new_i(
                        PointI::new(cr.x, cr.y),
                        PointI::new(cr.right(), cr.bottom()),
                        th.accent1,
                        th.accent2,
                    );
                    g.fill_path(&tb, &tp);
                }
            }
            let br_txt = if is_today {
                &wb
            } else if in_month {
                &wb
            } else {
                &dim
            };
            g.draw_string(
                &d.to_string(),
                if is_today { &f_day_b } else { &f_day },
                br_txt,
                RectF::from_rect(cr),
                &sf_c,
            );
        }
    }

    fn draw_media_card(&mut self, g: &Graphics, th: &DashTheme, r: RectI) {
        self.draw_sub_glass(g, th, r, self.s(16.0));

        let art_sz = self.s(58.0);
        let art_r = RectI::new(r.x + self.s(12.0), r.y + self.s(14.0), art_sz, art_sz);
        if let Some(ap) = GraphicsPath::round_rect(art_r, self.s(11.0)) {
            let saved = g.save();
            g.set_clip_path(&ap, COMBINE_MODE_INTERSECT);
            if let Some(ref bmp) = self.cover_bmp {
                g.draw_image_rect(bmp, art_r);
            } else {
                let fb = LinearGradientBrush::new_i(
                    PointI::new(art_r.x, art_r.y),
                    PointI::new(art_r.right(), art_r.bottom()),
                    Color::argb(80, 255, 255, 255),
                    Color::argb(24, 195, 225, 255),
                );
                g.fill_rect_i(&fb, art_r);
                let fn_sym = Font::new("Segoe UI Symbol", 18.0);
                let nb = SolidBrush::new(Color::WHITE);
                let sf = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);
                g.draw_string("♫", &fn_sym, &nb, RectF::from_rect(art_r), &sf);
            }
            g.restore(saved);
            let bp = Pen::new(Color::argb(130, 255, 255, 255), 1.0);
            g.draw_path(&bp, &ap);
        }

        let ix = art_r.right() + self.s(12.0);
        let iw = r.right() - ix - self.s(12.0);
        let f_t = Font::new("Segoe UI Semibold", 9.6);
        let f_a = Font::new("Segoe UI", 8.2);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);
        let tb = SolidBrush::new(Color::WHITE);
        g.draw_string(
            &self.media.title,
            &f_t,
            &tb,
            RectF::new(
                ix as f32,
                (r.y + self.s(12.0)) as f32,
                iw as f32,
                self.s(20.0) as f32,
            ),
            &sf_l,
        );
        let ab = SolidBrush::new(Color::argb(195, 220, 236, 255));
        g.draw_string(
            &self.media.artist,
            &f_a,
            &ab,
            RectF::new(
                ix as f32,
                (r.y + self.s(31.0)) as f32,
                iw as f32,
                self.s(16.0) as f32,
            ),
            &sf_l,
        );

        let cy = r.y + self.s(50.0);
        let b_sz = self.s(24.0);
        let p_sz = self.s(28.0);
        self.r_prev = RectI::new(ix, cy + self.s(2.0), b_sz, b_sz);
        self.r_play = RectI::new(self.r_prev.right() + self.s(8.0), cy, p_sz, p_sz);
        self.r_next = RectI::new(
            self.r_play.right() + self.s(8.0),
            cy + self.s(2.0),
            b_sz,
            b_sz,
        );

        self.draw_media_skip(g, self.r_prev, false, self.hover_id == 1);
        self.draw_media_play_orb(g, self.r_play, self.media.is_playing, self.hover_id == 2);
        self.draw_media_skip(g, self.r_next, true, self.hover_id == 3);

        let bar_h = self.s(3.5).max(2);
        let bar = RectI::new(
            r.x + self.s(12.0),
            r.bottom() - self.s(10.0),
            r.width - self.s(24.0),
            bar_h,
        );
        if let Some(tp) = GraphicsPath::round_rect(bar, self.s(2.0)) {
            let tr_b = SolidBrush::new(Color::argb(45, 255, 255, 255));
            g.fill_path(&tr_b, &tp);
        }
        if self.media.duration_sec > 1.0 {
            let frac = (self.media.live_position_sec() / self.media.duration_sec).clamp(0.0, 1.0);
            if frac > 0.01 {
                let fw = ((bar.width as f64 * frac).round() as i32).max(bar.height);
                if let Some(fp) =
                    GraphicsPath::round_rect(RectI::new(bar.x, bar.y, fw, bar.height), self.s(2.0))
                {
                    let fb = SolidBrush::new(Color::argb(240, 255, 255, 255));
                    g.fill_path(&fb, &fp);
                }
            }
        }
    }

    fn draw_media_play_orb(&self, g: &Graphics, r: RectI, playing: bool, hov: bool) {
        let bg = LinearGradientBrush::new_i(
            PointI::new(r.x, r.y),
            PointI::new(r.x, r.bottom()),
            Color::argb(if hov { 135 } else { 95 }, 255, 255, 255),
            Color::argb(if hov { 65 } else { 38 }, 200, 230, 255),
        );
        g.fill_ellipse_i(&bg, r);
        let rim = Pen::new(Color::argb(215, 255, 255, 255), 1.1);
        g.draw_ellipse_i(&rim, r);

        let b = SolidBrush::new(Color::WHITE);
        let cx = r.x + r.width / 2;
        let cy = r.y + r.height / 2;
        if playing {
            let bw = self.s(2.8).max(2);
            let bh = self.s(9.5).max(4);
            let gap = self.s(1.4).max(1);
            g.fill_rect_i(&b, RectI::new(cx - bw - gap, cy - bh / 2, bw, bh));
            g.fill_rect_i(&b, RectI::new(cx + gap, cy - bh / 2, bw, bh));
        } else {
            let cxf = cx as f32;
            let cyf = cy as f32;
            let d = self.dpi;
            let tri = [
                PointF::new(cxf - 2.8 * d, cyf - 4.8 * d),
                PointF::new(cxf + 5.0 * d, cyf),
                PointF::new(cxf - 2.8 * d, cyf + 4.8 * d),
            ];
            g.fill_polygon(&b, &tri);
        }
    }

    fn draw_media_skip(&self, g: &Graphics, r: RectI, next: bool, hov: bool) {
        if hov {
            let hb = SolidBrush::new(Color::argb(48, 255, 255, 255));
            g.fill_ellipse_i(&hb, r);
        }
        let cx = (r.x + r.width / 2) as f32;
        let cy = (r.y + r.height / 2) as f32;
        let d = self.dpi;
        let b = SolidBrush::new(if hov {
            Color::WHITE
        } else {
            Color::argb(220, 235, 248, 255)
        });
        if next {
            let tri = [
                PointF::new(cx - 4.2 * d, cy - 4.0 * d),
                PointF::new(cx + 2.2 * d, cy),
                PointF::new(cx - 4.2 * d, cy + 4.0 * d),
            ];
            g.fill_polygon(&b, &tri);
            g.fill_rect_f(&b, RectF::new(cx + 2.8 * d, cy - 4.0 * d, 1.8 * d, 8.0 * d));
        } else {
            let tri = [
                PointF::new(cx + 4.2 * d, cy - 4.0 * d),
                PointF::new(cx - 2.2 * d, cy),
                PointF::new(cx + 4.2 * d, cy + 4.0 * d),
            ];
            g.fill_polygon(&b, &tri);
            g.fill_rect_f(&b, RectF::new(cx - 4.6 * d, cy - 4.0 * d, 1.8 * d, 8.0 * d));
        }
    }

    fn draw_system_gauges(&self, g: &Graphics, th: &DashTheme, r: RectI) {
        let gap = self.s(10.0);
        let cw = (r.width - gap * 2) / 3;
        self.draw_single_gauge(
            g,
            th,
            RectI::new(r.x, r.y, cw, r.height),
            "CPU",
            self.cpu_pct,
            th.cpu_col,
        );
        self.draw_single_gauge(
            g,
            th,
            RectI::new(r.x + cw + gap, r.y, cw, r.height),
            "RAM",
            self.ram_pct,
            th.ram_col,
        );
        self.draw_single_gauge(
            g,
            th,
            RectI::new(r.x + (cw + gap) * 2, r.y, r.width - (cw + gap) * 2, r.height),
            if self.bat_charging {
                tr(self.lang(), "⚡ БАТ", "⚡ BAT")
            } else {
                tr(self.lang(), "БАТАРЕЯ", "BATTERY")
            },
            self.bat_pct,
            th.bat_col,
        );
    }

    fn draw_single_gauge(
        &self,
        g: &Graphics,
        th: &DashTheme,
        r: RectI,
        label: &str,
        pct: i32,
        arc_col: Color,
    ) {
        self.draw_sub_glass(g, th, r, self.s(14.0));
        let ring_sz = self.s(46.0);
        let ring_r = RectI::new(r.x + (r.width - ring_sz) / 2, r.y + self.s(10.0), ring_sz, ring_sz);

        let stroke_w = (4.2 * self.dpi).max(2.0);
        let bg_pen = Pen::new(Color::argb(40, 255, 255, 255), stroke_w);
        g.draw_arc(&bg_pen, ring_r, 0.0, 360.0);

        let sweep = ((pct as f32 / 100.0) * 360.0).max(4.0);
        let fg_pen = Pen::new(arc_col, stroke_w);
        fg_pen.set_round_caps();
        g.draw_arc(&fg_pen, ring_r, -90.0, sweep);

        let f_val = Font::new("Segoe UI Semibold", 8.5);
        let f_lbl = Font::new("Segoe UI", 7.4);
        let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);
        let vb = SolidBrush::new(Color::WHITE);
        g.draw_string(
            &format!("{}%", pct),
            &f_val,
            &vb,
            RectF::from_rect(ring_r),
            &sf_c,
        );
        let lb = SolidBrush::new(Color::argb(195, 220, 236, 255));
        g.draw_string(
            label,
            &f_lbl,
            &lb,
            RectF::new(
                r.x as f32,
                (ring_r.bottom() + self.s(6.0)) as f32,
                r.width as f32,
                self.s(16.0) as f32,
            ),
            &sf_c,
        );
    }

    fn draw_sliders_card(&mut self, g: &Graphics, th: &DashTheme, r: RectI) {
        self.draw_sub_glass(g, th, r, self.s(16.0));
        let pad_x = self.s(14.0);
        let row_h = r.height / 2;

        let vr = RectI::new(
            r.x + pad_x,
            r.y + self.s(6.0),
            r.width - pad_x * 2,
            row_h - self.s(8.0),
        );
        self.r_vol_icon = RectI::new(vr.x, vr.y, self.s(26.0), vr.height);
        self.r_vol_track = RectI::new(
            vr.x + self.s(32.0),
            vr.y + (vr.height - self.s(8.0)) / 2,
            vr.width - self.s(74.0),
            self.s(8.0),
        );
        self.draw_slider_row(
            g,
            th,
            vr,
            if self.vol_muted { "🔇" } else { "🔊" },
            self.vol_pct,
            self.r_vol_track,
            self.hover_id == 4,
        );

        let br = RectI::new(
            r.x + pad_x,
            r.y + row_h + self.s(2.0),
            r.width - pad_x * 2,
            row_h - self.s(8.0),
        );
        self.r_bright_track = RectI::new(
            br.x + self.s(32.0),
            br.y + (br.height - self.s(8.0)) / 2,
            br.width - self.s(74.0),
            self.s(8.0),
        );
        self.draw_slider_row(g, th, br, "☀", self.bright_pct, self.r_bright_track, false);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_slider_row(
        &self,
        g: &Graphics,
        th: &DashTheme,
        row_r: RectI,
        glyph: &str,
        pct: i32,
        track: RectI,
        icon_hov: bool,
    ) {
        let f_g = Font::new("Segoe UI Symbol", 10.5);
        let f_p = Font::new("Segoe UI Semibold", 8.2);
        let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);
        let sf_r = StringFormat::new(STRING_ALIGN_FAR, STRING_ALIGN_CENTER, true, false);

        if icon_hov {
            let hb = SolidBrush::new(Color::argb(42, 255, 255, 255));
            g.fill_ellipse_i(
                &hb,
                RectI::new(row_r.x, row_r.y + self.s(2.0), self.s(24.0), self.s(24.0)),
            );
        }
        let gb = SolidBrush::new(Color::WHITE);
        g.draw_string(
            glyph,
            &f_g,
            &gb,
            RectF::new(
                row_r.x as f32,
                row_r.y as f32,
                self.s(24.0) as f32,
                row_r.height as f32,
            ),
            &sf_c,
        );

        if let Some(tp) = GraphicsPath::round_rect(track, track.height / 2) {
            let tb = SolidBrush::new(Color::argb(46, 255, 255, 255));
            g.fill_path(&tb, &tp);
        }

        let fw = ((track.width as f64 * (pct as f64 / 100.0)).round() as i32).max(track.height);
        let fr = RectI::new(track.x, track.y, fw, track.height);
        if let Some(fp) = GraphicsPath::round_rect(fr, track.height / 2) {
            let fb = LinearGradientBrush::new_i(
                PointI::new(track.x, track.y),
                PointI::new(track.right(), track.y),
                th.accent1,
                th.accent2,
            );
            g.fill_path(&fb, &fp);
        }

        let td = self.s(14.0);
        let tx =
            track.x + (((track.width - td) as f64 * (pct as f64 / 100.0)).round() as i32);
        let tr = RectI::new(tx, track.y + (track.height - td) / 2, td, td);
        let th_b = SolidBrush::new(Color::WHITE);
        let tp_pen = Pen::new(Color::argb(140, 180, 220, 255), 1.2);
        g.fill_ellipse_i(&th_b, tr);
        g.draw_ellipse_i(&tp_pen, tr);

        let pb = SolidBrush::new(Color::argb(225, 235, 248, 255));
        g.draw_string(
            &format!("{}%", pct),
            &f_p,
            &pb,
            RectF::new(
                (track.right() + self.s(4.0)) as f32,
                row_r.y as f32,
                self.s(36.0) as f32,
                row_r.height as f32,
            ),
            &sf_r,
        );
    }

    fn draw_sys_toggles_row(&mut self, g: &Graphics, th: &DashTheme, r: RectI) {
        let gap = self.s(7.0);
        let w_wifi = self.s(102.0);
        let bt_bat_badge = self
            .bt_devices
            .iter()
            .find(|d| d.connected && d.battery_pct.is_some())
            .and_then(|d| d.battery_pct);
        let w_bt = if bt_bat_badge.is_some() {
            self.s(110.0)
        } else {
            self.s(94.0)
        };
        let w_audio = (r.width - w_wifi - w_bt - gap * 2).max(self.s(86.0));
        let bt_lbl = match bt_bat_badge {
            Some(p) => format!("BT {}%", p),
            None => "BT".to_string(),
        };

        let pills = [
            (
                RectI::new(r.x, r.y, w_wifi, r.height),
                "📶",
                "Wi-Fi".to_string(),
                self.radios.wifi_on,
                40,
                true,
                self.wifi_drawer_open,
            ),
            (
                RectI::new(r.x + w_wifi + gap, r.y, w_bt, r.height),
                "ᛒ",
                bt_lbl,
                self.radios.bt_on,
                41,
                true,
                self.bt_drawer_open,
            ),
            (
                RectI::new(r.x + w_wifi + w_bt + gap * 2, r.y, w_audio, r.height),
                "🎧",
                self.audio_device.clone(),
                false,
                42,
                false,
                false,
            ),
        ];

        let f_lbl = Font::new("Segoe UI Semibold", 7.6);
        let f_sym = Font::new("Segoe UI Symbol", 9.2);
        let f_chev = Font::new("Segoe UI Semibold", 8.2);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);
        let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);

        for (i, (pr, glyph, lbl, active, hid, expandable, expanded)) in pills.iter().enumerate() {
            let exp_w = if *expandable { self.s(24.0) } else { 0 };
            let toggle_r = RectI::new(pr.x, pr.y, pr.width - exp_w, pr.height);
            self.r_sys_toggles[i] = toggle_r;
            if *expandable {
                self.r_sys_expand[i] = RectI::new(pr.right() - exp_w, pr.y, exp_w, pr.height);
            }
            let hov_tog = self.hover_id == *hid;
            let hov_exp = *expandable && self.hover_id == (43 + i as i32);
            let hov = hov_tog || hov_exp;

            if let Some(p) = GraphicsPath::round_rect(*pr, self.s(12.0)) {
                if *active || *expanded {
                    let bg = LinearGradientBrush::new_i(
                        PointI::new(pr.x, pr.y),
                        PointI::new(pr.right(), pr.bottom()),
                        Color::argb(if hov { 155 } else { 125 }, th.accent1.r(), th.accent1.g(), th.accent1.b()),
                        Color::argb(if hov { 115 } else { 80 }, th.accent2.r(), th.accent2.g(), th.accent2.b()),
                    );
                    g.fill_path(&bg, &p);
                    let rim = Pen::new(Color::argb(195, 255, 255, 255), 1.0);
                    g.draw_path(&rim, &p);
                } else {
                    let bg = LinearGradientBrush::new_i(
                        PointI::new(pr.x, pr.y),
                        PointI::new(pr.x, pr.bottom()),
                        Color::argb(if hov { 72 } else { 36 }, 255, 255, 255),
                        Color::argb(if hov { 34 } else { 14 }, 200, 228, 255),
                    );
                    g.fill_path(&bg, &p);
                    let rim = Pen::new(Color::argb(if hov { 165 } else { 78 }, 255, 255, 255), 1.0);
                    g.draw_path(&rim, &p);
                }
            }

            let ico_r = RectI::new(
                pr.x + self.s(7.0),
                pr.y + (pr.height - self.s(18.0)) / 2,
                self.s(16.0),
                self.s(18.0),
            );
            let sb = SolidBrush::new(if *active || *expanded {
                Color::WHITE
            } else {
                Color::argb(232, 235, 246, 255)
            });
            g.draw_string(glyph, &f_sym, &sb, RectF::from_rect(ico_r), &sf_c);
            let tb = SolidBrush::new(if *active || *expanded {
                Color::WHITE
            } else {
                Color::argb(232, 235, 246, 255)
            });
            g.draw_string(
                lbl,
                &f_lbl,
                &tb,
                RectF::new(
                    (ico_r.right() + self.s(3.0)) as f32,
                    pr.y as f32,
                    (toggle_r.right() - ico_r.right() - self.s(5.0)) as f32,
                    pr.height as f32,
                ),
                &sf_l,
            );

            if *expandable {
                let div_x = pr.right() - exp_w;
                let div_pen = Pen::new(Color::argb(75, 255, 255, 255), 1.0);
                g.draw_line(
                    &div_pen,
                    div_x as f32,
                    (pr.y + self.s(7.0)) as f32,
                    div_x as f32,
                    (pr.bottom() - self.s(7.0)) as f32,
                );
                let exp_r = self.r_sys_expand[i];
                if hov_exp {
                    if let Some(ep) = GraphicsPath::round_rect(
                        RectI::new(exp_r.x + 2, exp_r.y + 2, exp_r.width - 4, exp_r.height - 4),
                        self.s(8.0),
                    ) {
                        let eb = SolidBrush::new(Color::argb(46, 255, 255, 255));
                        g.fill_path(&eb, &ep);
                    }
                }
                let chev = if *expanded { "▴" } else { "›" };
                g.draw_string(chev, &f_chev, &tb, RectF::from_rect(exp_r), &sf_c);
            }
        }
    }

    fn draw_wifi_drawer(&mut self, g: &Graphics, th: &DashTheme, r: RectI) {
        self.draw_sub_glass(g, th, r, self.s(14.0));
        let lang = self.lang();
        let f_hdr = Font::new("Segoe UI Semibold", 7.6);
        let f_item = Font::new("Segoe UI Semibold", 7.8);
        let f_sub = Font::new("Segoe UI", 7.2);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);
        let sf_r = StringFormat::new(STRING_ALIGN_FAR, STRING_ALIGN_CENTER, true, false);
        let wb = SolidBrush::new(Color::WHITE);
        let sub = SolidBrush::new(th.text_sub);

        let hdr_r = RectI::new(r.x + self.s(10.0), r.y + self.s(5.0), r.width - self.s(20.0), self.s(16.0));
        g.draw_string(
            tr(lang, "Доступні мережі Wi-Fi", "Available Wi-Fi Networks"),
            &f_hdr,
            &sub,
            RectF::from_rect(hdr_r),
            &sf_l,
        );

        let row_h = self.s(22.0);
        let mut ry = r.y + self.s(24.0);
        let max_rows = 4;
        if self.wifi_networks.is_empty() {
            g.draw_string(
                tr(lang, "Мереж не знайдено або Wi-Fi вимкнено", "No networks found or Wi-Fi is off"),
                &f_sub,
                &sub,
                RectF::new(
                    (r.x + self.s(10.0)) as f32,
                    (ry + self.s(18.0)) as f32,
                    (r.width - self.s(20.0)) as f32,
                    self.s(22.0) as f32,
                ),
                &sf_l,
            );
        } else {
            let count = self.wifi_networks.len().min(max_rows);
            for i in 0..count {
                let net = &self.wifi_networks[i];
                let rr = RectI::new(r.x + self.s(8.0), ry, r.width - self.s(16.0), row_h);
                self.r_drawer_items.push(rr);
                let hov = self.hover_id == (60 + i as i32);
                if net.connected || hov {
                    if let Some(p) = GraphicsPath::round_rect(rr, self.s(8.0)) {
                        let bg = SolidBrush::new(if net.connected {
                            Color::argb(if hov { 95 } else { 68 }, th.accent1.r(), th.accent1.g(), th.accent1.b())
                        } else {
                            Color::argb(38, 255, 255, 255)
                        });
                        g.fill_path(&bg, &p);
                    }
                }
                let lock = if net.secured { "🔒 " } else { "" };
                let title = format!("{}{}", lock, net.ssid);
                g.draw_string(
                    &title,
                    &f_item,
                    &wb,
                    RectF::new(
                        (rr.x + self.s(8.0)) as f32,
                        rr.y as f32,
                        (rr.width - self.s(82.0)) as f32,
                        rr.height as f32,
                    ),
                    &sf_l,
                );
                let status = if net.connected {
                    format!("● {}%", net.signal_pct)
                } else {
                    format!("{}%", net.signal_pct)
                };
                g.draw_string(
                    &status,
                    &f_sub,
                    if net.connected { &wb } else { &sub },
                    RectF::new(
                        (rr.right() - self.s(72.0)) as f32,
                        rr.y as f32,
                        self.s(64.0) as f32,
                        rr.height as f32,
                    ),
                    &sf_r,
                );
                ry += row_h + self.s(2.0);
            }
        }

        let foot_r = RectI::new(
            r.x + self.s(8.0),
            r.bottom() - self.s(24.0),
            r.width - self.s(16.0),
            self.s(19.0),
        );
        self.r_drawer_settings = foot_r;
        if self.hover_id == 79 {
            if let Some(p) = GraphicsPath::round_rect(foot_r, self.s(7.0)) {
                let hb = SolidBrush::new(Color::argb(36, 255, 255, 255));
                g.fill_path(&hb, &p);
            }
        }
        g.draw_string(
            tr(lang, "Усі налаштування Wi-Fi ↗", "All Wi-Fi Settings ↗"),
            &f_sub,
            &sub,
            RectF::new(
                (foot_r.x + self.s(8.0)) as f32,
                foot_r.y as f32,
                (foot_r.width - self.s(16.0)) as f32,
                foot_r.height as f32,
            ),
            &sf_l,
        );
    }

    fn draw_bt_drawer(&mut self, g: &Graphics, th: &DashTheme, r: RectI) {
        self.draw_sub_glass(g, th, r, self.s(14.0));
        let lang = self.lang();
        let f_hdr = Font::new("Segoe UI Semibold", 7.6);
        let f_item = Font::new("Segoe UI Semibold", 7.8);
        let f_sub = Font::new("Segoe UI", 7.2);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);
        let sf_r = StringFormat::new(STRING_ALIGN_FAR, STRING_ALIGN_CENTER, true, false);
        let wb = SolidBrush::new(Color::WHITE);
        let sub = SolidBrush::new(th.text_sub);

        let hdr_r = RectI::new(r.x + self.s(10.0), r.y + self.s(5.0), r.width - self.s(20.0), self.s(16.0));
        g.draw_string(
            tr(lang, "Пристрої Bluetooth та батарея", "Bluetooth Devices & Battery"),
            &f_hdr,
            &sub,
            RectF::from_rect(hdr_r),
            &sf_l,
        );

        let row_h = self.s(22.0);
        let mut ry = r.y + self.s(24.0);
        let max_rows = 4;
        if self.bt_devices.is_empty() {
            g.draw_string(
                tr(lang, "Спарених пристроїв не знайдено", "No paired Bluetooth devices found"),
                &f_sub,
                &sub,
                RectF::new(
                    (r.x + self.s(10.0)) as f32,
                    (ry + self.s(18.0)) as f32,
                    (r.width - self.s(20.0)) as f32,
                    self.s(22.0) as f32,
                ),
                &sf_l,
            );
        } else {
            let count = self.bt_devices.len().min(max_rows);
            for i in 0..count {
                let dev = &self.bt_devices[i];
                let rr = RectI::new(r.x + self.s(8.0), ry, r.width - self.s(16.0), row_h);
                self.r_drawer_items.push(rr);
                let hov = self.hover_id == (60 + i as i32);
                if dev.connected || hov {
                    if let Some(p) = GraphicsPath::round_rect(rr, self.s(8.0)) {
                        let bg = SolidBrush::new(if dev.connected {
                            Color::argb(if hov { 95 } else { 68 }, th.accent1.r(), th.accent1.g(), th.accent1.b())
                        } else {
                            Color::argb(38, 255, 255, 255)
                        });
                        g.fill_path(&bg, &p);
                    }
                }
                g.draw_string(
                    &dev.name,
                    &f_item,
                    &wb,
                    RectF::new(
                        (rr.x + self.s(8.0)) as f32,
                        rr.y as f32,
                        (rr.width - self.s(104.0)) as f32,
                        rr.height as f32,
                    ),
                    &sf_l,
                );
                let status = match (dev.connected, dev.battery_pct) {
                    (true, Some(p)) => format!("● ⚡ {}%", p),
                    (true, None) => tr(lang, "● Підкл.", "● Connected").to_string(),
                    (false, Some(p)) => format!("⚡ {}%", p),
                    (false, None) => tr(lang, "Спарено", "Paired").to_string(),
                };
                g.draw_string(
                    &status,
                    &f_sub,
                    if dev.connected { &wb } else { &sub },
                    RectF::new(
                        (rr.right() - self.s(96.0)) as f32,
                        rr.y as f32,
                        self.s(88.0) as f32,
                        rr.height as f32,
                    ),
                    &sf_r,
                );
                ry += row_h + self.s(2.0);
            }
        }

        let foot_r = RectI::new(
            r.x + self.s(8.0),
            r.bottom() - self.s(24.0),
            r.width - self.s(16.0),
            self.s(19.0),
        );
        self.r_drawer_settings = foot_r;
        if self.hover_id == 79 {
            if let Some(p) = GraphicsPath::round_rect(foot_r, self.s(7.0)) {
                let hb = SolidBrush::new(Color::argb(36, 255, 255, 255));
                g.fill_path(&hb, &p);
            }
        }
        g.draw_string(
            tr(lang, "Усі пристрої Bluetooth ↗", "All Bluetooth Settings ↗"),
            &f_sub,
            &sub,
            RectF::new(
                (foot_r.x + self.s(8.0)) as f32,
                foot_r.y as f32,
                (foot_r.width - self.s(16.0)) as f32,
                foot_r.height as f32,
            ),
            &sf_l,
        );
    }

    fn draw_quick_actions(&mut self, g: &Graphics, r: RectI) {
        const GLYPHS: [&str; 4] = ["✂", "⊞", "🔒", "☾"];
        let lang = self.lang();
        let labels: [&str; 4] = [
            tr(lang, "Скрин", "Snip"),
            tr(lang, "Стіл 2.0", "Desk 2.0"),
            tr(lang, "Блок", "Lock"),
            tr(lang, "Сон", "Sleep"),
        ];
        let gap = self.s(9.0);
        let tw = (r.width - gap * 3) / 4;

        let f_g = Font::new("Segoe UI Symbol", 13.5);
        let f_l = Font::new("Segoe UI", 7.8);
        let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);
        let gb = SolidBrush::new(Color::WHITE);
        let lb = SolidBrush::new(Color::argb(220, 232, 246, 255));

        for i in 0..4 {
            let tile = RectI::new(r.x + (i as i32) * (tw + gap), r.y, tw, r.height);
            self.r_actions[i] = tile;
            let hov = self.hover_id == (10 + i as i32);

            if let Some(tp) = GraphicsPath::round_rect(tile, self.s(14.0)) {
                let bg = LinearGradientBrush::new_i(
                    PointI::new(tile.x, tile.y),
                    PointI::new(tile.x, tile.bottom()),
                    Color::argb(if hov { 82 } else { 38 }, 255, 255, 255),
                    Color::argb(if hov { 38 } else { 16 }, 200, 228, 255),
                );
                g.fill_path(&bg, &tp);
                let rim = Pen::new(Color::argb(if hov { 190 } else { 88 }, 255, 255, 255), 1.1);
                g.draw_path(&rim, &tp);
            }

            g.draw_string(
                GLYPHS[i],
                &f_g,
                &gb,
                RectF::new(
                    tile.x as f32,
                    (tile.y + self.s(8.0)) as f32,
                    tile.width as f32,
                    self.s(28.0) as f32,
                ),
                &sf_c,
            );
            g.draw_string(
                labels[i],
                &f_l,
                &lb,
                RectF::new(
                    tile.x as f32,
                    (tile.y + self.s(40.0)) as f32,
                    tile.width as f32,
                    self.s(18.0) as f32,
                ),
                &sf_c,
            );
        }
    }

    fn draw_theme_bar(&mut self, g: &Graphics, th: &DashTheme, r: RectI) {
        let f = Font::new("Segoe UI Semibold", 7.8);
        let tb = SolidBrush::new(th.text_sub);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, false);
        g.draw_string(
            &format!("{}: {}", tr(self.lang(), "Тема", "Theme"), th.name),
            &f,
            &tb,
            RectF::new(
                (r.x + self.s(4.0)) as f32,
                r.y as f32,
                self.s(175.0) as f32,
                r.height as f32,
            ),
            &sf_l,
        );

        let dot_d = self.s(15.0);
        let gap = self.s(9.0);
        let count = self.themes.len() as i32;
        let total_w = count * dot_d + (count - 1) * gap;
        let sx = r.right() - self.s(4.0) - total_w;
        let sy = r.y + (r.height - dot_d) / 2;

        for i in 0..self.themes.len() {
            let dr = RectI::new(sx + (i as i32) * (dot_d + gap), sy, dot_d, dot_d);
            self.r_themes[i] = RectI::new(
                dr.x - self.s(3.0),
                dr.y - self.s(3.0),
                dr.width + self.s(6.0),
                dr.height + self.s(6.0),
            );
            let active = self.cfg.theme_index == i;
            let hov = self.hover_id == (20 + i as i32);

            if i == 0 {
                let c1 = SuiteTheme::with_alpha(self.themes[0].accent1, 255);
                let c2 = SuiteTheme::with_alpha(self.themes[0].accent2, 255);
                let cb = LinearGradientBrush::new_i(
                    PointI::new(dr.x, dr.y),
                    PointI::new(dr.right(), dr.bottom()),
                    c1,
                    c2,
                );
                g.fill_ellipse_i(&cb, dr);
            } else {
                let cb = SolidBrush::new(self.themes[i].swatch_color);
                g.fill_ellipse_i(&cb, dr);
            }

            if active {
                let ap = Pen::new(Color::WHITE, (1.8 * self.dpi).max(1.2));
                let off = 2.2 * self.dpi;
                g.draw_ellipse_f(
                    &ap,
                    RectF::new(
                        dr.x as f32 - off,
                        dr.y as f32 - off,
                        dr.width as f32 + off * 2.0,
                        dr.height as f32 + off * 2.0,
                    ),
                );
            } else if hov {
                let hp = Pen::new(Color::argb(165, 255, 255, 255), (1.2 * self.dpi).max(1.0));
                let off = 1.2 * self.dpi;
                g.draw_ellipse_f(
                    &hp,
                    RectF::new(
                        dr.x as f32 - off,
                        dr.y as f32 - off,
                        dr.width as f32 + off * 2.0,
                        dr.height as f32 + off * 2.0,
                    ),
                );
            } else {
                let bp = Pen::new(Color::argb(80, 255, 255, 255), 1.0);
                g.draw_ellipse_i(&bp, dr);
            }
        }
    }

    fn hit_test(&self, pt: PointI) -> i32 {
        if self.r_weather_pill.contains_pt(pt) {
            return 30;
        }
        if !self.r_cal_prev.is_empty() && self.r_cal_prev.contains_pt(pt) {
            return 32;
        }
        if !self.r_cal_next.is_empty() && self.r_cal_next.contains_pt(pt) {
            return 33;
        }
        if self.r_cal_area.contains_pt(pt) {
            return 31;
        }
        if self.r_prev.contains_pt(pt) {
            return 1;
        }
        if self.r_play.contains_pt(pt) {
            return 2;
        }
        if self.r_next.contains_pt(pt) {
            return 3;
        }
        if self.r_vol_icon.contains_pt(pt) {
            return 4;
        }
        for i in 0..2 {
            if self.r_sys_expand[i].contains_pt(pt) {
                return 43 + i as i32;
            }
        }
        for i in 0..3 {
            if self.r_sys_toggles[i].contains_pt(pt) {
                return 40 + i as i32;
            }
        }
        for (i, rr) in self.r_drawer_items.iter().enumerate() {
            if rr.contains_pt(pt) {
                return 60 + i as i32;
            }
        }
        if !self.r_drawer_settings.is_empty() && self.r_drawer_settings.contains_pt(pt) {
            return 79;
        }
        for i in 0..4 {
            if self.r_actions[i].contains_pt(pt) {
                return 10 + i as i32;
            }
        }
        for i in 0..self.themes.len() {
            if self.r_themes[i].contains_pt(pt) {
                return 20 + i as i32;
            }
        }
        0
    }

    fn expand_hit(&self, r: RectI) -> RectI {
        RectI::new(
            r.x - self.s(6.0),
            r.y - self.s(10.0),
            r.width + self.s(12.0),
            r.height + self.s(20.0),
        )
    }

    fn apply_slider_at(&mut self, slider_id: i32, mx: i32) {
        let tr = if slider_id == 1 {
            self.r_vol_track
        } else {
            self.r_bright_track
        };
        if tr.width <= 0 {
            return;
        }
        let ratio = (((mx - tr.x) as f64) / (tr.width as f64)).clamp(0.0, 1.0);
        let pct = (ratio * 100.0).round() as i32;
        if slider_id == 1 {
            self.vol_pct = pct;
            self.vol_muted = pct == 0;
            self.render_dashboard(self.open_x);
            let _ = self.worker_tx.send(WorkerCmd::SetVol(pct));
        } else if slider_id == 2 {
            self.bright_pct = pct;
            self.last_bright_write = Some(Instant::now());
            self.render_dashboard(self.open_x);
            let _ = self.worker_tx.send(WorkerCmd::SetBright(pct));
        }
    }
}

fn res_crop_target<'a>(raw: &'a Bitmap, _sz: i32) -> &'a Bitmap {
    raw
}

// --- Low-Level Mouse Hook & Window Procs ---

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
                    if !app.is_open && !any_mouse_button_down() {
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
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
            let _ = KillTimer(hwnd, TIMER_CORNER_DWELL);
            return LRESULT(0);
        }
        WM_TIMER => {
            if wparam.0 == TIMER_CORNER_DWELL {
                let _ = KillTimer(hwnd, TIMER_CORNER_DWELL);
                with_app(|app| {
                    if app.is_open {
                        return;
                    }
                    if !app.hot_zone.bounds.contains_pt(cursor_pos()) {
                        return;
                    }
                    if any_mouse_button_down() {
                        return;
                    }
                    if is_fullscreen_game_or_video_active(app.hwnd, hwnd, app.mon_bounds) {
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
                    if app.is_open && !app.is_animating && app.drag_slider == 0 {
                        app.slide_close();
                    }
                });
            }
        }
        WM_APP_OUTSIDE_CLICK => {
            with_app(|app| {
                if app.is_open && app.drag_slider == 0 {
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
                    if app.is_open && !app.is_animating {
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
                _ => {}
            });
            return LRESULT(0);
        }
        WM_APP_WE_FS_EVENT => {
            let _ = KillTimer(hwnd, TIMER_WP_DEBOUNCE);
            let _ = SetTimer(hwnd, TIMER_WP_DEBOUNCE, 650, None);
            return LRESULT(0);
        }
        WM_APP_LIVE_DATA => {
            with_app(|app| {
                let sample = app.latest_live.lock().ok().and_then(|mut g| g.take());
                if let Some(s) = sample {
                    app.cpu_pct = s.cpu_pct;
                    app.ram_pct = s.ram_pct;
                    app.bat_pct = s.bat_pct;
                    app.bat_charging = s.bat_charging;
                    if app.drag_slider != 1 {
                        app.vol_pct = s.vol_pct;
                        app.vol_muted = s.vol_muted;
                    }
                    if app.drag_slider != 2 {
                        if let Some(br) = s.bright_pct {
                            app.bright_pct = br;
                        }
                    }
                    app.radios = s.radios;
                    if !s.audio_device.is_empty() {
                        app.audio_device = s.audio_device;
                    }
                    if let Some(wl) = s.wifi_list {
                        app.wifi_networks = wl;
                    }
                    if let Some(bl) = s.bt_list {
                        app.bt_devices = bl;
                    }
                    app.eq_phase += 0.85;
                    if app.is_open && !app.is_animating {
                        app.render_dashboard(app.open_x);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_APP_MEDIA_HUB => {
            with_app(|app| {
                let shared = MediaHub::global().latest();
                let changed = shared.snap.track_key != app.media.track_key
                    || (shared.thumb_hash != 0 && shared.thumb_hash != app.last_thumb_hash);
                app.media = shared.snap.clone();
                if changed || (app.cover_bmp.is_none() && shared.snap.thumb_bytes.is_some()) {
                    app.last_thumb_hash = shared.thumb_hash;
                    if app.is_open {
                        let thumb = app.media.thumb_bytes.clone();
                        app.update_cover(thumb.as_deref());
                        app.cover_dirty = false;
                    } else {
                        // Defer cover bitmap decoding until panel actually opens
                        app.cover_dirty = true;
                    }
                }
                if app.is_open && !app.is_animating {
                    app.render_dashboard(app.open_x);
                }
            });
            return LRESULT(0);
        }
        WM_APP_WEATHER => {
            with_app(|app| {
                let res = app.latest_weather.lock().ok().and_then(|mut g| g.take());
                if let Some(opt_rep) = res {
                    if let Some(rep) = opt_rep {
                        app.weather = rep;
                    } else if app.weather.summary == "Завантаження..." {
                        app.weather.summary = "Погода офлайн".to_string();
                    }
                    if app.is_open && !app.is_animating {
                        app.resize_and_redraw_open();
                    }
                }
            });
            return LRESULT(0);
        }
        WM_APP_ADAPTIVE_THEME => {
            with_app(|app| {
                let ad = app.latest_adaptive.lock().ok().and_then(|mut g| g.take());
                if let Some(theme) = ad {
                    app.themes[0] = theme;
                    if app.is_open && !app.is_animating && app.cfg.theme_index == 0 {
                        app.render_dashboard(app.open_x);
                    }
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
                    entries.push(TrayMenuEntry::Item {
                        id: 1,
                        label: "Відкрити панель (Alt + S)".to_string(),
                        checked: false,
                    });
                    let mut theme_items = Vec::new();
                    for (i, th) in app.themes.iter().enumerate() {
                        theme_items.push((
                            100 + i as u32,
                            th.name.to_string(),
                            app.cfg.theme_index == i,
                        ));
                    }
                    entries.push(TrayMenuEntry::SubMenu {
                        label: "Тема оформлення".to_string(),
                        items: theme_items,
                    });
                    entries.push(TrayMenuEntry::Item {
                        id: 2,
                        label: "Автозапуск із Windows".to_string(),
                        checked: is_suite_autostart_enabled(),
                    });
                    entries.push(TrayMenuEntry::Item {
                        id: 4,
                        label: "Лаунчер і налаштування Suite".to_string(),
                        checked: false,
                    });
                    entries.push(TrayMenuEntry::Separator);
                    entries.push(TrayMenuEntry::Item {
                        id: 3,
                        label: "Вийти з панелі".to_string(),
                        checked: false,
                    });
                });

                if let Some(cmd) = show_tray_popup_menu(hwnd, &entries) {
                    with_app(|app| match cmd {
                        1 => app.toggle_open(),
                        2 => {
                            let cur = is_suite_autostart_enabled();
                            set_suite_autostart_enabled(!cur);
                        }
                        3 => PostQuitMessage(0),
                        4 => open_launcher_window(),
                        100..=105 => app.select_theme((cmd - 100) as usize),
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
                if !app.is_open || app.is_animating {
                    return;
                }
                if app.drag_slider != 0 {
                    app.apply_slider_at(app.drag_slider, pt.x);
                    return;
                }
                let h = app.hit_test(pt);
                app.on_slider_hover = app.expand_hit(app.r_vol_track).contains_pt(pt)
                    || app.expand_hit(app.r_bright_track).contains_pt(pt);
                USE_HAND_ATOMIC.store(h != 0 || app.on_slider_hover, Ordering::Relaxed);
                if h != app.hover_id {
                    app.hover_id = h;
                    app.render_dashboard(app.open_x);
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            USE_HAND_ATOMIC.store(false, Ordering::Relaxed);
            with_app(|app| {
                app.tracking_mouse = false;
                app.on_slider_hover = false;
                if app.drag_slider == 0 && app.hover_id != 0 {
                    app.hover_id = 0;
                    if app.is_open && !app.is_animating {
                        app.render_dashboard(app.open_x);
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
                if !app.is_open || app.is_animating {
                    return;
                }
                if app.expand_hit(app.r_vol_track).contains_pt(pt) {
                    app.drag_slider = 1;
                    DRAG_SLIDER_ATOMIC.store(true, Ordering::Relaxed);
                    let _ = SetCapture(hwnd);
                    app.apply_slider_at(1, pt.x);
                    return;
                }
                if app.expand_hit(app.r_bright_track).contains_pt(pt) {
                    app.drag_slider = 2;
                    DRAG_SLIDER_ATOMIC.store(true, Ordering::Relaxed);
                    let _ = SetCapture(hwnd);
                    app.apply_slider_at(2, pt.x);
                    return;
                }

                let h = app.hit_test(pt);
                match h {
                    1 => {
                        broadcast_msg(MSG_ISLAND_MANUAL_TRACK, 1);
                        MediaHub::global().send(MediaCmd::Prev);
                    }
                    2 => {
                        app.media.is_playing = !app.media.is_playing;
                        app.render_dashboard(app.open_x);
                        broadcast_msg(MSG_ISLAND_MANUAL_TRACK, 2);
                        MediaHub::global().send(MediaCmd::TogglePlay);
                    }
                    3 => {
                        broadcast_msg(MSG_ISLAND_MANUAL_TRACK, 3);
                        MediaHub::global().send(MediaCmd::Next);
                    }
                    4 => {
                        app.vol_muted = !app.vol_muted;
                        app.render_dashboard(app.open_x);
                        let _ = app.worker_tx.send(WorkerCmd::ToggleMute);
                    }
                    10 => {
                        // Screenshot
                        app.slide_close();
                        std::thread::spawn(|| {
                            std::thread::sleep(Duration::from_millis(180));
                            shell_open_uri("ms-screenclip:");
                        });
                    }
                    11 => {
                        // Desktop 2.0 toggle
                        app.slide_close();
                        let d2_msg = register_window_message("WM_AETHER_DESKTOP2_TOGGLE");
                        if d2_msg != 0 {
                            let _ = PostMessageW(HWND_BROADCAST, d2_msg, WPARAM(0), LPARAM(0));
                        }
                    }
                    12 => {
                        // Lock
                        app.slide_close();
                        lock_workstation();
                    }
                    13 => {
                        // Sleep
                        app.slide_close();
                        suspend_system();
                    }
                    20..=25 => {
                        app.select_theme((h - 20) as usize);
                    }
                    30 => {
                        if app.weather.forecast.is_empty() {
                            app.weather.summary = "Оновлення...".to_string();
                            app.render_dashboard(app.open_x);
                            app.spawn_weather_fetch();
                        } else {
                            app.forecast_expanded = !app.forecast_expanded;
                            app.resize_and_redraw_open();
                        }
                    }
                    31 => {
                        if !app.cal_expanded {
                            let now = LocalClock::now();
                            app.cal_year = now.year as i32;
                            app.cal_month = now.month as i32;
                        }
                        app.cal_expanded = !app.cal_expanded;
                        app.resize_and_redraw_open();
                    }
                    32 => {
                        let (ny, nm) = add_months(app.cal_year, app.cal_month, -1);
                        app.cal_year = ny;
                        app.cal_month = nm;
                        app.render_dashboard(app.open_x);
                    }
                    33 => {
                        let (ny, nm) = add_months(app.cal_year, app.cal_month, 1);
                        app.cal_year = ny;
                        app.cal_month = nm;
                        app.render_dashboard(app.open_x);
                    }
                    40 => {
                        app.radios.wifi_on = !app.radios.wifi_on;
                        app.render_dashboard(app.open_x);
                        let _ = app.worker_tx.send(WorkerCmd::ToggleWifi);
                    }
                    41 => {
                        app.radios.bt_on = !app.radios.bt_on;
                        app.render_dashboard(app.open_x);
                        let _ = app.worker_tx.send(WorkerCmd::ToggleBt);
                    }
                    42 => {
                        let _ = app.worker_tx.send(WorkerCmd::CycleAudio);
                    }
                    43 => {
                        app.wifi_drawer_open = !app.wifi_drawer_open;
                        if app.wifi_drawer_open {
                            app.bt_drawer_open = false;
                            let _ = app.worker_tx.send(WorkerCmd::ScanWifi);
                        }
                        app.resize_and_redraw_open();
                    }
                    44 => {
                        app.bt_drawer_open = !app.bt_drawer_open;
                        if app.bt_drawer_open {
                            app.wifi_drawer_open = false;
                            let _ = app.worker_tx.send(WorkerCmd::ScanBt);
                        }
                        app.resize_and_redraw_open();
                    }
                    60..=75 => {
                        let idx = (h - 60) as usize;
                        if app.wifi_drawer_open {
                            if let Some(net) = app.wifi_networks.get(idx).cloned() {
                                if net.connected {
                                    let _ = app.worker_tx.send(WorkerCmd::ConnectWifi {
                                        ssid: net.ssid,
                                        disconnect: true,
                                    });
                                } else if net.has_profile {
                                    let _ = app.worker_tx.send(WorkerCmd::ConnectWifi {
                                        ssid: net.ssid,
                                        disconnect: false,
                                    });
                                } else {
                                    shell_open_uri("ms-settings:network-wifi");
                                }
                            }
                        } else if app.bt_drawer_open {
                            if let Some(dev) = app.bt_devices.get(idx).cloned() {
                                if dev.address != 0 {
                                    let _ = app.worker_tx.send(WorkerCmd::ToggleBtDev {
                                        address: dev.address,
                                        connect: !dev.connected,
                                    });
                                } else {
                                    shell_open_uri("ms-settings:bluetooth");
                                }
                            }
                        }
                    }
                    79 => {
                        if app.wifi_drawer_open {
                            shell_open_uri("ms-settings:network-wifi");
                        } else if app.bt_drawer_open {
                            shell_open_uri("ms-settings:bluetooth");
                        }
                    }
                    _ => {}
                }
            });
            return LRESULT(0);
        }
        WM_DPICHANGED | WM_DISPLAYCHANGE => {
            with_app(|app| {
                app.dpi = get_window_dpi_scale(hwnd);
                app.refresh_monitor_layout();
                if app.is_open && !app.is_animating {
                    app.resize_and_redraw_open();
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            DRAG_SLIDER_ATOMIC.store(false, Ordering::Relaxed);
            with_app(|app| {
                app.drag_slider = 0;
            });
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            if wparam.0 as u16 == VK_ESCAPE.0 {
                with_app(|app| {
                    if app.is_open {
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
                    let prev_city = app.cfg.weather_city.clone();
                    app.load_config();
                    if app.cfg.weather_city != prev_city {
                        app.weather.summary = "Оновлення...".to_string();
                        app.spawn_weather_fetch();
                    }
                    if app.is_open && !app.is_animating {
                        app.render_dashboard(app.open_x);
                    }
                });
                return LRESULT(0);
            }
            let srm = SUITE_RELOAD_MSG_ATOMIC.load(Ordering::Relaxed);
            if srm != 0 && msg == srm {
                with_app(|app| {
                    app.apply_suite_settings();
                    if app.is_open && !app.is_animating {
                        app.resize_and_redraw_open();
                    }
                });
                return LRESULT(0);
            }
            let am = ACTION_MSG_ATOMIC.load(Ordering::Relaxed);
            if am != 0 && msg == am {
                if wparam.0 == ACT_MODULE_QUIT {
                    PostQuitMessage(0);
                }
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
                    app.cfg = DashboardConfig::load();
                    app.themes = load_all_themes_with_adaptive();
                    if app.is_open && !app.is_animating {
                        app.render_dashboard(app.open_x);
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

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    let suite_cfg = SuiteConfig::load();
    let target_mon = resolve_target_monitor(suite_cfg.target_monitor);
    let dpi = target_mon.dpi_scale;
    let base_dir = exe_dir();
    let wa = target_mon.work_area;
    let mon = target_mon.bounds;

    let pad = scale(16.0, dpi);
    let card_w = scale(374.0, dpi);
    let card_h = scale(596.0, dpi);
    let total_w = card_w + pad * 2;
    let total_h = card_h + pad * 2;
    let open_x = wa.right() - card_w - pad - scale(14.0, dpi);
    let closed_x = mon.right() + scale(12.0, dpi);
    let top_y = wa.top() + scale(12.0, dpi) - pad;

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

        // Top-right corner 18x14 invisible hot-zone
        let hz_w = 18;
        let hz_h = 14;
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

        let tray = if !is_mutex_alive(MUTEX_LAUNCHER) {
            make_tray_icon().map(|hic| {
                TrayIcon::new(
                    hwnd,
                    1,
                    WM_APP_TRAY,
                    "Aether Control Center (Правий верхній кут / Alt + S)",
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

            while let Ok(cmd) = worker_rx.recv() {
                let mut wifi_list = None;
                let mut bt_list = None;
                match &cmd {
                    WorkerCmd::SetVol(v) => {
                        set_master_volume(*v);
                        continue;
                    }
                    WorkerCmd::ToggleMute => {
                        toggle_master_mute();
                        continue;
                    }
                    WorkerCmd::SetBright(b) => {
                        set_laptop_brightness(*b);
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
                    WorkerCmd::Sample { .. } => {
                        sample_tick = sample_tick.wrapping_add(1);
                        if sample_tick % 3 == 1 {
                            last_radios = get_radios_state();
                            last_audio = get_default_audio_device_name();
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
        let now_clk = LocalClock::now();

        let mut app = DashApp {
            hwnd,
            toggle_msg: instance_guard.toggle_msg,
            cfg_path: base_dir.join("dashboard_config.json"),
            cfg: DashboardConfig::default(),
            suite_cfg,
            themes: load_all_themes_with_adaptive(),
            hot_zone: HotZoneState {
                hwnd: hz_hwnd,
                bounds: hz_bounds,
                hit_bmp,
                tracking_mouse: false,
            },
            _tray: tray,
            mon_index: target_mon.index,
            mon_bounds: mon,
            mon_work_area: wa,
            dpi,
            pad,
            card_w,
            card_h,
            width: total_w,
            height: total_h,
            open_x,
            closed_x,
            top_y,
            is_open: false,
            is_animating: false,
            anim_opening: false,
            anim_start: Instant::now(),
            back_buffer: None,
            shell_cache: StaticLayerCache::new(),
            backdrop_rev: 0,
            cover_bmp: None,
            cover_accent: Color::rgb(140, 195, 255),
            last_thumb_hash: 0,
            cover_dirty: false,
            media: MediaSnapshot::default_dashboard(),
            _media_sub: Some(media_sub),
            cpu_pct: 0,
            ram_pct: 0,
            bat_pct: 100,
            bat_charging: false,
            vol_pct: 50,
            vol_muted: false,
            bright_pct: 75,
            radios: RadioSnapshot::default(),
            audio_device: "Аудіо".to_string(),
            weather: WeatherReport {
                emoji: "☁".to_string(),
                summary: "Завантаження...".to_string(),
                city: String::new(),
                forecast: Vec::new(),
            },
            forecast_expanded: false,
            cal_expanded: false,
            cal_year: now_clk.year as i32,
            cal_month: now_clk.month as i32,
            last_bright_write: None,
            eq_phase: 0.0,
            worker_tx,
            latest_live,
            latest_weather: Arc::new(Mutex::new(None)),
            latest_adaptive: Arc::new(Mutex::new(None)),
            r_weather_pill: RectI::empty(),
            r_cal_area: RectI::empty(),
            r_cal_prev: RectI::empty(),
            r_cal_next: RectI::empty(),
            r_prev: RectI::empty(),
            r_play: RectI::empty(),
            r_next: RectI::empty(),
            r_vol_icon: RectI::empty(),
            r_vol_track: RectI::empty(),
            r_bright_track: RectI::empty(),
            r_sys_toggles: [RectI::empty(); 3],
            r_sys_expand: [RectI::empty(); 2],
            wifi_drawer_open: false,
            bt_drawer_open: false,
            wifi_networks: Vec::new(),
            bt_devices: Vec::new(),
            r_drawer_items: Vec::new(),
            r_drawer_settings: RectI::empty(),
            r_actions: [RectI::empty(); 4],
            r_themes: [RectI::empty(); 6],
            hover_id: 0,
            drag_slider: 0,
            on_slider_hover: false,
            tracking_mouse: false,
            we_cfg_path,
            last_we_cfg_mtime,
            last_synced_wallpaper: Arc::new(Mutex::new(String::new())),
            wp_sync_busy: Arc::new(Mutex::new(false)),
            mouse_hook: HHOOK::default(),
            backdrop: FrostedBackdrop::new(),
        };

        app.load_config();
        app.recalc_dimensions();
        app.spawn_weather_fetch();
        app.spawn_wallpaper_sync();

        APP.with(|cell| {
            *cell.borrow_mut() = Some(app);
        });

        let _ = SetTimer(hwnd, TIMER_WEATHER, 20 * 60 * 1000, None);
        let _ = SetTimer(hwnd, TIMER_WE_POLL, 1200, None);
        if let Some(d) = we_dir {
            spawn_dir_watcher(d, hwnd.0 as isize, WM_APP_WE_FS_EVENT, true);
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        DASH_HWND_ATOMIC.store(0, Ordering::Relaxed);
        with_app(|app| {
            app.remove_outside_click_hook();
            if !app.hot_zone.hwnd.0.is_null() {
                let _ = DestroyWindow(app.hot_zone.hwnd);
            }
        });
        APP.with(|cell| {
            *cell.borrow_mut() = None;
        });
    }
}
