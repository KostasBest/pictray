//! The windows. They only exist while they are open: closed means gone, so the app needs almost no
//! memory in the tray.
//!
//! ```text
//!   main window ┌──────────────────────────────┐
//!               │ shell (our page, ui/shell)   │  title bar, navigation, film strip
//!               │   ┌──────────────────────────┤
//!               │   │ gallery (Immich's page)  │  lies on top of the shell's content area
//!               │   └──────────────────────────┤
//!               └──────────────────────────────┘
//! ```

use crate::frame::{self, SnapButton};
use crate::gallery::{self, Link};
use crate::i18n;
use crate::theme::{self, Theme};
use crate::thumbs::Thumbs;
use crate::{APP_NAME, App, data_dir};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tauri::webview::{NewWindowResponse, WebviewBuilder, WebviewWindowBuilder};
use tauri::window::{Color, Effect, EffectsBuilder};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, Url, WebviewUrl, Window,
    WindowBuilder,
};
use tauri_plugin_opener::OpenerExt;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_KEY_EVENT_KIND, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
    COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_ABORTED,
    COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED, ICoreWebView2, ICoreWebView2Controller,
};
use webview2_com::{
    AcceleratorKeyPressedEventHandler, HistoryChangedEventHandler, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, SourceChangedEventHandler,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_F, VK_F6, VK_OEM_COMMA,
};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
use windows_core::{BOOL, PWSTR};

/// Try a page that did not load again after this time.
const RELOAD: Duration = Duration::from_secs(10);
const TRANSPARENT: Color = Color(0, 0, 0, 0);

/// Where the shell wants the gallery, in physical pixels: distances from the edges of the window.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
pub struct Layout {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    visible: bool,
    /// Right to left: the window buttons are on the left.
    mirrored: bool,
    /// The maximize button: distance from the edge that it keeps to, top, width, height
    maximize: [i32; 4],
}

/// What the shell needs to know about Immich's page.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Gallery {
    pub path: String,
    pub back: bool,
    pub loading: bool,
    /// The page could not be loaded.
    pub error: bool,
    /// Our adjustments do not fit this version of Immich, its own page is shown untouched.
    pub plain: bool,
}

#[derive(Default)]
pub struct Windows {
    opening: Mutex<()>,
    layout: Mutex<Layout>,
    gallery: Mutex<Gallery>,
    snap: Mutex<Option<SnapButton>>,
    /// The page the shell should show first.
    page: Mutex<Option<String>>,
    flyout: Mutex<Flyout>,
    generation: AtomicU64,
}

