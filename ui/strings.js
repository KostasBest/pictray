// All words of our own pages, see design-system/writing.md.

const de = (window.__PICTRAY__?.lang ?? "en") === "de";
const L = de ? "de" : "en";
const num = (n) => n.toLocaleString(L);
const photos = (n) => (de ? `${num(n)} ${n === 1 ? "Foto" : "Fotos"}` : `${num(n)} ${n === 1 ? "photo" : "photos"}`);

const T = de
  ? {
      back: "Zurück", minimize: "Minimieren", maximize: "Maximieren", restore: "Verkleinern", close: "Schließen",
      search: "Fotos durchsuchen", ctrlF: "Strg+F", toggleNav: "Navigation ein- oder ausklappen", library: "Bibliothek",
      photos: "Fotos", explore: "Erkunden", map: "Karte", people: "Personen", favorites: "Favoriten",
      collection: "Sammlung", albums: "Alben", shared: "Geteilt", archive: "Archiv", trash: "Papierkorb",
      folders: "Überwachte Ordner", settings: "Einstellungen",
      pause: "Pausieren", resume: "Fortsetzen", tryNow: "Jetzt versuchen", hideFilm: "Streifen ausblenden", open: "Pictray öffnen",
      reload: "Neu laden", openBrowser: "Im Browser öffnen", loading: "Wird geladen", now: "jetzt",
      waiting: "Wartet", writing: "Wird noch geschrieben", safe: "Gesichert", uploading: (p) => `Wird hochgeladen, ${p} %`,
      stillWriting: (n) => `${n} wird noch geschrieben`, startsWhenDone: "Startet, sobald die Datei fertig ist",
      from: (n, folder) => `${photos(n)} aus ${folder}`,
      lost: "Verbindung verloren", goesOn: "Pictray macht von selbst weiter",
      photosWait: (n) => (n === 1 ? "1 Foto wartet" : `${num(n)} Fotos warten`),
      nextTry: (s) => (s <= 0 ? "Neuer Versuch läuft" : s < 60 ? `Neuer Versuch in ${s} ${s === 1 ? "Sekunde" : "Sekunden"}` : `Neuer Versuch um ${clock(Date.now() + s * 1000)} Uhr`),
      minutesLeft: (m) => (m < 1 ? "Weniger als eine Minute" : m >= 90 ? `Noch etwa ${Math.round(m / 60)} Stunden` : `Noch etwa ${m} ${m === 1 ? "Minute" : "Minuten"}`),
      checking: "Dateien werden geprüft", lastUpload: (w) => `Zuletzt ${w}`, today: (t) => `heute um ${t} Uhr`, onDay: (d, t) => `am ${d} um ${t} Uhr`,
      keyPaused: "Uploads pausieren, bis du einen neuen eingibst", enterKey: "Schlüssel eingeben",
      keyTitle: { missing: "Der Schlüssel fehlt.", invalid: "Der Schlüssel wurde abgelehnt.", permission: "Der Schlüssel darf nicht hochladen." },
      keyText: { missing: "Uploads pausieren, bis du einen eingibst.", invalid: "Uploads pausieren, bis du einen neuen eingibst.", permission: "Erstelle in Immich einen mit dem Recht asset.upload." },
      offline: "Server nicht erreichbar", noPage: "Pictray lädt die Seite von selbst neu, sobald der Server antwortet.",
      changed: "Diese Version von Immich ist anders aufgebaut als erwartet. Du siehst Immichs eigene Seite.", dismiss: "Ausblenden",
      addFolder: "Ordner hinzufügen", noFolder: "Es wird kein Ordner überwacht", noFolderText: "Wähle einen Ordner, und neue Fotos darin landen auf deinem Server.", chooseFolder: "Ordner wählen",
      stop: "Nicht mehr überwachen", stopTitle: (n) => `„${n}“ nicht mehr überwachen?`,
      stopText: "Neue Fotos in diesem Ordner werden nicht mehr hochgeladen. Es wird nichts gelöscht, weder hier noch auf dem Server.", cancel: "Abbrechen",
      safeOf: (a, b) => (a === b ? (a === 1 ? "1 Foto gesichert" : `${num(a)} Fotos gesichert`) : `${num(a)} von ${num(b)} gesichert`),
      onlineOnly: (n) => `${num(n)} nur in der Cloud, nicht auf diesem PC`, gone: "Gerade nicht erreichbar. Pictray macht weiter, sobald der Ordner wieder da ist", empty: "Noch keine Fotos",
      folderError: { watched: "Dieser Ordner wird schon überwacht", windows_drive: "Wähle einen Ordner statt des ganzen Windows-Laufwerks", not_a_folder: "Dieser Ordner lässt sich nicht lesen" },
      problems: "Nicht hochgeladen", retry: "Erneut versuchen", show: "Anzeigen", retryAll: "Alle erneut versuchen", skip: "Überspringen", showFile: "Im Ordner zeigen",
      reason: {
        empty: "Die Datei ist leer", type: "Immich nimmt diesen Dateityp nicht an", too_large: "Der Server nimmt so große Dateien nicht an. Meist begrenzt das ein Proxy vor Immich",
        quota: "Dein Speicherplatz auf dem Server ist voll", denied: "Windows verweigert Pictray das Lesen", read: "Die Datei lässt sich nicht lesen",
        verify: "Der Server hat die Datei nicht bestätigt. Pictray versucht es später erneut", connection: "Die Verbindung brach bei dieser Datei ab. Pictray versucht es später erneut", server: "Der Server meldet einen Fehler. Pictray versucht es später erneut",
      },
      server: "Server", change: "Ändern", key: "Schlüssel zum Hochladen", keyWhere: "Liegt in der Windows-Anmeldeinformationsverwaltung",
      autostart: "Mit Windows starten", autostartText: "Öffnet sich still im Infobereich neben der Uhr", film: "Filmstreifen", filmText: "Zeigt laufende Uploads unten im Fenster",
      account: "Immich-Konto", accountText: "Passwort, Geräte und Darstellung stellst du in Immich ein", about: (v) => `Pictray ${v}`,
      aboutText: "Inoffizielle App für Immich. Nicht mit Immich verbunden",
      save: "Speichern", newServer: "Neue Adresse des Servers", sameTitle: "Ist das derselbe Server?",
      sameText: "Ist er nur umgezogen, bleiben alle Fotos als gesichert markiert. Bei einem anderen Server prüft Pictray alle Fotos neu.",
      same: "Derselbe Server", different: "Ein anderer Server", newKey: "Neuer Schlüssel",
      // setup
      setup: "Pictray einrichten", next: "Weiter", done: "Fertig", steps: ["Server", "Schlüssel", "Ordner"],
      whereServer: "Wo läuft dein Immich-Server?", whereServerText: "Die Adresse, die du auch im Browser benutzt.", address: "Adresse des Servers",
      searching: "Wird gesucht", found: (v) => `Gefunden: Immich ${v}`, notFound: "Unter dieser Adresse antwortet kein Immich-Server",
      unencrypted: "Die Verbindung ist nicht verschlüsselt. Benutze außerhalb deines Netzwerks eine Adresse mit https",
      allow: "Erlaube Pictray das Hochladen", allowText: "Der Schlüssel darf nur hochladen. Lesen oder löschen kann Pictray damit nichts.", keyLabel: "API-Schlüssel",
      createKey: "Schlüssel in Immich erstellen", createKeyText: "Wähle dort nur das Recht asset.upload.",
      keyOk: "Gültig, nur Hochladen erlaubt", keyMore: "Gültig, darf aber mehr als nötig. Sicherer ist ein Schlüssel nur mit asset.upload",
      keyErrors: { invalid: "Diesen Schlüssel kennt der Server nicht", permission: "Dieser Schlüssel darf nicht hochladen", unreachable: "Server nicht erreichbar" },
      whichFolders: "Welche Ordner sollen gesichert werden?", whichFoldersText: "Neue Fotos und Videos darin werden automatisch hochgeladen. Es wird nie etwas gelöscht.",
    }
  : {
      back: "Back", minimize: "Minimize", maximize: "Maximize", restore: "Restore", close: "Close",
      search: "Search photos", ctrlF: "Ctrl+F", toggleNav: "Toggle navigation", library: "Library",
      photos: "Photos", explore: "Explore", map: "Map", people: "People", favorites: "Favorites",
      collection: "Collection", albums: "Albums", shared: "Shared", archive: "Archive", trash: "Trash",
      folders: "Watched folders", settings: "Settings",
      pause: "Pause", resume: "Resume", tryNow: "Try now", hideFilm: "Hide strip", open: "Open Pictray",
      reload: "Reload", openBrowser: "Open in browser", loading: "Loading", now: "now",
      waiting: "Waiting", writing: "Still being written", safe: "Safe", uploading: (p) => `Uploading, ${p} %`,
      stillWriting: (n) => `${n} is still being written`, startsWhenDone: "Starts when the file is complete",
      from: (n, folder) => `${photos(n)} from ${folder}`,
      lost: "Connection lost", goesOn: "Pictray continues by itself",
      photosWait: (n) => (n === 1 ? "1 photo is waiting" : `${num(n)} photos are waiting`),
      nextTry: (s) => (s <= 0 ? "Trying again" : s < 60 ? `Next try in ${s} ${s === 1 ? "second" : "seconds"}` : `Next try at ${clock(Date.now() + s * 1000)}`),
      minutesLeft: (m) => (m < 1 ? "Less than a minute left" : m >= 90 ? `About ${Math.round(m / 60)} hours left` : `About ${m} ${m === 1 ? "minute" : "minutes"} left`),
      checking: "Checking files", lastUpload: (w) => `Last upload ${w}`, today: (t) => `today at ${t}`, onDay: (d, t) => `on ${d} at ${t}`,
      keyPaused: "Uploads are paused until you enter a new one", enterKey: "Enter key",
      keyTitle: { missing: "The key is missing.", invalid: "The key was rejected.", permission: "The key is not allowed to upload." },
      keyText: { missing: "Uploads are paused until you enter one.", invalid: "Uploads are paused until you enter a new one.", permission: "Create one in Immich with the permission asset.upload." },
      offline: "Server not reachable", noPage: "Pictray loads the page by itself as soon as the server answers.",
      changed: "This version of Immich is built differently than expected. You see Immich's own page.", dismiss: "Dismiss",
      addFolder: "Add folder", noFolder: "No folder is being watched", noFolderText: "Choose a folder and new photos in it go to your server.", chooseFolder: "Choose folder",
      stop: "Stop watching", stopTitle: (n) => `Stop watching "${n}"?`,
      stopText: "New photos in this folder will no longer be uploaded. Nothing is deleted, on this PC or on the server.", cancel: "Cancel",
      safeOf: (a, b) => (a === b ? `${photos(a)} safe` : `${num(a)} of ${num(b)} safe`),
      onlineOnly: (n) => `${num(n)} only in the cloud, not on this PC`, gone: "Not reachable at the moment. Pictray continues when the folder is back", empty: "No photos yet",
      folderError: { watched: "This folder is already being watched", windows_drive: "Choose a folder instead of the whole Windows drive", not_a_folder: "This folder cannot be read" },
      problems: "Not uploaded", retry: "Try again", show: "Show", retryAll: "Try all again", skip: "Skip", showFile: "Show in folder",
      reason: {
        empty: "The file is empty", type: "Immich does not accept this type of file", too_large: "The server does not accept files this large. Usually a proxy in front of Immich sets the limit",
        quota: "Your storage on the server is full", denied: "Windows does not let Pictray read it", read: "The file cannot be read",
        verify: "The server has not confirmed the file. Pictray tries again later", connection: "The connection broke off with this file. Pictray tries again later", server: "The server reports an error. Pictray tries again later",
      },
      server: "Server", change: "Change", key: "Upload key", keyWhere: "Kept in the Windows Credential Manager",
      autostart: "Start with Windows", autostartText: "Opens quietly in the tray", film: "Film strip", filmText: "Shows running uploads at the bottom of the window",
      account: "Immich account", accountText: "Password, devices and appearance are set in Immich", about: (v) => `Pictray ${v}`,
      aboutText: "Unofficial app for Immich. Not affiliated with Immich",
      save: "Save", newServer: "New server address", sameTitle: "Is this the same server?",
      sameText: "If it only moved, all photos stay marked as safe. With a different server, Pictray checks all photos again.",
      same: "Same server", different: "Different server", newKey: "New key",
      // setup
      setup: "Set up Pictray", next: "Continue", done: "Done", steps: ["Server", "Key", "Folders"],
      whereServer: "Where does your Immich server run?", whereServerText: "The address you also use in the browser.", address: "Server address",
      searching: "Looking for it", found: (v) => `Found: Immich ${v}`, notFound: "No Immich server answers at this address",
      unencrypted: "The connection is not encrypted. Outside your own network, use an address with https",
      allow: "Allow Pictray to upload", allowText: "The key can only upload. Pictray cannot read or delete anything with it.", keyLabel: "API key",
      createKey: "Create a key in Immich", createKeyText: "Choose only the permission asset.upload there.",
      keyOk: "Valid, upload only", keyMore: "Valid, but allowed to do more than needed. A key with only asset.upload is safer",
      keyErrors: { invalid: "The server does not know this key", permission: "This key is not allowed to upload", unreachable: "Server not reachable" },
      whichFolders: "Which folders should be backed up?", whichFoldersText: "New photos and videos in them are uploaded automatically. Nothing is ever deleted.",
    };

