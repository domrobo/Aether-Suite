//! Unified 1.5px vector line icons for Aether Suite (replaces mixed emojis & Unicode symbols).
//! Every icon uses the exact same stroke weight (`1.5 * dpi`), round caps, and text-role color.
//! Powered by the backend-agnostic `Canvas` trait (Direct2D hardware antialiasing + GDI+ fallback).

use crate::gdip::{Color, Graphics, PointF, RectF, RectI};
use crate::render::{Canvas, CanvasExt, GdiPlusCanvas};

fn draw_round_box_canvas(c: &mut dyn Canvas, col: Color, stroke: f32, r: RectI, rad: i32) {
    if r.width <= 0 || r.height <= 0 {
        return;
    }
    if rad > 0 {
        c.stroke_round_rect_solid(r, rad, col, stroke);
        return;
    }
    let l = r.x as f32;
    let t = r.y as f32;
    let rr = r.right() as f32;
    let b = r.bottom() as f32;
    c.draw_line(l, t, rr, t, col, stroke, true);
    c.draw_line(rr, t, rr, b, col, stroke, true);
    c.draw_line(rr, b, l, b, col, stroke, true);
    c.draw_line(l, b, l, t, col, stroke, true);
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineIcon {
    /// Sidebar: Launcher & Modules (4-square grid)
    Modules,
    /// Sidebar: Desktop 2.0 (monitor / curtain window)
    Desktop,
    /// Sidebar: Media Widget (equalizer / music bars)
    Media,
    /// Sidebar: Control Centre (sliders)
    Sliders,
    /// Action: Power / Quit
    Power,
    /// Action: Snip / Scissors / Crop frame
    Snip,
    /// Action: Lock
    Lock,
    /// Action: Sleep / Moon
    Moon,
    /// System: Wi-Fi arcs
    Wifi,
    /// System: Bluetooth rune
    Bluetooth,
    /// System: Headphones / Audio output
    Headphones,
    /// System: Volume speaker
    Volume,
    /// System: Volume muted
    VolumeMuted,
    /// System: Brightness sun
    Sun,
    /// System: Secured padlock (compact)
    ShieldLock,
    /// Brand mark: Flat layered-window architectural glyph (no sparkle)
    BrandMark,
}

/// Legacy GDI+ entry point — delegates directly to `draw_line_icon_canvas`.
pub fn draw_line_icon(g: &Graphics, icon: LineIcon, r: RectI, col: Color, dpi: f32) {
    let mut canvas = GdiPlusCanvas::new(g);
    draw_line_icon_canvas(&mut canvas, icon, r, col, dpi);
}

/// Backend-agnostic vector line icon renderer (`Direct2DCanvas` or `GdiPlusCanvas`).
pub fn draw_line_icon_canvas(c: &mut dyn Canvas, icon: LineIcon, r: RectI, col: Color, dpi: f32) {
    let stroke = (1.5 * dpi).max(1.2);
    let cx = r.x as f32 + r.width as f32 * 0.5;
    let cy = r.y as f32 + r.height as f32 * 0.5;
    let sz = (r.width.min(r.height) as f32) * 0.42;

    match icon {
        LineIcon::BrandMark => {
            let back = RectI::new(
                (cx - sz * 0.85).round() as i32,
                (cy - sz * 0.85).round() as i32,
                (sz * 1.15).round() as i32,
                (sz * 1.15).round() as i32,
            );
            let front = RectI::new(
                (cx - sz * 0.30).round() as i32,
                (cy - sz * 0.30).round() as i32,
                (sz * 1.15).round() as i32,
                (sz * 1.15).round() as i32,
            );
            let muted = Color::argb(150, col.r(), col.g(), col.b());
            let r2 = (2.0 * dpi).round().max(1.0) as i32;
            draw_round_box_canvas(c, muted, stroke, back, r2);
            draw_round_box_canvas(c, col, stroke, front, r2);
        }
        LineIcon::Modules => {
            let gap = (sz * 0.28).max(1.5);
            let cell = (sz * 0.78).max(3.0);
            let x0 = cx - gap * 0.5 - cell;
            let x1 = cx + gap * 0.5;
            let y0 = cy - gap * 0.5 - cell;
            let y1 = cy + gap * 0.5;
            let r1 = (1.5 * dpi).round().max(1.0) as i32;
            for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
                draw_round_box_canvas(
                    c,
                    col,
                    stroke,
                    RectI::new(
                        x.round() as i32,
                        y.round() as i32,
                        cell.round() as i32,
                        cell.round() as i32,
                    ),
                    r1,
                );
            }
        }
        LineIcon::Desktop => {
            let w = (sz * 1.9).round() as i32;
            let h = (sz * 1.35).round() as i32;
            let x = (cx - w as f32 * 0.5).round() as i32;
            let y = (cy - sz * 0.85).round() as i32;
            let r2 = (2.0 * dpi).round().max(1.0) as i32;
            draw_round_box_canvas(c, col, stroke, RectI::new(x, y, w, h), r2);
            c.draw_line(
                x as f32,
                (y as f32) + (h as f32) * 0.34,
                (x + w) as f32,
                (y as f32) + (h as f32) * 0.34,
                col,
                stroke,
                true,
            );
            let base_y = (y + h) as f32 + sz * 0.38;
            c.draw_line(cx - sz * 0.45, base_y, cx + sz * 0.45, base_y, col, stroke, true);
        }
        LineIcon::Media => {
            let dx = sz * 0.58;
            c.draw_line(cx - dx, cy - sz * 0.35, cx - dx, cy + sz * 0.65, col, stroke, true);
            c.draw_line(cx, cy - sz * 0.80, cx, cy + sz * 0.65, col, stroke, true);
            c.draw_line(cx + dx, cy - sz * 0.15, cx + dx, cy + sz * 0.65, col, stroke, true);
        }
        LineIcon::Sliders => {
            let y1 = cy - sz * 0.42;
            let y2 = cy + sz * 0.42;
            c.draw_line(cx - sz, y1, cx + sz, y1, col, stroke, true);
            c.draw_line(cx - sz, y2, cx + sz, y2, col, stroke, true);
            let kd = (sz * 0.46).max(3.0);
            let k1x = cx + sz * 0.25;
            let k2x = cx - sz * 0.30;
            c.fill_ellipse_solid(
                RectI::new(
                    (k1x - kd * 0.5).round() as i32,
                    (y1 - kd * 0.5).round() as i32,
                    kd.round() as i32,
                    kd.round() as i32,
                ),
                col,
            );
            c.fill_ellipse_solid(
                RectI::new(
                    (k2x - kd * 0.5).round() as i32,
                    (y2 - kd * 0.5).round() as i32,
                    kd.round() as i32,
                    kd.round() as i32,
                ),
                col,
            );
        }
        LineIcon::Power => {
            let d = (sz * 1.75).round() as i32;
            let arc_r = RectF::new(cx - d as f32 * 0.5, cy - d as f32 * 0.5, d as f32, d as f32);
            c.draw_arc(arc_r, -52.0, 284.0, col, stroke, true);
            c.draw_line(cx, cy - sz * 0.95, cx, cy - sz * 0.15, col, stroke, true);
        }
        LineIcon::Snip => {
            let l = cx - sz * 0.85;
            let t = cy - sz * 0.85;
            let rr = cx + sz * 0.85;
            let b = cy + sz * 0.85;
            let arm = sz * 0.55;
            c.draw_line(l, t, l + arm, t, col, stroke, true);
            c.draw_line(l, t, l, t + arm, col, stroke, true);
            c.draw_line(rr, t, rr - arm, t, col, stroke, true);
            c.draw_line(rr, t, rr, t + arm, col, stroke, true);
            c.draw_line(l, b, l + arm, b, col, stroke, true);
            c.draw_line(l, b, l, b - arm, col, stroke, true);
            c.draw_line(rr, b, rr - arm, b, col, stroke, true);
            c.draw_line(rr, b, rr, b - arm, col, stroke, true);
        }
        LineIcon::Lock | LineIcon::ShieldLock => {
            let bw = (sz * 1.45).round() as i32;
            let bh = (sz * 1.0).round() as i32;
            let bx = (cx - bw as f32 * 0.5).round() as i32;
            let by = (cy - sz * 0.05).round() as i32;
            let r2 = (2.0 * dpi).round().max(1.0) as i32;
            draw_round_box_canvas(c, col, stroke, RectI::new(bx, by, bw, bh), r2);
            let sw = sz * 0.86;
            let sh = sz * 0.95;
            let sr = RectF::new(cx - sw * 0.5, by as f32 - sh * 0.5, sw, sh);
            c.draw_arc(sr, 180.0, 180.0, col, stroke, true);
        }
        LineIcon::Moon => {
            let d = sz * 1.75;
            let mr = RectF::new(cx - d * 0.5, cy - d * 0.5, d, d);
            c.draw_arc(mr, 32.0, 238.0, col, stroke, true);
            let inner = RectF::new(cx - d * 0.15, cy - d * 0.55, d * 0.85, d * 0.85);
            c.draw_arc(inner, 78.0, 136.0, col, stroke, true);
        }
        LineIcon::Wifi => {
            let base_y = cy + sz * 0.55;
            for scale_f in [1.75_f32, 1.15_f32] {
                let d = sz * scale_f;
                let ar = RectF::new(cx - d * 0.5, base_y - d * 0.65, d, d);
                c.draw_arc(ar, 222.0, 96.0, col, stroke, true);
            }
            let dd = (2.4 * dpi).round().max(2.0) as i32;
            c.fill_ellipse_solid(
                RectI::new(
                    (cx - dd as f32 * 0.5).round() as i32,
                    (base_y - dd as f32 * 0.5).round() as i32,
                    dd,
                    dd,
                ),
                col,
            );
        }
        LineIcon::Bluetooth => {
            let top = cy - sz * 0.85;
            let bot = cy + sz * 0.85;
            let mid_r = cx + sz * 0.55;
            let mid_l = cx - sz * 0.45;
            let q1 = cy - sz * 0.42;
            let q3 = cy + sz * 0.42;
            c.draw_line(cx, top, cx, bot, col, stroke, true);
            c.draw_line(cx, top, mid_r, q1, col, stroke, true);
            c.draw_line(mid_r, q1, mid_l, q3, col, stroke, true);
            c.draw_line(mid_l, q1, mid_r, q3, col, stroke, true);
            c.draw_line(mid_r, q3, cx, bot, col, stroke, true);
        }
        LineIcon::Headphones => {
            let d = sz * 1.65;
            let ar = RectF::new(cx - d * 0.5, cy - d * 0.55, d, d);
            c.draw_arc(ar, 180.0, 180.0, col, stroke, true);
            let cw = (sz * 0.36).max(2.5).round() as i32;
            let ch = (sz * 0.72).max(4.0).round() as i32;
            let ey = (cy + sz * 0.05).round() as i32;
            let r1 = (1.5 * dpi).round().max(1.0) as i32;
            draw_round_box_canvas(
                c,
                col,
                stroke,
                RectI::new((cx - d * 0.5).round() as i32, ey, cw, ch),
                r1,
            );
            draw_round_box_canvas(
                c,
                col,
                stroke,
                RectI::new((cx + d * 0.5).round() as i32 - cw, ey, cw, ch),
                r1,
            );
        }
        LineIcon::Volume | LineIcon::VolumeMuted => {
            let lx = cx - sz * 0.75;
            let spk = [
                PointF::new(lx, cy - sz * 0.32),
                PointF::new(cx - sz * 0.30, cy - sz * 0.32),
                PointF::new(cx + sz * 0.08, cy - sz * 0.68),
                PointF::new(cx + sz * 0.08, cy + sz * 0.68),
                PointF::new(cx - sz * 0.30, cy + sz * 0.32),
                PointF::new(lx, cy + sz * 0.32),
            ];
            c.fill_polygon(&spk, col);
            if matches!(icon, LineIcon::Volume) {
                let d1 = sz * 0.85;
                let a1 = RectF::new(cx + sz * 0.02 - d1 * 0.35, cy - d1 * 0.5, d1, d1);
                c.draw_arc(a1, -42.0, 84.0, col, stroke, true);
                let d2 = sz * 1.38;
                let a2 = RectF::new(cx + sz * 0.02 - d2 * 0.35, cy - d2 * 0.5, d2, d2);
                c.draw_arc(a2, -42.0, 84.0, col, stroke, true);
            } else {
                let x1 = cx + sz * 0.32;
                let x2 = cx + sz * 0.86;
                let y1 = cy - sz * 0.28;
                let y2 = cy + sz * 0.28;
                c.draw_line(x1, y1, x2, y2, col, stroke, true);
                c.draw_line(x2, y1, x1, y2, col, stroke, true);
            }
        }
        LineIcon::Sun => {
            let cd = (sz * 0.84).round().max(4.0) as i32;
            c.stroke_ellipse_solid(
                RectI::new(
                    (cx - cd as f32 * 0.5).round() as i32,
                    (cy - cd as f32 * 0.5).round() as i32,
                    cd,
                    cd,
                ),
                col,
                stroke,
            );
            let r1 = sz * 0.66;
            let r2 = sz * 0.96;
            for k in 0..8 {
                let ang = (k as f32) * std::f32::consts::FRAC_PI_4;
                let (sn, cs) = ang.sin_cos();
                c.draw_line(
                    cx + cs * r1,
                    cy + sn * r1,
                    cx + cs * r2,
                    cy + sn * r2,
                    col,
                    stroke,
                    true,
                );
            }
        }
    }
}
