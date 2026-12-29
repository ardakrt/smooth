//! A piece of glass: backdrop, tint, rim, shadow and content that all follow one shape.
//!
//! The shape is five numbers in one property set. Springs run on those numbers inside the
//! compositor, and everything else is an expression of them, so no part can lag behind another.
use crate::effect::Effect;
use crate::gfx::Gfx;
use crate::painter::Bitmap;
use crate::Layer;
use smooth_motion::{Animated, Spring};
use smooth_shapes::color::{Color, Palette};
use smooth_shapes::{rect, Rect};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::{IReference, PropertyValue, TimeSpan};
use windows::Graphics::Effects::{IGraphicsEffect, IGraphicsEffectSource};
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

pub fn ui_color(c: Color) -> windows::UI::Color {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    windows::UI::Color { A: q(c.a), R: q(c.r), G: q(c.g), B: q(c.b) }
}
pub fn single(v: f32) -> Result<IReference<f32>> {
    PropertyValue::CreateSingle(v)?.cast()
}
pub fn span(d: Duration) -> TimeSpan {
    TimeSpan { Duration: (d.as_nanos() / 100) as i64 }
}

/// How the glass is made; shared by all pieces on one screen.
#[derive(Clone)]
pub enum Backdrop {
    /// What is behind the window, blurred live by the compositor.
    Live,
    /// The wallpaper, blurred once. Placed at the origin of the overlay.
    Wallpaper(CompositionBrush),
    Solid,
}

/// Liquid Glass optical parameters (adapted from `SaMaili/liquid-glass-renderer`'s
/// `background-refraction-edge.frag` / `background-all.frag` math).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Liquid {
    /// A shallow optical edge for resting taskbar islands.
    pub thin_bar: bool,
    /// Master strength. The optical settings below include this factor.
    pub intensity: f32,
    /// Refraction displacement strength, 0–100.
    pub refraction: f32,
    /// Bevel/lens depth in logical pixels, 4–60.
    pub depth: f32,
    /// Chromatic aberration (RGB split) strength, 0–100.
    pub dispersion: f32,
    /// Diffusion blur radius inside the glass, 0–24.
    pub frost: f32,
    /// Light direction in degrees, -180–180.
    pub light_angle: f32,
    /// Specular rim & caustic intensity, 0–100.
    pub light_intensity: f32,
    /// Inner bevel sheen spread, 0–100.
    pub splay: f32,
    /// Subtle outer/inner glass border outline opacity, 0–100 (0 removes the border).
    pub border: f32,
}

impl Liquid {
    // A clear centre lets the compositor show the desktop directly. Keep the
    // stronger optical layer at the rim only. Mirrors barAlpha in the shader.
    fn lens_alpha(&self, bevel: f32) -> f32 {
        if !self.thin_bar {
            return 1.0;
        }
        let centre = 0.40 * (self.frost / 24.0).clamp(0.0, 1.0);
        centre + (0.92 - centre) * bevel
    }

    /// Keep panel settings intact and share the same screen blur across all islands.
    fn optics(mut self) -> Self {
        if self.thin_bar {
            self.depth = (2.5 + self.depth * 0.08).min(5.0);
            self.refraction = (self.refraction * 1.45).min(68.0);
            self.dispersion = 0.0;
            self.light_intensity = (self.light_intensity * 1.55).min(80.0);
            self.border = self.border.min(45.0);
        }
        self
    }
}

