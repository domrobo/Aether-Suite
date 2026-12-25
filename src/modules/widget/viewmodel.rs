//! Pure Rust ViewModel for the Media Widget (0 Win32 / GDI+ calls; 100% unit-testable).

use crate::core::media_hub::MediaCmd;
use crate::ecosystem::LyricsTrack;
use crate::gdip::Color;
use crate::modules::widget::model::WidgetState;
use crate::smtc::MediaSnapshot;
use crate::suite_ipc::{SuiteConfig, WidgetConfig};
use crate::theme::SuiteTheme;
use crate::win_utils::scale;

#[derive(Clone)]
pub enum WidgetCmd {
    ApplySnapshot {
        snap: MediaSnapshot,
        thumb_hash: u64,
        has_cover_bmp: bool,
    },
    AnimTick,
    ToggleVisibility {
        area_clear: bool,
    },
    ShowPeek,
    ToggleCompact,
    ToggleAlwaysOnTop,
    ToggleLyrics,
    ApplyLyricsResult {
        track_key: String,
        track: Option<LyricsTrack>,
    },
    SetCardAlpha(i32),
    SetAutoHiddenByApp(bool),
    AdjustVolume(i32),
    SetVolumeOsd(Option<i32>),
    ReloadTheme(SuiteTheme),
    ReloadConfig(WidgetConfig),
    ApplySuiteConfig(SuiteConfig),
    ResetPosition,
    TogglePlayOptimistic,
    PlaybackPrev,
    PlaybackNext,
    CycleSession,
    SeekCommit(f64),
    FinishDrag { left: i32, top: i32 },
}

#[derive(Debug, Clone, PartialEq)]
pub enum WidgetEffect {
    SaveConfig,
    SetAnimTimer(bool),
    UpdateCoverBitmap,
    ClearPrevCoverBitmap,
    FetchLyrics {
        track_key: String,
        artist: String,
        title: String,
    },
    SendMedia(MediaCmd),
    BroadcastIslandTrack(usize),
    SetVolumeDelta(i32),
    StartVolOsdTimer,
    UpdateVisibility,
    UpdateDimensions,
    ApplyBlur,
    Render,
    RedrawMenu,
}

pub fn format_time(sec: f64) -> String {
    let total = sec.max(0.0).floor() as i32;
    let m = total / 60;
    let s = total % 60;
    format!("{}:{:02}", m, s)
}

pub struct WidgetViewModel {
    pub state: WidgetState,
}

impl WidgetViewModel {
    pub fn new(state: WidgetState) -> Self {
        let mut vm = Self { state };
        vm.recalc_dimensions();
        vm.recalc_position();
        vm
    }

    pub fn s(&self, v: f32) -> i32 {
        scale(v, self.state.dpi)
    }

    pub fn is_visible(&self) -> bool {
        !self.state.cfg.is_hidden
            && (!self.state.is_auto_hidden_by_app
                || self.state.cfg.always_on_top
                || self.state.peek_on_top)
    }

    pub fn has_pending_ui_anim(&self) -> bool {
        if self.state.win_alpha < 0.995 {
            return true;
        }
        for i in 1..self.state.btn_hover_t.len() {
            let tgt = if self.state.hover_btn == i as i32 {
                1.0
            } else {
                0.0
            };
            if (self.state.btn_hover_t[i] - tgt).abs() > 0.015 {
                return true;
            }
        }
        false
    }

    pub fn should_run_anim_timer(&self) -> bool {
        let visible = self.is_visible();
        let fading = self.state.cover_fade < 1.0 || self.state.has_prev_cover;
        visible && (self.state.snap.is_playing || fading || self.has_pending_ui_anim())
    }

    pub fn recalc_dimensions(&mut self) {
        self.state.shadow_pad = self.s(14.0);
        self.state.card_w = if self.state.cfg.compact_mode {
            self.s(286.0)
        } else {
            self.s(346.0)
        };
        let base_h = if self.state.cfg.compact_mode {
            self.s(64.0)
        } else {
            self.s(116.0)
        };
        self.state.card_h = if self.state.lyrics_open {
            base_h + self.s(46.0)
        } else {
            base_h
        };
        self.state.width = self.state.card_w + self.state.shadow_pad * 2;
        self.state.height = self.state.card_h + self.state.shadow_pad * 2;
    }

