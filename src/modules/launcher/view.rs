//! Discord / Antigravity-inspired layered matte GDI+ renderer for Aether Suite Launcher.
//! Fully synchronized with the active `SuiteTheme` / adaptive wallpaper palette while preserving
//! clean flat elevation surfaces, hairline dividers, modern switches, and `<kbd>` hotkey chips.

use crate::ecosystem::APP_VERSION;
use crate::gdip::{
    Color, Font, Graphics, GraphicsPath, LayeredSurface, LinearGradientBrush, Pen, PointF, PointI,
    RectF, RectI, SolidBrush, StringFormat, COMBINE_MODE_INTERSECT, COMBINE_MODE_REPLACE,
    STRING_ALIGN_CENTER, STRING_ALIGN_NEAR,
};
use crate::i18n::{dash_block_title, tr, Lang};
use crate::theme::SuiteTheme;
use crate::ui_icons::{draw_line_icon, LineIcon};
use crate::win_utils::{format_hotkey, scale};

use super::anim::lerp_color;
use super::model::{DragSlider, HitId};
use super::window::{LauncherApp, LauncherShellKey};

/// Theme-synchronized matte surface palette with clean hairlines and unslop elevation steps.
#[derive(Clone, Copy)]
struct LauncherPalette {
    sidebar_bg: Color,
    content_bg: Color,
    card_bg: Color,
    card_border: Color,
    control_bg: Color,
    control_hover: Color,
    control_border: Color,
    input_bg: Color,
    divider: Color,
    outer_border: Color,
    accent: Color,
    accent_soft: Color,
    primary_btn_bg: Color,
    primary_btn_hover: Color,
    primary_btn_fg: Color,
    text_primary: Color,
    text_secondary: Color,
    text_muted: Color,
    switch_off: Color,
    online_dot: Color,
    offline_dot: Color,
    danger_bg: Color,
    danger_hover: Color,
    danger_border: Color,
    danger_fg: Color,
}

impl LauncherPalette {
    /// `surface_mode`: `0` = Opaque (solid), `1` = Translucent, `2` = Frosted Blur.
    /// In translucent / blur modes, the sidebar and inner module/settings cards are intentionally
    /// less transparent than the outer content canvas so text & controls stay crisp and legible.
    fn from_theme(th: &SuiteTheme, surface_mode: u8) -> Self {
        let lift = |c: Color, delta: i32, alpha: u8| -> Color {
            Color::argb(
                alpha,
                (c.r() as i32 + delta).clamp(0, 255) as u8,
                (c.g() as i32 + delta).clamp(0, 255) as u8,
                (c.b() as i32 + delta).clamp(0, 255) as u8,
            )
        };
        let mix = |a: Color, b: Color, t: f32, alpha: u8| -> Color {
            let c = lerp_color(a, b, t);
            Color::argb(alpha, c.r(), c.g(), c.b())
        };

        // Anchor matte surfaces to calm charcoal lightness while preserving full theme recoloring
        let base_dark = mix(th.bg_bot, Color::rgb(15, 15, 18), 0.22, 255);
        let base_mid = mix(th.bg_top, Color::rgb(22, 23, 28), 0.22, 255);

        let (sb_alpha, ct_alpha, card_alpha, ctrl_alpha, ctrl_hov_alpha, inp_alpha) =
            match surface_mode {
                // Opaque mode: 100% solid surfaces
                0 => (255u8, 255u8, 255u8, 255u8, 255u8, 255u8),
                // Translucent mode: glassy canvas with denser, less-transparent sidebar & module cards
                1 => (218u8, 146u8, 206u8, 228u8, 242u8, 218u8),
                // Frosted Blur mode: blurred canvas with high-contrast, less-transparent sidebar & module cards
                _ => (212u8, 138u8, 198u8, 222u8, 238u8, 212u8),
            };

        let sidebar_bg = lift(base_dark, 2, sb_alpha);
        let content_bg = lift(base_mid, 7, ct_alpha);
        let card_bg = lift(base_mid, 16, card_alpha);
        let control_bg = lift(base_mid, 26, ctrl_alpha);
        let control_hover = lift(base_mid, 38, ctrl_hov_alpha);
        let input_bg = lift(base_dark, -2, inp_alpha);

        let accent = SuiteTheme::with_alpha(th.accent1, 255);
        let accent_soft = SuiteTheme::with_alpha(accent, 34);

        // Theme-accent primary button with automatic WCAG contrast foreground
        let primary_btn_bg = accent;
        let primary_btn_hover = lift(accent, 18, 255);
        let luma =
            0.299 * (accent.r() as f32) + 0.587 * (accent.g() as f32) + 0.114 * (accent.b() as f32);
        let primary_btn_fg = if luma > 152.0 {
            Color::rgb(15, 15, 18)
        } else {
            Color::WHITE
        };

        let text_primary = mix(Color::rgb(240, 242, 246), th.text_main, 0.25, 255);
        let text_secondary = mix(Color::rgb(161, 161, 170), th.text_sub, 0.30, 255);
        let text_muted = mix(Color::rgb(124, 128, 140), th.text_sub, 0.22, 255);

        // Quiet theme-tinted hairlines
        let divider = mix(Color::rgb(255, 255, 255), th.sub_rim, 0.28, 20);
        let card_border = mix(Color::rgb(255, 255, 255), th.sub_rim, 0.35, 24);
        let control_border = mix(Color::rgb(255, 255, 255), th.sub_rim, 0.30, 32);
        let outer_border = mix(Color::rgb(255, 255, 255), th.rim_top, 0.38, 48);

        let switch_off = mix(Color::rgb(72, 76, 88), th.bg_top, 0.22, 255);

        Self {
            sidebar_bg,
            content_bg,
            card_bg,
            card_border,
            control_bg,
            control_hover,
            control_border,
            input_bg,
            divider,
            outer_border,
            accent,
            accent_soft,
            primary_btn_bg,
            primary_btn_hover,
            primary_btn_fg,
            text_primary,
            text_secondary,
            text_muted,
            switch_off,
            online_dot: Color::rgb(76, 195, 138),
            offline_dot: Color::rgb(104, 108, 118),
            danger_bg: Color::argb(22, 229, 72, 77),
            danger_hover: Color::argb(46, 229, 72, 77),
            danger_border: Color::argb(62, 229, 72, 77),
            danger_fg: Color::rgb(245, 118, 122),
        }
    }
}

impl LauncherApp {
    fn palette(&self) -> LauncherPalette {
        LauncherPalette::from_theme(&self.theme, self.suite_cfg.launcher_surface_mode.min(2))
    }

    pub(super) fn present_only(&self) {
        if !self.is_shown_on_screen() {
            return;
        }
        if let Some(ref surf) = self.surface {
            let win_alpha = self.anim.window_const_alpha().max(1);
            let win_y_off = self.anim.window_y_offset(self.dpi);
            surf.present_pos_alpha(self.hwnd, self.left, self.top + win_y_off, win_alpha);
        }
    }

