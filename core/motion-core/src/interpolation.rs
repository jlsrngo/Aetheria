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
    if keys
        .iter()
        .any(|k| !k.t.is_finite() || !k.value.is_finite())
    {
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
            u = if next > lo && next < hi {
                next
            } else {
                0.5 * (lo + hi)
            };
        } else {
            u = 0.5 * (lo + hi);
        }
    }
    let inv = 1.0 - u;
    3.0 * inv * inv * u * y1 + 3.0 * inv * u * u * y2 + u * u * u
}

pub fn is_supported_ease(name: &str) -> bool {
    let k = name.trim().to_ascii_lowercase();
    if matches!(
        k.as_str(),
        "" | "linear"
            | "ease_in"
            | "ease_out"
            | "step"
            | "constant"
            | "anime_snap"
            | "snap"
            | "anime_anticipation"
            | "anticipation"
            | "anime_overshoot"
            | "overshoot"
            | "anime_hold"
            | "hold"
            | "snappy_in_out"
    ) {
        return true;
    }
    const FAMS: [&str; 9] = [
        "quad", "cubic", "quart", "quint", "sine", "circ", "back", "bounce", "elastic",
    ];
    ["in_", "out_", "in_out_"]
        .iter()
        .any(|p| k.strip_prefix(p).is_some_and(|r| FAMS.contains(&r)))
}

fn bounce_out(t: f32) -> f32 {
    let n1 = 7.5625;
    let d1 = 2.75;
    if t < 1.0 / d1 {
        n1 * t * t
    } else if t < 2.0 / d1 {
        let u = t - 1.5 / d1;
        n1 * u * u + 0.75
    } else if t < 2.5 / d1 {
        let u = t - 2.25 / d1;
        n1 * u * u + 0.9375
    } else {
        let u = t - 2.625 / d1;
        n1 * u * u + 0.984375
    }
}

fn ease_in_family(fam: &str, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let pi = std::f32::consts::PI;
    match fam {
        "quad" => t * t,
        "cubic" => t * t * t,
        "quart" => t * t * t * t,
        "quint" => t * t * t * t * t,
        "sine" => 1.0 - (t * pi * 0.5).cos(),
        "circ" => 1.0 - (1.0 - t * t).max(0.0).sqrt(),
        "back" => {
            let c1 = 1.70158;
            (c1 + 1.0) * t * t * t - c1 * t * t
        }
        "bounce" => 1.0 - bounce_out(1.0 - t),
        "elastic" => {
            if t <= 0.0 {
                0.0
            } else if t >= 1.0 {
                1.0
            } else {
                let c4 = (2.0 * pi) / 3.0;
                -(2.0f32.powf(10.0 * t - 10.0)) * ((t * 10.0 - 10.75) * c4).sin()
            }
        }
        _ => t,
    }
}

fn ease_in_out_family(fam: &str, t: f32) -> f32 {
    if t < 0.5 {
        0.5 * ease_in_family(fam, t * 2.0)
    } else {
        1.0 - 0.5 * ease_in_family(fam, (1.0 - t) * 2.0)
    }
}

pub fn eval_penner_ease(name: Option<&str>, t: f32) -> f32 {
    let u = t.clamp(0.0, 1.0);
    let key = name.unwrap_or("linear").trim().to_ascii_lowercase();
    match key.as_str() {
        "linear" | "" => u,
        "ease_in" => ease_in_family("quad", u),
        "ease_out" => 1.0 - ease_in_family("quad", 1.0 - u),
        "step" | "constant" => {
            if u >= 0.999 {
                1.0
            } else {
                0.0
            }
        }
        other => {
            if let Some(fam) = other.strip_prefix("in_out_") {
                ease_in_out_family(fam, u)
            } else if let Some(fam) = other.strip_prefix("in_") {
                ease_in_family(fam, u)
            } else if let Some(fam) = other.strip_prefix("out_") {
                1.0 - ease_in_family(fam, 1.0 - u)
            } else {
                u
            }
        }
    }
}

