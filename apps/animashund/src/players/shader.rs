//! Shader wallpapers: the user's pixel shader renders into an off-screen
//! target at a reduced scale, which is then stretched over the window.
//! At the default 50% scale that is a quarter of the pixel work.

use super::{Animated, PlayerResult};
use crate::audio::Capture;
use crate::{log, paths};
use animashun_render_d3d11::{Presenter, RenderTarget, Size, shaders};
use animashun_shader::{Audio, Globals};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BUFFER_DESC, D3D11_USAGE_DEFAULT, ID3D11Buffer, ID3D11PixelShader,
};

/// Bump when the translation header changes, to invalidate old bytecode.
const CACHE_VERSION: u32 = 2;

/// Translate the wallpaper's source to HLSL using `animashun.exe`, which
/// carries the shader translator so this always-on process doesn't.
/// Returns `(entry point, hlsl)`.
pub fn translate(path: &Path) -> Result<(String, String), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let cli = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("animashun.exe")))
        .filter(|p| p.is_file())
        .ok_or("animashun.exe must sit next to animashund.exe to translate shaders")?;
    let out = std::process::Command::new(cli)
        .arg("__translate-shader")
        .arg(path)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    let text = String::from_utf8(out.stdout).map_err(|e| e.to_string())?;
    let (entry, hlsl) = text.split_once('\n').ok_or("empty translation")?;
    Ok((entry.trim().to_owned(), hlsl.to_owned()))
}

/// Translate and compile, using the on-disk bytecode cache keyed by the
/// source text, so an unchanged shader never starts the translator.
pub fn compile(path: &Path) -> PlayerResult<Vec<u8>> {
    let source = std::fs::read(path)?;
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        CACHE_VERSION.hash(&mut h);
        path.extension().hash(&mut h);
        source.hash(&mut h);
        format!("{:016x}.cso", h.finish())
    };
    let cache = paths::cache_dir().join("shaders").join(key);
    if let Ok(bytes) = std::fs::read(&cache) {
        return Ok(bytes);
    }
    let (entry, hlsl) = translate(path)?;
    let code = shaders::compile(&hlsl, &entry, "ps_5_0").or_else(|_| shaders::compile(&hlsl, &entry, "ps_4_0"))?;
    if let Some(dir) = cache.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&cache, &code);
    Ok(code)
}

struct Gpu {
    ps: ID3D11PixelShader,
    constants: ID3D11Buffer,
    /// The audio uniforms, for visualisers only.
    audio: Option<ID3D11Buffer>,
    target: RenderTarget,
}

pub struct Shader {
    path: PathBuf,
    scale: f32,
    gpu: Option<Gpu>,
    /// Shader time accumulated before the current run.
    elapsed: Duration,
    running_since: Option<Instant>,
    last_frame: Option<Instant>,
    frame: i32,
    min_interval: Duration,
    /// Set for visualisers: wallpapers that read the audio uniforms.
    capture: Option<Capture>,
}

fn constant_buffer(
    device: &windows::Win32::Graphics::Direct3D11::ID3D11Device,
    size: usize,
) -> PlayerResult<ID3D11Buffer> {
    let bd = D3D11_BUFFER_DESC {
        ByteWidth: size as u32,
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
        ..Default::default()
    };
    let mut buffer = None;
    unsafe { device.CreateBuffer(&bd, None, Some(&mut buffer))? };
    Ok(buffer.ok_or("constant buffer creation failed")?)
}

impl Shader {
    pub fn open(path: &Path, presenter: &Presenter, scale: f32) -> PlayerResult<Self> {
        let mut s = Self {
            path: path.to_owned(),
            scale,
            gpu: None,
            elapsed: Duration::ZERO,
            running_since: None,
            last_frame: None,
            frame: 0,
            min_interval: Duration::from_secs(1) / 30,
            capture: std::fs::read_to_string(path)
                .is_ok_and(|src| animashun_shader::uses_audio(&src))
                .then(Capture::default),
        };
        s.gpu(presenter)?; // Fail early on a bad shader.
        Ok(s)
    }

