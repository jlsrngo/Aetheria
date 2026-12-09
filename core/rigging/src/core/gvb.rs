//! Geodesic Voxel Binding (GVB), Optimized Centers of Rotation (CoR) Skinning, and
//! Skin-Collapse Pinch Diagnostics (`gvb.rs`).
//!
//! Single-authority delegation over vendored `bonedry-bind` (`wrong-nebula/bonedry`, MIT,
//! commit `a2cc208`):
//! - Dionne & de Lasa (2013/2014) Geodesic Voxel Binding -> `crate::bonedry_bind::bind_geodesic_voxel`
//! - Le & Hodgins (SIGGRAPH 2016) Optimized Centers of Rotation (triangle-adjacency BFS) ->
//!   `crate::bonedry_bind::compute_cor_centers` & `crate::bonedry_bind::deform_cor`
//! - Triangle-area skin collapse diagnostic (`detect_skin_collapse`)

use crate::core::bonedry_bridge::forma_poly_to_bonedry_mesh;
use crate::core::skeleton::{BoneWorldPose, RigSkeleton};
use crate::core::skinning::{SkinBinding, VertexWeights};
use crate::bonedry_bind::{
    bind_geodesic_voxel as bd_bind_gvb, compute_cor_centers as bd_compute_cor_centers,
    deform_cor as bd_deform_cor, deform_lbs as bd_deform_lbs, skin_quality as bd_skin_quality,
    GvbConfig, SkinPoseConfig, SkinQualityReport,
};
use crate::bonedry_core::{
    DeformMode, LinkId, Quat as BQuat, RigGraph, SkinnedMesh, Transform as BTransform,
    Vec3 as BVec3,
};
use geometry::core::PolyMesh;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

#[inline]
fn to_bvec3(v: Vec3) -> BVec3 {
    BVec3::new(v.x as f64, v.y as f64, v.z as f64)
}

#[inline]
fn from_bvec3(v: BVec3) -> Vec3 {
    Vec3::new(v.x as f32, v.y as f32, v.z as f32)
}

fn build_bonedry_skinned_mesh(
    mesh: &PolyMesh,
    binding: &SkinBinding,
    cor_centers: Option<&[Vec3]>,
) -> SkinnedMesh {
    let tri = Arc::new(forma_poly_to_bonedry_mesh(mesh, &binding.part_name));
    let n_bones = binding.bone_names.len();
    let joint_links: Vec<LinkId> = (0..n_bones).map(LinkId).collect();
    let inverse_bind_transforms = vec![BTransform::IDENTITY; n_bones];
    let mut joints = Vec::with_capacity(binding.vertex_weights.len());
    let mut weights = Vec::with_capacity(binding.vertex_weights.len());
    for vw in &binding.vertex_weights {
        joints.push([
            vw.bones[0].min(u16::MAX as usize) as u16,
            vw.bones[1].min(u16::MAX as usize) as u16,
            vw.bones[2].min(u16::MAX as usize) as u16,
            vw.bones[3].min(u16::MAX as usize) as u16,
        ]);
        weights.push(vw.weights);
    }
    SkinnedMesh {
        name: binding.part_name.clone(),
        mesh: tri,
        rest_world: BTransform::IDENTITY,
        joint_links,
        inverse_bind_transforms,
        joints,
        weights,
        cor_centers: cor_centers.map(|cs| cs.iter().copied().map(to_bvec3).collect()),
        deform_mode: DeformMode::Cor,
    }
}

