//! High-to-low surface transfer, fitted cage reach, and hemisphere occlusion/bent-normal/thickness queries (`enhanced::transfer`).
//!
//! Portions adapted from TextureCraft `crates/bake/src/{cage/fitted_cage.rs, tracing/hemisphere.rs, map/transfer.rs}`
//! (Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors, MIT OR Apache-2.0)
//! ported onto `forma_core::enhanced::bvh::MeshBvh` (`f64`, pure CPU, deterministic, WASM-safe).

use crate::enhanced::bvh::MeshBvh;
use crate::enhanced::uv_gbuffer::{NO_TRI, SurfacePoint};
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use std::collections::{BTreeMap, VecDeque};
use std::f64::consts::TAU;

/// Result of projecting a low-poly surface point onto a high-poly [`PolyMesh`].
#[derive(Debug, Clone, Copy)]
pub struct TransferHit {
    pub surface: SurfacePoint,
    pub t: f64,
    pub ray_length: f64,
    pub signed_height: f64,
}

/// Output of a cosine-weighted hemisphere visibility pass.
#[derive(Debug, Clone, Copy)]
pub struct HemisphereSampleResult {
    pub ao: f32,
    pub bent_normal: Vec3,
}

/// Deterministic 64-bit mixing hash (SplitMix64) used for Cranley-Patterson hemisphere rotation.
#[inline]
pub fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

#[inline]
fn to_u64_seed(v: u64) -> f64 {
    ((v >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
}

#[inline]
fn orthonormal_basis(n: Vec3) -> (Vec3, Vec3) {
    let up = if n.z.abs() < 0.999 { Vec3::Z } else { Vec3::X };
    let t = up.cross(n).normalized();
    let b = n.cross(t).normalized();
    (t, b)
}

/// Computes welded area-weighted vertex normals for `mesh`.
fn welded_vertex_normals(mesh: &PolyMesh) -> Vec<Vec3> {
    let nv = mesh.verts.len();
    let mut raw = vec![Vec3::ZERO; nv];
    for fi in 0..mesh.faces.len() {
        for [ia, ib, ic] in mesh.triangulate_face(fi) {
            if ia >= nv || ib >= nv || ic >= nv {
                continue;
            }
            let c = (mesh.verts[ib] - mesh.verts[ia]).cross(mesh.verts[ic] - mesh.verts[ia]);
            raw[ia] += c;
            raw[ib] += c;
            raw[ic] += c;
        }
    }
    let bb = mesh.aabb();
    let diag = if bb.is_valid() {
        (bb.max - bb.min).len().max(1e-6)
    } else {
        1.0
    };
    let inv_tol = 1.0 / (diag * 1e-6);
    let mut groups: BTreeMap<(i64, i64, i64), Vec3> = BTreeMap::new();
    for (i, &p) in mesh.verts.iter().enumerate() {
        let key = (
            (p.x * inv_tol).round() as i64,
            (p.y * inv_tol).round() as i64,
            (p.z * inv_tol).round() as i64,
        );
        let acc = groups.entry(key).or_insert(Vec3::ZERO);
        *acc += raw[i];
    }
    mesh.verts
        .iter()
        .map(|&p| {
            let key = (
                (p.x * inv_tol).round() as i64,
                (p.y * inv_tol).round() as i64,
                (p.z * inv_tol).round() as i64,
            );
            let n = groups.get(&key).copied().unwrap_or(Vec3::Z);
            if n.len_sq() > 1e-18 {
                n.normalized()
            } else {
                Vec3::Z
            }
        })
        .collect()
}

/// Computes automatic per-vertex cage reach (`Vec<f64>` aligned with `low.verts`)
/// by fitting bi-directionally against `high`/`high_bvh` and BFS-propagating to uncovered neighbors.
pub fn cage_reach(low: &PolyMesh, high: &PolyMesh, high_bvh: &MeshBvh) -> Vec<f64> {
    let nv = low.verts.len();
    if nv == 0 || high_bvh.tri_count() == 0 {
        return vec![0.05; nv];
    }
    let lbb = low.aabb();
    let diag = if lbb.is_valid() {
        (lbb.max - lbb.min).len().max(1e-6)
    } else {
        1.0
    };
    let normals = welded_vertex_normals(low);
    let max_probe = diag * 0.25;
    let min_reach = diag * 0.004;
    let mut reach = vec![0.0f64; nv];

    for i in 0..nv {
        let p = low.verts[i];
        let n = normals[i];
        let nearest = high_bvh
            .nearest_point(p, max_probe * max_probe)
            .map(|cp| cp.dist_sq.sqrt());
        let cap = nearest
            .map(|nd| (4.0 * nd + min_reach).min(max_probe))
            .unwrap_or(max_probe);
        let h_out = high_bvh.intersect_closest(p, n, 0.0, cap);
        let h_in = high_bvh.intersect_closest(p, -n, 0.0, cap);
        let mut d = match (h_out, h_in) {
            (Some(a), Some(b)) => a.t.min(b.t),
            (Some(a), None) => a.t,
            (None, Some(b)) => b.t,
            (None, None) => nearest.unwrap_or(0.0),
        };
        if let Some(nd) = nearest {
            if d == 0.0 {
                d = nd;
            }
        }
        if d > 0.0 {
            reach[i] = (d * 1.5 + min_reach).max(min_reach);
        }
    }

    // Project high-poly vertices back onto low vertices to catch outward high-poly peaks.
    let low_bvh = MeshBvh::build(low);
    for &hp in &high.verts {
        if let Some(cp) = low_bvh.nearest_point(hp, max_probe * max_probe) {
            let d = cp.dist_sq.sqrt();
            if d > 0.0 {
                if let Some(f) = low.faces.get(cp.face) {
                    let padded = (d * 1.5 + min_reach).max(min_reach);
                    for &vi in &f.verts {
                        if vi < nv && padded > reach[vi] {
                            reach[vi] = padded;
                        }
                    }
                }
            }
        }
    }

    // Spread reach across vertices with 0 probe hit via deterministic BFS.
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); nv];
    for f in &low.faces {
        let k = f.verts.len();
        for idx in 0..k {
            let a = f.verts[idx];
            let b = f.verts[(idx + 1) % k];
            if a < nv && b < nv && a != b {
                adj[a].push(b);
                adj[b].push(a);
            }
        }
    }
    let mut q = VecDeque::new();
    for (i, &r) in reach.iter().enumerate() {
        if r > 0.0 {
            q.push_back(i);
        }
    }
    while let Some(u) = q.pop_front() {
        let r = reach[u];
        for &v in &adj[u] {
            if reach[v] == 0.0 {
                reach[v] = r;
                q.push_back(v);
            }
        }
    }
    for r in &mut reach {
        if *r <= 0.0 {
            *r = diag * 0.02;
        }
    }
    reach
}

