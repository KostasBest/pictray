# Contributing

Docs, code and commit messages are in English. Texts in the app are in English and German.

## Rules that do not change

1. **Nothing is ever deleted**, neither on the PC nor on the server. Do not add code that could.
2. **"Safe" and full color are a promise.** Only after the server has confirmed the checksum.
3. **No key in files, logs or test output.**
4. **Immich's page gets no rights in the app.** There is no capability for the `gallery` webview.
5. **The look comes from [`design-system/`](design-system/README.md).** No own colors, corners or fonts in `ui/`.

## Build

Needs Rust (stable), Node 22+ and Windows 10 or 11 with WebView2.

```powershell
cargo run
```

| Check | Command |
|---|---|
| Format | `cargo fmt --check` |
| Lints | `cargo clippy --all-targets --locked -- -D warnings` |
| Unit tests | `cargo test --locked` |
| Design system | `node design-system/build.mjs` |
| Installer without local paths | `powershell -ExecutionPolicy Bypass -File tools/build-release.ps1` |

## Tests against a real server

Both need a local Immich server at `http://localhost:2283` and a file with `TEST_EMAIL` and `TEST_PASSWORD` of an
admin account on it. They create a temporary user and generated files and remove them afterwards. **Never use a server
with real photos.**

```powershell
cargo build --example headless
node tools/upload-test.mjs --env <file> --compose <folder with the server's compose.yml>
```

Tests the upload service: names, long paths, duplicates, slow and locked files, crash, server outage, wrong key.

```powershell
cargo build
node tools/smoke-test.mjs --env <file>
```

Goes through the real app: setup, library, upload, keyboard, tray, restart. Quit a running Pictray first.

## Where things are

| Path | What |
|---|---|
| `src/engine/` | The upload service. Knows nothing about windows |
| `src/engine/ready.rs` | Is a file complete? |
| `src/engine/pipeline.rs` | Queue → checksum → upload → confirmation, and everything that can go wrong |
| `src/engine/db.rs` | The queue (SQLite) |
| `src/lib.rs` | App start and the commands for our own pages |
| `src/window.rs` | Main window, setup, flyout. They only exist while they are open |
| `src/frame.rs` | Snap layouts, system menu, corners |
| `src/gallery.*` | Link rules for Immich's page and how it is adjusted |
| `src/theme.rs` | Windows version, accent color, light or dark |
| `ui/` | Our own pages, plain HTML, CSS and JavaScript |
| `capabilities/` | What each page may do. Keep in sync with `build.rs` |

## Switches for tests

| Variable | Effect |
|---|---|
| `PICTRAY_DATA_DIR` | Own folder for all data, and an own key |
| `PICTRAY_DEBUG_PORT` | DevTools port for all web pages |
| `PICTRAY_OS=10` or `11` | Forces a look |
| `PICTRAY_THEME=light` or `dark` | Forces a mode |
| `PICTRAY_LANG=en` or `de` | Forces a language |
| `PICTRAY_TEXT_SCALE=2` | Forces a text size |

`pictray --flyout` opens the window at the tray icon of the running app, `pictray --quit` ends it.

## Release

1. Raise the version in `Cargo.toml` and `tauri.conf.json` and describe it in `CHANGELOG.md`.
2. Run all checks above.
3. Push a tag `vX.Y.Z`. GitHub builds the installer and creates a draft release.
