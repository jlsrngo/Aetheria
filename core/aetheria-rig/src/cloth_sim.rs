//! Lightweight deterministic grid cloth mesh & soft-body simulator (`G-05`, Fase 6).
//!
//! Models `cols x rows` particle meshes with structural, shear, and bend distance
//! constraints solved via multi-substep Verlet + Gauss-Seidel passes, pinned vertices,
//! capsule body colliders, floor plane collision, wind gust fields, and optional
//! particle self-collision separation.

use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

use crate::sim_core::SimColliderProxy;

pub const MAX_CLOTH_PARTICLES: usize = 4096;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapsuleCollider {
    pub a: [f32; 3],
    pub b: [f32; 3],
    pub radius: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClothMeshSpec {
    pub cols: usize,
    pub rows: usize,
    pub spacing_m: f32,
    #[serde(default)]
    pub origin: [f32; 3],
    #[serde(default)]
    pub pinned_indices: Vec<usize>,
    #[serde(default = "default_gravity_y")]
    pub gravity_y: f32,
    #[serde(default)]
    pub wind_accel: [f32; 3],
    #[serde(default)]
    pub wind_gust_amp: [f32; 3],
    #[serde(default = "default_gust_hz")]
    pub wind_gust_hz: f32,
    #[serde(default = "default_damping")]
    pub damping: f32,
    #[serde(default = "default_stiffness")]
    pub stiffness: f32,
    #[serde(default = "default_fixed_dt")]
    pub fixed_dt: f32,
    #[serde(default = "default_substeps")]
    pub substeps: usize,
    #[serde(default = "default_iterations")]
    pub iterations: usize,
    #[serde(default = "default_thickness")]
    pub thickness_m: f32,
    #[serde(default)]
    pub enable_self_collision: bool,
    #[serde(default = "default_self_radius")]
    pub self_collision_radius: f32,
    /// Optional Macklin XPBD constraint compliance (`m / N`). When `Some`, solves
    /// time-step invariant XPBD Lagrange multipliers instead of raw position relaxation.
    #[serde(default)]
    pub xpbd_compliance: Option<f32>,
    #[serde(default)]
    pub particle_masses: Vec<f32>,
    #[serde(default)]
    pub pin_weights: Vec<f32>,
    #[serde(default)]
    pub enable_dihedral_bend: bool,
    #[serde(default)]
    pub bend_compliance: Option<f32>,
    /// Optional Coulomb friction coefficient on floor/capsule contacts (`0.0` = frictionless legacy).
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub friction: f32,
}

fn is_zero_f32(v: &f32) -> bool {
    *v == 0.0
}

fn default_gravity_y() -> f32 {
    -9.81
}
fn default_gust_hz() -> f32 {
    1.25
}
fn default_damping() -> f32 {
    0.02
}
fn default_stiffness() -> f32 {
    0.95
}
fn default_fixed_dt() -> f32 {
    1.0 / 120.0
}
fn default_substeps() -> usize {
    4
}
fn default_iterations() -> usize {
    8
}
fn default_thickness() -> f32 {
    0.012
}
fn default_self_radius() -> f32 {
    0.02
}

impl Default for ClothMeshSpec {
    fn default() -> Self {
        Self {
            cols: 8,
            rows: 8,
            spacing_m: 0.08,
            origin: [0.0, 1.5, 0.0],
            pinned_indices: (0..8).collect(),
            gravity_y: -9.81,
            wind_accel: [0.0, 0.0, 0.0],
            wind_gust_amp: [0.0, 0.0, 0.0],
            wind_gust_hz: 1.25,
            damping: 0.02,
            stiffness: 0.95,
            fixed_dt: 1.0 / 120.0,
            substeps: 4,
            iterations: 8,
            thickness_m: 0.012,
            enable_self_collision: false,
            self_collision_radius: 0.02,
            xpbd_compliance: None,
            particle_masses: Vec::new(),
            pin_weights: Vec::new(),
            enable_dihedral_bend: false,
            bend_compliance: None,
            friction: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClothFrameSnapshot {
    pub time_sec: f32,
    pub vertices: Vec<[f32; 3]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClothBakeResult {
    pub cols: usize,
    pub rows: usize,
    pub frames: Vec<ClothFrameSnapshot>,
}

#[derive(Debug, Clone, Copy)]
struct ClothConstraint {
    i: usize,
    j: usize,
    rest_len: f32,
    compliance_scale: f32,
}

struct DihedralBendConstraint {
    p0: usize,
    p1: usize,
    p2: usize,
    p3: usize,
    rest_angle: f32,
}

fn check_vec3(v: [f32; 3], label: &str) -> Result<(), String> {
    if !v.iter().all(|x| x.is_finite()) {
        return Err(format!("[PERIKSA] non-finite vec3 in cloth {}", label));
    }
    Ok(())
}

/// Validates cloth mesh simulation specification against invalid bounds or NaN/Inf.
pub fn validate_cloth_spec(spec: &ClothMeshSpec, capsules: &[CapsuleCollider]) -> Result<(), String> {
    if spec.cols < 2 || spec.rows < 2 {
        return Err("[PERIKSA] cloth mesh requires cols >= 2 and rows >= 2".to_string());
    }
    let total = spec.cols.saturating_mul(spec.rows);
    if total > MAX_CLOTH_PARTICLES {
        return Err(format!(
            "[PERIKSA] cloth particle count {} exceeds MAX_CLOTH_PARTICLES {}",
            total, MAX_CLOTH_PARTICLES
        ));
    }
    if !spec.spacing_m.is_finite() || spec.spacing_m <= 0.002 || spec.spacing_m > 5.0 {
        return Err(format!("[PERIKSA] invalid cloth spacing_m {}", spec.spacing_m));
    }
    if !spec.gravity_y.is_finite()
        || !spec.wind_gust_hz.is_finite()
        || !spec.damping.is_finite()
        || !(0.0..=0.95).contains(&spec.damping)
        || !spec.stiffness.is_finite()
        || !(0.05..=1.0).contains(&spec.stiffness)
        || !spec.fixed_dt.is_finite()
        || spec.fixed_dt <= 1e-5
        || spec.fixed_dt > 0.05
        || !spec.thickness_m.is_finite()
        || spec.thickness_m < 0.0
        || !spec.self_collision_radius.is_finite()
        || spec.self_collision_radius < 0.0
    {
        return Err("[PERIKSA] invalid scalar parameter in ClothMeshSpec".to_string());
    }
    if !spec.friction.is_finite() || spec.friction < 0.0 || spec.friction > 5.0 {
        return Err(format!(
            "[PERIKSA] cloth friction {} must be finite within [0.0, 5.0]",
            spec.friction
        ));
    }
    if spec.substeps == 0 || spec.substeps > 32 || spec.iterations == 0 || spec.iterations > 64 {
        return Err("[PERIKSA] cloth substeps/iterations out of valid bounds".to_string());
    }
    if let Some(alpha) = spec.xpbd_compliance {
        if !alpha.is_finite() || alpha < 0.0 || alpha > 10.0 {
            return Err(format!(
                "[PERIKSA] cloth xpbd_compliance {} must be finite within [0.0, 10.0]",
                alpha
            ));
        }
    }
    check_vec3(spec.origin, "origin")?;
    check_vec3(spec.wind_accel, "wind_accel")?;
    check_vec3(spec.wind_gust_amp, "wind_gust_amp")?;
    for &pin in &spec.pinned_indices {
        if pin >= total {
            return Err(format!(
                "[PERIKSA] cloth pinned index {} >= particle count {}",
                pin, total
            ));
        }
    }
    if !spec.particle_masses.is_empty() {
        if spec.particle_masses.len() != total {
            return Err(format!(
                "[PERIKSA] cloth particle_masses len {} != particle count {}",
                spec.particle_masses.len(),
                total
            ));
        }
        for (idx, &m) in spec.particle_masses.iter().enumerate() {
            if !m.is_finite() || m <= 1e-4 {
                return Err(format!(
                    "[PERIKSA] cloth particle_masses[{}] ({}) must be finite > 1e-4",
                    idx, m
                ));
            }
        }
    }
    if !spec.pin_weights.is_empty() {
        if spec.pin_weights.len() != total {
            return Err(format!(
                "[PERIKSA] cloth pin_weights len {} != particle count {}",
                spec.pin_weights.len(),
                total
            ));
        }
        for (idx, &w) in spec.pin_weights.iter().enumerate() {
            if !w.is_finite() || !(0.0..=1.0).contains(&w) {
                return Err(format!(
                    "[PERIKSA] cloth pin_weights[{}] ({}) must be finite in [0, 1]",
                    idx, w
                ));
            }
        }
    }
    if let Some(bc) = spec.bend_compliance {
        if !bc.is_finite() || !(0.0..=10.0).contains(&bc) {
            return Err(format!(
                "[PERIKSA] cloth bend_compliance {} must be finite in [0.0, 10.0]",
                bc
            ));
        }
    }
    for (idx, cap) in capsules.iter().enumerate() {
        check_vec3(cap.a, &format!("capsule[{}].a", idx))?;
        check_vec3(cap.b, &format!("capsule[{}].b", idx))?;
        if !cap.radius.is_finite() || cap.radius <= 0.0 {
            return Err(format!(
                "[PERIKSA] capsule[{}] radius {} must be > 0",
                idx, cap.radius
            ));
        }
    }
    Ok(())
}

/// Stateful deterministic cloth mesh solver.
pub struct ClothMeshSim {
    spec: ClothMeshSpec,
    pos: Vec<Vec3>,
    prev_pos: Vec<Vec3>,
    pinned: Vec<bool>,
    inv_mass: Vec<f32>,
    constraints: Vec<ClothConstraint>,
    lambdas: Vec<f32>,
    bend_constraints: Vec<DihedralBendConstraint>,
    bend_lambdas: Vec<f32>,
    adjacent: Vec<BTreeSet<usize>>,
    triangle_indices: Vec<u32>,
    capsules: Vec<CapsuleCollider>,
    sim_colliders: Vec<SimColliderProxy>,
    floor_y: Option<f32>,
    sim_time_sec: f32,
    is_grid: bool,
}

impl ClothMeshSim {
    pub fn new(
        spec: ClothMeshSpec,
        capsules: Vec<CapsuleCollider>,
        floor_y: Option<f32>,
    ) -> Result<Self, String> {
        validate_cloth_spec(&spec, &capsules)?;
        if let Some(fy) = floor_y {
            if !fy.is_finite() {
                return Err("[PERIKSA] non-finite cloth floor_y".to_string());
            }
        }

        let total = spec.cols * spec.rows;
        let origin = Vec3::from_array(spec.origin);
        let mut pos = Vec::with_capacity(total);
        for r in 0..spec.rows {
            for c in 0..spec.cols {
                // Initially extend cloth along +X (cols) and +Z (rows) slightly tilted/horizontal
                // so gravity drapes it cleanly when top edge (`row == 0`) is pinned.
                pos.push(origin + Vec3::new(c as f32 * spec.spacing_m, 0.0, r as f32 * spec.spacing_m));
            }
        }
        let prev_pos = pos.clone();

        let pin_set: BTreeSet<usize> = spec.pinned_indices.iter().copied().collect();
        let mut pinned = Vec::with_capacity(total);
        let mut inv_mass = Vec::with_capacity(total);
        for i in 0..total {
            let mass = if spec.particle_masses.is_empty() {
                1.0
            } else {
                spec.particle_masses[i].max(1e-4)
            };
            let pin_w = if !spec.pin_weights.is_empty() {
                spec.pin_weights[i].clamp(0.0, 1.0)
            } else if pin_set.contains(&i) {
                1.0
            } else {
                0.0
            };
            pinned.push(pin_w >= 0.999);
            inv_mass.push(if pin_w >= 0.999 {
                0.0
            } else {
                (1.0 - pin_w) / mass
            });
        }

        let mut constraints = Vec::new();
        let idx = |c: usize, r: usize| r * spec.cols + c;
        let diag_len = spec.spacing_m * std::f32::consts::SQRT_2;

        for r in 0..spec.rows {
            for c in 0..spec.cols {
                let i = idx(c, r);
                if c + 1 < spec.cols {
                    constraints.push(ClothConstraint {
                        i,
                        j: idx(c + 1, r),
                        rest_len: spec.spacing_m,
                        compliance_scale: 1.0,
                    });
                }
                if r + 1 < spec.rows {
                    constraints.push(ClothConstraint {
                        i,
                        j: idx(c, r + 1),
                        rest_len: spec.spacing_m,
                        compliance_scale: 1.0,
                    });
                }
                if c + 1 < spec.cols && r + 1 < spec.rows {
                    constraints.push(ClothConstraint {
                        i,
                        j: idx(c + 1, r + 1),
                        rest_len: diag_len,
                        compliance_scale: 0.75,
                    });
                }
                if c > 0 && r + 1 < spec.rows {
                    constraints.push(ClothConstraint {
                        i,
                        j: idx(c - 1, r + 1),
                        rest_len: diag_len,
                        compliance_scale: 0.75,
                    });
                }
                if c + 2 < spec.cols {
                    constraints.push(ClothConstraint {
                        i,
                        j: idx(c + 2, r),
                        rest_len: spec.spacing_m * 2.0,
                        compliance_scale: 0.45,
                    });
                }
                if r + 2 < spec.rows {
                    constraints.push(ClothConstraint {
                        i,
                        j: idx(c, r + 2),
                        rest_len: spec.spacing_m * 2.0,
                        compliance_scale: 0.45,
                    });
                }
            }
        }

        let mut triangle_indices = Vec::with_capacity((spec.cols - 1) * (spec.rows - 1) * 6);
        for r in 0..(spec.rows - 1) {
            for c in 0..(spec.cols - 1) {
                let i00 = idx(c, r) as u32;
                let i10 = idx(c + 1, r) as u32;
                let i01 = idx(c, r + 1) as u32;
                let i11 = idx(c + 1, r + 1) as u32;
                triangle_indices.extend_from_slice(&[i00, i10, i01, i10, i11, i01]);
            }
        }
        let (bend_constraints, adjacent) = if spec.enable_dihedral_bend {
            build_dihedral_and_adjacency(&pos, &triangle_indices)
        } else {
            (Vec::new(), Vec::new())
        };
        let constraint_count = constraints.len();
        let bend_count = bend_constraints.len();
        Ok(Self {
            spec,
            pos,
            prev_pos,
            pinned,
            inv_mass,
            constraints,
            lambdas: vec![0.0; constraint_count],
            bend_constraints,
            bend_lambdas: vec![0.0; bend_count],
            adjacent,
            triangle_indices,
            capsules,
            sim_colliders: Vec::new(),
            floor_y,
            sim_time_sec: 0.0,
            is_grid: true,
        })
    }

    /// Constructs a cloth simulation over an arbitrary triangle mesh topology.
    pub fn from_triangle_mesh(
        positions: Vec<[f32; 3]>,
        indices: &[u32],
        spec: ClothMeshSpec,
        capsules: Vec<CapsuleCollider>,
        floor_y: Option<f32>,
    ) -> Result<Self, String> {
        let total = positions.len();
        if total < 3 || total > MAX_CLOTH_PARTICLES {
            return Err(format!(
                "[PERIKSA] arbitrary cloth mesh vertex count {} must be in [3, {}]",
                total, MAX_CLOTH_PARTICLES
            ));
        }
        if indices.len() < 3 || indices.len() % 3 != 0 {
            return Err("[PERIKSA] arbitrary cloth mesh indices must be non-empty multiple of 3".to_string());
        }
        for (i, p) in positions.iter().enumerate() {
            check_vec3(*p, &format!("mesh.pos[{}]", i))?;
        }
        for &idx in indices {
            if idx as usize >= total {
                return Err(format!(
                    "[PERIKSA] arbitrary cloth triangle index {} >= vertex count {}",
                    idx, total
                ));
            }
        }
        if !spec.particle_masses.is_empty() && spec.particle_masses.len() != total {
            return Err("[PERIKSA] cloth particle_masses length mismatch for arbitrary mesh".to_string());
        }
        if !spec.pin_weights.is_empty() && spec.pin_weights.len() != total {
            return Err("[PERIKSA] cloth pin_weights length mismatch for arbitrary mesh".to_string());
        }
        for &pin in &spec.pinned_indices {
            if pin >= total {
                return Err(format!(
                    "[PERIKSA] cloth pinned index {} >= vertex count {}",
                    pin, total
                ));
            }
        }
        if let Some(fy) = floor_y {
            if !fy.is_finite() {
                return Err("[PERIKSA] non-finite cloth floor_y".to_string());
            }
        }

        let pos: Vec<Vec3> = positions.iter().map(|p| Vec3::from_array(*p)).collect();
        let prev_pos = pos.clone();
        let pin_set: BTreeSet<usize> = spec.pinned_indices.iter().copied().collect();
        let mut pinned = Vec::with_capacity(total);
        let mut inv_mass = Vec::with_capacity(total);
        for i in 0..total {
            let mass = if spec.particle_masses.is_empty() {
                1.0
            } else {
                spec.particle_masses[i].max(1e-4)
            };
            let pin_w = if !spec.pin_weights.is_empty() {
                spec.pin_weights[i].clamp(0.0, 1.0)
            } else if pin_set.contains(&i) {
                1.0
            } else {
                0.0
            };
            pinned.push(pin_w >= 0.999);
            inv_mass.push(if pin_w >= 0.999 {
                0.0
            } else {
                (1.0 - pin_w) / mass
            });
        }

        let mut edge_set: BTreeSet<(usize, usize)> = BTreeSet::new();
        for tri in indices.chunks_exact(3) {
            let [a, b, c] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
            for (u, v) in [(a, b), (b, c), (c, a)] {
                if u != v {
                    edge_set.insert(if u < v { (u, v) } else { (v, u) });
                }
            }
        }
        let constraints: Vec<ClothConstraint> = edge_set
            .into_iter()
            .filter_map(|(i, j)| {
                let rest_len = pos[i].distance(pos[j]);
                (rest_len > 1e-6).then_some(ClothConstraint {
                    i,
                    j,
                    rest_len,
                    compliance_scale: 1.0,
                })
            })
            .collect();

        let (bend_constraints, adjacent) = build_dihedral_and_adjacency(&pos, indices);
        let bend_constraints = if spec.enable_dihedral_bend {
            bend_constraints
        } else {
            Vec::new()
        };
        let constraint_count = constraints.len();
        let bend_count = bend_constraints.len();
        Ok(Self {
            spec,
            pos,
            prev_pos,
            pinned,
            inv_mass,
            constraints,
            lambdas: vec![0.0; constraint_count],
            bend_constraints,
            bend_lambdas: vec![0.0; bend_count],
            adjacent,
            triangle_indices: indices.to_vec(),
            capsules,
            sim_colliders: Vec::new(),
            floor_y,
            sim_time_sec: 0.0,
            is_grid: false,
        })
    }

    pub fn set_colliders(&mut self, colliders: Vec<SimColliderProxy>) {
        self.sim_colliders = colliders;
    }

    pub fn set_capsules(&mut self, capsules: Vec<CapsuleCollider>) {
        self.capsules = capsules;
    }

    pub fn reset_velocities(&mut self) {
        self.prev_pos.copy_from_slice(&self.pos);
    }

    pub fn set_pinned_targets(&mut self, targets: &[(usize, [f32; 3])]) -> Result<(), String> {
        for &(idx, pos_xyz) in targets {
            if idx >= self.pos.len() {
                return Err(format!(
                    "[PERIKSA] cloth pinned target index {} >= particle count {}",
                    idx,
                    self.pos.len()
                ));
            }
            let p = Vec3::from_array(pos_xyz);
            self.pos[idx] = p;
            self.prev_pos[idx] = p;
            self.pinned[idx] = true;
            self.inv_mass[idx] = 0.0;
        }
        Ok(())
    }

    pub fn inv_masses(&self) -> &[f32] {
        &self.inv_mass
    }

    pub fn triangle_indices(&self) -> &[u32] {
        &self.triangle_indices
    }

    /// Constrains free cloth particles within a `max_radius_m` spherical backstop
    /// centered at skinned reference positions (`particle_idx, anchor_xyz, max_radius_m`).
    pub fn apply_skin_backstop_tether(
        &mut self,
        tethers: &[(usize, [f32; 3], f32)],
    ) -> Result<(), String> {
        for &(idx, anchor, max_radius_m) in tethers {
            if idx >= self.pos.len() {
                return Err(format!(
                    "[PERIKSA] cloth tether index {} >= particle count {}",
                    idx,
                    self.pos.len()
                ));
            }
            if !max_radius_m.is_finite() || max_radius_m < 0.0 || anchor.iter().any(|v| !v.is_finite())
            {
                return Err("[PERIKSA] invalid finite parameter in cloth backstop tether".to_string());
            }
            if self.pinned[idx] {
                continue;
            }
            let a = Vec3::from_array(anchor);
            let delta = self.pos[idx] - a;
            let dist = delta.length();
            if dist > max_radius_m && dist > 1e-6 {
                self.pos[idx] = a + (delta / dist) * max_radius_m;
            }
        }
        Ok(())
    }

    pub fn vertices(&self) -> Vec<[f32; 3]> {
        self.pos.iter().map(|p| p.to_array()).collect()
    }

    pub fn step(&mut self, dt_sec: f32) {
        let sub_dt = dt_sec / self.spec.substeps as f32;
        let sub_dt2 = sub_dt * sub_dt;
        let damp = if self.spec.xpbd_compliance.is_some() {
            (1.0 - self.spec.damping).powf(1.0 / self.spec.substeps as f32)
        } else {
            1.0 - self.spec.damping
        };
        let grav = Vec3::new(0.0, self.spec.gravity_y, 0.0);
        let wind_base = Vec3::from_array(self.spec.wind_accel);
        let gust_amp = Vec3::from_array(self.spec.wind_gust_amp);
        let thick = self.spec.thickness_m;

        let friction = self.spec.friction;
        let g_abs = self.spec.gravity_y.abs();
        let apply_coulomb = |p: Vec3, prev_p: Vec3, n: Vec3| -> (Vec3, Vec3) {
            let dp = p - prev_p;
            let dp_n = dp.dot(n);
            let dp_t = dp - n * dp_n;
            let t_len = dp_t.length();
            if t_len <= 1e-8 {
                return (p, prev_p);
            }
            let dp_max = friction * g_abs * sub_dt * sub_dt;
            if t_len <= dp_max {
                let p_new = p - dp_t;
                (p_new, p_new - n * dp_n)
            } else {
                let p_new = p - dp_t * (dp_max / t_len);
                (p_new, prev_p)
            }
        };

        let project_colliders = |pos: &mut [Vec3],
                                 prev_pos: &mut [Vec3],
                                 pinned: &[bool],
                                 capsules: &[CapsuleCollider],
                                 sim_colliders: &[SimColliderProxy],
                                 floor_y: Option<f32>,
                                 do_friction: bool| {
            for k in 0..pos.len() {
                if pinned[k] {
                    continue;
                }
                let mut p = pos[k];
                let mut prev_p = prev_pos[k];
                for cap in capsules {
                    let a = Vec3::from_array(cap.a);
                    let b = Vec3::from_array(cap.b);
                    let ab = b - a;
                    let ab2 = ab.length_squared();
                    let t = if ab2 > 1e-8 {
                        ((p - a).dot(ab) / ab2).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let closest = a + ab * t;
                    let diff = p - closest;
                    let d = diff.length();
                    let min_r = cap.radius + thick;
                    let eps = if do_friction && friction > 0.0 { 1e-5 } else { 0.0 };
                    if d < min_r + eps {
                        let normal = if d > 1e-6 { diff / d } else { Vec3::Y };
                        if d < min_r {
                            p = closest + normal * min_r;
                        }
                        if do_friction && friction > 0.0 {
                            (p, prev_p) = apply_coulomb(p, prev_p, normal);
                        }
                    }
                }
                for proxy in sim_colliders {
                    (p, prev_p) = proxy.project_point(p, prev_p, thick);
                }
                if let Some(fy) = floor_y {
                    let eps = if do_friction && friction > 0.0 { 1e-5 } else { 0.0 };
                    if p.y < fy + thick + eps {
                        if p.y < fy + thick {
                            p.y = fy + thick;
                        }
                        if do_friction && friction > 0.0 {
                            (p, prev_p) = apply_coulomb(p, prev_p, Vec3::Y);
                        }
                    }
                }
                pos[k] = p;
                prev_pos[k] = prev_p;
            }
        };

        for _ in 0..self.spec.substeps {
            self.sim_time_sec += sub_dt;
            let gust = (self.sim_time_sec * self.spec.wind_gust_hz * std::f32::consts::TAU).sin();
            let total_acc = grav + wind_base + gust_amp * gust;

            for k in 0..self.pos.len() {
                if self.pinned[k] {
                    continue;
                }
                let cur = self.pos[k];
                let vel = (cur - self.prev_pos[k]) * damp;
                self.prev_pos[k] = cur;
                self.pos[k] = cur + vel + total_acc * sub_dt2;
            }

            // Gauss-Seidel PBD / time-step invariant XPBD constraint solver + collider projection
            if self.spec.xpbd_compliance.is_some() {
                self.lambdas.fill(0.0);
            }
            if !self.bend_lambdas.is_empty() {
                self.bend_lambdas.fill(0.0);
            }
            for _ in 0..self.spec.iterations {
                for (c_idx, c) in self.constraints.iter().enumerate() {
                    let p0 = self.pos[c.i];
                    let p1 = self.pos[c.j];
                    let w0 = self.inv_mass[c.i];
                    let w1 = self.inv_mass[c.j];
                    if w0 + w1 <= 1e-9 {
                        continue;
                    }
                    let delta = p1 - p0;
                    let dist = delta.length();
                    if dist < 1e-6 {
                        continue;
                    }
                    if let Some(base_alpha) = self.spec.xpbd_compliance {
                        let alpha = base_alpha / c.compliance_scale.max(0.05);
                        let alpha_tilde = alpha / sub_dt2.max(1e-8);
                        let c_err = dist - c.rest_len;
                        let denom = w0 + w1 + alpha_tilde;
                        if denom > 1e-9 {
                            let dlambda = (-c_err - alpha_tilde * self.lambdas[c_idx]) / denom;
                            self.lambdas[c_idx] += dlambda;
                            let dir = delta / dist;
                            if w0 > 0.0 {
                                self.pos[c.i] = p0 - dir * (w0 * dlambda);
                            }
                            if w1 > 0.0 {
                                self.pos[c.j] = p1 + dir * (w1 * dlambda);
                            }
                        }
                    } else {
                        let w = (self.spec.stiffness * c.compliance_scale).clamp(0.01, 1.0);
                        let corr = delta * (((dist - c.rest_len) / dist) * w);
                        let w_sum = w0 + w1;
                        if w0 > 0.0 {
                            self.pos[c.i] = p0 + corr * (w0 / w_sum);
                        }
                        if w1 > 0.0 {
                            self.pos[c.j] = p1 - corr * (w1 / w_sum);
                        }
                    }
                }
                if !self.bend_constraints.is_empty() {
                    let bend_alpha = self.spec.bend_compliance.unwrap_or(0.01);
                    let alpha_tilde = bend_alpha / sub_dt2.max(1e-8);
                    solve_dihedral_bending(
                        &mut self.pos,
                        &self.inv_mass,
                        &self.bend_constraints,
                        &mut self.bend_lambdas,
                        alpha_tilde,
                    );
                }
                project_colliders(
                    &mut self.pos,
                    &mut self.prev_pos,
                    &self.pinned,
                    &self.capsules,
                    &self.sim_colliders,
                    self.floor_y,
                    false,
                );
            }

            // Optional spatial-hashed deterministic particle self-collision separation
            if self.spec.enable_self_collision && self.spec.self_collision_radius > 1e-5 {
                let min_d = self.spec.self_collision_radius;
                let cell_size = min_d.max(1e-3);
                let mut grid: BTreeMap<(i32, i32, i32), Vec<usize>> = BTreeMap::new();
                for (i, p) in self.pos.iter().enumerate() {
                    let key = (
                        (p.x / cell_size).floor() as i32,
                        (p.y / cell_size).floor() as i32,
                        (p.z / cell_size).floor() as i32,
                    );
                    grid.entry(key).or_default().push(i);
                }

                for i in 0..self.pos.len() {
                    let pi = self.pos[i];
                    let cx = (pi.x / cell_size).floor() as i32;
                    let cy = (pi.y / cell_size).floor() as i32;
                    let cz = (pi.z / cell_size).floor() as i32;
                    for dz in -1..=1 {
                        for dy in -1..=1 {
                            for dx in -1..=1 {
                                let Some(bucket) = grid.get(&(cx + dx, cy + dy, cz + dz)) else {
                                    continue;
                                };
                                for &j in bucket {
                                    if j <= i {
                                        continue;
                                    }
                                    if self.is_grid {
                                        let ci = i % self.spec.cols;
                                        let ri = i / self.spec.cols;
                                        let cj = j % self.spec.cols;
                                        let rj = j / self.spec.cols;
                                        if ci.abs_diff(cj) <= 1 && ri.abs_diff(rj) <= 1 {
                                            continue;
                                        }
                                    } else if self.adjacent.get(i).is_some_and(|adj| adj.contains(&j)) {
                                        continue;
                                    }
                                    let delta = self.pos[j] - self.pos[i];
                                    let dist = delta.length();
                                    if dist < min_d && dist > 1e-6 {
                                        let w0 = self.inv_mass[i];
                                        let w1 = self.inv_mass[j];
                                        let w_sum = w0 + w1;
                                        if w_sum > 1e-9 {
                                            let push = delta * ((min_d - dist) / dist);
                                            if w0 > 0.0 {
                                                self.pos[i] -= push * (w0 / w_sum);
                                            }
                                            if w1 > 0.0 {
                                                self.pos[j] += push * (w1 / w_sum);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if friction > 0.0 || (self.spec.enable_self_collision && self.spec.self_collision_radius > 1e-5) {
                project_colliders(
                    &mut self.pos,
                    &mut self.prev_pos,
                    &self.pinned,
                    &self.capsules,
                    &self.sim_colliders,
                    self.floor_y,
                    true,
                );
            }
        }
    }
}

fn build_dihedral_and_adjacency(
    pos: &[Vec3],
    indices: &[u32],
) -> (Vec<DihedralBendConstraint>, Vec<BTreeSet<usize>>) {
    let mut adj = vec![BTreeSet::new(); pos.len()];
    let mut edge_tris: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for tri in indices.chunks_exact(3) {
        let [a, b, c] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
        for (u, v, opp) in [(a, b, c), (b, c, a), (c, a, b)] {
            adj[u].insert(v);
            adj[v].insert(u);
            let key = if u < v { (u, v) } else { (v, u) };
            edge_tris.entry(key).or_default().push(opp);
        }
    }
    let mut bends = Vec::new();
    for ((p0, p1), opps) in edge_tris {
        if opps.len() == 2 && opps[0] != opps[1] {
            let (p2, p3) = (opps[0], opps[1]);
            let e = pos[p1] - pos[p0];
            let a1 = e.cross(pos[p2] - pos[p0]);
            let a2 = (pos[p3] - pos[p0]).cross(e);
            if a1.length_squared() > 1e-10 && a2.length_squared() > 1e-10 {
                let d = a1.normalize().dot(a2.normalize()).clamp(-1.0, 1.0);
                bends.push(DihedralBendConstraint {
                    p0,
                    p1,
                    p2,
                    p3,
                    rest_angle: d.acos(),
                });
            }
        }
    }
    (bends, adj)
}

fn solve_dihedral_bending(
    pos: &mut [Vec3],
    inv_mass: &[f32],
    bends: &[DihedralBendConstraint],
    lambdas: &mut [f32],
    alpha_tilde: f32,
) {
    for (idx, b) in bends.iter().enumerate() {
        let w0 = inv_mass[b.p0];
        let w1 = inv_mass[b.p1];
        let w2 = inv_mass[b.p2];
        let w3 = inv_mass[b.p3];
        if w0 + w1 + w2 + w3 <= 1e-9 {
            continue;
        }
        let p0 = pos[b.p0];
        let p1 = pos[b.p1] - p0;
        let p2 = pos[b.p2] - p0;
        let p3 = pos[b.p3] - p0;

        let a1 = p1.cross(p2);
        let a2 = p3.cross(p1);
        let l1 = a1.length();
        let l2 = a2.length();
        if l1 < 1e-6 || l2 < 1e-6 {
            continue;
        }
        let n1 = a1 / l1;
        let n2 = a2 / l2;
        let d = n1.dot(n2).clamp(-0.9995, 0.9995);
        let c_err = d.acos() - b.rest_angle;
        let sin_phi = (1.0 - d * d).max(1e-4).sqrt();

        let dn1 = (n2 - n1 * d) / l1;
        let dn2 = (n1 - n2 * d) / l2;
        let q2 = dn1.cross(p1) / -sin_phi;
        let q3 = p1.cross(dn2) / -sin_phi;
        let q1 = (p2.cross(dn1) + dn2.cross(p3)) / -sin_phi;
        let q0 = -(q1 + q2 + q3);

        let denom = w0 * q0.length_squared()
            + w1 * q1.length_squared()
            + w2 * q2.length_squared()
            + w3 * q3.length_squared()
            + alpha_tilde;
        if denom > 1e-9 {
            let dlambda = (-c_err - alpha_tilde * lambdas[idx]) / denom;
            lambdas[idx] += dlambda;
            if w0 > 0.0 {
                pos[b.p0] += q0 * (w0 * dlambda);
            }
            if w1 > 0.0 {
                pos[b.p1] += q1 * (w1 * dlambda);
            }
            if w2 > 0.0 {
                pos[b.p2] += q2 * (w2 * dlambda);
            }
            if w3 > 0.0 {
                pos[b.p3] += q3 * (w3 * dlambda);
            }
        }
    }
}

/// Runs a deterministic fixed-timestep cloth mesh simulation and records keyframes at `sample_fps`.
pub fn simulate_cloth_mesh(
    spec: &ClothMeshSpec,
    capsules: &[CapsuleCollider],
    floor_y: Option<f32>,
    duration_sec: f32,
    sample_fps: f32,
) -> Result<ClothBakeResult, String> {
    if !duration_sec.is_finite() || duration_sec <= 0.0 || duration_sec > 60.0 {
        return Err(format!("[PERIKSA] invalid cloth duration_sec {}", duration_sec));
    }
    if !sample_fps.is_finite() || !(1.0..=120.0).contains(&sample_fps) {
        return Err(format!("[PERIKSA] invalid cloth sample_fps {}", sample_fps));
    }

    let mut sim = ClothMeshSim::new(spec.clone(), capsules.to_vec(), floor_y)?;
    let dt = spec.fixed_dt;
    let total_steps = ((duration_sec / dt).ceil() as usize).max(1);
    let sample_interval = (1.0 / (sample_fps * dt)).round().max(1.0) as usize;

    let mut frames = Vec::new();
    frames.push(ClothFrameSnapshot {
        time_sec: 0.0,
        vertices: sim.vertices(),
    });

    for step_idx in 0..total_steps {
        sim.step(dt);
        let done = step_idx + 1;
        if done % sample_interval == 0 || done == total_steps {
            frames.push(ClothFrameSnapshot {
                time_sec: done as f32 * dt,
                vertices: sim.vertices(),
            });
        }
    }

    Ok(ClothBakeResult {
        cols: spec.cols,
        rows: spec.rows,
        frames,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloth_drapes_under_gravity_and_respects_pinned_top_edge() {
        let spec = ClothMeshSpec::default();
        let res = simulate_cloth_mesh(&spec, &[], Some(0.0), 0.8, 30.0).expect("cloth drape");
        let last = &res.frames.last().unwrap().vertices;
        // Top row indices 0..8 are pinned at origin.y = 1.5
        for c in 0..spec.cols {
            assert!((last[c][1] - 1.5).abs() < 1e-5, "pinned vertex {} moved", c);
        }
        // Bottom row drapes significantly below pinned top row
        let bottom_idx = (spec.rows - 1) * spec.cols;
        assert!(last[bottom_idx][1] < 1.25, "expected cloth to drape downward, got y={}", last[bottom_idx][1]);
    }

    #[test]
    fn cloth_respects_capsule_body_and_floor_collision_without_penetration() {
        let mut spec = ClothMeshSpec::default();
        spec.origin = [-0.25, 1.35, -0.25];
        spec.pinned_indices = vec![0, 7]; // pin only front two corners so center drapes onto capsule
        spec.enable_self_collision = true;
        let cap = CapsuleCollider {
            a: [0.0, 0.7, 0.0],
            b: [0.0, 1.0, 0.0],
            radius: 0.22,
        };
        let floor_y = 0.0f32;
        let res = simulate_cloth_mesh(&spec, std::slice::from_ref(&cap), Some(floor_y), 1.0, 30.0)
            .expect("cloth with collision");

        for f in &res.frames {
            for (idx, v) in f.vertices.iter().enumerate() {
                assert!(v.iter().all(|x| x.is_finite()), "NaN/Inf in vertex {}", idx);
                if !spec.pinned_indices.contains(&idx) {
                    assert!(v[1] >= floor_y + spec.thickness_m - 1e-4, "floor penetration at v[{}]: {:?}", idx, v);
                    let p = Vec3::from_array(*v);
                    let a = Vec3::from_array(cap.a);
                    let b = Vec3::from_array(cap.b);
                    let ab = b - a;
                    let t = ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0);
                    let d = (p - (a + ab * t)).length();
                    assert!(
                        d >= cap.radius + spec.thickness_m - 1e-3,
                        "capsule penetration at v[{}]: d={} < {}",
                        idx,
                        d,
                        cap.radius + spec.thickness_m
                    );
                }
            }
        }
    }

    #[test]
    fn cloth_wind_is_deterministic_and_rejects_invalid_params_with_periksa() {
        let mut spec = ClothMeshSpec::default();
        spec.wind_accel = [2.5, 0.0, 1.0];
        spec.wind_gust_amp = [0.8, 0.0, 0.4];
        spec.enable_self_collision = true;

        let a = simulate_cloth_mesh(&spec, &[], Some(0.0), 0.6, 30.0).expect("run A");
        let b = simulate_cloth_mesh(&spec, &[], Some(0.0), 0.6, 30.0).expect("run B");
        assert_eq!(serde_json::to_vec(&a).unwrap(), serde_json::to_vec(&b).unwrap());

        let mut bad = spec;
        bad.cols = 1;
        let err = validate_cloth_spec(&bad, &[]).expect_err("cols=1 must fail");
        assert!(err.contains("[PERIKSA]"));
    }

    #[test]
    fn xpbd_compliance_mode_is_stable_across_substeps_and_supports_backstop_tether() {
        let mut spec_a = ClothMeshSpec::default();
        spec_a.xpbd_compliance = Some(1e-6);
        spec_a.substeps = 2;
        let mut spec_b = spec_a.clone();
        spec_b.substeps = 8;

        let res_a = simulate_cloth_mesh(&spec_a, &[], Some(0.0), 0.5, 30.0).expect("xpbd 2 substeps");
        let res_b = simulate_cloth_mesh(&spec_b, &[], Some(0.0), 0.5, 30.0).expect("xpbd 8 substeps");
        let ya = res_a.frames.last().unwrap().vertices.last().unwrap()[1];
        let yb = res_b.frames.last().unwrap().vertices.last().unwrap()[1];
        assert!(ya.is_finite() && yb.is_finite());
        assert!((ya - yb).abs() < 0.08, "XPBD drape should stay close across substeps: {ya} vs {yb}");

        let mut sim = ClothMeshSim::new(spec_a, vec![], Some(0.0)).unwrap();
        for _ in 0..10 {
            sim.step(1.0 / 60.0);
        }
        let target_idx = sim.vertices().len() - 1;
        let anchor = [0.5, 1.4, 0.2];
        sim.apply_skin_backstop_tether(&[(target_idx, anchor, 0.05)])
            .expect("valid tether");
        let clamped = Vec3::from_array(sim.vertices()[target_idx]);
        assert!((clamped - Vec3::from_array(anchor)).length() <= 0.0501);
    }

    #[test]
    fn per_particle_mass_and_weighted_pin_affect_xpbd_drape() {
        let mut spec = ClothMeshSpec::default();
        spec.cols = 3;
        spec.rows = 3;
        spec.spacing_m = 0.2;
        spec.xpbd_compliance = Some(1e-5);
        spec.pinned_indices = vec![0, 2];
        spec.pin_weights = vec![1.0, 0.5, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        spec.particle_masses = vec![1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.2, 1.0, 5.0];

        let mut sim = ClothMeshSim::new(spec, vec![], Some(0.0)).expect("weighted cloth");
        assert!((sim.inv_masses()[1] - 0.5).abs() < 1e-5);
        assert!((sim.inv_masses()[6] - 5.0).abs() < 1e-5);
        assert!((sim.inv_masses()[8] - 0.2).abs() < 1e-5);

        for _ in 0..30 {
            sim.step(1.0 / 60.0);
        }
        let v = sim.vertices();
        assert!((v[0][1] - 1.5).abs() < 1e-5);
        assert!(v[1][1] < 1.5 && v[1][1] > v[4][1], "half-pinned center should sag less than free center");
        assert!(v[8][1] < v[6][1], "heavier bottom corner (5kg) should hang lower than light corner (0.2kg)");
    }

    #[test]
    fn arbitrary_triangle_mesh_supports_dihedral_bending_and_self_collision() {
        let positions = vec![
            [0.0, 1.5, 0.0],
            [0.4, 1.5, 0.0],
            [0.2, 1.5, 0.35],
            [0.2, 1.5, -0.35],
        ];
        let indices = vec![0, 1, 2, 1, 0, 3];
        let mut stiff_spec = ClothMeshSpec::default();
        stiff_spec.pinned_indices = vec![0, 1];
        stiff_spec.xpbd_compliance = Some(1e-5);
        stiff_spec.enable_dihedral_bend = true;
        stiff_spec.bend_compliance = Some(1e-4);
        stiff_spec.enable_self_collision = true;

        let mut soft_spec = stiff_spec.clone();
        soft_spec.bend_compliance = Some(2.0);

        let mut stiff = ClothMeshSim::from_triangle_mesh(positions.clone(), &indices, stiff_spec, vec![], Some(0.0))
            .expect("stiff tri cloth");
        let mut soft = ClothMeshSim::from_triangle_mesh(positions, &indices, soft_spec, vec![], Some(0.0))
            .expect("soft tri cloth");

        for _ in 0..25 {
            stiff.step(1.0 / 60.0);
            soft.step(1.0 / 60.0);
        }
        // Stiff dihedral bending keeps wing tips higher (closer to flat rest dihedral angle)
        assert!(
            stiff.vertices()[2][1] > soft.vertices()[2][1],
            "stiff dihedral bend ({}) should resist droop more than soft ({})",
            stiff.vertices()[2][1],
            soft.vertices()[2][1]
        );
    }

    #[test]
    fn cloth_projects_against_sim_collider_proxy_sphere() {
        let mut spec = ClothMeshSpec::default();
        spec.origin = [-0.4, 1.5, -0.4];
        spec.pinned_indices = vec![0, 7];
        let mut sim = ClothMeshSim::new(spec.clone(), vec![], Some(0.0)).expect("cloth");
        let center = [0.0, 1.0, 0.0];
        let radius = 0.3;
        sim.set_colliders(vec![SimColliderProxy {
            id: "rb_sphere".to_string(),
            kind: crate::sim_core::SimColliderKind::Sphere { center, radius },
            friction: 0.4,
            restitution: 0.1,
        }]);
        for _ in 0..60 {
            sim.step(1.0 / 60.0);
        }
        for (i, p) in sim.vertices().iter().enumerate() {
            if !spec.pinned_indices.contains(&i) {
                let d = Vec3::from_array(*p).distance(Vec3::from_array(center));
                assert!(d >= radius + spec.thickness_m - 1e-3, "v[{i}] penetrated sphere: {d}");
            }
        }
    }
}
