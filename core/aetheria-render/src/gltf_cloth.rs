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
        "metal", "belt", "buckle", "plastic", "glass", "eye", "hair", "body", "skin", "face",
        "shoe",
    ];
    if excluded.iter().any(|k| m.contains(k)) {
        return false;
    }
    let generic_cloth = [
        "cloth", "shirt", "pant", "skirt", "coat", "dress", "tunic", "jacket", "hoodie", "uniform",
        "fabric", "tops", "bottoms", "sleeve",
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

/// Delegates pose-driven cloth crease relief & inertial hem-billow deformation to
/// `motion_core::apply_pose_driven_cloth_folds_to_buffers` so the renderer performs zero physics math.
pub(crate) fn apply_pose_driven_cloth_folds(
    mesh: &mut MeshData,
    cf: &ClothFoldState,
    rest_h: f32,
    hem_band: (f32, f32),
) {
    let mut positions: Vec<[f32; 3]> = mesh.vertices.iter().map(|v| v.pos).collect();
    let mut normals: Vec<[f32; 3]> = mesh.vertices.iter().map(|v| v.normal).collect();
    let params = motion_core::PoseClothFoldParams {
        knee_l_bend: cf.knee_l_bend,
        knee_r_bend: cf.knee_r_bend,
        hip_l_bend: cf.hip_l_bend,
        hip_r_bend: cf.hip_r_bend,
        elbow_l_bend: cf.elbow_l_bend,
        elbow_r_bend: cf.elbow_r_bend,
        waist_bend: cf.waist_bend,
        local_vel: cf.local_vel.to_array(),
        global_t: cf.global_t,
        rest_height_m: rest_h,
        hem_band,
    };
    motion_core::apply_pose_driven_cloth_folds_to_buffers(&mut positions, &mut normals, &params);
    for (v, (p, n)) in mesh
        .vertices
        .iter_mut()
        .zip(positions.into_iter().zip(normals))
    {
        v.pos = p;
        v.normal = n;
    }
}
