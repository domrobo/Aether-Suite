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

#[derive(Clone, Debug)]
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

pub fn build_adaptive_theme_from_bitmap(bmp: &Bitmap) -> SuiteTheme {
    let mut sum_r: i64 = 0;
    let mut sum_g: i64 = 0;
    let mut sum_b: i64 = 0;
    let mut cnt: i64 = 0;
    let mut acc_r: i64 = 0;
    let mut acc_g: i64 = 0;
    let mut acc_b: i64 = 0;
    let mut acc_w: i64 = 0;

    let step_x = (bmp.width() / 32).max(1);
    let step_y = (bmp.height() / 20).max(1);

    let mut y = 0;
    while y < bmp.height() {
        let mut x = 0;
        while x < bmp.width() {
            let c = bmp.get_pixel(x, y);
            sum_r += c.r() as i64;
            sum_g += c.g() as i64;
            sum_b += c.b() as i64;
            cnt += 1;

            let max = c.r().max(c.g()).max(c.b()) as i64;
            let min = c.r().min(c.g()).min(c.b()) as i64;
            let sat = max - min;
            if max > 18 && max < 252 {
                let w = 1 + (sat * sat) / 140;
                acc_r += (c.r() as i64) * w;
                acc_g += (c.g() as i64) * w;
                acc_b += (c.b() as i64) * w;
                acc_w += w;
            }
            x += step_x;
        }
        y += step_y;
    }

    let avg_r = if cnt > 0 { (sum_r / cnt) as i32 } else { 18 };
    let avg_g = if cnt > 0 { (sum_g / cnt) as i32 } else { 20 };
    let avg_b = if cnt > 0 { (sum_b / cnt) as i32 } else { 26 };

    let ar = if acc_w > 0 { (acc_r / acc_w) as i32 } else { 200 };
    let ag = if acc_w > 0 { (acc_g / acc_w) as i32 } else { 215 };
    let ab = if acc_w > 0 { (acc_b / acc_w) as i32 } else { 235 };

    let a_max = ar.max(ag).max(ab).max(1) as f64;
    let boost = (236.0 / a_max).min(3.2);
    let br = ((ar as f64 * boost).round() as i32).clamp(36, 255);
    let bg = ((ag as f64 * boost).round() as i32).clamp(36, 255);
    let bb = ((ab as f64 * boost).round() as i32).clamp(36, 255);

    let dr = ((avg_r as f64 * 0.12 + br as f64 * 0.08) as i32 + 6).clamp(10, 38);
    let dg = ((avg_g as f64 * 0.12 + bg as f64 * 0.08) as i32 + 6).clamp(10, 38);
    let db = ((avg_b as f64 * 0.12 + bb as f64 * 0.08) as i32 + 8).clamp(12, 42);

    let accent = Color::rgb(br as u8, bg as u8, bb as u8);
    let sr = (br + 42).min(255) as u8;
    let sg = (bg + 42).min(255) as u8;
    let sb = (bb + 42).min(255) as u8;

    SuiteTheme {
        name: "Авто (шпалери)",
        swatch_color: accent,
        is_liquid_glass: true,
        bg_top: Color::argb(204, dr as u8, dg as u8, db as u8),
        bg_bot: Color::argb(
            224,
            (dr - 5).max(6) as u8,
            (dg - 5).max(6) as u8,
            (db - 5).max(8) as u8,
        ),
        sub_top: Color::argb(40, sr, sg, sb),
        sub_bot: Color::argb(16, br as u8, bg as u8, bb as u8),
        rim_top: Color::argb(220, sr, sg, sb),
        rim_mid: Color::argb(65, br as u8, bg as u8, bb as u8),
        rim_bot: Color::argb(165, sr, sg, sb),
        sub_rim: Color::argb(85, sr, sg, sb),
        accent1: Color::argb(230, br as u8, bg as u8, bb as u8),
        accent2: Color::argb(248, sr, sg, sb),
        cpu_col: accent,
        ram_col: Color::rgb(
            (bb + 55).min(255) as u8,
            (br + 55).min(255) as u8,
            (bg + 55).min(255) as u8,
        ),
        bat_col: Color::rgb(142, 242, 188),
        text_main: Color::WHITE,
        text_sub: Color::argb(205, (br + 80).min(255) as u8, (bg + 80).min(255) as u8, (bb + 80).min(255) as u8),
    }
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
        let _ = std::fs::write(adaptive_theme_path(), json);
    }
}

pub fn load_adaptive_theme() -> Option<SuiteTheme> {
    let raw = std::fs::read_to_string(adaptive_theme_path()).ok()?;
    let d: AdaptiveThemeFile = serde_json::from_str(&raw).ok()?;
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
