//! `animashund`: the always-on core process.
//!
//! One UI thread runs a Win32 message loop that owns the tray icon, the
//! WinEvent hooks, power and session notifications and the pause policy.
//! Each monitor gets a render thread that blocks on a channel between
//! commands. A pipe-server thread blocks on `ConnectNamedPipe`. While
//! nothing changes on screen, none of these threads wake up.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod audio;
#[cfg(windows)]
mod ipc_server;
#[cfg(windows)]
mod log;
#[cfg(windows)]
mod paths;
#[cfg(windows)]
mod players;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod widgets;
#[cfg(windows)]
mod worker;

#[cfg(windows)]
fn main() {
    std::process::exit(app::run());
}

#[cfg(not(windows))]
fn main() {
    eprintln!("animashund currently runs on Windows only. Linux support is planned after v1.");
    std::process::exit(1);
}
