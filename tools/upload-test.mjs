// Pictray - test of the upload service against a real, local Immich server.
//
//   cargo build --example headless
//   node tools/upload-test.mjs --env <file> [--compose <folder>] [--only <word>]
//
// --env      file with TEST_EMAIL and TEST_PASSWORD of an admin account on the test server
// --compose  folder with the server's compose.yml. Needed for the tests that stop the server
// --only     run only the groups whose name contains this word
//
// Only talks to http://127.0.0.1:2283, on purpose not configurable: it creates a temporary user, uploads
// generated files and deletes that user in the end. Never point it at a server with real photos.

import { spawn, spawnSync } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { deflateSync } from "node:zlib";

const API = "http://127.0.0.1:2283/api";
const EXE = "target/debug/examples/headless.exe";
const arg = (name) => (process.argv.includes(name) ? process.argv[process.argv.indexOf(name) + 1] : null);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const root = fs.mkdtempSync(path.join(os.tmpdir(), "pictray-test-"));

let failures = 0;
const check = (name, ok, detail = "") => {
  if (!ok) failures++;
  console.log(`${ok ? "  OK  " : " FAIL "}  ${name}${detail ? `  -  ${detail}` : ""}`);
};
const until = async (test, timeout = 60000, step = 50) => {
  const start = Date.now();
  while (Date.now() - start < timeout) {
    const r = await test();
    if (r) return r;
    await sleep(step);
  }
  return null;
};

// ---------------------------------------------------------------- server
async function call(method, route, { json, headers = {} } = {}) {
  const res = await fetch(API + route, {
    method,
    headers: json ? { "content-type": "application/json", ...headers } : headers,
    body: json && JSON.stringify(json),
  });
  const text = await res.text();
  if (res.status >= 300) throw new Error(`${method} ${route}: HTTP ${res.status} ${text.slice(0, 200)}`);
  return text ? JSON.parse(text) : null;
}
const login = async (email, password) => ({
  authorization: `Bearer ${(await call("POST", "/auth/login", { json: { email, password } })).accessToken}`,
});
const env = Object.fromEntries(
  fs.readFileSync(arg("--env") ?? "", "utf8").split(/\r?\n/).filter((l) => l.includes("="))
    .map((l) => [l.slice(0, l.indexOf("=")), l.slice(l.indexOf("=") + 1)]),
);
const compose = (...args) =>
  spawnSync("docker", ["compose", ...args], { cwd: arg("--compose"), stdio: "ignore" }).status === 0;
const serverUp = () =>
  until(() => fetch(`${API}/server/ping`).then((r) => r.json()).then((b) => b.res === "pong", () => false), 120000, 250);

let admin, user, auth, key;
async function createUser() {
  admin = await login(env.TEST_EMAIL, env.TEST_PASSWORD);
  const account = { email: `pictray-${randomBytes(4).toString("hex")}@example.org`, password: randomBytes(16).toString("hex") };
  user = await call("POST", "/admin/users", { headers: admin, json: { ...account, name: "Pictray test" } });
  auth = await login(account.email, account.password);
  key = await newKey();
}
const newKey = () =>
  call("POST", "/api-keys", { headers: auth, json: { name: "upload", permissions: ["asset.upload"] } });

/** Everything the test user has on the server: [{ name, sha1, size, id, date }] */
async function assets() {
  const out = [];
  for (let page = 1; page; ) {
    const r = await call("POST", "/search/metadata", { headers: auth, json: { page, size: 500, withExif: true } });
    out.push(...r.assets.items);
    page = Number(r.assets.nextPage) || 0;
  }
  return out.map((a) => ({
    id: a.id, name: a.originalFileName, date: a.fileCreatedAt,
    sha1: Buffer.from(a.checksum, "base64").toString("hex"),
  }));
}

