//! Pure Rust spatial grid, auto-shift, lasso selection, and directional navigation math.
//! Zero Win32/GDI+ dependencies — 100% unit-testable.

use crate::gdip::{PointI, RectI};
use crate::win_utils::scale;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridMetrics {
    pub origin_x: i32,
    pub origin_y: i32,
    pub step_x: i32,
    pub step_y: i32,
    pub cols: i32,
    pub rows: i32,
    pub screen_w: i32,
    pub screen_h: i32,
}

impl GridMetrics {
    pub fn new(origin_x: i32, origin_y: i32, step_x: i32, step_y: i32, screen_w: i32, screen_h: i32) -> Self {
        let mut g = Self {
            origin_x,
            origin_y,
            step_x: step_x.max(1),
            step_y: step_y.max(1),
            cols: 1,
            rows: 1,
            screen_w,
            screen_h,
        };
        g.recalc_bounds();
        g
    }

    pub fn recalc_bounds(&mut self) {
        let sx = self.step_x.max(48);
        let sy = self.step_y.max(48);
        self.cols = ((self.screen_w - self.origin_x + (sx / 3)) / sx).max(1);
        self.rows = ((self.screen_h - self.origin_y + (sy / 3)) / sy).max(1);
    }

    pub fn phys_to_col(&self, x: i32) -> i32 {
        let c = (((x - self.origin_x) as f64) / (self.step_x.max(1) as f64)).round() as i32;
        c.clamp(0, (self.cols - 1).max(0))
    }

    pub fn phys_to_row(&self, y: i32) -> i32 {
        let r = (((y - self.origin_y) as f64) / (self.step_y.max(1) as f64)).round() as i32;
        r.clamp(0, (self.rows - 1).max(0))
    }

    pub fn col_to_phys_x(&self, c: i32) -> i32 {
        self.origin_x + c * self.step_x
    }

    pub fn row_to_phys_y(&self, r: i32) -> i32 {
        self.origin_y + r * self.step_y
    }

    pub fn compute_hit_rect(&self, phys_x: i32, phys_y: i32, dpi: f32) -> RectI {
        let tile_w = scale(76.0, dpi);
        let tile_h = scale(84.0, dpi);
        let cx = phys_x.clamp(0, (self.screen_w - tile_w - 4).max(0));
        let cy = phys_y.clamp(0, (self.screen_h - tile_h - 4).max(0));
        RectI::new(cx, cy, tile_w, tile_h)
    }
}

pub fn find_nearest_free_slot(cells: &[Option<usize>], start: usize) -> Option<usize> {
    let len = cells.len();
    for d in 1..len {
        if start + d < len && cells[start + d].is_none() {
            return Some(start + d);
        }
        if start >= d && cells[start - d].is_none() {
            return Some(start - d);
        }
    }
    None
}

