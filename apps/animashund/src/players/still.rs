//! Still images: decode, scale to the monitor once, present once.

use crate::log;
use animashun_core::manifest::{Wallpaper, WallpaperKind};
use animashun_render_d3d11::{Presenter, Size, Texture};

/// Shown when there is no wallpaper or it can't be drawn.
pub const FALLBACK_COLOR: [f32; 4] = [0.04, 0.04, 0.06, 1.0];

/// What a still wallpaper needs to redraw itself (for widget updates).
pub enum Still {
    Color,
    /// The image on the GPU, kept only while a widget needs redraws.
    Image(Option<Texture>),
}

impl Still {
    /// Present the still again, e.g. after the clock overlay changed.
    pub fn redraw(&self, presenter: &mut Presenter) {
        let result = match self {
            Still::Color => presenter.present_color(FALLBACK_COLOR),
            Still::Image(Some(tex)) => presenter.draw_texture(tex),
            Still::Image(None) => Ok(()),
        };
        if let Err(e) = result {
            log!("redraw failed: {e}");
        }
    }
}

/// Show a still wallpaper (or the first frame / preview), or the fallback
/// colour. With `keep`, the image stays on the GPU for later redraws.
pub fn show(presenter: &mut Presenter, size: Size, wp: Option<&Wallpaper>, keep: bool) -> Still {
    let source = wp.and_then(|wp| match wp.kind() {
        WallpaperKind::Image | WallpaperKind::AnimatedImage => Some(wp.entry_path()),
        _ => wp.preview_path(),
    });
    present_file_or_color(presenter, size, source.as_deref(), keep)
}

/// After a player fails: the preview if there is one, else the colour.
pub fn show_fallback(presenter: &mut Presenter, size: Size, wp: Option<&Wallpaper>, keep: bool) -> Still {
    present_file_or_color(presenter, size, wp.and_then(Wallpaper::preview_path).as_deref(), keep)
}

fn present_file_or_color(presenter: &mut Presenter, size: Size, path: Option<&std::path::Path>, keep: bool) -> Still {
    let pixels = path.and_then(|path| load_scaled(path, size).map_err(|e| log!("{}: {e}", path.display())).ok());
    let (result, still) = match pixels {
        Some(pixels) if keep => match Texture::new(presenter.device(), size.width, size.height) {
            Ok(tex) => {
                tex.upload(presenter.context(), &pixels);
                (presenter.draw_texture(&tex), Still::Image(Some(tex)))
            }
            Err(e) => (Err(e), Still::Color),
        },
        Some(pixels) => (presenter.present_rgba(&pixels), Still::Image(None)),
        None => (presenter.present_color(FALLBACK_COLOR), Still::Color),
    };
    if let Err(e) = result {
        log!("present failed: {e}");
    }
    still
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