// Roll off very bright backgrounds behind light text (and vice versa) without
// darkening every pixel with a heavy tint. Matches barColor in the GPU shader.
fn bar_color((r, g, b): (f32, f32, f32), dark: bool) -> (f32, f32, f32) {
    let y = (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0;
    let l = if dark { y } else { 1.0 - y };
    let excess = (l - 0.40).max(0.0);
    let gain = 1.0 - excess * excess / ((0.18 + excess) * l.max(0.001));
    let base = if dark { 0.0 } else { 255.0 };
    let channel = |v: f32| base + (v - base) * gain;
    (channel(r), channel(g), channel(b))
}

pub struct GlassOptions {
    pub shadow: (f32, f32),
    pub blur: f32,
    pub liquid: Option<Liquid>,
    pub dark: bool,
}

pub struct GlassStyle {
    pub backdrop: Backdrop,
    pub shadow: Option<CompositionNineGridBrush>,
    pub shadow_reach: f32,
    bar_shadow: Option<CompositionNineGridBrush>,
    bar_reach: f32,
    pub frost_blur: f32,
    pub liquid: Option<Liquid>,
    pub raw_wall: Option<Rc<Bitmap>>,
    pub scale: f32,
    pub dark: bool,
}

impl GlassStyle {
    pub const BAR_RADIUS: f32 = 13.0;

    pub fn new(gfx: &Rc<Gfx>, backdrop: Backdrop, scale: f32, options: GlassOptions, raw_wall: Option<Rc<Bitmap>>) -> Result<GlassStyle> {
        let GlassOptions { shadow: (strength, radius), blur, liquid, dark } = options;
        let frost_blur = (blur * scale).max(0.0);
        let reach = (radius * scale).round();
        let strength = strength.clamp(0.0, 1.0);
        let make_shadow = |reach: f32, corner: f32, strength: f32| -> Result<Option<CompositionNineGridBrush>> {
            if strength <= 0.0 || reach < 1.0 {
                return Ok(None);
            }
            let corner = (corner * scale).round();
            let inset = reach + corner;
            let n = (inset * 2.0) as u32 + 2;
            let px = shadow_pixels(n, reach, corner, strength, liquid.is_some());
            let layer = gfx.layer()?;
            layer.paint(n as f32, n as f32, 1.0, |p| p.raw(n, n, &px))?;
            layer.stretch()?;
            let nine = gfx.compositor.CreateNineGridBrush()?;
            nine.SetInsets(inset)?;
            nine.SetSource(layer.brush())?;
            Ok(Some(nine))
        };
        let shadow = make_shadow(reach, 22.0, strength)?;
        let bar_reach = reach.min((10.0 * scale).round());
        let bar_shadow = if liquid.is_some() { make_shadow(bar_reach, Self::BAR_RADIUS, strength * 0.38)? } else { None };
        Ok(GlassStyle { backdrop, shadow, shadow_reach: reach, bar_shadow, bar_reach, frost_blur, liquid, raw_wall, scale, dark })
    }
}

/// Smooth Snell's-law meniscus refraction displacement (C¹ continuous, no infinite cliff at the edge).
fn meniscus_deflect(u: f32, ior: f32) -> f32 {
    let sin_a = ((1.0 - u) * 0.78).clamp(0.0, 0.78);
    let cos_a = (1.0 - sin_a * sin_a).max(0.08).sqrt();
    let sin_b = sin_a / ior;
    let cos_b = (1.0 - sin_b * sin_b).max(0.01).sqrt();
    let raw = ((sin_a / cos_a) - (sin_b / cos_b)).min(1.5);
    let smooth = (1.0 - u).powf(1.55);
    raw * smooth
}

/// Separable 3-pass box blur over a small BGRA buffer (fast approximation of Gaussian diffusion).
fn box_blur_bgra(buf: &mut [u8], w: usize, h: usize, radius: usize) {
    if w == 0 || h == 0 || radius == 0 {
        return;
    }
    let r = radius.min(w.max(h));
    let mut tmp = vec![0u8; buf.len()];
    let pass = |src: &[u8], dst: &mut [u8], n: usize, lines: usize, step: usize, line: usize| {
        let div = (2 * r + 1) as u32;
        for l in 0..lines {
            let at = |i: isize| l * line + (i.clamp(0, n as isize - 1) as usize) * step;
            for c in 0..3 {
                let mut sum: u32 = (-(r as isize)..=r as isize).map(|i| src[at(i) + c] as u32).sum();
                for i in 0..n as isize {
                    dst[at(i) + c] = (sum / div) as u8;
                    sum = sum + src[at(i + r as isize + 1) + c] as u32 - src[at(i - r as isize) + c] as u32;
                }
            }
            for i in 0..n {
                dst[l * line + i * step + 3] = 255;
            }
        }
    };
    for _ in 0..3 {
        pass(buf, &mut tmp, w, h, 4, w * 4);
        pass(&tmp, buf, h, w, w * 4, 4);
    }
}

/// Bilinear sample of RGB channels (BGRA layout) in one index calculation.
#[inline]
fn sample_rgb(buf: &[u8], w: usize, h: usize, x: f32, y: f32) -> (f32, f32, f32) {
    let fx = x.clamp(0.0, (w - 1) as f32);
    let fy = y.clamp(0.0, (h - 1) as f32);
    let x0 = fx.floor() as usize;
    let y0 = fy.floor() as usize;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let itx = 1.0 - tx;
    let ity = 1.0 - ty;
    let w00 = itx * ity;
    let w10 = tx * ity;
    let w01 = itx * ty;
    let w11 = tx * ty;
    let i00 = (y0 * w + x0) * 4;
    let i10 = (y0 * w + x1) * 4;
    let i01 = (y1 * w + x0) * 4;
    let i11 = (y1 * w + x1) * 4;
    let b = buf[i00] as f32 * w00 + buf[i10] as f32 * w10 + buf[i01] as f32 * w01 + buf[i11] as f32 * w11;
    let g = buf[i00 + 1] as f32 * w00 + buf[i10 + 1] as f32 * w10 + buf[i01 + 1] as f32 * w01 + buf[i11 + 1] as f32 * w11;
    let r = buf[i00 + 2] as f32 * w00 + buf[i10 + 2] as f32 * w10 + buf[i01 + 2] as f32 * w01 + buf[i11 + 2] as f32 * w11;
    (r, g, b)
}

/// Exact port of Apple iOS 26's `aberrate()` triangular linear dispersion kernel from
/// `SaMaili/liquid-glass-renderer` (`shaders/background-all.frag`).
/// Weights sum to exactly `(R=1.000, G=1.000, B=1.000)` so neutral areas never gain a tint cast.
#[inline]
fn aberrate_sample(buf: &[u8], w: usize, h: usize, cx: f32, cy: f32, ox: f32, oy: f32) -> (f32, f32, f32) {
    const FWD: [f32; 3] = [1.0, 2.0 / 3.0, 1.0 / 3.0];
    const BWD: [f32; 4] = [0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0];
    let (mut sr, mut sg, mut sb) = (0.0f32, 0.0f32, 0.0f32);
    for t in FWD {
        let (r, g, _) = sample_rgb(buf, w, h, cx + t * ox, cy + t * oy);
        sr += r * t;
        sg += g * (1.0 - t);
    }
    for t in BWD {
        let (_, g, b) = sample_rgb(buf, w, h, cx - t * ox, cy - t * oy);
        sg += g * (1.0 - t);
        sb += b * t;
    }
    (sr * 0.5, sg * (1.0 / 3.0), sb * 0.5)
}

/// Renders a pixel-accurate Liquid Glass lens texture matching `SaMaili/liquid-glass-renderer`:
/// - Snell's-law meniscus bevel with smooth radial corner blending (even when `depth > corner`)
/// - Exact Apple iOS 26 `aberrate()` dispersion (`R=1.0, G=1.0, B=1.0` — zero hue cast)
/// - Downsampled 3-pass separable Gaussian frost across the full glass surface (corners included)
/// - Crisp 1px SDF Fresnel border with opposite caustic bounce & inner thickness shadow
pub fn render_liquid_preview(src: &Bitmap, overlay: (f32, f32), shape: Shape, liq: &Liquid, scale: f32, dark: bool) -> (u32, u32, Vec<u8>) {
    let area = (shape.rect.w * shape.rect.h).max(1.0);
    let res = if area <= 1_000_000.0 { 1.0_f32 } else { (1_000_000.0 / area).sqrt().clamp(0.6, 1.0) };
    let rw = ((shape.rect.w * res).round() as usize).clamp(4, 1920);
    let rh = ((shape.rect.h * res).round() as usize).clamp(4, 1200);
    let (ow, oh) = (overlay.0.max(1.0), overlay.1.max(1.0));
    let (sw, sh) = (src.w.max(1) as usize, src.h.max(1) as usize);
    let sx_scale = (sw as f32 - 1.0) / ow;
    let sy_scale = (sh as f32 - 1.0) / oh;

    let half_w = rw as f32 * 0.5;
    let half_h = rh as f32 * 0.5;
    let min_half = half_w.min(half_h).max(1.0);
    let corner = (shape.radius * res).min(min_half).max(1.0);
    let depth_px = (liq.depth * scale * res).clamp(3.0, min_half);
    let inv_depth = 1.0 / depth_px;

    let has_frost = liq.frost > 0.05;
    let refr_amp = (liq.refraction / 100.0) * depth_px * 1.45;
    let disp_amp = (liq.dispersion / 100.0) * 0.65;
    let disp_base = if disp_amp > 0.01 { refr_amp.max(depth_px * 0.16 * disp_amp) } else { refr_amp };
    let use_prism = disp_amp > 0.01 && disp_base > 0.05;

    // Optional aggressively downsampled Gaussian frost buffer (never ds=1!).
    // `mappedFace()` vibrancy & milky veil are pre-baked onto the tiny buffer ONCE
    // instead of running per pixel across the entire panel.
    let blur_sigma = if has_frost { liq.frost * scale * res * (if liq.thin_bar { 0.48 } else { 0.85 }) } else { 0.0 };
    let pad = (disp_base * 1.5 * (1.0 + disp_amp)).ceil().clamp(4.0, 80.0) as usize;
    let frost_buf: Option<(Vec<u8>, usize, usize, f32)> = if has_frost {
        let ds: usize = if blur_sigma >= 12.0 {
            8
        } else if blur_sigma >= 3.0 {
            4
        } else {
            2
        };
        let ds_f = ds as f32;
        let cw = rw + pad * 2;
        let ch = rh + pad * 2;
        let dw = (cw / ds).max(4);
        let dh = (ch / ds).max(4);
        let mut buf = vec![0u8; dw * dh * 4];
        for y in 0..dh {
            let oy = shape.rect.y + ((y as f32 + 0.5) * ds_f - pad as f32) / res;
            let sy = oy * sy_scale;
            for x in 0..dw {
                let ox = shape.rect.x + ((x as f32 + 0.5) * ds_f - pad as f32) / res;
                let sx = ox * sx_scale;
                let (r, g, b) = sample_rgb(&src.bgra, sw, sh, sx, sy);
                let idx = (y * dw + x) * 4;
                buf[idx] = b.round().clamp(0.0, 255.0) as u8;
                buf[idx + 1] = g.round().clamp(0.0, 255.0) as u8;
                buf[idx + 2] = r.round().clamp(0.0, 255.0) as u8;
                buf[idx + 3] = 255;
            }
        }
        let r_ds = (blur_sigma / ds_f).round().max(1.0) as usize;
        box_blur_bgra(&mut buf, dw, dh, r_ds);
        Some((buf, dw, dh, ds_f))
    } else {
        None
    };

    // Unified sampling helper: zero-copy straight from `src` when frost == 0,
    // bilinear upsample from the pre-mapped downsampled frost buffer when frost > 0.
    let (sample_buf, sample_w, sample_h, map_origin_x, map_origin_y, map_scale_x, map_scale_y) = match &frost_buf {
        Some((buf, dw, dh, ds_f)) => (buf.as_slice(), *dw, *dh, pad as f32 / *ds_f, pad as f32 / *ds_f, 1.0 / *ds_f, 1.0 / *ds_f),
        None => (src.bgra.as_slice(), sw, sh, shape.rect.x * sx_scale, shape.rect.y * sy_scale, sx_scale / res, sy_scale / res),
    };

    let rad = liq.light_angle.to_radians();
    let (ldx, ldy) = (rad.cos(), rad.sin());
    let intensity = (liq.light_intensity / 100.0).clamp(0.0, 1.0);
    let splay = (liq.splay / 100.0).clamp(0.0, 1.0);
    let ior = 1.52;
    // Smooth corner transition width so normals never snap diagonally when depth > corner.
    let corner_blend_w = depth_px.max(corner) * 0.70;

    let mut out = vec![0u8; rw * rh * 4];
    let centre_alpha = liq.lens_alpha(0.0);
    for y in 0..rh {
        let sy = (y as f32 + 0.5) - half_h;
        let py = sy.abs();
        let qy = py - half_h + corner;
        for x in 0..rw {
            let sx = (x as f32 + 0.5) - half_w;
            let px = sx.abs();
            let qx = px - half_w + corner;
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - corner;
            let idx = (y * rw + x) * 4;
            if d > 0.5 {
                continue;
            }

            // Fast path for flat interior pixels well inside the bevel.
            if d < -depth_px - 3.5 {
                let fx = map_origin_x + x as f32 * map_scale_x;
                let fy = map_origin_y + y as f32 * map_scale_y;
                let rgb = sample_rgb(sample_buf, sample_w, sample_h, fx, fy);
                let (r, g, b) = if liq.thin_bar { bar_color(rgb, dark) } else { rgb };
                out[idx] = (b * centre_alpha).round().clamp(0.0, 255.0) as u8;
                out[idx + 1] = (g * centre_alpha).round().clamp(0.0, 255.0) as u8;
                out[idx + 2] = (r * centre_alpha).round().clamp(0.0, 255.0) as u8;
                out[idx + 3] = (255.0 * centre_alpha).round() as u8;
                continue;
            }

            // Smooth corner-wrapping outward normal (eliminates uncovered corners / 45° seams when depth > corner).
            let (gx, gy) = if qx > 0.0 || qy > 0.0 {
                let (mx, my) = (qx.max(0.0), qy.max(0.0));
                let len = mx.hypot(my).max(1e-5);
                (mx / len * sx.signum(), my / len * sy.signum())
            } else {
                let t = ((qx - qy) / corner_blend_w * 0.5 + 0.5).clamp(0.0, 1.0);
                let s = t * t * (3.0 - 2.0 * t);
                let nx = s * sx.signum();
                let ny = (1.0 - s) * sy.signum();
                let len = nx.hypot(ny).max(1e-5);
                (nx / len, ny / len)
            };

            let u = (-d * inv_depth).clamp(0.0, 1.0);
            let bevel_mask = (1.0 - u).powf(1.10);
            let deflect = meniscus_deflect(u, ior);
            let shift = deflect * refr_amp;
            let cx = map_origin_x + x as f32 * map_scale_x;
            let cy = map_origin_y + y as f32 * map_scale_y;
            let bx = cx - gx * shift * map_scale_x;
            let by = cy - gy * shift * map_scale_y;

            // Apple iOS 26 neutral-balanced chromatic aberration along the bevel normal.
            let (mut r, mut g, mut b) = if use_prism {
                let disp = deflect * disp_base * disp_amp;
                aberrate_sample(sample_buf, sample_w, sample_h, bx, by, gx * disp * map_scale_x, gy * disp * map_scale_y)
            } else {
                sample_rgb(sample_buf, sample_w, sample_h, bx, by)
            };

            if liq.thin_bar {
                (r, g, b) = bar_color((r, g, b), dark);
            } else if !has_frost {
                // Subtle vibrancy lift along the clear refracted bevel.
                let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                let sat = 1.0 + (if dark { 0.28 } else { 0.22 }) * bevel_mask;
                r = (luma + (r - luma) * sat).clamp(0.0, 255.0);
                g = (luma + (g - luma) * sat).clamp(0.0, 255.0);
                b = (luma + (b - luma) * sat).clamp(0.0, 255.0);
            }

            // Directional specular crescent + opposite caustic bounce + inner thickness shadow.
            let ndotl = -(gx * ldx + gy * ldy);
            let bevel_pow = bevel_mask * bevel_mask;
            let bevel_hi = ndotl.max(0.0).powi(2) * bevel_pow * intensity * (0.18 + 0.22 * splay) * 255.0;
            let bevel_opp = (-ndotl).max(0.0).powf(2.4) * bevel_pow * intensity * 0.12 * 255.0;
            let bevel_add = bevel_hi + bevel_opp;
            r = (r + bevel_add).clamp(0.0, 255.0);
            g = (g + bevel_add).clamp(0.0, 255.0);
            b = (b + bevel_add).clamp(0.0, 255.0);

            let shade_band = (1.0 - (d + 2.2).abs() / 1.8).clamp(0.0, 1.0);
            let border = (liq.border / 100.0).clamp(0.0, 1.0);
            let shade_a = shade_band
                * border
                * (if liq.thin_bar {
                    0.0
                } else if dark {
                    0.16
                } else {
                    0.10
                })
                * (0.5 + 0.5 * ndotl.abs());
            r *= 1.0 - shade_a;
            g *= 1.0 - shade_a;
            b *= 1.0 - shade_a;

            let border_band = (1.0 - (d + 0.75).abs() / 1.05).clamp(0.0, 1.0);
            let fresnel = (1.0 - (-d).max(0.0) / 3.2).clamp(0.0, 1.0).powi(2);
            let spec = ndotl.max(0.0).powf(1.8) * intensity;
            let opp = (-ndotl).max(0.0).powf(2.2) * intensity * 0.55;
            let base_rim = (if dark { 0.18 } else { 0.26 }) * border;
            let rim_a = (border_band * (base_rim + (0.85 * spec + 0.65 * opp) * border.max(0.0)) + fresnel * 0.10 * border).clamp(0.0, 0.96);

            let edge_aa = (0.5 - d).clamp(0.0, 1.0);
            let out_a = edge_aa * liq.lens_alpha(bevel_mask);
            let pre_b = (255.0 * rim_a + b * (1.0 - rim_a)) * out_a;
            let pre_g = (255.0 * rim_a + g * (1.0 - rim_a)) * out_a;
            let pre_r = (255.0 * rim_a + r * (1.0 - rim_a)) * out_a;

            out[idx] = pre_b.round().clamp(0.0, 255.0) as u8;
            out[idx + 1] = pre_g.round().clamp(0.0, 255.0) as u8;
            out[idx + 2] = pre_r.round().clamp(0.0, 255.0) as u8;
            out[idx + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    (rw as u32, rh as u32, out)
}

fn shadow_pixels(n: u32, reach: f32, corner: f32, strength: f32, hollow: bool) -> Vec<u8> {
    let half = n as f32 / 2.0;
    let edge = half - reach;
    let mut out = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let (px, py) = ((x as f32 + 0.5 - half).abs(), (y as f32 + 0.5 - half).abs());
            let (qx, qy) = (px - edge + corner, py - edge + corner);
            let d = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - corner;
            // A wide soft fall-off plus a tight contact shadow.
            let soft = (1.0 - (d / reach + 0.12).clamp(0.0, 1.0)).powi(3) * 0.62;
            let tight = (1.0 - (d / (reach * 0.22)).clamp(0.0, 1.0)).powi(2) * 0.30;
            // Keep the centre clear even when the lens has no frame yet or is disabled.
            let mask = if hollow { (d + 0.5).clamp(0.0, 1.0) * 0.55 } else { 1.0 };
            let a = ((soft + tight) * strength * mask).clamp(0.0, 1.0);
            out.extend_from_slice(&[0, 0, 0, (a * 255.0).round() as u8]);
        }
    }
    out
}

/// Where a piece of glass is, in physical pixels of its overlay. `ax`/`ay` say which point of it
/// stays put while it grows: `(0.5, 1.0)` is the middle of the bottom edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub rect: Rect,
    pub radius: f32,
}

#[derive(Clone)]
struct LiquidCache {
    params: Liquid,
    // A hidden or fading lens must not pin an old full-size monitor capture.
    wall: std::rc::Weak<Bitmap>,
    overlay: (f32, f32),
    scale: f32,
    dark: bool,
    last_key: Option<(i32, i32, i32, i32, i32)>,
}

pub struct Glass {
    gfx: Rc<Gfx>,
    pub root: ContainerVisual,
    props: CompositionPropertySet,
    backdrop: SpriteVisual,
    lens: Layer,
    gpu_lens: RefCell<Option<crate::liquid_gpu::GpuLens>>,
    sheen: SpriteVisual,
    tint: SpriteVisual,
    shadow: SpriteVisual,
    rim: ShapeVisual,
    /// Clipped to the shape; its origin is the overlay's origin.
    pub content: ContainerVisual,
    /// Not clipped; its origin is the overlay's origin too.
    pub above: ContainerVisual,
    anchor: Cell<(f32, f32)>,
    values: RefCell<[Animated; 5]>,
    visible: Cell<bool>,
    pressed: Cell<bool>,
    lifted: Cell<f32>,
    fade_until: Cell<Option<Instant>>,
    /// Blurs what other glass of the same window shows underneath.
    frost: RefCell<Option<SpriteVisual>>,
    liquid_cache: RefCell<Option<LiquidCache>>,
}

const NAMES: [&HSTRING; 5] = [h!("px"), h!("py"), h!("w"), h!("h"), h!("r")];

impl Glass {
    pub fn new(gfx: &Rc<Gfx>, overlay: (f32, f32)) -> Result<Glass> {
        let c = &gfx.compositor;
        let props = c.CreatePropertySet()?;
        for n in NAMES.iter().chain(&[h!("ax"), h!("ay")]) {
            props.InsertScalar(n, 0.0)?;
        }
        let expr = |e: &HSTRING| -> Result<ExpressionAnimation> {
            let x = c.CreateExpressionAnimationWithExpression(e)?;
            x.SetReferenceParameter(h!("g"), &props)?;
            Ok(x)
        };
        const POS: &str = "Vector2(g.px - g.w * g.ax, g.py - g.h * g.ay)";
        let pos2 = expr(&HSTRING::from(POS))?;
        let pos3 = expr(&HSTRING::from("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?;
        let size = expr(h!("Vector2(g.w, g.h)"))?;
        let radius = expr(h!("Vector2(Min(g.r, g.h / 2), Min(g.r, g.h / 2))"))?;

        let geo = c.CreateRoundedRectangleGeometry()?;
        geo.StartAnimation(h!("Offset"), &pos2)?;
        geo.StartAnimation(h!("Size"), &size)?;
        geo.StartAnimation(h!("CornerRadius"), &radius)?;

        let root = c.CreateContainerVisual()?;
        let shadow = c.CreateSpriteVisual()?;
        let body = c.CreateContainerVisual()?;
        body.SetSize(Vector2 { X: overlay.0, Y: overlay.1 })?;
        body.SetClip(&c.CreateGeometricClipWithGeometry(&geo)?)?;
        let backdrop = c.CreateSpriteVisual()?;
        backdrop.StartAnimation(h!("Offset"), &pos3)?;
        backdrop.StartAnimation(h!("Size"), &size)?;
        body.Children()?.InsertAtTop(&backdrop)?;

        let lens = gfx.layer()?;
        lens.stretch()?;
        lens.visual.StartAnimation(h!("Offset"), &pos3)?;
        lens.visual.StartAnimation(h!("Size"), &size)?;
        lens.visual.SetIsVisible(false)?;
        body.Children()?.InsertAtTop(&lens.visual)?;

        let (sheen, tint) = (c.CreateSpriteVisual()?, c.CreateSpriteVisual()?);
        for v in [&sheen, &tint] {
            v.StartAnimation(h!("Offset"), &pos3)?;
            v.StartAnimation(h!("Size"), &size)?;
            body.Children()?.InsertAtTop(v)?;
        }
        sheen.SetIsVisible(false)?;
        let content = c.CreateContainerVisual()?;
        body.Children()?.InsertAtTop(&content)?;
        let above = c.CreateContainerVisual()?;

        let rim = c.CreateShapeVisual()?;
        rim.SetSize(Vector2 { X: overlay.0, Y: overlay.1 })?;
        let line = c.CreateRoundedRectangleGeometry()?;
        line.StartAnimation(h!("Offset"), &expr(h!("Vector2(g.px - g.w * g.ax + 0.5, g.py - g.h * g.ay + 0.5)"))?)?;
        line.StartAnimation(h!("Size"), &expr(h!("Vector2(Max(g.w - 1, 0), Max(g.h - 1, 0))"))?)?;
        line.StartAnimation(h!("CornerRadius"), &expr(h!("Vector2(Min(g.r, g.h / 2) - 0.5, Min(g.r, g.h / 2) - 0.5)"))?)?;
        let shape = c.CreateSpriteShapeWithGeometry(&line)?;
        shape.SetStrokeThickness(1.0)?;
        rim.Shapes()?.Append(&shape)?;

        let kids = root.Children()?;
        kids.InsertAtTop(&shadow)?;
        kids.InsertAtTop(&body)?;
        kids.InsertAtTop(&rim)?;
        kids.InsertAtTop(&above)?;
        root.SetIsVisible(false)?;
        Ok(Glass {
            gfx: gfx.clone(),
            root,
            props,
            backdrop,
            lens,
            gpu_lens: RefCell::new(None),
            sheen,
            tint,
            shadow,
            rim,
            content,
            above,
            anchor: Cell::new((0.0, 0.0)),
            values: RefCell::new([Animated::new(0.0); 5]),
            visible: Cell::new(false),
            pressed: Cell::new(false),
            lifted: Cell::new(0.0),
            fade_until: Cell::new(None),
            frost: RefCell::new(None),
            liquid_cache: RefCell::new(None),
        })
    }

    /// For glass that lies on other glass. The live backdrop only knows what is behind the window, so
    /// without this the text underneath would shine through. Call it before `style`.
    pub fn over(&self) -> Result<()> {
        let v = self.gfx.compositor.CreateSpriteVisual()?;
        v.StartAnimation(h!("Offset"), &self.expr(h!("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?)?;
        v.StartAnimation(h!("Size"), &self.expr(h!("Vector2(g.w, g.h)"))?)?;
        self.backdrop.Parent()?.Children()?.InsertAbove(&v, &self.backdrop)?;
        self.frost.replace(Some(v));
        Ok(())
    }
    /// A formula in which `g` is the shape.
    fn expr(&self, e: &HSTRING) -> Result<ExpressionAnimation> {
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(e)?;
        x.SetReferenceParameter(h!("g"), &self.props)?;
        Ok(x)
    }

    fn bake_liquid(&self, shape: Shape, force: bool) -> Result<()> {
        let mut slot = self.liquid_cache.borrow_mut();
        let Some(cache) = slot.as_mut() else {
            self.lens.visual.SetIsVisible(false)?;
            if let Some(gl) = self.gpu_lens.borrow().as_ref() {
                gl.visual.SetIsVisible(false)?;
            }
            return Ok(());
        };
        if shape.rect.w < 4.0 || shape.rect.h < 4.0 {
            return Ok(());
        }
        let Some(wall) = cache.wall.upgrade().filter(|_| cache.params.intensity > 0.0) else {
            self.lens.visual.SetIsVisible(false)?;
            if let Some(gl) = self.gpu_lens.borrow().as_ref() {
                gl.visual.SetIsVisible(false)?;
            }
            return Ok(());
        };
        let key =
            ((shape.rect.x / 2.0).round() as i32, (shape.rect.y / 2.0).round() as i32, (shape.rect.w / 2.0).round() as i32, (shape.rect.h / 2.0).round() as i32, (shape.radius / 2.0).round() as i32);
        if !force && cache.last_key == Some(key) {
            return Ok(());
        }
        // Sampling coordinates are relative to the captured strip. The visual itself
        // stays in monitor coordinates, including on displays above the primary.
        let mut shape = shape;
        let mut overlay = cache.overlay;
        if let Some((_, (left, top))) = wall.capture {
            shape.rect.x -= left as f32;
            shape.rect.y -= top as f32;
            overlay = (wall.w as f32, wall.h as f32);
            if shape.rect.x < -1.0 || shape.rect.right() > overlay.0 + 1.0 || shape.rect.y < -1.0 || shape.rect.bottom() > overlay.1 + 1.0 {
                // The first frame for a new panel may still be in flight.
                self.lens.visual.SetIsVisible(false)?;
                if let Some(gl) = self.gpu_lens.borrow().as_ref() {
                    gl.visual.SetIsVisible(false)?;
                }
                cache.last_key = None;
                return Ok(());
            }
        }
        // Prefer the hardware D3D11 shader.
        // Falls back cleanly to CPU rasterization if no hardware GPU is available.
        let optics = cache.params.optics();
        let mut rendered_gpu = false;
        if let Some(gpu) = crate::liquid_gpu::LiquidGpu::shared() {
            let mut gl_slot = self.gpu_lens.borrow_mut();
            if gl_slot.is_none() {
                if let Ok(gl) = crate::liquid_gpu::GpuLens::new(&self.gfx.compositor, gpu, shape.rect.w as u32, shape.rect.h as u32) {
                    let _ = gl.visual.StartAnimation(h!("Offset"), &self.expr(h!("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?);
                    let _ = gl.visual.StartAnimation(h!("Size"), &self.expr(h!("Vector2(g.w, g.h)"))?);
                    let _ = self.backdrop.Parent()?.Children()?.InsertAbove(&gl.visual, &self.lens.visual);
                    *gl_slot = Some(gl);
                }
            }
            if let Some(gl) = gl_slot.as_mut() {
                if gl.render(&wall, overlay, shape, &optics, cache.scale, cache.dark).is_ok() {
                    let _ = gl.visual.SetIsVisible(true);
                    let _ = self.lens.visual.SetIsVisible(false);
                    rendered_gpu = true;
                }
            }
        }
        if !rendered_gpu {
            if let Some(gl) = self.gpu_lens.borrow().as_ref() {
                let _ = gl.visual.SetIsVisible(false);
            }
            let (pw, ph, px) = render_liquid_preview(&wall, overlay, shape, &optics, cache.scale, cache.dark);
            self.lens.paint(pw as f32, ph as f32, 1.0, |p| p.raw(pw, ph, &px))?;
            self.lens.stretch()?;
            self.lens.visual.SetIsVisible(true)?;
        }
        cache.last_key = Some(key);
        Ok(())
    }

    /// Drops the GPU swap chain and clears any cached Liquid Glass texture references.
    fn release_lens(&self) {
        let _ = self.lens.visual.SetIsVisible(false);
        if let Some(gl) = self.gpu_lens.borrow_mut().take() {
            let _ = gl.visual.SetIsVisible(false);
            if let Ok(parent) = gl.visual.Parent() {
                let _ = parent.Children().and_then(|kids| kids.Remove(&gl.visual));
            }
        }
    }

    pub fn update_raw_wall(&self, wall: Rc<Bitmap>) -> Result<()> {
        let mut slot = self.liquid_cache.borrow_mut();
        let Some(cache) = slot.as_mut() else { return Ok(()) };
        if cache.last_key.is_some() && cache.wall.ptr_eq(&Rc::downgrade(&wall)) {
            return Ok(());
        }
        cache.wall = Rc::downgrade(&wall);
        cache.last_key = None;
        drop(slot);
        if self.visible() {
            // Bake at the live animated shape (not target!) so opening/closing Start never squishes.
            let now = Instant::now();
            let cur = self.shape(now);
            let _ = self.bake_liquid(cur, true);
        }
        Ok(())
    }

    fn apply_liquid_rim(&self, liq: Liquid) -> Result<()> {
        let b = (liq.border / 100.0).clamp(0.0, 1.0);
        // On the bar the shader draws a single directional hairline.
        if liq.thin_bar || b <= 0.005 {
            return self.rim.SetIsVisible(false);
        }
        let c = &self.gfx.compositor;
        let shape = self.rim.Shapes()?.GetAt(0)?.cast::<CompositionSpriteShape>()?;
        let rim = c.CreateLinearGradientBrush()?;
        rim.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
        rim.SetEndPoint(Vector2 { X: 0.0, Y: 1.0 })?;
        let a = 0.28 * b;
        rim.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(0.0, ui_color(Color::WHITE.alpha(a)))?)?;
        rim.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(1.0, ui_color(Color::WHITE.alpha(a * 0.45)))?)?;
        shape.SetStrokeThickness(1.0)?;
        shape.SetStrokeBrush(&rim)?;
        self.rim.SetIsVisible(true)
    }

    /// Updates only the Liquid Glass parameters without rebuilding brushes, layers, or UI text.
    pub fn update_liquid(&self, mut params: Liquid) -> Result<()> {
        let mut slot = self.liquid_cache.borrow_mut();
        let Some(cache) = slot.as_mut() else { return Ok(()) };
        params.thin_bar = cache.params.thin_bar;
        if cache.params == params {
            return Ok(());
        }
        cache.params = params;
        cache.last_key = None;
        drop(slot);
        let _ = self.apply_liquid_rim(params);
        if self.visible() {
            let cur = self.shape(Instant::now());
            let _ = self.bake_liquid(cur, true);
        }
        Ok(())
    }

    pub fn style(&self, s: &GlassStyle, p: &Palette, island: bool) -> Result<()> {
        let c = &self.gfx.compositor;
        let thin_bar = island && s.liquid.is_some();
        match (&s.backdrop, s.liquid) {
            // Never put an opaque wallpaper or acrylic fallback behind a translucent bar.
            (Backdrop::Live | Backdrop::Wallpaper(_), _) if thin_bar => {
                self.backdrop.SetBrush(&c.CreateColorBrushWithColor(ui_color(Color::BLACK.alpha(0.0)))?)?;
                self.backdrop.SetOpacity(0.0)?;
            }
            (Backdrop::Live, Some(liq)) => {
                // When we have a live desktop capture, keep `backdrop` completely transparent so
                // neither `frost == 0` nor `frost > 0` picks up muddy DWM Acrylic underneath.
                // Our `lens` layer handles both clear refraction and Figma/iOS Gaussian frost.
                if liq.frost <= 0.01 || s.raw_wall.is_some() {
                    self.backdrop.SetBrush(&c.CreateColorBrushWithColor(ui_color(Color::BLACK.alpha(0.0)))?)?;
                    self.backdrop.SetOpacity(0.0)?;
                } else {
                    let host: CompositionBrush = c.CreateHostBackdropBrush()?.cast()?;
                    let src = CompositionEffectSourceParameter::Create(h!("behind"))?;
                    let mut node: IGraphicsEffectSource = Effect::saturation(src.cast::<IGraphicsEffectSource>()?, if p.dark { 1.6 } else { 1.38 }).cast()?;
                    let extra = ((liq.frost - 6.0).max(0.0) * s.scale * 1.4).max(0.0);
                    if extra > 0.25 {
                        node = Effect::blur(node, extra).cast()?;
                    }
                    let fx: IGraphicsEffect = node.cast()?;
                    let b = c.CreateEffectFactory(&fx)?.CreateBrush()?;
                    b.SetSourceParameter(h!("behind"), &host)?;
                    self.backdrop.SetBrush(&b)?;
                    self.backdrop.SetOpacity((liq.frost / 8.0).clamp(0.12, 1.0))?;
                }
            }
            (Backdrop::Live, None) => {
                // In Blur mode, wire the Blur slider directly to the live backdrop:
                // 0 removes blur entirely, 1..=8 ramps Acrylic haze, 8..=24 adds Gaussian blur.
                if s.frost_blur <= 0.01 {
                    self.backdrop.SetBrush(&c.CreateColorBrushWithColor(ui_color(Color::BLACK.alpha(0.0)))?)?;
                    self.backdrop.SetOpacity(0.0)?;
                } else if let Ok(host) = c.CreateHostBackdropBrush() {
                    let host: CompositionBrush = host.cast()?;
                    let src = CompositionEffectSourceParameter::Create(h!("behind"))?;
                    let mut node: IGraphicsEffectSource = Effect::saturation(src.cast::<IGraphicsEffectSource>()?, if p.dark { 1.55 } else { 1.35 }).cast()?;
                    let extra = (s.frost_blur - 16.0 * s.scale).max(0.0) * 1.1;
                    if extra > 0.25 {
                        node = Effect::blur(node, extra).cast()?;
                    }
                    let fx: IGraphicsEffect = node.cast()?;
                    let brush = c.CreateEffectFactory(&fx)?.CreateBrush()?;
                    brush.SetSourceParameter(h!("behind"), &host)?;
                    self.backdrop.SetBrush(&brush)?;
                    self.backdrop.SetOpacity((s.frost_blur / (16.0 * s.scale)).clamp(0.12, 1.0))?;
                } else {
                    self.backdrop.SetBrush(&c.CreateColorBrushWithColor(ui_color(p.solid))?)?;
                    self.backdrop.SetOpacity(1.0)?;
                }
            }
            (Backdrop::Wallpaper(b), _) => {
                self.backdrop.SetBrush(b)?;
                self.backdrop.SetOpacity(1.0)?;
            }
            (Backdrop::Solid, _) => {
                self.backdrop.SetBrush(&c.CreateColorBrushWithColor(ui_color(p.solid))?)?;
                self.backdrop.SetOpacity(1.0)?;
            }
        }
        if let Some(f) = &*self.frost.borrow() {
            let live = matches!(s.backdrop, Backdrop::Live);
            // In Liquid Glass mode, menus over panels follow glass_frost instead of look.blur.
            let menu_blur = match s.liquid {
                Some(liq) => (liq.frost * s.scale).max(0.0),
                None => s.frost_blur,
            };
            let show = live && menu_blur > 0.25;
            if show {
                let src = CompositionEffectSourceParameter::Create(h!("below"))?;
                let brush = c.CreateEffectFactory(&Effect::blur(src.cast::<IGraphicsEffectSource>()?, menu_blur))?.CreateBrush()?;
                brush.SetSourceParameter(h!("below"), &c.CreateBackdropBrush()?)?;
                f.SetBrush(&brush)?;
            }
            f.SetIsVisible(show)?;
        }
        // The wallpaper is drawn as if the sprite were the whole screen.
        let expr = |e: &HSTRING| self.expr(e);
        if let Backdrop::Wallpaper(_) = s.backdrop {
            self.backdrop.StopAnimation(h!("Offset"))?;
            self.backdrop.StopAnimation(h!("Size"))?;
            self.backdrop.SetOffset(Vector3::default())?;
            self.backdrop.SetSize(self.rim.Size()?)?;
        } else {
            self.backdrop.StartAnimation(h!("Offset"), &expr(h!("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?)?;
            self.backdrop.StartAnimation(h!("Size"), &expr(h!("Vector2(g.w, g.h)"))?)?;
        }

        // Update the optical Liquid Glass lens layer.
        if let Some(liq) = s.liquid {
            if matches!(s.backdrop, Backdrop::Solid) {
                self.liquid_cache.replace(None);
                self.release_lens();
            } else {
                let ov = self.rim.Size()?;
                self.liquid_cache.replace(Some(LiquidCache {
                    params: Liquid { thin_bar, ..liq },
                    wall: s.raw_wall.as_ref().map(Rc::downgrade).unwrap_or_default(),
                    overlay: (ov.X, ov.Y),
                    scale: s.scale,
                    dark: s.dark,
                    last_key: None,
                }));
                let cur = self.shape(Instant::now());
                let _ = self.bake_liquid(cur, true);
            }
        } else {
            self.liquid_cache.replace(None);
            self.release_lens();
        }

        if thin_bar {
            let wash = if p.dark { Color { r: 0.065, g: 0.075, b: 0.095, a: p.tint.0.a * 0.22 } } else { Color::WHITE.alpha(p.tint.0.a * 0.20) };
            self.tint.SetBrush(&c.CreateColorBrushWithColor(ui_color(wash))?)?;
        } else {
            let tint = c.CreateLinearGradientBrush()?;
            tint.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
            tint.SetEndPoint(Vector2 { X: 0.0, Y: 1.0 })?;
            if s.liquid.is_some() {
                // Keep Liquid Glass tint neutral (never coloured by the UI accent hue) so
                // chromatic aberration and refracted wallpaper colours stay completely natural.
                let base = if p.dark { Color { r: 0.08, g: 0.09, b: 0.11, a: p.tint.0.a * 0.62 } } else { Color::WHITE.alpha(p.tint.0.a * 0.50) };
                let deep = if p.dark { Color { r: 0.05, g: 0.06, b: 0.08, a: p.tint.1.a * 0.66 } } else { Color::WHITE.alpha(p.tint.1.a * 0.44) };
                tint.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(0.0, ui_color(base))?)?;
                tint.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(1.0, ui_color(deep))?)?;
            } else {
                tint.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(0.0, ui_color(p.tint.0))?)?;
                tint.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(1.0, ui_color(p.tint.1))?)?;
            }
            self.tint.SetBrush(&tint)?;
        }

        let shape = self.rim.Shapes()?.GetAt(0)?.cast::<CompositionSpriteShape>()?;
        if let Some(liq) = s.liquid {
            self.sheen.SetIsVisible(false)?;
            let _ = self.apply_liquid_rim(Liquid { thin_bar, ..liq });
        } else {
            self.rim.SetIsVisible(true)?;
            self.sheen.SetIsVisible(false)?;
            let rim = c.CreateLinearGradientBrush()?;
            rim.SetStartPoint(Vector2 { X: 0.0, Y: 0.0 })?;
            rim.SetEndPoint(Vector2 { X: 0.0, Y: 1.0 })?;
            rim.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(0.0, ui_color(p.rim))?)?;
            rim.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(1.0, ui_color(p.rim.alpha(p.rim.a * 0.3)))?)?;
            shape.SetStrokeThickness(1.0)?;
            shape.SetStrokeBrush(&rim)?;
        }

        let (shadow, r) = if thin_bar { (&s.bar_shadow, s.bar_reach) } else { (&s.shadow, s.shadow_reach) };
        if let Some(brush) = shadow {
            self.shadow.SetBrush(brush)?;
            let drop_y = if s.liquid.is_some() { 0.0 } else { (r * 0.18).round() };
            self.shadow.StartAnimation(h!("Offset"), &expr(&HSTRING::from(format!("Vector3(g.px - g.w * g.ax - {r}, g.py - g.h * g.ay - {r} + {drop_y}, 0)")))?)?;
            self.shadow.StartAnimation(h!("Size"), &expr(&HSTRING::from(format!("Vector2(g.w + {}, g.h + {})", r * 2.0, r * 2.0)))?)?;
            self.shadow.SetIsVisible(true)
        } else {
            self.shadow.SetIsVisible(false)
        }
    }

    pub fn resize_overlay(&self, w: f32, h: f32) -> Result<()> {
        let s = Vector2 { X: w, Y: h };
        self.rim.SetSize(s)?;
        if let Some(cache) = self.liquid_cache.borrow_mut().as_mut() {
            cache.overlay = (w, h);
            cache.last_key = None;
        }
        self.content.Parent()?.cast::<Visual>()?.SetSize(s)
    }

    /// Tie content of size `w`×`h` to the resting point: while the glass grows from its bottom
    /// edge the content stays on that edge and is only uncovered.
    pub fn pin(&self, v: &ContainerVisual, w: f32, h: f32) -> Result<()> {
        v.SetSize(Vector2 { X: w, Y: h })?;
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(&HSTRING::from(format!("Vector3(g.px - {w} * g.ax, g.py - {h} * g.ay, 0)")))?;
        x.SetReferenceParameter(h!("g"), &self.props)?;
        v.StartAnimation(h!("Offset"), &x)
    }

    fn numbers(&self, s: Shape) -> [f32; 5] {
        let (ax, ay) = self.anchor.get();
        [s.rect.x + s.rect.w * ax, s.rect.y + s.rect.h * ay, s.rect.w, s.rect.h, s.radius]
    }

    /// Change the resting point without moving anything.
    pub fn set_anchor(&self, ax: f32, ay: f32) -> Result<()> {
        if self.anchor.get() == (ax, ay) {
            return Ok(());
        }
        let now = Instant::now();
        let shape = self.shape(now);
        self.anchor.set((ax, ay));
        self.props.InsertScalar(h!("ax"), ax)?;
        self.props.InsertScalar(h!("ay"), ay)?;
        self.move_to(shape, None)
    }

    /// Head for a shape. `None` jumps there.
    pub fn move_to(&self, s: Shape, spring: Option<Spring>) -> Result<()> {
        let now = Instant::now();
        let target = self.numbers(s);
        let mut vals = self.values.borrow_mut();
        for (i, a) in vals.iter_mut().enumerate() {
            if a.target() == target[i] && (spring.is_some() || a.settled(now)) {
                continue;
            }
            drive(&self.gfx.compositor, &self.props, NAMES[i], a, target[i], spring, now)?;
        }
        drop(vals);
        // Bake at the current animated shape rather than the final target so spring
        // open/close transitions (like the Win/Start menu) never stretch the glass texture.
        let cur = if spring.is_some() { self.shape(now) } else { s };
        let _ = self.bake_liquid(cur, false);
        Ok(())
    }
    /// Where it is on screen right now.
    pub fn shape(&self, now: Instant) -> Shape {
        let v = self.values.borrow();
        let [px, py, w, h, r] = [0, 1, 2, 3, 4].map(|i| v[i].value(now));
        let (ax, ay) = self.anchor.get();
        Shape { rect: rect(px - w * ax, py - h * ay, w, h), radius: r }
    }
    pub fn target(&self) -> Shape {
        let v = self.values.borrow();
        let [px, py, w, h, r] = [0, 1, 2, 3, 4].map(|i| v[i].target());
        let (ax, ay) = self.anchor.get();
        Shape { rect: rect(px - w * ax, py - h * ay, w, h), radius: r }
    }
    /// How long until nothing of it is more than a pixel from where it belongs.
    pub fn left(&self, now: Instant) -> Duration {
        self.values.borrow().iter().map(|v| v.left(now, 1.0)).max().unwrap_or_default()
    }
    pub fn settled(&self, now: Instant) -> bool {
        self.values.borrow().iter().all(|v| v.settled(now))
    }
    pub fn visible(&self) -> bool {
        self.visible.get()
    }
    pub fn show(&self) -> Result<()> {
        self.visible.set(true);
        self.fade_until.set(None);
        self.root.SetIsVisible(true)?;
        fade(&self.root, None, 1.0, Duration::ZERO, Duration::ZERO)?;
        scale(&self.root, None, 1.0, None, Duration::ZERO)
    }
    pub fn hide(&self) -> Result<()> {
        self.visible.set(false);
        self.fade_until.set(None);
        self.release_lens();
        self.root.SetIsVisible(false)
    }
    /// Give way a little under the finger.
    pub fn press(&self, down: bool, on: Option<Spring>) -> Result<()> {
        if self.pressed.replace(down) == down {
            return Ok(());
        }
        let r = self.target().rect;
        self.root.SetCenterPoint(Vector3 { X: r.cx(), Y: r.cy(), Z: 0.0 })?;
        scale(&self.root, None, if down { 0.955 } else { 1.0 }, on, Duration::ZERO)
    }
    /// Rise towards the pointer by `dy` pixels; 0 to lie down again.
    pub fn lift(&self, dy: f32, on: Option<Spring>) -> Result<()> {
        if self.lifted.replace(dy) == dy {
            return Ok(());
        }
        go(&self.root, h!("Offset.Y"), None, dy, on, Duration::ZERO)
    }
    /// The point that stays while the glass grows, for expressions about it.
    pub(crate) fn rest(&self, v: &Visual) -> Result<()> {
        let x = self.gfx.compositor.CreateExpressionAnimationWithExpression(h!("Vector3(g.px, g.py, 0)"))?;
        x.SetReferenceParameter(h!("g"), &self.props)?;
        v.StartAnimation(h!("CenterPoint"), &x)
    }
    pub fn anchor(&self) -> (f32, f32) {
        self.anchor.get()
    }
    /// Fade and scale in from the point nearest its owner.
    pub fn pop_in(&self, from: (f32, f32), time: Duration) -> Result<()> {
        self.show()?;
        if time.is_zero() {
            return Ok(());
        }
        self.root.SetCenterPoint(Vector3 { X: from.0, Y: from.1, Z: 0.0 })?;
        fade(&self.root, Some(0.0), 1.0, time, Duration::ZERO)?;
        zoom(&self.root, Some(0.93), 1.0, time)
    }
    pub fn pop_out(&self, time: Duration) -> Result<()> {
        if time.is_zero() || !self.visible() {
            return self.hide();
        }
        self.visible.set(false);
        self.fade_until.set(Some(Instant::now() + time));
        fade(&self.root, None, 0.0, time, Duration::ZERO)?;
        zoom(&self.root, None, 0.96, time)
    }
    /// On its way out, but still to be seen.
    pub fn leaving(&self) -> bool {
        self.fade_until.get().is_some()
    }
    /// Finish a `pop_out` and keep Liquid Glass synchronized while a spring transition settles.
    pub fn tick(&self, now: Instant) -> Result<Option<Instant>> {
        if self.visible() && self.liquid_cache.borrow().is_some() && !self.settled(now) {
            let cur = self.shape(now);
            let _ = self.bake_liquid(cur, false);
            return Ok(Some(now + Duration::from_millis(16)));
        }
        match self.fade_until.get() {
            Some(t) if now >= t => self.hide().map(|_| None),
            other => Ok(other),
        }
    }
}

/// Run one number on a spring in the compositor, starting from where it is and how fast it moves.
pub fn drive(c: &Compositor, props: &CompositionPropertySet, name: &HSTRING, a: &mut Animated, target: f32, spring: Option<Spring>, now: Instant) -> Result<()> {
    let from = a.value(now);
    let v = a.go(now, target, spring);
    match spring {
        Some(s) if !a.settled(now) => {
            let x = c.CreateSpringScalarAnimation()?;
            x.SetDampingRatio(s.zeta)?;
            x.SetPeriod(span(s.period()))?;
            x.SetInitialValue(&single(from)?)?;
            x.SetInitialVelocity(v)?;
            x.SetFinalValue(&single(target)?)?;
            props.StartAnimation(name, &x)
        }
        _ => {
            props.InsertScalar(name, target)?;
            put(props, name, target)
        }
    }
}

pub fn fade(v: &impl Interface, from: Option<f32>, to: f32, time: Duration, delay: Duration) -> Result<()> {
    let v: Visual = v.cast()?;
    if time.is_zero() {
        v.SetOpacity(to)?;
        return put(&v, h!("Opacity"), to);
    }
    let c = v.Compositor()?;
    let a = c.CreateScalarKeyFrameAnimation()?;
    if let Some(f) = from {
        a.InsertKeyFrame(0.0, f)?;
    }
    a.InsertKeyFrameWithEasingFunction(1.0, to, &ease(&c)?)?;
    a.SetDuration(span(time))?;
    if !delay.is_zero() {
        a.SetDelayTime(span(delay))?;
        a.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
    }
    v.StartAnimation(h!("Opacity"), &a)
}

/// Both sides of a visual's size, each animated on its own: other movements touch only one of them.
const SIDES: [&HSTRING; 2] = [h!("Scale.X"), h!("Scale.Y")];

pub fn zoom(v: &impl Interface, from: Option<f32>, to: f32, time: Duration) -> Result<()> {
    let v: Visual = v.cast()?;
    let c = v.Compositor()?;
    let a = c.CreateScalarKeyFrameAnimation()?;
    if let Some(f) = from {
        a.InsertKeyFrame(0.0, f)?;
    }
    a.InsertKeyFrameWithEasingFunction(1.0, to, &ease(&c)?)?;
    a.SetDuration(span(time.max(Duration::from_millis(1))))?;
    SIDES.iter().try_for_each(|n| v.StartAnimation(n, &a))
}

/// Set one number of something that may be moving, at once. An animation surely takes the place of
/// the one before. A value set after stopping that one can get lost, because the compositor skips
/// what it believes to be there already and does not know where the animation has got to.
pub fn put(o: &impl Interface, name: &HSTRING, v: f32) -> Result<()> {
    let o: CompositionObject = o.cast()?;
    let a = o.Compositor()?.CreateScalarKeyFrameAnimation()?;
    a.InsertKeyFrame(0.0, v)?;
    a.InsertKeyFrame(1.0, v)?;
    a.SetDuration(span(Duration::from_millis(1)))?;
    o.StartAnimation(name, &a)
}

/// Send one number of something to a value: on a spring that starts from where it is, as fast as it
/// moves, or from `from`; without a spring at once. It sets out `after` a while.
pub fn go(o: &impl Interface, name: &HSTRING, from: Option<f32>, to: f32, on: Option<Spring>, after: Duration) -> Result<()> {
    let o: CompositionObject = o.cast()?;
    let c = o.Compositor()?;
    // A spring without a way to go would not even start, and leave everything as it is.
    let Some(s) = on.filter(|_| from != Some(to)) else {
        return put(&o, name, to);
    };
    let a = c.CreateSpringScalarAnimation()?;
    a.SetDampingRatio(s.zeta)?;
    a.SetPeriod(span(s.period()))?;
    a.SetFinalValue(&single(to)?)?;
    if let Some(f) = from {
        a.SetInitialValue(&single(f)?)?;
    }
    if !after.is_zero() {
        a.SetDelayTime(span(after))?;
        a.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
    }
    o.StartAnimation(name, &a)
}
pub fn scale(v: &impl Interface, from: Option<f32>, to: f32, on: Option<Spring>, after: Duration) -> Result<()> {
    SIDES.iter().try_for_each(|n| go(v, n, from, to, on, after))
}

/// Quick start, long soft landing.
pub fn ease(c: &Compositor) -> Result<CubicBezierEasingFunction> {
    c.CreateCubicBezierEasingFunction(Vector2 { X: 0.16, Y: 1.0 }, Vector2 { X: 0.3, Y: 1.0 })
}
