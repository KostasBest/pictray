//! The queue and everything Pictray remembers, in one SQLite file.
//!
//! Rows are only ever removed from this list. Nothing in here touches the files themselves.

use rusqlite::{Connection, OptionalExtension, Row, params};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

pub type Result<T> = rusqlite::Result<T>;
pub type Sha1 = [u8; 20];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i64)]
pub enum State {
    Waiting = 0,
    /// Some program is not done with it yet.
    Writing = 1,
    /// The server has confirmed it.
    Safe = 2,
    Failed = 3,
    /// Only in OneDrive or similar, not on this PC.
    OnlineOnly = 4,
    /// The user does not want this one.
    Skipped = 5,
}

impl State {
    fn from_i64(v: i64) -> State {
        match v {
            1 => State::Writing,
            2 => State::Safe,
            3 => State::Failed,
            4 => State::OnlineOnly,
            5 => State::Skipped,
            _ => State::Waiting,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Folder {
    pub id: i64,
    pub path: PathBuf,
}

#[derive(Clone, Debug)]
pub struct FileRow {
    pub id: i64,
    pub folder_id: i64,
    pub path: PathBuf,
    pub size: u64,
    pub modified: i64,
    pub sha1: Option<Sha1>,
    pub state: State,
    pub reason: Option<String>,
    pub attempts: u32,
    pub safe_at: Option<i64>,
}

/// A file as the folder scan found it.
#[derive(Clone, Debug)]
pub struct Found {
    pub path: String,
    pub size: u64,
    pub modified: i64,
    pub online_only: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Counts {
    pub waiting: u64,
    pub writing: u64,
    pub failed: u64,
    pub waiting_bytes: u64,
    /// Confirmed since the current batch began.
    pub done: u64,
}

#[derive(Clone, Debug, Default)]
pub struct FolderCounts {
    pub safe: u64,
    /// Everything that should get to the server.
    pub total: u64,
    pub online_only: u64,
}

#[derive(Clone, Debug)]
pub struct LogEntry {
    pub folder_id: i64,
    pub count: u64,
    pub at: i64,
    pub files: Vec<i64>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum AddFolder {
    Added(i64),
    /// Already watched, directly or through a parent folder.
    Covered,
}

pub struct Db(Mutex<Connection>);

const COLUMNS: &str = "id, folder_id, path, size, modified, sha1, state, reason, attempts, safe_at";

const SCHEMA: &str = "
CREATE TABLE folders(
  id INTEGER PRIMARY KEY,
  path TEXT NOT NULL UNIQUE COLLATE NOCASE
);
CREATE TABLE files(
  id INTEGER PRIMARY KEY,
  folder_id INTEGER NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
  path TEXT NOT NULL UNIQUE,
  size INTEGER NOT NULL,
  modified INTEGER NOT NULL,
  sha1 BLOB,
  state INTEGER NOT NULL DEFAULT 0,
  reason TEXT,
  attempts INTEGER NOT NULL DEFAULT 0,
  next_try INTEGER,
  safe_at INTEGER,
  batch INTEGER
);
CREATE INDEX files_state ON files(state, size);
CREATE INDEX files_due ON files(state, next_try);
CREATE INDEX files_safe ON files(safe_at) WHERE state = 2;
CREATE INDEX files_folder ON files(folder_id, state);
-- Every checksum the server has ever confirmed. A photo deleted on the server stays deleted, even if
-- its file is renamed on this PC.
CREATE TABLE known(sha1 BLOB PRIMARY KEY) WITHOUT ROWID;
CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
PRAGMA user_version = 1;
";

fn file_row(r: &Row) -> Result<FileRow> {
    Ok(FileRow {
        id: r.get(0)?,
        folder_id: r.get(1)?,
        path: PathBuf::from(r.get::<_, String>(2)?),
        size: r.get::<_, i64>(3)? as u64,
        modified: r.get(4)?,
        sha1: r.get::<_, Option<Sha1>>(5)?,
        state: State::from_i64(r.get(6)?),
        reason: r.get(7)?,
        attempts: r.get(8)?,
        safe_at: r.get(9)?,
    })
}

/// Is `child` inside `parent` (or the same)? Windows ignores case.
pub fn is_inside(child: &str, parent: &str) -> bool {
    let norm = |s: &str| s.trim_end_matches('\\').to_lowercase();
    let (c, p) = (norm(child), norm(parent));
    c == p
        || c.strip_prefix(&p)
            .is_some_and(|rest| rest.starts_with('\\'))
}

impl Db {
    pub fn open(path: &Path) -> Result<Db> {
        Self::init(Connection::open(path)?)
    }

    fn init(conn: Connection) -> Result<Db> {
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", true)?;
        conn.pragma_update(None, "cache_size", -1024)?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version == 0 {
            conn.execute_batch(&format!("BEGIN;{SCHEMA}COMMIT;"))?;
        }
        Ok(Db(Mutex::new(conn)))
    }

    fn conn(&self) -> MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    // ------------------------------------------------------------ settings

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        self.conn()
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()
    }

    pub fn set_setting(&self, key: &str, value: Option<&str>) -> Result<()> {
        let conn = self.conn();
        match value {
            Some(v) => conn.execute(
                "INSERT INTO settings(key, value) VALUES(?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [key, v],
            )?,
            None => conn.execute("DELETE FROM settings WHERE key = ?1", [key])?,
        };
        Ok(())
    }

    // ------------------------------------------------------------ folders

    pub fn folders(&self) -> Result<Vec<Folder>> {
        self.conn()
            .prepare_cached("SELECT id, path FROM folders ORDER BY id")?
            .query_map([], |r| {
                Ok(Folder {
                    id: r.get(0)?,
                    path: PathBuf::from(r.get::<_, String>(1)?),
                })
            })?
            .collect()
    }

    pub fn add_folder(&self, path: &str) -> Result<AddFolder> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let existing: Vec<(i64, String)> = tx
            .prepare("SELECT id, path FROM folders")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_>>()?;
        if existing.iter().any(|(_, p)| is_inside(path, p)) {
            return Ok(AddFolder::Covered);
        }
        tx.execute("INSERT INTO folders(path) VALUES(?1)", [path])?;
        let id = tx.last_insert_rowid();
        // The new folder contains ones we already watch: take over their files.
        for (child, _) in existing.iter().filter(|(_, p)| is_inside(p, path)) {
            tx.execute(
                "UPDATE files SET folder_id = ?1 WHERE folder_id = ?2",
                [id, *child],
            )?;
            tx.execute("DELETE FROM folders WHERE id = ?1", [child])?;
        }
        tx.commit()?;
        Ok(AddFolder::Added(id))
    }

    /// Stops watching. Only forgets our list, the files and their copies on the server stay.
    pub fn remove_folder(&self, id: i64) -> Result<()> {
        self.conn()
            .execute("DELETE FROM folders WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn folder_counts(&self) -> Result<HashMap<i64, FolderCounts>> {
        self.conn()
            .prepare_cached(
                "SELECT folder_id, SUM(state = 2), SUM(state IN (0, 1, 2, 3)), SUM(state = 4)
                 FROM files GROUP BY folder_id",
            )?
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    FolderCounts {
                        safe: r.get::<_, i64>(1)? as u64,
                        total: r.get::<_, i64>(2)? as u64,
                        online_only: r.get::<_, i64>(3)? as u64,
                    },
                ))
            })?
            .collect()
    }

