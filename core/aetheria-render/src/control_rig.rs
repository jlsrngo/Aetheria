//! Anatomical Control Rig for LLM-directed freeform 3D character animation.
//!
//! Instead of asking an LLM to author raw 20-bone Euler angles (which causes stiff/inverted joints),
//! the LLM authors high-level semantic controls (`ControlRigKeyframe`) specifying *which* body parts
//! move and *how far* (`turn_yaw_deg`, `crouch`, `lean_forward`, `chest_twist`, `arm_l/r`, `leg_l/r`),
//! while Rust strictly enforces human anatomical joint limits, 1-DOF elbow/knee hinges, torso-capsule
//! anti-clipping, 2-bone grounded Foot IK, and smooth F-Curve interpolation.

use crate::control_channels::ControlChannels;
use crate::fcurve::eval_fcurve_ease;
use crate::physics::volume_preserving_squash;
use crate::skeleton::{BoneId, FootIkTarget, RigProportions, SkeletonPose};
use glam::{EulerRot, Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Fixed 1:1 channel index mapping matching `control_channels.json` (Class B Rust accessor table, Gerbang K4a).
pub const CHANNEL_ACCESSOR_IDS: [&str; 33] = [
    "turnYawDeg",
    "crouch",
    "leanForward",
    "leanSide",
    "chestTwist",
    "hipSway",
    "headYaw",
    "headPitch",
    "headRoll",
    "armL.raise",
    "armL.forward",
    "armL.out",
    "armL.bend",
    "armL.twist",
    "armR.raise",
    "armR.forward",
    "armR.out",
    "armR.bend",
    "armR.twist",
    "legL.forward",
    "legL.out",
    "legL.lift",
    "legL.turnDeg",
    "legR.forward",
    "legR.out",
    "legR.lift",
    "legR.turnDeg",
    "jumpHeight",
    "shoulderShrugL",
    "shoulderShrugR",
    "squash.x",
    "squash.y",
    "squash.z",
];

/// Semantic arm control (`-1..1` normalized ranges, clamped to human anatomy).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArmControl {
    /// Arm elevation: `-0.5` relaxed down, `0.0` natural hang, `0.5` shoulder level, `1.0` overhead.
    #[serde(default)]
    pub raise: f32,
    /// Forward/backward reach: `-0.6` behind back, `0.0` side, `1.0` straight forward.
    #[serde(default)]
    pub forward: f32,
    /// Lateral spread: `-0.5` across chest (anti-clipped!), `0.0` neutral, `1.0` wide T-spread.
    #[serde(default)]
    pub out: f32,
    /// Strict 1-DOF elbow flexion (`0.0` nearly straight 6 deg .. `1.0` tightly bent 132 deg).
    #[serde(default)]
    pub bend: f32,
    /// Upper-arm axial roll (`-1.0` inward .. `+1.0` outward).
    #[serde(default)]
    pub twist: f32,
}

impl ArmControl {
    pub(crate) fn sanitized(self) -> Self {
        let f = |v: f32, lo: f32, hi: f32| if v.is_finite() { v.clamp(lo, hi) } else { 0.0 };
        Self {
            raise: f(self.raise, -0.5, 1.0),
            forward: f(self.forward, -0.6, 1.0),
            out: f(self.out, -0.55, 1.0),
            bend: f(self.bend, 0.0, 1.0),
            twist: f(self.twist, -1.0, 1.0),
        }
    }

    fn lerp(self, other: Self, w: f32) -> Self {
        let l = |a: f32, b: f32| a + (b - a) * w;
        Self {
            raise: l(self.raise, other.raise),
            forward: l(self.forward, other.forward),
            out: l(self.out, other.out),
            bend: l(self.bend, other.bend),
            twist: l(self.twist, other.twist),
        }
    }
}

/// Semantic leg & foot control (solved through 2-bone IK with strict forward knee pole).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegControl {
    /// Forward/backward step (`-0.8` step back .. `+1.0` step/kick forward).
    #[serde(default)]
    pub forward: f32,
    /// Outward/inward step (`-0.35` cross slightly inward .. `+1.0` wide side step/kick).
    #[serde(default)]
    pub out: f32,
    /// Vertical lift off the ground (`0.0` firmly planted on floor .. `1.0` high knee/kick).
    #[serde(default)]
    pub lift: f32,
    /// Foot turnout around vertical axis in degrees (`-40` inward .. `+55` outward).
    #[serde(default)]
    pub turn_deg: f32,
}

