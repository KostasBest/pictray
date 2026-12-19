//! Pictray: an unofficial desktop client for Immich on Windows.
//!
//! - [`engine`] uploads watched folders. It runs on its own and needs no window.
//! - Everything else is the app around it: tray, windows, commands for our own pages.

pub mod engine;
mod frame;
mod gallery;
mod i18n;
mod keys;
mod theme;
mod thumbs;
mod tray;
mod window;

use engine::{ApiError, Config, Engine, FolderError, KeyScope, Problem, Snapshot, Status};
use i18n::{Lang, lang, tr};
use serde::Serialize;
use std::io::Write;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::http::{Response, StatusCode, header};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WebviewWindow, WindowEvent, Wry};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_window_state::StateFlags;
use thumbs::Thumbs;

pub(crate) const APP_NAME: &str = "Pictray";
/// Windows starts the app with this argument at sign-in.
const AUTOSTART_ARG: &str = "--autostart";
const LOG_LIMIT: u64 = 1 << 20;

pub(crate) struct App {
    pub engine: Engine,
    quitting: AtomicBool,
}

/// `PICTRAY_DATA_DIR` keeps tests away from the real settings.
pub(crate) fn data_dir(app: &AppHandle) -> PathBuf {
    match std::env::var_os("PICTRAY_DATA_DIR") {
        Some(dir) => dir.into(),
        None => app.path().app_local_data_dir().expect("local data folder"),
    }
}

/// A short answer to "are my photos safe?"
pub(crate) fn headline(s: &Snapshot) -> String {
    headline_in(lang(), s)
}

fn headline_in(lang: Lang, s: &Snapshot) -> String {
    let de = lang == Lang::De;
    let pick = |en: &str, german: &str| if de { german } else { en }.to_string();
    let failed = || match (s.failed, de) {
        (1, false) => "1 photo could not be uploaded".into(),
        (n, false) => format!("{n} photos could not be uploaded"),
        (1, true) => "1 Foto konnte nicht hochgeladen werden".into(),
        (n, true) => format!("{n} Fotos konnten nicht hochgeladen werden"),
    };
    match s.status {
        Status::SetUp => pick("Not set up yet", "Noch nicht eingerichtet"),
        Status::Key => pick("The key was rejected", "Der Schlüssel wurde abgelehnt"),
        Status::Paused => pick("Uploads are paused", "Uploads pausiert"),
        Status::Offline if s.open > 0 => pick("Server not reachable", "Server nicht erreichbar"),
        Status::Uploading => format!(
            "{} {} {} {}",
            s.done,
            pick("of", "von"),
            s.total,
            pick("safe", "gesichert")
        ),
        _ if s.failed > 0 => failed(),
        _ if s.folders.is_empty() => pick(
            "No folder is being watched",
            "Es wird kein Ordner überwacht",
        ),
        _ if s.last_safe.is_none() => pick("No photos yet", "Noch keine Fotos"),
        _ => pick("All photos are safe", "Alle Fotos gesichert"),
    }
}

// ---------------------------------------------------------------- commands for our own pages

#[derive(Clone, Serialize)]
struct View {
    headline: String,
    #[serde(flatten)]
    snapshot: Snapshot,
}

fn view(app: &AppHandle) -> View {
    let snapshot = app.state::<App>().engine.snapshot();
    View {
        headline: headline(&snapshot),
        snapshot,
    }
}

#[tauri::command]
async fn get_state(app: AppHandle) -> View {
    view(&app)
}

#[tauri::command]
async fn set_paused(app: State<'_, App>, paused: bool) -> Result<(), ()> {
    app.engine.set_paused(paused);
    Ok(())
}

#[tauri::command]
async fn try_now(app: State<'_, App>) -> Result<(), ()> {
    app.engine.try_now();
    Ok(())
}

#[tauri::command]
async fn get_problems(app: State<'_, App>) -> Result<Vec<Problem>, ()> {
    Ok(app.engine.problems())
}

