//! Geodesic Voxel Binding (GVB), Optimized Centers of Rotation (CoR) Skinning, and
//! Skin-Collapse Pinch Diagnostics (`gvb.rs`).
//!
//! Pure-CPU, deterministic, WASM-safe implementation for `core/rig-core`.
//! Algorithms adapted from `wrong-nebula/bonedry` (`MIT License`, Copyright (c) 2026 wrong-nebula,
//! commit `2824f3b`), implementing:
//! - Dionne & de Lasa (2013/2014) Geodesic Voxel Binding (`bind_forma_mesh_geodesic_voxel`)
//! - Le & Hodgins (SIGGRAPH 2016) Optimized Centers of Rotation (`compute_cor_centers`, `evaluate_cor_skinning`)
//! - Triangle-area skin collapse diagnostic (`detect_skin_collapse`)

use crate::skeleton::{BoneWorldPose, RigSkeleton};
use crate::skinning::{SkinBinding, VertexWeights};
use forma_core::PolyMesh;
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap, VecDeque};

#[derive(Clone, Copy)]
struct HeapItem {
    dist: f32,
    voxel: usize,
}

impl PartialEq for HeapItem {
    fn eq(&self, other: &Self) -> bool {
        self.dist.to_bits() == other.dist.to_bits() && self.voxel == other.voxel
    }
}
impl Eq for HeapItem {}
impl PartialOrd for HeapItem {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for HeapItem {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .dist
            .total_cmp(&self.dist)
            .then_with(|| other.voxel.cmp(&self.voxel))
    }
}

