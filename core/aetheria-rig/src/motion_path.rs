//! Arc-length parameterized 3D motion paths (Catmull-Rom spline + orient-to-path),
//! complete 9-family Robert Penner easing suite (adapted from AniCraft ADR 0016 & ADR 0030),
//! and entry-frame pose phase matching (adapted from Agent Sprite Forge).

use glam::Vec3;
use std::f32::consts::PI;

/// Evaluates all 9 Robert Penner easing families (`quad`, `cubic`, `quart`, `quint`, `sine`,
/// `back`, `circ`, `bounce`, `elastic`) in `in_`, `out_`, and `in_out_` variants, plus `linear`.
pub fn eval_penner_ease(name: Option<&str>, x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    let key = name.unwrap_or("in_out_cubic").trim().to_ascii_lowercase();
    match key.as_str() {
        "linear" => t,
        "ease_in" | "in_quad" => ease_in_family("quad", t),
        "ease_out" | "out_quad" => 1.0 - ease_in_family("quad", 1.0 - t),
        "in_out_quad" => ease_in_out_family("quad", t),
        "in_cubic" => ease_in_family("cubic", t),
        "out_cubic" => 1.0 - ease_in_family("cubic", 1.0 - t),
        "in_out_cubic" => ease_in_out_family("cubic", t),
        "in_quart" => ease_in_family("quart", t),
        "out_quart" => 1.0 - ease_in_family("quart", 1.0 - t),
        "in_out_quart" => ease_in_out_family("quart", t),
        "in_quint" => ease_in_family("quint", t),
        "out_quint" => 1.0 - ease_in_family("quint", 1.0 - t),
        "in_out_quint" => ease_in_out_family("quint", t),
        "in_sine" => ease_in_family("sine", t),
        "out_sine" => 1.0 - ease_in_family("sine", 1.0 - t),
        "in_out_sine" => ease_in_out_family("sine", t),
        "in_circ" => ease_in_family("circ", t),
        "out_circ" => 1.0 - ease_in_family("circ", 1.0 - t),
        "in_out_circ" => ease_in_out_family("circ", t),
        "in_back" => ease_in_family("back", t),
        "out_back" => 1.0 - ease_in_family("back", 1.0 - t),
        "in_out_back" => ease_in_out_family("back", t),
        "in_bounce" => ease_in_family("bounce", t),
        "out_bounce" => 1.0 - ease_in_family("bounce", 1.0 - t),
        "in_out_bounce" => ease_in_out_family("bounce", t),
        "in_elastic" => ease_in_family("elastic", t),
        "out_elastic" => 1.0 - ease_in_family("elastic", 1.0 - t),
        "in_out_elastic" => ease_in_out_family("elastic", t),
        _ => ease_in_out_family("cubic", t),
    }
}

fn ease_in_out_family(fam: &str, t: f32) -> f32 {
    if t < 0.5 {
        0.5 * ease_in_family(fam, t * 2.0)
    } else {
        1.0 - 0.5 * ease_in_family(fam, (1.0 - t) * 2.0)
    }
}

fn ease_in_family(fam: &str, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    match fam {
        "quad" => t * t,
        "cubic" => t * t * t,
        "quart" => t * t * t * t,
        "quint" => t * t * t * t * t,
        "sine" => 1.0 - (t * PI * 0.5).cos(),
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
                let c4 = (2.0 * PI) / 3.0;
                -(2.0f32.powf(10.0 * t - 10.0)) * ((t * 10.0 - 10.75) * c4).sin()
            }
        }
        _ => t * t * t,
    }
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

#[derive(Debug, Clone, Copy)]
pub struct PathSample {
    pub pos: Vec3,
    pub tangent: Vec3,
    pub total_length: f32,
}

