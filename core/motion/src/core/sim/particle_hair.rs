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

use crate::core::sim::force_fields::{eval_force_fields, EffectedPoint, ForceFieldSpec};
use crate::core::sim::particles::rand01;
use crate::core::sim::secondary_physics::{SpringBoneCollider, SpringBoneJointParams};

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
    /// Rest (groomed) points for goal pinning; empty = capture lazily on first XPBD step.
    #[serde(default)]
    pub rest: Vec<Vec3>,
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
            rest: points.clone(),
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
                rest: points.clone(),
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

/// K-SIM4 unified hair dynamics parameters (XPBD strand step).
/// Root→tip stiffness curve: `root_stiffness` near the root blending to
/// `tip_stiffness` at the tip (bending resistance weight).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HairSimParams {
    #[serde(default = "default_hair_gravity")]
    pub gravity: Vec3,
    pub root_stiffness: f32,
    pub tip_stiffness: f32,
    /// Air drag coefficient (1/s), velocity damped by exp(-drag*dt).
    pub air_drag: f32,
    pub wind: Vec3,
    pub gust_hz: f32,
    pub gust_amp: f32,
    /// Pinning goal strength toward rest points (1/s-ish spring rate).
    pub goal_strength: f32,
    /// Hair volume grid cell size (m); 0 disables volume pressure.
    pub volume_cell: f32,
    /// Target points-per-volume-cell at rest density.
    pub volume_target: f32,
    /// Volume pressure strength (acceleration per density gradient).
    pub volume_strength: f32,
    pub hair_radius: f32,
    pub floor_y: Option<f32>,
}

fn default_hair_gravity() -> Vec3 {
    Vec3::new(0.0, -9.81, 0.0)
}

impl Default for HairSimParams {
    fn default() -> Self {
        Self {
            gravity: default_hair_gravity(),
            root_stiffness: 0.8,
            tip_stiffness: 0.2,
            air_drag: 0.5,
            wind: Vec3::ZERO,
            gust_hz: 1.5,
            gust_amp: 0.3,
            goal_strength: 0.0,
            volume_cell: 0.0,
            volume_target: 8.0,
            volume_strength: 0.0,
            hair_radius: 0.01,
            floor_y: None,
        }
    }
}

/// Maps VRM SpringBone joint params onto unified hair params (K-SIM4
/// SpringBone unification): stiffness → root stiffness curve,
/// drag_force → air drag rate (same 14x mapping as the spring-bone
/// evaluator), gravity_power/dir → gravity vector.
pub fn hair_params_from_spring_bone(p: &SpringBoneJointParams) -> HairSimParams {
    let gdir = p.gravity_dir.normalize_or_zero();
    let gdir = if gdir.length_squared() > 1e-6 { gdir } else { Vec3::NEG_Y };
    HairSimParams {
        gravity: gdir * 9.81 * p.gravity_power.clamp(0.0, 2.0),
        root_stiffness: p.stiffness.clamp(0.0, 2.0),
        tip_stiffness: (p.stiffness * 0.35).clamp(0.0, 2.0),
        air_drag: (p.drag_force * 14.0).clamp(0.0, 24.0),
        hair_radius: p.hit_radius.max(0.001),
        ..Default::default()
    }
}

/// Pushes a point out of sphere/capsule colliders (hair-to-body collision).
pub fn push_point_out_of_colliders(pt: Vec3, colliders: &[SpringBoneCollider], hit_radius: f32) -> Vec3 {
    let mut cur = pt;
    for col in colliders {
        let closest = if let Some(tail) = col.tail {
            let ab = tail - col.head;
            let ab_sq = ab.length_squared();
            if ab_sq > 1e-6 {
                let t = ((cur - col.head).dot(ab) / ab_sq).clamp(0.0, 1.0);
                col.head + ab * t
            } else {
                col.head
            }
        } else {
            col.head
        };
        let min_r = col.radius + hit_radius;
        let diff = cur - closest;
        let dist = diff.length();
        if dist < min_r && dist > 1e-9 {
            cur = closest + diff / dist * min_r;
        } else if dist <= 1e-9 {
            cur = closest + Vec3::Y * min_r;
        }
    }
    cur
}

