use std::{fs, path::Path};

/// Commands that our own pages may call. What each page may use is in `capabilities/`.
/// Immich's page has no capability at all, so it can call none of them.
const COMMANDS: &[&str] = &[
    "get_state",
    "set_paused",
    "try_now",
    "get_problems",
    "retry_file",
    "skip_file",
    "show_in_folder",
    "pick_folder",
    "add_folder",
    "remove_folder",
    "suggest_folders",
    "find_server",
    "check_key",
    "set_account",
    "finish_setup",
    "get_settings",
    "set_setting",
    "set_language",
    "open_main",
    "close_flyout",
    "flyout_ready",
    "shell_start",
    "shell_painted",
    "set_layout",
    "gallery_go",
    "gallery_search",
    "gallery_back",
    "gallery_reload",
    "open_in_browser",
    "system_menu",
    "focus_gallery",
];

fn main() {
    // The pages use the design system as it is. Copied here, so there is only one source.
    let ui = Path::new("ui/design-system");
    fs::create_dir_all(ui).expect("ui/design-system");
    for (file, name) in [
        ("tokens.css", "tokens.css"),
        ("components.css", "components.css"),
        ("assets/icon.svg", "icon.svg"),
        // Generated pictures, one for each step of the setup
        ("assets/sample/09.jpg", "step-1.jpg"),
        ("assets/sample/05.jpg", "step-2.jpg"),
        ("assets/sample/12.jpg", "step-3.jpg"),
    ] {
        let from = Path::new("design-system").join(file);
        println!("cargo:rerun-if-changed={}", from.display());
        let to = ui.join(name);
        let new = fs::read(&from).expect("design system file");
        // Only write what has changed, a new date would trigger another build.
        if fs::read(&to).ok().as_ref() != Some(&new) {
            fs::write(to, new).expect("copy design system");
        }
    }
    println!("cargo:rerun-if-changed=ui");
    println!("cargo:rerun-if-changed=app.manifest");

    let windows = tauri_build::WindowsAttributes::new().app_manifest(include_str!("app.manifest"));
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .windows_attributes(windows)
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("tauri-build failed");
}
