//! Native Quick Look file & folder content preview engine for Desktop 2.0.
//! Zero extra crates: pure-Rust ZIP/DEFLATE + Office (DOCX/XLSX/PPTX/ODT) + RTF + text/code
//! + native Windows.Data.Pdf page rendering + Win32 IShellItemImageFactory thumbnails
//! + IShellLinkW shortcut resolution so programs stay as classic Meta cards while files
//! and folders render rich scrollable content previews.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::Duration;

use windows::core::{Interface, HSTRING, PCWSTR};
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Foundation::{AsyncActionCompletedHandler, AsyncStatus, IAsyncAction, IAsyncOperation};
use windows::Storage::StorageFile;
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
use windows::Win32::Foundation::{HWND, LPARAM, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{DeleteObject, HGDIOBJ};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
    STGM_READ,
};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, IShellLinkW, SHCreateItemFromParsingName, ShellLink,
    SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::gdip::Bitmap;
use crate::i18n::{tr, Lang};
use crate::smtc::wait_winrt_op;
use crate::win_utils::{from_wide_nul, to_wide};

#[derive(Clone)]
pub struct FolderEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub ext: String,
    pub is_program: bool,
}

pub enum PreviewTarget {
    Program,
    Folder(PathBuf),
    File(PathBuf),
}

pub enum PreviewContent {
    Loading {
        label: String,
    },
    Image {
        bmp: Bitmap,
        dims: String,
    },
    Pdf {
        bmp: Bitmap,
        page_index: u32,
        page_count: u32,
        pdf_path: PathBuf,
    },
    DocxGallery {
        bmp: Bitmap,
        img_index: usize,
        img_entries: Vec<String>,
        archive_path: PathBuf,
        caption: String,
        alt_text_lines: Vec<String>,
    },
    CodeText {
        lines: Vec<String>,
        truncated: bool,
    },
    DocumentText {
        lines: Vec<String>,
        badge: String,
        alt_images: Vec<String>,
        archive_path: PathBuf,
    },
    FolderList {
        entries: Vec<FolderEntry>,
        total_count: usize,
        is_archive: bool,
    },
    Meta {
        lines: Vec<String>,
    },
}

pub fn format_size(b: u64) -> String {
    if b >= 1024 * 1024 * 1024 {
        format!("{:.2} GB", b as f64 / (1024.0 * 1024.0 * 1024.0))
    } else if b >= 1024 * 1024 {
        format!("{:.2} MB", b as f64 / (1024.0 * 1024.0))
    } else if b >= 1024 {
        format!("{:.1} KB", b as f64 / 1024.0)
    } else {
        format!("{} B", b)
    }
}

pub fn is_program_ext(ext: &str) -> bool {
    matches!(
        ext,
        "exe"
            | "msi"
            | "msix"
            | "appx"
            | "com"
            | "scr"
            | "cpl"
            | "msc"
            | "jar"
            | "url"
            | "appref-ms"
            | "lnk"
            | "pif"
            | "gadget"
    )
}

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

pub fn classify_target(parsing_path: &str) -> PreviewTarget {
    if parsing_path.is_empty() || parsing_path.starts_with("::") {
        return PreviewTarget::Program;
    }
    let path = PathBuf::from(parsing_path);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    if ext == "lnk" {
        if let Some(target) = resolve_lnk_target(&path) {
            if target.is_dir() {
                return PreviewTarget::Folder(target);
            }
            let t_ext = target
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if is_program_ext(&t_ext) {
                return PreviewTarget::Program;
            }
            if target.is_file() {
                return PreviewTarget::File(target);
            }
        }
        return PreviewTarget::Program;
    }

    if is_program_ext(&ext) {
        return PreviewTarget::Program;
    }
    if path.is_dir() {
        return PreviewTarget::Folder(path);
    }
    if path.is_file() {
        return PreviewTarget::File(path);
    }
    PreviewTarget::Program
}

