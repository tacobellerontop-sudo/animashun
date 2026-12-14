//! Still images: decode, scale to the monitor once, present once.

use crate::log;
use animashun_core::manifest::{Wallpaper, WallpaperKind};
use animashun_render_d3d11::{Presenter, Size};

/// Shown when there is no wallpaper or it can't be drawn.
pub const FALLBACK_COLOR: [f32; 4] = [0.04, 0.04, 0.06, 1.0];

/// Show a still wallpaper (or the first frame / preview), or the fallback colour.
pub fn show(presenter: &mut Presenter, size: Size, wp: Option<&Wallpaper>) {
    let source = wp.and_then(|wp| match wp.kind() {
        WallpaperKind::Image | WallpaperKind::AnimatedImage => Some(wp.entry_path()),
        _ => wp.preview_path(),
    });
    present_file_or_color(presenter, size, source.as_deref());
}

/// After a player fails: the preview if there is one, else the colour.
pub fn show_fallback(presenter: &mut Presenter, size: Size, wp: Option<&Wallpaper>) {
    present_file_or_color(presenter, size, wp.and_then(Wallpaper::preview_path).as_deref());
}

fn present_file_or_color(presenter: &mut Presenter, size: Size, path: Option<&std::path::Path>) {
    let result = match path {
        Some(path) => match load_scaled(path, size) {
            Ok(pixels) => presenter.present_rgba(&pixels),
            Err(e) => {
                log!("{}: {e}", path.display());
                presenter.present_color(FALLBACK_COLOR)
            }
        },
        None => presenter.present_color(FALLBACK_COLOR),
    };
    if let Err(e) = result {
        log!("present failed: {e}");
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