function clock(ms) {
  return new Date(ms).toLocaleTimeString(L, { hour: "2-digit", minute: "2-digit" });
}
function when(ms) {
  const d = new Date(ms);
  if (d.toDateString() === new Date().toDateString()) return T.today(clock(ms));
  return T.onDay(d.toLocaleDateString(L, { day: "numeric", month: "long" }), clock(ms));
}
/** For the narrow column of the log */
function shortTime(ms) {
  const d = new Date(ms);
  return d.toDateString() === new Date().toDateString() ? clock(ms) : d.toLocaleDateString(L, { day: "numeric", month: "numeric" });
}
function photoState(item) {
  if (item.state === "uploading") return T.uploading(Math.floor(item.progress * 100));
  if (item.state === "failed") return T.reason[item.reason] ?? T.reason.server;
  return T[item.state];
}
/** What happens next, in one line under the headline. */
function detail(s) {
  const wait = () => T.photosWait(s.open);
  if (s.status === "key") return T.keyPaused;
  if (s.status === "paused") return s.open ? wait() : "";
  if (s.status === "offline" && s.open) return `${wait()}. ${T.nextTry(Math.ceil((s.next_try - Date.now()) / 1000))}`;
  if (s.status === "uploading") {
    if (s.film.some((f) => f.state === "uploading")) return s.eta == null ? T.photosWait(s.open) : T.minutesLeft(Math.round(s.eta / 60));
    if (s.writing.length) return T.stillWriting(s.writing[0].name);
    return T.checking;
  }
  return s.last_safe ? T.lastUpload(when(s.last_safe)) : "";
}
