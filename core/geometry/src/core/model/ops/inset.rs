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
    /// Outset (region mode only): inset the complement region instead,
    /// expanding the selected region outward by `amount`
    /// (Blender `use_outset`).
    pub outset: bool,
    /// Inset mesh-boundary edges of the region too (Blender
    /// `use_boundary`; ignored with outset). Default true preserves
    /// the historical behavior of this kernel.
    pub boundary: bool,
    /// Edge-rail offsets (Blender `use_edge_rail`): corner points slide
    /// along the previous edge at the perpendicular amount instead of
    /// the miter/bisector displacement.
    pub edge_rail: bool,
    /// Interpolate rim/inner attributes barycentrically (Blender
    /// `use_interpolate`); when false, inner corners copy their source
    /// corner attributes.
    pub interpolate: bool,
}

impl Default for InsetOptions {
    fn default() -> Self {
        Self {
            amount: 0.0,
            depth: 0.0,
            individual: false,
            even_offset: true,
            relative_offset: false,
            outset: false,
            boundary: true,
            edge_rail: false,
            interpolate: true,
        }
    }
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
            outset: false,
            boundary: true,
            edge_rail: false,
            interpolate: true,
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
    if opts.outset && opts.individual {
        return Err("inset: outset is only supported in region mode".into());
    }
    if opts.individual {
        inset_individual(mesh, &selected, opts, op_id)
    } else if opts.outset {
        // Audit A9: outset insets the complement region, which expands
        // the selected region outward by the same boundary motion.
        // Blender disables use_boundary with outset.
        let sel_set: std::collections::BTreeSet<usize> = selected.iter().copied().collect();
        let complement: Vec<usize> = (0..mesh.faces.len())
            .filter(|fi| !sel_set.contains(fi))
            .collect();
        if complement.is_empty() {
            return Err("inset: outset selection has no complement faces".into());
        }
        let mut eff = opts;
        eff.boundary = false;
        inset_region(mesh, &complement, eff, op_id)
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

/// Barycentric weights of `p` in the centroid fan triangle
/// `(centroid, v_i, v_next)` of face `fi`, as `(i, [w_centroid, w_i, w_next])`
/// (audit A8: inset corner attribute interpolation). Falls back to the
/// nearest corner with weight on that corner only.
fn fan_barycentric(mesh: &PolyMesh, fi: usize, p: Vec3) -> Option<(usize, [f64; 3])> {
    let f = &mesh.faces[fi];
    let n = f.verts.len();
    if n < 3 {
        return None;
    }
    let nrm = mesh.face_normal(fi);
    if nrm.len_sq() < 1e-24 {
        return None;
    }
    let centroid = f
        .verts
        .iter()
        .map(|&vi| mesh.verts[vi])
        .fold(Vec3::ZERO, |acc, q| acc + q)
        * (1.0 / n as f64);
    let e1_raw = mesh.verts[f.verts[1]] - mesh.verts[f.verts[0]];
    let e1 = e1_raw - nrm * e1_raw.dot(nrm);
    if e1.len_sq() < 1e-24 {
        return None;
    }
    let e1 = e1.normalized();
    let e2 = nrm.cross(e1);
    let proj = |q: Vec3| {
        let d = q - centroid;
        (d.dot(e1), d.dot(e2))
    };
    let pp = proj(p);
    for i in 0..n {
        let j = (i + 1) % n;
        let a = proj(mesh.verts[f.verts[i]]);
        let b = proj(mesh.verts[f.verts[j]]);
        // Barycentric of pp in triangle (0,0), a, b (centroid at origin).
        let det = a.0 * b.1 - a.1 * b.0;
        if det.abs() < 1e-24 {
            continue;
        }
        let wi = (pp.0 * b.1 - pp.1 * b.0) / det;
        let wj = (a.0 * pp.1 - a.1 * pp.0) / det;
        let wc = 1.0 - wi - wj;
        if wi >= -1e-9 && wj >= -1e-9 && wc >= -1e-9 {
            return Some((i, [wc, wi, wj]));
        }
    }
    // Outside the fan (non-convex face): nearest corner takes full weight.
    let mut best = 0usize;
    let mut best_d = f64::INFINITY;
    for (i, &vi) in f.verts.iter().enumerate() {
        let d = (mesh.verts[vi] - p).len_sq();
        if d < best_d {
            best_d = d;
            best = i;
        }
    }
    Some((best, [0.0, 1.0, 0.0]))
}

fn interp_uv2(src: &[[f32; 2]], i: usize, w: [f64; 3]) -> [f32; 2] {
    let n = src.len();
    let avg = src.iter().fold([0.0f32; 2], |acc, uv| [acc[0] + uv[0], acc[1] + uv[1]]);
    let inv = 1.0 / n as f32;
    let c = [avg[0] * inv, avg[1] * inv];
    let a = src[i];
    let b = src[(i + 1) % n];
    [
        (w[0] * c[0] as f64 + w[1] * a[0] as f64 + w[2] * b[0] as f64) as f32,
        (w[0] * c[1] as f64 + w[1] * a[1] as f64 + w[2] * b[1] as f64) as f32,
    ]
}

fn interp_color4(src: &[[f32; 4]], i: usize, w: [f64; 3]) -> [f32; 4] {
    let n = src.len();
    let mut avg = [0.0f32; 4];
    for c in src.iter() {
        for k in 0..4 {
            avg[k] += c[k];
        }
    }
    let inv = 1.0 / n as f32;
    let c = [avg[0] * inv, avg[1] * inv, avg[2] * inv, avg[3] * inv];
    let a = src[i];
    let b = src[(i + 1) % n];
    [
        (w[0] * c[0] as f64 + w[1] * a[0] as f64 + w[2] * b[0] as f64) as f32,
        (w[0] * c[1] as f64 + w[1] * a[1] as f64 + w[2] * b[1] as f64) as f32,
        (w[0] * c[2] as f64 + w[1] * a[2] as f64 + w[2] * b[2] as f64) as f32,
        (w[0] * c[3] as f64 + w[1] * a[3] as f64 + w[2] * b[3] as f64) as f32,
    ]
}

/// Rim-quad UVs `[u, v, inner(v), inner(u)]` interpolated in face `fi`
/// (audit A8, region mode). `pu`/`pv` are the duplicated (inset) positions.
fn rim_quad_uvs(
    mesh: &PolyMesh,
    fi: usize,
    src: &[[f32; 2]],
    ci_u: usize,
    ci_v: usize,
    pu: Vec3,
    pv: Vec3,
) -> Option<Vec<[f32; 2]>> {
    let (iu, wu) = fan_barycentric(mesh, fi, pu)?;
    let (iv, wv) = fan_barycentric(mesh, fi, pv)?;
    Some(vec![
        src[ci_u],
        src[ci_v],
        interp_uv2(src, iv, wv),
        interp_uv2(src, iu, wu),
    ])
}

fn rim_quad_colors(
    mesh: &PolyMesh,
    fi: usize,
    src: &[[f32; 4]],
    ci_u: usize,
    ci_v: usize,
    pu: Vec3,
    pv: Vec3,
) -> Option<Vec<[f32; 4]>> {
    let (iu, wu) = fan_barycentric(mesh, fi, pu)?;
    let (iv, wv) = fan_barycentric(mesh, fi, pv)?;
    Some(vec![
        src[ci_u],
        src[ci_v],
        interp_color4(src, iv, wv),
        interp_color4(src, iu, wu),
    ])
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
    // Audit A8: carry named UV & color layers (aligned ones) + active layer/pivot.
    out.uv_layers = mesh
        .uv_layers
        .iter()
        .filter(|(_, l)| l.len() == mesh.faces.len())
        .map(|(name, _)| (name.clone(), Vec::new()))
        .collect();
    out.active_uv_layer = mesh.active_uv_layer.clone();
    out.color_layers = mesh
        .color_layers
        .iter()
        .filter(|(_, l)| l.len() == mesh.faces.len())
        .map(|(name, _)| (name.clone(), Vec::new()))
        .collect();
    out.active_color_layer = mesh.active_color_layer.clone();
    out.pivot = mesh.pivot;
    out.name = mesh.name.clone();
    out.uv_seams = mesh.uv_seams.clone();
    out.edge_creases = mesh.edge_creases.clone();
    out.sharp_edges = mesh.sharp_edges.clone();
    let layer_names: Vec<String> = out.uv_layers.keys().cloned().collect();
    let color_names: Vec<String> = out.color_layers.keys().cloned().collect();

    for (fi, f) in mesh.faces.iter().enumerate() {
        if !sel_set.contains(&fi) {
            let nf_idx = out.faces.len();
            out.faces.push(f.clone());
            if mesh.sharp_faces.contains(&fi) {
                out.sharp_faces.insert(nf_idx);
            }
            for name in &layer_names {
                let row = mesh
                    .uv_layers
                    .get(name)
                    .and_then(|l| l.get(fi))
                    .cloned()
                    .unwrap_or_default();
                out.uv_layers.get_mut(name).expect("seeded").push(row);
            }
            for cname in &color_names {
                let row = mesh
                    .color_layers
                    .get(cname)
                    .and_then(|l| l.get(fi))
                    .cloned()
                    .unwrap_or_default();
                out.color_layers.get_mut(cname).expect("seeded").push(row);
            }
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
        // Interpolated inner-corner attributes (audit A8).
        let inner_weights: Vec<Option<(usize, [f64; 3])>> =
            inner_pos.iter().map(|&p| fan_barycentric(mesh, fi, p)).collect();
        let interp_with = |src: &[[f32; 2]]| -> Vec<[f32; 2]> {
            inner_weights
                .iter()
                .enumerate()
                .map(|(i, w)| match w {
                    Some((ci, ws)) => interp_uv2(src, *ci, *ws),
                    None => src[i],
                })
                .collect()
        };
        let interp_color_with = |src: &[[f32; 4]]| -> Vec<[f32; 4]> {
            inner_weights
                .iter()
                .enumerate()
                .map(|(i, w)| match w {
                    Some((ci, ws)) => interp_color4(src, *ci, *ws),
                    None => src[i],
                })
                .collect()
        };
        let inner_uvs: Option<Vec<[f32; 2]>> = (f.uvs.len() == n).then(|| {
            if opts.interpolate {
                interp_with(&f.uvs)
            } else {
                f.uvs.clone()
            }
        });
        let inner_colors: Option<Vec<[f32; 4]>> = (f.colors.len() == n).then(|| {
            if opts.interpolate {
                interp_color_with(&f.colors)
            } else {
                f.colors.clone()
            }
        });
        let f_sharp = mesh.sharp_faces.contains(&fi);
        // (layer name, Option<(source corner values, interpolated inner values)>)
        let inner_layer_data: Vec<(&String, Option<(Vec<[f32; 2]>, Vec<[f32; 2]>)>)> = layer_names
            .iter()
            .map(|name| {
                let entry = mesh.uv_layers.get(name).and_then(|layer| {
                    (layer.len() == mesh.faces.len() && layer[fi].len() == n).then(|| {
                        let inner = if opts.interpolate {
                            interp_with(&layer[fi])
                        } else {
                            layer[fi].clone()
                        };
                        (layer[fi].clone(), inner)
                    })
                });
                (name, entry)
            })
            .collect();
        let inner_color_data: Vec<(&String, Option<(Vec<[f32; 4]>, Vec<[f32; 4]>)>)> = color_names
            .iter()
            .map(|name| {
                let entry = mesh.color_layers.get(name).and_then(|layer| {
                    (layer.len() == mesh.faces.len() && layer[fi].len() == n).then(|| {
                        let inner = if opts.interpolate {
                            interp_color_with(&layer[fi])
                        } else {
                            layer[fi].clone()
                        };
                        (layer[fi].clone(), inner)
                    })
                });
                (name, entry)
            })
            .collect();

        // Rim quads
        for i in 0..n {
            let j = (i + 1) % n;
            let rim_fi = out.add_face(
                smallvec![f.verts[i], f.verts[j], inner_verts[j], inner_verts[i]],
                op_id,
                Some("rim"),
            );
            out.faces[rim_fi].mat_id = f.mat_id;
            out.faces[rim_fi].face_set = f.face_set;
            if f_sharp {
                out.sharp_faces.insert(rim_fi);
            }
            if let Some(inner_uvs) = &inner_uvs {
                out.faces[rim_fi].uvs = vec![f.uvs[i], f.uvs[j], inner_uvs[j], inner_uvs[i]];
            }
            if let Some(inner_colors) = &inner_colors {
                out.faces[rim_fi].colors =
                    vec![f.colors[i], f.colors[j], inner_colors[j], inner_colors[i]];
            }
            for (name, data) in &inner_layer_data {
                if let Some(out_layer) = out.uv_layers.get_mut(*name) {
                    let row = match data {
                        Some((src_vals, inner_vals)) => {
                            vec![src_vals[i], src_vals[j], inner_vals[j], inner_vals[i]]
                        }
                        None => Vec::new(),
                    };
                    out_layer.push(row);
                }
            }
            for (cname, data) in &inner_color_data {
                if let Some(out_layer) = out.color_layers.get_mut(*cname) {
                    let row = match data {
                        Some((src_vals, inner_vals)) => {
                            vec![src_vals[i], src_vals[j], inner_vals[j], inner_vals[i]]
                        }
                        None => Vec::new(),
                    };
                    out_layer.push(row);
                }
            }
        }
        // Inner face
        let mut inner_tags = f.tags.clone();
        if !inner_tags.iter().any(|t| t == "inner") {
            inner_tags.push("inner".into());
        }
        let inner_fi = out.add_face_with_tags(inner_verts, op_id, Some(f.lineage), &inner_tags);
        out.faces[inner_fi].mat_id = f.mat_id;
        out.faces[inner_fi].face_set = f.face_set;
        if f_sharp {
            out.sharp_faces.insert(inner_fi);
        }
        if let Some(inner_uvs) = &inner_uvs {
            out.faces[inner_fi].uvs = inner_uvs.clone();
        }
        if let Some(inner_colors) = &inner_colors {
            out.faces[inner_fi].colors = inner_colors.clone();
        }
        for (name, data) in &inner_layer_data {
            if let Some(out_layer) = out.uv_layers.get_mut(*name) {
                let row = match data {
                    Some((_src_vals, inner_vals)) => inner_vals.clone(),
                    None => Vec::new(),
                };
                out_layer.push(row);
            }
        }
        for (cname, data) in &inner_color_data {
            if let Some(out_layer) = out.color_layers.get_mut(*cname) {
                let row = match data {
                    Some((_src_vals, inner_vals)) => inner_vals.clone(),
                    None => Vec::new(),
                };
                out_layer.push(row);
            }
        }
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
    let mut candidates: Vec<(usize, usize, usize)> = Vec::new(); // (from, to, face)
    for &fi in selected {
        let f = &mesh.faces[fi];
        let m = f.verts.len();
        for i in 0..m {
            let (u, v) = (f.verts[i], f.verts[(i + 1) % m]);
            if !directed.contains(&(v, u)) {
                candidates.push((u, v, fi));
            }
        }
    }
    // Audit A9: with boundary inset disabled, mesh-boundary edges are
    // not split (the region boundary ends at the mesh edge).
    if !opts.boundary {
        let mesh_map = edge_face_map(mesh);
        candidates.retain(|&(u, v, _)| {
            let key = if u < v { (u, v) } else { (v, u) };
            mesh_map.get(&key).map(|fs| fs.len() == 2).unwrap_or(false)
        });
    }
    if candidates.is_empty() {
        if opts.boundary {
            return Err("inset: selected region has no boundary".into());
        }
        return Ok(mesh.clone());
    }
    let mut boundary_next: HashMap<usize, usize> = HashMap::new();
    let mut boundary_edges: Vec<(usize, usize, usize)> = Vec::new();
    for (u, v, fi) in candidates {
        if boundary_next.insert(u, v).is_some() {
            return Err(
                "inset: region boundary is not a simple loop (a vertex has multiple boundary edges)"
                    .into(),
            );
        }
        boundary_edges.push((u, v, fi));
    }
    // Walk boundary loops (closed), or open chains ending at
    // mesh-boundary verts when boundary inset is disabled (audit A9).
    let mut loops: Vec<(Vec<usize>, bool)> = Vec::new();
    let mut visited: HashSet<usize> = HashSet::new();
    for &(u, _, _) in &boundary_edges {
        if visited.contains(&u) {
            continue;
        }
        let mut chain: Vec<usize> = Vec::new();
        let mut cur = u;
        let closed = loop {
            if cur == u && !chain.is_empty() {
                break true;
            }
            if !visited.insert(cur) {
                if opts.boundary {
                    return Err(
                        "inset: region boundary is not a simple loop (vertex revisited)".into(),
                    );
                }
                break false;
            }
            chain.push(cur);
            match boundary_next.get(&cur) {
                Some(&nx) => cur = nx,
                None => {
                    if opts.boundary {
                        return Err(
                            "inset: region boundary is not a simple loop (open chain)".into(),
                        );
                    }
                    break false;
                }
            }
            if chain.len() > boundary_next.len() + 1 {
                return Err(
                    "inset: region boundary is not a simple loop (vertex revisited)".into(),
                );
            }
        };
        if closed && chain.len() >= 3 {
            loops.push((chain, true));
        } else if !closed && chain.len() >= 2 {
            loops.push((chain, false));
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
    for (loop_verts, closed) in &loops {
        let m = loop_verts.len();
        let closed = *closed;
        for i in 0..m {
            let v = loop_verts[i];
            let is_start = !closed && i == 0;
            let is_end = !closed && i == m - 1;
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
            if (!is_end && len_prev < 1e-12) || (!is_start && len_next < 1e-12) {
                return Err(format!("inset: boundary vertex {v} has a zero-length edge"));
            }
            let scale = if opts.relative_offset {
                if is_start {
                    len_next
                } else if is_end {
                    len_prev
                } else {
                    (len_prev + len_next) * 0.5
                }
            } else {
                1.0
            };
            let p = if opts.edge_rail && !is_start && !is_end {
                // Audit A9: rail point slides back along the previous
                // edge so its perpendicular distance to the next edge
                // line equals the (scaled) amount.
                let d_prev = (d_prev_raw - nrm * d_prev_raw.dot(nrm)).normalized();
                let d_next = (d_next_raw - nrm * d_next_raw.dot(nrm)).normalized();
                let sin_a = d_prev.cross(d_next).len();
                if sin_a > 1e-12 {
                    mesh.verts[v] - d_prev * (scale * opts.amount / sin_a)
                        + nrm * (scale * opts.depth)
                } else {
                    let n_prev = nrm.cross(d_prev);
                    let n_next = nrm.cross(d_next);
                    let unit = inset_corner_unit(n_prev, n_next, opts.even_offset, v)?;
                    mesh.verts[v] + unit * (scale * opts.amount) + nrm * (scale * opts.depth)
                }
            } else if is_start {
                let d_next = (d_next_raw - nrm * d_next_raw.dot(nrm)).normalized();
                let unit = nrm.cross(d_next);
                mesh.verts[v] + unit * (scale * opts.amount) + nrm * (scale * opts.depth)
            } else if is_end {
                let d_prev = (d_prev_raw - nrm * d_prev_raw.dot(nrm)).normalized();
                let unit = nrm.cross(d_prev);
                mesh.verts[v] + unit * (scale * opts.amount) + nrm * (scale * opts.depth)
            } else {
                let d_prev = (d_prev_raw - nrm * d_prev_raw.dot(nrm)).normalized();
                let d_next = (d_next_raw - nrm * d_next_raw.dot(nrm)).normalized();
                let n_prev = nrm.cross(d_prev);
                let n_next = nrm.cross(d_next);
                let unit = inset_corner_unit(n_prev, n_next, opts.even_offset, v)?;
                mesh.verts[v] + unit * (scale * opts.amount) + nrm * (scale * opts.depth)
            };
            inner_pos.insert(v, p);
            let nv = out.add_vert(p);
            dup.insert(v, nv);
        }
    }
    // Inner boundary edges must not collapse (amount fits the region).
    for (loop_verts, closed) in &loops {
        let m = loop_verts.len();
        let pairs = if *closed { m } else { m - 1 };
        for i in 0..pairs {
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
    // Remap selected faces onto the inset boundary, interpolating the
    // remapped corners' UVs/colors in their original faces (audit A8),
    // then add rim walls with interpolated attributes.
    for &fi in selected {
        let remapped: Vec<(usize, usize)> = out.faces[fi]
            .verts
            .iter()
            .enumerate()
            .filter_map(|(ci, &v)| dup.get(&v).map(|&nv| (ci, nv)))
            .collect();
        for &(ci, nv) in &remapped {
            out.faces[fi].verts[ci] = nv;
        }
        if !remapped.is_empty() {
            let src_face = &mesh.faces[fi];
            for &(ci, nv) in &remapped {
                let p = out.verts[nv];
                if opts.interpolate && src_face.uvs.len() == src_face.verts.len() {
                    if let Some((bi, ws)) = fan_barycentric(mesh, fi, p) {
                        let new_uv = interp_uv2(&src_face.uvs, bi, ws);
                        if ci < out.faces[fi].uvs.len() {
                            out.faces[fi].uvs[ci] = new_uv;
                        }
                    }
                }
                if opts.interpolate && src_face.colors.len() == src_face.verts.len() {
                    if let Some((bi, ws)) = fan_barycentric(mesh, fi, p) {
                        let new_c = interp_color4(&src_face.colors, bi, ws);
                        if ci < out.faces[fi].colors.len() {
                            out.faces[fi].colors[ci] = new_c;
                        }
                    }
                }
                for (name, layer) in &mesh.uv_layers {
                    if opts.interpolate
                        && layer.len() == mesh.faces.len()
                        && layer[fi].len() == src_face.verts.len()
                    {
                        if let Some((bi, ws)) = fan_barycentric(mesh, fi, p) {
                            let new_uv = interp_uv2(&layer[fi], bi, ws);
                            if let Some(out_layer) = out.uv_layers.get_mut(name) {
                                if ci < out_layer[fi].len() {
                                    out_layer[fi][ci] = new_uv;
                                }
                            }
                        }
                    }
                }
                for (cname, layer) in &mesh.color_layers {
                    if opts.interpolate
                        && layer.len() == mesh.faces.len()
                        && layer[fi].len() == src_face.verts.len()
                    {
                        if let Some((bi, ws)) = fan_barycentric(mesh, fi, p) {
                            let new_col = interp_color4(&layer[fi], bi, ws);
                            if let Some(out_layer) = out.color_layers.get_mut(cname) {
                                if ci < out_layer[fi].len() {
                                    out_layer[fi][ci] = new_col;
                                }
                            }
                        }
                    }
                }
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
        out.faces[rim_fi].face_set = mesh.faces[fi].face_set;
        if mesh.sharp_faces.contains(&fi) {
            out.sharp_faces.insert(rim_fi);
        }
        let src_face = &mesh.faces[fi];
        let ci_u = src_face.verts.iter().position(|&x| x == u);
        let ci_v = src_face.verts.iter().position(|&x| x == v);
        let expected_len = out.faces.len() - 1;
        if let (Some(ci_u), Some(ci_v)) = (ci_u, ci_v) {
            let pu = out.verts[dup[&u]];
            let pv = out.verts[dup[&v]];
            if src_face.uvs.len() == src_face.verts.len() {
                out.faces[rim_fi].uvs = if opts.interpolate {
                    rim_quad_uvs(mesh, fi, &src_face.uvs, ci_u, ci_v, pu, pv)
                        .unwrap_or_else(|| vec![
                            src_face.uvs[ci_u],
                            src_face.uvs[ci_v],
                            src_face.uvs[ci_v],
                            src_face.uvs[ci_u],
                        ])
                } else {
                    vec![
                        src_face.uvs[ci_u],
                        src_face.uvs[ci_v],
                        src_face.uvs[ci_v],
                        src_face.uvs[ci_u],
                    ]
                };
            }
            if src_face.colors.len() == src_face.verts.len() {
                out.faces[rim_fi].colors = if opts.interpolate {
                    rim_quad_colors(mesh, fi, &src_face.colors, ci_u, ci_v, pu, pv)
                        .unwrap_or_else(|| vec![
                            src_face.colors[ci_u],
                            src_face.colors[ci_v],
                            src_face.colors[ci_v],
                            src_face.colors[ci_u],
                        ])
                } else {
                    vec![
                        src_face.colors[ci_u],
                        src_face.colors[ci_v],
                        src_face.colors[ci_v],
                        src_face.colors[ci_u],
                    ]
                };
            }
            let layer_names: Vec<String> = out.uv_layers.keys().cloned().collect();
            for name in &layer_names {
                let uvs = mesh
                    .uv_layers
                    .get(name)
                    .filter(|l| l.len() == mesh.faces.len() && l[fi].len() == src_face.verts.len())
                    .map(|l| {
                        if opts.interpolate {
                            rim_quad_uvs(mesh, fi, &l[fi], ci_u, ci_v, pu, pv).unwrap_or_else(|| {
                                vec![l[fi][ci_u], l[fi][ci_v], l[fi][ci_v], l[fi][ci_u]]
                            })
                        } else {
                            vec![l[fi][ci_u], l[fi][ci_v], l[fi][ci_v], l[fi][ci_u]]
                        }
                    })
                    .unwrap_or_default();
                if let Some(out_layer) = out.uv_layers.get_mut(name) {
                    if out_layer.len() == expected_len {
                        out_layer.push(uvs);
                    }
                }
            }
            let color_names: Vec<String> = out.color_layers.keys().cloned().collect();
            for cname in &color_names {
                let cols = mesh
                    .color_layers
                    .get(cname)
                    .filter(|l| l.len() == mesh.faces.len() && l[fi].len() == src_face.verts.len())
                    .map(|l| {
                        if opts.interpolate {
                            rim_quad_colors(mesh, fi, &l[fi], ci_u, ci_v, pu, pv).unwrap_or_else(|| {
                                vec![l[fi][ci_u], l[fi][ci_v], l[fi][ci_v], l[fi][ci_u]]
                            })
                        } else {
                            vec![l[fi][ci_u], l[fi][ci_v], l[fi][ci_v], l[fi][ci_u]]
                        }
                    })
                    .unwrap_or_default();
                if let Some(out_layer) = out.color_layers.get_mut(cname) {
                    if out_layer.len() == expected_len {
                        out_layer.push(cols);
                    }
                }
            }
        } else {
            for out_layer in out.uv_layers.values_mut() {
                if out_layer.len() == expected_len {
                    out_layer.push(Vec::new());
                }
            }
            for out_layer in out.color_layers.values_mut() {
                if out_layer.len() == expected_len {
                    out_layer.push(Vec::new());
                }
            }
        }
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
            material: -1,
            mark_sharp: false,
            mark_seam: false,
            spread: 0.0,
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
                            outset: false,
                boundary: true,
                edge_rail: false,
                interpolate: true,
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
                            outset: false,
                boundary: true,
                edge_rail: false,
                interpolate: true,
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
                            outset: false,
                boundary: true,
                edge_rail: false,
                interpolate: true,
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
                            outset: false,
                boundary: true,
                edge_rail: false,
                interpolate: true,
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

    #[test]
    fn inset_preserves_uvs_on_rim_and_inner() {
        // Audit A8 regression (individual mode): quad 4x2 with planar UVs,
        // even inset 0.5 -> inner corners at (±1.5, ±0.5) must carry the
        // affine-interpolated UVs, rim quads must carry their corner UVs.
        let mut mesh = quad_mesh(2.0, 1.0);
        mesh.faces[0].uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        mesh.uv_layers.insert(
            "L0".to_string(),
            vec![vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]],
        );
        let out = inset_faces(&mesh, &FaceSelector::All, 0.5, 0.0, 1).unwrap();
        let inner = inner_face(&out);
        assert_eq!(inner.uvs.len(), 4, "inner face must carry UVs");
        for &vi in &inner.verts {
            let p = out.verts[vi];
            let ci = inner.verts.iter().position(|&x| x == vi).unwrap();
            let want = [((p.x + 2.0) / 4.0) as f32, ((p.y + 1.0) / 2.0) as f32];
            assert!(
                (inner.uvs[ci][0] - want[0]).abs() < 1e-5 && (inner.uvs[ci][1] - want[1]).abs() < 1e-5,
                "inner UV at {p:?}: got {:?}, want {want:?}",
                inner.uvs[ci]
            );
        }
        let rims: Vec<&Face> = out.faces.iter().filter(|f| f.has_tag("rim")).collect();
        assert_eq!(rims.len(), 4);
        assert!(rims.iter().all(|f| f.uvs.len() == 4), "rim faces must carry UVs");
        let layer = out.uv_layers.get("L0").expect("named layer must survive inset");
        assert_eq!(layer.len(), out.faces.len(), "layer must stay face-aligned");
        assert!(layer.iter().all(|uvs| uvs.len() == 4));
    }

    #[test]
    fn inset_region_preserves_uvs_on_rim() {
        // Audit A8 regression (region mode): rim walls of a region inset
        // must carry interpolated UVs; remapped region faces keep theirs.
        let mut mesh = grid_3x3();
        for f in &mut mesh.faces {
            f.uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        }
        let out = inset_faces_with_options(
            &mesh,
            &FaceSelector::All,
            InsetOptions {
                amount: 0.25,
                depth: 0.0,
                individual: false,
                even_offset: true,
                relative_offset: false,
                            outset: false,
                boundary: true,
                edge_rail: false,
                interpolate: true,
},
            1,
        )
        .unwrap();
        let rims: Vec<&Face> = out.faces.iter().filter(|f| f.has_tag("rim")).collect();
        assert_eq!(rims.len(), 8);
        assert!(rims.iter().all(|f| f.uvs.len() == 4), "region rim faces must carry UVs");
        assert!(out.faces.iter().all(|f| f.uvs.len() == f.verts.len()), "all faces keep UVs");
    }

    #[test]
    fn inset_keeps_partial_named_uv_layers_aligned() {
        // Audit A8: when a named UV layer has UVs on some faces and empty rows
        // on others, both individual and region inset must stay face-aligned.
        let mut mesh = grid_3x3();
        let mut partial_rows = vec![Vec::new(); mesh.faces.len()];
        partial_rows[0] = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        mesh.uv_layers.insert("PartialUV".to_string(), partial_rows);
        let indiv = inset_faces(&mesh, &FaceSelector::All, 0.15, 0.0, 1).unwrap();
        assert_eq!(indiv.uv_layers["PartialUV"].len(), indiv.faces.len());
        let region = inset_faces_with_options(
            &mesh,
            &FaceSelector::All,
            InsetOptions {
                amount: 0.15,
                individual: false,
                ..InsetOptions::default()
            },
            2,
        )
        .unwrap();
        assert_eq!(region.uv_layers["PartialUV"].len(), region.faces.len());
    }
}
