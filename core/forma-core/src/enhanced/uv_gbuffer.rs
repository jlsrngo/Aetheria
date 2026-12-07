//! UV-space G-buffer, canonical per-corner tangent basis, UV seam extraction, and island partitioning (`enhanced::uv_gbuffer`).
//!
//! Portions adapted from TextureCraft `crates/geom/src/{gbuffer.rs, uv_seam.rs, triangle_partition.rs}`
//! (Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors, MIT OR Apache-2.0)
//! ported onto `forma_core::mesh::PolyMesh`. Pure CPU, deterministic, WASM-safe.

use crate::math::Vec3;
use crate::mesh::{Material, PolyMesh};
use std::collections::BTreeMap;

/// Sentinel value stored in [`UvGBuffer::tri`] for uncovered texels.
pub const NO_TRI: u32 = u32::MAX;

/// Interpolated surface geometry at one covered texel center in UV space.
#[derive(Debug, Clone, Copy)]
pub struct SurfacePoint {
    pub pos: Vec3,
    pub geo_normal: Vec3,
    pub shading_normal: Vec3,
    pub tangent: [f64; 4],
    pub uv: [f32; 2],
    pub tri: usize,
    pub face: usize,
    pub mat_id: u16,
}

/// Pair of 3D-welded triangle edges split across a UV seam.
#[derive(Debug, Clone, Copy)]
pub struct UvSeamEdge {
    pub a_tri: usize,
    pub b_tri: usize,
    pub a_uv: [[f32; 2]; 2],
    pub b_uv: [[f32; 2]; 2],
    /// Third (interior) vertex UV of triangle `a_tri` opposite the seam edge.
    pub interior_a: [f32; 2],
    /// Third (interior) vertex UV of triangle `b_tri` opposite the seam edge.
    pub interior_b: [f32; 2],
}

