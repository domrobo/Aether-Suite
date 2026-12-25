//! Aether Sync 2.0 — Unified Ecosystem Theme Generator & Synchronizer.
//!
//! Derives a cohesive dark-matte + accent palette from any active `SuiteTheme`
//! (Wallpaper Engine adaptive palette or built-in presets) and synchronizes:
//! - Windows 11 DWM Accent Color
//! - Windows Terminal (`Aether Sync` color scheme)
//! - VS Code (`workbench.colorCustomizations`)
//! - Obsidian (live CSS snippet `.obsidian/snippets/aether-sync.css` + auto-enable)
//! - Discord client mods (Vencord / Vesktop / Equicord / BetterDiscord / ArmCord live `.theme.css`)
//! - Firefox / Zen / Floorp (`chrome/aether-sync.css` + idempotent `@import` + `user.js`)

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};
use windows::core::{PCSTR, PCWSTR};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_READ, KEY_WRITE, REG_BINARY, REG_DWORD, REG_SZ, REG_VALUE_TYPE,
};

use crate::gdip::Color;
use crate::suite_ipc::SuiteConfig;
use crate::theme::SuiteTheme;
use crate::win_utils::{exe_dir, to_wide};

/// Which ecosystem targets should be synchronized.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EcosystemSyncTargets {
    pub windows_accent: bool,
    pub terminal: bool,
    pub vscode: bool,
    pub obsidian: bool,
    pub discord: bool,
    pub firefox_zen: bool,
}

impl EcosystemSyncTargets {
    pub fn from_suite_cfg(cfg: &SuiteConfig) -> Self {
        Self {
            windows_accent: cfg.sync_windows_accent,
            terminal: cfg.sync_terminal_palette,
            vscode: cfg.sync_vscode_palette,
            obsidian: cfg.sync_obsidian_theme,
            discord: cfg.sync_discord_theme,
            firefox_zen: cfg.sync_firefox_zen_theme,
        }
    }

    pub fn any(&self) -> bool {
        self.windows_accent
            || self.terminal
            || self.vscode
            || self.obsidian
            || self.discord
            || self.firefox_zen
    }
}

/// Summary of what a sync pass updated on disk / in OS.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncSummary {
    pub windows_dwm: bool,
    pub terminal_files: usize,
    pub vscode_synced: bool,
    pub obsidian_vaults: usize,
    pub discord_mods: usize,
    pub firefox_zen_profiles: usize,
}

impl SyncSummary {
    pub fn format_toast(&self, lang: crate::i18n::Lang) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.windows_dwm {
            parts.push("DWM".to_string());
        }
        if self.terminal_files > 0 {
            parts.push("Terminal".to_string());
        }
        if self.vscode_synced {
            parts.push("VS Code".to_string());
        }
        if self.obsidian_vaults > 0 {
            parts.push(format!("Obsidian ({})", self.obsidian_vaults));
        }
        if self.discord_mods > 0 {
            parts.push(format!("Discord ({})", self.discord_mods));
        }
        if self.firefox_zen_profiles > 0 {
            parts.push(format!("Firefox/Zen ({})", self.firefox_zen_profiles));
        }

        if parts.is_empty() {
            crate::i18n::tr(
                lang,
                "Файли тем збережено у themes/ (інші програми не знайдено)",
                "Theme files saved to themes/ (no target apps detected)",
            )
            .to_string()
        } else {
            format!(
                "{}: {}",
                crate::i18n::tr(lang, "Aether Sync 2.0 оновлено", "Aether Sync 2.0 updated"),
                parts.join(", ")
            )
        }
    }
}

/// Unified color palette derived from `SuiteTheme` for external apps.
#[derive(Clone, Debug)]
pub struct SyncPalette {
    pub theme_name: String,
    pub bg_deep: (u8, u8, u8),
    pub bg_base: (u8, u8, u8),
    pub bg_elevated: (u8, u8, u8),
    pub bg_hover: (u8, u8, u8),
    pub border: (u8, u8, u8),
    pub accent: (u8, u8, u8),
    pub accent_soft: (u8, u8, u8),
    pub accent_dim: (u8, u8, u8),
    pub accent_fg: (u8, u8, u8),
    pub text_main: (u8, u8, u8),
    pub text_sub: (u8, u8, u8),
    pub text_muted: (u8, u8, u8),
    pub green: (u8, u8, u8),
    pub yellow: (u8, u8, u8),
    pub red: (u8, u8, u8),
    pub accent_hsl: (u16, u8, u8),
}

