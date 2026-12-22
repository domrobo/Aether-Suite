//! Pure Rust ViewModel for Desktop 2.0 (0 Win32/GDI+ calls; 100% unit-testable).
//! Manages Grid auto-shift, Free-mode drag, Lasso selection, Pinned Dock, F2 inline rename,
//! quick search, and asynchronous Quick Look `req_id` stale-response filtering.

use std::path::{Path, PathBuf};

use crate::gdip::{PointI, RectI};
use crate::modules::desktop2::grid::{
    compute_align_all_positions, compute_auto_shift_positions, compute_lasso_rect,
    find_arrow_nav_target, select_indices_in_lasso, GridMetrics,
};
use crate::modules::desktop2::model::{DesktopItemMeta, QuickLookModel, SelectionState};
use crate::suite_ipc::VeilConfig;

#[derive(Debug, Clone)]
pub enum D2Cmd {
    TogglePin(usize),
    DropItem {
        idx: usize,
        drop_x: i32,
        drop_y: i32,
    },
    MoveSelectedGroup {
        dx: i32,
        dy: i32,
    },
    ApplyLasso {
        start: PointI,
        cur: PointI,
    },
    NavigateArrow {
        dir_x: i32,
        dir_y: i32,
    },
    StartRenameSelected,
    RenamePushChar(char),
    RenameBackspace,
    CommitRename,
    CancelRename,
    QuickSearchPush(char),
    QuickSearchBackspace,
    OpenQuickLookLoading {
        req_id: u64,
        item_idx: usize,
        path: PathBuf,
        title: String,
    },
    ApplyQuickLookBuilt {
        req_id: u64,
        path: PathBuf,
        subtitle: String,
        page_count: u32,
    },
    ApplyQuickLookPage {
        req_id: u64,
        page_index: u32,
    },
    CloseQuickLook,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum D2Effect {
    SaveConfig,
    SaveLayoutCache,
    CommitExplorerPositions(Vec<(String, i32, i32)>),
    RenameOnDisk { src: PathBuf, dst: PathBuf, final_name: String },
    ShowToast(String),
    Redraw,
}

/// Computes the target renamed filename preserving the original file extension unless explicitly supplied.
pub fn compute_renamed_path(src: &Path, new_name_raw: &str) -> Option<(PathBuf, String)> {
    let trimmed = new_name_raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parent = src.parent()?;
    let final_name = if let Some(ext) = src.extension().and_then(|e| e.to_str()) {
        let dot_ext = format!(".{}", ext);
        if trimmed.to_lowercase().ends_with(&dot_ext.to_lowercase()) {
            trimmed.to_string()
        } else {
            format!("{}{}", trimmed, dot_ext)
        }
    } else {
        trimmed.to_string()
    };
    let dst = parent.join(&final_name);
    if dst == src {
        None
    } else {
        Some((dst, final_name))
    }
}

pub struct Desktop2ViewModel {
    pub cfg: VeilConfig,
    pub grid: GridMetrics,
    pub dpi: f32,
    pub items: Vec<DesktopItemMeta>,
    pub selection: SelectionState,
    pub rename_idx: Option<usize>,
    pub rename_buffer: String,
    pub type_buffer: String,
    pub quick_look: Option<QuickLookModel>,
}

impl Desktop2ViewModel {
    pub fn new(cfg: VeilConfig, grid: GridMetrics, dpi: f32, items: Vec<DesktopItemMeta>) -> Self {
        let mut vm = Self {
            cfg,
            grid,
            dpi,
            items,
            selection: SelectionState::default(),
            rename_idx: None,
            rename_buffer: String::new(),
            type_buffer: String::new(),
            quick_look: None,
        };
        vm.update_all_hit_rects();
        vm
    }

    pub fn update_all_hit_rects(&mut self) {
        for it in &mut self.items {
            it.hit_rect = self.grid.compute_hit_rect(it.phys_x, it.phys_y, self.dpi);
        }
    }

