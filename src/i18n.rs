//! The languages of the app. All texts are in `locales/`, one file per language.
//!
//! The language is, in this order: `PICTRAY_LANG`, the choice in the settings, the first of Windows'
//! display languages that we have, English.

use serde::Serialize;
use serde_json::{Map, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, OnceLock};

pub struct Language {
    pub code: &'static str,
    /// In its own words, for the choice in the settings
    pub name: &'static str,
    /// What the web pages use to format numbers and times
    locale: &'static str,
    right_to_left: bool,
    plural: fn(u64) -> &'static str,
    numbers: Numbers,
    texts: &'static str,
}

/// How a whole number is written. Must give the same as `Intl.NumberFormat(locale)`, because the pages
/// and the tooltip show the same numbers.
struct Numbers {
    separator: &'static str,
    /// 12,34,567 instead of 1,234,567
    indian: bool,
    /// Spanish only separates from five digits on.
    from: usize,
    zero: char,
}

const fn numbers(separator: &'static str) -> Numbers {
    Numbers {
        separator,
        indian: false,
        from: 4,
        zero: '0',
    }
}

macro_rules! texts {
    ($code:literal) => {
        include_str!(concat!("../locales/", $code, ".json"))
    };
}

/// English is first: it stands in for everything that is missing elsewhere.
pub static LANGUAGES: [Language; 13] = [
    Language {
        code: "en",
        name: "English",
        locale: "en",
        right_to_left: false,
        plural: one_is_one,
        numbers: numbers(","),
        texts: texts!("en"),
    },
    Language {
        code: "de",
        name: "Deutsch",
        locale: "de",
        right_to_left: false,
        plural: one_is_one,
        numbers: numbers("."),
        texts: texts!("de"),
    },
    Language {
        code: "es",
        name: "Español",
        locale: "es",
        right_to_left: false,
        plural: spanish,
        numbers: Numbers {
            from: 5,
            ..numbers(".")
        },
        texts: texts!("es"),
    },
    Language {
        code: "fr",
        name: "Français",
        locale: "fr",
        right_to_left: false,
        plural: french,
        numbers: numbers("\u{202f}"),
        texts: texts!("fr"),
    },
    Language {
        code: "pt",
        name: "Português (Brasil)",
        locale: "pt-BR",
        right_to_left: false,
        plural: french,
        numbers: numbers("."),
        texts: texts!("pt"),
    },
    Language {
        code: "id",
        name: "Bahasa Indonesia",
        locale: "id",
        right_to_left: false,
        plural: always_other,
        numbers: numbers("."),
        texts: texts!("id"),
    },
    Language {
        code: "ru",
        name: "Русский",
        locale: "ru",
        right_to_left: false,
        plural: russian,
        numbers: numbers("\u{a0}"),
        texts: texts!("ru"),
    },
    Language {
        code: "ar",
        name: "العربية",
        locale: "ar",
        right_to_left: true,
        plural: arabic,
        numbers: numbers(","),
        texts: texts!("ar"),
    },
    Language {
        code: "ur",
        name: "اردو",
        locale: "ur",
        right_to_left: true,
        plural: one_is_one,
        numbers: numbers(","),
        texts: texts!("ur"),
    },
    Language {
        code: "hi",
        name: "हिन्दी",
        locale: "hi",
        right_to_left: false,
        plural: zero_is_one_too,
        numbers: Numbers {
            indian: true,
            ..numbers(",")
        },
        texts: texts!("hi"),
    },
    Language {
        code: "bn",
        name: "বাংলা",
        locale: "bn",
        right_to_left: false,
        plural: zero_is_one_too,
        numbers: Numbers {
            indian: true,
            zero: '০',
            ..numbers(",")
        },
        texts: texts!("bn"),
    },
    Language {
        code: "zh",
        name: "简体中文",
        locale: "zh-CN",
        right_to_left: false,
        plural: always_other,
        numbers: numbers(","),
        texts: texts!("zh"),
    },
    Language {
        code: "ja",
        name: "日本語",
        locale: "ja",
        right_to_left: false,
        plural: always_other,
        numbers: numbers(","),
        texts: texts!("ja"),
    },
];

