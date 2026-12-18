//! Grease Pencil image-space shader FX (kernel K-GP16).
//!
//! Pure-GPU port of Blender GPv3 `shader_fx_*.glsl` operating as ping-pong
//! full-screen passes on a layer's resolved GP accumulation target (`gp_tex` /
//! `gp_smaa_out_tex`) prior to per-layer compositing.

use bytemuck::{Pod, Zeroable};

/// Per-layer image-space GP shader effect (kernel K-GP16).
#[derive(Debug, Clone, PartialEq)]
pub enum GpuGpShaderFx {
    Blur {
        radius_px: f32,
        samples: u32,
        rotation_deg: f32,
    },
    /// `mode`: 0=Grayscale, 1=Sepia, 2=Duotone, 3=Transparent, 4=Custom.
    Colorize {
        mode: u32,
        tint: [f32; 4],
        factor: f32,
    },
    Flip {
        horizontal: bool,
        vertical: bool,
    },
    Glow {
        color: [f32; 4],
        threshold: f32,
        radius_px: f32,
        blend_alpha: f32,
    },
    Pixelize {
        size_px: [f32; 2],
    },
    Rim {
        rim_color: [f32; 4],
        mask_color: [f32; 4],
        offset_px: [f32; 2],
        blur_px: f32,
    },
    Shadow {
        color: [f32; 4],
        offset_px: [f32; 2],
        blur_px: f32,
        scale: [f32; 2],
        rotation_deg: f32,
    },
    Swirl {
        angle_deg: f32,
        radius_px: f32,
        center_uv: [f32; 2],
    },
    Wave {
        amplitude_px: f32,
        period_px: f32,
        phase: f32,
        orientation: u32,
    },
}

/// GPU uniform block (80 bytes, WGSL-host-shareable) driving one pass of
/// `GP_FX_WGSL`.
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub struct GpFxUniform {
    pub params0: [f32; 4],
    pub params1: [f32; 4],
    pub color0: [f32; 4],
    pub color1: [f32; 4],
    pub screen_size: [f32; 4],
}