pub fn eval_ease(ease_name: Option<&str>, bezier: Option<[f32; 4]>, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if let Some([x1, y1, x2, y2]) = bezier {
        return eval_cubic_bezier(x1, y1, x2, y2, t);
    }
    match ease_name
        .unwrap_or("linear")
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "anime_snap" | "snap" => eval_cubic_bezier(0.14, 0.96, 0.22, 1.0, t),
        "anime_anticipation" | "anticipation" => eval_cubic_bezier(0.45, -0.32, 0.22, 1.0, t),
        "anime_overshoot" | "overshoot" => eval_cubic_bezier(0.20, 0.92, 0.34, 1.24, t),
        "anime_hold" | "hold" => {
            if t < 0.72 {
                0.0
            } else {
                eval_cubic_bezier(0.18, 0.95, 0.25, 1.0, (t - 0.72) / 0.28)
            }
        }
        "snappy_in_out" => eval_cubic_bezier(0.76, 0.0, 0.24, 1.0, t),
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
    let w = eval_ease(
        k1.ease.as_deref().or(k0.ease.as_deref()),
        k1.bezier.or(k0.bezier),
        u,
    );
    k0.value + (k1.value - k0.value) * w
}

/// Shortest-arc scalar interpolation over a cyclic `[min, max]` interval (e.g. `-180..=180` deg).
pub fn interpolate_keyframes_wrapped_scalar(
    keys: &[ScalarKeyframe],
    t: f32,
    default_val: f32,
    min: f32,
    max: f32,
) -> f32 {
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
    let span_val = (max - min).max(1e-5);
    let idx = keys.partition_point(|k| k.t <= t).saturating_sub(1);
    let k0 = &keys[idx];
    let k1 = &keys[(idx + 1).min(keys.len() - 1)];
    let dt = k1.t - k0.t;
    if dt <= 1e-6 {
        return k1.value;
    }
    let u = ((t - k0.t) / dt).clamp(0.0, 1.0);
    let w = eval_ease(
        k1.ease.as_deref().or(k0.ease.as_deref()),
        k1.bezier.or(k0.bezier),
        u,
    );
    let mut delta = (k1.value - k0.value).rem_euclid(span_val);
    if delta > span_val * 0.5 {
        delta -= span_val;
    }
    let raw = k0.value + delta * w;
    min + (raw - min).rem_euclid(span_val)
}

fn safe_normalize_quat(q: Quat) -> Quat {
    if !q.is_finite() || q.length_squared() < 1e-8 {
        Quat::IDENTITY
    } else {
        q.normalize()
    }
}

/// Shortest-path quaternion SLERP guaranteeing hemisphere continuity (`dot >= 0`) and zero-quat safety.
pub fn slerp_shortest_path(q0: Quat, q1: Quat, t: f32) -> Quat {
    let a = safe_normalize_quat(q0);
    let mut b = safe_normalize_quat(q1);
    if a.dot(b) < 0.0 {
        b = -b;
    }
    safe_normalize_quat(a.slerp(b, t.clamp(0.0, 1.0)))
}

