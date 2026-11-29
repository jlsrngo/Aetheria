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

    match st.base_action.trim().to_ascii_lowercase().as_str() {
        "walk" | "run" | "sneak" => {
            let is_run = st.base_action.eq_ignore_ascii_case("run");
            let is_sneak = st.base_action.eq_ignore_ascii_case("sneak");

            // True human gait timing:
            // - Walk: 60% stance / 40% swing -> 10% double-support on every step (both feet contact ground)
            // - Sneak: 64% stance / 36% swing -> careful, deliberate weight transfer
            // - Run: 38% stance / 62% swing -> true airborne flight phase
            let stance_frac = if is_run {
                0.38
            } else if is_sneak {
                0.64
            } else {
                0.60
            };

            // Grieve-style speed-coupled stride + exact zero-slip cadence:
            // During stance (duration = stance_frac / freq), local foot Z travels `2 * half_stride` backward
            // while root travels `move_speed * stance_frac / freq` forward -> EXACT 0.0 m/s ground slip!
            let desired_half_stride = if is_run {
                (0.225 + (st.move_speed - 0.90).clamp(0.0, 1.2) * 0.08) * scale
            } else if is_sneak {
                0.150 * scale
            } else {
                (0.168 + (st.move_speed - 0.45).clamp(-0.15, 0.70) * 0.095) * scale
            };

            let (target_freq, half_stride) = if st.move_speed > 0.08 {
                let raw_freq = (st.move_speed * stance_frac) / (2.0 * desired_half_stride);
                let freq = raw_freq.clamp(
                    if is_run { 1.35 } else { 0.74 },
                    if is_run { 2.35 } else { 1.48 },
                );
                let exact_half = ((st.move_speed * stance_frac) / (2.0 * freq))
                    .clamp(0.08 * scale, 0.255 * scale);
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

            // Start from mid-stance passing (`0.56 * PI`) so transitioning from standing smoothly takes Step 1
            // instead of snapping into mid-stride splits on frame 0.
            let phase = (st.local_t * target_freq * TAU + 0.56 * PI) % TAU;

            // True inverted-pendulum vertical pelvis wave (shifted +0.68 rad so shock absorption happens
            // early while feet are spread, and pelvis is ALREADY TALL & STRAIGHT when feet pass each other!):
            // - p = 0.00 (Heel strike): -0.63 -> leg reaches straight out into contact
            // - p = 0.07 (Down / Loading): -1.00 -> LOWEST (0.554 m) smoothly cushioning landing weight
            // - p = 0.25 (Passing): +0.63 -> pelvis already high (0.579 m, upright stance leg!)
            // - p = 0.32 (Mid-Stance Vault): +1.00 -> HIGHEST (0.584 m, dead-straight tall support leg!)
            let vert_wave = -(phase * 2.0 + 0.68).sin();
            let bob_amp = if is_run {
                0.030
            } else if is_sneak {
                0.013
            } else {
                0.015
            };
            // Max straight-leg hip height = ankle_h (0.055) + thigh (0.265) + shin (0.265) = 0.585 m.
            // With pelvis_height = 0.568, base_y = +0.001 + 0.015 peaks at 0.584 m (upright straight vault)
            // and dips to 0.554 m at early Down (smooth shock-absorption bend, ZERO passing squat!).
            let base_y = if is_sneak {
                -0.078
            } else if is_run {
                -0.014
            } else {
                0.001
            };

            // Lateral weight shift OVER the active stance leg:
            // Left leg (-X) bears weight during phase ~ 0.55*PI -> pelvis shifts to -X!
            // Right leg (+X) bears weight during phase ~ 1.55*PI -> pelvis shifts to +X!
            let support_wave = (phase - 0.15).sin(); // +1 on Left stance, -1 on Right stance
            let lateral_sway = -support_wave * if is_run { 0.014 } else { 0.022 };
            // Subtle forward-back momentum surge (accelerates on push-off, eases over mid-stance vault)
            let forward_surge = -(phase * 2.0).cos() * if is_run { 0.018 } else { 0.010 };
            pose.pelvis_offset = Vec3::new(lateral_sway, base_y + vert_wave * bob_amp, forward_surge);

            // Pelvic rotations (right-handed +Y up, +Z forward, -X Left, +X Right):
            // - yaw_y > 0 pushes Left hip (-X) forward (+Z) -> peaks at phase = 0 (Left heel strike)
            // - roll_z < 0 drops Right hip (+X, swing leg) down while Left hip (-X, support) stays up!
            let hip_twist = phase.cos() * if is_run { 0.18 } else { 0.135 };
            let hip_roll = -support_wave * if is_run { 0.055 } else { 0.058 };
            let hip_pitch = 0.025 + (phase * 2.0).cos() * 0.022;
            pose.set_euler(BoneId::Pelvis, hip_pitch, hip_twist, hip_roll);

            // Counter-rotating ribcage/shoulders & natural slight forward travel lean
            let forward_lean = if is_run {
                0.20
            } else if is_sneak {
                0.22
            } else {
                0.068
            };
            pose.set_euler(
                BoneId::SpineLower,
                forward_lean - hip_pitch * 0.5 + vert_wave * 0.015,
                -hip_twist * 0.60,
                -hip_roll * 0.55,
            );
            pose.set_euler(
                BoneId::SpineUpper,
                0.015 - vert_wave * 0.018,
                -hip_twist * 1.35,
                -hip_roll * 0.75,
            );
            // Neck + Head stabilize horizon & lock gaze straight ahead with soft follow-through nod
            let head_nod = -((phase * 2.0 - 0.35).sin()) * 0.028;
            pose.set_euler(
                BoneId::Neck,
                -forward_lean * 0.35,
                hip_twist * 0.35,
                hip_roll * 0.15,
            );
            pose.set_euler(
                BoneId::Head,
                -forward_lean * 0.55 + head_nod,
                hip_twist * 0.55,
                hip_roll * 0.15,
            );

            // Realistic human foot trajectory (heel-rocker -> flat zero-slip stance -> toe push-off ->
            // low trailing-heel swing -> ballistic pendulum heel-strike reach)
            let walk_hip_w = props.hip_half_width * scale * if is_run { 0.68 } else { 0.78 };
            let swing_peak_lift = if is_run {
                0.115 * scale
            } else if is_sneak {
                0.042 * scale
            } else {
                0.052 * scale
            };
            let heel_strike_pitch: f32 = if is_run { -0.24 } else { -0.32 }; // toes UP at heel contact
            let toe_off_pitch: f32 = if is_run { 0.58 } else { 0.48 };      // heel UP / toes pushing ground
            let heel_rocker_lift = 0.042 * scale * (-heel_strike_pitch).sin();
            let toe_pivot_len = 0.072 * scale;
            let z_center_bias = 0.012 * scale; // slightly ahead of hip for natural CoM alignment

            let foot_fn = |ph: f32, side: f32| -> FootIkTarget {
                let p = ph.rem_euclid(TAU) / TAU; // 0.0 = Heel Strike
                if p < stance_frac {
                    // STANCE PHASE (p in [0, stance_frac))
                    let u = p / stance_frac; // 0..1 linear
                    let z_base = z_center_bias + half_stride * (1.0 - 2.0 * u);

                    if u < 0.17 {
                        // Initial contact -> Loading response (Heel Rocker: heel stays on ground as sole rolls flat)
                        let r = u / 0.17;
                        let smooth = r * r * (3.0 - 2.0 * r);
                        let pitch = heel_strike_pitch * (1.0 - smooth);
                        let lift = heel_rocker_lift * (1.0 - smooth);
                        FootIkTarget {
                            world_pos: st.pos + rot * Vec3::new(side * walk_hip_w, ankle_h + lift, z_base),
                            ground_locked: lift < 0.002,
                            foot_yaw_rad: yaw_rad + side * 0.055, // natural subtle ~3° toe-out
                            foot_pitch_rad: pitch,
                        }
                    } else if u <= 0.70 {
                        // Mid-Stance: 100% flat sole locked tightly to ground (EXACT zero slip!)
                        FootIkTarget {
                            world_pos: st.pos + rot * Vec3::new(side * walk_hip_w, ankle_h, z_base),
                            ground_locked: true,
                            foot_yaw_rad: yaw_rad + side * 0.055,
                            foot_pitch_rad: 0.0,
                        }
                    } else {
                        // Terminal Stance -> Pre-Swing (Forefoot Rocker: heel peels up while toes stay planted!)
                        let r = (u - 0.70) / 0.30;
                        let ease_r = r * r * (2.0 - r * 0.65).min(1.0); // smooth toe roll acceleration
                        let pitch = toe_off_pitch * ease_r;
                        let heel_lift = toe_pivot_len * pitch.sin();
                        let pivot_z_comp = toe_pivot_len * (1.0 - pitch.cos());
                        FootIkTarget {
                            world_pos: st.pos
                                + rot * Vec3::new(side * walk_hip_w, ankle_h + heel_lift, z_base + pivot_z_comp),
                            ground_locked: false,
                            foot_yaw_rad: yaw_rad + side * 0.055,
                            foot_pitch_rad: pitch,
                        }
                    }
                } else {
                    // SWING PHASE (p in [stance_frac, 1.0))
                    let u = (p - stance_frac) / (1.0 - stance_frac); // 0..1

                    // Exact boundary match at u = 0 (toe-off) and u = 1 (heel-strike):
                    let z_start = z_center_bias - half_stride + toe_pivot_len * (1.0 - toe_off_pitch.cos());
                    let z_end = z_center_bias + half_stride;
                    let y_start = ankle_h + toe_pivot_len * toe_off_pitch.sin();
                    let y_end = ankle_h + heel_rocker_lift;

                    // Asymmetric ballistic pendulum Z progression:
                    // Accelerates smoothly out of toe-off, whips forward through mid-swing,
                    // then decelerates gently into heel-strike (zero robotic snap).
                    let z_ease = if u < 0.55 {
                        let k = u / 0.55;
                        0.50 * k * k * (2.0 - k * 0.35) / 0.825
                    } else {
                        let k = (u - 0.55) / 0.45;
                        0.50 + 0.50 * (1.0 - (1.0 - k).powi(2))
                    }
                    .clamp(0.0, 1.0);
                    let z = z_start + (z_end - z_start) * z_ease;

                    // Low, natural human swing arc:
                    // Peaks early behind/under hip (~u = 0.25) as trailing heel flicks up,
                    // skims low past passing ankle (~u = 0.50), then lowers smoothly into heel strike!
                    let y_base = y_start * (1.0 - u) + y_end * u;
                    let clearance_bump = ((u * PI).sin()) * (1.0 - 0.55 * u) * (swing_peak_lift - 0.020 * scale).max(0.012 * scale);
                    let y = y_base + clearance_bump;

                    // Natural ankle pitch during swing:
                    // Toe-off plantarflexion (+0.48) -> relaxed neutral at passing (0.0) -> dorsiflexed (-0.32) for heel strike
                    let pitch = if u < 0.45 {
                        let k = u / 0.45;
                        let s = k * k * (3.0 - 2.0 * k);
                        toe_off_pitch * (1.0 - s) - 0.05 * s
                    } else {
                        let k = (u - 0.45) / 0.55;
                        let s = k * k * (3.0 - 2.0 * k);
                        -0.05 * (1.0 - s) + heel_strike_pitch * s
                    };

                    // Tiny outward arc (~1 cm) during passing so swinging shoe clears stance ankle cleanly
                    let lateral_clear = side * (walk_hip_w + (u * PI).sin() * 0.012 * scale);

                    FootIkTarget {
                        world_pos: st.pos + rot * Vec3::new(lateral_clear, y, z),
                        ground_locked: false,
                        foot_yaw_rad: yaw_rad + side * 0.055,
                        foot_pitch_rad: pitch,
                    }
                }
            };

            pose.foot_ik_l = Some(foot_fn(phase, -1.0));
            pose.foot_ik_r = Some(foot_fn(phase + PI, 1.0));

            // TRUE CONTRA-LATERAL HUMAN ARM SWING with clavicle roll & overlapping forearm lag!
            // Sign convention (hanging arm along -Y, right-handed +X axis):
            //   pitch_x < 0 -> arm swings FORWARD (+Z)
            //   pitch_x > 0 -> arm swings BACKWARD (-Z)
            // At phase = 0 (Left Foot FORWARD, Right Foot BACKWARD):
            //   Left Arm MUST swing BACKWARD (`arm_l > 0`), Right Arm MUST swing FORWARD (`arm_r < 0`)!
            let arm_amp = if is_run {
                0.95
            } else if is_sneak {
                0.30
            } else {
                0.60
            };
            let arm_fwd_bias = if is_run { -0.10 } else { -0.06 }; // arms swing slightly further forward than back
            let arm_phase = phase - 0.16; // arms lag leg stride slightly by inertia
            let arm_l = arm_fwd_bias + arm_phase.cos() * arm_amp;  // > 0 (back) at phase=0, < 0 (fwd) at phase=PI
            let arm_r = arm_fwd_bias - arm_phase.cos() * arm_amp;  // < 0 (fwd) at phase=0, > 0 (back) at phase=PI

            // Overlapping elbow flexion: forearm lags ~0.46 rad behind shoulder swing.
            // Keeps a soft natural bend (~12°) behind the hip instead of locking stiff; bends ~37° swinging forward!
            let fwd_l = (-((phase - 0.52).cos()) * 0.5 + 0.5).clamp(0.0, 1.0); // 1 when Left arm forward
            let fwd_r = (((phase - 0.52).cos()) * 0.5 + 0.5).clamp(0.0, 1.0);  // 1 when Right arm forward
            let elbow_min = if is_run { -0.92 } else { -0.20 };
            let elbow_add = if is_run { -0.62 } else { -0.44 };

            // Clavicles protract forward with forward arm swing & counter-roll softly
            pose.set_euler(BoneId::ClavicleL, 0.0, -arm_l * 0.24, -0.03 + fwd_l * 0.03);
            pose.set_euler(
                BoneId::UpperArmL,
                arm_l,
                fwd_l * 0.10,
                -0.11 + fwd_l * 0.04, // subtle natural inward carry as hand swings forward
            );
            pose.set_euler(BoneId::ForeArmL, elbow_min + fwd_l * elbow_add, 0.0, 0.06 * fwd_l);

            pose.set_euler(BoneId::ClavicleR, 0.0, arm_r * 0.24, 0.03 - fwd_r * 0.03);
            pose.set_euler(
                BoneId::UpperArmR,
                arm_r,
                -fwd_r * 0.10,
                0.11 - fwd_r * 0.04,
            );
            pose.set_euler(BoneId::ForeArmR, elbow_min + fwd_r * elbow_add, 0.0, -0.06 * fwd_r);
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
}
