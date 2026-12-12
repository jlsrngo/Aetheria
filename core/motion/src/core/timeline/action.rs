//! Reusable Action datablock (kernel K-MOT1, Blender `bAction` parity):
//! a named, slotted clip (`ActionClip` → `ActionSlot` → channel bags) that can
//! be driven by many NLA strips / entities / AnimData bindings without copying
//! keyframe data. Key times are seconds (consistent with the rest of
//! `core/motion`); `frame_range`/`fps` mirror Blender frame semantics via
//! [`ActionClip::frame_range_s`].
//!
//! Channel targets are deterministic Aetheria paths, e.g.
//! `"bone:HandR/loc.x"`, `"entity:hero/pos.y"`, `"shapekey:jawOpen"`,
//! `"mat:cloth/roughness"`, `"camera:fov"`, `"light:key/intensity"`.

use crate::core::interpolation::{interpolate_keyframes_scalar, normalize_keyframes, slerp_shortest_path, ScalarKeyframe};
use crate::core::overlay::{LayerStage, MotionLayer, RootMotionState};
use glam::Quat;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

fn default_fps() -> f32 {
    30.0
}

/// Marker flavour inside an action timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ActionMarkerKind {
    #[default]
    Event,
    Beat,
    WordSync,
    PoseTag,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionMarker {
    pub time_s: f32,
    pub name: String,
    #[serde(default)]
    pub kind: ActionMarkerKind,
}

/// Named channel group (Blender `bActionGroup`): poses/keys on these target
/// paths move together in editors and LLM summaries.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionGroup {
    pub name: String,
    #[serde(default)]
    pub channels: Vec<String>,
}

/// All tracks bound to one slot of an action.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionChannelBag {
    /// Scalar channels by target path.
    #[serde(default)]
    pub channels: BTreeMap<String, Vec<ScalarKeyframe>>,
    /// Bone rotation-offset tracks (quaternion keys by bone name).
    #[serde(default)]
    pub bone_rot_keys: BTreeMap<String, Vec<(f32, Quat)>>,
    /// Root-motion keys `(time_s, state)`.
    #[serde(default)]
    pub root_keys: Vec<(f32, RootMotionState)>,
}

/// Reusable, slotted action clip. Slot `""` resolves to slot `"default"` when
/// present, so single-character clips need only one implicit slot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionClip {
    pub id: String,
    pub name: String,
    /// `(first_frame, last_frame)` in Blender frame units at `fps`.
    pub frame_range: (f32, f32),
    #[serde(default = "default_fps")]
    pub fps: f32,
    #[serde(default)]
    pub groups: Vec<ActionGroup>,
    #[serde(default)]
    pub slots: BTreeMap<String, ActionChannelBag>,
    #[serde(default)]
    pub markers: Vec<ActionMarker>,
}

impl Default for ActionClip {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            frame_range: (0.0, 1.0),
            fps: default_fps(),
            groups: Vec::new(),
            slots: BTreeMap::new(),
            markers: Vec::new(),
        }
    }
}

