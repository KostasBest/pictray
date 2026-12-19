//! One file on its way to the server: read, hashed and checked while it is sent.

use super::api::hex;
use super::db::Sha1;
use super::ready::{self, Stamp};
use futures_util::stream;
use sha1::{Digest, Sha1 as Hasher};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tokio::io::AsyncReadExt;

const CHUNK: usize = 256 * 1024;
const SMALL_CHUNK: u64 = 16 * 1024;

pub fn hash(path: &Path) -> io::Result<Sha1> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Hasher::new();
    let mut buf = vec![0; CHUNK];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok(hasher.finalize().into());
        }
        hasher.update(&buf[..n]);
    }
}

/// ISO 8601 in UTC, as Immich wants it.
pub fn iso_time(ms: i64) -> String {
    let (days, ms_of_day) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    // Civil date from day count (Howard Hinnant's algorithm)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let s = ms_of_day / 1000;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        s / 3600,
        s / 60 % 60,
        s % 60,
        ms_of_day % 1000
    )
}

pub struct Form {
    pub boundary: String,
    head: Vec<u8>,
    tail: Vec<u8>,
    size: u64,
}

impl Form {
    pub fn new(path: &Path, stamp: &Stamp, sha1: &Sha1) -> Form {
        let boundary = format!("pictray-{}", hex(sha1));
        // Copying a file gives it a new creation time, so the older of the two is the better date.
        // Immich only uses it for photos without a date of their own.
        let created = iso_time(ready::ticks_to_ms(stamp.modified.min(stamp.created)));
        let modified = iso_time(ready::ticks_to_ms(stamp.modified));
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file")
            .replace('"', "%22");
        let mut head = String::new();
        for (key, value) in [
            ("fileCreatedAt", created.as_str()),
            ("fileModifiedAt", &modified),
            // Immich before version 3 insists on these.
            ("deviceAssetId", &hex(sha1)),
            ("deviceId", "pictray"),
            ("metadata", "[]"),
        ] {
            head += &format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{key}\"\r\n\r\n{value}\r\n"
            );
        }
        head += &format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"assetData\"; \
             filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        );
        Form {
            tail: format!("\r\n--{boundary}--\r\n").into_bytes(),
            head: head.into_bytes(),
            boundary,
            size: stamp.size,
        }
    }

    pub fn length(&self) -> u64 {
        self.head.len() as u64 + self.size + self.tail.len() as u64
    }
}

/// Shared between the running upload and the interface.
#[derive(Debug, Default)]
pub struct Progress {
    /// Bytes of the file handed to the network.
    pub sent: AtomicU64,
    /// The file was touched while it was being sent, so the upload was broken off.
    pub changed: AtomicBool,
}

struct Reader {
    file: tokio::fs::File,
    path: PathBuf,
    stamp: Stamp,
    sha1: Sha1,
    hasher: Hasher,
    read: u64,
    form: Form,
    progress: Arc<Progress>,
    started: bool,
}

/// The request body. The last piece is only handed out after the file has been checked once more: same
/// size, same times, same content as hashed, nobody writing to it. Otherwise the request breaks off
/// and the server throws away what it has received so far.
pub async fn body(
    path: &Path,
    stamp: Stamp,
    sha1: Sha1,
    form: Form,
    progress: Arc<Progress>,
) -> io::Result<reqwest::Body> {
    let reader = Reader {
        file: tokio::fs::File::open(path).await?,
        path: path.to_path_buf(),
        stamp,
        sha1,
        hasher: Hasher::new(),
        read: 0,
        form,
        progress,
        started: false,
    };
    Ok(reqwest::Body::wrap_stream(stream::try_unfold(
        Some(reader),
        |state| async move {
            let Some(mut r) = state else { return Ok(None) };
            match r.next().await {
                Ok((chunk, true)) => Ok(Some((chunk, None))),
                Ok((chunk, false)) => Ok(Some((chunk, Some(r)))),
                Err(e) => {
                    if e.kind() == io::ErrorKind::InvalidData {
                        r.progress.changed.store(true, Ordering::SeqCst);
                    }
                    Err(e)
                }
            }
        },
    )))
}

