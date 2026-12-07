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
        for (target_opt, thigh_b, foot_b, prev_slot) in [
            (
                pose.foot_ik_l,
                BoneId::ThighL,
                BoneId::FootL,
                &mut prev_l_planted,
            ),
            (
                pose.foot_ik_r,
                BoneId::ThighR,
                BoneId::FootR,
                &mut prev_r_planted,
            ),
        ] {
            let (pen, slide_opt, clamped, _) = crate::qa::step_foot_ik_kinematics(
                skel,
                target_opt,
                thigh_b,
                foot_b,
                ankle_h,
                max_leg_reach,
                false,
                prev_slot,
            );
            ground_penetration_max_m = ground_penetration_max_m.max(pen);
            if clamped {
                ik_clamp_frames += 1;
            }
            if let Some(slide) = slide_opt {
                ik_foot_drift_max_m = ik_foot_drift_max_m.max(slide);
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionQaGateReport {
    pub schema: String,
    pub clip_id: String,
    pub shortlist_pass: bool,
    pub requires_visual_review: bool,
    pub disclaimer: String,
    pub foot_contact_drift_max_m: f32,
    pub ground_penetration_max_m: f32,
    pub root_displacement_m: f32,
    pub loop_seam_pos_err_m: f32,
    pub loop_seam_rot_err_deg: f32,
    pub joint_limit_violations: usize,
    pub peak_angular_vel_rad_s: f32,
    pub view_agreement_score: Option<f32>,
    pub failing_gates: Vec<String>,
}

/// Evaluates an honest multi-metric motion shortlist gate (passing = candidate shortlist, visual review still required).
pub fn evaluate_motion_qa_gate(
    qa: &MotionKinematicsQa,
    clip: Option<&MotionClipDef>,
    view_agreement_score: Option<f32>,
    expected_loop: bool,
) -> MotionQaGateReport {
    let mut failing = Vec::new();
    if !qa.ik_foot_drift_max_m.is_finite()
        || !qa.ground_penetration_max_m.is_finite()
        || !qa.peak_angular_vel_rad_s.is_finite()
        || !qa.peak_angular_jerk_rad_s3.is_finite()
        || qa.end_effector_rms_vs_ref_m.is_some_and(|v| !v.is_finite())
    {
        failing.push("nonFiniteMotionMetrics".to_string());
    }
    if !qa.passed {
        failing.push("kinematicsQaFailed".to_string());
    }
    if qa.joint_limit_violations > 0 {
        failing.push(format!(
            "jointLimitViolations={}",
            qa.joint_limit_violations
        ));
    }
    if qa.peak_angular_vel_rad_s > G7_MAX_PEAK_ANGULAR_VEL_RAD_S {
        failing.push(format!(
            "peakAngularVel={:.2}rad/s",
            qa.peak_angular_vel_rad_s
        ));
    }
    if qa.ground_penetration_max_m > 0.005 {
        failing.push(format!(
            "groundPenetration={:.4}m (limit 0.005m)",
            qa.ground_penetration_max_m
        ));
    }
    if qa.ik_foot_drift_max_m > 0.05 {
        failing.push(format!(
            "footContactDrift={:.4}m (shortlist limit 0.05m)",
            qa.ik_foot_drift_max_m
        ));
    }
    if let Some(vs) = view_agreement_score {
        if !vs.is_finite() || !(0.0..=1.0).contains(&vs) || vs < 0.70 {
            failing.push(format!("viewAgreement={:.3}", vs));
        }
    }

    let (root_displacement_m, loop_seam_pos_err_m, loop_seam_rot_err_deg) = if let Some(c) = clip {
        let props = RigProportions::anime_hero();
        let p0 = c.sample_pose(0.0, Vec3::ZERO, 0.0, props, 1.0);
        let p_end = c.sample_pose(c.duration_sec, Vec3::ZERO, 0.0, props, 1.0);
        let s0 = WorldSkeleton::solve(&p0, props, 1.0);
        let s_end = WorldSkeleton::solve(&p_end, props, 1.0);
        let root_disp = p_end.root_pos.distance(p0.root_pos);
        let q0: Quat = s0.bone_rot(BoneId::Pelvis);
        let q1: Quat = s_end.bone_rot(BoneId::Pelvis);
        let rot_err_deg = (2.0 * q0.dot(q1).abs().clamp(0.0, 1.0).acos()).to_degrees();
        if expected_loop {
            if root_disp > 0.04 {
                failing.push(format!("loopSeamPosErr={:.4}m", root_disp));
            }
            if rot_err_deg > 12.0 {
                failing.push(format!("loopSeamRotErr={:.2}deg", rot_err_deg));
            }
        }
        (root_disp, root_disp, rot_err_deg)
    } else {
        (0.0, 0.0, 0.0)
    };

    MotionQaGateReport {
        schema: "aetheria.motion_qa_gate.v1".to_string(),
        clip_id: qa.clip_id.clone(),
        shortlist_pass: failing.is_empty(),
        requires_visual_review: true,
        disclaimer: "Numeric shortlist pass only — human/vision inspection of rendered frames is still required.".to_string(),
        foot_contact_drift_max_m: qa.ik_foot_drift_max_m,
        ground_penetration_max_m: qa.ground_penetration_max_m,
        root_displacement_m,
        loop_seam_pos_err_m,
        loop_seam_rot_err_deg,
        joint_limit_violations: qa.joint_limit_violations,
        peak_angular_vel_rad_s: qa.peak_angular_vel_rad_s,
        view_agreement_score,
        failing_gates: failing,
    }
}

/// Evaluates an honest multi-metric shortlist gate from a scene `RigQaReport`.
pub fn evaluate_rig_qa_gate(
    report: &crate::qa::RigQaReport,
    view_agreement_score: Option<f32>,
) -> MotionQaGateReport {
    let mut worst_drift = 0.0f32;
    let mut worst_pen = 0.0f32;
    let mut failing = Vec::new();
    for a in &report.actors {
        worst_drift = worst_drift.max(a.ik_foot_drift_max_m);
        worst_pen = worst_pen.max(a.ground_penetration_max_m);
        if !a.ik_foot_drift_max_m.is_finite()
            || !a.ground_penetration_max_m.is_finite()
            || !a.seam_jump_ratio.is_finite()
        {
            failing.push(format!("{}:nonFiniteMotionMetrics", a.actor_id));
        }
        if a.ik_foot_drift_max_m > 0.05 {
            failing.push(format!(
                "{}:footContactDrift={:.4}m",
                a.actor_id, a.ik_foot_drift_max_m
            ));
        }
        if a.ground_penetration_max_m > 0.005 {
            failing.push(format!(
                "{}:groundPenetration={:.4}m (limit 0.005m)",
                a.actor_id, a.ground_penetration_max_m
            ));
        }
        if a.seam_jump_ratio > 3.5 {
            failing.push(format!(
                "{}:seamJumpRatio={:.2}",
                a.actor_id, a.seam_jump_ratio
            ));
        }
        for issue in &a.issues {
            failing.push(format!("{}:{}", a.actor_id, issue));
        }
    }
    if let Some(vs) = view_agreement_score {
        if !vs.is_finite() || !(0.0..=1.0).contains(&vs) || vs < 0.70 {
            failing.push(format!("viewAgreement={:.3}", vs));
        }
    }
    MotionQaGateReport {
        schema: "aetheria.motion_qa_gate.v1".to_string(),
        clip_id: format!("scene:{}", report.actors.len()),
        shortlist_pass: failing.is_empty(),
        requires_visual_review: true,
        disclaimer: "Numeric shortlist pass only — human/vision inspection of rendered frames is still required.".to_string(),
        foot_contact_drift_max_m: worst_drift,
        ground_penetration_max_m: worst_pen,
        root_displacement_m: 0.0,
        loop_seam_pos_err_m: 0.0,
        loop_seam_rot_err_deg: 0.0,
        joint_limit_violations: 0,
        peak_angular_vel_rad_s: 0.0,
        view_agreement_score,
        failing_gates: failing,
    }
}

pub fn evaluate_motion_clip_qa(
    clip: &MotionClipDef,
    fps: u32,
    props: RigProportions,
    scale: f32,
    ref_fn: Option<&dyn Fn(f32) -> WorldSkeleton>,
) -> MotionKinematicsQa {
    eval_pose_sequence_metrics(
        &clip.id,
        clip.duration_sec,
        fps,
        props,
        scale,
        ref_fn,
        |t| clip.sample_pose(t, Vec3::ZERO, 0.0, props, scale),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::ActorTimelineState;
    use crate::procedural::build_procedural_pose;

    #[test]
    fn motion_gate_rejects_non_finite_metrics_and_uses_kinematics_penetration_limit() {
        let qa = MotionKinematicsQa {
            clip_id: "test".into(),
            sampled_frames: 1,
            ik_foot_drift_max_m: 0.0,
            ground_penetration_max_m: 0.006,
            ik_clamp_frames: 0,
            joint_limit_violations: 0,
            peak_angular_vel_rad_s: 0.0,
            peak_angular_jerk_rad_s3: 0.0,
            end_effector_rms_vs_ref_m: None,
            cpu_pose_hash: String::new(),
            passed: false,
        };
        let gate = evaluate_motion_qa_gate(&qa, None, None, false);
        assert!(!gate.shortlist_pass);
        assert!(gate
            .failing_gates
            .iter()
            .any(|g| g.contains("groundPenetration")));

        let mut invalid = qa;
        invalid.peak_angular_vel_rad_s = f32::NAN;
        let gate = evaluate_motion_qa_gate(&invalid, None, Some(1.1), false);
        assert!(!gate.shortlist_pass);
        assert!(gate
            .failing_gates
            .iter()
            .any(|g| g == "nonFiniteMotionMetrics"));
        assert!(gate
            .failing_gates
            .iter()
            .any(|g| g.contains("viewAgreement")));
    }

    #[test]
    fn g7_and_g8_joy_dance_data_clip_matches_or_beats_code_and_is_deterministic() {
        let clip = MotionClipDef::load_embedded_joy_dance().expect("joy_dance.motion.json");
        let props = RigProportions::anime_hero();

        let code_pose = |t: f32| {
            let tl = ActorTimelineState {
                pos: Vec3::ZERO,
                yaw_deg: 0.0,
                base_action: "joy_dance".into(),
                expr: "happy".into(),
                local_t: t,
                beat_dur: 6.0,
                beat_progress: (t / 6.0).clamp(0.0, 1.0),
                seat_height: 0.30,
                ..Default::default()
            };
            build_procedural_pose(&tl, props, 1.0, t)
        };
        let code_qa =
            eval_pose_sequence_metrics("joy_dance_code", 6.0, 30, props, 1.0, None, code_pose);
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

        let gate_ok = evaluate_motion_qa_gate(&data_qa_1, Some(&clip), Some(0.92), false);
        assert!(gate_ok.requires_visual_review);
        assert_eq!(
            gate_ok.shortlist_pass,
            data_qa_1.passed && data_qa_1.ik_foot_drift_max_m <= 0.05,
            "gate must honor the underlying kinematics result and shortlist gates: {:?}",
            gate_ok.failing_gates
        );

        let gate_bad_view = evaluate_motion_qa_gate(&data_qa_1, Some(&clip), Some(0.45), false);
        assert!(!gate_bad_view.shortlist_pass);
        assert!(gate_bad_view
            .failing_gates
            .iter()
            .any(|g| g.contains("viewAgreement")));

        let mut failed_kinematics = data_qa_1.clone();
        failed_kinematics.passed = false;
        assert!(
            !evaluate_motion_qa_gate(&failed_kinematics, Some(&clip), Some(0.92), false)
                .shortlist_pass
        );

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
