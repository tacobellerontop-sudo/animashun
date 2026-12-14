//! Shader wallpaper translation.
//!
//! Wallpapers are written in the Shadertoy style: a `mainImage` function
//! that gets a pixel coordinate and returns a colour. We wrap the user's
//! code in a small header that declares the standard uniforms, then
//! translate GLSL or WGSL to HLSL with `naga`, ready for `D3DCompile`
//! with the `ps_5_0` profile. This crate is pure Rust and platform
//! independent, so translation is tested everywhere.
//!
//! The uniform block layout is fixed and matches [`Globals`].

#[cfg(feature = "translate")]
use naga::back::hlsl;
#[cfg(feature = "translate")]
use naga::valid::{Capabilities, ValidationFlags, Validator};

/// Uniforms every shader wallpaper can read. `repr(C)` and 16-byte
/// aligned to match the std140 / HLSL cbuffer layout of the header.
#[repr(C, align(16))]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Globals {
    /// Render target size in pixels; z is the pixel aspect ratio (1.0).
    pub resolution: [f32; 3],
    /// Seconds since the wallpaper started.
    pub time: f32,
    /// Shadertoy `iMouse`: xy current position, zw click position.
    pub mouse: [f32; 4],
    pub time_delta: f32,
    pub frame: i32,
    pub frame_rate: f32,
    pub _pad: f32,
    /// Year, month (0-based), day, seconds since midnight.
    pub date: [f32; 4],
}

impl Globals {
    pub fn as_bytes(&self) -> &[u8] {
        // SAFETY: plain-old-data, no padding beyond the explicit field.
        unsafe { std::slice::from_raw_parts((self as *const Self).cast(), size_of::<Self>()) }
    }
}

/// Number of spectrum bands and waveform samples shaders can read.
pub const AUDIO_BANDS: usize = 64;

/// Audio uniforms for music visualiser wallpapers, bound at `b1`. Only
/// wallpapers that call one of the `audio*` helpers get these, and only
/// they make the core capture what the speakers are playing.
#[repr(C, align(16))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Audio {
    /// Loudness of 64 log-spaced bands from 30 Hz to 16 kHz, 0 to 1.
    pub spectrum: [f32; AUDIO_BANDS],
    /// The most recent samples, -1 to 1.
    pub wave: [f32; AUDIO_BANDS],
    /// Overall level, bass, mids and treble, 0 to 1.
    pub level: [f32; 4],
}

impl Default for Audio {
    fn default() -> Self {
        Self { spectrum: [0.0; AUDIO_BANDS], wave: [0.0; AUDIO_BANDS], level: [0.0; 4] }
    }
}

impl Audio {
    pub fn as_bytes(&self) -> &[u8] {
        // SAFETY: plain-old-data made only of f32s.
        unsafe { std::slice::from_raw_parts((self as *const Self).cast(), size_of::<Self>()) }
    }
}

/// Whether a shader's source reads the audio uniforms, so the core
/// knows to capture audio for it.
pub fn uses_audio(source: &str) -> bool {
    ["audioSpectrum", "audioWave", "audioLevel", "audio_spectrum", "audio_wave", "audio_level", "iAudio"]
        .iter()
        .any(|name| source.contains(name))
}

/// Source language of a shader wallpaper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    /// Shadertoy GLSL: `void mainImage(out vec4 fragColor, in vec2 fragCoord)`.
    Glsl,
    /// WGSL: `fn main_image(frag_coord: vec2<f32>) -> vec4<f32>`,
    /// reading uniforms from `globals`.
    Wgsl,
    /// HLSL: `float4 main_image(float2 fragCoord)`, reading the
    /// Shadertoy-named uniforms (`iTime`, `iResolution`, ...).
    Hlsl,
}

impl Language {
    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.to_ascii_lowercase().as_str() {
            "glsl" | "frag" => Some(Language::Glsl),
            "wgsl" => Some(Language::Wgsl),
            "hlsl" => Some(Language::Hlsl),
            _ => None,
        }
    }
}