    pub fn is_item_pinned(&self, idx: usize) -> bool {
        let Some(it) = self.items.get(idx) else {
            return false;
        };
        let kl = it.key.to_lowercase();
        self.cfg
            .pinned_keys
            .iter()
            .any(|k| k.to_lowercase() == kl)
    }

    pub fn dispatch(&mut self, cmd: D2Cmd) -> Vec<D2Effect> {
        let mut effects = Vec::new();
        match cmd {
            D2Cmd::TogglePin(idx) => {
                let Some(it) = self.items.get(idx) else {
                    return effects;
                };
                let key = it.key.clone();
                let kl = key.to_lowercase();
                if let Some(pos) = self
                    .cfg
                    .pinned_keys
                    .iter()
                    .position(|k| k.to_lowercase() == kl)
                {
                    self.cfg.pinned_keys.remove(pos);
                    effects.push(D2Effect::SaveConfig);
                    effects.push(D2Effect::ShowToast("Прибрано з Обраних".into()));
                } else {
                    self.cfg.pinned_keys.push(key);
                    effects.push(D2Effect::SaveConfig);
                    effects.push(D2Effect::ShowToast("★ Закріплено в Обраних".into()));
                }
            }
            D2Cmd::DropItem { idx, drop_x, drop_y } => {
                if idx >= self.items.len() {
                    return effects;
                }
                if self.cfg.grid_snap_mode {
                    let cur_pos: Vec<(i32, i32)> =
                        self.items.iter().map(|it| (it.phys_x, it.phys_y)).collect();
                    let updates = compute_auto_shift_positions(&self.grid, &cur_pos, idx, drop_x, drop_y);
                    let mut changed = Vec::new();
                    for (item_idx, nx, ny) in updates {
                        self.items[item_idx].phys_x = nx;
                        self.items[item_idx].phys_y = ny;
                        self.items[item_idx].hit_rect =
                            self.grid.compute_hit_rect(nx, ny, self.dpi);
                        changed.push((self.items[item_idx].parsing_path.clone(), nx, ny));
                    }
                    effects.push(D2Effect::Redraw);
                    effects.push(D2Effect::SaveLayoutCache);
                    if !changed.is_empty() {
                        effects.push(D2Effect::CommitExplorerPositions(changed));
                    }
                } else {
                    // Free mode: place directly clamped to screen work area
                    let hr = self.grid.compute_hit_rect(drop_x, drop_y, self.dpi);
                    self.items[idx].phys_x = hr.x;
                    self.items[idx].phys_y = hr.y;
                    self.items[idx].hit_rect = hr;
                    effects.push(D2Effect::Redraw);
                    effects.push(D2Effect::SaveLayoutCache);
                    effects.push(D2Effect::CommitExplorerPositions(vec![(
                        self.items[idx].parsing_path.clone(),
                        hr.x,
                        hr.y,
                    )]));
                }
            }
            D2Cmd::MoveSelectedGroup { dx, dy } => {
                let mut indices: Vec<usize> = self.selection.selected_set.iter().copied().collect();
                indices.sort_unstable();
                let mut changed = Vec::new();
                for idx in indices {
                    if let Some(it) = self.items.get_mut(idx) {
                        let hw = it.hit_rect.width;
                        let hh = it.hit_rect.height;
                        let nx = (it.phys_x + dx).clamp(0, (self.grid.screen_w - hw).max(0));
                        let ny = (it.phys_y + dy).clamp(0, (self.grid.screen_h - hh).max(0));
                        it.phys_x = nx;
                        it.phys_y = ny;
                        it.hit_rect = RectI::new(nx, ny, hw, hh);
                        changed.push((it.parsing_path.clone(), nx, ny));
                    }
                }
                if self.cfg.grid_snap_mode {
                    let cur_pos: Vec<(i32, i32)> =
                        self.items.iter().map(|it| (it.phys_x, it.phys_y)).collect();
                    let updates = compute_align_all_positions(&self.grid, &cur_pos);
                    changed.clear();
                    for (item_idx, nx, ny) in updates {
                        self.items[item_idx].phys_x = nx;
                        self.items[item_idx].phys_y = ny;
                        self.items[item_idx].hit_rect =
                            self.grid.compute_hit_rect(nx, ny, self.dpi);
                        changed.push((self.items[item_idx].parsing_path.clone(), nx, ny));
                    }
                }
                effects.push(D2Effect::Redraw);
                effects.push(D2Effect::SaveLayoutCache);
                if !changed.is_empty() {
                    effects.push(D2Effect::CommitExplorerPositions(changed));
                }
            }
            D2Cmd::ApplyLasso { start, cur } => {
                self.selection.lasso_start = start;
                self.selection.lasso_cur = cur;
                self.selection.lasso_active = true;
                let lr = compute_lasso_rect(start, cur);
                let rects: Vec<RectI> = self.items.iter().map(|it| it.hit_rect).collect();
                let hit = select_indices_in_lasso(&rects, lr);
                self.selection.selected_set = hit.iter().copied().collect();
                self.selection.selected_idx = hit.first().copied();
                effects.push(D2Effect::Redraw);
            }
            D2Cmd::NavigateArrow { dir_x, dir_y } => {
                let filtering = !self.type_buffer.is_empty();
                let q = self.type_buffer.to_lowercase();
                let candidates: Vec<usize> = self
                    .items
                    .iter()
                    .enumerate()
                    .filter(|(_, it)| !filtering || it.display_name.to_lowercase().contains(&q))
                    .map(|(i, _)| i)
                    .collect();
                let rects: Vec<RectI> = self.items.iter().map(|it| it.hit_rect).collect();
                if let Some(next_idx) = find_arrow_nav_target(
                    &rects,
                    &candidates,
                    self.selection.selected_idx,
                    dir_x,
                    dir_y,
                ) {
                    self.selection.selected_idx = Some(next_idx);
                    self.selection.selected_set.clear();
                    self.selection.selected_set.insert(next_idx);
                    effects.push(D2Effect::Redraw);
                }
            }
            D2Cmd::StartRenameSelected => {
                let Some(idx) = self.selection.selected_idx else {
                    return effects;
                };
                let Some(it) = self.items.get(idx) else {
                    return effects;
                };
                if it.parsing_path.is_empty() || it.parsing_path.starts_with("::") {
                    effects.push(D2Effect::ShowToast(
                        "Системний ярлик не можна перейменувати".into(),
                    ));
                    return effects;
                }
                self.rename_idx = Some(idx);
                self.rename_buffer = it.display_name.clone();
                self.type_buffer.clear();
                effects.push(D2Effect::Redraw);
            }
            D2Cmd::RenamePushChar(ch) => {
                if self.rename_idx.is_some() {
                    self.rename_buffer.push(ch);
                    effects.push(D2Effect::Redraw);
                }
            }
            D2Cmd::RenameBackspace => {
                if self.rename_idx.is_some() {
                    self.rename_buffer.pop();
                    effects.push(D2Effect::Redraw);
                }
            }
            D2Cmd::CommitRename => {
                let Some(idx) = self.rename_idx.take() else {
                    return effects;
                };
                let raw = std::mem::take(&mut self.rename_buffer);
                if let Some(it) = self.items.get(idx) {
                    let src = PathBuf::from(&it.parsing_path);
                    if let Some((dst, final_name)) = compute_renamed_path(&src, &raw) {
                        effects.push(D2Effect::RenameOnDisk {
                            src,
                            dst,
                            final_name,
                        });
                        return effects;
                    }
                }
                effects.push(D2Effect::Redraw);
            }
            D2Cmd::CancelRename => {
                if self.rename_idx.take().is_some() {
                    self.rename_buffer.clear();
                    effects.push(D2Effect::Redraw);
                }
            }
            D2Cmd::QuickSearchPush(ch) => {
                self.type_buffer.push(ch);
                let q = self.type_buffer.to_lowercase();
                if let Some((i, _)) = self
                    .items
                    .iter()
                    .enumerate()
                    .find(|(_, it)| it.display_name.to_lowercase().contains(&q))
                {
                    self.selection.selected_idx = Some(i);
                }
                effects.push(D2Effect::Redraw);
            }
            D2Cmd::QuickSearchBackspace => {
                self.type_buffer.pop();
                effects.push(D2Effect::Redraw);
            }
            D2Cmd::OpenQuickLookLoading {
                req_id,
                item_idx,
                path,
                title,
            } => {
                self.quick_look = Some(QuickLookModel {
                    active_req_id: req_id,
                    item_idx,
                    current_path: path,
                    title,
                    subtitle: String::new(),
                    history: Vec::new(),
                    loading: true,
                    scroll: 0,
                    page_index: 0,
                    page_count: 0,
                });
                effects.push(D2Effect::Redraw);
            }
            D2Cmd::ApplyQuickLookBuilt {
                req_id,
                path,
                subtitle,
                page_count,
            } => {
                if let Some(ref mut ql) = self.quick_look {
                    if ql.active_req_id != req_id {
                        // Ignore stale async worker responses
                        return effects;
                    }
                    ql.current_path = path;
                    ql.subtitle = subtitle;
                    ql.loading = false;
                    ql.scroll = 0;
                    ql.page_index = 0;
                    ql.page_count = page_count;
                    effects.push(D2Effect::Redraw);
                }
            }
            D2Cmd::ApplyQuickLookPage { req_id, page_index } => {
                if let Some(ref mut ql) = self.quick_look {
                    if ql.active_req_id != req_id {
                        return effects;
                    }
                    ql.page_index = page_index;
                    effects.push(D2Effect::Redraw);
                }
            }
            D2Cmd::CloseQuickLook => {
                if self.quick_look.take().is_some() {
                    effects.push(D2Effect::Redraw);
                }
            }
        }
        effects
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_items() -> Vec<DesktopItemMeta> {
        vec![
            DesktopItemMeta {
                key: r"C:\Users\Test\Desktop\report.docx".into(),
                display_name: "report".into(),
                parsing_path: r"C:\Users\Test\Desktop\report.docx".into(),
                phys_x: 20,
                phys_y: 20,
                hit_rect: RectI::empty(),
            },
            DesktopItemMeta {
                key: r"C:\Users\Test\Desktop\notes.txt".into(),
                display_name: "notes".into(),
                parsing_path: r"C:\Users\Test\Desktop\notes.txt".into(),
                phys_x: 20,
                phys_y: 120,
                hit_rect: RectI::empty(),
            },
            DesktopItemMeta {
                key: "virtual:Recycle Bin".into(),
                display_name: "Кошик".into(),
                parsing_path: "::recycle".into(),
                phys_x: 120,
                phys_y: 20,
                hit_rect: RectI::empty(),
            },
        ]
    }

    fn make_vm(grid_snap: bool) -> Desktop2ViewModel {
        let mut cfg = VeilConfig::default();
        cfg.grid_snap_mode = grid_snap;
        let grid = GridMetrics::new(20, 20, 100, 100, 1920, 1040);
        Desktop2ViewModel::new(cfg, grid, 1.0, sample_items())
    }

    #[test]
    fn grid_auto_shift_vs_free_mode_drop() {
        let mut vm_grid = make_vm(true);
        let fx = vm_grid.dispatch(D2Cmd::DropItem {
            idx: 1,
            drop_x: 20,
            drop_y: 20,
        });
        assert_eq!((vm_grid.items[1].phys_x, vm_grid.items[1].phys_y), (20, 20));
        assert_eq!((vm_grid.items[0].phys_x, vm_grid.items[0].phys_y), (20, 120));
        assert!(fx.iter().any(|e| matches!(e, D2Effect::CommitExplorerPositions(_))));

        let mut vm_free = make_vm(false);
        let _ = vm_free.dispatch(D2Cmd::DropItem {
            idx: 1,
            drop_x: 333,
            drop_y: 444,
        });
        assert_eq!((vm_free.items[1].phys_x, vm_free.items[1].phys_y), (333, 444));
        // Item 0 untouched in free mode
        assert_eq!((vm_free.items[0].phys_x, vm_free.items[0].phys_y), (20, 20));
    }

    #[test]
    fn lasso_and_pinned_dock_and_f2_rename_work_end_to_end() {
        let mut vm = make_vm(false);
        let _ = vm.dispatch(D2Cmd::ApplyLasso {
            start: PointI::new(0, 0),
            cur: PointI::new(110, 210),
        });
        assert!(vm.selection.selected_set.contains(&0));
        assert!(vm.selection.selected_set.contains(&1));
        assert!(!vm.selection.selected_set.contains(&2));

        // Pin & unpin favorite
        assert!(!vm.is_item_pinned(0));
        let fx_pin = vm.dispatch(D2Cmd::TogglePin(0));
        assert!(vm.is_item_pinned(0));
        assert!(fx_pin.contains(&D2Effect::SaveConfig));
        let _ = vm.dispatch(D2Cmd::TogglePin(0));
        assert!(!vm.is_item_pinned(0));

        // F2 rename preserves .docx extension
        vm.selection.selected_idx = Some(0);
        let _ = vm.dispatch(D2Cmd::StartRenameSelected);
        assert_eq!(vm.rename_idx, Some(0));
        vm.rename_buffer = "final_report".into();
        let fx_ren = vm.dispatch(D2Cmd::CommitRename);
        assert_eq!(
            fx_ren,
            vec![D2Effect::RenameOnDisk {
                src: PathBuf::from(r"C:\Users\Test\Desktop\report.docx"),
                dst: PathBuf::from(r"C:\Users\Test\Desktop\final_report.docx"),
                final_name: "final_report.docx".into(),
            }]
        );

        // System shell virtual item cannot be renamed
        vm.selection.selected_idx = Some(2);
        let fx_sys = vm.dispatch(D2Cmd::StartRenameSelected);
        assert!(vm.rename_idx.is_none());
        assert!(fx_sys.iter().any(|e| matches!(e, D2Effect::ShowToast(_))));
    }

    #[test]
    fn async_quick_look_ignores_stale_request_ids() {
        let mut vm = make_vm(true);
        let _ = vm.dispatch(D2Cmd::OpenQuickLookLoading {
            req_id: 5,
            item_idx: 0,
            path: PathBuf::from("a.pdf"),
            title: "a.pdf".into(),
        });
        // User quickly switches to another file (req_id = 6)
        let _ = vm.dispatch(D2Cmd::OpenQuickLookLoading {
            req_id: 6,
            item_idx: 1,
            path: PathBuf::from("b.pdf"),
            title: "b.pdf".into(),
        });

        // Stale response for req_id = 5 must be completely ignored!
        let stale_fx = vm.dispatch(D2Cmd::ApplyQuickLookBuilt {
            req_id: 5,
            path: PathBuf::from("a.pdf"),
            subtitle: "stale".into(),
            page_count: 10,
        });
        assert!(stale_fx.is_empty());
        assert!(vm.quick_look.as_ref().unwrap().loading);
        assert_eq!(vm.quick_look.as_ref().unwrap().current_path, PathBuf::from("b.pdf"));

        // Fresh response for req_id = 6 is accepted
        let fresh_fx = vm.dispatch(D2Cmd::ApplyQuickLookBuilt {
            req_id: 6,
            path: PathBuf::from("b.pdf"),
            subtitle: ".pdf • 3 pp.".into(),
            page_count: 3,
        });
        assert_eq!(fresh_fx, vec![D2Effect::Redraw]);
        let ql = vm.quick_look.as_ref().unwrap();
        assert!(!ql.loading);
        assert_eq!(ql.page_count, 3);
    }
}
