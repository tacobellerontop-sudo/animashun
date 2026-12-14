//! Platform-independent core of Animashun.
//!
//! Nothing in this crate touches the OS. It holds the config and manifest
//! formats, the pause policy (a pure function from system signals to
//! per-monitor playback decisions), rectangle coverage maths and the IPC
//! message types. Keeping it pure makes the important logic testable on
//! any platform.

pub mod audio;
pub mod clock;
pub mod config;
pub mod geom;
pub mod ipc;
pub mod manifest;
pub mod policy;

pub use config::Config;
pub use manifest::{Wallpaper, WallpaperKind};
pub use policy::{Decision, Playback, SystemSignals};