#[derive(Default)]
struct Flyout {
    /// The tray icon, as left, top, width, height
    near: Option<(PhysicalPosition<f64>, PhysicalSize<f64>)>,
    wanted: bool,
    closed: Option<Instant>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Must be the same for every web page in the app.
fn browser_args() -> String {
    let mut args = String::from("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection");
    if let Some(port) = std::env::var("PICTRAY_DEBUG_PORT")
        .ok()
        .and_then(|p| p.parse::<u16>().ok())
    {
        args.push_str(&format!(" --remote-debugging-port={port}"));
    }
    args
}

/// Known before the first paint, so nothing flashes.
fn boot_script(app: &AppHandle) -> String {
    let boot =
        serde_json::json!({ "theme": theme::current(app), "words": i18n::current().for_page() });
    format!("window.__PICTRAY__ = {boot};")
}

fn window_color(theme: &Theme) -> Color {
    // `--window` from the design system
    match (theme.os, theme.theme) {
        ("11", "light") => Color(0xf3, 0xf3, 0xf3, 255),
        ("11", _) => Color(0x20, 0x20, 0x20, 255),
        (_, "light") => Color(0xf2, 0xf2, 0xf2, 255),
        _ => Color(0x1f, 0x1f, 0x1f, 255),
    }
}

fn material(window: &Window, theme: &Theme, effect: Effect) {
    let _ = if theme.material {
        let _ = window.set_background_color(Some(TRANSPARENT));
        window.set_effects(EffectsBuilder::new().effect(effect).build())
    } else {
        let _ = window.set_effects(None);
        window.set_background_color(Some(window_color(theme)))
    };
    if let Ok(hwnd) = window.hwnd() {
        frame::set_corners(hwnd, theme.os == "11");
        let Color(r, g, b, _) = window_color(theme);
        frame::set_edge_color(hwnd, r, g, b);
    }
}

/// Windows has changed its look while we are running.
pub fn apply_theme(app: &AppHandle, theme: &Theme) {
    for (label, effect) in [
        ("main", Effect::Mica),
        ("setup", Effect::Mica),
        ("flyout", Effect::Acrylic),
    ] {
        if let Some(w) = app.get_window(label) {
            material(&w, theme, effect);
        }
    }
    for label in ["shell", "setup", "flyout"] {
        if let Some(w) = app.get_webview(label) {
            let _ = w.set_zoom(theme.text_scale);
        }
    }
    restyle_gallery(app);
}

/// The main window changes its words while it is open. The flyout is built again when it is needed.
pub fn language_changed(app: &AppHandle) {
    let _ = app.emit_to("shell", "language", i18n::current().for_page());
    if let Some(w) = app.get_window("flyout") {
        let _ = w.destroy();
    }
    restyle_gallery(app);
}

// ---------------------------------------------------------------- main window

/// Windows must not be created on the main thread while it handles a message.
pub fn open_main(app: &AppHandle, page: Option<&str>) {
    let (app, page) = (app.clone(), page.map(str::to_string));
    std::thread::spawn(move || {
        let state = app.state::<Windows>();
        let _one_at_a_time = lock(&state.opening);
        if !app.state::<App>().engine.is_set_up() {
            open_setup_now(&app);
            return;
        }
        if let Some(w) = app.get_window("main") {
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
            if let Some(page) = page {
                let _ = app.emit_to("shell", "page", page);
            }
            return;
        }
        *lock(&state.page) = page;
        if let Err(e) = build_main(&app) {
            log::error!("main window: {e}");
        }
    });
}

pub fn first_page(app: &AppHandle) -> Option<String> {
    lock(&app.state::<Windows>().page).take()
}

fn server_url(app: &AppHandle) -> Option<Url> {
    app.state::<App>().engine.server()?.parse().ok()
}

fn build_main(app: &AppHandle) -> tauri::Result<()> {
    let theme = theme::current(app);
    let window = WindowBuilder::new(app, "main")
        .title(APP_NAME)
        .inner_size(1280.0, 820.0)
        .min_inner_size(900.0, 600.0)
        .center()
        .decorations(false) // own title bar
        .transparent(theme.material)
        .theme(theme::forced_theme())
        .visible(false)
        .build()?;
    material(&window, &theme, Effect::Mica);

    let size = window.inner_size()?;
    let shell = WebviewBuilder::new("shell", WebviewUrl::App("shell.html".into()))
        .additional_browser_args(&browser_args())
        .data_directory(data_dir(app).join("webview"))
        .transparent(true)
        .initialization_script(boot_script(app))
        .on_navigation(is_local);
    let shell = window.add_child(shell, PhysicalPosition::new(0, 0), size)?;
    let _ = shell.set_zoom(theme.text_scale);

    if let Some(server) = server_url(app) {
        add_gallery(app, &window, &server, &theme)?;
    }
    // Windows without a frame only get their invisible resize borders when this comes last.
    window.set_resizable(true)?;

    let w = window.clone();
    window.run_on_main_thread(move || match frame::add_snap_button(&w) {
        Ok(button) => *lock(&w.state::<Windows>().snap) = Some(button),
        Err(e) => log::warn!("no snap layouts: {e}"),
    })?;
    // Normally the shell says when it is ready. Never stay invisible if something goes wrong there.
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(5));
        if app
            .get_window("main")
            .is_some_and(|w| !w.is_visible().unwrap_or(true))
        {
            show_main(&app);
        }
    });
    Ok(())
}

/// The shell has painted itself.
pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_window("main") {
        let _ = w.show();
        let _ = w.set_focus();
    }
}

fn is_local(url: &Url) -> bool {
    // http://tauri.localhost on Windows
    url.scheme() == "tauri" || url.host_str() == Some("tauri.localhost")
}

pub fn set_layout(app: &AppHandle, layout: Layout) {
    *lock(&app.state::<Windows>().layout) = layout;
    if let Some(w) = app.get_window("main") {
        relayout(&w);
    }
}