impl LegControl {
    pub fn sanitized(self) -> Self {
        let f = |v: f32, lo: f32, hi: f32| if v.is_finite() { v.clamp(lo, hi) } else { 0.0 };
        Self {
            forward: f(self.forward, -0.8, 1.0),
            out: f(self.out, -0.35, 1.0),
            lift: f(self.lift, 0.0, 1.0),
            turn_deg: f(self.turn_deg, -40.0, 55.0),
        }
    }

    fn lerp(self, other: Self, w: f32) -> Self {
        let l = |a: f32, b: f32| a + (b - a) * w;
        Self {
            forward: l(self.forward, other.forward),
            out: l(self.out, other.out),
            lift: l(self.lift, other.lift),
            turn_deg: l(self.turn_deg, other.turn_deg),
        }
    }
}

/// Full-body semantic pose controlled by the LLM.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlRigPose {
    /// Full body yaw rotation in degrees (`-180..+180`, wraps smoothly across 360 deg).
    #[serde(default)]
    pub turn_yaw_deg: f32,
    /// Squat / knee-bend depth (`0.0` standing tall .. `1.0` deep crouch, keeps planted feet nailed!).
    #[serde(default)]
    pub crouch: f32,
    /// Torso forward/backward lean (`-0.6` lean back .. `+1.0` bow/lean forward).
    #[serde(default)]
    pub lean_forward: f32,
    /// Lateral torso tilt (`-1.0` right .. `+1.0` left).
    #[serde(default)]
    pub lean_side: f32,
    /// Ribcage/shoulder counter-twist (`-1.0` right .. `+1.0` left, up to +-42 deg).
    #[serde(default)]
    pub chest_twist: f32,
    /// Lateral hip shift over planted feet (`-1.0` right .. `+1.0` left).
    #[serde(default)]
    pub hip_sway: f32,
    /// Head yaw in degrees (`-65..+65`).
    #[serde(default)]
    pub head_yaw: f32,
    /// Head pitch in degrees (`-38..+38`, positive looks down).
    #[serde(default)]
    pub head_pitch: f32,
    /// Head roll/tilt in degrees (`-30..+30`).
    #[serde(default)]
    pub head_roll: f32,
    #[serde(default)]
    pub arm_l: ArmControl,
    #[serde(default)]
    pub arm_r: ArmControl,
    #[serde(default)]
    pub leg_l: LegControl,
    #[serde(default)]
    pub leg_r: LegControl,
    /// Airborne vertical jump height in meters (`0.0..=2.0`), cleanly lifting pelvis and releasing foot ground-lock.
    #[serde(default)]
    pub jump_height: f32,
    /// Left clavicle shrug amount (`-1.0` depressed .. `0.0` neutral .. `+1.0` lifted).
    #[serde(default)]
    pub shoulder_shrug_l: f32,
    /// Right clavicle shrug amount (`-1.0` depressed .. `0.0` neutral .. `+1.0` lifted).
    #[serde(default)]
    pub shoulder_shrug_r: f32,
    /// Optional explicit squash & stretch `(sx, sy, sz)` multiplier (`0.78..=1.28`).
    #[serde(default)]
    pub squash_stretch: Option<[f32; 3]>,
    /// When true, aims head & pupils smoothly toward active camera even across body turns.
    #[serde(default)]
    pub look_at_camera: bool,
}

impl ControlRigPose {
    pub fn get(&self, idx: usize) -> Option<f32> {
        Some(match idx {
            0 => self.turn_yaw_deg,
            1 => self.crouch,
            2 => self.lean_forward,
            3 => self.lean_side,
            4 => self.chest_twist,
            5 => self.hip_sway,
            6 => self.head_yaw,
            7 => self.head_pitch,
            8 => self.head_roll,
            9 => self.arm_l.raise,
            10 => self.arm_l.forward,
            11 => self.arm_l.out,
            12 => self.arm_l.bend,
            13 => self.arm_l.twist,
            14 => self.arm_r.raise,
            15 => self.arm_r.forward,
            16 => self.arm_r.out,
            17 => self.arm_r.bend,
            18 => self.arm_r.twist,
            19 => self.leg_l.forward,
            20 => self.leg_l.out,
            21 => self.leg_l.lift,
            22 => self.leg_l.turn_deg,
            23 => self.leg_r.forward,
            24 => self.leg_r.out,
            25 => self.leg_r.lift,
            26 => self.leg_r.turn_deg,
            27 => self.jump_height,
            28 => self.shoulder_shrug_l,
            29 => self.shoulder_shrug_r,
            30 => self.squash_stretch.map_or(1.0, |s| s[0]),
            31 => self.squash_stretch.map_or(1.0, |s| s[1]),
            32 => self.squash_stretch.map_or(1.0, |s| s[2]),
            _ => return None,
        })
    }