impl Reader {
    /// The next piece and whether it is the last one.
    async fn next(&mut self) -> io::Result<(Vec<u8>, bool)> {
        if !self.started {
            self.started = true;
            return Ok((std::mem::take(&mut self.form.head), false));
        }
        let left = self.stamp.size - self.read;
        // Small steps for small files, so that a photo develops smoothly.
        let step = (self.stamp.size / 50).clamp(SMALL_CHUNK, CHUNK as u64);
        let mut chunk = vec![0; step.min(left) as usize];
        self.file.read_exact(&mut chunk).await.map_err(|e| {
            if e.kind() == io::ErrorKind::UnexpectedEof {
                changed()
            } else {
                e
            }
        })?;
        self.hasher.update(&chunk);
        self.read += chunk.len() as u64;
        let last = self.read == self.stamp.size;
        if last {
            self.verify().await?;
            chunk.append(&mut self.form.tail);
        }
        self.progress.sent.store(self.read, Ordering::Relaxed);
        Ok((chunk, last))
    }

    async fn verify(&mut self) -> io::Result<()> {
        let hash: Sha1 = std::mem::take(&mut self.hasher).finalize().into();
        let path = self.path.clone();
        let (now, writer) = tokio::task::spawn_blocking(move || {
            Ok::<_, io::Error>((ready::stamp(&path)?, ready::has_writer(&path)?))
        })
        .await??;
        let same = now.size == self.stamp.size && now.modified == self.stamp.modified;
        if hash != self.sha1 || !same || writer {
            return Err(changed());
        }
        Ok(())
    }
}

fn changed() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "file changed during upload")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn times() {
        assert_eq!(iso_time(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso_time(1_582_979_696_789), "2020-02-29T12:34:56.789Z");
        assert_eq!(iso_time(-1), "1969-12-31T23:59:59.999Z");
        assert_eq!(iso_time(951_782_400_000), "2000-02-29T00:00:00.000Z");
    }

    async fn collect(mut r: Reader) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        loop {
            let (chunk, last) = r.next().await?;
            out.extend(chunk);
            if last {
                return Ok(out);
            }
        }
    }

    async fn reader(path: &Path) -> Reader {
        let stamp = ready::stamp(path).unwrap();
        let sha1 = hash(path).unwrap();
        Reader {
            file: tokio::fs::File::open(path).await.unwrap(),
            path: path.into(),
            form: Form::new(path, &stamp, &sha1),
            stamp,
            sha1,
            hasher: Hasher::new(),
            read: 0,
            progress: Arc::default(),
            started: false,
        }
    }

    #[tokio::test]
    async fn body_has_the_promised_length() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Grüße 写真.jpg");
        for size in [1, SMALL_CHUNK as usize, CHUNK, CHUNK * 2 + 7] {
            std::fs::write(&path, vec![5; size]).unwrap();
            let r = reader(&path).await;
            let promised = r.form.length();
            let body = collect(r).await.unwrap();
            assert_eq!(body.len() as u64, promised);
            let text = String::from_utf8_lossy(&body);
            assert!(text.contains("filename=\"Grüße 写真.jpg\""));
            assert!(text.ends_with("--\r\n"));
        }
    }

    #[tokio::test]
    async fn a_file_that_grows_is_never_finished() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mp4");
        std::fs::write(&path, vec![1; CHUNK * 2]).unwrap();
        let mut r = reader(&path).await;
        r.next().await.unwrap();
        r.next().await.unwrap();
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        f.write_all(b"more").unwrap();
        drop(f);
        let e = collect(r).await.unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidData);
    }

    #[tokio::test]
    async fn a_writer_that_appears_stops_the_upload() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mp4");
        std::fs::write(&path, vec![1; 100]).unwrap();
        let r = reader(&path).await;
        let _writer = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        assert!(collect(r).await.is_err());
    }
}
