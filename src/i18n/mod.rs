//! Zero-allocation 30-language localization engine for Aether Suite.
//!
//! Supported languages (30):
//! Ukrainian (`uk`), English UK (`en-GB`), English US (`en-US`), German (`de`), French (`fr`),
//! Spanish (`es`), Italian (`it`), Portuguese Brazil (`pt-BR`), Polish (`pl`), Dutch (`nl`),
//! Czech (`cs`), Slovak (`sk`), Romanian (`ro`), Hungarian (`hu`), Swedish (`sv`),
//! Norwegian (`no`), Danish (`da`), Finnish (`fi`), Greek (`el`), Bulgarian (`bg`),
//! Croatian (`hr`), Serbian (`sr`), Lithuanian (`lt`), Latvian (`lv`), Estonian (`et`),
//! Turkish (`tr`), Japanese (`ja`), Korean (`ko`), Simplified Chinese (`zh-CN`), Vietnamese (`vi`).

mod calendar;

use std::collections::HashMap;
use std::sync::OnceLock;

pub use calendar::{day_full, forecast_day_label, month_full, month_short, week_headers_mon0};

/// Total number of languages supported in Aether Suite.
pub const LANGUAGE_COUNT: usize = 30;
/// Number of non-Uk/non-EnGb extra language columns stored in `translations.tsv`.
const EXTRA_LANG_COLS: usize = 28;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Lang {
    Uk,
    EnGb,
    EnUs,
    De,
    Fr,
    Es,
    It,
    PtBr,
    Pl,
    Nl,
    Cs,
    Sk,
    Ro,
    Hu,
    Sv,
    No,
    Da,
    Fi,
    El,
    Bg,
    Hr,
    Sr,
    Lt,
    Lv,
    Et,
    Tr,
    Ja,
    Ko,
    ZhCn,
    Vi,
}

impl Lang {
    /// All 30 supported languages in display order.
    pub const ALL: [Lang; LANGUAGE_COUNT] = [
        Lang::Uk,
        Lang::EnGb,
        Lang::EnUs,
        Lang::De,
        Lang::Fr,
        Lang::Es,
        Lang::It,
        Lang::PtBr,
        Lang::Pl,
        Lang::Nl,
        Lang::Cs,
        Lang::Sk,
        Lang::Ro,
        Lang::Hu,
        Lang::Sv,
        Lang::No,
        Lang::Da,
        Lang::Fi,
        Lang::El,
        Lang::Bg,
        Lang::Hr,
        Lang::Sr,
        Lang::Lt,
        Lang::Lv,
        Lang::Et,
        Lang::Tr,
        Lang::Ja,
        Lang::Ko,
        Lang::ZhCn,
        Lang::Vi,
    ];

    /// Matches a BCP-47 / Windows locale tag (e.g. `"uk-UA"`, `"en-US"`, `"nb-NO"`, `"zh-Hans-CN"`)
    /// to one of Aether Suite's 30 supported languages, returning `None` if unsupported.
    pub fn try_from_locale(locale: &str) -> Option<Self> {
        let normalized = locale.trim().to_ascii_lowercase().replace('_', "-");
        if normalized.is_empty() {
            return None;
        }
        let mut parts = normalized.split('-');
        let primary = parts.next()?;
        let rest: Vec<&str> = parts.collect();
        match primary {
            "uk" | "ua" => Some(Self::Uk),
            "en" => {
                let is_us = rest
                    .iter()
                    .any(|&p| matches!(p, "us" | "ca" | "ph" | "pr" | "um"));
                if is_us {
                    Some(Self::EnUs)
                } else {
                    Some(Self::EnGb)
                }
            }
            "de" => Some(Self::De),
            "fr" => Some(Self::Fr),
            "es" => Some(Self::Es),
            "it" => Some(Self::It),
            "pt" => Some(Self::PtBr),
            "pl" => Some(Self::Pl),
            "nl" => Some(Self::Nl),
            "cs" => Some(Self::Cs),
            "sk" => Some(Self::Sk),
            "ro" => Some(Self::Ro),
            "hu" => Some(Self::Hu),
            "sv" => Some(Self::Sv),
            "no" | "nb" | "nn" => Some(Self::No),
            "da" => Some(Self::Da),
            "fi" => Some(Self::Fi),
            "el" => Some(Self::El),
            "bg" => Some(Self::Bg),
            "hr" => Some(Self::Hr),
            "sr" => Some(Self::Sr),
            "lt" => Some(Self::Lt),
            "lv" => Some(Self::Lv),
            "et" => Some(Self::Et),
            "tr" => Some(Self::Tr),
            "ja" => Some(Self::Ja),
            "ko" => Some(Self::Ko),
            "zh" => Some(Self::ZhCn),
            "vi" => Some(Self::Vi),
            _ => None,
        }
    }

