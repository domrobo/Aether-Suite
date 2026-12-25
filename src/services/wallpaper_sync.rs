//! Wallpaper Engine Auto-Sync, `scene.pkg` extraction, Lock Screen & Adaptive Theme Service.
//! Extracted from `modules/dashboard.rs` (SRP).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use windows::core::HSTRING;
use windows::Foundation::{AsyncActionCompletedHandler, AsyncStatus, IAsyncAction};
use windows::Storage::StorageFile;
use windows::System::UserProfile::LockScreen;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::gdip::{Bitmap, Graphics, RectI, SMOOTHING_HIGH_QUALITY};
use crate::services::theme_sync::{apply_theme_ecosystem_sync, EcosystemSyncTargets};
use crate::smtc::wait_winrt_op;
use crate::theme::{
    broadcast_theme_sync, crystal_glass_adaptive_theme, save_adaptive_theme,
    try_build_adaptive_theme_from_bitmap, try_build_adaptive_theme_from_samples, SuiteTheme,
};
use crate::win_utils::{my_pictures_dir, reg_read_hkcu_string, unix_millis_stamp};

pub fn find_wallpaper_engine_dir() -> Option<PathBuf> {
    if let Some(inst) = reg_read_hkcu_string("Software\\WallpaperEngine", "installDirectory") {
        let p = PathBuf::from(&inst);
        if p.is_dir() {
            return Some(p);
        }
        // installDirectory sometimes points to wallpaper32.exe/wallpaper64.exe
        if let Some(parent) = p.parent() {
            if parent.join("config.json").exists() {
                return Some(parent.to_path_buf());
            }
        }
    }
    if let Some(sp) = reg_read_hkcu_string("Software\\Valve\\Steam", "SteamPath") {
        let cand = PathBuf::from(sp.replace('/', "\\"))
            .join("steamapps")
            .join("common")
            .join("wallpaper_engine");
        if cand.is_dir() {
            return Some(cand);
        }
    }
    let def = PathBuf::from(r"C:\Program Files (x86)\Steam\steamapps\common\wallpaper_engine");
    if def.is_dir() {
        Some(def)
    } else {
        None
    }
}

fn find_ascii_ci(haystack: &str, needle: &str, from: usize) -> Option<usize> {
    if from >= haystack.len() {
        return None;
    }
    let sub = &haystack[from..];
    let n_lower = needle.to_ascii_lowercase();
    sub.to_ascii_lowercase()
        .find(&n_lower)
        .map(|off| from + off)
}

pub fn read_active_wallpaper_file_from_config(cfg_path: &Path, monitor_idx: usize) -> Option<String> {
    let raw = std::fs::read_to_string(cfg_path).ok()?;
    parse_active_wallpaper_from_json(&raw, monitor_idx)
}

