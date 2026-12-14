//! The clock and date widget.
//!
//! Text is drawn with GDI into a small off-screen bitmap once a minute,
//! turned into a premultiplied-alpha image with a soft shadow, and handed
//! to the presenter as an overlay. Between minutes it costs nothing: the
//! overlay texture is reused by every frame.

use animashun_core::clock::{LocalTime, clock_lines, secs_to_next_minute};
use animashun_core::config::{ClockConfig, Corner};
use animashun_render_d3d11::{Overlay, Presenter, Size, Texture};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{COLORREF, SIZE};
use windows::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS, CreateCompatibleDC,
    CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS, DeleteDC, DeleteObject, FF_SWISS,
    GdiFlush, GetTextExtentPoint32W, HGDIOBJ, OUT_DEFAULT_PRECIS, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
    TextOutW,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::core::PCWSTR;

pub fn local_time() -> LocalTime {
    let t = unsafe { GetLocalTime() };
    LocalTime {
        year: t.wYear,
        month: t.wMonth as u8,
        day: t.wDay as u8,
        weekday: t.wDayOfWeek as u8,
        hour: t.wHour as u8,
        minute: t.wMinute as u8,
        second: t.wSecond as u8,
    }
}

/// When the clock next needs redrawing.
pub fn next_due(now: Instant) -> Instant {
    now + Duration::from_secs(secs_to_next_minute(local_time())) + Duration::from_millis(50)
}

struct Line {
    text: Vec<u16>,
    px: i32,
    weight: i32,
}

/// Rasterise right- or left-aligned lines to premultiplied RGBA.
/// Returns `(pixels, width, height)`.
fn rasterize(lines: &[Line], right_align: bool, opacity: f32) -> Option<(Vec<u8>, u32, u32)> {
    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return None;
        }
        let face: Vec<u16> = "Segoe UI".encode_utf16().chain(std::iter::once(0)).collect();
        let fonts: Vec<_> = lines
            .iter()
            .map(|l| {
                CreateFontW(
                    -l.px,
                    0,
                    0,
                    0,
                    l.weight,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    ANTIALIASED_QUALITY,
                    (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
                    PCWSTR(face.as_ptr()),
                )
            })
            .collect();

        let mut sizes = Vec::with_capacity(lines.len());
        for (l, f) in lines.iter().zip(&fonts) {
            let old = SelectObject(dc, HGDIOBJ(f.0));
            let mut sz = SIZE::default();
            let _ = GetTextExtentPoint32W(dc, &l.text[..l.text.len() - 1], &mut sz);
            SelectObject(dc, old);
            sizes.push(sz);
        }
        let pad = (lines.first().map_or(8, |l| l.px) / 12).max(4);
        let width = sizes.iter().map(|s| s.cx).max().unwrap_or(1) + pad * 2;
        let height = sizes.iter().map(|s| s.cy).sum::<i32>() + pad * 2;

        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) else {
            for f in fonts {
                let _ = DeleteObject(HGDIOBJ(f.0));
            }
            let _ = DeleteDC(dc);
            return None;
        };
        let old_bitmap = SelectObject(dc, HGDIOBJ(bitmap.0));
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0x00FF_FFFF));
        let mut y = pad;
        for ((l, f), sz) in lines.iter().zip(&fonts).zip(&sizes) {
            let old = SelectObject(dc, HGDIOBJ(f.0));
            let x = if right_align { width - pad - sz.cx } else { pad };
            let _ = TextOutW(dc, x, y, &l.text[..l.text.len() - 1]);
            SelectObject(dc, old);
            y += sz.cy;
        }
        let _ = GdiFlush();

        let (w, h) = (width as usize, height as usize);
        let src = std::slice::from_raw_parts(bits as *const u8, w * h * 4);
        // White text on black: brightness is coverage.
        let mask: Vec<f32> = src.as_chunks::<4>().0.iter().map(|p| p[0].max(p[1]).max(p[2]) as f32 / 255.0).collect();

        SelectObject(dc, old_bitmap);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        for f in fonts {
            let _ = DeleteObject(HGDIOBJ(f.0));
        }
        let _ = DeleteDC(dc);

        // Soft shadow: the mask offset down-right and box-blurred.
        let off = (pad / 3).max(1) as usize;
        let r = (pad / 2).max(1) as isize;
        let mut shadow = vec![0f32; w * h];
        for yy in 0..h {
            for xx in 0..w {
                let mut acc = 0.0;
                let mut n = 0.0;
                for dy in -r..=r {
                    for dx in -r..=r {
                        let sx = xx as isize - off as isize + dx;
                        let sy = yy as isize - off as isize + dy;
                        if sx >= 0 && sy >= 0 && (sx as usize) < w && (sy as usize) < h {
                            acc += mask[sy as usize * w + sx as usize];
                        }
                        n += 1.0;
                    }
                }
                shadow[yy * w + xx] = acc / n * 0.55;
            }
        }

        let mut out = vec![0u8; w * h * 4];
        for i in 0..w * h {
            let a_text = mask[i] * opacity;
            let a = a_text + shadow[i] * opacity * (1.0 - a_text);
            // Premultiplied: white text over a black shadow.
            let c = (a_text * 255.0).round() as u8;
            out[i * 4] = c;
            out[i * 4 + 1] = c;
            out[i * 4 + 2] = c;
            out[i * 4 + 3] = (a.min(1.0) * 255.0).round() as u8;
        }
        Some((out, width as u32, height as u32))
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Build the overlay for the current minute on a window of `size`.
pub fn build(presenter: &Presenter, cfg: &ClockConfig, size: Size) -> Option<Overlay> {
    let (time, date) = clock_lines(local_time(), cfg);
    let time_px = ((size.height as f32) * 0.085 * cfg.scale).round().max(12.0) as i32;
    let mut lines = vec![Line { text: wide(&time), px: time_px, weight: 300 }];
    if let Some(d) = date {
        lines.push(Line { text: wide(&d), px: (time_px as f32 * 0.3).round().max(10.0) as i32, weight: 400 });
    }
    let right = matches!(cfg.position, Corner::TopRight | Corner::BottomRight);
    let (pixels, w, h) = rasterize(&lines, right, cfg.opacity)?;

    let (sw, sh) = (size.width as i32, size.height as i32);
    let margin_x = sw / 30;
    let (top, bottom) = (sh / 25, sh / 12); // leave room for the taskbar
    let (x, y) = match cfg.position {
        Corner::TopLeft => (margin_x, top),
        Corner::TopRight => (sw - margin_x - w as i32, top),
        Corner::BottomLeft => (margin_x, sh - bottom - h as i32),
        Corner::BottomRight => (sw - margin_x - w as i32, sh - bottom - h as i32),
        Corner::Center => ((sw - w as i32) / 2, (sh - h as i32) / 2),
    };
    let texture = Texture::new(presenter.device(), w, h).ok()?;
    texture.upload(presenter.context(), &pixels);
    Some(Overlay { texture, x: x.max(0), y: y.max(0) })
}