impl GpuGpShaderFx {
    /// Converts this effect into one or more ping-pong uniform passes at the
    /// GP accumulation texture resolution (`gp_w` x `gp_h`, scaled by `gp_scale`
    /// from output pixels).
    pub fn to_uniform_passes(&self, gp_w: u32, gp_h: u32, gp_scale: u32) -> Vec<GpFxUniform> {
        let w = gp_w.max(1) as f32;
        let h = gp_h.max(1) as f32;
        let px_scale = gp_scale.max(1) as f32;
        let screen_size = [w, h, 1.0 / w, 1.0 / h];
        match *self {
            GpuGpShaderFx::Blur {
                radius_px,
                samples,
                rotation_deg,
            } => {
                let r = radius_px.max(0.0) * px_scale;
                let s = samples.clamp(1, 16) as f32;
                let rad = rotation_deg.to_radians();
                if r <= 1e-4 {
                    return vec![GpFxUniform {
                        params0: [0.0, 0.0, s, rad],
                        params1: [1.0, 0.0, 1.0, 0.0],
                        color0: [0.0; 4],
                        color1: [0.0; 4],
                        screen_size,
                    }];
                }
                let (sr, cr) = rad.sin_cos();
                vec![
                    GpFxUniform {
                        params0: [0.0, r, s, rad],
                        params1: [cr, sr, 1.0, 0.0],
                        color0: [0.0; 4],
                        color1: [0.0; 4],
                        screen_size,
                    },
                    GpFxUniform {
                        params0: [0.0, r, s, rad],
                        params1: [-sr, cr, 1.0, 0.0],
                        color0: [0.0; 4],
                        color1: [0.0; 4],
                        screen_size,
                    },
                ]
            }
            GpuGpShaderFx::Colorize { mode, tint, factor } => vec![GpFxUniform {
                params0: [1.0, mode as f32, factor.clamp(0.0, 1.0), 0.0],
                params1: [0.0; 4],
                color0: tint,
                color1: [1.0; 4],
                screen_size,
            }],
            GpuGpShaderFx::Flip {
                horizontal,
                vertical,
            } => vec![GpFxUniform {
                params0: [
                    2.0,
                    if horizontal { 1.0 } else { 0.0 },
                    if vertical { 1.0 } else { 0.0 },
                    0.0,
                ],
                params1: [0.0; 4],
                color0: [0.0; 4],
                color1: [0.0; 4],
                screen_size,
            }],
            GpuGpShaderFx::Glow {
                color,
                threshold,
                radius_px,
                blend_alpha,
            } => vec![GpFxUniform {
                params0: [
                    3.0,
                    threshold,
                    radius_px.max(0.0) * px_scale,
                    blend_alpha.clamp(0.0, 1.0),
                ],
                params1: [0.0; 4],
                color0: color,
                color1: [0.0; 4],
                screen_size,
            }],
            GpuGpShaderFx::Pixelize { size_px } => vec![GpFxUniform {
                params0: [
                    4.0,
                    (size_px[0] * px_scale).max(1.0),
                    (size_px[1] * px_scale).max(1.0),
                    0.0,
                ],
                params1: [0.0; 4],
                color0: [0.0; 4],
                color1: [0.0; 4],
                screen_size,
            }],
            GpuGpShaderFx::Rim {
                rim_color,
                mask_color,
                offset_px,
                blur_px,
            } => vec![GpFxUniform {
                params0: [
                    5.0,
                    offset_px[0] * px_scale,
                    offset_px[1] * px_scale,
                    blur_px.max(0.0) * px_scale,
                ],
                params1: [0.0; 4],
                color0: rim_color,
                color1: mask_color,
                screen_size,
            }],
            GpuGpShaderFx::Shadow {
                color,
                offset_px,
                blur_px,
                scale,
                rotation_deg,
            } => vec![GpFxUniform {
                params0: [
                    6.0,
                    offset_px[0] * px_scale,
                    offset_px[1] * px_scale,
                    blur_px.max(0.0) * px_scale,
                ],
                params1: [scale[0], scale[1], rotation_deg.to_radians(), 0.0],
                color0: color,
                color1: [0.0; 4],
                screen_size,
            }],
            GpuGpShaderFx::Swirl {
                angle_deg,
                radius_px,
                center_uv,
            } => vec![GpFxUniform {
                params0: [
                    7.0,
                    angle_deg.to_radians(),
                    radius_px.max(0.0) * px_scale,
                    0.0,
                ],
                params1: [center_uv[0], center_uv[1], 0.0, 0.0],
                color0: [0.0; 4],
                color1: [0.0; 4],
                screen_size,
            }],
            GpuGpShaderFx::Wave {
                amplitude_px,
                period_px,
                phase,
                orientation,
            } => vec![GpFxUniform {
                params0: [
                    8.0,
                    amplitude_px * px_scale,
                    (period_px * px_scale).max(1.0),
                    phase,
                ],
                params1: [orientation as f32, 0.0, 0.0, 0.0],
                color0: [0.0; 4],
                color1: [0.0; 4],
                screen_size,
            }],
        }
    }
}

/// Full-screen ping-pong WGSL shader implementing all 9 Blender GPv3 shader FX
/// modes (`0..=8`: Blur, Colorize, Flip, Glow, Pixelize, Rim, Shadow, Swirl,
/// Wave) on premultiplied RGBA targets.
pub const GP_FX_WGSL: &str = r#"
struct FxUniform {
    params0: vec4<f32>,
    params1: vec4<f32>,
    color0: vec4<f32>,
    color1: vec4<f32>,
    screen_size: vec4<f32>,
};

@group(0) @binding(0) var src_tx: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> u: FxUniform;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var pts = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0)
    );
    let p = pts[vid % 3u];
    var out: VsOut;
    out.pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

