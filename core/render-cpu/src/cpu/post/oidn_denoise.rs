//! OIDN-Quality Feature-Guided Prefiltered Multi-Scale Denoiser (`render-cpu`, roadmap M40).
//!
//! Matches Intel OpenImageDenoise's structural recipe in pure dependency-free Rust:
//! 1. Cross-bilateral prefiltering of noisy `albedo` & `normal` auxiliary AOVs (keeping `obj_id`
//!    part borders & depth silhouettes sharp so geometric edges stay razor-crisp).
//! 2. Albedo demodulation into irradiance space (`beauty / (prefiltered_albedo + eps)`).
//! 3. 3-level Gaussian/Bilateral Laplacian pyramid down- & upsampling guided by Welford
//!    luminance variance, prefiltered normals, depth planes, and part IDs — eliminating
//!    low-frequency blotches that fixed-radius À-Trous leaves behind.
//! 4. Feature-preserving À-Trous edge polish and raw albedo remodulation.

use crate::cpu::post::postfx::{denoise_atrous, RenderBuffers};
use crate::ir::{DenoiseMode, Vec3};

/// Prefilters noisy auxiliary AOVs (`albedo`, `normal`) with an edge-stopping 3x3 cross-bilateral kernel.
fn prefilter_aux_features(buf: &RenderBuffers) -> (Vec<Vec3>, Vec<Vec3>) {
    let w = buf.width as usize;
    let h = buf.height as usize;
    let n = w * h;
    let mut alb_out = buf.albedo.clone();
    let mut nrm_out = buf.normal.clone();
    if n == 0 {
        return (alb_out, nrm_out);
    }
    const KERN: [f32; 3] = [0.25, 0.5, 0.25];

    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            let oid = buf.obj_id[idx];
            if oid == 0 || buf.bypass_denoise.get(idx).copied().unwrap_or(false) {
                continue;
            }
            let z0 = buf.depth[idx];
            let n0 = buf.normal[idx];
            let a0 = buf.albedo[idx];
            let mut sum_a = Vec3::ZERO;
            let mut sum_n = Vec3::ZERO;
            let mut sum_w = 0.0f32;

            for dy in -1i32..=1 {
                let ny = (y as i32 + dy).clamp(0, h as i32 - 1) as usize;
                let ky = KERN[(dy + 1) as usize];
                for dx in -1i32..=1 {
                    let nx = (x as i32 + dx).clamp(0, w as i32 - 1) as usize;
                    let ni = ny * w + nx;
                    if buf.obj_id[ni] != oid {
                        continue;
                    }
                    let kx = KERN[(dx + 1) as usize];
                    let wn = n0.dot(buf.normal[ni]).max(0.0).powi(16);
                    let wz = (-((z0 - buf.depth[ni]).abs()) / (z0.max(0.1) * 0.04)).exp();
                    let da = a0 - buf.albedo[ni];
                    let wa = (-da.dot(da) / 0.12).exp();
                    let wt = kx * ky * wn * wz * wa;
                    sum_a += buf.albedo[ni] * wt;
                    sum_n += buf.normal[ni] * wt;
                    sum_w += wt;
                }
            }
            if sum_w > 1e-6 {
                alb_out[idx] = sum_a / sum_w;
                let nn = sum_n / sum_w;
                if nn.len_sq() > 1e-6 {
                    nrm_out[idx] = nn.normalize();
                }
            }
        }
    }
    (alb_out, nrm_out)
}

#[derive(Clone)]
struct PyrLevel {
    w: usize,
    h: usize,
    irrad: Vec<Vec3>,
    normal: Vec<Vec3>,
    depth: Vec<f32>,
    obj_id: Vec<u32>,
    var: Vec<f32>,
}

