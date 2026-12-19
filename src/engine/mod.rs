//! The upload service. Knows nothing about windows: it runs the same with the interface closed.
//!
//! ```text
//!  folder watcher ─┐
//!  regular scan  ──┴─> queue (SQLite) ─> prepare: complete? hash, known? ─> 2 uploaders ─> confirm
//! ```
//!
//! Rules that everything here follows:
//! - **Nothing is ever deleted**, neither on this PC nor on the server. There is no code for it.
//! - A file is only called safe after the server has confirmed its checksum.
//! - The queue is on disk. Whatever interrupts us, the next start continues without a click.

pub mod api;
pub mod db;
mod pipeline;
pub mod ready;
pub mod scan;
mod send;
mod status;
mod watch;

pub use api::{ApiError, KeyScope, Server, discover};
pub use send::iso_time;
pub use status::{FilmItem, FolderInfo, LogItem, Problem, Snapshot, Status};

use api::Client;
use db::{AddFolder, Db, State};
use ready::Quiet;
use scan::Types;
use send::Progress;
use status::{Cache, Meter};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::runtime::Handle;
use tokio::sync::{Notify, watch as channel};

/// Where the upload key lives. Never in our own files.
pub trait KeyStore: Send + Sync {
    fn get(&self) -> Option<String>;
    fn set(&self, key: &str) -> Result<(), String>;
}

pub struct Config {
    pub data_dir: PathBuf,
    pub keys: Box<dyn KeyStore>,
    pub quiet: Quiet,
    /// Full comparison of all folders, in case a change notification got lost.
    pub scan_every: Duration,
}

impl Config {
    pub fn new(data_dir: PathBuf, keys: Box<dyn KeyStore>) -> Config {
        Config {
            data_dir,
            keys,
            quiet: Quiet::default(),
            scan_every: Duration::from_secs(15 * 60),
        }
    }
}

