//! Hardware video decoding with Media Foundation.
//!
//! A Source Reader is given the presenter's D3D11 device through a DXGI
//! device manager, so the GPU's video engine decodes straight into GPU
//! memory. Each decoded frame is copied GPU-to-GPU into one NV12 texture
//! that the presenter samples; no pixel ever touches the CPU.
//!
//! The reader is synchronous: the render thread asks for the next frame
//! only when it is about to be due, so a paused video does no work at all.
#![cfg(windows)]

use animashun_render_d3d11::{Nv12Texture, Presenter};
use std::path::Path;
use std::sync::Once;
use windows::Win32::Graphics::Direct3D11::{D3D11_BOX, ID3D11Texture2D};
use windows::Win32::Media::MediaFoundation::{
    IMFDXGIBuffer, IMFDXGIDeviceManager, IMFSourceReader, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE,
    MF_MT_MINIMUM_DISPLAY_APERTURE, MF_MT_SUBTYPE, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
    MF_SOURCE_READER_D3D_MANAGER, MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READERF_ENDOFSTREAM,
    MF_SOURCE_READERF_ERROR, MF_VERSION, MFCreateAttributes, MFCreateDXGIDeviceManager, MFCreateMediaType,
    MFCreateSourceReaderFromURL, MFMediaType_Video, MFSTARTUP_LITE, MFStartup, MFVideoArea, MFVideoFormat_NV12,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::{GUID, HSTRING, Interface, Result};

/// Media Foundation time units per second (100 ns ticks).
pub const TICKS_PER_SEC: i64 = 10_000_000;

const STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

/// Call once per thread that uses the player.
pub fn init_thread() {
    static MF: Once = Once::new();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    MF.call_once(|| unsafe {
        let _ = MFStartup(MF_VERSION, MFSTARTUP_LITE);
    });
}

/// One decoded frame, ready to draw.
pub struct Frame {
    /// Presentation time in 100 ns ticks from the start of the file.
    pub timestamp: i64,
    /// True for the first frame after the video looped back to the start.
    pub looped: bool,
}

pub struct VideoPlayer {
    reader: IMFSourceReader,
    _manager: IMFDXGIDeviceManager,
    frame: Nv12Texture,
    pub width: u32,
    pub height: u32,
    /// Frames per second from the container, if known.
    pub frame_rate: Option<f64>,
}

impl VideoPlayer {
    /// Open `path` and set up hardware decoding on the presenter's device.
    pub fn open(path: &Path, presenter: &Presenter) -> Result<Self> {
        init_thread();
        let device = presenter.device();
        unsafe {
            let mut token = 0u32;
            let mut manager = None;
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.ok_or_else(windows::core::Error::empty)?;
            manager.ResetDevice(device, token)?;

            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 2)?;
            let attrs = attrs.ok_or_else(windows::core::Error::empty)?;
            attrs.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &manager)?;
            attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;

            let url = HSTRING::from(path.as_os_str());
            let reader = MFCreateSourceReaderFromURL(&url, &attrs)?;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS, false)?;
            reader.SetStreamSelection(STREAM, true)?;

            let wanted = MFCreateMediaType()?;
            wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            wanted.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            reader.SetCurrentMediaType(STREAM, None, &wanted)?;

            let actual = reader.GetCurrentMediaType(STREAM)?;
            let packed = actual.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let (mut width, mut height) = ((packed >> 32) as u32, packed as u32);
            // Decoders pad to macroblock size (1080 -> 1088); the aperture
            // says which part is real picture.
            let mut area = [0u8; size_of::<MFVideoArea>()];
            if actual.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, &mut area, None).is_ok() {
                let area: MFVideoArea = std::ptr::read_unaligned(area.as_ptr().cast());
                if area.Area.cx > 0 && area.Area.cy > 0 {
                    width = width.min(area.Area.cx as u32);
                    height = height.min(area.Area.cy as u32);
                }
            }
            let frame_rate = actual.GetUINT64(&MF_MT_FRAME_RATE).ok().and_then(|r| {
                let (num, den) = ((r >> 32) as u32, r as u32);
                (num > 0 && den > 0).then(|| num as f64 / den as f64)
            });
            let frame = Nv12Texture::new(device, width, height)?;
            Ok(Self { reader, _manager: manager, frame, width, height, frame_rate })
        }
    }

    pub fn texture(&self) -> &Nv12Texture {
        &self.frame
    }

    /// Seek to `timestamp` (100 ns ticks). Used to resume after deep sleep.
    pub fn seek(&mut self, timestamp: i64) -> Result<()> {
        let pos = PROPVARIANT::from(timestamp.max(0));
        unsafe { self.reader.SetCurrentPosition(&GUID::zeroed(), &pos) }
    }

    /// Decode the next frame into [`Self::texture`]. Loops at the end of
    /// the file.
    pub fn next_frame(&mut self, presenter: &Presenter) -> Result<Frame> {
        let mut looped = false;
        // A few attempts: an end-of-stream or an empty read (stream tick)
        // can come before the next real frame.
        for _ in 0..8 {
            let mut flags = 0u32;
            let mut timestamp = 0i64;
            let mut sample = None;
            unsafe {
                self.reader.ReadSample(STREAM, 0, None, Some(&mut flags), Some(&mut timestamp), Some(&mut sample))?;
            }
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                return Err(windows::core::Error::empty());
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                self.seek(0)?;
                looped = true;
                continue;
            }
            let Some(sample) = sample else { continue };
            unsafe {
                let buffer = sample.GetBufferByIndex(0)?;
                let dxgi: IMFDXGIBuffer = buffer.cast()?;
                let mut raw = std::ptr::null_mut();
                dxgi.GetResource(&ID3D11Texture2D::IID, &mut raw)?;
                let src = ID3D11Texture2D::from_raw(raw);
                let index = dxgi.GetSubresourceIndex()?;
                let region = D3D11_BOX {
                    left: 0,
                    top: 0,
                    front: 0,
                    right: self.frame.width & !1,
                    bottom: self.frame.height & !1,
                    back: 1,
                };
                presenter.context().CopySubresourceRegion(&self.frame.tex, 0, 0, 0, 0, &src, index, Some(&region));
            }
            return Ok(Frame { timestamp, looped });
        }
        Err(windows::core::Error::empty())
    }
}

const MF_SOURCE_READER_ALL_STREAMS: u32 = 0xFFFF_FFFE;
