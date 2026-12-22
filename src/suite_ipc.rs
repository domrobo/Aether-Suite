//! Unified Aether Suite configuration, custom hotkeys, profiles (export/import),
//! live-reload IPC message bus, multi-process & single-process module supervisor,
//! native Windows `.lnk` shortcut creator, and VS Code theme applier.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_WRITE, REG_SZ,
};
use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, HWND_BROADCAST};

use crate::win_utils::{
    exe_dir, exe_path_string, reg_read_hkcu_string, register_window_message, to_wide,
    unix_millis_stamp, user_desktop_dir,
};

pub const SUITE_RUN_VALUE_NAME: &str = "AetherSuite";
const RUN_REG_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

pub const MUTEX_LAUNCHER: &str = "Local\\AetherSuiteLauncherMutex";
pub const MUTEX_DESKTOP2: &str = "Local\\AetherDesktop2PortalMutex";
pub const MUTEX_WIDGET: &str = "Local\\AetherMediaWidgetMutex";
pub const MUTEX_DASHBOARD: &str = "Local\\AetherDashboardMutex";

// IPC Window Message Names
pub const MSG_LAUNCHER_SHOW: &str = "WM_AETHER_SUITE_LAUNCHER_SHOW";
pub const MSG_SUITE_QUIT_ALL: &str = "WM_AETHER_SUITE_QUIT_ALL";
pub const MSG_SUITE_CONFIG_RELOAD: &str = "WM_AETHER_SUITE_CONFIG_RELOAD";

pub const MSG_DESKTOP2_TOGGLE: &str = "WM_AETHER_DESKTOP2_TOGGLE";
pub const MSG_DESKTOP2_RELOAD: &str = "WM_AETHER_DESKTOP2_RELOAD";
pub const MSG_DESKTOP2_ACTION: &str = "WM_AETHER_DESKTOP2_ACTION";

pub const MSG_WIDGET_TOGGLE: &str = "WM_AETHER_MEDIA_WIDGET_TOGGLE";
pub const MSG_WIDGET_RELOAD: &str = "WM_AETHER_WIDGET_RELOAD";
pub const MSG_WIDGET_ACTION: &str = "WM_AETHER_WIDGET_ACTION";

pub const MSG_DASHBOARD_TOGGLE: &str = "WM_AETHER_DASHBOARD_TOGGLE";
pub const MSG_DASHBOARD_RELOAD: &str = "WM_AETHER_DASHBOARD_RELOAD";
pub const MSG_DASHBOARD_ACTION: &str = "WM_AETHER_DASHBOARD_ACTION";

// Action WPARAM codes
pub const ACT_D2_RESTORE_BASELINE: usize = 1;
pub const ACT_D2_SAVE_BASELINE: usize = 2;
pub const ACT_D2_RESYNC: usize = 3;
pub const ACT_WIDGET_RESET_POS: usize = 1;
pub const ACT_MODULE_QUIT: usize = 99;

// --- Shared Config Structs ---

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "PascalCase")]
pub struct HotkeyBinding {
    pub mods: u32, // MOD_ALT=1, MOD_CONTROL=2, MOD_SHIFT=4, MOD_WIN=8
    pub vk: u32,
}

impl HotkeyBinding {
    pub const fn new(mods: u32, vk: u32) -> Self {
        Self { mods, vk }
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "PascalCase", default)]
pub struct SuiteConfig {
    pub enable_desktop2: bool,
    pub enable_widget: bool,
    pub enable_dashboard: bool,
    pub launcher_hotkey_alt_a: bool,
    /// `-1` = monitor with active cursor, `0..N` = specific display index (0 = primary)
    pub target_monitor: i32,
    /// Run modules as STA threads inside one AetherSuite.exe process instead of child processes
    pub single_process_mode: bool,
    /// Enable Windows DWM Acrylic / BlurBehind backdrop blur
    pub acrylic_blur_enabled: bool,
    /// Acrylic tint opacity (0..220)
    pub acrylic_blur_opacity: u8,
    pub hotkey_launcher: HotkeyBinding,
    pub hotkey_desktop2: HotkeyBinding,
    pub hotkey_widget: HotkeyBinding,
    pub hotkey_dashboard: HotkeyBinding,
}

