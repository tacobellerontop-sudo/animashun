//! The visualiser widget: a built-in GPU shader drawn over any wallpaper,
//! fed by loopback audio. Only the rectangle and the audio change per
//! frame; there is no CPU drawing.

use animashun_core::audio::Frame;
use animashun_core::config::{Edge, VisualiserConfig, VisualiserStyle};
use animashun_render_d3d11::{Size, Visualiser, VisualiserParams};

fn rgb(c: [u8; 3]) -> [f32; 4] {
    // Shader output is in the swap chain's (non-sRGB) space, so no conversion.
    [f32::from(c[0]) / 255.0, f32::from(c[1]) / 255.0, f32::from(c[2]) / 255.0, 1.0]
}

/// Lay the widget out on a screen of `screen` pixels.
pub fn build(cfg: &VisualiserConfig, screen: Size) -> Visualiser {
    let w = ((screen.width as f32 * cfg.width).round() as u32).max(8);
    let h = ((screen.height as f32 * cfg.height).round() as u32).max(8);
    let x = (screen.width.saturating_sub(w) / 2) as i32;
    let y = match cfg.position {
        Edge::Bottom => screen.height.saturating_sub(h),
        Edge::Top => 0,
        Edge::Center => screen.height.saturating_sub(h) / 2,
    } as i32;
    let style = match cfg.style {
        VisualiserStyle::Bars => 0.0,
        VisualiserStyle::Mirrored => 1.0,
        VisualiserStyle::Wave => 2.0,
        VisualiserStyle::Dots => 3.0,
    };
    let edge = match cfg.position {
        Edge::Bottom => 0.0,
        Edge::Top => 1.0,
        Edge::Center => 2.0,
    };
    Visualiser {
        x,
        y,
        size: Size { width: w, height: h },
        params: VisualiserParams {
            color_low: rgb(cfg.color_low),
            color_high: rgb(cfg.color_high),
            p0: [cfg.bars as f32, style, edge, cfg.sensitivity],
            p1: [cfg.opacity, if cfg.rainbow { 1.0 } else { 0.0 }, cfg.bar_fill, 0.0],
            p2: [w as f32, h as f32, 0.0, 0.0],
            spectrum: [0.0; 64],
            wave: [0.0; 64],
        },
    }
}

pub fn feed(vis: &mut Visualiser, frame: &Frame) {
    vis.params.spectrum = frame.spectrum;
    vis.params.wave = frame.wave;
}