/// Hair volumetric density grid (K-SIM4, `hair_volume.cc` analogue):
/// point counts per cell over the hair AABB; pressure pushes points
/// from high-density toward low-density regions (anti-collapse).
#[derive(Debug, Clone)]
pub struct HairVolumeGrid {
    pub min: Vec3,
    pub dims: [usize; 3],
    pub cell: f32,
    pub density: Vec<f32>,
    pub target: f32,
}

impl HairVolumeGrid {
    pub fn build(system: &HairSystem, cell: f32, target: f32) -> Self {
        let cell = cell.max(1e-4);
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for s in &system.strands {
            for p in &s.points {
                min = min.min(*p);
                max = max.max(*p);
            }
        }
        if !min.is_finite() {
            min = Vec3::ZERO;
            max = Vec3::splat(cell);
        }
        let dims = [
            (((max.x - min.x) / cell).ceil() as usize + 1).clamp(1, 64),
            (((max.y - min.y) / cell).ceil() as usize + 1).clamp(1, 64),
            (((max.z - min.z) / cell).ceil() as usize + 1).clamp(1, 64),
        ];
        let mut density = vec![0.0f32; dims[0] * dims[1] * dims[2]];
        for s in &system.strands {
            for p in &s.points {
                let ix = (((p.x - min.x) / cell) as i32).clamp(0, dims[0] as i32 - 1) as usize;
                let iy = (((p.y - min.y) / cell) as i32).clamp(0, dims[1] as i32 - 1) as usize;
                let iz = (((p.z - min.z) / cell) as i32).clamp(0, dims[2] as i32 - 1) as usize;
                density[(iz * dims[1] + iy) * dims[0] + ix] += 1.0;
            }
        }
        Self { min, dims, cell, density, target: target.max(1e-3) }
    }

    fn sample(&self, p: Vec3) -> f32 {
        let gx = ((p.x - self.min.x) / self.cell).clamp(0.0, (self.dims[0] - 1) as f32);
        let gy = ((p.y - self.min.y) / self.cell).clamp(0.0, (self.dims[1] - 1) as f32);
        let gz = ((p.z - self.min.z) / self.cell).clamp(0.0, (self.dims[2] - 1) as f32);
        let (x0, y0, z0) = (gx.floor() as usize, gy.floor() as usize, gz.floor() as usize);
        let (x1, y1, z1) = (
            (x0 + 1).min(self.dims[0] - 1),
            (y0 + 1).min(self.dims[1] - 1),
            (z0 + 1).min(self.dims[2] - 1),
        );
        let (tx, ty, tz) = (gx - x0 as f32, gy - y0 as f32, gz - z0 as f32);
        let g = |x: usize, y: usize, z: usize| self.density[(z * self.dims[1] + y) * self.dims[0] + x];
        let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
        l(
            l(l(g(x0, y0, z0), g(x1, y0, z0), tx), l(g(x0, y1, z0), g(x1, y1, z0), tx), ty),
            l(l(g(x0, y0, z1), g(x1, y0, z1), tx), l(g(x0, y1, z1), g(x1, y1, z1), tx), ty),
            tz,
        )
    }

    /// Pressure acceleration at `p`: `-∇(density/target) * strength`.
    pub fn pressure_accel(&self, p: Vec3, strength: f32) -> Vec3 {
        if strength == 0.0 {
            return Vec3::ZERO;
        }
        let h = self.cell;
        let gx = (self.sample(p + Vec3::X * h) - self.sample(p - Vec3::X * h)) / (2.0 * h * self.target);
        let gy = (self.sample(p + Vec3::Y * h) - self.sample(p - Vec3::Y * h)) / (2.0 * h * self.target);
        let gz = (self.sample(p + Vec3::Z * h) - self.sample(p - Vec3::Z * h)) / (2.0 * h * self.target);
        -Vec3::new(gx, gy, gz) * strength
    }
}

