//! Hardware-accelerated Direct2D + DirectWrite implementation of `Canvas`.
//!
//! Binds a thread-local `ID2D1DCRenderTarget` directly to a `LayeredSurface`'s top-down
//! 32bpp premultiplied BGRA `DIBSection` DC (`DXGI_FORMAT_B8G8R8A8_UNORM`,
//! `D2D1_ALPHA_MODE_PREMULTIPLIED`), delivering:
//! - Hardware-antialiased rounded rectangles, ellipses, paths, linear & radial gradients
//! - DirectWrite grayscale-antialiased typography (`D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE`)
//!   with native single-pass Windows 11 color emoji (`D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT`)
//! - Antialiased rounded-rectangle clipping via `ID2D1Layer` geometric masks
//! - Full compatibility with frameless `WS_EX_LAYERED` + `UpdateLayeredWindow`

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::ManuallyDrop;

use windows::core::{Interface, HRESULT, PCWSTR};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP,
    D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Brush, ID2D1DCRenderTarget, ID2D1Factory, ID2D1Geometry,
    ID2D1StrokeStyle, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE,
    D2D1_ARC_SIZE_SMALL, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES,
    D2D1_CAP_STYLE_FLAT, D2D1_CAP_STYLE_ROUND, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2, D2D1_LAYER_OPTIONS_NONE,
    D2D1_LAYER_PARAMETERS, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_LINE_JOIN_ROUND,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES, D2D1_SWEEP_DIRECTION_CLOCKWISE,
    D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_LIGHT,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_PARAGRAPH_ALIGNMENT_FAR, DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS,
    DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

use crate::gdip::{Bitmap, Color, LayeredSurface, PointF, RectF};
use crate::win_utils::{get_system_dpi_scale, to_wide};

use super::canvas::{Brush, Canvas, RenderBackend, TextAlign, TextStyle};

const D2DERR_RECREATE_TARGET: HRESULT = HRESULT(0x8899_000Cu32 as i32);

#[derive(Hash, PartialEq, Eq)]
struct FormatKey {
    family: String,
    weight: i32,
    size_tenths: i32,
    h_align: TextAlign,
    v_align: TextAlign,
    no_wrap: bool,
    ellipsis: bool,
}

const MAX_CACHED_D2D_BITMAPS: usize = 96;
const MAX_CACHED_D2D_BITMAP_BYTES: usize = 8 * 1024 * 1024;
/// Bitmaps larger than 1 MiB (preview photos, PDF pages, backdrops) occupy a single dedicated
/// slot instead of accumulating inside the icon HashMap.
const LARGE_D2D_BITMAP_THRESHOLD_BYTES: usize = 1024 * 1024;

struct D2dThreadCtx {
    factory: Option<ID2D1Factory>,
    dwrite: Option<IDWriteFactory>,
    rt: Option<ID2D1DCRenderTarget>,
    round_stroke: Option<ID2D1StrokeStyle>,
    formats: HashMap<FormatKey, IDWriteTextFormat>,
    bitmaps: HashMap<u64, (i32, i32, ID2D1Bitmap)>,
    bitmaps_bytes: usize,
    last_large_bitmap: Option<(u64, i32, i32, ID2D1Bitmap)>,
}

