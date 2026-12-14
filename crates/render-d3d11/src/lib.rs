//! Direct3D 11 presenter.
//!
//! One [`Presenter`] owns a device and a flip-model swap chain for one
//! wallpaper window. Players draw through it:
//!
//! - still frames: [`Presenter::present_rgba`] uploads straight into the
//!   back buffer once, with no shader and no intermediate texture;
//! - textures: [`Presenter::draw_texture`] (GIF frames, shader output)
//!   and [`Presenter::draw_nv12`] (decoded video) draw a single
//!   full-screen triangle with a "cover" fit.
//!
//! Every draw is followed by exactly one `Present`, and nothing is drawn
//! unless a player has a new frame. DWM keeps showing the last frame.
#![cfg(windows)]

pub mod shaders;
mod textures;

pub use textures::{Nv12Texture, RenderTarget, Texture};

use animashun_core::geom::cover_uv;
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1,
    D3D_FEATURE_LEVEL_11_0, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BLEND_DESC, D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD,
    D3D11_BUFFER_DESC, D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_FLAG,
    D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_RENDER_TARGET_BLEND_DESC,
    D3D11_SAMPLER_DESC, D3D11_SDK_VERSION, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_USAGE_DEFAULT, D3D11_VIEWPORT,
    D3D11CreateDevice, ID3D11BlendState, ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread,
    ID3D11PixelShader, ID3D11RenderTargetView, ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D,
    ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_MWA_NO_ALT_ENTER, DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
    DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIDevice3, IDXGIFactory2,
    IDXGISwapChain1,
};
use windows::core::{Error, HRESULT, Interface, Result};

/// Size of a surface in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

impl Size {
    pub fn scaled(self, scale: f32) -> Size {
        Size {
            width: ((self.width as f32 * scale).round() as u32).max(1),
            height: ((self.height as f32 * scale).round() as u32).max(1),
        }
    }
}

/// Shaders and states shared by all texture draws, created on first use
/// so a still-image presenter never builds them.
struct Pipeline {
    vs: ID3D11VertexShader,
    ps_blit: ID3D11PixelShader,
    ps_nv12: ID3D11PixelShader,
    ps_overlay: ID3D11PixelShader,
    blend: ID3D11BlendState,
    sampler: ID3D11SamplerState,
    constants: ID3D11Buffer,
}

/// A premultiplied-alpha image drawn over every frame just before it is
/// presented, at `x`, `y` in window pixels (used by widgets).
pub struct Overlay {
    pub texture: Texture,
    pub x: i32,
    pub y: i32,
}

/// Constants for the built-in visualiser shader; matches `cbuffer Vis`.
#[repr(C, align(16))]
#[derive(Debug, Clone, Copy)]
pub struct VisualiserParams {
    pub color_low: [f32; 4],
    pub color_high: [f32; 4],
    /// Bars, style (0 bars, 1 mirrored, 2 wave, 3 dots), edge (0 bottom,
    /// 1 top, 2 centre), gain.
    pub p0: [f32; 4],
    /// Opacity, rainbow (0 or 1), bar fill, unused.
    pub p1: [f32; 4],
    /// Width and height of the rectangle in pixels.
    pub p2: [f32; 4],
    pub spectrum: [f32; 64],
    pub wave: [f32; 64],
}

/// The visualiser widget: its rectangle in window pixels and its inputs.
/// Update `params` with fresh audio before each present.
pub struct Visualiser {
    pub x: i32,
    pub y: i32,
    pub size: Size,
    pub params: VisualiserParams,
}

pub struct Presenter {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    swap_chain: IDXGISwapChain1,
    size: Size,
    rtv: Option<ID3D11RenderTargetView>,
    pipeline: Option<Pipeline>,
    overlay: Option<Overlay>,
    visualiser: Option<Visualiser>,
    vis_ps: Option<(ID3D11PixelShader, ID3D11Buffer)>,
}

fn create_device(
    driver: D3D_DRIVER_TYPE,
    flags: D3D11_CREATE_DEVICE_FLAG,
) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0];
    let mut device = None;
    let mut context = None;
    unsafe {
        D3D11CreateDevice(
            None,
            driver,
            HMODULE::default(),
            flags,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
    }
    match (device, context) {
        (Some(d), Some(c)) => Ok((d, c)),
        _ => Err(Error::from_hresult(HRESULT(0x887A0001u32 as i32))), // DXGI_ERROR_INVALID_CALL
    }
}

