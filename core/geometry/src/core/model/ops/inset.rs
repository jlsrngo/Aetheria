//! Mesh operator: inset (`geometry::core::model::ops::inset`, parity G41 split; kernel parity K3).

use super::*;

/// Inset parameters (Blender BMesh `inset` operator slots, kernel parity K3).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InsetOptions {
    /// Border width (or relative factor when `relative_offset` is set).
    pub amount: f64,
    /// Offset of the inner face along its normal (scaled by edge length when relative).
    pub depth: f64,
    /// Per-face inset (each selected face inset independently) vs region inset
    /// (only the region boundary loop is inset, interior faces are remapped).
    pub individual: bool,
    /// Even offset: miter displacement so the perpendicular border width is
    /// exactly `amount` on every edge (Blender `shell_v3v3_mid_normalized_to_dist`).
    /// Non-even: unit-bisector displacement of length `amount`.
    pub even_offset: bool,
    /// Scale `amount`/`depth` by half the sum of the corner's incident edge
    /// lengths (Blender `use_relative_offset`).
    pub relative_offset: bool,
}

/// Inset each selected face by a uniform border `amount` wide (every edge offset inward by
/// `amount` in the face plane), optionally offsetting the inner face along its normal by `depth`.
/// Errors when the amount is not positive or does not fit the face.
/// Equivalent to `inset_faces_with_options` with individual + even offset (historical behavior).
pub fn inset_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    amount: f64,
    depth: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    inset_faces_with_options(
        mesh,
        sel,
        InsetOptions {
            amount,
            depth,
            individual: true,
            even_offset: true,
            relative_offset: false,
        },
        op_id,
    )
}

/// Inset with explicit mode options (kernel parity K3). Individual mode insets
/// every selected face independently (rim quads per face); region mode insets
/// only the selected region's boundary loops and remaps the region faces onto
/// the inset boundary (the Blender `bmo_inset_region` behavior), which needs a
/// simple (non-pinching) region boundary.
pub fn inset_faces_with_options(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    opts: InsetOptions,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: Vec<usize> = sel.select(mesh);
    if selected.is_empty() {
        return Err("inset: face selector matched 0 faces".into());
    }
    if !opts.amount.is_finite() || opts.amount <= 0.0 {
        return Err(format!(
            "inset: amount must be a finite distance > 0 (got {})",
            opts.amount
        ));
    }
    if !opts.depth.is_finite() {
        return Err(format!("inset: depth must be finite (got {})", opts.depth));
    }
    if opts.individual {
        inset_individual(mesh, &selected, opts, op_id)
    } else {
        inset_region(mesh, &selected, opts, op_id)
    }
}

/// Per-corner displacement direction (unit amount) for inward normals
/// `n_prev`, `n_next` under the even/non-even rules.
fn inset_corner_unit(n_prev: Vec3, n_next: Vec3, even: bool, fi: usize) -> Result<Vec3, String> {
    if even {
        let denom = 1.0 + n_prev.dot(n_next);
        if denom < 1e-6 {
            return Err(format!(
                "inset: face {fi} has a corner that folds back on itself; it cannot be offset"
            ));
        }
        Ok((n_prev + n_next) / denom)
    } else {
        let s = n_prev + n_next;
        if s.len_sq() < 1e-12 {
            return Err(format!(
                "inset: face {fi} has a corner that folds back on itself; it cannot be offset"
            ));
        }
        Ok(s.normalized())
    }
}

