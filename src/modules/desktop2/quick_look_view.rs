//! Quick Look floating Liquid Glass modal preview renderer (`Space` in Desktop 2.0).

use crate::gdip::{
    Color, Font, Graphics, GraphicsPath, LinearGradientBrush, Pen, PointI, RectF, RectI,
    SolidBrush, StringFormat, STRING_ALIGN_CENTER, STRING_ALIGN_FAR, STRING_ALIGN_NEAR,
};
use crate::i18n::tr;
use crate::modules::desktop2::model::QuickLookState;
use crate::modules::desktop2::window::AppState;
use crate::quick_preview::{format_size, PreviewContent};
use crate::theme::SuiteTheme;

impl AppState {
    pub(super) fn draw_quick_look_modal(&mut self, g: &Graphics, ql: &mut QuickLookState) {
        let th = self.theme.clone();
        let white_brush = SolidBrush::new(Color::WHITE);
        let sf = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_NEAR, false, true);
            let is_meta = matches!(ql.content, PreviewContent::Meta { .. });
            let mw = if is_meta {
                self.s(620.0).min(self.screen_w - self.s(80.0))
            } else {
                self.s(780.0).min(self.screen_w - self.s(80.0))
            };
            let mh = if is_meta {
                self.s(370.0).min(self.screen_h - self.s(110.0))
            } else {
                self.s(560.0).min(self.screen_h - self.s(100.0))
            };
            let mx = (self.screen_w - mw) / 2;
            let my = (self.screen_h - mh) / 2;
            let card = RectI::new(mx, my, mw, mh);
            ql.card_rect = card;
            ql.back_btn_rect = RectI::empty();
            ql.open_btn_rect = RectI::empty();
            ql.close_btn_rect = RectI::empty();
            ql.pdf_prev_rect = RectI::empty();
            ql.pdf_next_rect = RectI::empty();
            ql.toggle_mode_rect = RectI::empty();
            ql.row_rects.clear();

            let rad = self.s(18.0);
            for i in (1..=4).rev() {
                let sp = self.s(i as f32 * 3.0);
                let sr = RectI::new(
                    card.x - sp / 2,
                    card.y + self.s(i as f32 * 1.5),
                    card.width + sp,
                    card.height + sp / 2,
                );
                if let Some(p) = GraphicsPath::round_rect(sr, rad + sp / 2) {
                    let sb = SolidBrush::new(Color::argb(34, 2, 3, 10));
                    g.fill_path(&sb, &p);
                }
            }
            if let Some(cp) = GraphicsPath::round_rect(card, rad) {
                let bg = LinearGradientBrush::new_i(
                    PointI::new(card.x, card.y),
                    PointI::new(card.right(), card.bottom()),
                    SuiteTheme::with_alpha(th.bg_top, 242),
                    SuiteTheme::with_alpha(th.bg_bot, 248),
                );
                g.fill_path(&bg, &cp);
                let rim = Pen::new(SuiteTheme::with_alpha(th.rim_top, 160), 1.3);
                g.draw_path(&rim, &cp);
            }