/// Connected UV island assignment per triangulated triangle.
#[derive(Debug, Clone, Default)]
pub struct UvIslandPartition {
    pub tri_island: Vec<u32>,
    pub island_count: u32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct UvTriRef {
    pub face: usize,
    pub corners: [usize; 3],
}

/// Dense per-texel UV-space G-buffer mapping texel index → triangle + barycentric `(b1, b2)`.
#[derive(Debug, Clone)]
pub struct UvGBuffer {
    pub width: u32,
    pub height: u32,
    pub tri: Vec<u32>,
    pub bary: Vec<[f32; 2]>,
    pub covered: Vec<bool>,
    pub overlaps: u32,
    tri_refs: Vec<UvTriRef>,
}

#[inline]
fn quant_uv(uv: [f32; 2]) -> (i32, i32) {
    (
        (uv[0] * 10_000.0).round() as i32,
        (uv[1] * 10_000.0).round() as i32,
    )
}

#[inline]
fn quant_pos(p: Vec3, inv_tol: f64) -> (i64, i64, i64) {
    (
        (p.x * inv_tol).round() as i64,
        (p.y * inv_tol).round() as i64,
        (p.z * inv_tol).round() as i64,
    )
}

/// Computes canonical seam-safe per-face-corner tangents (`[tx, ty, tz, handedness_w]`, OpenGL/glTF handedness)
/// aligned with `mesh.faces[fi].verts[ci]`.
pub fn compute_corner_tangents(mesh: &PolyMesh) -> Result<Vec<Vec<[f32; 4]>>, String> {
    for (fi, f) in mesh.faces.iter().enumerate() {
        if f.uvs.len() != f.verts.len() || f.uvs.is_empty() {
            return Err(format!(
                "[PERIKSA] compute_corner_tangents: face {fi} lacks complete UVs ({} != {})",
                f.uvs.len(),
                f.verts.len()
            ));
        }
    }

    let corner_normals = mesh.compute_corner_normals();
    let nv = mesh.verts.len();
    let mut accum_t: BTreeMap<(usize, (i32, i32)), [f64; 3]> = BTreeMap::new();
    let mut accum_b: BTreeMap<(usize, (i32, i32)), [f64; 3]> = BTreeMap::new();

    for (fi, f) in mesh.faces.iter().enumerate() {
        for [c0, c1, c2] in mesh.triangulate_face_corners(fi) {
            let vi = [f.verts[c0], f.verts[c1], f.verts[c2]];
            if vi[0] >= nv || vi[1] >= nv || vi[2] >= nv {
                continue;
            }
            let p0 = mesh.verts[vi[0]];
            let p1 = mesh.verts[vi[1]];
            let p2 = mesh.verts[vi[2]];
            let u0 = f.uvs[c0];
            let u1 = f.uvs[c1];
            let u2 = f.uvs[c2];

            let e1 = p1 - p0;
            let e2 = p2 - p0;
            let du1 = (u1[0] - u0[0]) as f64;
            let dv1 = (u1[1] - u0[1]) as f64;
            let du2 = (u2[0] - u0[0]) as f64;
            let dv2 = (u2[1] - u0[1]) as f64;
            let det = du1 * dv2 - du2 * dv1;
            if det.abs() < 1e-12 {
                continue;
            }
            let r = 1.0 / det;
            let t = [
                (e1.x * dv2 - e2.x * dv1) * r,
                (e1.y * dv2 - e2.y * dv1) * r,
                (e1.z * dv2 - e2.z * dv1) * r,
            ];
            let b = [
                (e2.x * du1 - e1.x * du2) * r,
                (e2.y * du1 - e1.y * du2) * r,
                (e2.z * du1 - e1.z * du2) * r,
            ];
            let area = e1.cross(e2).len().max(1e-8);
            for (slot, uv) in [(vi[0], u0), (vi[1], u1), (vi[2], u2)] {
                let key = (slot, quant_uv(uv));
                let et = accum_t.entry(key).or_insert([0.0; 3]);
                et[0] += t[0] * area;
                et[1] += t[1] * area;
                et[2] += t[2] * area;
                let eb = accum_b.entry(key).or_insert([0.0; 3]);
                eb[0] += b[0] * area;
                eb[1] += b[1] * area;
                eb[2] += b[2] * area;
            }
        }
    }

    let mut out = Vec::with_capacity(mesh.faces.len());
    for (fi, f) in mesh.faces.iter().enumerate() {
        let mut f_tans = Vec::with_capacity(f.verts.len());
        let fnorm = mesh.face_normal(fi);
        for ci in 0..f.verts.len() {
            let vi = f.verts[ci];
            let key = (vi, quant_uv(f.uvs[ci]));
            let n_v = corner_normals
                .get(fi)
                .and_then(|c| c.get(ci))
                .copied()
                .unwrap_or(fnorm)
                .normalized();
            let t_raw = accum_t.get(&key).copied().unwrap_or([1.0, 0.0, 0.0]);
            let b_raw = accum_b.get(&key).copied().unwrap_or([0.0, 1.0, 0.0]);
            let t_v = Vec3::new(t_raw[0], t_raw[1], t_raw[2]);
            let mut t_ortho = t_v - n_v * n_v.dot(t_v);
            if t_ortho.len_sq() < 1e-12 {
                let fallback = if n_v.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
                t_ortho = fallback.cross(n_v);
            }
            t_ortho = t_ortho.normalized();
            let b_v = Vec3::new(b_raw[0], b_raw[1], b_raw[2]);
            let w = if n_v.cross(t_ortho).dot(b_v) < 0.0 {
                -1.0f32
            } else {
                1.0f32
            };
            f_tans.push([
                t_ortho.x as f32,
                t_ortho.y as f32,
                t_ortho.z as f32,
                w,
            ]);
        }
        out.push(f_tans);
    }
    Ok(out)
}

impl UvGBuffer {
    /// Rasterizes `mesh` UVs (`width x height`), optionally filtering to faces with `mat_id == Some(id)`.
    /// Uses a conservative `-1e-4` inside check plus `0.5` best-barycentric edge snap so UV island borders stay watertight.
    pub fn build(
        mesh: &PolyMesh,
        mat_filter: Option<u16>,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        let w = width.max(1);
        let h = height.max(1);
        for (fi, f) in mesh.faces.iter().enumerate() {
            if mat_filter.is_some() && Some(f.mat_id) != mat_filter {
                continue;
            }
            if f.uvs.len() != f.verts.len() || f.uvs.is_empty() {
                return Err(format!(
                    "[PERIKSA] UvGBuffer::build: face {fi} has incomplete UVs"
                ));
            }
        }

        let total = (w as usize) * (h as usize);
        let mut tri = vec![NO_TRI; total];
        let mut bary = vec![[0.0f32; 2]; total];
        let mut covered = vec![false; total];
        let mut best_err = vec![f32::INFINITY; total];
        let mut overlaps = 0u32;
        let mut tri_refs = Vec::with_capacity(mesh.faces.len() * 2);

        let wf = w as f32;
        let hf = h as f32;

        for (fi, f) in mesh.faces.iter().enumerate() {
            if let Some(mf) = mat_filter {
                if f.mat_id != mf {
                    continue;
                }
            }
            for [c0, c1, c2] in mesh.triangulate_face_corners(fi) {
                let u0 = f.uvs[c0];
                let u1 = f.uvs[c1];
                let u2 = f.uvs[c2];
                if ![u0[0], u0[1], u1[0], u1[1], u2[0], u2[1]]
                    .iter()
                    .all(|x| x.is_finite())
                {
                    continue;
                }
                let raw_min_u = u0[0].min(u1[0]).min(u2[0]);
                let raw_max_u = u0[0].max(u1[0]).max(u2[0]);
                let raw_min_v = u0[1].min(u1[1]).min(u2[1]);
                let raw_max_v = u0[1].max(u1[1]).max(u2[1]);
                if raw_max_u < 0.0 || raw_min_u > 1.0 || raw_max_v < 0.0 || raw_min_v > 1.0 {
                    continue;
                }
                let den = (u1[1] - u2[1]) * (u0[0] - u2[0]) + (u2[0] - u1[0]) * (u0[1] - u2[1]);
                if den.abs() < 1e-12 {
                    continue;
                }
                let tri_idx = tri_refs.len() as u32;
                tri_refs.push(UvTriRef {
                    face: fi,
                    corners: [c0, c1, c2],
                });

                let min_u = raw_min_u.clamp(0.0, 1.0);
                let max_u = raw_max_u.clamp(0.0, 1.0);
                let min_v = raw_min_v.clamp(0.0, 1.0);
                let max_v = raw_max_v.clamp(0.0, 1.0);

                let px0 = ((min_u * wf).floor() as i32 - 1).max(0) as u32;
                let px1 = ((max_u * wf).ceil() as i32 + 1).min(w as i32 - 1).max(0) as u32;
                let py0 = ((min_v * hf).floor() as i32 - 1).max(0) as u32;
                let py1 = ((max_v * hf).ceil() as i32 + 1).min(h as i32 - 1).max(0) as u32;

                for py in py0..=py1 {
                    let v = (py as f32 + 0.5) / hf;
                    for px in px0..=px1 {
                        let u = (px as f32 + 0.5) / wf;
                        let b0 = ((u1[1] - u2[1]) * (u - u2[0]) + (u2[0] - u1[0]) * (v - u2[1]))
                            / den;
                        let b1 = ((u2[1] - u0[1]) * (u - u2[0]) + (u0[0] - u2[0]) * (v - u2[1]))
                            / den;
                        let b2 = 1.0 - b0 - b1;
                        let min_b = b0.min(b1).min(b2);
                        if min_b < -0.5 {
                            continue;
                        }
                        let err = if min_b >= -1e-4 { 0.0 } else { -min_b };
                        let idx = (py as usize) * (w as usize) + (px as usize);
                        if err == 0.0 && covered[idx] && best_err[idx] == 0.0 {
                            overlaps = overlaps.saturating_add(1);
                        }
                        if err <= best_err[idx] {
                            let cb0 = b0.clamp(0.0, 1.0);
                            let cb1 = b1.clamp(0.0, 1.0);
                            let cb2 = b2.clamp(0.0, 1.0);
                            let bsum = (cb0 + cb1 + cb2).max(1e-6);
                            let nb1 = cb1 / bsum;
                            let nb2 = cb2 / bsum;
                            best_err[idx] = err;
                            tri[idx] = tri_idx;
                            bary[idx] = [nb1, nb2];
                            covered[idx] = true;
                        }
                    }
                }
            }
        }

        Ok(Self {
            width: w,
            height: h,
            tri,
            bary,
            covered,
            overlaps,
            tri_refs,
        })
    }

