# Changelog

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