impl D2dThreadCtx {
    fn new() -> Self {
        let factory = unsafe {
            D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()
        };
        let dwrite = unsafe {
            DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED)
                .ok()
                .and_then(|u| u.cast::<IDWriteFactory>().ok())
        };
        let round_stroke = factory.as_ref().and_then(|f| {
            let props = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_FLAT,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                miterLimit: 10.0,
                ..Default::default()
            };
            unsafe { f.CreateStrokeStyle(&props, None).ok() }
        });
        Self {
            factory,
            dwrite,
            rt: None,
            round_stroke,
            formats: HashMap::with_capacity(32),
            bitmaps: HashMap::with_capacity(32),
            bitmaps_bytes: 0,
            last_large_bitmap: None,
        }
    }

    fn ensure_rt(&mut self) -> Option<(ID2D1Factory, IDWriteFactory, ID2D1DCRenderTarget, Option<ID2D1StrokeStyle>)> {
        let factory = self.factory.as_ref()?.clone();
        let dwrite = self.dwrite.as_ref()?.clone();
        if self.rt.is_none() {
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                // `ID2D1DCRenderTarget` always targets a CPU-memory GDI `DIBSection` for
                // `UpdateLayeredWindow`. Using `SOFTWARE` avoids loading a ~50 MB D3D11/GPU
                // driver context per process while preserving identical Direct2D + DirectWrite AA.
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: Default::default(),
            };
            let rt = unsafe { factory.CreateDCRenderTarget(&props).ok()? };
            unsafe {
                rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            }
            self.rt = Some(rt);
        }
        let rt = self.rt.as_ref()?.clone();
        Some((factory, dwrite, rt, self.round_stroke.clone()))
    }

    fn invalidate_rt(&mut self) {
        self.rt = None;
        self.bitmaps.clear();
        self.bitmaps_bytes = 0;
        self.last_large_bitmap = None;
    }

    fn get_text_format(&mut self, style: &TextStyle<'_>, dpi_scale: f32) -> Option<IDWriteTextFormat> {
        let dwrite = self.dwrite.as_ref()?;
        let (base_family, weight) = resolve_font_weight(style.family);
        // Match GDI+ `UnitPoint` scaling: points are 1/72 inch, scaled by physical monitor DPI (96 * dpi_scale)
        let size_px = (style.size_pt * (96.0 / 72.0) * dpi_scale.clamp(0.5, 4.0)).max(6.0);
        let key = FormatKey {
            family: base_family.to_string(),
            weight: weight.0,
            size_tenths: (size_px * 10.0).round() as i32,
            h_align: style.h_align,
            v_align: style.v_align,
            no_wrap: style.no_wrap,
            ellipsis: style.ellipsis,
        };
        if let Some(fmt) = self.formats.get(&key) {
            return Some(fmt.clone());
        }
        if self.formats.len() >= 96 {
            self.formats.clear();
        }
        let fam_w = to_wide(base_family);
        let loc_w = to_wide("en-us");
        let fmt = unsafe {
            dwrite
                .CreateTextFormat(
                    PCWSTR(fam_w.as_ptr()),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size_px,
                    PCWSTR(loc_w.as_ptr()),
                )
                .ok()?
        };
        unsafe {
            let _ = fmt.SetTextAlignment(match style.h_align {
                TextAlign::Near => DWRITE_TEXT_ALIGNMENT_LEADING,
                TextAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                TextAlign::Far => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            let _ = fmt.SetParagraphAlignment(match style.v_align {
                TextAlign::Near => DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                TextAlign::Center => DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                TextAlign::Far => DWRITE_PARAGRAPH_ALIGNMENT_FAR,
            });
            let _ = fmt.SetWordWrapping(if style.no_wrap {
                DWRITE_WORD_WRAPPING_NO_WRAP
            } else {
                DWRITE_WORD_WRAPPING_WRAP
            });
            if style.ellipsis {
                if let Ok(sign) = dwrite.CreateEllipsisTrimmingSign(&fmt) {
                    let trim = DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        delimiter: 0,
                        delimiterCount: 0,
                    };
                    let _ = fmt.SetTrimming(&trim, &sign);
                }
            }
        }
        self.formats.insert(key, fmt.clone());
        Some(fmt)
    }
}

thread_local! {
    static D2D_CTX: RefCell<D2dThreadCtx> = RefCell::new(D2dThreadCtx::new());
}

/// Drops the thread-local Direct2D DC render target and cached bitmap textures while a
/// window is hidden so idle modules keep minimal working-set RAM.
pub fn release_thread_caches() {
    D2D_CTX.with(|c| {
        if let Ok(mut ctx) = c.try_borrow_mut() {
            ctx.invalidate_rt();
        }
    });
}

fn resolve_font_weight(family: &str) -> (&str, DWRITE_FONT_WEIGHT) {
    if let Some(base) = family.strip_suffix(" Semibold") {
        (base, DWRITE_FONT_WEIGHT_SEMI_BOLD)
    } else if let Some(base) = family.strip_suffix(" SemiBold") {
        (base, DWRITE_FONT_WEIGHT_SEMI_BOLD)
    } else if let Some(base) = family.strip_suffix(" Bold") {
        (base, DWRITE_FONT_WEIGHT_BOLD)
    } else if let Some(base) = family.strip_suffix(" Light") {
        (base, DWRITE_FONT_WEIGHT_LIGHT)
    } else {
        (family, DWRITE_FONT_WEIGHT_NORMAL)
    }
}

#[inline]
fn to_d2d_color(c: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (c.r() as f32) / 255.0,
        g: (c.g() as f32) / 255.0,
        b: (c.b() as f32) / 255.0,
        a: (c.a() as f32) / 255.0,
    }
}

