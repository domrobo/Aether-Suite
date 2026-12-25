//! Pure-Rust seek-based ZIP Central Directory reader + RFC 1951 DEFLATE decompressor.
//! Also provides `ZipArchiveProvider` for archive listing in Quick Look.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::gdip::Bitmap;
use crate::i18n::{tr, Lang};
use crate::services::preview::{format_size, FolderEntry, PreviewContent, PreviewProvider};

pub struct ZipEntryMeta {
    pub name: String,
    pub is_dir: bool,
    pub method: u16,
    pub crc32: u32,
    pub compressed_size: u32,
    pub uncompressed_size: u32,
    pub local_header_offset: u32,
}

fn read_u16_le(data: &[u8], off: usize) -> Option<u16> {
    let b = data.get(off..off + 2)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

fn read_u32_le(data: &[u8], off: usize) -> Option<u32> {
    let b = data.get(off..off + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

pub fn zip_list_entries_from_file(path: &Path) -> Option<Vec<ZipEntryMeta>> {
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
        let crc32 = read_u32_le(&cd, pos + 16)?;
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
            crc32,
            compressed_size,
            uncompressed_size,
            local_header_offset,
        });
        pos += 46 + name_len + extra_len + comment_len;
    }
    Some(out)
}

fn read_zip_entry_compressed(
    path: &Path,
    entry: &ZipEntryMeta,
    max_compressed: usize,
) -> Option<Vec<u8>> {
    if (entry.compressed_size as usize) > max_compressed {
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
    Some(comp)
}

pub fn zip_extract_entry_from_file_with_entries(
    path: &Path,
    entries: &[ZipEntryMeta],
    target: &str,
) -> Option<Vec<u8>> {
    let entry = entries
        .iter()
        .find(|e| e.name.eq_ignore_ascii_case(target))?;
    let comp = read_zip_entry_compressed(path, entry, 24 * 1024 * 1024)?;
    match entry.method {
        0 => Some(comp),
        8 => inflate_raw(&comp, (entry.uncompressed_size as usize).min(6 * 1024 * 1024)),
        _ => None,
    }
}

/// Strictly extracts and verifies a ZIP entry without Quick Look's 6 MiB preview truncation.
/// Validates both exact `uncompressed_size` and IEEE `CRC-32` against the Central Directory.
pub fn zip_extract_entry_verified(
    path: &Path,
    entries: &[ZipEntryMeta],
    target: &str,
    max_uncompressed: usize,
) -> Option<Vec<u8>> {
    let entry = entries
        .iter()
        .find(|e| e.name.eq_ignore_ascii_case(target))?;
    let expected_size = entry.uncompressed_size as usize;
    if expected_size > max_uncompressed {
        return None;
    }
    let comp = read_zip_entry_compressed(path, entry, max_uncompressed.saturating_add(65_536))?;
    match entry.method {
        0 => {
            if comp.len() != expected_size
                || crate::win_utils::crc32_ieee(&comp) != entry.crc32
            {
                return None;
            }
            Some(comp)
        }
        8 => inflate_raw_exact(&comp, expected_size, entry.crc32, max_uncompressed),
        _ => None,
    }
}

pub fn zip_extract_entry_from_file(path: &Path, target: &str) -> Option<Vec<u8>> {
    let entries = zip_list_entries_from_file(path)?;
    zip_extract_entry_from_file_with_entries(path, &entries, target)
}

pub fn extract_zip_image_bytes(archive_path: &Path, entry_name: &str) -> Option<Vec<u8>> {
    zip_extract_entry_from_file(archive_path, entry_name)
}

pub fn load_zip_image_bitmap(archive_path: &Path, entry_name: &str) -> Option<Bitmap> {
    let bytes = extract_zip_image_bytes(archive_path, entry_name)?;
    Bitmap::from_bytes_scaled(&bytes, 1024).map(|(b, _, _)| b)
}

pub struct ZipArchiveProvider;

impl PreviewProvider for ZipArchiveProvider {
    fn id(&self) -> &'static str {
        "zip_archive"
    }

    fn supports(&self, path: &Path, ext: &str) -> bool {
        !path.is_dir() && matches!(ext, "zip" | "epub" | "apk" | "vsix" | "whl")
    }

    fn build(&self, path: &Path, lang: Lang) -> Option<(String, PreviewContent)> {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("zip")
            .to_ascii_lowercase();
        let file_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let size_str = format_size(file_size);
        let mut z_entries = zip_list_entries_from_file(path)?;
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
        Some((
            sub,
            PreviewContent::FolderList {
                entries,
                total_count,
                is_archive: true,
            },
        ))
    }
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

/// Quick Look preview decompressor (caps output at 6 MiB for fast text/XML inspection).
pub fn inflate_raw(input: &[u8], hint_cap: usize) -> Option<Vec<u8>> {
    const PREVIEW_MAX_OUT: usize = 6 * 1024 * 1024;
    inflate_raw_inner(input, hint_cap, PREVIEW_MAX_OUT, true)
}

/// Exact, non-truncating DEFLATE decompressor that verifies exact output length and IEEE CRC-32.
pub fn inflate_raw_exact(
    input: &[u8],
    expected_size: usize,
    expected_crc32: u32,
    max_limit: usize,
) -> Option<Vec<u8>> {
    if expected_size > max_limit {
        return None;
    }
    let out = inflate_raw_inner(input, expected_size, expected_size, false)?;
    if out.len() != expected_size || crate::win_utils::crc32_ieee(&out) != expected_crc32 {
        return None;
    }
    Some(out)
}

fn inflate_raw_inner(
    input: &[u8],
    hint_cap: usize,
    max_out: usize,
    allow_truncate: bool,
) -> Option<Vec<u8>> {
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
    let mut out = Vec::with_capacity(hint_cap.min(max_out));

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
                if out.len() + len > max_out {
                    if allow_truncate {
                        let remain = max_out.saturating_sub(out.len());
                        br.read_aligned_bytes(remain, &mut out)?;
                        return Some(out);
                    }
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
                    for &slot in CL_ORDER.iter().take(hclen) {
                        cl_lens[slot] = br.read_bits(3)? as u8;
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
                        if out.len() >= max_out {
                            return if allow_truncate { Some(out) } else { None };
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
                            if out.len() >= max_out {
                                return if allow_truncate { Some(out) } else { None };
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

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_stored_deflate_stream(payload: &[u8]) -> Vec<u8> {
        let mut stream = Vec::with_capacity(payload.len() + (payload.len() / 65535 + 1) * 5);
        let chunks: Vec<&[u8]> = if payload.is_empty() {
            vec![&[][..]]
        } else {
            payload.chunks(65_535).collect()
        };
        for (idx, chunk) in chunks.iter().enumerate() {
            let is_last = idx + 1 == chunks.len();
            stream.push(if is_last { 0x01 } else { 0x00 }); // BFINAL + BTYPE=00 (stored)
            let len = chunk.len() as u16;
            let nlen = !len;
            stream.extend_from_slice(&len.to_le_bytes());
            stream.extend_from_slice(&nlen.to_le_bytes());
            stream.extend_from_slice(chunk);
        }
        stream
    }

    #[test]
    fn inflate_raw_exact_decompresses_above_6mib_and_verifies_crc32() {
        // 7 MiB > 6 MiB preview limit
        let size = 7 * 1024 * 1024 + 321;
        let mut payload = vec![0u8; size];
        for (i, b) in payload.iter_mut().enumerate() {
            *b = ((i * 31 + 17) & 0xFF) as u8;
        }
        let crc = crate::win_utils::crc32_ieee(&payload);
        let deflate = encode_stored_deflate_stream(&payload);

        // Preview decompressor caps at 6 MiB:
        let preview = inflate_raw(&deflate, size).expect("preview ok");
        assert_eq!(preview.len(), 6 * 1024 * 1024);

        // Exact decompressor extracts full 7 MiB and validates CRC-32:
        let exact =
            inflate_raw_exact(&deflate, size, crc, 16 * 1024 * 1024).expect("exact 7 MiB ok");
        assert_eq!(exact.len(), size);
        assert_eq!(exact, payload);

        // Corrupted CRC-32 must be rejected:
        assert!(inflate_raw_exact(&deflate, size, crc ^ 1, 16 * 1024 * 1024).is_none());
        // Wrong expected size must be rejected:
        assert!(inflate_raw_exact(&deflate, size - 1, crc, 16 * 1024 * 1024).is_none());
    }
}
