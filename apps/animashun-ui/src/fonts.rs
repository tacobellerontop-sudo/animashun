//! Installed font families, for the clock's font picker.

use windows::Win32::Foundation::LPARAM;
use windows::Win32::Graphics::Gdi::{DEFAULT_CHARSET, EnumFontFamiliesExW, GetDC, LOGFONTW, ReleaseDC, TEXTMETRICW};

unsafe extern "system" fn collect(font: *const LOGFONTW, _: *const TEXTMETRICW, _: u32, out: LPARAM) -> i32 {
    unsafe {
        let names = &mut *(out.0 as *mut Vec<String>);
        let face = &(*font).lfFaceName;
        let len = face.iter().position(|&c| c == 0).unwrap_or(face.len());
        let name = String::from_utf16_lossy(&face[..len]);
        // '@' names are the vertical variants of CJK fonts.
        if !name.is_empty() && !name.starts_with('@') {
            names.push(name);
        }
    }
    1
}

/// Sorted, de-duplicated family names. Empty if GDI refuses.
pub fn installed() -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    unsafe {
        let dc = GetDC(None);
        if dc.is_invalid() {
            return names;
        }
        let query = LOGFONTW { lfCharSet: DEFAULT_CHARSET, ..Default::default() };
        EnumFontFamiliesExW(dc, &query, Some(collect), LPARAM(&mut names as *mut Vec<String> as isize), 0);
        ReleaseDC(None, dc);
    }
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}
