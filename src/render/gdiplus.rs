//! GDI+ implementation of `Canvas` (automatic fallback backend and LSP peer to `Direct2DCanvas`).

use crate::gdip::{
    AsBrushPtr, Bitmap, Color, Font, Graphics, GraphicsPath, LinearGradientBrush,
    PathGradientBrush, Pen, PointF, PointI, RectF, RectI, SolidBrush, StringFormat,
    COMBINE_MODE_INTERSECT, STRING_ALIGN_CENTER, STRING_ALIGN_FAR, STRING_ALIGN_NEAR,
};

use super::canvas::{Brush, Canvas, RenderBackend, TextAlign, TextStyle};

pub struct GdiPlusCanvas<'a> {
    g: &'a Graphics,
    clip_stack: Vec<u32>,
}

impl<'a> GdiPlusCanvas<'a> {
    pub fn new(g: &'a Graphics) -> Self {
        Self {
            g,
            clip_stack: Vec::with_capacity(8),
        }
    }

    fn to_gdip_align(a: TextAlign) -> i32 {
        match a {
            TextAlign::Near => STRING_ALIGN_NEAR,
            TextAlign::Center => STRING_ALIGN_CENTER,
            TextAlign::Far => STRING_ALIGN_FAR,
        }
    }

    fn make_linear(p0: PointF, p1: PointF, stops: &[(f32, Color)]) -> Option<LinearGradientBrush> {
        if stops.is_empty() {
            return None;
        }
        let first = stops[0].1;
        let last = stops[stops.len() - 1].1;
        let pi0 = PointI::new(p0.x.round() as i32, p0.y.round() as i32);
        let mut pi1 = PointI::new(p1.x.round() as i32, p1.y.round() as i32);
        if pi0.x == pi1.x && pi0.y == pi1.y {
            pi1.y += 1;
        }
        let lg = LinearGradientBrush::new_i(pi0, pi1, first, last);
        if stops.len() > 2 {
            let cols: Vec<Color> = stops.iter().map(|&(_, c)| c).collect();
            let pos: Vec<f32> = stops.iter().map(|&(p, _)| p).collect();
            lg.set_blend(&cols, &pos);
        }
        Some(lg)
    }

    fn make_pen(brush: &Brush<'_>, width: f32) -> Option<Pen> {
        let w = width.max(0.5);
        match *brush {
            Brush::Solid(c) => Some(Pen::new(c, w)),
            Brush::Linear { p0, p1, stops } => {
                let lg = Self::make_linear(p0, p1, stops)?;
                Some(Pen::from_brush(&lg, w))
            }
            Brush::Radial { inner, .. } => Some(Pen::new(inner, w)),
        }
    }

    fn with_brush<F>(&self, brush: &Brush<'_>, f: F)
    where
        F: FnOnce(&dyn AsBrushPtr),
    {
        match *brush {
            Brush::Solid(c) => {
                let b = SolidBrush::new(c);
                f(&b);
            }
            Brush::Linear { p0, p1, stops } => {
                if let Some(lg) = Self::make_linear(p0, p1, stops) {
                    f(&lg);
                }
            }
            Brush::Radial {
                center,
                rx,
                ry,
                inner,
                outer,
            } => {
                let x = (center.x - rx).round() as i32;
                let y = (center.y - ry).round() as i32;
                let w = (rx * 2.0).round().max(2.0) as i32;
                let h = (ry * 2.0).round().max(2.0) as i32;
                if let Some(ep) = GraphicsPath::ellipse(x, y, w, h) {
                    if let Some(pgb) = PathGradientBrush::from_path(&ep, inner, outer) {
                        f(&pgb);
                    }
                }
            }
        }
    }

    #[inline]
    fn rect_f_to_i(r: RectF) -> RectI {
        RectI::new(
            r.x.round() as i32,
            r.y.round() as i32,
            r.width.round() as i32,
            r.height.round() as i32,
        )
    }
}

impl<'a> Drop for GdiPlusCanvas<'a> {
    fn drop(&mut self) {
        while let Some(st) = self.clip_stack.pop() {
            self.g.restore(st);
        }
    }
}

impl<'a> Canvas for GdiPlusCanvas<'a> {
    fn backend(&self) -> RenderBackend {
        RenderBackend::GdiPlus
    }

    fn clear_transparent(&mut self) {
        self.g.clear_transparent_and_setup();
    }

    fn fill_rect(&mut self, rect: RectF, brush: &Brush<'_>) {
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        self.with_brush(brush, |b| self.g.fill_rect_f(b, rect));
    }

