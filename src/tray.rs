//! The icon in the taskbar. Its shape tells the state, its tooltip says it in words.

use crate::engine::{Snapshot, Status};
use crate::i18n::{self, text};
use crate::{App, theme, window};
use std::sync::{Mutex, PoisonError};
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetSystemMetrics, GetWindowLongPtrW, SM_CXSMICON, SetWindowLongPtrW,
    WS_EX_LAYOUTRTL,
};

const ID: &str = "pictray";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Idle,
    Uploading,
    Paused,
    Offline,
    Error,
}

macro_rules! icons {
    ($($shape:ident $name:literal),*) => {
        /// PNG data for a shape, light or dark, at 16, 20, 24, 32 and 48 pixels
        fn png(shape: Shape, light: bool, size: u32) -> &'static [u8] {
            match (shape, light, size) {
                $(
                    (Shape::$shape, true, 16) => include_bytes!(concat!("../icons/tray/", $name, "-light-16.png")),
                    (Shape::$shape, true, 20) => include_bytes!(concat!("../icons/tray/", $name, "-light-20.png")),
                    (Shape::$shape, true, 24) => include_bytes!(concat!("../icons/tray/", $name, "-light-24.png")),
                    (Shape::$shape, true, 32) => include_bytes!(concat!("../icons/tray/", $name, "-light-32.png")),
                    (Shape::$shape, true, _) => include_bytes!(concat!("../icons/tray/", $name, "-light-48.png")),
                    (Shape::$shape, false, 16) => include_bytes!(concat!("../icons/tray/", $name, "-dark-16.png")),
                    (Shape::$shape, false, 20) => include_bytes!(concat!("../icons/tray/", $name, "-dark-20.png")),
                    (Shape::$shape, false, 24) => include_bytes!(concat!("../icons/tray/", $name, "-dark-24.png")),
                    (Shape::$shape, false, 32) => include_bytes!(concat!("../icons/tray/", $name, "-dark-32.png")),
                    (Shape::$shape, false, _) => include_bytes!(concat!("../icons/tray/", $name, "-dark-48.png")),
                )*
            }
        }
    };
}
icons!(Idle "idle", Uploading "uploading", Paused "paused", Offline "offline", Error "error");

/// Shape, light icon, icon size, tooltip, paused
type Shown = (Shape, bool, u32, String, bool);

pub struct Tray {
    pause: MenuItem<Wry>,
    /// The other entries, with the key of their text
    items: Vec<(MenuItem<Wry>, &'static str)>,
    shown: Mutex<Option<Shown>>,
}

fn shape(s: &Snapshot) -> Shape {
    match s.status {
        Status::Key => Shape::Error,
        Status::Paused => Shape::Paused,
        Status::Offline if s.open > 0 => Shape::Offline,
        Status::Uploading => Shape::Uploading,
        _ if s.failed > 0 => Shape::Error,
        _ => Shape::Idle,
    }
}

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    // The id is also the key of the text.
    let item = |id: &str| MenuItem::with_id(app, id, text(id), true, None::<&str>);
    let open = item("open")?;
    let pause = item("pause")?;
    let folders = item("folders")?;
    let settings = item("settings")?;
    let quit = item("quit")?;
    let line = PredefinedMenuItem::separator(app)?;
    let line2 = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(
        app,
        &[&open, &pause, &line, &folders, &settings, &line2, &quit],
    )?;
    app.manage(Tray {
        pause,
        items: vec![
            (open, "open"),
            (folders, "folders"),
            (settings, "settings"),
            (quit, "quit"),
        ],
        shown: Mutex::new(None),
    });
    TrayIconBuilder::with_id(ID)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => window::open_main(app, None),
            "pause" => {
                let engine = &app.state::<App>().engine;
                engine.set_paused(engine.snapshot().status != Status::Paused);
            }
            page @ ("folders" | "settings") => window::open_main(app, Some(page)),
            "quit" => crate::quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            let app = tray.app_handle();
            let ready = app.state::<App>().engine.is_set_up();
            match event {
                TrayIconEvent::Enter { .. } if ready => window::prepare_flyout(app),
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    rect,
                    ..
                } => {
                    if ready {
                        let scale = 1.0; // the values are physical already
                        window::toggle_flyout(
                            app,
                            rect.position.to_physical(scale),
                            rect.size.to_physical(scale),
                        );
                    } else {
                        window::open_setup(app);
                    }
                }
                TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                } => {
                    window::close_flyout(app);
                    window::open_main(app, None);
                }
                _ => {}
            }
        })
        .build(app)?;
    mirror_menu(app);
    update(app);
    Ok(())
}

/// The same as a click on the icon, for `pictray --flyout`.
pub fn open_flyout(app: &AppHandle) {
    if !app.state::<App>().engine.is_set_up() {
        return window::open_setup(app);
    }
    if let Some(Ok(Some(rect))) = app.tray_by_id(ID).map(|t| t.rect()) {
        window::toggle_flyout(
            app,
            rect.position.to_physical(1.0),
            rect.size.to_physical(1.0),
        );
    }
}

pub fn language_changed(app: &AppHandle) {
    if let Some(tray) = app.try_state::<Tray>() {
        for (item, key) in &tray.items {
            let _ = item.set_text(text(key));
        }
        // The tooltip and "Pause" as well
        *tray.shown.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
    mirror_menu(app);
    update(app);
}

/// A menu is laid out like the window that it belongs to. Here that is the invisible one of the icon.
fn mirror_menu(app: &AppHandle) {
    let right_to_left = i18n::current().is_right_to_left();
    if let Some(icon) = app.tray_by_id(ID) {
        let _ = icon.with_inner_tray_icon(move |icon| unsafe {
            let hwnd = HWND(icon.window_handle());
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let bit = WS_EX_LAYOUTRTL.0 as isize;
            let new = if right_to_left {
                style | bit
            } else {
                style & !bit
            };
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new);
        });
    }
}

/// Brings icon and tooltip up to date.
pub fn update(app: &AppHandle) {
    let (Some(icon), Some(tray)) = (app.tray_by_id(ID), app.try_state::<Tray>()) else {
        return;
    };
    let s = app.state::<App>().engine.snapshot();
    let wanted = unsafe { GetSystemMetrics(SM_CXSMICON) } as u32;
    let size = [16, 20, 24, 32]
        .into_iter()
        .find(|s| *s >= wanted)
        .unwrap_or(48);
    let light = theme::current(app).dark_taskbar;
    let tooltip = format!("Pictray\n{}", crate::headline(&s));
    let paused = s.status == Status::Paused;
    let new = (shape(&s), light, size, tooltip, paused);
    let mut shown = tray.shown.lock().unwrap_or_else(PoisonError::into_inner);
    if shown.as_ref() == Some(&new) {
        return;
    }
    if shown.as_ref().map(|o| (o.0, o.1, o.2)) != Some((new.0, new.1, new.2))
        && let Ok(image) = Image::from_bytes(png(new.0, light, size))
    {
        let _ = icon.set_icon(Some(image));
    }
    let _ = icon.set_tooltip(Some(&new.3));
    let _ = tray
        .pause
        .set_text(text(if paused { "resume" } else { "pause" }));
    *shown = Some(new);
}