    // ------------------------------------------------------------ queue

    /// Adds new files and notices which known ones have changed. Returns true if there is work to do.
    pub fn found(&self, folder_id: i64, files: &[Found], now: i64) -> Result<bool> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let mut news = false;
        let open: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM files WHERE state IN (0, 1))",
            [],
            |r| r.get(0),
        )?;
        for f in files {
            let state = if f.online_only {
                State::OnlineOnly
            } else {
                State::Waiting
            };
            let row: Option<(i64, i64, i64, i64)> = tx
                .prepare_cached("SELECT id, size, modified, state FROM files WHERE path = ?1")?
                .query_row([&f.path], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })
                .optional()?;
            if let Some((id, size, modified, old)) = row {
                let same = size == f.size as i64 && modified == f.modified;
                let old = State::from_i64(old);
                // A safe file may move to the cloud, that changes nothing.
                let came_back = old == State::OnlineOnly && !f.online_only;
                let went_away =
                    f.online_only && matches!(old, State::Waiting | State::Writing | State::Failed);
                if same && !came_back && !went_away {
                    continue;
                }
                tx.prepare_cached(
                    "UPDATE files SET size = ?2, modified = ?3, state = ?4, next_try = ?5,
                     sha1 = NULL, reason = NULL, attempts = 0, safe_at = NULL WHERE id = ?1",
                )?
                .execute(params![
                    id,
                    f.size as i64,
                    f.modified,
                    state as i64,
                    now
                ])?;
            } else {
                tx.prepare_cached(
                    "INSERT INTO files(folder_id, path, size, modified, state, next_try)
                     VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
                )?
                .execute(params![
                    folder_id,
                    f.path,
                    f.size as i64,
                    f.modified,
                    state as i64,
                    now
                ])?;
            }
            news |= state == State::Waiting;
        }
        if news && !open {
            start_batch(&tx, now)?;
        }
        tx.commit()?;
        Ok(news)
    }

    /// Paths we know in a folder, to find the ones that are gone.
    pub fn paths(&self, folder_id: i64) -> Result<Vec<(i64, String)>> {
        self.conn()
            .prepare_cached("SELECT id, path FROM files WHERE folder_id = ?1")?
            .query_map([folder_id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
    }

    /// Files that no longer exist on this PC leave the list. Their copies on the server stay.
    pub fn forget(&self, ids: &[i64]) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        for id in ids {
            tx.prepare_cached("DELETE FROM files WHERE id = ?1")?
                .execute([id])?;
        }
        tx.commit()
    }

    pub fn forget_path(&self, path: &str) -> Result<()> {
        self.conn()
            .execute("DELETE FROM files WHERE path = ?1", [path])?;
        Ok(())
    }

    /// The next files that may be tried now, oldest first.
    pub fn due(&self, now: i64, limit: usize, skip: &[i64]) -> Result<Vec<FileRow>> {
        let conn = self.conn();
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM files
             WHERE state IN (0, 1, 3) AND next_try <= ?1 ORDER BY id LIMIT ?2"
        ))?;
        let rows = stmt.query_map(params![now, (limit + skip.len()) as i64], file_row)?;
        rows.filter(|r| !matches!(r, Ok(f) if skip.contains(&f.id)))
            .take(limit)
            .collect()
    }

    /// When the next file becomes due (ms since 1970).
    pub fn next_due(&self, skip: &[i64]) -> Result<Option<i64>> {
        let conn = self.conn();
        let rows: Vec<(i64, i64)> = conn
            .prepare_cached(
                "SELECT id, next_try FROM files WHERE state IN (0, 1, 3) AND next_try IS NOT NULL
                 ORDER BY next_try LIMIT ?1",
            )?
            .query_map([skip.len() as i64 + 1], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_>>()?;
        Ok(rows
            .into_iter()
            .find(|(id, _)| !skip.contains(id))
            .map(|(_, t)| t))
    }

    pub fn set_sha1(&self, id: i64, size: u64, modified: i64, sha1: &Sha1) -> Result<()> {
        self.conn().execute(
            "UPDATE files SET sha1 = ?2, size = ?3, modified = ?4, state = 0 WHERE id = ?1",
            params![id, sha1, size as i64, modified],
        )?;
        Ok(())
    }

    pub fn is_known(&self, sha1: &Sha1) -> Result<bool> {
        self.conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM known WHERE sha1 = ?1)",
            [sha1],
            |r| r.get(0),
        )
    }

    /// The server has confirmed this checksum.
    pub fn mark_safe(&self, id: i64, sha1: &Sha1, now: i64) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        // Only if the row still describes the version that was uploaded.
        tx.execute(
            "UPDATE files SET state = 2, safe_at = ?3, reason = NULL, next_try = NULL, attempts = 0,
             batch = (SELECT CAST(value AS INTEGER) FROM settings WHERE key = 'batch')
             WHERE id = ?1 AND sha1 = ?2",
            params![id, sha1, now],
        )?;
        tx.execute("INSERT OR IGNORE INTO known(sha1) VALUES(?1)", [sha1])?;
        tx.commit()
    }

    /// Not yet: try again at `next_try`, or never on its own if that is `None`.
    pub fn postpone(
        &self,
        id: i64,
        state: State,
        reason: Option<&str>,
        attempts: u32,
        next_try: Option<i64>,
    ) -> Result<()> {
        self.conn().execute(
            "UPDATE files SET state = ?2, reason = ?3, attempts = ?4, next_try = ?5 WHERE id = ?1",
            params![id, state as i64, reason, attempts, next_try],
        )?;
        Ok(())
    }

    /// The content changed since we last looked: the old checksum is worthless.
    pub fn changed(&self, id: i64, size: u64, modified: i64, next_try: i64) -> Result<()> {
        self.conn().execute(
            "UPDATE files SET size = ?2, modified = ?3, sha1 = NULL, state = 1, next_try = ?4
             WHERE id = ?1",
            params![id, size as i64, modified, next_try],
        )?;
        Ok(())
    }

    /// Failed files (one or all) may be tried again now.
    pub fn retry(&self, id: Option<i64>, now: i64) -> Result<()> {
        self.conn().execute(
            "UPDATE files SET state = 0, next_try = ?1, attempts = 0, reason = NULL
             WHERE state = 3 AND (?2 IS NULL OR id = ?2)",
            params![now, id],
        )?;
        Ok(())
    }

    pub fn skip(&self, id: i64) -> Result<()> {
        self.conn().execute(
            "UPDATE files SET state = 5, next_try = NULL WHERE id = ?1 AND state = 3",
            [id],
        )?;
        Ok(())
    }

    /// Another server knows nothing of what the old one confirmed.
    pub fn reset_for_new_server(&self, now: i64) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM known", [])?;
        tx.execute(
            "UPDATE files SET state = 0, next_try = ?1, attempts = 0, reason = NULL, safe_at = NULL
             WHERE state IN (0, 1, 2, 3)",
            [now],
        )?;
        start_batch(&tx, now)?;
        tx.commit()
    }

    // ------------------------------------------------------------ for the interface

    pub fn counts(&self) -> Result<Counts> {
        let conn = self.conn();
        let mut c = Counts::default();
        let mut stmt = conn.prepare_cached(
            "SELECT state, COUNT(*), SUM(size) FROM files WHERE state IN (0, 1, 3) GROUP BY state",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let (n, bytes) = (r.get::<_, i64>(1)? as u64, r.get::<_, i64>(2)? as u64);
            match State::from_i64(r.get(0)?) {
                State::Waiting => {
                    c.waiting = n;
                    c.waiting_bytes = bytes;
                }
                State::Writing => c.writing = n,
                _ => c.failed = n,
            }
        }
        c.done = conn
            .prepare_cached(
                "SELECT COUNT(*) FROM files WHERE state = 2 AND safe_at >=
                 COALESCE((SELECT CAST(value AS INTEGER) FROM settings WHERE key = 'batch'), 0)",
            )?
            .query_row([], |r| r.get::<_, i64>(0))? as u64;
        Ok(c)
    }

    pub fn list(&self, state: State, limit: usize) -> Result<Vec<FileRow>> {
        let order = match state {
            State::Safe => "safe_at DESC, id DESC",
            _ => "id",
        };
        self.conn()
            .prepare_cached(&format!(
                "SELECT {COLUMNS} FROM files WHERE state = {} ORDER BY {order} LIMIT ?1",
                state as i64
            ))?
            .query_map([limit as i64], file_row)?
            .collect()
    }

    pub fn file(&self, id: i64) -> Result<Option<FileRow>> {
        self.conn()
            .prepare_cached(&format!("SELECT {COLUMNS} FROM files WHERE id = ?1"))?
            .query_row([id], file_row)
            .optional()
    }

    /// "14 photos from Camera import", newest first.
    pub fn log(&self, limit: usize) -> Result<Vec<LogEntry>> {
        let conn = self.conn();
        let groups: Vec<(i64, Option<i64>, i64, i64)> = conn
            .prepare_cached(
                "SELECT folder_id, batch, COUNT(*), MAX(safe_at) FROM files WHERE state = 2
                 GROUP BY batch, folder_id ORDER BY MAX(safe_at) DESC LIMIT ?1",
            )?
            .query_map([limit as i64], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<Result<_>>()?;
        let mut newest = conn.prepare_cached(
            "SELECT id FROM files WHERE state = 2 AND folder_id = ?1 AND batch IS ?2
             ORDER BY safe_at DESC LIMIT 5",
        )?;
        groups
            .into_iter()
            .map(|(folder_id, batch, count, at)| {
                Ok(LogEntry {
                    folder_id,
                    count: count as u64,
                    at,
                    files: newest
                        .query_map(params![folder_id, batch], |r| r.get(0))?
                        .collect::<Result<_>>()?,
                })
            })
            .collect()
    }
}