#[inline]
fn to_d2d_rect(r: RectF) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.x + r.width,
        bottom: r.y + r.height,
    }
}

#[inline]
fn to_d2d_point(p: PointF) -> D2D_POINT_2F {
    D2D_POINT_2F { x: p.x, y: p.y }
}

enum ClipKind {
    AxisAligned,
    Layer,
}

pub struct Direct2DCanvas {
    factory: ID2D1Factory,
    dwrite: IDWriteFactory,
    rt: ID2D1DCRenderTarget,
    round_stroke: Option<ID2D1StrokeStyle>,
    dpi_scale: f32,
    clip_stack: Vec<ClipKind>,
    active: bool,
}

impl Direct2DCanvas {
    /// Binds the thread-local `ID2D1DCRenderTarget` to `surface`'s premultiplied DIBSection DC
    /// and begins a Direct2D drawing session using the system DPI scale.
    pub fn try_begin(surface: &LayeredSurface, clear: bool) -> Option<Self> {
        Self::try_begin_with_dpi(surface, clear, get_system_dpi_scale())
    }

    /// Same as `try_begin`, with an explicit monitor DPI scale factor (`1.0` = 96 DPI, `1.5` = 144 DPI).
    pub fn try_begin_with_dpi(surface: &LayeredSurface, clear: bool, dpi_scale: f32) -> Option<Self> {
        let w = surface.width();
        let h = surface.height();
        if w <= 0 || h <= 0 || surface.hdc().is_invalid() {
            return None;
        }
        let (factory, dwrite, rt, round_stroke) = D2D_CTX.with(|c| c.borrow_mut().ensure_rt())?;
        let rc = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        unsafe {
            if rt.BindDC(surface.hdc(), &rc).is_err() {
                D2D_CTX.with(|c| c.borrow_mut().invalidate_rt());
                return None;
            }
            rt.BeginDraw();
            if clear {
                rt.Clear(Some(&D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                }));
            }
        }
        Some(Self {
            factory,
            dwrite,
            rt,
            round_stroke,
            dpi_scale: dpi_scale.clamp(0.5, 4.0),
            clip_stack: Vec::with_capacity(8),
            active: true,
        })
    }

    /// Explicitly finishes the Direct2D draw pass, returning `Ok(())` on success or `Err(hr)`
    /// if the render target was lost (`D2DERR_RECREATE_TARGET`) so caller can trigger fallback.
    pub fn finish(mut self) -> Result<(), HRESULT> {
        self.end_draw_inner()
    }

    fn end_draw_inner(&mut self) -> Result<(), HRESULT> {
        if !self.active {
            return Ok(());
        }
        self.active = false;
        while let Some(kind) = self.clip_stack.pop() {
            unsafe {
                match kind {
                    ClipKind::AxisAligned => self.rt.PopAxisAlignedClip(),
                    ClipKind::Layer => self.rt.PopLayer(),
                }
            }
        }
        let res = unsafe { self.rt.EndDraw(None, None) };
        if let Err(err) = res {
            if err.code() == D2DERR_RECREATE_TARGET {
                D2D_CTX.with(|c| c.borrow_mut().invalidate_rt());
            }
            return Err(err.code());
        }
        Ok(())
    }

    fn create_brush(&self, brush: &Brush<'_>) -> Option<ID2D1Brush> {
        unsafe {
            match *brush {
                Brush::Solid(c) => {
                    let b = self.rt.CreateSolidColorBrush(&to_d2d_color(c), None).ok()?;
                    b.cast::<ID2D1Brush>().ok()
                }
                Brush::Linear { p0, p1, stops } => {
                    if stops.is_empty() {
                        return None;
                    }
                    let d2d_stops: Vec<D2D1_GRADIENT_STOP> = stops
                        .iter()
                        .map(|&(pos, col)| D2D1_GRADIENT_STOP {
                            position: pos.clamp(0.0, 1.0),
                            color: to_d2d_color(col),
                        })
                        .collect();
                    let coll = self
                        .rt
                        .CreateGradientStopCollection(&d2d_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                        .ok()?;
                    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: to_d2d_point(p0),
                        endPoint: to_d2d_point(p1),
                    };
                    let b = self.rt.CreateLinearGradientBrush(&props, None, &coll).ok()?;
                    b.cast::<ID2D1Brush>().ok()
                }
                Brush::Radial {
                    center,
                    rx,
                    ry,
                    inner,
                    outer,
                } => {
                    let d2d_stops = [
                        D2D1_GRADIENT_STOP {
                            position: 0.0,
                            color: to_d2d_color(inner),
                        },
                        D2D1_GRADIENT_STOP {
                            position: 1.0,
                            color: to_d2d_color(outer),
                        },
                    ];
                    let coll = self
                        .rt
                        .CreateGradientStopCollection(&d2d_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                        .ok()?;
                    let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                        center: to_d2d_point(center),
                        gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                        radiusX: rx.max(1.0),
                        radiusY: ry.max(1.0),
                    };
                    let b = self.rt.CreateRadialGradientBrush(&props, None, &coll).ok()?;
                    b.cast::<ID2D1Brush>().ok()
                }
            }
        }
    }

    fn upload_bitmap(&self, bmp: &Bitmap) -> Option<ID2D1Bitmap> {
        let bw = bmp.width();
        let bh = bmp.height();
        if bw <= 0 || bh <= 0 {
            return None;
        }
        let bmp_id = bmp.cache_id();
        let pixel_bytes = (bw as usize).saturating_mul(bh as usize).saturating_mul(4);
        let is_large = pixel_bytes > LARGE_D2D_BITMAP_THRESHOLD_BYTES;
        if let Some(cached) = D2D_CTX.with(|c| {
            let ctx = c.borrow();
            if is_large {
                ctx.last_large_bitmap
                    .as_ref()
                    .and_then(|(id, w, h, tex)| (*id == bmp_id && *w == bw && *h == bh).then(|| tex.clone()))
            } else {
                ctx.bitmaps
                    .get(&bmp_id)
                    .and_then(|(w, h, tex)| (*w == bw && *h == bh).then(|| tex.clone()))
            }
        }) {
            return Some(cached);
        }

        let size = D2D_SIZE_U {
            width: bw as u32,
            height: bh as u32,
        };
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
        };

        // Zero-copy upload straight from GDI+ locked scanline buffer whenever stride is top-down (> 0)
        let created = bmp
            .with_locked_pargb_read(|scan0, stride| {
                if stride > 0 {
                    unsafe {
                        self.rt
                            .CreateBitmap(size, Some(scan0), stride as u32, &props)
                            .ok()
                    }
                } else {
                    None
                }
            })
            .flatten()
            .or_else(|| {
                let pixels = bmp.copy_pargb_pixels()?;
                unsafe {
                    self.rt
                        .CreateBitmap(
                            size,
                            Some(pixels.as_ptr() as *const c_void),
                            (bw * 4) as u32,
                            &props,
                        )
                        .ok()
                }
            })?;

        D2D_CTX.with(|c| {
            let mut ctx = c.borrow_mut();
            if is_large {
                // Single-slot cache for large preview/PDF/backdrop bitmaps: switching files
                // immediately frees the previous texture instead of growing to 200+ MB.
                ctx.last_large_bitmap = Some((bmp_id, bw, bh, created.clone()));
            } else {
                if ctx.bitmaps.len() >= MAX_CACHED_D2D_BITMAPS
                    || ctx.bitmaps_bytes.saturating_add(pixel_bytes) > MAX_CACHED_D2D_BITMAP_BYTES
                {
                    ctx.bitmaps.clear();
                    ctx.bitmaps_bytes = 0;
                }
                if ctx.bitmaps.insert(bmp_id, (bw, bh, created.clone())).is_none() {
                    ctx.bitmaps_bytes = ctx.bitmaps_bytes.saturating_add(pixel_bytes);
                }
            }
        });
        Some(created)
    }
}