/// HLSL ready to compile.
#[derive(Debug, Clone)]
pub struct Translated {
    pub hlsl: String,
    /// Entry point to pass to the compiler.
    pub entry: String,
}

#[cfg(feature = "translate")]
const GLSL_HEADER: &str = r#"#version 450
layout(set = 0, binding = 0) uniform AnimashunGlobals {
    vec3 iResolution;
    float iTime;
    vec4 iMouse;
    float iTimeDelta;
    int iFrame;
    float iFrameRate;
    float _animashun_pad;
    vec4 iDate;
};
layout(set = 0, binding = 1) uniform AnimashunAudio {
    vec4 iAudioSpectrum[16];
    vec4 iAudioWave[16];
    vec4 iAudioLevel;
};
float audioSpectrum(float x) {
    int i = clamp(int(x * 64.0), 0, 63);
    return iAudioSpectrum[i / 4][i % 4];
}
float audioWave(float x) {
    int i = clamp(int(x * 64.0), 0, 63);
    return iAudioWave[i / 4][i % 4];
}
float audioLevel() { return iAudioLevel.x; }
layout(location = 0) out vec4 _animashun_out;
#line 1
"#;

#[cfg(feature = "translate")]
const GLSL_FOOTER: &str = r#"
void main() {
    vec4 color = vec4(0.0, 0.0, 0.0, 1.0);
    mainImage(color, vec2(gl_FragCoord.x, iResolution.y - gl_FragCoord.y));
    _animashun_out = vec4(color.rgb, 1.0);
}
"#;

#[cfg(feature = "translate")]
const WGSL_HEADER: &str = r#"struct Globals {
    resolution: vec3<f32>,
    time: f32,
    mouse: vec4<f32>,
    time_delta: f32,
    frame: i32,
    frame_rate: f32,
    _pad: f32,
    date: vec4<f32>,
};
@group(0) @binding(0) var<uniform> globals: Globals;
struct Audio {
    spectrum: array<vec4<f32>, 16>,
    wave: array<vec4<f32>, 16>,
    level: vec4<f32>,
};
@group(0) @binding(1) var<uniform> audio: Audio;
fn audio_spectrum(x: f32) -> f32 {
    let i = clamp(i32(x * 64.0), 0, 63);
    return audio.spectrum[i / 4][i % 4];
}
fn audio_wave(x: f32) -> f32 {
    let i = clamp(i32(x * 64.0), 0, 63);
    return audio.wave[i / 4][i % 4];
}
fn audio_level() -> f32 { return audio.level.x; }
"#;

#[cfg(feature = "translate")]
const WGSL_FOOTER: &str = r#"
@fragment
fn animashun_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let c = main_image(vec2<f32>(pos.x, globals.resolution.y - pos.y));
    return vec4<f32>(c.rgb, 1.0);
}
"#;

#[cfg(feature = "translate")]
const HLSL_HEADER: &str = r#"cbuffer AnimashunGlobals : register(b0) {
    float3 iResolution;
    float iTime;
    float4 iMouse;
    float iTimeDelta;
    int iFrame;
    float iFrameRate;
    float _animashun_pad;
    float4 iDate;
};
cbuffer AnimashunAudio : register(b1) {
    float4 iAudioSpectrum[16];
    float4 iAudioWave[16];
    float4 iAudioLevel;
};
float audioSpectrum(float x) { int i = clamp(int(x * 64.0), 0, 63); return iAudioSpectrum[i / 4][i % 4]; }
float audioWave(float x) { int i = clamp(int(x * 64.0), 0, 63); return iAudioWave[i / 4][i % 4]; }
float audioLevel() { return iAudioLevel.x; }
#line 1
"#;

#[cfg(feature = "translate")]
const HLSL_FOOTER: &str = r#"
float4 animashun_main(float4 pos : SV_Position) : SV_Target {
    float4 c = main_image(float2(pos.x, iResolution.y - pos.y));
    return float4(c.rgb, 1.0);
}
"#;

