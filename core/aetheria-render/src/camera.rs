//! Cinematic 3D camera supporting track, orbit, push/pull, crane, OTS, roll, and deterministic micro-shake.

use crate::motion_path::smoothstep01;
use crate::schema::CameraBeat;
use glam::{Mat4, Vec3};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy)]
pub struct Camera3D {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    pub fov_deg: f32,
    pub roll_deg: f32,
    pub near: f32,
    pub far: f32,
    /// When `Some(h)` (> 0.0), renders using orthographic projection with world vertical span `h` meters.
    pub ortho_height: Option<f32>,
}

impl Default for Camera3D {
    fn default() -> Self {
        Self {
            eye: Vec3::new(0.0, 1.05, 3.6),
            target: Vec3::new(0.0, 0.85, 0.0),
            up: Vec3::Y,
            fov_deg: 38.0,
            roll_deg: 0.0,
            near: 0.05,
            far: 120.0,
            ortho_height: None,
        }
    }
}

impl Camera3D {
    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        let safe_aspect = aspect.max(0.1);
        let proj = if let Some(oh) = self.ortho_height.filter(|v| v.is_finite() && *v > 0.0) {
            let half_h = oh.max(0.05) * 0.5;
            let half_w = half_h * safe_aspect;
            Mat4::orthographic_rh(-half_w, half_w, -half_h, half_h, self.near, self.far)
        } else {
            Mat4::perspective_rh(
                self.fov_deg.clamp(12.0, 110.0).to_radians(),
                safe_aspect,
                self.near,
                self.far,
            )
        };
        let fwd = (self.target - self.eye).normalize_or_zero();
        let up = if self.roll_deg.abs() > 1e-4 && fwd.length_squared() > 1e-6 {
            let rot = glam::Quat::from_axis_angle(fwd, self.roll_deg.to_radians());
            (rot * self.up).normalize()
        } else {
            self.up
        };
        let view = Mat4::look_at_rh(self.eye, self.target, up);
        proj * view
    }
}

fn eval_single_camera_beat(
    beat: &CameraBeat,
    actor_positions: &HashMap<String, Vec3>,
    prop_positions: Option<&HashMap<String, Vec3>>,
    default_target: Vec3,
    t: f32,
) -> Camera3D {
    let dur = (beat.t[1] - beat.t[0]).max(1e-4);
    let raw_u = ((t - beat.t[0]) / dur).clamp(0.0, 1.0);
    let p = beat
        .ease
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|ez| crate::fcurve::eval_fcurve_ease(Some(ez), None, raw_u))
        .unwrap_or_else(|| smoothstep01(raw_u));

    let mut target = if let Some(tp) = beat.target_pos {
        Vec3::from_array(tp)
    } else if let Some(ref tid) = beat.target {
        if let Some(apos) = actor_positions.get(tid) {
            *apos + Vec3::new(0.0, 0.82, 0.0)
        } else if let Some(ppos) = prop_positions.and_then(|m| m.get(tid)) {
            *ppos
        } else {
            Vec3::ZERO + Vec3::new(0.0, 0.82, 0.0)
        }
    } else {
        default_target
    };

    let dist0 = beat.dist.unwrap_or(3.6);
    let dist1 = beat.dist_to.unwrap_or(dist0);
    let dist = dist0 + (dist1 - dist0) * p;
    let height = beat.height.unwrap_or(0.28);
    let fov = beat.fov.unwrap_or(38.0);
    let roll = beat.roll_deg.unwrap_or(0.0);

    let mut eye = if let Some(ep) = beat.eye_pos {
        Vec3::from_array(ep)
    } else {
        match beat.mode.as_str() {
            "orbit" => {
                let a0 = beat.angle_deg.unwrap_or(0.0);
                let a1 = beat.angle_to_deg.unwrap_or(a0 + 20.0);
                let ang = (a0 + (a1 - a0) * p).to_radians();
                target + Vec3::new(ang.sin() * dist, height, ang.cos() * dist)
            }
            "push" => {
                let d = dist0 + ((dist0 * 0.72) - dist0) * p;
                let ang = beat.angle_deg.unwrap_or(0.0).to_radians();
                target + Vec3::new(ang.sin() * d, height, ang.cos() * d)
            }
            "pull" => {
                let d = dist0 + ((dist0 * 1.35) - dist0) * p;
                let ang = beat.angle_deg.unwrap_or(0.0).to_radians();
                target + Vec3::new(ang.sin() * d, height, ang.cos() * d)
            }
            "crane" => {
                let h = height + 0.75 * p;
                let ang = beat.angle_deg.unwrap_or(0.0).to_radians();
                target + Vec3::new(ang.sin() * dist, h, ang.cos() * dist)
            }
            "ots" => {
                let ang = beat.angle_deg.unwrap_or(28.0).to_radians();
                target + Vec3::new(ang.sin() * dist, height + 0.15, ang.cos() * dist)
            }
            _ => {
                let ang = beat.angle_deg.unwrap_or(0.0).to_radians();
                target + Vec3::new(ang.sin() * dist, height, ang.cos() * dist)
            }
        }
    };

    if let Some(sh) = beat.shake {
        if sh > 0.0 {
            let sx = (t * 17.3).sin() * sh * 0.03;
            let sy = (t * 23.7).cos() * sh * 0.025;
            eye += Vec3::new(sx, sy, 0.0);
            target += Vec3::new(sx * 0.5, sy * 0.5, 0.0);
        }
    }

    let ortho_height = match (beat.ortho.unwrap_or(false), beat.ortho_height) {
        (_, Some(oh)) if oh.is_finite() && oh > 0.0 => Some(oh),
        (true, _) => Some((dist * (fov.to_radians() * 0.5).tan() * 2.0).max(0.5)),
        _ => None,
    };

    Camera3D {
        eye,
        target,
        up: Vec3::Y,
        fov_deg: fov,
        roll_deg: roll,
        near: 0.05,
        far: 120.0,
        ortho_height,
    }
}

