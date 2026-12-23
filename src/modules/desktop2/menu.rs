//! Custom Per-Pixel Alpha Aether Eclipse Context Menu for Desktop 2.0.

use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, KillTimer, PostQuitMessage, SetForegroundWindow, SetTimer,
    SetWindowPos, HWND_TOPMOST, SWP_SHOWWINDOW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};

use crate::gdip::{
    set_layered_bitmap, Bitmap, Color, Font, Graphics, GraphicsPath, LinearGradientBrush, Pen,
    PointI, RectF, RectI, SolidBrush, StringFormat, STRING_ALIGN_CENTER, STRING_ALIGN_NEAR,
};
use crate::modules::desktop2::model::{AetherMenuRow, MenuAction, MenuState};
use crate::modules::desktop2::window::{AppState, TIMER_FSW_DEBOUNCE, TIMER_TOAST};
use crate::suite_ipc::{
    is_suite_autostart_enabled, open_launcher_window, set_suite_autostart_enabled,
};
use crate::theme::SuiteTheme;
use crate::win_utils::{
    cursor_pos, scale, shell_select_in_explorer, show_explorer_context_menu, to_wide,
    toggle_classic_desktop_icons, user_desktop_dir,
};

impl AppState {
    pub(super) fn close_context_menu(&mut self) {
        if let Some(m) = self.menu.take() {
            self.menu_open = false;
            if !m.hwnd.0.is_null() {
                unsafe {
                    let _ = DestroyWindow(m.hwnd);
                }
            }
        }
    }

