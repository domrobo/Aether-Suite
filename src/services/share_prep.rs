//! Share-preparation utilities for Aether Pocket (100% zero external crates):
//! - Pure-Rust ZIP archiver with IEEE CRC-32 and UTF-8 filename support (`pack_files_to_zip`)
//! - Lossless JPEG (`APP1`/`APP12`/`APP13`/`APP14`/`COM`) and PNG (`eXIf`/`tEXt`/`iTXt`/`zTXt`/`tIME`)
//!   EXIF/metadata stripper (`strip_metadata_bytes`, `strip_image_metadata_to_temp`)
//! - Compressed JPEG conversion (`convert_image_to_jpeg_temp`)
//! - Cross-process Spotlight -> Pocket inbox IPC (`enqueue_pocket_inbox`, `drain_pocket_inbox`)

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::gdip::Bitmap;
use crate::win_utils::{
    crc32_ieee_finalize, crc32_ieee_init, crc32_ieee_update, unix_millis_stamp,
};

pub fn pocket_temp_dir() -> PathBuf {
    let dir = std::env::temp_dir().join("AetherPocket");
    let _ = fs::create_dir_all(&dir);
    dir
}

/// Appends a file path to the cross-process Pocket inbox queue file so Spotlight
/// (or other modules) can drop files into Aether Pocket seamlessly.
pub fn enqueue_pocket_inbox(path: &Path) -> bool {
    let inbox = pocket_temp_dir().join("inbox.txt");
    let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&inbox) else {
        return false;
    };
    writeln!(f, "{}", path.to_string_lossy()).is_ok()
}

/// Atomically drains all queued file paths from the Pocket inbox queue file by renaming
/// `inbox.txt` to an isolated `.drain` file before reading so concurrent Spotlight appends are never lost.
pub fn drain_pocket_inbox() -> Vec<String> {
    static DRAIN_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let dir = pocket_temp_dir();
    let inbox = dir.join("inbox.txt");
    if !inbox.is_file() {
        return Vec::new();
    }
    let seq = DRAIN_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let drain_path = dir.join(format!("inbox.{}.{}.drain", std::process::id(), seq));
    let target = if fs::rename(&inbox, &drain_path).is_ok() {
        drain_path
    } else {
        inbox
    };
    let Ok(raw) = fs::read_to_string(&target) else {
        return Vec::new();
    };
    let _ = fs::remove_file(&target);
    raw.lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

/// Removes temporary screenshots, ZIP archives, and stripped/converted images in `%TEMP%\AetherPocket`
/// older than 24 hours that are not currently held in `active_paths`.
pub fn cleanup_stale_pocket_temp_files(active_paths: &HashSet<String>) {
    let dir = pocket_temp_dir();
    let Ok(rd) = fs::read_dir(&dir) else {
        return;
    };
    let max_age = std::time::Duration::from_secs(24 * 3600);
    let now = std::time::SystemTime::now();
    for ent in rd.flatten() {
        let p = ent.path();
        if !p.is_file() {
            continue;
        }
        let fname = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if fname.starts_with("inbox") {
            continue;
        }
        let full_low = p.to_string_lossy().to_lowercase();
        if active_paths.contains(&full_low) {
            continue;
        }
        let is_stale = ent
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|mtime| now.duration_since(mtime).ok())
            .is_some_and(|age| age >= max_age);
        if is_stale {
            let _ = fs::remove_file(&p);
        }
    }
}

// ============================================================================
// 1. Pure-Rust PKZIP Archiver (CRC-32 + UTF-8 flags, Store method 0)
// ============================================================================

fn collect_zip_inputs(
    root: &Path,
    prefix: &str,
    out: &mut Vec<(String, PathBuf)>,
    total_bytes: &mut u64,
) {
    const MAX_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
    if *total_bytes >= MAX_TOTAL_BYTES || out.len() >= 1000 {
        return;
    }
    if root.is_file() {
        let meta_len = fs::metadata(root).map(|m| m.len()).unwrap_or(0);
        if *total_bytes + meta_len <= MAX_TOTAL_BYTES {
            let name = root
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file.bin");
            let entry_name = if prefix.is_empty() {
                name.to_string()
            } else {
                format!("{}/{}", prefix, name)
            };
            *total_bytes += meta_len;
            out.push((entry_name, root.to_path_buf()));
        }
    } else if root.is_dir() {
        let dir_name = root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("folder");
        let next_prefix = if prefix.is_empty() {
            dir_name.to_string()
        } else {
            format!("{}/{}", prefix, dir_name)
        };
        if let Ok(rd) = fs::read_dir(root) {
            for ent in rd.flatten() {
                collect_zip_inputs(&ent.path(), &next_prefix, out, total_bytes);
            }
        }
    }
}

