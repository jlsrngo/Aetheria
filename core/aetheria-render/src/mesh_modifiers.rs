//! Tahap 1 (Blender-Lite) — Declarative CPU mesh modifiers (`subsurf`, `solidify`, `cloth_folds`, `shrinkwrap`, `curve_ribbon`).
//!
//! `Subsurf` and `Solidify` delegate directly to Forma (`forma_subsurf_catmull_clark` & `forma_solidify_mesh`)
//! to avoid duplicate subdivision/shell kernels. All modifiers remain deterministic (G1) and enforce `MAX_VERTS_PER_PART` (G3).

use crate::mesh::MeshData;
use crate::parametric::forma_bridge::{forma_solidify_mesh, forma_subsurf_catmull_clark};
use crate::part_mesh::MAX_VERTS_PER_PART;
use glam::Vec3;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ModifierSpec {
    /// Loop triangle subdivision (`level` in `1..=2`) for organic sculpted silhouettes.
    Subsurf { level: u8 },
    /// Extrudes a shell along inverted normals to give cloth/collars 3D thickness (`0.002..=0.05` m).
    Solidify { thickness: f32 },
    /// Organic cloth-fold displacement along normals, tapered at top/bottom seams.
    ClothFolds { amp: f32, freq: f32 },
    /// Clamps vertices smoothly outside a vertical cylinder/torso envelope (`radius + offset`) to avoid inner clipping.
    Shrinkwrap { target_radius: f32, offset: f32 },
    /// Tapers and twists ribbons/hair strands smoothly along UV `v` (`width_taper` 0..0.95, `twist_deg` -180..180).
    CurveRibbon { width_taper: f32, twist_deg: f32 },
}

