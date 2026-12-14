//! One render thread per monitor.
//!
//! The thread blocks on its command channel. When an animated wallpaper
//! is playing, it blocks with a timeout set to the next frame's due time,
//! so it wakes exactly once per presented frame. When paused or showing a
//! still image, it blocks with no timeout and costs nothing.

use crate::audio::Capture;
use crate::log;
use crate::players::Animated;
use crate::players::still::{self, Still};
use crate::widgets::{clock, visualiser};
use animashun_core::config::{ClockConfig, VisualiserConfig};
use animashun_core::manifest::{Wallpaper, WallpaperKind};
use animashun_core::policy::Playback;
use animashun_platform_win::SendHwnd;
use animashun_render_d3d11::{Presenter, Size};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub enum Command {
    Show { wallpaper: Option<Box<Wallpaper>>, render_scale: f32 },
    Clock(Option<ClockConfig>),
    Visualiser(Option<VisualiserConfig>),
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
    still: Option<Still>,
    render_scale: f32,
    playback: Playback,
    /// When the next frame is due; `None` while nothing animates.
    due: Option<Instant>,
    clock: Option<ClockConfig>,
    /// When the clock next changes; `None` while paused or disabled.
    clock_due: Option<Instant>,
    vis: Option<VisualiserConfig>,
    /// Loopback audio for the visualiser widget, open only while it shows.
    capture: Capture,
    /// When the visualiser next updates; `None` while paused or disabled.
    vis_due: Option<Instant>,
    last_vis: Option<Instant>,
    /// When the wallpaper itself last presented.
    last_present: Option<Instant>,
}

impl Renderer {
    fn new(hwnd: SendHwnd, size: Size) -> Self {
        Self {
            hwnd,
            size,
            presenter: None,
            wallpaper: None,
            animated: None,
            still: None,
            render_scale: 0.5,
            playback: Playback::Pause,
            due: None,
            clock: None,
            clock_due: None,
            vis: None,
            capture: Capture::default(),
            vis_due: None,
            last_vis: None,
            last_present: None,
        }
    }

