//! User configuration, stored as TOML.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The whole config file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub playback: PlaybackConfig,
    pub pause: PauseConfig,
    pub wallpapers: WallpaperAssignments,
    pub library: Library,
    pub widgets: Widgets,
}

/// Overlays drawn on top of every wallpaper.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Widgets {
    pub clock: ClockConfig,
    pub visualiser: VisualiserConfig,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VisualiserStyle {
    /// Bars rising from the edge.
    Bars,
    /// Bars mirrored around the middle line.
    Mirrored,
    /// The waveform as a line.
    Wave,
    /// A dot at the top of each bar.
    Dots,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Edge {
    Bottom,
    Top,
    Center,
}

/// A music visualiser drawn over any wallpaper. Audio is captured only
/// while it is enabled and the wallpaper is playing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VisualiserConfig {
    pub enabled: bool,
    pub style: VisualiserStyle,
    pub position: Edge,
    /// Number of bars, 8 to 128.
    pub bars: u32,
    /// Height as a fraction of the screen, 0.05 to 0.8.
    pub height: f32,
    /// Width as a fraction of the screen, 0.2 to 1.0, centred.
    pub width: f32,
    /// Bottom and top colours of the gradient, RGB.
    pub color_low: [u8; 3],
    pub color_high: [u8; 3],
    /// Colour bars by position on a rainbow instead of the gradient.
    pub rainbow: bool,
    /// 0.1 to 1.0.
    pub opacity: f32,
    /// Gain on the audio, 0.25 to 4.0.
    pub sensitivity: f32,
    /// Bar thickness as a share of each slot, 0.1 to 1.0.
    pub bar_fill: f32,
}

impl Default for VisualiserConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            style: VisualiserStyle::Bars,
            position: Edge::Bottom,
            bars: 48,
            height: 0.22,
            width: 0.8,
            color_low: [34, 211, 238],
            color_high: [217, 70, 239],
            rainbow: false,
            opacity: 0.85,
            sensitivity: 1.0,
            bar_fill: 0.7,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Center,
}

/// A clock and date in a corner of each monitor. It is redrawn once a
/// minute, and not at all while the wallpaper is paused.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClockConfig {
    pub enabled: bool,
    pub hour_24: bool,
    pub show_date: bool,
    pub position: Corner,
    /// Size relative to the default (0.5 to 2.0).
    pub scale: f32,
    /// Text opacity, 0.2 to 1.0.
    pub opacity: f32,
    /// Font family name, any font installed on the system.
    pub font: String,
    /// Weight of the time, 100 (thin) to 900 (black). The date uses
    /// a slightly heavier weight so it stays readable when small.
    pub weight: u16,
    pub italic: bool,
    /// Text colour, RGB.
    pub color: [u8; 3],
    /// A soft drop shadow behind the text.
    pub shadow: bool,
    /// Shadow darkness, 0.1 to 1.0.
    pub shadow_strength: f32,
}

impl Default for ClockConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            hour_24: true,
            show_date: true,
            position: Corner::TopRight,
            scale: 1.0,
            opacity: 0.9,
            font: "Segoe UI".into(),
            weight: 300,
            italic: false,
            color: [255, 255, 255],
            shadow: true,
            shadow_strength: 0.55,
        }
    }
}

/// Wallpapers the user added in the settings app, in the order added.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Library {
    pub items: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PlaybackConfig {
    /// Upper bound on presents per second for animated wallpapers.
    pub fps_cap: u32,
    /// Render scale for shader wallpapers, 0.25 to 1.0.
    pub render_scale: f32,
    /// Seconds spent paused before resources are released.
    pub deep_sleep_after_secs: u32,
    /// Debounce applied to OS events before the policy runs, in milliseconds.
    pub debounce_ms: u32,
}

