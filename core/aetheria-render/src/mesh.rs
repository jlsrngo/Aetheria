//! Shared 3D/2.5D mesh primitives backed 100% by `forma_core` with welded smooth normals
//! for spike-free inverted-hull outlines.

use crate::parametric::forma_bridge::poly_mesh_to_mesh_data;
use bytemuck::{Pod, Zeroable};
use forma_core::math::Vec3 as FVec3;
use glam::Vec3;
use std::collections::HashMap;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    /// Averaged position-welded normal used by `outline.wgsl` so sharp corners never split or spike.
    pub smooth_normal: [f32; 3],
    pub uv: [f32; 2],
    /// MikkTSpace/glTF vertex tangent `(tx, ty, tz, handedness)`.
    pub tangent: [f32; 4],
}

#[derive(Debug, Clone)]
pub struct MeshData {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl MeshData {
    /// Recomputes welded `smooth_normal` per unique quantized position so inverted-hull outlines stay watertight.
    pub fn compute_welded_smooth_normals(&mut self) {
        let mut accum: HashMap<(i32, i32, i32), Vec3> = HashMap::with_capacity(self.vertices.len());
        let quant = |p: [f32; 3]| {
            (
                (p[0] * 10_000.0).round() as i32,
                (p[1] * 10_000.0).round() as i32,
                (p[2] * 10_000.0).round() as i32,
            )
        };
        for v in &self.vertices {
            let n = Vec3::from_array(v.normal);
            accum
                .entry(quant(v.pos))
                .and_modify(|acc| *acc += n)
                .or_insert(n);
        }
        for v in &mut self.vertices {
            if let Some(sum) = accum.get(&quant(v.pos)) {
                let n = sum.normalize_or_zero();
                if n.length_squared() > 1e-6 {
                    v.smooth_normal = n.to_array();
                } else {
                    v.smooth_normal = v.normal;
                }
            }
        }
    }