    pub fn recalc_position(&mut self) {
        let wa = self.state.work_area;
        if self.state.cfg.has_custom_pos {
            self.state.left = self.state.cfg.pos_x.clamp(
                wa.left() - self.state.shadow_pad,
                wa.right() - self.state.card_w - self.state.shadow_pad,
            );
            self.state.top = self.state.cfg.pos_y.clamp(
                wa.top() - self.state.shadow_pad,
                wa.bottom() - self.state.card_h - self.state.shadow_pad,
            );
        } else {
            self.state.left =
                wa.right() - self.state.card_w - self.state.shadow_pad - self.s(22.0);
            self.state.top =
                wa.bottom() - self.state.card_h - self.state.shadow_pad - self.s(22.0);
        }
    }

    pub fn sync_anim_timer_effect(&mut self, effects: &mut Vec<WidgetEffect>) {
        let need = self.should_run_anim_timer();
        if need != self.state.anim_timer_on {
            self.state.anim_timer_on = need;
            effects.push(WidgetEffect::SetAnimTimer(need));
        }
    }

    /// Advances cover crossfade and accent interpolation; returns true if a fade frame was stepped.
    pub fn step_crossfade(&mut self, effects: &mut Vec<WidgetEffect>) -> bool {
        if self.state.cover_fade >= 1.0 && !self.state.has_prev_cover {
            return false;
        }
        self.state.cover_fade = (self.state.cover_fade + 0.14).min(1.0);
        let lerp_u8 = |a: u8, b: u8, t: f32| -> u8 {
            ((a as f32) + ((b as f32) - (a as f32)) * t)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        self.state.cover_accent = Color::rgb(
            lerp_u8(self.state.cover_accent.r(), self.state.target_accent.r(), 0.22),
            lerp_u8(self.state.cover_accent.g(), self.state.target_accent.g(), 0.22),
            lerp_u8(self.state.cover_accent.b(), self.state.target_accent.b(), 0.22),
        );
        if self.state.cover_fade >= 1.0 {
            self.state.has_prev_cover = false;
            self.state.cover_accent = self.state.target_accent;
            effects.push(WidgetEffect::ClearPrevCoverBitmap);
        }
        true
    }

    pub fn notify_cover_replaced(&mut self, had_old_cover: bool, new_accent: Option<Color>) {
        if had_old_cover {
            self.state.has_prev_cover = true;
            self.state.cover_fade = 0.0;
        }
        match new_accent {
            Some(acc) => {
                self.state.target_accent = acc;
                if !self.state.has_prev_cover {
                    self.state.cover_accent = acc;
                    self.state.cover_fade = 1.0;
                }
            }
            None => {
                self.state.target_accent = Color::rgb(245, 169, 66);
                self.state.cover_fade = 1.0;
                self.state.has_prev_cover = false;
            }
        }
    }

    pub fn dispatch(&mut self, cmd: WidgetCmd) -> Vec<WidgetEffect> {
        let mut effects = Vec::new();
        match cmd {
            WidgetCmd::ApplySnapshot {
                snap,
                thumb_hash,
                has_cover_bmp,
            } => {
                let track_changed = snap.track_key != self.state.snap.track_key;
                let thumb_changed = thumb_hash != 0 && thumb_hash != self.state.last_thumb_hash;
                let has_thumb_bytes = snap.thumb_bytes.is_some();
                self.state.snap = snap;

                if track_changed {
                    self.state.marquee_offset = 0.0;
                    self.state.marquee_wait = 45;
                    self.state.last_thumb_hash = thumb_hash;
                    effects.push(WidgetEffect::UpdateCoverBitmap);
                    self.state.lyrics_track = None;
                    if self.state.lyrics_open
                        && self.state.snap.has_session
                        && !self.state.snap.title.is_empty()
                    {
                        self.state.lyrics_loading = true;
                        effects.push(WidgetEffect::FetchLyrics {
                            track_key: self.state.snap.track_key.clone(),
                            artist: self.state.snap.artist.clone(),
                            title: self.state.snap.title.clone(),
                        });
                    } else if self.state.lyrics_open {
                        self.state.lyrics_loading = false;
                    }
                } else if thumb_changed || (!has_cover_bmp && has_thumb_bytes) {
                    self.state.last_thumb_hash = thumb_hash;
                    effects.push(WidgetEffect::UpdateCoverBitmap);
                }

                self.sync_anim_timer_effect(&mut effects);
                if self.is_visible() {
                    effects.push(WidgetEffect::Render);
                }
            }
            WidgetCmd::AnimTick => {
                if self.is_visible() {
                    let fading = self.step_crossfade(&mut effects);
                    let mut ui_anim = false;
                    if self.state.win_alpha < 1.0 {
                        let next = self.state.win_alpha + (1.0 - self.state.win_alpha) * 0.24;
                        self.state.win_alpha = if next >= 0.992 { 1.0 } else { next };
                        ui_anim = true;
                    }
                    for i in 1..self.state.btn_hover_t.len() {
                        let v = &mut self.state.btn_hover_t[i];
                        let tgt = if self.state.hover_btn == i as i32 {
                            1.0
                        } else {
                            0.0
                        };
                        let diff = tgt - *v;
                        if diff.abs() <= 0.015 {
                            if (*v - tgt).abs() > 0.0005 {
                                *v = tgt;
                                ui_anim = true;
                            }
                        } else {
                            *v += diff * 0.34;
                            ui_anim = true;
                        }
                    }
                    if self.state.snap.is_playing {
                        self.state.eq_phase =
                            (self.state.eq_phase + 0.28).rem_euclid(std::f32::consts::TAU);
                        if self.state.marquee_wait > 0 {
                            self.state.marquee_wait -= 1;
                        } else {
                            self.state.marquee_offset += 1.3;
                            if self.state.marquee_offset > 1_000_000_000.0 {
                                self.state.marquee_offset = 0.0;
                            }
                        }
                    }
                    if self.state.snap.is_playing || fading || ui_anim {
                        effects.push(WidgetEffect::Render);
                    }
                }
                self.sync_anim_timer_effect(&mut effects);
            }
            WidgetCmd::ToggleVisibility { area_clear } => {
                if self.state.cfg.is_hidden || self.state.is_auto_hidden_by_app {
                    self.state.cfg.is_hidden = false;
                    self.state.is_auto_hidden_by_app = false;
                    if !self.state.cfg.always_on_top && !area_clear {
                        self.state.peek_on_top = true;
                    }
                } else if self.state.peek_on_top {
                    self.state.peek_on_top = false;
                    if area_clear {
                        self.state.cfg.is_hidden = true;
                    }
                } else {
                    self.state.cfg.is_hidden = true;
                }
                effects.push(WidgetEffect::SaveConfig);
                effects.push(WidgetEffect::UpdateVisibility);
                if !self.state.cfg.is_hidden {
                    effects.push(WidgetEffect::SendMedia(MediaCmd::Refresh));
                }
                self.sync_anim_timer_effect(&mut effects);
            }
            WidgetCmd::ShowPeek => {
                self.state.cfg.is_hidden = false;
                self.state.is_auto_hidden_by_app = false;
                if !self.state.cfg.always_on_top {
                    self.state.peek_on_top = true;
                }
                effects.push(WidgetEffect::SaveConfig);
                effects.push(WidgetEffect::UpdateVisibility);
                effects.push(WidgetEffect::SendMedia(MediaCmd::Refresh));
                self.sync_anim_timer_effect(&mut effects);
            }
            WidgetCmd::ToggleCompact => {
                self.state.cfg.compact_mode = !self.state.cfg.compact_mode;
                self.recalc_dimensions();
                self.recalc_position();
                effects.push(WidgetEffect::SaveConfig);
                effects.push(WidgetEffect::UpdateDimensions);
                effects.push(WidgetEffect::UpdateVisibility);
            }
            WidgetCmd::ToggleAlwaysOnTop => {
                self.state.cfg.always_on_top = !self.state.cfg.always_on_top;
                self.state.peek_on_top = false;
                effects.push(WidgetEffect::SaveConfig);
                effects.push(WidgetEffect::UpdateVisibility);
            }
            WidgetCmd::ToggleLyrics => {
                self.state.lyrics_open = !self.state.lyrics_open;
                self.recalc_dimensions();
                self.recalc_position();
                effects.push(WidgetEffect::UpdateDimensions);
                if self.state.lyrics_open {
                    let need_fetch = match &self.state.lyrics_track {
                        Some(lt) => lt.track_key != self.state.snap.track_key,
                        None => true,
                    };
                    if need_fetch
                        && self.state.snap.has_session
                        && !self.state.snap.title.is_empty()
                    {
                        self.state.lyrics_loading = true;
                        effects.push(WidgetEffect::FetchLyrics {
                            track_key: self.state.snap.track_key.clone(),
                            artist: self.state.snap.artist.clone(),
                            title: self.state.snap.title.clone(),
                        });
                    }
                }
                effects.push(WidgetEffect::UpdateVisibility);
            }
            WidgetCmd::ApplyLyricsResult { track_key, track } => {
                if track_key == self.state.snap.track_key {
                    self.state.lyrics_loading = false;
                    self.state.lyrics_track = track;
                    if self.is_visible() {
                        effects.push(WidgetEffect::Render);
                    }
                }
            }
            WidgetCmd::SetCardAlpha(alpha) => {
                self.state.cfg.card_alpha = alpha.clamp(30, 230);
                effects.push(WidgetEffect::SaveConfig);
                effects.push(WidgetEffect::Render);
                effects.push(WidgetEffect::RedrawMenu);
            }
            WidgetCmd::SetAutoHiddenByApp(hidden) => {
                let was_hidden = self.state.is_auto_hidden_by_app;
                self.state.is_auto_hidden_by_app = hidden;
                self.sync_anim_timer_effect(&mut effects);
                if was_hidden && !hidden && !self.state.cfg.is_hidden {
                    effects.push(WidgetEffect::SendMedia(MediaCmd::Refresh));
                }
            }
            WidgetCmd::AdjustVolume(delta) => {
                effects.push(WidgetEffect::SetVolumeDelta(delta));
            }
            WidgetCmd::SetVolumeOsd(pct) => {
                self.state.vol_osd_pct = pct.map(|v| v.clamp(0, 100));
                if self.state.vol_osd_pct.is_some() {
                    effects.push(WidgetEffect::StartVolOsdTimer);
                }
                if self.is_visible() {
                    effects.push(WidgetEffect::Render);
                }
            }
            WidgetCmd::ReloadTheme(theme) => {
                if self.state.theme == theme {
                    return effects;
                }
                self.state.theme = theme;
                if self.is_visible() {
                    effects.push(WidgetEffect::Render);
                }
            }
            WidgetCmd::ReloadConfig(mut cfg) => {
                cfg.card_alpha = cfg.card_alpha.clamp(30, 230);
                if cfg.is_hidden {
                    self.state.peek_on_top = false;
                }
                self.state.cfg = cfg;
                self.recalc_dimensions();
                self.recalc_position();
                effects.push(WidgetEffect::UpdateDimensions);
                effects.push(WidgetEffect::UpdateVisibility);
                if self.is_visible() {
                    effects.push(WidgetEffect::Render);
                }
            }
            WidgetCmd::ApplySuiteConfig(sc) => {
                self.state.suite_cfg = sc;
                self.recalc_dimensions();
                self.recalc_position();
                effects.push(WidgetEffect::ApplyBlur);
                effects.push(WidgetEffect::UpdateVisibility);
            }
            WidgetCmd::ResetPosition => {
                self.state.cfg.has_custom_pos = false;
                self.state.cfg.is_hidden = false;
                self.state.peek_on_top = false;
                self.recalc_position();
                effects.push(WidgetEffect::SaveConfig);
                effects.push(WidgetEffect::UpdateVisibility);
                effects.push(WidgetEffect::Render);
            }
            WidgetCmd::TogglePlayOptimistic => {
                self.state.snap.is_playing = !self.state.snap.is_playing;
                self.sync_anim_timer_effect(&mut effects);
                effects.push(WidgetEffect::Render);
                effects.push(WidgetEffect::BroadcastIslandTrack(2));
                effects.push(WidgetEffect::SendMedia(MediaCmd::TogglePlay));
            }
            WidgetCmd::PlaybackPrev => {
                effects.push(WidgetEffect::BroadcastIslandTrack(1));
                effects.push(WidgetEffect::SendMedia(MediaCmd::Prev));
            }
            WidgetCmd::PlaybackNext => {
                effects.push(WidgetEffect::BroadcastIslandTrack(3));
                effects.push(WidgetEffect::SendMedia(MediaCmd::Next));
            }
            WidgetCmd::CycleSession => {
                effects.push(WidgetEffect::SendMedia(MediaCmd::CycleSession));
            }
            WidgetCmd::SeekCommit(frac) => {
                let target_sec =
                    (frac.clamp(0.0, 1.0) * self.state.snap.duration_sec).clamp(0.0, self.state.snap.duration_sec);
                self.state.snap.position_sec = target_sec;
                self.state.snap.snapshot_instant = std::time::Instant::now();
                self.state.seeking = false;
                self.state.seek_preview_frac = None;
                effects.push(WidgetEffect::SendMedia(MediaCmd::Seek(target_sec)));
                effects.push(WidgetEffect::Render);
            }
            WidgetCmd::FinishDrag { left, top } => {
                self.state.left = left;
                self.state.top = top;
                self.state.cfg.has_custom_pos = true;
                self.state.cfg.pos_x = left;
                self.state.cfg.pos_y = top;
                effects.push(WidgetEffect::SaveConfig);
            }
        }
        effects
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gdip::RectI;
    use crate::theme::build_suite_themes;

    fn make_vm() -> WidgetViewModel {
        let state = WidgetState::new(
            WidgetConfig::default(),
            SuiteConfig::default(),
            build_suite_themes()[1].clone(),
            1.0,
            RectI::new(0, 0, 1920, 1080),
            RectI::new(0, 0, 1920, 1040),
        );
        WidgetViewModel::new(state)
    }

    fn make_track(key: &str, title: &str, playing: bool) -> MediaSnapshot {
        let mut s = MediaSnapshot::default_widget();
        s.has_session = true;
        s.track_key = key.to_string();
        s.title = title.to_string();
        s.artist = "Artist".to_string();
        s.is_playing = playing;
        s.duration_sec = 200.0;
        s
    }

    #[test]
    fn track_change_resets_marquee_updates_cover_and_starts_anim_timer() {
        let mut vm = make_vm();
        vm.state.marquee_offset = 42.0;
        vm.state.marquee_wait = 0;

        let effects = vm.dispatch(WidgetCmd::ApplySnapshot {
            snap: make_track("t1", "Song One", true),
            thumb_hash: 111,
            has_cover_bmp: false,
        });

        assert_eq!(vm.state.marquee_offset, 0.0);
        assert_eq!(vm.state.marquee_wait, 45);
        assert!(effects.contains(&WidgetEffect::UpdateCoverBitmap));
        assert!(effects.contains(&WidgetEffect::SetAnimTimer(true)));
        assert!(effects.contains(&WidgetEffect::Render));
    }

    #[test]
    fn crossfade_finishes_and_stops_anim_timer_when_paused() {
        let mut vm = make_vm();
        let _ = vm.dispatch(WidgetCmd::ApplySnapshot {
            snap: make_track("t1", "Paused Track", false),
            thumb_hash: 10,
            has_cover_bmp: true,
        });
        // Simulate cover transition starting a fade while paused
        vm.notify_cover_replaced(true, Some(Color::rgb(120, 180, 255)));
        let mut start_effects = Vec::new();
        vm.sync_anim_timer_effect(&mut start_effects);
        assert_eq!(start_effects, vec![WidgetEffect::SetAnimTimer(true)]);

        let mut stopped = false;
        let mut cleared_prev = false;
        for _ in 0..12 {
            let fx = vm.dispatch(WidgetCmd::AnimTick);
            if fx.contains(&WidgetEffect::ClearPrevCoverBitmap) {
                cleared_prev = true;
            }
            if fx.contains(&WidgetEffect::SetAnimTimer(false)) {
                stopped = true;
                break;
            }
        }
        assert!(cleared_prev, "crossfade should release previous cover bitmap");
        assert!(stopped, "TIMER_ANIM must stop via SetAnimTimer(false) when paused and fade ends");
        assert!(!vm.state.anim_timer_on);
        assert_eq!(vm.state.cover_accent, Color::rgb(120, 180, 255));
    }

    #[test]
    fn compact_and_lyrics_toggles_resize_card_and_fetch_lyrics() {
        let mut vm = make_vm();
        let full_w = vm.state.card_w;
        let full_h = vm.state.card_h;

        let fx_compact = vm.dispatch(WidgetCmd::ToggleCompact);
        assert!(vm.state.cfg.compact_mode);
        assert!(vm.state.card_w < full_w);
        assert!(vm.state.card_h < full_h);
        assert!(fx_compact.contains(&WidgetEffect::SaveConfig));
        assert!(fx_compact.contains(&WidgetEffect::UpdateDimensions));

        let _ = vm.dispatch(WidgetCmd::ApplySnapshot {
            snap: make_track("k2", "Bohemian", true),
            thumb_hash: 22,
            has_cover_bmp: false,
        });
        let h_before_lyrics = vm.state.card_h;
        let fx_lyrics = vm.dispatch(WidgetCmd::ToggleLyrics);
        assert!(vm.state.lyrics_open);
        assert!(vm.state.card_h > h_before_lyrics);
        assert!(fx_lyrics.contains(&WidgetEffect::FetchLyrics {
            track_key: "k2".into(),
            artist: "Artist".into(),
            title: "Bohemian".into(),
        }));
    }

    #[test]
    fn volume_osd_and_theme_sync_emit_expected_effects() {
        let mut vm = make_vm();
        let fx_delta = vm.dispatch(WidgetCmd::AdjustVolume(4));
        assert_eq!(fx_delta, vec![WidgetEffect::SetVolumeDelta(4)]);

        let fx_osd = vm.dispatch(WidgetCmd::SetVolumeOsd(Some(72)));
        assert_eq!(vm.state.vol_osd_pct, Some(72));
        assert!(fx_osd.contains(&WidgetEffect::StartVolOsdTimer));
        assert!(fx_osd.contains(&WidgetEffect::Render));

        let eclipse = build_suite_themes()[2].clone();
        let fx_theme = vm.dispatch(WidgetCmd::ReloadTheme(eclipse.clone()));
        assert_eq!(vm.state.theme.accent1, eclipse.accent1);
        assert_eq!(fx_theme, vec![WidgetEffect::Render]);
    }

    #[test]
    fn alt_m_toggles_peek_over_covered_desktop_and_hides_cleanly() {
        let mut vm = make_vm();
        vm.state.cfg.always_on_top = false;
        vm.state.cfg.is_hidden = false;
        vm.state.is_auto_hidden_by_app = true;

        // 1st Alt+M while covered by another window -> immediately peek on top
        let fx_show = vm.dispatch(WidgetCmd::ToggleVisibility { area_clear: false });
        assert!(!vm.state.cfg.is_hidden);
        assert!(vm.state.peek_on_top);
        assert!(vm.is_visible());
        assert!(fx_show.contains(&WidgetEffect::UpdateVisibility));

        // 2nd Alt+M while still covered -> dismiss peek, preserve is_hidden=false for desktop
        let _ = vm.dispatch(WidgetCmd::ToggleVisibility { area_clear: false });
        assert!(!vm.state.peek_on_top);
        assert!(!vm.state.cfg.is_hidden);

        // If peeking and user switched to clear desktop, Alt+M hides the widget completely
        vm.state.peek_on_top = true;
        let _ = vm.dispatch(WidgetCmd::ToggleVisibility { area_clear: true });
        assert!(!vm.state.peek_on_top);
        assert!(vm.state.cfg.is_hidden);

        // Next Alt+M brings it right back
        let _ = vm.dispatch(WidgetCmd::ToggleVisibility { area_clear: true });
        assert!(!vm.state.cfg.is_hidden);
        assert!(vm.is_visible());
    }
}