fn mix_rgb(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> (u8, u8, u8) {
    let t = t.clamp(0.0, 1.0);
    let ch = |x: u8, y: u8| -> u8 {
        ((x as f32) + ((y as f32) - (x as f32)) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    (ch(a.0, b.0), ch(a.1, b.1), ch(a.2, b.2))
}

fn lift_rgb(c: (u8, u8, u8), delta: i32) -> (u8, u8, u8) {
    (
        (c.0 as i32 + delta).clamp(0, 255) as u8,
        (c.1 as i32 + delta).clamp(0, 255) as u8,
        (c.2 as i32 + delta).clamp(0, 255) as u8,
    )
}

fn rgb_hex(c: (u8, u8, u8)) -> String {
    format!("#{:02x}{:02x}{:02x}", c.0, c.1, c.2)
}

fn rgba_hex(c: (u8, u8, u8), a: u8) -> String {
    format!("#{:02x}{:02x}{:02x}{:02x}", c.0, c.1, c.2, a)
}

fn rgb_to_hsl_deg_pct(c: (u8, u8, u8)) -> (u16, u8, u8) {
    let r = c.0 as f64 / 255.0;
    let g = c.1 as f64 / 255.0;
    let b = c.2 as f64 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d < 1e-6 {
        return (0, 0, (l * 100.0).round() as u8);
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let mut h = if (max - r).abs() < 1e-6 {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if (max - g).abs() < 1e-6 {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h = (h * 60.0).rem_euclid(360.0);
    (
        h.round() as u16 % 360,
        (s * 100.0).round().clamp(0.0, 100.0) as u8,
        (l * 100.0).round().clamp(0.0, 100.0) as u8,
    )
}

impl SyncPalette {
    pub fn from_theme(th: &SuiteTheme) -> Self {
        let bot = (th.bg_bot.r(), th.bg_bot.g(), th.bg_bot.b());
        let top = (th.bg_top.r(), th.bg_top.g(), th.bg_top.b());
        let accent = (th.accent1.r(), th.accent1.g(), th.accent1.b());
        let accent_soft = (th.accent2.r(), th.accent2.g(), th.accent2.b());

        // Rich dark matte steps preserving the active theme's hue
        let bg_deep = mix_rgb(bot, (14, 15, 20), 0.25);
        let bg_base = lift_rgb(mix_rgb(top, (22, 24, 31), 0.22), 5);
        let bg_elevated = lift_rgb(bg_base, 11);
        let bg_hover = lift_rgb(bg_base, 21);
        let border = mix_rgb(lift_rgb(bg_base, 28), accent, 0.16);

        let accent_dim = mix_rgb(bg_elevated, accent, 0.42);

        let luma = 0.299 * (accent.0 as f32) + 0.587 * (accent.1 as f32) + 0.114 * (accent.2 as f32);
        let accent_fg = if luma > 152.0 {
            (15, 17, 22)
        } else {
            (255, 255, 255)
        };

        let text_main = mix_rgb((240, 243, 250), (th.text_main.r(), th.text_main.g(), th.text_main.b()), 0.35);
        let text_sub = mix_rgb((162, 169, 186), (th.text_sub.r(), th.text_sub.g(), th.text_sub.b()), 0.38);
        let text_muted = mix_rgb((118, 125, 142), (th.text_sub.r(), th.text_sub.g(), th.text_sub.b()), 0.24);

        let green = (th.bat_col.r(), th.bat_col.g(), th.bat_col.b());
        let yellow = (249, 226, 175);
        let red = (243, 139, 168);

        Self {
            theme_name: th.name.to_string(),
            bg_deep,
            bg_base,
            bg_elevated,
            bg_hover,
            border,
            accent,
            accent_soft,
            accent_dim,
            accent_fg,
            text_main,
            text_sub,
            text_muted,
            green,
            yellow,
            red,
            accent_hsl: rgb_to_hsl_deg_pct(accent),
        }
    }

    pub fn from_accent_color(accent: Color) -> Self {
        let mut th = crate::theme::crystal_glass_adaptive_theme();
        let r = accent.r();
        let g = accent.g();
        let b = accent.b();
        th.accent1 = Color::rgb(r, g, b);
        th.accent2 = Color::rgb(
            (r as u16 + 24).min(255) as u8,
            (g as u16 + 24).min(255) as u8,
            (b as u16 + 24).min(255) as u8,
        );
        th.bg_top = Color::rgb(
            (r as u32 / 14 + 12).min(34) as u8,
            (g as u32 / 14 + 13).min(34) as u8,
            (b as u32 / 14 + 18).min(38) as u8,
        );
        th.bg_bot = Color::rgb(
            (r as u32 / 18 + 8).min(24) as u8,
            (g as u32 / 18 + 9).min(24) as u8,
            (b as u32 / 18 + 13).min(28) as u8,
        );
        Self::from_theme(&th)
    }
}

pub fn themes_output_dir() -> PathBuf {
    exe_dir().join("themes")
}

// ============================================================================
// Pure Theme Content Generators (100% unit-testable)
// ============================================================================

/// Generates a live Obsidian dark-mode CSS snippet (`aether-sync.css`).
pub fn generate_obsidian_css(p: &SyncPalette) -> String {
    let (h, s, l) = p.accent_hsl;
    format!(
        r#"/* Generated automatically by Aether Suite — Aether Sync 2.0 ({name}) */
/* Do not edit manually; changes are overwritten on theme/wallpaper sync. */

body.theme-dark {{
  --accent-h: {h};
  --accent-s: {s}%;
  --accent-l: {l}%;

  --background-primary: {bg_base};
  --background-primary-alt: {bg_elevated};
  --background-secondary: {bg_deep};
  --background-secondary-alt: {bg_deep};

  --titlebar-background: {bg_deep};
  --titlebar-background-focused: {bg_deep};
  --ribbon-background: {bg_deep};
  --ribbon-background-collapsed: {bg_deep};

  --background-modifier-border: {border};
  --background-modifier-border-hover: {accent_dim};
  --background-modifier-border-focus: {accent};
  --background-modifier-hover: {bg_hover};
  --background-modifier-active-hover: {accent_dim};
  --background-modifier-form-field: {bg_elevated};

  --interactive-normal: {bg_elevated};
  --interactive-hover: {bg_hover};
  --interactive-accent: {accent};
  --interactive-accent-hover: {accent_soft};
  --text-on-accent: {accent_fg};

  --text-normal: {text_main};
  --text-muted: {text_sub};
  --text-faint: {text_muted};
  --text-accent: {accent};
  --text-accent-hover: {accent_soft};
  --link-color: {accent};
  --link-color-hover: {accent_soft};
  --link-external-color: {accent_soft};

  --tag-color: {accent};
  --tag-background: {tag_bg};
  --tag-background-hover: {accent_dim};
  --code-background: {bg_deep};
  --blockquote-border-color: {accent};
  --text-selection: {sel_bg};
  --nav-item-background-active: {bg_hover};
  --nav-item-color-active: {accent};
  --tab-text-color-focused-active-current: {accent};
}}
"#,
        name = p.theme_name,
        h = h,
        s = s,
        l = l,
        bg_base = rgb_hex(p.bg_base),
        bg_elevated = rgb_hex(p.bg_elevated),
        bg_deep = rgb_hex(p.bg_deep),
        bg_hover = rgb_hex(p.bg_hover),
        border = rgb_hex(p.border),
        accent = rgb_hex(p.accent),
        accent_soft = rgb_hex(p.accent_soft),
        accent_dim = rgb_hex(p.accent_dim),
        accent_fg = rgb_hex(p.accent_fg),
        text_main = rgb_hex(p.text_main),
        text_sub = rgb_hex(p.text_sub),
        text_muted = rgb_hex(p.text_muted),
        tag_bg = rgba_hex(p.accent, 36),
        sel_bg = rgba_hex(p.accent, 68),
    )
}

/// Generates a live Discord client-mod theme (`aether-sync.theme.css`) compatible with
/// Vencord, Vesktop, Equicord, BetterDiscord, and ArmCord (modern + classic Discord tokens).
pub fn generate_discord_css(p: &SyncPalette) -> String {
    format!(
        r#"/**
 * @name Aether Sync
 * @author Aether Suite
 * @version 2.0.0
 * @description Live adaptive theme synced with Aether Suite ({name}).
 */

.theme-dark,
.theme-darker,
.theme-midnight,
:root {{
  /* Modern Discord Visual Refresh surfaces */
  --bg-base-primary: {bg_base} !important;
  --bg-base-secondary: {bg_deep} !important;
  --bg-base-tertiary: {bg_deep} !important;
  --background-base-low: {bg_base} !important;
  --background-base-lower: {bg_deep} !important;
  --background-base-lowest: {bg_deep} !important;
  --bg-surface-raised: {bg_elevated} !important;
  --bg-surface-overlay: {bg_elevated} !important;
  --background-surface-high: {bg_elevated} !important;
  --background-surface-higher: {bg_hover} !important;
  --background-surface-highest: {bg_hover} !important;

  /* Classic Discord surface tokens */
  --background-primary: {bg_base} !important;
  --background-secondary: {bg_deep} !important;
  --background-secondary-alt: {bg_deep} !important;
  --background-tertiary: {bg_deep} !important;
  --background-floating: {bg_elevated} !important;
  --background-accent: {accent_dim} !important;
  --background-modifier-hover: {hover_rgba} !important;
  --background-modifier-active: {active_rgba} !important;
  --background-modifier-selected: {sel_rgba} !important;
  --background-modifier-accent: {border} !important;
  --channeltextarea-background: {bg_elevated} !important;
  --chat-background-default: {bg_base} !important;
  --home-background: {bg_base} !important;
  --input-background: {bg_deep} !important;
  --modal-background: {bg_base} !important;
  --modal-footer-background: {bg_deep} !important;

  /* Brand & Accent */
  --bg-brand: {accent} !important;
  --brand-400: {accent_soft} !important;
  --brand-500: {accent} !important;
  --brand-560: {accent_dim} !important;
  --brand-600: {accent_dim} !important;
  --brand-experiment: {accent} !important;
  --brand-experiment-560: {accent_dim} !important;
  --button-filled-brand-background: {accent} !important;
  --button-filled-brand-background-hover: {accent_soft} !important;
  --button-filled-brand-text: {accent_fg} !important;

  /* Text & Links */
  --text-normal: {text_main} !important;
  --text-default: {text_main} !important;
  --text-muted: {text_sub} !important;
  --text-link: {accent} !important;
  --header-primary: {text_main} !important;
  --header-secondary: {text_sub} !important;
  --channels-default: {text_sub} !important;
  --interactive-normal: {text_sub} !important;
  --interactive-hover: {text_main} !important;
  --interactive-active: {accent} !important;
  --interactive-muted: {text_muted} !important;

  /* Borders & Scrollbar */
  --border-subtle: {border} !important;
  --border-normal: {border} !important;
  --scrollbar-auto-thumb: {bg_hover} !important;
  --scrollbar-auto-track: {bg_deep} !important;
  --scrollbar-thin-thumb: {bg_hover} !important;
}}
"#,
        name = p.theme_name,
        bg_base = rgb_hex(p.bg_base),
        bg_deep = rgb_hex(p.bg_deep),
        bg_elevated = rgb_hex(p.bg_elevated),
        bg_hover = rgb_hex(p.bg_hover),
        border = rgb_hex(p.border),
        accent = rgb_hex(p.accent),
        accent_soft = rgb_hex(p.accent_soft),
        accent_dim = rgb_hex(p.accent_dim),
        accent_fg = rgb_hex(p.accent_fg),
        text_main = rgb_hex(p.text_main),
        text_sub = rgb_hex(p.text_sub),
        text_muted = rgb_hex(p.text_muted),
        hover_rgba = rgba_hex(p.accent, 22),
        active_rgba = rgba_hex(p.accent, 38),
        sel_rgba = rgba_hex(p.accent, 52),
    )
}

/// Generates a Firefox / Zen Browser / Floorp stylesheet (`aether-sync.css`).
pub fn generate_firefox_zen_css(p: &SyncPalette) -> String {
    format!(
        r#"/* Generated automatically by Aether Suite — Aether Sync 2.0 ({name}) */

:root {{
  /* Zen Browser native palette */
  --zen-primary-color: {accent} !important;
  --zen-colors-primary: {bg_elevated} !important;
  --zen-colors-secondary: {bg_base} !important;
  --zen-colors-tertiary: {bg_deep} !important;
  --zen-colors-border: {border} !important;
  --zen-themed-toolbar-bg: {bg_deep} !important;
  --zen-main-browser-background: {bg_deep} !important;
  --zen-toolbar-element-bg: {bg_elevated} !important;

  /* Firefox & Gecko shared chrome palette */
  --lwt-accent-color: {bg_deep} !important;
  --lwt-text-color: {text_main} !important;
  --toolbar-bgcolor: {bg_base} !important;
  --toolbar-color: {text_main} !important;
  --toolbar-field-background-color: {bg_elevated} !important;
  --toolbar-field-color: {text_main} !important;
  --toolbar-field-border-color: {border} !important;
  --toolbar-field-focus-background-color: {bg_elevated} !important;
  --toolbar-field-focus-color: {text_main} !important;
  --toolbar-field-focus-border-color: {accent} !important;
  --tab-selected-bgcolor: {bg_elevated} !important;
  --tab-selected-textcolor: {text_main} !important;
  --chrome-content-separator-color: {border} !important;
  --focus-outline-color: {accent} !important;
  --toolbarbutton-hover-background: {bg_hover} !important;
  --toolbarbutton-active-background: {accent_dim} !important;
  --arrowpanel-background: {bg_elevated} !important;
  --arrowpanel-color: {text_main} !important;
  --arrowpanel-border-color: {border} !important;
  --urlbar-box-bgcolor: {bg_hover} !important;
  --urlbar-box-text-color: {text_main} !important;
  --lwt-tab-line-color: {accent} !important;
}}

#urlbar[focused="true"] > #urlbar-background {{
  border-color: {accent} !important;
}}
"#,
        name = p.theme_name,
        bg_deep = rgb_hex(p.bg_deep),
        bg_base = rgb_hex(p.bg_base),
        bg_elevated = rgb_hex(p.bg_elevated),
        bg_hover = rgb_hex(p.bg_hover),
        border = rgb_hex(p.border),
        accent = rgb_hex(p.accent),
        accent_dim = rgb_hex(p.accent_dim),
        text_main = rgb_hex(p.text_main),
    )
}

/// Ensures `@import "aether-sync.css";` appears cleanly at the top of `userChrome.css`
/// (after any `@charset` directive) without clobbering existing user rules.
pub fn upsert_user_chrome_import(existing: &str) -> String {
    let import_line = "@import \"aether-sync.css\";";
    if existing.contains("aether-sync.css") {
        return existing.to_string();
    }
    let trimmed = existing.trim_start();
    if trimmed.is_empty() {
        return format!("{}\n", import_line);
    }
    if trimmed.to_ascii_lowercase().starts_with("@charset") {
        if let Some(nl) = existing.find('\n') {
            let (head, rest) = existing.split_at(nl + 1);
            return format!("{}{}\n{}", head, import_line, rest);
        }
    }
    format!("{}\n\n{}", import_line, existing)
}

/// Ensures `toolkit.legacyUserProfileCustomizations.stylesheets` is enabled in `user.js`.
pub fn upsert_user_js_stylesheets_pref(existing: &str) -> String {
    let key = "toolkit.legacyUserProfileCustomizations.stylesheets";
    if existing.contains(key) {
        return existing.to_string();
    }
    let pref = "user_pref(\"toolkit.legacyUserProfileCustomizations.stylesheets\", true);";
    if existing.trim().is_empty() {
        format!("// Enabled by Aether Suite (Aether Sync 2.0)\n{}\n", pref)
    } else if existing.ends_with('\n') {
        format!("{}\n// Enabled by Aether Suite (Aether Sync 2.0)\n{}\n", existing, pref)
    } else {
        format!("{}\n\n// Enabled by Aether Suite (Aether Sync 2.0)\n{}\n", existing, pref)
    }
}

/// Idempotently adds `entry` to a JSON string array under `key` while preserving all other fields.
pub fn upsert_json_string_array_entry(raw: &str, key: &str, entry: &str) -> Option<String> {
    let mut root: Value = if raw.trim().is_empty() {
        Value::Object(Map::new())
    } else {
        serde_json::from_str(raw).ok()?
    };
    let obj = root.as_object_mut()?;
    let arr_val = obj
        .entry(key.to_string())
        .or_insert_with(|| Value::Array(Vec::new()));
    let arr = arr_val.as_array_mut()?;
    if !arr.iter().any(|v| v.as_str() == Some(entry)) {
        arr.push(Value::String(entry.to_string()));
    }
    serde_json::to_string_pretty(&root).ok()
}

// ============================================================================
// OS & App Synchronizers
// ============================================================================

fn reg_write_hkcu_dword(subkey: &str, name: &str, val: u32) {
    unsafe {
        let sk = to_wide(subkey);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sk.as_ptr()), 0, KEY_WRITE, &mut hkey).is_ok() {
            let vn = to_wide(name);
            let bytes = val.to_le_bytes();
            let _ = RegSetValueExW(hkey, PCWSTR(vn.as_ptr()), 0, REG_DWORD, Some(&bytes));
            let _ = RegCloseKey(hkey);
        }
    }
}

fn reg_read_hkcu_dword(subkey: &str, name: &str) -> Option<u32> {
    unsafe {
        let sk = to_wide(subkey);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sk.as_ptr()), 0, KEY_READ, &mut hkey).is_err() {
            return None;
        }
        let vn = to_wide(name);
        let mut reg_type = REG_VALUE_TYPE(0);
        let mut val: u32 = 0;
        let mut len: u32 = std::mem::size_of::<u32>() as u32;
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(vn.as_ptr()),
            None,
            Some(&mut reg_type),
            Some(&mut val as *mut u32 as *mut u8),
            Some(&mut len),
        )
        .is_ok()
            && reg_type == REG_DWORD
            && len == 4;
        let _ = RegCloseKey(hkey);
        if ok {
            Some(val)
        } else {
            None
        }
    }
}