/// Evaluates a smooth C1 Catmull-Rom 3D motion path passing through `start -> waypoints... -> end`,
/// re-parameterized by exact arc length so linear `u in [0, 1]` yields constant ground speed
/// (essential for zero-slip walking along curved paths!).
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
        if v.distance_squared(*pts.last().unwrap_or(&start)) > 1e-6 {
            pts.push(v);
        }
    }
    if end.distance_squared(*pts.last().unwrap_or(&start)) > 1e-6 {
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
        let p3 = if s + 2 < pts.len() { pts[s + 2] } else { pts[s + 1] };

        let start_k = if s == 0 { 0 } else { 1 };
        for k in start_k..=subs_per_span {
            let f = k as f32 / subs_per_span as f32;
            let p = catmull_rom(p0, p1, p2, p3, f);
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
    let pos = lookup_pos(&samples, &cum_len, target_dist);
    // Look slightly ahead & behind along arc length for smooth, jitter-free tangent direction
    let eps = (total_len * 0.025).clamp(0.01, 0.12);
    let p_back = lookup_pos(&samples, &cum_len, (target_dist - eps).max(0.0));
    let p_fwd = lookup_pos(&samples, &cum_len, (target_dist + eps).min(total_len));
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

pub(crate) fn smoothstep01(x: f32) -> f32 {
    let c = x.clamp(0.0, 1.0);
    c * c * (3.0 - 2.0 * c)
}

pub(crate) fn smoothstep_range(edge0: f32, edge1: f32, x: f32) -> f32 {
    smoothstep01((x - edge0) / (edge1 - edge0).max(1e-5))
}

pub(crate) fn catmull_rom(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, t: f32) -> Vec3 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * p1)
        + (-p0 + p2) * t
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
}

fn lookup_pos(samples: &[Vec3], cum_len: &[f32], dist: f32) -> Vec3 {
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

/// Converts a horizontal 3D travel tangent into character yaw in degrees (`+Z` = 0°, `+X` = 90°).
pub fn tangent_to_yaw_deg(tangent: Vec3, fallback_yaw_deg: f32) -> f32 {
    if tangent.x * tangent.x + tangent.z * tangent.z < 1e-6 {
        fallback_yaw_deg
    } else {
        tangent.x.atan2(tangent.z).to_degrees()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curved_path_maintains_constant_arc_length_speed_and_smooth_yaw() {
        let start = Vec3::new(0.0, 0.0, 0.0);
        let wps = [[0.8, 0.0, 0.6], [1.6, 0.0, 0.2]];
        let end = Vec3::new(2.2, 0.0, -0.4);

        let s0 = sample_arc_length_path(start, &wps, end, 0.0);
        let s1 = sample_arc_length_path(start, &wps, end, 1.0);
        assert!(s0.pos.distance(start) < 1e-4);
        assert!(s1.pos.distance(end) < 1e-4);
        assert!(s0.total_length > start.distance(end), "curved path must exceed straight chord");

        // Constant arc-length speed check across 10 equal intervals
        let mut step_lens = Vec::new();
        for i in 0..10 {
            let a = sample_arc_length_path(start, &wps, end, i as f32 / 10.0);
            let b = sample_arc_length_path(start, &wps, end, (i + 1) as f32 / 10.0);
            step_lens.push(a.pos.distance(b.pos));
        }
        let avg: f32 = step_lens.iter().sum::<f32>() / step_lens.len() as f32;
        for d in step_lens {
            assert!((d - avg).abs() / avg < 0.05, "expected uniform arc-length speed, step={:.4} avg={:.4}", d, avg);
        }
    }

    #[test]
    fn all_nine_penner_families_hit_exact_endpoints() {
        for fam in ["quad", "cubic", "quart", "quint", "sine", "back", "circ", "bounce", "elastic"] {
            for mode in ["in", "out", "in_out"] {
                let name = format!("{}_{}", mode, fam);
                let v0 = eval_penner_ease(Some(&name), 0.0);
                let v1 = eval_penner_ease(Some(&name), 1.0);
                let vm = eval_penner_ease(Some(&name), 0.5);
                assert!(v0.abs() < 1e-3, "{} at 0 -> {}", name, v0);
                assert!((v1 - 1.0).abs() < 1e-3, "{} at 1 -> {}", name, v1);
                assert!(vm.is_finite(), "{} at 0.5 not finite", name);
            }
        }
    }
}