pub fn parse_active_wallpaper_from_json(raw: &str, monitor_idx: usize) -> Option<String> {
    let sw_idx = find_ascii_ci(raw, "\"selectedwallpapers\"", 0).unwrap_or(0);
    let mon_key = format!("\"Monitor{}\"", monitor_idx);
    let mon_idx = find_ascii_ci(raw, &mon_key, sw_idx)
        .or_else(|| find_ascii_ci(raw, "\"Monitor0\"", sw_idx))?;
    let f_idx = find_ascii_ci(raw, "\"file\"", mon_idx)?;
    let after_file = &raw[f_idx + 6..];
    let colon = after_file.find(':')?;
    let after_colon = &after_file[colon + 1..];
    let s1 = after_colon.find('"')?;
    let rest = &after_colon[s1 + 1..];

    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(ch) = chars.next() {
        if ch == '"' {
            break;
        }
        if ch == '\\' {
            if let Some(esc) = chars.next() {
                match esc {
                    '\\' | '/' => out.push('\\'),
                    '"' => out.push('"'),
                    other => out.push(other),
                }
            }
        } else if ch == '/' {
            out.push('\\');
        } else {
            out.push(ch);
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

pub fn extract_largest_image_from_pkg(pkg_path: &Path) -> Option<Bitmap> {
    let meta = std::fs::metadata(pkg_path).ok()?;
    let file_len = meta.len();
    if file_len <= 64 || file_len > 180 * 1024 * 1024 {
        return None;
    }
    let b = std::fs::read(pkg_path).ok()?;
    if b.len() < 32 {
        return None;
    }

    let mut best_offset: Option<usize> = None;
    let mut best_len: usize = 0;
    let mut best_pixels: i64 = 0;

    let mut i = 0usize;
    while i + 24 < b.len() {
        // PNG signature: 89 50 4E 47 0D 0A
        if b[i] == 0x89
            && b[i + 1] == 0x50
            && b[i + 2] == 0x4E
            && b[i + 3] == 0x47
            && b[i + 4] == 0x0D
            && b[i + 5] == 0x0A
        {
            let decl_len = if i >= 4 {
                i32::from_le_bytes([b[i - 4], b[i - 3], b[i - 2], b[i - 1]]) as isize
            } else {
                0
            };
            let mut len = 0usize;
            if decl_len > 64
                && i + (decl_len as usize) <= b.len()
                && b[i + (decl_len as usize) - 8] == 0x49
                && b[i + (decl_len as usize) - 7] == 0x45
            {
                len = decl_len as usize;
            } else {
                let mut j = i + 32;
                while j + 8 < b.len() {
                    if b[j] == 0x49
                        && b[j + 1] == 0x45
                        && b[j + 2] == 0x4E
                        && b[j + 3] == 0x44
                        && b[j + 4] == 0xAE
                    {
                        len = (j + 8) - i;
                        break;
                    }
                    j += 1;
                }
            }
            if len > 4096 && i + len <= b.len() {
                let w = u32::from_be_bytes([b[i + 16], b[i + 17], b[i + 18], b[i + 19]]) as i64;
                let h = u32::from_be_bytes([b[i + 20], b[i + 21], b[i + 22], b[i + 23]]) as i64;
                let px = w.saturating_mul(h);
                if w >= 400 && h >= 400 && px > best_pixels {
                    best_pixels = px;
                    best_offset = Some(i);
                    best_len = len;
                }
                i += len;
                continue;
            }
        } else if b[i] == 0xFF
            && b[i + 1] == 0xD8
            && b[i + 2] == 0xFF
            && (b[i + 3] == 0xE0 || b[i + 3] == 0xE1 || b[i + 3] == 0xDB)
        {
            let decl_len = if i >= 4 {
                i32::from_le_bytes([b[i - 4], b[i - 3], b[i - 2], b[i - 1]]) as isize
            } else {
                0
            };
            if decl_len > 4096 && i + (decl_len as usize) <= b.len() {
                let dlen = decl_len as usize;
                if let Some(probe) = Bitmap::from_bytes(&b[i..i + dlen]) {
                    let px = (probe.width() as i64) * (probe.height() as i64);
                    if probe.width() >= 400 && probe.height() >= 400 && px > best_pixels {
                        best_pixels = px;
                        best_offset = Some(i);
                        best_len = dlen;
                    }
                    i += dlen;
                    continue;
                }
            }
        }
        i += 1;
    }

    let off = best_offset?;
    Bitmap::from_bytes(&b[off..off + best_len])
}

pub fn read_project_preview_file(dir: &Path) -> Option<PathBuf> {
    let proj = dir.join("project.json");
    if let Ok(raw) = std::fs::read_to_string(&proj) {
        if let Some(p_idx) = find_ascii_ci(&raw, "\"preview\"", 0) {
            let after = &raw[p_idx + 9..];
            if let Some(colon) = after.find(':') {
                let after_colon = &after[colon + 1..];
                if let Some(q1) = after_colon.find('"') {
                    let rest = &after_colon[q1 + 1..];
                    if let Some(q2) = rest.find('"') {
                        let rel = rest[..q2].trim().replace('/', "\\");
                        if !rel.is_empty() {
                            let cand = dir.join(rel);
                            if cand.is_file() {
                                return Some(cand);
                            }
                        }
                    }
                }
            }
        }
    }
    for name in ["preview.jpg", "preview.png", "preview.jpeg", "preview.gif"] {
        let cand = dir.join(name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

/// Parses Wallpaper Engine's `project.json -> schemecolor.value` (`"r g b"` normalized floats).
pub fn parse_project_scheme_color(raw: &str) -> Option<(u8, u8, u8)> {
    let sc_idx = find_ascii_ci(raw, "\"schemecolor\"", 0)?;
    let val_idx = find_ascii_ci(raw, "\"value\"", sc_idx)?;
    let after = &raw[val_idx + 7..];
    let colon = after.find(':')?;
    let after_colon = &after[colon + 1..];
    let q1 = after_colon.find('"')?;
    let rest = &after_colon[q1 + 1..];
    let q2 = rest.find('"')?;
    let mut parts = rest[..q2].split_whitespace();
    let r: f64 = parts.next()?.parse().ok()?;
    let g: f64 = parts.next()?.parse().ok()?;
    let b: f64 = parts.next()?.parse().ok()?;
    let to_u8 = |v: f64| -> u8 { (v.clamp(0.0, 1.0) * 255.0).round() as u8 };
    Some((to_u8(r), to_u8(g), to_u8(b)))
}

pub fn read_project_scheme_color(active_file: &str) -> Option<(u8, u8, u8)> {
    let dir = Path::new(active_file).parent()?;
    let raw = std::fs::read_to_string(dir.join("project.json")).ok()?;
    parse_project_scheme_color(&raw)
}

/// Loads the final composited preview image for adaptive theme color extraction.
pub fn load_wallpaper_preview_bitmap(active_file: &str) -> Option<Bitmap> {
    let active_path = Path::new(active_file);
    let lower = active_file.to_lowercase();
    if active_path.is_file()
        && (lower.ends_with(".jpg") || lower.ends_with(".jpeg") || lower.ends_with(".png"))
    {
        if let Some(bmp) = Bitmap::from_file(active_path) {
            return Some(bmp);
        }
    }
    if let Some(d) = active_path.parent() {
        if d.is_dir() {
            if let Some(prev) = read_project_preview_file(d) {
                if let Some(bmp) = Bitmap::from_file(&prev) {
                    return Some(bmp);
                }
            }
        }
    }
    None
}

pub fn load_best_wallpaper_bitmap(active_file: &str) -> Option<Bitmap> {
    let active_path = Path::new(active_file);
    let dir = active_path.parent();
    let lower = active_file.to_lowercase();

    let pkg_path = if lower.ends_with(".pkg") {
        Some(active_path.to_path_buf())
    } else {
        dir.map(|d| d.join("scene.pkg"))
    };

    if let Some(ref pkg) = pkg_path {
        if pkg.is_file() {
            if let Some(bmp) = extract_largest_image_from_pkg(pkg) {
                return Some(bmp);
            }
        }
    }

    if active_path.is_file()
        && (lower.ends_with(".jpg") || lower.ends_with(".jpeg") || lower.ends_with(".png"))
    {
        if let Some(bmp) = Bitmap::from_file(active_path) {
            return Some(bmp);
        }
    }

    if let Some(d) = dir {
        if d.is_dir() {
            let mut best_img: Option<PathBuf> = None;
            let mut best_len: u64 = 0;
            if let Ok(entries) = std::fs::read_dir(d) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if !p.is_file() {
                        continue;
                    }
                    let ext = p
                        .extension()
                        .map(|e| e.to_string_lossy().to_lowercase())
                        .unwrap_or_default();
                    if matches!(ext.as_str(), "jpg" | "jpeg" | "png") {
                        let len = entry.metadata().map(|m| m.len()).unwrap_or(0);
                        if len > best_len {
                            best_len = len;
                            best_img = Some(p);
                        }
                    }
                }
            }
            if best_img.is_none() {
                let gif = d.join("preview.gif");
                if gif.is_file() {
                    best_img = Some(gif);
                }
            }
            if let Some(img) = best_img {
                return Bitmap::from_file(&img);
            }
        }
    }
    None
}

fn wait_winrt_action(act: IAsyncAction, timeout_ms: u64) {
    match act.Status().ok() {
        Some(AsyncStatus::Completed | AsyncStatus::Canceled | AsyncStatus::Error) => return,
        _ => {}
    }
    let pair = Arc::new((Mutex::new(false), Condvar::new()));
    let pair2 = Arc::clone(&pair);
    let _ = act.SetCompleted(&AsyncActionCompletedHandler::new(move |_, _| {
        if let Ok(mut d) = pair2.0.lock() {
            *d = true;
            pair2.1.notify_all();
        }
        Ok(())
    }));
    match act.Status().ok() {
        Some(AsyncStatus::Completed | AsyncStatus::Canceled | AsyncStatus::Error) => return,
        _ => {}
    }
    if let Ok(guard) = pair.0.lock() {
        let _ = pair
            .1
            .wait_timeout_while(guard, Duration::from_millis(timeout_ms), |d| !*d);
    }
    if act.Status().ok() == Some(AsyncStatus::Started) {
        let _ = act.Cancel();
    }
}

pub fn save_and_apply_lock_screen_bitmap(bmp: &Bitmap) {
    let Some(pics) = my_pictures_dir() else {
        return;
    };
    let ls_dir = pics.join("AetherLockScreen");
    let _ = std::fs::create_dir_all(&ls_dir);
    let out_path = ls_dir.join(format!("lockscreen_{}.jpg", unix_millis_stamp()));

    let target_idx = crate::suite_ipc::SuiteConfig::load().target_monitor;
    let mon = crate::win_utils::resolve_target_monitor(target_idx).bounds;
    let target_w = mon.width.max(1920);
    let target_h = mon.height.max(1080);

    let Some(wide) = Bitmap::new_rgb24(target_w, target_h) else {
        return;
    };
    if let Some(g) = Graphics::from_bitmap(&wide) {
        g.clear_transparent_and_setup();
        g.set_smoothing(SMOOTHING_HIGH_QUALITY);
        let sc = (target_w as f64 / bmp.width().max(1) as f64)
            .max(target_h as f64 / bmp.height().max(1) as f64);
        let dw = (bmp.width() as f64 * sc).round() as i32;
        let dh = (bmp.height() as f64 * sc).round() as i32;
        let dx = (target_w - dw) / 2;
        let dy = (target_h - dh) / 2;
        g.draw_image_rect(bmp, RectI::new(dx, dy, dw, dh));
    }
    if !wide.save_jpeg(&out_path) {
        return;
    }

    if let Ok(entries) = std::fs::read_dir(&ls_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p != out_path {
                if let Some(name) = p.file_name().map(|n| n.to_string_lossy()) {
                    if name.starts_with("lockscreen_") && name.ends_with(".jpg") {
                        let _ = std::fs::remove_file(&p);
                    }
                }
            }
        }
    }

    let path_str = out_path.to_string_lossy().into_owned();
    if let Ok(op) = StorageFile::GetFileFromPathAsync(&HSTRING::from(path_str)) {
        if let Some(sf) = wait_winrt_op(op, 5000) {
            if let Ok(act) = LockScreen::SetImageFileAsync(&sf) {
                wait_winrt_action(act, 6000);
            }
        }
    }
}

/// Stateful service coordinating background Wallpaper Engine synchronization without
/// coupling `dashboard` UI code directly to `scene.pkg`, LockScreen WinRT, or registry lookups.
pub struct WallpaperSyncService {
    cfg_path: Option<PathBuf>,
    busy: Arc<Mutex<bool>>,
    last_synced_wallpaper: Arc<Mutex<String>>,
    latest_adaptive: Arc<Mutex<Option<SuiteTheme>>>,
}

impl WallpaperSyncService {
    pub fn new(we_dir: Option<PathBuf>) -> Self {
        let cfg_path = we_dir.map(|d| d.join("config.json"));
        Self {
            cfg_path,
            busy: Arc::new(Mutex::new(false)),
            last_synced_wallpaper: Arc::new(Mutex::new(String::new())),
            latest_adaptive: Arc::new(Mutex::new(None)),
        }
    }

    pub fn take_latest_adaptive(&self) -> Option<SuiteTheme> {
        self.latest_adaptive.lock().ok().and_then(|mut g| g.take())
    }

    pub fn spawn_sync(
        &self,
        notify_hwnd: HWND,
        notify_msg: u32,
        mon_idx: usize,
        targets: EcosystemSyncTargets,
        auto_theme_active: bool,
    ) {
        let Some(cfg_path) = self.cfg_path.clone() else {
            return;
        };
        if let Ok(mut busy) = self.busy.lock() {
            if *busy {
                return;
            }
            *busy = true;
        }
        let busy_flag = Arc::clone(&self.busy);
        let last_wp = Arc::clone(&self.last_synced_wallpaper);
        let adaptive_slot = Arc::clone(&self.latest_adaptive);
        let hwnd_val = notify_hwnd.0 as isize;

        std::thread::spawn(move || {
            let com_ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
            if let Some(active_file) = read_active_wallpaper_file_from_config(&cfg_path, mon_idx) {
                let changed = if let Ok(mut prev) = last_wp.lock() {
                    let diff = !prev.eq_ignore_ascii_case(&active_file);
                    *prev = active_file.clone();
                    diff
                } else {
                    false
                };

                let preview_bmp = load_wallpaper_preview_bitmap(&active_file);
                let mut best_bmp: Option<Bitmap> = None;

                let adaptive_opt = preview_bmp
                    .as_ref()
                    .and_then(try_build_adaptive_theme_from_bitmap)
                    .or_else(|| {
                        best_bmp = load_best_wallpaper_bitmap(&active_file);
                        best_bmp.as_ref().and_then(try_build_adaptive_theme_from_bitmap)
                    })
                    .or_else(|| {
                        let (r, g, b) = read_project_scheme_color(&active_file)?;
                        try_build_adaptive_theme_from_samples(&[(r, g, b); 32])
                    })
                    .or_else(|| {
                        if preview_bmp.is_some() || best_bmp.is_some() {
                            Some(crystal_glass_adaptive_theme())
                        } else {
                            None
                        }
                    });

                if let Some(adaptive) = adaptive_opt {
                    save_adaptive_theme(&adaptive);
                    let adaptive_for_eco = adaptive.clone();
                    if let Ok(mut slot) = adaptive_slot.lock() {
                        *slot = Some(adaptive);
                    }
                    let target = HWND(hwnd_val as *mut std::ffi::c_void);
                    unsafe {
                        let _ = PostMessageW(target, notify_msg, WPARAM(0), LPARAM(0));
                    }
                    broadcast_theme_sync();
                    if changed {
                        let lock_bmp = best_bmp
                            .or_else(|| load_best_wallpaper_bitmap(&active_file))
                            .or(preview_bmp);
                        if let Some(lb) = lock_bmp {
                            save_and_apply_lock_screen_bitmap(&lb);
                        }
                    }
                    if auto_theme_active && targets.any() {
                        let _ = apply_theme_ecosystem_sync(&adaptive_for_eco, targets);
                    }
                }
            }
            if let Ok(mut b) = busy_flag.lock() {
                *b = false;
            }
            if com_ok {
                unsafe {
                    CoUninitialize();
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_monitor_wallpaper_path_with_fallback_to_monitor0() {
        let json = r#"{
            "selectedwallpapers": {
                "Monitor0": { "file": "D:/Steam/workshop/123/project.json" },
                "Monitor1": { "file": "C:\\Wallpapers\\scene.pkg" }
            }
        }"#;
        assert_eq!(
            parse_active_wallpaper_from_json(json, 1).as_deref(),
            Some(r"C:\Wallpapers\scene.pkg")
        );
        assert_eq!(
            parse_active_wallpaper_from_json(json, 2).as_deref(),
            Some(r"D:\Steam\workshop\123\project.json")
        );
    }

    #[test]
    fn parses_project_json_scheme_color() {
        let proj = r#"{
            "general": {
                "properties": {
                    "schemecolor": {
                        "type": "color",
                        "value": "0.80784 0.58824 0.69804"
                    }
                }
            }
        }"#;
        assert_eq!(parse_project_scheme_color(proj), Some((206, 150, 178)));
    }
}
