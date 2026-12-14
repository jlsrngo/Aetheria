//! Mesh -> GP conversion and bake helpers (kernel K-GP23 / C9):
//! boundary-loop extraction from a `PolyMesh` (edges used by exactly
//! one face, directed by face winding, stitched into loops).

use crate::core::math::Vec3;
use crate::core::PolyMesh;
use std::collections::HashMap;

/// Extracts boundary loops of a mesh as point sequences (no duplicated
/// closing point). Non-manifold junctions are stitched greedily.
pub fn gp_mesh_boundary_loops(mesh: &PolyMesh) -> Vec<Vec<Vec3>> {
    // Count directed edges; boundary = directed edge whose reverse is absent.
    let mut directed: HashMap<(usize, usize), usize> = HashMap::new();
    for face in &mesh.faces {
        let n = face.verts.len();
        if n < 3 {
            continue;
        }
        for i in 0..n {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % n];
            if a == b {
                continue;
            }
            *directed.entry((a, b)).or_insert(0) += 1;
        }
    }
    let mut edges: Vec<(usize, usize)> = Vec::new();
    for (&(a, b), &count) in &directed {
        if count > 0 && !directed.contains_key(&(b, a)) {
            edges.push((a, b));
        }
    }
    // Stitch directed boundary edges into loops.
    let mut by_start: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, &(a, _)) in edges.iter().enumerate() {
        by_start.entry(a).or_default().push(i);
    }
    let mut used = vec![false; edges.len()];
    let mut loops = Vec::new();
    for s in 0..edges.len() {
        if used[s] {
            continue;
        }
        let mut ring: Vec<usize> = Vec::new();
        let mut cur = s;
        loop {
            if used[cur] {
                break;
            }
            used[cur] = true;
            ring.push(edges[cur].0);
            let end = edges[cur].1;
            match by_start.get(&end).and_then(|v| v.iter().copied().find(|&i| !used[i])) {
                Some(next) => {
                    if next == s {
                        break;
                    }
                    cur = next;
                }
                None => break,
            }
            if ring.len() > edges.len() + 1 {
                break;
            }
        }
        if ring.len() >= 3 {
            loops.push(
                ring
                    .iter()
                    .filter_map(|&vi| mesh.verts.get(vi).copied())
                    .collect(),
            );
        }
    }
    loops
}

