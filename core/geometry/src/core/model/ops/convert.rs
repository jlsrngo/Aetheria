//! BMesh-style operators: convert (`geometry::core::model::ops::convert`, parity G39 split).

use super::*;
use crate::LineageId;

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
/// Triangulates selected faces (Blender BMesh `triangulate`, selector-scoped)
/// with the Beauty quad criterion (kernel parity K9).
pub fn triangulate_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    op_id: u32,
) -> Result<PolyMesh, String> {
    triangulate_faces_with_method(mesh, sel, QuadTriangulateMethod::Beauty, op_id)
}

/// Triangulates selected faces with an explicit quad diagonal criterion
/// (Blender `BM_face_triangulate` quad methods, kernel parity K9); n-gons
/// keep the local-plane ear-clip path.
pub fn triangulate_faces_with_method(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    method: QuadTriangulateMethod,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut out = mesh.clone();
    let mut new_faces: Vec<Face> = Vec::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        if selected.contains(&fi) && face.verts.len() > 3 {
            let uv_map = op_uv_map(face);
            for tri in op_triangulate_face_with_method(mesh, face, method) {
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
    // Audit A20: track selection by face lineage, not index — merges
    // remove faces and shift later indices, so index-based selection
    // goes stale within this loop.
    let selected: BTreeSet<LineageId> = sel
        .select(mesh)
        .into_iter()
        .map(|fi| mesh.faces[fi].lineage)
        .collect();
    let mut out = mesh.clone();
    let edges: Vec<(usize, usize)> = crate::core::attributes::mesh_edge_list(&out);
    for edge in edges {
        let map = edge_face_map(&out);
        let Some(faces) = map.get(&edge) else { continue };
        if faces.len() != 2
            || !faces.iter().all(|&f| selected.contains(&out.faces[f].lineage))
        {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn quad_mesh(points: [Vec3; 4]) -> PolyMesh {
        let mut mesh = PolyMesh::new();
        let mut idx = [0usize; 4];
        for (i, p) in points.iter().enumerate() {
            idx[i] = mesh.add_vert(*p);
        }
        mesh.faces
            .push(Face::new(smallvec::smallvec![idx[0], idx[1], idx[2], idx[3]], 1, 1));
        mesh
    }

    fn has_diag(mesh: &PolyMesh, a: usize, b: usize) -> bool {
        mesh.faces
            .iter()
            .any(|f| f.verts.contains(&a) && f.verts.contains(&b))
    }

    fn tri_area_sum(mesh: &PolyMesh) -> f64 {
        mesh.faces.iter().map(|f| {
            let (a, b, c) = (
                mesh.verts[f.verts[0]],
                mesh.verts[f.verts[1]],
                mesh.verts[f.verts[2]],
            );
            (b - a).cross(c - a).len() * 0.5
        }).sum()
    }

    #[test]
    fn triangulate_quad_methods_match_blender_criteria() {
        // Trapezoid: d(0,2)^2 = 10, d(1,3)^2 = 5.
        let mesh = quad_mesh([
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(3.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ]);
        let short = triangulate_faces_with_method(
            &mesh,
            &FaceSelector::All,
            QuadTriangulateMethod::ShortEdge,
            1,
        )
        .unwrap();
        assert!(has_diag(&short, 1, 3) && !has_diag(&short, 0, 2), "short edge");
        let long = triangulate_faces_with_method(
            &mesh,
            &FaceSelector::All,
            QuadTriangulateMethod::LongEdge,
            1,
        )
        .unwrap();
        assert!(has_diag(&long, 0, 2) && !has_diag(&long, 1, 3), "long edge");
        let fixed = triangulate_faces_with_method(
            &mesh,
            &FaceSelector::All,
            QuadTriangulateMethod::Fixed,
            1,
        )
        .unwrap();
        assert!(has_diag(&fixed, 0, 2));
        let alt = triangulate_faces_with_method(
            &mesh,
            &FaceSelector::All,
            QuadTriangulateMethod::Alternate,
            1,
        )
        .unwrap();
        assert!(has_diag(&alt, 1, 3));

        // Square tie: both diagonals equal length; Blender's strict
        // comparisons fall through to the alternate diagonal.
        let square = quad_mesh([
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ]);
        let short_tie = triangulate_faces_with_method(
            &square,
            &FaceSelector::All,
            QuadTriangulateMethod::ShortEdge,
            1,
        )
        .unwrap();
        assert!(has_diag(&short_tie, 1, 3), "tie goes to alternate diagonal");
        // Planar Beauty: angle cost is exactly 0, Blender keeps the alternate.
        let beauty = triangulate_faces_with_method(
            &square,
            &FaceSelector::All,
            QuadTriangulateMethod::Beauty,
            1,
        )
        .unwrap();
        assert!(has_diag(&beauty, 1, 3), "planar beauty cost 0 -> alternate");
    }

    #[test]
    fn triangulate_beauty_picks_inside_diagonal_on_concave_quad() {
        // Dart with reflex vertex 3 at (1,1): only diagonal (1,3) lies inside;
        // polygon area is exactly 1.0 by shoelace.
        let mesh = quad_mesh([
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(2.0, 1.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
        ]);
        let out = triangulate_faces(&mesh, &FaceSelector::All, 1).unwrap();
        assert!(has_diag(&out, 1, 3), "beauty must pick the inside diagonal");
        assert!(!has_diag(&out, 0, 2));
        assert!(
            (tri_area_sum(&out) - 1.0).abs() < 1e-12,
            "triangles must tile the polygon exactly"
        );
    }

    #[test]
    fn triangulate_beauty_flip_flag_precedes_angle_cost_on_skew_quad() {
        // Same skew quad as the K1 beautify fixture: the angle cost alone
        // prefers diagonal B-D, but Blender's Beauty checks `is_quad_flip_v3`
        // first — on the rotated quad (B,C,D,A) the corner-normal dot is
        // -8 < 0 (bit 0), so diagonal A-C (local (0,2)) is kept.
        let mesh = quad_mesh([
            Vec3::new(-1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 3.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, -1.0, 1.0),
        ]);
        let out = triangulate_faces(&mesh, &FaceSelector::All, 1).unwrap();
        assert!(has_diag(&out, 0, 2), "flip flag keeps A-C before angle cost");
        assert!(!has_diag(&out, 1, 3));
    }
}
