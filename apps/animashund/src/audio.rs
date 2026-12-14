//! Loopback capture of what the speakers play, for music visualisers.
//!
//! There is no capture thread: the shader player drains the WASAPI buffer
//! on each frame it draws, and the buffer holds half a second, which
//! covers even a 5 fps cap. A capture exists only while a visualiser
//! wallpaper is visible; pausing or releasing the wallpaper drops it, so
//! no audio is read otherwise.

use crate::log;
use animashun_core::audio::Analyzer;
use std::time::{Duration, Instant};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, IAudioCaptureClient,
    IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};

/// Half a second, in 100 ns units.
const BUFFER: i64 = 5_000_000;
const WAVE_FORMAT_PCM: u16 = 1;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
/// After a failure (no output device, device unplugged), wait this long.
const RETRY: Duration = Duration::from_secs(3);

#[derive(Clone, Copy)]
enum Sample {
    F32,
    I16,
}

struct Stream {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    channels: usize,
    sample: Sample,
}

impl Stream {
    fn open() -> windows::core::Result<(Self, u32)> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = client.GetMixFormat()?;
            let fmt: WAVEFORMATEX = *format;
            let result =
                client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, BUFFER, 0, format, None);
            CoTaskMemFree(Some(format.cast()));
            result?;
            // The shared-mode mix format is 32-bit float in practice;
            // an extensible header with 32 bits is float, with 16 is PCM.
            let sample = match (fmt.wFormatTag, fmt.wBitsPerSample) {
                (WAVE_FORMAT_IEEE_FLOAT | WAVE_FORMAT_EXTENSIBLE, 32) => Sample::F32,
                (WAVE_FORMAT_PCM | WAVE_FORMAT_EXTENSIBLE, 16) => Sample::I16,
                (tag, bits) => {
                    return Err(windows::core::Error::new(
                        windows::Win32::Foundation::E_NOTIMPL,
                        format!("unsupported audio format {tag:#x} with {bits} bits"),
                    ));
                }
            };
            let capture: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            Ok((Self { client, capture, channels: fmt.nChannels.max(1) as usize, sample }, fmt.nSamplesPerSec))
        }
    }

    /// Move everything captured since the last call into the analyser.
    fn drain(&self, analyzer: &mut Analyzer, scratch: &mut Vec<f32>) -> windows::core::Result<()> {
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let mut data = std::ptr::null_mut();
                let mut frames = 0;
                let mut flags = 0;
                self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let count = frames as usize * self.channels;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    analyzer.push_silence(frames as usize);
                } else {
                    match self.sample {
                        Sample::F32 => {
                            let s = std::slice::from_raw_parts(data.cast::<f32>(), count);
                            analyzer.push_interleaved(s, self.channels);
                        }
                        Sample::I16 => {
                            let s = std::slice::from_raw_parts(data.cast::<i16>(), count);
                            scratch.clear();
                            scratch.extend(s.iter().map(|&v| f32::from(v) / 32768.0));
                            analyzer.push_interleaved(scratch, self.channels);
                        }
                    }
                }
                self.capture.ReleaseBuffer(frames)?;
            }
        }
        Ok(())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

/// Audio for one visualiser wallpaper.
#[derive(Default)]
pub struct Capture {
    stream: Option<Stream>,
    analyzer: Option<Analyzer>,
    scratch: Vec<f32>,
    retry_at: Option<Instant>,
}

impl Capture {
    /// Read new audio and return the analysed frame. Opens the stream on
    /// first use; on failure the frame stays silent and it retries later.
    pub fn update(&mut self, dt: f32, now: Instant) -> animashun_core::audio::Frame {
        if self.stream.is_none() && self.retry_at.is_none_or(|t| now >= t) {
            match Stream::open() {
                Ok((stream, rate)) => {
                    if self.analyzer.as_ref().is_none_or(|a| a.sample_rate() != rate) {
                        self.analyzer = Some(Analyzer::new(rate));
                    }
                    self.stream = Some(stream);
                    self.retry_at = None;
                }
                Err(e) => {
                    log!("audio capture: {e}");
                    self.retry_at = Some(now + RETRY);
                }
            }
        }
        let analyzer = self.analyzer.get_or_insert_with(|| Analyzer::new(48_000));
        if let Some(stream) = &self.stream
            && let Err(e) = stream.drain(analyzer, &mut self.scratch)
        {
            // Usually the output device changed; reopen on the default one.
            log!("audio capture stopped: {e}");
            self.stream = None;
            self.retry_at = Some(now + Duration::from_millis(500));
        }
        analyzer.update(dt).clone()
    }

    /// Stop capturing. The next update starts again.
    pub fn stop(&mut self) {
        self.stream = None;
        self.retry_at = None;
    }
}
