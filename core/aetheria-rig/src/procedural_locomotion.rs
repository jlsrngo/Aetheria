//! Locomotion gait biomechanics (`walk`, `run`, `sneak`): speed-matched zero-slip stance,
//! C∞ anti-jitter cosine swing, delayed S-curve spine wave, and airborne flight phase.

use crate::motion::ActorTimelineState;
use crate::physics::volume_preserving_squash;
use crate::skeleton::{BoneId, FootIkTarget, RigProportions, SkeletonPose};
use glam::{Quat, Vec3};
use std::f32::consts::{PI, TAU};

/// Exact analytic lowest-point shoe offset below ankle for a given foot pitch (adapted from
/// Agent Sprite Forge `foot_offset(angle)`), guaranteeing smooth floor contact during heel-strike
/// and toe push-off with zero vertical pops or ground clipping.
fn shoe_ground_ankle_y(pitch_rad: f32, ankle_h: f32, scale: f32) -> f32 {
    let sp = pitch_rad.sin();
    let cp = pitch_rad.cos();
    let cy = ankle_h * 0.15;
    let cz = 0.036 * scale;
    let ry = ankle_h * 0.85;
    let rz = 0.105 * scale;
    let lowest = cz * sp + cy * cp + (ry * ry * cp * cp + rz * rz * sp * sp).sqrt();
    lowest.max(ankle_h)
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0).max(1e-5)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Applies `walk`, `run`, or `sneak` locomotion pose directly onto `pose`.
pub(crate) fn apply_locomotion_pose(
    pose: &mut SkeletonPose,
    st: &ActorTimelineState,
    props: RigProportions,
    scale: f32,
    yaw_rad: f32,
    rot: Quat,
    ankle_h: f32,
) {
    let is_run = st.base_action.eq_ignore_ascii_case("run");
    let is_sneak = st.base_action.eq_ignore_ascii_case("sneak");

    // True anime/cartoon locomotion gait timing:
    // - Walk: 60% stance / 40% swing -> 10% smooth double-support
    // - Sneak: 64% stance / 36% swing -> deliberate creeping transfer
    // - Run: 36% stance / 64% swing -> 14% pure airborne FLIGHT phase on every step
    let stance_frac: f32 = if is_run {
        0.36
    } else if is_sneak {
        0.64
    } else {
        0.60
    };

    // Proportion-aware scale factor (`1.0` for Chibi 0.53m legs, `1.5` for Anime Hero 0.80m legs)
    let leg_ratio = ((props.thigh_len + props.shin_len) / 0.530).clamp(0.7, 2.0);
    let s_leg = scale * leg_ratio;

    // Speed-coupled stride with exact zero-slip lock during flat stance
    let desired_half_stride = if is_run {
        (0.205 + (st.move_speed / leg_ratio - 1.20).clamp(-0.30, 1.20) * 0.04) * s_leg
    } else if is_sneak {
        0.155 * s_leg
    } else {
        (0.180 + (st.move_speed / leg_ratio - 0.55).clamp(-0.20, 0.70) * 0.095) * s_leg
    };

    let (target_freq, half_stride) = if st.move_speed > 0.08 {
        let raw_freq = (st.move_speed * stance_frac) / (2.0 * desired_half_stride);
        let freq = raw_freq.clamp(
            if is_run { 1.30 } else { 0.72 },
            if is_run { 2.55 } else { 1.52 },
        );
        let exact_half = ((st.move_speed * stance_frac) / (2.0 * freq))
            .clamp(0.08 * s_leg, if is_run { 0.235 } else { 0.255 } * s_leg);
        (freq, exact_half)
    } else {
        let freq = if is_run {
            1.85
        } else if is_sneak {
            0.88
        } else {
            1.02
        };
        (freq, desired_half_stride)
    };

    // Start from mid-stance passing (`0.56 * PI`) so idle -> walk/run steps out naturally
    let phase = (st.local_t * target_freq * TAU + 0.56 * PI) % TAU;

    // Lively cartoon/anime vertical bounce & airborne flight
    let vert_wave = if is_run {
        -(phase * 2.0 - 0.35).sin()
    } else {
        -(phase * 2.0 + 0.68).sin()
    };
    let (base_y, bob_amp) = if is_run {
        (-0.032 * leg_ratio, 0.046 * leg_ratio)
    } else if is_sneak {
        (-0.076 * leg_ratio, 0.018 * leg_ratio)
    } else {
        (-0.002 * leg_ratio, 0.018 * leg_ratio)
    };
    pose.squash_stretch = volume_preserving_squash(
        1.0 + vert_wave * if is_run { 0.045 } else { 0.016 },
    );

    // Lateral weight shift over active support foot
    let support_wave = (phase - 0.15).sin();
    let lateral_sway = -support_wave * if is_run { 0.018 } else { 0.028 } * leg_ratio;
    let forward_surge = -(phase * 2.0 + 0.30).cos() * if is_run { 0.032 } else { 0.014 } * leg_ratio;
    pose.pelvis_offset = Vec3::new(lateral_sway, base_y + vert_wave * bob_amp, forward_surge);

    // Expressive spine wave (delayed S-curve overlap: Pelvis -> Lower -> Upper -> Neck -> Head)
    let hip_twist = phase.cos() * if is_run { 0.28 } else { 0.165 };
    let hip_roll = -support_wave * if is_run { 0.085 } else { 0.078 };
    let hip_pitch = if is_run {
        0.14 + (phase * 2.0 + 0.25).cos() * 0.055
    } else {
        0.03 + (phase * 2.0 + 0.25).cos() * 0.032
    };
    pose.set_euler(BoneId::Pelvis, hip_pitch, hip_twist, hip_roll);

    let forward_lean = if is_run {
        0.29
    } else if is_sneak {
        0.24
    } else {
        0.085
    };
    let sp_lo_wave = -(phase * 2.0 + 0.40).sin();
    let sp_up_wave = -(phase * 2.0 + 0.12).sin();
    let chest_twist = -(phase - 0.14).cos() * if is_run { 0.34 } else { 0.20 };
    let chest_roll = (phase - 0.30).sin() * if is_run { 0.065 } else { 0.062 };

    pose.set_euler(
        BoneId::SpineLower,
        forward_lean * 0.62 - hip_pitch * 0.35 + sp_lo_wave * if is_run { 0.055 } else { 0.028 },
        -hip_twist * 0.55,
        -hip_roll * 0.45,
    );
    pose.set_euler(
        BoneId::SpineUpper,
        forward_lean * 0.42 + sp_up_wave * if is_run { 0.065 } else { 0.036 },
        chest_twist,
        chest_roll,
    );

    let head_nod = -((phase * 2.0 - 0.38).sin()) * if is_run { 0.085 } else { 0.052 };
    let head_tilt = (phase - 0.42).sin() * if is_run { 0.055 } else { 0.058 };
    let head_counter_yaw = -chest_twist * 0.58 - hip_twist * 0.22;
    pose.set_euler(
        BoneId::Neck,
        -forward_lean * 0.38 + head_nod * 0.35,
        head_counter_yaw * 0.45,
        -chest_roll * 0.35,
    );
    pose.set_euler(
        BoneId::Head,
        -forward_lean * 0.56 + head_nod,
        head_counter_yaw * 0.55,
        head_tilt,
    );

    // C∞ anti-jitter foot trajectory
    let walk_hip_w = props.hip_half_width * scale * if is_run { 0.64 } else { 0.78 };
    let swing_lift = if is_run {
        0.155 * s_leg
    } else if is_sneak {
        0.048 * s_leg
    } else {
        0.056 * s_leg
    };
    let heel_strike_pitch: f32 = if is_run { -0.28 } else { -0.34 };
    let toe_off_pitch: f32 = if is_run { 0.68 } else { 0.48 };
    let z_center_bias = if is_run { 0.028 } else { 0.014 } * s_leg;

    let y_heel_contact = shoe_ground_ankle_y(heel_strike_pitch, ankle_h, scale);
    let y_toe_release = shoe_ground_ankle_y(toe_off_pitch, ankle_h, scale);

    let foot_fn = |ph: f32, side: f32| -> FootIkTarget {
        let p = ph.rem_euclid(TAU) / TAU;
        if p < stance_frac {
            let u = p / stance_frac;
            let z = z_center_bias + half_stride * (1.0 - 2.0 * u);

            let heel_blend = 1.0 - smoothstep(0.0, 0.20, u);
            let toe_blend = smoothstep(0.66, 1.0, u);
            let pitch = heel_strike_pitch * heel_blend + toe_off_pitch * toe_blend;
            let y = shoe_ground_ankle_y(pitch, ankle_h, scale);
            let is_flat = u >= 0.20 && u <= 0.66;

            FootIkTarget {
                world_pos: st.pos + rot * Vec3::new(side * walk_hip_w, y, z),
                ground_locked: is_flat,
                foot_yaw_rad: yaw_rad + side * 0.05,
                foot_pitch_rad: pitch,
            }
        } else {
            let u = (p - stance_frac) / (1.0 - stance_frac);
            let z_start = z_center_bias - half_stride;
            let z_end = z_center_bias + half_stride;

            // Single C∞ cosine ease (strictly monotonic 0 -> 1, zero backward jump/jitter)
            let z_ease = 0.5 - 0.5 * (u * PI).cos();
            let z = z_start + (z_end - z_start) * z_ease;

            let y_base = y_toe_release * (1.0 - u) + y_heel_contact * u;
            let arch = (u * PI).sin() * (1.16 - 0.32 * u);
            let y = y_base + arch * swing_lift;

            let s_pitch = 0.5 - 0.5 * (u * PI).cos();
            let mid_relax = -0.10 * (u * PI).sin();
            let pitch = toe_off_pitch * (1.0 - s_pitch) + heel_strike_pitch * s_pitch + mid_relax;
            let lateral_clear = side * (walk_hip_w + (u * PI).sin() * 0.012 * scale);

            FootIkTarget {
                world_pos: st.pos + rot * Vec3::new(lateral_clear, y, z),
                ground_locked: false,
                foot_yaw_rad: yaw_rad + side * 0.05,
                foot_pitch_rad: pitch,
            }
        }
    };

    pose.foot_ik_l = Some(foot_fn(phase, -1.0));
    pose.foot_ik_r = Some(foot_fn(phase + PI, 1.0));

    // Contra-lateral arm swing with clavicle pump & overlapping forearm lag
    let arm_amp = if is_run {
        1.18
    } else if is_sneak {
        0.34
    } else {
        0.72
    };
    let arm_fwd_bias = if is_run { -0.14 } else { -0.07 };
    let arm_phase = phase - 0.14;
    let arm_l = arm_fwd_bias + arm_phase.cos() * arm_amp;
    let arm_r = arm_fwd_bias - arm_phase.cos() * arm_amp;

    let fwd_l = (-((phase - 0.48).cos()) * 0.5 + 0.5).clamp(0.0, 1.0);
    let fwd_r = (((phase - 0.48).cos()) * 0.5 + 0.5).clamp(0.0, 1.0);
    let elbow_min = if is_run { -1.25 } else { -0.22 };
    let elbow_add = if is_run { -0.55 } else { -0.56 };

    let arm_out_base = if is_run { 0.18 } else { 0.16 };
    let arm_in_carry = if is_run { 0.04 } else { 0.01 };

    pose.set_euler(BoneId::ClavicleL, 0.0, -arm_l * 0.18, -0.04 + fwd_l * 0.04);
    pose.set_euler(
        BoneId::UpperArmL,
        arm_l,
        arm_l * 0.18 + fwd_l * if is_run { 0.04 } else { 0.01 },
        -arm_out_base + fwd_l * arm_in_carry,
    );
    pose.set_euler(
        BoneId::ForeArmL,
        elbow_min + fwd_l * elbow_add,
        0.0,
        (if is_run { 0.08 } else { 0.02 }) * fwd_l,
    );

    pose.set_euler(BoneId::ClavicleR, 0.0, arm_r * 0.18, 0.04 - fwd_r * 0.04);
    pose.set_euler(
        BoneId::UpperArmR,
        arm_r,
        -arm_r * 0.18 - fwd_r * if is_run { 0.04 } else { 0.01 },
        arm_out_base - fwd_r * arm_in_carry,
    );
    pose.set_euler(
        BoneId::ForeArmR,
        elbow_min + fwd_r * elbow_add,
        0.0,
        -(if is_run { 0.08 } else { 0.02 }) * fwd_r,
    );
}

