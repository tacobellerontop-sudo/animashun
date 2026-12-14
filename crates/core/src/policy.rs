//! The pause policy: a pure function from system signals to a playback
//! decision for each monitor.
//!
//! The platform layer gathers [`SystemSignals`] when an OS event arrives
//! (after a short debounce) and calls [`decide`]. Nothing here polls or
//! sleeps.

use crate::config::{AppAction, BatteryAction, DisplayPauseMode, PauseConfig};

/// What one monitor's renderer should do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Playback {
    /// Render, presenting at most `fps_cap` frames per second.
    Play { fps_cap: u32 },
    /// Stop presenting but keep resources, so resume is instant.
    Pause,
    /// Stop presenting and release decoders and GPU resources at once.
    /// Used when something heavy (a fullscreen game) needs the machine.
    DeepSleep,
}

impl Playback {
    pub fn is_playing(&self) -> bool {
        matches!(self, Playback::Play { .. })
    }
}

/// Why a decision was made. Shown by `animashun status` and in logs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    Visible,
    UserPaused,
    Locked,
    RemoteSession,
    DisplayOff,
    FullscreenApp,
    BatterySaver,
    OnBattery,
    AppRule(String),
    Covered,
    OtherMonitorCovered,
}

/// The decision for one monitor.
#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    pub monitor: String,
    pub playback: Playback,
    pub reason: Reason,
}

/// Power source reported by the OS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PowerSource {
    #[default]
    Ac,
    Battery,
}

/// Per-monitor signals.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MonitorSignals {
    /// Stable monitor id (the device name on Windows).
    pub id: String,
    /// Fraction of the monitor's work area covered by visible windows.
    pub coverage: f32,
    /// The foreground window is on this monitor.
    pub has_foreground: bool,
}

/// A snapshot of everything the policy looks at.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SystemSignals {
    /// The user paused playback from the tray or CLI.
    pub user_paused: bool,
    pub locked: bool,
    pub remote_session: bool,
    pub display_off: bool,
    /// A Direct3D app is running exclusive or borderless fullscreen.
    pub fullscreen_app: bool,
    pub power: PowerSource,
    pub battery_saver: bool,
    /// Executable name of the foreground window, e.g. `game.exe`.
    pub foreground_process: Option<String>,
    pub monitors: Vec<MonitorSignals>,
}

