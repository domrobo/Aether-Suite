//! Office Open XML & OpenDocument preview provider (DOCX / XLSX / PPTX / ODT / ODS / ODP).

use std::path::{Path, PathBuf};

use crate::gdip::Bitmap;
use crate::i18n::{tr, Lang};
use crate::services::preview::text_code::wrap_paragraph;
use crate::services::preview::zip_deflate::{
    zip_extract_entry_from_file, zip_extract_entry_from_file_with_entries,
    zip_list_entries_from_file,
};
use crate::services::preview::{file_subtitle, format_size, PreviewContent, PreviewProvider};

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
                        u32::from_str_radix(&ent[2..], 16)
                            .ok()
                            .and_then(char::from_u32)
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
    matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "bmp" | "gif" | "tif" | "tiff"
    )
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
                if let (Some(id), Some(target)) =
                    (parse_xml_attr(tag, "Id"), parse_xml_attr(tag, "Target"))
                {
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

fn build_docx_preview(path: &Path, size_str: &str, lang: Lang) -> Option<(String, PreviewContent)> {
    let entries = zip_list_entries_from_file(path)?;
    let xml_bytes = zip_extract_entry_from_file_with_entries(path, &entries, "word/document.xml")?;
    let xml = String::from_utf8_lossy(&xml_bytes);
    let (text_lines, rids) = parse_docx_xml_text_and_rids(&xml);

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

pub struct OfficePreviewProvider;

impl PreviewProvider for OfficePreviewProvider {
    fn id(&self) -> &'static str {
        "office"
    }

    fn supports(&self, path: &Path, ext: &str) -> bool {
        !path.is_dir() && matches!(ext, "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp")
    }

    fn build(&self, path: &Path, lang: Lang) -> Option<(String, PreviewContent)> {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let file_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let size_str = format_size(file_size);
        let subtitle = file_subtitle(path, &ext, file_size);

        match ext.as_str() {
            "docx" => build_docx_preview(path, &size_str, lang),
            "xlsx" => extract_xlsx_lines_from_file(path).map(|lines| {
                (
                    subtitle,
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
                    subtitle,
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
        }
    }
}