// ---------------------------------------------------------------- plural rules, from Unicode CLDR

fn one_is_one(n: u64) -> &'static str {
    if n == 1 { "one" } else { "other" }
}

fn zero_is_one_too(n: u64) -> &'static str {
    if n <= 1 { "one" } else { "other" }
}

fn always_other(_: u64) -> &'static str {
    "other"
}

/// "1 000 000 de photos"
fn millions(n: u64) -> &'static str {
    if n != 0 && n.is_multiple_of(1_000_000) {
        "many"
    } else {
        "other"
    }
}

fn spanish(n: u64) -> &'static str {
    if n == 1 { "one" } else { millions(n) }
}

fn french(n: u64) -> &'static str {
    if n <= 1 { "one" } else { millions(n) }
}

fn russian(n: u64) -> &'static str {
    match (n % 10, n % 100) {
        (_, 11..=14) => "many",
        (1, _) => "one",
        (2..=4, _) => "few",
        _ => "many",
    }
}

fn arabic(n: u64) -> &'static str {
    match (n, n % 100) {
        (0, _) => "zero",
        (1, _) => "one",
        (2, _) => "two",
        (_, 3..=10) => "few",
        (_, 11..=99) => "many",
        _ => "other",
    }
}

// ---------------------------------------------------------------- texts

impl Language {
    fn index(&self) -> usize {
        LANGUAGES
            .iter()
            .position(|l| l.code == self.code)
            .expect("one of LANGUAGES")
    }

    fn texts(&self) -> &'static Map<String, Value> {
        static READ: [OnceLock<Map<String, Value>>; LANGUAGES.len()] =
            [const { OnceLock::new() }; LANGUAGES.len()];
        READ[self.index()].get_or_init(|| serde_json::from_str(self.texts).unwrap_or_default())
    }

    pub fn text(&self, key: &str) -> String {
        self.fill(key, &[])
    }

    /// Puts numbers into the `{placeholders}`. The first one picks the plural form.
    pub fn fill(&self, key: &str, values: &[(&str, u64)]) -> String {
        let count = values.first().map_or(0, |(_, n)| *n);
        let mut text = match find(self.texts(), key) {
            Some(Value::Object(forms)) => forms
                .get((self.plural)(count))
                .or_else(|| forms.get("other"))
                .and_then(Value::as_str),
            Some(text) => text.as_str(),
            None => None,
        }
        .unwrap_or(key)
        .to_string();
        for (name, n) in values {
            text = text.replace(&format!("{{{name}}}"), &self.number(*n));
        }
        text
    }

    pub fn number(&self, n: u64) -> String {
        let f = &self.numbers;
        let plain = n.to_string();
        let mut out = String::new();
        for (i, digit) in plain.bytes().enumerate() {
            let left = plain.len() - i;
            let border = if f.indian && left > 3 {
                !left.is_multiple_of(2)
            } else {
                left.is_multiple_of(3)
            };
            if i > 0 && border && plain.len() >= f.from {
                out.push_str(f.separator);
            }
            let digit = u32::from(digit - b'0') + f.zero as u32;
            out.push(char::from_u32(digit).unwrap_or('?'));
        }
        out
    }

    /// Everything a web page needs to speak this language.
    pub fn for_page(&self) -> Value {
        let mut texts = LANGUAGES[0].texts().clone();
        texts.extend(self.texts().clone());
        serde_json::json!({
            "lang": self.locale,
            "dir": if self.right_to_left { "rtl" } else { "ltr" },
            "texts": texts,
        })
    }

    pub fn is_right_to_left(&self) -> bool {
        self.right_to_left
    }
}

