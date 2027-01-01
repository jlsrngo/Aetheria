use crate::math::Vec3;
use crate::mesh::PolyMesh;

const CC0_HUMAN_BODY_OBJ: &str = include_str!("../../../../assets/cc0_human_body.obj");

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HumanBaseMeshParams {
    pub height: f64,
    pub shoulder_width: f64,
    pub waist_width: f64,
    pub hip_width: f64,
    pub chest_depth: f64,
    pub limb_thickness: f64,
    pub head_scale: f64,
    pub subsurf_levels: usize,
}

impl Default for HumanBaseMeshParams {
    fn default() -> Self {
        Self {
            height: 1.70,
            shoulder_width: 1.0,
            waist_width: 1.0,
            hip_width: 1.0,
            chest_depth: 1.0,
            limb_thickness: 1.0,
            head_scale: 1.0,
            subsurf_levels: 1,
        }
    }
}

fn gauss1(x: f64, mu: f64, sigma: f64) -> f64 {
    let d = (x - mu) / sigma;
    (-0.5 * d * d).exp()
}

fn apply_body_morphs(mut p: Vec3, params: &HumanBaseMeshParams) -> Vec3 {
    let scale = params.height / 1.66589;
    let ax = p.x.abs();
    let sx = if p.x < 0.0 { -1.0 } else { 1.0 };

    let sh_d = params.shoulder_width - 1.0;
    if sh_d.abs() > 1e-6 {
        let w = gauss1(p.z, 1.32, 0.11) * (ax / 0.12).clamp(0.0, 1.0);
        p.x += sx * sh_d * 0.055 * w;
    }

    let waist_d = params.waist_width - 1.0;
    if waist_d.abs() > 1e-6 {
        let torso_mask = 1.0 - ((ax - 0.18) / 0.08).clamp(0.0, 1.0);
        let w = gauss1(p.z, 1.02, 0.11) * torso_mask;
        p.x += sx * waist_d * 0.040 * (ax / 0.14).clamp(0.0, 1.0) * w;
        p.y += p.y * waist_d * 0.18 * w;
    }

    let hip_d = params.hip_width - 1.0;
    if hip_d.abs() > 1e-6 {
        let hip_mask = 1.0 - ((ax - 0.20) / 0.08).clamp(0.0, 1.0);
        let w = gauss1(p.z, 0.85, 0.11) * hip_mask;
        p.x += sx * hip_d * 0.048 * (ax / 0.17).clamp(0.0, 1.0) * w;
        p.y += p.y * hip_d * 0.12 * w;
    }

    let chest_d = params.chest_depth - 1.0;
    if chest_d.abs() > 1e-6 {
        let w = gauss1(p.z, 1.21, 0.10) * (1.0 - ((ax - 0.18) / 0.08).clamp(0.0, 1.0));
        if p.y < 0.0 {
            p.y -= chest_d * 0.036 * w;
        }
    }

    let limb_d = params.limb_thickness - 1.0;
    if limb_d.abs() > 1e-6 {
        let leg_w = (1.0 - ((p.z - 0.82) / 0.12).clamp(0.0, 1.0))
            * (p.z / 0.12).clamp(0.0, 1.0)
            * (ax / 0.045).clamp(0.0, 1.0);
        if leg_w > 1e-4 {
            let cx = sx * 0.095;
            p.x += (p.x - cx) * limb_d * 0.25 * leg_w;
            p.y += p.y * limb_d * 0.22 * leg_w;
        }
    }

    let head_d = params.head_scale - 1.0;
    if head_d.abs() > 1e-6 {
        let w = ((p.z - 1.38) / 0.08).clamp(0.0, 1.0);
        let pivot = Vec3::new(0.0, -0.04, 1.44);
        p = pivot + (p - pivot) * (1.0 + head_d * w);
    }

    p * scale
}