fn make_unique_zip_name(candidate: &str, used: &mut HashSet<String>) -> String {
    let low = candidate.to_ascii_lowercase();
    if used.insert(low) {
        return candidate.to_string();
    }
    let (stem, ext) = match candidate.rfind('.') {
        Some(pos) if pos > candidate.rfind('/').unwrap_or(0) => (&candidate[..pos], &candidate[pos..]),
        _ => (candidate, ""),
    };
    for n in 2..999 {
        let next = format!("{}_{}{}", stem, n, ext);
        if used.insert(next.to_ascii_lowercase()) {
            return next;
        }
    }
    candidate.to_string()
}

/// Packs all given files/folders into a standard UTF-8 PKZIP archive at `out_zip`.
/// Returns the number of packed files.
pub fn pack_files_to_zip(paths: &[PathBuf], out_zip: &Path) -> Result<usize, String> {
    let mut entries = Vec::new();
    let mut total_bytes = 0u64;
    for p in paths {
        collect_zip_inputs(p, "", &mut entries, &mut total_bytes);
    }
    if entries.is_empty() {
        return Err("No files to pack".to_string());
    }

    if let Some(parent) = out_zip.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let raw_out = File::create(out_zip).map_err(|e| e.to_string())?;
    let mut f = BufWriter::with_capacity(64 * 1024, raw_out);
    let mut central: Vec<u8> = Vec::new();
    let mut offset: u32 = 0;
    let mut used_names: HashSet<String> = HashSet::new();
    let mut count: u16 = 0;
    let mut copy_buf = vec![0u8; 64 * 1024];

    for (raw_name, src_path) in entries {
        let Ok(src_file) = File::open(&src_path) else {
            continue;
        };
        let Ok(meta) = src_file.metadata() else {
            continue;
        };
        if meta.len() > (u32::MAX as u64) - 65_536 {
            continue;
        }

        let unique_name = make_unique_zip_name(&raw_name.replace('\\', "/"), &mut used_names);
        let name_bytes = unique_name.as_bytes();
        let name_len = name_bytes.len().min(u16::MAX as usize) as u16;
        let flags: u16 = 0x0800; // UTF-8 filename encoding
        let method: u16 = 0; // Store

        let lfh_pos = offset as u64;
        // Write initial Local File Header (CRC-32 & sizes patched after single-pass streaming)
        let mut lfh = [0u8; 30];
        lfh[0..4].copy_from_slice(&0x0403_4B50u32.to_le_bytes());
        lfh[4..6].copy_from_slice(&20u16.to_le_bytes()); // version needed 2.0
        lfh[6..8].copy_from_slice(&flags.to_le_bytes());
        lfh[8..10].copy_from_slice(&method.to_le_bytes());
        lfh[26..28].copy_from_slice(&name_len.to_le_bytes());

        f.write_all(&lfh).map_err(|e| e.to_string())?;
        f.write_all(&name_bytes[..name_len as usize])
            .map_err(|e| e.to_string())?;

        let mut reader = BufReader::with_capacity(64 * 1024, src_file);
        let mut crc_state = crc32_ieee_init();
        let mut streamed_bytes: u64 = 0;
        loop {
            let n = reader.read(&mut copy_buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            streamed_bytes += n as u64;
            if streamed_bytes > u32::MAX as u64 {
                return Err("File exceeds 4 GiB ZIP32 entry limit".to_string());
            }
            crc_state = crc32_ieee_update(crc_state, &copy_buf[..n]);
            f.write_all(&copy_buf[..n]).map_err(|e| e.to_string())?;
        }
        let data_crc = crc32_ieee_finalize(crc_state);
        let size = streamed_bytes as u32;

        let end_pos = f.stream_position().map_err(|e| e.to_string())?;
        f.seek(SeekFrom::Start(lfh_pos + 14))
            .map_err(|e| e.to_string())?;
        let mut patch = [0u8; 12];
        patch[0..4].copy_from_slice(&data_crc.to_le_bytes());
        patch[4..8].copy_from_slice(&size.to_le_bytes());
        patch[8..12].copy_from_slice(&size.to_le_bytes());
        f.write_all(&patch).map_err(|e| e.to_string())?;
        f.seek(SeekFrom::Start(end_pos))
            .map_err(|e| e.to_string())?;

        // Central Directory Header (46 bytes + name)
        let mut cdh = [0u8; 46];
        cdh[0..4].copy_from_slice(&0x0201_4B50u32.to_le_bytes());
        cdh[4..6].copy_from_slice(&20u16.to_le_bytes()); // version made by
        cdh[6..8].copy_from_slice(&20u16.to_le_bytes()); // version needed
        cdh[8..10].copy_from_slice(&flags.to_le_bytes());
        cdh[10..12].copy_from_slice(&method.to_le_bytes());
        cdh[16..20].copy_from_slice(&data_crc.to_le_bytes());
        cdh[20..24].copy_from_slice(&size.to_le_bytes());
        cdh[24..28].copy_from_slice(&size.to_le_bytes());
        cdh[28..30].copy_from_slice(&name_len.to_le_bytes());
        cdh[42..46].copy_from_slice(&offset.to_le_bytes());

        central.extend_from_slice(&cdh);
        central.extend_from_slice(&name_bytes[..name_len as usize]);

        offset = offset
            .checked_add(30 + name_len as u32 + size)
            .ok_or_else(|| "Archive exceeds 4 GiB ZIP32 limit".to_string())?;
        count = count.saturating_add(1);
    }

    if count == 0 {
        return Err("No readable files packed".to_string());
    }

    let cd_offset = offset;
    let cd_size = central.len() as u32;
    f.write_all(&central).map_err(|e| e.to_string())?;

    // End of Central Directory (22 bytes)
    let mut eocd = [0u8; 22];
    eocd[0..4].copy_from_slice(&0x0605_4B50u32.to_le_bytes());
    eocd[8..10].copy_from_slice(&count.to_le_bytes());
    eocd[10..12].copy_from_slice(&count.to_le_bytes());
    eocd[12..16].copy_from_slice(&cd_size.to_le_bytes());
    eocd[16..20].copy_from_slice(&cd_offset.to_le_bytes());
    f.write_all(&eocd).map_err(|e| e.to_string())?;
    f.flush().map_err(|e| e.to_string())?;

    Ok(count as usize)
}

pub fn pack_pocket_items_to_temp_zip(paths: &[String]) -> Result<PathBuf, String> {
    let pbufs: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    let out = pocket_temp_dir().join(format!("AetherPocket_{}.zip", unix_millis_stamp()));
    pack_files_to_zip(&pbufs, &out)?;
    Ok(out)
}

// ============================================================================
// 2. Lossless JPEG & PNG EXIF / Metadata Stripper
// ============================================================================

/// Losslessly strips EXIF/XMP/IPTC/Comment segments from a JPEG byte stream (`APP1`, `APP12`,
/// `APP13`, `APP14`, `COM`) while preserving image data, JFIF header, and ICC profile (`APP2`).
pub fn strip_jpeg_metadata(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 4 || data[0] != 0xFF || data[1] != 0xD8 {
        return None;
    }
    let mut out = Vec::with_capacity(data.len());
    out.extend_from_slice(&data[0..2]); // SOI
    let mut i = 2usize;
    while i < data.len() {
        if data[i] != 0xFF {
            // Unexpected raw data — abort lossless strip safely
            return None;
        }
        while i < data.len() && data[i] == 0xFF {
            i += 1;
        }
        if i >= data.len() {
            break;
        }
        let marker = data[i];
        i += 1;

        // End Of Image
        if marker == 0xD9 {
            out.push(0xFF);
            out.push(0xD9);
            break;
        }
        // Start Of Scan -> copy rest of entropy-coded bitstream verbatim
        if marker == 0xDA {
            out.push(0xFF);
            out.push(0xDA);
            out.extend_from_slice(&data[i..]);
            break;
        }
        // Standalone markers without length (RST0..RST7, TEM)
        if matches!(marker, 0x01 | 0xD0..=0xD7) {
            out.push(0xFF);
            out.push(marker);
            continue;
        }
        if i + 2 > data.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([data[i], data[i + 1]]) as usize;
        if seg_len < 2 || i + seg_len > data.len() {
            return None;
        }
        let strip_this = matches!(marker, 0xE1 | 0xEC | 0xED | 0xEE | 0xFE);
        if !strip_this {
            out.push(0xFF);
            out.push(marker);
            out.extend_from_slice(&data[i..i + seg_len]);
        }
        i += seg_len;
    }
    Some(out)
}

/// Losslessly strips metadata chunks (`eXIf`, `tEXt`, `iTXt`, `zTXt`, `tIME`) from a PNG byte stream.
pub fn strip_png_metadata(data: &[u8]) -> Option<Vec<u8>> {
    const PNG_SIG: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    if data.len() < 8 || data[..8] != PNG_SIG {
        return None;
    }
    let mut out = Vec::with_capacity(data.len());
    out.extend_from_slice(&PNG_SIG);
    let mut i = 8usize;
    while i + 12 <= data.len() {
        let len = u32::from_be_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as usize;
        let chunk_end = i.checked_add(12)?.checked_add(len)?;
        if chunk_end > data.len() {
            return None;
        }
        let ctype = &data[i + 4..i + 8];
        let strip_this = matches!(ctype, b"eXIf" | b"tEXt" | b"iTXt" | b"zTXt" | b"tIME");
        if !strip_this {
            out.extend_from_slice(&data[i..chunk_end]);
        }
        i = chunk_end;
        if ctype == b"IEND" {
            break;
        }
    }
    Some(out)
}

pub fn is_supported_image_ext(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "bmp" | "gif" | "tif" | "tiff" | "webp"
    )
}

