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
    /// Explicit per-part skinning mode (`Lbs`, `Dqs`, `DqsScaled`, `Cor`, kernel K-RIG9).
    #[serde(default)]
    pub part_deform_modes: BTreeMap<String, crate::core::skinning::DeformStackKind>,
    /// Multi-modifier sequential deform stacks per bound mesh part.
    #[serde(default)]
    pub part_deform_stacks: BTreeMap<String, Vec<crate::core::skinning::DeformStackEntry>>,
    /// Per-part vertex-group mask weights (`part -> group_name -> per-vertex 0..1`).
    #[serde(default)]
    pub part_vertex_masks: BTreeMap<String, BTreeMap<String, Vec<f32>>>,
    /// Full metadata-preserving constraint stack entries (`RIG-03`: enabled/influence/space/constinv).
    #[serde(default)]
    pub constraint_entries: Vec<crate::core::drivers::constraints_stack::RigConstraintEntry>,
    /// Authored pose library attached to this rig (`RIG-08`).
    #[serde(default)]
    pub pose_library: crate::core::graph::pose_library::PoseLibrary,
}

/// Whether a constraint kind is evaluated by the sequential stack pass
/// (everything except the legacy phased kinds).
fn is_stack_evaluated_kind(c: &crate::core::drivers::constraints::RigConstraint) -> bool {
    use crate::core::drivers::constraints::RigConstraint as C;
    matches!(
        c,
        C::CopyLocation { .. }
            | C::CopyScale { .. }
            | C::CopyRotation { .. }
            | C::DampedTrack { .. }
            | C::LockedTrack { .. }
            | C::TrackTo { .. }
            | C::LimitScale { .. }
            | C::LimitDistance { .. }
            | C::Floor { .. }
            | C::StretchTo { .. }
            | C::MaintainVolume { .. }
            | C::FollowPath { .. }
            | C::ClampTo { .. }
            | C::Shrinkwrap { .. }
            | C::Pivot { .. }
            | C::Action { .. }
            | C::Armature { .. }
            | C::SplineIk { .. }
    )
}

