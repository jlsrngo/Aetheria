//! Unified 12-bin SAH BVH & nearest/raycast query kernel for `PolyMesh` (`enhanced::bvh`).
//!
//! Portions adapted from TextureCraft `crates/geom/src/bvh.rs`
//! (Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors, MIT OR Apache-2.0)
//! ported to `f64` `forma_core::math::Vec3`, pure CPU, deterministic, WASM-safe.

use crate::math::{Aabb, Vec3};
use crate::mesh::PolyMesh;

const SAH_BINS: usize = 12;
const LEAF_SIZE: usize = 4;
const MAX_BVH_DEPTH: usize = 56;
const TRAVERSAL_COST: f64 = 1.25;
const EDGE_SLACK: f64 = 1e-9;

/// Triangle stored in the BVH acceleration structure.
#[derive(Debug, Clone, Copy)]
pub struct BvhTri {
    pub verts: [Vec3; 3],
    pub shading_normals: [Vec3; 3],
    pub geo_normal: Vec3,
    pub uvs: [[f32; 2]; 3],
    pub face: usize,
    pub tri: usize,
    pub mat_id: u16,
    pub centroid: Vec3,
    pub bmin: Vec3,
    pub bmax: Vec3,
}

/// Ray-triangle intersection hit in `PolyMesh` object space (`f64`).
#[derive(Debug, Clone, Copy)]
pub struct RayHit {
    pub t: f64,
    pub tri: usize,
    pub face: usize,
    pub mat_id: u16,
    pub bary: [f64; 2],
    pub pos: Vec3,
    pub shading_normal: Vec3,
    pub geo_normal: Vec3,
    pub front_face: bool,
}

/// Closest-point-on-triangle query result (`nearest_point`).
#[derive(Debug, Clone, Copy)]
pub struct ClosestPoint {
    pub dist_sq: f64,
    pub tri: usize,
    pub face: usize,
    pub mat_id: u16,
    pub bary: [f64; 2],
    pub pos: Vec3,
    pub shading_normal: Vec3,
    pub geo_normal: Vec3,
}

#[derive(Debug, Clone, Copy)]
struct BvhNode {
    bmin: Vec3,
    bmax: Vec3,
    first: usize,
    count: usize,
}

/// Flat 12-bin SAH bounding volume hierarchy over a triangulated [`PolyMesh`].
#[derive(Debug, Clone)]
pub struct MeshBvh {
    tris: Vec<BvhTri>,
    nodes: Vec<BvhNode>,
    orig_to_bvh: Vec<usize>,
}

#[inline]
fn axis_val(v: Vec3, axis: usize) -> f64 {
    match axis {
        0 => v.x,
        1 => v.y,
        _ => v.z,
    }
}

#[inline]
fn slab_axis(orig: f64, dir: f64, inv: f64, bmin: f64, bmax: f64) -> (f64, f64) {
    if dir == 0.0 {
        if orig < bmin || orig > bmax {
            (f64::INFINITY, f64::NEG_INFINITY)
        } else {
            (f64::NEG_INFINITY, f64::INFINITY)
        }
    } else {
        let t0 = (bmin - orig) * inv;
        let t1 = (bmax - orig) * inv;
        if t0 <= t1 {
            (t0, t1)
        } else {
            (t1, t0)
        }
    }
}

#[inline]
fn safe_inv(x: f64) -> f64 {
    if x != 0.0 {
        1.0 / x
    } else {
        0.0
    }
}

#[inline]
fn aabb_surface_area(bmin: Vec3, bmax: Vec3) -> f64 {
    let e = bmax - bmin;
    if e.x < 0.0 || e.y < 0.0 || e.z < 0.0 {
        return 0.0;
    }
    2.0 * (e.x * e.y + e.y * e.z + e.z * e.x)
}