/// Computes new `(item_idx, new_x, new_y)` positions when dragging `moved_idx` to `(drop_x, drop_y)`
/// in Grid Snap + Auto-Shift mode.
/// Only touches `moved_idx` and icons that actually collide/shift — never rebuilds unrelated icons.
pub fn compute_auto_shift_positions(
    grid: &GridMetrics,
    positions: &[(i32, i32)],
    moved_idx: usize,
    drop_x: i32,
    drop_y: i32,
) -> Vec<(usize, i32, i32)> {
    if moved_idx >= positions.len() {
        return Vec::new();
    }
    let orig_col = grid.phys_to_col(positions[moved_idx].0);
    let orig_row = grid.phys_to_row(positions[moved_idx].1);
    let target_col = grid.phys_to_col(drop_x);
    let target_row = grid.phys_to_row(drop_y);

    let rows = grid.rows.max(1) as usize;
    let total = (grid.cols.max(1) as usize) * rows;
    let mut cells: Vec<Option<usize>> = vec![None; total];
    let mut initial_cell: Vec<Option<usize>> = vec![None; positions.len()];

    for (i, &(px, py)) in positions.iter().enumerate() {
        if i == moved_idx {
            continue;
        }
        let idx = (grid.phys_to_col(px) as usize) * rows + (grid.phys_to_row(py) as usize);
        if idx < total && cells[idx].is_none() {
            cells[idx] = Some(i);
            initial_cell[i] = Some(idx);
        }
    }

    let target_idx = ((target_col as usize) * rows + (target_row as usize)).min(total - 1);
    let orig_idx = ((orig_col as usize) * rows + (orig_row as usize)).min(total - 1);

    if cells[target_idx].is_none() {
        // Fast path: target cell is empty — only move the dragged icon, never touch anything else!
        let nx = grid.col_to_phys_x((target_idx / rows) as i32);
        let ny = grid.row_to_phys_y((target_idx % rows) as i32);
        return vec![(moved_idx, nx, ny)];
    }

    if target_col == orig_col && cells[orig_idx].is_none() && orig_row != target_row {
        let tc = target_col as usize;
        let tr = target_row as usize;
        let orow = orig_row as usize;
        if tr < orow {
            let mut gap_r = orow;
            for r in (tr + 1)..=orow {
                if cells[tc * rows + r].is_none() {
                    gap_r = r;
                    break;
                }
            }
            for r in ((tr + 1)..=gap_r).rev() {
                cells[tc * rows + r] = cells[tc * rows + (r - 1)];
            }
        } else {
            let mut gap_r = orow;
            for r in (orow..tr).rev() {
                if cells[tc * rows + r].is_none() {
                    gap_r = r;
                    break;
                }
            }
            for r in gap_r..tr {
                cells[tc * rows + r] = cells[tc * rows + (r + 1)];
            }
        }
        cells[target_idx] = Some(moved_idx);
    } else if let Some(free_fwd) = ((target_idx + 1)..total).find(|&idx| cells[idx].is_none()) {
        for idx in ((target_idx + 1)..=free_fwd).rev() {
            cells[idx] = cells[idx - 1];
        }
        cells[target_idx] = Some(moved_idx);
    } else if let Some(free_bwd) = (0..target_idx).rev().find(|&idx| cells[idx].is_none()) {
        for idx in free_bwd..target_idx {
            cells[idx] = cells[idx + 1];
        }
        cells[target_idx] = Some(moved_idx);
    } else {
        let nx = grid.col_to_phys_x((target_idx / rows) as i32);
        let ny = grid.row_to_phys_y((target_idx % rows) as i32);
        return vec![(moved_idx, nx, ny)];
    }

    let mut updates = Vec::new();
    for (idx, slot) in cells.iter().enumerate() {
        let Some(item_idx) = *slot else {
            continue;
        };
        // Only emit updates for the dragged item or items whose cell actually shifted!
        if item_idx == moved_idx || initial_cell[item_idx] != Some(idx) {
            let nx = grid.col_to_phys_x((idx / rows) as i32);
            let ny = grid.row_to_phys_y((idx % rows) as i32);
            updates.push((item_idx, nx, ny));
        }
    }
    updates
}

/// Computes aligned grid positions for all items, resolving collisions to nearest free slots.
pub fn compute_align_all_positions(
    grid: &GridMetrics,
    positions: &[(i32, i32)],
) -> Vec<(usize, i32, i32)> {
    let rows = grid.rows.max(1) as usize;
    let total = (grid.cols.max(1) as usize) * rows;
    let mut cells: Vec<Option<usize>> = vec![None; total];
    let mut updates = Vec::new();

    for (i, &(px, py)) in positions.iter().enumerate() {
        let mut idx = ((grid.phys_to_col(px) as usize) * rows + (grid.phys_to_row(py) as usize))
            .min(total - 1);
        if cells[idx].is_some() {
            let Some(free) = find_nearest_free_slot(&cells, idx) else {
                continue;
            };
            idx = free;
        }
        cells[idx] = Some(i);
        let nx = grid.col_to_phys_x((idx / rows) as i32);
        let ny = grid.row_to_phys_y((idx % rows) as i32);
        if px != nx || py != ny {
            updates.push((i, nx, ny));
        }
    }
    updates
}

pub fn compute_lasso_rect(start: PointI, cur: PointI) -> RectI {
    let x0 = start.x.min(cur.x);
    let y0 = start.y.min(cur.y);
    let x1 = start.x.max(cur.x);
    let y1 = start.y.max(cur.y);
    RectI::new(x0, y0, (x1 - x0).max(1), (y1 - y0).max(1))
}

pub fn rects_intersect(a: RectI, b: RectI) -> bool {
    a.x < b.right() && a.right() > b.x && a.y < b.bottom() && a.bottom() > b.y
}

pub fn select_indices_in_lasso(hit_rects: &[RectI], lasso: RectI) -> Vec<usize> {
    hit_rects
        .iter()
        .enumerate()
        .filter(|(_, &r)| rects_intersect(r, lasso))
        .map(|(i, _)| i)
        .collect()
}

