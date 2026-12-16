//! Direct Forma Core PolyMesh Binding & Dual Quaternion Skinning (DQS) / LBS (`skinning.rs`).
//!
//! Binds any `geometry::core::PolyMesh` to any arbitrary `RigSkeleton` (humanoid, creature,
//! vehicle, mech) and evaluates volume-preserving Dual Quaternion Skinning (DQS) or LBS.

use crate::core::skeleton::{BoneWorldPose, RigBone, RigSkeleton};
use geometry::core::PolyMesh;
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Up to 4 normalized bone influences per vertex.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct VertexWeights {
    pub bones: [usize; 4],
    pub weights: [f32; 4],
}

/// Skinning binding mapping a Forma `PolyMesh` onto a `RigSkeleton`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkinBinding {
    pub part_name: String,
    pub bone_names: Vec<String>,
    pub vertex_weights: Vec<VertexWeights>,
}

/// Shortest Euclidean distance from point `p` to 3D line segment `a..b`.
pub fn point_segment_distance(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 <= 1e-10 {
        return (p - a).length();
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    (p - (a + ab * t)).length()
}

/// Computes normalized top-`max_influences` bone weights (`sum == 1.0`) using
/// inverse-4th-power distance falloff (`1 / max(d, near_floor)^4`) to each segment in rest space.
pub fn compute_inverse_quartic_weights(
    p_rest: Vec3,
    segments: &[(Vec3, Vec3)],
    near_floor: f32,
    faint_weight: f32,
    max_influences: usize,
) -> Vec<(usize, f32)> {
    let floor = near_floor.max(1e-5);
    let mut raw: Vec<(usize, f32)> = segments
        .iter()
        .enumerate()
        .map(|(idx, &(a, b))| {
            let d = point_segment_distance(p_rest, a, b).max(floor);
            let inv2 = 1.0 / (d * d);
            (idx, inv2 * inv2)
        })
        .collect();
    raw.sort_by(|a, b| b.1.total_cmp(&a.1));
    raw.truncate(max_influences.max(1));

    let sum: f32 = raw.iter().map(|i| i.1).sum();
    if sum <= 1e-9 {
        return vec![(0, 1.0)];
    }
    for inf in &mut raw {
        inf.1 /= sum;
    }
    raw.retain(|i| i.1 >= faint_weight);
    let final_sum: f32 = raw.iter().map(|i| i.1).sum();
    if final_sum > 1e-9 {
        for inf in &mut raw {
            inf.1 /= final_sum;
        }
    }
    raw
}

/// Computes normalized top-`max_influences` bone weights with surface-normal orientation
/// attenuation (`Heat` weighting: back-facing bones behind the vertex normal are attenuated).
pub fn compute_heat_auto_weights(
    p_rest: Vec3,
    normal: Vec3,
    segments: &[(Vec3, Vec3)],
    near_floor: f32,
    faint_weight: f32,
    max_influences: usize,
) -> Vec<(usize, f32)> {
    let floor = near_floor.max(1e-5);
    let nrm = normal.normalize_or_zero();
    let mut raw: Vec<(usize, f32)> = segments
        .iter()
        .enumerate()
        .map(|(idx, &(a, b))| {
            let ab = b - a;
            let len2 = ab.length_squared();
            let closest = if len2 <= 1e-10 {
                a
            } else {
                let u = ((p_rest - a).dot(ab) / len2).clamp(0.0, 1.0);
                a + ab * u
            };
            let dist = p_rest.distance(closest);
            let to_surf = (p_rest - closest).normalize_or_zero();
            let seg_dir = ab.normalize_or_zero();
            let radial_dir = (to_surf - seg_dir * to_surf.dot(seg_dir)).normalize_or_zero();
            let cos_align = if radial_dir.length_squared() > 1e-4 && nrm.length_squared() > 1e-4 {
                nrm.dot(radial_dir).clamp(-1.0, 1.0)
            } else {
                1.0
            };
            let facing = (0.5 * (cos_align + 1.001)).max(0.15);
            let eff_d = (dist / facing).max(floor);
            let inv2 = 1.0 / (eff_d * eff_d);
            (idx, inv2 * inv2)
        })
        .collect();
    raw.sort_by(|a, b| b.1.total_cmp(&a.1));
    raw.truncate(max_influences.max(1));

    let sum: f32 = raw.iter().map(|i| i.1).sum();
    if sum <= 1e-9 {
        return vec![(0, 1.0)];
    }
    for inf in &mut raw {
        inf.1 /= sum;
    }
    raw.retain(|i| i.1 >= faint_weight);
    let final_sum: f32 = raw.iter().map(|i| i.1).sum();
    if final_sum > 1e-9 {
        for inf in &mut raw {
            inf.1 /= final_sum;
        }
    }
    raw
}

fn cotan_weight(a: Vec3, b: Vec3, c: Vec3) -> f64 {
    // Blender `cotangent_tri_weight_v3`: cotangent of the angle at vertex a.
    let ab = b - a;
    let ac = c - a;
    let cross_len = ab.cross(ac).length() as f64;
    if cross_len > 1e-12 {
        (ab.dot(ac) as f64) / cross_len
    } else {
        0.0
    }
}

fn lu_factor(a: &mut [f64], n: usize, piv: &mut [usize]) -> Result<(), String> {
    for i in 0..n {
        piv[i] = i;
    }
    for col in 0..n {
        let mut best_row = col;
        let mut best_val = a[col * n + col].abs();
        for r in (col + 1)..n {
            let v = a[r * n + col].abs();
            if v > best_val {
                best_val = v;
                best_row = r;
            }
        }
        if best_val < 1e-14 {
            return Err("[CHECK] bone heat: singular Laplacian system".into());
        }
        if best_row != col {
            for j in 0..n {
                a.swap(col * n + j, best_row * n + j);
            }
            piv.swap(col, best_row);
        }
        let diag = a[col * n + col];
        for r in (col + 1)..n {
            let f = a[r * n + col] / diag;
            a[r * n + col] = f;
            if f != 0.0 {
                for j in (col + 1)..n {
                    let v = a[col * n + j];
                    a[r * n + j] -= f * v;
                }
            }
        }
    }
    Ok(())
}

fn lu_solve(lu: &[f64], n: usize, piv: &[usize], b: &[f64]) -> Vec<f64> {
    let mut x = vec![0.0f64; n];
    for i in 0..n {
        x[i] = b[piv[i]];
    }
    for i in 0..n {
        for j in 0..i {
            x[i] -= lu[i * n + j] * x[j];
        }
    }
    for i in (0..n).rev() {
        for j in (i + 1)..n {
            x[i] -= lu[i * n + j] * x[j];
        }
        x[i] /= lu[i * n + i];
    }
    x
}

/// Ray visibility from a vertex toward a target point (Blender
/// `heat_ray_source_visible`): origin nudged along the segment, reach
/// shortened by `2e-5` of the segment, triangles containing the vertex
/// skipped. Returns false when any other triangle blocks the ray.
fn segment_visible_from_vertex(
    positions: &[Vec3],
    tris: &[[usize; 3]],
    vi: usize,
    end: Vec3,
) -> bool {
    let p = positions[vi];
    let seg = end - p;
    let seg_len = seg.length();
    if seg_len <= 1e-12 {
        return true;
    }
    let dir = seg / seg_len;
    let origin = p + dir * (seg_len * 1e-5);
    let max_t = seg_len * (1.0 - 2e-5);
    for t in tris {
        if t.contains(&vi) {
            continue;
        }
        if ray_triangle_hit(origin, dir, max_t, positions[t[0]], positions[t[1]], positions[t[2]]) {
            return false;
        }
    }
    true
}

fn ray_triangle_hit(origin: Vec3, dir: Vec3, max_t: f32, a: Vec3, b: Vec3, c: Vec3) -> bool {
    // Möller–Trumbore, t in (0, max_t).
    let e1 = b - a;
    let e2 = c - a;
    let h = dir.cross(e2);
    let det = e1.dot(h);
    if det.abs() < 1e-12 {
        return false;
    }
    let inv_det = 1.0 / det;
    let s = origin - a;
    let u = s.dot(h) * inv_det;
    if !(0.0..=1.0).contains(&u) {
        return false;
    }
    let q = s.cross(e1);
    let v = dir.dot(q) * inv_det;
    if v < 0.0 || u + v > 1.0 {
        return false;
    }
    let t = e2.dot(q) * inv_det;
    t > 1e-9 && t < max_t
}

/// Baran & Popović (2007) bone-heat weights (kernel parity K-RIG10 / RIG-05),
/// following Blender `meshlaplacian.cc`:
/// mixed-Voronoi cotangent Laplacian (edge-count divided, row-scaled by
/// inverse vertex area), diagonal `H` from nearest-bone distances with
/// ray-visibility gating, per-bone systems `(diag(H) + L) w = H·p` solved
/// via dense LU for `n <= 400` and sparse Jacobi-preconditioned CG for larger
/// meshes (no 1500-vertex fallback), `heat_limit_weight` post-clamp, then
/// top-4 normalization for this crate's `VertexWeights`.
pub fn compute_bone_heat_weights(
    mesh: &PolyMesh,
    skel: &RigSkeleton,
    bone_names: &[String],
) -> Result<Vec<VertexWeights>, String> {
    if mesh.verts.is_empty() || bone_names.is_empty() {
        return Err("[CHECK] bone heat: mesh or bone list is empty".into());
    }
    let bones: Vec<&crate::core::skeleton::RigBone> = bone_names
        .iter()
        .map(|id| {
            skel.bones
                .get(id)
                .ok_or_else(|| format!("[CHECK] bone heat: missing bone '{id}'"))
        })
        .collect::<Result<_, _>>()?;
    let sources: Vec<(Vec3, Vec3)> = bones
        .iter()
        .map(|b| (b.head, b.tail))
        .collect();
    let positions: Vec<Vec3> = mesh
        .verts
        .iter()
        .map(|v| Vec3::new(v.x as f32, v.y as f32, v.z as f32))
        .collect();
    let n = positions.len();

    // Triangulated corners.
    let mut tris: Vec<[usize; 3]> = Vec::new();
    for fi in 0..mesh.faces.len() {
        for tri in mesh.triangulate_face_corners(fi) {
            let f = &mesh.faces[fi].verts;
            tris.push([f[tri[0]], f[tri[1]], f[tri[2]]]);
        }
    }

    // Unit face normals summed per vertex (Blender heat_calc_vnormals).
    let mut vnormals = vec![Vec3::ZERO; n];
    for t in &tris {
        let (a, b, c) = (positions[t[0]], positions[t[1]], positions[t[2]]);
        let fnor = (b - a).cross(c - a).normalize_or_zero();
        vnormals[t[0]] += fnor;
        vnormals[t[1]] += fnor;
        vnormals[t[2]] += fnor;
    }
    for vn in &mut vnormals {
        *vn = vn.normalize_or_zero();
    }

    let source_dist = |vi: usize, si: usize| -> f32 {
        let p = positions[vi];
        let (a, b) = sources[si];
        let closest = {
            let ab = b - a;
            let len2 = ab.length_squared();
            if len2 <= 1e-12 {
                a
            } else {
                let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
                a + ab * t
            }
        };
        let d = p - closest;
        let dist = d.length();
        let cosine = if dist > 1e-12 {
            (d / dist).dot(vnormals[vi])
        } else {
            0.0
        };
        dist / (0.5 * (cosine + 1.001))
    };
    let source_visible = |vi: usize, si: usize| -> bool {
        let p = positions[vi];
        let (a, b) = sources[si];
        let ab = b - a;
        let len2 = ab.length_squared();
        let end = if len2 <= 1e-12 {
            a
        } else {
            let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
            a + ab * t
        };
        segment_visible_from_vertex(&positions, &tris, vi, end)
    };

    // Per-vertex H / p from nearest visible sources (heat_set_H).
    let mut h_diag = vec![0.0f64; n];
    let mut p_rhs = vec![0.0f64; n];
    let mut closest_mask: Vec<BTreeMap<usize, bool>> = Vec::with_capacity(n);
    for vi in 0..n {
        let mut mindist = f32::MAX;
        for si in 0..sources.len() {
            mindist = mindist.min(source_dist(vi, si));
        }
        let mut closest = BTreeMap::new();
        let mut numclosest = 0usize;
        for si in 0..sources.len() {
            let is_close = source_dist(vi, si) <= mindist * (1.0 + 1e-4)
                && source_visible(vi, si);
            closest.insert(si, is_close);
            if is_close {
                numclosest += 1;
            }
        }
        if numclosest > 0 {
            p_rhs[vi] = 1.0 / numclosest as f64;
            let md = mindist.max(1e-4) as f64;
            h_diag[vi] = numclosest as f64 / (md * md);
        }
        closest_mask.push(closest);
    }

    // Mixed Voronoi areas + inverse scaling (Meyer et al. via Blender).
    let mut edge_count: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for t in &tris {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            *edge_count.entry((a.min(b), a.max(b))).or_insert(0) += 1;
        }
    }
    let mut varea_sum = vec![0.0f64; n];
    for t in &tris {
        let (pa, pb, pc) = (positions[t[0]], positions[t[1]], positions[t[2]]);
        let t1 = cotan_weight(pa, pb, pc);
        let t2 = cotan_weight(pb, pc, pa);
        let t3 = cotan_weight(pc, pa, pb);
        let ang1 = (pb - pa).dot(pc - pa) < 0.0;
        let ang2 = (pa - pb).dot(pc - pb) < 0.0;
        let ang3 = (pa - pc).dot(pb - pc) < 0.0;
        if ang1 || ang2 || ang3 {
            let area = 0.5 * (pb - pa).cross(pc - pa).length() as f64;
            if ang1 {
                varea_sum[t[0]] += area;
                varea_sum[t[1]] += area * 0.5;
                varea_sum[t[2]] += area * 0.5;
            } else if ang2 {
                varea_sum[t[1]] += area;
                varea_sum[t[0]] += area * 0.5;
                varea_sum[t[2]] += area * 0.5;
            } else {
                varea_sum[t[2]] += area;
                varea_sum[t[0]] += area * 0.5;
                varea_sum[t[1]] += area * 0.5;
            }
        } else {
            let l1 = (pb - pc).length() as f64;
            let l2 = (pa - pc).length() as f64;
            let l3 = (pa - pb).length() as f64;
            let (w1, w2, w3) = (t1 * l1 * l1, t2 * l2 * l2, t3 * l3 * l3);
            varea_sum[t[0]] += (w2 + w3) * 0.25;
            varea_sum[t[1]] += (w1 + w3) * 0.25;
            varea_sum[t[2]] += (w1 + w2) * 0.25;
        }
    }
    let vinv: Vec<f64> = varea_sum
        .iter()
        .map(|&s| if s != 0.0 { 0.5 / s } else { 1.0 })
        .collect();

    // Per-bone solutions → limited weights → top-4 normalized.
    let mut dense: Vec<Vec<f32>> = vec![vec![0.0; sources.len()]; n];
    if n <= 400 {
        // Assemble A = diag(H) + D * Lcotan (dense LU for small meshes).
        let mut a_mat = vec![0.0f64; n * n];
        for i in 0..n {
            a_mat[i * n + i] += h_diag[i];
        }
        for t in &tris {
            let (i1, i2, i3) = (t[0], t[1], t[2]);
            let (pa, pb, pc) = (positions[i1], positions[i2], positions[i3]);
            let ec = |x: usize, y: usize| -> f64 {
                *edge_count.get(&(x.min(y), x.max(y))).unwrap_or(&1) as f64
            };
            let w1 = cotan_weight(pa, pb, pc) / ec(i2, i3);
            let w2 = cotan_weight(pb, pc, pa) / ec(i3, i1);
            let w3 = cotan_weight(pc, pa, pb) / ec(i1, i2);
            a_mat[i1 * n + i1] += (w2 + w3) * vinv[i1];
            a_mat[i2 * n + i2] += (w1 + w3) * vinv[i2];
            a_mat[i3 * n + i3] += (w1 + w2) * vinv[i3];
            a_mat[i1 * n + i2] += -w3 * vinv[i1];
            a_mat[i2 * n + i1] += -w3 * vinv[i2];
            a_mat[i2 * n + i3] += -w1 * vinv[i2];
            a_mat[i3 * n + i2] += -w1 * vinv[i3];
            a_mat[i3 * n + i1] += -w2 * vinv[i3];
            a_mat[i1 * n + i3] += -w2 * vinv[i1];
        }
        let mut piv = vec![0usize; n];
        lu_factor(&mut a_mat, n, &mut piv)?;
        for si in 0..sources.len() {
            let mut rhs = vec![0.0f64; n];
            for vi in 0..n {
                if closest_mask[vi].get(&si).copied().unwrap_or(false) {
                    rhs[vi] = h_diag[vi] * p_rhs[vi];
                }
            }
            let sol = lu_solve(&a_mat, n, &piv, &rhs);
            for vi in 0..n {
                dense[vi][si] = heat_limit_weight(sol[vi] as f32);
            }
        }
    } else {
        // RIG-05: Symmetrized sparse system (diag(H / vinv) + Lcotan) x = (H / vinv) * p_rhs
        // solved with Jacobi-Preconditioned Conjugate Gradient (O(n) memory, arbitrary mesh size).
        let mut diag = vec![0.0f64; n];
        let mut off_diag: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
        for i in 0..n {
            diag[i] = h_diag[i] / vinv[i];
        }
        for t in &tris {
            let (i1, i2, i3) = (t[0], t[1], t[2]);
            let (pa, pb, pc) = (positions[i1], positions[i2], positions[i3]);
            let ec = |x: usize, y: usize| -> f64 {
                *edge_count.get(&(x.min(y), x.max(y))).unwrap_or(&1) as f64
            };
            let w1 = cotan_weight(pa, pb, pc) / ec(i2, i3);
            let w2 = cotan_weight(pb, pc, pa) / ec(i3, i1);
            let w3 = cotan_weight(pc, pa, pb) / ec(i1, i2);
            diag[i1] += w2 + w3;
            diag[i2] += w1 + w3;
            diag[i3] += w1 + w2;
            off_diag[i1].push((i2, -w3));
            off_diag[i2].push((i1, -w3));
            off_diag[i2].push((i3, -w1));
            off_diag[i3].push((i2, -w1));
            off_diag[i3].push((i1, -w2));
            off_diag[i1].push((i3, -w2));
        }
        let inv_d: Vec<f64> = diag
            .iter()
            .map(|&d| if d.abs() > 1e-12 { 1.0 / d } else { 1.0 })
            .collect();
        let matvec = |x: &[f64], y: &mut [f64]| {
            for i in 0..n {
                let mut sum = diag[i] * x[i];
                for &(j, val) in &off_diag[i] {
                    sum += val * x[j];
                }
                y[i] = sum;
            }
        };
        for si in 0..sources.len() {
            let mut rhs = vec![0.0f64; n];
            let mut rhs_norm2 = 0.0f64;
            for vi in 0..n {
                if closest_mask[vi].get(&si).copied().unwrap_or(false) {
                    let b = (h_diag[vi] / vinv[vi]) * p_rhs[vi];
                    rhs[vi] = b;
                    rhs_norm2 += b * b;
                }
            }
            if rhs_norm2 <= 1e-24 {
                continue;
            }
            let mut x = vec![0.0f64; n];
            let mut r = rhs;
            let mut z = vec![0.0f64; n];
            let mut rz_old = 0.0f64;
            for i in 0..n {
                z[i] = r[i] * inv_d[i];
                rz_old += r[i] * z[i];
            }
            let mut p_vec = z.clone();
            let mut ap = vec![0.0f64; n];
            let tol2 = 1e-16 * rhs_norm2;
            for _ in 0..400 {
                matvec(&p_vec, &mut ap);
                let mut pap = 0.0f64;
                for i in 0..n {
                    pap += p_vec[i] * ap[i];
                }
                if pap.abs() <= 1e-24 {
                    break;
                }
                let alpha = rz_old / pap;
                let mut r_norm2 = 0.0f64;
                for i in 0..n {
                    x[i] += alpha * p_vec[i];
                    r[i] -= alpha * ap[i];
                    r_norm2 += r[i] * r[i];
                }
                if r_norm2 <= tol2 {
                    break;
                }
                let mut rz_new = 0.0f64;
                for i in 0..n {
                    z[i] = r[i] * inv_d[i];
                    rz_new += r[i] * z[i];
                }
                let beta = rz_new / rz_old.max(1e-24);
                for i in 0..n {
                    p_vec[i] = z[i] + beta * p_vec[i];
                }
                rz_old = rz_new;
            }
            for vi in 0..n {
                dense[vi][si] = heat_limit_weight(x[vi] as f32);
            }
        }
    }
    Ok(dense.iter().map(|f| factors_to_vertex_weights(f)).collect())
}

