//! Light tree (`render-cpu`, roadmap M38) — hierarchical energy-proportional light
//! selection for direct-light sampling (Blender Cycles light-tree equivalent).
//!
//! Lights are organized into a binary tree by recursive median splits on the axis of
//! greatest position spread; each node stores total energy. Sampling descends choosing
//! children with probability proportional to their energy, so a leaf's selection pdf is
//! exactly `energy_i / total_energy` regardless of tree shape. This is the data
//! structure a many-light path tracer uses to pick lights in O(log n); path-direction
//! guiding (PDF on the path side) builds on the same energy bookkeeping.

use crate::ir::{Light, Vec3};

/// Energy record consumed by the light tree (decoupled from the full `Light` IR type).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LightEnergy {
    pub position: Vec3,
    /// Radiant power proxy (>= 0). Zero-energy lights are selectable only at pdf 0.
    pub energy: f64,
    /// Sphere radius for solid-angle estimates (`0` = point light).
    pub radius: f64,
}

/// Derives tree energies from scene lights: `power * mean(color)`, radius 0 (points).
pub fn energies_from_lights(lights: &[Light]) -> Vec<LightEnergy> {
    lights
        .iter()
        .map(|l| {
            let lum = ((l.color.x + l.color.y + l.color.z) / 3.0).max(0.0) as f64;
            LightEnergy {
                position: l.pos,
                energy: (l.power.max(0.0) as f64) * lum,
                radius: 0.0,
            }
        })
        .collect()
}

#[derive(Debug, Clone)]
enum Node {
    Leaf(usize, f64),
    Branch {
        energy: f64,
        left: Box<Node>,
        right: Box<Node>,
    },
}

/// Energy-proportional binary light tree.
#[derive(Debug, Clone)]
pub struct LightTree {
    root: Option<Box<Node>>,
    pub total_energy: f64,
    pub light_count: usize,
}

impl LightTree {
    /// Builds a tree over `energies` (indices refer to the input slice order).
    pub fn build(energies: &[LightEnergy]) -> Result<Self, String> {
        if energies.is_empty() {
            return Err("[CHECK] Light tree needs at least one light".into());
        }
        for (i, e) in energies.iter().enumerate() {
            if !e.energy.is_finite() || e.energy < 0.0 || !e.radius.is_finite() || e.radius < 0.0 {
                return Err(format!("[CHECK] Light {i} has invalid energy/radius"));
            }
            if !(e.position.x.is_finite() && e.position.y.is_finite() && e.position.z.is_finite()) {
                return Err(format!("[CHECK] Light {i} position is NaN/Inf"));
            }
        }
        let total: f64 = energies.iter().map(|e| e.energy).sum();
        if !(total > 0.0) {
            return Err("[CHECK] Light tree total energy must be positive".into());
        }
        let mut indices: Vec<usize> = (0..energies.len()).collect();
        let root = build_node(&mut indices, energies);
        Ok(Self {
            root: Some(Box::new(root)),
            total_energy: total,
            light_count: energies.len(),
        })
    }

    pub fn is_empty(&self) -> bool {
        self.root.is_none()
    }

    /// Picks a light with a uniform `u` in `[0, 1)`; returns `(index, selection_pdf)`.
    pub fn pick(&self, u: f64) -> Option<(usize, f64)> {
        if !u.is_finite() {
            return None;
        }
        let mut u = u.clamp(0.0, 1.0 - f64::EPSILON);
        let mut node = self.root.as_ref()?;
        let mut pdf = 1.0f64;
        loop {
            match &**node {
                Node::Leaf(idx, _) => return Some((*idx, pdf)),
                Node::Branch { energy, left, right } => {
                    let le = node_energy(left);
                    let right_energy = energy - le;
                    let p_left = if *energy > 0.0 { le / *energy } else { 0.5 };
                    if u < p_left {
                        let denom = p_left.max(1e-300);
                        u /= denom;
                        pdf *= denom;
                        node = left;
                    } else {
                        let denom = (1.0 - p_left).max(1e-300);
                        u = (u - p_left) / denom;
                        pdf *= denom;
                        let _ = right_energy;
                        node = right;
                    }
                }
            }
        }
    }

    /// Selection pdf of one light (0 when the index is not in the tree).
    pub fn pdf_of(&self, index: usize) -> f64 {
        match self.root.as_ref() {
            None => 0.0,
            Some(root) => pdf_in_node(root, index, 1.0),
        }
    }
}

fn pdf_in_node(node: &Node, index: usize, accumulated: f64) -> f64 {
    match node {
        Node::Leaf(idx, _) => {
            if *idx == index {
                accumulated
            } else {
                0.0
            }
        }
        Node::Branch { energy, left, right } => {
            if *energy <= 0.0 {
                return 0.0;
            }
            let left_energy = node_energy(left);
            let p_left = left_energy / *energy;
            let from_left = pdf_in_node(left, index, accumulated * p_left);
            if from_left > 0.0 {
                from_left
            } else {
                pdf_in_node(right, index, accumulated * (1.0 - p_left))
            }
        }
    }
}

fn node_energy(node: &Node) -> f64 {
    match node {
        Node::Leaf(_, energy) => *energy,
        Node::Branch { energy, .. } => *energy,
    }
}