pub fn validate_modifiers(mods: &[ModifierSpec], ctx: &str) -> Result<(), String> {
    if mods.len() > 4 {
        return Err(format!(
            "[PERIKSA] {}.modifiers maksimal 4 modifier (dapat {})",
            ctx,
            mods.len()
        ));
    }
    for (i, m) in mods.iter().enumerate() {
        match m {
            ModifierSpec::Subsurf { level } => {
                if *level < 1 || *level > 2 {
                    return Err(format!(
                        "[PERIKSA] {}.modifiers[{}].subsurf.level harus 1..=2 (dapat {})",
                        ctx, i, level
                    ));
                }
            }
            ModifierSpec::Solidify { thickness } => {
                if !thickness.is_finite() || *thickness < 0.002 || *thickness > 0.05 {
                    return Err(format!(
                        "[PERIKSA] {}.modifiers[{}].solidify.thickness harus [0.002; 0.05] m",
                        ctx, i
                    ));
                }
            }
            ModifierSpec::ClothFolds { amp, freq } => {
                if !amp.is_finite() || *amp < 0.0 || *amp > 0.08 {
                    return Err(format!(
                        "[PERIKSA] {}.modifiers[{}].cloth_folds.amp harus [0; 0.08] m",
                        ctx, i
                    ));
                }
                if !freq.is_finite() || *freq < 1.0 || *freq > 16.0 {
                    return Err(format!(
                        "[PERIKSA] {}.modifiers[{}].cloth_folds.freq harus [1; 16]",
                        ctx, i
                    ));
                }
            }
            ModifierSpec::Shrinkwrap { target_radius, offset } => {
                if !target_radius.is_finite() || *target_radius <= 0.01 || *target_radius > 1.5 {
                    return Err(format!(
                        "[PERIKSA] {}.modifiers[{}].shrinkwrap.target_radius harus (0.01; 1.5]",
                        ctx, i
                    ));
                }
                if !offset.is_finite() || *offset < 0.0 || *offset > 0.25 {
                    return Err(format!(
                        "[PERIKSA] {}.modifiers[{}].shrinkwrap.offset harus [0; 0.25]",
                        ctx, i
                    ));
                }
            }
            ModifierSpec::CurveRibbon { width_taper, twist_deg } => {
                if !width_taper.is_finite() || *width_taper < 0.0 || *width_taper > 0.95 {
                    return Err(format!(
                        "[PERIKSA] {}.modifiers[{}].curve_ribbon.width_taper harus [0; 0.95]",
                        ctx, i
                    ));
                }
                if !twist_deg.is_finite() || *twist_deg < -180.0 || *twist_deg > 180.0 {
                    return Err(format!(
                        "[PERIKSA] {}.modifiers[{}].curve_ribbon.twist_deg harus [-180; 180]",
                        ctx, i
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Applies a validated modifier stack sequentially, enforcing G3 vertex budget after every step.
pub fn apply_modifiers(mesh: &mut MeshData, mods: &[ModifierSpec], part_id: &str) -> Result<(), String> {
    validate_modifiers(mods, part_id)?;
    for m in mods {
        match m {
            ModifierSpec::Subsurf { level } => {
                *mesh = forma_subsurf_catmull_clark(mesh, *level as usize, Some(60.0))?;
            }
            ModifierSpec::Solidify { thickness } => {
                *mesh = forma_solidify_mesh(mesh, *thickness as f64, -1.0, false)?;
            }
            ModifierSpec::ClothFolds { amp, freq } => {
                apply_cloth_folds(mesh, *amp, *freq);
            }
            ModifierSpec::Shrinkwrap { target_radius, offset } => {
                let min_r = target_radius + offset;
                for v in &mut mesh.vertices {
                    let r_xz = (v.pos[0] * v.pos[0] + v.pos[2] * v.pos[2]).sqrt();
                    if r_xz > 1e-5 && r_xz < min_r {
                        let s = min_r / r_xz;
                        v.pos[0] *= s;
                        v.pos[2] *= s;
                    }
                }
            }
            ModifierSpec::CurveRibbon { width_taper, twist_deg } => {
                for v in &mut mesh.vertices {
                    let u_t = v.uv[1].clamp(0.0, 1.0);
                    let scale_xz = (1.0 - width_taper * u_t).max(0.05);
                    let ang = (twist_deg * u_t).to_radians();
                    let (sa, ca) = ang.sin_cos();
                    let x = v.pos[0] * scale_xz;
                    let z = v.pos[2] * scale_xz;
                    v.pos[0] = x * ca - z * sa;
                    v.pos[2] = x * sa + z * ca;
                }
            }
        }
        if mesh.vertices.len() > MAX_VERTS_PER_PART {
            return Err(format!(
                "[PERIKSA] part '{}': modifier menghasilkan {} vertex (> batas G3 {})",
                part_id,
                mesh.vertices.len(),
                MAX_VERTS_PER_PART
            ));
        }
    }
    recompute_normals(mesh);
    mesh.compute_welded_smooth_normals();
    Ok(())
}

/// Displaces vertices along their normals with deterministic organic cloth folds,
/// tapered smoothly toward `v=0` and `v=1` so top/bottom seams remain clean.
pub fn apply_cloth_folds(mesh: &mut MeshData, amp: f32, freq: f32) {
    if amp <= 1e-6 {
        return;
    }
    for v in &mut mesh.vertices {
        let p = Vec3::from_array(v.pos);
        let n = Vec3::from_array(v.smooth_normal).normalize_or_zero();
        let angle = p.x.atan2(p.z);
        let seam_taper = (v.uv[1] * (1.0 - v.uv[1]) * 4.0).clamp(0.0, 1.0);
        let wave = (angle * freq + p.y * 8.0).sin() * 0.65
            + (angle * (freq * 1.7) - p.y * 13.0).cos() * 0.35;
        let disp = n * (amp * seam_taper * wave);
        v.pos = (p + disp).to_array();
    }
}

pub fn recompute_normals(mesh: &mut MeshData) {
    let mut acc = vec![Vec3::ZERO; mesh.vertices.len()];
    for tri in mesh.indices.chunks_exact(3) {
        let i0 = tri[0] as usize;
        let i1 = tri[1] as usize;
        let i2 = tri[2] as usize;
        let p0 = Vec3::from_array(mesh.vertices[i0].pos);
        let p1 = Vec3::from_array(mesh.vertices[i1].pos);
        let p2 = Vec3::from_array(mesh.vertices[i2].pos);
        let fn_ = (p1 - p0).cross(p2 - p0);
        acc[i0] += fn_;
        acc[i1] += fn_;
        acc[i2] += fn_;
    }
    for (v, n) in mesh.vertices.iter_mut().zip(acc.into_iter()) {
        let nn = n.normalize_or_zero();
        if nn.length_squared() > 1e-6 {
            v.normal = nn.to_array();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::part_mesh::build_part_mesh;
    use crate::part_spec::PartSpec;

    fn sample_box_mesh() -> MeshData {
        let spec = PartSpec {
            id: "box_mod_test".into(),
            bone: "Pelvis".into(),
            prim: "box".into(),
            size: Some([0.2, 0.2, 0.2]),
            round: None,
            profile: None,
            path: None,
            radius_profile: None,
            color: "#557788".into(),
            at: [0.0, 0.0, 0.0],
            rot_deg: [0.0, 0.0, 0.0],
            rel: None,
            decal: None,
            mirror_bone: None,
            modifiers: Vec::new(),
            spring: None,
        };
        build_part_mesh(&spec, false).expect("box mesh")
    }

    #[test]
    fn g1_subsurf_and_cloth_folds_are_deterministic_and_smooth() {
        let mut m1 = sample_box_mesh();
        let mut m2 = sample_box_mesh();
        let mods = vec![
            ModifierSpec::Subsurf { level: 2 },
            ModifierSpec::ClothFolds { amp: 0.01, freq: 4.0 },
        ];
        apply_modifiers(&mut m1, &mods, "test").expect("mods 1");
        apply_modifiers(&mut m2, &mods, "test").expect("mods 2");
        assert!(m1.vertices.len() > 24 && m1.vertices.len() <= MAX_VERTS_PER_PART);
        assert_eq!(m1.vertices.len(), m2.vertices.len());
        assert_eq!(m1.indices, m2.indices);
        for (a, b) in m1.vertices.iter().zip(m2.vertices.iter()) {
            assert_eq!(a.pos, b.pos, "G1: subsurf + cloth_folds must be bit-exact");
        }
    }

    #[test]
    fn g2_rejects_out_of_range_modifiers() {
        assert!(validate_modifiers(&[ModifierSpec::Subsurf { level: 3 }], "p")
            .unwrap_err()
            .contains("[PERIKSA]"));
        assert!(validate_modifiers(&[ModifierSpec::Solidify { thickness: 0.5 }], "p")
            .unwrap_err()
            .contains("[PERIKSA]"));
        assert!(validate_modifiers(&[ModifierSpec::ClothFolds { amp: 0.5, freq: 4.0 }], "p")
            .unwrap_err()
            .contains("[PERIKSA]"));
    }

    #[test]
    fn solidify_creates_watertight_double_shell() {
        let mut m = sample_box_mesh();
        let orig = m.vertices.len();
        apply_modifiers(&mut m, &[ModifierSpec::Solidify { thickness: 0.01 }], "p")
            .expect("solidify");
        assert!(m.vertices.len() >= orig);
        assert!(m.indices.len() >= 72);
        let inv = crate::parametric::forma_bridge::forma_check_invariants(&m);
        assert!(inv.watertight, "Forma solidify must remain watertight");
        assert_eq!(inv.non_manifold_edges, 0);
    }
}