#[tauri::command]
async fn retry_file(app: State<'_, App>, id: Option<i64>) -> Result<(), ()> {
    app.engine.retry(id);
    Ok(())
}

#[tauri::command]
async fn skip_file(app: State<'_, App>, id: i64) -> Result<(), ()> {
    app.engine.skip(id);
    Ok(())
}

#[tauri::command]
async fn show_in_folder(app: AppHandle, id: i64) {
    if let Some(path) = app.state::<App>().engine.file_path(id) {
        let _ = app.opener().reveal_item_in_dir(path);
    }
}

/// Lets the user pick a folder. `None` if they change their mind.
#[tauri::command]
async fn pick_folder(app: AppHandle, webview: tauri::Webview) -> Option<String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_parent(&webview.window())
        .pick_folder(move |p| {
            let _ = tx.send(p);
        });
    let path = rx.await.ok()??.into_path().ok()?;
    path.to_str().map(str::to_string)
}

#[tauri::command]
async fn add_folder(app: State<'_, App>, path: String) -> Result<(), &'static str> {
    match app.engine.add_folder(Path::new(&path)) {
        Ok(_) => Ok(()),
        Err(FolderError::AlreadyWatched) => Err("watched"),
        Err(FolderError::WindowsDrive) => Err("windows_drive"),
        Err(FolderError::NotAFolder) => Err("not_a_folder"),
    }
}

#[tauri::command]
async fn remove_folder(app: State<'_, App>, id: i64) -> Result<(), ()> {
    app.engine.remove_folder(id);
    Ok(())
}

#[derive(Serialize)]
struct Suggestion {
    path: String,
    selected: bool,
}

/// Folders where Windows users usually have photos.
#[tauri::command]
async fn suggest_folders(app: AppHandle) -> Vec<Suggestion> {
    let p = app.path();
    [
        (p.picture_dir(), true),
        (p.video_dir(), false),
        (p.download_dir(), false),
    ]
    .into_iter()
    .filter_map(|(dir, selected)| {
        let dir = dir.ok().filter(|d| d.is_dir())?;
        Some(Suggestion {
            path: dir.to_str()?.to_string(),
            selected,
        })
    })
    .collect()
}

#[derive(Serialize)]
struct Found {
    server: String,
    version: String,
    /// The key would travel unencrypted through the internet.
    unencrypted: bool,
}

#[tauri::command]
async fn find_server(address: String) -> Result<Found, ()> {
    let server = engine::discover(&address).await.map_err(|e| {
        log::info!("no server there: {e}");
    })?;
    Ok(Found {
        unencrypted: !is_private(&server.origin),
        server: server.origin,
        version: server.version,
    })
}

/// Encrypted, or not leaving the own network.
fn is_private(origin: &str) -> bool {
    let Ok(url) = origin.parse::<tauri::Url>() else {
        return false;
    };
    if url.scheme() == "https" {
        return true;
    }
    let host = url.host_str().unwrap_or_default();
    match host.trim_matches(['[', ']']).parse() {
        Ok(IpAddr::V4(ip)) => {
            ip.is_private() || ip.is_loopback() || ip.is_link_local()
                // 100.64.0.0/10, used by Tailscale
                || (ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64)
        }
        Ok(IpAddr::V6(ip)) => {
            ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local()
        }
        Err(_) => {
            !host.contains('.')
                || [
                    ".local",
                    ".lan",
                    ".home",
                    ".internal",
                    ".localhost",
                    ".home.arpa",
                    ".box",
                ]
                .iter()
                .any(|end| host.ends_with(end))
        }
    }
}

#[tauri::command]
async fn check_key(server: String, key: String) -> Result<&'static str, &'static str> {
    match Engine::check_key(&server, &key).await {
        Ok(KeyScope::UploadOnly) => Ok("upload_only"),
        Ok(KeyScope::More) => Ok("more"),
        Err(ApiError::KeyInvalid) => Err("invalid"),
        Err(ApiError::KeyMayNotUpload) => Err("permission"),
        Err(e) => {
            log::info!("key check: {e}");
            Err("unreachable")
        }
    }
}

/// Saves server and key. `key: None` keeps the stored key.
#[tauri::command]
async fn set_account(
    app: AppHandle,
    server: String,
    key: Option<String>,
    same_server: bool,
) -> Result<(), String> {
    let engine = app.state::<App>().engine.clone();
    let moved = engine.server().is_some_and(|s| s != server);
    engine.set_account(&server, key.as_deref(), same_server)?;
    if moved {
        window::replace_gallery(&app);
    }
    Ok(())
}

#[tauri::command]
async fn finish_setup(app: AppHandle, window: WebviewWindow) {
    window::open_main(&app, None);
    let _ = window.destroy();
}

#[derive(Serialize)]
struct Settings {
    autostart: bool,
    film_hidden: bool,
    nav_compact: bool,
    version: &'static str,
}

#[tauri::command]
async fn get_settings(app: AppHandle) -> Settings {
    let on = |key| app.state::<App>().engine.setting(key).is_some();
    Settings {
        autostart: app.autolaunch().is_enabled().unwrap_or(false),
        film_hidden: on("film_hidden"),
        nav_compact: on("nav_compact"),
        version: env!("CARGO_PKG_VERSION"),
    }
}

#[tauri::command]
async fn set_setting(app: AppHandle, name: String, on: bool) -> Result<(), String> {
    match name.as_str() {
        "autostart" => {
            let auto = app.autolaunch();
            if on { auto.enable() } else { auto.disable() }.map_err(|e| e.to_string())
        }
        "film_hidden" | "nav_compact" => {
            app.state::<App>()
                .engine
                .set_setting(&name, on.then_some("1"));
            Ok(())
        }
        _ => Err("unknown setting".into()),
    }
}

#[tauri::command]
async fn open_main(app: AppHandle, page: Option<String>) {
    window::close_flyout(&app);
    window::open_main(&app, page.as_deref());
}

#[tauri::command]
async fn close_flyout(app: AppHandle) {
    window::close_flyout(&app);
}

#[tauri::command]
async fn flyout_ready(app: AppHandle, width: u32, height: u32) {
    window::flyout_ready(&app, width, height);
}

#[derive(Serialize)]
struct ShellStart {
    gallery: window::Gallery,
    page: Option<String>,
}

/// The shell is loaded.
#[tauri::command]
async fn shell_start(app: AppHandle) -> ShellStart {
    ShellStart {
        gallery: window::gallery_state(&app),
        page: window::first_page(&app),
    }
}

#[tauri::command]
async fn shell_painted(app: AppHandle) {
    window::show_main(&app);
}

#[tauri::command]
fn set_layout(app: AppHandle, layout: window::Layout) {
    window::set_layout(&app, layout);
}

#[tauri::command]
async fn gallery_go(app: AppHandle, path: String) {
    window::go(&app, &path);
}

#[tauri::command]
async fn gallery_search(app: AppHandle, text: String) {
    window::search(app, text).await;
}

#[tauri::command]
async fn gallery_back(app: AppHandle) {
    window::back(&app);
}

#[tauri::command]
async fn gallery_reload(app: AppHandle) {
    window::reload(&app);
}

/// Opens a page of the user's server in the browser. `keys` is where API keys are created.
#[tauri::command]
async fn open_in_browser(app: AppHandle, server: Option<String>, page: String) -> Result<(), ()> {
    let base = server
        .or_else(|| app.state::<App>().engine.server())
        .ok_or(())?;
    let base: tauri::Url = base.parse().map_err(|_| ())?;
    if !matches!(base.scheme(), "http" | "https") {
        return Err(());
    }
    let path = match page.as_str() {
        "keys" => "/user-settings?isOpen=api-keys",
        "account" => "/user-settings",
        _ => "/photos",
    };
    let url = base.join(path).map_err(|_| ())?;
    app.opener()
        .open_url(url.as_str(), None::<&str>)
        .map_err(|_| ())
}

#[tauri::command]
async fn focus_gallery(app: AppHandle) {
    if let Some(w) = app.get_webview("gallery") {
        let _ = w.set_focus();
    }
}

/// Coordinates in physical pixels, relative to the window.
#[tauri::command]
fn system_menu(app: AppHandle, x: i32, y: i32) {
    if let Some(w) = app.get_window("main")
        && let Ok(origin) = w.inner_position()
    {
        let at = tauri::PhysicalPosition::new(origin.x + x, origin.y + y);
        let w2 = w.clone();
        let _ = w.run_on_main_thread(move || frame::system_menu(&w2, at));
    }
}

// ---------------------------------------------------------------- background

/// Passes changes of the upload service on to whoever is there to see them.
async fn show_changes(app: AppHandle) {
    let engine = app.state::<App>().engine.clone();
    let mut changes = engine.subscribe();
    let mut key_was_fine = true;
    loop {
        let visible = ["shell", "flyout"]
            .iter()
            .any(|l| app.get_webview(l).is_some());
        if visible {
            let _ = app.emit_to("shell", "state", view(&app));
            let _ = app.emit_to("flyout", "state", view(&app));
        }
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || tray::update(&handle));

        // Only the user can help here, so do not just sit quietly in the tray.
        let key_fine = engine.snapshot().status != Status::Key;
        if key_was_fine && !key_fine && app.get_window("main").is_none() {
            notify(
                &app,
                tr("The key was rejected", "Der Schlüssel wurde abgelehnt"),
                tr(
                    "Uploads are paused until you enter a new one",
                    "Uploads pausieren, bis du einen neuen eingibst",
                ),
            );
        }
        key_was_fine = key_fine;

        tokio::time::sleep(Duration::from_millis(if visible { 80 } else { 1000 })).await;
        // Some numbers are only renewed once per second, so look again even without a change.
        let patience = Duration::from_secs(if visible { 1 } else { 3600 });
        let _ = tokio::time::timeout(patience, changes.changed()).await;
    }
}

