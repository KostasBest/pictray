// Pictray - automated smoke test of the real app.
//
//   cargo build
//   node tools/smoke-test.mjs --env <file> [--exe <path>]
//   node tools/smoke-test.mjs --start-only [--exe <path>] [--arch x64|arm64]
//
// --env         file with TEST_EMAIL and TEST_PASSWORD of an admin account on the local test server
// --exe         another exe, for example the release build
// --start-only  without a server: does the app start, show its window, reach the network and quit? For CI
// --arch        with --start-only: the exe must be built for this processor
//
// Starts the app with its own data folder and a DevTools port, goes through the setup like a user, checks
// the most important features and cleans up: temporary user, stored key, files. Only talks to
// http://localhost:2283, on purpose not configurable. Needs Node 22+. Quit Pictray first, the app only
// allows a single instance. With PICTRAY_LANG=<code> everything runs in that language, without it the test also
// changes the language in the settings.

import { spawn, spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

const PORT = 9333;
const SERVER = "http://localhost:2283";
const arg = (name) => (process.argv.includes(name) ? process.argv[process.argv.indexOf(name) + 1] : null);
const exe = path.resolve(arg("--exe") ?? "target/debug/pictray.exe");
const root = fs.mkdtempSync(path.join(os.tmpdir(), "pictray-smoke-"));
const data = path.join(root, "data");
const photos = path.join(root, "Camera import");
fs.mkdirSync(photos);

const results = [];
const check = (name, ok, detail = "") => {
  results.push(!!ok);
  console.log(`${ok ? "  OK  " : " FAIL "}  ${name}${detail ? `  -  ${detail}` : ""}`);
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const until = async (test, timeout = 15000) => {
  const start = Date.now();
  while (Date.now() - start < timeout) {
    if (await test()) return true;
    await sleep(100);
  }
  return false;
};

// ------------------------------------------------------------------ server
async function api(method, route, json, headers = {}) {
  const res = await fetch(`${SERVER}/api${route}`, {
    method,
    headers: { ...(json ? { "content-type": "application/json" } : {}), ...headers },
    body: json && JSON.stringify(json),
  });
  const text = await res.text();
  if (!res.ok) throw new Error(`${method} ${route}: HTTP ${res.status} ${text.slice(0, 150)}`);
  return text ? JSON.parse(text) : null;
}
const login = async (email, password) => ({ authorization: `Bearer ${(await api("POST", "/auth/login", { email, password })).accessToken}` });
const START_ONLY = process.argv.includes("--start-only");
const env = START_ONLY ? {} : Object.fromEntries(
  fs.readFileSync(arg("--env") ?? "", "utf8").split(/\r?\n/).filter((l) => l.includes("=")).map((l) => [l.slice(0, l.indexOf("=")), l.slice(l.indexOf("=") + 1)]),
);

// ------------------------------------------------------------------ DevTools connection
const errors = [];
class Page {
  static async find(match, timeout = 20000) {
    const start = Date.now();
    while (Date.now() - start < timeout) {
      try {
        const list = await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json();
        const p = list.find((t) => t.url.includes(match));
        if (p) return await Page.connect(p.webSocketDebuggerUrl, match);
      } catch {}
      await sleep(150);
    }
    throw new Error(`page "${match}" not found`);
  }
  static async connect(url, name) {
    const page = new Page();
    page.ws = new WebSocket(url);
    page.id = 0;
    page.pending = new Map();
    page.ws.addEventListener("message", (m) => {
      const d = JSON.parse(m.data);
      if (d.id) {
        page.pending.get(d.id)?.(d);
        page.pending.delete(d.id);
      } else if (d.method === "Runtime.exceptionThrown" && name.endsWith(".html")) {
        const e = d.params.exceptionDetails;
        errors.push(`${name}: ${(e.exception?.description ?? e.text).split("\n")[0]}`);
      }
    });
    await new Promise((r) => page.ws.addEventListener("open", r, { once: true }));
    await page.send("Runtime.enable");
    return page;
  }
  send(method, params = {}) {
    return new Promise((r) => {
      this.pending.set(++this.id, r);
      this.ws.send(JSON.stringify({ id: this.id, method, params }));
    });
  }
  async eval(expression, timeout = 15000) {
    const r = await Promise.race([
      this.send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true }),
      sleep(timeout).then(() => null),
    ]);
    if (!r) throw new Error(`timeout: ${expression.slice(0, 80)}`);
    if (r.result?.exceptionDetails) throw new Error(r.result.exceptionDetails.exception?.description ?? "error in page");
    return r.result?.result?.value;
  }
  until(expression, timeout) {
    return until(() => this.eval(expression).catch(() => false), timeout);
  }
  async key(key, code, modifiers = 0, vk = key.toUpperCase().charCodeAt(0)) {
    for (const type of ["rawKeyDown", "keyUp"]) await this.send("Input.dispatchKeyEvent", { type, key, code, modifiers, windowsVirtualKeyCode: vk });
  }
  type(selector, text) {
    return this.eval(`(() => { const i = document.querySelector(${JSON.stringify(selector)}); i.value = ${JSON.stringify(text)}; i.dispatchEvent(new Event("input", { bubbles: true })); })()`);
  }
  close() { this.ws.close(); }
}
const CTRL = 2;