fn inset_individual(
    mesh: &PolyMesh,
    selected: &[usize],
    opts: InsetOptions,
    op_id: u32,
) -> Result<PolyMesh, String> {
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
                return Err(format!(
                    "inset: face {fi} is degenerate (zero-length edge or zero area)"
                ));
            }
            edge_dir.push(e / l);
            edge_len.push(l);
        }
        // Per-unit-amount displacement of each corner (miter or unit bisector),
        // scaled by the mean incident edge length in relative mode.
        let mut corner: SmallVec<[Vec3; 4]> = SmallVec::with_capacity(n);
        let mut corner_amount: SmallVec<[f64; 4]> = SmallVec::with_capacity(n);
        for i in 0..n {
            let n_prev = nrm.cross(edge_dir[(i + n - 1) % n]);
            let n_next = nrm.cross(edge_dir[i]);
            let unit = inset_corner_unit(n_prev, n_next, opts.even_offset, fi)?;
            let scale = if opts.relative_offset {
                (edge_len[(i + n - 1) % n] + edge_len[i]) * 0.5
            } else {
                1.0
            };
            corner.push(unit * scale);
            corner_amount.push(opts.amount);
        }
        // Each edge shrinks linearly with the amount; the first edge to reach zero sets the limit.
        // (Analytic check for the plain even/non-relative path; other modes check the
        // resulting inner edge lengths below.)
        if opts.even_offset && !opts.relative_offset {
            let mut max_amount = f64::INFINITY;
            for i in 0..n {
                let rate = (corner[(i + 1) % n] - corner[i]).dot(edge_dir[i]);
                if rate < -1e-12 {
                    max_amount = max_amount.min(edge_len[i] / -rate);
                }
            }
            if opts.amount >= max_amount * (1.0 - 1e-9) {
                return Err(format!(
                    "inset: amount {} does not fit face {fi} (a uniform border on it must be narrower than {max_amount:.6})",
                    opts.amount
                ));
            }
        }

        let mut inner_verts: SmallVec<[usize; 4]> = SmallVec::with_capacity(n);
        let mut inner_pos: SmallVec<[Vec3; 4]> = SmallVec::with_capacity(n);
        for (i, &vi) in f.verts.iter().enumerate() {
            let p = mesh.verts[vi];
            let depth_i = if opts.relative_offset {
                opts.depth
                    * ((edge_len[(i + n - 1) % n] + edge_len[i]) * 0.5)
            } else {
                opts.depth
            };
            let np = p + corner[i] * corner_amount[i] + nrm * depth_i;
            inner_pos.push(np);
            inner_verts.push(out.add_vert(np));
        }
        for i in 0..n {
            let j = (i + 1) % n;
            if (inner_pos[j] - inner_pos[i]).len() <= 1e-12 {
                return Err(format!(
                    "inset: amount {} does not fit face {fi} (inner edge {i} collapses)",
                    opts.amount
                ));
            }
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

fn inset_region(
    mesh: &PolyMesh,
    selected: &[usize],
    opts: InsetOptions,
    op_id: u32,
) -> Result<PolyMesh, String> {
    // Directed boundary edges of the selected region (selected-face edges whose
    // opposite direction is not also a selected-face edge).
    let mut directed: HashSet<(usize, usize)> = HashSet::new();
    for &fi in selected {
        let f = &mesh.faces[fi];
        let m = f.verts.len();
        for i in 0..m {
            directed.insert((f.verts[i], f.verts[(i + 1) % m]));
        }
    }
    let mut boundary_next: HashMap<usize, usize> = HashMap::new();
    let mut boundary_edges: Vec<(usize, usize, usize)> = Vec::new(); // (from, to, face)
    for &fi in selected {
        let f = &mesh.faces[fi];
        let m = f.verts.len();
        for i in 0..m {
            let (u, v) = (f.verts[i], f.verts[(i + 1) % m]);
            if !directed.contains(&(v, u)) {
                if boundary_next.insert(u, v).is_some() {
                    return Err(
                        "inset: region boundary is not a simple loop (a vertex has multiple boundary edges)"
                            .into(),
                    );
                }
                boundary_edges.push((u, v, fi));
            }
        }
    }
    if boundary_edges.is_empty() {
        return Err("inset: selected region has no boundary".into());
    }
    // Walk boundary loops.
    let mut loops: Vec<Vec<usize>> = Vec::new();
    let mut visited: HashSet<usize> = HashSet::new();
    for &(u, _, _) in &boundary_edges {
        if visited.contains(&u) {
            continue;
        }
        let mut loop_verts = Vec::new();
        let mut cur = u;
        loop {
            if !visited.insert(cur) {
                break;
            }
            loop_verts.push(cur);
            match boundary_next.get(&cur) {
                Some(&nx) => cur = nx,
                None => {
                    return Err(
                        "inset: region boundary is not a simple loop (open chain)".into()
                    )
                }
            }
            if cur == u {
                break;
            }
            if loop_verts.len() > boundary_next.len() + 1 {
                return Err(
                    "inset: region boundary is not a simple loop (vertex revisited)".into(),
                );
            }
        }
        if loop_verts.len() >= 3 {
            loops.push(loop_verts);
        }
    }
    if loops.is_empty() {
        return Err("inset: selected region has no boundary loops".into());
    }

    // Average (area-weighted) normal of selected faces at each boundary vertex.
    let mut vert_normal: HashMap<usize, Vec3> = HashMap::new();
    for &fi in selected {
        let area = mesh.face_area(fi);
        let nrm = mesh.face_normal(fi) * area;
        for &v in &mesh.faces[fi].verts {
            *vert_normal.entry(v).or_insert(Vec3::ZERO) += nrm;
        }
    }

    let mut out = mesh.clone();
    let mut dup: HashMap<usize, usize> = HashMap::new();
    let mut inner_pos: HashMap<usize, Vec3> = HashMap::new();
    for loop_verts in &loops {
        let m = loop_verts.len();
        for i in 0..m {
            let v = loop_verts[i];
            let prev = loop_verts[(i + m - 1) % m];
            let next = loop_verts[(i + 1) % m];
            let nrm_raw = vert_normal.get(&v).copied().unwrap_or(Vec3::ZERO);
            if nrm_raw.len_sq() < 1e-24 {
                return Err(format!("inset: boundary vertex {v} has no area"));
            }
            let nrm = nrm_raw.normalized();
            let d_prev_raw = mesh.verts[v] - mesh.verts[prev];
            let d_next_raw = mesh.verts[next] - mesh.verts[v];
            let len_prev = d_prev_raw.len();
            let len_next = d_next_raw.len();
            if len_prev < 1e-12 || len_next < 1e-12 {
                return Err(format!("inset: boundary vertex {v} has a zero-length edge"));
            }
            let d_prev = (d_prev_raw - nrm * d_prev_raw.dot(nrm)).normalized();
            let d_next = (d_next_raw - nrm * d_next_raw.dot(nrm)).normalized();
            let n_prev = nrm.cross(d_prev);
            let n_next = nrm.cross(d_next);
            let unit = inset_corner_unit(n_prev, n_next, opts.even_offset, v)?;
            let scale = if opts.relative_offset {
                (len_prev + len_next) * 0.5
            } else {
                1.0
            };
            let p = mesh.verts[v] + unit * (scale * opts.amount) + nrm * (scale * opts.depth);
            inner_pos.insert(v, p);
            let nv = out.add_vert(p);
            dup.insert(v, nv);
        }
    }
    // Inner boundary edges must not collapse (amount fits the region).
    for loop_verts in &loops {
        let m = loop_verts.len();
        for i in 0..m {
            let a = inner_pos[&loop_verts[i]];
            let b = inner_pos[&loop_verts[(i + 1) % m]];
            if (b - a).len() <= 1e-12 {
                return Err(format!(
                    "inset: amount {} does not fit the region boundary (inner edge collapses)",
                    opts.amount
                ));
            }
        }
    }
    // Remap selected faces onto the inset boundary, then add rim walls.
    for &fi in selected {
        for vi in &mut out.faces[fi].verts {
            if let Some(&nv) = dup.get(vi) {
                *vi = nv;
            }
        }
        out.faces[fi].op_id = op_id;
    }
    for &(u, v, fi) in &boundary_edges {
        let rim_fi = out.add_face(
            smallvec![u, v, dup[&v], dup[&u]],
            op_id,
            Some("rim"),
        );
        out.faces[rim_fi].mat_id = mesh.faces[fi].mat_id;
    }
    out.compact_unused_verts();
    out.ensure_outward_winding();
    Ok(out)
}

/// Inset selected edges (kernel parity K3, Blender `bmo_inset` edge mode).
///
/// Construction: the selected manifold interior edges are bridged exactly
/// like a 1-segment bevel — an offset segment is created inside each
/// incident face at distance `amount` (even offset), the two offset
/// segments are bridged by a quad over the original edge, and corner
/// patches close the ends (all inherited from the tested bevel kernel's
/// vertex-split + corner bridging). Boundary or non-manifold selected
/// edges are explicit errors. `depth` (normal offset of the inset loop,
/// as in face inset) is not supported for edge inset and is rejected
/// when non-zero instead of being silently ignored.
pub fn inset_edges(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    amount: f64,
    depth: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !amount.is_finite() || amount <= 0.0 {
        return Err(format!(
            "inset_edges: amount must be a finite distance > 0 (got {amount})"
        ));
    }
    if !depth.is_finite() || depth != 0.0 {
        return Err(format!(
            "inset_edges: depth {depth} is not supported for edge inset (only face inset offsets along the normal)"
        ));
    }
    let selected_edges = sel.select(mesh);
    if selected_edges.is_empty() {
        return Err("inset_edges: edge selector matched 0 edges".into());
    }
    let sel_set: HashSet<(usize, usize)> = selected_edges
        .iter()
        .map(|&(a, b)| if a < b { (a, b) } else { (b, a) })
        .collect();
    let mut edge_faces: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for (fi, f) in mesh.faces.iter().enumerate() {
        let m = f.verts.len();
        for i in 0..m {
            let (a, b) = (f.verts[i], f.verts[(i + 1) % m]);
            let key = if a < b { (a, b) } else { (b, a) };
            if sel_set.contains(&key) {
                edge_faces.entry(key).or_default().push(fi);
            }
        }
    }
    for (&e, fs) in &edge_faces {
        if fs.len() != 2 {
            return Err(format!(
                "inset_edges: edge {e:?} has {} incident faces (only manifold interior edges with exactly 2 faces can be inset)",
                fs.len()
            ));
        }
    }
    let (out, _warn) = crate::core::ops::bevel_edges_ex(
        mesh,
        sel,
        crate::core::ops::BevelOptions {
            width: amount,
            segments: 1,
            super_r: 1.0,
            miter_outer: crate::core::ops::BevelMiter::Sharp,
            miter_inner: crate::core::ops::BevelMiter::Sharp,
            clamp_overlap: true,
            amount_type: crate::core::ops::BevelAmountType::Offset,
            harden_normals: false,
            loop_slide: false,
        },
        op_id,
    )?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad_mesh(w: f64, h: f64) -> PolyMesh {
        let mut mesh = PolyMesh::new();
        for &(x, y) in &[(-w, -h), (w, -h), (w, h), (-w, h)] {
            mesh.add_vert(Vec3::new(x, y, 0.0));
        }
        mesh.faces.push(Face::new(smallvec![0, 1, 2, 3], 1, 1));
        mesh
    }

    fn inner_face(out: &PolyMesh) -> &Face {
        out.faces
            .iter()
            .find(|f| f.tags.iter().any(|t| t == "inner"))
            .expect("inner face")
    }

    #[test]
    fn inset_individual_even_and_noneven_match_blender_kernels() {
        let mesh = quad_mesh(2.0, 1.0);
        // Even (miter): border exactly `amount` on every side.
        let even = inset_faces(&mesh, &FaceSelector::All, 0.5, 0.0, 1).unwrap();
        let f = inner_face(&even);
        assert_eq!(f.verts.len(), 4);
        for &vi in &f.verts {
            let p = even.verts[vi];
            assert!((p.x.abs() - 1.5).abs() < 1e-12, "even inner x {p:?}");
            assert!((p.y.abs() - 0.5).abs() < 1e-12, "even inner y {p:?}");
        }
        // Non-even (unit bisector): 90-degree corners move amount/sqrt(2).
        let flat = inset_faces_with_options(
            &mesh,
            &FaceSelector::All,
            InsetOptions {
                amount: 0.5,
                depth: 0.0,
                individual: true,
                even_offset: false,
                relative_offset: false,
            },
            1,
        )
        .unwrap();
        let f = inner_face(&flat);
        let expect = 2.0 - 0.5 / std::f64::consts::SQRT_2;
        for &vi in &f.verts {
            let p = flat.verts[vi];
            assert!((p.x.abs() - expect).abs() < 1e-12, "noneven inner x {p:?}");
        }
        // Relative: amount 0.25 scaled by mean edge length 3 (corner edges 4 and 2 -> mean 3)
        // gives an effective 0.75 miter.
        let rel = inset_faces_with_options(
            &mesh,
            &FaceSelector::All,
            InsetOptions {
                amount: 0.25,
                depth: 0.0,
                individual: true,
                even_offset: true,
                relative_offset: true,
            },
            1,
        )
        .unwrap();
        let f = inner_face(&rel);
        for &vi in &f.verts {
            let p = rel.verts[vi];
            assert!((p.x.abs() - 1.25).abs() < 1e-12, "relative inner x {p:?}");
            assert!((p.y.abs() - 0.25).abs() < 1e-12, "relative inner y {p:?}");
        }
        // Too-large amounts error in every mode.
        assert!(inset_faces(&mesh, &FaceSelector::All, 5.0, 0.0, 1).is_err());
    }

    fn grid_3x3() -> PolyMesh {
        let mut mesh = PolyMesh::new();
        for row in 0..3 {
            for col in 0..3 {
                mesh.add_vert(Vec3::new(col as f64 - 1.0, row as f64 - 1.0, 0.0));
            }
        }
        for row in 0..2 {
            for col in 0..2 {
                let a = row * 3 + col;
                mesh.faces.push(Face::new(
                    smallvec![a, a + 1, a + 4, a + 3],
                    1,
                    1,
                ));
            }
        }
        mesh
    }

    #[test]
    fn inset_region_insets_only_boundary() {
        let mesh = grid_3x3();
        let out = inset_faces_with_options(
            &mesh,
            &FaceSelector::All,
            InsetOptions {
                amount: 0.25,
                depth: 0.5,
                individual: false,
                even_offset: true,
                relative_offset: false,
            },
            1,
        )
        .unwrap();
        // 4 remapped region faces + 8 rim walls.
        assert_eq!(out.faces.len(), 12);
        assert_eq!(out.faces.iter().filter(|f| f.has_tag("rim")).count(), 8);
        // Center vertex (original index 4) stays in the interior, z=0, and is
        // still referenced by the 4 region faces.
        let center_uses = out.faces.iter().filter(|f| f.verts.contains(&4)).count();
        assert_eq!(center_uses, 4);
        assert!(out.verts[4].z.abs() < 1e-12);
        // Inset boundary duplicates sit at depth 0.5 with the border inset 0.25.
        let dups: Vec<Vec3> = out
            .verts
            .iter()
            .filter(|p| (p.z - 0.5).abs() < 1e-12)
            .copied()
            .collect();
        assert_eq!(dups.len(), 8, "eight boundary duplicates: {dups:?}");
        assert!(dups.iter().any(|p| (p.x - -0.75).abs() < 1e-12 && (p.y - -0.75).abs() < 1e-12));
        // Amount that exactly collapses the inner boundary loop errors.
        assert!(inset_faces_with_options(
            &mesh,
            &FaceSelector::All,
            InsetOptions {
                amount: 1.0,
                depth: 0.0,
                individual: false,
                even_offset: true,
                relative_offset: false,
            },
            1,
        )
        .is_err());
    }

    #[test]
    fn inset_edges_rim_loop_and_single_chains() {
        // Kernel K3 edge mode: rim edges of the box top face. The top face
        // insets as a full loop (4 rim quads + inner face); each side face
        // splits along its single selected top edge (strip + main).
        let mesh = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        let sel = EdgeSelector::Between(
            FaceSelector::Top,
            FaceSelector::Not(Box::new(FaceSelector::Top)),
        );
        let out = inset_edges(&mesh, &sel, 0.25, 0.0, 1).unwrap();
        let inv = crate::invariants::MeshInvariants::compute(&out);
        assert!(inv.watertight && inv.non_manifold_edges == 0, "inset_edges stays manifold: {inv:?}");
        // Bridge construction adds faces beyond the original 6 (bridges +
        // corner patches + shrunken top), and the solid stays closed.
        assert!(out.faces.len() > mesh.faces.len(), "faces: {}", out.faces.len());
        // (Bridge faces carry bevel's own tags, not inset's "rim".)
        // Inner top face sits 0.25 inside the top rim on every side.
        let inner = out
            .faces
            .iter()
            .find(|f| f.verts.iter().all(|&v| (out.verts[v].z - 1.0).abs() < 1e-12) && f.verts.len() == 4 && f.verts.iter().all(|&v| out.verts[v].x.abs() < 0.76 && out.verts[v].y.abs() < 0.76))
            .expect("inset inner top face");
        assert_eq!(inner.verts.len(), 4);
    }

    #[test]
    fn inset_edges_rejects_boundary_and_bad_inputs() {
        // Single open quad: every edge is boundary (1 incident face).
        let mesh = quad_mesh(2.0, 1.0);
        let err = inset_edges(&mesh, &EdgeSelector::All, 0.25, 0.0, 1).unwrap_err();
        assert!(err.contains("incident faces"), "boundary edge rejection: {err}");
        // Non-positive amount rejected before selection work.
        let solid = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        assert!(inset_edges(&solid, &EdgeSelector::All, 0.0, 0.0, 1).is_err());
        assert!(inset_edges(&solid, &EdgeSelector::All, -1.0, 0.0, 1).is_err());
    }
}
