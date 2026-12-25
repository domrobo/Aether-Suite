//! Unified Aether Suite configuration, custom hotkeys, profiles (export/import),
//! live-reload IPC message bus, multi-process & single-process module supervisor,
//! native Windows `.lnk` shortcut creator, and VS Code theme applier.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI8, AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_WRITE, REG_SZ,
};
use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

use crate::win_utils::{
    exe_dir, exe_path_string, post_to_aether_windows, reg_read_hkcu_string,
    register_window_message, to_wide, unix_millis_stamp, user_desktop_dir,
};

pub const SUITE_RUN_VALUE_NAME: &str = "AetherSuite";
pub const SUITE_TASK_NAME: &str = "AetherSuiteAutostart";
const RUN_REG_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Cached autostart state: -1 = uninitialized, 0 = disabled, 1 = enabled.
/// Avoids spawning `schtasks.exe` on every 900ms Launcher status poll.
static AUTOSTART_CACHE: AtomicI8 = AtomicI8::new(-1);

pub const MUTEX_LAUNCHER: &str = "Local\\AetherSuiteLauncherMutex";
pub const MUTEX_DESKTOP2: &str = "Local\\AetherDesktop2PortalMutex";
pub const MUTEX_WIDGET: &str = "Local\\AetherMediaWidgetMutex";
pub const MUTEX_DASHBOARD: &str = "Local\\AetherDashboardMutex";
pub const MUTEX_ISLAND: &str = "Local\\AetherIslandMutex";
pub const MUTEX_POCKET: &str = "Local\\AetherPocketMutex";
pub const MUTEX_SPOTLIGHT: &str = "Local\\AetherSpotlightMutex";

// IPC Window Message Names
pub const MSG_LAUNCHER_SHOW: &str = "WM_AETHER_SUITE_LAUNCHER_SHOW";
pub const MSG_SUITE_QUIT_ALL: &str = "WM_AETHER_SUITE_QUIT_ALL";
pub const MSG_SUITE_CONFIG_RELOAD: &str = "WM_AETHER_SUITE_CONFIG_RELOAD";
pub const MSG_THEME_SYNC: &str = "WM_AETHER_THEME_SYNC";

pub const MSG_DESKTOP2_TOGGLE: &str = "WM_AETHER_DESKTOP2_TOGGLE";
pub const MSG_DESKTOP2_RELOAD: &str = "WM_AETHER_DESKTOP2_RELOAD";
pub const MSG_DESKTOP2_ACTION: &str = "WM_AETHER_DESKTOP2_ACTION";

pub const MSG_WIDGET_TOGGLE: &str = "WM_AETHER_MEDIA_WIDGET_TOGGLE";
pub const MSG_WIDGET_RELOAD: &str = "WM_AETHER_WIDGET_RELOAD";
pub const MSG_WIDGET_ACTION: &str = "WM_AETHER_WIDGET_ACTION";

pub const MSG_DASHBOARD_TOGGLE: &str = "WM_AETHER_DASHBOARD_TOGGLE";
pub const MSG_DASHBOARD_RELOAD: &str = "WM_AETHER_DASHBOARD_RELOAD";
pub const MSG_DASHBOARD_ACTION: &str = "WM_AETHER_DASHBOARD_ACTION";

pub const MSG_ISLAND_TOGGLE: &str = "WM_AETHER_ISLAND_TOGGLE";
pub const MSG_ISLAND_RELOAD: &str = "WM_AETHER_ISLAND_RELOAD";
pub const MSG_ISLAND_ACTION: &str = "WM_AETHER_ISLAND_ACTION";
pub const MSG_ISLAND_MANUAL_TRACK: &str = "WM_AETHER_ISLAND_MANUAL_TRACK";

pub const MSG_POCKET_TOGGLE: &str = "WM_AETHER_POCKET_TOGGLE";
pub const MSG_POCKET_RELOAD: &str = "WM_AETHER_POCKET_RELOAD";
pub const MSG_POCKET_ACTION: &str = "WM_AETHER_POCKET_ACTION";

pub const MSG_SPOTLIGHT_TOGGLE: &str = "WM_AETHER_SPOTLIGHT_TOGGLE";
pub const MSG_SPOTLIGHT_RELOAD: &str = "WM_AETHER_SPOTLIGHT_RELOAD";
pub const MSG_SPOTLIGHT_ACTION: &str = "WM_AETHER_SPOTLIGHT_ACTION";

