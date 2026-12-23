//! Now-playing SMTC Media Card `DashboardSection`.

use crate::gdip::{
    Color, Font, Graphics, GraphicsPath, LinearGradientBrush, Pen, PointF, PointI, RectF, RectI,
    SolidBrush, StringFormat, COMBINE_MODE_INTERSECT, STRING_ALIGN_CENTER, STRING_ALIGN_NEAR,
};
use crate::modules::dashboard::model::DashHitMap;
use crate::modules::dashboard::sections::{draw_sub_glass, DashboardSection, SectionRenderCtx};
use crate::modules::dashboard::viewmodel::DashboardViewModel;
use crate::win_utils::scale;

pub struct MediaSection;

impl DashboardSection for MediaSection {
    fn id(&self) -> &'static str {
        "media"
    }

    fn measure_height(&self, _vm: &DashboardViewModel, dpi: f32) -> i32 {
        scale(106.0, dpi)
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
        let r = RectI::new(rect.x, rect.y, rect.width, s(96.0));
        draw_sub_glass(g, ctx.th, r, s(16.0));

        let art_sz = s(58.0);
        let art_r = RectI::new(r.x + s(12.0), r.y + s(14.0), art_sz, art_sz);
        if let Some(ap) = GraphicsPath::round_rect(art_r, s(11.0)) {
            let saved = g.save();
            g.set_clip_path(&ap, COMBINE_MODE_INTERSECT);
            if let Some(bmp) = ctx.cover_bmp {
                g.draw_image_rect(bmp, art_r);
            } else {
                let fb = LinearGradientBrush::new_i(
                    PointI::new(art_r.x, art_r.y),
                    PointI::new(art_r.right(), art_r.bottom()),
                    Color::argb(80, 255, 255, 255),
                    Color::argb(24, 195, 225, 255),
                );
                g.fill_rect_i(&fb, art_r);
                let fn_sym = Font::new("Segoe UI Symbol", 18.0);
                let nb = SolidBrush::new(Color::WHITE);
                let sf = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);
                g.draw_string("♫", &fn_sym, &nb, RectF::from_rect(art_r), &sf);
            }
            g.restore(saved);
            let bp = Pen::new(Color::argb(130, 255, 255, 255), 1.0);
            g.draw_path(&bp, &ap);
        }

        let ix = art_r.right() + s(12.0);
        let iw = r.right() - ix - s(12.0);
        let f_t = Font::new("Segoe UI Semibold", 9.6);
        let f_a = Font::new("Segoe UI", 8.2);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);
        let lang = st.lang();
        let title_str = if st.media.has_session {
            st.media.title.as_str()
        } else {
            crate::i18n::tr(lang, "Немає активного треку", "No active track")
        };
        let artist_str = if st.media.has_session {
            st.media.artist.as_str()
        } else {
            crate::i18n::tr(lang, "Spotify або браузер", "Spotify or browser")
        };
        let tb = SolidBrush::new(Color::WHITE);
        g.draw_string(
            title_str,
            &f_t,
            &tb,
            RectF::new(ix as f32, (r.y + s(12.0)) as f32, iw as f32, s(20.0) as f32),
            &sf_l,
        );
        let ab = SolidBrush::new(Color::argb(195, 220, 236, 255));
        g.draw_string(
            artist_str,
            &f_a,
            &ab,
            RectF::new(ix as f32, (r.y + s(31.0)) as f32, iw as f32, s(16.0) as f32),
            &sf_l,
        );

        let cy = r.y + s(50.0);
        let b_sz = s(24.0);
        let p_sz = s(28.0);
        hits.r_prev = RectI::new(ix, cy + s(2.0), b_sz, b_sz);
        hits.r_play = RectI::new(hits.r_prev.right() + s(8.0), cy, p_sz, p_sz);
        hits.r_next = RectI::new(hits.r_play.right() + s(8.0), cy + s(2.0), b_sz, b_sz);

        draw_media_skip(g, hits.r_prev, false, st.hover_id == 1, dpi);
        draw_media_play_orb(g, hits.r_play, st.media.is_playing, st.hover_id == 2, dpi);
        draw_media_skip(g, hits.r_next, true, st.hover_id == 3, dpi);

        let bar_h = s(3.5).max(2);
        let bar = RectI::new(
            r.x + s(12.0),
            r.bottom() - s(10.0),
            r.width - s(24.0),
            bar_h,
        );
        if let Some(tp) = GraphicsPath::round_rect(bar, s(2.0)) {
            let tr_b = SolidBrush::new(Color::argb(45, 255, 255, 255));
            g.fill_path(&tr_b, &tp);
        }
        if st.media.duration_sec > 1.0 {
            let frac = (st.media.live_position_sec() / st.media.duration_sec).clamp(0.0, 1.0);
            if frac > 0.01 {
                let fw = ((bar.width as f64 * frac).round() as i32).max(bar.height);
                if let Some(fp) =
                    GraphicsPath::round_rect(RectI::new(bar.x, bar.y, fw, bar.height), s(2.0))
                {
                    let fb = SolidBrush::new(Color::argb(240, 255, 255, 255));
                    g.fill_path(&fb, &fp);
                }
            }
        }
    }
}