/// English stands in for a text that is missing.
fn find<'a>(texts: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    texts.get(key).or_else(|| LANGUAGES[0].texts().get(key))
}

/// A text in the current language.
pub fn text(key: &str) -> String {
    current().text(key)
}

#[derive(Serialize)]
pub struct Choice {
    code: &'static str,
    name: &'static str,
    locale: &'static str,
}

/// All languages for the settings, sorted by their own names. Scripts stay together.
pub fn choices() -> Vec<Choice> {
    let mut all: Vec<_> = LANGUAGES
        .iter()
        .map(|l| Choice {
            code: l.code,
            name: l.name,
            locale: l.locale,
        })
        .collect();
    all.sort_by_key(|c| c.name);
    all
}

// ---------------------------------------------------------------- which one

static CHOSEN: AtomicUsize = AtomicUsize::new(usize::MAX);

pub fn current() -> &'static Language {
    // For tests and screenshots, like PICTRAY_OS and PICTRAY_THEME
    static FORCED: LazyLock<Option<&Language>> =
        LazyLock::new(|| best(&[std::env::var("PICTRAY_LANG").ok()?]));
    static WINDOWS: LazyLock<&Language> =
        LazyLock::new(|| best(&display_languages()).unwrap_or(&LANGUAGES[0]));
    FORCED
        .or_else(|| LANGUAGES.get(CHOSEN.load(Ordering::Relaxed)))
        .unwrap_or_else(|| *WINDOWS)
}

/// The user's own choice. `None` follows Windows.
pub fn choose(code: Option<&str>) {
    let index = code.and_then(by_code).map_or(usize::MAX, Language::index);
    CHOSEN.store(index, Ordering::Relaxed);
}

pub fn by_code(code: &str) -> Option<&'static Language> {
    LANGUAGES.iter().find(|l| l.code == code)
}

/// The first of the wanted languages that we have. Regions do not matter: "es-MX" gets Spanish.
fn best(wanted: &[impl AsRef<str>]) -> Option<&'static Language> {
    wanted.iter().find_map(|tag| {
        let tag = tag.as_ref().to_lowercase().replace('_', "-");
        let mut parts = tag.split('-');
        let language = parts.next()?;
        let rest: Vec<_> = parts.collect();
        // Traditional Chinese is not the same as our simplified one. Better the user's next language.
        let traditional =
            !rest.contains(&"hans") && ["hant", "tw", "hk", "mo"].iter().any(|t| rest.contains(t));
        if language == "zh" && traditional {
            return None;
        }
        by_code(language)
    })
}

