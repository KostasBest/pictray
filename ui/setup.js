// First steps: where is the server, may we upload, which folders. One question per page, and one photo
// per step that develops when the step is done.

const $ = (id) => document.getElementById(id);
const data = { server: null, version: "", key: "", keyOk: false, folders: [] };
let step = 0;

$("titlebar").append(
  h("span", { class: "app", "data-tauri-drag-region": true }, h("img", { src: "design-system/icon.svg", width: 18, height: 18, alt: "" }), h("span", {}, T.setup)),
  h("span", { class: "drag", "data-tauri-drag-region": true }),
  h("div", { class: "ds-caption-buttons" },
    h("button", { class: "ds-caption-button", type: "button", tabindex: -1, "aria-label": T.minimize, title: T.minimize, onclick: () => windowCommand("minimize") }, icon("E921")),
    h("button", { class: "ds-caption-button close", type: "button", tabindex: -1, "aria-label": T.close, title: T.close, onclick: () => windowCommand("close") }, icon("E8BB"))),
);
const back = button(T.back, () => go(step - 1));
const next = button(T.next, forward, "accent last");
$("footer").append(back, next);
const pictures = T.steps.map((name, i) => {
  const label = h("p", {}, name);
  const picture = h("span", { class: "ds-photo" }, h("img", { src: `design-system/step-${i + 1}.jpg`, alt: "", draggable: "false" }));
  $("steps").append(h("li", {}, picture, label));
  return { picture, label };
});

function hint(element, kind, text) {
  const code = { success: "E73E", error: "E783", warning: "E7BA" }[kind];
  element.className = `ds-hint ${kind ? `is-${kind}` : "ds-muted"}`;
  element.replaceChildren(...(text ? [code && icon(code), h("span", {}, text)].filter(Boolean) : []));
}

/** Checks while typing, but only once the user takes a breath. Late answers are ignored. */
function checked(input, check) {
  let timer, run = 0;
  const start = (delay) => {
    clearTimeout(timer);
    const mine = ++run;
    timer = setTimeout(() => check(input.value.trim(), () => mine === run), delay);
  };
  input.addEventListener("input", () => start(500));
  return start;
}

const pages = [
  () => {
    const input = h("input", { id: "server", value: data.typed ?? "", spellcheck: "false", autocomplete: "off", placeholder: "photos.home.lan:2283" });
    const box = h("span", { class: "ds-field large" }, input);
    const result = h("p", { class: "ds-hint", role: "status" });
    const warning = h("p", { class: "ds-hint" });
    const check = checked(input, async (text, current) => {
      data.server = null;
      data.typed = text;
      update();
      hint(warning);
      box.classList.remove("is-error");
      if (!text) return hint(result);
      hint(result, "", T.searching);
      try {
        const f = await invoke("find_server", { address: text });
        if (!current()) return;
        Object.assign(data, f);
        hint(result, "success", T.found(f.version));
        if (f.unencrypted) hint(warning, "warning", T.unencrypted);
      } catch {
        if (!current()) return;
        box.classList.add("is-error");
        hint(result, "error", T.notFound);
      }
      update();
    });
    if (data.typed) check(0);
    return [h("h1", { class: "ds-title" }, T.whereServer), h("p", { class: "ds-muted lead" }, T.whereServerText),
      h("label", { class: "ds-label" }, h("span", {}, T.address), box), result, warning];
  },
  () => {
    const input = h("input", { id: "key", type: "password", value: data.key, spellcheck: "false", autocomplete: "off" });
    const box = h("span", { class: "ds-field large" }, input);
    const result = h("p", { class: "ds-hint", role: "status" });
    const check = checked(input, async (key, current) => {
      data.key = key;
      data.keyOk = false;
      update();
      box.classList.remove("is-error");
      if (!key) return hint(result);
      try {
        const scope = await invoke("check_key", { server: data.server, key });
        if (!current()) return;
        data.keyOk = true;
        hint(result, scope === "more" ? "warning" : "success", scope === "more" ? T.keyMore : T.keyOk);
      } catch (e) {
        if (!current()) return;
        box.classList.add("is-error");
        hint(result, "error", T.keyErrors[e] ?? T.keyErrors.unreachable);
      }
      update();
    });
    if (data.key) check(0);
    const link = h("a", { class: "ds-link", href: "#", onclick: (e) => { e.preventDefault(); invoke("open_in_browser", { server: data.server, page: "keys" }); } }, T.createKey);
    return [h("h1", { class: "ds-title" }, T.allow), h("p", { class: "ds-muted lead" }, T.allowText),
      h("label", { class: "ds-label" }, h("span", {}, T.keyLabel), box), result, h("p", {}, link, h("span", { class: "ds-muted" }, ` ${T.createKeyText}`))];
  },
  () => {
    const list = h("div", { class: "choices" });
    const problem = h("p", { class: "ds-hint", role: "status" });
    const draw = () => list.replaceChildren(...data.folders.map((f) =>
      h("label", { class: "ds-check" }, h("input", { type: "checkbox", checked: f.selected, onchange: (e) => { f.selected = e.target.checked; update(); } }),
        h("span", {}, f.path.split("\\").filter(Boolean).at(-1)), h("span", { class: "ds-caption ds-muted ds-ellipsis" }, f.path))));
    draw();
    const add = button([icon("E710"), T.addFolder], async () => {
      hint(problem);
      const path = await invoke("pick_folder");
      if (!path) return;
      const there = data.folders.find((f) => f.path.toLowerCase() === path.toLowerCase());
      if (there) there.selected = true;
      else data.folders.push({ path, selected: true });
      draw();
      update();
    });
    return [h("h1", { class: "ds-title" }, T.whichFolders), h("p", { class: "ds-muted lead" }, T.whichFoldersText), list, h("div", {}, add), problem];
  },
];

const allowed = () => [!!data.server, data.keyOk, data.folders.some((f) => f.selected)][step];

function update() {
  next.disabled = !allowed();
  pictures.forEach(({ picture, label }, i) => {
    // Full color is a promise: only for finished steps.
    picture.style.setProperty("--develop", i < step ? 1 : i === step ? (allowed() ? 0.5 : 0.15) : 0);
    label.className = i === step ? "ds-strong" : "ds-muted";
    if (i === step) label.setAttribute("aria-current", "step");
    else label.removeAttribute("aria-current");
  });
}

function go(to) {
  step = to;
  $("main").replaceChildren(...pages[step]());
  back.style.visibility = step ? "" : "hidden";
  next.textContent = step === pages.length - 1 ? T.done : T.next;
  update();
  $("main").querySelector("input")?.focus();
}

async function forward() {
  if (!allowed()) return;
  if (step < pages.length - 1) return go(step + 1);
  next.disabled = true;
  await invoke("set_account", { server: data.server, key: data.key, sameServer: false });
  data.key = "";
  for (const f of data.folders.filter((f) => f.selected)) {
    // A folder inside another chosen one is already covered.
    await invoke("add_folder", { path: f.path }).catch(() => {});
  }
  await invoke("finish_setup");
}

addEventListener("keydown", (e) => {
  if (e.key === "Enter" && e.target.matches("input:not([type=checkbox])")) forward();
});

(async () => {
  data.folders = await invoke("suggest_folders");
  go(0);
  await document.fonts.ready;
  requestAnimationFrame(async () => {
    await windowCommand("show");
    await windowCommand("set_focus");
    $("main").querySelector("input")?.focus();
  });
})();