// ------------------------------------------------------------------ app
const appEnv = { ...process.env, PICTRAY_DATA_DIR: data, PICTRAY_DEBUG_PORT: String(PORT) };
const portInUse = () => fetch(`http://127.0.0.1:${PORT}/json/version`).then(() => true, () => false);
let child;
const start = (...args) => { child = spawn(exe, args, { env: appEnv, stdio: "ignore" }); };
/** Starting it again only passes a wish on to the running instance. */
const tell = (...args) => spawnSync(exe, args, { env: appEnv });
const processes = () => {
  const script = `$all = Get-CimInstance Win32_Process; $ids = @(${child.pid}); do { $n = $ids.Count; $ids += @($all | Where-Object { $ids -contains $_.ParentProcessId -and $ids -notcontains $_.ProcessId } | ForEach-Object ProcessId) } while ($ids.Count -gt $n); $sum = 0; foreach ($i in $ids) { $sum += (Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$i").WorkingSetPrivate }; "$($ids.Count) $([Math]::Round($sum / 1MB))"`;
  const [count, mb] = spawnSync("powershell", ["-NoProfile", "-Command", script], { encoding: "utf8" }).stdout.trim().split(" ").map(Number);
  return { count, mb };
};
/** Removes the key that this run has stored in the Windows Credential Manager. */
const removeKey = () =>
  spawnSync("powershell", ["-NoProfile", "-Command", `Add-Type 'using System.Runtime.InteropServices; public class C { [DllImport("advapi32.dll", CharSet = CharSet.Unicode)] public static extern bool CredDeleteW(string t, int y, int f); }'; [C]::CredDeleteW($env:TARGET, 1, 0)`],
    { env: { ...process.env, TARGET: `Pictray upload key (${data})` }, encoding: "utf8" }).stdout.trim() === "True";

if (!fs.existsSync(exe)) {
  console.error(`exe not found: ${exe} (run "cargo build" first)`);
  process.exit(2);
}
if (await portInUse()) {
  console.error(`port ${PORT} is in use. Quit the other instance first.`);
  process.exit(2);
}

/** The processor an exe is built for, from its PE header. */
const architecture = (file) => {
  const b = fs.readFileSync(file);
  return { 0x8664: "x64", 0xaa64: "arm64", 0x14c: "x86" }[b.readUInt16LE(b.readUInt32LE(0x3c) + 4)] ?? "unknown";
};