fn start_batch(conn: &Connection, now: i64) -> Result<()> {
    conn.execute(
        "INSERT INTO settings(key, value) VALUES('batch', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [now.to_string()],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Db {
        Db::init(Connection::open_in_memory().unwrap()).unwrap()
    }

    fn f(path: &str, size: u64) -> Found {
        Found {
            path: path.into(),
            size,
            modified: 5,
            online_only: false,
        }
    }

    fn folder(db: &Db, path: &str) -> i64 {
        match db.add_folder(path).unwrap() {
            AddFolder::Added(id) => id,
            AddFolder::Covered => panic!("covered"),
        }
    }

    #[test]
    fn safe_files_stay_safe_until_they_change() {
        let db = db();
        let dir = folder(&db, r"C:\a");
        assert!(db.found(dir, &[f(r"C:\a\1.jpg", 10)], 100).unwrap());
        let id = db.due(100, 9, &[]).unwrap()[0].id;
        db.set_sha1(id, 10, 5, &[1; 20]).unwrap();
        db.mark_safe(id, &[1; 20], 200).unwrap();
        assert!(!db.found(dir, &[f(r"C:\a\1.jpg", 10)], 300).unwrap());
        assert!(db.due(999, 9, &[]).unwrap().is_empty());
        assert!(db.is_known(&[1; 20]).unwrap());
        // A new version is a new photo
        assert!(db.found(dir, &[f(r"C:\a\1.jpg", 11)], 400).unwrap());
        assert_eq!(db.due(400, 9, &[]).unwrap()[0].sha1, None);
    }

    #[test]
    fn confirmation_of_an_old_version_does_not_count() {
        let db = db();
        let dir = folder(&db, r"C:\a");
        db.found(dir, &[f(r"C:\a\1.jpg", 10)], 1).unwrap();
        let id = db.due(1, 9, &[]).unwrap()[0].id;
        db.set_sha1(id, 10, 5, &[1; 20]).unwrap();
        db.found(dir, &[f(r"C:\a\1.jpg", 20)], 2).unwrap();
        db.mark_safe(id, &[1; 20], 3).unwrap();
        assert_eq!(db.file(id).unwrap().unwrap().state, State::Waiting);
    }

    #[test]
    fn nested_folders() {
        let db = db();
        let child = folder(&db, r"C:\Photos\Import");
        db.found(child, &[f(r"C:\Photos\Import\1.jpg", 1)], 1)
            .unwrap();
        assert_eq!(
            db.add_folder(r"c:\photos\import\2024").unwrap(),
            AddFolder::Covered
        );
        folder(&db, r"C:\Photos2");
        let parent = folder(&db, r"C:\Photos");
        assert_eq!(db.folders().unwrap().len(), 2);
        assert_eq!(db.list(State::Waiting, 9).unwrap()[0].folder_id, parent);
        assert!(is_inside(r"D:\x", r"D:\"));
    }

    #[test]
    fn batch_counts() {
        let db = db();
        let dir = folder(&db, r"C:\a");
        db.found(dir, &[f("1", 1), f("2", 1)], 100).unwrap();
        db.set_sha1(1, 1, 5, &[2; 20]).unwrap();
        db.mark_safe(1, &[2; 20], 150).unwrap();
        // Joins the running batch
        db.found(dir, &[f("3", 1)], 160).unwrap();
        let c = db.counts().unwrap();
        assert_eq!((c.done, c.waiting), (1, 2));
        assert_eq!(db.log(4).unwrap()[0].count, 1);
    }

    #[test]
    fn removing_a_folder_keeps_checksums() {
        let db = db();
        let dir = folder(&db, r"C:\a");
        db.found(dir, &[f("1", 1)], 1).unwrap();
        db.set_sha1(1, 1, 5, &[3; 20]).unwrap();
        db.mark_safe(1, &[3; 20], 2).unwrap();
        db.remove_folder(dir).unwrap();
        assert!(db.list(State::Safe, 9).unwrap().is_empty());
        assert!(db.is_known(&[3; 20]).unwrap());
    }

    #[test]
    fn failed_files_wait_for_their_time() {
        let db = db();
        let dir = folder(&db, r"C:\a");
        db.found(dir, &[f("1", 1), f("2", 1)], 1).unwrap();
        db.postpone(1, State::Failed, Some("server"), 3, Some(500))
            .unwrap();
        db.postpone(2, State::Failed, Some("type"), 1, None)
            .unwrap();
        assert!(db.due(499, 9, &[]).unwrap().is_empty());
        assert_eq!(db.next_due(&[]).unwrap(), Some(500));
        assert_eq!(db.due(500, 9, &[]).unwrap().len(), 1);
        db.retry(None, 2).unwrap();
        assert_eq!(db.due(2, 9, &[]).unwrap().len(), 2);
    }
}
