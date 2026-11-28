//! Studio-grade procedural 3-layer biomechanics generators:
//! - True 4-phase Contact -> Down -> Passing -> Up upright walk/run/sneak with speed-matched stride,
//!   dynamic hip sway/tilt, shoulder counter-rotation, overlapping forearm drag, and heel-to-toe roll.
//! - Anticipation + Cushioned Squash/Settle + Living Idle for `sit_front`, `stand_up`, `turn`, and `stand_then_turn_360`.
//! - Weight-shifted full-body upper overrides (`wave`, `point`, `shrug`, `think_chin`, `talk_gesture`).

use crate::motion::{eval_ease, ActorTimelineState};
use crate::skeleton::{BoneId, FootIkTarget, RigProportions, SkeletonPose};
use glam::{Quat, Vec3};
use std::f32::consts::{PI, TAU};

/// Builds a complete 2-layer blended `SkeletonPose` (Base + Upper Override) for an actor at time `t`.
pub fn build_procedural_pose(
    st: &ActorTimelineState,
    props: RigProportions,
    scale: f32,
    global_t: f32,
) -> SkeletonPose {
    let mut base = build_base_pose(st, props, scale, global_t);
    if let Some(ref upper_name) = st.upper_action {
        let upper = build_upper_override(upper_name, st.local_t, global_t);
        let w = st.upper_weight.clamp(0.0, 1.0);
        base.blend_upper(&upper, w);
        // Full-body weight-shift & joyful bounce during expressive upper gestures (prevents frozen lower torso!)
        if upper_name.eq_ignore_ascii_case("wave") && st.base_action.eq_ignore_ascii_case("idle") {
            let bounce = (st.local_t * 4.75 * PI).sin().abs() * 0.012;
            base.pelvis_offset += Vec3::new(-0.022 * w, bounce * w, 0.0);
            let hip_q = Quat::from_euler(glam::EulerRot::YXZ, 0.06 * w, 0.0, -0.05 * w);
            base.local_rot[BoneId::Pelvis.idx()] = (base.local_rot[BoneId::Pelvis.idx()] * hip_q).normalize();
            let sp_q = Quat::from_euler(glam::EulerRot::YXZ, 0.05 * w, -0.03 * w, -0.07 * w);
            base.local_rot[BoneId::SpineLower.idx()] = (base.local_rot[BoneId::SpineLower.idx()] * sp_q).normalize();
        }
    } else if st.speaking {
        let talk = build_upper_override("talk_gesture", st.local_t, global_t);
        base.blend_upper(&talk, 0.55);
    }
    base
}

fn planted_feet(
    root_pos: Vec3,
    yaw_rad: f32,
    props: RigProportions,
    scale: f32,
    z_shift: f32,
) -> (FootIkTarget, FootIkTarget) {
    let rot = Quat::from_rotation_y(yaw_rad);
    let hip_w = props.hip_half_width * scale * 1.06;
    let ankle_h = props.ankle_height * scale;
    let fl = FootIkTarget {
        world_pos: root_pos + rot * Vec3::new(-hip_w, ankle_h, z_shift * scale),
        ground_locked: true,
        foot_yaw_rad: yaw_rad,
        foot_pitch_rad: 0.0,
    };
    let fr = FootIkTarget {
        world_pos: root_pos + rot * Vec3::new(hip_w, ankle_h, z_shift * scale),
        ground_locked: true,
        foot_yaw_rad: yaw_rad,
        foot_pitch_rad: 0.0,
    };
    (fl, fr)
}

