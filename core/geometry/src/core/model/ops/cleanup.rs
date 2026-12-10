//! BMesh-style operators: cleanup (`geometry::core::model::ops::cleanup`, parity G39 split).

use super::*;

/// Merges vertices closer than `dist` (first occurrence wins), dropping
/// degenerate faces (Blender BMesh `remove_doubles`).
pub fn remove_doubles(mesh: &PolyMesh, dist: f64, op_id: u32) -> Result<PolyMesh, String> {
    if !(dist.is_finite() && dist >= 0.0) {
        return Err("[CHECK] remove_doubles dist must be finite and >= 0".into());
    }
    // Spatial hash by cell size = dist (fallback: exact duplicates at dist 0).
    let cell = if dist > 0.0 { dist } else { 1e-12 };
    let mut grid: BTreeMap<(i64, i64, i64), Vec<usize>> = BTreeMap::new();
    let mut remap: Vec<usize> = vec![usize::MAX; mesh.verts.len()];
    let mut kept: Vec<usize> = Vec::new();
    for (i, p) in mesh.verts.iter().enumerate() {
        let key = (
            (p.x / cell).floor() as i64,
            (p.y / cell).floor() as i64,
            (p.z / cell).floor() as i64,
        );
        let mut found: Option<usize> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(cands) = grid.get(&(key.0 + dx, key.1 + dy, key.2 + dz)) {
                        for &c in cands {
                            if (mesh.verts[c] - *p).len() <= dist {
                                found = Some(c);
                                break;
                            }
                        }
                    }
                    if found.is_some() {
                        break;
                    }
                }
                if found.is_some() {
                    break;
                }
            }
            if found.is_some() {
                break;
            }
        }
        match found {
            Some(c) => remap[i] = c,
            None => {
                remap[i] = i;
                kept.push(i);
                grid.entry(key).or_default().push(i);
            }
        }
    }
    let mut compact: BTreeMap<usize, usize> = BTreeMap::new();
    let mut verts: Vec<Vec3> = Vec::new();
    for &old in &kept {
        compact.insert(old, verts.len());
        verts.push(mesh.verts[old]);
    }
    let mut out = mesh.clone();
    out.verts = verts;
    let mut new_faces: Vec<Face> = Vec::new();
    for face in &mesh.faces {
        let mapped: Vec<usize> = face
            .verts
            .iter()
            .map(|&vi| compact[&remap[vi]])
            .collect();
        if let Some(clean) = op_clean_loop(mapped) {
            let uv_map = op_uv_map(face);
            new_faces.push(op_make_face(face, clean, op_id, &uv_map));
        }
    }
    out.faces = new_faces;
    Ok(out)
}
/// Laplacian-smooths the given vertices toward their neighbor average
/// (Blender BMesh `smooth_laplacian`); other vertices stay fixed.
pub fn smooth_laplacian_verts(
    mesh: &PolyMesh,
    vert_indices: &[usize],
    factor: f64,
    iterations: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = vert_indices.iter().copied().collect();
    for &vi in &selected {
        if vi >= mesh.verts.len() {
            return Err(format!("[CHECK] smooth_laplacian_verts index {vi} out of range"));
        }
    }
    let adjacency = op_adjacency(mesh);
    let mut out = mesh.clone();
    let f = if factor.is_finite() {
        factor.clamp(0.0, 1.0)
    } else {
        0.0
    };
    for _ in 0..iterations.clamp(1, 64) {
        let orig = out.verts.clone();
        for &vi in &selected {
            if adjacency[vi].is_empty() {
                continue;
            }
            let mut avg = Vec3::ZERO;
            for &ni in &adjacency[vi] {
                avg = avg + orig[ni];
            }
            avg = avg * (1.0 / adjacency[vi].len() as f64);
            out.verts[vi] = orig[vi] + (avg - orig[vi]) * f;
        }
    }
    let _ = op_id;
    Ok(out)
}
/// Reverses winding of selected faces (Blender BMesh `reverse_faces` subset
/// of `normals` operator).
pub fn flip_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut out = mesh.clone();
    for (fi, face) in out.faces.iter_mut().enumerate() {
        if selected.contains(&fi) {
            face.verts.reverse();
            if face.uvs.len() == face.verts.len() {
                face.uvs.reverse();
            }
            if face.colors.len() == face.verts.len() {
                face.colors.reverse();
            }
            face.op_id = op_id;
        }
    }
    Ok(out)
}
/// Recalculates outward winding from signed volume (Blender BMesh
/// `recalc_face_normals` outside mode).
pub fn recalc_outside_normals(mesh: &PolyMesh, op_id: u32) -> Result<PolyMesh, String> {
    let mut out = mesh.clone();
    out.ensure_outward_winding();
    for face in &mut out.faces {
        face.op_id = op_id;
    }
    Ok(out)
}
/// Fills the face color alpha of selected faces with `alpha` (Blender BMesh
/// `fill_attribute` color-channel equivalent for this mesh model: per-face
/// color alpha is the fillable scalar channel; RGB is preserved/white-init).
pub fn fill_attribute_alpha(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    alpha: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let a = alpha.clamp(0.0, 1.0) as f32;
    let mut out = mesh.clone();
    for (fi, face) in out.faces.iter_mut().enumerate() {
        if selected.contains(&fi) {
            if face.colors.len() != face.verts.len() {
                face.colors = vec![[1.0, 1.0, 1.0, a]; face.verts.len()];
            } else {
                for c in &mut face.colors {
                    c[3] = a;
                }
            }
            face.op_id = op_id;
        }
    }
    Ok(out)
}
