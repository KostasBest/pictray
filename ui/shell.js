// The main window: title bar, navigation, our own pages (folders, settings) and the film strip.
// Immich's page lies in front of #slot as a second web view. We only tell the app where that is.

const $ = (id) => document.getElementById(id);
const PLACES = [
  ["E91B", "photos", "/photos"], ["E721", "explore", "/explore"], ["E707", "map", "/map"], ["E716", "people", "/people"],
  ["EB51", "favorites", "/favorites"], null,
  ["E8F1", "albums", "/albums"], ["E72D", "shared", "/sharing"], ["E7B8", "archive", "/archive"], ["E74D", "trash", "/trash"],
];

let state = null; // the upload service, see src/engine/status.rs
let gallery = { path: "", back: false, loading: true, error: false, plain: false };
let settings = {};
let page = "gallery"; // gallery, folders or settings
let problems = [];
let loadedOnce = false;
let noticeGone = false;

// ---------------------------------------------------------------- title bar
const search = h("input", { type: "search", "aria-label": T.search, placeholder: T.search, spellcheck: "false" });
$("titlebar").append(
  h("button", { id: "back", class: "ds-button subtle icon", type: "button", "aria-label": T.back, title: T.back, onclick: goBack }, icon("E72B")),
  h("span", { class: "app", "data-tauri-drag-region": true }, h("img", { src: "design-system/icon.svg", width: 18, height: 18, alt: "", "data-tauri-drag-region": true }), h("span", { "data-tauri-drag-region": true }, "Pictray")),
  h("span", { class: "drag", "data-tauri-drag-region": true }),
  h("form", { id: "search", class: "ds-search", role: "search", onsubmit: (e) => { e.preventDefault(); submitSearch(); } }, icon("E721"), search, h("kbd", {}, T.ctrlF)),
  h("span", { class: "drag", "data-tauri-drag-region": true }),
  h("div", { class: "ds-caption-buttons" },
    h("button", { class: "ds-caption-button", type: "button", tabindex: -1, "aria-label": T.minimize, title: T.minimize, onclick: () => windowCommand("minimize") }, icon("E921")),
    h("button", { id: "maximize", class: "ds-caption-button", type: "button", tabindex: -1, "aria-label": T.maximize, onclick: () => windowCommand("toggle_maximize") }, icon("E922")),
    h("button", { class: "ds-caption-button close", type: "button", tabindex: -1, "aria-label": T.close, title: T.close, onclick: () => windowCommand("close") }, icon("E8BB"))),
);
$("titlebar").addEventListener("contextmenu", (e) => {
  if (!e.target.closest("button, form")) invoke("system_menu", { x: Math.round(e.clientX * devicePixelRatio), y: Math.round(e.clientY * devicePixelRatio) });
});

function submitSearch() {
  const text = search.value.trim();
  if (!text) return;
  show("gallery");
  invoke("gallery_search", { text });
}
function goBack() {
  if (page !== "gallery") show("gallery");
  else invoke("gallery_back");
}

// ---------------------------------------------------------------- navigation
const navItem = (code, name, onclick, path) =>
  h("button", { class: "ds-nav-item", type: "button", "data-name": name, "data-path": path, "aria-label": T[name], title: T[name], onclick }, icon(code), h("span", {}, T[name]));
const nav = $("nav");
nav.setAttribute("aria-label", T.library);
nav.append(
  h("button", { class: "ds-nav-item", type: "button", "aria-label": T.toggleNav, title: T.toggleNav, style: "width: var(--nav-compact)", onclick: () => saveSetting("nav_compact", !settings.nav_compact) }, icon("E700")),
  ...PLACES.map((p) => (p ? navItem(p[0], p[1], () => { show("gallery"); invoke("gallery_go", { path: p[2] }); }, p[2]) : h("p", { class: "ds-nav-header" }, T.collection))),
  h("span", { class: "ds-nav-fill" }),
  h("hr", { class: "ds-divider" }),
  navItem("E8B7", "folders", () => show("folders")),
  navItem("E713", "settings", () => show("settings")),
);
nav.querySelector('[data-name="folders"]').append(h("span", { class: "count ds-num", id: "folder-count" }));
nav.addEventListener("keydown", (e) => {
  const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
  if (!step) return;
  e.preventDefault();
  const items = [...nav.querySelectorAll("button:not(:disabled)")].filter((b) => b.offsetParent);
  items[(items.indexOf(document.activeElement) + step + items.length) % items.length].focus();
});