impl Default for SuiteConfig {
    fn default() -> Self {
        Self {
            enable_desktop2: true,
            enable_widget: true,
            enable_dashboard: true,
            launcher_hotkey_alt_a: true,
            target_monitor: 0,
            single_process_mode: false,
            acrylic_blur_enabled: false,
            acrylic_blur_opacity: 85,
            hotkey_launcher: HotkeyBinding::new(0x0001, 0x41), // Alt + A
            hotkey_desktop2: HotkeyBinding::new(0x0001, 0xC0), // Alt + ~
            hotkey_widget: HotkeyBinding::new(0x0001, 0x4D),   // Alt + M
            hotkey_dashboard: HotkeyBinding::new(0x0001, 0x53), // Alt + S
        }
    }
}

impl SuiteConfig {
    pub fn path() -> PathBuf {
        exe_dir().join("suite_config.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(Self::path(), json);
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "PascalCase", default)]
pub struct VeilConfig {
    pub single_click_launch: bool,
    pub glass_tint_index: i32,
    pub backdrop_alpha: i32,
    pub top_edge_trigger_enabled: bool,
    pub grid_snap_mode: bool,
    pub pinned_keys: Vec<String>,
}

impl Default for VeilConfig {
    fn default() -> Self {
        Self {
            single_click_launch: false,
            glass_tint_index: 0,
            backdrop_alpha: 135,
            top_edge_trigger_enabled: true,
            grid_snap_mode: true,
            pinned_keys: Vec::new(),
        }
    }
}

impl VeilConfig {
    pub fn path() -> PathBuf {
        exe_dir().join("veil_config.json")
    }

