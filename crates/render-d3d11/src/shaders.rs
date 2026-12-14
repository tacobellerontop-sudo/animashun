//! Built-in HLSL and runtime compilation with `D3DCompile`.
//!
//! The built-in shaders are tiny and compile in a few milliseconds, once
//! per presenter. `d3dcompiler_47.dll` ships with Windows 10 and later.

use windows::Win32::Graphics::Direct3D::Fxc::{D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile};
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::core::{PCSTR, Result};

pub const BUILTIN: &str = r#"
struct VOut {
    float4 pos : SV_Position;
    float2 uv  : TEXCOORD0;
};

// One triangle that covers the whole target; no vertex buffer needed.
VOut vs_main(uint id : SV_VertexID) {
    VOut o;
    float2 uv = float2((id << 1) & 2, id & 2);
    o.pos = float4(uv * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
    o.uv = uv;
    return o;
}

cbuffer Blit : register(b0) {
    float4 uv_transform; // xy scale, zw offset
};

Texture2D tex0 : register(t0);
Texture2D tex1 : register(t1);
SamplerState samp : register(s0);

float4 ps_blit(VOut i) : SV_Target {
    return float4(tex0.Sample(samp, i.uv * uv_transform.xy + uv_transform.zw).rgb, 1.0);
}

// Premultiplied-alpha overlay (widgets), drawn with blending on.
float4 ps_overlay(VOut i) : SV_Target {
    return tex0.Sample(samp, i.uv);
}

// NV12 from the video decoder: BT.709, limited range.
float4 ps_nv12(VOut i) : SV_Target {
    float2 uv = i.uv * uv_transform.xy + uv_transform.zw;
    float y = (tex0.Sample(samp, uv).r - 16.0 / 255.0) * (255.0 / 219.0);
    float2 c = (tex1.Sample(samp, uv).rg - 128.0 / 255.0) * (255.0 / 224.0);
    float3 rgb = float3(
        y + 1.5748 * c.y,
        y - 0.1873 * c.x - 0.4681 * c.y,
        y + 1.8556 * c.x);
    return float4(saturate(rgb), 1.0);
}
"#;

/// Compile HLSL source. On failure the error carries the compiler's message.
pub fn compile(source: &str, entry: &str, target: &str) -> std::result::Result<Vec<u8>, String> {
    let entry_c = format!("{entry}\0");
    let target_c = format!("{target}\0");
    let mut code: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    let result: Result<()> = unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            PCSTR::null(),
            None,
            None,
            PCSTR(entry_c.as_ptr()),
            PCSTR(target_c.as_ptr()),
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    match (result, code) {
        (Ok(()), Some(blob)) => Ok(blob_bytes(&blob).to_vec()),
        (r, _) => {
            let msg = errors.map(|e| String::from_utf8_lossy(blob_bytes(&e)).into_owned());
            Err(msg.unwrap_or_else(|| format!("{:?}", r.err())))
        }
    }
}

fn blob_bytes(blob: &ID3DBlob) -> &[u8] {
    unsafe { std::slice::from_raw_parts(blob.GetBufferPointer() as *const u8, blob.GetBufferSize()) }
}
