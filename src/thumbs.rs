//! Small pictures for the film strip and the flyout, made by Windows itself (the same ones Explorer
//! shows). That covers videos, HEIC and raw files without decoders of our own.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, PoisonError};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HBITMAP,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY,
};
use windows_core::HSTRING;

const WIDTH: i32 = 320;
const HEIGHT: i32 = 240;
const KEEP: usize = 64;

type Reply = Box<dyn FnOnce(Option<Vec<u8>>) + Send>;

/// One thread does all the work: the shell wants that, and it keeps the load low.
pub struct Thumbs {
    work: Sender<(PathBuf, Reply)>,
    cache: Mutex<VecDeque<(i64, Vec<u8>)>>,
}

impl Default for Thumbs {
    fn default() -> Self {
        let (work, jobs) = channel();
        std::thread::spawn(move || worker(&jobs));
        Thumbs {
            work,
            cache: Mutex::default(),
        }
    }
}

impl Thumbs {
    pub fn cached(&self, id: i64) -> Option<Vec<u8>> {
        let cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        cache.iter().find(|(i, _)| *i == id).map(|(_, b)| b.clone())
    }

    pub fn remember(&self, id: i64, jpeg: &[u8]) {
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        if cache.len() >= KEEP {
            cache.pop_front();
        }
        cache.push_back((id, jpeg.to_vec()));
    }

    /// No window is open anymore.
    pub fn clear(&self) {
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        *cache = VecDeque::new();
    }

    pub fn request(&self, path: PathBuf, reply: Reply) {
        if let Err(e) = self.work.send((path, reply)) {
            let (_, reply) = e.0;
            reply(None);
        }
    }
}

fn worker(jobs: &Receiver<(PathBuf, Reply)>) {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    for (path, reply) in jobs {
        reply(
            thumbnail(&path)
                .inspect_err(|e| log::debug!("no thumbnail for {}: {e}", path.display()))
                .ok(),
        );
    }
}

fn thumbnail(path: &Path) -> Result<Vec<u8>, String> {
    let text = |e: windows_core::Error| e.message();
    unsafe {
        let item: IShellItemImageFactory =
            SHCreateItemFromParsingName(&HSTRING::from(path), None).map_err(text)?;
        let size = SIZE {
            cx: WIDTH,
            cy: HEIGHT,
        };
        let bitmap = item
            .GetImage(size, SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK)
            .map_err(text)?;
        let result = encode(bitmap);
        let _ = DeleteObject(bitmap.into());
        result
    }
}

unsafe fn encode(bitmap: HBITMAP) -> Result<Vec<u8>, String> {
    let mut info = BITMAP::default();
    let read = unsafe {
        GetObjectW(
            bitmap.into(),
            size_of::<BITMAP>() as i32,
            Some((&raw mut info).cast()),
        )
    };
    let (w, h) = (info.bmWidth, info.bmHeight);
    if read == 0 || w <= 0 || h <= 0 {
        return Err("no bitmap".into());
    }
    let mut header = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // top row first
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = vec![0u8; w as usize * h as usize * 4];
    let lines = unsafe {
        let dc = CreateCompatibleDC(None);
        let lines = GetDIBits(
            dc,
            bitmap,
            0,
            h as u32,
            Some(pixels.as_mut_ptr().cast()),
            &raw mut header,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(dc);
        lines
    };
    if lines == 0 {
        return Err("no pixels".into());
    }
    let rgb: Vec<u8> = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[2], p[1], p[0]])
        .collect();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85)
        .encode(&rgb, w as u32, h as u32, image::ExtendedColorType::Rgb8)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_a_thumbnail() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("grün.jpg");
        image::RgbImage::from_pixel(800, 600, image::Rgb([0, 200, 0]))
            .save(&path)
            .unwrap();
        let (tx, rx) = channel();
        Thumbs::default().request(path, Box::new(move |r| tx.send(r).unwrap()));
        let jpeg = rx.recv().unwrap().expect("thumbnail");
        let image = image::load_from_memory(&jpeg).unwrap().to_rgb8();
        let p = image.get_pixel(image.width() / 2, image.height() / 2);
        assert!(p[1] > 150 && p[0] < 60, "{p:?}");
    }
}
