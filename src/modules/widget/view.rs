//! Liquid Glass View rendering for the Media Widget (`impl WidgetApp` visual layer).
//! Powered by the backend-agnostic `Canvas` API (hardware Direct2D + DirectWrite with automatic GDI+ fallback).

use windows::Win32::UI::WindowsAndMessaging::HICON;

use crate::gdip::{set_layered_bitmap, Bitmap, Color, LayeredSurface, PointF, RectF, RectI};
use crate::i18n::tr;
use crate::modules::widget::model::{WidgetMenuAct, WidgetShellKey};
use crate::modules::widget::viewmodel::format_time;
use crate::modules::widget::window::WidgetApp;
use crate::render::{draw_on_bitmap, draw_on_surface, Brush, Canvas, CanvasExt, TextAlign, TextStyle};
use crate::suite_ipc::is_suite_autostart_enabled;
use crate::theme::SuiteTheme;
use crate::ui_icons::{draw_line_icon_canvas, LineIcon};
use crate::win_utils::scale;

pub fn build_tray_icon() -> Option<HICON> {
    let bmp = Bitmap::new_argb(32, 32)?;
    draw_on_bitmap(&bmp, true, |c| {
        c.fill_ellipse_solid(RectI::new(1, 1, 30, 30), Color::rgb(18, 14, 30));
        c.stroke_ellipse_solid(RectI::new(3, 3, 26, 26), Color::rgb(245, 169, 66), 2.5);
        let pts = [
            PointF::new(13.0, 10.0),
            PointF::new(23.0, 16.0),
            PointF::new(13.0, 22.0),
        ];
        c.fill_polygon(&pts, Color::rgb(245, 169, 66));
    });
    bmp.to_hicon()
}

pub fn extract_accent_color(bmp: &Bitmap) -> Color {
    let mut r_sum: i64 = 0;
    let mut g_sum: i64 = 0;
    let mut b_sum: i64 = 0;
    let mut count: i64 = 0;
    let step = (bmp.width() / 12).max(1);
    let mut y = 0;
    while y < bmp.height() {
        let mut x = 0;
        while x < bmp.width() {
            let c = bmp.get_pixel(x, y);
            let max = c.r().max(c.g()).max(c.b()) as i64;
            let min = c.r().min(c.g()).min(c.b()) as i64;
            if max >= 45 {
                let weight = 1 + (max - min) / 28;
                r_sum += (c.r() as i64) * weight;
                g_sum += (c.g() as i64) * weight;
                b_sum += (c.b() as i64) * weight;
                count += weight;
            }
            x += step;
        }
        y += step;
    }
    if count == 0 {
        return Color::rgb(245, 169, 66);
    }
    let r = (r_sum / count).clamp(90, 255) as u8;
    let g = (g_sum / count).clamp(70, 255) as u8;
    let b = (b_sum / count).clamp(90, 255) as u8;
    Color::rgb(r, g, b)
}

impl WidgetApp {
    pub(super) fn draw_lyrics_strip(&self, c: &mut dyn Canvas, strip: RectI) {
        let st = &self.vm.state;
        c.draw_line(
            (strip.x + self.s(14.0)) as f32,
            strip.y as f32,
            (strip.right() - self.s(14.0)) as f32,
            strip.y as f32,
            Color::argb(46, 255, 255, 255),
            1.0,
            false,
        );
        let lang = st.suite_cfg.lang();
        let st_cur = TextStyle::single_line("Segoe UI Semibold", 8.2, TextAlign::Center);
        let st_next = TextStyle::single_line("Segoe UI", 7.2, TextAlign::Center);
        let col_cur = Color::rgb(250, 252, 255);
        let col_dim = Color::argb(145, 200, 218, 240);

        if !st.snap.has_session {
            c.draw_text(
                tr(
                    lang,
                    "Запусти трек для синхронізації тексту",
                    "Play a track for live lyrics",
                ),
                &st_next,
                col_dim,
                RectF::from_rect(strip),
            );
            return;
        }
        if st.lyrics_loading {
            c.draw_text(
                tr(
                    lang,
                    "Пошук тексту (lrclib.net)...",
                    "Searching lyrics (lrclib.net)...",
                ),
                &st_next,
                col_dim,
                RectF::from_rect(strip),
            );
            return;
        }
        let Some(ref lt) = st.lyrics_track else {
            c.draw_text(
                tr(
                    lang,
                    "Текст для цього треку не знайдено",
                    "No lyrics found for this track",
                ),
                &st_next,
                col_dim,
                RectF::from_rect(strip),
            );
            return;
        };
        if lt.lines.is_empty() {
            return;
        }

        let pos = st.snap.live_position_sec() + 0.25;
        let idx = if lt.is_synced {
            let mut cur_i = 0usize;
            for (i, line) in lt.lines.iter().enumerate() {
                if line.time_sec <= pos {
                    cur_i = i;
                } else {
                    break;
                }
            }
            cur_i
        } else if st.snap.duration_sec > 1.0 {
            let frac = (pos / st.snap.duration_sec).clamp(0.0, 0.999);
            ((frac * lt.lines.len() as f64) as usize).min(lt.lines.len() - 1)
        } else {
            0
        };

        let cur_text = &lt.lines[idx].text;
        let next_text = lt.lines.get(idx + 1).map(|l| l.text.as_str()).unwrap_or("");

        let pad_x = self.s(12.0);
        c.draw_text(
            cur_text,
            &st_cur,
            col_cur,
            RectF::new(
                (strip.x + pad_x) as f32,
                (strip.y + self.s(5.0)) as f32,
                (strip.width - pad_x * 2) as f32,
                self.s(19.0) as f32,
            ),
        );
        if !next_text.is_empty() {
            c.draw_text(
                next_text,
                &st_next,
                col_dim,
                RectF::new(
                    (strip.x + pad_x) as f32,
                    (strip.y + self.s(24.0)) as f32,
                    (strip.width - pad_x * 2) as f32,
                    self.s(16.0) as f32,
                ),
            );
        }
    }