    fn fill_round_rect(&mut self, rect: RectF, radius: f32, brush: &Brush<'_>) {
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        let ri = Self::rect_f_to_i(rect);
        let rad = radius.round() as i32;
        if rad <= 0 {
            self.fill_rect(rect, brush);
            return;
        }
        if let Some(p) = GraphicsPath::round_rect(ri, rad) {
            self.with_brush(brush, |b| self.g.fill_path(b, &p));
        }
    }

    fn stroke_round_rect(&mut self, rect: RectF, radius: f32, brush: &Brush<'_>, width: f32) {
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        let ri = Self::rect_f_to_i(rect);
        let rad = radius.round().max(1.0) as i32;
        if let (Some(p), Some(pen)) = (GraphicsPath::round_rect(ri, rad), Self::make_pen(brush, width))
        {
            self.g.draw_path(&pen, &p);
        }
    }

    fn fill_ellipse(&mut self, rect: RectF, brush: &Brush<'_>) {
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        self.with_brush(brush, |b| self.g.fill_ellipse_f(b, rect));
    }

    fn stroke_ellipse(&mut self, rect: RectF, brush: &Brush<'_>, width: f32) {
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        if let Some(pen) = Self::make_pen(brush, width) {
            self.g.draw_ellipse_f(&pen, rect);
        }
    }

    fn fill_polygon(&mut self, points: &[PointF], color: Color) {
        if points.len() < 3 {
            return;
        }
        let b = SolidBrush::new(color);
        self.g.fill_polygon(&b, points);
    }

    fn draw_line(
        &mut self,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        color: Color,
        width: f32,
        round_caps: bool,
    ) {
        let pen = Pen::new(color, width.max(0.5));
        if round_caps {
            pen.set_round_caps();
        }
        self.g.draw_line(&pen, x1, y1, x2, y2);
    }

    fn draw_arc(
        &mut self,
        rect: RectF,
        start_deg: f32,
        sweep_deg: f32,
        color: Color,
        width: f32,
        round_caps: bool,
    ) {
        let pen = Pen::new(color, width.max(0.5));
        if round_caps {
            pen.set_round_caps();
        }
        self.g
            .draw_arc(&pen, Self::rect_f_to_i(rect), start_deg, sweep_deg);
    }

    fn draw_text(&mut self, text: &str, style: &TextStyle<'_>, color: Color, rect: RectF) {
        if text.is_empty() || rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        let font = Font::new(style.family, style.size_pt);
        let sf = StringFormat::new(
            Self::to_gdip_align(style.h_align),
            Self::to_gdip_align(style.v_align),
            style.no_wrap,
            style.ellipsis,
        );
        let b = SolidBrush::new(color);
        self.g.draw_string(text, &font, &b, rect, &sf);
    }

    fn measure_text(&mut self, text: &str, style: &TextStyle<'_>, max_width: f32) -> (f32, f32) {
        if text.is_empty() {
            return (0.0, 0.0);
        }
        let font = Font::new(style.family, style.size_pt);
        let sf = StringFormat::new(
            Self::to_gdip_align(style.h_align),
            Self::to_gdip_align(style.v_align),
            style.no_wrap,
            style.ellipsis,
        );
        self.g.measure_string(text, &font, max_width, &sf)
    }

    fn draw_bitmap(&mut self, bmp: &Bitmap, dst: RectF, src: Option<RectF>, alpha: f32) {
        let a = alpha.clamp(0.0, 1.0);
        if a <= 0.001 || dst.width <= 0.0 || dst.height <= 0.0 {
            return;
        }
        let dst_i = Self::rect_f_to_i(dst);
        match src {
            Some(s) => {
                let src_i = Self::rect_f_to_i(s);
                if a >= 0.999 {
                    self.g.draw_image_crop(bmp, dst_i, src_i);
                } else {
                    self.g.draw_image_crop_alpha(bmp, dst_i, src_i, a);
                }
            }
            None => {
                if a >= 0.999 {
                    self.g.draw_image_rect(bmp, dst_i);
                } else {
                    self.g.draw_image_with_alpha(bmp, dst_i, a);
                }
            }
        }
    }

    fn push_clip_rect(&mut self, rect: RectF) {
        let st = self.g.save();
        self.g.set_clip_rect(rect, COMBINE_MODE_INTERSECT);
        self.clip_stack.push(st);
    }

    fn push_clip_round_rect(&mut self, rect: RectF, radius: f32) {
        let st = self.g.save();
        let ri = Self::rect_f_to_i(rect);
        let rad = radius.round().max(1.0) as i32;
        if let Some(p) = GraphicsPath::round_rect(ri, rad) {
            self.g.set_clip_path(&p, COMBINE_MODE_INTERSECT);
        }
        self.clip_stack.push(st);
    }

    fn pop_clip(&mut self) {
        if let Some(st) = self.clip_stack.pop() {
            self.g.restore(st);
        }
    }
}
