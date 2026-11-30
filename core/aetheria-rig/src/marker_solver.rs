//! Motion Capture Marker-to-Skeleton Solver (`markers.json` -> `SkeletonPose`).
//!
//! Consumes 13 normalized 2D anatomical markers produced by `core/ref_extractor/marker_tracker.py`
//! (after LLM places Frame-0 / keyframe markers and optical flow tracks the video) and reconstructs
//! a 3D anatomically-safe `SkeletonPose` via `ControlRigPose` (constant bone lengths, 1-DOF elbow/knee
//! hinges, torso anti-clipping, foreshortening depth recovery, and grounded 2-Bone Foot IK).

use crate::control_rig::{evaluate_control_rig_pose, ArmControl, ControlRigKeyframe, ControlRigPose, LegControl};
use crate::skeleton::{RigProportions, SkeletonPose};
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkerFrameDoc {
    pub t: f32,
    pub markers: HashMap<String, Vec<f32>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkerTrackDoc {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default = "default_fps")]
    pub fps: f32,
    #[serde(default = "default_width")]
    pub width: u32,
    #[serde(default = "default_height")]
    pub height: u32,
    #[serde(default)]
    pub duration: f32,
    #[serde(default)]
    pub frames: Vec<MarkerFrameDoc>,
}

fn default_version() -> u32 {
    1
}
fn default_fps() -> f32 {
    30.0
}
fn default_width() -> u32 {
    540
}
fn default_height() -> u32 {
    960
}

/// Pre-solved marker track ready for fast, zero-allocation frame sampling at any timestamp `t`.
#[derive(Debug, Clone)]
pub struct MarkerTrack {
    pub duration: f32,
    pub keys: Vec<ControlRigKeyframe>,
}

fn aspect_pt(frame: &MarkerFrameDoc, name: &str, aspect: f32) -> Option<Vec2> {
    let v = frame.markers.get(name)?;
    if v.len() < 2 || !v[0].is_finite() || !v[1].is_finite() {
        return None;
    }
    // Convert screen space (x right, y down) to aspect-corrected upright 2D (x right, y up)
    Some(Vec2::new(v[0] * aspect, 1.0 - v[1]))
}

fn percentile(vals: &mut [f32], q: f32) -> f32 {
    if vals.is_empty() {
        return 0.0;
    }
    vals.sort_by(|a, b| a.total_cmp(b));
    let idx = ((vals.len() - 1) as f32 * q.clamp(0.0, 1.0)).round() as usize;
    vals[idx]
}

fn solve_arm_from_2d(
    shoulder: Vec2,
    elbow: Vec2,
    hand: Vec2,
    upper_ref: f32,
    is_left: bool,
) -> ArmControl {
    // In front-facing camera view, actor's anatomical Left is image-RIGHT (+X), Right is image-LEFT (-X).
    let side_sign = if is_left { 1.0f32 } else { -1.0f32 };
    let u_raw = elbow - shoulder;
    let f_raw = hand - elbow;
    let u_len = u_raw.length();
    let f_len = f_raw.length();

    let u_norm = if upper_ref > 1e-4 { u_raw / upper_ref } else { Vec2::new(0.0, -1.0) };
    let out_2d = side_sign * u_norm.x;
    let up_2d = u_norm.y;

    // 3D depth recovery from foreshortening: when upper arm points toward camera, 2D length shrinks.
    let proj_ratio = u_norm.length().clamp(0.0, 1.0);
    let fwd_depth = (1.0 - proj_ratio * proj_ratio).max(0.0).sqrt();

    let raise = ((up_2d + 0.92) / 1.85).clamp(-0.15, 1.0);
    let out = (out_2d * 1.10 - 0.12).clamp(-0.55, 1.0);
    let forward = (fwd_depth * 0.78 + (up_2d > 0.15) as i32 as f32 * 0.12).clamp(-0.35, 1.0);

    // 2D elbow flexion angle between upper arm and forearm
    let bend = if u_len > 1e-4 && f_len > 1e-4 {
        let cos_a = (u_raw / u_len).dot(f_raw / f_len).clamp(-1.0, 1.0);
        let deg = cos_a.acos().to_degrees();
        ((deg - 6.0) / 126.0).clamp(0.0, 1.0)
    } else {
        0.12
    };

    ArmControl {
        raise,
        forward,
        out,
        bend,
        twist: 0.0,
    }
    .sanitized()
}

