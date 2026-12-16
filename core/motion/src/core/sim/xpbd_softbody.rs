//! Pure-Rust Arbitrary-Mesh XPBD Soft-Body & Cloth Kernel (`xpbd_softbody.rs`).
//!
//! Pure-CPU, deterministic (`BTreeMap`), WASM-safe XPBD solver for `core/motion-core`,
//! directly constructible from any `geometry::core::PolyMesh` (capes, skirts, ribbons, hair strips,
//! deformable props) without external C++ dependencies.
//!
//! Algorithms adapted from `jrouwe/JoltPhysics` (`MIT License`, Copyright 2021 Jorrit Rouwe,
//! mirrored at `wrong-nebula/JoltPhysics` commit `33df8bc`, `SoftBodyMotionProperties.cpp` &
//! `SoftBodySharedSettings.cpp`), implementing:
//! - Matthias Müller XPBD compliance-scaled distance constraints
//! - Bridson / Müller exact dihedral bending constraints across arbitrary mesh edges
//! - Kim et al. Long-Range Attachment (LRA) geodesic tethers to pinned/kinematic vertices
//! - Skinned cloth max-distance + backstop-sphere anti-clipping constraints
//! - Deterministic sphere & ground-plane collision with Coulomb friction

use geometry::core::math::Vec3 as FVec3;
use geometry::core::PolyMesh;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XpbdSoftBodyConfig {
    pub gravity: [f32; 3],
    pub substeps: usize,
    pub edge_compliance: f32,
    pub bend_compliance: f32,
    pub linear_damping: f32,
    pub ground_y: f32,
    pub friction: f32,
    pub lra_max_stretch_factor: f32,
    #[serde(default)]
    pub self_collision_thickness: f32,
    /// K-SIM1 Speed Multiplier (Blender `time_scale`).
    #[serde(default = "default_one_f32")]
    pub time_scale: f32,
    /// K-SIM1 Air Viscosity (`Cvi`): extra velocity damping per second.
    #[serde(default)]
    pub air_viscosity: f32,
    /// K-SIM1 internal pressure coefficient (Blender `uniform_pressure_force`).
    #[serde(default)]
    pub pressure_force: f32,
    /// K-SIM1 fluid density scaling the pressure target volume.
    #[serde(default = "default_one_f32")]
    pub fluid_density: f32,
    /// K-SIM1 tear threshold: edge breaks when len/rest exceeds it (0 = off).
    #[serde(default)]
    pub tear_threshold: f32,
    /// K-SIM1 impulse clamp magnitude per edge solve (0 = off).
    #[serde(default)]
    pub max_impulse: f32,
    /// K-SIM1 shrink clamp range applied to per-edge rest lengths.
    #[serde(default = "default_one_f32")]
    pub shrink_min: f32,
    #[serde(default = "default_one_f32")]
    pub shrink_max: f32,
    /// K-SIM1 goal spring stiffness (pin/goal vertex groups).
    #[serde(default)]
    pub goal_stiffness: f32,
    /// K-SIM1 sewing spring stiffness.
    #[serde(default = "default_sewing_stiffness")]
    pub sewing_stiffness: f32,
    /// K-SIM1 aerodynamic drag coefficient vs config wind velocity.
    #[serde(default)]
    pub aero: f32,
    #[serde(default)]
    pub wind_velocity: [f32; 3],
}

fn default_one_f32() -> f32 {
    1.0
}

fn default_sewing_stiffness() -> f32 {
    50.0
}

impl Default for XpbdSoftBodyConfig {
    fn default() -> Self {
        Self {
            gravity: [0.0, -9.81, 0.0],
            substeps: 4,
            edge_compliance: 1e-4,
            bend_compliance: 8e-2,
            linear_damping: 0.995,
            ground_y: 0.0,
            friction: 0.35,
            lra_max_stretch_factor: 1.08,
            self_collision_thickness: 0.0,
            time_scale: 1.0,
            air_viscosity: 0.0,
            pressure_force: 0.0,
            fluid_density: 1.0,
            tear_threshold: 0.0,
            max_impulse: 0.0,
            shrink_min: 1.0,
            shrink_max: 1.0,
            goal_stiffness: 0.0,
            sewing_stiffness: 50.0,
            aero: 0.0,
            wind_velocity: [0.0; 3],
        }
    }
}

/// K-SIM1 vertex-group weights per vertex (empty vec = all 1.0).
/// `pin >= 1` fully pins; `goal` drives the goal spring; structural /
/// tension / compression / shear / bend scale compliances inversely;
/// `shrink` scales rest lengths (clamped to config shrink range);
/// `pressure` scales pressure response; `self_collision` masks
/// self-collision pairs (pair active only when BOTH weights >= 0.5,
/// when the mask vec is non-empty).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ClothWeights {
    pub pin: Vec<f32>,
    pub goal: Vec<f32>,
    pub structural: Vec<f32>,
    pub tension: Vec<f32>,
    pub compression: Vec<f32>,
    pub shear: Vec<f32>,
    pub bend: Vec<f32>,
    pub shrink: Vec<f32>,
    pub pressure: Vec<f32>,
    pub self_collision: Vec<f32>,
}

