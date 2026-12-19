//! From the queue to the server: prepare files, upload them, deal with everything that goes wrong.

use super::api::{ApiError, Client};
use super::db::{FileRow, Sha1, State};
use super::ready::{self, Stamp, Structure};
use super::send::{self, Form, Progress};
use super::{Engine, Flight, Gate, KeyProblem, Offline, Seen, lock, logged, now};
use std::io::{self, ErrorKind};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, Prefix};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime};
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tokio::task::spawn_blocking;
use tokio::time::{interval, sleep};
use windows::Win32::Storage::FileSystem::GetDriveTypeW;
use windows_core::PCWSTR;

/// A long video must not hold up the photos behind it.
const UPLOADERS: usize = 2;
/// Files checked with one question to the server.
const BATCH: usize = 32;
const BATCH_BYTES: u64 = 64 << 20;
const BATCH_TIME: Duration = Duration::from_millis(800);
/// No progress for this long means that the connection is dead.
const STALL: Duration = Duration::from_secs(60);
/// After the last byte the server moves the file into place, which can take a while on a slow NAS.
const STALL_AT_END: Duration = Duration::from_secs(300);
const OFFLINE_DELAYS: [u64; 7] = [5, 10, 20, 40, 60, 120, 300];
const FAILED_DELAYS: [u64; 5] = [30, 120, 600, 3600, 6 * 3600];
/// So many tries before a file is reported as failed. It is still tried again later.
const QUIET_TRIES: u32 = 3;
const IN_USE_DELAY: Duration = Duration::from_secs(2);
const DRIVE_REMOTE: u32 = 4;
const DAY: Duration = Duration::from_secs(24 * 3600);

struct Job {
    row: FileRow,
    stamp: Stamp,
    sha1: Sha1,
}