/// Dionne & de Lasa (2013/2014) Geodesic Voxel Binding on any arbitrary `geometry::core::PolyMesh`,
/// delegated directly to `crate::bonedry_bind::bind_geodesic_voxel`.
///
/// Propagates geodesic distance *only through solid interior & boundary voxels* (never jumping
/// across empty air gaps between close limbs/fingers/skirts), eliminating Euclidean cross-bleed.
pub fn bind_forma_mesh_geodesic_voxel(
    part_name: impl Into<String>,
    mesh: &PolyMesh,
    skel: &RigSkeleton,
    allowed_bones: Option<&[String]>,
    grid_res: usize,
    falloff_power: f32,
) -> Result<SkinBinding, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("bind_geodesic_voxel: empty PolyMesh".into());
    }
    let bone_names: Vec<String> = match allowed_bones {
        Some(list) if !list.is_empty() => {
            for b in list {
                if !skel.bones.contains_key(b) {
                    return Err(format!("bind_geodesic_voxel: bone '{b}' not found"));
                }
            }
            list.to_vec()
        }
        _ => skel.topo_order()?,
    };
    if bone_names.is_empty() {
        return Err("bind_geodesic_voxel: skeleton has no bones".into());
    }

    let part = part_name.into();
    let tri = Arc::new(forma_poly_to_bonedry_mesh(mesh, &part));
    let mut graph = RigGraph::new(&part);
    let mut name_to_link: BTreeMap<String, LinkId> = BTreeMap::new();
    let mut joint_links = Vec::with_capacity(bone_names.len());
    for bname in &bone_names {
        let bone = &skel.bones[bname];
        let parent_id = bone
            .parent
            .as_ref()
            .and_then(|p| name_to_link.get(p).copied());
        let lid = graph.add_bone_world(
            bname.clone(),
            parent_id,
            to_bvec3(bone.head),
            to_bvec3(bone.tail),
            None,
        );
        name_to_link.insert(bname.clone(), lid);
        joint_links.push(lid);
    }

    // Map caller falloff_power (typically 2.0..4.0) to BoneDry stiffness alpha in [0.0, 1.0].
    let stiffness = (((falloff_power as f64) - 2.0) / 1.0).clamp(0.0, 1.0);
    let cfg = GvbConfig {
        resolution: grid_res.clamp(12, 160),
        stiffness,
        compute_cor: false,
        deform_mode: DeformMode::Cor,
    };

    let (skinned, _cache) =
        bd_bind_gvb(&graph, tri, BTransform::IDENTITY, &joint_links, &cfg)?;

    let mut vertex_weights = Vec::with_capacity(skinned.joints.len());
    for (js, ws) in skinned.joints.iter().zip(skinned.weights.iter()) {
        let mut bones = [
            js[0] as usize,
            js[1] as usize,
            js[2] as usize,
            js[3] as usize,
        ];
        let mut weights = *ws;
        // Prune faint cross-shell/noise bleed (< 2.5%, standard glTF skinning cleanup)
        // and renormalize partition of unity.
        for k in 1..4 {
            if weights[k] < 0.025 {
                weights[k] = 0.0;
                bones[k] = bones[0];
            }
        }
        let sum: f32 = weights.iter().sum();
        if sum > 1e-6 {
            for w in &mut weights {
                *w /= sum;
            }
        } else {
            weights = [1.0, 0.0, 0.0, 0.0];
        }
        vertex_weights.push(VertexWeights { bones, weights });
    }

    Ok(SkinBinding {
        part_name: part,
        bone_names,
        vertex_weights,
    })
}

/// Precomputes Le & Hodgins (SIGGRAPH 2016) area-weighted optimal Centers of Rotation `p*_i`
/// per vertex by delegating directly to `crate::bonedry_bind::compute_cor_centers` (triangle-adjacency BFS).
pub fn compute_cor_centers(mesh: &PolyMesh, binding: &SkinBinding, _sigma: f32) -> Vec<Vec3> {
    if mesh.verts.is_empty() || binding.vertex_weights.len() != mesh.verts.len() {
        return Vec::new();
    }
    let skinned = build_bonedry_skinned_mesh(mesh, binding, None);
    bd_compute_cor_centers(&skinned)
        .into_iter()
        .map(from_bvec3)
        .collect()
}