    pub fn compute_tangents(&mut self) {
        let n_verts = self.vertices.len();
        if n_verts == 0 {
            return;
        }
        let pos: Vec<[f32; 3]> = self.vertices.iter().map(|v| v.pos).collect();
        let nrm: Vec<[f32; 3]> = self.vertices.iter().map(|v| v.normal).collect();
        let uvs: Vec<[f32; 2]> = self.vertices.iter().map(|v| v.uv).collect();
        let tans = compute_uv_tangents(&pos, &nrm, &uvs, &self.indices);
        for (v, t) in self.vertices.iter_mut().zip(tans) {
            v.tangent = t;
        }
    }
}

/// Computes orthogonalized MikkTSpace-style vertex tangents `[tx, ty, tz, handedness]`
/// from triangle UV derivatives. Shared by Forma bridge and glTF fallback loader.
pub fn compute_uv_tangents(
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    uvs: &[[f32; 2]],
    indices: &[u32],
) -> Vec<[f32; 4]> {
    let n_verts = positions.len();
    let mut t_acc = vec![Vec3::ZERO; n_verts];
    let mut b_acc = vec![Vec3::ZERO; n_verts];
    for tri in indices.chunks_exact(3) {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if i0 >= n_verts || i1 >= n_verts || i2 >= n_verts {
            continue;
        }
        let p0 = Vec3::from_array(positions[i0]);
        let p1 = Vec3::from_array(positions[i1]);
        let p2 = Vec3::from_array(positions[i2]);
        let uv0 = uvs.get(i0).copied().unwrap_or([0.0, 0.0]);
        let uv1 = uvs.get(i1).copied().unwrap_or([0.0, 0.0]);
        let uv2 = uvs.get(i2).copied().unwrap_or([0.0, 0.0]);
        let dp1 = p1 - p0;
        let dp2 = p2 - p0;
        let du1 = uv1[0] - uv0[0];
        let dv1 = uv1[1] - uv0[1];
        let du2 = uv2[0] - uv0[0];
        let dv2 = uv2[1] - uv0[1];
        let det = du1 * dv2 - du2 * dv1;
        if det.abs() <= 1e-12 {
            continue;
        }
        let inv = 1.0 / det;
        let t_dir = (dp1 * dv2 - dp2 * dv1) * inv;
        let b_dir = (dp2 * du1 - dp1 * du2) * inv;
        for idx in [i0, i1, i2] {
            t_acc[idx] += t_dir;
            b_acc[idx] += b_dir;
        }
    }
    (0..n_verts)
        .map(|i| {
            let n = normals
                .get(i)
                .map(|&a| Vec3::from_array(a).normalize_or_zero())
                .unwrap_or(Vec3::Y);
            let n = if n.length_squared() > 1e-6 {
                n
            } else {
                Vec3::Y
            };
            let t_raw = t_acc[i];
            let mut t = t_raw - n * n.dot(t_raw);
            if t.length_squared() > 1e-10 {
                t = t.normalize();
                let w = if n.cross(t).dot(b_acc[i]) < 0.0 {
                    -1.0
                } else {
                    1.0
                };
                [t.x, t.y, t.z, w]
            } else {
                let ref_axis = if n.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
                let ft = ref_axis.cross(n).normalize_or_zero();
                let ft = if ft.length_squared() > 1e-6 {
                    ft
                } else {
                    Vec3::X
                };
                [ft.x, ft.y, ft.z, 1.0]
            }
        })
        .collect()
}

/// Generates a smooth UV sphere centered at origin with radius `r` via `forma_core`.
pub fn uv_sphere(r: f32, rings: u32, segs: u32) -> MeshData {
    let mut poly = forma_core::primitives::make_sphere(
        r.abs().max(1e-4) as f64,
        segs.max(8) as usize,
        rings.max(6) as usize,
        1,
    );
    forma_core::enhanced::surfaces::apply_spherical_uvs(&mut poly);
    poly_mesh_to_mesh_data(&poly)
}

/// Generates a vertical capsule along `+Y` via `forma_core::enhanced::surfaces::make_capsule`.
pub fn capsule(
    radius: f32,
    total_length: f32,
    segs: u32,
    hemi_rings: u32,
    centered: bool,
) -> MeshData {
    let r = radius.abs().max(1e-4) as f64;
    let poly = forma_core::enhanced::surfaces::make_capsule(
        r,
        r,
        total_length.abs().max(2.0 * radius + 1e-3) as f64,
        segs.max(8) as usize,
        hemi_rings.max(3) as usize,
        centered,
        1,
    );
    poly_mesh_to_mesh_data(&poly)
}

/// Generates a tapered limb segment strictly spanning `y = 0.0` to `y = length`
/// via `forma_core::enhanced::surfaces::make_tapered_capsule`.
pub fn tapered_limb(r_bottom: f32, r_top: f32, length: f32, segs: u32) -> MeshData {
    let poly = forma_core::enhanced::surfaces::make_tapered_capsule(
        r_bottom.abs().max(1e-4) as f64,
        r_top.abs().max(1e-4) as f64,
        length.abs().max(1e-4) as f64,
        segs.max(10) as usize,
        4,
        1,
    );
    poly_mesh_to_mesh_data(&poly)
}

/// Generates a crisp box centered at origin with welded smooth normals via `forma_core::primitives::make_box`.
pub fn box_mesh(half: [f32; 3]) -> MeshData {
    let [hx, hy, hz] = half;
    // Forma Z-up: sx=X, sy=Z_yup, sz=Y_yup
    let mut poly = forma_core::primitives::make_box(
        (hx.abs() * 2.0).max(1e-4) as f64,
        (hz.abs() * 2.0).max(1e-4) as f64,
        (hy.abs() * 2.0).max(1e-4) as f64,
        1,
    );
    forma_core::enhanced::surfaces::apply_box_face_uvs(&mut poly);
    poly_mesh_to_mesh_data(&poly)
}

/// Generates a curved spherical patch mounted slightly proud (`radius * 1.014`) on the `+Z` front of a 3D head
/// via `forma_core::enhanced::surfaces::make_conformal_spherical_patch`.
pub fn curved_face_patch(
    radius: f32,
    yaw_half_rad: f32,
    pitch_half_rad: f32,
    segs_u: u32,
    segs_v: u32,
) -> MeshData {
    let poly = forma_core::enhanced::surfaces::make_conformal_spherical_patch(
        radius.abs().max(1e-4) as f64,
        yaw_half_rad as f64,
        pitch_half_rad as f64,
        segs_u.max(8) as usize,
        segs_v.max(8) as usize,
        1.014,
        1,
    );
    poly_mesh_to_mesh_data(&poly)
}

/// Generates a horizontal XZ quad at `y = 0` via `forma_core::enhanced::surfaces::make_open_sheet`.
pub fn ground_quad(half_w: f32, half_d: f32) -> MeshData {
    let hw = half_w as f64;
    let hd = half_d as f64;
    // In Forma Z-up (y = -z_yup, z = y_yup), row 0 at y=-hd (+z_yup), row 1 at y=+hd (-z_yup) yields +Z (+Y_yup) normal
    let grid = vec![
        vec![FVec3::new(-hw, -hd, 0.0), FVec3::new(hw, -hd, 0.0)],
        vec![FVec3::new(-hw, hd, 0.0), FVec3::new(hw, hd, 0.0)],
    ];
    let mut poly = forma_core::enhanced::surfaces::make_open_sheet(&grid, false, 1)
        .expect("ground_quad open_sheet");
    if let Some(f) = poly.faces.first_mut() {
        f.uvs = vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    }
    poly_mesh_to_mesh_data(&poly)
}

/// Generates an upright XY quad facing `+Z` via `forma_core::enhanced::surfaces::make_open_sheet`.
pub fn quad_25d(width: f32, height: f32) -> MeshData {
    let hw = (width * 0.5) as f64;
    let hh = (height * 0.5) as f64;
    let grid = vec![
        vec![FVec3::new(-hw, 0.0, hh), FVec3::new(hw, 0.0, hh)],
        vec![FVec3::new(-hw, 0.0, -hh), FVec3::new(hw, 0.0, -hh)],
    ];
    let mut poly = forma_core::enhanced::surfaces::make_open_sheet(&grid, false, 1)
        .expect("quad_25d open_sheet");
    // Reverse face winding so outward normal points -Y in Forma Z-up (+Z forward in Y-up) while preserving UVs
    if let Some(f) = poly.faces.first_mut() {
        f.verts.reverse();
        f.uvs.reverse();
    }
    poly_mesh_to_mesh_data(&poly)
}

pub const MESH_SPHERE: u64 = 1001;
pub const MESH_LIMB_UNIT: u64 = 1003;
pub const MESH_BOX_UNIT: u64 = 1004;
pub const MESH_FACE_PATCH: u64 = 1005;
pub const MESH_GROUND_QUAD: u64 = 1006;
pub const MESH_QUAD_25D: u64 = 1007;

/// Uploads the shared Forma-generated primitive meshes used by stages, attachments, and glTF shadows
/// once per `RigRenderer`.
pub fn ensure_shared_meshes(renderer: &mut crate::renderer::RigRenderer) {
    if !renderer.has_mesh(MESH_SPHERE) {
        renderer.upload_mesh(MESH_SPHERE, &uv_sphere(1.0, 20, 28));
    }
    if !renderer.has_mesh(MESH_LIMB_UNIT) {
        renderer.upload_mesh(MESH_LIMB_UNIT, &tapered_limb(0.52, 0.44, 1.0, 16));
    }
    if !renderer.has_mesh(MESH_BOX_UNIT) {
        renderer.upload_mesh(MESH_BOX_UNIT, &box_mesh([0.5, 0.5, 0.5]));
    }
    if !renderer.has_mesh(MESH_FACE_PATCH) {
        renderer.upload_mesh(
            MESH_FACE_PATCH,
            &curved_face_patch(1.0, 0.94, 0.78, 18, 18),
        );
    }
    if !renderer.has_mesh(MESH_GROUND_QUAD) {
        renderer.upload_mesh(MESH_GROUND_QUAD, &ground_quad(0.5, 0.5));
    }
    if !renderer.has_mesh(MESH_QUAD_25D) {
        renderer.upload_mesh(MESH_QUAD_25D, &quad_25d(1.0, 1.0));
    }
}
