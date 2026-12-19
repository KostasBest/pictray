# Contributing

Docs, code and commit messages are in English. The texts of the app are in [`locales/`](locales), see [Translations](#translations).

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

With `--start-only` instead of `--env <file>` it needs no server and only checks that the app starts, shows its window,
reaches the network and quits. GitHub runs this on x64 and ARM64.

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
| `src/i18n.rs` | Which language, plural forms, numbers |
| `locales/` | The texts, one file per language |
| `src/theme.rs` | Windows version, accent color, light or dark |
| `ui/` | Our own pages, plain HTML, CSS and JavaScript |
| `capabilities/` | What each page may do. Keep in sync with `build.rs` |

## Translations

Except for English and German, the translations are machine-made. **Corrections by native speakers are very welcome**, also
for a single word. Change the text in `locales/<code>.json` and open a pull request, or open an issue with the old and the
new text. You do not need to build anything for that.

- `en.json` is the reference. A text that is missing in another language appears in English.
- Keep the names in braces, like `{name}`. They are replaced by a value and may stand anywhere in the sentence.
- Texts that depend on a number have one text for each
  [plural form](https://www.unicode.org/cldr/charts/latest/supplemental/language_plural_rules.html) of the language.
- "Safe" means: the server has confirmed the photo. "Nothing is deleted" means nothing at all, neither on the PC nor on the
  server. A translation must promise exactly that, not more and not less.
- Use the words that Windows and Immich use in your language. Short texts have no period at the end, sentences in a
  paragraph do. [More about the tone](design-system/writing.md).

To see it: `cargo run` with `PICTRAY_LANG=<code>`. `cargo test` checks that no text, placeholder or plural form is missing.

A new language needs a file in `locales/`, an entry in `LANGUAGES` in `src/i18n.rs` and, if Tauri
[has it](https://github.com/tauri-apps/tauri/tree/dev/crates/tauri-bundler/src/bundle/windows/nsis/languages), its name
under `nsis.languages` in `tauri.conf.json`.

## Switches for tests

| Variable | Effect |
|---|---|
| `PICTRAY_DATA_DIR` | Own folder for all data, and an own key |
| `PICTRAY_DEBUG_PORT` | DevTools port for all web pages |
| `PICTRAY_OS=10` or `11` | Forces a look |
| `PICTRAY_THEME=light` or `dark` | Forces a mode |
| `PICTRAY_LANG=ar` | Forces a language: `en`, `zh`, `hi`, `es`, `ar`, `fr`, `bn`, `pt`, `ru`, `ur`, `id`, `de`, `ja` |
| `PICTRAY_TEXT_SCALE=2` | Forces a text size |

`pictray --flyout` opens the window at the tray icon of the running app, `pictray --quit` ends it.

## Release

1. Raise the version in `Cargo.toml` and `tauri.conf.json` and describe it in `CHANGELOG.md`.
2. Run all checks above.
3. Push a tag `vX.Y.Z`. GitHub builds the installers for x64 and ARM64, installs, starts and uninstalls each of them, and
   creates a draft release. *Run workflow* does the same without a release.
