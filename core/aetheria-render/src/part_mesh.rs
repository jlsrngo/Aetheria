//! M2.2 — Semi-open procedural 3D part mesh generator (`box`, `sphere`, `capsule`, `lathe`, `sweep`)
//! backed 100% by `forma_core` (zero duplicate manual CAD primitive builders).
//!
//! Guarantees:
//! - Deterministic vertex/index buffers (G1).
//! - Welded smooth normals (`compute_welded_smooth_normals`) for spike-free inverted-hull outlines.
//! - Separate CCW geometry for `mirror_x` via `forma_core::ops::mirror_mesh`.
//! - Hard vertex budget `<= 4,000` vertices per part (G3).

use crate::mesh::MeshData;
use crate::parametric::forma_bridge::{
    mesh_data_to_poly_mesh, poly_mesh_to_mesh_data, y_up_to_z_up,
};
use crate::part_spec::PartSpec;
use forma_core::enhanced::surfaces::{apply_box_face_uvs, apply_spherical_uvs, make_capsule};
use forma_core::enhanced::sweep::make_tapered_curve_sweep;
use forma_core::math::Vec3 as FVec3;
use forma_core::ops::{bevel_edges_with_warning, mirror_mesh};
use forma_core::primitives::{make_box, make_revolve, make_sphere};
use forma_core::selector::EdgeSelector;
use glam::Vec3;
use std::f64::consts::TAU;

pub const MAX_VERTS_PER_PART: usize = 4_000;

#[derive(Debug, Clone, Copy)]
pub struct MeshBounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl MeshBounds {
    pub fn half_extents(self) -> Vec3 {
        (self.max - self.min) * 0.5
    }

    pub fn center(self) -> Vec3 {
        (self.min + self.max) * 0.5
    }
}

pub fn compute_bounds(mesh: &MeshData) -> MeshBounds {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for v in &mesh.vertices {
        let p = Vec3::from_array(v.pos);
        min = min.min(p);
        max = max.max(p);
    }
    if !min.is_finite() || !max.is_finite() {
        return MeshBounds {
            min: Vec3::ZERO,
            max: Vec3::ZERO,
        };
    }
    MeshBounds { min, max }
}

/// Builds a `MeshData` from a validated `PartSpec` strictly via `forma_core`.
/// When `mirror_x` is true, mirrors geometry across X=0 via `forma_core::ops::mirror_mesh`.
pub fn build_part_mesh(spec: &PartSpec, mirror_x: bool) -> Result<MeshData, String> {
    let mut poly = match spec.prim.as_str() {
        "box" => {
            let sz = spec
                .size
                .ok_or_else(|| format!("[PERIKSA] part '{}': size wajib untuk box", spec.id))?;
            let round = spec.round.unwrap_or(0.0);
            build_forma_rounded_box(sz, round)
        }
        "sphere" => {
            let sz = spec
                .size
                .ok_or_else(|| format!("[PERIKSA] part '{}': size wajib untuk sphere", spec.id))?;
            build_forma_ellipsoid(sz, 16, 20)
        }
        "capsule" => {
            let sz = spec
                .size
                .ok_or_else(|| format!("[PERIKSA] part '{}': size wajib untuk capsule", spec.id))?;
            // Forma Z-up: rx=X/2, ry=Z_yup/2, length=Y_yup
            make_capsule(
                (sz[0] * 0.5).abs().max(1e-4) as f64,
                (sz[2] * 0.5).abs().max(1e-4) as f64,
                sz[1].abs().max(1e-4) as f64,
                18,
                5,
                true,
                1,
            )
        }
        "lathe" => {
            let prof = spec.profile.as_ref().ok_or_else(|| {
                format!("[PERIKSA] part '{}': profile wajib untuk lathe", spec.id)
            })?;
            build_forma_lathe(prof, 24)?
        }
        "sweep" => {
            let path = spec
                .path
                .as_ref()
                .ok_or_else(|| format!("[PERIKSA] part '{}': path wajib untuk sweep", spec.id))?;
            let radii = spec.radius_profile.as_ref().ok_or_else(|| {
                format!(
                    "[PERIKSA] part '{}': radiusProfile wajib untuk sweep",
                    spec.id
                )
            })?;
            build_forma_sweep(path, radii, spec.size, 14)?
        }
        other => {
            return Err(format!(
                "[PERIKSA] part '{}': prim '{}' tidak dikenal",
                spec.id, other
            ));
        }
    };

    if spec.modifiers.is_empty() && mirror_x {
        poly = mirror_mesh(&poly, 'x', false, 3).map_err(|e| format!("[PERIKSA] {e}"))?;
        poly.ensure_outward_winding();
    }

    let mut mesh = poly_mesh_to_mesh_data(&poly);

    if !spec.modifiers.is_empty() {
        crate::mesh_modifiers::apply_modifiers(&mut mesh, &spec.modifiers, &spec.id)?;
        if mirror_x {
            let p = mesh_data_to_poly_mesh(&mesh);
            let mirrored = mirror_mesh(&p, 'x', false, 4).map_err(|e| format!("[PERIKSA] {e}"))?;
            mesh = poly_mesh_to_mesh_data(&mirrored);
        }
    }

    if mesh.vertices.len() > MAX_VERTS_PER_PART {
        return Err(format!(
            "[PERIKSA] part '{}': jumlah vertex {} melebihi batas G3 ({})",
            spec.id,
            mesh.vertices.len(),
            MAX_VERTS_PER_PART
        ));
    }

    mesh.compute_welded_smooth_normals();
    Ok(mesh)
}

