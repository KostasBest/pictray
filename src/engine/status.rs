//! What the interface shows, as one consistent picture.

use super::db::{FileRow, State};
use super::{Engine, KeyProblem, lock, logged};
use serde::Serialize;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const FILM_WAITING: usize = 6;
const FILM_DONE: usize = 8;
const LOG: usize = 4;
/// The overview of all files is only renewed this often, it has to look at every row.
const CACHE_TIME: Duration = Duration::from_secs(1);
/// Speed is measured over the last so many seconds.
const WINDOW: usize = 20;

const VIDEO: &[&str] = &[
    "3gp", "3gpp", "avi", "flv", "insv", "m2t", "m2ts", "m4v", "mkv", "mov", "mp4", "mpe", "mpeg",
    "mpg", "mts", "mxf", "ts", "vob", "webm", "wmv",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    SetUp,
    /// The key was rejected, only the user can help.
    Key,
    Paused,
    Offline,
    Uploading,
    Idle,
}

#[derive(Clone, Debug, Serialize)]
pub struct FilmItem {
    pub id: i64,
    pub name: String,
    /// waiting, writing, uploading, safe or failed
    pub state: &'static str,
    /// 0 to 1, the real progress of the upload
    pub progress: f64,
    pub reason: Option<String>,
    pub video: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct LogItem {
    pub folder: String,
    pub count: u64,
    pub at: i64,
    pub files: Vec<i64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct FolderInfo {
    pub id: i64,
    pub name: String,
    pub path: String,
    pub safe: u64,
    pub total: u64,
    pub online_only: u64,
    pub available: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Problem {
    pub id: i64,
    pub name: String,
    pub path: String,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Snapshot {
    pub status: Status,
    /// missing, invalid or permission
    pub key_problem: Option<&'static str>,
    pub server: Option<String>,
    pub done: u64,
    pub total: u64,
    /// Still to come, including files that are being written.
    pub open: u64,
    pub failed: u64,
    pub eta: Option<u64>,
    pub next_try: Option<i64>,
    pub last_safe: Option<i64>,
    pub film: Vec<FilmItem>,
    /// Files some program still writes.
    pub writing: Vec<FilmItem>,
    pub log: Vec<LogItem>,
    pub folders: Vec<FolderInfo>,
}

#[derive(Default)]
pub(super) struct Cache {
    pub outdated: bool,
    at: Option<Instant>,
    log: Vec<LogItem>,
    folders: Vec<FolderInfo>,
}

/// Measures how fast we are sending.
#[derive(Default)]
pub(super) struct Meter {
    pub sent: u64,
    samples: VecDeque<u64>,
}

impl Meter {
    pub fn sample(&mut self) {
        if self.samples.len() > WINDOW {
            self.samples.pop_front();
        }
        self.samples.push_back(self.sent);
    }

    pub fn reset(&mut self) {
        *self = Meter::default();
    }

    /// Seconds for `bytes`, once there is enough to judge.
    fn eta(&self, bytes: u64) -> Option<u64> {
        let (first, last) = (self.samples.front()?, self.samples.back()?);
        let seconds = self.samples.len() as u64 - 1;
        let moved = last.saturating_sub(*first);
        (seconds >= 4 && moved > 0)
            .then(|| (u128::from(bytes) * u128::from(seconds) / u128::from(moved)) as u64)
    }
}

pub(super) fn display_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

pub fn is_video(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| VIDEO.contains(&e.to_ascii_lowercase().as_str()))
}

fn film_item(f: FileRow) -> FilmItem {
    FilmItem {
        id: f.id,
        name: display_name(&f.path),
        state: match f.state {
            State::Writing => "writing",
            State::Safe => "safe",
            State::Failed => "failed",
            _ => "waiting",
        },
        progress: if f.state == State::Safe { 1.0 } else { 0.0 },
        video: is_video(&f.path),
        reason: f.reason,
    }
}

impl Engine {
    pub fn snapshot(&self) -> Snapshot {
        let db = &self.0.db;
        let counts = logged(db.counts());
        let open = counts.waiting + counts.writing;

        let flights: Vec<FilmItem> = lock(&self.0.flights)
            .iter()
            .filter(|(_, f)| f.uploading)
            .map(|(id, f)| FilmItem {
                id: *id,
                name: display_name(&f.path),
                state: "uploading",
                // Full color is a promise: the last step belongs to the server's confirmation.
                progress: (f.progress.sent.load(Ordering::Relaxed) as f64 / f.size.max(1) as f64)
                    .min(0.9),
                reason: None,
                video: is_video(&f.path),
            })
            .collect();
        let under_way: u64 = lock(&self.0.flights)
            .values()
            .map(|f| f.progress.sent.load(Ordering::Relaxed))
            .sum();

        let mut waiting = logged(db.list(State::Waiting, FILM_WAITING + flights.len()));
        waiting.retain(|f| flights.iter().all(|x| x.id != f.id));
        waiting.truncate(FILM_WAITING);
        let done = logged(db.list(State::Safe, FILM_DONE));
        let last_safe = done.first().and_then(|f| f.safe_at);
        let writing: Vec<FilmItem> = logged(db.list(State::Writing, 3))
            .into_iter()
            .map(film_item)
            .collect();
        // Waiting on the left with the next one closest to the middle, done on the right.
        let film = waiting
            .into_iter()
            .rev()
            .map(film_item)
            .chain(flights)
            .chain(done.into_iter().map(film_item))
            .collect();

        let (log, folders) = self.overview();
        let c = lock(&self.0.connection);
        let offline = c.offline.filter(|o| o.attempt > 0);
        let status = if c.server.is_none() {
            Status::SetUp
        } else if c.key_problem.is_some() {
            Status::Key
        } else if c.paused {
            Status::Paused
        } else if offline.is_some() {
            Status::Offline
        } else if open > 0 {
            Status::Uploading
        } else {
            Status::Idle
        };
        let eta = (status == Status::Uploading)
            .then(|| {
                let left = counts.waiting_bytes.saturating_sub(under_way);
                lock(&self.0.meter).eta(left)
            })
            .flatten();
        Snapshot {
            status,
            key_problem: c.key_problem.map(|k| match k {
                KeyProblem::Missing => "missing",
                KeyProblem::Invalid => "invalid",
                KeyProblem::MayNotUpload => "permission",
            }),
            server: c.server.clone(),
            done: counts.done,
            total: counts.done + open,
            open,
            failed: counts.failed,
            eta,
            next_try: offline.map(|o| o.next_at),
            last_safe,
            film,
            writing,
            log,
            folders,
        }
    }

    fn overview(&self) -> (Vec<LogItem>, Vec<FolderInfo>) {
        let mut cache = lock(&self.0.cache);
        let fresh = cache.at.is_some_and(|t| t.elapsed() < CACHE_TIME);
        if !(fresh || cache.at.is_some() && !cache.outdated) {
            let db = &self.0.db;
            let mut counts = logged(db.folder_counts());
            let missing = lock(&self.0.missing);
            cache.folders = logged(db.folders())
                .into_iter()
                .map(|f| {
                    let n = counts.remove(&f.id).unwrap_or_default();
                    FolderInfo {
                        id: f.id,
                        name: display_name(&f.path),
                        path: f.path.to_string_lossy().into_owned(),
                        safe: n.safe,
                        total: n.total,
                        online_only: n.online_only,
                        available: !missing.contains(&f.id),
                    }
                })
                .collect();
            let name = |id| {
                let f = cache.folders.iter().find(|f: &&FolderInfo| f.id == id);
                f.map(|f| f.name.clone()).unwrap_or_default()
            };
            cache.log = logged(db.log(LOG))
                .into_iter()
                .map(|e| LogItem {
                    folder: name(e.folder_id),
                    count: e.count,
                    at: e.at,
                    files: e.files,
                })
                .collect();
            cache.at = Some(Instant::now());
            cache.outdated = false;
        }
        (cache.log.clone(), cache.folders.clone())
    }

    /// Files that need a decision.
    pub fn problems(&self) -> Vec<Problem> {
        logged(self.0.db.list(State::Failed, 200))
            .into_iter()
            .map(|f| Problem {
                id: f.id,
                name: display_name(&f.path),
                path: f.path.to_string_lossy().into_owned(),
                reason: f.reason.unwrap_or_default(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_left() {
        let mut m = Meter::default();
        for _ in 0..4 {
            m.sample();
            m.sent += 100;
        }
        assert_eq!(m.eta(1000), None, "too early to tell");
        m.sample();
        assert_eq!(m.eta(1000), Some(10));
        for _ in 0..50 {
            m.sample();
        }
        assert_eq!(m.eta(1000), None, "nothing moves");
    }
}
