//! Fast application & file search backend for Aether Spotlight (`Alt + Space`).
//!
//! - Optionally loads Voidtools **Everything SDK** (`Everything64.dll` / `Everything32.dll`)
//!   at runtime (`LoadLibraryW`) for instantaneous whole-disk search when Everything is running.
//! - Falls back seamlessly to a built-in zero-dependency index of Start Menu apps, Desktop,
//!   Downloads, Documents, Pictures, and Videos with fuzzy + prefix relevance scoring.

#![allow(non_snake_case, non_camel_case_types)]

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::BOOL;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

use crate::win_utils::{exe_dir, from_wide_nul, to_wide, user_desktop_dir};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpotlightKind {
    App,
    File,
    Folder,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpotlightItem {
    pub name: String,
    pub path: PathBuf,
    pub kind: SpotlightKind,
    pub subtitle: String,
    pub score: i32,
}

// ============================================================================
// 1. Optional Voidtools Everything SDK Dynamic Integration (`Everything64.dll`)
// ============================================================================

type EvSetSearchFn = unsafe extern "system" fn(*const u16);
type EvSetMaxFn = unsafe extern "system" fn(u32);
type EvQueryFn = unsafe extern "system" fn(BOOL) -> BOOL;
type EvGetNumResultsFn = unsafe extern "system" fn() -> u32;
type EvGetResultFullPathNameFn = unsafe extern "system" fn(u32, *mut u16, u32);

#[derive(Clone, Copy)]
struct EverythingApi {
    set_search: EvSetSearchFn,
    set_max: EvSetMaxFn,
    run_query: EvQueryFn,
    get_num: EvGetNumResultsFn,
    get_path: EvGetResultFullPathNameFn,
}

fn everything_api() -> Option<&'static (EverythingApi, std::sync::Mutex<()>)> {
    static CACHE: std::sync::OnceLock<Option<(EverythingApi, std::sync::Mutex<()>)>> =
        std::sync::OnceLock::new();
    CACHE
        .get_or_init(|| unsafe {
            let candidates = [
                exe_dir().join("Everything64.dll"),
                PathBuf::from("Everything64.dll"),
                PathBuf::from(r"C:\Program Files\Everything\Everything64.dll"),
                PathBuf::from(r"C:\Program Files (x86)\Everything\Everything32.dll"),
            ];
            let mut hmod = None;
            for c in &candidates {
                let w = to_wide(&c.to_string_lossy());
                if let Ok(m) = LoadLibraryW(PCWSTR(w.as_ptr())) {
                    hmod = Some(m);
                    break;
                }
            }
            let hmod = hmod?;
            let p_set = GetProcAddress(hmod, PCSTR(b"Everything_SetSearchW\0".as_ptr()))?;
            let p_max = GetProcAddress(hmod, PCSTR(b"Everything_SetMax\0".as_ptr()))?;
            let p_query = GetProcAddress(hmod, PCSTR(b"Everything_QueryW\0".as_ptr()))?;
            let p_num = GetProcAddress(hmod, PCSTR(b"Everything_GetNumResults\0".as_ptr()))?;
            let p_path =
                GetProcAddress(hmod, PCSTR(b"Everything_GetResultFullPathNameW\0".as_ptr()))?;
            Some((
                EverythingApi {
                    set_search: std::mem::transmute(p_set),
                    set_max: std::mem::transmute(p_max),
                    run_query: std::mem::transmute(p_query),
                    get_num: std::mem::transmute(p_num),
                    get_path: std::mem::transmute(p_path),
                },
                std::sync::Mutex::new(()),
            ))
        })
        .as_ref()
}

/// Queries a running Voidtools Everything instance if `Everything64.dll` is available
/// next to `AetherSuite.exe`, in `PATH`, or in `C:\Program Files\Everything\`.
pub fn try_query_everything_sdk(query: &str, max_results: usize) -> Option<Vec<SpotlightItem>> {
    let q = query.trim();
    if q.len() < 2 {
        return None;
    }
    let (api, lock) = everything_api()?;
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());

    unsafe {
        let qw = to_wide(q);
        (api.set_search)(qw.as_ptr());
        (api.set_max)(max_results as u32);
        if !(api.run_query)(BOOL(1)).as_bool() {
            return None;
        }
        let count = ((api.get_num)() as usize).min(max_results);
        if count == 0 {
            return Some(Vec::new());
        }
        let mut out = Vec::with_capacity(count);
        let mut buf = vec![0u16; 1024];
        for i in 0..count {
            buf[0] = 0;
            (api.get_path)(i as u32, buf.as_mut_ptr(), buf.len() as u32);
            let full = from_wide_nul(&buf);
            if full.is_empty() {
                continue;
            }
            let p = PathBuf::from(&full);
            let kind = classify_spotlight_kind(&p);
            let name = display_stem(&p, kind);
            let subtitle = parent_short(&p);
            out.push(SpotlightItem {
                name,
                path: p,
                kind,
                subtitle,
                score: 500 - (i as i32),
            });
        }
        Some(out)
    }
}

