//! Curtain, spatial desktop icons, pinned favorites dock, lasso & HUD renderer for Desktop 2.0.

use crate::gdip::{
    set_layered_bitmap, Bitmap, Color, Font, Graphics, GraphicsPath, LinearGradientBrush, Pen,
    PointI, RectF, RectI, SolidBrush, StringFormat, STRING_ALIGN_CENTER, STRING_ALIGN_NEAR,
};
use crate::modules::desktop2::model::SpatialDesktopItem;
use crate::modules::desktop2::window::AppState;
use crate::theme::SuiteTheme;
use crate::win_utils::scale;
pub(super) fn render_sensor_bar(w: i32, h: i32, line_col: Color, line_w: i32) -> Option<Bitmap> {
    let bmp = Bitmap::new(w, h)?;
    let g = Graphics::from_bitmap(&bmp)?;
    g.clear_transparent_and_setup();
    let hit = SolidBrush::new(Color::argb(2, 0, 0, 0));
    g.fill_rect_i(&hit, RectI::new(0, 0, w, h));
    let bar = SolidBrush::new(line_col);
    g.fill_rect_i(&bar, RectI::new((w - line_w) / 2, 0, line_w, 3));
    Some(bmp)
}

impl AppState {
    pub(super) fn redraw_layered_surface(&mut self, current_top_y: i32) {
        if self.veil_hwnd.0.is_null() {
            return;
        }
        let need_new = match &self.back_buffer {
            Some(b) => b.width() != self.screen_w || b.height() != self.screen_h,
            None => true,
        };
        if need_new {
            self.back_buffer = Bitmap::new(self.screen_w, self.screen_h);
        }
        let Some(bmp) = self.back_buffer.take() else {
            return;
        };
        let Some(g) = Graphics::from_bitmap(&bmp) else {
            self.back_buffer = Some(bmp);
            return;
        };
        g.clear_transparent_and_setup();

        // 0. World-locked Frosted Glass backdrop blur when enabled
        if self.suite_cfg.acrylic_blur_enabled {
            let screen_rect = RectI::new(
                self.mon_work_x,
                self.mon_work_y + current_top_y,
                self.screen_w,
                self.screen_h,
            );
            let _ = self.backdrop.draw_aligned(
                &g,
                RectI::new(0, 0, self.screen_w, self.screen_h),
                screen_rect,
                self.suite_cfg.acrylic_blur_opacity,
            );
        }

        // 1. Translucent smoked-glass gradient backdrop (synchronized with active SuiteTheme)
        let a_top = self.cfg.backdrop_alpha.clamp(2, 245) as u8;
        let a_bot = (((a_top as f64) * 1.14).round() as i32).clamp(2, 252) as u8;
        let th = self.theme.clone();
        let (c_top, c_bot) = match self.cfg.glass_tint_index {
            2 => (
                Color::argb(a_top, 22, 13, 26),
                Color::argb(a_bot, 11, 8, 17),
            ),
            3 => (Color::argb(a_top, 6, 17, 32), Color::argb(a_bot, 5, 10, 21)),
            _ => (
                SuiteTheme::with_alpha(th.bg_top, a_top),
                SuiteTheme::with_alpha(th.bg_bot, a_bot),
            ),
        };
        let bg = LinearGradientBrush::new_i(
            PointI::new(0, 0),
            PointI::new(0, self.screen_h),
            c_top,
            c_bot,
        );
        g.fill_rect_i(&bg, RectI::new(0, 0, self.screen_w, self.screen_h));

        // 2. Grid ghost preview when dragging in Grid Mode
        if self.is_dragging && self.drag_idx.is_some() && self.cfg.grid_snap_mode {
            let gm = self.current_grid_metrics();
            let gc = gm.phys_to_col(self.drag_cur_x);
            let gr = gm.phys_to_row(self.drag_cur_y);
            let gx = gm
                .col_to_phys_x(gc)
                .min(self.screen_w - self.s(78.0));
            let gy = gm
                .row_to_phys_y(gr)
                .min(self.screen_h - self.s(84.0));
            let ghost_rect = RectI::new(gx, gy, self.s(72.0), self.s(78.0));
            if let Some(gp) = GraphicsPath::round_rect(ghost_rect, self.s(8.0)) {
                let gb = SolidBrush::new(Color::argb(22, 255, 255, 255));
                let gpen = Pen::new(Color::argb(55, 255, 255, 255), 1.5);
                g.fill_path(&gb, &gp);
                g.draw_path(&gpen, &gp);
            }
        }

        // 3. Draw all Desktop Icons & Clean Unboxed White Labels
        let icon_px = self.s(44.0);
        let font = Font::new("Segoe UI", 8.75);
        let sf = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_NEAR, false, true);
        let white_brush = SolidBrush::new(Color::WHITE);
        let shadow_brush = SolidBrush::new(Color::argb(220, 0, 0, 0));
        let dim_white = SolidBrush::new(Color::argb(48, 255, 255, 255));
        let hover_brush = SolidBrush::new(Color::argb(24, 255, 255, 255));
        let match_brush = SolidBrush::new(Color::argb(46, 255, 255, 255));

