//! Aether Spotlight (`AetherSuite.exe --module spotlight`, hotkey `Alt + Space`).
//!
//! Raycast / Spotlight-style Liquid Glass command palette rendered with Direct2D + DirectWrite:
//! - Instant search across installed apps (Start Menu) and user files (Desktop, Downloads, Documents,
//!   Pictures, Videos) with optional Voidtools Everything SDK acceleration (`Everything64.dll`).
//! - Built-in asynchronous **Fast Preview** split-pane (`Space` on empty query, `Ctrl+Space`, `F3`,
//!   `→`, or click `👁`) powered by `QuickLookWorker` for images, PDFs, Office docs (DOCX/XLSX/PPTX/ODT),
//!   ZIP archives, code/text files, interactive folder drill-down, and application cards.
//! - Keyboard-first workflow: `↑`/`↓` navigate, `Enter` launch/open, `Tab` or `Ctrl+P` (or click
//!   `+ Pocket`) sends the selected or previewed file straight into **Aether Pocket**.

use std::cell::RefCell;
use std::collections::HashSet;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, SetFocus, TrackMouseEvent, UnregisterHotKey,
    HOT_KEY_MODIFIERS, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_F3,
    VK_LEFT, VK_MENU, VK_NEXT, VK_P, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, LoadCursorW,
    PostMessageW, PostQuitMessage, RegisterClassW, SetCursor, SetForegroundWindow, SetWindowPos,
    ShowWindow, TranslateMessage, HWND_TOPMOST, IDC_ARROW, IDC_HAND, MSG, SWP_SHOWWINDOW, SW_HIDE,
    SW_SHOW, WM_ACTIVATE, WM_APP, WM_CHAR, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_HOTKEY,
    WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_SETCURSOR, WM_SYSCHAR, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::gdip::{Bitmap, Color, LayeredSurface, PointF, PointI, RectF, RectI};
use crate::i18n::{tr, Lang};
use crate::render::{draw_on_surface, Canvas, CanvasExt, TextAlign, TextStyle};
use crate::services::preview::{
    format_size, PreviewContent, PreviewJob, PreviewResult, QuickLookWorker,
};
use crate::services::share_prep::enqueue_pocket_inbox;
use crate::services::spotlight_search::{
    try_query_everything_sdk, LocalSearchIndex, SpotlightItem, SpotlightKind,
};
use crate::suite_ipc::{
    broadcast_msg, SuiteConfig, SuiteModule, ACT_MODULE_QUIT, ACT_POCKET_INGEST_INBOX,
    MSG_POCKET_ACTION, MSG_SPOTLIGHT_ACTION, MSG_SPOTLIGHT_RELOAD, MSG_SPOTLIGHT_TOGGLE,
    MSG_SUITE_CONFIG_RELOAD, MSG_SUITE_QUIT_ALL, MSG_THEME_SYNC, MUTEX_SPOTLIGHT,
};
use crate::theme::{load_active_theme, SuiteTheme};
use crate::win_utils::{
    acquire_single_instance, decode_wm_char_utf16, get_window_dpi_scale, register_window_message,
    resolve_target_monitor, scale, set_dpi_aware, shell_launch_item, to_wide, ComInitGuard,
    FrostedBackdrop,
};

const HOTKEY_ID: i32 = 9091;
const MOD_NOREPEAT: u32 = 0x4000;
const WA_INACTIVE: usize = 0;
const WM_APP_INDEX_READY: u32 = WM_APP + 70;
const WM_APP_EV_RESULTS: u32 = WM_APP + 71;
const WM_APP_PREVIEW_READY: u32 = WM_APP + 72;
const INDEX_REFRESH_INTERVAL: Duration = Duration::from_secs(60);
const MAX_COMPACT_RESULTS: usize = 7;
const MAX_SPLIT_RESULTS: usize = 9;

static TOGGLE_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static RELOAD_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static SUITE_RELOAD_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static ACTION_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static QUIT_ALL_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static THEME_SYNC_MSG_ATOMIC: AtomicU32 = AtomicU32::new(0);
static USE_HAND_ATOMIC: AtomicU32 = AtomicU32::new(0);

/// Interactive Fast Preview pane state inside Aether Spotlight.
struct SpotlightPreview {
    root_path: PathBuf,
    current_path: PathBuf,
    history: Vec<(PathBuf, String)>,
    title: String,
    subtitle: String,
    app_icon: Option<Bitmap>,
    content: PreviewContent,
    scroll: usize,
    hover_row: Option<usize>,
    /// 0=none, 1=Back, 2=Open, 3=Close, 4=PrevPage, 5=NextPage, 6=ToggleDocMode, 7=SendToPocket
    hover_btn: i32,
    pane_rect: RectI,
    back_btn_rect: RectI,
    pocket_btn_rect: RectI,
    open_btn_rect: RectI,
    close_btn_rect: RectI,
    prev_page_rect: RectI,
    next_page_rect: RectI,
    toggle_mode_rect: RectI,
    row_rects: Vec<(usize, RectI)>,
}

impl SpotlightPreview {
    fn loading(root_path: PathBuf, title: String, lang: Lang) -> Self {
        Self {
            current_path: root_path.clone(),
            root_path,
            history: Vec::new(),
            title,
            subtitle: tr(lang, "Завантаження...", "Loading...").to_string(),
            app_icon: None,
            content: PreviewContent::Loading {
                label: tr(lang, "Завантаження прев'ю...", "Loading preview...").to_string(),
            },
            scroll: 0,
            hover_row: None,
            hover_btn: 0,
            pane_rect: RectI::empty(),
            back_btn_rect: RectI::empty(),
            pocket_btn_rect: RectI::empty(),
            open_btn_rect: RectI::empty(),
            close_btn_rect: RectI::empty(),
            prev_page_rect: RectI::empty(),
            next_page_rect: RectI::empty(),
            toggle_mode_rect: RectI::empty(),
            row_rects: Vec::new(),
        }
    }

    fn clear_hit_rects(&mut self) {
        self.back_btn_rect = RectI::empty();
        self.pocket_btn_rect = RectI::empty();
        self.open_btn_rect = RectI::empty();
        self.close_btn_rect = RectI::empty();
        self.prev_page_rect = RectI::empty();
        self.next_page_rect = RectI::empty();
        self.toggle_mode_rect = RectI::empty();
        self.row_rects.clear();
    }

    fn is_paged(&self) -> bool {
        matches!(
            self.content,
            PreviewContent::Pdf { .. } | PreviewContent::DocxGallery { .. }
        )
    }
}

struct SpotlightApp {
    hwnd: HWND,
    suite_cfg: SuiteConfig,
    theme: SuiteTheme,
    mon_bounds: RectI,
    work_area: RectI,
    dpi: f32,
    visible: bool,
    query: String,
    pending_surrogate: Option<u16>,
    index: LocalSearchIndex,
    last_index_built: Option<Instant>,
    index_building: Arc<AtomicBool>,
    index_slot: Arc<Mutex<Option<LocalSearchIndex>>>,
    ev_query_seq: Arc<AtomicU64>,
    ev_results_slot: Arc<Mutex<Option<(u64, Vec<SpotlightItem>)>>>,
    ql_worker: QuickLookWorker,
    preview_open: bool,
    preview: Option<SpotlightPreview>,
    preview_pane_rect: RectI,
    r_preview_toggle: RectI,
    hover_preview_toggle: bool,
    results: Vec<SpotlightItem>,
    selected: usize,
    hover_row: Option<usize>,
    hover_eye: Option<usize>,
    hover_pocket: Option<usize>,
    r_rows: Vec<(RectI, RectI, RectI)>, // (row_rect, eye_btn_rect, pocket_btn_rect)
    status_hint: String,
    tracking_mouse: bool,
    surface: Option<LayeredSurface>,
    backdrop: FrostedBackdrop,
}

thread_local! {
    static APP: RefCell<Option<SpotlightApp>> = const { RefCell::new(None) };
}

fn with_app<R>(f: impl FnOnce(&mut SpotlightApp) -> R) -> Option<R> {
    APP.with(|c| {
        if let Ok(mut b) = c.try_borrow_mut() {
            b.as_mut().map(f)
        } else {
            None
        }
    })
}

