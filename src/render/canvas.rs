//! Backend-agnostic 2D vector & typography `Canvas` abstraction (LSP / DIP).
//!
//! Implemented by both:
//! - `Direct2DCanvas` (`src/render/d2d.rs`) — GPU-accelerated Direct2D + DirectWrite over
//!   32bpp premultiplied `LayeredSurface` DIBSections (with single-pass color emoji support).
//! - `GdiPlusCanvas` (`src/render/gdiplus.rs`) — automatic GDI+ fallback adapter.

use crate::gdip::{Bitmap, Color, PointF, RectF, RectI};

/// Identifies which rendering backend executed a draw pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderBackend {
    Direct2D,
    GdiPlus,
}

/// Horizontal / vertical alignment for text layout inside a bounding rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextAlign {
    Near,
    Center,
    Far,
}

/// Font & paragraph specification independent of DirectWrite / GDI+ handles.
#[derive(Clone, Copy, Debug)]
pub struct TextStyle<'a> {
    pub family: &'a str,
    /// Font size in typographical points (same unit as `gdip::Font::new`, 1 pt = 96/72 px).
    pub size_pt: f32,
    pub h_align: TextAlign,
    pub v_align: TextAlign,
    pub no_wrap: bool,
    pub ellipsis: bool,
    /// Enables Windows 11 full-color emoji glyphs in the same DirectWrite pass.
    pub color_emoji: bool,
}

impl<'a> TextStyle<'a> {
    pub const fn new(
        family: &'a str,
        size_pt: f32,
        h_align: TextAlign,
        v_align: TextAlign,
        no_wrap: bool,
        ellipsis: bool,
    ) -> Self {
        Self {
            family,
            size_pt,
            h_align,
            v_align,
            no_wrap,
            ellipsis,
            color_emoji: true,
        }
    }

    pub const fn single_line(family: &'a str, size_pt: f32, h_align: TextAlign) -> Self {
        Self::new(family, size_pt, h_align, TextAlign::Center, true, true)
    }

    pub const fn centered(family: &'a str, size_pt: f32) -> Self {
        Self::new(
            family,
            size_pt,
            TextAlign::Center,
            TextAlign::Center,
            true,
            false,
        )
    }
}

/// Paint source for fills and strokes.
#[derive(Clone, Copy)]
pub enum Brush<'a> {
    Solid(Color),
    Linear {
        p0: PointF,
        p1: PointF,
        /// `(position in 0.0..=1.0, color)` stops. Must have >= 2 entries.
        stops: &'a [(f32, Color)],
    },
    Radial {
        center: PointF,
        rx: f32,
        ry: f32,
        inner: Color,
        outer: Color,
    },
}

/// Unified 2D Liquid Glass drawing interface.
pub trait Canvas {
    fn backend(&self) -> RenderBackend;

    /// Clears the entire render target to fully transparent (`#00000000`).
    fn clear_transparent(&mut self);