fn build_forma_rounded_box(size: [f32; 3], round: f32) -> forma_core::PolyMesh {
    // Forma Z-up: sx=X, sy=Z_yup, sz=Y_yup
    let sx = size[0].abs().max(1e-4) as f64;
    let sy = size[2].abs().max(1e-4) as f64;
    let sz = size[1].abs().max(1e-4) as f64;
    let mut poly = make_box(sx, sy, sz, 1);
    let min_half = (sx.min(sy).min(sz)) * 0.5;
    let r = (round as f64).clamp(0.0, min_half * 0.42);
    if r > 0.0005 {
        if let Ok((beveled, _warn)) = bevel_edges_with_warning(&poly, &EdgeSelector::All, r, 2, 2) {
            poly = beveled;
        }
    }
    apply_box_face_uvs(&mut poly);
    poly
}

fn build_forma_ellipsoid(size: [f32; 3], rings: usize, segs: usize) -> forma_core::PolyMesh {
    let mut poly = make_sphere(1.0, segs.max(8), rings.max(6), 1);
    poly.scale(FVec3::new(
        (size[0] * 0.5).abs().max(1e-4) as f64,
        (size[2] * 0.5).abs().max(1e-4) as f64,
        (size[1] * 0.5).abs().max(1e-4) as f64,
    ));
    apply_spherical_uvs(&mut poly);
    poly
}

fn build_forma_lathe(profile: &[[f32; 2]], segs: usize) -> Result<forma_core::PolyMesh, String> {
    if profile.len() < 2 {
        return Err("[PERIKSA] lathe memerlukan >= 2 titik profile".into());
    }
    // PartSpec.profile is [y_yup, radius]; Forma make_revolve takes (radius, z_zup)
    let pts: Vec<(f64, f64)> = profile
        .iter()
        .map(|&[y, r]| (r.max(0.0) as f64, y as f64))
        .collect();
    let mut poly = make_revolve(&pts, segs.max(8), 1).map_err(|e| format!("[PERIKSA] {e}"))?;
    apply_spherical_uvs(&mut poly);
    Ok(poly)
}

