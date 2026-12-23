//! CoreAudio volume and WMI/DDC-CI brightness sliders `DashboardSection`.

use crate::gdip::{Color, RectF, RectI};
use crate::modules::dashboard::model::{DashHitMap, DashTheme};
use crate::modules::dashboard::sections::{draw_sub_glass, DashboardSection, SectionRenderCtx};
use crate::modules::dashboard::viewmodel::DashboardViewModel;
use crate::render::{Canvas, CanvasExt, TextAlign, TextStyle};
use crate::ui_icons::{draw_line_icon_canvas, LineIcon};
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
        c: &mut dyn Canvas,
        rect: RectI,
        ctx: &SectionRenderCtx<'_>,
        hits: &mut DashHitMap,
    ) {
        let st = &ctx.vm.state;
        let dpi = st.dpi;
        let s = |v: f32| scale(v, dpi);
        let r = RectI::new(rect.x, rect.y, rect.width, s(88.0));
        draw_sub_glass(c, ctx.th, r, s(16.0));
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
            c,
            ctx.th,
            vr,
            if st.vol_muted {
                LineIcon::VolumeMuted
            } else {
                LineIcon::Volume
            },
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
            c,
            ctx.th,
            br,
            LineIcon::Sun,
            st.bright_pct,
            hits.r_bright_track,
            false,
            dpi,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_slider_row(
    c: &mut dyn Canvas,
    th: &DashTheme,
    row_r: RectI,
    icon: LineIcon,
    pct: i32,
    track: RectI,
    icon_hov: bool,
    dpi: f32,
) {
    let s = |v: f32| scale(v, dpi);
    let st_p = TextStyle::new("Consolas", 8.2, TextAlign::Far, TextAlign::Center, true, false);

    if icon_hov {
        c.fill_ellipse_solid(
            RectI::new(row_r.x, row_r.y + s(2.0), s(24.0), s(24.0)),
            Color::argb(32, 255, 255, 255),
        );
    }
    let ico_sz = s(16.0);
    let ico_r = RectI::new(
        row_r.x + (s(24.0) - ico_sz) / 2,
        row_r.y + (row_r.height - ico_sz) / 2,
        ico_sz,
        ico_sz,
    );
    draw_line_icon_canvas(
        c,
        icon,
        ico_r,
        if icon_hov {
            Color::WHITE
        } else {
            Color::rgb(230, 234, 242)
        },
        dpi,
    );

    c.fill_round_rect_solid(track, track.height / 2, Color::argb(40, 255, 255, 255));

    let fw = ((track.width as f64 * (pct as f64 / 100.0)).round() as i32).max(track.height);
    let fr = RectI::new(track.x, track.y, fw, track.height);
    c.fill_round_rect_solid(fr, track.height / 2, th.accent1);

    let td = s(14.0);
    let tx = track.x + (((track.width - td) as f64 * (pct as f64 / 100.0)).round() as i32);
    let tr_r = RectI::new(tx, track.y + (track.height - td) / 2, td, td);
    c.fill_ellipse_solid(tr_r, Color::rgb(237, 237, 237));
    c.stroke_ellipse_solid(tr_r, Color::argb(90, 255, 255, 255), 1.0);

    c.draw_text(
        &format!("{}%", pct),
        &st_p,
        Color::argb(225, 235, 248, 255),
        RectF::new(
            (track.right() + s(4.0)) as f32,
            row_r.y as f32,
            s(36.0) as f32,
            row_r.height as f32,
        ),
    );
}