    fn run(mut self, rx: Receiver<Command>) {
        loop {
            let wake = [self.due, self.clock_due, self.vis_due].into_iter().flatten().min();
            let cmd = match wake {
                None => match rx.recv() {
                    Ok(c) => c,
                    Err(_) => break,
                },
                Some(at) => match rx.recv_timeout(at.saturating_duration_since(Instant::now())) {
                    Ok(c) => c,
                    Err(RecvTimeoutError::Timeout) => {
                        let now = Instant::now();
                        if self.clock_due.is_some_and(|t| t <= now) {
                            self.tick_clock();
                        }
                        if self.due.is_some_and(|t| t <= now) {
                            self.tick();
                        }
                        if self.vis_due.is_some_and(|t| t <= now) {
                            self.tick_vis();
                        }
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                },
            };
            match cmd {
                Command::Show { wallpaper, render_scale } => {
                    self.render_scale = render_scale;
                    self.show(wallpaper.map(|w| *w));
                }
                Command::Clock(cfg) => {
                    let changed = cfg != self.clock;
                    let needs_base = cfg.is_some() != self.clock.is_some();
                    self.clock = cfg;
                    if changed {
                        if needs_base && self.animated.is_none() {
                            // Re-show so a still image is kept (or freed) on the GPU.
                            self.show(self.wallpaper.clone());
                        } else {
                            self.refresh_clock(true);
                        }
                    }
                }
                Command::Visualiser(cfg) => {
                    if cfg != self.vis {
                        let needs_base = cfg.is_some() != self.vis.is_some();
                        self.vis = cfg;
                        if needs_base && self.animated.is_none() {
                            self.show(self.wallpaper.clone());
                        } else {
                            self.update_visualiser();
                        }
                    }
                }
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

    fn show(&mut self, wallpaper: Option<Wallpaper>) {
        self.animated = None;
        self.still = None;
        self.due = None;
        self.wallpaper = wallpaper;
        let size = self.size;
        let render_scale = self.render_scale;
        let keep = self.keep_still();
        let wp = self.wallpaper.clone();
        if self.presenter().is_none() {
            return;
        }
        self.update_overlay();
        self.update_visualiser();
        let Some(presenter) = self.presenter.as_mut() else { return };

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
                self.still = Some(still::show(presenter, size, wp.as_ref(), keep));
                presenter.trim();
            }
            Err(e) => {
                log!("{}: {e}", wp.as_ref().map(|w| w.entry_path().display().to_string()).unwrap_or_default());
                self.still = Some(still::show_fallback(presenter, size, wp.as_ref(), keep));
                presenter.trim();
            }
        }
        if self.playback.is_playing() {
            self.clock_due = self.clock.as_ref().map(|_| clock::next_due(Instant::now()));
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
                    self.start_vis();
                    // The clock may be stale after a pause.
                    self.refresh_clock(true);
                }
            }
            Playback::Pause => {
                self.due = None;
                self.clock_due = None;
                self.stop_vis();
                if let Some(a) = self.animated.as_mut() {
                    a.pause();
                }
            }
            Playback::DeepSleep => {
                self.due = None;
                self.clock_due = None;
                self.stop_vis();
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
        let now = Instant::now();
        match a.tick(p, now) {
            Ok(next) => {
                self.due = Some(next);
                self.last_present = Some(now);
            }
            Err(e) => {
                log!("player stopped: {e}");
                self.animated = None;
                self.due = None;
                let size = self.size;
                let keep = self.clock.is_some() || self.vis.is_some();
                self.still = Some(still::show_fallback(p, size, self.wallpaper.as_ref(), keep));
            }
        }
    }

    /// Rebuild the overlay texture for the current minute (or remove it).
    fn update_overlay(&mut self) {
        let size = self.size;
        let cfg = self.clock.clone();
        if let Some(p) = self.presenter.as_mut() {
            let overlay = cfg.as_ref().and_then(|c| clock::build(p, c, size));
            p.set_overlay(overlay);
        }
    }

    /// Update the overlay and, for a still wallpaper, present it again.
    /// Animated wallpapers pick the overlay up with their next frame.
    fn refresh_clock(&mut self, force: bool) {
        if !self.playback.is_playing() && !force {
            return;
        }
        self.update_overlay();
        if self.animated.is_none()
            && let (Some(still), Some(p)) = (self.still.as_ref(), self.presenter.as_mut())
        {
            still.redraw(p);
        }
        self.clock_due = (self.clock.is_some() && self.playback.is_playing()).then(|| clock::next_due(Instant::now()));
    }

    fn tick_clock(&mut self) {
        self.refresh_clock(false);
    }

    /// A still wallpaper stays on the GPU while a widget needs redraws.
    fn keep_still(&self) -> bool {
        self.clock.is_some() || self.vis.is_some()
    }

    /// Lay out (or remove) the visualiser and start or stop its updates.
    fn update_visualiser(&mut self) {
        let size = self.size;
        let vis = self.vis.as_ref().map(|c| visualiser::build(c, size));
        let enabled = vis.is_some();
        if let Some(p) = self.presenter.as_mut() {
            p.set_visualiser(vis);
        }
        if enabled && self.playback.is_playing() {
            self.start_vis();
        } else {
            self.stop_vis();
        }
    }

    fn start_vis(&mut self) {
        if self.vis.is_some() {
            self.vis_due = Some(Instant::now());
            self.last_vis = None;
        }
    }

    fn stop_vis(&mut self) {
        self.vis_due = None;
        self.capture.stop();
    }

    /// Feed fresh audio to the visualiser and present it. An animated
    /// wallpaper that presented within the last half interval already
    /// showed it, so skip the extra present then.
    fn tick_vis(&mut self) {
        let Some(fps) = self.fps_cap() else {
            self.stop_vis();
            return;
        };
        let now = Instant::now();
        let interval = Duration::from_secs(1) / fps;
        let dt = self.last_vis.map_or(interval, |t| now.saturating_duration_since(t)).as_secs_f32();
        self.last_vis = Some(now);
        let frame = self.capture.update(dt, now);
        let Some(p) = self.presenter.as_mut() else { return };
        if let Some(v) = p.visualiser_mut() {
            visualiser::feed(v, &frame);
        }
        let recent = self.last_present.is_some_and(|t| now.saturating_duration_since(t) < interval / 2);
        if !recent {
            if let Some(a) = self.animated.as_mut() {
                if let Err(e) = a.redraw(p) {
                    log!("visualiser redraw: {e}");
                }
            } else if let Some(still) = &self.still {
                still.redraw(p);
            }
            self.last_present = Some(now);
        }
        self.vis_due = Some(now + interval);
    }
}

/// Kinds that have a working player in this build.
pub fn is_playable(kind: WallpaperKind) -> bool {
    matches!(kind, WallpaperKind::Image | WallpaperKind::AnimatedImage | WallpaperKind::Video | WallpaperKind::Shader)
}