    pub(super) fn show_custom_context_menu(&mut self, hit: Option<usize>, screen_pt: PointI) {
        self.close_context_menu();
        let lang = self.suite_cfg.lang();
        let mut rows: Vec<AetherMenuRow> = Vec::new();

        if let Some(idx) = hit {
            self.context_item_idx = Some(idx);
            let disp = self.items[idx].display_name.clone();
            let ppath = self.items[idx].parsing_path.clone();
            let pinned = self.is_item_pinned(idx);

            rows.push(AetherMenuRow {
                kind: "header",
                text: disp,
                ..AetherMenuRow::simple("header")
            });
            rows.push(AetherMenuRow {
                kind: "action",
                icon_glyph: "▶",
                text: crate::i18n::tr(lang, "Відкрити", "Open").to_string(),
                is_accent: true,
                action: Some(MenuAction::OpenItem),
                ..AetherMenuRow::simple("action")
            });
            rows.push(AetherMenuRow {
                kind: "action",
                icon_glyph: "✦",
                text: crate::i18n::tr(
                    lang,
                    "Запустити від адміністратора",
                    "Run as administrator",
                )
                .to_string(),
                action: Some(MenuAction::OpenItemAdmin),
                ..AetherMenuRow::simple("action")
            });
            rows.push(AetherMenuRow {
                kind: "action",
                icon_glyph: if pinned { "☆" } else { "★" },
                text: if pinned {
                    crate::i18n::tr(lang, "Прибрати з Обраних", "Remove from Favourites")
                        .to_string()
                } else {
                    crate::i18n::tr(lang, "Закріпити в Обраних", "Pin to Favourites").to_string()
                },
                is_accent: !pinned,
                action: Some(MenuAction::TogglePinFavorite),
                ..AetherMenuRow::simple("action")
            });
            if !ppath.is_empty() && !ppath.starts_with("::") {
                rows.push(AetherMenuRow::simple("sep"));
                rows.push(AetherMenuRow {
                    kind: "action",
                    icon_glyph: "✎",
                    text: crate::i18n::tr(lang, "Перейменувати (F2)", "Rename (F2)").to_string(),
                    action: Some(MenuAction::RenameItem),
                    ..AetherMenuRow::simple("action")
                });
                rows.push(AetherMenuRow {
                    kind: "action",
                    icon_glyph: "❐",
                    text: crate::i18n::tr(lang, "Показати в Провіднику", "Show in Explorer")
                        .to_string(),
                    action: Some(MenuAction::ShowInExplorer),
                    ..AetherMenuRow::simple("action")
                });
                rows.push(AetherMenuRow {
                    kind: "action",
                    icon_glyph: "☰",
                    text: crate::i18n::tr(
                        lang,
                        "Меню Windows (Shift+ПКМ)",
                        "Windows menu (Shift+Right-click)",
                    )
                    .to_string(),
                    action: Some(MenuAction::NativeExplorerMenu),
                    ..AetherMenuRow::simple("action")
                });
                rows.push(AetherMenuRow::simple("sep"));
                rows.push(AetherMenuRow {
                    kind: "action",
                    icon_glyph: "✕",
                    text: crate::i18n::tr(
                        lang,
                        "Видалити в Кошик (Del)",
                        "Move to Recycle Bin (Del)",
                    )
                    .to_string(),
                    is_danger: true,
                    action: Some(MenuAction::DeleteItem),
                    ..AetherMenuRow::simple("action")
                });
            }
        } else {
            self.context_item_idx = None;
            rows.push(AetherMenuRow::simple("seg"));
            rows.push(AetherMenuRow::simple("slider"));
            rows.push(AetherMenuRow::simple("swatches"));
            rows.push(AetherMenuRow::simple("sep"));

            rows.push(AetherMenuRow {
                kind: "action",
                icon_glyph: "↩",
                text: crate::i18n::tr(
                    lang,
                    "Повернути іконки на початкові місця",
                    "Restore icons to baseline layout",
                )
                .to_string(),
                is_accent: true,
                action: Some(MenuAction::RestoreBaseline),
                ..AetherMenuRow::simple("action")
            });
            rows.push(AetherMenuRow {
                kind: "action",
                icon_glyph: "◈",
                text: crate::i18n::tr(
                    lang,
                    "Запам'ятати поточну розкладку",
                    "Save current layout as baseline",
                )
                .to_string(),
                action: Some(MenuAction::SaveBaseline),
                ..AetherMenuRow::simple("action")
            });
            rows.push(AetherMenuRow::simple("sep"));

            rows.push(AetherMenuRow {
                kind: "toggle",
                icon_glyph: "◉",
                text: crate::i18n::tr(
                    lang,
                    "Відкривати одним кліком",
                    "Single-click to open",
                )
                .to_string(),
                action: Some(MenuAction::ToggleSingleClick),
                ..AetherMenuRow::simple("toggle")
            });
            rows.push(AetherMenuRow {
                kind: "toggle",
                icon_glyph: "▔",
                text: crate::i18n::tr(
                    lang,
                    "Верхня плашка на столі",
                    "Top edge sensor bar",
                )
                .to_string(),
                action: Some(MenuAction::ToggleTopEdge),
                ..AetherMenuRow::simple("toggle")
            });
            rows.push(AetherMenuRow {
                kind: "toggle",
                icon_glyph: "⚡",
                text: crate::i18n::tr(lang, "Автозапуск із Windows", "Launch with Windows")
                    .to_string(),
                action: Some(MenuAction::ToggleStartup),
                ..AetherMenuRow::simple("toggle")
            });
            rows.push(AetherMenuRow::simple("sep"));

            rows.push(AetherMenuRow {
                kind: "action",
                icon_glyph: "+",
                text: crate::i18n::tr(lang, "Створити папку на столі", "Create folder on Desktop")
                    .to_string(),
                action: Some(MenuAction::CreateNewFolder),
                ..AetherMenuRow::simple("action")
            });
            rows.push(AetherMenuRow {
                kind: "action",
                icon_glyph: "↻",
                text: crate::i18n::tr(
                    lang,
                    "Оновити іконки з Windows",
                    "Resync icons with Windows",
                )
                .to_string(),
                action: Some(MenuAction::ResyncExplorer),
                ..AetherMenuRow::simple("action")
            });
            rows.push(AetherMenuRow {
                kind: "action",
                icon_glyph: "⊞",
                text: crate::i18n::tr(
                    lang,
                    "Показати/сховати іконки Windows",
                    "Show / hide Windows icons",
                )
                .to_string(),
                action: Some(MenuAction::ToggleClassicIcons),
                ..AetherMenuRow::simple("action")
            });
            rows.push(AetherMenuRow::simple("sep"));
            rows.push(AetherMenuRow {
                kind: "action",
                icon_glyph: "⚙",
                text: crate::i18n::tr(
                    lang,
                    "Лаунчер і налаштування Suite",
                    "Suite Launcher & Settings",
                )
                .to_string(),
                is_accent: true,
                action: Some(MenuAction::OpenLauncher),
                ..AetherMenuRow::simple("action")
            });
            rows.push(AetherMenuRow {
                kind: "action",
                icon_glyph: "✕",
                text: crate::i18n::tr(lang, "Вийти з Desktop 2.0", "Quit Desktop 2.0").to_string(),
                is_danger: true,
                action: Some(MenuAction::ExitApp),
                ..AetherMenuRow::simple("action")
            });
        }

        let shadow_pad = self.s(12.0);
        let menu_w = self.s(286.0);
        let pad_x = self.s(10.0);
        let mut y = shadow_pad + self.s(10.0);
        let inner_w = menu_w - pad_x * 2;

        for r in &mut rows {
            let h = match r.kind {
                "header" => self.s(26.0),
                "seg" => self.s(38.0),
                "slider" => self.s(54.0),
                "swatches" => self.s(36.0),
                "sep" => self.s(11.0),
                _ => self.s(34.0),
            };
            r.bounds = RectI::new(shadow_pad + pad_x, y, inner_w, h);
            y += h;
        }
        let menu_h = (y - shadow_pad) + self.s(10.0);
        let total_w = menu_w + shadow_pad * 2;
        let total_h = menu_h + shadow_pad * 2;

        let wa = RectI::new(self.mon_work_x, self.mon_work_y, self.screen_w, self.screen_h);
        let mut x = screen_pt.x - shadow_pad;
        let mut py = screen_pt.y - shadow_pad;
        if x + menu_w + shadow_pad > wa.right() - self.s(8.0) {
            x = screen_pt.x - menu_w - shadow_pad;
        }
        if py + menu_h + shadow_pad > wa.bottom() - self.s(8.0) {
            py = screen_pt.y - menu_h - shadow_pad;
        }
        if x < wa.left() - shadow_pad + self.s(8.0) {
            x = wa.left() - shadow_pad + self.s(8.0);
        }
        if py < wa.top() - shadow_pad + self.s(8.0) {
            py = wa.top() - shadow_pad + self.s(8.0);
        }

        let cls = to_wide("AetherDesktop2MenuClass");
        let title = to_wide("");
        let hwnd = unsafe {
            let hinst = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                PCWSTR(cls.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_POPUP,
                x,
                py,
                total_w,
                total_h,
                HWND::default(),
                None,
                hinst,
                None,
            )
            .unwrap_or_default()
        };
        if hwnd.0.is_null() {
            return;
        }

        self.menu_open = true;
        self.menu = Some(MenuState {
            hwnd,
            x,
            y: py,
            w: total_w,
            h: total_h,
            menu_w,
            menu_h,
            shadow_pad,
            rows,
            hover_row: -1,
            hover_sub: -1,
            dragging_slider: false,
            tracking_mouse: false,
            slider_track_rect: RectI::empty(),
            seg_left_rect: RectI::empty(),
            seg_right_rect: RectI::empty(),
            swatch_rects: [RectI::empty(); 3],
            bmp: None,
        });

        self.render_menu();
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                x,
                py,
                total_w,
                total_h,
                SWP_SHOWWINDOW,
            );
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(hwnd);
        }
    }

    pub(super) fn execute_menu_action(&mut self, act: MenuAction) {
        match act {
            MenuAction::OpenItem => {
                if let Some(idx) = self.context_item_idx {
                    self.launch_item_async(idx, false);
                }
            }
            MenuAction::OpenItemAdmin => {
                if let Some(idx) = self.context_item_idx {
                    self.launch_item_async(idx, true);
                }
            }
            MenuAction::TogglePinFavorite => {
                if let Some(idx) = self.context_item_idx {
                    self.toggle_pin_item(idx);
                }
            }
            MenuAction::RenameItem => {
                if let Some(idx) = self.context_item_idx {
                    self.selected_idx = Some(idx);
                    self.start_rename_selected();
                }
            }
            MenuAction::DeleteItem => {
                if let Some(idx) = self.context_item_idx {
                    if !self.selected_set.contains(&idx) {
                        self.selected_set.clear();
                        self.selected_set.insert(idx);
                    }
                    self.selected_idx = Some(idx);
                    self.delete_selected_to_recycle_bin();
                }
            }
            MenuAction::NativeExplorerMenu => {
                if let Some(idx) = self.context_item_idx {
                    if let Some(it) = self.items.get(idx) {
                        let p = it.parsing_path.clone();
                        let pt = cursor_pos();
                        if !p.is_empty() {
                            self.menu_open = true;
                            show_explorer_context_menu(self.veil_hwnd, &p, pt);
                            self.menu_open = false;
                            unsafe {
                                let _ = SetTimer(self.veil_hwnd, TIMER_FSW_DEBOUNCE, 600, None);
                            }
                        }
                    }
                }
            }
            MenuAction::ShowInExplorer => {
                if let Some(idx) = self.context_item_idx {
                    if let Some(it) = self.items.get(idx) {
                        let p = it.parsing_path.clone();
                        if !p.is_empty() {
                            self.slide_up();
                            std::thread::spawn(move || shell_select_in_explorer(&p));
                        }
                    }
                }
            }
            MenuAction::RestoreBaseline => {
                self.restore_baseline_positions();
            }
            MenuAction::SaveBaseline => {
                self.save_current_as_baseline();
                let lang = self.suite_cfg.lang();
                self.toast_text = crate::i18n::tr(
                    lang,
                    "Розкладку збережено як базову",
                    "Layout saved as baseline",
                )
                .to_string();
                unsafe {
                    let _ = KillTimer(self.veil_hwnd, TIMER_TOAST);
                    let _ = SetTimer(self.veil_hwnd, TIMER_TOAST, 1500, None);
                }
                if self.is_open {
                    self.redraw_layered_surface(0);
                }
            }
            MenuAction::ToggleSingleClick => {
                self.cfg.single_click_launch = !self.cfg.single_click_launch;
                self.save_config();
            }
            MenuAction::ToggleTopEdge => {
                self.cfg.top_edge_trigger_enabled = !self.cfg.top_edge_trigger_enabled;
                self.save_config();
                self.update_sensor_visibility_now();
            }
            MenuAction::ToggleStartup => {
                let cur = is_suite_autostart_enabled();
                set_suite_autostart_enabled(!cur);
            }
            MenuAction::CreateNewFolder => {
                if let Some(desk) = user_desktop_dir() {
                    let base = crate::i18n::tr(self.suite_cfg.lang(), "Нова папка", "New Folder");
                    let mut target = desk.join(base);
                    let mut n = 2;
                    while target.exists() {
                        target = desk.join(format!("{} ({})", base, n));
                        n += 1;
                    }
                    let _ = std::fs::create_dir_all(target);
                }
            }
            MenuAction::ResyncExplorer => {
                self.sync_with_explorer_and_save_cache();
                if self.is_open {
                    self.redraw_layered_surface(0);
                }
            }
            MenuAction::ToggleClassicIcons => {
                toggle_classic_desktop_icons();
            }
            MenuAction::OpenLauncher => {
                self.slide_up();
                open_launcher_window();
            }
            MenuAction::ExitApp => unsafe {
                PostQuitMessage(0);
            },
        }
    }

    pub(super) fn render_menu(&mut self) {
        let dpi = self.dpi;
        let lang = self.suite_cfg.lang();
        let is_grid = self.cfg.grid_snap_mode;
        let cur_alpha = self.cfg.backdrop_alpha;
        let cur_tint = self.cfg.glass_tint_index;

        // Precompute toggle checked states to avoid borrow conflict
        let checked_single = self.cfg.single_click_launch;
        let checked_top = self.cfg.top_edge_trigger_enabled;
        let checked_startup = is_suite_autostart_enabled();

        let Some(ref mut m) = self.menu else {
            return;
        };
        if m.hwnd.0.is_null() {
            return;
        }
        if m.bmp.is_none() {
            m.bmp = Bitmap::new(m.w, m.h);
        }
        let Some(ref bmp) = m.bmp else {
            return;
        };
        let Some(g) = Graphics::from_bitmap(bmp) else {
            return;
        };
        g.clear_transparent_and_setup();

        let s = |v: f32| scale(v, dpi);
        let card = RectI::new(m.shadow_pad, m.shadow_pad, m.menu_w, m.menu_h);
        let rad = s(13.0);

        // Soft multi-layer ambient shadow
        for i in (1..=4).rev() {
            let spread = s(i as f32 * 2.2);
            let sr = RectI::new(
                card.x - spread / 2,
                card.y + s(i as f32 * 1.1),
                card.width + spread,
                card.height + spread / 2,
            );
            if let Some(sp) = GraphicsPath::round_rect(sr, rad + spread / 2) {
                let sb = SolidBrush::new(Color::argb(24, 3, 2, 10));
                g.fill_path(&sb, &sp);
            }
        }

        // Theme-synchronized glass panel background
        let th_menu = self.theme.clone();
        if let Some(card_path) = GraphicsPath::round_rect(card, rad) {
            let bg = LinearGradientBrush::new_i(
                PointI::new(card.x, card.y),
                PointI::new(card.x, card.bottom()),
                SuiteTheme::with_alpha(th_menu.bg_top, 242),
                SuiteTheme::with_alpha(th_menu.bg_bot, 248),
            );
            g.fill_path(&bg, &card_path);

            let sheen = LinearGradientBrush::new_i(
                PointI::new(card.x, card.y),
                PointI::new(card.right(), card.y + s(56.0)),
                SuiteTheme::with_alpha(th_menu.accent1, 28),
                Color::argb(0, th_menu.accent2.r(), th_menu.accent2.g(), th_menu.accent2.b()),
            );
            g.fill_path(&sheen, &card_path);

            let border_pen = Pen::new(SuiteTheme::with_alpha(th_menu.rim_top, 95), 1.2);
            g.draw_path(&border_pen, &card_path);
        }

        let f_main = Font::new("Segoe UI", 9.0);
        let f_bold = Font::new("Segoe UI Semibold", 9.0);
        let f_small = Font::new("Segoe UI Semibold", 8.0);
        let f_glyph = Font::new("Segoe UI Symbol", 9.5);
        let sf_left = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);
        let sf_center = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);

        for i in 0..m.rows.len() {
            let r = m.rows[i].clone();
            let is_hov = (i as i32) == m.hover_row;

            match r.kind {
                "header" => {
                    let hb = SolidBrush::new(Color::argb(150, 184, 174, 212));
                    g.draw_string(
                        &r.text,
                        &f_small,
                        &hb,
                        RectF::new(
                            (r.bounds.x + s(10.0)) as f32,
                            r.bounds.y as f32,
                            (r.bounds.width - s(20.0)) as f32,
                            r.bounds.height as f32,
                        ),
                        &sf_left,
                    );
                }
                "sep" => {
                    let ly = (r.bounds.y + r.bounds.height / 2) as f32;
                    let sp = Pen::new(Color::argb(30, 210, 195, 255), 1.0);
                    g.draw_line(
                        &sp,
                        (r.bounds.x + s(6.0)) as f32,
                        ly,
                        (r.bounds.right() - s(6.0)) as f32,
                        ly,
                    );
                }
                "seg" => {
                    let pill_bg = RectI::new(
                        r.bounds.x + s(4.0),
                        r.bounds.y + s(3.0),
                        r.bounds.width - s(8.0),
                        r.bounds.height - s(6.0),
                    );
                    if let Some(pp) = GraphicsPath::round_rect(pill_bg, s(9.0)) {
                        let pb = SolidBrush::new(Color::argb(200, 9, 7, 16));
                        let ppen = Pen::new(Color::argb(32, 210, 195, 255), 1.0);
                        g.fill_path(&pb, &pp);
                        g.draw_path(&ppen, &pp);
                    }
                    let half_w = (pill_bg.width - s(6.0)) / 2;
                    m.seg_left_rect = RectI::new(
                        pill_bg.x + s(3.0),
                        pill_bg.y + s(3.0),
                        half_w,
                        pill_bg.height - s(6.0),
                    );
                    m.seg_right_rect = RectI::new(
                        m.seg_left_rect.right(),
                        pill_bg.y + s(3.0),
                        pill_bg.width - s(6.0) - half_w,
                        pill_bg.height - s(6.0),
                    );

                    draw_seg_tab(
                        &g,
                        dpi,
                        m.seg_left_rect,
                        crate::i18n::tr(lang, "▦  Сітка", "▦  Grid"),
                        is_grid,
                        is_hov && m.hover_sub == 0,
                        &f_bold,
                        &sf_center,
                    );
                    draw_seg_tab(
                        &g,
                        dpi,
                        m.seg_right_rect,
                        crate::i18n::tr(lang, "✦  Вільно", "✦  Free"),
                        !is_grid,
                        is_hov && m.hover_sub == 1,
                        &f_bold,
                        &sf_center,
                    );
                }
                "slider" => {
                    let pct = (((1.0 - (cur_alpha as f64 / 245.0)) * 100.0).round() as i32)
                        .clamp(0, 100);
                    let tb = SolidBrush::new(Color::rgb(228, 224, 240));
                    g.draw_string(
                        crate::i18n::tr(lang, "Прозорість фону", "Backdrop transparency"),
                        &f_bold,
                        &tb,
                        RectF::new(
                            (r.bounds.x + s(10.0)) as f32,
                            (r.bounds.y + s(4.0)) as f32,
                            (r.bounds.width - s(72.0)) as f32,
                            s(20.0) as f32,
                        ),
                        &sf_left,
                    );

                    let badge_r = RectI::new(
                        r.bounds.right() - s(52.0),
                        r.bounds.y + s(5.0),
                        s(42.0),
                        s(19.0),
                    );
                    if let Some(bp) = GraphicsPath::round_rect(badge_r, s(6.0)) {
                        let bb = SolidBrush::new(Color::argb(38, 245, 169, 66));
                        let bt = SolidBrush::new(Color::rgb(245, 185, 88));
                        g.fill_path(&bb, &bp);
                        g.draw_string(
                            &format!("{}%", pct),
                            &f_small,
                            &bt,
                            RectF::from_rect(badge_r),
                            &sf_center,
                        );
                    }

                    let track_y = r.bounds.y + s(34.0);
                    let track_h = s(6.0);
                    m.slider_track_rect = RectI::new(
                        r.bounds.x + s(12.0),
                        track_y,
                        r.bounds.width - s(24.0),
                        track_h,
                    );
                    if let Some(tp) = GraphicsPath::round_rect(m.slider_track_rect, track_h / 2) {
                        let tr_b = SolidBrush::new(Color::argb(50, 210, 195, 255));
                        g.fill_path(&tr_b, &tp);
                    }

                    let fill_w =
                        ((m.slider_track_rect.width as f64 * (pct as f64 / 100.0)).round() as i32)
                            .max(track_h);
                    let fill_r =
                        RectI::new(m.slider_track_rect.x, m.slider_track_rect.y, fill_w, track_h);
                    if let Some(fp) = GraphicsPath::round_rect(fill_r, track_h / 2) {
                        let fb = LinearGradientBrush::new_i(
                            PointI::new(m.slider_track_rect.x, track_y),
                            PointI::new(m.slider_track_rect.right(), track_y),
                            Color::rgb(180, 142, 242),
                            Color::rgb(245, 169, 66),
                        );
                        g.fill_path(&fb, &fp);
                    }

                    let thumb_d = s(14.0);
                    let thumb_x = m.slider_track_rect.x
                        + (((m.slider_track_rect.width - thumb_d) as f64 * (pct as f64 / 100.0))
                            .round() as i32);
                    let thumb_y = track_y + (track_h - thumb_d) / 2;
                    let thumb_r = RectI::new(thumb_x, thumb_y, thumb_d, thumb_d);
                    let glow = SolidBrush::new(Color::argb(70, 245, 169, 66));
                    g.fill_ellipse_i(
                        &glow,
                        RectI::new(
                            thumb_r.x - s(3.0),
                            thumb_r.y - s(3.0),
                            thumb_r.width + s(6.0),
                            thumb_r.height + s(6.0),
                        ),
                    );
                    let th = SolidBrush::new(Color::rgb(255, 245, 224));
                    let th_pen = Pen::new(Color::rgb(245, 169, 66), s(1.8) as f32);
                    g.fill_ellipse_i(&th, thumb_r);
                    g.draw_ellipse_i(&th_pen, thumb_r);
                }
                "swatches" => {
                    let tb = SolidBrush::new(Color::rgb(215, 210, 232));
                    g.draw_string(
                        crate::i18n::tr(lang, "Відтінок скла", "Glass tint"),
                        &f_main,
                        &tb,
                        RectF::new(
                            (r.bounds.x + s(10.0)) as f32,
                            r.bounds.y as f32,
                            s(120.0) as f32,
                            r.bounds.height as f32,
                        ),
                        &sf_left,
                    );

                    let tids = [0, 2, 3];
                    let cols = [
                        Color::rgb(34, 38, 56),
                        Color::rgb(128, 72, 118),
                        Color::rgb(28, 86, 132),
                    ];
                    let dot_d = s(20.0);
                    let gap = s(10.0);
                    let start_x = r.bounds.right() - s(10.0) - (dot_d * 3 + gap * 2);
                    let dot_y = r.bounds.y + (r.bounds.height - dot_d) / 2;

                    for k in 0..3 {
                        let dr = RectI::new(start_x + (k as i32) * (dot_d + gap), dot_y, dot_d, dot_d);
                        m.swatch_rects[k] = RectI::new(
                            dr.x - s(3.0),
                            dr.y - s(3.0),
                            dr.width + s(6.0),
                            dr.height + s(6.0),
                        );
                        let active = cur_tint == tids[k];
                        let sub_hov = is_hov && m.hover_sub == (k as i32);

                        let cb = SolidBrush::new(cols[k]);
                        g.fill_ellipse_i(&cb, dr);
                        if active {
                            let ap = Pen::new(Color::rgb(245, 169, 66), s(2.0) as f32);
                            g.draw_ellipse_i(
                                &ap,
                                RectI::new(
                                    dr.x - s(2.0),
                                    dr.y - s(2.0),
                                    dr.width + s(4.0),
                                    dr.height + s(4.0),
                                ),
                            );
                        } else if sub_hov {
                            let hp = Pen::new(Color::argb(140, 255, 255, 255), s(1.4) as f32);
                            g.draw_ellipse_i(
                                &hp,
                                RectI::new(
                                    dr.x - s(1.0),
                                    dr.y - s(1.0),
                                    dr.width + s(2.0),
                                    dr.height + s(2.0),
                                ),
                            );
                        } else {
                            let bp = Pen::new(Color::argb(65, 255, 255, 255), 1.0);
                            g.draw_ellipse_i(&bp, dr);
                        }
                    }
                }
                _ => {
                    // "toggle" or "action"
                    if is_hov {
                        let hov_col = if r.is_danger {
                            Color::argb(46, 244, 63, 94)
                        } else if r.is_accent {
                            Color::argb(38, 245, 169, 66)
                        } else {
                            Color::argb(30, 210, 195, 255)
                        };
                        if let Some(hp) = GraphicsPath::round_rect(r.bounds, s(8.0)) {
                            let hb = SolidBrush::new(hov_col);
                            g.fill_path(&hb, &hp);
                        }
                    }

                    let mut text_left = r.bounds.x + s(10.0);
                    if !r.icon_glyph.is_empty() {
                        let glyph_col = if r.is_danger {
                            Color::rgb(251, 113, 133)
                        } else if r.is_accent {
                            Color::rgb(245, 169, 66)
                        } else {
                            Color::rgb(180, 162, 224)
                        };
                        let gb = SolidBrush::new(glyph_col);
                        g.draw_string(
                            r.icon_glyph,
                            &f_glyph,
                            &gb,
                            RectF::new(
                                (r.bounds.x + s(8.0)) as f32,
                                r.bounds.y as f32,
                                s(22.0) as f32,
                                r.bounds.height as f32,
                            ),
                            &sf_center,
                        );
                        text_left = r.bounds.x + s(33.0);
                    }

                    let txt_col = if r.is_danger {
                        if is_hov {
                            Color::rgb(255, 164, 178)
                        } else {
                            Color::rgb(244, 128, 146)
                        }
                    } else if r.is_accent {
                        Color::rgb(250, 215, 150)
                    } else {
                        Color::rgb(234, 230, 245)
                    };

                    let right_pad = if r.kind == "toggle" { s(48.0) } else { s(10.0) };
                    let tb = SolidBrush::new(txt_col);
                    g.draw_string(
                        &r.text,
                        if r.is_accent { &f_bold } else { &f_main },
                        &tb,
                        RectF::new(
                            text_left as f32,
                            r.bounds.y as f32,
                            (r.bounds.right() - text_left - right_pad) as f32,
                            r.bounds.height as f32,
                        ),
                        &sf_left,
                    );

                    if r.kind == "toggle" {
                        let on = match r.action {
                            Some(MenuAction::ToggleSingleClick) => checked_single,
                            Some(MenuAction::ToggleTopEdge) => checked_top,
                            Some(MenuAction::ToggleStartup) => checked_startup,
                            _ => false,
                        };
                        let sw_w = s(32.0);
                        let sw_h = s(18.0);
                        let sw_r = RectI::new(
                            r.bounds.right() - s(10.0) - sw_w,
                            r.bounds.y + (r.bounds.height - sw_h) / 2,
                            sw_w,
                            sw_h,
                        );
                        if let Some(sp) = GraphicsPath::round_rect(sw_r, sw_h / 2) {
                            let sb = SolidBrush::new(if on {
                                Color::argb(235, 245, 169, 66)
                            } else {
                                Color::argb(46, 210, 195, 255)
                            });
                            g.fill_path(&sb, &sp);
                        }
                        let kn_d = sw_h - s(4.0);
                        let kn_x = if on {
                            sw_r.right() - kn_d - s(2.0)
                        } else {
                            sw_r.x + s(2.0)
                        };
                        let kb = SolidBrush::new(if on {
                            Color::rgb(16, 12, 26)
                        } else {
                            Color::rgb(220, 215, 235)
                        });
                        g.fill_ellipse_i(&kb, RectI::new(kn_x, sw_r.y + s(2.0), kn_d, kn_d));
                    }
                }
            }
        }

        set_layered_bitmap(m.hwnd, bmp, m.x, m.y);
    }

    pub(super) fn update_menu_slider(&mut self, mx: i32) {
        let track = match &self.menu {
            Some(m) => m.slider_track_rect,
            None => return,
        };
        if track.width <= 0 {
            return;
        }
        let ratio = (((mx - track.x) as f64) / (track.width as f64)).clamp(0.0, 1.0);
        let pct = (ratio * 100.0).round();
        let alpha = ((245.0 * (1.0 - (pct / 100.0))).round() as i32).clamp(2, 245);
        self.cfg.backdrop_alpha = alpha;
        self.save_config();
        if self.is_open {
            self.redraw_layered_surface(0);
        }
        self.render_menu();
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_seg_tab(
    g: &Graphics,
    dpi: f32,
    rect: RectI,
    label: &str,
    active: bool,
    hov: bool,
    f: &Font,
    sf: &StringFormat,
) {
    let rad = scale(7.0, dpi);
    if active {
        if let Some(gp) = GraphicsPath::round_rect(rect, rad) {
            let gb = LinearGradientBrush::new_i(
                PointI::new(rect.x, rect.y),
                PointI::new(rect.right(), rect.bottom()),
                Color::argb(62, 245, 169, 66),
                Color::argb(44, 180, 142, 242),
            );
            let gp_pen = Pen::new(Color::argb(115, 245, 169, 66), 1.0);
            g.fill_path(&gb, &gp);
            g.draw_path(&gp_pen, &gp);
        }
    } else if hov {
        if let Some(gp) = GraphicsPath::round_rect(rect, rad) {
            let hb = SolidBrush::new(Color::argb(22, 255, 255, 255));
            g.fill_path(&hb, &gp);
        }
    }
    let tb = SolidBrush::new(if active {
        Color::rgb(255, 240, 205)
    } else {
        Color::rgb(158, 150, 182)
    });
    g.draw_string(label, f, &tb, RectF::from_rect(rect), sf);
}
