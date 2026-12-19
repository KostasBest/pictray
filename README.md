# Pictray

Backs up the photo folders of your Windows PC to your own [Immich](https://immich.app) server, and shows your
library in its own window.

> **Unofficial.** Pictray is an independent project. It is not affiliated with, endorsed by or supported by Immich.

## What it does

- **Uploads new photos and videos by itself.** Choose folders once, everything new in them goes to your server.
- **Never uploads half a file.** A copy that stalls or a recording that is still running is uploaded when it is
  complete, not before.
- **Never deletes anything**, neither on your PC nor on the server. There is no code for it.
- **Goes on by itself** after a server outage, a lost network, standby, a crash or a restart.
- **Shows what is safe.** A photo develops from pale to full color while it is uploaded. Full color means that the
  server has confirmed it.
- **Your library in a window:** Immich's own web page, with a navigation that fits Windows.
- **Light in the tray.** With the window closed no web page is loaded: about 4 to 8 MB of memory.
- Looks like Windows 11 on Windows 11 and like Windows 10 on Windows 10. Follows your accent color, light or dark
  mode, text size and contrast theme. English and German.

## Install

You need Windows 10 or 11 and an Immich server. Run the installer, it needs no administrator rights. It is not signed,
so Windows may warn you about an unknown publisher.

On the first start Pictray asks three questions:

1. **Where is your server?** The address you also use in the browser.
2. **May it upload?** Create an API key in Immich under *Account settings → API keys* and choose only the permission
   `asset.upload`. With such a key Pictray can neither read nor delete anything.
3. **Which folders?**

Then sign in once in the window to see your library. The sign-in is separate from the key and only used for that page.

## Good to know

- **How does Pictray know that a file is complete?** It has to be left alone for a while, it must reach its own end
  (JPEG, PNG, WebP, AVI, MP4, MOV, HEIC, AVIF and CR3 tell where that is), and no other program may have it open for writing.
  Complete files start after 2 seconds, formats without a known end after 30 seconds. Files that look cut off
  wait 10 minutes and are then uploaded as they are. While uploading, the file is checked again before the last
  piece is sent.
- **Duplicates** are recognized by their checksum before the upload.
- **Deleted on the server?** Pictray does not upload that photo again.
- **Edited a photo?** The new version is uploaded as a new photo.
- **OneDrive:** files that are only in the cloud are skipped, so Pictray does not download your whole OneDrive.
- **Paused uploads** start again from the beginning of the current file. Immich cannot resume half a file.
- **Live photos** (a picture plus a short video) are uploaded as two separate files. XMP files are not uploaded.

## Your data

- The API key is kept in the Windows Credential Manager, never in a file or in the log.
- The upload list and a log file are in `%LOCALAPPDATA%\dev.pictray.desktop`.
- Pictray only talks to the server you enter. No telemetry, no update check.
- Immich's web page has no access to the app or to your files.

## Known limits

- Tested with Immich 4.0.0. The upload also sends the fields that versions before 3 ask for, but was not tested with them.
- Signing in with Google does not work inside an app window, Google blocks that. Use a password or another OAuth provider.
- If an Immich update changes its page a lot, Pictray shows the page untouched instead of a broken mix.
- The Windows 10 look was only tested on Windows 11 so far.

## Development

See [CONTRIBUTING.md](CONTRIBUTING.md). Changes are listed in [CHANGELOG.md](CHANGELOG.md).

## License

[MIT](LICENSE). Immich is a project of its own under the AGPL-3.0, Pictray contains none of its code.