impl Drop for Direct2DCanvas {
    fn drop(&mut self) {
        let _ = self.end_draw_inner();
    }
}

impl Canvas for Direct2DCanvas {
    fn backend(&self) -> RenderBackend {
        RenderBackend::Direct2D
    }

    fn clear_transparent(&mut self) {
        unsafe {
            self.rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
        }
    }

    fn fill_rect(&mut self, rect: RectF, brush: &Brush<'_>) {
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        if let Some(b) = self.create_brush(brush) {
            unsafe {
                self.rt.FillRectangle(&to_d2d_rect(rect), &b);
            }
        }
    }

    fn fill_round_rect(&mut self, rect: RectF, radius: f32, brush: &Brush<'_>) {
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        let r = radius.clamp(0.0, (rect.width.min(rect.height) * 0.5).max(0.0));
        if r <= 0.5 {
            self.fill_rect(rect, brush);
            return;
        }
        if let Some(b) = self.create_brush(brush) {
            let rr = D2D1_ROUNDED_RECT {
                rect: to_d2d_rect(rect),
                radiusX: r,
                radiusY: r,
            };
            unsafe {
                self.rt.FillRoundedRectangle(&rr, &b);
            }
        }
    }

    fn stroke_round_rect(&mut self, rect: RectF, radius: f32, brush: &Brush<'_>, width: f32) {
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        let r = radius.clamp(0.0, (rect.width.min(rect.height) * 0.5).max(0.0));
        let w = width.max(0.5);
        if let Some(b) = self.create_brush(brush) {
            let rr = D2D1_ROUNDED_RECT {
                rect: to_d2d_rect(rect),
                radiusX: r,
                radiusY: r,
            };
            unsafe {
                self.rt.DrawRoundedRectangle(&rr, &b, w, None);
            }
        }
    }

