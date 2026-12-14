//! Players turn a wallpaper into frames.
//!
//! Still images are drawn once (see [`still`]). Everything that moves
//! implements [`Animated`]: the render thread calls [`Animated::tick`] when
//! the previous call said the next frame is due, and nothing in between.

pub mod animated_image;
pub mod shader;
pub mod still;
pub mod video;

use animashun_core::manifest::{Wallpaper, WallpaperKind};
use animashun_render_d3d11::Presenter;
use std::time::Instant;

pub type PlayerResult<T> = Result<T, Box<dyn std::error::Error>>;

pub trait Animated {
    /// Draw and present the frame that is due, prepare the next one, and
    /// return when it is due.
    fn tick(&mut self, presenter: &mut Presenter, now: Instant) -> PlayerResult<Instant>;
    /// Stop the clock; the last frame stays on screen.
    fn pause(&mut self);
    /// Restart the clock from where it paused.
    fn resume(&mut self, now: Instant);
    /// Drop decoders and GPU memory; the next tick restores them.
    fn release(&mut self);
    fn set_fps_cap(&mut self, fps: u32);
    /// Present the frame on screen again, for widgets that animate on
    /// their own (the visualiser). Does nothing if nothing is loaded.
    fn redraw(&mut self, presenter: &mut Presenter) -> PlayerResult<()>;
}

/// Create the animated player for `wp`, or `None` for still content.
pub fn open(wp: &Wallpaper, presenter: &mut Presenter, render_scale: f32) -> PlayerResult<Option<Box<dyn Animated>>> {
    Ok(match wp.kind() {
        WallpaperKind::Video => Some(Box::new(video::Video::open(&wp.entry_path(), presenter)?)),
        WallpaperKind::Shader => Some(Box::new(shader::Shader::open(&wp.entry_path(), presenter, render_scale)?)),
        // WebP and PNG may or may not be animated; the player checks.
        WallpaperKind::AnimatedImage | WallpaperKind::Image => {
            animated_image::AnimatedImage::open(&wp.entry_path())?.map(|a| Box::new(a) as Box<dyn Animated>)
        }
        WallpaperKind::Web => None,
    })
}
