//! Pure Rust ViewModel for Aether Suite Launcher.
//!
//! Zero Win32/GDI+ dependencies: all tab state transitions, hotkey validation/recording,
//! dashboard block ordering, slider quantization, weather city editing, and
//! `ConfigRepository`-backed profile export/import are fully unit-testable in isolation.

use crate::core::config_store::ConfigRepository;
use crate::i18n::{tr, Lang};
use crate::services::theme_sync::EcosystemSyncTargets;
use crate::suite_ipc::{
    DashboardConfig, HotkeyBinding, SuiteConfig, SuiteProfile, VeilConfig, WidgetConfig,
};

use super::model::LauncherState;

// Standard Windows virtual-key codes (mirrors Win32 VK_* constants without importing windows crate)
pub const VK_BACK_CODE: u32 = 0x08;
pub const VK_RETURN_CODE: u32 = 0x0D;
pub const VK_SHIFT_CODE: u32 = 0x10;
pub const VK_CONTROL_CODE: u32 = 0x11;
pub const VK_MENU_CODE: u32 = 0x12;
pub const VK_ESCAPE_CODE: u32 = 0x1B;
pub const VK_LWIN_CODE: u32 = 0x5B;
pub const VK_RWIN_CODE: u32 = 0x5C;
pub const VK_F1_CODE: u32 = 0x70;
pub const VK_F12_CODE: u32 = 0x7B;
pub const VK_LSHIFT_CODE: u32 = 0xA0;
pub const VK_RSHIFT_CODE: u32 = 0xA1;
pub const VK_LCONTROL_CODE: u32 = 0xA2;
pub const VK_RCONTROL_CODE: u32 = 0xA3;
pub const VK_LMENU_CODE: u32 = 0xA4;
pub const VK_RMENU_CODE: u32 = 0xA5;

/// Pure commands handled by `LauncherViewModel::dispatch`.
#[derive(Clone)]
pub enum LauncherCmd {
    SelectTab(usize),
    ScrollBy(i32),
    ToggleRecordHotkey(usize),
    ResetHotkeys,
    ToggleLanguage,
    ToggleLangPicker,
    SelectLanguage(Lang),
    ToggleLauncherHotkey,
    SetLauncherSurfaceMode(u8),
    SetLauncherBlurRatio(f64),
    ToggleAcrylicBlur,
    SetAcrylicOpacityRatio(f64),
    CycleTargetMonitor { monitor_count: usize },
    SetD2BackdropRatio(f64),
    SetD2GridMode(bool),
    SetD2GlassTint(i32),
    ToggleD2TopBar,
    ToggleD2SingleClick,
    SetWidgetDensityRatio(f64),
    ToggleWidgetCompact,
    ToggleWidgetAlwaysOnTop,
    SelectTheme(usize),
    BeginEditCity,
    CancelEditCity,
    PushCityChar(char),
    PopCityChar,
    SaveCity,
    ClearCity,
    ToggleWeatherPill,
    ToggleDashBlock(usize),
    MoveDashBlock { idx: usize, delta: i32 },
    ToggleSyncWinAccent,
    ToggleSyncTerminal,
    ToggleSyncVsCode,
    ToggleSyncObsidian,
    ToggleSyncDiscord,
    ToggleSyncFirefoxZen,
}

/// Side effects requested by `LauncherViewModel` and executed by the thin Win32 host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LauncherEffect {
    SaveSuiteConfig,
    SaveVeilConfig,
    SaveWidgetConfig,
    SaveDashboardConfig,
    ReloadSubConfigs,
    ReloadActiveTheme,
    ApplyHotkeyRegistration,
    ApplyBlurNow,
    BroadcastSuiteConfigReload,
    BroadcastSuiteReloadAll,
    BroadcastDesktop2Reload,
    BroadcastWidgetReload,
    BroadcastDashboardReload,
    BroadcastThemeSync,
    SyncEcosystem(EcosystemSyncTargets),
    ShowToast { msg: String, is_err: bool },
    Render,
}

/// Outcome of validating a recorded hotkey keystroke before OS-level `RegisterHotKey` probing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HotkeyValidation {
    /// Not currently recording any hotkey slot.
    Inactive,
    /// User pressed Escape; recording cancelled.
    Cancelled,
    /// Pure modifier key press (Shift/Ctrl/Alt/Win) — wait for main key.
    IgnorePureModifier,
    /// Invalid combination (e.g. non-F1..F12 key with zero modifiers or duplicate within Suite).
    Rejected(String),
    /// Valid candidate ready for OS conflict probe & commit.
    Ready {
        slot: usize,
        candidate: HotkeyBinding,
        changed: bool,
    },
}

pub struct LauncherViewModel {
    pub state: LauncherState,
}

impl LauncherViewModel {
    pub fn new(state: LauncherState) -> Self {
        Self { state }
    }

    pub fn default_state() -> Self {
        Self::new(LauncherState::default())
    }

    /// Quantize normalized slider position (`0.0..=1.0`) to Desktop 2.0 `backdrop_alpha` (`2..=245`).
    pub fn backdrop_alpha_from_ratio(ratio: f64) -> i32 {
        let clamped = ratio.clamp(0.0, 1.0);
        let pct = (clamped * 100.0).round();
        ((245.0 * (1.0 - pct / 100.0)).round() as i32).clamp(2, 245)
    }

