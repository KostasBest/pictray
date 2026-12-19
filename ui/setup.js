// First steps: where is the server, may we upload, which folders. One question per page, and one photo
// per step that develops when the step is done.

const $ = (id) => document.getElementById(id);
const data = { server: null, version: "", key: "", keyOk: false, folders: [] };
let step = 0;

$("titlebar").append(
  h("span", { class: "app", "data-tauri-drag-region": true }, h("img", { src: "design-system/icon.svg", width: 18, height: 18, alt: "" }), h("span", {}, t("setup"))),
  h("span", { class: "drag", "data-tauri-drag-region": true }),
  h("div", { class: "ds-caption-buttons" },
    h("button", { class: "ds-caption-button", type: "button", tabindex: -1, "aria-label": t("minimize"), title: t("minimize"), onclick: () => windowCommand("minimize") }, icon("E921")),
    h("button", { class: "ds-caption-button close", type: "button", tabindex: -1, "aria-label": t("close"), title: t("close"), onclick: () => windowCommand("close") }, icon("E8BB"))),
);
const back = button(t("back"), () => go(step - 1));
const next = button(t("next"), forward, "accent last");
$("footer").append(back, next);
const pictures = [t("step_server"), t("step_key"), t("step_folders")].map((name, i) => {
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
    const input = h("input", { id: "server", dir: "ltr", value: data.typed ?? "", spellcheck: "false", autocomplete: "off", placeholder: "photos.home.lan:2283" });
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
      hint(result, "", t("searching"));
      try {
        const f = await invoke("find_server", { address: text });
        if (!current()) return;
        Object.assign(data, f);
        hint(result, "success", t("found", { version: f.version }));
        if (f.unencrypted) hint(warning, "warning", t("unencrypted"));
      } catch {
        if (!current()) return;
        box.classList.add("is-error");
        hint(result, "error", t("not_found"));
      }
      update();
    });
    if (data.typed) check(0);
    return [h("h1", { class: "ds-title" }, t("where_server")), h("p", { class: "ds-muted lead" }, t("where_server_text")),
      h("label", { class: "ds-label" }, h("span", {}, t("address")), box), result, warning];
  },
  () => {
    const input = h("input", { id: "key", type: "password", dir: "ltr", value: data.key, spellcheck: "false", autocomplete: "off" });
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
        hint(result, scope === "more" ? "warning" : "success", scope === "more" ? t("key_more") : t("key_ok"));
      } catch (e) {
        if (!current()) return;
        box.classList.add("is-error");
        hint(result, "error", keyError(e));
      }
      update();
    });
    if (data.key) check(0);
    const link = h("a", { class: "ds-link", href: "#", onclick: (e) => { e.preventDefault(); invoke("open_in_browser", { server: data.server, page: "keys" }); } }, t("create_key"));
    return [h("h1", { class: "ds-title" }, t("allow")), h("p", { class: "ds-muted lead" }, t("allow_text")),
      h("label", { class: "ds-label" }, h("span", {}, t("api_key")), box), result, h("p", {}, link, h("span", { class: "ds-muted" }, ` ${t("create_key_text")}`))];
  },
  () => {
    const list = h("div", { class: "choices" });
    const problem = h("p", { class: "ds-hint", role: "status" });
    const draw = () => list.replaceChildren(...data.folders.map((f) =>
      h("label", { class: "ds-check" }, h("input", { type: "checkbox", checked: f.selected, onchange: (e) => { f.selected = e.target.checked; update(); } }),
        h("bdi", {}, f.path.split("\\").filter(Boolean).at(-1)), h("span", { class: "ds-caption ds-muted ds-ellipsis", dir: "ltr" }, f.path))));
    draw();
    const add = button([icon("E710"), t("add_folder")], async () => {
      hint(problem);
      const path = await invoke("pick_folder");
      if (!path) return;
      const there = data.folders.find((f) => f.path.toLowerCase() === path.toLowerCase());
      if (there) there.selected = true;
      else data.folders.push({ path, selected: true });
      draw();
      update();
    });
    return [h("h1", { class: "ds-title" }, t("which_folders")), h("p", { class: "ds-muted lead" }, t("which_folders_text")), list, h("div", {}, add), problem];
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
  next.textContent = step === pages.length - 1 ? t("done") : t("next");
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