fn heat_limit_weight(weight: f32) -> f32 {
    const LIMIT_END: f32 = 0.025;
    const LIMIT_START: f32 = 0.05;
    if weight < LIMIT_END {
        0.0
    } else if weight < LIMIT_START {
        ((weight - LIMIT_END) / (LIMIT_START - LIMIT_END)) * LIMIT_START
    } else {
        weight
    }
}

/// Binds a Forma mesh with Baran & Popović bone-heat weights
/// (kernel parity K-RIG10; see [`compute_bone_heat_weights`]).
pub fn bind_forma_mesh_bone_heat(
    part_name: impl Into<String>,
    mesh: &PolyMesh,
    skel: &RigSkeleton,
    allowed_bones: Option<&[String]>,
) -> Result<SkinBinding, String> {
    let bone_names: Vec<String> = match allowed_bones {
        Some(list) if !list.is_empty() => {
            for b in list {
                if !skel.bones.contains_key(b) {
                    return Err(format!("[CHECK] bind_bone_heat: allowed bone '{b}' not found"));
                }
            }
            list.to_vec()
        }
        _ => skel.topo_order()?,
    };
    if bone_names.is_empty() {
        return Err("[CHECK] bind_bone_heat: skeleton has no bones".into());
    }
    let vertex_weights = compute_bone_heat_weights(mesh, skel, &bone_names)?;
    Ok(SkinBinding {
        part_name: part_name.into(),
        bone_names,
        vertex_weights,
    })
}

/// Bounded Biharmonic Weights parameters (kernel parity K-RIG11).
#[derive(Debug, Clone, Copy)]
pub struct BbwParams {
    /// Handle region radius as a fraction of each bone's rest length:
    /// vertices closer than this to a bone segment are its handles (when
    /// also the closest bone). Default 0.25.
    pub handle_radius_scale: f32,
    /// Active-set iteration cap.
    pub max_iterations: usize,
}

impl Default for BbwParams {
    fn default() -> Self {
        Self {
            handle_radius_scale: 0.25,
            max_iterations: 64,
        }
    }
}

/// Bounded Biharmonic Weights (Jacobson, Baran, Popović & Sorkine-Hornung,
/// SIGGRAPH 2011; kernel parity K-RIG11). Per bone, minimizes the
/// bilaplacian energy `½ wᵀ LᵀL w` (symmetric cotangent Laplacian `L`)
/// subject to handle interpolation (w=1 on the bone's handle vertices,
/// w=0 on other bones' handles) and box bounds `0 ≤ w ≤ 1`, solved with a
/// dense active-set method; weights are then normalized to a partition of
/// unity and truncated to top-4 influences (Blender has no BBW solver at
/// the pinned revision — `SkinMethod::Bbw` was an enum stub — so this
/// follows the paper/libigl formulation directly).
/// Meshes above 1500 vertices fall back to bone-heat weights.
pub fn compute_bbw_weights(
    mesh: &PolyMesh,
    skel: &RigSkeleton,
    bone_names: &[String],
    params: &BbwParams,
) -> Result<Vec<VertexWeights>, String> {
    if mesh.verts.is_empty() || bone_names.is_empty() {
        return Err("[CHECK] bbw: mesh or bone list is empty".into());
    }
    let bones: Vec<&crate::core::skeleton::RigBone> = bone_names
        .iter()
        .map(|id| {
            skel.bones
                .get(id)
                .ok_or_else(|| format!("[CHECK] bbw: missing bone '{id}'"))
        })
        .collect::<Result<_, _>>()?;
    let positions: Vec<Vec3> = mesh
        .verts
        .iter()
        .map(|v| Vec3::new(v.x as f32, v.y as f32, v.z as f32))
        .collect();
    let n = positions.len();

    // Triangulated corners.
    let mut tris: Vec<[usize; 3]> = Vec::new();
    for fi in 0..mesh.faces.len() {
        for tri in mesh.triangulate_face_corners(fi) {
            let f = &mesh.faces[fi].verts;
            tris.push([f[tri[0]], f[tri[1]], f[tri[2]]]);
        }
    }

    // Sparse cotangent Laplacian (used directly for n > 400; dense LU for n <= 400).
    let mut lap_diag = vec![0.0f64; n];
    let mut lap_off: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
    for t in &tris {
        let (i1, i2, i3) = (t[0], t[1], t[2]);
        let (pa, pb, pc) = (positions[i1], positions[i2], positions[i3]);
        let w1 = cotan_weight(pa, pb, pc);
        let w2 = cotan_weight(pb, pc, pa);
        let w3 = cotan_weight(pc, pa, pb);
        lap_diag[i1] += w2 + w3;
        lap_diag[i2] += w1 + w3;
        lap_diag[i3] += w1 + w2;
        lap_off[i1].push((i2, -w3));
        lap_off[i2].push((i1, -w3));
        lap_off[i2].push((i3, -w1));
        lap_off[i3].push((i2, -w1));
        lap_off[i3].push((i1, -w2));
        lap_off[i1].push((i3, -w2));
    }
    let quad: Vec<f64> = if n <= 400 {
        let mut lap = vec![0.0f64; n * n];
        for i in 0..n {
            lap[i * n + i] = lap_diag[i];
            for &(j, val) in &lap_off[i] {
                lap[i * n + j] += val;
            }
        }
        let mut q = vec![0.0f64; n * n];
        for i in 0..n {
            for k in 0..n {
                let lik = lap[i * n + k];
                if lik == 0.0 {
                    continue;
                }
                for j in 0..n {
                    q[i * n + j] += lik * lap[k * n + j];
                }
            }
        }
        q
    } else {
        Vec::new()
    };
    let q_diag_sparse: Vec<f64> = if n > 400 {
        // Exact diagonal of L^T L = L^2 (since L is symmetric).
        let mut qd = vec![0.0f64; n];
        for i in 0..n {
            let mut sum = lap_diag[i] * lap_diag[i];
            // Accumulate off-diagonal row entries by column index to handle duplicates cleanly.
            let mut row_acc: BTreeMap<usize, f64> = BTreeMap::new();
            for &(j, val) in &lap_off[i] {
                *row_acc.entry(j).or_insert(0.0) += val;
            }
            for &val in row_acc.values() {
                sum += val * val;
            }
            qd[i] = sum.max(1e-9);
        }
        qd
    } else {
        Vec::new()
    };
    let apply_lap = |x: &[f64], y: &mut [f64]| {
        for i in 0..n {
            let mut s = lap_diag[i] * x[i];
            for &(j, val) in &lap_off[i] {
                s += val * x[j];
            }
            y[i] = s;
        }
    };

    // Handle assignment: closest bone within radius-scaled distance.
    let segs: Vec<(Vec3, Vec3)> = bones.iter().map(|b| (b.head, b.tail)).collect();
    let mut handle_of: Vec<Option<usize>> = vec![None; n];
    for (vi, &p) in positions.iter().enumerate() {
        let mut best: Option<(usize, f32)> = None;
        for (si, &(a, b)) in segs.iter().enumerate() {
            let d = point_segment_distance(p, a, b);
            let radius = (b - a).length() * params.handle_radius_scale;
            if d <= radius.max(1e-6) && best.is_none_or(|(_, bd)| d < bd) {
                best = Some((si, d));
            }
        }
        handle_of[vi] = best.map(|(si, _)| si);
    }

    let solve_bone = |target: usize| -> Result<Vec<f32>, String> {
        // Fixed values: own handles 1, other handles 0; active bounds tracked.
        let mut fixed: Vec<Option<f64>> = handle_of
            .iter()
            .map(|h| match h {
                Some(si) if *si == target => Some(1.0),
                Some(_) => Some(0.0),
                None => None,
            })
            .collect();
        let mut w = vec![0.0f64; n];
        let mut active_sign: Vec<i32> = vec![0; n]; // -1 at lower 0, +1 at upper 1
        for _iter in 0..params.max_iterations.max(1) {
            let free: Vec<usize> = (0..n).filter(|&i| fixed[i].is_none()).collect();
            if free.is_empty() {
                break;
            }
            if n <= 400 {
                let m = free.len();
                let mut sub = vec![0.0f64; m * m];
                let mut rhs = vec![0.0f64; m];
                for (a, &fi) in free.iter().enumerate() {
                    for (b, &fj) in free.iter().enumerate() {
                        sub[a * m + b] = quad[fi * n + fj];
                    }
                    let mut acc = 0.0f64;
                    for k in 0..n {
                        if let Some(fv) = fixed[k] {
                            acc -= quad[fi * n + k] * fv;
                        }
                    }
                    rhs[a] = acc;
                }
                let solve_sub = |sub: &[f64]| -> Option<Vec<f64>> {
                    let mut lu = sub.to_vec();
                    let mut piv = vec![0usize; m];
                    if lu_factor(&mut lu, m, &mut piv).is_err() {
                        return None;
                    }
                    Some(lu_solve(&lu, m, &piv, &rhs))
                };
                let sol = match solve_sub(&sub) {
                    Some(s) => s,
                    None => {
                        for i in 0..m {
                            sub[i * m + i] += 1e-9;
                        }
                        solve_sub(&sub).ok_or_else(|| {
                            "[CHECK] bbw: singular biharmonic system".to_string()
                        })?
                    }
                };
                for (a, &fi) in free.iter().enumerate() {
                    w[fi] = sol[a];
                }
            } else {
                // Sparse active-set Jacobi-PCG on L^2 restricted to free vertices.
                let mut x_fixed = vec![0.0f64; n];
                let mut is_free = vec![false; n];
                for &fi in &free {
                    is_free[fi] = true;
                }
                for i in 0..n {
                    if let Some(fv) = fixed[i] {
                        x_fixed[i] = fv;
                    }
                }
                let mut tmp = vec![0.0f64; n];
                let mut q_fixed = vec![0.0f64; n];
                apply_lap(&x_fixed, &mut tmp);
                apply_lap(&tmp, &mut q_fixed);
                let mut x = vec![0.0f64; n];
                let mut r = vec![0.0f64; n];
                let mut z = vec![0.0f64; n];
                let mut rz_old = 0.0f64;
                let mut rhs_norm2 = 0.0f64;
                for &fi in &free {
                    let b = -q_fixed[fi];
                    r[fi] = b;
                    rhs_norm2 += b * b;
                    z[fi] = b / q_diag_sparse[fi];
                    rz_old += r[fi] * z[fi];
                }
                if rhs_norm2 > 1e-24 {
                    let mut p_vec = z.clone();
                    let mut ap = vec![0.0f64; n];
                    let tol2 = 1e-14 * rhs_norm2;
                    for _ in 0..300 {
                        apply_lap(&p_vec, &mut tmp);
                        apply_lap(&tmp, &mut ap);
                        let mut pap = 0.0f64;
                        for &fi in &free {
                            ap[fi] += 1e-9 * p_vec[fi];
                            pap += p_vec[fi] * ap[fi];
                        }
                        if pap.abs() <= 1e-24 {
                            break;
                        }
                        let alpha = rz_old / pap;
                        let mut r_norm2 = 0.0f64;
                        for &fi in &free {
                            x[fi] += alpha * p_vec[fi];
                            r[fi] -= alpha * ap[fi];
                            r_norm2 += r[fi] * r[fi];
                        }
                        if r_norm2 <= tol2 {
                            break;
                        }
                        let mut rz_new = 0.0f64;
                        for &fi in &free {
                            z[fi] = r[fi] / q_diag_sparse[fi];
                            rz_new += r[fi] * z[fi];
                        }
                        let beta = rz_new / rz_old.max(1e-24);
                        for &fi in &free {
                            p_vec[fi] = z[fi] + beta * p_vec[fi];
                        }
                        rz_old = rz_new;
                    }
                }
                for &fi in &free {
                    w[fi] = x[fi];
                }
            }
            for i in 0..n {
                if let Some(fv) = fixed[i] {
                    w[i] = fv;
                }
            }
            // Activate bound violators.
            let mut changed = false;
            for &fi in &free {
                if w[fi] < 0.0 {
                    w[fi] = 0.0;
                    fixed[fi] = Some(0.0);
                    active_sign[fi] = -1;
                    changed = true;
                } else if w[fi] > 1.0 {
                    w[fi] = 1.0;
                    fixed[fi] = Some(1.0);
                    active_sign[fi] = 1;
                    changed = true;
                }
            }
            if changed {
                continue;
            }
            // Release check: gradient sign at active bounds.
            let mut grad_sparse = Vec::new();
            if n > 400 {
                let mut tmp = vec![0.0f64; n];
                grad_sparse.resize(n, 0.0f64);
                apply_lap(&w, &mut tmp);
                apply_lap(&tmp, &mut grad_sparse);
            }
            let mut release: Option<usize> = None;
            let mut worst = 0.0f64;
            for i in 0..n {
                if active_sign[i] == 0 {
                    continue;
                }
                let g = if n <= 400 {
                    let mut sum = 0.0f64;
                    for k in 0..n {
                        sum += quad[i * n + k] * w[k];
                    }
                    sum
                } else {
                    grad_sparse[i]
                };
                // At lower bound optimum needs g >= 0; at upper g <= 0.
                let violation = if active_sign[i] < 0 { -g } else { g };
                if violation > worst {
                    worst = violation;
                    release = Some(i);
                }
            }
            match release {
                Some(i) => {
                    fixed[i] = None;
                    active_sign[i] = 0;
                }
                None => break,
            }
        }
        Ok(w
            .iter()
            .map(|&v| v.clamp(0.0, 1.0) as f32)
            .collect())
    };

    let mut dense: Vec<Vec<f32>> = vec![vec![0.0; bones.len()]; n];
    for si in 0..bones.len() {
        let w = solve_bone(si)?;
        for vi in 0..n {
            dense[vi][si] = w[vi];
        }
    }
    Ok(dense.iter().map(|f| factors_to_vertex_weights(f)).collect())
}

/// Binds a Forma mesh with Bounded Biharmonic Weights (kernel parity K-RIG11).
pub fn bind_forma_mesh_bbw(
    part_name: impl Into<String>,
    mesh: &PolyMesh,
    skel: &RigSkeleton,
    allowed_bones: Option<&[String]>,
    params: &BbwParams,
) -> Result<SkinBinding, String> {
    let bone_names: Vec<String> = match allowed_bones {
        Some(list) if !list.is_empty() => {
            for b in list {
                if !skel.bones.contains_key(b) {
                    return Err(format!("[CHECK] bind_bbw: allowed bone '{b}' not found"));
                }
            }
            list.to_vec()
        }
        _ => skel.topo_order()?,
    };
    if bone_names.is_empty() {
        return Err("[CHECK] bind_bbw: skeleton has no bones".into());
    }
    let vertex_weights = compute_bbw_weights(mesh, skel, &bone_names, params)?;
    Ok(SkinBinding {
        part_name: part_name.into(),
        bone_names,
        vertex_weights,
    })
}

/// Rigidly binds every vertex of `mesh` with weight 1.0 to `bone_id` (ideal for props, wheels, doors, helmets).
pub fn bind_forma_mesh_rigid(
    part_name: impl Into<String>,
    mesh: &PolyMesh,
    skel: &RigSkeleton,
    bone_id: &str,
) -> Result<SkinBinding, String> {
    if !skel.bones.contains_key(bone_id) {
        return Err(format!(
            "bind_rigid: bone '{bone_id}' not found in skeleton"
        ));
    }
    let vw = VertexWeights {
        bones: [0, 0, 0, 0],
        weights: [1.0, 0.0, 0.0, 0.0],
    };
    Ok(SkinBinding {
        part_name: part_name.into(),
        bone_names: vec![bone_id.to_string()],
        vertex_weights: vec![vw; mesh.verts.len()],
    })
}

/// Automatically computes smooth inverse-distance weights (top-4 bones normalized to 1.0)
/// for any Forma `PolyMesh` against any arbitrary `RigSkeleton` (or an `allowed_bones` subset).
pub fn bind_forma_mesh_auto(
    part_name: impl Into<String>,
    mesh: &PolyMesh,
    skel: &RigSkeleton,
    allowed_bones: Option<&[String]>,
    falloff_power: f32,
) -> Result<SkinBinding, String> {
    let bone_names: Vec<String> = match allowed_bones {
        Some(list) if !list.is_empty() => {
            for b in list {
                if !skel.bones.contains_key(b) {
                    return Err(format!("bind_auto: allowed bone '{b}' not found"));
                }
            }
            list.to_vec()
        }
        _ => skel.topo_order()?,
    };
    if bone_names.is_empty() {
        return Err("bind_auto: skeleton has no bones".into());
    }
    let segs: Vec<(Vec3, Vec3)> = bone_names
        .iter()
        .map(|id| {
            let b = &skel.bones[id];
            (b.head, b.tail)
        })
        .collect();
    let pwr = falloff_power.clamp(1.0, 8.0);
    let mut vertex_weights = Vec::with_capacity(mesh.verts.len());

    for v in &mesh.verts {
        let p = Vec3::new(v.x as f32, v.y as f32, v.z as f32);
        let mut scores: Vec<(usize, f32)> = segs
            .iter()
            .enumerate()
            .map(|(bi, &(a, b))| {
                let d = point_segment_distance(p, a, b).max(1e-4);
                (bi, 1.0 / d.powf(pwr))
            })
            .collect();
        scores.sort_by(|a, b| b.1.total_cmp(&a.1));
        scores.truncate(4);
        let sum: f32 = scores.iter().map(|s| s.1).sum::<f32>().max(1e-9);
        let mut bones = [0usize; 4];
        let mut weights = [0.0f32; 4];
        for (slot, &(bi, sc)) in scores.iter().enumerate() {
            bones[slot] = bi;
            weights[slot] = sc / sum;
        }
        vertex_weights.push(VertexWeights { bones, weights });
    }

    Ok(SkinBinding {
        part_name: part_name.into(),
        bone_names,
        vertex_weights,
    })
}

