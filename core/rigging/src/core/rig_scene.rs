//! Complete Compositional Rig System (`rig_scene.rs`): Skeleton + Controls + Constraints + Skin Bindings.

use crate::core::constraints::{evaluate_rig_constraints, RigConstraint};
use crate::core::skeleton::{BoneWorldPose, RigSkeleton};
use crate::core::skinning::SkinBinding;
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
}
