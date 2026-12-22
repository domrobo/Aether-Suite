//! Clock header, weather pill, and expandable 3-day Open-Meteo forecast card.

use crate::gdip::{
    Color, Font, Graphics, GraphicsPath, RectF, RectI, SolidBrush, StringFormat,
    STRING_ALIGN_CENTER, STRING_ALIGN_NEAR,
};
use crate::i18n::{day_full, month_short, tr};
use crate::modules::dashboard::model::{DashHitMap, DashTheme};
use crate::modules::dashboard::sections::draw_sub_glass;
use crate::modules::dashboard::viewmodel::DashboardViewModel;
use crate::win_utils::{scale, LocalClock};

pub fn draw_header_and_weather(
    g: &Graphics,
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
    let f_time = Font::new("Segoe UI Light", 21.0);
    let f_date = Font::new("Segoe UI", 8.5);
    let f_weath = Font::new("Segoe UI Semibold", 8.0);
    let wb = SolidBrush::new(Color::WHITE);
    let sub_b = SolidBrush::new(Color::argb(205, 224, 238, 255));
    let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, false);
    let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, true);

    g.draw_string(
        &clock.hh_mm(),
        &f_time,
        &wb,
        RectF::new(x as f32, (y - s(4.0)) as f32, s(130.0) as f32, s(34.0) as f32),
        &sf_l,
    );
    let lang = st.lang();
    let date_str = format!(
        "{}, {} {}",
        day_full(lang, clock.day_of_week as usize),
        clock.day,
        month_short(lang, clock.month as usize)
    );
    g.draw_string(
        &date_str,
        &f_date,
        &sub_b,
        RectF::new(
            (x + s(2.0)) as f32,
            (y + s(30.0)) as f32,
            s(165.0) as f32,
            s(18.0) as f32,
        ),
        &sf_l,
    );

    if !st.cfg.show_weather_pill {
        return;
    }
    let wp = RectI::new(x + w - s(166.0), y + s(6.0), s(166.0), s(30.0));
    hits.r_weather_pill = wp;
    draw_sub_glass(g, th, wp, s(15.0));
    if st.hover_id == 30 {
        if let Some(hp) = GraphicsPath::round_rect(wp, s(15.0)) {
            let hb = SolidBrush::new(Color::argb(32, 255, 255, 255));
            g.fill_path(&hb, &hp);
        }
    }
    let ico_r = RectI::new(wp.x + s(8.0), wp.y + s(5.0), s(20.0), s(20.0));
    let fe = Font::new("Segoe UI Symbol", 10.5);
    g.draw_string(&st.weather.emoji, &fe, &wb, RectF::from_rect(ico_r), &sf_c);
    let chevron = if st.weather.forecast.is_empty() {
        ""
    } else if st.forecast_expanded {
        " ▴"
    } else {
        " ▾"
    };
    g.draw_string(
        &format!("{}{}", st.weather.summary, chevron),
        &f_weath,
        &wb,
        RectF::new(
            (ico_r.right() + s(3.0)) as f32,
            wp.y as f32,
            (wp.right() - ico_r.right() - s(10.0)) as f32,
            wp.height as f32,
        ),
        &sf_l,
    );
}

pub fn draw_forecast_card(g: &Graphics, th: &DashTheme, vm: &DashboardViewModel, r: RectI) {
    let st = &vm.state;
    let s = |v: f32| scale(v, st.dpi);
    draw_sub_glass(g, th, r, s(14.0));
    let f_hdr = Font::new("Segoe UI Semibold", 7.4);
    let f_day = Font::new("Segoe UI Semibold", 7.6);
    let f_val = Font::new("Segoe UI", 7.2);
    let sf_l = StringFormat::new(STRING_ALIGN_NEAR, STRING_ALIGN_CENTER, true, true);
    let sf_c = StringFormat::new(STRING_ALIGN_CENTER, STRING_ALIGN_CENTER, true, true);
    let wb = SolidBrush::new(Color::WHITE);
    let sub = SolidBrush::new(th.text_sub);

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
    g.draw_string(
        &title,
        &f_hdr,
        &sub,
        RectF::new(
            (r.x + s(12.0)) as f32,
            (r.y + s(4.0)) as f32,
            (r.width - s(24.0)) as f32,
            s(15.0) as f32,
        ),
        &sf_l,
    );

    let n = st.weather.forecast.len().min(3);
    if n == 0 {
        return;
    }
    let col_w = (r.width - s(16.0)) / (n as i32);
    for (i, (day_lbl, em, desc)) in st.weather.forecast.iter().take(3).enumerate() {
        let cx = r.x + s(8.0) + (i as i32) * col_w;
        g.draw_string(
            day_lbl,
            &f_day,
            &wb,
            RectF::new(cx as f32, (r.y + s(20.0)) as f32, col_w as f32, s(14.0) as f32),
            &sf_c,
        );
        let er = RectI::new(cx + (col_w - s(18.0)) / 2, r.y + s(34.0), s(18.0), s(18.0));
        let f_em = Font::new("Segoe UI Symbol", 10.0);
        g.draw_string(em, &f_em, &wb, RectF::from_rect(er), &sf_c);
        g.draw_string(
            desc,
            &f_val,
            &sub,
            RectF::new(cx as f32, (r.y + s(54.0)) as f32, col_w as f32, s(15.0) as f32),
            &sf_c,
        );
    }
}