// Action WPARAM codes
pub const ACT_D2_RESTORE_BASELINE: usize = 1;
pub const ACT_D2_SAVE_BASELINE: usize = 2;
pub const ACT_D2_RESYNC: usize = 3;
pub const ACT_WIDGET_RESET_POS: usize = 1;
pub const ACT_WIDGET_SHOW_PEEK: usize = 2;
pub const ACT_POCKET_INGEST_INBOX: usize = 10;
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
    pub enable_island: bool,
    pub enable_pocket: bool,
    pub enable_spotlight: bool,
    pub launcher_hotkey_alt_a: bool,
    /// UI language BCP-47 code (one of 30 supported locales; auto-detected from Windows UI on first launch)
    pub language: String,
    /// `-1` = monitor with active cursor, `0..N` = specific display index (0 = primary)
    pub target_monitor: i32,
    /// Run modules as STA threads inside one AetherSuite.exe process instead of child processes
    pub single_process_mode: bool,
    /// Enable frosted-glass backdrop blur on widgets
    pub acrylic_blur_enabled: bool,
    /// Frosted blur intensity on widgets (0..220)
    pub acrylic_blur_opacity: u8,
    /// Launcher-only background mode: 0 = Opaque, 1 = Translucent, 2 = Frosted Blur
    pub launcher_surface_mode: u8,
    /// Launcher-only configurable blur strength (0..=100)
    pub launcher_blur_strength: u8,
    /// Ecosystem palette synchronisation (Aether Sync 2.0) on wallpaper or theme change
    pub sync_windows_accent: bool,
    pub sync_terminal_palette: bool,
    pub sync_vscode_palette: bool,
    pub sync_obsidian_theme: bool,
    pub sync_discord_theme: bool,
    pub sync_firefox_zen_theme: bool,
    pub hotkey_launcher: HotkeyBinding,
    pub hotkey_desktop2: HotkeyBinding,
    pub hotkey_widget: HotkeyBinding,
    pub hotkey_dashboard: HotkeyBinding,
    pub hotkey_pocket: HotkeyBinding,
    pub hotkey_island: HotkeyBinding,
    pub hotkey_spotlight: HotkeyBinding,
}

impl Default for SuiteConfig {
    fn default() -> Self {
        Self {
            enable_desktop2: true,
            enable_widget: true,
            enable_dashboard: true,
            enable_island: true,
            enable_pocket: true,
            enable_spotlight: true,
            launcher_hotkey_alt_a: true,
            language: "uk".to_string(),
            target_monitor: 0,
            single_process_mode: false,
            acrylic_blur_enabled: false,
            acrylic_blur_opacity: 85,
            launcher_surface_mode: 2,
            launcher_blur_strength: 70,
            sync_windows_accent: false,
            sync_terminal_palette: false,
            sync_vscode_palette: false,
            sync_obsidian_theme: false,
            sync_discord_theme: false,
            sync_firefox_zen_theme: false,
            hotkey_launcher: HotkeyBinding::new(0x0001, 0x41), // Alt + A
            hotkey_desktop2: HotkeyBinding::new(0x0001, 0xC0), // Alt + ~
            hotkey_widget: HotkeyBinding::new(0x0001, 0x4D),   // Alt + M
            hotkey_dashboard: HotkeyBinding::new(0x0001, 0x53), // Alt + S
            hotkey_pocket: HotkeyBinding::new(0x0001, 0x50),   // Alt + P
            hotkey_island: HotkeyBinding::new(0x0001, 0x49),   // Alt + I
            hotkey_spotlight: HotkeyBinding::new(0x0001, 0x20), // Alt + Space
        }
    }
}

impl SuiteConfig {
    pub fn lang(&self) -> crate::i18n::Lang {
        crate::i18n::Lang::from_code(&self.language)
    }

    pub fn path() -> PathBuf {
        exe_dir().join("suite_config.json")
    }

    /// Creates a default configuration pre-populated with the user's Windows UI language.
    pub fn default_with_system_language() -> Self {
        Self {
            language: crate::i18n::Lang::detect_system().code().to_string(),
            ..Self::default()
        }
    }