function show(name) {
  if (name !== "gallery" && page === name) return;
  page = name;
  if (name === "folders") loadProblems();
  render();
}

// ---------------------------------------------------------------- drawing
function render() {
  if (!state) return;
  const signedIn = gallery.path && !gallery.path.startsWith("/auth");
  const library = signedIn && !gallery.plain && !gallery.error;
  for (const b of nav.querySelectorAll("[data-name]")) {
    const path = b.dataset.path;
    const here = path ? page === "gallery" && library && (gallery.path === path || gallery.path.startsWith(`${path}/`)) : page === b.dataset.name;
    if (here) b.setAttribute("aria-current", "page");
    else b.removeAttribute("aria-current");
    if (path) b.disabled = !library;
  }
  $("search").hidden = !library;
  $("back").disabled = page === "gallery" && !gallery.back;
  setText($("folder-count"), state.folders.length ? num(state.folders.length) : "");
  $("shell").classList.toggle("is-compact", !!settings.nav_compact || innerWidth < 900);

  const header = $("header");
  const withHeader = page !== "gallery" || (gallery.path === "/photos" && !gallery.plain && !gallery.error && loadedOnce);
  header.hidden = !withHeader;
  if (withHeader) drawHeader(header);
  $("slot").hidden = page !== "gallery";
  $("page").hidden = page === "gallery";
  if (page === "gallery") drawSlot();
  else if (page === "folders") drawFolders();
  else drawSettings();
  drawBar();
  drawFilm();
  placeGallery();
}

/** Redraws a part only if its content is different, so focus and scrolling stay. */
function redraw(element, key, build) {
  const text = JSON.stringify(key);
  if (element.dataset.key === text) return;
  const focused = element.contains(document.activeElement) ? document.activeElement.dataset.focus : null;
  element.dataset.key = text;
  element.replaceChildren(...[build()].flat().filter(Boolean));
  if (focused) element.querySelector(`[data-focus="${focused}"]`)?.focus();
}

function drawHeader(header) {
  const name = page === "gallery" ? "photos" : page;
  redraw(header, name, () => [
    h("h1", { class: "ds-title" }, T[name]),
    page === "gallery" && iconButton("E72C", `${T.reload} (F5)`, () => invoke("gallery_reload")),
    page === "gallery" && iconButton("E8A7", T.openBrowser, () => invoke("open_in_browser", { page: "photos" })),
    page === "folders" && button([icon("E710"), T.addFolder], addFolder, state.folders.length ? "accent" : ""),
  ]);
}

function drawSlot() {
  redraw($("slot"), [gallery.error, loadedOnce], () =>
    gallery.error
      ? h("div", { class: "ds-empty" }, icon("EB5E", "large"), h("h2", { class: "ds-subtitle" }, T.offline), h("p", { class: "ds-muted" }, T.noPage),
          button(T.tryNow, () => { invoke("gallery_reload"); invoke("try_now"); }, "accent"))
      : !loadedOnce && h("p", { class: "ds-muted", role: "status" }, T.loading));
}

function drawBar() {
  const s = state;
  const kind = s.status === "key" ? `key-${s.key_problem}`
    : s.status === "offline" && s.open && settings.film_hidden ? "offline"
    : gallery.plain && page === "gallery" && !noticeGone ? "plain" : "";
  redraw($("bar"), kind, () => {
    if (!kind) return null;
    if (kind === "offline") {
      return h("div", { class: "ds-infobar warning", role: "status" }, icon("E7BA"), h("p", { class: "text" }, h("span", { class: "ds-strong" }, `${T.offline}. `), h("span", { id: "bar-detail" })),
        button(T.tryNow, () => invoke("try_now")));
    }
    if (kind === "plain") {
      return h("div", { class: "ds-infobar", role: "status" }, icon("E946"), h("p", { class: "text" }, T.changed), button(T.dismiss, () => { noticeGone = true; render(); }, "subtle"));
    }
    return h("div", { class: "ds-infobar error", role: "alert" }, icon("E783"),
      h("p", { class: "text" }, h("span", { class: "ds-strong" }, `${T.keyTitle[s.key_problem]} `), T.keyText[s.key_problem]), button(T.enterKey, changeKey));
  });
  if (kind === "offline") setText($("bar-detail"), detail(s));
}

