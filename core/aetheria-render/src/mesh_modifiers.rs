//! Declarative CPU mesh modifiers (`subsurf`, `solidify`, `cloth_folds`, `shrinkwrap`, `curve_ribbon`).
//!
//! All five modifiers delegate directly to Forma Core (`forma_subsurf_catmull_clark`,
//! `forma_solidify_mesh`, `forma_cloth_folds_mesh`, `forma_radial_shrinkwrap_mesh`,
//! `forma_curve_ribbon_mesh`) so zero local geometry kernels remain outside Forma.
//! All modifiers remain deterministic (G1) and enforce `MAX_VERTS_PER_PART` (G3).

use crate::mesh::MeshData;
use crate::parametric::forma_bridge::{
    forma_cloth_folds_mesh, forma_curve_ribbon_mesh, forma_radial_shrinkwrap_mesh,
    forma_solidify_mesh, forma_subsurf_catmull_clark,
};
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
            "[CHECK] {}.modifiers max 4 modifiers allowed (got {})",
            ctx,
            mods.len()
        ));
    }
    for (i, m) in mods.iter().enumerate() {
        match m {
            ModifierSpec::Subsurf { level } => {
                if *level < 1 || *level > 2 {
                    return Err(format!(
                        "[CHECK] {}.modifiers[{}].subsurf.level must be 1..=2 (got {})",
                        ctx, i, level
                    ));
                }
            }
            ModifierSpec::Solidify { thickness } => {
                if !thickness.is_finite() || *thickness < 0.002 || *thickness > 0.05 {
                    return Err(format!(
                        "[CHECK] {}.modifiers[{}].solidify.thickness must be in [0.002; 0.05] m",
                        ctx, i
                    ));
                }
            }
            ModifierSpec::ClothFolds { amp, freq } => {
                if !amp.is_finite() || *amp < 0.0 || *amp > 0.08 {
                    return Err(format!(
                        "[CHECK] {}.modifiers[{}].cloth_folds.amp must be in [0; 0.08] m",
                        ctx, i
                    ));
                }
                if !freq.is_finite() || *freq < 1.0 || *freq > 16.0 {
                    return Err(format!(
                        "[CHECK] {}.modifiers[{}].cloth_folds.freq must be in [1; 16]",
                        ctx, i
                    ));
                }
            }
            ModifierSpec::Shrinkwrap {
                target_radius,
                offset,
            } => {
                if !target_radius.is_finite() || *target_radius <= 0.01 || *target_radius > 1.5 {
                    return Err(format!(
                        "[CHECK] {}.modifiers[{}].shrinkwrap.target_radius must be in (0.01; 1.5]",
                        ctx, i
                    ));
                }
                if !offset.is_finite() || *offset < 0.0 || *offset > 0.25 {
                    return Err(format!(
                        "[CHECK] {}.modifiers[{}].shrinkwrap.offset must be in [0; 0.25]",
                        ctx, i
                    ));
                }
            }
            ModifierSpec::CurveRibbon {
                width_taper,
                twist_deg,
            } => {
                if !width_taper.is_finite() || *width_taper < 0.0 || *width_taper > 0.95 {
                    return Err(format!(
                        "[CHECK] {}.modifiers[{}].curve_ribbon.width_taper must be in [0; 0.95]",
                        ctx, i
                    ));
                }
                if !twist_deg.is_finite() || *twist_deg < -180.0 || *twist_deg > 180.0 {
                    return Err(format!(
                        "[CHECK] {}.modifiers[{}].curve_ribbon.twist_deg must be in [-180; 180]",
                        ctx, i
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Applies a validated modifier stack sequentially, enforcing G3 vertex budget after every step.
pub fn apply_modifiers(
    mesh: &mut MeshData,
    mods: &[ModifierSpec],
    part_id: &str,
) -> Result<(), String> {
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
                *mesh = forma_cloth_folds_mesh(mesh, *amp, *freq)?;
            }
            ModifierSpec::Shrinkwrap {
                target_radius,
                offset,
            } => {
                *mesh = forma_radial_shrinkwrap_mesh(mesh, *target_radius, *offset)?;
            }
            ModifierSpec::CurveRibbon {
                width_taper,
                twist_deg,
            } => {
                *mesh = forma_curve_ribbon_mesh(mesh, *width_taper, *twist_deg)?;
            }
        }
        if mesh.vertices.len() > MAX_VERTS_PER_PART {
            return Err(format!(
                "[CHECK] part '{}': modifiers generated {} vertices (> G3 limit {})",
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

/// Displaces vertices via Forma Core's deterministic procedural fold deformer.
pub fn apply_cloth_folds(mesh: &mut MeshData, amp: f32, freq: f32) {
    if let Ok(deformed) = forma_cloth_folds_mesh(mesh, amp, freq) {
        *mesh = deformed;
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
            ModifierSpec::ClothFolds {
                amp: 0.01,
                freq: 4.0,
            },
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
        assert!(
            validate_modifiers(&[ModifierSpec::Subsurf { level: 3 }], "p")
                .unwrap_err()
                .contains("[CHECK]")
        );
        assert!(
            validate_modifiers(&[ModifierSpec::Solidify { thickness: 0.5 }], "p")
                .unwrap_err()
                .contains("[CHECK]")
        );
        assert!(validate_modifiers(
            &[ModifierSpec::ClothFolds {
                amp: 0.5,
                freq: 4.0
            }],
            "p"
        )
        .unwrap_err()
        .contains("[CHECK]"));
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

    #[test]
    fn shrinkwrap_and_curve_ribbon_route_through_forma_deterministically() {
        let mut m1 = sample_box_mesh();
        let mut m2 = sample_box_mesh();
        let mods = vec![
            ModifierSpec::Shrinkwrap {
                target_radius: 0.14,
                offset: 0.01,
            },
            ModifierSpec::CurveRibbon {
                width_taper: 0.35,
                twist_deg: 25.0,
            },
        ];
        apply_modifiers(&mut m1, &mods, "ribbon_test").expect("forma ribbon 1");
        apply_modifiers(&mut m2, &mods, "ribbon_test").expect("forma ribbon 2");
        assert_eq!(m1.vertices.len(), m2.vertices.len());
        assert_eq!(m1.indices, m2.indices);
        for (a, b) in m1.vertices.iter().zip(m2.vertices.iter()) {
            assert_eq!(a.pos, b.pos);
        }
        let inv = crate::parametric::forma_bridge::forma_check_invariants(&m1);
        assert!(
            inv.watertight,
            "Forma shrinkwrap + curve_ribbon must remain watertight"
        );
    }
}
