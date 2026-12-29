//! Hardware-accelerated Direct3D 11 Liquid Glass renderer.
//!
//! Lazily initialized only when the user enables `Material::Glass`, so `Material::Blur` keeps
//! Smooth's lightweight WARP-only memory footprint. Renders Gaussian frost (once per screen,
//! shared by every island and panel), Snell's-law meniscus refraction, Apple iOS 26 neutral
//! `aberrate()` dispersion, smooth corner-wrapping normals, and the crisp 1px SDF Fresnel
//! border directly into a composition swap chain in under 1 ms.
use crate::glass::{Liquid, Shape};
use crate::painter::Bitmap;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::rc::Rc;
use windows::core::*;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::WinRT::Composition::ICompositorInterop;
use windows::UI::Composition::*;

#[link(name = "d3dcompiler")]
extern "system" {
    fn D3DCompile(
        psrcdata: *const c_void,
        srcdatasize: usize,
        psourcename: *const u8,
        pdefines: *const c_void,
        pinclude: *const c_void,
        pentrypoint: *const u8,
        ptarget: *const u8,
        flags1: u32,
        flags2: u32,
        ppcode: *mut Option<ID3DBlob>,
        pperrormsgs: *mut Option<ID3DBlob>,
    ) -> HRESULT;
}

const VS_SRC: &str = r#"
struct VSOut {
    float4 pos : SV_Position;
    float2 uv  : TEXCOORD0;
};
VSOut main(uint id : SV_VertexID) {
    VSOut o;
    float2 uv = float2((id << 1) & 2, id & 2);
    o.pos = float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    o.uv = uv;
    return o;
}
"#;

// 13-tap Gaussian blur kernel with configurable step direction (used H -> V -> H -> V).
const BLUR_PS_SRC: &str = r#"
Texture2D<float4> srcTex : register(t0);
SamplerState linSamp : register(s0);
cbuffer BlurParams : register(b0) {
    float2 dir;
    float2 _pad;
};
float4 main(float4 pos : SV_Position, float2 uv : TEXCOORD0) : SV_Target {
    // Sigma ~3.0 symmetric Gaussian weights normalized to 1.0.
    static const float w0 = 0.13298;
    static const float w1 = 0.12580;
    static const float w2 = 0.10621;
    static const float w3 = 0.08005;
    static const float w4 = 0.05387;
    static const float w5 = 0.03237;
    static const float w6 = 0.01737;
    static const float total = w0 + 2.0 * (w1 + w2 + w3 + w4 + w5 + w6);
    float3 c = srcTex.SampleLevel(linSamp, uv, 0).rgb * w0;
    c += (srcTex.SampleLevel(linSamp, uv + dir * 1.0, 0).rgb + srcTex.SampleLevel(linSamp, uv - dir * 1.0, 0).rgb) * w1;
    c += (srcTex.SampleLevel(linSamp, uv + dir * 2.0, 0).rgb + srcTex.SampleLevel(linSamp, uv - dir * 2.0, 0).rgb) * w2;
    c += (srcTex.SampleLevel(linSamp, uv + dir * 3.0, 0).rgb + srcTex.SampleLevel(linSamp, uv - dir * 3.0, 0).rgb) * w3;
    c += (srcTex.SampleLevel(linSamp, uv + dir * 4.0, 0).rgb + srcTex.SampleLevel(linSamp, uv - dir * 4.0, 0).rgb) * w4;
    c += (srcTex.SampleLevel(linSamp, uv + dir * 5.0, 0).rgb + srcTex.SampleLevel(linSamp, uv - dir * 5.0, 0).rgb) * w5;
    c += (srcTex.SampleLevel(linSamp, uv + dir * 6.0, 0).rgb + srcTex.SampleLevel(linSamp, uv - dir * 6.0, 0).rgb) * w6;
    return float4(c / total, 1.0);
}
"#;

const GLASS_PS_SRC: &str = r#"
Texture2D<float4> srcTex : register(t0);
Texture2D<float4> sharpTex : register(t1);
SamplerState linSamp : register(s0);
cbuffer GlassParams : register(b0) {
    float2 rectPos;
    float2 rectSize;
    float2 overlaySize;
    float  corner;
    float  depthPx;
    float  refrAmp;
    float  dispAmp;
    float  dispBase;
    float  frostT;
    float2 lightDir;
    float  intensity;
    float  splay;
    float  dark;
    float  thinBar;
    float  hasFrost;
    float  border;
};

