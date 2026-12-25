//! Extensible Quick Look Preview Engine (SOLID — Open/Closed via `PreviewProvider` + `PreviewRegistry`).
//! Zero external crates: modular providers for folders, images, PDF, Office (DOCX/XLSX/PPTX/ODT),
//! ZIP/DEFLATE archives, RTF, UTF-8/UTF-16/Win-1251 text/code, Shell thumbnails, and binary hex dumps.

pub mod filesystem;
pub mod office;
pub mod pdf;
pub mod text_code;
pub mod zip_deflate;

use std::collections::VecDeque;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::gdip::Bitmap;
use crate::i18n::{tr, Lang};

pub use self::filesystem::{
    extract_shell_icon, extract_shell_thumbnail, read_folder_entries, resolve_lnk_target,
    BinaryHexPreviewProvider, FolderPreviewProvider, ImagePreviewProvider,
    ModernImagePreviewProvider, ShellThumbnailFallbackProvider,
};
pub use self::office::OfficePreviewProvider;
pub use self::pdf::{render_pdf_page, render_pdf_page_bytes, PdfPreviewProvider};
pub use self::text_code::{RtfPreviewProvider, TextCodePreviewProvider};
pub use self::zip_deflate::{
    extract_zip_image_bytes, load_zip_image_bitmap, ZipArchiveProvider,
};

#[derive(Clone)]
pub struct FolderEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub ext: String,
    pub is_program: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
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

/// Open/Closed extension point: new Quick Look formats are added by registering a `PreviewProvider`.
pub trait PreviewProvider: Send + Sync {
    fn id(&self) -> &'static str;
    fn supports(&self, path: &Path, ext: &str) -> bool;
    fn build(&self, path: &Path, lang: Lang) -> Option<(String, PreviewContent)>;
}

/// Ordered registry of `PreviewProvider`s with graceful fallback to metadata card.
pub struct PreviewRegistry {
    providers: Vec<Box<dyn PreviewProvider>>,
}

impl Default for PreviewRegistry {
    fn default() -> Self {
        Self::with_default_providers()
    }
}

impl PreviewRegistry {
    pub fn empty() -> Self {
        Self {
            providers: Vec::new(),
        }
    }

    pub fn with_default_providers() -> Self {
        let mut reg = Self::empty();
        reg.register(Box::new(FolderPreviewProvider));
        reg.register(Box::new(ImagePreviewProvider));
        reg.register(Box::new(ModernImagePreviewProvider));
        reg.register(Box::new(PdfPreviewProvider));
        reg.register(Box::new(OfficePreviewProvider));
        reg.register(Box::new(ZipArchiveProvider));
        reg.register(Box::new(RtfPreviewProvider));
        reg.register(Box::new(TextCodePreviewProvider));
        reg.register(Box::new(ShellThumbnailFallbackProvider));
        reg.register(Box::new(BinaryHexPreviewProvider));
        reg
    }

    pub fn register(&mut self, provider: Box<dyn PreviewProvider>) {
        self.providers.push(provider);
    }

    pub fn register_front(&mut self, provider: Box<dyn PreviewProvider>) {
        self.providers.insert(0, provider);
    }

    /// Returns the ID of the first registered provider declaring support for `path`.
    pub fn first_matching_provider_id(&self, path: &Path) -> Option<&'static str> {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        self.providers
            .iter()
            .find(|p| p.supports(path, &ext))
            .map(|p| p.id())
    }

    pub fn build(&self, path: &Path, lang: Lang) -> (String, PreviewContent) {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        for provider in &self.providers {
            if provider.supports(path, &ext) {
                if let Some(built) = provider.build(path, lang) {
                    return built;
                }
            }
        }

        let file_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let size_str = format_size(file_size);
        let subtitle = file_subtitle(path, &ext, file_size);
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
}

static DEFAULT_REGISTRY: OnceLock<PreviewRegistry> = OnceLock::new();

pub fn default_registry() -> &'static PreviewRegistry {
    DEFAULT_REGISTRY.get_or_init(PreviewRegistry::with_default_providers)
}

pub fn build_preview_for_path(path: &Path, lang: Lang) -> (String, PreviewContent) {
    default_registry().build(path, lang)
}

