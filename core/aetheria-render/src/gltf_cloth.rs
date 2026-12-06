//! Pose-driven anime cloth folds and model-derived hem billow for skinned `.vrm`/`.glb` actors.
//!
//! Hem band heights are computed directly from the model's `humanoid_map` (knee-to-pelvis relative
//! to `rest_height_m`) unless explicitly overridden in an optional `ModelProfileSpec`.

use crate::gltf_model::LoadedGltfModel;
use crate::gltf_profile::ModelProfileSpec;
use crate::mesh::MeshData;
use crate::skeleton::{BoneId, WorldSkeleton};
use glam::{Mat4, Vec3};

/// Real-time joint bend factors + body velocity driving pose-reactive cloth creases & hem billow.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ClothFoldState {
    pub waist_bend: f32,
    pub knee_l_bend: f32,
    pub knee_r_bend: f32,
    pub hip_l_bend: f32,
    pub hip_r_bend: f32,
    pub elbow_l_bend: f32,
    pub elbow_r_bend: f32,
    pub local_vel: Vec3,
    pub global_t: f32,
}

impl ClothFoldState {
    pub(crate) fn from_skeleton(skel: &WorldSkeleton, local_vel: Vec3, global_t: f32) -> Self {
        let rel_angle = |parent: BoneId, child: BoneId| -> f32 {
            let rp = skel.bone_rot(parent);
            let rc = skel.bone_rot(child);
            (rp.inverse() * rc).normalize().to_axis_angle().1.abs()
        };
        Self {
            waist_bend: (rel_angle(BoneId::Pelvis, BoneId::SpineUpper) / 0.55).clamp(0.0, 1.0),
            knee_l_bend: (rel_angle(BoneId::ThighL, BoneId::ShinL) / 1.35).clamp(0.0, 1.0),
            knee_r_bend: (rel_angle(BoneId::ThighR, BoneId::ShinR) / 1.35).clamp(0.0, 1.0),
            hip_l_bend: (rel_angle(BoneId::Pelvis, BoneId::ThighL) / 1.15).clamp(0.0, 1.0),
            hip_r_bend: (rel_angle(BoneId::Pelvis, BoneId::ThighR) / 1.15).clamp(0.0, 1.0),
            elbow_l_bend: (rel_angle(BoneId::UpperArmL, BoneId::ForeArmL) / 1.35).clamp(0.0, 1.0),
            elbow_r_bend: (rel_angle(BoneId::UpperArmR, BoneId::ForeArmR) / 1.35).clamp(0.0, 1.0),
            local_vel,
            global_t,
        }
    }
}

/// Returns true when a glTF/VRM material name represents cloth (generic keywords + optional profile keywords).
pub(crate) fn is_cloth_material(mat_name: &str, profile: Option<&ModelProfileSpec>) -> bool {
    let m = mat_name.to_ascii_lowercase();
    let excluded = [
        "metal", "belt", "buckle", "plastic", "glass", "eye", "hair", "body", "skin", "face", "shoe",
    ];
    if excluded.iter().any(|k| m.contains(k)) {
        return false;
    }
    let generic_cloth = [
        "cloth", "shirt", "pant", "skirt", "coat", "dress", "tunic", "jacket", "hoodie",
        "uniform", "fabric", "tops", "bottoms", "sleeve",
    ];
    if generic_cloth.iter().any(|k| m.contains(k)) {
        return true;
    }
    profile.is_some_and(|p| {
        p.cloth_material_keywords
            .iter()
            .any(|k| !k.is_empty() && m.contains(&k.to_ascii_lowercase()))
    })
}

/// Computes normalized lower-tunic/skirt hem band `(lo, hi)` directly from the model's humanoid
/// knee and pelvis rest heights relative to `rest_height_m`, or uses `profile.hem_band` when set.
pub(crate) fn compute_model_hem_band(
    model: &LoadedGltfModel,
    profile: Option<&ModelProfileSpec>,
) -> (f32, f32) {
    if let Some([lo, hi]) = profile.and_then(|p| p.hem_band) {
        return (lo, hi);
    }
    let rest_h = model.rest_height_m.max(0.5);
    let node_rest_y = |ni: usize| -> f32 {
        let mut cur = Some(ni);
        let mut mat = Mat4::IDENTITY;
        let mut chain = Vec::new();
        while let Some(idx) = cur {
            chain.push(idx);
            cur = model.nodes.get(idx).and_then(|n| n.parent);
            if chain.len() > 64 {
                break;
            }
        }
        for &idx in chain.iter().rev() {
            if let Some(n) = model.nodes.get(idx) {
                mat *= Mat4::from_scale_rotation_translation(n.rest_s, n.rest_r, n.rest_t);
            }
        }
        mat.transform_point3(Vec3::ZERO).y
    };

    let pelvis_y = model
        .humanoid_map
        .get(&BoneId::Pelvis)
        .map(|&ni| ((node_rest_y(ni) - model.min_y) / rest_h).clamp(0.30, 0.70));
    let knee_y = model
        .humanoid_map
        .get(&BoneId::ShinL)
        .or_else(|| model.humanoid_map.get(&BoneId::ShinR))
        .map(|&ni| ((node_rest_y(ni) - model.min_y) / rest_h).clamp(0.15, 0.48));

    match (knee_y, pelvis_y) {
        (Some(ky), Some(py)) if py > ky + 0.08 => {
            let lo = (ky + (py - ky) * 0.45).clamp(0.28, 0.60);
            let hi = (py - 0.02).clamp(lo + 0.05, 0.68);
            (lo, hi)
        }
        _ => (0.38, 0.50),
    }
}

