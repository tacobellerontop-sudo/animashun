//! Wallpaper thumbnails from the Windows shell, the same ones Explorer
//! shows, so images and videos get a frame without us decoding anything.
//! A package's `preview` image is used when it has one. Loading happens
//! on one background thread, and results are cached for the session.

use eframe::egui;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject,
    GetDIBits, GetObjectW, HBITMAP, HGDIOBJ,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK};
use windows::core::HSTRING;

/// Longest side of a thumbnail, in pixels.
const SIZE_PX: i32 = 256;

enum State {
    Loading,
    Ready(egui::TextureHandle),
    None,
}

pub struct Thumbnails {
    cache: HashMap<PathBuf, State>,
    requests: Sender<PathBuf>,
    results: Receiver<(PathBuf, Option<egui::ColorImage>)>,
}

impl Thumbnails {
    pub fn new(ctx: &egui::Context) -> Self {
        let (requests, jobs) = channel::<PathBuf>();
        let (done, results) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            for path in jobs {
                let image = load(&path).ok();
                if done.send((path, image)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self { cache: HashMap::new(), requests, results }
    }

    /// The thumbnail for `path`, or `None` while it loads or if Windows
    /// has none (shaders, unknown formats).
    pub fn get(&mut self, ctx: &egui::Context, path: &Path) -> Option<&egui::TextureHandle> {
        while let Ok((p, image)) = self.results.try_recv() {
            let state = match image {
                Some(img) => State::Ready(ctx.load_texture(p.display().to_string(), img, egui::TextureOptions::LINEAR)),
                None => State::None,
            };
            self.cache.insert(p, state);
        }
        if !self.cache.contains_key(path) {
            self.cache.insert(path.to_owned(), State::Loading);
            let _ = self.requests.send(path.to_owned());
        }
        match self.cache.get(path) {
            Some(State::Ready(t)) => Some(t),
            _ => None,
        }
    }

    pub fn is_loading(&self, path: &Path) -> bool {
        matches!(self.cache.get(path), Some(State::Loading))
    }
}

fn load(path: &Path) -> windows::core::Result<egui::ColorImage> {
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None)?;
        let bitmap = factory.GetImage(SIZE { cx: SIZE_PX, cy: SIZE_PX }, SIIGBF_BIGGERSIZEOK)?;
        let result = to_image(bitmap);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        result.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))
    }
}

unsafe fn to_image(bitmap: HBITMAP) -> Option<egui::ColorImage> {
    unsafe {
        let mut info = BITMAP::default();
        if GetObjectW(HGDIOBJ(bitmap.0), size_of::<BITMAP>() as i32, Some((&mut info as *mut BITMAP).cast())) == 0 {
            return None;
        }
        let (w, h) = (info.bmWidth.max(1), info.bmHeight.abs().max(1));
        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        let dc = CreateCompatibleDC(None);
        let lines = GetDIBits(dc, bitmap, 0, h as u32, Some(pixels.as_mut_ptr().cast()), &mut bmi, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        if lines == 0 {
            return None;
        }
        // BGRA to RGBA. Thumbnails of opaque files often come with zero
        // alpha everywhere; treat that as fully opaque.
        let opaque = pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 0);
        for p in pixels.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
            if opaque {
                p[3] = 255;
            }
        }
        Some(egui::ColorImage::from_rgba_premultiplied([w as usize, h as usize], &pixels))
    }
}
