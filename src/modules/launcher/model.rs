//! Pure data model for Aether Suite Launcher (no Win32 HWND or GDI+ state).

use crate::ecosystem::ReleaseInfo;
use crate::gdip::RectI;
use crate::i18n::Lang;
use crate::suite_ipc::{DashboardConfig, SuiteConfig, VeilConfig, WidgetConfig};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum HitId {
    WinMinimize,
    WinCloseToTray,
    NavTab(usize),
    QuitEntireSuite,

    // Tab 0: Modules & System
    ToggleModule(usize), // 0=Desktop2, 1=Widget, 2=Dashboard, 3=Island, 4=Pocket
    TriggerModule(usize),
    ToggleAutostart,
    ToggleLauncherHotkey,
    ToggleSingleProcess,
    ToggleLanguage,
    SelectLanguage(Lang),
    LauncherSurfaceMode(u8), // 0=Opaque, 1=Translucent, 2=Frosted Blur
    LauncherBlurSlider,
    ToggleAcrylicBlur,
    AcrylicSlider,
    CycleTargetMonitor,
    RecordHotkey(usize), // 0=Launcher, 1=Desktop2, 2=Widget, 3=Dashboard, 4=Pocket, 5=Island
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
    ToggleSyncObsidian,
    ToggleSyncDiscord,
    ToggleSyncFirefoxZen,
    SyncEcosystemNow,
    OpenThemesFolder,
    ApplyVsCode(&'static str),
    OpenWallpaperFolder,
}

#[derive(Clone, Copy)]
pub struct HitZone {
    pub id: HitId,
    pub rect: RectI,
    pub in_scroll_view: bool,
}

#[derive(Clone, Copy)]
pub enum DragSlider {
    None,
    D2Backdrop(RectI),
    WidgetDensity(RectI),
    LauncherBlur(RectI),
    AcrylicOpacity(RectI),
}

/// Pure UI + configuration state owned by `LauncherViewModel`.
#[derive(Clone)]
pub struct LauncherState {
    pub active_tab: usize,
    pub scroll_y: i32,
    pub max_scroll: i32,

    pub recording_hotkey: Option<usize>,
    pub lang_picker_open: bool,
    pub editing_city: bool,
    pub city_input_buf: String,

    pub suite_cfg: SuiteConfig,
    pub veil_cfg: VeilConfig,
    pub widget_cfg: WidgetConfig,
    pub dash_cfg: DashboardConfig,

    pub mod_alive: [bool; 5],
    pub autostart_on: bool,
    pub update_checking: bool,
    pub update_status: String,
    pub update_info: Option<ReleaseInfo>,

    pub toast: String,
    pub toast_is_err: bool,
}

impl LauncherState {
    pub fn new(
        suite_cfg: SuiteConfig,
        veil_cfg: VeilConfig,
        widget_cfg: WidgetConfig,
        dash_cfg: DashboardConfig,
        autostart_on: bool,
    ) -> Self {
        let city_input_buf = dash_cfg.weather_city.clone();
        Self {
            active_tab: 0,
            scroll_y: 0,
            max_scroll: 0,
            recording_hotkey: None,
            lang_picker_open: false,
            editing_city: false,
            city_input_buf,
            suite_cfg,
            veil_cfg,
            widget_cfg,
            dash_cfg,
            mod_alive: [false; 5],
            autostart_on,
            update_checking: false,
            update_status: String::new(),
            update_info: None,
            toast: String::new(),
            toast_is_err: false,
        }
    }

    pub fn lang(&self) -> Lang {
        self.suite_cfg.lang()
    }
}

impl Default for LauncherState {
    fn default() -> Self {
        Self::new(
            SuiteConfig::default(),
            VeilConfig::default(),
            WidgetConfig::default(),
            DashboardConfig::default(),
            false,
        )
    }
}
