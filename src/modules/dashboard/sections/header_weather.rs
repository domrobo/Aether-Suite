//! Clock header, weather pill, and expandable 3-day Open-Meteo forecast card.

use crate::gdip::{Color, RectF, RectI};
use crate::i18n::{day_full, month_short, tr};
use crate::modules::dashboard::model::{DashHitMap, DashTheme};
use crate::modules::dashboard::sections::draw_sub_glass;
use crate::modules::dashboard::viewmodel::DashboardViewModel;
use crate::render::{Canvas, CanvasExt, TextAlign, TextStyle};
use crate::win_utils::{scale, LocalClock};

pub fn draw_header_and_weather(
    c: &mut dyn Canvas,
    th: &DashTheme,
    vm: &DashboardViewModel,
    hits: &mut DashHitMap,
    x: i32,
    y: i32,
    w: i32,
) {
    let st = &vm.state;
    let s = |v: f32| scale(v, st.dpi);
    let clock = LocalClock::now();
    let st_time = TextStyle::new("Segoe UI Light", 21.0, TextAlign::Near, TextAlign::Center, true, false);
    let st_date = TextStyle::new("Segoe UI", 8.5, TextAlign::Near, TextAlign::Center, true, false);
    let st_weath = TextStyle::new("Segoe UI Semibold", 8.0, TextAlign::Near, TextAlign::Center, true, true);
    let st_em = TextStyle::centered("Segoe UI Symbol", 10.5);

    c.draw_text(
        &clock.hh_mm(),
        &st_time,
        Color::WHITE,
        RectF::new(x as f32, (y - s(4.0)) as f32, s(130.0) as f32, s(34.0) as f32),
    );
    let lang = st.lang();
    let date_str = format!(
        "{}, {} {}",
        day_full(lang, clock.day_of_week as usize),
        clock.day,
        month_short(lang, clock.month as usize)
    );
    c.draw_text(
        &date_str,
        &st_date,
        Color::argb(205, 224, 238, 255),
        RectF::new(
            (x + s(2.0)) as f32,
            (y + s(30.0)) as f32,
            s(165.0) as f32,
            s(18.0) as f32,
        ),
    );

    if !st.cfg.show_weather_pill {
        return;
    }
    let wp = RectI::new(x + w - s(166.0), y + s(6.0), s(166.0), s(30.0));
    hits.r_weather_pill = wp;
    draw_sub_glass(c, th, wp, s(15.0));
    if st.hover_id == 30 {
        c.fill_round_rect_solid(wp, s(15.0), Color::argb(32, 255, 255, 255));
    }
    let ico_r = RectI::new(wp.x + s(8.0), wp.y + s(5.0), s(20.0), s(20.0));
    c.draw_text(&st.weather.emoji, &st_em, Color::WHITE, RectF::from_rect(ico_r));
    let chevron = if st.weather.forecast.is_empty() {
        ""
    } else if st.forecast_expanded {
        " ▴"
    } else {
        " ▾"
    };
    c.draw_text(
        &format!("{}{}", st.weather.summary, chevron),
        &st_weath,
        Color::WHITE,
        RectF::new(
            (ico_r.right() + s(3.0)) as f32,
            wp.y as f32,
            (wp.right() - ico_r.right() - s(10.0)) as f32,
            wp.height as f32,
        ),
    );
}

pub fn draw_forecast_card(c: &mut dyn Canvas, th: &DashTheme, vm: &DashboardViewModel, r: RectI) {
    let st = &vm.state;
    let s = |v: f32| scale(v, st.dpi);
    draw_sub_glass(c, th, r, s(14.0));
    let st_hdr = TextStyle::single_line("Segoe UI Semibold", 7.4, TextAlign::Near);
    let st_day = TextStyle::single_line("Segoe UI Semibold", 7.6, TextAlign::Center);
    let st_val = TextStyle::single_line("Segoe UI", 7.2, TextAlign::Center);
    let st_em = TextStyle::centered("Segoe UI Symbol", 10.0);

    let lang = st.lang();
    let title = if st.weather.city.is_empty() {
        tr(
            lang,
            "Прогноз на 3 дні (Open-Meteo)",
            "3-Day Forecast (Open-Meteo)",
        )
        .to_string()
    } else {
        format!(
            "{} • {}",
            st.weather.city,
            tr(lang, "Прогноз на 3 дні", "3-Day Forecast")
        )
    };
    c.draw_text(
        &title,
        &st_hdr,
        th.text_sub,
        RectF::new(
            (r.x + s(12.0)) as f32,
            (r.y + s(4.0)) as f32,
            (r.width - s(24.0)) as f32,
            s(15.0) as f32,
        ),
    );

    let n = st.weather.forecast.len().min(3);
    if n == 0 {
        return;
    }
    let col_w = (r.width - s(16.0)) / (n as i32);
    for (i, (day_lbl, em, desc)) in st.weather.forecast.iter().take(3).enumerate() {
        let cx = r.x + s(8.0) + (i as i32) * col_w;
        c.draw_text(
            day_lbl,
            &st_day,
            Color::WHITE,
            RectF::new(cx as f32, (r.y + s(20.0)) as f32, col_w as f32, s(14.0) as f32),
        );
        let er = RectI::new(cx + (col_w - s(18.0)) / 2, r.y + s(34.0), s(18.0), s(18.0));
        c.draw_text(em, &st_em, Color::WHITE, RectF::from_rect(er));
        c.draw_text(
            desc,
            &st_val,
            th.text_sub,
            RectF::new(cx as f32, (r.y + s(54.0)) as f32, col_w as f32, s(15.0) as f32),
        );
    }
}
