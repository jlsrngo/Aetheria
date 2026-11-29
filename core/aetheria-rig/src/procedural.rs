//! Studio-grade procedural 3-layer biomechanics generators:
//! - True 4-phase Contact -> Down -> Passing -> Up upright walk/run/sneak with speed-matched stride,
//!   dynamic hip sway/tilt, shoulder counter-rotation, overlapping forearm drag, and heel-to-toe roll.
//! - Anticipation + Cushioned Squash/Settle + Living Idle for `sit_front`, `stand_up`, `turn`, and `stand_then_turn_360`.
//! - Weight-shifted full-body upper overrides (`wave`, `point`, `shrug`, `think_chin`, `talk_gesture`).

use crate::motion::{eval_ease, ActorTimelineState};
use crate::physics::{evaluate_ballistic_jump, volume_preserving_squash};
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
        "walk" | "run" | "sneak" => {
            let is_run = st.base_action.eq_ignore_ascii_case("run");
            let is_sneak = st.base_action.eq_ignore_ascii_case("sneak");

            // True anime/cartoon locomotion gait timing:
            // - Walk: 60% stance / 40% swing -> 10% smooth double-support
            // - Sneak: 64% stance / 36% swing -> deliberate creeping transfer
            // - Run: 36% stance / 64% swing -> 14% pure airborne FLIGHT phase on every step!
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

            // Speed-coupled stride with EXACT zero-slip lock during flat stance (adapted from Sprite-Forge gait)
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

            // Lively cartoon/anime vertical bounce & airborne flight:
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
            // Subtle volume-preserving cartoon/anime squash & stretch on stride impact and airborne launch
            pose.squash_stretch = volume_preserving_squash(
                1.0 + vert_wave * if is_run { 0.045 } else { 0.016 },
            );

            // Lateral weight shift OVER active support foot (Left = -X at phase ~ 0.55*PI, Right = +X at ~ 1.55*PI)
            let support_wave = (phase - 0.15).sin();
            let lateral_sway = -support_wave * if is_run { 0.018 } else { 0.028 } * leg_ratio;
            // Rhythmic forward momentum surge (lunge on push-off, glide over vault)
            let forward_surge = -(phase * 2.0 + 0.30).cos() * if is_run { 0.032 } else { 0.014 } * leg_ratio;
            pose.pelvis_offset = Vec3::new(lateral_sway, base_y + vert_wave * bob_amp, forward_surge);

            // EXPRESSIVE CARTOON / ANIME SPINE WAVE (Delayed S-Curve Overlap: Pelvis -> Lower -> Upper -> Neck -> Head!)
            // Each segment lags its parent by ~0.26 rad so the torso breathes & flows like hand-drawn animation.
            let hip_twist = phase.cos() * if is_run { 0.28 } else { 0.165 };
            let hip_roll = -support_wave * if is_run { 0.085 } else { 0.078 };
            let hip_pitch = if is_run {
                0.14 + (phase * 2.0 + 0.25).cos() * 0.055
            } else {
                0.03 + (phase * 2.0 + 0.25).cos() * 0.032
            };
            pose.set_euler(BoneId::Pelvis, hip_pitch, hip_twist, hip_roll);

            let forward_lean = if is_run {
                0.29 // bold dynamic anime/cartoon sprint lean!
            } else if is_sneak {
                0.24
            } else {
                0.085
            };
            // Delayed spine wave: lower spine lags pelvis by 0.28 rad, chest lags by 0.52 rad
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

            // Expressive cartoon/anime Head attitude: locks eyes forward with lively rhythmic nod & gentle swagger tilt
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

            // C∞ ANTI-JITTER FOOT TRAJECTORY (inspired by Agent Sprite Forge `rig_animate.py` `_target` + `foot_offset`):
            // - Stance: linear Z (EXACT 0 mm slip) + smooth C1 heel-to-toe roll with exact analytic floor height
            // - Swing: single unified `0.5 - 0.5 * cos(PI * u)` progression (STRICTLY MONOTONIC, ZERO JITTER!)
            let walk_hip_w = props.hip_half_width * scale * if is_run { 0.64 } else { 0.78 };
            let swing_lift = if is_run {
                0.155 * s_leg // energetic anime/cartoon high heel-kick & knee-drive!
            } else if is_sneak {
                0.048 * s_leg
            } else {
                0.056 * s_leg
            };
            let heel_strike_pitch: f32 = if is_run { -0.28 } else { -0.34 }; // toes UP at heel contact
            let toe_off_pitch: f32 = if is_run { 0.68 } else { 0.48 };      // heel UP / strong toe push-off
            let z_center_bias = if is_run { 0.028 } else { 0.014 } * s_leg;

            let y_heel_contact = shoe_ground_ankle_y(heel_strike_pitch, ankle_h, scale);
            let y_toe_release = shoe_ground_ankle_y(toe_off_pitch, ankle_h, scale);

            let foot_fn = |ph: f32, side: f32| -> FootIkTarget {
                let p = ph.rem_euclid(TAU) / TAU; // 0.0 = Initial Contact
                if p < stance_frac {
                    // STANCE PHASE (p in [0, stance_frac))
                    let u = p / stance_frac; // 0..1 linear
                    let z = z_center_bias + half_stride * (1.0 - 2.0 * u);

                    // Smooth C1 pitch: heel strike (-0.34) -> flat mid-stance (0.0) -> toe push-off (+0.48/+0.68)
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
                    // SWING PHASE (p in [stance_frac, 1.0))
                    let u = (p - stance_frac) / (1.0 - stance_frac); // 0..1
                    let z_start = z_center_bias - half_stride;
                    let z_end = z_center_bias + half_stride;

                    // Single C∞ cosine ease (strictly monotonic 0 -> 1, ZERO backward jump, ZERO jitter!)
                    let z_ease = 0.5 - 0.5 * (u * PI).cos();
                    let z = z_start + (z_end - z_start) * z_ease;

                    // Smooth single-arch swing clearance (peaks slightly early on rear heel-kick, lands softly)
                    let y_base = y_toe_release * (1.0 - u) + y_heel_contact * u;
                    let arch = (u * PI).sin() * (1.16 - 0.32 * u);
                    let y = y_base + arch * swing_lift;

                    // Smooth C∞ foot pitch roll from toe-off -> relaxed passing -> dorsiflexed heel-strike
                    let s_pitch = 0.5 - 0.5 * (u * PI).cos();
                    let mid_relax = -0.10 * (u * PI).sin();
                    let pitch = toe_off_pitch * (1.0 - s_pitch) + heel_strike_pitch * s_pitch + mid_relax;

                    // Gentle outward swing arc (~1.2 cm) so feet glide past cleanly without clipping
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

            // EXPRESSIVE CONTRA-LATERAL CARTOON/ANIME ARM SWING with Clavicle Pump & Overlapping Forearm Lag!
            // Sign convention (-Y hanging arm): pitch_x < 0 swings FORWARD (+Z), pitch_x > 0 swings BACKWARD (-Z).
            // At phase = 0 (Left foot forward): Left arm swings BACK (>0), Right arm swings FORWARD (<0).
            let arm_amp = if is_run {
                1.18 // bold athletic anime/cartoon sprint pump!
            } else if is_sneak {
                0.34
            } else {
                0.72 // generous lively cartoon walk swing!
            };
            let arm_fwd_bias = if is_run { -0.14 } else { -0.07 };
            let arm_phase = phase - 0.14;
            let arm_l = arm_fwd_bias + arm_phase.cos() * arm_amp;
            let arm_r = arm_fwd_bias - arm_phase.cos() * arm_amp;

            // Overlapping elbow flexion trailing shoulder swing by ~0.48 rad
            let fwd_l = (-((phase - 0.48).cos()) * 0.5 + 0.5).clamp(0.0, 1.0);
            let fwd_r = (((phase - 0.48).cos()) * 0.5 + 0.5).clamp(0.0, 1.0);
            let elbow_min = if is_run { -1.25 } else { -0.22 }; // runner keeps elbows tightly bent ~75°-105°!
            let elbow_add = if is_run { -0.55 } else { -0.56 };

            let arm_out_base = if is_run { 0.16 } else { 0.11 };
            let arm_in_carry = if is_run { 0.10 } else { 0.05 };

            pose.set_euler(BoneId::ClavicleL, 0.0, -arm_l * 0.28, -0.04 + fwd_l * 0.05);
            pose.set_euler(
                BoneId::UpperArmL,
                arm_l,
                fwd_l * if is_run { 0.18 } else { 0.11 },
                -arm_out_base + fwd_l * arm_in_carry,
            );
            pose.set_euler(
                BoneId::ForeArmL,
                elbow_min + fwd_l * elbow_add,
                0.0,
                (if is_run { 0.22 } else { 0.08 }) * fwd_l,
            );

            pose.set_euler(BoneId::ClavicleR, 0.0, arm_r * 0.28, 0.04 - fwd_r * 0.05);
            pose.set_euler(
                BoneId::UpperArmR,
                arm_r,
                -fwd_r * if is_run { 0.18 } else { 0.11 },
                arm_out_base - fwd_r * arm_in_carry,
            );
            pose.set_euler(
                BoneId::ForeArmR,
                elbow_min + fwd_r * elbow_add,
                0.0,
                -(if is_run { 0.22 } else { 0.08 }) * fwd_r,
            );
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::WorldSkeleton;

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
            speaking: false,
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

            // 1. Exact zero foot-slip during flat ground-locked mid-stance
            if fl.ground_locked {
                if let Some(prev) = prev_l_locked {
                    let slip = (fl.world_pos.z - prev.z).abs();
                    max_flat_slip = max_flat_slip.max(slip);
                }
                prev_l_locked = Some(fl.world_pos);
            } else {
                prev_l_locked = None;
            }

            // 2. True double-support: both ankles low near floor simultaneously
            if fl.world_pos.y < props.ankle_height + 0.045
                && fr.world_pos.y < props.ankle_height + 0.045
                && (fl.world_pos.z - fr.world_pos.z).abs() > 0.20
            {
                saw_double_support = true;
            }

            // 3. Contra-lateral arm-leg coordination in solved 3D world space:
            // When Left foot is strongly ahead of Right foot, Right hand MUST be ahead of Left hand!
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

            // 4. Stance leg straightens tall during mid-stance passing (< 18° knee bend)
            if fl.ground_locked && (fl.world_pos.z - st.pos.z).abs() < 0.06 {
                let thigh = (skel.bone_pos(BoneId::ShinL) - skel.bone_pos(BoneId::ThighL)).normalize();
                let shin = (skel.bone_pos(BoneId::FootL) - skel.bone_pos(BoneId::ShinL)).normalize();
                let bend_deg = thigh.dot(shin).clamp(-1.0, 1.0).acos().to_degrees();
                min_stance_knee_bend_deg = min_stance_knee_bend_deg.min(bend_deg);

                // 5. Pelvis shifts OVER left support leg (-X) during Left mid-stance!
                if skel.bone_pos(BoneId::Pelvis).x < -0.008 {
                    saw_weight_shift_over_left = true;
                }
            }
        }

        assert!(
            max_flat_slip < 0.001,
            "stance foot slipped {:.5}m (>1mm)",
            max_flat_slip
        );
        assert!(saw_double_support, "expected true double-support overlap");
        assert!(
            saw_contralateral_peak,
            "expected contra-lateral peak sample"
        );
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
                let t = step as f32 / 120.0; // high-res 120fps jitter check
                let mut st = make_walk_state(t, speed);
                st.base_action = action.to_string();
                let pose = build_procedural_pose(&st, props, 1.0, t);
                let skel = WorldSkeleton::solve(&pose, props, 1.0);

                let fl = pose.foot_ik_l.expect("foot_ik_l");
                let _ = pose.foot_ik_r.expect("foot_ik_r");
                let fl_local = fl.world_pos - st.pos;

                // Strictly monotonic forward Z throughout true mid-swing (above toe-off height) -> ZERO foot jitter!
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

                // Check true airborne flight during run (both feet visibly off ground simultaneously!)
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
