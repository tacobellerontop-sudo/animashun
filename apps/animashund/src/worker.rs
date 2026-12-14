//! One render thread per monitor.
//!
//! The thread blocks on its command channel. When an animated wallpaper
//! is playing, it blocks with a timeout set to the next frame's due time,
//! so it wakes exactly once per presented frame. When paused or showing a
//! still image, it blocks with no timeout and costs nothing.

use crate::log;
use crate::players::{Animated, still};
use animashun_core::manifest::{Wallpaper, WallpaperKind};
use animashun_core::policy::Playback;
use animashun_platform_win::SendHwnd;
use animashun_render_d3d11::{Presenter, Size};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::Instant;

pub enum Command {
    Show { wallpaper: Option<Wallpaper>, render_scale: f32 },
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
            .stack_size(512 * 1024)
            .spawn(move || Renderer::new(hwnd, size).run(rx))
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

struct Renderer {
    hwnd: SendHwnd,
    size: Size,
    presenter: Option<Presenter>,
    wallpaper: Option<Wallpaper>,
    animated: Option<Box<dyn Animated>>,
    playback: Playback,
    /// When the next frame is due; `None` while nothing animates.
    due: Option<Instant>,
}

impl Renderer {
    fn new(hwnd: SendHwnd, size: Size) -> Self {
        Self { hwnd, size, presenter: None, wallpaper: None, animated: None, playback: Playback::Pause, due: None }
    }

    fn run(mut self, rx: Receiver<Command>) {
        loop {
            let cmd = match self.due {
                None => match rx.recv() {
                    Ok(c) => c,
                    Err(_) => break,
                },
                Some(due) => match rx.recv_timeout(due.saturating_duration_since(Instant::now())) {
                    Ok(c) => c,
                    Err(RecvTimeoutError::Timeout) => {
                        self.tick();
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                },
            };
            match cmd {
                Command::Show { wallpaper, render_scale } => self.show(wallpaper, render_scale),
                Command::Playback(p) => self.set_playback(p),
                Command::Stop => break,
            }
        }
    }

    fn presenter(&mut self) -> Option<&mut Presenter> {
        if self.presenter.is_none() {
            match Presenter::new(self.hwnd.hwnd(), self.size) {
                Ok(p) => self.presenter = Some(p),
                Err(e) => log!("could not create presenter: {e}"),
            }
        }
        self.presenter.as_mut()
    }

    fn fps_cap(&self) -> Option<u32> {
        let Playback::Play { fps_cap } = self.playback else { return None };
        let own = self.wallpaper.as_ref().and_then(|w| w.manifest.defaults.fps_cap);
        Some(own.map_or(fps_cap, |o| o.min(fps_cap)).max(1))
    }

    fn show(&mut self, wallpaper: Option<Wallpaper>, render_scale: f32) {
        self.animated = None;
        self.due = None;
        self.wallpaper = wallpaper;
        let size = self.size;
        let wp = self.wallpaper.clone();
        let Some(presenter) = self.presenter() else { return };

        let animated = match wp.as_ref() {
            Some(wp) => {
                let scale = wp.manifest.defaults.render_scale.unwrap_or(render_scale).clamp(0.25, 1.0);
                crate::players::open(wp, presenter, scale)
            }
            None => Ok(None),
        };
        match animated {
            Ok(Some(a)) => self.animated = Some(a),
            Ok(None) => {
                still::show(presenter, size, wp.as_ref());
                presenter.trim();
            }
            Err(e) => {
                log!("{}: {e}", wp.as_ref().map(|w| w.entry_path().display().to_string()).unwrap_or_default());
                still::show_fallback(presenter, size, wp.as_ref());
                presenter.trim();
            }
        }
        if self.animated.is_some() && self.playback.is_playing() {
            self.start();
        }
    }

    fn start(&mut self) {
        let fps = self.fps_cap();
        if let (Some(a), Some(fps)) = (self.animated.as_mut(), fps) {
            a.set_fps_cap(fps);
            self.due = Some(Instant::now());
            a.resume(Instant::now());
        }
    }

    fn set_playback(&mut self, playback: Playback) {
        let was_playing = self.playback.is_playing();
        self.playback = playback;
        match playback {
            Playback::Play { .. } => {
                let fps = self.fps_cap();
                if let (Some(a), Some(fps)) = (self.animated.as_mut(), fps) {
                    a.set_fps_cap(fps);
                }
                if !was_playing {
                    self.start();
                }
            }
            Playback::Pause => {
                self.due = None;
                if let Some(a) = self.animated.as_mut() {
                    a.pause();
                }
            }
            Playback::DeepSleep => {
                self.due = None;
                if let Some(a) = self.animated.as_mut() {
                    a.pause();
                    a.release();
                }
                if let Some(p) = &self.presenter {
                    p.trim();
                }
            }
        }
    }

    fn tick(&mut self) {
        let (Some(a), Some(p)) = (self.animated.as_mut(), self.presenter.as_mut()) else {
            self.due = None;
            return;
        };
        match a.tick(p, Instant::now()) {
            Ok(next) => self.due = Some(next),
            Err(e) => {
                log!("player stopped: {e}");
                self.animated = None;
                self.due = None;
                let size = self.size;
                still::show_fallback(p, size, self.wallpaper.as_ref());
            }
        }
    }
}

/// Kinds that have a working player in this build.
pub fn is_playable(kind: WallpaperKind) -> bool {
    matches!(kind, WallpaperKind::Image | WallpaperKind::AnimatedImage | WallpaperKind::Video | WallpaperKind::Shader)
}