    /// Selects the first supported language from an ordered Windows preferred locale list,
    /// falling back to `Lang::EnGb` if none of the user's OS locales are supported.
    pub fn resolve_from_preferred_locales<S: AsRef<str>>(locales: &[S]) -> Self {
        for loc in locales {
            if let Some(lang) = Self::try_from_locale(loc.as_ref()) {
                return lang;
            }
        }
        Self::EnGb
    }

    /// Detects the best matching supported Aether Suite language from Windows UI language settings.
    pub fn detect_system() -> Self {
        let locales = crate::win_utils::detect_system_ui_locales();
        Self::resolve_from_preferred_locales(&locales)
    }

    pub fn from_code(code: &str) -> Self {
        Self::try_from_locale(code).unwrap_or(Self::Uk)
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Uk => "uk",
            Self::EnGb => "en-GB",
            Self::EnUs => "en-US",
            Self::De => "de",
            Self::Fr => "fr",
            Self::Es => "es",
            Self::It => "it",
            Self::PtBr => "pt-BR",
            Self::Pl => "pl",
            Self::Nl => "nl",
            Self::Cs => "cs",
            Self::Sk => "sk",
            Self::Ro => "ro",
            Self::Hu => "hu",
            Self::Sv => "sv",
            Self::No => "no",
            Self::Da => "da",
            Self::Fi => "fi",
            Self::El => "el",
            Self::Bg => "bg",
            Self::Hr => "hr",
            Self::Sr => "sr",
            Self::Lt => "lt",
            Self::Lv => "lv",
            Self::Et => "et",
            Self::Tr => "tr",
            Self::Ja => "ja",
            Self::Ko => "ko",
            Self::ZhCn => "zh-CN",
            Self::Vi => "vi",
        }
    }

    pub fn short_code(self) -> &'static str {
        match self {
            Self::Uk => "UA",
            Self::EnGb => "UK",
            Self::EnUs => "US",
            Self::De => "DE",
            Self::Fr => "FR",
            Self::Es => "ES",
            Self::It => "IT",
            Self::PtBr => "BR",
            Self::Pl => "PL",
            Self::Nl => "NL",
            Self::Cs => "CZ",
            Self::Sk => "SK",
            Self::Ro => "RO",
            Self::Hu => "HU",
            Self::Sv => "SE",
            Self::No => "NO",
            Self::Da => "DK",
            Self::Fi => "FI",
            Self::El => "GR",
            Self::Bg => "BG",
            Self::Hr => "HR",
            Self::Sr => "RS",
            Self::Lt => "LT",
            Self::Lv => "LV",
            Self::Et => "EE",
            Self::Tr => "TR",
            Self::Ja => "JP",
            Self::Ko => "KR",
            Self::ZhCn => "CN",
            Self::Vi => "VN",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Uk => "Українська (UA)",
            Self::EnGb => "English (UK)",
            Self::EnUs => "English (US)",
            Self::De => "Deutsch (DE)",
            Self::Fr => "Français (FR)",
            Self::Es => "Español (ES)",
            Self::It => "Italiano (IT)",
            Self::PtBr => "Português (BR)",
            Self::Pl => "Polski (PL)",
            Self::Nl => "Nederlands (NL)",
            Self::Cs => "Čeština (CZ)",
            Self::Sk => "Slovenčina (SK)",
            Self::Ro => "Română (RO)",
            Self::Hu => "Magyar (HU)",
            Self::Sv => "Svenska (SE)",
            Self::No => "Norsk (NO)",
            Self::Da => "Dansk (DK)",
            Self::Fi => "Suomi (FI)",
            Self::El => "Ελληνικά (GR)",
            Self::Bg => "Български (BG)",
            Self::Hr => "Hrvatski (HR)",
            Self::Sr => "Српски (RS)",
            Self::Lt => "Lietuvių (LT)",
            Self::Lv => "Latviešu (LV)",
            Self::Et => "Eesti (EE)",
            Self::Tr => "Türkçe (TR)",
            Self::Ja => "日本語 (JP)",
            Self::Ko => "한국어 (KR)",
            Self::ZhCn => "中文 (简体)",
            Self::Vi => "Tiếng Việt (VN)",
        }
    }

    pub fn native_short(self) -> &'static str {
        match self {
            Self::Uk => "Українська",
            Self::EnGb => "English (UK)",
            Self::EnUs => "English (US)",
            Self::De => "Deutsch",
            Self::Fr => "Français",
            Self::Es => "Español",
            Self::It => "Italiano",
            Self::PtBr => "Português",
            Self::Pl => "Polski",
            Self::Nl => "Nederlands",
            Self::Cs => "Čeština",
            Self::Sk => "Slovenčina",
            Self::Ro => "Română",
            Self::Hu => "Magyar",
            Self::Sv => "Svenska",
            Self::No => "Norsk",
            Self::Da => "Dansk",
            Self::Fi => "Suomi",
            Self::El => "Ελληνικά",
            Self::Bg => "Български",
            Self::Hr => "Hrvatski",
            Self::Sr => "Српски",
            Self::Lt => "Lietuvių",
            Self::Lv => "Latviešu",
            Self::Et => "Eesti",
            Self::Tr => "Türkçe",
            Self::Ja => "日本語",
            Self::Ko => "한국어",
            Self::ZhCn => "中文 (简体)",
            Self::Vi => "Tiếng Việt",
        }
    }

    /// Column index inside `translations.tsv` (after column 0 `en_gb`), for the 28 additional locales.
    #[inline]
    fn tsv_col(self) -> Option<usize> {
        match self {
            Self::Uk | Self::EnGb => None,
            Self::EnUs => Some(0),
            Self::De => Some(1),
            Self::Fr => Some(2),
            Self::Es => Some(3),
            Self::It => Some(4),
            Self::PtBr => Some(5),
            Self::Pl => Some(6),
            Self::Nl => Some(7),
            Self::Cs => Some(8),
            Self::Sk => Some(9),
            Self::Ro => Some(10),
            Self::Hu => Some(11),
            Self::Sv => Some(12),
            Self::No => Some(13),
            Self::Da => Some(14),
            Self::Fi => Some(15),
            Self::El => Some(16),
            Self::Bg => Some(17),
            Self::Hr => Some(18),
            Self::Sr => Some(19),
            Self::Lt => Some(20),
            Self::Lv => Some(21),
            Self::Et => Some(22),
            Self::Tr => Some(23),
            Self::Ja => Some(24),
            Self::Ko => Some(25),
            Self::ZhCn => Some(26),
            Self::Vi => Some(27),
        }
    }

    /// Cycles to the next language in `Lang::ALL`.
    pub fn next(self) -> Self {
        let pos = Self::ALL.iter().position(|&l| l == self).unwrap_or(0);
        Self::ALL[(pos + 1) % Self::ALL.len()]
    }

    /// Kept for quick Uk <-> EnGb toggling (and existing ViewModel compatibility).
    pub fn toggle(self) -> Self {
        match self {
            Self::Uk => Self::EnGb,
            _ => Self::Uk,
        }
    }
}