fn build_node(indices: &mut [usize], energies: &[LightEnergy]) -> Node {
    if indices.len() == 1 {
        return Node::Leaf(indices[0], energies[indices[0]].energy);
    }
    // Axis of greatest position spread.
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for &i in indices.iter() {
        let p = energies[i].position;
        min[0] = min[0].min(p.x as f64);
        min[1] = min[1].min(p.y as f64);
        min[2] = min[2].min(p.z as f64);
        max[0] = max[0].max(p.x as f64);
        max[1] = max[1].max(p.y as f64);
        max[2] = max[2].max(p.z as f64);
    }
    let spreads = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
    let axis = if spreads[0] >= spreads[1] && spreads[0] >= spreads[2] {
        0
    } else if spreads[1] >= spreads[2] {
        1
    } else {
        2
    };
    let coord = |i: usize| match axis {
        0 => energies[i].position.x as f64,
        1 => energies[i].position.y as f64,
        _ => energies[i].position.z as f64,
    };
    indices.sort_by(|&a, &b| coord(a).total_cmp(&coord(b)).then_with(|| a.cmp(&b)));
    let mid = indices.len() / 2;
    let (left_slice, right_slice) = indices.split_at_mut(mid);
    let left = build_node(left_slice, energies);
    let right = build_node(right_slice, energies);
    let energy: f64 = indices.iter().map(|&i| energies[i].energy).sum();
    // Note: `indices` here still holds all indices of this subtree.
    Node::Branch {
        energy,
        left: Box::new(left),
        right: Box::new(right),
    }
}

/// Solid angle subtended by a sphere of `radius` at `distance` (`2π(1 - cosθ)` form).
pub fn solid_angle(radius: f64, distance: f64) -> f64 {
    if !(radius > 0.0) || !(distance > 0.0) {
        return 0.0;
    }
    let ratio = (radius / distance).clamp(0.0, 1.0);
    let cos_theta = (1.0 - ratio * ratio).sqrt();
    2.0 * std::f64::consts::PI * (1.0 - cos_theta)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn energies(list: &[(f32, f32, f32, f64)]) -> Vec<LightEnergy> {
        list.iter()
            .map(|&(x, y, z, e)| LightEnergy {
                position: Vec3::new(x, y, z),
                energy: e,
                radius: 0.0,
            })
            .collect()
    }

    #[test]
    fn leaf_pdfs_are_energy_proportional() {
        let lights = energies(&[
            (0.0, 0.0, 0.0, 1.0),
            (2.0, 0.0, 0.0, 1.0),
            (4.0, 0.0, 0.0, 2.0),
            (6.0, 0.0, 0.0, 4.0),
        ]);
        let tree = LightTree::build(&lights).unwrap();
        assert_eq!(tree.light_count, 4);
        assert!((tree.total_energy - 8.0).abs() < 1e-12);
        let expected = [1.0 / 8.0, 1.0 / 8.0, 2.0 / 8.0, 4.0 / 8.0];
        for (i, want) in expected.iter().enumerate() {
            let pdf = tree.pdf_of(i);
            assert!((pdf - want).abs() < 1e-12, "light {i} pdf {pdf} != {want}");
        }
        assert_eq!(tree.pdf_of(99), 0.0);
    }

    #[test]
    fn pick_frequencies_match_energies() {
        let lights = energies(&[
            (0.0, 0.0, 0.0, 1.0),
            (3.0, 1.0, 0.0, 3.0),
            (1.0, 4.0, 2.0, 4.0),
        ]);
        let tree = LightTree::build(&lights).unwrap();
        let n = 20000usize;
        let mut counts = [0usize; 3];
        for k in 0..n {
            let u = (k as f64 + 0.5) / n as f64;
            let (idx, pdf) = tree.pick(u).unwrap();
            assert!(pdf > 0.0);
            counts[idx] += 1;
        }
        let shares = [1.0 / 8.0, 3.0 / 8.0, 4.0 / 8.0];
        for i in 0..3 {
            let freq = counts[i] as f64 / n as f64;
            assert!((freq - shares[i]).abs() < 0.02, "light {i} freq {freq} vs {}", shares[i]);
        }
        assert_eq!(tree.pick(0.0).unwrap().0, tree.pick(0.0).unwrap().0, "deterministic pick");
    }

    #[test]
    fn energies_from_scene_lights_and_solid_angle() {
        let a = Light::area_rect("a", Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0), 1.0, 1.0, Vec3::ONE, 10.0);
        let b = Light::area_rect("b", Vec3::new(5.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0), 1.0, 1.0, Vec3::new(1.0, 1.0, 1.0), 30.0);
        let mapped = energies_from_lights(&[a, b]);
        assert!((mapped[0].energy - 10.0).abs() < 1e-9);
        assert!((mapped[1].energy - 30.0).abs() < 1e-9);
        let tree = LightTree::build(&mapped).unwrap();
        assert!((tree.pdf_of(1) - 0.75).abs() < 1e-12);

        assert!((solid_angle(1.0, 2.0) - 2.0 * std::f64::consts::PI * (1.0 - (0.75f64).sqrt())).abs() < 1e-12);
        assert_eq!(solid_angle(0.0, 1.0), 0.0);
        assert!(LightTree::build(&[]).is_err());
        assert!(LightTree::build(&energies(&[(0.0, 0.0, 0.0, 0.0)])).is_err());
        assert!(LightTree::build(&energies(&[(0.0, 0.0, 0.0, -1.0)])).is_err());
    }
}