fn reg_write_hkcu_sz(subkey: &str, name: &str, val: &str) {
    unsafe {
        let sk = to_wide(subkey);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sk.as_ptr()), 0, KEY_WRITE, &mut hkey).is_ok() {
            let vn = to_wide(name);
            let data_w = to_wide(val);
            let bytes =
                std::slice::from_raw_parts(data_w.as_ptr() as *const u8, data_w.len() * 2);
            let _ = RegSetValueExW(hkey, PCWSTR(vn.as_ptr()), 0, REG_SZ, Some(bytes));
            let _ = RegCloseKey(hkey);
        }
    }
}

fn reg_write_hkcu_binary(subkey: &str, name: &str, bytes: &[u8]) {
    unsafe {
        let sk = to_wide(subkey);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sk.as_ptr()), 0, KEY_WRITE, &mut hkey).is_ok() {
            let vn = to_wide(name);
            let _ = RegSetValueExW(hkey, PCWSTR(vn.as_ptr()), 0, REG_BINARY, Some(bytes));
            let _ = RegCloseKey(hkey);
        }
    }
}

/// Builds Windows 11's 32-byte `Explorer\Accent\AccentPalette` (8 × RGBA shades from Light3 to Dark3).
fn build_windows_accent_palette(accent: (u8, u8, u8)) -> [u8; 32] {
    let shades: [(u8, u8, u8); 8] = [
        mix_rgb(accent, (255, 255, 255), 0.72), // 0: SystemAccentLight3
        mix_rgb(accent, (255, 255, 255), 0.50), // 1: SystemAccentLight2
        mix_rgb(accent, (255, 255, 255), 0.24), // 2: SystemAccentLight1
        accent,                                 // 3: SystemAccent
        mix_rgb(accent, (0, 0, 0), 0.18),       // 4: SystemAccentDark1
        mix_rgb(accent, (0, 0, 0), 0.38),       // 5: SystemAccentDark2
        mix_rgb(accent, (0, 0, 0), 0.62),       // 6: SystemAccentDark3
        accent,                                 // 7: Complement / reserved
    ];
    let mut out = [0u8; 32];
    for (i, (r, g, b)) in shades.into_iter().enumerate() {
        out[i * 4] = r;
        out[i * 4 + 1] = g;
        out[i * 4 + 2] = b;
        out[i * 4 + 3] = 0;
    }
    out
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct DwmColorizationParams {
    clr_color: u32,
    clr_afterglow: u32,
    n_intensity: u32,
    clr_afterglow_balance: u32,
    clr_blur_balance: u32,
    clr_glass_reflection_intensity: u32,
    f_opaque: u32,
}

/// Applies live DWM colorization directly via `dwmapi.dll` (`DwmpGetColorizationParameters` #127 /
/// `DwmpSetColorizationParameters` #131) in ~5 ms — same mechanism used by Wallpaper Engine —
/// without broadcasting `WM_SETTINGCHANGE("ImmersiveColorSet")`, which stalls `WH_MOUSE_LL` hooks
/// (>300 ms) and triggers Windows `win32k` mouse-move timeout beeps.
fn apply_dwm_colorization_live(argb: u32) {
    type GetFn = unsafe extern "system" fn(*mut DwmColorizationParams) -> i32;
    type SetFn = unsafe extern "system" fn(*const DwmColorizationParams, u32) -> i32;

    unsafe {
        let dll = to_wide("dwmapi.dll");
        let Ok(hmod) = LoadLibraryW(PCWSTR(dll.as_ptr())) else {
            return;
        };
        let p_get = GetProcAddress(hmod, PCSTR(std::ptr::without_provenance::<u8>(127)));
        let p_set = GetProcAddress(hmod, PCSTR(std::ptr::without_provenance::<u8>(131)));
        if let (Some(f_get), Some(f_set)) = (p_get, p_set) {
            let get_params: GetFn = std::mem::transmute(f_get);
            let set_params: SetFn = std::mem::transmute(f_set);
            let mut params = DwmColorizationParams::default();
            if get_params(&mut params) == 0 {
                params.clr_color = argb;
                params.clr_afterglow = argb;
                let _ = set_params(&params, 0);
            }
        }
    }
}

pub fn sync_windows_dwm(p: &SyncPalette) {
    let (r, g, b) = p.accent;
    let abgr: u32 = 0xFF00_0000 | ((b as u32) << 16) | ((g as u32) << 8) | (r as u32);
    let argb: u32 = 0xC400_0000 | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
    if reg_read_hkcu_dword("Software\\Microsoft\\Windows\\DWM", "AccentColor") == Some(abgr)
        && reg_read_hkcu_dword("Software\\Microsoft\\Windows\\DWM", "AutoColorization") == Some(0)
    {
        return;
    }

    let dark1 = mix_rgb(p.accent, (0, 0, 0), 0.18);
    let start_abgr: u32 =
        0xFF00_0000 | ((dark1.2 as u32) << 16) | ((dark1.1 as u32) << 8) | (dark1.0 as u32);
    let palette = build_windows_accent_palette(p.accent);

    reg_write_hkcu_sz("Control Panel\\Desktop", "AutoColorization", "0");
    reg_write_hkcu_dword("Software\\Microsoft\\Windows\\DWM", "AutoColorization", 0);
    reg_write_hkcu_dword("Software\\Microsoft\\Windows\\DWM", "AccentColor", abgr);
    reg_write_hkcu_dword("Software\\Microsoft\\Windows\\DWM", "ColorizationColor", argb);
    reg_write_hkcu_dword(
        "Software\\Microsoft\\Windows\\DWM",
        "ColorizationAfterglow",
        argb,
    );
    reg_write_hkcu_dword(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent",
        "AccentColorMenu",
        abgr,
    );
    reg_write_hkcu_dword(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent",
        "StartColorMenu",
        start_abgr,
    );
    reg_write_hkcu_binary(
        "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent",
        "AccentPalette",
        &palette,
    );

    apply_dwm_colorization_live(argb);
}

pub fn sync_windows_terminal(p: &SyncPalette) -> usize {
    let Ok(local) = std::env::var("LOCALAPPDATA") else {
        return 0;
    };
    let candidates = [
        PathBuf::from(&local)
            .join("Packages\\Microsoft.WindowsTerminal_8wekyb3d8bbwe\\LocalState\\settings.json"),
        PathBuf::from(&local).join(
            "Packages\\Microsoft.WindowsTerminalPreview_8wekyb3d8bbwe\\LocalState\\settings.json",
        ),
        PathBuf::from(&local).join("Microsoft\\Windows Terminal\\settings.json"),
    ];
    let mut updated = 0usize;
    let acc_hex = rgb_hex(p.accent);
    let acc_soft = rgb_hex(p.accent_soft);
    let scheme = json!({
        "name": "Aether Sync",
        "background": rgb_hex(p.bg_base),
        "foreground": rgb_hex(p.text_main),
        "cursorColor": acc_hex,
        "selectionBackground": rgb_hex(p.accent_dim),
        "black": rgb_hex(p.bg_deep),
        "red": rgb_hex(p.red),
        "green": rgb_hex(p.green),
        "yellow": rgb_hex(p.yellow),
        "blue": acc_hex,
        "purple": "#CBA6F7",
        "cyan": "#89DCEB",
        "white": rgb_hex(p.text_main),
        "brightBlack": rgb_hex(p.text_muted),
        "brightRed": rgb_hex(p.red),
        "brightGreen": rgb_hex(p.green),
        "brightYellow": rgb_hex(p.yellow),
        "brightBlue": acc_soft,
        "brightPurple": "#CBA6F7",
        "brightCyan": "#94E2D5",
        "brightWhite": "#FFFFFF"
    });

    for path in candidates {
        if !path.is_file() {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(mut root) = crate::win_utils::parse_jsonc_value(&raw) else {
            continue;
        };
        if let Some(obj) = root.as_object_mut() {
            let schemes = obj
                .entry("schemes")
                .or_insert_with(|| Value::Array(Vec::new()));
            if let Some(arr) = schemes.as_array_mut() {
                if let Some(slot) = arr
                    .iter_mut()
                    .find(|s| s.get("name").and_then(|n| n.as_str()) == Some("Aether Sync"))
                {
                    *slot = scheme.clone();
                } else {
                    arr.push(scheme.clone());
                }
            }
            let profiles = obj
                .entry("profiles")
                .or_insert_with(|| Value::Object(Map::new()));
            if let Some(p_obj) = profiles.as_object_mut() {
                let defs = p_obj
                    .entry("defaults")
                    .or_insert_with(|| Value::Object(Map::new()));
                if let Some(d_obj) = defs.as_object_mut() {
                    d_obj.insert(
                        "colorScheme".to_string(),
                        Value::String("Aether Sync".to_string()),
                    );
                }
            }
        }
        if let Ok(out) = serde_json::to_string_pretty(&root) {
            if crate::win_utils::atomic_write_file(&path, out.as_bytes()).is_ok() {
                updated += 1;
            }
        }
    }
    updated
}

pub fn sync_vscode_accent(p: &SyncPalette) -> bool {
    let Ok(appdata) = std::env::var("APPDATA") else {
        return false;
    };
    let path = PathBuf::from(appdata).join("Code\\User\\settings.json");
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return false;
    };
    let Ok(mut root) = crate::win_utils::parse_jsonc_value(&raw) else {
        return false;
    };
    let acc_hex = rgb_hex(p.accent);
    let dim_hex = rgb_hex(p.accent_dim);
    let fg_hex = rgb_hex(p.accent_fg);
    if let Some(obj) = root.as_object_mut() {
        let cust = obj
            .entry("workbench.colorCustomizations")
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(c_obj) = cust.as_object_mut() {
            c_obj.insert("focusBorder".to_string(), Value::String(acc_hex.clone()));
            c_obj.insert(
                "activityBarBadge.background".to_string(),
                Value::String(acc_hex.clone()),
            );
            c_obj.insert(
                "activityBarBadge.foreground".to_string(),
                Value::String(fg_hex.clone()),
            );
            c_obj.insert(
                "tab.activeBorderTop".to_string(),
                Value::String(acc_hex.clone()),
            );
            c_obj.insert(
                "statusBarItem.remoteBackground".to_string(),
                Value::String(dim_hex.clone()),
            );
            c_obj.insert(
                "textLink.foreground".to_string(),
                Value::String(acc_hex.clone()),
            );
            c_obj.insert("button.background".to_string(), Value::String(acc_hex));
            c_obj.insert("button.foreground".to_string(), Value::String(fg_hex));
        }
    }
    if let Ok(out) = serde_json::to_string_pretty(&root) {
        return crate::win_utils::atomic_write_file(&path, out.as_bytes()).is_ok();
    }
    false
}

fn discover_obsidian_vaults() -> Vec<PathBuf> {
    let mut vaults: Vec<PathBuf> = Vec::new();
    if let Ok(appdata) = std::env::var("APPDATA") {
        let cfg = PathBuf::from(appdata).join("obsidian\\obsidian.json");
        if let Ok(raw) = std::fs::read_to_string(&cfg) {
            if let Ok(root) = serde_json::from_str::<Value>(&raw) {
                if let Some(map) = root.get("vaults").and_then(|v| v.as_object()) {
                    for entry in map.values() {
                        if let Some(p_str) = entry.get("path").and_then(|p| p.as_str()) {
                            let p = PathBuf::from(p_str);
                            if p.is_dir() && !vaults.iter().any(|x| x == &p) {
                                vaults.push(p);
                            }
                        }
                    }
                }
            }
        }
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let fallback = PathBuf::from(profile).join("Documents\\Obsidian Vault");
        if fallback.is_dir() && !vaults.iter().any(|x| x == &fallback) {
            vaults.push(fallback);
        }
    }
    vaults
}

pub fn sync_obsidian(p: &SyncPalette, out_dir: &Path) -> usize {
    let css = generate_obsidian_css(p);
    let _ = std::fs::create_dir_all(out_dir);
    let _ = std::fs::write(out_dir.join("obsidian-aether-sync.css"), &css);

    let mut count = 0usize;
    for vault in discover_obsidian_vaults() {
        let obs_dir = vault.join(".obsidian");
        if !obs_dir.is_dir() {
            continue;
        }
        let snip_dir = obs_dir.join("snippets");
        if std::fs::create_dir_all(&snip_dir).is_err() {
            continue;
        }
        if crate::win_utils::atomic_write_file(&snip_dir.join("aether-sync.css"), css.as_bytes())
            .is_ok()
        {
            let app_json = obs_dir.join("appearance.json");
            let existing = std::fs::read_to_string(&app_json).unwrap_or_default();
            if let Some(updated) =
                upsert_json_string_array_entry(&existing, "enabledCssSnippets", "aether-sync")
            {
                let _ = crate::win_utils::atomic_write_file(&app_json, updated.as_bytes());
            }
            count += 1;
        }
    }
    count
}

pub fn sync_discord(p: &SyncPalette, out_dir: &Path) -> usize {
    let css = generate_discord_css(p);
    let _ = std::fs::create_dir_all(out_dir);
    let _ = std::fs::write(out_dir.join("aether-sync.theme.css"), &css);

    let Ok(appdata) = std::env::var("APPDATA") else {
        return 0;
    };
    let base = PathBuf::from(appdata);

    // (Mod root directory, optional JSON settings path with `enabledThemes` array)
    let mods: [(&str, Option<&str>); 5] = [
        ("Vencord", Some("Vencord\\settings\\settings.json")),
        ("Vesktop", Some("Vesktop\\settings\\settings.json")),
        ("Equicord", Some("Equicord\\settings\\settings.json")),
        ("BetterDiscord", None),
        ("ArmCord", None),
    ];

    let mut count = 0usize;
    for (dir_name, settings_rel) in mods {
        let root = base.join(dir_name);
        if !root.is_dir() {
            continue;
        }
        let themes_dir = root.join("themes");
        if std::fs::create_dir_all(&themes_dir).is_err() {
            continue;
        }
        if crate::win_utils::atomic_write_file(
            &themes_dir.join("aether-sync.theme.css"),
            css.as_bytes(),
        )
        .is_ok()
        {
            if let Some(rel) = settings_rel {
                let sp = base.join(rel);
                if sp.is_file() {
                    if let Ok(raw) = std::fs::read_to_string(&sp) {
                        if let Some(updated) = upsert_json_string_array_entry(
                            &raw,
                            "enabledThemes",
                            "aether-sync.theme.css",
                        ) {
                            let _ = crate::win_utils::atomic_write_file(&sp, updated.as_bytes());
                        }
                    }
                }
            }
            count += 1;
        }
    }
    count
}

fn discover_gecko_profiles() -> Vec<PathBuf> {
    let mut profiles: Vec<PathBuf> = Vec::new();
    let Ok(appdata) = std::env::var("APPDATA") else {
        return profiles;
    };
    let base = PathBuf::from(appdata);
    for rel in ["zen\\Profiles", "Mozilla\\Firefox\\Profiles", "Floorp\\Profiles"] {
        let root = base.join(rel);
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() && (p.join("prefs.js").is_file() || p.join("times.json").is_file()) {
                profiles.push(p);
            }
        }
    }
    profiles
}