    pub fn set(&mut self, idx: usize, v: f32) -> bool {
        match idx {
            0 => self.turn_yaw_deg = v,
            1 => self.crouch = v,
            2 => self.lean_forward = v,
            3 => self.lean_side = v,
            4 => self.chest_twist = v,
            5 => self.hip_sway = v,
            6 => self.head_yaw = v,
            7 => self.head_pitch = v,
            8 => self.head_roll = v,
            9 => self.arm_l.raise = v,
            10 => self.arm_l.forward = v,
            11 => self.arm_l.out = v,
            12 => self.arm_l.bend = v,
            13 => self.arm_l.twist = v,
            14 => self.arm_r.raise = v,
            15 => self.arm_r.forward = v,
            16 => self.arm_r.out = v,
            17 => self.arm_r.bend = v,
            18 => self.arm_r.twist = v,
            19 => self.leg_l.forward = v,
            20 => self.leg_l.out = v,
            21 => self.leg_l.lift = v,
            22 => self.leg_l.turn_deg = v,
            23 => self.leg_r.forward = v,
            24 => self.leg_r.out = v,
            25 => self.leg_r.lift = v,
            26 => self.leg_r.turn_deg = v,
            27 => self.jump_height = v,
            28 => self.shoulder_shrug_l = v,
            29 => self.shoulder_shrug_r = v,
            30..=32 => {
                let mut arr = self.squash_stretch.unwrap_or([1.0, 1.0, 1.0]);
                arr[idx - 30] = v;
                self.squash_stretch = Some(arr);
            }
            _ => return false,
        }
        true
    }

    pub fn sanitize_with_registry(self, reg: &ControlChannels) -> Self {
        let mut out = self;
        for (slot, &id) in CHANNEL_ACCESSOR_IDS.iter().enumerate() {
            if slot >= 30 && out.squash_stretch.is_none() {
                continue;
            }
            let Ok(ri) = reg.index_of(id) else { continue };
            let Some(ch) = reg.get(ri) else { continue };
            let raw = out.get(slot).unwrap_or(ch.default);
            let clean = if ch.wrap {
                if !raw.is_finite() {
                    ch.default
                } else {
                    let span = (ch.max - ch.min).max(1e-6);
                    let shifted = (raw - ch.default).rem_euclid(span);
                    if shifted > (ch.max - ch.default) {
                        shifted - span + ch.default
                    } else {
                        shifted + ch.default
                    }
                }
            } else if raw.is_finite() {
                raw.clamp(ch.min, ch.max)
            } else {
                ch.default
            };
            let _ = out.set(slot, clean);
        }
        out
    }

    pub fn sanitized(self) -> Self {
        self.sanitize_with_registry(ControlChannels::load_embedded())
    }

    pub fn lerp(self, other: Self, w: f32) -> Self {
        let l = |a: f32, b: f32| a + (b - a) * w;
        // Shortest-arc yaw interpolation across +-180 deg boundary
        let mut dyaw = (other.turn_yaw_deg - self.turn_yaw_deg) % 360.0;
        if dyaw > 180.0 {
            dyaw -= 360.0;
        } else if dyaw < -180.0 {
            dyaw += 360.0;
        }
        let ss = if self.squash_stretch.is_some() || other.squash_stretch.is_some() {
            let a = self.squash_stretch.unwrap_or([1.0, 1.0, 1.0]);
            let b = other.squash_stretch.unwrap_or([1.0, 1.0, 1.0]);
            Some([l(a[0], b[0]), l(a[1], b[1]), l(a[2], b[2])])
        } else {
            None
        };
        Self {
            turn_yaw_deg: self.turn_yaw_deg + dyaw * w,
            crouch: l(self.crouch, other.crouch),
            lean_forward: l(self.lean_forward, other.lean_forward),
            lean_side: l(self.lean_side, other.lean_side),
            chest_twist: l(self.chest_twist, other.chest_twist),
            hip_sway: l(self.hip_sway, other.hip_sway),
            head_yaw: l(self.head_yaw, other.head_yaw),
            head_pitch: l(self.head_pitch, other.head_pitch),
            head_roll: l(self.head_roll, other.head_roll),
            arm_l: self.arm_l.lerp(other.arm_l, w),
            arm_r: self.arm_r.lerp(other.arm_r, w),
            leg_l: self.leg_l.lerp(other.leg_l, w),
            leg_r: self.leg_r.lerp(other.leg_r, w),
            jump_height: l(self.jump_height, other.jump_height),
            shoulder_shrug_l: l(self.shoulder_shrug_l, other.shoulder_shrug_l),
            shoulder_shrug_r: l(self.shoulder_shrug_r, other.shoulder_shrug_r),
            squash_stretch: ss,
            look_at_camera: if w >= 0.5 {
                other.look_at_camera
            } else {
                self.look_at_camera
            },
        }
    }
}

