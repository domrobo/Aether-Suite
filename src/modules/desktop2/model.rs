//! Data models for Desktop 2.0 (spatial items, selection, Quick Look model, context menu).

use std::collections::HashSet;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::HWND;

use crate::gdip::{Bitmap, PointI, RectI};
use crate::services::preview::PreviewContent;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub struct SavedIconPos {
    pub key: String,
    pub phys_x: i32,
    pub phys_y: i32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub struct CachedLayoutItem {
    pub key: String,
    pub display_name: String,
    pub parsing_path: String,
    pub phys_x: i32,
    pub phys_y: i32,
    pub icon_png_name: String,
}

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(rename_all = "PascalCase")]
pub struct CachedLayoutFile {
    pub grid_origin_x: i32,
    pub grid_origin_y: i32,
    pub grid_step_x: i32,
    pub grid_step_y: i32,
    pub items: Vec<CachedLayoutItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct D2BgKey {
    pub screen_w: i32,
    pub screen_h: i32,
    pub blur_enabled: bool,
    pub blur_opacity: u8,
    pub backdrop_alpha: i32,
    pub glass_tint_index: i32,
    pub bg_top: u32,
    pub bg_bot: u32,
    pub backdrop_rev: u64,
}

pub struct SpatialDesktopItem {
    pub key: String,
    pub display_name: String,
    pub parsing_path: String,
    pub phys_x: i32,
    pub phys_y: i32,
    pub icon_png_name: String,
    pub icon_bitmap: Option<Bitmap>,
    pub hit_rect: RectI,
    /// Cached pre-rendered icon + drop-shadow + text tile (rebuilt only on DPI change).
    pub tile_bmp: Option<Bitmap>,
    pub tile_dpi_bits: u32,
}

/// Pure Win32-free projection of a desktop item used by `Desktop2ViewModel` and `grid.rs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopItemMeta {
    pub key: String,
    pub display_name: String,
    pub parsing_path: String,
    pub phys_x: i32,
    pub phys_y: i32,
    pub hit_rect: RectI,
}

/// Pure multi-selection & lasso state.
#[derive(Clone, Debug, Default)]
pub struct SelectionState {
    pub selected_idx: Option<usize>,
    pub selected_set: HashSet<usize>,
    pub lasso_down: bool,
    pub lasso_active: bool,
    pub lasso_start: PointI,
    pub lasso_cur: PointI,
}

/// Pure Quick Look request & navigation state (Win32/Bitmap-free for ViewModel testing).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickLookModel {
    pub active_req_id: u64,
    pub item_idx: usize,
    pub current_path: PathBuf,
    pub title: String,
    pub subtitle: String,
    pub history: Vec<(PathBuf, String)>,
    pub loading: bool,
    pub scroll: usize,
    pub page_index: u32,
    pub page_count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    OpenItem,
    OpenItemAdmin,
    TogglePinFavorite,
    RenameItem,
    DeleteItem,
    ShowInExplorer,
    NativeExplorerMenu,
    RestoreBaseline,
    SaveBaseline,
    ToggleSingleClick,
    ToggleTopEdge,
    ToggleStartup,
    CreateNewFolder,
    ResyncExplorer,
    ToggleClassicIcons,
    OpenLauncher,
    ExitApp,
}

#[derive(Clone)]
pub struct AetherMenuRow {
    pub kind: &'static str, // "header", "seg", "slider", "swatches", "sep", "action", "toggle"
    pub text: String,
    pub icon_glyph: &'static str,
    pub is_accent: bool,
    pub is_danger: bool,
    pub action: Option<MenuAction>,
    pub bounds: RectI,
}

impl AetherMenuRow {
    pub fn simple(kind: &'static str) -> Self {
        Self {
            kind,
            text: String::new(),
            icon_glyph: "",
            is_accent: false,
            is_danger: false,
            action: None,
            bounds: RectI::empty(),
        }
    }
}

pub struct MenuState {
    pub hwnd: HWND,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub menu_w: i32,
    pub menu_h: i32,
    pub shadow_pad: i32,
    pub rows: Vec<AetherMenuRow>,
    pub hover_row: i32,
    pub hover_sub: i32,
    pub dragging_slider: bool,
    pub tracking_mouse: bool,
    pub slider_track_rect: RectI,
    pub seg_left_rect: RectI,
    pub seg_right_rect: RectI,
    pub swatch_rects: [RectI; 3],
    pub bmp: Option<Bitmap>,
}

pub struct SensorState {
    pub hwnd: HWND,
    pub bounds: RectI,
    pub bmp_idle: Option<Bitmap>,
    pub bmp_hover: Option<Bitmap>,
    pub tracking_mouse: bool,
}

pub struct QuickLookState {
    pub item_idx: usize,
    pub current_path: PathBuf,
    pub history: Vec<(PathBuf, String)>,
    pub title: String,
    pub subtitle: String,
    pub content: PreviewContent,
    pub scroll: usize,
    pub hover_row: Option<usize>,
    pub hover_btn: i32,
    pub card_rect: RectI,
    pub back_btn_rect: RectI,
    pub open_btn_rect: RectI,
    pub close_btn_rect: RectI,
    pub pdf_prev_rect: RectI,
    pub pdf_next_rect: RectI,
    pub toggle_mode_rect: RectI,
    pub row_rects: Vec<(usize, RectI)>,
}