// Premultiplied alpha lets Windows composite the real desktop under the lens.
float barAlpha(float bevel) {
    return lerp(0.40 * frostT, 0.92, bevel);
}

// Keep the desktop hue and soften only extreme luminance behind the bar text.
float3 barColor(float3 col) {
    float y = dot(col, float3(0.2126, 0.7152, 0.0722));
    float l = dark > 0.5 ? y : 1.0 - y;
    float excess = max(l - 0.40, 0.0);
    float gain = 1.0 - excess * excess / ((0.18 + excess) * max(l, 0.001));
    float base = dark > 0.5 ? 0.0 : 1.0;
    return base + (col - base) * gain;
}

// Reuse the panel blur. A small local filter lets nearby colors through
// without compositing a sharp duplicate of the wallpaper or blurring it twice.
float3 barSample(float2 uv, float3 blurred, float bevel) {
    if (hasFrost < 0.5) return barColor(blurred);
    float2 stepUV = (1.0 + frostT * 2.0) / max(overlaySize, 1.0);
    float2 crossUV = float2(stepUV.x, -stepUV.y);
    float3 local = sharpTex.SampleLevel(linSamp, uv + stepUV, 0).rgb
                 + sharpTex.SampleLevel(linSamp, uv - stepUV, 0).rgb
                 + sharpTex.SampleLevel(linSamp, uv + crossUV, 0).rgb
                 + sharpTex.SampleLevel(linSamp, uv - crossUV, 0).rgb;
    float diffusion = saturate(frostT * 1.5) * (0.88 - 0.32 * bevel);
    return barColor(lerp(local * 0.25, blurred, diffusion));
}

float meniscusDeflect(float u, float ior) {
    float sinA = clamp((1.0 - u) * 0.78, 0.0, 0.78);
    float cosA = sqrt(max(1.0 - sinA * sinA, 0.08));
    float sinB = sinA / ior;
    float cosB = sqrt(max(1.0 - sinB * sinB, 0.01));
    float raw = min((sinA / cosA) - (sinB / cosB), 1.5);
    float smooth = pow(max(1.0 - u, 0.0), 1.55);
    return raw * smooth;
}

float3 aberrateSample(float2 uv, float2 off) {
    static const float fwd[3] = { 1.0, 2.0 / 3.0, 1.0 / 3.0 };
    static const float bwd[4] = { 0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0 };
    float3 s = float3(0.0, 0.0, 0.0);
    [unroll]
    for (int i = 0; i < 3; ++i) {
        float t = fwd[i];
        float3 c = srcTex.SampleLevel(linSamp, clamp(uv + t * off, 0.0, 1.0), 0).rgb;
        s.r += c.r * t;
        s.g += c.g * (1.0 - t);
    }
    [unroll]
    for (int j = 0; j < 4; ++j) {
        float t = bwd[j];
        float3 c = srcTex.SampleLevel(linSamp, clamp(uv - t * off, 0.0, 1.0), 0).rgb;
        s.g += c.g * (1.0 - t);
        s.b += c.b * t;
    }
    return float3(s.r * 0.5, s.g * (1.0 / 3.0), s.b * 0.5);
}

