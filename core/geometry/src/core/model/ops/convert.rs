//! BMesh-style operators: convert (`geometry::core::model::ops::convert`, parity G39 split).

use super::*;

/// Converts face tessellation (Blender BMesh `mesh_convert` equivalent subset):
/// `"triangles"` fan-triangulates every face; `"quads"` greedily joins
/// coplanar adjacent triangle pairs into quads.
pub fn mesh_convert(
    mesh: &PolyMesh,
    target: &str,
    op_id: u32,
) -> Result<PolyMesh, String> {
    match target.trim().to_ascii_lowercase().as_str() {
        "triangles" | "triangle" | "tris" => {
            let mut out = mesh.clone();
            let mut new_faces: Vec<Face> = Vec::new();
            for face in &mesh.faces {
                let uv_map = op_uv_map(face);
                for tri in op_triangulate_face(mesh, face) {
                    new_faces.push(op_make_face(face, tri, op_id, &uv_map));
                }
            }
            out.faces = new_faces;
            Ok(out)
        }
        "quads" | "quad" => {
            // Join selected coplanar triangle pairs via the existing join core:
            // first triangulate, then join edges whose two faces are coplanar.
            let tris = mesh_convert(mesh, "triangles", op_id)?;
            let mut out = tris;
            let all_edges = EdgeSelector::All.select(&out);
            for edge in all_edges {
                let map = edge_face_map(&out);
                let Some(faces) = map.get(&edge) else { continue };
                if faces.len() != 2 {
                    continue;
                }
                let (f1, f2) = (faces[0], faces[1]);
                if out.faces[f1].verts.len() != 3 || out.faces[f2].verts.len() != 3 {
                    continue;
                }
                let n1 = op_face_normal(&out, &out.faces[f1].clone());
                let n2 = op_face_normal(&out, &out.faces[f2].clone());
                if n1.dot(n2) < 0.999 {
                    continue;
                }
                let Some(merged) = merge_face_pair(
                    &out.faces[f1].verts.clone(),
                    &out.faces[f2].verts.clone(),
                    edge,
                ) else {
                    continue;
                };
                if merged.len() != 4 {
                    continue;
                }
                let uv_map = {
                    let mut m = op_uv_map(&out.faces[f1].clone());
                    m.extend(op_uv_map(&out.faces[f2].clone()));
                    m
                };
                let merged_face = op_make_face(
                    &out.faces[f1].clone(),
                    merged.into_iter().collect(),
                    op_id,
                    &uv_map,
                );
                let (hi, lo) = if f1 > f2 { (f1, f2) } else { (f2, f1) };
                out.faces.remove(hi);
                out.faces[lo] = merged_face;
            }
            Ok(out)
        }
        other => Err(format!(
            "[CHECK] mesh_convert target '{other}' unsupported (expected triangles or quads)"
        )),
    }
}
/// Triangulates selected faces in their local plane (Blender BMesh
/// `triangulate`, selector-scoped).
pub fn triangulate_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut out = mesh.clone();
    let mut new_faces: Vec<Face> = Vec::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        if selected.contains(&fi) && face.verts.len() > 3 {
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
/// Merges selected coplanar triangle pairs back into quads — the inverse of
/// fan triangulation for simple cases (Blender BMesh `unsubdivide` subset:
/// greedy convex-quad pair merging over selected faces).
pub fn unsubdivide_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut out = mesh.clone();
    let edges: Vec<(usize, usize)> = crate::core::attributes::mesh_edge_list(&out);
    for edge in edges {
        let map = edge_face_map(&out);
        let Some(faces) = map.get(&edge) else { continue };
        if faces.len() != 2 || !faces.iter().all(|f| selected.contains(f)) {
            continue;
        }
        let (f1, f2) = (faces[0], faces[1]);
        if out.faces[f1].verts.len() != 3 || out.faces[f2].verts.len() != 3 {
            continue;
        }
        let n1 = op_face_normal(&out, &out.faces[f1].clone());
        let n2 = op_face_normal(&out, &out.faces[f2].clone());
        if n1.dot(n2) < 0.999 {
            continue;
        }
        let Some(merged) = merge_face_pair(
            &out.faces[f1].verts.clone(),
            &out.faces[f2].verts.clone(),
            edge,
        ) else {
            continue;
        };
        if merged.len() != 4 {
            continue;
        }
        let uv_map = {
            let mut m = op_uv_map(&out.faces[f1].clone());
            m.extend(op_uv_map(&out.faces[f2].clone()));
            m
        };
        let merged_face = op_make_face(
            &out.faces[f1].clone(),
            merged.into_iter().collect(),
            op_id,
            &uv_map,
        );
        let (hi, lo) = if f1 > f2 { (f1, f2) } else { (f2, f1) };
        out.faces.remove(hi);
        out.faces[lo] = merged_face;
        // Selected indices shift after removal; refresh by rebuilding selection
        // is intentionally simple: subsequent merges use current positions.
    }
    Ok(out)
}
