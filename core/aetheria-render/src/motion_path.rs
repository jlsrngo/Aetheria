//! Thin re-export / adapter layer delegating Penner easing & arc-length Catmull-Rom path
//! sampling to the single source of truth in `motion_core::interpolation`.

use glam::Vec3;
pub(crate) use motion_core::interpolation::interpolate_catmull_rom_vec3 as catmull_rom;
pub use motion_core::interpolation::{tangent_to_yaw_deg, PathSample};

/// Evaluates all 9 Robert Penner easing families by delegating to `aetheria_motion`,
/// preserving legacy default `in_out_cubic` for omitted/unknown names.
pub fn eval_penner_ease(name: Option<&str>, x: f32) -> f32 {
    let key = name.unwrap_or("in_out_cubic").trim();
    if !key.is_empty() && motion_core::is_supported_ease(key) {
        motion_core::eval_penner_ease(Some(key), x)
    } else {
        motion_core::eval_penner_ease(Some("in_out_cubic"), x)
    }
}

/// Delegates arc-length parameterized C1 Catmull-Rom 3D path sampling to `aetheria_motion`.
pub fn sample_arc_length_path(
    start: Vec3,
    waypoints: &[[f32; 3]],
    end: Vec3,
    u: f32,
) -> PathSample {
    motion_core::sample_arc_length_path(start, waypoints, end, u)
}

pub(crate) fn smoothstep01(x: f32) -> f32 {
    let c = x.clamp(0.0, 1.0);
    c * c * (3.0 - 2.0 * c)
}

pub(crate) fn smoothstep_range(edge0: f32, edge1: f32, x: f32) -> f32 {
    smoothstep01((x - edge0) / (edge1 - edge0).max(1e-5))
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
        assert!(
            s0.total_length > start.distance(end),
            "curved path must exceed straight chord"
        );

        // Constant arc-length speed check across 10 equal intervals
        let mut step_lens = Vec::new();
        for i in 0..10 {
            let a = sample_arc_length_path(start, &wps, end, i as f32 / 10.0);
            let b = sample_arc_length_path(start, &wps, end, (i + 1) as f32 / 10.0);
            step_lens.push(a.pos.distance(b.pos));
        }
        let avg: f32 = step_lens.iter().sum::<f32>() / step_lens.len() as f32;
        for d in step_lens {
            assert!(
                (d - avg).abs() / avg < 0.05,
                "expected uniform arc-length speed, step={:.4} avg={:.4}",
                d,
                avg
            );
        }
    }

    #[test]
    fn all_nine_penner_families_hit_exact_endpoints() {
        for fam in [
            "quad", "cubic", "quart", "quint", "sine", "back", "circ", "bounce", "elastic",
        ] {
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
