//! Universal Facial Surface & Multi-Layer Eye Synthesizer (`facial_surface.rs`).
//!
//! Pure-CPU, deterministic, style-parameterized (`StylizedCel`, `SemiRealistic`, `Painted`)
//! facial albedo generator supporting any character proportion or aesthetic without hardcoding
//! a single genre.

use crate::image_buf::{lerp, lerp_rgb, sd_segment_2d, smoothstep, TextureRgba};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FacialSurfaceStyle {
    #[default]
    StylizedCel,
    SemiRealistic,
    Painted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FacialExpression {
    #[default]
    GentleSmile,
    Neutral,
    HappyOpen,
    Determined,
    Surprised,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FacialSurfaceParams {
    pub style: FacialSurfaceStyle,
    pub skin_rgb: [f32; 3],
    pub iris_rgb: [f32; 3],
    pub brow_rgb: [f32; 3],
    pub blush_strength: f32,
    pub expression: FacialExpression,
    /// When true, paints an opaque skin background; when false, emits a transparent overlay decal.
    pub opaque_skin_bg: bool,
}

impl Default for FacialSurfaceParams {
    fn default() -> Self {
        Self {
            style: FacialSurfaceStyle::StylizedCel,
            skin_rgb: [0.98, 0.87, 0.80],
            iris_rgb: [0.18, 0.48, 0.86],
            brow_rgb: [0.24, 0.17, 0.16],
            blush_strength: 0.42,
            expression: FacialExpression::GentleSmile,
            opaque_skin_bg: true,
        }
    }
}

#[inline]
fn quad_bezier_2d(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], t: f32) -> [f32; 2] {
    let u = 1.0 - t;
    [
        u * u * p0[0] + 2.0 * u * t * p1[0] + t * t * p2[0],
        u * u * p0[1] + 2.0 * u * t * p1[1] + t * t * p2[1],
    ]
}

fn dist_to_quad_bezier(x: f32, y: f32, p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], steps: usize) -> (f32, f32) {
    let mut best_d = f32::INFINITY;
    let mut best_t = 0.0f32;
    let mut prev = p0;
    for i in 1..=steps {
        let t1 = i as f32 / steps as f32;
        let t0 = (i - 1) as f32 / steps as f32;
        let cur = quad_bezier_2d(p0, p1, p2, t1);
        let d = sd_segment_2d(x, y, prev[0], prev[1], cur[0], cur[1]);
        if d < best_d {
            best_d = d;
            best_t = 0.5 * (t0 + t1);
        }
        prev = cur;
    }
    (best_d, best_t)
}