    /// Loads `SuiteConfig` from `path`.
    /// When the config file does not exist yet (first launch), auto-detects the Windows UI
    /// language and optionally persists the initialized config so all spawned modules start
    /// in the same locale without overwriting any existing user choice.
    pub fn load_from_path(path: &std::path::Path, persist_first_launch: bool) -> Self {
        if let Some(mut cfg) =
            crate::win_utils::read_json_with_retry_and_corrupt_backup::<Self>(path)
        {
            if cfg.language.trim().is_empty() {
                cfg.language = crate::i18n::Lang::detect_system().code().to_string();
            }
            return cfg;
        }
        let cfg = Self::default_with_system_language();
        if persist_first_launch && !path.exists() {
            if let Ok(json) = serde_json::to_string_pretty(&cfg) {
                let _ = crate::win_utils::atomic_write_file(path, json.as_bytes());
            }
        }
        cfg
    }

    pub fn load() -> Self {
        Self::load_from_path(&Self::path(), false)
    }

    /// First-launch entry point used by Launcher startup: detects and saves the Windows
    /// system language when `suite_config.json` does not exist yet.
    pub fn load_or_init_first_launch() -> Self {
        Self::load_from_path(&Self::path(), true)
    }

    pub fn save(&self) {
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = crate::win_utils::atomic_write_file(&Self::path(), json.as_bytes());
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
        if let Some(mut c) =
            crate::win_utils::read_json_with_retry_and_corrupt_backup::<Self>(&Self::path())
        {
            if c.backdrop_alpha <= 0 {
                c.backdrop_alpha = 135;
            }
            c.backdrop_alpha = c.backdrop_alpha.clamp(2, 245);
            return c;
        }
        Self::default()
    }

    pub fn save(&self) {
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = crate::win_utils::atomic_write_file(&Self::path(), json.as_bytes());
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
        if let Some(mut c) =
            crate::win_utils::read_json_with_retry_and_corrupt_backup::<Self>(&Self::path())
        {
            c.card_alpha = c.card_alpha.clamp(30, 230);
            return c;
        }
        Self::default()
    }

    pub fn save(&self) {
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = crate::win_utils::atomic_write_file(&Self::path(), json.as_bytes());
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub struct DashBlockCfg {
    pub id: String,
    pub enabled: bool,
}

pub fn default_dashboard_blocks() -> Vec<DashBlockCfg> {
    [
        "calendar",
        "media",
        "telemetry",
        "sliders",
        "toggles",
        "devbar",
        "actions",
        "themes",
    ]
    .iter()
    .map(|id| DashBlockCfg {
        id: (*id).to_string(),
        enabled: true,
    })
    .collect()
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "PascalCase", default)]
pub struct DashboardConfig {
    pub theme_index: usize,
    /// Optional manual city name for Open-Meteo weather (empty = automatic geolocation)
    pub weather_city: String,
    /// Show weather pill in Control Center header
    pub show_weather_pill: bool,
    /// Ordered list of toggleable Control Center sections
    pub blocks: Vec<DashBlockCfg>,
}

impl Default for DashboardConfig {
    fn default() -> Self {
        Self {
            theme_index: 0,
            weather_city: String::new(),
            show_weather_pill: true,
            blocks: default_dashboard_blocks(),
        }
    }
}

impl DashboardConfig {
    pub fn path() -> PathBuf {
        exe_dir().join("dashboard_config.json")
    }

    pub fn normalize_blocks(&mut self) {
        let defaults = default_dashboard_blocks();
        // Keep known unique blocks in user's order, then append any missing defaults
        let mut seen = Vec::new();
        self.blocks.retain(|b| {
            let known = defaults.iter().any(|d| d.id == b.id);
            if known && !seen.contains(&b.id) {
                seen.push(b.id.clone());
                true
            } else {
                false
            }
        });
        for d in defaults {
            if !seen.contains(&d.id) {
                self.blocks.push(d);
            }
        }
    }

    pub fn load() -> Self {
        if let Some(mut c) =
            crate::win_utils::read_json_with_retry_and_corrupt_backup::<Self>(&Self::path())
        {
            c.theme_index = c.theme_index.min(5);
            c.normalize_blocks();
            return c;
        }
        Self::default()
    }