/// What to do with a file that is due.
#[derive(Debug, PartialEq)]
enum Verdict {
    Ready(Stamp),
    Missing,
    OnlineOnly,
    /// Look again after this time.
    Wait {
        state: State,
        reason: Option<&'static str>,
        delay: Duration,
    },
    /// Will not get better by waiting.
    Useless(&'static str),
}

pub(super) fn start(engine: &Engine, runtime: &Handle) {
    let (tx, rx) = mpsc::channel(UPLOADERS);
    let rx = Arc::new(tokio::sync::Mutex::new(rx));
    runtime.spawn(prepare(engine.clone(), tx));
    for _ in 0..UPLOADERS {
        runtime.spawn(uploader(engine.clone(), rx.clone()));
    }
    runtime.spawn(reconnect(engine.clone()));
    runtime.spawn(notice_standby(engine.clone()));
    runtime.spawn(measure(engine.clone()));
}

// ---------------------------------------------------------------- prepare

async fn prepare(engine: Engine, jobs: mpsc::Sender<Job>) {
    let mut gate = engine.0.gate.subscribe();
    loop {
        if gate.wait_for(|g| *g == Gate::Open).await.is_err() {
            return;
        }
        let busy: Vec<i64> = lock(&engine.0.flights).keys().copied().collect();
        let due = logged(engine.0.db.due(now(), BATCH, &busy));
        if due.is_empty() {
            let next = logged(engine.0.db.next_due(&busy));
            let wait = next.map_or(60_000, |t| (t - now()).clamp(20, 60_000));
            tokio::select! {
                () = engine.0.work.notified() => {}
                () = sleep(Duration::from_millis(wait as u64)) => {}
                _ = gate.changed() => {}
            }
            continue;
        }
        let batch = examine(&engine, due).await;
        if batch.is_empty() {
            continue;
        }
        let Some(client) = engine.client() else {
            continue;
        };
        let sums: Vec<Sha1> = batch.iter().map(|j| j.sha1).collect();
        let there = match client.exists(&sums).await {
            Ok(v) => v,
            Err(e) => {
                trouble(&engine, &client, e, None).await;
                continue;
            }
        };
        if !engine.is_current(&client) {
            continue;
        }
        for (job, there) in batch.into_iter().zip(there) {
            if there {
                safe(&engine, job.row.id, &job.sha1);
                continue;
            }
            lock(&engine.0.flights).insert(
                job.row.id,
                Flight {
                    path: job.row.path.clone(),
                    size: job.stamp.size,
                    progress: Arc::default(),
                    uploading: false,
                },
            );
            if jobs.send(job).await.is_err() {
                return;
            }
        }
    }
}

/// Sorts out files that are not ready and takes the checksum of the others.
async fn examine(engine: &Engine, due: Vec<FileRow>) -> Vec<Job> {
    let started = Instant::now();
    let mut bytes = 0;
    let mut batch = Vec::new();
    for row in due {
        if started.elapsed() > BATCH_TIME || bytes > BATCH_BYTES {
            break;
        }
        let (e, r) = (engine.clone(), row.clone());
        let Ok(verdict) = spawn_blocking(move || inspect(&e, &r)).await else {
            log::error!("checking {} failed", row.path.display());
            continue;
        };
        let db = &engine.0.db;
        match verdict {
            Verdict::Ready(stamp) => {
                let Some(sha1) = checksum(engine, &row, &stamp).await else {
                    continue;
                };
                if logged(db.is_known(&sha1)) {
                    safe(engine, row.id, &sha1);
                } else {
                    bytes += stamp.size;
                    batch.push(Job { row, stamp, sha1 });
                }
                continue;
            }
            Verdict::Missing => {
                logged(db.forget(&[row.id]));
                lock(&engine.0.seen).remove(&row.id);
            }
            Verdict::OnlineOnly => {
                logged(db.postpone(row.id, State::OnlineOnly, None, 0, None));
            }
            Verdict::Wait {
                state,
                reason,
                delay,
            } => {
                let next = now() + delay.as_millis() as i64;
                logged(db.postpone(row.id, state, reason, row.attempts, Some(next)));
            }
            Verdict::Useless(reason) => {
                logged(db.postpone(row.id, State::Failed, Some(reason), row.attempts + 1, None));
            }
        }
        engine.queue_changed();
    }
    batch
}

/// The checksum of exactly the version that `stamp` describes, or `None` if it changed meanwhile.
async fn checksum(engine: &Engine, row: &FileRow, stamp: &Stamp) -> Option<Sha1> {
    let db = &engine.0.db;
    let unchanged = row.size == stamp.size && row.modified == stamp.modified;
    if let Some(sha1) = row.sha1.filter(|_| unchanged) {
        return Some(sha1);
    }
    let path = row.path.clone();
    let result =
        spawn_blocking(move || Ok::<_, io::Error>((send::hash(&path)?, ready::stamp(&path)?)))
            .await
            .unwrap_or_else(|e| Err(io::Error::other(e)));
    match result {
        Ok((sha1, after)) if after == *stamp => {
            logged(db.set_sha1(row.id, stamp.size, stamp.modified, &sha1));
            Some(sha1)
        }
        Ok((_, after)) => {
            logged(db.changed(row.id, after.size, after.modified, now() + 1000));
            engine.queue_changed();
            None
        }
        Err(e) => {
            log::warn!("reading {}: {e}", row.path.display());
            failed(engine, row, "read");
            None
        }
    }
}

fn inspect(engine: &Engine, row: &FileRow) -> Verdict {
    let path = row.path.as_path();
    let in_use = Verdict::Wait {
        state: State::Writing,
        reason: None,
        delay: IN_USE_DELAY,
    };
    let stamp = match std::fs::metadata(path) {
        Ok(m) if ready::is_online_only(m.file_attributes()) => return Verdict::OnlineOnly,
        Ok(_) => ready::stamp(path),
        Err(e) => Err(e),
    };
    let stamp = match stamp {
        Ok(s) => s,
        Err(e) if ready::is_in_use(&e) => return in_use,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            // An unplugged drive is not a deleted file.
            let folders = logged(engine.0.db.folders());
            let root = folders.iter().find(|f| f.id == row.folder_id);
            return if root.is_none_or(|f| f.path.is_dir()) {
                Verdict::Missing
            } else {
                Verdict::Wait {
                    state: State::Waiting,
                    reason: None,
                    delay: Duration::from_secs(30),
                }
            };
        }
        Err(e) => {
            log::warn!("opening {}: {e}", path.display());
            let denied = e.kind() == ErrorKind::PermissionDenied;
            return Verdict::Wait {
                state: State::Failed,
                reason: Some(if denied { "denied" } else { "read" }),
                delay: Duration::from_secs(3600),
            };
        }
    };

