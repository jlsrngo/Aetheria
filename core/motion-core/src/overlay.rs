//! Fase 2D — Deterministic Character Overlay & Layer Blending Pipeline (`aetheria-motion`).
//!
//! Enforces explicit stage ordering (`Base -> Locomotion -> Action -> Overlay -> Ik -> Manual -> SecondarySpring`),
//! weight-based `Override` & `Additive` blending, per-bone/channel conflict priority,
//! and strict separation of `RootMotionState` from `BodyPoseState`.

use crate::interpolation::slerp_shortest_path;
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[repr(u8)]
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum LayerStage {
    #[default]
    Base = 0,
    Locomotion = 1,
    Action = 2,
    Overlay = 3,
    Ik = 4,
    Manual = 5,
    SecondarySpring = 6,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    Override,
    Additive,
}

impl Default for BlendMode {
    fn default() -> Self {
        Self::Override
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RootMotionState {
    pub pos: Vec3,
    pub yaw_rad: f32,
    pub velocity: Vec3,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionLayer {
    pub id: String,
    pub stage: LayerStage,
    #[serde(default)]
    pub priority: i32,
    #[serde(default = "default_one")]
    pub weight: f32,
    #[serde(default)]
    pub blend_mode: BlendMode,
    #[serde(default)]
    pub root_motion: Option<RootMotionState>,
    #[serde(default)]
    pub channels: HashMap<String, f32>,
    #[serde(default)]
    pub bone_rot_offsets: HashMap<String, Quat>,
    #[serde(default)]
    pub channel_mask: Option<HashSet<String>>,
    #[serde(default)]
    pub bone_mask: Option<HashSet<String>>,
}

fn default_one() -> f32 {
    1.0
}

#[derive(Debug, Clone, Default)]
pub struct EvaluatedCharacterPose {
    pub root: RootMotionState,
    pub channels: HashMap<String, f32>,
    pub bone_rot_offsets: HashMap<String, Quat>,
    pub active_layers: Vec<String>,
}

fn lerp_angle_shortest(a: f32, b: f32, w: f32) -> f32 {
    let mut diff = (b - a) % std::f32::consts::TAU;
    if diff > std::f32::consts::PI {
        diff -= std::f32::consts::TAU;
    } else if diff < -std::f32::consts::PI {
        diff += std::f32::consts::TAU;
    }
    a + diff * w
}

/// Evaluates an arbitrary stack of character motion layers in deterministic
/// `(stage, priority, input_order)` order with weight-based `Override` / `Additive` blending.
pub fn evaluate_character_layer_stack(layers: &[MotionLayer]) -> EvaluatedCharacterPose {
    let mut ordered: Vec<(usize, &MotionLayer)> = layers.iter().enumerate().collect();
    ordered.sort_by(|(ia, a), (ib, b)| {
        a.stage
            .cmp(&b.stage)
            .then_with(|| a.priority.cmp(&b.priority))
            .then_with(|| ia.cmp(ib))
    });

    let mut out = EvaluatedCharacterPose::default();
    let mut has_root = false;

    for (_, layer) in ordered {
        let w = if layer.weight.is_finite() {
            layer.weight.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if w <= 1e-5 {
            continue;
        }
        out.active_layers.push(layer.id.clone());

        // Root motion stays strictly separated from body pose channels/bones
        if let Some(rm) = layer.root_motion {
            if !has_root {
                out.root = rm;
                has_root = true;
            } else {
                match layer.blend_mode {
                    BlendMode::Override => {
                        out.root.pos = out.root.pos.lerp(rm.pos, w);
                        out.root.yaw_rad = lerp_angle_shortest(out.root.yaw_rad, rm.yaw_rad, w);
                        out.root.velocity = out.root.velocity.lerp(rm.velocity, w);
                    }
                    BlendMode::Additive => {
                        out.root.pos += rm.pos * w;
                        out.root.yaw_rad += rm.yaw_rad * w;
                        out.root.velocity += rm.velocity * w;
                    }
                }
            }
        }

        for (ch, &val) in &layer.channels {
            if !val.is_finite() {
                continue;
            }
            if let Some(mask) = &layer.channel_mask {
                if !mask.contains(ch) {
                    continue;
                }
            }
            let cur = *out.channels.get(ch).unwrap_or(&0.0);
            let next = match layer.blend_mode {
                BlendMode::Override => cur + (val - cur) * w,
                BlendMode::Additive => cur + val * w,
            };
            out.channels.insert(ch.clone(), next);
        }

        for (bone, &q_raw) in &layer.bone_rot_offsets {
            let q = if q_raw.length_squared() > 1e-6 {
                q_raw.normalize()
            } else {
                Quat::IDENTITY
            };
            if let Some(mask) = &layer.bone_mask {
                if !mask.contains(bone) {
                    continue;
                }
            }
            let cur = *out.bone_rot_offsets.get(bone).unwrap_or(&Quat::IDENTITY);
            let next = match layer.blend_mode {
                BlendMode::Override => slerp_shortest_path(cur, q, w),
                BlendMode::Additive => {
                    (cur * slerp_shortest_path(Quat::IDENTITY, q, w)).normalize()
                }
            };
            out.bone_rot_offsets.insert(bone.clone(), next);
        }
    }

    out
}

/// Parameterized motion personality profile decoupled from visual appearance presets (`gerak/FASE-9`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionPersonalitySpec {
    pub id: String,
    #[serde(default = "default_one")]
    pub cadence_scale: f32,
    #[serde(default = "default_one")]
    pub stride_scale: f32,
    #[serde(default)]
    pub posture_pitch_deg: f32,
    #[serde(default = "default_one")]
    pub gesture_amplitude: f32,
    #[serde(default = "default_one")]
    pub secondary_intensity: f32,
}

impl Default for MotionPersonalitySpec {
    fn default() -> Self {
        Self {
            id: "neutral".to_string(),
            cadence_scale: 1.0,
            stride_scale: 1.0,
            posture_pitch_deg: 0.0,
            gesture_amplitude: 1.0,
            secondary_intensity: 1.0,
        }
    }
}

impl MotionPersonalitySpec {
    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("[PERIKSA] MotionPersonalitySpec.id wajib diisi".into());
        }
        let checks = [
            ("cadenceScale", self.cadence_scale, 0.4, 2.2),
            ("strideScale", self.stride_scale, 0.4, 1.8),
            ("posturePitchDeg", self.posture_pitch_deg, -30.0, 30.0),
            ("gestureAmplitude", self.gesture_amplitude, 0.1, 2.0),
            ("secondaryIntensity", self.secondary_intensity, 0.0, 2.5),
        ];
        for (name, v, lo, hi) in checks {
            if !v.is_finite() || v < lo || v > hi {
                return Err(format!(
                    "[PERIKSA] MotionPersonalitySpec.{}={} harus dalam [{lo}..={hi}]",
                    name, v
                ));
            }
        }
        Ok(())
    }

    pub fn blend(&self, other: &Self, w: f32) -> Result<Self, String> {
        self.validate()?;
        other.validate()?;
        let t = w.clamp(0.0, 1.0);
        let lerp = |a: f32, b: f32| a + (b - a) * t;
        Ok(Self {
            id: if t < 0.5 {
                self.id.clone()
            } else {
                other.id.clone()
            },
            cadence_scale: lerp(self.cadence_scale, other.cadence_scale),
            stride_scale: lerp(self.stride_scale, other.stride_scale),
            posture_pitch_deg: lerp(self.posture_pitch_deg, other.posture_pitch_deg),
            gesture_amplitude: lerp(self.gesture_amplitude, other.gesture_amplitude),
            secondary_intensity: lerp(self.secondary_intensity, other.secondary_intensity),
        })
    }

    pub fn to_motion_layer(&self, weight: f32) -> MotionLayer {
        let mut channels = HashMap::new();
        channels.insert("personality.cadenceScale".into(), self.cadence_scale);
        channels.insert("personality.strideScale".into(), self.stride_scale);
        channels.insert("personality.posturePitchDeg".into(), self.posture_pitch_deg);
        channels.insert(
            "personality.gestureAmplitude".into(),
            self.gesture_amplitude,
        );
        channels.insert(
            "personality.secondaryIntensity".into(),
            self.secondary_intensity,
        );
        MotionLayer {
            id: format!("personality:{}", self.id),
            stage: LayerStage::Overlay,
            priority: -5,
            weight: weight.clamp(0.0, 1.0),
            blend_mode: BlendMode::Override,
            channels,
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combines_walk_gesture_head_turn_ik_and_secondary_spring_without_conflict() {
        let mut walk_ch = HashMap::new();
        walk_ch.insert("crouch".into(), 0.08);
        walk_ch.insert("armR.raise".into(), 0.15);

        let mut gesture_ch = HashMap::new();
        gesture_ch.insert("armR.raise".into(), 0.90);

        let mut head_ch = HashMap::new();
        head_ch.insert("headYaw".into(), 24.0);

        let mut ik_bones = HashMap::new();
        ik_bones.insert("HandR".into(), Quat::from_rotation_x(0.45));

        let mut spring_bones = HashMap::new();
        spring_bones.insert("tail_0".into(), Quat::from_rotation_y(0.25));

        // Intentionally supply layers out of stage order to prove deterministic ordering
        let layers = vec![
            MotionLayer {
                id: "tail_spring".into(),
                stage: LayerStage::SecondarySpring,
                weight: 0.8,
                blend_mode: BlendMode::Additive,
                bone_rot_offsets: spring_bones,
                ..Default::default()
            },
            MotionLayer {
                id: "hand_ik".into(),
                stage: LayerStage::Ik,
                weight: 1.0,
                blend_mode: BlendMode::Override,
                bone_rot_offsets: ik_bones,
                ..Default::default()
            },
            MotionLayer {
                id: "head_turn".into(),
                stage: LayerStage::Overlay,
                priority: 10,
                weight: 0.5,
                blend_mode: BlendMode::Additive,
                channels: head_ch,
                ..Default::default()
            },
            MotionLayer {
                id: "wave_gesture".into(),
                stage: LayerStage::Overlay,
                priority: 1,
                weight: 1.0,
                blend_mode: BlendMode::Override,
                channels: gesture_ch,
                ..Default::default()
            },
            MotionLayer {
                id: "walk_loco".into(),
                stage: LayerStage::Locomotion,
                weight: 1.0,
                blend_mode: BlendMode::Override,
                root_motion: Some(RootMotionState {
                    pos: Vec3::new(0.0, 0.0, 1.4),
                    yaw_rad: 0.2,
                    velocity: Vec3::new(0.0, 0.0, 1.1),
                }),
                channels: walk_ch,
                ..Default::default()
            },
        ];

        let pose = evaluate_character_layer_stack(&layers);
        // Root travel preserved intact despite overlays
        assert!((pose.root.pos.z - 1.4).abs() < 1e-5);
        // Crouch from locomotion preserved, armR.raise overridden by wave_gesture
        assert!((pose.channels["crouch"] - 0.08).abs() < 1e-5);
        assert!((pose.channels["armR.raise"] - 0.90).abs() < 1e-5);
        // Additive head turn applied with weight 0.5 -> 12 deg
        assert!((pose.channels["headYaw"] - 12.0).abs() < 1e-4);
        // IK & secondary spring bones both present
        assert!(pose.bone_rot_offsets["HandR"].angle_between(Quat::from_rotation_x(0.45)) < 1e-4);
        assert!(pose.bone_rot_offsets["tail_0"].angle_between(Quat::from_rotation_y(0.20)) < 1e-3);
        assert_eq!(pose.active_layers[0], "walk_loco");
        assert_eq!(pose.active_layers.last().unwrap(), "tail_spring");

        let confident = MotionPersonalitySpec {
            id: "confident".into(),
            cadence_scale: 1.08,
            stride_scale: 1.15,
            posture_pitch_deg: -4.0,
            gesture_amplitude: 1.25,
            secondary_intensity: 0.9,
        };
        let shy = MotionPersonalitySpec {
            id: "shy".into(),
            cadence_scale: 0.85,
            stride_scale: 0.80,
            posture_pitch_deg: 10.0,
            gesture_amplitude: 0.55,
            secondary_intensity: 1.1,
        };
        let blended = confident.blend(&shy, 0.5).unwrap();
        assert!((blended.stride_scale - 0.975).abs() < 1e-4);
        let layered = evaluate_character_layer_stack(&[blended.to_motion_layer(1.0)]);
        assert!((layered.channels["personality.strideScale"] - 0.975).abs() < 1e-4);
        let bad_p = MotionPersonalitySpec {
            cadence_scale: 9.0,
            ..confident
        };
        assert!(bad_p.validate().unwrap_err().contains("[PERIKSA]"));
    }
}
