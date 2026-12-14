//! One render thread per monitor.
//!
//! The thread blocks in `recv()` between commands, so an idle monitor
//! costs no CPU. A still image is decoded, scaled to the monitor once,
//! presented once, and the pixels are freed.

use crate::log;
use animashun_core::manifest::{Wallpaper, WallpaperKind};
use animashun_core::policy::Playback;
use animashun_platform_win::SendHwnd;
use animashun_render_d3d11::{Presenter, Size};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;

/// Shown when there is no wallpaper or it can't be drawn.
const FALLBACK_COLOR: [f32; 4] = [0.04, 0.04, 0.06, 1.0];

pub enum Command {
    Show(Option<Wallpaper>),
    Playback(Playback),
    Stop,
}

pub struct Worker {
    tx: Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    pub fn spawn(name: &str, hwnd: SendHwnd, size: Size) -> Self {
        let (tx, rx) = channel();
        let thread = std::thread::Builder::new()
            .name(format!("render {name}"))
            .stack_size(256 * 1024)
            .spawn(move || run(hwnd, size, rx))
            .expect("spawn render thread");
        Self { tx, thread: Some(thread) }
    }

    pub fn send(&self, cmd: Command) {
        let _ = self.tx.send(cmd);
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Stop);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(hwnd: SendHwnd, size: Size, rx: Receiver<Command>) {
    let mut presenter: Option<Presenter> = None;
    while let Ok(cmd) = rx.recv() {
        match cmd {
            Command::Show(wp) => draw(&mut presenter, hwnd, size, wp.as_ref()),
            Command::Playback(Playback::DeepSleep) => {
                if let Some(p) = &presenter {
                    p.trim();
                }
            }
            // Still images have nothing to play or pause. Animated players
            // (M2 onwards) start and stop their frame clock here.
            Command::Playback(_) => {}
            Command::Stop => break,
        }
    }
}

fn draw(presenter: &mut Option<Presenter>, hwnd: SendHwnd, size: Size, wp: Option<&Wallpaper>) {
    if presenter.is_none() {
        match Presenter::new(hwnd.hwnd(), size) {
            Ok(p) => *presenter = Some(p),
            Err(e) => {
                log!("could not create presenter: {e}");
                return;
            }
        }
    }
    let Some(p) = presenter.as_mut() else { return };

    let result = match wp.and_then(still_source) {
        Some(path) => match load_scaled(&path, size) {
            Ok(pixels) => p.present_rgba(&pixels),
            Err(e) => {
                log!("{}: {e}", path.display());
                p.present_color(FALLBACK_COLOR)
            }
        },
        None => p.present_color(FALLBACK_COLOR),
    };
    if let Err(e) = result {
        log!("present failed: {e}");
    }
    // The frame is on screen and DWM keeps it there. Release what the
    // upload used.
    p.trim();
}

/// The image to show for a wallpaper in this milestone: the entry itself
/// for still and animated images (first frame), or the preview for kinds
/// whose players are not built yet.
fn still_source(wp: &Wallpaper) -> Option<std::path::PathBuf> {
    match wp.kind() {
        WallpaperKind::Image | WallpaperKind::AnimatedImage => Some(wp.entry_path()),
        kind => {
            log!("{:?} wallpapers arrive in a later milestone; showing the preview", kind);
            wp.preview_path()
        }
    }
}

/// Decode and scale to fill `size`, cropping the overflow ("cover" fit).
fn load_scaled(path: &std::path::Path, size: Size) -> Result<Vec<u8>, image::ImageError> {
    let img = image::ImageReader::open(path)?.with_guessed_format()?.decode()?;
    let img = if img.width() == size.width && img.height() == size.height {
        img
    } else {
        img.resize_to_fill(size.width, size.height, image::imageops::FilterType::Triangle)
    };
    Ok(img.into_rgba8().into_raw())
}