/// Fits the pages to the window.
pub fn relayout(window: &Window) {
    let Ok(size) = window.inner_size() else {
        return;
    };
    if size.width == 0 || size.height == 0 {
        return; // minimized
    }
    let state = window.state::<Windows>();
    let l = *lock(&state.layout);
    if let Some(shell) = window.get_webview("shell") {
        let _ = shell.set_size(size);
    }
    let (w, h) = (size.width as i32, size.height as i32);
    if let Some(gallery) = window.get_webview("gallery") {
        if l.visible {
            let _ = gallery.set_position(PhysicalPosition::new(l.left, l.top));
            let _ = gallery.set_size(PhysicalSize::new(
                (w - l.left - l.right).max(1) as u32,
                (h - l.top - l.bottom).max(1) as u32,
            ));
            let _ = gallery.show();
        } else {
            let _ = gallery.hide();
        }
    }
    if let Some(snap) = &*lock(&state.snap) {
        let [side, top, width, height] = l.maximize;
        let x = if l.mirrored { side } else { w - side - width };
        snap.place(x, top, width, height);
    }
}

/// Tells the shell whether the window is in front. A moment later, because moving the focus between our
/// two pages also looks like leaving the window.
pub fn activity(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        if let Some(hwnd) = app.get_window("main").and_then(|w| w.hwnd().ok()) {
            let active = unsafe { GetForegroundWindow() } == hwnd;
            let _ = app.emit_to("shell", "active", active);
        }
    });
}

/// Keys that belong to the app even while Immich's page has the focus.
unsafe fn keep_shortcuts(
    app: &AppHandle,
    controller: &ICoreWebView2Controller,
) -> windows_core::Result<()> {
    let app = app.clone();
    let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
        let Some(args) = args else { return Ok(()) };
        let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
        let mut key = 0;
        unsafe {
            args.KeyEventKind(&raw mut kind)?;
            args.VirtualKey(&raw mut key)?;
        }
        if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN {
            return Ok(());
        }
        let control = unsafe { GetKeyState(i32::from(VK_CONTROL.0)) } < 0;
        let name = match VIRTUAL_KEY(key as u16) {
            VK_F if control => "search",
            VK_OEM_COMMA if control => "settings",
            VK_F6 => "shell",
            _ => return Ok(()),
        };
        unsafe { args.SetHandled(true)? };
        if let Some(shell) = app.get_webview("shell") {
            let _ = shell.set_focus();
            let _ = app.emit_to("shell", "shortcut", name);
        }
        Ok(())
    }));
    let mut token = 0;
    unsafe { controller.add_AcceleratorKeyPressed(&handler, &raw mut token) }
}

pub fn main_closed(app: &AppHandle) {
    let state = app.state::<Windows>();
    state.generation.fetch_add(1, Ordering::SeqCst);
    *lock(&state.snap) = None;
    *lock(&state.layout) = Layout::default();
    *lock(&state.gallery) = Gallery::default();
    tidy_up(app);
}

fn tidy_up(app: &AppHandle) {
    if app.get_window("main").is_none() && app.get_window("flyout").is_none() {
        app.state::<Thumbs>().clear();
    }
}

// ---------------------------------------------------------------- gallery

fn add_gallery(app: &AppHandle, window: &Window, server: &Url, theme: &Theme) -> tauri::Result<()> {
    let (nav_app, popup_app) = (app.clone(), app.clone());
    let (nav_server, popup_server) = (server.clone(), server.clone());
    let start = server.join("/photos").unwrap_or_else(|_| server.clone());
    let gallery = WebviewBuilder::new("gallery", WebviewUrl::External(start))
        .additional_browser_args(&browser_args())
        .data_directory(data_dir(app).join("webview"))
        .transparent(true)
        .initialization_script(gallery::script(server, theme))
        .on_navigation(move |to| {
            let from = nav_app.get_webview("gallery").and_then(|w| w.url().ok());
            follow(
                &nav_app,
                gallery::decide(&nav_server, from.as_ref(), to),
                to,
            )
        })
        .on_new_window(move |url, _| {
            // A new tab on the own server (map links, shared albums) opens in the browser as well.
            let link = match gallery::decide(&popup_server, None, &url) {
                Link::Stay => Link::Browser,
                other => other,
            };
            follow(&popup_app, link, &url);
            NewWindowResponse::Deny
        });
    // Out of sight until the shell says where it belongs.
    let gallery = window.add_child(
        gallery,
        PhysicalPosition::new(0, 0),
        PhysicalSize::new(1, 1),
    )?;
    let _ = gallery.hide();

    let events = app.clone();
    gallery.with_webview(move |w| {
        let controller = w.controller();
        let result = unsafe {
            controller
                .CoreWebView2()
                .and_then(|core| observe(&events, &core))
                .and_then(|()| keep_shortcuts(&events, &controller))
        };
        if let Err(e) = result {
            log::error!("gallery events: {e}");
        }
    })?;
    let generation = app.state::<Windows>().generation.load(Ordering::SeqCst);
    let app = app.clone();
    std::thread::spawn(move || look_after_gallery(&app, generation));
    Ok(())
}