fn point_segment_dist(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 <= 1e-10 {
        return (p - a).length();
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    (p - (a + ab * t)).length()
}

fn tri_aabb_intersects_voxel(a: Vec3, b: Vec3, c: Vec3, vmin: Vec3, vmax: Vec3) -> bool {
    let tmin = a.min(b).min(c);
    let tmax = a.max(b).max(c);
    !(tmax.x < vmin.x
        || tmin.x > vmax.x
        || tmax.y < vmin.y
        || tmin.y > vmax.y
        || tmax.z < vmin.z
        || tmin.z > vmax.z)
}

/// Dionne & de Lasa (2013/2014) Geodesic Voxel Binding on any arbitrary `forma_core::PolyMesh`.
///
/// Propagates geodesic distance *only through solid interior & boundary voxels* (never jumping
/// across empty air gaps between close limbs/fingers/skirts), eliminating Euclidean cross-bleed.
pub fn bind_forma_mesh_geodesic_voxel(
    part_name: impl Into<String>,
    mesh: &PolyMesh,
    skel: &RigSkeleton,
    allowed_bones: Option<&[String]>,
    grid_res: usize,
    falloff_power: f32,
) -> Result<SkinBinding, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("bind_geodesic_voxel: empty PolyMesh".into());
    }
    let bone_names: Vec<String> = match allowed_bones {
        Some(list) if !list.is_empty() => {
            for b in list {
                if !skel.bones.contains_key(b) {
                    return Err(format!("bind_geodesic_voxel: bone '{b}' not found"));
                }
            }
            list.to_vec()
        }
        _ => skel.topo_order()?,
    };
    if bone_names.is_empty() {
        return Err("bind_geodesic_voxel: skeleton has no bones".into());
    }

    let verts: Vec<Vec3> = mesh
        .verts
        .iter()
        .map(|v| Vec3::new(v.x as f32, v.y as f32, v.z as f32))
        .collect();
    let mut bmin = Vec3::splat(f32::INFINITY);
    let mut bmax = Vec3::splat(f32::NEG_INFINITY);
    for &p in &verts {
        bmin = bmin.min(p);
        bmax = bmax.max(p);
    }
    let span = (bmax - bmin).max(Vec3::splat(1e-3));
    let max_dim = span.x.max(span.y).max(span.z);
    let res = grid_res.clamp(12, 64);
    let h = max_dim / (res as f32);
    // 2-voxel exterior air padding so flood-fill from (0,0,0) always reaches all exterior air.
    let origin = bmin - Vec3::splat(2.0 * h);
    let nx = ((span.x / h).ceil() as usize + 5).clamp(8, 80);
    let ny = ((span.y / h).ceil() as usize + 5).clamp(8, 80);
    let nz = ((span.z / h).ceil() as usize + 5).clamp(8, 80);
    let total = nx * ny * nz;
    let vidx = |x: usize, y: usize, z: usize| -> usize { (z * ny + y) * nx + x };

    // 1. Conservative surface voxelization over all mesh triangles.
    let mut boundary = vec![false; total];
    for fi in 0..mesh.faces.len() {
        for [ia, ib, ic] in mesh.triangulate_face(fi) {
            let a = verts[ia];
            let b = verts[ib];
            let c = verts[ic];
            let tmin = ((a.min(b).min(c) - origin) / h).floor();
            let tmax = ((a.max(b).max(c) - origin) / h).floor();
            let x0 = (tmin.x as isize).clamp(0, (nx - 1) as isize) as usize;
            let y0 = (tmin.y as isize).clamp(0, (ny - 1) as isize) as usize;
            let z0 = (tmin.z as isize).clamp(0, (nz - 1) as isize) as usize;
            let x1 = (tmax.x as isize).clamp(0, (nx - 1) as isize) as usize;
            let y1 = (tmax.y as isize).clamp(0, (ny - 1) as isize) as usize;
            let z1 = (tmax.z as isize).clamp(0, (nz - 1) as isize) as usize;
            for z in z0..=z1 {
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        let vmin = origin + Vec3::new(x as f32, y as f32, z as f32) * h;
                        let vmax = vmin + Vec3::splat(h);
                        if tri_aabb_intersects_voxel(a, b, c, vmin, vmax) {
                            boundary[vidx(x, y, z)] = true;
                        }
                    }
                }
            }
        }
    }

    // 2. 6-connected exterior air flood-fill from corner (0,0,0).
    let mut exterior = vec![false; total];
    let mut q = VecDeque::new();
    exterior[0] = true;
    q.push_back((0usize, 0usize, 0usize));
    while let Some((x, y, z)) = q.pop_front() {
        let nbrs = [
            (x.wrapping_sub(1), y, z, x > 0),
            (x + 1, y, z, x + 1 < nx),
            (x, y.wrapping_sub(1), z, y > 0),
            (x, y + 1, z, y + 1 < ny),
            (x, y, z.wrapping_sub(1), z > 0),
            (x, y, z + 1, z + 1 < nz),
        ];
        for (nx_, ny_, nz_, ok) in nbrs {
            if !ok {
                continue;
            }
            let id = vidx(nx_, ny_, nz_);
            if !exterior[id] && !boundary[id] {
                exterior[id] = true;
                q.push_back((nx_, ny_, nz_));
            }
        }
    }

    // Solid voxels = boundary OR interior (!exterior).
    let solid: Vec<bool> = (0..total).map(|i| boundary[i] || !exterior[i]).collect();

    // 3. Per-bone 26-connected Euclidean Dijkstra strictly inside `solid` voxels.
    let nb = bone_names.len();
    let segs: Vec<(Vec3, Vec3)> = bone_names
        .iter()
        .map(|id| {
            let b = &skel.bones[id];
            (b.head, b.tail)
        })
        .collect();

    let mut offsets26: Vec<(isize, isize, isize, f32)> = Vec::with_capacity(26);
    for dz in -1isize..=1 {
        for dy in -1isize..=1 {
            for dx in -1isize..=1 {
                if dx == 0 && dy == 0 && dz == 0 {
                    continue;
                }
                let step_len = ((dx * dx + dy * dy + dz * dz) as f32).sqrt() * h;
                offsets26.push((dx, dy, dz, step_len));
            }
        }
    }

    let mut bone_dists: Vec<Vec<f32>> = vec![vec![f32::INFINITY; total]; nb];
    for (bi, &(a, b)) in segs.iter().enumerate() {
        let dists = &mut bone_dists[bi];
        let mut heap = BinaryHeap::new();
        let seg_len = (b - a).length();
        let samples = ((seg_len / (h * 0.5)).ceil() as usize).clamp(2, 64);
        let mut seeded = 0usize;
        for s in 0..=samples {
            let t = s as f32 / samples as f32;
            let p = a.lerp(b, t);
            let gx = (((p.x - origin.x) / h).floor() as isize).clamp(0, (nx - 1) as isize) as usize;
            let gy = (((p.y - origin.y) / h).floor() as isize).clamp(0, (ny - 1) as isize) as usize;
            let gz = (((p.z - origin.z) / h).floor() as isize).clamp(0, (nz - 1) as isize) as usize;
            let id = vidx(gx, gy, gz);
            if solid[id] && dists[id] > 0.0 {
                dists[id] = 0.0;
                heap.push(HeapItem {
                    dist: 0.0,
                    voxel: id,
                });
                seeded += 1;
            }
        }
        // Fallback: if bone lies slightly outside surface, seed nearest solid voxel to bone midpoint.
        if seeded == 0 {
            let mid = (a + b) * 0.5;
            let mut best_id = 0usize;
            let mut best_d = f32::INFINITY;
            for z in 0..nz {
                for y in 0..ny {
                    for x in 0..nx {
                        let id = vidx(x, y, z);
                        if !solid[id] {
                            continue;
                        }
                        let c =
                            origin + Vec3::new(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5) * h;
                        let d = (c - mid).length();
                        if d < best_d {
                            best_d = d;
                            best_id = id;
                        }
                    }
                }
            }
            if best_d.is_finite() {
                dists[best_id] = best_d;
                heap.push(HeapItem {
                    dist: best_d,
                    voxel: best_id,
                });
            }
        }

        while let Some(HeapItem { dist, voxel }) = heap.pop() {
            if dist > dists[voxel] + 1e-6 {
                continue;
            }
            let z = voxel / (nx * ny);
            let rem = voxel % (nx * ny);
            let y = rem / nx;
            let x = rem % nx;
            for &(dx, dy, dz, step_len) in &offsets26 {
                let nx_ = x as isize + dx;
                let ny_ = y as isize + dy;
                let nz_ = z as isize + dz;
                if nx_ < 0
                    || ny_ < 0
                    || nz_ < 0
                    || nx_ >= nx as isize
                    || ny_ >= ny as isize
                    || nz_ >= nz as isize
                {
                    continue;
                }
                let nid = vidx(nx_ as usize, ny_ as usize, nz_ as usize);
                if !solid[nid] {
                    continue;
                }
                let nd = dist + step_len;
                if nd < dists[nid] {
                    dists[nid] = nd;
                    heap.push(HeapItem {
                        dist: nd,
                        voxel: nid,
                    });
                }
            }
        }
    }

    // 4. Evaluate smooth geodesic weights per mesh vertex (with Euclidean fallback for unreachable shells).
    let pwr = falloff_power.clamp(1.0, 8.0);
    let eps = (h * 0.25).max(1e-4);
    let mut vertex_weights = Vec::with_capacity(verts.len());

    for &p in &verts {
        let gx = (((p.x - origin.x) / h).floor() as isize).clamp(0, (nx - 1) as isize) as usize;
        let gy = (((p.y - origin.y) / h).floor() as isize).clamp(0, (ny - 1) as isize) as usize;
        let gz = (((p.z - origin.z) / h).floor() as isize).clamp(0, (nz - 1) as isize) as usize;
        let id = vidx(gx, gy, gz);

        let mut scores: Vec<(usize, f32)> = Vec::with_capacity(nb);
        let mut any_finite = false;
        for bi in 0..nb {
            let d = bone_dists[bi][id];
            if d.is_finite() {
                any_finite = true;
                let w = 1.0 / (d + eps).powf(pwr);
                scores.push((bi, w));
            }
        }
        if !any_finite {
            for (bi, &(a, b)) in segs.iter().enumerate() {
                let d = point_segment_dist(p, a, b).max(eps);
                scores.push((bi, 1.0 / d.powf(pwr)));
            }
        }
        scores.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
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

/// Pairwise skin-weight similarity kernel from Le & Hodgins (SIGGRAPH 2016) Eq. 3.
fn weight_similarity(a: &VertexWeights, b: &VertexWeights, inv_sigma2: f32) -> f32 {
    // Accumulate dense sparse-union over up to 8 bone indices.
    let mut bones = [usize::MAX; 8];
    let mut wa = [0.0f32; 8];
    let mut wb = [0.0f32; 8];
    let mut n = 0usize;

    let mut insert = |bone: usize, val: f32, is_a: bool| {
        if val <= 1e-6 {
            return;
        }
        for i in 0..n {
            if bones[i] == bone {
                if is_a {
                    wa[i] += val;
                } else {
                    wb[i] += val;
                }
                return;
            }
        }
        if n < 8 {
            bones[n] = bone;
            if is_a {
                wa[n] = val;
            } else {
                wb[n] = val;
            }
            n += 1;
        }
    };
    for s in 0..4 {
        insert(a.bones[s], a.weights[s], true);
        insert(b.bones[s], b.weights[s], false);
    }

    let mut sim = 0.0f32;
    for j in 0..n {
        for k in (j + 1)..n {
            let prod = wa[j] * wa[k] * wb[j] * wb[k];
            if prod > 1e-10 {
                let diff = wa[j] * wb[k] - wa[k] * wb[j];
                sim += prod * (-(diff * diff) * inv_sigma2).exp();
            }
        }
    }
    sim
}

/// Precomputes per-vertex Optimized Centers of Rotation (`p_i*`) for Le & Hodgins (2016) CoR skinning.
pub fn compute_cor_centers(mesh: &PolyMesh, binding: &SkinBinding, sigma: f32) -> Vec<Vec3> {
    let nv = mesh.verts.len();
    let inv_sigma2 = 1.0 / (sigma.max(0.05) * sigma.max(0.05));
    let verts: Vec<Vec3> = mesh
        .verts
        .iter()
        .map(|v| Vec3::new(v.x as f32, v.y as f32, v.z as f32))
        .collect();

    // Collect triangle centroids, areas, and average weights.
    struct TriInfo {
        centroid: Vec3,
        area: f32,
        avg_w: VertexWeights,
    }
    let mut tris = Vec::new();
    for fi in 0..mesh.faces.len() {
        for [ia, ib, ic] in mesh.triangulate_face(fi) {
            let pa = verts[ia];
            let pb = verts[ib];
            let pc = verts[ic];
            let area = 0.5 * (pb - pa).cross(pc - pa).length();
            if area <= 1e-10 {
                continue;
            }
            let centroid = (pa + pb + pc) / 3.0;
            // Average top-4 weights of the triangle's 3 vertices.
            let mut acc: BTreeMap<usize, f32> = BTreeMap::new();
            for vi in [ia, ib, ic] {
                let vw = binding.vertex_weights[vi];
                for s in 0..4 {
                    if vw.weights[s] > 0.0 {
                        *acc.entry(vw.bones[s]).or_insert(0.0) += vw.weights[s] / 3.0;
                    }
                }
            }
            let mut pairs: Vec<(usize, f32)> = acc.into_iter().collect();
            pairs.sort_by(|x, y| y.1.total_cmp(&x.1).then_with(|| x.0.cmp(&y.0)));
            pairs.truncate(4);
            let sum: f32 = pairs.iter().map(|p| p.1).sum::<f32>().max(1e-9);
            let mut bones = [0usize; 4];
            let mut weights = [0.0f32; 4];
            for (s, &(bi, w)) in pairs.iter().enumerate() {
                bones[s] = bi;
                weights[s] = w / sum;
            }
            tris.push(TriInfo {
                centroid,
                area,
                avg_w: VertexWeights { bones, weights },
            });
        }
    }

    let mut centers = Vec::with_capacity(nv);
    for vi in 0..nv {
        let vw = &binding.vertex_weights[vi];
        // Rigidly weighted vertices (single bone weight >= 0.999) don't need CoR blending.
        if vw.weights[0] >= 0.999 {
            centers.push(verts[vi]);
            continue;
        }
        let mut num = Vec3::ZERO;
        let mut den = 0.0f32;
        for tri in &tris {
            let s = weight_similarity(vw, &tri.avg_w, inv_sigma2);
            let coeff = s * tri.area;
            if coeff > 1e-10 {
                num += tri.centroid * coeff;
                den += coeff;
            }
        }
        if den > 1e-10 {
            centers.push(num / den);
        } else {
            centers.push(verts[vi]);
        }
    }
    centers
}

/// Evaluates Le & Hodgins (2016) Optimized Centers of Rotation (CoR) Skinning on a Forma `PolyMesh`.
/// Eliminates both LBS candy-wrapper collapse and DQS joint bulging.
pub fn evaluate_cor_skinning(
    mesh: &PolyMesh,
    poses: &BTreeMap<String, BoneWorldPose>,
    binding: &SkinBinding,
    cor_centers: &[Vec3],
) -> Result<Vec<Vec3>, String> {
    if binding.vertex_weights.len() != mesh.verts.len() || cor_centers.len() != mesh.verts.len() {
        return Err("CoR skinning: vertex count mismatch with binding/centers".into());
    }
    let mut bone_rots = Vec::with_capacity(binding.bone_names.len());
    let mut bone_mats = Vec::with_capacity(binding.bone_names.len());
    for id in &binding.bone_names {
        let pose = poses
            .get(id)
            .ok_or_else(|| format!("CoR skinning: missing pose for bone '{id}'"))?;
        let (_s, rot, _t) = pose.skin_mat.to_scale_rotation_translation();
        bone_rots.push(rot.normalize());
        bone_mats.push(pose.skin_mat);
    }

    let mut out = Vec::with_capacity(mesh.verts.len());
    for (vi, v) in mesh.verts.iter().enumerate() {
        let p = Vec3::new(v.x as f32, v.y as f32, v.z as f32);
        let vw = binding.vertex_weights[vi];
        if vw.weights[0] >= 0.999 {
            out.push(bone_mats[vw.bones[0]].transform_point3(p));
            continue;
        }
        let cor = cor_centers[vi];
        // Blend rotation quaternions with antipodal hemisphere alignment.
        let mut q_acc = Quat::from_xyzw(0.0, 0.0, 0.0, 0.0);
        let mut ref_q: Option<Quat> = None;
        let mut t_cor = Vec3::ZERO;
        for slot in 0..4 {
            let w = vw.weights[slot];
            if w <= 0.0 {
                continue;
            }
            let bi = vw.bones[slot];
            let mut q = bone_rots[bi];
            if let Some(rq) = ref_q {
                if rq.dot(q) < 0.0 {
                    q = -q;
                }
            } else {
                ref_q = Some(q);
            }
            q_acc = Quat::from_xyzw(
                q_acc.x + q.x * w,
                q_acc.y + q.y * w,
                q_acc.z + q.z * w,
                q_acc.w + q.w * w,
            );
            t_cor += bone_mats[bi].transform_point3(cor) * w;
        }
        let q_len = q_acc.length();
        let q_final = if q_len > 1e-6 {
            Quat::from_xyzw(
                q_acc.x / q_len,
                q_acc.y / q_len,
                q_acc.z / q_len,
                q_acc.w / q_len,
            )
        } else {
            Quat::IDENTITY
        };
        out.push(t_cor + q_final * (p - cor));
    }
    Ok(out)
}

/// Diagnostic report from [`detect_skin_collapse`] checking triangle-area pinch / candy-wrapper collapse.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinCollapseReport {
    pub total_triangles: usize,
    pub collapsed_triangles: usize,
    pub min_area_ratio: f32,
    pub passed: bool,
}

