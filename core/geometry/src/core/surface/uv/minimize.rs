//! Blender minimize-stretch polish (`p_chart_stretch_minimize`, kernel K-MAT1).
//!
//! Per-vertex stochastic descent exactly as Blender's
//! `source/blender/geometry/intern/uv_parametrizer.cc` at pin
//! `065ab41f…`: face stretch is the Sander-tensor magnitude
//! `T = sqrt(0.5 * (|dP/du|^2 + |dP/dv|^2))` over the parameterization
//! derivatives, flipped faces take the `1e8 * (1 + sum uv edge lengths)`
//! penalty (with gradient to unflip), each free vertex probes a random
//! direction of length `trusted_radius = mean incident UV edge length / 2`
//! and binary-searches 20 steps (`P_STRETCH_ITER`) for the lowest-stretch
//! position, reverting when no improvement was found. Pinned vertices are
//! skipped. The only deviation is the RNG stream (splitmix64 here vs BLi
//! RNG upstream) — the algorithm is seed-deterministic.

use crate::mesh::PolyMesh;

fn uv_area_signed(uv: &[[f64; 2]], t: [usize; 3]) -> f64 {
    let (a, b, c) = (uv[t[0]], uv[t[1]], uv[t[2]]);
    0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]))
}

fn uv_edge_len(uv: &[[f64; 2]], a: usize, b: usize) -> f64 {
    (uv[a][0] - uv[b][0]).hypot(uv[a][1] - uv[b][1])
}

/// Blender `p_face_stretch` for one triangle (positions + UVs in chart space).
pub(crate) fn face_stretch(pos: &[[f64; 3]], uv: &[[f64; 2]], t: [usize; 3]) -> f64 {
    let area = uv_area_signed(uv, t);
    if area <= 0.0 {
        let sum_edges =
            uv_edge_len(uv, t[0], t[1]) + uv_edge_len(uv, t[1], t[2]) + uv_edge_len(uv, t[2], t[0]);
        return 1e8 * (1.0 + sum_edges);
    }
    let w = 1.0 / (2.0 * area);
    // dP/du and dP/dv from the affine parameterization (Blender Ps/Pt).
    let mut ps = [0.0f64; 3];
    let mut pt = [0.0f64; 3];
    for (i, &vi) in t.iter().enumerate() {
        let [u1, v1] = uv[t[(i + 1) % 3]];
        let [u2, v2] = uv[t[(i + 2) % 3]];
        let co = pos[vi];
        ps = [
            ps[0] + co[0] * (v1 - v2) * w,
            ps[1] + co[1] * (v1 - v2) * w,
            ps[2] + co[2] * (v1 - v2) * w,
        ];
        pt = [
            pt[0] + co[0] * (u2 - u1) * w,
            pt[1] + co[1] * (u2 - u1) * w,
            pt[2] + co[2] * (u2 - u1) * w,
        ];
    }
    let a = ps.iter().map(|x| x * x).sum::<f64>();
    let c = pt.iter().map(|x| x * x).sum::<f64>();
    (0.5 * (a + c)).sqrt()
}

struct SplitMix(u64);