/// Timed keyframe for an actor's Anatomical Control Rig track.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlRigKeyframe {
    pub t: f32,
    #[serde(default)]
    pub ease: Option<String>,
    #[serde(default)]
    pub hand_pose: Option<String>,
    #[serde(default)]
    pub hand_l_pose: Option<String>,
    #[serde(default)]
    pub hand_r_pose: Option<String>,
    #[serde(flatten)]
    pub pose: ControlRigPose,
}

fn solve_arm_rotations(ctrl: ArmControl, is_left: bool) -> (Quat, Quat) {
    // WorldSkeleton convention: Left limbs sit at `-X`, Right limbs at `+X`, arms hang along `-Y`.
    // Right-hand Rz(a) maps (0,-1,0) -> (+sin(a), -cos(a), 0), so Left outward abduction is `roll_z < 0` (`sign = -1.0`).
    let sign = if is_left { -1.0f32 } else { 1.0f32 };
    let c = ctrl.sanitized();

    // Torso-capsule anti-clipping: when arm crosses inward (`out < -0.10`), push it forward
    // so forearm & hand stay cleanly in front of the chest instead of clipping into the tunic!
    let inward_clip = (-c.out - 0.10).max(0.0);
    let safe_fwd = (c.forward + inward_clip * 0.72).clamp(-0.6, 1.0);

    // Upper-arm orientation in WorldSkeleton rest frame (-Y hanging down, -X left, +X right, +Z forward):
    // - `pitch_x`: negative pitches -Y forward (+Z) up toward overhead
    // - `roll_z`: negative abducts LeftArm (-X) outward/upward; positive abducts RightArm (+X) outward/upward
    // - `yaw_y`: axial shoulder twist
    let pitch_x = -(safe_fwd * 1.48 + c.raise.max(0.0) * 0.32).clamp(-0.95, 2.55);
    let abduct = (0.14 + c.out * 1.38 + c.raise * 1.15).clamp(-0.38, 2.75);
    let roll_z = sign * abduct;
    let yaw_y = sign * (c.twist * 0.65 - inward_clip * 0.55);

    let upper_q = Quat::from_euler(EulerRot::YXZ, yaw_y, pitch_x, roll_z).normalize();

    // Strict 1-DOF anatomical elbow hinge around local X: `[6 deg, 132 deg]` (never bends backward!)
    let elbow_rad = (6.0f32 + c.bend * 126.0f32).to_radians();
    let fore_q = Quat::from_rotation_x(-elbow_rad).normalize();
    (upper_q, fore_q)
}

/// Evaluates an actor's `ControlRigKeyframe` track at `t` into a grounded, anatomically-safe `SkeletonPose`.
pub fn evaluate_control_rig_pose(
    keys: &[ControlRigKeyframe],
    t: f32,
    anchor_pos: Vec3,
    base_yaw_rad: f32,
    props: RigProportions,
    scale: f32,
) -> SkeletonPose {
    if keys.is_empty() {
        return SkeletonPose::default();
    }

    let mut sorted: Vec<&ControlRigKeyframe> = keys.iter().collect();
    sorted.sort_by(|a, b| a.t.total_cmp(&b.t));

    let p = if t <= sorted[0].t {
        sorted[0].pose.sanitized()
    } else if t >= sorted[sorted.len() - 1].t {
        sorted[sorted.len() - 1].pose.sanitized()
    } else {
        let mut idx = 0usize;
        for i in 0..(sorted.len() - 1) {
            if t >= sorted[i].t && t <= sorted[i + 1].t {
                idx = i;
                break;
            }
        }
        let k0 = sorted[idx];
        let k1 = sorted[idx + 1];
        let span = (k1.t - k0.t).max(1e-4);
        let u = ((t - k0.t) / span).clamp(0.0, 1.0);
        let w = eval_fcurve_ease(k1.ease.as_deref().or(k0.ease.as_deref()), None, u);
        k0.pose.sanitized().lerp(k1.pose.sanitized(), w).sanitized()
    };

    solve_control_rig_pose(p, anchor_pos, base_yaw_rad, props, scale)
}

/// Class-B quantized pivot-turn cadence step: 90 deg per full left+right alternating cycle.
pub(crate) const TURN_STEP_YAW_RAD: f32 = std::f32::consts::FRAC_PI_2;
/// Class-B swing foot clearance height (meters) while rotating during an in-place turn step.
pub(crate) const TURN_STEP_LIFT_M: f32 = 0.062;