/// Returns true if the page may open in the window.
fn follow(app: &AppHandle, link: Link, url: &Url) -> bool {
    if link == Link::Browser {
        let _ = app.opener().open_url(url.as_str(), None::<&str>);
    }
    link == Link::Stay
}

fn update_gallery(app: &AppHandle, change: impl FnOnce(&mut Gallery)) {
    let state = app.state::<Windows>();
    let new = {
        let mut g = lock(&state.gallery);
        let old = g.clone();
        change(&mut g);
        if *g == old {
            return;
        }
        g.clone()
    };
    let _ = app.emit_to("shell", "gallery", new);
}

pub fn gallery_state(app: &AppHandle) -> Gallery {
    lock(&app.state::<Windows>().gallery).clone()
}

/// Immich changes pages without loading them. WebView2 tells us about that, so the page itself does not
/// need any access to the app.
unsafe fn observe(app: &AppHandle, core: &ICoreWebView2) -> windows_core::Result<()> {
    let mut token = 0;
    let (source, history, starting, done) = (app.clone(), app.clone(), app.clone(), app.clone());
    unsafe {
        core.add_SourceChanged(
            &SourceChangedEventHandler::create(Box::new(move |core, _| {
                let mut text = PWSTR::null();
                if let Some(core) = core
                    && core.Source(&raw mut text).is_ok()
                    && let Ok(url) = webview2_com::take_pwstr(text).parse::<Url>()
                {
                    let own = server_url(&source).is_some_and(|s| s.origin() == url.origin());
                    let path = if own { url.path() } else { "" }.to_string();
                    update_gallery(&source, |g| g.path = path);
                }
                Ok(())
            })),
            &raw mut token,
        )?;
        core.add_HistoryChanged(
            &HistoryChangedEventHandler::create(Box::new(move |core, _| {
                let mut back = BOOL(0);
                if let Some(core) = core
                    && core.CanGoBack(&raw mut back).is_ok()
                {
                    update_gallery(&history, |g| g.back = back.as_bool());
                }
                Ok(())
            })),
            &raw mut token,
        )?;
        core.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, _| {
                update_gallery(&starting, |g| g.loading = true);
                Ok(())
            })),
            &raw mut token,
        )?;
        core.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                let mut ok = BOOL(0);
                let mut status = Default::default();
                if let Some(args) = args {
                    args.IsSuccess(&raw mut ok)?;
                    args.WebErrorStatus(&raw mut status)?;
                }
                // Links that we sent to the browser also end up here, as "canceled".
                let canceled = status == COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED
                    || status == COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_ABORTED;
                update_gallery(&done, |g| {
                    g.loading = false;
                    if !canceled {
                        g.error = !ok.as_bool();
                    }
                });
                restyle_gallery(&done);
                Ok(())
            })),
            &raw mut token,
        )?;
    }
    Ok(())
}

/// Looks every second whether our styles still fit, and loads the page again after an error.
fn look_after_gallery(app: &AppHandle, generation: u64) {
    let mut failed_at: Option<Instant> = None;
    loop {
        std::thread::sleep(Duration::from_secs(1));
        if app.state::<Windows>().generation.load(Ordering::SeqCst) != generation {
            return;
        }
        let Some(gallery) = app.get_webview("gallery") else {
            return;
        };
        let state = gallery_state(app);
        if state.error && !state.loading {
            let since = *failed_at.get_or_insert_with(Instant::now);
            if since.elapsed() > RELOAD {
                failed_at = None;
                let _ = gallery.reload();
            }
            continue;
        }
        failed_at = None;
        let reply = app.clone();
        let _ = gallery.eval_with_callback("window.__pictray?.state ?? ''", move |result| {
            let plain = result == "\"plain\"";
            if plain && !gallery_state(&reply).plain {
                log::warn!("Immich's page has changed, showing it untouched");
            }
            update_gallery(&reply, |g| g.plain = plain);
        });
    }
}

fn restyle_gallery(app: &AppHandle) {
    let theme = theme::current(app);
    if let Some(w) = app.get_webview("gallery") {
        let _ = w.eval(gallery::restyle_script(&theme));
    }
}

