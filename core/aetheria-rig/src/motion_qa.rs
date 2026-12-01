//! Pure-CPU numeric kinematics QA for data-driven motion clips (Prompt 21 M2 G7/G8).
//!
//! Produces a compact JSON report (`<= 4 KiB`) with zero GPU dependency so an LLM can diagnose
//! and refine authored motion directly from biomechanical numbers:
//! - `ikFootDriftMaxM`, `groundPenetrationMaxM`, `ikClampFrames`
//! - `jointLimitViolations` (frames with any anatomical elbow/knee limit violation)
//! - `peakAngularVelRadS` (G7 limit `<= 14.0 rad/s`)
//! - `peakAngularJerkRadS3` (reported)
//! - `endEffectorRmsVsRefM` (optional RMS vs reference trajectory, reported)
//! - `cpuPoseHash` (FNV-1a 64-bit hash across 8 fixed timestamps for G8 CPU determinism)

use crate::motion_clip_def::MotionClipDef;
use crate::skeleton::{BoneId, RigProportions, SkeletonPose, WorldSkeleton};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

pub const G7_MAX_PEAK_ANGULAR_VEL_RAD_S: f32 = 14.0;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionKinematicsQa {
    pub clip_id: String,
    pub sampled_frames: usize,
    pub ik_foot_drift_max_m: f32,
    pub ground_penetration_max_m: f32,
    pub ik_clamp_frames: usize,
    pub joint_limit_violations: usize,
    pub peak_angular_vel_rad_s: f32,
    pub peak_angular_jerk_rad_s3: f32,
    pub end_effector_rms_vs_ref_m: Option<f32>,
    pub cpu_pose_hash: String,
    pub passed: bool,
}