    pub(super) fn render(&mut self) {
        if !self.is_shown_on_screen() {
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
        let rad = self.s(16.0);
        let topbar_h = self.s(48.0);
        let sidebar_w = self.s(224.0);
        let th = self.theme.clone();
        let surface_mode = self.suite_cfg.launcher_surface_mode.min(2);
        let blur_strength = self.suite_cfg.launcher_blur_strength.min(100);
        let blur_on = surface_mode == 2;
        let blur_x = if blur_on { self.left + self.pad } else { 0 };
        let blur_y = if blur_on { self.top + self.pad } else { 0 };
        let shell_key = LauncherShellKey {
            width: self.width,
            height: self.height,
            surface_mode,
            blur_strength,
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
        let backdrop_ref = &mut self.backdrop;
        let th_s = th.clone();
        let w = self.width;
        let h = self.height;

        // Rebuild static Discord/Antigravity window shell ONLY when chrome/theme/blur changes.
        let shell_surf = self.shell_cache.get_or_rebuild(shell_key, w, h, |sg| {
            // Crisp multi-layer ambient drop shadow
            for i in (1..=5).rev() {
                let sp = scale(i as f32 * 2.5, dpi);
                let sr = RectI::new(
                    card.x - sp / 2,
                    card.y + scale(i as f32 * 1.3, dpi),
                    card.width + sp,
                    card.height + sp / 2,
                );
                if let Some(p) = GraphicsPath::round_rect(sr, rad + sp / 2) {
                    let sb = SolidBrush::new(Color::argb(22, 0, 0, 0));
                    sg.fill_path(&sb, &p);
                }
            }

            if let Some(card_path) = GraphicsPath::round_rect(card, rad) {
                sg.set_clip_path(&card_path, COMBINE_MODE_REPLACE);

                if blur_on && blur_strength > 0 {
                    let screen_card = RectI::new(blur_x, blur_y, card.width, card.height);
                    let raw_blur = ((blur_strength as u32 * 220) / 100).clamp(1, 220) as u8;
                    // High frost coverage (0.80..0.98) prevents sharp unblurred lines from bleeding through
                    let frost_alpha = 0.80 + (blur_strength as f32 / 100.0) * 0.18;
                    let _ = backdrop_ref.draw_aligned_alpha(
                        sg,
                        card,
                        screen_card,
                        raw_blur,
                        frost_alpha,
                    );
                }

                let pal = LauncherPalette::from_theme(&th_s, surface_mode);

                // Right content surface (matte elevated canvas)
                let content_bg = SolidBrush::new(pal.content_bg);
                sg.fill_rect_i(&content_bg, card);

                // Full-height left sidebar surface (deeper charcoal step — Discord / Antigravity split)
                let sb_rect = RectI::new(card.x, card.y, sidebar_w, card.height);
                let sb_bg = SolidBrush::new(pal.sidebar_bg);
                sg.fill_rect_i(&sb_bg, sb_rect);

                // Ultra-subtle hairline dividers (sidebar | content, and right topbar bottom)
                let div_pen = Pen::new(pal.divider, 1.0);
                sg.draw_line(
                    &div_pen,
                    (card.x + sidebar_w) as f32,
                    card.y as f32,
                    (card.x + sidebar_w) as f32,
                    card.bottom() as f32,
                );
                sg.draw_line(
                    &div_pen,
                    (card.x + sidebar_w) as f32,
                    (card.y + topbar_h) as f32,
                    card.right() as f32,
                    (card.y + topbar_h) as f32,
                );

                sg.reset_clip();

                // Crisp 1px matte outer frame
                let border_pen = Pen::new(pal.outer_border, 1.0);
                sg.draw_path(&border_pen, &card_path);
            }
        });

        let Some(mut surf) = self.surface.take() else {
            return;
        };

        self.hit_zones.clear();

        if let Some(shell) = shell_surf {
            surf.copy_from_surface(shell);
        } else {
            surf.clear_transparent();
        }

        if let Some(g) = surf.graphics() {
            g.setup_ui_no_clear();
            self.draw_ui_layers(&g, card, rad, topbar_h, sidebar_w);
        }

        let win_alpha = self.anim.window_const_alpha().max(1);
        let win_y_off = self.anim.window_y_offset(self.dpi);
        surf.present(self.hwnd, self.left, self.top + win_y_off, win_alpha);
        self.surface = Some(surf);
        self.sync_anim_timer();
    }

    /// Pre-renders the static Launcher UI foreground (shadow + matte glass chrome + active tab)
    /// and rounded-card alpha mask ONCE when a window drag begins in Frosted Blur mode.
    /// Subsequent drag frames composite the world-locked backdrop in ~0.5ms with zero GDI+ calls.
    pub(super) fn prepare_drag_blur_cache(&mut self) {
        self.clear_drag_blur_cache();
        let surface_mode = self.suite_cfg.launcher_surface_mode.min(2);
        let blur_strength = self.suite_cfg.launcher_blur_strength.min(100);
        if surface_mode != 2 || blur_strength == 0 || self.width <= 0 || self.height <= 0 {
            return;
        }

        let raw_blur = ((blur_strength as u32 * 220) / 100).clamp(1, 220) as u8;
        if !self.backdrop.prewarm_blur(raw_blur) {
            return;
        }

        let card = RectI::new(self.pad, self.pad, self.card_w, self.card_h);
        let rad = self.s(16.0);
        let topbar_h = self.s(48.0);
        let sidebar_w = self.s(224.0);
        let dpi = self.dpi;

        // 1. Build anti-aliased rounded card mask (1 byte per pixel)
        let Some(mask_surf) = LayeredSurface::new(self.width, self.height) else {
            return;
        };
        if let Some(mg) = mask_surf.graphics() {
            mg.clear_transparent_and_setup();
            if let Some(card_path) = GraphicsPath::round_rect(card, rad) {
                let wb = SolidBrush::new(Color::WHITE);
                mg.fill_path(&wb, &card_path);
            }
        }
        let card_mask: Vec<u8> = mask_surf
            .pixels()
            .iter()
            .map(|&px| (px >> 24) as u8)
            .collect();

        // 2. Render shadow + matte chrome (WITHOUT backdrop) + full UI into `fg_surf`
        let Some(mut fg_surf) = LayeredSurface::new(self.width, self.height) else {
            return;
        };
        if let Some(sg) = fg_surf.graphics() {
            sg.clear_transparent_and_setup();
            for i in (1..=5).rev() {
                let sp = scale(i as f32 * 2.5, dpi);
                let sr = RectI::new(
                    card.x - sp / 2,
                    card.y + scale(i as f32 * 1.3, dpi),
                    card.width + sp,
                    card.height + sp / 2,
                );
                if let Some(p) = GraphicsPath::round_rect(sr, rad + sp / 2) {
                    let sb = SolidBrush::new(Color::argb(22, 0, 0, 0));
                    sg.fill_path(&sb, &p);
                }
            }
        }
        // Keep drop shadow strictly outside the rounded card so it never darkens the frosted backdrop
        for (px, &m) in fg_surf.pixels_mut().iter_mut().zip(card_mask.iter()) {
            if m == 255 {
                *px = 0;
            } else if m > 0 {
                let keep = (255 - m) as u32;
                let a = (((*px >> 24) * keep + 127) / 255).min(255);
                let r = ((((*px >> 16) & 0xFF) * keep + 127) / 255).min(255);
                let g = ((((*px >> 8) & 0xFF) * keep + 127) / 255).min(255);
                let b = (((*px & 0xFF) * keep + 127) / 255).min(255);
                *px = (a << 24) | (r << 16) | (g << 8) | b;
            }
        }

        let pal = self.palette();
        if let Some(g) = fg_surf.graphics() {
            g.setup_ui_no_clear();
            if let Some(card_path) = GraphicsPath::round_rect(card, rad) {
                g.set_clip_path(&card_path, COMBINE_MODE_REPLACE);
                let content_bg = SolidBrush::new(pal.content_bg);
                g.fill_rect_i(&content_bg, card);
                let sb_rect = RectI::new(card.x, card.y, sidebar_w, card.height);
                let sb_bg = SolidBrush::new(pal.sidebar_bg);
                g.fill_rect_i(&sb_bg, sb_rect);
                let div_pen = Pen::new(pal.divider, 1.0);
                g.draw_line(
                    &div_pen,
                    (card.x + sidebar_w) as f32,
                    card.y as f32,
                    (card.x + sidebar_w) as f32,
                    card.bottom() as f32,
                );
                g.draw_line(
                    &div_pen,
                    (card.x + sidebar_w) as f32,
                    (card.y + topbar_h) as f32,
                    card.right() as f32,
                    (card.y + topbar_h) as f32,
                );
                g.reset_clip();
                let border_pen = Pen::new(pal.outer_border, 1.0);
                g.draw_path(&border_pen, &card_path);
            }
            self.hit_zones.clear();
            self.draw_ui_layers(&g, card, rad, topbar_h, sidebar_w);
        }

        self.drag_fg_surf = Some(fg_surf);
        self.drag_card_mask = card_mask;
    }

    pub(super) fn clear_drag_blur_cache(&mut self) {
        self.drag_fg_surf = None;
        self.drag_card_mask.clear();
    }

    /// Zero-GDI+ live-blur drag frame: composites cached UI foreground over the shifted
    /// world-locked backdrop in ~0.5ms and atomically moves+presents via `UpdateLayeredWindow`.
    pub(super) fn render_drag_blur_frame(&mut self) {
        if !self.is_shown_on_screen() {
            return;
        }
        let Some(ref fg_surf) = self.drag_fg_surf else {
            self.render();
            return;
        };
        let need_new = match &self.surface {
            Some(s) => s.width() != self.width || s.height() != self.height,
            None => true,
        };
        if need_new {
            self.surface = LayeredSurface::new(self.width, self.height);
        }
        let Some(mut surf) = self.surface.take() else {
            return;
        };

        let card = RectI::new(self.pad, self.pad, self.card_w, self.card_h);
        let screen_card = RectI::new(
            self.left + self.pad,
            self.top + self.pad,
            card.width,
            card.height,
        );
        let blur_strength = self.suite_cfg.launcher_blur_strength.min(100);
        let raw_blur = ((blur_strength as u32 * 220) / 100).clamp(1, 220) as u8;
        let frost_alpha = 0.80 + (blur_strength as f32 / 100.0) * 0.18;

        let ok = self.backdrop.composite_fg_over_backdrop(
            surf.pixels_mut(),
            fg_surf.pixels(),
            &self.drag_card_mask,
            self.width,
            self.height,
            card,
            screen_card,
            raw_blur,
            frost_alpha,
        );
        if ok {
            let win_alpha = self.anim.window_const_alpha().max(1);
            let win_y_off = self.anim.window_y_offset(self.dpi);
            surf.present(self.hwnd, self.left, self.top + win_y_off, win_alpha);
            self.surface = Some(surf);
        } else {
            self.surface = Some(surf);
            self.render();
        }
    }

    fn draw_ui_layers(
        &mut self,
        g: &Graphics,
        card: RectI,
        rad: i32,
        topbar_h: i32,
        sidebar_w: i32,
    ) {
        let pal = self.palette();
        if let Some(card_path) = GraphicsPath::round_rect(card, rad) {
            g.set_clip_path(&card_path, COMBINE_MODE_REPLACE);

            // 1. Full-height Left Sidebar (brand + nav + bottom actions)
            self.recording_in_scroll = false;
            let sb_rect = RectI::new(card.x, card.y, sidebar_w, card.height);
            self.draw_sidebar(g, sb_rect, topbar_h);

            // 2. Right Topbar (breadcrumb title + window controls)
            let top_r = RectI::new(
                card.x + sidebar_w,
                card.y,
                card.width - sidebar_w,
                topbar_h,
            );
            self.draw_topbar(g, top_r);

            // 3. Active Tab Content (smoothly scrolled & clipped viewport, 24px page margin)
            let content_r = RectI::new(
                card.x + sidebar_w + self.s(24.0),
                card.y + topbar_h + self.s(20.0),
                card.width - sidebar_w - self.s(36.0),
                card.height - topbar_h - self.s(32.0),
            );
            self.content_viewport = content_r;
            self.recording_in_scroll = true;

            // Spinner runs only during active network update checks (no idle breathing pulse)
            self.anim.set_pulse_active(self.update_checking);

            let scroll_px = self.anim.scroll_cur.round() as i32;
            let enter_off = (self.anim.tab_enter_offset * self.dpi).round() as i32;
            let saved_clip = g.save();
            g.set_clip_rect(RectF::from_rect(content_r), COMBINE_MODE_INTERSECT);
            let draw_r = RectI::new(
                content_r.x,
                content_r.y - scroll_px + enter_off,
                content_r.width - self.s(12.0),
                content_r.height,
            );
            let content_h = match self.active_tab {
                0 => self.draw_tab_modules(g, draw_r),
                1 => self.draw_tab_desktop2(g, draw_r),
                2 => self.draw_tab_widget(g, draw_r),
                _ => self.draw_tab_dashboard(g, draw_r),
            };
            g.restore(saved_clip);
            self.recording_in_scroll = false;

            self.max_scroll = (content_h - content_r.height).max(0);
            self.anim.clamp_scroll(self.max_scroll);
            if self.scroll_y > self.max_scroll {
                self.scroll_y = self.max_scroll;
            }

            // Slim Discord/Antigravity scrollbar
            if self.max_scroll > 0 {
                let sb_w = self.s(5.0).max(4);
                let sb_x = content_r.right() - sb_w;
                let track_r = RectI::new(sb_x, content_r.y, sb_w, content_r.height);
                if let Some(tp) = GraphicsPath::round_rect(track_r, sb_w / 2) {
                    let tb = SolidBrush::new(Color::argb(14, 255, 255, 255));
                    g.fill_path(&tb, &tp);
                }
                let vis_ratio =
                    (content_r.height as f64 / content_h.max(1) as f64).clamp(0.14, 1.0);
                let thumb_h =
                    ((content_r.height as f64 * vis_ratio).round() as i32).max(self.s(28.0));
                let scroll_frac = (self.anim.scroll_cur as f64 / self.max_scroll.max(1) as f64)
                    .clamp(0.0, 1.0);
                let thumb_y = content_r.y
                    + (((content_r.height - thumb_h) as f64 * scroll_frac).round() as i32);
                let thumb_r = RectI::new(sb_x, thumb_y, sb_w, thumb_h);
                if let Some(hp) = GraphicsPath::round_rect(thumb_r, sb_w / 2) {
                    let hb = SolidBrush::new(SuiteTheme::with_alpha(pal.text_muted, 115));
                    g.fill_path(&hb, &hp);
                }
            }

            // Clean floating Antigravity / Discord toast notification
            let toast_t = self.anim.toast_t.clamp(0.0, 1.0);
            if !self.toast.is_empty() && toast_t > 0.01 {
                let f_toast = Font::new("Segoe UI Semibold", 8.5);
                let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);
                let slide_y = ((1.0 - toast_t) * self.s(14.0) as f32).round() as i32;
                let tr = RectI::new(
                    content_r.x + self.s(16.0),
                    card.bottom() - self.s(46.0) + slide_y,
                    content_r.width - self.s(44.0),
                    self.s(34.0),
                );
                let bg_a = (246.0 * toast_t).round() as u8;
                let rim_a = (56.0 * toast_t).round() as u8;
                let bar_a = (255.0 * toast_t).round() as u8;
                let txt_a = (255.0 * toast_t).round() as u8;
                if let Some(tp) = GraphicsPath::round_rect(tr, self.s(8.0)) {
                    let bg_col = Color::argb(
                        bg_a,
                        pal.sidebar_bg.r(),
                        pal.sidebar_bg.g(),
                        pal.sidebar_bg.b(),
                    );
                    let tb = SolidBrush::new(bg_col);
                    let tpen = Pen::new(Color::argb(rim_a, 255, 255, 255), 1.0);
                    g.fill_path(&tb, &tp);
                    g.draw_path(&tpen, &tp);
                }
                let stripe_col = if self.toast_is_err {
                    Color::argb(bar_a, 229, 72, 77)
                } else {
                    Color::argb(bar_a, 76, 195, 138)
                };
                let stripe_r = RectI::new(
                    tr.x + self.s(6.0),
                    tr.y + self.s(7.0),
                    self.s(3.0),
                    tr.height - self.s(14.0),
                );
                if let Some(sp) = GraphicsPath::round_rect(stripe_r, self.s(2.0)) {
                    let sb = SolidBrush::new(stripe_col);
                    g.fill_path(&sb, &sp);
                }
                let txt_b = SolidBrush::new(Color::argb(
                    txt_a,
                    pal.text_primary.r(),
                    pal.text_primary.g(),
                    pal.text_primary.b(),
                ));
                g.draw_string(
                    &self.toast,
                    &f_toast,
                    &txt_b,
                    RectF::new(
                        (tr.x + self.s(18.0)) as f32,
                        tr.y as f32,
                        (tr.width - self.s(28.0)) as f32,
                        tr.height as f32,
                    ),
                    &sf_l,
                );
            }

            g.reset_clip();
        }
    }

    fn draw_topbar(&mut self, g: &Graphics, r: RectI) {
        let pal = self.palette();
        let lang = self.lang();
        let tab_name = match self.active_tab {
            0 => tr(lang, "Лаунчер і Модулі", "Launcher & Modules"),
            1 => "Desktop 2.0",
            2 => tr(lang, "Медіа Віджет", "Media Widget"),
            _ => tr(lang, "Control Center", "Control Centre"),
        };

        let f_crumb = Font::new("Segoe UI", 8.6);
        let f_cur = Font::new("Segoe UI Semibold", 9.0);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, false);

        let b_muted = SolidBrush::new(pal.text_muted);
        let b_main = SolidBrush::new(pal.text_primary);
        let prefix = tr(lang, "Налаштування", "Settings");
        let prefix_w = self.s(82.0);

        g.draw_string(
            prefix,
            &f_crumb,
            &b_muted,
            RectF::new(
                (r.x + self.s(24.0)) as f32,
                r.y as f32,
                prefix_w as f32,
                r.height as f32,
            ),
            &sf_l,
        );
        g.draw_string(
            "/",
            &f_crumb,
            &b_muted,
            RectF::new(
                (r.x + self.s(24.0) + prefix_w) as f32,
                r.y as f32,
                self.s(14.0) as f32,
                r.height as f32,
            ),
            &sf_l,
        );
        g.draw_string(
            tab_name,
            &f_cur,
            &b_main,
            RectF::new(
                (r.x + self.s(24.0) + prefix_w + self.s(14.0)) as f32,
                r.y as f32,
                self.s(240.0) as f32,
                r.height as f32,
            ),
            &sf_l,
        );

        // Modern rounded-square window controls (Minimize & Close to tray)
        let btn_w = self.s(30.0);
        let btn_h = self.s(26.0);
        let by = r.y + (r.height - btn_h) / 2;
        let r_close = RectI::new(r.right() - self.s(12.0) - btn_w, by, btn_w, btn_h);
        let r_min = RectI::new(r_close.x - self.s(4.0) - btn_w, by, btn_w, btn_h);

        self.push_hit(HitId::WinMinimize, r_min);
        self.push_hit(HitId::WinCloseToTray, r_close);

        let min_t = self
            .anim
            .hover_progress(HitId::WinMinimize, self.hover_hit == Some(HitId::WinMinimize));
        if min_t > 0.01 {
            if let Some(p) = GraphicsPath::round_rect(r_min, self.s(6.0)) {
                let hb = SolidBrush::new(Color::argb((26.0 * min_t).round() as u8, 255, 255, 255));
                g.fill_path(&hb, &p);
            }
        }
        let mp = Pen::new(lerp_color(pal.text_secondary, pal.text_primary, min_t), 1.4);
        g.draw_line(
            &mp,
            (r_min.x + self.s(10.0)) as f32,
            (r_min.y + btn_h / 2) as f32,
            (r_min.right() - self.s(10.0)) as f32,
            (r_min.y + btn_h / 2) as f32,
        );

        let close_t = self.anim.hover_progress(
            HitId::WinCloseToTray,
            self.hover_hit == Some(HitId::WinCloseToTray),
        );
        if close_t > 0.01 {
            if let Some(p) = GraphicsPath::round_rect(r_close, self.s(6.0)) {
                let hb = SolidBrush::new(Color::argb((235.0 * close_t).round() as u8, 218, 55, 60));
                g.fill_path(&hb, &p);
            }
        }
        let cp = Pen::new(lerp_color(pal.text_secondary, Color::WHITE, close_t), 1.4);
        let px = self.s(10.5) as f32;
        let py = self.s(8.5) as f32;
        g.draw_line(
            &cp,
            r_close.x as f32 + px,
            r_close.y as f32 + py,
            r_close.right() as f32 - px,
            r_close.bottom() as f32 - py,
        );
        g.draw_line(
            &cp,
            r_close.right() as f32 - px,
            r_close.y as f32 + py,
            r_close.x as f32 + px,
            r_close.bottom() as f32 - py,
        );
    }

