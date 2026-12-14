//! Shader wallpapers: the user's pixel shader renders into an off-screen
//! target at a reduced scale, which is then stretched over the window.
//! At the default 50% scale that is a quarter of the pixel work.

use super::{Animated, PlayerResult};
use crate::{log, paths};
use animashun_render_d3d11::{Presenter, RenderTarget, Size, shaders};
use animashun_shader::{Globals, Language};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BUFFER_DESC, D3D11_USAGE_DEFAULT, ID3D11Buffer, ID3D11PixelShader,
};

/// Translate and compile, using the on-disk bytecode cache.
pub fn compile(path: &Path) -> PlayerResult<Vec<u8>> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    let language = Language::from_extension(ext).ok_or("unknown shader language")?;
    let source = std::fs::read_to_string(path)?;
    let translated = animashun_shader::translate(language, &source)?;

    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        translated.hlsl.hash(&mut h);
        translated.entry.hash(&mut h);
        format!("{:016x}.cso", h.finish())
    };
    let cache = paths::cache_dir().join("shaders").join(key);
    if let Ok(bytes) = std::fs::read(&cache) {
        return Ok(bytes);
    }
    let code = shaders::compile(&translated.hlsl, &translated.entry, "ps_5_0")
        .or_else(|_| shaders::compile(&translated.hlsl, &translated.entry, "ps_4_0"))?;
    if let Some(dir) = cache.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&cache, &code);
    Ok(code)
}

struct Gpu {
    ps: ID3D11PixelShader,
    constants: ID3D11Buffer,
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
            let mut constants = None;
            unsafe {
                device.CreatePixelShader(&code, None, Some(&mut ps))?;
                let bd = D3D11_BUFFER_DESC {
                    ByteWidth: size_of::<Globals>() as u32,
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    ..Default::default()
                };
                device.CreateBuffer(&bd, None, Some(&mut constants))?;
            }
            let target = RenderTarget::new(device, size.width, size.height)?;
            log!("shader {} at {}x{}", self.path.display(), size.width, size.height);
            self.gpu = Some(Gpu {
                ps: ps.ok_or("pixel shader creation failed")?,
                constants: constants.ok_or("constant buffer creation failed")?,
                target,
            });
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
        let constants = &gpu.constants;
        presenter.render_shader(&gpu.target, &gpu.ps, |ctx| unsafe {
            ctx.UpdateSubresource(constants, 0, None, globals.as_bytes().as_ptr().cast(), 0, 0);
            ctx.PSSetConstantBuffers(0, Some(&[Some(constants.clone())]));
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
    }

    fn resume(&mut self, _now: Instant) {}

    fn release(&mut self) {
        self.gpu = None;
    }

    fn set_fps_cap(&mut self, fps: u32) {
        self.min_interval = Duration::from_secs(1) / fps.max(1);
    }
}
