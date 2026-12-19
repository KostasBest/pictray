//! Looks like the Windows it runs on: which version, light or dark, accent color, transparency, text
//! size. See `design-system/windows-integration.md`.
//!
//! For tests and screenshots `PICTRAY_OS=10|11`, `PICTRAY_THEME=light|dark` and
//! `PICTRAY_TEXT_SCALE=2` force a look.

use serde::Serialize;
use std::sync::{Mutex, PoisonError};
use tauri::{AppHandle, Emitter, Manager};
use windows::Foundation::TypedEventHandler;
use windows::UI::Color;
use windows::UI::ViewManagement::{UIColorType, UISettings};
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows_core::{HSTRING, w};

const FIRST_WINDOWS_11: u32 = 22000;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Theme {
    /// "11" or "10"
    pub os: &'static str,
    /// "light" or "dark"
    pub theme: &'static str,
    pub accent: String,
    pub on_accent: &'static str,
    /// Mica behind the window, blur behind the flyout
    pub material: bool,
    pub text_scale: f64,
    /// The taskbar has its own light or dark mode.
    #[serde(skip)]
    pub dark_taskbar: bool,
}

pub struct ThemeState {
    current: Mutex<Theme>,
    settings: Option<UISettings>,
}

pub fn is_windows_11() -> bool {
    match std::env::var("PICTRAY_OS").as_deref() {
        Ok("10") => return false,
        Ok("11") => return true,
        _ => {}
    }
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // Unknown: use the Windows 10 look, it needs nothing that could be missing.
    unsafe { RtlGetVersion(&mut info) }.is_ok() && info.dwBuildNumber >= FIRST_WINDOWS_11
}

/// Forced by `PICTRAY_THEME`, otherwise `None`: follow Windows.
pub fn forced_theme() -> Option<tauri::Theme> {
    match std::env::var("PICTRAY_THEME").as_deref() {
        Ok("light") => Some(tauri::Theme::Light),
        Ok("dark") => Some(tauri::Theme::Dark),
        _ => None,
    }
}

fn uses_light(value: &str) -> bool {
    let mut data = 1u32;
    let mut size = size_of::<u32>() as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            &HSTRING::from(value),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut data).cast()),
            Some(&raw mut size),
        )
    };
    result.is_err() || data != 0
}

fn read(settings: Option<&UISettings>) -> Theme {
    let dark = match forced_theme() {
        Some(t) => t == tauri::Theme::Dark,
        None => !uses_light("AppsUseLightTheme"),
    };
    let windows_11 = is_windows_11();
    let shades = if dark {
        [UIColorType::AccentLight2, UIColorType::AccentLight3]
    } else {
        [UIColorType::AccentDark1, UIColorType::AccentDark2]
    };
    let shades: Vec<Rgb> = shades
        .iter()
        .filter_map(|s| settings?.GetColorValue(*s).ok())
        .map(|Color { R, G, B, .. }| [R, G, B])
        .collect();
    let (accent, on_accent) = choose_accent(&shades, windows_11, dark);
    Theme {
        os: if windows_11 { "11" } else { "10" },
        theme: if dark { "dark" } else { "light" },
        accent: format!("#{}", crate::engine::api::hex(&accent)),
        on_accent,
        material: windows_11 && settings.is_none_or(|s| s.AdvancedEffectsEnabled().unwrap_or(true)),
        text_scale: std::env::var("PICTRAY_TEXT_SCALE")
            .ok()
            .and_then(|s| s.parse().ok())
            .or_else(|| settings?.TextScaleFactor().ok())
            .unwrap_or(1.0)
            .clamp(1.0, 2.25),
        dark_taskbar: !uses_light("SystemUsesLightTheme"),
    }
}

// ---------------------------------------------------------------- accent color

type Rgb = [u8; 3];

fn luminance(c: Rgb) -> f64 {
    let f = |v: u8| {
        let v = f64::from(v) / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2])
}

fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The user's accent color if it is readable on the window, else the next shade, else Pictray's blue.
/// Also says whether black or white text is easier to read on it.
fn choose_accent(shades: &[Rgb], windows_11: bool, dark: bool) -> (Rgb, &'static str) {
    // `--window` and the fallback accent from design-system/tokens.json
    let (window, fallback) = match (windows_11, dark) {
        (true, false) => ([0xf3; 3], [0x1b, 0x4b, 0x8a]),
        (false, false) => ([0xf2; 3], [0x1b, 0x4b, 0x8a]),
        (true, true) => ([0x20; 3], [0x9c, 0xc2, 0xf5]),
        (false, true) => ([0x1f; 3], [0x9c, 0xc2, 0xf5]),
    };
    let accent = shades
        .iter()
        .copied()
        .find(|s| contrast(*s, window) >= 4.5)
        .unwrap_or(fallback);
    let white = contrast(accent, [255; 3]) >= contrast(accent, [0; 3]);
    (accent, if white { "#ffffff" } else { "#000000" })
}

// ---------------------------------------------------------------- live changes

pub fn init(app: &AppHandle) {
    let settings = UISettings::new()
        .inspect_err(|e| log::warn!("no UISettings: {e}"))
        .ok();
    if let Some(s) = &settings {
        let (a, b, c) = (app.clone(), app.clone(), app.clone());
        let _ = s.ColorValuesChanged(&TypedEventHandler::new(move |_, _| {
            refresh(&a);
            Ok(())
        }));
        let _ = s.TextScaleFactorChanged(&TypedEventHandler::new(move |_, _| {
            refresh(&b);
            Ok(())
        }));
        let _ = s.AdvancedEffectsEnabledChanged(&TypedEventHandler::new(move |_, _| {
            refresh(&c);
            Ok(())
        }));
    }
    app.manage(ThemeState {
        current: Mutex::new(read(settings.as_ref())),
        settings,
    });
}

pub fn current(app: &AppHandle) -> Theme {
    let state = app.state::<ThemeState>();
    let theme = state.current.lock().unwrap_or_else(PoisonError::into_inner);
    theme.clone()
}

/// Reads everything again and tells the windows if something is different.
pub fn refresh(app: &AppHandle) {
    let state = app.state::<ThemeState>();
    let new = read(state.settings.as_ref());
    let changed = {
        let mut old = state.current.lock().unwrap_or_else(PoisonError::into_inner);
        let changed = *old != new;
        *old = new.clone();
        changed
    };
    if changed {
        let _ = app.emit("theme", &new);
        let app = app.clone();
        let _ = app.clone().run_on_main_thread(move || {
            crate::window::apply_theme(&app, &new);
            crate::tray::update(&app);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accent_is_always_readable() {
        // Every accent color Windows could hand us, in coarse steps
        for (w11, dark, window) in [
            (true, false, [0xf3; 3]),
            (true, true, [0x20; 3]),
            (false, false, [0xf2; 3]),
            (false, true, [0x1f; 3]),
        ] {
            for r in (0..=255).step_by(51) {
                for g in (0..=255).step_by(51) {
                    for b in (0..=255).step_by(51) {
                        let (accent, text) = choose_accent(&[[r, g, b]], w11, dark);
                        assert!(contrast(accent, window) >= 4.5);
                        let text = if text == "#ffffff" { [255; 3] } else { [0; 3] };
                        assert!(contrast(accent, text) >= 4.5);
                    }
                }
            }
        }
    }

    #[test]
    fn the_users_color_comes_first() {
        let blue = [0, 0x5f, 0xb8];
        assert_eq!(choose_accent(&[blue], true, false), (blue, "#ffffff"));
        // Yellow on light grey is unreadable, the darker shade is fine
        let shades = [[0xff, 0xd0, 0], [0x6b, 0x4e, 0]];
        assert_eq!(choose_accent(&shades, true, false).0, shades[1]);
        assert_eq!(choose_accent(&[], false, true).0, [0x9c, 0xc2, 0xf5]);
    }
}