/// Evaluates the active `CameraBeat` at time `t` with smooth 0.55s C1 crossfades between adjacent beats
/// so camera angles never snap or teleport abruptly.
pub fn evaluate_camera(
    beats: &[CameraBeat],
    actor_positions: &HashMap<String, Vec3>,
    t: f32,
) -> Camera3D {
    evaluate_camera_with_targets(beats, actor_positions, None, t)
}

/// Evaluates the active `CameraBeat` supporting optional timed prop world positions and `CameraBeat.ease`.
pub fn evaluate_camera_with_targets(
    beats: &[CameraBeat],
    actor_positions: &HashMap<String, Vec3>,
    prop_positions: Option<&HashMap<String, Vec3>>,
    t: f32,
) -> Camera3D {
    evaluate_camera_with_overrides(beats, actor_positions, prop_positions, None, t)
}

/// Evaluates the active `CameraBeat` with optional precomputed fixed `Camera3D` overrides
/// (e.g., Global Union-AABB `union_fit` camera solved once over `[t_start, t_end]`).
pub fn evaluate_camera_with_overrides(
    beats: &[CameraBeat],
    actor_positions: &HashMap<String, Vec3>,
    prop_positions: Option<&HashMap<String, Vec3>>,
    beat_overrides: Option<&HashMap<usize, Camera3D>>,
    t: f32,
) -> Camera3D {
    let default_target = actor_positions
        .values()
        .next()
        .copied()
        .unwrap_or(Vec3::ZERO)
        + Vec3::new(0.0, 0.82, 0.0);

    let active_idx = beats
        .iter()
        .position(|b| t >= b.t[0] && t <= b.t[1])
        .or_else(|| beats.iter().rposition(|b| t >= b.t[0]))
        .or_else(|| if beats.is_empty() { None } else { Some(0) });

    let Some(idx) = active_idx else {
        return Camera3D {
            eye: default_target + Vec3::new(0.0, 0.25, 3.6),
            target: default_target,
            ..Default::default()
        };
    };

    let resolve_beat = |bi: usize, bt: f32| -> Camera3D {
        if let Some(fixed) = beat_overrides.and_then(|m| m.get(&bi)).copied() {
            let mut cam = fixed;
            if let Some(sh) = beats[bi].shake {
                if sh > 0.0 {
                    let sx = (bt * 17.3).sin() * sh * 0.03;
                    let sy = (bt * 23.7).cos() * sh * 0.025;
                    cam.eye += Vec3::new(sx, sy, 0.0);
                    cam.target += Vec3::new(sx * 0.5, sy * 0.5, 0.0);
                }
            }
            cam
        } else {
            eval_single_camera_beat(
                &beats[bi],
                actor_positions,
                prop_positions,
                default_target,
                bt,
            )
        }
    };

    let cur = resolve_beat(idx, t);
    let blend_dur = 0.55f32;
    let since_start = t - beats[idx].t[0];
    if idx > 0 && since_start >= 0.0 && since_start < blend_dur {
        let prev = resolve_beat(idx - 1, beats[idx - 1].t[1]);
        let w = smoothstep01(since_start / blend_dur);
        return Camera3D {
            eye: prev.eye.lerp(cur.eye, w),
            target: prev.target.lerp(cur.target, w),
            up: Vec3::Y,
            fov_deg: prev.fov_deg + (cur.fov_deg - prev.fov_deg) * w,
            roll_deg: prev.roll_deg + (cur.roll_deg - prev.roll_deg) * w,
            near: cur.near,
            far: cur.far,
            ortho_height: match (prev.ortho_height, cur.ortho_height) {
                (Some(a), Some(b)) => Some(a + (b - a) * w),
                _ => cur.ortho_height,
            },
        };
    }
    cur
}
