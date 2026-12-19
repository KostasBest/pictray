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
let search;
function buildTitlebar() {
  search = h("input", { type: "search", "aria-label": t("search"), placeholder: t("search"), spellcheck: "false" });
  $("titlebar").replaceChildren(
    h("button", { id: "back", class: "ds-button subtle icon", type: "button", "aria-label": t("back"), title: t("back"), onclick: goBack }, icon("E72B")),
    h("span", { class: "app", "data-tauri-drag-region": true }, h("img", { src: "design-system/icon.svg", width: 18, height: 18, alt: "", "data-tauri-drag-region": true }), h("span", { "data-tauri-drag-region": true }, "Pictray")),
    h("span", { class: "drag", "data-tauri-drag-region": true }),
    h("form", { id: "search", class: "ds-search", role: "search", onsubmit: (e) => { e.preventDefault(); submitSearch(); } }, icon("E721"), search, h("kbd", {}, t("search_shortcut"))),
    h("span", { class: "drag", "data-tauri-drag-region": true }),
    h("div", { class: "ds-caption-buttons" },
      h("button", { class: "ds-caption-button", type: "button", tabindex: -1, "aria-label": t("minimize"), title: t("minimize"), onclick: () => windowCommand("minimize") }, icon("E921")),
      h("button", { id: "maximize", class: "ds-caption-button", type: "button", tabindex: -1, "aria-label": t("maximize"), onclick: () => windowCommand("toggle_maximize") }, icon("E922")),
      h("button", { class: "ds-caption-button close", type: "button", tabindex: -1, "aria-label": t("close"), title: t("close"), onclick: () => windowCommand("close") }, icon("E8BB"))),
  );
}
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
  h("button", { class: "ds-nav-item", type: "button", "data-name": name, "data-path": path, "aria-label": t(name), title: t(name), onclick }, icon(code), h("span", {}, t(name)));
const nav = $("nav");
function buildNav() {
  nav.setAttribute("aria-label", t("library"));
  nav.replaceChildren(
    h("button", { class: "ds-nav-item", type: "button", "aria-label": t("toggle_nav"), title: t("toggle_nav"), style: "width: var(--nav-compact)", onclick: () => saveSetting("nav_compact", !settings.nav_compact) }, icon("E700")),
    ...PLACES.map((p) => (p ? navItem(p[0], p[1], () => { show("gallery"); invoke("gallery_go", { path: p[2] }); }, p[2]) : h("p", { class: "ds-nav-header" }, t("collection")))),
    h("span", { class: "ds-nav-fill" }),
    h("hr", { class: "ds-divider" }),
    navItem("E8B7", "folders", () => show("folders")),
    navItem("E713", "settings", () => show("settings")),
  );
  nav.querySelector('[data-name="folders"]').append(h("span", { class: "count ds-num", id: "folder-count" }));
}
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
    h("h1", { class: "ds-title" }, t(name)),
    page === "gallery" && iconButton("E72C", `${t("reload")} (F5)`, () => invoke("gallery_reload")),
    page === "gallery" && iconButton("E8A7", t("open_browser"), () => invoke("open_in_browser", { page: "photos" })),
    page === "folders" && button([icon("E710"), t("add_folder")], addFolder, state.folders.length ? "accent" : ""),
  ]);
}

function drawSlot() {
  redraw($("slot"), [gallery.error, loadedOnce], () =>
    gallery.error
      ? h("div", { class: "ds-empty" }, icon("EB5E", "large"), h("h2", { class: "ds-subtitle" }, t("offline")), h("p", { class: "ds-muted" }, t("no_page")),
          button(t("try_now"), () => { invoke("gallery_reload"); invoke("try_now"); }, "accent"))
      : !loadedOnce && h("p", { class: "ds-muted", role: "status" }, t("loading")));
}