/// Translate a shader wallpaper's source to HLSL.
#[cfg(feature = "translate")]
pub fn translate(language: Language, source: &str) -> Result<Translated, String> {
    match language {
        Language::Hlsl => {
            if !source.contains("main_image") {
                return Err("HLSL wallpapers must define float4 main_image(float2 fragCoord)".into());
            }
            Ok(Translated { hlsl: format!("{HLSL_HEADER}{source}{HLSL_FOOTER}"), entry: "animashun_main".into() })
        }
        Language::Glsl => {
            if !source.contains("mainImage") {
                return Err("GLSL wallpapers must define void mainImage(out vec4 fragColor, in vec2 fragCoord)".into());
            }
            if source.contains("iChannel") {
                return Err("iChannel textures are not supported yet".into());
            }
            let full = format!("{GLSL_HEADER}{source}{GLSL_FOOTER}");
            let options = naga::front::glsl::Options::from(naga::ShaderStage::Fragment);
            let module =
                naga::front::glsl::Frontend::default().parse(&options, &full).map_err(|e| e.emit_to_string(&full))?;
            to_hlsl(&module, &full)
        }
        Language::Wgsl => {
            if !source.contains("main_image") {
                return Err("WGSL wallpapers must define fn main_image(frag_coord: vec2<f32>) -> vec4<f32>".into());
            }
            let full = format!("{WGSL_HEADER}{source}{WGSL_FOOTER}");
            let module = naga::front::wgsl::parse_str(&full).map_err(|e| e.emit_to_string(&full))?;
            to_hlsl(&module, &full)
        }
    }
}

#[cfg(feature = "translate")]
fn to_hlsl(module: &naga::Module, source: &str) -> Result<Translated, String> {
    let info = Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(module)
        .map_err(|e| e.emit_to_string(source))?;
    let entry = module
        .entry_points
        .iter()
        .find(|e| e.stage == naga::ShaderStage::Fragment)
        .ok_or("no fragment entry point")?
        .name
        .clone();

    let mut binding_map = hlsl::BindingMap::default();
    binding_map.insert(
        naga::ResourceBinding { group: 0, binding: 0 },
        hlsl::BindTarget { space: 0, register: 0, ..Default::default() },
    );
    binding_map.insert(
        naga::ResourceBinding { group: 0, binding: 1 },
        hlsl::BindTarget { space: 0, register: 1, ..Default::default() },
    );
    let options = hlsl::Options {
        shader_model: hlsl::ShaderModel::V5_0,
        binding_map,
        fake_missing_bindings: false,
        ..Default::default()
    };
    let pipeline =
        hlsl::PipelineOptions { entry_point: Some((naga::ShaderStage::Fragment, entry.clone())), multisampled: false };
    let mut out = String::new();
    let reflection =
        hlsl::Writer::new(&mut out, &options, &pipeline).write(module, &info, None).map_err(|e| e.to_string())?;
    let entry =
        reflection.entry_point_names.into_iter().next().ok_or("no entry point written")?.map_err(|e| e.to_string())?;
    Ok(Translated { hlsl: out, entry })
}

#[cfg(all(test, feature = "translate"))]
mod tests {
    use super::*;

    const PLASMA: &str = r#"
void mainImage(out vec4 fragColor, in vec2 fragCoord) {
    vec2 uv = fragCoord / iResolution.xy;
    float t = iTime * 0.5;
    float v = sin(uv.x * 10.0 + t) + sin((uv.y * 10.0 + t) * 0.5) + sin(length(uv - 0.5) * 12.0 - t);
    vec3 col = 0.5 + 0.5 * cos(v + vec3(0.0, 2.0, 4.0));
    fragColor = vec4(col, 1.0);
}
"#;

    #[test]
    fn globals_layout_matches_header() {
        assert_eq!(size_of::<Globals>(), 64);
        assert_eq!(std::mem::offset_of!(Globals, mouse), 16);
        assert_eq!(std::mem::offset_of!(Globals, time_delta), 32);
        assert_eq!(std::mem::offset_of!(Globals, date), 48);
    }