fn build_base_pose(
    st: &ActorTimelineState,
    props: RigProportions,
    scale: f32,
    global_t: f32,
) -> SkeletonPose {
    let yaw_rad = st.yaw_deg.to_radians();
    let mut pose = SkeletonPose {
        root_pos: st.pos,
        root_yaw_rad: yaw_rad,
        ..Default::default()
    };
    let breath = (global_t * 2.1).sin();
    let ankle_h = props.ankle_height * scale;
    let rot = Quat::from_rotation_y(yaw_rad);
    let hip_w = props.hip_half_width * scale * 1.04;

    match st.base_action.trim().to_ascii_lowercase().as_str() {
        "walk" | "run" | "sneak" => {
            let is_run = st.base_action.eq_ignore_ascii_case("run");
            let is_sneak = st.base_action.eq_ignore_ascii_case("sneak");

            // Bold, natural stride matched 1:1 to travel speed so stance foot has ZERO ground slip
            let stride = if is_run {
                0.235 * scale
            } else if is_sneak {
                0.155 * scale
            } else {
                0.195 * scale
            };
            let target_freq = if st.move_speed > 0.08 {
                (st.move_speed / (stride * 3.6)).clamp(0.75, if is_run { 2.4 } else { 1.45 })
            } else if is_run {
                2.1
            } else if is_sneak {
                0.95
            } else {
                1.18
            };
            let lift_h = if is_run {
                0.135 * scale
            } else if is_sneak {
                0.065 * scale
            } else {
                0.098 * scale
            };

            let phase = (st.local_t * target_freq * TAU) % TAU;

            // True Richard Williams 4-phase vertical pelvis wave:
            // Contact (phase=0, PI): -0.014 | Down (0.25*PI): -0.032 | Passing (0.5*PI): +0.012 | Up (0.75*PI): +0.022
            let vert_wave = -(phase * 2.0 + 0.45).cos(); // low at Down, high at Up
            let bob_amp = if is_run { 0.036 } else if is_sneak { 0.016 } else { 0.024 };
            let base_y = if is_sneak { -0.095 } else if is_run { -0.018 } else { -0.008 };
            let lateral_sway = phase.sin() * if is_run { 0.020 } else { 0.026 };
            pose.pelvis_offset = Vec3::new(lateral_sway, base_y + vert_wave * bob_amp, 0.0);

            // Dynamic pelvic twist + hip drop over support leg, counter-rotated by chest & shoulders
            let hip_twist = phase.cos() * if is_run { 0.16 } else { 0.13 };
            let hip_roll = phase.sin() * 0.065;
            pose.set_euler(BoneId::Pelvis, 0.0, hip_twist, hip_roll);

            let forward_lean = if is_run { 0.22 } else if is_sneak { 0.26 } else { 0.095 };
            pose.set_euler(BoneId::SpineLower, forward_lean, -hip_twist * 0.55, -hip_roll * 0.5);
            pose.set_euler(
                BoneId::SpineUpper,
                0.03 + vert_wave * 0.025,
                -hip_twist * 1.15,
                -hip_roll * 0.65,
            );
            // Head stays level & stabilizes horizon with 1-frame follow-through lag on vertical bob
            let head_bob = -(phase * 2.0 - 0.15).cos() * 0.04;
            pose.set_euler(BoneId::Head, -forward_lean * 0.72 + head_bob, hip_twist * 0.5, -hip_roll * 0.25);

            // Ground-locked 4-phase foot trajectory with crisp heel-strike and toe push-off roll
            let foot_fn = |ph: f32, side: f32| -> FootIkTarget {
                let p = ph.rem_euclid(TAU) / TAU; // 0..1
                if p < 0.54 {
                    // Stance phase: foot glides steadily backward under moving body (zero slip!)
                    let u = p / 0.54;
                    let z = stride * (1.0 - 2.0 * u);
                    // Heel strike (-0.25 rad) -> flat mid-stance (0.0) -> toe push-off (+0.32 rad)
                    let pitch = if u < 0.18 {
                        -0.24 * (1.0 - u / 0.18)
                    } else if u > 0.76 {
                        0.32 * ((u - 0.76) / 0.24)
                    } else {
                        0.0
                    };
                    let toe_lift = if u > 0.80 { ((u - 0.80) / 0.20) * 0.018 * scale } else { 0.0 };
                    FootIkTarget {
                        world_pos: st.pos + rot * Vec3::new(side * hip_w, ankle_h + toe_lift, z),
                        ground_locked: toe_lift < 0.002,
                        foot_yaw_rad: yaw_rad,
                        foot_pitch_rad: pitch,
                    }
                } else {
                    // Swing phase: smooth S-curve forward reach + generous knee-lift arc
                    let u = (p - 0.54) / 0.46;
                    let z_ease = u * u * (3.0 - 2.0 * u);
                    let z = stride * (-1.0 + 2.0 * z_ease);
                    let y = ankle_h + (u * PI).sin().powf(0.8) * lift_h;
                    let pitch = 0.28 * (1.0 - u) - 0.24 * u;
                    FootIkTarget {
                        world_pos: st.pos + rot * Vec3::new(side * hip_w, y, z),
                        ground_locked: false,
                        foot_yaw_rad: yaw_rad,
                        foot_pitch_rad: pitch,
                    }
                }
            };

            pose.foot_ik_l = Some(foot_fn(phase, -1.0));
            pose.foot_ik_r = Some(foot_fn(phase + PI, 1.0));

            // Natural counter-swinging arms with overlapping forearm follow-through lag!
            let arm_amp = if is_run { 1.05 } else if is_sneak { 0.38 } else { 0.68 };
            let arm_l = -(phase - 0.12).cos() * arm_amp;
            let arm_r = (phase - 0.12).cos() * arm_amp;
            // Forearms trail upper arm phase by ~0.55 rad (overlapping action!) and bend deeper on forward swing
            let f_lag_l = -((phase - 0.65).cos() * 0.5 + 0.5);
            let f_lag_r = -(-(phase - 0.65).cos() * 0.5 + 0.5);
            let bend_base = if is_run { -0.85 } else { -0.22 };
            let bend_dyn = if is_run { 0.65 } else { 0.58 };

            pose.set_euler(BoneId::ClavicleL, 0.0, -arm_l * 0.12, -0.04);
            pose.set_euler(BoneId::UpperArmL, arm_l, 0.0, -0.15);
            pose.set_euler(BoneId::ForeArmL, bend_base + f_lag_l * bend_dyn, 0.0, 0.0);

            pose.set_euler(BoneId::ClavicleR, 0.0, arm_r * 0.12, 0.04);
            pose.set_euler(BoneId::UpperArmR, arm_r, 0.0, 0.15);
            pose.set_euler(BoneId::ForeArmR, bend_base + f_lag_r * bend_dyn, 0.0, 0.0);
        }
        "sit_front" => {
            // 3-Stage Sit-Down: Anticipation lean (0..0.28s) -> Cushioned drop (0.28..0.70s) -> Living Seated Idle
            let sit_p = eval_ease(Some("out_back"), ((st.local_t - 0.08) / 0.55).clamp(0.0, 1.0)).clamp(0.0, 1.06);
            let antic_lean = ((st.local_t / 0.55).clamp(0.0, 1.0) * PI).sin() * 0.36;
            let settle_p = ((st.local_t - 0.60) / 0.40).clamp(0.0, 1.0);
            let target_pelvis_y = (st.seat_height + 0.065) - props.pelvis_height;

            let idle_sway = (global_t * 1.1).sin() * 0.008 * settle_p;
            pose.pelvis_offset = Vec3::new(idle_sway, target_pelvis_y * sit_p + breath * 0.005, -0.05 * sit_p.min(1.0));
            pose.set_euler(BoneId::SpineLower, antic_lean + 0.04 * sit_p.min(1.0), 0.0, idle_sway * 1.8);
            pose.set_euler(BoneId::SpineUpper, breath * 0.032 - antic_lean * 0.25, (global_t * 0.65).sin() * 0.06 * settle_p, 0.0);
            pose.set_euler(
                BoneId::Head,
                -antic_lean * 0.45 + breath * 0.03,
                (global_t * 0.85).sin() * 0.16 * settle_p,
                (global_t * 0.55).cos() * 0.06 * settle_p,
            );

            let (mut fl, mut fr) = planted_feet(st.pos, yaw_rad, props, scale, 0.20 * sit_p.min(1.0));
            // Subtle relaxed right-toe tap while seated so legs feel alive
            fr.foot_pitch_rad = -((global_t * 3.2).sin().max(0.0) * 0.10 * settle_p);
            fl.foot_pitch_rad = 0.0;
            pose.foot_ik_l = Some(fl);
            pose.foot_ik_r = Some(fr);

            let arm_antic = antic_lean * 0.65;
            pose.set_euler(BoneId::UpperArmL, -0.48 * sit_p.min(1.0) - arm_antic, 0.0, -0.18 - breath * 0.02);
            pose.set_euler(BoneId::ForeArmL, -0.46 * sit_p.min(1.0), 0.0, 0.18 * sit_p.min(1.0));
            pose.set_euler(BoneId::UpperArmR, -0.48 * sit_p.min(1.0) - arm_antic, 0.0, 0.18 + breath * 0.02);
            pose.set_euler(BoneId::ForeArmR, -0.46 * sit_p.min(1.0), 0.0, -0.18 * sit_p.min(1.0));
        }
        "stand_up" => {
            let up_p = eval_ease(Some("in_out_cubic"), (st.local_t / 0.65).clamp(0.0, 1.0));
            let sit_rem = 1.0 - up_p;
            let lean_fwd = (up_p * PI).sin() * 0.42;
            let target_pelvis_y = (st.seat_height + 0.065) - props.pelvis_height;
            pose.pelvis_offset = Vec3::new(0.0, target_pelvis_y * sit_rem, -0.05 * sit_rem);
            pose.set_euler(BoneId::SpineLower, lean_fwd, 0.0, 0.0);
            pose.set_euler(BoneId::SpineUpper, -lean_fwd * 0.2, 0.0, 0.0);
            pose.set_euler(BoneId::Head, -lean_fwd * 0.55, 0.0, 0.0);
            let (fl, fr) = planted_feet(st.pos, yaw_rad, props, scale, 0.18 * sit_rem);
            pose.foot_ik_l = Some(fl);
            pose.foot_ik_r = Some(fr);
            pose.set_euler(BoneId::UpperArmL, -0.45 * sit_rem - lean_fwd * 0.5, 0.0, -0.16);
            pose.set_euler(BoneId::ForeArmL, -0.38 * sit_rem - lean_fwd * 0.3, 0.0, 0.0);
            pose.set_euler(BoneId::UpperArmR, -0.45 * sit_rem - lean_fwd * 0.5, 0.0, 0.16);
            pose.set_euler(BoneId::ForeArmR, -0.38 * sit_rem - lean_fwd * 0.3, 0.0, 0.0);
        }
        "stand_then_turn_360" => {
            // Stage 1 (0..26%): Anticipation lean & drive upright
            // Stage 2 (26..100%): Wind-up dip + Overlapping-action 360° spin with 4 lively stepping beats
            let up_p = eval_ease(Some("in_out_cubic"), (st.beat_progress / 0.26).clamp(0.0, 1.0));
            let sit_rem = 1.0 - up_p;
            let lean_up = (up_p * PI).sin() * 0.40;
            let spin_p = ((st.beat_progress - 0.26) / 0.74).clamp(0.0, 1.0);
            let spin_vel = (spin_p * PI).sin(); // peaks in middle of spin, 0 at start & end

            let target_pelvis_y = (st.seat_height + 0.065) - props.pelvis_height;
            let spin_dip = if spin_p > 0.0 && spin_p < 0.14 {
                -(spin_p / 0.14 * PI).sin() * 0.032
            } else {
                (spin_p * TAU * 2.0).sin().abs() * 0.022 * spin_vel
            };
            pose.pelvis_offset = Vec3::new(
                (spin_p * TAU * 2.0).sin() * 0.018 * spin_vel,
                target_pelvis_y * sit_rem + spin_dip,
                -0.05 * sit_rem,
            );

            // Overlapping action: head leads chest, chest leads pelvis during spin!
            let lead = spin_vel * 0.24;
            pose.set_euler(BoneId::SpineLower, lean_up, lead * 0.35, 0.0);
            pose.set_euler(BoneId::SpineUpper, breath * 0.025, lead * 0.75, spin_vel * 0.09);
            pose.set_euler(BoneId::Head, -lean_up * 0.55 - 0.04 * spin_vel, lead * 1.15, -spin_vel * 0.08);

            // Alternating stepping feet every 90° of spin (not a frozen turntable!)
            let step_wave = (spin_p * TAU * 2.0).sin();
            let step_l = step_wave.max(0.0) * 0.068 * scale * spin_vel;
            let step_r = (-step_wave).max(0.0) * 0.068 * scale * spin_vel;
            let (mut fl, mut fr) = planted_feet(st.pos, yaw_rad, props, scale, 0.16 * sit_rem);
            fl.world_pos.y += step_l;
            fl.ground_locked = step_l < 0.002;
            fl.foot_pitch_rad = step_l * 2.4;
            fr.world_pos.y += step_r;
            fr.ground_locked = step_r < 0.002;
            fr.foot_pitch_rad = step_r * 2.4;
            pose.foot_ik_l = Some(fl);
            pose.foot_ik_r = Some(fr);

            // Joyful expressive arms flaring outward during spin with forearm follow-through
            let flare = spin_vel * 0.55;
            pose.set_euler(BoneId::UpperArmL, -0.18 - lean_up * 0.45, -lead * 0.4, -0.22 - flare);
            pose.set_euler(BoneId::ForeArmL, -0.32 - flare * 0.4, 0.0, 0.18 * spin_vel);
            pose.set_euler(BoneId::UpperArmR, -0.18 - lean_up * 0.45, lead * 0.4, 0.22 + flare);
            pose.set_euler(BoneId::ForeArmR, -0.32 - flare * 0.4, 0.0, -0.18 * spin_vel);
        }
        "turn" | "turn_360" => {
            let p = st.beat_progress;
            let turn_vel = (p * PI).sin();
            let step_wave = (p * TAU).sin();
            let step_l = step_wave.max(0.0) * 0.062 * scale;
            let step_r = (-step_wave).max(0.0) * 0.062 * scale;
            let (mut fl, mut fr) = planted_feet(st.pos, yaw_rad, props, scale, 0.0);
            fl.world_pos.y += step_l;
            fl.ground_locked = step_l < 0.002;
            fr.world_pos.y += step_r;
            fr.ground_locked = step_r < 0.002;
            pose.foot_ik_l = Some(fl);
            pose.foot_ik_r = Some(fr);

            // Head anticipates turn direction slightly ahead of torso
            let dip = -turn_vel * 0.018;
            pose.pelvis_offset = Vec3::new(step_wave * 0.016, dip + breath * 0.005, 0.0);
            pose.set_euler(BoneId::SpineUpper, 0.04 * turn_vel, turn_vel * 0.14, 0.0);
            pose.set_euler(BoneId::Head, 0.0, turn_vel * 0.24, 0.0);
            pose.set_euler(BoneId::UpperArmL, -0.10 * turn_vel, 0.0, -0.20 - turn_vel * 0.14);
            pose.set_euler(BoneId::ForeArmL, -0.24 - turn_vel * 0.2, 0.0, 0.0);
            pose.set_euler(BoneId::UpperArmR, 0.10 * turn_vel, 0.0, 0.20 + turn_vel * 0.14);
            pose.set_euler(BoneId::ForeArmR, -0.24 - turn_vel * 0.2, 0.0, 0.0);
        }
        "jump_land" => {
            let p = st.beat_progress;
            let y_jump = if p < 0.22 {
                -0.11 * eval_ease(Some("in_quad"), p / 0.22)
            } else if p < 0.76 {
                let air = (p - 0.22) / 0.54;
                (air * PI).sin() * 0.36 - 0.11 * (1.0 - air)
            } else {
                let land = (p - 0.76) / 0.24;
                -0.095 * (land * PI).sin()
            };
            let crouch_lean = if p < 0.22 || p > 0.76 { 0.24 } else { -0.06 };
            pose.pelvis_offset = Vec3::new(0.0, y_jump, 0.0);
            pose.set_euler(BoneId::SpineLower, crouch_lean, 0.0, 0.0);
            let air_lift = y_jump.max(0.0) * 0.75 * scale;
            let (mut fl, mut fr) = planted_feet(st.pos, yaw_rad, props, scale, 0.0);
            fl.world_pos.y += air_lift;
            fl.ground_locked = air_lift < 0.004;
            fr.world_pos.y += air_lift;
            fr.ground_locked = air_lift < 0.004;
            pose.foot_ik_l = Some(fl);
            pose.foot_ik_r = Some(fr);
            let arm_up = (y_jump.max(0.0) * 4.5).clamp(0.0, 1.9);
            pose.set_euler(BoneId::UpperArmL, -0.25, 0.0, -0.25 - arm_up);
            pose.set_euler(BoneId::ForeArmL, -0.35, 0.0, 0.0);
            pose.set_euler(BoneId::UpperArmR, -0.25, 0.0, 0.25 + arm_up);
            pose.set_euler(BoneId::ForeArmR, -0.35, 0.0, 0.0);
        }
        _ => {
            // Organic living `idle`: breathing chest, subtle weight-shift sway, relaxed arm micro-swing
            let sway = (global_t * 0.85).sin();
            pose.pelvis_offset = Vec3::new(sway * 0.012, breath * 0.008, 0.0);
            pose.set_euler(BoneId::Pelvis, 0.0, sway * 0.03, sway * 0.02);
            pose.set_euler(BoneId::SpineUpper, breath * 0.032, -sway * 0.04, -sway * 0.025);
            pose.set_euler(BoneId::Head, breath * 0.025, (global_t * 0.65).sin() * 0.09, sway * 0.03);
            let (fl, fr) = planted_feet(st.pos, yaw_rad, props, scale, 0.0);
            pose.foot_ik_l = Some(fl);
            pose.foot_ik_r = Some(fr);
            pose.set_euler(BoneId::UpperArmL, 0.04 + sway * 0.03, 0.0, -0.18 - breath * 0.035);
            pose.set_euler(BoneId::ForeArmL, -0.18 - breath * 0.03, 0.0, 0.0);
            pose.set_euler(BoneId::UpperArmR, 0.04 - sway * 0.03, 0.0, 0.18 + breath * 0.035);
            pose.set_euler(BoneId::ForeArmR, -0.18 - breath * 0.03, 0.0, 0.0);
        }
    }

    pose
}