    #[inline]
    pub fn tri_count(&self) -> usize {
        self.tri_refs.len()
    }

    /// Evaluates the interpolated 3D surface point at texel `index`.
    pub fn surface(
        &self,
        mesh: &PolyMesh,
        corner_normals: &[Vec<Vec3>],
        corner_tangents: &[Vec<[f32; 4]>],
        index: usize,
    ) -> Option<SurfacePoint> {
        let tid = *self.tri.get(index)?;
        if tid == NO_TRI {
            return None;
        }
        let tref = self.tri_refs.get(tid as usize)?;
        let f = mesh.faces.get(tref.face)?;
        let [c0, c1, c2] = tref.corners;
        let [b1, b2] = self.bary[index];
        let b0 = (1.0 - b1 - b2).clamp(0.0, 1.0) as f64;
        let b1d = b1 as f64;
        let b2d = b2 as f64;

        let p0 = *mesh.verts.get(*f.verts.get(c0)?)?;
        let p1 = *mesh.verts.get(*f.verts.get(c1)?)?;
        let p2 = *mesh.verts.get(*f.verts.get(c2)?)?;
        let pos = p0 * b0 + p1 * b1d + p2 * b2d;

        let cross = (p1 - p0).cross(p2 - p0);
        let fnorm = mesh.face_normal(tref.face);
        let geo_normal = if cross.len_sq() > 1e-24 {
            cross.normalized()
        } else {
            fnorm
        };

        let n0 = corner_normals
            .get(tref.face)
            .and_then(|c| c.get(c0))
            .copied()
            .unwrap_or(geo_normal);
        let n1 = corner_normals
            .get(tref.face)
            .and_then(|c| c.get(c1))
            .copied()
            .unwrap_or(geo_normal);
        let n2 = corner_normals
            .get(tref.face)
            .and_then(|c| c.get(c2))
            .copied()
            .unwrap_or(geo_normal);
        let sn = (n0 * b0 + n1 * b1d + n2 * b2d).normalized();
        let shading_normal = if sn.len_sq() > 1e-12 { sn } else { geo_normal };

        let fallback_tan = [1.0f32, 0.0, 0.0, 1.0];
        let t0 = corner_tangents
            .get(tref.face)
            .and_then(|c| c.get(c0))
            .copied()
            .unwrap_or(fallback_tan);
        let t1 = corner_tangents
            .get(tref.face)
            .and_then(|c| c.get(c1))
            .copied()
            .unwrap_or(fallback_tan);
        let t2 = corner_tangents
            .get(tref.face)
            .and_then(|c| c.get(c2))
            .copied()
            .unwrap_or(fallback_tan);
        let t_blend = Vec3::new(
            t0[0] as f64 * b0 + t1[0] as f64 * b1d + t2[0] as f64 * b2d,
            t0[1] as f64 * b0 + t1[1] as f64 * b1d + t2[1] as f64 * b2d,
            t0[2] as f64 * b0 + t1[2] as f64 * b1d + t2[2] as f64 * b2d,
        );
        let mut t_ortho = t_blend - shading_normal * shading_normal.dot(t_blend);
        if t_ortho.len_sq() < 1e-12 {
            let ax = if shading_normal.z.abs() < 0.9 {
                Vec3::Z
            } else {
                Vec3::X
            };
            t_ortho = ax.cross(shading_normal);
        }
        t_ortho = t_ortho.normalized();
        let w_sign = if t0[3] < 0.0 { -1.0 } else { 1.0 };

        let u0 = f.uvs.get(c0).copied().unwrap_or([0.0, 0.0]);
        let u1 = f.uvs.get(c1).copied().unwrap_or([0.0, 0.0]);
        let u2 = f.uvs.get(c2).copied().unwrap_or([0.0, 0.0]);
        let uv = [
            u0[0] * (b0 as f32) + u1[0] * b1 + u2[0] * b2,
            u0[1] * (b0 as f32) + u1[1] * b1 + u2[1] * b2,
        ];

        Some(SurfacePoint {
            pos,
            geo_normal,
            shading_normal,
            tangent: [t_ortho.x, t_ortho.y, t_ortho.z, w_sign],
            uv,
            tri: tid as usize,
            face: tref.face,
            mat_id: f.mat_id,
        })
    }