fn downsample_level(src: &PyrLevel) -> PyrLevel {
    let dw = (src.w / 2).max(1);
    let dh = (src.h / 2).max(1);
    let dn = dw * dh;
    let mut irrad = vec![Vec3::ZERO; dn];
    let mut normal = vec![Vec3::ZERO; dn];
    let mut depth = vec![f32::INFINITY; dn];
    let mut obj_id = vec![0u32; dn];
    let mut var = vec![0.0f32; dn];

    for y in 0..dh {
        for x in 0..dw {
            let sx = (x * 2).min(src.w - 1);
            let sy = (y * 2).min(src.h - 1);
            let c_idx = sy * src.w + sx;
            let oid = src.obj_id[c_idx];
            let di = y * dw + x;
            obj_id[di] = oid;
            if oid == 0 {
                irrad[di] = src.irrad[c_idx];
                continue;
            }
            let zc = src.depth[c_idx];
            let nc = src.normal[c_idx];
            let mut sum_c = Vec3::ZERO;
            let mut sum_n = Vec3::ZERO;
            let mut sum_z = 0.0f32;
            let mut sum_v = 0.0f32;
            let mut sum_w = 0.0f32;
            for oy in 0..2 {
                let yy = (sy + oy).min(src.h - 1);
                for ox in 0..2 {
                    let xx = (sx + ox).min(src.w - 1);
                    let si = yy * src.w + xx;
                    if src.obj_id[si] != oid {
                        continue;
                    }
                    let wz = (-((zc - src.depth[si]).abs()) / (zc.max(0.1) * 0.08)).exp();
                    let wn = nc.dot(src.normal[si]).max(0.0).powi(8);
                    let w = (wz * wn).max(1e-3);
                    sum_c += src.irrad[si] * w;
                    sum_n += src.normal[si] * w;
                    sum_z += src.depth[si] * w;
                    sum_v += src.var[si] * w * w;
                    sum_w += w;
                }
            }
            if sum_w > 1e-6 {
                irrad[di] = sum_c / sum_w;
                let nn = sum_n / sum_w;
                normal[di] = if nn.len_sq() > 1e-6 { nn.normalize() } else { nc };
                depth[di] = sum_z / sum_w;
                var[di] = sum_v / (sum_w * sum_w);
            } else {
                irrad[di] = src.irrad[c_idx];
                normal[di] = nc;
                depth[di] = zc;
                var[di] = src.var[c_idx];
            }
        }
    }
    PyrLevel {
        w: dw,
        h: dh,
        irrad,
        normal,
        depth,
        obj_id,
        var,
    }
}

fn bilateral_smooth_level(lvl: &mut PyrLevel) {
    let w = lvl.w;
    let h = lvl.h;
    let mut out = lvl.irrad.clone();
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let oid = lvl.obj_id[i];
            if oid == 0 {
                continue;
            }
            let c0 = lvl.irrad[i];
            let n0 = lvl.normal[i];
            let z0 = lvl.depth[i];
            let sigma_l = (lvl.var[i].max(1e-4).sqrt() * 3.5 + 0.08).max(0.08);
            let mut sum_c = Vec3::ZERO;
            let mut sum_w = 0.0f32;
            for dy in -2i32..=2 {
                let ny = (y as i32 + dy).clamp(0, h as i32 - 1) as usize;
                for dx in -2i32..=2 {
                    let nx = (x as i32 + dx).clamp(0, w as i32 - 1) as usize;
                    let ni = ny * w + nx;
                    if lvl.obj_id[ni] != oid {
                        continue;
                    }
                    let wn = n0.dot(lvl.normal[ni]).max(0.0).powi(16);
                    let wz = (-((z0 - lvl.depth[ni]).abs()) / (z0.max(0.1) * 0.08)).exp();
                    let wl = (-((c0 - lvl.irrad[ni]).luminance().abs()) / sigma_l).exp();
                    let wd = (-((dx * dx + dy * dy) as f32) * 0.16).exp();
                    let wt = wn * wz * wl * wd;
                    sum_c += lvl.irrad[ni] * wt;
                    sum_w += wt;
                }
            }
            if sum_w > 1e-6 {
                out[i] = sum_c / sum_w;
            }
        }
    }
    lvl.irrad = out;
}

fn upsample_reconstruct(fine: &mut PyrLevel, coarse: &PyrLevel) {
    for y in 0..fine.h {
        for x in 0..fine.w {
            let fi = y * fine.w + x;
            let oid = fine.obj_id[fi];
            if oid == 0 {
                continue;
            }
            let cx = (x / 2).min(coarse.w - 1);
            let cy = (y / 2).min(coarse.h - 1);
            let ci = cy * coarse.w + cx;
            if coarse.obj_id[ci] != oid {
                continue;
            }
            let z0 = fine.depth[fi];
            let n0 = fine.normal[fi];
            let mut sum_c = Vec3::ZERO;
            let mut sum_w = 0.0f32;
            for dy in -1i32..=1 {
                let ny = (cy as i32 + dy).clamp(0, coarse.h as i32 - 1) as usize;
                for dx in -1i32..=1 {
                    let nx = (cx as i32 + dx).clamp(0, coarse.w as i32 - 1) as usize;
                    let ni = ny * coarse.w + nx;
                    if coarse.obj_id[ni] != oid {
                        continue;
                    }
                    let wz = (-((z0 - coarse.depth[ni]).abs()) / (z0.max(0.1) * 0.1)).exp();
                    let wn = n0.dot(coarse.normal[ni]).max(0.0).powi(12);
                    let wt = wz * wn * if dx == 0 && dy == 0 { 2.0 } else { 1.0 };
                    sum_c += coarse.irrad[ni] * wt;
                    sum_w += wt;
                }
            }
            if sum_w > 1e-6 {
                let c_up = sum_c / sum_w;
                // Variance-guided detail retention: smooth noisy regions strongly toward coarse
                // reconstruction while preserving clean fine details when variance is small.
                let noise_t = (fine.var[fi].max(0.0).sqrt() * 8.0).clamp(0.15, 0.85);
                fine.irrad[fi] = fine.irrad[fi].lerp(c_up, noise_t);
            }
        }
    }
}

