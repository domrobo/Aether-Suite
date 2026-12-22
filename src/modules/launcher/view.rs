//! Liquid Glass / Aether Eclipse GDI+ renderer for Aether Suite Launcher.
//! Draws the window frame, sidebar, header, and all 4 settings tabs plus toast overlay.

use crate::ecosystem::APP_VERSION;
use crate::gdip::{
    Color, Font, Graphics, GraphicsPath, LayeredSurface, LinearGradientBrush, PathGradientBrush,
    Pen, PointF, PointI, RectF, RectI, SolidBrush, StringFormat, COMBINE_MODE_INTERSECT,
    COMBINE_MODE_REPLACE, STRING_ALIGN_CENTER, STRING_ALIGN_FAR, STRING_ALIGN_NEAR,
};
use crate::i18n::{dash_block_title, tr};
use crate::theme::SuiteTheme;
use crate::win_utils::{format_hotkey, scale};

use super::anim::lerp_color;
use super::model::{DragSlider, HitId};
use super::window::{LauncherApp, LauncherShellKey};

impl LauncherApp {
    pub(super) fn present_only(&self) {
        if let Some(ref surf) = self.surface {
            let win_alpha = self.anim.window_const_alpha().max(1);
            let win_y_off = self.anim.window_y_offset(self.dpi);
            surf.present(self.hwnd, self.left, self.top + win_y_off, win_alpha);
        }
    }

    pub(super) fn render(&mut self) {
        if !self.is_visible || self.hwnd.0.is_null() {
            return;
        }
        let need_new = match &self.surface {
            Some(s) => s.width() != self.width || s.height() != self.height,
            None => true,
        };
        if need_new {
            self.surface = LayeredSurface::new(self.width, self.height);
        }

        let card = RectI::new(self.pad, self.pad, self.card_w, self.card_h);
        let rad = self.s(22.0);
        let header_h = self.s(58.0);
        let sidebar_w = self.s(208.0);
        let th = self.theme.clone();
        let blur_x = if self.suite_cfg.acrylic_blur_enabled {
            self.left + self.pad
        } else {
            0
        };
        let blur_y = if self.suite_cfg.acrylic_blur_enabled {
            self.top + self.pad
        } else {
            0
        };
        let shell_key = LauncherShellKey {
            width: self.width,
            height: self.height,
            blur_enabled: self.suite_cfg.acrylic_blur_enabled,
            blur_opacity: self.suite_cfg.acrylic_blur_opacity,
            blur_x,
            blur_y,
            backdrop_rev: self.backdrop_rev,
            bg_top: th.bg_top.0,
            bg_bot: th.bg_bot.0,
            accent1: th.accent1.0,
            accent2: th.accent2.0,
            rim_top: th.rim_top.0,
            rim_mid: th.rim_mid.0,
            rim_bot: th.rim_bot.0,
        };

        let dpi = self.dpi;
        let blur_on = self.suite_cfg.acrylic_blur_enabled;
        let blur_op = self.suite_cfg.acrylic_blur_opacity;
        let backdrop_ref = &mut self.backdrop;
        let th_s = th.clone();
        let w = self.width;
        let h = self.height;

        // Rebuild static shell + extract raw PARGB slice ONLY when window chrome/theme/blur changed.
        // Every animation frame blits this shell with a ~0.15ms raw `memcpy`!
        if self.shell_pixels_key != Some(shell_key) || self.shell_pixels.is_none() {
            if let Some(shell_bmp) = self.shell_cache.get_or_rebuild(shell_key, w, h, |sg| {
                // Multi-layer soft ambient shadow
                for i in (1..=5).rev() {
                    let sp = scale(i as f32 * 2.8, dpi);
                    let sr = RectI::new(
                        card.x - sp / 2,
                        card.y + scale(i as f32 * 1.4, dpi),
                        card.width + sp,
                        card.height + sp / 2,
                    );
                    if let Some(p) = GraphicsPath::round_rect(sr, rad + sp / 2) {
                        let sb = SolidBrush::new(Color::argb(20, 3, 2, 10));
                        sg.fill_path(&sb, &p);
                    }
                }

                if let Some(card_path) = GraphicsPath::round_rect(card, rad) {
                    sg.set_clip_path(&card_path, COMBINE_MODE_REPLACE);

                    let mut drew_blur = false;
                    if blur_on {
                        let screen_card = RectI::new(blur_x, blur_y, card.width, card.height);
                        drew_blur = backdrop_ref.draw_aligned(sg, card, screen_card, blur_op);
                    }

                    let (a_top, a_bot) = if drew_blur { (165, 190) } else { (246, 250) };
                    let bg = LinearGradientBrush::new_i(
                        PointI::new(card.x, card.y),
                        PointI::new(card.right(), card.bottom()),
                        SuiteTheme::with_alpha(th_s.bg_top, a_top),
                        SuiteTheme::with_alpha(th_s.bg_bot, a_bot),
                    );
                    sg.fill_rect_i(&bg, card);

                    // Top-left & top-right theme ambient glow
                    if let Some(gp1) = GraphicsPath::ellipse(
                        card.x - scale(80.0, dpi),
                        card.y - scale(90.0, dpi),
                        scale(360.0, dpi),
                        scale(240.0, dpi),
                    ) {
                        if let Some(pgb) = PathGradientBrush::from_path(
                            &gp1,
                            SuiteTheme::with_alpha(th_s.accent1, 56),
                            Color::argb(0, th_s.accent1.r(), th_s.accent1.g(), th_s.accent1.b()),
                        ) {
                            sg.fill_path(&pgb, &gp1);
                        }
                    }
                    if let Some(gp2) = GraphicsPath::ellipse(
                        card.right() - scale(280.0, dpi),
                        card.y - scale(60.0, dpi),
                        scale(360.0, dpi),
                        scale(260.0, dpi),
                    ) {
                        if let Some(pgb) = PathGradientBrush::from_path(
                            &gp2,
                            SuiteTheme::with_alpha(th_s.accent2, 46),
                            Color::argb(0, th_s.accent2.r(), th_s.accent2.g(), th_s.accent2.b()),
                        ) {
                            sg.fill_path(&pgb, &gp2);
                        }
                    }

                    // Left sidebar subtle dark tint
                    let sb_rect =
                        RectI::new(card.x, card.y + header_h, sidebar_w, card.height - header_h);
                    let sb_bg = SolidBrush::new(Color::argb(95, 6, 5, 12));
                    sg.fill_rect_i(&sb_bg, sb_rect);

                    // Hairline dividers
                    let div_pen = Pen::new(Color::argb(30, 210, 195, 255), 1.0);
                    sg.draw_line(
                        &div_pen,
                        card.x as f32,
                        (card.y + header_h) as f32,
                        card.right() as f32,
                        (card.y + header_h) as f32,
                    );
                    sg.draw_line(
                        &div_pen,
                        (card.x + sidebar_w) as f32,
                        (card.y + header_h) as f32,
                        (card.x + sidebar_w) as f32,
                        card.bottom() as f32,
                    );

                    sg.reset_clip();

                    // Outer specular glass border (theme-synced)
                    let rim = LinearGradientBrush::new_i(
                        PointI::new(card.x, card.y),
                        PointI::new(card.right(), card.bottom()),
                        th_s.rim_top,
                        th_s.rim_bot,
                    );
                    rim.set_blend(
                        &[th_s.rim_top, th_s.rim_mid, th_s.rim_mid, th_s.rim_bot],
                        &[0.0, 0.35, 0.65, 1.0],
                    );
                    let border_pen = Pen::from_brush(&rim, (1.3 * dpi).max(1.0));
                    sg.draw_path(&border_pen, &card_path);
                }
            }) {
                self.shell_pixels = shell_bmp.copy_pargb_pixels();
                self.shell_pixels_key = Some(shell_key);
            }
        }

        let Some(mut surf) = self.surface.take() else {
            return;
        };

        self.hit_zones.clear();

        if let Some(ref px) = self.shell_pixels {
            surf.copy_from_pargb(px);
        } else {
            surf.clear_transparent();
        }

        if let Some(g) = surf.graphics() {
            g.setup_ui_no_clear();

            if let Some(card_path) = GraphicsPath::round_rect(card, rad) {
                g.set_clip_path(&card_path, COMBINE_MODE_REPLACE);

                let sb_rect =
                    RectI::new(card.x, card.y + header_h, sidebar_w, card.height - header_h);

                // 1. Header
                self.recording_in_scroll = false;
                self.draw_header(&g, RectI::new(card.x, card.y, card.width, header_h));

                // 2. Sidebar
                self.draw_sidebar(&g, sb_rect);

                // 3. Active Tab Content (smoothly scrolled & animated clipped viewport)
                let content_r = RectI::new(
                    card.x + sidebar_w + self.s(22.0),
                    card.y + header_h + self.s(16.0),
                    card.width - sidebar_w - self.s(36.0),
                    card.height - header_h - self.s(30.0),
                );
                self.content_viewport = content_r;
                self.recording_in_scroll = true;

                let scroll_px = self.anim.scroll_cur.round() as i32;
                let enter_off = (self.anim.tab_enter_offset * self.dpi).round() as i32;
                let saved_clip = g.save();
                g.set_clip_rect(RectF::from_rect(content_r), COMBINE_MODE_INTERSECT);
                let draw_r = RectI::new(
                    content_r.x,
                    content_r.y - scroll_px + enter_off,
                    content_r.width - self.s(10.0),
                    content_r.height,
                );
                let content_h = match self.active_tab {
                    0 => self.draw_tab_modules(&g, draw_r),
                    1 => self.draw_tab_desktop2(&g, draw_r),
                    2 => self.draw_tab_widget(&g, draw_r),
                    _ => self.draw_tab_dashboard(&g, draw_r),
                };
                g.restore(saved_clip);
                self.recording_in_scroll = false;

                self.max_scroll = (content_h - content_r.height).max(0);
                self.anim.clamp_scroll(self.max_scroll);
                if self.scroll_y > self.max_scroll {
                    self.scroll_y = self.max_scroll;
                }

                // Sleek glass scrollbar driven by smooth scroll_cur
                if self.max_scroll > 0 {
                    let sb_w = self.s(4.0).max(3);
                    let sb_x = content_r.right() - sb_w;
                    let track_r = RectI::new(sb_x, content_r.y, sb_w, content_r.height);
                    if let Some(tp) = GraphicsPath::round_rect(track_r, sb_w / 2) {
                        let tb = SolidBrush::new(Color::argb(30, 210, 198, 255));
                        g.fill_path(&tb, &tp);
                    }
                    let vis_ratio =
                        (content_r.height as f64 / content_h.max(1) as f64).clamp(0.15, 1.0);
                    let thumb_h =
                        ((content_r.height as f64 * vis_ratio).round() as i32).max(self.s(26.0));
                    let scroll_frac =
                        (self.anim.scroll_cur as f64 / self.max_scroll.max(1) as f64).clamp(0.0, 1.0);
                    let thumb_y = content_r.y
                        + (((content_r.height - thumb_h) as f64 * scroll_frac).round() as i32);
                    let thumb_r = RectI::new(sb_x, thumb_y, sb_w, thumb_h);
                    if let Some(hp) = GraphicsPath::round_rect(thumb_r, sb_w / 2) {
                        let hb = SolidBrush::new(SuiteTheme::with_alpha(th.accent1, 165));
                        g.fill_path(&hb, &hp);
                    }
                }

                // Smoothly sliding & fading toast feedback banner
                let toast_t = self.anim.toast_t.clamp(0.0, 1.0);
                if !self.toast.is_empty() && toast_t > 0.01 {
                    let f_toast = Font::new("Segoe UI Semibold", 8.6);
                    let sf_c =
                        StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, true);
                    let slide_y = ((1.0 - toast_t) * self.s(16.0) as f32).round() as i32;
                    let tr = RectI::new(
                        content_r.x + self.s(24.0),
                        card.bottom() - self.s(44.0) + slide_y,
                        content_r.width - self.s(48.0),
                        self.s(30.0),
                    );
                    let bg_a = (235.0 * toast_t).round() as u8;
                    let rim_a = (190.0 * toast_t).round() as u8;
                    let txt_a = (255.0 * toast_t).round() as u8;
                    if let Some(tp) = GraphicsPath::round_rect(tr, self.s(15.0)) {
                        let bg_col = if self.toast_is_err {
                            Color::argb(bg_a, 68, 18, 28)
                        } else {
                            Color::argb(bg_a, 22, 34, 30)
                        };
                        let rim_col = if self.toast_is_err {
                            Color::argb(rim_a, 248, 113, 113)
                        } else {
                            Color::argb(rim_a, 110, 231, 183)
                        };
                        let tb = SolidBrush::new(bg_col);
                        let tpen = Pen::new(rim_col, 1.2);
                        g.fill_path(&tb, &tp);
                        g.draw_path(&tpen, &tp);
                    }
                    let txt_b = SolidBrush::new(Color::argb(txt_a, 255, 255, 255));
                    g.draw_string(&self.toast, &f_toast, &txt_b, RectF::from_rect(tr), &sf_c);
                }

                g.reset_clip();
            }
        }