pub fn build_preview_for_path(path: &Path, lang: Lang) -> (String, PreviewContent) {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    if path.is_dir() {
        let (entries, total_count) = read_folder_entries(path);
        let subtitle = format!(
            "{}: {}",
            tr(lang, "Папка • елементів", "Folder • items"),
            total_count
        );
        return (
            subtitle,
            PreviewContent::FolderList {
                entries,
                total_count,
                is_archive: false,
            },
        );
    }

    let file_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    let size_str = format_size(file_size);
    let subtitle = if ext.is_empty() {
        size_str.clone()
    } else {
        format!(".{}  •  {}", ext, size_str)
    };

    // 1. Direct GDI+ images
    if matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "bmp" | "gif" | "ico" | "tif" | "tiff"
    ) {
        if let Some(bmp) = Bitmap::from_file(path) {
            let dims = format!("{} × {} px", bmp.width(), bmp.height());
            return (subtitle, PreviewContent::Image { bmp, dims });
        }
    }

    // 2. Modern images / media thumbnails via Windows Shell IShellItemImageFactory
    if matches!(ext.as_str(), "webp" | "heic" | "heif" | "avif" | "svg") {
        if let Some(bmp) = extract_shell_thumbnail(path, 900) {
            let dims = format!("{} × {} px", bmp.width(), bmp.height());
            return (subtitle, PreviewContent::Image { bmp, dims });
        }
    }

    // 3. Native Windows PDF rendering (`Windows.Data.Pdf`)
    if ext == "pdf" {
        if let Some((bmp, page_count)) = render_pdf_page(path, 0, 960) {
            let sub = format!(
                ".pdf  •  {}  •  {} {}",
                size_str,
                page_count,
                tr(lang, "стор.", "pp.")
            );
            return (
                sub,
                PreviewContent::Pdf {
                    bmp,
                    page_index: 0,
                    page_count,
                    pdf_path: path.to_path_buf(),
                },
            );
        }
        if let Some(bmp) = extract_shell_thumbnail(path, 900) {
            let dims = format!("PDF  •  {} × {} px", bmp.width(), bmp.height());
            return (subtitle, PreviewContent::Image { bmp, dims });
        }
    }

    // 4. Office Open XML & OpenDocument (DOCX / XLSX / PPTX / ODT / ODS / ODP)
    // Uses seek-based ZIP reading so even 20-100 MB image-heavy DOCX files open instantaneously.
    if matches!(ext.as_str(), "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp") {
        let extracted = match ext.as_str() {
            "docx" => build_docx_preview(path, &size_str, lang),
            "xlsx" => extract_xlsx_lines_from_file(path).map(|lines| {
                (
                    subtitle.clone(),
                    PreviewContent::DocumentText {
                        lines: if lines.is_empty() {
                            vec![tr(lang, "(Порожня таблиця)", "(Empty spreadsheet)").to_string()]
                        } else {
                            lines
                        },
                        badge: tr(lang, "Таблиця", "Spreadsheet").to_string(),
                        alt_images: Vec::new(),
                        archive_path: PathBuf::new(),
                    },
                )
            }),
            "pptx" => build_pptx_preview(path, &size_str, lang),
            "odt" | "ods" | "odp" => extract_odt_lines_from_file(path).map(|lines| {
                (
                    subtitle.clone(),
                    PreviewContent::DocumentText {
                        lines: if lines.is_empty() {
                            vec![tr(lang, "(Порожній документ)", "(Empty document)").to_string()]
                        } else {
                            lines
                        },
                        badge: tr(lang, "Документ", "Document").to_string(),
                        alt_images: Vec::new(),
                        archive_path: PathBuf::new(),
                    },
                )
            }),
            _ => None,
        };
        if let Some((sub, content)) = extracted {
            return (sub, content);
        }
    }

    // 5. ZIP / EPUB / APK archive listing (seek-based Central Directory only)
    if matches!(ext.as_str(), "zip" | "epub" | "apk" | "vsix" | "whl") {
        if let Some(mut z_entries) = zip_list_entries_from_file(path) {
            let total_count = z_entries.len();
            z_entries.sort_by(|a, b| {
                b.is_dir
                    .cmp(&a.is_dir)
                    .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            });
            let entries: Vec<FolderEntry> = z_entries
                .into_iter()
                .take(400)
                .map(|z| {
                    let e_ext = Path::new(&z.name)
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    FolderEntry {
                        name: z.name,
                        path: PathBuf::new(),
                        is_dir: z.is_dir,
                        size_bytes: z.uncompressed_size as u64,
                        ext: e_ext,
                        is_program: false,
                    }
                })
                .collect();
            let sub = format!(
                ".{}  •  {}  •  {}: {}",
                ext,
                size_str,
                tr(lang, "файлів", "files"),
                total_count
            );
            return (
                sub,
                PreviewContent::FolderList {
                    entries,
                    total_count,
                    is_archive: true,
                },
            );
        }
    }

    // 6. RTF documents
    if ext == "rtf" && file_size <= 4 * 1024 * 1024 {
        if let Ok(data) = std::fs::read(path) {
            let lines = extract_rtf_lines(&data);
            if !lines.is_empty() {
                return (
                    subtitle,
                    PreviewContent::DocumentText {
                        lines,
                        badge: "RTF".to_string(),
                        alt_images: Vec::new(),
                        archive_path: PathBuf::new(),
                    },
                );
            }
        }
    }

    // 7. Known text / code files OR auto-detected UTF-8 / UTF-16 / Win-1251 plain text
    let known_text = matches!(
        ext.as_str(),
        "txt"
            | "md"
            | "markdown"
            | "rs"
            | "cs"
            | "py"
            | "js"
            | "mjs"
            | "cjs"
            | "ts"
            | "tsx"
            | "jsx"
            | "json"
            | "jsonc"
            | "toml"
            | "yaml"
            | "yml"
            | "html"
            | "htm"
            | "css"
            | "scss"
            | "less"
            | "sql"
            | "xml"
            | "csv"
            | "tsv"
            | "log"
            | "ini"
            | "cfg"
            | "conf"
            | "env"
            | "gitignore"
            | "cmd"
            | "bat"
            | "ps1"
            | "sh"
            | "bash"
            | "c"
            | "cpp"
            | "cc"
            | "cxx"
            | "h"
            | "hpp"
            | "java"
            | "kt"
            | "go"
            | "rb"
            | "php"
            | "lua"
            | "r"
            | "tex"
            | "bib"
            | "srt"
            | "vtt"
            | "lrc"
            | "reg"
            | "cmake"
            | "gradle"
            | "properties"
            | "cir"
            | "net"
            | "sp"
    );

    if let Some((lines, truncated)) = read_text_preview(path, known_text) {
        return (subtitle, PreviewContent::CodeText { lines, truncated });
    }

    // 8. Video / Audio / Visio / PSD Shell thumbnail fallback
    if let Some(bmp) = extract_shell_thumbnail(path, 860) {
        let dims = format!("{}  •  {} × {} px", size_str, bmp.width(), bmp.height());
        return (subtitle, PreviewContent::Image { bmp, dims });
    }

    // 9. Binary file hex + ASCII header dump (so every non-program file still shows its real contents)
    if let Some(hex_lines) = read_binary_hex_preview(path, lang) {
        return (
            subtitle,
            PreviewContent::CodeText {
                lines: hex_lines,
                truncated: file_size > 2048,
            },
        );
    }

    (
        subtitle,
        PreviewContent::Meta {
            lines: vec![
                format!("{}: {}", tr(lang, "Шлях", "Path"), path.to_string_lossy()),
                size_str,
                tr(lang, "Натисни Enter, щоб відкрити", "Press Enter to open").to_string(),
            ],
        },
    )
}

// ============================================================================
// Folder Listing
// ============================================================================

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

// ============================================================================
// Native Windows.Data.Pdf Page Renderer (runs on MTA helper thread)
// ============================================================================

fn wait_winrt_action(action: IAsyncAction, timeout_ms: u64) -> bool {
    if action.Status().ok() == Some(AsyncStatus::Completed) {
        return action.GetResults().is_ok();
    }
    let pair = Arc::new((Mutex::new(false), Condvar::new()));
    let pair2 = Arc::clone(&pair);
    let _ = action.SetCompleted(&AsyncActionCompletedHandler::new(move |_, _| {
        if let Ok(mut done) = pair2.0.lock() {
            *done = true;
            pair2.1.notify_all();
        }
        Ok(())
    }));
    if action.Status().ok() == Some(AsyncStatus::Completed) {
        return action.GetResults().is_ok();
    }
    if let Ok(guard) = pair.0.lock() {
        let _ = pair
            .1
            .wait_timeout_while(guard, Duration::from_millis(timeout_ms), |done| !*done);
    }
    action.Status().ok() == Some(AsyncStatus::Completed) && action.GetResults().is_ok()
}

pub fn render_pdf_page_bytes(path: &Path, page_index: u32, max_dim: u32) -> Option<(Vec<u8>, u32)> {
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut path_str = abs.to_string_lossy().into_owned();
    if let Some(stripped) = path_str.strip_prefix(r"\\?\") {
        path_str = stripped.to_string();
    }

    // Run WinRT PdfDocument on a clean MTA thread so it never deadlocks STA
    let handle = std::thread::spawn(move || -> Option<(Vec<u8>, u32)> {
        let hpath = HSTRING::from(path_str);
        let file = wait_winrt_op(StorageFile::GetFileFromPathAsync(&hpath).ok()?, 2500)?;
        let doc = wait_winrt_op(PdfDocument::LoadFromFileAsync(&file).ok()?, 3500)?;
        let count = doc.PageCount().ok()?;
        if count == 0 {
            return None;
        }
        let idx = page_index.min(count - 1);
        let page = doc.GetPage(idx).ok()?;
        let sz = page.Size().ok()?;
        let w = sz.Width.max(1.0) as f64;
        let h = sz.Height.max(1.0) as f64;
        let scale = (max_dim as f64 / w.max(h)).clamp(0.25, 3.0);
        let dst_w = (w * scale).round().max(64.0) as u32;
        let dst_h = (h * scale).round().max(64.0) as u32;

        let opts = PdfPageRenderOptions::new().ok()?;
        let _ = opts.SetDestinationWidth(dst_w);
        let _ = opts.SetDestinationHeight(dst_h);

        let stream = InMemoryRandomAccessStream::new().ok()?;
        let action = page.RenderWithOptionsToStreamAsync(&stream, &opts).ok()?;
        if !wait_winrt_action(action, 3500) {
            return None;
        }
        let size = stream.Size().ok()?;
        if size == 0 || size > 32 * 1024 * 1024 {
            return None;
        }
        let input = stream.GetInputStreamAt(0).ok()?;
        let reader = DataReader::CreateDataReader(&input).ok()?;
        let load_op: IAsyncOperation<u32> = reader.LoadAsync(size as u32).ok()?.cast().ok()?;
        let loaded = wait_winrt_op(load_op, 2500)?;
        if loaded == 0 {
            return None;
        }
        let mut bytes = vec![0u8; loaded as usize];
        reader.ReadBytes(&mut bytes).ok()?;
        Some((bytes, count))
    });

    handle.join().ok().flatten()
}

