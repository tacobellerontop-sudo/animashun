//! Video wallpapers: Media Foundation hardware decode, presented on the
//! video's own clock and capped to the FPS limit.

use super::{Animated, PlayerResult};
use animashun_player_video::VideoPlayer;
use animashun_render_d3d11::Presenter;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// If decoding falls this far behind the clock, restart the clock rather
/// than racing to catch up.
const MAX_LAG: Duration = Duration::from_millis(250);

pub struct Video {
    path: PathBuf,
    player: Option<VideoPlayer>,
    /// Timestamp of the frame in the texture that has not been shown yet.
    pending: Option<i64>,
    /// Where to seek after a deep sleep.
    resume_at: i64,
    /// Timestamp of the frame on screen.
    shown: i64,
    /// Wall-clock instant that corresponds to `clock_ts`.
    clock: Option<(Instant, i64)>,
    min_interval: Duration,
    last_present: Option<Instant>,
}

fn ticks(d: i64) -> Duration {
    Duration::from_nanos((d.max(0) as u64).saturating_mul(100))
}

impl Video {
    pub fn open(path: &Path, presenter: &Presenter) -> PlayerResult<Self> {
        let player = VideoPlayer::open(path, presenter)?;
        Ok(Self {
            path: path.to_owned(),
            player: Some(player),
            pending: None,
            resume_at: 0,
            shown: 0,
            clock: None,
            min_interval: Duration::ZERO,
            last_present: None,
        })
    }

    fn player(&mut self, presenter: &Presenter) -> PlayerResult<&mut VideoPlayer> {
        if self.player.is_none() {
            let mut p = VideoPlayer::open(&self.path, presenter)?;
            if self.resume_at > 0 {
                p.seek(self.resume_at)?;
            }
            self.player = Some(p);
        }
        Ok(self.player.as_mut().expect("player"))
    }

    fn due(&self, ts: i64) -> Instant {
        match self.clock {
            Some((at, base)) if ts >= base => at + ticks(ts - base),
            _ => Instant::now(),
        }
    }
}

impl Animated for Video {
    fn tick(&mut self, presenter: &mut Presenter, now: Instant) -> PlayerResult<Instant> {
        // 1. Show the frame that is due.
        if let (Some(ts), Some(player)) = (self.pending.take(), self.player.as_ref()) {
            presenter.draw_nv12(player.texture())?;
            self.last_present = Some(now);
            self.shown = ts;
        }

        // 2. Decode until a frame is due no sooner than the FPS cap allows.
        let earliest = self.last_present.map_or(now, |t| t + self.min_interval);
        for _ in 0..16 {
            let frame = self.player(presenter)?.next_frame(presenter)?;
            if frame.looped || self.clock.is_none() {
                self.clock = Some((now.max(earliest), frame.timestamp));
            }
            let mut due = self.due(frame.timestamp);
            if now.saturating_duration_since(due) > MAX_LAG {
                self.clock = Some((now, frame.timestamp));
                due = now;
            }
            if due >= earliest {
                self.pending = Some(frame.timestamp);
                return Ok(due);
            }
            // Over the FPS cap: decode on, but don't present this one.
        }
        // A video far faster than the cap: show whatever we have now.
        self.pending = Some(self.shown);
        Ok(earliest)
    }

    fn pause(&mut self) {
        self.clock = None;
    }

    fn resume(&mut self, _now: Instant) {
        // The next tick re-anchors the clock on the next frame.
        self.clock = None;
    }

    fn release(&mut self) {
        // Resume from the frame on screen.
        self.resume_at = self.shown;
        self.player = None;
        self.pending = None;
        self.clock = None;
    }

    fn redraw(&mut self, presenter: &mut Presenter) -> PlayerResult<()> {
        if let Some(p) = &self.player {
            presenter.draw_nv12(p.texture())?;
        }
        Ok(())
    }

    fn set_fps_cap(&mut self, fps: u32) {
        self.min_interval = Duration::from_secs(1) / fps.max(1);
    }
}
