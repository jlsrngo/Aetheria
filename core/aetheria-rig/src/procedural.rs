//! Studio-grade procedural 3-layer biomechanics generators:
//! - True 4-phase Contact -> Down -> Passing -> Up upright walk/run/sneak with speed-matched stride,
//!   dynamic hip sway/tilt, shoulder counter-rotation, overlapping forearm drag, and heel-to-toe roll.
//! - Anticipation + Cushioned Squash/Settle + Living Idle for `sit_front`, `stand_up`, `turn`, and `stand_then_turn_360`.
//! - Weight-shifted full-body upper overrides (`wave`, `point`, `shrug`, `think_chin`, `talk_gesture`).

use crate::motion::{eval_ease, ActorTimelineState};
use crate::physics::{evaluate_ballistic_jump, volume_preserving_squash};
use crate::procedural_locomotion::apply_locomotion_pose;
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
        let upper = build_upper_override(upper_name, st.local_t, st.beat_progress, global_t);
        let w = st.upper_weight.clamp(0.0, 1.0);
        base.blend_upper(&upper, w);
        // Full-body weight-shift & joyful bounce during expressive upper gestures (prevents frozen lower torso!)
        if upper_name.eq_ignore_ascii_case("wave") && st.base_action.eq_ignore_ascii_case("idle") {
            let p = st.beat_progress.clamp(0.0, 1.0);
            let env = smoothstep_p(0.0, 0.24, p) * (1.0 - smoothstep_p(0.76, 1.0, p));
            let bounce = (st.local_t * 3.8 * PI).sin().abs() * 0.010 * env;
            base.pelvis_offset += Vec3::new(-0.024 * w * env, bounce * w, 0.0);
            let hip_q = Quat::from_euler(glam::EulerRot::YXZ, 0.07 * w * env, 0.0, -0.055 * w * env);
            base.local_rot[BoneId::Pelvis.idx()] = (base.local_rot[BoneId::Pelvis.idx()] * hip_q).normalize();
            let sp_q = Quat::from_euler(glam::EulerRot::YXZ, 0.06 * w * env, -0.03 * w * env, -0.065 * w * env);
            base.local_rot[BoneId::SpineLower.idx()] = (base.local_rot[BoneId::SpineLower.idx()] * sp_q).normalize();
        }
    } else if st.speaking {
        let talk = build_upper_override("talk_gesture", st.local_t, st.beat_progress, global_t);
        base.blend_upper(&talk, 0.55);
    }
    base
}