    /// Quantize normalized slider position (`0.0..=1.0`) to Media Widget `card_alpha` (`30..=230`).
    pub fn widget_alpha_from_ratio(ratio: f64) -> i32 {
        let clamped = ratio.clamp(0.0, 1.0);
        ((30.0 + clamped * 200.0).round() as i32).clamp(30, 230)
    }

    /// Quantize normalized slider position (`0.0..=1.0`) to Acrylic blur opacity (`0..=220`).
    pub fn acrylic_opacity_from_ratio(ratio: f64) -> u8 {
        let clamped = ratio.clamp(0.0, 1.0);
        ((clamped * 220.0).round() as i32).clamp(0, 220) as u8
    }

    /// Pure hotkey validation (no Win32 calls): checks Escape, pure modifiers,
    /// modifier requirement (except F1–F12), and duplicates across all 6 Suite modules.
    pub fn validate_hotkey_input(&mut self, mods: u32, vk: u32) -> HotkeyValidation {
        let Some(slot) = self.state.recording_hotkey else {
            return HotkeyValidation::Inactive;
        };
        if vk == VK_ESCAPE_CODE {
            self.state.recording_hotkey = None;
            return HotkeyValidation::Cancelled;
        }
        if matches!(
            vk,
            VK_SHIFT_CODE
                | VK_LSHIFT_CODE
                | VK_RSHIFT_CODE
                | VK_CONTROL_CODE
                | VK_LCONTROL_CODE
                | VK_RCONTROL_CODE
                | VK_MENU_CODE
                | VK_LMENU_CODE
                | VK_RMENU_CODE
                | VK_LWIN_CODE
                | VK_RWIN_CODE
        ) {
            return HotkeyValidation::IgnorePureModifier;
        }

        let is_fn_key = (VK_F1_CODE..=VK_F12_CODE).contains(&vk);
        if mods == 0 && !is_fn_key {
            return HotkeyValidation::Rejected(
                tr(
                    self.state.lang(),
                    "Додай модифікатор (Alt / Ctrl / Shift / Win) або F1–F12",
                    "Add a modifier (Alt / Ctrl / Shift / Win) or use F1–F12",
                )
                .to_string(),
            );
        }

        let candidate = HotkeyBinding::new(mods, vk);
        let existing = [
            self.state.suite_cfg.hotkey_launcher,
            self.state.suite_cfg.hotkey_desktop2,
            self.state.suite_cfg.hotkey_widget,
            self.state.suite_cfg.hotkey_dashboard,
            self.state.suite_cfg.hotkey_pocket,
            self.state.suite_cfg.hotkey_island,
            self.state.suite_cfg.hotkey_spotlight,
        ];
        if existing
            .iter()
            .enumerate()
            .any(|(i, &b)| i != slot && b == candidate)
        {
            return HotkeyValidation::Rejected(
                tr(
                    self.state.lang(),
                    "Ця комбінація вже використовується іншим модулем Suite",
                    "This shortcut is already used by another Suite module",
                )
                .to_string(),
            );
        }

        let changed = existing.get(slot).copied() != Some(candidate);
        HotkeyValidation::Ready {
            slot,
            candidate,
            changed,
        }
    }

    /// Commit a validated hotkey into `SuiteConfig` and emit persistence/reload effects.
    pub fn commit_hotkey(&mut self, slot: usize, candidate: HotkeyBinding) -> Vec<LauncherEffect> {
        match slot {
            0 => self.state.suite_cfg.hotkey_launcher = candidate,
            1 => self.state.suite_cfg.hotkey_desktop2 = candidate,
            2 => self.state.suite_cfg.hotkey_widget = candidate,
            3 => self.state.suite_cfg.hotkey_dashboard = candidate,
            4 => self.state.suite_cfg.hotkey_pocket = candidate,
            5 => self.state.suite_cfg.hotkey_island = candidate,
            _ => self.state.suite_cfg.hotkey_spotlight = candidate,
        }
        self.state.recording_hotkey = None;
        vec![
            LauncherEffect::SaveSuiteConfig,
            LauncherEffect::ApplyHotkeyRegistration,
            LauncherEffect::BroadcastSuiteConfigReload,
        ]
    }

    /// Build a portable `SuiteProfile` snapshot from current ViewModel configs.
    pub fn capture_profile(&self) -> SuiteProfile {
        SuiteProfile {
            version: 2,
            suite: self.state.suite_cfg.clone(),
            desktop2: self.state.veil_cfg.clone(),
            widget: self.state.widget_cfg.clone(),
            dashboard: self.state.dash_cfg.clone(),
        }
    }

    /// Export current configs to any `ConfigRepository<SuiteProfile>` (JSON file or in-memory test store).
    pub fn export_profile_to_repo(&self, repo: &dyn ConfigRepository<SuiteProfile>) {
        let profile = self.capture_profile();
        repo.save(&profile);
    }