// ============================================================================
// 2. Built-in Zero-Dependency Local Index (Start Menu + User Folders)
// ============================================================================

fn classify_spotlight_kind(path: &Path) -> SpotlightKind {
    if path.is_dir() {
        return SpotlightKind::Folder;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if matches!(ext.as_str(), "lnk" | "exe" | "appref-ms" | "msc" | "cpl") {
        SpotlightKind::App
    } else {
        SpotlightKind::File
    }
}

fn display_stem(path: &Path, kind: SpotlightKind) -> String {
    if kind == SpotlightKind::App {
        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
            return stem.to_string();
        }
    }
    path.file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_string()
}

fn parent_short(path: &Path) -> String {
    path.parent()
        .and_then(|p| p.to_str())
        .map(|s| {
            if let Ok(profile) = std::env::var("USERPROFILE") {
                if let Some(rest) = s.strip_prefix(&profile) {
                    return format!("~{}", rest);
                }
            }
            s.to_string()
        })
        .unwrap_or_default()
}

fn walk_dir_limited(
    dir: &Path,
    depth: usize,
    apps_only: bool,
    out: &mut Vec<SpotlightItem>,
    seen: &mut HashSet<String>,
    cap: usize,
) {
    if out.len() >= cap || !dir.is_dir() {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for ent in rd.flatten() {
        if out.len() >= cap {
            break;
        }
        let p = ent.path();
        let fname = ent.file_name().to_string_lossy().to_string();
        if fname.starts_with('.') || fname.eq_ignore_ascii_case("desktop.ini") {
            continue;
        }
        if p.is_dir() {
            if depth > 0 {
                walk_dir_limited(&p, depth - 1, apps_only, out, seen, cap);
            }
            if !apps_only {
                let key = p.to_string_lossy().to_ascii_lowercase();
                if seen.insert(key) {
                    out.push(SpotlightItem {
                        name: fname,
                        subtitle: parent_short(&p),
                        kind: SpotlightKind::Folder,
                        path: p,
                        score: 0,
                    });
                }
            }
        } else {
            let kind = classify_spotlight_kind(&p);
            if apps_only && kind != SpotlightKind::App {
                continue;
            }
            // Skip uninstallers in Start Menu clutter
            if apps_only && fname.to_ascii_lowercase().contains("uninstall") {
                continue;
            }
            let key = p.to_string_lossy().to_ascii_lowercase();
            if seen.insert(key) {
                let name = display_stem(&p, kind);
                out.push(SpotlightItem {
                    name,
                    subtitle: parent_short(&p),
                    kind,
                    path: p,
                    score: 0,
                });
            }
        }
    }
}

pub struct LocalSearchIndex {
    entries: Vec<SpotlightItem>,
}

impl LocalSearchIndex {
    pub fn build() -> Self {
        let mut entries = Vec::with_capacity(512);
        let mut seen = HashSet::with_capacity(512);

        // 1. Start Menu shortcuts (Apps)
        if let Ok(appdata) = std::env::var("APPDATA") {
            let p = PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu\Programs");
            walk_dir_limited(&p, 3, true, &mut entries, &mut seen, 900);
        }
        if let Ok(progdata) = std::env::var("PROGRAMDATA") {
            let p = PathBuf::from(progdata).join(r"Microsoft\Windows\Start Menu\Programs");
            walk_dir_limited(&p, 3, true, &mut entries, &mut seen, 1600);
        }

        // 2. Desktop, Downloads, Documents, Pictures, Videos
        if let Some(desk) = user_desktop_dir() {
            walk_dir_limited(&desk, 1, false, &mut entries, &mut seen, 1900);
        }
        if let Ok(profile) = std::env::var("USERPROFILE") {
            let base = PathBuf::from(profile);
            for sub in ["Downloads", "Documents", "Pictures", "Videos"] {
                walk_dir_limited(&base.join(sub), 2, false, &mut entries, &mut seen, 2800);
            }
        }

        Self { entries }
    }

    pub fn from_entries(entries: Vec<SpotlightItem>) -> Self {
        Self { entries }
    }

    /// Searches local index and merges optional Everything SDK results when available.
    pub fn search(&self, query: &str, limit: usize, use_everything: bool) -> Vec<SpotlightItem> {
        let q = query.trim();
        if q.is_empty() {
            // Show top pinned/recent apps first when query is empty
            let mut apps: Vec<SpotlightItem> = self
                .entries
                .iter()
                .filter(|e| e.kind == SpotlightKind::App)
                .take(limit)
                .cloned()
                .collect();
            if apps.len() < limit {
                for e in &self.entries {
                    if apps.len() >= limit {
                        break;
                    }
                    if e.kind != SpotlightKind::App {
                        apps.push(e.clone());
                    }
                }
            }
            return apps;
        }

        let mut results: Vec<SpotlightItem> = search_entries(&self.entries, q, limit * 2);

        if use_everything {
            if let Some(ev_items) = try_query_everything_sdk(q, limit) {
                let mut seen: HashSet<String> = results
                    .iter()
                    .map(|r| r.path.to_string_lossy().to_ascii_lowercase())
                    .collect();
                for item in ev_items {
                    let key = item.path.to_string_lossy().to_ascii_lowercase();
                    if seen.insert(key) {
                        results.push(item);
                    }
                }
            }
        }

        results.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.name.cmp(&b.name)));
        results.truncate(limit);
        results
    }
}

