//! Software G-buffer panel rasterizer and shader.
use super::lens::StudioLens;
use crate::io::prelude::*;

#[inline]
fn sinc_pi(x: f64) -> f64 {
    let ax = x.abs();
    if ax < 1e-6 {
        1.0
    } else {
        let px = std::f64::consts::PI * x;
        px.sin() / px
    }
}

/// Software G-buffer rasterizer + 3-point Oren-Nayar studio clay / SSAO / cavity / Zebra / Curvature shader.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_panel_gbuffer(
    rgb: &mut [u8],
    full_w: usize,
    vx0: usize,
    vy0: usize,
    vw: usize,
    vh: usize,
    bb: crate::math::Aabb,
    verts: &[Vec3],
    tris: &[[usize; 3]],
    corner_norms: &[[Vec3; 3]],
    vert_h_norm: Option<&[f64]>,
    tri_albedos: Option<&[[f32; 3]]>,
    default_albedo: [f32; 3],
    forward: Vec3,
    up_hint: Vec3,
    lens: StudioLens,
) {
    if vw == 0 || vh == 0 || tris.is_empty() {
        return;
    }
    let center = bb.center();
    let diag = bb.diagonal().max(1e-5);
    let right = forward.cross(up_hint).norm();
    let up = right.cross(forward).norm();

    let mut min_u = f64::INFINITY;
    let mut max_u = f64::NEG_INFINITY;
    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;
    for &x in &[bb.min.x, bb.max.x] {
        for &y in &[bb.min.y, bb.max.y] {
            for &z in &[bb.min.z, bb.max.z] {
                let d = Vec3::new(x, y, z) - center;
                let u = d.dot(right);
                let v = d.dot(up);
                min_u = min_u.min(u);
                max_u = max_u.max(u);
                min_v = min_v.min(v);
                max_v = max_v.max(v);
            }
        }
    }
    let scale = ((vw as f64 * 0.80) / (max_u - min_u).max(1e-4))
        .min((vh as f64 * 0.80) / (max_v - min_v).max(1e-4));
    let mid_u = 0.5 * (min_u + max_u);
    let mid_v = 0.5 * (min_v + max_v);

    let project = |p: Vec3| -> (f64, f64, f64) {
        let d = p - center;
        (
            vw as f64 * 0.5 + (d.dot(right) - mid_u) * scale,
            vh as f64 * 0.5 - (d.dot(up) - mid_v) * scale,
            d.dot(forward),
        )
    };

    let npix = vw * vh;
    let mut depth = vec![f32::INFINITY; npix];
    let mut g_norm = vec![[0.0_f32; 3]; npix];
    let mut g_wz = vec![0.0_f32; npix];
    let mut g_h = vec![0.0_f32; npix];
    let mut g_alb = vec![default_albedo; npix];

    for (ti, &t) in tris.iter().enumerate() {
        let a = verts[t[0]];
        let b = verts[t[1]];
        let c = verts[t[2]];
        let fn_v = (b - a).cross(c - a);
        let fn_l = fn_v.len();
        if fn_l <= 1e-15 {
            continue;
        }
        let fn_u = fn_v / fn_l;
        if fn_u.dot(forward) > 0.10 {
            continue;
        }
        let p0 = project(a);
        let p1 = project(b);
        let p2 = project(c);
        let area = (p1.0 - p0.0) * (p2.1 - p0.1) - (p1.1 - p0.1) * (p2.0 - p0.0);
        if area.abs() < 1e-5 {
            continue;
        }
        let inv_area = 1.0 / area;

        let min_x = p0.0.min(p1.0).min(p2.0).floor().max(0.0) as usize;
        let max_x = p0.0.max(p1.0).max(p2.0).ceil().min((vw - 1) as f64) as usize;
        let min_y = p0.1.min(p1.1).min(p2.1).floor().max(0.0) as usize;
        let max_y = p0.1.max(p1.1).max(p2.1).ceil().min((vh - 1) as f64) as usize;

        let cn = corner_norms[ti];
        let (h0, h1, h2) = match vert_h_norm {
            Some(hv) => (hv[t[0]], hv[t[1]], hv[t[2]]),
            None => (0.0, 0.0, 0.0),
        };
        let alb = tri_albedos.map(|arr| arr[ti]).unwrap_or(default_albedo);

        for py in min_y..=max_y {
            let fy = py as f64 + 0.5;
            for px in min_x..=max_x {
                let fx = px as f64 + 0.5;
                let w0 = ((p1.0 - fx) * (p2.1 - fy) - (p1.1 - fy) * (p2.0 - fx)) * inv_area;
                let w1 = ((p2.0 - fx) * (p0.1 - fy) - (p2.1 - fy) * (p0.0 - fx)) * inv_area;
                let w2 = 1.0 - w0 - w1;
                if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                    continue;
                }
                let z = (w0 * p0.2 + w1 * p1.2 + w2 * p2.2) as f32;
                let idx = py * vw + px;
                if z < depth[idx] {
                    depth[idx] = z;
                    let n = (cn[0] * w0 + cn[1] * w1 + cn[2] * w2).norm();
                    g_norm[idx] = [n.x as f32, n.y as f32, n.z as f32];
                    g_wz[idx] = (w0 * a.z + w1 * b.z + w2 * c.z) as f32;
                    g_h[idx] = (w0 * h0 + w1 * h1 + w2 * h2) as f32;
                    g_alb[idx] = alb;
                }
            }
        }
    }

    // Precompute phase buffer for Nyquist-antialiased Zebra stripes
    let view = forward * -1.0;
    let zebra_axis = (up * 0.72 + right * 0.55 + forward * 0.18).norm();
    let zebra_phase: Vec<f32> = if lens == StudioLens::Zebra {
        let mut ph = vec![0.0_f32; npix];
        for idx in 0..npix {
            if depth[idx].is_finite() {
                let mut n = Vec3::new(
                    g_norm[idx][0] as f64,
                    g_norm[idx][1] as f64,
                    g_norm[idx][2] as f64,
                );
                let mut ndv = n.dot(view);
                if ndv < 0.0 {
                    n = n * -1.0;
                    ndv = -ndv;
                }
                let refl = n * (2.0 * ndv) - view;
                ph[idx] = (16.0 * std::f64::consts::PI * refl.dot(zebra_axis)) as f32;
            }
        }
        ph
    } else {
        Vec::new()
    };

    // 12-tap golden-angle horizon SSAO constants (adapted from FORM-TASTE lighting.py)
    let world_radius = (0.11 * diag).max(1e-4);
    let radius_px = (world_radius * scale).clamp(3.0, 18.0);
    let inv_scale = 1.0 / scale.max(1e-6);
    let mut taps = [(0.0_f64, 0.0_f64); 12];
    for (k, tap) in taps.iter_mut().enumerate() {
        let ang = (k as f64) * 2.399963229728653;
        let r = radius_px * (((k as f64) + 0.5) / 12.0).sqrt();
        *tap = ((r * ang.cos()).round(), (r * ang.sin()).round());
    }

    // 3-point camera-anchored gallery lights (warm key, cool sky fill, crisp rim)
    let l_key = (right * 0.58 + up * 0.52 - forward * 0.63).norm();
    let l_fill = (right * -0.72 + up * 0.35 - forward * 0.60).norm();
    let l_rim = (right * -0.25 + up * 0.45 + forward * 0.86).norm();
    let lights = [
        (l_key, 2.2_f64, [1.0_f64, 244.0 / 255.0, 232.0 / 255.0]),
        (
            l_fill,
            0.75_f64,
            [220.0 / 255.0, 232.0 / 255.0, 245.0 / 255.0],
        ),
        (l_rim, 1.35_f64, [1.0_f64, 1.0, 1.0]),
    ];
    let r2 = 0.78_f64 * 0.78;
    let on_a = 1.0 - 0.5 * r2 / (r2 + 0.33);
    let on_b = 0.45 * r2 / (r2 + 0.09);
    let z_min = bb.min.z;

    for py in 0..vh {
        for px in 0..vw {
            let idx = py * vw + px;
            let d0 = depth[idx];
            if !d0.is_finite() {
                continue;
            }
            let mut n = Vec3::new(
                g_norm[idx][0] as f64,
                g_norm[idx][1] as f64,
                g_norm[idx][2] as f64,
            );
            let mut ndv = n.dot(view);
            if ndv < 0.0 {
                n = n * -1.0;
                ndv = -ndv;
            }
            let ndv = ndv.clamp(0.0, 1.0);

            // Screen-space 12-tap horizon SSAO + ground-plane contact occlusion
            let mut occ = 0.0_f64;
            for &(dx, dy) in &taps {
                let ix = (px as isize + dx as isize).clamp(0, (vw - 1) as isize) as usize;
                let iy = (py as isize + dy as isize).clamp(0, (vh - 1) as isize) as usize;
                let d_nb = depth[iy * vw + ix];
                if !d_nb.is_finite() {
                    continue;
                }
                let du = (ix as f64 - px as f64) * inv_scale;
                let dv = (py as f64 - iy as f64) * inv_scale;
                let dz = (d_nb - d0) as f64;
                let delta = right * du + up * dv + forward * dz;
                let dist = delta.len();
                if dist > 1e-7 && dist < world_radius {
                    let cos_h = delta.dot(n) / dist;
                    if cos_h > 0.04 {
                        occ += (cos_h - 0.04) * (1.0 - dist / world_radius);
                    }
                }
            }
            let ssao = (1.0 - 3.6 * occ / 12.0).clamp(0.30, 1.0);
            let ground_h = (g_wz[idx] as f64 - z_min).max(0.0);
            let floor_vis =
                1.0 - 0.55 * (-ground_h / (0.10 * diag)).exp() * 0.5 * (1.0 - n.z).clamp(0.0, 2.0);
            let ao = (ssao * floor_vis).clamp(0.22, 1.0);
            let h_val = g_h[idx] as f64;
            let cavity = (1.0 - 0.35 * (-h_val).max(0.0)).clamp(0.55, 1.0);

            let lin = match lens {
                StudioLens::StudioClay => {
                    let mut diff = [0.0_f64; 3];
                    for (l, inten, col) in &lights {
                        let nl = n.dot(*l).max(0.0);
                        if nl <= 0.0 {
                            continue;
                        }
                        let az = (view.dot(*l) - nl * ndv).max(0.0);
                        let resp = nl * (on_a + on_b * az / ndv.max(nl).max(1e-6));
                        let k = inten * resp / std::f64::consts::PI;
                        diff[0] += k * col[0];
                        diff[1] += k * col[1];
                        diff[2] += k * col[2];
                    }
                    let fres = 0.14 * (1.0 - ndv).powi(4);
                    let alb = g_alb[idx];
                    let mut out_c = [0.0_f64; 3];
                    for c in 0..3 {
                        let v = (alb[c] as f64)
                            * (0.24 * ao + 1.45 * diff[c] * (0.58 + 0.42 * ao))
                            * cavity
                            + fres;
                        out_c[c] = v / (1.0 + 0.28 * v);
                    }
                    out_c
                }
                StudioLens::Zebra => {
                    let ph = zebra_phase[idx] as f64;
                    let gx = if px > 0
                        && px + 1 < vw
                        && depth[idx - 1].is_finite()
                        && depth[idx + 1].is_finite()
                    {
                        0.5 * (zebra_phase[idx + 1] - zebra_phase[idx - 1]) as f64
                    } else {
                        0.0
                    };
                    let gy = if py > 0
                        && py + 1 < vh
                        && depth[idx - vw].is_finite()
                        && depth[idx + vw].is_finite()
                    {
                        0.5 * (zebra_phase[idx + vw] - zebra_phase[idx - vw]) as f64
                    } else {
                        0.0
                    };
                    let contrast = sinc_pi((gx / (2.0 * std::f64::consts::PI)).clamp(-1.0, 1.0))
                        * sinc_pi((gy / (2.0 * std::f64::consts::PI)).clamp(-1.0, 1.0));
                    let raw = (0.5 + 1.6 * ph.cos()).clamp(0.0, 1.0);
                    let stripe = 0.5 + contrast * (raw - 0.5);
                    let v = (0.028 + 0.85 * stripe) * (0.55 + 0.45 * ao);
                    [v, v, v]
                }
                StudioLens::ContactAo => {
                    let v = 0.78 * ao.powf(2.2) * cavity;
                    [v, v * 0.985, v * 0.96]
                }
                StudioLens::CurvatureH => {
                    let t = (h_val * 0.35).clamp(-1.0, 1.0);
                    let mid = [0.68, 0.65, 0.60];
                    let base = if t < 0.0 {
                        let s = -t;
                        [
                            mid[0] * (1.0 - s) + 0.08 * s,
                            mid[1] * (1.0 - s) + 0.26 * s,
                            mid[2] * (1.0 - s) + 0.72 * s,
                        ]
                    } else {
                        let s = t;
                        [
                            mid[0] * (1.0 - s) + 0.76 * s,
                            mid[1] * (1.0 - s) + 0.16 * s,
                            mid[2] * (1.0 - s) + 0.09 * s,
                        ]
                    };
                    let shade = 0.30 + 0.62 * n.dot(l_key).max(0.0) + 0.20 * n.dot(l_fill).max(0.0);
                    [
                        base[0] * shade * (0.55 + 0.45 * ao),
                        base[1] * shade * (0.55 + 0.45 * ao),
                        base[2] * shade * (0.55 + 0.45 * ao),
                    ]
                }
            };

            let o = ((vy0 + py) * full_w + (vx0 + px)) * 3;
            rgb[o] = (linear_to_srgb(lin[0]) * 255.0).clamp(0.0, 255.0) as u8;
            rgb[o + 1] = (linear_to_srgb(lin[1]) * 255.0).clamp(0.0, 255.0) as u8;
            rgb[o + 2] = (linear_to_srgb(lin[2]) * 255.0).clamp(0.0, 255.0) as u8;
        }
    }
}
