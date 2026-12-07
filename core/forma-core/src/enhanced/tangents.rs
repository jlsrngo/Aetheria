//! Quad-aware corner tangent basis and welded opposing-shell smooth normals (`enhanced::tangents`).
//!
//! Portions adapted from TextureCraft `crates/geom/src/mesh.rs` & `mesh/welded_normal.rs`
//! (Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors, MIT OR Apache-2.0),
//! ported to `f64` pure-CPU `PolyMesh` (Edition 2021, MSRV 1.82, WASM-safe).

use crate::math::Vec3;
use crate::mesh::PolyMesh;
use std::collections::BTreeMap;

#[inline]
fn quant_uv(uv: [f32; 2]) -> (i32, i32) {
    (
        (uv[0] * 100_000.0).round() as i32,
        (uv[1] * 100_000.0).round() as i32,
    )
}

#[inline]
fn quant_pos(p: Vec3) -> (i64, i64, i64) {
    let inv = 100_000.0;
    (
        (p.x * inv).round() as i64,
        (p.y * inv).round() as i64,
        (p.z * inv).round() as i64,
    )
}

#[inline]
fn any_orthonormal_vector(n: Vec3) -> Vec3 {
    let fallback = if n.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
    fallback.cross(n).normalized()
}

/// Computes welded smooth normals per `[face][corner]` while keeping opposing coplanar thin-shell
/// faces in separate normal buckets so two-sided shells do not cancel to zero.
pub fn compute_welded_smooth_normals(mesh: &PolyMesh) -> Vec<Vec<Vec3>> {
    struct Bucket {
        ref_n: [Vec3; 2],
        sums: [Vec3; 2],
        used: [bool; 2],
    }

    let mut buckets: BTreeMap<(i64, i64, i64), Bucket> = BTreeMap::new();
    let nv = mesh.verts.len();
    let mut face_normals = Vec::with_capacity(mesh.faces.len());
    let mut face_areas = Vec::with_capacity(mesh.faces.len());

    for (fi, f) in mesh.faces.iter().enumerate() {
        let n = mesh.face_normal(fi).normalized();
        let area = mesh.face_area(fi).max(1e-12);
        face_normals.push(n);
        face_areas.push(area);
        if n.len_sq() < 1e-12 {
            continue;
        }
        for &vi in &f.verts {
            if vi >= nv || !mesh.verts[vi].is_finite() {
                continue;
            }
            let key = quant_pos(mesh.verts[vi]);
            let entry = buckets.entry(key).or_insert(Bucket {
                ref_n: [n, Vec3::ZERO],
                sums: [Vec3::ZERO, Vec3::ZERO],
                used: [true, false],
            });
            let dot0 = entry.ref_n[0].dot(n);
            let slot = if dot0 >= -0.1 {
                0
            } else {
                if !entry.used[1] {
                    entry.ref_n[1] = n;
                    entry.used[1] = true;
                }
                1
            };
            entry.sums[slot] = entry.sums[slot] + n * area;
        }
    }

    let mut out = Vec::with_capacity(mesh.faces.len());
    for (fi, f) in mesh.faces.iter().enumerate() {
        let fn0 = face_normals[fi];
        let mut corners = Vec::with_capacity(f.verts.len());
        for &vi in &f.verts {
            if vi >= nv || !mesh.verts[vi].is_finite() {
                corners.push(fn0);
                continue;
            }
            let key = quant_pos(mesh.verts[vi]);
            if let Some(bucket) = buckets.get(&key) {
                let slot = if bucket.used[1] && bucket.ref_n[0].dot(fn0) < -0.1 {
                    1
                } else {
                    0
                };
                let s = bucket.sums[slot].normalized();
                corners.push(if s.len_sq() > 1e-12 { s } else { fn0 });
            } else {
                corners.push(fn0);
            }
        }
        out.push(corners);
    }
    out
}

#[inline]
fn tri_tangent_bitangent(
    p0: Vec3,
    p1: Vec3,
    p2: Vec3,
    u0: [f32; 2],
    u1: [f32; 2],
    u2: [f32; 2],
) -> Option<(Vec3, Vec3, f64)> {
    if !p0.is_finite()
        || !p1.is_finite()
        || !p2.is_finite()
        || ![u0[0], u0[1], u1[0], u1[1], u2[0], u2[1]]
            .iter()
            .all(|v| v.is_finite())
    {
        return None;
    }
    let e1 = p1 - p0;
    let e2 = p2 - p0;
    let area = e1.cross(e2).len();
    if area < 1e-16 {
        return None;
    }
    let du1 = (u1[0] - u0[0]) as f64;
    let dv1 = (u1[1] - u0[1]) as f64;
    let du2 = (u2[0] - u0[0]) as f64;
    let dv2 = (u2[1] - u0[1]) as f64;
    let det = du1 * dv2 - du2 * dv1;
    if det.abs() < 1e-12 {
        return None;
    }
    let r = 1.0 / det;
    let t = (e1 * dv2 - e2 * dv1) * r;
    let b = (e2 * du1 - e1 * du2) * r;
    Some((t, b, area.max(1e-8)))
}

#[inline]
fn quad_is_intact(mesh: &PolyMesh, verts: &[usize], uvs: &[[f32; 2]]) -> bool {
    if verts.len() != 4 || uvs.len() != 4 {
        return false;
    }
    let nv = mesh.verts.len();
    if verts.iter().any(|&v| v >= nv) {
        return false;
    }
    for i in 0..4 {
        if !uvs[i][0].is_finite() || !uvs[i][1].is_finite() || !mesh.verts[verts[i]].is_finite() {
            return false;
        }
        for j in (i + 1)..4 {
            if verts[i] == verts[j] || (mesh.verts[verts[i]] - mesh.verts[verts[j]]).len_sq() < 1e-18 {
                return false;
            }
        }
    }
    let p = [
        mesh.verts[verts[0]],
        mesh.verts[verts[1]],
        mesh.verts[verts[2]],
        mesh.verts[verts[3]],
    ];
    let a0 = (p[1] - p[0]).cross(p[2] - p[0]).len();
    let a1 = (p[2] - p[0]).cross(p[3] - p[0]).len();
    a0 > 1e-14 && a1 > 1e-14
}

