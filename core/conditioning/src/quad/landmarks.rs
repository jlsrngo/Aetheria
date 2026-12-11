//! Landmark-constrained quadrify (kernel parity §6): polyline landmark
//! curves lying on the mesh surface (eyelids, lips, jaw…) snapped to mesh
//! edges, which quad pairing and retopo edge flips must respect as hard
//! boundaries — no quad may merge across a constraint edge, and no flip may
//! remove one. This is an Aetheria domain need (Blender has no landmark
//! retopo); the pairing/flip machinery itself is unchanged.

use crate::math::Vec3;
use crate::mesh::Mesh;
use std::collections::BTreeSet;

use super::quadrify::{quadrify_mesh_constrained, quadrify_retopo_constrained};
use super::types::{QuadOptions, QuadReport};

type EdgeSet = BTreeSet<(usize, usize)>;

fn edge_key(a: usize, b: usize) -> (usize, usize) {
    if a < b { (a, b) } else { (b, a) }
}

/// Vertex adjacency from triangle edges, for landmark path snapping.
fn vertex_adjacency(mesh: &Mesh) -> Vec<BTreeSet<usize>> {
    let mut adj: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); mesh.verts.len()];
    for t in &mesh.tris {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            if a < adj.len() && b < adj.len() && a != b {
                adj[a].insert(b);
                adj[b].insert(a);
            }
        }
    }
    adj
}

/// Shortest path (by geometric edge length, ties by vertex index) between
/// two vertices over the mesh edge graph; `None` when disconnected.
fn shortest_path(mesh: &Mesh, adj: &[BTreeSet<usize>], from: usize, to: usize) -> Option<Vec<usize>> {
    let n = mesh.verts.len();
    let mut dist = vec![f64::INFINITY; n];
    let mut prev: Vec<Option<usize>> = vec![None; n];
    let mut done = vec![false; n];
    dist[from] = 0.0;
    loop {
        // O(V^2) extraction: landmark snapping runs on moderate meshes and
        // stays deterministic without a heap.
        let mut u: Option<usize> = None;
        let mut best = f64::INFINITY;
        for i in 0..n {
            if !done[i] && dist[i] < best {
                best = dist[i];
                u = Some(i);
            }
        }
        let u = u?;
        if u == to {
            break;
        }
        done[u] = true;
        for &w in &adj[u] {
            let nd = dist[u] + (mesh.verts[w] - mesh.verts[u]).len();
            if nd < dist[w] {
                dist[w] = nd;
                prev[w] = Some(u);
            }
        }
    }
    if dist[to].is_infinite() {
        return None;
    }
    let mut path = vec![to];
    let mut cur = to;
    while cur != from {
        cur = prev[cur]?;
        path.push(cur);
    }
    path.reverse();
    Some(path)
}

/// Snaps landmark curves (polylines on the surface) to mesh edges: every
/// curve point snaps to its nearest vertex, consecutive snapped pairs
/// become constraint edges — routed along the shortest mesh-edge path when
/// they are not directly connected. The returned edge set is what quad
/// pairing and retopo flips must preserve.
pub fn landmark_constraint_edges(
    mesh: &Mesh,
    landmark_curves: &[Vec<Vec3>],
) -> Result<EdgeSet, String> {
    if mesh.verts.is_empty() || mesh.tris.is_empty() {
        return Err("[CHECK] landmark constraints: mesh is empty".into());
    }
    if landmark_curves.is_empty() {
        return Err("[CHECK] landmark constraints: no landmark curves given".into());
    }
    for (ci, curve) in landmark_curves.iter().enumerate() {
        if curve.len() < 2 {
            return Err(format!(
                "[CHECK] landmark constraints: curve {ci} has fewer than 2 points"
            ));
        }
        if curve
            .iter()
            .any(|p| !(p.x.is_finite() && p.y.is_finite() && p.z.is_finite()))
        {
            return Err(format!(
                "[CHECK] landmark constraints: curve {ci} contains a non-finite point"
            ));
        }
    }
    let adj = vertex_adjacency(mesh);
    let snap = |p: Vec3| -> usize {
        let mut best = 0usize;
        let mut best_d = f64::INFINITY;
        for (i, v) in mesh.verts.iter().enumerate() {
            let d = (*v - p).len_sq();
            if d < best_d {
                best_d = d;
                best = i;
            }
        }
        best
    };
    let mut edges: EdgeSet = BTreeSet::new();
    for curve in landmark_curves {
        let snapped: Vec<usize> = curve.iter().map(|&p| snap(p)).collect();
        for pair in snapped.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if a == b {
                continue;
            }
            if adj[a].contains(&b) {
                edges.insert(edge_key(a, b));
            } else {
                let path = shortest_path(mesh, &adj, a, b).ok_or_else(|| {
                    "[CHECK] landmark constraints: curve segment crosses disconnected mesh components"
                        .to_string()
                })?;
                for w in path.windows(2) {
                    edges.insert(edge_key(w[0], w[1]));
                }
            }
        }
    }
    Ok(edges)
}

/// [`super::quadrify_mesh`] with landmark curves respected as quad
/// boundaries (see [`landmark_constraint_edges`]).
pub fn quadrify_mesh_with_landmarks(
    mesh: &Mesh,
    opts: QuadOptions,
    landmark_curves: &[Vec<Vec3>],
) -> Result<QuadReport, String> {
    let constraints = landmark_constraint_edges(mesh, landmark_curves)?;
    Ok(quadrify_mesh_constrained(mesh, opts, &constraints))
}

/// [`super::quadrify_retopo`] with landmark curves respected: constraint
/// edges are neither flipped during retopo alignment nor merged across
/// during pairing.
pub fn quadrify_retopo_with_landmarks(
    mesh: &mut Mesh,
    opts: QuadOptions,
    landmark_curves: &[Vec<Vec3>],
) -> Result<QuadReport, String> {
    let constraints = landmark_constraint_edges(mesh, landmark_curves)?;
    Ok(quadrify_retopo_constrained(mesh, opts, &constraints))
}
