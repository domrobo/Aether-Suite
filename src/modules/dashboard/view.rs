//! Card shell compositor (`PixelLayerCache`) and `DashboardSection` layout dispatcher.
//! Powered by the backend-agnostic `Canvas` API (Direct2D + DirectWrite with automatic GDI+ fallback).

use windows::Win32::UI::WindowsAndMessaging::HICON;

use crate::gdip::{Bitmap, Color, LayeredSurface, PointF, RectF, RectI};
use crate::modules::dashboard::model::DashShellKey;
use crate::modules::dashboard::sections::{
    draw_forecast_card, draw_header_and_weather, SectionRenderCtx,
};
use crate::modules::dashboard::window::DashApp;
use crate::render::{draw_on_bitmap, draw_on_surface, Brush, CanvasExt};
use crate::win_utils::scale;

pub fn make_tray_icon() -> Option<HICON> {
    let bmp = Bitmap::new_argb(32, 32)?;
    draw_on_bitmap(&bmp, true, |c| {
        c.fill_ellipse_solid(RectI::new(1, 1, 30, 30), Color::rgb(20, 26, 42));
        c.stroke_ellipse_solid(RectI::new(3, 3, 26, 26), Color::rgb(130, 195, 255), 2.4);
        c.fill_rect_solid(RectI::new(9, 11, 14, 3), Color::WHITE);
        c.fill_rect_solid(RectI::new(9, 18, 14, 3), Color::WHITE);
        c.fill_ellipse_solid(RectI::new(17, 9, 6, 6), Color::rgb(130, 195, 255));
        c.fill_ellipse_solid(RectI::new(10, 16, 6, 6), Color::rgb(130, 195, 255));
    });
    bmp.to_hicon()
}

pub fn sample_accent(bmp: &Bitmap) -> Color {
    let mut r: i64 = 0;
    let mut g: i64 = 0;
    let mut b: i64 = 0;
    let mut c: i64 = 0;
    let step = (bmp.width() / 10).max(1);
    let mut y = 0;
    while y < bmp.height() {
        let mut x = 0;
        while x < bmp.width() {
            let px = bmp.get_pixel(x, y);
            let mx = px.r().max(px.g()).max(px.b());
            if mx >= 45 {
                r += px.r() as i64;
                g += px.g() as i64;
                b += px.b() as i64;
                c += 1;
            }
            x += step;
        }
        y += step;
    }
    if c == 0 {
        return Color::rgb(145, 200, 255);
    }
    Color::rgb(
        (r / c).clamp(90, 255) as u8,
        (g / c).clamp(90, 255) as u8,
        (b / c).clamp(100, 255) as u8,
    )
}

impl DashApp {
    pub(super) fn render_dashboard(&mut self, win_x: i32) {
        self.render_dashboard_at(win_x, win_x, 255);
    }

