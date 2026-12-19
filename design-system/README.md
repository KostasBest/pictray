# Pictray design system

One design, two finishes: native on Windows 11 and on Windows 10. Open [index.html](index.html) in a browser on Windows
to see every component on both systems, in light and dark and with different accent colors.

| File | What it is |
|---|---|
| [philosophy.md](philosophy.md) | Why it looks and behaves this way. Read this first |
| [components.md](components.md) | When to use which component, states, keyboard |
| [writing.md](writing.md) | Words in the interface, English and German |
| [windows-integration.md](windows-integration.md) | Detecting the system, materials, accent color, accessibility |
| `tokens.json` | All values. The only place to change them |
| `tokens.css` | Generated. Do not edit |
| `components.css` | The components, built on tokens only |
| `build.mjs` | Writes `tokens.css` and checks contrast, missing tokens and raw colors |
| `assets/` | App icon, tray icons, generated sample photos |

## Use it

```html
<html data-os="11" data-theme="dark">
<link rel="stylesheet" href="tokens.css"><link rel="stylesheet" href="components.css">
```

The app sets `data-os` and `data-theme`. Components never ask which system they run on.

## Change it

1. Edit `tokens.json`, then run `node build.mjs`. It stops if text becomes hard to read.
2. If a difference between the systems cannot be a value, add it to the last block of `components.css`.
3. Check `index.html` on both systems, in light and dark.

For another app, copy the folder, replace the icon and the fallback accent color and drop the parts about photos.
Everything else is plain Windows.
