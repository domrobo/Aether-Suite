//! Pure Rust ViewModel for Control Center (0 Win32 / GDI+ calls; 100% unit-testable).

use std::time::Instant;

use crate::core::media_hub::MediaCmd;
use crate::modules::dashboard::model::{DashTheme, DashboardState, DrawerState, LiveSample, WorkerCmd};
use crate::modules::dashboard::sections::DashboardSection;
use crate::smtc::MediaSnapshot;
use crate::suite_ipc::DashboardConfig;
use crate::sys_controls::WeatherReport;
use crate::win_utils::{add_months, scale};

#[derive(Clone)]
pub enum DashCmd {
    SelectTheme(usize),
    ToggleForecast,
    ToggleCalendar { now_year: i32, now_month: i32 },
    StepCalendarMonth(i32),
    ToggleWifiRadio,
    ToggleBtRadio,
    CycleAudioOutput,
    ToggleWifiDrawer,
    ToggleBtDrawer,
    ActivateDrawerItem(usize),
    OpenDrawerSettings,
    ToggleDevBar,
    OpenDevPort(usize),
    KillDevPort(usize),
    SetVolume(i32),
    ToggleMute,
    SetBrightness(i32),
    MediaPrev,
    MediaTogglePlay,
    MediaNext,
    ApplyLiveSample(LiveSample),
    ApplyWeather(Option<WeatherReport>),
    ApplyMediaSnapshot {
        snap: MediaSnapshot,
        thumb_hash: u64,
        has_cover_bmp: bool,
    },
    ApplyAdaptiveTheme(DashTheme),
    ReloadConfig(DashboardConfig),
}

#[derive(Debug, Clone, PartialEq)]
pub enum DashEffect {
    SaveConfig,
    BroadcastThemeSync,
    SendWorker(WorkerCmd),
    SendMedia(MediaCmd),
    BroadcastIslandTrack(usize),
    FetchWeather,
    UpdateCoverBitmap,
    OpenUri(&'static str),
    OpenUrl(String),
    ResizeAndRedraw,
    Render,
}

pub struct DashboardViewModel {
    pub state: DashboardState,
}

impl DashboardViewModel {
    pub fn new(state: DashboardState) -> Self {
        Self { state }
    }

    pub fn s(&self, v: f32) -> i32 {
        scale(v, self.state.dpi)
    }

    /// Computes total panel dimensions from active `DashboardSection`s (Open/Closed).
    pub fn recalc_dimensions(&mut self, sections: &[Box<dyn DashboardSection>]) {
        let dpi = self.state.dpi;
        self.state.pad = scale(16.0, dpi);
        self.state.card_w = scale(374.0, dpi);

        let mut ch = scale(84.0, dpi);
        if self.state.cfg.show_weather_pill
            && self.state.forecast_expanded
            && !self.state.weather.forecast.is_empty()
        {
            ch += scale(82.0, dpi);
        }

        for blk in &self.state.cfg.blocks {
            if !blk.enabled {
                continue;
            }
            if let Some(sec) = sections.iter().find(|sec| sec.id() == blk.id.as_str()) {
                ch += sec.measure_height(self, dpi);
            }
        }

        let max_ch = (self.state.mon_work_area.height - scale(28.0, dpi)).max(scale(340.0, dpi));
        self.state.card_h = ch.clamp(scale(140.0, dpi), max_ch);
        self.state.width = self.state.card_w + self.state.pad * 2;
        self.state.height = self.state.card_h + self.state.pad * 2;
        self.state.open_x =
            self.state.mon_work_area.right() - self.state.card_w - self.state.pad - scale(14.0, dpi);
        self.state.closed_x = self.state.mon_bounds.right() + scale(12.0, dpi);
        self.state.top_y = self.state.mon_work_area.top() + scale(12.0, dpi) - self.state.pad;
    }

