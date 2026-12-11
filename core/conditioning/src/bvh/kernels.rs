//! 4-wide SIMD kernels: ARM64 NEON, x86_64 SSE2, and scalar/WASM fallback.

use super::types::{Bvh4Node, TriPacket4};

// ============================================================================
// 4-Wide SIMD Kernels: ARM64 NEON, x86_64 SSE2, and Scalar / WASM Fallback
// ============================================================================

#[cfg(target_arch = "aarch64")]
#[inline(always)]
pub(crate) fn aabb4_ray_hit(
    node: &Bvh4Node,
    orig: [f32; 3],
    inv: [f32; 3],
    tmin: f32,
    tmax: f32,
) -> (u32, [f32; 4]) {
    use std::arch::aarch64::*;
    unsafe {
        let ox = vdupq_n_f32(orig[0]);
        let oy = vdupq_n_f32(orig[1]);
        let oz = vdupq_n_f32(orig[2]);
        let ix = vdupq_n_f32(inv[0]);
        let iy = vdupq_n_f32(inv[1]);
        let iz = vdupq_n_f32(inv[2]);

        let t1x = vmulq_f32(vsubq_f32(vld1q_f32(node.min_x.as_ptr()), ox), ix);
        let t2x = vmulq_f32(vsubq_f32(vld1q_f32(node.max_x.as_ptr()), ox), ix);
        let mut tlo = vmaxq_f32(vdupq_n_f32(tmin), vminq_f32(t1x, t2x));
        let mut thi = vminq_f32(vdupq_n_f32(tmax), vmaxq_f32(t1x, t2x));

        let t1y = vmulq_f32(vsubq_f32(vld1q_f32(node.min_y.as_ptr()), oy), iy);
        let t2y = vmulq_f32(vsubq_f32(vld1q_f32(node.max_y.as_ptr()), oy), iy);
        tlo = vmaxq_f32(tlo, vminq_f32(t1y, t2y));
        thi = vminq_f32(thi, vmaxq_f32(t1y, t2y));

        let t1z = vmulq_f32(vsubq_f32(vld1q_f32(node.min_z.as_ptr()), oz), iz);
        let t2z = vmulq_f32(vsubq_f32(vld1q_f32(node.max_z.as_ptr()), oz), iz);
        tlo = vmaxq_f32(tlo, vminq_f32(t1z, t2z));
        thi = vminq_f32(thi, vmaxq_f32(t1z, t2z));

        let hit = vcgeq_f32(thi, tlo);
        const BITS: [u32; 4] = [1, 2, 4, 8];
        let mask = vaddvq_u32(vandq_u32(hit, vld1q_u32(BITS.as_ptr()))) & node.valid_mask;
        let mut out_t = [0.0f32; 4];
        if mask != 0 {
            vst1q_f32(out_t.as_mut_ptr(), tlo);
        }
        (mask, out_t)
    }
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
pub(crate) fn aabb4_ray_hit(
    node: &Bvh4Node,
    orig: [f32; 3],
    inv: [f32; 3],
    tmin: f32,
    tmax: f32,
) -> (u32, [f32; 4]) {
    use std::arch::x86_64::*;
    unsafe {
        let ox = _mm_set1_ps(orig[0]);
        let oy = _mm_set1_ps(orig[1]);
        let oz = _mm_set1_ps(orig[2]);
        let ix = _mm_set1_ps(inv[0]);
        let iy = _mm_set1_ps(inv[1]);
        let iz = _mm_set1_ps(inv[2]);

        let t1x = _mm_mul_ps(_mm_sub_ps(_mm_load_ps(node.min_x.as_ptr()), ox), ix);
        let t2x = _mm_mul_ps(_mm_sub_ps(_mm_load_ps(node.max_x.as_ptr()), ox), ix);
        let mut tlo = _mm_max_ps(_mm_set1_ps(tmin), _mm_min_ps(t1x, t2x));
        let mut thi = _mm_min_ps(_mm_set1_ps(tmax), _mm_max_ps(t1x, t2x));

        let t1y = _mm_mul_ps(_mm_sub_ps(_mm_load_ps(node.min_y.as_ptr()), oy), iy);
        let t2y = _mm_mul_ps(_mm_sub_ps(_mm_load_ps(node.max_y.as_ptr()), oy), iy);
        tlo = _mm_max_ps(tlo, _mm_min_ps(t1y, t2y));
        thi = _mm_min_ps(thi, _mm_max_ps(t1y, t2y));

        let t1z = _mm_mul_ps(_mm_sub_ps(_mm_load_ps(node.min_z.as_ptr()), oz), iz);
        let t2z = _mm_mul_ps(_mm_sub_ps(_mm_load_ps(node.max_z.as_ptr()), oz), iz);
        tlo = _mm_max_ps(tlo, _mm_min_ps(t1z, t2z));
        thi = _mm_min_ps(thi, _mm_max_ps(t1z, t2z));

        let mask = (_mm_movemask_ps(_mm_cmpge_ps(thi, tlo)) as u32) & node.valid_mask;
        let mut out_t = [0.0f32; 4];
        if mask != 0 {
            _mm_storeu_ps(out_t.as_mut_ptr(), tlo);
        }
        (mask, out_t)
    }
}

#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
#[inline(always)]
pub(crate) fn aabb4_ray_hit(
    node: &Bvh4Node,
    orig: [f32; 3],
    inv: [f32; 3],
    tmin: f32,
    tmax: f32,
) -> (u32, [f32; 4]) {
    let mut mask = 0u32;
    let mut out_t = [0.0f32; 4];
    for i in 0..4 {
        let tx1 = (node.min_x[i] - orig[0]) * inv[0];
        let tx2 = (node.max_x[i] - orig[0]) * inv[0];
        let mut tlo = tmin.max(tx1.min(tx2));
        let mut thi = tmax.min(tx1.max(tx2));
        let ty1 = (node.min_y[i] - orig[1]) * inv[1];
        let ty2 = (node.max_y[i] - orig[1]) * inv[1];
        tlo = tlo.max(ty1.min(ty2));
        thi = thi.min(ty1.max(ty2));
        let tz1 = (node.min_z[i] - orig[2]) * inv[2];
        let tz2 = (node.max_z[i] - orig[2]) * inv[2];
        tlo = tlo.max(tz1.min(tz2));
        thi = thi.min(tz1.max(tz2));
        out_t[i] = tlo;
        if thi >= tlo {
            mask |= 1 << i;
        }
    }
    (mask & node.valid_mask, out_t)
}

#[cfg(target_arch = "aarch64")]
#[inline(always)]
pub(crate) fn aabb4_dist_sq(node: &Bvh4Node, p: [f32; 3]) -> [f32; 4] {
    use std::arch::aarch64::*;
    unsafe {
        let zero = vdupq_n_f32(0.0);
        let px = vdupq_n_f32(p[0]);
        let py = vdupq_n_f32(p[1]);
        let pz = vdupq_n_f32(p[2]);

        let dx = vmaxq_f32(
            vmaxq_f32(vsubq_f32(vld1q_f32(node.min_x.as_ptr()), px), zero),
            vsubq_f32(px, vld1q_f32(node.max_x.as_ptr())),
        );
        let dy = vmaxq_f32(
            vmaxq_f32(vsubq_f32(vld1q_f32(node.min_y.as_ptr()), py), zero),
            vsubq_f32(py, vld1q_f32(node.max_y.as_ptr())),
        );
        let dz = vmaxq_f32(
            vmaxq_f32(vsubq_f32(vld1q_f32(node.min_z.as_ptr()), pz), zero),
            vsubq_f32(pz, vld1q_f32(node.max_z.as_ptr())),
        );

        let d2 = vfmaq_f32(vfmaq_f32(vmulq_f32(dx, dx), dy, dy), dz, dz);
        let mut out = [0.0f32; 4];
        vst1q_f32(out.as_mut_ptr(), d2);
        out
    }
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
pub(crate) fn aabb4_dist_sq(node: &Bvh4Node, p: [f32; 3]) -> [f32; 4] {
    use std::arch::x86_64::*;
    unsafe {
        let zero = _mm_setzero_ps();
        let px = _mm_set1_ps(p[0]);
        let py = _mm_set1_ps(p[1]);
        let pz = _mm_set1_ps(p[2]);

        let dx = _mm_max_ps(
            _mm_max_ps(_mm_sub_ps(_mm_load_ps(node.min_x.as_ptr()), px), zero),
            _mm_sub_ps(px, _mm_load_ps(node.max_x.as_ptr())),
        );
        let dy = _mm_max_ps(
            _mm_max_ps(_mm_sub_ps(_mm_load_ps(node.min_y.as_ptr()), py), zero),
            _mm_sub_ps(py, _mm_load_ps(node.max_y.as_ptr())),
        );
        let dz = _mm_max_ps(
            _mm_max_ps(_mm_sub_ps(_mm_load_ps(node.min_z.as_ptr()), pz), zero),
            _mm_sub_ps(pz, _mm_load_ps(node.max_z.as_ptr())),
        );

        let d2 = _mm_add_ps(
            _mm_add_ps(_mm_mul_ps(dx, dx), _mm_mul_ps(dy, dy)),
            _mm_mul_ps(dz, dz),
        );
        let mut out = [0.0f32; 4];
        _mm_storeu_ps(out.as_mut_ptr(), d2);
        out
    }
}

#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
#[inline(always)]
pub(crate) fn aabb4_dist_sq(node: &Bvh4Node, p: [f32; 3]) -> [f32; 4] {
    let mut out = [0.0f32; 4];
    for i in 0..4 {
        let dx = (node.min_x[i] - p[0]).max(0.0).max(p[0] - node.max_x[i]);
        let dy = (node.min_y[i] - p[1]).max(0.0).max(p[1] - node.max_y[i]);
        let dz = (node.min_z[i] - p[2]).max(0.0).max(p[2] - node.max_z[i]);
        out[i] = dx * dx + dy * dy + dz * dz;
    }
    out
}

#[cfg(target_arch = "aarch64")]
#[inline(always)]
pub(crate) fn aabb4_overlaps(node: &Bvh4Node, bmin: [f32; 3], bmax: [f32; 3]) -> u32 {
    use std::arch::aarch64::*;
    unsafe {
        let ok_x = vandq_u32(
            vcleq_f32(vld1q_f32(node.min_x.as_ptr()), vdupq_n_f32(bmax[0])),
            vcgeq_f32(vld1q_f32(node.max_x.as_ptr()), vdupq_n_f32(bmin[0])),
        );
        let ok_y = vandq_u32(
            vcleq_f32(vld1q_f32(node.min_y.as_ptr()), vdupq_n_f32(bmax[1])),
            vcgeq_f32(vld1q_f32(node.max_y.as_ptr()), vdupq_n_f32(bmin[1])),
        );
        let ok_z = vandq_u32(
            vcleq_f32(vld1q_f32(node.min_z.as_ptr()), vdupq_n_f32(bmax[2])),
            vcgeq_f32(vld1q_f32(node.max_z.as_ptr()), vdupq_n_f32(bmin[2])),
        );
        let ok = vandq_u32(vandq_u32(ok_x, ok_y), ok_z);
        const BITS: [u32; 4] = [1, 2, 4, 8];
        vaddvq_u32(vandq_u32(ok, vld1q_u32(BITS.as_ptr()))) & node.valid_mask
    }
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
pub(crate) fn aabb4_overlaps(node: &Bvh4Node, bmin: [f32; 3], bmax: [f32; 3]) -> u32 {
    use std::arch::x86_64::*;
    unsafe {
        let ok_x = _mm_and_ps(
            _mm_cmple_ps(_mm_load_ps(node.min_x.as_ptr()), _mm_set1_ps(bmax[0])),
            _mm_cmpge_ps(_mm_load_ps(node.max_x.as_ptr()), _mm_set1_ps(bmin[0])),
        );
        let ok_y = _mm_and_ps(
            _mm_cmple_ps(_mm_load_ps(node.min_y.as_ptr()), _mm_set1_ps(bmax[1])),
            _mm_cmpge_ps(_mm_load_ps(node.max_y.as_ptr()), _mm_set1_ps(bmin[1])),
        );
        let ok_z = _mm_and_ps(
            _mm_cmple_ps(_mm_load_ps(node.min_z.as_ptr()), _mm_set1_ps(bmax[2])),
            _mm_cmpge_ps(_mm_load_ps(node.max_z.as_ptr()), _mm_set1_ps(bmin[2])),
        );
        (_mm_movemask_ps(_mm_and_ps(_mm_and_ps(ok_x, ok_y), ok_z)) as u32) & node.valid_mask
    }
}

#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
#[inline(always)]
pub(crate) fn aabb4_overlaps(node: &Bvh4Node, bmin: [f32; 3], bmax: [f32; 3]) -> u32 {
    let mut mask = 0u32;
    for i in 0..4 {
        if node.min_x[i] <= bmax[0]
            && node.max_x[i] >= bmin[0]
            && node.min_y[i] <= bmax[1]
            && node.max_y[i] >= bmin[1]
            && node.min_z[i] <= bmax[2]
            && node.max_z[i] >= bmin[2]
        {
            mask |= 1 << i;
        }
    }
    mask & node.valid_mask
}

/// Division-free 4-wide SIMD Möller–Trumbore occlusion test (`any_hit`).
/// Uses sign-bit XOR to handle two-sided triangles with ZERO floating-point divisions and
/// early-exits immediately if all 4 lanes fail the `u` barycentric test.
#[cfg(target_arch = "aarch64")]
#[inline(always)]
pub(crate) fn tri4_any_hit(
    pkt: &TriPacket4,
    orig: [f32; 3],
    dir: [f32; 3],
    t_min: f32,
    t_max: f32,
) -> bool {
    use std::arch::aarch64::*;
    unsafe {
        let dx = vdupq_n_f32(dir[0]);
        let dy = vdupq_n_f32(dir[1]);
        let dz = vdupq_n_f32(dir[2]);

        let e1x = vld1q_f32(pkt.e1x.as_ptr());
        let e1y = vld1q_f32(pkt.e1y.as_ptr());
        let e1z = vld1q_f32(pkt.e1z.as_ptr());
        let e2x = vld1q_f32(pkt.e2x.as_ptr());
        let e2y = vld1q_f32(pkt.e2y.as_ptr());
        let e2z = vld1q_f32(pkt.e2z.as_ptr());

        let hx = vfmsq_f32(vmulq_f32(dy, e2z), dz, e2y);
        let hy = vfmsq_f32(vmulq_f32(dz, e2x), dx, e2z);
        let hz = vfmsq_f32(vmulq_f32(dx, e2y), dy, e2x);

        let det = vfmaq_f32(vfmaq_f32(vmulq_f32(e1x, hx), e1y, hy), e1z, hz);
        let sign = vandq_u32(vreinterpretq_u32_f32(det), vdupq_n_u32(0x8000_0000));
        let abs_det = vreinterpretq_f32_u32(veorq_u32(vreinterpretq_u32_f32(det), sign));
        let valid_det = vcgtq_f32(abs_det, vdupq_n_f32(1e-20));

        let sx = vsubq_f32(vdupq_n_f32(orig[0]), vld1q_f32(pkt.v0x.as_ptr()));
        let sy = vsubq_f32(vdupq_n_f32(orig[1]), vld1q_f32(pkt.v0y.as_ptr()));
        let sz = vsubq_f32(vdupq_n_f32(orig[2]), vld1q_f32(pkt.v0z.as_ptr()));

        let u_raw = vfmaq_f32(vfmaq_f32(vmulq_f32(sx, hx), sy, hy), sz, hz);
        let u_num = vreinterpretq_f32_u32(veorq_u32(vreinterpretq_u32_f32(u_raw), sign));
        let eps_d = vmulq_f32(abs_det, vdupq_n_f32(1e-6));
        let u_lo = vnegq_f32(eps_d);
        let u_hi = vaddq_f32(abs_det, eps_d);
        let ok_u = vandq_u32(
            valid_det,
            vandq_u32(vcgeq_f32(u_num, u_lo), vcleq_f32(u_num, u_hi)),
        );
        if vmaxvq_u32(ok_u) == 0 {
            return false;
        }

        let qx = vfmsq_f32(vmulq_f32(sy, e1z), sz, e1y);
        let qy = vfmsq_f32(vmulq_f32(sz, e1x), sx, e1z);
        let qz = vfmsq_f32(vmulq_f32(sx, e1y), sy, e1x);

        let v_raw = vfmaq_f32(vfmaq_f32(vmulq_f32(dx, qx), dy, qy), dz, qz);
        let v_num = vreinterpretq_f32_u32(veorq_u32(vreinterpretq_u32_f32(v_raw), sign));
        let ok_uv = vandq_u32(
            ok_u,
            vandq_u32(
                vcgeq_f32(v_num, u_lo),
                vcleq_f32(vaddq_f32(u_num, v_num), u_hi),
            ),
        );
        if vmaxvq_u32(ok_uv) == 0 {
            return false;
        }

        let t_raw = vfmaq_f32(vfmaq_f32(vmulq_f32(e2x, qx), e2y, qy), e2z, qz);
        let t_num = vreinterpretq_f32_u32(veorq_u32(vreinterpretq_u32_f32(t_raw), sign));
        let ok_t = vandq_u32(
            vcgeq_f32(t_num, vmulq_f32(abs_det, vdupq_n_f32(t_min))),
            vcleq_f32(t_num, vmulq_f32(abs_det, vdupq_n_f32(t_max))),
        );
        vmaxvq_u32(vandq_u32(ok_uv, ok_t)) != 0
    }
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
pub(crate) fn tri4_any_hit(
    pkt: &TriPacket4,
    orig: [f32; 3],
    dir: [f32; 3],
    t_min: f32,
    t_max: f32,
) -> bool {
    use std::arch::x86_64::*;
    unsafe {
        let dx = _mm_set1_ps(dir[0]);
        let dy = _mm_set1_ps(dir[1]);
        let dz = _mm_set1_ps(dir[2]);

        let e1x = _mm_load_ps(pkt.e1x.as_ptr());
        let e1y = _mm_load_ps(pkt.e1y.as_ptr());
        let e1z = _mm_load_ps(pkt.e1z.as_ptr());
        let e2x = _mm_load_ps(pkt.e2x.as_ptr());
        let e2y = _mm_load_ps(pkt.e2y.as_ptr());
        let e2z = _mm_load_ps(pkt.e2z.as_ptr());

        let hx = _mm_sub_ps(_mm_mul_ps(dy, e2z), _mm_mul_ps(dz, e2y));
        let hy = _mm_sub_ps(_mm_mul_ps(dz, e2x), _mm_mul_ps(dx, e2z));
        let hz = _mm_sub_ps(_mm_mul_ps(dx, e2y), _mm_mul_ps(dy, e2x));

        let det = _mm_add_ps(
            _mm_add_ps(_mm_mul_ps(e1x, hx), _mm_mul_ps(e1y, hy)),
            _mm_mul_ps(e1z, hz),
        );
        let sign_bit = _mm_castsi128_ps(_mm_set1_epi32(i32::MIN));
        let sign = _mm_and_ps(det, sign_bit);
        let abs_det = _mm_xor_ps(det, sign);
        let valid_det = _mm_cmpgt_ps(abs_det, _mm_set1_ps(1e-20));

        let sx = _mm_sub_ps(_mm_set1_ps(orig[0]), _mm_load_ps(pkt.v0x.as_ptr()));
        let sy = _mm_sub_ps(_mm_set1_ps(orig[1]), _mm_load_ps(pkt.v0y.as_ptr()));
        let sz = _mm_sub_ps(_mm_set1_ps(orig[2]), _mm_load_ps(pkt.v0z.as_ptr()));

        let u_num = _mm_xor_ps(
            _mm_add_ps(
                _mm_add_ps(_mm_mul_ps(sx, hx), _mm_mul_ps(sy, hy)),
                _mm_mul_ps(sz, hz),
            ),
            sign,
        );
        let eps_d = _mm_mul_ps(abs_det, _mm_set1_ps(1e-6));
        let u_lo = _mm_sub_ps(_mm_setzero_ps(), eps_d);
        let u_hi = _mm_add_ps(abs_det, eps_d);
        let ok_u = _mm_and_ps(
            valid_det,
            _mm_and_ps(_mm_cmpge_ps(u_num, u_lo), _mm_cmple_ps(u_num, u_hi)),
        );
        if _mm_movemask_ps(ok_u) == 0 {
            return false;
        }

        let qx = _mm_sub_ps(_mm_mul_ps(sy, e1z), _mm_mul_ps(sz, e1y));
        let qy = _mm_sub_ps(_mm_mul_ps(sz, e1x), _mm_mul_ps(sx, e1z));
        let qz = _mm_sub_ps(_mm_mul_ps(sx, e1y), _mm_mul_ps(sy, e1x));

        let v_num = _mm_xor_ps(
            _mm_add_ps(
                _mm_add_ps(_mm_mul_ps(dx, qx), _mm_mul_ps(dy, qy)),
                _mm_mul_ps(dz, qz),
            ),
            sign,
        );
        let ok_uv = _mm_and_ps(
            ok_u,
            _mm_and_ps(
                _mm_cmpge_ps(v_num, u_lo),
                _mm_cmple_ps(_mm_add_ps(u_num, v_num), u_hi),
            ),
        );
        if _mm_movemask_ps(ok_uv) == 0 {
            return false;
        }

        let t_num = _mm_xor_ps(
            _mm_add_ps(
                _mm_add_ps(_mm_mul_ps(e2x, qx), _mm_mul_ps(e2y, qy)),
                _mm_mul_ps(e2z, qz),
            ),
            sign,
        );
        let ok_t = _mm_and_ps(
            _mm_cmpge_ps(t_num, _mm_mul_ps(abs_det, _mm_set1_ps(t_min))),
            _mm_cmple_ps(t_num, _mm_mul_ps(abs_det, _mm_set1_ps(t_max))),
        );
        _mm_movemask_ps(_mm_and_ps(ok_uv, ok_t)) != 0
    }
}

#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
#[inline(always)]
pub(crate) fn tri4_any_hit(
    pkt: &TriPacket4,
    orig: [f32; 3],
    dir: [f32; 3],
    t_min: f32,
    t_max: f32,
) -> bool {
    for i in 0..pkt.lane_count as usize {
        let hx = dir[1] * pkt.e2z[i] - dir[2] * pkt.e2y[i];
        let hy = dir[2] * pkt.e2x[i] - dir[0] * pkt.e2z[i];
        let hz = dir[0] * pkt.e2y[i] - dir[1] * pkt.e2x[i];
        let det = pkt.e1x[i] * hx + pkt.e1y[i] * hy + pkt.e1z[i] * hz;
        if det.abs() <= 1e-20 {
            continue;
        }
        let inv = 1.0 / det;
        let sx = orig[0] - pkt.v0x[i];
        let sy = orig[1] - pkt.v0y[i];
        let sz = orig[2] - pkt.v0z[i];
        let u = (sx * hx + sy * hy + sz * hz) * inv;
        if u < -1e-6 || u > 1.0 + 1e-6 {
            continue;
        }
        let qx = sy * pkt.e1z[i] - sz * pkt.e1y[i];
        let qy = sz * pkt.e1x[i] - sx * pkt.e1z[i];
        let qz = sx * pkt.e1y[i] - sy * pkt.e1x[i];
        let v = (dir[0] * qx + dir[1] * qy + dir[2] * qz) * inv;
        if v < -1e-6 || u + v > 1.0 + 1e-6 {
            continue;
        }
        let t = (pkt.e2x[i] * qx + pkt.e2y[i] * qy + pkt.e2z[i] * qz) * inv;
        if t >= t_min && t <= t_max {
            return true;
        }
    }
    false
}

/// Division-free 4-wide SIMD Möller–Trumbore closest-hit test (`ray_hit_bary`).
/// Divides ONLY when at least one lane hits within `[t_min, best_t]`, directly updating
/// `(best_t, best_slot, best_u, best_v, hit_found)` with zero tuple return overhead.
#[cfg(target_arch = "aarch64")]
#[inline(always)]
pub(crate) fn tri4_closest_hit(
    pkt: &TriPacket4,
    orig: [f32; 3],
    dir: [f32; 3],
    t_min: f32,
    best_t: &mut f32,
    best_slot: &mut usize,
    best_u: &mut f32,
    best_v: &mut f32,
    hit_found: &mut bool,
) {
    use std::arch::aarch64::*;
    unsafe {
        let dx = vdupq_n_f32(dir[0]);
        let dy = vdupq_n_f32(dir[1]);
        let dz = vdupq_n_f32(dir[2]);

        let e1x = vld1q_f32(pkt.e1x.as_ptr());
        let e1y = vld1q_f32(pkt.e1y.as_ptr());
        let e1z = vld1q_f32(pkt.e1z.as_ptr());
        let e2x = vld1q_f32(pkt.e2x.as_ptr());
        let e2y = vld1q_f32(pkt.e2y.as_ptr());
        let e2z = vld1q_f32(pkt.e2z.as_ptr());

        let hx = vfmsq_f32(vmulq_f32(dy, e2z), dz, e2y);
        let hy = vfmsq_f32(vmulq_f32(dz, e2x), dx, e2z);
        let hz = vfmsq_f32(vmulq_f32(dx, e2y), dy, e2x);

        let det = vfmaq_f32(vfmaq_f32(vmulq_f32(e1x, hx), e1y, hy), e1z, hz);
        let sign = vandq_u32(vreinterpretq_u32_f32(det), vdupq_n_u32(0x8000_0000));
        let abs_det = vreinterpretq_f32_u32(veorq_u32(vreinterpretq_u32_f32(det), sign));
        let valid_det = vcgtq_f32(abs_det, vdupq_n_f32(1e-20));

        let sx = vsubq_f32(vdupq_n_f32(orig[0]), vld1q_f32(pkt.v0x.as_ptr()));
        let sy = vsubq_f32(vdupq_n_f32(orig[1]), vld1q_f32(pkt.v0y.as_ptr()));
        let sz = vsubq_f32(vdupq_n_f32(orig[2]), vld1q_f32(pkt.v0z.as_ptr()));

        let u_num = vreinterpretq_f32_u32(veorq_u32(
            vreinterpretq_u32_f32(vfmaq_f32(vfmaq_f32(vmulq_f32(sx, hx), sy, hy), sz, hz)),
            sign,
        ));
        let eps_d = vmulq_f32(abs_det, vdupq_n_f32(1e-6));
        let u_lo = vnegq_f32(eps_d);
        let u_hi = vaddq_f32(abs_det, eps_d);
        let ok_u = vandq_u32(
            valid_det,
            vandq_u32(vcgeq_f32(u_num, u_lo), vcleq_f32(u_num, u_hi)),
        );
        if vmaxvq_u32(ok_u) == 0 {
            return;
        }

        let qx = vfmsq_f32(vmulq_f32(sy, e1z), sz, e1y);
        let qy = vfmsq_f32(vmulq_f32(sz, e1x), sx, e1z);
        let qz = vfmsq_f32(vmulq_f32(sx, e1y), sy, e1x);

        let v_num = vreinterpretq_f32_u32(veorq_u32(
            vreinterpretq_u32_f32(vfmaq_f32(vfmaq_f32(vmulq_f32(dx, qx), dy, qy), dz, qz)),
            sign,
        ));
        let ok_uv = vandq_u32(
            ok_u,
            vandq_u32(
                vcgeq_f32(v_num, u_lo),
                vcleq_f32(vaddq_f32(u_num, v_num), u_hi),
            ),
        );
        if vmaxvq_u32(ok_uv) == 0 {
            return;
        }

        let t_num = vreinterpretq_f32_u32(veorq_u32(
            vreinterpretq_u32_f32(vfmaq_f32(vfmaq_f32(vmulq_f32(e2x, qx), e2y, qy), e2z, qz)),
            sign,
        ));
        let ok_t = vandq_u32(
            vcgeq_f32(t_num, vmulq_f32(abs_det, vdupq_n_f32(t_min))),
            vcleq_f32(t_num, vmulq_f32(abs_det, vdupq_n_f32(*best_t))),
        );
        let hit = vandq_u32(ok_uv, ok_t);
        const BITS: [u32; 4] = [1, 2, 4, 8];
        let mut mask = vaddvq_u32(vandq_u32(hit, vld1q_u32(BITS.as_ptr())));
        if mask == 0 {
            return;
        }

        let mut d_arr = [0.0f32; 4];
        let mut t_arr = [0.0f32; 4];
        let mut u_arr = [0.0f32; 4];
        let mut v_arr = [0.0f32; 4];
        vst1q_f32(d_arr.as_mut_ptr(), abs_det);
        vst1q_f32(t_arr.as_mut_ptr(), t_num);
        vst1q_f32(u_arr.as_mut_ptr(), u_num);
        vst1q_f32(v_arr.as_mut_ptr(), v_num);
        while mask != 0 {
            let lane = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let inv = 1.0 / d_arr[lane];
            let ht = t_arr[lane] * inv;
            if ht <= *best_t {
                *best_t = ht;
                *best_slot = pkt.tri_start as usize + lane;
                *best_u = u_arr[lane] * inv;
                *best_v = v_arr[lane] * inv;
                *hit_found = true;
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
pub(crate) fn tri4_closest_hit(
    pkt: &TriPacket4,
    orig: [f32; 3],
    dir: [f32; 3],
    t_min: f32,
    best_t: &mut f32,
    best_slot: &mut usize,
    best_u: &mut f32,
    best_v: &mut f32,
    hit_found: &mut bool,
) {
    use std::arch::x86_64::*;
    unsafe {
        let dx = _mm_set1_ps(dir[0]);
        let dy = _mm_set1_ps(dir[1]);
        let dz = _mm_set1_ps(dir[2]);

        let e1x = _mm_load_ps(pkt.e1x.as_ptr());
        let e1y = _mm_load_ps(pkt.e1y.as_ptr());
        let e1z = _mm_load_ps(pkt.e1z.as_ptr());
        let e2x = _mm_load_ps(pkt.e2x.as_ptr());
        let e2y = _mm_load_ps(pkt.e2y.as_ptr());
        let e2z = _mm_load_ps(pkt.e2z.as_ptr());

        let hx = _mm_sub_ps(_mm_mul_ps(dy, e2z), _mm_mul_ps(dz, e2y));
        let hy = _mm_sub_ps(_mm_mul_ps(dz, e2x), _mm_mul_ps(dx, e2z));
        let hz = _mm_sub_ps(_mm_mul_ps(dx, e2y), _mm_mul_ps(dy, e2x));

        let det = _mm_add_ps(
            _mm_add_ps(_mm_mul_ps(e1x, hx), _mm_mul_ps(e1y, hy)),
            _mm_mul_ps(e1z, hz),
        );
        let sign_bit = _mm_castsi128_ps(_mm_set1_epi32(i32::MIN));
        let sign = _mm_and_ps(det, sign_bit);
        let abs_det = _mm_xor_ps(det, sign);
        let valid_det = _mm_cmpgt_ps(abs_det, _mm_set1_ps(1e-20));

        let sx = _mm_sub_ps(_mm_set1_ps(orig[0]), _mm_load_ps(pkt.v0x.as_ptr()));
        let sy = _mm_sub_ps(_mm_set1_ps(orig[1]), _mm_load_ps(pkt.v0y.as_ptr()));
        let sz = _mm_sub_ps(_mm_set1_ps(orig[2]), _mm_load_ps(pkt.v0z.as_ptr()));

        let u_num = _mm_xor_ps(
            _mm_add_ps(
                _mm_add_ps(_mm_mul_ps(sx, hx), _mm_mul_ps(sy, hy)),
                _mm_mul_ps(sz, hz),
            ),
            sign,
        );
        let eps_d = _mm_mul_ps(abs_det, _mm_set1_ps(1e-6));
        let u_lo = _mm_sub_ps(_mm_setzero_ps(), eps_d);
        let u_hi = _mm_add_ps(abs_det, eps_d);
        let ok_u = _mm_and_ps(
            valid_det,
            _mm_and_ps(_mm_cmpge_ps(u_num, u_lo), _mm_cmple_ps(u_num, u_hi)),
        );
        if _mm_movemask_ps(ok_u) == 0 {
            return;
        }

        let qx = _mm_sub_ps(_mm_mul_ps(sy, e1z), _mm_mul_ps(sz, e1y));
        let qy = _mm_sub_ps(_mm_mul_ps(sz, e1x), _mm_mul_ps(sx, e1z));
        let qz = _mm_sub_ps(_mm_mul_ps(sx, e1y), _mm_mul_ps(sy, e1x));

        let v_num = _mm_xor_ps(
            _mm_add_ps(
                _mm_add_ps(_mm_mul_ps(dx, qx), _mm_mul_ps(dy, qy)),
                _mm_mul_ps(dz, qz),
            ),
            sign,
        );
        let ok_uv = _mm_and_ps(
            ok_u,
            _mm_and_ps(
                _mm_cmpge_ps(v_num, u_lo),
                _mm_cmple_ps(_mm_add_ps(u_num, v_num), u_hi),
            ),
        );
        if _mm_movemask_ps(ok_uv) == 0 {
            return;
        }

        let t_num = _mm_xor_ps(
            _mm_add_ps(
                _mm_add_ps(_mm_mul_ps(e2x, qx), _mm_mul_ps(e2y, qy)),
                _mm_mul_ps(e2z, qz),
            ),
            sign,
        );
        let ok_t = _mm_and_ps(
            _mm_cmpge_ps(t_num, _mm_mul_ps(abs_det, _mm_set1_ps(t_min))),
            _mm_cmple_ps(t_num, _mm_mul_ps(abs_det, _mm_set1_ps(*best_t))),
        );
        let mut mask = _mm_movemask_ps(_mm_and_ps(ok_uv, ok_t)) as u32;
        if mask == 0 {
            return;
        }

        let mut d_arr = [0.0f32; 4];
        let mut t_arr = [0.0f32; 4];
        let mut u_arr = [0.0f32; 4];
        let mut v_arr = [0.0f32; 4];
        _mm_storeu_ps(d_arr.as_mut_ptr(), abs_det);
        _mm_storeu_ps(t_arr.as_mut_ptr(), t_num);
        _mm_storeu_ps(u_arr.as_mut_ptr(), u_num);
        _mm_storeu_ps(v_arr.as_mut_ptr(), v_num);
        while mask != 0 {
            let lane = mask.trailing_zeros() as usize;
            mask &= mask - 1;
            let inv = 1.0 / d_arr[lane];
            let ht = t_arr[lane] * inv;
            if ht <= *best_t {
                *best_t = ht;
                *best_slot = pkt.tri_start as usize + lane;
                *best_u = u_arr[lane] * inv;
                *best_v = v_arr[lane] * inv;
                *hit_found = true;
            }
        }
    }
}

#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
#[inline(always)]
pub(crate) fn tri4_closest_hit(
    pkt: &TriPacket4,
    orig: [f32; 3],
    dir: [f32; 3],
    t_min: f32,
    best_t: &mut f32,
    best_slot: &mut usize,
    best_u: &mut f32,
    best_v: &mut f32,
    hit_found: &mut bool,
) {
    for i in 0..pkt.lane_count as usize {
        let hx = dir[1] * pkt.e2z[i] - dir[2] * pkt.e2y[i];
        let hy = dir[2] * pkt.e2x[i] - dir[0] * pkt.e2z[i];
        let hz = dir[0] * pkt.e2y[i] - dir[1] * pkt.e2x[i];
        let det = pkt.e1x[i] * hx + pkt.e1y[i] * hy + pkt.e1z[i] * hz;
        if det.abs() <= 1e-20 {
            continue;
        }
        let inv = 1.0 / det;
        let sx = orig[0] - pkt.v0x[i];
        let sy = orig[1] - pkt.v0y[i];
        let sz = orig[2] - pkt.v0z[i];
        let u = (sx * hx + sy * hy + sz * hz) * inv;
        if u < -1e-6 || u > 1.0 + 1e-6 {
            continue;
        }
        let qx = sy * pkt.e1z[i] - sz * pkt.e1y[i];
        let qy = sz * pkt.e1x[i] - sx * pkt.e1z[i];
        let qz = sx * pkt.e1y[i] - sy * pkt.e1x[i];
        let v = (dir[0] * qx + dir[1] * qy + dir[2] * qz) * inv;
        if v < -1e-6 || u + v > 1.0 + 1e-6 {
            continue;
        }
        let t = (pkt.e2x[i] * qx + pkt.e2y[i] * qy + pkt.e2z[i] * qz) * inv;
        if t >= t_min && t <= *best_t {
            *best_t = t;
            *best_slot = pkt.tri_start as usize + i;
            *best_u = u;
            *best_v = v;
            *hit_found = true;
        }
    }
}