/// Resolves hair strand point collisions against a `parry3d` `TriMesh` BVH collider
/// (skipping pinned roots at index `0`) and reapplies tangential Coulomb friction.
pub fn collide_hair_system_mesh_bvh(
    system: &mut HairSystem,
    collider: &super::mesh_collider::MeshBvhCollider,
    thickness: f32,
    friction: f32,
) {
    let fric = friction.clamp(0.0, 1.0);
    for strand in &mut system.strands {
        let n = strand.points.len();
        if n < 2 {
            continue;
        }
        strand.points[0] = strand.root;
        for i in 1..n {
            let p_arr = strand.points[i].to_array();
            if let Some((pushed_arr, norm_arr)) = collider.project_point_pushout(p_arr, thickness) {
                let mut p = Vec3::from_array(pushed_arr);
                let normal = Vec3::from_array(norm_arr).normalize_or_zero();
                let prev = strand.prev[i];
                let disp = p - prev;
                let tang = disp - normal * disp.dot(normal);
                p -= tang * fric;
                strand.points[i] = p;
            }
        }
        // Preserve segment length constraints after collision pushout.
        for i in 1..n {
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
        strand.points[0] = strand.root;
    }
}

/// K-SIM4 unified XPBD strand step with additional BVH triangle-mesh body colliders.
#[allow(clippy::too_many_arguments, reason = "explicit physics parameters without wrapper alloc")]
pub fn step_hair_system_xpbd_with_mesh_colliders(
    system: &mut HairSystem,
    params: &HairSimParams,
    fields: &[ForceFieldSpec],
    colliders: &[SpringBoneCollider],
    mesh_colliders: &[&super::mesh_collider::MeshBvhCollider],
    dt: f32,
    time_s: f32,
    iterations: usize,
) {
    step_hair_system_xpbd(system, params, fields, colliders, dt, time_s, iterations);
    for &mc in mesh_colliders {
        collide_hair_system_mesh_bvh(system, mc, params.hair_radius.max(0.005), 0.25);
    }
}

/// K-SIM4 unified XPBD strand step: Verlet + air drag + wind/gust +
/// K-SIM12 force fields + goal pinning + bending stiffness curve +
/// segment-length constraints + hair-volume pressure + body colliders.
pub fn step_hair_system_xpbd(
    system: &mut HairSystem,
    params: &HairSimParams,
    fields: &[ForceFieldSpec],
    colliders: &[SpringBoneCollider],
    dt: f32,
    time_s: f32,
    iterations: usize,
) {
    if !(dt > 0.0) || !dt.is_finite() {
        return;
    }
    // Capture rest shape lazily for goal pinning.
    for s in &mut system.strands {
        if s.rest.len() != s.points.len() {
            s.rest = s.points.clone();
        }
    }
    let volume = if params.volume_cell > 0.0 && params.volume_strength != 0.0 {
        Some(HairVolumeGrid::build(system, params.volume_cell, params.volume_target))
    } else {
        None
    };
    let drag_f = (-params.air_drag * dt).exp();
    let iters = iterations.max(1);
    for (si, strand) in system.strands.iter_mut().enumerate() {
        let n = strand.points.len();
        if n < 2 {
            continue;
        }
        strand.points[0] = strand.root;
        strand.prev[0] = strand.root;
        let phase = (si as f32) * 0.37;
        let gust = 1.0 + params.gust_amp * (time_s * params.gust_hz * std::f32::consts::TAU + phase).sin();
        for i in 1..n {
            let p = strand.points[i];
            let prev = strand.prev[i];
            let vel = (p - prev) * drag_f;
            strand.prev[i] = p;
            let mut accel = params.gravity + params.wind * gust;
            if !fields.is_empty() {
                let pt = EffectedPoint {
                    position: p,
                    velocity: if dt > 0.0 { (p - prev) / dt } else { Vec3::ZERO },
                    size: strand.seg_len,
                    charge: 0.0,
                };
                accel += eval_force_fields(fields, &pt, dt, time_s);
            }
            if let Some(vol) = &volume {
                accel += vol.pressure_accel(p, params.volume_strength);
            }
            let mut next = p + vel + accel * (dt * dt);
            // Goal pinning toward rest (stronger at root, weaker at tip).
            if params.goal_strength > 0.0 {
                let t = i as f32 / (n - 1).max(1) as f32;
                let w = (params.goal_strength * dt * (1.0 - 0.7 * t)).clamp(0.0, 1.0);
                next = next.lerp(strand.rest[i], w);
            }
            if let Some(fy) = params.floor_y {
                if next.y < fy {
                    next.y = fy;
                }
            }
            strand.points[i] = next;
        }
        // Segment-length constraints.
        for _ in 0..iters {
            strand.points[0] = strand.root;
            for i in 1..n {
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
        // Bending stiffness curve (root→tip): dt-scaled pull of interior points
        // toward neighbour midpoints, weighted by the curve.
        let bend_root = params.root_stiffness.clamp(0.0, 1.5);
        let bend_tip = params.tip_stiffness.clamp(0.0, 1.5);
        if (bend_root + bend_tip) > 1e-6 && n > 2 {
            let snapshot = strand.points.clone();
            for i in 1..n - 1 {
                let t = i as f32 / (n - 1).max(1) as f32;
                let wgt = ((bend_root * (1.0 - t) + bend_tip * t) * 2.5 * dt).clamp(0.0, 0.5);
                let mid = (snapshot[i - 1] + snapshot[i + 1]) * 0.5;
                strand.points[i] = strand.points[i].lerp(mid, wgt);
            }
            strand.points[0] = strand.root;
        }
        // Body collision + final segment-length projection so strands don't stretch.
        if !colliders.is_empty() {
            for i in 1..n {
                strand.points[i] = push_point_out_of_colliders(strand.points[i], colliders, params.hair_radius);
            }
        }
        for _ in 0..2 {
            strand.points[0] = strand.root;
            for i in 1..n {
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
            if !colliders.is_empty() {
                for i in 1..n {
                    strand.points[i] = push_point_out_of_colliders(strand.points[i], colliders, params.hair_radius);
                }
            }
            strand.points[0] = strand.root;
        }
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

    #[test]
    fn kmot_sim4_wind_collider_volume_and_stiffness() {
        let spec = HairEmitterSpec { root_count: 24, segments: 6, length_min: 0.3, length_max: 0.3, ..Default::default() };
        // Wind deflects tips toward +X vs calm.
        let run = |params: &HairSimParams, colliders: &[SpringBoneCollider]| -> (HairSystem, f32) {
            let mut sys = generate_hair_system(&one_triangle(), &spec).unwrap();
            for step in 0..20 {
                step_hair_system_xpbd(&mut sys, params, &[], colliders, 1.0 / 60.0, step as f32 / 60.0, 3);
            }
            let tip_x: f32 = sys.strands.iter().map(|s| s.points.last().unwrap().x).sum::<f32>()
                / sys.strands.len() as f32;
            (sys, tip_x)
        };
        let calm = HairSimParams { gravity: Vec3::ZERO, wind: Vec3::ZERO, gust_amp: 0.0, ..Default::default() };
        let windy = HairSimParams { wind: Vec3::new(12.0, 0.0, 0.0), gust_amp: 0.0, ..calm.clone() };
        let (_, x_calm) = run(&calm, &[]);
        let (_, x_wind) = run(&windy, &[]);
        assert!(x_wind > x_calm + 0.02, "wind must deflect tips: calm={x_calm} wind={x_wind}");

        // Head collider sphere: no point inside radius.
        let collider = SpringBoneCollider { head: Vec3::new(0.5, 0.5, 0.0), tail: None, radius: 0.45 };
        let (sys_c, _) = run(&calm, &[collider]);
        for s in &sys_c.strands {
            for p in &s.points[1..] {
                assert!(p.distance(collider.head) >= 0.44, "hair point inside head collider: {p:?}");
            }
        }

        // Volume pressure expands a clumped configuration vs no pressure.
        let spread = |vol_strength: f32| -> f32 {
            let mut sys = generate_hair_system(&one_triangle(), &spec).unwrap();
            // Clump: pull all free points toward strand roots.
            for s in &mut sys.strands {
                for i in 1..s.points.len() {
                    s.points[i] = s.root + (s.points[i] - s.root) * 0.15;
                    s.prev[i] = s.points[i];
                }
            }
            let params = HairSimParams {
                gravity: Vec3::ZERO,
                volume_cell: 0.06,
                volume_target: 4.0,
                volume_strength: vol_strength,
                ..calm.clone()
            };
            for step in 0..10 {
                step_hair_system_xpbd(&mut sys, &params, &[], &[], 1.0 / 60.0, step as f32 / 60.0, 3);
            }
            // Mean distance of free points from their roots.
            let mut sum = 0.0f32;
            let mut cnt = 0usize;
            for s in &sys.strands {
                for p in &s.points[1..] {
                    sum += p.distance(s.root);
                    cnt += 1;
                }
            }
            sum / cnt.max(1) as f32
        };
        let d_off = spread(0.0);
        let d_on = spread(30.0);
        assert!(d_on > d_off * 1.02, "volume pressure must expand clump: off={d_off} on={d_on}");

        // Bending stiffness: high stiffness straightens (midpoint deviation drops).
        let dev = |stiff: f32| -> f32 {
            let mut sys = generate_hair_system(&one_triangle(), &spec).unwrap();
            // Bend every strand sideways.
            for s in &mut sys.strands {
                for i in 1..s.points.len() {
                    s.points[i].x += 0.05 * (i as f32);
                    s.prev[i] = s.points[i];
                }
            }
            let params = HairSimParams {
                gravity: Vec3::ZERO,
                root_stiffness: stiff,
                tip_stiffness: stiff,
                ..calm.clone()
            };
            for step in 0..8 {
                step_hair_system_xpbd(&mut sys, &params, &[], &[], 1.0 / 60.0, step as f32 / 60.0, 3);
            }
            let mut d = 0.0f32;
            let mut c = 0usize;
            for s in &sys.strands {
                for i in 1..s.points.len() - 1 {
                    let mid = (s.points[i - 1] + s.points[i + 1]) * 0.5;
                    d += s.points[i].distance(mid);
                    c += 1;
                }
            }
            d / c.max(1) as f32
        };
        assert!(dev(1.2) < dev(0.0), "stiffness must straighten strands");

        // SpringBone mapping is finite and ordered (root stiffer than tip).
        let sb = SpringBoneJointParams {
            base_pos: Vec3::ZERO,
            rest_world_dir: Vec3::Y,
            bone_length: 0.2,
            stiffness: 0.9,
            drag_force: 0.4,
            gravity_power: 1.0,
            gravity_dir: Vec3::NEG_Y,
            hit_radius: 0.02,
            joint_index: 0,
            phase_seed: 0.0,
        };
        let hp = hair_params_from_spring_bone(&sb);
        assert!(hp.gravity.is_finite() && hp.root_stiffness > hp.tip_stiffness && hp.air_drag > 1.0);
    }

    #[test]
    fn parry_bvh_hair_avoids_sphere_mesh() {
        use geometry::core::primitives::make_sphere;
        let head = make_sphere(0.4, 20, 12, 1);
        let bvh = super::super::mesh_collider::MeshBvhCollider::from_poly_mesh(&head)
            .expect("head bvh");
        // Emit strands on top cap of sphere pointing downward under gravity + push against sphere mesh.
        let mut tris = Vec::new();
        for fi in 0..head.faces.len() {
            for [a, b, c] in head.triangulate_face(fi) {
                let va = head.verts[a];
                let vb = head.verts[b];
                let vc = head.verts[c];
                if va.y > 0.25 && vb.y > 0.25 && vc.y > 0.25 {
                    tris.push((
                        Vec3::new(va.x as f32, va.y as f32, va.z as f32),
                        Vec3::new(vb.x as f32, vb.y as f32, vb.z as f32),
                        Vec3::new(vc.x as f32, vc.y as f32, vc.z as f32),
                    ));
                }
            }
        }
        let spec = HairEmitterSpec {
            root_count: 16,
            segments: 5,
            length_min: 0.35,
            length_max: 0.35,
            ..Default::default()
        };
        let mut sys = generate_hair_system(&tris, &spec).unwrap();
        let params = HairSimParams {
            gravity: Vec3::new(0.0, -9.81, 0.0),
            hair_radius: 0.02,
            ..Default::default()
        };
        for step in 0..30 {
            step_hair_system_xpbd_with_mesh_colliders(
                &mut sys,
                &params,
                &[],
                &[],
                &[&bvh],
                1.0 / 60.0,
                step as f32 / 60.0,
                3,
            );
        }
        for s in &sys.strands {
            for p in &s.points[1..] {
                assert!(
                    p.length() >= 0.38,
                    "hair vertex penetrated sphere mesh r=0.4: {p:?} len={}",
                    p.length()
                );
            }
        }
    }
}
