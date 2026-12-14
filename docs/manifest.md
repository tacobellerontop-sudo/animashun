# Wallpaper manifest (`wallpaper.toml`)

```toml
title = "Rain on glass"      # required
kind = "video"               # image | animated-image | video | shader | web
entry = "rain.mp4"           # required, relative to this folder
author = "Someone"           # optional
license = "CC-BY-4.0"        # optional, SPDX id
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
