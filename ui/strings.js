// The language of our own pages. The texts come from locales/*.json, the app hands over the right ones.

let texts = {};
let L = "en";
let numbers, percents, plural;

/** Switches the page to a language: { lang, dir, texts } */
function speak(words) {
  texts = words.texts;
  L = words.lang;
  numbers = new Intl.NumberFormat(L);
  percents = new Intl.NumberFormat(L, { style: "percent" });
  plural = new Intl.PluralRules(L);
  // Windows picks the fonts for a script by the language.
  document.documentElement.lang = L;
  document.documentElement.dir = words.dir;
}
speak(window.__PICTRAY__?.words ?? { lang: "en", dir: "ltr", texts: {} });
const rtl = () => document.documentElement.dir === "rtl";

/** t("photos_from", { n: 3, folder }): numbers are formatted, the first one picks the plural form. */
function t(key, values = {}) {
  let text = texts[key] ?? key;
  if (typeof text === "object") {
    const count = Object.values(values).find((v) => typeof v === "number") ?? 0;
    text = text[plural.select(count)] ?? text.other;
  }
  return text.replace(/\{(\w+)\}/g, (whole, name) => {
    const value = values[name];
    return value == null ? whole : typeof value === "number" ? num(value) : value;
  });
}
/** For keys that are put together from an answer of the app. */
const known = (key, otherwise) => t(key in texts ? key : otherwise);
const num = (n) => numbers.format(n);
/** Keeps a name in one piece inside a sentence, whatever direction the two are written in. */
const isolate = (name) => `\u2068${name}\u2069`;

const reason = (code) => known(`reason_${code}`, "reason_server");
const keyError = (code) => t({ invalid: "key_unknown", permission: "key_may_not_upload" }[code] ?? "offline");

function clock(ms) {
  // "10:05 AM" must not turn around in an Urdu sentence.
  return isolate(new Date(ms).toLocaleTimeString(L, { hour: "2-digit", minute: "2-digit" }));
}
const isToday = (date) => date.toDateString() === new Date().toDateString();
function lastUpload(ms) {
  const d = new Date(ms);
  if (isToday(d)) return t("last_upload_today", { time: clock(ms) });
  return t("last_upload_on", { date: d.toLocaleDateString(L, { day: "numeric", month: "long" }), time: clock(ms) });
}
/** For the narrow column of the log */
function shortTime(ms) {
  const d = new Date(ms);
  return isToday(d) ? clock(ms) : d.toLocaleDateString(L, { day: "numeric", month: "numeric" });
}
function nextTry(ms) {
  const seconds = Math.ceil((ms - Date.now()) / 1000);
  if (seconds <= 0) return t("trying_again");
  return seconds < 60 ? t("next_try_seconds", { n: seconds }) : t("next_try_at", { time: clock(ms) });
}
function timeLeft(seconds) {
  const minutes = Math.round(seconds / 60);
  if (minutes < 1) return t("less_than_a_minute");
  return minutes < 90 ? t("minutes_left", { n: minutes }) : t("hours_left", { n: Math.round(minutes / 60) });
}
function safeOf(safe, total) {
  if (!total) return t("no_photos");
  return safe === total ? t("photos_safe", { n: total }) : t("progress", { done: safe, total });
}
function photoState(item) {
  if (item.state === "uploading") return t("state_uploading", { percent: percents.format(Math.floor(item.progress * 100) / 100) });
  if (item.state === "failed") return reason(item.reason);
  return t(`state_${item.state}`);
}
/** What happens next, in one line under the headline. */
function detail(s) {
  const wait = () => t("photos_wait", { n: s.open });
  if (s.status === "key") return known(`key_${s.key_problem}_text`, "key_invalid_text");
  if (s.status === "paused") return s.open ? wait() : "";
  if (s.status === "offline" && s.open) return t("two_sentences", { first: wait(), second: nextTry(s.next_try) });
  if (s.status === "uploading") {
    if (s.film.some((f) => f.state === "uploading")) return s.eta == null ? wait() : timeLeft(s.eta);
    if (s.writing.length) return t("still_writing", { name: isolate(s.writing[0].name) });
    return t("checking");
  }
  return s.last_safe ? lastUpload(s.last_safe) : "";
}