// ---------------------------------------------------------------- generated files
const crcTable = Array.from({ length: 256 }, (_, n) => {
  for (let k = 0; k < 8; k++) n = n & 1 ? 0xedb88320 ^ (n >>> 1) : n >>> 1;
  return n >>> 0;
});
function png(size = 48) {
  const crc = (buf) => {
    let c = 0xffffffff;
    for (const b of buf) c = crcTable[(c ^ b) & 0xff] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  };
  const chunk = (type, data) => {
    const body = Buffer.concat([Buffer.from(type), data]);
    const out = Buffer.alloc(body.length + 8);
    out.writeUInt32BE(data.length, 0);
    body.copy(out, 4);
    out.writeUInt32BE(crc(body), body.length + 4);
    return out;
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0);
  ihdr.writeUInt32BE(size, 4);
  ihdr.set([8, 2], 8);
  const rows = Array.from({ length: size }, () => Buffer.concat([Buffer.from([0]), randomBytes(size * 3)]));
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk("IHDR", ihdr), chunk("IDAT", deflateSync(Buffer.concat(rows))), chunk("IEND", Buffer.alloc(0)),
  ]);
}
/** Looks like a finished MP4 from the outside. The content is noise. */
function mp4(size) {
  const box = (type, body) => {
    const head = Buffer.alloc(8);
    head.writeUInt32BE(body.length + 8, 0);
    head.write(type, 4, "latin1");
    return Buffer.concat([head, body]);
  };
  const block = randomBytes(Math.min(size, 1 << 20));
  const data = Buffer.alloc(size);
  for (let i = 0; i < size; i += block.length) {
    block.copy(data, i);
    data.writeUInt32BE(i >>> 0, Math.min(i, size - 4));
  }
  return Buffer.concat([box("ftyp", Buffer.from("isom0000isom")), box("mdat", data), box("moov", randomBytes(64))]);
}
const sha1 = (buf) => createHash("sha1").update(buf).digest("hex");

// ---------------------------------------------------------------- the service
class Service {
  constructor(name, folder, { server = "http://127.0.0.1:2283", secret = key.secret } = {}) {
    Object.assign(this, { name, folder, server, secret, data: path.join(root, `data-${name}`) });
    this.start();
  }
  start() {
    this.last = null;
    this.child = spawn(EXE, [this.data, this.folder], {
      env: { ...process.env, PICTRAY_TEST_SERVER: this.server, PICTRAY_TEST_KEY: this.secret, PICTRAY_TEST_TRUNCATED_SECS: "90" },
      stdio: ["pipe", "pipe", "inherit"],
    });
    let rest = "";
    this.child.stdout.setEncoding("utf8").on("data", (d) => {
      const lines = (rest + d).split("\n");
      rest = lines.pop();
      if (lines.length) this.last = JSON.parse(lines.at(-1));
    });
  }
  get s() { return this.last?.snapshot; }
  send(text) { this.child.stdin.write(`${text}\n`); }
  async kill() {
    const gone = new Promise((r) => this.child.once("exit", r));
    this.child.kill("SIGKILL");
    await gone;
  }
  idle(timeout = 60000) { return until(() => this.s?.status === "idle" && this.s.open === 0 && this.last, timeout); }
  uploading(min) { return until(() => this.s?.film.some((f) => f.state === "uploading" && f.progress > min), 60000, 5); }
}
const dir = (name) => {
  const d = path.join(root, name);
  fs.mkdirSync(d, { recursive: true });
  return d;
};
const write = (file, data) => {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, data);
  return sha1(data);
};
const copies = (list, sum) => list.filter((a) => a.sha1 === sum).length;

