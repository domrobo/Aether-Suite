//! Unified Aether Suite Theme Engine.
//! Single source of truth for all 6 themes (Auto Wallpaper, Liquid Glass, Aether Eclipse,
//! Misty Forest, Catppuccin Mocha, Tokyo Night) plus persisted Wallpaper Engine adaptive palette
//! (`adaptive_theme.json`) shared instantaneously across Control Center, Media Widget,
//! Aether Island, Aether Pocket, Desktop 2.0, and the Launcher.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::gdip::{Bitmap, Color};
use crate::suite_ipc::{broadcast_msg, DashboardConfig, MSG_THEME_SYNC};
use crate::win_utils::exe_dir;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SuiteTheme {
    pub name: &'static str,
    pub swatch_color: Color,
    pub is_liquid_glass: bool,
    pub bg_top: Color,
    pub bg_bot: Color,
    pub sub_top: Color,
    pub sub_bot: Color,
    pub rim_top: Color,
    pub rim_mid: Color,
    pub rim_bot: Color,
    pub sub_rim: Color,
    pub accent1: Color,
    pub accent2: Color,
    pub cpu_col: Color,
    pub ram_col: Color,
    pub bat_col: Color,
    pub text_main: Color,
    pub text_sub: Color,
}

impl SuiteTheme {
    pub fn with_alpha(c: Color, a: u8) -> Color {
        Color::argb(a, c.r(), c.g(), c.b())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct AdaptiveThemeFile {
    swatch: u32,
    bg_top: u32,
    bg_bot: u32,
    sub_top: u32,
    sub_bot: u32,
    rim_top: u32,
    rim_mid: u32,
    rim_bot: u32,
    sub_rim: u32,
    accent1: u32,
    accent2: u32,
    cpu_col: u32,
    ram_col: u32,
    bat_col: u32,
    text_main: u32,
    text_sub: u32,
}

fn adaptive_theme_path() -> PathBuf {
    exe_dir().join("adaptive_theme.json")
}

pub fn build_suite_themes() -> [SuiteTheme; 6] {
    [
        SuiteTheme {
            name: "Авто (шпалери)",
            swatch_color: Color::rgb(128, 224, 186),
            is_liquid_glass: true,
            bg_top: Color::argb(196, 15, 26, 24),
            bg_bot: Color::argb(218, 10, 18, 16),
            sub_top: Color::argb(38, 200, 245, 225),
            sub_bot: Color::argb(15, 128, 224, 186),
            rim_top: Color::argb(215, 220, 250, 238),
            rim_mid: Color::argb(56, 128, 224, 186),
            rim_bot: Color::argb(165, 200, 245, 225),
            sub_rim: Color::argb(88, 210, 248, 232),
            accent1: Color::argb(225, 128, 224, 186),
            accent2: Color::argb(248, 220, 250, 238),
            cpu_col: Color::rgb(128, 224, 186),
            ram_col: Color::rgb(148, 212, 255),
            bat_col: Color::rgb(142, 242, 188),
            text_main: Color::WHITE,
            text_sub: Color::argb(205, 210, 240, 228),
        },
        SuiteTheme {
            name: "Liquid Glass",
            swatch_color: Color::rgb(224, 240, 255),
            is_liquid_glass: true,
            bg_top: Color::argb(172, 16, 22, 34),
            bg_bot: Color::argb(196, 10, 14, 24),
            sub_top: Color::argb(36, 255, 255, 255),
            sub_bot: Color::argb(14, 210, 232, 255),
            rim_top: Color::argb(225, 255, 255, 255),
            rim_mid: Color::argb(54, 215, 236, 255),
            rim_bot: Color::argb(185, 255, 255, 255),
            sub_rim: Color::argb(95, 255, 255, 255),
            accent1: Color::argb(205, 195, 232, 255),
            accent2: Color::argb(248, 255, 255, 255),
            cpu_col: Color::rgb(130, 215, 255),
            ram_col: Color::rgb(198, 160, 255),
            bat_col: Color::rgb(142, 242, 188),
            text_main: Color::WHITE,
            text_sub: Color::argb(205, 224, 238, 255),
        },
        SuiteTheme {
            name: "Aether Eclipse",
            swatch_color: Color::rgb(245, 169, 66),
            is_liquid_glass: false,
            bg_top: Color::argb(236, 19, 14, 32),
            bg_bot: Color::argb(244, 11, 8, 20),
            sub_top: Color::argb(34, 180, 142, 242),
            sub_bot: Color::argb(14, 245, 169, 66),
            rim_top: Color::argb(175, 245, 169, 66),
            rim_mid: Color::argb(55, 180, 142, 242),
            rim_bot: Color::argb(125, 180, 142, 242),
            sub_rim: Color::argb(65, 210, 185, 255),
            accent1: Color::argb(230, 180, 142, 242),
            accent2: Color::argb(248, 245, 169, 66),
            cpu_col: Color::rgb(245, 169, 66),
            ram_col: Color::rgb(180, 142, 242),
            bat_col: Color::rgb(166, 227, 161),
            text_main: Color::rgb(250, 246, 255),
            text_sub: Color::rgb(196, 184, 224),
        },
        SuiteTheme {
            name: "Misty Forest",
            swatch_color: Color::rgb(110, 205, 152),
            is_liquid_glass: true,
            bg_top: Color::argb(210, 15, 28, 24),
            bg_bot: Color::argb(228, 10, 19, 16),
            sub_top: Color::argb(36, 186, 240, 212),
            sub_bot: Color::argb(14, 110, 185, 150),
            rim_top: Color::argb(190, 209, 250, 229),
            rim_mid: Color::argb(52, 134, 239, 172),
            rim_bot: Color::argb(140, 167, 243, 208),
            sub_rim: Color::argb(72, 187, 247, 208),
            accent1: Color::argb(215, 110, 215, 165),
            accent2: Color::argb(245, 209, 250, 229),
            cpu_col: Color::rgb(134, 239, 172),
            ram_col: Color::rgb(125, 211, 252),
            bat_col: Color::rgb(253, 224, 71),
            text_main: Color::rgb(242, 252, 246),
            text_sub: Color::rgb(182, 218, 200),
        },
        SuiteTheme {
            name: "Catppuccin Mocha",
            swatch_color: Color::rgb(203, 166, 247),
            is_liquid_glass: false,
            bg_top: Color::argb(238, 30, 30, 46),
            bg_bot: Color::argb(245, 24, 24, 37),
            sub_top: Color::argb(46, 69, 71, 90),
            sub_bot: Color::argb(28, 49, 50, 68),
            rim_top: Color::argb(170, 203, 166, 247),
            rim_mid: Color::argb(55, 137, 180, 250),
            rim_bot: Color::argb(140, 250, 179, 135),
            sub_rim: Color::argb(68, 180, 190, 254),
            accent1: Color::argb(230, 203, 166, 247),
            accent2: Color::argb(245, 250, 179, 135),
            cpu_col: Color::rgb(137, 220, 235),
            ram_col: Color::rgb(203, 166, 247),
            bat_col: Color::rgb(166, 227, 161),
            text_main: Color::rgb(205, 214, 244),
            text_sub: Color::rgb(166, 173, 200),
        },
        SuiteTheme {
            name: "Tokyo Night",
            swatch_color: Color::rgb(122, 162, 247),
            is_liquid_glass: false,
            bg_top: Color::argb(238, 20, 24, 39),
            bg_bot: Color::argb(245, 15, 17, 28),
            sub_top: Color::argb(40, 65, 92, 160),
            sub_bot: Color::argb(18, 36, 46, 82),
            rim_top: Color::argb(185, 125, 207, 255),
            rim_mid: Color::argb(55, 122, 162, 247),
            rim_bot: Color::argb(150, 187, 154, 247),
            sub_rim: Color::argb(72, 122, 162, 247),
            accent1: Color::argb(230, 122, 162, 247),
            accent2: Color::argb(248, 125, 207, 255),
            cpu_col: Color::rgb(125, 207, 255),
            ram_col: Color::rgb(187, 154, 247),
            bat_col: Color::rgb(158, 206, 106),
            text_main: Color::rgb(215, 226, 255),
            text_sub: Color::rgb(154, 165, 206),
        },
    ]
}

fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (f64, f64, f64) {
    let rf = r as f64 / 255.0;
    let gf = g as f64 / 255.0;
    let bf = b as f64 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d < 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let mut h = if (max - rf).abs() < 1e-6 {
        (gf - bf) / d + if gf < bf { 6.0 } else { 0.0 }
    } else if (max - gf).abs() < 1e-6 {
        (bf - rf) / d + 2.0
    } else {
        (rf - gf) / d + 4.0
    };
    h *= 60.0;
    (h.rem_euclid(360.0), s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (u8, u8, u8) {
    let h = h.rem_euclid(360.0) / 360.0;
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);
    if s < 1e-6 {
        let v = (l * 255.0).round().clamp(0.0, 255.0) as u8;
        return (v, v, v);
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let hue2rgb = |mut t: f64| -> f64 {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    let r = (hue2rgb(h + 1.0 / 3.0) * 255.0).round().clamp(0.0, 255.0) as u8;
    let g = (hue2rgb(h) * 255.0).round().clamp(0.0, 255.0) as u8;
    let b = (hue2rgb(h - 1.0 / 3.0) * 255.0).round().clamp(0.0, 255.0) as u8;
    (r, g, b)
}

fn hsl_color(a: u8, h: f64, s: f64, l: f64) -> Color {
    let (r, g, b) = hsl_to_rgb(h, s, l);
    Color::argb(a, r, g, b)
}

pub fn crystal_glass_adaptive_theme() -> SuiteTheme {
    SuiteTheme {
        name: "Авто (шпалери)",
        swatch_color: Color::rgb(206, 228, 250),
        is_liquid_glass: true,
        bg_top: Color::argb(188, 22, 28, 40),
        bg_bot: Color::argb(214, 13, 17, 26),
        sub_top: Color::argb(40, 232, 244, 255),
        sub_bot: Color::argb(16, 178, 206, 238),
        rim_top: Color::argb(226, 240, 248, 255),
        rim_mid: Color::argb(66, 196, 224, 252),
        rim_bot: Color::argb(180, 218, 236, 255),
        sub_rim: Color::argb(92, 226, 240, 255),
        accent1: Color::argb(226, 194, 224, 252),
        accent2: Color::argb(248, 238, 248, 255),
        cpu_col: Color::rgb(156, 218, 255),
        ram_col: Color::rgb(204, 184, 255),
        bat_col: Color::rgb(142, 242, 188),
        text_main: Color::WHITE,
        text_sub: Color::argb(210, 218, 232, 248),
    }
}

/// Returns `Some(theme)` when the sampled pixels contain real chromatic hues,
/// or `None` when the image is blank/black/monochrome so callers can try secondary sources.
pub fn try_build_adaptive_theme_from_samples(samples: &[(u8, u8, u8)]) -> Option<SuiteTheme> {
    const BINS: usize = 36; // 10° hue buckets
    let mut bin_w = [0.0f64; BINS];
    let mut bin_sin = [0.0f64; BINS];
    let mut bin_cos = [0.0f64; BINS];
    let mut bin_s = [0.0f64; BINS];

    let mut luma_sum = 0.0f64;
    let mut total_w = 0.0f64;

    for &(r, g, b) in samples {
        let (h, s, l) = rgb_to_hsl(r, g, b);
        luma_sum += l;

        let max_c = r.max(g).max(b) as f64 / 255.0;
        let min_c = r.min(g).min(b) as f64 / 255.0;
        let chroma = max_c - min_c;

        // Keep bright pastel pixels (even when R/G/B == 255!), only filter near-black, pure white, or flat gray
        if l < 0.05 || l > 0.975 || chroma < 0.065 {
            continue;
        }

        let sat_factor = chroma.powf(1.30) * (0.42 + 0.58 * s);
        let light_factor = 1.0 - ((l - 0.58).abs() * 1.10).min(0.68);
        let w = sat_factor * light_factor;
        if w <= 0.0 {
            continue;
        }

        let idx = ((h / 10.0).floor() as usize) % BINS;
        let rad = h.to_radians();
        bin_w[idx] += w;
        bin_sin[idx] += rad.sin() * w;
        bin_cos[idx] += rad.cos() * w;
        bin_s[idx] += s * w;
        total_w += w;
    }

    let count = samples.len().max(1) as f64;
    let avg_luma = luma_sum / count;

    if total_w < 0.002 * count {
        return None;
    }

    // Circularly smooth histogram so neighboring hues form cohesive clusters
    let mut smooth = [0.0f64; BINS];
    for i in 0..BINS {
        let prev = (i + BINS - 1) % BINS;
        let next = (i + 1) % BINS;
        smooth[i] = bin_w[prev] * 0.22 + bin_w[i] * 0.56 + bin_w[next] * 0.22;
    }

    let extract_cluster = |center: usize| -> (f64, f64) {
        let mut s_sum = 0.0;
        let mut c_sum = 0.0;
        let mut sat_sum = 0.0;
        let mut w_sum = 0.0;
        for off in [BINS - 1, 0, 1] {
            let k = (center + off) % BINS;
            s_sum += bin_sin[k];
            c_sum += bin_cos[k];
            sat_sum += bin_s[k];
            w_sum += bin_w[k];
        }
        let hue = if w_sum > 1e-6 {
            s_sum.atan2(c_sum).to_degrees().rem_euclid(360.0)
        } else {
            center as f64 * 10.0 + 5.0
        };
        let sat = if w_sum > 1e-6 {
            (sat_sum / w_sum).clamp(0.25, 1.0)
        } else {
            0.70
        };
        (hue, sat)
    };

    // Primary dominant hue peak
    let mut best1 = 0usize;
    for i in 1..BINS {
        if smooth[i] > smooth[best1] {
            best1 = i;
        }
    }
    let (h1, s1_raw) = extract_cluster(best1);

    // Secondary distinct hue peak (at least 50° away — captures dual-tone wallpapers like pink + cyan!)
    let mut best2: Option<usize> = None;
    for i in 0..BINS {
        let dist = i.abs_diff(best1).min(BINS - i.abs_diff(best1));
        if dist < 5 {
            continue;
        }
        if smooth[i] >= smooth[best1] * 0.14 {
            if best2.map(|b| smooth[i] > smooth[b]).unwrap_or(true) {
                best2 = Some(i);
            }
        }
    }
    let (h2, s2_raw) = if let Some(b2) = best2 {
        extract_cluster(b2)
    } else {
        ((h1 + 30.0).rem_euclid(360.0), (s1_raw * 0.95).clamp(0.35, 0.95))
    };

    let is_bright_pastel = avg_luma > 0.52;

    // Build vivid, hue-faithful glass background (never crushed to flat gray 38,38,42)
    // while keeping strong contrast for white foreground typography.
    let (bg_a_top, bg_a_bot, bg_l_top, bg_l_bot, bg_s1, bg_s2, acc1_s, acc1_l, acc2_s, acc2_l) =
        if is_bright_pastel {
            (
                188u8,
                212u8,
                0.20,
                0.15,
                (s1_raw * 0.66).clamp(0.42, 0.62),
                (s2_raw * 0.62).clamp(0.38, 0.58),
                (s1_raw * 0.96).clamp(0.72, 0.92),
                0.73,
                (s2_raw * 0.98).clamp(0.74, 0.94),
                0.77,
            )
        } else {
            (
                204u8,
                224u8,
                0.125,
                0.085,
                (s1_raw * 0.58).clamp(0.34, 0.54),
                (s2_raw * 0.52).clamp(0.28, 0.48),
                (s1_raw * 0.92).clamp(0.62, 0.86),
                0.67,
                (s2_raw * 0.95).clamp(0.66, 0.88),
                0.75,
            )
        };

    let (ar1, ag1, ab1) = hsl_to_rgb(h1, acc1_s, acc1_l);
    let (ar2, ag2, ab2) = hsl_to_rgb(h2, acc2_s, acc2_l);
    let (lr1, lg1, lb1) = hsl_to_rgb(h1, (acc1_s * 0.85).clamp(0.45, 0.92), (acc1_l + 0.12).min(0.90));
    let (lr2, lg2, lb2) = hsl_to_rgb(h2, (acc2_s * 0.85).clamp(0.45, 0.94), (acc2_l + 0.11).min(0.92));

    let accent1_rgb = Color::rgb(ar1, ag1, ab1);
    let accent2_rgb = Color::rgb(ar2, ag2, ab2);

    Some(SuiteTheme {
        name: "Авто (шпалери)",
        swatch_color: accent1_rgb,
        is_liquid_glass: true,
        bg_top: hsl_color(bg_a_top, h1, bg_s1, bg_l_top),
        bg_bot: hsl_color(bg_a_bot, h2, bg_s2, bg_l_bot),
        sub_top: Color::argb(44, lr1, lg1, lb1),
        sub_bot: Color::argb(20, ar2, ag2, ab2),
        rim_top: Color::argb(228, lr2, lg2, lb2),
        rim_mid: Color::argb(82, ar1, ag1, ab1),
        rim_bot: Color::argb(185, lr1, lg1, lb1),
        sub_rim: Color::argb(96, lr2, lg2, lb2),
        accent1: Color::argb(236, ar1, ag1, ab1),
        accent2: Color::argb(248, ar2, ag2, ab2),
        cpu_col: accent1_rgb,
        ram_col: accent2_rgb,
        bat_col: Color::rgb(142, 242, 188),
        text_main: Color::WHITE,
        text_sub: hsl_color(214, h1, (acc1_s * 0.50).clamp(0.24, 0.52), 0.87),
    })
}

pub fn build_adaptive_theme_from_samples(samples: &[(u8, u8, u8)]) -> SuiteTheme {
    try_build_adaptive_theme_from_samples(samples).unwrap_or_else(crystal_glass_adaptive_theme)
}

pub fn try_build_adaptive_theme_from_bitmap(bmp: &Bitmap) -> Option<SuiteTheme> {
    let step_x = (bmp.width() / 48).max(1);
    let step_y = (bmp.height() / 28).max(1);
    let mut samples = Vec::with_capacity(48 * 28);
    let mut all_samples = Vec::with_capacity(48 * 28);

    let mut y = 0;
    while y < bmp.height() {
        let mut x = 0;
        while x < bmp.width() {
            let c = bmp.get_pixel(x, y);
            all_samples.push((c.r(), c.g(), c.b()));
            if c.a() >= 128 {
                samples.push((c.r(), c.g(), c.b()));
            }
            x += step_x;
        }
        y += step_y;
    }

    if samples.len() >= 16 {
        try_build_adaptive_theme_from_samples(&samples)
    } else {
        try_build_adaptive_theme_from_samples(&all_samples)
    }
}

pub fn build_adaptive_theme_from_bitmap(bmp: &Bitmap) -> SuiteTheme {
    try_build_adaptive_theme_from_bitmap(bmp).unwrap_or_else(crystal_glass_adaptive_theme)
}

pub fn save_adaptive_theme(t: &SuiteTheme) {
    let data = AdaptiveThemeFile {
        swatch: t.swatch_color.0,
        bg_top: t.bg_top.0,
        bg_bot: t.bg_bot.0,
        sub_top: t.sub_top.0,
        sub_bot: t.sub_bot.0,
        rim_top: t.rim_top.0,
        rim_mid: t.rim_mid.0,
        rim_bot: t.rim_bot.0,
        sub_rim: t.sub_rim.0,
        accent1: t.accent1.0,
        accent2: t.accent2.0,
        cpu_col: t.cpu_col.0,
        ram_col: t.ram_col.0,
        bat_col: t.bat_col.0,
        text_main: t.text_main.0,
        text_sub: t.text_sub.0,
    };
    if let Ok(json) = serde_json::to_string(&data) {
        let _ = crate::win_utils::atomic_write_file(&adaptive_theme_path(), json.as_bytes());
    }
}

pub fn load_adaptive_theme() -> Option<SuiteTheme> {
    let d: AdaptiveThemeFile =
        crate::win_utils::read_json_with_retry_and_corrupt_backup(&adaptive_theme_path())?;
    Some(SuiteTheme {
        name: "Авто (шпалери)",
        swatch_color: Color(d.swatch),
        is_liquid_glass: true,
        bg_top: Color(d.bg_top),
        bg_bot: Color(d.bg_bot),
        sub_top: Color(d.sub_top),
        sub_bot: Color(d.sub_bot),
        rim_top: Color(d.rim_top),
        rim_mid: Color(d.rim_mid),
        rim_bot: Color(d.rim_bot),
        sub_rim: Color(d.sub_rim),
        accent1: Color(d.accent1),
        accent2: Color(d.accent2),
        cpu_col: Color(d.cpu_col),
        ram_col: Color(d.ram_col),
        bat_col: Color(d.bat_col),
        text_main: Color(d.text_main),
        text_sub: Color(d.text_sub),
    })
}

pub fn load_all_themes_with_adaptive() -> [SuiteTheme; 6] {
    let mut themes = build_suite_themes();
    if let Some(adaptive) = load_adaptive_theme() {
        themes[0] = adaptive;
    }
    themes
}

pub fn load_active_theme() -> SuiteTheme {
    let cfg = DashboardConfig::load();
    let themes = load_all_themes_with_adaptive();
    themes[cfg.theme_index.min(themes.len() - 1)].clone()
}

pub fn broadcast_theme_sync() {
    broadcast_msg(MSG_THEME_SYNC, 0);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chroma_u8(c: Color) -> u8 {
        c.r().max(c.g()).max(c.b()) - c.r().min(c.g()).min(c.b())
    }

    #[test]
    fn pastel_pink_cyan_wallpaper_keeps_vivid_dual_accents_and_tinted_bg() {
        let mut samples = Vec::new();
        // Half bright pastel pink (R=255!), half bright pastel sky-blue (B=255!)
        for _ in 0..400 {
            samples.push((255, 178, 222));
        }
        for _ in 0..400 {
            samples.push((156, 222, 255));
        }
        for _ in 0..150 {
            samples.push((248, 244, 252)); // light highlights
        }

        let th = build_adaptive_theme_from_samples(&samples);
        // Must NOT collapse into flat gray!
        assert!(
            chroma_u8(th.accent1) >= 70,
            "accent1 too desaturated: {:?}",
            (th.accent1.r(), th.accent1.g(), th.accent1.b())
        );
        assert!(
            chroma_u8(th.accent2) >= 70,
            "accent2 too desaturated: {:?}",
            (th.accent2.r(), th.accent2.g(), th.accent2.b())
        );
        // Background must retain clear hue tint (not clamped gray 38,38,42)
        assert!(
            chroma_u8(th.bg_top) >= 24,
            "bg_top too gray: {:?}",
            (th.bg_top.r(), th.bg_top.g(), th.bg_top.b())
        );
        assert!(
            chroma_u8(th.bg_bot) >= 18,
            "bg_bot too gray: {:?}",
            (th.bg_bot.r(), th.bg_bot.g(), th.bg_bot.b())
        );
        // Accent1 and Accent2 should be distinct hues (pink vs cyan)
        let (h1, _, _) = rgb_to_hsl(th.accent1.r(), th.accent1.g(), th.accent1.b());
        let (h2, _, _) = rgb_to_hsl(th.accent2.r(), th.accent2.g(), th.accent2.b());
        let diff = (h1 - h2).abs().min(360.0 - (h1 - h2).abs());
        assert!(
            diff >= 60.0,
            "expected dual accents far apart, got h1={h1:.1} h2={h2:.1}"
        );
    }

    #[test]
    fn dark_forest_wallpaper_extracts_emerald_palette() {
        let mut samples = Vec::new();
        for _ in 0..500 {
            samples.push((24, 68, 50));
        }
        for _ in 0..200 {
            samples.push((18, 40, 32));
        }
        let th = build_adaptive_theme_from_samples(&samples);
        let (h1, s1, _) = rgb_to_hsl(th.accent1.r(), th.accent1.g(), th.accent1.b());
        assert!((120.0..=185.0).contains(&h1), "expected green hue, got {h1:.1}");
        assert!(s1 >= 0.45);
        assert!(th.bg_top.g() > th.bg_top.r());
    }

    #[test]
    fn monochrome_wallpaper_falls_back_to_crystal_glass() {
        let samples = vec![(40, 40, 40); 300];
        let th = build_adaptive_theme_from_samples(&samples);
        assert_eq!(th.swatch_color, Color::rgb(206, 228, 250));
    }
}