/// Evaluates Linear Blend Skinning (LBS) on a Forma `PolyMesh` by delegating directly to
/// `crate::bind::deform_lbs`.
pub fn evaluate_lbs_skinning(
    mesh: &PolyMesh,
    poses: &BTreeMap<String, BoneWorldPose>,
    binding: &SkinBinding,
) -> Result<Vec<Vec3>, String> {
    crate::core::gvb::evaluate_lbs_skinning_mesh(mesh, poses, binding)
}

/// Authoritative Rigid-Transform Dual Quaternion (`rot + epsilon * dual`) for volume-preserving
/// Dual Quaternion Skinning (DQS), shared across all Forma meshes and 2.5D/3D render adapters.
#[derive(Debug, Clone, Copy)]
pub struct DualQuat {
    /// Non-dual rotation quaternion.
    pub rot: Quat,
    /// Dual translation quaternion in `[w, x, y, z]` order.
    pub dual: [f32; 4],
}

impl DualQuat {
    /// Zero accumulator prior to weighted bone blending.
    pub const ZERO: Self = Self {
        rot: Quat::from_xyzw(0.0, 0.0, 0.0, 0.0),
        dual: [0.0; 4],
    };

    /// Constructs a unit dual quaternion from a rigid transform (`rot`, `t`).
    pub fn from_rot_translation(rot: Quat, t: Vec3) -> Self {
        let q = rot.normalize();
        let dual = [
            -0.5 * (t.x * q.x + t.y * q.y + t.z * q.z),
            0.5 * (t.x * q.w + t.y * q.z - t.z * q.y),
            0.5 * (-t.x * q.z + t.y * q.w + t.z * q.x),
            0.5 * (t.x * q.y - t.y * q.x + t.z * q.w),
        ];
        Self { rot: q, dual }
    }

    /// Constructs a rigid dual quaternion from a bone skinning transform `M = T_posed * T_rest^-1`.
    pub fn from_rigid_mat4(m: glam::Mat4) -> Self {
        let (_, rot, trans) = m.to_scale_rotation_translation();
        Self::from_rot_translation(rot, trans)
    }

    /// Accumulates `weight * other` with antipodal hemisphere sign alignment (`dot < 0` -> flip sign).
    pub fn add_weighted(&mut self, other: &Self, weight: f32) {
        let w = if self.rot.dot(other.rot) < 0.0 {
            -weight
        } else {
            weight
        };
        self.rot = Quat::from_xyzw(
            self.rot.x + w * other.rot.x,
            self.rot.y + w * other.rot.y,
            self.rot.z + w * other.rot.z,
            self.rot.w + w * other.rot.w,
        );
        for i in 0..4 {
            self.dual[i] += w * other.dual[i];
        }
    }

    /// Scales accumulated components by `1 / total_weight` prior to vertex transformation.
    pub fn normalize_by(&mut self, total_weight: f32) {
        let inv = if total_weight.abs() > 1e-8 {
            1.0 / total_weight
        } else {
            1.0
        };
        self.rot = Quat::from_xyzw(
            self.rot.x * inv,
            self.rot.y * inv,
            self.rot.z * inv,
            self.rot.w * inv,
        );
        for d in &mut self.dual {
            *d *= inv;
        }
    }

    /// Transforms position `p` and normal `n` via unit dual-quaternion skinning without joint collapse.
    pub fn transform_point_and_normal(&self, p: Vec3, n: Vec3) -> (Vec3, Vec3) {
        let w = self.rot.w;
        let x = self.rot.x;
        let y = self.rot.y;
        let z = self.rot.z;
        let len2 = w * w + x * x + y * y + z * z;
        if len2 <= 1e-10 {
            return (p, n);
        }
        let inv_len2 = 1.0 / len2;
        let rot_m = glam::Mat3::from_cols(
            Vec3::new(
                w * w + x * x - y * y - z * z,
                2.0 * (x * y + w * z),
                2.0 * (x * z - w * y),
            ),
            Vec3::new(
                2.0 * (x * y - w * z),
                w * w + y * y - x * x - z * z,
                2.0 * (y * z + w * x),
            ),
            Vec3::new(
                2.0 * (x * z + w * y),
                2.0 * (y * z - w * x),
                w * w + z * z - x * x - y * y,
            ),
        );
        let [t0, t1, t2, t3] = self.dual;
        let trans = Vec3::new(
            2.0 * (-t0 * x + w * t1 - t2 * z + y * t3),
            2.0 * (-t0 * y + t1 * z - x * t3 + w * t2),
            2.0 * (-t0 * z + x * t2 + w * t3 - t1 * y),
        );
        let posed_p = (rot_m * p + trans) * inv_len2;
        let posed_n = (rot_m * n).normalize_or_zero();
        (posed_p, posed_n)
    }

    /// Transforms a single rest point `p`.
    pub fn transform_point(&self, p: Vec3) -> Vec3 {
        self.transform_point_and_normal(p, Vec3::Y).0
    }
}

/// Evaluates volume-preserving Dual Quaternion Skinning (DQS) on a Forma `PolyMesh`.
pub fn evaluate_dqs_skinning(
    mesh: &PolyMesh,
    skel: &RigSkeleton,
    poses: &BTreeMap<String, BoneWorldPose>,
    binding: &SkinBinding,
) -> Result<Vec<Vec3>, String> {
    if binding.vertex_weights.len() != mesh.verts.len() {
        return Err("DQS skinning: vertex count mismatch with SkinBinding".into());
    }
    let dqs: Vec<DualQuat> = binding
        .bone_names
        .iter()
        .map(|id| {
            let b = skel
                .bones
                .get(id)
                .ok_or_else(|| format!("DQS skinning: missing bone '{id}'"))?;
            let p = poses
                .get(id)
                .ok_or_else(|| format!("DQS skinning: missing pose for bone '{id}'"))?;
            // Skinning rigid transform: q -> world_rot * (q - rest_head) + world_head
            let t = p.world_head - p.world_rot * b.head;
            Ok(DualQuat::from_rot_translation(p.world_rot, t))
        })
        .collect::<Result<_, String>>()?;

    let mut out = Vec::with_capacity(mesh.verts.len());
    for (vi, v) in mesh.verts.iter().enumerate() {
        let p = Vec3::new(v.x as f32, v.y as f32, v.z as f32);
        let vw = binding.vertex_weights[vi];
        let mut acc = DualQuat::ZERO;
        let mut total_w = 0.0f32;
        for slot in 0..4 {
            let w = vw.weights[slot];
            if w <= 0.0 {
                continue;
            }
            let dq = dqs[vw.bones[slot]];
            if total_w == 0.0 {
                acc.rot = Quat::from_xyzw(
                    dq.rot.x * w,
                    dq.rot.y * w,
                    dq.rot.z * w,
                    dq.rot.w * w,
                );
                for k in 0..4 {
                    acc.dual[k] = dq.dual[k] * w;
                }
            } else {
                acc.add_weighted(&dq, w);
            }
            total_w += w;
        }
        if total_w > 1e-8 {
            acc.normalize_by(total_w);
            out.push(acc.transform_point(p));
        } else {
            out.push(p);
        }
    }
    Ok(out)
}

/// Envelope falloff for one bone capsule (Blender `bone_envelope_falloff` +
/// `distfactor_to_bone`, `armature_deform.cc` at the pin): full weight
/// inside the lerped head→tail radius, quadratic decay to zero at
/// radius + falloff distance.
pub fn bone_envelope_weight(
    p: Vec3,
    head: Vec3,
    tail: Vec3,
    radius_head: f32,
    radius_tail: f32,
    falloff: f32,
) -> f32 {
    let axis = tail - head;
    let len = axis.length();
    let dir = if len > 1e-9 { axis / len } else { Vec3::Y };
    let height = (p - head).dot(dir);
    let (dist_sq, radius) = if height < 0.0 {
        ((p - head).length_squared(), radius_head)
    } else if height > len {
        ((p - tail).length_squared(), radius_tail)
    } else {
        let r = if len > 1e-12 {
            radius_head + (radius_tail - radius_head) * (height / len)
        } else {
            radius_head
        };
        ((p - head).length_squared() - height * height, r)
    };
    if dist_sq < radius * radius {
        return 1.0;
    }
    if falloff == 0.0 || dist_sq >= (radius + falloff) * (radius + falloff) {
        return 0.0;
    }
    let de = dist_sq.sqrt() - radius;
    (1.0 - (de * de) / (falloff * falloff)).clamp(0.0, 1.0)
}

/// Raw envelope factors per vertex per binding bone (before top-4
/// truncation): `bone_envelope_weight * bone.envelope_weight`, zero for
/// non-deform bones (Blender `dist_bone_deform` weight accumulation).
pub fn compute_envelope_factors(
    mesh: &PolyMesh,
    skel: &RigSkeleton,
    bone_names: &[String],
) -> Result<Vec<Vec<f32>>, String> {
    let bones: Vec<&crate::core::skeleton::RigBone> = bone_names
        .iter()
        .map(|id| {
            skel.bones
                .get(id)
                .ok_or_else(|| format!("[CHECK] envelope weights: missing bone '{id}'"))
        })
        .collect::<Result<_, _>>()?;
    let mut out = Vec::with_capacity(mesh.verts.len());
    for v in &mesh.verts {
        let p = Vec3::new(v.x as f32, v.y as f32, v.z as f32);
        out.push(
            bones
                .iter()
                .map(|b| {
                    if !b.deform || b.envelope_weight == 0.0 {
                        0.0
                    } else {
                        bone_envelope_weight(
                            p,
                            b.head,
                            b.tail,
                            b.head_radius,
                            b.tail_radius,
                            b.envelope_dist,
                        ) * b.envelope_weight
                    }
                })
                .collect(),
        );
    }
    Ok(out)
}

fn factors_to_vertex_weights(factors: &[f32]) -> VertexWeights {
    let mut idx: Vec<usize> = (0..factors.len()).filter(|&i| factors[i] > 1e-9).collect();
    idx.sort_by(|&a, &b| factors[b].total_cmp(&factors[a]));
    idx.truncate(4);
    let sum: f32 = idx.iter().map(|&i| factors[i]).sum();
    let mut vw = VertexWeights {
        bones: [0; 4],
        weights: [0.0; 4],
    };
    if sum <= 1e-9 {
        vw.weights[0] = 1.0;
        return vw;
    }
    for (slot, &bi) in idx.iter().enumerate() {
        vw.bones[slot] = bi;
        vw.weights[slot] = factors[bi] / sum;
    }
    vw
}

/// Top-4 normalized vertex weights purely from envelope factors.
pub fn compute_envelope_weights(
    mesh: &PolyMesh,
    skel: &RigSkeleton,
    bone_names: &[String],
) -> Result<Vec<VertexWeights>, String> {
    let factors = compute_envelope_factors(mesh, skel, bone_names)?;
    Ok(factors.iter().map(|f| factors_to_vertex_weights(f)).collect())
}

/// How envelope factors combine with vertex-group weights (kernel parity
/// K-RIG9; Blender `BONE_MULT_VG_ENV` + envelope fallback semantics).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EnvelopeMixMode {
    /// Envelope weights replace vertex-group weights entirely.
    Replace,
    /// Multiply VG weights by envelope factors on bones flagged
    /// `mult_vg_env` only (Blender per-bone flag), then renormalize.
    Multiply,
    /// Fallback: use envelope weights only where the VG total is ~zero
    /// (Blender's `deformed == false` envelope path).
    Fallback,
}

/// Mixes envelope factors into a binding copy (kernel parity K-RIG9).
pub fn mix_envelope_weights(
    binding: &SkinBinding,
    factors: &[Vec<f32>],
    skel: &RigSkeleton,
    mode: EnvelopeMixMode,
) -> Result<SkinBinding, String> {
    if factors.len() != binding.vertex_weights.len() {
        return Err(format!(
            "[CHECK] mix_envelope_weights: factors {} != verts {}",
            factors.len(),
            binding.vertex_weights.len()
        ));
    }
    let mut out = binding.clone();
    for (vi, vw) in out.vertex_weights.iter_mut().enumerate() {
        let fac = &factors[vi];
        match mode {
            EnvelopeMixMode::Replace => {
                *vw = factors_to_vertex_weights(fac);
            }
            EnvelopeMixMode::Multiply => {
                let mut sum = 0.0f32;
                for slot in 0..4 {
                    let bi = vw.bones[slot] as usize;
                    let bone_id = &binding.bone_names[bi];
                    let mult = skel
                        .bones
                        .get(bone_id)
                        .map(|b| b.mult_vg_env)
                        .unwrap_or(false);
                    if mult {
                        vw.weights[slot] *= fac[bi];
                    }
                    sum += vw.weights[slot];
                }
                if sum > 1e-9 {
                    for w in &mut vw.weights {
                        *w /= sum;
                    }
                }
            }
            EnvelopeMixMode::Fallback => {
                let total: f32 = vw.weights.iter().sum();
                if total <= 1e-4 {
                    *vw = factors_to_vertex_weights(fac);
                }
            }
        }
    }
    Ok(out)
}

/// Scale/shear-corrected DQS (kernel parity K-RIG9): rigid dual-quaternion
/// blend from each bone's polar rotation/translation, plus a blended
/// scale/shear correction `R_blend (S_blend - I) R_blend^T (p_rigid - c)`
/// around the weighted bone-pivot center `c`. For a single bone this
/// reproduces the full skin matrix exactly (including non-uniform scale);
/// Blender's pivot-dual-quaternion formulation is approximated by this
/// decomposition (documented deviation).
pub fn evaluate_dqs_skinning_scaled(
    mesh: &PolyMesh,
    skel: &RigSkeleton,
    poses: &BTreeMap<String, BoneWorldPose>,
    binding: &SkinBinding,
) -> Result<Vec<Vec3>, String> {
    if binding.vertex_weights.len() != mesh.verts.len() {
        return Err("[CHECK] DQS-scaled skinning: vertex count mismatch with SkinBinding".into());
    }
    struct BoneDq {
        dq: DualQuat,
        shear: glam::Mat3,
    }
    let mut bone_data: Vec<BoneDq> = Vec::with_capacity(binding.bone_names.len());
    let mut bone_pivots: Vec<Vec3> = Vec::with_capacity(binding.bone_names.len());
    for id in &binding.bone_names {
        let b = skel
            .bones
            .get(id)
            .ok_or_else(|| format!("[CHECK] DQS-scaled skinning: missing bone '{id}'"))?;
        let p = poses
            .get(id)
            .ok_or_else(|| format!("[CHECK] DQS-scaled skinning: missing pose for bone '{id}'"))?;
        let m = p.skin_mat;
        let lin = glam::Mat3::from_cols(
            Vec3::new(m.col(0).x, m.col(0).y, m.col(0).z),
            Vec3::new(m.col(1).x, m.col(1).y, m.col(1).z),
            Vec3::new(m.col(2).x, m.col(2).y, m.col(2).z),
        );
        let (rot_part, _) = crate::core::graph::skeleton::polar_parts(lin);
        let rot = crate::core::graph::skeleton::mat3_to_quat(rot_part);
        let t = Vec3::new(m.col(3).x, m.col(3).y, m.col(3).z);
        let shear = rot_part.transpose() * lin;
        bone_data.push(BoneDq {
            dq: DualQuat::from_rot_translation(rot, t),
            shear,
        });
        bone_pivots.push(p.world_head);
        let _ = b;
    }
    let mut out = Vec::with_capacity(mesh.verts.len());
    for (vi, v) in mesh.verts.iter().enumerate() {
        let p = Vec3::new(v.x as f32, v.y as f32, v.z as f32);
        let vw = binding.vertex_weights[vi];
        let mut acc = DualQuat::ZERO;
        let mut s_blend = glam::Mat3::ZERO;
        let mut pivot = Vec3::ZERO;
        let mut total_w = 0.0f32;
        for slot in 0..4 {
            let w = vw.weights[slot];
            if w <= 0.0 {
                continue;
            }
            let bi = vw.bones[slot] as usize;
            if total_w == 0.0 {
                let dq = &bone_data[bi].dq;
                acc.rot = Quat::from_xyzw(
                    dq.rot.x * w,
                    dq.rot.y * w,
                    dq.rot.z * w,
                    dq.rot.w * w,
                );
                acc.dual = dq.dual.map(|d| d * w);
            } else {
                acc.add_weighted(&bone_data[bi].dq, w);
            }
            s_blend += bone_data[bi].shear * w;
            pivot += bone_pivots[bi] * w;
            total_w += w;
        }
        if total_w <= 1e-8 {
            out.push(p);
            continue;
        }
        s_blend /= total_w;
        pivot /= total_w;
        acc.normalize_by(total_w);
        let (p_rigid, _) = acc.transform_point_and_normal(p, Vec3::Y);
        let r_blend = glam::Mat3::from_quat(acc.rot.normalize());
        let corrected =
            p_rigid + r_blend * (s_blend - glam::Mat3::IDENTITY) * r_blend.transpose() * (p_rigid - pivot);
        out.push(corrected);
    }
    Ok(out)
}

/// One stage of a multi-modifier deform stack (kernel parity K-RIG9;
/// Blender multi-modifier armature behaviour: sequential application with
/// per-vertex mask blending against the previous stage's result).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeformStackKind {
    Lbs,
    Dqs,
    DqsScaled,
    Cor,
    BBone,
    Envelope,
}

/// One deform-stack entry: skinning kind + influence + optional per-vertex
/// mask (`invert_mask` flips mask semantics, Blender `invert_vgroup`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeformStackEntry {
    pub kind: DeformStackKind,
    #[serde(default = "default_one_f32_skin")]
    pub influence: f32,
    #[serde(default)]
    pub mask: Option<Vec<f32>>,
    #[serde(default)]
    pub invert_mask: bool,
}

fn default_one_f32_skin() -> f32 {
    1.0
}

