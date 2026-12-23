//! Quick Action tiles (`actions`) and 6-theme switcher (`themes`) `DashboardSection`s.

use crate::gdip::{
    Color, Font, Graphics, GraphicsPath, LinearGradientBrush, Pen, PointI, RectF, RectI,
    SolidBrush, StringFormat, STRING_ALIGN_CENTER, STRING_ALIGN_NEAR,
};
use crate::i18n::tr;
use crate::modules::dashboard::model::DashHitMap;
use crate::modules::dashboard::sections::{DashboardSection, SectionRenderCtx};
use crate::modules::dashboard::viewmodel::DashboardViewModel;
use crate::theme::SuiteTheme;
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
        g: &Graphics,
        rect: RectI,
        ctx: &SectionRenderCtx<'_>,
        hits: &mut DashHitMap,
    ) {
        const GLYPHS: [&str; 4] = ["✂", "⊞", "🔒", "☾"];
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
        let gap = s(9.0);
        let tw = (r.width - gap * 3) / 4;

        let f_g = Font::new("Segoe UI Symbol", 13.5);
        let f_l = Font::new("Segoe UI", 7.8);
        let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);
        let gb = SolidBrush::new(Color::WHITE);
        let lb = SolidBrush::new(Color::argb(220, 232, 246, 255));

        for i in 0..4 {
            let tile = RectI::new(r.x + (i as i32) * (tw + gap), r.y, tw, r.height);
            hits.r_actions[i] = tile;
            let hov = st.hover_id == (10 + i as i32);

            if let Some(tp) = GraphicsPath::round_rect(tile, s(14.0)) {
                let bg = LinearGradientBrush::new_i(
                    PointI::new(tile.x, tile.y),
                    PointI::new(tile.x, tile.bottom()),
                    Color::argb(if hov { 82 } else { 38 }, 255, 255, 255),
                    Color::argb(if hov { 38 } else { 16 }, 200, 228, 255),
                );
                g.fill_path(&bg, &tp);
                let rim = Pen::new(Color::argb(if hov { 190 } else { 88 }, 255, 255, 255), 1.1);
                g.draw_path(&rim, &tp);
            }

            g.draw_string(
                GLYPHS[i],
                &f_g,
                &gb,
                RectF::new(
                    tile.x as f32,
                    (tile.y + s(8.0)) as f32,
                    tile.width as f32,
                    s(28.0) as f32,
                ),
                &sf_c,
            );
            g.draw_string(
                labels[i],
                &f_l,
                &lb,
                RectF::new(
                    tile.x as f32,
                    (tile.y + s(40.0)) as f32,
                    tile.width as f32,
                    s(18.0) as f32,
                ),
                &sf_c,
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
        g: &Graphics,
        rect: RectI,
        ctx: &SectionRenderCtx<'_>,
        hits: &mut DashHitMap,
    ) {
        let st = &ctx.vm.state;
        let th = ctx.th;
        let dpi = st.dpi;
        let s = |v: f32| scale(v, dpi);
        let r = RectI::new(rect.x, rect.y, rect.width, s(26.0));

        let f = Font::new("Segoe UI Semibold", 7.8);
        let tb = SolidBrush::new(th.text_sub);
        let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, false);
        let lang = st.lang();
        let theme_name = if st.cfg.theme_index == 0 {
            tr(lang, "Авто (шпалери)", "Auto (Wallpaper)")
        } else {
            th.name
        };
        g.draw_string(
            &format!("{}: {}", tr(lang, "Тема", "Theme"), theme_name),
            &f,
            &tb,
            RectF::new((r.x + s(4.0)) as f32, r.y as f32, s(175.0) as f32, r.height as f32),
            &sf_l,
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
                let cb = LinearGradientBrush::new_i(
                    PointI::new(dr.x, dr.y),
                    PointI::new(dr.right(), dr.bottom()),
                    c1,
                    c2,
                );
                g.fill_ellipse_i(&cb, dr);
            } else {
                let cb = SolidBrush::new(st.themes[i].swatch_color);
                g.fill_ellipse_i(&cb, dr);
            }

            if active {
                let ap = Pen::new(Color::WHITE, (1.8 * dpi).max(1.2));
                let off = 2.2 * dpi;
                g.draw_ellipse_f(
                    &ap,
                    RectF::new(
                        dr.x as f32 - off,
                        dr.y as f32 - off,
                        dr.width as f32 + off * 2.0,
                        dr.height as f32 + off * 2.0,
                    ),
                );
            } else if hov {
                let hp = Pen::new(Color::argb(165, 255, 255, 255), (1.2 * dpi).max(1.0));
                let off = 1.2 * dpi;
                g.draw_ellipse_f(
                    &hp,
                    RectF::new(
                        dr.x as f32 - off,
                        dr.y as f32 - off,
                        dr.width as f32 + off * 2.0,
                        dr.height as f32 + off * 2.0,
                    ),
                );
            } else {
                let bp = Pen::new(Color::argb(80, 255, 255, 255), 1.0);
                g.draw_ellipse_i(&bp, dr);
            }
        }
    }
}