#[inline]
fn slab_t(
    orig: Vec3,
    dir: Vec3,
    inv_dir: Vec3,
    bmin: Vec3,
    bmax: Vec3,
    t_min: f64,
    t_max: f64,
) -> Option<f64> {
    let (tx0, tx1) = slab_axis(orig.x, dir.x, inv_dir.x, bmin.x, bmax.x);
    let (ty0, ty1) = slab_axis(orig.y, dir.y, inv_dir.y, bmin.y, bmax.y);
    let (tz0, tz1) = slab_axis(orig.z, dir.z, inv_dir.z, bmin.z, bmax.z);

    let tmin = t_min.max(tx0).max(ty0).max(tz0);
    let tmax = t_max.min(tx1).min(ty1).min(tz1);
    (tmax >= tmin).then_some(tmin)
}

#[inline]
fn point_aabb_dist_sq(p: Vec3, bmin: Vec3, bmax: Vec3) -> f64 {
    let dx = (bmin.x - p.x).max(0.0).max(p.x - bmax.x);
    let dy = (bmin.y - p.y).max(0.0).max(p.y - bmax.y);
    let dz = (bmin.z - p.z).max(0.0).max(p.z - bmax.z);
    dx * dx + dy * dy + dz * dz
}

/// Möller–Trumbore double-sided ray-triangle intersection returning `(t, u, v)` where `w = 1 - u - v`.
#[inline]
fn ray_tri_mt(orig: Vec3, dir: Vec3, v0: Vec3, v1: Vec3, v2: Vec3, t_min: f64, t_max: f64) -> Option<(f64, f64, f64)> {
    let e1 = v1 - v0;
    let e2 = v2 - v0;
    let pvec = dir.cross(e2);
    let det = e1.dot(pvec);
    if det.abs() < 1e-16 {
        return None;
    }
    let inv_det = 1.0 / det;
    let tvec = orig - v0;
    let u = tvec.dot(pvec) * inv_det;
    if !(-EDGE_SLACK..=1.0 + EDGE_SLACK).contains(&u) {
        return None;
    }
    let qvec = tvec.cross(e1);
    let v = dir.dot(qvec) * inv_det;
    if v < -EDGE_SLACK || u + v > 1.0 + EDGE_SLACK {
        return None;
    }
    let t = e2.dot(qvec) * inv_det;
    if t < t_min || t > t_max || !t.is_finite() {
        return None;
    }
    Some((t, u.clamp(0.0, 1.0), v.clamp(0.0, 1.0)))
}

/// Ericson 5.1.5 Voronoi-region closest point on triangle `(a, b, c)` returning `(closest_point, bary_u, bary_v)`
/// so `pos = a * (1 - u - v) + b * u + c * v`.
#[inline]
fn closest_point_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (Vec3, f64, f64) {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, 0.0, 0.0);
    }

    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, 1.0, 0.0);
    }

    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a + ab * v, v, 0.0);
    }

    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, 0.0, 1.0);
    }

    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a + ac * w, 0.0, w);
    }

    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * w, 1.0 - w, w);
    }

    let denom = 1.0 / (va + vb + vc);
    let u = vb * denom;
    let v = vc * denom;
    (a + ab * u + ac * v, u, v)
}