fn build_forma_sweep(
    path: &[[f32; 3]],
    radii: &[f32],
    size_scale: Option<[f32; 3]>,
    ring_segs: usize,
) -> Result<forma_core::PolyMesh, String> {
    if path.len() < 2 || radii.is_empty() {
        return Err("[PERIKSA] sweep memerlukan >= 2 titik path & radiusProfile".into());
    }
    let rail: Vec<FVec3> = path.iter().map(|&p| y_up_to_z_up(p)).collect();
    let segs = ring_segs.clamp(6, 32);
    let aspect = size_scale
        .map(|s| {
            let m = s[0].abs().max(s[2].abs()).max(1e-4);
            (
                (s[0].abs() / m).max(0.15) as f64,
                (s[2].abs() / m).max(0.15) as f64,
            )
        })
        .unwrap_or((1.0, 1.0));

    let max_r = radii.iter().copied().fold(0.005f32, f32::max).max(0.005) as f64;
    let profile_2d: Vec<(f64, f64)> = (0..segs)
        .map(|i| {
            let th = (i as f64 / segs as f64) * TAU;
            (max_r * aspect.0 * th.cos(), max_r * aspect.1 * th.sin())
        })
        .collect();

    let n = path.len();
    let mut scale_keys: Vec<(f64, f64)> = Vec::with_capacity(n);
    for i in 0..n {
        let u = i as f64 / (n - 1).max(1) as f64;
        let r_idx = (u * (radii.len().saturating_sub(1)) as f64).round() as usize;
        let r_here = radii[r_idx.min(radii.len() - 1)].max(0.001) as f64;
        scale_keys.push((u, (r_here / max_r).clamp(0.05, 10.0)));
    }

    let mut poly = make_tapered_curve_sweep(&profile_2d, &rail, &scale_keys, 0.0, false, 1)
        .map_err(|e| format!("[PERIKSA] {e}"))?;
    apply_box_face_uvs(&mut poly);
    Ok(poly)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::Vertex;

    fn base_spec(prim: &str) -> PartSpec {
        PartSpec {
            id: format!("test_{}", prim),
            bone: "Pelvis".into(),
            prim: prim.into(),
            size: Some([0.2, 0.25, 0.12]),
            round: Some(0.02),
            profile: Some(vec![[0.2, 0.06], [0.1, 0.05], [0.0, 0.07]]),
            path: Some(vec![[0.0, 0.2, 0.0], [0.05, 0.0, 0.02], [0.0, -0.2, 0.0]]),
            radius_profile: Some(vec![0.03, 0.04, 0.03]),
            color: "#6b4a2f".into(),
            at: [0.0, 0.0, 0.0],
            rot_deg: [0.0, 0.0, 0.0],
            rel: None,
            decal: None,
            mirror_bone: None,
            modifiers: Vec::new(),
            spring: None,
        }
    }

    #[test]
    fn g1_and_g3_all_five_primitives_deterministic_and_under_budget() {
        for prim in ["box", "sphere", "capsule", "lathe", "sweep"] {
            let spec = base_spec(prim);
            let m1 = build_part_mesh(&spec, false).expect("mesh build 1");
            let m2 = build_part_mesh(&spec, false).expect("mesh build 2");
            assert!(!m1.vertices.is_empty());
            assert!(!m1.indices.is_empty());
            assert!(
                m1.vertices.len() <= MAX_VERTS_PER_PART,
                "{} verts {} > {}",
                prim,
                m1.vertices.len(),
                MAX_VERTS_PER_PART
            );
            assert_eq!(
                bytemuck::cast_slice::<Vertex, u8>(&m1.vertices),
                bytemuck::cast_slice::<Vertex, u8>(&m2.vertices),
                "G1 vertex bytes must match for {}",
                prim
            );
            assert_eq!(m1.indices, m2.indices, "G1 indices must match for {}", prim);
        }
    }

    #[test]
    fn mirrored_mesh_preserves_ccw_outward_winding() {
        let spec = base_spec("box");
        let mirrored = build_part_mesh(&spec, true).expect("mirrored box");
        let center = compute_bounds(&mirrored).center();
        let mut outward_count = 0usize;
        for tri in mirrored.indices.chunks_exact(3) {
            let a = Vec3::from_array(mirrored.vertices[tri[0] as usize].pos);
            let b = Vec3::from_array(mirrored.vertices[tri[1] as usize].pos);
            let c = Vec3::from_array(mirrored.vertices[tri[2] as usize].pos);
            let face_n = (b - a).cross(c - a);
            let tri_c = (a + b + c) / 3.0 - center;
            if face_n.dot(tri_c) > 0.0 {
                outward_count += 1;
            }
        }
        assert_eq!(
            outward_count,
            mirrored.indices.len() / 3,
            "All mirrored triangles must remain CCW outward-facing"
        );
    }
}