/// Goes to one of the fixed places of the library.
pub fn go(app: &AppHandle, path: &str) {
    if let Some(url) = server_url(app).and_then(|s| gallery::place(&s, path)) {
        open_in_gallery(app, &url);
    }
}

pub async fn search(app: AppHandle, text: String) {
    let Some(server) = server_url(&app) else {
        return;
    };
    let smart = crate::engine::api::has_smart_search(server.as_str()).await;
    if let Some(url) = gallery::search(&server, &text, smart) {
        open_in_gallery(&app, &url);
    }
}

fn open_in_gallery(app: &AppHandle, url: &Url) {
    if let Some(w) = app.get_webview("gallery") {
        let _ = if gallery_state(app).error {
            w.navigate(url.clone())
        } else {
            w.eval(gallery::open_script(url))
        };
    }
}

pub fn back(app: &AppHandle) {
    if let Some(w) = app.get_webview("gallery") {
        let _ = w.eval("history.back()");
    }
}

pub fn reload(app: &AppHandle) {
    if let Some(w) = app.get_webview("gallery") {
        let _ = w.reload();
    }
}

/// The server has a new address: start over with its page.
pub fn replace_gallery(app: &AppHandle) {
    if let Some(w) = app.get_window("main") {
        let _ = w.destroy();
        open_main(app, Some("settings"));
    }
}

// ---------------------------------------------------------------- setup

pub fn open_setup(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let state = app.state::<Windows>();
        let _one_at_a_time = lock(&state.opening);
        open_setup_now(&app);
    });
}

fn open_setup_now(app: &AppHandle) {
    if let Some(w) = app.get_window("setup") {
        let _ = w.unminimize();
        let _ = w.set_focus();
        return;
    }
    let theme = theme::current(app);
    let scale = theme.text_scale;
    let result = WebviewWindowBuilder::new(app, "setup", WebviewUrl::App("setup.html".into()))
        .title(APP_NAME)
        .inner_size(820.0 * scale.min(1.4), 600.0 * scale.min(1.4))
        .min_inner_size(640.0, 520.0)
        .center()
        .decorations(false)
        .transparent(true)
        .maximizable(false)
        .theme(theme::forced_theme())
        .visible(false)
        .additional_browser_args(&browser_args())
        .data_directory(data_dir(app).join("webview"))
        .initialization_script(boot_script(app))
        .on_navigation(is_local)
        .build();
    match result {
        Ok(w) => {
            let _ = w.set_zoom(scale);
            if let Some(w) = app.get_window("setup") {
                material(&w, &theme, Effect::Mica);
            }
        }
        Err(e) => log::error!("setup window: {e}"),
    }
}

// ---------------------------------------------------------------- flyout

/// Builds the flyout out of sight. Called when the pointer reaches the tray icon, so it is ready for the
/// click.
pub fn prepare_flyout(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let state = app.state::<Windows>();
        let _one_at_a_time = lock(&state.opening);
        if app.get_window("flyout").is_some() {
            return;
        }
        let theme = theme::current(&app);
        let result =
            WebviewWindowBuilder::new(&app, "flyout", WebviewUrl::App("flyout.html".into()))
                .title(APP_NAME)
                .inner_size(364.0 * theme.text_scale, 200.0)
                .decorations(false)
                .transparent(true)
                .resizable(false)
                .skip_taskbar(true)
                .always_on_top(true)
                .visible(false)
                .theme(theme::forced_theme())
                .additional_browser_args(&browser_args())
                .data_directory(data_dir(&app).join("webview"))
                .initialization_script(boot_script(&app))
                .on_navigation(is_local)
                .build();
        match result {
            Ok(w) => {
                let _ = w.set_zoom(theme.text_scale);
                if let Some(w) = app.get_window("flyout") {
                    material(&w, &theme, Effect::Acrylic);
                    if let Ok(hwnd) = w.hwnd() {
                        frame::hide_border(hwnd);
                    }
                }
                forget_flyout_later(&app);
            }
            Err(e) => log::error!("flyout: {e}"),
        }
    });
}