/// Applies pose-driven anime cloth crease normals + tiny micro-relief on cloth primitives when joints bend,
/// plus subtle inertial billow strictly on the free lower tunic/skirt hem band.
pub(crate) fn apply_pose_driven_cloth_folds(
    mesh: &mut MeshData,
    cf: &ClothFoldState,
    rest_h: f32,
    hem_band: (f32, f32),
) {
    let h_inv = 1.0 / rest_h.max(0.5);
    let bounce_flare = (-cf.local_vel.y * 0.85).clamp(-1.0, 1.0);
    let sway_drag = (-cf.local_vel.x * 0.65).clamp(-1.0, 1.0);
    let (hem_lo, hem_hi) = hem_band;

    for v in &mut mesh.vertices {
        let p = Vec3::from_array(v.pos);
        let n = Vec3::from_array(v.normal);
        let hy = (p.y * h_inv).clamp(0.0, 1.0);
        let is_left = p.x >= 0.0;

        let kb = if is_left { cf.knee_l_bend } else { cf.knee_r_bend };
        let hb = if is_left { cf.hip_l_bend } else { cf.hip_r_bend };
        let knee_zone = ((hy - 0.16) / 0.06).clamp(0.0, 1.0) * ((0.45 - hy) / 0.06).clamp(0.0, 1.0);
        let knee_amt = (kb * 0.90 + hb * 0.35).clamp(0.0, 1.0) * knee_zone;

        let belt_guard = 1.0 - (((0.025 - (hy - 0.56).abs()) / 0.025).clamp(0.0, 1.0) * 0.85);
        let torso_zone = ((hy - 0.45) / 0.05).clamp(0.0, 1.0) * ((0.76 - hy) / 0.06).clamp(0.0, 1.0) * belt_guard;
        let torso_amt = (cf.waist_bend * 0.75 + 0.45 * (cf.hip_l_bend + cf.hip_r_bend) * 0.5 + 0.18).clamp(0.0, 1.0) * torso_zone;

        let eb = if is_left { cf.elbow_l_bend } else { cf.elbow_r_bend };
        let arm_zone = ((p.x.abs() - 0.14) / 0.05).clamp(0.0, 1.0) * ((hy - 0.55) / 0.05).clamp(0.0, 1.0);
        let arm_amt = eb * arm_zone;

        let mut crease_n_y = 0.0f32;
        let mut crease_n_x = 0.0f32;
        let mut relief_m = 0.0f32;

        if knee_amt > 0.02 {
            let ph = hy * 118.0 + p.x * 16.0;
            let wave = ph.sin() + 0.42 * (ph * 1.9 + 0.7).sin();
            crease_n_y += wave * 0.42 * knee_amt;
            crease_n_x += (ph * 0.8).cos() * 0.14 * knee_amt;
            relief_m += wave * 0.0014 * knee_amt;
        }
        if torso_amt > 0.02 {
            let ph = hy * 92.0 + p.x * 20.0 * if is_left { 1.0 } else { -1.0 };
            let wave = ph.sin() + 0.35 * (hy * 175.0 - p.x * 14.0).sin();
            crease_n_y += wave * 0.34 * torso_amt;
            crease_n_x += (ph * 0.7).cos() * 0.16 * torso_amt;
            relief_m += wave * 0.0011 * torso_amt;
        }
        if arm_amt > 0.02 {
            let ph = p.x * 78.0 + hy * 30.0;
            let wave = ph.sin();
            crease_n_x += wave * 0.35 * arm_amt;
            relief_m += wave * 0.0010 * arm_amt;
        }

        let hem_zone = ((hy - hem_lo) / 0.03).clamp(0.0, 1.0) * ((hem_hi - hy) / 0.04).clamp(0.0, 1.0);
        if hem_zone > 0.01 {
            let ripple = (p.x * 24.0 + cf.global_t * 5.2).sin() * 0.5 + 0.5;
            let outward = (0.0022 * bounce_flare + 0.0016 * ripple * (bounce_flare.abs() + sway_drag.abs())) * hem_zone;
            let horiz_n = Vec3::new(n.x, 0.0, n.z).normalize_or_zero();
            let sway_vec = Vec3::new(sway_drag * 0.0032 * hem_zone, 0.0, 0.0);
            let next_p = p + horiz_n * outward + sway_vec + n * relief_m;
            v.pos = next_p.to_array();
            crease_n_y += (bounce_flare * 0.18 + (ripple - 0.5) * 0.16) * hem_zone;
        } else if relief_m.abs() > 1e-6 {
            v.pos = (p + n * relief_m).to_array();
        }

        if crease_n_y.abs() > 1e-4 || crease_n_x.abs() > 1e-4 {
            let perturbed = (n + Vec3::new(crease_n_x, crease_n_y, 0.0)).normalize_or_zero();
            if perturbed.length_squared() > 1e-6 {
                v.normal = perturbed.to_array();
            }
        }
    }
}