    /// Import a `SuiteProfile` from any `ConfigRepository<SuiteProfile>`, update state,
    /// normalize dashboard blocks, and return effects to persist and reload all modules.
    pub fn import_profile_from_repo(
        &mut self,
        repo: &dyn ConfigRepository<SuiteProfile>,
    ) -> Vec<LauncherEffect> {
        let mut prof = repo.load();
        prof.dashboard.theme_index = prof.dashboard.theme_index.min(5);
        prof.dashboard.normalize_blocks();
        prof.desktop2.backdrop_alpha = prof.desktop2.backdrop_alpha.clamp(2, 245);
        prof.widget.card_alpha = prof.widget.card_alpha.clamp(30, 230);

        self.state.suite_cfg = prof.suite;
        self.state.veil_cfg = prof.desktop2;
        self.state.widget_cfg = prof.widget;
        self.state.dash_cfg = prof.dashboard;
        self.state.editing_city = false;
        self.state.recording_hotkey = None;
        self.state.city_input_buf = self.state.dash_cfg.weather_city.clone();

        vec![
            LauncherEffect::SaveSuiteConfig,
            LauncherEffect::SaveVeilConfig,
            LauncherEffect::SaveWidgetConfig,
            LauncherEffect::SaveDashboardConfig,
            LauncherEffect::ReloadActiveTheme,
            LauncherEffect::ApplyHotkeyRegistration,
            LauncherEffect::ApplyBlurNow,
            LauncherEffect::BroadcastSuiteReloadAll,
            LauncherEffect::ShowToast {
                msg: tr(
                    self.state.lang(),
                    "Профіль імпортовано та застосовано",
                    "Profile imported and applied",
                )
                .to_string(),
                is_err: false,
            },
        ]
    }

    /// Replace all 4 loaded configs (used on external reload / window show).
    pub fn sync_configs(
        &mut self,
        suite_cfg: SuiteConfig,
        veil_cfg: VeilConfig,
        widget_cfg: WidgetConfig,
        dash_cfg: DashboardConfig,
    ) {
        self.state.suite_cfg = suite_cfg;
        self.state.veil_cfg = veil_cfg;
        self.state.widget_cfg = widget_cfg;
        self.state.dash_cfg = dash_cfg;
        if !self.state.editing_city {
            self.state.city_input_buf = self.state.dash_cfg.weather_city.clone();
        }
    }