/// Windows' display languages, the most wanted first, like "de-DE".
fn display_languages() -> Vec<String> {
    use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    use windows_core::PWSTR;
    let (mut count, mut size) = (0, 0);
    unsafe {
        let flags = MUI_LANGUAGE_NAME;
        if GetUserPreferredUILanguages(flags, &raw mut count, None, &raw mut size).is_err() {
            return vec![];
        }
        let mut buffer = vec![0u16; size as usize];
        let into = Some(PWSTR(buffer.as_mut_ptr()));
        if GetUserPreferredUILanguages(flags, &raw mut count, into, &raw mut size).is_err() {
            return vec![];
        }
        String::from_utf16_lossy(&buffer)
            .split('\0')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    fn code(wanted: &[&str]) -> Option<&'static str> {
        best(wanted).map(|l| l.code)
    }

    #[test]
    fn the_first_known_language_wins() {
        assert_eq!(code(&["de-DE", "en-US"]), Some("de"));
        assert_eq!(code(&["eu-ES", "es-ES", "en-US"]), Some("es"));
        assert_eq!(code(&["fi-FI", "sv-SE"]), None);
        assert_eq!(code(&[]), None);
        assert_eq!(code(&[""]), None);
    }

    #[test]
    fn regions_belong_to_their_language() {
        for (tag, expected) in [
            ("es-MX", "es"),
            ("pt-PT", "pt"),
            ("pt-BR", "pt"),
            ("fr-CA", "fr"),
            ("ar-EG", "ar"),
            ("bn-IN", "bn"),
            ("ur-PK", "ur"),
            ("EN-gb", "en"),
            ("de_AT", "de"),
        ] {
            assert_eq!(code(&[tag]), Some(expected), "{tag}");
        }
        // Looks similar, but is another language (Filipino, Asturian)
        assert_eq!(code(&["fil-PH"]), None);
        assert_eq!(code(&["ast-ES"]), None);
    }

    #[test]
    fn traditional_chinese_does_not_get_simplified() {
        for tag in ["zh-CN", "zh-SG", "zh-Hans", "zh-Hans-HK", "zh"] {
            assert_eq!(code(&[tag]), Some("zh"), "{tag}");
        }
        for tag in ["zh-TW", "zh-HK", "zh-MO", "zh-Hant", "zh-Hant-TW"] {
            assert_eq!(code(&[tag]), None, "{tag}");
            assert_eq!(code(&[tag, "ja-JP", "en-US"]), Some("ja"), "{tag}");
        }
    }

    #[test]
    fn windows_tells_its_languages() {
        let list = display_languages();
        assert!(!list.is_empty());
        assert!(list.iter().all(|l| l.contains('-')), "{list:?}");
    }

    /// The forms of a text. A text without plural has one, called "".
    fn forms(value: &Value) -> BTreeMap<&str, &str> {
        match value {
            Value::Object(o) => o
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str().expect("text")))
                .collect(),
            v => [("", v.as_str().expect("text"))].into(),
        }
    }

    fn placeholders(text: &str) -> BTreeSet<&str> {
        text.split('{')
            .skip(1)
            .map(|p| p.split('}').next().unwrap())
            .collect()
    }

    #[test]
    fn every_language_is_complete() {
        let mut wrong = vec![];
        let read = |l: &Language| -> Map<String, Value> {
            serde_json::from_str(l.texts).unwrap_or_else(|e| panic!("{}.json: {e}", l.code))
        };
        let english = read(&LANGUAGES[0]);
        for l in &LANGUAGES {
            let texts = read(l);
            for key in texts.keys().filter(|k| !english.contains_key(*k)) {
                wrong.push(format!("{}: {key} is not in en.json", l.code));
            }
            // All forms that this language really uses
            let needed: BTreeSet<_> = (0..200).chain([1_000_000]).map(l.plural).collect();
            for (key, original) in &english {
                let Some(value) = texts.get(key) else {
                    wrong.push(format!("{}: {key} is missing", l.code));
                    continue;
                };
                let (forms, original) = (forms(value), forms(original));
                let expected: BTreeSet<_> = if original.contains_key("") {
                    [""].into()
                } else {
                    needed.clone()
                };
                if forms.keys().copied().collect::<BTreeSet<_>>() != expected {
                    wrong.push(format!("{}: {key} needs the forms {expected:?}", l.code));
                }
                let wanted = placeholders(original.values().last().unwrap());
                for (form, text) in forms {
                    let mut has = placeholders(text);
                    // "a photo", "two photos": these forms stand for one number only.
                    if matches!(form, "zero" | "one" | "two") && l.code == "ar" {
                        has.insert("n");
                    }
                    if has != wanted {
                        wrong.push(format!("{}: {key} needs {wanted:?}", l.code));
                    }
                    if text.trim().is_empty() || text.trim() != text {
                        wrong.push(format!(
                            "{}: {key} is empty or has spaces around it",
                            l.code
                        ));
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }

    /// No text without a use, and no use without a text.
    #[test]
    fn code_and_texts_fit_together() {
        let code = [
            include_str!("lib.rs"),
            include_str!("tray.rs"),
            include_str!("../ui/strings.js"),
            include_str!("../ui/common.js"),
            include_str!("../ui/shell.js"),
            include_str!("../ui/setup.js"),
            include_str!("../ui/flyout.js"),
        ]
        .concat();
        let english = LANGUAGES[0].texts();
        // Keys with a changing end, like `reason_${…}`
        let families = ["reason_", "state_", "key_", "folder_"];
        for key in english.keys() {
            let used =
                code.contains(&format!("\"{key}\"")) || families.iter().any(|f| key.starts_with(f));
            assert!(used, "{key} is not used");
        }
        for call in ["t(\"", "text(\"", "fill(\""] {
            for (at, _) in code.match_indices(call) {
                // Not `expect("`
                if code[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let key = code[at + call.len()..].split('"').next().unwrap();
                assert!(english.contains_key(key), "{key} is not in en.json");
            }
        }
    }

    #[test]
    fn plural_forms() {
        let check = |code: &str, expected: &[(u64, &str)]| {
            for (n, form) in expected {
                assert_eq!((by_code(code).unwrap().plural)(*n), *form, "{code} {n}");
            }
        };
        check("en", &[(0, "other"), (1, "one"), (2, "other")]);
        check(
            "fr",
            &[(0, "one"), (1, "one"), (2, "other"), (1_000_000, "many")],
        );
        check(
            "es",
            &[
                (0, "other"),
                (1, "one"),
                (1_000_001, "other"),
                (2_000_000, "many"),
            ],
        );
        check("hi", &[(0, "one"), (1, "one"), (2, "other")]);
        check("ja", &[(1, "other")]);
        check(
            "ru",
            &[
                (0, "many"),
                (1, "one"),
                (2, "few"),
                (4, "few"),
                (5, "many"),
                (11, "many"),
                (12, "many"),
                (14, "many"),
                (21, "one"),
                (22, "few"),
                (25, "many"),
                (101, "one"),
                (111, "many"),
                (112, "many"),
            ],
        );
        check(
            "ar",
            &[
                (0, "zero"),
                (1, "one"),
                (2, "two"),
                (3, "few"),
                (10, "few"),
                (11, "many"),
                (99, "many"),
                (100, "other"),
                (102, "other"),
                (103, "few"),
                (111, "many"),
                (200, "other"),
            ],
        );
    }

    #[test]
    fn numbers_like_the_web_pages() {
        // Compared with Intl.NumberFormat
        for (code, a, b, c) in [
            ("en", "1,234", "12,345", "1,234,567"),
            ("de", "1.234", "12.345", "1.234.567"),
            ("es", "1234", "12.345", "1.234.567"),
            (
                "fr",
                "1\u{202f}234",
                "12\u{202f}345",
                "1\u{202f}234\u{202f}567",
            ),
            ("pt", "1.234", "12.345", "1.234.567"),
            ("ru", "1\u{a0}234", "12\u{a0}345", "1\u{a0}234\u{a0}567"),
            ("ar", "1,234", "12,345", "1,234,567"),
            ("hi", "1,234", "12,345", "12,34,567"),
            ("bn", "১,২৩৪", "১২,৩৪৫", "১২,৩৪,৫৬৭"),
        ] {
            let l = by_code(code).unwrap();
            assert_eq!(
                [l.number(1234), l.number(12345), l.number(1_234_567)],
                [a, b, c]
            );
            assert!(!l.number(999).contains(l.numbers.separator));
        }
    }

    #[test]
    fn missing_texts_are_english() {
        let (none, english) = (Map::new(), LANGUAGES[0].texts());
        assert_eq!(find(&none, "save").unwrap(), "Save");
        assert!(find(&none, "no such key").is_none());
        assert_eq!(LANGUAGES[0].text("no such key"), "no such key");
        // English has no form "few", so "other" stands in for it.
        assert!(english["photos_wait"].get(russian(3)).is_none());
        assert!(english["photos_wait"].get("other").is_some());
    }
}
