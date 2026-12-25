//! Filesystem preview providers: Folder listing, Images, Shell Thumbnails, Binary Hex, and `.lnk` resolver.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{DeleteObject, HGDIOBJ};
use windows::Win32::System::Com::{
    CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, IShellLinkW, SHCreateItemFromParsingName, SHGetFileInfoW, ShellLink,
    SHFILEINFOW, SHGFI_SYSICONINDEX, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY, SIIGBF_THUMBNAILONLY,
};

use crate::gdip::Bitmap;
use crate::i18n::{tr, Lang};
use crate::services::preview::{
    file_subtitle, format_size, is_program_ext, FolderEntry, PreviewContent, PreviewProvider,
};
use crate::win_utils::{from_wide_nul, to_wide};

pub fn resolve_lnk_target(lnk_path: &Path) -> Option<PathBuf> {
    let w = to_wide(&lnk_path.to_string_lossy());
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let pf: IPersistFile = link.cast().ok()?;
        pf.Load(PCWSTR(w.as_ptr()), STGM_READ).ok()?;
        let mut buf = [0u16; 1024];
        if link.GetPath(&mut buf, null_mut(), 0).is_ok() {
            let s = from_wide_nul(&buf);
            if !s.is_empty() {
                let target = PathBuf::from(s);
                if target.exists() {
                    return Some(target);
                }
            }
        }
    }
    None
}

pub fn read_folder_entries(dir: &Path) -> (Vec<FolderEntry>, usize) {
    let mut entries = Vec::new();
    let mut total_count = 0usize;
    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.flatten() {
            total_count += 1;
            if entries.len() >= 400 {
                continue;
            }
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let meta = entry.metadata().ok();
            let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
            let size_bytes = if is_dir {
                0
            } else {
                meta.as_ref().map(|m| m.len()).unwrap_or(0)
            };
            let ext = if is_dir {
                String::new()
            } else {
                p.extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase()
            };
            let is_program = !is_dir && is_program_ext(&ext);
            entries.push(FolderEntry {
                name,
                path: p,
                is_dir,
                size_bytes,
                ext,
                is_program,
            });
        }
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    (entries, total_count)
}

pub fn extract_shell_thumbnail(path: &Path, size: i32) -> Option<Bitmap> {
    let w = to_wide(&path.to_string_lossy());
    unsafe {
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None).ok()?;
        let hbmp = factory
            .GetImage(
                SIZE { cx: size, cy: size },
                SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK,
            )
            .ok()?;
        let bmp = Bitmap::from_hbitmap(hbmp);
        let _ = DeleteObject(HGDIOBJ(hbmp.0));
        bmp
    }
}

/// Extracts a high-DPI transparent application or file icon for Fast Preview cards.
pub fn extract_shell_icon(path: &Path) -> Option<Bitmap> {
    let w = to_wide(&path.to_string_lossy());
    unsafe {
        let mut shfi = SHFILEINFOW::default();
        if SHGetFileInfoW(
            PCWSTR(w.as_ptr()),
            Default::default(),
            Some(&mut shfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX,
        ) != 0
        {
            if let Some(bmp) = crate::services::explorer_sync::extract_from_image_list(shfi.iIcon) {
                return Some(bmp);
            }
        }
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None).ok()?;
        let hbmp = factory
            .GetImage(
                SIZE { cx: 96, cy: 96 },
                SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK,
            )
            .ok()?;
        let bmp = Bitmap::from_hbitmap(hbmp);
        let _ = DeleteObject(HGDIOBJ(hbmp.0));
        bmp
    }
}

pub fn read_binary_hex_preview(path: &Path, lang: Lang) -> Option<Vec<String>> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut buf = [0u8; 2048];
    let n = file.read(&mut buf).ok()?;
    if n == 0 {
        return None;
    }
    let mut lines = Vec::new();
    lines.push(format!(
        "{} ({})",
        tr(lang, "Бінарний вміст (Hex / ASCII)", "Binary content (Hex / ASCII)"),
        format_size(file.metadata().map(|m| m.len()).unwrap_or(n as u64))
    ));
    lines.push(String::new());
    for (row, chunk) in buf[..n].chunks(16).enumerate() {
        let mut hex = String::with_capacity(48);
        let mut asc = String::with_capacity(16);
        for (i, &b) in chunk.iter().enumerate() {
            if i == 8 {
                hex.push(' ');
            }
            hex.push_str(&format!("{:02X} ", b));
            if (0x20..=0x7E).contains(&b) {
                asc.push(b as char);
            } else {
                asc.push('.');
            }
        }
        while hex.len() < 49 {
            hex.push(' ');
        }
        lines.push(format!("{:04X}  {} |{}|", row * 16, hex, asc));
    }
    Some(lines)
}

