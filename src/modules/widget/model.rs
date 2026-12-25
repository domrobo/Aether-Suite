//! Pure state & hit-map models for the Media Widget (zero Win32 / GDI+ handles).

use crate::ecosystem::LyricsTrack;
use crate::gdip::{Color, PointI, RectI};
use crate::smtc::MediaSnapshot;
use crate::suite_ipc::{SuiteConfig, WidgetConfig};
use crate::theme::SuiteTheme;
use crate::win_utils::scale;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct WidgetShellKey {
    pub width: i32,
    pub height: i32,
    pub card_alpha: i32,
    pub compact_mode: bool,
    pub lyrics_open: bool,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WidgetMenuAct {
    ToggleCompact,
    ToggleAlwaysOnTop,
    ToggleStartup,
    OpenLauncher,
    HideToTray,
    ExitWidget,
}

#[derive(Clone)]
pub struct WidgetMenuRow {
    pub kind: &'static str, // "slider", "toggle", "action", "sep"
    pub text: &'static str,
    pub glyph: &'static str,
    pub is_danger: bool,
    pub act: Option<WidgetMenuAct>,
    pub bounds: RectI,
}

#[derive(Clone, Default)]
pub struct WidgetHitMap {
    pub btn_prev: RectI,
    pub btn_play: RectI,
    pub btn_next: RectI,
    pub btn_hide: RectI,
    pub btn_lyrics: RectI,
    pub source_badge_rect: RectI,
    pub progress_bar_rect: RectI,
}

impl WidgetHitMap {
    pub fn progress_hit_rect(&self, duration_sec: f64, dpi: f32) -> RectI {
        if self.progress_bar_rect.is_empty() || duration_sec <= 1.0 {
            return RectI::empty();
        }
        RectI::new(
            self.progress_bar_rect.x - scale(4.0, dpi),
            self.progress_bar_rect.y - scale(7.0, dpi),
            self.progress_bar_rect.width + scale(8.0, dpi),
            self.progress_bar_rect.height + scale(14.0, dpi),
        )
    }

    pub fn hit_button(&self, pt: PointI, duration_sec: f64, dpi: f32) -> i32 {
        if self.btn_play.contains_pt(pt) {
            return 2;
        }
        if self.btn_prev.contains_pt(pt) {
            return 1;
        }
        if self.btn_next.contains_pt(pt) {
            return 3;
        }
        if !self.btn_hide.is_empty() && self.btn_hide.contains_pt(pt) {
            return 4;
        }
        if !self.btn_lyrics.is_empty() && self.btn_lyrics.contains_pt(pt) {
            return 7;
        }
        if !self.source_badge_rect.is_empty() && self.source_badge_rect.contains_pt(pt) {
            return 5;
        }
        let phr = self.progress_hit_rect(duration_sec, dpi);
        if !phr.is_empty() && phr.contains_pt(pt) {
            return 6;
        }
        0
    }
}

/// Pure UI/domain state owned by `WidgetViewModel`.
pub struct WidgetState {
    pub cfg: WidgetConfig,
    pub suite_cfg: SuiteConfig,
    pub theme: SuiteTheme,

    pub dpi: f32,
    pub mon_bounds: RectI,
    pub work_area: RectI,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub shadow_pad: i32,
    pub card_w: i32,
    pub card_h: i32,

    pub anim_timer_on: bool,
    pub cover_fade: f32,
    pub has_prev_cover: bool,
    pub cover_accent: Color,
    pub target_accent: Color,
    pub last_thumb_hash: u64,

    pub snap: MediaSnapshot,
    pub hover_btn: i32,
    pub win_alpha: f32,
    pub btn_hover_t: [f32; 8],

    pub lyrics_open: bool,
    pub lyrics_loading: bool,
    pub lyrics_track: Option<LyricsTrack>,

    pub seeking: bool,
    pub seek_preview_frac: Option<f64>,
    pub vol_osd_pct: Option<i32>,

    pub eq_phase: f32,
    pub marquee_offset: f64,
    pub marquee_wait: i32,

    pub is_auto_hidden_by_app: bool,
    /// Temporary on-top override triggered by `Alt + M` or Launcher Open when `always_on_top` is false.
    pub peek_on_top: bool,
}

impl WidgetState {
    pub fn new(
        cfg: WidgetConfig,
        suite_cfg: SuiteConfig,
        theme: SuiteTheme,
        dpi: f32,
        mon_bounds: RectI,
        work_area: RectI,
    ) -> Self {
        Self {
            cfg,
            suite_cfg,
            theme,
            dpi,
            mon_bounds,
            work_area,
            left: 0,
            top: 0,
            width: 100,
            height: 100,
            shadow_pad: 28,
            card_w: 346,
            card_h: 116,
            anim_timer_on: false,
            cover_fade: 1.0,
            has_prev_cover: false,
            cover_accent: Color::rgb(245, 169, 66),
            target_accent: Color::rgb(245, 169, 66),
            last_thumb_hash: 0,
            snap: MediaSnapshot::default_widget(),
            hover_btn: 0,
            win_alpha: 1.0,
            btn_hover_t: [0.0; 8],
            lyrics_open: false,
            lyrics_loading: false,
            lyrics_track: None,
            seeking: false,
            seek_preview_frac: None,
            vol_osd_pct: None,
            eq_phase: 0.0,
            marquee_offset: 0.0,
            marquee_wait: 45,
            is_auto_hidden_by_app: false,
            peek_on_top: false,
        }
    }
}
