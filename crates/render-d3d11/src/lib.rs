//! Direct3D 11 presenter.
//!
//! One [`Presenter`] owns a flip-model swap chain for one wallpaper window.
//! M1 only needs two operations, both of which present exactly once:
//! fill with a colour, or upload a frame of pixels already scaled to the
//! window size. Pixels go straight into the back buffer with
//! `UpdateSubresource`, so there is no intermediate texture and no shader.
//! DWM keeps showing the last presented frame afterwards, at zero cost to
//! us. Video and shader players (M2, M3) add a render path on top.
#![cfg(windows)]

use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1,
    D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext,
    ID3D11RenderTargetView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_MWA_NO_ALT_ENTER, DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
    DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIDevice3, IDXGIFactory2,
    IDXGISwapChain1,
};
use windows::core::{Interface, Result};

/// Size of a presented frame in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

pub struct Presenter {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    swap_chain: IDXGISwapChain1,
    size: Size,
}

fn create_device(driver: D3D_DRIVER_TYPE) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0];
    let mut device = None;
    let mut context = None;
    unsafe {
        D3D11CreateDevice(
            None,
            driver,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
    }
    Ok((device.expect("device"), context.expect("context")))
}

impl Presenter {
    /// Create a device and a two-buffer flip-discard swap chain for `hwnd`.
    /// Falls back to the WARP software rasteriser if no GPU is usable.
    pub fn new(hwnd: HWND, size: Size) -> Result<Self> {
        let (device, context) =
            create_device(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| create_device(D3D_DRIVER_TYPE_WARP))?;
        let factory: IDXGIFactory2 = unsafe { device.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()? };
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: size.width.max(1),
            Height: size.height.max(1),
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            Flags: 0,
            ..Default::default()
        };
        let swap_chain = unsafe { factory.CreateSwapChainForHwnd(&device, hwnd, &desc, None, None)? };
        unsafe {
            let _ = factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER);
        }
        Ok(Self { device, context, swap_chain, size })
    }

    pub fn size(&self) -> Size {
        self.size
    }

    /// Resize the buffers, e.g. after a resolution or DPI change.
    pub fn resize(&mut self, size: Size) -> Result<()> {
        if size == self.size {
            return Ok(());
        }
        unsafe {
            self.context.ClearState();
            self.swap_chain.ResizeBuffers(
                0,
                size.width.max(1),
                size.height.max(1),
                DXGI_FORMAT_UNKNOWN,
                DXGI_SWAP_CHAIN_FLAG(0),
            )?;
        }
        self.size = size;
        Ok(())
    }

    fn back_buffer(&self) -> Result<ID3D11Texture2D> {
        unsafe { self.swap_chain.GetBuffer(0) }
    }

    /// Fill the window with one colour (linear RGBA, 0 to 1) and present.
    pub fn present_color(&mut self, rgba: [f32; 4]) -> Result<()> {
        let back = self.back_buffer()?;
        let mut rtv: Option<ID3D11RenderTargetView> = None;
        unsafe {
            self.device.CreateRenderTargetView(&back, None, Some(&mut rtv))?;
            if let Some(rtv) = &rtv {
                self.context.ClearRenderTargetView(rtv, &rgba);
            }
            self.swap_chain.Present(1, DXGI_PRESENT(0)).ok()
        }
    }

    /// Upload tightly packed RGBA8 pixels of exactly the swap chain's size
    /// and present them.
    pub fn present_rgba(&mut self, pixels: &[u8]) -> Result<()> {
        let Size { width, height } = self.size;
        let row_pitch = width * 4;
        assert_eq!(pixels.len(), (row_pitch * height) as usize, "frame size must match the swap chain");
        let back = self.back_buffer()?;
        unsafe {
            self.context.UpdateSubresource(&back, 0, None, pixels.as_ptr().cast(), row_pitch, 0);
            self.swap_chain.Present(1, DXGI_PRESENT(0)).ok()
        }
    }

    /// Release the driver's temporary allocations. Call when going idle.
    pub fn trim(&self) {
        unsafe {
            self.context.ClearState();
            self.context.Flush();
            if let Ok(dxgi) = self.device.cast::<IDXGIDevice3>() {
                dxgi.Trim();
            }
        }
    }
}