let admin, user;
test: try {
  if (START_ONLY) {
    const built = architecture(exe);
    check("Built for the right processor", built === (arg("--arch") ?? built), `${built}, this PC: ${os.machine()}`);
    start();
    const setup = await Page.find("setup.html", 60000);
    check("Setup appears", await setup.until("document.querySelector('#server')?.offsetHeight > 0", 30000), await setup.eval("document.querySelector('h1, h2')?.innerText"));
    await setup.type("#server", "localhost:1");
    check("Wrong address is explained", await setup.until("document.querySelector('.ds-hint.is-error') && document.querySelector('#footer .accent').disabled", 30000));
    setup.close();
    tell("--quit");
    check("Quit", await until(() => child.exitCode !== null, 15000), `exit code ${child.exitCode}`);
    check("No errors in our pages", !errors.length, [...new Set(errors)].join(" | "));
    break test;
  }

  admin = await login(env.TEST_EMAIL, env.TEST_PASSWORD);
  const account = { email: `pictray-${randomBytes(4).toString("hex")}@example.org`, password: randomBytes(16).toString("hex") };
  user = await api("POST", "/admin/users", { ...account, name: "Pictray test" }, admin);
  const auth = await login(account.email, account.password);
  const newKey = () => api("POST", "/api-keys", { name: "upload", permissions: ["asset.upload"] }, auth);
  let key = await newKey();

  // ---------------------------------------------------------------- setup
  start();
  const setup = await Page.find("setup.html");
  await setup.until("document.querySelector('#server')");
  await setup.type("#server", "localhost:1");
  check("Setup: wrong address is explained", await setup.until("document.querySelector('.ds-hint.is-error') && document.querySelector('#footer .accent').disabled"));
  await setup.type("#server", "localhost:2283");
  check("Setup: finds the server", await setup.until("document.querySelector('.ds-hint.is-success')"), await setup.eval("document.querySelector('.ds-hint.is-success')?.innerText.trim()"));
  await setup.eval("document.querySelector('#footer .accent').click()");
  await setup.type("#key", "wrong");
  check("Setup: wrong key is explained", await setup.until("document.querySelector('.ds-hint.is-error') && document.querySelector('#footer .accent').disabled"));
  await setup.type("#key", key.secret);
  check("Setup: upload-only key is accepted", await setup.until("document.querySelector('.ds-hint.is-success')"));
  await setup.eval("document.querySelector('#footer .accent').click()");
  await setup.until("document.querySelector('.ds-check')");
  // Never watch the real folders of this PC. The folder dialog belongs to Windows and cannot be used from here.
  await setup.eval(`data.folders = [{ path: ${JSON.stringify(photos)}, selected: true }]; setTimeout(forward); 1`);

  // ---------------------------------------------------------------- main window
  const shell = await Page.find("shell.html");
  await shell.until("typeof state !== 'undefined' && state");
  const gallery = await Page.find("localhost:2283");
  check("Sign-in page of the server is shown", await shell.until("gallery.path === '/auth/login' && loadedOnce"));
  check("Library is locked before signing in", await shell.eval("document.querySelector('[data-name=albums]').disabled"));
  await gallery.eval(`fetch("/api/auth/login", { method: "POST", headers: { "content-type": "application/json" }, body: ${JSON.stringify(JSON.stringify(account))} }).then(() => { setTimeout(() => (location.href = "/photos"), 50); })`);
  check("Immich's bars are hidden and the page fits", await gallery.until("location.pathname === '/photos' && window.__pictray?.state === 'fits'"));

  const refused = await gallery.eval("window.__TAURI_INTERNALS__.invoke('get_state').then(() => 'allowed', (e) => String(e))");
  check("Immich's page has no access to the app", refused.includes("not allowed"));

  // ---------------------------------------------------------------- upload
  const sample = fs.readFileSync("design-system/assets/sample/04.jpg");
  const own = Buffer.concat([sample.subarray(0, 2), Buffer.from([0xff, 0xfe, 0, 18]), randomBytes(16), sample.subarray(2)]);
  fs.writeFileSync(path.join(photos, "Grüße.jpg"), own);
  const t = Date.now();
  check("New photo is uploaded", await shell.until("state.status === 'idle' && state.last_safe && state.film[0]?.name === 'Grüße.jpg' && state.film[0].state === 'safe'", 20000), `${((Date.now() - t) / 1000).toFixed(1)} s`);
  check("Film strip shows its picture", await shell.until("document.querySelector('#reel img')?.naturalWidth > 0"));
  const id = await shell.eval("state.film[0].id");
  const leak = await gallery.eval(`fetch("http://thumb.localhost/${id}", { mode: "no-cors" }).then((r) => r.type, () => "blocked").then(async (r) => r === "blocked" ? r : new Promise((ok) => { const i = new Image(); i.onload = () => ok("visible"); i.onerror = () => ok("blocked"); i.src = "http://thumb.localhost/${id}"; }))`);
  check("Immich's page cannot see local pictures", leak === "blocked", leak);

  // ---------------------------------------------------------------- navigation
  const places = { explore: "/explore", map: "/map", people: "/people", favorites: "/favorites", albums: "/albums", shared: "/sharing", archive: "/archive", trash: "/trash", photos: "/photos" };
  const wrong = [];
  for (const [name, target] of Object.entries(places)) {
    await shell.eval(`document.querySelector('[data-name=${name}]').click()`);
    const there = await shell.until(`gallery.path === '${target}' && document.querySelector('[data-name=${name}]').getAttribute('aria-current') === 'page'`, 8000);
    await sleep(700);
    if (!there || (await gallery.eval("window.__pictray.state")) !== "fits") wrong.push(name);
  }
  check("All places of the library open and fit", !wrong.length, wrong.join(", ") || `${Object.keys(places).length} places`);
  await shell.eval("goBack()");
  check("Back", await shell.until("gallery.path === '/trash'"));
  await shell.eval("search.value = 'Grüße'; submitSearch()");
  check("Search", await gallery.until("location.pathname === '/search' && document.querySelectorAll('[data-asset]').length === 1"));

  await shell.key("f", "KeyF", CTRL);
  check("Ctrl+F goes to the search field", await shell.until("document.activeElement === search", 2000));
  await shell.key(",", "Comma", CTRL, 188);
  check("Ctrl+, opens the settings", await shell.until("page === 'settings' && !document.querySelector('#page').hidden", 2000));
  await shell.eval("document.querySelector('[data-name=settings]').focus()");
  await shell.key("ArrowUp", "ArrowUp", 0, 38);
  check("Arrow keys move through the navigation", await shell.eval("document.activeElement.dataset.name === 'folders'"));

  if (!process.env.PICTRAY_LANG) {
    // Arabic turns everything around, so it finds the most mistakes. Afterwards the app has the language it started with.
    const before = await shell.eval("[document.documentElement.lang, headline.textContent].join()");
    const choose = (code) => shell.eval(`(() => { const s = document.querySelector("[data-focus=language]"); s.value = ${JSON.stringify(code)}; s.dispatchEvent(new Event("change")); })()`);
    await choose("de");
    const german = await shell.until("document.documentElement.lang === 'de' && headline.textContent === 'Alle Fotos gesichert' && search.placeholder === 'Fotos durchsuchen'", 3000);
    await choose("ar");
    const arabic = await shell.until("document.documentElement.dir === 'rtl' && document.querySelector('#nav').getBoundingClientRect().left > innerWidth / 2 && document.querySelector('#maximize').getBoundingClientRect().right < innerWidth / 2", 3000);
    check("Another language takes effect at once", german && arabic);
    await shell.eval("show('gallery')");
    check("Immich's page fits from right to left", await shell.until("!gallery.plain") && (await gallery.until("window.__pictray.state === 'fits'")));
    await shell.eval("show('settings')");
    await choose("");
    check("Back to the language of Windows", await shell.until(`[document.documentElement.lang, headline.textContent].join() === ${JSON.stringify(before)}`, 3000), before);
  }

  await shell.eval("show('folders')");
  await shell.eval("document.querySelector('#page .ds-setting .ds-button').click()");
  const asked = await shell.until("document.querySelector('[role=dialog]')", 2000);
  await shell.key("Escape", "Escape", 0, 27);
  check("Stop watching asks first, Esc cancels", asked && (await shell.until("!document.querySelector('[role=dialog]')", 2000)) && (await shell.eval("state.folders.length")) === 1);

  // ---------------------------------------------------------------- pause, key, changed Immich
  await shell.eval("invoke('set_paused', { paused: true })");
  fs.writeFileSync(path.join(photos, "second.jpg"), Buffer.concat([sample.subarray(0, 2), Buffer.from([0xff, 0xfe, 0, 18]), randomBytes(16), sample.subarray(2)]));
  const waits = await shell.until("state.status === 'paused' && state.open === 1");
  await sleep(4000);
  check("Pause holds new photos back", waits && (await shell.eval("state.open")) === 1);
  await api("DELETE", `/api-keys/${key.apiKey?.id ?? key.id}`, undefined, auth);
  await shell.eval("invoke('set_paused', { paused: false })");
  check("Rejected key: message with a way out", await shell.until("state.status === 'key' && document.querySelector('.ds-infobar.error .ds-button')"));
  key = await newKey();
  await shell.eval("document.querySelector('.ds-infobar.error .ds-button').click()");
  await shell.until("document.querySelector('[role=dialog] input')", 2000);
  await shell.type("[role=dialog] input", key.secret);
  await shell.eval("document.querySelector('[role=dialog] .accent').click()");
  check("New key: uploads continue", await shell.until("state.status === 'idle' && state.open === 0 && !document.querySelector('.ds-infobar')"));

  await shell.eval("show('gallery'); invoke('gallery_go', { path: '/photos' })");
  await gallery.until("location.pathname === '/photos'");
  await gallery.eval("document.querySelector('#sidebar').id = 'renamed'");
  check("Immich has changed: its own page is shown untouched", (await shell.until("gallery.plain && document.querySelector('.ds-infobar')")) && (await gallery.eval("document.querySelector('#dashboard-navbar').offsetHeight > 0")));

  // ---------------------------------------------------------------- tray
  await shell.eval("setTimeout(() => windowCommand('close')); 1");
  shell.close();
  gallery.close();
  await sleep(1500);
  check("Closing the window keeps the app running", child.exitCode === null);
  tell("--flyout");
  const flyout = await Page.find("flyout.html");
  check("Flyout answers the question", await flyout.until("headline.textContent.length > 5 && log.children.length > 0 && size"), await flyout.eval("headline.textContent"));
  await flyout.key("Escape", "Escape", 0, 27);
  flyout.close();
  // The flyout is kept for half a minute to open faster.
  const alone = await until(async () => !(await portInUse()), 45000);
  await sleep(1500);
  const memory = processes();
  check("In the tray no web page is loaded", alone && memory.count === 1, `${memory.mb} MB`);

  fs.writeFileSync(path.join(photos, "third.jpg"), Buffer.concat([sample.subarray(0, 2), Buffer.from([0xff, 0xfe, 0, 18]), randomBytes(16), sample.subarray(2)]));
  const count = async () => (await api("POST", "/search/metadata", { size: 100 }, auth)).assets.items.length;
  check("Uploads go on without a window", await until(async () => (await count()) === 3, 20000));

  // ---------------------------------------------------------------- quit and start again
  tell("--quit");
  check("Quit", await until(() => child.exitCode !== null, 8000));
  await until(async () => !(await portInUse()), 10000);
  start();
  const again = await Page.find("shell.html");
  check("After a restart: no setup, still signed in", (await again.until("typeof gallery !== 'undefined' && gallery.path === '/photos' && loadedOnce")) && (await again.eval("state.folders.length")) === 1);
  again.close();
  const log = fs.readFileSync(path.join(data, "pictray.log"), "utf8");
  const stored = fs.readdirSync(data).filter((f) => /^queue|\.log$|\.json$/.test(f)).map((f) => fs.readFileSync(path.join(data, f), "latin1")).join("");
  check("The key is in no file", !log.includes(key.secret) && !stored.includes(key.secret));
  check("No errors in our pages", !errors.length, [...new Set(errors)].join(" | "));
} catch (e) {
  check("Test run", false, e.stack);
} finally {
  if (child?.exitCode === null) {
    tell("--quit");
    if (!(await until(() => child.exitCode !== null, 8000))) spawnSync("taskkill", ["/PID", String(child.pid), "/T", "/F"]);
  }
  await until(async () => !(await portInUse()), 15000);
  if (!removeKey() && !START_ONLY) console.log("note: no stored key found to remove");
  if (user) await api("DELETE", `/admin/users/${user.id}`, { force: true }, admin);
  for (let i = 0; i < 20 && fs.existsSync(root); i++) {
    try { fs.rmSync(root, { recursive: true, force: true }); } catch { await sleep(500); }
  }
}
const failed = results.filter((r) => !r).length;
console.log(`\n${results.length - failed}/${results.length} passed`);
process.exit(failed ? 1 : 0);