        let win_alpha = self.anim.window_const_alpha().max(1);
        let win_y_off = self.anim.window_y_offset(self.dpi);
        surf.present(self.hwnd, self.left, self.top + win_y_off, win_alpha);
        self.surface = Some(surf);
        self.sync_anim_timer();
    }

    fn draw_header(&mut self, g: &Graphics, r: RectI) {
        // Emblem circle + diamond star
        let orb_sz = self.s(30.0);
        let orb = RectI::new(
            r.x + self.s(18.0),
            r.y + (r.height - orb_sz) / 2,
            orb_sz,
            orb_sz,
        );
        let orb_bg = LinearGradientBrush::new_i(
            PointI::new(orb.x, orb.y),
            PointI::new(orb.right(), orb.bottom()),
            SuiteTheme::with_alpha(self.theme.accent1, 105),
            SuiteTheme::with_alpha(self.theme.accent2, 82),
        );
        let orb_pen = Pen::new(SuiteTheme::with_alpha(self.theme.rim_top, 200), 1.3);
        g.fill_ellipse_i(&orb_bg, orb);
        g.draw_ellipse_i(&orb_pen, orb);

        let cx = (orb.x + orb.width / 2) as f32;
        let cy = (orb.y + orb.height / 2) as f32;
        let rs = self.s(8.0) as f32;
        let ri = self.s(2.8) as f32;
        let star_b = SolidBrush::new(self.theme.accent2);
        g.fill_polygon(
            &star_b,
            &[
                PointF::new(cx, cy - rs),
                PointF::new(cx + ri, cy - ri),
                PointF::new(cx + rs, cy),
                PointF::new(cx + ri, cy + ri),
                PointF::new(cx, cy + rs),
                PointF::new(cx - ri, cy + ri),
                PointF::new(cx - rs, cy),
                PointF::new(cx - ri, cy - ri),
            ],
        );

        let f_title = Font::new("Segoe UI Semibold", 11.5);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, false);

        let tb = SolidBrush::new(Color::rgb(248, 245, 255));
        g.draw_string(
            "Aether Suite",
            &f_title,
            &tb,
            RectF::new(
                (orb.right() + self.s(11.0)) as f32,
                r.y as f32,
                self.s(160.0) as f32,
                r.height as f32,
            ),
            &sf_l,
        );

        // Window buttons (Minimize to tray & Close to tray)
        let btn_sz = self.s(30.0);
        let by = r.y + (r.height - btn_sz) / 2;
        let r_close = RectI::new(r.right() - self.s(16.0) - btn_sz, by, btn_sz, btn_sz);
        let r_min = RectI::new(r_close.x - self.s(6.0) - btn_sz, by, btn_sz, btn_sz);

        self.push_hit(HitId::WinMinimize, r_min);
        self.push_hit(HitId::WinCloseToTray, r_close);

        if self.hover_hit == Some(HitId::WinMinimize) {
            let hb = SolidBrush::new(Color::argb(36, 255, 255, 255));
            g.fill_ellipse_i(&hb, r_min);
        }
        let mp = Pen::new(Color::rgb(210, 205, 230), 1.6);
        g.draw_line(
            &mp,
            (r_min.x + self.s(9.0)) as f32,
            (r_min.y + btn_sz / 2) as f32,
            (r_min.right() - self.s(9.0)) as f32,
            (r_min.y + btn_sz / 2) as f32,
        );

        let hov_close = self.hover_hit == Some(HitId::WinCloseToTray);
        if hov_close {
            let hb = SolidBrush::new(Color::argb(180, 225, 48, 76));
            g.fill_ellipse_i(&hb, r_close);
        }
        let cp = Pen::new(
            if hov_close {
                Color::WHITE
            } else {
                Color::rgb(210, 205, 230)
            },
            1.6,
        );
        let pad_x = self.s(10.0) as f32;
        g.draw_line(
            &cp,
            r_close.x as f32 + pad_x,
            r_close.y as f32 + pad_x,
            r_close.right() as f32 - pad_x,
            r_close.bottom() as f32 - pad_x,
        );
        g.draw_line(
            &cp,
            r_close.right() as f32 - pad_x,
            r_close.y as f32 + pad_x,
            r_close.x as f32 + pad_x,
            r_close.bottom() as f32 - pad_x,
        );
    }

    fn draw_sidebar(&mut self, g: &Graphics, r: RectI) {
        let lang = self.lang();
        let tabs: [(&str, &str); 4] = [
            ("⚡", tr(lang, "Лаунчер і Модулі", "Launcher & Modules")),
            ("⊞", "Desktop 2.0"),
            ("♫", tr(lang, "Медіа Віджет", "Media Widget")),
            ("◈", tr(lang, "Control Center", "Control Centre")),
        ];

        let f_tab = Font::new("Segoe UI Semibold", 9.2);
        let f_glyph = Font::new("Segoe UI Symbol", 10.2);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, false);
        let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);

        let pad_x = self.s(12.0);
        let start_y = r.y + self.s(16.0);
        let item_h = self.s(40.0);
        let item_gap = self.s(6.0);
        let step_y = item_h + item_gap;

        // Smoothly gliding active tab pill & accent indicator bar
        let glide_y = start_y + (self.anim.tab_pos * step_y as f32).round() as i32;
        let active_tr = RectI::new(r.x + pad_x, glide_y, r.width - pad_x * 2, item_h);
        if let Some(p) = GraphicsPath::round_rect(active_tr, self.s(10.0)) {
            let bg = LinearGradientBrush::new_i(
                PointI::new(active_tr.x, active_tr.y),
                PointI::new(active_tr.right(), active_tr.bottom()),
                SuiteTheme::with_alpha(self.theme.accent1, 58),
                SuiteTheme::with_alpha(self.theme.accent2, 36),
            );
            let pen = Pen::new(SuiteTheme::with_alpha(self.theme.accent1, 128), 1.0);
            g.fill_path(&bg, &p);
            g.draw_path(&pen, &p);
        }
        let bar = SolidBrush::new(self.theme.accent1);
        g.fill_rect_i(
            &bar,
            RectI::new(
                active_tr.x,
                active_tr.y + self.s(10.0),
                self.s(3.0),
                active_tr.height - self.s(20.0),
            ),
        );

        let mut y = start_y;
        for (i, &(glyph, label)) in tabs.iter().enumerate() {
            let tr = RectI::new(r.x + pad_x, y, r.width - pad_x * 2, item_h);
            self.push_hit(HitId::NavTab(i), tr);
            let active = self.active_tab == i;
            let hov = self.hover_hit == Some(HitId::NavTab(i));
            let prox = (1.0 - (self.anim.tab_pos - i as f32).abs()).clamp(0.0, 1.0);

            if !active && hov {
                if let Some(p) = GraphicsPath::round_rect(tr, self.s(10.0)) {
                    let hb = SolidBrush::new(Color::argb(22, 255, 255, 255));
                    g.fill_path(&hb, &p);
                }
            }

            let gc = SolidBrush::new(lerp_color(self.theme.text_sub, self.theme.accent2, prox));
            let tc = SolidBrush::new(lerp_color(self.theme.text_sub, self.theme.text_main, prox));

            g.draw_string(
                glyph,
                &f_glyph,
                &gc,
                RectF::new(
                    (tr.x + self.s(8.0)) as f32,
                    tr.y as f32,
                    self.s(26.0) as f32,
                    tr.height as f32,
                ),
                &sf_c,
            );
            g.draw_string(
                label,
                &f_tab,
                &tc,
                RectF::new(
                    (tr.x + self.s(36.0)) as f32,
                    tr.y as f32,
                    (tr.width - self.s(42.0)) as f32,
                    tr.height as f32,
                ),
                &sf_l,
            );

            y += step_y;
        }

        // Bottom Master Suite Controls
        let btn_h = self.s(34.0);
        let r_quit = RectI::new(
            r.x + pad_x,
            r.bottom() - self.s(14.0) - btn_h,
            r.width - pad_x * 2,
            btn_h,
        );
        let r_stop = RectI::new(
            r.x + pad_x,
            r_quit.y - self.s(7.0) - btn_h,
            r.width - pad_x * 2,
            btn_h,
        );
        let r_start = RectI::new(
            r.x + pad_x,
            r_stop.y - self.s(7.0) - btn_h,
            r.width - pad_x * 2,
            btn_h,
        );

        self.draw_pill_button(
            g,
            r_start,
            HitId::StartAllModules,
            "▶  Запустити всі",
            true,
            false,
        );
        self.draw_pill_button(
            g,
            r_stop,
            HitId::StopAllModules,
            "■  Зупинити модулі",
            false,
            false,
        );
        self.draw_pill_button(
            g,
            r_quit,
            HitId::QuitEntireSuite,
            "✕  Вийти зі Suite",
            false,
            true,
        );
    }

    // --- Tab 0: Modules & System Integration ---

    fn draw_tab_modules(&mut self, g: &Graphics, r: RectI) -> i32 {
        self.draw_section_heading(
            g,
            r.x,
            r.y,
            "Керування модулями Aether Suite",
            "Вмикай потрібні віджети, налаштовуй монітор, розмиття, хоткеї та профілі. Прокрути вниз для додаткових опцій.",
        );

        let lang = self.lang();
        let hk_d2 = format_hotkey(
            self.suite_cfg.hotkey_desktop2.mods,
            self.suite_cfg.hotkey_desktop2.vk,
        );
        let hk_wid = format_hotkey(
            self.suite_cfg.hotkey_widget.mods,
            self.suite_cfg.hotkey_widget.vk,
        );
        let hk_dash = format_hotkey(
            self.suite_cfg.hotkey_dashboard.mods,
            self.suite_cfg.hotkey_dashboard.vk,
        );
        let hk_pock = format_hotkey(
            self.suite_cfg.hotkey_pocket.mods,
            self.suite_cfg.hotkey_pocket.vk,
        );
        let d2_sub = format!(
            "{}  •  {}",
            hk_d2,
            tr(
                lang,
                "Верхній край екрана • Space Quick Look",
                "Top screen edge • Space Quick Look"
            )
        );
        let wid_sub = format!(
            "{}  •  {}",
            hk_wid,
            tr(
                lang,
                "Spotify / Браузери • Живі тексти ♪",
                "Spotify / Browsers • Live Lyrics ♪"
            )
        );
        let dash_sub = format!(
            "{}  •  {}",
            hk_dash,
            tr(
                lang,
                "Правий верхній кут • Wi-Fi / BT",
                "Top-right corner • Wi-Fi / BT"
            )
        );
        let hk_isl = format_hotkey(
            self.suite_cfg.hotkey_island.mods,
            self.suite_cfg.hotkey_island.vk,
        );
        let isl_sub = format!(
            "{}  •  {}",
            hk_isl,
            tr(
                lang,
                "Верхній центр • Зміна треку / BT",
                "Top centre • Track change / BT",
            )
        );
        let pock_sub = format!(
            "{}  •  {}",
            hk_pock,
            tr(
                lang,
                "Лівий край екрана • Drop Shelf",
                "Left screen edge • Drop Shelf"
            )
        );

        let cards: [(&str, &str, &str, bool); 5] = [
            (
                tr(
                    lang,
                    "Desktop 2.0 — Прозора шторка столу",
                    "Desktop 2.0 — Translucent Curtain",
                ),
                d2_sub.as_str(),
                tr(lang, "Відкрити", "Open"),
                self.suite_cfg.enable_desktop2,
            ),
            (
                tr(
                    lang,
                    "Aether Media Widget — Музичний плеєр",
                    "Aether Media Widget — Music Player",
                ),
                wid_sub.as_str(),
                tr(lang, "Показати", "Show"),
                self.suite_cfg.enable_widget,
            ),
            (
                tr(
                    lang,
                    "Aether Control Center — Панель керування",
                    "Aether Control Centre — Quick Panel",
                ),
                dash_sub.as_str(),
                tr(lang, "Відкрити", "Open"),
                self.suite_cfg.enable_dashboard,
            ),
            (
                tr(
                    lang,
                    "Aether Island — Динамічна капсула",
                    "Aether Island — Dynamic Pill",
                ),
                isl_sub.as_str(),
                tr(lang, "Активно", "Active"),
                self.suite_cfg.enable_island,
            ),
            (
                tr(
                    lang,
                    "Aether Pocket — Кишенька для файлів",
                    "Aether Pocket — Drop Shelf",
                ),
                pock_sub.as_str(),
                tr(lang, "Відкрити", "Open"),
                self.suite_cfg.enable_pocket,
            ),
        ];

        let mut y = r.y + self.s(50.0);
        let card_h = self.s(64.0);
        let f_name = Font::new("Segoe UI Semibold", 9.4);
        let f_sub = Font::new("Segoe UI", 7.8);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);

        for (i, &(title, sub, btn_lbl, enabled)) in cards.iter().enumerate() {
            let cr = RectI::new(r.x, y, r.width, card_h);
            self.draw_glass_card(g, cr, self.s(13.0));

            let alive = self.mod_alive[i];
            let dot_sz = self.s(9.0);
            let dot_r = RectI::new(
                cr.x + self.s(16.0),
                cr.y + self.s(15.0),
                dot_sz,
                dot_sz,
            );
            let dot_b = SolidBrush::new(if alive {
                Color::rgb(52, 211, 153)
            } else {
                Color::argb(90, 180, 175, 205)
            });
            g.fill_ellipse_i(&dot_b, dot_r);

            let tb = SolidBrush::new(Color::WHITE);
            g.draw_string(
                title,
                &f_name,
                &tb,
                RectF::new(
                    (cr.x + self.s(32.0)) as f32,
                    (cr.y + self.s(8.0)) as f32,
                    (cr.width - self.s(185.0)) as f32,
                    self.s(22.0) as f32,
                ),
                &sf_l,
            );

            let status_txt = if alive {
                tr(lang, "Активний", "Running")
            } else {
                tr(lang, "Зупинено", "Stopped")
            };
            let sb = SolidBrush::new(Color::rgb(168, 162, 198));
            g.draw_string(
                &format!("{}  •  {}", status_txt, sub),
                &f_sub,
                &sb,
                RectF::new(
                    (cr.x + self.s(32.0)) as f32,
                    (cr.y + self.s(31.0)) as f32,
                    (cr.width - self.s(185.0)) as f32,
                    self.s(22.0) as f32,
                ),
                &sf_l,
            );

            if i != 3 {
                let trig_r = RectI::new(
                    cr.right() - self.s(146.0),
                    cr.y + (cr.height - self.s(28.0)) / 2,
                    self.s(80.0),
                    self.s(28.0),
                );
                self.draw_pill_button(g, trig_r, HitId::TriggerModule(i), btn_lbl, false, false);
            }

            let sw_r = RectI::new(
                cr.right() - self.s(52.0),
                cr.y + (cr.height - self.s(20.0)) / 2,
                self.s(38.0),
                self.s(20.0),
            );
            self.draw_switch(g, sw_r, HitId::ToggleModule(i), enabled && alive);

            y += card_h + self.s(8.0);
        }

        // System integration & Multi-monitor + Single-Process card
        y += self.s(4.0);
        let sys_r = RectI::new(r.x, y, r.width, self.s(210.0));
        self.draw_glass_card(g, sys_r, self.s(13.0));

        self.draw_toggle_row(
            g,
            RectI::new(
                sys_r.x + self.s(14.0),
                sys_r.y + self.s(8.0),
                sys_r.width - self.s(28.0),
                self.s(34.0),
            ),
            "⚡  Автозапуск Aether Suite разом із Windows (тихий старт у треї)",
            self.autostart_on,
            HitId::ToggleAutostart,
        );
        self.draw_toggle_row(
            g,
            RectI::new(
                sys_r.x + self.s(14.0),
                sys_r.y + self.s(44.0),
                sys_r.width - self.s(28.0),
                self.s(34.0),
            ),
            &format!(
                "⌨  Глобальна гаряча клавіша Лаунчера ({})",
                format_hotkey(
                    self.suite_cfg.hotkey_launcher.mods,
                    self.suite_cfg.hotkey_launcher.vk
                )
            ),
            self.suite_cfg.launcher_hotkey_alt_a,
            HitId::ToggleLauncherHotkey,
        );
        self.draw_toggle_row(
            g,
            RectI::new(
                sys_r.x + self.s(14.0),
                sys_r.y + self.s(80.0),
                sys_r.width - self.s(28.0),
                self.s(34.0),
            ),
            "◈  Однопроцесний режим (Single-Process Mode — менше RAM)",
            self.suite_cfg.single_process_mode,
            HitId::ToggleSingleProcess,
        );

        // Target monitor selector row
        let mon_y = sys_r.y + self.s(120.0);
        let f_lbl = Font::new("Segoe UI", 8.9);
        let lb = SolidBrush::new(Color::rgb(235, 232, 246));
        g.draw_string(
            "▭  Цільовий монітор віджетів",
            &f_lbl,
            &lb,
            RectF::new(
                (sys_r.x + self.s(22.0)) as f32,
                mon_y as f32,
                self.s(220.0) as f32,
                self.s(30.0) as f32,
            ),
            &sf_l,
        );
        let mons = &self.cached_monitors;
        let mon_label = if self.suite_cfg.target_monitor < 0 {
            "Активний (за курсором)".to_string()
        } else if let Some(m) = mons.get(self.suite_cfg.target_monitor as usize) {
            if m.is_primary {
                format!("Монітор {} (Основний)", m.index + 1)
            } else {
                format!("Монітор {} ({}×{})", m.index + 1, m.bounds.width, m.bounds.height)
            }
        } else {
            "Монітор 1 (Основний)".to_string()
        };
        self.draw_pill_button(
            g,
            RectI::new(
                sys_r.right() - self.s(214.0),
                mon_y,
                self.s(200.0),
                self.s(30.0),
            ),
            HitId::CycleTargetMonitor,
            &mon_label,
            false,
            false,
        );

        let btn_y = sys_r.y + self.s(164.0);
        let half_w = (sys_r.width - self.s(38.0)) / 2;
        self.draw_pill_button(
            g,
            RectI::new(sys_r.x + self.s(14.0), btn_y, half_w, self.s(32.0)),
            HitId::CreateDesktopShortcut,
            "✦  Створити ярлик на Столі",
            true,
            false,
        );
        self.draw_pill_button(
            g,
            RectI::new(
                sys_r.x + self.s(24.0) + half_w,
                btn_y,
                half_w,
                self.s(32.0),
            ),
            HitId::ToggleWindowsIcons,
            "⊞  Сховати/показати іконки ОС",
            false,
            false,
        );

        // Acrylic Backdrop Blur card
        y += sys_r.height + self.s(10.0);
        let blur_h = if self.suite_cfg.acrylic_blur_enabled {
            self.s(108.0)
        } else {
            self.s(52.0)
        };
        let blur_r = RectI::new(r.x, y, r.width, blur_h);
        self.draw_glass_card(g, blur_r, self.s(13.0));
        self.draw_toggle_row(
            g,
            RectI::new(
                blur_r.x + self.s(14.0),
                blur_r.y + self.s(8.0),
                blur_r.width - self.s(28.0),
                self.s(36.0),
            ),
            "✨  Розмиття фону (Frosted Glass Blur)",
            self.suite_cfg.acrylic_blur_enabled,
            HitId::ToggleAcrylicBlur,
        );
        if self.suite_cfg.acrylic_blur_enabled {
            let blur_pct =
                (((self.suite_cfg.acrylic_blur_opacity as f64 / 220.0) * 100.0).round() as i32)
                    .clamp(0, 100);
            let track = self.draw_labeled_slider(
                g,
                RectI::new(
                    blur_r.x + self.s(18.0),
                    blur_r.y + self.s(48.0),
                    blur_r.width - self.s(36.0),
                    self.s(50.0),
                ),
                "Сила розмиття скла",
                blur_pct,
                HitId::AcrylicSlider,
            );
            if matches!(self.drag_slider, DragSlider::AcrylicOpacity(_)) {
                self.drag_slider = DragSlider::AcrylicOpacity(track);
            }
        }

        // Custom Hotkeys card (all 6 modules)
        y += blur_r.height + self.s(10.0);
        let hk_r = RectI::new(r.x, y, r.width, self.s(194.0));
        self.draw_glass_card(g, hk_r, self.s(13.0));
        let f_hdr = Font::new("Segoe UI Semibold", 9.0);
        let hb = SolidBrush::new(Color::WHITE);
        g.draw_string(
            tr(
                lang,
                "Гарячі клавіші для всіх модулів (натисни, щоб записати нову)",
                "Hotkeys for all modules (click to record a new shortcut)",
            ),
            &f_hdr,
            &hb,
            RectF::new(
                (hk_r.x + self.s(16.0)) as f32,
                (hk_r.y + self.s(10.0)) as f32,
                (hk_r.width - self.s(105.0)) as f32,
                self.s(22.0) as f32,
            ),
            &sf_l,
        );
        self.draw_pill_button(
            g,
            RectI::new(hk_r.right() - self.s(86.0), hk_r.y + self.s(8.0), self.s(72.0), self.s(24.0)),
            HitId::ResetHotkeys,
            tr(lang, "Скинути", "Reset"),
            false,
            false,
        );

        let hk_defs = [
            (0usize, tr(lang, "Лаунчер", "Launcher"), self.suite_cfg.hotkey_launcher),
            (1usize, "Desktop 2.0", self.suite_cfg.hotkey_desktop2),
            (2usize, tr(lang, "Медіа Віджет", "Media Widget"), self.suite_cfg.hotkey_widget),
            (3usize, tr(lang, "Control Center", "Control Centre"), self.suite_cfg.hotkey_dashboard),
            (4usize, "Aether Pocket", self.suite_cfg.hotkey_pocket),
            (5usize, "Aether Island", self.suite_cfg.hotkey_island),
        ];
        let cell_w = (hk_r.width - self.s(38.0)) / 2;
        for (idx, lbl, bind) in hk_defs {
            let col = (idx % 2) as i32;
            let row = (idx / 2) as i32;
            let cx = hk_r.x + self.s(14.0) + col * (cell_w + self.s(10.0));
            let cy = hk_r.y + self.s(42.0) + row * self.s(46.0);
            let is_rec = self.recording_hotkey == Some(idx);
            let btn_txt = if is_rec {
                tr(lang, "Натисни клавішу…", "Press a key…").to_string()
            } else {
                format!("{}:  {}", lbl, format_hotkey(bind.mods, bind.vk))
            };
            self.draw_pill_button(
                g,
                RectI::new(cx, cy, cell_w, self.s(36.0)),
                HitId::RecordHotkey(idx),
                &btn_txt,
                is_rec,
                false,
            );
        }

        // Profiles Export / Import card
        y += hk_r.height + self.s(10.0);
        let prof_r = RectI::new(r.x, y, r.width, self.s(84.0));
        self.draw_glass_card(g, prof_r, self.s(13.0));
        g.draw_string(
            tr(
                lang,
                "Профілі налаштувань (експорт / імпорт усіх конфігів в 1 клік)",
                "Settings Profiles (1-click export / import of all configs)",
            ),
            &f_hdr,
            &hb,
            RectF::new(
                (prof_r.x + self.s(16.0)) as f32,
                (prof_r.y + self.s(10.0)) as f32,
                (prof_r.width - self.s(32.0)) as f32,
                self.s(20.0) as f32,
            ),
            &sf_l,
        );
        let pb_w = (prof_r.width - self.s(38.0)) / 2;
        self.draw_pill_button(
            g,
            RectI::new(prof_r.x + self.s(14.0), prof_r.y + self.s(38.0), pb_w, self.s(32.0)),
            HitId::ExportProfile,
            tr(lang, "↗  Експорт профілю (.json)", "↗  Export Profile (.json)"),
            true,
            false,
        );
        self.draw_pill_button(
            g,
            RectI::new(
                prof_r.x + self.s(24.0) + pb_w,
                prof_r.y + self.s(38.0),
                pb_w,
                self.s(32.0),
            ),
            HitId::ImportProfile,
            tr(lang, "↙  Імпорт профілю (.json)", "↙  Import Profile (.json)"),
            false,
            false,
        );

        // Language (uk / en-GB) & GitHub Releases Auto-Updater card
        y += prof_r.height + self.s(10.0);
        let upd_r = RectI::new(r.x, y, r.width, self.s(118.0));
        self.draw_glass_card(g, upd_r, self.s(13.0));
        g.draw_string(
            tr(
                lang,
                "Мова інтерфейсу та автооновлення (GitHub Releases)",
                "Interface Language & Auto-Updater (GitHub Releases)",
            ),
            &f_hdr,
            &hb,
            RectF::new(
                (upd_r.x + self.s(16.0)) as f32,
                (upd_r.y + self.s(10.0)) as f32,
                (upd_r.width - self.s(32.0)) as f32,
                self.s(20.0) as f32,
            ),
            &sf_l,
        );
        let lang_lbl = format!("{}:  {}", tr(lang, "Мова", "Language"), lang.display_name());
        self.draw_pill_button(
            g,
            RectI::new(upd_r.x + self.s(14.0), upd_r.y + self.s(36.0), pb_w, self.s(32.0)),
            HitId::ToggleLanguage,
            &lang_lbl,
            false,
            false,
        );
        let has_newer = self.update_info.as_ref().map(|u| u.is_newer).unwrap_or(false);
        if has_newer {
            let tag = self
                .update_info
                .as_ref()
                .map(|u| u.tag_name.as_str())
                .unwrap_or("new");
            self.draw_pill_button(
                g,
                RectI::new(upd_r.x + self.s(24.0) + pb_w, upd_r.y + self.s(36.0), pb_w, self.s(32.0)),
                HitId::ApplyUpdate,
                &format!("↓  {} ({})", tr(lang, "Оновити зараз", "Update Now"), tag),
                true,
                false,
            );
        } else {
            self.draw_pill_button(
                g,
                RectI::new(upd_r.x + self.s(24.0) + pb_w, upd_r.y + self.s(36.0), pb_w, self.s(32.0)),
                HitId::CheckUpdate,
                if self.update_checking {
                    tr(lang, "Перевірка...", "Checking...")
                } else {
                    tr(lang, "↻  Перевірити оновлення", "↻  Check for Updates")
                },
                false,
                false,
            );
        }
        let st_line = if self.update_status.is_empty() {
            format!(
                "{}: v{}  •  github.com/domrobo/Widgets",
                tr(lang, "Поточна версія", "Current version"),
                APP_VERSION
            )
        } else {
            self.update_status.clone()
        };
        let sub_b = SolidBrush::new(Color::rgb(168, 162, 198));
        g.draw_string(
            &st_line,
            &f_sub,
            &sub_b,
            RectF::new(
                (upd_r.x + self.s(16.0)) as f32,
                (upd_r.y + self.s(78.0)) as f32,
                (upd_r.width - self.s(32.0)) as f32,
                self.s(24.0) as f32,
            ),
            &sf_l,
        );

        (upd_r.bottom() - r.y) + self.s(24.0)
    }

    // --- Tab 1: Desktop 2.0 Settings ---

    fn draw_tab_desktop2(&mut self, g: &Graphics, r: RectI) -> i32 {
        self.draw_section_heading(
            g,
            r.x,
            r.y,
            "Налаштування Desktop 2.0",
            "Усі зміни застосовуються миттєво. Виклик шторки: Alt + ~ або верхній край чистого столу.",
        );

        let mut y = r.y + self.s(54.0);
        let c1 = RectI::new(r.x, y, r.width, self.s(178.0));
        self.draw_glass_card(g, c1, self.s(14.0));

        // Opacity slider
        let pct = (((1.0 - (self.veil_cfg.backdrop_alpha as f64 / 245.0)) * 100.0).round() as i32)
            .clamp(0, 100);
        let track = self.draw_labeled_slider(
            g,
            RectI::new(
                c1.x + self.s(16.0),
                c1.y + self.s(12.0),
                c1.width - self.s(32.0),
                self.s(52.0),
            ),
            "Прозорість фону шторки",
            pct,
            HitId::D2Slider,
        );
        if matches!(self.drag_slider, DragSlider::D2Backdrop(_)) {
            self.drag_slider = DragSlider::D2Backdrop(track);
        }

        // Grid vs Free mode
        let f_lbl = Font::new("Segoe UI", 9.0);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, false);
        let lb = SolidBrush::new(Color::rgb(226, 222, 242));
        let row2_y = c1.y + self.s(74.0);
        g.draw_string(
            "Режим розташування іконок",
            &f_lbl,
            &lb,
            RectF::new(
                (c1.x + self.s(16.0)) as f32,
                row2_y as f32,
                self.s(210.0) as f32,
                self.s(32.0) as f32,
            ),
            &sf_l,
        );

        let seg_w = self.s(108.0);
        let r_grid = RectI::new(
            c1.right() - self.s(16.0) - seg_w * 2 - self.s(8.0),
            row2_y,
            seg_w,
            self.s(32.0),
        );
        let r_free = RectI::new(r_grid.right() + self.s(8.0), row2_y, seg_w, self.s(32.0));
        self.draw_pill_button(
            g,
            r_grid,
            HitId::D2GridMode(true),
            "▦  Сітка",
            self.veil_cfg.grid_snap_mode,
            false,
        );
        self.draw_pill_button(
            g,
            r_free,
            HitId::D2GridMode(false),
            "✦  Вільно",
            !self.veil_cfg.grid_snap_mode,
            false,
        );

        // Glass tint swatches
        let row3_y = c1.y + self.s(122.0);
        g.draw_string(
            "Відтінок димчастого скла",
            &f_lbl,
            &lb,
            RectF::new(
                (c1.x + self.s(16.0)) as f32,
                row3_y as f32,
                self.s(220.0) as f32,
                self.s(34.0) as f32,
            ),
            &sf_l,
        );
        let tints = [
            (0, Color::rgb(34, 38, 56), "Обсидіан"),
            (2, Color::rgb(128, 72, 118), "Аметист"),
            (3, Color::rgb(28, 86, 132), "Сапфір"),
        ];
        let chip_w = self.s(90.0);
        for (k, &(tid, col, name)) in tints.iter().enumerate() {
            let cr = RectI::new(
                c1.right() - self.s(16.0) - (3 - k as i32) * chip_w - (2 - k as i32) * self.s(8.0),
                row3_y + self.s(2.0),
                chip_w,
                self.s(30.0),
            );
            self.push_hit(HitId::D2Swatch(tid), cr);
            let active = self.veil_cfg.glass_tint_index == tid;
            let hov = self.hover_hit == Some(HitId::D2Swatch(tid));
            if let Some(p) = GraphicsPath::round_rect(cr, self.s(8.0)) {
                let b = SolidBrush::new(if active {
                    Color::argb(55, 245, 169, 66)
                } else if hov {
                    Color::argb(32, 255, 255, 255)
                } else {
                    Color::argb(20, 255, 255, 255)
                });
                let pen = Pen::new(
                    if active {
                        Color::rgb(245, 169, 66)
                    } else {
                        Color::argb(55, 210, 195, 255)
                    },
                    if active { 1.4 } else { 1.0 },
                );
                g.fill_path(&b, &p);
                g.draw_path(&pen, &p);
            }
            let dot = SolidBrush::new(col);
            let dsz = self.s(12.0);
            g.fill_ellipse_i(
                &dot,
                RectI::new(cr.x + self.s(9.0), cr.y + (cr.height - dsz) / 2, dsz, dsz),
            );
            let f_sm = Font::new("Segoe UI Semibold", 8.0);
            let tb = SolidBrush::new(Color::WHITE);
            g.draw_string(
                name,
                &f_sm,
                &tb,
                RectF::new(
                    (cr.x + self.s(26.0)) as f32,
                    cr.y as f32,
                    (cr.width - self.s(28.0)) as f32,
                    cr.height as f32,
                ),
                &sf_l,
            );
        }

        // Behavior toggles card
        y += c1.height + self.s(12.0);
        let c2 = RectI::new(r.x, y, r.width, self.s(92.0));
        self.draw_glass_card(g, c2, self.s(14.0));
        self.draw_toggle_row(
            g,
            RectI::new(
                c2.x + self.s(16.0),
                c2.y + self.s(8.0),
                c2.width - self.s(32.0),
                self.s(36.0),
            ),
            "▔  Показувати верхню сенсорну плашку на чистому робочому столі",
            self.veil_cfg.top_edge_trigger_enabled,
            HitId::D2ToggleTopBar,
        );
        self.draw_toggle_row(
            g,
            RectI::new(
                c2.x + self.s(16.0),
                c2.y + self.s(48.0),
                c2.width - self.s(32.0),
                self.s(36.0),
            ),
            "◉  Відкривати іконки та папки одним кліком миші",
            self.veil_cfg.single_click_launch,
            HitId::D2ToggleSingleClick,
        );

        // Layout action buttons
        y += c2.height + self.s(14.0);
        let bw = (r.width - self.s(20.0)) / 3;
        self.draw_pill_button(
            g,
            RectI::new(r.x, y, bw, self.s(36.0)),
            HitId::D2RestoreBaseline,
            "↩  Базові місця",
            true,
            false,
        );
        self.draw_pill_button(
            g,
            RectI::new(r.x + bw + self.s(10.0), y, bw, self.s(36.0)),
            HitId::D2SaveBaseline,
            "◈  Запам'ятати",
            false,
            false,
        );
        self.draw_pill_button(
            g,
            RectI::new(
                r.x + (bw + self.s(10.0)) * 2,
                y,
                r.width - (bw + self.s(10.0)) * 2,
                self.s(36.0),
            ),
            HitId::D2ResyncExplorer,
            "↻  Оновити з ОС",
            false,
            false,
        );
        (y + self.s(36.0) - r.y) + self.s(20.0)
    }

    // --- Tab 2: Media Widget Settings ---

    fn draw_tab_widget(&mut self, g: &Graphics, r: RectI) -> i32 {
        self.draw_section_heading(
            g,
            r.x,
            r.y,
            "Налаштування Aether Media Widget",
            "Liquid Glass плеєр автоматично підхоплює Spotify, YouTube Music, браузери й Telegram.",
        );

        let mut y = r.y + self.s(54.0);
        let c1 = RectI::new(r.x, y, r.width, self.s(172.0));
        self.draw_glass_card(g, c1, self.s(14.0));

        let pct = ((((self.widget_cfg.card_alpha - 30) as f64 / 200.0) * 100.0).round() as i32)
            .clamp(0, 100);
        let track = self.draw_labeled_slider(
            g,
            RectI::new(
                c1.x + self.s(16.0),
                c1.y + self.s(12.0),
                c1.width - self.s(32.0),
                self.s(52.0),
            ),
            "Щільність скла музичної картки",
            pct,
            HitId::WidSlider,
        );
        if matches!(self.drag_slider, DragSlider::WidgetDensity(_)) {
            self.drag_slider = DragSlider::WidgetDensity(track);
        }

        self.draw_toggle_row(
            g,
            RectI::new(
                c1.x + self.s(16.0),
                c1.y + self.s(76.0),
                c1.width - self.s(32.0),
                self.s(38.0),
            ),
            "▤  Компактний міні-режим плеєра",
            self.widget_cfg.compact_mode,
            HitId::WidToggleCompact,
        );
        self.draw_toggle_row(
            g,
            RectI::new(
                c1.x + self.s(16.0),
                c1.y + self.s(118.0),
                c1.width - self.s(32.0),
                self.s(38.0),
            ),
            "◈  Закріпити поверх усіх вікон (інакше — тільки на чистому столі)",
            self.widget_cfg.always_on_top,
            HitId::WidToggleAlwaysOnTop,
        );

        y += c1.height + self.s(16.0);
        let half_w = (r.width - self.s(12.0)) / 2;
        self.draw_pill_button(
            g,
            RectI::new(r.x, y, half_w, self.s(38.0)),
            HitId::WidResetPos,
            "⌖  Скинути позицію в правий кут",
            true,
            false,
        );
        self.draw_pill_button(
            g,
            RectI::new(r.x + half_w + self.s(12.0), y, half_w, self.s(38.0)),
            HitId::WidToggleShow,
            "◎  Показати / Сховати",
            false,
            false,
        );
        (y + self.s(38.0) - r.y) + self.s(20.0)
    }

    // --- Tab 3: Control Center & Visual Themes ---

    fn draw_tab_dashboard(&mut self, g: &Graphics, r: RectI) -> i32 {
        self.draw_section_heading(
            g,
            r.x,
            r.y,
            "Control Center та Оформлення системи",
            "Обери живу тему панелі керування (Alt + S) або застосуй фірмовий стиль для VS Code.",
        );

        let (auto_swatch1, auto_swatch2) = self.cached_auto_swatches;

        let themes: [(&str, &str, Color); 6] = [
            (
                "Авто (шпалери)",
                "Адаптивна з Wallpaper Engine",
                auto_swatch1,
            ),
            (
                "Liquid Glass",
                "Прозора кришталева лінза",
                Color::rgb(224, 240, 255),
            ),
            (
                "Aether Eclipse",
                "Бурштиново-фіолетове затемнення",
                Color::rgb(245, 169, 66),
            ),
            (
                "Misty Forest",
                "Смарагдовий туманний ліс",
                Color::rgb(110, 205, 152),
            ),
            (
                "Catppuccin Mocha",
                "М'яка пастельна класика",
                Color::rgb(203, 166, 247),
            ),
            (
                "Tokyo Night",
                "Неонова нічна палітра",
                Color::rgb(122, 162, 247),
            ),
        ];

        let mut y = r.y + self.s(52.0);
        let gap = self.s(10.0);
        let col_w = (r.width - gap) / 2;
        let row_h = self.s(56.0);

        let f_t = Font::new("Segoe UI Semibold", 9.0);
        let f_s = Font::new("Segoe UI", 7.6);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);

        for (i, &(name, desc, swatch)) in themes.iter().enumerate() {
            let col = (i % 2) as i32;
            let row = (i / 2) as i32;
            let tr = RectI::new(
                r.x + col * (col_w + gap),
                y + row * (row_h + gap),
                col_w,
                row_h,
            );
            self.push_hit(HitId::DashSelectTheme(i), tr);

            let active = self.dash_cfg.theme_index == i;
            let hov = self.hover_hit == Some(HitId::DashSelectTheme(i));

            if let Some(p) = GraphicsPath::round_rect(tr, self.s(12.0)) {
                if active && i == 0 {
                    let bg = LinearGradientBrush::new_i(
                        PointI::new(tr.x, tr.y),
                        PointI::new(tr.right(), tr.bottom()),
                        SuiteTheme::with_alpha(auto_swatch1, 56),
                        SuiteTheme::with_alpha(auto_swatch2, 42),
                    );
                    let pen_g = LinearGradientBrush::new_i(
                        PointI::new(tr.x, tr.y),
                        PointI::new(tr.right(), tr.bottom()),
                        auto_swatch1,
                        auto_swatch2,
                    );
                    let pen = Pen::from_brush(&pen_g, 1.6);
                    g.fill_path(&bg, &p);
                    g.draw_path(&pen, &p);
                } else {
                    let bg = SolidBrush::new(if active {
                        Color::argb(46, swatch.r(), swatch.g(), swatch.b())
                    } else if hov {
                        Color::argb(30, 255, 255, 255)
                    } else {
                        Color::argb(18, 210, 198, 255)
                    });
                    let pen = Pen::new(
                        if active {
                            swatch
                        } else {
                            Color::argb(48, 210, 198, 255)
                        },
                        if active { 1.6 } else { 1.0 },
                    );
                    g.fill_path(&bg, &p);
                    g.draw_path(&pen, &p);
                }
            }

            let orb_d = self.s(22.0);
            let orb_r = RectI::new(
                tr.x + self.s(14.0),
                tr.y + (tr.height - orb_d) / 2,
                orb_d,
                orb_d,
            );
            if i == 0 {
                let ob = LinearGradientBrush::new_i(
                    PointI::new(orb_r.x, orb_r.y),
                    PointI::new(orb_r.right(), orb_r.bottom()),
                    auto_swatch1,
                    auto_swatch2,
                );
                g.fill_ellipse_i(&ob, orb_r);
            } else {
                let ob = SolidBrush::new(swatch);
                g.fill_ellipse_i(&ob, orb_r);
            }
            let open = Pen::new(Color::argb(180, 255, 255, 255), 1.2);
            g.draw_ellipse_i(&open, orb_r);

            let tb = SolidBrush::new(Color::WHITE);
            let sb = SolidBrush::new(Color::rgb(175, 168, 204));
            g.draw_string(
                name,
                &f_t,
                &tb,
                RectF::new(
                    (orb_r.right() + self.s(11.0)) as f32,
                    (tr.y + self.s(7.0)) as f32,
                    (tr.width - self.s(54.0)) as f32,
                    self.s(20.0) as f32,
                ),
                &sf_l,
            );
            g.draw_string(
                desc,
                &f_s,
                &sb,
                RectF::new(
                    (orb_r.right() + self.s(11.0)) as f32,
                    (tr.y + self.s(28.0)) as f32,
                    (tr.width - self.s(54.0)) as f32,
                    self.s(18.0) as f32,
                ),
                &sf_l,
            );
        }

        // Weather city selector card (Open-Meteo)
        y += 3 * (row_h + gap) + self.s(6.0);
        let w_r = RectI::new(r.x, y, r.width, self.s(82.0));
        self.draw_glass_card(g, w_r, self.s(13.0));
        let lbl_b = SolidBrush::new(Color::rgb(228, 224, 244));
        g.draw_string(
            "Місто для погоди Open-Meteo (залиш порожнім для автовизначення по IP):",
            &f_s,
            &lbl_b,
            RectF::new(
                (w_r.x + self.s(14.0)) as f32,
                (w_r.y + self.s(8.0)) as f32,
                (w_r.width - self.s(28.0)) as f32,
                self.s(20.0) as f32,
            ),
            &sf_l,
        );
        let btn_save_w = self.s(92.0);
        let btn_auto_w = self.s(74.0);
        let inp_w = w_r.width - self.s(44.0) - btn_save_w - btn_auto_w;
        let inp_r = RectI::new(w_r.x + self.s(14.0), w_r.y + self.s(36.0), inp_w, self.s(32.0));
        self.push_hit(HitId::DashEditCity, inp_r);
        if let Some(ip) = GraphicsPath::round_rect(inp_r, self.s(8.0)) {
            let ib = SolidBrush::new(if self.editing_city {
                Color::argb(235, 16, 14, 28)
            } else {
                Color::argb(175, 10, 9, 18)
            });
            let ipen = Pen::new(
                if self.editing_city {
                    Color::rgb(245, 179, 82)
                } else {
                    Color::argb(72, 210, 198, 255)
                },
                if self.editing_city { 1.5 } else { 1.0 },
            );
            g.fill_path(&ib, &ip);
            g.draw_path(&ipen, &ip);
        }
        let f_inp = Font::new("Segoe UI", 8.8);
        let shown_city = if self.editing_city {
            format!("{}│", self.city_input_buf)
        } else if self.dash_cfg.weather_city.is_empty() {
            "Автовизначення за IP (натисни, щоб ввести місто)".to_string()
        } else {
            self.dash_cfg.weather_city.clone()
        };
        let inp_col = SolidBrush::new(
            if self.editing_city || !self.dash_cfg.weather_city.is_empty() {
                Color::WHITE
            } else {
                Color::rgb(148, 142, 176)
            },
        );
        g.draw_string(
            &shown_city,
            &f_inp,
            &inp_col,
            RectF::new(
                (inp_r.x + self.s(10.0)) as f32,
                inp_r.y as f32,
                (inp_r.width - self.s(20.0)) as f32,
                inp_r.height as f32,
            ),
            &sf_l,
        );
        self.draw_pill_button(
            g,
            RectI::new(inp_r.right() + self.s(8.0), inp_r.y, btn_save_w, self.s(32.0)),
            HitId::DashSaveCity,
            "✓ Зберегти",
            true,
            false,
        );
        self.draw_pill_button(
            g,
            RectI::new(
                inp_r.right() + self.s(16.0) + btn_save_w,
                inp_r.y,
                btn_auto_w,
                self.s(32.0),
            ),
            HitId::DashClearCity,
            "Авто IP",
            false,
            false,
        );

        // VS Code & Wallpaper extras card
        y += w_r.height + self.s(10.0);
        let ex_r = RectI::new(r.x, y, r.width, self.s(108.0));
        self.draw_glass_card(g, ex_r, self.s(13.0));

        g.draw_string(
            "Швидке застосування пресетів VS Code (з автобекапом settings.json):",
            &f_s,
            &lbl_b,
            RectF::new(
                (ex_r.x + self.s(14.0)) as f32,
                (ex_r.y + self.s(8.0)) as f32,
                (ex_r.width - self.s(28.0)) as f32,
                self.s(20.0) as f32,
            ),
            &sf_l,
        );

        let bw = (ex_r.width - self.s(44.0)) / 3;
        let by = ex_r.y + self.s(32.0);
        self.draw_pill_button(
            g,
            RectI::new(ex_r.x + self.s(14.0), by, bw, self.s(30.0)),
            HitId::ApplyVsCode("aether_eclipse"),
            "Aether Eclipse",
            true,
            false,
        );
        self.draw_pill_button(
            g,
            RectI::new(ex_r.x + self.s(22.0) + bw, by, bw, self.s(30.0)),
            HitId::ApplyVsCode("tokyo_night"),
            "Tokyo Night",
            false,
            false,
        );
        self.draw_pill_button(
            g,
            RectI::new(ex_r.x + self.s(30.0) + bw * 2, by, bw, self.s(30.0)),
            HitId::ApplyVsCode("catppuccin_mocha"),
            "Catppuccin",
            false,
            false,
        );

        self.draw_pill_button(
            g,
            RectI::new(
                ex_r.x + self.s(14.0),
                ex_r.y + self.s(69.0),
                ex_r.width - self.s(28.0),
                self.s(29.0),
            ),
            HitId::OpenWallpaperFolder,
            tr(
                self.lang(),
                "▤  Відкрити папку інтерактивних WebGL-шпалер Aether Nocturne",
                "▤  Open Aether Nocturne WebGL Wallpaper Folder",
            ),
            false,
            false,
        );

        // Ecosystem Palette Synchronisation card
        let lang = self.lang();
        y += ex_r.height + self.s(10.0);
        let eco_r = RectI::new(r.x, y, r.width, self.s(146.0));
        self.draw_glass_card(g, eco_r, self.s(13.0));
        let f_hdr = Font::new("Segoe UI Semibold", 8.8);
        let hb = SolidBrush::new(Color::rgb(236, 232, 248));
        g.draw_string(
            tr(
                lang,
                "Повна синхронізація палітри зі шпалерами Wallpaper Engine:",
                "Full Ecosystem Palette Synchronisation with Wallpaper Engine:",
            ),
            &f_hdr,
            &hb,
            RectF::new(
                (eco_r.x + self.s(14.0)) as f32,
                (eco_r.y + self.s(8.0)) as f32,
                (eco_r.width - self.s(28.0)) as f32,
                self.s(20.0) as f32,
            ),
            &sf_l,
        );
        self.draw_toggle_row(
            g,
            RectI::new(eco_r.x + self.s(14.0), eco_r.y + self.s(32.0), eco_r.width - self.s(28.0), self.s(34.0)),
            tr(lang, "Системний акцентний колір Windows 11 (DWM)", "Windows 11 System Accent Colour (DWM)"),
            self.suite_cfg.sync_windows_accent,
            HitId::ToggleSyncWinAccent,
        );
        self.draw_toggle_row(
            g,
            RectI::new(eco_r.x + self.s(14.0), eco_r.y + self.s(68.0), eco_r.width - self.s(28.0), self.s(34.0)),
            tr(lang, "Кольорова схема Windows Terminal (Aether Sync)", "Windows Terminal Colour Scheme (Aether Sync)"),
            self.suite_cfg.sync_terminal_palette,
            HitId::ToggleSyncTerminal,
        );
        self.draw_toggle_row(
            g,
            RectI::new(eco_r.x + self.s(14.0), eco_r.y + self.s(104.0), eco_r.width - self.s(28.0), self.s(34.0)),
            tr(lang, "Акцентна підсвітка VS Code (workbench.colorCustomizations)", "VS Code Accent Highlights (workbench.colorCustomizations)"),
            self.suite_cfg.sync_vscode_palette,
            HitId::ToggleSyncVsCode,
        );

        // Control Center Block Builder card (toggle visibility & reorder ↑/↓)
        y += eco_r.height + self.s(10.0);
        let blk_count = self.dash_cfg.blocks.len() as i32;
        let row_h_b = self.s(32.0);
        let bld_h = self.s(76.0) + blk_count * row_h_b;
        let bld_r = RectI::new(r.x, y, r.width, bld_h);
        self.draw_glass_card(g, bld_r, self.s(13.0));
        g.draw_string(
            tr(
                lang,
                "Конструктор блоків Control Center (порядок ↑/↓ та видимість):",
                "Control Centre Block Builder (order ↑/↓ & visibility):",
            ),
            &f_hdr,
            &hb,
            RectF::new(
                (bld_r.x + self.s(14.0)) as f32,
                (bld_r.y + self.s(8.0)) as f32,
                (bld_r.width - self.s(28.0)) as f32,
                self.s(20.0) as f32,
            ),
            &sf_l,
        );
        self.draw_toggle_row(
            g,
            RectI::new(bld_r.x + self.s(14.0), bld_r.y + self.s(32.0), bld_r.width - self.s(28.0), self.s(34.0)),
            tr(lang, "Погода в заголовку панелі (Open-Meteo)", "Header Weather Pill (Open-Meteo)"),
            self.dash_cfg.show_weather_pill,
            HitId::DashToggleWeatherPill,
        );

        let f_blk = Font::new("Segoe UI", 8.6);
        let blk_tb = SolidBrush::new(Color::rgb(232, 228, 246));
        let mut by_row = bld_r.y + self.s(70.0);
        let blocks_snap = self.dash_cfg.blocks.clone();
        for (i, blk) in blocks_snap.iter().enumerate() {
            let rr = RectI::new(bld_r.x + self.s(14.0), by_row, bld_r.width - self.s(28.0), row_h_b - self.s(3.0));
            let title = dash_block_title(lang, &blk.id);
            g.draw_string(
                &format!("{}.  {}", i + 1, title),
                &f_blk,
                &blk_tb,
                RectF::new(
                    (rr.x + self.s(8.0)) as f32,
                    rr.y as f32,
                    (rr.width - self.s(128.0)) as f32,
                    rr.height as f32,
                ),
                &sf_l,
            );
            let up_r = RectI::new(rr.right() - self.s(112.0), rr.y + self.s(2.0), self.s(26.0), rr.height - self.s(4.0));
            let dn_r = RectI::new(rr.right() - self.s(82.0), rr.y + self.s(2.0), self.s(26.0), rr.height - self.s(4.0));
            self.draw_pill_button(g, up_r, HitId::DashMoveBlock(i, -1), "↑", false, false);
            self.draw_pill_button(g, dn_r, HitId::DashMoveBlock(i, 1), "↓", false, false);
            let sw_r = RectI::new(rr.right() - self.s(44.0), rr.y + (rr.height - self.s(18.0)) / 2, self.s(36.0), self.s(18.0));
            self.draw_switch(g, sw_r, HitId::DashToggleBlock(i), blk.enabled);
            by_row += row_h_b;
        }

        (bld_r.bottom() - r.y) + self.s(24.0)
    }

    // --- Reusable UI Components ---

    fn draw_section_heading(&self, g: &Graphics, x: i32, y: i32, title: &str, subtitle: &str) {
        let f_h = Font::new("Segoe UI Semibold", 12.0);
        let f_s = Font::new("Segoe UI", 8.3);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);
        let tb = SolidBrush::new(Color::WHITE);
        let sb = SolidBrush::new(Color::rgb(172, 165, 202));
        g.draw_string(
            title,
            &f_h,
            &tb,
            RectF::new(x as f32, y as f32, self.s(500.0) as f32, self.s(24.0) as f32),
            &sf_l,
        );
        g.draw_string(
            subtitle,
            &f_s,
            &sb,
            RectF::new(
                x as f32,
                (y + self.s(24.0)) as f32,
                self.s(510.0) as f32,
                self.s(18.0) as f32,
            ),
            &sf_l,
        );
    }

    fn draw_glass_card(&self, g: &Graphics, r: RectI, rad: i32) {
        if let Some(p) = GraphicsPath::round_rect(r, rad) {
            let bg = LinearGradientBrush::new_i(
                PointI::new(r.x, r.y),
                PointI::new(r.x, r.bottom()),
                SuiteTheme::with_alpha(self.theme.sub_top, 36),
                SuiteTheme::with_alpha(self.theme.sub_bot, 16),
            );
            let pen = Pen::new(SuiteTheme::with_alpha(self.theme.sub_rim, 58), 1.0);
            g.fill_path(&bg, &p);
            g.draw_path(&pen, &p);
        }
    }

    fn draw_pill_button(
        &mut self,
        g: &Graphics,
        r: RectI,
        id: HitId,
        label: &str,
        accent: bool,
        danger: bool,
    ) {
        self.push_hit(id, r);
        let hov = self.hover_hit == Some(id);

        if let Some(p) = GraphicsPath::round_rect(r, self.s(9.0)) {
            let bg_col = if danger {
                if hov {
                    Color::argb(72, 244, 63, 94)
                } else {
                    Color::argb(32, 244, 63, 94)
                }
            } else if accent {
                SuiteTheme::with_alpha(self.theme.accent1, if hov { 95 } else { 58 })
            } else if hov {
                Color::argb(46, 255, 255, 255)
            } else {
                SuiteTheme::with_alpha(self.theme.sub_top, 26)
            };

            let rim_col = if danger {
                Color::argb(135, 251, 113, 133)
            } else if accent {
                SuiteTheme::with_alpha(self.theme.accent1, 170)
            } else {
                SuiteTheme::with_alpha(self.theme.sub_rim, 72)
            };

            let b = SolidBrush::new(bg_col);
            let pen = Pen::new(rim_col, 1.0);
            g.fill_path(&b, &p);
            g.draw_path(&pen, &p);
        }

        let f = Font::new("Segoe UI Semibold", 8.4);
        let sf = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, true);
        let txt_col = if danger {
            Color::rgb(253, 164, 175)
        } else if accent {
            self.theme.accent2
        } else {
            self.theme.text_main
        };
        let tb = SolidBrush::new(txt_col);
        g.draw_string(label, &f, &tb, RectF::from_rect(r), &sf);
    }

    fn draw_switch(&mut self, g: &Graphics, r: RectI, id: HitId, on: bool) {
        self.push_hit(id, r);
        let t = self.anim.toggle_progress(id, on);
        let off_track = SuiteTheme::with_alpha(self.theme.sub_rim, 62);
        let track_col = lerp_color(off_track, self.theme.accent1, t);
        if let Some(p) = GraphicsPath::round_rect(r, r.height / 2) {
            let b = SolidBrush::new(track_col);
            g.fill_path(&b, &p);
        }
        let kd = r.height - self.s(4.0);
        let x_off = (r.x + self.s(2.0)) as f32;
        let x_on = (r.right() - kd - self.s(2.0)) as f32;
        let kx = (x_off + (x_on - x_off) * t).round() as i32;
        let knob_col = lerp_color(
            self.theme.text_main,
            SuiteTheme::with_alpha(self.theme.bg_bot, 255),
            t,
        );
        let kb = SolidBrush::new(knob_col);
        g.fill_ellipse_i(&kb, RectI::new(kx, r.y + self.s(2.0), kd, kd));
    }

    fn draw_toggle_row(&mut self, g: &Graphics, r: RectI, label: &str, on: bool, id: HitId) {
        self.push_hit(id, r);
        if self.hover_hit == Some(id) {
            if let Some(hp) = GraphicsPath::round_rect(r, self.s(8.0)) {
                let hb = SolidBrush::new(Color::argb(18, 255, 255, 255));
                g.fill_path(&hb, &hp);
            }
        }
        let f = Font::new("Segoe UI", 8.9);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);
        let tb = SolidBrush::new(Color::rgb(235, 232, 246));
        g.draw_string(
            label,
            &f,
            &tb,
            RectF::new(
                (r.x + self.s(8.0)) as f32,
                r.y as f32,
                (r.width - self.s(62.0)) as f32,
                r.height as f32,
            ),
            &sf_l,
        );

        let sw_w = self.s(36.0);
        let sw_h = self.s(19.0);
        let sw_r = RectI::new(
            r.right() - self.s(8.0) - sw_w,
            r.y + (r.height - sw_h) / 2,
            sw_w,
            sw_h,
        );
        let t = self.anim.toggle_progress(id, on);
        let off_track = SuiteTheme::with_alpha(self.theme.sub_rim, 62);
        let track_col = lerp_color(off_track, self.theme.accent1, t);
        if let Some(p) = GraphicsPath::round_rect(sw_r, sw_h / 2) {
            let b = SolidBrush::new(track_col);
            g.fill_path(&b, &p);
        }
        let kd = sw_h - self.s(4.0);
        let x_off = (sw_r.x + self.s(2.0)) as f32;
        let x_on = (sw_r.right() - kd - self.s(2.0)) as f32;
        let kx = (x_off + (x_on - x_off) * t).round() as i32;
        let knob_col = lerp_color(
            self.theme.text_main,
            SuiteTheme::with_alpha(self.theme.bg_bot, 255),
            t,
        );
        let kb = SolidBrush::new(knob_col);
        g.fill_ellipse_i(&kb, RectI::new(kx, sw_r.y + self.s(2.0), kd, kd));
    }

    fn draw_labeled_slider(
        &mut self,
        g: &Graphics,
        r: RectI,
        label: &str,
        pct: i32,
        id: HitId,
    ) -> RectI {
        let f_b = Font::new("Segoe UI Semibold", 9.0);
        let f_v = Font::new("Segoe UI Semibold", 8.2);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, false);
        let sf_r = StringFormat::new(STRING_ALIGN_FAR, STRING_ALIGN_CENTER, true, false);

        let tb = SolidBrush::new(self.theme.text_main);
        let vb = SolidBrush::new(self.theme.accent2);
        g.draw_string(
            label,
            &f_b,
            &tb,
            RectF::new(
                r.x as f32,
                r.y as f32,
                (r.width - self.s(64.0)) as f32,
                self.s(20.0) as f32,
            ),
            &sf_l,
        );
        g.draw_string(
            &format!("{}%", pct),
            &f_v,
            &vb,
            RectF::new(
                (r.right() - self.s(56.0)) as f32,
                r.y as f32,
                self.s(56.0) as f32,
                self.s(20.0) as f32,
            ),
            &sf_r,
        );

        let th = self.s(7.0);
        let ty = r.y + self.s(32.0);
        let track = RectI::new(r.x, ty, r.width, th);
        let hit_rect = RectI::new(
            track.x - self.s(6.0),
            ty - self.s(10.0),
            track.width + self.s(12.0),
            th + self.s(20.0),
        );
        self.push_hit(id, hit_rect);

        if let Some(tp) = GraphicsPath::round_rect(track, th / 2) {
            let tr_b = SolidBrush::new(Color::argb(50, 210, 195, 255));
            g.fill_path(&tr_b, &tp);
        }

        let fw = ((track.width as f64 * (pct as f64 / 100.0)).round() as i32).max(th);
        if let Some(fp) = GraphicsPath::round_rect(RectI::new(track.x, ty, fw, th), th / 2) {
            let fb = LinearGradientBrush::new_i(
                PointI::new(track.x, ty),
                PointI::new(track.right(), ty),
                self.theme.accent1,
                self.theme.accent2,
            );
            g.fill_path(&fb, &fp);
        }

        let td = self.s(15.0);
        let tx = track.x + (((track.width - td) as f64 * (pct as f64 / 100.0)).round() as i32);
        let thumb = RectI::new(tx, ty + (th - td) / 2, td, td);
        let th_b = SolidBrush::new(Color::WHITE);
        let th_p = Pen::new(self.theme.accent1, 1.8);
        g.fill_ellipse_i(&th_b, thumb);
        g.draw_ellipse_i(&th_p, thumb);

        track
    }
}
