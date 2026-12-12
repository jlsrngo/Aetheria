//! Per-entity animation data & unified evaluation context (kernel K-MOT2,
//! Blender `AnimData` parity): one owner per entity holding its active
//! (slotted) action, NLA stack, tweak action, channel overrides, and scene
//! drivers — evaluated in a single deterministic pass by
//! [`evaluate_anim_data`].
//!
//! Evaluation order: active action (Replace) → NLA stack (bottom → top, its
//! own blend modes) → tweak action (Add, bone-rot offsets only) → channel
//! overrides → drivers (whose context is augmented with the resulting pose
//! channels, so drivers can read animated values and write any target).

use crate::core::action::ActionClip;
use crate::core::interpolation::ScalarKeyframe;
use crate::core::timeline::driver_eval::{evaluate_all_drivers, SceneDriverSpec, SceneEvalContext};
use glam::Quat;
use crate::core::overlay::{
    blend_layer_into, evaluate_nla_stack, EvaluatedCharacterPose, NlaBlendMode, NlaStack,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Unified per-entity animation binding (Blender `AnimData`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AnimData {
    /// Active action id (resolved in the caller's action registry).
    pub active_action: Option<String>,
    /// Slot of the active action (`""` = default slot).
    pub slot_id: String,
    /// NLA track stack (bottom → top).
    pub nla: NlaStack,
    /// Tweak-mode action: evaluated additively on bone rotations over the
    /// stack, non-destructively (the underlying actions are untouched).
    pub tweak_action: Option<String>,
    pub tweak_slot: String,
    /// AnimOverride channel values: applied last to the pose channels, so
    /// viewport tweaks that were never keyframed are not lost on scrub.
    pub overrides: BTreeMap<String, f32>,
    /// Scene drivers owned by this entity.
    pub drivers: Vec<SceneDriverSpec>,
}

impl AnimData {
    pub fn validate(&self, actions: &BTreeMap<String, ActionClip>) -> Result<(), String> {
        self.nla.validate()?;
        for (label, id) in [
            ("activeAction", &self.active_action),
            ("tweakAction", &self.tweak_action),
        ] {
            if let Some(aid) = id {
                if !actions.contains_key(aid) {
                    return Err(format!("[CHECK] AnimData {label} '{}' not in action registry", aid));
                }
            }
        }
        for (ch, v) in &self.overrides {
            if ch.trim().is_empty() || !v.is_finite() {
                return Err(format!("[CHECK] AnimData override '{}' must have a path and finite value", ch));
            }
        }
        for d in &self.drivers {
            if d.target.trim().is_empty() {
                return Err("[CHECK] AnimData driver target is empty".into());
            }
        }
        Ok(())
    }
}

/// Result of one AnimData evaluation pass.
#[derive(Debug, Clone, Default)]
pub struct AnimEvalOutput {
    pub pose: EvaluatedCharacterPose,
    /// Driver outputs by target path (after pose-augmented context build).
    pub drivers: BTreeMap<String, f64>,
}

/// Evaluates an entity's AnimData at `time_s`.
///
/// `ctx` supplies driver variable sources; pose channels produced here are
/// merged into the driver context under their channel paths before drivers
/// run. Missing action ids yield an empty contribution (validation via
/// [`AnimData::validate`] is the strict gate; evaluation stays total so scene
/// scrubbing never hard-fails on a dangling reference).
pub fn evaluate_anim_data(
    anim: &AnimData,
    actions: &BTreeMap<String, ActionClip>,
    ctx: &SceneEvalContext,
    time_s: f32,
) -> Result<AnimEvalOutput, String> {
    let mut pose = EvaluatedCharacterPose::default();
    let mut has_root = false;

    if let Some(aid) = &anim.active_action {
        if let Some(clip) = actions.get(aid) {
            if let Some(layer) = clip.sample_slot_layer(&anim.slot_id, time_s) {
                blend_layer_into(&mut pose, &mut has_root, &layer, NlaBlendMode::Replace, 1.0, &None, &None);
            }
        }
    }

    // NLA stack: evaluate wholesale then merge channel/bone maps over the
    // active-action base (stack internal blending already resolved).
    let nla_pose = evaluate_nla_stack(&anim.nla, actions, time_s);
    for (ch, v) in &nla_pose.channels {
        pose.channels.insert(ch.clone(), *v);
    }
    for (bone, q) in &nla_pose.bone_rot_offsets {
        pose.bone_rot_offsets.insert(bone.clone(), *q);
    }
    if nla_pose.root.pos.length_squared() > 0.0
        || nla_pose.root.velocity.length_squared() > 0.0
        || nla_pose.root.yaw_rad.abs() > 0.0
    {
        pose.root = nla_pose.root;
        has_root = true;
    }
    for id in nla_pose.active_layers {
        if !pose.active_layers.contains(&id) {
            pose.active_layers.push(id);
        }
    }

    // Tweak mode: additive bone rotations only (channels untouched).
    if let Some(tid) = &anim.tweak_action {
        if let Some(clip) = actions.get(tid) {
            if let Some(layer) = clip.sample_slot_layer(&anim.tweak_slot, time_s) {
                for (bone, q) in &layer.bone_rot_offsets {
                    let cur = *pose.bone_rot_offsets.get(bone).unwrap_or(&glam::Quat::IDENTITY);
                    pose.bone_rot_offsets
                        .insert(bone.clone(), (cur * *q).normalize());
                }
            }
        }
    }
    let _ = has_root;

    for (ch, v) in &anim.overrides {
        pose.channels.insert(ch.clone(), *v);
    }

    // Drivers with pose-augmented context.
    let mut dctx = ctx.clone();
    dctx.time_s = time_s as f64;
    for (ch, v) in &pose.channels {
        dctx.values.insert(ch.clone(), *v as f64);
    }
    let drivers = evaluate_all_drivers(&anim.drivers, &dctx)?;
    Ok(AnimEvalOutput { pose, drivers })
}

/// Bake Physics → Action (K-MOT12): converts dense simulated series (bone
/// rotation tracks and scalar channels, e.g. Jolt/XPBD/IK samples) into a
/// clean editable [`ActionClip`], greedily keeping only samples where the
/// rotation moved by more than `rot_tol_rad` or the channel by more than
/// `value_tol` since the last kept sample (endpoints always kept). The result
/// tracks the simulation within tolerance and can be re-edited or exported.
pub fn bake_physics_to_action(
    id: impl Into<String>,
    name: impl Into<String>,
    fps: f32,
    bone_rot_series: &BTreeMap<String, Vec<(f32, Quat)>>,
    channel_series: &BTreeMap<String, Vec<(f32, f32)>>,
    rot_tol_rad: f32,
    value_tol: f32,
) -> Result<ActionClip, String> {
    if !fps.is_finite() || fps <= 0.0 {
        return Err("[CHECK] bake_physics_to_action fps must be finite and > 0".into());
    }
    let mut all_times: Vec<f32> = Vec::new();
    for series in bone_rot_series.values() {
        all_times.extend(series.iter().map(|(t, _)| *t));
    }
    for series in channel_series.values() {
        all_times.extend(series.iter().map(|(t, _)| *t));
    }
    let (t0, t1) = match (all_times.iter().cloned().fold(f32::INFINITY, f32::min), all_times.iter().cloned().fold(f32::NEG_INFINITY, f32::max)) {
        (a, b) if a.is_finite() && b.is_finite() && b > a => (a, b),
        _ => return Err("[CHECK] bake_physics_to_action requires at least two distinct sample times".into()),
    };
    let mut clip = ActionClip::new(id, name, fps, (t0 * fps, t1 * fps));
    let rot_tol = if rot_tol_rad.is_finite() { rot_tol_rad.max(0.0) } else { 0.0 };
    let val_tol = if value_tol.is_finite() { value_tol.max(0.0) } else { 0.0 };
    for (bone, series) in bone_rot_series {
        if series.is_empty() {
            continue;
        }
        let mut kept: Vec<(f32, Quat)> = Vec::new();
        for (i, &(t, q)) in series.iter().enumerate() {
            let keep = i == 0
                || i + 1 == series.len()
                || kept
                    .last()
                    .map(|&(_, lq)| lq.angle_between(q) > rot_tol)
                    .unwrap_or(true);
            if keep {
                kept.push((t, q));
            }
        }
        clip.set_bone_rot_keys("", bone, kept)?;
    }
    for (path, series) in channel_series {
        if series.is_empty() {
            continue;
        }
        let mut kept: Vec<crate::core::interpolation::ScalarKeyframe> = Vec::new();
        for (i, &(t, v)) in series.iter().enumerate() {
            let keep = i == 0
                || i + 1 == series.len()
                || kept.last().map(|k| (v - k.value).abs() > val_tol).unwrap_or(true);
            if keep {
                kept.push(ScalarKeyframe::new(t, v));
            }
        }
        clip.set_channel("", path, kept)?;
    }
    clip.validate()?;
    Ok(clip)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::interpolation::{InterpMode, ScalarKeyframe};
    use glam::Quat;

    fn lin(t: f32, v: f32) -> ScalarKeyframe {
        let mut k = ScalarKeyframe::new(t, v);
        k.interpolation = Some(InterpMode::Linear);
        k
    }

    #[test]
    fn kmot2_anim_data_evaluates_action_nla_tweak_override_driver_in_order() {
        let mut walk = ActionClip::new("walk", "Walk", 30.0, (0.0, 60.0));
        walk.set_channel("", "legL", vec![lin(0.0, 0.0), lin(2.0, 10.0)]).unwrap();
        walk.set_bone_rot_keys("", "thigh_l", vec![(0.0, Quat::IDENTITY)]).unwrap();
        let mut wave = ActionClip::new("wave", "Wave", 30.0, (0.0, 30.0));
        wave.set_channel("", "armR", vec![lin(0.0, 7.0)]).unwrap();
        wave.set_bone_rot_keys("", "thigh_l", vec![(0.0, Quat::from_rotation_x(0.5))]).unwrap();
        let mut actions = BTreeMap::new();
        actions.insert("walk".into(), walk);
        actions.insert("wave".into(), wave);

        let mut anim = AnimData {
            active_action: Some("walk".into()),
            ..Default::default()
        };
        anim.nla.tracks.push(crate::core::overlay::NlaTrack {
            name: "upper".into(),
            strips: vec![crate::core::overlay::NlaStrip::clip("w", "wave", 0.0, 1.0, 0.0, 1.0)],
            ..Default::default()
        });
        anim.tweak_action = Some("wave".into());
        anim.overrides.insert("headYaw".into(), 33.0);
        anim.drivers.push(crate::core::timeline::driver_eval::SceneDriverSpec {
            target: "mat:blade/emissive".into(),
            kind: crate::core::timeline::driver_eval::DriverKind::Scripted { expression: "legL * 0.1".into() },
            variables: vec![crate::core::timeline::driver_eval::DriverVarBinding {
                name: "legL".into(),
                source: crate::core::timeline::driver_eval::DriverVarSource::Property("legL".into()),
            }],
            rest_value: 0.0,
            influence: 1.0,
        });
        anim.validate(&actions).unwrap();

        let ctx = SceneEvalContext::default();
        let out = evaluate_anim_data(&anim, &actions, &ctx, 1.0).unwrap();
        // legL from active walk at t=1 -> 5; armR from NLA wave -> 7.
        assert!((out.pose.channels["legL"] - 5.0).abs() < 1e-4);
        assert!((out.pose.channels["armR"] - 7.0).abs() < 1e-4);
        // Override wins.
        assert!((out.pose.channels["headYaw"] - 33.0).abs() < 1e-4);
        // Tweak rotates thigh_l by wave offset (NLA already set it to 0.5 rad X;
        // tweak multiplies another 0.5 -> ~1.0 rad total about X).
        let q = out.pose.bone_rot_offsets["thigh_l"];
        let expect = Quat::from_rotation_x(1.0);
        assert!(q.angle_between(expect) < 1e-3, "thigh={q:?}");
        // Driver read the animated legL channel (5 * 0.1).
        assert!((out.drivers["mat:blade/emissive"] - 0.5).abs() < 1e-9);

        // Dangling action id fails validation but evaluation stays total.
        let dangling = AnimData {
            active_action: Some("ghost".into()),
            ..Default::default()
        };
        assert!(dangling.validate(&actions).unwrap_err().contains("[CHECK]"));
        let out2 = evaluate_anim_data(&dangling, &actions, &ctx, 0.0).unwrap();
        assert!(out2.pose.channels.is_empty());
    }

    #[test]
    fn kmot12_bake_physics_to_action_simplifies_within_tolerance() {
        // Dense 60fps series: bone rotates 0 -> 90deg over 1s; channel sines.
        let mut rot_series: BTreeMap<String, Vec<(f32, Quat)>> = BTreeMap::new();
        let mut samples = Vec::new();
        for i in 0..=60 {
            let u = i as f32 / 60.0;
            samples.push((u, Quat::from_rotation_z(u * std::f32::consts::FRAC_PI_2)));
        }
        rot_series.insert("HandR".into(), samples);
        let mut ch_series: BTreeMap<String, Vec<(f32, f32)>> = BTreeMap::new();
        ch_series.insert(
            "tail_swing".into(),
            (0..=60).map(|i| { let t = i as f32 / 60.0; (t, (t * 6.2831).sin()) }).collect(),
        );
        let clip = bake_physics_to_action(
            "sim_bake", "Sim Bake", 60.0,
            &rot_series, &ch_series,
            0.18, // ~10 degrees
            0.15,
        )
        .unwrap();
        clip.validate().unwrap();
        let bag = clip.get_slot("").unwrap();
        let kept_rot = &bag.bone_rot_keys["HandR"];
        assert!(kept_rot.len() <= 11, "kept rot keys={}", kept_rot.len());
        assert!(kept_rot.first().unwrap().1.angle_between(Quat::IDENTITY) < 1e-6);
        let last_q = kept_rot.last().unwrap().1;
        let last_angle = last_q.angle_between(Quat::from_rotation_z(std::f32::consts::FRAC_PI_2));
        assert!(last_angle < 1e-3, "last kept t={} angle_diff={last_angle} kept={}", kept_rot.last().unwrap().0, kept_rot.len());
        let kept_ch = &bag.channels["tail_swing"];
        assert!(kept_ch.len() < 61, "kept channel keys={}", kept_ch.len());
        // Reconstructed channel tracks the sine within a loose bound.
        let layer = clip.sample_slot_layer("", 0.25).unwrap();
        let expect = (0.25f32 * 6.2831).sin();
        assert!((layer.channels["tail_swing"] - expect).abs() < 0.35, "v={} expect={expect}", layer.channels["tail_swing"]);
        assert!(bake_physics_to_action("x", "X", 0.0, &rot_series, &ch_series, 0.1, 0.1).is_err());
    }
}
