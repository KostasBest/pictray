//! Walks watched folders. Reads only, and only what directory listings tell.

use super::db::Found;
use super::ready;
use std::collections::HashSet;
use std::fs::{self, Metadata};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

const HIDDEN: u32 = 0x2;
const SYSTEM: u32 = 0x4;

/// Extensions to upload until the server has told us its own list.
const DEFAULT_TYPES: &str = "3fr 3gp 3gpp ari arw avi avif bmp cap cin cr2 cr3 crw dcr dng erf fff \
flv gif heic heif hif iiq insp insv jfif jp2 jpe jpeg jpg jxl k25 kdc m2t m2ts m4v mkv mov mp4 mpe \
mpeg mpg mpo mrw mts mxf nef nrw orf ori pef png psd raf raw rw2 rwl sr2 srf srw svg tif tiff ts vob \
webm webp wmv x3f";

#[derive(Clone, Debug)]
pub struct Types(HashSet<String>);

impl Default for Types {
    fn default() -> Self {
        Types::new(DEFAULT_TYPES.split_whitespace().map(str::to_string))
    }
}

impl Types {
    pub fn new(list: impl IntoIterator<Item = String>) -> Types {
        Types(list.into_iter().collect())
    }

    pub fn includes(&self, path: &Path) -> bool {
        path.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| self.0.contains(&e.to_ascii_lowercase()))
    }
}

#[derive(Debug, Default)]
pub struct Scan {
    pub files: Vec<Found>,
    /// Folders that could not be read. What is missing below them may still exist.
    pub unreadable: Vec<PathBuf>,
}

fn is_hidden(name: &str, attributes: u32) -> bool {
    // Synology keeps its own thumbnails in @eaDir.
    attributes & (HIDDEN | SYSTEM) != 0 || name.starts_with('.') || name == "@eaDir"
}

fn found(path: &Path, meta: &Metadata) -> Option<Found> {
    Some(Found {
        // Names that are not valid Unicode cannot be stored or sent.
        path: path.to_str()?.to_string(),
        size: meta.file_size(),
        modified: meta.last_write_time() as i64,
        online_only: ready::is_online_only(meta.file_attributes()),
    })
}

/// Looks at one path that has changed.
pub fn look(path: &Path, types: &Types) -> Option<Found> {
    let name = path.file_name()?.to_str()?;
    let meta = fs::symlink_metadata(path).ok()?;
    (meta.is_file() && types.includes(path) && !is_hidden(name, meta.file_attributes()))
        .then(|| found(path, &meta))
        .flatten()
}

/// Is any folder between `root` and `path` hidden?
pub fn in_hidden_folder(root: &Path, path: &Path) -> bool {
    path.ancestors()
        .skip(1)
        .take_while(|p| *p != root && p.starts_with(root))
        .any(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            is_hidden(
                name,
                fs::symlink_metadata(p).map_or(0, |m| m.file_attributes()),
            )
        })
}

pub fn walk(root: &Path, types: &Types) -> Scan {
    let mut scan = Scan::default();
    let mut open = vec![root.to_path_buf()];
    while let Some(dir) = open.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            scan.unreadable.push(dir);
            continue;
        };
        for entry in entries {
            let Ok(entry) = entry else {
                scan.unreadable.push(dir.clone());
                break;
            };
            let Ok(meta) = entry.metadata() else { continue };
            let name = entry.file_name();
            if is_hidden(name.to_str().unwrap_or(""), meta.file_attributes()) {
                continue;
            }
            let path = entry.path();
            // Links could lead in circles or out of the folder the user chose.
            if meta.is_dir() {
                open.push(path);
            } else if meta.is_file() && types.includes(&path) {
                scan.files.extend(found(&path, &meta));
            }
        }
    }
    scan
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_media_in_subfolders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let sub = root.join("Österreich").join("旅行");
        fs::create_dir_all(&sub).unwrap();
        fs::create_dir_all(root.join(".thumbnails")).unwrap();
        for f in [
            "a.JPG",
            "b.txt",
            "noext",
            ".hidden.jpg",
            ".thumbnails/t.jpg",
        ] {
            fs::write(root.join(f), "x").unwrap();
        }
        fs::write(sub.join("ü.heic"), "xy").unwrap();
        let mut names: Vec<_> = walk(root, &Types::default())
            .files
            .into_iter()
            .map(|f| (Path::new(&f.path).file_name().unwrap().to_owned(), f.size))
            .collect();
        names.sort();
        assert_eq!(names, [("a.JPG".into(), 1), ("ü.heic".into(), 2)]);
        assert!(in_hidden_folder(root, &root.join(".thumbnails/t.jpg")));
        assert!(!in_hidden_folder(root, &sub.join("ü.heic")));
    }

    #[test]
    fn very_long_paths() {
        let dir = tempfile::tempdir().unwrap();
        let mut deep = dir.path().to_path_buf();
        while deep.as_os_str().len() < 300 {
            deep.push("a folder with a rather long name");
        }
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("x.jpg"), "x").unwrap();
        let scan = walk(dir.path(), &Types::default());
        assert_eq!(scan.files.len(), 1);
        assert!(look(Path::new(&scan.files[0].path), &Types::default()).is_some());
        assert!(ready::stamp(Path::new(&scan.files[0].path)).is_ok());
    }

    #[test]
    fn a_missing_folder_is_reported() {
        let scan = walk(Path::new(r"C:\does\not\exist"), &Types::default());
        assert_eq!(scan.unreadable.len(), 1);
    }
}