    /// Pure unidirectional command dispatcher.
    pub fn dispatch(&mut self, cmd: LauncherCmd) -> Vec<LauncherEffect> {
        match cmd {
            LauncherCmd::SelectTab(idx) => {
                self.state.active_tab = idx;
                self.state.scroll_y = 0;
                self.state.recording_hotkey = None;
                self.state.lang_picker_open = false;
                self.state.editing_city = false;
                vec![LauncherEffect::ReloadSubConfigs, LauncherEffect::Render]
            }
            LauncherCmd::ScrollBy(delta) => {
                if self.state.max_scroll <= 0 {
                    return Vec::new();
                }
                let next = (self.state.scroll_y + delta).clamp(0, self.state.max_scroll);
                if next != self.state.scroll_y {
                    self.state.scroll_y = next;
                    vec![LauncherEffect::Render]
                } else {
                    Vec::new()
                }
            }
            LauncherCmd::ToggleRecordHotkey(slot) => {
                self.state.editing_city = false;
                if self.state.recording_hotkey == Some(slot) {
                    self.state.recording_hotkey = None;
                } else {
                    self.state.recording_hotkey = Some(slot);
                }
                vec![LauncherEffect::Render]
            }
            LauncherCmd::ResetHotkeys => {
                let def = SuiteConfig::default();
                self.state.suite_cfg.hotkey_launcher = def.hotkey_launcher;
                self.state.suite_cfg.hotkey_desktop2 = def.hotkey_desktop2;
                self.state.suite_cfg.hotkey_widget = def.hotkey_widget;
                self.state.suite_cfg.hotkey_dashboard = def.hotkey_dashboard;
                self.state.suite_cfg.hotkey_pocket = def.hotkey_pocket;
                self.state.suite_cfg.hotkey_island = def.hotkey_island;
                self.state.suite_cfg.hotkey_spotlight = def.hotkey_spotlight;
                self.state.recording_hotkey = None;
                let msg = tr(
                    self.state.lang(),
                    "Усі гарячі клавіші скинуто до стандартних",
                    "All hotkeys reset to defaults",
                )
                .to_string();
                vec![
                    LauncherEffect::SaveSuiteConfig,
                    LauncherEffect::ApplyHotkeyRegistration,
                    LauncherEffect::BroadcastSuiteConfigReload,
                    LauncherEffect::ShowToast { msg, is_err: false },
                ]
            }
            LauncherCmd::ToggleLanguage => {
                let next = self.state.lang().toggle();
                self.state.suite_cfg.language = next.code().to_string();
                let msg = format!(
                    "{}: {}",
                    tr(next, "Мову змінено", "Language changed"),
                    next.display_name()
                );
                vec![
                    LauncherEffect::SaveSuiteConfig,
                    LauncherEffect::BroadcastSuiteReloadAll,
                    LauncherEffect::ShowToast { msg, is_err: false },
                ]
            }
            LauncherCmd::ToggleLangPicker => {
                self.state.lang_picker_open = !self.state.lang_picker_open;
                vec![LauncherEffect::Render]
            }
            LauncherCmd::SelectLanguage(next) => {
                self.state.lang_picker_open = false;
                self.state.suite_cfg.language = next.code().to_string();
                let msg = format!(
                    "{}: {}",
                    tr(next, "Мову змінено", "Language changed"),
                    next.display_name()
                );
                vec![
                    LauncherEffect::SaveSuiteConfig,
                    LauncherEffect::BroadcastSuiteReloadAll,
                    LauncherEffect::ShowToast { msg, is_err: false },
                ]
            }
            LauncherCmd::ToggleLauncherHotkey => {
                self.state.suite_cfg.launcher_hotkey_alt_a =
                    !self.state.suite_cfg.launcher_hotkey_alt_a;
                vec![
                    LauncherEffect::SaveSuiteConfig,
                    LauncherEffect::ApplyHotkeyRegistration,
                    LauncherEffect::Render,
                ]
            }
            LauncherCmd::ToggleAcrylicBlur => {
                self.state.suite_cfg.acrylic_blur_enabled =
                    !self.state.suite_cfg.acrylic_blur_enabled;
                let lang = self.state.lang();
                let msg = if self.state.suite_cfg.acrylic_blur_enabled {
                    tr(
                        lang,
                        "Розмиття фону (Frosted Glass Blur) увімкнено",
                        "Frosted Glass Blur enabled",
                    )
                } else {
                    tr(
                        lang,
                        "Розмиття фону вимкнено",
                        "Frosted Glass Blur disabled",
                    )
                }
                .to_string();
                vec![
                    LauncherEffect::SaveSuiteConfig,
                    LauncherEffect::ApplyBlurNow,
                    LauncherEffect::BroadcastSuiteConfigReload,
                    LauncherEffect::ShowToast { msg, is_err: false },
                ]
            }
            LauncherCmd::SetLauncherSurfaceMode(mode) => {
                let next = mode.min(2);
                if self.state.suite_cfg.launcher_surface_mode == next {
                    return Vec::new();
                }
                self.state.suite_cfg.launcher_surface_mode = next;
                let lang = self.state.lang();
                let msg = match next {
                    0 => tr(lang, "Лаунчер: непрозорий режим", "Launcher: opaque mode"),
                    1 => tr(lang, "Лаунчер: прозорий режим", "Launcher: translucent mode"),
                    _ => tr(lang, "Лаунчер: розмиття фону", "Launcher: frosted blur"),
                }
                .to_string();
                vec![
                    LauncherEffect::SaveSuiteConfig,
                    LauncherEffect::ApplyBlurNow,
                    LauncherEffect::ShowToast { msg, is_err: false },
                ]
            }
            LauncherCmd::SetLauncherBlurRatio(ratio) => {
                let val = (ratio.clamp(0.0, 1.0) * 100.0).round().clamp(0.0, 100.0) as u8;
                if self.state.suite_cfg.launcher_blur_strength != val {
                    self.state.suite_cfg.launcher_blur_strength = val;
                    vec![LauncherEffect::SaveSuiteConfig, LauncherEffect::Render]
                } else {
                    Vec::new()
                }
            }
            LauncherCmd::SetAcrylicOpacityRatio(ratio) => {
                let op = Self::acrylic_opacity_from_ratio(ratio);
                if self.state.suite_cfg.acrylic_blur_opacity != op {
                    self.state.suite_cfg.acrylic_blur_opacity = op;
                    vec![
                        LauncherEffect::SaveSuiteConfig,
                        LauncherEffect::ApplyBlurNow,
                        LauncherEffect::BroadcastSuiteConfigReload,
                        LauncherEffect::Render,
                    ]
                } else {
                    Vec::new()
                }
            }
            LauncherCmd::CycleTargetMonitor { monitor_count } => {
                let count = monitor_count.max(1) as i32;
                let next = if self.state.suite_cfg.target_monitor < 0 {
                    0
                } else if self.state.suite_cfg.target_monitor + 1 < count {
                    self.state.suite_cfg.target_monitor + 1
                } else {
                    -1
                };
                self.state.suite_cfg.target_monitor = next;
                let lang = self.state.lang();
                let msg = if next < 0 {
                    tr(
                        lang,
                        "Монітор: автоматично за активним курсором",
                        "Display: automatically follow active cursor",
                    )
                    .to_string()
                } else {
                    format!(
                        "{} {}",
                        tr(lang, "Цільовий монітор: Монітор", "Target display: Monitor"),
                        next + 1
                    )
                };
                vec![
                    LauncherEffect::SaveSuiteConfig,
                    LauncherEffect::BroadcastSuiteConfigReload,
                    LauncherEffect::ShowToast { msg, is_err: false },
                ]
            }
            LauncherCmd::SetD2BackdropRatio(ratio) => {
                let alpha = Self::backdrop_alpha_from_ratio(ratio);
                if self.state.veil_cfg.backdrop_alpha != alpha {
                    self.state.veil_cfg.backdrop_alpha = alpha;
                    vec![
                        LauncherEffect::SaveVeilConfig,
                        LauncherEffect::BroadcastDesktop2Reload,
                        LauncherEffect::Render,
                    ]
                } else {
                    Vec::new()
                }
            }
            LauncherCmd::SetD2GridMode(grid) => {
                self.state.veil_cfg.grid_snap_mode = grid;
                vec![
                    LauncherEffect::SaveVeilConfig,
                    LauncherEffect::BroadcastDesktop2Reload,
                    LauncherEffect::Render,
                ]
            }
            LauncherCmd::SetD2GlassTint(tint) => {
                self.state.veil_cfg.glass_tint_index = tint;
                vec![
                    LauncherEffect::SaveVeilConfig,
                    LauncherEffect::BroadcastDesktop2Reload,
                    LauncherEffect::Render,
                ]
            }
            LauncherCmd::ToggleD2TopBar => {
                self.state.veil_cfg.top_edge_trigger_enabled =
                    !self.state.veil_cfg.top_edge_trigger_enabled;
                vec![
                    LauncherEffect::SaveVeilConfig,
                    LauncherEffect::BroadcastDesktop2Reload,
                    LauncherEffect::Render,
                ]
            }
            LauncherCmd::ToggleD2SingleClick => {
                self.state.veil_cfg.single_click_launch = !self.state.veil_cfg.single_click_launch;
                vec![
                    LauncherEffect::SaveVeilConfig,
                    LauncherEffect::BroadcastDesktop2Reload,
                    LauncherEffect::Render,
                ]
            }
            LauncherCmd::SetWidgetDensityRatio(ratio) => {
                let alpha = Self::widget_alpha_from_ratio(ratio);
                if self.state.widget_cfg.card_alpha != alpha {
                    self.state.widget_cfg.card_alpha = alpha;
                    vec![
                        LauncherEffect::SaveWidgetConfig,
                        LauncherEffect::BroadcastWidgetReload,
                        LauncherEffect::Render,
                    ]
                } else {
                    Vec::new()
                }
            }
            LauncherCmd::ToggleWidgetCompact => {
                self.state.widget_cfg.compact_mode = !self.state.widget_cfg.compact_mode;
                vec![
                    LauncherEffect::SaveWidgetConfig,
                    LauncherEffect::BroadcastWidgetReload,
                    LauncherEffect::Render,
                ]
            }
            LauncherCmd::ToggleWidgetAlwaysOnTop => {
                self.state.widget_cfg.always_on_top = !self.state.widget_cfg.always_on_top;
                vec![
                    LauncherEffect::SaveWidgetConfig,
                    LauncherEffect::BroadcastWidgetReload,
                    LauncherEffect::Render,
                ]
            }
            LauncherCmd::SelectTheme(idx) => {
                let next = idx.min(5);
                if self.state.dash_cfg.theme_index == next {
                    return Vec::new();
                }
                self.state.dash_cfg.theme_index = next;
                let msg = tr(
                    self.state.lang(),
                    "Тему синхронізовано на всіх віджетах",
                    "Theme synced across all widgets",
                )
                .to_string();
                let mut fx = vec![
                    LauncherEffect::SaveDashboardConfig,
                    LauncherEffect::ReloadActiveTheme,
                    LauncherEffect::BroadcastThemeSync,
                ];
                let targets = EcosystemSyncTargets::from_suite_cfg(&self.state.suite_cfg);
                if targets.any() {
                    fx.push(LauncherEffect::SyncEcosystem(targets));
                }
                fx.push(LauncherEffect::ShowToast { msg, is_err: false });
                fx
            }
            LauncherCmd::BeginEditCity => {
                self.state.recording_hotkey = None;
                self.state.editing_city = true;
                self.state.city_input_buf = self.state.dash_cfg.weather_city.clone();
                vec![LauncherEffect::Render]
            }
            LauncherCmd::CancelEditCity => {
                self.state.editing_city = false;
                self.state.city_input_buf = self.state.dash_cfg.weather_city.clone();
                vec![LauncherEffect::Render]
            }
            LauncherCmd::PushCityChar(ch) => {
                if self.state.editing_city && !ch.is_control() && self.state.city_input_buf.chars().count() < 42 {
                    self.state.city_input_buf.push(ch);
                    vec![LauncherEffect::Render]
                } else {
                    Vec::new()
                }
            }
            LauncherCmd::PopCityChar => {
                if self.state.editing_city {
                    self.state.city_input_buf.pop();
                    vec![LauncherEffect::Render]
                } else {
                    Vec::new()
                }
            }
            LauncherCmd::SaveCity => {
                let city = if self.state.editing_city {
                    self.state.city_input_buf.trim().to_string()
                } else {
                    self.state.dash_cfg.weather_city.trim().to_string()
                };
                self.state.editing_city = false;
                self.state.dash_cfg.weather_city = city.clone();
                let lang = self.state.lang();
                let msg = if city.is_empty() {
                    tr(
                        lang,
                        "Погода: автовизначення за IP",
                        "Weather: automatic IP location",
                    )
                    .to_string()
                } else {
                    format!(
                        "{}: {}",
                        tr(lang, "Місто погоди збережено", "Weather city saved"),
                        city
                    )
                };
                vec![
                    LauncherEffect::SaveDashboardConfig,
                    LauncherEffect::BroadcastDashboardReload,
                    LauncherEffect::ShowToast { msg, is_err: false },
                ]
            }
            LauncherCmd::ClearCity => {
                self.state.editing_city = false;
                self.state.city_input_buf.clear();
                self.state.dash_cfg.weather_city.clear();
                vec![
                    LauncherEffect::SaveDashboardConfig,
                    LauncherEffect::BroadcastDashboardReload,
                    LauncherEffect::ShowToast {
                        msg: tr(
                            self.state.lang(),
                            "Погода перемкнута на автовизначення за IP",
                            "Weather switched to automatic IP location",
                        )
                        .to_string(),
                        is_err: false,
                    },
                ]
            }
            LauncherCmd::ToggleWeatherPill => {
                self.state.dash_cfg.show_weather_pill = !self.state.dash_cfg.show_weather_pill;
                vec![
                    LauncherEffect::SaveDashboardConfig,
                    LauncherEffect::BroadcastDashboardReload,
                    LauncherEffect::Render,
                ]
            }
            LauncherCmd::ToggleDashBlock(idx) => {
                if let Some(blk) = self.state.dash_cfg.blocks.get_mut(idx) {
                    blk.enabled = !blk.enabled;
                    vec![
                        LauncherEffect::SaveDashboardConfig,
                        LauncherEffect::BroadcastDashboardReload,
                        LauncherEffect::Render,
                    ]
                } else {
                    Vec::new()
                }
            }
            LauncherCmd::MoveDashBlock { idx, delta } => {
                let len = self.state.dash_cfg.blocks.len();
                let target = (idx as i32 + delta).clamp(0, (len as i32 - 1).max(0)) as usize;
                if idx < len && target < len && idx != target {
                    self.state.dash_cfg.blocks.swap(idx, target);
                    vec![
                        LauncherEffect::SaveDashboardConfig,
                        LauncherEffect::BroadcastDashboardReload,
                        LauncherEffect::Render,
                    ]
                } else {
                    Vec::new()
                }
            }
            LauncherCmd::ToggleSyncWinAccent => {
                self.state.suite_cfg.sync_windows_accent =
                    !self.state.suite_cfg.sync_windows_accent;
                let mut fx = vec![
                    LauncherEffect::SaveSuiteConfig,
                    LauncherEffect::BroadcastSuiteConfigReload,
                    LauncherEffect::Render,
                ];
                if self.state.suite_cfg.sync_windows_accent {
                    fx.push(LauncherEffect::SyncEcosystem(EcosystemSyncTargets {
                        windows_accent: true,
                        ..Default::default()
                    }));
                }
                fx
            }
            LauncherCmd::ToggleSyncTerminal => {
                self.state.suite_cfg.sync_terminal_palette =
                    !self.state.suite_cfg.sync_terminal_palette;
                let mut fx = vec![
                    LauncherEffect::SaveSuiteConfig,
                    LauncherEffect::BroadcastSuiteConfigReload,
                    LauncherEffect::Render,
                ];
                if self.state.suite_cfg.sync_terminal_palette {
                    fx.push(LauncherEffect::SyncEcosystem(EcosystemSyncTargets {
                        terminal: true,
                        ..Default::default()
                    }));
                }
                fx
            }
            LauncherCmd::ToggleSyncVsCode => {
                self.state.suite_cfg.sync_vscode_palette =
                    !self.state.suite_cfg.sync_vscode_palette;
                let mut fx = vec![
                    LauncherEffect::SaveSuiteConfig,
                    LauncherEffect::BroadcastSuiteConfigReload,
                    LauncherEffect::Render,
                ];
                if self.state.suite_cfg.sync_vscode_palette {
                    fx.push(LauncherEffect::SyncEcosystem(EcosystemSyncTargets {
                        vscode: true,
                        ..Default::default()
                    }));
                }
                fx
            }
            LauncherCmd::ToggleSyncObsidian => {
                self.state.suite_cfg.sync_obsidian_theme =
                    !self.state.suite_cfg.sync_obsidian_theme;
                let mut fx = vec![
                    LauncherEffect::SaveSuiteConfig,
                    LauncherEffect::BroadcastSuiteConfigReload,
                    LauncherEffect::Render,
                ];
                if self.state.suite_cfg.sync_obsidian_theme {
                    fx.push(LauncherEffect::SyncEcosystem(EcosystemSyncTargets {
                        obsidian: true,
                        ..Default::default()
                    }));
                }
                fx
            }
            LauncherCmd::ToggleSyncDiscord => {
                self.state.suite_cfg.sync_discord_theme =
                    !self.state.suite_cfg.sync_discord_theme;
                let mut fx = vec![
                    LauncherEffect::SaveSuiteConfig,
                    LauncherEffect::BroadcastSuiteConfigReload,
                    LauncherEffect::Render,
                ];
                if self.state.suite_cfg.sync_discord_theme {
                    fx.push(LauncherEffect::SyncEcosystem(EcosystemSyncTargets {
                        discord: true,
                        ..Default::default()
                    }));
                }
                fx
            }
            LauncherCmd::ToggleSyncFirefoxZen => {
                self.state.suite_cfg.sync_firefox_zen_theme =
                    !self.state.suite_cfg.sync_firefox_zen_theme;
                let mut fx = vec![
                    LauncherEffect::SaveSuiteConfig,
                    LauncherEffect::BroadcastSuiteConfigReload,
                    LauncherEffect::Render,
                ];
                if self.state.suite_cfg.sync_firefox_zen_theme {
                    fx.push(LauncherEffect::SyncEcosystem(EcosystemSyncTargets {
                        firefox_zen: true,
                        ..Default::default()
                    }));
                }
                fx
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config_store::InMemoryStore;
    use crate::i18n::Lang;

    #[test]
    fn tab_switch_resets_scroll_and_modes_and_scroll_clamps() {
        let mut vm = LauncherViewModel::default_state();
        vm.state.max_scroll = 200;
        assert_eq!(
            vm.dispatch(LauncherCmd::ScrollBy(90)),
            vec![LauncherEffect::Render]
        );
        assert_eq!(vm.state.scroll_y, 90);
        // Overscroll clamps at max_scroll
        vm.dispatch(LauncherCmd::ScrollBy(500));
        assert_eq!(vm.state.scroll_y, 200);
        // Scrolling past limit again produces no redundant render
        assert!(vm.dispatch(LauncherCmd::ScrollBy(40)).is_empty());

        vm.state.recording_hotkey = Some(1);
        vm.state.editing_city = true;
        let fx = vm.dispatch(LauncherCmd::SelectTab(3));
        assert_eq!(vm.state.active_tab, 3);
        assert_eq!(vm.state.scroll_y, 0);
        assert_eq!(vm.state.recording_hotkey, None);
        assert!(!vm.state.editing_city);
        assert_eq!(
            fx,
            vec![LauncherEffect::ReloadSubConfigs, LauncherEffect::Render]
        );
    }

    #[test]
    fn hotkey_validation_handles_escape_modifiers_duplicates_and_reset() {
        let mut vm = LauncherViewModel::default_state();
        assert_eq!(
            vm.validate_hotkey_input(0x0001, 0x4B),
            HotkeyValidation::Inactive
        );

        vm.dispatch(LauncherCmd::ToggleRecordHotkey(1));
        assert_eq!(vm.state.recording_hotkey, Some(1));

        // Pure modifier ignored
        assert_eq!(
            vm.validate_hotkey_input(0x0002, VK_CONTROL_CODE),
            HotkeyValidation::IgnorePureModifier
        );
        // Plain letter without modifier rejected
        assert!(matches!(
            vm.validate_hotkey_input(0, 0x4B),
            HotkeyValidation::Rejected(_)
        ));
        // Duplicate of launcher hotkey (Alt+A = 0x0001, 0x41) rejected for slot 1
        assert!(matches!(
            vm.validate_hotkey_input(0x0001, 0x41),
            HotkeyValidation::Rejected(_)
        ));
        // Function key F5 (0x74) allowed without modifier
        assert_eq!(
            vm.validate_hotkey_input(0, 0x74),
            HotkeyValidation::Ready {
                slot: 1,
                candidate: HotkeyBinding::new(0, 0x74),
                changed: true,
            }
        );

        // Commit Ctrl+Shift+K to slot 1
        let fx = vm.commit_hotkey(1, HotkeyBinding::new(0x0006, 0x4B));
        assert_eq!(vm.state.recording_hotkey, None);
        assert_eq!(
            vm.state.suite_cfg.hotkey_desktop2,
            HotkeyBinding::new(0x0006, 0x4B)
        );
        assert!(fx.contains(&LauncherEffect::SaveSuiteConfig));
        assert!(fx.contains(&LauncherEffect::ApplyHotkeyRegistration));

        // Escape cancels recording
        vm.dispatch(LauncherCmd::ToggleRecordHotkey(2));
        assert_eq!(
            vm.validate_hotkey_input(0, VK_ESCAPE_CODE),
            HotkeyValidation::Cancelled
        );
        assert_eq!(vm.state.recording_hotkey, None);

        // Reset restores defaults
        vm.dispatch(LauncherCmd::ResetHotkeys);
        assert_eq!(
            vm.state.suite_cfg.hotkey_desktop2,
            SuiteConfig::default().hotkey_desktop2
        );
    }

    #[test]
    fn dashboard_block_toggle_and_reorder_with_bounds() {
        let mut vm = LauncherViewModel::default_state();
        let initial_first = vm.state.dash_cfg.blocks[0].id.clone();
        let initial_second = vm.state.dash_cfg.blocks[1].id.clone();

        // Moving index 0 up is a no-op
        assert!(vm
            .dispatch(LauncherCmd::MoveDashBlock { idx: 0, delta: -1 })
            .is_empty());

        // Move index 0 down swaps with index 1
        let fx = vm.dispatch(LauncherCmd::MoveDashBlock { idx: 0, delta: 1 });
        assert_eq!(vm.state.dash_cfg.blocks[0].id, initial_second);
        assert_eq!(vm.state.dash_cfg.blocks[1].id, initial_first);
        assert!(fx.contains(&LauncherEffect::SaveDashboardConfig));
        assert!(fx.contains(&LauncherEffect::BroadcastDashboardReload));

        // Toggle block 0 off
        let before = vm.state.dash_cfg.blocks[0].enabled;
        vm.dispatch(LauncherCmd::ToggleDashBlock(0));
        assert_eq!(vm.state.dash_cfg.blocks[0].enabled, !before);
    }

    #[test]
    fn profile_export_and_import_roundtrips_via_config_repository() {
        let repo = InMemoryStore::<SuiteProfile>::default();

        let mut source_vm = LauncherViewModel::default_state();
        source_vm.dispatch(LauncherCmd::ToggleLanguage);
        source_vm.dispatch(LauncherCmd::SetD2GridMode(false));
        source_vm.dispatch(LauncherCmd::ToggleWidgetCompact);
        source_vm.dispatch(LauncherCmd::SelectTheme(4));
        source_vm.dispatch(LauncherCmd::BeginEditCity);
        for ch in "Kyiv".chars() {
            source_vm.dispatch(LauncherCmd::PushCityChar(ch));
        }
        source_vm.dispatch(LauncherCmd::SaveCity);
        source_vm.export_profile_to_repo(&repo);

        // Import into a brand new ViewModel
        let mut target_vm = LauncherViewModel::default_state();
        assert_eq!(target_vm.state.lang(), Lang::Uk);
        assert_eq!(target_vm.state.dash_cfg.theme_index, 0);

        let fx = target_vm.import_profile_from_repo(&repo);
        assert_eq!(target_vm.state.lang(), Lang::EnGb);
        assert!(!target_vm.state.veil_cfg.grid_snap_mode);
        assert!(target_vm.state.widget_cfg.compact_mode);
        assert_eq!(target_vm.state.dash_cfg.theme_index, 4);
        assert_eq!(target_vm.state.dash_cfg.weather_city, "Kyiv");
        assert_eq!(target_vm.state.city_input_buf, "Kyiv");
        assert!(fx.contains(&LauncherEffect::BroadcastSuiteReloadAll));
        assert!(fx.contains(&LauncherEffect::ApplyHotkeyRegistration));
    }

    #[test]
    fn monitor_cycling_and_slider_quantization_are_bounded() {
        let mut vm = LauncherViewModel::default_state();
        vm.state.suite_cfg.target_monitor = -1;
        vm.dispatch(LauncherCmd::CycleTargetMonitor { monitor_count: 2 });
        assert_eq!(vm.state.suite_cfg.target_monitor, 0);
        vm.dispatch(LauncherCmd::CycleTargetMonitor { monitor_count: 2 });
        assert_eq!(vm.state.suite_cfg.target_monitor, 1);
        vm.dispatch(LauncherCmd::CycleTargetMonitor { monitor_count: 2 });
        assert_eq!(vm.state.suite_cfg.target_monitor, -1);

        assert_eq!(LauncherViewModel::backdrop_alpha_from_ratio(0.0), 245);
        assert_eq!(LauncherViewModel::backdrop_alpha_from_ratio(1.0), 2);
        assert_eq!(LauncherViewModel::widget_alpha_from_ratio(0.0), 30);
        assert_eq!(LauncherViewModel::widget_alpha_from_ratio(1.0), 230);
        assert_eq!(LauncherViewModel::acrylic_opacity_from_ratio(0.0), 0);
        assert_eq!(LauncherViewModel::acrylic_opacity_from_ratio(1.0), 220);
    }

    #[test]
    fn ecosystem_sync_toggles_and_manual_theme_switch_emit_sync_effects() {
        let mut vm = LauncherViewModel::default_state();
        // No sync toggles active -> SelectTheme does not emit SyncEcosystem
        let fx_plain = vm.dispatch(LauncherCmd::SelectTheme(4));
        assert!(!fx_plain
            .iter()
            .any(|e| matches!(e, LauncherEffect::SyncEcosystem(_))));

        // Enabling Obsidian emits immediate Obsidian sync
        let fx_obs = vm.dispatch(LauncherCmd::ToggleSyncObsidian);
        assert!(vm.state.suite_cfg.sync_obsidian_theme);
        assert!(fx_obs.contains(&LauncherEffect::SyncEcosystem(EcosystemSyncTargets {
            obsidian: true,
            ..Default::default()
        })));

        // Enabling Discord & Firefox/Zen then switching theme emits combined targets
        vm.dispatch(LauncherCmd::ToggleSyncDiscord);
        vm.dispatch(LauncherCmd::ToggleSyncFirefoxZen);
        let fx_theme = vm.dispatch(LauncherCmd::SelectTheme(5));
        assert!(fx_theme.contains(&LauncherEffect::SyncEcosystem(EcosystemSyncTargets {
            obsidian: true,
            discord: true,
            firefox_zen: true,
            ..Default::default()
        })));

        // Disabling Obsidian does NOT emit SyncEcosystem
        let fx_off = vm.dispatch(LauncherCmd::ToggleSyncObsidian);
        assert!(!vm.state.suite_cfg.sync_obsidian_theme);
        assert!(!fx_off
            .iter()
            .any(|e| matches!(e, LauncherEffect::SyncEcosystem(_))));
    }
}
