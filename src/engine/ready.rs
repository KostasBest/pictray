//! Is a file complete, or is some program still writing it?
//!
//! A size that stopped changing proves nothing: copies stall, downloads pause. So a file has to pass
//! three checks before it is uploaded:
//!
//! 1. **Quiet**: nothing has touched it for a while. How long depends on 2.
//! 2. **Structure**: formats that carry their own length (JPEG, PNG, MP4, HEIC, ...) are walked to the
//!    end. A complete file needs little quiet time, a truncated one a lot.
//! 3. **No writer**: Windows lets us open it without sharing write access. That fails while any
//!    other program has it open for writing.
//!
//! The exclusive open comes last and is closed at once, so it cannot get in the way of a program that
//! opens the file again and again to append to it.

use std::fs::{File, OpenOptions};
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::time::Duration;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    FILE_BASIC_INFO, FILE_SHARE_DELETE, FILE_SHARE_READ, FileBasicInfo,
    GetFileInformationByHandleEx,
};

const ERROR_SHARING_VIOLATION: i32 = 32;
const ERROR_LOCK_VIOLATION: i32 = 33;
const ATTRIBUTE_OFFLINE: u32 = 0x1000;
const ATTRIBUTE_RECALL_ON_OPEN: u32 = 0x4_0000;
const ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
/// 100 ns ticks between 1601 (Windows) and 1970 (Unix).
const EPOCH_TICKS: i64 = 116_444_736_000_000_000;

/// What identifies one version of a file. Times are Windows ticks (100 ns since 1601).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub size: u64,
    pub modified: i64,
    /// Last change of data *or* metadata. Programs cannot set it back like the modified time.
    /// 0 where the file system has none (FAT, some network shares).
    pub changed: i64,
    pub created: i64,
}

/// The file only exists in the cloud (OneDrive and others). Reading it would download it.
pub fn is_online_only(attributes: u32) -> bool {
    attributes & (ATTRIBUTE_OFFLINE | ATTRIBUTE_RECALL_ON_OPEN | ATTRIBUTE_RECALL_ON_DATA_ACCESS)
        != 0
}

/// Reads size and times through a handle that shares everything, so nobody is disturbed.
pub fn stamp(path: &Path) -> io::Result<Stamp> {
    let file = File::open(path)?;
    let mut info = FILE_BASIC_INFO::default();
    unsafe {
        GetFileInformationByHandleEx(
            HANDLE(file.as_raw_handle()),
            FileBasicInfo,
            (&raw mut info).cast(),
            size_of::<FILE_BASIC_INFO>() as u32,
        )
    }
    .map_err(io::Error::from)?;
    Ok(Stamp {
        size: file.metadata()?.len(),
        modified: info.LastWriteTime,
        changed: info.ChangeTime,
        created: info.CreationTime,
    })
}

pub fn ticks_to_ms(ticks: i64) -> i64 {
    (ticks - EPOCH_TICKS) / 10_000
}

/// True if another program has the file open for writing (or locked it completely).
pub fn has_writer(path: &Path) -> io::Result<bool> {
    let result = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_DELETE.0)
        .open(path);
    match result {
        Ok(_) => Ok(false),
        Err(e) if is_in_use(&e) => Ok(true),
        Err(e) => Err(e),
    }
}

pub fn is_in_use(e: &io::Error) -> bool {
    matches!(
        e.raw_os_error(),
        Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)
    )
}

/// What the file's own structure says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Structure {
    /// Reaches its own end.
    Complete,
    /// The format does not tell, or we do not know it.
    Unknown,
    /// Ends too early.
    Truncated,
}

/// How long a file must be left alone before it counts as finished.
#[derive(Clone, Copy, Debug)]
pub struct Quiet {
    pub complete: Duration,
    pub unknown: Duration,
    /// Damaged files are uploaded too in the end: they may be all that is left of a photo.
    pub truncated: Duration,
}

impl Default for Quiet {
    fn default() -> Self {
        Quiet {
            complete: Duration::from_secs(2),
            unknown: Duration::from_secs(30),
            truncated: Duration::from_secs(600),
        }
    }
}

impl Quiet {
    /// `longest_gap` is the longest pause between two changes we have seen for this file. A copy that
    /// stalled for that long once will probably do it again.
    pub fn needed(&self, structure: Structure, longest_gap: Duration) -> Duration {
        match structure {
            Structure::Complete => self.complete.max(longest_gap.min(self.unknown)),
            Structure::Unknown => self.unknown.max((longest_gap * 3).min(self.truncated)),
            Structure::Truncated => self.truncated,
        }
    }
}

