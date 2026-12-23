//! Plain text, source code (UTF-8 / UTF-16 / Windows-1251), and RTF preview providers.

use std::io::Read;
use std::path::{Path, PathBuf};

use crate::i18n::Lang;
use crate::services::preview::{file_subtitle, PreviewContent, PreviewProvider};

pub fn is_known_text_ext(ext: &str) -> bool {
    matches!(
        ext,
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
    )
}

pub fn decode_win1251(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        out.push(win1251_byte_to_char(b));
    }
    out
}

pub fn win1251_byte_to_char(b: u8) -> char {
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

pub fn wrap_paragraph(para: &str, max_chars: usize, out: &mut Vec<String>) {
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

pub fn read_text_preview(path: &Path, force_text: bool) -> Option<(Vec<String>, bool)> {
    let mut file = std::fs::File::open(path).ok()?;
    let meta_len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let max_read = 256 * 1024usize;
    let mut raw = vec![0u8; (meta_len as usize).min(max_read)];
    let n = file.read(&mut raw).ok()?;
    raw.truncate(n);

    if raw.is_empty() {
        let lang = crate::suite_ipc::SuiteConfig::load().lang();
        return if force_text {
            Some((
                vec![crate::i18n::tr(lang, "(Порожній файл)", "(Empty file)").to_string()],
                false,
            ))
        } else {
            None
        };
    }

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

pub fn extract_rtf_lines(data: &[u8]) -> Vec<String> {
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
                                        let code =
                                            if n < 0 { (n + 65536) as u32 } else { n as u32 };
                                        if let Some(ch) = char::from_u32(code) {
                                            cur.push(ch);
                                        }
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

pub struct RtfPreviewProvider;

impl PreviewProvider for RtfPreviewProvider {
    fn id(&self) -> &'static str {
        "rtf"
    }

    fn supports(&self, path: &Path, ext: &str) -> bool {
        !path.is_dir() && ext == "rtf"
    }

    fn build(&self, path: &Path, _lang: Lang) -> Option<(String, PreviewContent)> {
        let file_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        if file_size > 4 * 1024 * 1024 {
            return None;
        }
        let data = std::fs::read(path).ok()?;
        let lines = extract_rtf_lines(&data);
        if lines.is_empty() {
            return None;
        }
        Some((
            file_subtitle(path, "rtf", file_size),
            PreviewContent::DocumentText {
                lines,
                badge: "RTF".to_string(),
                alt_images: Vec::new(),
                archive_path: PathBuf::new(),
            },
        ))
    }
}

pub struct TextCodePreviewProvider;

impl PreviewProvider for TextCodePreviewProvider {
    fn id(&self) -> &'static str {
        "text_code"
    }

    fn supports(&self, path: &Path, ext: &str) -> bool {
        if path.is_dir() {
            return false;
        }
        // Supports known text extensions directly, and also participates in auto-sniffing
        // for unknown extensions via `build()` returning `None` when binary.
        is_known_text_ext(ext) || !matches!(ext, "exe" | "dll" | "pdf" | "zip")
    }

    fn build(&self, path: &Path, _lang: Lang) -> Option<(String, PreviewContent)> {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let file_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let (lines, truncated) = read_text_preview(path, is_known_text_ext(&ext))?;
        Some((
            file_subtitle(path, &ext, file_size),
            PreviewContent::CodeText { lines, truncated },
        ))
    }
}