fn solve_leg_from_2d(
    pelvis: Vec2,
    knee: Vec2,
    foot: Vec2,
    floor_y: f32,
    hip_h_ref: f32,
    torso_ref: f32,
    yaw_rad: f32,
    is_left: bool,
) -> LegControl {
    let side_sign = if is_left { 1.0f32 } else { -1.0f32 };
    let raw_lift = ((foot.y - floor_y) / (0.55 * hip_h_ref).max(1e-4)).clamp(0.0, 1.0);
    // Snap small noise (< 7%) to 0.0 so planted feet lock firmly to the ground
    let lift = if raw_lift < 0.07 { 0.0 } else { ((raw_lift - 0.07) / 0.93).clamp(0.0, 1.0) };

    let rel_x = (foot.x - pelvis.x) / (0.52 * torso_ref).max(1e-4);
    let cos_y = yaw_rad.cos().abs();
    let sin_y = yaw_rad.sin();

    // When facing front (cos_y ~ 1), image X is lateral `out`; when turned sideways (|sin_y| ~ 1), image X is stride `forward`!
    let out = (cos_y * (side_sign * rel_x - 0.22)).clamp(-0.22, 1.0);
    let knee_lift = ((knee.y - (pelvis.y - 0.52 * hip_h_ref)) / (0.45 * hip_h_ref).max(1e-4)).clamp(-0.4, 1.0);
    let forward = (sin_y * rel_x * 0.85 + lift * 0.52 + knee_lift.max(0.0) * 0.28).clamp(-0.75, 1.0);
    let turn_deg = (out * 18.0).clamp(-15.0, 35.0);

    LegControl {
        forward,
        out,
        lift,
        turn_deg,
    }
    .sanitized()
}