/// Stateless alternating step-yaw pivot for grounded feet during yaw rotation.
/// - Returns `(foot_yaw_rad, step_lift_m, ground_locked)`.
/// - When `|turn_yaw_rad| <= 0.005`, keeps feet 100% locked at `base_yaw_rad + turn_yaw_rad`.
/// - During turns, Left unlocks over cycle `(0.08..0.42)` and Right over `(0.58..0.92)`, so only
///   one foot ever steps at a time and every `ground_locked = true` foot sits at a piecewise-constant yaw (`0.00 mm` drift).
pub(crate) fn compute_turn_step_foot(
    base_yaw_rad: f32,
    turn_yaw_rad: f32,
    is_left: bool,
) -> (f32, f32, bool) {
    if turn_yaw_rad.abs() <= 0.005 {
        return (base_yaw_rad + turn_yaw_rad, 0.0, true);
    }
    let u = turn_yaw_rad / TURN_STEP_YAW_RAD;
    let sign = u.signum();
    let abs_u = u.abs();
    let base_bin = abs_u.floor();
    let frac = abs_u - base_bin;
    let (win_a, win_b) = if is_left {
        (0.03f32, 0.47f32)
    } else {
        (0.53f32, 0.97f32)
    };

    let (step_bin, lift, locked) = if frac < win_a {
        (base_bin, 0.0, true)
    } else if frac > win_b {
        (base_bin + 1.0, 0.0, true)
    } else {
        let p = ((frac - win_a) / (win_b - win_a)).clamp(0.0, 1.0);
        let smooth = p * p * (3.0 - 2.0 * p);
        (
            base_bin + smooth,
            TURN_STEP_LIFT_M * (p * std::f32::consts::PI).sin(),
            false,
        )
    };
    (
        base_yaw_rad + sign * step_bin * TURN_STEP_YAW_RAD,
        lift,
        locked,
    )
}