    let (idle, longest_gap) = observe(engine, row.id, path, stamp);
    let quiet = &engine.0.config.quiet;
    let not_yet = |needed: Duration| Verdict::Wait {
        // Two seconds are not worth a message.
        state: if needed > quiet.complete {
            State::Writing
        } else {
            State::Waiting
        },
        reason: None,
        delay: needed.saturating_sub(idle) + Duration::from_millis(30),
    };
    if idle < quiet.complete {
        return not_yet(quiet.complete.max(longest_gap.min(quiet.unknown)));
    }
    if stamp.size == 0 {
        return if idle < quiet.unknown {
            not_yet(quiet.unknown)
        } else {
            Verdict::Useless("empty")
        };
    }
    // Looking inside means reading the whole file. Not needed for one that has been there for long.
    if idle < quiet.truncated {
        let structure = match ready::structure(path) {
            Ok(s) => s,
            Err(e) if ready::is_in_use(&e) => return in_use,
            Err(_) => Structure::Unknown,
        };
        let needed = quiet.needed(structure, longest_gap);
        if idle < needed {
            return not_yet(needed);
        }
    }
    match ready::has_writer(path) {
        Ok(true) => in_use,
        _ => Verdict::Ready(stamp),
    }
}

/// How long has nobody touched the file, and what was the longest pause in between so far?
fn observe(engine: &Engine, id: i64, path: &Path, stamp: Stamp) -> (Duration, Duration) {
    // Times from another computer or from a card without change times are only good enough to
    // recognize old files.
    let exact = stamp.changed != 0 && !is_remote(path);
    let last = stamp.changed.max(stamp.modified).max(stamp.created);
    let by_clock = Duration::from_millis((now() - ready::ticks_to_ms(last)).max(0) as u64);

    let mut seen = lock(&engine.0.seen);
    let entry = seen.entry(id).or_insert_with(|| Seen {
        stamp,
        since: Instant::now(),
        longest_gap: Duration::ZERO,
    });
    if entry.stamp != stamp {
        let gap = if exact {
            let ticks = (stamp.changed - entry.stamp.changed).max(0) as u64;
            Duration::from_nanos(ticks.saturating_mul(100))
        } else {
            entry.since.elapsed()
        };
        // Longer than that is a new edit, not a slow copy.
        if gap < engine.0.config.quiet.truncated {
            entry.longest_gap = entry.longest_gap.max(gap);
        }
        entry.stamp = stamp;
        entry.since = Instant::now();
    }
    let idle = if exact || by_clock > DAY {
        by_clock
    } else {
        by_clock.min(entry.since.elapsed())
    };
    (idle, entry.longest_gap)
}

fn is_remote(path: &Path) -> bool {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    match prefix.kind() {
        Prefix::Disk(_) | Prefix::VerbatimDisk(_) => {
            let root: Vec<u16> = prefix
                .as_os_str()
                .encode_wide()
                .chain([u16::from(b'\\'), 0])
                .collect();
            unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) == DRIVE_REMOTE }
        }
        _ => true,
    }
}

// ---------------------------------------------------------------- upload

async fn uploader(engine: Engine, jobs: Arc<tokio::sync::Mutex<mpsc::Receiver<Job>>>) {
    loop {
        let Some(job) = jobs.lock().await.recv().await else {
            return;
        };
        if *engine.0.gate.borrow() == Gate::Open
            && let Some(client) = engine.client()
        {
            upload(&engine, &client, &job).await;
        }
        lock(&engine.0.flights).remove(&job.row.id);
        engine.0.work.notify_one();
        engine.queue_changed();
    }
}

enum Outcome {
    Answer(Result<(), ApiError>),
    Stopped,
}

async fn upload(engine: &Engine, client: &Arc<Client>, job: &Job) {
    let progress = {
        let mut flights = lock(&engine.0.flights);
        let Some(flight) = flights.get_mut(&job.row.id) else {
            return;
        };
        flight.uploading = true;
        flight.progress.clone()
    };
    engine.bump();

    let form = Form::new(&job.row.path, &job.stamp, &job.sha1);
    let (boundary, length) = (form.boundary.clone(), form.length());
    let body = send::body(&job.row.path, job.stamp, job.sha1, form, progress.clone()).await;
    let outcome = match body {
        Ok(body) => {
            let request = client.upload(&boundary, length, &job.sha1, body);
            supervise(engine, request, &progress, job.stamp.size).await
        }
        Err(e) => {
            log::warn!("opening {}: {e}", job.row.path.display());
            failed(engine, &job.row, "read");
            return;
        }
    };

    if progress.changed.load(Ordering::SeqCst) {
        log::info!("changed while uploading: {}", job.row.path.display());
        let (size, modified) = ready::stamp(&job.row.path)
            .map_or((job.row.size, job.row.modified), |s| (s.size, s.modified));
        logged(
            engine
                .0
                .db
                .changed(job.row.id, size, modified, now() + 1000),
        );
        return;
    }
    let result = match outcome {
        // Paused or offline: the file is still in the queue.
        Outcome::Stopped => return,
        Outcome::Answer(Ok(())) => client.exists(&[job.sha1]).await,
        Outcome::Answer(Err(e)) => Err(e),
    };
    if !engine.is_current(client) {
        return;
    }
    match result {
        Ok(there) if there == [true] => safe(engine, job.row.id, &job.sha1),
        // The server stored something, but not what we have here. It accepts files even if the
        // checksum in the request does not match, so this question is worth asking.
        Ok(_) => {
            log::error!("not confirmed by the server: {}", job.row.path.display());
            failed(engine, &job.row, "verify");
        }
        Err(e) => trouble(engine, client, e, Some(&job.row)).await,
    }
}