pub struct FolderPreviewProvider;

impl PreviewProvider for FolderPreviewProvider {
    fn id(&self) -> &'static str {
        "folder"
    }

    fn supports(&self, path: &Path, _ext: &str) -> bool {
        path.is_dir()
    }

    fn build(&self, path: &Path, lang: Lang) -> Option<(String, PreviewContent)> {
        let (entries, total_count) = read_folder_entries(path);
        let subtitle = format!(
            "{}: {}",
            tr(lang, "Папка • елементів", "Folder • items"),
            total_count
        );
        Some((
            subtitle,
            PreviewContent::FolderList {
                entries,
                total_count,
                is_archive: false,
            },
        ))
    }
}

pub struct ImagePreviewProvider;

impl PreviewProvider for ImagePreviewProvider {
    fn id(&self) -> &'static str {
        "image"
    }

    fn supports(&self, path: &Path, ext: &str) -> bool {
        !path.is_dir()
            && matches!(
                ext,
                "png" | "jpg" | "jpeg" | "bmp" | "gif" | "ico" | "tif" | "tiff"
            )
    }

    fn build(&self, path: &Path, _lang: Lang) -> Option<(String, PreviewContent)> {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let file_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        // Decode directly to <= 1024px preview canvas (saving 30–130 MB per 4K/8K photo),
        // falling back to Shell thumbnail for huge > 24 MiB images.
        let (bmp, dims) = if let Some((scaled, ow, oh)) = Bitmap::from_file_scaled(path, 1024) {
            (scaled, format!("{} × {} px", ow, oh))
        } else {
            let thumb = extract_shell_thumbnail(path, 1024)?;
            let d = format!("{} × {} px", thumb.width(), thumb.height());
            (thumb, d)
        };
        Some((
            file_subtitle(path, &ext, file_size),
            PreviewContent::Image { bmp, dims },
        ))
    }
}

pub struct ModernImagePreviewProvider;

impl PreviewProvider for ModernImagePreviewProvider {
    fn id(&self) -> &'static str {
        "modern_image"
    }

    fn supports(&self, path: &Path, ext: &str) -> bool {
        !path.is_dir() && matches!(ext, "webp" | "heic" | "heif" | "avif" | "svg")
    }

    fn build(&self, path: &Path, _lang: Lang) -> Option<(String, PreviewContent)> {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let file_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let bmp = extract_shell_thumbnail(path, 900)?;
        let dims = format!("{} × {} px", bmp.width(), bmp.height());
        Some((
            file_subtitle(path, &ext, file_size),
            PreviewContent::Image { bmp, dims },
        ))
    }
}

pub struct ShellThumbnailFallbackProvider;

impl PreviewProvider for ShellThumbnailFallbackProvider {
    fn id(&self) -> &'static str {
        "shell_thumbnail"
    }

    fn supports(&self, path: &Path, _ext: &str) -> bool {
        !path.is_dir()
    }

    fn build(&self, path: &Path, _lang: Lang) -> Option<(String, PreviewContent)> {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let file_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let size_str = format_size(file_size);
        let bmp = extract_shell_thumbnail(path, 860)?;
        let dims = format!("{}  •  {} × {} px", size_str, bmp.width(), bmp.height());
        Some((
            file_subtitle(path, &ext, file_size),
            PreviewContent::Image { bmp, dims },
        ))
    }
}

pub struct BinaryHexPreviewProvider;

impl PreviewProvider for BinaryHexPreviewProvider {
    fn id(&self) -> &'static str {
        "binary_hex"
    }

    fn supports(&self, path: &Path, _ext: &str) -> bool {
        !path.is_dir()
    }

    fn build(&self, path: &Path, lang: Lang) -> Option<(String, PreviewContent)> {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let file_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let hex_lines = read_binary_hex_preview(path, lang)?;
        Some((
            file_subtitle(path, &ext, file_size),
            PreviewContent::CodeText {
                lines: hex_lines,
                truncated: file_size > 2048,
            },
        ))
    }
}
