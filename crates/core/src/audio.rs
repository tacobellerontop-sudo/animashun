//! Turns captured audio samples into what visualiser wallpapers read: a
//! 64-band log-spaced spectrum, a short waveform and a few levels.
//!
//! Pure Rust and platform independent, so it is tested everywhere. The
//! capture itself lives in the Windows core process. The work per frame
//! is one 1024-point FFT, which is a few microseconds.

/// Bands in the spectrum and samples in the waveform.
pub const BANDS: usize = 64;
const FFT_SIZE: usize = 1024;
const LOW_HZ: f32 = 30.0;
const HIGH_HZ: f32 = 16_000.0;
/// Loudness below this maps to 0, and this much above it maps to 1.
const FLOOR_DB: f32 = -70.0;
const RANGE_DB: f32 = 60.0;

/// What a visualiser frame reads. Values are 0 to 1, the waveform -1 to 1.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub spectrum: [f32; BANDS],
    pub wave: [f32; BANDS],
    /// Overall, bass (< 250 Hz), mids, treble (> 4 kHz).
    pub level: [f32; 4],
}

impl Default for Frame {
    fn default() -> Self {
        Self { spectrum: [0.0; BANDS], wave: [0.0; BANDS], level: [0.0; 4] }
    }
}

pub struct Analyzer {
    sample_rate: f32,
    /// Ring of the latest mono samples.
    ring: Vec<f32>,
    write: usize,
    window: Vec<f32>,
    /// FFT bin range for each band, start inclusive, end exclusive.
    bands: Vec<(usize, usize)>,
    /// Which bands count as bass, mids and treble.
    split: (usize, usize),
    re: Vec<f32>,
    im: Vec<f32>,
    frame: Frame,
}

impl Analyzer {
    pub fn new(sample_rate: u32) -> Self {
        let sample_rate = sample_rate.max(8_000) as f32;
        let window = (0..FFT_SIZE)
            .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / (FFT_SIZE - 1) as f32).cos())
            .collect();
        let hz_per_bin = sample_rate / FFT_SIZE as f32;
        let nyquist_bin = FFT_SIZE / 2;
        let high = HIGH_HZ.min(sample_rate / 2.0);
        let edge = |i: usize| LOW_HZ * (high / LOW_HZ).powf(i as f32 / BANDS as f32);
        // Log-spaced edges, but every band gets bins of its own, so the
        // bottom bands step one bin at a time instead of repeating.
        let mut bands = Vec::with_capacity(BANDS);
        let mut next = 1;
        for i in 0..BANDS {
            let start = ((edge(i) / hz_per_bin).round() as usize).max(next).min(nyquist_bin - 1);
            let end = ((edge(i + 1) / hz_per_bin).round() as usize).clamp(start + 1, nyquist_bin);
            bands.push((start, end));
            next = end;
        }
        let band_of = |hz: f32| bands.iter().position(|&(s, _)| s as f32 * hz_per_bin >= hz).unwrap_or(BANDS);
        let split = (band_of(250.0), band_of(4_000.0));
        Self {
            sample_rate,
            ring: vec![0.0; FFT_SIZE],
            write: 0,
            window,
            bands,
            split,
            re: vec![0.0; FFT_SIZE],
            im: vec![0.0; FFT_SIZE],
            frame: Frame::default(),
        }
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate as u32
    }

    /// Add interleaved samples, mixed down to mono.
    pub fn push_interleaved(&mut self, samples: &[f32], channels: usize) {
        let channels = channels.max(1);
        let scale = 1.0 / channels as f32;
        for frame in samples.chunks_exact(channels) {
            self.push(frame.iter().sum::<f32>() * scale);
        }
    }

    /// Add `count` samples of silence, which WASAPI reports without data.
    pub fn push_silence(&mut self, count: usize) {
        for _ in 0..count.min(FFT_SIZE) {
            self.push(0.0);
        }
    }

    fn push(&mut self, s: f32) {
        self.ring[self.write] = s;
        self.write = (self.write + 1) % FFT_SIZE;
    }

    /// Analyse the latest samples. `dt` is the time since the last call in
    /// seconds; bands rise at once and fall smoothly so bars don't flicker.
    pub fn update(&mut self, dt: f32) -> &Frame {
        for i in 0..FFT_SIZE {
            self.re[i] = self.ring[(self.write + i) % FFT_SIZE] * self.window[i];
            self.im[i] = 0.0;
        }
        fft(&mut self.re, &mut self.im);

        // A full-scale sine peaks at N/4 after the Hann window.
        let norm = 4.0 / FFT_SIZE as f32;
        let fall = (-dt.max(0.0) * 8.0).exp();
        for (b, &(start, end)) in self.bands.iter().enumerate() {
            let peak =
                (start..end).map(|k| (self.re[k] * self.re[k] + self.im[k] * self.im[k]).sqrt()).fold(0.0, f32::max);
            let db = 20.0 * (peak * norm).max(1e-9).log10();
            let value = ((db - FLOOR_DB) / RANGE_DB).clamp(0.0, 1.0);
            let old = self.frame.spectrum[b];
            self.frame.spectrum[b] = value.max(old * fall);
        }

        // The waveform is the most recent 256 samples, every 4th one.
        for i in 0..BANDS {
            let idx = (self.write + FFT_SIZE - 256 + i * 4) % FFT_SIZE;
            self.frame.wave[i] = self.ring[idx].clamp(-1.0, 1.0);
        }

        let rms = (self.ring.iter().map(|s| s * s).sum::<f32>() / FFT_SIZE as f32).sqrt();
        let avg = |r: std::ops::Range<usize>| {
            let n = r.len().max(1) as f32;
            self.frame.spectrum[r].iter().sum::<f32>() / n
        };
        let (bass, treble) = self.split;
        let level = [(rms * std::f32::consts::SQRT_2).min(1.0), avg(0..bass), avg(bass..treble), avg(treble..BANDS)];
        for (out, new) in self.frame.level.iter_mut().zip(level) {
            *out = new.max(*out * fall);
        }
        &self.frame
    }

    pub fn frame(&self) -> &Frame {
        &self.frame
    }
}