/// Solves a single sanitized `ControlRigPose` directly into a grounded `SkeletonPose`
/// without requiring keyframe interpolation (shared by `controlRigKeys` and `channel_motion`).
pub fn solve_control_rig_pose(
    pose_ctrl: ControlRigPose,
    anchor_pos: Vec3,
    base_yaw_rad: f32,
    props: RigProportions,
    scale: f32,
) -> SkeletonPose {
    let p = pose_ctrl.sanitized();
    let s = scale.max(0.2);
    let yaw_rad = base_yaw_rad + p.turn_yaw_deg.to_radians();
    let rot_y = Quat::from_rotation_y(yaw_rad);

    // Pelvis height & lateral sway over planted feet (crouch lowers pelvis; jump lifts whole body cleanly)
    let leg_len = (props.thigh_len + props.shin_len) * s;
    let crouch_drop = p.crouch * (0.34 * leg_len);
    let jump_y = p.jump_height * s;
    let hip_sway_x = p.hip_sway * (0.11 * s);

    let mut pose = SkeletonPose::default();
    pose.root_pos =
        anchor_pos + rot_y * Vec3::new(hip_sway_x, 0.0, 0.0) + Vec3::new(0.0, jump_y, 0.0);
    pose.root_yaw_rad = yaw_rad;
    pose.pelvis_offset = Vec3::new(0.0, -crouch_drop / s, 0.0);
    pose.squash_stretch = if let Some([sx, sy, sz]) = p.squash_stretch {
        Vec3::new(sx, sy, sz)
    } else if jump_y > 0.02 {
        volume_preserving_squash(1.0 + (p.jump_height * 0.14).clamp(0.0, 0.12))
    } else if p.crouch > 0.35 {
        volume_preserving_squash(1.0 - (p.crouch - 0.35) * 0.12)
    } else {
        Vec3::ONE
    };

    // Split torso lean, side sway, and twist organically across SpineLower -> SpineUpper -> Neck -> Head
    let lean_f = p.lean_forward * 0.58;
    let lean_s = p.lean_side * 0.36;
    let twist = p.chest_twist * 0.72;
    pose.set_rot(
        BoneId::Pelvis,
        Quat::from_euler(EulerRot::YXZ, twist * 0.18, lean_f * 0.22, 0.0),
    );
    pose.set_rot(
        BoneId::SpineLower,
        Quat::from_euler(EulerRot::YXZ, twist * 0.42, lean_f * 0.42, lean_s * 0.45),
    );
    pose.set_rot(
        BoneId::SpineUpper,
        Quat::from_euler(EulerRot::YXZ, twist * 0.40, lean_f * 0.36, lean_s * 0.55),
    );
    pose.set_rot(
        BoneId::Neck,
        Quat::from_euler(
            EulerRot::YXZ,
            p.head_yaw.to_radians() * 0.38,
            p.head_pitch.to_radians() * 0.38,
            p.head_roll.to_radians() * 0.35,
        ),
    );
    pose.set_rot(
        BoneId::Head,
        Quat::from_euler(
            EulerRot::YXZ,
            p.head_yaw.to_radians() * 0.62,
            p.head_pitch.to_radians() * 0.62,
            p.head_roll.to_radians() * 0.65,
        ),
    );

    // Clavicle shoulder shrug (Left -X lifts on -Z roll; Right +X lifts on +Z roll)
    if p.shoulder_shrug_l.abs() > 1e-4 {
        pose.set_euler(
            BoneId::ClavicleL,
            -p.shoulder_shrug_l.max(0.0) * 0.08,
            0.0,
            -p.shoulder_shrug_l * 0.32,
        );
    }
    if p.shoulder_shrug_r.abs() > 1e-4 {
        pose.set_euler(
            BoneId::ClavicleR,
            -p.shoulder_shrug_r.max(0.0) * 0.08,
            0.0,
            p.shoulder_shrug_r * 0.32,
        );
    }

    // Arms: strict 1-DOF anatomical elbows + torso anti-clipping
    let (ul, fl) = solve_arm_rotations(p.arm_l, true);
    let (ur, fr) = solve_arm_rotations(p.arm_r, false);
    pose.set_rot(BoneId::UpperArmL, ul);
    pose.set_rot(BoneId::ForeArmL, fl);
    pose.set_rot(BoneId::UpperArmR, ur);
    pose.set_rot(BoneId::ForeArmR, fr);

    // Legs: 2-bone Foot IK with strict forward knee pole & automatic ground lock when `lift <= 0.02` & not jumping
    let ankle_h = props.ankle_height * s;
    let stance_half_w = props.hip_half_width * s * 1.15;
    let is_airborne = p.jump_height > 0.015;
    let turn_yaw_rad = p.turn_yaw_deg.to_radians();
    let use_step_pivot =
        !is_airborne && p.leg_l.lift <= 0.02 && p.leg_r.lift <= 0.02 && turn_yaw_rad.abs() > 0.005;
    let build_foot_ik = |ctrl: LegControl, is_left: bool, sign: f32| -> FootIkTarget {
        let (eff_yaw, step_lift, step_locked) = if use_step_pivot {
            compute_turn_step_foot(base_yaw_rad, turn_yaw_rad, is_left)
        } else {
            (yaw_rad, 0.0, !is_airborne && ctrl.lift <= 0.02)
        };
        let eff_rot = Quat::from_rotation_y(eff_yaw);
        let local_x = sign * (stance_half_w + ctrl.out * (0.36 * s));
        let local_z = ctrl.forward * (0.44 * s);
        let air_tuck = if is_airborne {
            (p.jump_height * 0.16).min(0.14) * s
        } else {
            0.0
        };
        let local_y = ankle_h + jump_y + air_tuck + (ctrl.lift * (0.46 * s)).max(step_lift * s);
        FootIkTarget {
            world_pos: anchor_pos + eff_rot * Vec3::new(local_x, local_y, local_z),
            ground_locked: step_locked,
            foot_yaw_rad: eff_yaw + sign * ctrl.turn_deg.to_radians(),
            foot_pitch_rad: if step_locked {
                0.0
            } else if is_airborne {
                -0.22
            } else {
                (ctrl.lift * 0.25).max(step_lift * 2.2)
            },
        }
    };
    pose.foot_ik_l = Some(build_foot_ik(p.leg_l, true, -1.0));
    pose.foot_ik_r = Some(build_foot_ik(p.leg_r, false, 1.0));

    pose
}