    /// Fills an axis-aligned rectangle.
    fn fill_rect(&mut self, rect: RectF, brush: &Brush<'_>);

    /// Fills a rounded rectangle (clamps `radius` automatically to half of `min(width, height)`).
    fn fill_round_rect(&mut self, rect: RectF, radius: f32, brush: &Brush<'_>);

    /// Strokes a rounded rectangle outline.
    fn stroke_round_rect(&mut self, rect: RectF, radius: f32, brush: &Brush<'_>, width: f32);

    /// Fills an ellipse inscribed in `rect`.
    fn fill_ellipse(&mut self, rect: RectF, brush: &Brush<'_>);

    /// Strokes an ellipse inscribed in `rect`.
    fn stroke_ellipse(&mut self, rect: RectF, brush: &Brush<'_>, width: f32);

    /// Fills a closed polygon defined by `points` (`len >= 3`).
    fn fill_polygon(&mut self, points: &[PointF], color: Color);

    /// Draws a straight line segment with optional round end caps.
    fn draw_line(
        &mut self,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        color: Color,
        width: f32,
        round_caps: bool,
    );

    /// Draws an elliptical arc inscribed in `rect` (`start_deg` clockwise from +X, `sweep_deg` clockwise).
    fn draw_arc(
        &mut self,
        rect: RectF,
        start_deg: f32,
        sweep_deg: f32,
        color: Color,
        width: f32,
        round_caps: bool,
    );

    /// Draws a string inside `rect` using the given `TextStyle` and solid `color`.
    fn draw_text(&mut self, text: &str, style: &TextStyle<'_>, color: Color, rect: RectF);

    /// Measures the rendered `(width, height)` in pixels for `text` constrained to `max_width`.
    fn measure_text(&mut self, text: &str, style: &TextStyle<'_>, max_width: f32) -> (f32, f32);

    /// Draws a GDI+ `Bitmap` into `dst`, optionally cropping `src` and applying opacity `alpha` (`0.0..=1.0`).
    fn draw_bitmap(&mut self, bmp: &Bitmap, dst: RectF, src: Option<RectF>, alpha: f32);

    /// Pushes an axis-aligned clip rectangle onto the clip stack.
    fn push_clip_rect(&mut self, rect: RectF);

    /// Pushes an antialiased rounded-rectangle clip mask onto the clip stack.
    fn push_clip_round_rect(&mut self, rect: RectF, radius: f32);

    /// Pops the most recently pushed clip (`push_clip_rect` or `push_clip_round_rect`).
    fn pop_clip(&mut self);
}

/// Ergonomic extension helpers for `dyn Canvas` so view code stays concise and readable.
pub trait CanvasExt {
    fn fill_rect_solid(&mut self, r: RectI, col: Color);
    fn fill_round_rect_i(&mut self, r: RectI, rad: i32, brush: &Brush<'_>);
    fn fill_round_rect_solid(&mut self, r: RectI, rad: i32, col: Color);
    fn stroke_round_rect_i(&mut self, r: RectI, rad: i32, brush: &Brush<'_>, width: f32);
    fn stroke_round_rect_solid(&mut self, r: RectI, rad: i32, col: Color, width: f32);
    fn fill_ellipse_solid(&mut self, r: RectI, col: Color);
    fn stroke_ellipse_solid(&mut self, r: RectI, col: Color, width: f32);
    fn fill_linear_rect_i(&mut self, r: RectI, p0: PointF, p1: PointF, c0: Color, c1: Color);
    fn fill_linear_round_rect_i(
        &mut self,
        r: RectI,
        rad: i32,
        p0: PointF,
        p1: PointF,
        c0: Color,
        c1: Color,
    );
    fn stroke_linear_round_rect_i(
        &mut self,
        r: RectI,
        rad: i32,
        p0: PointF,
        p1: PointF,
        c0: Color,
        c1: Color,
        width: f32,
    );
    fn fill_radial_ellipse(&mut self, r: RectF, inner: Color, outer: Color);
}

impl<C: Canvas + ?Sized> CanvasExt for C {
    #[inline]
    fn fill_rect_solid(&mut self, r: RectI, col: Color) {
        self.fill_rect(RectF::from_rect(r), &Brush::Solid(col));
    }

    #[inline]
    fn fill_round_rect_i(&mut self, r: RectI, rad: i32, brush: &Brush<'_>) {
        self.fill_round_rect(RectF::from_rect(r), rad as f32, brush);
    }

    #[inline]
    fn fill_round_rect_solid(&mut self, r: RectI, rad: i32, col: Color) {
        self.fill_round_rect(RectF::from_rect(r), rad as f32, &Brush::Solid(col));
    }

    #[inline]
    fn stroke_round_rect_i(&mut self, r: RectI, rad: i32, brush: &Brush<'_>, width: f32) {
        self.stroke_round_rect(RectF::from_rect(r), rad as f32, brush, width);
    }

    #[inline]
    fn stroke_round_rect_solid(&mut self, r: RectI, rad: i32, col: Color, width: f32) {
        self.stroke_round_rect(RectF::from_rect(r), rad as f32, &Brush::Solid(col), width);
    }

    #[inline]
    fn fill_ellipse_solid(&mut self, r: RectI, col: Color) {
        self.fill_ellipse(RectF::from_rect(r), &Brush::Solid(col));
    }

    #[inline]
    fn stroke_ellipse_solid(&mut self, r: RectI, col: Color, width: f32) {
        self.stroke_ellipse(RectF::from_rect(r), &Brush::Solid(col), width);
    }

    #[inline]
    fn fill_linear_rect_i(&mut self, r: RectI, p0: PointF, p1: PointF, c0: Color, c1: Color) {
        let stops = [(0.0, c0), (1.0, c1)];
        self.fill_rect(RectF::from_rect(r), &Brush::Linear { p0, p1, stops: &stops });
    }

    #[inline]
    fn fill_linear_round_rect_i(
        &mut self,
        r: RectI,
        rad: i32,
        p0: PointF,
        p1: PointF,
        c0: Color,
        c1: Color,
    ) {
        let stops = [(0.0, c0), (1.0, c1)];
        self.fill_round_rect(
            RectF::from_rect(r),
            rad as f32,
            &Brush::Linear { p0, p1, stops: &stops },
        );
    }

    #[inline]
    fn stroke_linear_round_rect_i(
        &mut self,
        r: RectI,
        rad: i32,
        p0: PointF,
        p1: PointF,
        c0: Color,
        c1: Color,
        width: f32,
    ) {
        let stops = [(0.0, c0), (1.0, c1)];
        self.stroke_round_rect(
            RectF::from_rect(r),
            rad as f32,
            &Brush::Linear { p0, p1, stops: &stops },
            width,
        );
    }

    #[inline]
    fn fill_radial_ellipse(&mut self, r: RectF, inner: Color, outer: Color) {
        let center = PointF::new(r.x + r.width * 0.5, r.y + r.height * 0.5);
        self.fill_ellipse(
            r,
            &Brush::Radial {
                center,
                rx: (r.width * 0.5).max(1.0),
                ry: (r.height * 0.5).max(1.0),
                inner,
                outer,
            },
        );
    }
}
