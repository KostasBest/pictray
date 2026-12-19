# Changelog

## [0.2.1] - unreleased

**Install:** download `Pictray_0.2.1_x64-setup.exe`, or `Pictray_0.2.1_arm64-setup.exe` for a PC with an ARM processor
like Snapdragon, and run it, also over an older version (no administrator rights needed). Windows SmartScreen may warn
because the installer is not signed: *More info → Run anyway*.

- New: a version for Windows on ARM. The x64 version needed emulation there

It starts on an ARM64 machine in our automatic test, but nobody has used it on a real ARM PC yet. If you do, tell us how it
goes.

## [0.2.0] - 2026-12-20

**Install:** download `Pictray_0.2.0_x64-setup.exe` and run it, also over an older version (no administrator rights
needed). Windows SmartScreen may warn because the installer is not signed: *More info → Run anyway*.

- Pictray speaks 13 languages: English, Chinese (simplified), Hindi, Spanish, Arabic, French, Bengali, Portuguese (Brazil),
  Russian, Urdu, Indonesian, German and Japanese
- It follows the display languages of Windows, or you choose one in the settings. The change takes effect at once
- Windows, flyout and tray menu are mirrored for Arabic and Urdu
- Numbers, dates and times follow the language
- The installer speaks nine of these languages. In Hindi, Bengali, Urdu and Indonesian it is in English

Except for English and German, the translations are machine-made. Corrections are welcome, see `CONTRIBUTING.md`.

## [0.1.0] - 2026-12-19

**Install:** download `Pictray_0.1.0_x64-setup.exe` and run it (no administrator rights needed). Windows SmartScreen may
warn because the installer is not signed: *More info → Run anyway*. You need Windows 10 or 11 and your own Immich server.

First version.

- Watches folders and uploads new photos and videos to an Immich server
- Waits until a file is complete: checks its structure, quiet time and whether another program still writes it
- Recognizes duplicates before the upload and has every upload confirmed by the server
- Continues by itself after outages, standby, crashes and restarts
- Needs an API key with the permission `asset.upload` only, kept in the Windows Credential Manager
- Window with Immich's library, own navigation, search and a film strip of running uploads
- Tray icon with status, and a small window that answers whether your photos are safe
- Native look for Windows 11 and Windows 10, light and dark, English and German