pub fn sync_firefox_zen(p: &SyncPalette, out_dir: &Path) -> usize {
    let css = generate_firefox_zen_css(p);
    let _ = std::fs::create_dir_all(out_dir);
    let _ = std::fs::write(out_dir.join("firefox-zen-userChrome.css"), &css);

    let mut count = 0usize;
    for prof in discover_gecko_profiles() {
        let chrome_dir = prof.join("chrome");
        if std::fs::create_dir_all(&chrome_dir).is_err() {
            continue;
        }
        if std::fs::write(chrome_dir.join("aether-sync.css"), &css).is_err() {
            continue;
        }
        let uc_path = chrome_dir.join("userChrome.css");
        let existing_uc = std::fs::read_to_string(&uc_path).unwrap_or_default();
        let next_uc = upsert_user_chrome_import(&existing_uc);
        if next_uc != existing_uc {
            let _ = std::fs::write(&uc_path, next_uc);
        }

        let ujs_path = prof.join("user.js");
        let existing_ujs = std::fs::read_to_string(&ujs_path).unwrap_or_default();
        let next_ujs = upsert_user_js_stylesheets_pref(&existing_ujs);
        if next_ujs != existing_ujs {
            let _ = std::fs::write(&ujs_path, next_ujs);
        }
        count += 1;
    }
    count
}