/// Computes canonical seam-safe, quad-aware per-face-corner tangents (`[tx, ty, tz, handedness_w]`)
/// preserving the OpenGL/glTF handedness convention expected by `material-core` and `aetheria-render`.
pub fn compute_quad_aware_tangents(mesh: &PolyMesh) -> Result<Vec<Vec<[f32; 4]>>, String> {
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
    let smooth_normals = compute_welded_smooth_normals(mesh);
    let nv = mesh.verts.len();

    struct TangentBucket {
        ref_n: [Vec3; 2],
        t_sum: [Vec3; 2],
        b_sum: [Vec3; 2],
        used: [bool; 2],
    }

    let mut accum: BTreeMap<(usize, (i32, i32)), TangentBucket> = BTreeMap::new();
    let mut push_corner = |vi: usize, uv: [f32; 2], fn0: Vec3, t: Vec3, b: Vec3, w_area: f64| {
        let key = (vi, quant_uv(uv));
        let entry = accum.entry(key).or_insert(TangentBucket {
            ref_n: [fn0, Vec3::ZERO],
            t_sum: [Vec3::ZERO, Vec3::ZERO],
            b_sum: [Vec3::ZERO, Vec3::ZERO],
            used: [true, false],
        });
        let slot = if entry.ref_n[0].dot(fn0) >= -0.1 {
            0
        } else {
            if !entry.used[1] {
                entry.ref_n[1] = fn0;
                entry.used[1] = true;
            }
            1
        };
        entry.t_sum[slot] = entry.t_sum[slot] + t * w_area;
        entry.b_sum[slot] = entry.b_sum[slot] + b * w_area;
    };

    for (fi, f) in mesh.faces.iter().enumerate() {
        let fnorm = mesh.face_normal(fi).normalized();
        if quad_is_intact(mesh, &f.verts, &f.uvs) {
            let p = [
                mesh.verts[f.verts[0]],
                mesh.verts[f.verts[1]],
                mesh.verts[f.verts[2]],
                mesh.verts[f.verts[3]],
            ];
            let tb0 = tri_tangent_bitangent(p[0], p[1], p[2], f.uvs[0], f.uvs[1], f.uvs[2]);
            let tb1 = tri_tangent_bitangent(p[0], p[2], p[3], f.uvs[0], f.uvs[2], f.uvs[3]);
            match (tb0, tb1) {
                (Some((t0, b0, a0)), Some((t1, b1, a1))) => {
                    let w_tot = a0 + a1;
                    let t_quad = (t0 * a0 + t1 * a1) / w_tot;
                    let b_quad = (b0 * a0 + b1 * a1) / w_tot;
                    for ci in 0..4 {
                        let cn = smooth_normals
                            .get(fi)
                            .and_then(|c| c.get(ci))
                            .copied()
                            .unwrap_or(fnorm);
                        push_corner(f.verts[ci], f.uvs[ci], cn, t_quad, b_quad, w_tot);
                    }
                    continue;
                }
                _ => {}
            }
        }

        for [c0, c1, c2] in mesh.triangulate_face_corners(fi) {
            let vi = [f.verts[c0], f.verts[c1], f.verts[c2]];
            if vi[0] >= nv || vi[1] >= nv || vi[2] >= nv {
                continue;
            }
            if let Some((t, b, area)) = tri_tangent_bitangent(
                mesh.verts[vi[0]],
                mesh.verts[vi[1]],
                mesh.verts[vi[2]],
                f.uvs[c0],
                f.uvs[c1],
                f.uvs[c2],
            ) {
                for (ci, slot) in [(c0, vi[0]), (c1, vi[1]), (c2, vi[2])] {
                    let cn = smooth_normals
                        .get(fi)
                        .and_then(|c| c.get(ci))
                        .copied()
                        .unwrap_or(fnorm);
                    push_corner(slot, f.uvs[ci], cn, t, b, area);
                }
            }
        }
    }

    let mut out = Vec::with_capacity(mesh.faces.len());
    for (fi, f) in mesh.faces.iter().enumerate() {
        let mut f_tans = Vec::with_capacity(f.verts.len());
        let fnorm = mesh.face_normal(fi).normalized();
        for ci in 0..f.verts.len() {
            let vi = f.verts[ci];
            let key = (vi, quant_uv(f.uvs[ci]));
            let n_v = corner_normals
                .get(fi)
                .and_then(|c| c.get(ci))
                .copied()
                .unwrap_or(fnorm)
                .normalized();
            let s_v = smooth_normals
                .get(fi)
                .and_then(|c| c.get(ci))
                .copied()
                .unwrap_or(n_v);
            let (t_v, b_v) = if let Some(bucket) = accum.get(&key) {
                let slot = if bucket.used[1] && bucket.ref_n[0].dot(s_v) < -0.1 {
                    1
                } else {
                    0
                };
                (bucket.t_sum[slot], bucket.b_sum[slot])
            } else {
                (Vec3::X, Vec3::Y)
            };

            let mut t_ortho = t_v - n_v * n_v.dot(t_v);
            if t_ortho.len_sq() < 1e-12 {
                t_ortho = any_orthonormal_vector(n_v);
            } else {
                t_ortho = t_ortho.normalized();
            }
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
