//! Unified 1.5px GDI+ vector line icons for Aether Suite (replaces mixed emojis & Unicode symbols).
//! Every icon uses the exact same stroke weight (`1.5 * dpi`), round caps, and text-role color.

use crate::gdip::{Color, Graphics, GraphicsPath, Pen, PointF, RectI, SolidBrush};

fn draw_round_box(g: &Graphics, pen: &Pen, r: RectI, rad: i32) {
    if r.width <= 0 || r.height <= 0 {
        return;
    }
    if rad > 0 {
        if let Some(p) = GraphicsPath::round_rect(r, rad) {
            g.draw_path(pen, &p);
            return;
        }
    }
    let l = r.x as f32;
    let t = r.y as f32;
    let rr = r.right() as f32;
    let b = r.bottom() as f32;
    g.draw_line(pen, l, t, rr, t);
    g.draw_line(pen, rr, t, rr, b);
    g.draw_line(pen, rr, b, l, b);
    g.draw_line(pen, l, b, l, t);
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

pub fn draw_line_icon(g: &Graphics, icon: LineIcon, r: RectI, col: Color, dpi: f32) {
    let stroke = (1.5 * dpi).max(1.2);
    let pen = Pen::new(col, stroke);
    pen.set_round_caps();

    let cx = r.x as f32 + r.width as f32 * 0.5;
    let cy = r.y as f32 + r.height as f32 * 0.5;
    let sz = (r.width.min(r.height) as f32) * 0.42; // half-extent inside padded icon box

    match icon {
        LineIcon::BrandMark => {
            // Two crisp overlapping flat architectural window frames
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
            let muted_pen = Pen::new(Color::argb(150, col.r(), col.g(), col.b()), stroke);
            let r2 = (2.0 * dpi).round().max(1.0) as i32;
            draw_round_box(g, &muted_pen, back, r2);
            draw_round_box(g, &pen, front, r2);
        }
        LineIcon::Modules => {
            // 2x2 crisp squares
            let gap = (sz * 0.28).max(1.5);
            let cell = (sz * 0.78).max(3.0);
            let x0 = cx - gap * 0.5 - cell;
            let x1 = cx + gap * 0.5;
            let y0 = cy - gap * 0.5 - cell;
            let y1 = cy + gap * 0.5;
            let r1 = (1.5 * dpi).round().max(1.0) as i32;
            for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
                draw_round_box(
                    g,
                    &pen,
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
            // Monitor frame with top curtain line and base
            let w = (sz * 1.9).round() as i32;
            let h = (sz * 1.35).round() as i32;
            let x = (cx - w as f32 * 0.5).round() as i32;
            let y = (cy - sz * 0.85).round() as i32;
            let r2 = (2.0 * dpi).round().max(1.0) as i32;
            draw_round_box(g, &pen, RectI::new(x, y, w, h), r2);
            g.draw_line(
                &pen,
                x as f32,
                (y as f32) + (h as f32) * 0.34,
                (x + w) as f32,
                (y as f32) + (h as f32) * 0.34,
            );
            let base_y = (y + h) as f32 + sz * 0.38;
            g.draw_line(&pen, cx - sz * 0.45, base_y, cx + sz * 0.45, base_y);
        }
        LineIcon::Media => {
            // Minimal waveform / 3 vertical audio bars
            let dx = sz * 0.58;
            g.draw_line(&pen, cx - dx, cy - sz * 0.35, cx - dx, cy + sz * 0.65);
            g.draw_line(&pen, cx, cy - sz * 0.80, cx, cy + sz * 0.65);
            g.draw_line(&pen, cx + dx, cy - sz * 0.15, cx + dx, cy + sz * 0.65);
        }
        LineIcon::Sliders => {
            // Two horizontal control tracks with knobs
            let y1 = cy - sz * 0.42;
            let y2 = cy + sz * 0.42;
            g.draw_line(&pen, cx - sz, y1, cx + sz, y1);
            g.draw_line(&pen, cx - sz, y2, cx + sz, y2);
            let kd = (sz * 0.46).max(3.0);
            let k1x = cx + sz * 0.25;
            let k2x = cx - sz * 0.30;
            let fill = SolidBrush::new(col);
            g.fill_ellipse_i(
                &fill,
                RectI::new(
                    (k1x - kd * 0.5).round() as i32,
                    (y1 - kd * 0.5).round() as i32,
                    kd.round() as i32,
                    kd.round() as i32,
                ),
            );
            g.fill_ellipse_i(
                &fill,
                RectI::new(
                    (k2x - kd * 0.5).round() as i32,
                    (y2 - kd * 0.5).round() as i32,
                    kd.round() as i32,
                    kd.round() as i32,
                ),
            );
        }
        LineIcon::Power => {
            let d = (sz * 1.75).round() as i32;
            let arc_r = RectI::new(
                (cx - d as f32 * 0.5).round() as i32,
                (cy - d as f32 * 0.5).round() as i32,
                d,
                d,
            );
            g.draw_arc(&pen, arc_r, -52.0, 284.0);
            g.draw_line(&pen, cx, cy - sz * 0.95, cx, cy - sz * 0.15);
        }
        LineIcon::Snip => {
            // Clean crop/selection viewfinder corners
            let l = cx - sz * 0.85;
            let t = cy - sz * 0.85;
            let rr = cx + sz * 0.85;
            let b = cy + sz * 0.85;
            let arm = sz * 0.55;
            g.draw_line(&pen, l, t, l + arm, t);
            g.draw_line(&pen, l, t, l, t + arm);
            g.draw_line(&pen, rr, t, rr - arm, t);
            g.draw_line(&pen, rr, t, rr, t + arm);
            g.draw_line(&pen, l, b, l + arm, b);
            g.draw_line(&pen, l, b, l, b - arm);
            g.draw_line(&pen, rr, b, rr - arm, b);
            g.draw_line(&pen, rr, b, rr, b - arm);
        }
        LineIcon::Lock | LineIcon::ShieldLock => {
            let bw = (sz * 1.45).round() as i32;
            let bh = (sz * 1.0).round() as i32;
            let bx = (cx - bw as f32 * 0.5).round() as i32;
            let by = (cy - sz * 0.05).round() as i32;
            let r2 = (2.0 * dpi).round().max(1.0) as i32;
            draw_round_box(g, &pen, RectI::new(bx, by, bw, bh), r2);
            let sw = (sz * 0.86).round() as i32;
            let sh = (sz * 0.95).round() as i32;
            let sr = RectI::new(
                (cx - sw as f32 * 0.5).round() as i32,
                by - sh / 2,
                sw,
                sh,
            );
            g.draw_arc(&pen, sr, 180.0, 180.0);
        }
        LineIcon::Moon => {
            // Crescent moon using two clean arcs
            let d = (sz * 1.75).round() as i32;
            let mr = RectI::new(
                (cx - d as f32 * 0.5).round() as i32,
                (cy - d as f32 * 0.5).round() as i32,
                d,
                d,
            );
            g.draw_arc(&pen, mr, 32.0, 238.0);
            let inner = RectI::new(
                (cx - d as f32 * 0.15).round() as i32,
                (cy - d as f32 * 0.55).round() as i32,
                (d as f32 * 0.85).round() as i32,
                (d as f32 * 0.85).round() as i32,
            );
            g.draw_arc(&pen, inner, 78.0, 136.0);
        }
        LineIcon::Wifi => {
            let base_y = cy + sz * 0.55;
            for scale_f in [1.75_f32, 1.15_f32] {
                let d = (sz * scale_f).round() as i32;
                let ar = RectI::new(
                    (cx - d as f32 * 0.5).round() as i32,
                    (base_y - d as f32 * 0.65).round() as i32,
                    d,
                    d,
                );
                g.draw_arc(&pen, ar, 222.0, 96.0);
            }
            let dot = SolidBrush::new(col);
            let dd = (2.4 * dpi).round().max(2.0) as i32;
            g.fill_ellipse_i(
                &dot,
                RectI::new(
                    (cx - dd as f32 * 0.5).round() as i32,
                    (base_y - dd as f32 * 0.5).round() as i32,
                    dd,
                    dd,
                ),
            );
        }
        LineIcon::Bluetooth => {
            // Crisp geometric Bluetooth vector rune
            let top = cy - sz * 0.85;
            let bot = cy + sz * 0.85;
            let mid_r = cx + sz * 0.55;
            let mid_l = cx - sz * 0.45;
            let q1 = cy - sz * 0.42;
            let q3 = cy + sz * 0.42;
            g.draw_line(&pen, cx, top, cx, bot);
            g.draw_line(&pen, cx, top, mid_r, q1);
            g.draw_line(&pen, mid_r, q1, mid_l, q3);
            g.draw_line(&pen, mid_l, q1, mid_r, q3);
            g.draw_line(&pen, mid_r, q3, cx, bot);
        }
        LineIcon::Headphones => {
            let d = (sz * 1.65).round() as i32;
            let ar = RectI::new(
                (cx - d as f32 * 0.5).round() as i32,
                (cy - d as f32 * 0.55).round() as i32,
                d,
                d,
            );
            g.draw_arc(&pen, ar, 180.0, 180.0);
            let cw = (sz * 0.36).max(2.5).round() as i32;
            let ch = (sz * 0.72).max(4.0).round() as i32;
            let ey = (cy + sz * 0.05).round() as i32;
            let r1 = (1.5 * dpi).round().max(1.0) as i32;
            draw_round_box(
                g,
                &pen,
                RectI::new((cx - d as f32 * 0.5).round() as i32, ey, cw, ch),
                r1,
            );
            draw_round_box(
                g,
                &pen,
                RectI::new((cx + d as f32 * 0.5).round() as i32 - cw, ey, cw, ch),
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
            let sb = SolidBrush::new(col);
            g.fill_polygon(&sb, &spk);
            if matches!(icon, LineIcon::Volume) {
                let d1 = (sz * 0.85).round() as i32;
                let a1 = RectI::new(
                    (cx + sz * 0.02 - d1 as f32 * 0.35).round() as i32,
                    (cy - d1 as f32 * 0.5).round() as i32,
                    d1,
                    d1,
                );
                g.draw_arc(&pen, a1, -42.0, 84.0);
                let d2 = (sz * 1.38).round() as i32;
                let a2 = RectI::new(
                    (cx + sz * 0.02 - d2 as f32 * 0.35).round() as i32,
                    (cy - d2 as f32 * 0.5).round() as i32,
                    d2,
                    d2,
                );
                g.draw_arc(&pen, a2, -42.0, 84.0);
            } else {
                let x1 = cx + sz * 0.32;
                let x2 = cx + sz * 0.86;
                let y1 = cy - sz * 0.28;
                let y2 = cy + sz * 0.28;
                g.draw_line(&pen, x1, y1, x2, y2);
                g.draw_line(&pen, x2, y1, x1, y2);
            }
        }
        LineIcon::Sun => {
            let cd = (sz * 0.84).round().max(4.0) as i32;
            g.draw_ellipse_i(
                &pen,
                RectI::new(
                    (cx - cd as f32 * 0.5).round() as i32,
                    (cy - cd as f32 * 0.5).round() as i32,
                    cd,
                    cd,
                ),
            );
            let r1 = sz * 0.66;
            let r2 = sz * 0.96;
            for k in 0..8 {
                let ang = (k as f32) * std::f32::consts::FRAC_PI_4;
                let (sn, cs) = ang.sin_cos();
                g.draw_line(&pen, cx + cs * r1, cy + sn * r1, cx + cs * r2, cy + sn * r2);
            }
        }
    }
}
