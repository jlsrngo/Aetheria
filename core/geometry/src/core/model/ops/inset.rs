//! Mesh operator: inset (`geometry::core::model::ops::inset`, parity G41 split).

use super::*;

/// Inset each selected face by a uniform border `amount` wide (every edge offset inward by
/// `amount` in the face plane), optionally offsetting the inner face along its normal by `depth`.
/// Errors when the amount is not positive or does not fit the face.
pub fn inset_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    amount: f64,
    depth: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: Vec<usize> = sel.select(mesh);
    if selected.is_empty() {
        return Err("inset: face selector matched 0 faces".into());
    }
    if !amount.is_finite() || amount <= 0.0 {
        return Err(format!("inset: amount must be a finite distance > 0 (got {amount})"));
    }
    if !depth.is_finite() {
        return Err(format!("inset: depth must be finite (got {depth})"));
    }
    let sel_set: HashSet<usize> = selected.iter().copied().collect();
    let mut out = PolyMesh::new();
    out.verts = mesh.verts.clone();
    out.materials = mesh.materials.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;
    out.surfaces = mesh.surfaces.clone();

    for (fi, f) in mesh.faces.iter().enumerate() {
        if !sel_set.contains(&fi) {
            out.faces.push(f.clone());
            continue;
        }
        let nrm = mesh.face_normal(fi);
        let n = f.verts.len();
        // True polygon offset: every edge moves inward by `amount` in the face plane, so the
        // border is `amount` wide on every side (mitered corners).
        let mut edge_dir: SmallVec<[Vec3; 4]> = SmallVec::with_capacity(n);
        let mut edge_len: SmallVec<[f64; 4]> = SmallVec::with_capacity(n);
        for i in 0..n {
            let e = mesh.verts[f.verts[(i + 1) % n]] - mesh.verts[f.verts[i]];
            // Keep the direction in the face plane (faces may be slightly non-planar).
            let e = e - nrm * e.dot(nrm);
            let l = e.len();
            if n < 3 || !l.is_finite() || l < 1e-12 || nrm.len_sq() < 0.5 {
                return Err(format!("inset: face {fi} is degenerate (zero-length edge or zero area)"));
            }
            edge_dir.push(e / l);
            edge_len.push(l);
        }
        // Per-unit-amount displacement of each corner (miter of its two edge offsets).
        let mut corner: SmallVec<[Vec3; 4]> = SmallVec::with_capacity(n);
        for i in 0..n {
            let n_prev = nrm.cross(edge_dir[(i + n - 1) % n]);
            let n_next = nrm.cross(edge_dir[i]);
            let denom = 1.0 + n_prev.dot(n_next);
            if denom < 1e-6 {
                return Err(format!("inset: face {fi} has a corner that folds back on itself; it cannot be offset"));
            }
            corner.push((n_prev + n_next) / denom);
        }
        // Each edge shrinks linearly with the amount; the first edge to reach zero sets the limit.
        let mut max_amount = f64::INFINITY;
        for i in 0..n {
            let rate = (corner[(i + 1) % n] - corner[i]).dot(edge_dir[i]);
            if rate < -1e-12 {
                max_amount = max_amount.min(edge_len[i] / -rate);
            }
        }
        if amount >= max_amount * (1.0 - 1e-9) {
            return Err(format!(
                "inset: amount {amount} does not fit face {fi} (a uniform border on it must be narrower than {max_amount:.6})"
            ));
        }

        let mut inner_verts: SmallVec<[usize; 4]> = SmallVec::with_capacity(n);
        for (i, &vi) in f.verts.iter().enumerate() {
            let p = mesh.verts[vi];
            let np = p + corner[i] * amount + nrm * depth;
            inner_verts.push(out.add_vert(np));
        }
        // Rim quads
        for i in 0..n {
            let j = (i + 1) % n;
            let rim_fi = out.add_face(
                smallvec![f.verts[i], f.verts[j], inner_verts[j], inner_verts[i]],
                op_id,
                Some("rim"),
            );
            out.faces[rim_fi].mat_id = f.mat_id;
        }
        // Inner face
        let mut inner_tags = f.tags.clone();
        if !inner_tags.iter().any(|t| t == "inner") {
            inner_tags.push("inner".into());
        }
        let inner_fi = out.add_face_with_tags(inner_verts, op_id, Some(f.lineage), &inner_tags);
        out.faces[inner_fi].mat_id = f.mat_id;
    }
    out.compact_unused_verts();
    out.ensure_outward_winding();
    Ok(out)
}

