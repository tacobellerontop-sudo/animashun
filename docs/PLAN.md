# Plan summary

The full plan, with diagrams, is the
[Animashun plan doc](https://claude.ai/artifact/MP74i7wkhrVsX3G3G7rwYJ).
This file records the decisions that shape the code.

## Principles

1. Do no work nobody sees: event-driven pause, zero wakeups while paused.
2. When visible, do the minimum per frame: hardware decode into GPU
   textures, present only on change, capped FPS and render scale.
3. Pay only for what you use: one small always-on process; heavy engines
   (web) and the settings UI are separate on-demand processes.

## Decisions

| Topic | Decision |
| --- | --- |
| Platform | Windows 10 1903+ and 11 first; Linux after v1 |
| Rendering | Native D3D11 + DXGI flip model (not wgpu) on Windows |
| Video | Media Foundation hardware decode, zero-copy into D3D11 |
| Shaders | `naga` translates GLSL/WGSL to HLSL; bytecode cached on disk |
| IPC | Named pipe, one JSON line per message |
| Async runtime | None |
| Settings UI | Separate `egui` app, launched on demand (M5) |
| Web wallpapers | v1.1, WebView2 in its own process |
| License | MIT OR Apache-2.0 |

## Budgets (to be confirmed against Wallpaper Engine in M0)

| State | CPU | RAM (private) | Wakeups/s |
| --- | --- | --- | --- |
| Paused | 0.0% | < 15 MB after trim | 0 |
| Still image | 0.0% | < 10 MB | 0 |
| 1080p30 video | < 1% | < 40 MB | ~30 |

Core binary under 3 MB (enforced in CI).

## Milestones

| | Scope | Gate |
| --- | --- | --- |
| M0 | Attach on both desktop layouts; Wallpaper Engine baseline | Attach works; baseline stored |
| M1 | Workspace, tray, config, pipe, still image, pause engine, deep sleep | 0 wakeups/s while paused |
| M2 | Video player | 1080p30 < 1% CPU, no worse than WE |
| M3 | Shader player | 30-shader corpus translates |
| M4 | Multi-monitor modes, DPI, hotplug, animated images | Two-monitor case no worse than WE |
| M5 | Settings app, CLI polish, import | Core budget unchanged with UI closed |
| M6 | Ship v1 | Every scenario meets budget |

## M0 manual checks (need a real Windows desktop)

- [ ] Windows 10: `animashun set wallpapers\samples\dusk` shows behind the icons
- [ ] Windows 11 23H2 (classic layout): same
- [ ] Windows 11 24H2+ (raised layout): same; icons stay clickable
- [ ] Restart Explorer: wallpaper comes back within a second
- [ ] Maximise a window: `animashun status` shows `pause` / `Covered`; after 30 s `deep-sleep`
- [ ] Start a fullscreen game: `deep-sleep` / `FullscreenApp`
- [ ] Lock the PC and unlock: `deep-sleep` / `Locked`, then back to `play`
- [ ] Process Explorer shows 0 context switches/s for animashund while paused
