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
}