    fn fill_ellipse(&mut self, rect: RectF, brush: &Brush<'_>) {
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        if let Some(b) = self.create_brush(brush) {
            let el = D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: rect.x + rect.width * 0.5,
                    y: rect.y + rect.height * 0.5,
                },
                radiusX: rect.width * 0.5,
                radiusY: rect.height * 0.5,
            };
            unsafe {
                self.rt.FillEllipse(&el, &b);
            }
        }
    }

    fn stroke_ellipse(&mut self, rect: RectF, brush: &Brush<'_>, width: f32) {
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        if let Some(b) = self.create_brush(brush) {
            let el = D2D1_ELLIPSE {
                point: D2D_POINT_2F {
                    x: rect.x + rect.width * 0.5,
                    y: rect.y + rect.height * 0.5,
                },
                radiusX: rect.width * 0.5,
                radiusY: rect.height * 0.5,
            };
            unsafe {
                self.rt.DrawEllipse(&el, &b, width.max(0.5), None);
            }
        }
    }

    fn fill_polygon(&mut self, points: &[PointF], color: Color) {
        if points.len() < 3 {
            return;
        }
        let Some(b) = self.create_brush(&Brush::Solid(color)) else {
            return;
        };
        unsafe {
            let Ok(geom) = self.factory.CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = geom.Open() else {
                return;
            };
            sink.BeginFigure(to_d2d_point(points[0]), D2D1_FIGURE_BEGIN_FILLED);
            for &pt in &points[1..] {
                sink.AddLine(to_d2d_point(pt));
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            if sink.Close().is_ok() {
                self.rt.FillGeometry(&geom, &b, None);
            }
        }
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
        let Some(b) = self.create_brush(&Brush::Solid(color)) else {
            return;
        };
        let stroke = if round_caps {
            self.round_stroke.as_ref()
        } else {
            None
        };
        unsafe {
            self.rt.DrawLine(
                D2D_POINT_2F { x: x1, y: y1 },
                D2D_POINT_2F { x: x2, y: y2 },
                &b,
                width.max(0.5),
                stroke,
            );
        }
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
        if rect.width <= 0.0 || rect.height <= 0.0 || sweep_deg.abs() < 0.01 {
            return;
        }
        let Some(b) = self.create_brush(&Brush::Solid(color)) else {
            return;
        };
        let rx = rect.width * 0.5;
        let ry = rect.height * 0.5;
        let cx = rect.x + rx;
        let cy = rect.y + ry;
        let clamped_sweep = sweep_deg.clamp(-359.5, 359.5);
        let a0 = start_deg.to_radians();
        let a1 = (start_deg + clamped_sweep).to_radians();
        let start_pt = D2D_POINT_2F {
            x: cx + rx * a0.cos(),
            y: cy + ry * a0.sin(),
        };
        let end_pt = D2D_POINT_2F {
            x: cx + rx * a1.cos(),
            y: cy + ry * a1.sin(),
        };
        let seg = D2D1_ARC_SEGMENT {
            point: end_pt,
            size: D2D_SIZE_F {
                width: rx,
                height: ry,
            },
            rotationAngle: 0.0,
            sweepDirection: if clamped_sweep >= 0.0 {
                D2D1_SWEEP_DIRECTION_CLOCKWISE
            } else {
                D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
            },
            arcSize: if clamped_sweep.abs() > 180.0 {
                D2D1_ARC_SIZE_LARGE
            } else {
                D2D1_ARC_SIZE_SMALL
            },
        };
        let stroke = if round_caps {
            self.round_stroke.as_ref()
        } else {
            None
        };
        unsafe {
            let Ok(geom) = self.factory.CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = geom.Open() else {
                return;
            };
            sink.BeginFigure(start_pt, D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddArc(&seg);
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            if sink.Close().is_ok() {
                self.rt.DrawGeometry(&geom, &b, width.max(0.5), stroke);
            }
        }
    }

    fn draw_text(&mut self, text: &str, style: &TextStyle<'_>, color: Color, rect: RectF) {
        if text.is_empty() || rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        let dpi = self.dpi_scale;
        let Some(fmt) = D2D_CTX.with(|c| c.borrow_mut().get_text_format(style, dpi)) else {
            return;
        };
        let Some(b) = self.create_brush(&Brush::Solid(color)) else {
            return;
        };
        let wide: Vec<u16> = text.encode_utf16().collect();
        let opts = if style.color_emoji {
            D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT
        } else {
            D2D1_DRAW_TEXT_OPTIONS_CLIP
        };
        let d2d_rect = to_d2d_rect(rect);
        unsafe {
            self.rt
                .DrawText(&wide, &fmt, &d2d_rect, &b, opts, Default::default());
        }
    }

    fn measure_text(&mut self, text: &str, style: &TextStyle<'_>, max_width: f32) -> (f32, f32) {
        if text.is_empty() {
            return (0.0, 0.0);
        }
        let dpi = self.dpi_scale;
        let Some(fmt) = D2D_CTX.with(|c| c.borrow_mut().get_text_format(style, dpi)) else {
            return (0.0, 0.0);
        };
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let Ok(layout): Result<IDWriteTextLayout, _> = self.dwrite.CreateTextLayout(
                &wide,
                &fmt,
                max_width.max(1.0),
                2000.0,
            ) else {
                return (0.0, 0.0);
            };
            let mut m = DWRITE_TEXT_METRICS::default();
            if layout.GetMetrics(&mut m).is_ok() {
                (m.widthIncludingTrailingWhitespace, m.height)
            } else {
                (0.0, 0.0)
            }
        }
    }

    fn draw_bitmap(&mut self, bmp: &Bitmap, dst: RectF, src: Option<RectF>, alpha: f32) {
        let a = alpha.clamp(0.0, 1.0);
        if a <= 0.001 || dst.width <= 0.0 || dst.height <= 0.0 {
            return;
        }
        let Some(d2d_bmp) = self.upload_bitmap(bmp) else {
            return;
        };
        let d2d_dst = to_d2d_rect(dst);
        let d2d_src = src.map(to_d2d_rect);
        unsafe {
            self.rt.DrawBitmap(
                &d2d_bmp,
                Some(&d2d_dst),
                a,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                d2d_src.as_ref().map(|r| r as *const D2D_RECT_F),
            );
        }
    }

    fn push_clip_rect(&mut self, rect: RectF) {
        unsafe {
            self.rt
                .PushAxisAlignedClip(&to_d2d_rect(rect), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        self.clip_stack.push(ClipKind::AxisAligned);
    }

    fn push_clip_round_rect(&mut self, rect: RectF, radius: f32) {
        let r = radius.clamp(0.0, (rect.width.min(rect.height) * 0.5).max(0.0));
        if r <= 0.5 {
            self.push_clip_rect(rect);
            return;
        }
        let rr = D2D1_ROUNDED_RECT {
            rect: to_d2d_rect(rect),
            radiusX: r,
            radiusY: r,
        };
        let geom_opt: Option<ID2D1Geometry> = unsafe {
            self.factory
                .CreateRoundedRectangleGeometry(&rr)
                .ok()
                .and_then(|g| g.cast::<ID2D1Geometry>().ok())
        };
        let Some(geom) = geom_opt else {
            self.push_clip_rect(rect);
            return;
        };
        let params = D2D1_LAYER_PARAMETERS {
            contentBounds: to_d2d_rect(rect),
            geometricMask: ManuallyDrop::new(Some(geom)),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: 1.0,
            opacityBrush: ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS_NONE,
        };
        unsafe {
            self.rt.PushLayer(&params, None);
            // Release our extra ref inside ManuallyDrop now that Direct2D retains its own ref on the layer stack
            let mut mask = params.geometricMask;
            ManuallyDrop::drop(&mut mask);
        }
        self.clip_stack.push(ClipKind::Layer);
    }

    fn pop_clip(&mut self) {
        if let Some(kind) = self.clip_stack.pop() {
            unsafe {
                match kind {
                    ClipKind::AxisAligned => self.rt.PopAxisAlignedClip(),
                    ClipKind::Layer => self.rt.PopLayer(),
                }
            }
        }
    }
}