/// Decide what every monitor should do.
pub fn decide(cfg: &PauseConfig, fps_cap: u32, s: &SystemSignals) -> Vec<Decision> {
    let all = |playback, reason: Reason| -> Vec<Decision> {
        s.monitors.iter().map(|m| Decision { monitor: m.id.clone(), playback, reason: reason.clone() }).collect()
    };

    // Global states first, most severe first.
    if s.user_paused {
        return all(Playback::Pause, Reason::UserPaused);
    }
    if s.locked {
        return all(Playback::DeepSleep, Reason::Locked);
    }
    if s.display_off {
        return all(Playback::DeepSleep, Reason::DisplayOff);
    }
    if s.remote_session && cfg.pause_on_remote_session {
        return all(Playback::DeepSleep, Reason::RemoteSession);
    }

    let app_rule = s.foreground_process.as_deref().and_then(|p| cfg.app_rule(p).map(|a| (p.to_owned(), a)));

    match &app_rule {
        Some((name, AppAction::Pause)) => return all(Playback::Pause, Reason::AppRule(name.clone())),
        Some((_, AppAction::KeepPlaying)) => {}
        None => {
            if s.fullscreen_app && cfg.pause_on_fullscreen {
                return all(Playback::DeepSleep, Reason::FullscreenApp);
            }
        }
    }

    if s.battery_saver && cfg.pause_on_battery_saver {
        return all(Playback::Pause, Reason::BatterySaver);
    }

    let mut cap = fps_cap.max(1);
    let mut visible_reason = Reason::Visible;
    if s.power == PowerSource::Battery {
        match cfg.on_battery {
            BatteryAction::Ignore => {}
            BatteryAction::HalveFps => {
                cap = (cap / 2).max(1);
                visible_reason = Reason::OnBattery;
            }
            BatteryAction::Pause => return all(Playback::Pause, Reason::OnBattery),
        }
    }

    // A KeepPlaying rule for the foreground app overrides coverage too.
    let ignore_coverage = matches!(app_rule, Some((_, AppAction::KeepPlaying)));
    let covered =
        |m: &MonitorSignals| !ignore_coverage && cfg.pause_when_covered && m.coverage >= cfg.covered_threshold;

    match cfg.display_mode {
        DisplayPauseMode::PerDisplay => s
            .monitors
            .iter()
            .map(|m| {
                let (playback, reason) = if covered(m) {
                    (Playback::Pause, Reason::Covered)
                } else {
                    (Playback::Play { fps_cap: cap }, visible_reason.clone())
                };
                Decision { monitor: m.id.clone(), playback, reason }
            })
            .collect(),
        DisplayPauseMode::All => {
            if s.monitors.iter().any(covered) {
                s.monitors
                    .iter()
                    .map(|m| Decision {
                        monitor: m.id.clone(),
                        playback: Playback::Pause,
                        reason: if covered(m) { Reason::Covered } else { Reason::OtherMonitorCovered },
                    })
                    .collect()
            } else {
                all(Playback::Play { fps_cap: cap }, visible_reason)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_monitors() -> SystemSignals {
        SystemSignals {
            monitors: vec![
                MonitorSignals { id: "A".into(), coverage: 0.0, has_foreground: false },
                MonitorSignals { id: "B".into(), coverage: 0.0, has_foreground: false },
            ],
            ..Default::default()
        }
    }

    fn playback(d: &[Decision]) -> Vec<Playback> {
        d.iter().map(|d| d.playback).collect()
    }

    #[test]
    fn plays_when_desktop_visible() {
        let d = decide(&PauseConfig::default(), 30, &two_monitors());
        assert_eq!(playback(&d), vec![Playback::Play { fps_cap: 30 }; 2]);
    }

    #[test]
    fn fullscreen_game_deep_sleeps_everything() {
        let mut s = two_monitors();
        s.fullscreen_app = true;
        let d = decide(&PauseConfig::default(), 30, &s);
        assert_eq!(playback(&d), vec![Playback::DeepSleep; 2]);
        assert_eq!(d[0].reason, Reason::FullscreenApp);
    }

    #[test]
    fn covered_monitor_pauses_alone_in_per_display_mode() {
        let mut s = two_monitors();
        s.monitors[0].coverage = 0.97;
        let d = decide(&PauseConfig::default(), 30, &s);
        assert_eq!(playback(&d), vec![Playback::Pause, Playback::Play { fps_cap: 30 }]);
    }

    #[test]
    fn covered_monitor_pauses_all_in_all_mode() {
        let mut s = two_monitors();
        s.monitors[1].coverage = 1.0;
        let cfg = PauseConfig { display_mode: DisplayPauseMode::All, ..Default::default() };
        let d = decide(&cfg, 30, &s);
        assert_eq!(playback(&d), vec![Playback::Pause; 2]);
        assert_eq!(d[0].reason, Reason::OtherMonitorCovered);
    }

    #[test]
    fn below_threshold_keeps_playing() {
        let mut s = two_monitors();
        s.monitors[0].coverage = 0.9;
        let d = decide(&PauseConfig::default(), 30, &s);
        assert!(d[0].playback.is_playing());
    }

    #[test]
    fn battery_halves_fps_by_default() {
        let mut s = two_monitors();
        s.power = PowerSource::Battery;
        let d = decide(&PauseConfig::default(), 30, &s);
        assert_eq!(d[0].playback, Playback::Play { fps_cap: 15 });
        assert_eq!(d[0].reason, Reason::OnBattery);
    }

    #[test]
    fn battery_saver_pauses() {
        let mut s = two_monitors();
        s.battery_saver = true;
        let d = decide(&PauseConfig::default(), 30, &s);
        assert_eq!(playback(&d), vec![Playback::Pause; 2]);
    }

    #[test]
    fn lock_beats_user_rules() {
        let mut s = two_monitors();
        s.locked = true;
        s.foreground_process = Some("obs64.exe".into());
        let mut cfg = PauseConfig::default();
        cfg.app_rules.push(crate::config::AppRule { process: "obs64.exe".into(), action: AppAction::KeepPlaying });
        let d = decide(&cfg, 30, &s);
        assert_eq!(playback(&d), vec![Playback::DeepSleep; 2]);
    }

    #[test]
    fn keep_playing_rule_overrides_fullscreen_and_coverage() {
        let mut s = two_monitors();
        s.fullscreen_app = true;
        s.monitors[0].coverage = 1.0;
        s.foreground_process = Some("OBS64.EXE".into());
        let mut cfg = PauseConfig::default();
        cfg.app_rules.push(crate::config::AppRule { process: "obs64.exe".into(), action: AppAction::KeepPlaying });
        let d = decide(&cfg, 30, &s);
        assert_eq!(playback(&d), vec![Playback::Play { fps_cap: 30 }; 2]);
    }

    #[test]
    fn pause_rule_pauses_even_when_visible() {
        let mut s = two_monitors();
        s.foreground_process = Some("photoshop.exe".into());
        let mut cfg = PauseConfig::default();
        cfg.app_rules.push(crate::config::AppRule { process: "Photoshop.exe".into(), action: AppAction::Pause });
        let d = decide(&cfg, 30, &s);
        assert_eq!(playback(&d), vec![Playback::Pause; 2]);
        assert_eq!(d[0].reason, Reason::AppRule("photoshop.exe".into()));
    }

    #[test]
    fn user_pause_wins() {
        let mut s = two_monitors();
        s.user_paused = true;
        let d = decide(&PauseConfig::default(), 30, &s);
        assert_eq!(d[0].reason, Reason::UserPaused);
    }
}