/// Evaluates a sequential multi-modifier deform stack: each stage skins the
/// previous stage's output (compounding transforms, as Blender multi
/// armature modifiers do), blended by per-vertex mask against the previous
/// result, then scaled toward the stage input by `influence`.
pub fn evaluate_deform_stack(
    mesh: &PolyMesh,
    skel: &RigSkeleton,
    poses: &BTreeMap<String, BoneWorldPose>,
    binding: &SkinBinding,
    stack: &[DeformStackEntry],
) -> Result<Vec<Vec3>, String> {
    if binding.vertex_weights.len() != mesh.verts.len() {
        return Err("[CHECK] deform stack: vertex count mismatch with SkinBinding".into());
    }
    let mut current: Vec<Vec3> = mesh
        .verts
        .iter()
        .map(|v| Vec3::new(v.x as f32, v.y as f32, v.z as f32))
        .collect();
    for entry in stack {
        let mut stage_mesh = mesh.clone();
        for (i, p) in current.iter().enumerate() {
            stage_mesh.verts[i].x = p.x as f64;
            stage_mesh.verts[i].y = p.y as f64;
            stage_mesh.verts[i].z = p.z as f64;
        }
        let staged = match entry.kind {
            DeformStackKind::Lbs => evaluate_lbs_skinning(&stage_mesh, poses, binding)?,
            DeformStackKind::Dqs => evaluate_dqs_skinning(&stage_mesh, skel, poses, binding)?,
            DeformStackKind::DqsScaled => {
                evaluate_dqs_skinning_scaled(&stage_mesh, skel, poses, binding)?
            }
            DeformStackKind::Cor => {
                let mut centers = crate::core::deform::gvb::compute_cor_centers(
                    mesh,
                    binding,
                    0.1,
                );
                if centers.len() != current.len() {
                    // No triangles to derive centers from: fall back to the
                    // current points (CoR degenerates to rigid-motion blend).
                    centers = current.clone();
                }
                crate::core::deform::gvb::evaluate_cor_skinning(
                    &stage_mesh,
                    poses,
                    binding,
                    &centers,
                )?
            }
            DeformStackKind::BBone => {
                use crate::core::graph::bbone::{compute_bbone_segments, deform_point_bbone};
                let segs: Vec<Option<crate::core::graph::bbone::BBoneSegmentSet>> = binding
                    .bone_names
                    .iter()
                    .map(|bn| compute_bbone_segments(skel, bn, poses).ok())
                    .collect();
                let mut out = Vec::with_capacity(current.len());
                for (vi, &p) in current.iter().enumerate() {
                    let vw = &binding.vertex_weights[vi];
                    let mut sum = Vec3::ZERO;
                    let mut wsum = 0.0f32;
                    for slot in 0..4 {
                        let w = vw.weights[slot];
                        if w <= 1e-6 {
                            continue;
                        }
                        let bi = vw.bones[slot] as usize;
                        if let Some(bname) = binding.bone_names.get(bi) {
                            if let (Some(bone), Some(pose)) = (skel.bones.get(bname), poses.get(bname)) {
                                let moved = match segs.get(bi).and_then(|s| s.as_ref()) {
                                    Some(set) => deform_point_bbone(bone, set, pose, p),
                                    None => pose.skin_mat.transform_point3(p),
                                };
                                sum += moved * w;
                                wsum += w;
                            }
                        }
                    }
                    out.push(if wsum > 1e-6 { sum / wsum } else { p });
                }
                out
            }
            DeformStackKind::Envelope => {
                let env_weights = compute_envelope_weights(&stage_mesh, skel, &binding.bone_names)?;
                let env_binding = SkinBinding {
                    part_name: binding.part_name.clone(),
                    bone_names: binding.bone_names.clone(),
                    vertex_weights: env_weights,
                };
                evaluate_lbs_skinning(&stage_mesh, poses, &env_binding)?
            }
        };
        let inf = entry.influence.clamp(0.0, 1.0);
        for i in 0..current.len() {
            let prevco_w = match &entry.mask {
                Some(mask) => {
                    let m = mask.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                    if entry.invert_mask {
                        m
                    } else {
                        1.0 - m
                    }
                }
                None => 0.0,
            };
            let blended = staged[i].lerp(current[i], prevco_w);
            current[i] = current[i].lerp(blended, inf);
        }
    }
    Ok(current)
}

/// Mean-value coordinates of point `p` w.r.t. a closed cage (Floater edge
/// formula for 3D: `w_j = Σ_{k∈N(j)} 2·tan(θ_jk/2)/|p−c_j|`, normalized).
/// Returns per-cage-vertex weights (dense, aligned with `cage_verts`).
/// Used by MeshDeform (kernel parity K-RIG12); Blender's harmonic cage
/// solve is approximated by MVC here (documented deviation).
pub fn cage_mean_value_weights(
    p: Vec3,
    cage_verts: &[Vec3],
    cage_faces: &[[usize; 3]],
) -> Vec<f32> {
    let n = cage_verts.len();
    let mut neighbors: Vec<std::collections::BTreeSet<usize>> = vec![Default::default(); n];
    for f in cage_faces {
        for k in 0..3 {
            let (a, b) = (f[k], f[(k + 1) % 3]);
            if a < n && b < n && a != b {
                neighbors[a].insert(b);
                neighbors[b].insert(a);
            }
        }
    }
    let mut w = vec![0.0f64; n];
    for j in 0..n {
        let cj = cage_verts[j];
        let r = (p - cj).length() as f64;
        if r < 1e-12 {
            let mut unit = vec![0.0f32; n];
            unit[j] = 1.0;
            return unit;
        }
        let mut sum = 0.0f64;
        for &k in &neighbors[j] {
            let v1 = cj - p;
            let v2 = cage_verts[k] - p;
            let l1 = v1.length() as f64;
            let l2 = v2.length() as f64;
            if l1 < 1e-12 || l2 < 1e-12 {
                continue;
            }
            let cos_t = ((v1.dot(v2) as f64) / (l1 * l2)).clamp(-1.0, 1.0);
            let theta = cos_t.acos();
            sum += 2.0 * (theta * 0.5).tan();
        }
        w[j] = sum / r;
    }
    let total: f64 = w.iter().sum();
    if total.abs() > 1e-18 {
        for wi in &mut w {
            *wi /= total;
        }
    }
    w.into_iter().map(|v| v as f32).collect()
}

/// Axis-aligned bounding box cage around `mesh` expanded by `margin`
/// (8 corners, 12 triangles) for MeshDeform binding.
pub fn bounding_box_cage(mesh: &PolyMesh, margin: f32) -> (Vec<Vec3>, Vec<[usize; 3]>) {
    let mut mn = Vec3::splat(f32::INFINITY);
    let mut mx = Vec3::splat(f32::NEG_INFINITY);
    for v in &mesh.verts {
        let p = Vec3::new(v.x as f32, v.y as f32, v.z as f32);
        mn = mn.min(p);
        mx = mx.max(p);
    }
    if !mn.is_finite() {
        mn = Vec3::ZERO;
        mx = Vec3::ONE;
    }
    let m = Vec3::splat(margin.max(0.0));
    let (mn, mx) = (mn - m, mx + m);
    let verts = vec![
        Vec3::new(mn.x, mn.y, mn.z),
        Vec3::new(mx.x, mn.y, mn.z),
        Vec3::new(mx.x, mx.y, mn.z),
        Vec3::new(mn.x, mx.y, mn.z),
        Vec3::new(mn.x, mn.y, mx.z),
        Vec3::new(mx.x, mn.y, mx.z),
        Vec3::new(mx.x, mx.y, mx.z),
        Vec3::new(mn.x, mx.y, mx.z),
    ];
    let faces = vec![
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [2, 3, 7],
        [2, 7, 6],
        [1, 2, 6],
        [1, 6, 5],
        [0, 4, 7],
        [0, 7, 3],
    ];
    (verts, faces)
}

/// MeshDeform binding: per-vertex MVC weights over cage vertices.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshDeformBinding {
    pub cage_verts: Vec<Vec3>,
    pub cage_faces: Vec<[usize; 3]>,
    /// Dense per-vertex cage weights (aligned with cage_verts).
    pub weights: Vec<Vec<f32>>,
}

/// Binds a mesh to a cage with mean-value coordinates (kernel parity K-RIG12).
pub fn bind_mesh_deform(
    mesh: &PolyMesh,
    cage_verts: &[Vec3],
    cage_faces: &[[usize; 3]],
) -> Result<MeshDeformBinding, String> {
    if cage_verts.len() < 4 || cage_faces.is_empty() {
        return Err("[CHECK] mesh deform: cage needs verts and faces".into());
    }
    let weights = mesh
        .verts
        .iter()
        .map(|v| {
            cage_mean_value_weights(
                Vec3::new(v.x as f32, v.y as f32, v.z as f32),
                cage_verts,
                cage_faces,
            )
        })
        .collect();
    Ok(MeshDeformBinding {
        cage_verts: cage_verts.to_vec(),
        cage_faces: cage_faces.to_vec(),
        weights,
    })
}

/// Evaluates MeshDeform: `p' = Σ w_j·c'_j + (p − Σ w_j·c_j)` (translation
/// invariant MVC interpolation of the posed cage).
pub fn evaluate_mesh_deform(
    mesh: &PolyMesh,
    binding: &MeshDeformBinding,
    cage_posed: &[Vec3],
) -> Result<Vec<Vec3>, String> {
    if cage_posed.len() != binding.cage_verts.len() {
        return Err("[CHECK] mesh deform: posed cage size mismatch".into());
    }
    if binding.weights.len() != mesh.verts.len() {
        return Err("[CHECK] mesh deform: binding vertex count mismatch".into());
    }
    let mut out = Vec::with_capacity(mesh.verts.len());
    for (vi, v) in mesh.verts.iter().enumerate() {
        let p = Vec3::new(v.x as f32, v.y as f32, v.z as f32);
        let mut posed = Vec3::ZERO;
        let mut rest_blend = Vec3::ZERO;
        for (j, &w) in binding.weights[vi].iter().enumerate() {
            posed += cage_posed[j] * w;
            rest_blend += binding.cage_verts[j] * w;
        }
        out.push(posed + (p - rest_blend));
    }
    Ok(out)
}

/// SurfaceDeform binding: nearest target triangle + barycentric coords.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceDeformPin {
    pub tri: [usize; 3],
    pub bary: [f32; 3],
}

fn closest_point_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (Vec3, [f32; 3]) {
    // Ericson-style closest point with barycentric output.
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = if d1 - d3 != 0.0 { d1 / (d1 - d3) } else { 0.0 };
        return (a + ab * v, [1.0 - v, v, 0.0]);
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = if d2 - d6 != 0.0 { d2 / (d2 - d6) } else { 0.0 };
        return (a + ac * w, [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = if (d4 - d3) - (d5 - d6) != 0.0 {
            (d4 - d3) / ((d4 - d3) - (d5 - d6))
        } else {
            0.0
        };
        return (b + (c - b) * w, [0.0, 1.0 - w, w]);
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    (a + ab * v + ac * w, [1.0 - v - w, v, w])
}

/// Binds each mesh vertex to its nearest target triangle (kernel parity
/// K-RIG12 SurfaceDeform). Target faces are index triples into `target_verts`.
pub fn bind_surface_deform(
    mesh: &PolyMesh,
    target_verts: &[Vec3],
    target_faces: &[[usize; 3]],
) -> Result<Vec<SurfaceDeformPin>, String> {
    if target_faces.is_empty() {
        return Err("[CHECK] surface deform: target has no faces".into());
    }
    let mut out = Vec::with_capacity(mesh.verts.len());
    for v in &mesh.verts {
        let p = Vec3::new(v.x as f32, v.y as f32, v.z as f32);
        let mut best: Option<(f32, [usize; 3], [f32; 3])> = None;
        for tri in target_faces {
            let (a, b, c) = (
                target_verts[tri[0]],
                target_verts[tri[1]],
                target_verts[tri[2]],
            );
            let (closest, bary) = closest_point_triangle(p, a, b, c);
            let d = (p - closest).length_squared();
            if best.is_none_or(|(bd, _, _)| d < bd) {
                best = Some((d, *tri, bary));
            }
        }
        let (_, tri, bary) = best.unwrap();
        out.push(SurfaceDeformPin { tri, bary });
    }
    Ok(out)
}

/// Evaluates SurfaceDeform: `p' = Σ bary_i·posed_i + (p − Σ bary_i·rest_i)`.
pub fn evaluate_surface_deform(
    mesh: &PolyMesh,
    pins: &[SurfaceDeformPin],
    target_rest: &[Vec3],
    target_posed: &[Vec3],
) -> Result<Vec<Vec3>, String> {
    if pins.len() != mesh.verts.len() || target_rest.len() != target_posed.len() {
        return Err("[CHECK] surface deform: pin/rest/posed size mismatch".into());
    }
    let mut out = Vec::with_capacity(mesh.verts.len());
    for (vi, pin) in pins.iter().enumerate() {
        let p = Vec3::new(
            mesh.verts[vi].x as f32,
            mesh.verts[vi].y as f32,
            mesh.verts[vi].z as f32,
        );
        let mut posed = Vec3::ZERO;
        let mut rest = Vec3::ZERO;
        for k in 0..3 {
            posed += target_posed[pin.tri[k]] * pin.bary[k];
            rest += target_rest[pin.tri[k]] * pin.bary[k];
        }
        out.push(posed + (p - rest));
    }
    Ok(out)
}

/// WeightVG Edit remap falloff (Blender `WeightVGEdit` falloffs subset).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WeightEditFalloff {
    Linear,
    Smooth,
}

/// WeightVG Edit: remaps every weight through `[min, max]` with the given
/// falloff, then renormalizes per vertex (kernel parity K-RIG12).
pub fn weight_vg_edit(
    binding: &mut SkinBinding,
    min_w: f32,
    max_w: f32,
    falloff: WeightEditFalloff,
) {
    let span = (max_w - min_w).max(1e-9);
    for vw in &mut binding.vertex_weights {
        for w in &mut vw.weights {
            let t = ((*w - min_w) / span).clamp(0.0, 1.0);
            *w = match falloff {
                WeightEditFalloff::Linear => t,
                WeightEditFalloff::Smooth => t * t * (3.0 - 2.0 * t),
            };
        }
        let sum: f32 = vw.weights.iter().sum();
        if sum > 1e-9 {
            for w in &mut vw.weights {
                *w /= sum;
            }
        }
    }
}

/// How two bindings' weights combine (Blender WeightVGMix modes subset).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WeightMixMode {
    Add,
    Subtract,
    Multiply,
    Average,
}

/// WeightVG Mix: combines `other` into `binding` per bone (bone lists must
/// match), then renormalizes per vertex (kernel parity K-RIG12).
pub fn weight_vg_mix(
    binding: &mut SkinBinding,
    other: &SkinBinding,
    factor: f32,
    mode: WeightMixMode,
) -> Result<(), String> {
    if binding.bone_names != other.bone_names
        || binding.vertex_weights.len() != other.vertex_weights.len()
    {
        return Err("[CHECK] weight_vg_mix: bone lists or vertex counts differ".into());
    }
    let f = factor.clamp(0.0, 1.0);
    for (a, b) in binding
        .vertex_weights
        .iter_mut()
        .zip(&other.vertex_weights)
    {
        // Dense combine over the union of slots, then top-4 renormalize.
        // Zero-weight slots are padding and must not overwrite real entries.
        let mut dense = vec![0.0f32; binding.bone_names.len()];
        for slot in 0..4 {
            if a.weights[slot] > 1e-9 {
                dense[a.bones[slot] as usize] = a.weights[slot];
            }
        }
        for slot in 0..4 {
            let ob_w = b.weights[slot];
            if ob_w <= 1e-9 && mode != WeightMixMode::Multiply {
                continue;
            }
            let ob = b.bones[slot] as usize;
            let cur = dense[ob];
            dense[ob] = match mode {
                WeightMixMode::Add => cur + ob_w * f,
                WeightMixMode::Subtract => cur - ob_w * f,
                WeightMixMode::Multiply => cur * (1.0 + (ob_w - 1.0) * f),
                WeightMixMode::Average => cur + (ob_w - cur) * f,
            };
        }
        *a = factors_to_vertex_weights(&dense);
    }
    Ok(())
}

/// WeightVG Proximity: weights from envelope-style falloff to bone segments
/// with the given proximity range (kernel parity K-RIG12; Blender measures
/// distance to a target object — bone segments are the available proxy).
pub fn weight_vg_proximity(
    binding: &mut SkinBinding,
    mesh: &PolyMesh,
    skel: &RigSkeleton,
    range: f32,
) -> Result<(), String> {
    let bones: Vec<&crate::core::skeleton::RigBone> = binding
        .bone_names
        .iter()
        .map(|id| {
            skel.bones
                .get(id)
                .ok_or_else(|| format!("[CHECK] weight_vg_proximity: missing bone '{id}'"))
        })
        .collect::<Result<_, _>>()?;
    for (vi, v) in mesh.verts.iter().enumerate() {
        let p = Vec3::new(v.x as f32, v.y as f32, v.z as f32);
        let factors: Vec<f32> = bones
            .iter()
            .map(|b| bone_envelope_weight(p, b.head, b.tail, 0.0, 0.0, range))
            .collect();
        if let Some(vw) = binding.vertex_weights.get_mut(vi) {
            *vw = factors_to_vertex_weights(&factors);
        }
    }
    Ok(())
}

/// Per-vertex mask (weight of `bone_name`) for deform-stack masking
/// (kernel parity K-RIG12 Mask modifier support).
pub fn bone_weight_mask(binding: &SkinBinding, bone_name: &str) -> Result<Vec<f32>, String> {
    let Some(slot) = binding.bone_names.iter().position(|n| n == bone_name) else {
        return Err(format!("[CHECK] bone_weight_mask: bone '{bone_name}' not in binding"));
    };
    Ok(binding
        .vertex_weights
        .iter()
        .map(|vw| {
            let mut s = 0.0f32;
            for k in 0..4 {
                if vw.bones[k] == slot {
                    s += vw.weights[k];
                }
            }
            s
        })
        .collect())
}

/// Brush falloff by normalized stroke distance (kernel parity K-RIG13).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WeightFalloff {
    /// Spherical cap `sqrt(1-u²)`.
    Sphere,
    /// Linear `1-u`.
    Linear,
    /// Smoothstep of `1-u`.
    Smooth,
    /// Constant 1 inside the radius.
    Constant,
}

impl WeightFalloff {
    pub fn evaluate(self, u: f32) -> f32 {
        let u = u.clamp(0.0, 1.0);
        match self {
            WeightFalloff::Sphere => (1.0 - u * u).max(0.0).sqrt(),
            WeightFalloff::Linear => 1.0 - u,
            WeightFalloff::Smooth => {
                let t = 1.0 - u;
                t * t * (3.0 - 2.0 * t)
            }
            WeightFalloff::Constant => 1.0,
        }
    }
}

/// Weight paint brush modes (Blender weight paint brushes subset).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WeightBrushMode {
    /// Mix toward the brush strength value.
    Mix,
    Add,
    Subtract,
    /// Blur toward the neighbor average of the target bone weight.
    Blur,
    /// Average with neighbors (same kernel as Blur in this substrate).
    Average,
    /// Smear: pull weights from the neighbor behind the stroke direction.
    Smear,
    /// Linear gradient across the stroke direction (strength = max value).
    GradientLinear,
}

