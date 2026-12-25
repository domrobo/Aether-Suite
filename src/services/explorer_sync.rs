//! Windows Explorer Desktop COM Synchronization Service (`IShellWindows` / `IFolderView`).
//! Extracted from `modules/desktop2.rs` (SRP) to isolate Shell COM interop and icon extraction.

use std::collections::HashMap;
use std::ffi::c_void;
use std::path::Path;
use std::ptr::null_mut;

use windows::core::{Interface, PCWSTR, PWSTR, VARIANT};
use windows::Win32::Foundation::POINT;
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, IServiceProvider, CLSCTX_ALL,
};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    IFolderView, IShellBrowser, IShellWindows, SHGetFileInfoW, SHGetImageList, SHGetNameFromIDList,
    SHParseDisplayName, SID_STopLevelBrowser, ShellWindows, SHFILEINFOW, SHGFI_PIDL,
    SHGFI_SYSICONINDEX, SHIL_EXTRALARGE, SIGDN, SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY,
    SVGIO_ALLVIEW, SVSI_POSITIONITEM, SWC_DESKTOP, SWFO_NEEDDISPATCH,
};

use crate::gdip::Bitmap;
use crate::md5::compute_icon_hash;
use crate::win_utils::to_wide;

pub struct ExplorerItemRecord {
    pub key: String,
    pub display_name: String,
    pub parsing_path: String,
    pub phys_x: i32,
    pub phys_y: i32,
    pub icon_png_name: String,
    pub icon_bitmap: Option<Bitmap>,
}

pub struct ExplorerSnapshot {
    pub items: Vec<ExplorerItemRecord>,
    pub step_x: i32,
    pub step_y: i32,
    pub min_x: i32,
    pub min_y: i32,
}

pub fn with_desktop_folder_view<F: FnOnce(&IFolderView)>(action: F) {
    unsafe {
        let Ok(sw): Result<IShellWindows, _> = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)
        else {
            return;
        };
        let loc = VARIANT::from(0i32);
        let root = VARIANT::default();
        let mut hwnd_out: i32 = 0;
        let Ok(disp) = sw.FindWindowSW(
            &loc,
            &root,
            SWC_DESKTOP,
            &mut hwnd_out,
            SWFO_NEEDDISPATCH,
        ) else {
            return;
        };
        let Ok(sp): Result<IServiceProvider, _> = disp.cast() else {
            return;
        };
        let Ok(sb): Result<IShellBrowser, _> = sp.QueryService(&SID_STopLevelBrowser) else {
            return;
        };
        let Ok(sv) = sb.QueryActiveShellView() else {
            return;
        };
        if let Ok(fv) = sv.cast::<IFolderView>() {
            action(&fv);
        }
    }
}

/// Reads a shell display/parsing name from a raw `ITEMIDLIST` pointer.
///
/// # Safety
/// `pidl` must be a valid non-null Shell `ITEMIDLIST` pointer allocated by the Shell allocator.
pub(crate) unsafe fn sh_get_name(pidl: *const ITEMIDLIST, sigdn: SIGDN) -> String {
    unsafe {
        let Ok(pwstr): Result<PWSTR, _> = SHGetNameFromIDList(pidl, sigdn) else {
            return String::new();
        };
        if pwstr.is_null() {
            return String::new();
        }
        let mut len = 0usize;
        while *pwstr.0.add(len) != 0 {
            len += 1;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(pwstr.0, len));
        CoTaskMemFree(Some(pwstr.0 as *const c_void));
        s
    }
}

pub fn extract_from_image_list(icon_index: i32) -> Option<Bitmap> {
    unsafe {
        let img_list: IImageList = SHGetImageList(SHIL_EXTRALARGE as i32).ok()?;
        let hicon = img_list.GetIcon(icon_index, ILD_TRANSPARENT.0).ok()?;
        if hicon.is_invalid() {
            return None;
        }
        let bmp = Bitmap::from_hicon(hicon);
        crate::gdip::destroy_hicon(hicon);
        bmp
    }
}

