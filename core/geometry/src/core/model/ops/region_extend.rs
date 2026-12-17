//! Blender BMesh `region_extend` and explicit `delete` modes (audit A28).

use super::*;

/// Region selection expansion across mesh connectivity (Blender `bmesh.ops.region_extend`).
pub fn region_extend_faces(mesh: &PolyMesh, seed_faces: &[usize], steps: usize) -> Vec<usize> {
    let mut current: BTreeSet<usize> = seed_faces.iter().copied().filter(|&f| f < mesh.faces.len()).collect();
    let map = edge_face_map(mesh);
    for _ in 0..steps {
        let mut add = Vec::new();
        for &fi in &current {
            let f = &mesh.faces[fi];
            let m = f.verts.len();
            for i in 0..m {
                let key = edge_key(f.verts[i], f.verts[(i + 1) % m]);
                if let Some(inc) = map.get(&key) {
                    for &nfi in inc {
                        if !current.contains(&nfi) {
                            add.push(nfi);
                        }
                    }
                }
            }
        }
        if add.is_empty() {
            break;
        }
        current.extend(add);
    }
    current.into_iter().collect()
}

/// Expands a vertex selection across connected edges `steps` rings outward.
pub fn region_extend_verts(mesh: &PolyMesh, seed_verts: &[usize], steps: usize) -> Vec<usize> {
    let adj = op_adjacency(mesh);
    let mut current: BTreeSet<usize> = seed_verts.iter().copied().filter(|&v| v < mesh.verts.len()).collect();
    for _ in 0..steps {
        let mut add = Vec::new();
        for &vi in &current {
            for &nbr in &adj[vi] {
                if !current.contains(&nbr) {
                    add.push(nbr);
                }
            }
        }
        if add.is_empty() {
            break;
        }
        current.extend(add);
    }
    current.into_iter().collect()
}

/// Deletion mode matching Blender `bmesh.ops.delete` (`DEL_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteMode {
    Verts,
    Edges,
    Faces,
    OnlyFaces,
    EdgesAndFaces,
}

/// Deletes geometry elements matching `mode` and indices (`vert_or_face_indices`, or `edges`),
/// keeping aligned mesh attributes consistent (Blender `bmesh.ops.delete`, audit A28).
pub fn delete_selected(
    mesh: &PolyMesh,
    mode: DeleteMode,
    indices: &[usize],
    edges: &[(usize, usize)],
) -> Result<PolyMesh, String> {
    let mut out = mesh.clone();
    let del_verts: BTreeSet<usize> = indices.iter().copied().collect();
    let del_edges: BTreeSet<(usize, usize)> = edges.iter().map(|&(a, b)| edge_key(a, b)).collect();
    let mut keep_faces: Vec<bool> = vec![true; out.faces.len()];
    match mode {
        DeleteMode::Verts => {
            for &v in &del_verts {
                if v >= mesh.verts.len() {
                    return Err(format!("[CHECK] delete_selected vert {v} out of range"));
                }
            }
            for (fi, f) in out.faces.iter().enumerate() {
                if f.verts.iter().any(|vi| del_verts.contains(vi)) {
                    keep_faces[fi] = false;
                }
            }
            out.loose_edges.retain(|&(a, b)| !del_verts.contains(&a) && !del_verts.contains(&b));
        }
        DeleteMode::Edges | DeleteMode::EdgesAndFaces => {
            for (fi, f) in out.faces.iter().enumerate() {
                let m = f.verts.len();
                let hits = (0..m).any(|i| del_edges.contains(&edge_key(f.verts[i], f.verts[(i + 1) % m])));
                if hits {
                    keep_faces[fi] = false;
                }
            }
            for e in &del_edges {
                out.loose_edges.remove(e);
            }
        }
        DeleteMode::Faces | DeleteMode::OnlyFaces => {
            for &fi in &del_verts {
                if fi >= mesh.faces.len() {
                    return Err(format!("[CHECK] delete_selected face {fi} out of range"));
                }
                keep_faces[fi] = false;
            }
        }
    }

    let kept_indices: Vec<usize> = (0..out.faces.len()).filter(|&fi| keep_faces[fi]).collect();
    let old_faces = std::mem::take(&mut out.faces);
    out.faces = kept_indices.iter().map(|&fi| old_faces[fi].clone()).collect();
    let old_sharp_faces = std::mem::take(&mut out.sharp_faces);
    for (nfi, &ofi) in kept_indices.iter().enumerate() {
        if old_sharp_faces.contains(&ofi) {
            out.sharp_faces.insert(nfi);
        }
    }
    let old_layers = std::mem::take(&mut out.uv_layers);
    for (lname, rows) in old_layers {
        let new_rows: Vec<Vec<[f32; 2]>> = kept_indices
            .iter()
            .map(|&ofi| rows.get(ofi).cloned().unwrap_or_default())
            .collect();
        out.uv_layers.insert(lname, new_rows);
    }
    let old_color_layers = std::mem::take(&mut out.color_layers);
    for (cname, rows) in old_color_layers {
        let new_rows: Vec<Vec<[f32; 4]>> = kept_indices
            .iter()
            .map(|&ofi| rows.get(ofi).cloned().unwrap_or_default())
            .collect();
        out.color_layers.insert(cname, new_rows);
    }
    if !out.named_attributes.is_empty() {
        use crate::core::model::attributes::AttributeDomain;
        for attr in out.named_attributes.attributes.values_mut() {
            if attr.domain == AttributeDomain::Face {
                attr.storage = attr.storage.reindex(&kept_indices);
            }
        }
    }
    if mode != DeleteMode::OnlyFaces {
        out.compact_unused_verts();
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::make_box;

    #[test]
    fn region_extend_and_delete_selected_preserve_consistency() {
        let b = make_box(2.0, 2.0, 2.0, 1);
        let r1 = region_extend_faces(&b, &[0], 1);
        assert_eq!(r1.len(), 5, "cube face 0 + 4 adjacent faces = 5");
        let r2 = region_extend_faces(&b, &[0], 2);
        assert_eq!(r2.len(), 6);
        let vr = region_extend_verts(&b, &[0], 1);
        assert_eq!(vr.len(), 4, "cube vert 0 + 3 edge neighbors");

        let only_faces = delete_selected(&b, DeleteMode::OnlyFaces, &[0], &[]).unwrap();
        assert_eq!(only_faces.faces.len(), 5);
        assert_eq!(only_faces.verts.len(), 8);

        let del_v = delete_selected(&b, DeleteMode::Verts, &[0], &[]).unwrap();
        assert_eq!(del_v.faces.len(), 3);
        assert_eq!(del_v.verts.len(), 7);
    }
}