    #[test]
    fn audio_layout_matches_header() {
        assert_eq!(size_of::<Audio>(), 528);
        assert_eq!(std::mem::offset_of!(Audio, wave), 256);
        assert_eq!(std::mem::offset_of!(Audio, level), 512);
    }

    #[test]
    fn audio_helpers_translate() {
        let glsl = "void mainImage(out vec4 c, in vec2 p) { c = vec4(audioSpectrum(p.x / iResolution.x), audioWave(0.5), audioLevel(), 1.0); }";
        let t = translate(Language::Glsl, glsl).unwrap();
        assert!(t.hlsl.contains("register(b1"), "{}", t.hlsl);
        assert!(uses_audio(glsl));
        let wgsl = "fn main_image(p: vec2<f32>) -> vec4<f32> { return vec4<f32>(audio_spectrum(0.1), audio_wave(0.2), audio_level(), 1.0); }";
        let t = translate(Language::Wgsl, wgsl).unwrap();
        assert!(t.hlsl.contains("register(b1"), "{}", t.hlsl);
        assert!(!uses_audio(PLASMA));
    }

    #[test]
    fn translates_shadertoy_glsl() {
        let t = translate(Language::Glsl, PLASMA).unwrap();
        assert!(t.hlsl.contains("cbuffer"), "{}", t.hlsl);
        assert!(t.hlsl.contains("register(b0"), "{}", t.hlsl);
        assert!(!t.hlsl.contains("space"), "SM 5.0 must not use register spaces:\n{}", t.hlsl);
        assert!(t.hlsl.contains(&t.entry));
    }

    #[test]
    fn translates_wgsl() {
        let src = r#"
fn main_image(frag_coord: vec2<f32>) -> vec4<f32> {
    let uv = frag_coord / globals.resolution.xy;
    return vec4<f32>(uv, 0.5 + 0.5 * sin(globals.time), 1.0);
}
"#;
        let t = translate(Language::Wgsl, src).unwrap();
        assert!(t.hlsl.contains("register(b0"), "{}", t.hlsl);
        assert!(t.hlsl.contains(&t.entry));
    }

    #[test]
    fn wraps_hlsl() {
        let t = translate(Language::Hlsl, "float4 main_image(float2 p) { return float4(p / iResolution.xy, 0, 1); }")
            .unwrap();
        assert_eq!(t.entry, "animashun_main");
    }

    #[test]
    fn reports_glsl_errors_readably() {
        let err = translate(Language::Glsl, "void mainImage(out vec4 c, in vec2 p) { c = vec4(undefined_thing); }")
            .unwrap_err();
        assert!(err.contains("undefined_thing"), "{err}");
    }

    #[test]
    fn rejects_missing_entry_and_channels() {
        assert!(translate(Language::Glsl, "void main() {}").is_err());
        assert!(
            translate(Language::Glsl, "void mainImage(out vec4 c, in vec2 p) { c = texture(iChannel0, p); }").is_err()
        );
    }
}

#[cfg(all(test, feature = "translate"))]
mod sample_tests {
    use super::*;
    use std::path::Path;

    /// Every bundled sample shader must translate.
    #[test]
    fn bundled_shaders_translate() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../wallpapers/samples");
        let mut n = 0;
        for dir in std::fs::read_dir(root).unwrap() {
            for f in std::fs::read_dir(dir.unwrap().path()).into_iter().flatten() {
                let path = f.unwrap().path();
                let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
                if let Some(lang) = Language::from_extension(ext) {
                    let src = std::fs::read_to_string(&path).unwrap();
                    let t = translate(lang, &src).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
                    // On Windows, also run the real compiler the core uses.
                    #[cfg(windows)]
                    animashun_render_d3d11::shaders::compile(&t.hlsl, &t.entry, "ps_5_0")
                        .unwrap_or_else(|e| panic!("{}: {e}\n{}", path.display(), t.hlsl));
                    #[cfg(not(windows))]
                    let _ = t;
                    n += 1;
                }
            }
        }
        assert!(n > 0);
    }
}