fn hide_spotlight_window(hwnd: HWND) {
    let should_hide = with_app(|app| app.prepare_hide()).unwrap_or(false);
    if should_hide {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

fn open_spotlight_window(hwnd: HWND) {
    let should_show = with_app(|app| app.prepare_open()).unwrap_or(false);
    if should_show {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(hwnd);
        }
    }
}

fn toggle_spotlight_window(hwnd: HWND) {
    let is_vis = with_app(|app| app.visible).unwrap_or(false);
    if is_vis {
        hide_spotlight_window(hwnd);
    } else {
        open_spotlight_window(hwnd);
    }
}

fn launch_path_and_hide(hwnd: HWND, path: String) {
    if path.is_empty() {
        return;
    }
    let _ = with_app(|app| app.prepare_hide());
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    shell_launch_item(&path, false);
}

fn launch_spotlight_item(hwnd: HWND, idx: usize) {
    let target = with_app(|app| app.take_launch_target(idx)).flatten();
    if let Some(path) = target {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        shell_launch_item(&path, false);
    }
}

fn unpack_pt(lp: LPARAM) -> PointI {
    PointI::new(
        (lp.0 & 0xFFFF) as i16 as i32,
        ((lp.0 >> 16) & 0xFFFF) as i16 as i32,
    )
}

#[inline]
fn should_toggle_preview_on_space(query_is_empty: bool, ctrl_down: bool) -> bool {
    ctrl_down || query_is_empty
}

impl SpotlightApp {
    fn s(&self, v: f32) -> i32 {
        scale(v, self.dpi)
    }

    fn visible_rows_limit(&self) -> usize {
        if self.preview_open {
            MAX_SPLIT_RESULTS
        } else {
            MAX_COMPACT_RESULTS
        }
    }

    fn clamp_selected(&mut self) {
        let count = self.results.len().min(self.visible_rows_limit());
        if count == 0 {
            self.selected = 0;
        } else if self.selected >= count {
            self.selected = count - 1;
        }
    }

    /// Applies reloaded suite settings and returns `true` if the window should be hidden.
    fn apply_suite_settings(&mut self) -> bool {
        self.suite_cfg = SuiteConfig::load();
        self.theme = load_active_theme();
        unsafe {
            let _ = UnregisterHotKey(self.hwnd, HOTKEY_ID);
            let hk = self.suite_cfg.hotkey_spotlight;
            if self.suite_cfg.enable_spotlight && hk.vk != 0 {
                let _ = RegisterHotKey(
                    self.hwnd,
                    HOTKEY_ID,
                    HOT_KEY_MODIFIERS(hk.mods | MOD_NOREPEAT),
                    hk.vk,
                );
            }
        }
        let mon = resolve_target_monitor(self.suite_cfg.target_monitor);
        self.mon_bounds = mon.bounds;
        self.work_area = mon.work_area;
        self.dpi = mon.dpi_scale;
        if !self.suite_cfg.enable_spotlight {
            return self.prepare_hide();
        } else if self.visible {
            self.render();
        }
        false
    }

    fn spawn_background_index_rebuild(&mut self) {
        let need_rebuild = match self.last_index_built {
            None => true,
            Some(ts) => ts.elapsed() >= INDEX_REFRESH_INTERVAL,
        };
        if !need_rebuild || self.index_building.swap(true, Ordering::AcqRel) {
            return;
        }
        let building = Arc::clone(&self.index_building);
        let slot = Arc::clone(&self.index_slot);
        let hwnd_val = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let built = LocalSearchIndex::build();
            if let Ok(mut g) = slot.lock() {
                *g = Some(built);
            }
            building.store(false, Ordering::Release);
            unsafe {
                let _ = PostMessageW(
                    HWND(hwnd_val as *mut c_void),
                    WM_APP_INDEX_READY,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        });
    }

    fn refresh_results(&mut self) {
        // Instant in-memory search (< 0.2 ms) on the UI thread; Everything IPC runs asynchronously!
        self.results = self.index.search(&self.query, MAX_SPLIT_RESULTS, false);
        self.clamp_selected();
        self.sync_preview_to_selected(false);

        let q = self.query.trim().to_string();
        let seq = self.ev_query_seq.fetch_add(1, Ordering::Relaxed) + 1;
        if q.len() >= 2 {
            let seq_ref = Arc::clone(&self.ev_query_seq);
            let slot = Arc::clone(&self.ev_results_slot);
            let hwnd_val = self.hwnd.0 as isize;
            std::thread::spawn(move || {
                if seq_ref.load(Ordering::Relaxed) != seq {
                    return;
                }
                if let Some(ev_items) = try_query_everything_sdk(&q, MAX_SPLIT_RESULTS) {
                    if seq_ref.load(Ordering::Relaxed) != seq || ev_items.is_empty() {
                        return;
                    }
                    if let Ok(mut g) = slot.lock() {
                        *g = Some((seq, ev_items));
                    }
                    unsafe {
                        let _ = PostMessageW(
                            HWND(hwnd_val as *mut c_void),
                            WM_APP_EV_RESULTS,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                }
            });
        }
    }

    fn sync_preview_to_selected(&mut self, force: bool) {
        if !self.preview_open {
            return;
        }
        let Some(item) = self.results.get(self.selected).cloned() else {
            self.ql_worker.cancel_pending();
            self.preview = None;
            return;
        };
        if !force {
            if let Some(ref cur) = self.preview {
                if cur.root_path == item.path {
                    return;
                }
            }
        }
        let lang = self.suite_cfg.lang();
        self.preview = Some(SpotlightPreview::loading(
            item.path.clone(),
            item.name,
            lang,
        ));
        let req_id = self.ql_worker.next_request_id();
        self.ql_worker.submit(PreviewJob::BuildSpotlightPath {
            req_id,
            path: item.path,
            lang,
        });
    }

    fn toggle_fast_preview(&mut self) {
        self.preview_open = !self.preview_open;
        if self.preview_open {
            self.sync_preview_to_selected(true);
        } else {
            self.ql_worker.cancel_pending();
            self.ql_worker.clear_cache();
            self.preview = None;
            self.preview_pane_rect = RectI::empty();
            crate::render::release_render_caches();
            if !self.suite_cfg.single_process_mode {
                crate::win_utils::trim_process_working_set();
            }
            self.clamp_selected();
        }
        self.render();
    }

    fn open_preview_for_index(&mut self, idx: usize) {
        if idx >= self.results.len() {
            return;
        }
        self.selected = idx;
        self.preview_open = true;
        self.sync_preview_to_selected(true);
        self.render();
    }

    fn open_preview_subpath(&mut self, next_path: PathBuf, next_title: String) {
        let lang = self.suite_cfg.lang();
        let Some(ref mut pv) = self.preview else {
            return;
        };
        pv.history.push((pv.current_path.clone(), pv.title.clone()));
        pv.current_path = next_path.clone();
        pv.title = next_title;
        pv.subtitle = tr(lang, "Завантаження...", "Loading...").to_string();
        pv.app_icon = None;
        pv.content = PreviewContent::Loading {
            label: tr(lang, "Завантаження прев'ю...", "Loading preview...").to_string(),
        };
        pv.scroll = 0;
        pv.hover_row = None;
        pv.hover_btn = 0;
        let req_id = self.ql_worker.next_request_id();
        self.ql_worker.submit(PreviewJob::BuildSpotlightPath {
            req_id,
            path: next_path,
            lang,
        });
        self.render();
    }

    fn preview_go_back(&mut self) -> bool {
        let lang = self.suite_cfg.lang();
        let Some(ref mut pv) = self.preview else {
            return false;
        };
        let Some((prev_path, prev_title)) = pv.history.pop() else {
            return false;
        };
        pv.current_path = prev_path.clone();
        pv.title = prev_title;
        pv.subtitle = tr(lang, "Завантаження...", "Loading...").to_string();
        pv.app_icon = None;
        pv.content = PreviewContent::Loading {
            label: tr(lang, "Завантаження прев'ю...", "Loading preview...").to_string(),
        };
        pv.scroll = 0;
        pv.hover_row = None;
        pv.hover_btn = 0;
        let req_id = self.ql_worker.next_request_id();
        self.ql_worker.submit(PreviewJob::BuildSpotlightPath {
            req_id,
            path: prev_path,
            lang,
        });
        self.render();
        true
    }

    fn preview_prefetch_neighbors(&self, req_id: u64) {
        let Some(ref pv) = self.preview else {
            return;
        };
        match &pv.content {
            PreviewContent::Pdf {
                page_index,
                page_count,
                pdf_path,
                ..
            } => {
                if *page_index + 1 < *page_count {
                    self.ql_worker.submit(PreviewJob::PdfPage {
                        req_id,
                        pdf_path: pdf_path.clone(),
                        page_index: *page_index + 1,
                        max_dim: 960,
                        prefetch: true,
                    });
                }
            }
            PreviewContent::DocxGallery {
                img_index,
                img_entries,
                archive_path,
                ..
            } => {
                if *img_index + 1 < img_entries.len() {
                    let next_idx = *img_index + 1;
                    self.ql_worker.submit(PreviewJob::ZipImage {
                        req_id,
                        archive_path: archive_path.clone(),
                        entry_name: img_entries[next_idx].clone(),
                        img_index: next_idx,
                        prefetch: true,
                    });
                }
            }
            _ => {}
        }
    }

    fn handle_preview_results(&mut self) {
        let cur_req = self.ql_worker.current_request_id();
        let results = self.ql_worker.drain_results();
        let mut changed = false;
        let mut prefetch_for: Option<u64> = None;

        for res in results {
            match res {
                PreviewResult::SpotlightBuilt {
                    req_id,
                    path,
                    subtitle,
                    app_icon,
                    content,
                } => {
                    if req_id != cur_req {
                        continue;
                    }
                    if let Some(ref mut pv) = self.preview {
                        pv.current_path = path;
                        pv.subtitle = subtitle;
                        pv.app_icon = app_icon.map(|b| b.0);
                        pv.content = content.0;
                        pv.scroll = 0;
                        pv.hover_row = None;
                        changed = true;
                        prefetch_for = Some(req_id);
                    }
                }
                PreviewResult::Built {
                    req_id,
                    path,
                    subtitle,
                    content,
                } => {
                    if req_id != cur_req {
                        continue;
                    }
                    if let Some(ref mut pv) = self.preview {
                        pv.current_path = path;
                        pv.subtitle = subtitle;
                        pv.content = content.0;
                        pv.scroll = 0;
                        pv.hover_row = None;
                        changed = true;
                        prefetch_for = Some(req_id);
                    }
                }
                PreviewResult::PdfPageReady {
                    req_id,
                    page_index,
                    bmp,
                } => {
                    if req_id != cur_req {
                        continue;
                    }
                    if let Some(ref mut pv) = self.preview {
                        if let PreviewContent::Pdf {
                            bmp: ref mut cur_bmp,
                            page_index: ref mut cur_idx,
                            ..
                        } = pv.content
                        {
                            *cur_bmp = bmp.0;
                            *cur_idx = page_index;
                            changed = true;
                            prefetch_for = Some(req_id);
                        }
                    }
                }
                PreviewResult::ZipImageReady {
                    req_id,
                    img_index,
                    bmp,
                } => {
                    if req_id != cur_req {
                        continue;
                    }
                    if let Some(ref mut pv) = self.preview {
                        match &mut pv.content {
                            PreviewContent::DocxGallery {
                                bmp: cur_bmp,
                                img_index: cur_idx,
                                ..
                            } => {
                                *cur_bmp = bmp.0;
                                *cur_idx = img_index;
                                changed = true;
                                prefetch_for = Some(req_id);
                            }
                            PreviewContent::DocumentText {
                                lines,
                                alt_images,
                                archive_path,
                                ..
                            } => {
                                let caption = lines
                                    .iter()
                                    .find(|l| !l.trim().is_empty())
                                    .cloned()
                                    .unwrap_or_default();
                                let img_entries = std::mem::take(alt_images);
                                let arch = std::mem::take(archive_path);
                                let alt_lines = std::mem::take(lines);
                                pv.content = PreviewContent::DocxGallery {
                                    bmp: bmp.0,
                                    img_index,
                                    img_entries,
                                    archive_path: arch,
                                    caption,
                                    alt_text_lines: alt_lines,
                                };
                                changed = true;
                                prefetch_for = Some(req_id);
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        if let Some(req_id) = prefetch_for {
            self.preview_prefetch_neighbors(req_id);
        }
        if changed && self.visible {
            self.render();
        }
    }

    fn preview_step_page(&mut self, delta: i32) {
        let job = {
            let Some(ref pv) = self.preview else {
                return;
            };
            match &pv.content {
                PreviewContent::Pdf {
                    page_index,
                    page_count,
                    pdf_path,
                    ..
                } => {
                    if *page_count <= 1 {
                        return;
                    }
                    let target =
                        ((*page_index as i32) + delta).clamp(0, (*page_count as i32) - 1) as u32;
                    if target == *page_index {
                        return;
                    }
                    let req_id = self.ql_worker.next_request_id();
                    PreviewJob::PdfPage {
                        req_id,
                        pdf_path: pdf_path.clone(),
                        page_index: target,
                        max_dim: 960,
                        prefetch: false,
                    }
                }
                PreviewContent::DocxGallery {
                    img_index,
                    img_entries,
                    archive_path,
                    ..
                } => {
                    if img_entries.len() <= 1 {
                        return;
                    }
                    let target = ((*img_index as i32) + delta)
                        .clamp(0, (img_entries.len() as i32) - 1)
                        as usize;
                    if target == *img_index {
                        return;
                    }
                    let req_id = self.ql_worker.next_request_id();
                    PreviewJob::ZipImage {
                        req_id,
                        archive_path: archive_path.clone(),
                        entry_name: img_entries[target].clone(),
                        img_index: target,
                        prefetch: false,
                    }
                }
                _ => return,
            }
        };
        self.ql_worker.submit(job);
    }

    fn preview_toggle_doc_mode(&mut self) {
        let lang = self.suite_cfg.lang();
        let Some(mut pv) = self.preview.take() else {
            return;
        };
        pv.content = match pv.content {
            PreviewContent::DocxGallery {
                img_entries,
                archive_path,
                alt_text_lines,
                ..
            } => {
                pv.scroll = 0;
                PreviewContent::DocumentText {
                    lines: if alt_text_lines.is_empty() {
                        vec![tr(lang, "(Немає тексту)", "(No text)").to_string()]
                    } else {
                        alt_text_lines
                    },
                    badge: tr(lang, "Документ", "Document").to_string(),
                    alt_images: img_entries,
                    archive_path,
                }
            }
            PreviewContent::DocumentText {
                lines,
                alt_images,
                archive_path,
                badge,
            } => {
                if let Some(first_entry) = alt_images.first().cloned() {
                    let req_id = self.ql_worker.next_request_id();
                    self.ql_worker.submit(PreviewJob::ZipImage {
                        req_id,
                        archive_path: archive_path.clone(),
                        entry_name: first_entry,
                        img_index: 0,
                        prefetch: false,
                    });
                }
                PreviewContent::DocumentText {
                    lines,
                    badge,
                    alt_images,
                    archive_path,
                }
            }
            other => other,
        };
        pv.hover_btn = 0;
        self.preview = Some(pv);
        self.render();
    }

    fn preview_scroll(&mut self, delta_lines: i32) {
        let is_paged = self.preview.as_ref().is_some_and(|p| p.is_paged());
        if is_paged {
            self.preview_step_page(if delta_lines > 0 { 1 } else { -1 });
            return;
        }
        let Some(ref mut pv) = self.preview else {
            return;
        };
        let total = match &pv.content {
            PreviewContent::CodeText { lines, .. } => lines.len(),
            PreviewContent::DocumentText { lines, .. } => lines.len(),
            PreviewContent::FolderList { entries, .. } => entries.len(),
            _ => return,
        };
        if total == 0 {
            return;
        }
        let next = ((pv.scroll as i32) + delta_lines).clamp(0, (total.saturating_sub(1)) as i32)
            as usize;
        if next != pv.scroll {
            pv.scroll = next;
            self.render();
        }
    }

    fn prepare_open(&mut self) -> bool {
        if !self.suite_cfg.enable_spotlight {
            return false;
        }
        let mon = resolve_target_monitor(self.suite_cfg.target_monitor);
        self.mon_bounds = mon.bounds;
        self.work_area = mon.work_area;
        self.dpi = mon.dpi_scale;
        self.query.clear();
        self.pending_surrogate = None;
        self.status_hint.clear();
        self.selected = 0;
        self.hover_row = None;
        self.hover_eye = None;
        self.hover_pocket = None;
        self.hover_preview_toggle = false;
        self.preview_open = false;
        self.preview = None;
        self.preview_pane_rect = RectI::empty();
        self.ql_worker.cancel_pending();
        self.refresh_results();
        self.spawn_background_index_rebuild();
        if self.suite_cfg.acrylic_blur_enabled {
            self.backdrop.capture_monitor(self.mon_bounds);
        } else {
            self.backdrop.clear();
        }
        self.visible = true;
        self.render();
        true
    }

    fn prepare_hide(&mut self) -> bool {
        if !self.visible {
            return false;
        }
        self.visible = false;
        self.preview_open = false;
        self.preview = None;
        self.preview_pane_rect = RectI::empty();
        self.ql_worker.cancel_pending();
        self.ql_worker.clear_cache();
        self.surface = None;
        self.backdrop.clear();
        crate::render::release_render_caches();
        if !self.suite_cfg.single_process_mode {
            crate::win_utils::trim_process_working_set();
        }
        true
    }

    fn take_launch_target(&mut self, idx: usize) -> Option<String> {
        let item = self.results.get(idx).cloned()?;
        let target = item.path.to_string_lossy().into_owned();
        let _ = self.prepare_hide();
        Some(target)
    }

    fn take_active_launch_target(&mut self) -> Option<String> {
        if self.preview_open {
            if let Some(ref pv) = self.preview {
                if !pv.history.is_empty() {
                    let target = pv.current_path.to_string_lossy().into_owned();
                    let _ = self.prepare_hide();
                    return Some(target);
                }
            }
        }
        let idx = self.selected;
        self.take_launch_target(idx)
    }

    fn send_path_to_pocket(&mut self, path: &Path, display_name: &str) {
        let lang = self.suite_cfg.lang();
        if enqueue_pocket_inbox(path) {
            if !SuiteModule::Pocket.is_running() {
                SuiteModule::Pocket.start();
                std::thread::spawn(|| {
                    std::thread::sleep(std::time::Duration::from_millis(320));
                    broadcast_msg(MSG_POCKET_ACTION, ACT_POCKET_INGEST_INBOX);
                });
            } else {
                broadcast_msg(MSG_POCKET_ACTION, ACT_POCKET_INGEST_INBOX);
            }
            self.status_hint = format!("{} → Pocket", display_name);
            self.render();
        } else {
            self.status_hint = tr(
                lang,
                "Не вдалося додати у Pocket",
                "Failed to add to Pocket",
            )
            .to_string();
            self.render();
        }
    }

    fn send_item_to_pocket(&mut self, idx: usize) {
        let Some(item) = self.results.get(idx).cloned() else {
            return;
        };
        self.send_path_to_pocket(&item.path, &item.name);
    }

    fn send_preview_item_to_pocket(&mut self) {
        let target = self
            .preview
            .as_ref()
            .map(|p| (p.current_path.clone(), p.title.clone()));
        if let Some((path, title)) = target {
            self.send_path_to_pocket(&path, &title);
        }
    }

    fn draw_preview_pane(
        &mut self,
        c: &mut dyn Canvas,
        pane: RectI,
        th: &SuiteTheme,
        lang: Lang,
    ) {
        self.preview_pane_rect = pane;
        let st_hdr = TextStyle::single_line("Segoe UI Semibold", 9.8, TextAlign::Near);
        let st_sub_l = TextStyle::single_line("Segoe UI", 7.6, TextAlign::Near);
        let st_sub_c = TextStyle::centered("Segoe UI", 7.6);
        let st_sub_r = TextStyle::single_line("Segoe UI", 7.6, TextAlign::Far);
        let st_btn = TextStyle::centered("Segoe UI Symbol", 9.2);
        let st_badge = TextStyle::centered("Segoe UI Semibold", 7.2);
        let col_sub = Color::argb(178, 195, 208, 235);
        let btn_bg_idle = SuiteTheme::with_alpha(th.sub_top, 36);
        let btn_bg_hov = SuiteTheme::with_alpha(th.accent1, 82);
        let btn_rim = SuiteTheme::with_alpha(th.sub_rim, 74);

        // Subtle tinted glass background on the right preview pane
        c.fill_rect_solid(pane, Color::argb(24, 6, 10, 22));

        let Some(mut pv) = self.preview.take() else {
            c.draw_text(
                tr(
                    lang,
                    "Оберіть файл або програму для швидкого перегляду",
                    "Select a file or app for Fast Preview",
                ),
                &st_sub_c,
                col_sub,
                RectF::from_rect(pane),
            );
            return;
        };

        pv.pane_rect = pane;
        pv.clear_hit_rects();

        let hdr_h = self.s(54.0);
        c.draw_line(
            (pane.x + self.s(12.0)) as f32,
            (pane.y + hdr_h) as f32,
            (pane.right() - self.s(12.0)) as f32,
            (pane.y + hdr_h) as f32,
            Color::argb(38, 255, 255, 255),
            1.0,
            false,
        );

        let btn_sz = self.s(26.0);
        let btn_y = pane.y + (hdr_h - btn_sz) / 2;

        let mut title_x = pane.x + self.s(14.0);
        if !pv.history.is_empty() {
            let br = RectI::new(pane.x + self.s(12.0), btn_y, btn_sz, btn_sz);
            pv.back_btn_rect = br;
            c.fill_round_rect_solid(
                br,
                self.s(7.0),
                if pv.hover_btn == 1 {
                    btn_bg_hov
                } else {
                    btn_bg_idle
                },
            );
            c.stroke_round_rect_solid(br, self.s(7.0), btn_rim, 1.0);
            c.draw_text("←", &st_btn, Color::WHITE, RectF::from_rect(br));
            title_x = br.right() + self.s(8.0);
        }

        let close_r = RectI::new(pane.right() - self.s(12.0) - btn_sz, btn_y, btn_sz, btn_sz);
        pv.close_btn_rect = close_r;
        c.fill_round_rect_solid(
            close_r,
            self.s(7.0),
            if pv.hover_btn == 3 {
                btn_bg_hov
            } else {
                btn_bg_idle
            },
        );
        c.stroke_round_rect_solid(close_r, self.s(7.0), btn_rim, 1.0);
        c.draw_text("✕", &st_btn, Color::WHITE, RectF::from_rect(close_r));

        let open_r = RectI::new(close_r.x - self.s(6.0) - btn_sz, btn_y, btn_sz, btn_sz);
        pv.open_btn_rect = open_r;
        c.fill_round_rect_solid(
            open_r,
            self.s(7.0),
            if pv.hover_btn == 2 {
                btn_bg_hov
            } else {
                btn_bg_idle
            },
        );
        c.stroke_round_rect_solid(open_r, self.s(7.0), btn_rim, 1.0);
        c.draw_text("↗", &st_btn, Color::WHITE, RectF::from_rect(open_r));

        let poc_w = self.s(68.0);
        let poc_r = RectI::new(open_r.x - self.s(6.0) - poc_w, btn_y, poc_w, btn_sz);
        pv.pocket_btn_rect = poc_r;
        c.fill_round_rect_solid(
            poc_r,
            self.s(7.0),
            if pv.hover_btn == 7 {
                SuiteTheme::with_alpha(th.accent2, 150)
            } else {
                btn_bg_idle
            },
        );
        c.stroke_round_rect_solid(poc_r, self.s(7.0), btn_rim, 1.0);
        c.draw_text("+ Pocket", &st_badge, Color::WHITE, RectF::from_rect(poc_r));

        let title_w = (poc_r.x - title_x - self.s(10.0)).max(self.s(60.0));
        c.draw_text(
            &pv.title,
            &st_hdr,
            Color::WHITE,
            RectF::new(
                title_x as f32,
                (pane.y + self.s(8.0)) as f32,
                title_w as f32,
                self.s(20.0) as f32,
            ),
        );
        c.draw_text(
            &pv.subtitle,
            &st_sub_l,
            col_sub,
            RectF::new(
                title_x as f32,
                (pane.y + self.s(28.0)) as f32,
                title_w as f32,
                self.s(16.0) as f32,
            ),
        );

        let body = RectI::new(
            pane.x + self.s(14.0),
            pane.y + hdr_h + self.s(10.0),
            (pane.width - self.s(28.0)).max(40),
            (pane.height - hdr_h - self.s(20.0)).max(40),
        );

        match &pv.content {
            PreviewContent::Loading { label } => {
                let pill_w = self.s(230.0).min(body.width - self.s(16.0));
                let pill_h = self.s(42.0);
                let pr = RectI::new(
                    body.x + (body.width - pill_w) / 2,
                    body.y + (body.height - pill_h) / 2,
                    pill_w,
                    pill_h,
                );
                c.fill_round_rect_solid(pr, self.s(12.0), Color::argb(34, 255, 255, 255));
                c.stroke_round_rect_solid(
                    pr,
                    self.s(12.0),
                    SuiteTheme::with_alpha(th.accent1, 145),
                    1.0,
                );
                c.draw_text(label, &st_sub_c, Color::WHITE, RectF::from_rect(pr));
            }
            PreviewContent::Image { bmp, dims } => {
                let iw = bmp.width().max(1) as f64;
                let ih = bmp.height().max(1) as f64;
                let foot_h = self.s(20.0);
                let max_w = body.width as f64;
                let max_h = (body.height - foot_h - self.s(4.0)).max(40) as f64;
                let sc = (max_w / iw).min(max_h / ih).min(1.0);
                let dw = (iw * sc).round() as i32;
                let dh = (ih * sc).round() as i32;
                let dx = body.x + (body.width - dw) / 2;
                let dy = body.y + ((body.height - foot_h) - dh) / 2;
                let img_r = RectI::new(dx, dy, dw, dh);
                c.draw_bitmap(bmp, RectF::from_rect(img_r), None, 1.0);
                c.stroke_round_rect_solid(
                    img_r,
                    self.s(4.0),
                    Color::argb(65, 255, 255, 255),
                    1.0,
                );
                c.draw_text(
                    dims,
                    &st_sub_c,
                    col_sub,
                    RectF::new(
                        body.x as f32,
                        (body.bottom() - foot_h) as f32,
                        body.width as f32,
                        foot_h as f32,
                    ),
                );
            }
            PreviewContent::Pdf {
                bmp,
                page_index,
                page_count,
                ..
            } => {
                let foot_h = self.s(32.0);
                let iw = bmp.width().max(1) as f64;
                let ih = bmp.height().max(1) as f64;
                let max_w = body.width as f64;
                let max_h = (body.height - foot_h - self.s(8.0)).max(50) as f64;
                let sc = (max_w / iw).min(max_h / ih).min(1.0);
                let dw = (iw * sc).round() as i32;
                let dh = (ih * sc).round() as i32;
                let dx = body.x + (body.width - dw) / 2;
                let dy = body.y + ((body.height - foot_h - self.s(6.0)) - dh) / 2;
                let page_r = RectI::new(dx, dy, dw, dh);
                c.fill_rect_solid(page_r, Color::WHITE);
                c.draw_bitmap(bmp, RectF::from_rect(page_r), None, 1.0);
                c.stroke_round_rect_solid(
                    page_r,
                    self.s(2.0),
                    Color::argb(95, 255, 255, 255),
                    1.0,
                );

                let fy = body.bottom() - foot_h + self.s(4.0);
                let pbtn = self.s(24.0);
                let cx = body.x + body.width / 2;
                let prev_r = RectI::new(cx - self.s(84.0), fy, pbtn, pbtn);
                let next_r = RectI::new(cx + self.s(60.0), fy, pbtn, pbtn);
                pv.prev_page_rect = prev_r;
                pv.next_page_rect = next_r;
                for (r, bid, glyph) in [(prev_r, 4, "◀"), (next_r, 5, "▶")] {
                    c.fill_round_rect_solid(
                        r,
                        self.s(6.0),
                        if pv.hover_btn == bid {
                            btn_bg_hov
                        } else {
                            btn_bg_idle
                        },
                    );
                    c.stroke_round_rect_solid(r, self.s(6.0), btn_rim, 1.0);
                    c.draw_text(glyph, &st_sub_c, Color::WHITE, RectF::from_rect(r));
                }
                let page_lbl = format!(
                    "{} {} / {}",
                    tr(lang, "Стор.", "Page"),
                    page_index + 1,
                    page_count
                );
                c.draw_text(
                    &page_lbl,
                    &st_sub_c,
                    Color::WHITE,
                    RectF::new(
                        (prev_r.right() + self.s(4.0)) as f32,
                        fy as f32,
                        (next_r.x - prev_r.right() - self.s(8.0)) as f32,
                        pbtn as f32,
                    ),
                );
            }
            PreviewContent::DocxGallery {
                bmp,
                img_index,
                img_entries,
                caption,
                alt_text_lines,
                ..
            } => {
                let foot_h = self.s(32.0);
                let cap_h = if caption.is_empty() { 0 } else { self.s(18.0) };
                let iw = bmp.width().max(1) as f64;
                let ih = bmp.height().max(1) as f64;
                let max_w = body.width as f64;
                let max_h = (body.height - foot_h - cap_h - self.s(8.0)).max(50) as f64;
                let sc = (max_w / iw).min(max_h / ih).min(1.0);
                let dw = (iw * sc).round() as i32;
                let dh = (ih * sc).round() as i32;
                let dx = body.x + (body.width - dw) / 2;
                let dy =
                    body.y + cap_h + ((body.height - foot_h - cap_h - self.s(6.0)) - dh) / 2;
                if !caption.is_empty() {
                    c.draw_text(
                        caption,
                        &st_sub_c,
                        col_sub,
                        RectF::new(body.x as f32, body.y as f32, body.width as f32, cap_h as f32),
                    );
                }
                let page_r = RectI::new(dx, dy, dw, dh);
                c.fill_rect_solid(page_r, Color::WHITE);
                c.draw_bitmap(bmp, RectF::from_rect(page_r), None, 1.0);
                c.stroke_round_rect_solid(
                    page_r,
                    self.s(2.0),
                    Color::argb(95, 255, 255, 255),
                    1.0,
                );

                let fy = body.bottom() - foot_h + self.s(4.0);
                let pbtn = self.s(24.0);
                let cx = body.x + body.width / 2;
                if img_entries.len() > 1 {
                    let prev_r = RectI::new(cx - self.s(88.0), fy, pbtn, pbtn);
                    let next_r = RectI::new(cx + self.s(64.0), fy, pbtn, pbtn);
                    pv.prev_page_rect = prev_r;
                    pv.next_page_rect = next_r;
                    for (r, bid, glyph) in [(prev_r, 4, "◀"), (next_r, 5, "▶")] {
                        c.fill_round_rect_solid(
                            r,
                            self.s(6.0),
                            if pv.hover_btn == bid {
                                btn_bg_hov
                            } else {
                                btn_bg_idle
                            },
                        );
                        c.stroke_round_rect_solid(r, self.s(6.0), btn_rim, 1.0);
                        c.draw_text(glyph, &st_sub_c, Color::WHITE, RectF::from_rect(r));
                    }
                    let lbl = format!(
                        "{} {} / {}",
                        tr(lang, "Зобр.", "Img"),
                        img_index + 1,
                        img_entries.len()
                    );
                    c.draw_text(
                        &lbl,
                        &st_sub_c,
                        Color::WHITE,
                        RectF::new(
                            (prev_r.right() + self.s(4.0)) as f32,
                            fy as f32,
                            (next_r.x - prev_r.right() - self.s(8.0)) as f32,
                            pbtn as f32,
                        ),
                    );
                } else {
                    let lbl = format!("1 / 1  •  {} × {} px", bmp.width(), bmp.height());
                    c.draw_text(
                        &lbl,
                        &st_sub_c,
                        col_sub,
                        RectF::new(body.x as f32, fy as f32, body.width as f32, pbtn as f32),
                    );
                }

                if alt_text_lines.iter().any(|l| !l.trim().is_empty()) {
                    let tw = self.s(84.0);
                    let tr_btn = RectI::new(body.right() - tw, fy, tw, pbtn);
                    pv.toggle_mode_rect = tr_btn;
                    c.fill_round_rect_solid(
                        tr_btn,
                        self.s(6.0),
                        if pv.hover_btn == 6 {
                            btn_bg_hov
                        } else {
                            btn_bg_idle
                        },
                    );
                    c.stroke_round_rect_solid(tr_btn, self.s(6.0), btn_rim, 1.0);
                    c.draw_text(
                        tr(lang, "≡ Текст", "≡ Text"),
                        &st_sub_c,
                        Color::WHITE,
                        RectF::from_rect(tr_btn),
                    );
                }
            }
            PreviewContent::CodeText { lines, truncated } => {
                let st_code_l = TextStyle::single_line("Cascadia Code", 8.1, TextAlign::Near);
                let st_code_r = TextStyle::single_line("Cascadia Code", 8.1, TextAlign::Far);
                let col_code = Color::rgb(228, 236, 250);
                let col_ln = Color::argb(110, 170, 185, 220);
                let foot_h = self.s(18.0);
                let view_h = (body.height - foot_h).max(40);
                let lh = self.s(15.5);
                let max_vis = (view_h / lh).max(1) as usize;
                let max_scroll = lines.len().saturating_sub(max_vis);
                if pv.scroll > max_scroll {
                    pv.scroll = max_scroll;
                }
                let sb_w = self.s(10.0);
                let text_area_w = (body.width - self.s(34.0) - sb_w).max(40);
                for (i, line) in lines.iter().skip(pv.scroll).take(max_vis).enumerate() {
                    let ly = body.y + (i as i32) * lh;
                    c.draw_text(
                        &format!("{:>3}", pv.scroll + i + 1),
                        &st_code_r,
                        col_ln,
                        RectF::new(body.x as f32, ly as f32, self.s(28.0) as f32, lh as f32),
                    );
                    c.draw_text(
                        line,
                        &st_code_l,
                        col_code,
                        RectF::new(
                            (body.x + self.s(34.0)) as f32,
                            ly as f32,
                            text_area_w as f32,
                            lh as f32,
                        ),
                    );
                }
                if lines.len() > max_vis {
                    let track_x = body.right() - self.s(4.0);
                    let thumb_h = ((view_h as f64 * (max_vis as f64 / lines.len() as f64)).round()
                        as i32)
                        .max(self.s(22.0));
                    let ratio = pv.scroll as f64 / max_scroll.max(1) as f64;
                    let thumb_y = body.y + ((view_h - thumb_h) as f64 * ratio).round() as i32;
                    c.fill_round_rect_solid(
                        RectI::new(track_x, thumb_y, self.s(3.5).max(3), thumb_h),
                        self.s(2.0),
                        Color::argb(120, 210, 224, 255),
                    );
                }
                let suffix = if *truncated { "+" } else { "" };
                let footer_txt = format!(
                    "{} {}-{} / {}{}  •  {}",
                    tr(lang, "Рядки", "Lines"),
                    (pv.scroll + 1).min(lines.len().max(1)),
                    (pv.scroll + max_vis).min(lines.len()),
                    lines.len(),
                    suffix,
                    tr(lang, "Колесо миші — прокрутка", "Scroll wheel to read")
                );
                c.draw_text(
                    &footer_txt,
                    &st_sub_c,
                    col_sub,
                    RectF::new(
                        body.x as f32,
                        (body.bottom() - foot_h + self.s(2.0)) as f32,
                        body.width as f32,
                        foot_h as f32,
                    ),
                );
            }
            PreviewContent::DocumentText {
                lines,
                badge,
                alt_images,
                ..
            } => {
                let st_doc = TextStyle::single_line("Segoe UI", 9.0, TextAlign::Near);
                let col_doc = Color::rgb(236, 240, 250);
                let foot_h = if alt_images.is_empty() {
                    self.s(20.0)
                } else {
                    self.s(28.0)
                };
                let view_h = (body.height - foot_h).max(40);
                let lh = self.s(19.0);
                let sb_w = self.s(10.0);
                let inner_r = RectI::new(body.x, body.y, body.width - sb_w, view_h);
                c.fill_round_rect_solid(inner_r, self.s(10.0), Color::argb(20, 255, 255, 255));
                let pad = self.s(10.0);
                let vis_rows = ((view_h - pad * 2) / lh).max(1) as usize;
                let max_sc = lines.len().saturating_sub(vis_rows);
                if pv.scroll > max_sc {
                    pv.scroll = max_sc;
                }
                for (i, line) in lines.iter().skip(pv.scroll).take(vis_rows).enumerate() {
                    let ly = body.y + pad + (i as i32) * lh;
                    c.draw_text(
                        line,
                        &st_doc,
                        col_doc,
                        RectF::new(
                            (body.x + pad) as f32,
                            ly as f32,
                            (inner_r.width - pad * 2) as f32,
                            lh as f32,
                        ),
                    );
                }
                if lines.len() > vis_rows {
                    let track_x = body.right() - self.s(4.0);
                    let thumb_h = ((view_h as f64 * (vis_rows as f64 / lines.len() as f64))
                        .round() as i32)
                        .max(self.s(22.0));
                    let ratio = pv.scroll as f64 / max_sc.max(1) as f64;
                    let thumb_y = body.y + ((view_h - thumb_h) as f64 * ratio).round() as i32;
                    c.fill_round_rect_solid(
                        RectI::new(track_x, thumb_y, self.s(3.5).max(3), thumb_h),
                        self.s(2.0),
                        Color::argb(120, 210, 224, 255),
                    );
                }
                let footer_txt = format!(
                    "{}  •  {}",
                    badge,
                    tr(lang, "Колесо миші — прокрутка", "Scroll wheel to read")
                );
                let f_w = if alt_images.is_empty() {
                    body.width
                } else {
                    body.width - self.s(128.0)
                };
                c.draw_text(
                    &footer_txt,
                    if alt_images.is_empty() {
                        &st_sub_c
                    } else {
                        &st_sub_l
                    },
                    col_sub,
                    RectF::new(
                        body.x as f32,
                        (body.bottom() - foot_h + self.s(4.0)) as f32,
                        f_w as f32,
                        (foot_h - self.s(4.0)) as f32,
                    ),
                );
                if !alt_images.is_empty() {
                    let bw = self.s(120.0);
                    let bh = self.s(24.0);
                    let br = RectI::new(body.right() - bw, body.bottom() - bh, bw, bh);
                    pv.toggle_mode_rect = br;
                    c.fill_round_rect_solid(
                        br,
                        self.s(6.0),
                        if pv.hover_btn == 6 {
                            btn_bg_hov
                        } else {
                            btn_bg_idle
                        },
                    );
                    c.stroke_round_rect_solid(br, self.s(6.0), btn_rim, 1.0);
                    let lbl = format!(
                        "▣ {} ({})",
                        tr(lang, "Зображення", "Images"),
                        alt_images.len()
                    );
                    c.draw_text(&lbl, &st_sub_c, Color::WHITE, RectF::from_rect(br));
                }
            }
            PreviewContent::FolderList {
                entries,
                total_count,
                is_archive,
            } => {
                let st_row_l = TextStyle::single_line("Segoe UI", 8.8, TextAlign::Near);
                let st_row_c = TextStyle::centered("Segoe UI", 8.8);
                let st_ico = TextStyle::centered("Segoe UI Symbol", 9.6);
                let foot_h = self.s(20.0);
                let view_h = (body.height - foot_h).max(40);
                let row_h = self.s(28.0);
                let max_vis = (view_h / row_h).max(1) as usize;
                let max_scroll = entries.len().saturating_sub(max_vis);
                if pv.scroll > max_scroll {
                    pv.scroll = max_scroll;
                }
                let sb_w = if entries.len() > max_vis {
                    self.s(10.0)
                } else {
                    0
                };
                let row_w = body.width - sb_w;
                let row_hov_col = SuiteTheme::with_alpha(th.accent1, 56);
                let row_alt_col = Color::argb(12, 255, 255, 255);
                let col_dir = Color::rgb(245, 190, 96);
                let col_img = Color::rgb(120, 214, 255);
                let col_doc = Color::rgb(172, 206, 255);
                let col_arc = Color::rgb(206, 165, 255);
                let col_prg = Color::rgb(175, 184, 205);
                let col_dim = Color::argb(150, 188, 200, 224);

                if entries.is_empty() {
                    c.draw_text(
                        tr(lang, "Папка порожня", "Folder is empty"),
                        &st_row_c,
                        col_sub,
                        RectF::new(
                            body.x as f32,
                            body.y as f32,
                            body.width as f32,
                            view_h as f32,
                        ),
                    );
                } else {
                    for (vis_i, entry) in
                        entries.iter().skip(pv.scroll).take(max_vis).enumerate()
                    {
                        let entry_idx = pv.scroll + vis_i;
                        let ry = body.y + (vis_i as i32) * row_h;
                        let rr = RectI::new(body.x, ry, row_w, row_h - self.s(2.0));
                        if !*is_archive {
                            pv.row_rects.push((entry_idx, rr));
                        }
                        if pv.hover_row == Some(entry_idx) && !*is_archive {
                            c.fill_round_rect_solid(rr, self.s(7.0), row_hov_col);
                        } else if vis_i % 2 == 1 {
                            c.fill_round_rect_solid(rr, self.s(7.0), row_alt_col);
                        }

                        let (glyph, g_col) = if entry.is_dir {
                            ("▤", col_dir)
                        } else if matches!(
                            entry.ext.as_str(),
                            "png" | "jpg" | "jpeg" | "bmp" | "gif" | "webp" | "ico" | "svg"
                        ) {
                            ("▣", col_img)
                        } else if matches!(
                            entry.ext.as_str(),
                            "pdf" | "docx" | "doc" | "xlsx" | "pptx" | "txt" | "md" | "rtf"
                                | "rs" | "py" | "js" | "ts" | "json" | "html" | "css" | "sql"
                        ) {
                            ("≡", col_doc)
                        } else if matches!(
                            entry.ext.as_str(),
                            "zip" | "rar" | "7z" | "tar" | "gz" | "epub"
                        ) {
                            ("◈", col_arc)
                        } else if entry.is_program {
                            ("⚙", col_prg)
                        } else {
                            ("◻", col_dim)
                        };

                        c.draw_text(
                            glyph,
                            &st_ico,
                            g_col,
                            RectF::new(
                                (rr.x + self.s(6.0)) as f32,
                                rr.y as f32,
                                self.s(20.0) as f32,
                                rr.height as f32,
                            ),
                        );

                        let right_w = self.s(82.0);
                        c.draw_text(
                            &entry.name,
                            &st_row_l,
                            Color::WHITE,
                            RectF::new(
                                (rr.x + self.s(30.0)) as f32,
                                rr.y as f32,
                                (rr.width - self.s(40.0) - right_w).max(50) as f32,
                                rr.height as f32,
                            ),
                        );

                        let meta_txt = if entry.is_dir {
                            tr(lang, "Папка", "Folder").to_string()
                        } else {
                            format_size(entry.size_bytes)
                        };
                        let arrow_pad = if *is_archive {
                            self.s(8.0)
                        } else {
                            self.s(20.0)
                        };
                        c.draw_text(
                            &meta_txt,
                            &st_sub_r,
                            col_dim,
                            RectF::new(
                                (rr.right() - right_w - arrow_pad) as f32,
                                rr.y as f32,
                                right_w as f32,
                                rr.height as f32,
                            ),
                        );
                        if !*is_archive {
                            c.draw_text(
                                "›",
                                &st_row_c,
                                col_dim,
                                RectF::new(
                                    (rr.right() - self.s(16.0)) as f32,
                                    rr.y as f32,
                                    self.s(12.0) as f32,
                                    rr.height as f32,
                                ),
                            );
                        }
                    }
                }

                if entries.len() > max_vis {
                    let track_x = body.right() - self.s(4.0);
                    let thumb_h = ((view_h as f64 * (max_vis as f64 / entries.len() as f64))
                        .round() as i32)
                        .max(self.s(22.0));
                    let ratio = pv.scroll as f64 / max_scroll.max(1) as f64;
                    let thumb_y = body.y + ((view_h - thumb_h) as f64 * ratio).round() as i32;
                    c.fill_round_rect_solid(
                        RectI::new(track_x, thumb_y, self.s(3.5).max(3), thumb_h),
                        self.s(2.0),
                        Color::argb(120, 210, 224, 255),
                    );
                }

                let footer_txt = if *is_archive {
                    format!(
                        "{}: {}  •  {}",
                        tr(lang, "Елементів в архіві", "Archive items"),
                        total_count,
                        tr(lang, "Enter — відкрити", "Enter — Open")
                    )
                } else {
                    tr(
                        lang,
                        "Клік по файлу/папці — перегляд вмісту  •  Backspace — назад  •  Enter — відкрити",
                        "Click file/folder to preview  •  Backspace — Back  •  Enter — Open",
                    )
                    .to_string()
                };
                c.draw_text(
                    &footer_txt,
                    &st_sub_c,
                    col_sub,
                    RectF::new(
                        body.x as f32,
                        (body.bottom() - foot_h + self.s(2.0)) as f32,
                        body.width as f32,
                        foot_h as f32,
                    ),
                );
            }
            PreviewContent::Meta { lines } => {
                let mut ly = body.y + self.s(26.0);
                if let Some(ref ic) = pv.app_icon {
                    let isz = self.s(64.0);
                    let box_sz = self.s(86.0);
                    let bx = body.x + (body.width - box_sz) / 2;
                    let box_r = RectI::new(bx, ly, box_sz, box_sz);
                    c.fill_round_rect_solid(box_r, self.s(18.0), Color::argb(28, 255, 255, 255));
                    c.stroke_round_rect_solid(
                        box_r,
                        self.s(18.0),
                        SuiteTheme::with_alpha(th.rim_top, 110),
                        1.0,
                    );
                    c.draw_bitmap(
                        ic,
                        RectF::from_rect(RectI::new(
                            bx + (box_sz - isz) / 2,
                            ly + (box_sz - isz) / 2,
                            isz,
                            isz,
                        )),
                        None,
                        1.0,
                    );
                    ly += box_sz + self.s(20.0);
                } else {
                    ly += self.s(24.0);
                }
                let st_m =
                    TextStyle::new("Segoe UI", 8.8, TextAlign::Center, TextAlign::Near, false, true);
                for (idx, line) in lines.iter().enumerate() {
                    let col = if idx + 1 == lines.len() {
                        th.accent1
                    } else if idx == 0 {
                        Color::WHITE
                    } else {
                        col_sub
                    };
                    c.draw_text(
                        line,
                        &st_m,
                        col,
                        RectF::new(
                            (body.x + self.s(8.0)) as f32,
                            ly as f32,
                            (body.width - self.s(16.0)) as f32,
                            self.s(26.0) as f32,
                        ),
                    );
                    ly += self.s(26.0);
                }
            }
        }

        self.preview = Some(pv);
    }

    fn render(&mut self) {
        if !self.visible || self.hwnd.0.is_null() {
            return;
        }
        let pad = self.s(18.0);
        let input_h = self.s(54.0);
        let row_h = self.s(44.0);
        let footer_h = self.s(28.0);
        let split = self.preview_open;
        let max_rows = self.visible_rows_limit();

        let cw = if split {
            self.s(1060.0).min(self.work_area.width - self.s(48.0))
        } else {
            self.s(640.0).min(self.work_area.width - self.s(40.0))
        };
        let left_w = if split {
            self.s(416.0).min((cw * 42) / 100).max(self.s(280.0))
        } else {
            cw
        };

        let rows_count = self.results.len().min(max_rows) as i32;
        let list_h = if split {
            (MAX_SPLIT_RESULTS as i32) * row_h + self.s(12.0)
        } else if rows_count == 0 {
            self.s(48.0)
        } else {
            rows_count * row_h + self.s(12.0)
        };
        let ch = (input_h + list_h + footer_h).min(self.work_area.height - self.s(80.0));
        let win_w = cw + pad * 2;
        let win_h = ch + pad * 2;
        let left = self.work_area.left() + (self.work_area.width - win_w) / 2;
        let top = if split {
            self.work_area.top() + ((self.work_area.height - win_h) / 3).max(self.s(20.0))
        } else {
            self.work_area.top() + (self.work_area.height / 5).max(self.s(40.0)) - pad
        };

        let need_new = match &self.surface {
            Some(s) => s.width() != win_w || s.height() != win_h,
            None => true,
        };
        if need_new {
            self.surface = LayeredSurface::new(win_w, win_h);
        }
        let Some(surf) = self.surface.take() else {
            return;
        };

        self.r_rows.clear();
        self.preview_pane_rect = RectI::empty();
        let card = RectI::new(pad, pad, cw, ch);
        let rad = self.s(18.0);
        let th = self.theme.clone();
        let lang = self.suite_cfg.lang();

        draw_on_surface(&surf, true, |c| {
            // Soft layered drop shadow
            for i in (1..=4).rev() {
                let sp = self.s(i as f32 * 3.0);
                let sr = RectI::new(
                    card.x - sp / 2,
                    card.y + self.s(i as f32 * 1.6),
                    card.width + sp,
                    card.height + sp / 2,
                );
                c.fill_round_rect_solid(sr, rad + sp / 2, Color::argb(26, 2, 4, 12));
            }

            c.push_clip_round_rect(RectF::from_rect(card), rad as f32);

            let mut drew_blur = false;
            if self.suite_cfg.acrylic_blur_enabled {
                let scr = RectI::new(left + pad, top + pad, cw, ch);
                let frost_alpha =
                    0.28 + (self.suite_cfg.acrylic_blur_opacity as f32 / 220.0) * 0.34;
                drew_blur = self.backdrop.draw_aligned_alpha_canvas(
                    c,
                    card,
                    scr,
                    self.suite_cfg.acrylic_blur_opacity,
                    frost_alpha,
                );
            }

            let bg_top = if drew_blur {
                SuiteTheme::with_alpha(th.bg_top, th.bg_top.a().min(165))
            } else {
                SuiteTheme::with_alpha(th.bg_top, 232)
            };
            let bg_bot = if drew_blur {
                SuiteTheme::with_alpha(th.bg_bot, th.bg_bot.a().min(182))
            } else {
                SuiteTheme::with_alpha(th.bg_bot, 244)
            };
            c.fill_linear_rect_i(
                card,
                PointF::new(card.x as f32, card.y as f32),
                PointF::new(card.right() as f32, card.bottom() as f32),
                bg_top,
                bg_bot,
            );

            // Search input row (left column width)
            let st_ico = TextStyle::centered("Segoe UI Symbol", 13.0);
            let st_inp = TextStyle::single_line("Segoe UI Semibold", 12.2, TextAlign::Near);
            let st_row = TextStyle::single_line("Segoe UI Semibold", 9.3, TextAlign::Near);
            let st_sub = TextStyle::single_line("Segoe UI", 7.6, TextAlign::Near);
            let st_badge = TextStyle::centered("Segoe UI Semibold", 7.3);
            let st_eye = TextStyle::centered("Segoe UI Symbol", 9.4);

            c.draw_text(
                "⌕",
                &st_ico,
                th.accent1,
                RectF::new(
                    (card.x + self.s(14.0)) as f32,
                    card.y as f32,
                    self.s(26.0) as f32,
                    input_h as f32,
                ),
            );

            // Fast Preview toggle pill inside search bar
            let toggle_h = self.s(26.0);
            let toggle_w = if split { self.s(34.0) } else { self.s(118.0) };
            let toggle_r = RectI::new(
                card.x + left_w - toggle_w - self.s(12.0),
                card.y + (input_h - toggle_h) / 2,
                toggle_w,
                toggle_h,
            );
            self.r_preview_toggle = toggle_r;
            let toggle_bg = if split {
                SuiteTheme::with_alpha(th.accent1, if self.hover_preview_toggle { 170 } else { 125 })
            } else if self.hover_preview_toggle {
                SuiteTheme::with_alpha(th.accent1, 90)
            } else {
                Color::argb(26, 255, 255, 255)
            };
            c.fill_round_rect_solid(toggle_r, self.s(8.0), toggle_bg);
            c.stroke_round_rect_solid(
                toggle_r,
                self.s(8.0),
                if split || self.hover_preview_toggle {
                    SuiteTheme::with_alpha(th.accent1, 185)
                } else {
                    Color::argb(52, 255, 255, 255)
                },
                1.0,
            );
            if split {
                c.draw_text("◉", &st_eye, Color::WHITE, RectF::from_rect(toggle_r));
            } else {
                let pill_lbl = format!(
                    "◉ {}",
                    tr(lang, "Швидкий огляд", "Fast Preview")
                );
                c.draw_text(&pill_lbl, &st_badge, Color::WHITE, RectF::from_rect(toggle_r));
            }

            let inp_x = card.x + self.s(44.0);
            let inp_w = (toggle_r.x - inp_x - self.s(10.0)).max(self.s(80.0));
            let inp_rect = RectF::new(inp_x as f32, card.y as f32, inp_w as f32, input_h as f32);
            if self.query.is_empty() {
                c.draw_text(
                    if split {
                        tr(lang, "Пошук програм і файлів...", "Search apps & files...")
                    } else {
                        tr(
                            lang,
                            "Пошук програм і файлів... (Space — швидкий перегляд)",
                            "Search apps & files... (Space — Fast Preview)",
                        )
                    },
                    &st_inp,
                    Color::argb(135, 200, 212, 235),
                    inp_rect,
                );
            } else {
                let shown = format!("{}│", self.query);
                c.draw_text(&shown, &st_inp, Color::WHITE, inp_rect);
            }

            c.draw_line(
                (card.x + self.s(14.0)) as f32,
                (card.y + input_h) as f32,
                (card.x + left_w - self.s(12.0)) as f32,
                (card.y + input_h) as f32,
                Color::argb(42, 255, 255, 255),
                1.0,
                false,
            );

            // Results list (left column)
            let list_top = card.y + input_h + self.s(6.0);
            let list_bottom = card.bottom() - footer_h - self.s(4.0);
            if self.results.is_empty() {
                c.draw_text(
                    tr(lang, "Нічого не знайдено", "No matches found"),
                    &st_sub,
                    th.text_sub,
                    RectF::new(
                        (card.x + self.s(18.0)) as f32,
                        list_top as f32,
                        (left_w - self.s(36.0)) as f32,
                        self.s(36.0) as f32,
                    ),
                );
            } else {
                let pocket_w = if split { self.s(62.0) } else { self.s(74.0) };
                let eye_w = self.s(26.0);
                let btn_h = self.s(24.0);
                let btn_gap = self.s(5.0);
                for (i, item) in self.results.iter().take(max_rows).enumerate() {
                    let ry = list_top + (i as i32) * row_h;
                    if ry + row_h - self.s(2.0) > list_bottom {
                        break;
                    }
                    let rr = RectI::new(
                        card.x + self.s(10.0),
                        ry,
                        left_w - self.s(20.0),
                        row_h - self.s(2.0),
                    );
                    let pr = RectI::new(
                        rr.right() - pocket_w - self.s(8.0),
                        rr.y + (rr.height - btn_h) / 2,
                        pocket_w,
                        btn_h,
                    );
                    let er = RectI::new(
                        pr.x - btn_gap - eye_w,
                        rr.y + (rr.height - btn_h) / 2,
                        eye_w,
                        btn_h,
                    );
                    self.r_rows.push((rr, er, pr));

                    let is_sel = self.selected == i;
                    let is_hov = self.hover_row == Some(i);
                    if is_sel {
                        c.fill_round_rect_solid(
                            rr,
                            self.s(10.0),
                            SuiteTheme::with_alpha(th.accent1, 78),
                        );
                        c.stroke_round_rect_solid(
                            rr,
                            self.s(10.0),
                            SuiteTheme::with_alpha(th.accent1, 165),
                            1.0,
                        );
                    } else if is_hov {
                        c.fill_round_rect_solid(rr, self.s(10.0), Color::argb(28, 255, 255, 255));
                    }

                    let (glyph, gcol) = match item.kind {
                        SpotlightKind::App => ("◆", th.accent1),
                        SpotlightKind::Folder => ("▤", Color::rgb(245, 190, 96)),
                        SpotlightKind::File => ("≡", Color::rgb(148, 206, 255)),
                    };
                    c.draw_text(
                        glyph,
                        &st_ico,
                        gcol,
                        RectF::new(
                            (rr.x + self.s(6.0)) as f32,
                            rr.y as f32,
                            self.s(24.0) as f32,
                            rr.height as f32,
                        ),
                    );

                    let tx = rr.x + self.s(34.0);
                    let tw = (er.left() - tx - self.s(8.0)).max(self.s(60.0));
                    c.draw_text(
                        &item.name,
                        &st_row,
                        Color::WHITE,
                        RectF::new(
                            tx as f32,
                            (rr.y + self.s(4.0)) as f32,
                            tw as f32,
                            self.s(19.0) as f32,
                        ),
                    );
                    c.draw_text(
                        &item.subtitle,
                        &st_sub,
                        th.text_sub,
                        RectF::new(
                            tx as f32,
                            (rr.y + self.s(22.0)) as f32,
                            tw as f32,
                            self.s(15.0) as f32,
                        ),
                    );

                    // Fast Preview quick eye icon button on row
                    let hov_e = self.hover_eye == Some(i);
                    c.fill_round_rect_solid(
                        er,
                        self.s(7.0),
                        if hov_e {
                            SuiteTheme::with_alpha(th.accent1, 165)
                        } else if split && is_sel {
                            SuiteTheme::with_alpha(th.accent1, 92)
                        } else if is_sel {
                            Color::argb(42, 255, 255, 255)
                        } else {
                            Color::argb(20, 255, 255, 255)
                        },
                    );
                    c.draw_text("◉", &st_eye, Color::WHITE, RectF::from_rect(er));

                    // "+ Pocket" quick action pill
                    let hov_p = self.hover_pocket == Some(i);
                    c.fill_round_rect_solid(
                        pr,
                        self.s(7.0),
                        if hov_p {
                            SuiteTheme::with_alpha(th.accent2, 160)
                        } else if is_sel {
                            Color::argb(46, 255, 255, 255)
                        } else {
                            Color::argb(22, 255, 255, 255)
                        },
                    );
                    c.draw_text(
                        if split { "+ Pkt" } else { "+ Pocket" },
                        &st_badge,
                        Color::WHITE,
                        RectF::from_rect(pr),
                    );
                }
            }

            // Right column: Fast Preview Split-Pane
            if split {
                let div_x = card.x + left_w;
                c.draw_line(
                    div_x as f32,
                    (card.y + self.s(8.0)) as f32,
                    div_x as f32,
                    (card.bottom() - footer_h - self.s(4.0)) as f32,
                    Color::argb(44, 255, 255, 255),
                    1.0,
                    false,
                );
                let pane = RectI::new(
                    div_x + 1,
                    card.y,
                    (card.width - left_w - 1).max(120),
                    card.height - footer_h,
                );
                self.draw_preview_pane(c, pane, &th, lang);
            }

            // Footer hints / status
            let fy = card.bottom() - footer_h;
            c.draw_line(
                (card.x + self.s(14.0)) as f32,
                fy as f32,
                (card.right() - self.s(14.0)) as f32,
                fy as f32,
                Color::argb(30, 255, 255, 255),
                1.0,
                false,
            );
            let footer_text = if !self.status_hint.is_empty() {
                self.status_hint.clone()
            } else if split {
                tr(
                    lang,
                    "Enter — відкрити  •  ↑↓ — вибір  •  PgUp/PgDn / Колесо — прокрутка  •  Ctrl+Space / F3 / Esc — згорнути огляд",
                    "Enter — Open  •  ↑↓ — Select  •  PgUp/PgDn / Wheel — Scroll  •  Ctrl+Space / F3 / Esc — Close Preview",
                )
                .to_string()
            } else {
                tr(
                    lang,
                    "Enter — відкрити  •  Space / Ctrl+Space / F3 — швидкий перегляд  •  Tab — у Pocket  •  Esc — закрити",
                    "Enter — Open  •  Space / Ctrl+Space / F3 — Fast Preview  •  Tab — Send to Pocket  •  Esc — Close",
                )
                .to_string()
            };
            c.draw_text(
                &footer_text,
                &st_sub,
                if self.status_hint.is_empty() {
                    th.text_sub
                } else {
                    th.accent1
                },
                RectF::new(
                    (card.x + self.s(16.0)) as f32,
                    fy as f32,
                    (card.width - self.s(32.0)) as f32,
                    footer_h as f32,
                ),
            );

            c.pop_clip();
            c.stroke_round_rect_solid(
                card,
                rad,
                SuiteTheme::with_alpha(th.rim_top, 175),
                (1.25 * self.dpi).max(1.0),
            );
        });

        surf.present(self.hwnd, left, top, 255);
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                left,
                top,
                win_w,
                win_h,
                SWP_SHOWWINDOW,
            );
        }
        self.surface = Some(surf);
    }
}

unsafe extern "system" fn spotlight_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            if wparam.0 as i32 == HOTKEY_ID {
                toggle_spotlight_window(hwnd);
            }
            return LRESULT(0);
        }
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) == WA_INACTIVE {
                hide_spotlight_window(hwnd);
            }
            return LRESULT(0);
        }
        WM_SYSCHAR => {
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            let ctrl_down = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
            let alt_down = (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0;

            if vk == VK_ESCAPE.0 {
                let closed_preview = with_app(|app| {
                    if app.visible && app.preview_open {
                        app.toggle_fast_preview();
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(false);
                if !closed_preview {
                    hide_spotlight_window(hwnd);
                }
                return LRESULT(0);
            }
            if vk == VK_RETURN.0 {
                let target = with_app(|app| {
                    if app.visible {
                        app.take_active_launch_target()
                    } else {
                        None
                    }
                })
                .flatten();
                if let Some(path) = target {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                    shell_launch_item(&path, false);
                }
                return LRESULT(0);
            }
            with_app(|app| {
                if !app.visible {
                    return;
                }
                let vis_count = app.results.len().min(app.visible_rows_limit());
                if vk == VK_F3.0
                    || (vk == VK_SPACE.0
                        && should_toggle_preview_on_space(app.query.is_empty(), ctrl_down))
                {
                    app.toggle_fast_preview();
                } else if vk == VK_RIGHT.0 && (alt_down || app.query.is_empty()) {
                    if !app.preview_open {
                        app.toggle_fast_preview();
                    } else if app.preview.as_ref().is_some_and(|p| p.is_paged()) {
                        app.preview_step_page(1);
                    }
                } else if vk == VK_LEFT.0 && (alt_down || app.query.is_empty()) {
                    if app.preview_open && !app.preview_go_back() {
                        if app.preview.as_ref().is_some_and(|p| p.is_paged()) {
                            app.preview_step_page(-1);
                        } else {
                            app.toggle_fast_preview();
                        }
                    }
                } else if vk == VK_PRIOR.0 && app.preview_open {
                    app.preview_scroll(-10);
                } else if vk == VK_NEXT.0 && app.preview_open {
                    app.preview_scroll(10);
                } else if vk == VK_UP.0 {
                    if vis_count > 0 {
                        app.selected = if app.selected == 0 {
                            vis_count - 1
                        } else {
                            app.selected - 1
                        };
                        app.sync_preview_to_selected(false);
                        app.render();
                    }
                } else if vk == VK_DOWN.0 {
                    if vis_count > 0 {
                        app.selected = (app.selected + 1) % vis_count;
                        app.sync_preview_to_selected(false);
                        app.render();
                    }
                } else if vk == VK_TAB.0 || (vk == VK_P.0 && ctrl_down) {
                    if app.preview_open
                        && app
                            .preview
                            .as_ref()
                            .is_some_and(|p| !p.history.is_empty())
                    {
                        app.send_preview_item_to_pocket();
                    } else {
                        let sel = app.selected;
                        app.send_item_to_pocket(sel);
                    }
                } else if vk == VK_BACK.0 {
                    if app.query.pop().is_some() {
                        app.status_hint.clear();
                        app.refresh_results();
                        app.render();
                    } else if app.preview_open {
                        app.preview_go_back();
                    }
                }
            });
            return LRESULT(0);
        }
        WM_CHAR => {
            let ctrl_down = (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0;
            with_app(|app| {
                if let Some(ch) = decode_wm_char_utf16(&mut app.pending_surrogate, wparam.0) {
                    if !ch.is_control() && app.visible && app.query.chars().count() < 64 {
                        // Space on empty query or Ctrl+Space was handled as Fast Preview toggle
                        if ch == ' ' && should_toggle_preview_on_space(app.query.is_empty(), ctrl_down) {
                            return;
                        }
                        app.query.push(ch);
                        app.status_hint.clear();
                        app.refresh_results();
                        app.render();
                    }
                }
            });
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as i32;
            let mut scr_pt = POINT {
                x: (lparam.0 & 0xFFFF) as i16 as i32,
                y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
            };
            let _ = ScreenToClient(hwnd, &mut scr_pt);
            let client_pt = PointI::new(scr_pt.x, scr_pt.y);
            with_app(|app| {
                if !app.visible {
                    return;
                }
                if app.preview_open && app.preview_pane_rect.contains_pt(client_pt) {
                    app.preview_scroll(if delta > 0 { -3 } else { 3 });
                } else {
                    let vis_count = app.results.len().min(app.visible_rows_limit());
                    if vis_count > 0 {
                        if delta > 0 {
                            app.selected = if app.selected == 0 {
                                vis_count - 1
                            } else {
                                app.selected - 1
                            };
                        } else {
                            app.selected = (app.selected + 1) % vis_count;
                        }
                        app.sync_preview_to_selected(false);
                        app.render();
                    }
                }
            });
            return LRESULT(0);
        }
        WM_APP_INDEX_READY => {
            with_app(|app| {
                if let Some(new_idx) = app.index_slot.lock().ok().and_then(|mut g| g.take()) {
                    app.index = new_idx;
                    app.last_index_built = Some(Instant::now());
                    if app.visible {
                        app.refresh_results();
                        app.render();
                    }
                }
            });
            return LRESULT(0);
        }
        WM_APP_EV_RESULTS => {
            with_app(|app| {
                let cur_seq = app.ev_query_seq.load(Ordering::Relaxed);
                if let Some((seq, ev_items)) =
                    app.ev_results_slot.lock().ok().and_then(|mut g| g.take())
                {
                    if seq == cur_seq && app.visible && app.query.trim().len() >= 2 {
                        let mut seen: HashSet<String> = app
                            .results
                            .iter()
                            .map(|r| r.path.to_string_lossy().to_ascii_lowercase())
                            .collect();
                        let mut added = false;
                        for item in ev_items {
                            let key = item.path.to_string_lossy().to_ascii_lowercase();
                            if seen.insert(key) {
                                app.results.push(item);
                                added = true;
                            }
                        }
                        if added {
                            app.results.sort_by(|a, b| {
                                b.score.cmp(&a.score).then_with(|| a.name.cmp(&b.name))
                            });
                            app.results.truncate(MAX_SPLIT_RESULTS);
                            app.clamp_selected();
                            app.sync_preview_to_selected(false);
                            app.render();
                        }
                    }
                }
            });
            return LRESULT(0);
        }
        WM_APP_PREVIEW_READY => {
            with_app(|app| app.handle_preview_results());
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let pt = unpack_pt(lparam);
            with_app(|app| {
                if !app.visible {
                    return;
                }
                if !app.tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                    app.tracking_mouse = true;
                }

                let h_toggle = app.r_preview_toggle.contains_pt(pt);
                let mut h_row = None;
                let mut h_eye = None;
                let mut h_poc = None;
                for (i, (rr, er, pr)) in app.r_rows.iter().enumerate() {
                    if pr.contains_pt(pt) {
                        h_row = Some(i);
                        h_poc = Some(i);
                        break;
                    }
                    if er.contains_pt(pt) {
                        h_row = Some(i);
                        h_eye = Some(i);
                        break;
                    }
                    if rr.contains_pt(pt) {
                        h_row = Some(i);
                        break;
                    }
                }

                let mut pv_changed = false;
                let mut pv_hand = false;
                if let Some(ref mut pv) = app.preview {
                    let nb = if pv.back_btn_rect.contains_pt(pt) {
                        1
                    } else if pv.open_btn_rect.contains_pt(pt) {
                        2
                    } else if pv.close_btn_rect.contains_pt(pt) {
                        3
                    } else if pv.prev_page_rect.contains_pt(pt) {
                        4
                    } else if pv.next_page_rect.contains_pt(pt) {
                        5
                    } else if pv.toggle_mode_rect.contains_pt(pt) {
                        6
                    } else if pv.pocket_btn_rect.contains_pt(pt) {
                        7
                    } else {
                        0
                    };
                    let nr = pv
                        .row_rects
                        .iter()
                        .find(|(_, r)| r.contains_pt(pt))
                        .map(|(idx, _)| *idx);
                    if nb != pv.hover_btn || nr != pv.hover_row {
                        pv.hover_btn = nb;
                        pv.hover_row = nr;
                        pv_changed = true;
                    }
                    pv_hand = nb != 0 || nr.is_some();
                }

                let hand = h_toggle || h_row.is_some() || pv_hand;
                USE_HAND_ATOMIC.store(if hand { 1 } else { 0 }, Ordering::Relaxed);

                if h_toggle != app.hover_preview_toggle
                    || h_row != app.hover_row
                    || h_eye != app.hover_eye
                    || h_poc != app.hover_pocket
                    || pv_changed
                {
                    app.hover_preview_toggle = h_toggle;
                    app.hover_row = h_row;
                    app.hover_eye = h_eye;
                    app.hover_pocket = h_poc;
                    app.render();
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            USE_HAND_ATOMIC.store(0, Ordering::Relaxed);
            with_app(|app| {
                app.tracking_mouse = false;
                let mut changed = app.hover_preview_toggle
                    || app.hover_row.is_some()
                    || app.hover_eye.is_some()
                    || app.hover_pocket.is_some();
                app.hover_preview_toggle = false;
                app.hover_row = None;
                app.hover_eye = None;
                app.hover_pocket = None;
                if let Some(ref mut pv) = app.preview {
                    if pv.hover_btn != 0 || pv.hover_row.is_some() {
                        pv.hover_btn = 0;
                        pv.hover_row = None;
                        changed = true;
                    }
                }
                if changed && app.visible {
                    app.render();
                }
            });
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            let hand = USE_HAND_ATOMIC.load(Ordering::Relaxed) != 0;
            if let Ok(cur) = LoadCursorW(None, if hand { IDC_HAND } else { IDC_ARROW }) {
                let _ = SetCursor(cur);
            }
            return LRESULT(1);
        }
        WM_LBUTTONDOWN => {
            let pt = unpack_pt(lparam);
            enum ClickAct {
                None,
                TogglePreview,
                PreviewRow(usize),
                PocketRow(usize),
                LaunchRow(usize),
                PreviewBack,
                PreviewOpen(String),
                PreviewPocket,
                PreviewClose,
                PreviewStepPage(i32),
                PreviewToggleDocMode,
                PreviewDrillDown(PathBuf, String),
            }
            let act = with_app(|app| {
                if app.r_preview_toggle.contains_pt(pt) {
                    return ClickAct::TogglePreview;
                }
                for (i, (rr, er, pr)) in app.r_rows.iter().enumerate() {
                    if pr.contains_pt(pt) {
                        return ClickAct::PocketRow(i);
                    }
                    if er.contains_pt(pt) {
                        return ClickAct::PreviewRow(i);
                    }
                    if rr.contains_pt(pt) {
                        return ClickAct::LaunchRow(i);
                    }
                }
                if let Some(ref pv) = app.preview {
                    if pv.back_btn_rect.contains_pt(pt) {
                        return ClickAct::PreviewBack;
                    }
                    if pv.pocket_btn_rect.contains_pt(pt) {
                        return ClickAct::PreviewPocket;
                    }
                    if pv.open_btn_rect.contains_pt(pt) {
                        return ClickAct::PreviewOpen(
                            pv.current_path.to_string_lossy().into_owned(),
                        );
                    }
                    if pv.close_btn_rect.contains_pt(pt) {
                        return ClickAct::PreviewClose;
                    }
                    if pv.prev_page_rect.contains_pt(pt) {
                        return ClickAct::PreviewStepPage(-1);
                    }
                    if pv.next_page_rect.contains_pt(pt) {
                        return ClickAct::PreviewStepPage(1);
                    }
                    if pv.toggle_mode_rect.contains_pt(pt) {
                        return ClickAct::PreviewToggleDocMode;
                    }
                    if let PreviewContent::FolderList {
                        ref entries,
                        is_archive: false,
                        ..
                    } = pv.content
                    {
                        for (idx, rr) in &pv.row_rects {
                            if rr.contains_pt(pt) {
                                if let Some(ent) = entries.get(*idx) {
                                    return ClickAct::PreviewDrillDown(
                                        ent.path.clone(),
                                        ent.name.clone(),
                                    );
                                }
                            }
                        }
                    }
                }
                ClickAct::None
            })
            .unwrap_or(ClickAct::None);

            match act {
                ClickAct::TogglePreview | ClickAct::PreviewClose => {
                    with_app(|app| app.toggle_fast_preview());
                }
                ClickAct::PreviewRow(i) => {
                    with_app(|app| app.open_preview_for_index(i));
                }
                ClickAct::PocketRow(i) => {
                    with_app(|app| app.send_item_to_pocket(i));
                }
                ClickAct::LaunchRow(i) => {
                    launch_spotlight_item(hwnd, i);
                }
                ClickAct::PreviewBack => {
                    with_app(|app| {
                        app.preview_go_back();
                    });
                }
                ClickAct::PreviewOpen(path) => {
                    launch_path_and_hide(hwnd, path);
                }
                ClickAct::PreviewPocket => {
                    with_app(|app| app.send_preview_item_to_pocket());
                }
                ClickAct::PreviewStepPage(delta) => {
                    with_app(|app| app.preview_step_page(delta));
                }
                ClickAct::PreviewToggleDocMode => {
                    with_app(|app| app.preview_toggle_doc_mode());
                }
                ClickAct::PreviewDrillDown(path, title) => {
                    with_app(|app| app.open_preview_subpath(path, title));
                }
                ClickAct::None => {}
            }
            return LRESULT(0);
        }
        WM_DPICHANGED | WM_DISPLAYCHANGE => {
            with_app(|app| {
                app.dpi = get_window_dpi_scale(hwnd);
                let mon = resolve_target_monitor(app.suite_cfg.target_monitor);
                app.mon_bounds = mon.bounds;
                app.work_area = mon.work_area;
                if app.visible {
                    app.render();
                }
            });
            return LRESULT(0);
        }
        WM_DESTROY => {
            let _ = UnregisterHotKey(hwnd, HOTKEY_ID);
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {
            let tm = TOGGLE_MSG_ATOMIC.load(Ordering::Relaxed);
            let rm = RELOAD_MSG_ATOMIC.load(Ordering::Relaxed);
            let srm = SUITE_RELOAD_MSG_ATOMIC.load(Ordering::Relaxed);
            let am = ACTION_MSG_ATOMIC.load(Ordering::Relaxed);
            let qm = QUIT_ALL_MSG_ATOMIC.load(Ordering::Relaxed);
            let thm = THEME_SYNC_MSG_ATOMIC.load(Ordering::Relaxed);
            if thm != 0 && msg == thm {
                with_app(|app| {
                    app.theme = load_active_theme();
                    if app.visible {
                        app.render();
                    }
                });
                return LRESULT(0);
            }
            if tm != 0 && msg == tm {
                toggle_spotlight_window(hwnd);
                return LRESULT(0);
            }
            if (rm != 0 && msg == rm) || (srm != 0 && msg == srm) {
                let should_hide = with_app(|app| app.apply_suite_settings()).unwrap_or(false);
                if should_hide {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
                return LRESULT(0);
            }
            if (am != 0 && msg == am && wparam.0 == ACT_MODULE_QUIT) || (qm != 0 && msg == qm) {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub fn run() {
    set_dpi_aware();
    let Some(_guard) = acquire_single_instance(MUTEX_SPOTLIGHT, MSG_SPOTLIGHT_TOGGLE) else {
        return;
    };

    let _com = ComInitGuard::init_sta();

    TOGGLE_MSG_ATOMIC.store(register_window_message(MSG_SPOTLIGHT_TOGGLE), Ordering::Relaxed);
    RELOAD_MSG_ATOMIC.store(register_window_message(MSG_SPOTLIGHT_RELOAD), Ordering::Relaxed);
    SUITE_RELOAD_MSG_ATOMIC.store(
        register_window_message(MSG_SUITE_CONFIG_RELOAD),
        Ordering::Relaxed,
    );
    ACTION_MSG_ATOMIC.store(register_window_message(MSG_SPOTLIGHT_ACTION), Ordering::Relaxed);
    QUIT_ALL_MSG_ATOMIC.store(register_window_message(MSG_SUITE_QUIT_ALL), Ordering::Relaxed);
    THEME_SYNC_MSG_ATOMIC.store(register_window_message(MSG_THEME_SYNC), Ordering::Relaxed);

    let suite_cfg = SuiteConfig::load();
    let mon = resolve_target_monitor(suite_cfg.target_monitor);

    unsafe {
        let hinst = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
        let cls = to_wide("AetherSpotlightPaletteClass");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(spotlight_wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: PCWSTR(cls.as_ptr()),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let title = to_wide("Aether Spotlight");
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            PCWSTR(cls.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            mon.work_area.left(),
            mon.work_area.top(),
            10,
            10,
            HWND::default(),
            None,
            hinst,
            None,
        )
        .unwrap_or_default();
        if hwnd.0.is_null() {
            return;
        }
        let _ = ShowWindow(hwnd, SW_HIDE);

        let hk = suite_cfg.hotkey_spotlight;
        if suite_cfg.enable_spotlight && hk.vk != 0 {
            let _ = RegisterHotKey(
                hwnd,
                HOTKEY_ID,
                HOT_KEY_MODIFIERS(hk.mods | MOD_NOREPEAT),
                hk.vk,
            );
        }

        let ql_worker = QuickLookWorker::spawn(hwnd, WM_APP_PREVIEW_READY);

        let app = SpotlightApp {
            hwnd,
            suite_cfg,
            theme: load_active_theme(),
            mon_bounds: mon.bounds,
            work_area: mon.work_area,
            dpi: mon.dpi_scale,
            visible: false,
            query: String::new(),
            pending_surrogate: None,
            index: LocalSearchIndex::from_entries(Vec::new()),
            last_index_built: None,
            index_building: Arc::new(AtomicBool::new(false)),
            index_slot: Arc::new(Mutex::new(None)),
            ev_query_seq: Arc::new(AtomicU64::new(0)),
            ev_results_slot: Arc::new(Mutex::new(None)),
            ql_worker,
            preview_open: false,
            preview: None,
            preview_pane_rect: RectI::empty(),
            r_preview_toggle: RectI::empty(),
            hover_preview_toggle: false,
            results: Vec::new(),
            selected: 0,
            hover_row: None,
            hover_eye: None,
            hover_pocket: None,
            r_rows: Vec::with_capacity(MAX_SPLIT_RESULTS),
            status_hint: String::new(),
            tracking_mouse: false,
            surface: None,
            backdrop: FrostedBackdrop::new(),
        };

        APP.with(|c| *c.borrow_mut() = Some(app));
        // Warm up Spotlight index in the background immediately on module startup so Alt+Space is instant!
        with_app(|a| a.spawn_background_index_rebuild());

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let _ = UnregisterHotKey(hwnd, HOTKEY_ID);
        APP.with(|c| *c.borrow_mut() = None);
        let _ = DestroyWindow(hwnd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn space_toggles_preview_when_query_empty_or_ctrl_held() {
        assert!(should_toggle_preview_on_space(true, false));
        assert!(should_toggle_preview_on_space(true, true));
        assert!(should_toggle_preview_on_space(false, true));
        // Mid-query Space without Ctrl must insert a normal space character:
        assert!(!should_toggle_preview_on_space(false, false));
    }

    #[test]
    fn spotlight_preview_loading_initializes_cleanly() {
        let p = PathBuf::from(r"C:\Temp\demo.rs");
        let pv = SpotlightPreview::loading(p.clone(), "demo.rs".to_string(), Lang::Uk);
        assert_eq!(pv.root_path, p);
        assert_eq!(pv.current_path, p);
        assert!(pv.history.is_empty());
        assert!(!pv.is_paged());
        assert!(matches!(pv.content, PreviewContent::Loading { .. }));
    }
}