float4 main(float4 pos : SV_Position, float2 uv : TEXCOORD0) : SV_Target {
    float2 halfS = rectSize * 0.5;
    float2 p = uv * rectSize - halfS;
    float2 ap = abs(p);
    float2 q = ap - halfS + corner;
    float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - corner;
    if (d > 0.5) return float4(0.0, 0.0, 0.0, 0.0);

    float2 screenUV = (rectPos + uv * rectSize) / max(overlaySize, 1.0);
    float2 invOv = 1.0 / max(overlaySize, 1.0);
    // Gradual linear ramp from crystal-clear sharp image into the blurred buffer so moving
    // Frost off 0 never snaps suddenly from sharp to fully frosted.
    float frostMix = (hasFrost > 0.5) ? saturate(frostT * 3.0) : 0.0;

    // Fast path for flat interior pixels well inside the bevel.
    if (d < -depthPx - 3.5) {
        float2 clampedUV = clamp(screenUV, 0.0, 1.0);
        float3 col = srcTex.SampleLevel(linSamp, clampedUV, 0).rgb;
        if (thinBar > 0.5) {
            float alpha = barAlpha(0.0);
            return float4(barSample(clampedUV, col, 0.0) * alpha, alpha);
        }
        if (frostMix > 0.0 && frostMix < 1.0) {
            float3 sh = sharpTex.SampleLevel(linSamp, clampedUV, 0).rgb;
            col = lerp(sh, col, frostMix);
        }
        return float4(col, 1.0);
    }

    // Smooth corner-wrapping outward normal (no seams or gaps when depth > corner).
    float2 sp = float2(p.x >= 0.0 ? 1.0 : -1.0, p.y >= 0.0 ? 1.0 : -1.0);
    float2 g;
    if (q.x > 0.0 || q.y > 0.0) {
        float2 m = max(q, 0.0);
        float len = max(length(m), 1e-5);
        g = (m / len) * sp;
    } else {
        float blendW = max(depthPx, corner) * 0.70;
        float t = saturate((q.x - q.y) / blendW * 0.5 + 0.5);
        float sm = t * t * (3.0 - 2.0 * t);
        float2 n = float2(sm * sp.x, (1.0 - sm) * sp.y);
        g = n / max(length(n), 1e-5);
    }

    float u = saturate(-d / max(depthPx, 1.0));
    float bevelMask = pow(max(1.0 - u, 0.0), 1.10);
    float deflect = meniscusDeflect(u, 1.52);
    float shift = deflect * refrAmp;
    float2 baseUV = clamp(screenUV - g * shift * invOv, 0.0, 1.0);

    float3 col;
    if (dispAmp > 0.01 && dispBase > 0.05) {
        float disp = deflect * dispBase * dispAmp;
        col = aberrateSample(baseUV, g * disp * invOv);
    } else {
        col = srcTex.SampleLevel(linSamp, baseUV, 0).rgb;
    }
    if (thinBar > 0.5) {
        col = barSample(baseUV, col, bevelMask);
    } else if (frostMix > 0.0 && frostMix < 1.0) {
        float3 sh = sharpTex.SampleLevel(linSamp, baseUV, 0).rgb;
        col = lerp(sh, col, frostMix);
    }

    if (thinBar < 0.5 && frostMix < 1.0) {
        float luma = dot(col, float3(0.2126, 0.7152, 0.0722));
        float sat = 1.0 + (dark > 0.5 ? 0.28 : 0.22) * bevelMask * (1.0 - frostMix);
        col = saturate(lerp(float3(luma, luma, luma), col, sat));
    }

    float ndotl = -(g.x * lightDir.x + g.y * lightDir.y);
    float bp = bevelMask * bevelMask;
    float bevelHi = pow(max(ndotl, 0.0), 2.0) * bp * intensity * (0.18 + 0.22 * splay);
    float bevelOpp = pow(max(-ndotl, 0.0), 2.4) * bp * intensity * 0.12;
    col = saturate(col + bevelHi + bevelOpp);

    float shadeBand = saturate(1.0 - abs(d + 2.2) / 1.8);
    float shadeA = shadeBand * border * (dark > 0.5 ? 0.16 : 0.10) * (0.5 + 0.5 * abs(ndotl));
    if (thinBar < 0.5) col *= (1.0 - shadeA);

    float borderBand = saturate(1.0 - abs(d + 0.75) / 1.05);
    float fresnel = pow(saturate(1.0 - max(-d, 0.0) / 3.2), 2.0);
    float spec = pow(max(ndotl, 0.0), 1.8) * intensity;
    float opp = pow(max(-ndotl, 0.0), 2.2) * intensity * 0.55;
    float baseRim = (dark > 0.5 ? 0.18 : 0.26) * border;
    float rimA = saturate(borderBand * (baseRim + (0.85 * spec + 0.65 * opp) * border) + fresnel * 0.10 * border);

    float edgeAA = saturate(0.5 - d);
    float coverage = edgeAA * (thinBar > 0.5 ? barAlpha(bevelMask) : 1.0);
    return float4(lerp(col, float3(1.0, 1.0, 1.0), rimA) * coverage, coverage);
}
"#;