/// Hardware device with video support, then without, then WARP.
fn best_device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let bgra = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
    create_device(D3D_DRIVER_TYPE_HARDWARE, bgra | D3D11_CREATE_DEVICE_VIDEO_SUPPORT)
        .or_else(|_| create_device(D3D_DRIVER_TYPE_HARDWARE, bgra))
        .or_else(|_| create_device(D3D_DRIVER_TYPE_WARP, bgra))
}

impl Presenter {
    /// Create a device and a two-buffer flip-discard swap chain for `hwnd`.
    pub fn new(hwnd: HWND, size: Size) -> Result<Self> {
        let (device, context) = best_device()?;
        // Media Foundation uses the device from its own threads.
        if let Ok(mt) = device.cast::<ID3D11Multithread>() {
            unsafe {
                let _ = mt.SetMultithreadProtected(true);
            }
        }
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
        Ok(Self {
            device,
            context,
            swap_chain,
            size,
            rtv: None,
            pipeline: None,
            overlay: None,
            visualiser: None,
            vis_ps: None,
        })
    }

    pub fn device(&self) -> &ID3D11Device {
        &self.device
    }

    pub fn context(&self) -> &ID3D11DeviceContext {
        &self.context
    }

    pub fn size(&self) -> Size {
        self.size
    }

