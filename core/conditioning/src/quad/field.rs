//! 4-RoSy cross-field computation (crease-locked, parallel-transport diffusion).
use crate::math::Vec3;
use crate::mesh::Mesh;

use super::types::uv_dist_sq;

// ============================================================================
// Field-Aligned Quad Retopology (`retopo=true`, `all_quads=true`)
// ============================================================================

#[inline]
pub(crate) fn edge_key_u64(u: usize, v: usize) -> u64 {
    let (lo, hi) = if u < v {
        (u as u64, v as u64)
    } else {
        (v as u64, u as u64)
    };
    (lo << 32) | hi
}

/// Compute per-vertex orthonormal 4-RoSy cross-field `(u, v)` in each vertex's tangent plane.
/// Sharp creases (`dihedral > crease_deg`), boundary edges, material/part seams, and UV seams
/// act as hard tangent constraints; unconstrained vertices are seeded via Taubin's discrete
/// curvature tensor and smoothed with 8 iterations of parallel-transport 4-RoSy diffusion.
pub(crate) fn compute_cross_field(mesh: &Mesh, crease_deg: f64, preserve_uvs: bool) -> Vec<(Vec3, Vec3)> {
    let nv = mesh.verts.len();
    if nv == 0 {
        return Vec::new();
    }

    // 1) Smooth area-weighted vertex normals & face normals
    let mut v_norms = vec![Vec3::ZERO; nv];
    let mut f_norms = Vec::with_capacity(mesh.tris.len());
    for &t in &mesh.tris {
        let cr = (mesh.verts[t[1]] - mesh.verts[t[0]]).cross(mesh.verts[t[2]] - mesh.verts[t[0]]);
        v_norms[t[0]] = v_norms[t[0]] + cr;
        v_norms[t[1]] = v_norms[t[1]] + cr;
        v_norms[t[2]] = v_norms[t[2]] + cr;
        f_norms.push(if cr.len_sq() > 1e-18 {
            cr.norm()
        } else {
            Vec3::new(0.0, 0.0, 1.0)
        });
    }
    for n in &mut v_norms {
        *n = if n.len_sq() > 1e-18 {
            n.norm()
        } else {
            Vec3::new(0.0, 0.0, 1.0)
        };
    }

    // 2) Build undirected edge adjacency & detect hard feature/seam/boundary constraints
    let has_uvs = preserve_uvs && mesh.has_uvs();
    let has_mats = mesh.has_materials();
    let has_parts = mesh.has_parts();
    let cos_crease = crease_deg.clamp(5.0, 89.0).to_radians().cos();

    let mut edge_tris: Vec<(u64, usize)> = Vec::with_capacity(mesh.tris.len() * 3);
    for (ti, &t) in mesh.tris.iter().enumerate() {
        edge_tris.push((edge_key_u64(t[0], t[1]), ti));
        edge_tris.push((edge_key_u64(t[1], t[2]), ti));
        edge_tris.push((edge_key_u64(t[2], t[0]), ti));
    }
    edge_tris.sort_unstable_by_key(|&(k, _)| k);

    let mut locked_dir: Vec<Vec3> = vec![Vec3::ZERO; nv];
    let mut locked_cnt: Vec<u32> = vec![0; nv];
    let mut v_nbrs: Vec<Vec<usize>> = vec![Vec::new(); nv];

    // Curvature tensor accumulation in local tangent basis (t1, t2): [m00, m01, m11]
    let mut basis_t1 = Vec::with_capacity(nv);
    let mut basis_t2 = Vec::with_capacity(nv);
    for &n in &v_norms {
        let up = if n.z.abs() < 0.9 {
            Vec3::new(0.0, 0.0, 1.0)
        } else {
            Vec3::new(1.0, 0.0, 0.0)
        };
        let t1 = up.cross(n).norm();
        let t2 = n.cross(t1).norm();
        basis_t1.push(t1);
        basis_t2.push(t2);
    }
    let mut curv_m = vec![[0.0_f64; 3]; nv];

    let mut idx = 0usize;
    while idx < edge_tris.len() {
        let k = edge_tris[idx].0;
        let mut j = idx + 1;
        while j < edge_tris.len() && edge_tris[j].0 == k {
            j += 1;
        }
        let u = (k >> 32) as usize;
        let v = (k & 0xFFFF_FFFF) as usize;
        v_nbrs[u].push(v);
        v_nbrs[v].push(u);

        let e_vec = mesh.verts[v] - mesh.verts[u];
        let e_len2 = e_vec.len_sq();
        if e_len2 > 1e-16 {
            let e_len = e_len2.sqrt();
            let e_dir = e_vec / e_len;

            // Check if boundary, crease, material/part seam, or UV seam
            let is_feature = if j - idx != 2 {
                true
            } else {
                let t0 = edge_tris[idx].1;
                let t1 = edge_tris[idx + 1].1;
                let sharp = f_norms[t0].dot(f_norms[t1]) < cos_crease;
                let mat_seam = has_mats && mesh.tri_mat[t0] != mesh.tri_mat[t1];
                let part_seam = has_parts && mesh.tri_part[t0] != mesh.tri_part[t1];
                let uv_seam = if has_uvs {
                    is_uv_seam_edge(mesh, t0, t1, u, v)
                } else {
                    false
                };
                sharp || mat_seam || part_seam || uv_seam
            };

            if is_feature {
                for &vi in &[u, v] {
                    let n = v_norms[vi];
                    let proj = e_dir - n * n.dot(e_dir);
                    if proj.len_sq() > 1e-12 {
                        let d = proj.norm();
                        // Align sign with existing accumulated feature tangent (4-RoSy mod 90°)
                        let acc = if locked_cnt[vi] == 0 {
                            d
                        } else {
                            let ref_d = locked_dir[vi].norm();
                            let ref_p = n.cross(ref_d);
                            best_rosy4_rep(d, ref_d, ref_p)
                        };
                        locked_dir[vi] = locked_dir[vi] + acc;
                        locked_cnt[vi] += 1;
                    }
                }
            }

            // Taubin directional curvature estimate at endpoints
            for &(vi, vj) in &[(u, v), (v, u)] {
                let n = v_norms[vi];
                let ev = mesh.verts[vj] - mesh.verts[vi];
                let kappa = 2.0 * n.dot(ev) / e_len2;
                let t_proj = ev - n * n.dot(ev);
                if t_proj.len_sq() > 1e-14 {
                    let td = t_proj.norm();
                    let cx = td.dot(basis_t1[vi]);
                    let cy = td.dot(basis_t2[vi]);
                    let w = kappa.abs();
                    curv_m[vi][0] += w * cx * cx;
                    curv_m[vi][1] += w * cx * cy;
                    curv_m[vi][2] += w * cy * cy;
                }
            }
        }
        idx = j;
    }

    // 3) Initialize cross-field direction `u_dir[v]` in tangent plane
    let mut u_dir = Vec::with_capacity(nv);
    let mut is_locked = vec![false; nv];
    for vi in 0..nv {
        let n = v_norms[vi];
        if locked_cnt[vi] > 0 {
            let p = locked_dir[vi] - n * n.dot(locked_dir[vi]);
            if p.len_sq() > 1e-12 {
                u_dir.push(p.norm());
                is_locked[vi] = true;
                continue;
            }
        }
        // Principal eigenvector of 2x2 symmetric curvature tensor [a, b; b, c]
        let [a, b, c] = curv_m[vi];
        let diff = a - c;
        let disc = (diff * diff + 4.0 * b * b).sqrt();
        let dir = if disc > 1e-10 {
            let theta = 0.5 * (2.0 * b).atan2(diff);
            (basis_t1[vi] * theta.cos() + basis_t2[vi] * theta.sin()).norm()
        } else {
            basis_t1[vi]
        };
        u_dir.push(dir);
    }

    // 4) 8 iterations of parallel-transport 4-RoSy field smoothing (Instant Meshes style)
    let mut next_u = u_dir.clone();
    for _ in 0..8 {
        for vi in 0..nv {
            if is_locked[vi] || v_nbrs[vi].is_empty() {
                continue;
            }
            let n = v_norms[vi];
            let cur_u = u_dir[vi];
            let cur_v = n.cross(cur_u);
            let mut sum = cur_u * 0.5;
            for &nb in &v_nbrs[vi] {
                let nb_proj = u_dir[nb] - n * n.dot(u_dir[nb]);
                if nb_proj.len_sq() > 1e-12 {
                    let d = nb_proj.norm();
                    let w = if is_locked[nb] { 2.0 } else { 1.0 };
                    sum = sum + best_rosy4_rep(d, cur_u, cur_v) * w;
                }
            }
            let proj = sum - n * n.dot(sum);
            if proj.len_sq() > 1e-12 {
                next_u[vi] = proj.norm();
            }
        }
        std::mem::swap(&mut u_dir, &mut next_u);
    }

    u_dir
        .into_iter()
        .enumerate()
        .map(|(vi, u)| {
            let v = v_norms[vi].cross(u).norm();
            (u, v)
        })
        .collect()
}

