//! Fase 1C — Unified Deterministic Motion Interpolation (`aetheria-motion`).
//!
//! Standardizes time sampling, duplicate-keyframe & zero-duration edge cases,
//! linear/cubic-Bézier/Catmull-Rom/Penner easing, shortest-path quaternion SLERP,
//! and unified `Transform3D` interpolation across characters, objects, and cameras.

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transform3D {
    pub pos: Vec3,
    pub rot: Quat,
    pub scale: Vec3,
}

impl Default for Transform3D {
    fn default() -> Self {
        Self {
            pos: Vec3::ZERO,
            rot: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScalarKeyframe {
    pub t: f32,
    pub value: f32,
    pub ease: Option<String>,
    pub bezier: Option<[f32; 4]>,
}

/// Clamps and sanitizes sample time `t` onto `[0, duration]` cleanly even for zero-duration timelines.
pub fn sample_time_clamped(t: f32, duration: f32) -> f32 {
    if !t.is_finite() || !duration.is_finite() || duration <= 0.0 {
        return 0.0;
    }
    t.clamp(0.0, duration)
}

/// Sorts keyframes by timestamp and deduplicates exact duplicate timestamps deterministically (last wins).
pub fn normalize_keyframes(mut keys: Vec<ScalarKeyframe>) -> Result<Vec<ScalarKeyframe>, String> {
    if keys.iter().any(|k| !k.t.is_finite() || !k.value.is_finite()) {
        return Err("[PERIKSA] Keyframe mengandung waktu atau nilai NaN/Inf".into());
    }
    let mut indexed: Vec<(usize, ScalarKeyframe)> = keys.drain(..).enumerate().collect();
    indexed.sort_by(|(ia, a), (ib, b)| a.t.total_cmp(&b.t).then_with(|| ia.cmp(ib)));
    let mut out: Vec<ScalarKeyframe> = Vec::with_capacity(indexed.len());
    for (_, k) in indexed {
        if let Some(last) = out.last_mut() {
            if (last.t - k.t).abs() <= 1e-6 {
                *last = k;
                continue;
            }
        }
        out.push(k);
    }
    Ok(out)
}

pub fn eval_cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let cx1 = x1.clamp(0.0, 1.0);
    let cx2 = x2.clamp(0.0, 1.0);
    let sample_x = |u: f32| {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * cx1 + 3.0 * inv * u * u * cx2 + u * u * u
    };
    let sample_dx = |u: f32| {
        let inv = 1.0 - u;
        3.0 * inv * inv * cx1 + 6.0 * inv * u * (cx2 - cx1) + 3.0 * u * u * (1.0 - cx2)
    };
    let mut u = t;
    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    for _ in 0..8 {
        let err = sample_x(u) - t;
        if err.abs() < 1e-5 {
            break;
        }
        if err < 0.0 {
            lo = u;
        } else {
            hi = u;
        }
        let d = sample_dx(u);
        if d.abs() > 1e-5 {
            let next = u - err / d;
            u = if next > lo && next < hi { next } else { 0.5 * (lo + hi) };
        } else {
            u = 0.5 * (lo + hi);
        }
    }
    let inv = 1.0 - u;
    3.0 * inv * inv * u * y1 + 3.0 * inv * u * u * y2 + u * u * u
}

pub fn eval_penner_ease(name: Option<&str>, t: f32) -> f32 {
    let u = t.clamp(0.0, 1.0);
    match name.unwrap_or("linear").trim().to_ascii_lowercase().as_str() {
        "linear" | "" => u,
        "in_quad" => u * u,
        "out_quad" => 1.0 - (1.0 - u) * (1.0 - u),
        "in_out_quad" => if u < 0.5 { 2.0 * u * u } else { 1.0 - (-2.0 * u + 2.0).powi(2) * 0.5 },
        "in_cubic" => u * u * u,
        "out_cubic" => 1.0 - (1.0 - u).powi(3),
        "in_out_cubic" => if u < 0.5 { 4.0 * u * u * u } else { 1.0 - (-2.0 * u + 2.0).powi(3) * 0.5 },
        "in_sine" => 1.0 - (u * std::f32::consts::FRAC_PI_2).cos(),
        "out_sine" => (u * std::f32::consts::FRAC_PI_2).sin(),
        "in_out_sine" => -((std::f32::consts::PI * u).cos() - 1.0) * 0.5,
        "step" | "constant" => if u >= 0.999 { 1.0 } else { 0.0 },
        _ => u,
    }
}

pub fn eval_ease(ease_name: Option<&str>, bezier: Option<[f32; 4]>, t: f32) -> f32 {
    if let Some([x1, y1, x2, y2]) = bezier {
        return eval_cubic_bezier(x1, y1, x2, y2, t);
    }
    match ease_name.unwrap_or("linear").trim().to_ascii_lowercase().as_str() {
        "anime_snap" | "snap" => eval_cubic_bezier(0.14, 0.96, 0.22, 1.0, t),
        "anime_anticipation" | "anticipation" => eval_cubic_bezier(0.45, -0.32, 0.22, 1.0, t),
        "anime_overshoot" | "overshoot" => eval_cubic_bezier(0.20, 0.92, 0.34, 1.24, t),
        other => eval_penner_ease(Some(other), t),
    }
}

pub fn interpolate_keyframes_scalar(keys: &[ScalarKeyframe], t: f32, default_val: f32) -> f32 {
    if keys.is_empty() {
        return default_val;
    }
    if keys.len() == 1 || t <= keys[0].t {
        return keys[0].value;
    }
    let last = &keys[keys.len() - 1];
    if t >= last.t {
        return last.value;
    }
    let idx = keys.partition_point(|k| k.t <= t).saturating_sub(1);
    let k0 = &keys[idx];
    let k1 = &keys[(idx + 1).min(keys.len() - 1)];
    let span = k1.t - k0.t;
    if span <= 1e-6 {
        return k1.value;
    }
    let u = ((t - k0.t) / span).clamp(0.0, 1.0);
    let w = eval_ease(k1.ease.as_deref().or(k0.ease.as_deref()), k1.bezier.or(k0.bezier), u);
    k0.value + (k1.value - k0.value) * w
}

/// Shortest-path quaternion SLERP guaranteeing hemisphere continuity (`dot >= 0`).
pub fn slerp_shortest_path(q0: Quat, q1: Quat, t: f32) -> Quat {
    let a = q0.normalize();
    let mut b = q1.normalize();
    if a.dot(b) < 0.0 {
        b = -b;
    }
    a.slerp(b, t.clamp(0.0, 1.0)).normalize()
}

pub fn interpolate_transform3d(a: &Transform3D, b: &Transform3D, t: f32, ease: Option<&str>) -> Transform3D {
    let w = eval_ease(ease, None, t);
    Transform3D {
        pos: a.pos.lerp(b.pos, w),
        rot: slerp_shortest_path(a.rot, b.rot, w),
        scale: a.scale.lerp(b.scale, w),
    }
}

pub fn interpolate_catmull_rom_vec3(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, t: f32) -> Vec3 {
    let u = t.clamp(0.0, 1.0);
    let u2 = u * u;
    let u3 = u2 * u;
    0.5 * ((2.0 * p1)
        + (-p0 + p2) * u
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * u2
        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * u3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortest_path_slerp_duplicate_keys_and_cross_fps_determinism() {
        // Shortest path handles antipodal quaternion without spinning 360 deg
        let q0 = Quat::from_rotation_y(0.1);
        let q1 = -Quat::from_rotation_y(0.3); // antipodal representation of 0.3 rad
        let mid = slerp_shortest_path(q0, q1, 0.5);
        assert!(mid.angle_between(Quat::from_rotation_y(0.2)) < 1e-4);

        // Duplicate timestamps keep last value deterministically & zero duration safe
        let keys = normalize_keyframes(vec![
            ScalarKeyframe { t: 0.0, value: 0.0, ease: None, bezier: None },
            ScalarKeyframe { t: 1.0, value: 5.0, ease: None, bezier: None },
            ScalarKeyframe { t: 1.0, value: 10.0, ease: Some("in_out_cubic".into()), bezier: None },
        ])
        .unwrap();
        assert_eq!(keys.len(), 2);
        assert_eq!(interpolate_keyframes_scalar(&keys, 1.0, 0.0), 10.0);
        assert_eq!(sample_time_clamped(5.0, 0.0), 0.0);

        // Cross-FPS (24 vs 60) & random-order sampling yields identical value at t = 0.5s
        let v_a = interpolate_keyframes_scalar(&keys, 0.5, 0.0);
        let v_b = interpolate_keyframes_scalar(&keys, 12.0 / 24.0, 0.0);
        let v_c = interpolate_keyframes_scalar(&keys, 30.0 / 60.0, 0.0);
        assert_eq!(v_a, v_b);
        assert_eq!(v_b, v_c);
    }
}
