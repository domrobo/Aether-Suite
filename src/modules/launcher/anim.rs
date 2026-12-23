//! Frame-rate independent smooth animation engine for Aether Suite Launcher.
//! Uses exponential damping (`1 - exp(-k * dt)`) so scrolling, tab indicator glide,
//! toggle switch knobs, toast slide-in, and window fade feel silky on 60/120/144/240 Hz displays
//! while automatically stopping the animation timer at 0% CPU once settled.

use std::collections::HashMap;
use std::time::Instant;

use crate::gdip::Color;

use super::model::HitId;

#[inline]
pub fn damp(current: f32, target: f32, speed: f32, dt: f32) -> f32 {
    let alpha = 1.0 - (-speed * dt.clamp(0.0, 0.05)).exp();
    current + (target - current) * alpha
}

#[inline]
pub fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 {
        ((x as f32) + ((y as f32) - (x as f32)) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color::argb(
        mix(a.a(), b.a()),
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
    )
}

pub struct LauncherAnim {
    pub last_tick: Instant,

    // Smooth wheel scrolling
    pub scroll_cur: f32,
    pub scroll_target: f32,

    // Sidebar sliding active pill (0.0..=3.0) + content subtle slide-in
    pub tab_pos: f32,
    pub tab_target: f32,
    pub tab_enter_offset: f32,

    // Window fade-in / fade-out (0.0 = hidden, 1.0 = fully visible)
    pub win_alpha: f32,
    pub win_alpha_target: f32,
    pub hiding_pending: bool,

    // Toast slide & fade (0.0 = hidden, 1.0 = visible)
    pub toast_t: f32,
    pub toast_target: f32,

    // Smooth toggle switch positions (HitId -> 0.0..=1.0)
    toggles_cur: HashMap<HitId, f32>,
    toggles_target: HashMap<HitId, f32>,

    // Smooth hover fade for interactive controls (HitId -> 0.0..=1.0)
    hovers_cur: HashMap<HitId, f32>,
    hovers_target: HashMap<HitId, f32>,

    // Smooth expand/collapse for Launcher & Widget blur sliders (0.0..=1.0)
    pub launcher_blur_expand: f32,
    pub launcher_blur_expand_target: f32,
    launcher_blur_expand_init: bool,
    pub blur_expand: f32,
    pub blur_expand_target: f32,
    blur_expand_init: bool,

    // Smooth expand/collapse for 30-language picker grid (0.0..=1.0)
    pub lang_expand: f32,
    pub lang_expand_target: f32,

    // Continuous ambient phase for active spinner / hotkey recording pulse (0% CPU when false)
    pub pulse_phase: f32,
    pub pulse_active: bool,
}

impl Default for LauncherAnim {
    fn default() -> Self {
        Self::new()
    }
}

impl LauncherAnim {
    pub fn new() -> Self {
        Self {
            last_tick: Instant::now(),
            scroll_cur: 0.0,
            scroll_target: 0.0,
            tab_pos: 0.0,
            tab_target: 0.0,
            tab_enter_offset: 0.0,
            win_alpha: 0.0,
            win_alpha_target: 0.0,
            hiding_pending: false,
            toast_t: 0.0,
            toast_target: 0.0,
            toggles_cur: HashMap::new(),
            toggles_target: HashMap::new(),
            hovers_cur: HashMap::new(),
            hovers_target: HashMap::new(),
            launcher_blur_expand: 0.0,
            launcher_blur_expand_target: 0.0,
            launcher_blur_expand_init: false,
            blur_expand: 0.0,
            blur_expand_target: 0.0,
            blur_expand_init: false,
            lang_expand: 0.0,
            lang_expand_target: 0.0,
            pulse_phase: 0.0,
            pulse_active: false,
        }
    }

    pub fn begin_open(&mut self) {
        self.hiding_pending = false;
        self.win_alpha = 0.04;
        self.win_alpha_target = 1.0;
        self.tab_enter_offset = 12.0;
        self.last_tick = Instant::now();
    }

    pub fn begin_close(&mut self) {
        self.hiding_pending = true;
        self.win_alpha_target = 0.0;
        self.last_tick = Instant::now();
    }

    pub fn on_tab_changed(&mut self, new_tab: usize) {
        self.tab_target = new_tab as f32;
        self.scroll_cur = 0.0;
        self.scroll_target = 0.0;
        self.tab_enter_offset = 16.0;
        // Clear toggle/hover maps so controls on the newly entered tab start cleanly without jumping
        self.toggles_cur.clear();
        self.toggles_target.clear();
        self.hovers_cur.clear();
        self.hovers_target.clear();
        self.last_tick = Instant::now();
    }

    pub fn set_launcher_blur_expanded(&mut self, expanded: bool) -> f32 {
        let tgt = if expanded { 1.0 } else { 0.0 };
        self.launcher_blur_expand_target = tgt;
        if !self.launcher_blur_expand_init {
            self.launcher_blur_expand = tgt;
            self.launcher_blur_expand_init = true;
        }
        self.launcher_blur_expand
    }

    pub fn set_blur_expanded(&mut self, expanded: bool) -> f32 {
        let tgt = if expanded { 1.0 } else { 0.0 };
        self.blur_expand_target = tgt;
        if !self.blur_expand_init {
            self.blur_expand = tgt;
            self.blur_expand_init = true;
        }
        self.blur_expand
    }

    pub fn set_lang_expanded(&mut self, expanded: bool) -> f32 {
        self.lang_expand_target = if expanded { 1.0 } else { 0.0 };
        self.lang_expand
    }

    pub fn set_pulse_active(&mut self, active: bool) {
        if active && !self.pulse_active {
            self.last_tick = Instant::now();
        }
        self.pulse_active = active;
    }

    /// Returns smooth hover intensity (`0.0..=1.0`) for any interactive `HitId`.
    pub fn hover_progress(&mut self, id: HitId, hovered: bool) -> f32 {
        let tgt = if hovered { 1.0 } else { 0.0 };
        self.hovers_target.insert(id, tgt);
        *self.hovers_cur.entry(id).or_insert(0.0)
    }

    pub fn add_scroll_impulse(&mut self, delta: f32, max_scroll: i32) {
        let max_f = max_scroll.max(0) as f32;
        self.scroll_target = (self.scroll_target + delta).clamp(0.0, max_f);
        self.last_tick = Instant::now();
    }

    pub fn clamp_scroll(&mut self, max_scroll: i32) {
        let max_f = max_scroll.max(0) as f32;
        if self.scroll_target > max_f {
            self.scroll_target = max_f;
        }
        if self.scroll_cur > max_f {
            self.scroll_cur = max_f;
        }
    }

    pub fn set_toast_visible(&mut self, visible: bool) {
        self.toast_target = if visible { 1.0 } else { 0.0 };
        self.last_tick = Instant::now();
    }

    /// Returns smooth progress (`0.0..=1.0`) for a toggle switch.
    /// First time a switch is seen on a tab it snaps immediately; subsequent state changes glide smoothly.
    pub fn toggle_progress(&mut self, id: HitId, on: bool) -> f32 {
        let target = if on { 1.0 } else { 0.0 };
        self.toggles_target.insert(id, target);
        *self.toggles_cur.entry(id).or_insert(target)
    }

    pub fn is_active(&self) -> bool {
        if self.hiding_pending {
            return true;
        }
        if (self.scroll_cur - self.scroll_target).abs() > 0.35 {
            return true;
        }
        if (self.tab_pos - self.tab_target).abs() > 0.004 {
            return true;
        }
        if self.tab_enter_offset.abs() > 0.35 {
            return true;
        }
        if (self.win_alpha - self.win_alpha_target).abs() > 0.008 {
            return true;
        }
        if (self.toast_t - self.toast_target).abs() > 0.008 {
            return true;
        }
        if self.pulse_active {
            return true;
        }
        if (self.blur_expand - self.blur_expand_target).abs() > 0.008 {
            return true;
        }
        if (self.launcher_blur_expand - self.launcher_blur_expand_target).abs() > 0.008 {
            return true;
        }
        if (self.lang_expand - self.lang_expand_target).abs() > 0.008 {
            return true;
        }
        for (id, &tgt) in &self.toggles_target {
            let cur = self.toggles_cur.get(id).copied().unwrap_or(tgt);
            if (cur - tgt).abs() > 0.006 {
                return true;
            }
        }
        for (id, &tgt) in &self.hovers_target {
            let cur = self.hovers_cur.get(id).copied().unwrap_or(0.0);
            if (cur - tgt).abs() > 0.01 {
                return true;
            }
        }
        false
    }

    /// Advances all active animations by `dt` seconds.
    /// Returns `(needs_redraw, close_animation_finished)`.
    pub fn step_dt(&mut self, dt: f32) -> (bool, bool) {
        let dt = dt.clamp(0.001, 0.05);
        let mut changed = false;

        // 1. Smooth scroll
        if (self.scroll_cur - self.scroll_target).abs() > 0.35 {
            self.scroll_cur = damp(self.scroll_cur, self.scroll_target, 18.0, dt);
            changed = true;
        } else if (self.scroll_cur - self.scroll_target).abs() > 0.0 {
            self.scroll_cur = self.scroll_target;
            changed = true;
        }

        // 2. Sidebar tab glide
        if (self.tab_pos - self.tab_target).abs() > 0.004 {
            self.tab_pos = damp(self.tab_pos, self.tab_target, 20.0, dt);
            changed = true;
        } else if (self.tab_pos - self.tab_target).abs() > 0.0 {
            self.tab_pos = self.tab_target;
            changed = true;
        }

        // 3. Content entrance slide
        if self.tab_enter_offset.abs() > 0.35 {
            self.tab_enter_offset = damp(self.tab_enter_offset, 0.0, 20.0, dt);
            changed = true;
        } else if self.tab_enter_offset != 0.0 {
            self.tab_enter_offset = 0.0;
            changed = true;
        }

        // 4. Window fade-in / fade-out
        let mut finished_close = false;
        if (self.win_alpha - self.win_alpha_target).abs() > 0.015 {
            let speed = if self.hiding_pending { 26.0 } else { 20.0 };
            self.win_alpha = damp(self.win_alpha, self.win_alpha_target, speed, dt);
            changed = true;
            if self.hiding_pending && self.win_alpha <= 0.015 {
                self.win_alpha = 0.0;
                self.hiding_pending = false;
                finished_close = true;
            }
        } else if (self.win_alpha - self.win_alpha_target).abs() > 0.0 || self.hiding_pending {
            self.win_alpha = self.win_alpha_target;
            changed = true;
            if self.hiding_pending && self.win_alpha <= 0.015 {
                self.hiding_pending = false;
                finished_close = true;
            }
        }

        // 5. Toast fade/slide
        if (self.toast_t - self.toast_target).abs() > 0.008 {
            self.toast_t = damp(self.toast_t, self.toast_target, 18.0, dt);
            changed = true;
        } else if (self.toast_t - self.toast_target).abs() > 0.0 {
            self.toast_t = self.toast_target;
            changed = true;
        }

        // 6. Toggle switch knobs
        for (&id, &tgt) in &self.toggles_target {
            let cur = self.toggles_cur.entry(id).or_insert(tgt);
            if (*cur - tgt).abs() > 0.006 {
                *cur = damp(*cur, tgt, 22.0, dt);
                changed = true;
            } else if *cur != tgt {
                *cur = tgt;
                changed = true;
            }
        }

        // 7. Smooth control hover fades
        for (&id, &tgt) in &self.hovers_target {
            let cur = self.hovers_cur.entry(id).or_insert(0.0);
            if (*cur - tgt).abs() > 0.01 {
                *cur = damp(*cur, tgt, 24.0, dt);
                changed = true;
            } else if *cur != tgt {
                *cur = tgt;
                changed = true;
            }
        }

        // 8. Frosted Blur & 30-language picker expand/collapse
        if (self.launcher_blur_expand - self.launcher_blur_expand_target).abs() > 0.008 {
            self.launcher_blur_expand =
                damp(self.launcher_blur_expand, self.launcher_blur_expand_target, 18.0, dt);
            changed = true;
        } else if self.launcher_blur_expand != self.launcher_blur_expand_target {
            self.launcher_blur_expand = self.launcher_blur_expand_target;
            changed = true;
        }
        if (self.blur_expand - self.blur_expand_target).abs() > 0.008 {
            self.blur_expand = damp(self.blur_expand, self.blur_expand_target, 18.0, dt);
            changed = true;
        } else if self.blur_expand != self.blur_expand_target {
            self.blur_expand = self.blur_expand_target;
            changed = true;
        }
        if (self.lang_expand - self.lang_expand_target).abs() > 0.008 {
            self.lang_expand = damp(self.lang_expand, self.lang_expand_target, 18.0, dt);
            changed = true;
        } else if self.lang_expand != self.lang_expand_target {
            self.lang_expand = self.lang_expand_target;
            changed = true;
        }

        // 9. Spinner / recording pulse phase
        if self.pulse_active {
            self.pulse_phase = (self.pulse_phase + dt * 5.2) % std::f32::consts::TAU;
            changed = true;
        }

        (changed, finished_close)
    }

    pub fn step_now(&mut self) -> (bool, bool) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f32();
        self.last_tick = now;
        self.step_dt(dt)
    }

    pub fn window_const_alpha(&self) -> u8 {
        (self.win_alpha.clamp(0.0, 1.0) * 255.0).round() as u8
    }

    pub fn window_y_offset(&self, dpi: f32) -> i32 {
        let inv = (1.0 - self.win_alpha.clamp(0.0, 1.0)).powi(2);
        (inv * 12.0 * dpi).round() as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smooth_scroll_converges_and_stops() {
        let mut anim = LauncherAnim::new();
        anim.add_scroll_impulse(120.0, 300);
        assert!(anim.is_active());

        for _ in 0..80 {
            anim.step_dt(0.016);
        }
        assert!((anim.scroll_cur - 120.0).abs() < 0.01);
        assert!(!anim.is_active());
    }

    #[test]
    fn toggle_snaps_on_first_seen_then_glides_on_flip() {
        let mut anim = LauncherAnim::new();
        let p0 = anim.toggle_progress(HitId::ToggleAutostart, true);
        assert_eq!(p0, 1.0);
        assert!(!anim.is_active());

        // Flip off -> should glide smoothly from 1.0 toward 0.0
        let _ = anim.toggle_progress(HitId::ToggleAutostart, false);
        assert!(anim.is_active());
        anim.step_dt(0.016);
        let mid = anim.toggle_progress(HitId::ToggleAutostart, false);
        assert!(mid > 0.1 && mid < 0.95, "mid={mid}");

        for _ in 0..60 {
            anim.step_dt(0.016);
        }
        assert_eq!(anim.toggle_progress(HitId::ToggleAutostart, false), 0.0);
        assert!(!anim.is_active());
    }

    #[test]
    fn close_animation_signals_completion() {
        let mut anim = LauncherAnim::new();
        anim.begin_open();
        for _ in 0..60 {
            anim.step_dt(0.016);
        }
        assert_eq!(anim.window_const_alpha(), 255);

        anim.begin_close();
        let mut closed = false;
        for _ in 0..60 {
            assert!(anim.is_active(), "must stay active while hiding_pending");
            let (_, done) = anim.step_dt(0.016);
            if done {
                closed = true;
                break;
            }
        }
        assert!(closed);
        assert!(!anim.hiding_pending);
        assert!(!anim.is_active());
        assert_eq!(anim.window_const_alpha(), 0);
    }
}