pub fn render_pdf_page(path: &Path, page_index: u32, max_dim: u32) -> Option<(Bitmap, u32)> {
    let (bytes, page_count) = render_pdf_page_bytes(path, page_index, max_dim)?;
    let bmp = Bitmap::from_bytes(&bytes)?;
    Some((bmp, page_count))
}

// ============================================================================
// Windows Shell Thumbnail Extractor (IShellItemImageFactory)
// ============================================================================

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

// ============================================================================
// Plain Text / Source Code / Auto-Sniffing + Binary Hex Dump
// ============================================================================

fn read_text_preview(path: &Path, force_text: bool) -> Option<(Vec<String>, bool)> {
    use std::io::Read;
    let mut file = std::fs::File::open(path).ok()?;
    let meta_len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let max_read = 256 * 1024usize;
    let mut raw = vec![0u8; (meta_len as usize).min(max_read)];
    let n = file.read(&mut raw).ok()?;
    raw.truncate(n);

    if raw.is_empty() {
        return if force_text {
            Some((vec!["(Порожній файл)".to_string()], false))
        } else {
            None
        };
    }

    // UTF-16 LE / BE BOM detection
    let decoded: String = if raw.len() >= 2 && raw[0] == 0xFF && raw[1] == 0xFE {
        let units: Vec<u16> = raw[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else if raw.len() >= 2 && raw[0] == 0xFE && raw[1] == 0xFF {
        let units: Vec<u16> = raw[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        let body = if raw.len() >= 3 && raw[0] == 0xEF && raw[1] == 0xBB && raw[2] == 0xBF {
            &raw[3..]
        } else {
            &raw[..]
        };

        if !force_text {
            let sniff = &body[..body.len().min(8192)];
            if sniff.contains(&0) {
                return None;
            }
            if let Ok(s) = std::str::from_utf8(sniff) {
                let bad = s
                    .chars()
                    .filter(|&c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
                    .count();
                if bad * 10 > s.chars().count().max(1) {
                    return None;
                }
            } else {
                // Check if plausible single-byte text (ASCII / Windows-1251)
                let ctrl = sniff
                    .iter()
                    .filter(|&&b| b < 0x20 && !matches!(b, b'\n' | b'\r' | b'\t'))
                    .count();
                if ctrl * 15 > sniff.len().max(1) {
                    return None;
                }
            }
        }

        match std::str::from_utf8(body) {
            Ok(s) => s.to_string(),
            Err(_) => decode_win1251(body),
        }
    };

    let mut lines: Vec<String> = Vec::new();
    for line in decoded.lines().take(800) {
        let clean: String = line.replace('\t', "    ").chars().take(180).collect();
        lines.push(clean);
    }
    let truncated = meta_len as usize > max_read || decoded.lines().count() > 800;
    Some((lines, truncated))
}

fn read_binary_hex_preview(path: &Path, lang: Lang) -> Option<Vec<String>> {
    use std::io::Read;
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

fn decode_win1251(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        out.push(win1251_byte_to_char(b));
    }
    out
}

fn win1251_byte_to_char(b: u8) -> char {
    if b < 0x80 {
        return b as char;
    }
    match b {
        0xA8 => 'Ё',
        0xB8 => 'ё',
        0xAA => 'Є',
        0xBA => 'є',
        0xAF => 'Ї',
        0xBF => 'ї',
        0xB2 => 'І',
        0xB3 => 'і',
        0xA5 => 'Ґ',
        0xB4 => 'ґ',
        0x96 => '–',
        0x97 => '—',
        0xAB => '«',
        0xBB => '»',
        0xB9 => '№',
        0xA0 => ' ',
        0xC0..=0xFF => char::from_u32(0x0410 + (b - 0xC0) as u32).unwrap_or('?'),
        _ => '?',
    }
}

// ============================================================================
// Office Document Extractors (DOCX / XLSX / PPTX / ODT / RTF)
// ============================================================================

fn decode_xml_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'&' {
            if let Some(semi) = s[i..].find(';') {
                let ent = &s[i + 1..i + semi];
                let replaced = match ent {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "nbsp" => Some(' '),
                    _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                        u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32)
                    }
                    _ if ent.starts_with('#') => {
                        ent[1..].parse::<u32>().ok().and_then(char::from_u32)
                    }
                    _ => None,
                };
                if let Some(ch) = replaced {
                    out.push(ch);
                    i += semi + 1;
                    continue;
                }
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn wrap_paragraph(para: &str, max_chars: usize, out: &mut Vec<String>) {
    let trimmed = para.trim_end();
    if trimmed.is_empty() {
        if out.last().map(|l| !l.is_empty()).unwrap_or(false) {
            out.push(String::new());
        }
        return;
    }
    let mut cur = String::new();
    let mut cur_len = 0usize;
    for word in trimmed.split(' ') {
        let wlen = word.chars().count();
        if cur_len > 0 && cur_len + 1 + wlen > max_chars {
            out.push(cur);
            cur = String::new();
            cur_len = 0;
        }
        if cur_len > 0 {
            cur.push(' ');
            cur_len += 1;
        }
        if wlen > max_chars && cur_len == 0 {
            let mut chunk = String::new();
            for ch in word.chars() {
                chunk.push(ch);
                if chunk.chars().count() >= max_chars {
                    out.push(std::mem::take(&mut chunk));
                }
            }
            if !chunk.is_empty() {
                cur_len = chunk.chars().count();
                cur = chunk;
            }
        } else {
            cur.push_str(word);
            cur_len += wlen;
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
}

fn parse_xml_attr(tag: &str, attr_name: &str) -> Option<String> {
    let needle_dq = format!("{}=\"", attr_name);
    if let Some(pos) = tag.find(&needle_dq) {
        let rest = &tag[pos + needle_dq.len()..];
        if let Some(end) = rest.find('"') {
            return Some(rest[..end].to_string());
        }
    }
    let needle_sq = format!("{}='", attr_name);
    if let Some(pos) = tag.find(&needle_sq) {
        let rest = &tag[pos + needle_sq.len()..];
        if let Some(end) = rest.find('\'') {
            return Some(rest[..end].to_string());
        }
    }
    None
}

fn is_supported_zip_image(name: &str) -> bool {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "bmp" | "gif" | "tif" | "tiff")
}

fn natural_media_key(name: &str) -> (u32, String) {
    let stem = Path::new(name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(name);
    let digits: String = stem.chars().filter(|c| c.is_ascii_digit()).collect();
    let num = digits.parse::<u32>().unwrap_or(u32::MAX);
    (num, name.to_lowercase())
}

fn parse_docx_rels(rels_xml: &str) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    let mut i = 0;
    let bytes = rels_xml.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let Some(end_rel) = rels_xml[i..].find('>') else {
                break;
            };
            let tag = &rels_xml[i + 1..i + end_rel];
            if tag.starts_with("Relationship") {
                if let (Some(id), Some(target)) = (parse_xml_attr(tag, "Id"), parse_xml_attr(tag, "Target")) {
                    let clean = target.trim_start_matches('/').trim_start_matches("../");
                    let full = if clean.starts_with("word/") {
                        clean.to_string()
                    } else {
                        format!("word/{}", clean)
                    };
                    map.insert(id, full);
                }
            }
            i += end_rel + 1;
        } else {
            i = rels_xml[i..].find('<').map(|p| i + p).unwrap_or(bytes.len());
        }
    }
    map
}

fn parse_docx_xml_text_and_rids(xml: &str) -> (Vec<String>, Vec<String>) {
    let mut lines: Vec<String> = Vec::new();
    let mut rids: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut row_cells: Vec<String> = Vec::new();
    let mut in_table_cell = false;
    let mut in_text = false;
    let mut i = 0;
    let bytes = xml.as_bytes();

    while i < bytes.len() && lines.len() < 700 {
        if bytes[i] == b'<' {
            let Some(end_rel) = xml[i..].find('>') else {
                break;
            };
            let tag = &xml[i + 1..i + end_rel];
            let self_closing = tag.ends_with('/');
            let name = tag
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_end_matches('/');
            match name {
                "w:t" | "m:t" => {
                    if !self_closing {
                        in_text = true;
                    }
                }
                "/w:t" | "/m:t" => in_text = false,
                "w:tab" => cur.push_str("    "),
                "w:br" | "w:cr" => {
                    if in_table_cell {
                        cur.push(' ');
                    } else {
                        wrap_paragraph(&cur, 86, &mut lines);
                        cur.clear();
                    }
                }
                "w:tr" => row_cells.clear(),
                "w:tc" => {
                    in_table_cell = true;
                    cur.clear();
                }
                "/w:tc" => {
                    in_table_cell = false;
                    let cell = cur.trim().to_string();
                    if !cell.is_empty() {
                        row_cells.push(cell);
                    }
                    cur.clear();
                }
                "/w:tr" => {
                    if !row_cells.is_empty() {
                        let joined = row_cells.join("  │  ");
                        wrap_paragraph(&joined, 86, &mut lines);
                        row_cells.clear();
                    }
                }
                "/w:p" => {
                    if in_table_cell {
                        if !cur.trim().is_empty() && !cur.ends_with(' ') {
                            cur.push(' ');
                        }
                    } else {
                        wrap_paragraph(&cur, 86, &mut lines);
                        cur.clear();
                    }
                }
                "a:blip" | "v:imagedata" => {
                    if let Some(rid) = parse_xml_attr(tag, "r:embed")
                        .or_else(|| parse_xml_attr(tag, "r:id"))
                        .or_else(|| parse_xml_attr(tag, "o:relid"))
                    {
                        rids.push(rid);
                    }
                }
                _ => {}
            }
            i += end_rel + 1;
        } else {
            let next_lt = xml[i..].find('<').map(|p| i + p).unwrap_or(bytes.len());
            if in_text {
                cur.push_str(&decode_xml_entities(&xml[i..next_lt]));
            }
            i = next_lt;
        }
    }
    if !cur.trim().is_empty() {
        wrap_paragraph(&cur, 86, &mut lines);
    }
    (lines, rids)
}

pub fn extract_zip_image_bytes(archive_path: &Path, entry_name: &str) -> Option<Vec<u8>> {
    zip_extract_entry_from_file(archive_path, entry_name)
}

pub fn load_zip_image_bitmap(archive_path: &Path, entry_name: &str) -> Option<Bitmap> {
    let bytes = extract_zip_image_bytes(archive_path, entry_name)?;
    Bitmap::from_bytes(&bytes)
}

fn build_docx_preview(path: &Path, size_str: &str, lang: Lang) -> Option<(String, PreviewContent)> {
    let entries = zip_list_entries_from_file(path)?;
    let xml_bytes = zip_extract_entry_from_file_with_entries(path, &entries, "word/document.xml")?;
    let xml = String::from_utf8_lossy(&xml_bytes);
    let (text_lines, rids) = parse_docx_xml_text_and_rids(&xml);

    // Resolve embedded images in exact document order via document.xml.rels
    let mut ordered_imgs: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    if let Some(rels_bytes) =
        zip_extract_entry_from_file_with_entries(path, &entries, "word/_rels/document.xml.rels")
    {
        let rels_xml = String::from_utf8_lossy(&rels_bytes);
        let rels = parse_docx_rels(&rels_xml);
        for rid in &rids {
            if let Some(target) = rels.get(rid) {
                if is_supported_zip_image(target) && seen.insert(target.to_lowercase()) {
                    ordered_imgs.push(target.clone());
                }
            }
        }
    }
    // Append any remaining word/media/* images in natural numeric order
    let mut extra_media: Vec<String> = entries
        .iter()
        .filter(|e| {
            !e.is_dir
                && e.name.to_lowercase().starts_with("word/media/")
                && is_supported_zip_image(&e.name)
                && !seen.contains(&e.name.to_lowercase())
        })
        .map(|e| e.name.clone())
        .collect();
    extra_media.sort_by_key(|n| natural_media_key(n));
    ordered_imgs.extend(extra_media);

    let non_empty_lines = text_lines.iter().filter(|l| !l.trim().is_empty()).count();

    // Image-only or image-heavy DOCX (e.g. scans/screenshots/reports): open directly in Gallery
    if !ordered_imgs.is_empty() && non_empty_lines <= 5 {
        if let Some(bmp) =
            zip_extract_entry_from_file_with_entries(path, &entries, &ordered_imgs[0])
                .and_then(|b| Bitmap::from_bytes(&b))
        {
            let caption = text_lines
                .iter()
                .find(|l| !l.trim().is_empty())
                .cloned()
                .unwrap_or_default();
            let sub = format!(
                ".docx  •  {}  •  {} {}",
                size_str,
                ordered_imgs.len(),
                tr(lang, "зобр.", "img")
            );
            return Some((
                sub,
                PreviewContent::DocxGallery {
                    bmp,
                    img_index: 0,
                    img_entries: ordered_imgs,
                    archive_path: path.to_path_buf(),
                    caption,
                    alt_text_lines: text_lines,
                },
            ));
        }
    }

    let final_lines = if text_lines.is_empty() {
        vec![tr(lang, "(Порожній документ)", "(Empty document)").to_string()]
    } else {
        text_lines
    };
    let sub = if !ordered_imgs.is_empty() {
        format!(
            ".docx  •  {}  •  {} {}",
            size_str,
            ordered_imgs.len(),
            tr(lang, "зобр.", "img")
        )
    } else {
        format!(".docx  •  {}", size_str)
    };
    Some((
        sub,
        PreviewContent::DocumentText {
            lines: final_lines,
            badge: tr(lang, "Документ", "Document").to_string(),
            alt_images: ordered_imgs,
            archive_path: path.to_path_buf(),
        },
    ))
}

fn extract_xlsx_lines_from_file(path: &Path) -> Option<Vec<String>> {
    let entries = zip_list_entries_from_file(path)?;
    let mut shared: Vec<String> = Vec::new();
    if let Some(ss_bytes) =
        zip_extract_entry_from_file_with_entries(path, &entries, "xl/sharedStrings.xml")
    {
        let ss_xml = String::from_utf8_lossy(&ss_bytes);
        let mut cur = String::new();
        let mut in_si = false;
        let mut in_t = false;
        let mut i = 0;
        let bytes = ss_xml.as_bytes();
        while i < bytes.len() {
            if bytes[i] == b'<' {
                let Some(end_rel) = ss_xml[i..].find('>') else {
                    break;
                };
                let tag = &ss_xml[i + 1..i + end_rel];
                let name = tag.split_whitespace().next().unwrap_or("");
                match name {
                    "si" => {
                        in_si = true;
                        cur.clear();
                    }
                    "/si" => {
                        in_si = false;
                        shared.push(std::mem::take(&mut cur));
                    }
                    "t" if in_si && !tag.ends_with('/') => in_t = true,
                    "/t" => in_t = false,
                    _ => {}
                }
                i += end_rel + 1;
            } else {
                let next_lt = ss_xml[i..].find('<').map(|p| i + p).unwrap_or(bytes.len());
                if in_t {
                    cur.push_str(&decode_xml_entities(&ss_xml[i..next_lt]));
                }
                i = next_lt;
            }
        }
    }

    let sheet_bytes =
        zip_extract_entry_from_file_with_entries(path, &entries, "xl/worksheets/sheet1.xml")?;
    let xml = String::from_utf8_lossy(&sheet_bytes);
    let mut lines: Vec<String> = Vec::new();
    let mut row_cells: Vec<String> = Vec::new();
    let mut cell_is_shared = false;
    let mut in_val = false;
    let mut val_buf = String::new();
    let mut i = 0;
    let bytes = xml.as_bytes();

    while i < bytes.len() && lines.len() < 400 {
        if bytes[i] == b'<' {
            let Some(end_rel) = xml[i..].find('>') else {
                break;
            };
            let tag = &xml[i + 1..i + end_rel];
            let name = tag.split_whitespace().next().unwrap_or("");
            match name {
                "row" => row_cells.clear(),
                "/row" => {
                    if !row_cells.is_empty() {
                        lines.push(row_cells.join("  │  ").chars().take(160).collect());
                    }
                }
                "c" => {
                    cell_is_shared = tag.contains(r#"t="s""#) || tag.contains("t='s'");
                    val_buf.clear();
                }
                "v" | "t" if !tag.ends_with('/') => {
                    in_val = true;
                    val_buf.clear();
                }
                "/v" | "/t" => {
                    in_val = false;
                    let text = if cell_is_shared {
                        val_buf
                            .trim()
                            .parse::<usize>()
                            .ok()
                            .and_then(|idx| shared.get(idx))
                            .cloned()
                            .unwrap_or_else(|| val_buf.clone())
                    } else {
                        val_buf.clone()
                    };
                    if !text.trim().is_empty() {
                        row_cells.push(text.trim().to_string());
                    }
                }
                _ => {}
            }
            i += end_rel + 1;
        } else {
            let next_lt = xml[i..].find('<').map(|p| i + p).unwrap_or(bytes.len());
            if in_val {
                val_buf.push_str(&decode_xml_entities(&xml[i..next_lt]));
            }
            i = next_lt;
        }
    }
    Some(lines)
}

fn build_pptx_preview(path: &Path, size_str: &str, lang: Lang) -> Option<(String, PreviewContent)> {
    let entries = zip_list_entries_from_file(path)?;
    let mut slides: Vec<(u32, String)> = entries
        .iter()
        .filter_map(|e| {
            let rest = e.name.strip_prefix("ppt/slides/slide")?;
            let num_str = rest.strip_suffix(".xml")?;
            let num = num_str.parse::<u32>().ok()?;
            Some((num, e.name.clone()))
        })
        .collect();
    slides.sort_by_key(|(n, _)| *n);

    let mut media: Vec<String> = entries
        .iter()
        .filter(|e| {
            !e.is_dir
                && e.name.to_lowercase().starts_with("ppt/media/")
                && is_supported_zip_image(&e.name)
        })
        .map(|e| e.name.clone())
        .collect();
    media.sort_by_key(|n| natural_media_key(n));

    let mut lines = Vec::new();
    let mut text_hits = 0usize;
    for (num, name) in slides.into_iter().take(40) {
        let Some(xml_bytes) = zip_extract_entry_from_file_with_entries(path, &entries, &name)
        else {
            continue;
        };
        let xml = String::from_utf8_lossy(&xml_bytes);
        lines.push(format!("── {} {} ──", tr(lang, "Слайд", "Slide"), num));
        let mut cur = String::new();
        let mut in_t = false;
        let mut i = 0;
        let bytes = xml.as_bytes();
        while i < bytes.len() && lines.len() < 700 {
            if bytes[i] == b'<' {
                let Some(end_rel) = xml[i..].find('>') else {
                    break;
                };
                let tag = &xml[i + 1..i + end_rel];
                let tname = tag.split_whitespace().next().unwrap_or("");
                match tname {
                    "a:t" if !tag.ends_with('/') => in_t = true,
                    "/a:t" => in_t = false,
                    "/a:p" => {
                        if !cur.trim().is_empty() {
                            text_hits += 1;
                            wrap_paragraph(&cur, 86, &mut lines);
                        }
                        cur.clear();
                    }
                    _ => {}
                }
                i += end_rel + 1;
            } else {
                let next_lt = xml[i..].find('<').map(|p| i + p).unwrap_or(bytes.len());
                if in_t {
                    cur.push_str(&decode_xml_entities(&xml[i..next_lt]));
                }
                i = next_lt;
            }
        }
        lines.push(String::new());
    }

    if text_hits == 0 && !media.is_empty() {
        if let Some(bmp) = zip_extract_entry_from_file_with_entries(path, &entries, &media[0])
            .and_then(|b| Bitmap::from_bytes(&b))
        {
            let sub = format!(
                ".pptx  •  {}  •  {} {}",
                size_str,
                media.len(),
                tr(lang, "зобр.", "img")
            );
            return Some((
                sub,
                PreviewContent::DocxGallery {
                    bmp,
                    img_index: 0,
                    img_entries: media,
                    archive_path: path.to_path_buf(),
                    caption: String::new(),
                    alt_text_lines: lines,
                },
            ));
        }
    }

    let sub = format!(".pptx  •  {}", size_str);
    Some((
        sub,
        PreviewContent::DocumentText {
            lines: if lines.is_empty() {
                vec![tr(lang, "(Порожня презентація)", "(Empty presentation)").to_string()]
            } else {
                lines
            },
            badge: tr(lang, "Презентація", "Presentation").to_string(),
            alt_images: media,
            archive_path: path.to_path_buf(),
        },
    ))
}

fn extract_odt_lines_from_file(path: &Path) -> Option<Vec<String>> {
    let xml_bytes = zip_extract_entry_from_file(path, "content.xml")?;
    let xml = String::from_utf8_lossy(&xml_bytes);
    let mut lines = Vec::new();
    let mut cur = String::new();
    let mut in_para = false;
    let mut i = 0;
    let bytes = xml.as_bytes();
    while i < bytes.len() && lines.len() < 700 {
        if bytes[i] == b'<' {
            let Some(end_rel) = xml[i..].find('>') else {
                break;
            };
            let tag = &xml[i + 1..i + end_rel];
            let name = tag.split_whitespace().next().unwrap_or("");
            match name {
                "text:p" | "text:h" if !tag.ends_with('/') => in_para = true,
                "/text:p" | "/text:h" => {
                    in_para = false;
                    wrap_paragraph(&cur, 86, &mut lines);
                    cur.clear();
                }
                "text:tab" | "text:tab/" => cur.push_str("    "),
                "text:line-break" | "text:line-break/" => {
                    wrap_paragraph(&cur, 86, &mut lines);
                    cur.clear();
                }
                _ => {}
            }
            i += end_rel + 1;
        } else {
            let next_lt = xml[i..].find('<').map(|p| i + p).unwrap_or(bytes.len());
            if in_para {
                cur.push_str(&decode_xml_entities(&xml[i..next_lt]));
            }
            i = next_lt;
        }
    }
    Some(lines)
}

fn extract_rtf_lines(data: &[u8]) -> Vec<String> {
    let mut out_lines = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    let mut skip_depth: Option<i32> = None;
    let mut i = 0;

    while i < data.len() && out_lines.len() < 600 {
        let b = data[i];
        match b {
            b'{' => {
                depth += 1;
                i += 1;
            }
            b'}' => {
                if skip_depth == Some(depth) {
                    skip_depth = None;
                }
                depth = (depth - 1).max(0);
                i += 1;
            }
            b'\\' => {
                i += 1;
                if i >= data.len() {
                    break;
                }
                let next = data[i];
                if next == b'\'' && i + 2 < data.len() {
                    let hex = std::str::from_utf8(&data[i + 1..i + 3]).unwrap_or("");
                    if let Ok(val) = u8::from_str_radix(hex, 16) {
                        if skip_depth.is_none() {
                            cur.push(win1251_byte_to_char(val));
                        }
                    }
                    i += 3;
                } else if matches!(next, b'\\' | b'{' | b'}') {
                    if skip_depth.is_none() {
                        cur.push(next as char);
                    }
                    i += 1;
                } else if next == b'*' {
                    if skip_depth.is_none() {
                        skip_depth = Some(depth);
                    }
                    i += 1;
                } else if next == b'~' {
                    if skip_depth.is_none() {
                        cur.push(' ');
                    }
                    i += 1;
                } else if next.is_ascii_alphabetic() {
                    let start = i;
                    while i < data.len() && data[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    let word = std::str::from_utf8(&data[start..i]).unwrap_or("");
                    let mut num_start = i;
                    if i < data.len() && data[i] == b'-' {
                        i += 1;
                    }
                    while i < data.len() && data[i].is_ascii_digit() {
                        i += 1;
                    }
                    let num_str = if i > num_start {
                        std::str::from_utf8(&data[num_start..i]).ok()
                    } else {
                        num_start = i;
                        let _ = num_start;
                        None
                    };
                    if i < data.len() && data[i] == b' ' {
                        i += 1;
                    }
                    if matches!(
                        word,
                        "fonttbl" | "colortbl" | "stylesheet" | "info" | "pict" | "header" | "footer"
                    ) && skip_depth.is_none()
                    {
                        skip_depth = Some(depth);
                    } else if skip_depth.is_none() {
                        match word {
                            "par" | "line" => {
                                wrap_paragraph(&cur, 86, &mut out_lines);
                                cur.clear();
                            }
                            "tab" => cur.push_str("    "),
                            "u" => {
                                if let Some(ns) = num_str {
                                    if let Ok(n) = ns.parse::<i32>() {
                                        let code = if n < 0 { (n + 65536) as u32 } else { n as u32 };
                                        if let Some(ch) = char::from_u32(code) {
                                            cur.push(ch);
                                        }
                                        // Skip fallback replacement char (usually '?')
                                        if i < data.len() && data[i] == b'?' {
                                            i += 1;
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                } else {
                    i += 1;
                }
            }
            b'\r' | b'\n' => i += 1,
            _ => {
                if skip_depth.is_none() {
                    cur.push(win1251_byte_to_char(b));
                }
                i += 1;
            }
        }
    }
    if !cur.trim().is_empty() {
        wrap_paragraph(&cur, 86, &mut out_lines);
    }
    out_lines
}

// ============================================================================
// Pure-Rust ZIP Central Directory + RFC 1951 DEFLATE Inflate (Zero Dependencies)
// ============================================================================

struct ZipEntryMeta {
    name: String,
    is_dir: bool,
    method: u16,
    compressed_size: u32,
    uncompressed_size: u32,
    local_header_offset: u32,
}

fn read_u16_le(data: &[u8], off: usize) -> Option<u16> {
    let b = data.get(off..off + 2)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

fn read_u32_le(data: &[u8], off: usize) -> Option<u32> {
    let b = data.get(off..off + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn zip_list_entries_from_file(path: &Path) -> Option<Vec<ZipEntryMeta>> {
    let mut f = std::fs::File::open(path).ok()?;
    let file_len = f.metadata().ok()?.len();
    if file_len < 22 {
        return None;
    }
    let tail_len = file_len.min(65558) as usize;
    let tail_start = file_len - tail_len as u64;
    f.seek(SeekFrom::Start(tail_start)).ok()?;
    let mut tail = vec![0u8; tail_len];
    f.read_exact(&mut tail).ok()?;

    let mut eocd_rel = None;
    for pos in (0..=tail.len() - 22).rev() {
        if read_u32_le(&tail, pos) == Some(0x0605_4b50) {
            eocd_rel = Some(pos);
            break;
        }
    }
    let eocd = eocd_rel?;
    let total_entries = read_u16_le(&tail, eocd + 10)? as usize;
    let cd_size = read_u32_le(&tail, eocd + 12)? as usize;
    let cd_offset = read_u32_le(&tail, eocd + 16)? as u64;
    if cd_size > 16 * 1024 * 1024 || cd_offset + cd_size as u64 > file_len {
        return None;
    }

    f.seek(SeekFrom::Start(cd_offset)).ok()?;
    let mut cd = vec![0u8; cd_size];
    f.read_exact(&mut cd).ok()?;

    let mut pos = 0usize;
    let mut out = Vec::with_capacity(total_entries.min(1024));
    for _ in 0..total_entries.min(8192) {
        if read_u32_le(&cd, pos) != Some(0x0201_4b50) {
            break;
        }
        let method = read_u16_le(&cd, pos + 10)?;
        let compressed_size = read_u32_le(&cd, pos + 20)?;
        let uncompressed_size = read_u32_le(&cd, pos + 24)?;
        let name_len = read_u16_le(&cd, pos + 28)? as usize;
        let extra_len = read_u16_le(&cd, pos + 30)? as usize;
        let comment_len = read_u16_le(&cd, pos + 32)? as usize;
        let local_header_offset = read_u32_le(&cd, pos + 42)?;

        let name_bytes = cd.get(pos + 46..pos + 46 + name_len)?;
        let name = String::from_utf8_lossy(name_bytes).into_owned();
        let is_dir = name.ends_with('/');
        out.push(ZipEntryMeta {
            name,
            is_dir,
            method,
            compressed_size,
            uncompressed_size,
            local_header_offset,
        });
        pos += 46 + name_len + extra_len + comment_len;
    }
    Some(out)
}

fn zip_extract_entry_from_file_with_entries(
    path: &Path,
    entries: &[ZipEntryMeta],
    target: &str,
) -> Option<Vec<u8>> {
    let entry = entries
        .iter()
        .find(|e| e.name.eq_ignore_ascii_case(target))?;
    if entry.compressed_size > 24 * 1024 * 1024 {
        return None;
    }
    let mut f = std::fs::File::open(path).ok()?;
    let lh = entry.local_header_offset as u64;
    f.seek(SeekFrom::Start(lh)).ok()?;
    let mut lhdr = [0u8; 30];
    f.read_exact(&mut lhdr).ok()?;
    if read_u32_le(&lhdr, 0) != Some(0x0403_4b50) {
        return None;
    }
    let name_len = read_u16_le(&lhdr, 26)? as u64;
    let extra_len = read_u16_le(&lhdr, 28)? as u64;
    let data_start = lh + 30 + name_len + extra_len;
    f.seek(SeekFrom::Start(data_start)).ok()?;
    let mut comp = vec![0u8; entry.compressed_size as usize];
    f.read_exact(&mut comp).ok()?;
    match entry.method {
        0 => Some(comp),
        8 => inflate_raw(&comp, (entry.uncompressed_size as usize).min(12 * 1024 * 1024)),
        _ => None,
    }
}

fn zip_extract_entry_from_file(path: &Path, target: &str) -> Option<Vec<u8>> {
    let entries = zip_list_entries_from_file(path)?;
    zip_extract_entry_from_file_with_entries(path, &entries, target)
}

struct BitReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    bit_buf: u32,
    bit_count: u8,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            byte_pos: 0,
            bit_buf: 0,
            bit_count: 0,
        }
    }

    fn fill(&mut self, need: u8) {
        while self.bit_count < need && self.byte_pos < self.data.len() {
            self.bit_buf |= (self.data[self.byte_pos] as u32) << self.bit_count;
            self.byte_pos += 1;
            self.bit_count += 8;
        }
    }

    fn read_bits(&mut self, n: u8) -> Option<u32> {
        if n == 0 {
            return Some(0);
        }
        self.fill(n);
        if self.bit_count < n {
            return None;
        }
        let val = self.bit_buf & ((1u32 << n) - 1);
        self.bit_buf >>= n;
        self.bit_count -= n;
        Some(val)
    }

    fn align_byte(&mut self) {
        let drop = self.bit_count % 8;
        self.bit_buf >>= drop;
        self.bit_count -= drop;
    }

    fn read_aligned_u16(&mut self) -> Option<u16> {
        let lo = self.read_bits(8)? as u16;
        let hi = self.read_bits(8)? as u16;
        Some(lo | (hi << 8))
    }

    fn read_aligned_bytes(&mut self, len: usize, out: &mut Vec<u8>) -> Option<()> {
        for _ in 0..len {
            let b = self.read_bits(8)? as u8;
            out.push(b);
        }
        Some(())
    }
}

struct HuffmanTree {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl HuffmanTree {
    fn from_lengths(lengths: &[u8]) -> Option<Self> {
        let mut counts = [0u16; 16];
        for &l in lengths {
            if l as usize >= 16 {
                return None;
            }
            if l > 0 {
                counts[l as usize] += 1;
            }
        }
        let mut offsets = [0u16; 16];
        let mut total = 0u16;
        for bits in 1..16 {
            offsets[bits] = total;
            total = total.checked_add(counts[bits])?;
        }
        let mut symbols = vec![0u16; total as usize];
        for (sym, &l) in lengths.iter().enumerate() {
            if l > 0 {
                let idx = offsets[l as usize] as usize;
                symbols[idx] = sym as u16;
                offsets[l as usize] += 1;
            }
        }
        Some(Self { counts, symbols })
    }

    fn decode(&self, br: &mut BitReader) -> Option<u16> {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for len in 1..16 {
            code |= br.read_bits(1)? as i32;
            let count = self.counts[len] as i32;
            if code - count < first {
                return self.symbols.get((index + (code - first)) as usize).copied();
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        None
    }
}

fn inflate_raw(input: &[u8], hint_cap: usize) -> Option<Vec<u8>> {
    const MAX_OUT: usize = 6 * 1024 * 1024;
    const LEN_BASE: [u16; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    const LEN_EXTRA: [u8; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    const DIST_BASE: [u16; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
        2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const DIST_EXTRA: [u8; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
    ];
    const CL_ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];

    let mut br = BitReader::new(input);
    let mut out = Vec::with_capacity(hint_cap.min(MAX_OUT));

    loop {
        let bfinal = br.read_bits(1)?;
        let btype = br.read_bits(2)?;
        match btype {
            0 => {
                br.align_byte();
                let len = br.read_aligned_u16()? as usize;
                let nlen = br.read_aligned_u16()?;
                if (len as u16) != !nlen {
                    return None;
                }
                if out.len() + len > MAX_OUT {
                    return None;
                }
                br.read_aligned_bytes(len, &mut out)?;
            }
            1 | 2 => {
                let (lit_tree, dist_tree) = if btype == 1 {
                    let mut ll = [0u8; 288];
                    ll[..=143].fill(8);
                    ll[144..=255].fill(9);
                    ll[256..=279].fill(7);
                    ll[280..=287].fill(8);
                    let dl = [5u8; 32];
                    (
                        HuffmanTree::from_lengths(&ll)?,
                        HuffmanTree::from_lengths(&dl)?,
                    )
                } else {
                    let hlit = br.read_bits(5)? as usize + 257;
                    let hdist = br.read_bits(5)? as usize + 1;
                    let hclen = br.read_bits(4)? as usize + 4;
                    let mut cl_lens = [0u8; 19];
                    for i in 0..hclen {
                        cl_lens[CL_ORDER[i]] = br.read_bits(3)? as u8;
                    }
                    let cl_tree = HuffmanTree::from_lengths(&cl_lens)?;
                    let mut lengths = Vec::with_capacity(hlit + hdist);
                    while lengths.len() < hlit + hdist {
                        let sym = cl_tree.decode(&mut br)?;
                        match sym {
                            0..=15 => lengths.push(sym as u8),
                            16 => {
                                let prev = *lengths.last()?;
                                let rep = br.read_bits(2)? as usize + 3;
                                lengths.resize(lengths.len() + rep, prev);
                            }
                            17 => {
                                let rep = br.read_bits(3)? as usize + 3;
                                lengths.resize(lengths.len() + rep, 0);
                            }
                            18 => {
                                let rep = br.read_bits(7)? as usize + 11;
                                lengths.resize(lengths.len() + rep, 0);
                            }
                            _ => return None,
                        }
                    }
                    if lengths.len() != hlit + hdist {
                        return None;
                    }
                    (
                        HuffmanTree::from_lengths(&lengths[..hlit])?,
                        HuffmanTree::from_lengths(&lengths[hlit..])?,
                    )
                };

                loop {
                    let sym = lit_tree.decode(&mut br)?;
                    if sym < 256 {
                        if out.len() >= MAX_OUT {
                            return Some(out);
                        }
                        out.push(sym as u8);
                    } else if sym == 256 {
                        break;
                    } else {
                        let li = (sym - 257) as usize;
                        if li >= LEN_BASE.len() {
                            return None;
                        }
                        let length =
                            LEN_BASE[li] as usize + br.read_bits(LEN_EXTRA[li])? as usize;
                        let di = dist_tree.decode(&mut br)? as usize;
                        if di >= DIST_BASE.len() {
                            return None;
                        }
                        let dist =
                            DIST_BASE[di] as usize + br.read_bits(DIST_EXTRA[di])? as usize;
                        if dist == 0 || dist > out.len() {
                            return None;
                        }
                        for _ in 0..length {
                            if out.len() >= MAX_OUT {
                                return Some(out);
                            }
                            let b = out[out.len() - dist];
                            out.push(b);
                        }
                    }
                }
            }
            _ => return None,
        }
        if bfinal != 0 {
            break;
        }
    }
    Some(out)
}

// ============================================================================
// Asynchronous Quick Look Worker + Bounded LRU Page Cache + Next-Page Prefetch
// ============================================================================

/// Ownership-transfer wrapper for sending a freshly built `PreviewContent` from the
/// background Quick Look worker thread to the Desktop 2.0 UI thread.
pub struct SendPreview(pub PreviewContent);
unsafe impl Send for SendPreview {}

/// Ownership-transfer wrapper for sending a freshly decoded `Bitmap` to the UI thread.
pub struct SendBitmap(pub Bitmap);
unsafe impl Send for SendBitmap {}

#[derive(Clone, PartialEq, Eq)]
struct PageCacheKey {
    path: PathBuf,
    key: String,
}

/// Bounded LRU cache storing encoded page/image bytes (PNG/JPEG) so flipping PDF pages
/// or DOCX gallery images back and forth never re-runs WinRT PDF rendering or ZIP DEFLATE.
pub struct PageLruCache {
    cap: usize,
    entries: VecDeque<(PageCacheKey, Vec<u8>)>,
}

impl PageLruCache {
    pub fn new(cap: usize) -> Self {
        Self {
            cap: cap.max(1),
            entries: VecDeque::with_capacity(cap.max(1)),
        }
    }

    pub fn get(&mut self, path: &Path, key: &str) -> Option<&[u8]> {
        let pos = self
            .entries
            .iter()
            .position(|(k, _)| k.path == path && k.key == key)?;
        if pos + 1 != self.entries.len() {
            if let Some(item) = self.entries.remove(pos) {
                self.entries.push_back(item);
            }
        }
        self.entries.back().map(|(_, v)| v.as_slice())
    }

    pub fn insert(&mut self, path: PathBuf, key: String, bytes: Vec<u8>) {
        if let Some(pos) = self
            .entries
            .iter()
            .position(|(k, _)| k.path == path && k.key == key)
        {
            self.entries.remove(pos);
        }
        if self.entries.len() >= self.cap {
            self.entries.pop_front();
        }
        self.entries
            .push_back((PageCacheKey { path, key }, bytes));
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

pub enum PreviewJob {
    BuildPath {
        req_id: u64,
        path: PathBuf,
        lang: Lang,
    },
    PdfPage {
        req_id: u64,
        pdf_path: PathBuf,
        page_index: u32,
        max_dim: u32,
        prefetch: bool,
    },
    ZipImage {
        req_id: u64,
        archive_path: PathBuf,
        entry_name: String,
        img_index: usize,
        prefetch: bool,
    },
}

pub enum PreviewResult {
    Built {
        req_id: u64,
        path: PathBuf,
        subtitle: String,
        content: SendPreview,
    },
    PdfPageReady {
        req_id: u64,
        page_index: u32,
        bmp: SendBitmap,
    },
    ZipImageReady {
        req_id: u64,
        img_index: usize,
        bmp: SendBitmap,
    },
}

pub struct QuickLookWorker {
    tx: mpsc::Sender<PreviewJob>,
    latest_req: Arc<AtomicU64>,
    results: Arc<Mutex<VecDeque<PreviewResult>>>,
}

impl QuickLookWorker {
    pub fn spawn(notify_hwnd: HWND, notify_msg: u32) -> Self {
        let (tx, rx) = mpsc::channel::<PreviewJob>();
        let latest_req = Arc::new(AtomicU64::new(0));
        let results: Arc<Mutex<VecDeque<PreviewResult>>> =
            Arc::new(Mutex::new(VecDeque::new()));

        let req_reader = Arc::clone(&latest_req);
        let res_writer = Arc::clone(&results);
        let hwnd_val = notify_hwnd.0 as isize;

        std::thread::Builder::new()
            .name("aether-quicklook".to_string())
            .spawn(move || {
                // MTA COM init: supports IShellItemImageFactory AND WinRT PdfDocument without STA deadlocks
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                let mut lru = PageLruCache::new(6);

                let post_res = |res: PreviewResult| {
                    if let Ok(mut q) = res_writer.lock() {
                        q.push_back(res);
                    }
                    if hwnd_val != 0 && notify_msg != 0 {
                        unsafe {
                            let _ = PostMessageW(
                                HWND(hwnd_val as *mut c_void),
                                notify_msg,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                };

                while let Ok(job) = rx.recv() {
                    match job {
                        PreviewJob::BuildPath { req_id, path, lang } => {
                            if req_reader.load(Ordering::Relaxed) != req_id {
                                continue;
                            }
                            let (subtitle, content) = build_preview_for_path(&path, lang);
                            if req_reader.load(Ordering::Relaxed) != req_id {
                                continue;
                            }
                            post_res(PreviewResult::Built {
                                req_id,
                                path,
                                subtitle,
                                content: SendPreview(content),
                            });
                        }
                        PreviewJob::PdfPage {
                            req_id,
                            pdf_path,
                            page_index,
                            max_dim,
                            prefetch,
                        } => {
                            if req_reader.load(Ordering::Relaxed) != req_id {
                                continue;
                            }
                            let cache_key = format!("pdf:{}:{}", page_index, max_dim);
                            let bytes_opt = if let Some(cached) = lru.get(&pdf_path, &cache_key) {
                                Some(cached.to_vec())
                            } else if let Some((fresh, _)) =
                                render_pdf_page_bytes(&pdf_path, page_index, max_dim)
                            {
                                lru.insert(pdf_path.clone(), cache_key, fresh.clone());
                                Some(fresh)
                            } else {
                                None
                            };

                            if prefetch || req_reader.load(Ordering::Relaxed) != req_id {
                                continue;
                            }
                            if let Some(bytes) = bytes_opt {
                                if let Some(bmp) = Bitmap::from_bytes(&bytes) {
                                    post_res(PreviewResult::PdfPageReady {
                                        req_id,
                                        page_index,
                                        bmp: SendBitmap(bmp),
                                    });
                                }
                            }
                        }
                        PreviewJob::ZipImage {
                            req_id,
                            archive_path,
                            entry_name,
                            img_index,
                            prefetch,
                        } => {
                            if req_reader.load(Ordering::Relaxed) != req_id {
                                continue;
                            }
                            let bytes_opt =
                                if let Some(cached) = lru.get(&archive_path, &entry_name) {
                                    Some(cached.to_vec())
                                } else if let Some(fresh) =
                                    extract_zip_image_bytes(&archive_path, &entry_name)
                                {
                                    lru.insert(
                                        archive_path.clone(),
                                        entry_name.clone(),
                                        fresh.clone(),
                                    );
                                    Some(fresh)
                                } else {
                                    None
                                };

                            if prefetch || req_reader.load(Ordering::Relaxed) != req_id {
                                continue;
                            }
                            if let Some(bytes) = bytes_opt {
                                if let Some(bmp) = Bitmap::from_bytes(&bytes) {
                                    post_res(PreviewResult::ZipImageReady {
                                        req_id,
                                        img_index,
                                        bmp: SendBitmap(bmp),
                                    });
                                }
                            }
                        }
                    }
                }
            })
            .expect("spawn aether-quicklook");

        Self {
            tx,
            latest_req,
            results,
        }
    }

    pub fn next_request_id(&self) -> u64 {
        self.latest_req.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn cancel_pending(&self) {
        self.latest_req.fetch_add(1, Ordering::Relaxed);
    }

    pub fn current_request_id(&self) -> u64 {
        self.latest_req.load(Ordering::Relaxed)
    }

    pub fn submit(&self, job: PreviewJob) {
        let _ = self.tx.send(job);
    }

    pub fn drain_results(&self) -> Vec<PreviewResult> {
        let mut out = Vec::new();
        if let Ok(mut q) = self.results.lock() {
            while let Some(item) = q.pop_front() {
                out.push(item);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_lru_cache_evicts_least_recently_used() {
        let mut cache = PageLruCache::new(3);
        let p = PathBuf::from("doc.pdf");
        cache.insert(p.clone(), "p0".into(), vec![0]);
        cache.insert(p.clone(), "p1".into(), vec![1]);
        cache.insert(p.clone(), "p2".into(), vec![2]);
        assert_eq!(cache.len(), 3);

        // Touch p0 so p1 becomes the LRU item
        assert_eq!(cache.get(&p, "p0"), Some(&[0u8][..]));

        cache.insert(p.clone(), "p3".into(), vec![3]);
        assert_eq!(cache.len(), 3);
        assert!(cache.get(&p, "p1").is_none());
        assert_eq!(cache.get(&p, "p0"), Some(&[0u8][..]));
        assert_eq!(cache.get(&p, "p2"), Some(&[2u8][..]));
        assert_eq!(cache.get(&p, "p3"), Some(&[3u8][..]));
    }
}