impl SplitMix {
    fn next_f64(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        (z >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// One Blender `p_chart_stretch_minimize` pass over a chart. `pinned` is a
/// per-local-vertex mask; pinned vertices never move.
#[allow(clippy::too_many_arguments)]
pub(crate) fn minimize_stretch_chart(
    mesh: &PolyMesh,
    local_to_global: &[usize],
    tris: &[[usize; 3]],
    uvs: &mut [[f64; 2]],
    pinned: &[bool],
    seed: u64,
) {
    let nv = uvs.len();
    if nv < 3 || tris.is_empty() {
        return;
    }
    let pos: Vec<[f64; 3]> = local_to_global.iter().map(|&g| mesh.verts[g].to_array()).collect();
    // Incident triangles per local vertex (Blender wheel edges).
    let mut incident: Vec<Vec<usize>> = vec![Vec::new(); nv];
    for (ti, t) in tris.iter().enumerate() {
        for &v in t {
            incident[v].push(ti);
        }
    }
    let vertex_stretch = |uv: &[[f64; 2]], v: usize| -> f64 {
        incident[v].iter().map(|&ti| face_stretch(&pos, uv, tris[ti])).sum()
    };
    let mut rng = SplitMix(seed ^ 0x5EED_u64.wrapping_mul(nv as u64 + 1));
    const P_STRETCH_ITER: usize = 20;
    for v in 0..nv {
        if pinned.get(v).copied().unwrap_or(false) || incident[v].is_empty() {
            continue;
        }
        let orig_stretch = vertex_stretch(uvs, v);
        let orig_uv = uvs[v];
        // trusted_radius = mean incident UV edge length / 2 (adjacency via tris).
        let mut trusted = 0.0f64;
        let mut nedges = 0usize;
        for &ti in &incident[v] {
            for &w in &tris[ti] {
                if w != v {
                    trusted += uv_edge_len(uvs, v, w);
                    nedges += 1;
                }
            }
        }
        if nedges == 0 {
            continue;
        }
        trusted /= 2.0 * nedges as f64;
        if trusted <= 0.0 || !trusted.is_finite() {
            continue;
        }
        let angle = rng.next_f64() * 2.0 * std::f64::consts::PI;
        let dir = [trusted * angle.cos(), trusted * angle.sin()];

        let mut low = 0.0f64;
        let mut stretch_low = orig_stretch;
        uvs[v] = [orig_uv[0] + dir[0], orig_uv[1] + dir[1]];
        let mut high = 1.0f64;
        let mut stretch_high = vertex_stretch(uvs, v);
        let mut stretch = stretch_high;
        for _ in 0..P_STRETCH_ITER {
            let mid = 0.5 * (low + high);
            uvs[v] = [orig_uv[0] + mid * dir[0], orig_uv[1] + mid * dir[1]];
            stretch = vertex_stretch(uvs, v);
            if stretch_low < stretch_high {
                high = mid;
                stretch_high = stretch;
            } else {
                low = mid;
                stretch_low = stretch;
            }
        }
        if stretch >= orig_stretch {
            uvs[v] = orig_uv;
        }
    }
}

/// Scalable Locally Injective Mappings (SLIM, Rabinovich et al. 2017) solver
/// minimizing symmetric Dirichlet energy `(s1^2 + 1/s1^2 + s2^2 + 1/s2^2)`
/// via reweighted ARAP steps + flip-safe backtracking line search (`E15`).
pub(crate) fn minimize_stretch_slim_chart(
    mesh: &PolyMesh,
    local_to_global: &[usize],
    tris: &[[usize; 3]],
    uvs: &mut [[f64; 2]],
    pinned: &[bool],
    iters: u32,
) {
    let nv = uvs.len();
    if nv < 3 || tris.is_empty() || iters == 0 {
        return;
    }
    let pos: Vec<[f64; 3]> = local_to_global
        .iter()
        .map(|&g| mesh.verts[g].to_array())
        .collect();
    struct RestTri {
        v: [usize; 3],
        r1: [f64; 2],
        r2: [f64; 2],
        dm_inv: [f64; 4],
        area: f64,
    }
    let mut rest_tris = Vec::with_capacity(tris.len());
    let mut init_area_2d = 0.0f64;
    let mut rest_area_3d = 0.0f64;
    for &t in tris {
        let p0 = crate::math::Vec3::from_array(pos[t[0]]);
        let p1 = crate::math::Vec3::from_array(pos[t[1]]);
        let p2 = crate::math::Vec3::from_array(pos[t[2]]);
        let e1 = p1 - p0;
        let e2 = p2 - p0;
        let n = e1.cross(e2);
        let a2 = n.len();
        if a2 < 1e-18 {
            continue;
        }
        let area = 0.5 * a2;
        let u_axis = e1.normalized();
        let v_axis = (n / a2).cross(u_axis);
        let r1 = [e1.dot(u_axis), 0.0];
        let r2 = [e2.dot(u_axis), e2.dot(v_axis)];
        let det = r1[0] * r2[1] - r1[1] * r2[0];
        if det.abs() < 1e-18 {
            continue;
        }
        let inv_d = 1.0 / det;
        let dm_inv = [
            r2[1] * inv_d,
            -r2[0] * inv_d,
            -r1[1] * inv_d,
            r1[0] * inv_d,
        ];
        init_area_2d += uv_area_signed(uvs, t).max(0.0);
        rest_area_3d += area;
        if uv_area_signed(uvs, t) <= 1e-14 {
            return;
        }
        rest_tris.push(RestTri {
            v: t,
            r1,
            r2,
            dm_inv,
            area,
        });
    }
    if rest_tris.is_empty() || init_area_2d <= 1e-18 || rest_area_3d <= 1e-18 {
        return;
    }
    let area_scale = (rest_area_3d / init_area_2d).sqrt();
    let inv_scale = 1.0 / area_scale;
    let mut work: Vec<[f64; 2]> = uvs
        .iter()
        .map(|&[u, v]| [u * area_scale, v * area_scale])
        .collect();

    let mut fixed = pinned.to_vec();
    if !fixed.iter().any(|&p| p) {
        fixed[0] = true;
    }

    let sym_dirichlet = |w_uvs: &[[f64; 2]]| -> Option<f64> {
        let mut e = 0.0f64;
        for rt in &rest_tris {
            let [u0, u1, u2] = [w_uvs[rt.v[0]], w_uvs[rt.v[1]], w_uvs[rt.v[2]]];
            let d1 = [u1[0] - u0[0], u1[1] - u0[1]];
            let d2 = [u2[0] - u0[0], u2[1] - u0[1]];
            let j00 = d1[0] * rt.dm_inv[0] + d2[0] * rt.dm_inv[2];
            let j01 = d1[0] * rt.dm_inv[1] + d2[0] * rt.dm_inv[3];
            let j10 = d1[1] * rt.dm_inv[0] + d2[1] * rt.dm_inv[2];
            let j11 = d1[1] * rt.dm_inv[1] + d2[1] * rt.dm_inv[3];
            let det = j00 * j11 - j01 * j10;
            if det <= 1e-12 || !det.is_finite() {
                return None;
            }
            let frob2 = j00 * j00 + j01 * j01 + j10 * j10 + j11 * j11;
            let inv_frob2 = frob2 / (det * det);
            e += rt.area * (frob2 + inv_frob2);
        }
        Some(e)
    };

    let Some(mut cur_energy) = sym_dirichlet(&work) else {
        return;
    };

    for _ in 0..iters.min(24) {
        let mut adj: Vec<std::collections::HashMap<usize, f64>> =
            vec![std::collections::HashMap::new(); nv];
        let mut diag = vec![0.0f64; nv];
        let mut rhs_u = vec![0.0f64; nv];
        let mut rhs_v = vec![0.0f64; nv];

        for rt in &rest_tris {
            let [u0, u1, u2] = [work[rt.v[0]], work[rt.v[1]], work[rt.v[2]]];
            let d1 = [u1[0] - u0[0], u1[1] - u0[1]];
            let d2 = [u2[0] - u0[0], u2[1] - u0[1]];
            let j00 = d1[0] * rt.dm_inv[0] + d2[0] * rt.dm_inv[2];
            let j01 = d1[0] * rt.dm_inv[1] + d2[0] * rt.dm_inv[3];
            let j10 = d1[1] * rt.dm_inv[0] + d2[1] * rt.dm_inv[2];
            let j11 = d1[1] * rt.dm_inv[1] + d2[1] * rt.dm_inv[3];

            let rc = j00 + j11;
            let rs = j10 - j01;
            let rlen = (rc * rc + rs * rs).sqrt().max(1e-12);
            let c = rc / rlen;
            let s = rs / rlen;
            let r_mat = [[c, -s], [s, c]];

            let det = (j00 * j11 - j01 * j10).max(1e-8);
            let frob2 = j00 * j00 + j01 * j01 + j10 * j10 + j11 * j11;
            let w_t = rt.area * (1.0 + 1.0 / (det * det)).clamp(1.0, 1e4) * (1.0 + 0.05 * frob2);

            let rr = [rt.r1, rt.r2];
            let verts = rt.v;
            let target1 = [
                r_mat[0][0] * rr[0][0] + r_mat[0][1] * rr[0][1],
                r_mat[1][0] * rr[0][0] + r_mat[1][1] * rr[0][1],
            ];
            let target2 = [
                r_mat[0][0] * rr[1][0] + r_mat[0][1] * rr[1][1],
                r_mat[1][0] * rr[1][0] + r_mat[1][1] * rr[1][1],
            ];
            let edge12 = [rr[1][0] - rr[0][0], rr[1][1] - rr[0][1]];
            let target12 = [
                r_mat[0][0] * edge12[0] + r_mat[0][1] * edge12[1],
                r_mat[1][0] * edge12[0] + r_mat[1][1] * edge12[1],
            ];
            let pairs = [
                (verts[0], verts[1], target1),
                (verts[0], verts[2], target2),
                (verts[1], verts[2], target12),
            ];
            for (a, b, tgt) in pairs {
                let w = w_t;
                if !fixed[a] {
                    diag[a] += w;
                    if fixed[b] {
                        rhs_u[a] += w * (work[b][0] - tgt[0]);
                        rhs_v[a] += w * (work[b][1] - tgt[1]);
                    } else {
                        *adj[a].entry(b).or_insert(0.0) -= w;
                        rhs_u[a] -= w * tgt[0];
                        rhs_v[a] -= w * tgt[1];
                    }
                }
                if !fixed[b] {
                    diag[b] += w;
                    if fixed[a] {
                        rhs_u[b] += w * (work[a][0] + tgt[0]);
                        rhs_v[b] += w * (work[a][1] + tgt[1]);
                    } else {
                        *adj[b].entry(a).or_insert(0.0) -= w;
                        rhs_u[b] += w * tgt[0];
                        rhs_v[b] += w * tgt[1];
                    }
                }
            }
        }

        let mut target = work.clone();
        for _gs in 0..28 {
            for vi in 0..nv {
                if fixed[vi] || diag[vi] <= 1e-18 {
                    continue;
                }
                let mut su = rhs_u[vi];
                let mut sv = rhs_v[vi];
                for (&nb, &coeff) in &adj[vi] {
                    su -= coeff * target[nb][0];
                    sv -= coeff * target[nb][1];
                }
                target[vi][0] = su / diag[vi];
                target[vi][1] = sv / diag[vi];
            }
        }

        let mut step = 1.0f64;
        let mut accepted = false;
        for _ls in 0..12 {
            let mut cand = work.clone();
            for vi in 0..nv {
                if !fixed[vi] {
                    cand[vi][0] += step * (target[vi][0] - work[vi][0]);
                    cand[vi][1] += step * (target[vi][1] - work[vi][1]);
                }
            }
            if let Some(new_e) = sym_dirichlet(&cand) {
                if new_e <= cur_energy + 1e-9 {
                    let improved = cur_energy - new_e > 1e-8 * cur_energy.max(1.0);
                    work = cand;
                    cur_energy = new_e;
                    accepted = improved;
                    break;
                }
            }
            step *= 0.5;
        }
        if !accepted {
            break;
        }
    }

    for (dst, src) in uvs.iter_mut().zip(work.iter()) {
        dst[0] = src[0] * inv_scale;
        dst[1] = src[1] * inv_scale;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tri_pos_uv(scale: f64, uvs: &[[f64; 2]]) -> Vec<[f64; 3]> {
        uvs.iter().map(|&[u, v]| [u * scale, v * scale, 0.0]).collect()
    }

    #[test]
    fn kmot_mat1_face_stretch_identity_and_flip_penalty() {
        // Isometric parameterization (uv == xy): derivatives are unit axes,
        // T = sqrt(0.5*(1+1)) = 1 exactly (Blender oracle value).
        let uv = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        let pos = tri_pos_uv(1.0, &uv);
        let t = face_stretch(&pos, &uv, [0, 1, 2]);
        assert!((t - 1.0).abs() < 1e-12, "identity stretch must be 1, got {t}");
        // Uniform 2x scale in 3D at same UV: derivatives double -> T = 2.
        let pos2 = tri_pos_uv(2.0, &uv);
        let t2 = face_stretch(&pos2, &uv, [0, 1, 2]);
        assert!((t2 - 2.0).abs() < 1e-12, "scaled stretch must be 2, got {t2}");
        // Flipped winding: Blender penalty 1e8 * (1 + edge sum).
        let flipped = [[0.0, 0.0], [0.0, 1.0], [1.0, 0.0]];
        let t3 = face_stretch(&pos, &flipped, [0, 1, 2]);
        assert!(t3 > 1e8, "flipped face must take the big penalty, got {t3}");
    }
}