            let hdr_h = self.s(48.0);
            let sep = Pen::new(Color::argb(38, 255, 255, 255), 1.0);
            g.draw_line(
                &sep,
                (card.x + self.s(16.0)) as f32,
                (card.y + hdr_h) as f32,
                (card.right() - self.s(16.0)) as f32,
                (card.y + hdr_h) as f32,
            );
            let f_hdr = Font::new("Segoe UI Semibold", 10.2);
            let f_sub = Font::new("Segoe UI", 7.8);
            let f_btn = Font::new("Segoe UI Symbol", 9.6);
            let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);
            let sf_r_align = StringFormat::new(STRING_ALIGN_FAR, STRING_ALIGN_CENTER, true, true);
            let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);
            let sub_b = SolidBrush::new(Color::argb(178, 195, 208, 235));
            let btn_bg_idle = SolidBrush::new(SuiteTheme::with_alpha(th.sub_top, 32));
            let btn_bg_hov = SolidBrush::new(SuiteTheme::with_alpha(th.accent1, 72));
            let btn_pen = Pen::new(SuiteTheme::with_alpha(th.sub_rim, 72), 1.0);

            let mut title_x = card.x + self.s(18.0);
            if !ql.history.is_empty() {
                let br = RectI::new(
                    card.x + self.s(14.0),
                    card.y + self.s(10.0),
                    self.s(28.0),
                    self.s(28.0),
                );
                ql.back_btn_rect = br;
                if let Some(bp) = GraphicsPath::round_rect(br, self.s(8.0)) {
                    g.fill_path(
                        if ql.hover_btn == 1 { &btn_bg_hov } else { &btn_bg_idle },
                        &bp,
                    );
                    g.draw_path(&btn_pen, &bp);
                }
                g.draw_string("←", &f_btn, &white_brush, RectF::from_rect(br), &sf_c);
                title_x = br.right() + self.s(10.0);
            }

            let close_r = RectI::new(
                card.right() - self.s(42.0),
                card.y + self.s(10.0),
                self.s(28.0),
                self.s(28.0),
            );
            ql.close_btn_rect = close_r;
            if let Some(bp) = GraphicsPath::round_rect(close_r, self.s(8.0)) {
                g.fill_path(
                    if ql.hover_btn == 3 { &btn_bg_hov } else { &btn_bg_idle },
                    &bp,
                );
                g.draw_path(&btn_pen, &bp);
            }
            g.draw_string("✕", &f_btn, &white_brush, RectF::from_rect(close_r), &sf_c);

            let open_r = RectI::new(
                close_r.x - self.s(34.0),
                card.y + self.s(10.0),
                self.s(28.0),
                self.s(28.0),
            );
            ql.open_btn_rect = open_r;
            if let Some(bp) = GraphicsPath::round_rect(open_r, self.s(8.0)) {
                g.fill_path(
                    if ql.hover_btn == 2 { &btn_bg_hov } else { &btn_bg_idle },
                    &bp,
                );
                g.draw_path(&btn_pen, &bp);
            }
            g.draw_string("↗", &f_btn, &white_brush, RectF::from_rect(open_r), &sf_c);

            let title_w = (open_r.x - title_x - self.s(12.0)).max(80);
            g.draw_string(
                &ql.title,
                &f_hdr,
                &white_brush,
                RectF::new(
                    title_x as f32,
                    (card.y + self.s(6.0)) as f32,
                    title_w as f32,
                    self.s(20.0) as f32,
                ),
                &sf_l,
            );
            g.draw_string(
                &ql.subtitle,
                &f_sub,
                &sub_b,
                RectF::new(
                    title_x as f32,
                    (card.y + self.s(26.0)) as f32,
                    title_w as f32,
                    self.s(16.0) as f32,
                ),
                &sf_l,
            );

            let lang = self.suite_cfg.lang();
            let body = RectI::new(
                card.x + self.s(18.0),
                card.y + hdr_h + self.s(10.0),
                card.width - self.s(36.0),
                card.height - hdr_h - self.s(22.0),
            );

            match &ql.content {
                PreviewContent::Loading { label } => {
                    let pill_w = self.s(260.0).min(body.width - self.s(24.0));
                    let pill_h = self.s(46.0);
                    let pr = RectI::new(
                        body.x + (body.width - pill_w) / 2,
                        body.y + (body.height - pill_h) / 2,
                        pill_w,
                        pill_h,
                    );
                    if let Some(pp) = GraphicsPath::round_rect(pr, self.s(14.0)) {
                        let pb = SolidBrush::new(Color::argb(38, 255, 255, 255));
                        let pen = Pen::new(SuiteTheme::with_alpha(self.theme.accent1, 140), 1.1);
                        g.fill_path(&pb, &pp);
                        g.draw_path(&pen, &pp);
                    }
                    g.draw_string(label, &f_sub, &white_brush, RectF::from_rect(pr), &sf_c);
                }
                PreviewContent::Image { bmp, dims } => {
                    let iw = bmp.width().max(1) as f64;
                    let ih = bmp.height().max(1) as f64;
                    let max_w = body.width as f64;
                    let max_h = (body.height - self.s(22.0)).max(40) as f64;
                    let sc = (max_w / iw).min(max_h / ih).min(1.0);
                    let dw = (iw * sc).round() as i32;
                    let dh = (ih * sc).round() as i32;
                    let dx = body.x + (body.width - dw) / 2;
                    let dy = body.y + ((body.height - self.s(22.0)) - dh) / 2;
                    g.draw_image_rect(bmp, RectI::new(dx, dy, dw, dh));
                    g.draw_string(
                        dims,
                        &f_sub,
                        &sub_b,
                        RectF::new(
                            body.x as f32,
                            (body.bottom() - self.s(18.0)) as f32,
                            body.width as f32,
                            self.s(18.0) as f32,
                        ),
                        &sf_c,
                    );
                }
                PreviewContent::Pdf {
                    bmp,
                    page_index,
                    page_count,
                    ..
                } => {
                    let footer_h = self.s(34.0);
                    let iw = bmp.width().max(1) as f64;
                    let ih = bmp.height().max(1) as f64;
                    let max_w = body.width as f64;
                    let max_h = (body.height - footer_h - self.s(8.0)).max(60) as f64;
                    let sc = (max_w / iw).min(max_h / ih).min(1.0);
                    let dw = (iw * sc).round() as i32;
                    let dh = (ih * sc).round() as i32;
                    let dx = body.x + (body.width - dw) / 2;
                    let dy = body.y + ((body.height - footer_h - self.s(6.0)) - dh) / 2;
                    let page_r = RectI::new(dx, dy, dw, dh);
                    let paper_b = SolidBrush::new(Color::WHITE);
                    g.fill_rect_i(&paper_b, page_r);
                    g.draw_image_rect(bmp, page_r);
                    let page_pen = Pen::new(Color::argb(95, 255, 255, 255), 1.0);
                    if let Some(pp) = GraphicsPath::round_rect(page_r, self.s(2.0)) {
                        g.draw_path(&page_pen, &pp);
                    }

                    let fy = body.bottom() - footer_h + self.s(4.0);
                    let btn_sz = self.s(26.0);
                    let cx = body.x + body.width / 2;
                    let prev_r = RectI::new(cx - self.s(88.0), fy, btn_sz, btn_sz);
                    let next_r = RectI::new(cx + self.s(62.0), fy, btn_sz, btn_sz);
                    ql.pdf_prev_rect = prev_r;
                    ql.pdf_next_rect = next_r;
                    for (r, bid, glyph) in [(prev_r, 4, "◀"), (next_r, 5, "▶")] {
                        if let Some(bp) = GraphicsPath::round_rect(r, self.s(7.0)) {
                            g.fill_path(
                                if ql.hover_btn == bid {
                                    &btn_bg_hov
                                } else {
                                    &btn_bg_idle
                                },
                                &bp,
                            );
                            g.draw_path(&btn_pen, &bp);
                        }
                        g.draw_string(glyph, &f_sub, &white_brush, RectF::from_rect(r), &sf_c);
                    }
                    let page_lbl = format!(
                        "{} {} / {}",
                        tr(lang, "Стор.", "Page"),
                        page_index + 1,
                        page_count
                    );
                    g.draw_string(
                        &page_lbl,
                        &f_sub,
                        &white_brush,
                        RectF::new(
                            (prev_r.right() + self.s(4.0)) as f32,
                            fy as f32,
                            (next_r.x - prev_r.right() - self.s(8.0)) as f32,
                            btn_sz as f32,
                        ),
                        &sf_c,
                    );
                }
                PreviewContent::DocxGallery {
                    bmp,
                    img_index,
                    img_entries,
                    caption,
                    alt_text_lines,
                    ..
                } => {
                    let footer_h = self.s(36.0);
                    let cap_h = if caption.is_empty() { 0 } else { self.s(20.0) };
                    let iw = bmp.width().max(1) as f64;
                    let ih = bmp.height().max(1) as f64;
                    let max_w = body.width as f64;
                    let max_h = (body.height - footer_h - cap_h - self.s(8.0)).max(60) as f64;
                    let sc = (max_w / iw).min(max_h / ih).min(1.0);
                    let dw = (iw * sc).round() as i32;
                    let dh = (ih * sc).round() as i32;
                    let dx = body.x + (body.width - dw) / 2;
                    let dy = body.y + cap_h + ((body.height - footer_h - cap_h - self.s(6.0)) - dh) / 2;
                    if !caption.is_empty() {
                        g.draw_string(
                            caption,
                            &f_sub,
                            &sub_b,
                            RectF::new(
                                body.x as f32,
                                body.y as f32,
                                body.width as f32,
                                cap_h as f32,
                            ),
                            &sf_c,
                        );
                    }
                    let page_r = RectI::new(dx, dy, dw, dh);
                    let paper_b = SolidBrush::new(Color::WHITE);
                    g.fill_rect_i(&paper_b, page_r);
                    g.draw_image_rect(bmp, page_r);
                    let page_pen = Pen::new(Color::argb(95, 255, 255, 255), 1.0);
                    if let Some(pp) = GraphicsPath::round_rect(page_r, self.s(2.0)) {
                        g.draw_path(&page_pen, &pp);
                    }

                    let fy = body.bottom() - footer_h + self.s(5.0);
                    let btn_sz = self.s(26.0);
                    let cx = body.x + body.width / 2;
                    if img_entries.len() > 1 {
                        let prev_r = RectI::new(cx - self.s(92.0), fy, btn_sz, btn_sz);
                        let next_r = RectI::new(cx + self.s(66.0), fy, btn_sz, btn_sz);
                        ql.pdf_prev_rect = prev_r;
                        ql.pdf_next_rect = next_r;
                        for (r, bid, glyph) in [(prev_r, 4, "◀"), (next_r, 5, "▶")] {
                            if let Some(bp) = GraphicsPath::round_rect(r, self.s(7.0)) {
                                g.fill_path(
                                    if ql.hover_btn == bid {
                                        &btn_bg_hov
                                    } else {
                                        &btn_bg_idle
                                    },
                                    &bp,
                                );
                                g.draw_path(&btn_pen, &bp);
                            }
                            g.draw_string(glyph, &f_sub, &white_brush, RectF::from_rect(r), &sf_c);
                        }
                        let page_lbl = format!(
                            "{} {} / {}",
                            tr(lang, "Зобр.", "Img"),
                            img_index + 1,
                            img_entries.len()
                        );
                        g.draw_string(
                            &page_lbl,
                            &f_sub,
                            &white_brush,
                            RectF::new(
                                (prev_r.right() + self.s(4.0)) as f32,
                                fy as f32,
                                (next_r.x - prev_r.right() - self.s(8.0)) as f32,
                                btn_sz as f32,
                            ),
                            &sf_c,
                        );
                    } else {
                        let lbl = format!("1 / 1  •  {} × {} px", bmp.width(), bmp.height());
                        g.draw_string(
                            &lbl,
                            &f_sub,
                            &sub_b,
                            RectF::new(body.x as f32, fy as f32, body.width as f32, btn_sz as f32),
                            &sf_c,
                        );
                    }

                    let has_real_text = alt_text_lines.iter().any(|l| !l.trim().is_empty());
                    if has_real_text {
                        let tw = self.s(88.0);
                        let tr_btn = RectI::new(body.right() - tw, fy, tw, btn_sz);
                        ql.toggle_mode_rect = tr_btn;
                        if let Some(bp) = GraphicsPath::round_rect(tr_btn, self.s(7.0)) {
                            g.fill_path(
                                if ql.hover_btn == 6 { &btn_bg_hov } else { &btn_bg_idle },
                                &bp,
                            );
                            g.draw_path(&btn_pen, &bp);
                        }
                        g.draw_string(
                            tr(lang, "≡ Текст", "≡ Text"),
                            &f_sub,
                            &white_brush,
                            RectF::from_rect(tr_btn),
                            &sf_c,
                        );
                    }
                }
                PreviewContent::CodeText { lines, truncated } => {
                    let f_code = Font::new("Cascadia Code", 8.4);
                    let code_b = SolidBrush::new(Color::rgb(228, 236, 250));
                    let ln_b = SolidBrush::new(Color::argb(110, 170, 185, 220));
                    let footer_h = self.s(18.0);
                    let view_h = (body.height - footer_h).max(40);
                    let lh = self.s(16.0);
                    let max_vis = (view_h / lh).max(1) as usize;
                    let max_scroll = lines.len().saturating_sub(max_vis);
                    if ql.scroll > max_scroll {
                        ql.scroll = max_scroll;
                    }
                    let sb_w = self.s(10.0);
                    let text_area_w = body.width - self.s(36.0) - sb_w;
                    for (i, line) in lines.iter().skip(ql.scroll).take(max_vis).enumerate() {
                        let ly = body.y + (i as i32) * lh;
                        g.draw_string(
                            &format!("{:>3}", ql.scroll + i + 1),
                            &f_code,
                            &ln_b,
                            RectF::new(body.x as f32, ly as f32, self.s(30.0) as f32, lh as f32),
                            &sf_r_align,
                        );
                        g.draw_string(
                            line,
                            &f_code,
                            &code_b,
                            RectF::new(
                                (body.x + self.s(36.0)) as f32,
                                ly as f32,
                                text_area_w as f32,
                                lh as f32,
                            ),
                            &sf_l,
                        );
                    }
                    if lines.len() > max_vis {
                        let track_x = body.right() - self.s(5.0);
                        let thumb_h = ((view_h as f64 * (max_vis as f64 / lines.len() as f64))
                            .round() as i32)
                            .max(self.s(24.0));
                        let ratio = ql.scroll as f64 / max_scroll.max(1) as f64;
                        let thumb_y = body.y + ((view_h - thumb_h) as f64 * ratio).round() as i32;
                        if let Some(tp) = GraphicsPath::round_rect(
                            RectI::new(track_x, thumb_y, self.s(4.0), thumb_h),
                            self.s(2.0),
                        ) {
                            let tb = SolidBrush::new(Color::argb(120, 210, 224, 255));
                            g.fill_path(&tb, &tp);
                        }
                    }
                    let footer_txt = if *truncated {
                        format!(
                            "{} {}-{} / {}+  •  {}",
                            tr(lang, "Рядки", "Lines"),
                            (ql.scroll + 1).min(lines.len().max(1)),
                            (ql.scroll + max_vis).min(lines.len()),
                            lines.len(),
                            tr(lang, "Колесо миші — прокрутка", "Scroll wheel to read")
                        )
                    } else {
                        format!(
                            "{} {}-{} / {}  •  {}",
                            tr(lang, "Рядки", "Lines"),
                            (ql.scroll + 1).min(lines.len().max(1)),
                            (ql.scroll + max_vis).min(lines.len()),
                            lines.len(),
                            tr(lang, "Space / Esc — закрити", "Space / Esc — Close")
                        )
                    };
                    g.draw_string(
                        &footer_txt,
                        &f_sub,
                        &sub_b,
                        RectF::new(
                            body.x as f32,
                            (body.bottom() - footer_h + self.s(2.0)) as f32,
                            body.width as f32,
                            footer_h as f32,
                        ),
                        &sf_c,
                    );
                }
                PreviewContent::DocumentText {
                    lines,
                    badge,
                    alt_images,
                    ..
                } => {
                    let f_doc = Font::new("Segoe UI", 9.4);
                    let doc_b = SolidBrush::new(Color::rgb(236, 240, 250));
                    let footer_h = if alt_images.is_empty() {
                        self.s(20.0)
                    } else {
                        self.s(30.0)
                    };
                    let view_h = (body.height - footer_h).max(40);
                    let lh = self.s(20.0);
                    let max_vis = (view_h / lh).max(1) as usize;
                    let max_scroll = lines.len().saturating_sub(max_vis);
                    if ql.scroll > max_scroll {
                        ql.scroll = max_scroll;
                    }
                    let sb_w = self.s(12.0);
                    let inner_r = RectI::new(body.x, body.y, body.width - sb_w, view_h);
                    if let Some(ip) = GraphicsPath::round_rect(inner_r, self.s(10.0)) {
                        let ib = SolidBrush::new(Color::argb(22, 255, 255, 255));
                        g.fill_path(&ib, &ip);
                    }
                    let pad = self.s(12.0);
                    let vis_rows = ((view_h - pad * 2) / lh).max(1) as usize;
                    for (i, line) in lines.iter().skip(ql.scroll).take(vis_rows).enumerate() {
                        let ly = body.y + pad + (i as i32) * lh;
                        g.draw_string(
                            line,
                            &f_doc,
                            &doc_b,
                            RectF::new(
                                (body.x + pad) as f32,
                                ly as f32,
                                (inner_r.width - pad * 2) as f32,
                                lh as f32,
                            ),
                            &sf_l,
                        );
                    }
                    if lines.len() > vis_rows {
                        let track_x = body.right() - self.s(5.0);
                        let max_sc = lines.len().saturating_sub(vis_rows);
                        if ql.scroll > max_sc {
                            ql.scroll = max_sc;
                        }
                        let thumb_h = ((view_h as f64 * (vis_rows as f64 / lines.len() as f64))
                            .round() as i32)
                            .max(self.s(24.0));
                        let ratio = ql.scroll as f64 / max_sc.max(1) as f64;
                        let thumb_y = body.y + ((view_h - thumb_h) as f64 * ratio).round() as i32;
                        if let Some(tp) = GraphicsPath::round_rect(
                            RectI::new(track_x, thumb_y, self.s(4.0), thumb_h),
                            self.s(2.0),
                        ) {
                            let tb = SolidBrush::new(Color::argb(120, 210, 224, 255));
                            g.fill_path(&tb, &tp);
                        }
                    }
                    let footer_txt = format!(
                        "{}  •  {}  •  {}",
                        badge,
                        tr(lang, "Колесо миші — прокрутка", "Scroll wheel to read"),
                        tr(lang, "Enter — відкрити", "Enter — Open")
                    );
                    let f_w = if alt_images.is_empty() {
                        body.width
                    } else {
                        body.width - self.s(134.0)
                    };
                    g.draw_string(
                        &footer_txt,
                        &f_sub,
                        &sub_b,
                        RectF::new(
                            body.x as f32,
                            (body.bottom() - footer_h + self.s(4.0)) as f32,
                            f_w as f32,
                            (footer_h - self.s(4.0)) as f32,
                        ),
                        if alt_images.is_empty() { &sf_c } else { &sf_l },
                    );
                    if !alt_images.is_empty() {
                        let bw = self.s(126.0);
                        let bh = self.s(24.0);
                        let br = RectI::new(body.right() - bw, body.bottom() - bh, bw, bh);
                        ql.toggle_mode_rect = br;
                        if let Some(bp) = GraphicsPath::round_rect(br, self.s(7.0)) {
                            g.fill_path(
                                if ql.hover_btn == 6 { &btn_bg_hov } else { &btn_bg_idle },
                                &bp,
                            );
                            g.draw_path(&btn_pen, &bp);
                        }
                        let lbl = format!(
                            "▣ {} ({})",
                            tr(lang, "Зображення", "Images"),
                            alt_images.len()
                        );
                        g.draw_string(&lbl, &f_sub, &white_brush, RectF::from_rect(br), &sf_c);
                    }
                }
                PreviewContent::FolderList {
                    entries,
                    total_count,
                    is_archive,
                } => {
                    let f_row = Font::new("Segoe UI", 9.0);
                    let f_ico = Font::new("Segoe UI Symbol", 10.0);
                    let footer_h = self.s(22.0);
                    let view_h = (body.height - footer_h).max(40);
                    let row_h = self.s(30.0);
                    let max_vis = (view_h / row_h).max(1) as usize;
                    let max_scroll = entries.len().saturating_sub(max_vis);
                    if ql.scroll > max_scroll {
                        ql.scroll = max_scroll;
                    }
                    let sb_w = if entries.len() > max_vis { self.s(12.0) } else { 0 };
                    let row_w = body.width - sb_w;
                    let row_hov_b = SolidBrush::new(Color::argb(38, 245, 185, 86));
                    let row_alt_b = SolidBrush::new(Color::argb(12, 255, 255, 255));
                    let col_dir = SolidBrush::new(Color::rgb(245, 190, 96));
                    let col_img = SolidBrush::new(Color::rgb(120, 214, 255));
                    let col_doc = SolidBrush::new(Color::rgb(172, 206, 255));
                    let col_arc = SolidBrush::new(Color::rgb(206, 165, 255));
                    let col_prg = SolidBrush::new(Color::rgb(175, 184, 205));
                    let col_dim = SolidBrush::new(Color::argb(150, 188, 200, 224));

                    if entries.is_empty() {
                        g.draw_string(
                            tr(lang, "Папка порожня", "Folder is empty"),
                            &f_row,
                            &sub_b,
                            RectF::new(
                                body.x as f32,
                                body.y as f32,
                                body.width as f32,
                                view_h as f32,
                            ),
                            &sf_c,
                        );
                    } else {
                        for (vis_i, entry) in
                            entries.iter().skip(ql.scroll).take(max_vis).enumerate()
                        {
                            let entry_idx = ql.scroll + vis_i;
                            let ry = body.y + (vis_i as i32) * row_h;
                            let rr = RectI::new(body.x, ry, row_w, row_h - self.s(2.0));
                            if !*is_archive {
                                ql.row_rects.push((entry_idx, rr));
                            }
                            if ql.hover_row == Some(entry_idx) && !*is_archive {
                                if let Some(rp) = GraphicsPath::round_rect(rr, self.s(7.0)) {
                                    g.fill_path(&row_hov_b, &rp);
                                }
                            } else if vis_i % 2 == 1 {
                                if let Some(rp) = GraphicsPath::round_rect(rr, self.s(7.0)) {
                                    g.fill_path(&row_alt_b, &rp);
                                }
                            }

                            let (glyph, g_brush) = if entry.is_dir {
                                ("▤", &col_dir)
                            } else if matches!(
                                entry.ext.as_str(),
                                "png" | "jpg" | "jpeg" | "bmp" | "gif" | "webp" | "ico" | "svg"
                            ) {
                                ("▣", &col_img)
                            } else if matches!(
                                entry.ext.as_str(),
                                "pdf" | "docx" | "doc" | "xlsx" | "pptx" | "txt" | "md" | "rtf"
                                    | "rs" | "py" | "js" | "ts" | "json" | "html" | "css" | "sql"
                            ) {
                                ("≡", &col_doc)
                            } else if matches!(
                                entry.ext.as_str(),
                                "zip" | "rar" | "7z" | "tar" | "gz" | "epub"
                            ) {
                                ("◈", &col_arc)
                            } else if entry.is_program {
                                ("⚙", &col_prg)
                            } else {
                                ("◻", &col_dim)
                            };

                            g.draw_string(
                                glyph,
                                &f_ico,
                                g_brush,
                                RectF::new(
                                    (rr.x + self.s(8.0)) as f32,
                                    rr.y as f32,
                                    self.s(22.0) as f32,
                                    rr.height as f32,
                                ),
                                &sf_c,
                            );

                            let right_w = self.s(96.0);
                            g.draw_string(
                                &entry.name,
                                &f_row,
                                &white_brush,
                                RectF::new(
                                    (rr.x + self.s(34.0)) as f32,
                                    rr.y as f32,
                                    (rr.width - self.s(44.0) - right_w).max(60) as f32,
                                    rr.height as f32,
                                ),
                                &sf_l,
                            );

                            let meta_txt = if entry.is_dir {
                                tr(lang, "Папка", "Folder").to_string()
                            } else {
                                format_size(entry.size_bytes)
                            };
                            let arrow_pad = if *is_archive { self.s(10.0) } else { self.s(22.0) };
                            g.draw_string(
                                &meta_txt,
                                &f_sub,
                                &col_dim,
                                RectF::new(
                                    (rr.right() - right_w - arrow_pad) as f32,
                                    rr.y as f32,
                                    right_w as f32,
                                    rr.height as f32,
                                ),
                                &sf_r_align,
                            );
                            if !*is_archive {
                                g.draw_string(
                                    "›",
                                    &f_row,
                                    &col_dim,
                                    RectF::new(
                                        (rr.right() - self.s(18.0)) as f32,
                                        rr.y as f32,
                                        self.s(14.0) as f32,
                                        rr.height as f32,
                                    ),
                                    &sf_c,
                                );
                            }
                        }
                    }

                    if entries.len() > max_vis {
                        let track_x = body.right() - self.s(5.0);
                        let thumb_h = ((view_h as f64 * (max_vis as f64 / entries.len() as f64))
                            .round() as i32)
                            .max(self.s(24.0));
                        let ratio = ql.scroll as f64 / max_scroll.max(1) as f64;
                        let thumb_y = body.y + ((view_h - thumb_h) as f64 * ratio).round() as i32;
                        if let Some(tp) = GraphicsPath::round_rect(
                            RectI::new(track_x, thumb_y, self.s(4.0), thumb_h),
                            self.s(2.0),
                        ) {
                            let tb = SolidBrush::new(Color::argb(120, 210, 224, 255));
                            g.fill_path(&tb, &tp);
                        }
                    }

                    let footer_txt = if *is_archive {
                        format!(
                            "{}: {}  •  {}",
                            tr(lang, "Елементів в архіві", "Archive items"),
                            total_count,
                            tr(lang, "Enter — відкрити", "Enter — Open")
                        )
                    } else {
                        tr(
                            lang,
                            "Клік по файлу/папці — перегляд вмісту  •  Backspace — назад  •  Enter — відкрити",
                            "Click file/folder to preview  •  Backspace — Back  •  Enter — Open",
                        )
                        .to_string()
                    };
                    g.draw_string(
                        &footer_txt,
                        &f_sub,
                        &sub_b,
                        RectF::new(
                            body.x as f32,
                            (body.bottom() - footer_h + self.s(4.0)) as f32,
                            body.width as f32,
                            footer_h as f32,
                        ),
                        &sf_c,
                    );
                }
                PreviewContent::Meta { lines } => {
                    if let Some(it) = self.items.get(ql.item_idx) {
                        if let Some(ref ic) = it.icon_bitmap {
                            let isz = self.s(64.0);
                            g.draw_image_rect(
                                ic,
                                RectI::new(
                                    body.x + (body.width - isz) / 2,
                                    body.y + self.s(18.0),
                                    isz,
                                    isz,
                                ),
                            );
                        }
                    }
                    let f_m = Font::new("Segoe UI", 9.0);
                    let mut ly = body.y + self.s(102.0);
                    for line in lines {
                        g.draw_string(
                            line,
                            &f_m,
                            &white_brush,
                            RectF::new(
                                body.x as f32,
                                ly as f32,
                                body.width as f32,
                                self.s(22.0) as f32,
                            ),
                            &sf,
                        );
                        ly += self.s(24.0);
                    }
                }
            }
    }
}