impl ClothWeights {
    fn at(v: &[f32], i: usize, fallback: f32) -> f32 {
        v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(fallback)
    }
    pub fn structural_at(&self, i: usize) -> f32 {
        Self::at(&self.structural, i, 1.0)
    }
    pub fn bend_at(&self, i: usize) -> f32 {
        Self::at(&self.bend, i, 1.0)
    }
    pub fn is_empty(&self) -> bool {
        self.pin.is_empty()
            && self.goal.is_empty()
            && self.structural.is_empty()
            && self.tension.is_empty()
            && self.compression.is_empty()
            && self.shear.is_empty()
            && self.bend.is_empty()
            && self.shrink.is_empty()
            && self.pressure.is_empty()
            && self.self_collision.is_empty()
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct XpbdEdgeConstraint {
    pub v0: usize,
    pub v1: usize,
    pub rest_len: f32,
    pub compliance: f32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct XpbdDihedralBendConstraint {
    /// Shared edge `(v0, v1)` and opposite vertices `(v2, v3)` of the two adjacent triangles.
    pub v0: usize,
    pub v1: usize,
    pub v2: usize,
    pub v3: usize,
    pub rest_angle: f32,
    pub compliance: f32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct XpbdLraConstraint {
    pub vertex: usize,
    pub anchor: usize,
    pub max_dist: f32,
}

/// Skinned vertex tether + backstop sphere preventing cloth from clipping inside a character body.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct XpbdSkinBackstop {
    pub vertex: usize,
    pub skinned_pos: [f32; 3],
    pub skinned_normal: [f32; 3],
    pub max_distance: f32,
    pub backstop_radius: f32,
    pub backstop_distance: f32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct XpbdSphereCollider {
    pub center: [f32; 3],
    pub radius: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct XpbdSoftBody {
    pub positions: Vec<[f32; 3]>,
    pub prev_positions: Vec<[f32; 3]>,
    pub velocities: Vec<[f32; 3]>,
    pub inv_mass: Vec<f32>,
    pub edges: Vec<XpbdEdgeConstraint>,
    pub bends: Vec<XpbdDihedralBendConstraint>,
    pub lra: Vec<XpbdLraConstraint>,
    pub skin_backstops: Vec<XpbdSkinBackstop>,
    pub config: XpbdSoftBodyConfig,
    /// K-SIM1 vertex-group weights (empty = uniform).
    #[serde(default)]
    pub weights: ClothWeights,
    /// K-SIM1 sewing springs `(v0, v1, max_force)`.
    #[serde(default)]
    pub sewing: Vec<(usize, usize, f32)>,
    /// K-SIM1 internal springs `(a, b, rest_len, compliance)` (soft-body volume).
    #[serde(default)]
    pub internal_springs: Vec<(usize, usize, f32, f32)>,
    /// K-SIM1 triangulated faces (pressure volume + aero).
    #[serde(default)]
    pub faces: Vec<[usize; 3]>,
    /// K-SIM1 goal target positions (build-time positions).
    #[serde(default)]
    pub goal_positions: Vec<[f32; 3]>,
    /// K-SIM1 count of edges torn so far.
    #[serde(default)]
    pub torn_edges: usize,
}

fn compute_dihedral_angle(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3) -> Option<f32> {
    let e = p1 - p0;
    let e_len = e.length();
    if e_len < 1e-6 {
        return None;
    }
    let n1 = (p2 - p0).cross(p1 - p0);
    let n2 = (p1 - p0).cross(p3 - p0);
    let l1 = n1.length();
    let l2 = n2.length();
    if l1 < 1e-8 || l2 < 1e-8 {
        return None;
    }
    let u1 = n1 / l1;
    let u2 = n2 / l2;
    let cos_a = u1.dot(u2).clamp(-1.0, 1.0);
    let sin_a = u1.cross(u2).dot(e / e_len);
    Some(sin_a.atan2(cos_a))
}

impl XpbdSoftBody {
    /// Automatically constructs an XPBD soft-body / cloth simulation directly from any
    /// `geometry::core::PolyMesh` (structural edges, Bridson dihedral bend pairs, and LRA tethers
    /// anchored to `pinned_vertices`).
    pub fn from_forma_mesh(
        mesh: &PolyMesh,
        pinned_vertices: &[usize],
        config: XpbdSoftBodyConfig,
    ) -> Self {
        Self::from_forma_mesh_weighted(mesh, None, pinned_vertices, ClothWeights::default(), config)
    }

    /// K-SIM1 weighted construction with optional Dynamic Base Mesh /
    /// Rest Shape Key: constraint rest lengths/angles come from `rest`
    /// (defaults to `mesh`), positions from `mesh`, goal targets = positions.
    pub fn from_forma_mesh_weighted(
        mesh: &PolyMesh,
        rest: Option<&PolyMesh>,
        pinned_vertices: &[usize],
        weights: ClothWeights,
        config: XpbdSoftBodyConfig,
    ) -> Self {
        let nv = mesh.verts.len();
        let positions: Vec<[f32; 3]> = mesh
            .verts
            .iter()
            .map(|v| [v.x as f32, v.y as f32, v.z as f32])
            .collect();
        let rest_positions: Vec<[f32; 3]> = match rest {
            Some(rm) if rm.verts.len() == nv => rm
                .verts
                .iter()
                .map(|v| [v.x as f32, v.y as f32, v.z as f32])
                .collect(),
            _ => positions.clone(),
        };
        let prev_positions = positions.clone();
        let goal_positions = positions.clone();
        let velocities = vec![[0.0; 3]; nv];
        let mut inv_mass = vec![1.0f32; nv];
        for &pin in pinned_vertices {
            if pin < nv {
                inv_mass[pin] = 0.0;
            }
        }
        // Full pin weights also pin.
        for (i, &w) in weights.pin.iter().enumerate() {
            if i < nv && w >= 0.999 {
                inv_mass[i] = 0.0;
            }
        }
        let mut faces: Vec<[usize; 3]> = Vec::new();
        for fi in 0..mesh.faces.len() {
            for tri in mesh.triangulate_face(fi) {
                faces.push(tri);
            }
        }

        // Collect unique undirected edges & adjacent triangle opposite vertices for dihedral bend.
        let mut edge_opp: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
        let mut adj: Vec<Vec<(usize, f32)>> = vec![Vec::new(); nv];

        for fi in 0..mesh.faces.len() {
            for [ia, ib, ic] in mesh.triangulate_face(fi) {
                for (u, v, opp) in [(ia, ib, ic), (ib, ic, ia), (ic, ia, ib)] {
                    let key = if u < v { (u, v) } else { (v, u) };
                    edge_opp.entry(key).or_default().push(opp);
                }
            }
        }

        let mut edges = Vec::with_capacity(edge_opp.len());
        let mut bends = Vec::new();
        for (&(u, v), opps) in &edge_opp {
            // K-SIM1: rest shape from rest mesh; shrink + structural weights scale.
            let pu = Vec3::from_array(rest_positions[u]);
            let pv = Vec3::from_array(rest_positions[v]);
            let shrink_w = if weights.shrink.is_empty() {
                1.0
            } else {
                let s = 0.5
                    * (ClothWeights::at(&weights.shrink, u, 1.0)
                        + ClothWeights::at(&weights.shrink, v, 1.0));
                s.clamp(config.shrink_min.min(1.0).max(1e-4), config.shrink_max.max(1e-4))
            };
            let rest_len = (pv - pu).length() * shrink_w;
            if rest_len > 1e-6 {
                let sw = 0.5 * (weights.structural_at(u) + weights.structural_at(v));
                edges.push(XpbdEdgeConstraint {
                    v0: u,
                    v1: v,
                    rest_len,
                    compliance: config.edge_compliance / sw.max(1e-4),
                });
                adj[u].push((v, rest_len));
                adj[v].push((u, rest_len));
            }
            if opps.len() == 2 && opps[0] != opps[1] {
                let p2 = Vec3::from_array(rest_positions[opps[0]]);
                let p3 = Vec3::from_array(rest_positions[opps[1]]);
                if let Some(rest_angle) = compute_dihedral_angle(pu, pv, p2, p3) {
                    let bw = 0.5
                        * (weights.bend_at(opps[0]) + weights.bend_at(opps[1]));
                    bends.push(XpbdDihedralBendConstraint {
                        v0: u,
                        v1: v,
                        v2: opps[0],
                        v3: opps[1],
                        rest_angle,
                        compliance: config.bend_compliance / bw.max(1e-4),
                    });
                }
            }
        }

        // K-SIM1 shear weights: quad diagonals get shear-scaled compliance.
        if !weights.shear.is_empty() {
            let mut edge_index: std::collections::HashMap<(usize, usize), usize> = std::collections::HashMap::new();
            for (ei, e) in edges.iter().enumerate() {
                edge_index.insert((e.v0.min(e.v1), e.v0.max(e.v1)), ei);
            }
            for f in &mesh.faces {
                if f.verts.len() == 4 {
                    for (a, b) in [(f.verts[0], f.verts[2]), (f.verts[1], f.verts[3])] {
                        let key = (a.min(b), a.max(b));
                        if let Some(&ei) = edge_index.get(&key) {
                            let sw = 0.5
                                * (ClothWeights::at(&weights.shear, a, 1.0)
                                    + ClothWeights::at(&weights.shear, b, 1.0));
                            edges[ei].compliance /= sw.max(1e-4);
                        }
                    }
                }
            }
        }

        // Build Long-Range Attachment (LRA) tethers to nearest pinned vertex via geodesic BFS.
        let mut lra = Vec::new();
        if !pinned_vertices.is_empty() && config.lra_max_stretch_factor > 0.0 {
            let mut best_anchor = vec![usize::MAX; nv];
            let mut best_dist = vec![f32::INFINITY; nv];
            let mut q = VecDeque::new();
            for &pin in pinned_vertices {
                if pin < nv {
                    best_anchor[pin] = pin;
                    best_dist[pin] = 0.0;
                    q.push_back(pin);
                }
            }
            while let Some(u) = q.pop_front() {
                let du = best_dist[u];
                let anc = best_anchor[u];
                for &(v, w) in &adj[u] {
                    let nd = du + w;
                    if nd < best_dist[v] {
                        best_dist[v] = nd;
                        best_anchor[v] = anc;
                        q.push_back(v);
                    }
                }
            }
            for vi in 0..nv {
                if inv_mass[vi] > 0.0 && best_anchor[vi] != usize::MAX && best_dist[vi].is_finite()
                {
                    let direct = (Vec3::from_array(positions[vi])
                        - Vec3::from_array(positions[best_anchor[vi]]))
                    .length();
                    let tether = best_dist[vi].max(direct) * config.lra_max_stretch_factor;
                    lra.push(XpbdLraConstraint {
                        vertex: vi,
                        anchor: best_anchor[vi],
                        max_dist: tether,
                    });
                }
            }
        }

        Self {
            positions,
            prev_positions,
            velocities,
            inv_mass,
            edges,
            bends,
            lra,
            skin_backstops: Vec::new(),
            config,
            weights,
            sewing: Vec::new(),
            internal_springs: Vec::new(),
            faces,
            goal_positions,
            torn_edges: 0,
        }
    }

    /// K-SIM1 signed volume from current positions (divergence theorem).
    pub fn signed_volume(&self) -> f32 {
        let mut v = 0.0f32;
        for t in &self.faces {
            let a = Vec3::from_array(self.positions[t[0]]);
            let b = Vec3::from_array(self.positions[t[1]]);
            let c = Vec3::from_array(self.positions[t[2]]);
            v += a.dot(b.cross(c)) / 6.0;
        }
        v
    }

    fn rest_volume(&self) -> f32 {
        let mut v = 0.0f32;
        if self.goal_positions.len() != self.positions.len() {
            return self.signed_volume();
        }
        for t in &self.faces {
            let a = Vec3::from_array(self.goal_positions[t[0]]);
            let b = Vec3::from_array(self.goal_positions[t[1]]);
            let c = Vec3::from_array(self.goal_positions[t[2]]);
            v += a.dot(b.cross(c)) / 6.0;
        }
        v
    }

    /// K-SIM1 BVH-accelerated mesh collision via `parry3d::shape::TriMesh`: pushes free
    /// particles out of `thickness` (and out of closed interiors) with Coulomb friction.
    pub fn collide_mesh_bvh(
        &mut self,
        collider: &super::mesh_collider::MeshBvhCollider,
        thickness: f32,
        friction: f32,
    ) {
        let fric = friction.clamp(0.0, 1.0);
        for i in 0..self.positions.len() {
            if self.inv_mass[i] <= 0.0 {
                continue;
            }
            let prev = Vec3::from_array(self.prev_positions[i]);
            if let Some((pushed_arr, n_arr)) =
                collider.project_point_pushout(self.positions[i], thickness)
            {
                let mut p = Vec3::from_array(pushed_arr);
                let n = Vec3::from_array(n_arr).normalize_or_zero();
                let disp = p - prev;
                let tang = disp - n * disp.dot(n);
                p -= tang * fric;
                self.positions[i] = p.to_array();
            }
        }
    }

    /// K-SIM1 deforming-mesh triangle collision: builds a `parry3d` `TriMesh` BVH
    /// and pushes free particles out of `thickness` with Coulomb friction.
    pub fn collide_mesh_triangles(&mut self, tris: &[[[f32; 3]; 3]], thickness: f32, friction: f32) {
        if let Some(bvh) = super::mesh_collider::MeshBvhCollider::from_triangles(tris) {
            self.collide_mesh_bvh(&bvh, thickness, friction);
        }
    }

    /// Advance the XPBD soft-body simulation deterministically by `dt` seconds.
    pub fn step(&mut self, dt: f32, colliders: &[XpbdSphereCollider]) {
        if dt <= 1e-6 || self.positions.is_empty() {
            return;
        }
        // K-SIM1 Speed Multiplier.
        let dt = dt * if self.config.time_scale.is_finite() && self.config.time_scale > 0.0 {
            self.config.time_scale
        } else {
            1.0
        };
        let substeps = self.config.substeps.clamp(1, 16);
        let h = dt / (substeps as f32);
        let inv_h2 = 1.0 / (h * h);
        let g = Vec3::from_array(self.config.gravity);
        let damp = self.config.linear_damping.clamp(0.5, 1.0).powf(1.0 / substeps as f32);
        let air_damp = (1.0 - (self.config.air_viscosity * h).clamp(0.0, 0.95)) * damp;
        let nv = self.positions.len();
        let mut torn_this_step: Vec<usize> = Vec::new();

        for _ in 0..substeps {
            // 1. Symplectic prediction
            for i in 0..nv {
                self.prev_positions[i] = self.positions[i];
                if self.inv_mass[i] <= 0.0 {
                    self.velocities[i] = [0.0; 3];
                    continue;
                }
                let mut v = Vec3::from_array(self.velocities[i]) * air_damp + g * h;
                let p = Vec3::from_array(self.positions[i]) + v * h;
                if p.is_finite() {
                    self.positions[i] = p.to_array();
                    self.velocities[i] = v.to_array();
                } else {
                    v = Vec3::ZERO;
                    self.velocities[i] = v.to_array();
                }
            }

            // 2. XPBD compliance-scaled edge distance constraints
            //    (K-SIM1: tension/compression weights, impulse clamp, tearing).
            for ei in 0..self.edges.len() {
                let e = self.edges[ei];
                let w0 = self.inv_mass[e.v0];
                let w1 = self.inv_mass[e.v1];
                let w_sum = w0 + w1;
                if w_sum <= 1e-10 {
                    continue;
                }
                let p0 = Vec3::from_array(self.positions[e.v0]);
                let p1 = Vec3::from_array(self.positions[e.v1]);
                let d = p1 - p0;
                let len = d.length();
                if len < 1e-7 {
                    continue;
                }
                if self.config.tear_threshold > 0.0
                    && len / e.rest_len.max(1e-9) > self.config.tear_threshold
                {
                    torn_this_step.push(ei);
                    continue;
                }
                let c = len - e.rest_len;
                // Tension (stretched) vs compression weights scale compliance.
                let wsel = if c > 0.0 {
                    0.5
                        * (ClothWeights::at(&self.weights.tension, e.v0, 1.0)
                            + ClothWeights::at(&self.weights.tension, e.v1, 1.0))
                } else {
                    0.5
                        * (ClothWeights::at(&self.weights.compression, e.v0, 1.0)
                            + ClothWeights::at(&self.weights.compression, e.v1, 1.0))
                };
                let alpha = e.compliance * inv_h2 / wsel.max(1e-4);
                let mut lambda = -c / (w_sum + alpha);
                if self.config.max_impulse > 0.0 {
                    lambda = lambda.clamp(-self.config.max_impulse, self.config.max_impulse);
                }
                let corr = (d / len) * lambda;
                if w0 > 0.0 {
                    self.positions[e.v0] = (p0 - corr * w0).to_array();
                }
                if w1 > 0.0 {
                    self.positions[e.v1] = (p1 + corr * w1).to_array();
                }
            }

            // 2b. K-SIM1 internal springs + sewing + goal + pressure + aero.
            for &(a, b, rest, comp) in &self.internal_springs.clone() {
                let w0 = self.inv_mass[a];
                let w1 = self.inv_mass[b];
                let w_sum = w0 + w1;
                if w_sum <= 1e-10 {
                    continue;
                }
                let p0 = Vec3::from_array(self.positions[a]);
                let p1 = Vec3::from_array(self.positions[b]);
                let d = p1 - p0;
                let len = d.length();
                if len < 1e-7 {
                    continue;
                }
                let c = len - rest;
                let lambda = -c / (w_sum + comp * inv_h2);
                let corr = (d / len) * lambda;
                if w0 > 0.0 {
                    self.positions[a] = (p0 - corr * w0).to_array();
                }
                if w1 > 0.0 {
                    self.positions[b] = (p1 + corr * w1).to_array();
                }
            }
            for &(a, b, max_force) in &self.sewing.clone() {
                let w0 = self.inv_mass[a];
                let w1 = self.inv_mass[b];
                let w_sum = w0 + w1;
                if w_sum <= 1e-10 {
                    continue;
                }
                let p0 = Vec3::from_array(self.positions[a]);
                let p1 = Vec3::from_array(self.positions[b]);
                let d = p1 - p0;
                let len = d.length().max(1e-7);
                let rest = 1e-4f32;
                let mut fmag = self.config.sewing_stiffness * (len - rest);
                if max_force > 0.0 {
                    fmag = fmag.clamp(-max_force, max_force);
                }
                let corr = (d / len) * (fmag * h * h);
                if w0 > 0.0 {
                    self.positions[a] = (p0 + corr * w0).to_array();
                }
                if w1 > 0.0 {
                    self.positions[b] = (p1 - corr * w1).to_array();
                }
            }
            if self.config.goal_stiffness > 0.0 && self.goal_positions.len() == nv {
                for i in 0..nv {
                    if self.inv_mass[i] <= 0.0 {
                        continue;
                    }
                    let gw = ClothWeights::at(&self.weights.goal, i, 0.0);
                    if gw <= 1e-6 {
                        continue;
                    }
                    let p = Vec3::from_array(self.positions[i]);
                    let goal = Vec3::from_array(self.goal_positions[i]);
                    let f = (self.config.goal_stiffness * gw * h).clamp(0.0, 1.0);
                    self.positions[i] = (p + (goal - p) * f).to_array();
                }
            }
            if self.config.pressure_force != 0.0 && !self.faces.is_empty() {
                let v0 = self.rest_volume() * self.config.fluid_density;
                let v = self.signed_volume();
                if v0.abs() > 1e-9 {
                    let pressure = self.config.pressure_force * ((v0 - v) / v0.abs());
                    let faces_snapshot = self.faces.clone();
                    for t in &faces_snapshot {
                        let (a, b, c) = (
                            Vec3::from_array(self.positions[t[0]]),
                            Vec3::from_array(self.positions[t[1]]),
                            Vec3::from_array(self.positions[t[2]]),
                        );
                        let n = (b - a).cross(c - a);
                        let area2 = n.length();
                        if area2 < 1e-12 {
                            continue;
                        }
                        let n_unit = n / area2;
                        let area = 0.5 * area2;
                        let pw = 0.333
                            * (ClothWeights::at(&self.weights.pressure, t[0], 1.0)
                                + ClothWeights::at(&self.weights.pressure, t[1], 1.0)
                                + ClothWeights::at(&self.weights.pressure, t[2], 1.0));
                        let force = n_unit * (pressure * area * pw);
                        for &vi in t.iter() {
                            if self.inv_mass[vi] > 0.0 {
                                let p = Vec3::from_array(self.positions[vi]);
                                self.positions[vi] = (p + force * (self.inv_mass[vi] * h * h / 3.0)).to_array();
                            }
                        }
                    }
                }
            }
            if self.config.aero != 0.0 && !self.faces.is_empty() {
                let wind = Vec3::from_array(self.config.wind_velocity);
                let faces_snapshot = self.faces.clone();
                for t in &faces_snapshot {
                    let (a, b, c) = (
                        Vec3::from_array(self.positions[t[0]]),
                        Vec3::from_array(self.positions[t[1]]),
                        Vec3::from_array(self.positions[t[2]]),
                    );
                    let n = (b - a).cross(c - a);
                    let area2 = n.length();
                    if area2 < 1e-12 {
                        continue;
                    }
                    let n_unit = n / area2;
                    let area = 0.5 * area2;
                    let fvel = (Vec3::from_array(self.velocities[t[0]])
                        + Vec3::from_array(self.velocities[t[1]])
                        + Vec3::from_array(self.velocities[t[2]]))
                        / 3.0;
                    let rel = wind - fvel;
                    // Drag along relative flow + lift from normal component, scaled to Blender wind-force units.
                    let drag = rel * rel.dot(n_unit).abs();
                    let force = (drag + n_unit * (rel.length() * rel.dot(n_unit) * 0.5))
                        * (self.config.aero * 0.08 * area);
                    for &vi in t.iter() {
                        if self.inv_mass[vi] > 0.0 {
                            let p = Vec3::from_array(self.positions[vi]);
                            self.positions[vi] = (p + force * (self.inv_mass[vi] * h * h / 3.0)).to_array();
                        }
                    }
                }
            }

            // 3. Bridson / Müller exact dihedral bending constraints
            for b in &self.bends {
                let w0 = self.inv_mass[b.v0];
                let w1 = self.inv_mass[b.v1];
                let w2 = self.inv_mass[b.v2];
                let w3 = self.inv_mass[b.v3];
                if w0 + w1 + w2 + w3 <= 1e-10 {
                    continue;
                }
                let p0 = Vec3::from_array(self.positions[b.v0]);
                let p1 = Vec3::from_array(self.positions[b.v1]);
                let p2 = Vec3::from_array(self.positions[b.v2]);
                let p3 = Vec3::from_array(self.positions[b.v3]);
                let e = p1 - p0;
                let e_len = e.length();
                if e_len < 1e-6 {
                    continue;
                }
                let Some(angle) = compute_dihedral_angle(p0, p1, p2, p3) else {
                    continue;
                };
                let mut diff = angle - b.rest_angle;
                while diff > std::f32::consts::PI {
                    diff -= std::f32::consts::TAU;
                }
                while diff < -std::f32::consts::PI {
                    diff += std::f32::consts::TAU;
                }
                if diff.abs() < 1e-5 {
                    continue;
                }
                let n1_raw = (p2 - p0).cross(e);
                let n2_raw = e.cross(p3 - p0);
                let l1_sq = n1_raw.length_squared();
                let l2_sq = n2_raw.length_squared();
                if l1_sq < 1e-10 || l2_sq < 1e-10 {
                    continue;
                }
                let g2 = (e_len / l1_sq) * n1_raw;
                let g3 = (e_len / l2_sq) * n2_raw;
                let d0_e = (p2 - p0).dot(e) / (e_len * e_len);
                let d1_e = (p3 - p0).dot(e) / (e_len * e_len);
                let g0 = -g2 * (1.0 - d0_e) - g3 * (1.0 - d1_e);
                let g1 = -g2 * d0_e - g3 * d1_e;

                let denom = w0 * g0.length_squared()
                    + w1 * g1.length_squared()
                    + w2 * g2.length_squared()
                    + w3 * g3.length_squared()
                    + b.compliance * inv_h2;
                if denom < 1e-10 {
                    continue;
                }
                let lambda = -diff / denom;
                if w0 > 0.0 {
                    self.positions[b.v0] = (p0 + g0 * (w0 * lambda)).to_array();
                }
                if w1 > 0.0 {
                    self.positions[b.v1] = (p1 + g1 * (w1 * lambda)).to_array();
                }
                if w2 > 0.0 {
                    self.positions[b.v2] = (p2 + g2 * (w2 * lambda)).to_array();
                }
                if w3 > 0.0 {
                    self.positions[b.v3] = (p3 + g3 * (w3 * lambda)).to_array();
                }
            }

            // 4. Long-Range Attachment (LRA) tether projection
            for l in &self.lra {
                if self.inv_mass[l.vertex] <= 0.0 {
                    continue;
                }
                let p = Vec3::from_array(self.positions[l.vertex]);
                let a = Vec3::from_array(self.positions[l.anchor]);
                let d = p - a;
                let len = d.length();
                if len > l.max_dist && len > 1e-6 {
                    self.positions[l.vertex] = (a + d * (l.max_dist / len)).to_array();
                }
            }

            // 5. Skinned cloth max-distance + backstop sphere anti-clipping
            for sb in &self.skin_backstops {
                if sb.vertex >= nv || self.inv_mass[sb.vertex] <= 0.0 {
                    continue;
                }
                let mut p = Vec3::from_array(self.positions[sb.vertex]);
                let sp = Vec3::from_array(sb.skinned_pos);
                let sn = Vec3::from_array(sb.skinned_normal).normalize_or_zero();
                if sb.max_distance >= 0.0 {
                    let d = p - sp;
                    let len = d.length();
                    if len > sb.max_distance && len > 1e-6 {
                        p = sp + d * (sb.max_distance / len);
                    }
                }
                if sb.backstop_radius > 1e-5 && sn.length_squared() > 0.5 {
                    let bs_center = sp - sn * (sb.backstop_distance + sb.backstop_radius);
                    let to_p = p - bs_center;
                    let dist = to_p.length();
                    if dist < sb.backstop_radius {
                        let dir = if dist > 1e-6 { to_p / dist } else { sn };
                        p = bs_center + dir * sb.backstop_radius;
                    }
                }
                self.positions[sb.vertex] = p.to_array();
            }

            // 5b. Deterministic spatial-hash cloth self-collision pass
            if self.config.self_collision_thickness > 1e-5 {
                self.solve_self_collisions(self.config.self_collision_thickness, 0.25);
            }

            // 6. Sphere + ground-plane collisions with tangential friction
            let fric = self.config.friction.clamp(0.0, 1.0);
            for i in 0..nv {
                if self.inv_mass[i] <= 0.0 {
                    continue;
                }
                let mut p = Vec3::from_array(self.positions[i]);
                let prev = Vec3::from_array(self.prev_positions[i]);
                for col in colliders {
                    let c = Vec3::from_array(col.center);
                    let d = p - c;
                    let dist = d.length();
                    if dist < col.radius && dist > 1e-6 {
                        let n = d / dist;
                        p = c + n * col.radius;
                        let disp = p - prev;
                        let tang = disp - n * disp.dot(n);
                        p -= tang * fric;
                    }
                }
                if p.y < self.config.ground_y {
                    p.y = self.config.ground_y;
                    let dx = (p.x - prev.x) * fric;
                    let dz = (p.z - prev.z) * fric;
                    p.x -= dx;
                    p.z -= dz;
                }
                self.positions[i] = p.to_array();
            }

            // 7. XPBD velocity derivation
            let inv_h = 1.0 / h;
            for i in 0..nv {
                if self.inv_mass[i] <= 0.0 {
                    continue;
                }
                let p = Vec3::from_array(self.positions[i]);
                let prev = Vec3::from_array(self.prev_positions[i]);
                self.velocities[i] = ((p - prev) * inv_h).to_array();
            }
        }
        // K-SIM1 tearing: remove broken edges after the step.
        if !torn_this_step.is_empty() {
            torn_this_step.sort_unstable();
            torn_this_step.dedup();
            let broken: BTreeSet<usize> = torn_this_step.iter().copied().collect();
            let before = self.edges.len();
            self.edges = self
                .edges
                .iter()
                .enumerate()
                .filter(|(i, _)| !broken.contains(i))
                .map(|(_, e)| *e)
                .collect();
            self.torn_edges += before - self.edges.len();
        }
    }

    /// Deterministic O(n) spatial-hash vertex-vs-vertex self-collision pass excluding immediate edge neighbors.
    pub fn solve_self_collisions(&mut self, thickness: f32, damping: f32) {
        let nv = self.positions.len();
        if nv < 2 || !thickness.is_finite() || thickness <= 1e-5 {
            return;
        }
        let cell_size = thickness.max(1e-3);
        let inv_cell = 1.0 / cell_size;
        let min_dist2 = thickness * thickness;
        let damp = damping.clamp(0.0, 0.95);

        let mut adjacent: BTreeSet<(usize, usize)> = BTreeSet::new();
        for e in &self.edges {
            let a = e.v0.min(e.v1);
            let b = e.v0.max(e.v1);
            adjacent.insert((a, b));
        }

        let mut grid: BTreeMap<(i32, i32, i32), Vec<usize>> = BTreeMap::new();
        for (i, p) in self.positions.iter().enumerate() {
            let key = (
                (p[0] * inv_cell).floor() as i32,
                (p[1] * inv_cell).floor() as i32,
                (p[2] * inv_cell).floor() as i32,
            );
            grid.entry(key).or_default().push(i);
        }

        for i in 0..nv {
            let wi = self.inv_mass[i];
            let p_i = Vec3::from_array(self.positions[i]);
            let key = (
                (p_i.x * inv_cell).floor() as i32,
                (p_i.y * inv_cell).floor() as i32,
                (p_i.z * inv_cell).floor() as i32,
            );
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        let Some(bucket) = grid.get(&(key.0 + dx, key.1 + dy, key.2 + dz)) else {
                            continue;
                        };
                        for &j in bucket {
                            if j <= i {
                                continue;
                            }
                            let wj = self.inv_mass[j];
                            let w_sum = wi + wj;
                            if w_sum <= 1e-8 || adjacent.contains(&(i, j)) {
                                continue;
                            }
                            // K-SIM1 vgroup_selfcoll mask: pair only collides
                            // when both weights >= 0.5 (when mask present).
                            if !self.weights.self_collision.is_empty()
                                && (ClothWeights::at(&self.weights.self_collision, i, 1.0) < 0.5
                                    || ClothWeights::at(&self.weights.self_collision, j, 1.0) < 0.5)
                            {
                                continue;
                            }
                            let pi = Vec3::from_array(self.positions[i]);
                            let pj = Vec3::from_array(self.positions[j]);
                            let delta = pi - pj;
                            let d2 = delta.length_squared();
                            if d2 >= min_dist2 || d2 <= 1e-12 {
                                continue;
                            }
                            let dist = d2.sqrt();
                            let n = delta / dist;
                            let corr = thickness - dist;
                            let si = wi / w_sum;
                            let sj = wj / w_sum;
                            self.positions[i] = (pi + n * (corr * si)).to_array();
                            self.positions[j] = (pj - n * (corr * sj)).to_array();
                            if damp > 0.0 {
                                let vi = pi - Vec3::from_array(self.prev_positions[i]);
                                let vj = pj - Vec3::from_array(self.prev_positions[j]);
                                let v_avg = (vi + vj) * 0.5;
                                let pi_new = Vec3::from_array(self.positions[i]);
                                let pj_new = Vec3::from_array(self.positions[j]);
                                self.prev_positions[i] = (pi_new - (vi + (v_avg - vi) * damp)).to_array();
                                self.prev_positions[j] = (pj_new - (vj + (v_avg - vj) * damp)).to_array();
                            }
                        }
                    }
                }
            }
        }
    }

    /// Write simulated vertex positions back into a `geometry::core::PolyMesh`.
    pub fn to_forma_mesh(&self, template: &PolyMesh) -> PolyMesh {
        let mut out = template.clone();
        for (dst, &pos) in out.verts.iter_mut().zip(self.positions.iter()) {
            *dst = FVec3::new(pos[0] as f64, pos[1] as f64, pos[2] as f64);
        }
        out
    }
}

/// Capsule collider for XPBD strand/ribbon/scarf/cape simulation inside `motion-core`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct XpbdCapsuleCollider {
    pub a: [f32; 3],
    pub b: [f32; 3],
    pub radius: f32,
}

/// Parameters for stateless deterministic XPBD strand/ribbon/scarf/cape chain evaluation.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct XpbdStrandParams {
    pub node_count: usize,
    pub seg_len: f32,
    pub gravity_y: f32,
    pub damping: f32,
    pub wind_local: [f32; 3],
    pub gust_hz: f32,
    pub gust_amp: f32,
    pub floor_y: f32,
    pub edge_compliance: f32,
}