impl MarkerTrack {
    pub fn load_from_file(path: &Path) -> Result<Self, String> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| format!("Gagal membaca marker track {}: {e}", path.display()))?;
        let doc: MarkerTrackDoc = serde_json::from_str(&raw)
            .map_err(|e| format!("Format JSON marker track tidak valid ({}): {e}", path.display()))?;
        Self::from_doc(&doc)
    }

    pub fn from_doc(doc: &MarkerTrackDoc) -> Result<Self, String> {
        if doc.frames.is_empty() {
            return Err("MarkerTrackDoc tidak memiliki frame".to_string());
        }
        let aspect = (doc.width.max(1) as f32) / (doc.height.max(1) as f32);

        // Pass 1: compute robust clip-level anatomical proportions from the tracked markers
        let mut torso_lens = Vec::with_capacity(doc.frames.len());
        let mut shoulder_ws = Vec::with_capacity(doc.frames.len());
        let mut upper_arms = Vec::with_capacity(doc.frames.len() * 2);
        let mut foot_ys = Vec::with_capacity(doc.frames.len() * 2);
        let mut pelvis_xs = Vec::with_capacity(doc.frames.len());
        let mut hip_hs = Vec::with_capacity(doc.frames.len());

        for f in &doc.frames {
            if let (Some(ch), Some(pv)) = (aspect_pt(f, "chest", aspect), aspect_pt(f, "pelvis", aspect)) {
                torso_lens.push((ch - pv).length());
                pelvis_xs.push(pv.x);
            }
            if let (Some(sl), Some(sr)) = (aspect_pt(f, "shoulderL", aspect), aspect_pt(f, "shoulderR", aspect)) {
                shoulder_ws.push((sl.x - sr.x).abs());
            }
            if let (Some(sl), Some(el)) = (aspect_pt(f, "shoulderL", aspect), aspect_pt(f, "elbowL", aspect)) {
                upper_arms.push((el - sl).length());
            }
            if let (Some(sr), Some(er)) = (aspect_pt(f, "shoulderR", aspect), aspect_pt(f, "elbowR", aspect)) {
                upper_arms.push((er - sr).length());
            }
            if let Some(fl) = aspect_pt(f, "footL", aspect) {
                foot_ys.push(fl.y);
            }
            if let Some(fr) = aspect_pt(f, "footR", aspect) {
                foot_ys.push(fr.y);
            }
        }

        let torso_ref = percentile(&mut torso_lens, 0.50).max(0.08);
        let max_shoulder_w = percentile(&mut shoulder_ws, 0.92).max(torso_ref * 0.42);
        let upper_arm_ref = percentile(&mut upper_arms, 0.80).max(torso_ref * 0.45);
        let floor_y = percentile(&mut foot_ys, 0.06);
        let med_pelvis_x = percentile(&mut pelvis_xs, 0.50);

        for f in &doc.frames {
            if let Some(pv) = aspect_pt(f, "pelvis", aspect) {
                hip_hs.push((pv.y - floor_y).max(0.05));
            }
        }
        let hip_h_ref = percentile(&mut hip_hs, 0.88).max(torso_ref * 0.90);

        // Pass 2: convert each tracked frame to a ControlRigKeyframe with smoothed yaw continuity
        let mut keys = Vec::with_capacity(doc.frames.len());
        let mut prev_yaw_deg = 0.0f32;

        for f in &doc.frames {
            let pelvis = aspect_pt(f, "pelvis", aspect).unwrap_or(Vec2::new(med_pelvis_x, floor_y + hip_h_ref));
            let chest = aspect_pt(f, "chest", aspect).unwrap_or(pelvis + Vec2::new(0.0, torso_ref));
            let head = aspect_pt(f, "head", aspect).unwrap_or(chest + Vec2::new(0.0, torso_ref * 0.42));
            let shoulder_l = aspect_pt(f, "shoulderL", aspect).unwrap_or(chest + Vec2::new(max_shoulder_w * 0.5, 0.0));
            let shoulder_r = aspect_pt(f, "shoulderR", aspect).unwrap_or(chest - Vec2::new(max_shoulder_w * 0.5, 0.0));
            let elbow_l = aspect_pt(f, "elbowL", aspect).unwrap_or(shoulder_l - Vec2::new(0.0, upper_arm_ref));
            let elbow_r = aspect_pt(f, "elbowR", aspect).unwrap_or(shoulder_r - Vec2::new(0.0, upper_arm_ref));
            let hand_l = aspect_pt(f, "handL", aspect).unwrap_or(elbow_l - Vec2::new(0.0, upper_arm_ref * 0.9));
            let hand_r = aspect_pt(f, "handR", aspect).unwrap_or(elbow_r - Vec2::new(0.0, upper_arm_ref * 0.9));
            let knee_l = aspect_pt(f, "kneeL", aspect).unwrap_or(pelvis + Vec2::new(torso_ref * 0.16, -hip_h_ref * 0.5));
            let knee_r = aspect_pt(f, "kneeR", aspect).unwrap_or(pelvis + Vec2::new(-torso_ref * 0.16, -hip_h_ref * 0.5));
            let foot_l = aspect_pt(f, "footL", aspect).unwrap_or(pelvis + Vec2::new(torso_ref * 0.18, -hip_h_ref));
            let foot_r = aspect_pt(f, "footR", aspect).unwrap_or(pelvis + Vec2::new(-torso_ref * 0.18, -hip_h_ref));

            // Estimate torso yaw from signed shoulder horizontal span (frontal -> +1, profile -> 0, back -> -1)
            let sh_ratio = ((shoulder_l.x - shoulder_r.x) / max_shoulder_w).clamp(-1.0, 1.0);
            let abs_yaw_deg = sh_ratio.acos().to_degrees().clamp(0.0, 135.0);
            // Determine turn direction from head/knees/hands facing offset (positive = image-RIGHT -> +yaw)
            let cue_x = (head.x - chest.x) * 1.4
                + ((knee_l.x + knee_r.x) * 0.5 - pelvis.x) * 1.2
                + ((hand_l.x + hand_r.x) * 0.5 - chest.x) * 0.5;
            let raw_yaw_deg = if abs_yaw_deg < 14.0 {
                0.0
            } else if cue_x.abs() > torso_ref * 0.04 {
                if cue_x >= 0.0 { abs_yaw_deg } else { -abs_yaw_deg }
            } else if prev_yaw_deg >= 0.0 {
                abs_yaw_deg
            } else {
                -abs_yaw_deg
            };
            // Smooth yaw to prevent sudden left/right sign flips near frontal pose
            let turn_yaw_deg = prev_yaw_deg + (raw_yaw_deg - prev_yaw_deg) * 0.35;
            prev_yaw_deg = turn_yaw_deg;

            let cur_hip_h = (pelvis.y - floor_y).max(0.02);
            let crouch = ((hip_h_ref - cur_hip_h) / (0.42 * hip_h_ref)).clamp(0.0, 0.92);
            let hip_sway = (-(pelvis.x - med_pelvis_x) / (0.42 * torso_ref)).clamp(-1.0, 1.0);
            let lean_side = (-(chest.x - pelvis.x) / torso_ref * 1.35).clamp(-0.85, 0.85);
            let head_roll = (-(head.x - chest.x) / torso_ref * 32.0).clamp(-26.0, 26.0);
            let head_yaw = (-turn_yaw_deg * 0.30).clamp(-45.0, 45.0);

            let arm_l = solve_arm_from_2d(shoulder_l, elbow_l, hand_l, upper_arm_ref, true);
            let arm_r = solve_arm_from_2d(shoulder_r, elbow_r, hand_r, upper_arm_ref, false);
            let yaw_rad = turn_yaw_deg.to_radians();
            let leg_l = solve_leg_from_2d(pelvis, knee_l, foot_l, floor_y, hip_h_ref, torso_ref, yaw_rad, true);
            let leg_r = solve_leg_from_2d(pelvis, knee_r, foot_r, floor_y, hip_h_ref, torso_ref, yaw_rad, false);

            keys.push(ControlRigKeyframe {
                t: f.t,
                ease: Some("linear".to_string()),
                pose: ControlRigPose {
                    turn_yaw_deg,
                    crouch,
                    lean_forward: crouch * 0.25,
                    lean_side,
                    chest_twist: 0.0,
                    hip_sway,
                    head_yaw,
                    head_pitch: 0.0,
                    head_roll,
                    arm_l,
                    arm_r,
                    leg_l,
                    leg_r,
                }
                .sanitized(),
            });
        }

        let duration = doc
            .duration
            .max(keys.last().map(|k| k.t).unwrap_or(0.0));
        Ok(Self { duration, keys })
    }

    pub fn sample_pose(
        &self,
        t: f32,
        anchor_pos: Vec3,
        base_yaw_rad: f32,
        props: RigProportions,
        scale: f32,
    ) -> SkeletonPose {
        evaluate_control_rig_pose(&self.keys, t, anchor_pos, base_yaw_rad, props, scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::WorldSkeleton;

    fn sample_standing_frame(t: f32, lift_l_foot: f32, raise_r_arm: bool) -> MarkerFrameDoc {
        let mut m = HashMap::new();
        m.insert("head".into(), vec![0.50, 0.16, 1.0]);
        m.insert("chest".into(), vec![0.50, 0.28, 1.0]);
        m.insert("pelvis".into(), vec![0.50, 0.52, 1.0]);
        m.insert("shoulderL".into(), vec![0.60, 0.29, 1.0]);
        m.insert("elbowL".into(), vec![0.63, 0.42, 1.0]);
        m.insert("handL".into(), vec![0.64, 0.54, 1.0]);
        m.insert("shoulderR".into(), vec![0.40, 0.29, 1.0]);
        if raise_r_arm {
            m.insert("elbowR".into(), vec![0.28, 0.24, 1.0]);
            m.insert("handR".into(), vec![0.20, 0.14, 1.0]);
        } else {
            m.insert("elbowR".into(), vec![0.37, 0.42, 1.0]);
            m.insert("handR".into(), vec![0.36, 0.54, 1.0]);
        }
        m.insert("kneeL".into(), vec![0.55, 0.70 - lift_l_foot * 0.5, 1.0]);
        m.insert("footL".into(), vec![0.56, 0.88 - lift_l_foot, 1.0]);
        m.insert("kneeR".into(), vec![0.45, 0.70, 1.0]);
        m.insert("footR".into(), vec![0.44, 0.88, 1.0]);
        MarkerFrameDoc { t, markers: m }
    }

    #[test]
    fn marker_track_solves_grounded_standing_and_raised_arm_without_nan() {
        let doc = MarkerTrackDoc {
            version: 1,
            fps: 30.0,
            width: 540,
            height: 960,
            duration: 1.0,
            frames: vec![
                sample_standing_frame(0.0, 0.0, false),
                sample_standing_frame(0.5, 0.14, true),
                sample_standing_frame(1.0, 0.0, false),
            ],
        };
        let track = MarkerTrack::from_doc(&doc).expect("valid marker track");
        let props = RigProportions::anime_hero();
        let pose0 = track.sample_pose(0.0, Vec3::ZERO, 0.0, props, 1.0);
        let pose1 = track.sample_pose(0.5, Vec3::ZERO, 0.0, props, 1.0);

        let skel0 = WorldSkeleton::solve(&pose0, props, 1.0);
        let skel1 = WorldSkeleton::solve(&pose1, props, 1.0);
        for p in skel0.world_pos.iter().chain(skel1.world_pos.iter()) {
            assert!(p.is_finite(), "bone position must be finite");
        }
        assert!(pose0.foot_ik_l.unwrap().ground_locked);
        assert!(pose0.foot_ik_r.unwrap().ground_locked);
        assert!(
            pose1.foot_ik_l.unwrap().world_pos.y > pose0.foot_ik_l.unwrap().world_pos.y + 0.05,
            "raised left foot marker should lift FootL IK target"
        );
        assert!(
            track.keys[1].pose.arm_r.raise > track.keys[0].pose.arm_r.raise + 0.30,
            "raised right arm marker should raise ArmR control"
        );
    }
}