/// Extracts an icon bitmap for a Shell `ITEMIDLIST` (with `.url` `IconFile=` shortcut support).
///
/// # Safety
/// `pidl` must be a valid non-null Shell `ITEMIDLIST` pointer allocated by the Shell allocator.
pub(crate) unsafe fn extract_icon_bitmap_once(
    pidl: *const ITEMIDLIST,
    parse_path: &str,
) -> Option<Bitmap> {
    unsafe {
        if !parse_path.is_empty()
            && parse_path.to_lowercase().ends_with(".url")
            && Path::new(parse_path).exists()
        {
            if let Ok(text) = std::fs::read_to_string(parse_path) {
                for line in text.lines() {
                    if line.len() > 9 && line[..9].eq_ignore_ascii_case("IconFile=") {
                        let icon_file = line[9..].trim();
                        if Path::new(icon_file).exists() {
                            let mut info = SHFILEINFOW::default();
                            let w = to_wide(icon_file);
                            if SHGetFileInfoW(
                                PCWSTR(w.as_ptr()),
                                Default::default(),
                                Some(&mut info),
                                std::mem::size_of::<SHFILEINFOW>() as u32,
                                SHGFI_SYSICONINDEX,
                            ) != 0
                            {
                                if let Some(bmp) = extract_from_image_list(info.iIcon) {
                                    return Some(bmp);
                                }
                            }
                        }
                    }
                }
            }
        }

        let mut shfi = SHFILEINFOW::default();
        if SHGetFileInfoW(
            PCWSTR(pidl as *const u16),
            Default::default(),
            Some(&mut shfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_PIDL | SHGFI_SYSICONINDEX,
        ) != 0
        {
            if let Some(bmp) = extract_from_image_list(shfi.iIcon) {
                return Some(bmp);
            }
        }
    }
    None
}

/// Reads all desktop items, positions, spacing, and icons (reusing in-memory or PNG disk cache).
pub fn read_desktop_snapshot(
    icon_cache_dir: &Path,
    prev_icons: &mut HashMap<String, Bitmap>,
    default_step_x: i32,
    default_step_y: i32,
) -> ExplorerSnapshot {
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut new_items: Vec<ExplorerItemRecord> = Vec::new();
    let mut step_x = default_step_x;
    let mut step_y = default_step_y;

    with_desktop_folder_view(|fv| unsafe {
        let mut sp = POINT::default();
        if fv.GetSpacing(&mut sp).is_ok()
            && sp.x >= 48
            && sp.y >= 48
            && sp.x <= 240
            && sp.y <= 240
        {
            step_x = sp.x;
            step_y = sp.y;
        }
        let Ok(count) = fv.ItemCount(SVGIO_ALLVIEW) else {
            return;
        };
        if count <= 0 {
            return;
        }

        for i in 0..count {
            let Ok(pidl) = fv.Item(i) else {
                continue;
            };
            if pidl.is_null() {
                continue;
            }
            let pt = fv.GetItemPosition(pidl).unwrap_or_default();
            if pt.x >= 0 && pt.x < min_x {
                min_x = pt.x;
            }
            if pt.y >= 0 && pt.y < min_y {
                min_y = pt.y;
            }

            let mut disp_name = sh_get_name(pidl, SIGDN_NORMALDISPLAY);
            let parse_path = sh_get_name(pidl, SIGDN_DESKTOPABSOLUTEPARSING);
            if disp_name.is_empty() {
                disp_name = Path::new(&parse_path)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
            }

            let key = if !parse_path.is_empty() {
                parse_path.clone()
            } else {
                format!("virtual:{}", disp_name)
            };
            let key_lower = key.to_lowercase();
            let png_name = compute_icon_hash(&key);
            let png_path = icon_cache_dir.join(&png_name);

            let mut icon_bmp = prev_icons.remove(&key_lower);
            if icon_bmp.is_none() && png_path.exists() {
                icon_bmp = Bitmap::from_file(&png_path);
            }
            if icon_bmp.is_none() {
                icon_bmp = extract_icon_bitmap_once(pidl, &parse_path);
                if let Some(ref b) = icon_bmp {
                    let _ = b.save_png(&png_path);
                }
            }

            new_items.push(ExplorerItemRecord {
                key,
                display_name: disp_name,
                parsing_path: parse_path,
                phys_x: pt.x,
                phys_y: pt.y,
                icon_png_name: png_name,
                icon_bitmap: icon_bmp,
            });

            CoTaskMemFree(Some(pidl as *const c_void));
        }
    });

    if !new_items.is_empty() {
        prune_orphaned_icon_cache(icon_cache_dir, &new_items);
    }

    ExplorerSnapshot {
        items: new_items,
        step_x,
        step_y,
        min_x,
        min_y,
    }
}

/// Deletes cached `.png` icon files in `icon_cache_dir` that are no longer referenced by any
/// desktop item and haven't been modified in over 7 days.
fn prune_orphaned_icon_cache(icon_cache_dir: &Path, active_items: &[ExplorerItemRecord]) {
    let Ok(rd) = std::fs::read_dir(icon_cache_dir) else {
        return;
    };
    let active: std::collections::HashSet<&str> = active_items
        .iter()
        .map(|it| it.icon_png_name.as_str())
        .collect();
    let max_age = std::time::Duration::from_secs(7 * 24 * 3600);
    let now = std::time::SystemTime::now();
    for ent in rd.flatten() {
        let p = ent.path();
        let Some(fname) = p.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !fname.to_ascii_lowercase().ends_with(".png") || active.contains(fname) {
            continue;
        }
        let is_stale = ent
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|mt| now.duration_since(mt).ok())
            .is_some_and(|age| age >= max_age);
        if is_stale {
            let _ = std::fs::remove_file(&p);
        }
    }
}

