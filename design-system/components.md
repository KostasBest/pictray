# Components

Classes are in `components.css`, examples in `index.html`.

| Component | Use it for | Rules |
|---|---|---|
| `ds-window`, `ds-titlebar` | Main window, setup | Search sits in the middle of the title bar. Empty areas drag the window, double-click maximizes |
| `ds-nav` | Places in the library | One selected item. Counts only if they help. Below 900 px it is compact |
| `ds-page-header` | Title and commands of a page | Up to three commands, the rest in "More" |
| `ds-button` | Actions | `accent` once per view at most. Label is a verb: "Pause", "Add folder" |
| `ds-field`, `ds-search` | Text | Label above, result below. Never use the placeholder as the label |
| `ds-check` | Choosing from a list | Takes effect with the button |
| `ds-switch` | Settings | Takes effect at once, no save button |
| `ds-photo` | Every photo | `--develop` from 0 to 1 follows the real upload. See below |
| `ds-film` | Uploads in the main window | Waiting on the left, current in the middle, done on the right. Can be hidden, stays hidden |
| `ds-flyout`, `ds-log` | Tray | Headline answers "are my photos safe?". At most four entries, newest first |
| `ds-infobar` | A state of the whole app | One at a time, the most important one. Never for success that the headline already shows |
| `ds-setting` | Settings, folders | Icon, name, one line of explanation, one control |
| `ds-dialog` | A decision that cannot wait | Title is the question, buttons name the action. Never "Yes" and "No" |
| `ds-menu`, `ds-tooltip` | More commands, icon labels | Every icon-only button has a tooltip and an `aria-label` |
| `ds-progress` | Work without a photo | Checking files, export. Uploads use `ds-photo` |
| `ds-empty` | Nothing there yet | Say what belongs here and offer the one next step |

## Photo states

| State | Looks | Text | Class |
|---|---|---|---|
| Waiting | Pale | "Waiting" | `is-waiting` |
| Still being written | Pale, clock | "Still being written" | `is-writing` |
| Uploading | Between pale and color | "Uploading, 60 %" | `--develop: .6` |
| Safe | Full color | "Safe" | none |
| Failed | Pale, warning sign | The reason | `is-failed` |

A photo is only shown in full color when the server has confirmed it. Full color is a promise.

## Required for every screen

- States: empty, loading, normal, server not reachable, error
- Keyboard: everything reachable with Tab, lists and navigation with arrow keys, Esc closes flyouts and dialogs
- Shortcuts: `Ctrl+F` search, `Alt+Left` back, `F5` reload, `Ctrl+,` settings
- Screen reader: state changes of the headline are announced politely (`role="status"`), not every single photo
- Works at 200 % text size and at 900 × 600 px

## The Immich gallery inside the window

The gallery is Immich's own web page. Pictray replaces its sidebar and top bar and adjusts corners, font and background
to the tokens. Immich's content, icons and wording stay as they are.

- Add styles with `document.adoptedStyleSheets`. Immich 4 blocks `<style>` elements.
- If a style no longer fits after an Immich update, fall back to Immich's untouched page. Never show a broken mix.