static TRANSLATIONS_TSV: &str = include_str!("translations.tsv");

fn catalog() -> &'static HashMap<&'static str, [&'static str; EXTRA_LANG_COLS]> {
    static MAP: OnceLock<HashMap<&'static str, [&'static str; EXTRA_LANG_COLS]>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut map = HashMap::with_capacity(320);
        for line in TRANSLATIONS_TSV.lines() {
            let line = line.trim_end_matches('\r');
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut it = line.split('\t');
            let Some(key) = it.next() else {
                continue;
            };
            let mut cols = [""; EXTRA_LANG_COLS];
            let mut filled = 0;
            for slot in &mut cols {
                if let Some(v) = it.next() {
                    *slot = v;
                    filled += 1;
                }
            }
            if filled == EXTRA_LANG_COLS {
                map.insert(key, cols);
            }
        }
        map
    })
}

const POCKET_HINT_EN: &str = "Drop files here\nor click '+ Paste'\n(clipboard screenshot / Ctrl+V)\n\nThen drag into Telegram";

fn pocket_hint(lang: Lang) -> &'static str {
    match lang {
        Lang::Uk => "Перетягни файли сюди\nабо натисни «+ Вставити»\n(скрін із буфера / Ctrl+V)\n\nПотім тягни купою у Telegram",
        Lang::EnGb | Lang::EnUs => POCKET_HINT_EN,
        Lang::De => "Dateien hier ablegen\noder «+ Einfügen» klicken\n(Screenshot / Strg+V)\n\nDann nach Telegram ziehen",
        Lang::Fr => "Déposez des fichiers ici\nou cliquez « + Coller »\n(capture / Ctrl+V)\n\nPuis glissez vers Telegram",
        Lang::Es => "Arrastra archivos aquí\no pulsa «+ Pegar»\n(captura / Ctrl+V)\n\nLuego arrastra a Telegram",
        Lang::It => "Trascina i file qui\no clicca «+ Incolla»\n(screenshot / Ctrl+V)\n\nPoi trascina in Telegram",
        Lang::PtBr => "Arraste arquivos aqui\nou clique em «+ Colar»\n(captura / Ctrl+V)\n\nDepois arraste ao Telegram",
        Lang::Pl => "Upuść pliki tutaj\nlub kliknij «+ Wklej»\n(zrzut ekranu / Ctrl+V)\n\nPotem przeciągnij do Telegrama",
        Lang::Nl => "Sleep bestanden hierheen\nof klik op «+ Plakken»\n(screenshot / Ctrl+V)\n\nSleep daarna naar Telegram",
        Lang::Cs => "Přetáhněte soubory sem\nnebo klikněte na «+ Vložit»\n(snímek / Ctrl+V)\n\nPak přetáhněte do Telegramu",
        Lang::Sk => "Presuňte súbory sem\nalebo kliknite «+ Prilepiť»\n(snímka / Ctrl+V)\n\nPotom presuňte do Telegramu",
        Lang::Ro => "Trage fișiere aici\nsau apasă «+ Lipește»\n(captură / Ctrl+V)\n\nApoi trage în Telegram",
        Lang::Hu => "Húzd ide a fájlokat\nvagy kattints: «+ Beillesztés»\n(képernyőkép / Ctrl+V)\n\nMajd húzd a Telegramba",
        Lang::Sv => "Släpp filer här\neller klicka «+ Klistra in»\n(skärmdump / Ctrl+V)\n\nDra sedan till Telegram",
        Lang::No => "Slipp filer her\neller klikk «+ Lim inn»\n(skjermbilde / Ctrl+V)\n\nDra deretter til Telegram",
        Lang::Da => "Slip filer her\neller klik «+ Indsæt»\n(skærmbillede / Ctrl+V)\n\nTræk derefter til Telegram",
        Lang::Fi => "Pudota tiedostot tähän\ntai paina «+ Liitä»\n(kuvakaappaus / Ctrl+V)\n\nVedä sitten Telegramiin",
        Lang::El => "Σύρετε αρχεία εδώ\nή πατήστε «+ Επικόλληση»\n(στιγμιότυπο / Ctrl+V)\n\nΈπειτα σύρετε στο Telegram",
        Lang::Bg => "Пуснете файлове тук\nили натиснете «+ Постави»\n(екранна снимка / Ctrl+V)\n\nПосле плъзнете в Telegram",
        Lang::Hr => "Ispustite datoteke ovdje\nili kliknite «+ Zalijepi»\n(snimka / Ctrl+V)\n\nZatim povucite u Telegram",
        Lang::Sr => "Превуците датотеке овде\nили кликните «+ Налепи»\n(снимак / Ctrl+V)\n\nЗатим превуците у Telegram",
        Lang::Lt => "Vilkite failus čia\narba spauskite «+ Įklijuoti»\n(ekrano kopija / Ctrl+V)\n\nTada vilkite į Telegram",
        Lang::Lv => "Ievelciet failus šeit\nvai spiediet «+ Ielīmēt»\n(ekrānuzņēmums / Ctrl+V)\n\nPēc tam velciet uz Telegram",
        Lang::Et => "Lohista failid siia\nvõi klõpsa «+ Kleebi»\n(ekraanipilt / Ctrl+V)\n\nSeejärel lohista Telegrami",
        Lang::Tr => "Dosyaları buraya bırakın\nveya «+ Yapıştır» tıklayın\n(ekran görüntüsü / Ctrl+V)\n\nSonra Telegram'a sürükleyin",
        Lang::Ja => "ファイルをここにドロップ\nまたは「+ 貼り付け」\n(スクリーンショット / Ctrl+V)\n\nTelegramへまとめてドラッグ",
        Lang::Ko => "여기에 파일을 놓거나\n«+ 붙여넣기» 클릭\n(스크린샷 / Ctrl+V)\n\n그다음 Telegram으로 드래그",
        Lang::ZhCn => "将文件拖放到此处\n或点击「+ 粘贴」\n(剪贴板截图 / Ctrl+V)\n\n然后批量拖入 Telegram",
        Lang::Vi => "Thả tệp vào đây\nhoặc bấm «+ Dán»\n(ảnh chụp / Ctrl+V)\n\nSau đó kéo vào Telegram",
    }
}