fn eval_pose_sequence_metrics<F>(
    clip_id: &str,
    duration_sec: f32,
    fps: u32,
    props: RigProportions,
    scale: f32,
    ref_fn: Option<&dyn Fn(f32) -> WorldSkeleton>,
    sample_fn: F,
) -> MotionKinematicsQa
where
    F: Fn(f32) -> SkeletonPose,
{
    let n = ((duration_sec * fps as f32).round() as usize).max(2);
    let dt = (1.0 / fps.max(1) as f32).max(1e-4);
    let ankle_h = props.ankle_height * scale;
    let max_leg_reach = (props.thigh_len + props.shin_len) * scale * 0.998;

    let mut skels = Vec::with_capacity(n);
    let mut poses = Vec::with_capacity(n);
    for i in 0..n {
        let t = (i as f32 / (n - 1) as f32) * duration_sec;
        let pose = sample_fn(t);
        let skel = WorldSkeleton::solve(&pose, props, scale);
        poses.push(pose);
        skels.push(skel);
    }

    let mut ik_foot_drift_max_m = 0.0f32;
    let mut ground_penetration_max_m = 0.0f32;
    let mut ik_clamp_frames = 0usize;
    let mut joint_limit_violations = 0usize;
    let mut prev_l_planted: Option<Vec3> = None;
    let mut prev_r_planted: Option<Vec3> = None;

    for i in 0..n {
        let skel = &skels[i];
        let pose = &poses[i];
        let fl = skel.bone_pos(BoneId::FootL);
        let fr = skel.bone_pos(BoneId::FootR);
        ground_penetration_max_m = ground_penetration_max_m
            .max((ankle_h - fl.y).max(0.0))
            .max((ankle_h - fr.y).max(0.0));

        if let Some(t_l) = pose.foot_ik_l {
            if t_l.ground_locked {
                if let Some(prev) = prev_l_planted {
                    let slide = Vec3::new(fl.x - prev.x, 0.0, fl.z - prev.z).length();
                    ik_foot_drift_max_m = ik_foot_drift_max_m.max(slide);
                }
                prev_l_planted = Some(fl);
            } else {
                prev_l_planted = None;
            }
            if (t_l.world_pos - skel.bone_pos(BoneId::ThighL)).length() > max_leg_reach {
                ik_clamp_frames += 1;
            }
        }
        if let Some(t_r) = pose.foot_ik_r {
            if t_r.ground_locked {
                if let Some(prev) = prev_r_planted {
                    let slide = Vec3::new(fr.x - prev.x, 0.0, fr.z - prev.z).length();
                    ik_foot_drift_max_m = ik_foot_drift_max_m.max(slide);
                }
                prev_r_planted = Some(fr);
            } else {
                prev_r_planted = None;
            }
            if (t_r.world_pos - skel.bone_pos(BoneId::ThighR)).length() > max_leg_reach {
                ik_clamp_frames += 1;
            }
        }

        // Check anatomical elbow/knee hinge limits [0 deg, 145 deg] + finiteness
        let mut frame_bad = skel.world_pos.iter().any(|p| !p.is_finite());
        for (parent, child) in [
            (BoneId::UpperArmL, BoneId::ForeArmL),
            (BoneId::UpperArmR, BoneId::ForeArmR),
            (BoneId::ThighL, BoneId::ShinL),
            (BoneId::ThighR, BoneId::ShinR),
        ] {
            let rel = (skel.bone_rot(parent).inverse() * skel.bone_rot(child)).normalize();
            let ang_deg = rel.to_axis_angle().1.to_degrees().abs();
            if !ang_deg.is_finite() || ang_deg > 145.0 {
                frame_bad = true;
            }
        }
        if frame_bad {
            joint_limit_violations += 1;
        }
    }

    // Peak angular velocity (rad/s) and peak angular jerk (rad/s^3) across tracked bones
    let tracked = [
        BoneId::Pelvis,
        BoneId::SpineUpper,
        BoneId::Head,
        BoneId::UpperArmL,
        BoneId::ForeArmL,
        BoneId::UpperArmR,
        BoneId::ForeArmR,
        BoneId::ThighL,
        BoneId::ShinL,
        BoneId::ThighR,
        BoneId::ShinR,
    ];
    let mut peak_vel = 0.0f32;
    let mut peak_jerk = 0.0f32;
    for b in tracked {
        let mut vels = Vec::with_capacity(n.saturating_sub(1));
        for i in 1..n {
            let q0: Quat = skels[i - 1].bone_rot(b);
            let q1: Quat = skels[i].bone_rot(b);
            let dot = q0.dot(q1).abs().clamp(0.0, 1.0);
            let omega = (2.0 * dot.acos()) / dt;
            peak_vel = peak_vel.max(omega);
            vels.push(omega);
        }
        if vels.len() >= 3 {
            for i in 1..(vels.len() - 1) {
                let a0 = (vels[i] - vels[i - 1]) / dt;
                let a1 = (vels[i + 1] - vels[i]) / dt;
                let jerk = ((a1 - a0) / dt).abs();
                peak_jerk = peak_jerk.max(jerk);
            }
        }
    }

    // Optional end-effector RMS vs reference trajectory (hands + feet)
    let end_effector_rms_vs_ref_m = ref_fn.map(|rf| {
        let effectors = [BoneId::HandL, BoneId::HandR, BoneId::FootL, BoneId::FootR];
        let mut sum_sq = 0.0f64;
        let mut cnt = 0usize;
        for i in 0..n {
            let t = (i as f32 / (n - 1) as f32) * duration_sec;
            let rskel = rf(t);
            for b in effectors {
                let d = (skels[i].bone_pos(b) - rskel.bone_pos(b)).length() as f64;
                sum_sq += d * d;
                cnt += 1;
            }
        }
        (sum_sq / cnt.max(1) as f64).sqrt() as f32
    });

    // G8 deterministic CPU hash across 8 fixed timestamps
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for k in 0..8 {
        let idx = (k * (n - 1)) / 7;
        for p in &skels[idx].world_pos {
            for c in p.to_array() {
                let q = (c * 10000.0).round() as i32;
                for b in q.to_le_bytes() {
                    hash ^= b as u64;
                    hash = hash.wrapping_mul(0x0100_0000_01b3);
                }
            }
        }
    }

    let passed = joint_limit_violations == 0
        && peak_vel <= G7_MAX_PEAK_ANGULAR_VEL_RAD_S
        && ground_penetration_max_m <= 0.005;

    MotionKinematicsQa {
        clip_id: clip_id.to_string(),
        sampled_frames: n,
        ik_foot_drift_max_m,
        ground_penetration_max_m,
        ik_clamp_frames,
        joint_limit_violations,
        peak_angular_vel_rad_s: peak_vel,
        peak_angular_jerk_rad_s3: peak_jerk,
        end_effector_rms_vs_ref_m,
        cpu_pose_hash: format!("{hash:016x}"),
        passed,
    }
}

