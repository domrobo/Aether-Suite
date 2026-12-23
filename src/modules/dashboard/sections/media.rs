//! Now-playing SMTC Media Card `DashboardSection`.

use crate::gdip::{Color, PointF, RectF, RectI};
use crate::modules::dashboard::model::DashHitMap;
use crate::modules::dashboard::sections::{draw_sub_glass, DashboardSection, SectionRenderCtx};
use crate::modules::dashboard::viewmodel::DashboardViewModel;
use crate::render::{Brush, Canvas, CanvasExt, TextAlign, TextStyle};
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
        c: &mut dyn Canvas,
        rect: RectI,
        ctx: &SectionRenderCtx<'_>,
        hits: &mut DashHitMap,
    ) {
        let st = &ctx.vm.state;
        let dpi = st.dpi;
        let s = |v: f32| scale(v, dpi);
        let r = RectI::new(rect.x, rect.y, rect.width, s(96.0));
        draw_sub_glass(c, ctx.th, r, s(16.0));

        let art_sz = s(58.0);
        let art_r = RectI::new(r.x + s(12.0), r.y + s(14.0), art_sz, art_sz);
        c.push_clip_round_rect(RectF::from_rect(art_r), s(11.0) as f32);
        if let Some(bmp) = ctx.cover_bmp {
            c.draw_bitmap(bmp, RectF::from_rect(art_r), None, 1.0);
        } else {
            c.fill_linear_rect_i(
                art_r,
                PointF::new(art_r.x as f32, art_r.y as f32),
                PointF::new(art_r.right() as f32, art_r.bottom() as f32),
                Color::argb(80, 255, 255, 255),
                Color::argb(24, 195, 225, 255),
            );
            let st_sym = TextStyle::centered("Segoe UI Symbol", 18.0);
            c.draw_text("♫", &st_sym, Color::WHITE, RectF::from_rect(art_r));
        }
        c.pop_clip();
        c.stroke_round_rect_solid(art_r, s(11.0), Color::argb(130, 255, 255, 255), 1.0);

        let ix = art_r.right() + s(12.0);
        let iw = r.right() - ix - s(12.0);
        let st_t = TextStyle::single_line("Segoe UI Semibold", 9.6, TextAlign::Near);
        let st_a = TextStyle::single_line("Segoe UI", 8.2, TextAlign::Near);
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
        c.draw_text(
            title_str,
            &st_t,
            Color::WHITE,
            RectF::new(ix as f32, (r.y + s(12.0)) as f32, iw as f32, s(20.0) as f32),
        );
        c.draw_text(
            artist_str,
            &st_a,
            Color::argb(195, 220, 236, 255),
            RectF::new(ix as f32, (r.y + s(31.0)) as f32, iw as f32, s(16.0) as f32),
        );

        let cy = r.y + s(50.0);
        let b_sz = s(24.0);
        let p_sz = s(28.0);
        hits.r_prev = RectI::new(ix, cy + s(2.0), b_sz, b_sz);
        hits.r_play = RectI::new(hits.r_prev.right() + s(8.0), cy, p_sz, p_sz);
        hits.r_next = RectI::new(hits.r_play.right() + s(8.0), cy + s(2.0), b_sz, b_sz);

        draw_media_skip(c, hits.r_prev, false, st.hover_id == 1, dpi);
        draw_media_play_orb(c, hits.r_play, st.media.is_playing, st.hover_id == 2, dpi);
        draw_media_skip(c, hits.r_next, true, st.hover_id == 3, dpi);

        let bar_h = s(3.5).max(2);
        let bar = RectI::new(
            r.x + s(12.0),
            r.bottom() - s(10.0),
            r.width - s(24.0),
            bar_h,
        );
        c.fill_round_rect_solid(bar, s(2.0), Color::argb(45, 255, 255, 255));
        if st.media.duration_sec > 1.0 {
            let frac = (st.media.live_position_sec() / st.media.duration_sec).clamp(0.0, 1.0);
            if frac > 0.01 {
                let fw = ((bar.width as f64 * frac).round() as i32).max(bar.height);
                c.fill_round_rect_solid(
                    RectI::new(bar.x, bar.y, fw, bar.height),
                    s(2.0),
                    Color::argb(240, 255, 255, 255),
                );
            }
        }
    }
}

fn draw_media_play_orb(c: &mut dyn Canvas, r: RectI, playing: bool, hov: bool, dpi: f32) {
    let s = |v: f32| scale(v, dpi);
    let stops = [
        (0.0, Color::argb(if hov { 135 } else { 95 }, 255, 255, 255)),
        (1.0, Color::argb(if hov { 65 } else { 38 }, 200, 230, 255)),
    ];
    c.fill_ellipse(
        RectF::from_rect(r),
        &Brush::Linear {
            p0: PointF::new(r.x as f32, r.y as f32),
            p1: PointF::new(r.x as f32, r.bottom() as f32),
            stops: &stops,
        },
    );
    c.stroke_ellipse_solid(r, Color::argb(215, 255, 255, 255), 1.1);

    let cx = r.x + r.width / 2;
    let cy = r.y + r.height / 2;
    if playing {
        let bw = s(2.8).max(2);
        let bh = s(9.5).max(4);
        let gap = s(1.4).max(1);
        c.fill_rect_solid(RectI::new(cx - bw - gap, cy - bh / 2, bw, bh), Color::WHITE);
        c.fill_rect_solid(RectI::new(cx + gap, cy - bh / 2, bw, bh), Color::WHITE);
    } else {
        let cxf = cx as f32;
        let cyf = cy as f32;
        let tri = [
            PointF::new(cxf - 2.8 * dpi, cyf - 4.8 * dpi),
            PointF::new(cxf + 5.0 * dpi, cyf),
            PointF::new(cxf - 2.8 * dpi, cyf + 4.8 * dpi),
        ];
        c.fill_polygon(&tri, Color::WHITE);
    }
}

fn draw_media_skip(c: &mut dyn Canvas, r: RectI, next: bool, hov: bool, dpi: f32) {
    if hov {
        c.fill_ellipse_solid(r, Color::argb(48, 255, 255, 255));
    }
    let cx = (r.x + r.width / 2) as f32;
    let cy = (r.y + r.height / 2) as f32;
    let col = if hov {
        Color::WHITE
    } else {
        Color::argb(220, 235, 248, 255)
    };
    if next {
        let tri = [
            PointF::new(cx - 4.2 * dpi, cy - 4.0 * dpi),
            PointF::new(cx + 2.2 * dpi, cy),
            PointF::new(cx - 4.2 * dpi, cy + 4.0 * dpi),
        ];
        c.fill_polygon(&tri, col);
        c.fill_rect(
            RectF::new(cx + 2.8 * dpi, cy - 4.0 * dpi, 1.8 * dpi, 8.0 * dpi),
            &Brush::Solid(col),
        );
    } else {
        let tri = [
            PointF::new(cx + 4.2 * dpi, cy - 4.0 * dpi),
            PointF::new(cx - 2.2 * dpi, cy),
            PointF::new(cx + 4.2 * dpi, cy + 4.0 * dpi),
        ];
        c.fill_polygon(&tri, col);
        c.fill_rect(
            RectF::new(cx - 4.6 * dpi, cy - 4.0 * dpi, 1.8 * dpi, 8.0 * dpi),
            &Brush::Solid(col),
        );
    }
}
