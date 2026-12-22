//! CoreAudio volume and WMI/DDC-CI brightness sliders `DashboardSection`.

use crate::gdip::{
    Color, Font, Graphics, GraphicsPath, LinearGradientBrush, Pen, PointI, RectF, RectI,
    SolidBrush, StringFormat, STRING_ALIGN_CENTER, STRING_ALIGN_FAR,
};
use crate::modules::dashboard::model::{DashHitMap, DashTheme};
use crate::modules::dashboard::sections::{draw_sub_glass, DashboardSection, SectionRenderCtx};
use crate::modules::dashboard::viewmodel::DashboardViewModel;
use crate::win_utils::scale;

pub struct SlidersSection;

impl DashboardSection for SlidersSection {
    fn id(&self) -> &'static str {
        "sliders"
    }

    fn measure_height(&self, _vm: &DashboardViewModel, dpi: f32) -> i32 {
        scale(96.0, dpi)
    }

    fn render(
        &self,
        g: &Graphics,
        rect: RectI,
        ctx: &SectionRenderCtx<'_>,
        hits: &mut DashHitMap,
    ) {
        let st = &ctx.vm.state;
        let dpi = st.dpi;
        let s = |v: f32| scale(v, dpi);
        let r = RectI::new(rect.x, rect.y, rect.width, s(88.0));
        draw_sub_glass(g, ctx.th, r, s(16.0));
        let pad_x = s(14.0);
        let row_h = r.height / 2;

        let vr = RectI::new(r.x + pad_x, r.y + s(6.0), r.width - pad_x * 2, row_h - s(8.0));
        hits.r_vol_icon = RectI::new(vr.x, vr.y, s(26.0), vr.height);
        hits.r_vol_track = RectI::new(
            vr.x + s(32.0),
            vr.y + (vr.height - s(8.0)) / 2,
            vr.width - s(74.0),
            s(8.0),
        );
        draw_slider_row(
            g,
            ctx.th,
            vr,
            if st.vol_muted { "🔇" } else { "🔊" },
            st.vol_pct,
            hits.r_vol_track,
            st.hover_id == 4,
            dpi,
        );

        let br = RectI::new(
            r.x + pad_x,
            r.y + row_h + s(2.0),
            r.width - pad_x * 2,
            row_h - s(8.0),
        );
        hits.r_bright_track = RectI::new(
            br.x + s(32.0),
            br.y + (br.height - s(8.0)) / 2,
            br.width - s(74.0),
            s(8.0),
        );
        draw_slider_row(
            g,
            ctx.th,
            br,
            "☀",
            st.bright_pct,
            hits.r_bright_track,
            false,
            dpi,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_slider_row(
    g: &Graphics,
    th: &DashTheme,
    row_r: RectI,
    glyph: &str,
    pct: i32,
    track: RectI,
    icon_hov: bool,
    dpi: f32,
) {
    let s = |v: f32| scale(v, dpi);
    let f_g = Font::new("Segoe UI Symbol", 10.5);
    let f_p = Font::new("Segoe UI Semibold", 8.2);
    let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);
    let sf_r = StringFormat::new(STRING_ALIGN_FAR, STRING_ALIGN_CENTER, true, false);

    if icon_hov {
        let hb = SolidBrush::new(Color::argb(42, 255, 255, 255));
        g.fill_ellipse_i(&hb, RectI::new(row_r.x, row_r.y + s(2.0), s(24.0), s(24.0)));
    }
    let gb = SolidBrush::new(Color::WHITE);
    g.draw_string(
        glyph,
        &f_g,
        &gb,
        RectF::new(row_r.x as f32, row_r.y as f32, s(24.0) as f32, row_r.height as f32),
        &sf_c,
    );

    if let Some(tp) = GraphicsPath::round_rect(track, track.height / 2) {
        let tb = SolidBrush::new(Color::argb(46, 255, 255, 255));
        g.fill_path(&tb, &tp);
    }

    let fw = ((track.width as f64 * (pct as f64 / 100.0)).round() as i32).max(track.height);
    let fr = RectI::new(track.x, track.y, fw, track.height);
    if let Some(fp) = GraphicsPath::round_rect(fr, track.height / 2) {
        let fb = LinearGradientBrush::new_i(
            PointI::new(track.x, track.y),
            PointI::new(track.right(), track.y),
            th.accent1,
            th.accent2,
        );
        g.fill_path(&fb, &fp);
    }

    let td = s(14.0);
    let tx = track.x + (((track.width - td) as f64 * (pct as f64 / 100.0)).round() as i32);
    let tr = RectI::new(tx, track.y + (track.height - td) / 2, td, td);
    let th_b = SolidBrush::new(Color::WHITE);
    let tp_pen = Pen::new(Color::argb(140, 180, 220, 255), 1.2);
    g.fill_ellipse_i(&th_b, tr);
    g.draw_ellipse_i(&tp_pen, tr);

    let pb = SolidBrush::new(Color::argb(225, 235, 248, 255));
    g.draw_string(
        &format!("{}%", pct),
        &f_p,
        &pb,
        RectF::new(
            (track.right() + s(4.0)) as f32,
            row_r.y as f32,
            s(36.0) as f32,
            row_r.height as f32,
        ),
        &sf_r,
    );
}