/// Runs all selected Aether Sync 2.0 targets for the given `SuiteTheme`.
pub fn apply_theme_ecosystem_sync(
    theme: &SuiteTheme,
    targets: EcosystemSyncTargets,
) -> SyncSummary {
    let pal = SyncPalette::from_theme(theme);
    let out_dir = themes_output_dir();
    let mut sum = SyncSummary::default();

    if targets.windows_accent {
        sync_windows_dwm(&pal);
        sum.windows_dwm = true;
    }
    if targets.terminal {
        sum.terminal_files = sync_windows_terminal(&pal);
    }
    if targets.vscode {
        sum.vscode_synced = sync_vscode_accent(&pal);
    }
    if targets.obsidian {
        sum.obsidian_vaults = sync_obsidian(&pal, &out_dir);
    }
    if targets.discord {
        sum.discord_mods = sync_discord(&pal, &out_dir);
    }
    if targets.firefox_zen {
        sum.firefox_zen_profiles = sync_firefox_zen(&pal, &out_dir);
    }

    sum
}

struct PendingEcosystemSync {
    theme: SuiteTheme,
    targets: EcosystemSyncTargets,
    due_at: Instant,
}

struct EcosystemSyncQueue {
    state: Mutex<Option<PendingEcosystemSync>>,
    cv: Condvar,
}