        let filtering = !self.type_buffer.is_empty();
        let query_lower = self.type_buffer.to_lowercase();
        let group_drag = self.is_dragging
            && self
                .drag_idx
                .map_or(false, |d| self.selected_set.len() > 1 && self.selected_set.contains(&d));
        let group_dx = self.drag_cur_x - self.drag_orig_x;
        let group_dy = self.drag_cur_y - self.drag_orig_y;

        for (idx, it) in self.items.iter().enumerate() {
            if self.is_dragging
                && (self.drag_idx == Some(idx) || (group_drag && self.selected_set.contains(&idx)))
            {
                continue;
            }
            let dim = filtering && !it.display_name.to_lowercase().contains(&query_lower);
            let is_sel = self.selected_set.contains(&idx)
                || self.selected_idx == Some(idx)
                || self.rename_idx == Some(idx);
            let is_hov = !self.is_dragging && !self.lasso_active && self.hover_idx == Some(idx);

            Self::draw_single_item(
                &g,
                self.dpi,
                it,
                it.hit_rect,
                icon_px,
                &font,
                &sf,
                &white_brush,
                &shadow_brush,
                &dim_white,
                &hover_brush,
                &match_brush,
                dim,
                is_sel,
                is_hov,
            );
        }

        if self.is_dragging {
            if group_drag {
                for &idx in &self.selected_set {
                    if let Some(it) = self.items.get(idx) {
                        let drag_rect = RectI::new(
                            (it.hit_rect.x + group_dx).clamp(0, self.screen_w - it.hit_rect.width),
                            (it.hit_rect.y + group_dy).clamp(0, self.screen_h - it.hit_rect.height),
                            it.hit_rect.width,
                            it.hit_rect.height,
                        );
                        Self::draw_single_item(
                            &g,
                            self.dpi,
                            it,
                            drag_rect,
                            icon_px,
                            &font,
                            &sf,
                            &white_brush,
                            &shadow_brush,
                            &dim_white,
                            &hover_brush,
                            &match_brush,
                            false,
                            true,
                            false,
                        );
                    }
                }
            } else if let Some(d_idx) = self.drag_idx {
                if let Some(it) = self.items.get(d_idx) {
                    let drag_rect = RectI::new(
                        self.drag_cur_x,
                        self.drag_cur_y,
                        it.hit_rect.width,
                        it.hit_rect.height,
                    );
                    Self::draw_single_item(
                        &g,
                        self.dpi,
                        it,
                        drag_rect,
                        icon_px,
                        &font,
                        &sf,
                        &white_brush,
                        &shadow_brush,
                        &dim_white,
                        &hover_brush,
                        &match_brush,
                        false,
                        false,
                        false,
                    );
                }
            }
        }