function drawBar() {
  const s = state;
  const kind = s.status === "key" ? `key-${s.key_problem}`
    : s.status === "offline" && s.open && settings.film_hidden ? "offline"
    : gallery.plain && page === "gallery" && !noticeGone ? "plain" : "";
  redraw($("bar"), kind, () => {
    if (!kind) return null;
    if (kind === "offline") {
      return h("div", { class: "ds-infobar warning", role: "status" }, icon("E7BA"), h("p", { class: "text" }, h("span", { class: "ds-strong" }, t("offline")), " ", h("span", { id: "bar-detail" })),
        button(t("try_now"), () => invoke("try_now")));
    }
    if (kind === "plain") {
      return h("div", { class: "ds-infobar", role: "status" }, icon("E946"), h("p", { class: "text" }, t("changed")), button(t("dismiss"), () => { noticeGone = true; render(); }, "subtle"));
    }
    return h("div", { class: "ds-infobar error", role: "alert" }, icon("E783"),
      h("p", { class: "text" }, h("span", { class: "ds-strong" }, t(`key_${s.key_problem}`)), " ", t(`key_${s.key_problem}_text`)), button(t("enter_key"), changeKey));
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
    s.status === "paused" ? button(t("resume"), () => invoke("set_paused", { paused: false }))
      : s.status === "offline" && s.open ? button(t("try_now"), () => invoke("try_now"))
      : s.status === "key" ? button(t("enter_key"), changeKey)
      : s.status === "uploading" ? button(t("pause"), () => invoke("set_paused", { paused: true }))
      : s.failed ? button(t("show"), () => show("folders"))
      : !s.folders.length && button(t("add_folder"), addFolder),
    iconButton("E70D", t("hide_film"), () => saveSetting("film_hidden", true), "subtle", "small"),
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
    problems.length && h("div", { class: "section" }, h("h2", { class: "ds-strong" }, t("problems")), problems.length > 1 && button(t("retry_all"), () => retry(null), "subtle")),
    problems.map((p) =>
      h("div", { class: "ds-setting" }, icon("E783", "large is-error"),
        h("div", { class: "text" }, h("p", { class: "ds-ellipsis path", dir: "ltr", title: p.path }, p.name), h("p", { class: "ds-caption ds-muted" }, reason(p.reason))),
        h("div", { class: "actions" },
          iconButton("E8DA", t("show_file"), () => invoke("show_in_folder", { id: p.id })),
          button(t("skip"), async () => { await invoke("skip_file", { id: p.id }); loadProblems(); }, "subtle"),
          button(t("retry"), () => retry(p.id))))),
    problems.length && s.folders.length && h("div", { class: "section" }, h("h2", { class: "ds-strong" }, t("folders"))),
    s.folders.map((f) =>
      h("div", { class: "ds-setting" }, icon("E8B7", "large"),
        h("div", { class: "text" },
          h("p", { class: "path", dir: "ltr" }, f.name),
          h("p", { class: "ds-caption ds-muted ds-ellipsis path", dir: "ltr", title: f.path }, f.path),
          h("p", { class: `ds-caption ${f.available ? "ds-muted" : "is-warning"}` },
            !f.available ? t("folder_gone") : [safeOf(f.safe, f.total), f.online_only ? t("online_only", { n: f.online_only }) : ""].filter(Boolean).join(" · "))),
        h("button", { class: "ds-button", type: "button", "data-focus": `stop-${f.id}`, onclick: () => stopWatching(f) }, t("stop")))),
    !s.folders.length && h("div", { class: "ds-empty" }, icon("E8B7", "large"), h("h2", { class: "ds-subtitle" }, t("no_folder")), h("p", { class: "ds-muted" }, t("no_folder_text")), button(t("choose_folder"), addFolder, "accent")),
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
    dialog({ title: known(`folder_${e}`, "folder_not_a_folder"), body: h("p", { class: "ds-muted path", dir: "ltr" }, path), buttons: [{ label: t("close"), kind: "accent" }] });
  }
}
async function stopWatching(folder) {
  const stop = await dialog({
    title: t("stop_title", { name: isolate(folder.name) }),
    body: h("p", {}, t("stop_text")),
    buttons: [{ label: t("stop"), kind: "accent", run: async () => true }, { label: t("cancel") }],
  });
  if (stop) invoke("remove_folder", { id: folder.id });
}

// ---------------------------------------------------------------- settings
/** Everything else follows with the event "language". */
async function saveLanguage(code) {
  settings.language = code;
  await invoke("set_language", { code });
}
async function saveSetting(name, on) {
  settings[name] = on;
  render();
  await invoke("set_setting", { name, on }).catch(() => {});
  settings = await invoke("get_settings");
  render();
}
const setting = (code, title, text, control) =>
  h("div", { class: "ds-setting" }, icon(code, "large"), h("div", { class: "text" }, h("p", {}, title), h("p", { class: "ds-caption ds-muted" }, text)), control);
const toggle = (name, label, on) =>
  h("label", { class: "ds-switch" }, h("input", { type: "checkbox", role: "switch", "aria-label": label, "data-focus": name, checked: on, onchange: (e) => saveSetting(name === "film" ? "film_hidden" : name, name === "film" ? !e.target.checked : e.target.checked) }));

function drawSettings() {
  redraw($("page"), ["settings", state.server, settings], () => [
    setting("E968", t("server"), h("bdi", { dir: "ltr" }, state.server), button(t("change"), changeServer)),
    setting("E8D7", t("upload_key"), t("upload_key_text"), button(t("change"), changeKey)),
    setting("E774", t("language"), t("language_text"), h("select", { class: "ds-button", "aria-label": t("language"), "data-focus": "language", onchange: (e) => saveLanguage(e.target.value || null) },
      h("option", { value: "", selected: !settings.language }, t("language_auto")),
      settings.languages.map((l) => h("option", { value: l.code, lang: l.locale, selected: settings.language === l.code }, l.name)))),
    setting("E7E8", t("autostart"), t("autostart_text"), toggle("autostart", t("autostart"), settings.autostart)),
    setting("E8B2", t("film"), t("film_text"), toggle("film", t("film"), !settings.film_hidden)),
    setting("E77B", t("account"), t("account_text"), button(t("open_browser"), () => invoke("open_in_browser", { page: "account" }))),
    setting("E946", `Pictray ${settings.version}`, t("about_text")),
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
  const f = field(t("api_key"), { type: "password", dir: "ltr" });
  await dialog({
    title: t("new_key"),
    body: h("div", { style: "display: grid; gap: 12px" }, h("p", { class: "ds-muted" }, t("allow_text")), f.element,
      h("p", {}, h("a", { class: "ds-link", href: "#", onclick: (e) => { e.preventDefault(); invoke("open_in_browser", { page: "keys" }); } }, t("create_key")), h("span", { class: "ds-muted" }, ` ${t("create_key_text")}`))),
    buttons: [
      { label: t("save"), kind: "accent", run: async () => {
        const key = f.input.value.trim();
        try {
          await invoke("check_key", { server: state.server, key });
        } catch (e) {
          f.say(keyError(e), true);
          return undefined;
        }
        await invoke("set_account", { server: state.server, key, sameServer: true });
        return true;
      } },
      { label: t("cancel") },
    ],
  });
}

async function changeServer() {
  const f = field(t("new_server"), { value: state.server, dir: "ltr" });
  const found = await dialog({
    title: t("server"),
    body: f.element,
    buttons: [
      { label: t("next"), kind: "accent", run: async () => {
        try {
          return await invoke("find_server", { address: f.input.value });
        } catch {
          f.say(t("not_found"), true);
          return undefined;
        }
      } },
      { label: t("cancel") },
    ],
  });
  if (!found || found.server === state.server) return;
  const same = await dialog({
    title: t("same_title"),
    body: h("div", { style: "display: grid; gap: 8px" }, h("p", {}, t("same_text")), found.unencrypted && h("p", { class: "ds-caption is-warning" }, t("unencrypted"))),
    buttons: [{ label: t("same"), kind: "accent", run: async () => "same" }, { label: t("different"), run: async () => "different" }, { label: t("cancel") }],
  });
  if (same) invoke("set_account", { server: found.server, key: null, sameServer: same === "same" });
}

// ---------------------------------------------------------------- where Immich's page goes
let lastLayout = "";
function placeGallery() {
  const r = $("slot").getBoundingClientRect();
  const m = $("maximize").getBoundingClientRect();
  const px = (v) => Math.round(v * devicePixelRatio);
  // The line and the round corner of the content area stay visible beside the navigation.
  const layout = {
    left: px(r.left), top: px(r.top), right: px(innerWidth - r.right), bottom: px(innerHeight - r.bottom),
    mirrored: rtl(),
    visible: page === "gallery" && loadedOnce && !gallery.error && !document.querySelector(".dialog-back"),
    maximize: [px(rtl() ? m.left : innerWidth - m.right), px(m.top), px(m.width), px(m.height)],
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
  b.setAttribute("aria-label", max ? t("restore") : t("maximize"));
  b.firstChild.textContent = max ? "\uE923" : "\uE922";
});
addEventListener("dialog", placeGallery);
addEventListener("keydown", (e) => {
  if (document.querySelector(".dialog-back")) return;
  const key = e.key.toLowerCase();
  if (e.ctrlKey && key === "f") shortcut("search");
  else if (e.ctrlKey && key === ",") shortcut("settings");
  else if (e.altKey && (e.key === "ArrowLeft" || (rtl() && e.key === "ArrowRight"))) goBack();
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
listen("language", (words) => {
  speak(words);
  buildTitlebar();
  buildNav();
  for (const e of document.querySelectorAll("[data-key]")) delete e.dataset.key;
  // Also puts the right word on the maximize button
  dispatchEvent(new Event("resize"));
});
listen("page", show);
listen("shortcut", shortcut);
listen("active", (on) => $("window").classList.toggle("is-inactive", !on));
listen("maximize-hover", (s) => {
  $("maximize").classList.toggle("is-hover", s === "hover");
  $("maximize").classList.toggle("is-pressed", s === "pressed");
});

buildTitlebar();
buildNav();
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