/// Strips EXIF/metadata from an image file and writes a clean copy into `%TEMP%\AetherPocket\`.
pub fn strip_image_metadata_to_temp(src: &Path) -> Option<PathBuf> {
    if !is_supported_image_ext(src) || !src.is_file() {
        return None;
    }
    let stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("image");
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "png".to_string());
    let stamp = unix_millis_stamp();

    if let Ok(raw) = fs::read(src) {
        if matches!(ext.as_str(), "jpg" | "jpeg") {
            if let Some(clean) = strip_jpeg_metadata(&raw) {
                let out = pocket_temp_dir().join(format!("{}_clean_{}.jpg", stem, stamp));
                if fs::write(&out, clean).is_ok() {
                    return Some(out);
                }
            }
        } else if ext == "png" {
            if let Some(clean) = strip_png_metadata(&raw) {
                let out = pocket_temp_dir().join(format!("{}_clean_{}.png", stem, stamp));
                if fs::write(&out, clean).is_ok() {
                    return Some(out);
                }
            }
        }
    }

    // Fallback for WebP/BMP/TIFF: re-encode pixel data cleanly (strips all metadata)
    let bmp = load_image_any(src)?;
    let out = pocket_temp_dir().join(format!("{}_clean_{}.png", stem, stamp));
    if bmp.save_png(&out) {
        Some(out)
    } else {
        None
    }
}

