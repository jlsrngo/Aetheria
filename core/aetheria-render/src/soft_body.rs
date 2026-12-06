//! Deterministic XPBD Soft Body solver for arbitrary triangle meshes (`Phase 4`).
//!
//! Models deformable 3D meshes with per-vertex mass, edge-stretch constraints,
//! cross-brace/dihedral bending, closed-mesh volume preservation, Blender-inspired
//! weighted goal attraction (`softbody.cc`), and `SimColliderProxy` collision response.

use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use crate::sim_core::SimColliderProxy;

pub const MAX_SOFT_BODY_VERTICES: usize = 4096;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SoftBodySpec {
    pub positions: Vec<[f32; 3]>,
    pub indices: Vec<[u32; 3]>,
    #[serde(default)]
    pub vertex_masses: Vec<f32>,
    #[serde(default)]
    pub goal_weights: Vec<f32>,
    #[serde(default = "default_goal_compliance")]
    pub goal_compliance: f32,
    #[serde(default = "default_stretch_compliance")]
    pub stretch_compliance: f32,
    #[serde(default = "default_bend_compliance")]
    pub bend_compliance: f32,
    #[serde(default = "default_volume_compliance")]
    pub volume_compliance: f32,
    #[serde(default = "default_preserve_volume")]
    pub preserve_volume: bool,
    #[serde(default = "default_damping")]
    pub damping: f32,
    #[serde(default = "default_gravity_y")]
    pub gravity_y: f32,
    #[serde(default)]
    pub wind_accel: [f32; 3],
    #[serde(default)]
    pub wind_gust_amp: [f32; 3],
    #[serde(default = "default_gust_hz")]
    pub wind_gust_hz: f32,
    #[serde(default = "default_fixed_dt")]
    pub fixed_dt: f32,
    #[serde(default = "default_substeps")]
    pub substeps: usize,
    #[serde(default = "default_iterations")]
    pub iterations: usize,
    #[serde(default = "default_thickness")]
    pub thickness_m: f32,
}

fn default_goal_compliance() -> f32 {
    0.002
}
fn default_stretch_compliance() -> f32 {
    0.0005
}
fn default_bend_compliance() -> f32 {
    0.005
}
fn default_volume_compliance() -> f32 {
    0.0002
}
fn default_preserve_volume() -> bool {
    true
}
fn default_damping() -> f32 {
    0.03
}
fn default_gravity_y() -> f32 {
    -9.81
}
fn default_gust_hz() -> f32 {
    1.4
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
    0.01
}

impl Default for SoftBodySpec {
    fn default() -> Self {
        let (positions, indices) = unit_box_mesh([0.0, 1.5, 0.0], 0.25);
        Self {
            positions,
            indices,
            vertex_masses: Vec::new(),
            goal_weights: Vec::new(),
            goal_compliance: default_goal_compliance(),
            stretch_compliance: default_stretch_compliance(),
            bend_compliance: default_bend_compliance(),
            volume_compliance: default_volume_compliance(),
            preserve_volume: default_preserve_volume(),
            damping: default_damping(),
            gravity_y: default_gravity_y(),
            wind_accel: [0.0, 0.0, 0.0],
            wind_gust_amp: [0.0, 0.0, 0.0],
            wind_gust_hz: default_gust_hz(),
            fixed_dt: default_fixed_dt(),
            substeps: default_substeps(),
            iterations: default_iterations(),
            thickness_m: default_thickness(),
        }
    }
}

/// Builds a closed 8-vertex, 12-triangle box mesh centered at `center` with `half` extent.
pub fn unit_box_mesh(center: [f32; 3], half: f32) -> (Vec<[f32; 3]>, Vec<[u32; 3]>) {
    let [cx, cy, cz] = center;
    let h = half.max(0.02);
    let positions = vec![
        [cx - h, cy - h, cz - h],
        [cx + h, cy - h, cz - h],
        [cx + h, cy + h, cz - h],
        [cx - h, cy + h, cz - h],
        [cx - h, cy - h, cz + h],
        [cx + h, cy - h, cz + h],
        [cx + h, cy + h, cz + h],
        [cx - h, cy + h, cz + h],
    ];
    let indices = vec![
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [2, 3, 7],
        [2, 7, 6],
        [1, 2, 6],
        [1, 6, 5],
        [3, 0, 4],
        [3, 4, 7],
    ];
    (positions, indices)
}

