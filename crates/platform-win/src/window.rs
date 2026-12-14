//! The plain Win32 child windows that swap chains present into.

use crate::wide;
use animashun_core::geom::Rect;
use std::sync::Once;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject, HBRUSH};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, MA_NOACTIVATE, RegisterClassW,
    SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, WM_ERASEBKGND, WM_MOUSEACTIVATE, WNDCLASSW, WS_CHILD, WS_CLIPCHILDREN,
    WS_CLIPSIBLINGS, WS_EX_NOACTIVATE, WS_POPUP, WS_VISIBLE,
};
use windows::core::PCWSTR;

const CLASS: &str = "AnimashunWallpaper";

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // The swap chain owns every pixel; skip GDI's erase to avoid flicker.
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn register() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let class = wide(CLASS);
        let hinstance = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(proc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(class.as_ptr()),
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            ..Default::default()
        };
        RegisterClassW(&wc);
    });
}

/// Create a wallpaper window. It starts as a hidden popup; the caller
/// attaches it with [`crate::desktop::DesktopHost::attach`] and then
/// positions it with [`place`].
pub fn create() -> windows::core::Result<HWND> {
    register();
    let class = wide(CLASS);
    let title = wide("Animashun wallpaper");
    unsafe {
        let hinstance = GetModuleHandleW(None)?;
        CreateWindowExW(
            WS_EX_NOACTIVATE,
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
    }
}

/// Turn the popup into a visible child style. Call before `SetParent`.
pub fn make_child(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{GWL_STYLE, SetWindowLongPtrW};
    unsafe {
        SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS).0 as isize);
    }
}

/// Move and size the window to `client_rect` (in parent client coordinates).
pub fn place(hwnd: HWND, client_rect: Rect) -> windows::core::Result<()> {
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            client_rect.left,
            client_rect.top,
            client_rect.width(),
            client_rect.height(),
            SWP_NOACTIVATE | SWP_NOZORDER,
        )
    }
}

pub fn destroy(hwnd: HWND) {
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}