impl ActionClip {
    pub fn new(id: impl Into<String>, name: impl Into<String>, fps: f32, frame_range: (f32, f32)) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            frame_range,
            fps,
            ..Default::default()
        }
    }

    pub fn frame_range_s(&self) -> (f32, f32) {
        let fps = if self.fps.is_finite() && self.fps > 0.0 { self.fps } else { 30.0 };
        (self.frame_range.0 / fps, self.frame_range.1 / fps)
    }

    pub fn duration_s(&self) -> f32 {
        let (a, b) = self.frame_range_s();
        (b - a).max(0.0)
    }

    pub fn slot_ids(&self) -> Vec<String> {
        self.slots.keys().cloned().collect()
    }

    pub fn get_slot(&self, slot_id: &str) -> Option<&ActionChannelBag> {
        if let Some(bag) = self.slots.get(slot_id) {
            return Some(bag);
        }
        if slot_id.is_empty() {
            return self.slots.get("default");
        }
        None
    }

    /// Inserts/replaces a scalar channel track in a slot, normalizing keys.
    pub fn set_channel(
        &mut self,
        slot_id: &str,
        target_path: &str,
        keys: Vec<ScalarKeyframe>,
    ) -> Result<(), String> {
        if target_path.trim().is_empty() {
            return Err("[CHECK] ActionClip channel target path is empty".into());
        }
        let normalized = normalize_keyframes(keys)?;
        let slot = if slot_id.is_empty() { "default" } else { slot_id };
        self.slots
            .entry(slot.to_string())
            .or_default()
            .channels
            .insert(target_path.to_string(), normalized);
        Ok(())
    }

    pub fn set_bone_rot_keys(
        &mut self,
        slot_id: &str,
        bone: &str,
        keys: Vec<(f32, Quat)>,
    ) -> Result<(), String> {
        if bone.trim().is_empty() {
            return Err("[CHECK] ActionClip bone rot track bone is empty".into());
        }
        let mut ks = keys;
        ks.sort_by(|a, b| a.0.total_cmp(&b.0));
        ks.dedup_by(|a, b| (a.0 - b.0).abs() <= 1e-6);
        if ks.iter().any(|(t, q)| !t.is_finite() || !q.is_finite()) {
            return Err("[CHECK] ActionClip bone rot keys contain NaN/Inf".into());
        }
        let slot = if slot_id.is_empty() { "default" } else { slot_id };
        self.slots
            .entry(slot.to_string())
            .or_default()
            .bone_rot_keys
            .insert(bone.to_string(), ks);
        Ok(())
    }

    /// Samples all scalar channels of a slot at `time_s` (seconds, action-local).
    pub fn sample_slot_channels(&self, slot_id: &str, time_s: f32) -> BTreeMap<String, f32> {
        let mut out = BTreeMap::new();
        let Some(bag) = self.get_slot(slot_id) else {
            return out;
        };
        for (path, keys) in &bag.channels {
            if !keys.is_empty() {
                let v = interpolate_keyframes_scalar(keys, time_s, 0.0);
                if v.is_finite() {
                    out.insert(path.clone(), v);
                }
            }
        }
        out
    }

    /// Samples a slot as a [`MotionLayer`] (channels + bone rot offsets + root)
    /// ready for the overlay/NLA blending pipeline.
    pub fn sample_slot_layer(&self, slot_id: &str, time_s: f32) -> Option<MotionLayer> {
        let bag = self.get_slot(slot_id)?;
        let mut layer = MotionLayer {
            id: format!("{}:{}", self.id, if slot_id.is_empty() { "default" } else { slot_id }),
            stage: LayerStage::Action,
            weight: 1.0,
            ..Default::default()
        };
        for (path, v) in self.sample_slot_channels(slot_id, time_s) {
            layer.channels.insert(path, v);
        }
        for (bone, keys) in &bag.bone_rot_keys {
            if keys.is_empty() {
                continue;
            }
            let q = sample_quat_keys(keys, time_s);
            layer.bone_rot_offsets.insert(bone.clone(), q);
        }
        if !bag.root_keys.is_empty() {
            layer.root_motion = Some(sample_root_keys(&bag.root_keys, time_s));
        }
        Some(layer)
    }

    /// Channel paths belonging to a named group (`""` = all paths in slot).
    pub fn group_channels(&self, group_name: &str) -> Vec<String> {
        if group_name.is_empty() {
            let mut all: Vec<String> = Vec::new();
            for bag in self.slots.values() {
                all.extend(bag.channels.keys().cloned());
            }
            all.sort();
            all.dedup();
            return all;
        }
        self.groups
            .iter()
            .find(|g| g.name == group_name)
            .map(|g| g.channels.clone())
            .unwrap_or_default()
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("[CHECK] ActionClip.id is required".into());
        }
        if !self.fps.is_finite() || self.fps <= 0.0 {
            return Err(format!("[CHECK] ActionClip '{}' fps must be finite and > 0 (got {})", self.id, self.fps));
        }
        if !self.frame_range.0.is_finite()
            || !self.frame_range.1.is_finite()
            || self.frame_range.1 <= self.frame_range.0
        {
            return Err(format!(
                "[CHECK] ActionClip '{}' frame_range must satisfy start < end (got {:?})",
                self.id, self.frame_range
            ));
        }
        for (slot_id, bag) in &self.slots {
            if slot_id.trim().is_empty() {
                return Err("[CHECK] ActionClip slot id must not be empty".into());
            }
            for (path, keys) in &bag.channels {
                if path.trim().is_empty() {
                    return Err(format!("[CHECK] ActionClip '{}' slot '{}' has an empty channel path", self.id, slot_id));
                }
                if keys.is_empty() {
                    return Err(format!("[CHECK] ActionClip '{}' channel '{}' has no keys", self.id, path));
                }
                if keys.iter().any(|k| !k.t.is_finite() || !k.value.is_finite()) {
                    return Err(format!("[CHECK] ActionClip '{}' channel '{}' has NaN/Inf keys", self.id, path));
                }
            }
        }
        for m in &self.markers {
            if !m.time_s.is_finite() {
                return Err(format!("[CHECK] ActionClip '{}' marker '{}' has non-finite time", self.id, m.name));
            }
        }
        Ok(())
    }
}