pub fn evaluate_motion_clip_qa(
    clip: &MotionClipDef,
    fps: u32,
    props: RigProportions,
    scale: f32,
    ref_fn: Option<&dyn Fn(f32) -> WorldSkeleton>,
) -> MotionKinematicsQa {
    eval_pose_sequence_metrics(&clip.id, clip.duration_sec, fps, props, scale, ref_fn, |t| {
        clip.sample_pose(t, Vec3::ZERO, 0.0, props, scale)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::ActorTimelineState;
    use crate::procedural::build_procedural_pose;

    #[test]
    fn g7_and_g8_joy_dance_data_clip_matches_or_beats_code_and_is_deterministic() {
        let clip = MotionClipDef::load_embedded_joy_dance().expect("joy_dance.motion.json");
        let props = RigProportions::anime_hero();

        let code_pose = |t: f32| {
            let tl = ActorTimelineState {
                pos: Vec3::ZERO,
                yaw_deg: 0.0,
                base_action: "joy_dance".into(),
                upper_action: None,
                upper_weight: 0.0,
                bvh_path: None,
                motion_clip: None,
                expr: "happy".into(),
                speaking: false,
                hand_pose: None,
                hand_l_pose: None,
                hand_r_pose: None,
                look_at: [0.0, 0.0],
                local_t: t,
                beat_dur: 6.0,
                beat_progress: (t / 6.0).clamp(0.0, 1.0),
                move_speed: 0.0,
                seat_height: 0.30,
                focus_target: None,
                reach_prop: None,
                reach_hand: None,
            };
            build_procedural_pose(&tl, props, 1.0, t)
        };
        let code_qa = eval_pose_sequence_metrics("joy_dance_code", 6.0, 30, props, 1.0, None, code_pose);
        let ref_skel = |t: f32| WorldSkeleton::solve(&code_pose(t), props, 1.0);
        let data_qa_1 = evaluate_motion_clip_qa(&clip, 30, props, 1.0, Some(&ref_skel));
        let data_qa_2 = evaluate_motion_clip_qa(&clip, 30, props, 1.0, Some(&ref_skel));

        // G8: CPU determinism
        assert_eq!(data_qa_1.cpu_pose_hash, data_qa_2.cpu_pose_hash);
        // G6: JSON QA payload <= 4 KiB
        let json_len = serde_json::to_string(&data_qa_1).unwrap().len();
        assert!(json_len <= 4096, "QA JSON {} bytes > 4096", json_len);
        // G7: Data clip not worse than code + joint limits 0 + peak vel <= 14 rad/s
        assert_eq!(data_qa_1.joint_limit_violations, 0);
        assert!(
            data_qa_1.peak_angular_vel_rad_s <= G7_MAX_PEAK_ANGULAR_VEL_RAD_S,
            "peak vel {} > {}",
            data_qa_1.peak_angular_vel_rad_s,
            G7_MAX_PEAK_ANGULAR_VEL_RAD_S
        );
        assert!(data_qa_1.ground_penetration_max_m <= code_qa.ground_penetration_max_m + 1e-4);
        assert!(data_qa_1.ik_clamp_frames <= code_qa.ik_clamp_frames);
        println!(
            "G7_REPORT: data(drift={:.4}m, pen={:.4}m, clamp={}, viol={}, peakVel={:.2}rad/s, peakJerk={:.1}, rms={:.3}m, hash={}) vs code(drift={:.4}m, pen={:.4}m, clamp={}, peakVel={:.2}rad/s)",
            data_qa_1.ik_foot_drift_max_m,
            data_qa_1.ground_penetration_max_m,
            data_qa_1.ik_clamp_frames,
            data_qa_1.joint_limit_violations,
            data_qa_1.peak_angular_vel_rad_s,
            data_qa_1.peak_angular_jerk_rad_s3,
            data_qa_1.end_effector_rms_vs_ref_m.unwrap_or(0.0),
            data_qa_1.cpu_pose_hash,
            code_qa.ik_foot_drift_max_m,
            code_qa.ground_penetration_max_m,
            code_qa.ik_clamp_frames,
            code_qa.peak_angular_vel_rad_s
        );
    }
}
