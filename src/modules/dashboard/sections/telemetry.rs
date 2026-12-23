//! CPU / RAM / Battery circular ring telemetry `DashboardSection`.

use crate::gdip::{Color, RectF, RectI};
use crate::i18n::tr;
use crate::modules::dashboard::model::{DashHitMap, DashTheme};
use crate::modules::dashboard::sections::{draw_sub_glass, DashboardSection, SectionRenderCtx};
use crate::modules::dashboard::viewmodel::DashboardViewModel;
use crate::render::{Canvas, CanvasExt, TextStyle};
use crate::win_utils::scale;

pub struct TelemetrySection;

impl DashboardSection for TelemetrySection {
    fn id(&self) -> &'static str {
        "telemetry"
    }

    fn measure_height(&self, _vm: &DashboardViewModel, dpi: f32) -> i32 {
        scale(96.0, dpi)
    }

    fn render(
        &self,
        c: &mut dyn Canvas,
        rect: RectI,
        ctx: &SectionRenderCtx<'_>,
        _hits: &mut DashHitMap,
    ) {
        let st = &ctx.vm.state;
        let dpi = st.dpi;
        let s = |v: f32| scale(v, dpi);
        let r = RectI::new(rect.x, rect.y, rect.width, s(86.0));
        let gap = s(10.0);
        let cw = (r.width - gap * 2) / 3;
        draw_single_gauge(
            c,
            ctx.th,
            RectI::new(r.x, r.y, cw, r.height),
            "CPU",
            st.disp_cpu,
            ctx.th.cpu_col,
            dpi,
        );
        draw_single_gauge(
            c,
            ctx.th,
            RectI::new(r.x + cw + gap, r.y, cw, r.height),
            "RAM",
            st.disp_ram,
            ctx.th.ram_col,
            dpi,
        );
        draw_single_gauge(
            c,
            ctx.th,
            RectI::new(r.x + (cw + gap) * 2, r.y, r.width - (cw + gap) * 2, r.height),
            if st.bat_charging {
                tr(st.lang(), "Зарядка", "Charging")
            } else {
                tr(st.lang(), "Батарея", "Battery")
            },
            st.disp_bat,
            ctx.th.bat_col,
            dpi,
        );
    }
}

fn draw_single_gauge(
    c: &mut dyn Canvas,
    th: &DashTheme,
    r: RectI,
    label: &str,
    pct: f32,
    arc_col: Color,
    dpi: f32,
) {
    let s = |v: f32| scale(v, dpi);
    draw_sub_glass(c, th, r, s(14.0));
    let ring_sz = s(46.0);
    let ring_r = RectI::new(r.x + (r.width - ring_sz) / 2, r.y + s(10.0), ring_sz, ring_sz);

    let stroke_w = (4.2 * dpi).max(2.0);
    c.stroke_ellipse_solid(ring_r, Color::argb(40, 255, 255, 255), stroke_w);

    let clamped = pct.clamp(0.0, 100.0);
    let sweep = ((clamped / 100.0) * 360.0).max(4.0);
    if sweep >= 359.5 {
        c.stroke_ellipse_solid(ring_r, arc_col, stroke_w);
    } else {
        c.draw_arc(RectF::from_rect(ring_r), -90.0, sweep, arc_col, stroke_w, true);
    }

    let st_val = TextStyle::centered("Consolas", 8.6);
    let st_lbl = TextStyle::centered("Segoe UI", 7.8);
    c.draw_text(
        &format!("{}%", clamped.round() as i32),
        &st_val,
        Color::WHITE,
        RectF::from_rect(ring_r),
    );
    c.draw_text(
        label,
        &st_lbl,
        Color::argb(195, 220, 236, 255),
        RectF::new(
            r.x as f32,
            (ring_r.bottom() + s(6.0)) as f32,
            r.width as f32,
            s(16.0) as f32,
        ),
    );
}
