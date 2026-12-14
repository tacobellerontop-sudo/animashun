//! Process-level helpers and power/session notifications.

use crate::wide;
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::System::Power::{POWERBROADCAST_SETTING, RegisterPowerSettingNotification};
use windows::Win32::System::RemoteDesktop::{NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification};
use windows::Win32::System::SystemServices::{
    GUID_ACDC_POWER_SOURCE, GUID_CONSOLE_DISPLAY_STATE, GUID_POWER_SAVING_STATUS,
};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, SetProcessWorkingSetSize};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{
    DEVICE_NOTIFY_WINDOW_HANDLE, GetSystemMetrics, PBT_POWERSETTINGCHANGE, RegisterWindowMessageW, SM_REMOTESESSION,
};
use windows::core::PCWSTR;

/// Opt in to per-monitor DPI v2 so monitor rectangles are in real pixels.
pub fn enable_per_monitor_dpi() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// Held for the life of the process. `None` means another copy is running.
pub struct SingleInstance(#[allow(dead_code)] HANDLE);

pub fn single_instance(name: &str) -> Option<SingleInstance> {
    let name = wide(name);
    let handle = unsafe { CreateMutexW(None, true, PCWSTR(name.as_ptr())) }.ok()?;
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return None;
    }
    Some(SingleInstance(handle))
}

/// Ask Windows to page out everything not in active use. Called when the
/// renderers go into deep sleep, so the paused footprint is minimal.
pub fn trim_working_set() {
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

pub fn is_remote_session() -> bool {
    unsafe { GetSystemMetrics(SM_REMOTESESSION) != 0 }
}

/// The message Explorer broadcasts after it restarts.
pub fn taskbar_created_message() -> u32 {
    let name = wide("TaskbarCreated");
    unsafe { RegisterWindowMessageW(PCWSTR(name.as_ptr())) }
}

/// Subscribe `hwnd` to display, power source, battery saver and session
/// notifications. They arrive as `WM_POWERBROADCAST` and
/// `WM_WTSSESSION_CHANGE`.
pub fn register_notifications(hwnd: HWND) {
    unsafe {
        for guid in [&GUID_CONSOLE_DISPLAY_STATE, &GUID_ACDC_POWER_SOURCE, &GUID_POWER_SAVING_STATUS] {
            let _ = RegisterPowerSettingNotification(HANDLE(hwnd.0), guid, DEVICE_NOTIFY_WINDOW_HANDLE);
        }
        let _ = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerEvent {
    DisplayOn,
    DisplayOff,
    /// Power source or battery saver changed; re-query on the next policy run.
    PowerChanged,
}

/// Decode a `WM_POWERBROADCAST`.
pub fn parse_power_broadcast(wparam: WPARAM, lparam: LPARAM) -> Option<PowerEvent> {
    if wparam.0 as u32 != PBT_POWERSETTINGCHANGE || lparam.0 == 0 {
        return None;
    }
    let setting = unsafe { &*(lparam.0 as *const POWERBROADCAST_SETTING) };
    if setting.PowerSetting == GUID_CONSOLE_DISPLAY_STATE {
        // 0 off, 1 on, 2 dimmed. Dimmed still shows the wallpaper.
        let state = setting.Data[0];
        Some(if state == 0 { PowerEvent::DisplayOff } else { PowerEvent::DisplayOn })
    } else {
        Some(PowerEvent::PowerChanged)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEvent {
    Locked,
    Unlocked,
    RemoteConnected,
    RemoteDisconnected,
}

/// Decode a `WM_WTSSESSION_CHANGE`.
pub fn parse_session_change(wparam: WPARAM) -> Option<SessionEvent> {
    // Values from WtsApi32.h.
    match wparam.0 {
        0x7 => Some(SessionEvent::Locked),
        0x8 => Some(SessionEvent::Unlocked),
        0x3 => Some(SessionEvent::RemoteConnected),
        0x4 => Some(SessionEvent::RemoteDisconnected),
        _ => None,
    }
}

/// A job object that kills every process in it when the core exits, so
/// helper processes (settings app, web host) never outlive it. This
/// replaces a separate watchdog process at no running cost.
pub struct ChildJob(HANDLE);

// SAFETY: a job handle is a kernel object handle, usable from any thread.
unsafe impl Send for ChildJob {}

impl ChildJob {
    pub fn new() -> windows::core::Result<Self> {
        use windows::Win32::System::JobObjects::{
            CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectExtendedLimitInformation, SetInformationJobObject,
        };
        unsafe {
            let job = CreateJobObjectW(None, PCWSTR::null())?;
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )?;
            Ok(Self(job))
        }
    }

    /// Put a spawned child into the job.
    pub fn adopt(&self, child: &std::process::Child) -> windows::core::Result<()> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::System::JobObjects::AssignProcessToJobObject;
        unsafe { AssignProcessToJobObject(self.0, HANDLE(child.as_raw_handle())) }
    }
}