    fn draw_sidebar(&mut self, g: &Graphics, r: RectI, topbar_h: i32) {
        let pal = self.palette();
        let lang = self.lang();

        // Brand block at top of sidebar — original Aether diamond star badge synced to theme accent
        let badge_sz = self.s(26.0);
        let badge = RectI::new(
            r.x + self.s(16.0),
            r.y + (topbar_h - badge_sz) / 2,
            badge_sz,
            badge_sz,
        );
        if let Some(bp) = GraphicsPath::round_rect(badge, self.s(7.0)) {
            let bb = SolidBrush::new(pal.accent);
            g.fill_path(&bb, &bp);
        }
        let cx = (badge.x + badge.width / 2) as f32;
        let cy = (badge.y + badge.height / 2) as f32;
        let rs = self.s(7.0) as f32;
        let ri = self.s(2.4) as f32;
        let star_b = SolidBrush::new(pal.primary_btn_fg);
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

        let f_brand = Font::new("Segoe UI Semibold", 9.6);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, false);
        let brand_b = SolidBrush::new(pal.text_primary);
        g.draw_string(
            "Aether Suite",
            &f_brand,
            &brand_b,
            RectF::new(
                (badge.right() + self.s(10.0)) as f32,
                r.y as f32,
                (r.width - self.s(56.0)) as f32,
                topbar_h as f32,
            ),
            &sf_l,
        );

        self.draw_hairline(g, r.x + self.s(16.0), r.y + topbar_h, r.width - self.s(32.0));

        // Sentence-case section label (24px above, 8px below)
        let f_cat = Font::new("Segoe UI", 8.0);
        let cat_b = SolidBrush::new(pal.text_muted);
        let cat_y = r.y + topbar_h + self.s(20.0);
        g.draw_string(
            tr(lang, "Робочий простір", "Workspace"),
            &f_cat,
            &cat_b,
            RectF::new(
                (r.x + self.s(16.0)) as f32,
                cat_y as f32,
                (r.width - self.s(32.0)) as f32,
                self.s(16.0) as f32,
            ),
            &sf_l,
        );

        let tabs: [(LineIcon, &str); 4] = [
            (LineIcon::Modules, tr(lang, "Лаунчер і модулі", "Launcher & modules")),
            (LineIcon::Desktop, "Desktop 2.0"),
            (LineIcon::Media, tr(lang, "Медіа віджет", "Media widget")),
            (LineIcon::Sliders, tr(lang, "Control Center", "Control Centre")),
        ];

        let f_tab = Font::new("Segoe UI Semibold", 8.8);

        let pad_x = self.s(12.0);
        let start_y = cat_y + self.s(24.0);
        let item_h = self.s(36.0);
        let item_gap = self.s(4.0);
        let step_y = item_h + item_gap;

        // Smoothly gliding theme-tinted selection pill + rounded left accent bar
        let glide_y = start_y + (self.anim.tab_pos * step_y as f32).round() as i32;
        let active_tr = RectI::new(r.x + pad_x, glide_y, r.width - pad_x * 2, item_h);
        if let Some(p) = GraphicsPath::round_rect(active_tr, self.s(8.0)) {
            let bg = SolidBrush::new(pal.accent_soft);
            g.fill_path(&bg, &p);
        }
        let bar_r = RectI::new(
            active_tr.x + self.s(2.0),
            active_tr.y + self.s(8.0),
            self.s(2.5).max(2),
            active_tr.height - self.s(16.0),
        );
        if let Some(bp) = GraphicsPath::round_rect(bar_r, self.s(2.0)) {
            let bar = SolidBrush::new(pal.accent);
            g.fill_path(&bar, &bp);
        }

        let mut y = start_y;
        let ico_sz = self.s(16.0);
        for (i, &(icon, label)) in tabs.iter().enumerate() {
            let tr_row = RectI::new(r.x + pad_x, y, r.width - pad_x * 2, item_h);
            self.push_hit(HitId::NavTab(i), tr_row);
            let active = self.active_tab == i;
            let hov_t = self
                .anim
                .hover_progress(HitId::NavTab(i), !active && self.hover_hit == Some(HitId::NavTab(i)));
            let prox = (1.0 - (self.anim.tab_pos - i as f32).abs()).clamp(0.0, 1.0);

            if !active && hov_t > 0.01 {
                if let Some(p) = GraphicsPath::round_rect(tr_row, self.s(8.0)) {
                    let hb = SolidBrush::new(Color::argb((14.0 * hov_t).round() as u8, 255, 255, 255));
                    g.fill_path(&hb, &p);
                }
            }

            let ico_col = lerp_color(
                lerp_color(pal.text_muted, pal.text_secondary, hov_t),
                pal.accent,
                prox,
            );
            let ico_r = RectI::new(
                tr_row.x + self.s(12.0),
                tr_row.y + (tr_row.height - ico_sz) / 2,
                ico_sz,
                ico_sz,
            );
            draw_line_icon(g, icon, ico_r, ico_col, self.dpi);

            let tc = SolidBrush::new(lerp_color(
                lerp_color(pal.text_secondary, pal.text_primary, hov_t),
                pal.text_primary,
                prox,
            ));
            g.draw_string(
                label,
                &f_tab,
                &tc,
                RectF::new(
                    (ico_r.right() + self.s(10.0)) as f32,
                    tr_row.y as f32,
                    (tr_row.right() - ico_r.right() - self.s(16.0)) as f32,
                    tr_row.height as f32,
                ),
                &sf_l,
            );

            y += step_y;
        }

        // Bottom Quit Suite button
        let btn_h = self.s(32.0);
        let r_quit = RectI::new(
            r.x + pad_x,
            r.bottom() - self.s(16.0) - btn_h,
            r.width - pad_x * 2,
            btn_h,
        );

        self.draw_hairline(
            g,
            r.x + self.s(16.0),
            r_quit.y - self.s(12.0),
            r.width - self.s(32.0),
        );