fn smoothstep_p(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0).max(1e-5)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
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

    match st.base_action.trim().to_ascii_lowercase().as_str() {
        "joy_dance" => {
            // 4-Beat Pixar-style Choreography with C1-continuous 0.32s cubic crossfades between beats
            // (eliminates hard pose teleports at t = 0.95s, 2.15s, 3.75s so the body flows as smoothly as robo_*)!
            #[derive(Clone, Copy)]
            struct JoyFrame {
                pel: Vec3,
                pel_e: Vec3,
                sp_lo: Vec3,
                sp_up: Vec3,
                head: Vec3,
                arm_l: Vec3,
                fore_l: Vec3,
                hand_l: Vec3,
                arm_r: Vec3,
                fore_r: Vec3,
                hand_r: Vec3,
                lift_l: f32,
                lift_r: f32,
                stance_w: f32,
            }
            impl JoyFrame {
                fn lerp(self, b: Self, w: f32) -> Self {
                    Self {
                        pel: self.pel.lerp(b.pel, w),
                        pel_e: self.pel_e.lerp(b.pel_e, w),
                        sp_lo: self.sp_lo.lerp(b.sp_lo, w),
                        sp_up: self.sp_up.lerp(b.sp_up, w),
                        head: self.head.lerp(b.head, w),
                        arm_l: self.arm_l.lerp(b.arm_l, w),
                        fore_l: self.fore_l.lerp(b.fore_l, w),
                        hand_l: self.hand_l.lerp(b.hand_l, w),
                        arm_r: self.arm_r.lerp(b.arm_r, w),
                        fore_r: self.fore_r.lerp(b.fore_r, w),
                        hand_r: self.hand_r.lerp(b.hand_r, w),
                        lift_l: self.lift_l + (b.lift_l - self.lift_l) * w,
                        lift_r: self.lift_r + (b.lift_r - self.lift_r) * w,
                        stance_w: self.stance_w + (b.stance_w - self.stance_w) * w,
                    }
                }
            }
            let eval_beat = |beat: u8, t: f32| -> JoyFrame {
                match beat {
                    0 => {
                        let hop_p = (t / 0.48).clamp(0.0, 1.0);
                        let land_p = ((t - 0.48) / 0.47).clamp(0.0, 1.0);
                        let hop_arc = (eval_ease(Some("in_out_sine"), hop_p) * PI).sin().max(0.0);
                        let squat = (eval_ease(Some("in_out_cubic"), (land_p / 0.55).clamp(0.0, 1.0))
                            * (1.0 - 0.25 * eval_ease(Some("in_out_cubic"), ((land_p - 0.55) / 0.45).clamp(0.0, 1.0))))
                            .clamp(0.0, 1.0);
                        let py = (-0.024 - 0.070 * squat - 0.018 * (1.0 - hop_arc)).min(-0.016);
                        let px = -0.048 * hop_arc + 0.022 * squat;
                        let lean = 0.11 * squat - 0.03 * hop_arc;
                        let tilt = -0.09 * hop_arc + 0.07 * squat;
                        JoyFrame {
                            pel: Vec3::new(px, py, 0.016 * squat),
                            pel_e: Vec3::new(0.03 + lean * 0.3, 0.08 * hop_arc, tilt * 0.4),
                            sp_lo: Vec3::new(lean * 0.45, 0.04 * hop_arc, tilt * 0.35),
                            sp_up: Vec3::new(lean * 0.35 - 0.03, 0.05 * squat, tilt * 0.30),
                            head: Vec3::new(-lean * 0.55 - 0.04, -0.06 * hop_arc, -tilt * 0.45),
                            arm_l: Vec3::new(-1.05 - 0.30 * squat, 0.28, -0.58 - 0.18 * squat),
                            fore_l: Vec3::new(-0.92 - 0.22 * hop_arc, 0.0, -0.25),
                            hand_l: Vec3::new(-0.14, 0.0, -0.20 * squat),
                            arm_r: Vec3::new(-0.18 + 0.32 * squat, -0.14, 0.62 + 0.28 * squat),
                            fore_r: Vec3::new(-0.52 - 0.22 * hop_arc, 0.0, -0.14),
                            hand_r: Vec3::new(0.08, 0.0, 0.20),
                            lift_l: hop_arc * 0.30,
                            lift_r: 0.0,
                            stance_w: 0.068,
                        }
                    }
                    1 => {
                        let u = ((t - 0.95) / 1.20).clamp(0.0, 1.0);
                        let bounce = (u * TAU * 2.0).sin();
                        let dip = (-bounce).max(0.0);
                        let pop = bounce.max(0.0);
                        let r_tap = (u * PI).sin().max(0.0).powf(1.2) * 0.18;
                        let wag = (t * 7.4).sin();
                        let wag_f = (t * 7.4 - 0.58).sin();
                        let wag_h = (t * 7.4 - 1.05).sin();
                        let py = (-0.065 * dip - 0.020).min(-0.016);
                        let px = -0.042 + 0.024 * bounce;
                        let tilt = -0.08 - 0.05 * bounce;
                        JoyFrame {
                            pel: Vec3::new(px, py, 0.008),
                            pel_e: Vec3::new(0.03 + 0.03 * dip, -0.06 + 0.06 * bounce, tilt * 0.38),
                            sp_lo: Vec3::new(0.02 + 0.03 * dip, -0.04, tilt * 0.32),
                            sp_up: Vec3::new(-0.03 + 0.03 * pop, -0.04, tilt * 0.28),
                            head: Vec3::new(-0.04 + 0.06 * bounce, 0.08 * (u * PI).sin(), -tilt * 0.55 + wag * 0.05),
                            arm_l: Vec3::new(-1.26 - 0.12 * pop, 0.34, -0.52 - wag * 0.15),
                            fore_l: Vec3::new(-0.96, 0.0, -0.28 - wag_f * 0.38),
                            hand_l: Vec3::new(-0.12, 0.0, -wag_h * 0.42),
                            arm_r: Vec3::new(0.08 + 0.28 * bounce, -0.12, 0.56 + 0.24 * pop),
                            fore_r: Vec3::new(-0.46 - 0.18 * dip, 0.0, -0.12),
                            hand_r: Vec3::new(0.08, 0.0, 0.16 * bounce),
                            lift_l: 0.0,
                            lift_r: r_tap,
                            stance_w: 0.068,
                        }
                    }
                    2 => {
                        let u = ((t - 2.15) / 1.60).clamp(0.0, 1.0);
                        let pump = (u * TAU * 2.0).sin();
                        let crouch = eval_ease(Some("in_out_sine"), (u * PI).sin().clamp(0.0, 1.0));
                        let dip = (-pump).max(0.0);
                        let pop = pump.max(0.0);
                        let k_l = (u * TAU * 1.5).sin().max(0.0) * 0.24;
                        let k_r = (-(u * TAU * 1.5).sin()).max(0.0) * 0.24;
                        let lr = k_l - k_r;
                        let py = (-0.035 - 0.055 * crouch - 0.030 * dip).min(-0.018);
                        let px = -lr * 0.12;
                        let lean = 0.12 * crouch + 0.04 * dip;
                        let tilt = lr * 0.24;
                        JoyFrame {
                            pel: Vec3::new(px, py, 0.028 * crouch),
                            pel_e: Vec3::new(0.04 + lean * 0.25, lr * 0.25, tilt * 0.35),
                            sp_lo: Vec3::new(lean * 0.42, lr * 0.18, tilt * 0.35),
                            sp_up: Vec3::new(lean * 0.38 - 0.03, lr * 0.15, tilt * 0.30),
                            head: Vec3::new(-lean * 0.65 - 0.04 + 0.08 * pump, -lr * 0.28, tilt * 0.45),
                            arm_l: Vec3::new(-0.98 - 0.36 * pop, 0.34, -0.44 - 0.24 * pop),
                            fore_l: Vec3::new(-1.38 - 0.22 * dip, 0.0, 0.16),
                            hand_l: Vec3::new(0.10, 0.0, -0.16 * pump),
                            arm_r: Vec3::new(-0.30 + 0.48 * pump, -0.16, 0.68 + 0.32 * pop),
                            fore_r: Vec3::new(-0.72 - 0.30 * pop, 0.0, -0.18),
                            hand_r: Vec3::new(0.12, 0.0, 0.22 * pump),
                            lift_l: k_l,
                            lift_r: k_r,
                            stance_w: 0.068,
                        }
                    }
                    _ => {
                        let u = ((t - 3.75) / 2.25).clamp(0.0, 1.0);
                        let bounce = (u * TAU * 3.0).sin();
                        let dip = (-bounce).max(0.0);
                        let pop = bounce.max(0.0);
                        let sway = (u * TAU * 1.5).sin();
                        let wag = (t * 7.2).sin();
                        let wag_f = (t * 7.2 - 0.55).sin();
                        let wag_h = (t * 7.2 - 1.02).sin();
                        let py = (-0.025 - 0.055 * dip).min(-0.018);
                        let px = sway * 0.042;
                        let tilt = sway * 0.09;
                        JoyFrame {
                            pel: Vec3::new(px, py, 0.014 * pop),
                            pel_e: Vec3::new(0.02 + 0.03 * dip, sway * 0.07, tilt * 0.38),
                            sp_lo: Vec3::new(0.02 + 0.03 * dip, sway * 0.06, tilt * 0.34),
                            sp_up: Vec3::new(-0.03 + 0.03 * pop, sway * 0.06, tilt * 0.30),
                            head: Vec3::new(-0.04 + 0.05 * bounce, -sway * 0.08, -tilt * 0.48 + wag * 0.05),
                            arm_l: Vec3::new(-1.30 - 0.12 * pop, 0.32, -0.56 - wag * 0.16),
                            fore_l: Vec3::new(-0.92, 0.0, -0.30 - wag_f * 0.40),
                            hand_l: Vec3::new(-0.10, 0.0, -wag_h * 0.44),
                            arm_r: Vec3::new(-0.10 + 0.26 * bounce, -0.10, 0.52 + 0.22 * pop),
                            fore_r: Vec3::new(-0.48 - 0.16 * dip, 0.0, -0.12),
                            hand_r: Vec3::new(0.08, 0.0, 0.18 * sway),
                            lift_l: 0.0,
                            lift_r: 0.0,
                            stance_w: 0.068,
                        }
                    }
                }
            };

            // Snappy F-Curve crossfades across all beat boundaries (0.95s, 2.15s, 3.75s)!
            let t = global_t % 6.0;
            const XFADE: f32 = 0.32;
            let f = if t < 0.95 - XFADE * 0.5 {
                eval_beat(0, t)
            } else if t < 0.95 + XFADE * 0.5 {
                let w = eval_ease(Some("in_out_cubic"), (t - (0.95 - XFADE * 0.5)) / XFADE);
                eval_beat(0, t).lerp(eval_beat(1, t), w)
            } else if t < 2.15 - XFADE * 0.5 {
                eval_beat(1, t)
            } else if t < 2.15 + XFADE * 0.5 {
                let w = eval_ease(Some("in_out_cubic"), (t - (2.15 - XFADE * 0.5)) / XFADE);
                eval_beat(1, t).lerp(eval_beat(2, t), w)
            } else if t < 3.75 - XFADE * 0.5 {
                eval_beat(2, t)
            } else if t < 3.75 + XFADE * 0.5 {
                let w = eval_ease(Some("in_out_cubic"), (t - (3.75 - XFADE * 0.5)) / XFADE);
                eval_beat(2, t).lerp(eval_beat(3, t), w)
            } else {
                eval_beat(3, t)
            };

            let leg_ratio = ((props.thigh_len + props.shin_len) / 0.530).clamp(0.7, 2.0);
            let (mut fl, mut fr) = planted_feet(st.pos, yaw_rad, props, scale, 0.0);

            pose.pelvis_offset = f.pel * leg_ratio;
            let hop_lift = f.lift_l.max(f.lift_r);
            let squash_sy = 1.0 + hop_lift * 0.24 + (f.pel.y + 0.032) * 1.15;
            pose.squash_stretch = volume_preserving_squash(squash_sy);
            pose.set_euler(BoneId::Pelvis, f.pel_e.x, f.pel_e.y, f.pel_e.z);
            pose.set_euler(BoneId::SpineLower, f.sp_lo.x, f.sp_lo.y, f.sp_lo.z);
            pose.set_euler(BoneId::SpineUpper, f.sp_up.x, f.sp_up.y, f.sp_up.z);
            pose.set_euler(BoneId::Neck, 0.02, f.head.y * 0.30, f.head.z * 0.30);
            pose.set_euler(BoneId::Head, f.head.x, f.head.y, f.head.z);

            fl.world_pos += rot * Vec3::new((-f.stance_w - f.lift_l * 0.14) * scale, f.lift_l * scale * leg_ratio, f.lift_l * 0.28 * scale);
            fl.ground_locked = f.lift_l < 0.02;
            fl.foot_yaw_rad = yaw_rad - 0.16 - f.lift_l * 0.22;
            fl.foot_pitch_rad = f.lift_l * 1.10;

            fr.world_pos += rot * Vec3::new((f.stance_w + f.lift_r * 0.14) * scale, f.lift_r * scale * leg_ratio, f.lift_r * 0.28 * scale);
            fr.ground_locked = f.lift_r < 0.02;
            fr.foot_yaw_rad = yaw_rad + 0.16 + f.lift_r * 0.22;
            fr.foot_pitch_rad = f.lift_r * 1.10;
            pose.foot_ik_l = Some(fl);
            pose.foot_ik_r = Some(fr);

            pose.set_euler(BoneId::ClavicleL, 0.0, 0.0, -0.16);
            pose.set_euler(BoneId::UpperArmL, f.arm_l.x, f.arm_l.y, f.arm_l.z);
            pose.set_euler(BoneId::ForeArmL, f.fore_l.x, f.fore_l.y, f.fore_l.z);
            pose.set_euler(BoneId::HandL, f.hand_l.x, f.hand_l.y, f.hand_l.z);

            pose.set_euler(BoneId::ClavicleR, 0.0, 0.0, 0.09);
            pose.set_euler(BoneId::UpperArmR, f.arm_r.x, f.arm_r.y, f.arm_r.z);
            pose.set_euler(BoneId::ForeArmR, f.fore_r.x, f.fore_r.y, f.fore_r.z);
            pose.set_euler(BoneId::HandR, f.hand_r.x, f.hand_r.y, f.hand_r.z);
        }
        "walk" | "run" | "sneak" => {
            apply_locomotion_pose(&mut pose, st, props, scale, yaw_rad, rot, ankle_h);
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
        "jump" | "jump_land" => {
            // True 9.81 m/s² ballistic gravity jump: anticipation -> parabolic air arc -> cushioned landing impulse!
            let leg_ratio = ((props.thigh_len + props.shin_len) / 0.530).clamp(0.7, 2.0);
            let jmp = evaluate_ballistic_jump(st.beat_progress, st.beat_dur, leg_ratio);
            pose.pelvis_offset = Vec3::new(0.0, jmp.pelvis_y, 0.0);
            pose.squash_stretch = jmp.squash_stretch;
            pose.set_euler(BoneId::SpineLower, jmp.torso_lean * 0.65, 0.0, 0.0);
            pose.set_euler(BoneId::SpineUpper, jmp.torso_lean * 0.35, 0.0, 0.0);
            pose.set_euler(BoneId::Head, -jmp.torso_lean * 0.45, 0.0, 0.0);

            let (mut fl, mut fr) = planted_feet(st.pos, yaw_rad, props, scale, 0.0);
            if jmp.airborne {
                // Classic anime asymmetric mid-air knee tuck (lead knee higher, trailing foot swept back!)
                let tuck_z_l = 0.09 * scale * leg_ratio;
                let tuck_z_r = -0.11 * scale * leg_ratio;
                fl.world_pos += rot * Vec3::new(0.0, jmp.foot_air_y * scale, tuck_z_l);
                fr.world_pos += rot * Vec3::new(0.0, jmp.foot_air_y * 0.86 * scale, tuck_z_r);
                fl.ground_locked = false;
                fr.ground_locked = false;
                fl.foot_pitch_rad = 0.28;
                fr.foot_pitch_rad = 0.44;
            }
            pose.foot_ik_l = Some(fl);
            pose.foot_ik_r = Some(fr);

            let air_f = (jmp.foot_air_y / (0.35 * leg_ratio)).clamp(0.0, 1.0);
            let crouch_f = (-jmp.pelvis_y / (0.14 * leg_ratio)).clamp(0.0, 1.0);
            pose.set_euler(BoneId::UpperArmL, -0.35 * air_f + 0.55 * crouch_f, 0.0, -0.22 - 1.15 * air_f);
            pose.set_euler(BoneId::ForeArmL, -0.45 - 0.45 * air_f, 0.0, 0.0);
            pose.set_euler(BoneId::UpperArmR, -0.45 * air_f + 0.55 * crouch_f, 0.0, 0.22 + 1.15 * air_f);
            pose.set_euler(BoneId::ForeArmR, -0.45 - 0.45 * air_f, 0.0, 0.0);
        }
        "attack" | "slash" => {
            // 4-Stage Anime Action Attack (matches aria-set.gif):
            // 0..26% Wind-up coil -> 26..48% Explosive lunge & strike -> 48..74% Follow-through -> 74..100% Recovery
            let p = st.beat_progress.clamp(0.0, 1.0);
            let leg_ratio = ((props.thigh_len + props.shin_len) / 0.530).clamp(0.7, 2.0);
            let (lunge_z, dip_y, twist_y, lean_x, arm_r_pitch, arm_r_roll, fore_r, arm_l_pitch, squash_sy) =
                if p < 0.26 {
                    let u = eval_ease(Some("out_cubic"), p / 0.26);
                    (-0.08 * u, -0.07 * u, -0.58 * u, 0.14 * u, -1.65 * u, 0.72 * u, -0.95 * u, -0.35 * u, 1.0 - 0.06 * u)
                } else if p < 0.48 {
                    let u = eval_ease(Some("out_quart"), (p - 0.26) / 0.22);
                    (
                        -0.08 + 0.30 * u,
                        -0.07 - 0.05 * (u * PI).sin(),
                        -0.58 + 1.28 * u,
                        0.14 + 0.22 * u,
                        -1.65 + 0.95 * u,
                        0.72 - 1.05 * u,
                        -0.95 + 0.78 * u,
                        -0.35 + 1.15 * u,
                        1.0 + 0.07 * (u * PI).sin(),
                    )
                } else if p < 0.74 {
                    let u = eval_ease(Some("out_cubic"), (p - 0.48) / 0.26);
                    (
                        0.22 - 0.04 * u,
                        -0.07 + 0.02 * u,
                        0.70 + 0.12 * u,
                        0.36 - 0.06 * u,
                        -0.70 + 0.25 * u,
                        -0.33 - 0.10 * u,
                        -0.17 - 0.12 * u,
                        0.80 - 0.10 * u,
                        1.0 - 0.03 * (1.0 - u),
                    )
                } else {
                    let u = eval_ease(Some("in_out_cubic"), (p - 0.74) / 0.26);
                    let r = 1.0 - u;
                    (
                        0.18 * r,
                        -0.05 * r,
                        0.82 * r,
                        0.30 * r,
                        -0.45 * r,
                        -0.43 * r + 0.18 * u,
                        -0.29 * r - 0.18 * u,
                        0.70 * r,
                        1.0,
                    )
                };

            pose.pelvis_offset = Vec3::new(0.0, dip_y * leg_ratio, lunge_z * leg_ratio);
            pose.squash_stretch = volume_preserving_squash(squash_sy);
            pose.set_euler(BoneId::Pelvis, 0.08, twist_y * 0.45, 0.0);
            pose.set_euler(BoneId::SpineLower, lean_x * 0.55, twist_y * 0.35, 0.0);
            pose.set_euler(BoneId::SpineUpper, lean_x * 0.45, twist_y * 0.55, -twist_y * 0.12);
            pose.set_euler(BoneId::Head, -lean_x * 0.55, -twist_y * 0.75, 0.0);

            // Athletic combat stance feet (front foot steps into lunge, rear foot anchors firmly)
            let (mut fl, mut fr) = planted_feet(st.pos, yaw_rad, props, scale, 0.0);
            let step_fwd = (lunge_z.max(0.0) * 1.15) * scale * leg_ratio;
            fl.world_pos += rot * Vec3::new(-0.02 * scale, 0.0, step_fwd);
            fr.world_pos += rot * Vec3::new(0.02 * scale, 0.0, -0.14 * scale * leg_ratio);
            pose.foot_ik_l = Some(fl);
            pose.foot_ik_r = Some(fr);

            pose.set_euler(BoneId::UpperArmR, arm_r_pitch, 0.0, arm_r_roll);
            pose.set_euler(BoneId::ForeArmR, fore_r, 0.0, 0.0);
            pose.set_euler(BoneId::UpperArmL, arm_l_pitch, 0.0, -0.35);
            pose.set_euler(BoneId::ForeArmL, -0.55, 0.0, 0.0);
        }
        "hurt" | "recoil" => {
            // 3-Stage Impact Recoil: 0..24% sharp hit snap-back -> 24..62% stagger -> 62..100% recover
            let p = st.beat_progress.clamp(0.0, 1.0);
            let leg_ratio = ((props.thigh_len + props.shin_len) / 0.530).clamp(0.7, 2.0);
            let hit = if p < 0.24 {
                eval_ease(Some("out_quart"), p / 0.24)
            } else if p < 0.62 {
                1.0 - 0.18 * eval_ease(Some("in_out_sine"), (p - 0.24) / 0.38)
            } else {
                0.82 * (1.0 - eval_ease(Some("in_out_cubic"), (p - 0.62) / 0.38))
            };
            pose.pelvis_offset = Vec3::new(0.0, -0.075 * hit * leg_ratio, -0.14 * hit * leg_ratio);
            pose.squash_stretch = volume_preserving_squash(1.0 - 0.08 * hit);
            pose.set_euler(BoneId::Pelvis, -0.16 * hit, -0.18 * hit, 0.08 * hit);
            pose.set_euler(BoneId::SpineLower, -0.24 * hit, -0.14 * hit, 0.0);
            pose.set_euler(BoneId::SpineUpper, -0.22 * hit, -0.16 * hit, 0.12 * hit);
            pose.set_euler(BoneId::Head, -0.32 * hit, 0.18 * hit, -0.14 * hit);

            let (mut fl, mut fr) = planted_feet(st.pos, yaw_rad, props, scale, 0.0);
            fl.world_pos += rot * Vec3::new(0.0, 0.0, 0.06 * hit * scale * leg_ratio);
            fr.world_pos += rot * Vec3::new(0.0, 0.0, -0.12 * hit * scale * leg_ratio);
            pose.foot_ik_l = Some(fl);
            pose.foot_ik_r = Some(fr);

            pose.set_euler(BoneId::UpperArmL, -0.55 * hit, 0.0, -0.22 - 0.55 * hit);
            pose.set_euler(BoneId::ForeArmL, -0.85 * hit - 0.18, 0.0, 0.0);
            pose.set_euler(BoneId::UpperArmR, -0.45 * hit, 0.0, 0.22 + 0.62 * hit);
            pose.set_euler(BoneId::ForeArmR, -0.75 * hit - 0.18, 0.0, 0.0);
        }
        _ => {
            // Relaxed contrapposto living `idle`: asymmetric natural stance, weight shifted onto support hip,
            // S-curve spine counter-tilt, gentle breathing, curious head drift, and relaxed asymmetric arms.
            let sway = (global_t * 0.78).sin();
            let sway_lag = (global_t * 0.78 - 0.65).sin();
            let breath_lag = (global_t * 1.9 - 0.50).sin();
            pose.pelvis_offset = Vec3::new(-0.024 + sway * 0.016, -0.014 + breath * 0.009, 0.0);
            pose.set_euler(BoneId::Pelvis, 0.025, 0.04 + sway * 0.035, -0.048 + sway * 0.028);
            pose.set_euler(BoneId::SpineLower, 0.015 + breath * 0.018, -0.02 - sway * 0.025, 0.032 - sway * 0.022);
            pose.set_euler(BoneId::SpineUpper, breath_lag * 0.036, -0.03 - sway_lag * 0.04, 0.025 - sway_lag * 0.024);
            pose.set_euler(
                BoneId::Head,
                -0.02 + breath_lag * 0.028,
                (global_t * 0.58 + 0.3).sin() * 0.11,
                -0.03 + sway_lag * 0.048,
            );
            let (mut fl, mut fr) = planted_feet(st.pos, yaw_rad, props, scale, 0.0);
            // Natural staggered contrapposto foot placement (never frozen parallel robot feet!)
            fl.world_pos += rot * Vec3::new(-0.012 * scale, 0.0, -0.038 * scale);
            fl.foot_yaw_rad = yaw_rad - 0.10;
            fr.world_pos += rot * Vec3::new(0.016 * scale, 0.0, 0.058 * scale);
            fr.foot_yaw_rad = yaw_rad + 0.18;
            pose.foot_ik_l = Some(fl);
            pose.foot_ik_r = Some(fr);
            pose.set_euler(BoneId::UpperArmL, 0.06 + sway * 0.035, 0.0, -0.14 - breath * 0.03);
            pose.set_euler(BoneId::ForeArmL, -0.26 - breath_lag * 0.035, 0.0, 0.08);
            pose.set_euler(BoneId::UpperArmR, 0.03 - sway * 0.035, 0.0, 0.13 + breath * 0.03);
            pose.set_euler(BoneId::ForeArmR, -0.20 - breath_lag * 0.035, 0.0, -0.06);
        }
    }

    pose
}