/// Synthesizes a high-detail `size x size` facial surface texture (`TextureRgba`).
/// UV convention: `u in [0, 1]` left-to-right, `v in [0, 1]` top-to-bottom.
/// Calibrated to standard lower-mid facial proportion (`eye_y = 0.562`, `nose_y = 0.675`, `mouth_y = 0.785`).
pub fn synthesize_facial_surface_rgba(params: &FacialSurfaceParams, size: u32) -> TextureRgba {
    let size = size.clamp(128, 1024);
    let mut tex = if params.opaque_skin_bg {
        TextureRgba::filled(size, size, [250, 222, 204, 255])
    } else {
        TextureRgba::filled(size, size, [0, 0, 0, 0])
    };
    let inv = 1.0 / (size - 1).max(1) as f32;
    let px = inv * 1.35;

    let [sr, sg, sb] = params.skin_rgb;
    let [ir, ig, ib] = params.iris_rgb;
    let iris_dark = [ir * 0.32, ig * 0.34, (ib * 0.52).min(1.0)];
    let iris_mid = [ir * 0.92, ig * 0.96, ib];
    let iris_glow = [
        lerp(ir, 0.80, 0.54).min(1.0),
        lerp(ig, 0.95, 0.60).min(1.0),
        lerp(ib, 1.00, 0.56).min(1.0),
    ];
    let lash_col = [
        (params.brow_rgb[0] * 0.46).min(0.17),
        (params.brow_rgb[1] * 0.40).min(0.13),
        (params.brow_rgb[2] * 0.50).min(0.19),
    ];
    let crease_col = [sr * 0.62, sg * 0.50, sb * 0.48];
    let blush_col = [0.97, 0.52, 0.52];
    let lip_col = [0.64, 0.24, 0.28];
    let mouth_inner = [0.60, 0.22, 0.27];

    // Style-adaptive eye scale (stylized cel has larger expressive eyes; semi-realistic is more natural)
    let eye_scale = match params.style {
        FacialSurfaceStyle::StylizedCel => 1.18,
        FacialSurfaceStyle::Painted => 1.02,
        FacialSurfaceStyle::SemiRealistic => 0.78,
    };
    let eye_cy = 0.585f32;
    let blush_cy = 0.688f32;
    let nose_cy = 0.700f32;
    let mouth_cy = 0.805f32;

    for y in 0..size {
        let v = y as f32 * inv;
        for x in 0..size {
            let u = x as f32 * inv;

            // 1. Soft matte skin base gradient
            if params.opaque_skin_bg {
                let rad = ((u - 0.5).powi(2) + (v - 0.55).powi(2)).sqrt().min(1.0);
                let top_warm = 1.015 - 0.030 * v + 0.014 * (1.0 - rad);
                let chin_tint = smoothstep(0.82, 0.98, v);
                let r = (sr * top_warm * (1.0 - 0.02 * chin_tint)).clamp(0.0, 1.0);
                let g = (sg * (1.005 - 0.036 * v) * (1.0 - 0.04 * chin_tint)).clamp(0.0, 1.0);
                let b = (sb * (0.995 - 0.028 * v) * (1.0 - 0.03 * chin_tint)).clamp(0.0, 1.0);
                tex.set(x, y, [r, g, b, 1.0]);
            }

            // 2. Soft diffused cheek blush + delicate accent strokes
            if params.blush_strength > 0.01 {
                for sign in [-1.0f32, 1.0f32] {
                    let cx = 0.5 + sign * 0.205;
                    let dx = (u - cx) / 0.095;
                    let dy = (v - blush_cy) / 0.046;
                    let r2 = dx * dx + dy * dy;
                    if r2 < 1.5 {
                        let glow = (-r2 * 1.9).exp() * params.blush_strength * 0.56;
                        tex.blend_over(x, y, blush_col, glow);
                    }
                    if params.style == FacialSurfaceStyle::StylizedCel {
                        for k in [-1.0f32, 1.0f32] {
                            let sx = cx + k * 0.018;
                            let d_h = sd_segment_2d(u, v, sx - 0.006, blush_cy + 0.008, sx + 0.006, blush_cy - 0.008);
                            let a_h = (1.0 - smoothstep(0.0016, 0.0016 + px, d_h))
                                * params.blush_strength
                                * 0.28;
                            if a_h > 0.005 {
                                tex.blend_over(x, y, [0.96, 0.50, 0.50], a_h);
                            }
                        }
                    }
                }
            }

            // 3. Symmetrical Multi-Layer Eyes (left & right)
            for sign in [-1.0f32, 1.0f32] {
                let eye_cx = 0.5 + sign * 0.174;
                let ex = ((u - eye_cx) * sign) / eye_scale;
                let ey = (v - eye_cy) / eye_scale;

                if ex.abs() < 0.155 && ey.abs() < 0.175 {
                    let eye_open = match params.expression {
                        FacialExpression::Surprised => 1.14,
                        FacialExpression::Determined => 0.85,
                        _ => 1.0,
                    };
                    let u_p0 = [-0.096, 0.008];
                    let u_p1 = [0.004, -0.096 * eye_open];
                    let u_p2 = [0.102, 0.002];

                    let l_p0 = [-0.080, 0.048];
                    let l_p1 = [0.002, 0.088 * eye_open];
                    let l_p2 = [0.086, 0.036];

                    let tx = ((ex + 0.096) / 0.198).clamp(0.0, 1.0);
                    let y_top = quad_bezier_2d(u_p0, u_p1, u_p2, tx)[1];
                    let y_bot = quad_bezier_2d(l_p0, l_p1, l_p2, tx)[1];
                    let inside_x = (1.0 - smoothstep(0.086, 0.096, ex.abs()))
                        * smoothstep(-0.096, -0.082, ex);
                    let inside_y = smoothstep(y_top - px, y_top + px * 1.4, ey)
                        * (1.0 - smoothstep(y_bot - px * 1.4, y_bot + px, ey));
                    let sclera_mask = (inside_x * inside_y).clamp(0.0, 1.0);

                    if sclera_mask > 0.005 {
                        let lid_t = ((ey - y_top) / (y_bot - y_top).max(0.02)).clamp(0.0, 1.0);
                        let upper_shadow = 1.0 - smoothstep(0.06, 0.34, lid_t);
                        let sclera_col = lerp_rgb([0.99, 0.985, 0.99], [0.76, 0.78, 0.88], upper_shadow * 0.68);
                        tex.blend_over(x, y, sclera_col, sclera_mask);

                        // Multi-layer vertical oval iris
                        let ix = (ex - 0.001) / 0.056;
                        let iy = (ey - 0.004) / 0.068;
                        let ir_dist = (ix * ix + iy * iy).sqrt();
                        let iris_mask = (1.0 - smoothstep(0.95, 1.03, ir_dist)) * sclera_mask;
                        if iris_mask > 0.005 {
                            let iv = ((iy + 1.0) * 0.5).clamp(0.0, 1.0);
                            let mut icol = if iv < 0.48 {
                                lerp_rgb(iris_dark, iris_mid, smoothstep(0.08, 0.50, iv))
                            } else {
                                lerp_rgb(iris_mid, iris_glow, smoothstep(0.45, 0.88, iv))
                            };
                            let ang = iy.atan2(ix);
                            let fiber = (ang * 18.0).sin() * 0.5 + 0.5;
                            icol = lerp_rgb(icol, iris_glow, fiber * 0.09 * smoothstep(0.35, 0.85, iv));

                            let cres_d = ((ix / 0.72).powi(2) + ((iy - 0.42) / 0.36).powi(2)).sqrt();
                            let cres = (1.0 - smoothstep(0.45, 0.95, cres_d)) * smoothstep(0.50, 0.78, iv);
                            icol = lerp_rgb(icol, [0.96, 0.99, 1.0], cres * 0.52);

                            let limbal = smoothstep(0.78, 0.94, ir_dist);
                            icol = lerp_rgb(icol, iris_dark, limbal * 0.80);
                            icol = lerp_rgb(icol, iris_dark, upper_shadow * 0.56);

                            let pd = ((ix / 0.36).powi(2) + ((iy + 0.02) / 0.42).powi(2)).sqrt();
                            let pupil_m = 1.0 - smoothstep(0.82, 1.04, pd);
                            icol = lerp_rgb(icol, [0.08, 0.10, 0.19], pupil_m * 0.90);

                            tex.blend_over(x, y, icol, iris_mask);
                        }

                        // Dual specular catchlights
                        let hl1_x = (u - (eye_cx - 0.022 * eye_scale)) / (0.019 * eye_scale);
                        let hl1_y = (v - (eye_cy - 0.020 * eye_scale)) / (0.017 * eye_scale);
                        let hl1 = (1.0 - smoothstep(0.75, 1.05, (hl1_x * hl1_x + hl1_y * hl1_y).sqrt()))
                            * sclera_mask;
                        if hl1 > 0.01 {
                            tex.blend_over(x, y, [1.0, 1.0, 1.0], hl1 * 0.97);
                        }

                        let hl2_x = (u - (eye_cx + 0.020 * eye_scale)) / (0.0095 * eye_scale);
                        let hl2_y = (v - (eye_cy + 0.025 * eye_scale)) / (0.0085 * eye_scale);
                        let hl2 = (1.0 - smoothstep(0.70, 1.05, (hl2_x * hl2_x + hl2_y * hl2_y).sqrt()))
                            * sclera_mask;
                        if hl2 > 0.01 {
                            tex.blend_over(x, y, [1.0, 0.99, 0.98], hl2 * 0.90);
                        }
                    }

                    // Bold tapered upper eyelash arc + wing
                    let (d_upper, t_upper) = dist_to_quad_bezier(ex, ey, u_p0, u_p1, u_p2, 14);
                    let lash_w = lerp(0.0062, 0.0175, (t_upper * std::f32::consts::PI).sin())
                        + smoothstep(0.74, 1.0, t_upper) * 0.0044;
                    let upper_lash_a = 1.0 - smoothstep(lash_w, lash_w + px * 1.1, d_upper);
                    if upper_lash_a > 0.005 {
                        tex.blend_over(x, y, lash_col, upper_lash_a);
                    }
                    let d_wing = sd_segment_2d(ex, ey, 0.094, 0.002, 0.120, -0.014);
                    let wing_a = 1.0 - smoothstep(0.0048, 0.0048 + px, d_wing);
                    if wing_a > 0.005 {
                        tex.blend_over(x, y, lash_col, wing_a * 0.94);
                    }

                    // Delicate lower lash accent
                    let (d_lower, t_lower) = dist_to_quad_bezier(ex, ey, l_p0, l_p1, l_p2, 10);
                    let lower_w = 0.0025 * (t_lower * std::f32::consts::PI).sin();
                    let lower_a = (1.0 - smoothstep(lower_w, lower_w + px, d_lower)) * 0.58;
                    if lower_a > 0.005 {
                        tex.blend_over(x, y, lash_col, lower_a);
                    }

                    // Fine double-eyelid crease
                    let (d_crease, t_cr) = dist_to_quad_bezier(
                        ex,
                        ey,
                        [-0.072, -0.028],
                        [0.004, -0.106 * eye_open],
                        [0.082, -0.032],
                        10,
                    );
                    let crease_a = (1.0 - smoothstep(0.0016, 0.0016 + px, d_crease))
                        * (t_cr * std::f32::consts::PI).sin()
                        * 0.54;
                    if crease_a > 0.005 {
                        tex.blend_over(x, y, crease_col, crease_a);
                    }

                    // Tapered eyebrow
                    let brow_tilt = match params.expression {
                        FacialExpression::Determined => 0.020,
                        FacialExpression::Surprised => -0.024,
                        _ => 0.0,
                    };
                    let (d_brow, t_br) = dist_to_quad_bezier(
                        ex,
                        ey,
                        [-0.078, -0.116 + brow_tilt],
                        [0.002, -0.144 - brow_tilt * 0.3],
                        [0.094, -0.112 - brow_tilt * 0.4],
                        10,
                    );
                    let brow_w = 0.0062 * (0.28 + 0.72 * (t_br * std::f32::consts::PI).sin());
                    let brow_a = (1.0 - smoothstep(brow_w, brow_w + px, d_brow)) * 0.94;
                    if brow_a > 0.005 {
                        tex.blend_over(x, y, params.brow_rgb, brow_a);
                    }
                }
            }

            // 4. Delicate nose shadow wedge + tip highlight
            if (u - 0.5).abs() < 0.045 && (v - nose_cy).abs() < 0.045 {
                let d_nose = sd_segment_2d(u, v, 0.493, nose_cy - 0.016, 0.504, nose_cy + 0.010);
                let nose_a = (1.0 - smoothstep(0.0036, 0.0036 + px * 1.2, d_nose)) * 0.62;
                if nose_a > 0.005 {
                    tex.blend_over(x, y, [sr * 0.56, sg * 0.42, sb * 0.39], nose_a);
                }
                let d_nh = (u - 0.508).hypot(v - (nose_cy - 0.002));
                let nh_a = (1.0 - smoothstep(0.005, 0.012, d_nh)) * 0.36;
                if nh_a > 0.005 {
                    tex.blend_over(x, y, [1.0, 0.97, 0.95], nh_a);
                }
            }

            // 5. Clean expressive mouth
            if (u - 0.5).abs() < 0.11 && (v - mouth_cy).abs() < 0.075 {
                match params.expression {
                    FacialExpression::HappyOpen => {
                        let mx = (u - 0.5) / 0.056;
                        let my = (v - mouth_cy) / 0.034;
                        let inside = 1.0 - smoothstep(0.88, 1.02, (mx * mx + my * my).sqrt());
                        let top_cut = smoothstep(mouth_cy - 0.018, mouth_cy - 0.012, v);
                        let ma = inside * top_cut;
                        if ma > 0.005 {
                            let tongue = smoothstep(mouth_cy, mouth_cy + 0.022, v);
                            let mc = lerp_rgb(mouth_inner, [0.92, 0.50, 0.50], tongue * 0.65);
                            tex.blend_over(x, y, mc, ma * 0.94);
                        }
                    }
                    FacialExpression::Surprised => {
                        let d_o = ((u - 0.5) / 0.024).hypot((v - mouth_cy) / 0.030);
                        let oa = 1.0 - smoothstep(0.86, 1.04, d_o);
                        if oa > 0.005 {
                            tex.blend_over(x, y, mouth_inner, oa * 0.90);
                        }
                    }
                    _ => {
                        let smile_drop = match params.expression {
                            FacialExpression::GentleSmile => 0.022,
                            FacialExpression::Determined => -0.005,
                            _ => 0.010,
                        };
                        let (d_m, t_m) = dist_to_quad_bezier(
                            u,
                            v,
                            [0.436, mouth_cy - 0.005],
                            [0.500, mouth_cy - 0.002 + smile_drop],
                            [0.564, mouth_cy - 0.005],
                            12,
                        );
                        let mw = 0.0056 * (0.38 + 0.62 * (t_m * std::f32::consts::PI).sin());
                        let ma = (1.0 - smoothstep(mw, mw + px * 1.1, d_m)) * 0.96;
                        if ma > 0.005 {
                            tex.blend_over(x, y, lip_col, ma);
                        }
                        let d_ll = ((u - 0.5) / 0.036).hypot((v - (mouth_cy + 0.016 + smile_drop * 0.42)) / 0.011);
                        let lla = (1.0 - smoothstep(0.35, 1.05, d_ll)) * 0.38;
                        if lla > 0.005 {
                            tex.blend_over(x, y, [0.92, 0.56, 0.56], lla);
                        }
                    }
                }
            }
        }
    }

    tex
}

/// Convenience helper returning PNG-encoded bytes for the synthesized facial surface texture.
pub fn synthesize_facial_surface_png(params: &FacialSurfaceParams, size: u32) -> Result<Vec<u8>, String> {
    synthesize_facial_surface_rgba(params, size).encode_png()
}