/// Debounce window for rapid theme clicking so DWM / Explorer / VS Code / Discord
/// are only notified ONCE after the user finishes picking a theme.
const ECOSYSTEM_SYNC_DEBOUNCE: Duration = Duration::from_millis(450);

fn ecosystem_sync_queue() -> &'static Arc<EcosystemSyncQueue> {
    static QUEUE: OnceLock<Arc<EcosystemSyncQueue>> = OnceLock::new();
    QUEUE.get_or_init(|| {
        let q = Arc::new(EcosystemSyncQueue {
            state: Mutex::new(None),
            cv: Condvar::new(),
        });
        let q_ref = Arc::clone(&q);
        let _ = std::thread::Builder::new()
            .name("aether-theme-sync".to_string())
            .spawn(move || {
                let mut last_applied: Option<(SuiteTheme, EcosystemSyncTargets)> = None;
                let mut guard = q_ref.state.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    let Some(pending) = guard.as_ref() else {
                        guard = q_ref.cv.wait(guard).unwrap_or_else(|e| e.into_inner());
                        continue;
                    };
                    let now = Instant::now();
                    if now < pending.due_at {
                        let wait_for = pending.due_at.saturating_duration_since(now);
                        let (g, _) = q_ref
                            .cv
                            .wait_timeout(guard, wait_for)
                            .unwrap_or_else(|e| e.into_inner());
                        guard = g;
                        continue;
                    }
                    let Some(job) = guard.take() else {
                        continue;
                    };
                    drop(guard);

                    let key = (job.theme.clone(), job.targets);
                    if last_applied.as_ref() != Some(&key) {
                        let _ = apply_theme_ecosystem_sync(&job.theme, job.targets);
                        last_applied = Some(key);
                    }

                    guard = q_ref.state.lock().unwrap_or_else(|e| e.into_inner());
                }
            });
        q
    })
}

