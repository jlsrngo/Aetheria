//! Union-Find connected-component object-ID assignment.
use super::prelude::*;

struct DisjointSet {
    parent: Vec<usize>,
}

impl DisjointSet {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n).collect(),
        }
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra != rb {
            self.parent[rb] = ra;
        }
    }
}

/// Computes per-vertex connected-component IDs (`1..=K`) via Union-Find with spatial vertex
/// welding (`1e-5 * mesh_radius`) so UV-split seams stay merged while disconnected parts (e.g.
/// visor & bangs vs head) receive distinct Tier 3 `object_id`s.
pub fn compute_connected_component_ids(mesh: &MeshData) -> (Vec<u32>, u32) {
    let n = mesh.vertices.len();
    if n == 0 {
        return (Vec::new(), 0);
    }

    let mut min_p = [f32::INFINITY; 3];
    let mut max_p = [f32::NEG_INFINITY; 3];
    for v in &mesh.vertices {
        for c in 0..3 {
            min_p[c] = min_p[c].min(v.pos[c]);
            max_p[c] = max_p[c].max(v.pos[c]);
        }
    }
    let dx = max_p[0] - min_p[0];
    let dy = max_p[1] - min_p[1];
    let dz = max_p[2] - min_p[2];
    let radius = (0.5 * (dx * dx + dy * dy + dz * dz).sqrt()).max(1e-3);
    let weld_eps = (1e-5 * radius).max(1e-6);
    let inv_eps = 1.0 / weld_eps;

    let mut uf = DisjointSet::new(n);
    let mut weld_map: HashMap<[i64; 3], usize> = HashMap::with_capacity(n);
    for (idx, v) in mesh.vertices.iter().enumerate() {
        let key = [
            (v.pos[0] * inv_eps).round() as i64,
            (v.pos[1] * inv_eps).round() as i64,
            (v.pos[2] * inv_eps).round() as i64,
        ];
        if let Some(&first) = weld_map.get(&key) {
            uf.union(first, idx);
        } else {
            weld_map.insert(key, idx);
        }
    }

    for tri in mesh.indices.chunks_exact(3) {
        let a = tri[0] as usize;
        let b = tri[1] as usize;
        let c = tri[2] as usize;
        if a < n && b < n && c < n {
            uf.union(a, b);
            uf.union(b, c);
        }
    }

    let mut root_to_id: HashMap<usize, u32> = HashMap::new();
    let mut out = Vec::with_capacity(n);
    let mut next_id = 1u32;
    for i in 0..n {
        let r = uf.find(i);
        let id = *root_to_id.entry(r).or_insert_with(|| {
            let assigned = next_id;
            next_id += 1;
            assigned
        });
        out.push(id);
    }
    (out, next_id - 1)
}
