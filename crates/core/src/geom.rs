//! Rectangle maths used to decide whether a monitor's desktop is covered.

/// An axis-aligned rectangle in virtual-screen pixels. `right` and `bottom`
/// are exclusive, matching Win32 `RECT`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self { left, top, right, bottom }
    }

    pub const fn width(&self) -> i32 {
        self.right - self.left
    }

    pub const fn height(&self) -> i32 {
        self.bottom - self.top
    }

    pub const fn is_empty(&self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }

    pub fn area(&self) -> i64 {
        if self.is_empty() { 0 } else { i64::from(self.width()) * i64::from(self.height()) }
    }

    pub fn intersect(&self, other: &Rect) -> Rect {
        Rect {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        }
    }

    /// True when `self` fully contains `other`.
    pub fn contains(&self, other: &Rect) -> bool {
        other.left >= self.left && other.top >= self.top && other.right <= self.right && other.bottom <= self.bottom
    }
}

/// Fraction (0.0 to 1.0) of `area` covered by the union of `windows`.
///
/// Uses coordinate compression, which is exact and fast for the few dozen
/// visible top-level windows a desktop has.
pub fn coverage(area: Rect, windows: &[Rect]) -> f32 {
    let total = area.area();
    if total == 0 {
        return 0.0;
    }
    let clipped: Vec<Rect> = windows.iter().map(|w| w.intersect(&area)).filter(|r| !r.is_empty()).collect();
    if clipped.is_empty() {
        return 0.0;
    }
    if clipped.iter().any(|r| r.contains(&area)) {
        return 1.0;
    }

    let mut xs: Vec<i32> = clipped.iter().flat_map(|r| [r.left, r.right]).collect();
    let mut ys: Vec<i32> = clipped.iter().flat_map(|r| [r.top, r.bottom]).collect();
    xs.sort_unstable();
    xs.dedup();
    ys.sort_unstable();
    ys.dedup();

    let mut covered: i64 = 0;
    for xw in xs.windows(2) {
        let (x0, x1) = (xw[0], xw[1]);
        for yw in ys.windows(2) {
            let (y0, y1) = (yw[0], yw[1]);
            let hit = clipped.iter().any(|r| r.left <= x0 && r.right >= x1 && r.top <= y0 && r.bottom >= y1);
            if hit {
                covered += i64::from(x1 - x0) * i64::from(y1 - y0);
            }
        }
    }
    (covered as f64 / total as f64) as f32
}

/// Texture-coordinate transform that fills a `dst_w` x `dst_h` target
/// with a `src_w` x `src_h` image, keeping its aspect ratio and cropping
/// the overflow equally on both sides ("cover" fit). Returns
/// `[scale_u, scale_v, offset_u, offset_v]`: `uv_src = uv_dst * scale + offset`.
pub fn cover_uv(src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) -> [f32; 4] {
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return [1.0, 1.0, 0.0, 0.0];
    }
    let src_aspect = src_w as f32 / src_h as f32;
    let dst_aspect = dst_w as f32 / dst_h as f32;
    if src_aspect > dst_aspect {
        let s = dst_aspect / src_aspect;
        [s, 1.0, (1.0 - s) / 2.0, 0.0]
    } else {
        let s = src_aspect / dst_aspect;
        [1.0, s, 0.0, (1.0 - s) / 2.0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect::new(0, 0, 1920, 1080);

    #[test]
    fn no_windows_means_uncovered() {
        assert_eq!(coverage(SCREEN, &[]), 0.0);
    }

    #[test]
    fn maximized_window_covers_everything() {
        assert_eq!(coverage(SCREEN, &[Rect::new(-8, -8, 1928, 1088)]), 1.0);
    }

    #[test]
    fn half_screen_window() {
        let c = coverage(SCREEN, &[Rect::new(0, 0, 960, 1080)]);
        assert!((c - 0.5).abs() < 1e-6);
    }

    #[test]
    fn overlapping_windows_are_not_double_counted() {
        let c = coverage(SCREEN, &[Rect::new(0, 0, 960, 1080), Rect::new(0, 0, 960, 1080)]);
        assert!((c - 0.5).abs() < 1e-6);
    }

    #[test]
    fn two_snapped_halves_cover_everything() {
        let c = coverage(SCREEN, &[Rect::new(0, 0, 960, 1080), Rect::new(960, 0, 1920, 1080)]);
        assert!((c - 1.0).abs() < 1e-6);
    }

    #[test]
    fn windows_on_another_monitor_are_ignored() {
        assert_eq!(coverage(SCREEN, &[Rect::new(1920, 0, 3840, 1080)]), 0.0);
    }

    #[test]
    fn partial_overlap_with_other_monitor_is_clipped() {
        let c = coverage(SCREEN, &[Rect::new(960, 0, 2880, 1080)]);
        assert!((c - 0.5).abs() < 1e-6);
    }

    #[test]
    fn cover_same_aspect_is_identity() {
        assert_eq!(cover_uv(1280, 720, 1920, 1080), [1.0, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn cover_crops_sides_of_wider_source() {
        // 21:9-ish source on 16:9 screen: crop left and right.
        let [su, sv, ou, ov] = cover_uv(2560, 1080, 1920, 1080);
        assert!((su - 0.75).abs() < 1e-6 && sv == 1.0);
        assert!((ou - 0.125).abs() < 1e-6 && ov == 0.0);
    }

    #[test]
    fn cover_crops_top_and_bottom_of_taller_source() {
        let [su, sv, ou, ov] = cover_uv(1080, 1080, 1920, 1080);
        assert!(su == 1.0 && (sv - 0.5625).abs() < 1e-6);
        assert!(ou == 0.0 && (ov - 0.21875).abs() < 1e-6);
    }
}