fn notify(app: &AppHandle, title: &str, body: &str) {
    let _ = app.notification().builder().title(title).body(body).show();
}

/// Small pictures for our own pages: `thumb://localhost/<id>`
fn serve_thumb(
    context: &tauri::UriSchemeContext<'_, Wry>,
    request: &tauri::http::Request<Vec<u8>>,
    reply: tauri::UriSchemeResponder,
) {
    let refuse = |status: StatusCode| {
        Response::builder()
            .status(status)
            .body(Vec::new())
            .expect("response")
    };
    // Immich's page runs in the same app and must not see local files.
    if !matches!(context.webview_label(), "shell" | "flyout") {
        return reply.respond(refuse(StatusCode::FORBIDDEN));
    }
    let app = context.app_handle().clone();
    let Ok(id) = request.uri().path().trim_start_matches('/').parse::<i64>() else {
        return reply.respond(refuse(StatusCode::BAD_REQUEST));
    };
    let answer = move |jpeg: Option<Vec<u8>>| match jpeg {
        Some(bytes) => Response::builder()
            .header(header::CONTENT_TYPE, "image/jpeg")
            .header(header::CACHE_CONTROL, "max-age=60")
            .body(bytes)
            .expect("response"),
        None => refuse(StatusCode::NOT_FOUND),
    };
    let thumbs = app.state::<Thumbs>();
    if let Some(jpeg) = thumbs.cached(id) {
        return reply.respond(answer(Some(jpeg)));
    }
    let Some(path) = app.state::<App>().engine.file_path(id) else {
        return reply.respond(answer(None));
    };
    let handle = app.clone();
    thumbs.request(
        path,
        Box::new(move |jpeg| {
            if let Some(jpeg) = &jpeg {
                handle.state::<Thumbs>().remember(id, jpeg);
            }
            reply.respond(answer(jpeg));
        }),
    );
}

