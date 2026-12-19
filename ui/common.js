// Shared by all our pages: look, talking to the app, small helpers. The language is in strings.js.

const boot = window.__PICTRAY__ ?? { theme: { os: "11", theme: "light" } };

// ---------------------------------------------------------------- look
function applyTheme(t) {
  const root = document.documentElement;
  root.dataset.os = t.os;
  root.dataset.theme = t.theme;
  root.dataset.material = t.material ? "on" : "off";
  // In a contrast theme the colors come from Windows alone.
  const own = t.accent && !matchMedia("(forced-colors: active)").matches;
  for (const [name, value] of [["--accent", t.accent], ["--info", t.accent], ["--on-accent", t.on_accent]]) {
    if (own) root.style.setProperty(name, value);
    else root.style.removeProperty(name);
  }
}
let theme = boot.theme;
applyTheme(theme);
matchMedia("(forced-colors: active)").addEventListener("change", () => applyTheme(theme));

// ---------------------------------------------------------------- the app
const internals = window.__TAURI_INTERNALS__;
const invoke = (command, args) => internals.invoke(command, args);
const listen = (event, handler) =>
  invoke("plugin:event|listen", {
    event,
    target: { kind: "Any" },
    handler: internals.transformCallback((e) => handler(e.payload)),
  });
const windowCommand = (name) => invoke(`plugin:window|${name}`, { label: internals.metadata.currentWindow.label });

listen("theme", (t) => {
  theme = t;
  applyTheme(t);
  dispatchEvent(new Event("resize"));
});

// ---------------------------------------------------------------- building pages
/** h("button", { class: "ds-button", onclick }, "Text", child, ...) */
function h(tag, props = {}, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(props ?? {})) {
    if (v == null || v === false) continue;
    if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
    else if (k === "value" || k === "checked" || k === "disabled") e[k] = v;
    else if (k === "style") e.style.cssText = v;
    else e.setAttribute(k, v === true ? "" : v);
  }
  e.append(...children.flat().filter((c) => c != null && c !== false));
  return e;
}
/** Arrows that point in reading direction */
const DIRECTED = new Set(["E72B", "E72D", "E8A7"]);
const icon = (code, kind = "") =>
  h("i", { class: `ds-icon ${kind} ${DIRECTED.has(code) ? "flip" : ""}`, "aria-hidden": "true" }, String.fromCodePoint(parseInt(code, 16)));
const button = (label, onclick, kind = "") => h("button", { class: `ds-button ${kind}`, type: "button", onclick }, label);
const iconButton = (code, label, onclick, kind = "subtle", size = "") =>
  h("button", { class: `ds-button icon ${kind}`, type: "button", "aria-label": label, title: label, onclick }, icon(code, size));

/** Sets text only if it is different, so screen readers do not repeat it. */
function setText(e, text) {
  if (e.textContent !== text) e.textContent = text;
}

/** A photo that develops as far as its upload has come. */
function photo(item) {
  const e = h("span", { class: "ds-photo", role: "img" });
  const img = h("img", { src: `http://thumb.localhost/${item.id}`, alt: "", draggable: "false" });
  img.addEventListener("error", () => img.replaceWith(h("span", { class: "no-picture" }, icon(item.video ? "E714" : "E91B"))));
  e.append(img);
  updatePhoto(e, item);
  return e;
}
const BADGES = { writing: "E916", failed: "E783" };
function updatePhoto(e, item) {
  for (const s of ["waiting", "writing", "failed"]) e.classList.toggle(`is-${s}`, item.state === s);
  if (item.state === "uploading") e.style.setProperty("--develop", item.progress.toFixed(3));
  else e.style.removeProperty("--develop");
  const label = t("photo_label", { name: isolate(item.name), state: photoState(item) });
  if (e.title !== label) {
    e.title = label;
    e.setAttribute("aria-label", label);
  }
  const code = BADGES[item.state] ?? (item.video ? "E714" : null);
  if (e.dataset.badge !== String(code)) {
    e.dataset.badge = String(code);
    e.querySelector(".badge")?.remove();
    if (code) e.append(h("span", { class: "badge" }, icon(code)));
  }
}

/** A modal question. Resolves with what the chosen button returns; Esc and "Cancel" give null. */
function dialog({ title, body, buttons }) {
  return new Promise((resolve) => {
    const before = document.activeElement;
    const close = (value) => {
      back.remove();
      dispatchEvent(new Event("dialog"));
      before?.focus?.();
      resolve(value);
    };
    const box = h("div", { class: "ds-dialog", role: "dialog", "aria-modal": "true", "aria-label": title },
      h("div", { class: "body" }, h("h2", { class: "ds-subtitle" }, title), body),
      h("div", { class: "ds-footer" },
        buttons.map((b) => {
          const e = button(b.label, async () => {
            e.disabled = true;
            const value = b.run ? await b.run() : null;
            e.disabled = false;
            // undefined: not finished, stay open
            if (value !== undefined) close(value);
          }, b.kind);
          return e;
        })));
    const back = h("div", {
      class: "dialog-back",
      onkeydown: (e) => {
        if (e.key === "Escape") close(null);
        if (e.key === "Enter" && e.target.matches("input")) box.querySelector(".ds-button.accent")?.click();
        if (e.key === "Tab") {
          const all = [...box.querySelectorAll("button:not(:disabled), input, a[href]")];
          const edge = e.shiftKey ? all[0] : all.at(-1);
          if (document.activeElement === edge) {
            e.preventDefault();
            (e.shiftKey ? all.at(-1) : all[0]).focus();
          }
        }
      },
    }, box);
    document.body.append(back);
    dispatchEvent(new Event("dialog"));
    (box.querySelector("input") ?? box.querySelector(".ds-button.accent") ?? box.querySelector("button")).focus();
  });
}

// No browser menu on our own pages, except for text fields.
addEventListener("contextmenu", (e) => {
  if (!e.target.closest?.("input")) e.preventDefault();
});
// Our pages are not documents: no accidental reload or zoom.
addEventListener("keydown", (e) => {
  if (e.key === "F5" || (e.ctrlKey && ["r", "p", "+", "-", "0"].includes(e.key.toLowerCase()))) e.preventDefault();
});
addEventListener("wheel", (e) => e.ctrlKey && e.preventDefault(), { passive: false });
addEventListener("dragstart", (e) => e.preventDefault());