// ---------------------------------------------------------------- tests
const groups = {
  async names() {
    const d = dir("names");
    const sums = [];
    for (let i = 0; i < 20; i++) sums.push(write(path.join(d, `IMG_${i}.png`), png()));
    const special = { "Grüße aus Köln ß.png": 0, "旅行の写真 📷.png": 0, "it's 100% #1 & 'co' ;x.png": 0 };
    for (const n of Object.keys(special)) special[n] = write(path.join(d, "Größe", n), png());
    let deep = d;
    while (deep.length < 290) deep = path.join(deep, "a folder with a rather long name");
    const long = write(path.join(deep, "long.png"), png());
    const twin = png();
    const twinSum = write(path.join(d, "one.png"), twin);
    write(path.join(d, "two.png"), twin);
    write(path.join(d, "notes.txt"), "no photo");
    fs.writeFileSync(path.join(d, "empty.jpg"), "");
    const garbage = write(path.join(d, "broken.jpg"), randomBytes(5000));
    const cut = write(path.join(d, "cut off.png"), png().subarray(0, 4000));
    const old = path.join(d, "old.png");
    const oldSum = write(old, png());
    fs.utimesSync(old, new Date("2019-07-04T10:20:30Z"), new Date("2019-07-04T10:20:30Z"));

    const t = Date.now();
    const p = new Service("names", d);
    await until(() => p.s?.done >= 26, 30000);
    const first = Date.now() - t;
    let list = await assets();
    check("20 plain files", sums.every((s) => copies(list, s) === 1), `${(first / 1000).toFixed(1)} s`);
    check("Umlauts, Japanese, emoji, special characters", Object.entries(special).every(([n, s]) => list.some((a) => a.sha1 === s && a.name === n)),
      list.filter((a) => Object.values(special).includes(a.sha1)).map((a) => a.name).join(" | "));
    check("Path longer than 260 characters", copies(list, long) === 1, `${path.join(deep, "long.png").length} characters`);
    check("Two identical files make one copy", copies(list, twinSum) === 1);
    check("Date of the file is kept", list.find((a) => a.sha1 === oldSum)?.date === "2019-07-04T10:20:30.000Z");
    check("Other files are ignored", !list.some((a) => a.name.endsWith(".txt")));

    const fresh = path.join(d, "fresh.png");
    const t2 = Date.now();
    const freshSum = write(fresh, png());
    await until(async () => copies(await assets(), freshSum) === 1, 20000, 100);
    check("New file while running", copies(await assets(), freshSum) === 1, `${((Date.now() - t2) / 1000).toFixed(1)} s`);

    await p.idle(120000);
    list = await assets();
    check("Damaged files are kept too, as they are", copies(list, garbage) === 1 && copies(list, cut) === 1);
    check("An empty file is reported, not uploaded", p.last.problems.length === 1 && p.last.problems[0].reason === "empty" && !list.some((a) => a.name === "empty.jpg"),
      JSON.stringify(p.last.problems.map((x) => [x.name, x.reason])));

    // Deleting
    const before = list.length;
    fs.rmSync(path.join(d, "IMG_0.png"));
    fs.rmSync(path.join(d, "Größe"), { recursive: true });
    await sleep(3000);
    check("Deleting on this PC deletes nothing on the server", (await assets()).length === before);
    const [a, b, c] = [1, 2, 3].map((i) => list.find((x) => x.name === `IMG_${i}.png`));
    await call("DELETE", "/assets", { headers: auth, json: { ids: [a.id], force: false } });
    await call("DELETE", "/assets", { headers: auth, json: { ids: [b.id, c.id], force: true } });
    await until(async () => (await assets()).length === before - 3);
    await p.kill();
    p.start();
    fs.renameSync(path.join(d, "IMG_3.png"), path.join(d, "renamed.png"));
    await sleep(6000);
    await p.idle();
    check("Deleted on the server: not uploaded again, even after a restart or a new name", (await assets()).length === before - 3);

    // Own database lost: everything is compared again, without copies
    await p.kill();
    fs.rmSync(p.data, { recursive: true });
    const now = await assets();
    p.start();
    await until(() => p.s?.done >= 20, 30000);
    await sleep(1500);
    const after = await assets();
    check("Own database deleted: no second copies", new Set(after.map((x) => x.sha1)).size === after.length && after.length === now.length + 2,
      "the 2 photos that were deleted for good on the server come back, as nobody remembers them");
    await p.kill();
  },

  async slow() {
    const d = dir("slow");
    const p = new Service("slow", d);
    await until(() => p.s);
    // Every way a program can write slowly: file kept open, or opened again for each piece;
    // formats whose end can be recognized (mp4, png) and one where it cannot (dng).
    const jobs = [];
    for (const pause of [500, 1500, 3000, 10000]) for (const open of [true, false]) for (const ext of ["mp4", "png", "dng"]) {
      const data = ext === "mp4" ? mp4(40000) : ext === "png" ? png(100) : randomBytes(40000);
      const file = path.join(d, `${pause} ${open ? "open" : "append"}.${ext}`);
      jobs.push((async () => {
        const pieces = 5;
        const step = Math.ceil(data.length / pieces);
        const handle = open ? fs.openSync(file, "w") : null;
        for (let i = 0; i < pieces; i++) {
          if (i) await sleep(pause);
          const piece = data.subarray(i * step, (i + 1) * step);
          if (open) fs.writeSync(handle, piece);
          else fs.appendFileSync(file, piece);
        }
        if (open) fs.closeSync(handle);
        return { file: path.basename(file), sum: sha1(data), end: Date.now() };
      })());
    }
    await sleep(8000);
    const writing = p.s.writing.map((w) => w.name);
    const done = await Promise.all(jobs);
    await sleep(1000);
    await p.idle(180000);
    const list = await assets();
    for (const pause of [500, 1500, 3000, 10000]) {
      const mine = done.filter((j) => j.file.startsWith(`${pause} `));
      const bad = mine.filter((j) => list.filter((a) => a.name === j.file).length !== 1 || copies(list, j.sum) !== 1);
      check(`Slowly written, pauses of ${pause / 1000} s: exactly one complete copy`, bad.length === 0,
        bad.length ? bad.map((j) => `${j.file}: ${list.filter((a) => a.name === j.file).length} copies`).join(", ") : `${mine.length} files`);
    }
    check("Files being written are shown as such", writing.length > 0, writing.join(", "));

    const locked = path.join(d, "locked.png");
    const sum = write(locked, png());
    const holder = spawn("powershell", ["-NoProfile", "-Command",
      `$f=[IO.File]::Open('${locked}','Open','ReadWrite','None'); 'held'; [Console]::In.ReadLine() | Out-Null; $f.Close()`], { stdio: ["pipe", "pipe", "ignore"] });
    await new Promise((r) => holder.stdout.once("data", r));
    await sleep(6000);
    // Opening PowerShell takes longer than the waiting time for a complete file, so write once more while it is locked
    const early = copies(await assets(), sum);
    holder.stdin.write("\n");
    await until(async () => copies(await assets(), sum) === 1, 30000, 200);
    check("Locked file is uploaded after it was released", copies(await assets(), sum) === 1, early ? "was uploaded before the lock" : "");

    const busy = path.join(d, "busy.png");
    const data = png();
    const h = fs.openSync(busy, "w");
    fs.writeSync(h, data);
    await sleep(6000);
    const waited = copies(await assets(), sha1(data)) === 0;
    fs.closeSync(h);
    await until(async () => copies(await assets(), sha1(data)) === 1, 30000, 200);
    check("Complete file, but still open for writing: waits for the program", waited && copies(await assets(), sha1(data)) === 1);
    await p.kill();
  },

  async crash() {
    const d = dir("crash");
    const p = new Service("crash", d);
    await until(() => p.s);
    const big = write(path.join(d, "big.mp4"), mp4(900 << 20));
    const hit = await p.uploading(0.1);
    const at = p.s.film.find((f) => f.state === "uploading")?.progress;
    await p.kill();
    await sleep(1500);
    const partial = (await assets()).filter((a) => a.name === "big.mp4").length;
    p.start();
    await sleep(500);
    await p.idle(180000);
    const list = await assets();
    check("Program killed during an upload of 900 MB: goes on by itself", hit && partial === 0 && copies(list, big) === 1 && list.filter((a) => a.name === "big.mp4").length === 1,
      `killed at ${Math.round(at * 100)} %`);

    // Pause in the middle
    const second = write(path.join(d, "second.mp4"), mp4(600 << 20));
    await p.uploading(0.05);
    p.send("pause");
    await until(() => p.s.status === "paused");
    await sleep(2000);
    const quiet = copies(await assets(), second) === 0;
    await p.kill();
    p.start();
    await until(() => p.s);
    const still = p.s.status === "paused";
    p.send("resume");
    await sleep(500);
    await p.idle(180000);
    check("Pause stops a running upload, also across a restart. Resume finishes it", quiet && still && copies(await assets(), second) === 1);
    await p.kill();
  },

  async outage() {
    if (!arg("--compose")) return console.log(" SKIP   Server outages (needs --compose)");
    const d = dir("outage");
    const p = new Service("outage", d);
    await until(() => p.s);
    const big = write(path.join(d, "outage.mp4"), mp4(900 << 20));
    const hit = await p.uploading(0.05);
    compose("kill", "immich-server");
    const at = p.s.film.find((f) => f.state === "uploading")?.progress;
    const offline = await until(() => p.s.status === "offline", 30000);
    check("Server dies during an upload of 900 MB: noticed", hit && offline, `at ${Math.round((at ?? 0) * 100)} %, next try in ${Math.round((p.s.next_try - Date.now()) / 1000)} s`);
    const small = [1, 2, 3].map((i) => write(path.join(d, `while off ${i}.png`), png()));
    await sleep(12000);
    const growing = (p.s.next_try - Date.now()) / 1000;
    compose("start", "immich-server");
    await serverUp();
    const t = Date.now();
    await p.idle(240000);
    const list = await assets();
    check("Server back: the interrupted upload finishes by itself", copies(list, big) === 1 && list.filter((a) => a.name === "outage.mp4").length === 1, `${((Date.now() - t) / 1000).toFixed(0)} s after the server was ready`);
    check("New files while the server was off arrive by themselves", small.every((s) => copies(list, s) === 1), `pause had grown to ${growing.toFixed(0)} s or more`);
    await p.kill();
  },

  async key() {
    const d = dir("key");
    const p = new Service("key", d);
    const first = write(path.join(d, "a.png"), png());
    await until(async () => copies(await assets(), first) === 1);
    // Revoked while running
    await call("DELETE", `/api-keys/${key.apiKey?.id ?? key.id}`, { headers: auth });
    write(path.join(d, "b.png"), png());
    const noticed = await until(() => p.s.status === "key", 20000);
    check("Key revoked while running: uploads stop, clear message", noticed && p.s.key_problem === "invalid" && p.s.open === 1, `status ${p.s.status}, ${p.s.open} waiting`);
    await p.kill();
    key = await newKey();

    // A server that counts
    const fake = async (answer, test) => {
      const hits = { check: 0, upload: 0 };
      const server = http.createServer((req, res) => {
        const reply = (status, body) => { res.writeHead(status, { "content-type": "application/json" }); res.end(JSON.stringify(body)); };
        req.resume();
        if (req.url.endsWith("/ping")) return reply(200, { res: "pong" });
        if (req.url.endsWith("/bulk-upload-check")) { hits.check++; return answer.check ? reply(...answer.check) : reply(200, { results: [{ id: "0", action: "accept" }] }); }
        if (req.url.endsWith("/assets")) { hits.upload++; return req.on("end", () => reply(...answer.upload)); }
        reply(404, { message: "Not found" });
      }).listen(0, "127.0.0.1");
      await new Promise((r) => server.once("listening", r));
      const folder = dir(`fake-${Object.keys(hits).length}-${server.address().port}`);
      write(path.join(folder, "a.png"), png());
      const s = new Service(`fake-${server.address().port}`, folder, { server: `http://127.0.0.1:${server.address().port}` });
      await test(s, hits);
      await s.kill();
      server.close();
    };
    await fake({ check: [401, { message: "Invalid API key" }] }, async (s, hits) => {
      await until(() => s.s?.status === "key", 15000);
      const n = hits.check;
      await sleep(10000);
      check("Wrong key: asked once, no endless retries", s.s.status === "key" && hits.check === n && n === 1, `${hits.check} request(s)`);
    });
    await fake({ check: [403, { message: "Missing required permission: asset.upload" }] }, async (s) => {
      await until(() => s.s?.status === "key", 15000);
      check("Key without the permission to upload is told apart", s.s.key_problem === "permission");
    });
    await fake({ upload: [413, "<html>too large</html>"] }, async (s, hits) => {
      await until(() => s.last?.problems.length, 15000);
      await sleep(3000);
      check("Proxy refuses large files: reported once, not repeated", s.last.problems[0]?.reason === "too_large" && hits.upload === 1);
    });
    await fake({ upload: [201, { id: "x", status: "created" }] }, async (s) => {
      await sleep(8000);
      check("Upload accepted but not confirmed: never called safe", s.s.done === 0 && s.s.open === 1);
    });
  },
};

// ---------------------------------------------------------------- run
if (!fs.existsSync(EXE)) {
  console.error(`${EXE} not found: run "cargo build --example headless" first`);
  process.exit(2);
}
await createUser();
try {
  for (const [name, test] of Object.entries(groups)) {
    if (arg("--only") && !name.includes(arg("--only"))) continue;
    console.log(`\n${name}`);
    await test();
  }
} catch (e) {
  check("Test run", false, e.stack);
} finally {
  await serverUp();
  await call("DELETE", `/admin/users/${user.id}`, { headers: admin, json: { force: true } });
  fs.rmSync(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
}
console.log(failures ? `\n${failures} check(s) failed` : "\nAll checks passed");
process.exit(failures ? 1 : 0);