/// Finds the nearest surface point on `high`/`high_bvh` within `max_dist` metres of `point`.
pub fn nearest_surface(
    high: &PolyMesh,
    high_bvh: &MeshBvh,
    point: Vec3,
    max_dist: f64,
) -> Option<SurfacePoint> {
    let cp = high_bvh.nearest_point(point, max_dist * max_dist)?;
    let tri_ref = high_bvh.tri_by_id(cp.tri)?;
    let w = (1.0 - cp.bary[0] - cp.bary[1]).clamp(0.0, 1.0);
    let uv = [
        tri_ref.uvs[0][0] * (w as f32)
            + tri_ref.uvs[1][0] * (cp.bary[0] as f32)
            + tri_ref.uvs[2][0] * (cp.bary[1] as f32),
        tri_ref.uvs[0][1] * (w as f32)
            + tri_ref.uvs[1][1] * (cp.bary[0] as f32)
            + tri_ref.uvs[2][1] * (cp.bary[1] as f32),
    ];
    let _ = high;
    Some(SurfacePoint {
        pos: cp.pos,
        geo_normal: cp.geo_normal,
        shading_normal: cp.shading_normal,
        tangent: [1.0, 0.0, 0.0, 1.0],
        uv,
        tri: cp.tri,
        face: cp.face,
        mat_id: cp.mat_id,
    })
}

/// Transfers high-poly geometry onto a low-poly texel sample by casting a ray inward from
/// `low_pt.pos + low_pt.shading_normal * max_frontal` over `ray_length = max_frontal + max_rear`.
pub fn transfer_surface(
    high: &PolyMesh,
    high_bvh: &MeshBvh,
    low_pt: &SurfacePoint,
    max_frontal: f64,
    max_rear: f64,
) -> Option<TransferHit> {
    let front = max_frontal.max(1e-5);
    let rear = max_rear.max(1e-5);
    let ray_length = front + rear;
    let n = low_pt.shading_normal.normalized();
    let origin = low_pt.pos + n * front;
    let dir = -n;

    let hit = high_bvh.intersect_closest_filtered(origin, dir, 0.0, ray_length, |tr| {
        dir.dot(tr.geo_normal) < 0.0
    })?;
    let tri_ref = high_bvh.tri_by_id(hit.tri)?;
    let w = (1.0 - hit.bary[0] - hit.bary[1]).clamp(0.0, 1.0);
    let uv = [
        tri_ref.uvs[0][0] * (w as f32)
            + tri_ref.uvs[1][0] * (hit.bary[0] as f32)
            + tri_ref.uvs[2][0] * (hit.bary[1] as f32),
        tri_ref.uvs[0][1] * (w as f32)
            + tri_ref.uvs[1][1] * (hit.bary[0] as f32)
            + tri_ref.uvs[2][1] * (hit.bary[1] as f32),
    ];
    let _ = (high, NO_TRI);
    Some(TransferHit {
        surface: SurfacePoint {
            pos: hit.pos,
            geo_normal: hit.geo_normal,
            shading_normal: hit.shading_normal,
            tangent: low_pt.tangent,
            uv,
            tri: hit.tri,
            face: hit.face,
            mat_id: hit.mat_id,
        },
        t: hit.t,
        ray_length,
        signed_height: front - hit.t,
    })
}

