//! Curtain, spatial desktop icons, pinned favorites dock, lasso & HUD renderer for Desktop 2.0.
//! Powered by the backend-agnostic `Canvas` API (Direct2D + DirectWrite with automatic GDI+ fallback).

use crate::gdip::{Bitmap, Color, LayeredSurface, PointF, RectF, RectI};
use crate::modules::desktop2::model::{D2BgKey, SpatialDesktopItem};
use crate::modules::desktop2::window::AppState;
use crate::render::{draw_on_bitmap, draw_on_surface, Canvas, CanvasExt, TextAlign, TextStyle};
use crate::theme::SuiteTheme;
use crate::win_utils::scale;

pub(super) fn render_sensor_bar(w: i32, h: i32, line_col: Color, line_w: i32) -> Option<Bitmap> {
    let bmp = Bitmap::new(w, h)?;
    draw_on_bitmap(&bmp, true, |c| {
        c.fill_rect_solid(RectI::new(0, 0, w, h), Color::argb(2, 0, 0, 0));
        c.fill_rect_solid(RectI::new((w - line_w) / 2, 0, line_w, 3), line_col);
    });
    Some(bmp)
}

impl AppState {
    pub(super) fn redraw_layered_surface(&mut self, current_top_y: i32) {
        self.redraw_layered_surface_with_alpha(current_top_y, 255);
    }