fn build_upper_override(action: &str, local_t: f32, global_t: f32) -> SkeletonPose {
    let mut p = SkeletonPose::default();
    match action.trim().to_ascii_lowercase().as_str() {
        "wave" => {
            // Overlapping wave: forearm lags 0.72 rad behind upper arm for authentic flexible wrist/elbow drag!
            let wag_arm = (local_t * 8.5).sin();
            let wag_forearm = (local_t * 8.5 - 0.72).sin();
            let nod = (local_t * 4.25).sin();
            p.set_euler(BoneId::SpineUpper, -0.05, 0.10, -0.09);
            p.set_euler(BoneId::Head, -0.05 + nod * 0.05, 0.06, 0.13 + wag_arm * 0.05);
            p.set_euler(BoneId::ClavicleR, 0.0, 0.0, 0.18);
            p.set_euler(BoneId::UpperArmR, -0.22, 0.0, 2.28 + wag_arm * 0.22);
            p.set_euler(BoneId::ForeArmR, -0.15, 0.0, 0.42 + wag_forearm * 0.44);
            // Left arm counter-balances naturally outward instead of hanging dead
            p.set_euler(BoneId::UpperArmL, 0.06, 0.0, -0.34 - nod * 0.05);
            p.set_euler(BoneId::ForeArmL, -0.32, 0.0, 0.18);
        }
        "point" => {
            let pulse = (local_t * 4.5).sin() * 0.05;
            p.set_euler(BoneId::SpineUpper, 0.06, -0.14, 0.0);
            p.set_euler(BoneId::Head, 0.0, 0.10, 0.04);
            p.set_euler(BoneId::UpperArmR, -1.42 + pulse, 0.15, 0.15);
            p.set_euler(BoneId::ForeArmR, -0.12 - pulse, 0.0, 0.0);
            p.set_euler(BoneId::UpperArmL, 0.14, 0.0, -0.24);
            p.set_euler(BoneId::ForeArmL, -0.28, 0.0, 0.0);
        }
        "shrug" => {
            let s = (local_t * 3.5).sin() * 0.08;
            p.set_euler(BoneId::ClavicleL, 0.0, 0.0, -0.24);
            p.set_euler(BoneId::ClavicleR, 0.0, 0.0, 0.24);
            p.set_euler(BoneId::UpperArmL, -0.45, 0.0, -0.78 + s);
            p.set_euler(BoneId::ForeArmL, -0.85, 0.0, -0.38);
            p.set_euler(BoneId::UpperArmR, -0.45, 0.0, 0.78 - s);
            p.set_euler(BoneId::ForeArmR, -0.85, 0.0, 0.38);
            p.set_euler(BoneId::Head, 0.06, 0.0, 0.16);
        }
        "think_chin" => {
            p.set_euler(BoneId::Head, 0.12, -0.14, 0.10);
            p.set_euler(BoneId::UpperArmR, -1.05, -0.35, 0.28);
            p.set_euler(BoneId::ForeArmR, -1.45, 0.0, -0.25);
            p.set_euler(BoneId::UpperArmL, -0.25, 0.0, -0.24);
            p.set_euler(BoneId::ForeArmL, -0.85, 0.0, 0.35);
        }
        "hold_prop" => {
            p.set_euler(BoneId::UpperArmL, -0.85, 0.25, -0.15);
            p.set_euler(BoneId::ForeArmL, -0.65, 0.0, 0.25);
            p.set_euler(BoneId::UpperArmR, -0.85, -0.25, 0.15);
            p.set_euler(BoneId::ForeArmR, -0.65, 0.0, -0.25);
        }
        "talk_gesture" | "talk" => {
            let g1 = (global_t * 4.2).sin();
            let g2 = (global_t * 2.9 + 1.1).cos();
            let g_lag = (global_t * 4.2 - 0.55).sin();
            p.set_euler(BoneId::SpineUpper, g2 * 0.03, g1 * 0.06, g2 * 0.03);
            p.set_euler(BoneId::Head, g2 * 0.07, g1 * 0.09, g2 * 0.05);
            p.set_euler(BoneId::UpperArmL, -0.45 - g1 * 0.24, 0.0, -0.26 - g2 * 0.12);
            p.set_euler(BoneId::ForeArmL, -0.75 - g_lag * 0.26, 0.0, 0.20);
            p.set_euler(BoneId::UpperArmR, -0.52 + g2 * 0.26, 0.0, 0.26 + g1 * 0.14);
            p.set_euler(BoneId::ForeArmR, -0.82 + g_lag * 0.26, 0.0, -0.20);
        }
        _ => {}
    }
    p
}