fn sample_zero(uv: vec2<f32>) -> vec4<f32> {
    let c = textureSampleLevel(src_tx, samp, uv, 0.0);
    let in_bounds = all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0));
    return select(vec4<f32>(0.0), c, in_bounds);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let fx_type = u32(u.params0.x + 0.5);

    // 0: Blur (separable Gaussian along params1.xy when params1.z > 0.5, else 2D)
    if (fx_type == 0u) {
        let radius = max(u.params0.y, 0.0);
        if (radius <= 1e-4) {
            return sample_zero(in.uv);
        }
        let n = i32(clamp(u.params0.z, 1.0, 16.0));
        var acc = vec4<f32>(0.0);
        var wsum = 0.0;
        if (u.params1.z > 0.5) {
            let dir = u.params1.xy;
            for (var i = -n; i <= n; i++) {
                let t = f32(i) / f32(n);
                let w = exp(-2.0 * t * t);
                let off = dir * (t * radius) * u.screen_size.zw;
                acc += sample_zero(in.uv + off) * w;
                wsum += w;
            }
        } else {
            let rot = u.params0.w;
            let cr = cos(rot);
            let sr = sin(rot);
            for (var iy = -n; iy <= n; iy++) {
                for (var ix = -n; ix <= n; ix++) {
                    let t = vec2<f32>(f32(ix), f32(iy)) / f32(n);
                    let w = exp(-2.0 * dot(t, t));
                    let rt = vec2<f32>(t.x * cr - t.y * sr, t.x * sr + t.y * cr);
                    acc += sample_zero(in.uv + rt * radius * u.screen_size.zw) * w;
                    wsum += w;
                }
            }
        }
        return acc / max(wsum, 1e-4);
    }

    // 1: Colorize (0=Grayscale, 1=Sepia, 2=Duotone, 3=Transparent, 4=Custom)
    if (fx_type == 1u) {
        let c = sample_zero(in.uv);
        if (c.a <= 1e-4) {
            return vec4<f32>(0.0);
        }
        let rgb = c.rgb / c.a;
        let mode = u32(u.params0.y + 0.5);
        let factor = clamp(u.params0.z, 0.0, 1.0);
        let luma = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
        var out_rgb = rgb;
        var out_a = c.a;
        if (mode == 0u) {
            out_rgb = mix(rgb, vec3<f32>(luma), factor);
        } else if (mode == 1u) {
            let sepia = clamp(
                vec3<f32>(
                    dot(rgb, vec3<f32>(0.393, 0.769, 0.189)),
                    dot(rgb, vec3<f32>(0.349, 0.686, 0.168)),
                    dot(rgb, vec3<f32>(0.272, 0.534, 0.131))
                ),
                vec3<f32>(0.0),
                vec3<f32>(1.0)
            );
            out_rgb = mix(rgb, sepia, factor);
        } else if (mode == 2u) {
            let dt = mix(u.color0.rgb, vec3<f32>(1.0), step(0.5, luma));
            out_rgb = mix(rgb, dt, factor);
        } else if (mode == 3u) {
            out_a = c.a * factor;
        } else {
            out_rgb = mix(rgb, u.color0.rgb, factor);
        }
        return vec4<f32>(out_rgb * out_a, out_a);
    }

    // 2: Flip (horizontal / vertical around [0.5, 0.5])
    if (fx_type == 2u) {
        var fuv = in.uv;
        if (u.params0.y > 0.5) {
            fuv.x = 1.0 - fuv.x;
        }
        if (u.params0.z > 0.5) {
            fuv.y = 1.0 - fuv.y;
        }
        return sample_zero(fuv);
    }

    // 3: Glow (bright pixels above threshold, blurred and blended over src)
    if (fx_type == 3u) {
        let src = sample_zero(in.uv);
        let threshold = u.params0.y;
        let radius = max(u.params0.z, 0.0);
        let blend_alpha = clamp(u.params0.w, 0.0, 1.0);
        var glow_acc = 0.0;
        var wsum = 0.0;
        if (radius <= 1e-4) {
            let s_rgb = select(vec3<f32>(0.0), src.rgb / max(src.a, 1e-4), src.a > 1e-4);
            let lum = dot(s_rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
            glow_acc = select(0.0, src.a, lum >= threshold);
            wsum = 1.0;
        } else {
            for (var iy = -10; iy <= 10; iy++) {
                for (var ix = -10; ix <= 10; ix++) {
                    let t = vec2<f32>(f32(ix), f32(iy)) / 10.0;
                    let w = exp(-2.0 * dot(t, t));
                    let s = sample_zero(in.uv + t * radius * u.screen_size.zw);
                    let s_rgb = select(vec3<f32>(0.0), s.rgb / max(s.a, 1e-4), s.a > 1e-4);
                    let lum = dot(s_rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
                    let m = select(0.0, s.a, lum >= threshold);
                    glow_acc += m * w;
                    wsum += w;
                }
            }
        }
        let ga = clamp((glow_acc / max(wsum, 1e-4)) * u.color0.a * blend_alpha, 0.0, 1.0);
        let gp = u.color0.rgb * ga;
        let out_rgb = clamp(src.rgb + gp, vec3<f32>(0.0), vec3<f32>(1.0));
        let out_a = clamp(src.a + ga * (1.0 - src.a), 0.0, 1.0);
        return vec4<f32>(out_rgb, out_a);
    }

    // 4: Pixelize (centered around viewport center matching Blender fx_pixel, 3x3 cell box filter)
    if (fx_type == 4u) {
        let block = max(u.params0.yz, vec2<f32>(1.0));
        let res = u.screen_size.xy;
        let cell = floor((in.uv - vec2<f32>(0.5)) * res / block);
        var acc = vec4<f32>(0.0);
        for (var oy = 0; oy < 3; oy++) {
            for (var ox = 0; ox < 3; ox++) {
                let sub = (vec2<f32>(f32(ox), f32(oy)) + vec2<f32>(0.5)) / 3.0;
                let suv = (cell + sub) * block / res + vec2<f32>(0.5);
                acc += sample_zero(clamp(suv, vec2<f32>(0.0), vec2<f32>(1.0)));
            }
        }
        return acc * (1.0 / 9.0);
    }

    // 5: Rim (sample_uv = uv + vec2(+offset.x, -offset.y); Overlay blend default)
    if (fx_type == 5u) {
        let src = sample_zero(in.uv);
        if (src.a <= 1e-4) {
            return vec4<f32>(0.0);
        }
        let off_uv = vec2<f32>(u.params0.y, -u.params0.z) * u.screen_size.zw;
        let blur_r = max(u.params0.w, 0.0);
        var occ = 0.0;
        var wsum = 0.0;
        if (blur_r <= 0.1) {
            occ = sample_zero(in.uv + off_uv).a;
            wsum = 1.0;
        } else {
            for (var iy = -2; iy <= 2; iy++) {
                for (var ix = -2; ix <= 2; ix++) {
                    let t = vec2<f32>(f32(ix), f32(iy)) / 2.0;
                    let w = exp(-2.0 * dot(t, t));
                    occ += sample_zero(in.uv + off_uv + t * blur_r * u.screen_size.zw).a * w;
                    wsum += w;
                }
            }
        }
        let occ_a = clamp(occ / max(wsum, 1e-4), 0.0, 1.0);
        let src_straight = clamp(src.rgb / src.a, vec3<f32>(0.0), vec3<f32>(1.0));
        var mask_f = 1.0;
        if (u.color1.a > 0.01 && length(src_straight - u.color1.rgb) < 0.05) {
            mask_f = 0.0;
        }
        let rim_f = clamp(1.0 - occ_a, 0.0, 1.0) * u.color0.a * mask_f;
        let ov = select(
            1.0 - 2.0 * (vec3<f32>(1.0) - src_straight) * (vec3<f32>(1.0) - u.color0.rgb),
            2.0 * src_straight * u.color0.rgb,
            src_straight < vec3<f32>(0.5),
        );
        let rim_col = select(u.color0.rgb, ov, u.params1.x < 0.5);
        let out_straight = mix(src_straight, rim_col, rim_f);
        return vec4<f32>(out_straight * src.a, src.a);
    }

    // 6: Shadow (composited behind src)
    if (fx_type == 6u) {
        let src = sample_zero(in.uv);
        let uv_off = in.uv - u.params0.yz * u.screen_size.zw;
        let p0 = (uv_off - vec2<f32>(0.5)) * u.screen_size.xy;
        let rot = u.params1.z;
        let cr = cos(-rot);
        let sr = sin(-rot);
        let p_rot = vec2<f32>(p0.x * cr - p0.y * sr, p0.x * sr + p0.y * cr);
        let sx = select(1.0, u.params1.x, abs(u.params1.x) > 1e-4);
        let sy = select(1.0, u.params1.y, abs(u.params1.y) > 1e-4);
        let p_sc = vec2<f32>(p_rot.x / sx, p_rot.y / sy);
        let suv = p_sc * u.screen_size.zw + vec2<f32>(0.5);
        let blur_r = max(u.params0.w, 0.0);
        var sh_a = 0.0;
        var wsum = 0.0;
        if (blur_r <= 0.5) {
            sh_a = sample_zero(suv).a;
            wsum = 1.0;
        } else {
            for (var iy = -3; iy <= 3; iy++) {
                for (var ix = -3; ix <= 3; ix++) {
                    let t = vec2<f32>(f32(ix), f32(iy)) / 3.0;
                    let w = exp(-2.0 * dot(t, t));
                    sh_a += sample_zero(suv + t * blur_r * u.screen_size.zw).a * w;
                    wsum += w;
                }
            }
        }
        let sa = clamp((sh_a / max(wsum, 1e-4)) * u.color0.a, 0.0, 1.0);
        let sp = u.color0.rgb * sa;
        let out_rgb = src.rgb + sp * (1.0 - src.a);
        let out_a = src.a + sa * (1.0 - src.a);
        return vec4<f32>(out_rgb, out_a);
    }

    // 7: Swirl
    if (fx_type == 7u) {
        let angle = u.params0.y;
        let radius = max(u.params0.z, 0.0);
        let center = u.params1.xy;
        let dpx = (in.uv - center) * u.screen_size.xy;
        let dist = length(dpx);
        var suv = in.uv;
        if (radius > 1e-4 && dist < radius) {
            let pct = (radius - dist) / radius;
            let th = pct * pct * angle;
            let c = cos(th);
            let s = sin(th);
            let rot = vec2<f32>(dpx.x * c - dpx.y * s, dpx.x * s + dpx.y * c);
            suv = center + rot * u.screen_size.zw;
        }
        return sample_zero(suv);
    }

    // 8: Wave (Blender shader_fx_fx_wave: centered GL coordinates, bottom-up Y)
    if (fx_type == 8u) {
        let amp = u.params0.y;
        let period = max(u.params0.z, 1.0);
        let phase = u.params0.w;
        let orient = u32(u.params1.x + 0.5);
        let pos_px = vec2<f32>(in.uv.x - 0.5, 0.5 - in.uv.y) * u.screen_size.xy;
        let two_pi = 6.28318530718;
        var wuv = in.uv;
        if (orient == 0u) {
            let disp = sin(pos_px.x * two_pi / period + phase) * amp;
            wuv = in.uv + vec2<f32>(0.0, -disp * u.screen_size.w);
        } else {
            let disp = sin(pos_px.y * two_pi / period + phase) * amp;
            wuv = in.uv + vec2<f32>(disp * u.screen_size.z, 0.0);
        }
        return sample_zero(wuv);
    }

    return sample_zero(in.uv);
}
"#;

impl crate::pipeline::gbuffer_pass::GbufferPipeline {
    /// K-GP16: sets the per-layer image-space shader FX stack (empty clears).
    pub(crate) fn set_gp_layer_shader_fx(
        &mut self,
        key: u64,
        fx: impl AsRef<[GpuGpShaderFx]>,
    ) {
        let fx = fx.as_ref();
        if fx.is_empty() {
            self.gp_layer_fx.remove(&key);
        } else {
            self.gp_layer_fx.insert(key, fx.to_vec());
        }
    }

    /// K-GP16: clears the per-layer image-space shader FX stack.
    pub(crate) fn remove_gp_layer_shader_fx(&mut self, key: u64) {
        self.gp_layer_fx.remove(&key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gp_fx_wgsl_validates_with_naga() {
        let mut validator = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        );
        let module = naga::front::wgsl::parse_str(GP_FX_WGSL)
            .expect("GP_FX_WGSL must parse cleanly");
        validator
            .validate(&module)
            .expect("GP_FX_WGSL must pass Naga validation");
        assert_eq!(std::mem::size_of::<GpFxUniform>(), 80);
    }
}
