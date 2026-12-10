//! BMesh-style operators: connect (`geometry::core::model::ops::connect`, parity G39 split).

use super::*;

/// Connects vertex pairs by splitting every face that contains both endpoints
/// along the new diagonal (Blender BMesh `connect` / `connect_pair` core;
/// pairs not sharing a face are an error).
pub fn connect_verts(
    mesh: &PolyMesh,
    pairs: &[(usize, usize)],
    op_id: u32,
) -> Result<PolyMesh, String> {
    let mut out = mesh.clone();
    for &(a, b) in pairs {
        if a >= out.verts.len() || b >= out.verts.len() || a == b {
            return Err(format!("[CHECK] connect_verts pair ({a}, {b}) invalid"));
        }
        let mut connected = false;
        let mut new_faces: Vec<Face> = Vec::new();
        for face in &out.faces.clone() {
            if face.verts.contains(&a) && face.verts.contains(&b) {
                if let Some((p1, p2)) = op_split_loop(&face.verts, a, b) {
                    if let (Some(s1), Some(s2)) = (op_clean_loop(p1), op_clean_loop(p2)) {
                        let uv_map = op_uv_map(face);
                        new_faces.push(op_make_face(face, s1, op_id, &uv_map));
                        new_faces.push(op_make_face(face, s2, op_id, &uv_map));
                        connected = true;
                        continue;
                    }
                }
            }
            new_faces.push(face.clone());
        }
        if !connected {
            return Err(format!(
                "[CHECK] connect_verts pair ({a}, {b}) share no face to split"
            ));
        }
        out.faces = new_faces;
    }
    Ok(out)
}
/// Alias entry point for connecting explicit vertex pairs (Blender BMesh
/// `connect_pair`); semantics documented on [`connect_verts`].
pub fn connect_pair(
    mesh: &PolyMesh,
    pairs: &[(usize, usize)],
    op_id: u32,
) -> Result<PolyMesh, String> {
    connect_verts(mesh, pairs, op_id)
}
/// Connects concave corners within selected faces by triangulating faces that
/// have at least two concave corners (Blender BMesh `connect_concave`).
pub fn connect_concave(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut out = mesh.clone();
    let mut new_faces: Vec<Face> = Vec::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        if selected.contains(&fi) && op_concave_corners(mesh, face).len() >= 2 {
            let uv_map = op_uv_map(face);
            for tri in op_triangulate_face(mesh, face) {
                new_faces.push(op_make_face(face, tri, op_id, &uv_map));
            }
        } else {
            new_faces.push(face.clone());
        }
    }
    out.faces = new_faces;
    Ok(out)
}
/// Triangulates selected non-planar faces through their local plane
/// (Blender BMesh `connect_nonplanar` connectivity equivalent).
pub fn connect_nonplanar(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut out = mesh.clone();
    let mut new_faces: Vec<Face> = Vec::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        if selected.contains(&fi)
            && face.verts.len() > 3
            && !op_is_planar(mesh, face, 1e-6)
        {
            let uv_map = op_uv_map(face);
            for tri in op_triangulate_face(mesh, face) {
                new_faces.push(op_make_face(face, tri, op_id, &uv_map));
            }
        } else {
            new_faces.push(face.clone());
        }
    }
    out.faces = new_faces;
    Ok(out)
}
/// Connects an ordered chain of vertices with face splits along consecutive
/// pairs (Blender BMesh flow `curve_edge_loops_between_selected`: the ordered
/// vertex sequence is the curve; each consecutive pair must share a face).
pub fn curve_edge_loops_between_selected(
    mesh: &PolyMesh,
    vert_indices: &[usize],
    op_id: u32,
) -> Result<PolyMesh, String> {
    if vert_indices.len() < 2 {
        return Err("[CHECK] curve_edge_loops_between_selected needs at least 2 verts".into());
    }
    let pairs: Vec<(usize, usize)> = vert_indices.windows(2).map(|w| (w[0], w[1])).collect();
    connect_verts(mesh, &pairs, op_id)
}
/// Bridges two equal-length vertex loops with a quad strip (Blender BMesh
/// `fill_edgeloop`); the second loop is reversed when that is shorter overall.
pub fn fill_edgeloop(
    mesh: &PolyMesh,
    loop_a: &[usize],
    loop_b: &[usize],
    op_id: u32,
) -> Result<PolyMesh, String> {
    if loop_a.is_empty() || loop_a.len() != loop_b.len() {
        return Err(format!(
            "[CHECK] fill_edgeloop loops must be non-empty and equal length ({} vs {})",
            loop_a.len(),
            loop_b.len()
        ));
    }
    let mut out = mesh.clone();
    let n = loop_a.len();
    let forward: f64 = (0..n)
        .map(|i| {
            (out.verts[loop_a[i]] - out.verts[loop_b[i]])
                .len()
        })
        .sum();
    let reversed: f64 = (0..n)
        .map(|i| (out.verts[loop_a[i]] - out.verts[loop_b[n - 1 - i]]).len())
        .sum();
    let flipped = reversed < forward;
    for i in 0..n {
        let a0 = loop_a[i];
        let a1 = loop_a[(i + 1) % n];
        let b0 = if flipped { loop_b[n - 1 - i] } else { loop_b[i] };
        let b1 = if flipped {
            loop_b[n - 1 - ((i + 1) % n)]
        } else {
            loop_b[(i + 1) % n]
        };
        if let Some(loop4) = op_clean_loop(vec![a0, a1, b1, b0]) {
            out.add_face(loop4, op_id, None);
        }
    }
    Ok(out)
}
/// Creates quad faces from 4-cycles in the selected edge graph (Blender
/// BMesh `edgenet`): every pair of vertices with two distinct common
/// neighbors that are not already face-mates yields one quad.
pub fn edgenet_faces(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let edges: BTreeSet<(usize, usize)> = sel.select(mesh).into_iter().collect();
    let mut adjacency: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); mesh.verts.len()];
    for &(a, b) in &edges {
        if a < adjacency.len() && b < adjacency.len() {
            adjacency[a].insert(b);
            adjacency[b].insert(a);
        }
    }
    let existing: BTreeSet<BTreeSet<usize>> = mesh
        .faces
        .iter()
        .map(|f| f.verts.iter().copied().collect())
        .collect();
    let mut out = mesh.clone();
    let mut added: BTreeSet<BTreeSet<usize>> = BTreeSet::new();
    for a in 0..mesh.verts.len() {
        for c in (a + 1)..mesh.verts.len() {
            let common: Vec<usize> = adjacency[a].intersection(&adjacency[c]).copied().collect();
            if common.len() < 2 {
                continue;
            }
            for i in 0..common.len() {
                for j in (i + 1)..common.len() {
                    // Only emit cycles whose four edges are all selected (common neighbors guarantee a-b, a-d, c-b, c-d).
                    let quad = [a, common[i], c, common[j]];
                    let key: BTreeSet<usize> = quad.iter().copied().collect();
                    if key.len() != 4 || existing.contains(&key) || !added.insert(key) {
                        continue;
                    }
                    out.add_face(smallvec![quad[0], quad[1], quad[2], quad[3]], op_id, None);
                }
            }
        }
    }
    Ok(out)
}
