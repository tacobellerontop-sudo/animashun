//! Windows integration for Animashun.
//!
//! - [`desktop`] finds the window behind the desktop icons and parents our
//!   wallpaper windows to it, on both the classic and the newer Windows 11
//!   desktop layouts.
//! - [`monitors`] enumerates displays.
//! - [`hooks`] installs out-of-context WinEvent hooks that wake the core
//!   only when something on screen changes. There is no polling.
//! - [`signals`] gathers a [`animashun_core::SystemSignals`] snapshot.
//! - [`system`] holds process-level helpers: DPI awareness, single
//!   instance, working-set trim, power and session notifications.
//!
//! On non-Windows targets this crate is empty, so the workspace still
//! builds and the core tests run everywhere.
#![cfg(windows)]

pub mod desktop;
pub mod hooks;
pub mod monitors;
pub mod signals;
pub mod system;
pub mod window;

pub use windows::Win32::Foundation::HWND;

/// Encode a Rust string as a NUL-terminated UTF-16 buffer.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// An `HWND` that can cross threads. Window handles are plain identifiers;
/// it is the caller's job to use them only with thread-safe APIs (DXGI
/// swap chains and `PostMessage` are).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SendHwnd(pub isize);

impl SendHwnd {
    pub fn new(hwnd: HWND) -> Self {
        Self(hwnd.0 as isize)
    }

    pub fn hwnd(self) -> HWND {
        HWND(self.0 as *mut core::ffi::c_void)
    }
}