#[repr(C)]
#[derive(Clone, Copy)]
struct BlurCb {
    dir: [f32; 2],
    _pad: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct GlassCb {
    rect_pos: [f32; 2],
    rect_size: [f32; 2],
    overlay_size: [f32; 2],
    corner: f32,
    depth_px: f32,
    refr_amp: f32,
    disp_amp: f32,
    disp_base: f32,
    frost_t: f32,
    light_dir: [f32; 2],
    intensity: f32,
    splay: f32,
    dark: f32,
    thin_bar: f32,
    has_frost: f32,
    border: f32,
}

struct ScreenTex {
    w: u32,
    h: u32,
    sharp_tex: ID3D11Texture2D,
    sharp_srv: ID3D11ShaderResourceView,
    blur_w: u32,
    blur_h: u32,
    blur: Option<(ID3D11RenderTargetView, ID3D11ShaderResourceView, ID3D11RenderTargetView, ID3D11ShaderResourceView)>,
    last_wall: Option<std::rc::Weak<Bitmap>>,
    last_frost_q: i32,
}

thread_local! {
    static INSTANCE: RefCell<Option<Option<Rc<RefCell<LiquidGpu>>>>> = const { RefCell::new(None) };
}

pub struct LiquidGpu {
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    factory: IDXGIFactory2,
    vs: ID3D11VertexShader,
    blur_ps: ID3D11PixelShader,
    glass_ps: ID3D11PixelShader,
    sampler: ID3D11SamplerState,
    blur_cb: ID3D11Buffer,
    glass_cb: ID3D11Buffer,
    screens: HashMap<Option<(isize, bool)>, ScreenTex>,
}

fn compile(src: &str, target: &str) -> Result<Vec<u8>> {
    let mut blob: Option<ID3DBlob> = None;
    let mut err: Option<ID3DBlob> = None;
    let target_c = std::ffi::CString::new(target).unwrap();
    let hr = unsafe {
        D3DCompile(
            src.as_ptr() as _,
            src.len(),
            c"liquid.hlsl".as_ptr().cast(),
            std::ptr::null(),
            std::ptr::null(),
            c"main".as_ptr().cast(),
            target_c.as_ptr() as _,
            1 << 15, // D3DCOMPILE_OPTIMIZATION_LEVEL3
            0,
            &mut blob,
            &mut err,
        )
    };
    if hr.is_err() {
        return Err(Error::from_hresult(hr));
    }
    let blob = blob.ok_or_else(Error::empty)?;
    unsafe {
        let bytes = std::slice::from_raw_parts(blob.GetBufferPointer() as *const u8, blob.GetBufferSize());
        Ok(bytes.to_vec())
    }
}

fn make_buffer(dev: &ID3D11Device, bytes: usize) -> Result<ID3D11Buffer> {
    let desc = D3D11_BUFFER_DESC { ByteWidth: bytes as u32, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() };
    let mut buf = None;
    unsafe { dev.CreateBuffer(&desc, None, Some(&mut buf))? };
    buf.ok_or_else(Error::empty)
}

fn make_rt(dev: &ID3D11Device, w: u32, h: u32) -> Result<(ID3D11RenderTargetView, ID3D11ShaderResourceView)> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        ..Default::default()
    };
    let mut tex = None;
    unsafe { dev.CreateTexture2D(&desc, None, Some(&mut tex))? };
    let tex = tex.ok_or_else(Error::empty)?;
    let mut rtv = None;
    let mut srv = None;
    unsafe {
        dev.CreateRenderTargetView(&tex, None, Some(&mut rtv))?;
        dev.CreateShaderResourceView(&tex, None, Some(&mut srv))?;
    }
    Ok((rtv.ok_or_else(Error::empty)?, srv.ok_or_else(Error::empty)?))
}

impl LiquidGpu {
    fn new() -> Result<Self> {
        unsafe {
            let mut dev: Option<ID3D11Device> = None;
            let mut ctx: Option<ID3D11DeviceContext> = None;
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))?;
            let device = dev.ok_or_else(Error::empty)?;
            let ctx = ctx.ok_or_else(Error::empty)?;
            let dxgi: IDXGIDevice = device.cast()?;
            if let Ok(dxgi1) = dxgi.cast::<IDXGIDevice1>() {
                // Keep queued staging frames minimal (1 instead of default 3) to lower RAM & latency.
                let _ = dxgi1.SetMaximumFrameLatency(1);
            }
            let adapter: IDXGIAdapter = dxgi.GetAdapter()?;
            let factory: IDXGIFactory2 = adapter.GetParent()?;