/// Evaluates Le & Hodgins (2016) Optimized Centers of Rotation (CoR) Skinning on a Forma `PolyMesh`
/// by delegating directly to `crate::bonedry_bind::deform_cor`.
/// Eliminates both LBS candy-wrapper collapse and DQS joint bulging.
pub fn evaluate_cor_skinning(
    mesh: &PolyMesh,
    poses: &BTreeMap<String, BoneWorldPose>,
    binding: &SkinBinding,
    cor_centers: &[Vec3],
) -> Result<Vec<Vec3>, String> {
    if binding.vertex_weights.len() != mesh.verts.len() || cor_centers.len() != mesh.verts.len() {
        return Err("CoR skinning: vertex count mismatch with binding/centers".into());
    }
    let mut bone_world_tfs = Vec::with_capacity(binding.bone_names.len());
    for id in &binding.bone_names {
        let pose = poses
            .get(id)
            .ok_or_else(|| format!("CoR skinning: missing pose for bone '{id}'"))?;
        let (_s, rot, trans) = pose.skin_mat.to_scale_rotation_translation();
        let q = rot.normalize();
        bone_world_tfs.push(BTransform::from_pos_rot(
            to_bvec3(trans),
            BQuat::from_xyzw(q.x as f64, q.y as f64, q.z as f64, q.w as f64),
        ));
    }

    let skinned = build_bonedry_skinned_mesh(mesh, binding, Some(cor_centers));
    Ok(bd_deform_cor(&skinned, &bone_world_tfs)
        .into_iter()
        .map(from_bvec3)
        .collect())
}

/// Evaluates Linear Blend Skinning (LBS) on a Forma `PolyMesh` by delegating directly to
/// `crate::bonedry_bind::deform_lbs` (single-authority BoneDry LBS kernel).
pub(crate) fn evaluate_lbs_skinning_bonedry(
    mesh: &PolyMesh,
    poses: &BTreeMap<String, BoneWorldPose>,
    binding: &SkinBinding,
) -> Result<Vec<Vec3>, String> {
    if binding.vertex_weights.len() != mesh.verts.len() {
        return Err("LBS skinning: vertex count mismatch with SkinBinding".into());
    }
    let mut bone_world_tfs = Vec::with_capacity(binding.bone_names.len());
    for id in &binding.bone_names {
        let pose = poses
            .get(id)
            .ok_or_else(|| format!("LBS skinning: missing pose for bone '{id}'"))?;
        let (_s, rot, trans) = pose.skin_mat.to_scale_rotation_translation();
        let q = rot.normalize();
        bone_world_tfs.push(BTransform::from_pos_rot(
            to_bvec3(trans),
            BQuat::from_xyzw(q.x as f64, q.y as f64, q.z as f64, q.w as f64),
        ));
    }
    let skinned = build_bonedry_skinned_mesh(mesh, binding, None);
    Ok(bd_deform_lbs(&skinned, &bone_world_tfs)
        .into_iter()
        .map(from_bvec3)
        .collect())
}

