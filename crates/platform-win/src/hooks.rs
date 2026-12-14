//! Out-of-context WinEvent hooks.
//!
//! The hooks run on the thread that installs them, inside its message
//! loop, so they cost nothing while nothing changes on screen. Each
//! relevant event posts [`WM_SIGNALS_CHANGED`] to the core's window, which
//! debounces it with a one-shot timer before re-running the policy.

use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE,
    EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART, GA_ROOT,
    GetAncestor, OBJID_WINDOW, PostMessageW, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_APP,
};

/// Posted to the target window when something that affects the pause
/// policy may have changed.
pub const WM_SIGNALS_CHANGED: u32 = WM_APP + 1;

static TARGET: AtomicIsize = AtomicIsize::new(0);

unsafe extern "system" fn on_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    // Only whole top-level windows matter: skip carets, cursors, scroll
    // bars and child controls, which are the bulk of these events.
    if event != EVENT_SYSTEM_FOREGROUND {
        if id_object != OBJID_WINDOW.0 || id_child != CHILDID_SELF as i32 || hwnd.is_invalid() {
            return;
        }
        if unsafe { GetAncestor(hwnd, GA_ROOT) } != hwnd {
            return;
        }
    }
    let target = TARGET.load(Ordering::Relaxed);
    if target != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(target as *mut _)), WM_SIGNALS_CHANGED, WPARAM(event as usize), LPARAM(0));
        }
    }
}

/// Installed hooks. Dropping this removes them.
pub struct Hooks(Vec<HWINEVENTHOOK>);

/// Install the hooks. Must be called on a thread that runs a message loop.
pub fn install(target: HWND) -> Hooks {
    TARGET.store(target.0 as isize, Ordering::Relaxed);
    let ranges = [
        (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
        (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
        (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE), // destroy, show, hide
        (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
        (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
    ];
    let hooks = ranges
        .iter()
        .map(|&(min, max)| unsafe {
            SetWinEventHook(min, max, None, Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS)
        })
        .filter(|h| !h.is_invalid())
        .collect();
    Hooks(hooks)
}

impl Drop for Hooks {
    fn drop(&mut self) {
        for h in self.0.drain(..) {
            unsafe {
                let _ = UnhookWinEvent(h);
            }
        }
        TARGET.store(0, Ordering::Relaxed);
    }
}