        // 3b. Lasso selection translucent rectangle
        if self.lasso_active {
            let lr = self.lasso_rect();
            if let Some(lp) = GraphicsPath::round_rect(lr, self.s(6.0)) {
                let lb = SolidBrush::new(SuiteTheme::with_alpha(th.accent1, 46));
                let lpen = Pen::new(SuiteTheme::with_alpha(th.accent2, 195), 1.4);
                g.fill_path(&lb, &lp);
                g.draw_path(&lpen, &lp);
            }
        }

        // 3c. Pinned Favorites Glass Dock at top-center
        self.pin_hit_rects.clear();
        let mut pinned_indices: Vec<usize> = Vec::new();
        for pk in &self.cfg.pinned_keys {
            let pkl = pk.to_lowercase();
            if let Some(idx) = self.items.iter().position(|it| it.key.to_lowercase() == pkl) {
                pinned_indices.push(idx);
            }
        }
        let has_dock = !pinned_indices.is_empty();
        if has_dock {
            let tile_sz = self.s(40.0);
            let tile_gap = self.s(6.0);
            let pad_x = self.s(14.0);
            let dock_w = pad_x * 2
                + self.s(22.0)
                + (pinned_indices.len() as i32) * tile_sz
                + ((pinned_indices.len() as i32 - 1).max(0)) * tile_gap;
            let dock_h = self.s(50.0);
            let dock_r = RectI::new((self.screen_w - dock_w) / 2, self.s(12.0), dock_w, dock_h);

            if let Some(dp) = GraphicsPath::round_rect(dock_r, dock_h / 2) {
                let db = LinearGradientBrush::new_i(
                    PointI::new(dock_r.x, dock_r.y),
                    PointI::new(dock_r.x, dock_r.bottom()),
                    SuiteTheme::with_alpha(th.bg_top, 212),
                    SuiteTheme::with_alpha(th.bg_bot, 228),
                );
                let dpen = Pen::new(SuiteTheme::with_alpha(th.rim_top, 135), 1.2);
                g.fill_path(&db, &dp);
                g.draw_path(&dpen, &dp);
            }

            let star_f = Font::new("Segoe UI Symbol", 10.0);
            let star_b = SolidBrush::new(th.accent1);
            let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);
            g.draw_string(
                "★",
                &star_f,
                &star_b,
                RectF::new(
                    (dock_r.x + self.s(10.0)) as f32,
                    dock_r.y as f32,
                    self.s(18.0) as f32,
                    dock_h as f32,
                ),
                &sf_c,
            );