/// Applies OIDN-quality auxiliary-prefiltered pyramidal + À-Trous denoising in place on `buf`.
pub fn denoise_oidn_quality(buf: &mut RenderBuffers) {
    let w = buf.width as usize;
    let h = buf.height as usize;
    let n = w * h;
    if n == 0 || buf.bypass_denoise.len() != n || buf.variance.len() != n {
        return;
    }

    // 1. Cross-bilateral prefiltering of auxiliary Albedo & Normal AOVs
    let (pref_albedo, pref_normal) = prefilter_aux_features(buf);

    // 2. Demodulate radiance by prefiltered albedo so textures remain sharp
    let mut demod = vec![Vec3::ZERO; n];
    for i in 0..n {
        if buf.bypass_denoise[i] || buf.obj_id[i] == 0 {
            demod[i] = buf.beauty[i];
        } else {
            let alb = pref_albedo[i].max(Vec3::splat(0.03));
            demod[i] = buf.beauty[i].div_elem(alb);
        }
    }

    // 3. Build 3-level feature-guided pyramid (1x -> 1/2x -> 1/4x), smooth coarse low-freq blotches
    let mut l0 = PyrLevel {
        w,
        h,
        irrad: demod,
        normal: pref_normal.clone(),
        depth: buf.depth.clone(),
        obj_id: buf.obj_id.clone(),
        var: buf.variance.clone(),
    };
    if w >= 8 && h >= 8 {
        let mut l1 = downsample_level(&l0);
        if l1.w >= 4 && l1.h >= 4 {
            let mut l2 = downsample_level(&l1);
            bilateral_smooth_level(&mut l2);
            upsample_reconstruct(&mut l1, &l2);
        }
        bilateral_smooth_level(&mut l1);
        upsample_reconstruct(&mut l0, &l1);
    }

    // 4. Write reconstructed demodulated radiance back & remodulate with prefiltered albedo,
    //    then run edge-preserving 5x5 À-Trous pass with raw texture restoration!
    for i in 0..n {
        if buf.bypass_denoise[i] || buf.obj_id[i] == 0 {
            buf.beauty[i] = l0.irrad[i];
        } else {
            let alb = pref_albedo[i].max(Vec3::splat(0.03));
            buf.beauty[i] = l0.irrad[i] * alb;
        }
    }
    let orig_normal = std::mem::replace(&mut buf.normal, pref_normal);
    denoise_atrous(buf, DenoiseMode::Atrous5x5);
    buf.normal = orig_normal;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oidn_quality_denoiser_reduces_variance_while_preserving_part_boundaries() {
        let w = 32usize;
        let h = 32usize;
        let n = w * h;
        let mut buf = RenderBuffers::new(w as u32, h as u32, 0);
        let left_true = Vec3::new(0.8, 0.2, 0.2);
        let right_true = Vec3::new(0.2, 0.75, 0.9);
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let is_right = x >= 16;
                let base = if is_right { right_true } else { left_true };
                buf.albedo[i] = base;
                buf.normal[i] = Vec3::Z;
                buf.depth[i] = 2.0;
                buf.obj_id[i] = if is_right { 2 } else { 1 };
                buf.variance[i] = 0.25;
                // High-frequency salt-and-pepper Monte-Carlo noise around true color
                let jitter = if ((x * 13 + y * 29) & 1) == 0 { 1.45 } else { 0.55 };
                buf.beauty[i] = base * jitter;
            }
        }
        let noisy_err: f32 = (0..n)
            .map(|i| {
                let gt = if (i % w) >= 16 { right_true } else { left_true };
                (buf.beauty[i] - gt).len()
            })
            .sum::<f32>()
            / n as f32;

        denoise_oidn_quality(&mut buf);

        let clean_err: f32 = (0..n)
            .map(|i| {
                let gt = if (i % w) >= 16 { right_true } else { left_true };
                (buf.beauty[i] - gt).len()
            })
            .sum::<f32>()
            / n as f32;
        assert!(
            clean_err < noisy_err * 0.35,
            "OIDN-quality denoiser must crush noise: noisy_err={noisy_err:.4}, clean_err={clean_err:.4}"
        );
        // Zero bleed across obj_id boundary: pixel x=15 (red) vs x=16 (blue) stay sharply distinct
        assert!(buf.beauty[16 * w + 15].x > buf.beauty[16 * w + 15].z);
        assert!(buf.beauty[16 * w + 16].z > buf.beauty[16 * w + 16].x);
    }
}