    pub(super) fn render_widget(&mut self) {
        if self.hwnd.0.is_null() || !self.vm.is_visible() {
            return;
        }
        let (w, h, shadow_pad, card_w, card_h, left, top, dpi) = {
            let st = &self.vm.state;
            (
                st.width,
                st.height,
                st.shadow_pad,
                st.card_w,
                st.card_h,
                st.left,
                st.top,
                st.dpi,
            )
        };
        let need_new = match &self.surface {
            Some(s) => s.width() != w || s.height() != h,
            None => true,
        };
        if need_new {
            self.surface = LayeredSurface::new(w, h);
        }

        let card = RectI::new(shadow_pad, shadow_pad, card_w, card_h);
        let compact_mode = self.vm.state.cfg.compact_mode;
        let rad = if compact_mode {
            self.s(22.0)
        } else {
            self.s(24.0)
        };
        let blur_on = self.vm.state.suite_cfg.acrylic_blur_enabled;
        let blur_op = self.vm.state.suite_cfg.acrylic_blur_opacity;
        let blur_x = if blur_on { left + shadow_pad } else { 0 };
        let blur_y = if blur_on { top + shadow_pad } else { 0 };

        let shell_key = WidgetShellKey {
            width: w,
            height: h,
            card_alpha: self.vm.state.cfg.card_alpha.clamp(30, 230),
            compact_mode,
            lyrics_open: self.vm.state.lyrics_open,
            blur_enabled: blur_on,
            blur_opacity: blur_op,
            blur_x,
            blur_y,
            backdrop_rev: self.backdrop_rev,
            is_liquid_glass: self.vm.state.theme.is_liquid_glass,
            bg_top: self.vm.state.theme.bg_top.0,
            bg_bot: self.vm.state.theme.bg_bot.0,
            rim_top: self.vm.state.theme.rim_top.0,
            rim_mid: self.vm.state.theme.rim_mid.0,
            rim_bot: self.vm.state.theme.rim_bot.0,
            cover_accent: self.vm.state.cover_accent.0,
        };

        let base_a = self.vm.state.cfg.card_alpha.clamp(30, 230);
        let th_snap = self.vm.state.theme.clone();
        let acc = self.vm.state.cover_accent;
        let backdrop_ref = &mut self.backdrop;

        let shell_surf = self.shell_cache.get_or_rebuild_canvas(shell_key, w, h, |c| {
            for i in (1..=4).rev() {
                let sp = scale(i as f32 * 2.5, dpi);
                let sr = RectI::new(
                    card.x - sp / 2,
                    card.y + scale(i as f32 * 1.4, dpi),
                    card.width + sp,
                    card.height + sp / 2,
                );
                c.fill_round_rect_solid(sr, rad + sp / 2, Color::argb(14, 4, 8, 16));
            }

            let density = ((base_a - 30) as f32 / 200.0).clamp(0.0, 1.0);

            c.push_clip_round_rect(RectF::from_rect(card), rad as f32);

            let mut drew_blur = false;
            if blur_on {
                let screen_card = RectI::new(blur_x, blur_y, card.width, card.height);
                let blur_factor = 0.45 + 0.55 * (blur_op as f32 / 220.0);
                let frost_alpha = (0.06 + density * 0.54) * blur_factor;
                drew_blur = backdrop_ref.draw_aligned_alpha_canvas(
                    c,
                    card,
                    screen_card,
                    blur_op,
                    frost_alpha,
                );
            }

            let top_max = if th_snap.is_liquid_glass { 132.0 } else { 164.0 };
            let bot_max = if th_snap.is_liquid_glass { 150.0 } else { 182.0 };
            let blur_scale = if drew_blur { 0.72 } else { 1.0 };
            let scrim_top_a = ((22.0 + density * top_max) * blur_scale)
                .round()
                .clamp(16.0, 210.0) as u8;
            let scrim_bot_a = ((30.0 + density * bot_max) * blur_scale)
                .round()
                .clamp(22.0, 224.0) as u8;

            let sheen_top_a = (16.0 + density * 54.0).round().clamp(14.0, 74.0) as i32;
            let sheen_bot_a = (6.0 + density * 22.0).round().clamp(5.0, 32.0) as i32;

            c.fill_linear_rect_i(
                card,
                PointF::new(card.x as f32, card.y as f32),
                PointF::new(card.right() as f32, card.bottom() as f32),
                Color::argb(
                    scrim_top_a,
                    th_snap.bg_top.r(),
                    th_snap.bg_top.g(),
                    th_snap.bg_top.b(),
                ),
                Color::argb(
                    scrim_bot_a,
                    th_snap.bg_bot.r(),
                    th_snap.bg_bot.g(),
                    th_snap.bg_bot.b(),
                ),
            );

            let glow_a = (12.0 + density * 44.0).round().clamp(10.0, 60.0) as u8;
            c.fill_radial_ellipse(
                RectF::new(
                    (card.x - scale(35.0, dpi)) as f32,
                    (card.y - scale(35.0, dpi)) as f32,
                    scale(210.0, dpi) as f32,
                    (card.height + scale(70.0, dpi)) as f32,
                ),
                Color::argb(glow_a, acc.r(), acc.g(), acc.b()),
                Color::argb(0, acc.r(), acc.g(), acc.b()),
            );

            let liquid_stops = [
                (0.0, Color::argb(sheen_top_a as u8, 255, 255, 255)),
                (
                    0.28,
                    Color::argb((sheen_top_a / 4).max(10) as u8, 245, 252, 255),
                ),
                (
                    0.72,
                    Color::argb((sheen_bot_a / 3).max(6) as u8, 235, 245, 255),
                ),
                (1.0, Color::argb(sheen_bot_a as u8, 225, 242, 255)),
            ];
            c.fill_rect(
                RectF::from_rect(card),
                &Brush::Linear {
                    p0: PointF::new(card.x as f32, card.y as f32),
                    p1: PointF::new(card.x as f32, card.bottom() as f32),
                    stops: &liquid_stops,
                },
            );

            let gloss_arc = RectI::new(
                card.x + scale(10.0, dpi),
                card.y + scale(1.0, dpi),
                card.width - scale(20.0, dpi),
                scale(22.0, dpi),
            );
            c.fill_linear_round_rect_i(
                gloss_arc,
                scale(11.0, dpi),
                PointF::new(gloss_arc.x as f32, gloss_arc.y as f32),
                PointF::new(gloss_arc.x as f32, gloss_arc.bottom() as f32),
                Color::argb(62, 255, 255, 255),
                Color::argb(0, 255, 255, 255),
            );

            c.pop_clip();

            let inner_card = RectI::new(card.x + 1, card.y + 1, card.width - 2, card.height - 2);
            c.stroke_linear_round_rect_i(
                inner_card,
                (rad - 1).max(4),
                PointF::new(inner_card.x as f32, inner_card.bottom() as f32),
                PointF::new(inner_card.right() as f32, inner_card.y as f32),
                SuiteTheme::with_alpha(th_snap.rim_mid, 72),
                SuiteTheme::with_alpha(th_snap.rim_top, 110),
                scale(1.0, dpi) as f32,
            );

            let rim_stops = [
                (0.0, th_snap.rim_top),
                (0.35, th_snap.rim_mid),
                (0.65, th_snap.rim_mid),
                (1.0, th_snap.rim_bot),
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

        draw_on_surface(&surf, false, |c| {
            c.push_clip_round_rect(RectF::from_rect(card), rad as f32);

            let base_h = if compact_mode {
                self.s(64.0)
            } else {
                self.s(116.0)
            };
            let main_card = RectI::new(card.x, card.y, card.width, base_h);
            if compact_mode {
                self.draw_compact_content(c, main_card);
            } else {
                self.draw_full_content(c, main_card);
            }
            if self.vm.state.lyrics_open {
                let strip = RectI::new(card.x, card.y + base_h, card.width, card.height - base_h);
                self.draw_lyrics_strip(c, strip);
            }

            if let Some(vp) = self.vm.state.vol_osd_pct {
                let osd_w = self.s(76.0);
                let osd_h = self.s(24.0);
                let osd_r = RectI::new(
                    card.right() - osd_w - self.s(12.0),
                    card.y + self.s(8.0),
                    osd_w,
                    osd_h,
                );
                c.fill_round_rect_solid(
                    osd_r,
                    osd_h / 2,
                    SuiteTheme::with_alpha(self.vm.state.theme.bg_top, 232),
                );
                c.stroke_round_rect_solid(
                    osd_r,
                    osd_h / 2,
                    SuiteTheme::with_alpha(self.vm.state.theme.accent1, 185),
                    1.1,
                );
                let ico_sz = self.s(14.0);
                let ico_r = RectI::new(
                    osd_r.x + self.s(8.0),
                    osd_r.y + (osd_r.height - ico_sz) / 2,
                    ico_sz,
                    ico_sz,
                );
                draw_line_icon_canvas(
                    c,
                    if vp <= 0 {
                        LineIcon::VolumeMuted
                    } else {
                        LineIcon::Volume
                    },
                    ico_r,
                    Color::WHITE,
                    self.vm.state.dpi,
                );
                let st_v = TextStyle::new("Consolas", 8.2, TextAlign::Near, TextAlign::Center, true, false);
                c.draw_text(
                    &format!("{}%", vp),
                    &st_v,
                    Color::WHITE,
                    RectF::new(
                        (ico_r.right() + self.s(6.0)) as f32,
                        osd_r.y as f32,
                        (osd_r.right() - ico_r.right() - self.s(8.0)) as f32,
                        osd_r.height as f32,
                    ),
                );
            }

            c.pop_clip();
        });

        let alpha = (self.vm.state.win_alpha * 255.0).round().clamp(1.0, 255.0) as u8;
        surf.present(self.hwnd, left, top, alpha);
        self.surface = Some(surf);
    }

    fn draw_full_content(&mut self, c: &mut dyn Canvas, card: RectI) {
        let art_sz = self.s(76.0);
        let art_r = RectI::new(card.x + self.s(16.0), card.y + self.s(16.0), art_sz, art_sz);
        self.draw_album_art(c, art_r, self.s(12.0));

        self.hits.btn_lyrics = RectI::new(
            card.right() - self.s(54.0),
            card.y + self.s(10.0),
            self.s(20.0),
            self.s(20.0),
        );
        let hover_btn = self.vm.state.hover_btn;
        let lyrics_open = self.vm.state.lyrics_open;
        if lyrics_open || hover_btn == 7 {
            c.fill_ellipse_solid(
                self.hits.btn_lyrics,
                if lyrics_open {
                    Color::argb(72, 255, 255, 255)
                } else {
                    Color::argb(36, 255, 255, 255)
                },
            );
        }
        let st_lyr = TextStyle::centered("Segoe UI Symbol", 9.0);
        c.draw_text(
            "♪",
            &st_lyr,
            if lyrics_open || hover_btn == 7 {
                Color::WHITE
            } else {
                Color::argb(135, 210, 222, 245)
            },
            RectF::from_rect(self.hits.btn_lyrics),
        );

        self.hits.btn_hide = RectI::new(
            card.right() - self.s(30.0),
            card.y + self.s(10.0),
            self.s(20.0),
            self.s(20.0),
        );
        if hover_btn == 4 {
            c.fill_ellipse_solid(self.hits.btn_hide, Color::argb(36, 255, 255, 255));
        }
        c.draw_line(
            (self.hits.btn_hide.x + self.s(5.0)) as f32,
            (self.hits.btn_hide.y + self.s(10.0)) as f32,
            (self.hits.btn_hide.right() - self.s(5.0)) as f32,
            (self.hits.btn_hide.y + self.s(10.0)) as f32,
            if hover_btn == 4 {
                Color::rgb(245, 240, 255)
            } else {
                Color::argb(115, 195, 185, 225)
            },
            (1.6 * self.vm.state.dpi).max(1.0),
            true,
        );

        let info_x = art_r.right() + self.s(14.0);
        let info_w = card.right() - info_x - self.s(16.0);

        let st_badge = TextStyle::single_line("Segoe UI Semibold", 7.2, TextAlign::Near);
        let st_title = TextStyle::new("Segoe UI Semibold", 10.2, TextAlign::Near, TextAlign::Center, true, false);
        let st_artist = TextStyle::single_line("Segoe UI", 8.6, TextAlign::Near);

        let eq_x = info_x;
        let eq_base_y = card.y + self.s(27.0);
        for b in 0..3 {
            let h_frac = if self.vm.state.snap.is_playing {
                0.35 + 0.65 * (self.vm.state.eq_phase + (b as f32) * 1.15).sin().abs()
            } else {
                0.28
            };
            let bh = ((self.s(10.0) as f32 * h_frac).round() as i32).max(self.s(3.0));
            let col = if self.vm.state.snap.is_playing {
                self.vm.state.theme.accent2
            } else {
                SuiteTheme::with_alpha(self.vm.state.theme.accent1, 155)
            };
            c.fill_rect(
                RectF::new(
                    (eq_x + b * self.s(4.0)) as f32,
                    (eq_base_y - bh) as f32,
                    (2.4 * self.vm.state.dpi).max(1.5),
                    bh as f32,
                ),
                &Brush::Solid(col),
            );
        }

        let src_label = if self.vm.state.snap.session_count > 1 {
            format!("{} ⇄", self.vm.state.snap.source_app)
        } else {
            self.vm.state.snap.source_app.clone()
        };
        let badge_r = RectI::new(
            eq_x + self.s(14.0),
            card.y + self.s(13.0),
            info_w - self.s(40.0),
            self.s(17.0),
        );
        self.hits.source_badge_rect = if self.vm.state.snap.session_count > 1 {
            badge_r
        } else {
            RectI::empty()
        };
        if hover_btn == 5 && self.vm.state.snap.session_count > 1 {
            c.fill_round_rect_solid(badge_r, self.s(6.0), Color::argb(38, 255, 255, 255));
        }
        c.draw_text(
            &src_label,
            &st_badge,
            if hover_btn == 5 {
                Color::WHITE
            } else {
                Color::argb(215, 232, 245, 255)
            },
            RectF::new(
                (eq_x + self.s(16.0)) as f32,
                (card.y + self.s(14.0)) as f32,
                (info_w - self.s(42.0)) as f32,
                self.s(16.0) as f32,
            ),
        );

        let title_clip = RectF::new(
            info_x as f32,
            (card.y + self.s(31.0)) as f32,
            info_w as f32,
            self.s(22.0) as f32,
        );
        let lang = self.vm.state.suite_cfg.lang();
        let title_str = if self.vm.state.snap.has_session {
            self.vm.state.snap.title.clone()
        } else {
            tr(lang, "Немає активного треку", "No active track").to_string()
        };
        let artist_str = if self.vm.state.snap.has_session {
            self.vm.state.snap.artist.clone()
        } else {
            tr(
                lang,
                "Запусти Spotify або музику в браузері",
                "Play Spotify or music in your browser",
            )
            .to_string()
        };
        self.draw_marquee_text(c, &title_str, &st_title, Color::WHITE, title_clip);

        let artist_r = RectF::new(
            info_x as f32,
            (card.y + self.s(51.0)) as f32,
            info_w as f32,
            self.s(18.0) as f32,
        );
        c.draw_text(
            &artist_str,
            &st_artist,
            Color::argb(115, 5, 10, 18),
            RectF::new(artist_r.x, artist_r.y + 1.2, artist_r.width, artist_r.height),
        );
        c.draw_text(
            &artist_str,
            &st_artist,
            Color::argb(220, 234, 244, 255),
            artist_r,
        );

        let ctrl_y = card.y + self.s(73.0);
        let btn_sz = self.s(26.0);
        let play_sz = self.s(30.0);
        self.hits.btn_prev = RectI::new(info_x, ctrl_y + self.s(2.0), btn_sz, btn_sz);
        self.hits.btn_play =
            RectI::new(self.hits.btn_prev.right() + self.s(8.0), ctrl_y, play_sz, play_sz);
        self.hits.btn_next = RectI::new(
            self.hits.btn_play.right() + self.s(8.0),
            ctrl_y + self.s(2.0),
            btn_sz,
            btn_sz,
        );

        self.draw_control_buttons(c);

        if self.vm.state.snap.duration_sec > 1.0 {
            let live_pos = if let Some(sf) = self.vm.state.seek_preview_frac {
                sf * self.vm.state.snap.duration_sec
            } else {
                self.vm.state.snap.live_position_sec()
            };
            let time_txt = format!(
                "{} / {}",
                format_time(live_pos),
                format_time(self.vm.state.snap.duration_sec)
            );
            let st_time = TextStyle::new("Segoe UI", 7.5, TextAlign::Far, TextAlign::Center, true, false);
            c.draw_text(
                &time_txt,
                &st_time,
                Color::argb(142, 168, 160, 196),
                RectF::new(
                    (self.hits.btn_next.right() + self.s(4.0)) as f32,
                    ctrl_y as f32,
                    (card.right() - self.hits.btn_next.right() - self.s(20.0)) as f32,
                    play_sz as f32,
                ),
            );
        }

        let bar_h = self.s(3.5).max(2);
        let bar_r = RectI::new(
            card.x + self.s(16.0),
            card.bottom() - self.s(10.0),
            card.width - self.s(32.0),
            bar_h,
        );
        self.hits.progress_bar_rect = bar_r;
        self.draw_progress_bar(c, bar_r);
    }

    fn draw_compact_content(&mut self, c: &mut dyn Canvas, card: RectI) {
        self.hits.source_badge_rect = RectI::empty();
        let art_sz = self.s(42.0);
        let art_r = RectI::new(
            card.x + self.s(11.0),
            card.y + (card.height - art_sz) / 2,
            art_sz,
            art_sz,
        );
        self.draw_album_art(c, art_r, self.s(9.0));

        let btn_sz = self.s(24.0);
        let play_sz = self.s(28.0);
        let right_x = card.right() - self.s(12.0);
        self.hits.btn_hide = RectI::empty();
        self.hits.btn_next = RectI::new(
            right_x - btn_sz,
            card.y + (card.height - btn_sz) / 2,
            btn_sz,
            btn_sz,
        );
        self.hits.btn_play = RectI::new(
            self.hits.btn_next.left() - self.s(5.0) - play_sz,
            card.y + (card.height - play_sz) / 2,
            play_sz,
            play_sz,
        );
        self.hits.btn_prev = RectI::new(
            self.hits.btn_play.left() - self.s(5.0) - btn_sz,
            card.y + (card.height - btn_sz) / 2,
            btn_sz,
            btn_sz,
        );
        self.hits.btn_lyrics = RectI::new(
            self.hits.btn_prev.left() - self.s(4.0) - self.s(20.0),
            card.y + (card.height - self.s(20.0)) / 2,
            self.s(20.0),
            self.s(20.0),
        );
        let hover_btn = self.vm.state.hover_btn;
        let lyrics_open = self.vm.state.lyrics_open;
        if lyrics_open || hover_btn == 7 {
            c.fill_ellipse_solid(
                self.hits.btn_lyrics,
                if lyrics_open {
                    Color::argb(72, 255, 255, 255)
                } else {
                    Color::argb(36, 255, 255, 255)
                },
            );
        }
        let st_lyr = TextStyle::centered("Segoe UI Symbol", 8.8);
        c.draw_text(
            "♪",
            &st_lyr,
            if lyrics_open || hover_btn == 7 {
                Color::WHITE
            } else {
                Color::argb(135, 210, 222, 245)
            },
            RectF::from_rect(self.hits.btn_lyrics),
        );

        self.draw_control_buttons(c);

        let text_x = art_r.right() + self.s(10.0);
        let text_w = self.hits.btn_lyrics.left() - text_x - self.s(6.0);
        let st_title = TextStyle::new("Segoe UI Semibold", 9.0, TextAlign::Near, TextAlign::Center, true, false);
        let st_artist = TextStyle::single_line("Segoe UI", 7.8, TextAlign::Near);

        let lang = self.vm.state.suite_cfg.lang();
        let title_str = if self.vm.state.snap.has_session {
            self.vm.state.snap.title.clone()
        } else {
            tr(lang, "Немає активного треку", "No active track").to_string()
        };
        let artist_str = if self.vm.state.snap.has_session {
            self.vm.state.snap.artist.clone()
        } else {
            tr(
                lang,
                "Запусти Spotify або музику в браузері",
                "Play Spotify or music in your browser",
            )
            .to_string()
        };
        self.draw_marquee_text(
            c,
            &title_str,
            &st_title,
            Color::rgb(246, 244, 252),
            RectF::new(
                text_x as f32,
                (card.y + self.s(12.0)) as f32,
                text_w as f32,
                self.s(20.0) as f32,
            ),
        );
        c.draw_text(
            &artist_str,
            &st_artist,
            Color::rgb(176, 168, 206),
            RectF::new(
                text_x as f32,
                (card.y + self.s(32.0)) as f32,
                text_w as f32,
                self.s(16.0) as f32,
            ),
        );

        let bar_h = self.s(2.5).max(2);
        let bar_r = RectI::new(
            card.x + self.s(12.0),
            card.bottom() - self.s(5.0),
            card.width - self.s(24.0),
            bar_h,
        );
        self.hits.progress_bar_rect = bar_r;
        self.draw_progress_bar(c, bar_r);
    }

    fn draw_album_art(&self, c: &mut dyn Canvas, art_r: RectI, rad: i32) {
        c.push_clip_round_rect(RectF::from_rect(art_r), rad as f32);
        if self.vm.state.cover_fade < 1.0 {
            if let Some(ref prev) = self.prev_cover_bmp {
                c.draw_bitmap(prev, RectF::from_rect(art_r), None, 1.0);
            }
            if let Some(ref bmp) = self.cover_bmp {
                c.draw_bitmap(bmp, RectF::from_rect(art_r), None, self.vm.state.cover_fade);
            }
        } else if let Some(ref bmp) = self.cover_bmp {
            c.draw_bitmap(bmp, RectF::from_rect(art_r), None, 1.0);
        } else {
            c.fill_linear_rect_i(
                art_r,
                PointF::new(art_r.x as f32, art_r.y as f32),
                PointF::new(art_r.right() as f32, art_r.bottom() as f32),
                Color::argb(85, 255, 255, 255),
                Color::argb(28, 195, 225, 255),
            );
            let st_sym = TextStyle::centered(
                "Segoe UI Symbol",
                if self.vm.state.cfg.compact_mode {
                    14.0
                } else {
                    22.0
                },
            );
            c.draw_text("♫", &st_sym, Color::argb(230, 255, 255, 255), RectF::from_rect(art_r));
        }
        c.pop_clip();

        c.stroke_linear_round_rect_i(
            art_r,
            rad,
            PointF::new(art_r.x as f32, art_r.y as f32),
            PointF::new(art_r.right() as f32, art_r.bottom() as f32),
            Color::argb(190, 255, 255, 255),
            Color::argb(75, 220, 240, 255),
            (1.1 * self.vm.state.dpi).max(1.0),
        );
    }

    fn draw_control_buttons(&self, c: &mut dyn Canvas) {
        let h_prev = self.vm.state.btn_hover_t[1];
        let h_play = self.vm.state.btn_hover_t[2];
        let h_next = self.vm.state.btn_hover_t[3];
        let dpi = self.vm.state.dpi;
        if h_prev > 0.01 {
            c.fill_ellipse_solid(
                self.hits.btn_prev,
                Color::argb((54.0 * h_prev).round() as u8, 255, 255, 255),
            );
            c.stroke_ellipse_solid(
                self.hits.btn_prev,
                Color::argb((148.0 * h_prev).round() as u8, 255, 255, 255),
                1.0,
            );
        }
        self.draw_skip_icon(
            c,
            self.hits.btn_prev,
            false,
            Color::rgb(
                (232.0 + 23.0 * h_prev).round() as u8,
                (242.0 + 13.0 * h_prev).round() as u8,
                255,
            ),
        );

        let orb_stops = [
            (0.0, Color::argb((92.0 + 38.0 * h_play).round() as u8, 255, 255, 255)),
            (
                1.0,
                Color::argb(
                    (36.0 + 24.0 * h_play).round() as u8,
                    (200.0 + 20.0 * h_play).round() as u8,
                    (228.0 + 14.0 * h_play).round() as u8,
                    255,
                ),
            ),
        ];
        c.fill_ellipse(
            RectF::from_rect(self.hits.btn_play),
            &Brush::Linear {
                p0: PointF::new(self.hits.btn_play.x as f32, self.hits.btn_play.y as f32),
                p1: PointF::new(self.hits.btn_play.x as f32, self.hits.btn_play.bottom() as f32),
                stops: &orb_stops,
            },
        );

        let dome = RectI::new(
            self.hits.btn_play.x + self.s(4.0),
            self.hits.btn_play.y + self.s(2.0),
            self.hits.btn_play.width - self.s(8.0),
            (self.hits.btn_play.height / 2 - self.s(2.0)).max(2),
        );
        let dome_stops = [
            (0.0, Color::argb(115, 255, 255, 255)),
            (1.0, Color::argb(0, 255, 255, 255)),
        ];
        c.fill_ellipse(
            RectF::from_rect(dome),
            &Brush::Linear {
                p0: PointF::new(dome.x as f32, dome.y as f32),
                p1: PointF::new(dome.x as f32, dome.bottom() as f32),
                stops: &dome_stops,
            },
        );

        let rim_stops = [
            (0.0, Color::argb(225, 255, 255, 255)),
            (1.0, Color::argb(100, 220, 240, 255)),
        ];
        c.stroke_ellipse(
            RectF::from_rect(self.hits.btn_play),
            &Brush::Linear {
                p0: PointF::new(self.hits.btn_play.x as f32, self.hits.btn_play.y as f32),
                p1: PointF::new(
                    self.hits.btn_play.right() as f32,
                    self.hits.btn_play.bottom() as f32,
                ),
                stops: &rim_stops,
            },
            (1.2 * dpi).max(1.0),
        );

        if self.vm.state.snap.is_playing {
            let bw = self.s(3.2).max(2);
            let bh = self.s(10.5).max(4);
            let cy = self.hits.btn_play.y + (self.hits.btn_play.height - bh) / 2;
            let cx = self.hits.btn_play.x + self.hits.btn_play.width / 2;
            let gap = self.s(1.6).max(1);
            c.fill_rect_solid(RectI::new(cx - bw - gap, cy, bw, bh), Color::WHITE);
            c.fill_rect_solid(RectI::new(cx + gap, cy, bw, bh), Color::WHITE);
        } else {
            let cx = (self.hits.btn_play.x + self.hits.btn_play.width / 2) as f32;
            let cy = (self.hits.btn_play.y + self.hits.btn_play.height / 2) as f32;
            let tri = [
                PointF::new(cx - 3.0 * dpi, cy - 5.4 * dpi),
                PointF::new(cx + 5.6 * dpi, cy),
                PointF::new(cx - 3.0 * dpi, cy + 5.4 * dpi),
            ];
            c.fill_polygon(&tri, Color::WHITE);
        }

        if h_next > 0.01 {
            c.fill_ellipse_solid(
                self.hits.btn_next,
                Color::argb((54.0 * h_next).round() as u8, 255, 255, 255),
            );
            c.stroke_ellipse_solid(
                self.hits.btn_next,
                Color::argb((148.0 * h_next).round() as u8, 255, 255, 255),
                1.0,
            );
        }
        self.draw_skip_icon(
            c,
            self.hits.btn_next,
            true,
            Color::rgb(
                (232.0 + 23.0 * h_next).round() as u8,
                (242.0 + 13.0 * h_next).round() as u8,
                255,
            ),
        );
    }

    fn draw_skip_icon(&self, c: &mut dyn Canvas, r: RectI, is_next: bool, col: Color) {
        let cx = (r.x + r.width / 2) as f32;
        let cy = (r.y + r.height / 2) as f32;
        let d = self.vm.state.dpi;
        if is_next {
            let tri = [
                PointF::new(cx - 5.0 * d, cy - 4.5 * d),
                PointF::new(cx + 2.5 * d, cy),
                PointF::new(cx - 5.0 * d, cy + 4.5 * d),
            ];
            c.fill_polygon(&tri, col);
            c.fill_rect(
                RectF::new(cx + 3.0 * d, cy - 4.5 * d, 2.0 * d, 9.0 * d),
                &Brush::Solid(col),
            );
        } else {
            let tri = [
                PointF::new(cx + 5.0 * d, cy - 4.5 * d),
                PointF::new(cx - 2.5 * d, cy),
                PointF::new(cx + 5.0 * d, cy + 4.5 * d),
            ];
            c.fill_polygon(&tri, col);
            c.fill_rect(
                RectF::new(cx - 5.0 * d, cy - 4.5 * d, 2.0 * d, 9.0 * d),
                &Brush::Solid(col),
            );
        }
    }

    fn draw_marquee_text(
        &self,
        c: &mut dyn Canvas,
        text: &str,
        style: &TextStyle<'_>,
        color: Color,
        bounds: RectF,
    ) {
        if text.is_empty() {
            return;
        }
        let shadow_col = Color::argb(125, 5, 10, 18);
        let (tw, _) = c.measure_text(text, style, 2000.0);
        if tw <= bounds.width {
            c.draw_text(
                text,
                style,
                shadow_col,
                RectF::new(bounds.x, bounds.y + 1.3, bounds.width, bounds.height),
            );
            c.draw_text(text, style, color, bounds);
            return;
        }

        c.push_clip_rect(bounds);
        let gap = self.s(36.0) as f32;
        let cycle = (tw + gap).max(1.0);
        let off = (self.vm.state.marquee_offset % (cycle as f64)) as f32;
        c.draw_text(
            text,
            style,
            shadow_col,
            RectF::new(bounds.x - off, bounds.y + 1.3, tw + 20.0, bounds.height),
        );
        c.draw_text(
            text,
            style,
            color,
            RectF::new(bounds.x - off, bounds.y, tw + 20.0, bounds.height),
        );
        c.draw_text(
            text,
            style,
            shadow_col,
            RectF::new(bounds.x - off + cycle, bounds.y + 1.3, tw + 20.0, bounds.height),
        );
        c.draw_text(
            text,
            style,
            color,
            RectF::new(bounds.x - off + cycle, bounds.y, tw + 20.0, bounds.height),
        );
        c.pop_clip();
    }

    fn draw_progress_bar(&self, c: &mut dyn Canvas, bar: RectI) {
        let st = &self.vm.state;
        let rad = (bar.height / 2).max(1);
        c.fill_round_rect_solid(bar, rad, Color::argb(48, 255, 255, 255));
        let frac = if let Some(sf) = st.seek_preview_frac {
            sf
        } else if st.snap.duration_sec > 1.0 {
            st.snap.live_position_sec() / st.snap.duration_sec
        } else {
            0.0
        };
        let clamped_frac = frac.clamp(0.0, 1.0);
        if clamped_frac > 0.005 {
            let fw = ((bar.width as f64 * clamped_frac).round() as i32).max(bar.height);
            let fr = RectI::new(bar.x, bar.y, fw, bar.height);
            c.fill_round_rect_solid(fr, rad, st.theme.accent1);
        }
        let knob_t = if st.seeking {
            1.0
        } else {
            st.btn_hover_t[6]
        };
        if knob_t > 0.02 && st.snap.duration_sec > 1.0 {
            let max_kd = self.s(8.0).max(6) as f32;
            let kd = (max_kd * (0.4 + 0.6 * knob_t)).round() as i32;
            let kx = bar.x + ((bar.width as f64 * clamped_frac).round() as i32) - kd / 2;
            let ky = bar.y + (bar.height - kd) / 2;
            c.fill_ellipse_solid(
                RectI::new(kx, ky, kd, kd),
                Color::argb((255.0 * knob_t).round() as u8, 255, 255, 255),
            );
        }
    }

    pub(super) fn render_menu(&mut self) {
        let dpi = self.vm.state.dpi;
        let lang = self.vm.state.suite_cfg.lang();
        let alpha = self.vm.state.cfg.card_alpha;
        let chk_compact = self.vm.state.cfg.compact_mode;
        let chk_top = self.vm.state.cfg.always_on_top;
        let chk_start = is_suite_autostart_enabled();
        let th_menu = self.vm.state.theme.clone();

        let Some(ref mut m) = self.menu else {
            return;
        };
        if m.hwnd.0.is_null() {
            return;
        }
        if m.bmp.is_none() {
            m.bmp = Bitmap::new(m.w, m.h);
        }
        let Some(ref bmp) = m.bmp else {
            return;
        };

        let s = |v: f32| scale(v, dpi);
        let card = RectI::new(m.pad, m.pad, m.menu_w, m.menu_h);
        let rad = s(12.0);
        let rows = m.rows.clone();
        let hover_row = m.hover_row;
        let mut slider_track_rect = m.slider_track_rect;

        draw_on_bitmap(bmp, true, |c| {
            for i in (1..=3).rev() {
                let sp = s(i as f32 * 2.0);
                let sr = RectI::new(
                    card.x - sp / 2,
                    card.y + s(i as f32),
                    card.width + sp,
                    card.height + sp / 2,
                );
                c.fill_round_rect_solid(sr, rad + sp / 2, Color::argb(26, 3, 2, 10));
            }

            c.fill_linear_round_rect_i(
                card,
                rad,
                PointF::new(card.x as f32, card.y as f32),
                PointF::new(card.right() as f32, card.bottom() as f32),
                SuiteTheme::with_alpha(th_menu.bg_top, 232),
                SuiteTheme::with_alpha(th_menu.bg_bot, 242),
            );
            c.fill_linear_round_rect_i(
                card,
                rad,
                PointF::new(card.x as f32, card.y as f32),
                PointF::new(card.x as f32, card.bottom() as f32),
                SuiteTheme::with_alpha(th_menu.sub_top, 46),
                Color::argb(0, th_menu.sub_bot.r(), th_menu.sub_bot.g(), th_menu.sub_bot.b()),
            );
            c.stroke_linear_round_rect_i(
                card,
                rad,
                PointF::new(card.x as f32, card.y as f32),
                PointF::new(card.right() as f32, card.bottom() as f32),
                SuiteTheme::with_alpha(th_menu.rim_top, 185),
                SuiteTheme::with_alpha(th_menu.rim_bot, 115),
                (1.15 * dpi).max(1.0),
            );

            let st_main = TextStyle::new("Segoe UI", 8.8, TextAlign::Near, TextAlign::Center, true, false);
            let st_bold = TextStyle::new("Segoe UI Semibold", 8.8, TextAlign::Near, TextAlign::Center, true, false);
            let st_small = TextStyle::centered("Segoe UI Semibold", 7.8);
            let st_glyph = TextStyle::centered("Segoe UI Symbol", 9.0);

            for (i, r) in rows.iter().enumerate() {
                let hov = (i as i32) == hover_row;

                match r.kind {
                    "sep" => {
                        let ly = (r.bounds.y + r.bounds.height / 2) as f32;
                        c.draw_line(
                            (r.bounds.x + s(6.0)) as f32,
                            ly,
                            (r.bounds.right() - s(6.0)) as f32,
                            ly,
                            Color::argb(30, 210, 195, 255),
                            1.0,
                            false,
                        );
                    }
                    "slider" => {
                        let pct =
                            ((((alpha - 30) as f64 / 200.0) * 100.0).round() as i32).clamp(0, 100);
                        c.draw_text(
                            tr(lang, "Щільність скла", "Glass density"),
                            &st_bold,
                            Color::rgb(242, 246, 255),
                            RectF::new(
                                (r.bounds.x + s(8.0)) as f32,
                                (r.bounds.y + s(3.0)) as f32,
                                (r.bounds.width - s(58.0)) as f32,
                                s(18.0) as f32,
                            ),
                        );
                        let br = RectI::new(
                            r.bounds.right() - s(46.0),
                            r.bounds.y + s(3.0),
                            s(38.0),
                            s(18.0),
                        );
                        c.fill_round_rect_solid(br, s(5.0), Color::argb(46, 255, 255, 255));
                        c.draw_text(
                            &format!("{}%", pct),
                            &st_small,
                            Color::rgb(245, 250, 255),
                            RectF::from_rect(br),
                        );

                        let ty = r.bounds.y + s(31.0);
                        let th = s(6.0);
                        slider_track_rect =
                            RectI::new(r.bounds.x + s(10.0), ty, r.bounds.width - s(20.0), th);
                        c.fill_round_rect_solid(
                            slider_track_rect,
                            th / 2,
                            Color::argb(48, 255, 255, 255),
                        );

                        let fw = ((slider_track_rect.width as f64 * (pct as f64 / 100.0)).round()
                            as i32)
                            .max(th);
                        let fr = RectI::new(slider_track_rect.x, ty, fw, th);
                        c.fill_linear_round_rect_i(
                            fr,
                            th / 2,
                            PointF::new(slider_track_rect.x as f32, ty as f32),
                            PointF::new(slider_track_rect.right() as f32, ty as f32),
                            th_menu.accent1,
                            th_menu.accent2,
                        );

                        let td = s(13.0);
                        let tx = slider_track_rect.x
                            + (((slider_track_rect.width - td) as f64 * (pct as f64 / 100.0))
                                .round() as i32);
                        let tr_r = RectI::new(tx, ty + (th - td) / 2, td, td);
                        c.fill_ellipse_solid(tr_r, Color::WHITE);
                        c.stroke_ellipse_solid(
                            tr_r,
                            Color::argb(160, 190, 225, 255),
                            (1.4 * dpi).max(1.0),
                        );
                    }
                    _ => {
                        if hov {
                            let hc = if r.is_danger {
                                Color::argb(46, 244, 63, 94)
                            } else {
                                Color::argb(30, 210, 195, 255)
                            };
                            c.fill_round_rect_solid(r.bounds, s(7.0), hc);
                        }
                        let mut tx = r.bounds.x + s(8.0);
                        if !r.glyph.is_empty() {
                            let gc = if r.is_danger {
                                Color::rgb(251, 113, 133)
                            } else {
                                Color::rgb(190, 170, 235)
                            };
                            c.draw_text(
                                r.glyph,
                                &st_glyph,
                                gc,
                                RectF::new(
                                    (r.bounds.x + s(6.0)) as f32,
                                    r.bounds.y as f32,
                                    s(20.0) as f32,
                                    r.bounds.height as f32,
                                ),
                            );
                            tx = r.bounds.x + s(29.0);
                        }
                        let tc = if r.is_danger {
                            Color::rgb(244, 128, 146)
                        } else {
                            Color::rgb(234, 230, 245)
                        };
                        let rp = if r.kind == "toggle" { s(44.0) } else { s(8.0) };
                        c.draw_text(
                            r.text,
                            &st_main,
                            tc,
                            RectF::new(
                                tx as f32,
                                r.bounds.y as f32,
                                (r.bounds.right() - tx - rp) as f32,
                                r.bounds.height as f32,
                            ),
                        );

                        if r.kind == "toggle" {
                            let on = match r.act {
                                Some(WidgetMenuAct::ToggleCompact) => chk_compact,
                                Some(WidgetMenuAct::ToggleAlwaysOnTop) => chk_top,
                                Some(WidgetMenuAct::ToggleStartup) => chk_start,
                                _ => false,
                            };
                            let sw_w = s(30.0);
                            let sw_h = s(16.0);
                            let sr = RectI::new(
                                r.bounds.right() - s(8.0) - sw_w,
                                r.bounds.y + (r.bounds.height - sw_h) / 2,
                                sw_w,
                                sw_h,
                            );
                            c.fill_round_rect_solid(
                                sr,
                                sw_h / 2,
                                if on {
                                    th_menu.accent1
                                } else {
                                    SuiteTheme::with_alpha(th_menu.sub_rim, 56)
                                },
                            );
                            let kd = sw_h - s(4.0);
                            let kx = if on {
                                sr.right() - kd - s(2.0)
                            } else {
                                sr.x + s(2.0)
                            };
                            c.fill_ellipse_solid(
                                RectI::new(kx, sr.y + s(2.0), kd, kd),
                                if on {
                                    Color::rgb(16, 12, 26)
                                } else {
                                    Color::rgb(220, 215, 235)
                                },
                            );
                        }
                    }
                }
            }
        });

        m.slider_track_rect = slider_track_rect;
        set_layered_bitmap(m.hwnd, bmp, m.x, m.y);
    }
}
