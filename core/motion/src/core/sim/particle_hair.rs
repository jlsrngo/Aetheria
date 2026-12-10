//! Particle hair system (`aetheria-motion`, roadmap M04) — Blender-style particle hair:
//! deterministic emission of roots from a triangle surface (area-weighted, Random / Grid /
//! JitteredGrid distribution), interpolated child strands, and Verlet strand dynamics with
//! segment-length constraints.
//!
//! Complements the closed-form particle emitters (`particles.rs`) and the groom-curve data
//! in `core/rigging`: roots are emitted from a mesh surface here, and strands simulate with
//! gravity, damping, and an optional floor plane.

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::core::sim::particles::rand01;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HairDistribution {
    #[default]
    Random,
    Grid,
    JitteredGrid,
}

/// Emission + strand-shape specification for a hair system.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HairEmitterSpec {
    pub seed: u64,
    pub root_count: usize,
    pub distribution: HairDistribution,
    pub children_per_root: usize,
    /// Child strand length relative to its interpolated parents (`0.1..=1.5`, clamped).
    pub child_length_scale: f32,
    /// Nodes per strand (including the root), clamped to `2..=32`.
    pub segments: usize,
    pub length_min: f32,
    pub length_max: f32,
}

impl Default for HairEmitterSpec {
    fn default() -> Self {
        Self {
            seed: 1,
            root_count: 256,
            distribution: HairDistribution::Random,
            children_per_root: 0,
            child_length_scale: 0.8,
            segments: 6,
            length_min: 0.1,
            length_max: 0.3,
        }
    }
}

/// One hair strand (root strand or interpolated child).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HairStrand {
    pub root: Vec3,
    pub points: Vec<Vec3>,
    pub prev: Vec<Vec3>,
    pub seg_len: f32,
    pub is_child: bool,
    pub parent_index: Option<usize>,
}

/// A generated hair system: root strands first (`0..root_count`), then children grouped by parent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HairSystem {
    pub strands: Vec<HairStrand>,
}

fn triangle_area(a: Vec3, b: Vec3, c: Vec3) -> f32 {
    (b - a).cross(c - a).length() * 0.5
}

fn barycentric_point(a: Vec3, b: Vec3, c: Vec3, u: f32, v: f32) -> Vec3 {
    // u, v in [0,1] with u+v <= 1 (uniform sqrt mapping applied by caller for Random).
    a + (b - a) * u + (c - a) * v
}

