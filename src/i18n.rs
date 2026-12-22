//! Lightweight zero-allocation localization helpers for Ukrainian (`uk`) and British English (`en-GB`).

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Uk,
    EnGb,
}

impl Lang {
    pub fn from_code(code: &str) -> Self {
        let lower = code.trim().to_ascii_lowercase();
        if lower.starts_with("en") {
            Self::EnGb
        } else {
            Self::Uk
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Uk => "uk",
            Self::EnGb => "en-GB",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Uk => "Українська (UA)",
            Self::EnGb => "English (UK)",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Uk => Self::EnGb,
            Self::EnGb => Self::Uk,
        }
    }
}

#[inline]
pub fn tr(lang: Lang, uk: &'static str, en_gb: &'static str) -> &'static str {
    match lang {
        Lang::Uk => uk,
        Lang::EnGb => en_gb,
    }
}

pub fn day_full(lang: Lang, dow_sun0: usize) -> &'static str {
    const UK: [&str; 7] = [
        "Неділя",
        "Понеділок",
        "Вівторок",
        "Середа",
        "Четвер",
        "П'ятниця",
        "Субота",
    ];
    const EN: [&str; 7] = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    let idx = dow_sun0.min(6);
    match lang {
        Lang::Uk => UK[idx],
        Lang::EnGb => EN[idx],
    }
}

pub fn week_headers_mon0(lang: Lang) -> [&'static str; 7] {
    match lang {
        Lang::Uk => ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Нд"],
        Lang::EnGb => ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
    }
}

pub fn month_short(lang: Lang, month_1_12: usize) -> &'static str {
    const UK: [&str; 12] = [
        "січ.", "лют.", "бер.", "квіт.", "трав.", "черв.", "лип.", "серп.", "вер.", "жовт.",
        "лист.", "груд.",
    ];
    const EN: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let idx = month_1_12.saturating_sub(1).min(11);
    match lang {
        Lang::Uk => UK[idx],
        Lang::EnGb => EN[idx],
    }
}

pub fn month_full(lang: Lang, month_1_12: usize) -> &'static str {
    const UK: [&str; 12] = [
        "Січень",
        "Лютий",
        "Березень",
        "Квітень",
        "Травень",
        "Червень",
        "Липень",
        "Серпень",
        "Вересень",
        "Жовтень",
        "Листопад",
        "Грудень",
    ];
    const EN: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let idx = month_1_12.saturating_sub(1).min(11);
    match lang {
        Lang::Uk => UK[idx],
        Lang::EnGb => EN[idx],
    }
}

pub fn forecast_day_label(lang: Lang, idx: usize) -> &'static str {
    match (lang, idx) {
        (Lang::Uk, 0) => "Сьогодні",
        (Lang::Uk, 1) => "Завтра",
        (Lang::Uk, _) => "Післяз.",
        (Lang::EnGb, 0) => "Today",
        (Lang::EnGb, 1) => "Tomorrow",
        (Lang::EnGb, _) => "In 2 days",
    }
}

pub fn weather_wmo_label(lang: Lang, code: i64) -> (&'static str, &'static str) {
    match code {
        0 => ("☀", tr(lang, "Ясно", "Clear")),
        1 | 2 => ("⛅", tr(lang, "Мінливо", "Partly cloudy")),
        3 => ("☁", tr(lang, "Хмарно", "Cloudy")),
        45 | 48 => ("≈", tr(lang, "Туман", "Fog")),
        51 | 53 | 55 | 56 | 57 => ("☂", tr(lang, "Мряка", "Drizzle")),
        61 | 63 | 65 | 66 | 67 | 80 | 81 | 82 => ("☂", tr(lang, "Дощ", "Rain")),
        71 | 73 | 75 | 77 | 85 | 86 => ("❄", tr(lang, "Сніг", "Snow")),
        95 | 96 | 99 => ("⚡", tr(lang, "Гроза", "Thunderstorm")),
        _ => ("☁", tr(lang, "Хмарно", "Cloudy")),
    }
}

pub fn dash_block_title(lang: Lang, id: &str) -> &'static str {
    match id {
        "calendar" => tr(lang, "Календар", "Calendar"),
        "media" => tr(lang, "Медіа плеєр", "Media Player"),
        "telemetry" => tr(lang, "Кільця CPU / RAM / Батарея", "CPU / RAM / Battery Rings"),
        "sliders" => tr(lang, "Гучність і яскравість", "Volume & Brightness"),
        "toggles" => tr(lang, "Wi-Fi, Bluetooth і Аудіо", "Wi-Fi, Bluetooth & Audio"),
        "actions" => tr(lang, "Швидкі дії", "Quick Actions"),
        "themes" => tr(lang, "Палітра тем", "Theme Palette"),
        _ => tr(lang, "Секція", "Section"),
    }
}