#[cfg(test)]
mod tests {
    use crate::motion::ActorTimelineState;
    use crate::procedural::build_procedural_pose;
    use crate::skeleton::{BoneId, RigProportions, WorldSkeleton};
    use glam::Vec3;

    fn make_walk_state(t: f32, speed: f32) -> ActorTimelineState {
        ActorTimelineState {
            pos: Vec3::new(0.0, 0.0, t * speed),
            yaw_deg: 0.0,
            base_action: "walk".to_string(),
            upper_action: None,
            upper_weight: 0.0,
            local_t: t,
            beat_dur: 5.0,
            beat_progress: (t / 5.0).clamp(0.0, 1.0),
            move_speed: speed,
            seat_height: 0.28,
            expr: "senang".to_string(),
            look_at: [0.0, 0.0],
            bvh_path: None,
            motion_clip: None,
            speaking: false,
            hand_pose: None,
            hand_l_pose: None,
            hand_r_pose: None,
            focus_target: None,
            reach_prop: None,
            reach_hand: None,
        }
    }

    #[test]
    fn human_walk_is_contralateral_zero_slip_and_upright() {
        let props = RigProportions::default();
        let speed = 0.65f32;
        let mut max_flat_slip = 0.0f32;
        let mut prev_l_locked: Option<Vec3> = None;
        let mut saw_double_support = false;
        let mut min_stance_knee_bend_deg = 180.0f32;
        let mut saw_contralateral_peak = false;
        let mut saw_weight_shift_over_left = false;

        for step in 0..120 {
            let t = step as f32 / 60.0;
            let st = make_walk_state(t, speed);
            let pose = build_procedural_pose(&st, props, 1.0, t);
            let skel = WorldSkeleton::solve(&pose, props, 1.0);

            let fl = pose.foot_ik_l.expect("foot_ik_l");
            let fr = pose.foot_ik_r.expect("foot_ik_r");

            if fl.ground_locked {
                if let Some(prev) = prev_l_locked {
                    let slip = (fl.world_pos.z - prev.z).abs();
                    max_flat_slip = max_flat_slip.max(slip);
                }
                prev_l_locked = Some(fl.world_pos);
            } else {
                prev_l_locked = None;
            }

            if fl.world_pos.y < props.ankle_height + 0.045
                && fr.world_pos.y < props.ankle_height + 0.045
                && (fl.world_pos.z - fr.world_pos.z).abs() > 0.20
            {
                saw_double_support = true;
            }

            let foot_diff_z = skel.bone_pos(BoneId::FootL).z - skel.bone_pos(BoneId::FootR).z;
            let hand_diff_z = skel.bone_pos(BoneId::HandR).z - skel.bone_pos(BoneId::HandL).z;
            if foot_diff_z > 0.25 {
                assert!(
                    hand_diff_z > 0.06,
                    "expected contra-lateral swing (HandR ahead of HandL when FootL ahead of FootR): foot_diff={:.3}, hand_diff={:.3} at t={:.3}",
                    foot_diff_z,
                    hand_diff_z,
                    t
                );
                saw_contralateral_peak = true;
            }

            if fl.ground_locked && (fl.world_pos.z - st.pos.z).abs() < 0.06 {
                let thigh = (skel.bone_pos(BoneId::ShinL) - skel.bone_pos(BoneId::ThighL)).normalize();
                let shin = (skel.bone_pos(BoneId::FootL) - skel.bone_pos(BoneId::ShinL)).normalize();
                let bend_deg = thigh.dot(shin).clamp(-1.0, 1.0).acos().to_degrees();
                min_stance_knee_bend_deg = min_stance_knee_bend_deg.min(bend_deg);

                if skel.bone_pos(BoneId::Pelvis).x < -0.008 {
                    saw_weight_shift_over_left = true;
                }
            }
        }

        assert!(max_flat_slip < 0.001, "stance foot slipped {:.5}m (>1mm)", max_flat_slip);
        assert!(saw_double_support, "expected true double-support overlap");
        assert!(saw_contralateral_peak, "expected contra-lateral peak sample");
        assert!(
            min_stance_knee_bend_deg < 18.0,
            "expected upright straight stance leg (<18° bend), got {:.1}°",
            min_stance_knee_bend_deg
        );
        assert!(
            saw_weight_shift_over_left,
            "expected pelvis lateral weight shift toward -X over Left stance foot"
        );
    }

