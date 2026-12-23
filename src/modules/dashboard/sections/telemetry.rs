//! CPU / RAM / Battery circular ring telemetry `DashboardSection`.

use crate::gdip::{
    Color, Font, Graphics, Pen, RectF, RectI, SolidBrush, StringFormat, STRING_ALIGN_CENTER,
};
use crate::i18n::tr;
use crate::modules::dashboard::model::{DashHitMap, DashTheme};
use crate::modules::dashboard::sections::{draw_sub_glass, DashboardSection, SectionRenderCtx};
use crate::modules::dashboard::viewmodel::DashboardViewModel;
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
        g: &Graphics,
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
            g,
            ctx.th,
            RectI::new(r.x, r.y, cw, r.height),
            "CPU",
            st.disp_cpu,
            ctx.th.cpu_col,
            dpi,
        );
        draw_single_gauge(
            g,
            ctx.th,
            RectI::new(r.x + cw + gap, r.y, cw, r.height),
            "RAM",
            st.disp_ram,
            ctx.th.ram_col,
            dpi,
        );
        draw_single_gauge(
            g,
            ctx.th,
            RectI::new(r.x + (cw + gap) * 2, r.y, r.width - (cw + gap) * 2, r.height),
            if st.bat_charging {
                tr(st.lang(), "⚡ БАТ", "⚡ BAT")
            } else {
                tr(st.lang(), "БАТАРЕЯ", "BATTERY")
            },
            st.disp_bat,
            ctx.th.bat_col,
            dpi,
        );
    }
}

fn draw_single_gauge(
    g: &Graphics,
    th: &DashTheme,
    r: RectI,
    label: &str,
    pct: f32,
    arc_col: Color,
    dpi: f32,
) {
    let s = |v: f32| scale(v, dpi);
    draw_sub_glass(g, th, r, s(14.0));
    let ring_sz = s(46.0);
    let ring_r = RectI::new(r.x + (r.width - ring_sz) / 2, r.y + s(10.0), ring_sz, ring_sz);

    let stroke_w = (4.2 * dpi).max(2.0);
    let bg_pen = Pen::new(Color::argb(40, 255, 255, 255), stroke_w);
    g.draw_arc(&bg_pen, ring_r, 0.0, 360.0);

    let clamped = pct.clamp(0.0, 100.0);
    let sweep = ((clamped / 100.0) * 360.0).max(4.0);
    let fg_pen = Pen::new(arc_col, stroke_w);
    fg_pen.set_round_caps();
    g.draw_arc(&fg_pen, ring_r, -90.0, sweep);

    let f_val = Font::new("Segoe UI Semibold", 8.5);
    let f_lbl = Font::new("Segoe UI", 7.4);
    let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);
    let vb = SolidBrush::new(Color::WHITE);
    g.draw_string(
        &format!("{}%", clamped.round() as i32),
        &f_val,
        &vb,
        RectF::from_rect(ring_r),
        &sf_c,
    );
    let lb = SolidBrush::new(Color::argb(195, 220, 236, 255));
    g.draw_string(
        label,
        &f_lbl,
        &lb,
        RectF::new(
            r.x as f32,
            (ring_r.bottom() + s(6.0)) as f32,
            r.width as f32,
            s(16.0) as f32,
        ),
        &sf_c,
    );
}