// ============================================================================
// 3. Compressed JPEG Converter (`PNG` / `WebP` / `BMP` / `JPG` -> compressed `.jpg`)
// ============================================================================

fn load_image_any(src: &Path) -> Option<Bitmap> {
    if let Some(b) = Bitmap::from_file(src) {
        return Some(b);
    }
    // WebP / HEIC / modern format fallback via Windows Shell / WinRT decoder in preview service
    let bytes = fs::read(src).ok()?;
    Bitmap::from_bytes(&bytes)
}

/// Converts and compresses an image (`PNG`/`WebP`/`BMP`/`JPG`) to JPEG (`quality` 1..=100)
/// inside `%TEMP%\AetherPocket\` (also removes EXIF metadata).
pub fn convert_image_to_jpeg_temp(src: &Path, quality: u32) -> Option<PathBuf> {
    if !is_supported_image_ext(src) || !src.is_file() {
        return None;
    }
    let bmp = load_image_any(src)?;
    let stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("image");
    let out = pocket_temp_dir().join(format!("{}_{}.jpg", stem, unix_millis_stamp()));
    if bmp.save_jpeg_quality(&out, quality.clamp(30, 98)) || bmp.save_jpeg(&out) {
        Some(out)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::preview::zip_deflate::{
        zip_extract_entry_from_file_with_entries, zip_list_entries_from_file,
    };

    #[test]
    fn pack_files_to_zip_creates_valid_utf8_archive_readable_by_zip_reader() {
        let dir = std::env::temp_dir().join(format!("aether_zip_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::create_dir_all(&dir);
        let f1 = dir.join("привіт.txt");
        let f2 = dir.join("notes.md");
        fs::write(&f1, b"Hello Aether Pocket!").unwrap();
        fs::write(&f2, b"# Test").unwrap();

        let out_zip = dir.join("bundle.zip");
        let packed = pack_files_to_zip(&[f1, f2], &out_zip).expect("ZIP pack failed");
        assert_eq!(packed, 2);

        let entries = zip_list_entries_from_file(&out_zip).expect("ZIP list failed");
        assert_eq!(entries.len(), 2);
        let payload = zip_extract_entry_from_file_with_entries(&out_zip, &entries, "привіт.txt")
            .expect("Read entry failed");
        assert_eq!(payload, b"Hello Aether Pocket!");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn strip_jpeg_metadata_removes_app1_exif_and_com_while_keeping_scan() {
        // Minimal synthetic JPEG: SOI + APP0(JFIF) + APP1(Exif) + COM + SOS + payload + EOI
        let mut jpg = Vec::new();
        jpg.extend_from_slice(&[0xFF, 0xD8]); // SOI
        jpg.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x04, 0x01, 0x02]); // APP0 keep
        jpg.extend_from_slice(&[0xFF, 0xE1, 0x00, 0x08, b'E', b'x', b'i', b'f', 0, 0]); // APP1 strip
        jpg.extend_from_slice(&[0xFF, 0xFE, 0x00, 0x06, b'G', b'P', b'S', b'!']); // COM strip
        jpg.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x02, 0x11, 0x22, 0xFF, 0xD9]); // SOS + data + EOI

        let clean = strip_jpeg_metadata(&jpg).expect("strip_jpeg_metadata failed");
        assert!(!clean.windows(4).any(|w| w == b"Exif"));
        assert!(!clean.windows(4).any(|w| w == b"GPS!"));
        // SOI, APP0, SOS+EOI preserved
        assert_eq!(&clean[0..2], &[0xFF, 0xD8]);
        assert!(clean.windows(2).any(|w| w == [0xFF, 0xE0]));
        assert!(clean.windows(2).any(|w| w == [0xFF, 0xDA]));
        assert_eq!(&clean[clean.len() - 2..], &[0xFF, 0xD9]);
    }

    #[test]
    fn strip_png_metadata_removes_exif_and_text_chunks_while_keeping_ihdr_idat_iend() {
        fn make_chunk(ctype: &[u8; 4], data: &[u8]) -> Vec<u8> {
            let mut v = Vec::new();
            v.extend_from_slice(&(data.len() as u32).to_be_bytes());
            v.extend_from_slice(ctype);
            v.extend_from_slice(data);
            v.extend_from_slice(&[0, 0, 0, 0]); // dummy crc
            v
        }
        let mut png = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        png.extend_from_slice(&make_chunk(b"IHDR", &[0; 13]));
        png.extend_from_slice(&make_chunk(b"eXIf", b"GPS_SECRET"));
        png.extend_from_slice(&make_chunk(b"tEXt", b"Author\0User"));
        png.extend_from_slice(&make_chunk(b"IDAT", &[1, 2, 3, 4]));
        png.extend_from_slice(&make_chunk(b"IEND", &[]));

        let clean = strip_png_metadata(&png).expect("strip_png_metadata failed");
        assert!(!clean.windows(4).any(|w| w == b"eXIf"));
        assert!(!clean.windows(4).any(|w| w == b"tEXt"));
        assert!(clean.windows(4).any(|w| w == b"IHDR"));
        assert!(clean.windows(4).any(|w| w == b"IDAT"));
        assert!(clean.windows(4).any(|w| w == b"IEND"));
    }
}