    pub fn load() -> Self {
        if let Ok(raw) = std::fs::read_to_string(Self::path()) {
            if let Ok(mut c) = serde_json::from_str::<Self>(&raw) {
                if c.backdrop_alpha <= 0 {
                    c.backdrop_alpha = 135;
                }
                c.backdrop_alpha = c.backdrop_alpha.clamp(2, 245);
                return c;
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(Self::path(), json);
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "PascalCase", default)]
pub struct WidgetConfig {
    pub pos_x: i32,
    pub pos_y: i32,
    pub has_custom_pos: bool,
    pub card_alpha: i32,
    pub always_on_top: bool,
    pub compact_mode: bool,
    pub is_hidden: bool,
}

impl Default for WidgetConfig {
    fn default() -> Self {
        Self {
            pos_x: 0,
            pos_y: 0,
            has_custom_pos: false,
            card_alpha: 115,
            always_on_top: false,
            compact_mode: false,
            is_hidden: false,
        }
    }
}

impl WidgetConfig {
    pub fn path() -> PathBuf {
        exe_dir().join("widget_config.json")
    }

    pub fn load() -> Self {
        if let Ok(raw) = std::fs::read_to_string(Self::path()) {
            if let Ok(mut c) = serde_json::from_str::<Self>(&raw) {
                c.card_alpha = c.card_alpha.clamp(30, 230);
                return c;
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(Self::path(), json);
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct DashboardConfig {
    pub theme_index: usize,
    /// Optional manual city name for Open-Meteo weather (empty = automatic geolocation)
    pub weather_city: String,
}

impl DashboardConfig {
    pub fn path() -> PathBuf {
        exe_dir().join("dashboard_config.json")
    }

    pub fn load() -> Self {
        if let Ok(raw) = std::fs::read_to_string(Self::path()) {
            if let Ok(mut c) = serde_json::from_str::<Self>(&raw) {
                c.theme_index = c.theme_index.min(5);
                return c;
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(Self::path(), json);
        }
    }
}

/// Complete portable profile bundle for 1-click export & import in the Launcher.
#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "PascalCase")]
pub struct SuiteProfile {
    pub version: u32,
    pub suite: SuiteConfig,
    pub desktop2: VeilConfig,
    pub widget: WidgetConfig,
    pub dashboard: DashboardConfig,
}

impl SuiteProfile {
    pub fn capture_current() -> Self {
        Self {
            version: 2,
            suite: SuiteConfig::load(),
            desktop2: VeilConfig::load(),
            widget: WidgetConfig::load(),
            dashboard: DashboardConfig::load(),
        }
    }

    pub fn export_to(&self, path: &Path) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| e.to_string())
    }

    pub fn import_from(path: &Path) -> Result<Self, String> {
        let raw = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let prof: Self = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        prof.suite.save();
        prof.desktop2.save();
        prof.widget.save();
        prof.dashboard.save();
        broadcast_suite_reload_all();
        Ok(prof)
    }
}

// --- IPC & Process Management ---

pub fn broadcast_msg(msg_name: &str, wparam: usize) {
    let id = register_window_message(msg_name);
    if id != 0 {
        unsafe {
            let _ = PostMessageW(HWND_BROADCAST, id, WPARAM(wparam), LPARAM(0));
        }
    }
}

pub fn broadcast_suite_reload_all() {
    broadcast_msg(MSG_SUITE_CONFIG_RELOAD, 0);
    broadcast_msg(MSG_DESKTOP2_RELOAD, 0);
    broadcast_msg(MSG_WIDGET_RELOAD, 0);
    broadcast_msg(MSG_DASHBOARD_RELOAD, 0);
}

pub fn open_launcher_window() {
    if is_mutex_alive(MUTEX_LAUNCHER) {
        broadcast_msg(MSG_LAUNCHER_SHOW, 0);
    } else if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(&exe)
            .current_dir(exe_dir())
            .spawn();
    }
}

pub fn is_mutex_alive(mutex_name: &str) -> bool {
    let w = to_wide(mutex_name);
    unsafe {
        if let Ok(h) = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, PCWSTR(w.as_ptr())) {
            let _ = CloseHandle(h);
            true
        } else {
            false
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SuiteModule {
    Desktop2,
    Widget,
    Dashboard,
}

impl SuiteModule {
    pub fn cli_name(self) -> &'static str {
        match self {
            Self::Desktop2 => "desktop2",
            Self::Widget => "widget",
            Self::Dashboard => "dashboard",
        }
    }

    pub fn mutex_name(self) -> &'static str {
        match self {
            Self::Desktop2 => MUTEX_DESKTOP2,
            Self::Widget => MUTEX_WIDGET,
            Self::Dashboard => MUTEX_DASHBOARD,
        }
    }

    pub fn action_msg_name(self) -> &'static str {
        match self {
            Self::Desktop2 => MSG_DESKTOP2_ACTION,
            Self::Widget => MSG_WIDGET_ACTION,
            Self::Dashboard => MSG_DASHBOARD_ACTION,
        }
    }

    pub fn toggle_msg_name(self) -> &'static str {
        match self {
            Self::Desktop2 => MSG_DESKTOP2_TOGGLE,
            Self::Widget => MSG_WIDGET_TOGGLE,
            Self::Dashboard => MSG_DASHBOARD_TOGGLE,
        }
    }

    pub fn is_running(self) -> bool {
        is_mutex_alive(self.mutex_name())
    }

    pub fn start(self) {
        if self.is_running() {
            return;
        }
        let cfg = SuiteConfig::load();
        if cfg.single_process_mode {
            // Single-Process Mode: run module directly on an isolated STA UI thread inside AetherSuite.exe!
            std::thread::spawn(move || match self {
                Self::Desktop2 => crate::modules::desktop2::run(),
                Self::Widget => crate::modules::widget::run(),
                Self::Dashboard => crate::modules::dashboard::run(),
            });
        } else if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(&exe)
                .arg("--module")
                .arg(self.cli_name())
                .current_dir(exe_dir())
                .spawn();
        }
    }

    pub fn stop(self) {
        if self.is_running() {
            broadcast_msg(self.action_msg_name(), ACT_MODULE_QUIT);
        }
    }

    pub fn trigger_ui(self) {
        if !self.is_running() {
            self.start();
            let toggle = self.toggle_msg_name();
            if !matches!(self, Self::Widget) {
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(280));
                    broadcast_msg(toggle, 0);
                });
            }
        } else if matches!(self, Self::Widget) {
            let mut wc = WidgetConfig::load();
            if wc.is_hidden {
                wc.is_hidden = false;
                wc.save();
            }
            broadcast_msg(MSG_WIDGET_RELOAD, 0);
        } else {
            broadcast_msg(self.toggle_msg_name(), 0);
        }
    }
}

pub fn sync_modules_with_config(cfg: &SuiteConfig) {
    for (m, en) in [
        (SuiteModule::Desktop2, cfg.enable_desktop2),
        (SuiteModule::Widget, cfg.enable_widget),
        (SuiteModule::Dashboard, cfg.enable_dashboard),
    ] {
        if en {
            m.start();
        } else {
            m.stop();
        }
    }
}

pub fn stop_all_modules() {
    SuiteModule::Desktop2.stop();
    SuiteModule::Widget.stop();
    SuiteModule::Dashboard.stop();
}