fn build_upper_override(action: &str, local_t: f32, beat_progress: f32, global_t: f32) -> SkeletonPose {
    let mut p = SkeletonPose::default();
    match action.trim().to_ascii_lowercase().as_str() {
        "wave" => {
            // 3-Stage Natural Wave: smooth forward arc-up -> fluid overlapping-drag wave -> cushioned lower-down
            // (eliminates stiff sideways T-pose snap at start/end!)
            let bp = beat_progress.clamp(0.0, 1.0);
            let env = smoothstep_p(0.0, 0.24, bp) * (1.0 - smoothstep_p(0.76, 1.0, bp));
            let wag_arm = (local_t * 6.8).sin();
            let wag_forearm = (local_t * 6.8 - 0.68).sin();
            let wag_wrist = (local_t * 6.8 - 1.18).sin();
            let nod = (local_t * 3.4).sin();

            p.set_euler(BoneId::SpineUpper, -0.04 * env, 0.11 * env, -0.08 * env);
            p.set_euler(BoneId::Neck, -0.02 * env, 0.04 * env, 0.04 * env);
            p.set_euler(BoneId::Head, -0.04 * env + nod * 0.045 * env, 0.07 * env, (0.12 + wag_arm * 0.05) * env);
            p.set_euler(BoneId::ClavicleR, 0.0, 0.0, 0.14 * env);
            // Arc forward & up cleanly beside cheek/head (keeps waving hand comfortably inside 9:16 frame)
            p.set_euler(
                BoneId::UpperArmR,
                0.04 + env * 0.24,
                env * (-0.48),
                0.14 + env * (0.98 + wag_arm * 0.11),
            );
            p.set_euler(
                BoneId::ForeArmR,
                -0.20 - env * 0.12,
                0.0,
                env * (1.58 + wag_forearm * 0.26),
            );
            p.set_euler(BoneId::HandR, -0.06 * env, 1.10 * env, env * wag_wrist * 0.22);
            // Left arm rests relaxed near hip with subtle counter-balance (never stiffly flared out)
            p.set_euler(BoneId::UpperArmL, 0.06 + nod * 0.03, 0.0, -0.14 - env * 0.08);
            p.set_euler(BoneId::ForeArmL, -0.26 - env * 0.08, 0.0, 0.10);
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