#[inline]
pub(crate) fn best_rosy4_rep(d: Vec3, ref_u: Vec3, ref_v: Vec3) -> Vec3 {
    let du = d.dot(ref_u);
    let dv = d.dot(ref_v);
    if du.abs() >= dv.abs() {
        if du >= 0.0 {
            d
        } else {
            d * -1.0
        }
    } else {
        // Rotate d by ±90° in tangent plane around `ref_u x ref_v` so it aligns with `ref_u`
        let n = ref_u.cross(ref_v);
        let rot90 = n.cross(d);
        if rot90.dot(ref_u) >= 0.0 {
            rot90
        } else {
            rot90 * -1.0
        }
    }
}

pub(crate) fn is_uv_seam_edge(mesh: &Mesh, t0: usize, t1: usize, u: usize, v: usize) -> bool {
    let tri0 = mesh.tris[t0];
    let tri1 = mesh.tris[t1];
    let p0u = tri0.iter().position(|&x| x == u);
    let p0v = tri0.iter().position(|&x| x == v);
    let p1u = tri1.iter().position(|&x| x == u);
    let p1v = tri1.iter().position(|&x| x == v);
    match (p0u, p0v, p1u, p1v) {
        (Some(iu0), Some(iv0), Some(iu1), Some(iv1)) => {
            uv_dist_sq(mesh.uvs[t0][iu0], mesh.uvs[t1][iu1]) > 1e-8
                || uv_dist_sq(mesh.uvs[t0][iv0], mesh.uvs[t1][iv1]) > 1e-8
        }
        _ => true,
    }
}
