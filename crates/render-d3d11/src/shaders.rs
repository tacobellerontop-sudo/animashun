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

// The visualiser widget, drawn into its rectangle with blending on.
cbuffer Vis : register(b1) {
    float4 vis_low;    // rgb
    float4 vis_high;   // rgb
    float4 vis_p0;     // bars, style, edge, gain
    float4 vis_p1;     // opacity, rainbow, fill, unused
    float4 vis_p2;     // width px, height px
    float4 vis_spec[16];
    float4 vis_wave[16];
};

float vis_spectrum(float x) { int i = clamp((int)(x * 64.0), 0, 63); return vis_spec[i / 4][i % 4]; }
float vis_wave_at(float x) { int i = clamp((int)(x * 64.0), 0, 63); return vis_wave[i / 4][i % 4]; }

float4 ps_visualiser(VOut i) : SV_Target {
    float bars = vis_p0.x;
    int style = (int)vis_p0.y;
    int edge = (int)vis_p0.z;
    float gain = vis_p0.w;
    float2 px = vis_p2.xy;
    float2 uv = i.uv;

    float slot = floor(uv.x * bars);
    float cx = (slot + 0.5) / bars;
    float v = saturate(vis_spectrum(cx) * gain);
    float sx = frac(uv.x * bars) - 0.5;              // -0.5..0.5 across the slot
    float in_bar = step(abs(sx), vis_p1.z * 0.5);

    // Distance from the base: the chosen edge, or the middle line.
    float h = edge == 0 ? 1.0 - uv.y : (edge == 1 ? uv.y : abs(uv.y - 0.5) * 2.0);
    float a = 0.0;
    float g = h;
    if (style == 0) {
        a = in_bar * step(h, v);
    } else if (style == 1) {
        g = abs(uv.y - 0.5) * 2.0;
        a = in_bar * step(g, v);
    } else if (style == 2) {
        float w = clamp(vis_wave_at(uv.x) * gain, -1.0, 1.0);
        float d = abs(uv.y - (0.5 - 0.5 * w)) * px.y;
        a = smoothstep(2.5, 1.0, d);
        g = abs(w);
    } else {
        float r = max(px.x / bars * vis_p1.z * 0.5, 1.5);
        float2 d = float2(sx * px.x / bars, (h - v) * px.y);
        a = smoothstep(r, r - 1.0, length(d));
        g = v;
    }

    float3 rgb = vis_p1.y > 0.5
        ? 0.55 + 0.45 * cos(6.2831 * (cx * 0.85 + float3(0.0, 0.33, 0.67)))
        : lerp(vis_low.rgb, vis_high.rgb, saturate(g));
    a *= vis_p1.x;
    return float4(rgb * a, a);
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

#[cfg(test)]
mod tests {
    /// Every built-in entry point must compile with the real compiler.
    #[test]
    fn builtin_shaders_compile() {
        for (entry, target) in [
            ("vs_main", "vs_4_0"),
            ("ps_blit", "ps_4_0"),
            ("ps_overlay", "ps_4_0"),
            ("ps_nv12", "ps_4_0"),
            ("ps_visualiser", "ps_4_0"),
        ] {
            super::compile(super::BUILTIN, entry, target).unwrap_or_else(|e| panic!("{entry}: {e}"));
        }
    }
}