pub fn structure(path: &Path) -> io::Result<Structure> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut r = BufReader::with_capacity(64 * 1024, file);
    let result = match ext.as_str() {
        "jpg" | "jpeg" | "jpe" | "jfif" => jpeg(&mut r, len),
        "png" => png(&mut r, len),
        "mp4" | "m4v" | "mov" | "3gp" | "3gpp" | "heic" | "heif" | "hif" | "avif" | "cr3" => {
            iso_boxes(&mut r, len)
        }
        "webp" | "avi" => riff(&mut r, len),
        _ => Ok(Structure::Unknown),
    };
    match result {
        // The format promised more bytes than there are.
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(Structure::Truncated),
        other => other,
    }
}

fn bytes<const N: usize>(r: &mut impl Read) -> io::Result<[u8; N]> {
    let mut b = [0; N];
    r.read_exact(&mut b)?;
    Ok(b)
}

fn go_to(r: &mut impl Seek, pos: u64) -> io::Result<()> {
    r.seek(SeekFrom::Start(pos)).map(|_| ())
}

/// Not the format the extension promises. Zeros mean that space was reserved and the data is still to
/// come, anything else is simply something we cannot judge.
fn foreign(head: &[u8]) -> Structure {
    if head.iter().all(|b| *b == 0) {
        Structure::Truncated
    } else {
        Structure::Unknown
    }
}

fn jpeg(r: &mut (impl Read + Seek), len: u64) -> io::Result<Structure> {
    let head: [u8; 2] = bytes(r)?;
    if head != [0xff, 0xd8] {
        return Ok(foreign(&head));
    }
    loop {
        match next_marker(r)? {
            // End of image. Data behind it is common (motion photos), but has no known end.
            0xd9 => {
                return Ok(if r.stream_position()? == len {
                    Structure::Complete
                } else {
                    Structure::Unknown
                });
            }
            0x01 | 0xd0..=0xd7 => {}
            _ => {
                let size = u16::from_be_bytes(bytes(r)?);
                if size < 2 {
                    return Ok(Structure::Unknown);
                }
                let end = r.stream_position()? + u64::from(size) - 2;
                if end > len {
                    return Ok(Structure::Truncated);
                }
                // After a start of scan the compressed data follows. It runs to the next marker.
                go_to(r, end)?;
            }
        }
    }
}

/// Skips to the next marker. In compressed data `ff 00` is an escaped byte, not a marker.
fn next_marker(r: &mut impl Read) -> io::Result<u8> {
    let mut previous = 0;
    loop {
        let [b] = bytes(r)?;
        if previous == 0xff && b != 0 && b != 0xff {
            return Ok(b);
        }
        previous = b;
    }
}

fn png(r: &mut (impl Read + Seek), len: u64) -> io::Result<Structure> {
    let head: [u8; 8] = bytes(r)?;
    if head != *b"\x89PNG\r\n\x1a\n" {
        return Ok(foreign(&head));
    }
    loop {
        let size = u32::from_be_bytes(bytes(r)?);
        let kind: [u8; 4] = bytes(r)?;
        let end = r.stream_position()? + u64::from(size) + 4;
        if end > len || !kind.iter().all(u8::is_ascii_alphabetic) {
            return Ok(Structure::Truncated);
        }
        if &kind == b"IEND" {
            return Ok(Structure::Complete);
        }
        go_to(r, end)?;
    }
}

/// MP4, MOV, HEIC, AVIF, CR3: a chain of boxes, each with its length.
fn iso_boxes(r: &mut (impl Read + Seek), len: u64) -> io::Result<Structure> {
    let mut pos = 0u64;
    let (mut index, mut fragments) = (false, false);
    while pos < len {
        let mut size = u64::from(u32::from_be_bytes(bytes(r)?));
        let kind: [u8; 4] = bytes(r)?;
        let mut header = 8;
        if size == 1 {
            size = u64::from_be_bytes(bytes(r)?);
            header = 16;
        }
        if !kind.iter().all(|b| (0x20..0x7f).contains(b) || *b == 0xa9) {
            return Ok(if pos == 0 {
                foreign(&kind)
            } else {
                Structure::Truncated
            });
        }
        // 0 means "runs to the end of the file", wherever that will be.
        if size < header {
            return Ok(Structure::Unknown);
        }
        index |= matches!(&kind, b"moov" | b"meta");
        fragments |= &kind == b"moof";
        pos = pos.saturating_add(size);
        if pos > len {
            return Ok(Structure::Truncated);
        }
        go_to(r, pos)?;
    }
    Ok(match (index, fragments) {
        // A fragmented recording is valid after every fragment, so this proves nothing.
        (_, true) => Structure::Unknown,
        (true, false) => Structure::Complete,
        // Cameras write the index last.
        (false, false) => Structure::Truncated,
    })
}