/// In-place iterative radix-2 FFT. `re.len()` must be a power of two.
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    debug_assert!(n.is_power_of_two() && im.len() == n);
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = -std::f32::consts::TAU / len as f32;
        let (w_im, w_re) = angle.sin_cos();
        for start in (0..n).step_by(len) {
            let (mut c_re, mut c_im) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let t_re = re[b] * c_re - im[b] * c_im;
                let t_im = re[b] * c_im + im[b] * c_re;
                re[b] = re[a] - t_re;
                im[b] = im[a] - t_im;
                re[a] += t_re;
                im[a] += t_im;
                let next = c_re * w_re - c_im * w_im;
                c_im = c_re * w_im + c_im * w_re;
                c_re = next;
            }
        }
        len <<= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(a: &mut Analyzer, hz: f32, amp: f32, n: usize) {
        let rate = a.sample_rate() as f32;
        let s: Vec<f32> =
            (0..n).map(|i| amp * (std::f32::consts::TAU * hz * i as f32 / rate).sin()).flat_map(|v| [v, v]).collect();
        a.push_interleaved(&s, 2);
    }

    fn loudest(f: &Frame) -> usize {
        (0..BANDS).max_by(|&a, &b| f.spectrum[a].total_cmp(&f.spectrum[b])).unwrap()
    }

    #[test]
    fn fft_finds_a_pure_tone() {
        let mut re: Vec<f32> = (0..64).map(|i| (std::f32::consts::TAU * 5.0 * i as f32 / 64.0).cos()).collect();
        let mut im = vec![0.0; 64];
        fft(&mut re, &mut im);
        assert!((re[5] - 32.0).abs() < 1e-3 && (re[59] - 32.0).abs() < 1e-3);
        assert!(re[3].abs() < 1e-3 && im[5].abs() < 1e-3);
    }

    #[test]
    fn silence_is_zero() {
        let mut a = Analyzer::new(48_000);
        a.push_silence(4096);
        let f = a.update(0.033);
        assert!(f.spectrum.iter().chain(&f.level).all(|&v| v == 0.0));
    }

    #[test]
    fn tones_land_in_low_and_high_bands() {
        let mut a = Analyzer::new(48_000);
        sine(&mut a, 60.0, 0.8, 2048);
        let bass = loudest(a.update(1.0));
        assert!(bass < 10, "60 Hz in band {bass}");
        assert!(a.frame().level[1] > a.frame().level[3]);
        assert!(a.frame().spectrum[bass] > 0.8);

        let mut a = Analyzer::new(44_100);
        sine(&mut a, 8_000.0, 0.8, 2048);
        let high = loudest(a.update(1.0));
        assert!(high > 50, "8 kHz in band {high}");
        assert!(a.frame().level[3] > a.frame().level[1]);
    }

    #[test]
    fn bands_fall_smoothly_after_sound_stops() {
        let mut a = Analyzer::new(48_000);
        sine(&mut a, 1_000.0, 0.8, 2048);
        let band = loudest(a.update(0.03));
        let loud = a.frame().spectrum[band];
        a.push_silence(2048);
        let after = a.update(0.03).spectrum[band];
        assert!(after > 0.5 * loud && after < loud, "{after} vs {loud}");
        for _ in 0..60 {
            a.update(0.03);
        }
        assert!(a.frame().spectrum[band] < 0.01);
    }

    #[test]
    fn waveform_and_level_follow_the_signal() {
        let mut a = Analyzer::new(48_000);
        sine(&mut a, 440.0, 0.5, 2048);
        let f = a.update(0.03);
        assert!(f.wave.iter().any(|&v| v > 0.3) && f.wave.iter().any(|&v| v < -0.3));
        assert!((f.level[0] - 0.5).abs() < 0.05, "level {}", f.level[0]);
    }

    #[test]
    fn bands_cover_increasing_bins() {
        for rate in [22_050, 44_100, 48_000, 96_000] {
            let a = Analyzer::new(rate);
            assert!(a.bands.windows(2).all(|w| w[0].0 <= w[1].0), "{rate}");
            assert!(a.bands.iter().all(|&(s, e)| s < e && e <= FFT_SIZE / 2));
        }
    }
}
