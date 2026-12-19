//! Notices new photos: change notifications from Windows for speed, regular full scans for safety.

use super::db::{Folder, Found};
use super::scan::{self, Types};
use super::{Engine, lock, logged, now};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tokio::task::spawn_blocking;
use tokio::time::sleep;

/// Collect notifications for a moment, programs cause several per file.
const COLLECT: Duration = Duration::from_millis(250);
/// How often to look for a folder that has disappeared, for example on a USB drive.
const MISSING_CHECK: Duration = Duration::from_secs(10);

enum Change {
    Path(PathBuf),
    /// Too many changes at once, Windows dropped some.
    Lost,
}

pub(super) fn start(engine: &Engine, runtime: &Handle) {
    let (tx, rx) = mpsc::unbounded_channel();
    runtime.spawn(changes(engine.clone(), rx));
    runtime.spawn(scans(engine.clone(), tx));
}

fn watcher(tx: mpsc::UnboundedSender<Change>) -> notify::Result<RecommendedWatcher> {
    notify::recommended_watcher(move |event: notify::Result<Event>| {
        let changes = match event {
            Ok(e) if e.need_rescan() => vec![Change::Lost],
            Ok(e) if matches!(e.kind, EventKind::Access(_)) => return,
            Ok(e) => e.paths.into_iter().map(Change::Path).collect(),
            Err(_) => vec![Change::Lost],
        };
        for c in changes {
            let _ = tx.send(c);
        }
    })
}

// ---------------------------------------------------------------- full scans

async fn scans(engine: Engine, tx: mpsc::UnboundedSender<Change>) {
    let mut watcher = watcher(tx)
        .inspect_err(|e| log::error!("no change notifications: {e}"))
        .ok();
    let mut watched: HashMap<i64, PathBuf> = HashMap::new();
    loop {
        let folders = logged(engine.0.db.folders());
        let list = folders.clone();
        let reachable: HashSet<i64> = spawn_blocking(move || {
            let there = list.iter().filter(|f| f.path.is_dir());
            there.map(|f| f.id).collect()
        })
        .await
        .unwrap_or_default();

        if let Some(w) = &mut watcher {
            watched.retain(|id, path| {
                let keep = reachable.contains(id);
                if !keep {
                    let _ = w.unwatch(path);
                }
                keep
            });
            for f in folders.iter().filter(|f| reachable.contains(&f.id)) {
                if let Entry::Vacant(entry) = watched.entry(f.id) {
                    match w.watch(&f.path, RecursiveMode::Recursive) {
                        Ok(()) => {
                            entry.insert(f.path.clone());
                        }
                        Err(e) => log::warn!("watching {}: {e}", f.path.display()),
                    }
                }
            }
        }
        let missing: HashSet<i64> = folders
            .iter()
            .map(|f| f.id)
            .filter(|id| !reachable.contains(id))
            .collect();
        *lock(&engine.0.missing) = missing.clone();

        for folder in folders.into_iter().filter(|f| reachable.contains(&f.id)) {
            let e = engine.clone();
            let _ = spawn_blocking(move || compare(&e, &folder)).await;
        }
        engine.queue_changed();

        let pause = engine.0.config.scan_every;
        tokio::select! {
            () = engine.0.rescan.notified() => {}
            () = sleep(pause) => {}
            () = came_back(&engine, &missing), if !missing.is_empty() => {}
        }
    }
}

async fn came_back(engine: &Engine, missing: &HashSet<i64>) {
    loop {
        sleep(MISSING_CHECK).await;
        let mut folders = logged(engine.0.db.folders());
        folders.retain(|f| missing.contains(&f.id));
        let back = spawn_blocking(move || folders.iter().any(|f| f.path.is_dir())).await;
        if back.unwrap_or(false) {
            return;
        }
    }
}

/// Brings our list in line with what is in the folder.
fn compare(engine: &Engine, folder: &Folder) {
    let scan = scan::walk(&folder.path, &engine.types());
    let there: HashSet<&str> = scan.files.iter().map(|f| f.path.as_str()).collect();
    let gone: Vec<i64> = logged(engine.0.db.paths(folder.id))
        .into_iter()
        .filter(|(_, p)| !there.contains(p.as_str()))
        .filter(|(_, p)| !scan.unreadable.iter().any(|d| Path::new(p).starts_with(d)))
        .map(|(id, _)| id)
        .collect();
    // The drive may have been pulled out in the middle of the scan.
    if !gone.is_empty() && folder.path.is_dir() {
        logged(engine.0.db.forget(&gone));
    }
    report(engine, folder.id, &scan.files);
}

fn report(engine: &Engine, folder_id: i64, files: &[Found]) {
    // In portions, so that a first scan of a large library does not block the interface.
    for part in files.chunks(2000) {
        if logged(engine.0.db.found(folder_id, part, now())) {
            engine.0.work.notify_one();
        }
    }
    if !files.is_empty() {
        engine.queue_changed();
    }
}

// ---------------------------------------------------------------- notifications

async fn changes(engine: Engine, mut rx: mpsc::UnboundedReceiver<Change>) {
    while let Some(first) = rx.recv().await {
        sleep(COLLECT).await;
        let mut paths = BTreeSet::new();
        let mut lost = false;
        let mut next = Some(first);
        while let Some(change) = next {
            match change {
                Change::Path(p) => {
                    paths.insert(p);
                }
                Change::Lost => lost = true,
            }
            next = rx.try_recv().ok();
        }
        if lost {
            log::warn!("change notifications were lost, scanning everything");
            engine.0.rescan.notify_one();
        }
        let e = engine.clone();
        let _ = spawn_blocking(move || look_at(&e, paths)).await;
    }
}

fn look_at(engine: &Engine, paths: BTreeSet<PathBuf>) {
    let folders = logged(engine.0.db.folders());
    let types: Types = engine.types();
    let mut found: HashMap<i64, Vec<Found>> = HashMap::new();
    for path in paths {
        let Some(folder) = folders.iter().find(|f| path.starts_with(&f.path)) else {
            continue;
        };
        if path == folder.path || scan::in_hidden_folder(&folder.path, &path) {
            continue;
        }
        let list = found.entry(folder.id).or_default();
        if let Some(file) = scan::look(&path, &types) {
            list.push(file);
        } else if path.is_dir() {
            // Moved in as a whole: Windows only reports the folder itself.
            let hidden = scan::in_hidden_folder(&folder.path, &path.join("x"));
            if !hidden {
                list.extend(scan::walk(&path, &types).files);
            }
        } else if types.includes(&path)
            && !path.exists()
            && folder.path.is_dir()
            && let Some(text) = path.to_str()
        {
            logged(engine.0.db.forget_path(text));
            engine.queue_changed();
        }
    }
    for (folder, files) in found {
        report(engine, folder, &files);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renames_are_reported_with_the_new_path() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut w = watcher(tx).unwrap();
        w.watch(dir.path(), RecursiveMode::Recursive).unwrap();
        // The way browsers download
        std::fs::write(dir.path().join("a.jpg.part"), "x").unwrap();
        std::fs::rename(dir.path().join("a.jpg.part"), dir.path().join("a.jpg")).unwrap();
        let end = std::time::Instant::now() + Duration::from_secs(5);
        let mut got = false;
        while !got && std::time::Instant::now() < end {
            match rx.try_recv() {
                Ok(Change::Path(p)) => got = p.ends_with("a.jpg"),
                _ => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        assert!(got);
    }
}