impl Default for PlaybackConfig {
    fn default() -> Self {
        Self { fps_cap: 30, render_scale: 0.5, deep_sleep_after_secs: 30, debounce_ms: 250 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DisplayPauseMode {
    /// Only the covered monitor pauses.
    PerDisplay,
    /// Any covered monitor pauses all of them.
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BatteryAction {
    Ignore,
    HalveFps,
    Pause,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AppAction {
    /// Pause whenever this app is in the foreground.
    Pause,
    /// Keep playing even if this app is fullscreen or covers the desktop.
    KeepPlaying,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppRule {
    /// Executable file name, matched case-insensitively, e.g. `game.exe`.
    pub process: String,
    pub action: AppAction,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PauseConfig {
    pub pause_on_fullscreen: bool,
    pub pause_when_covered: bool,
    /// Coverage fraction at which a monitor counts as covered.
    pub covered_threshold: f32,
    pub display_mode: DisplayPauseMode,
    pub on_battery: BatteryAction,
    pub pause_on_battery_saver: bool,
    pub pause_on_remote_session: bool,
    pub app_rules: Vec<AppRule>,
}

impl Default for PauseConfig {
    fn default() -> Self {
        Self {
            pause_on_fullscreen: true,
            pause_when_covered: true,
            covered_threshold: 0.95,
            display_mode: DisplayPauseMode::PerDisplay,
            on_battery: BatteryAction::HalveFps,
            pause_on_battery_saver: true,
            pause_on_remote_session: true,
            app_rules: Vec::new(),
        }
    }
}

impl PauseConfig {
    /// The rule for `process`, matched case-insensitively.
    pub fn app_rule(&self, process: &str) -> Option<AppAction> {
        self.app_rules.iter().find(|r| r.process.eq_ignore_ascii_case(process)).map(|r| r.action)
    }
}

/// Which wallpaper shows where.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct WallpaperAssignments {
    /// Used for every monitor without its own entry.
    pub default: Option<PathBuf>,
    /// Monitor id to wallpaper path.
    pub per_monitor: BTreeMap<String, PathBuf>,
}

impl WallpaperAssignments {
    pub fn for_monitor(&self, monitor: &str) -> Option<&Path> {
        self.per_monitor.get(monitor).or(self.default.as_ref()).map(PathBuf::as_path)
    }
}

#[derive(Debug)]
pub enum ConfigError {
    Io(std::io::Error),
    Parse(toml::de::Error),
    Serialize(toml::ser::Error),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::Io(e) => write!(f, "config I/O error: {e}"),
            ConfigError::Parse(e) => write!(f, "config parse error: {e}"),
            ConfigError::Serialize(e) => write!(f, "config write error: {e}"),
        }
    }
}

impl std::error::Error for ConfigError {}

impl Config {
    pub fn from_toml(text: &str) -> Result<Self, ConfigError> {
        let mut cfg: Config = toml::from_str(text).map_err(ConfigError::Parse)?;
        cfg.sanitize();
        Ok(cfg)
    }

    pub fn to_toml(&self) -> Result<String, ConfigError> {
        toml::to_string_pretty(self).map_err(ConfigError::Serialize)
    }

    /// Load from `path`. A missing file gives the defaults.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::from_toml(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(ConfigError::Io(e)),
        }
    }

    /// Write atomically: a temp file next to `path`, then a rename.
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(ConfigError::Io)?;
        }
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, self.to_toml()?).map_err(ConfigError::Io)?;
        std::fs::rename(&tmp, path).map_err(ConfigError::Io)
    }

    /// Clamp values a user might have typed out of range.
    fn sanitize(&mut self) {
        let p = &mut self.playback;
        p.fps_cap = p.fps_cap.clamp(1, 240);
        p.render_scale = if p.render_scale.is_finite() { p.render_scale.clamp(0.25, 1.0) } else { 0.5 };
        p.debounce_ms = p.debounce_ms.clamp(16, 2000);
        let c = &mut self.widgets.clock;
        c.scale = if c.scale.is_finite() { c.scale.clamp(0.5, 2.0) } else { 1.0 };
        c.opacity = if c.opacity.is_finite() { c.opacity.clamp(0.2, 1.0) } else { 0.9 };
        c.weight = c.weight.clamp(100, 900);
        c.shadow_strength = if c.shadow_strength.is_finite() { c.shadow_strength.clamp(0.1, 1.0) } else { 0.55 };
        // A GDI face name is at most 31 characters.
        c.font = c.font.trim().chars().take(31).collect();
        if c.font.is_empty() {
            c.font = "Segoe UI".into();
        }
        let v = &mut self.widgets.visualiser;
        let fix = |x: f32, lo: f32, hi: f32, d: f32| if x.is_finite() { x.clamp(lo, hi) } else { d };
        v.bars = v.bars.clamp(8, 128);
        v.height = fix(v.height, 0.05, 0.8, 0.22);
        v.width = fix(v.width, 0.2, 1.0, 0.8);
        v.opacity = fix(v.opacity, 0.1, 1.0, 0.85);
        v.sensitivity = fix(v.sensitivity, 0.25, 4.0, 1.0);
        v.bar_fill = fix(v.bar_fill, 0.1, 1.0, 0.7);
        let t = &mut self.pause.covered_threshold;
        *t = if t.is_finite() { t.clamp(0.5, 1.0) } else { 0.95 };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_style_parses_and_falls_back() {
        let cfg =
            Config::from_toml("[widgets.clock]\nfont = \"  \"\nweight = 5000\nshadow = false\ncolor = [255, 200, 0]\n")
                .unwrap();
        let c = &cfg.widgets.clock;
        assert_eq!(c.font, "Segoe UI");
        assert_eq!(c.weight, 900);
        assert!(!c.shadow);
        assert_eq!(c.color, [255, 200, 0]);
    }

    #[test]
    fn visualiser_config_parses_and_clamps() {
        let cfg = Config::from_toml(
            "[widgets.visualiser]\nenabled = true\nstyle = \"mirrored\"\nposition = \"top\"\nbars = 1000\ncolor_low = [1, 2, 3]\n",
        )
        .unwrap();
        let v = &cfg.widgets.visualiser;
        assert!(v.enabled);
        assert_eq!(v.style, VisualiserStyle::Mirrored);
        assert_eq!(v.position, Edge::Top);
        assert_eq!(v.bars, 128);
        assert_eq!(v.color_low, [1, 2, 3]);
    }

    #[test]
    fn empty_file_gives_defaults() {
        assert_eq!(Config::from_toml("").unwrap(), Config::default());
    }

    #[test]
    fn round_trips() {
        let mut cfg = Config::default();
        cfg.pause.app_rules.push(AppRule { process: "game.exe".into(), action: AppAction::Pause });
        cfg.wallpapers.default = Some("C:/walls/rain".into());
        cfg.wallpapers.per_monitor.insert(r"\\.\DISPLAY2".into(), "C:/walls/sea.mp4".into());
        let text = cfg.to_toml().unwrap();
        assert_eq!(Config::from_toml(&text).unwrap(), cfg);
    }

    #[test]
    fn parses_hand_written_file() {
        let cfg = Config::from_toml(
            r#"
            [playback]
            fps_cap = 24

            [pause]
            display_mode = "all"
            on_battery = "pause"

            [[pause.app_rules]]
            process = "obs64.exe"
            action = "keep-playing"
            "#,
        )
        .unwrap();
        assert_eq!(cfg.playback.fps_cap, 24);
        assert_eq!(cfg.playback.render_scale, 0.5);
        assert_eq!(cfg.pause.display_mode, DisplayPauseMode::All);
        assert_eq!(cfg.pause.app_rule("OBS64.exe"), Some(AppAction::KeepPlaying));
    }

    #[test]
    fn clamps_out_of_range_values() {
        let cfg = Config::from_toml("[playback]\nfps_cap = 0\nrender_scale = 9.0").unwrap();
        assert_eq!(cfg.playback.fps_cap, 1);
        assert_eq!(cfg.playback.render_scale, 1.0);
    }

    #[test]
    fn rejects_unknown_keys() {
        assert!(Config::from_toml("[playback]\nfsp_cap = 30").is_err());
    }

    #[test]
    fn per_monitor_falls_back_to_default() {
        let mut w = WallpaperAssignments { default: Some("a".into()), ..Default::default() };
        w.per_monitor.insert("M2".into(), "b".into());
        assert_eq!(w.for_monitor("M1"), Some(Path::new("a")));
        assert_eq!(w.for_monitor("M2"), Some(Path::new("b")));
    }
}