/// Runs an upload, but gives up if it stands still or must not go on.
async fn supervise(
    engine: &Engine,
    request: impl Future<Output = Result<(), ApiError>>,
    progress: &Progress,
    size: u64,
) -> Outcome {
    let mut request = std::pin::pin!(request);
    let mut gate = engine.0.gate.subscribe();
    let mut tick = interval(Duration::from_millis(100));
    let (mut last, mut moved) = (0, Instant::now());
    loop {
        tokio::select! {
            answer = &mut request => return Outcome::Answer(answer),
            _ = gate.wait_for(|g| *g == Gate::Closed) => return Outcome::Stopped,
            _ = tick.tick() => {
                let sent = progress.sent.load(Ordering::Relaxed);
                if sent != last {
                    lock(&engine.0.meter).sent += sent - last;
                    (last, moved) = (sent, Instant::now());
                    engine.bump();
                }
                let limit = if sent == size { STALL_AT_END } else { STALL };
                if moved.elapsed() > limit {
                    return Outcome::Answer(Err(ApiError::Unreachable("stalled".into())));
                }
            }
        }
    }
}

fn safe(engine: &Engine, id: i64, sha1: &Sha1) {
    logged(engine.0.db.mark_safe(id, sha1, now()));
    lock(&engine.0.seen).remove(&id);
    engine.queue_changed();
}

/// This file did not work out. Try again later, but not endlessly in a row.
fn failed(engine: &Engine, row: &FileRow, reason: &str) {
    let attempts = row.attempts + 1;
    let delay = match reason {
        // The server will not change its mind about these.
        "type" | "empty" => None,
        "too_large" | "quota" => Some(FAILED_DELAYS[4]),
        _ => Some(FAILED_DELAYS[(row.attempts as usize).min(FAILED_DELAYS.len() - 1)]),
    };
    let soon =
        attempts < QUIET_TRIES && !matches!(reason, "type" | "empty" | "too_large" | "quota");
    let state = if soon { State::Waiting } else { State::Failed };
    let next = delay.map(|s| now() + s as i64 * 1000);
    logged(
        engine
            .0
            .db
            .postpone(row.id, state, Some(reason), attempts, next),
    );
    engine.queue_changed();
}

fn refusal(status: u16, message: &str) -> &'static str {
    let m = message.to_ascii_lowercase();
    match status {
        413 => "too_large",
        _ if m.contains("quota") => "quota",
        400 if m.contains("unsupported file type") => "type",
        400 if m.contains("empty") => "empty",
        _ => "server",
    }
}

/// Finds out whether the key, the connection or just this one file is the problem.
async fn trouble(engine: &Engine, client: &Arc<Client>, e: ApiError, row: Option<&FileRow>) {
    log::warn!("server: {e}");
    // Meanwhile the user may have entered something new.
    if !engine.is_current(client) {
        return;
    }
    match (e, row) {
        (ApiError::KeyInvalid, _) => {
            engine.update_connection(|c| c.key_problem = Some(KeyProblem::Invalid));
        }
        (ApiError::KeyMayNotUpload, _) => {
            engine.update_connection(|c| c.key_problem = Some(KeyProblem::MayNotUpload));
        }
        (ApiError::Refused(status, message), Some(row)) => {
            failed(engine, row, refusal(status, &message));
        }
        (ApiError::Unreachable(_), Some(row)) if client.ping().await.is_ok() => {
            // The server is fine, so something about this file breaks the connection.
            failed(engine, row, "connection");
        }
        _ => go_offline(engine, 1),
    }
}

// ---------------------------------------------------------------- connection

fn go_offline(engine: &Engine, attempt: u32) {
    engine.update_connection(|c| {
        if attempt == 0 || c.offline.is_none() {
            let delay = if attempt == 0 { 0 } else { OFFLINE_DELAYS[0] };
            c.offline = Some(Offline {
                attempt,
                next_at: now() + delay as i64 * 1000,
            });
        }
    });
    engine.0.reconnect.notify_one();
}