fn riff(r: &mut (impl Read + Seek), len: u64) -> io::Result<Structure> {
    let mut pos = 0u64;
    while pos < len {
        let kind: [u8; 4] = bytes(r)?;
        if &kind != b"RIFF" {
            return Ok(if pos == 0 {
                foreign(&kind)
            } else {
                Structure::Unknown
            });
        }
        let size = u64::from(u32::from_le_bytes(bytes(r)?));
        if size == 0 {
            return Ok(Structure::Truncated);
        }
        // Some writers leave out the final padding byte.
        if pos + 8 + size > len {
            return Ok(Structure::Truncated);
        }
        pos += 8 + size + (size & 1);
        go_to(r, pos)?;
    }
    Ok(Structure::Complete)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    fn boxed(kind: &[u8; 4], body: usize) -> Vec<u8> {
        let mut v = (body as u32 + 8).to_be_bytes().to_vec();
        v.extend(kind);
        v.extend(vec![7; body]);
        v
    }

    type Check = fn(&mut Cursor<Vec<u8>>, u64) -> io::Result<Structure>;

    fn check(f: Check, data: &[u8]) -> Structure {
        match f(&mut Cursor::new(data.to_vec()), data.len() as u64) {
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Structure::Truncated,
            r => r.unwrap(),
        }
    }

    fn sample_jpeg() -> Vec<u8> {
        let img = image::RgbImage::from_fn(64, 64, |x, y| image::Rgb([x as u8, y as u8, 9]));
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
        out.into_inner()
    }

    #[test]
    fn every_truncation_of_a_jpeg_is_noticed() {
        let full = sample_jpeg();
        assert_eq!(check(jpeg, &full), Structure::Complete);
        for cut in 2..full.len() {
            assert_eq!(check(jpeg, &full[..cut]), Structure::Truncated, "{cut}");
        }
        let mut motion = full;
        motion.extend(b"trailing video");
        assert_eq!(check(jpeg, &motion), Structure::Unknown);
    }

    #[test]
    fn mp4_needs_all_boxes_and_an_index() {
        let mut v = boxed(b"ftyp", 16);
        assert_eq!(check(iso_boxes, &v), Structure::Truncated);
        v.extend(boxed(b"mdat", 500));
        assert_eq!(check(iso_boxes, &v), Structure::Truncated, "no index yet");
        v.extend(boxed(b"moov", 90));
        assert_eq!(check(iso_boxes, &v), Structure::Complete);
        assert_eq!(check(iso_boxes, &v[..v.len() - 1]), Structure::Truncated);
        v.extend(boxed(b"moof", 20));
        assert_eq!(check(iso_boxes, &v), Structure::Unknown, "may go on");
    }

    #[test]
    fn reserved_space_is_not_a_complete_file() {
        assert_eq!(check(iso_boxes, &[0; 4096]), Structure::Truncated);
        assert_eq!(check(jpeg, &[0; 4096]), Structure::Truncated);
        assert_eq!(check(png, &[0; 4096]), Structure::Truncated);
        // Data first, zeros behind it
        let mut v = boxed(b"ftyp", 16);
        v.extend([0; 100]);
        assert_eq!(check(iso_boxes, &v), Structure::Truncated);
    }

    #[test]
    fn riff_length_is_checked() {
        let mut v = b"RIFF".to_vec();
        v.extend(20u32.to_le_bytes());
        v.extend([1; 20]);
        assert_eq!(check(riff, &v), Structure::Complete);
        assert_eq!(check(riff, &v[..20]), Structure::Truncated);
    }

    #[test]
    fn garbage_is_unknown() {
        assert_eq!(check(jpeg, b"hello world"), Structure::Unknown);
        assert_eq!(check(iso_boxes, &[0xde; 64]), Structure::Unknown);
    }

    #[test]
    fn slow_copies_get_more_time() {
        let q = Quiet::default();
        let s = Duration::from_secs;
        assert_eq!(q.needed(Structure::Complete, s(0)), s(2));
        assert_eq!(q.needed(Structure::Complete, s(10)), s(10));
        assert_eq!(q.needed(Structure::Unknown, s(10)), s(30));
        assert_eq!(q.needed(Structure::Unknown, s(25)), s(75));
        assert_eq!(q.needed(Structure::Truncated, s(500)), s(600));
    }

    #[test]
    fn open_writer_is_detected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ä 写真.jpg");
        let mut f = File::create(&path).unwrap();
        f.write_all(b"x").unwrap();
        assert!(has_writer(&path).unwrap());
        drop(f);
        assert!(!has_writer(&path).unwrap());
        // A reader is no problem
        let _r = File::open(&path).unwrap();
        assert!(!has_writer(&path).unwrap());
    }
}