/// Queries Windows Explorer's actual desktop icon grid spacing `(step_x, step_y)`.
pub fn query_desktop_spacing() -> Option<(i32, i32)> {
    let mut out: Option<(i32, i32)> = None;
    with_desktop_folder_view(|fv| unsafe {
        let mut sp = POINT::default();
        if fv.GetSpacing(&mut sp).is_ok()
            && sp.x >= 48
            && sp.y >= 48
            && sp.x <= 240
            && sp.y <= 240
        {
            out = Some((sp.x, sp.y));
        }
    });
    out
}

/// Queries the current number of items in the Windows Explorer desktop view.
pub fn query_desktop_item_count() -> Option<usize> {
    let mut explorer_count: i32 = -1;
    with_desktop_folder_view(|fv| unsafe {
        if let Ok(c) = fv.ItemCount(SVGIO_ALLVIEW) {
            explorer_count = c;
        }
    });
    if explorer_count >= 0 {
        Some(explorer_count as usize)
    } else {
        None
    }
}

/// Writes a batch of `(parsing_path, phys_x, phys_y)` icon coordinates back to Explorer.
pub fn commit_desktop_item_positions(batch: &[(String, i32, i32)]) {
    if batch.is_empty() {
        return;
    }
    with_desktop_folder_view(|fv| unsafe {
        let mut pidls: Vec<*const ITEMIDLIST> = Vec::new();
        let mut pts: Vec<POINT> = Vec::new();
        for (path, px, py) in batch {
            if path.is_empty() {
                continue;
            }
            let pw = to_wide(path);
            let mut pidl: *mut ITEMIDLIST = null_mut();
            if SHParseDisplayName(PCWSTR(pw.as_ptr()), None, &mut pidl, 0, None).is_ok()
                && !pidl.is_null()
            {
                pidls.push(pidl as *const ITEMIDLIST);
                pts.push(POINT { x: *px, y: *py });
            }
        }
        if !pidls.is_empty() {
            let _ = fv.SelectAndPositionItems(
                pidls.len() as u32,
                pidls.as_ptr(),
                Some(pts.as_ptr()),
                SVSI_POSITIONITEM.0 as u32,
            );
        }
        for p in pidls {
            CoTaskMemFree(Some(p as *const c_void));
        }
    });
}