pub(crate) fn quit(app: &AppHandle) {
    app.state::<App>().quitting.store(true, Ordering::SeqCst);
    // Close the windows first, so WebView2 writes cookies and sign-in to disk.
    for label in ["main", "setup", "flyout"] {
        if let Some(w) = app.get_window(label) {
            let _ = w.destroy();
        }
    }
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        app.exit(0);
    });
}

// ---------------------------------------------------------------- log file

struct LogFile(Mutex<std::fs::File>);

impl log::Log for LogFile {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.target().starts_with("pictray")
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata())
            && let Ok(mut f) = self.0.lock()
        {
            let time = engine::iso_time(engine::now());
            let _ = writeln!(f, "{time} {:5} {}", r.level(), r.args());
        }
    }
    fn flush(&self) {}
}

fn start_log(dir: &Path) {
    let path = dir.join("pictray.log");
    let _ = std::fs::create_dir_all(dir);
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > LOG_LIMIT) {
        let _ = std::fs::rename(&path, dir.join("pictray.old.log"));
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path);
    if let Ok(file) = file
        && log::set_boxed_logger(Box::new(LogFile(Mutex::new(file)))).is_ok()
    {
        log::set_max_level(log::LevelFilter::Info);
    }
}

// ---------------------------------------------------------------- start