    /// Returns the face & corner UVs for a rasterized `tri_idx` (`0..self.tri_count()`).
    pub fn triangle_uvs(&self, mesh: &PolyMesh, tri_idx: usize) -> Option<([[f32; 2]; 3], [Vec3; 3])> {
        let tref = self.tri_refs.get(tri_idx)?;
        let f = mesh.faces.get(tref.face)?;
        let [c0, c1, c2] = tref.corners;
        let u0 = f.uvs.get(c0).copied().unwrap_or([0.0, 0.0]);
        let u1 = f.uvs.get(c1).copied().unwrap_or([0.0, 0.0]);
        let u2 = f.uvs.get(c2).copied().unwrap_or([0.0, 0.0]);
        let p0 = *mesh.verts.get(*f.verts.get(c0)?)?;
        let p1 = *mesh.verts.get(*f.verts.get(c1)?)?;
        let p2 = *mesh.verts.get(*f.verts.get(c2)?)?;
        Some(([u0, u1, u2], [p0, p1, p2]))
    }

    /// Returns the triangle corner vertex indices `[v0, v1, v2]` and clamped barycentric weights
    /// `[b0, b1, b2]` at covered texel `index`.
    pub fn texel_corners_and_bary(
        &self,
        mesh: &PolyMesh,
        index: usize,
    ) -> Option<([usize; 3], [f64; 3])> {
        let tid = *self.tri.get(index)?;
        if tid == NO_TRI {
            return None;
        }
        let tref = self.tri_refs.get(tid as usize)?;
        let f = mesh.faces.get(tref.face)?;
        let [c0, c1, c2] = tref.corners;
        let v0 = *f.verts.get(c0)?;
        let v1 = *f.verts.get(c1)?;
        let v2 = *f.verts.get(c2)?;
        let [b1, b2] = self.bary[index];
        let b0 = (1.0 - b1 - b2).clamp(0.0, 1.0) as f64;
        Some(([v0, v1, v2], [b0, b1 as f64, b2 as f64]))
    }
}

/// Extracts pairs of 3D-welded triangle edges whose UV coordinates diverge across a seam (`> 1e-5`).
pub fn extract_uv_seams(mesh: &PolyMesh) -> Vec<UvSeamEdge> {
    let bb = mesh.aabb();
    let diag = if bb.is_valid() {
        (bb.max - bb.min).len().max(1e-6)
    } else {
        1.0
    };
    let inv_tol = 1.0 / (diag * 1e-5);

    type EdgeKey = ((i64, i64, i64), (i64, i64, i64));
    struct HalfEdge {
        tri: usize,
        uvs: [[f32; 2]; 2],
        interior: [f32; 2],
    }

    let nv = mesh.verts.len();
    let mut edges: BTreeMap<EdgeKey, Vec<HalfEdge>> = BTreeMap::new();
    let mut tri_idx = 0usize;
    for (fi, f) in mesh.faces.iter().enumerate() {
        if f.uvs.len() != f.verts.len() {
            continue;
        }
        for [c0, c1, c2] in mesh.triangulate_face_corners(fi) {
            let cs = [c0, c1, c2];
            for e in 0..3 {
                let ca = cs[e];
                let cb = cs[(e + 1) % 3];
                let cc = cs[(e + 2) % 3];
                let va = f.verts[ca];
                let vb = f.verts[cb];
                if va >= nv || vb >= nv {
                    continue;
                }
                let ka = quant_pos(mesh.verts[va], inv_tol);
                let kb = quant_pos(mesh.verts[vb], inv_tol);
                if ka == kb {
                    continue;
                }
                let uva = f.uvs[ca];
                let uvb = f.uvs[cb];
                let interior = f.uvs[cc];
                let (key, uvs) = if ka <= kb {
                    ((ka, kb), [uva, uvb])
                } else {
                    ((kb, ka), [uvb, uva])
                };
                edges.entry(key).or_default().push(HalfEdge {
                    tri: tri_idx,
                    uvs,
                    interior,
                });
            }
            tri_idx += 1;
        }
    }

    let mut seams = Vec::new();
    for list in edges.values() {
        if list.len() != 2 {
            continue;
        }
        let a = &list[0];
        let b = &list[1];
        if a.tri == b.tri {
            continue;
        }
        let d0 = (a.uvs[0][0] - b.uvs[0][0]).hypot(a.uvs[0][1] - b.uvs[0][1]);
        let d1 = (a.uvs[1][0] - b.uvs[1][0]).hypot(a.uvs[1][1] - b.uvs[1][1]);
        if d0 > 1e-5 || d1 > 1e-5 {
            seams.push(UvSeamEdge {
                a_tri: a.tri,
                b_tri: b.tri,
                a_uv: a.uvs,
                b_uv: b.uvs,
                interior_a: a.interior,
                interior_b: b.interior,
            });
        }
    }
    seams
}

/// Groups triangulated triangles into connected UV islands based on shared `(welded_3d_pos, quantized_uv)` edges.
pub fn partition_uv_islands(mesh: &PolyMesh) -> UvIslandPartition {
    let bb = mesh.aabb();
    let diag = if bb.is_valid() {
        (bb.max - bb.min).len().max(1e-6)
    } else {
        1.0
    };
    let inv_tol = 1.0 / (diag * 1e-5);
    let nv = mesh.verts.len();

    type UvCorner = ((i64, i64, i64), (i32, i32));
    let mut adj_map: BTreeMap<(UvCorner, UvCorner), Vec<usize>> = BTreeMap::new();
    let mut n = 0usize;
    for (fi, f) in mesh.faces.iter().enumerate() {
        if f.uvs.len() != f.verts.len() {
            continue;
        }
        for [c0, c1, c2] in mesh.triangulate_face_corners(fi) {
            let cs = [c0, c1, c2];
            let ti = n;
            n += 1;
            for e in 0..3 {
                let ca = cs[e];
                let cb = cs[(e + 1) % 3];
                let va = f.verts[ca];
                let vb = f.verts[cb];
                if va >= nv || vb >= nv {
                    continue;
                }
                let k0: UvCorner = (quant_pos(mesh.verts[va], inv_tol), quant_uv(f.uvs[ca]));
                let k1: UvCorner = (quant_pos(mesh.verts[vb], inv_tol), quant_uv(f.uvs[cb]));
                if k0 == k1 {
                    continue;
                }
                let key = if k0 <= k1 { (k0, k1) } else { (k1, k0) };
                adj_map.entry(key).or_default().push(ti);
            }
        }
    }
    if n == 0 {
        return UvIslandPartition::default();
    }

    let mut parent: Vec<usize> = (0..n).collect();
    fn find_root(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    for group in adj_map.values() {
        if group.len() < 2 {
            continue;
        }
        let r0 = find_root(&mut parent, group[0]);
        for &b in &group[1..] {
            let rb = find_root(&mut parent, b);
            if r0 != rb {
                parent[rb] = r0;
            }
        }
    }

    let mut root_to_id: BTreeMap<usize, u32> = BTreeMap::new();
    let mut tri_island = vec![0u32; n];
    let mut island_id = 0u32;
    for i in 0..n {
        let r = find_root(&mut parent, i);
        let id = *root_to_id.entry(r).or_insert_with(|| {
            let cur = island_id;
            island_id += 1;
            cur
        });
        tri_island[i] = id;
    }

    UvIslandPartition {
        tri_island,
        island_count: island_id,
    }
}

/// Deterministic golden-ratio HSV color helper for `BakedMap::Id` maps (or material sRGB color when provided).
pub fn material_id_color(mat_id: u16, mat: Option<&Material>) -> [f32; 3] {
    if let Some(m) = mat {
        return [
            m.color[0].clamp(0.0, 1.0),
            m.color[1].clamp(0.0, 1.0),
            m.color[2].clamp(0.0, 1.0),
        ];
    }
    let h = ((mat_id as f32) * 0.618_033_988_75).fract();
    let s = 0.78f32;
    let v = 0.90f32;
    let h6 = h * 6.0;
    let sector = h6.floor() as i32;
    let f = h6 - sector as f32;
    let p = v * (1.0 - s);
    let q = v * (1.0 - s * f);
    let t = v * (1.0 - s * (1.0 - f));
    match sector.rem_euclid(6) {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}