// ---------------------------------------------------------------- film strip
const reel = new Map(); // photo id -> element
function drawFilm() {
  const s = state;
  $("film").hidden = !!settings.film_hidden;
  if (settings.film_hidden) return;
  setText($("headline"), s.headline);
  setText($("detail"), detail(s));
  redraw($("film-actions"), [s.status, !!s.open, s.failed > 0, !s.folders.length], () => [
    s.status === "paused" ? button(T.resume, () => invoke("set_paused", { paused: false }))
      : s.status === "offline" && s.open ? button(T.tryNow, () => invoke("try_now"))
      : s.status === "key" ? button(T.enterKey, changeKey)
      : s.status === "uploading" ? button(T.pause, () => invoke("set_paused", { paused: true }))
      : s.failed ? button(T.show, () => show("folders"))
      : !s.folders.length && button(T.addFolder, addFolder),
    iconButton("E70D", T.hideFilm, () => saveSetting("film_hidden", true), "subtle", "small"),
  ]);

  // As many on each side as there is room for, so the current photo stays in the middle.
  const strip = $("reel");
  const gap = parseFloat(getComputedStyle(strip).columnGap) || 0;
  const room = (width) => Math.max(1, Math.floor((width + gap) / (76 + gap)));
  const at = (name) => s.film.filter((f) => f.state === name);
  const running = at("uploading");
  let before, after;
  if (running.length) {
    before = after = room((strip.clientWidth - 124 - gap) / 2 - gap);
  } else {
    before = Math.min(at("waiting").length, Math.floor(room(strip.clientWidth) / 2));
    after = room(strip.clientWidth) - before;
  }
  const list = [...(before ? at("waiting").slice(-before) : []), ...running, ...at("safe").slice(0, Math.max(0, after - Math.max(0, running.length - 1)))];
  const ids = new Set(list.map((f) => f.id));
  for (const [id, e] of reel) if (!ids.has(id)) { e.remove(); reel.delete(id); }
  list.forEach((item, i) => {
    let e = reel.get(item.id);
    if (!e) reel.set(item.id, (e = photo(item)));
    else updatePhoto(e, item);
    e.classList.toggle("is-current", item.id === running[0]?.id);
    if (strip.children[i] !== e) strip.insertBefore(e, strip.children[i] ?? null);
  });
}

// ---------------------------------------------------------------- folders
async function loadProblems() {
  problems = await invoke("get_problems");
  render();
}
let knownFailed = 0;

function drawFolders() {
  const s = state;
  redraw($("page"), ["folders", s.folders, problems], () => [
    problems.length && h("div", { class: "section" }, h("h2", { class: "ds-strong" }, T.problems), problems.length > 1 && button(T.retryAll, () => retry(null), "subtle")),
    problems.map((p) =>
      h("div", { class: "ds-setting" }, icon("E783", "large is-error"),
        h("div", { class: "text" }, h("p", { class: "ds-ellipsis", title: p.path }, p.name), h("p", { class: "ds-caption ds-muted" }, T.reason[p.reason] ?? T.reason.server)),
        h("div", { class: "actions" },
          iconButton("E8DA", T.showFile, () => invoke("show_in_folder", { id: p.id })),
          button(T.skip, async () => { await invoke("skip_file", { id: p.id }); loadProblems(); }, "subtle"),
          button(T.retry, () => retry(p.id))))),
    problems.length && s.folders.length && h("div", { class: "section" }, h("h2", { class: "ds-strong" }, T.folders)),
    s.folders.map((f) =>
      h("div", { class: "ds-setting" }, icon("E8B7", "large"),
        h("div", { class: "text" },
          h("p", {}, f.name),
          h("p", { class: "ds-caption ds-muted ds-ellipsis", title: f.path }, f.path),
          h("p", { class: `ds-caption ${f.available ? "ds-muted" : "is-warning"}` },
            !f.available ? T.gone : [f.total ? T.safeOf(f.safe, f.total) : T.empty, f.online_only ? T.onlineOnly(f.online_only) : ""].filter(Boolean).join(", "))),
        h("button", { class: "ds-button", type: "button", "data-focus": `stop-${f.id}`, onclick: () => stopWatching(f) }, T.stop))),
    !s.folders.length && h("div", { class: "ds-empty" }, icon("E8B7", "large"), h("h2", { class: "ds-subtitle" }, T.noFolder), h("p", { class: "ds-muted" }, T.noFolderText), button(T.chooseFolder, addFolder, "accent")),
  ].flat());
}