fn sample_quat_keys(keys: &[(f32, Quat)], t: f32) -> Quat {
    if keys.len() == 1 || t <= keys[0].0 {
        return keys[0].1;
    }
    let last = keys[keys.len() - 1];
    if t >= last.0 {
        return last.1;
    }
    let idx = keys.partition_point(|(kt, _)| *kt <= t).saturating_sub(1);
    let (t0, q0) = keys[idx];
    let (t1, q1) = keys[(idx + 1).min(keys.len() - 1)];
    let span = t1 - t0;
    if span <= 1e-6 {
        return q1;
    }
    let u = ((t - t0) / span).clamp(0.0, 1.0);
    slerp_shortest_path(q0, q1, u)
}

fn sample_root_keys(keys: &[(f32, RootMotionState)], t: f32) -> RootMotionState {
    if keys.len() == 1 || t <= keys[0].0 {
        return keys[0].1;
    }
    let last = keys[keys.len() - 1];
    if t >= last.0 {
        return last.1;
    }
    let idx = keys.partition_point(|(kt, _)| *kt <= t).saturating_sub(1);
    let (t0, a) = keys[idx];
    let (t1, b) = keys[(idx + 1).min(keys.len() - 1)];
    let span = t1 - t0;
    if span <= 1e-6 {
        return b;
    }
    let u = ((t - t0) / span).clamp(0.0, 1.0);
    RootMotionState {
        pos: a.pos.lerp(b.pos, u),
        yaw_rad: a.yaw_rad + (b.yaw_rad - a.yaw_rad) * u,
        velocity: a.velocity.lerp(b.velocity, u),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::interpolation::InterpMode;
    use glam::Quat;

    fn lin(t: f32, v: f32) -> ScalarKeyframe {
        let mut k = ScalarKeyframe::new(t, v);
        k.interpolation = Some(InterpMode::Linear);
        k
    }

    #[test]
    fn kmot1_two_slot_action_samples_independently() {
        let mut clip = ActionClip::new("fight", "Fight", 30.0, (0.0, 60.0));
        // Slot A (hero) punches; slot B (partner) blocks. Same keys shape,
        // different values: sampling must not cross-contaminate slots.
        clip.set_channel("", "bone:HandR/loc.x", vec![lin(0.0, 0.0), lin(1.0, 2.0)]).unwrap();
        clip.set_channel("partner", "bone:HandR/loc.x", vec![lin(0.0, 5.0), lin(1.0, 5.0)]).unwrap();
        clip.set_channel("", "mat:blade/emissive", vec![lin(0.0, 0.0), lin(2.0, 4.0)]).unwrap();
        clip.groups.push(ActionGroup {
            name: "Arm.R".into(),
            channels: vec!["bone:HandR/loc.x".into()],
        });
        clip.markers.push(ActionMarker {
            time_s: 1.0,
            name: "hit".into(),
            kind: ActionMarkerKind::Event,
        });
        clip.validate().unwrap();

        let hero = clip.sample_slot_channels("", 0.5);
        let partner = clip.sample_slot_channels("partner", 0.5);
        assert!((hero["bone:HandR/loc.x"] - 1.0).abs() < 1e-5);
        assert!((partner["bone:HandR/loc.x"] - 5.0).abs() < 1e-5);
        assert!((hero["mat:blade/emissive"] - 1.0).abs() < 1e-5);
        assert!(!partner.contains_key("mat:blade/emissive"));

        // Bone rot slerp midpoint is the half rotation.
        clip.set_bone_rot_keys(
            "",
            "HandR",
            vec![
                (0.0, Quat::IDENTITY),
                (1.0, Quat::from_rotation_z(std::f32::consts::FRAC_PI_2)),
            ],
        )
        .unwrap();
        let layer = clip.sample_slot_layer("", 0.5).unwrap();
        let expect = Quat::from_rotation_z(std::f32::consts::FRAC_PI_4);
        assert!(layer.bone_rot_offsets["HandR"].angle_between(expect) < 1e-4);

        // Frame range converts through fps.
        assert!((clip.frame_range_s().1 - 2.0).abs() < 1e-5);
        assert!((clip.duration_s() - 2.0).abs() < 1e-5);
        assert_eq!(clip.group_channels("Arm.R"), vec!["bone:HandR/loc.x".to_string()]);

        // Serde round-trip preserves slots (ScalarKeyframe now serializable).
        let json = serde_json::to_string(&clip).unwrap();
        let back: ActionClip = serde_json::from_str(&json).unwrap();
        assert_eq!(back, clip);

        // Validation rejects bad fps / empty range with [CHECK].
        let bad = ActionClip::new("x", "X", 0.0, (0.0, 1.0));
        assert!(bad.validate().unwrap_err().contains("[CHECK]"));
        let bad2 = ActionClip::new("x", "X", 30.0, (5.0, 5.0));
        assert!(bad2.validate().unwrap_err().contains("[CHECK]"));
    }
}
