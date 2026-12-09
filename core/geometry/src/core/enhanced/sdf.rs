//! Generic Analytic & Procedural SDF Field Extraction (`enhanced::sdf`).
//!
//! Pure-CPU, deterministic (`f64`), zero-`unsafe`, WASM-safe overlay for `core/forma-core`.
//! Generalized SDF combinator & field-extraction patterns adapted from `wrong-nebula/loverocks`
//! (`MIT`, commit `2b0d00c`), upgraded to `f64` precision and watertight topological cleanup
//! without hardcoded geological presets.

use crate::enhanced::repair::repair_topology_enhanced;
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::smallvec;

/// Polynomial smooth minimum (`k > 0`) for organic SDF union blending.
#[inline]
pub fn sdf_smin(a: f64, b: f64, k: f64) -> f64 {
    if k <= 1e-12 {
        return a.min(b);
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

/// Polynomial smooth maximum (`k > 0`) for organic SDF intersection & faceted convex hulls.
#[inline]
pub fn sdf_smax(a: f64, b: f64, k: f64) -> f64 {
    -sdf_smin(-a, -b, k)
}

/// Smooth SDF subtraction (`a \ b`).
#[inline]
pub fn sdf_smooth_subtract(a: f64, b: f64, k: f64) -> f64 {
    sdf_smax(a, -b, k)
}

/// Oriented half-space plane `{ p | dot(p, normal) - offset <= 0 }`.
#[derive(Debug, Clone, Copy)]
pub struct HalfSpacePlane {
    pub normal: Vec3,
    pub offset: f64,
}

impl HalfSpacePlane {
    pub fn new(normal: Vec3, offset: f64) -> Self {
        Self {
            normal: normal.normalized(),
            offset,
        }
    }
}

/// Generalized smooth convex half-space polyhedron SDF (`smax` over oriented planes).
/// Suitable for stylized crystals, armor plates, organic faceted shells, or architectural blocks.
pub fn smooth_halfspace_sdf(p: Vec3, planes: &[HalfSpacePlane], blend_k: f64) -> f64 {
    let mut d = f64::NEG_INFINITY;
    for pl in planes {
        let pd = p.dot(pl.normal) - pl.offset;
        d = if d.is_finite() {
            sdf_smax(d, pd, blend_k)
        } else {
            pd
        };
    }
    d
}

/// Extract a watertight `f64` `PolyMesh` from any analytic or procedural signed distance function
/// `sdf(p) <= 0` inside `[bmin, bmax]` using padded Surface Nets + topological verification.
pub fn extract_sdf_field<F>(
    bmin: Vec3,
    bmax: Vec3,
    voxel_size: f64,
    sdf: F,
    smooth_iters: usize,
    op_id: u32,
) -> Result<PolyMesh, String>
where
    F: Fn(Vec3) -> f64,
{
    if !voxel_size.is_finite() || voxel_size <= 1e-5 {
        return Err(format!("extract_sdf_field: invalid voxel_size={voxel_size}"));
    }
    let span = bmax - bmin;
    if span.x <= 0.0 || span.y <= 0.0 || span.z <= 0.0 {
        return Err("extract_sdf_field: bmax must be strictly greater than bmin".into());
    }

    let pad = 2.0 * voxel_size;
    let origin = bmin - Vec3::new(pad, pad, pad);
    let ext = span + Vec3::new(2.0 * pad, 2.0 * pad, 2.0 * pad);
    let nx = ((ext.x / voxel_size).ceil() as usize).clamp(4, 128);
    let ny = ((ext.y / voxel_size).ceil() as usize).clamp(4, 128);
    let nz = ((ext.z / voxel_size).ceil() as usize).clamp(4, 128);

    let gx = nx + 1;
    let gy = ny + 1;
    let gz = nz + 1;
    let total_nodes = gx * gy * gz;
    let mut field = vec![1.0f64; total_nodes];
    let nidx = |x: usize, y: usize, z: usize| -> usize { (z * gy + y) * gx + x };

    for z in 0..gz {
        let wz = origin.z + z as f64 * voxel_size;
        for y in 0..gy {
            let wy = origin.y + y as f64 * voxel_size;
            for x in 0..gx {
                let wx = origin.x + x as f64 * voxel_size;
                // Keep outer boundary strictly positive so extracted surface is always closed.
                let val = if x == 0 || y == 0 || z == 0 || x == nx || y == ny || z == nz {
                    sdf(Vec3::new(wx, wy, wz)).max(voxel_size * 0.25)
                } else {
                    sdf(Vec3::new(wx, wy, wz))
                };
                field[nidx(x, y, z)] = val;
            }
        }
    }

    const CORNERS: [(usize, usize, usize); 8] = [
        (0, 0, 0),
        (1, 0, 0),
        (1, 1, 0),
        (0, 1, 0),
        (0, 0, 1),
        (1, 0, 1),
        (1, 1, 1),
        (0, 1, 1),
    ];
    const EDGES: [(usize, usize); 12] = [
        (0, 1), (1, 2), (2, 3), (3, 0),
        (4, 5), (5, 6), (6, 7), (7, 4),
        (0, 4), (1, 5), (2, 6), (3, 7),
    ];

    let mut mesh = PolyMesh::new();
    let mut cell_vert = vec![usize::MAX; nx * ny * nz];
    let cidx = |x: usize, y: usize, z: usize| -> usize { (z * ny + y) * nx + x };

    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                let mut vals = [0.0f64; 8];
                let mut mask = 0u8;
                for (ci, &(dx, dy, dz)) in CORNERS.iter().enumerate() {
                    let v = field[nidx(x + dx, y + dy, z + dz)];
                    vals[ci] = v;
                    if v < 0.0 {
                        mask |= 1 << ci;
                    }
                }
                if mask == 0 || mask == 255 {
                    continue;
                }
                let mut sum = Vec3::ZERO;
                let mut cnt = 0usize;
                for &(a, b) in &EDGES {
                    let va = vals[a];
                    let vb = vals[b];
                    if (va < 0.0) != (vb < 0.0) {
                        let t = (va / (va - vb)).clamp(0.0, 1.0);
                        let ca = CORNERS[a];
                        let cb = CORNERS[b];
                        let px = origin.x + (x as f64 + ca.0 as f64 + (cb.0 as f64 - ca.0 as f64) * t) * voxel_size;
                        let py = origin.y + (y as f64 + ca.1 as f64 + (cb.1 as f64 - ca.1 as f64) * t) * voxel_size;
                        let pz = origin.z + (z as f64 + ca.2 as f64 + (cb.2 as f64 - ca.2 as f64) * t) * voxel_size;
                        sum += Vec3::new(px, py, pz);
                        cnt += 1;
                    }
                }
                if cnt > 0 {
                    cell_vert[cidx(x, y, z)] = mesh.add_vert(sum * (1.0 / cnt as f64));
                }
            }
        }
    }

    if mesh.verts.is_empty() {
        return Err("extract_sdf_field: SDF produced no zero-crossing inside bounds".into());
    }

    // Emit 1 quad (2 tris) for each interior grid edge with a sign change.
    for z in 1..nz {
        for y in 1..ny {
            for x in 1..nx {
                let v0 = field[nidx(x, y, z)];
                // +X edge
                if x + 1 < gx {
                    let v1 = field[nidx(x + 1, y, z)];
                    if (v0 < 0.0) != (v1 < 0.0) {
                        let q = [
                            cell_vert[cidx(x, y - 1, z - 1)],
                            cell_vert[cidx(x, y, z - 1)],
                            cell_vert[cidx(x, y, z)],
                            cell_vert[cidx(x, y - 1, z)],
                        ];
                        if q.iter().all(|&i| i != usize::MAX) {
                            if v0 < 0.0 {
                                mesh.add_face(smallvec![q[0], q[1], q[2]], op_id, Some("sdf"));
                                mesh.add_face(smallvec![q[0], q[2], q[3]], op_id, Some("sdf"));
                            } else {
                                mesh.add_face(smallvec![q[0], q[2], q[1]], op_id, Some("sdf"));
                                mesh.add_face(smallvec![q[0], q[3], q[2]], op_id, Some("sdf"));
                            }
                        }
                    }
                }
                // +Y edge
                if y + 1 < gy {
                    let v1 = field[nidx(x, y + 1, z)];
                    if (v0 < 0.0) != (v1 < 0.0) {
                        let q = [
                            cell_vert[cidx(x - 1, y, z - 1)],
                            cell_vert[cidx(x - 1, y, z)],
                            cell_vert[cidx(x, y, z)],
                            cell_vert[cidx(x, y, z - 1)],
                        ];
                        if q.iter().all(|&i| i != usize::MAX) {
                            if v0 < 0.0 {
                                mesh.add_face(smallvec![q[0], q[1], q[2]], op_id, Some("sdf"));
                                mesh.add_face(smallvec![q[0], q[2], q[3]], op_id, Some("sdf"));
                            } else {
                                mesh.add_face(smallvec![q[0], q[2], q[1]], op_id, Some("sdf"));
                                mesh.add_face(smallvec![q[0], q[3], q[2]], op_id, Some("sdf"));
                            }
                        }
                    }
                }
                // +Z edge
                if z + 1 < gz {
                    let v1 = field[nidx(x, y, z + 1)];
                    if (v0 < 0.0) != (v1 < 0.0) {
                        let q = [
                            cell_vert[cidx(x - 1, y - 1, z)],
                            cell_vert[cidx(x, y - 1, z)],
                            cell_vert[cidx(x, y, z)],
                            cell_vert[cidx(x - 1, y, z)],
                        ];
                        if q.iter().all(|&i| i != usize::MAX) {
                            if v0 < 0.0 {
                                mesh.add_face(smallvec![q[0], q[1], q[2]], op_id, Some("sdf"));
                                mesh.add_face(smallvec![q[0], q[2], q[3]], op_id, Some("sdf"));
                            } else {
                                mesh.add_face(smallvec![q[0], q[2], q[1]], op_id, Some("sdf"));
                                mesh.add_face(smallvec![q[0], q[3], q[2]], op_id, Some("sdf"));
                            }
                        }
                    }
                }
            }
        }
    }

    if smooth_iters > 0 {
        crate::ops::taubin_smooth_in_place(&mut mesh, smooth_iters.min(8), 0.33, -0.34);
    }
    let (clean, _) = repair_topology_enhanced(&mesh, voxel_size * 1e-4, 0.01, true, op_id);
    Ok(clean)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enhanced::mesh_deterministic_hash;
    use crate::invariants::MeshInvariants;

    #[test]
    fn extract_sdf_field_builds_watertight_organic_metaball_and_smooth_hull() {
        let metaball = |p: Vec3| -> f64 {
            let s1 = (p - Vec3::new(-0.22, 0.0, 0.0)).len() - 0.34;
            let s2 = (p - Vec3::new(0.22, 0.05, 0.0)).len() - 0.30;
            sdf_smin(s1, s2, 0.16)
        };
        let bmin = Vec3::new(-0.7, -0.5, -0.5);
        let bmax = Vec3::new(0.7, 0.5, 0.5);
        let m1 = extract_sdf_field(bmin, bmax, 0.06, metaball, 2, 1).expect("metaball sdf");
        let m2 = extract_sdf_field(bmin, bmax, 0.06, metaball, 2, 1).expect("metaball repeat");

        assert_eq!(mesh_deterministic_hash(&m1), mesh_deterministic_hash(&m2));
        let inv = MeshInvariants::compute(&m1);
        assert!(inv.watertight, "metaball not watertight: {inv:?}");
        assert_eq!(inv.non_manifold_edges, 0);
        assert!(inv.volume > 0.25);

        let planes = [
            HalfSpacePlane::new(Vec3::X, 0.35),
            HalfSpacePlane::new(-Vec3::X, 0.35),
            HalfSpacePlane::new(Vec3::Y, 0.30),
            HalfSpacePlane::new(-Vec3::Y, 0.30),
            HalfSpacePlane::new(Vec3::Z, 0.40),
            HalfSpacePlane::new(-Vec3::Z, 0.40),
            HalfSpacePlane::new(Vec3::new(1.0, 1.0, 1.0), 0.42),
        ];
        let hull = extract_sdf_field(
            Vec3::new(-0.5, -0.5, -0.5),
            Vec3::new(0.5, 0.5, 0.5),
            0.05,
            |p| smooth_halfspace_sdf(p, &planes, 0.08),
            1,
            2,
        )
        .expect("smooth halfspace sdf");
        let hinv = MeshInvariants::compute(&hull);
        assert!(hinv.watertight);
        assert_eq!(hinv.non_manifold_edges, 0);
    }
}
