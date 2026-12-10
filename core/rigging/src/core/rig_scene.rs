//! Complete Compositional Rig System (`rig_scene.rs`): Skeleton + Controls + Constraints + Skin Bindings.

use crate::core::constraints::{
    evaluate_rig_constraints, snap_fk_to_ik, snap_ik_target_from_fk, RigConstraint,
};
use crate::core::skeleton::{BoneWorldPose, RigSkeleton};
use crate::core::skinning::{auto_tune_skin_gate, SkinAutoTuneReport, SkinBinding};
use geometry::core::PolyMesh;
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Self-contained arbitrary Rig System (analogous to `geometry::core::Scene` and `motion_core::SimulationWorld`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RigSystem {
    pub skeleton: RigSkeleton,
    pub controls: BTreeMap<String, f32>,
    pub constraints: Vec<RigConstraint>,
    pub bindings: BTreeMap<String, SkinBinding>,
    #[serde(default)]
    pub shape_keys: BTreeMap<String, crate::shapekeys::ShapeKeyBank>,
}

impl RigSystem {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_control(&mut self, name: impl Into<String>, value: f32) {
        self.controls.insert(name.into(), value);
    }

    /// Applies local `(pos, rot)` pose overrides onto matching bones (e.g. from `Motion` evaluation).
    /// Returns the sorted list of bone IDs that matched and were updated.
    pub fn apply_bone_poses(&mut self, poses: &BTreeMap<String, (Vec3, Quat)>) -> Vec<String> {
        let mut applied = Vec::new();
        for (id, (pos, rot)) in poses {
            if let Some(bone) = self.skeleton.bones.get_mut(id) {
                bone.local_pos = *pos;
                bone.local_rot = rot.normalize();
                applied.push(id.clone());
            }
        }
        applied
    }

    /// Resets all bone pose offsets back to rest (`Vec3::ZERO`, `Quat::IDENTITY`).
    pub fn reset_pose(&mut self) {
        for bone in self.skeleton.bones.values_mut() {
            bone.local_pos = Vec3::ZERO;
            bone.local_rot = Quat::IDENTITY;
        }
    }

    /// Evaluates drivers, constraints (AimAt, CopyRot, FABRIK IK), and joint limits non-destructively
    /// on a transient skeleton copy, returning world-space poses without accumulating mutations across calls.
    pub fn evaluate(&self) -> Result<BTreeMap<String, BoneWorldPose>, String> {
        let mut eval_skel = self.skeleton.clone();
        let _ = eval_skel.topo_order()?;
        evaluate_rig_constraints(&mut eval_skel, &self.controls, &self.constraints)?;
        eval_skel.evaluate_world_poses()
    }

    /// Runs `bonedry-lint` track hygiene & skin weight validation over this rig system.
    pub fn lint_hygiene(&self) -> crate::core::bonedry_bridge::RigHygieneReport {
        crate::core::bonedry_bridge::lint_rig_with_bonedry(self)
    }

    /// Evaluates pose-driven corrective shape keys on every attached `ShapeKeyBank`
    /// using the live bone local rotations.
    pub fn evaluate_shape_key_drivers(&mut self) {
        let rots: BTreeMap<String, Quat> = self
            .skeleton
            .bones
            .iter()
            .map(|(k, b)| (k.clone(), b.local_rot))
            .collect();
        for bank in self.shape_keys.values_mut() {
            bank.evaluate_pose_drivers(&rots);
        }
    }

    /// Seamless IK->FK Visual Keying Snap directly on `self.skeleton`.
    pub fn snap_fk_to_ik_in_place(&mut self) -> Result<Vec<String>, String> {
        snap_fk_to_ik(&mut self.skeleton, &self.constraints)
    }

    /// Seamless FK->IK target & pole query for switching a chain onto an IK constraint without pop.
    pub fn snap_ik_from_fk(
        &self,
        tip_bone: &str,
        chain_len: usize,
    ) -> Result<(Vec3, Option<Vec3>), String> {
        snap_ik_target_from_fk(&self.skeleton, tip_bone, chain_len)
    }

    /// Rest-frame invariant runtime pose retargeting from `src` onto `self.skeleton` via `bone_map`
    /// (`src_bone -> dst_bone`), scaling local translation deltas by matching bone length ratio.
    pub fn retarget_pose_from(
        &mut self,
        src: &RigSkeleton,
        src_poses: &BTreeMap<String, (Vec3, Quat)>,
        bone_map: &BTreeMap<String, String>,
    ) -> Result<Vec<String>, String> {
        let mut src_eval = src.clone();
        for (bid, (p, r)) in src_poses {
            if let Some(b) = src_eval.bones.get_mut(bid) {
                b.local_pos = *p;
                b.local_rot = r.normalize();
            }
        }
        let src_rest = src.evaluate_world_poses()?;
        let src_world = src_eval.evaluate_world_poses()?;
        let dst_rest = self.skeleton.evaluate_world_poses()?;

        let mut updated = Vec::new();
        let mut dst_order = self.skeleton.topo_order()?;
        for dst_id in dst_order.drain(..) {
            let Some((src_id, _)) = bone_map.iter().find(|(_, d)| *d == &dst_id) else {
                continue;
            };
            let (Some(sw), Some(sr), Some(dr)) =
                (src_world.get(src_id), src_rest.get(src_id), dst_rest.get(&dst_id))
            else {
                continue;
            };
            // World rotation delta applied to target rest orientation
            let q_delta_world = (sw.world_rot * sr.world_rot.inverse()).normalize();
            let dst_parent_world_rot = self.skeleton.bones[&dst_id]
                .parent
                .as_ref()
                .and_then(|pid| dst_rest.get(pid).map(|p| {
                    let cur_r = self.skeleton.bones.get(pid).map(|b| b.local_rot).unwrap_or(Quat::IDENTITY);
                    (p.world_rot * cur_r).normalize()
                }))
                .unwrap_or(Quat::IDENTITY);
            let target_world_rot = (q_delta_world * dr.world_rot).normalize();
            let dst_local_rot = (dst_parent_world_rot.inverse() * target_world_rot).normalize();

            let src_len = src.bones.get(src_id).map(|b| b.length()).unwrap_or(1.0).max(1e-4);
            let dst_len = self.skeleton.bones[&dst_id].length().max(1e-4);
            let ratio = dst_len / src_len;
            let src_local_pos = src_poses.get(src_id).map(|(p, _)| *p).unwrap_or(Vec3::ZERO);

            if let Some(dst_bone) = self.skeleton.bones.get_mut(&dst_id) {
                dst_bone.local_rot = dst_local_rot;
                dst_bone.local_pos = src_local_pos * ratio;
                updated.push(dst_id);
            }
        }
        Ok(updated)
    }

    /// Runs automatic post-bind skin quality evaluation + corrective weight smoothing on `part_name`.
    pub fn auto_tune_skin(
        &mut self,
        part_name: &str,
        mesh: &PolyMesh,
        strain_threshold: f64,
        max_passes: usize,
    ) -> Result<SkinAutoTuneReport, String> {
        let binding = self
            .bindings
            .get_mut(part_name)
            .ok_or_else(|| format!("auto_tune_skin: no skin binding for '{part_name}'"))?;
        auto_tune_skin_gate(mesh, &self.skeleton, binding, strain_threshold, max_passes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::constraints::DriverChannel;
    use crate::core::skeleton::RigBone;

    #[test]
    fn evaluate_is_idempotent_with_active_drivers() {
        let mut rig = RigSystem::new();
        rig.skeleton
            .add_bone(RigBone::new("root", None, Vec3::ZERO, Vec3::Y))
            .unwrap();
        rig.skeleton
            .add_bone(RigBone::new(
                "arm",
                Some("root".into()),
                Vec3::Y,
                Vec3::new(0.0, 2.0, 0.0),
            ))
            .unwrap();
        rig.set_control("lift", 1.0);
        rig.constraints.push(RigConstraint::Driver {
            bone: "arm".into(),
            channel: DriverChannel::RotZ,
            source_ctrl: "lift".into(),
            multiplier: 30.0,
            offset: 5.0,
        });

        let first = rig.evaluate().expect("first eval");
        for _ in 0..5 {
            let next = rig.evaluate().expect("repeat eval");
            assert!(
                (next["arm"].world_tail - first["arm"].world_tail).length() < 1e-6,
                "repeated evaluate() accumulated driver rotation: first={:?} next={:?}",
                first["arm"].world_tail,
                next["arm"].world_tail
            );
        }
    }

    #[test]
    fn apply_bone_poses_drives_subsequent_evaluate() {
        let mut rig = RigSystem::new();
        rig.skeleton
            .add_bone(RigBone::new("root", None, Vec3::ZERO, Vec3::Y))
            .unwrap();
        rig.skeleton
            .add_bone(RigBone::new(
                "child",
                Some("root".into()),
                Vec3::Y,
                Vec3::new(0.0, 2.0, 0.0),
            ))
            .unwrap();
        let mut poses = BTreeMap::new();
        poses.insert(
            "child".into(),
            (
                Vec3::new(0.1, 0.0, 0.0),
                Quat::from_rotation_z(0.5),
            ),
        );
        poses.insert("unrelated".into(), (Vec3::ONE, Quat::IDENTITY));
        let applied = rig.apply_bone_poses(&poses);
        assert_eq!(applied, vec!["child".to_string()]);
        let out = rig.evaluate().expect("eval after pose apply");
        assert!((out["child"].world_head.x - 0.1).abs() < 1e-5);
        assert!(out["child"].world_tail.x < 0.0);
    }

    #[test]
    fn constraints_space_switch_limits_ik_fk_snap_and_retarget_work() {
        let mut rig = RigSystem::new();
        rig.skeleton
            .add_bone(RigBone::new("root", None, Vec3::ZERO, Vec3::Y))
            .unwrap();
        rig.skeleton
            .add_bone(RigBone::new("hand", Some("root".into()), Vec3::Y, Vec3::new(0.0, 1.5, 0.0)))
            .unwrap();
        rig.skeleton
            .add_bone(RigBone::new("prop", None, Vec3::new(1.0, 1.0, 0.0), Vec3::new(1.0, 1.5, 0.0)))
            .unwrap();

        // ChildOf space switching + LimitRotation constraint
        rig.constraints.push(RigConstraint::ChildOf {
            name: "grab".into(),
            bone: "prop".into(),
            parent_space: "hand".into(),
            rest_offset_pos: Vec3::new(0.0, 0.2, 0.0),
            rest_offset_rot: Quat::IDENTITY,
            influence: 1.0,
        });
        rig.constraints.push(RigConstraint::LimitRotation {
            name: "clamp_root".into(),
            bone: "root".into(),
            min_deg: Vec3::splat(-30.0),
            max_deg: Vec3::splat(30.0),
            influence: 1.0,
        });
        rig.skeleton.bones.get_mut("root").unwrap().local_rot =
            Quat::from_rotation_z(80.0_f32.to_radians());

        let poses = rig.evaluate().expect("constraints evaluate");
        assert!(
            (poses["prop"].world_head - Vec3::new(-0.6, 1.0392, 0.0)).length() < 1e-3,
            "ChildOf space switch must follow clamped 30 deg rotated hand: {:?}",
            poses["prop"].world_head
        );

        let snapped = rig.snap_fk_to_ik_in_place().expect("ik->fk snap");
        assert!(!snapped.is_empty());
        let (_, _, _) = (
            rig.snap_ik_from_fk("hand", 2).expect("fk->ik snap"),
            crate::shapekeys::ARKIT_STANDARD_KEYS.len(),
            crate::shapekeys::VISEME_PHONEME_KEYS.len(),
        );

        // Retarget onto taller skeleton
        let mut tall = RigSystem::new();
        tall.skeleton
            .add_bone(RigBone::new("torso", None, Vec3::ZERO, Vec3::new(0.0, 2.0, 0.0)))
            .unwrap();
        let mut src_poses = BTreeMap::new();
        src_poses.insert(
            "root".to_string(),
            (Vec3::new(0.0, 0.2, 0.0), Quat::from_rotation_z(0.35)),
        );
        let mut bmap = BTreeMap::new();
        bmap.insert("root".to_string(), "torso".to_string());
        let updated = tall.retarget_pose_from(&rig.skeleton, &src_poses, &bmap).expect("retarget");
        assert_eq!(updated, vec!["torso".to_string()]);
        assert!((tall.skeleton.bones["torso"].local_pos.y - 0.4).abs() < 1e-4);
    }
}