impl MeshBvh {
    /// Builds a deterministic 12-bin SAH BVH directly from `mesh`.
    pub fn build(mesh: &PolyMesh) -> Self {
        let nv = mesh.verts.len();
        let all_faces_safe = mesh.faces.iter().all(|f| {
            f.verts.len() >= 3 && f.verts.iter().all(|&vi| vi < nv && mesh.verts[vi].is_finite())
        });
        let corner_normals = if all_faces_safe {
            mesh.compute_corner_normals()
        } else {
            Vec::new()
        };
        let mut tris = Vec::with_capacity(mesh.faces.len() * 2);

        for (fi, f) in mesh.faces.iter().enumerate() {
            if f.verts.len() < 3
                || f.verts
                    .iter()
                    .any(|&vi| vi >= nv || !mesh.verts[vi].is_finite())
            {
                continue;
            }
            let fn_raw = mesh.face_normal(fi);
            for [c0, c1, c2] in mesh.triangulate_face_corners(fi) {
                let i0 = f.verts[c0];
                let i1 = f.verts[c1];
                let i2 = f.verts[c2];
                if i0 >= nv || i1 >= nv || i2 >= nv {
                    continue;
                }
                let p0 = mesh.verts[i0];
                let p1 = mesh.verts[i1];
                let p2 = mesh.verts[i2];
                if !p0.is_finite() || !p1.is_finite() || !p2.is_finite() {
                    continue;
                }
                let cross = (p1 - p0).cross(p2 - p0);
                if cross.len_sq() < 1e-24 {
                    continue;
                }
                let geo_normal = cross.normalized();
                let n0 = corner_normals
                    .get(fi)
                    .and_then(|cn| cn.get(c0))
                    .copied()
                    .unwrap_or(fn_raw)
                    .normalized();
                let n1 = corner_normals
                    .get(fi)
                    .and_then(|cn| cn.get(c1))
                    .copied()
                    .unwrap_or(fn_raw)
                    .normalized();
                let n2 = corner_normals
                    .get(fi)
                    .and_then(|cn| cn.get(c2))
                    .copied()
                    .unwrap_or(fn_raw)
                    .normalized();
                let u0 = f.uvs.get(c0).copied().unwrap_or([0.0, 0.0]);
                let u1 = f.uvs.get(c1).copied().unwrap_or([0.0, 0.0]);
                let u2 = f.uvs.get(c2).copied().unwrap_or([0.0, 0.0]);
                let tid = tris.len();
                tris.push(BvhTri {
                    verts: [p0, p1, p2],
                    shading_normals: [n0, n1, n2],
                    geo_normal,
                    uvs: [u0, u1, u2],
                    face: fi,
                    tri: tid,
                    mat_id: f.mat_id,
                    centroid: (p0 + p1 + p2) / 3.0,
                    bmin: p0.min(p1).min(p2),
                    bmax: p0.max(p1).max(p2),
                });
            }
        }

        let total = tris.len();
        let mut bvh = Self {
            nodes: Vec::with_capacity(total.saturating_mul(2).max(1)),
            tris,
            orig_to_bvh: vec![0; total],
        };
        if !bvh.tris.is_empty() {
            bvh.nodes.push(BvhNode {
                bmin: Vec3::ZERO,
                bmax: Vec3::ZERO,
                first: 0,
                count: total,
            });
            bvh.subdivide(0, 0, total, 0);
            for (bvh_i, t) in bvh.tris.iter().enumerate() {
                if t.tri < bvh.orig_to_bvh.len() {
                    bvh.orig_to_bvh[t.tri] = bvh_i;
                }
            }
        }
        bvh
    }

    fn subdivide(&mut self, node_idx: usize, start: usize, end: usize, depth: usize) {
        let (bmin, bmax, cmin, cmax) = self.bounds_range(start, end);
        self.nodes[node_idx].bmin = bmin;
        self.nodes[node_idx].bmax = bmax;

        let count = end - start;
        if count <= LEAF_SIZE || depth >= MAX_BVH_DEPTH {
            self.nodes[node_idx].first = start;
            self.nodes[node_idx].count = count;
            return;
        }

        let parent_area = aabb_surface_area(bmin, bmax).max(1e-18);
        let c_ext = cmax - cmin;

        let mut best_cost = count as f64;
        let mut best_split: Option<(usize, usize, f64, f64)> = None;

        for axis in 0..3 {
            let ext = axis_val(c_ext, axis);
            if ext <= 1e-12 {
                continue;
            }
            let cmin_a = axis_val(cmin, axis);
            let scale = SAH_BINS as f64 / ext;
            let mut bin_count = [0usize; SAH_BINS];
            let mut bin_min = [Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY); SAH_BINS];
            let mut bin_max =
                [Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY); SAH_BINS];

            for t in &self.tris[start..end] {
                let b = (((axis_val(t.centroid, axis) - cmin_a) * scale) as usize)
                    .min(SAH_BINS - 1);
                bin_count[b] += 1;
                bin_min[b] = bin_min[b].min(t.bmin);
                bin_max[b] = bin_max[b].max(t.bmax);
            }