    #[test]
    fn walk_and_run_have_zero_foot_jitter_and_run_has_true_airborne_flight() {
        let props = RigProportions::default();
        for (action, speed, expect_flight) in [("walk", 0.72f32, false), ("run", 1.55f32, true)] {
            let mut prev_l_local_z: Option<f32> = None;
            let mut prev_l_was_swing = false;
            let mut max_foot_step = 0.0f32;
            let mut prev_l_local: Option<Vec3> = None;
            let mut saw_airborne_flight = false;

            for step in 0..240 {
                let t = step as f32 / 120.0;
                let mut st = make_walk_state(t, speed);
                st.base_action = action.to_string();
                let pose = build_procedural_pose(&st, props, 1.0, t);
                let skel = WorldSkeleton::solve(&pose, props, 1.0);

                let fl = pose.foot_ik_l.expect("foot_ik_l");
                let _ = pose.foot_ik_r.expect("foot_ik_r");
                let fl_local = fl.world_pos - st.pos;

                let swing_thresh = if action == "run" { 0.078 } else { 0.052 };
                let is_swing = !fl.ground_locked && fl.world_pos.y > props.ankle_height + swing_thresh;
                if is_swing && prev_l_was_swing {
                    if let Some(pz) = prev_l_local_z {
                        assert!(
                            fl_local.z >= pz - 0.002,
                            "{} foot jittered backward during swing at t={:.3}: prev_z={:.4} cur_z={:.4}",
                            action,
                            t,
                            pz,
                            fl_local.z
                        );
                    }
                }
                if let Some(p_prev) = prev_l_local {
                    max_foot_step = max_foot_step.max(fl_local.distance(p_prev));
                }
                prev_l_local = Some(fl_local);
                prev_l_local_z = Some(fl_local.z);
                prev_l_was_swing = is_swing;

                let yl = skel.bone_pos(BoneId::FootL).y;
                let yr = skel.bone_pos(BoneId::FootR).y;
                if yl > props.ankle_height + 0.025 && yr > props.ankle_height + 0.025 {
                    saw_airborne_flight = true;
                }
            }

            assert!(
                max_foot_step < 0.032,
                "{} had single-frame foot teleport/jitter ({:.4}m at 120fps)",
                action,
                max_foot_step
            );
            if expect_flight {
                assert!(saw_airborne_flight, "run must exhibit true airborne flight phase");
            }
        }
    }
}