    pub(super) fn redraw_layered_surface_with_alpha(
        &mut self,
        present_top_y: i32,
        const_alpha: u8,
    ) {
        if self.veil_hwnd.0.is_null() {
            return;
        }
        let w = self.screen_w;
        let h = self.screen_h;
        let need_new = match &self.surface {
            Some(s) => s.width() != w || s.height() != h,
            None => true,
        };
        if need_new {
            self.surface = LayeredSurface::new(w, h);
        }

        // 0 & 1. Static full-screen frosted backdrop + smoked-glass gradient cached in `PixelLayerCache`.
        let a_top = self.cfg.backdrop_alpha.clamp(2, 245) as u8;
        let a_bot = (((a_top as f64) * 1.14).round() as i32).clamp(2, 252) as u8;
        let th = self.theme.clone();
        let blur_on = self.suite_cfg.acrylic_blur_enabled;
        let blur_op = self.suite_cfg.acrylic_blur_opacity;
        let glass_tint = self.cfg.glass_tint_index;
        let mon_wx = self.mon_work_x;
        let mon_wy = self.mon_work_y;

        let bg_key = D2BgKey {
            screen_w: w,
            screen_h: h,
            blur_enabled: blur_on,
            blur_opacity: blur_op,
            backdrop_alpha: self.cfg.backdrop_alpha,
            glass_tint_index: glass_tint,
            bg_top: th.bg_top.0,
            bg_bot: th.bg_bot.0,
            backdrop_rev: self.backdrop_rev,
        };

        let (c_top, c_bot) = match glass_tint {
            2 => (Color::argb(a_top, 22, 13, 26), Color::argb(a_bot, 11, 8, 17)),
            3 => (Color::argb(a_top, 6, 17, 32), Color::argb(a_bot, 5, 10, 21)),
            _ => (
                SuiteTheme::with_alpha(th.bg_top, a_top),
                SuiteTheme::with_alpha(th.bg_bot, a_bot),
            ),
        };

        let curtain_density = (self.cfg.backdrop_alpha.clamp(2, 245) as f32 / 245.0).clamp(0.0, 1.0);
        let backdrop_ref = &mut self.backdrop;
        let bg_surf = self.bg_cache.get_or_rebuild_canvas(bg_key, w, h, |c| {
            let mut drew_blur = false;
            if blur_on {
                let screen_rect = RectI::new(mon_wx, mon_wy, w, h);
                let frost_alpha = (curtain_density * (0.28 + 0.54 * (blur_op as f32 / 220.0)))
                    .clamp(0.02, 0.82);
                drew_blur = backdrop_ref.draw_aligned_alpha_canvas(
                    c,
                    RectI::new(0, 0, w, h),
                    screen_rect,
                    blur_op,
                    frost_alpha,
                );
            }
            let (ct, cb) = if drew_blur {
                (
                    Color::argb(
                        ((c_top.a() as f32) * 0.74).round().clamp(2.0, 230.0) as u8,
                        c_top.r(),
                        c_top.g(),
                        c_top.b(),
                    ),
                    Color::argb(
                        ((c_bot.a() as f32) * 0.78).round().clamp(2.0, 240.0) as u8,
                        c_bot.r(),
                        c_bot.g(),
                        c_bot.b(),
                    ),
                )
            } else {
                (c_top, c_bot)
            };
            c.fill_linear_rect_i(
                RectI::new(0, 0, w, h),
                PointF::new(0.0, 0.0),
                PointF::new(0.0, h as f32),
                ct,
                cb,
            );
        });

        let Some(mut surf) = self.surface.take() else {
            return;
        };
        if let Some(bg_s) = bg_surf {
            surf.copy_from_surface(bg_s);
        } else {
            surf.clear_transparent();
        }

        draw_on_surface(&surf, false, |c| {
            // 2. Grid ghost preview when dragging in Grid Mode
            if self.is_dragging && self.drag_idx.is_some() && self.cfg.grid_snap_mode {
                let gm = self.current_grid_metrics();
                let gc = gm.phys_to_col(self.drag_cur_x);
                let gr = gm.phys_to_row(self.drag_cur_y);
                let gx = gm.col_to_phys_x(gc).min(self.screen_w - self.s(78.0));
                let gy = gm.row_to_phys_y(gr).min(self.screen_h - self.s(84.0));
                let ghost_rect = RectI::new(gx, gy, self.s(72.0), self.s(78.0));
                c.fill_round_rect_solid(ghost_rect, self.s(8.0), Color::argb(22, 255, 255, 255));
                c.stroke_round_rect_solid(
                    ghost_rect,
                    self.s(8.0),
                    Color::argb(55, 255, 255, 255),
                    1.5,
                );
            }

            // 3. Draw all Desktop Icons using cached pre-rendered icon+label tiles
            let icon_px = self.s(44.0);
            let label_style = TextStyle::new(
                "Segoe UI",
                8.75,
                TextAlign::Center,
                TextAlign::Near,
                false,
                true,
            );
            let hover_col = Color::argb(24, 255, 255, 255);
            let match_col = Color::argb(46, 255, 255, 255);

            let filtering = !self.type_buffer.is_empty();
            let query_lower = self.type_buffer.to_lowercase();
            let group_drag = self.is_dragging
                && self
                    .drag_idx
                    .map_or(false, |d| self.selected_set.len() > 1 && self.selected_set.contains(&d));
            let group_dx = self.drag_cur_x - self.drag_orig_x;
            let group_dy = self.drag_cur_y - self.drag_orig_y;
            let dpi = self.dpi;

            for (idx, it) in self.items.iter_mut().enumerate() {
                if it.hit_rect.is_empty() {
                    continue;
                }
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
                let rect = it.hit_rect;

                Self::draw_single_item(
                    c,
                    dpi,
                    it,
                    rect,
                    icon_px,
                    &label_style,
                    hover_col,
                    match_col,
                    dim,
                    is_sel,
                    is_hov,
                );
            }

            if self.is_dragging {
                if group_drag {
                    for &idx in &self.selected_set {
                        if let Some(it) = self.items.get_mut(idx) {
                            if it.hit_rect.is_empty() {
                                continue;
                            }
                            let drag_rect = RectI::new(
                                (it.hit_rect.x + group_dx)
                                    .clamp(0, self.screen_w - it.hit_rect.width),
                                (it.hit_rect.y + group_dy)
                                    .clamp(0, self.screen_h - it.hit_rect.height),
                                it.hit_rect.width,
                                it.hit_rect.height,
                            );
                            Self::draw_single_item(
                                c,
                                dpi,
                                it,
                                drag_rect,
                                icon_px,
                                &label_style,
                                hover_col,
                                match_col,
                                false,
                                true,
                                false,
                            );
                        }
                    }
                } else if let Some(d_idx) = self.drag_idx {
                    if let Some(it) = self.items.get_mut(d_idx) {
                        let drag_rect = RectI::new(
                            self.drag_cur_x,
                            self.drag_cur_y,
                            it.hit_rect.width,
                            it.hit_rect.height,
                        );
                        Self::draw_single_item(
                            c,
                            dpi,
                            it,
                            drag_rect,
                            icon_px,
                            &label_style,
                            hover_col,
                            match_col,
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
                c.fill_round_rect_solid(lr, self.s(6.0), SuiteTheme::with_alpha(th.accent1, 46));
                c.stroke_round_rect_solid(
                    lr,
                    self.s(6.0),
                    SuiteTheme::with_alpha(th.accent2, 195),
                    1.4,
                );
            }

            // 3c. Pinned Favorites Glass Dock at top-center
            self.pin_hit_rects.clear();
            let mut pinned_indices: Vec<usize> = Vec::new();
            for pk in &self.cfg.pinned_keys {
                if let Some(idx) = self.items.iter().position(|it| it.key.eq_ignore_ascii_case(pk)) {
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

                c.fill_linear_round_rect_i(
                    dock_r,
                    dock_h / 2,
                    PointF::new(dock_r.x as f32, dock_r.y as f32),
                    PointF::new(dock_r.x as f32, dock_r.bottom() as f32),
                    SuiteTheme::with_alpha(th.bg_top, 212),
                    SuiteTheme::with_alpha(th.bg_bot, 228),
                );
                c.stroke_round_rect_solid(
                    dock_r,
                    dock_h / 2,
                    SuiteTheme::with_alpha(th.rim_top, 135),
                    1.2,
                );

                let st_star = TextStyle::centered("Segoe UI Symbol", 10.0);
                c.draw_text(
                    "★",
                    &st_star,
                    th.accent1,
                    RectF::new(
                        (dock_r.x + self.s(10.0)) as f32,
                        dock_r.y as f32,
                        self.s(18.0) as f32,
                        dock_h as f32,
                    ),
                );

                let mut tx = dock_r.x + pad_x + self.s(20.0);
                let ty = dock_r.y + (dock_h - tile_sz) / 2;
                let p_ico = self.s(28.0);
                for idx in pinned_indices {
                    let tr = RectI::new(tx, ty, tile_sz, tile_sz);
                    self.pin_hit_rects.push((idx, tr));
                    if self.pin_hover_idx == Some(idx) {
                        c.fill_round_rect_solid(
                            tr,
                            self.s(10.0),
                            SuiteTheme::with_alpha(th.accent1, 56),
                        );
                    }
                    if let Some(ref bmp) = self.items[idx].icon_bitmap {
                        let ir = RectI::new(
                            tr.x + (tile_sz - p_ico) / 2,
                            tr.y + (tile_sz - p_ico) / 2,
                            p_ico,
                            p_ico,
                        );
                        c.draw_bitmap(bmp, RectF::from_rect(ir), None, 1.0);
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
                let hud_style = TextStyle::centered("Segoe UI", 8.75);
                let (tw, th_txt) = c.measure_text(hud_badge, &hud_style, 1600.0);
                let pw = (tw.ceil() as i32) + self.s(32.0);
                let ph = (th_txt.ceil() as i32) + self.s(14.0);
                let pill_y = if has_dock { self.s(70.0) } else { self.s(20.0) };
                let pill_r = RectI::new((self.screen_w - pw) / 2, pill_y, pw, ph);
                c.fill_round_rect_solid(
                    pill_r,
                    ph / 2,
                    SuiteTheme::with_alpha(self.theme.bg_top, 232),
                );
                c.stroke_round_rect_solid(
                    pill_r,
                    ph / 2,
                    SuiteTheme::with_alpha(self.theme.accent1, 175),
                    1.5,
                );
                c.draw_text(hud_badge, &hud_style, Color::WHITE, RectF::from_rect(pill_r));
            }

            // 5. Quick Look floating Liquid Glass modal preview (Space)
            if let Some(mut ql) = self.quick_look.take() {
                self.draw_quick_look_modal(c, &mut ql);
                self.quick_look = Some(ql);
            }
        });

        surf.present(
            self.veil_hwnd,
            self.mon_work_x,
            self.mon_work_y + present_top_y,
            const_alpha,
        );
        self.surface = Some(surf);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_single_item(
        c: &mut dyn Canvas,
        dpi: f32,
        it: &mut SpatialDesktopItem,
        rect: RectI,
        icon_px: i32,
        label_style: &TextStyle<'_>,
        hover_col: Color,
        match_col: Color,
        dim: bool,
        is_selected: bool,
        is_hovered: bool,
    ) {
        if is_selected {
            c.fill_round_rect_solid(rect, scale(7.0, dpi), match_col);
        } else if is_hovered {
            c.fill_round_rect_solid(rect, scale(7.0, dpi), hover_col);
        }

        let extra_w = scale(6.0, dpi);
        let top_pad = scale(4.0, dpi);
        let text_h = scale(36.0, dpi);
        let tile_w = (rect.width + extra_w * 2 + 2).max(1);
        let tile_h = (top_pad + icon_px + top_pad + text_h + 2)
            .max(rect.height)
            .max(1);
        let dpi_bits = dpi.to_bits();

        if it.tile_bmp.is_none() || it.tile_dpi_bits != dpi_bits {
            if let Some(tbmp) = Bitmap::new(tile_w, tile_h) {
                let icon_x = extra_w + (rect.width - icon_px) / 2;
                let icon_y = top_pad;
                let text_top = icon_y + icon_px + top_pad;
                let text_rect = RectF::new(
                    0.0,
                    text_top as f32,
                    (rect.width + extra_w * 2) as f32,
                    text_h as f32,
                );
                let shadow_rect = RectF::new(
                    1.5,
                    text_rect.y + 1.5,
                    text_rect.width,
                    text_rect.height,
                );
                draw_on_bitmap(&tbmp, true, |tc| {
                    if let Some(ref bmp) = it.icon_bitmap {
                        tc.draw_bitmap(
                            bmp,
                            RectF::from_rect(RectI::new(icon_x, icon_y, icon_px, icon_px)),
                            None,
                            1.0,
                        );
                    }
                    tc.draw_text(&it.display_name, label_style, Color::argb(220, 0, 0, 0), shadow_rect);
                    tc.draw_text(&it.display_name, label_style, Color::WHITE, text_rect);
                });
                it.tile_bmp = Some(tbmp);
                it.tile_dpi_bits = dpi_bits;
            }
        }

        let tile_dst = RectI::new(rect.x - extra_w, rect.y, tile_w, tile_h);
        if let Some(ref tile) = it.tile_bmp {
            c.draw_bitmap(tile, RectF::from_rect(tile_dst), None, if dim { 0.2 } else { 1.0 });
        }
    }
}