/// Emits root strands from a triangle surface, area-weighted and fully deterministic.
pub fn emit_hair_roots(
    triangles: &[(Vec3, Vec3, Vec3)],
    spec: &HairEmitterSpec,
) -> Result<Vec<HairStrand>, String> {
    if triangles.is_empty() {
        return Err("[CHECK] Hair emission needs at least one triangle".into());
    }
    if triangles.iter().any(|(a, b, c)| {
        !(a.is_finite() && b.is_finite() && c.is_finite())
            || !spec.length_min.is_finite()
            || !spec.length_max.is_finite()
    }) {
        return Err("[CHECK] Hair emission input contains NaN/Inf".into());
    }
    let areas: Vec<f32> = triangles.iter().map(|(a, b, c)| triangle_area(*a, *b, *c)).collect();
    let total_area: f32 = areas.iter().sum();
    if !(total_area > 1e-12) {
        return Err("[CHECK] Hair emission surface has zero area".into());
    }
    let segments = spec.segments.clamp(2, 32);
    let len_min = spec.length_min.max(0.0);
    let len_max = spec.length_max.max(len_min);
    let grid_n = (spec.root_count.max(1) as f32).sqrt().ceil().max(1.0) as usize;

    let mut roots = Vec::with_capacity(spec.root_count);
    for i in 0..spec.root_count {
        // Area-weighted triangle pick.
        let mut pick = rand01(spec.seed, i, 0) * total_area;
        let mut tri_idx = areas.len() - 1;
        for (idx, area) in areas.iter().enumerate() {
            if pick <= *area {
                tri_idx = idx;
                break;
            }
            pick -= *area;
        }
        let (a, b, c) = triangles[tri_idx];
        let (u, v) = match spec.distribution {
            HairDistribution::Random => {
                let r1 = rand01(spec.seed, i, 1);
                let r2 = rand01(spec.seed, i, 2);
                let su = r1.sqrt();
                (su * (1.0 - r2), su * r2)
            }
            HairDistribution::Grid | HairDistribution::JitteredGrid => {
                let cell_u = (rand01(spec.seed, i, 1) * grid_n as f32).floor() / grid_n as f32;
                let cell_v = (rand01(spec.seed, i, 2) * grid_n as f32).floor() / grid_n as f32;
                let (ju, jv) = if spec.distribution == HairDistribution::JitteredGrid {
                    (
                        rand01(spec.seed, i, 3) / grid_n as f32,
                        rand01(spec.seed, i, 4) / grid_n as f32,
                    )
                } else {
                    (0.5 / grid_n as f32, 0.5 / grid_n as f32)
                };
                let mut uu = cell_u + ju;
                let mut vv = cell_v + jv;
                let sum = uu + vv;
                if sum > 1.0 {
                    uu /= sum;
                    vv /= sum;
                }
                (uu, vv)
            }
        };
        let root = barycentric_point(a, b, c, u.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
        let normal = (b - a).cross(c - a).normalize_or_zero();
        let length = len_min + (len_max - len_min) * rand01(spec.seed, i, 5);
        let seg_len = if segments > 1 { length / (segments - 1) as f32 } else { length };
        let points: Vec<Vec3> = (0..segments)
            .map(|s| root + normal * (seg_len * s as f32))
            .collect();
        roots.push(HairStrand {
            prev: points.clone(),
            root,
            points,
            seg_len,
            is_child: false,
            parent_index: None,
        });
    }
    Ok(roots)
}

/// Builds interpolated children: each child interpolates between neighboring root strands.
pub fn build_hair_children(roots: &[HairStrand], spec: &HairEmitterSpec) -> Vec<HairStrand> {
    if roots.is_empty() || spec.children_per_root == 0 {
        return Vec::new();
    }
    let scale = spec.child_length_scale.clamp(0.1, 1.5);
    let mut children = Vec::with_capacity(roots.len() * spec.children_per_root);
    let mut global_child = 0usize;
    for (pi, parent_a) in roots.iter().enumerate() {
        let parent_b = &roots[(pi + 1) % roots.len()];
        for _ in 0..spec.children_per_root {
            let u = rand01(spec.seed, global_child + roots.len(), 7);
            global_child += 1;
            let root = parent_a.root.lerp(parent_b.root, u);
            let seg_len = (parent_a.seg_len + (parent_b.seg_len - parent_a.seg_len) * u) * scale;
            let points: Vec<Vec3> = parent_a
                .points
                .iter()
                .zip(parent_b.points.iter())
                .map(|(pa, pb)| root + (pa.lerp(*pb, u) - root) * scale)
                .collect();
            children.push(HairStrand {
                prev: points.clone(),
                root,
                points,
                seg_len,
                is_child: true,
                parent_index: Some(pi),
            });
        }
    }
    children
}

/// Emits roots and builds children into a complete hair system.
pub fn generate_hair_system(
    triangles: &[(Vec3, Vec3, Vec3)],
    spec: &HairEmitterSpec,
) -> Result<HairSystem, String> {
    let roots = emit_hair_roots(triangles, spec)?;
    let mut strands = roots.clone();
    strands.extend(build_hair_children(&roots, spec));
    Ok(HairSystem { strands })
}

/// Advances all strands (Verlet integration + segment-length constraints, roots pinned).
pub fn step_hair_system(
    system: &mut HairSystem,
    gravity: Vec3,
    dt: f32,
    iterations: usize,
    floor_y: Option<f32>,
) {
    if !(dt > 0.0) || !dt.is_finite() {
        return;
    }
    let damping = 0.98f32;
    for strand in &mut system.strands {
        if strand.points.len() < 2 {
            continue;
        }
        strand.points[0] = strand.root;
        strand.prev[0] = strand.root;
        for i in 1..strand.points.len() {
            let p = strand.points[i];
            let prev = strand.prev[i];
            let vel = (p - prev) * damping;
            strand.prev[i] = p;
            let mut next = p + vel + gravity * (dt * dt);
            if let Some(fy) = floor_y {
                if next.y < fy {
                    next.y = fy;
                }
            }
            strand.points[i] = next;
        }
        for _ in 0..iterations.max(1) {
            strand.points[0] = strand.root;
            for i in 1..strand.points.len() {
                let a = strand.points[i - 1];
                let b = strand.points[i];
                let delta = b - a;
                let dist = delta.length();
                if dist <= 1e-9 {
                    continue;
                }
                let diff = (dist - strand.seg_len) / dist;
                if i - 1 == 0 {
                    strand.points[i] = b - delta * diff;
                } else {
                    let half = delta * (diff * 0.5);
                    strand.points[i - 1] = a + half;
                    strand.points[i] = b - half;
                }
            }
        }
        strand.points[0] = strand.root;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_triangle() -> Vec<(Vec3, Vec3, Vec3)> {
        vec![(Vec3::ZERO, Vec3::X, Vec3::Y)]
    }

    #[test]
    fn emission_is_deterministic_area_weighted_and_inside_surface() {
        let tris = one_triangle();
        let spec = HairEmitterSpec {
            seed: 42,
            root_count: 128,
            distribution: HairDistribution::Random,
            segments: 5,
            length_min: 0.2,
            length_max: 0.2,
            ..Default::default()
        };
        let a = emit_hair_roots(&tris, &spec).unwrap();
        let b = emit_hair_roots(&tris, &spec).unwrap();
        assert_eq!(a.len(), 128);
        assert_eq!(a, b, "same seed must emit identical roots");
        for s in &a {
            // Triangle (0,0,0)-(1,0,0)-(0,1,0): z=0 plane, x>=0, y>=0, x+y<=1.
            assert!(s.root.z.abs() < 1e-6);
            assert!(s.root.x >= -1e-6 && s.root.y >= -1e-6 && s.root.x + s.root.y <= 1.0 + 1e-5);
            assert_eq!(s.points.len(), 5);
            assert!((s.seg_len - 0.05).abs() < 1e-6);
        }
        let other_seed = HairEmitterSpec { seed: 43, ..spec.clone() };
        let c = emit_hair_roots(&tris, &other_seed).unwrap();
        assert_ne!(a[0].root, c[0].root);
        assert!(emit_hair_roots(&[], &spec).is_err());
    }

    #[test]
    fn grid_and_jittered_distributions_stay_on_surface() {
        let tris = one_triangle();
        for dist in [HairDistribution::Grid, HairDistribution::JitteredGrid] {
            let spec = HairEmitterSpec {
                seed: 7,
                root_count: 64,
                distribution: dist,
                ..Default::default()
            };
            let roots = emit_hair_roots(&tris, &spec).unwrap();
            assert_eq!(roots.len(), 64);
            for s in &roots {
                assert!(s.root.x >= -1e-6 && s.root.y >= -1e-6 && s.root.x + s.root.y <= 1.0 + 1e-5);
            }
        }
    }

    #[test]
    fn children_interpolate_between_parents_and_step_preserves_lengths() {
        let tris = one_triangle();
        let spec = HairEmitterSpec {
            seed: 3,
            root_count: 16,
            distribution: HairDistribution::Random,
            children_per_root: 2,
            child_length_scale: 0.8,
            segments: 4,
            length_min: 0.3,
            length_max: 0.3,
            ..Default::default()
        };
        let mut system = generate_hair_system(&tris, &spec).unwrap();
        assert_eq!(system.strands.len(), 16 + 32);
        for (idx, s) in system.strands.iter().enumerate().skip(16) {
            assert!(s.is_child);
            let parent = s.parent_index.unwrap();
            assert!(parent < 16);
            assert!(idx >= 16 + parent * 2 && idx < 16 + (parent + 1) * 2);
        }

        let before_y: Vec<f32> = system.strands.iter().map(|s| s.points[1].y).collect();
        for _ in 0..10 {
            step_hair_system(&mut system, Vec3::new(0.0, -9.8, 0.0), 1.0 / 60.0, 4, Some(0.0));
        }
        // Segment lengths stay close to rest after constraint iterations.
        for s in &system.strands {
            for w in s.points.windows(2) {
                let len = (w[1] - w[0]).length();
                assert!((len - s.seg_len).abs() < s.seg_len * 0.25 + 1e-4, "len={len} rest={}", s.seg_len);
            }
            assert_eq!(s.points[0], s.root, "root stays pinned");
        }
        let after_y: Vec<f32> = system.strands.iter().map(|s| s.points[1].y).collect();
        assert!(
            after_y.iter().zip(before_y.iter()).all(|(a, b)| *a <= *b + 1e-6),
            "gravity must not raise free points"
        );
    }
}
