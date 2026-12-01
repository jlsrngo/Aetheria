//! Blender-style Pose-to-Pose Cubic Bézier F-Curve solver for snappy anime timing
//! (`anime_snap`, `anime_anticipation`, `anime_overshoot`, `anime_hold`, or explicit `[x1, y1, x2, y2]`).

pub const FCURVE_EASE_HINTS: &[&str] = &[
    "linear",
    "in_out_cubic",
    "in_cubic",
    "out_cubic",
    "in_out_sine",
    "in_sine",
    "out_sine",
    "in_out_quad",
    "out_back",
    "in_out_elastic",
    "out_bounce",
    "anime_snap",
    "anime_anticipation",
    "anime_overshoot",
    "anime_hold",
    "snappy_in_out",
    "step",
];

/// Validates any anime preset or Penner easing name supported by `eval_fcurve_ease`.
pub fn is_valid_fcurve_ease_name(raw: &str) -> bool {
    let k = raw.trim().to_ascii_lowercase();
    if matches!(
        k.as_str(),
        "linear"
            | "ease_in"
            | "ease_out"
            | "anime_snap"
            | "snap"
            | "anime_anticipation"
            | "anticipation"
            | "anime_overshoot"
            | "overshoot"
            | "anime_hold"
            | "hold"
            | "step"
            | "constant"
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

/// Solves a 1D normalized cubic Bézier easing curve `B(0)=(0,0), B(1)=(x1,y1), B(2)=(x2,y2), B(3)=(1,1)`
/// for time `t in [0, 1]` using Newton-Raphson with guaranteed monotonic bisection fallback.
/// Allows overshoot (`y > 1.0`) and anticipation (`y < 0.0`) just like Blender's Graph Editor.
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

    let sample_x = |u: f32| -> f32 {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * cx1 + 3.0 * inv * u * u * cx2 + u * u * u
    };
    let sample_dx = |u: f32| -> f32 {
        let inv = 1.0 - u;
        3.0 * inv * inv * cx1 + 6.0 * inv * u * (cx2 - cx1) + 3.0 * u * u * (1.0 - cx2)
    };
    let sample_y = |u: f32| -> f32 {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * y1 + 3.0 * inv * u * u * y2 + u * u * u
    };

    // Fast Newton-Raphson search
    let mut u = t;
    for _ in 0..6 {
        let err = sample_x(u) - t;
        if err.abs() < 1e-5 {
            return sample_y(u);
        }
        let dx = sample_dx(u);
        if dx.abs() < 1e-6 {
            break;
        }
        u = (u - err / dx).clamp(0.0, 1.0);
    }

    // Guaranteed convergence bisection fallback for steep anime snap handles
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    u = t;
    for _ in 0..14 {
        let x = sample_x(u);
        if (x - t).abs() < 1e-5 {
            break;
        }
        if x < t {
            lo = u;
        } else {
            hi = u;
        }
        u = 0.5 * (lo + hi);
    }
    sample_y(u)
}

/// Evaluates either explicit cubic Bézier handles `[x1, y1, x2, y2]` or a named anime/Blender F-Curve preset.
pub fn eval_fcurve_ease(ease_name: Option<&str>, bezier: Option<[f32; 4]>, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if let Some([x1, y1, x2, y2]) = bezier {
        return eval_cubic_bezier(x1, y1, x2, y2, t);
    }
    match ease_name.unwrap_or("in_out_cubic").trim().to_ascii_lowercase().as_str() {
        // Snappy Japanese anime keyframe: fast launch out of hold, crisp cushioned landing
        "anime_snap" | "snap" => eval_cubic_bezier(0.14, 0.96, 0.22, 1.0, t),
        // Classic anticipation dip (<0) before explosive acceleration into target pose
        "anime_anticipation" | "anticipation" => eval_cubic_bezier(0.45, -0.32, 0.22, 1.0, t),
        // Energetic anime overshoot (>1) settling back cleanly into final pose
        "anime_overshoot" | "overshoot" => eval_cubic_bezier(0.20, 0.92, 0.34, 1.24, t),
        // Anime pose hold: stays in initial pose for 75% of beat, then snaps into next key pose
        "anime_hold" | "hold" => {
            if t < 0.72 {
                0.0
            } else {
                eval_cubic_bezier(0.18, 0.95, 0.25, 1.0, (t - 0.72) / 0.28)
            }
        }
        // Step hold (hard pose switch on keyframe boundary)
        "step" | "constant" => if t >= 0.999 { 1.0 } else { 0.0 },
        "snappy_in_out" => eval_cubic_bezier(0.76, 0.0, 0.24, 1.0, t),
        other => crate::motion_path::eval_penner_ease(Some(other), t),
    }
}

/// Blender-style Stepped F-Modifier (`fmodifier.cc`): quantizes continuous time `t` onto
/// discrete anime frame steps (`fps`, e.g. 12 fps on 2s) with optional per-beat/actor `step_offset`.
pub fn eval_stepped_time(t: f32, fps: f32, step_offset: f32) -> f32 {
    if !t.is_finite() || !fps.is_finite() || fps <= 0.0 {
        return t.max(0.0);
    }
    let off = if step_offset.is_finite() { step_offset } else { 0.0 };
    let step = 1.0 / fps.clamp(1.0, 120.0);
    (((t - off) / step).floor() * step + off).max(0.0)
}

fn hash1d(n: i32) -> f32 {
    let mut x = (n as u32).wrapping_mul(0x27d4eb2d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x85ebca6b);
    x ^= x >> 13;
    (x as f32 / u32::MAX as f32) * 2.0 - 1.0
}

/// Deterministic 1D fBm Noise F-Modifier (`fmodifier.cc`) for organic hand-held camera / subtle alive jitter.
pub fn eval_noise_fmodifier(t: f32, scale: f32, strength: f32, phase: f32, depth: u32) -> f32 {
    if !t.is_finite() || !strength.is_finite() || strength.abs() < 1e-6 {
        return 0.0;
    }
    let octaves = depth.clamp(1, 5);
    let mut freq = 1.0 / scale.abs().max(0.05);
    let mut amp = 1.0f32;
    let mut amp_sum = 0.0f32;
    let mut acc = 0.0f32;
    for _ in 0..octaves {
        let x = t * freq + phase;
        let i0 = x.floor() as i32;
        let f = x - i0 as f32;
        let u = f * f * (3.0 - 2.0 * f);
        let v = hash1d(i0) * (1.0 - u) + hash1d(i0.wrapping_add(1)) * u;
        acc += v * amp;
        amp_sum += amp;
        freq *= 2.0;
        amp *= 0.5;
    }
    (acc / amp_sum.max(1e-5)) * strength
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anime_fcurves_produce_exact_endpoints_anticipation_overshoot_and_hold() {
        for preset in [
            "anime_snap",
            "anime_anticipation",
            "anime_overshoot",
            "anime_hold",
            "snappy_in_out",
        ] {
            assert!((eval_fcurve_ease(Some(preset), None, 0.0)).abs() < 1e-4);
            assert!((eval_fcurve_ease(Some(preset), None, 1.0) - 1.0).abs() < 1e-4);
        }
        // Anticipation dips negatively before surging forward
        assert!(eval_fcurve_ease(Some("anime_anticipation"), None, 0.22) < 0.0);
        // Overshoot passes 1.0 before settling back to 1.0
        assert!(eval_fcurve_ease(Some("anime_overshoot"), None, 0.65) > 1.02);
        // Hold remains stationary during hold window then snaps rapidly
        assert_eq!(eval_fcurve_ease(Some("anime_hold"), None, 0.50), 0.0);
        assert!(eval_fcurve_ease(Some("anime_hold"), None, 0.88) > 0.80);

        // Stepped F-modifier with per-beat offset & deterministic 1D fBm noise
        let st1 = eval_stepped_time(0.29, 12.0, 0.02);
        let st2 = eval_stepped_time(0.30, 12.0, 0.02);
        assert!((st1 - st2).abs() < 1e-5);
        let n1 = eval_noise_fmodifier(1.25, 0.4, 0.5, 0.0, 3);
        let n2 = eval_noise_fmodifier(1.25, 0.4, 0.5, 0.0, 3);
        assert_eq!(n1, n2);
        assert!(n1.abs() <= 0.5001);
    }
}
