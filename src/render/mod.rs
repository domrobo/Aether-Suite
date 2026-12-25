//! Unified GPU-accelerated Direct2D + DirectWrite rendering engine with automatic GDI+ fallback.
//!
//! Usage:
//! ```ignore
//! use crate::render::{draw_on_surface, Brush, Canvas, CanvasExt, TextAlign, TextStyle};
//!
//! draw_on_surface(&surface, true, |c| {
//!     c.fill_round_rect_solid(card, 24, Color::argb(210, 18, 22, 36));
//! });
//! ```

pub mod canvas;
pub mod d2d;
pub mod gdiplus;

pub use canvas::{Brush, Canvas, CanvasExt, RenderBackend, TextAlign, TextStyle};
pub use d2d::{release_thread_caches as release_render_caches, Direct2DCanvas};
pub use gdiplus::GdiPlusCanvas;

use crate::gdip::{Bitmap, Graphics, LayeredSurface};
use crate::win_utils::get_system_dpi_scale;

/// Renders onto a persistent 32bpp premultiplied `LayeredSurface` using `Direct2DCanvas`
/// (hardware Direct2D + DirectWrite) and automatically falls back to `GdiPlusCanvas` if
/// Direct2D is unavailable or encounters a device-lost (`D2DERR_RECREATE_TARGET`) error.
pub fn draw_on_surface<F>(surface: &LayeredSurface, clear: bool, draw_fn: F) -> RenderBackend
where
    F: FnMut(&mut dyn Canvas),
{
    draw_on_surface_dpi(surface, clear, get_system_dpi_scale(), draw_fn)
}

/// Same as `draw_on_surface`, using an explicit monitor DPI scale factor (`1.0` = 96 DPI, `1.5` = 144 DPI).
pub fn draw_on_surface_dpi<F>(
    surface: &LayeredSurface,
    clear: bool,
    dpi_scale: f32,
    mut draw_fn: F,
) -> RenderBackend
where
    F: FnMut(&mut dyn Canvas),
{
    if let Some(mut d2d) = Direct2DCanvas::try_begin_with_dpi(surface, clear, dpi_scale) {
        draw_fn(&mut d2d);
        if d2d.finish().is_ok() {
            return RenderBackend::Direct2D;
        }
    }
    // Automatic seamless fallback to GDI+
    if let Some(g) = surface.graphics() {
        if clear {
            g.clear_transparent_and_setup();
        } else {
            g.setup_ui_no_clear();
        }
        let mut gp = GdiPlusCanvas::new(&g);
        draw_fn(&mut gp);
    }
    RenderBackend::GdiPlus
}

/// Renders directly onto an offscreen `Bitmap` via `GdiPlusCanvas` (useful for small
/// standalone icons/menus that don't own a `LayeredSurface`).
pub fn draw_on_bitmap<F>(bmp: &Bitmap, clear: bool, draw_fn: F) -> RenderBackend
where
    F: FnOnce(&mut dyn Canvas),
{
    if let Some(g) = Graphics::from_bitmap(bmp) {
        if clear {
            g.clear_transparent_and_setup();
        } else {
            g.setup_ui_no_clear();
        }
        let mut gp = GdiPlusCanvas::new(&g);
        draw_fn(&mut gp);
    }
    RenderBackend::GdiPlus
}