    /// Resize the buffers, e.g. after a resolution or DPI change.
    pub fn resize(&mut self, size: Size) -> Result<()> {
        if size == self.size {
            return Ok(());
        }
        self.rtv = None;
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

    /// With flip-model swap chains in D3D11, buffer 0 is always the current
    /// back buffer, so one view can be kept until the next resize.
    fn back_buffer_rtv(&mut self) -> Result<ID3D11RenderTargetView> {
        if let Some(rtv) = &self.rtv {
            return Ok(rtv.clone());
        }
        let back = self.back_buffer()?;
        let mut rtv = None;
        unsafe { self.device.CreateRenderTargetView(&back, None, Some(&mut rtv))? };
        let rtv = rtv.ok_or_else(|| Error::from_hresult(HRESULT(0x887A0001u32 as i32)))?;
        self.rtv = Some(rtv.clone());
        Ok(rtv)
    }

    /// Set or clear the overlay. Takes effect on the next present.
    pub fn set_overlay(&mut self, overlay: Option<Overlay>) {
        self.overlay = overlay;
    }

    pub fn has_overlay(&self) -> bool {
        self.overlay.is_some()
    }

    /// Set or clear the visualiser widget. Clearing frees its shader.
    pub fn set_visualiser(&mut self, vis: Option<Visualiser>) {
        if vis.is_none() {
            self.vis_ps = None;
        }
        self.visualiser = vis;
    }

    pub fn visualiser_mut(&mut self) -> Option<&mut Visualiser> {
        self.visualiser.as_mut()
    }

    fn present(&mut self) -> Result<()> {
        if let Some(ov) = self.overlay.take() {
            let result = self.draw_overlay(&ov);
            self.overlay = Some(ov);
            result?;
        }
        if let Some(vis) = self.visualiser.take() {
            let result = self.draw_visualiser(&vis);
            self.visualiser = Some(vis);
            result?;
        }
        unsafe { self.swap_chain.Present(1, DXGI_PRESENT(0)).ok() }
    }

    fn draw_overlay(&mut self, ov: &Overlay) -> Result<()> {
        let rtv = self.back_buffer_rtv()?;
        let context = self.context.clone();
        let p = self.pipeline()?;
        let (ps, blend) = (p.ps_overlay.clone(), p.blend.clone());
        unsafe { context.OMSetBlendState(&blend, None, 0xFFFF_FFFF) };
        let size = Size { width: ov.texture.width, height: ov.texture.height };
        let result =
            self.draw_at(&rtv, ov.x, ov.y, size, Some(&ps), &[Some(ov.texture.srv.clone())], [1.0, 1.0, 0.0, 0.0]);
        unsafe { context.OMSetBlendState(None, None, 0xFFFF_FFFF) };
        result
    }

    fn draw_visualiser(&mut self, vis: &Visualiser) -> Result<()> {
        if self.vis_ps.is_none() {
            let fail = |e: String| Error::new(HRESULT(0x80004005u32 as i32), e);
            let code = shaders::compile(shaders::BUILTIN, "ps_visualiser", "ps_4_0").map_err(fail)?;
            let mut ps = None;
            let mut buffer = None;
            unsafe {
                self.device.CreatePixelShader(&code, None, Some(&mut ps))?;
                let bd = D3D11_BUFFER_DESC {
                    ByteWidth: size_of::<VisualiserParams>() as u32,
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    ..Default::default()
                };
                self.device.CreateBuffer(&bd, None, Some(&mut buffer))?;
            }
            let missing = || Error::from_hresult(HRESULT(0x80004005u32 as i32));
            self.vis_ps = Some((ps.ok_or_else(missing)?, buffer.ok_or_else(missing)?));
        }
        let (ps, buffer) = self.vis_ps.clone().expect("visualiser shader");
        let rtv = self.back_buffer_rtv()?;
        let context = self.context.clone();
        let blend = self.pipeline()?.blend.clone();
        unsafe {
            context.UpdateSubresource(&buffer, 0, None, (&vis.params as *const VisualiserParams).cast(), 0, 0);
            context.PSSetConstantBuffers(1, Some(&[Some(buffer)]));
            context.OMSetBlendState(&blend, None, 0xFFFF_FFFF);
        }
        let result = self.draw_at(&rtv, vis.x, vis.y, vis.size, Some(&ps), &[None], [1.0, 1.0, 0.0, 0.0]);
        unsafe { context.OMSetBlendState(None, None, 0xFFFF_FFFF) };
        result
    }

    /// Fill the window with one colour (RGBA, 0 to 1) and present.
    pub fn present_color(&mut self, rgba: [f32; 4]) -> Result<()> {
        let rtv = self.back_buffer_rtv()?;
        unsafe { self.context.ClearRenderTargetView(&rtv, &rgba) };
        self.present()
    }

    /// Upload tightly packed RGBA8 pixels of exactly the swap chain's size
    /// and present them.
    pub fn present_rgba(&mut self, pixels: &[u8]) -> Result<()> {
        let Size { width, height } = self.size;
        let row_pitch = width * 4;
        assert_eq!(pixels.len(), (row_pitch * height) as usize, "frame size must match the swap chain");
        let back = self.back_buffer()?;
        unsafe { self.context.UpdateSubresource(&back, 0, None, pixels.as_ptr().cast(), row_pitch, 0) };
        self.present()
    }

    fn pipeline(&mut self) -> Result<&Pipeline> {
        if self.pipeline.is_none() {
            self.pipeline = Some(self.build_pipeline()?);
        }
        Ok(self.pipeline.as_ref().expect("pipeline"))
    }

    fn build_pipeline(&self) -> Result<Pipeline> {
        let fail = |e: String| Error::new(HRESULT(0x80004005u32 as i32), e);
        let vs_code = shaders::compile(shaders::BUILTIN, "vs_main", "vs_4_0").map_err(fail)?;
        let blit_code = shaders::compile(shaders::BUILTIN, "ps_blit", "ps_4_0").map_err(fail)?;
        let nv12_code = shaders::compile(shaders::BUILTIN, "ps_nv12", "ps_4_0").map_err(fail)?;
        let overlay_code = shaders::compile(shaders::BUILTIN, "ps_overlay", "ps_4_0").map_err(fail)?;
        let mut vs = None;
        let mut ps_blit = None;
        let mut ps_nv12 = None;
        let mut ps_overlay = None;
        let mut blend = None;
        let mut sampler = None;
        let mut constants = None;
        unsafe {
            self.device.CreateVertexShader(&vs_code, None, Some(&mut vs))?;
            self.device.CreatePixelShader(&blit_code, None, Some(&mut ps_blit))?;
            self.device.CreatePixelShader(&nv12_code, None, Some(&mut ps_nv12))?;
            self.device.CreatePixelShader(&overlay_code, None, Some(&mut ps_overlay))?;
            let mut bd = D3D11_BLEND_DESC::default();
            bd.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            self.device.CreateBlendState(&bd, Some(&mut blend))?;
            let sd = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            self.device.CreateSamplerState(&sd, Some(&mut sampler))?;
            let bd = D3D11_BUFFER_DESC {
                ByteWidth: 16,
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                ..Default::default()
            };
            self.device.CreateBuffer(&bd, None, Some(&mut constants))?;
        }
        let missing = || Error::from_hresult(HRESULT(0x80004005u32 as i32));
        Ok(Pipeline {
            vs: vs.ok_or_else(missing)?,
            ps_blit: ps_blit.ok_or_else(missing)?,
            ps_nv12: ps_nv12.ok_or_else(missing)?,
            ps_overlay: ps_overlay.ok_or_else(missing)?,
            blend: blend.ok_or_else(missing)?,
            sampler: sampler.ok_or_else(missing)?,
            constants: constants.ok_or_else(missing)?,
        })
    }

    /// Draw `views` with `ps` over the whole of `target`, mapping texture
    /// coordinates through `uv_transform`. Does not present.
    fn draw_fullscreen(
        &mut self,
        target: &ID3D11RenderTargetView,
        target_size: Size,
        ps: Option<&ID3D11PixelShader>,
        views: &[Option<ID3D11ShaderResourceView>],
        uv_transform: [f32; 4],
    ) -> Result<()> {
        self.draw_at(target, 0, 0, target_size, ps, views, uv_transform)
    }

    /// Draw into the rectangle at `x`, `y` of size `size` within `target`.
    #[allow(clippy::too_many_arguments)]
    fn draw_at(
        &mut self,
        target: &ID3D11RenderTargetView,
        x: i32,
        y: i32,
        target_size: Size,
        ps: Option<&ID3D11PixelShader>,
        views: &[Option<ID3D11ShaderResourceView>],
        uv_transform: [f32; 4],
    ) -> Result<()> {
        let context = self.context.clone();
        let p = self.pipeline()?;
        let ps = ps.unwrap_or(&p.ps_blit);
        unsafe {
            context.UpdateSubresource(&p.constants, 0, None, uv_transform.as_ptr().cast(), 0, 0);
            context.OMSetRenderTargets(Some(&[Some(target.clone())]), None);
            context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                TopLeftX: x as f32,
                TopLeftY: y as f32,
                Width: target_size.width as f32,
                Height: target_size.height as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            }]));
            context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            context.IASetInputLayout(None);
            context.VSSetShader(&p.vs, None);
            context.PSSetShader(ps, None);
            context.PSSetConstantBuffers(0, Some(&[Some(p.constants.clone())]));
            context.PSSetSamplers(0, Some(&[Some(p.sampler.clone())]));
            context.PSSetShaderResources(0, Some(views));
            context.Draw(3, 0);
            // Unbind so the next frame can write these textures again.
            context.PSSetShaderResources(0, Some(&[None, None]));
            context.OMSetRenderTargets(None, None);
        }
        Ok(())
    }

    /// Draw an RGBA texture with a cover fit and present.
    pub fn draw_texture(&mut self, tex: &Texture) -> Result<()> {
        let rtv = self.back_buffer_rtv()?;
        let uv = cover_uv(tex.width, tex.height, self.size.width, self.size.height);
        self.draw_fullscreen(&rtv, self.size, None, &[Some(tex.srv.clone())], uv)?;
        self.present()
    }

    /// Draw a decoded NV12 video frame with a cover fit and present.
    pub fn draw_nv12(&mut self, frame: &Nv12Texture) -> Result<()> {
        let rtv = self.back_buffer_rtv()?;
        let uv = cover_uv(frame.width, frame.height, self.size.width, self.size.height);
        let ps = self.pipeline()?.ps_nv12.clone();
        self.draw_fullscreen(&rtv, self.size, Some(&ps), &[Some(frame.luma.clone()), Some(frame.chroma.clone())], uv)?;
        self.present()
    }

    /// Run a full-screen pixel shader into `target` (for shader wallpapers,
    /// which render at a reduced scale). `bind` sets the shader's own
    /// constant buffers after the shared pipeline is bound. Does not present.
    pub fn render_shader(
        &mut self,
        target: &RenderTarget,
        ps: &ID3D11PixelShader,
        bind: impl FnOnce(&ID3D11DeviceContext),
    ) -> Result<()> {
        let context = self.context.clone();
        let p = self.pipeline()?;
        let vs = p.vs.clone();
        unsafe {
            context.OMSetRenderTargets(Some(&[Some(target.rtv.clone())]), None);
            context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: target.width as f32,
                Height: target.height as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            }]));
            context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            context.IASetInputLayout(None);
            context.VSSetShader(&vs, None);
            context.PSSetShader(ps, None);
            bind(&context);
            context.Draw(3, 0);
            context.OMSetRenderTargets(None, None);
        }
        Ok(())
    }

    /// Stretch `source` over the whole window (it already has the window's
    /// aspect ratio) and present.
    pub fn present_target(&mut self, source: &RenderTarget) -> Result<()> {
        let rtv = self.back_buffer_rtv()?;
        self.draw_fullscreen(&rtv, self.size, None, &[Some(source.srv.clone())], [1.0, 1.0, 0.0, 0.0])?;
        self.present()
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