            let vs_b = compile(VS_SRC, "vs_5_0")?;
            let blur_b = compile(BLUR_PS_SRC, "ps_5_0")?;
            let glass_b = compile(GLASS_PS_SRC, "ps_5_0")?;
            let mut vs = None;
            let mut blur_ps = None;
            let mut glass_ps = None;
            device.CreateVertexShader(&vs_b, None, Some(&mut vs))?;
            device.CreatePixelShader(&blur_b, None, Some(&mut blur_ps))?;
            device.CreatePixelShader(&glass_b, None, Some(&mut glass_ps))?;

            let sdesc = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            let mut sampler = None;
            device.CreateSamplerState(&sdesc, Some(&mut sampler))?;

            let blur_cb = make_buffer(&device, size_of::<BlurCb>())?;
            let glass_cb = make_buffer(&device, size_of::<GlassCb>())?;

            Ok(Self {
                device,
                ctx,
                factory,
                vs: vs.ok_or_else(Error::empty)?,
                blur_ps: blur_ps.ok_or_else(Error::empty)?,
                glass_ps: glass_ps.ok_or_else(Error::empty)?,
                sampler: sampler.ok_or_else(Error::empty)?,
                blur_cb,
                glass_cb,
                screens: HashMap::new(),
            })
        }
    }

    pub fn shared() -> Option<Rc<RefCell<Self>>> {
        INSTANCE.with(|cell| {
            let mut slot = cell.borrow_mut();
            if slot.is_none() {
                *slot = Some(Self::new().ok().map(|g| Rc::new(RefCell::new(g))));
            }
            slot.as_ref().unwrap().clone()
        })
    }

    // Looking up an idle device must not create a new Direct3D context.
    pub fn trim_shared() {
        INSTANCE.with(|cell| {
            if let Some(Some(gpu)) = cell.borrow().as_ref() {
                let mut g = gpu.borrow_mut();
                g.screens.clear();
                unsafe {
                    g.ctx.ClearState();
                    g.ctx.Flush();
                    if let Ok(dxgi) = g.device.cast::<IDXGIDevice3>() {
                        dxgi.Trim();
                    }
                }
            }
        });
    }

    pub fn forget(key: (isize, bool)) {
        INSTANCE.with(|cell| {
            if let Some(Some(gpu)) = cell.borrow().as_ref() {
                let mut g = gpu.borrow_mut();
                if g.screens.remove(&Some(key)).is_some() {
                    unsafe {
                        g.ctx.Flush();
                    }
                }
            }
        });
    }

    /// Run before the dispatcher and the COM apartment shut down, not in TLS teardown.
    pub fn shutdown() {
        Self::trim_shared();
        INSTANCE.with(|cell| {
            cell.borrow_mut().take();
        });
    }

    fn ensure_screen(&mut self, wall: &Rc<Bitmap>, frost_val: f32, scale: f32) -> Result<(ID3D11ShaderResourceView, ID3D11ShaderResourceView)> {
        // Replace the full-screen texture when a monitor returns to a bar-only crop.
        let key = wall.capture.map(|(monitor, _)| monitor);
        let need_new = self.screens.get(&key).is_none_or(|s| s.w != wall.w || s.h != wall.h);
        if need_new {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: wall.w,
                Height: wall.h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                ..Default::default()
            };
            let mut tex = None;
            unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut tex))? };
            let sharp_tex = tex.ok_or_else(Error::empty)?;
            let mut srv = None;
            unsafe { self.device.CreateShaderResourceView(&sharp_tex, None, Some(&mut srv))? };
            let sharp_srv = srv.ok_or_else(Error::empty)?;
            // Only diffusion uses quarter resolution. The sharp texture, rim and UI stay native.
            let blur_w = (wall.w / 4).max(16);
            let blur_h = (wall.h / 4).max(16);
            self.screens.insert(key, ScreenTex { w: wall.w, h: wall.h, sharp_tex, sharp_srv, blur_w, blur_h, blur: None, last_wall: None, last_frost_q: -1 });
        }

        let entry = self.screens.get_mut(&key).unwrap();
        let same_wall = entry.last_wall.as_ref().and_then(std::rc::Weak::upgrade).is_some_and(|w| Rc::ptr_eq(&w, wall));
        if !same_wall {
            unsafe {
                self.ctx.UpdateSubresource(&entry.sharp_tex, 0, None, wall.bgra.as_ptr() as _, wall.w * 4, 0);
            }
            entry.last_wall = Some(Rc::downgrade(wall));
            entry.last_frost_q = -1;
        }

        if frost_val <= 0.05 {
            // Free Gaussian blur render targets immediately when frost is turned off.
            entry.blur = None;
            entry.last_frost_q = -1;
            return Ok((entry.sharp_srv.clone(), entry.sharp_srv.clone()));
        }

        if entry.blur.is_none() {
            let (a_rtv, a_srv) = make_rt(&self.device, entry.blur_w, entry.blur_h)?;
            let (b_rtv, b_srv) = make_rt(&self.device, entry.blur_w, entry.blur_h)?;
            entry.blur = Some((a_rtv, a_srv, b_rtv, b_srv));
            entry.last_frost_q = -1;
        }
        let (blur_a_rtv, blur_a_srv, blur_b_rtv, blur_b_srv) = entry.blur.as_ref().unwrap();

        let frost_t = (frost_val / 24.0).clamp(0.0, 1.0);
        let frost_q = (frost_t * 200.0).round() as i32;
        if entry.last_frost_q != frost_q {
            unsafe {
                let vp = D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: entry.blur_w as f32, Height: entry.blur_h as f32, MinDepth: 0.0, MaxDepth: 1.0 };
                self.ctx.RSSetViewports(Some(&[vp]));
                self.ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                self.ctx.IASetInputLayout(None);
                self.ctx.VSSetShader(&self.vs, None);
                self.ctx.PSSetShader(&self.blur_ps, None);
                self.ctx.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
                self.ctx.PSSetConstantBuffers(0, Some(&[Some(self.blur_cb.clone())]));
                self.ctx.OMSetBlendState(None, None, u32::MAX);

                // Four separable passes, with a radius proportional to the frost slider.
                let inv_w = 1.0 / entry.blur_w as f32;
                let inv_h = 1.0 / entry.blur_h as f32;
                let s = frost_t * scale;
                let step1 = s * 0.95;
                let step2 = s * 1.95;

                let passes: [(&ID3D11ShaderResourceView, &ID3D11RenderTargetView, [f32; 2]); 4] = [
                    (&entry.sharp_srv, blur_a_rtv, [inv_w * step1, 0.0]),
                    (blur_a_srv, blur_b_rtv, [0.0, inv_h * step1]),
                    (blur_b_srv, blur_a_rtv, [inv_w * step2, 0.0]),
                    (blur_a_srv, blur_b_rtv, [0.0, inv_h * step2]),
                ];
                let empty_srv: [Option<ID3D11ShaderResourceView>; 1] = [None];
                for (src, dst, dir) in passes {
                    self.ctx.PSSetShaderResources(0, Some(&empty_srv));
                    let cb = BlurCb { dir, _pad: [0.0; 2] };
                    self.ctx.UpdateSubresource(&self.blur_cb, 0, None, &cb as *const _ as _, 0, 0);
                    self.ctx.OMSetRenderTargets(Some(&[Some(dst.clone())]), None);
                    self.ctx.PSSetShaderResources(0, Some(&[Some(src.clone())]));
                    self.ctx.Draw(3, 0);
                }
                self.ctx.PSSetShaderResources(0, Some(&empty_srv));
                self.ctx.OMSetRenderTargets(None, None);
            }
            entry.last_frost_q = frost_q;
        }
        Ok((blur_b_srv.clone(), entry.sharp_srv.clone()))
    }
}