/// Evaluates objective LBS skinning quality metrics (fragility, stretch/normal variance, ARAP
/// membrane energy, Jacobian sigma-ratio) via `crate::bonedry_bind::skin_quality`.
pub fn evaluate_forma_skin_quality(
    part_name: &str,
    mesh: &PolyMesh,
    skel: &RigSkeleton,
    binding: &SkinBinding,
    cfg: &SkinPoseConfig,
) -> Result<SkinQualityReport, String> {
    if mesh.verts.is_empty() || mesh.faces.is_empty() {
        return Err("evaluate_forma_skin_quality: empty PolyMesh".into());
    }
    if binding.vertex_weights.len() != mesh.verts.len() {
        return Err("evaluate_forma_skin_quality: vertex count mismatch with SkinBinding".into());
    }
    if binding.bone_names.is_empty() {
        return Err("evaluate_forma_skin_quality: empty bone list".into());
    }
    let topo = skel.topo_order()?;
    let mut graph = RigGraph::new(part_name);
    let mut name_to_link: BTreeMap<String, LinkId> = BTreeMap::new();
    for bname in &topo {
        let bone = &skel.bones[bname];
        let parent_id = bone
            .parent
            .as_ref()
            .and_then(|p| name_to_link.get(p).copied());
        let lid = graph.add_bone_world(
            bname.clone(),
            parent_id,
            to_bvec3(bone.head),
            to_bvec3(bone.tail),
            None,
        );
        name_to_link.insert(bname.clone(), lid);
    }

    let mut joint_links = Vec::with_capacity(binding.bone_names.len());
    let mut inverse_bind_transforms = Vec::with_capacity(binding.bone_names.len());
    for bname in &binding.bone_names {
        let lid = *name_to_link
            .get(bname)
            .ok_or_else(|| format!("evaluate_forma_skin_quality: missing bone '{bname}'"))?;
        joint_links.push(lid);
        inverse_bind_transforms.push(graph.links[lid.0].rest_world.inverse_rigid());
    }

    let tri = Arc::new(forma_poly_to_bonedry_mesh(mesh, part_name));
    let mut joints = Vec::with_capacity(binding.vertex_weights.len());
    let mut weights = Vec::with_capacity(binding.vertex_weights.len());
    for vw in &binding.vertex_weights {
        joints.push([
            vw.bones[0].min(u16::MAX as usize) as u16,
            vw.bones[1].min(u16::MAX as usize) as u16,
            vw.bones[2].min(u16::MAX as usize) as u16,
            vw.bones[3].min(u16::MAX as usize) as u16,
        ]);
        weights.push(vw.weights);
    }
    let skinned = SkinnedMesh {
        name: part_name.to_string(),
        mesh: tri,
        rest_world: BTransform::IDENTITY,
        joint_links,
        inverse_bind_transforms,
        joints,
        weights,
        cor_centers: None,
        deform_mode: DeformMode::Lbs,
    };
    Ok(bd_skin_quality(&graph, &skinned, cfg))
}

/// Diagnostic report from [`detect_skin_collapse`] checking triangle-area pinch / candy-wrapper collapse.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinCollapseReport {
    pub total_triangles: usize,
    pub collapsed_triangles: usize,
    pub min_area_ratio: f32,
    pub passed: bool,
}

