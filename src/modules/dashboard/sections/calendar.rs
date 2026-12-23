//! Week / expandable full-month calendar `DashboardSection`.

use crate::gdip::{Color, PointF, RectF, RectI};
use crate::i18n::{month_full, week_headers_mon0};
use crate::modules::dashboard::model::DashHitMap;
use crate::modules::dashboard::sections::{draw_sub_glass, DashboardSection, SectionRenderCtx};
use crate::modules::dashboard::viewmodel::DashboardViewModel;
use crate::render::{Canvas, CanvasExt, TextStyle};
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
        c: &mut dyn Canvas,
        rect: RectI,
        ctx: &SectionRenderCtx<'_>,
        hits: &mut DashHitMap,
    ) {
        let st = &ctx.vm.state;
        let th = ctx.th;
        let s = |v: f32| scale(v, st.dpi);

        if st.cal_expanded {
            let r = RectI::new(rect.x, rect.y, rect.width, s(176.0));
            draw_sub_glass(c, th, r, s(14.0));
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

            let st_hdr = TextStyle::centered("Segoe UI Semibold", 8.6);
            let st_dow = TextStyle::centered("Segoe UI Semibold", 7.2);
            let st_day = TextStyle::centered("Segoe UI", 8.0);
            let st_day_b = TextStyle::centered("Segoe UI Semibold", 8.2);
            let col_dim = Color::argb(95, 200, 218, 240);

            for (btn_id, br, lbl) in [(32, hits.r_cal_prev, "‹"), (33, hits.r_cal_next, "›")] {
                if st.hover_id == btn_id {
                    c.fill_round_rect_solid(br, s(7.0), Color::argb(46, 255, 255, 255));
                }
                c.draw_text(lbl, &st_hdr, Color::WHITE, RectF::from_rect(br));
            }

            if st.hover_id == 31 {
                c.fill_round_rect_solid(hits.r_cal_area, s(7.0), Color::argb(30, 255, 255, 255));
            }
            let title = format!(
                "{} {} ▴",
                month_full(st.lang(), st.cal_month as usize),
                st.cal_year
            );
            c.draw_text(&title, &st_hdr, Color::WHITE, RectF::from_rect(hits.r_cal_area));

            let col_w = (r.width - s(14.0)) / 7;
            let dow_y = r.y + hdr_h + s(2.0);
            for (i, &lbl) in short_days.iter().enumerate() {
                let cx = r.x + s(7.0) + (i as i32) * col_w;
                c.draw_text(
                    lbl,
                    &st_dow,
                    th.text_sub,
                    RectF::new(cx as f32, dow_y as f32, col_w as f32, s(15.0) as f32),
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
                    c.fill_linear_round_rect_i(
                        cr,
                        s(7.0),
                        PointF::new(cr.x as f32, cr.y as f32),
                        PointF::new(cr.right() as f32, cr.bottom() as f32),
                        th.accent1,
                        th.accent2,
                    );
                }
                let col_txt = if is_today || in_month { Color::WHITE } else { col_dim };
                c.draw_text(
                    &d.to_string(),
                    if is_today { &st_day_b } else { &st_day },
                    col_txt,
                    RectF::from_rect(cr),
                );
            }
        } else {
            let r = RectI::new(rect.x, rect.y, rect.width, s(54.0));
            hits.r_cal_area = r;
            hits.r_cal_prev = RectI::empty();
            hits.r_cal_next = RectI::empty();
            draw_sub_glass(c, th, r, s(14.0));
            if st.hover_id == 31 {
                c.fill_round_rect_solid(r, s(14.0), Color::argb(20, 255, 255, 255));
            }
            let days = LocalClock::now().week_days_mon_to_sun();
            let short_days = week_headers_mon0(st.lang());

            let col_w = (r.width - s(12.0)) / 7;
            let st_dow = TextStyle::centered("Segoe UI", 7.4);
            let st_day = TextStyle::centered("Segoe UI Semibold", 9.0);

            for (i, &(day_num, is_today)) in days.iter().enumerate() {
                let cx = r.x + s(6.0) + (i as i32) * col_w;
                let cell = RectI::new(
                    cx + s(2.0),
                    r.y + s(5.0),
                    col_w - s(4.0),
                    r.height - s(10.0),
                );

                if is_today {
                    c.fill_linear_round_rect_i(
                        cell,
                        s(10.0),
                        PointF::new(cell.x as f32, cell.y as f32),
                        PointF::new(cell.x as f32, cell.bottom() as f32),
                        Color::argb(115, 255, 255, 255),
                        Color::argb(48, 200, 230, 255),
                    );
                    c.stroke_round_rect_solid(cell, s(10.0), Color::argb(190, 255, 255, 255), 1.0);
                }

                c.draw_text(
                    short_days[i],
                    &st_dow,
                    if is_today {
                        Color::WHITE
                    } else {
                        Color::argb(165, 210, 228, 250)
                    },
                    RectF::new(
                        cell.x as f32,
                        (cell.y + s(3.0)) as f32,
                        cell.width as f32,
                        s(15.0) as f32,
                    ),
                );
                c.draw_text(
                    &day_num.to_string(),
                    &st_day,
                    if is_today {
                        Color::WHITE
                    } else {
                        Color::argb(230, 238, 250, 255)
                    },
                    RectF::new(
                        cell.x as f32,
                        (cell.y + s(18.0)) as f32,
                        cell.width as f32,
                        s(22.0) as f32,
                    ),
                );
            }
        }
    }
}
