# Wallpaper manifest (`wallpaper.toml`)

```toml
title = "Rain on glass"      # required
kind = "video"               # image | animated-image | video | shader | web
entry = "rain.mp4"           # required, relative to this folder
author = "Someone"           # optional
license = "CC-BY-4.0"        # optional, SPDX id
description = "One line"     # optional; shown in settings
preview = "preview.jpg"      # optional; also the fallback if the player fails

[defaults]                   # optional overrides of the global settings
fps_cap = 24
render_scale = 0.75
```

Dropping a single file instead of a folder creates the manifest on the fly:
the title is the file name and the kind comes from the extension.

| Extensions | Kind |
| --- | --- |
| png, jpg, jpeg, bmp, webp | image |
| gif, apng | animated-image |
| mp4, m4v, mov, webm, mkv, wmv, avi | video |
| glsl, frag, wgsl, hlsl | shader |
| html, htm | web |

## Shader uniforms

Shaders get the Shadertoy uniforms `iResolution`, `iTime`, `iTimeDelta`,
`iFrame`, `iFrameRate`, `iMouse` (always zero for now) and `iDate`.
WGSL reads the same values from `globals` (`globals.time`, ...).

## Music visualisers

A shader that calls any of these helpers becomes a visualiser. Animashun
then captures what your speakers play (WASAPI loopback), but only while
that wallpaper is visible; pausing it stops the capture.

| GLSL / HLSL | WGSL | Returns |
| --- | --- | --- |
| `audioSpectrum(x)` | `audio_spectrum(x)` | Loudness, 0 to 1, of the band at `x` (0 = 30 Hz, 1 = 16 kHz, log-spaced, 64 bands) |
| `audioWave(x)` | `audio_wave(x)` | The latest waveform at `x`, -1 to 1 |
| `audioLevel()` | `audio_level()` | Overall level, 0 to 1 |
| `iAudioLevel` | `audio.level` | `vec4`: overall, bass, mids, treble |

See `wallpapers/samples/equalizer`.