    pub fn save(&self) {
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = crate::win_utils::atomic_write_file(&Self::path(), json.as_bytes());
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

impl Default for SuiteProfile {
    fn default() -> Self {
        Self {
            version: 2,
            suite: SuiteConfig::default(),
            desktop2: VeilConfig::default(),
            widget: WidgetConfig::default(),
            dashboard: DashboardConfig::default(),
        }
    }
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
        crate::win_utils::atomic_write_file(path, json.as_bytes()).map_err(|e| e.to_string())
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
        post_to_aether_windows(id, wparam, 0);
    }
}

pub fn broadcast_suite_reload_all() {
    broadcast_msg(MSG_SUITE_CONFIG_RELOAD, 0);
    broadcast_msg(MSG_THEME_SYNC, 0);
    broadcast_msg(MSG_DESKTOP2_RELOAD, 0);
    broadcast_msg(MSG_WIDGET_RELOAD, 0);
    broadcast_msg(MSG_DASHBOARD_RELOAD, 0);
    broadcast_msg(MSG_ISLAND_RELOAD, 0);
    broadcast_msg(MSG_POCKET_RELOAD, 0);
    broadcast_msg(MSG_SPOTLIGHT_RELOAD, 0);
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
    Island,
    Pocket,
    Spotlight,
}

/// Per-module spawn timestamp (ms) preventing duplicate rapid spawns before the new
/// process/thread reaches `CreateMutexW`.
static MODULE_SPAWN_STAMP_MS: [AtomicU64; 6] = [
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
];

impl SuiteModule {
    fn slot_index(self) -> usize {
        match self {
            Self::Desktop2 => 0,
            Self::Widget => 1,
            Self::Dashboard => 2,
            Self::Island => 3,
            Self::Pocket => 4,
            Self::Spotlight => 5,
        }
    }

    pub fn cli_name(self) -> &'static str {
        match self {
            Self::Desktop2 => "desktop2",
            Self::Widget => "widget",
            Self::Dashboard => "dashboard",
            Self::Island => "island",
            Self::Pocket => "pocket",
            Self::Spotlight => "spotlight",
        }
    }

    pub fn mutex_name(self) -> &'static str {
        match self {
            Self::Desktop2 => MUTEX_DESKTOP2,
            Self::Widget => MUTEX_WIDGET,
            Self::Dashboard => MUTEX_DASHBOARD,
            Self::Island => MUTEX_ISLAND,
            Self::Pocket => MUTEX_POCKET,
            Self::Spotlight => MUTEX_SPOTLIGHT,
        }
    }

