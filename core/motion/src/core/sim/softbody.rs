
use super::force_fields::{eval_force_fields, EffectedPoint, ForceFieldSpec};
use glam::Vec3;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SpringKind {
    Edge,
    Bend,
    StiffQuad,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BodySpring {
    pub v1: usize,
    pub v2: usize,
    pub rest_len: f32,
    pub kind: SpringKind,
    pub weight: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SoftBodyConfig {
    pub pull: f32,
    pub push: f32,
    pub damping: f32,
    pub goal_spring: f32,
    pub goal_friction: f32,
    pub min_goal: f32,
    pub max_goal: f32,
    pub goal_snap: f32,
    pub bend_stiffness: f32,
    pub shear_stiffness: f32,
    pub media_friction: f32,
    pub gravity: [f32; 3],
    pub substeps: usize,
    pub mass: f32,
}

impl Default for SoftBodyConfig {
    fn default() -> Self {
        Self {
            pull: 0.5,
            push: 0.5,
            damping: 0.0,
            goal_spring: 0.5,
            goal_friction: 0.0,
            min_goal: 0.0,
            max_goal: 1.0,
            goal_snap: 0.999,
            bend_stiffness: 0.5,
            shear_stiffness: 0.5,
            media_friction: 0.0,
            gravity: [0.0, -9.81, 0.0],
            substeps: 2,
            mass: 1.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SoftBody {
    pub positions: Vec<Vec3>,
    pub velocities: Vec<Vec3>,
    pub orig: Vec<Vec3>,
    pub prev_goal: Vec<Vec3>,
    pub springs: Vec<BodySpring>,
    #[serde(default)]
    pub goal_weights: Vec<f32>,
    #[serde(default)]
    pub spring_weights: Vec<f32>,
    #[serde(default)]
    pub mass_weights: Vec<f32>,
    pub config: SoftBodyConfig,
}

fn spring_k(k: f32) -> f32 {
    let k = k.clamp(-8.0, 0.999_999);
    1.0 / (1.0 - k) - 1.0
}

impl SoftBody {
    pub fn from_mesh(
        mesh: &geometry::core::PolyMesh,
        config: SoftBodyConfig,
        goal_weights: Vec<f32>,
        spring_weights: Vec<f32>,
        mass_weights: Vec<f32>,
    ) -> Self {
        let positions: Vec<Vec3> = mesh
            .verts
            .iter()
            .map(|v| Vec3::new(v.x as f32, v.y as f32, v.z as f32))
            .collect();
        let nv = positions.len();
        let weight_at = |w: &[f32], i: usize, d: f32| w.get(i).copied().filter(|v| v.is_finite()).unwrap_or(d);
        let mut springs: Vec<BodySpring> = Vec::new();
        let mut seen: std::collections::BTreeSet<(usize, usize)> = std::collections::BTreeSet::new();
        let mut push_spring = |a: usize, b: usize, kind: SpringKind, springs: &mut Vec<BodySpring>| {
            if a == b {
                return;
            }
            let key = (a.min(b), a.max(b));
            if !seen.insert(key) {
                return;
            }
            let rest = positions[a].distance(positions[b]);
            if rest < 1e-7 {
                return;
            }
            let w = 0.5 * (weight_at(&spring_weights, a, 1.0) + weight_at(&spring_weights, b, 1.0));
            springs.push(BodySpring { v1: a, v2: b, rest_len: rest, kind, weight: w });
        };
        let mut adj: Vec<Vec<usize>> = vec![Vec::new(); nv];
        for fi in 0..mesh.faces.len() {
            let f = &mesh.faces[fi];
            for tri in mesh.triangulate_face(fi) {
                for &(a, b) in &[(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
                    push_spring(a, b, SpringKind::Edge, &mut springs);
                    if !adj[a].contains(&b) {
                        adj[a].push(b);
                    }
                    if !adj[b].contains(&a) {
                        adj[b].push(a);
                    }
                }
            }
            if f.verts.len() == 4 {
                push_spring(f.verts[0], f.verts[2], SpringKind::StiffQuad, &mut springs);
                push_spring(f.verts[1], f.verts[3], SpringKind::StiffQuad, &mut springs);
            }
        }
        let bend_pairs: Vec<(usize, usize)> = {
            let mut pairs = Vec::new();
            for a in 0..nv {
                for &mid in &adj[a].clone() {
                    for &c in &adj[mid].clone() {
                        if c > a && !adj[a].contains(&c) {
                            pairs.push((a, c));
                        }
                    }
                }
            }
            pairs
        };
        for (a, b) in bend_pairs {
            push_spring(a, b, SpringKind::Bend, &mut springs);
        }
        Self {
            velocities: vec![Vec3::ZERO; nv],
            prev_goal: positions.clone(),
            orig: positions.clone(),
            positions,
            springs,
            goal_weights,
            spring_weights,
            mass_weights,
            config,
        }
    }

    fn final_goal(&self, i: usize) -> f32 {
        let g = self.goal_weights.get(i).copied().unwrap_or(0.0);
        let lo = self.config.min_goal;
        let hi = self.config.max_goal;
        (lo + g * (hi - lo).abs()).clamp(0.0, 1.0)
    }

    fn mass_at(&self, i: usize) -> f32 {
        let w = self.mass_weights.get(i).copied().filter(|v| v.is_finite()).unwrap_or(1.0);
        (self.config.mass * w).max(1e-6)
    }

    pub fn step(
        &mut self,
        dt: f32,
        goal_positions: Option<&[Vec3]>,
        fields: &[ForceFieldSpec],
        colliders: &[(Vec3, f32)],
        ground_y: Option<f32>,
    ) {
        if dt <= 1e-7 || self.positions.is_empty() {
            return;
        }
        let nv = self.positions.len();
        let goal: Vec<Vec3> = match goal_positions {
            Some(g) if g.len() == nv => g.to_vec(),
            _ => self.orig.clone(),
        };
        let substeps = self.config.substeps.clamp(1, 16) as f32;
        let h = dt / substeps;
        for _ in 0..(substeps as usize) {
            let mut forces: Vec<Vec3> = vec![Vec3::ZERO; nv];
            let gravity = Vec3::from_array(self.config.gravity);
            for i in 0..nv {
                let gw = self.final_goal(i);
                if gw >= self.config.goal_snap {
                    self.positions[i] = goal[i];
                    self.velocities[i] = (goal[i] - self.prev_goal[i]) / h;
                    continue;
                }
                let has_goal = gw > 0.0 && self.config.goal_spring != 0.0;
                if has_goal {
                    let m = self.mass_at(i);
                    let ts = 18.6_f32;
                    let raw_ks = spring_k(gw * self.config.goal_spring) * (ts * ts);
                    let ks = raw_ks / (1.0 + raw_ks * h * h / m);
                    forces[i] += -ks * (self.positions[i] - goal[i]);
                    let vel_goal = (goal[i] - self.prev_goal[i]) / h;
                    let kd = self.config.goal_friction;
                    forces[i] -= kd * (self.velocities[i] - vel_goal);
                }
                let grav_scale = if has_goal { 0.01 * (18.6_f32 * 18.6_f32) } else { 1.0 };
                forces[i] += gravity * (self.mass_at(i) * grav_scale);
                if self.config.media_friction != 0.0 {
                    forces[i] -= self.velocities[i] * (self.config.media_friction * self.mass_at(i));
                }
                if !fields.is_empty() {
                    let ep = EffectedPoint {
                        position: self.positions[i],
                        velocity: self.velocities[i],
                        size: 0.0,
                        charge: 1.0,
                    };
                    forces[i] += eval_force_fields(fields, &ep, h, 0.0) * self.mass_at(i);
                }
            }
            for sp in &self.springs {
                let (a, b) = (sp.v1, sp.v2);
                let dir = self.positions[a] - self.positions[b];
                let dist = dir.length().max(1e-9);
                let diru = dir / dist;
                let iks = if sp.rest_len < dist {
                    spring_k(self.config.pull)
                } else {
                    spring_k(self.config.push)
                };
                let mut ff = if sp.rest_len > 0.0 { iks / sp.rest_len } else { iks };
                let kw = sp.weight.powi(4);
                ff *= match sp.kind {
                    SpringKind::Edge => kw,
                    SpringKind::Bend => self.config.bend_stiffness * kw,
                    SpringKind::StiffQuad => self.config.shear_stiffness * self.config.shear_stiffness * kw,
                };
                let f = diru * ((sp.rest_len - dist) * ff);
                forces[a] += f;
                forces[b] -= f;
                let kd = self.config.damping;
                if kd != 0.0 {
                    let proj = (self.velocities[a] - self.velocities[b]).dot(diru);
                    let df = diru * (-kd * proj);
                    forces[a] += df;
                    forces[b] -= df;
                }
            }
            for i in 0..nv {
                if self.final_goal(i) >= self.config.goal_snap {
                    continue;
                }
                let m = self.mass_at(i);
                self.velocities[i] += forces[i] / m * h;
                self.positions[i] += self.velocities[i] * h;
                if !self.positions[i].is_finite() {
                    self.positions[i] = goal[i];
                    self.velocities[i] = Vec3::ZERO;
                }
            }
            for i in 0..nv {
                if self.final_goal(i) >= self.config.goal_snap {
                    continue;
                }
                let mut p = self.positions[i];
                for &(center, radius) in colliders {
                    let rel = p - center;
                    let d = rel.length();
                    if d < radius && d > 1e-9 {
                        p = center + rel / d * radius;
                    }
                }
                if let Some(gy) = ground_y {
                    if p.y < gy {
                        p.y = gy;
                    }
                }
                self.positions[i] = p;
            }
        }
        self.prev_goal = goal;
    }

    pub fn to_mesh(&self, template: &geometry::core::PolyMesh) -> geometry::core::PolyMesh {
        let mut out = template.clone();
        for (dst, src) in out.verts.iter_mut().zip(self.positions.iter()) {
            *dst = geometry::core::math::Vec3::new(src.x as f64, src.y as f64, src.z as f64);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geometry::core::primitives::make_sheet;
    use glam::Vec3 as GVec3;

    fn test_sheet() -> geometry::core::PolyMesh {
        let mut rows = Vec::new();
        for r in 0..5 {
            let mut row = Vec::new();
            for c in 0..5 {
                row.push(geometry::core::math::Vec3::new(
                    (c as f64 - 2.0) * 0.3,
                    1.5,
                    (r as f64 - 2.0) * 0.3,
                ));
            }
            rows.push(row);
        }
        make_sheet(&rows, 0.01, false, 1).expect("sheet")
    }

    #[test]
    fn kmot_sim2_goal_spring_jiggle_and_snap() {
        let mesh = test_sheet();
        let nv = mesh.verts.len();
        let cfg = SoftBodyConfig { gravity: [0.0, 0.0, 0.0], goal_spring: 0.5, ..Default::default() };
        let mut sb = SoftBody::from_mesh(&mesh, cfg, vec![0.5; nv], vec![], vec![]);
        assert!(!sb.springs.is_empty());
        for p in sb.positions.iter_mut() {
            p.x += 0.5;
        }
        let before: f32 = sb
            .positions
            .iter()
            .zip(sb.orig.iter())
            .map(|(a, b)| a.distance(*b))
            .sum();
        for _ in 0..240 {
            sb.step(1.0 / 60.0, None, &[], &[], Some(0.0));
        }
        let after: f32 = sb
            .positions
            .iter()
            .zip(sb.orig.iter())
            .map(|(a, b)| a.distance(*b))
            .sum();
        assert!(after < before * 0.8, "goal spring must recover ({before} -> {after})");

        let mut sb2 = SoftBody::from_mesh(
            &mesh,
            SoftBodyConfig { gravity: [0.0, 0.0, 0.0], ..Default::default() },
            vec![1.0; nv],
            vec![],
            vec![],
        );
        let shifted: Vec<Vec3> = sb2.orig.iter().map(|p| *p + Vec3::new(0.3, 0.0, 0.0)).collect();
        sb2.step(1.0 / 60.0, Some(&shifted), &[], &[], None);
        let err: f32 = sb2
            .positions
            .iter()
            .zip(shifted.iter())
            .map(|(a, b)| a.distance(*b))
            .sum();
        assert!(err < 1e-5, "snap goal must follow exactly, err={err}");

        let mut sb3 = SoftBody::from_mesh(
            &mesh,
            SoftBodyConfig::default(),
            vec![0.0; nv],
            vec![],
            vec![],
        );
        let y0 = sb3.positions[0].y;
        for _ in 0..30 {
            sb3.step(1.0 / 60.0, None, &[], &[], Some(-10.0));
        }
        assert!(sb3.positions[0].y < y0 - 0.1, "softbody must fall under gravity: {} -> {}", y0, sb3.positions[0].y);
        let _ = GVec3::ZERO;
    }
}