pub struct GpuLens {
    gpu: Rc<RefCell<LiquidGpu>>,
    pub visual: SpriteVisual,
    swap: IDXGISwapChain1,
    rtv: Option<ID3D11RenderTargetView>,
    size: (u32, u32),
}

impl GpuLens {
    pub fn new(compositor: &Compositor, gpu: Rc<RefCell<LiquidGpu>>, w: u32, h: u32) -> Result<Self> {
        let (w, h) = (w.max(4), h.max(4));
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: w,
            Height: h,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Scaling: DXGI_SCALING_STRETCH,
            ..Default::default()
        };
        unsafe {
            let g = gpu.borrow();
            let swap = g.factory.CreateSwapChainForComposition(&g.device, &desc, None)?;
            let back: ID3D11Texture2D = swap.GetBuffer(0)?;
            let mut rtv = None;
            g.device.CreateRenderTargetView(&back, None, Some(&mut rtv))?;
            let rtv = rtv.ok_or_else(Error::empty)?;
            let surface = compositor.cast::<ICompositorInterop>()?.CreateCompositionSurfaceForSwapChain(&swap)?;
            let brush = compositor.CreateSurfaceBrushWithSurface(&surface)?;
            brush.SetStretch(CompositionStretch::Fill)?;
            let visual = compositor.CreateSpriteVisual()?;
            visual.SetBrush(&brush)?;
            visual.SetIsVisible(false)?;
            drop(g);
            Ok(Self { gpu, visual, swap, rtv: Some(rtv), size: (w, h) })
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(&mut self, wall: &Rc<Bitmap>, overlay: (f32, f32), shape: Shape, liq: &Liquid, scale: f32, dark: bool) -> Result<()> {
        let rw = (shape.rect.w.round() as u32).clamp(4, 3840);
        let rh = (shape.rect.h.round() as u32).clamp(4, 2160);
        let mut g = self.gpu.borrow_mut();
        unsafe {
            if self.size != (rw, rh) {
                g.ctx.OMSetRenderTargets(None, None);
                self.rtv = None;
                self.swap.ResizeBuffers(0, rw, rh, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SWAP_CHAIN_FLAG(0))?;
                let back: ID3D11Texture2D = self.swap.GetBuffer(0)?;
                let mut rtv = None;
                g.device.CreateRenderTargetView(&back, None, Some(&mut rtv))?;
                self.rtv = Some(rtv.ok_or_else(Error::empty)?);
                self.size = (rw, rh);
            }

            let has_frost = liq.frost > 0.05;
            let (blur_srv, sharp_srv) = g.ensure_screen(wall, liq.frost, scale)?;

            let min_half = (rw as f32 * 0.5).min(rh as f32 * 0.5).max(1.0);
            let corner = shape.radius.min(min_half).max(1.0);
            let depth_px = (liq.depth * scale).clamp(3.0, min_half);
            let refr_amp = (liq.refraction / 100.0) * depth_px * 1.45;
            let disp_amp = (liq.dispersion / 100.0) * 0.65;
            let disp_base = if disp_amp > 0.01 { refr_amp.max(depth_px * 0.16 * disp_amp) } else { refr_amp };
            let rad = liq.light_angle.to_radians();

            let cb = GlassCb {
                rect_pos: [shape.rect.x, shape.rect.y],
                rect_size: [rw as f32, rh as f32],
                overlay_size: [overlay.0.max(1.0), overlay.1.max(1.0)],
                corner,
                depth_px,
                refr_amp,
                disp_amp,
                disp_base,
                frost_t: (liq.frost / 24.0).clamp(0.0, 1.0),
                light_dir: [rad.cos(), rad.sin()],
                intensity: (liq.light_intensity / 100.0).clamp(0.0, 1.0),
                splay: (liq.splay / 100.0).clamp(0.0, 1.0),
                dark: if dark { 1.0 } else { 0.0 },
                thin_bar: if liq.thin_bar { 1.0 } else { 0.0 },
                has_frost: if has_frost { 1.0 } else { 0.0 },
                border: (liq.border / 100.0).clamp(0.0, 1.0),
            };

            let vp = D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: rw as f32, Height: rh as f32, MinDepth: 0.0, MaxDepth: 1.0 };
            g.ctx.UpdateSubresource(&g.glass_cb, 0, None, &cb as *const _ as _, 0, 0);
            g.ctx.RSSetViewports(Some(&[vp]));
            g.ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            g.ctx.IASetInputLayout(None);
            g.ctx.VSSetShader(&g.vs, None);
            g.ctx.PSSetShader(&g.glass_ps, None);
            g.ctx.PSSetSamplers(0, Some(&[Some(g.sampler.clone())]));
            g.ctx.PSSetConstantBuffers(0, Some(&[Some(g.glass_cb.clone())]));
            g.ctx.PSSetShaderResources(0, Some(&[Some(blur_srv), Some(sharp_srv)]));
            g.ctx.OMSetBlendState(None, None, u32::MAX);
            g.ctx.OMSetRenderTargets(Some(std::slice::from_ref(&self.rtv)), None);
            g.ctx.Draw(3, 0);
            let empty_srv: [Option<ID3D11ShaderResourceView>; 2] = [None, None];
            g.ctx.PSSetShaderResources(0, Some(&empty_srv));
            g.ctx.OMSetRenderTargets(None, None);
            let _ = self.swap.Present(0, DXGI_PRESENT(0));
            Ok(())
        }
    }
}