            let mut left_area = [0.0f64; SAH_BINS - 1];
            let mut left_cnt = [0usize; SAH_BINS - 1];
            let mut lmin = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
            let mut lmax = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
            let mut lacc = 0usize;
            for i in 0..(SAH_BINS - 1) {
                lacc += bin_count[i];
                lmin = lmin.min(bin_min[i]);
                lmax = lmax.max(bin_max[i]);
                left_cnt[i] = lacc;
                left_area[i] = if lacc > 0 { aabb_surface_area(lmin, lmax) } else { 0.0 };
            }

            let mut rmin = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
            let mut rmax = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
            let mut racc = 0usize;
            for i in (0..(SAH_BINS - 1)).rev() {
                let bi = i + 1;
                racc += bin_count[bi];
                rmin = rmin.min(bin_min[bi]);
                rmax = rmax.max(bin_max[bi]);
                if left_cnt[i] == 0 || racc == 0 {
                    continue;
                }
                let right_area = aabb_surface_area(rmin, rmax);
                let cost = TRAVERSAL_COST
                    + (left_cnt[i] as f64 * left_area[i] + racc as f64 * right_area) / parent_area;
                if cost < best_cost {
                    best_cost = cost;
                    best_split = Some((axis, bi, cmin_a, scale));
                }
            }
        }

        let mid = if let Some((axis, split_bin, cmin_a, scale)) = best_split {
            let mut i = start;
            let mut j = end;
            while i < j {
                let b = (((axis_val(self.tris[i].centroid, axis) - cmin_a) * scale) as usize)
                    .min(SAH_BINS - 1);
                if b < split_bin {
                    i += 1;
                } else {
                    j -= 1;
                    self.tris.swap(i, j);
                }
            }
            if i == start || i == end {
                let half = count / 2;
                self.tris[start..end].select_nth_unstable_by(half, |a, b| {
                    axis_val(a.centroid, axis)
                        .total_cmp(&axis_val(b.centroid, axis))
                        .then_with(|| a.face.cmp(&b.face))
                        .then_with(|| a.tri.cmp(&b.tri))
                });
                start + half
            } else {
                i
            }
        } else {
            // Median fallback along longest centroid axis
            let axis = if c_ext.x >= c_ext.y && c_ext.x >= c_ext.z {
                0
            } else if c_ext.y >= c_ext.z {
                1
            } else {
                2
            };
            let half = count / 2;
            self.tris[start..end].select_nth_unstable_by(half, |a, b| {
                axis_val(a.centroid, axis)
                    .total_cmp(&axis_val(b.centroid, axis))
                    .then_with(|| a.face.cmp(&b.face))
                    .then_with(|| a.tri.cmp(&b.tri))
            });
            start + half
        };

        let left_idx = self.nodes.len();
        self.nodes.push(BvhNode {
            bmin: Vec3::ZERO,
            bmax: Vec3::ZERO,
            first: 0,
            count: 0,
        });
        let right_idx = self.nodes.len();
        self.nodes.push(BvhNode {
            bmin: Vec3::ZERO,
            bmax: Vec3::ZERO,
            first: 0,
            count: 0,
        });
        self.nodes[node_idx].first = left_idx;
        self.nodes[node_idx].count = 0;

        self.subdivide(left_idx, start, mid, depth + 1);
        self.subdivide(right_idx, mid, end, depth + 1);
    }

    fn bounds_range(&self, start: usize, end: usize) -> (Vec3, Vec3, Vec3, Vec3) {
        let mut bmin = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut bmax = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        let mut cmin = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
        let mut cmax = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for t in &self.tris[start..end] {
            bmin = bmin.min(t.bmin);
            bmax = bmax.max(t.bmax);
            cmin = cmin.min(t.centroid);
            cmax = cmax.max(t.centroid);
        }
        (bmin, bmax, cmin, cmax)
    }

    #[inline]
    pub fn tri_count(&self) -> usize {
        self.tris.len()
    }

    #[inline]
    pub fn tris(&self) -> &[BvhTri] {
        &self.tris
    }

    /// Returns the triangle whose original pre-BVH index is `orig_tri`.
    #[inline]
    pub fn tri_by_id(&self, orig_tri: usize) -> Option<&BvhTri> {
        self.orig_to_bvh.get(orig_tri).and_then(|&bi| self.tris.get(bi))
    }

    pub fn bounds(&self) -> Aabb {
        if let Some(root) = self.nodes.first() {
            Aabb {
                min: root.bmin,
                max: root.bmax,
            }
        } else {
            Aabb::empty()
        }
    }

    /// Closest intersection along `ray = origin + t * dir` in `[t_min, t_max]`.
    pub fn intersect_closest(&self, origin: Vec3, dir: Vec3, t_min: f64, t_max: f64) -> Option<RayHit> {
        self.intersect_closest_filtered(origin, dir, t_min, t_max, |_| true)
    }

    /// Closest intersection passing `filter(&BvhTri)` (supports part/material/backface masks).
    pub fn intersect_closest_filtered<F>(
        &self,
        origin: Vec3,
        dir: Vec3,
        t_min: f64,
        t_max: f64,
        mut filter: F,
    ) -> Option<RayHit>
    where
        F: FnMut(&BvhTri) -> bool,
    {
        if self.nodes.is_empty() {
            return None;
        }
        let inv_dir = Vec3::new(safe_inv(dir.x), safe_inv(dir.y), safe_inv(dir.z));
        if slab_t(origin, dir, inv_dir, self.nodes[0].bmin, self.nodes[0].bmax, t_min, t_max)
            .is_none()
        {
            return None;
        }
        let mut stack = [0usize; 64];
        let mut sp = 1usize;

        let mut best_t = t_max;
        let mut best: Option<(usize, f64, f64)> = None;

        while sp > 0 {
            sp -= 1;
            let ni = stack[sp];
            let n = self.nodes[ni];
            if n.count > 0 {
                for ti in n.first..(n.first + n.count) {
                    let tr = &self.tris[ti];
                    if !filter(tr) {
                        continue;
                    }
                    if let Some((t, u, v)) =
                        ray_tri_mt(origin, dir, tr.verts[0], tr.verts[1], tr.verts[2], t_min, best_t)
                    {
                        best_t = t;
                        best = Some((ti, u, v));
                    }
                }
            } else {
                let l = n.first;
                let r = l + 1;
                let tl = slab_t(
                    origin,
                    dir,
                    inv_dir,
                    self.nodes[l].bmin,
                    self.nodes[l].bmax,
                    t_min,
                    best_t,
                );
                let tr = slab_t(
                    origin,
                    dir,
                    inv_dir,
                    self.nodes[r].bmin,
                    self.nodes[r].bmax,
                    t_min,
                    best_t,
                );
                match (tl, tr) {
                    (Some(dl), Some(dr)) => {
                        if dl < dr {
                            if sp < 64 {
                                stack[sp] = r;
                                sp += 1;
                            }
                            if sp < 64 {
                                stack[sp] = l;
                                sp += 1;
                            }
                        } else {
                            if sp < 64 {
                                stack[sp] = l;
                                sp += 1;
                            }
                            if sp < 64 {
                                stack[sp] = r;
                                sp += 1;
                            }
                        }
                    }
                    (Some(_), None) => {
                        if sp < 64 {
                            stack[sp] = l;
                            sp += 1;
                        }
                    }
                    (None, Some(_)) => {
                        if sp < 64 {
                            stack[sp] = r;
                            sp += 1;
                        }
                    }
                    (None, None) => {}
                }
            }
        }

        let (ti, u, v) = best?;
        let tr = &self.tris[ti];
        let w = (1.0 - u - v).clamp(0.0, 1.0);
        let sn = (tr.shading_normals[0] * w
            + tr.shading_normals[1] * u
            + tr.shading_normals[2] * v)
            .normalized();
        let sn = if sn.len_sq() > 1e-12 { sn } else { tr.geo_normal };
        Some(RayHit {
            t: best_t,
            tri: tr.tri,
            face: tr.face,
            mat_id: tr.mat_id,
            bary: [u, v],
            pos: origin + dir * best_t,
            shading_normal: sn,
            geo_normal: tr.geo_normal,
            front_face: dir.dot(tr.geo_normal) < 0.0,
        })
    }

    /// Returns `true` if any triangle intersects `origin + t * dir` within `[t_min, t_max]`.
    pub fn intersect_any(&self, origin: Vec3, dir: Vec3, t_min: f64, t_max: f64) -> bool {
        if self.nodes.is_empty() {
            return false;
        }
        let inv_dir = Vec3::new(safe_inv(dir.x), safe_inv(dir.y), safe_inv(dir.z));
        if slab_t(origin, dir, inv_dir, self.nodes[0].bmin, self.nodes[0].bmax, t_min, t_max)
            .is_none()
        {
            return false;
        }
        let mut stack = [0usize; 64];
        let mut sp = 1usize;

        while sp > 0 {
            sp -= 1;
            let ni = stack[sp];
            let n = self.nodes[ni];
            if n.count > 0 {
                for ti in n.first..(n.first + n.count) {
                    let tr = &self.tris[ti];
                    if ray_tri_mt(origin, dir, tr.verts[0], tr.verts[1], tr.verts[2], t_min, t_max)
                        .is_some()
                    {
                        return true;
                    }
                }
            } else {
                let l = n.first;
                let r = l + 1;
                if slab_t(origin, dir, inv_dir, self.nodes[l].bmin, self.nodes[l].bmax, t_min, t_max)
                    .is_some()
                    && sp < 64
                {
                    stack[sp] = l;
                    sp += 1;
                }
                if slab_t(origin, dir, inv_dir, self.nodes[r].bmin, self.nodes[r].bmax, t_min, t_max)
                    .is_some()
                    && sp < 64
                {
                    stack[sp] = r;
                    sp += 1;
                }
            }
        }
        false
    }

    /// Convenience alias for visibility / occlusion queries in `(1e-6, t_max]`.
    #[inline]
    pub fn intersect_occluded(&self, origin: Vec3, dir: Vec3, t_max: f64) -> bool {
        self.intersect_any(origin, dir, 1e-6, t_max)
    }

    /// Exact branch-and-bound nearest point on the mesh within `max_dist_sq`.
    pub fn nearest_point(&self, query: Vec3, max_dist_sq: f64) -> Option<ClosestPoint> {
        if self.nodes.is_empty()
            || point_aabb_dist_sq(query, self.nodes[0].bmin, self.nodes[0].bmax) > max_dist_sq
        {
            return None;
        }
        let mut best_d2 = max_dist_sq;
        let mut best: Option<(usize, f64, f64, Vec3)> = None;
        let mut stack = [0usize; 64];
        let mut sp = 1usize;

        while sp > 0 {
            sp -= 1;
            let ni = stack[sp];
            let n = self.nodes[ni];
            if n.count > 0 {
                for ti in n.first..(n.first + n.count) {
                    let tr = &self.tris[ti];
                    let (cp, u, v) =
                        closest_point_on_triangle(query, tr.verts[0], tr.verts[1], tr.verts[2]);
                    let d2 = (cp - query).len_sq();
                    if d2 < best_d2 {
                        best_d2 = d2;
                        best = Some((ti, u, v, cp));
                    }
                }
            } else {
                let l = n.first;
                let r = l + 1;
                let dl = point_aabb_dist_sq(query, self.nodes[l].bmin, self.nodes[l].bmax);
                let dr = point_aabb_dist_sq(query, self.nodes[r].bmin, self.nodes[r].bmax);
                if dl <= dr {
                    if dr <= best_d2 && sp < 64 {
                        stack[sp] = r;
                        sp += 1;
                    }
                    if dl <= best_d2 && sp < 64 {
                        stack[sp] = l;
                        sp += 1;
                    }
                } else {
                    if dl <= best_d2 && sp < 64 {
                        stack[sp] = l;
                        sp += 1;
                    }
                    if dr <= best_d2 && sp < 64 {
                        stack[sp] = r;
                        sp += 1;
                    }
                }
            }
        }

        let (ti, u, v, pos) = best?;
        let tr = &self.tris[ti];
        let w = (1.0 - u - v).clamp(0.0, 1.0);
        let sn = (tr.shading_normals[0] * w
            + tr.shading_normals[1] * u
            + tr.shading_normals[2] * v)
            .normalized();
        Some(ClosestPoint {
            dist_sq: best_d2,
            tri: tr.tri,
            face: tr.face,
            mat_id: tr.mat_id,
            bary: [u, v],
            pos,
            shading_normal: if sn.len_sq() > 1e-12 { sn } else { tr.geo_normal },
            geo_normal: tr.geo_normal,
        })
    }

    /// Collects original pre-BVH triangle indices whose bounds overlap `[box_min, box_max]`.
    pub fn query_aabb(&self, box_min: Vec3, box_max: Vec3) -> Vec<usize> {
        let mut out = Vec::new();
        if self.nodes.is_empty() {
            return out;
        }
        let mut stack = [0usize; 64];
        let mut sp = 1usize;

        while sp > 0 {
            sp -= 1;
            let ni = stack[sp];
            let n = self.nodes[ni];
            if n.bmax.x < box_min.x
                || n.bmin.x > box_max.x
                || n.bmax.y < box_min.y
                || n.bmin.y > box_max.y
                || n.bmax.z < box_min.z
                || n.bmin.z > box_max.z
            {
                continue;
            }
            if n.count > 0 {
                for ti in n.first..(n.first + n.count) {
                    let tr = &self.tris[ti];
                    if tr.bmax.x >= box_min.x
                        && tr.bmin.x <= box_max.x
                        && tr.bmax.y >= box_min.y
                        && tr.bmin.y <= box_max.y
                        && tr.bmax.z >= box_min.z
                        && tr.bmin.z <= box_max.z
                    {
                        out.push(tr.tri);
                    }
                }
            } else {
                if sp < 64 {
                    stack[sp] = n.first;
                    sp += 1;
                }
                if sp < 64 {
                    stack[sp] = n.first + 1;
                    sp += 1;
                }
            }
        }
        out
    }

    /// Collects internal `self.tris` indices whose bounds overlap `[box_min, box_max]` into `out` without allocating.
    pub fn query_aabb_into(&self, box_min: Vec3, box_max: Vec3, out: &mut Vec<usize>) {
        out.clear();
        if self.nodes.is_empty() {
            return;
        }
        let mut stack = [0usize; 64];
        let mut sp = 1usize;

        while sp > 0 {
            sp -= 1;
            let ni = stack[sp];
            let n = self.nodes[ni];
            if n.bmax.x < box_min.x
                || n.bmin.x > box_max.x
                || n.bmax.y < box_min.y
                || n.bmin.y > box_max.y
                || n.bmax.z < box_min.z
                || n.bmin.z > box_max.z
            {
                continue;
            }
            if n.count > 0 {
                for ti in n.first..(n.first + n.count) {
                    let tr = &self.tris[ti];
                    if tr.bmax.x >= box_min.x
                        && tr.bmin.x <= box_max.x
                        && tr.bmax.y >= box_min.y
                        && tr.bmin.y <= box_max.y
                        && tr.bmax.z >= box_min.z
                        && tr.bmin.z <= box_max.z
                    {
                        out.push(ti);
                    }
                }
            } else {
                if sp < 64 {
                    stack[sp] = n.first;
                    sp += 1;
                }
                if sp < 64 {
                    stack[sp] = n.first + 1;
                    sp += 1;
                }
            }
        }
    }

    /// Returns `true` immediately if `query` lies within `<= max_dist_sq` squared distance of any triangle.
    pub fn point_within_dist_sq(&self, query: Vec3, max_dist_sq: f64) -> bool {
        if self.nodes.is_empty()
            || point_aabb_dist_sq(query, self.nodes[0].bmin, self.nodes[0].bmax) > max_dist_sq
        {
            return false;
        }
        let mut stack = [0usize; 64];
        let mut sp = 1usize;

        while sp > 0 {
            sp -= 1;
            let ni = stack[sp];
            let n = self.nodes[ni];
            if point_aabb_dist_sq(query, n.bmin, n.bmax) > max_dist_sq {
                continue;
            }
            if n.count > 0 {
                for ti in n.first..(n.first + n.count) {
                    let tr = &self.tris[ti];
                    if point_aabb_dist_sq(query, tr.bmin, tr.bmax) > max_dist_sq {
                        continue;
                    }
                    let (cp, _, _) =
                        closest_point_on_triangle(query, tr.verts[0], tr.verts[1], tr.verts[2]);
                    if (cp - query).len_sq() <= max_dist_sq {
                        return true;
                    }
                }
            } else {
                let l = n.first;
                let r = l + 1;
                let dl = point_aabb_dist_sq(query, self.nodes[l].bmin, self.nodes[l].bmax);
                let dr = point_aabb_dist_sq(query, self.nodes[r].bmin, self.nodes[r].bmax);
                if dl <= dr {
                    if dr <= max_dist_sq && sp < 64 {
                        stack[sp] = r;
                        sp += 1;
                    }
                    if dl <= max_dist_sq && sp < 64 {
                        stack[sp] = l;
                        sp += 1;
                    }
                } else {
                    if dl <= max_dist_sq && sp < 64 {
                        stack[sp] = l;
                        sp += 1;
                    }
                    if dr <= max_dist_sq && sp < 64 {
                        stack[sp] = r;
                        sp += 1;
                    }
                }
            }
        }
        false
    }

    /// Branch-and-bound traversal against query box `[q_min, q_max]`, pruning nodes whose lower-bound
    /// squared distance is `>= *best_d2`. Returns `true` immediately when `visit` signals exact contact.
    pub fn visit_closest_aabb<F>(
        &self,
        q_min: Vec3,
        q_max: Vec3,
        best_d2: &mut f64,
        mut visit: F,
    ) -> bool
    where
        F: FnMut(&BvhTri, &mut f64) -> bool,
    {
        if self.nodes.is_empty()
            || aabb_aabb_dist_sq(q_min, q_max, self.nodes[0].bmin, self.nodes[0].bmax) >= *best_d2
        {
            return false;
        }
        let mut stack = [(0usize, 0.0f64); 64];
        let mut sp = 1usize;

        while sp > 0 {
            sp -= 1;
            let (ni, lb) = stack[sp];
            if lb >= *best_d2 {
                continue;
            }
            let n = self.nodes[ni];
            if n.count > 0 {
                for ti in n.first..(n.first + n.count) {
                    let tr = &self.tris[ti];
                    if aabb_aabb_dist_sq(q_min, q_max, tr.bmin, tr.bmax) >= *best_d2 {
                        continue;
                    }
                    if visit(tr, best_d2) {
                        return true;
                    }
                }
            } else {
                let l = n.first;
                let r = l + 1;
                let dl = aabb_aabb_dist_sq(q_min, q_max, self.nodes[l].bmin, self.nodes[l].bmax);
                let dr = aabb_aabb_dist_sq(q_min, q_max, self.nodes[r].bmin, self.nodes[r].bmax);
                if dl <= dr {
                    if dr < *best_d2 && sp < 64 {
                        stack[sp] = (r, dr);
                        sp += 1;
                    }
                    if dl < *best_d2 && sp < 64 {
                        stack[sp] = (l, dl);
                        sp += 1;
                    }
                } else {
                    if dl < *best_d2 && sp < 64 {
                        stack[sp] = (l, dl);
                        sp += 1;
                    }
                    if dr < *best_d2 && sp < 64 {
                        stack[sp] = (r, dr);
                        sp += 1;
                    }
                }
            }
        }
        false
    }
}

#[inline]
fn aabb_aabb_dist_sq(a_min: Vec3, a_max: Vec3, b_min: Vec3, b_max: Vec3) -> f64 {
    let dx = (a_min.x - b_max.x).max(b_min.x - a_max.x).max(0.0);
    let dy = (a_min.y - b_max.y).max(b_min.y - a_max.y).max(0.0);
    let dz = (a_min.z - b_max.z).max(b_min.z - a_max.z).max(0.0);
    dx * dx + dy * dy + dz * dz
}
