<div align="center">

<img src="icons/icon.png" width="96" alt="Pictray icon" />

# Pictray

**Your photos, safe on your own [Immich](https://immich.app) server.**
A small Windows app that backs up your photo folders and then gets out of the way.

[**Download**](https://github.com/KostasBest/pictray/releases) ·
[Features](#features) · [Setup](#setup) · [FAQ](#faq) · [Contributing](CONTRIBUTING.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/pictray-dark.webp" />
  <img src="docs/pictray-light.webp" width="900" alt="Pictray on Windows 11: the photo library, a strip of running uploads and the small window at the tray icon" />
</picture>

</div>

---

**You know that folder.** It is called *Camera import (2) FINAL*, it has lived on your desktop since spring, and you
will definitely back it up this weekend. Just like last weekend.

**Pictray** does it now. Choose your folders once, and everything new in them goes to your server by itself. No upload
button, no reminder, no guilt.

> Pictray is an independent project. It is not affiliated with, endorsed by or supported by Immich.

## Watch your photos develop

<div align="center">
<img src="docs/developing.webp" width="900" alt="A strip of photos. The ones being uploaded slowly turn from pale grey to full color" />
</div>

Remember darkrooms? You put a blank sheet into a tray, and slowly a picture appeared. That is our progress bar: a photo
starts out pale and gains color as it is uploaded.

**Full color is a promise.** It only appears once your server has confirmed that it has every single byte.

## Features

**Backs up properly**
- **Never uploads half a file.** A copy that stalls, a recording that is still running: Pictray waits until the file is
  really complete. Half a video is not a backup, it is a cliffhanger.
- **Never deletes anything.** Not on your PC, not on the server. There is no code for it, so there is also no bug in it.
- **Picks up where things went wrong.** Server down, Wi-Fi gone, laptop closed, PC crashed: it goes on by itself. You
  do not have to click "retry", because there is nobody who enjoys that.
- **No duplicates.** Files your server already has are recognized before the upload.

**Feels like a part of Windows**
- **Made for the Windows you have:** it looks like Windows 11 on Windows 11 and like Windows 10 on Windows 10.
- Follows your accent color, light or dark mode, text size and contrast theme.
- **Your whole library in a window,** with navigation and search that fit in.
- **Speaks your language:** English, 中文, हिन्दी, Español, العربية, Français, বাংলা, Português, Русский, اردو, Bahasa
  Indonesia, Deutsch and 日本語. It follows Windows, or you choose one in the settings. Except for English and German, the
  translations are made by a machine and nobody has read them who speaks the language at home. If something sounds odd,
  [a correction is very welcome](CONTRIBUTING.md#translations).

| Windows 11 | Windows 10 |
|:---:|:---:|
| <img src="docs/windows-11.webp" width="430" alt="Pictray in the light look of Windows 11" /> | <img src="docs/windows-10.webp" width="430" alt="Pictray in the dark, square look of Windows 10" /> |

**Stays out of the way**
- **4 to 8 MB of memory in the tray.** With the window closed, no web page is loaded. One browser tab would like a word.
- One look at the tray icon answers the only question that matters: *are my photos safe?*

## Setup

You need **Windows 10 or 11** (64-bit) and an **Immich server**.

1. Get the installer from [**Releases**](https://github.com/KostasBest/pictray/releases) and run it. No administrator
   rights needed. Take the one that ends with `x64-setup.exe`, or `arm64-setup.exe` for a PC with an ARM processor like
   Snapdragon. Not sure? *Windows Settings → System → About → System type*.
2. Pictray asks three questions:
   - **Where is your server?** The address you also use in the browser.
   - **May it upload?** Create an API key in Immich under *Account settings → API keys* and allow only `asset.upload`.
     With that key Pictray can neither read nor delete anything, even if it wanted to. It does not want to.
   - **Which folders?** Pick the ones you keep meaning to back up.
3. Sign in once in the window to see your library. That's it. Go outside, take more photos.

> **Windows SmartScreen** may warn you because the installer is not signed: *More info → Run anyway*.

| Shortcut | Action |
|---|---|
| `Ctrl` + `F` | Search |
| `Alt` + `←` | Back |
| `F5` | Reload the library |
| `Ctrl` + `,` | Settings |

## Your data stays yours

- The key is kept in the **Windows Credential Manager**, never in a file and never in the log.
- Pictray talks to **your server only**. No telemetry, no update check, no "we value your privacy" banner.
- Immich's web page is shown inside the window but has **no access** to the app or to your files.
- The upload list and a log file are in `%LOCALAPPDATA%\dev.pictray.desktop`.

## FAQ

**How does Pictray know that a file is complete?**
It is patient and a little suspicious. The file has to be left alone for a moment, no other program may be writing to
it, and formats that know their own end (JPEG, PNG, WebP, AVI, MP4, MOV, HEIC, AVIF, CR3) have to reach it. Complete
files start after 2 seconds, formats without a known end after 30. Files that look cut off wait 10 minutes and are then
uploaded as they are. Before the last piece is sent, the file is checked once more.

**I deleted a photo on the server. Will Pictray bring it back?**
No. You had your reasons.

**I deleted a photo on my PC. Is it gone on the server, too?**
No. That is the idea of a backup.

**I edited a photo.**
The new version is uploaded as a new photo. The old one stays.

**What about OneDrive?**
Files that exist only in the cloud are skipped. Otherwise Pictray would download your entire OneDrive to upload it
again, and your internet connection would never forgive us.

**What about live photos?**
The picture and its short video arrive as two separate files. XMP files are not uploaded.

**Can I pause?**
Yes. The file that is just being sent starts again from the beginning afterwards, because Immich cannot continue half
a file.

**Why the name?**
Photos develop in a tray. The app lives in the tray. We are unreasonably proud of this.

**Is there a Linux or macOS version?**
No, Pictray is for Windows only.

## Known limits

- Tested with Immich 4.0.0. It also sends the fields that versions before 3 ask for, but was not tested with them.
- The Windows 10 look was only tested on Windows 11 so far. If you run a real Windows 10, we would love to hear from you.
- The ARM64 version is built and started automatically, but nobody has used it on a real ARM PC yet. Tell us how it goes.
- Signing in with Google does not work inside an app window, Google blocks that. Use a password or another provider.
- If an Immich update changes its page a lot, Pictray shows the page untouched instead of a broken mix.

## Development

Rust and [Tauri](https://tauri.app), a hand-made [design system](design-system/README.md) and an upload service that has
been unplugged, killed and lied to in tests. It is fine. See [CONTRIBUTING.md](CONTRIBUTING.md) for how to build and
test, and [CHANGELOG.md](CHANGELOG.md) for what is new.

The photos in the screenshots are generated. No real holiday was harmed.

## License

[MIT](LICENSE). Immich is a project of its own under the AGPL-3.0, Pictray contains none of its code.