/// Where the window was last time. Kept with the other data if tests use their own folder.
fn window_state_file() -> String {
    match std::env::var("PICTRAY_DATA_DIR") {
        Ok(dir) => format!("{dir}\\window.json"),
        Err(_) => "window.json".into(),
    }
}

pub fn run() {
    tauri::Builder::default()
        // Started a second time: pass the wish on to the instance that is already there.
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            let wants = |a: &str| args.iter().any(|x| x == a);
            if wants("--quit") {
                quit(app);
            } else if wants("--flyout") {
                tray::open_flyout(app);
            } else {
                window::open_main(app, None);
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec![AUTOSTART_ARG]),
        ))
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED)
                .with_denylist(&["flyout", "setup"])
                .with_filename(window_state_file())
                .build(),
        )
        .register_asynchronous_uri_scheme_protocol("thumb", |context, request, reply| {
            serve_thumb(&context, &request, reply);
        })
        .manage(window::Windows::default())
        .manage(Thumbs::default())
        .invoke_handler(tauri::generate_handler![
            get_state,
            set_paused,
            try_now,
            get_problems,
            retry_file,
            skip_file,
            show_in_folder,
            pick_folder,
            add_folder,
            remove_folder,
            suggest_folders,
            find_server,
            check_key,
            set_account,
            finish_setup,
            get_settings,
            set_setting,
            open_main,
            close_flyout,
            flyout_ready,
            shell_start,
            shell_painted,
            set_layout,
            gallery_go,
            gallery_search,
            gallery_back,
            gallery_reload,
            open_in_browser,
            system_menu,
            focus_gallery,
        ])
        .setup(|app| {
            let handle = app.handle();
            if std::env::args().any(|a| a == "--quit") {
                std::process::exit(0);
            }
            let dir = data_dir(handle);
            start_log(&dir);
            log::info!("Pictray {} starts", env!("CARGO_PKG_VERSION"));
            // A separate data folder also gets its own key.
            let target = match std::env::var("PICTRAY_DATA_DIR") {
                Ok(dir) => format!("Pictray upload key ({dir})"),
                Err(_) => "Pictray upload key".into(),
            };
            let keys = Box::new(keys::CredentialManager::new(&target));
            let runtime = tauri::async_runtime::handle();
            let engine = Engine::start(Config::new(dir, keys), runtime.inner())?;
            app.manage(App {
                engine,
                quitting: AtomicBool::new(false),
            });
            theme::init(handle);
            tray::build(handle)?;
            tauri::async_runtime::spawn(show_changes(handle.clone()));
            // At sign-in stay quietly in the tray.
            if !std::env::args().any(|a| a == AUTOSTART_ARG) {
                window::open_main(handle, None);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            let app = window.app_handle();
            match (window.label(), event) {
                ("main", WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }) => {
                    window::relayout(window);
                }
                ("main", WindowEvent::Focused(_)) => window::activity(app),
                ("main", WindowEvent::CloseRequested { .. }) => closing_hint(app),
                ("main", WindowEvent::Destroyed) => window::main_closed(app),
                ("main" | "setup", WindowEvent::ThemeChanged(_)) => theme::refresh(app),
                ("flyout", WindowEvent::Focused(false)) => window::close_flyout(app),
                _ => {}
            }
        })
        .build(tauri::generate_context!())
        .expect("failed to start Pictray")
        .run(|app, event| {
            // The last window is closed, but uploads go on.
            if let RunEvent::ExitRequested { api, .. } = event
                && let Some(state) = app.try_state::<App>()
                && !state.quitting.load(Ordering::SeqCst)
            {
                api.prevent_exit();
            }
        });
}