    pub fn action_msg_name(self) -> &'static str {
        match self {
            Self::Desktop2 => MSG_DESKTOP2_ACTION,
            Self::Widget => MSG_WIDGET_ACTION,
            Self::Dashboard => MSG_DASHBOARD_ACTION,
            Self::Island => MSG_ISLAND_ACTION,
            Self::Pocket => MSG_POCKET_ACTION,
            Self::Spotlight => MSG_SPOTLIGHT_ACTION,
        }
    }

    pub fn toggle_msg_name(self) -> &'static str {
        match self {
            Self::Desktop2 => MSG_DESKTOP2_TOGGLE,
            Self::Widget => MSG_WIDGET_TOGGLE,
            Self::Dashboard => MSG_DASHBOARD_TOGGLE,
            Self::Island => MSG_ISLAND_TOGGLE,
            Self::Pocket => MSG_POCKET_TOGGLE,
            Self::Spotlight => MSG_SPOTLIGHT_TOGGLE,
        }
    }

    pub fn is_running(self) -> bool {
        is_mutex_alive(self.mutex_name())
    }

    pub fn start(self) {
        if self.is_running() {
            return;
        }
        let now_ms = unix_millis_stamp() as u64;
        let slot = &MODULE_SPAWN_STAMP_MS[self.slot_index()];
        let prev = slot.load(Ordering::Relaxed);
        if prev != 0 && now_ms.saturating_sub(prev) < 1200 {
            return;
        }
        if slot
            .compare_exchange(prev, now_ms, Ordering::SeqCst, Ordering::Relaxed)
            .is_err()
        {
            return;
        }

        let cfg = SuiteConfig::load();
        if cfg.single_process_mode {
            // Single-Process Mode: run module directly on an isolated STA UI thread inside AetherSuite.exe!
            std::thread::spawn(move || match self {
                Self::Desktop2 => crate::modules::desktop2::run(),
                Self::Widget => crate::modules::widget::run(),
                Self::Dashboard => crate::modules::dashboard::run(),
                Self::Island => crate::modules::island::run(),
                Self::Pocket => crate::modules::pocket::run(),
                Self::Spotlight => crate::modules::spotlight::run(),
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
        MODULE_SPAWN_STAMP_MS[self.slot_index()].store(0, Ordering::Relaxed);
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
            broadcast_msg(MSG_WIDGET_ACTION, ACT_WIDGET_SHOW_PEEK);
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
        (SuiteModule::Island, cfg.enable_island),
        (SuiteModule::Pocket, cfg.enable_pocket),
        (SuiteModule::Spotlight, cfg.enable_spotlight),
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
    SuiteModule::Island.stop();
    SuiteModule::Pocket.stop();
    SuiteModule::Spotlight.stop();
}

/// Waits up to `max_wait_ms` for all running suite modules to release their single-instance mutexes.
pub fn wait_all_modules_stopped(max_wait_ms: u64) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(max_wait_ms);
    let all = [
        SuiteModule::Desktop2,
        SuiteModule::Widget,
        SuiteModule::Dashboard,
        SuiteModule::Island,
        SuiteModule::Pocket,
        SuiteModule::Spotlight,
    ];
    while std::time::Instant::now() < deadline {
        if all.iter().all(|m| !m.is_running()) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}

// --- Unified Instant Suite Autostart (Task Scheduler `AtLogOn`, 0s delay + HKCU\Run fallback) ---

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn current_windows_user_id() -> String {
    let user = std::env::var("USERNAME").unwrap_or_default();
    let domain = std::env::var("USERDOMAIN").unwrap_or_default();
    if !domain.is_empty() && !user.is_empty() {
        format!("{}\\{}", domain, user)
    } else {
        user
    }
}

pub fn build_autostart_task_xml(exe_path: &str, work_dir: &str, user_id: &str) -> String {
    let exe_esc = xml_escape(exe_path);
    let dir_esc = xml_escape(work_dir);
    let user_esc = xml_escape(user_id);
    let user_tag = if user_esc.is_empty() {
        String::new()
    } else {
        format!("\r\n      <UserId>{user_esc}</UserId>")
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n\
<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\r\n\
  <RegistrationInfo>\r\n\
    <Description>Aether Suite instant logon autostart (zero StartupDelay)</Description>\r\n\
  </RegistrationInfo>\r\n\
  <Triggers>\r\n\
    <LogonTrigger>\r\n\
      <Enabled>true</Enabled>{user_tag}\r\n\
    </LogonTrigger>\r\n\
  </Triggers>\r\n\
  <Principals>\r\n\
    <Principal id=\"Author\">{user_tag}\r\n\
      <LogonType>InteractiveToken</LogonType>\r\n\
      <RunLevel>LeastPrivilege</RunLevel>\r\n\
    </Principal>\r\n\
  </Principals>\r\n\
  <Settings>\r\n\
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\r\n\
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\r\n\
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\r\n\
    <AllowHardTerminate>false</AllowHardTerminate>\r\n\
    <StartWhenAvailable>true</StartWhenAvailable>\r\n\
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>\r\n\
    <AllowStartOnDemand>true</AllowStartOnDemand>\r\n\
    <Enabled>true</Enabled>\r\n\
    <Hidden>false</Hidden>\r\n\
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>\r\n\
    <Priority>7</Priority>\r\n\
  </Settings>\r\n\
  <Actions Context=\"Author\">\r\n\
    <Exec>\r\n\
      <Command>{exe_esc}</Command>\r\n\
      <Arguments>--minimized</Arguments>\r\n\
      <WorkingDirectory>{dir_esc}</WorkingDirectory>\r\n\
    </Exec>\r\n\
  </Actions>\r\n\
</Task>\r\n"
    )
}

fn query_scheduled_task_exists() -> bool {
    std::process::Command::new("schtasks.exe")
        .args(["/Query", "/TN", SUITE_TASK_NAME])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn create_scheduled_task(exe: &str, work_dir: &str) -> bool {
    let user_id = current_windows_user_id();
    let xml = build_autostart_task_xml(exe, work_dir, &user_id);
    let mut utf16_bytes = Vec::with_capacity(2 + xml.len() * 2);
    // UTF-16LE BOM so schtasks.exe parses Cyrillic paths cleanly regardless of system codepage
    utf16_bytes.extend_from_slice(&[0xFF, 0xFE]);
    for u in xml.encode_utf16() {
        utf16_bytes.extend_from_slice(&u.to_le_bytes());
    }
    let tmp_path = std::env::temp_dir().join(format!("aether_task_{}.xml", unix_millis_stamp()));
    if std::fs::write(&tmp_path, &utf16_bytes).is_err() {
        return false;
    }
    let ok = std::process::Command::new("schtasks.exe")
        .args([
            "/Create",
            "/TN",
            SUITE_TASK_NAME,
            "/XML",
            &tmp_path.to_string_lossy(),
            "/F",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    let _ = std::fs::remove_file(&tmp_path);
    ok
}

fn delete_scheduled_task() {
    let _ = std::process::Command::new("schtasks.exe")
        .args(["/Delete", "/TN", SUITE_TASK_NAME, "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

fn set_hkcu_run_value(enable: bool, exe: &str) {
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
        if enable && !exe.is_empty() {
            let cmd = format!("\"{}\" --minimized", exe);
            let data_w = to_wide(&cmd);
            let bytes =
                std::slice::from_raw_parts(data_w.as_ptr() as *const u8, data_w.len() * 2);
            let _ = RegSetValueExW(hkey, PCWSTR(vn.as_ptr()), 0, REG_SZ, Some(bytes));
        } else {
            let _ = RegDeleteValueW(hkey, PCWSTR(vn.as_ptr()));
        }
        let _ = RegCloseKey(hkey);
    }
}

pub fn is_suite_autostart_enabled() -> bool {
    let cached = AUTOSTART_CACHE.load(Ordering::Relaxed);
    if cached >= 0 {
        return cached == 1;
    }
    let enabled = query_scheduled_task_exists()
        || reg_read_hkcu_string(RUN_REG_KEY, SUITE_RUN_VALUE_NAME).is_some();
    AUTOSTART_CACHE.store(if enabled { 1 } else { 0 }, Ordering::Relaxed);
    enabled
}

pub fn set_suite_autostart_enabled(enable: bool) {
    if enable {
        let exe = exe_path_string();
        let work_dir = exe_dir().to_string_lossy().into_owned();
        if !exe.is_empty() && create_scheduled_task(&exe, &work_dir) {
            // Remove slower HKCU\Run entry so Windows doesn't launch a duplicate later
            set_hkcu_run_value(false, "");
            AUTOSTART_CACHE.store(1, Ordering::Relaxed);
        } else {
            // Fallback to HKCU\Run if Task Scheduler is restricted by policy
            set_hkcu_run_value(true, &exe);
            AUTOSTART_CACHE.store(1, Ordering::Relaxed);
        }
    } else {
        delete_scheduled_task();
        set_hkcu_run_value(false, "");
        AUTOSTART_CACHE.store(0, Ordering::Relaxed);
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
        let _com = crate::win_utils::ComInitGuard::init_sta();
        let Ok(link): Result<IShellLinkW, _> =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
        else {
            return false;
        };
        let exe_w = to_wide(&exe);
        let dir_w = to_wide(&work_dir);
        let lang = SuiteConfig::load().lang();
        let desc_w = to_wide(crate::i18n::tr(
            lang,
            "Aether Suite — Лаунчер та налаштування віджетів Windows 11",
            "Aether Suite — Windows 11 Widget Launcher & Settings",
        ));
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

fn is_vscode_visual_theme_key(key: &str) -> bool {
    matches!(
        key,
        "workbench.colorTheme"
            | "workbench.iconTheme"
            | "workbench.productIconTheme"
            | "workbench.colorCustomizations"
            | "editor.tokenColorCustomizations"
            | "editor.semanticTokenColorCustomizations"
            | "window.titleBarStyle"
            | "workbench.list.smoothScrolling"
            | "workbench.tree.indent"
            | "workbench.tree.renderIndentGuides"
            | "editor.cursorBlinking"
            | "editor.cursorSmoothCaretAnimation"
            | "editor.cursorStyle"
            | "editor.cursorWidth"
            | "editor.smoothScrolling"
            | "editor.bracketPairColorization.enabled"
            | "editor.guides.bracketPairs"
            | "editor.guides.indentation"
            | "editor.renderLineHighlight"
            | "editor.scrollbar.verticalScrollbarSize"
            | "editor.scrollbar.horizontalScrollbarSize"
            | "terminal.integrated.smoothScrolling"
    ) || key.starts_with("catppuccin.")
        || key.starts_with("material-icon-theme.")
}

fn is_vscode_optional_font_key(key: &str) -> bool {
    matches!(
        key,
        "editor.fontFamily"
            | "editor.fontLigatures"
            | "editor.lineHeight"
            | "editor.letterSpacing"
            | "editor.padding"
            | "terminal.integrated.fontFamily"
    )
}

/// Non-destructively merges visual theme keys from `preset_raw` into an existing user
/// `settings.json` (with full JSONC comment & trailing-comma support), preserving all
/// unrelated IDE/SDK/proxy/extension settings.
pub(crate) fn merge_vscode_preset_jsonc(
    existing_raw: Option<&str>,
    preset_raw: &str,
) -> Result<String, String> {
    use serde_json::Value;

    let preset_val = crate::win_utils::parse_jsonc_value(preset_raw)
        .map_err(|e| format!("Invalid preset JSON: {}", e))?;
    let Some(preset_obj) = preset_val.as_object() else {
        return Err("Preset root must be a JSON object".to_string());
    };

    let mut target_val = match existing_raw {
        Some(raw) if !raw.trim().is_empty() => crate::win_utils::parse_jsonc_value(raw)
            .map_err(|e| format!("Existing settings.json has invalid JSONC syntax: {}", e))?,
        _ => Value::Object(serde_json::Map::new()),
    };
    let Some(target_obj) = target_val.as_object_mut() else {
        return Err("Existing settings.json root is not a JSON object".to_string());
    };

    for (k, v) in preset_obj {
        if matches!(
            k.as_str(),
            "workbench.colorCustomizations"
                | "editor.tokenColorCustomizations"
                | "editor.semanticTokenColorCustomizations"
        ) {
            if let Some(src_map) = v.as_object() {
                let dst_entry = target_obj
                    .entry(k.clone())
                    .or_insert_with(|| Value::Object(serde_json::Map::new()));
                if let Some(dst_map) = dst_entry.as_object_mut() {
                    for (sub_k, sub_v) in src_map {
                        dst_map.insert(sub_k.clone(), sub_v.clone());
                    }
                    continue;
                }
            }
        }
        if is_vscode_visual_theme_key(k) {
            target_obj.insert(k.clone(), v.clone());
        } else if is_vscode_optional_font_key(k) && !target_obj.contains_key(k) {
            target_obj.insert(k.clone(), v.clone());
        }
    }

    serde_json::to_string_pretty(&target_val).map_err(|e| e.to_string())
}

pub fn apply_vscode_preset(preset_id: &str) -> Result<String, String> {
    let lang = SuiteConfig::load().lang();
    let Some(presets_dir) = find_repo_asset_dir("vscode\\presets") else {
        return Err(crate::i18n::tr(
            lang,
            "Папку vscode\\presets не знайдено",
            "vscode\\presets folder not found",
        )
        .to_string());
    };
    let preset_file = presets_dir.join(format!("{}.settings.json", preset_id));
    if !preset_file.is_file() {
        return Err(format!(
            "{} {} {}",
            crate::i18n::tr(lang, "Пресет", "Preset"),
            preset_id,
            crate::i18n::tr(lang, "не знайдено", "not found")
        ));
    }
    let preset_raw = std::fs::read_to_string(&preset_file).map_err(|e| e.to_string())?;

    let Ok(appdata) = std::env::var("APPDATA") else {
        return Err(
            crate::i18n::tr(lang, "Не знайдено %APPDATA%", "%APPDATA% not found").to_string(),
        );
    };
    let vsc_user = PathBuf::from(appdata).join("Code").join("User");
    std::fs::create_dir_all(&vsc_user).map_err(|e| e.to_string())?;
    let settings_path = vsc_user.join("settings.json");

    let existing_raw = if settings_path.is_file() {
        let bak = vsc_user.join(format!("settings.backup_{}.json", unix_millis_stamp()));
        std::fs::copy(&settings_path, &bak).map_err(|e| {
            format!(
                "{}: {}",
                crate::i18n::tr(
                    lang,
                    "Не вдалося створити резервну копію settings.json",
                    "Failed to create settings.json backup"
                ),
                e
            )
        })?;
        Some(std::fs::read_to_string(&settings_path).map_err(|e| e.to_string())?)
    } else {
        None
    };

    let merged_json = merge_vscode_preset_jsonc(existing_raw.as_deref(), &preset_raw)?;
    crate::win_utils::atomic_write_file(&settings_path, merged_json.as_bytes()).map_err(|e| {
        format!(
            "{}: {}",
            crate::i18n::tr(lang, "Помилка запису", "Write error"),
            e
        )
    })?;

    Ok(format!(
        "{} '{}' {}",
        crate::i18n::tr(lang, "Пресет VS Code", "VS Code preset"),
        preset_id,
        crate::i18n::tr(lang, "застосовано", "applied")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autostart_task_xml_escapes_paths_and_allows_battery_start() {
        let xml = build_autostart_task_xml(
            r"C:\Users\Богдан\A&B\AetherSuite.exe",
            r"C:\Users\Богдан\A&B",
            r"DESKTOP\Богдан",
        );
        assert!(xml.contains("<LogonTrigger>"));
        assert!(xml.contains(r"<UserId>DESKTOP\Богдан</UserId>"));
        assert!(xml.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"));
        assert!(xml.contains("<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(xml.contains(r"<Command>C:\Users\Богдан\A&amp;B\AetherSuite.exe</Command>"));
        assert!(xml.contains("<Arguments>--minimized</Arguments>"));
    }

    #[test]
    fn merge_vscode_preset_preserves_user_settings_and_supports_jsonc() {
        let existing = r##"{
            // User's custom SDK & proxy settings
            "rust-analyzer.server.path": "C:\\cargo\\bin\\rust-analyzer.exe",
            "http.proxy": "http://127.0.0.1:7890",
            "github.copilot.enable": { "*": true },
            "editor.fontFamily": "JetBrains Mono",
            "workbench.colorCustomizations": {
                "[Solarized Dark]": { "editor.background": "#002b36" },
            }, /* trailing comma above */
        }"##;
        let preset = r##"{
            "github.copilot.enable": { "*": false },
            "files.autoSave": "afterDelay",
            "workbench.colorTheme": "Catppuccin Mocha",
            "editor.fontFamily": "Cascadia Code",
            "editor.lineHeight": 1.6,
            "workbench.colorCustomizations": {
                "[Catppuccin Mocha]": { "editor.background": "#0f0c18" }
            }
        }"##;

        let merged = merge_vscode_preset_jsonc(Some(existing), preset).expect("JSONC merge");
        let parsed: serde_json::Value = serde_json::from_str(&merged).unwrap();

        // User settings untouched:
        assert_eq!(
            parsed["rust-analyzer.server.path"].as_str(),
            Some(r"C:\cargo\bin\rust-analyzer.exe")
        );
        assert_eq!(parsed["http.proxy"].as_str(), Some("http://127.0.0.1:7890"));
        assert_eq!(parsed["github.copilot.enable"]["*"].as_bool(), Some(true));
        assert!(parsed.get("files.autoSave").is_none());
        // User's explicit font preserved, missing lineHeight added:
        assert_eq!(parsed["editor.fontFamily"].as_str(), Some("JetBrains Mono"));
        assert_eq!(parsed["editor.lineHeight"].as_f64(), Some(1.6));
        // Theme updated and colorCustomizations deep-merged:
        assert_eq!(
            parsed["workbench.colorTheme"].as_str(),
            Some("Catppuccin Mocha")
        );
        assert_eq!(
            parsed["workbench.colorCustomizations"]["[Solarized Dark]"]["editor.background"]
                .as_str(),
            Some("#002b36")
        );
        assert_eq!(
            parsed["workbench.colorCustomizations"]["[Catppuccin Mocha]"]["editor.background"]
                .as_str(),
            Some("#0f0c18")
        );

        // Invalid existing JSONC must return Err rather than overwriting:
        assert!(merge_vscode_preset_jsonc(Some("{ broken json "), preset).is_err());
    }

    #[test]
    fn suite_config_first_launch_persists_system_language_and_preserves_existing() {
        let dir = std::env::temp_dir().join(format!(
            "aether_suite_first_launch_lang_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg_path = dir.join("suite_config.json");

        // 1. First launch (file absent): detects system language and writes suite_config.json
        let expected_sys = crate::i18n::Lang::detect_system();
        let first = SuiteConfig::load_from_path(&cfg_path, true);
        assert_eq!(first.lang(), expected_sys);
        assert_eq!(first.language, expected_sys.code());
        assert!(cfg_path.is_file());

        // 2. Subsequent launches preserve an explicit user choice (e.g. Japanese)
        let mut custom = first.clone();
        custom.language = crate::i18n::Lang::Ja.code().to_string();
        let json = serde_json::to_string_pretty(&custom).unwrap();
        crate::win_utils::atomic_write_file(&cfg_path, json.as_bytes()).unwrap();

        let reloaded = SuiteConfig::load_from_path(&cfg_path, true);
        assert_eq!(reloaded.lang(), crate::i18n::Lang::Ja);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
