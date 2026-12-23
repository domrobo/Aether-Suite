//! Liquid Glass GDI+ View rendering for the Media Widget (`impl WidgetApp` visual layer).

use windows::Win32::UI::WindowsAndMessaging::HICON;

use crate::gdip::{
    set_layered_bitmap, Bitmap, Color, Font, Graphics, GraphicsPath, LayeredSurface,
    LinearGradientBrush, PathGradientBrush, Pen, PointF, PointI, RectF, RectI, SolidBrush,
    StringFormat, COMBINE_MODE_INTERSECT, COMBINE_MODE_REPLACE, STRING_ALIGN_CENTER,
    STRING_ALIGN_FAR, STRING_ALIGN_NEAR,
};
use crate::i18n::tr;
use crate::modules::widget::model::{WidgetMenuAct, WidgetShellKey};
use crate::modules::widget::viewmodel::format_time;
use crate::modules::widget::window::WidgetApp;
use crate::suite_ipc::is_suite_autostart_enabled;
use crate::theme::SuiteTheme;
use crate::ui_icons::{draw_line_icon, LineIcon};
use crate::win_utils::scale;

pub fn build_tray_icon() -> Option<HICON> {
    let bmp = Bitmap::new_argb(32, 32)?;
    let g = Graphics::from_bitmap(&bmp)?;
    g.clear_transparent_and_setup();
    let bg = SolidBrush::new(Color::rgb(18, 14, 30));
    g.fill_ellipse_i(&bg, RectI::new(1, 1, 30, 30));
    let ring = Pen::new(Color::rgb(245, 169, 66), 2.5);
    g.draw_ellipse_i(&ring, RectI::new(3, 3, 26, 26));
    let tri = SolidBrush::new(Color::rgb(245, 169, 66));
    let pts = [
        PointF::new(13.0, 10.0),
        PointF::new(23.0, 16.0),
        PointF::new(13.0, 22.0),
    ];
    g.fill_polygon(&tri, &pts);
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
    pub(super) fn draw_lyrics_strip(&self, g: &Graphics, strip: RectI) {
        let st = &self.vm.state;
        let sep = Pen::new(Color::argb(46, 255, 255, 255), 1.0);
        g.draw_line(
            &sep,
            (strip.x + self.s(14.0)) as f32,
            strip.y as f32,
            (strip.right() - self.s(14.0)) as f32,
            strip.y as f32,
        );
        let lang = st.suite_cfg.lang();
        let f_cur = Font::new("Segoe UI Semibold", 8.2);
        let f_next = Font::new("Segoe UI", 7.2);
        let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, true);
        let wb = SolidBrush::new(Color::rgb(250, 252, 255));
        let dim = SolidBrush::new(Color::argb(145, 200, 218, 240));

        if !st.snap.has_session {
            g.draw_string(
                tr(
                    lang,
                    "Запусти трек для синхронізації тексту",
                    "Play a track for live lyrics",
                ),
                &f_next,
                &dim,
                RectF::from_rect(strip),
                &sf_c,
            );
            return;
        }
        if st.lyrics_loading {
            g.draw_string(
                tr(
                    lang,
                    "Пошук тексту (lrclib.net)...",
                    "Searching lyrics (lrclib.net)...",
                ),
                &f_next,
                &dim,
                RectF::from_rect(strip),
                &sf_c,
            );
            return;
        }
        let Some(ref lt) = st.lyrics_track else {
            g.draw_string(
                tr(
                    lang,
                    "Текст для цього треку не знайдено",
                    "No lyrics found for this track",
                ),
                &f_next,
                &dim,
                RectF::from_rect(strip),
                &sf_c,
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
        g.draw_string(
            cur_text,
            &f_cur,
            &wb,
            RectF::new(
                (strip.x + pad_x) as f32,
                (strip.y + self.s(5.0)) as f32,
                (strip.width - pad_x * 2) as f32,
                self.s(19.0) as f32,
            ),
            &sf_c,
        );
        if !next_text.is_empty() {
            g.draw_string(
                next_text,
                &f_next,
                &dim,
                RectF::new(
                    (strip.x + pad_x) as f32,
                    (strip.y + self.s(24.0)) as f32,
                    (strip.width - pad_x * 2) as f32,
                    self.s(16.0) as f32,
                ),
                &sf_c,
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

        let shell_surf = self.shell_cache.get_or_rebuild(shell_key, w, h, |sg| {
            for i in (1..=4).rev() {
                let sp = scale(i as f32 * 2.5, dpi);
                let sr = RectI::new(
                    card.x - sp / 2,
                    card.y + scale(i as f32 * 1.4, dpi),
                    card.width + sp,
                    card.height + sp / 2,
                );
                if let Some(p) = GraphicsPath::round_rect(sr, rad + sp / 2) {
                    let sb = SolidBrush::new(Color::argb(14, 4, 8, 16));
                    sg.fill_path(&sb, &p);
                }
            }

            // Map CardAlpha (30..=230) smoothly from ultra-clear glass (0.0) to dense frosted glass (1.0)
            let density = ((base_a - 30) as f32 / 200.0).clamp(0.0, 1.0);

            if let Some(card_path) = GraphicsPath::round_rect(card, rad) {
                sg.set_clip_path(&card_path, COMBINE_MODE_REPLACE);

                let mut drew_blur = false;
                if blur_on {
                    let screen_card = RectI::new(blur_x, blur_y, card.width, card.height);
                    let blur_factor = 0.45 + 0.55 * (blur_op as f32 / 220.0);
                    let frost_alpha = (0.06 + density * 0.54) * blur_factor;
                    drew_blur = backdrop_ref.draw_aligned_alpha(
                        sg,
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

                let scrim = LinearGradientBrush::new_i(
                    PointI::new(card.x, card.y),
                    PointI::new(card.right(), card.bottom()),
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
                sg.fill_rect_i(&scrim, card);

                let glow_a = (12.0 + density * 44.0).round().clamp(10.0, 60.0) as u8;
                if let Some(gp) = GraphicsPath::ellipse(
                    card.x - scale(35.0, dpi),
                    card.y - scale(35.0, dpi),
                    scale(210.0, dpi),
                    card.height + scale(70.0, dpi),
                ) {
                    if let Some(pgb) = PathGradientBrush::from_path(
                        &gp,
                        Color::argb(glow_a, acc.r(), acc.g(), acc.b()),
                        Color::argb(0, acc.r(), acc.g(), acc.b()),
                    ) {
                        sg.fill_path(&pgb, &gp);
                    }
                }

                let liquid_grad = LinearGradientBrush::new_i(
                    PointI::new(card.x, card.y),
                    PointI::new(card.x, card.bottom()),
                    Color::argb(sheen_top_a as u8, 255, 255, 255),
                    Color::argb(sheen_bot_a as u8, 220, 240, 255),
                );
                liquid_grad.set_blend(
                    &[
                        Color::argb(sheen_top_a as u8, 255, 255, 255),
                        Color::argb((sheen_top_a / 4).max(10) as u8, 245, 252, 255),
                        Color::argb((sheen_bot_a / 3).max(6) as u8, 235, 245, 255),
                        Color::argb(sheen_bot_a as u8, 225, 242, 255),
                    ],
                    &[0.0, 0.28, 0.72, 1.0],
                );
                sg.fill_rect_i(&liquid_grad, card);

                let gloss_arc = RectI::new(
                    card.x + scale(10.0, dpi),
                    card.y + scale(1.0, dpi),
                    card.width - scale(20.0, dpi),
                    scale(22.0, dpi),
                );
                if let Some(gloss_path) = GraphicsPath::round_rect(gloss_arc, scale(11.0, dpi)) {
                    let gloss_brush = LinearGradientBrush::new_i(
                        PointI::new(gloss_arc.x, gloss_arc.y),
                        PointI::new(gloss_arc.x, gloss_arc.bottom()),
                        Color::argb(62, 255, 255, 255),
                        Color::argb(0, 255, 255, 255),
                    );
                    sg.fill_path(&gloss_brush, &gloss_path);
                }

                sg.reset_clip();

                let inner_card =
                    RectI::new(card.x + 1, card.y + 1, card.width - 2, card.height - 2);
                if let Some(inner_path) = GraphicsPath::round_rect(inner_card, (rad - 1).max(4)) {
                    let inner_rim = LinearGradientBrush::new_i(
                        PointI::new(inner_card.x, inner_card.bottom()),
                        PointI::new(inner_card.right(), inner_card.y),
                        SuiteTheme::with_alpha(th_snap.rim_mid, 72),
                        SuiteTheme::with_alpha(th_snap.rim_top, 110),
                    );
                    let inner_pen = Pen::from_brush(&inner_rim, scale(1.0, dpi) as f32);
                    sg.draw_path(&inner_pen, &inner_path);
                }

                let outer_rim = LinearGradientBrush::new_i(
                    PointI::new(card.x, card.y),
                    PointI::new(card.right(), card.bottom()),
                    th_snap.rim_top,
                    th_snap.rim_bot,
                );
                outer_rim.set_blend(
                    &[
                        th_snap.rim_top,
                        th_snap.rim_mid,
                        th_snap.rim_mid,
                        th_snap.rim_bot,
                    ],
                    &[0.0, 0.35, 0.65, 1.0],
                );
                let border_pen = Pen::from_brush(&outer_rim, (1.35 * dpi).max(1.0));
                sg.draw_path(&border_pen, &card_path);
            }
        });

        let Some(mut surf) = self.surface.take() else {
            return;
        };

        if let Some(shell) = shell_surf {
            surf.copy_from_surface(shell);
        } else {
            surf.clear_transparent();
        }

        if let Some(g) = surf.graphics() {
            g.setup_ui_no_clear();

            if let Some(card_path) = GraphicsPath::round_rect(card, rad) {
                g.set_clip_path(&card_path, COMBINE_MODE_REPLACE);

                let base_h = if compact_mode {
                    self.s(64.0)
                } else {
                    self.s(116.0)
                };
                let main_card = RectI::new(card.x, card.y, card.width, base_h);
                if compact_mode {
                    self.draw_compact_content(&g, main_card);
                } else {
                    self.draw_full_content(&g, main_card);
                }
                if self.vm.state.lyrics_open {
                    let strip =
                        RectI::new(card.x, card.y + base_h, card.width, card.height - base_h);
                    self.draw_lyrics_strip(&g, strip);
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
                    if let Some(op) = GraphicsPath::round_rect(osd_r, osd_h / 2) {
                        let ob =
                            SolidBrush::new(SuiteTheme::with_alpha(self.vm.state.theme.bg_top, 232));
                        let open = Pen::new(
                            SuiteTheme::with_alpha(self.vm.state.theme.accent1, 185),
                            1.1,
                        );
                        g.fill_path(&ob, &op);
                        g.draw_path(&open, &op);
                    }
                    let ico_sz = self.s(14.0);
                    let ico_r = RectI::new(
                        osd_r.x + self.s(8.0),
                        osd_r.y + (osd_r.height - ico_sz) / 2,
                        ico_sz,
                        ico_sz,
                    );
                    draw_line_icon(
                        &g,
                        if vp <= 0 {
                            LineIcon::VolumeMuted
                        } else {
                            LineIcon::Volume
                        },
                        ico_r,
                        Color::WHITE,
                        self.vm.state.dpi,
                    );
                    let fv = Font::new("Consolas", 8.2);
                    let vb = SolidBrush::new(Color::WHITE);
                    let sfl =
                        StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, false);
                    g.draw_string(
                        &format!("{}%", vp),
                        &fv,
                        &vb,
                        RectF::new(
                            (ico_r.right() + self.s(6.0)) as f32,
                            osd_r.y as f32,
                            (osd_r.right() - ico_r.right() - self.s(8.0)) as f32,
                            osd_r.height as f32,
                        ),
                        &sfl,
                    );
                }

                g.reset_clip();
            }
        }

        let alpha = (self.vm.state.win_alpha * 255.0).round().clamp(1.0, 255.0) as u8;
        surf.present(self.hwnd, left, top, alpha);
        self.surface = Some(surf);
    }

    fn draw_full_content(&mut self, g: &Graphics, card: RectI) {
        let art_sz = self.s(76.0);
        let art_r = RectI::new(card.x + self.s(16.0), card.y + self.s(16.0), art_sz, art_sz);
        self.draw_album_art(g, art_r, self.s(12.0));

        self.hits.btn_lyrics = RectI::new(
            card.right() - self.s(54.0),
            card.y + self.s(10.0),
            self.s(20.0),
            self.s(20.0),
        );
        let hover_btn = self.vm.state.hover_btn;
        let lyrics_open = self.vm.state.lyrics_open;
        if lyrics_open || hover_btn == 7 {
            let hb = SolidBrush::new(if lyrics_open {
                Color::argb(72, 255, 255, 255)
            } else {
                Color::argb(36, 255, 255, 255)
            });
            g.fill_ellipse_i(&hb, self.hits.btn_lyrics);
        }
        let f_lyr = Font::new("Segoe UI Symbol", 9.0);
        let lyr_b = SolidBrush::new(if lyrics_open || hover_btn == 7 {
            Color::WHITE
        } else {
            Color::argb(135, 210, 222, 245)
        });
        let sf_lyr = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);
        g.draw_string(
            "♪",
            &f_lyr,
            &lyr_b,
            RectF::from_rect(self.hits.btn_lyrics),
            &sf_lyr,
        );

        self.hits.btn_hide = RectI::new(
            card.right() - self.s(30.0),
            card.y + self.s(10.0),
            self.s(20.0),
            self.s(20.0),
        );
        if hover_btn == 4 {
            let hb = SolidBrush::new(Color::argb(36, 255, 255, 255));
            g.fill_ellipse_i(&hb, self.hits.btn_hide);
        }
        let hp = Pen::new(
            if hover_btn == 4 {
                Color::rgb(245, 240, 255)
            } else {
                Color::argb(115, 195, 185, 225)
            },
            (1.6 * self.vm.state.dpi).max(1.0),
        );
        g.draw_line(
            &hp,
            (self.hits.btn_hide.x + self.s(5.0)) as f32,
            (self.hits.btn_hide.y + self.s(10.0)) as f32,
            (self.hits.btn_hide.right() - self.s(5.0)) as f32,
            (self.hits.btn_hide.y + self.s(10.0)) as f32,
        );

        let info_x = art_r.right() + self.s(14.0);
        let info_w = card.right() - info_x - self.s(16.0);

        let f_badge = Font::new("Segoe UI Semibold", 7.2);
        let f_title = Font::new("Segoe UI Semibold", 10.2);
        let f_artist = Font::new("Segoe UI", 8.6);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);

        let eq_x = info_x;
        let eq_base_y = card.y + self.s(27.0);
        for b in 0..3 {
            let h_frac = if self.vm.state.snap.is_playing {
                0.35 + 0.65 * (self.vm.state.eq_phase + (b as f32) * 1.15).sin().abs()
            } else {
                0.28
            };
            let bh = ((self.s(10.0) as f32 * h_frac).round() as i32).max(self.s(3.0));
            let eb = SolidBrush::new(if self.vm.state.snap.is_playing {
                self.vm.state.theme.accent2
            } else {
                SuiteTheme::with_alpha(self.vm.state.theme.accent1, 155)
            });
            g.fill_rect_f(
                &eb,
                RectF::new(
                    (eq_x + b * self.s(4.0)) as f32,
                    (eq_base_y - bh) as f32,
                    (2.4 * self.vm.state.dpi).max(1.5),
                    bh as f32,
                ),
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
            if let Some(sp) = GraphicsPath::round_rect(badge_r, self.s(6.0)) {
                let shb = SolidBrush::new(Color::argb(38, 255, 255, 255));
                g.fill_path(&shb, &sp);
            }
        }
        let bb = SolidBrush::new(if hover_btn == 5 {
            Color::WHITE
        } else {
            Color::argb(215, 232, 245, 255)
        });
        g.draw_string(
            &src_label,
            &f_badge,
            &bb,
            RectF::new(
                (eq_x + self.s(16.0)) as f32,
                (card.y + self.s(14.0)) as f32,
                (info_w - self.s(42.0)) as f32,
                self.s(16.0) as f32,
            ),
            &sf_l,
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
        self.draw_marquee_text(g, &title_str, &f_title, Color::WHITE, title_clip);

        let artist_r = RectF::new(
            info_x as f32,
            (card.y + self.s(51.0)) as f32,
            info_w as f32,
            self.s(18.0) as f32,
        );
        let sh = SolidBrush::new(Color::argb(115, 5, 10, 18));
        g.draw_string(
            &artist_str,
            &f_artist,
            &sh,
            RectF::new(artist_r.x, artist_r.y + 1.2, artist_r.width, artist_r.height),
            &sf_l,
        );
        let ab = SolidBrush::new(Color::argb(220, 234, 244, 255));
        g.draw_string(&artist_str, &f_artist, &ab, artist_r, &sf_l);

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

        self.draw_control_buttons(g);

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
            let f_time = Font::new("Segoe UI", 7.5);
            let tb = SolidBrush::new(Color::argb(142, 168, 160, 196));
            let sf_r = StringFormat::new(STRING_ALIGN_FAR, STRING_ALIGN_CENTER, true, false);
            g.draw_string(
                &time_txt,
                &f_time,
                &tb,
                RectF::new(
                    (self.hits.btn_next.right() + self.s(4.0)) as f32,
                    ctrl_y as f32,
                    (card.right() - self.hits.btn_next.right() - self.s(20.0)) as f32,
                    play_sz as f32,
                ),
                &sf_r,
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
        self.draw_progress_bar(g, bar_r);
    }

    fn draw_compact_content(&mut self, g: &Graphics, card: RectI) {
        self.hits.source_badge_rect = RectI::empty();
        let art_sz = self.s(42.0);
        let art_r = RectI::new(
            card.x + self.s(11.0),
            card.y + (card.height - art_sz) / 2,
            art_sz,
            art_sz,
        );
        self.draw_album_art(g, art_r, self.s(9.0));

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
            let hb = SolidBrush::new(if lyrics_open {
                Color::argb(72, 255, 255, 255)
            } else {
                Color::argb(36, 255, 255, 255)
            });
            g.fill_ellipse_i(&hb, self.hits.btn_lyrics);
        }
        let f_lyr = Font::new("Segoe UI Symbol", 8.8);
        let lyr_b = SolidBrush::new(if lyrics_open || hover_btn == 7 {
            Color::WHITE
        } else {
            Color::argb(135, 210, 222, 245)
        });
        let sf_lyr = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);
        g.draw_string(
            "♪",
            &f_lyr,
            &lyr_b,
            RectF::from_rect(self.hits.btn_lyrics),
            &sf_lyr,
        );

        self.draw_control_buttons(g);

        let text_x = art_r.right() + self.s(10.0);
        let text_w = self.hits.btn_lyrics.left() - text_x - self.s(6.0);
        let f_title = Font::new("Segoe UI Semibold", 9.0);
        let f_artist = Font::new("Segoe UI", 7.8);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);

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
            g,
            &title_str,
            &f_title,
            Color::rgb(246, 244, 252),
            RectF::new(
                text_x as f32,
                (card.y + self.s(12.0)) as f32,
                text_w as f32,
                self.s(20.0) as f32,
            ),
        );
        let ab = SolidBrush::new(Color::rgb(176, 168, 206));
        g.draw_string(
            &artist_str,
            &f_artist,
            &ab,
            RectF::new(
                text_x as f32,
                (card.y + self.s(32.0)) as f32,
                text_w as f32,
                self.s(16.0) as f32,
            ),
            &sf_l,
        );

        let bar_h = self.s(2.5).max(2);
        let bar_r = RectI::new(
            card.x + self.s(12.0),
            card.bottom() - self.s(5.0),
            card.width - self.s(24.0),
            bar_h,
        );
        self.hits.progress_bar_rect = bar_r;
        self.draw_progress_bar(g, bar_r);
    }

    fn draw_album_art(&self, g: &Graphics, art_r: RectI, rad: i32) {
        let Some(ap) = GraphicsPath::round_rect(art_r, rad) else {
            return;
        };
        let saved = g.save();
        g.set_clip_path(&ap, COMBINE_MODE_INTERSECT);
        if self.vm.state.cover_fade < 1.0 {
            if let Some(ref prev) = self.prev_cover_bmp {
                g.draw_image_rect(prev, art_r);
            }
            if let Some(ref bmp) = self.cover_bmp {
                g.draw_image_with_alpha(bmp, art_r, self.vm.state.cover_fade);
            }
        } else if let Some(ref bmp) = self.cover_bmp {
            g.draw_image_rect(bmp, art_r);
        } else {
            let fb = LinearGradientBrush::new_i(
                PointI::new(art_r.x, art_r.y),
                PointI::new(art_r.right(), art_r.bottom()),
                Color::argb(85, 255, 255, 255),
                Color::argb(28, 195, 225, 255),
            );
            g.fill_rect_i(&fb, art_r);
            let fn_sym = Font::new(
                "Segoe UI Symbol",
                if self.vm.state.cfg.compact_mode {
                    14.0
                } else {
                    22.0
                },
            );
            let nb = SolidBrush::new(Color::argb(230, 255, 255, 255));
            let sf = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);
            g.draw_string("♫", &fn_sym, &nb, RectF::from_rect(art_r), &sf);
        }
        g.restore(saved);

        let ap_rim = LinearGradientBrush::new_i(
            PointI::new(art_r.x, art_r.y),
            PointI::new(art_r.right(), art_r.bottom()),
            Color::argb(190, 255, 255, 255),
            Color::argb(75, 220, 240, 255),
        );
        let border = Pen::from_brush(&ap_rim, (1.1 * self.vm.state.dpi).max(1.0));
        g.draw_path(&border, &ap);
    }

    fn draw_control_buttons(&self, g: &Graphics) {
        let h_prev = self.vm.state.btn_hover_t[1];
        let h_play = self.vm.state.btn_hover_t[2];
        let h_next = self.vm.state.btn_hover_t[3];
        let dpi = self.vm.state.dpi;
        if h_prev > 0.01 {
            let hb = SolidBrush::new(Color::argb((54.0 * h_prev).round() as u8, 255, 255, 255));
            let hp = Pen::new(Color::argb((148.0 * h_prev).round() as u8, 255, 255, 255), 1.0);
            g.fill_ellipse_i(&hb, self.hits.btn_prev);
            g.draw_ellipse_i(&hp, self.hits.btn_prev);
        }
        self.draw_skip_icon(
            g,
            self.hits.btn_prev,
            false,
            Color::rgb(
                (232.0 + 23.0 * h_prev).round() as u8,
                (242.0 + 13.0 * h_prev).round() as u8,
                255,
            ),
        );

        let orb_bg = LinearGradientBrush::new_i(
            PointI::new(self.hits.btn_play.x, self.hits.btn_play.y),
            PointI::new(self.hits.btn_play.x, self.hits.btn_play.bottom()),
            Color::argb((92.0 + 38.0 * h_play).round() as u8, 255, 255, 255),
            Color::argb(
                (36.0 + 24.0 * h_play).round() as u8,
                (200.0 + 20.0 * h_play).round() as u8,
                (228.0 + 14.0 * h_play).round() as u8,
                255,
            ),
        );
        g.fill_ellipse_i(&orb_bg, self.hits.btn_play);

        let dome = RectI::new(
            self.hits.btn_play.x + self.s(4.0),
            self.hits.btn_play.y + self.s(2.0),
            self.hits.btn_play.width - self.s(8.0),
            (self.hits.btn_play.height / 2 - self.s(2.0)).max(2),
        );
        let dome_b = LinearGradientBrush::new_i(
            PointI::new(dome.x, dome.y),
            PointI::new(dome.x, dome.bottom()),
            Color::argb(115, 255, 255, 255),
            Color::argb(0, 255, 255, 255),
        );
        g.fill_ellipse_i(&dome_b, dome);

        let orb_rim = LinearGradientBrush::new_i(
            PointI::new(self.hits.btn_play.x, self.hits.btn_play.y),
            PointI::new(self.hits.btn_play.right(), self.hits.btn_play.bottom()),
            Color::argb(225, 255, 255, 255),
            Color::argb(100, 220, 240, 255),
        );
        let orb_pen = Pen::from_brush(&orb_rim, (1.2 * dpi).max(1.0));
        g.draw_ellipse_i(&orb_pen, self.hits.btn_play);

        let gb = SolidBrush::new(Color::WHITE);
        if self.vm.state.snap.is_playing {
            let bw = self.s(3.2).max(2);
            let bh = self.s(10.5).max(4);
            let cy = self.hits.btn_play.y + (self.hits.btn_play.height - bh) / 2;
            let cx = self.hits.btn_play.x + self.hits.btn_play.width / 2;
            let gap = self.s(1.6).max(1);
            g.fill_rect_i(&gb, RectI::new(cx - bw - gap, cy, bw, bh));
            g.fill_rect_i(&gb, RectI::new(cx + gap, cy, bw, bh));
        } else {
            let cx = (self.hits.btn_play.x + self.hits.btn_play.width / 2) as f32;
            let cy = (self.hits.btn_play.y + self.hits.btn_play.height / 2) as f32;
            let tri = [
                PointF::new(cx - 3.0 * dpi, cy - 5.4 * dpi),
                PointF::new(cx + 5.6 * dpi, cy),
                PointF::new(cx - 3.0 * dpi, cy + 5.4 * dpi),
            ];
            g.fill_polygon(&gb, &tri);
        }

        if h_next > 0.01 {
            let hb = SolidBrush::new(Color::argb((54.0 * h_next).round() as u8, 255, 255, 255));
            let hp = Pen::new(Color::argb((148.0 * h_next).round() as u8, 255, 255, 255), 1.0);
            g.fill_ellipse_i(&hb, self.hits.btn_next);
            g.draw_ellipse_i(&hp, self.hits.btn_next);
        }
        self.draw_skip_icon(
            g,
            self.hits.btn_next,
            true,
            Color::rgb(
                (232.0 + 23.0 * h_next).round() as u8,
                (242.0 + 13.0 * h_next).round() as u8,
                255,
            ),
        );
    }

    fn draw_skip_icon(&self, g: &Graphics, r: RectI, is_next: bool, col: Color) {
        let cx = (r.x + r.width / 2) as f32;
        let cy = (r.y + r.height / 2) as f32;
        let d = self.vm.state.dpi;
        let b = SolidBrush::new(col);
        if is_next {
            let tri = [
                PointF::new(cx - 5.0 * d, cy - 4.5 * d),
                PointF::new(cx + 2.5 * d, cy),
                PointF::new(cx - 5.0 * d, cy + 4.5 * d),
            ];
            g.fill_polygon(&b, &tri);
            g.fill_rect_f(
                &b,
                RectF::new(cx + 3.0 * d, cy - 4.5 * d, 2.0 * d, 9.0 * d),
            );
        } else {
            let tri = [
                PointF::new(cx + 5.0 * d, cy - 4.5 * d),
                PointF::new(cx - 2.5 * d, cy),
                PointF::new(cx + 5.0 * d, cy + 4.5 * d),
            ];
            g.fill_polygon(&b, &tri);
            g.fill_rect_f(
                &b,
                RectF::new(cx - 5.0 * d, cy - 4.5 * d, 2.0 * d, 9.0 * d),
            );
        }
    }

    fn draw_marquee_text(
        &self,
        g: &Graphics,
        text: &str,
        font: &Font,
        color: Color,
        bounds: RectF,
    ) {
        if text.is_empty() {
            return;
        }
        let sf = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, false);
        let shadow = SolidBrush::new(Color::argb(125, 5, 10, 18));
        let brush = SolidBrush::new(color);
        let (tw, _) = g.measure_string(text, font, 2000.0, &sf);
        if tw <= bounds.width {
            g.draw_string(
                text,
                font,
                &shadow,
                RectF::new(bounds.x, bounds.y + 1.3, bounds.width, bounds.height),
                &sf,
            );
            g.draw_string(text, font, &brush, bounds, &sf);
            return;
        }

        let saved = g.save();
        g.set_clip_rect(bounds, COMBINE_MODE_INTERSECT);
        let gap = self.s(36.0) as f32;
        let cycle = tw + gap;
        let off = self.vm.state.marquee_offset % cycle;
        g.draw_string(
            text,
            font,
            &shadow,
            RectF::new(bounds.x - off, bounds.y + 1.3, tw + 20.0, bounds.height),
            &sf,
        );
        g.draw_string(
            text,
            font,
            &brush,
            RectF::new(bounds.x - off, bounds.y, tw + 20.0, bounds.height),
            &sf,
        );
        g.draw_string(
            text,
            font,
            &shadow,
            RectF::new(
                bounds.x - off + cycle,
                bounds.y + 1.3,
                tw + 20.0,
                bounds.height,
            ),
            &sf,
        );
        g.draw_string(
            text,
            font,
            &brush,
            RectF::new(bounds.x - off + cycle, bounds.y, tw + 20.0, bounds.height),
            &sf,
        );
        g.restore(saved);
    }

    fn draw_progress_bar(&self, g: &Graphics, bar: RectI) {
        let st = &self.vm.state;
        let rad = (bar.height / 2).max(1);
        if let Some(tp) = GraphicsPath::round_rect(bar, rad) {
            let tb = SolidBrush::new(Color::argb(48, 255, 255, 255));
            g.fill_path(&tb, &tp);
        }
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
            if let Some(fp) = GraphicsPath::round_rect(fr, rad) {
                let fb = SolidBrush::new(st.theme.accent1);
                g.fill_path(&fb, &fp);
            }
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
            let kb = SolidBrush::new(Color::argb((255.0 * knob_t).round() as u8, 255, 255, 255));
            g.fill_ellipse_i(&kb, RectI::new(kx, ky, kd, kd));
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
        let Some(g) = Graphics::from_bitmap(bmp) else {
            return;
        };
        g.clear_transparent_and_setup();

        let s = |v: f32| scale(v, dpi);
        let card = RectI::new(m.pad, m.pad, m.menu_w, m.menu_h);
        let rad = s(12.0);
        for i in (1..=3).rev() {
            let sp = s(i as f32 * 2.0);
            let sr = RectI::new(
                card.x - sp / 2,
                card.y + s(i as f32),
                card.width + sp,
                card.height + sp / 2,
            );
            if let Some(p) = GraphicsPath::round_rect(sr, rad + sp / 2) {
                let sb = SolidBrush::new(Color::argb(26, 3, 2, 10));
                g.fill_path(&sb, &p);
            }
        }

        if let Some(cp) = GraphicsPath::round_rect(card, rad) {
            let base_scrim = LinearGradientBrush::new_i(
                PointI::new(card.x, card.y),
                PointI::new(card.right(), card.bottom()),
                SuiteTheme::with_alpha(th_menu.bg_top, 232),
                SuiteTheme::with_alpha(th_menu.bg_bot, 242),
            );
            g.fill_path(&base_scrim, &cp);

            let glass_frost = LinearGradientBrush::new_i(
                PointI::new(card.x, card.y),
                PointI::new(card.x, card.bottom()),
                SuiteTheme::with_alpha(th_menu.sub_top, 46),
                Color::argb(0, th_menu.sub_bot.r(), th_menu.sub_bot.g(), th_menu.sub_bot.b()),
            );
            g.fill_path(&glass_frost, &cp);

            let rim_grad = LinearGradientBrush::new_i(
                PointI::new(card.x, card.y),
                PointI::new(card.right(), card.bottom()),
                SuiteTheme::with_alpha(th_menu.rim_top, 185),
                SuiteTheme::with_alpha(th_menu.rim_bot, 115),
            );
            let pen = Pen::from_brush(&rim_grad, (1.15 * dpi).max(1.0));
            g.draw_path(&pen, &cp);
        }

        let f_main = Font::new("Segoe UI", 8.8);
        let f_bold = Font::new("Segoe UI Semibold", 8.8);
        let f_small = Font::new("Segoe UI Semibold", 7.8);
        let f_glyph = Font::new("Segoe UI Symbol", 9.0);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, false);
        let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);

        for i in 0..m.rows.len() {
            let r = m.rows[i].clone();
            let hov = (i as i32) == m.hover_row;

            match r.kind {
                "sep" => {
                    let ly = (r.bounds.y + r.bounds.height / 2) as f32;
                    let p = Pen::new(Color::argb(30, 210, 195, 255), 1.0);
                    g.draw_line(
                        &p,
                        (r.bounds.x + s(6.0)) as f32,
                        ly,
                        (r.bounds.right() - s(6.0)) as f32,
                        ly,
                    );
                }
                "slider" => {
                    let pct =
                        ((((alpha - 30) as f64 / 200.0) * 100.0).round() as i32).clamp(0, 100);
                    let tb = SolidBrush::new(Color::rgb(242, 246, 255));
                    g.draw_string(
                        tr(lang, "Щільність скла", "Glass density"),
                        &f_bold,
                        &tb,
                        RectF::new(
                            (r.bounds.x + s(8.0)) as f32,
                            (r.bounds.y + s(3.0)) as f32,
                            (r.bounds.width - s(58.0)) as f32,
                            s(18.0) as f32,
                        ),
                        &sf_l,
                    );
                    let br = RectI::new(
                        r.bounds.right() - s(46.0),
                        r.bounds.y + s(3.0),
                        s(38.0),
                        s(18.0),
                    );
                    if let Some(bp) = GraphicsPath::round_rect(br, s(5.0)) {
                        let bb = SolidBrush::new(Color::argb(46, 255, 255, 255));
                        let bt = SolidBrush::new(Color::rgb(245, 250, 255));
                        g.fill_path(&bb, &bp);
                        g.draw_string(
                            &format!("{}%", pct),
                            &f_small,
                            &bt,
                            RectF::from_rect(br),
                            &sf_c,
                        );
                    }

                    let ty = r.bounds.y + s(31.0);
                    let th = s(6.0);
                    m.slider_track_rect =
                        RectI::new(r.bounds.x + s(10.0), ty, r.bounds.width - s(20.0), th);
                    if let Some(tp) = GraphicsPath::round_rect(m.slider_track_rect, th / 2) {
                        let tb_tr = SolidBrush::new(Color::argb(48, 255, 255, 255));
                        g.fill_path(&tb_tr, &tp);
                    }

                    let fw =
                        ((m.slider_track_rect.width as f64 * (pct as f64 / 100.0)).round() as i32)
                            .max(th);
                    let fr = RectI::new(m.slider_track_rect.x, ty, fw, th);
                    if let Some(fp) = GraphicsPath::round_rect(fr, th / 2) {
                        let fb = LinearGradientBrush::new_i(
                            PointI::new(m.slider_track_rect.x, ty),
                            PointI::new(m.slider_track_rect.right(), ty),
                            th_menu.accent1,
                            th_menu.accent2,
                        );
                        g.fill_path(&fb, &fp);
                    }

                    let td = s(13.0);
                    let tx = m.slider_track_rect.x
                        + (((m.slider_track_rect.width - td) as f64 * (pct as f64 / 100.0)).round()
                            as i32);
                    let tr = RectI::new(tx, ty + (th - td) / 2, td, td);
                    let thb = SolidBrush::new(Color::WHITE);
                    let thp = Pen::new(Color::argb(160, 190, 225, 255), (1.4 * dpi).max(1.0));
                    g.fill_ellipse_i(&thb, tr);
                    g.draw_ellipse_i(&thp, tr);
                }
                _ => {
                    if hov {
                        let hc = if r.is_danger {
                            Color::argb(46, 244, 63, 94)
                        } else {
                            Color::argb(30, 210, 195, 255)
                        };
                        if let Some(hp) = GraphicsPath::round_rect(r.bounds, s(7.0)) {
                            let hb = SolidBrush::new(hc);
                            g.fill_path(&hb, &hp);
                        }
                    }
                    let mut tx = r.bounds.x + s(8.0);
                    if !r.glyph.is_empty() {
                        let gc = if r.is_danger {
                            Color::rgb(251, 113, 133)
                        } else {
                            Color::rgb(190, 170, 235)
                        };
                        let gb = SolidBrush::new(gc);
                        g.draw_string(
                            r.glyph,
                            &f_glyph,
                            &gb,
                            RectF::new(
                                (r.bounds.x + s(6.0)) as f32,
                                r.bounds.y as f32,
                                s(20.0) as f32,
                                r.bounds.height as f32,
                            ),
                            &sf_c,
                        );
                        tx = r.bounds.x + s(29.0);
                    }
                    let tc = if r.is_danger {
                        Color::rgb(244, 128, 146)
                    } else {
                        Color::rgb(234, 230, 245)
                    };
                    let rp = if r.kind == "toggle" { s(44.0) } else { s(8.0) };
                    let tb = SolidBrush::new(tc);
                    g.draw_string(
                        r.text,
                        &f_main,
                        &tb,
                        RectF::new(
                            tx as f32,
                            r.bounds.y as f32,
                            (r.bounds.right() - tx - rp) as f32,
                            r.bounds.height as f32,
                        ),
                        &sf_l,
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
                        if let Some(sp) = GraphicsPath::round_rect(sr, sw_h / 2) {
                            let sb = SolidBrush::new(if on {
                                th_menu.accent1
                            } else {
                                SuiteTheme::with_alpha(th_menu.sub_rim, 56)
                            });
                            g.fill_path(&sb, &sp);
                        }
                        let kd = sw_h - s(4.0);
                        let kx = if on {
                            sr.right() - kd - s(2.0)
                        } else {
                            sr.x + s(2.0)
                        };
                        let kb = SolidBrush::new(if on {
                            Color::rgb(16, 12, 26)
                        } else {
                            Color::rgb(220, 215, 235)
                        });
                        g.fill_ellipse_i(&kb, RectI::new(kx, sr.y + s(2.0), kd, kd));
                    }
                }
            }
        }

        set_layered_bitmap(m.hwnd, bmp, m.x, m.y);
    }
}
