//! Data-driven named motion clips (`*.motion.json`) authored by LLM or shipped as JSON data.
//!
//! Each clip stores a compact sequence of `ControlRigKeyframe` poses (`<= 4 KiB` for a 4s clip)
//! validated strictly with `[PERIKSA]` before evaluation (Prompt 21 M2 G2/G4/G7/G8).

use crate::control_rig::{evaluate_control_rig_pose, ControlRigKeyframe};
use crate::fcurve::{is_valid_fcurve_ease_name, FCURVE_EASE_HINTS};
use crate::skeleton::{RigProportions, SkeletonPose};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const MAX_MOTION_CLIP_BYTES: usize = 64 * 1024;
pub const MAX_MOTION_CLIP_KEYS: usize = 256;
pub const MAX_MOTION_CLIP_DURATION_SEC: f32 = 120.0;

const EMBEDDED_JOY_DANCE_JSON: &str = include_str!("../assets/clips/joy_dance.motion.json");

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimationEventKey {
    pub t: f32,
    pub name: String,
    #[serde(default)]
    pub payload: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlotAttachmentKey {
    pub t: f32,
    #[serde(default)]
    pub attachment: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlotAttachmentTimeline {
    pub slot: String,
    pub keys: Vec<SlotAttachmentKey>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DrawOrderOffset {
    pub slot: String,
    pub delta_z: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DrawOrderKey {
    pub t: f32,
    #[serde(default)]
    pub offsets: Vec<DrawOrderOffset>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeformKey {
    pub t: f32,
    pub deltas: Vec<[f32; 2]>,
    #[serde(default)]
    pub ease: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeformTimeline {
    pub slot: String,
    pub keys: Vec<DeformKey>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionClipDef {
    #[serde(default = "default_ver")]
    pub version: u32,
    pub id: String,
    pub duration_sec: f32,
    #[serde(default)]
    pub looping: bool,
    pub keys: Vec<ControlRigKeyframe>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<AnimationEventKey>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slot_timelines: Vec<SlotAttachmentTimeline>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub draw_order_keys: Vec<DrawOrderKey>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deform_timelines: Vec<DeformTimeline>,
}

fn default_ver() -> u32 {
    1
}

impl MotionClipDef {
    pub fn embedded_joy_dance() -> &'static Self {
        static CACHE: std::sync::OnceLock<MotionClipDef> = std::sync::OnceLock::new();
        CACHE.get_or_init(|| {
            Self::from_json_str(EMBEDDED_JOY_DANCE_JSON)
                .expect("embedded assets/clips/joy_dance.motion.json must be valid")
        })
    }

    pub fn load_embedded_joy_dance() -> Result<Self, String> {
        Self::from_json_str(EMBEDDED_JOY_DANCE_JSON)
    }

    pub fn load_from_file(path: &Path) -> Result<Self, String> {
        let meta = std::fs::metadata(path).map_err(|e| {
            format!(
                "[PERIKSA] Gagal membaca metadata klip gerak {}: {e}",
                path.display()
            )
        })?;
        if meta.len() as usize > MAX_MOTION_CLIP_BYTES {
            return Err(format!(
                "[PERIKSA] Ukuran klip gerak {} ({} byte) melebihi batas {} byte",
                path.display(),
                meta.len(),
                MAX_MOTION_CLIP_BYTES
            ));
        }
        let raw = std::fs::read_to_string(path)
            .map_err(|e| format!("[PERIKSA] Gagal membaca klip gerak {}: {e}", path.display()))?;
        Self::from_json_str(&raw)
    }

    pub fn from_json_str(raw: &str) -> Result<Self, String> {
        if raw.len() > MAX_MOTION_CLIP_BYTES {
            return Err(format!(
                "[PERIKSA] Ukuran klip gerak ({} byte) melebihi batas {} byte",
                raw.len(),
                MAX_MOTION_CLIP_BYTES
            ));
        }
        let clip: Self = serde_json::from_str(raw)
            .map_err(|e| format!("[PERIKSA] JSON klip gerak tidak valid: {e}"))?;
        clip.validate()?;
        Ok(clip)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err(format!(
                "[PERIKSA] motionClip.version={} tidak didukung (nilai valid: [1])",
                self.version
            ));
        }
        let id = self.id.trim();
        if id.is_empty() || id.contains("..") || id.contains('/') || id.contains('\\') {
            return Err(format!("[PERIKSA] motionClip.id='{}' tidak valid", self.id));
        }
        if !self.duration_sec.is_finite()
            || self.duration_sec <= 0.05
            || self.duration_sec > MAX_MOTION_CLIP_DURATION_SEC
        {
            return Err(format!(
                "[PERIKSA] motionClip.durationSec={} harus berada dalam (0.05..={})",
                self.duration_sec, MAX_MOTION_CLIP_DURATION_SEC
            ));
        }
        if self.keys.is_empty() || self.keys.len() > MAX_MOTION_CLIP_KEYS {
            return Err(format!(
                "[PERIKSA] motionClip.keys.len()={} harus berada dalam 1..={}",
                self.keys.len(),
                MAX_MOTION_CLIP_KEYS
            ));
        }

        let mut prev_t = -1.0f32;
        for (i, k) in self.keys.iter().enumerate() {
            if !k.t.is_finite() || k.t < 0.0 || k.t > self.duration_sec + 1e-3 {
                return Err(format!(
                    "[PERIKSA] motionClip.keys[{i}].t={} di luar rentang 0.0..={}",
                    k.t, self.duration_sec
                ));
            }
            if k.t <= prev_t {
                return Err(format!(
                    "[PERIKSA] motionClip.keys[{i}].t={} harus naik monoton setelah {}",
                    k.t, prev_t
                ));
            }
            prev_t = k.t;

            if let Some(ref ez) = k.ease {
                if !ez.trim().is_empty() && !is_valid_fcurve_ease_name(ez) {
                    return Err(format!(
                        "[PERIKSA] motionClip.keys[{i}].ease='{}' tidak dikenal (contoh valid: [{}])",
                        ez,
                        FCURVE_EASE_HINTS.join(", ")
                    ));
                }
            }

            let p = &k.pose;
            let scalars = [
                p.turn_yaw_deg,
                p.crouch,
                p.jump_height,
                p.lean_forward,
                p.lean_side,
                p.chest_twist,
                p.hip_sway,
                p.head_yaw,
                p.head_pitch,
                p.head_roll,
                p.arm_l.raise,
                p.arm_l.forward,
                p.arm_l.out,
                p.arm_l.bend,
                p.arm_l.twist,
                p.arm_r.raise,
                p.arm_r.forward,
                p.arm_r.out,
                p.arm_r.bend,
                p.arm_r.twist,
                p.leg_l.forward,
                p.leg_l.out,
                p.leg_l.lift,
                p.leg_l.turn_deg,
                p.leg_r.forward,
                p.leg_r.out,
                p.leg_r.lift,
                p.leg_r.turn_deg,
            ];
            if scalars.iter().any(|v| !v.is_finite()) {
                return Err(format!(
                    "[PERIKSA] motionClip.keys[{i}] mengandung angka NaN/Inf"
                ));
            }
            if p.turn_yaw_deg.abs() > 360.0 || p.crouch < -0.01 || p.crouch > 1.01 {
                return Err(format!(
                    "[PERIKSA] motionClip.keys[{i}] turnYawDeg/crouch di luar rentang valid"
                ));
            }
        }

        let mut prev_ev_t = -1.0f32;
        for (ei, ev) in self.events.iter().enumerate() {
            if !ev.t.is_finite() || ev.t < 0.0 || ev.t > self.duration_sec + 1e-3 {
                return Err(format!(
                    "[PERIKSA] motionClip.events[{ei}].t={} di luar rentang 0.0..={}",
                    ev.t, self.duration_sec
                ));
            }
            if ev.t < prev_ev_t {
                return Err(format!(
                    "[PERIKSA] motionClip.events[{ei}].t={} mundur sebelum {}",
                    ev.t, prev_ev_t
                ));
            }
            if ev.name.trim().is_empty() {
                return Err(format!(
                    "[PERIKSA] motionClip.events[{ei}].name tidak boleh kosong"
                ));
            }
            prev_ev_t = ev.t;
        }

        for (si, st) in self.slot_timelines.iter().enumerate() {
            if st.slot.trim().is_empty() {
                return Err(format!(
                    "[PERIKSA] motionClip.slotTimelines[{si}].slot kosong"
                ));
            }
            let mut pt = -1.0f32;
            for (ki, k) in st.keys.iter().enumerate() {
                if !k.t.is_finite() || k.t < 0.0 || k.t > self.duration_sec + 1e-3 {
                    return Err(format!(
                        "[PERIKSA] slotTimelines[{si}].keys[{ki}].t={} di luar durasi",
                        k.t
                    ));
                }
                if k.t < pt {
                    return Err(format!(
                        "[PERIKSA] slotTimelines[{si}].keys[{ki}].t={} mundur",
                        k.t
                    ));
                }
                if let Some(ref att) = k.attachment {
                    if att.contains("..") || Path::new(att).is_absolute() {
                        return Err(format!("[PERIKSA] slotTimelines[{si}].keys[{ki}] attachment '{att}' tidak aman"));
                    }
                }
                pt = k.t;
            }
        }

        let mut prev_do_t = -1.0f32;
        for (di, dk) in self.draw_order_keys.iter().enumerate() {
            if !dk.t.is_finite() || dk.t < 0.0 || dk.t > self.duration_sec + 1e-3 {
                return Err(format!(
                    "[PERIKSA] drawOrderKeys[{di}].t={} di luar durasi",
                    dk.t
                ));
            }
            if dk.t < prev_do_t {
                return Err(format!("[PERIKSA] drawOrderKeys[{di}].t={} mundur", dk.t));
            }
            prev_do_t = dk.t;
        }

        for (fi, df) in self.deform_timelines.iter().enumerate() {
            if df.slot.trim().is_empty() {
                return Err(format!(
                    "[PERIKSA] motionClip.deformTimelines[{fi}].slot kosong"
                ));
            }
            let mut pt = -1.0f32;
            for (ki, k) in df.keys.iter().enumerate() {
                if !k.t.is_finite() || k.t < 0.0 || k.t > self.duration_sec + 1e-3 {
                    return Err(format!(
                        "[PERIKSA] deformTimelines[{fi}].keys[{ki}].t={} di luar durasi",
                        k.t
                    ));
                }
                if k.t < pt {
                    return Err(format!(
                        "[PERIKSA] deformTimelines[{fi}].keys[{ki}].t={} mundur",
                        k.t
                    ));
                }
                if k.deltas
                    .iter()
                    .any(|d| !d[0].is_finite() || !d[1].is_finite())
                {
                    return Err(format!(
                        "[PERIKSA] deformTimelines[{fi}].keys[{ki}] berisi NaN/Inf"
                    ));
                }
                if let Some(ref ez) = k.ease {
                    if !ez.trim().is_empty() && !is_valid_fcurve_ease_name(ez) {
                        return Err(format!(
                            "[PERIKSA] deformTimelines[{fi}].keys[{ki}].ease='{ez}' tidak dikenal"
                        ));
                    }
                }
                pt = k.t;
            }
        }
        Ok(())
    }

    pub fn sample_pose(
        &self,
        local_t: f32,
        anchor_pos: Vec3,
        base_yaw_rad: f32,
        props: RigProportions,
        scale: f32,
    ) -> SkeletonPose {
        let t = if self.looping && self.duration_sec > 1e-4 {
            local_t.rem_euclid(self.duration_sec)
        } else {
            local_t.clamp(0.0, self.duration_sec)
        };
        evaluate_control_rig_pose(&self.keys, t, anchor_pos, base_yaw_rad, props, scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_joy_dance_motion_clip_is_valid_and_under_4kib() {
        assert!(
            EMBEDDED_JOY_DANCE_JSON.len() <= 4096,
            "joy_dance.motion.json ({} bytes) must be <= 4096 bytes (G6)",
            EMBEDDED_JOY_DANCE_JSON.len()
        );
        let clip = MotionClipDef::load_embedded_joy_dance().expect("valid embedded joy_dance");
        assert_eq!(clip.id, "joy_dance");
        assert_eq!(clip.keys.len(), 7);
    }

    #[test]
    fn g2_and_g4_motion_clip_validator_rejects_15_adversarial_cases() {
        let valid = MotionClipDef::load_embedded_joy_dance().unwrap();
        let huge = " ".repeat(MAX_MOTION_CLIP_BYTES + 8);
        assert!(MotionClipDef::from_json_str(&huge)
            .unwrap_err()
            .contains("[PERIKSA]"));
        assert!(MotionClipDef::from_json_str("{broken")
            .unwrap_err()
            .contains("[PERIKSA]"));

        let mut c = valid.clone();
        c.version = 2;
        assert!(c.validate().unwrap_err().contains("[PERIKSA]"));

        let mut c = valid.clone();
        c.id = "".into();
        assert!(c.validate().unwrap_err().contains("[PERIKSA]"));

        let mut c = valid.clone();
        c.id = "../escape".into();
        assert!(c.validate().unwrap_err().contains("[PERIKSA]"));

        let mut c = valid.clone();
        c.duration_sec = 0.0;
        assert!(c.validate().unwrap_err().contains("[PERIKSA]"));

        let mut c = valid.clone();
        c.duration_sec = f32::NAN;
        assert!(c.validate().unwrap_err().contains("[PERIKSA]"));

        let mut c = valid.clone();
        c.duration_sec = 500.0;
        assert!(c.validate().unwrap_err().contains("[PERIKSA]"));

        let mut c = valid.clone();
        c.keys.clear();
        assert!(c.validate().unwrap_err().contains("[PERIKSA]"));

        let mut c = valid.clone();
        c.keys = (0..=MAX_MOTION_CLIP_KEYS)
            .map(|i| {
                let mut k = valid.keys[0].clone();
                k.t = i as f32 * 0.01;
                k
            })
            .collect();
        assert!(c.validate().unwrap_err().contains("[PERIKSA]"));

        let mut c = valid.clone();
        c.keys[2].t = c.keys[1].t;
        assert!(c.validate().unwrap_err().contains("[PERIKSA]"));

        let mut c = valid.clone();
        c.keys[0].t = -0.5;
        assert!(c.validate().unwrap_err().contains("[PERIKSA]"));

        let mut c = valid.clone();
        c.keys[0].t = 9.0;
        assert!(c.validate().unwrap_err().contains("[PERIKSA]"));

        let mut c = valid.clone();
        c.keys[0].ease = Some("elastic_unknown".into());
        assert!(c.validate().unwrap_err().contains("[PERIKSA]"));

        let mut c = valid.clone();
        c.keys[0].pose.crouch = f32::INFINITY;
        assert!(c.validate().unwrap_err().contains("[PERIKSA]"));

        let mut c = valid.clone();
        c.keys[0].pose.turn_yaw_deg = 999.0;
        assert!(c.validate().unwrap_err().contains("[PERIKSA]"));
    }
}