    fn gpu(&mut self, presenter: &Presenter) -> PlayerResult<&Gpu> {
        if self.gpu.is_none() {
            let code = compile(&self.path)?;
            let device = presenter.device();
            let size: Size = presenter.size().scaled(self.scale);
            let mut ps = None;
            unsafe { device.CreatePixelShader(&code, None, Some(&mut ps))? };
            let constants = constant_buffer(device, size_of::<Globals>())?;
            let audio = if self.capture.is_some() { Some(constant_buffer(device, size_of::<Audio>())?) } else { None };
            let target = RenderTarget::new(device, size.width, size.height)?;
            log!("shader {} at {}x{}", self.path.display(), size.width, size.height);
            self.gpu = Some(Gpu { ps: ps.ok_or("pixel shader creation failed")?, constants, audio, target });
        }
        Ok(self.gpu.as_ref().expect("gpu"))
    }

    fn time(&self, now: Instant) -> Duration {
        self.elapsed + self.running_since.map_or(Duration::ZERO, |t| now.saturating_duration_since(t))
    }
}

fn date() -> [f32; 4] {
    // UTC calendar date without a time-zone database: days since the epoch
    // to civil date (Howard Hinnant's algorithm).
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    let days = (secs / 86_400.0).floor() as i64;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    [year as f32, (month - 1) as f32, day as f32, (secs - days as f64 * 86_400.0) as f32]
}

impl Animated for Shader {
    fn tick(&mut self, presenter: &mut Presenter, now: Instant) -> PlayerResult<Instant> {
        if self.running_since.is_none() {
            self.running_since = Some(now);
        }
        let time = self.time(now).as_secs_f32();
        let delta = self.last_frame.map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32());
        let fps = 1.0 / self.min_interval.as_secs_f32();
        let frame = self.frame;
        self.gpu(presenter)?;
        let gpu = self.gpu.as_ref().ok_or("shader resources missing")?;
        let globals = Globals {
            resolution: [gpu.target.width as f32, gpu.target.height as f32, 1.0],
            time,
            mouse: [0.0; 4],
            time_delta: delta,
            frame,
            frame_rate: fps,
            _pad: 0.0,
            date: date(),
        };
        let audio = match (&mut self.capture, &gpu.audio) {
            (Some(capture), Some(buffer)) => {
                let f = capture.update(delta, now);
                Some((buffer, Audio { spectrum: f.spectrum, wave: f.wave, level: f.level }))
            }
            _ => None,
        };
        let constants = &gpu.constants;
        presenter.render_shader(&gpu.target, &gpu.ps, |ctx| unsafe {
            ctx.UpdateSubresource(constants, 0, None, globals.as_bytes().as_ptr().cast(), 0, 0);
            ctx.PSSetConstantBuffers(0, Some(&[Some(constants.clone())]));
            if let Some((buffer, audio)) = &audio {
                ctx.UpdateSubresource(*buffer, 0, None, audio.as_bytes().as_ptr().cast(), 0, 0);
                ctx.PSSetConstantBuffers(1, Some(&[Some((*buffer).clone())]));
            }
        })?;
        presenter.present_target(&gpu.target)?;
        self.frame = self.frame.wrapping_add(1);
        self.last_frame = Some(now);
        Ok(now + self.min_interval)
    }

    fn pause(&mut self) {
        let now = Instant::now();
        self.elapsed = self.time(now);
        self.running_since = None;
        self.last_frame = None;
        if let Some(c) = &mut self.capture {
            c.stop();
        }
    }

    fn resume(&mut self, _now: Instant) {}

    fn release(&mut self) {
        self.gpu = None;
        if let Some(c) = &mut self.capture {
            c.stop();
        }
    }

    fn redraw(&mut self, presenter: &mut Presenter) -> PlayerResult<()> {
        if let Some(g) = &self.gpu {
            presenter.present_target(&g.target)?;
        }
        Ok(())
    }

    fn set_fps_cap(&mut self, fps: u32) {
        self.min_interval = Duration::from_secs(1) / fps.max(1);
    }
}