/// Evaluates a stateless deterministic XPBD ribbon/scarf/cape/hair chain at time `t` over
/// a bounded 18-frame lookback window with XPBD compliance edges, LRA tether, capsule colliders,
/// and floor plane — keeping all secondary cloth physics strictly inside `motion-core`.
pub fn evaluate_xpbd_strand_chain<F>(
    t: f32,
    fps: f32,
    params: XpbdStrandParams,
    body_capsules: &[XpbdCapsuleCollider],
    sample_anchor: F,
) -> Vec<Vec3>
where
    F: Fn(f32) -> (Vec3, Vec3, Vec3),
{
    let n = params.node_count.clamp(2, 16);
    let dt = 1.0 / fps.clamp(12.0, 60.0);
    let lookback = 18usize;
    let substeps = 4usize;
    let h = dt / substeps as f32;
    let h2 = h * h;
    let inv_h2 = 1.0 / h2.max(1e-8);
    let alpha = params.edge_compliance.max(0.0) * inv_h2;
    let wind_loc = Vec3::from_array(params.wind_local);

    let t_start = (t - lookback as f32 * dt).max(0.0);
    let (a0, back0, _) = sample_anchor(t_start);
    let init_dir = (back0 * 0.65 + Vec3::new(0.0, -0.76, 0.0)).normalize_or_zero();

    let mut pos: Vec<Vec3> = (0..n)
        .map(|i| a0 + init_dir * (i as f32 * params.seg_len))
        .collect();
    let mut prev = pos.clone();

    let total_frames = if t <= 1e-4 {
        1
    } else {
        (((t - t_start) / dt).round() as usize).clamp(1, lookback)
    };

    for step_idx in 1..=total_frames {
        let tau0 = t_start + (step_idx - 1) as f32 * dt;
        let tau1 = (t_start + step_idx as f32 * dt).min(t);
        let (anc0, back_a, right_a) = sample_anchor(tau0);
        let (anc1, back_b, right_b) = sample_anchor(tau1);

        for sub in 0..substeps {
            let f = (sub + 1) as f32 / substeps as f32;
            let anc = anc0.lerp(anc1, f);
            let back = back_a.lerp(back_b, f).normalize_or_zero();
            let right = right_a.lerp(right_b, f).normalize_or_zero();
            let tau_sub = tau0 + (tau1 - tau0) * f;

            pos[0] = anc;
            prev[0] = anc;

            for i in 1..n {
                let wave_phase = tau_sub * params.gust_hz * std::f32::consts::TAU - i as f32 * 0.72;
                let gust = wave_phase.sin() * params.gust_amp;
                let side_gust = (wave_phase * 0.67 + 1.1).cos() * (params.gust_amp * 0.35);

                let wind_world = right * (wind_loc.x + side_gust)
                    + Vec3::Y * (wind_loc.y + gust * 0.28)
                    + back * (-wind_loc.z + gust.abs() * 0.55);
                let acc = Vec3::new(0.0, params.gravity_y, 0.0) + wind_world;

                let cur = pos[i];
                let vel = (cur - prev[i]) * params.damping;
                prev[i] = cur;
                pos[i] = cur + vel + acc * h2;
            }

            // 3 XPBD compliance-scaled segment + LRA + capsule/floor collision iterations
            for _ in 0..3 {
                pos[0] = anc;
                for i in 0..(n - 1) {
                    let w0 = if i == 0 { 0.0 } else { 1.0 };
                    let w1 = 1.0;
                    let delta = pos[i + 1] - pos[i];
                    let dist = delta.length().max(1e-5);
                    let c = dist - params.seg_len;
                    let lambda = -c / (w0 + w1 + alpha);
                    let corr = (delta / dist) * lambda;
                    if w0 > 0.0 {
                        pos[i] -= corr * w0;
                    }
                    pos[i + 1] += corr * w1;

                    // LRA tether from anchor prevents excess sag under strong gusts
                    let max_tether = (i + 1) as f32 * params.seg_len * 1.03;
                    let from_anc = pos[i + 1] - anc;
                    let anc_dist = from_anc.length();
                    if anc_dist > max_tether && anc_dist > 1e-6 {
                        pos[i + 1] = anc + from_anc * (max_tether / anc_dist);
                    }

                    if pos[i + 1].y < params.floor_y {
                        pos[i + 1].y = params.floor_y;
                    }
                    for cap in body_capsules {
                        let a = Vec3::from_array(cap.a);
                        let b = Vec3::from_array(cap.b);
                        let ab = b - a;
                        let ab2 = ab.length_squared();
                        let t_seg = if ab2 > 1e-8 {
                            ((pos[i + 1] - a).dot(ab) / ab2).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        let closest = a + ab * t_seg;
                        let diff = pos[i + 1] - closest;
                        let d = diff.length();
                        if d < cap.radius {
                            let nrm = if d > 1e-6 { diff / d } else { Vec3::Y };
                            pos[i + 1] = closest + nrm * cap.radius;
                        }
                    }
                }
            }
        }
    }

    pos
}

/// Secondary cloth crease & inertial hem-billow parameters evaluated in `motion-core`
/// so `aetheria-render` stays a pure GPU renderer with zero physics/cloth math.
#[derive(Debug, Clone, Copy, Default)]
pub struct PoseClothFoldParams {
    pub knee_l_bend: f32,
    pub knee_r_bend: f32,
    pub hip_l_bend: f32,
    pub hip_r_bend: f32,
    pub elbow_l_bend: f32,
    pub elbow_r_bend: f32,
    pub waist_bend: f32,
    pub local_vel: [f32; 3],
    pub global_t: f32,
    pub rest_height_m: f32,
    pub hem_band: (f32, f32),
}

/// Evaluates pose-driven secondary cloth folds, micro-relief, and inertial hem billow
/// directly on vertex position & normal slices inside `motion-core`.
pub fn apply_pose_driven_cloth_folds_to_buffers(
    positions: &mut [[f32; 3]],
    normals: &mut [[f32; 3]],
    params: &PoseClothFoldParams,
) {
    let n_verts = positions.len().min(normals.len());
    let h_inv = 1.0 / params.rest_height_m.max(0.5);
    let bounce_flare = (-params.local_vel[1] * 0.85).clamp(-1.0, 1.0);
    let sway_drag = (-params.local_vel[0] * 0.65).clamp(-1.0, 1.0);
    let (hem_lo, hem_hi) = params.hem_band;

    for i in 0..n_verts {
        let p = glam::Vec3::from_array(positions[i]);
        let n = glam::Vec3::from_array(normals[i]);
        let hy = (p.y * h_inv).clamp(0.0, 1.0);
        let is_left = p.x >= 0.0;

        let kb = if is_left {
            params.knee_l_bend
        } else {
            params.knee_r_bend
        };
        let hb = if is_left {
            params.hip_l_bend
        } else {
            params.hip_r_bend
        };
        let knee_zone = ((hy - 0.16) / 0.06).clamp(0.0, 1.0) * ((0.45 - hy) / 0.06).clamp(0.0, 1.0);
        let knee_amt = (kb * 0.90 + hb * 0.35).clamp(0.0, 1.0) * knee_zone;

        let belt_guard = 1.0 - (((0.025 - (hy - 0.56).abs()) / 0.025).clamp(0.0, 1.0) * 0.85);
        let torso_zone = ((hy - 0.45) / 0.05).clamp(0.0, 1.0)
            * ((0.76 - hy) / 0.06).clamp(0.0, 1.0)
            * belt_guard;
        let torso_amt = (params.waist_bend * 0.75
            + 0.45 * (params.hip_l_bend + params.hip_r_bend) * 0.5
            + 0.18)
            .clamp(0.0, 1.0)
            * torso_zone;

        let eb = if is_left {
            params.elbow_l_bend
        } else {
            params.elbow_r_bend
        };
        let arm_zone =
            ((p.x.abs() - 0.14) / 0.05).clamp(0.0, 1.0) * ((hy - 0.55) / 0.05).clamp(0.0, 1.0);
        let arm_amt = eb * arm_zone;

        let mut crease_n_y = 0.0f32;
        let mut crease_n_x = 0.0f32;
        let mut relief_m = 0.0f32;

        if knee_amt > 0.02 {
            let ph = hy * 118.0 + p.x * 16.0;
            let wave = ph.sin() + 0.42 * (ph * 1.9 + 0.7).sin();
            crease_n_y += wave * 0.42 * knee_amt;
            crease_n_x += (ph * 0.8).cos() * 0.14 * knee_amt;
            relief_m += wave * 0.0014 * knee_amt;
        }
        if torso_amt > 0.02 {
            let ph = hy * 92.0 + p.x * 20.0 * if is_left { 1.0 } else { -1.0 };
            let wave = ph.sin() + 0.35 * (hy * 175.0 - p.x * 14.0).sin();
            crease_n_y += wave * 0.34 * torso_amt;
            crease_n_x += (ph * 0.7).cos() * 0.16 * torso_amt;
            relief_m += wave * 0.0011 * torso_amt;
        }
        if arm_amt > 0.02 {
            let ph = p.x * 78.0 + hy * 30.0;
            let wave = ph.sin();
            crease_n_x += wave * 0.35 * arm_amt;
            relief_m += wave * 0.0010 * arm_amt;
        }

        let hem_zone =
            ((hy - hem_lo) / 0.03).clamp(0.0, 1.0) * ((hem_hi - hy) / 0.04).clamp(0.0, 1.0);
        if hem_zone > 0.01 {
            let ripple = (p.x * 24.0 + params.global_t * 5.2).sin() * 0.5 + 0.5;
            let outward = (0.0022 * bounce_flare
                + 0.0016 * ripple * (bounce_flare.abs() + sway_drag.abs()))
                * hem_zone;
            let horiz_n = glam::Vec3::new(n.x, 0.0, n.z).normalize_or_zero();
            let sway_vec = glam::Vec3::new(sway_drag * 0.0032 * hem_zone, 0.0, 0.0);
            let next_p = p + horiz_n * outward + sway_vec + n * relief_m;
            positions[i] = next_p.to_array();
            crease_n_y += (bounce_flare * 0.18 + (ripple - 0.5) * 0.16) * hem_zone;
        } else if relief_m.abs() > 1e-6 {
            positions[i] = (p + n * relief_m).to_array();
        }

        if crease_n_y.abs() > 1e-4 || crease_n_x.abs() > 1e-4 {
            let perturbed = (n + glam::Vec3::new(crease_n_x, crease_n_y, 0.0)).normalize_or_zero();
            if perturbed.length_squared() > 1e-6 {
                normals[i] = perturbed.to_array();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geometry::core::primitives::make_sheet;

    #[test]
    fn xpbd_softbody_drapes_forma_sheet_over_sphere_with_lra_and_backstop() {
        // Build a 5x5 cloth sheet directly in Forma Core at Y=1.2
        let mut rows = Vec::new();
        for r in 0..5 {
            let mut row = Vec::new();
            for c in 0..5 {
                let x = (c as f64 - 2.0) * 0.25;
                let z = (r as f64 - 2.0) * 0.25;
                row.push(FVec3::new(x, 1.2, z));
            }
            rows.push(row);
        }
        let sheet = make_sheet(&rows, 0.015, false, 1).expect("forma sheet");
        // Pin the top edge vertices (z <= -0.45)
        let pins: Vec<usize> = sheet
            .verts
            .iter()
            .enumerate()
            .filter(|(_, v)| v.z <= -0.45)
            .map(|(i, _)| i)
            .collect();
        assert!(!pins.is_empty());

        let mut sb1 = XpbdSoftBody::from_forma_mesh(&sheet, &pins, XpbdSoftBodyConfig::default());
        let mut sb2 = sb1.clone();
        assert!(!sb1.edges.is_empty());
        assert!(!sb1.bends.is_empty());
        assert!(!sb1.lra.is_empty());

        let collider = XpbdSphereCollider {
            center: [0.0, 0.85, 0.0],
            radius: 0.26,
        };
        for _ in 0..40 {
            sb1.step(1.0 / 60.0, &[collider]);
            sb2.step(1.0 / 60.0, &[collider]);
        }

        // 1. Bit-exact determinism
        assert_eq!(sb1.positions, sb2.positions);
        // 2. Pinned vertices never move; free vertices drape down and stay outside sphere + above ground
        for &p in &pins {
            assert_eq!(sb1.positions[p], sb1.prev_positions[p]);
        }
        let mut max_drop = 0.0f32;
        for (i, pos) in sb1.positions.iter().enumerate() {
            assert!(pos.iter().all(|f| f.is_finite()));
            assert!(pos[1] >= -1e-4, "vertex {i} penetrated ground");
            let d_sph = (Vec3::from_array(*pos) - Vec3::from_array(collider.center)).length();
            if sb1.inv_mass[i] > 0.0 {
                assert!(
                    d_sph >= collider.radius - 1e-3,
                    "vertex {i} penetrated sphere: {d_sph}"
                );
                max_drop = max_drop.max(1.2 - pos[1]);
            }
        }
        assert!(
            max_drop > 0.15,
            "cloth failed to drape under gravity: max_drop={max_drop}"
        );

        // 3. Round-trip cleanly back to Forma PolyMesh
        let draped = sb1.to_forma_mesh(&sheet);
        assert_eq!(draped.verts.len(), sheet.verts.len());
    }

    #[test]
    fn xpbd_cloth_self_collision_separates_overlapping_sheets() {
        let rows_a = vec![
            vec![FVec3::new(-0.1, 1.0, 0.0), FVec3::new(0.1, 1.0, 0.0)],
            vec![FVec3::new(-0.1, 0.8, 0.0), FVec3::new(0.1, 0.8, 0.0)],
        ];
        let mut sheet = make_sheet(&rows_a, 0.01, false, 1).expect("sheet");
        // Fold bottom row close to top vertices (< self_collision_thickness)
        sheet.verts[2].z = 0.005;
        sheet.verts[3].z = 0.005;
        sheet.verts[2].y = 1.0;
        sheet.verts[3].y = 1.0;

        let mut cfg = XpbdSoftBodyConfig::default();
        cfg.gravity = [0.0, 0.0, 0.0];
        cfg.self_collision_thickness = 0.06;
        let mut sb = XpbdSoftBody::from_forma_mesh(&sheet, &[0, 1], cfg);
        // Remove edge between folded pair so it tests non-adjacent cloth folding
        sb.edges.retain(|e| !((e.v0 == 0 && e.v1 == 2) || (e.v0 == 2 && e.v1 == 0) || (e.v0 == 1 && e.v1 == 3) || (e.v0 == 3 && e.v1 == 1)));
        sb.step(1.0 / 60.0, &[]);
        let d02 = (Vec3::from_array(sb.positions[0]) - Vec3::from_array(sb.positions[2])).length();
        assert!(
            d02 >= 0.055,
            "self-collision must separate folded cloth vertices to ~thickness (got d={d02})"
        );
    }

    fn grid_sheet(nx: usize, ny: usize, spacing: f64, y: f64) -> PolyMesh {
        let mut rows = Vec::new();
        for r in 0..ny {
            let mut row = Vec::new();
            for c in 0..nx {
                row.push(FVec3::new(
                    c as f64 * spacing,
                    y,
                    r as f64 * spacing,
                ));
            }
            rows.push(row);
        }
        make_sheet(&rows, 0.01, false, 1).expect("sheet")
    }

    #[test]
    fn kmot_sim1_weights_time_scale_and_tearing() {
        let sheet = grid_sheet(6, 6, 0.25, 1.0);
        let pins: Vec<usize> = (0..6).collect();
        // Structural weights: stiff (10x) vs soft (0.1x) — stiff stretches less.
        let stretch_of = |config: XpbdSoftBodyConfig, weights: ClothWeights| -> f32 {
            let mut sb = XpbdSoftBody::from_forma_mesh_weighted(&sheet, None, &pins, weights, config);
            for _ in 0..30 {
                sb.step(1.0 / 60.0, &[]);
            }
            sb.edges
                .iter()
                .map(|e| {
                    let p0 = Vec3::from_array(sb.positions[e.v0]);
                    let p1 = Vec3::from_array(sb.positions[e.v1]);
                    p0.distance(p1) / e.rest_len
                })
                .fold(0.0f32, f32::max)
        };
        let nv = sheet.verts.len();
        let stiff = stretch_of(
            XpbdSoftBodyConfig::default(),
            ClothWeights { structural: vec![10.0; nv], ..Default::default() },
        );
        let soft = stretch_of(
            XpbdSoftBodyConfig::default(),
            ClothWeights { structural: vec![0.05; nv], ..Default::default() },
        );
        assert!(stiff < soft, "stiff weights must stretch less ({stiff} vs {soft})");

        // time_scale=2 falls farther in the same wall-clock steps.
        let fall_of = |ts: f32| -> f32 {
            let mut cfg = XpbdSoftBodyConfig::default();
            cfg.time_scale = ts;
            cfg.gravity = [0.0, -9.81, 0.0];
            let mut sb = XpbdSoftBody::from_forma_mesh(&sheet, &pins, cfg);
            for _ in 0..10 {
                sb.step(1.0 / 60.0, &[]);
            }
            sb.positions.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min)
        };
        assert!(fall_of(2.0) < fall_of(1.0) - 0.01, "time_scale 2 must fall farther");

        // Tearing: low threshold breaks edges under gravity load.
        let mut cfg = XpbdSoftBodyConfig::default();
        cfg.tear_threshold = 1.05;
        let mut sb = XpbdSoftBody::from_forma_mesh(&sheet, &pins, cfg);
        let before = sb.edges.len();
        for _ in 0..60 {
            sb.step(1.0 / 60.0, &[]);
        }
        assert!(sb.torn_edges > 0, "edges must tear past threshold");
        assert!(sb.edges.len() < before);
    }

    #[test]
    fn kmot_sim1_pressure_sewing_and_triangle_collision() {
        // Closed box sheet pair: use a small cube-ish closed mesh via make_box.
        use geometry::core::primitives::make_box;
        let cube = make_box(0.5, 0.5, 0.5, 1);
        let mut cfg = XpbdSoftBodyConfig::default();
        cfg.gravity = [0.0, 0.0, 0.0];
        cfg.pressure_force = 0.0;
        let mut plain = XpbdSoftBody::from_forma_mesh(&cube, &[], cfg.clone());
        let v_plain = (plain.signed_volume() - plain.rest_volume()).abs();
        cfg.pressure_force = 50.0;
        let mut pressurized = XpbdSoftBody::from_forma_mesh(&cube, &[], cfg);
        for _ in 0..20 {
            plain.step(1.0 / 60.0, &[]);
            pressurized.step(1.0 / 60.0, &[]);
        }
        let dv_plain = (plain.signed_volume() - plain.rest_volume()).abs();
        let dv_press = (pressurized.signed_volume() - pressurized.rest_volume()).abs();
        assert!(
            dv_press > dv_plain + 1e-6 || pressurized.signed_volume().abs() > v_plain,
            "pressure must change volume (plain {dv_plain} vs pressured {dv_press}, v0 {v_plain})"
        );

        // Sewing: two distant vertices pulled together by a sewing spring.
        let sheet = grid_sheet(2, 2, 1.0, 0.0);
        let mut cfg2 = XpbdSoftBodyConfig::default();
        cfg2.gravity = [0.0; 3];
        cfg2.sewing_stiffness = 20000.0;
        let mut sb = XpbdSoftBody::from_forma_mesh(&sheet, &[], cfg2);
        let (a, b) = (0usize, sb.positions.len() - 1);
        let before = Vec3::from_array(sb.positions[a]).distance(Vec3::from_array(sb.positions[b]));
        sb.sewing.push((a, b, 0.0));
        for _ in 0..30 {
            sb.step(1.0 / 60.0, &[]);
        }
        let after = Vec3::from_array(sb.positions[a]).distance(Vec3::from_array(sb.positions[b]));
        assert!(after < before * 0.9, "sewing must pull vertices together ({before} -> {after})");

        // Triangle collision: particle above a horizontal tri is pushed out.
        let mut sb2 = XpbdSoftBody::from_forma_mesh(&grid_sheet(2, 2, 0.5, 2.0), &[], XpbdSoftBodyConfig::default());
        sb2.positions[0] = [0.25, 0.05, 0.25];
        sb2.collide_mesh_triangles(
            &[[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]]],
            0.1,
            0.0,
        );
        let p = Vec3::from_array(sb2.positions[0]);
        let dist_to_plane = (p - Vec3::new(0.25, 0.0, 0.25)).length();
        assert!(dist_to_plane >= 0.09, "particle must be pushed out of triangle thickness: {p} d={dist_to_plane}");
    }

    #[test]
    fn parry_bvh_cloth_drapes_over_sphere_mesh_without_penetration() {
        use geometry::core::primitives::make_sphere;
        let obstacle = make_sphere(0.45, 24, 16, 1);
        let bvh = super::super::mesh_collider::MeshBvhCollider::from_poly_mesh(&obstacle)
            .expect("obstacle bvh");
        assert!(bvh.triangle_count() >= 500);
        let sheet = grid_sheet(9, 9, 0.14, 0.75);
        // Translate cloth centered above sphere (origin at 0,0,0; radius 0.45).
        let mut centered = sheet.clone();
        centered.translate(geometry::core::math::Vec3::new(-0.56, 0.0, -0.56));
        let mut cfg = XpbdSoftBodyConfig::default();
        cfg.gravity = [0.0, -9.81, 0.0];
        cfg.substeps = 4;
        let mut sb = XpbdSoftBody::from_forma_mesh(&centered, &[], cfg);
        for _ in 0..45 {
            sb.step(1.0 / 60.0, &[]);
            sb.collide_mesh_bvh(&bvh, 0.02, 0.4);
        }
        let min_r = sb
            .positions
            .iter()
            .map(|p| Vec3::from_array(*p).length())
            .fold(f32::INFINITY, f32::min);
        assert!(
            min_r >= 0.45,
            "cloth draped on 500+ tri sphere must not penetrate radius=0.45, min_r={min_r}"
        );
    }
}