/// Extracts boundary, non-manifold, and sharp crease edges (`dihedral >= crease_deg`)
/// from a `PolyMesh` and stitches maximal chains/loops into GP strokes.
/// Unlike [`gp_mesh_boundary_loops`], closed meshes with sharp edges (e.g. a box)
/// produce non-empty crease/edge strokes.
pub fn gp_mesh_crease_and_silhouette_loops(mesh: &PolyMesh, crease_deg: f64) -> Vec<Vec<Vec3>> {
    let mut edge_faces: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let n = face.verts.len();
        if n < 3 {
            continue;
        }
        for i in 0..n {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % n];
            if a == b {
                continue;
            }
            let key = if a < b { (a, b) } else { (b, a) };
            edge_faces.entry(key).or_default().push(fi);
        }
    }
    let normals: Vec<Vec3> = (0..mesh.faces.len()).map(|fi| mesh.face_normal(fi)).collect();
    let cos_thresh = crease_deg.clamp(0.0, 180.0).to_radians().cos();

    let mut feature_edges: Vec<(usize, usize)> = Vec::new();
    let mut keys: Vec<(usize, usize)> = edge_faces.keys().copied().collect();
    keys.sort_unstable();
    for key in keys {
        let faces = &edge_faces[&key];
        let keep = if faces.len() == 1 || faces.len() > 2 {
            true
        } else if faces.len() == 2 {
            let n0 = normals[faces[0]];
            let n1 = normals[faces[1]];
            if n0.len_sq() > 1e-12 && n1.len_sq() > 1e-12 {
                n0.dot(n1).clamp(-1.0, 1.0) <= cos_thresh
            } else {
                false
            }
        } else {
            false
        };
        if keep {
            feature_edges.push(key);
        }
    }
    if feature_edges.is_empty() {
        return Vec::new();
    }

    let mut adj: HashMap<usize, Vec<usize>> = HashMap::new();
    for (ei, &(a, b)) in feature_edges.iter().enumerate() {
        adj.entry(a).or_default().push(ei);
        adj.entry(b).or_default().push(ei);
    }

    let other_end = |ei: usize, v: usize| -> usize {
        let (a, b) = feature_edges[ei];
        if a == v { b } else { a }
    };

    let mut used = vec![false; feature_edges.len()];
    let mut strokes: Vec<Vec<Vec3>> = Vec::new();
    let mut verts: Vec<usize> = adj.keys().copied().collect();
    verts.sort_unstable();

    // Pass 1: open chains between junction/endpoint vertices (deg != 2).
    for &start in &verts {
        if adj[&start].len() == 2 {
            continue;
        }
        for &ei in &adj[&start] {
            if used[ei] {
                continue;
            }
            used[ei] = true;
            let mut chain = vec![start];
            let mut cur = other_end(ei, start);
            chain.push(cur);
            while adj[&cur].len() == 2 {
                let next_ei = adj[&cur].iter().copied().find(|&e| !used[e]);
                let Some(ne) = next_ei else { break };
                used[ne] = true;
                cur = other_end(ne, cur);
                if cur == start {
                    break;
                }
                chain.push(cur);
            }
            let pts: Vec<Vec3> = chain
                .iter()
                .filter_map(|&vi| mesh.verts.get(vi).copied())
                .collect();
            if pts.len() >= 2 {
                strokes.push(pts);
            }
        }
    }

    // Pass 2: closed degree-2 crease/boundary loops (no duplicated closing point).
    for &start in &verts {
        for &ei in &adj[&start] {
            if used[ei] {
                continue;
            }
            used[ei] = true;
            let mut ring = vec![start];
            let mut cur = other_end(ei, start);
            while cur != start {
                ring.push(cur);
                let next_ei = adj[&cur].iter().copied().find(|&e| !used[e]);
                let Some(ne) = next_ei else { break };
                used[ne] = true;
                cur = other_end(ne, cur);
            }
            let pts: Vec<Vec3> = ring
                .iter()
                .filter_map(|&vi| mesh.verts.get(vi).copied())
                .collect();
            if pts.len() >= 3 {
                strokes.push(pts);
            }
        }
    }

    strokes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::make_box;

    #[test]
    fn boundary_loops_open_box_and_closed_box() {
        // Closed box: no boundary.
        let closed = make_box(2.0, 2.0, 2.0, 0);
        assert!(gp_mesh_boundary_loops(&closed).is_empty(), "closed mesh has no boundary");
        // Single quad face: one loop of 4 points.
        let mut open = PolyMesh::new();
        open.verts = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ];
        open.faces
            .push(crate::core::model::mesh::Face::new([0, 1, 2, 3], 0, 0));
        let loops = gp_mesh_boundary_loops(&open);
        assert_eq!(loops.len(), 1);
        assert_eq!(loops[0].len(), 4);
    }

    #[test]
    fn crease_and_silhouette_loops_extracts_closed_box_edges() {
        let closed = make_box(2.0, 2.0, 2.0, 0);
        let strokes = gp_mesh_crease_and_silhouette_loops(&closed, 30.0);
        assert_eq!(strokes.len(), 12, "closed box has 12 sharp 90-degree edges");
        assert!(strokes.iter().all(|s| s.len() == 2));

        // High threshold (> 90 deg) yields no sharp creases on an axis-aligned box.
        assert!(gp_mesh_crease_and_silhouette_loops(&closed, 100.0).is_empty());
    }
}