async function retry(id) {
  await invoke("retry_file", { id });
  loadProblems();
}
async function addFolder() {
  const path = await invoke("pick_folder");
  if (!path) return;
  show("folders");
  try {
    await invoke("add_folder", { path });
  } catch (e) {
    dialog({ title: T.folderError[e] ?? T.folderError.not_a_folder, body: h("p", { class: "ds-muted" }, path), buttons: [{ label: T.close, kind: "accent" }] });
  }
}
async function stopWatching(folder) {
  const stop = await dialog({
    title: T.stopTitle(folder.name),
    body: h("p", {}, T.stopText),
    buttons: [{ label: T.stop, kind: "accent", run: async () => true }, { label: T.cancel }],
  });
  if (stop) invoke("remove_folder", { id: folder.id });
}

// ---------------------------------------------------------------- settings
async function saveSetting(name, on) {
  settings[name] = on;
  render();
  await invoke("set_setting", { name, on }).catch(() => {});
  settings = await invoke("get_settings");
  render();
}
const setting = (code, title, text, control) =>
  h("div", { class: "ds-setting" }, icon(code, "large"), h("div", { class: "text" }, h("p", {}, title), h("p", { class: "ds-caption ds-muted ds-ellipsis" }, text)), control);
const toggle = (name, label, on) =>
  h("label", { class: "ds-switch" }, h("input", { type: "checkbox", role: "switch", "aria-label": label, "data-focus": name, checked: on, onchange: (e) => saveSetting(name === "film" ? "film_hidden" : name, name === "film" ? !e.target.checked : e.target.checked) }));

function drawSettings() {
  redraw($("page"), ["settings", state.server, settings], () => [
    setting("E968", T.server, state.server, button(T.change, changeServer)),
    setting("E8D7", T.key, T.keyWhere, button(T.change, changeKey)),
    setting("E7E8", T.autostart, T.autostartText, toggle("autostart", T.autostart, settings.autostart)),
    setting("E8B2", T.film, T.filmText, toggle("film", T.film, !settings.film_hidden)),
    setting("E77B", T.account, T.accountText, button(T.openBrowser, () => invoke("open_in_browser", { page: "account" }))),
    setting("E946", T.about(settings.version), T.aboutText),
  ]);
}

/** A text field that says what is wrong below it. */
function field(label, props) {
  const input = h("input", { spellcheck: "false", autocomplete: "off", ...props });
  const box = h("span", { class: "ds-field" }, input);
  const hint = h("p", { class: "ds-hint", role: "status" });
  const say = (text, error) => {
    box.classList.toggle("is-error", !!error);
    hint.className = `ds-hint ${error ? "is-error" : "is-success"}`;
    hint.replaceChildren(...(text ? [icon(error ? "E783" : "E73E"), text] : []));
  };
  input.addEventListener("input", () => say(""));
  return { input, say, element: h("div", {}, h("label", { class: "ds-label" }, h("span", {}, label), box), hint) };
}

async function changeKey() {
  const f = field(T.keyLabel, { type: "password" });
  await dialog({
    title: T.newKey,
    body: h("div", { style: "display: grid; gap: 12px" }, h("p", { class: "ds-muted" }, T.allowText), f.element,
      h("p", {}, h("a", { class: "ds-link", href: "#", onclick: (e) => { e.preventDefault(); invoke("open_in_browser", { page: "keys" }); } }, T.createKey), h("span", { class: "ds-muted" }, ` ${T.createKeyText}`))),
    buttons: [
      { label: T.save, kind: "accent", run: async () => {
        const key = f.input.value.trim();
        try {
          await invoke("check_key", { server: state.server, key });
        } catch (e) {
          f.say(T.keyErrors[e] ?? T.keyErrors.unreachable, true);
          return undefined;
        }
        await invoke("set_account", { server: state.server, key, sameServer: true });
        return true;
      } },
      { label: T.cancel },
    ],
  });
}

