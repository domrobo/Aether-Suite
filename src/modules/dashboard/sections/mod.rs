//! Open/Closed `DashboardSection` trait & registry for Control Center blocks.
//! Every section renders onto the backend-agnostic `Canvas` trait (Direct2D + DirectWrite with GDI+ fallback).

pub mod actions_themes;
pub mod calendar;
pub mod dev_bar;
pub mod header_weather;
pub mod media;
pub mod sliders;
pub mod telemetry;
pub mod toggles_drawers;

use crate::gdip::{Bitmap, Color, PointF, RectI};
use crate::modules::dashboard::model::{DashHitMap, DashTheme};
use crate::modules::dashboard::viewmodel::DashboardViewModel;
use crate::render::{Canvas, CanvasExt};

pub use self::actions_themes::{QuickActionsSection, ThemesSection};
pub use self::calendar::CalendarSection;
pub use self::dev_bar::DevQuickBarSection;
pub use self::header_weather::{draw_forecast_card, draw_header_and_weather};
pub use self::media::MediaSection;
pub use self::sliders::SlidersSection;
pub use self::telemetry::TelemetrySection;
pub use self::toggles_drawers::TogglesDrawersSection;

pub struct SectionRenderCtx<'a> {
    pub vm: &'a DashboardViewModel,
    pub th: &'a DashTheme,
    pub cover_bmp: Option<&'a Bitmap>,
}

/// OCP interface for every configurable Control Center section.
/// New blocks can be added by implementing `DashboardSection` and registering them.
pub trait DashboardSection: Send + Sync {
    fn id(&self) -> &'static str;
    /// Total vertical advance (content height + bottom spacing) in physical pixels.
    fn measure_height(&self, vm: &DashboardViewModel, dpi: f32) -> i32;
    /// Renders the section inside `rect` (where `rect.height == measure_height - spacing`)
    /// and populates its interactive hit regions in `hits`.
    fn render(
        &self,
        c: &mut dyn Canvas,
        rect: RectI,
        ctx: &SectionRenderCtx<'_>,
        hits: &mut DashHitMap,
    );
}

pub fn default_sections() -> Vec<Box<dyn DashboardSection>> {
    vec![
        Box::new(CalendarSection),
        Box::new(MediaSection),
        Box::new(TelemetrySection),
        Box::new(SlidersSection),
        Box::new(TogglesDrawersSection),
        Box::new(DevQuickBarSection),
        Box::new(QuickActionsSection),
        Box::new(ThemesSection),
    ]
}

pub fn draw_sub_glass(c: &mut dyn Canvas, th: &DashTheme, r: RectI, rad: i32) {
    c.fill_linear_round_rect_i(
        r,
        rad,
        PointF::new(r.x as f32, r.y as f32),
        PointF::new(r.x as f32, r.bottom() as f32),
        th.sub_top,
        th.sub_bot,
    );
    c.stroke_linear_round_rect_i(
        r,
        rad,
        PointF::new(r.x as f32, r.y as f32),
        PointF::new(r.right() as f32, r.bottom() as f32),
        th.sub_rim,
        Color::argb(28, th.sub_rim.r(), th.sub_rim.g(), th.sub_rim.b()),
        1.0,
    );
}