/// Click on the tray icon.
pub fn toggle_flyout(app: &AppHandle, position: PhysicalPosition<f64>, size: PhysicalSize<f64>) {
    let state = app.state::<Windows>();
    let visible = app
        .get_window("flyout")
        .is_some_and(|w| w.is_visible().unwrap_or(false));
    {
        let mut f = lock(&state.flyout);
        f.near = Some((position, size));
        // The click took the focus away, which has just closed it.
        let just_closed = f.closed.is_some_and(|t| t.elapsed().as_millis() < 400);
        f.wanted = !visible && !just_closed;
        if !f.wanted {
            drop(f);
            close_flyout(app);
            return;
        }
    }
    if app.get_window("flyout").is_some() {
        let _ = app.emit_to("flyout", "open", ());
    } else {
        prepare_flyout(app);
    }
}

/// The flyout knows its height (in physical pixels) and can be shown if it is wanted.
pub fn flyout_ready(app: &AppHandle, width: u32, height: u32) {
    let state = app.state::<Windows>();
    let (wanted, near) = {
        let f = lock(&state.flyout);
        (f.wanted, f.near)
    };
    let (Some(w), Some((position, size))) = (app.get_window("flyout"), near) else {
        return;
    };
    if !wanted {
        return;
    }
    let _ = w.set_size(PhysicalSize::new(width, height));
    let center = PhysicalPosition::new(
        position.x + size.width / 2.0,
        position.y + size.height / 2.0,
    );
    let monitor = app
        .monitor_from_point(center.x, center.y)
        .ok()
        .flatten()
        .or_else(|| app.primary_monitor().ok().flatten());
    if let Some(m) = monitor {
        let gap = if theme::current(app).os == "11" {
            (12.0 * m.scale_factor()).round() as i32
        } else {
            0
        };
        let area = m.work_area();
        let place = beside_tray(
            (area.position.x, area.position.y),
            (area.size.width as i32, area.size.height as i32),
            (width as i32, height as i32),
            (center.x as i32, center.y as i32),
            gap,
        );
        let _ = w.set_position(PhysicalPosition::new(place.0, place.1));
    }
    if !w.is_visible().unwrap_or(false) {
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// In the corner of the free area that is closest to the tray icon.
fn beside_tray(
    area: (i32, i32),
    area_size: (i32, i32),
    size: (i32, i32),
    icon: (i32, i32),
    gap: i32,
) -> (i32, i32) {
    let right = icon.0 > area.0 + area_size.0 / 2;
    let bottom = icon.1 > area.1 + area_size.1 / 2;
    let x = if right {
        area.0 + area_size.0 - size.0 - gap
    } else {
        area.0 + gap
    };
    let y = if bottom {
        area.1 + area_size.1 - size.1 - gap
    } else {
        area.1 + gap
    };
    (x.max(area.0), y.max(area.1))
}

pub fn close_flyout(app: &AppHandle) {
    {
        let state = app.state::<Windows>();
        let mut f = lock(&state.flyout);
        f.wanted = false;
        f.closed = Some(Instant::now());
    }
    if let Some(w) = app.get_window("flyout") {
        let _ = w.hide();
    }
    forget_flyout_later(app);
}

/// Opening again right away is fast. After a while the memory is worth more.
fn forget_flyout_later(app: &AppHandle) {
    static LATEST: AtomicU64 = AtomicU64::new(0);
    let mine = LATEST.fetch_add(1, Ordering::SeqCst) + 1;
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(30));
        let state = app.state::<Windows>();
        let idle = LATEST.load(Ordering::SeqCst) == mine && !lock(&state.flyout).wanted;
        if idle && let Some(w) = app.get_window("flyout") {
            let _ = w.destroy();
            std::thread::sleep(Duration::from_millis(500));
            tidy_up(&app);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flyout_position() {
        let size = (364, 300);
        // Taskbar at the bottom, floating on Windows 11, flush on Windows 10
        let area = ((0, 0), (1920, 1032));
        assert_eq!(
            beside_tray(area.0, area.1, size, (1700, 1050), 12),
            (1544, 720)
        );
        assert_eq!(
            beside_tray(area.0, area.1, size, (1700, 1050), 0),
            (1556, 732)
        );
        // Taskbar at the top, on the left, and on a second screen to the left
        assert_eq!(
            beside_tray((0, 48), (1920, 1032), size, (1700, 20), 0),
            (1556, 48)
        );
        assert_eq!(
            beside_tray((60, 0), (1860, 1080), size, (30, 1000), 0),
            (60, 780)
        );
        assert_eq!(
            beside_tray((-1920, 0), (1920, 1032), size, (-100, 1050), 0),
            (-364, 732)
        );
    }
}