            let mut tx = dock_r.x + pad_x + self.s(20.0);
            let ty = dock_r.y + (dock_h - tile_sz) / 2;
            let p_ico = self.s(28.0);
            for idx in pinned_indices {
                let tr = RectI::new(tx, ty, tile_sz, tile_sz);
                self.pin_hit_rects.push((idx, tr));
                if self.pin_hover_idx == Some(idx) {
                    if let Some(hp) = GraphicsPath::round_rect(tr, self.s(10.0)) {
                        let hb = SolidBrush::new(SuiteTheme::with_alpha(th.accent1, 56));
                        g.fill_path(&hb, &hp);
                    }
                }
                if let Some(ref bmp) = self.items[idx].icon_bitmap {
                    let ir = RectI::new(
                        tr.x + (tile_sz - p_ico) / 2,
                        tr.y + (tile_sz - p_ico) / 2,
                        p_ico,
                        p_ico,
                    );
                    g.draw_image_rect(bmp, ir);
                }
                tx += tile_sz + tile_gap;
            }
        }

        // 4. Inline Rename, Type-to-find, or HUD toast pill at top-center
        let rename_badge = self.rename_idx.map(|_| {
            format!(
                "{} {}│",
                crate::i18n::tr(self.suite_cfg.lang(), "✎ Перейменування:", "✎ Rename:"),
                self.rename_buffer
            )
        });
        let hud_badge = if let Some(ref rb) = rename_badge {
            rb.as_str()
        } else if filtering {
            self.type_buffer.as_str()
        } else if let Some(pidx) = self.pin_hover_idx {
            self.items
                .get(pidx)
                .map(|i| i.display_name.as_str())
                .unwrap_or("")
        } else {
            self.toast_text.as_str()
        };
        if !hud_badge.is_empty() {
            let (tw, th) = g.measure_string(hud_badge, &font, 1600.0, &sf);
            let pw = (tw as i32) + self.s(32.0);
            let ph = (th as i32) + self.s(12.0);
            let pill_y = if has_dock { self.s(70.0) } else { self.s(20.0) };
            let pill_r = RectI::new((self.screen_w - pw) / 2, pill_y, pw, ph);
            if let Some(pp) = GraphicsPath::round_rect(pill_r, ph / 2) {
                let pb = SolidBrush::new(SuiteTheme::with_alpha(self.theme.bg_top, 232));
                let ppen = Pen::new(SuiteTheme::with_alpha(self.theme.accent1, 175), 1.5);
                g.fill_path(&pb, &pp);
                g.draw_path(&ppen, &pp);
            }
            g.draw_string(
                hud_badge,
                &font,
                &white_brush,
                RectF::new(
                    pill_r.x as f32,
                    (pill_r.y + self.s(5.0)) as f32,
                    pill_r.width as f32,
                    pill_r.height as f32,
                ),
                &sf,
            );
        }

        // 5. Quick Look floating Liquid Glass modal preview (Space)
        if let Some(mut ql) = self.quick_look.take() {
            self.draw_quick_look_modal(&g, &mut ql);
            self.quick_look = Some(ql);
        }

        drop(g);
        set_layered_bitmap(
            self.veil_hwnd,
            &bmp,
            self.mon_work_x,
            self.mon_work_y + current_top_y,
        );
        self.back_buffer = Some(bmp);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_single_item(
        g: &Graphics,
        dpi: f32,
        it: &SpatialDesktopItem,
        rect: RectI,
        icon_px: i32,
        font: &Font,
        sf: &StringFormat,
        white_brush: &SolidBrush,
        shadow_brush: &SolidBrush,
        dim_white: &SolidBrush,
        hover_brush: &SolidBrush,
        match_brush: &SolidBrush,
        dim: bool,
        is_selected: bool,
        is_hovered: bool,
    ) {
        if is_selected {
            if let Some(gp) = GraphicsPath::round_rect(rect, scale(7.0, dpi)) {
                g.fill_path(match_brush, &gp);
            }
        } else if is_hovered {
            if let Some(gp) = GraphicsPath::round_rect(rect, scale(7.0, dpi)) {
                g.fill_path(hover_brush, &gp);
            }
        }

        let icon_x = rect.x + (rect.width - icon_px) / 2;
        let icon_y = rect.y + scale(4.0, dpi);
        let dst = RectI::new(icon_x, icon_y, icon_px, icon_px);

        if let Some(ref bmp) = it.icon_bitmap {
            if dim {
                g.draw_image_with_alpha(bmp, dst, 0.2);
            } else {
                g.draw_image_rect(bmp, dst);
            }
        }

        let text_top = icon_y + icon_px + scale(4.0, dpi);
        let extra_w = scale(6.0, dpi);
        let text_rect = RectF::new(
            (rect.x - extra_w) as f32,
            text_top as f32,
            (rect.width + extra_w * 2) as f32,
            scale(36.0, dpi) as f32,
        );
        let shadow_rect = RectF::new(
            text_rect.x + 1.5,
            text_rect.y + 1.5,
            text_rect.width,
            text_rect.height,
        );

        if !dim {
            g.draw_string(&it.display_name, font, shadow_brush, shadow_rect, sf);
        }
        g.draw_string(
            &it.display_name,
            font,
            if dim { dim_white } else { white_brush },
            text_rect,
            sf,
        );
    }
}