    pub fn dispatch(&mut self, cmd: DashCmd) -> Vec<DashEffect> {
        let mut effects = Vec::new();
        let can_draw = self.state.is_open && !self.state.is_animating;

        match cmd {
            DashCmd::SelectTheme(idx) => {
                let max_i = self.state.themes.len().saturating_sub(1);
                let next = idx.min(max_i);
                if self.state.cfg.theme_index == next {
                    return effects;
                }
                self.state.cfg.theme_index = next;
                effects.push(DashEffect::SaveConfig);
                effects.push(DashEffect::BroadcastThemeSync);
                if can_draw {
                    effects.push(DashEffect::Render);
                }
            }
            DashCmd::ToggleForecast => {
                if self.state.weather.forecast.is_empty() {
                    self.state.weather.summary =
                        crate::i18n::tr(self.state.lang(), "Оновлення...", "Updating...")
                            .to_string();
                    if can_draw {
                        effects.push(DashEffect::Render);
                    }
                    effects.push(DashEffect::FetchWeather);
                } else {
                    self.state.forecast_expanded = !self.state.forecast_expanded;
                    effects.push(DashEffect::ResizeAndRedraw);
                }
            }
            DashCmd::ToggleCalendar { now_year, now_month } => {
                if !self.state.cal_expanded {
                    self.state.cal_year = now_year;
                    self.state.cal_month = now_month;
                }
                self.state.cal_expanded = !self.state.cal_expanded;
                effects.push(DashEffect::ResizeAndRedraw);
            }
            DashCmd::StepCalendarMonth(delta) => {
                let (ny, nm) = add_months(self.state.cal_year, self.state.cal_month, delta);
                self.state.cal_year = ny;
                self.state.cal_month = nm;
                if can_draw {
                    effects.push(DashEffect::Render);
                }
            }
            DashCmd::ToggleWifiRadio => {
                self.state.radios.wifi_on = !self.state.radios.wifi_on;
                if can_draw {
                    effects.push(DashEffect::Render);
                }
                effects.push(DashEffect::SendWorker(WorkerCmd::ToggleWifi));
            }
            DashCmd::ToggleBtRadio => {
                self.state.radios.bt_on = !self.state.radios.bt_on;
                if can_draw {
                    effects.push(DashEffect::Render);
                }
                effects.push(DashEffect::SendWorker(WorkerCmd::ToggleBt));
            }
            DashCmd::CycleAudioOutput => {
                effects.push(DashEffect::SendWorker(WorkerCmd::CycleAudio));
            }
            DashCmd::ToggleWifiDrawer => {
                if self.state.drawer == DrawerState::Wifi {
                    self.state.drawer = DrawerState::Closed;
                } else {
                    self.state.drawer = DrawerState::Wifi;
                    effects.push(DashEffect::SendWorker(WorkerCmd::ScanWifi));
                }
                effects.push(DashEffect::ResizeAndRedraw);
            }
            DashCmd::ToggleBtDrawer => {
                if self.state.drawer == DrawerState::Bluetooth {
                    self.state.drawer = DrawerState::Closed;
                } else {
                    self.state.drawer = DrawerState::Bluetooth;
                    effects.push(DashEffect::SendWorker(WorkerCmd::ScanBt));
                }
                effects.push(DashEffect::ResizeAndRedraw);
            }
            DashCmd::ActivateDrawerItem(idx) => match self.state.drawer {
                DrawerState::Wifi => {
                    if let Some(net) = self.state.wifi_networks.get(idx).cloned() {
                        if net.connected {
                            effects.push(DashEffect::SendWorker(WorkerCmd::ConnectWifi {
                                ssid: net.ssid,
                                disconnect: true,
                            }));
                        } else if net.has_profile {
                            effects.push(DashEffect::SendWorker(WorkerCmd::ConnectWifi {
                                ssid: net.ssid,
                                disconnect: false,
                            }));
                        } else {
                            effects.push(DashEffect::OpenUri("ms-settings:network-wifi"));
                        }
                    }
                }
                DrawerState::Bluetooth => {
                    if let Some(dev) = self.state.bt_devices.get(idx).cloned() {
                        if dev.address != 0 {
                            effects.push(DashEffect::SendWorker(WorkerCmd::ToggleBtDev {
                                address: dev.address,
                                connect: !dev.connected,
                            }));
                        } else {
                            effects.push(DashEffect::OpenUri("ms-settings:bluetooth"));
                        }
                    }
                }
                DrawerState::Closed => {}
            },
            DashCmd::OpenDrawerSettings => match self.state.drawer {
                DrawerState::Wifi => effects.push(DashEffect::OpenUri("ms-settings:network-wifi")),
                DrawerState::Bluetooth => {
                    effects.push(DashEffect::OpenUri("ms-settings:bluetooth"))
                }
                DrawerState::Closed => {}
            },
            DashCmd::ToggleDevBar => {
                self.state.dev_expanded = !self.state.dev_expanded;
                if self.state.dev_expanded {
                    effects.push(DashEffect::SendWorker(WorkerCmd::ScanDevEnv));
                }
                effects.push(DashEffect::ResizeAndRedraw);
            }
            DashCmd::OpenDevPort(idx) => {
                if let Some(entry) = self.state.dev_env.ports.get(idx) {
                    effects.push(DashEffect::OpenUrl(format!(
                        "http://localhost:{}",
                        entry.port
                    )));
                }
            }
            DashCmd::KillDevPort(idx) => {
                if let Some(entry) = self.state.dev_env.ports.get(idx) {
                    let pid = entry.pid;
                    self.state.dev_env.ports.remove(idx);
                    effects.push(DashEffect::SendWorker(WorkerCmd::KillDevPid(pid)));
                    effects.push(DashEffect::ResizeAndRedraw);
                }
            }
            DashCmd::SetVolume(pct) => {
                let p = pct.clamp(0, 100);
                let muted = p == 0;
                if p == self.state.vol_pct && muted == self.state.vol_muted {
                    return effects;
                }
                self.state.vol_pct = p;
                self.state.vol_muted = muted;
                if can_draw {
                    effects.push(DashEffect::Render);
                }
                effects.push(DashEffect::SendWorker(WorkerCmd::SetVol(p)));
            }
            DashCmd::ToggleMute => {
                self.state.vol_muted = !self.state.vol_muted;
                if can_draw {
                    effects.push(DashEffect::Render);
                }
                effects.push(DashEffect::SendWorker(WorkerCmd::ToggleMute));
            }
            DashCmd::SetBrightness(pct) => {
                let p = pct.clamp(0, 100);
                if p == self.state.bright_pct {
                    return effects;
                }
                self.state.bright_pct = p;
                self.state.last_bright_write = Some(Instant::now());
                if can_draw {
                    effects.push(DashEffect::Render);
                }
                effects.push(DashEffect::SendWorker(WorkerCmd::SetBright(p)));
            }
            DashCmd::MediaPrev => {
                effects.push(DashEffect::BroadcastIslandTrack(1));
                effects.push(DashEffect::SendMedia(MediaCmd::Prev));
            }
            DashCmd::MediaTogglePlay => {
                self.state.media.is_playing = !self.state.media.is_playing;
                if can_draw {
                    effects.push(DashEffect::Render);
                }
                effects.push(DashEffect::BroadcastIslandTrack(2));
                effects.push(DashEffect::SendMedia(MediaCmd::TogglePlay));
            }
            DashCmd::MediaNext => {
                effects.push(DashEffect::BroadcastIslandTrack(3));
                effects.push(DashEffect::SendMedia(MediaCmd::Next));
            }
            DashCmd::ApplyLiveSample(s) => {
                self.state.cpu_pct = s.cpu_pct;
                self.state.ram_pct = s.ram_pct;
                self.state.bat_pct = s.bat_pct;
                self.state.bat_charging = s.bat_charging;
                if self.state.drag_slider != 1 {
                    self.state.vol_pct = s.vol_pct;
                    self.state.vol_muted = s.vol_muted;
                }
                if self.state.drag_slider != 2 {
                    if let Some(br) = s.bright_pct {
                        self.state.bright_pct = br;
                    }
                }
                self.state.radios = s.radios;
                if !s.audio_device.is_empty() {
                    self.state.audio_device = s.audio_device;
                }
                if let Some(wl) = s.wifi_list {
                    self.state.wifi_networks = wl;
                }
                if let Some(bl) = s.bt_list {
                    self.state.bt_devices = bl;
                }
                let mut dev_height_changed = false;
                if let Some(de) = s.dev_env {
                    let prev_rows = self.state.dev_env.ports.len().clamp(1, 4);
                    let next_rows = de.ports.len().clamp(1, 4);
                    dev_height_changed = self.state.dev_expanded && prev_rows != next_rows;
                    self.state.dev_env = de;
                }
                self.state.eq_phase += 0.85;
                if can_draw {
                    if dev_height_changed {
                        effects.push(DashEffect::ResizeAndRedraw);
                    } else {
                        effects.push(DashEffect::Render);
                    }
                }
            }
            DashCmd::ApplyWeather(opt_rep) => {
                if let Some(rep) = opt_rep {
                    self.state.weather = rep;
                } else if self.state.weather.summary == "Завантаження..."
                    || self.state.weather.summary == "Loading..."
                    || self.state.weather.summary == "Оновлення..."
                    || self.state.weather.summary == "Updating..."
                {
                    self.state.weather.summary =
                        crate::i18n::tr(self.state.lang(), "Погода офлайн", "Weather offline")
                            .to_string();
                }
                if can_draw {
                    effects.push(DashEffect::ResizeAndRedraw);
                }
            }
            DashCmd::ApplyMediaSnapshot {
                snap,
                thumb_hash,
                has_cover_bmp,
            } => {
                let changed = snap.track_key != self.state.media.track_key
                    || (thumb_hash != 0 && thumb_hash != self.state.last_thumb_hash);
                let has_bytes = snap.thumb_bytes.is_some();
                self.state.media = snap;
                if changed || (!has_cover_bmp && has_bytes) {
                    self.state.last_thumb_hash = thumb_hash;
                    if self.state.is_open {
                        self.state.cover_dirty = false;
                        effects.push(DashEffect::UpdateCoverBitmap);
                    } else {
                        self.state.cover_dirty = true;
                    }
                }
                if can_draw {
                    effects.push(DashEffect::Render);
                }
            }
            DashCmd::ApplyAdaptiveTheme(theme) => {
                if !self.state.themes.is_empty() {
                    self.state.themes[0] = theme;
                }
                if can_draw && self.state.cfg.theme_index == 0 {
                    effects.push(DashEffect::Render);
                }
            }
            DashCmd::ReloadConfig(mut cfg) => {
                let prev_city = self.state.cfg.weather_city.clone();
                let max_i = self.state.themes.len().saturating_sub(1);
                cfg.theme_index = cfg.theme_index.min(max_i);
                self.state.cfg = cfg;
                if self.state.cfg.weather_city != prev_city {
                    self.state.weather.summary =
                        crate::i18n::tr(self.state.lang(), "Оновлення...", "Updating...")
                            .to_string();
                    effects.push(DashEffect::FetchWeather);
                }
                if can_draw {
                    effects.push(DashEffect::ResizeAndRedraw);
                }
            }
        }
        effects
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gdip::RectI;
    use crate::modules::dashboard::sections::default_sections;
    use crate::suite_ipc::SuiteConfig;
    use crate::theme::build_suite_themes;

    fn make_vm() -> (DashboardViewModel, Vec<Box<dyn DashboardSection>>) {
        let state = DashboardState::new(
            DashboardConfig::default(),
            SuiteConfig::default(),
            build_suite_themes().to_vec(),
            0,
            RectI::new(0, 0, 1920, 1080),
            RectI::new(0, 0, 1920, 1040),
            1.0,
            2026,
            12,
        );
        let mut vm = DashboardViewModel::new(state);
        let sections = default_sections();
        vm.recalc_dimensions(&sections);
        (vm, sections)
    }

    #[test]
    fn toggling_sections_recalculates_panel_height() {
        let (mut vm, sections) = make_vm();
        let full_h = vm.state.card_h;

        // Disable media (106 px) and telemetry (96 px)
        for blk in &mut vm.state.cfg.blocks {
            if blk.id == "media" || blk.id == "telemetry" {
                blk.enabled = false;
            }
        }
        vm.recalc_dimensions(&sections);
        assert_eq!(vm.state.card_h, full_h - 106 - 96);

        // Reordering enabled sections preserves total height
        vm.state.cfg.blocks.reverse();
        let h_before_rev = vm.state.card_h;
        vm.recalc_dimensions(&sections);
        assert_eq!(vm.state.card_h, h_before_rev);
    }

    #[test]
    fn wifi_and_bt_drawers_are_mutually_exclusive_and_expand_height() {
        let (mut vm, sections) = make_vm();
        let base_h = vm.state.card_h;

        let fx_wifi = vm.dispatch(DashCmd::ToggleWifiDrawer);
        assert_eq!(vm.state.drawer, DrawerState::Wifi);
        assert!(fx_wifi.contains(&DashEffect::SendWorker(WorkerCmd::ScanWifi)));
        assert!(fx_wifi.contains(&DashEffect::ResizeAndRedraw));
        vm.recalc_dimensions(&sections);
        assert_eq!(vm.state.card_h, base_h + 154);

        let fx_bt = vm.dispatch(DashCmd::ToggleBtDrawer);
        assert_eq!(vm.state.drawer, DrawerState::Bluetooth);
        assert!(!vm.state.wifi_drawer_open());
        assert!(fx_bt.contains(&DashEffect::SendWorker(WorkerCmd::ScanBt)));
        vm.recalc_dimensions(&sections);
        assert_eq!(vm.state.card_h, base_h + 154);

        let _ = vm.dispatch(DashCmd::ToggleBtDrawer);
        assert_eq!(vm.state.drawer, DrawerState::Closed);
        vm.recalc_dimensions(&sections);
        assert_eq!(vm.state.card_h, base_h);
    }

    #[test]
    fn select_theme_persists_and_broadcasts_sync() {
        let (mut vm, _sections) = make_vm();
        vm.state.is_open = true;

        let fx = vm.dispatch(DashCmd::SelectTheme(4));
        assert_eq!(vm.state.cfg.theme_index, 4);
        assert_eq!(
            fx,
            vec![
                DashEffect::SaveConfig,
                DashEffect::BroadcastThemeSync,
                DashEffect::Render,
            ]
        );
    }

    #[test]
    fn calendar_expansion_and_month_navigation_update_state() {
        let (mut vm, sections) = make_vm();
        let collapsed_h = vm.state.card_h;
        let _ = vm.dispatch(DashCmd::ToggleCalendar {
            now_year: 2026,
            now_month: 12,
        });
        assert!(vm.state.cal_expanded);
        vm.recalc_dimensions(&sections);
        assert_eq!(vm.state.card_h, collapsed_h + (186 - 64));

        let _ = vm.dispatch(DashCmd::StepCalendarMonth(1));
        assert_eq!((vm.state.cal_year, vm.state.cal_month), (2027, 1));
    }
}
