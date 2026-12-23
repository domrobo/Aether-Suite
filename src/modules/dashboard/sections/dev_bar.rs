//! Dev Quick Bar `DashboardSection` — Docker / WSL / VPN live badges + expandable localhost ports
//! with 1-click browser open (`↗`) and process terminate (`✕`).

use crate::gdip::{Color, RectF, RectI};
use crate::i18n::tr;
use crate::modules::dashboard::model::DashHitMap;
use crate::modules::dashboard::sections::{draw_sub_glass, DashboardSection, SectionRenderCtx};
use crate::modules::dashboard::viewmodel::DashboardViewModel;
use crate::render::{Canvas, CanvasExt, TextAlign, TextStyle};
use crate::win_utils::scale;

pub struct DevQuickBarSection;

impl DashboardSection for DevQuickBarSection {
    fn id(&self) -> &'static str {
        "devbar"
    }

    fn measure_height(&self, vm: &DashboardViewModel, dpi: f32) -> i32 {
        let base = scale(42.0, dpi);
        if !vm.state.dev_expanded {
            return base;
        }
        let rows = vm.state.dev_env.ports.len().clamp(1, 4) as f32;
        base + scale(12.0 + rows * 25.0, dpi)
    }

    fn render(
        &self,
        c: &mut dyn Canvas,
        rect: RectI,
        ctx: &SectionRenderCtx<'_>,
        hits: &mut DashHitMap,
    ) {
        let st = &ctx.vm.state;
        let th = ctx.th;
        let dpi = st.dpi;
        let s = |v: f32| scale(v, dpi);
        let lang = st.lang();

        let total_h = self.measure_height(ctx.vm, dpi) - s(8.0);
        let card = RectI::new(rect.x, rect.y, rect.width, total_h);
        draw_sub_glass(c, th, card, s(14.0));

        // Top compact status row: Docker • WSL • VPN + Ports expand button
        let hdr_h = s(34.0);
        let hdr_r = RectI::new(card.x, card.y, card.width, hdr_h);
        hits.r_dev_toggle = hdr_r;
        if st.hover_id == 80 {
            c.fill_round_rect_solid(hdr_r, s(14.0), Color::argb(24, 255, 255, 255));
        }

        let st_badge = TextStyle::single_line("Segoe UI Semibold", 7.3, TextAlign::Near);
        let st_port = TextStyle::new("Consolas", 7.8, TextAlign::Near, TextAlign::Center, true, true);
        let st_proc = TextStyle::single_line("Segoe UI", 7.3, TextAlign::Near);
        let st_btn = TextStyle::centered("Segoe UI Semibold", 7.6);
        let st_right = TextStyle::new("Segoe UI Semibold", 7.4, TextAlign::Far, TextAlign::Center, true, false);

        let statuses = [
            ("Docker", st.dev_env.docker_running),
            ("WSL", st.dev_env.wsl_running),
            ("VPN", st.dev_env.vpn_active),
        ];
        let mut bx = card.x + s(10.0);
        let dot_sz = s(6.5).max(5);
        for (name, on) in statuses {
            let dot_col = if on {
                Color::rgb(74, 222, 128)
            } else {
                Color::argb(85, 190, 200, 220)
            };
            let dy = card.y + (hdr_h - dot_sz) / 2;
            c.fill_ellipse_solid(RectI::new(bx, dy, dot_sz, dot_sz), dot_col);
            let lbl_w = if name == "Docker" { s(44.0) } else { s(32.0) };
            c.draw_text(
                name,
                &st_badge,
                if on { Color::WHITE } else { th.text_sub },
                RectF::new((bx + dot_sz + s(4.0)) as f32, card.y as f32, lbl_w as f32, hdr_h as f32),
            );
            bx += dot_sz + s(4.0) + lbl_w + s(4.0);
        }

        let port_cnt = st.dev_env.ports.len();
        let chev = if st.dev_expanded { "▴" } else { "▾" };
        let ports_lbl = format!(
            "{} {} {}",
            port_cnt,
            tr(lang, "порт.", "ports"),
            chev
        );
        c.draw_text(
            &ports_lbl,
            &st_right,
            if port_cnt > 0 { th.accent1 } else { th.text_sub },
            RectF::new(
                bx as f32,
                card.y as f32,
                (card.right() - bx - s(10.0)).max(s(50.0)) as f32,
                hdr_h as f32,
            ),
        );

        if !st.dev_expanded {
            return;
        }

        // Divider
        c.draw_line(
            (card.x + s(10.0)) as f32,
            (card.y + hdr_h) as f32,
            (card.right() - s(10.0)) as f32,
            (card.y + hdr_h) as f32,
            Color::argb(36, 255, 255, 255),
            1.0,
            false,
        );

        let row_h = s(22.0);
        let mut ry = card.y + hdr_h + s(5.0);
        if st.dev_env.ports.is_empty() {
            c.draw_text(
                tr(
                    lang,
                    "Активних локальних портів не знайдено",
                    "No active local dev ports detected",
                ),
                &st_proc,
                th.text_sub,
                RectF::new(
                    (card.x + s(10.0)) as f32,
                    ry as f32,
                    (card.width - s(20.0)) as f32,
                    row_h as f32,
                ),
            );
            return;
        }

        let kill_w = s(24.0);
        let open_w = s(24.0);
        for (i, entry) in st.dev_env.ports.iter().take(4).enumerate() {
            let rr = RectI::new(card.x + s(8.0), ry, card.width - s(16.0), row_h);
            if i % 2 == 1 {
                c.fill_round_rect_solid(rr, s(6.0), Color::argb(14, 255, 255, 255));
            }

            let kill_r = RectI::new(rr.right() - kill_w, rr.y + s(1.0), kill_w, row_h - s(2.0));
            let open_r = RectI::new(
                kill_r.left() - s(4.0) - open_w,
                rr.y + s(1.0),
                open_w,
                row_h - s(2.0),
            );
            hits.r_dev_open.push(open_r);
            hits.r_dev_kill.push(kill_r);

            let port_txt = format!(":{}", entry.port);
            c.draw_text(
                &port_txt,
                &st_port,
                th.accent1,
                RectF::new((rr.x + s(6.0)) as f32, rr.y as f32, s(54.0) as f32, rr.height as f32),
            );

            let proc_x = rr.x + s(62.0);
            let proc_w = (open_r.left() - proc_x - s(6.0)).max(s(40.0));
            c.draw_text(
                &entry.process,
                &st_proc,
                Color::WHITE,
                RectF::new(proc_x as f32, rr.y as f32, proc_w as f32, rr.height as f32),
            );

            let hov_open = st.hover_id == (90 + i as i32);
            c.fill_round_rect_solid(
                open_r,
                s(6.0),
                Color::argb(if hov_open { 74 } else { 30 }, 255, 255, 255),
            );
            c.draw_text("↗", &st_btn, Color::WHITE, RectF::from_rect(open_r));

            let hov_kill = st.hover_id == (100 + i as i32);
            c.fill_round_rect_solid(
                kill_r,
                s(6.0),
                if hov_kill {
                    Color::argb(145, 244, 63, 94)
                } else {
                    Color::argb(42, 244, 63, 94)
                },
            );
            c.draw_text(
                "✕",
                &st_btn,
                if hov_kill {
                    Color::WHITE
                } else {
                    Color::rgb(252, 165, 165)
                },
                RectF::from_rect(kill_r),
            );

            ry += row_h + s(3.0);
        }
    }
}