/// While the server is away, ask for it with growing pauses.
async fn reconnect(engine: Engine) {
    // A first look at the server, also to learn which files it takes.
    engine.load_types();
    loop {
        let offline = lock(&engine.0.connection).offline;
        let Some(offline) = offline else {
            engine.0.reconnect.notified().await;
            continue;
        };
        let wait = offline.next_at - now();
        if wait > 0 {
            tokio::select! {
                () = sleep(Duration::from_millis(wait as u64)) => {}
                () = engine.0.reconnect.notified() => {}
            }
            continue;
        }
        let Some(client) = engine.client() else {
            engine.update_connection(|c| c.offline = None);
            continue;
        };
        let result = client.ping().await;
        if let Err(e) = &result {
            log::info!("still offline: {e}");
        }
        engine.update_connection(|c| {
            if result.is_ok() {
                c.offline = None;
            } else if let Some(o) = &mut c.offline {
                let delay = OFFLINE_DELAYS[(o.attempt as usize).min(OFFLINE_DELAYS.len() - 1)];
                o.attempt += 1;
                o.next_at = now() + delay as i64 * 1000;
            }
        });
        if result.is_ok() {
            engine.load_types();
        }
    }
}

/// After standby all connections are dead and folders may have changed.
async fn notice_standby(engine: Engine) {
    const TICK: Duration = Duration::from_secs(5);
    let mut last = SystemTime::now();
    loop {
        sleep(TICK).await;
        let gap = last.elapsed().unwrap_or_default();
        last = SystemTime::now();
        if gap > TICK * 4 {
            log::info!("back after {} s", gap.as_secs());
            if engine.client().is_some() {
                go_offline(&engine, 0);
            }
            engine.0.rescan.notify_one();
        }
    }
}

async fn measure(engine: Engine) {
    let mut tick = interval(Duration::from_secs(1));
    loop {
        tick.tick().await;
        lock(&engine.0.meter).sample();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusals() {
        assert_eq!(refusal(413, ""), "too_large");
        assert_eq!(refusal(400, "Quota has been exceeded!"), "quota");
        assert_eq!(refusal(400, "Unsupported file type a.txt"), "type");
        assert_eq!(refusal(500, "Internal server error"), "server");
    }

    struct Memory(std::sync::Mutex<Option<String>>);
    impl super::super::KeyStore for Memory {
        fn get(&self) -> Option<String> {
            self.0.lock().unwrap().clone()
        }
        fn set(&self, key: &str) -> Result<(), String> {
            *self.0.lock().unwrap() = Some(key.into());
            Ok(())
        }
    }

    /// Answers every request with the same JSON, after a pause.
    async fn fake_server(answer: &'static str, pause: Duration) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0; 4096];
                    let _ = socket.read(&mut buf).await;
                    sleep(pause).await;
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
                        answer.len()
                    );
                    let _ = socket.write_all((head + answer).as_bytes()).await;
                });
            }
        });
        address
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_answer_from_the_old_server_does_not_count_for_the_new_one() {
        const HAS_IT: &str = r#"{"results":[{"id":"0","action":"reject","reason":"duplicate"}]}"#;
        const NOTHING: &str = r#"{"results":[]}"#;
        let dir = tempfile::tempdir().unwrap();
        let photos = dir.path().join("photos");
        std::fs::create_dir(&photos).unwrap();
        std::fs::write(photos.join("a.gif"), "x").unwrap();
        let mut config = super::super::Config::new(
            dir.path().join("data"),
            Box::new(Memory(std::sync::Mutex::default())),
        );
        config.quiet.complete = Duration::from_millis(50);
        config.quiet.unknown = Duration::from_millis(50);
        let engine = Engine::start(config, &Handle::current()).unwrap();
        let old = fake_server(HAS_IT, Duration::from_millis(1500)).await;
        let new = fake_server(NOTHING, Duration::ZERO).await;
        engine.set_account(&old, Some("key"), false).unwrap();
        engine.add_folder(&photos).unwrap();
        sleep(Duration::from_millis(1200)).await; // the old server is still thinking
        assert_eq!(engine.snapshot().open, 1);
        engine.set_account(&new, None, false).unwrap();
        sleep(Duration::from_millis(1500)).await;
        assert_eq!(engine.snapshot().done, 0);
    }

    #[test]
    fn local_and_remote_paths() {
        assert!(!is_remote(Path::new(r"C:\Windows")));
        assert!(is_remote(Path::new(r"\\nas\photos\a.jpg")));
    }
}