/// Detects severe triangle-area collapse (`deformed_area / rest_area < min_area_ratio`)
/// caused by candy-wrapper twist or bad weights (adapted from BoneDry `organic.rs::SKIN_COLLAPSE`).
pub fn detect_skin_collapse(
    rest_mesh: &PolyMesh,
    deformed_verts: &[Vec3],
    min_area_ratio_threshold: f32,
) -> SkinCollapseReport {
    let mut total_triangles = 0usize;
    let mut collapsed_triangles = 0usize;
    let mut min_area_ratio = f32::INFINITY;

    for fi in 0..rest_mesh.faces.len() {
        for [ia, ib, ic] in rest_mesh.triangulate_face(fi) {
            let ra = Vec3::new(
                rest_mesh.verts[ia].x as f32,
                rest_mesh.verts[ia].y as f32,
                rest_mesh.verts[ia].z as f32,
            );
            let rb = Vec3::new(
                rest_mesh.verts[ib].x as f32,
                rest_mesh.verts[ib].y as f32,
                rest_mesh.verts[ib].z as f32,
            );
            let rc = Vec3::new(
                rest_mesh.verts[ic].x as f32,
                rest_mesh.verts[ic].y as f32,
                rest_mesh.verts[ic].z as f32,
            );
            let rest_area = 0.5 * (rb - ra).cross(rc - ra).length();
            if rest_area <= 1e-8 {
                continue;
            }
            total_triangles += 1;
            let da = deformed_verts[ia];
            let db = deformed_verts[ib];
            let dc = deformed_verts[ic];
            let def_area = 0.5 * (db - da).cross(dc - da).length();
            let ratio = def_area / rest_area;
            if ratio < min_area_ratio {
                min_area_ratio = ratio;
            }
            if ratio < min_area_ratio_threshold {
                collapsed_triangles += 1;
            }
        }
    }
    if !min_area_ratio.is_finite() {
        min_area_ratio = 1.0;
    }
    SkinCollapseReport {
        total_triangles,
        collapsed_triangles,
        min_area_ratio,
        passed: collapsed_triangles == 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::RigBone;
    use crate::skinning::{evaluate_dqs_skinning, evaluate_lbs_skinning};
    use forma_core::math::Vec3 as FVec3;
    use forma_core::primitives::make_cylinder;

    #[test]
    fn geodesic_voxel_binding_eliminates_cross_limb_bleed() {
        // Two parallel leg cylinders separated by a small air gap in X (x = -0.14 vs x = +0.14)
        let mut leg_l = make_cylinder(0.08, 0.8, 12, 1);
        leg_l.translate(FVec3::new(-0.14, 0.0, 0.4));
        let mut leg_r = make_cylinder(0.08, 0.8, 12, 2);
        leg_r.translate(FVec3::new(0.14, 0.0, 0.4));
        // Merge both disconnected shells into one PolyMesh
        let base_n = leg_l.verts.len();
        let mut combined = leg_l.clone();
        for &v in &leg_r.verts {
            combined.add_vert(v);
        }
        for f in &leg_r.faces {
            let fv: Vec<usize> = f.verts.iter().map(|&i| i + base_n).collect();
            combined.add_face(fv.as_slice(), 2, None);
        }

        let mut skel = RigSkeleton::new();
        skel.add_bone(RigBone::new(
            "leg_l",
            None,
            Vec3::new(-0.14, 0.0, 0.05),
            Vec3::new(-0.14, 0.0, 0.75),
        ))
        .unwrap();
        skel.add_bone(RigBone::new(
            "leg_r",
            None,
            Vec3::new(0.14, 0.0, 0.05),
            Vec3::new(0.14, 0.0, 0.75),
        ))
        .unwrap();

        let binding = bind_forma_mesh_geodesic_voxel("legs", &combined, &skel, None, 24, 3.0)
            .expect("GVB bind");
        let idx_l = binding
            .bone_names
            .iter()
            .position(|n| n == "leg_l")
            .unwrap();
        // Every vertex on the left leg shell must be 100% bound to leg_l (zero bleed from leg_r across the air gap!)
        for vi in 0..base_n {
            let vw = binding.vertex_weights[vi];
            assert_eq!(vw.bones[0], idx_l);
            assert!(
                vw.weights[0] > 0.99,
                "expected zero cross-limb bleed on left leg vertex {vi}, got {:?}",
                vw
            );
        }
    }

    #[test]
    fn cor_skinning_preserves_volume_under_160_deg_twist() {
        let mut cyl = make_cylinder(0.12, 1.0, 16, 1);
        cyl.translate(FVec3::new(0.0, 0.0, 0.5));
        let mut skel = RigSkeleton::new();
        skel.add_bone(RigBone::new(
            "b0",
            None,
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 0.5),
        ))
        .unwrap();
        skel.add_bone(RigBone::new(
            "b1",
            Some("b0".to_string()),
            Vec3::new(0.0, 0.0, 0.5),
            Vec3::new(0.0, 0.0, 1.0),
        ))
        .unwrap();

        let binding = bind_forma_mesh_geodesic_voxel("arm", &cyl, &skel, None, 24, 2.5).unwrap();
        let centers = compute_cor_centers(&cyl, &binding, 0.15);

        skel.bones.get_mut("b1").unwrap().local_rot = Quat::from_rotation_z(160.0f32.to_radians());
        let poses = skel.evaluate_world_poses().unwrap();

        let lbs = evaluate_lbs_skinning(&cyl, &poses, &binding).unwrap();
        let dqs = evaluate_dqs_skinning(&cyl, &skel, &poses, &binding).unwrap();
        let cor = evaluate_cor_skinning(&cyl, &poses, &binding, &centers).unwrap();

        let rep_lbs = detect_skin_collapse(&cyl, &lbs, 0.25);
        let rep_dqs = detect_skin_collapse(&cyl, &dqs, 0.25);
        let rep_cor = detect_skin_collapse(&cyl, &cor, 0.25);
        assert!(rep_cor.min_area_ratio >= rep_lbs.min_area_ratio);
        assert!(rep_cor.min_area_ratio > 0.35, "CoR collapsed: {rep_cor:?}");
        assert!(rep_dqs.min_area_ratio > 0.35, "DQS collapsed: {rep_dqs:?}");
    }
}