pub fn find_arrow_nav_target(
    hit_rects: &[RectI],
    candidates: &[usize],
    cur_selected: Option<usize>,
    dir_x: i32,
    dir_y: i32,
) -> Option<usize> {
    if candidates.is_empty() {
        return None;
    }
    let Some(cur) = cur_selected.filter(|c| candidates.contains(c)) else {
        return Some(candidates[0]);
    };
    let cx = hit_rects[cur].x + hit_rects[cur].width / 2;
    let cy = hit_rects[cur].y + hit_rects[cur].height / 2;

    let mut best: Option<(usize, i64)> = None;
    for &idx in candidates {
        if idx == cur {
            continue;
        }
        let ix = hit_rects[idx].x + hit_rects[idx].width / 2;
        let iy = hit_rects[idx].y + hit_rects[idx].height / 2;
        let dx = ix - cx;
        let dy = iy - cy;
        let primary = dx * dir_x + dy * dir_y;
        if primary <= 12 {
            continue;
        }
        let cross = if dir_x != 0 { dy.abs() } else { dx.abs() };
        let score = (primary as i64) + (cross as i64) * 3;
        if best.map_or(true, |(_, bs)| score < bs) {
            best = Some((idx, score));
        }
    }
    best.map(|(idx, _)| idx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_auto_shift_pushes_occupied_slot_down_without_overlap() {
        let grid = GridMetrics::new(20, 20, 100, 100, 1920, 1040);
        // Item 0 at (col 0, row 0), Item 1 at (col 0, row 1), Item 2 at (col 0, row 2)
        let mut pos = vec![(20, 20), (20, 120), (20, 220)];

        // Move item 2 onto item 0's slot (col 0, row 0) -> 0 shifts to row 1, 1 shifts to row 2
        let updates = compute_auto_shift_positions(&grid, &pos, 2, 20, 20);
        for (idx, nx, ny) in updates {
            pos[idx] = (nx, ny);
        }
        assert_eq!(pos[2], (20, 20));
        assert_eq!(pos[0], (20, 120));
        assert_eq!(pos[1], (20, 220));
    }

    #[test]
    fn moving_one_icon_never_rebuilds_unrelated_offgrid_icons() {
        let grid = GridMetrics::new(14, 2, 76, 100, 1920, 1040);
        // Item 0 & 1 are slightly off-grid; Item 2 is dragged to an empty cell (col 5, row 3)
        let pos = vec![(19, 8), (95, 109), (14, 202)];
        let updates = compute_auto_shift_positions(&grid, &pos, 2, 14 + 5 * 76, 2 + 3 * 100);
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0], (2, 14 + 5 * 76, 2 + 3 * 100));
    }

    #[test]
    fn align_all_resolves_duplicate_positions_to_distinct_cells() {
        let grid = GridMetrics::new(20, 20, 100, 100, 1920, 1040);
        let mut pos = vec![(25, 25), (26, 26), (220, 220)];
        let updates = compute_align_all_positions(&grid, &pos);
        for (idx, nx, ny) in updates {
            pos[idx] = (nx, ny);
        }
        assert_eq!(pos[0], (20, 20));
        assert_ne!(pos[1], pos[0]);
        assert_eq!(pos[1], (20, 120));
        assert_eq!(pos[2], (220, 220));
    }

    #[test]
    fn lasso_selection_normalizes_reverse_drag_and_picks_intersecting_items() {
        let r = compute_lasso_rect(PointI::new(250, 250), PointI::new(10, 10));
        assert_eq!(r, RectI::new(10, 10, 240, 240));
        let rects = vec![
            RectI::new(20, 20, 76, 84),
            RectI::new(120, 120, 76, 84),
            RectI::new(500, 500, 76, 84),
        ];
        assert_eq!(select_indices_in_lasso(&rects, r), vec![0, 1]);
    }

    #[test]
    fn arrow_navigation_selects_closest_item_in_direction() {
        let rects = vec![
            RectI::new(20, 20, 76, 84),
            RectI::new(20, 120, 76, 84),
            RectI::new(120, 20, 76, 84),
        ];
        assert_eq!(find_arrow_nav_target(&rects, &[0, 1, 2], Some(0), 0, 1), Some(1));
        assert_eq!(find_arrow_nav_target(&rects, &[0, 1, 2], Some(0), 1, 0), Some(2));
    }
}