/// Detects severe triangle-area collapse (`deformed_area / rest_area < min_area_ratio`)
/// caused by candy-wrapper twist or bad weights (matching BoneDry `organic.rs::SKIN_COLLAPSE`).
pub fn detect_skin_collapse(
    rest_mesh: &PolyMesh,
    deformed_verts: &[Vec3],
    min_area_ratio_threshold: f32,
) -> SkinCollapseReport {
    let mut total_triangles = 0usize;
    let mut collapsed_triangles = 0usize;
    let mut min_area_ratio = f32::INFINITY;

    for fi in 0..rest_mesh.faces.len() {
        for [ia, ib, ic] in rest_mesh.triangulate_face(fi) {
            let ra = Vec3::new(
                rest_mesh.verts[ia].x as f32,
                rest_mesh.verts[ia].y as f32,
                rest_mesh.verts[ia].z as f32,
            );
            let rb = Vec3::new(
                rest_mesh.verts[ib].x as f32,
                rest_mesh.verts[ib].y as f32,
                rest_mesh.verts[ib].z as f32,
            );
            let rc = Vec3::new(
                rest_mesh.verts[ic].x as f32,
                rest_mesh.verts[ic].y as f32,
                rest_mesh.verts[ic].z as f32,
            );
            let rest_area = 0.5 * (rb - ra).cross(rc - ra).length();
            if rest_area <= 1e-8 {
                continue;
            }
            total_triangles += 1;
            let da = deformed_verts[ia];
            let db = deformed_verts[ib];
            let dc = deformed_verts[ic];
            let def_area = 0.5 * (db - da).cross(dc - da).length();
            let ratio = def_area / rest_area;
            if ratio < min_area_ratio {
                min_area_ratio = ratio;
            }
            if ratio < min_area_ratio_threshold {
                collapsed_triangles += 1;
            }
        }
    }
    if !min_area_ratio.is_finite() {
        min_area_ratio = 1.0;
    }
    SkinCollapseReport {
        total_triangles,
        collapsed_triangles,
        min_area_ratio,
        passed: collapsed_triangles == 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::skeleton::RigBone;
    use crate::core::skinning::{evaluate_dqs_skinning, evaluate_lbs_skinning};
    use geometry::core::math::Vec3 as FVec3;
    use geometry::core::primitives::make_cylinder;
    use glam::Quat;

    #[test]
    fn geodesic_voxel_binding_eliminates_cross_limb_bleed() {
        let mut leg_l = make_cylinder(0.08, 0.8, 12, 1);
        leg_l.translate(FVec3::new(-0.14, 0.0, 0.4));
        let mut leg_r = make_cylinder(0.08, 0.8, 12, 2);
        leg_r.translate(FVec3::new(0.14, 0.0, 0.4));
        let base_n = leg_l.verts.len();
        let mut combined = leg_l.clone();
        for &v in &leg_r.verts {
            combined.add_vert(v);
        }
        for f in &leg_r.faces {
            let fv: Vec<usize> = f.verts.iter().map(|&i| i + base_n).collect();
            combined.add_face(fv.as_slice(), 2, None);
        }

        let mut skel = RigSkeleton::new();
        skel.add_bone(RigBone::new(
            "leg_l",
            None,
            Vec3::new(-0.14, 0.0, 0.05),
            Vec3::new(-0.14, 0.0, 0.75),
        ))
        .unwrap();
        skel.add_bone(RigBone::new(
            "leg_r",
            None,
            Vec3::new(0.14, 0.0, 0.05),
            Vec3::new(0.14, 0.0, 0.75),
        ))
        .unwrap();

        let binding = bind_forma_mesh_geodesic_voxel("legs", &combined, &skel, None, 24, 3.0)
            .expect("GVB bind");
        let idx_l = binding
            .bone_names
            .iter()
            .position(|n| n == "leg_l")
            .unwrap();
        for vi in 0..base_n {
            let vw = binding.vertex_weights[vi];
            assert_eq!(vw.bones[0], idx_l);
            assert!(
                vw.weights[0] > 0.99,
                "expected zero cross-limb bleed on left leg vertex {vi}, got {:?}",
                vw
            );
        }
    }

    #[test]
    fn cor_skinning_preserves_volume_under_160_deg_twist() {
        let mut cyl = make_cylinder(0.12, 1.0, 16, 1);
        cyl.translate(FVec3::new(0.0, 0.0, 0.5));
        let mut skel = RigSkeleton::new();
        skel.add_bone(RigBone::new(
            "b0",
            None,
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 0.5),
        ))
        .unwrap();
        skel.add_bone(RigBone::new(
            "b1",
            Some("b0".to_string()),
            Vec3::new(0.0, 0.0, 0.5),
            Vec3::new(0.0, 0.0, 1.0),
        ))
        .unwrap();

        let binding = bind_forma_mesh_geodesic_voxel("arm", &cyl, &skel, None, 24, 2.5).unwrap();
        let centers = compute_cor_centers(&cyl, &binding, 0.15);

        skel.bones.get_mut("b1").unwrap().local_rot = Quat::from_rotation_z(160.0f32.to_radians());
        let poses = skel.evaluate_world_poses().unwrap();

        let lbs = evaluate_lbs_skinning(&cyl, &poses, &binding).unwrap();
        let dqs = evaluate_dqs_skinning(&cyl, &skel, &poses, &binding).unwrap();
        let cor = evaluate_cor_skinning(&cyl, &poses, &binding, &centers).unwrap();

        let rep_lbs = detect_skin_collapse(&cyl, &lbs, 0.25);
        let rep_dqs = detect_skin_collapse(&cyl, &dqs, 0.25);
        let rep_cor = detect_skin_collapse(&cyl, &cor, 0.25);
        assert!(rep_cor.min_area_ratio >= rep_lbs.min_area_ratio);
        assert!(rep_cor.min_area_ratio > 0.35, "CoR collapsed: {rep_cor:?}");
        assert!(rep_dqs.min_area_ratio > 0.35, "DQS collapsed: {rep_dqs:?}");
    }
}