pub fn file_subtitle(_path: &Path, ext: &str, file_size: u64) -> String {
    let size_str = format_size(file_size);
    if ext.is_empty() {
        size_str
    } else {
        format!(".{}  •  {}", ext, size_str)
    }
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

// ============================================================================
// Asynchronous Quick Look Worker + Bounded LRU Page Cache + Next-Page Prefetch
// ============================================================================

pub struct SendPreview(pub PreviewContent);
unsafe impl Send for SendPreview {}

pub struct SendBitmap(pub Bitmap);
unsafe impl Send for SendBitmap {}

#[derive(Clone, PartialEq, Eq)]
struct PageCacheKey {
    path: PathBuf,
    key: String,
}

const PAGE_LRU_MAX_BYTES: usize = 12 * 1024 * 1024;

pub struct PageLruCache {
    cap: usize,
    total_bytes: usize,
    entries: VecDeque<(PageCacheKey, Vec<u8>)>,
}

impl PageLruCache {
    pub fn new(cap: usize) -> Self {
        Self {
            cap: cap.max(1),
            total_bytes: 0,
            entries: VecDeque::with_capacity(cap.max(1)),
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.total_bytes = 0;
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
            if let Some((_, old)) = self.entries.remove(pos) {
                self.total_bytes = self.total_bytes.saturating_sub(old.len());
            }
        }
        let add_len = bytes.len();
        if add_len > PAGE_LRU_MAX_BYTES {
            return;
        }
        while self.entries.len() >= self.cap
            || (!self.entries.is_empty()
                && self.total_bytes.saturating_add(add_len) > PAGE_LRU_MAX_BYTES)
        {
            if let Some((_, evicted)) = self.entries.pop_front() {
                self.total_bytes = self.total_bytes.saturating_sub(evicted.len());
            }
        }
        self.total_bytes = self.total_bytes.saturating_add(add_len);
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
    BuildSpotlightPath {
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
    ClearCache,
}

pub enum PreviewResult {
    Built {
        req_id: u64,
        path: PathBuf,
        subtitle: String,
        content: SendPreview,
    },
    SpotlightBuilt {
        req_id: u64,
        path: PathBuf,
        subtitle: String,
        app_icon: Option<SendBitmap>,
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
                let _com = crate::win_utils::ComInitGuard::init_mta();
                let mut lru = PageLruCache::new(3);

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
                        PreviewJob::BuildSpotlightPath { req_id, path, lang } => {
                            if req_reader.load(Ordering::Relaxed) != req_id {
                                continue;
                            }
                            let path_str = path.to_string_lossy().into_owned();
                            let (resolved_path, subtitle, icon, content) =
                                match classify_target(&path_str) {
                                    PreviewTarget::Program => {
                                        let ext = path
                                            .extension()
                                            .and_then(|e| e.to_str())
                                            .unwrap_or("")
                                            .to_ascii_lowercase();
                                        let lnk_target = if ext == "lnk" {
                                            resolve_lnk_target(&path)
                                        } else {
                                            None
                                        };
                                        let inspect_p =
                                            lnk_target.as_deref().unwrap_or(path.as_path());
                                        let icon = extract_shell_icon(inspect_p)
                                            .or_else(|| extract_shell_icon(&path));
                                        let size_opt =
                                            std::fs::metadata(inspect_p).map(|m| format_size(m.len())).ok();
                                        let app_lbl = tr(lang, "Програма", "Application");
                                        let subtitle = match (&size_opt, ext.is_empty()) {
                                            (Some(sz), false) => format!("{}  •  .{}  •  {}", app_lbl, ext, sz),
                                            (Some(sz), true) => format!("{}  •  {}", app_lbl, sz),
                                            (None, _) => app_lbl.to_string(),
                                        };
                                        let mut lines = Vec::with_capacity(4);
                                        if let Some(ref tp) = lnk_target {
                                            lines.push(format!("→ {}", tp.to_string_lossy()));
                                        }
                                        lines.push(format!(
                                            "{}: {}",
                                            tr(lang, "Шлях", "Path"),
                                            path_str
                                        ));
                                        if let Some(sz) = size_opt {
                                            lines.push(sz);
                                        }
                                        lines.push(
                                            tr(
                                                lang,
                                                "Натисни Enter, щоб відкрити",
                                                "Press Enter to open",
                                            )
                                            .to_string(),
                                        );
                                        (path, subtitle, icon, PreviewContent::Meta { lines })
                                    }
                                    PreviewTarget::Folder(p) | PreviewTarget::File(p) => {
                                        let (sub, content) = build_preview_for_path(&p, lang);
                                        let icon = if matches!(content, PreviewContent::Meta { .. }) {
                                            extract_shell_icon(&p)
                                        } else {
                                            None
                                        };
                                        (p, sub, icon, content)
                                    }
                                };
                            if req_reader.load(Ordering::Relaxed) != req_id {
                                continue;
                            }
                            post_res(PreviewResult::SpotlightBuilt {
                                req_id,
                                path: resolved_path,
                                subtitle,
                                app_icon: icon.map(SendBitmap),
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
                                if let Some((bmp, _, _)) = Bitmap::from_bytes_scaled(&bytes, 1024) {
                                    post_res(PreviewResult::ZipImageReady {
                                        req_id,
                                        img_index,
                                        bmp: SendBitmap(bmp),
                                    });
                                }
                            }
                        }
                        PreviewJob::ClearCache => {
                            lru.clear();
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
        if let Ok(mut q) = self.results.lock() {
            q.clear();
        }
    }

    pub fn clear_cache(&self) {
        let _ = self.tx.send(PreviewJob::ClearCache);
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

        assert_eq!(cache.get(&p, "p0"), Some(&[0u8][..]));

        cache.insert(p.clone(), "p3".into(), vec![3]);
        assert_eq!(cache.len(), 3);
        assert!(cache.get(&p, "p1").is_none());
        assert_eq!(cache.get(&p, "p0"), Some(&[0u8][..]));
        assert_eq!(cache.get(&p, "p2"), Some(&[2u8][..]));
        assert_eq!(cache.get(&p, "p3"), Some(&[3u8][..]));
    }

    #[test]
    fn registry_selects_expected_provider_for_each_format() {
        let reg = PreviewRegistry::with_default_providers();
        let temp_dir = std::env::temp_dir();

        assert_eq!(reg.first_matching_provider_id(&temp_dir), Some("folder"));
        assert_eq!(
            reg.first_matching_provider_id(Path::new("report.docx")),
            Some("office")
        );
        assert_eq!(
            reg.first_matching_provider_id(Path::new("manual.pdf")),
            Some("pdf")
        );
        assert_eq!(
            reg.first_matching_provider_id(Path::new("notes.txt")),
            Some("text_code")
        );
        assert_eq!(
            reg.first_matching_provider_id(Path::new("bundle.zip")),
            Some("zip_archive")
        );
        assert_eq!(
            reg.first_matching_provider_id(Path::new("photo.png")),
            Some("image")
        );
        assert_eq!(
            reg.first_matching_provider_id(Path::new("letter.rtf")),
            Some("rtf")
        );
    }

    #[test]
    fn classify_target_distinguishes_programs_files_and_folders() {
        let dir = std::env::temp_dir().join(format!(
            "aether_preview_classify_test_{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let txt = dir.join("readme.txt");
        let exe = dir.join("game.exe");
        let _ = std::fs::write(&txt, "hello world");
        let _ = std::fs::write(&exe, b"MZ");

        assert_eq!(classify_target(""), PreviewTarget::Program);
        assert_eq!(classify_target("::{645FF040-5081-101B-9F08-00AA002F954E}"), PreviewTarget::Program);
        assert_eq!(classify_target(&exe.to_string_lossy()), PreviewTarget::Program);
        assert_eq!(
            classify_target(&dir.to_string_lossy()),
            PreviewTarget::Folder(dir.clone())
        );
        assert_eq!(
            classify_target(&txt.to_string_lossy()),
            PreviewTarget::File(txt.clone())
        );

        let (_, content) = PreviewRegistry::with_default_providers().build(&txt, Lang::EnGb);
        match content {
            PreviewContent::CodeText { lines, .. } => {
                assert_eq!(lines, vec!["hello world".to_string()]);
            }
            _ => panic!("expected CodeText preview for .txt file"),
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    struct CustomMarkdownProvider;
    impl PreviewProvider for CustomMarkdownProvider {
        fn id(&self) -> &'static str {
            "custom_md"
        }
        fn supports(&self, path: &Path, ext: &str) -> bool {
            !path.is_dir() && ext == "customfmt"
        }
        fn build(&self, _path: &Path, _lang: Lang) -> Option<(String, PreviewContent)> {
            Some((
                "custom".into(),
                PreviewContent::Meta {
                    lines: vec!["handled-by-custom-provider".into()],
                },
            ))
        }
    }

    #[test]
    fn registry_is_open_for_extension_without_modifying_dispatch() {
        let mut reg = PreviewRegistry::with_default_providers();
        reg.register_front(Box::new(CustomMarkdownProvider));
        assert_eq!(
            reg.first_matching_provider_id(Path::new("demo.customfmt")),
            Some("custom_md")
        );
        let (sub, content) = reg.build(Path::new("demo.customfmt"), Lang::Uk);
        assert_eq!(sub, "custom");
        match content {
            PreviewContent::Meta { lines } => assert_eq!(lines, vec!["handled-by-custom-provider"]),
            _ => panic!("expected custom Meta preview"),
        }
    }
}