fn constraint_kind_name(c: &crate::core::drivers::constraints::RigConstraint) -> String {
    use crate::core::drivers::constraints::RigConstraint as C;
    match c {
        C::IkChain { name, .. }
        | C::AimAt { name, .. }
        | C::CopyRot { name, .. }
        | C::CopyTransforms { name, .. }
        | C::LimitRotation { name, .. }
        | C::LimitLocation { name, .. }
        | C::ChildOf { name, .. }
        | C::CopyLocation { name, .. }
        | C::CopyScale { name, .. }
        | C::CopyRotation { name, .. }
        | C::DampedTrack { name, .. }
        | C::LockedTrack { name, .. }
        | C::TrackTo { name, .. }
        | C::LimitScale { name, .. }
        | C::LimitDistance { name, .. }
        | C::Floor { name, .. }
        | C::StretchTo { name, .. }
        | C::MaintainVolume { name, .. }
        | C::FollowPath { name, .. }
        | C::ClampTo { name, .. }
        | C::Shrinkwrap { name, .. }
        | C::Pivot { name, .. }
        | C::Action { name, .. }
        | C::Armature { name, .. }
        | C::SplineIk { name, .. } => name.clone(),
        C::Driver { .. } => "driver".to_string(),
    }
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

    /// Evaluates drivers, constraints (AimAt, CopyRot, FABRIK IK, stack entries), and joint limits
    /// non-destructively on a transient skeleton copy, returning world-space poses.
    pub fn evaluate(&self) -> Result<BTreeMap<String, BoneWorldPose>, String> {
        self.evaluate_with_shape_keys().map(|(poses, _)| poses)
    }

    /// Evaluates constraints, driver system, and RBF correctives, returning BOTH world-space poses
    /// AND the resulting shape-key banks (`RIG-03` & `RIG-04` wiring for `UnifiedScene`).
    pub fn evaluate_with_shape_keys(
        &self,
    ) -> Result<
        (
            BTreeMap<String, BoneWorldPose>,
            BTreeMap<String, crate::shapekeys::ShapeKeyBank>,
        ),
        String,
    > {
        let mut eval_skel = self.skeleton.clone();
        let _ = eval_skel.topo_order()?;
        evaluate_rig_constraints(&mut eval_skel, &self.controls, &self.constraints)?;
        // Stack-evaluated constraint kinds (K-RIG4+) apply after the legacy
        // phased pass, preserving order and explicit `constraint_entries` metadata (RIG-03).
        {
            let mut new_entries: Vec<crate::core::drivers::constraints_stack::RigConstraintEntry> =
                self.constraints
                    .iter()
                    .filter(|c| is_stack_evaluated_kind(c))
                    .cloned()
                    .map(|k| {
                        crate::core::drivers::constraints_stack::RigConstraintEntry::new(
                            constraint_kind_name(&k),
                            k,
                        )
                    })
                    .collect();
            new_entries.extend(self.constraint_entries.iter().cloned());
            if !new_entries.is_empty() {
                crate::core::drivers::constraints_stack::evaluate_rig_constraint_entries(
                    &mut eval_skel,
                    &self.controls,
                    &new_entries,
                )?;
            }
        }
        let mut banks_out = self.shape_keys.clone();
        if !self.drivers.is_empty() || !self.rbf_systems.is_empty() {
            crate::core::drivers::driver_system::evaluate_driver_system(
                &mut eval_skel,
                &self.controls,
                &self.drivers,
                &mut banks_out,
            )?;
            Self::evaluate_rbf_into(&eval_skel, &self.rbf_systems, &mut banks_out)?;
        }
        let poses = eval_skel.evaluate_world_poses()?;
        Ok((poses, banks_out))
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

    /// Proportion-aware retarget (kernel parity K-RIG22): like
    /// `retarget_pose_from` but transfers rotation through freshly
    /// evaluated parent world rotations (correct propagation along the
    /// destination chain), scales local translations by per-bone length
    /// ratios, and optionally transfers bone scale channels. Root
    /// translation additionally scales by the mapped root pairs' length
    /// ratio when `scale_root_translation` is set.
    pub fn retarget_pose_full(
        &mut self,
        src: &RigSkeleton,
        src_poses: &BTreeMap<String, (Vec3, Quat)>,
        bone_map: &BTreeMap<String, String>,
        transfer_scale: bool,
        scale_root_translation: bool,
    ) -> Result<Vec<String>, String> {
        let mut src_eval = src.clone();
        for (bid, (p, r)) in src_poses {
            if let Some(b) = src_eval.bones.get_mut(bid) {
                b.local_pos = *p;
                b.set_local_rotation(*r);
            }
        }
        let src_rest = src.evaluate_world_poses()?;
        let src_world = src_eval.evaluate_world_poses()?;
        let dst_rest = self.skeleton.evaluate_world_poses()?;
        // Root-pair length ratio for whole-body translation scaling.
        let root_ratio = {
            let mut ratio = 1.0f32;
            for (s, d) in bone_map.iter() {
                let s_root = src.bones.get(s).is_some_and(|b| b.parent.is_none());
                let d_root = self.skeleton.bones.get(d).is_some_and(|b| b.parent.is_none());
                if s_root && d_root {
                    let sl = src.bones[s].length().max(1e-4);
                    let dl = self.skeleton.bones[d].length().max(1e-4);
                    ratio = dl / sl;
                    break;
                }
            }
            ratio
        };

        let mut updated = Vec::new();
        let dst_order = self.skeleton.topo_order()?;
        for dst_id in dst_order {
            let Some(src_id) = bone_map
                .iter()
                .find(|(_, d)| *d == &dst_id)
                .map(|(s, _)| s.clone())
            else {
                continue;
            };
            let (Some(sw), Some(sr), Some(dr)) = (
                src_world.get(&src_id),
                src_rest.get(&src_id),
                dst_rest.get(&dst_id),
            ) else {
                continue;
            };
            // Fresh destination poses reflect already-retargeted parents.
            let dst_now = self.skeleton.evaluate_world_poses()?;
            let q_delta_world = (sw.world_rot * sr.world_rot.inverse()).normalize();
            let parent_wr = self.skeleton.bones[&dst_id]
                .parent
                .as_ref()
                .and_then(|pid| dst_now.get(pid))
                .map(|p| p.world_rot)
                .unwrap_or(Quat::IDENTITY);
            let target_world_rot = (q_delta_world * dr.world_rot).normalize();
            let dst_local_rot = (parent_wr.inverse() * target_world_rot).normalize();
            let src_len = src.bones.get(&src_id).map(|b| b.length()).unwrap_or(1.0).max(1e-4);
            let dst_len = self.skeleton.bones[&dst_id].length().max(1e-4);
            let ratio = dst_len / src_len;
            let is_root = self.skeleton.bones[&dst_id].parent.is_none();
            let scale_factor = if is_root && scale_root_translation {
                root_ratio
            } else {
                ratio
            };
            let src_local_pos = src_poses.get(&src_id).map(|(p, _)| *p).unwrap_or(Vec3::ZERO);
            let src_scale = src.bones.get(&src_id).map(|b| b.scale).unwrap_or(Vec3::ONE);
            if let Some(dst_bone) = self.skeleton.bones.get_mut(&dst_id) {
                dst_bone.set_local_rotation(dst_local_rot);
                dst_bone.local_pos = src_local_pos * scale_factor;
                if transfer_scale {
                    dst_bone.scale = src_scale;
                }
                updated.push(dst_id);
            }
        }
        Ok(updated)
    }

    /// Foot locking (kernel parity K-RIG22): pins `foot_bone`'s head and
    /// orientation to the target plant pose by solving the leg chain
    /// (from `chain_root` to the foot) with the IK solver, then aligning
    /// the foot bone's world rotation about its own head. Returns the
    /// final foot-head error vector (target − actual).
    pub fn lock_foot(
        &mut self,
        foot_bone: &str,
        chain_root: &str,
        target_head: Vec3,
        target_rot: Quat,
    ) -> Result<Vec3, String> {
        // Walk foot -> chain_root to count the chain.
        let mut chain_len = 0usize;
        let mut cur = Some(foot_bone.to_string());
        let mut found_root = false;
        while let Some(id) = cur {
            chain_len += 1;
            if id == chain_root {
                found_root = true;
                break;
            }
            cur = self.skeleton.bones.get(&id).and_then(|b| b.parent.clone());
            if chain_len > 512 {
                break;
            }
        }
        if !found_root {
            return Err(format!(
                "[CHECK] lock_foot: '{chain_root}' is not an ancestor of '{foot_bone}'"
            ));
        }
        crate::core::drivers::constraints::solve_ik_chain(
            &mut self.skeleton,
            foot_bone,
            chain_len,
            target_head,
            None,
            1.0,
            &crate::core::drivers::constraints::IkChainParams {
                pole_angle_rad: 0.0,
                use_tail: false,
                rot_weight: 1.0,
                solver: crate::core::drivers::constraints::IkSolverKind::Fabrik,
                target_bone: None,
            },
        )?;
        // Align foot orientation about its own head (position-invariant).
        let poses = self.skeleton.evaluate_world_poses()?;
        let parent_wr = self.skeleton.bones[foot_bone]
            .parent
            .as_ref()
            .and_then(|p| poses.get(p))
            .map(|p| p.world_rot)
            .unwrap_or(Quat::IDENTITY);
        let desired_local = (parent_wr.inverse() * target_rot).normalize();
        if let Some(b) = self.skeleton.bones.get_mut(foot_bone) {
            b.set_local_rotation(desired_local);
        }
        let after = self.skeleton.evaluate_world_poses()?;
        Ok(target_head - after[foot_bone].world_head)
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
    fn retarget_full_transfers_rotation_scale_and_proportions() {
        // Source: hips->spine unit bones; destination twice as tall.
        let mut src = RigSystem::new();
        src.skeleton
            .add_bone(RigBone::new("hips", None, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0)))
            .unwrap();
        src.skeleton
            .add_bone(RigBone::new("spine", Some("hips".into()), Vec3::Y, Vec3::new(0.0, 2.0, 0.0)))
            .unwrap();
        src.skeleton.bones.get_mut("spine").unwrap().scale = Vec3::new(1.5, 1.0, 1.0);

        let mut dst = RigSystem::new();
        dst.skeleton
            .add_bone(RigBone::new("pelvis", None, Vec3::ZERO, Vec3::new(0.0, 2.0, 0.0)))
            .unwrap();
        dst.skeleton
            .add_bone(RigBone::new("chest", Some("pelvis".into()), Vec3::new(0.0, 2.0, 0.0), Vec3::new(0.0, 4.0, 0.0)))
            .unwrap();

        let mut src_poses = BTreeMap::new();
        src_poses.insert(
            "hips".to_string(),
            (Vec3::new(0.0, 0.1, 0.0), Quat::IDENTITY),
        );
        src_poses.insert(
            "spine".to_string(),
            (Vec3::new(0.2, 0.0, 0.0), Quat::from_rotation_z(90f32.to_radians())),
        );
        let map: BTreeMap<String, String> = [
            ("hips".to_string(), "pelvis".to_string()),
            ("spine".to_string(), "chest".to_string()),
        ]
        .into_iter()
        .collect();
        let updated = dst
            .retarget_pose_full(&src.skeleton, &src_poses, &map, true, true)
            .unwrap();
        assert_eq!(updated.len(), 2);
        // Root translation scaled by height ratio (2x): 0.1 -> 0.2.
        assert!((dst.skeleton.bones["pelvis"].local_pos.y - 0.2).abs() < 1e-5);
        // Spine local translation scaled by bone ratio (2x): 0.2 -> 0.4.
        assert!((dst.skeleton.bones["chest"].local_pos.x - 0.4).abs() < 1e-5);
        // Rotation transferred (world delta over dest rest = RotZ90 local here).
        let (ex, ey, ez) = dst.skeleton.bones["chest"].local_rotation().to_euler(glam::EulerRot::XYZ);
        assert!((ez.to_degrees() - 90.0).abs() < 1e-3, "chest rz {ez} ex={ex} ey={ey}");
        // Scale transferred.
        assert_eq!(dst.skeleton.bones["chest"].scale, Vec3::new(1.5, 1.0, 1.0));
    }

    #[test]
    fn foot_lock_plants_foot_while_body_moves() {
        let mut rig = RigSystem::new();
        rig.skeleton
            .add_bone(RigBone::new("pelvis", None, Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 0.9)))
            .unwrap();
        rig.skeleton
            .add_bone(RigBone::new("thigh", Some("pelvis".into()), Vec3::new(0.0, 0.0, 0.9), Vec3::new(0.0, 0.0, 0.5)))
            .unwrap();
        rig.skeleton
            .add_bone(RigBone::new("shin", Some("thigh".into()), Vec3::new(0.0, 0.0, 0.5), Vec3::new(0.0, 0.0, 0.1)))
            .unwrap();
        rig.skeleton
            .add_bone(RigBone::new("foot", Some("shin".into()), Vec3::new(0.0, 0.0, 0.1), Vec3::new(0.0, 0.15, 0.05)))
            .unwrap();
        let plant = Vec3::new(0.0, 0.0, 0.1);
        // Body shifts sideways; foot follows (unlocked).
        rig.skeleton.bones.get_mut("pelvis").unwrap().local_pos.x = 0.3;
        let err = rig.lock_foot("foot", "pelvis", plant, Quat::IDENTITY).unwrap();
        assert!(err.length() < 0.06, "foot planted, err {err:?}");
        let poses = rig.skeleton.evaluate_world_poses().unwrap();
        assert!((poses["foot"].world_head - plant).length() < 0.06, "foot head {:?}", poses["foot"].world_head);
        let ang = 2.0 * poses["foot"].world_rot.w.clamp(-1.0, 1.0).acos();
        assert!(ang < 0.1, "foot orientation restored: {ang}");
        // Ancestor validation.
        assert!(rig.lock_foot("foot", "thigh", plant, Quat::IDENTITY).is_ok());
        assert!(rig.lock_foot("pelvis", "foot", plant, Quat::IDENTITY).is_err());
    }

    #[test]
    fn motion_paths_trajectory_tangents_resample() {
        use crate::core::graph::skeleton::{
            bone_head_trajectory, motion_path_tangents, resample_path_uniform,
        };
        let mut frames = Vec::new();
        for i in 0..3 {
            let mut s = RigSkeleton::new();
            let mut b = RigBone::new(
                "tip",
                None,
                Vec3::new(i as f32, (i * i) as f32 * 0.5, 0.0),
                Vec3::new(i as f32, (i * i) as f32 * 0.5 + 1.0, 0.0),
            );
            b.local_pos = Vec3::ZERO;
            s.add_bone(b).unwrap();
            frames.push(s);
        }
        let pts = bone_head_trajectory(&frames, "tip").unwrap();
        assert_eq!(pts.len(), 3);
        assert_eq!(pts[2], Vec3::new(2.0, 2.0, 0.0));
        let tangents = motion_path_tangents(&pts);
        // Middle tangent = direction (2,0)->(0,2) normalized: (2,2)/|..|.
        let expect = Vec3::new(2.0, 2.0, 0.0).normalize();
        assert!((tangents[1] - expect).length() < 1e-5, "tangent {:?}", tangents[1]);
        let resampled = resample_path_uniform(&pts, 1.0);
        assert_eq!(resampled.first(), pts.first());
        assert_eq!(resampled.last(), pts.last());
        assert!(resampled.len() >= 4, "resampled points {}", resampled.len());
        assert!(bone_head_trajectory(&frames, "nope").is_err());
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

    #[test]
    fn rig03_rig04_constraint_entries_and_driver_shapekey_evaluation() {
        use crate::core::drivers::constraints_stack::{ConstraintSpace, RigConstraintEntry};
        use crate::core::drivers::driver_system::{
            DriverCombination, DriverInstance, DriverSpace, DriverTarget, DriverVariable,
            DrvChannel,
        };
        use crate::shapekeys::{ShapeKeyBank, ShapeKeyDelta};

        let mut rig = RigSystem::new();
        rig.skeleton
            .add_bone(RigBone::new("driver_b", None, Vec3::ZERO, Vec3::Y))
            .unwrap();
        rig.skeleton
            .add_bone(RigBone::new("target_b", None, Vec3::ZERO, Vec3::Y))
            .unwrap();
        rig.skeleton
            .add_bone(RigBone::new("driven_b", None, Vec3::ZERO, Vec3::Y))
            .unwrap();
        rig.skeleton.bones.get_mut("target_b").unwrap().local_pos = Vec3::new(0.0, 4.0, 0.0);
        rig.skeleton.bones.get_mut("driver_b").unwrap().local_pos = Vec3::new(0.6, 0.0, 0.0);

        let mut half_entry = RigConstraintEntry::new(
            "copy_half",
            RigConstraint::CopyLocation {
                name: "copy_half".into(),
                bone: "driven_b".into(),
                source: "target_b".into(),
                use_x: true,
                use_y: true,
                use_z: true,
                invert_x: false,
                invert_y: false,
                invert_z: false,
                offset: Vec3::ZERO,
                influence: 1.0,
            },
        );
        half_entry.influence = 0.5;
        half_entry.owner_space = ConstraintSpace::Local;
        half_entry.target_space = ConstraintSpace::Local;
        let mut disabled_entry = RigConstraintEntry::new(
            "disabled_copy",
            RigConstraint::CopyLocation {
                name: "disabled_copy".into(),
                bone: "driven_b".into(),
                source: "target_b".into(),
                use_x: true,
                use_y: true,
                use_z: true,
                invert_x: false,
                invert_y: false,
                invert_z: false,
                offset: Vec3::ZERO,
                influence: 1.0,
            },
        );
        disabled_entry.enabled = false;
        rig.constraint_entries = vec![half_entry, disabled_entry];

        let mut bank = ShapeKeyBank::new();
        bank.insert_target("smile", vec![ShapeKeyDelta { vertex_index: 0, offset: [0.0, 0.2, 0.0] }]);
        rig.shape_keys.insert("head".into(), bank);
        rig.drivers.push(DriverInstance {
            name: "smile_drv".into(),
            variables: vec![DriverVariable::TransformChannel {
                bone: "driver_b".into(),
                channel: DrvChannel::PosX,
                space: DriverSpace::Pose,
            }],
            combination: DriverCombination::Single,
            scale: 1.0,
            offset: 0.0,
            expression: None,
            target: DriverTarget::ShapeKey {
                part: "head".into(),
                key: "smile".into(),
            },
        });

        let (poses, banks) = rig.evaluate_with_shape_keys().expect("evaluate_with_shape_keys");
        assert!(
            (poses["driven_b"].world_head.y - 2.0).abs() < 1e-3,
            "constraint entry influence=0.5 must place driven_b at y=2.0, got {:?}",
            poses["driven_b"].world_head
        );
        let w = banks["head"].targets["smile"].weight;
        assert!((w - 0.6).abs() < 1e-4, "driver must drive shape-key weight to 0.6, got {w}");
    }
}