async function changeServer() {
  const f = field(T.newServer, { value: state.server });
  const found = await dialog({
    title: T.server,
    body: f.element,
    buttons: [
      { label: T.next, kind: "accent", run: async () => {
        try {
          return await invoke("find_server", { address: f.input.value });
        } catch {
          f.say(T.notFound, true);
          return undefined;
        }
      } },
      { label: T.cancel },
    ],
  });
  if (!found || found.server === state.server) return;
  const same = await dialog({
    title: T.sameTitle,
    body: h("div", { style: "display: grid; gap: 8px" }, h("p", {}, T.sameText), found.unencrypted && h("p", { class: "ds-caption is-warning" }, T.unencrypted)),
    buttons: [{ label: T.same, kind: "accent", run: async () => "same" }, { label: T.different, run: async () => "different" }, { label: T.cancel }],
  });
  if (same) invoke("set_account", { server: found.server, key: null, sameServer: same === "same" });
}

// ---------------------------------------------------------------- where Immich's page goes
let lastLayout = "";
function placeGallery() {
  const r = $("slot").getBoundingClientRect();
  const m = $("maximize").getBoundingClientRect();
  const px = (v) => Math.round(v * devicePixelRatio);
  // The line and the round corner of the content area stay visible on the left.
  const layout = {
    left: px(r.left), top: px(r.top), right: px(innerWidth - r.right), bottom: px(innerHeight - r.bottom),
    visible: page === "gallery" && loadedOnce && !gallery.error && !document.querySelector(".dialog-back"),
    maximize: [px(innerWidth - m.right), px(m.top), px(m.width), px(m.height)],
  };
  const text = JSON.stringify(layout);
  if (text !== lastLayout) {
    lastLayout = text;
    invoke("set_layout", { layout });
  }
}

// ---------------------------------------------------------------- events
addEventListener("resize", async () => {
  render();
  const max = await windowCommand("is_maximized");
  const b = $("maximize");
  b.setAttribute("aria-label", max ? T.restore : T.maximize);
  b.firstChild.textContent = max ? "\uE923" : "\uE922";
});
addEventListener("dialog", placeGallery);
addEventListener("keydown", (e) => {
  if (document.querySelector(".dialog-back")) return;
  const key = e.key.toLowerCase();
  if (e.ctrlKey && key === "f") shortcut("search");
  else if (e.ctrlKey && key === ",") shortcut("settings");
  else if (e.altKey && e.key === "ArrowLeft") goBack();
  else if (e.key === "F5") invoke("gallery_reload");
  else if (e.key === "F6") invoke("focus_gallery");
  else if (e.altKey && e.code === "Space") invoke("system_menu", { x: 8, y: Math.round($("titlebar").offsetHeight * devicePixelRatio) });
  else if (e.key === "Escape" && document.activeElement === search) { search.value = ""; search.blur(); }
  else return;
  e.preventDefault();
});
function shortcut(name) {
  if (name === "settings") show("settings");
  else if (name === "search" && !$("search").hidden) { search.focus(); search.select(); }
  else if (name === "shell") nav.querySelector('[aria-current="page"]')?.focus();
}

listen("state", (s) => {
  state = s;
  if (s.failed !== knownFailed) {
    knownFailed = s.failed;
    if (page === "folders") loadProblems();
  }
  render();
});
listen("gallery", (g) => {
  gallery = g;
  if (!g.loading && g.path) loadedOnce = true;
  render();
});
listen("page", show);
listen("shortcut", shortcut);
listen("active", (on) => $("window").classList.toggle("is-inactive", !on));
listen("maximize-hover", (s) => {
  $("maximize").classList.toggle("is-hover", s === "hover");
  $("maximize").classList.toggle("is-pressed", s === "pressed");
});

(async () => {
  let start;
  [state, settings, start] = await Promise.all([invoke("get_state"), invoke("get_settings"), invoke("shell_start")]);
  gallery = start.gallery;
  loadedOnce = !gallery.loading && !!gallery.path;
  if (start.page) page = start.page;
  if (page === "folders") loadProblems();
  render();
  await document.fonts.ready;
  requestAnimationFrame(() => invoke("shell_painted"));
})();