// --- Unified Suite Autostart (`AetherSuite.exe --minimized`) ---

pub fn is_suite_autostart_enabled() -> bool {
    reg_read_hkcu_string(RUN_REG_KEY, SUITE_RUN_VALUE_NAME).is_some()
}

pub fn set_suite_autostart_enabled(enable: bool) {
    unsafe {
        let sk = to_wide(RUN_REG_KEY);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sk.as_ptr()), 0, KEY_WRITE, &mut hkey).is_err()
        {
            return;
        }
        for legacy in ["AetherDesktop2", "AetherMediaWidget", "AetherDashboard"] {
            let lw = to_wide(legacy);
            let _ = RegDeleteValueW(hkey, PCWSTR(lw.as_ptr()));
        }

        let vn = to_wide(SUITE_RUN_VALUE_NAME);
        if enable {
            let exe = exe_path_string();
            if !exe.is_empty() {
                let cmd = format!("\"{}\" --minimized", exe);
                let data_w = to_wide(&cmd);
                let bytes =
                    std::slice::from_raw_parts(data_w.as_ptr() as *const u8, data_w.len() * 2);
                let _ = RegSetValueExW(hkey, PCWSTR(vn.as_ptr()), 0, REG_SZ, Some(bytes));
            }
        } else {
            let _ = RegDeleteValueW(hkey, PCWSTR(vn.as_ptr()));
        }
        let _ = RegCloseKey(hkey);
    }
}

// --- Desktop Shortcut (`.lnk`) Creator via Native Shell COM ---

pub fn create_desktop_shortcut() -> bool {
    let Some(desk) = user_desktop_dir() else {
        return false;
    };
    let exe = exe_path_string();
    if exe.is_empty() {
        return false;
    }
    let lnk_path = desk.join("Aether Suite.lnk");
    let work_dir = exe_dir().to_string_lossy().into_owned();

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let Ok(link): Result<IShellLinkW, _> =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
        else {
            return false;
        };
        let exe_w = to_wide(&exe);
        let dir_w = to_wide(&work_dir);
        let desc_w = to_wide("Aether Suite — Лаунчер та налаштування віджетів Windows 11");
        let _ = link.SetPath(PCWSTR(exe_w.as_ptr()));
        let _ = link.SetWorkingDirectory(PCWSTR(dir_w.as_ptr()));
        let _ = link.SetDescription(PCWSTR(desc_w.as_ptr()));
        let _ = link.SetIconLocation(PCWSTR(exe_w.as_ptr()), 0);

        let Ok(persist): Result<IPersistFile, _> = link.cast() else {
            return false;
        };
        let lnk_w = to_wide(&lnk_path.to_string_lossy());
        persist.Save(PCWSTR(lnk_w.as_ptr()), true).is_ok()
    }
}

// --- Native VS Code Preset Applier ---

pub fn find_repo_asset_dir(sub: &str) -> Option<PathBuf> {
    let d1 = exe_dir().join(sub);
    if d1.exists() {
        return Some(d1);
    }
    if let Some(parent) = exe_dir().parent() {
        let d2 = parent.join(sub);
        if d2.exists() {
            return Some(d2);
        }
    }
    None
}

pub fn apply_vscode_preset(preset_id: &str) -> Result<String, String> {
    let Some(presets_dir) = find_repo_asset_dir("vscode\\presets") else {
        return Err("Папку vscode\\presets не знайдено".to_string());
    };
    let preset_file = presets_dir.join(format!("{}.settings.json", preset_id));
    if !preset_file.is_file() {
        return Err(format!("Пресет {} не знайдено", preset_id));
    }
    let Ok(appdata) = std::env::var("APPDATA") else {
        return Err("Не знайдено %APPDATA%".to_string());
    };
    let vsc_user = PathBuf::from(appdata).join("Code").join("User");
    let _ = std::fs::create_dir_all(&vsc_user);
    let settings_path = vsc_user.join("settings.json");

    if settings_path.is_file() {
        let bak = vsc_user.join(format!("settings.backup_{}.json", unix_millis_stamp()));
        let _ = std::fs::copy(&settings_path, &bak);
    }
    std::fs::copy(&preset_file, &settings_path).map_err(|e| format!("Помилка запису: {}", e))?;

    Ok(format!("Стиль VS Code '{}' застосовано!", preset_id))
}