    pub(super) fn render_dashboard_at(&mut self, blur_win_x: i32, present_x: i32, const_alpha: u8) {
        if self.hwnd.0.is_null() {
            return;
        }
        let (w, h, pad, card_w, card_h, top_y, dpi) = {
            let st = &self.vm.state;
            (st.width, st.height, st.pad, st.card_w, st.card_h, st.top_y, st.dpi)
        };
        let need_new = match &self.surface {
            Some(s) => s.width() != w || s.height() != h,
            None => true,
        };
        if need_new {
            self.surface = LayeredSurface::new(w, h);
        }

        let card = RectI::new(pad, pad, card_w, card_h);
        let rad = self.s(24.0);
        let th = self.vm.state.current_theme();
        let blur_on = self.vm.state.suite_cfg.acrylic_blur_enabled;
        let blur_op = self.vm.state.suite_cfg.acrylic_blur_opacity;
        let blur_x = if blur_on { blur_win_x + pad } else { 0 };
        let blur_y = if blur_on { top_y + pad } else { 0 };

        let shell_key = DashShellKey {
            width: w,
            height: h,
            blur_enabled: blur_on,
            blur_opacity: blur_op,
            blur_x,
            blur_y,
            backdrop_rev: self.backdrop_rev,
            is_liquid_glass: th.is_liquid_glass,
            bg_top: th.bg_top.0,
            bg_bot: th.bg_bot.0,
            rim_top: th.rim_top.0,
            rim_mid: th.rim_mid.0,
            rim_bot: th.rim_bot.0,
            cover_accent: self.vm.state.cover_accent.0,
        };

        let acc = self.vm.state.cover_accent;
        let backdrop_ref = &mut self.backdrop;
        let th_s = th.clone();

        let shell_surf = self.shell_cache.get_or_rebuild_canvas(shell_key, w, h, |c| {
            for i in (1..=4).rev() {
                let sp = scale(i as f32 * 2.8, dpi);
                let sr = RectI::new(
                    card.x - sp / 2,
                    card.y + scale(i as f32 * 1.4, dpi),
                    card.width + sp,
                    card.height + sp / 2,
                );
                c.fill_round_rect_solid(sr, rad + sp / 2, Color::argb(20, 3, 6, 14));
            }

            c.push_clip_round_rect(RectF::from_rect(card), rad as f32);

            let mut drew_blur = false;
            if blur_on {
                let screen_card = RectI::new(blur_x, blur_y, card.width, card.height);
                let frost_alpha = 0.22 + (blur_op as f32 / 220.0) * 0.34;
                drew_blur = backdrop_ref.draw_aligned_alpha_canvas(
                    c,
                    card,
                    screen_card,
                    blur_op,
                    frost_alpha,
                );
            }

            let (bg_top, bg_bot) = if drew_blur {
                let at = ((th_s.bg_top.a() as f32 * 0.50).round() as u8).clamp(58, 132);
                let ab = ((th_s.bg_bot.a() as f32 * 0.56).round() as u8).clamp(70, 148);
                (
                    Color::argb(at, th_s.bg_top.r(), th_s.bg_top.g(), th_s.bg_top.b()),
                    Color::argb(ab, th_s.bg_bot.r(), th_s.bg_bot.g(), th_s.bg_bot.b()),
                )
            } else {
                let at = ((th_s.bg_top.a() as f32 * 0.78).round() as u8).clamp(112, 188);
                let ab = ((th_s.bg_bot.a() as f32 * 0.82).round() as u8).clamp(128, 204);
                (
                    Color::argb(at, th_s.bg_top.r(), th_s.bg_top.g(), th_s.bg_top.b()),
                    Color::argb(ab, th_s.bg_bot.r(), th_s.bg_bot.g(), th_s.bg_bot.b()),
                )
            };
            c.fill_linear_rect_i(
                card,
                PointF::new(card.x as f32, card.y as f32),
                PointF::new(card.right() as f32, card.bottom() as f32),
                bg_top,
                bg_bot,
            );

            let ca = if th_s.is_liquid_glass { 46 } else { 36 };
            c.fill_radial_ellipse(
                RectF::new(
                    (card.x - scale(40.0, dpi)) as f32,
                    (card.y + scale(90.0, dpi)) as f32,
                    scale(280.0, dpi) as f32,
                    scale(220.0, dpi) as f32,
                ),
                Color::argb(ca, acc.r(), acc.g(), acc.b()),
                Color::argb(0, acc.r(), acc.g(), acc.b()),
            );

            let top_sheen_a: u8 = if th_s.is_liquid_glass { 64 } else { 26 };
            let bot_sheen_a: u8 = if th_s.is_liquid_glass { 26 } else { 10 };
            let sheen_stops = [
                (0.0, Color::argb(top_sheen_a, 255, 255, 255)),
                (0.22, Color::argb(top_sheen_a / 4, 240, 248, 255)),
                (0.78, Color::argb(bot_sheen_a / 3, 220, 238, 255)),
                (1.0, Color::argb(bot_sheen_a, 215, 236, 255)),
            ];
            c.fill_rect(
                RectF::from_rect(card),
                &Brush::Linear {
                    p0: PointF::new(card.x as f32, card.y as f32),
                    p1: PointF::new(card.x as f32, card.bottom() as f32),
                    stops: &sheen_stops,
                },
            );

            if th_s.is_liquid_glass {
                let gloss = RectI::new(
                    card.x + scale(14.0, dpi),
                    card.y + scale(2.0, dpi),
                    card.width - scale(28.0, dpi),
                    scale(24.0, dpi),
                );
                c.fill_linear_round_rect_i(
                    gloss,
                    scale(12.0, dpi),
                    PointF::new(gloss.x as f32, gloss.y as f32),
                    PointF::new(gloss.x as f32, gloss.bottom() as f32),
                    Color::argb(58, 255, 255, 255),
                    Color::argb(0, 255, 255, 255),
                );
            }

            c.pop_clip();

            let rim_stops = [
                (0.0, th_s.rim_top),
                (0.35, th_s.rim_mid),
                (0.65, th_s.rim_mid),
                (1.0, th_s.rim_bot),
            ];
            c.stroke_round_rect_i(
                card,
                rad,
                &Brush::Linear {
                    p0: PointF::new(card.x as f32, card.y as f32),
                    p1: PointF::new(card.right() as f32, card.bottom() as f32),
                    stops: &rim_stops,
                },
                (1.35 * dpi).max(1.0),
            );
        });

        let Some(mut surf) = self.surface.take() else {
            return;
        };

        if let Some(shell) = shell_surf {
            surf.copy_from_surface(shell);
        } else {
            surf.clear_transparent();
        }

        let s16 = self.s(16.0);
        let s32 = self.s(32.0);
        let s54 = self.s(54.0);
        let s74 = self.s(74.0);
        let s82 = self.s(82.0);

        draw_on_surface(&surf, false, |c| {
            c.push_clip_round_rect(RectF::from_rect(card), rad as f32);

            self.hits.clear();

            let mx = card.x + s16;
            let mw = card.width - s32;
            let mut y = card.y + s16;

            draw_header_and_weather(c, &th, &self.vm, &mut self.hits, mx, y, mw);
            y += s54;

            if self.vm.state.cfg.show_weather_pill
                && self.vm.state.forecast_expanded
                && !self.vm.state.weather.forecast.is_empty()
            {
                draw_forecast_card(c, &th, &self.vm, RectI::new(mx, y, mw, s74));
                y += s82;
            }

            // Dynamic OCP DashboardSection loop
            let ctx = SectionRenderCtx {
                vm: &self.vm,
                th: &th,
                cover_bmp: self.cover_bmp.as_ref(),
            };
            for blk in &self.vm.state.cfg.blocks {
                if !blk.enabled {
                    continue;
                }
                if let Some(sec) = self.sections.iter().find(|s| s.id() == blk.id.as_str()) {
                    let sh = sec.measure_height(&self.vm, dpi);
                    sec.render(c, RectI::new(mx, y, mw, sh), &ctx, &mut self.hits);
                    y += sh;
                }
            }

            c.pop_clip();
        });

        surf.present(self.hwnd, present_x, top_y, const_alpha);
        self.surface = Some(surf);
    }
}
