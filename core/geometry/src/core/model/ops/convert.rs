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

/// Ngon triangulation method (Blender triangulate ngon_method).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NgonTriangulateMethod {
    /// Ear-clipping tessellation (kernel local-plane path; default).
    #[default]
    Beauty,
    /// Fan from the first corner (Blender Fan): simple but covers area
    /// outside concave ngons.
    Fan,
}

/// Triangulates selected faces with an explicit quad diagonal criterion
/// (Blender BM_face_triangulate quad methods, kernel parity K9); n-gons
/// keep the local-plane ear-clip path.
pub fn triangulate_faces_with_method(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    method: QuadTriangulateMethod,
    op_id: u32,
) -> Result<PolyMesh, String> {
    triangulate_faces_ex(mesh, sel, method, NgonTriangulateMethod::Beauty, op_id)
}

/// Triangulates selected faces with explicit quad and ngon methods
/// (audit A21 residual: ngon_method was missing entirely).
pub fn triangulate_faces_ex(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    method: QuadTriangulateMethod,
    ngon_method: NgonTriangulateMethod,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut out = mesh.clone();
    let mut new_faces: Vec<Face> = Vec::new();
    let mut face_sources: Vec<(usize, Vec<usize>)> = Vec::with_capacity(mesh.faces.len());
    for (fi, face) in mesh.faces.iter().enumerate() {
        if selected.contains(&fi) && face.verts.len() > 3 {
            let uv_map = op_uv_map(face);
            let push_tri_from_src = |nf_list: &mut Vec<Face>, src_list: &mut Vec<(usize, Vec<usize>)>, tri: SmallVec<[usize; 4]>| {
                let corners: Vec<usize> = tri
                    .iter()
                    .map(|gv| face.verts.iter().position(|v| v == gv).unwrap_or(0))
                    .collect();
                let mut nf = op_make_face(face, tri, op_id, &uv_map);
                if face.colors.len() == face.verts.len() {
                    nf.colors = corners.iter().map(|&c| face.colors[c]).collect();
                }
                if face.corner_normals.len() == face.verts.len() {
                    nf.corner_normals = corners.iter().map(|&c| face.corner_normals[c]).collect();
                }
                nf_list.push(nf);
                src_list.push((fi, corners));
            };
            if face.verts.len() > 4 && ngon_method == NgonTriangulateMethod::Fan {
                for i in 1..face.verts.len() - 1 {
                    let tri = smallvec::smallvec![
                        face.verts[0],
                        face.verts[i],
                        face.verts[i + 1]
                    ];
                    push_tri_from_src(&mut new_faces, &mut face_sources, tri);
                }
            } else {
                for tri in op_triangulate_face_with_method(mesh, face, method) {
                    push_tri_from_src(&mut new_faces, &mut face_sources, tri);
                }
            }
        } else {
            new_faces.push(face.clone());
            face_sources.push((fi, (0..face.verts.len()).collect()));
        }
    }
    out.faces = new_faces;
    PolyMesh::remap_face_corner_attrs_from_sources(mesh, &mut out, &face_sources);
    Ok(out)
}
/// Unsubdivides the selected face region back into ngons (Blender BMesh
/// unsubdivide): every internal edge (both incident faces selected) is
/// dissolved via face joins, so the region collapses to its boundary
/// loops. Selection follows face lineages across joins and orphaned
/// interior verts compact away (audit A21/A20 residuals; previously only
/// greedy coplanar triangle pairs merged back into quads).
pub fn unsubdivide_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<LineageId> = sel
        .select(mesh)
        .into_iter()
        .map(|fi| mesh.faces[fi].lineage)
        .collect();
    let orig_map = edge_face_map(mesh);
    let mut internal: Vec<(usize, usize)> = Vec::new();
    for (edge, faces) in &orig_map {
        if faces.len() == 2
            && faces
                .iter()
                .all(|&f| selected.contains(&mesh.faces[f].lineage))
        {
            internal.push(*edge);
        }
    }
    let mut out = mesh.clone();
    for edge in internal {
        super::join_pair_across_edge(&mut out, edge.0, edge.1, op_id);
    }
    out.compact_unused_verts();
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

    #[test]
    fn unsubdivide_region_joins_into_single_ngon() {
        // Audit A21: unsubdivide dissolves every internal edge of the
        // selected region (not just greedy triangle pairs). A 2x2
        // triangulated grid becomes one octagon; interior verts go away.
        let mut m = PolyMesh::new();
        let mut idx = std::collections::HashMap::new();
        for y in 0..3 {
            for x in 0..3 {
                idx.insert((x, y), m.add_vert(Vec3::new(x as f64, y as f64, 0.0)));
            }
        }
        for cy in 0..2 {
            for cx in 0..2 {
                let b0 = idx[&(cx, cy)];
                let b1 = idx[&(cx + 1, cy)];
                let t1 = idx[&(cx + 1, cy + 1)];
                let t0 = idx[&(cx, cy + 1)];
                m.add_face(smallvec::smallvec![b0, b1, t1], 1, None);
                m.add_face(smallvec::smallvec![b0, t1, t0], 1, None);
            }
        }
        let out = unsubdivide_faces(&m, &FaceSelector::All, 5).unwrap();
        assert_eq!(out.faces.len(), 1, "region joins into one ngon");
        assert_eq!(out.faces[0].verts.len(), 8, "outer octagon boundary remains");
        assert_eq!(out.verts.len(), 8, "interior grid verts compacted away");
    }

    #[test]
    fn triangulate_ngon_fan_method_covers_outside_concave_notch() {
        // Audit A21: Blender triangulate exposes ngon_method. Fan from
        // verts[0] over-covers a concave notch; Beauty ear-clip tiles
        // the polygon exactly.
        let mut m = PolyMesh::new();
        for v in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(3.0, 0.0, 0.0),
            Vec3::new(3.0, 3.0, 0.0),
            Vec3::new(2.0, 3.0, 0.0),
            Vec3::new(2.0, 1.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(1.0, 3.0, 0.0),
            Vec3::new(0.0, 3.0, 0.0),
        ] {
            m.add_vert(v);
        }
        m.add_face(smallvec::smallvec![0, 1, 2, 3, 4, 5, 6, 7], 1, None);
        let area = |mesh: &PolyMesh| -> f64 {
            (0..mesh.faces.len()).map(|fi| mesh.face_area(fi)).sum()
        };
        let poly_area = m.face_area(0);
        let beauty = triangulate_faces_ex(
            &m,
            &FaceSelector::All,
            QuadTriangulateMethod::Beauty,
            NgonTriangulateMethod::Beauty,
            1,
        )
        .unwrap();
        assert!(
            (area(&beauty) - poly_area).abs() < 1e-9,
            "beauty ear-clip tiles exactly: {} vs {poly_area}",
            area(&beauty)
        );
        let fan = triangulate_faces_ex(
            &m,
            &FaceSelector::All,
            QuadTriangulateMethod::Beauty,
            NgonTriangulateMethod::Fan,
            1,
        )
        .unwrap();
        assert!(
            area(&fan) > poly_area + 0.5,
            "fan from verts[0] over-covers the notch: {} vs {poly_area}",
            area(&fan)
        );
    }
}