/// Cosine-weighted Hammersley hemisphere occlusion + bent-normal accumulation (single ray pass).
pub fn hemisphere_occlusion_and_bent_normal(
    bvh: &MeshBvh,
    origin: Vec3,
    normal: Vec3,
    geo_normal: Vec3,
    rays: u32,
    d_max: f64,
    seed: u64,
) -> HemisphereSampleResult {
    let n = normal.normalized();
    let gn_raw = geo_normal.normalized();
    let gn = if gn_raw.dot(n) < 0.0 { -gn_raw } else { gn_raw };
    let count = rays.max(4);
    let d_max = d_max.max(1e-6);
    let eps = (d_max * 1e-4).clamp(1e-6, 1e-3);
    let start = origin + gn * eps;
    let (tx, bx) = orthonormal_basis(n);

    let r0 = to_u64_seed(splitmix64(seed));
    let r1 = to_u64_seed(splitmix64(seed.wrapping_add(0x9e37_79b9_7f4a_7c15)));

    let mut occ_sum = 0.0f64;
    let mut accepted = 0u32;
    let mut bent = Vec3::ZERO;

    for i in 0..count {
        let u = ((i as f64 + 0.5) / count as f64 + r0).fract();
        let v = ((i.reverse_bits() as f64) / ((u32::MAX as f64) + 1.0) + r1).fract();
        let cos_theta = (1.0 - v).max(0.0).sqrt();
        let sin_theta = v.sqrt();
        let phi = u * TAU;
        let dir = (tx * (sin_theta * phi.cos()) + bx * (sin_theta * phi.sin()) + n * cos_theta)
            .normalized();
        if dir.dot(gn) <= 1e-4 {
            continue;
        }
        accepted += 1;
        let occ = match bvh.intersect_closest(start, dir, 1e-9, d_max) {
            Some(h) => {
                let f = (h.t / d_max).clamp(0.0, 1.0);
                // Smooth Hermite distance attenuation (`1 - 3f^2 + 2f^3`)
                1.0 - f * f * (3.0 - 2.0 * f)
            }
            None => 0.0,
        };
        occ_sum += occ;
        bent += dir * (1.0 - occ);
    }

    let ao = if accepted > 0 {
        (1.0 - occ_sum / accepted as f64).clamp(0.0, 1.0) as f32
    } else {
        1.0
    };
    let bent_normal = if bent.len_sq() > 1e-12 {
        bent.normalized()
    } else {
        n
    };
    HemisphereSampleResult { ao, bent_normal }
}

/// Estimates local object thickness `[0.0, 1.0]` normalized against `d_max` by casting rays
/// over the inward hemisphere (`-normal`).
pub fn thickness_at(
    bvh: &MeshBvh,
    origin: Vec3,
    normal: Vec3,
    geo_normal: Vec3,
    rays: u32,
    d_max: f64,
    seed: u64,
) -> f32 {
    let n = -normal.normalized();
    let gn_raw = -geo_normal.normalized();
    let gn = if gn_raw.dot(n) < 0.0 { -gn_raw } else { gn_raw };
    let count = rays.max(4);
    let d_max = d_max.max(1e-6);
    let eps = (d_max * 1e-4).clamp(1e-6, 1e-3);
    let start = origin + gn * eps;
    let (tx, bx) = orthonormal_basis(n);

    let r0 = to_u64_seed(splitmix64(seed ^ 0xa5a5_5a5a_f0f0_0f0f));
    let r1 = to_u64_seed(splitmix64(seed.wrapping_add(0x517c_c1b7_2722_0a95)));

    let mut dist_sum = 0.0f64;
    let mut accepted = 0u32;

    for i in 0..count {
        let u = ((i as f64 + 0.5) / count as f64 + r0).fract();
        let v = ((i.reverse_bits() as f64) / ((u32::MAX as f64) + 1.0) + r1).fract();
        let cos_theta = (1.0 - v).max(0.0).sqrt();
        let sin_theta = v.sqrt();
        let phi = u * TAU;
        let dir = (tx * (sin_theta * phi.cos()) + bx * (sin_theta * phi.sin()) + n * cos_theta)
            .normalized();
        if dir.dot(gn) <= 1e-4 {
            continue;
        }
        accepted += 1;
        let dist = match bvh.intersect_closest(start, dir, 1e-9, d_max) {
            Some(h) => h.t.clamp(0.0, d_max),
            None => d_max,
        };
        dist_sum += dist;
    }

    if accepted > 0 {
        ((dist_sum / accepted as f64) / d_max).clamp(0.0, 1.0) as f32
    } else {
        1.0
    }
}
