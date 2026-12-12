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

/// Total stretch energy of a chart (sum of `face_stretch` over triangles).
pub(crate) fn chart_stretch(pos: &[[f64; 3]], uv: &[[f64; 2]], tris: &[[usize; 3]]) -> f64 {
    tris.iter().map(|&t| face_stretch(pos, uv, t)).sum()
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
