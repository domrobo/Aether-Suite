//! Week / expandable full-month calendar `DashboardSection`.

use crate::gdip::{
    Color, Font, Graphics, GraphicsPath, LinearGradientBrush, Pen, PointI, RectF, RectI,
    SolidBrush, StringFormat, STRING_ALIGN_CENTER,
};
use crate::i18n::{month_full, week_headers_mon0};
use crate::modules::dashboard::model::DashHitMap;
use crate::modules::dashboard::sections::{draw_sub_glass, DashboardSection, SectionRenderCtx};
use crate::modules::dashboard::viewmodel::DashboardViewModel;
use crate::win_utils::{month_calendar_grid, scale, LocalClock};

pub struct CalendarSection;

impl DashboardSection for CalendarSection {
    fn id(&self) -> &'static str {
        "calendar"
    }

    fn measure_height(&self, vm: &DashboardViewModel, dpi: f32) -> i32 {
        if vm.state.cal_expanded {
            scale(186.0, dpi)
        } else {
            scale(64.0, dpi)
        }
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
        let s = |v: f32| scale(v, st.dpi);

        if st.cal_expanded {
            let r = RectI::new(rect.x, rect.y, rect.width, s(176.0));
            draw_sub_glass(g, th, r, s(14.0));
            let short_days = week_headers_mon0(st.lang());

            let hdr_h = s(26.0);
            let nav_w = s(28.0);
            hits.r_cal_prev = RectI::new(r.x + s(8.0), r.y + s(4.0), nav_w, hdr_h - s(4.0));
            hits.r_cal_next =
                RectI::new(r.right() - s(8.0) - nav_w, r.y + s(4.0), nav_w, hdr_h - s(4.0));
            hits.r_cal_area = RectI::new(
                hits.r_cal_prev.right() + s(4.0),
                r.y + s(4.0),
                hits.r_cal_next.left() - hits.r_cal_prev.right() - s(8.0),
                hdr_h - s(4.0),
            );

            let f_hdr = Font::new("Segoe UI Semibold", 8.6);
            let f_dow = Font::new("Segoe UI Semibold", 7.2);
            let f_day = Font::new("Segoe UI", 8.0);
            let f_day_b = Font::new("Segoe UI Semibold", 8.2);
            let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);
            let wb = SolidBrush::new(Color::WHITE);
            let sub = SolidBrush::new(th.text_sub);
            let dim = SolidBrush::new(Color::argb(95, 200, 218, 240));

            for (btn_id, br, lbl) in [(32, hits.r_cal_prev, "‹"), (33, hits.r_cal_next, "›")] {
                if st.hover_id == btn_id {
                    if let Some(p) = GraphicsPath::round_rect(br, s(7.0)) {
                        let hb = SolidBrush::new(Color::argb(46, 255, 255, 255));
                        g.fill_path(&hb, &p);
                    }
                }
                g.draw_string(lbl, &f_hdr, &wb, RectF::from_rect(br), &sf_c);
            }

            if st.hover_id == 31 {
                if let Some(p) = GraphicsPath::round_rect(hits.r_cal_area, s(7.0)) {
                    let hb = SolidBrush::new(Color::argb(30, 255, 255, 255));
                    g.fill_path(&hb, &p);
                }
            }
            let title = format!(
                "{} {} ▴",
                month_full(st.lang(), st.cal_month as usize),
                st.cal_year
            );
            g.draw_string(&title, &f_hdr, &wb, RectF::from_rect(hits.r_cal_area), &sf_c);

            let col_w = (r.width - s(14.0)) / 7;
            let dow_y = r.y + hdr_h + s(2.0);
            for (i, &lbl) in short_days.iter().enumerate() {
                let cx = r.x + s(7.0) + (i as i32) * col_w;
                g.draw_string(
                    lbl,
                    &f_dow,
                    &sub,
                    RectF::new(cx as f32, dow_y as f32, col_w as f32, s(15.0) as f32),
                    &sf_c,
                );
            }

            let cells = month_calendar_grid(st.cal_year, st.cal_month);
            let grid_top = dow_y + s(16.0);
            let row_h = ((r.bottom() - grid_top - s(6.0)) / 6).max(s(18.0));
            for (idx, &(d, in_month, is_today)) in cells.iter().enumerate() {
                let row = (idx / 7) as i32;
                let col = (idx % 7) as i32;
                let cx = r.x + s(7.0) + col * col_w;
                let cy = grid_top + row * row_h;
                let cr = RectI::new(
                    cx + s(4.0),
                    cy + s(1.0),
                    col_w - s(8.0),
                    row_h - s(2.0),
                );
                if is_today {
                    if let Some(tp) = GraphicsPath::round_rect(cr, s(7.0)) {
                        let tb = LinearGradientBrush::new_i(
                            PointI::new(cr.x, cr.y),
                            PointI::new(cr.right(), cr.bottom()),
                            th.accent1,
                            th.accent2,
                        );
                        g.fill_path(&tb, &tp);
                    }
                }
                let br_txt = if is_today || in_month { &wb } else { &dim };
                g.draw_string(
                    &d.to_string(),
                    if is_today { &f_day_b } else { &f_day },
                    br_txt,
                    RectF::from_rect(cr),
                    &sf_c,
                );
            }
        } else {
            let r = RectI::new(rect.x, rect.y, rect.width, s(54.0));
            hits.r_cal_area = r;
            hits.r_cal_prev = RectI::empty();
            hits.r_cal_next = RectI::empty();
            draw_sub_glass(g, th, r, s(14.0));
            if st.hover_id == 31 {
                if let Some(hp) = GraphicsPath::round_rect(r, s(14.0)) {
                    let hb = SolidBrush::new(Color::argb(20, 255, 255, 255));
                    g.fill_path(&hb, &hp);
                }
            }
            let days = LocalClock::now().week_days_mon_to_sun();
            let short_days = week_headers_mon0(st.lang());

            let col_w = (r.width - s(12.0)) / 7;
            let f_dow = Font::new("Segoe UI", 7.4);
            let f_day = Font::new("Segoe UI Semibold", 9.0);
            let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, false);

            for (i, &(day_num, is_today)) in days.iter().enumerate() {
                let cx = r.x + s(6.0) + (i as i32) * col_w;
                let cell = RectI::new(
                    cx + s(2.0),
                    r.y + s(5.0),
                    col_w - s(4.0),
                    r.height - s(10.0),
                );

                if is_today {
                    if let Some(tp) = GraphicsPath::round_rect(cell, s(10.0)) {
                        let tb = LinearGradientBrush::new_i(
                            PointI::new(cell.x, cell.y),
                            PointI::new(cell.x, cell.bottom()),
                            Color::argb(115, 255, 255, 255),
                            Color::argb(48, 200, 230, 255),
                        );
                        let tpen = Pen::new(Color::argb(190, 255, 255, 255), 1.0);
                        g.fill_path(&tb, &tp);
                        g.draw_path(&tpen, &tp);
                    }
                }

                let db = SolidBrush::new(if is_today {
                    Color::WHITE
                } else {
                    Color::argb(165, 210, 228, 250)
                });
                g.draw_string(
                    short_days[i],
                    &f_dow,
                    &db,
                    RectF::new(
                        cell.x as f32,
                        (cell.y + s(3.0)) as f32,
                        cell.width as f32,
                        s(15.0) as f32,
                    ),
                    &sf_c,
                );
                let nb = SolidBrush::new(if is_today {
                    Color::WHITE
                } else {
                    Color::argb(230, 238, 250, 255)
                });
                g.draw_string(
                    &day_num.to_string(),
                    &f_day,
                    &nb,
                    RectF::new(
                        cell.x as f32,
                        (cell.y + s(18.0)) as f32,
                        cell.width as f32,
                        s(22.0) as f32,
                    ),
                    &sf_c,
                );
            }
        }
    }
}