/// Convenience helper for forcing GDI+ rendering on a `LayeredSurface` (used in tests & diagnostics).
pub fn draw_on_surface_gdiplus<F>(surface: &LayeredSurface, clear: bool, draw_fn: F) -> RenderBackend
where
    F: FnOnce(&mut dyn Canvas),
{
    if let Some(g) = surface.graphics() {
        if clear {
            g.clear_transparent_and_setup();
        } else {
            g.setup_ui_no_clear();
        }
        let mut gp = GdiPlusCanvas::new(&g);
        draw_fn(&mut gp);
    }
    RenderBackend::GdiPlus
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::render_cache::PixelLayerCache;
    use crate::gdip::{Color, PointF, RectF, RectI};

    fn draw_sample_scene(c: &mut dyn Canvas) -> (f32, f32) {
        let card = RectI::new(8, 8, 112, 64);
        c.push_clip_round_rect(RectF::from_rect(card), 16.0);
        let stops = [
            (0.0, Color::argb(220, 30, 50, 90)),
            (0.5, Color::argb(200, 45, 75, 130)),
            (1.0, Color::argb(230, 20, 30, 60)),
        ];
        c.fill_rect(
            RectF::from_rect(card),
            &Brush::Linear {
                p0: PointF::new(8.0, 8.0),
                p1: PointF::new(120.0, 72.0),
                stops: &stops,
            },
        );
        c.fill_radial_ellipse(
            RectF::new(12.0, 12.0, 48.0, 48.0),
            Color::argb(120, 120, 200, 255),
            Color::argb(0, 120, 200, 255),
        );
        c.draw_arc(
            RectF::new(16.0, 16.0, 28.0, 28.0),
            -90.0,
            210.0,
            Color::rgb(255, 200, 90),
            2.5,
            true,
        );
        let tri = [
            PointF::new(56.0, 20.0),
            PointF::new(68.0, 28.0),
            PointF::new(56.0, 36.0),
        ];
        c.fill_polygon(&tri, Color::WHITE);
        c.draw_line(
            16.0,
            56.0,
            108.0,
            56.0,
            Color::argb(160, 255, 255, 255),
            1.5,
            true,
        );

        let st = TextStyle::single_line("Segoe UI Semibold", 9.0, TextAlign::Near);
        let measured = c.measure_text("Aether Direct2D ⚡", &st, 200.0);
        c.draw_text(
            "Aether Direct2D ⚡",
            &st,
            Color::WHITE,
            RectF::new(16.0, 40.0, 96.0, 20.0),
        );
        c.pop_clip();
        c.stroke_round_rect_solid(card, 16, Color::argb(200, 255, 255, 255), 1.2);
        measured
    }

    #[test]
    fn direct2d_and_gdiplus_backends_render_interchangeably_to_layered_surface() {
        let surf_d2d = LayeredSurface::new(128, 80).expect("LayeredSurface::new failed");
        let mut d2d_text_size = (0.0, 0.0);
        let backend_used = draw_on_surface(&surf_d2d, true, |c| {
            d2d_text_size = draw_sample_scene(c);
        });
        assert_eq!(backend_used, RenderBackend::Direct2D);
        assert!(d2d_text_size.0 > 20.0 && d2d_text_size.1 > 6.0);

        let d2d_nonzero = surf_d2d.pixels().iter().filter(|&&px| (px >> 24) > 0).count();
        // Outside rounded clip corner (0,0) must stay fully transparent
        assert_eq!(surf_d2d.pixels()[0] >> 24, 0);
        // Inside card must have thousands of rendered premultiplied pixels
        assert!(
            d2d_nonzero > 5000,
            "Direct2D rendered too few pixels: {d2d_nonzero}"
        );

        // Same scene rendered through GdiPlusCanvas fallback (LSP check)
        let surf_gp = LayeredSurface::new(128, 80).expect("LayeredSurface::new failed");
        let mut gp_text_size = (0.0, 0.0);
        let gp_backend = draw_on_surface_gdiplus(&surf_gp, true, |c| {
            gp_text_size = draw_sample_scene(c);
        });
        assert_eq!(gp_backend, RenderBackend::GdiPlus);
        assert!(gp_text_size.0 > 20.0 && gp_text_size.1 > 6.0);

        let gp_nonzero = surf_gp.pixels().iter().filter(|&&px| (px >> 24) > 0).count();
        assert_eq!(surf_gp.pixels()[0] >> 24, 0);
        assert!(
            gp_nonzero > 5000,
            "GdiPlus rendered too few pixels: {gp_nonzero}"
        );
    }

    #[test]
    fn pixel_layer_cache_canvas_reuses_and_invalidates_direct2d_layers() {
        let mut cache: PixelLayerCache<u32> = PixelLayerCache::new();
        let mut builds = 0;

        let s1 = cache.get_or_rebuild_canvas(1, 64, 64, |c| {
            builds += 1;
            c.fill_round_rect_solid(
                RectI::new(4, 4, 56, 56),
                12,
                Color::argb(240, 40, 80, 160),
            );
        });
        assert!(s1.is_some());
        assert_eq!(builds, 1);
        assert!(s1.unwrap().pixels().iter().any(|&px| (px >> 24) > 200));

        // Cache hit -> no rebuild
        assert!(cache
            .get_or_rebuild_canvas(1, 64, 64, |_| builds += 1)
            .is_some());
        assert_eq!(builds, 1);
        assert_eq!(cache.stats(), (1, 1));

        // Key change -> rebuild
        assert!(cache
            .get_or_rebuild_canvas(2, 64, 64, |c| {
                builds += 1;
                c.fill_rect_solid(RectI::new(0, 0, 64, 64), Color::rgb(10, 20, 30));
            })
            .is_some());
        assert_eq!(builds, 2);
    }

    #[test]
    fn direct2d_text_scales_proportionally_with_dpi() {
        let surf = LayeredSurface::new(256, 96).expect("LayeredSurface::new failed");
        let st = TextStyle::single_line("Segoe UI Semibold", 10.0, TextAlign::Near);
        let mut sz_100 = (0.0f32, 0.0f32);
        let mut sz_150 = (0.0f32, 0.0f32);

        let b1 = draw_on_surface_dpi(&surf, true, 1.0, |c| {
            sz_100 = c.measure_text("Aether Suite", &st, 400.0);
        });
        let b2 = draw_on_surface_dpi(&surf, true, 1.5, |c| {
            sz_150 = c.measure_text("Aether Suite", &st, 400.0);
        });
        assert_eq!(b1, RenderBackend::Direct2D);
        assert_eq!(b2, RenderBackend::Direct2D);
        let ratio_w = sz_150.0 / sz_100.0.max(1.0);
        let ratio_h = sz_150.1 / sz_100.1.max(1.0);
        assert!(
            (ratio_w - 1.5).abs() < 0.15 && (ratio_h - 1.5).abs() < 0.15,
            "expected ~1.5x text scale, got w={ratio_w:.2} h={ratio_h:.2} ({sz_100:?} -> {sz_150:?})"
        );
    }
}