/// Schedules a coalesced, debounced background sync for enabled ecosystem targets without blocking UI.
/// Rapidly switching themes resets the 450ms timer and runs DWM/file sync only once for the final theme.
pub fn spawn_theme_ecosystem_sync(theme: SuiteTheme, targets: EcosystemSyncTargets) {
    if !targets.any() {
        return;
    }
    let q = ecosystem_sync_queue();
    let mut guard = q.state.lock().unwrap_or_else(|e| e.into_inner());
    *guard = Some(PendingEcosystemSync {
        theme,
        targets,
        due_at: Instant::now() + ECOSYSTEM_SYNC_DEBOUNCE,
    });
    q.cv.notify_one();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::build_suite_themes;

    #[test]
    fn palette_and_generators_produce_valid_outputs() {
        let themes = build_suite_themes();
        let pal = SyncPalette::from_theme(&themes[4]); // Catppuccin Mocha

        let obs = generate_obsidian_css(&pal);
        assert!(obs.contains("--accent-h:"));
        assert!(obs.contains("--background-primary: #"));
        assert!(obs.contains("--interactive-accent: #"));

        let disc = generate_discord_css(&pal);
        assert!(disc.contains("@name Aether Sync"));
        assert!(disc.contains("--bg-base-primary: #"));
        assert!(disc.contains("--brand-500: #"));

        let fx = generate_firefox_zen_css(&pal);
        assert!(fx.contains("--zen-primary-color: #"));
        assert!(fx.contains("--toolbar-bgcolor: #"));
    }

    #[test]
    fn user_chrome_and_user_js_upserts_are_idempotent() {
        let empty = upsert_user_chrome_import("");
        assert_eq!(empty, "@import \"aether-sync.css\";\n");
        assert_eq!(upsert_user_chrome_import(&empty), empty);

        let with_charset = "@charset \"UTF-8\";\n#nav-bar { color: red; }\n";
        let updated = upsert_user_chrome_import(with_charset);
        assert!(updated.starts_with("@charset \"UTF-8\";\n@import \"aether-sync.css\";\n"));
        assert!(updated.contains("#nav-bar { color: red; }"));

        let ujs = upsert_user_js_stylesheets_pref("user_pref(\"foo\", 1);");
        assert!(ujs.contains("toolkit.legacyUserProfileCustomizations.stylesheets"));
        assert_eq!(upsert_user_js_stylesheets_pref(&ujs), ujs);
    }

    #[test]
    fn json_array_upsert_preserves_existing_keys_and_deduplicates() {
        let raw = r#"{"baseTheme":"obsidian","enabledCssSnippets":["custom-font"]}"#;
        let out = upsert_json_string_array_entry(raw, "enabledCssSnippets", "aether-sync").unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["baseTheme"], "obsidian");
        let arr = v["enabledCssSnippets"].as_array().unwrap();
        assert_eq!(arr.len(), 2);
        assert_eq!(arr[0], "custom-font");
        assert_eq!(arr[1], "aether-sync");

        // Second pass does not duplicate
        let out2 =
            upsert_json_string_array_entry(&out, "enabledCssSnippets", "aether-sync").unwrap();
        let v2: Value = serde_json::from_str(&out2).unwrap();
        assert_eq!(v2["enabledCssSnippets"].as_array().unwrap().len(), 2);
    }
}