pub fn interpolate_transform3d(
    a: &Transform3D,
    b: &Transform3D,
    t: f32,
    ease: Option<&str>,
) -> Transform3D {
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

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathSample {
    pub pos: Vec3,
    pub tangent: Vec3,
    pub total_length: f32,
}

fn lookup_path_pos(samples: &[Vec3], cum_len: &[f32], dist: f32) -> Vec3 {
    let idx = cum_len.partition_point(|&d| d < dist);
    if idx == 0 {
        return samples[0];
    }
    if idx >= samples.len() {
        return *samples.last().unwrap_or(&Vec3::ZERO);
    }
    let d0 = cum_len[idx - 1];
    let d1 = cum_len[idx];
    let f = if (d1 - d0).abs() > 1e-6 {
        ((dist - d0) / (d1 - d0)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    samples[idx - 1].lerp(samples[idx], f)
}

/// Evaluates an arc-length parameterized C1 Catmull-Rom 3D path from `start` through `waypoints` to `end`.
pub fn sample_arc_length_path(
    start: Vec3,
    waypoints: &[[f32; 3]],
    end: Vec3,
    u: f32,
) -> PathSample {
    let mut pts = Vec::with_capacity(waypoints.len() + 2);
    pts.push(start);
    for wp in waypoints {
        let v = Vec3::from_array(*wp);
        if v.is_finite() && v.distance_squared(*pts.last().unwrap_or(&start)) > 1e-6 {
            pts.push(v);
        }
    }
    if end.is_finite() && end.distance_squared(*pts.last().unwrap_or(&start)) > 1e-6 {
        pts.push(end);
    }
    if pts.len() < 2 {
        return PathSample {
            pos: start,
            tangent: Vec3::Z,
            total_length: 0.0,
        };
    }

    let spans = pts.len() - 1;
    let subs_per_span = 24usize;
    let total_samples = spans * subs_per_span;
    let mut samples = Vec::with_capacity(total_samples + 1);
    let mut cum_len = Vec::with_capacity(total_samples + 1);
    let mut acc = 0.0f32;

    for s in 0..spans {
        let p0 = if s == 0 { pts[0] } else { pts[s - 1] };
        let p1 = pts[s];
        let p2 = pts[s + 1];
        let p3 = if s + 2 < pts.len() {
            pts[s + 2]
        } else {
            pts[s + 1]
        };
        let start_k = if s == 0 { 0 } else { 1 };
        for k in start_k..=subs_per_span {
            let f = k as f32 / subs_per_span as f32;
            let p = interpolate_catmull_rom_vec3(p0, p1, p2, p3, f);
            if let Some(&prev) = samples.last() {
                acc += p.distance(prev);
            }
            samples.push(p);
            cum_len.push(acc);
        }
    }

    let total_len = *cum_len.last().unwrap_or(&0.0);
    if total_len < 1e-5 {
        return PathSample {
            pos: start,
            tangent: Vec3::Z,
            total_length: 0.0,
        };
    }

    let target_dist = u.clamp(0.0, 1.0) * total_len;
    let pos = lookup_path_pos(&samples, &cum_len, target_dist);
    let eps = (total_len * 0.025).clamp(0.01, 0.12);
    let p_back = lookup_path_pos(&samples, &cum_len, (target_dist - eps).max(0.0));
    let p_fwd = lookup_path_pos(&samples, &cum_len, (target_dist + eps).min(total_len));
    let tangent = (p_fwd - p_back).normalize_or_zero();

    PathSample {
        pos,
        tangent: if tangent.length_squared() > 1e-6 {
            tangent
        } else {
            (end - start).normalize_or_zero()
        },
        total_length: total_len,
    }
}

/// Converts a horizontal 3D travel tangent into yaw in degrees (`+Z` = 0 deg, `+X` = 90 deg).
pub fn tangent_to_yaw_deg(tangent: Vec3, fallback_yaw_deg: f32) -> f32 {
    if tangent.x * tangent.x + tangent.z * tangent.z < 1e-6 {
        fallback_yaw_deg
    } else {
        tangent.x.atan2(tangent.z).to_degrees()
    }
}

/// Monotonic piecewise-linear clip retiming map `source_time = f(output_time)` (`gerak/FASE-1`).
///
/// Each knot is `(output_t, source_t)`. Rejects non-finite, negative, duplicate-or-reversing knots
/// with `[PERIKSA]` so planted foot contacts and temporal landmarks are never silently reversed.
pub fn retime_monotonic_time(
    output_t: f32,
    knots: &[(f32, f32)],
    duration_out: f32,
) -> Result<f32, String> {
    if !output_t.is_finite() || !duration_out.is_finite() || duration_out <= 0.0 {
        return Err(
            "[PERIKSA] retime_monotonic_time memerlukan output_t & duration_out finite > 0".into(),
        );
    }
    if knots.len() < 2 {
        return Err(
            "[PERIKSA] retime_monotonic_time memerlukan minimal 2 knot (output_t, source_t)".into(),
        );
    }
    for (i, &(ot, st)) in knots.iter().enumerate() {
        if !ot.is_finite() || !st.is_finite() || ot < 0.0 || st < 0.0 {
            return Err(format!(
                "[PERIKSA] knot[{i}] mengandung waktu negatif atau non-finite"
            ));
        }
        if i > 0 {
            let (prev_o, prev_s) = knots[i - 1];
            if ot <= prev_o {
                return Err(format!(
                    "[PERIKSA] retime output_t harus menaik ketat pada knot[{i}] ({ot} <= {prev_o})"
                ));
            }
            if st < prev_s {
                return Err(format!(
                    "[PERIKSA] retime source_t tidak boleh mundur/reverse pada knot[{i}] ({st} < {prev_s})"
                ));
            }
        }
    }
    let t = output_t.clamp(0.0, duration_out);
    if t <= knots[0].0 {
        return Ok(knots[0].1);
    }
    let last = knots[knots.len() - 1];
    if t >= last.0 {
        return Ok(last.1);
    }
    let idx = knots.partition_point(|&(ot, _)| ot <= t).saturating_sub(1);
    let (o0, s0) = knots[idx];
    let (o1, s1) = knots[(idx + 1).min(knots.len() - 1)];
    let u = ((t - o0) / (o1 - o0).max(1e-6)).clamp(0.0, 1.0);
    Ok(s0 + (s1 - s0) * u)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortest_path_slerp_duplicate_keys_and_cross_fps_determinism() {
        let q0 = Quat::from_rotation_y(0.1);
        let q1 = -Quat::from_rotation_y(0.3);
        let mid = slerp_shortest_path(q0, q1, 0.5);
        assert!(mid.angle_between(Quat::from_rotation_y(0.2)) < 1e-4);
        assert_eq!(
            slerp_shortest_path(Quat::from_array([0.0; 4]), Quat::IDENTITY, 0.5),
            Quat::IDENTITY
        );

        let keys = normalize_keyframes(vec![
            ScalarKeyframe {
                t: 0.0,
                value: 0.0,
                ease: None,
                bezier: None,
            },
            ScalarKeyframe {
                t: 1.0,
                value: 5.0,
                ease: None,
                bezier: None,
            },
            ScalarKeyframe {
                t: 1.0,
                value: 10.0,
                ease: Some("in_out_cubic".into()),
                bezier: None,
            },
        ])
        .unwrap();
        assert_eq!(keys.len(), 2);
        assert_eq!(interpolate_keyframes_scalar(&keys, 1.0, 0.0), 10.0);
        assert_eq!(sample_time_clamped(5.0, 0.0), 0.0);

        let v_a = interpolate_keyframes_scalar(&keys, 0.5, 0.0);
        let v_b = interpolate_keyframes_scalar(&keys, 12.0 / 24.0, 0.0);
        let v_c = interpolate_keyframes_scalar(&keys, 30.0 / 60.0, 0.0);
        assert_eq!(v_a, v_b);
        assert_eq!(v_b, v_c);
    }

    #[test]
    fn all_penner_anime_curves_wrapped_angles_and_arc_spline_work() {
        for fam in [
            "quad", "cubic", "quart", "quint", "sine", "back", "circ", "bounce", "elastic",
        ] {
            for mode in ["in", "out", "in_out"] {
                let name = format!("{}_{}", mode, fam);
                assert!(is_supported_ease(&name));
                assert!(eval_ease(Some(&name), None, 0.0).abs() < 1e-3);
                assert!((eval_ease(Some(&name), None, 1.0) - 1.0).abs() < 1e-3);
            }
        }
        for preset in [
            "anime_snap",
            "anime_anticipation",
            "anime_overshoot",
            "anime_hold",
            "snappy_in_out",
            "step",
        ] {
            assert!(is_supported_ease(preset));
        }
        assert!(!is_supported_ease("unknown_curve_xyz"));
        assert_eq!(eval_ease(Some("anime_hold"), None, 0.5), 0.0);
        assert!(eval_ease(Some("anime_overshoot"), None, 0.65) > 1.02);

        // Wrapped angle shortest arc: +170 deg -> -170 deg goes across +-180 (mid = 180 or -180, not 0)
        let wrap_keys = vec![
            ScalarKeyframe {
                t: 0.0,
                value: 170.0,
                ease: Some("linear".into()),
                bezier: None,
            },
            ScalarKeyframe {
                t: 1.0,
                value: -170.0,
                ease: Some("linear".into()),
                bezier: None,
            },
        ];
        let mid_ang = interpolate_keyframes_wrapped_scalar(&wrap_keys, 0.5, 0.0, -180.0, 180.0);
        assert!(
            mid_ang.abs() > 179.0,
            "expected shortest wrap across +-180, got {mid_ang}"
        );

        // Reject NaN/Inf keyframes
        assert!(normalize_keyframes(vec![ScalarKeyframe {
            t: f32::NAN,
            value: 1.0,
            ease: None,
            bezier: None,
        }])
        .is_err());

        // Arc-length spline maintains endpoints & uniform spacing
        let s0 = Vec3::ZERO;
        let e0 = Vec3::new(2.0, 0.0, 0.0);
        let path_mid = sample_arc_length_path(s0, &[[1.0, 0.0, 1.0]], e0, 0.5);
        assert!(path_mid.total_length > 2.2);
        assert!(path_mid.pos.z > 0.5);

        // Monotonic retiming preserves contact landmark and rejects reverse time
        let retime_knots = [(0.0, 0.0), (1.0, 0.5), (2.0, 2.0)];
        assert!((retime_monotonic_time(1.0, &retime_knots, 2.0).unwrap() - 0.5).abs() < 1e-5);
        assert!((retime_monotonic_time(1.5, &retime_knots, 2.0).unwrap() - 1.25).abs() < 1e-5);
        let reverse_err = retime_monotonic_time(0.5, &[(0.0, 1.0), (1.0, 0.5)], 1.0).unwrap_err();
        assert!(reverse_err.contains("[PERIKSA]"));
    }
}