/// Extracts active `look_at_camera` flag & per-keyframe hand pose overrides from `keys` at `t`.
pub fn sample_control_rig_meta(
    keys: &[ControlRigKeyframe],
    t: f32,
) -> (bool, Option<String>, Option<String>, Option<String>) {
    if keys.is_empty() {
        return (false, None, None, None);
    }
    let mut sorted: Vec<&ControlRigKeyframe> = keys.iter().collect();
    sorted.sort_by(|a, b| a.t.total_cmp(&b.t));
    if t <= sorted[0].t {
        let k = sorted[0];
        return (
            k.pose.look_at_camera,
            k.hand_pose.clone(),
            k.hand_l_pose.clone(),
            k.hand_r_pose.clone(),
        );
    }
    if t >= sorted[sorted.len() - 1].t {
        let k = sorted[sorted.len() - 1];
        return (
            k.pose.look_at_camera,
            k.hand_pose.clone(),
            k.hand_l_pose.clone(),
            k.hand_r_pose.clone(),
        );
    }
    for w in sorted.windows(2) {
        if t >= w[0].t && t <= w[1].t {
            let mid = 0.5 * (w[0].t + w[1].t);
            let look = if t >= mid {
                w[1].pose.look_at_camera
            } else {
                w[0].pose.look_at_camera
            };
            let active = w[0];
            return (
                look,
                active.hand_pose.clone(),
                active.hand_l_pose.clone(),
                active.hand_r_pose.clone(),
            );
        }
    }
    (false, None, None, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::WorldSkeleton;

    #[test]
    fn control_rig_clamps_extreme_llm_inputs_without_nan_or_inverted_joints() {
        let keys = vec![ControlRigKeyframe {
            t: 0.0,
            ease: None,
            pose: ControlRigPose {
                turn_yaw_deg: 999.0,
                crouch: 50.0,
                lean_forward: f32::NAN,
                lean_side: -99.0,
                chest_twist: 42.0,
                hip_sway: -5.0,
                head_yaw: 300.0,
                head_pitch: -300.0,
                head_roll: 200.0,
                arm_l: ArmControl {
                    raise: 9.0,
                    forward: 9.0,
                    out: -9.0,
                    bend: -5.0,
                    twist: 9.0,
                },
                arm_r: ArmControl {
                    raise: -9.0,
                    forward: -9.0,
                    out: 9.0,
                    bend: 9.0,
                    twist: -9.0,
                },
                leg_l: LegControl {
                    forward: 9.0,
                    out: -9.0,
                    lift: -5.0,
                    turn_deg: 999.0,
                },
                leg_r: LegControl {
                    forward: -9.0,
                    out: 9.0,
                    lift: 9.0,
                    turn_deg: -999.0,
                },
                ..Default::default()
            },
            ..Default::default()
        }];
        let props = RigProportions::anime_hero();
        let pose = evaluate_control_rig_pose(&keys, 0.0, Vec3::ZERO, 0.0, props, 1.0);
        let skel = WorldSkeleton::solve(&pose, props, 1.0);
        for bi in 0..crate::skeleton::BONE_COUNT {
            let p = skel.world_pos[bi];
            assert!(
                p.is_finite(),
                "bone {bi} produced non-finite position: {p:?}"
            );
        }
        // Left foot has lift clamped to 0 -> must be grounded near ankle height
        assert!(skel.bone_pos(BoneId::FootL).y <= props.ankle_height + 0.03);
        // Right foot has lift clamped to 1 -> must be clearly elevated
        assert!(skel.bone_pos(BoneId::FootR).y > props.ankle_height + 0.25);
    }

    #[test]
    fn control_rig_interpolates_smoothly_across_90deg_turn_and_deep_crouch() {
        let keys = vec![
            ControlRigKeyframe {
                t: 0.0,
                ease: Some("in_out_cubic".into()),
                pose: ControlRigPose::default(),
                ..Default::default()
            },
            ControlRigKeyframe {
                t: 1.0,
                ease: Some("in_out_cubic".into()),
                pose: ControlRigPose {
                    turn_yaw_deg: 90.0,
                    crouch: 0.75,
                    arm_l: ArmControl {
                        raise: 0.9,
                        out: 0.3,
                        bend: 0.5,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                ..Default::default()
            },
        ];
        let props = RigProportions::anime_hero();
        let p0 = evaluate_control_rig_pose(&keys, 0.0, Vec3::ZERO, 0.0, props, 1.0);
        let pm = evaluate_control_rig_pose(&keys, 0.5, Vec3::ZERO, 0.0, props, 1.0);
        let p1 = evaluate_control_rig_pose(&keys, 1.0, Vec3::ZERO, 0.0, props, 1.0);
        assert!((pm.root_yaw_rad.to_degrees() - 45.0).abs() < 1.0);
        assert!(p1.pelvis_offset.y < p0.pelvis_offset.y - 0.15);
        let s1 = WorldSkeleton::solve(&p1, props, 1.0);
        assert!(s1.bone_pos(BoneId::FootL).y <= props.ankle_height + 0.02);
        assert!(s1.bone_pos(BoneId::FootR).y <= props.ankle_height + 0.02);
    }

    #[test]
    fn control_rig_jump_height_shrug_hands_and_squash_stretch_work() {
        let keys = vec![ControlRigKeyframe {
            t: 0.0,
            hand_pose: Some("peace".into()),
            pose: ControlRigPose {
                shoulder_shrug_l: 0.9,
                shoulder_shrug_r: -0.5,
                jump_height: 0.45,
                squash_stretch: Some([0.92, 1.12, 0.92]),
                look_at_camera: true,
                ..Default::default()
            },
            ..Default::default()
        }];
        let props = RigProportions::anime_hero();
        let pose = evaluate_control_rig_pose(&keys, 0.0, Vec3::ZERO, 0.0, props, 1.0);
        assert!((pose.root_pos.y - 0.45).abs() < 1e-4);
        assert!(!pose.foot_ik_l.unwrap().ground_locked);
        assert!(!pose.foot_ik_r.unwrap().ground_locked);
        assert!((pose.squash_stretch.y - 1.12).abs() < 1e-4);
        assert_ne!(pose.local_rot[BoneId::ClavicleL.idx()], Quat::IDENTITY);
        assert_ne!(pose.local_rot[BoneId::ClavicleR.idx()], Quat::IDENTITY);
        let (look_cam, hp, _, _) = sample_control_rig_meta(&keys, 0.0);
        assert!(look_cam);
        assert_eq!(hp.as_deref(), Some("peace"));
    }

    #[test]
    fn k1_registry_sanitized_matches_legacy_over_10000_seeded_inputs() {
        fn legacy_sanitized(p: ControlRigPose) -> ControlRigPose {
            let f = |v: f32, lo: f32, hi: f32| if v.is_finite() { v.clamp(lo, hi) } else { 0.0 };
            let yaw = if p.turn_yaw_deg.is_finite() {
                p.turn_yaw_deg.rem_euclid(360.0)
            } else {
                0.0
            };
            let ss = p.squash_stretch.map(|[sx, sy, sz]| {
                [
                    if sx.is_finite() {
                        sx.clamp(0.78, 1.28)
                    } else {
                        1.0
                    },
                    if sy.is_finite() {
                        sy.clamp(0.78, 1.28)
                    } else {
                        1.0
                    },
                    if sz.is_finite() {
                        sz.clamp(0.78, 1.28)
                    } else {
                        1.0
                    },
                ]
            });
            ControlRigPose {
                turn_yaw_deg: if yaw > 180.0 { yaw - 360.0 } else { yaw },
                crouch: f(p.crouch, 0.0, 1.0),
                lean_forward: f(p.lean_forward, -0.6, 1.0),
                lean_side: f(p.lean_side, -1.0, 1.0),
                chest_twist: f(p.chest_twist, -1.0, 1.0),
                hip_sway: f(p.hip_sway, -1.0, 1.0),
                head_yaw: f(p.head_yaw, -65.0, 65.0),
                head_pitch: f(p.head_pitch, -38.0, 38.0),
                head_roll: f(p.head_roll, -30.0, 30.0),
                arm_l: p.arm_l.sanitized(),
                arm_r: p.arm_r.sanitized(),
                leg_l: p.leg_l.sanitized(),
                leg_r: p.leg_r.sanitized(),
                jump_height: f(p.jump_height, 0.0, 2.0),
                shoulder_shrug_l: f(p.shoulder_shrug_l, -1.0, 1.0),
                shoulder_shrug_r: f(p.shoulder_shrug_r, -1.0, 1.0),
                squash_stretch: ss,
                look_at_camera: p.look_at_camera,
            }
        }

        let mut seed = 0x5EED_2201_u64;
        let mut next_val = || -> f32 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let bucket = (seed >> 60) as u8;
            match bucket {
                0 => f32::NAN,
                1 => f32::INFINITY,
                2 => f32::NEG_INFINITY,
                3 => 1e6,
                4 => -1e6,
                5 => 180.0,
                6 => -180.0,
                _ => (((seed >> 32) as i32) as f32 / (i32::MAX as f32)) * 220.0,
            }
        };

        for iter in 0..10_000usize {
            let mut raw = ControlRigPose::default();
            for slot in 0..30 {
                let _ = raw.set(slot, next_val());
            }
            if iter % 3 != 0 {
                raw.squash_stretch = Some([next_val(), next_val(), next_val()]);
            }
            raw.look_at_camera = iter % 2 == 0;

            let a = legacy_sanitized(raw);
            let b = raw.sanitized();
            assert_eq!(a.squash_stretch.is_some(), b.squash_stretch.is_some());
            assert_eq!(a.look_at_camera, b.look_at_camera);
            for slot in 0..33 {
                let va = a.get(slot).unwrap();
                let vb = b.get(slot).unwrap();
                assert!(
                    (va - vb).abs() <= 1e-6,
                    "K1 mismatch at iter={iter} slot={slot} ({}): legacy={va} vs reg={vb}",
                    CHANNEL_ACCESSOR_IDS[slot]
                );
            }
        }
    }
}
