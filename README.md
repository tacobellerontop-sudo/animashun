# Animashun

A lightweight animated wallpaper engine for Windows, written in Rust.

The core idea: **do no work nobody sees.** When the desktop is covered,
locked, switched off or behind a fullscreen game, Animashun sleeps on a
blocked OS wait, with no timers, no polling and no presents. When the
desktop is visible it does the minimum per frame.

The full plan, budgets and milestones are in the
[project plan](https://claude.ai/artifact/MP74i7wkhrVsX3G3G7rwYJ), summarised in
[docs/PLAN.md](docs/PLAN.md).

## Status

M1 to M5 are implemented, plus a clock widget, music visualisers and
previews in settings. Each compiles and passes CI on Windows. Still
images and two animated kinds have been confirmed on a real desktop.

| Works now | Coming |
| --- | --- |
| Still images (PNG, JPEG, WebP, BMP) | Span and duplicate multi-monitor modes |
| Video (MP4, WebM, MOV, ...) with Media Foundation hardware decoding | Resume cross-fade |
| Shaders: Shadertoy-style GLSL, WGSL or HLSL, rendered at reduced scale | Shader mouse input, `iChannel` textures |
| Animated GIF, APNG and animated WebP | Benchmarks against Wallpaper Engine (M6) |
| One window per monitor behind the desktop icons | Installer (M6) |
| Event-driven pause: fullscreen apps, covered desktop, lock, display off, remote desktop, battery saver, per-app rules | Web wallpapers (v1.1) |
| Deep sleep: decoders and GPU memory released, working set trimmed | |
| Tray icon, CLI, TOML config, settings app (tray → Settings…) with thumbnail previews | |
| Music visualisers: shaders that react to what your speakers play | |
| Visualiser widget over any wallpaper: bars, mirrored, dots or wave, with colours, size and sensitivity | |
| Clock and date widget over any wallpaper, redrawn once a minute | |

Try the samples: `animashun set wallpapers\samples\plasma` (shader),
`...\equalizer`, `...\pulse` or `...\aurora-bars` (music visualisers),
`...\ripples` (GIF) or `...\dusk` (still image). The samples also show up
in the settings library as built-ins.

## Use

```text
animashund.exe                       start the background process (tray icon)
animashun set C:\walls\dusk          set a package folder or a single file
animashun set C:\walls\sea.png --monitor \\.\DISPLAY2
animashun status                     what each monitor is doing and why
animashun pause | resume | reload | quit
```

Config lives in `%APPDATA%\animashun\config.toml` (tray → *Open config file*).
The log is `%LOCALAPPDATA%\animashun\animashund.log`.

```toml
[playback]
fps_cap = 30                # upper bound for animated wallpapers
render_scale = 0.5          # shaders render at this scale, then upscale
deep_sleep_after_secs = 30  # paused this long -> release GPU memory
debounce_ms = 250

[pause]
pause_on_fullscreen = true
pause_when_covered = true
covered_threshold = 0.95
display_mode = "per-display"   # or "all"
on_battery = "halve-fps"        # "ignore" | "halve-fps" | "pause"
pause_on_battery_saver = true
pause_on_remote_session = true

[widgets.clock]
enabled = true
hour_24 = true
show_date = true
position = "top-right"          # top-left | top-right | bottom-left | bottom-right | center
scale = 1.0
opacity = 0.9
font = "Segoe UI"               # any installed font
weight = 300                    # 100 thin ... 900 black
italic = false
color = [255, 255, 255]
shadow = true
shadow_strength = 0.55

[widgets.visualiser]
enabled = false
style = "bars"                  # bars | mirrored | dots | wave
position = "bottom"             # bottom | center | top
bars = 48
height = 0.22                   # share of the screen
width = 0.8
color_low = [34, 211, 238]
color_high = [217, 70, 239]
rainbow = false
opacity = 0.85
sensitivity = 1.0
bar_fill = 0.7

[[pause.app_rules]]
process = "obs64.exe"
action = "keep-playing"         # or "pause"
```

## Wallpaper packages

A folder with a `wallpaper.toml` and its files. See
[docs/manifest.md](docs/manifest.md) and `wallpapers/samples/`. A single
file also works; its type comes from the extension.

## Build

```text
cargo build --release --workspace
cargo build --release -p animashund
```

The second command rebuilds the core on its own. Without it, Cargo's
feature unification links the CLI's shader translator into the core too.
The core runs `animashun.exe` to translate shaders on a cache miss, so keep
both executables in the same folder.

Windows 10 1903 or later. The core library and CLI also build and test on
Linux (`cargo test --workspace`); the background process is Windows-only
until Linux support lands after v1.

## Layout

| Path | What |
| --- | --- |
| `crates/core` | Config, manifests, pause policy, coverage maths, IPC messages. No OS code; fully unit-tested. |
| `crates/platform-win` | Attach behind the desktop icons, monitors, WinEvent hooks, power and session signals |
| `crates/render-d3d11` | Flip-model swap chain presenter |
| `apps/animashund` | The always-on core process |
| `apps/animashun` | The CLI |
| `apps/animashun-ui` | Settings app (egui), runs only while open |
| `crates/player-video` | Media Foundation hardware video decoding |
| `crates/shader` | GLSL/WGSL to HLSL translation with naga |

## Credits and license

The architecture draws on ideas from [Lively Wallpaper](https://github.com/rocksdanister/lively)
(GPL-3.0). No Lively code or assets are used. Animashun is dual-licensed
under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
