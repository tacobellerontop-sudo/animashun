//! GPU textures used by the players.

use windows::Win32::Graphics::Direct3D::D3D11_SRV_DIMENSION_TEXTURE2D;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_SHADER_RESOURCE_VIEW_DESC,
    D3D11_SHADER_RESOURCE_VIEW_DESC_0, D3D11_TEX2D_SRV, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, ID3D11Device,
    ID3D11DeviceContext, ID3D11RenderTargetView, ID3D11ShaderResourceView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_NV12, DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM,
    DXGI_SAMPLE_DESC,
};
use windows::core::{Error, HRESULT, Result};

fn fail() -> Error {
    Error::from_hresult(HRESULT(0x80004005u32 as i32))
}

fn texture(device: &ID3D11Device, w: u32, h: u32, format: DXGI_FORMAT, bind: u32) -> Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w.max(1),
        Height: h.max(1),
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind,
        ..Default::default()
    };
    let mut tex = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut tex))? };
    tex.ok_or_else(fail)
}

fn srv(device: &ID3D11Device, tex: &ID3D11Texture2D, format: DXGI_FORMAT) -> Result<ID3D11ShaderResourceView> {
    let desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
        Format: format,
        ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2D,
        Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D11_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1 },
        },
    };
    let mut view = None;
    unsafe { device.CreateShaderResourceView(tex, Some(&desc), Some(&mut view))? };
    view.ok_or_else(fail)
}

/// An RGBA8 texture that the CPU updates, e.g. one GIF frame.
pub struct Texture {
    pub tex: ID3D11Texture2D,
    pub srv: ID3D11ShaderResourceView,
    pub width: u32,
    pub height: u32,
}

impl Texture {
    pub fn new(device: &ID3D11Device, width: u32, height: u32) -> Result<Self> {
        let tex = texture(device, width, height, DXGI_FORMAT_R8G8B8A8_UNORM, D3D11_BIND_SHADER_RESOURCE.0 as u32)?;
        let srv = srv(device, &tex, DXGI_FORMAT_R8G8B8A8_UNORM)?;
        Ok(Self { tex, srv, width, height })
    }

    /// Replace the contents with tightly packed RGBA8 pixels.
    pub fn upload(&self, context: &ID3D11DeviceContext, rgba: &[u8]) {
        assert_eq!(rgba.len(), (self.width * self.height * 4) as usize);
        unsafe { context.UpdateSubresource(&self.tex, 0, None, rgba.as_ptr().cast(), self.width * 4, 0) };
    }
}

/// A video frame in NV12, with one view per plane.
pub struct Nv12Texture {
    pub tex: ID3D11Texture2D,
    pub luma: ID3D11ShaderResourceView,
    pub chroma: ID3D11ShaderResourceView,
    pub width: u32,
    pub height: u32,
}

impl Nv12Texture {
    /// NV12 needs even dimensions; odd sizes are rounded up.
    pub fn new(device: &ID3D11Device, width: u32, height: u32) -> Result<Self> {
        let (w, h) = ((width + 1) & !1, (height + 1) & !1);
        let tex = texture(device, w, h, DXGI_FORMAT_NV12, D3D11_BIND_SHADER_RESOURCE.0 as u32)?;
        let luma = srv(device, &tex, DXGI_FORMAT_R8_UNORM)?;
        let chroma = srv(device, &tex, DXGI_FORMAT_R8G8_UNORM)?;
        Ok(Self { tex, luma, chroma, width, height })
    }
}

/// An off-screen target that a shader renders into, then gets scaled up.
pub struct RenderTarget {
    pub tex: ID3D11Texture2D,
    pub rtv: ID3D11RenderTargetView,
    pub srv: ID3D11ShaderResourceView,
    pub width: u32,
    pub height: u32,
}

impl RenderTarget {
    pub fn new(device: &ID3D11Device, width: u32, height: u32) -> Result<Self> {
        let bind = (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32;
        let tex = texture(device, width, height, DXGI_FORMAT_R8G8B8A8_UNORM, bind)?;
        let mut rtv = None;
        unsafe { device.CreateRenderTargetView(&tex, None, Some(&mut rtv))? };
        let srv = srv(device, &tex, DXGI_FORMAT_R8G8B8A8_UNORM)?;
        Ok(Self { tex, rtv: rtv.ok_or_else(fail)?, srv, width, height })
    }
}
