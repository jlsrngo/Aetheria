//! Winding propagation and outward orientation repair.
use crate::math::Vec3;
use crate::mesh::Mesh;
use std::collections::{HashMap, VecDeque};

/// Propagate consistent triangle winding via dual-graph BFS per connected component,
/// then orient every closed component outward so signed volume is positive.
pub fn fix_normals(mesh: &mut Mesh) {
    let n = mesh.tris.len();
    if n == 0 {
        return;
    }
    // GLB splits vertices at shading seams. Join those corners for adjacency without
    // changing render vertices, UVs, or the topology of neighboring named parts.
    let mut topology = HashMap::new();
    let mut edge_tris = Vec::with_capacity(n);
    for (ti, tri) in mesh.tris.iter().enumerate() {
        let part = mesh.tri_part.get(ti).copied().unwrap_or_default();
        edge_tris.push(tri.map(|vi| {
            let p = mesh.verts[vi];
            let bits = |v: f64| if v == 0.0 { 0 } else { v.to_bits() };
            let key = (part, bits(p.x), bits(p.y), bits(p.z));
            let next = topology.len();
            *topology.entry(key).or_insert(next)
        }));
    }

    // Map undirected edge -> list of (tri_idx, directed_u, directed_v)
    let mut edge_map: HashMap<(usize, usize), Vec<(usize, usize, usize)>> =
        HashMap::with_capacity(n * 2);
    for (ti, &t) in edge_tris.iter().enumerate() {
        for (u, v) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let key = if u < v { (u, v) } else { (v, u) };
            edge_map.entry(key).or_default().push((ti, u, v));
        }
    }

    let mut open = vec![false; n];
    let mut adj: Vec<Vec<(usize, bool)>> = vec![Vec::new(); n];
    for list in edge_map.values() {
        if list.len() == 2 {
            let (t0, u0, v0) = list[0];
            let (t1, u1, v1) = list[1];
            // Consistent winding across a shared edge means opposite edge directions (u0==v1 && v0==u1).
            let same_dir = u0 == u1 && v0 == v1;
            adj[t0].push((t1, same_dir));
            adj[t1].push((t0, same_dir));
        } else {
            for &(ti, _, _) in list {
                open[ti] = true;
            }
        }
    }

    for neighbors in &mut adj {
        neighbors.sort_unstable();
    }

    let mut visited = vec![false; n];
    let mut flipped = vec![false; n];
    let mut q = VecDeque::new();

    for seed in 0..n {
        if visited[seed] {
            continue;
        }
        let mut comp = Vec::new();
        visited[seed] = true;
        q.push_back(seed);
        while let Some(u) = q.pop_front() {
            comp.push(u);
            for &(v, conflict) in &adj[u] {
                if !visited[v] {
                    visited[v] = true;
                    flipped[v] = flipped[u] ^ conflict;
                    q.push_back(v);
                }
            }
        }

        // Apply relative flips inside this component
        for &ti in &comp {
            if flipped[ti] {
                mesh.tris[ti].swap(1, 2);
                if mesh.uvs.len() == n {
                    mesh.uvs[ti].swap(1, 2);
                }
            }
        }

        // Signed volume only decides orientation for closed components.
        if comp.iter().any(|&ti| open[ti]) {
            continue;
        }
        // Compute translation-invariant component signed volume around component centroid
        let mut c_sum = Vec3::ZERO;
        for &ti in &comp {
            let t = mesh.tris[ti];
            c_sum = c_sum + mesh.verts[t[0]] + mesh.verts[t[1]] + mesh.verts[t[2]];
        }
        let origin = c_sum / ((comp.len() * 3).max(1) as f64);

        let mut vol6 = 0.0;
        for &ti in &comp {
            let t = mesh.tris[ti];
            let a = mesh.verts[t[0]] - origin;
            let b = mesh.verts[t[1]] - origin;
            let c = mesh.verts[t[2]] - origin;
            vol6 += a.dot(b.cross(c));
        }
        if vol6 < 0.0 {
            for &ti in &comp {
                mesh.tris[ti].swap(1, 2);
                if mesh.uvs.len() == n {
                    mesh.uvs[ti].swap(1, 2);
                }
            }
        }
    }
}
