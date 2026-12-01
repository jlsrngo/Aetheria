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
    yaw_rad: f32,
    is_left: bool,
) -> ArmControl {
    // In front-facing camera view, actor's anatomical Left is image-RIGHT (+X), Right is image-LEFT (-X).
    let side_sign = if is_left { 1.0f32 } else { -1.0f32 };
    let u_raw = elbow - shoulder;
    let f_raw = hand - elbow;
    let u_len = u_raw.length();
    let f_len = f_raw.length();

    let u_norm = if upper_ref > 1e-4 { u_raw / upper_ref } else { Vec2::new(0.0, -1.0) };
    let up_2d = u_norm.y;

    // Project 2D horizontal reach into body-local (out, forward) using torso yaw so arms reaching
    // forward during a +-90 deg profile turn stay cleanly in front of the torso instead of splaying sideways.
    let cos_y = yaw_rad.cos().abs();
    let sin_y = yaw_rad.sin();
    let out_2d = cos_y * (side_sign * u_norm.x);
    let profile_fwd = sin_y * u_norm.x;

    // 3D depth recovery from foreshortening when facing front
    let proj_ratio = u_norm.length().clamp(0.0, 1.0);
    let fwd_depth = (1.0 - proj_ratio * proj_ratio).max(0.0).sqrt();

    let raise = ((up_2d + 0.92) / 1.85).clamp(-0.15, 1.0);
    let out = (out_2d * 1.08 - 0.10 * cos_y).clamp(-0.45, 1.0);
    let forward = (cos_y * fwd_depth * 0.60 + profile_fwd * 1.15 + (up_2d > 0.25) as i32 as f32 * 0.10)
        .clamp(-0.35, 1.0);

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
        let mut head_rises = Vec::with_capacity(doc.frames.len());
        let mut shoulder_ws = Vec::with_capacity(doc.frames.len());
        let mut upper_arms = Vec::with_capacity(doc.frames.len() * 2);
        let mut foot_ys = Vec::with_capacity(doc.frames.len() * 2);
        let mut pelvis_xs = Vec::with_capacity(doc.frames.len());
        let mut hip_hs = Vec::with_capacity(doc.frames.len());

        for f in &doc.frames {
            if let (Some(ch), Some(pv)) = (aspect_pt(f, "chest", aspect), aspect_pt(f, "pelvis", aspect)) {
                torso_lens.push((ch - pv).length());
                pelvis_xs.push(pv.x);
                if let Some(hd) = aspect_pt(f, "head", aspect) {
                    head_rises.push((hd.y - ch.y).max(0.0));
                }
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
        let head_rise_ref = percentile(&mut head_rises, 0.65).max(torso_ref * 0.28);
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

        // Pass 1b: extract unwrapped raw yaws and smooth with a zero-phase 5-tap symmetric kernel
        // (eliminates 0.35 causal EMA phase lag on fast body turns).
        let mut raw_yaws = Vec::with_capacity(doc.frames.len());
        let mut sign_mem = 1.0f32;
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

            let sh_ratio = ((shoulder_l.x - shoulder_r.x) / max_shoulder_w).clamp(-1.0, 1.0);
            let abs_yaw_deg = sh_ratio.acos().to_degrees().clamp(0.0, 135.0);
            let cue_x = (head.x - chest.x) * 1.6
                + ((hand_l.x + hand_r.x) * 0.5 - chest.x) * 0.9
                + ((knee_l.x + knee_r.x) * 0.5 - pelvis.x) * 0.7;
            // Suppress erratic left/right sign flips near frontal poses (< 26 deg shoulder narrowing)
            let raw_yaw = if abs_yaw_deg < 26.0 {
                0.0
            } else {
                if cue_x.abs() > torso_ref * 0.08 {
                    sign_mem = if cue_x >= 0.0 { 1.0 } else { -1.0 };
                }
                let blend = ((abs_yaw_deg - 26.0) / 18.0).clamp(0.0, 1.0);
                sign_mem * abs_yaw_deg * blend
            };
            raw_yaws.push(raw_yaw);
        }

        // Wider 9-tap symmetric Gaussian smoothing eliminates robotic yaw twitching while keeping zero phase lag
        let smoothed_yaws: Vec<f32> = if raw_yaws.len() >= 5 {
            let weights = [0.05f32, 0.09, 0.12, 0.15, 0.18, 0.15, 0.12, 0.09, 0.05];
            let last = raw_yaws.len() - 1;
            (0..raw_yaws.len())
                .map(|i| {
                    weights
                        .iter()
                        .enumerate()
                        .map(|(k, &w)| {
                            let idx = (i as isize + k as isize - 4).clamp(0, last as isize) as usize;
                            raw_yaws[idx] * w
                        })
                        .sum()
                })
                .collect()
        } else {
            raw_yaws.clone()
        };

        // Pass 2: convert each tracked frame to ControlRigKeyframe with real 3D spine pitch, chest twist & head pitch
        let mut keys = Vec::with_capacity(doc.frames.len());

        for (fi, f) in doc.frames.iter().enumerate() {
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

            let turn_yaw_deg = smoothed_yaws[fi];
            let yaw_rad = turn_yaw_deg.to_radians();

            let cur_hip_h = (pelvis.y - floor_y).max(0.02);
            let crouch = ((hip_h_ref - cur_hip_h) / (0.42 * hip_h_ref)).clamp(0.0, 0.92);
            let hip_sway = (-(pelvis.x - med_pelvis_x) / (0.42 * torso_ref)).clamp(-1.0, 1.0);
            let lean_side = (-(chest.x - pelvis.x) / torso_ref * 1.35).clamp(-0.85, 0.85);

            // Recover real spine lean_forward from torso foreshortening + lateral facing spine shift
            let torso_len_now = (chest - pelvis).length();
            let foreshorten = (torso_len_now / torso_ref).clamp(0.45, 1.0);
            let foreshorten_pitch = foreshorten.acos() * 0.85;
            let side_pitch = if turn_yaw_deg.abs() > 20.0 {
                ((chest.x - pelvis.x) * yaw_rad.sin().signum() / torso_ref) * 0.65
            } else {
                0.0
            };
            let lean_forward = (foreshorten_pitch + side_pitch + crouch * 0.12).clamp(-0.35, 0.85);

            // Recover chest_twist gently so 2D optical flow noise never causes robotic torso jitter
            let sh_asym = ((shoulder_l.x - chest.x).abs() - (shoulder_r.x - chest.x).abs()) / max_shoulder_w;
            let sh_tilt = ((shoulder_l.y - shoulder_r.y) / max_shoulder_w).clamp(-0.5, 0.5);
            let chest_twist = (sh_asym * 0.85 + sh_tilt * 0.22).clamp(-0.35, 0.35);

            // Recover head_pitch from head-above-chest vertical elevation ratio vs neutral clip reference
            let head_rise = (head.y - chest.y).max(0.0);
            let head_pitch = ((head_rise_ref - head_rise) / (0.38 * head_rise_ref) * 24.0).clamp(-22.0, 28.0);
            let head_roll = (-(head.x - chest.x) / torso_ref * 24.0).clamp(-22.0, 22.0);
            let head_yaw = (-turn_yaw_deg * 0.28).clamp(-40.0, 40.0);

            // Keep stance foot grounded when lowest foot is near floor level (prevents mid-air hovering during perspective shift)
            let lowest_foot_y = foot_l.y.min(foot_r.y);
            let local_floor_y = if (lowest_foot_y - floor_y) < 0.16 * hip_h_ref {
                lowest_foot_y
            } else {
                floor_y
            };

            let arm_l = solve_arm_from_2d(shoulder_l, elbow_l, hand_l, upper_arm_ref, yaw_rad, true);
            let arm_r = solve_arm_from_2d(shoulder_r, elbow_r, hand_r, upper_arm_ref, yaw_rad, false);
            let leg_l = solve_leg_from_2d(pelvis, knee_l, foot_l, local_floor_y, hip_h_ref, torso_ref, yaw_rad, true);
            let leg_r = solve_leg_from_2d(pelvis, knee_r, foot_r, local_floor_y, hip_h_ref, torso_ref, yaw_rad, false);

            keys.push(ControlRigKeyframe {
                t: f.t,
                ease: Some("linear".to_string()),
                pose: ControlRigPose {
                    turn_yaw_deg,
                    crouch,
                    lean_forward,
                    lean_side,
                    chest_twist,
                    hip_sway,
                    head_yaw,
                    head_pitch,
                    head_roll,
                    arm_l,
                    arm_r,
                    leg_l,
                    leg_r,
                    ..Default::default()
                }
                .sanitized(),
                ..Default::default()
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

    /// Compresses dense frame-by-frame marker solves into rhythmic ~0.25s..0.40s keyframe peaks
    /// annotated with anime F-Curve easings (`anime_snap`, `anime_overshoot`, `anime_hold`, `in_out_cubic`).
    pub fn extract_control_rig_keys(&self) -> Vec<ControlRigKeyframe> {
        let n = self.keys.len();
        if n <= 2 {
            return self.keys.clone();
        }
        let pose_dist = |a: &ControlRigPose, b: &ControlRigPose| -> f32 {
            ((a.turn_yaw_deg - b.turn_yaw_deg).abs() / 45.0)
                + (a.crouch - b.crouch).abs() * 1.4
                + (a.lean_forward - b.lean_forward).abs() * 1.1
                + (a.chest_twist - b.chest_twist).abs() * 1.2
                + (a.arm_l.raise - b.arm_l.raise).abs() * 1.5
                + (a.arm_r.raise - b.arm_r.raise).abs() * 1.5
                + (a.arm_l.forward - b.arm_l.forward).abs()
                + (a.arm_r.forward - b.arm_r.forward).abs()
                + (a.leg_l.lift - b.leg_l.lift).abs() * 1.4
                + (a.leg_r.lift - b.leg_r.lift).abs() * 1.4
        };

        let mut motion_score = vec![0.0f32; n];
        for i in 1..(n - 1) {
            let v_prev = pose_dist(&self.keys[i - 1].pose, &self.keys[i].pose);
            let v_next = pose_dist(&self.keys[i].pose, &self.keys[i + 1].pose);
            // Acceleration spike / turning point peak score
            let accel = (v_next - v_prev).abs();
            motion_score[i] = accel + (v_prev + v_next) * 0.35;
        }

        const MIN_STEP_SEC: f32 = 0.25;
        const MAX_STEP_SEC: f32 = 0.40;
        let mut selected = vec![0usize];
        let mut last_idx = 0usize;
        let end_t = self.keys[n - 1].t;

        while last_idx + 1 < n - 1 {
            let cur_t = self.keys[last_idx].t;
            if end_t - cur_t <= MAX_STEP_SEC {
                break;
            }
            let win_lo = cur_t + MIN_STEP_SEC;
            let win_hi = (cur_t + MAX_STEP_SEC).min(end_t - 0.05);
            let mut best_idx = None;
            let mut best_score = -1.0f32;
            for i in (last_idx + 1)..(n - 1) {
                let ti = self.keys[i].t;
                if ti >= win_lo && ti <= win_hi && motion_score[i] > best_score {
                    best_score = motion_score[i];
                    best_idx = Some(i);
                }
            }
            let pick = best_idx.unwrap_or_else(|| {
                // If timestamps are sparser than 0.4s, pick next immediate key past last_idx
                ((last_idx + 1)..(n - 1))
                    .find(|&i| self.keys[i].t >= win_lo)
                    .unwrap_or(last_idx + 1)
            });
            selected.push(pick);
            last_idx = pick;
        }
        selected.push(n - 1);

        selected
            .iter()
            .enumerate()
            .map(|(k, &idx)| {
                let mut kf = self.keys[idx].clone();
                if k == 0 {
                    kf.ease = Some("in_out_cubic".to_string());
                } else {
                    let prev_idx = selected[k - 1];
                    let delta = pose_dist(&self.keys[prev_idx].pose, &kf.pose);
                    kf.ease = Some(
                        if delta > 2.2 {
                            "anime_snap"
                        } else if delta < 0.08 {
                            "anime_hold"
                        } else {
                            "in_out_cubic"
                        }
                        .to_string(),
                    );
                }
                kf
            })
            .collect()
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

    #[test]
    fn marker_solver_recovers_lean_twist_head_pitch_and_extracts_peak_keys() {
        let mut frames = Vec::new();
        for i in 0..31 {
            let t = i as f32 / 30.0;
            let mut f = sample_standing_frame(t, 0.0, i >= 10 && i <= 18);
            if (8..=16).contains(&i) {
                // Forward lean (chest dips closer to pelvis) + asymmetric shoulder twist + chin nod down
                f.markers.insert("chest".into(), vec![0.50, 0.34, 1.0]);
                f.markers.insert("head".into(), vec![0.50, 0.25, 1.0]);
                f.markers.insert("shoulderL".into(), vec![0.64, 0.34, 1.0]);
                f.markers.insert("shoulderR".into(), vec![0.44, 0.36, 1.0]);
            }
            frames.push(f);
        }
        let doc = MarkerTrackDoc {
            version: 1,
            fps: 30.0,
            width: 540,
            height: 960,
            duration: 1.0,
            frames,
        };
        let track = MarkerTrack::from_doc(&doc).expect("track solve");
        let peak = &track.keys[12];
        assert!(peak.pose.lean_forward > 0.25, "expected real lean_forward > 0.25, got {}", peak.pose.lean_forward);
        assert!(peak.pose.chest_twist.abs() > 0.15, "expected real chest_twist, got {}", peak.pose.chest_twist);
        assert!(peak.pose.head_pitch > 5.0, "expected chin nod head_pitch > 5 deg, got {}", peak.pose.head_pitch);

        let compressed = track.extract_control_rig_keys();
        assert!(compressed.len() >= 3 && compressed.len() < track.keys.len(), "expected compacted keyframe peaks (got {})", compressed.len());
        assert!(compressed.iter().any(|k| k.ease.as_deref() == Some("anime_snap") || k.ease.as_deref() == Some("anime_overshoot")));
    }
}
