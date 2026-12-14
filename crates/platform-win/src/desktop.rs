//! Attaching windows behind the desktop icons.
//!
//! Explorer draws the icons in a `SHELLDLL_DefView` window. Sending the
//! undocumented message `0x052C` to `Progman` makes Explorer create a
//! `WorkerW` window behind that view, which is where wallpapers live.
//!
//! There are two layouts in the wild:
//!
//! - **Classic** (Windows 10, Windows 11 before 24H2): `SHELLDLL_DefView`
//!   sits inside a top-level `WorkerW`, and the wallpaper `WorkerW` is the
//!   next top-level window after it. We parent to that `WorkerW`.
//! - **Raised desktop** (Windows 11 24H2 and later): `Progman` has
//!   `WS_EX_NOREDIRECTIONBITMAP`, `SHELLDLL_DefView` is a layered child of
//!   `Progman`, and the `WorkerW` is also a child of `Progman`, below it.
//!   We parent to `Progman` and order our window between the icon view
//!   and the `WorkerW`.
//!
//! The layout is detected at runtime, never assumed from the OS version.

use crate::wide;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::MapWindowPoints;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, FindWindowW, GWL_EXSTYLE, GetWindowLongPtrW, SMTO_NORMAL, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SendMessageTimeoutW, SetParent, SetWindowPos, WS_EX_NOREDIRECTIONBITMAP,
};
use windows::core::{BOOL, PCWSTR};

/// Message that asks `Progman` to create the wallpaper `WorkerW`.
const SPAWN_WORKERW: u32 = 0x052C;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Classic,
    RaisedDesktop,
}

/// Where wallpaper windows should be parented.
#[derive(Debug, Clone, Copy)]
pub struct DesktopHost {
    pub layout: Layout,
    /// Window our wallpaper windows become children of.
    pub parent: HWND,
    /// The icon view, used for z-ordering on the raised layout.
    pub icon_view: Option<HWND>,
    /// The wallpaper `WorkerW`, used for z-ordering on the raised layout.
    pub worker: Option<HWND>,
}

fn find(parent: Option<HWND>, after: Option<HWND>, class: &str) -> Option<HWND> {
    let class = wide(class);
    unsafe { FindWindowExW(parent, after, PCWSTR(class.as_ptr()), PCWSTR::null()) }.ok().filter(|h| !h.is_invalid())
}

/// Find (and if needed create) the window behind the desktop icons.
pub fn find_host() -> Option<DesktopHost> {
    let progman_class = wide("Progman");
    let progman = unsafe { FindWindowW(PCWSTR(progman_class.as_ptr()), PCWSTR::null()) }.ok()?;
    if progman.is_invalid() {
        return None;
    }

    // Ask Explorer to create the WorkerW. Harmless if it already exists.
    unsafe {
        let _ = SendMessageTimeoutW(progman, SPAWN_WORKERW, WPARAM(0xD), LPARAM(0x1), SMTO_NORMAL, 1000, None);
    }

    let ex_style = unsafe { GetWindowLongPtrW(progman, GWL_EXSTYLE) } as u32;
    if ex_style & WS_EX_NOREDIRECTIONBITMAP.0 != 0 {
        let icon_view = find(Some(progman), None, "SHELLDLL_DefView");
        let worker = find(Some(progman), None, "WorkerW");
        return Some(DesktopHost { layout: Layout::RaisedDesktop, parent: progman, icon_view, worker });
    }

    // Classic: find the top-level window holding SHELLDLL_DefView, then the
    // WorkerW that follows it.
    let mut worker: Option<HWND> = None;
    unsafe extern "system" fn cb(top: HWND, data: LPARAM) -> BOOL {
        if find(Some(top), None, "SHELLDLL_DefView").is_some() {
            let out = unsafe { &mut *(data.0 as *mut Option<HWND>) };
            *out = find(None, Some(top), "WorkerW");
        }
        true.into()
    }
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut worker as *mut _ as isize));
    }
    // Some builds never create a separate WorkerW; Progman itself works.
    let parent = worker.unwrap_or(progman);
    Some(DesktopHost { layout: Layout::Classic, parent, icon_view: None, worker })
}

impl DesktopHost {
    /// Make `child` a child of the host and put it in the right z-order.
    pub fn attach(&self, child: HWND) -> windows::core::Result<()> {
        crate::window::make_child(child);
        unsafe {
            SetParent(child, Some(self.parent))?;
            if self.layout == Layout::RaisedDesktop {
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
                // Inserting "after" a window places it below that window.
                if let Some(view) = self.icon_view {
                    SetWindowPos(child, Some(view), 0, 0, 0, 0, flags)?;
                }
                if let Some(worker) = self.worker {
                    SetWindowPos(worker, Some(child), 0, 0, 0, 0, flags)?;
                }
            }
        }
        Ok(())
    }

    /// Convert a rectangle in virtual-screen coordinates into the host's
    /// client coordinates, for positioning a child window.
    pub fn screen_to_client(&self, r: animashun_core::geom::Rect) -> animashun_core::geom::Rect {
        let mut pts = [POINT { x: r.left, y: r.top }, POINT { x: r.right, y: r.bottom }];
        unsafe {
            MapWindowPoints(None, Some(self.parent), &mut pts);
        }
        animashun_core::geom::Rect::new(pts[0].x, pts[0].y, pts[1].x, pts[1].y)
    }
}