/// Say once that closing the window does not end the app.
fn closing_hint(app: &AppHandle) {
    let state = app.state::<App>();
    if state.engine.setting("tray_hint").is_none() && !state.quitting.load(Ordering::SeqCst) {
        state.engine.set_setting("tray_hint", Some("1"));
        notify(
            app,
            tr("Pictray keeps running", "Pictray läuft weiter"),
            tr(
                "New photos are still uploaded. You find Pictray next to the clock",
                "Neue Fotos werden weiter hochgeladen. Du findest Pictray neben der Uhr",
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(status: Status, done: u64, open: u64, failed: u64) -> Snapshot {
        Snapshot {
            status,
            key_problem: None,
            server: None,
            done,
            total: done + open,
            open,
            failed,
            eta: None,
            next_try: None,
            last_safe: Some(1),
            film: vec![],
            writing: vec![],
            log: vec![],
            folders: vec![engine::FolderInfo {
                id: 1,
                name: "a".into(),
                path: "a".into(),
                safe: done,
                total: done + open,
                online_only: 0,
                available: true,
            }],
        }
    }

    #[test]
    fn headlines_match_the_writing_guide() {
        let h = |l, s: &Snapshot| headline_in(l, s);
        let up = snapshot(Status::Uploading, 14, 24, 0);
        assert_eq!(h(Lang::En, &up), "14 of 38 safe");
        assert_eq!(h(Lang::De, &up), "14 von 38 gesichert");
        let idle = snapshot(Status::Idle, 38, 0, 0);
        assert_eq!(h(Lang::En, &idle), "All photos are safe");
        assert_eq!(h(Lang::De, &idle), "Alle Fotos gesichert");
        let off = snapshot(Status::Offline, 1, 24, 0);
        assert_eq!(h(Lang::De, &off), "Server nicht erreichbar");
    }

    #[test]
    fn never_claims_safety_when_something_failed() {
        for lang in [Lang::En, Lang::De] {
            let text = headline_in(lang, &snapshot(Status::Idle, 35, 0, 3));
            assert!(text.starts_with("3 "), "{text}");
        }
    }

    #[test]
    fn unencrypted_addresses() {
        for ok in [
            "https://photos.example",
            "http://192.168.1.5:2283",
            "http://localhost:2283",
            "http://nas:2283",
            "http://photos.home.lan:2283",
            "http://100.100.1.1:2283",
            "http://[::1]:2283",
        ] {
            assert!(is_private(ok), "{ok}");
        }
        assert!(!is_private("http://photos.example"));
        assert!(!is_private("http://8.8.8.8:2283"));
    }
}