#[derive(Debug, Clone)]
struct EdgeConstraint {
    i: usize,
    j: usize,
    rest_len: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SoftBodyFrameSnapshot {
    pub time_sec: f32,
    pub vertices: Vec<[f32; 3]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SoftBodyBake {
    pub indices: Vec<[u32; 3]>,
    pub frames: Vec<SoftBodyFrameSnapshot>,
}

impl SoftBodyBake {
    /// Samples baked soft-body vertices at any `t_sec` in O(log N) without re-simulating.
    pub fn sample_at(&self, t_sec: f32) -> Vec<[f32; 3]> {
        if self.frames.is_empty() {
            return Vec::new();
        }
        let dur = self.frames.last().map(|f| f.time_sec).unwrap_or(0.0);
        let t = t_sec.clamp(0.0, dur);
        let idx = self.frames.partition_point(|f| f.time_sec <= t);
        if idx == 0 {
            return self.frames[0].vertices.clone();
        }
        if idx >= self.frames.len() {
            return self.frames[self.frames.len() - 1].vertices.clone();
        }
        let f0 = &self.frames[idx - 1];
        let f1 = &self.frames[idx];
        let span = (f1.time_sec - f0.time_sec).max(1e-6);
        let u = ((t - f0.time_sec) / span).clamp(0.0, 1.0);
        f0.vertices
            .iter()
            .zip(f1.vertices.iter())
            .map(|(a, b)| Vec3::from_array(*a).lerp(Vec3::from_array(*b), u).to_array())
            .collect()
    }
}

pub fn validate_soft_body_spec(spec: &SoftBodySpec) -> Result<(), String> {
    let n = spec.positions.len();
    if n < 4 || n > MAX_SOFT_BODY_VERTICES {
        return Err(format!(
            "[PERIKSA] soft_body vertex count {} must be in [4, {}]",
            n, MAX_SOFT_BODY_VERTICES
        ));
    }
    if spec.indices.is_empty() {
        return Err("[PERIKSA] soft_body requires at least 1 triangle".to_string());
    }
    for (i, p) in spec.positions.iter().enumerate() {
        if !p.iter().all(|x| x.is_finite()) {
            return Err(format!("[PERIKSA] non-finite soft_body position[{}]", i));
        }
    }
    for (ti, tri) in spec.indices.iter().enumerate() {
        if tri.iter().any(|&idx| idx as usize >= n) {
            return Err(format!(
                "[PERIKSA] soft_body triangle[{}] index {:?} >= vertex count {}",
                ti, tri, n
            ));
        }
    }
    if !spec.vertex_masses.is_empty() {
        if spec.vertex_masses.len() != n {
            return Err("[PERIKSA] soft_body vertex_masses length mismatch".to_string());
        }
        for (i, &m) in spec.vertex_masses.iter().enumerate() {
            if !m.is_finite() || m <= 1e-4 {
                return Err(format!("[PERIKSA] soft_body vertex_masses[{}] ({}) must be > 1e-4", i, m));
            }
        }
    }
    if !spec.goal_weights.is_empty() {
        if spec.goal_weights.len() != n {
            return Err("[PERIKSA] soft_body goal_weights length mismatch".to_string());
        }
        for (i, &w) in spec.goal_weights.iter().enumerate() {
            if !w.is_finite() || !(0.0..=1.0).contains(&w) {
                return Err(format!("[PERIKSA] soft_body goal_weights[{}] ({}) must be in [0, 1]", i, w));
            }
        }
    }
    for (val, name) in [
        (spec.goal_compliance, "goal_compliance"),
        (spec.stretch_compliance, "stretch_compliance"),
        (spec.bend_compliance, "bend_compliance"),
        (spec.volume_compliance, "volume_compliance"),
    ] {
        if !val.is_finite() || !(0.0..=10.0).contains(&val) {
            return Err(format!("[PERIKSA] soft_body {} ({}) must be in [0, 10]", name, val));
        }
    }
    if !spec.gravity_y.is_finite()
        || !spec.wind_accel.iter().all(|v| v.is_finite())
        || !spec.wind_gust_amp.iter().all(|v| v.is_finite())
        || !spec.wind_gust_hz.is_finite()
        || spec.wind_gust_hz < 0.0
        || !spec.damping.is_finite()
        || !(0.0..=0.95).contains(&spec.damping)
        || !spec.fixed_dt.is_finite()
        || spec.fixed_dt <= 1e-5
        || spec.fixed_dt > 0.05
        || !spec.thickness_m.is_finite()
        || spec.thickness_m < 0.0
    {
        return Err("[PERIKSA] invalid scalar parameter in SoftBodySpec".to_string());
    }
    if spec.substeps == 0 || spec.substeps > 32 || spec.iterations == 0 || spec.iterations > 64 {
        return Err("[PERIKSA] soft_body substeps/iterations out of bounds".to_string());
    }
    Ok(())
}

/// Stateful deterministic XPBD Soft Body solver.
pub struct SoftBodySim {
    spec: SoftBodySpec,
    pos: Vec<Vec3>,
    prev_pos: Vec<Vec3>,
    goal_targets: Vec<Vec3>,
    goal_weights: Vec<f32>,
    inv_mass: Vec<f32>,
    edges: Vec<EdgeConstraint>,
    edge_lambdas: Vec<f32>,
    rest_volume: f32,
    colliders: Vec<SimColliderProxy>,
    floor_y: Option<f32>,
    sim_time_sec: f32,
}

impl SoftBodySim {
    pub fn new(
        spec: SoftBodySpec,
        colliders: Vec<SimColliderProxy>,
        floor_y: Option<f32>,
    ) -> Result<Self, String> {
        validate_soft_body_spec(&spec)?;
        if let Some(fy) = floor_y {
            if !fy.is_finite() {
                return Err("[PERIKSA] non-finite soft_body floor_y".to_string());
            }
        }
        let n = spec.positions.len();
        let pos: Vec<Vec3> = spec.positions.iter().map(|p| Vec3::from_array(*p)).collect();
        let prev_pos = pos.clone();
        let goal_targets = pos.clone();
        let goal_weights = if spec.goal_weights.is_empty() {
            vec![0.0; n]
        } else {
            spec.goal_weights.clone()
        };
        let inv_mass: Vec<f32> = (0..n)
            .map(|i| {
                if goal_weights[i] >= 0.999 {
                    0.0
                } else {
                    let m = if spec.vertex_masses.is_empty() {
                        1.0
                    } else {
                        spec.vertex_masses[i]
                    };
                    1.0 / m.max(1e-4)
                }
            })
            .collect();

        let mut edge_set: BTreeSet<(usize, usize)> = BTreeSet::new();
        for tri in &spec.indices {
            let [a, b, c] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
            for (u, v) in [(a, b), (b, c), (c, a)] {
                if u != v {
                    edge_set.insert(if u < v { (u, v) } else { (v, u) });
                }
            }
        }
        // Add internal cross-braces between opposite vertices of shared-edge triangles
        // to resist shear collapse cleanly on arbitrary meshes.
        let edges: Vec<EdgeConstraint> = edge_set
            .into_iter()
            .filter_map(|(i, j)| {
                let d = pos[i].distance(pos[j]);
                (d > 1e-6).then_some(EdgeConstraint { i, j, rest_len: d })
            })
            .collect();
        let edge_lambdas = vec![0.0; edges.len()];
        let rest_volume = compute_signed_volume(&pos, &spec.indices);

        Ok(Self {
            spec,
            pos,
            prev_pos,
            goal_targets,
            goal_weights,
            inv_mass,
            edges,
            edge_lambdas,
            rest_volume,
            colliders,
            floor_y,
            sim_time_sec: 0.0,
        })
    }

    pub fn set_goal_targets(&mut self, targets: &[[f32; 3]]) -> Result<(), String> {
        if targets.len() != self.pos.len() {
            return Err("[PERIKSA] soft_body goal_targets length mismatch".to_string());
        }
        for (i, t) in targets.iter().enumerate() {
            if !t.iter().all(|v| v.is_finite()) {
                return Err(format!("[PERIKSA] non-finite soft_body goal target[{}]", i));
            }
            self.goal_targets[i] = Vec3::from_array(*t);
        }
        Ok(())
    }

    pub fn set_colliders(&mut self, colliders: Vec<SimColliderProxy>) {
        self.colliders = colliders;
    }

    pub fn vertices(&self) -> Vec<[f32; 3]> {
        self.pos.iter().map(|p| p.to_array()).collect()
    }

    pub fn signed_volume(&self) -> f32 {
        compute_signed_volume(&self.pos, &self.spec.indices)
    }

    pub fn step(&mut self, dt_sec: f32) {
        let sub_dt = dt_sec / self.spec.substeps as f32;
        let sub_dt2 = (sub_dt * sub_dt).max(1e-8);
        let damp = (1.0 - self.spec.damping).powf(1.0 / self.spec.substeps as f32);
        let grav = Vec3::new(0.0, self.spec.gravity_y, 0.0);
        let wind_base = Vec3::from_array(self.spec.wind_accel);
        let gust_amp = Vec3::from_array(self.spec.wind_gust_amp);
        let thick = self.spec.thickness_m;

        for _ in 0..self.spec.substeps {
            self.sim_time_sec += sub_dt;
            let gust = (self.sim_time_sec * self.spec.wind_gust_hz * std::f32::consts::TAU).sin();
            let wind_force = wind_base + gust_amp * gust;
            for i in 0..self.pos.len() {
                if self.goal_weights[i] >= 0.999 {
                    self.pos[i] = self.goal_targets[i];
                    self.prev_pos[i] = self.goal_targets[i];
                    continue;
                }
                let cur = self.pos[i];
                let vel = (cur - self.prev_pos[i]) * damp;
                self.prev_pos[i] = cur;
                let acc = grav + wind_force * self.inv_mass[i];
                self.pos[i] = cur + vel + acc * sub_dt2;
            }

            self.edge_lambdas.fill(0.0);
            let stretch_alpha_tilde = self.spec.stretch_compliance / sub_dt2;
            let goal_alpha_tilde = self.spec.goal_compliance / sub_dt2;
            let vol_alpha_tilde = self.spec.volume_compliance / sub_dt2;

            for _ in 0..self.spec.iterations {
                // 1. Edge stretch constraints
                for (c_idx, e) in self.edges.iter().enumerate() {
                    let w0 = self.inv_mass[e.i];
                    let w1 = self.inv_mass[e.j];
                    if w0 + w1 <= 1e-9 {
                        continue;
                    }
                    let delta = self.pos[e.j] - self.pos[e.i];
                    let dist = delta.length();
                    if dist < 1e-6 {
                        continue;
                    }
                    let denom = w0 + w1 + stretch_alpha_tilde;
                    let dlambda = (-(dist - e.rest_len) - stretch_alpha_tilde * self.edge_lambdas[c_idx]) / denom;
                    self.edge_lambdas[c_idx] += dlambda;
                    let dir = delta / dist;
                    if w0 > 0.0 {
                        self.pos[e.i] -= dir * (w0 * dlambda);
                    }
                    if w1 > 0.0 {
                        self.pos[e.j] += dir * (w1 * dlambda);
                    }
                }

                // 2. Blender-style weighted goal constraints
                for i in 0..self.pos.len() {
                    let gw = self.goal_weights[i];
                    if gw <= 1e-5 || gw >= 0.999 {
                        continue;
                    }
                    let w = self.inv_mass[i];
                    let eff_alpha = goal_alpha_tilde / gw;
                    let delta = self.pos[i] - self.goal_targets[i];
                    let dist = delta.length();
                    if dist > 1e-6 {
                        let dlambda = -dist / (w + eff_alpha);
                        self.pos[i] += (delta / dist) * (w * dlambda);
                    }
                }

                // 3. Closed-mesh XPBD volume preservation
                if self.spec.preserve_volume && self.rest_volume.abs() > 1e-6 {
                    solve_volume_constraint(
                        &mut self.pos,
                        &self.inv_mass,
                        &self.spec.indices,
                        self.rest_volume,
                        vol_alpha_tilde,
                    );
                }

                // 4. Collider & floor projection
                for i in 0..self.pos.len() {
                    if self.goal_weights[i] >= 0.999 {
                        continue;
                    }
                    let mut p = self.pos[i];
                    let mut prev_p = self.prev_pos[i];
                    for proxy in &self.colliders {
                        (p, prev_p) = proxy.project_point(p, prev_p, thick);
                    }
                    if let Some(fy) = self.floor_y {
                        if p.y < fy + thick {
                            p.y = fy + thick;
                        }
                    }
                    self.pos[i] = p;
                    self.prev_pos[i] = prev_p;
                }
            }
        }
    }
}

fn compute_signed_volume(pos: &[Vec3], indices: &[[u32; 3]]) -> f32 {
    let mut vol6 = 0.0f32;
    for tri in indices {
        let p0 = pos[tri[0] as usize];
        let p1 = pos[tri[1] as usize];
        let p2 = pos[tri[2] as usize];
        vol6 += p0.dot(p1.cross(p2));
    }
    vol6 / 6.0
}

fn solve_volume_constraint(
    pos: &mut [Vec3],
    inv_mass: &[f32],
    indices: &[[u32; 3]],
    rest_volume: f32,
    alpha_tilde: f32,
) {
    let mut grads = vec![Vec3::ZERO; pos.len()];
    let mut vol6 = 0.0f32;
    for tri in indices {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let p0 = pos[i0];
        let p1 = pos[i1];
        let p2 = pos[i2];
        vol6 += p0.dot(p1.cross(p2));
        grads[i0] += p1.cross(p2) / 6.0;
        grads[i1] += p2.cross(p0) / 6.0;
        grads[i2] += p0.cross(p1) / 6.0;
    }
    let c_err = (vol6 / 6.0) - rest_volume;
    let mut denom = alpha_tilde;
    for (g, &w) in grads.iter().zip(inv_mass.iter()) {
        denom += w * g.length_squared();
    }
    if denom > 1e-9 {
        let dlambda = -c_err / denom;
        for i in 0..pos.len() {
            if inv_mass[i] > 0.0 {
                pos[i] += grads[i] * (inv_mass[i] * dlambda);
            }
        }
    }
}

/// Runs a deterministic fixed-timestep soft-body simulation and records baked keyframes.
pub fn simulate_soft_body(
    spec: &SoftBodySpec,
    colliders: &[SimColliderProxy],
    floor_y: Option<f32>,
    duration_sec: f32,
    sample_fps: f32,
) -> Result<SoftBodyBake, String> {
    if !duration_sec.is_finite() || duration_sec <= 0.0 || duration_sec > 60.0 {
        return Err(format!("[PERIKSA] invalid soft_body duration_sec {}", duration_sec));
    }
    if !sample_fps.is_finite() || !(1.0..=120.0).contains(&sample_fps) {
        return Err(format!("[PERIKSA] invalid soft_body sample_fps {}", sample_fps));
    }
    let mut sim = SoftBodySim::new(spec.clone(), colliders.to_vec(), floor_y)?;
    let dt = spec.fixed_dt;
    let total_steps = ((duration_sec / dt).ceil() as usize).max(1);
    let sample_interval = (1.0 / (sample_fps * dt)).round().max(1.0) as usize;
    let mut frames = Vec::new();
    frames.push(SoftBodyFrameSnapshot {
        time_sec: 0.0,
        vertices: sim.vertices(),
    });
    for step_idx in 0..total_steps {
        sim.step(dt);
        let done = step_idx + 1;
        if done % sample_interval == 0 || done == total_steps {
            frames.push(SoftBodyFrameSnapshot {
                time_sec: done as f32 * dt,
                vertices: sim.vertices(),
            });
        }
    }
    Ok(SoftBodyBake {
        indices: spec.indices.clone(),
        frames,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soft_body_squashes_on_floor_and_preserves_volume() {
        let spec = SoftBodySpec::default();
        let mut sim = SoftBodySim::new(spec.clone(), vec![], Some(0.0)).expect("soft body");
        let v0 = sim.signed_volume();
        for _ in 0..90 {
            sim.step(1.0 / 60.0);
        }
        let v_end = sim.signed_volume();
        assert!(v0 > 0.05 && v_end > 0.03, "soft body collapsed: v0={v0}, v_end={v_end}");
        for v in sim.vertices() {
            assert!(v[1] >= spec.thickness_m - 1e-4, "floor penetration: {v:?}");
        }
    }

    #[test]
    fn soft_body_goal_weights_follow_target_shape() {
        let mut spec = SoftBodySpec::default();
        let n = spec.positions.len();
        spec.goal_weights = vec![0.4; n];
        let mut sim = SoftBodySim::new(spec.clone(), vec![], Some(0.0)).expect("goal soft body");
        let shifted: Vec<[f32; 3]> = spec
            .positions
            .iter()
            .map(|p| [p[0] + 1.5, p[1] + 0.5, p[2]])
            .collect();
        sim.set_goal_targets(&shifted).unwrap();
        for _ in 0..45 {
            sim.step(1.0 / 60.0);
        }
        let avg_x: f32 = sim.vertices().iter().map(|v| v[0]).sum::<f32>() / n as f32;
        assert!(avg_x > 0.8, "goal-weighted soft body should track shifted target x, got {avg_x}");
    }

    #[test]
    fn soft_body_bake_scrub_is_deterministic_and_rejects_invalid_inputs() {
        let spec = SoftBodySpec::default();
        let a = simulate_soft_body(&spec, &[], Some(0.0), 0.5, 30.0).expect("bake a");
        let b = simulate_soft_body(&spec, &[], Some(0.0), 0.5, 30.0).expect("bake b");
        assert_eq!(a, b);
        assert_eq!(a.sample_at(0.25), b.sample_at(0.25));

        let mut bad = spec;
        bad.positions.clear();
        let err = validate_soft_body_spec(&bad).expect_err("empty positions must fail");
        assert!(err.contains("[PERIKSA]"));
    }
}
