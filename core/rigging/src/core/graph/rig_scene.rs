//! Complete Compositional Rig System (`rig_scene.rs`): Skeleton + Controls + Constraints + Skin Bindings.

use crate::core::clip::Clip;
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
    /// Full driver system instances (kernel parity K-RIG16).
    #[serde(default)]
    pub drivers: Vec<crate::core::drivers::driver_system::DriverInstance>,
    /// RBF/PSD corrective systems (kernel parity K-RIG16).
    #[serde(default)]
    pub rbf_systems: Vec<crate::core::drivers::driver_system::RbfSystem>,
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
        // Driver system (bone-channel targets affect the returned poses;
        // shape-key targets are evaluated on a bank clone for the preview).
        if !self.drivers.is_empty() || !self.rbf_systems.is_empty() {
            let mut banks_clone = self.shape_keys.clone();
            crate::core::drivers::driver_system::evaluate_driver_system(
                &mut eval_skel,
                &self.controls,
                &self.drivers,
                &mut banks_clone,
            )?;
            Self::evaluate_rbf_into(&eval_skel, &self.rbf_systems, &mut banks_clone)?;
        }
        eval_skel.evaluate_world_poses()
    }

    fn evaluate_rbf_into(
        skel: &RigSkeleton,
        systems: &[crate::core::drivers::driver_system::RbfSystem],
        banks: &mut BTreeMap<String, crate::shapekeys::ShapeKeyBank>,
    ) -> Result<(), String> {
        if systems.is_empty() {
            return Ok(());
        }
        let mut bone_names: Vec<String> = skel.bones.keys().cloned().collect();
        bone_names.sort();
        let desc = crate::core::drivers::driver_system::pose_descriptor(skel, &bone_names)?;
        for system in systems {
            for bank in banks.values_mut() {
                crate::core::drivers::driver_system::evaluate_rbf_system(system, &desc, bank)?;
            }
        }
        Ok(())
    }

    /// Evaluates the full driver system in place: bone-channel and
    /// custom-prop targets mutate the skeleton; shape-key targets write
    /// into `shape_keys` banks; RBF/PSD correctives blend afterwards.
    /// Returns the number of applied drivers.
    pub fn evaluate_drivers_in_place(&mut self) -> Result<usize, String> {
        let applied = crate::core::drivers::driver_system::evaluate_driver_system(
            &mut self.skeleton,
            &self.controls.clone(),
            &self.drivers.clone(),
            &mut self.shape_keys,
        )?;
        let skel_snapshot = self.skeleton.clone();
        Self::evaluate_rbf_into(&skel_snapshot, &self.rbf_systems.clone(), &mut self.shape_keys)?;
        Ok(applied)
    }

    /// Runs `lint` track hygiene & skin weight validation over this rig system.
    pub fn lint_hygiene(&self) -> crate::core::bridge::RigHygieneReport {
        crate::core::bridge::lint_rig_hygiene(self)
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

    /// Full FK->IK snap setup (recovered pole + per-bone stretch ratios).
    pub fn snap_ik_setup_from_fk(
        &self,
        tip_bone: &str,
        chain_len: usize,
    ) -> Result<crate::core::drivers::constraints::IkSnapSetup, String> {
        crate::core::drivers::constraints::snap_ik_setup_from_fk(
            &self.skeleton,
            tip_bone,
            chain_len,
        )
    }

    /// Bakes the evaluated constraint stack into bone channels (visual keying).
    pub fn bake_visual_keying(&mut self) -> Result<Vec<String>, String> {
        crate::core::drivers::constraints::bake_visual_keying(&mut self.skeleton, &self.constraints)
    }

    /// Captures a keep-transform dynamic parent switch for `bone`.
    pub fn compute_parent_switch(
        &self,
        bone: &str,
        targets: &[(String, f32)],
    ) -> Result<crate::core::drivers::constraints::ParentSwitch, String> {
        crate::core::drivers::constraints::compute_parent_switch(&self.skeleton, bone, targets)
    }

    /// Applies a captured parent switch at the given influence.
    pub fn apply_parent_switch(
        &mut self,
        switch: &crate::core::drivers::constraints::ParentSwitch,
        influence: f32,
    ) -> Result<(), String> {
        crate::core::drivers::constraints::apply_parent_switch(&mut self.skeleton, switch, influence)
    }

    /// Inserts twist bones along `bone` and redistributes `part_name`
    /// binding weights by projection bin (kernel parity K-RIG14).
    pub fn bake_twist_bones(
        &mut self,
        bone: &str,
        count: usize,
        part_name: &str,
        mesh: &geometry::core::PolyMesh,
    ) -> Result<Vec<String>, String> {
        let binding = self
            .bindings
            .get_mut(part_name)
            .ok_or_else(|| format!("[CHECK] bake_twist_bones: no binding for part '{part_name}'"))?;
        let slice = std::slice::from_mut(binding);
        crate::core::deform::skinning::bake_twist_bones_for_mesh(
            &mut self.skeleton,
            slice,
            mesh,
            bone,
            count,
        )
    }

    /// Distributes the limb bone's current twist across its twist bones
    /// (swing stays on the limb bone; see `distribute_twist_pose`).
    pub fn distribute_twist_pose(
        &mut self,
        bone: &str,
        twist_ids: &[String],
    ) -> Result<usize, String> {
        crate::core::deform::skinning::distribute_twist_pose(&mut self.skeleton, bone, twist_ids)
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

    /// Roadmap M08: retargets a whole `Clip` frame-by-frame from `src` onto this skeleton.
    ///
    /// Per clip time, link tracks (matched by link name) become source bone local poses and
    /// are retargeted with the same rest-frame semantics as [`Self::retarget_pose_from`]
    /// (world-space rotation deltas, translation scaled by bone-length ratio). Returns
    /// destination bone local poses per frame, aligned with `clip.times`. This system is
    /// not mutated.
    pub fn retarget_clip_from(
        &self,
        src: &RigSkeleton,
        clip: &Clip,
        bone_map: &BTreeMap<String, String>,
    ) -> Result<Vec<BTreeMap<String, (Vec3, Quat)>>, String> {
        if clip.times.is_empty() {
            return Err("[CHECK] Cannot retarget an empty clip".into());
        }
        let mut frames = Vec::with_capacity(clip.times.len());
        for &t in &clip.times {
            let mut src_poses: BTreeMap<String, (Vec3, Quat)> = BTreeMap::new();
            for src_bone in bone_map.keys() {
                let Some(track) = clip
                    .link_tracks
                    .iter()
                    .find(|tr| &tr.link_name == src_bone)
                else {
                    continue;
                };
                if let Some(sampled) = clip.sample_link_pose(track.link_id, t) {
                    let pos = Vec3::new(
                        sampled.pos.x as f32,
                        sampled.pos.y as f32,
                        sampled.pos.z as f32,
                    );
                    let rot = Quat::from_xyzw(
                        sampled.rot.x as f32,
                        sampled.rot.y as f32,
                        sampled.rot.z as f32,
                        sampled.rot.w as f32,
                    );
                    src_poses.insert(src_bone.clone(), (pos, rot));
                }
            }
            if src_poses.is_empty() {
                return Err(format!(
                    "[CHECK] Clip '{}' has no link tracks matching the retarget bone map at t={t}",
                    clip.name
                ));
            }
            let mut dst = self.clone();
            dst.retarget_pose_from(src, &src_poses, bone_map)?;
            let mut frame = BTreeMap::new();
            for dst_bone in bone_map.values() {
                if let Some(bone) = dst.skeleton.bones.get(dst_bone) {
                    frame.insert(dst_bone.clone(), (bone.local_pos, bone.local_rot));
                }
            }
            frames.push(frame);
        }
        Ok(frames)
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

    #[test]
    fn retarget_clip_scales_every_frame_by_bone_length_ratio() {
        use crate::core::math::{Quat as MathQuat, Vec3 as MathVec3};
        use crate::core::{Clip, LinkId, LinkTrack};

        // Source rig: root bone length 1 (head (0,0,0) -> tail (0,1,0) via RigBone::new semantics).
        let mut src_rig = RigSystem::new();
        src_rig
            .skeleton
            .add_bone(RigBone::new("root", None, Vec3::ZERO, Vec3::Y))
            .unwrap();

        // Clip with 3 frames; root local pos y grows 0.1 -> 0.2 -> 0.3.
        let mut clip = Clip::new("wave", 1.0, 2.0, false);
        assert_eq!(clip.times.len(), 3);
        clip.link_tracks.push(LinkTrack {
            link_id: LinkId(0),
            link_name: "root".into(),
            positions: vec![
                MathVec3::new(0.0, 0.1, 0.0),
                MathVec3::new(0.0, 0.2, 0.0),
                MathVec3::new(0.0, 0.3, 0.0),
            ],
            rotations: vec![MathQuat::IDENTITY; 3],
            scales: vec![MathVec3::ONE; 3],
        });

        // Destination rig: torso bone length 2 (twice the source).
        let mut tall = RigSystem::new();
        tall.skeleton
            .add_bone(RigBone::new("torso", None, Vec3::ZERO, Vec3::new(0.0, 2.0, 0.0)))
            .unwrap();
        let mut bmap = BTreeMap::new();
        bmap.insert("root".to_string(), "torso".to_string());

        let frames = tall
            .retarget_clip_from(&src_rig.skeleton, &clip, &bmap)
            .expect("clip retarget");
        assert_eq!(frames.len(), 3);
        for (i, expected_y) in [0.2f32, 0.4, 0.6].iter().enumerate() {
            let (pos, rot) = frames[i]["torso"];
            assert!(
                (pos.y - expected_y).abs() < 1e-3,
                "frame {i}: expected scaled y={expected_y}, got {}",
                pos.y
            );
            assert!(rot.angle_between(Quat::IDENTITY) < 1e-4);
        }

        // Empty clip and unmapped tracks are hard errors.
        let empty = Clip::new("empty", 1.0, 2.0, false);
        assert!(tall.retarget_clip_from(&src_rig.skeleton, &empty, &bmap).is_err());
    }
}
