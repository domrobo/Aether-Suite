//! Pure domain/UI state models and HitMap for Control Center (zero Win32/GDI+ handles).

use std::time::Instant;

use crate::ecosystem::{BtDevice, WifiNetwork};
use crate::gdip::{Color, PointI, RectI};
use crate::i18n::Lang;
use crate::services::dev_env::DevEnvSnapshot;
use crate::smtc::MediaSnapshot;
use crate::suite_ipc::{DashboardConfig, SuiteConfig};
use crate::sys_controls::{RadioSnapshot, WeatherReport};
use crate::theme::SuiteTheme;
use crate::win_utils::scale;

pub type DashTheme = SuiteTheme;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DashShellKey {
    pub width: i32,
    pub height: i32,
    pub blur_enabled: bool,
    pub blur_opacity: u8,
    pub blur_x: i32,
    pub blur_y: i32,
    pub backdrop_rev: u64,
    pub is_liquid_glass: bool,
    pub bg_top: u32,
    pub bg_bot: u32,
    pub rim_top: u32,
    pub rim_mid: u32,
    pub rim_bot: u32,
    pub cover_accent: u32,
}

#[derive(Clone)]
pub struct LiveSample {
    pub cpu_pct: i32,
    pub ram_pct: i32,
    pub bat_pct: i32,
    pub bat_charging: bool,
    pub vol_pct: i32,
    pub vol_muted: bool,
    pub bright_pct: Option<i32>,
    pub radios: RadioSnapshot,
    pub audio_device: String,
    pub wifi_list: Option<Vec<WifiNetwork>>,
    pub bt_list: Option<Vec<BtDevice>>,
    pub dev_env: Option<DevEnvSnapshot>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerCmd {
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
    ScanDevEnv,
    KillDevPid(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawerState {
    Closed,
    Wifi,
    Bluetooth,
}

#[derive(Clone, Default)]
pub struct DashHitMap {
    pub r_weather_pill: RectI,
    pub r_cal_area: RectI,
    pub r_cal_prev: RectI,
    pub r_cal_next: RectI,
    pub r_prev: RectI,
    pub r_play: RectI,
    pub r_next: RectI,
    pub r_vol_icon: RectI,
    pub r_vol_track: RectI,
    pub r_bright_track: RectI,
    pub r_sys_toggles: [RectI; 3],
    pub r_sys_expand: [RectI; 2],
    pub r_drawer_items: Vec<RectI>,
    pub r_drawer_settings: RectI,
    pub r_dev_toggle: RectI,
    pub r_dev_open: Vec<RectI>,
    pub r_dev_kill: Vec<RectI>,
    pub r_actions: [RectI; 4],
    pub r_themes: [RectI; 6],
}

impl DashHitMap {
    pub fn clear(&mut self) {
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
        self.r_dev_toggle = RectI::empty();
        self.r_dev_open.clear();
        self.r_dev_kill.clear();
        self.r_actions = [RectI::empty(); 4];
        self.r_themes = [RectI::empty(); 6];
    }

    pub fn expand_hit(r: RectI, dpi: f32) -> RectI {
        RectI::new(
            r.x - scale(6.0, dpi),
            r.y - scale(10.0, dpi),
            r.width + scale(12.0, dpi),
            r.height + scale(20.0, dpi),
        )
    }

    pub fn hit_test(&self, pt: PointI, theme_count: usize) -> i32 {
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
        if !self.r_dev_toggle.is_empty() && self.r_dev_toggle.contains_pt(pt) {
            return 80;
        }
        for (i, rr) in self.r_dev_open.iter().enumerate() {
            if rr.contains_pt(pt) {
                return 90 + i as i32;
            }
        }
        for (i, rr) in self.r_dev_kill.iter().enumerate() {
            if rr.contains_pt(pt) {
                return 100 + i as i32;
            }
        }
        for i in 0..4 {
            if self.r_actions[i].contains_pt(pt) {
                return 10 + i as i32;
            }
        }
        for i in 0..theme_count.min(self.r_themes.len()) {
            if self.r_themes[i].contains_pt(pt) {
                return 20 + i as i32;
            }
        }
        0
    }
}

pub struct DashboardState {
    pub cfg: DashboardConfig,
    pub suite_cfg: SuiteConfig,
    pub themes: Vec<DashTheme>,

    pub mon_index: usize,
    pub mon_bounds: RectI,
    pub mon_work_area: RectI,
    pub dpi: f32,
    pub pad: i32,
    pub card_w: i32,
    pub card_h: i32,
    pub width: i32,
    pub height: i32,
    pub open_x: i32,
    pub closed_x: i32,
    pub top_y: i32,

    pub is_open: bool,
    pub is_animating: bool,
    pub anim_opening: bool,

    pub cover_accent: Color,
    pub last_thumb_hash: u64,
    pub cover_dirty: bool,
    pub media: MediaSnapshot,

    pub cpu_pct: i32,
    pub ram_pct: i32,
    pub bat_pct: i32,
    pub disp_cpu: f32,
    pub disp_ram: f32,
    pub disp_bat: f32,
    pub bat_charging: bool,
    pub vol_pct: i32,
    pub vol_muted: bool,
    pub bright_pct: i32,
    pub radios: RadioSnapshot,
    pub audio_device: String,

    pub weather: WeatherReport,
    pub forecast_expanded: bool,
    pub cal_expanded: bool,
    pub cal_year: i32,
    pub cal_month: i32,

    pub last_bright_write: Option<Instant>,
    pub eq_phase: f32,

    pub drawer: DrawerState,
    pub wifi_networks: Vec<WifiNetwork>,
    pub bt_devices: Vec<BtDevice>,
    pub dev_env: DevEnvSnapshot,
    pub dev_expanded: bool,

    pub hover_id: i32,
    pub drag_slider: i32,
}

impl DashboardState {
    pub fn new(
        cfg: DashboardConfig,
        suite_cfg: SuiteConfig,
        themes: Vec<DashTheme>,
        mon_index: usize,
        mon_bounds: RectI,
        mon_work_area: RectI,
        dpi: f32,
        cal_year: i32,
        cal_month: i32,
    ) -> Self {
        let lang = suite_cfg.lang();
        Self {
            cfg,
            suite_cfg,
            themes,
            mon_index,
            mon_bounds,
            mon_work_area,
            dpi,
            pad: scale(16.0, dpi),
            card_w: scale(374.0, dpi),
            card_h: scale(596.0, dpi),
            width: scale(406.0, dpi),
            height: scale(628.0, dpi),
            open_x: 0,
            closed_x: 0,
            top_y: 0,
            is_open: false,
            is_animating: false,
            anim_opening: false,
            cover_accent: Color::rgb(140, 195, 255),
            last_thumb_hash: 0,
            cover_dirty: false,
            media: MediaSnapshot::default_dashboard(),
            cpu_pct: 0,
            ram_pct: 0,
            bat_pct: 100,
            disp_cpu: 0.0,
            disp_ram: 0.0,
            disp_bat: 100.0,
            bat_charging: false,
            vol_pct: 50,
            vol_muted: false,
            bright_pct: 75,
            radios: RadioSnapshot::default(),
            audio_device: crate::i18n::tr(lang, "Аудіо", "Audio").to_string(),
            weather: WeatherReport {
                emoji: "☁".to_string(),
                summary: crate::i18n::tr(lang, "Завантаження...", "Loading...").to_string(),
                city: String::new(),
                forecast: Vec::new(),
            },
            forecast_expanded: false,
            cal_expanded: false,
            cal_year,
            cal_month,
            last_bright_write: None,
            eq_phase: 0.0,
            drawer: DrawerState::Closed,
            wifi_networks: Vec::new(),
            bt_devices: Vec::new(),
            dev_env: DevEnvSnapshot::default(),
            dev_expanded: false,
            hover_id: 0,
            drag_slider: 0,
        }
    }

    pub fn lang(&self) -> Lang {
        self.suite_cfg.lang()
    }

    pub fn current_theme(&self) -> DashTheme {
        let idx = self.cfg.theme_index.min(self.themes.len().saturating_sub(1));
        self.themes[idx].clone()
    }

    pub fn wifi_drawer_open(&self) -> bool {
        self.drawer == DrawerState::Wifi
    }

    pub fn bt_drawer_open(&self) -> bool {
        self.drawer == DrawerState::Bluetooth
    }
}
