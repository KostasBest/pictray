// The small window at the tray icon. Answers one question: are my photos safe?

const root = document.getElementById("flyout");
const headline = h("h2", { class: "ds-subtitle ds-num", role: "status" });
const line = h("p", { class: "ds-muted" });
const log = h("ol", { class: "ds-log body" });
const actions = h("div", { class: "ds-footer" });
root.append(h("header", {}, headline, line), log, actions);

let key = "";
let running = new Map(); // photos that are developing right now

const entry = (kind, time, title, sub, thumbs, isFile) =>
  h("li", { class: kind }, h("time", {}, time), h("span", { class: "mark" }),
    h("div", {}, h("p", { class: isFile ? "ds-ellipsis path" : "sentence", dir: isFile && "ltr", title }, title), sub && h("p", { class: "ds-caption ds-muted" }, sub), thumbs?.length && h("div", { class: "thumbs" }, thumbs)));

function draw(s) {
  setText(headline, s.headline);
  setText(line, detail(s));
  line.hidden = !line.textContent;

  // The list is only built again if it has changed. Progress alone updates the photos in place.
  const now = s.film.filter((f) => f.state === "uploading").slice(0, 2);
  const offline = s.status === "offline" && s.open > 0;
  const newKey = JSON.stringify([s.status, now.map((f) => f.id), s.writing.map((f) => f.id), s.log, offline, !!s.open, new Date().toDateString()]);
  if (newKey !== key) {
    key = newKey;
    running = new Map(now.map((f) => [f.id, photo(f)]));
    const entries = [
      ...now.map((f) => entry("is-now", t("now"), f.name, null, [running.get(f.id)], true)),
      offline && entry("is-wait", clock(Date.now()), t("connection_lost"), t("goes_on")),
      ...s.writing.slice(0, 1).map((f) => entry("is-wait", t("now"), t("still_writing", { name: isolate(f.name) }), t("starts_when_done"))),
      ...s.log.map((l) => entry("", shortTime(l.at), t("photos_from", { n: l.count, folder: isolate(l.folder) }), null,
        l.files.slice(0, 4).map((id) => photo({ id, name: "", state: "safe", progress: 1 })))),
    ].filter(Boolean).slice(0, 4);
    log.replaceChildren(...entries);
    log.hidden = !entries.length;
    actions.replaceChildren(
      ...[
        s.status === "paused" ? button(t("resume"), () => invoke("set_paused", { paused: false }))
          : offline ? button(t("try_now"), () => invoke("try_now"))
          : s.status === "key" ? button(t("enter_key"), () => invoke("open_main", { page: "settings" }))
          : s.status === "uploading" && button(t("pause"), () => invoke("set_paused", { paused: true })),
        iconButton("E713", t("settings"), () => invoke("open_main", { page: "settings" })),
        button(t("open"), () => invoke("open_main", { page: null }), "last"),
      ].filter(Boolean),
    );
  } else {
    for (const f of now) updatePhoto(running.get(f.id), f);
  }
  ready();
}

/** The window is exactly as large as its content. */
let size = "";
function ready(force) {
  const r = root.getBoundingClientRect();
  const now = [Math.ceil(r.width * devicePixelRatio), Math.ceil(r.height * devicePixelRatio)];
  if (!force && String(now) === size) return;
  size = String(now);
  invoke("flyout_ready", { width: now[0], height: now[1] });
}

listen("state", draw);
listen("open", async () => {
  draw(await invoke("get_state"));
  ready(true);
});
addEventListener("resize", () => ready());
addEventListener("keydown", (e) => e.key === "Escape" && invoke("close_flyout"));

(async () => {
  draw(await invoke("get_state"));
  await document.fonts.ready;
  ready(true);
})();
