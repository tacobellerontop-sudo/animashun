//! Gathering a [`SystemSignals`] snapshot.
//!
//! Called only after a debounced OS event, never on a timer while idle.

use crate::monitors::{Monitor, to_rect};
use animashun_core::geom::{self, Rect};
use animashun_core::policy::{MonitorSignals, PowerSource, SystemSignals};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromWindow};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GetClassNameW, GetForegroundWindow, GetWindowLongPtrW, GetWindowThreadProcessId,
    IsIconic, IsWindowVisible, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};
use windows::core::{BOOL, PWSTR};

/// Session and power state tracked from notifications, since some of it
/// cannot be queried cheaply.
#[derive(Debug, Clone, Copy, Default)]
pub struct SessionState {
    pub user_paused: bool,
    pub locked: bool,
    pub remote_session: bool,
    pub display_off: bool,
}

/// Shell and desktop windows that are always "visible" but never cover
/// the wallpaper.
const IGNORED_CLASSES: &[&str] = &[
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "AnimashunWallpaper",
    "AnimashunCore",
    "Windows.UI.Core.CoreWindow",
];

fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked: u32 = 0;
    unsafe {
        DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, size_of::<u32>() as u32).is_ok()
            && cloaked != 0
    }
}

/// The window's visible frame, without the invisible resize borders.
fn frame_rect(hwnd: HWND) -> Option<Rect> {
    let mut r = RECT::default();
    unsafe {
        DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, size_of::<RECT>() as u32)
            .ok()?;
    }
    Some(to_rect(r))
}

/// Visible, opaque-ish top-level windows that can hide the wallpaper.
pub fn covering_windows() -> Vec<Rect> {
    let mut out: Vec<Rect> = Vec::new();
    unsafe extern "system" fn cb(hwnd: HWND, data: LPARAM) -> BOOL {
        let out = unsafe { &mut *(data.0 as *mut Vec<Rect>) };
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() || is_cloaked(hwnd) {
                return true.into();
            }
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            // Click-through overlays and tool palettes do not hide the desktop.
            if ex & WS_EX_TRANSPARENT.0 != 0 || ex & WS_EX_TOOLWINDOW.0 != 0 {
                return true.into();
            }
        }
        let class = class_name(hwnd);
        if IGNORED_CLASSES.contains(&class.as_str()) {
            return true.into();
        }
        if let Some(r) = frame_rect(hwnd)
            && !r.is_empty()
        {
            out.push(r);
        }
        true.into()
    }
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut out as *mut _ as isize));
    }
    out
}

/// Executable file name of the process that owns `hwnd`, e.g. `game.exe`.
pub fn process_name(hwnd: HWND) -> Option<String> {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 {
        return None;
    }
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        if !ok {
            return None;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        path.rsplit(['\\', '/']).next().map(str::to_owned)
    }
}

/// True when a Direct3D app runs fullscreen, or the foreground window
/// fills its whole monitor (borderless fullscreen games and video).
fn fullscreen_app(foreground: HWND, monitors: &[Monitor]) -> bool {
    if unsafe { SHQueryUserNotificationState() } == Ok(QUNS_RUNNING_D3D_FULL_SCREEN) {
        return true;
    }
    if foreground.is_invalid() || IGNORED_CLASSES.contains(&class_name(foreground).as_str()) {
        return false;
    }
    let Some(r) = frame_rect(foreground) else { return false };
    let mon = unsafe { MonitorFromWindow(foreground, MONITOR_DEFAULTTONULL) };
    monitors.iter().any(|m| m.handle == mon.0 as isize && r.contains(&m.bounds))
}

fn power() -> (PowerSource, bool) {
    let mut st = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut st) }.is_err() {
        return (PowerSource::Ac, false);
    }
    // ACLineStatus: 0 offline, 1 online, 255 unknown. SystemStatusFlag bit 0: battery saver.
    let source = if st.ACLineStatus == 0 { PowerSource::Battery } else { PowerSource::Ac };
    (source, st.SystemStatusFlag & 1 != 0)
}

/// Build a full snapshot.
pub fn gather(monitors: &[Monitor], session: SessionState) -> SystemSignals {
    let foreground = unsafe { GetForegroundWindow() };
    let fg_monitor = unsafe { MonitorFromWindow(foreground, MONITOR_DEFAULTTONULL) }.0 as isize;
    let windows = covering_windows();
    let (power, battery_saver) = power();
    SystemSignals {
        user_paused: session.user_paused,
        locked: session.locked,
        remote_session: session.remote_session,
        display_off: session.display_off,
        fullscreen_app: fullscreen_app(foreground, monitors),
        power,
        battery_saver,
        foreground_process: if foreground.is_invalid() { None } else { process_name(foreground) },
        monitors: monitors
            .iter()
            .map(|m| MonitorSignals {
                id: m.id.clone(),
                coverage: geom::coverage(m.work_area, &windows),
                has_foreground: m.handle == fg_monitor,
            })
            .collect(),
    }
}