fn vertex_normals_of(mesh: &PolyMesh) -> Vec<Vec3> {
    let mut normals = vec![Vec3::ZERO; mesh.verts.len()];
    let pos: Vec<Vec3> = mesh
        .verts
        .iter()
        .map(|v| Vec3::new(v.x as f32, v.y as f32, v.z as f32))
        .collect();
    for fi in 0..mesh.faces.len() {
        for tri in mesh.triangulate_face_corners(fi) {
            let f = &mesh.faces[fi].verts;
            let (a, b, c) = (pos[f[tri[0]]], pos[f[tri[1]]], pos[f[tri[2]]]);
            let n = (b - a).cross(c - a);
            normals[f[tri[0]]] += n;
            normals[f[tri[1]]] += n;
            normals[f[tri[2]]] += n;
        }
    }
    normals.iter().map(|n| n.normalize_or_zero()).collect()
}

fn mesh_adjacency(mesh: &PolyMesh) -> Vec<Vec<usize>> {
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); mesh.verts.len()];
    for face in &mesh.faces {
        let m = face.verts.len();
        for i in 0..m {
            let (a, b) = (face.verts[i], face.verts[(i + 1) % m]);
            if a < adj.len() && b < adj.len() && a != b {
                if !adj[a].contains(&b) {
                    adj[a].push(b);
                }
                if !adj[b].contains(&a) {
                    adj[b].push(a);
                }
            }
        }
    }
    adj
}

fn dense_weights_of(vw: &VertexWeights, bone_slot: usize) -> f32 {
    let mut s = 0.0f32;
    for k in 0..4 {
        if vw.bones[k] == bone_slot {
            s += vw.weights[k];
        }
    }
    s
}

fn set_dense_weight(vw: &mut VertexWeights, bone_slot: usize, value: f32, bone_count: usize) {
    let mut dense = vec![0.0f32; bone_count];
    for k in 0..4 {
        if vw.weights[k] > 0.0 {
            dense[vw.bones[k] as usize] += vw.weights[k];
        }
    }
    dense[bone_slot] = value.clamp(0.0, 1.0);
    *vw = factors_to_vertex_weights(&dense);
}

/// Applies a weight-paint brush stroke to `binding` (kernel parity K-RIG13).
/// `stroke` is the brush path (polyline centers); distance is measured to
/// the path. `view_dir` enables backface culling when `Some` (vertices
/// whose normal points away from the viewer are skipped). `vertex_mask`
/// restricts painting to selected vertices when `Some`.
#[allow(clippy::too_many_arguments)]
pub fn weight_paint_stroke(
    binding: &mut SkinBinding,
    mesh: &PolyMesh,
    stroke: &[Vec3],
    radius: f32,
    falloff: WeightFalloff,
    mode: WeightBrushMode,
    bone_slot: usize,
    strength: f32,
    view_dir: Option<Vec3>,
    vertex_mask: Option<&[bool]>,
) -> Result<(), String> {
    if stroke.is_empty() {
        return Err("[CHECK] weight_paint_stroke: stroke path is empty".into());
    }
    if !(radius > 0.0) || !radius.is_finite() {
        return Err(format!("[CHECK] weight_paint_stroke: radius must be > 0 (got {radius})"));
    }
    if bone_slot >= binding.bone_names.len() {
        return Err("[CHECK] weight_paint_stroke: bone slot out of range".into());
    }
    if let Some(mask) = vertex_mask {
        if mask.len() != mesh.verts.len() {
            return Err("[CHECK] weight_paint_stroke: vertex mask length mismatch".into());
        }
    }
    let normals = if view_dir.is_some() {
        vertex_normals_of(mesh)
    } else {
        Vec::new()
    };
    let adjacency = if matches!(mode, WeightBrushMode::Blur | WeightBrushMode::Average | WeightBrushMode::Smear) {
        mesh_adjacency(mesh)
    } else {
        Vec::new()
    };
    let stroke_dir = if stroke.len() >= 2 {
        (stroke[stroke.len() - 1] - stroke[0]).normalize_or_zero()
    } else {
        Vec3::X
    };
    let origin = stroke[0];
    let grad_axis = if stroke_dir.length_squared() > 1e-12 {
        stroke_dir
    } else {
        Vec3::X
    };
    let bone_count = binding.bone_names.len();
    let old_weights: Vec<f32> = binding
        .vertex_weights
        .iter()
        .map(|vw| dense_weights_of(vw, bone_slot))
        .collect();
    for vi in 0..mesh.verts.len() {
        if vertex_mask.is_some_and(|m| !m[vi]) {
            continue;
        }
        if let Some(vd) = view_dir {
            if normals[vi].dot(vd.normalize_or_zero()) < 0.0 {
                continue;
            }
        }
        let p = Vec3::new(
            mesh.verts[vi].x as f32,
            mesh.verts[vi].y as f32,
            mesh.verts[vi].z as f32,
        );
        let dist = if stroke.len() == 1 {
            (p - stroke[0]).length()
        } else {
            stroke
                .windows(2)
                .map(|w| point_segment_distance(p, w[0], w[1]))
                .fold(f32::INFINITY, f32::min)
        };
        if dist >= radius {
            continue;
        }
        let f = falloff.evaluate(dist / radius);
        let cur = old_weights[vi];
        let new_w = match mode {
            WeightBrushMode::Mix => cur + (strength - cur) * f,
            WeightBrushMode::Add => (cur + strength * f).clamp(0.0, 1.0),
            WeightBrushMode::Subtract => (cur - strength * f).clamp(0.0, 1.0),
            WeightBrushMode::Blur | WeightBrushMode::Average => {
                let neigh = &adjacency[vi];
                if neigh.is_empty() {
                    cur
                } else {
                    let avg: f32 =
                        neigh.iter().map(|&ni| old_weights[ni]).sum::<f32>() / neigh.len() as f32;
                    cur + (avg - cur) * (f * strength.clamp(0.0, 1.0))
                }
            }
            WeightBrushMode::Smear => {
                let neigh = &adjacency[vi];
                if neigh.is_empty() {
                    cur
                } else {
                    let src_point = p - grad_axis * radius * 0.5;
                    let best = neigh
                        .iter()
                        .min_by_key(|&&ni| {
                            let q = Vec3::new(
                                mesh.verts[ni].x as f32,
                                mesh.verts[ni].y as f32,
                                mesh.verts[ni].z as f32,
                            );
                            ((q - src_point).length_squared() * 1e6) as i64
                        })
                        .copied();
                    match best {
                        Some(ni) => cur + (old_weights[ni] - cur) * (f * strength.clamp(0.0, 1.0)),
                        None => cur,
                    }
                }
            }
            WeightBrushMode::GradientLinear => {
                let t = ((p - origin).dot(grad_axis) / radius).clamp(0.0, 1.0);
                cur + (strength * t - cur) * f
            }
        };
        set_dense_weight(&mut binding.vertex_weights[vi], bone_slot, new_w, bone_count);
    }
    Ok(())
}

/// Vertex selection mask from selected faces (verts touching any listed face).
pub fn selection_mask_from_faces(mesh: &PolyMesh, face_ids: &[usize]) -> Vec<bool> {
    let mut mask = vec![false; mesh.verts.len()];
    for &fi in face_ids {
        if let Some(face) = mesh.faces.get(fi) {
            for &v in &face.verts {
                if v < mask.len() {
                    mask[v] = true;
                }
            }
        }
    }
    mask
}

/// Renormalizes every vertex's weights to sum 1 (zero-sum falls back to
/// slot 0 = 1.0, consistent with the other weight computations here).
pub fn normalize_all_weights(binding: &mut SkinBinding) {
    for vw in &mut binding.vertex_weights {
        let sum: f32 = vw.weights.iter().sum();
        if sum > 1e-9 {
            for w in &mut vw.weights {
                *w /= sum;
            }
        } else {
            vw.bones = [0; 4];
            vw.weights = [1.0, 0.0, 0.0, 0.0];
        }
    }
}

/// Removes weights below `threshold`, then renormalizes (hygiene Clean).
pub fn clean_weights(binding: &mut SkinBinding, threshold: f32) {
    for vw in &mut binding.vertex_weights {
        for w in &mut vw.weights {
            if *w < threshold {
                *w = 0.0;
            }
        }
    }
    normalize_all_weights(binding);
}

/// Limits influences per vertex to the top `max_influences` (1..=4).
pub fn limit_total_weights(binding: &mut SkinBinding, max_influences: usize) {
    let keep = max_influences.clamp(1, 4);
    let nb = binding.bone_names.len();
    for vw in &mut binding.vertex_weights {
        let mut dense = vec![0.0f32; nb];
        for k in 0..4 {
            if vw.weights[k] > 0.0 {
                dense[vw.bones[k] as usize] += vw.weights[k];
            }
        }
        let mut idx: Vec<usize> = (0..nb).filter(|&i| dense[i] > 0.0).collect();
        idx.sort_by(|&a, &b| dense[b].total_cmp(&dense[a]));
        idx.truncate(keep);
        let sum: f32 = idx.iter().map(|&i| dense[i]).sum();
        let mut out = VertexWeights {
            bones: [0; 4],
            weights: [0.0; 4],
        };
        if sum > 1e-9 {
            for (slot, &bi) in idx.iter().enumerate() {
                out.bones[slot] = bi;
                out.weights[slot] = dense[bi] / sum;
            }
        } else {
            out.weights[0] = 1.0;
        }
        *vw = out;
    }
}

/// Quantizes weights to multiples of `1/steps`, then renormalizes.
pub fn quantize_weights(binding: &mut SkinBinding, steps: u32) {
    let steps = steps.max(1) as f32;
    for vw in &mut binding.vertex_weights {
        for w in &mut vw.weights {
            *w = (*w * steps).round() / steps;
        }
    }
    normalize_all_weights(binding);
}

/// Levels remap (Blender WeightVG Levels): input range `[min_in, max_in]`
/// (gamma `mid` as exponent denominator) mapped into `[min_out, max_out]`,
/// then renormalized.
pub fn levels_weights(
    binding: &mut SkinBinding,
    min_in: f32,
    max_in: f32,
    gamma: f32,
    min_out: f32,
    max_out: f32,
) {
    let span = (max_in - min_in).max(1e-9);
    let g = gamma.clamp(0.01, 10.0);
    for vw in &mut binding.vertex_weights {
        for w in &mut vw.weights {
            let t = ((*w - min_in) / span).clamp(0.0, 1.0);
            *w = min_out + (max_out - min_out) * t.powf(1.0 / g);
        }
    }
    normalize_all_weights(binding);
}

/// Zeroes one bone's weights below `threshold` (prune), then renormalizes.
pub fn prune_bone_weights(binding: &mut SkinBinding, bone_name: &str, threshold: f32) {
    let Some(slot) = binding.bone_names.iter().position(|n| n == bone_name) else {
        return;
    };
    for vw in &mut binding.vertex_weights {
        for k in 0..4 {
            if vw.bones[k] == slot && vw.weights[k] < threshold {
                vw.weights[k] = 0.0;
            }
        }
    }
    normalize_all_weights(binding);
}

/// Computes X-mirror vertex pairs by nearest mirrored position
/// (topology-independent mirror fallback used by `mirror_weights`).
pub fn compute_mirror_pairs(mesh: &PolyMesh, axis: char, tolerance: f32) -> std::collections::BTreeMap<usize, usize> {
    let axis = axis.to_ascii_lowercase();
    let mirror = |p: Vec3| -> Vec3 {
        match axis {
            'x' => Vec3::new(-p.x, p.y, p.z),
            'y' => Vec3::new(p.x, -p.y, p.z),
            _ => Vec3::new(p.x, p.y, -p.z),
        }
    };
    let positions: Vec<Vec3> = mesh
        .verts
        .iter()
        .map(|v| Vec3::new(v.x as f32, v.y as f32, v.z as f32))
        .collect();
    let mut pairs = std::collections::BTreeMap::new();
    for (i, &p) in positions.iter().enumerate() {
        let target = mirror(p);
        let mut best: Option<(usize, f32)> = None;
        for (j, &q) in positions.iter().enumerate() {
            let d = (q - target).length();
            if best.is_none_or(|(_, bd)| d < bd) {
                best = Some((j, d));
            }
        }
        if let Some((j, d)) = best {
            if d <= tolerance && j != i {
                pairs.insert(i, j);
            }
        }
    }
    pairs
}

/// Mirror Weights: copies `src_bone` weights from each vertex to the
/// mirrored vertex's `dst_bone` weight (pairs from
/// [`compute_mirror_pairs`] or topology correspondence), then renormalizes.
pub fn mirror_weights(
    binding: &mut SkinBinding,
    pairs: &std::collections::BTreeMap<usize, usize>,
    src_bone: &str,
    dst_bone: &str,
) -> Result<(), String> {
    let src_slot = binding
        .bone_names
        .iter()
        .position(|n| n == src_bone)
        .ok_or_else(|| format!("[CHECK] mirror_weights: bone '{src_bone}' not in binding"))?;
    let dst_slot = binding
        .bone_names
        .iter()
        .position(|n| n == dst_bone)
        .ok_or_else(|| format!("[CHECK] mirror_weights: bone '{dst_bone}' not in binding"))?;
    let nb = binding.bone_names.len();
    let snapshot: Vec<f32> = binding
        .vertex_weights
        .iter()
        .map(|vw| dense_weights_of(vw, src_slot))
        .collect();
    for (&src_vi, &dst_vi) in pairs {
        if src_vi >= snapshot.len() || dst_vi >= binding.vertex_weights.len() {
            continue;
        }
        let value = snapshot[src_vi];
        set_dense_weight(&mut binding.vertex_weights[dst_vi], dst_slot, value, nb);
    }
    Ok(())
}

/// Weight transfer mode (Blender Transfer Weights subsets).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WeightTransferMode {
    NearestVertex,
    NearestFaceInterpolated,
    Projected,
    Topology,
}

/// Transfers skin weights from `src_binding` (on `src_mesh`) onto a new
/// binding for `dst_mesh` over `dst_bone_names`, matching bones by name
/// (kernel parity K-RIG13). `Projected` casts along ±vertex normal and
/// falls back to nearest-face interpolation; `Topology` requires equal
/// vertex counts (per-index copy).
pub fn transfer_weights(
    src_mesh: &PolyMesh,
    src_binding: &SkinBinding,
    dst_mesh: &PolyMesh,
    dst_bone_names: &[String],
    mode: WeightTransferMode,
) -> Result<SkinBinding, String> {
    if src_binding.vertex_weights.len() != src_mesh.verts.len() {
        return Err("[CHECK] transfer_weights: source binding/mesh size mismatch".into());
    }
    if dst_bone_names.is_empty() {
        return Err("[CHECK] transfer_weights: destination bone list is empty".into());
    }
    // Map dst bone name -> src bone slot (None = bone absent in source).
    let src_slot_of: Vec<Option<usize>> = dst_bone_names
        .iter()
        .map(|name| src_binding.bone_names.iter().position(|n| n == name))
        .collect();
    let src_dense = |vi: usize| -> Vec<f32> {
        src_slot_of
            .iter()
            .map(|slot| match slot {
                Some(si) => dense_weights_of(&src_binding.vertex_weights[vi], *si),
                None => 0.0,
            })
            .collect()
    };
    let src_pos: Vec<Vec3> = src_mesh
        .verts
        .iter()
        .map(|v| Vec3::new(v.x as f32, v.y as f32, v.z as f32))
        .collect();
    let dst_pos: Vec<Vec3> = dst_mesh
        .verts
        .iter()
        .map(|v| Vec3::new(v.x as f32, v.y as f32, v.z as f32))
        .collect();
    // Source triangles (corner-index triples).
    let mut src_tris: Vec<[usize; 3]> = Vec::new();
    for fi in 0..src_mesh.faces.len() {
        for tri in src_mesh.triangulate_face_corners(fi) {
            let f = &src_mesh.faces[fi].verts;
            src_tris.push([f[tri[0]], f[tri[1]], f[tri[2]]]);
        }
    }
    let dst_normals = vertex_normals_of(dst_mesh);

    let mut dense_out: Vec<Vec<f32>> = Vec::with_capacity(dst_pos.len());
    match mode {
        WeightTransferMode::Topology => {
            if src_pos.len() != dst_pos.len() {
                return Err(format!(
                    "[CHECK] transfer_weights: topology mode needs equal vertex counts ({} vs {})",
                    src_pos.len(),
                    dst_pos.len()
                ));
            }
            for vi in 0..dst_pos.len() {
                dense_out.push(src_dense(vi));
            }
        }
        WeightTransferMode::NearestVertex => {
            for &p in &dst_pos {
                let mut best = (usize::MAX, f32::INFINITY);
                for (si, &q) in src_pos.iter().enumerate() {
                    let d = (p - q).length_squared();
                    if d < best.1 {
                        best = (si, d);
                    }
                }
                dense_out.push(if best.0 == usize::MAX {
                    src_dense(0)
                } else {
                    src_dense(best.0)
                });
            }
        }
        WeightTransferMode::NearestFaceInterpolated | WeightTransferMode::Projected => {
            for (vi, &p) in dst_pos.iter().enumerate() {
                let mut best: Option<(f32, [f32; 3], [usize; 3])> = None;
                for tri in &src_tris {
                    let (a, b, c) = (src_pos[tri[0]], src_pos[tri[1]], src_pos[tri[2]]);
                    let (closest, bary) = closest_point_triangle(p, a, b, c);
                    let d = (p - closest).length_squared();
                    if best.is_none_or(|(bd, _, _)| d < bd) {
                        best = Some((d, bary, *tri));
                    }
                }
                let mut chosen = best;
                if mode == WeightTransferMode::Projected {
                    // Re-pick by ray hit along ±dst normal (nearest hit wins).
                    let n = dst_normals[vi];
                    if n.length_squared() > 1e-9 {
                        let mut ray_best: Option<(f32, [f32; 3], [usize; 3])> = None;
                        for tri in &src_tris {
                            for sgn in [1.0f32, -1.0f32] {
                                let dir = n * sgn;
                                let (a, b, c) =
                                    (src_pos[tri[0]], src_pos[tri[1]], src_pos[tri[2]]);
                                // Ray-plane barycentric via closest-point trick:
                                // project p onto the triangle along dir.
                                let denom = dir.dot((b - a).cross(c - a));
                                if denom.abs() < 1e-12 {
                                    continue;
                                }
                                let t = (a - p).dot((b - a).cross(c - a)) / denom;
                                if t < 0.0 {
                                    continue;
                                }
                                let hit = p + dir * t;
                                let (_, bary) = closest_point_triangle(hit, a, b, c);
                                let rec = a * bary[0] + b * bary[1] + c * bary[2];
                                if (hit - rec).length_squared() > 1e-6 {
                                    continue;
                                }
                                if ray_best.is_none_or(|(bd, _, _)| t < bd) {
                                    ray_best = Some((t, bary, *tri));
                                }
                            }
                        }
                        if ray_best.is_some() {
                            chosen = ray_best;
                        }
                    }
                }
                match chosen {
                    Some((_, bary, tri)) => {
                        let mut dense = vec![0.0f32; dst_bone_names.len()];
                        for k in 0..3 {
                            let sd = src_dense(tri[k]);
                            for (di, &slot) in src_slot_of.iter().enumerate() {
                                if slot.is_some() {
                                    dense[di] += sd[di] * bary[k];
                                }
                            }
                        }
                        dense_out.push(dense);
                    }
                    None => dense_out.push(vec![0.0; dst_bone_names.len()]),
                }
            }
        }
    }
    Ok(SkinBinding {
        part_name: src_binding.part_name.clone(),
        bone_names: dst_bone_names.to_vec(),
        vertex_weights: dense_out.iter().map(|f| factors_to_vertex_weights(f)).collect(),
    })
}