pub fn make_human_base_mesh(params: &HumanBaseMeshParams, op_id: u32) -> Result<PolyMesh, String> {
    if !params.height.is_finite() || params.height <= 0.1 {
        return Err("human_base_mesh requires positive finite height".into());
    }
    let mut mesh = super::head_base_mesh::load_obj_subset(CC0_HUMAN_BODY_OBJ, op_id, |v| {
        apply_body_morphs(v, params)
    })?;
    mesh.smooth_angle_deg = Some(85.0);
    mesh.weighted_normals = true;
    let levels = params.subsurf_levels.min(2);
    let mut out = if levels > 0 {
        let mut sub = crate::core::ops::subsurf_catmull_clark(&mesh, levels, op_id);
        sub.smooth_angle_deg = Some(85.0);
        sub.weighted_normals = true;
        sub
    } else {
        mesh
    };
    crate::core::primitives::head_zones::apply_anatomical_face_tint(&mut out);
    crate::core::primitives::head_zones::assign_head_facial_uvs(&mut out);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_base_mesh_loads_full_cc0_body_and_morphs() {
        let p = HumanBaseMeshParams {
            subsurf_levels: 0,
            ..HumanBaseMeshParams::default()
        };
        let m = make_human_base_mesh(&p, 1).expect("full cc0 human body");
        assert_eq!(m.verts.len(), 13380);
        assert_eq!(m.faces.len(), 13378);
        assert!(m.verts.iter().all(|v| v.x.is_finite() && v.y.is_finite() && v.z.is_finite()));

        let max_z = m.verts.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
        let min_z = m.verts.iter().map(|v| v.z).fold(f64::INFINITY, f64::min);
        assert!(min_z.abs() < 1e-4, "body must stand at Z=0, got {min_z}");
        assert!((max_z - 1.70).abs() < 0.02, "expected height ~1.70m, got {max_z}");

        let min_x = m.verts.iter().map(|v| v.x).fold(f64::INFINITY, f64::min);
        let max_x = m.verts.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max);
        assert!((min_x + max_x).abs() < 1e-4, "expected bilateral X symmetry");
    }

    #[test]
    fn human_base_mesh_morphs_preserve_midline_without_crossing() {
        let base = make_human_base_mesh(&HumanBaseMeshParams {
            subsurf_levels: 0,
            ..HumanBaseMeshParams::default()
        }, 1).expect("base body");
        let cases = [
            HumanBaseMeshParams {
                height: 1.8103,
                shoulder_width: 0.8512,
                waist_width: 0.9239,
                hip_width: 0.9443,
                chest_depth: 0.9427,
                limb_thickness: 0.907,
                head_scale: 0.8802,
                subsurf_levels: 0,
            },
            HumanBaseMeshParams {
                height: 1.45,
                shoulder_width: 0.82,
                waist_width: 0.78,
                hip_width: 0.82,
                chest_depth: 0.84,
                limb_thickness: 0.80,
                head_scale: 0.85,
                subsurf_levels: 0,
            },
            HumanBaseMeshParams {
                height: 1.98,
                shoulder_width: 1.25,
                waist_width: 1.28,
                hip_width: 1.28,
                chest_depth: 1.25,
                limb_thickness: 1.28,
                head_scale: 1.22,
                subsurf_levels: 0,
            },
        ];
        for p in cases {
            let morphed = make_human_base_mesh(&p, 1).expect("morphed body");
            for (bv, mv) in base.verts.iter().zip(morphed.verts.iter()) {
                assert!(mv.x.is_finite() && mv.y.is_finite() && mv.z.is_finite());
                if bv.x == 0.0 {
                    assert!(mv.x.abs() < 1e-7, "midline vertex drifted to {}", mv.x);
                } else {
                    assert!(
                        bv.x.signum() == mv.x.signum(),
                        "vertex crossed midline: {} -> {}",
                        bv.x,
                        mv.x
                    );
                }
            }
        }
    }
}
