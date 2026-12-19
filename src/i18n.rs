//! Tiny localization: English by default, German if Windows' display language is German.

use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    De,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::De => "de",
        }
    }
}

/// The user's UI language, detected once.
pub fn lang() -> Lang {
    static LANG: OnceLock<Lang> = OnceLock::new();
    *LANG.get_or_init(detect)
}

/// Pick the English or German text.
pub fn tr(en: &'static str, de: &'static str) -> &'static str {
    match lang() {
        Lang::En => en,
        Lang::De => de,
    }
}

#[cfg(windows)]
fn detect() -> Lang {
    // For tests and screenshots, like PICTRAY_OS and PICTRAY_THEME
    match std::env::var("PICTRAY_LANG").as_deref() {
        Ok("en") => return Lang::En,
        Ok("de") => return Lang::De,
        _ => {}
    }
    const LANG_GERMAN: u16 = 0x07;
    // Primary language id = lower 10 bits of the LANGID.
    let id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
    if id & 0x3ff == LANG_GERMAN {
        Lang::De
    } else {
        Lang::En
    }
}

#[cfg(not(windows))]
fn detect() -> Lang {
    let german = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .any(|v| v.starts_with("de"));
    if german { Lang::De } else { Lang::En }
}