/// Pure relevance scorer (100% unit-testable):
/// Exact match > Prefix match > Word-start match > Substring match > Ordered fuzzy subsequence.
pub fn score_match(query_lower: &str, name: &str, subtitle: &str, kind: SpotlightKind) -> Option<i32> {
    if query_lower.is_empty() {
        return Some(0);
    }
    let nl = name.to_lowercase();
    let app_bonus = if kind == SpotlightKind::App { 25 } else { 0 };

    if nl == query_lower {
        return Some(1000 + app_bonus);
    }
    if nl.starts_with(query_lower) {
        return Some(850 - (nl.len() as i32).min(60) + app_bonus);
    }
    // Word boundary match (e.g. "code" matching "Visual Studio Code")
    if nl
        .split([' ', '-', '_', '.'])
        .any(|w| w.starts_with(query_lower))
    {
        return Some(720 - (nl.len() as i32).min(60) + app_bonus);
    }
    if let Some(pos) = nl.find(query_lower) {
        return Some(560 - (pos as i32 * 4).min(120) + app_bonus);
    }

    // Subsequence fuzzy match on name
    let mut qi = query_lower.chars();
    let mut cur = qi.next();
    let mut matched = 0i32;
    for ch in nl.chars() {
        if let Some(target) = cur {
            if ch == target {
                matched += 1;
                cur = qi.next();
                if cur.is_none() {
                    break;
                }
            }
        }
    }
    if cur.is_none() && matched >= 2 {
        return Some(320 + matched * 6 - (nl.len() as i32).min(60) + app_bonus);
    }

    // Fallback: match in folder path subtitle
    if query_lower.len() >= 3 && subtitle.to_lowercase().contains(query_lower) {
        return Some(200);
    }

    None
}

pub fn search_entries(entries: &[SpotlightItem], query: &str, limit: usize) -> Vec<SpotlightItem> {
    let ql = query.trim().to_lowercase();
    let mut scored: Vec<SpotlightItem> = entries
        .iter()
        .filter_map(|e| {
            let sc = score_match(&ql, &e.name, &e.subtitle, e.kind)?;
            let mut clone = e.clone();
            clone.score = sc;
            Some(clone)
        })
        .collect();
    scored.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.name.cmp(&b.name)));
    scored.truncate(limit);
    scored
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scores_prefix_and_word_boundary_above_fuzzy_and_subtitle() {
        let items = vec![
            SpotlightItem {
                name: "readme.md".into(),
                path: PathBuf::from(r"C:\Users\dev\code\readme.md"),
                kind: SpotlightKind::File,
                subtitle: r"~\code".into(),
                score: 0,
            },
            SpotlightItem {
                name: "Visual Studio Code".into(),
                path: PathBuf::from(r"C:\Apps\VSCode.lnk"),
                kind: SpotlightKind::App,
                subtitle: "Start Menu".into(),
                score: 0,
            },
            SpotlightItem {
                name: "CodeRunner".into(),
                path: PathBuf::from(r"C:\Apps\CodeRunner.exe"),
                kind: SpotlightKind::App,
                subtitle: "Apps".into(),
                score: 0,
            },
        ];

        let hits = search_entries(&items, "code", 10);
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0].name, "CodeRunner");
        assert_eq!(hits[1].name, "Visual Studio Code");
        assert_eq!(hits[2].name, "readme.md");
    }

    #[test]
    fn fuzzy_subsequence_matches_abbreviated_app_names() {
        let sc = score_match("vsc", "Visual Studio Code", "Apps", SpotlightKind::App);
        assert!(sc.is_some());
        assert!(score_match("zzz", "Visual Studio Code", "Apps", SpotlightKind::App).is_none());
    }
}