fn draw_media_play_orb(g: &Graphics, r: RectI, playing: bool, hov: bool, dpi: f32) {
    let s = |v: f32| scale(v, dpi);
    let bg = LinearGradientBrush::new_i(
        PointI::new(r.x, r.y),
        PointI::new(r.x, r.bottom()),
        Color::argb(if hov { 135 } else { 95 }, 255, 255, 255),
        Color::argb(if hov { 65 } else { 38 }, 200, 230, 255),
    );
    g.fill_ellipse_i(&bg, r);
    let rim = Pen::new(Color::argb(215, 255, 255, 255), 1.1);
    g.draw_ellipse_i(&rim, r);

    let b = SolidBrush::new(Color::WHITE);
    let cx = r.x + r.width / 2;
    let cy = r.y + r.height / 2;
    if playing {
        let bw = s(2.8).max(2);
        let bh = s(9.5).max(4);
        let gap = s(1.4).max(1);
        g.fill_rect_i(&b, RectI::new(cx - bw - gap, cy - bh / 2, bw, bh));
        g.fill_rect_i(&b, RectI::new(cx + gap, cy - bh / 2, bw, bh));
    } else {
        let cxf = cx as f32;
        let cyf = cy as f32;
        let tri = [
            PointF::new(cxf - 2.8 * dpi, cyf - 4.8 * dpi),
            PointF::new(cxf + 5.0 * dpi, cyf),
            PointF::new(cxf - 2.8 * dpi, cyf + 4.8 * dpi),
        ];
        g.fill_polygon(&b, &tri);
    }
}

fn draw_media_skip(g: &Graphics, r: RectI, next: bool, hov: bool, dpi: f32) {
    if hov {
        let hb = SolidBrush::new(Color::argb(48, 255, 255, 255));
        g.fill_ellipse_i(&hb, r);
    }
    let cx = (r.x + r.width / 2) as f32;
    let cy = (r.y + r.height / 2) as f32;
    let b = SolidBrush::new(if hov {
        Color::WHITE
    } else {
        Color::argb(220, 235, 248, 255)
    });
    if next {
        let tri = [
            PointF::new(cx - 4.2 * dpi, cy - 4.0 * dpi),
            PointF::new(cx + 2.2 * dpi, cy),
            PointF::new(cx - 4.2 * dpi, cy + 4.0 * dpi),
        ];
        g.fill_polygon(&b, &tri);
        g.fill_rect_f(
            &b,
            RectF::new(cx + 2.8 * dpi, cy - 4.0 * dpi, 1.8 * dpi, 8.0 * dpi),
        );
    } else {
        let tri = [
            PointF::new(cx + 4.2 * dpi, cy - 4.0 * dpi),
            PointF::new(cx - 2.2 * dpi, cy),
            PointF::new(cx + 4.2 * dpi, cy + 4.0 * dpi),
        ];
        g.fill_polygon(&b, &tri);
        g.fill_rect_f(
            &b,
            RectF::new(cx - 4.6 * dpi, cy - 4.0 * dpi, 1.8 * dpi, 8.0 * dpi),
        );
    }
}
