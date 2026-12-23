//! Quick Action tiles (`actions`) and 6-theme switcher (`themes`) `DashboardSection`s.

use crate::gdip::{Color, PointF, RectF, RectI};
use crate::i18n::tr;
use crate::modules::dashboard::model::DashHitMap;
use crate::modules::dashboard::sections::{DashboardSection, SectionRenderCtx};
use crate::modules::dashboard::viewmodel::DashboardViewModel;
use crate::render::{Brush, Canvas, CanvasExt, TextAlign, TextStyle};
use crate::theme::SuiteTheme;
use crate::ui_icons::{draw_line_icon_canvas, LineIcon};
use crate::win_utils::scale;

pub struct QuickActionsSection;

impl DashboardSection for QuickActionsSection {
    fn id(&self) -> &'static str {
        "actions"
    }

    fn measure_height(&self, _vm: &DashboardViewModel, dpi: f32) -> i32 {
        scale(76.0, dpi)
    }

    fn render(
        &self,
        c: &mut dyn Canvas,
        rect: RectI,
        ctx: &SectionRenderCtx<'_>,
        hits: &mut DashHitMap,
    ) {
        const ICONS: [LineIcon; 4] = [
            LineIcon::Snip,
            LineIcon::Desktop,
            LineIcon::Lock,
            LineIcon::Moon,
        ];
        let st = &ctx.vm.state;
        let s = |v: f32| scale(v, st.dpi);
        let r = RectI::new(rect.x, rect.y, rect.width, s(68.0));
        let lang = st.lang();
        let labels: [&str; 4] = [
            tr(lang, "Скрин", "Snip"),
            tr(lang, "Стіл 2.0", "Desk 2.0"),
            tr(lang, "Блок", "Lock"),
            tr(lang, "Сон", "Sleep"),
        ];
        let gap = s(8.0);
        let tw = (r.width - gap * 3) / 4;

        let st_l = TextStyle::centered("Segoe UI", 8.0);
        let col_lbl = Color::argb(220, 232, 236, 244);

        for i in 0..4 {
            let tile = RectI::new(r.x + (i as i32) * (tw + gap), r.y, tw, r.height);
            hits.r_actions[i] = tile;
            let hov = st.hover_id == (10 + i as i32);

            c.fill_round_rect_solid(
                tile,
                s(12.0),
                Color::argb(if hov { 48 } else { 24 }, 255, 255, 255),
            );
            c.stroke_round_rect_solid(
                tile,
                s(12.0),
                Color::argb(if hov { 82 } else { 32 }, 255, 255, 255),
                1.0,
            );

            let ico_sz = s(18.0);
            let ico_r = RectI::new(
                tile.x + (tile.width - ico_sz) / 2,
                tile.y + s(14.0),
                ico_sz,
                ico_sz,
            );
            draw_line_icon_canvas(
                c,
                ICONS[i],
                ico_r,
                if hov {
                    Color::WHITE
                } else {
                    Color::rgb(232, 236, 244)
                },
                st.dpi,
            );
            c.draw_text(
                labels[i],
                &st_l,
                col_lbl,
                RectF::new(
                    tile.x as f32,
                    (tile.y + s(40.0)) as f32,
                    tile.width as f32,
                    s(18.0) as f32,
                ),
            );
        }
    }
}

pub struct ThemesSection;

impl DashboardSection for ThemesSection {
    fn id(&self) -> &'static str {
        "themes"
    }

    fn measure_height(&self, _vm: &DashboardViewModel, dpi: f32) -> i32 {
        scale(30.0, dpi)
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
        let r = RectI::new(rect.x, rect.y, rect.width, s(26.0));

        let st_f = TextStyle::new(
            "Segoe UI Semibold",
            7.8,
            TextAlign::Near,
            TextAlign::Center,
            true,
            false,
        );
        let lang = st.lang();
        let theme_name = if st.cfg.theme_index == 0 {
            tr(lang, "Авто (шпалери)", "Auto (Wallpaper)")
        } else {
            th.name
        };
        c.draw_text(
            &format!("{}: {}", tr(lang, "Тема", "Theme"), theme_name),
            &st_f,
            th.text_sub,
            RectF::new((r.x + s(4.0)) as f32, r.y as f32, s(175.0) as f32, r.height as f32),
        );

        let dot_d = s(15.0);
        let gap = s(9.0);
        let count = st.themes.len() as i32;
        let total_w = count * dot_d + (count - 1) * gap;
        let sx = r.right() - s(4.0) - total_w;
        let sy = r.y + (r.height - dot_d) / 2;

        for i in 0..st.themes.len().min(hits.r_themes.len()) {
            let dr = RectI::new(sx + (i as i32) * (dot_d + gap), sy, dot_d, dot_d);
            hits.r_themes[i] = RectI::new(
                dr.x - s(3.0),
                dr.y - s(3.0),
                dr.width + s(6.0),
                dr.height + s(6.0),
            );
            let active = st.cfg.theme_index == i;
            let hov = st.hover_id == (20 + i as i32);

            if i == 0 {
                let c1 = SuiteTheme::with_alpha(st.themes[0].accent1, 255);
                let c2 = SuiteTheme::with_alpha(st.themes[0].accent2, 255);
                let stops = [(0.0, c1), (1.0, c2)];
                c.fill_ellipse(
                    RectF::from_rect(dr),
                    &Brush::Linear {
                        p0: PointF::new(dr.x as f32, dr.y as f32),
                        p1: PointF::new(dr.right() as f32, dr.bottom() as f32),
                        stops: &stops,
                    },
                );
            } else {
                c.fill_ellipse_solid(dr, st.themes[i].swatch_color);
            }

            if active {
                let off = 2.2 * dpi;
                c.stroke_ellipse(
                    RectF::new(
                        dr.x as f32 - off,
                        dr.y as f32 - off,
                        dr.width as f32 + off * 2.0,
                        dr.height as f32 + off * 2.0,
                    ),
                    &Brush::Solid(Color::WHITE),
                    (1.8 * dpi).max(1.2),
                );
            } else if hov {
                let off = 1.2 * dpi;
                c.stroke_ellipse(
                    RectF::new(
                        dr.x as f32 - off,
                        dr.y as f32 - off,
                        dr.width as f32 + off * 2.0,
                        dr.height as f32 + off * 2.0,
                    ),
                    &Brush::Solid(Color::argb(165, 255, 255, 255)),
                    (1.2 * dpi).max(1.0),
                );
            } else {
                c.stroke_ellipse_solid(dr, Color::argb(80, 255, 255, 255), 1.0);
            }
        }
    }
}