#[inline]
pub fn tr(lang: Lang, uk: &'static str, en_gb: &'static str) -> &'static str {
    match lang {
        Lang::Uk => uk,
        Lang::EnGb => en_gb,
        other => {
            if en_gb == POCKET_HINT_EN {
                return pocket_hint(other);
            }
            if let Some(col) = other.tsv_col() {
                if let Some(row) = catalog().get(en_gb) {
                    let s = row[col];
                    if !s.is_empty() {
                        return s;
                    }
                }
            }
            en_gb
        }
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
        "devbar" => tr(
            lang,
            "Dev Quick Bar (порти / Docker / WSL)",
            "Dev Quick Bar (Ports / Docker / WSL)",
        ),
        "actions" => tr(lang, "Швидкі дії", "Quick Actions"),
        "themes" => tr(lang, "Палітра тем", "Theme Palette"),
        _ => tr(lang, "Секція", "Section"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_30_languages_roundtrip_codes_and_calendars() {
        assert_eq!(Lang::ALL.len(), 30);
        for &lang in &Lang::ALL {
            assert_eq!(Lang::from_code(lang.code()), lang);
            assert!(!lang.display_name().is_empty());
            assert!(!lang.short_code().is_empty());
            assert!(!lang.native_short().is_empty());
            for d in 0..7 {
                assert!(!day_full(lang, d).is_empty());
            }
            for m in 1..=12 {
                assert!(!month_short(lang, m).is_empty());
                assert!(!month_full(lang, m).is_empty());
            }
            for f in 0..3 {
                assert!(!forecast_day_label(lang, f).is_empty());
            }
            assert!(!pocket_hint(lang).is_empty());
        }
    }

    #[test]
    fn translations_tsv_has_all_28_extra_locales_non_empty() {
        let map = catalog();
        assert!(
            map.len() >= 250,
            "expected >= 250 keys in translations.tsv, got {}",
            map.len()
        );
        for (&key, cols) in map.iter() {
            assert!(!key.is_empty());
            for (idx, val) in cols.iter().enumerate() {
                assert!(
                    !val.is_empty(),
                    "empty translation for key {:?} at col {}",
                    key,
                    idx
                );
            }
        }
        // Spot check distinct scripts across European & Asian locales
        assert_eq!(tr(Lang::De, "Налаштування", "Settings"), "Einstellungen");
        assert_eq!(tr(Lang::Ja, "Налаштування", "Settings"), "設定");
        assert_eq!(tr(Lang::Ko, "Налаштування", "Settings"), "설정");
        assert_eq!(tr(Lang::ZhCn, "Налаштування", "Settings"), "设置");
        assert_eq!(tr(Lang::El, "Налаштування", "Settings"), "Ρυθμίσεις");
    }

    #[test]
    fn system_locale_matching_handles_bcp47_variants_and_fallbacks() {
        assert_eq!(Lang::try_from_locale("uk-UA"), Some(Lang::Uk));
        assert_eq!(Lang::try_from_locale("uk_UA"), Some(Lang::Uk));
        assert_eq!(Lang::try_from_locale("en-US"), Some(Lang::EnUs));
        assert_eq!(Lang::try_from_locale("en-CA"), Some(Lang::EnUs));
        assert_eq!(Lang::try_from_locale("en-GB"), Some(Lang::EnGb));
        assert_eq!(Lang::try_from_locale("en-AU"), Some(Lang::EnGb));
        assert_eq!(Lang::try_from_locale("en"), Some(Lang::EnGb));
        assert_eq!(Lang::try_from_locale("de-AT"), Some(Lang::De));
        assert_eq!(Lang::try_from_locale("nb-NO"), Some(Lang::No));
        assert_eq!(Lang::try_from_locale("nn-NO"), Some(Lang::No));
        assert_eq!(Lang::try_from_locale("zh-Hans-CN"), Some(Lang::ZhCn));
        assert_eq!(Lang::try_from_locale("sr-Latn-RS"), Some(Lang::Sr));
        assert_eq!(Lang::try_from_locale("pt-PT"), Some(Lang::PtBr));

        // Ensure primary subtag boundary prevents false prefix matches (e.g. Filipino != Finnish)
        assert_eq!(Lang::try_from_locale("fil-PH"), None);
        assert_eq!(Lang::try_from_locale("ar-SA"), None);
        assert_eq!(Lang::try_from_locale(""), None);

        // Preferred list selects first supported language in priority order
        assert_eq!(
            Lang::resolve_from_preferred_locales(&["ar-SA", "pl-PL", "en-US"]),
            Lang::Pl
        );
        assert_eq!(
            Lang::resolve_from_preferred_locales(&["uk-UA", "en-US"]),
            Lang::Uk
        );
        // Falls back cleanly to English when no OS language is among the 30 supported locales
        assert_eq!(
            Lang::resolve_from_preferred_locales(&["ar-SA", "hi-IN"]),
            Lang::EnGb
        );
        assert_eq!(Lang::resolve_from_preferred_locales::<&str>(&[]), Lang::EnGb);
    }
}
