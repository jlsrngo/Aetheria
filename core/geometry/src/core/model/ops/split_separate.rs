//! Blender BMesh `split`, `separate`, and `duplicate` operators (audit A28).

use super::*;

fn submesh_from_faces(mesh: &PolyMesh, faces_mask: &[bool]) -> PolyMesh {
    let kept: Vec<usize> = (0..mesh.faces.len()).filter(|&fi| faces_mask[fi]).collect();
    let mut out = PolyMesh::new();
    out.verts = mesh.verts.clone();
    out.materials = mesh.materials.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;
    out.pivot = mesh.pivot;
    out.name = mesh.name.clone();
    out.surfaces = mesh.surfaces.clone();
    out.vertex_normals = mesh.vertex_normals.clone();
    out.skin_vertices = mesh.skin_vertices.clone();
    out.sculpt_mask = mesh.sculpt_mask.clone();
    out.vertex_creases = mesh.vertex_creases.clone();
    out.edge_creases = mesh.edge_creases.clone();
    out.sharp_edges = mesh.sharp_edges.clone();
    out.uv_seams = mesh.uv_seams.clone();
    for attr in mesh.named_attributes.attributes.values() {
        if matches!(
            attr.domain,
            crate::core::model::attributes::AttributeDomain::Point
                | crate::core::model::attributes::AttributeDomain::Edge
        ) {
            let _ = out.set_named_attribute(attr.clone());
        }
    }
    let mut face_sources: Vec<(usize, Vec<usize>)> = Vec::with_capacity(kept.len());
    for &ofi in &kept {
        let f = &mesh.faces[ofi];
        out.faces.push(f.clone());
        face_sources.push((ofi, (0..f.verts.len()).collect()));
    }
    PolyMesh::remap_face_corner_attrs_from_sources(mesh, &mut out, &face_sources);
    out.compact_unused_verts();
    out
}

/// Detaches selected faces from shared neighbor vertices while keeping them in the same mesh
/// (`bmesh.ops.split(..., use_only_faces=False)`).
pub fn split_selected_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    if selected.is_empty() || selected.len() == mesh.faces.len() {
        return Ok(mesh.clone());
    }
    let mut out = mesh.clone();
    let nv0 = out.verts.len();
    let vn_ok = out.vertex_normals.len() == nv0;
    let skin_ok = out.skin_vertices.len() == nv0;
    let mask_ok = out.sculpt_mask.len() == nv0;
    let mut dup_map: BTreeMap<usize, usize> = BTreeMap::new();
    for fi in 0..out.faces.len() {
        if !selected.contains(&fi) {
            continue;
        }
        let m = out.faces[fi].verts.len();
        for ci in 0..m {
            let orig = out.faces[fi].verts[ci];
            let nvi = *dup_map.entry(orig).or_insert_with(|| {
                let id = out.verts.len();
                out.verts.push(mesh.verts[orig]);
                if vn_ok {
                    out.vertex_normals.push(mesh.vertex_normals[orig]);
                }
                if skin_ok {
                    out.skin_vertices.push(mesh.skin_vertices[orig].clone());
                }
                if mask_ok {
                    out.sculpt_mask.push(mesh.sculpt_mask[orig]);
                }
                let cw = mesh.vertex_crease(orig);
                if cw > 1e-6 {
                    out.set_vertex_crease(id, cw);
                }
                id
            });
            out.faces[fi].verts[ci] = nvi;
        }
        out.faces[fi].op_id = op_id;
    }
    out.compact_unused_verts();
    Ok(out)
}

/// Splits selected faces into a second standalone `PolyMesh`, returning `(remaining, separated)`
/// (`mesh.separate(type='SELECTED')`).
pub fn separate_selected_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
) -> Result<(PolyMesh, PolyMesh), String> {
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let sel_mask: Vec<bool> = (0..mesh.faces.len()).map(|fi| selected.contains(&fi)).collect();
    let rem_mask: Vec<bool> = sel_mask.iter().map(|&s| !s).collect();
    Ok((submesh_from_faces(mesh, &rem_mask), submesh_from_faces(mesh, &sel_mask)))
}

/// Duplicates selected faces inside the same mesh (`bmesh.ops.duplicate`), disconnected from source.
pub fn duplicate_verts_edges_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    offset: Vec3,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !offset.is_finite() {
        return Err("[CHECK] duplicate offset must be finite".into());
    }
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    if selected.is_empty() {
        return Ok(mesh.clone());
    }
    let mask: Vec<bool> = (0..mesh.faces.len()).map(|fi| selected.contains(&fi)).collect();
    let mut dup = submesh_from_faces(mesh, &mask);
    dup.translate(offset);
    for f in &mut dup.faces {
        f.op_id = op_id;
    }
    let mut out = mesh.clone();
    out.append_mesh(&dup);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::make_box;

    #[test]
    fn split_separate_and_duplicate_selected_work() {
        let b = make_box(2.0, 2.0, 2.0, 1);
        let split = split_selected_faces(&b, &FaceSelector::Top, 2).unwrap();
        assert_eq!(split.verts.len(), 12, "top quad detached adds 4 verts");
        assert_eq!(split.faces.len(), 6);

        let (rem, sep) = separate_selected_faces(&b, &FaceSelector::Top).unwrap();
        assert_eq!(rem.faces.len(), 5);
        assert_eq!(sep.faces.len(), 1);
        assert_eq!(sep.verts.len(), 4);

        let dup = duplicate_verts_edges_faces(&b, &FaceSelector::Top, Vec3::Z * 2.0, 3).unwrap();
        assert_eq!(dup.faces.len(), 7);
        assert_eq!(dup.verts.len(), 12);
    }
}
