//! Animated GIF, APNG and animated WebP.
//!
//! Small animations (decoded size up to 64 MB, which is most of them) are
//! decoded once and kept in memory at their native size. Larger ones are
//! streamed from disk, one frame at a time. Either way each frame is
//! uploaded to one native-size texture and drawn scaled by the GPU, and
//! a frame is presented only when it changes.

use super::{Animated, PlayerResult};
use animashun_render_d3d11::{Presenter, Texture};
use image::codecs::gif::GifDecoder;
use image::codecs::png::PngDecoder;
use image::codecs::webp::WebPDecoder;
use image::{AnimationDecoder, Frame, Frames};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MAX_CACHED_BYTES: usize = 64 * 1024 * 1024;
/// Browsers treat very short GIF delays as 100 ms; so do we.
const MIN_DELAY: Duration = Duration::from_millis(20);
const DEFAULT_DELAY: Duration = Duration::from_millis(100);

/// Open the frame iterator for `path`, or `None` if it isn't animated.
fn frames(path: &Path) -> PlayerResult<Option<Frames<'static>>> {
    let reader = BufReader::new(File::open(path)?);
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    Ok(match ext.as_str() {
        "gif" => Some(GifDecoder::new(reader)?.into_frames()),
        "png" | "apng" => {
            let d = PngDecoder::new(reader)?;
            if d.is_apng()? { Some(d.apng()?.into_frames()) } else { None }
        }
        "webp" => {
            let d = WebPDecoder::new(reader)?;
            if d.has_animation() { Some(d.into_frames()) } else { None }
        }
        _ => None,
    })
}

fn delay_of(frame: &Frame) -> Duration {
    let (num, den) = frame.delay().numer_denom_ms();
    let d = Duration::from_secs_f64(num as f64 / den.max(1) as f64 / 1000.0);
    if d < MIN_DELAY { DEFAULT_DELAY } else { d }
}

enum Source {
    /// `current` is the index of the frame last advanced to.
    Cached {
        frames: Vec<(Vec<u8>, Duration)>,
        current: usize,
    },
    Streamed {
        frames: Frames<'static>,
        current: Vec<u8>,
    },
}

pub struct AnimatedImage {
    path: PathBuf,
    width: u32,
    height: u32,
    source: Option<Source>,
    texture: Option<Texture>,
    next_due: Option<Instant>,
    min_interval: Duration,
}

impl AnimatedImage {
    /// `None` if the file turns out to be a still image.
    pub fn open(path: &Path) -> PlayerResult<Option<Self>> {
        let Some(mut it) = frames(path)? else { return Ok(None) };
        let first = it.next().ok_or("no frames")??;
        let (width, height) = first.buffer().dimensions();
        let frame_bytes = (width as usize) * (height as usize) * 4;

        let mut cached = vec![(first.buffer().as_raw().clone(), delay_of(&first))];
        let mut total = frame_bytes;
        let mut fits = true;
        for f in it.by_ref() {
            let f = f?;
            total += frame_bytes;
            if total > MAX_CACHED_BYTES {
                fits = false;
                break;
            }
            cached.push((f.buffer().as_raw().clone(), delay_of(&f)));
        }
        if cached.len() < 2 && fits {
            return Ok(None);
        }
        let source = if fits {
            Some(Source::Cached { current: cached.len() - 1, frames: cached })
        } else {
            drop(cached);
            None // Opened lazily in streaming mode.
        };
        Ok(Some(Self {
            path: path.to_owned(),
            width,
            height,
            source,
            texture: None,
            next_due: None,
            min_interval: Duration::from_secs(1) / 30,
        }))
    }

    /// Move to the next frame, looping at the end; returns its delay.
    fn advance(&mut self) -> PlayerResult<Duration> {
        self.advance_inner(true)
    }

    fn advance_inner(&mut self, may_reopen: bool) -> PlayerResult<Duration> {
        if self.source.is_none() {
            let frames = frames(&self.path)?.ok_or("no longer animated")?;
            self.source = Some(Source::Streamed { frames, current: Vec::new() });
        }
        match self.source.as_mut().expect("source") {
            Source::Cached { frames, current } => {
                *current = (*current + 1) % frames.len();
                Ok(frames[*current].1)
            }
            Source::Streamed { frames, current } => match frames.next() {
                Some(f) => {
                    let f = f?;
                    let d = delay_of(&f);
                    *current = f.into_buffer().into_raw();
                    Ok(d)
                }
                None if may_reopen => {
                    self.source = None;
                    self.advance_inner(false)
                }
                None => Err("animation has no frames".into()),
            },
        }
    }

    fn pixels(&self) -> &[u8] {
        match &self.source {
            Some(Source::Cached { frames, current }) => &frames[*current].0,
            Some(Source::Streamed { current, .. }) => current,
            None => &[],
        }
    }
}

impl Animated for AnimatedImage {
    fn tick(&mut self, presenter: &mut Presenter, now: Instant) -> PlayerResult<Instant> {
        // Skip frames that would exceed the FPS cap, keeping the timing.
        let mut delay = Duration::ZERO;
        while delay < self.min_interval {
            delay += self.advance()?;
        }
        if self.texture.is_none() {
            self.texture = Some(Texture::new(presenter.device(), self.width, self.height)?);
        }
        let tex = self.texture.as_ref().expect("texture");
        let pixels = self.pixels();
        if pixels.len() == (self.width * self.height * 4) as usize {
            tex.upload(presenter.context(), pixels);
            presenter.draw_texture(tex)?;
        }
        let base =
            self.next_due.filter(|d| now.saturating_duration_since(*d) < Duration::from_millis(250)).unwrap_or(now);
        let due = base + delay;
        self.next_due = Some(due);
        Ok(due)
    }

    fn pause(&mut self) {
        self.next_due = None;
    }

    fn resume(&mut self, _now: Instant) {}

    fn release(&mut self) {
        self.texture = None;
        if matches!(self.source, Some(Source::Streamed { .. })) {
            self.source = None;
        }
    }

    fn redraw(&mut self, presenter: &mut Presenter) -> PlayerResult<()> {
        if let Some(t) = &self.texture {
            presenter.draw_texture(t)?;
        }
        Ok(())
    }

    fn set_fps_cap(&mut self, fps: u32) {
        self.min_interval = Duration::from_secs(1) / fps.max(1);
    }
}