/// Mesh-aware twist bake: inserts twist bones (see
/// `bake_twist_bones_skeleton`) and redistributes weights using actual
/// vertex positions projected onto the limb segment.
pub fn bake_twist_bones_for_mesh(
    skel: &mut RigSkeleton,
    bindings: &mut [SkinBinding],
    mesh: &PolyMesh,
    bone: &str,
    count: usize,
) -> Result<Vec<String>, String> {
    let k = count.clamp(1, 6);
    let twist_ids = bake_twist_bones_insert_only(skel, bone, k)?;
    let (head, tail) = {
        let b = &skel.bones[bone];
        (b.head, b.tail)
    };
    let axis = tail - head;
    let len = axis.length().max(1e-9);
    let dir = axis / len;
    for binding in bindings.iter_mut() {
        let Some(limb_slot) = binding.bone_names.iter().position(|n| n == bone) else {
            continue;
        };
        for tid in &twist_ids {
            if !binding.bone_names.contains(tid) {
                binding.bone_names.push(tid.clone());
            }
        }
        let twist_slots: Vec<usize> = twist_ids
            .iter()
            .map(|tid| binding.bone_names.iter().position(|n| n == tid).unwrap())
            .collect();
        for (vi, vw) in binding.vertex_weights.iter_mut().enumerate() {
            let Some(slot) = (0..4).find(|&s| vw.bones[s] == limb_slot && vw.weights[s] > 1e-9) else {
                continue;
            };
            let w = vw.weights[slot];
            let p = Vec3::new(
                mesh.verts[vi].x as f32,
                mesh.verts[vi].y as f32,
                mesh.verts[vi].z as f32,
            );
            let u = ((p - head).dot(dir) / len).clamp(0.0, 0.9999);
            let bin = ((u * k as f32).floor() as usize).min(k - 1);
            vw.bones[slot] = twist_slots[bin];
            let _ = w;
        }
    }
    Ok(twist_ids)
}

fn bake_twist_bones_insert_only(
    skel: &mut RigSkeleton,
    bone: &str,
    k: usize,
) -> Result<Vec<String>, String> {
    let limb = skel
        .bones
        .get(bone)
        .ok_or_else(|| format!("[CHECK] bake_twist_bones: bone '{bone}' does not exist"))?
        .clone();
    let (head, tail) = (limb.head, limb.tail);
    let children: Vec<String> = skel
        .bones
        .values()
        .filter(|b| b.parent.as_deref() == Some(bone))
        .map(|b| b.id.clone())
        .collect();
    let mut twist_ids: Vec<String> = Vec::with_capacity(k);
    let mut parent = bone.to_string();
    for i in 0..k {
        let id = format!("{bone}_twist_{}", i + 1);
        if skel.bones.contains_key(&id) {
            return Err(format!("[CHECK] bake_twist_bones: twist bone '{id}' already exists"));
        }
        let h = head.lerp(tail, i as f32 / k as f32);
        let t = head.lerp(tail, (i + 1) as f32 / k as f32);
        let mut nb = RigBone::new(id.clone(), Some(parent.clone()), h, t);
        nb.connected = true;
        skel.add_bone(nb)?;
        twist_ids.push(id.clone());
        parent = id;
    }
    let last = twist_ids.last().cloned().unwrap();
    for child_id in &children {
        if let Some(cb) = skel.bones.get_mut(child_id) {
            cb.parent = Some(last.clone());
        }
    }
    Ok(twist_ids)
}

/// Swing-twist decomposition of `q` about unit `axis`:
/// returns `(swing, twist)` with `q = swing * twist`, where `swing` is the
/// shortest arc taking `axis` to `q * axis` and `twist` rotates about
/// `axis` itself (so `twist * axis == axis`).
fn swing_twist(q: Quat, axis: Vec3) -> (Quat, Quat) {
    let a = axis.normalize_or_zero();
    if a.length_squared() <= 1e-12 {
        return (q, Quat::IDENTITY);
    }
    let swing = Quat::from_rotation_arc(a, (q * a).normalize_or_zero());
    let twist = swing.inverse() * q;
    (swing, twist)
}

/// Distributes the limb bone's twist (about its rest direction) across its
/// twist bones for the current pose (kernel parity K-RIG14): the limb
/// keeps only the swing part; each twist bone receives an equal
/// incremental share `1/K` of the twist delta in its local channel
/// (chain-parented, so shares accumulate to the full twist). Returns count.
pub fn distribute_twist_pose(
    skel: &mut RigSkeleton,
    bone: &str,
    twist_ids: &[String],
) -> Result<usize, String> {
    if twist_ids.is_empty() {
        return Ok(0);
    }
    let poses = skel.evaluate_world_poses()?;
    let bone_ref = skel
        .bones
        .get(bone)
        .ok_or_else(|| format!("[CHECK] distribute_twist: bone '{bone}' does not exist"))?
        .clone();
    let bone_pose = poses
        .get(bone)
        .ok_or_else(|| format!("[CHECK] distribute_twist: bone '{bone}' has no pose"))?;
    let parent_wr = bone_ref
        .parent
        .as_ref()
        .and_then(|p| poses.get(p))
        .map(|pw| pw.world_rot)
        .unwrap_or(Quat::IDENTITY);
    // Delta in parent frame relative to rest (identity rest frames here).
    let delta_local = (parent_wr.inverse() * bone_pose.world_rot).normalize();
    let axis_local = bone_ref.rest_dir();
    let (swing, twist) = swing_twist(delta_local, axis_local);
    // Limb keeps swing only.
    if let Some(b) = skel.bones.get_mut(bone) {
        b.set_local_rotation(swing);
    }
    // Each twist bone gets an equal incremental share of the twist
    // rotation vector (chain-parented: shares accumulate to the full twist).
    let (twist_axis, twist_angle) = twist.to_axis_angle();
    let share = twist_angle / twist_ids.len() as f32;
    let step_q = Quat::from_axis_angle(twist_axis, share);
    for tid in twist_ids {
        if let Some(b) = skel.bones.get_mut(tid) {
            b.set_local_rotation(step_q);
        }
    }
    Ok(twist_ids.len())
}

/// Summary of the automatic post-bind skin quality evaluation & corrective smoothing pass.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinAutoTuneReport {
    pub initial_edge_strain_p95: f64,
    pub final_edge_strain_p95: f64,
    pub initial_log_area_change: f64,
    pub final_log_area_change: f64,
    pub smoothing_passes_applied: usize,
    pub passed_gate: bool,
}

impl SkinBinding {
    /// Applies `iterations` neighborhood Laplacian weight smoothing passes across `mesh` edges,
    /// preserving the top-4 bone slot normalization per vertex.
    pub fn smooth_weights(&mut self, mesh: &PolyMesh, iterations: usize, blend_alpha: f32) {
        let nv = self.vertex_weights.len().min(mesh.verts.len());
        let nb = self.bone_names.len();
        if nv == 0 || nb == 0 || iterations == 0 {
            return;
        }
        let alpha = blend_alpha.clamp(0.05, 0.75);
        let mut adj: Vec<Vec<usize>> = vec![Vec::new(); nv];
        for f in &mesh.faces {
            let m = f.verts.len();
            for i in 0..m {
                let a = f.verts[i];
                let b = f.verts[(i + 1) % m];
                if a < nv && b < nv && a != b {
                    if !adj[a].contains(&b) {
                        adj[a].push(b);
                    }
                    if !adj[b].contains(&a) {
                        adj[b].push(a);
                    }
                }
            }
        }

        let mut dense = vec![0.0f32; nv * nb];
        let mut next = vec![0.0f32; nv * nb];
        for (vi, vw) in self.vertex_weights.iter().take(nv).enumerate() {
            for slot in 0..4 {
                if vw.weights[slot] > 0.0 && vw.bones[slot] < nb {
                    dense[vi * nb + vw.bones[slot]] += vw.weights[slot];
                }
            }
        }

        for _ in 0..iterations {
            for vi in 0..nv {
                let nbrs = &adj[vi];
                if nbrs.is_empty() {
                    next[vi * nb..(vi + 1) * nb].copy_from_slice(&dense[vi * nb..(vi + 1) * nb]);
                    continue;
                }
                let inv_k = 1.0 / nbrs.len() as f32;
                for bi in 0..nb {
                    let mut avg = 0.0f32;
                    for &nj in nbrs {
                        avg += dense[nj * nb + bi];
                    }
                    avg *= inv_k;
                    let cur = dense[vi * nb + bi];
                    next[vi * nb + bi] = (cur * (1.0 - alpha) + avg * alpha).max(0.0);
                }
            }
            core::mem::swap(&mut dense, &mut next);
        }

        let mut scratch: Vec<(usize, f32)> = Vec::with_capacity(nb);
        for vi in 0..nv {
            scratch.clear();
            for bi in 0..nb {
                let w = dense[vi * nb + bi];
                if w > 1e-4 {
                    scratch.push((bi, w));
                }
            }
            scratch.sort_by(|a, b| b.1.total_cmp(&a.1));
            scratch.truncate(4);
            let sum: f32 = scratch.iter().map(|p| p.1).sum();
            let mut vw = VertexWeights {
                bones: [0; 4],
                weights: [0.0; 4],
            };
            if sum > 1e-6 {
                for (slot, &(bi, w)) in scratch.iter().enumerate() {
                    vw.bones[slot] = bi;
                    vw.weights[slot] = w / sum;
                }
            } else {
                vw.weights[0] = 1.0;
            }
            self.vertex_weights[vi] = vw;
        }
    }
}

