# Windows integration

## Which Windows

Read the build number at startup: **22000 or higher is Windows 11**, anything lower is Windows 10. Use `RtlGetVersion` or
the registry value `CurrentBuildNumber`. `GetVersionEx` and the product name in the registry are not reliable: the name
still says "Windows 10" on Windows 11.

- Result unknown → use the Windows 10 finish. It needs nothing that could be missing.
- `PICTRAY_OS=10` or `PICTRAY_OS=11` forces a finish, for tests and screenshots.
- Set `data-os` before the first paint, so nothing flashes.

## Material

| | Windows 11 | Windows 10 |
|---|---|---|
| Window | Mica | `--window`, solid |
| Flyout, menu | `--flyout-material` with blur | `--flyout`, solid |
| Corners | Set by Windows (`DWMWA_WINDOW_CORNER_PREFERENCE`) | None |

`--window-material` is transparent on Windows 11 so Mica shows through. Use `--window` instead when transparency effects
are off, in a contrast theme, when Mica cannot be set, or when the window is inactive and Windows removes Mica.

## Follow the user

| Setting | Behavior |
|---|---|
| Light / dark | Use the app mode. The tray icon uses the separate taskbar mode |
| Accent color | `UISettings`: `AccentDark1` in light, `AccentLight2` in dark → `--accent` |
| Text on accent | Black or white, whichever has more contrast → `--on-accent` |
| Accent too weak | Below 4.5:1 on `--window` use the next darker or lighter shade, then the Pictray blue |
| Contrast theme | `forced-colors` in `tokens.css` handles it |
| Text size | Scale the own windows with `UISettings.TextScaleFactor` |
| Reduced motion | No transitions. Photos still change with the progress |

React to changes while running. No restart.

## Window behavior

- Own title bar with the system's behavior: drag, double-click, system menu (`Alt+Space`), snapping.
- On Windows 11 the snap layout menu must appear on the maximize button. A custom title bar has to report
  `HTMAXBUTTON` for it.
- Closing hides the window to the tray. Say so once, the first time.
- The flyout opens next to the tray icon, on the side where the taskbar is. It closes when it loses focus or with Esc.
- Remember size and position. Never open outside the visible screens.

## Checked so far

| | Status |
|---|---|
| All icons exist in both icon fonts | Checked on Windows 11 |
| Text contrast of all tokens | Checked by `build.mjs` |
| Look on a real Windows 10 | **Open.** Only the forced finish was seen |
| Mica, accent color, snap layouts in the app | **Open.** Part of the build |

Windows 10 has not received free updates since October 2025. Windows 11 comes first when time is short.