/// May files be sent right now?
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gate {
    Open,
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyProblem {
    Missing,
    Invalid,
    MayNotUpload,
}

#[derive(Clone, Copy, Debug)]
struct Offline {
    /// 0: just checking, nothing is wrong yet.
    attempt: u32,
    next_at: i64,
}

#[derive(Default)]
struct Connection {
    client: Option<Arc<Client>>,
    server: Option<String>,
    paused: bool,
    offline: Option<Offline>,
    key_problem: Option<KeyProblem>,
}

impl Connection {
    fn gate(&self) -> Gate {
        let open = self.client.is_some()
            && !self.paused
            && self.offline.is_none()
            && self.key_problem.is_none();
        if open { Gate::Open } else { Gate::Closed }
    }
}

/// A file between "ready" and "confirmed".
struct Flight {
    path: PathBuf,
    size: u64,
    progress: Arc<Progress>,
    uploading: bool,
}

/// What we have observed about a file that is not finished yet.
struct Seen {
    stamp: ready::Stamp,
    since: Instant,
    longest_gap: Duration,
}

struct Inner {
    runtime: Handle,
    db: Db,
    config: Config,
    connection: Mutex<Connection>,
    gate: channel::Sender<Gate>,
    flights: Mutex<BTreeMap<i64, Flight>>,
    seen: Mutex<HashMap<i64, Seen>>,
    types: RwLock<Types>,
    /// Folders that cannot be reached at the moment (unplugged drive).
    missing: Mutex<HashSet<i64>>,
    /// New work in the queue.
    work: Notify,
    /// Compare all folders now.
    rescan: Notify,
    /// Try the server now.
    reconnect: Notify,
    version: channel::Sender<u64>,
    meter: Mutex<Meter>,
    cache: Mutex<Cache>,
}

#[derive(Clone)]
pub struct Engine(Arc<Inner>);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Milliseconds since 1970.
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// Database errors must not stop the service: log them and go on with a harmless value.
fn logged<T: Default>(result: db::Result<T>) -> T {
    result.unwrap_or_else(|e| {
        log::error!("database: {e}");
        T::default()
    })
}

/// Why a folder was not added.
#[derive(Debug, PartialEq, Eq)]
pub enum FolderError {
    NotAFolder,
    /// The whole Windows drive would send system pictures and take forever.
    WindowsDrive,
    AlreadyWatched,
}

impl Engine {
    pub fn start(config: Config, runtime: &Handle) -> Result<Engine, String> {
        std::fs::create_dir_all(&config.data_dir).map_err(|e| e.to_string())?;
        let db = Db::open(&config.data_dir.join("queue.db")).map_err(|e| e.to_string())?;
        let server = logged(db.setting("server"));
        let paused = logged(db.setting("paused")).is_some();
        let types = logged(db.setting("types"))
            .map(|t| Types::new(t.split(' ').map(str::to_string)))
            .unwrap_or_default();
        let mut connection = Connection {
            server: server.clone(),
            paused,
            ..Connection::default()
        };
        if let Some(server) = server {
            match config.keys.get().map(|k| Client::new(&server, &k)) {
                Some(Ok(client)) => connection.client = Some(Arc::new(client)),
                Some(Err(_)) => connection.key_problem = Some(KeyProblem::Invalid),
                None => connection.key_problem = Some(KeyProblem::Missing),
            }
        }
        let engine = Engine(Arc::new(Inner {
            gate: channel::Sender::new(connection.gate()),
            runtime: runtime.clone(),
            db,
            config,
            connection: Mutex::new(connection),
            flights: Mutex::default(),
            seen: Mutex::default(),
            types: RwLock::new(types),
            missing: Mutex::default(),
            work: Notify::new(),
            rescan: Notify::new(),
            reconnect: Notify::new(),
            version: channel::Sender::new(0),
            meter: Mutex::default(),
            cache: Mutex::default(),
        }));
        pipeline::start(&engine, runtime);
        watch::start(&engine, runtime);
        Ok(engine)
    }

    /// Changes whenever something worth showing has changed.
    pub fn subscribe(&self) -> channel::Receiver<u64> {
        self.0.version.subscribe()
    }

    fn bump(&self) {
        self.0.version.send_modify(|v| *v += 1);
    }

    /// The queue has changed, not only the progress of a running upload.
    fn queue_changed(&self) {
        lock(&self.0.cache).outdated = true;
        self.bump();
    }

    fn update_connection(&self, change: impl FnOnce(&mut Connection)) {
        let gate = {
            let mut c = lock(&self.0.connection);
            change(&mut c);
            c.gate()
        };
        self.0.gate.send_if_modified(|g| {
            let modified = *g != gate;
            *g = gate;
            modified
        });
        if gate == Gate::Closed {
            lock(&self.0.meter).reset();
        }
        self.bump();
    }

    fn client(&self) -> Option<Arc<Client>> {
        lock(&self.0.connection).client.clone()
    }

    /// The user may have switched to another server while a request was under way. Its answer says
    /// nothing about the new one then.
    fn is_current(&self, client: &Arc<Client>) -> bool {
        self.client().is_some_and(|c| Arc::ptr_eq(&c, client))
    }

    // ------------------------------------------------------------ what the interface can do

    pub fn is_set_up(&self) -> bool {
        lock(&self.0.connection).server.is_some()
    }

    pub fn server(&self) -> Option<String> {
        lock(&self.0.connection).server.clone()
    }

    /// Asks the server about a key without storing it.
    pub async fn check_key(server: &str, key: &str) -> Result<KeyScope, ApiError> {
        Client::new(server, key)?.check_key().await
    }

    /// Uses this server and key from now on. `key: None` keeps the stored one.
    /// `same_server` means it only moved to a new address and still has everything.
    pub fn set_account(
        &self,
        server: &str,
        key: Option<&str>,
        same_server: bool,
    ) -> Result<(), String> {
        let stored;
        let secret = match key {
            Some(k) => k,
            None => {
                stored = self.0.config.keys.get().ok_or("no key stored")?;
                &stored
            }
        };
        let client = Client::new(server, secret).map_err(|e| e.to_string())?;
        if key.is_some() {
            self.0.config.keys.set(secret.trim())?;
        }
        let before = self.server();
        if before.is_some_and(|b| b != server) && !same_server {
            logged(self.0.db.reset_for_new_server(now()));
        }
        logged(self.0.db.set_setting("server", Some(server)));
        // Close first, so that nothing that is under way still goes to the old server.
        self.update_connection(|c| c.client = None);
        self.update_connection(|c| {
            c.server = Some(server.to_string());
            c.client = Some(Arc::new(client));
            c.key_problem = None;
            c.offline = None;
        });
        self.load_types();
        self.0.work.notify_one();
        self.queue_changed();
        Ok(())
    }

    /// Which files to look for depends on the server.
    fn load_types(&self) {
        let (engine, Some(client)) = (self.clone(), self.client()) else {
            return;
        };
        self.0.runtime.spawn(async move {
            let Ok(list) = client.media_types().await else {
                return;
            };
            let list = list.join(" ");
            if list.is_empty() || logged(engine.0.db.setting("types")).as_ref() == Some(&list) {
                return;
            }
            logged(engine.0.db.set_setting("types", Some(&list)));
            *engine
                .0
                .types
                .write()
                .unwrap_or_else(PoisonError::into_inner) =
                Types::new(list.split(' ').map(str::to_string));
            engine.0.rescan.notify_one();
        });
    }

    fn types(&self) -> Types {
        self.0
            .types
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn set_paused(&self, paused: bool) {
        logged(self.0.db.set_setting("paused", paused.then_some("1")));
        self.update_connection(|c| c.paused = paused);
    }

    /// "Try now": forget the waiting times.
    pub fn try_now(&self) {
        self.update_connection(|c| {
            if let Some(o) = &mut c.offline {
                o.next_at = now();
            }
            // A key that was rejected may have been given the missing permission.
            if c.key_problem != Some(KeyProblem::Missing) {
                c.key_problem = None;
            }
        });
        self.0.reconnect.notify_one();
        self.0.rescan.notify_one();
    }

    /// Tries failed files again, one or all.
    pub fn retry(&self, id: Option<i64>) {
        logged(self.0.db.retry(id, now()));
        self.0.work.notify_one();
        self.queue_changed();
    }

    /// The user does not want this file uploaded. It stays where it is.
    pub fn skip(&self, id: i64) {
        logged(self.0.db.skip(id));
        self.queue_changed();
    }

    pub fn add_folder(&self, path: &Path) -> Result<i64, FolderError> {
        let windows = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        let text = path.to_str().ok_or(FolderError::NotAFolder)?;
        if !path.is_absolute() || !path.is_dir() {
            return Err(FolderError::NotAFolder);
        }
        if text.trim_end_matches('\\').eq_ignore_ascii_case(&windows) {
            return Err(FolderError::WindowsDrive);
        }
        match self.0.db.add_folder(text) {
            Ok(AddFolder::Added(id)) => {
                self.0.rescan.notify_one();
                self.queue_changed();
                Ok(id)
            }
            Ok(AddFolder::Covered) => Err(FolderError::AlreadyWatched),
            Err(e) => {
                log::error!("database: {e}");
                Err(FolderError::NotAFolder)
            }
        }
    }

    /// Stops watching a folder. Nothing is deleted, here or on the server.
    pub fn remove_folder(&self, id: i64) {
        logged(self.0.db.remove_folder(id));
        self.0.rescan.notify_one();
        self.queue_changed();
    }

    pub fn file_path(&self, id: i64) -> Option<PathBuf> {
        logged(self.0.db.file(id)).map(|f| f.path)
    }

    pub fn is_safe(&self, id: i64) -> bool {
        logged(self.0.db.file(id)).is_some_and(|f| f.state == State::Safe)
    }

    pub fn setting(&self, key: &str) -> Option<String> {
        logged(self.0.db.setting(&format!("app.{key}")))
    }

    pub fn set_setting(&self, key: &str, value: Option<&str>) {
        logged(self.0.db.set_setting(&format!("app.{key}"), value));
    }
}