/// Evaluates DQS surface distortion across extreme joint test bends (+/-45 deg XYZ on active bones)
/// using `bind::skin_metrics::surface_metrics`, and automatically smooths bleeding/sharp weight splits
/// until `edge_strain_p95 <= strain_threshold` (or `max_passes` is reached).
pub fn auto_tune_skin_gate(
    mesh: &PolyMesh,
    skel: &RigSkeleton,
    binding: &mut SkinBinding,
    strain_threshold: f64,
    max_passes: usize,
) -> Result<SkinAutoTuneReport, String> {
    use crate::bind::skin_metrics::surface_metrics;
    use crate::core::Vec3 as BVec3;

    let rest: Vec<BVec3> = mesh.verts.iter().map(|v| BVec3::new(v.x, v.y, v.z)).collect();
    let mut tris = Vec::new();
    for fi in 0..mesh.faces.len() {
        for [a, b, c] in mesh.triangulate_face(fi) {
            tris.push([a as u32, b as u32, c as u32]);
        }
    }

    let eval_extreme_metrics = |b: &SkinBinding| -> Result<crate::bind::skin_metrics::SurfaceMetrics, String> {
        let mut posed = Vec::new();
        let test_axes = [
            Quat::from_rotation_x(45.0_f32.to_radians()),
            Quat::from_rotation_z(-45.0_f32.to_radians()),
        ];
        for q in test_axes {
            let mut sk = skel.clone();
            for bone_id in b.bone_names.iter().skip(1).take(4) {
                if let Some(bone) = sk.bones.get_mut(bone_id) {
                    bone.local_rot = q;
                }
            }
            let poses = sk.evaluate_world_poses()?;
            let def = evaluate_dqs_skinning(mesh, &sk, &poses, b)?;
            posed.push(
                def.into_iter()
                    .map(|p| BVec3::new(p.x as f64, p.y as f64, p.z as f64))
                    .collect(),
            );
        }
        Ok(surface_metrics(&rest, &tris, &posed))
    };

    let init_m = eval_extreme_metrics(binding)?;
    let mut cur_m = init_m;
    let mut applied = 0usize;
    let thresh = strain_threshold.max(0.05);
    while cur_m.edge_strain_p95 > thresh && applied < max_passes {
        let mut candidate = binding.clone();
        candidate.smooth_weights(mesh, 1, 0.35);
        let cand_m = eval_extreme_metrics(&candidate)?;
        if cand_m.edge_strain_p95 <= cur_m.edge_strain_p95 + 1e-4 {
            *binding = candidate;
            cur_m = cand_m;
            applied += 1;
        } else {
            break;
        }
    }

    Ok(SkinAutoTuneReport {
        initial_edge_strain_p95: init_m.edge_strain_p95,
        final_edge_strain_p95: cur_m.edge_strain_p95,
        initial_log_area_change: init_m.log_area_change,
        final_log_area_change: cur_m.log_area_change,
        smoothing_passes_applied: applied,
        passed_gate: cur_m.edge_strain_p95 <= thresh,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::skeleton::RigBone;

    fn mesh_with_verts(pts: &[(f64, f64, f64)]) -> PolyMesh {
        let mut m = PolyMesh::new();
        for &(x, y, z) in pts {
            m.add_vert(geometry::core::math::Vec3::new(x, y, z));
        }
        m
    }

    fn two_bone_skeleton() -> RigSkeleton {
        let mut skel = RigSkeleton::new();
        skel.add_bone(RigBone::new("b0", None, Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0)))
            .unwrap();
        skel.add_bone(RigBone::new(
            "b1",
            Some("b0".into()),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
        ))
        .unwrap();
        skel
    }

    #[test]
    fn envelope_falloff_exact_values() {
        let head = Vec3::ZERO;
        let tail = Vec3::new(1.0, 0.0, 0.0);
        // Inside radius.
        assert_eq!(bone_envelope_weight(Vec3::new(0.5, 0.1, 0.0), head, tail, 0.2, 0.2, 0.4), 1.0);
        // Halfway through falloff shell: 1 - (0.2/0.4)^2 = 0.75.
        let f = bone_envelope_weight(Vec3::new(0.5, 0.4, 0.0), head, tail, 0.2, 0.2, 0.4);
        assert!((f - 0.75).abs() < 1e-6, "falloff {f}");
        // Beyond shell.
        assert_eq!(bone_envelope_weight(Vec3::new(0.5, 0.7, 0.0), head, tail, 0.2, 0.2, 0.4), 0.0);
        // Past tail: distance to tail point, tail radius.
        let f = bone_envelope_weight(Vec3::new(1.3, 0.0, 0.0), head, tail, 0.2, 0.2, 0.4);
        assert!((f - 0.9375).abs() < 1e-6, "past-tail {f}");
        // Zero falloff: hard capsule.
        assert_eq!(bone_envelope_weight(Vec3::new(0.5, 0.3, 0.0), head, tail, 0.2, 0.2, 0.0), 0.0);
    }

    #[test]
    fn envelope_weights_and_mixing() {
        let mut skel = two_bone_skeleton();
        for b in skel.bones.values_mut() {
            b.head_radius = 0.2;
            b.tail_radius = 0.2;
            b.envelope_dist = 0.4;
        }
        let mesh = mesh_with_verts(&[(0.5, 0.4, 0.0)]);
        let names = vec!["b0".to_string(), "b1".to_string()];
        let factors = compute_envelope_factors(&mesh, &skel, &names).unwrap();
        // b0 segment along X at y=0: fac 0.75 (see falloff test);
        // b1 segment starts at x=1: point height<0 -> head sphere dist
        // sqrt(0.5^2+0.4^2)=0.64 > r+falloff=0.6 -> 0.
        assert!((factors[0][0] - 0.75).abs() < 1e-6, "factors {:?}", factors[0]);
        assert_eq!(factors[0][1], 0.0);

        let weights = compute_envelope_weights(&mesh, &skel, &names).unwrap();
        assert_eq!(weights[0].bones[0], 0);
        assert!((weights[0].weights[0] - 1.0).abs() < 1e-6);

        // Multiply mode respects per-bone mult_vg_env flag.
        let binding = SkinBinding {
            part_name: "p".into(),
            bone_names: names.clone(),
            vertex_weights: vec![VertexWeights {
                bones: [0, 1, 0, 0],
                weights: [0.5, 0.5, 0.0, 0.0],
            }],
        };
        skel.bones.get_mut("b1").unwrap().mult_vg_env = true;
        let mixed = mix_envelope_weights(&binding, &factors, &skel, EnvelopeMixMode::Multiply).unwrap();
        // b0 unflagged keeps 0.5; b1 flagged * fac 0 -> renormalized b0 = 1.
        assert!((mixed.vertex_weights[0].weights[0] - 1.0).abs() < 1e-6);
        assert_eq!(mixed.vertex_weights[0].weights[1], 0.0);

        // Fallback mode: zero VG weights take envelope weights.
        let empty_binding = SkinBinding {
            part_name: "p".into(),
            bone_names: names.clone(),
            vertex_weights: vec![VertexWeights {
                bones: [0, 0, 0, 0],
                weights: [0.0; 4],
            }],
        };
        let mixed = mix_envelope_weights(
            &empty_binding,
            &factors,
            &skel,
            EnvelopeMixMode::Fallback,
        )
        .unwrap();
        assert!((mixed.vertex_weights[0].weights[0] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn dqs_scaled_single_bone_exact_and_twist_volume() {
        // Single bone with X scale 2: scaled DQS reproduces the full matrix.
        let mut skel = RigSkeleton::new();
        let mut b0 = RigBone::new("b0", None, Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0));
        b0.scale = Vec3::new(2.0, 1.0, 1.0);
        skel.add_bone(b0).unwrap();
        let poses = skel.evaluate_world_poses().unwrap();
        let mesh = mesh_with_verts(&[(1.0, 0.0, 0.0)]);
        let binding = SkinBinding {
            part_name: "p".into(),
            bone_names: vec!["b0".into()],
            vertex_weights: vec![VertexWeights {
                bones: [0, 0, 0, 0],
                weights: [1.0, 0.0, 0.0, 0.0],
            }],
        };
        let scaled = evaluate_dqs_skinning_scaled(&mesh, &skel, &poses, &binding).unwrap();
        assert!((scaled[0] - Vec3::new(2.0, 0.0, 0.0)).length() < 1e-4, "scaled {:?}", scaled[0]);
        let rigid = evaluate_dqs_skinning(&mesh, &skel, &poses, &binding).unwrap();
        assert!((rigid[0] - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-4, "rigid ignores scale: {:?}", rigid[0]);

        // Twist preservation: midpoint of a 180° twist keeps its radius
        // under DQS (LBS collapses it to the axis).
        let mut skel = two_bone_skeleton();
        skel.bones.get_mut("b1").unwrap().local_rot =
            Quat::from_axis_angle(Vec3::X, std::f32::consts::PI);
        let poses = skel.evaluate_world_poses().unwrap();
        let mesh = mesh_with_verts(&[(1.0, 0.5, 0.0)]);
        let binding = SkinBinding {
            part_name: "p".into(),
            bone_names: vec!["b0".into(), "b1".into()],
            vertex_weights: vec![VertexWeights {
                bones: [0, 1, 0, 0],
                weights: [0.5, 0.5, 0.0, 0.0],
            }],
        };
        let lbs = evaluate_lbs_skinning(&mesh, &poses, &binding).unwrap();
        assert!(lbs[0].y.abs() < 0.05 && lbs[0].z.abs() < 0.05, "LBS collapses: {:?}", lbs[0]);
        let dqs = evaluate_dqs_skinning_scaled(&mesh, &skel, &poses, &binding).unwrap();
        let radial = (dqs[0].y * dqs[0].y + dqs[0].z * dqs[0].z).sqrt();
        assert!(radial > 0.35, "DQS preserves twist radius: {radial} ({:?})", dqs[0]);
    }

    #[test]
    fn deform_stack_compounds_and_masks() {
        let mut skel = RigSkeleton::new();
        let mut b0 = RigBone::new("b0", None, Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0));
        b0.scale = Vec3::new(2.0, 1.0, 1.0);
        skel.add_bone(b0).unwrap();
        let poses = skel.evaluate_world_poses().unwrap();
        let mesh = mesh_with_verts(&[(1.0, 0.0, 0.0)]);
        let binding = SkinBinding {
            part_name: "p".into(),
            bone_names: vec!["b0".into()],
            vertex_weights: vec![VertexWeights {
                bones: [0, 0, 0, 0],
                weights: [1.0, 0.0, 0.0, 0.0],
            }],
        };
        let entry = |kind: DeformStackKind, mask: Option<Vec<f32>>| DeformStackEntry {
            kind,
            influence: 1.0,
            mask,
            invert_mask: false,
        };
        // LBS stage -> (2,0,0); DqsScaled stage on that -> (4,0,0).
        let out = evaluate_deform_stack(
            &mesh,
            &skel,
            &poses,
            &binding,
            &[
                entry(DeformStackKind::Lbs, None),
                entry(DeformStackKind::DqsScaled, None),
            ],
        )
        .unwrap();
        assert!((out[0] - Vec3::new(4.0, 0.0, 0.0)).length() < 1e-3, "stack compound {:?}", out[0]);
        // Mask 0 on stage 2 blocks it entirely (prev result kept).
        let out = evaluate_deform_stack(
            &mesh,
            &skel,
            &poses,
            &binding,
            &[
                entry(DeformStackKind::Lbs, None),
                entry(DeformStackKind::DqsScaled, Some(vec![0.0])),
            ],
        )
        .unwrap();
        assert!((out[0] - Vec3::new(2.0, 0.0, 0.0)).length() < 1e-3, "masked stage {:?}", out[0]);
        // Cor stage smoke test: finite output, no panic.
        let out = evaluate_deform_stack(
            &mesh,
            &skel,
            &poses,
            &binding,
            &[entry(DeformStackKind::Cor, None)],
        )
        .unwrap();
        assert!(out[0].is_finite(), "cor finite {:?}", out[0]);
    }

    fn grid_mesh(nx: usize, ny: usize, spacing: f64, z: f64) -> PolyMesh {
        let mut m = PolyMesh::new();
        for j in 0..ny {
            for i in 0..nx {
                m.add_vert(geometry::core::math::Vec3::new(
                    i as f64 * spacing,
                    j as f64 * spacing,
                    z,
                ));
            }
        }
        for j in 0..ny - 1 {
            for i in 0..nx - 1 {
                let a = j * nx + i;
                let (b, c, d) = (a + 1, a + nx + 1, a + nx);
                m.faces.push(geometry::core::model::mesh::Face::new(
                    [a, b, c, d].into_iter().collect::<Vec<usize>>(),
                    0,
                    1,
                ));
            }
        }
        m
    }

    fn weight_of(vw: &VertexWeights, bone_slot: usize) -> f32 {
        let mut s = 0.0;
        for k in 0..4 {
            if vw.bones[k] == bone_slot {
                s += vw.weights[k];
            }
        }
        s
    }

    #[test]
    fn bone_heat_transitions_between_bones() {
        let mesh = grid_mesh(7, 3, 0.5, 0.0); // x in 0..3, y in 0..1
        let mut skel = RigSkeleton::new();
        skel.add_bone(RigBone::new("b0", None, Vec3::new(0.0, 0.5, 0.0), Vec3::new(1.0, 0.5, 0.0)))
            .unwrap();
        skel.add_bone(RigBone::new(
            "b1",
            Some("b0".into()),
            Vec3::new(2.0, 0.5, 0.0),
            Vec3::new(3.0, 0.5, 0.0),
        ))
        .unwrap();
        let names = vec!["b0".to_string(), "b1".to_string()];
        let binding = bind_forma_mesh_bone_heat("p", &mesh, &skel, Some(&names)).unwrap();
        let at = |x: usize, y: usize| y * 7 + x;
        // Left end dominated by b0, right end by b1, middle blends both.
        assert!(weight_of(&binding.vertex_weights[at(0, 1)], 0) > 0.9);
        assert!(weight_of(&binding.vertex_weights[at(6, 1)], 1) > 0.9);
        let mid_w0 = weight_of(&binding.vertex_weights[at(3, 1)], 0);
        let mid_w1 = weight_of(&binding.vertex_weights[at(3, 1)], 1);
        assert!(mid_w0 > 0.2 && mid_w0 < 0.8, "mid b0 weight {mid_w0}");
        assert!(mid_w1 > 0.2 && mid_w1 < 0.8, "mid b1 weight {mid_w1}");
        // Monotone transition along the strip.
        let mut prev = 2.0f32;
        for x in 0..7 {
            let w0 = weight_of(&binding.vertex_weights[at(x, 1)], 0);
            assert!(w0 <= prev + 1e-4, "monotone at x={x}: {w0} > {prev}");
            prev = w0;
        }
        // Validation.
        assert!(compute_bone_heat_weights(&PolyMesh::new(), &skel, &names).is_err());
        assert!(compute_bone_heat_weights(&mesh, &skel, &["nope".into()]).is_err());
    }

    #[test]
    fn bone_heat_ray_visibility_blocks_occluded_bone() {
        // Wall grid at z=0 plus a vertex above it; far bone below the wall
        // is geometrically closer but occluded by the wall triangles.
        let mut mesh = PolyMesh::new();
        for y in [-2.0, 0.0, 2.0] {
            for x in [-2.0, 0.0, 2.0] {
                mesh.add_vert(geometry::core::math::Vec3::new(x, y, 0.0));
            }
        }
        for j in 0..2 {
            for i in 0..2 {
                let a = j * 3 + i;
                mesh.faces.push(geometry::core::model::mesh::Face::new(
                    [a, a + 1, a + 4, a + 3].into_iter().collect::<Vec<usize>>(),
                    0,
                    1,
                ));
            }
        }
        let apex = mesh.add_vert(geometry::core::math::Vec3::new(0.0, 0.0, 0.5));
        let boundary = [0usize, 1, 2, 5, 8, 7, 6, 3];
        for w in boundary.windows(2) {
            mesh.faces.push(geometry::core::model::mesh::Face::new(
                [apex, w[0], w[1]].into_iter().collect::<Vec<usize>>(),
                0,
                1,
            ));
        }
        let mut skel = RigSkeleton::new();
        skel.add_bone(RigBone::new(
            "far",
            None,
            Vec3::new(-1.0, 0.0, -1.0),
            Vec3::new(1.0, 0.0, -1.0),
        ))
        .unwrap();
        skel.add_bone(RigBone::new(
            "near",
            None,
            Vec3::new(0.0, 0.0, 2.0),
            Vec3::new(1.0, 0.0, 2.0),
        ))
        .unwrap();
        let names = vec!["far".to_string(), "near".to_string()];
        // Direct ray-visibility oracle: the wall blocks the apex's view of
        // the far bone below it, but not of the near bone above, and the
        // wall center sees the far bone below unoccluded.
        let positions: Vec<Vec3> = mesh
            .verts
            .iter()
            .map(|v| Vec3::new(v.x as f32, v.y as f32, v.z as f32))
            .collect();
        let mut tris: Vec<[usize; 3]> = Vec::new();
        for fi in 0..mesh.faces.len() {
            for tri in mesh.triangulate_face_corners(fi) {
                let f = &mesh.faces[fi].verts;
                tris.push([f[tri[0]], f[tri[1]], f[tri[2]]]);
            }
        }
        assert!(
            !segment_visible_from_vertex(&positions, &tris, apex, Vec3::new(0.0, 0.0, -1.0)),
            "far bone below the wall must be occluded from the apex"
        );
        assert!(
            segment_visible_from_vertex(&positions, &tris, apex, Vec3::new(0.0, 0.0, 2.0)),
            "near bone above must be visible from the apex"
        );
        assert!(
            segment_visible_from_vertex(&positions, &tris, 4, Vec3::new(0.0, 0.0, -1.0)),
            "wall center sees the far bone below"
        );
        // Integration smoke: solver produces normalized weights everywhere.
        let weights = compute_bone_heat_weights(&mesh, &skel, &names).unwrap();
        for (vi, vw) in weights.iter().enumerate() {
            let s: f32 = vw.weights.iter().sum();
            assert!((s - 1.0).abs() < 1e-4, "vertex {vi} weights sum {s}");
        }
        // Wall center (vert 4 at (0,0,0)) is dominated by the far bone below.
        assert!(weight_of(&weights[4], 0) > 0.5, "wall center far weight {}", weight_of(&weights[4], 0));
    }

    #[test]
    fn bbw_handles_bounds_and_transition() {
        let mesh = grid_mesh(7, 3, 0.5, 0.0);
        let mut skel = RigSkeleton::new();
        skel.add_bone(RigBone::new("b0", None, Vec3::new(0.0, 0.5, 0.0), Vec3::new(1.0, 0.5, 0.0)))
            .unwrap();
        skel.add_bone(RigBone::new(
            "b1",
            Some("b0".into()),
            Vec3::new(2.0, 0.5, 0.0),
            Vec3::new(3.0, 0.5, 0.0),
        ))
        .unwrap();
        let names = vec!["b0".to_string(), "b1".to_string()];
        let weights = compute_bbw_weights(&mesh, &skel, &names, &BbwParams::default()).unwrap();
        let at = |x: usize, y: usize| y * 7 + x;
        // Handles: verts on b0's segment are pure b0; on b1's pure b1.
        assert!(weight_of(&weights[at(1, 1)], 0) > 0.99, "handle b0 pure");
        assert!(weight_of(&weights[at(5, 1)], 1) > 0.99, "handle b1 pure");
        // Every weight bounded and normalized.
        for (vi, vw) in weights.iter().enumerate() {
            let s: f32 = vw.weights.iter().sum();
            assert!((s - 1.0).abs() < 1e-4, "vert {vi} sum {s}");
            assert!(vw.weights.iter().all(|&w| (0.0..=1.0).contains(&w)));
        }
        // Smooth monotone transition across the middle column.
        let mut prev = 2.0f32;
        for x in 0..7 {
            let w0 = weight_of(&weights[at(x, 1)], 0);
            assert!(w0 <= prev + 1e-4, "monotone at x={x}: {w0} > {prev}");
            prev = w0;
        }
        let mid0 = weight_of(&weights[at(3, 1)], 0);
        assert!(mid0 > 0.15 && mid0 < 0.85, "middle blends: {mid0}");
        // Validation.
        assert!(compute_bbw_weights(&PolyMesh::new(), &skel, &names, &BbwParams::default()).is_err());
        assert!(compute_bbw_weights(&mesh, &skel, &["nope".into()], &BbwParams::default()).is_err());
        // Binding entry point.
        let binding = bind_forma_mesh_bbw("p", &mesh, &skel, Some(&names), &BbwParams::default()).unwrap();
        assert_eq!(binding.vertex_weights.len(), mesh.verts.len());
    }

    #[test]
    fn mesh_deform_cage_linear_precision_and_translation() {
        // Unit box cage [-1,1]^3 from bounding_box_cage of a tiny mesh.
        let inner = mesh_with_verts(&[(0.25, 0.1, -0.2)]);
        let (cage_verts, cage_faces) = bounding_box_cage(&inner, 0.75);
        let binding = bind_mesh_deform(&inner, &cage_verts, &cage_faces).unwrap();
        let w = &binding.weights[0];
        // Partition of unity.
        let sum: f32 = w.iter().sum();
        assert!((sum - 1.0).abs() < 1e-5, "mvc partition {sum}");
        // Linear precision: Σ w_j c_j == p (holds for MVC on convex cages).
        let mut recon = Vec3::ZERO;
        for (j, &wj) in w.iter().enumerate() {
            recon += cage_verts[j] * wj;
        }
        assert!(
            (recon - Vec3::new(0.25, 0.1, -0.2)).length() < 1e-4,
            "mvc linear precision: {recon:?}"
        );
        // Uniform cage translation moves the point by the same vector.
        let posed: Vec<Vec3> = cage_verts.iter().map(|c| *c + Vec3::new(0.0, 2.0, 0.0)).collect();
        let out = evaluate_mesh_deform(&inner, &binding, &posed).unwrap();
        assert!((out[0] - Vec3::new(0.25, 2.1, -0.2)).length() < 1e-4, "translated {:?}", out[0]);
        // Identity posed cage leaves the point unchanged.
        let out = evaluate_mesh_deform(&inner, &binding, &cage_verts).unwrap();
        assert!((out[0] - Vec3::new(0.25, 0.1, -0.2)).length() < 1e-4);
    }

    #[test]
    fn surface_deform_barycentric_translation() {
        // Target: single triangle in z=0; mesh verts above it.
        let target_rest = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
        ];
        let mesh = mesh_with_verts(&[(0.5, 0.5, 1.0), (3.0, 3.0, 1.0)]);
        let pins = bind_surface_deform(&mesh, &target_rest, &[[0, 1, 2]]).unwrap();
        assert_eq!(pins.len(), 2);
        assert!(pins[0].bary.iter().all(|b| *b >= -1e-6 && *b <= 1.0 + 1e-6));
        let bary_sum: f32 = pins[0].bary.iter().sum();
        assert!((bary_sum - 1.0).abs() < 1e-5);
        // Translate target by (0,0,5): both verts follow by the same delta.
        let posed: Vec<Vec3> = target_rest.iter().map(|p| *p + Vec3::new(0.0, 0.0, 5.0)).collect();
        let out = evaluate_surface_deform(&mesh, &pins, &target_rest, &posed).unwrap();
        assert!((out[0] - Vec3::new(0.5, 0.5, 6.0)).length() < 1e-4, "surf deform {:?}", out[0]);
        assert!((out[1] - Vec3::new(3.0, 3.0, 6.0)).length() < 1e-4, "clamped vert {:?}", out[1]);
    }

    #[test]
    fn dynamic_weight_modifiers() {
        let mut binding = SkinBinding {
            part_name: "p".into(),
            bone_names: vec!["b0".into(), "b1".into()],
            vertex_weights: vec![VertexWeights {
                bones: [0, 1, 0, 0],
                weights: [0.8, 0.2, 0.0, 0.0],
            }],
        };
        // Edit: remap [0.2..0.8] linear -> 0.8 maps to 1.0, 0.2 maps to 0.0.
        let mut edited = binding.clone();
        weight_vg_edit(&mut edited, 0.2, 0.8, WeightEditFalloff::Linear);
        assert!((edited.vertex_weights[0].weights[0] - 1.0).abs() < 1e-6);
        assert_eq!(edited.vertex_weights[0].weights[1], 0.0);

        // Mix average at factor 0.5 with swapped weights -> equalized.
        let other = SkinBinding {
            part_name: "p".into(),
            bone_names: vec!["b0".into(), "b1".into()],
            vertex_weights: vec![VertexWeights {
                bones: [1, 0, 0, 0],
                weights: [0.8, 0.2, 0.0, 0.0],
            }],
        };
        weight_vg_mix(&mut binding, &other, 0.5, WeightMixMode::Average).unwrap();
        let w0 = weight_of(&binding.vertex_weights[0], 0);
        let w1 = weight_of(&binding.vertex_weights[0], 1);
        assert!((w0 - 0.5).abs() < 1e-5 && (w1 - 0.5).abs() < 1e-5, "averaged {w0} {w1}");
        // Mismatched bone lists are rejected.
        let mut bad = other.clone();
        bad.bone_names = vec!["x".into()];
        assert!(weight_vg_mix(&mut binding, &bad, 0.5, WeightMixMode::Add).is_err());

        // Proximity: vertex near b0 segment gets b0 weight.
        let skel = two_bone_skeleton();
        let mesh = mesh_with_verts(&[(0.0, 0.1, 0.0), (2.0, 0.1, 0.0)]);
        let mut prox_binding = SkinBinding {
            part_name: "p".into(),
            bone_names: vec!["b0".into(), "b1".into()],
            vertex_weights: vec![
                VertexWeights { bones: [0, 0, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] },
                VertexWeights { bones: [1, 0, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] },
            ],
        };
        weight_vg_proximity(&mut prox_binding, &mesh, &skel, 1.0).unwrap();
        assert!(weight_of(&prox_binding.vertex_weights[0], 0) > 0.8, "near b0 wins");
        // Mask helper.
        let mask = bone_weight_mask(&prox_binding, "b0").unwrap();
        assert!(mask[0] > 0.8 && mask[1] < 0.2, "mask {mask:?}");
        assert!(bone_weight_mask(&prox_binding, "nope").is_err());
    }

    fn tri_mesh(verts: &[(f64, f64, f64)], faces: &[[usize; 3]]) -> PolyMesh {
        let mut m = mesh_with_verts(verts);
        for f in faces {
            m.faces.push(geometry::core::model::mesh::Face::new(
                f.iter().copied().collect::<Vec<usize>>(),
                0,
                1,
            ));
        }
        m
    }

    #[test]
    fn weight_brush_modes_and_culling() {
        let mesh = tri_mesh(
            &[(0.0, 0.0, 0.0), (1.0, 0.0, 0.0), (0.0, 1.0, 0.0)],
            &[[0, 1, 2]],
        );
        let mk_binding = |w0: f32, w1: f32| SkinBinding {
            part_name: "p".into(),
            bone_names: vec!["b0".into(), "b1".into()],
            vertex_weights: vec![
                VertexWeights { bones: [0, 1, 0, 0], weights: [w0, w1, 0.0, 0.0] },
                VertexWeights { bones: [0, 1, 0, 0], weights: [w0, w1, 0.0, 0.0] },
                VertexWeights { bones: [0, 1, 0, 0], weights: [w0, w1, 0.0, 0.0] },
            ],
        };
        // Mix toward 0.8 at the stroke center: raw 0.8 renormalized with other slot.
        let mut b = mk_binding(0.2, 0.8);
        weight_paint_stroke(
            &mut b,
            &mesh,
            &[Vec3::ZERO],
            1.0,
            WeightFalloff::Sphere,
            WeightBrushMode::Mix,
            0,
            0.8,
            None,
            None,
        )
        .unwrap();
        assert!((weight_of(&b.vertex_weights[0], 0) - 0.5).abs() < 1e-5);
        // Add half strength at center (falloff 1): raw 0.2+0.3=0.5 -> renorm (0.5,0.8)/1.3.
        let mut b = mk_binding(0.2, 0.8);
        weight_paint_stroke(
            &mut b,
            &mesh,
            &[Vec3::ZERO],
            1.0,
            WeightFalloff::Sphere,
            WeightBrushMode::Add,
            0,
            0.3,
            None,
            None,
        )
        .unwrap();
        assert!((weight_of(&b.vertex_weights[0], 0) - 0.5 / 1.3).abs() < 1e-5);
        // Subtract to zero.
        let mut b = mk_binding(0.2, 0.8);
        weight_paint_stroke(
            &mut b,
            &mesh,
            &[Vec3::ZERO],
            1.0,
            WeightFalloff::Sphere,
            WeightBrushMode::Subtract,
            0,
            0.5,
            None,
            None,
        )
        .unwrap();
        assert_eq!(weight_of(&b.vertex_weights[0], 0), 0.0);
        assert_eq!(weight_of(&b.vertex_weights[0], 1), 1.0);
        // Backface culling: normal +Z, viewer direction -Z culls everything.
        let mut b = mk_binding(0.2, 0.8);
        weight_paint_stroke(
            &mut b,
            &mesh,
            &[Vec3::ZERO],
            1.0,
            WeightFalloff::Sphere,
            WeightBrushMode::Mix,
            0,
            0.8,
            Some(Vec3::new(0.0, 0.0, -1.0)),
            None,
        )
        .unwrap();
        assert!((weight_of(&b.vertex_weights[0], 0) - 0.2).abs() < 1e-6, "culled must not change");
        // Selection mask blocks painting.
        let mut b = mk_binding(0.2, 0.8);
        let mask = [false, true, true];
        weight_paint_stroke(
            &mut b,
            &mesh,
            &[Vec3::ZERO],
            1.0,
            WeightFalloff::Sphere,
            WeightBrushMode::Mix,
            0,
            0.8,
            None,
            Some(&mask),
        )
        .unwrap();
        assert!((weight_of(&b.vertex_weights[0], 0) - 0.2).abs() < 1e-6, "masked vert unchanged");
        // Blur: vertex 0 (b0=0.9) has neighbors with b0=0 -> drops toward 0.
        let mut b = SkinBinding {
            part_name: "p".into(),
            bone_names: vec!["b0".into(), "b1".into()],
            vertex_weights: vec![
                VertexWeights { bones: [0, 1, 0, 0], weights: [0.9, 0.1, 0.0, 0.0] },
                VertexWeights { bones: [1, 0, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] },
                VertexWeights { bones: [1, 0, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] },
            ],
        };
        weight_paint_stroke(
            &mut b,
            &mesh,
            &[Vec3::ZERO],
            10.0,
            WeightFalloff::Constant,
            WeightBrushMode::Blur,
            0,
            1.0,
            None,
            None,
        )
        .unwrap();
        assert!(weight_of(&b.vertex_weights[0], 0) < 0.1, "blurred down: {}", weight_of(&b.vertex_weights[0], 0));
        // Validation.
        assert!(weight_paint_stroke(
            &mut b,
            &mesh,
            &[],
            1.0,
            WeightFalloff::Sphere,
            WeightBrushMode::Mix,
            0,
            0.5,
            None,
            None,
        )
        .is_err());
    }

    #[test]
    fn weight_hygiene_ops() {
        let mut binding = SkinBinding {
            part_name: "p".into(),
            bone_names: vec!["b0".into(), "b1".into()],
            vertex_weights: vec![
                VertexWeights { bones: [0, 1, 0, 0], weights: [0.0, 0.0, 0.0, 0.0] },
                VertexWeights { bones: [0, 1, 0, 0], weights: [0.8, 0.2, 0.0, 0.0] },
                VertexWeights { bones: [0, 1, 0, 0], weights: [0.75, 0.25, 0.0, 0.0] },
            ],
        };
        normalize_all_weights(&mut binding);
        assert_eq!(binding.vertex_weights[0].weights[0], 1.0);
        clean_weights(&mut binding, 0.3);
        assert_eq!(weight_of(&binding.vertex_weights[1], 1), 0.0);
        assert_eq!(weight_of(&binding.vertex_weights[1], 0), 1.0);
        limit_total_weights(&mut binding, 1);
        assert_eq!(binding.vertex_weights[2].weights.iter().filter(|&&w| w > 0.0).count(), 1);
        quantize_weights(&mut binding, 2);
        for vw in &binding.vertex_weights {
            assert!(vw.weights.iter().all(|w| (*w * 2.0).fract().abs() < 1e-4));
        }
        levels_weights(&mut binding, 0.0, 1.0, 1.0, 0.0, 1.0);
        prune_bone_weights(&mut binding, "b1", 0.99);
        assert_eq!(weight_of(&binding.vertex_weights[2], 1), 0.0);
    }

    #[test]
    fn mirror_weights_and_transfer() {
        // Mirror pairs by nearest mirrored position.
        let mesh = mesh_with_verts(&[(-1.0, 0.0, 0.0), (1.0, 0.0, 0.0)]);
        let pairs = compute_mirror_pairs(&mesh, 'x', 0.1);
        assert_eq!(pairs.get(&0), Some(&1));
        assert_eq!(pairs.get(&1), Some(&0));
        let mut binding = SkinBinding {
            part_name: "p".into(),
            bone_names: vec!["b0".into(), "b1".into()],
            vertex_weights: vec![
                VertexWeights { bones: [0, 1, 0, 0], weights: [0.7, 0.3, 0.0, 0.0] },
                VertexWeights { bones: [0, 1, 0, 0], weights: [0.1, 0.9, 0.0, 0.0] },
            ],
        };
        mirror_weights(&mut binding, &pairs, "b0", "b1").unwrap();
        // Right vertex b1 weight becomes source b0 weight of left (0.7), renorm: 0.7/(0.7+0.1).
        assert!((weight_of(&binding.vertex_weights[1], 1) - 0.875).abs() < 1e-5);

        // Transfer NearestVertex.
        let src = mesh_with_verts(&[(0.0, 0.0, 0.0), (2.0, 0.0, 0.0)]);
        let src_binding = SkinBinding {
            part_name: "s".into(),
            bone_names: vec!["b0".into(), "b1".into()],
            vertex_weights: vec![
                VertexWeights { bones: [0, 1, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] },
                VertexWeights { bones: [1, 0, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] },
            ],
        };
        let dst = mesh_with_verts(&[(0.1, 0.0, 0.0), (1.9, 0.0, 0.0)]);
        let names = vec!["b0".to_string(), "b1".to_string()];
        let out = transfer_weights(&src, &src_binding, &dst, &names, WeightTransferMode::NearestVertex).unwrap();
        assert_eq!(weight_of(&out.vertex_weights[0], 0), 1.0);
        assert_eq!(weight_of(&out.vertex_weights[1], 1), 1.0);
        // Topology with mismatched counts errors.
        let dst3 = mesh_with_verts(&[(0.0, 0.0, 0.0)]);
        assert!(transfer_weights(&src, &src_binding, &dst3, &names, WeightTransferMode::Topology).is_err());

        // NearestFaceInterpolated: dst above triangle centroid-ish point.
        let src_tri = tri_mesh(
            &[(0.0, 0.0, 0.0), (2.0, 0.0, 0.0), (0.0, 2.0, 0.0)],
            &[[0, 1, 2]],
        );
        let src_b = SkinBinding {
            part_name: "s".into(),
            bone_names: names.clone(),
            vertex_weights: vec![
                VertexWeights { bones: [0, 1, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] },
                VertexWeights { bones: [1, 0, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] },
                VertexWeights { bones: [0, 1, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] },
            ],
        };
        let dst_pt = mesh_with_verts(&[(0.5, 0.5, 1.0)]);
        let out = transfer_weights(
            &src_tri,
            &src_b,
            &dst_pt,
            &names,
            WeightTransferMode::NearestFaceInterpolated,
        )
        .unwrap();
        // Barycentric at (0.5,0.5): (0.5, 0.25, 0.25) -> b0 = 0.75, b1 = 0.25.
        assert!((weight_of(&out.vertex_weights[0], 0) - 0.75).abs() < 0.05, "b0 {}", weight_of(&out.vertex_weights[0], 0));
        assert!((weight_of(&out.vertex_weights[0], 1) - 0.25).abs() < 0.05);
        // Projected smoke: finite normalized output.
        let out = transfer_weights(&src_tri, &src_b, &dst_pt, &names, WeightTransferMode::Projected).unwrap();
        let s: f32 = out.vertex_weights[0].weights.iter().sum();
        assert!((s - 1.0).abs() < 1e-4 && out.vertex_weights[0].weights.iter().all(|w| w.is_finite()));
    }

    fn twist_chain() -> RigSkeleton {
        let mut skel = RigSkeleton::new();
        skel.add_bone(RigBone::new("b0", None, Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0)))
            .unwrap();
        skel.add_bone(RigBone::new(
            "b1",
            Some("b0".into()),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
        ))
        .unwrap();
        skel.add_bone(RigBone::new(
            "b2",
            Some("b1".into()),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(3.0, 0.0, 0.0),
        ))
        .unwrap();
        skel
    }

    #[test]
    fn twist_bake_inserts_chain_and_redistributes() {
        let mut skel = twist_chain();
        let mesh = mesh_with_verts(&[(1.1, 0.0, 0.0), (1.9, 0.0, 0.0), (0.5, 0.0, 0.0)]);
        let mut binding = SkinBinding {
            part_name: "p".into(),
            bone_names: vec!["b0".into(), "b1".into(), "b2".into()],
            vertex_weights: vec![
                VertexWeights { bones: [1, 0, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] },
                VertexWeights { bones: [1, 0, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] },
                VertexWeights { bones: [0, 1, 0, 0], weights: [1.0, 0.0, 0.0, 0.0] },
            ],
        };
        let ids = bake_twist_bones_for_mesh(
            &mut skel,
            std::slice::from_mut(&mut binding),
            &mesh,
            "b1",
            2,
        )
        .unwrap();
        assert_eq!(ids, vec!["b1_twist_1".to_string(), "b1_twist_2".to_string()]);
        // Chain parenting: b1 -> t1 -> t2 -> b2 (original child reparented).
        assert_eq!(skel.bones["b1_twist_1"].parent.as_deref(), Some("b1"));
        assert_eq!(skel.bones["b1_twist_2"].parent.as_deref(), Some("b1_twist_1"));
        assert_eq!(skel.bones["b2"].parent.as_deref(), Some("b1_twist_2"));
        assert_eq!(skel.bones["b1_twist_1"].head, Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(skel.bones["b1_twist_1"].tail, Vec3::new(1.5, 0.0, 0.0));
        // Weight redistribution by projection bin.
        let slot_of = |_vw: &VertexWeights, name: &str| -> usize {
            binding.bone_names.iter().position(|n| n == name).unwrap()
        };
        assert_eq!(binding.vertex_weights[0].bones[0], slot_of(&binding.vertex_weights[0], "b1_twist_1"));
        assert_eq!(binding.vertex_weights[1].bones[0], slot_of(&binding.vertex_weights[1], "b1_twist_2"));
        assert_eq!(weight_of(&binding.vertex_weights[2], 0), 1.0, "b0 vertex untouched");
        // Errors.
        assert!(bake_twist_bones_for_mesh(
            &mut skel,
            std::slice::from_mut(&mut binding),
            &mesh,
            "b1",
            2,
        )
        .is_err());
    }

    #[test]
    fn twist_distribution_splits_twist_keeps_swing() {
        let mut skel = twist_chain();
        let mesh = mesh_with_verts(&[(1.5, 0.0, 0.0)]);
        let mut binding = SkinBinding {
            part_name: "p".into(),
            bone_names: vec!["b0".into(), "b1".into(), "b2".into()],
            vertex_weights: vec![VertexWeights {
                bones: [1, 0, 0, 0],
                weights: [1.0, 0.0, 0.0, 0.0],
            }],
        };
        let ids = bake_twist_bones_for_mesh(
            &mut skel,
            std::slice::from_mut(&mut binding),
            &mesh,
            "b1",
            2,
        )
        .unwrap();
        // Pure twist about the bone axis (+X): swing is identity, twist
        // distributes in equal thirds (K=2 -> shares of 90deg/3).
        skel.bones.get_mut("b1").unwrap().local_rot =
            Quat::from_axis_angle(Vec3::X, std::f32::consts::FRAC_PI_2);
        distribute_twist_pose(&mut skel, "b1", &ids).unwrap();
        let q_angle = |q: Quat| 2.0 * q.w.clamp(-1.0, 1.0).acos();
        assert!(q_angle(skel.bones["b1"].local_rotation()) < 1e-3, "limb keeps swing only");
        for tid in &ids {
            let tq = skel.bones[tid].local_rotation();
            // K=2 incremental shares of the 90° twist: 45° each.
            assert!(
                (q_angle(tq) - std::f32::consts::FRAC_PI_4).abs() < 1e-3,
                "twist share 45deg: {} got {}",
                tid,
                q_angle(tq)
            );
        }
        // Cumulative orientation at the tip is back to the full 90° twist.
        let poses = skel.evaluate_world_poses().unwrap();
        assert!(
            (q_angle(poses["b2"].world_rot) - std::f32::consts::FRAC_PI_2).abs() < 1e-3,
            "tip cumulative twist {}",
            q_angle(poses["b2"].world_rot)
        );

        // Swing + twist: swing stays on the limb, twist distributes.
        let mut skel = twist_chain();
        let mut binding2 = SkinBinding {
            part_name: "p".into(),
            bone_names: vec!["b0".into(), "b1".into(), "b2".into()],
            vertex_weights: vec![VertexWeights {
                bones: [1, 0, 0, 0],
                weights: [1.0, 0.0, 0.0, 0.0],
            }],
        };
        let ids2 = bake_twist_bones_for_mesh(
            &mut skel,
            std::slice::from_mut(&mut binding2),
            &mesh,
            "b1",
            2,
        )
        .unwrap();
        skel.bones.get_mut("b1").unwrap().local_rot =
            Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2)
                * Quat::from_axis_angle(Vec3::X, std::f32::consts::FRAC_PI_2);
        distribute_twist_pose(&mut skel, "b1", &ids2).unwrap();
        let poses = skel.evaluate_world_poses().unwrap();
        let dir = (poses["b1"].world_tail - poses["b1"].world_head).normalize();
        assert!((dir - Vec3::Y).length() < 1e-3, "swing keeps limb pointing +Y: {dir:?}");
    }

    #[test]
    fn rig05_bone_heat_runs_sparse_pcg_above_1500_verts() {
        // 42x42 grid = 1,764 vertices (> 1,500 old fallback threshold).
        let mut rows = Vec::new();
        for r in 0..42 {
            let mut row = Vec::new();
            for c in 0..42 {
                row.push(geometry::core::math::Vec3::new(
                    (c as f64) / 41.0 * 2.0 - 1.0,
                    (r as f64) / 41.0 * 2.0 - 1.0,
                    0.0,
                ));
            }
            rows.push(row);
        }
        let mesh = geometry::core::primitives::make_sheet(&rows, 0.01, false, 1).unwrap();
        assert!(mesh.verts.len() > 1500, "verts={}", mesh.verts.len());
        let mut skel = RigSkeleton::new();
        skel.add_bone(RigBone::new("left", None, Vec3::new(-0.8, 0.0, 0.1), Vec3::new(-0.2, 0.0, 0.1)))
            .unwrap();
        skel.add_bone(RigBone::new("right", None, Vec3::new(0.2, 0.0, 0.1), Vec3::new(0.8, 0.0, 0.1)))
            .unwrap();
        let names = vec!["left".to_string(), "right".to_string()];
        let weights = compute_bone_heat_weights(&mesh, &skel, &names).unwrap();
        assert_eq!(weights.len(), mesh.verts.len());
        for vw in &weights {
            let sum: f32 = vw.weights.iter().sum();
            assert!((sum - 1.0).abs() < 1e-4 && vw.weights.iter().all(|w| w.is_finite()), "sum={sum}");
        }
    }

    #[test]
    fn rig02_deform_stack_supports_bbone_and_envelope() {
        let mesh = geometry::core::primitives::make_box(0.4, 1.0, 0.4, 2);
        let mut skel = RigSkeleton::new();
        let mut b = RigBone::new("b", None, Vec3::new(0.0, -0.5, 0.0), Vec3::new(0.0, 0.5, 0.0));
        b.envelope_dist = 1.0;
        b.local_rot = Quat::from_rotation_z(std::f32::consts::FRAC_PI_4);
        skel.add_bone(b).unwrap();
        let poses = skel.evaluate_world_poses().unwrap();
        let names = vec!["b".to_string()];
        let vw = compute_envelope_weights(&mesh, &skel, &names).unwrap();
        let binding = SkinBinding {
            part_name: "p".into(),
            bone_names: names,
            vertex_weights: vw,
        };
        let env_out = evaluate_deform_stack(
            &mesh,
            &skel,
            &poses,
            &binding,
            &[DeformStackEntry {
                kind: DeformStackKind::Envelope,
                influence: 1.0,
                mask: None,
                invert_mask: false,
            }],
        )
        .unwrap();
        let bb_out = evaluate_deform_stack(
            &mesh,
            &skel,
            &poses,
            &binding,
            &[DeformStackEntry {
                kind: DeformStackKind::BBone,
                influence: 1.0,
                mask: None,
                invert_mask: false,
            }],
        )
        .unwrap();
        assert_eq!(env_out.len(), mesh.verts.len());
        assert_eq!(bb_out.len(), mesh.verts.len());
        assert!(env_out.iter().all(|p| p.is_finite()) && bb_out.iter().all(|p| p.is_finite()));
    }

    #[test]
    fn rig05_bbw_runs_sparse_biharmonic_above_1500_verts() {
        // 30x30 2-sided sheet = 1,800 vertices (> 1,500 old fallback threshold).
        let mut rows = Vec::new();
        for r in 0..30 {
            let mut row = Vec::new();
            for c in 0..30 {
                row.push(geometry::core::math::Vec3::new(
                    (c as f64) / 29.0 * 2.0 - 1.0,
                    (r as f64) / 29.0 * 2.0 - 1.0,
                    0.0,
                ));
            }
            rows.push(row);
        }
        let mesh = geometry::core::primitives::make_sheet(&rows, 0.01, false, 1).unwrap();
        assert!(mesh.verts.len() > 1500);
        let mut skel = RigSkeleton::new();
        skel.add_bone(RigBone::new("left", None, Vec3::new(-0.8, 0.0, 0.1), Vec3::new(-0.2, 0.0, 0.1)))
            .unwrap();
        skel.add_bone(RigBone::new("right", None, Vec3::new(0.2, 0.0, 0.1), Vec3::new(0.8, 0.0, 0.1)))
            .unwrap();
        let names = vec!["left".to_string(), "right".to_string()];
        let weights = compute_bbw_weights(&mesh, &skel, &names, &BbwParams::default()).unwrap();
        assert_eq!(weights.len(), mesh.verts.len());
        for vw in &weights {
            let sum: f32 = vw.weights.iter().sum();
            assert!((sum - 1.0).abs() < 1e-4 && vw.weights.iter().all(|w| w.is_finite()), "sum={sum}");
        }
    }
}