        self.draw_pill_button(
            g,
            r_quit,
            HitId::QuitEntireSuite,
            tr(lang, "Вийти зі Suite", "Quit Suite"),
            false,
            true,
        );
    }

    // --- Tab 0: Modules & System Integration ---

    fn draw_tab_modules(&mut self, g: &Graphics, r: RectI) -> i32 {
        let pal = self.palette();
        let lang = self.lang();
        self.draw_section_heading(
            g,
            r.x,
            r.y,
            r.width,
            tr(lang, "Модулі", "Modules"),
            tr(
                lang,
                "Керування віджетами, монітором, розмиттям, клавішами та профілями",
                "Manage active widgets, target display, backdrop blur, shortcuts, and profiles",
            ),
        );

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
        let hk_isl = format_hotkey(
            self.suite_cfg.hotkey_island.mods,
            self.suite_cfg.hotkey_island.vk,
        );
        let hk_pock = format_hotkey(
            self.suite_cfg.hotkey_pocket.mods,
            self.suite_cfg.hotkey_pocket.vk,
        );
        let hk_spot = format_hotkey(
            self.suite_cfg.hotkey_spotlight.mods,
            self.suite_cfg.hotkey_spotlight.vk,
        );

        let cards: [(&str, &str, &str, &str, bool); 6] = [
            (
                tr(
                    lang,
                    "Desktop 2.0 — Прозора шторка столу",
                    "Desktop 2.0 — Translucent Curtain",
                ),
                hk_d2.as_str(),
                tr(
                    lang,
                    "Верхній край екрана • Space Quick Look",
                    "Top screen edge • Space Quick Look",
                ),
                tr(lang, "Відкрити", "Open"),
                self.suite_cfg.enable_desktop2,
            ),
            (
                tr(
                    lang,
                    "Aether Media Widget — Музичний плеєр",
                    "Aether Media Widget — Music Player",
                ),
                hk_wid.as_str(),
                tr(
                    lang,
                    "Spotify / Браузери • Синхронні тексти",
                    "Spotify / Browsers • Synced lyrics",
                ),
                tr(lang, "Показати", "Show"),
                self.suite_cfg.enable_widget,
            ),
            (
                tr(
                    lang,
                    "Aether Control Center — Панель керування",
                    "Aether Control Centre — Quick Panel",
                ),
                hk_dash.as_str(),
                tr(
                    lang,
                    "Правий верхній кут • Wi-Fi / BT",
                    "Top-right corner • Wi-Fi / BT",
                ),
                tr(lang, "Відкрити", "Open"),
                self.suite_cfg.enable_dashboard,
            ),
            (
                tr(
                    lang,
                    "Aether Island — Динамічна капсула",
                    "Aether Island — Dynamic Pill",
                ),
                hk_isl.as_str(),
                tr(
                    lang,
                    "Верхній центр • Зміна треку / BT",
                    "Top centre • Track change / BT",
                ),
                tr(lang, "Активно", "Active"),
                self.suite_cfg.enable_island,
            ),
            (
                tr(
                    lang,
                    "Aether Pocket — Кишенька для файлів",
                    "Aether Pocket — Drop Shelf",
                ),
                hk_pock.as_str(),
                tr(
                    lang,
                    "Лівий край екрана • Drop Shelf",
                    "Left screen edge • Drop Shelf",
                ),
                tr(lang, "Відкрити", "Open"),
                self.suite_cfg.enable_pocket,
            ),
            (
                tr(
                    lang,
                    "Aether Spotlight — Командна палітра",
                    "Aether Spotlight — Command Palette",
                ),
                hk_spot.as_str(),
                tr(
                    lang,
                    "Пошук програм/файлів • Швидкий огляд • Pocket",
                    "Search apps & files • Fast Preview • Pocket",
                ),
                tr(lang, "Відкрити", "Open"),
                self.suite_cfg.enable_spotlight,
            ),
        ];

        let mut y = r.y + self.s(56.0);
        let card_h = self.s(60.0);
        let f_name = Font::new("Segoe UI Semibold", 9.0);
        let f_sub = Font::new("Segoe UI", 8.0);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);

        // Unified grouped list card for the 6 modules (12px radius, 4px grid)
        let list_h = card_h * 6;
        let list_r = RectI::new(r.x, y, r.width, list_h);
        self.draw_panel_card(g, list_r, self.s(12.0));

        for (i, &(title, hk, desc, btn_lbl, enabled)) in cards.iter().enumerate() {
            let cr = RectI::new(r.x, y + (i as i32) * card_h, r.width, card_h);
            if i > 0 {
                self.draw_hairline(g, cr.x + self.s(16.0), cr.y, cr.width - self.s(32.0));
            }

            // Quiet 6px live status dot (no glowing halo)
            let alive = self.mod_alive[i];
            let dot_sz = self.s(6.0).max(5);
            let dot_x = cr.x + self.s(16.0);
            let dot_y = cr.y + self.s(16.0);
            let dot_b = SolidBrush::new(if alive { pal.online_dot } else { pal.offline_dot });
            g.fill_ellipse_i(&dot_b, RectI::new(dot_x, dot_y, dot_sz, dot_sz));

            let right_reserve = if i != 3 { self.s(152.0) } else { self.s(68.0) };
            let tb = SolidBrush::new(pal.text_primary);
            g.draw_string(
                title,
                &f_name,
                &tb,
                RectF::new(
                    (cr.x + self.s(32.0)) as f32,
                    (cr.y + self.s(8.0)) as f32,
                    (cr.width - self.s(36.0) - right_reserve) as f32,
                    self.s(20.0) as f32,
                ),
                &sf_l,
            );

            // Recessed monospace `<kbd>` keycap + muted description
            let kbd_w = self.draw_kbd_chip(
                g,
                cr.x + self.s(32.0),
                cr.y + self.s(32.0),
                self.s(20.0),
                hk,
            );
            let sb = SolidBrush::new(pal.text_secondary);
            g.draw_string(
                desc,
                &f_sub,
                &sb,
                RectF::new(
                    (cr.x + self.s(32.0) + kbd_w + self.s(8.0)) as f32,
                    (cr.y + self.s(32.0)) as f32,
                    (cr.width - self.s(44.0) - kbd_w - right_reserve) as f32,
                    self.s(20.0) as f32,
                ),
                &sf_l,
            );

            if i != 3 {
                let trig_r = RectI::new(
                    cr.right() - self.s(144.0),
                    cr.y + (cr.height - self.s(28.0)) / 2,
                    self.s(76.0),
                    self.s(28.0),
                );
                self.draw_pill_button(g, trig_r, HitId::TriggerModule(i), btn_lbl, false, false);
            }

            let sw_r = RectI::new(
                cr.right() - self.s(56.0),
                cr.y + (cr.height - self.s(20.0)) / 2,
                self.s(40.0),
                self.s(20.0),
            );
            self.draw_switch(g, sw_r, HitId::ToggleModule(i), enabled && alive);
        }

        // System integration & Multi-monitor + Single-Process card
        y += list_h + self.s(24.0);
        self.draw_group_label(g, r.x, y, tr(lang, "Система та запуск", "System and startup"));
        y += self.s(24.0);

        let sys_r = RectI::new(r.x, y, r.width, self.s(224.0));
        self.draw_panel_card(g, sys_r, self.s(12.0));

        self.draw_toggle_row(
            g,
            RectI::new(
                sys_r.x + self.s(8.0),
                sys_r.y + self.s(4.0),
                sys_r.width - self.s(16.0),
                self.s(36.0),
            ),
            tr(
                lang,
                "Автозапуск Aether Suite із Windows (у треї)",
                "Launch Aether Suite with Windows (in tray)",
            ),
            self.autostart_on,
            HitId::ToggleAutostart,
        );
        self.draw_hairline(g, sys_r.x + self.s(16.0), sys_r.y + self.s(44.0), sys_r.width - self.s(32.0));

        self.draw_toggle_row(
            g,
            RectI::new(
                sys_r.x + self.s(8.0),
                sys_r.y + self.s(48.0),
                sys_r.width - self.s(16.0),
                self.s(36.0),
            ),
            &format!(
                "{} ({})",
                tr(
                    lang,
                    "Глобальна клавіша лаунчера",
                    "Global launcher shortcut",
                ),
                format_hotkey(
                    self.suite_cfg.hotkey_launcher.mods,
                    self.suite_cfg.hotkey_launcher.vk
                )
            ),
            self.suite_cfg.launcher_hotkey_alt_a,
            HitId::ToggleLauncherHotkey,
        );
        self.draw_hairline(g, sys_r.x + self.s(16.0), sys_r.y + self.s(88.0), sys_r.width - self.s(32.0));

        self.draw_toggle_row(
            g,
            RectI::new(
                sys_r.x + self.s(8.0),
                sys_r.y + self.s(92.0),
                sys_r.width - self.s(16.0),
                self.s(36.0),
            ),
            tr(
                lang,
                "Однопроцесний режим (менше RAM)",
                "Single-process mode (lower memory)",
            ),
            self.suite_cfg.single_process_mode,
            HitId::ToggleSingleProcess,
        );
        self.draw_hairline(g, sys_r.x + self.s(16.0), sys_r.y + self.s(132.0), sys_r.width - self.s(32.0));

        // Target monitor selector row
        let mon_y = sys_r.y + self.s(138.0);
        let f_lbl = Font::new("Segoe UI", 8.6);
        let lb = SolidBrush::new(pal.text_primary);
        g.draw_string(
            tr(
                lang,
                "Цільовий монітор віджетів",
                "Target display for widgets",
            ),
            &f_lbl,
            &lb,
            RectF::new(
                (sys_r.x + self.s(16.0)) as f32,
                mon_y as f32,
                self.s(220.0) as f32,
                self.s(28.0) as f32,
            ),
            &sf_l,
        );
        let mons = &self.cached_monitors;
        let mon_label = if self.suite_cfg.target_monitor < 0 {
            tr(lang, "Активний (за курсором)", "Active (follow cursor)").to_string()
        } else if let Some(m) = mons.get(self.suite_cfg.target_monitor as usize) {
            if m.is_primary {
                format!(
                    "{} {} ({})",
                    tr(lang, "Монітор", "Monitor"),
                    m.index + 1,
                    tr(lang, "Основний", "Primary")
                )
            } else {
                format!(
                    "{} {} ({}×{})",
                    tr(lang, "Монітор", "Monitor"),
                    m.index + 1,
                    m.bounds.width,
                    m.bounds.height
                )
            }
        } else {
            tr(lang, "Монітор 1 (Основний)", "Monitor 1 (Primary)").to_string()
        };
        self.draw_pill_button(
            g,
            RectI::new(
                sys_r.right() - self.s(216.0),
                mon_y,
                self.s(200.0),
                self.s(28.0),
            ),
            HitId::CycleTargetMonitor,
            &mon_label,
            false,
            false,
        );
        self.draw_hairline(g, sys_r.x + self.s(16.0), sys_r.y + self.s(172.0), sys_r.width - self.s(32.0));

        let btn_y = sys_r.y + self.s(180.0);
        let half_w = (sys_r.width - self.s(44.0)) / 2;
        self.draw_pill_button(
            g,
            RectI::new(sys_r.x + self.s(16.0), btn_y, half_w, self.s(32.0)),
            HitId::CreateDesktopShortcut,
            tr(
                lang,
                "Створити ярлик на столі",
                "Create desktop shortcut",
            ),
            true,
            false,
        );
        self.draw_pill_button(
            g,
            RectI::new(
                sys_r.x + self.s(28.0) + half_w,
                btn_y,
                half_w,
                self.s(32.0),
            ),
            HitId::ToggleWindowsIcons,
            tr(
                lang,
                "Сховати або показати іконки ОС",
                "Toggle Windows desktop icons",
            ),
            false,
            false,
        );

        // Visual Effects card: Launcher-only background mode (Opaque / Translucent / Blur) + configurable blur,
        // plus separate Widgets frosted glass blur controls.
        y += sys_r.height + self.s(24.0);
        self.draw_group_label(g, r.x, y, tr(lang, "Візуальні ефекти", "Visual effects"));
        y += self.s(24.0);

        let l_mode = self.suite_cfg.launcher_surface_mode.min(2);
        let l_blur_t = self.anim.set_launcher_blur_expanded(l_mode == 2);
        let w_blur_t = self.anim.set_blur_expanded(self.suite_cfg.acrylic_blur_enabled);
        let l_blur_extra = 62.0 * l_blur_t;
        let w_blur_extra = 66.0 * w_blur_t;
        let blur_h = self.s(106.0 + l_blur_extra + w_blur_extra);
        let blur_r = RectI::new(r.x, y, r.width, blur_h);
        self.draw_panel_card(g, blur_r, self.s(12.0));

        // Row 1: Launcher background mode (Opaque | Translucent | Blur)
        let f_mode = Font::new("Segoe UI", 8.6);
        let b_mode = SolidBrush::new(pal.text_primary);
        let row1_y = blur_r.y + self.s(12.0);
        g.draw_string(
            tr(lang, "Фон лаунчера", "Launcher background"),
            &f_mode,
            &b_mode,
            RectF::new(
                (blur_r.x + self.s(16.0)) as f32,
                row1_y as f32,
                self.s(180.0) as f32,
                self.s(30.0) as f32,
            ),
            &sf_l,
        );
        let seg_w = self.s(104.0);
        let seg_gap = self.s(6.0);
        let seg_x0 = blur_r.right() - self.s(16.0) - seg_w * 3 - seg_gap * 2;
        let mode_defs = [
            (0u8, tr(lang, "Непрозорий", "Opaque")),
            (1u8, tr(lang, "Прозорий", "Translucent")),
            (2u8, tr(lang, "Розмиття", "Blur")),
        ];
        for (i, (m, lbl)) in mode_defs.into_iter().enumerate() {
            let sr = RectI::new(
                seg_x0 + (i as i32) * (seg_w + seg_gap),
                row1_y,
                seg_w,
                self.s(30.0),
            );
            self.draw_pill_button(g, sr, HitId::LauncherSurfaceMode(m), lbl, l_mode == m, false);
        }

        let mut vy = blur_r.y + self.s(52.0);
        if l_blur_t > 0.05 {
            let saved_lb = g.save();
            g.set_clip_rect(
                RectF::new(
                    blur_r.x as f32,
                    vy as f32,
                    blur_r.width as f32,
                    self.s(l_blur_extra) as f32,
                ),
                COMBINE_MODE_INTERSECT,
            );
            self.draw_hairline(g, blur_r.x + self.s(16.0), vy, blur_r.width - self.s(32.0));
            let l_pct = self.suite_cfg.launcher_blur_strength.min(100) as i32;
            let track = self.draw_labeled_slider(
                g,
                RectI::new(
                    blur_r.x + self.s(16.0),
                    vy + self.s(8.0),
                    blur_r.width - self.s(32.0),
                    self.s(48.0),
                ),
                tr(lang, "Сила розмиття лаунчера", "Launcher blur strength"),
                l_pct,
                HitId::LauncherBlurSlider,
            );
            if matches!(self.drag_slider, DragSlider::LauncherBlur(_)) {
                self.drag_slider = DragSlider::LauncherBlur(track);
            }
            g.restore(saved_lb);
            vy += self.s(l_blur_extra);
        }

        // Divider + Widgets Frosted Glass toggle & slider (unchanged behavior for widgets)
        self.draw_hairline(g, blur_r.x + self.s(16.0), vy, blur_r.width - self.s(32.0));
        self.draw_toggle_row(
            g,
            RectI::new(
                blur_r.x + self.s(8.0),
                vy + self.s(8.0),
                blur_r.width - self.s(16.0),
                self.s(36.0),
            ),
            tr(
                lang,
                "Розмиття фону віджетів (Frosted Glass)",
                "Widgets frosted glass blur",
            ),
            self.suite_cfg.acrylic_blur_enabled,
            HitId::ToggleAcrylicBlur,
        );
        if w_blur_t > 0.05 {
            let w_sl_y = vy + self.s(50.0);
            let saved_b = g.save();
            g.set_clip_rect(RectF::from_rect(blur_r), COMBINE_MODE_INTERSECT);
            self.draw_hairline(g, blur_r.x + self.s(16.0), w_sl_y, blur_r.width - self.s(32.0));
            let blur_pct =
                (((self.suite_cfg.acrylic_blur_opacity as f64 / 220.0) * 100.0).round() as i32)
                    .clamp(0, 100);
            let track = self.draw_labeled_slider(
                g,
                RectI::new(
                    blur_r.x + self.s(16.0),
                    w_sl_y + self.s(8.0),
                    blur_r.width - self.s(32.0),
                    self.s(48.0),
                ),
                tr(lang, "Сила розмиття скла", "Backdrop blur strength"),
                blur_pct,
                HitId::AcrylicSlider,
            );
            if matches!(self.drag_slider, DragSlider::AcrylicOpacity(_)) {
                self.drag_slider = DragSlider::AcrylicOpacity(track);
            }
            g.restore(saved_b);
        }

        // Custom Hotkeys card (all 6 modules)
        y += blur_r.height + self.s(24.0);
        self.draw_group_label(g, r.x, y, tr(lang, "Гарячі клавіші", "Keyboard shortcuts"));
        y += self.s(24.0);

        let hk_r = RectI::new(r.x, y, r.width, self.s(236.0));
        self.draw_panel_card(g, hk_r, self.s(12.0));
        let f_hdr = Font::new("Segoe UI Semibold", 8.6);
        let hb = SolidBrush::new(pal.text_primary);
        g.draw_string(
            tr(
                lang,
                "Натисни на блок, щоб записати нову комбінацію",
                "Select any binding to record a new shortcut",
            ),
            &f_hdr,
            &hb,
            RectF::new(
                (hk_r.x + self.s(16.0)) as f32,
                (hk_r.y + self.s(12.0)) as f32,
                (hk_r.width - self.s(112.0)) as f32,
                self.s(24.0) as f32,
            ),
            &sf_l,
        );
        self.draw_pill_button(
            g,
            RectI::new(
                hk_r.right() - self.s(88.0),
                hk_r.y + self.s(12.0),
                self.s(72.0),
                self.s(24.0),
            ),
            HitId::ResetHotkeys,
            tr(lang, "Скинути", "Reset"),
            false,
            false,
        );

        let hk_defs = [
            (0usize, tr(lang, "Лаунчер", "Launcher"), self.suite_cfg.hotkey_launcher),
            (1usize, "Desktop 2.0", self.suite_cfg.hotkey_desktop2),
            (
                2usize,
                tr(lang, "Медіа віджет", "Media widget"),
                self.suite_cfg.hotkey_widget,
            ),
            (
                3usize,
                tr(lang, "Control Center", "Control Centre"),
                self.suite_cfg.hotkey_dashboard,
            ),
            (4usize, "Aether Pocket", self.suite_cfg.hotkey_pocket),
            (5usize, "Aether Island", self.suite_cfg.hotkey_island),
            (6usize, "Aether Spotlight", self.suite_cfg.hotkey_spotlight),
        ];
        let cell_w = (hk_r.width - self.s(44.0)) / 2;
        for (idx, lbl, bind) in hk_defs {
            let col = (idx % 2) as i32;
            let row = (idx / 2) as i32;
            let cx = hk_r.x + self.s(16.0) + col * (cell_w + self.s(12.0));
            let cy = hk_r.y + self.s(48.0) + row * self.s(44.0);
            let cr = RectI::new(cx, cy, cell_w, self.s(36.0));
            let is_rec = self.recording_hotkey == Some(idx);
            self.draw_hotkey_cell(
                g,
                cr,
                HitId::RecordHotkey(idx),
                lbl,
                &format_hotkey(bind.mods, bind.vk),
                is_rec,
            );
        }

        // Profiles Export / Import card
        y += hk_r.height + self.s(24.0);
        self.draw_group_label(
            g,
            r.x,
            y,
            tr(lang, "Профілі та оновлення", "Profiles and updates"),
        );
        y += self.s(24.0);

        let prof_r = RectI::new(r.x, y, r.width, self.s(88.0));
        self.draw_panel_card(g, prof_r, self.s(12.0));
        g.draw_string(
            tr(
                lang,
                "Профілі налаштувань (експорт та імпорт JSON)",
                "Settings profiles (JSON export and import)",
            ),
            &f_hdr,
            &hb,
            RectF::new(
                (prof_r.x + self.s(16.0)) as f32,
                (prof_r.y + self.s(12.0)) as f32,
                (prof_r.width - self.s(32.0)) as f32,
                self.s(20.0) as f32,
            ),
            &sf_l,
        );
        let pb_w = (prof_r.width - self.s(44.0)) / 2;
        self.draw_pill_button(
            g,
            RectI::new(
                prof_r.x + self.s(16.0),
                prof_r.y + self.s(40.0),
                pb_w,
                self.s(32.0),
            ),
            HitId::ExportProfile,
            tr(lang, "Експорт профілю", "Export profile"),
            true,
            false,
        );
        self.draw_pill_button(
            g,
            RectI::new(
                prof_r.x + self.s(28.0) + pb_w,
                prof_r.y + self.s(40.0),
                pb_w,
                self.s(32.0),
            ),
            HitId::ImportProfile,
            tr(lang, "Імпорт профілю", "Import profile"),
            false,
            false,
        );

        // Language (30 languages picker) & GitHub Releases Auto-Updater card
        y += prof_r.height + self.s(12.0);
        let lang_t = self.anim.set_lang_expanded(self.lang_picker_open);
        let picker_extra_h = 336.0 * lang_t;
        let upd_r = RectI::new(r.x, y, r.width, self.s(116.0 + picker_extra_h));
        self.draw_panel_card(g, upd_r, self.s(12.0));
        g.draw_string(
            tr(
                lang,
                "Мова інтерфейсу та оновлення (GitHub Releases)",
                "Interface language and updates (GitHub Releases)",
            ),
            &f_hdr,
            &hb,
            RectF::new(
                (upd_r.x + self.s(16.0)) as f32,
                (upd_r.y + self.s(12.0)) as f32,
                (upd_r.width - self.s(32.0)) as f32,
                self.s(20.0) as f32,
            ),
            &sf_l,
        );
        let chev = if self.lang_picker_open { "▴" } else { "▾" };
        let lang_lbl = format!(
            "{}: {} {}",
            tr(lang, "Мова", "Language"),
            lang.native_short(),
            chev
        );
        self.draw_pill_button(
            g,
            RectI::new(
                upd_r.x + self.s(16.0),
                upd_r.y + self.s(40.0),
                pb_w,
                self.s(32.0),
            ),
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
                RectI::new(
                    upd_r.x + self.s(28.0) + pb_w,
                    upd_r.y + self.s(40.0),
                    pb_w,
                    self.s(32.0),
                ),
                HitId::ApplyUpdate,
                &format!("{} ({})", tr(lang, "Оновити зараз", "Update now"), tag),
                true,
                false,
            );
        } else {
            let chk_btn = RectI::new(
                upd_r.x + self.s(28.0) + pb_w,
                upd_r.y + self.s(40.0),
                pb_w,
                self.s(32.0),
            );
            self.draw_pill_button(
                g,
                chk_btn,
                HitId::CheckUpdate,
                if self.update_checking {
                    tr(lang, "    Перевірка...", "    Checking...")
                } else {
                    tr(lang, "Перевірити оновлення", "Check for updates")
                },
                false,
                false,
            );
            if self.update_checking {
                let sp_d = self.s(12.0);
                let sp_r = RectI::new(
                    chk_btn.x + self.s(16.0),
                    chk_btn.y + (chk_btn.height - sp_d) / 2,
                    sp_d,
                    sp_d,
                );
                let start_deg = self.anim.pulse_phase.to_degrees() % 360.0;
                let bg_pen = Pen::new(Color::argb(38, 237, 237, 237), 1.5);
                let fg_pen = Pen::new(pal.accent, 1.5);
                fg_pen.set_round_caps();
                g.draw_arc(&bg_pen, sp_r, 0.0, 360.0);
                g.draw_arc(&fg_pen, sp_r, start_deg, 110.0);
            }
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
        let f_meta = Font::new("Consolas", 7.8);
        let sub_b = SolidBrush::new(pal.text_muted);
        g.draw_string(
            &st_line,
            &f_meta,
            &sub_b,
            RectF::new(
                (upd_r.x + self.s(16.0)) as f32,
                (upd_r.y + self.s(80.0)) as f32,
                (upd_r.width - self.s(32.0)) as f32,
                self.s(24.0) as f32,
            ),
            &sf_l,
        );

        // Expandable 30-language selector grid (3 columns x 10 rows)
        if lang_t > 0.04 {
            let saved_l = g.save();
            g.set_clip_rect(RectF::from_rect(upd_r), COMBINE_MODE_INTERSECT);
            let div_y = upd_r.y + self.s(112.0);
            self.draw_hairline(g, upd_r.x + self.s(16.0), div_y, upd_r.width - self.s(32.0));

            let grid_x = upd_r.x + self.s(16.0);
            let grid_y = div_y + self.s(12.0);
            let cols = 3;
            let col_gap = self.s(8.0);
            let row_gap = self.s(4.0);
            let chip_w = (upd_r.width - self.s(32.0) - col_gap * (cols - 1)) / cols;
            let chip_h = self.s(28.0);
            let f_code = Font::new("Consolas", 7.4);
            let f_lname = Font::new("Segoe UI", 8.1);
            let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);

            for (idx, &item_lang) in Lang::ALL.iter().enumerate() {
                let col = (idx as i32) % cols;
                let row = (idx as i32) / cols;
                let lr = RectI::new(
                    grid_x + col * (chip_w + col_gap),
                    grid_y + row * (chip_h + row_gap),
                    chip_w,
                    chip_h,
                );
                let hit_id = HitId::SelectLanguage(item_lang);
                if self.lang_picker_open {
                    self.push_hit(hit_id, lr);
                }
                let active = item_lang == lang;
                let hov_t = self
                    .anim
                    .hover_progress(hit_id, self.hover_hit == Some(hit_id));
                if let Some(lp) = GraphicsPath::round_rect(lr, self.s(6.0)) {
                    let bg = SolidBrush::new(if active {
                        pal.accent_soft
                    } else {
                        lerp_color(pal.control_bg, pal.control_hover, hov_t)
                    });
                    let pen = Pen::new(
                        if active {
                            pal.accent
                        } else {
                            pal.control_border
                        },
                        if active { 1.3 } else { 1.0 },
                    );
                    g.fill_path(&bg, &lp);
                    g.draw_path(&pen, &lp);
                }
                let code_r = RectI::new(lr.x + self.s(6.0), lr.y + self.s(5.0), self.s(24.0), lr.height - self.s(10.0));
                if let Some(cp) = GraphicsPath::round_rect(code_r, self.s(4.0)) {
                    let cbg = SolidBrush::new(pal.input_bg);
                    g.fill_path(&cbg, &cp);
                }
                let cb = SolidBrush::new(if active { pal.accent } else { pal.text_muted });
                g.draw_string(item_lang.short_code(), &f_code, &cb, RectF::from_rect(code_r), &sf_c);
                let nb = SolidBrush::new(if active { pal.text_primary } else { pal.text_secondary });
                g.draw_string(
                    item_lang.native_short(),
                    &f_lname,
                    &nb,
                    RectF::new(
                        (code_r.right() + self.s(6.0)) as f32,
                        lr.y as f32,
                        (lr.right() - code_r.right() - self.s(10.0)) as f32,
                        lr.height as f32,
                    ),
                    &sf_l,
                );
            }
            g.restore(saved_l);
        }

        (upd_r.bottom() - r.y) + self.s(24.0)
    }

    // --- Tab 1: Desktop 2.0 Settings ---

    fn draw_tab_desktop2(&mut self, g: &Graphics, r: RectI) -> i32 {
        let pal = self.palette();
        let lang = self.lang();
        self.draw_section_heading(
            g,
            r.x,
            r.y,
            r.width,
            "Desktop 2.0",
            tr(
                lang,
                "Виклик шторки: Alt + ~ або верхній край чистого столу",
                "Toggle curtain with Alt + ~ or the top edge of a clean desktop",
            ),
        );

        let mut y = r.y + self.s(56.0);
        let c1 = RectI::new(r.x, y, r.width, self.s(188.0));
        self.draw_panel_card(g, c1, self.s(12.0));

        // Opacity slider
        let pct = (((1.0 - (self.veil_cfg.backdrop_alpha as f64 / 245.0)) * 100.0).round() as i32)
            .clamp(0, 100);
        let track = self.draw_labeled_slider(
            g,
            RectI::new(
                c1.x + self.s(16.0),
                c1.y + self.s(12.0),
                c1.width - self.s(32.0),
                self.s(48.0),
            ),
            tr(lang, "Прозорість фону шторки", "Curtain backdrop transparency"),
            pct,
            HitId::D2Slider,
        );
        if matches!(self.drag_slider, DragSlider::D2Backdrop(_)) {
            self.drag_slider = DragSlider::D2Backdrop(track);
        }
        self.draw_hairline(g, c1.x + self.s(16.0), c1.y + self.s(68.0), c1.width - self.s(32.0));

        // Grid vs Free mode
        let f_lbl = Font::new("Segoe UI", 8.6);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, false);
        let lb = SolidBrush::new(pal.text_primary);
        let row2_y = c1.y + self.s(80.0);
        g.draw_string(
            tr(lang, "Режим розташування іконок", "Icon layout mode"),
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

        let seg_w = self.s(104.0);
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
            tr(lang, "Сітка", "Grid"),
            self.veil_cfg.grid_snap_mode,
            false,
        );
        self.draw_pill_button(
            g,
            r_free,
            HitId::D2GridMode(false),
            tr(lang, "Вільно", "Free"),
            !self.veil_cfg.grid_snap_mode,
            false,
        );
        self.draw_hairline(g, c1.x + self.s(16.0), c1.y + self.s(124.0), c1.width - self.s(32.0));

        // Glass tint swatches
        let row3_y = c1.y + self.s(136.0);
        g.draw_string(
            tr(lang, "Відтінок димчастого скла", "Smoked glass tint"),
            &f_lbl,
            &lb,
            RectF::new(
                (c1.x + self.s(16.0)) as f32,
                row3_y as f32,
                self.s(210.0) as f32,
                self.s(32.0) as f32,
            ),
            &sf_l,
        );
        let tints = [
            (0, Color::rgb(46, 52, 74), tr(lang, "Обсидіан", "Obsidian")),
            (2, Color::rgb(138, 82, 128), tr(lang, "Аметист", "Amethyst")),
            (3, Color::rgb(38, 102, 152), tr(lang, "Сапфір", "Sapphire")),
        ];
        let chip_w = self.s(92.0);
        for (k, &(tid, col, name)) in tints.iter().enumerate() {
            let cr = RectI::new(
                c1.right()
                    - self.s(16.0)
                    - (3 - k as i32) * chip_w
                    - (2 - k as i32) * self.s(8.0),
                row3_y + self.s(2.0),
                chip_w,
                self.s(28.0),
            );
            self.push_hit(HitId::D2Swatch(tid), cr);
            let active = self.veil_cfg.glass_tint_index == tid;
            let hov_t = self
                .anim
                .hover_progress(HitId::D2Swatch(tid), self.hover_hit == Some(HitId::D2Swatch(tid)));
            if let Some(p) = GraphicsPath::round_rect(cr, self.s(8.0)) {
                let bg_c = if active {
                    pal.accent_soft
                } else {
                    lerp_color(pal.control_bg, pal.control_hover, hov_t)
                };
                let b = SolidBrush::new(bg_c);
                let pen = Pen::new(
                    if active {
                        pal.accent
                    } else {
                        pal.control_border
                    },
                    if active { 1.3 } else { 1.0 },
                );
                g.fill_path(&b, &p);
                g.draw_path(&pen, &p);
            }
            let dot = SolidBrush::new(col);
            let dsz = self.s(10.0);
            g.fill_ellipse_i(
                &dot,
                RectI::new(cr.x + self.s(10.0), cr.y + (cr.height - dsz) / 2, dsz, dsz),
            );
            let f_sm = Font::new("Segoe UI Semibold", 8.0);
            let tb = SolidBrush::new(pal.text_primary);
            g.draw_string(
                name,
                &f_sm,
                &tb,
                RectF::new(
                    (cr.x + self.s(26.0)) as f32,
                    cr.y as f32,
                    (cr.width - self.s(30.0)) as f32,
                    cr.height as f32,
                ),
                &sf_l,
            );
        }

        // Behavior toggles card
        y += c1.height + self.s(24.0);
        self.draw_group_label(g, r.x, y, tr(lang, "Поведінка", "Behaviour"));
        y += self.s(24.0);

        let c2 = RectI::new(r.x, y, r.width, self.s(88.0));
        self.draw_panel_card(g, c2, self.s(12.0));
        self.draw_toggle_row(
            g,
            RectI::new(
                c2.x + self.s(8.0),
                c2.y + self.s(4.0),
                c2.width - self.s(16.0),
                self.s(36.0),
            ),
            tr(
                lang,
                "Показувати верхню сенсорну плашку на чистому столі",
                "Show top sensor bar on a clean desktop",
            ),
            self.veil_cfg.top_edge_trigger_enabled,
            HitId::D2ToggleTopBar,
        );
        self.draw_hairline(g, c2.x + self.s(16.0), c2.y + self.s(44.0), c2.width - self.s(32.0));
        self.draw_toggle_row(
            g,
            RectI::new(
                c2.x + self.s(8.0),
                c2.y + self.s(48.0),
                c2.width - self.s(16.0),
                self.s(36.0),
            ),
            tr(
                lang,
                "Відкривати іконки та папки одним кліком",
                "Open icons and folders with a single click",
            ),
            self.veil_cfg.single_click_launch,
            HitId::D2ToggleSingleClick,
        );

        // Layout action buttons
        y += c2.height + self.s(16.0);
        let bw = (r.width - self.s(24.0)) / 3;
        self.draw_pill_button(
            g,
            RectI::new(r.x, y, bw, self.s(32.0)),
            HitId::D2RestoreBaseline,
            tr(lang, "Базові місця", "Restore layout"),
            true,
            false,
        );
        self.draw_pill_button(
            g,
            RectI::new(r.x + bw + self.s(12.0), y, bw, self.s(32.0)),
            HitId::D2SaveBaseline,
            tr(lang, "Запам'ятати", "Save baseline"),
            false,
            false,
        );
        self.draw_pill_button(
            g,
            RectI::new(
                r.x + (bw + self.s(12.0)) * 2,
                y,
                r.width - (bw + self.s(12.0)) * 2,
                self.s(32.0),
            ),
            HitId::D2ResyncExplorer,
            tr(lang, "Оновити з ОС", "Resync OS"),
            false,
            false,
        );
        (y + self.s(32.0) - r.y) + self.s(24.0)
    }

    // --- Tab 2: Media Widget Settings ---

    fn draw_tab_widget(&mut self, g: &Graphics, r: RectI) -> i32 {
        let lang = self.lang();
        self.draw_section_heading(
            g,
            r.x,
            r.y,
            r.width,
            "Aether Media Widget",
            tr(
                lang,
                "Плеєр для Spotify, YouTube Music, браузерів і Telegram",
                "Media overlay for Spotify, YouTube Music, browsers, and Telegram",
            ),
        );

        let mut y = r.y + self.s(56.0);
        let c1 = RectI::new(r.x, y, r.width, self.s(164.0));
        self.draw_panel_card(g, c1, self.s(12.0));

        let pct = ((((self.widget_cfg.card_alpha - 30) as f64 / 200.0) * 100.0).round() as i32)
            .clamp(0, 100);
        let track = self.draw_labeled_slider(
            g,
            RectI::new(
                c1.x + self.s(16.0),
                c1.y + self.s(12.0),
                c1.width - self.s(32.0),
                self.s(48.0),
            ),
            tr(lang, "Щільність скла картки", "Media card glass density"),
            pct,
            HitId::WidSlider,
        );
        if matches!(self.drag_slider, DragSlider::WidgetDensity(_)) {
            self.drag_slider = DragSlider::WidgetDensity(track);
        }
        self.draw_hairline(g, c1.x + self.s(16.0), c1.y + self.s(68.0), c1.width - self.s(32.0));

        self.draw_toggle_row(
            g,
            RectI::new(
                c1.x + self.s(8.0),
                c1.y + self.s(76.0),
                c1.width - self.s(16.0),
                self.s(36.0),
            ),
            tr(
                lang,
                "Компактний міні-режим плеєра",
                "Compact mini player mode",
            ),
            self.widget_cfg.compact_mode,
            HitId::WidToggleCompact,
        );
        self.draw_hairline(g, c1.x + self.s(16.0), c1.y + self.s(116.0), c1.width - self.s(32.0));

        self.draw_toggle_row(
            g,
            RectI::new(
                c1.x + self.s(8.0),
                c1.y + self.s(120.0),
                c1.width - self.s(16.0),
                self.s(36.0),
            ),
            tr(
                lang,
                "Закріпити поверх усіх вікон",
                "Pin always on top of other windows",
            ),
            self.widget_cfg.always_on_top,
            HitId::WidToggleAlwaysOnTop,
        );

        y += c1.height + self.s(16.0);
        let half_w = (r.width - self.s(12.0)) / 2;
        self.draw_pill_button(
            g,
            RectI::new(r.x, y, half_w, self.s(32.0)),
            HitId::WidResetPos,
            tr(
                lang,
                "Скинути позицію в правий кут",
                "Reset to bottom-right corner",
            ),
            true,
            false,
        );
        self.draw_pill_button(
            g,
            RectI::new(r.x + half_w + self.s(12.0), y, half_w, self.s(32.0)),
            HitId::WidToggleShow,
            tr(lang, "Показати або сховати", "Show or hide"),
            false,
            false,
        );
        (y + self.s(32.0) - r.y) + self.s(24.0)
    }

    // --- Tab 3: Control Center & Visual Themes ---

    fn draw_tab_dashboard(&mut self, g: &Graphics, r: RectI) -> i32 {
        let pal = self.palette();
        let lang = self.lang();
        self.draw_section_heading(
            g,
            r.x,
            r.y,
            r.width,
            tr(lang, "Control Center та оформлення", "Control Centre & appearance"),
            tr(
                lang,
                "Обери палітру для віджетів або застосуй пресет VS Code",
                "Choose a palette for the suite or apply a VS Code preset",
            ),
        );

        let (auto_swatch1, auto_swatch2) = self.cached_auto_swatches;

        let themes: [(&str, &str, Color); 6] = [
            (
                tr(lang, "Авто (шпалери)", "Auto (Wallpaper)"),
                tr(
                    lang,
                    "Адаптивна з Wallpaper Engine",
                    "Adaptive from Wallpaper Engine",
                ),
                auto_swatch1,
            ),
            (
                "Liquid Glass",
                tr(lang, "Прозора кришталева лінза", "Crystal frosted lens"),
                Color::rgb(224, 240, 255),
            ),
            (
                "Aether Eclipse",
                tr(lang, "Бурштиново-фіолетове затемнення", "Amber-violet eclipse"),
                Color::rgb(245, 169, 66),
            ),
            (
                "Misty Forest",
                tr(lang, "Смарагдовий туманний ліс", "Emerald misty forest"),
                Color::rgb(110, 205, 152),
            ),
            (
                "Catppuccin Mocha",
                tr(lang, "М'яка пастельна класика", "Soft pastel classic"),
                Color::rgb(203, 166, 247),
            ),
            (
                "Tokyo Night",
                tr(lang, "Неонова нічна палітра", "Neon night palette"),
                Color::rgb(122, 162, 247),
            ),
        ];

        let mut y = r.y + self.s(52.0);
        let gap = self.s(10.0);
        let col_w = (r.width - gap) / 2;
        let row_h = self.s(56.0);

        let f_t = Font::new("Segoe UI Semibold", 8.9);
        let f_s = Font::new("Segoe UI", 7.6);
        let f_chk = Font::new("Segoe UI Semibold", 8.5);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);
        let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);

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
            let hov_t = self.anim.hover_progress(
                HitId::DashSelectTheme(i),
                self.hover_hit == Some(HitId::DashSelectTheme(i)),
            );

            if let Some(p) = GraphicsPath::round_rect(tr, self.s(10.0)) {
                let bg_col = if active {
                    Color::argb(
                        (28.0 + 10.0 * hov_t).round() as u8,
                        swatch.r(),
                        swatch.g(),
                        swatch.b(),
                    )
                } else {
                    lerp_color(pal.card_bg, pal.control_bg, hov_t)
                };
                let border_col = if active {
                    swatch
                } else {
                    lerp_color(pal.card_border, pal.control_border, hov_t)
                };
                let bg = SolidBrush::new(bg_col);
                let pen = Pen::new(border_col, if active { 1.5 } else { 1.0 });
                g.fill_path(&bg, &p);
                g.draw_path(&pen, &p);
            }

            let orb_d = self.s(20.0);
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
            let open = Pen::new(Color::argb(120, 255, 255, 255), 1.0);
            g.draw_ellipse_i(&open, orb_r);

            let tb = SolidBrush::new(pal.text_primary);
            let sb = SolidBrush::new(pal.text_secondary);
            let text_w = tr.width - self.s(74.0);
            g.draw_string(
                name,
                &f_t,
                &tb,
                RectF::new(
                    (orb_r.right() + self.s(11.0)) as f32,
                    (tr.y + self.s(8.0)) as f32,
                    text_w as f32,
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
                    text_w as f32,
                    self.s(18.0) as f32,
                ),
                &sf_l,
            );

            if active {
                let chk_d = self.s(18.0);
                let chk_r = RectI::new(
                    tr.right() - self.s(12.0) - chk_d,
                    tr.y + (tr.height - chk_d) / 2,
                    chk_d,
                    chk_d,
                );
                let cb = SolidBrush::new(swatch);
                g.fill_ellipse_i(&cb, chk_r);
                let luma = 0.299 * (swatch.r() as f32)
                    + 0.587 * (swatch.g() as f32)
                    + 0.114 * (swatch.b() as f32);
                let ct = SolidBrush::new(if luma > 152.0 {
                    Color::rgb(15, 17, 22)
                } else {
                    Color::WHITE
                });
                g.draw_string("✓", &f_chk, &ct, RectF::from_rect(chk_r), &sf_c);
            }
        }

        // Weather city selector card (Open-Meteo)
        y += 3 * (row_h + gap) + self.s(16.0);
        self.draw_group_label(
            g,
            r.x,
            y,
            tr(lang, "Погода та інтеграції", "Weather and integrations"),
        );
        y += self.s(24.0);

        let w_r = RectI::new(r.x, y, r.width, self.s(84.0));
        self.draw_panel_card(g, w_r, self.s(12.0));
        let lbl_b = SolidBrush::new(pal.text_secondary);
        g.draw_string(
            tr(
                lang,
                "Місто Open-Meteo (порожньо — автовизначення за IP)",
                "Open-Meteo city (leave blank for automatic IP location)",
            ),
            &f_s,
            &lbl_b,
            RectF::new(
                (w_r.x + self.s(16.0)) as f32,
                (w_r.y + self.s(12.0)) as f32,
                (w_r.width - self.s(32.0)) as f32,
                self.s(18.0) as f32,
            ),
            &sf_l,
        );
        let btn_save_w = self.s(88.0);
        let btn_auto_w = self.s(72.0);
        let inp_w = w_r.width - self.s(48.0) - btn_save_w - btn_auto_w;
        let inp_r = RectI::new(w_r.x + self.s(16.0), w_r.y + self.s(40.0), inp_w, self.s(32.0));
        self.push_hit(HitId::DashEditCity, inp_r);
        if let Some(ip) = GraphicsPath::round_rect(inp_r, self.s(8.0)) {
            let ib = SolidBrush::new(pal.input_bg);
            let ipen = Pen::new(
                if self.editing_city {
                    pal.accent
                } else {
                    pal.control_border
                },
                if self.editing_city { 1.4 } else { 1.0 },
            );
            g.fill_path(&ib, &ip);
            g.draw_path(&ipen, &ip);
        }
        let f_inp = Font::new("Segoe UI", 8.6);
        let shown_city = if self.editing_city {
            format!("{}│", self.city_input_buf)
        } else if self.dash_cfg.weather_city.is_empty() {
            tr(
                lang,
                "Автоматично за IP",
                "Automatic by IP",
            )
            .to_string()
        } else {
            self.dash_cfg.weather_city.clone()
        };
        let inp_col = SolidBrush::new(
            if self.editing_city || !self.dash_cfg.weather_city.is_empty() {
                pal.text_primary
            } else {
                pal.text_muted
            },
        );
        g.draw_string(
            &shown_city,
            &f_inp,
            &inp_col,
            RectF::new(
                (inp_r.x + self.s(12.0)) as f32,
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
            tr(lang, "Зберегти", "Save"),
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
            tr(lang, "Авто IP", "Auto IP"),
            false,
            false,
        );

        // VS Code & Wallpaper extras card
        y += w_r.height + self.s(12.0);
        let ex_r = RectI::new(r.x, y, r.width, self.s(116.0));
        self.draw_panel_card(g, ex_r, self.s(12.0));

        g.draw_string(
            tr(
                lang,
                "Пресети VS Code (з автобекапом settings.json)",
                "VS Code presets (with automatic settings.json backup)",
            ),
            &f_s,
            &lbl_b,
            RectF::new(
                (ex_r.x + self.s(16.0)) as f32,
                (ex_r.y + self.s(12.0)) as f32,
                (ex_r.width - self.s(32.0)) as f32,
                self.s(18.0) as f32,
            ),
            &sf_l,
        );

        let bw = (ex_r.width - self.s(48.0)) / 3;
        let by = ex_r.y + self.s(36.0);
        self.draw_pill_button(
            g,
            RectI::new(ex_r.x + self.s(16.0), by, bw, self.s(32.0)),
            HitId::ApplyVsCode("aether_eclipse"),
            "Aether Eclipse",
            true,
            false,
        );
        self.draw_pill_button(
            g,
            RectI::new(ex_r.x + self.s(24.0) + bw, by, bw, self.s(32.0)),
            HitId::ApplyVsCode("tokyo_night"),
            "Tokyo Night",
            false,
            false,
        );
        self.draw_pill_button(
            g,
            RectI::new(ex_r.x + self.s(32.0) + bw * 2, by, bw, self.s(32.0)),
            HitId::ApplyVsCode("catppuccin_mocha"),
            "Catppuccin",
            false,
            false,
        );

        self.draw_pill_button(
            g,
            RectI::new(
                ex_r.x + self.s(16.0),
                ex_r.y + self.s(76.0),
                ex_r.width - self.s(32.0),
                self.s(28.0),
            ),
            HitId::OpenWallpaperFolder,
            tr(
                lang,
                "Відкрити папку WebGL-шпалер Aether Nocturne",
                "Open Aether Nocturne WebGL wallpaper folder",
            ),
            false,
            false,
        );

        // Aether Sync 2.0 — Ecosystem Theme Generator & Auto-Sync card
        y += ex_r.height + self.s(24.0);
        self.draw_group_label(
            g,
            r.x,
            y,
            tr(
                lang,
                "Aether Sync 2.0 — генератор тем",
                "Aether Sync 2.0 — theme generator",
            ),
        );
        y += self.s(24.0);

        let sync_rows: [(&str, bool, HitId); 6] = [
            (
                tr(
                    lang,
                    "Системний акцентний колір Windows 11 (DWM)",
                    "Windows 11 System Accent Colour (DWM)",
                ),
                self.suite_cfg.sync_windows_accent,
                HitId::ToggleSyncWinAccent,
            ),
            (
                tr(
                    lang,
                    "Кольорова схема Windows Terminal (Aether Sync)",
                    "Windows Terminal Colour Scheme (Aether Sync)",
                ),
                self.suite_cfg.sync_terminal_palette,
                HitId::ToggleSyncTerminal,
            ),
            (
                tr(
                    lang,
                    "Акцентна підсвітка VS Code (colorCustomizations)",
                    "VS Code Accent Highlights (colorCustomizations)",
                ),
                self.suite_cfg.sync_vscode_palette,
                HitId::ToggleSyncVsCode,
            ),
            (
                tr(
                    lang,
                    "Obsidian — живий CSS-сніпет (усі vault-и)",
                    "Obsidian — Live CSS Snippet (all vaults)",
                ),
                self.suite_cfg.sync_obsidian_theme,
                HitId::ToggleSyncObsidian,
            ),
            (
                tr(
                    lang,
                    "Discord — Vencord / Vesktop / Equicord / BetterDiscord",
                    "Discord — Vencord / Vesktop / Equicord / BetterDiscord",
                ),
                self.suite_cfg.sync_discord_theme,
                HitId::ToggleSyncDiscord,
            ),
            (
                tr(
                    lang,
                    "Firefox / Zen Browser (userChrome.css + user.js)",
                    "Firefox / Zen Browser (userChrome.css + user.js)",
                ),
                self.suite_cfg.sync_firefox_zen_theme,
                HitId::ToggleSyncFirefoxZen,
            ),
        ];

        let row_step = self.s(40.0);
        let eco_r = RectI::new(r.x, y, r.width, row_step * 6 + self.s(54.0));
        self.draw_panel_card(g, eco_r, self.s(10.0));

        for (idx, &(label, checked, hit)) in sync_rows.iter().enumerate() {
            let ry = eco_r.y + self.s(4.0) + (idx as i32) * row_step;
            if idx > 0 {
                self.draw_hairline(
                    g,
                    eco_r.x + self.s(14.0),
                    ry - self.s(2.0),
                    eco_r.width - self.s(28.0),
                );
            }
            self.draw_toggle_row(
                g,
                RectI::new(
                    eco_r.x + self.s(10.0),
                    ry,
                    eco_r.width - self.s(20.0),
                    self.s(36.0),
                ),
                label,
                checked,
                hit,
            );
        }

        let bar_div_y = eco_r.y + row_step * 6 + self.s(4.0);
        self.draw_hairline(
            g,
            eco_r.x + self.s(14.0),
            bar_div_y,
            eco_r.width - self.s(28.0),
        );
        let bar_y = bar_div_y + self.s(10.0);
        let bar_gap = self.s(10.0);
        let bar_inner = eco_r.width - self.s(28.0) - bar_gap;
        let btn_sync_w = (bar_inner * 60) / 100;
        let btn_dir_w = bar_inner - btn_sync_w;
        self.draw_pill_button(
            g,
            RectI::new(eco_r.x + self.s(16.0), bar_y, btn_sync_w, self.s(32.0)),
            HitId::SyncEcosystemNow,
            tr(lang, "Синхронізувати зараз", "Sync all now"),
            true,
            false,
        );
        self.draw_pill_button(
            g,
            RectI::new(
                eco_r.x + self.s(16.0) + btn_sync_w + bar_gap,
                bar_y,
                btn_dir_w,
                self.s(32.0),
            ),
            HitId::OpenThemesFolder,
            tr(lang, "Відкрити папку themes/", "Open themes/ folder"),
            false,
            false,
        );

        // Control Center Block Builder card
        y += eco_r.height + self.s(24.0);
        self.draw_group_label(
            g,
            r.x,
            y,
            tr(lang, "Конструктор Control Center", "Control Centre layout"),
        );
        y += self.s(24.0);

        let blk_count = self.dash_cfg.blocks.len() as i32;
        let row_h_b = self.s(36.0);
        let bld_h = self.s(52.0) + blk_count * row_h_b;
        let bld_r = RectI::new(r.x, y, r.width, bld_h);
        self.draw_panel_card(g, bld_r, self.s(12.0));

        self.draw_toggle_row(
            g,
            RectI::new(
                bld_r.x + self.s(8.0),
                bld_r.y + self.s(4.0),
                bld_r.width - self.s(16.0),
                self.s(36.0),
            ),
            tr(lang, "Погода в заголовку панелі (Open-Meteo)", "Header weather pill (Open-Meteo)"),
            self.dash_cfg.show_weather_pill,
            HitId::DashToggleWeatherPill,
        );
        self.draw_hairline(g, bld_r.x + self.s(16.0), bld_r.y + self.s(44.0), bld_r.width - self.s(32.0));

        let f_blk = Font::new("Segoe UI", 8.6);
        let f_idx = Font::new("Consolas", 8.0);
        let blk_tb = SolidBrush::new(pal.text_primary);
        let idx_tb = SolidBrush::new(pal.text_muted);
        let mut by_row = bld_r.y + self.s(48.0);
        let blocks_snap = self.dash_cfg.blocks.clone();
        for (i, blk) in blocks_snap.iter().enumerate() {
            if i > 0 {
                self.draw_hairline(g, bld_r.x + self.s(16.0), by_row, bld_r.width - self.s(32.0));
            }
            let rr = RectI::new(
                bld_r.x + self.s(16.0),
                by_row,
                bld_r.width - self.s(32.0),
                row_h_b,
            );
            let title = dash_block_title(lang, &blk.id);
            g.draw_string(
                &format!("{:02}", i + 1),
                &f_idx,
                &idx_tb,
                RectF::new(
                    (rr.x + self.s(4.0)) as f32,
                    rr.y as f32,
                    self.s(22.0) as f32,
                    rr.height as f32,
                ),
                &sf_l,
            );
            g.draw_string(
                title,
                &f_blk,
                &blk_tb,
                RectF::new(
                    (rr.x + self.s(28.0)) as f32,
                    rr.y as f32,
                    (rr.width - self.s(148.0)) as f32,
                    rr.height as f32,
                ),
                &sf_l,
            );
            let up_r = RectI::new(
                rr.right() - self.s(112.0),
                rr.y + self.s(4.0),
                self.s(26.0),
                rr.height - self.s(8.0),
            );
            let dn_r = RectI::new(
                rr.right() - self.s(82.0),
                rr.y + self.s(4.0),
                self.s(26.0),
                rr.height - self.s(8.0),
            );
            self.draw_pill_button(g, up_r, HitId::DashMoveBlock(i, -1), "↑", false, false);
            self.draw_pill_button(g, dn_r, HitId::DashMoveBlock(i, 1), "↓", false, false);
            let sw_r = RectI::new(
                rr.right() - self.s(44.0),
                rr.y + (rr.height - self.s(18.0)) / 2,
                self.s(36.0),
                self.s(18.0),
            );
            self.draw_switch(g, sw_r, HitId::DashToggleBlock(i), blk.enabled);
            by_row += row_h_b;
        }

        (bld_r.bottom() - r.y) + self.s(24.0)
    }

    // --- Reusable Discord / Antigravity UI Components ---

    fn draw_section_heading(
        &self,
        g: &Graphics,
        x: i32,
        y: i32,
        w: i32,
        title: &str,
        subtitle: &str,
    ) {
        let pal = self.palette();
        let f_h = Font::new("Segoe UI Semibold", 13.0);
        let f_s = Font::new("Segoe UI", 8.3);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);
        let tb = SolidBrush::new(pal.text_primary);
        let sb = SolidBrush::new(pal.text_secondary);
        g.draw_string(
            title,
            &f_h,
            &tb,
            RectF::new(x as f32, y as f32, w as f32, self.s(24.0) as f32),
            &sf_l,
        );
        g.draw_string(
            subtitle,
            &f_s,
            &sb,
            RectF::new(
                x as f32,
                (y + self.s(25.0)) as f32,
                w as f32,
                self.s(18.0) as f32,
            ),
            &sf_l,
        );
    }

    fn draw_group_label(&self, g: &Graphics, x: i32, y: i32, label: &str) {
        let pal = self.palette();
        let f = Font::new("Segoe UI Semibold", 8.2);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, false);
        let b = SolidBrush::new(pal.text_secondary);
        g.draw_string(
            label,
            &f,
            &b,
            RectF::new(
                x as f32,
                y as f32,
                self.s(420.0) as f32,
                self.s(16.0) as f32,
            ),
            &sf_l,
        );
    }

    fn draw_hairline(&self, g: &Graphics, x: i32, y: i32, w: i32) {
        let pal = self.palette();
        let pen = Pen::new(pal.divider, 1.0);
        g.draw_line(&pen, x as f32, y as f32, (x + w) as f32, y as f32);
    }

    fn draw_panel_card(&self, g: &Graphics, r: RectI, rad: i32) {
        let pal = self.palette();
        if let Some(p) = GraphicsPath::round_rect(r, rad) {
            let bg = SolidBrush::new(pal.card_bg);
            let pen = Pen::new(pal.card_border, 1.0);
            g.fill_path(&bg, &p);
            g.draw_path(&pen, &p);
        }
    }

    /// Signature detail: recessed monospace `<kbd>` keycap (4px radius, Consolas, 8% hairline).
    fn draw_kbd_chip(&self, g: &Graphics, x: i32, y: i32, h: i32, text: &str) -> i32 {
        let pal = self.palette();
        let chars = text.chars().count() as i32;
        let w = (self.s(16.0) + chars * self.s(5.6)).max(self.s(44.0));
        let kr = RectI::new(x, y, w, h);
        if let Some(p) = GraphicsPath::round_rect(kr, self.s(4.0)) {
            let bg = SolidBrush::new(pal.input_bg);
            let pen = Pen::new(pal.control_border, 1.0);
            g.fill_path(&bg, &p);
            g.draw_path(&pen, &p);
        }
        let f = Font::new("Consolas", 7.6);
        let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);
        let tb = SolidBrush::new(pal.text_secondary);
        g.draw_string(text, &f, &tb, RectF::from_rect(kr), &sf_c);
        w
    }

    /// Draws a keybind row card: module label on the left, recessed monospace `<kbd>` cap on the right.
    fn draw_hotkey_cell(
        &mut self,
        g: &Graphics,
        r: RectI,
        id: HitId,
        label: &str,
        key_text: &str,
        recording: bool,
    ) {
        self.push_hit(id, r);
        let pal = self.palette();
        let hov_t = self.anim.hover_progress(id, self.hover_hit == Some(id));

        if let Some(p) = GraphicsPath::round_rect(r, self.s(8.0)) {
            let bg = SolidBrush::new(if recording {
                pal.accent_soft
            } else {
                lerp_color(pal.control_bg, pal.control_hover, hov_t)
            });
            let pen = Pen::new(
                if recording {
                    pal.accent
                } else {
                    pal.control_border
                },
                if recording { 1.4 } else { 1.0 },
            );
            g.fill_path(&bg, &p);
            g.draw_path(&pen, &p);
        }

        let f_lbl = Font::new("Segoe UI Semibold", 8.3);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);
        let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, true);

        if recording {
            let tb = SolidBrush::new(pal.accent);
            g.draw_string(
                tr(self.lang(), "Натисни клавішу…", "Press a key…"),
                &f_lbl,
                &tb,
                RectF::from_rect(r),
                &sf_c,
            );
            return;
        }

        let chars = key_text.chars().count() as i32;
        let kbd_w = (self.s(16.0) + chars * self.s(5.6)).max(self.s(56.0));
        let kbd_h = self.s(22.0);
        let kbd_r = RectI::new(
            r.right() - self.s(8.0) - kbd_w,
            r.y + (r.height - kbd_h) / 2,
            kbd_w,
            kbd_h,
        );

        let tb = SolidBrush::new(pal.text_primary);
        g.draw_string(
            label,
            &f_lbl,
            &tb,
            RectF::new(
                (r.x + self.s(12.0)) as f32,
                r.y as f32,
                (r.width - kbd_w - self.s(24.0)) as f32,
                r.height as f32,
            ),
            &sf_l,
        );

        if let Some(kp) = GraphicsPath::round_rect(kbd_r, self.s(4.0)) {
            let kb = SolidBrush::new(pal.input_bg);
            let kpen = Pen::new(pal.control_border, 1.0);
            g.fill_path(&kb, &kp);
            g.draw_path(&kpen, &kp);
        }
        let f_k = Font::new("Consolas", 7.8);
        let ktb = SolidBrush::new(pal.text_primary);
        g.draw_string(key_text, &f_k, &ktb, RectF::from_rect(kbd_r), &sf_c);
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
        let pal = self.palette();
        let hov_t = self.anim.hover_progress(id, self.hover_hit == Some(id));

        if let Some(p) = GraphicsPath::round_rect(r, self.s(8.0)) {
            let bg_col = if danger {
                lerp_color(pal.danger_bg, pal.danger_hover, hov_t)
            } else if accent {
                lerp_color(pal.primary_btn_bg, pal.primary_btn_hover, hov_t)
            } else {
                lerp_color(pal.control_bg, pal.control_hover, hov_t)
            };

            let b = SolidBrush::new(bg_col);
            g.fill_path(&b, &p);

            if !accent {
                let rim_col = if danger {
                    lerp_color(pal.danger_border, pal.danger_fg, hov_t * 0.40)
                } else {
                    lerp_color(pal.control_border, Color::argb(46, 237, 237, 237), hov_t)
                };
                let pen = Pen::new(rim_col, 1.0);
                g.draw_path(&pen, &p);

                // Subtle 1px top inset highlight on dark buttons (depth without glow)
                let top_hi = Pen::new(Color::argb(20, 255, 255, 255), 1.0);
                g.draw_line(
                    &top_hi,
                    (r.x + self.s(8.0)) as f32,
                    (r.y + 1) as f32,
                    (r.right() - self.s(8.0)) as f32,
                    (r.y + 1) as f32,
                );
            }
        }

        let f = Font::new("Segoe UI Semibold", 8.3);
        let sf = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, true);
        let txt_col = if danger {
            pal.danger_fg
        } else if accent {
            pal.primary_btn_fg
        } else {
            pal.text_primary
        };
        let tb = SolidBrush::new(txt_col);
        g.draw_string(label, &f, &tb, RectF::from_rect(r), &sf);
    }

    fn draw_switch_visual(&mut self, g: &Graphics, r: RectI, id: HitId, on: bool) {
        let pal = self.palette();
        let t = self.anim.toggle_progress(id, on);
        let track_col = lerp_color(pal.switch_off, pal.accent, t);
        if let Some(p) = GraphicsPath::round_rect(r, r.height / 2) {
            let b = SolidBrush::new(track_col);
            g.fill_path(&b, &p);
        }
        let pad = self.s(3.0).max(2);
        let kd = (r.height - pad * 2).max(8);
        let x_off = (r.x + pad) as f32;
        let x_on = (r.right() - kd - pad) as f32;
        let kx = (x_off + (x_on - x_off) * t).round() as i32;
        let knob_col = lerp_color(Color::rgb(235, 238, 245), Color::WHITE, t);
        let kb = SolidBrush::new(knob_col);
        g.fill_ellipse_i(&kb, RectI::new(kx, r.y + pad, kd, kd));
    }

    fn draw_switch(&mut self, g: &Graphics, r: RectI, id: HitId, on: bool) {
        self.push_hit(id, r);
        self.draw_switch_visual(g, r, id, on);
    }

    fn draw_toggle_row(&mut self, g: &Graphics, r: RectI, label: &str, on: bool, id: HitId) {
        self.push_hit(id, r);
        let pal = self.palette();
        let hov_t = self.anim.hover_progress(id, self.hover_hit == Some(id));
        if hov_t > 0.01 {
            if let Some(hp) = GraphicsPath::round_rect(r, self.s(7.0)) {
                let hb = SolidBrush::new(Color::argb((14.0 * hov_t).round() as u8, 255, 255, 255));
                g.fill_path(&hb, &hp);
            }
        }
        let f = Font::new("Segoe UI", 8.8);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);
        let tb = SolidBrush::new(pal.text_primary);
        g.draw_string(
            label,
            &f,
            &tb,
            RectF::new(
                (r.x + self.s(8.0)) as f32,
                r.y as f32,
                (r.width - self.s(64.0)) as f32,
                r.height as f32,
            ),
            &sf_l,
        );

        let sw_w = self.s(38.0);
        let sw_h = self.s(20.0);
        let sw_r = RectI::new(
            r.right() - self.s(8.0) - sw_w,
            r.y + (r.height - sw_h) / 2,
            sw_w,
            sw_h,
        );
        self.draw_switch_visual(g, sw_r, id, on);
    }

    fn draw_labeled_slider(
        &mut self,
        g: &Graphics,
        r: RectI,
        label: &str,
        pct: i32,
        id: HitId,
    ) -> RectI {
        let pal = self.palette();
        let f_b = Font::new("Segoe UI Semibold", 8.6);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, false);
        let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);

        let tb = SolidBrush::new(pal.text_primary);
        g.draw_string(
            label,
            &f_b,
            &tb,
            RectF::new(
                r.x as f32,
                r.y as f32,
                (r.width - self.s(58.0)) as f32,
                self.s(20.0) as f32,
            ),
            &sf_l,
        );

        // Recessed monospace percentage badge (4px radius)
        let val_w = self.s(44.0);
        let val_h = self.s(20.0);
        let val_r = RectI::new(r.right() - val_w, r.y, val_w, val_h);
        if let Some(vp) = GraphicsPath::round_rect(val_r, self.s(4.0)) {
            let vbg = SolidBrush::new(pal.input_bg);
            let vpen = Pen::new(pal.control_border, 1.0);
            g.fill_path(&vbg, &vp);
            g.draw_path(&vpen, &vp);
        }
        let f_vm = Font::new("Consolas", 8.0);
        let vb = SolidBrush::new(pal.text_primary);
        g.draw_string(&format!("{}%", pct), &f_vm, &vb, RectF::from_rect(val_r), &sf_c);

        let th = self.s(4.0).max(4);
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
            let tr_b = SolidBrush::new(pal.input_bg);
            g.fill_path(&tr_b, &tp);
        }

        let fw = ((track.width as f64 * (pct as f64 / 100.0)).round() as i32).max(th);
        if let Some(fp) = GraphicsPath::round_rect(RectI::new(track.x, ty, fw, th), th / 2) {
            let fb = SolidBrush::new(pal.accent);
            g.fill_path(&fb, &fp);
        }

        // Crisp thumb without colored glow halo
        let td = self.s(14.0);
        let tx = track.x + (((track.width - td) as f64 * (pct as f64 / 100.0)).round() as i32);
        let thumb = RectI::new(tx, ty + (th - td) / 2, td, td);
        let th_b = SolidBrush::new(Color::rgb(237, 237, 237));
        let th_p = Pen::new(pal.accent, 1.5);
        g.fill_ellipse_i(&th_b, thumb);
        g.draw_ellipse_i(&th_p, thumb);

        track
    }
}
