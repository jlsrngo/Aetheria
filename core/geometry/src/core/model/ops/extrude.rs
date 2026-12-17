//! Mesh operator: extrude (`geometry::core::model::ops::extrude`, parity G41 split).

use super::*;

/// Copy material/UV/color from source face corner `ci` (and its successor)
/// onto a wall quad `[u, v, nv, nu]` whose first two corners are that edge
/// (audit A6; Blender copies loop attributes onto extrude walls).
fn apply_wall_attributes(mesh: &PolyMesh, src_fi: usize, ci: usize, wall: &mut Face) {
    let src = &mesh.faces[src_fi];
    wall.mat_id = src.mat_id;
    let n = src.verts.len();
    if n == 0 || ci >= n {
        return;
    }
    let cj = (ci + 1) % n;
    if src.uvs.len() == n {
        wall.uvs = vec![src.uvs[ci], src.uvs[cj], src.uvs[cj], src.uvs[ci]];
    }
    if src.colors.len() == n {
        wall.colors = vec![src.colors[ci], src.colors[cj], src.colors[cj], src.colors[ci]];
    }
}

fn push_wall_layers(
    src_mesh: &PolyMesh,
    out: &mut PolyMesh,
    src_fi: usize,
    ci: usize,
    wall_fi: usize,
    face_sources: &mut Vec<(usize, Vec<usize>)>,
) {
    if src_mesh.sharp_faces.contains(&src_fi) {
        out.sharp_faces.insert(wall_fi);
    }
    let n = src_mesh.faces[src_fi].verts.len();
    let corners = if n > 0 && ci < n {
        let cj = (ci + 1) % n;
        vec![ci, cj, cj, ci]
    } else {
        Vec::new()
    };
    while face_sources.len() < wall_fi {
        face_sources.push((src_fi, Vec::new()));
    }
    if face_sources.len() == wall_fi {
        face_sources.push((src_fi, corners.clone()));
    } else {
        face_sources[wall_fi] = (src_fi, corners.clone());
    }
    for (name, src_rows) in &src_mesh.uv_layers {
        let entry = match src_rows.get(src_fi) {
            Some(row) if !corners.is_empty() && row.len() == n => {
                corners.iter().map(|&c| row[c]).collect()
            }
            _ => Vec::new(),
        };
        if let Some(out_layer) = out.uv_layers.get_mut(name) {
            if out_layer.len() == wall_fi {
                out_layer.push(entry);
            }
        }
    }
    for (name, src_rows) in &src_mesh.color_layers {
        let entry = match src_rows.get(src_fi) {
            Some(row) if !corners.is_empty() && row.len() == n => {
                corners.iter().map(|&c| row[c]).collect()
            }
            _ => Vec::new(),
        };
        if let Some(out_layer) = out.color_layers.get_mut(name) {
            if out_layer.len() == wall_fi {
                out_layer.push(entry);
            }
        }
    }
}

/// Extrude selected faces along their average normal (or explicit offset vector),
/// replacing the selected patch with clean side walls and an extruded cap.
pub fn extrude_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    dist: f64,
    dir: Option<Vec3>,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let mut sorted_selected: Vec<usize> = sel.select(mesh);
    sorted_selected.sort_unstable();
    sorted_selected.dedup();
    if sorted_selected.is_empty() {
        return Err("extrude: face selector matched 0 faces".into());
    }
    let selected: HashSet<usize> = sorted_selected.iter().copied().collect();
    let avg_normal = if let Some(d) = dir {
        d.normalized()
    } else {
        let mut s = Vec3::ZERO;
        for &fi in &sorted_selected {
            s += mesh.face_normal(fi);
        }
        s.normalized()
    };
    if avg_normal.len_sq() < 1e-12 {
        return Err("extrude: selected faces have zero average normal".into());
    }
    let offset = avg_normal * dist;
    if !offset.is_finite() {
        return Err(format!("extrude: distance must be finite (got {dist})"));
    }

    // Inward extrusion (offset against the selected faces' own normals) cannot be built by
    // stitching walls: they would fold back through the solid and the moved cap would pass
    // through it. It is a pocket: subtract the swept prism from the part instead.
    let mut own_normal = Vec3::ZERO;
    for &fi in &sorted_selected {
        own_normal += mesh.face_normal(fi) * mesh.face_area(fi);
    }
    if offset.dot(own_normal) < 0.0 {
        return extrude_inward_pocket(mesh, &selected, offset, dist, op_id);
    }

    let mut out = mesh.clone();
    let mut face_sources: Vec<(usize, Vec<usize>)> = (0..mesh.faces.len())
        .map(|fi| (fi, (0..mesh.faces[fi].verts.len()).collect()))
        .collect();
    // Collect boundary directed edges of the selected region
    let mut sel_dir_edges: HashSet<(usize, usize)> = HashSet::new();
    let mut sel_verts: HashSet<usize> = HashSet::new();
    for &fi in &selected {
        let fv = &mesh.faces[fi].verts;
        let n = fv.len();
        for i in 0..n {
            sel_verts.insert(fv[i]);
            sel_dir_edges.insert((fv[i], fv[(i + 1) % n]));
        }
    }

    // Duplicate vertices belonging to the selected patch
    let mut dup_map: HashMap<usize, usize> = HashMap::new();
    let mut sorted_verts: Vec<usize> = sel_verts.into_iter().collect();
    sorted_verts.sort_unstable();
    for v in sorted_verts {
        let nv = out.add_vert(mesh.verts[v] + offset);
        dup_map.insert(v, nv);
    }

    // Move selected faces onto duplicated vertices (preserving tags + adding "cap").
    // Iterate in sorted face-index order so newly allocated analytic surface IDs are deterministic.
    let mut shifted_surfs: HashMap<u32, u32> = HashMap::new();
    for &fi in &sorted_selected {
        for vi in &mut out.faces[fi].verts {
            *vi = dup_map[vi];
        }
        if let Some(sr) = out.faces[fi].surface {
            if let Some(base) = out.surfaces.get(sr.id as usize).copied() {
                let new_id = *shifted_surfs.entry(sr.id).or_insert_with(|| {
                    out.add_surface(base.translated(offset))
                });
                out.faces[fi].surface = Some(crate::analytic::SurfaceRef::new(new_id, sr.same_sense));
            } else {
                out.faces[fi].surface = None;
            }
        }
        out.faces[fi].add_tag("cap");
        out.faces[fi].op_id = op_id;
    }

    // Stitch boundary edges of the selected region with quad walls.
    // Audit A6: walls inherit material/UV/color from the cap face owning
    // the directed boundary edge (Blender copies loop attributes).
    let mut edge_source: HashMap<(usize, usize), (usize, usize)> = HashMap::new();
    for &fi in &sorted_selected {
        let fv = &mesh.faces[fi].verts;
        let n = fv.len();
        for i in 0..n {
            edge_source.insert((fv[i], fv[(i + 1) % n]), (fi, i));
        }
    }
    let mut wall_edges: Vec<(usize, usize)> = sel_dir_edges
        .iter()
        .copied()
        .filter(|&(u, v)| !sel_dir_edges.contains(&(v, u)))
        .collect();
    wall_edges.sort_unstable();
    for (u, v) in wall_edges {
        let nu = dup_map[&u];
        let nv = dup_map[&v];
        let wall_fi = out.add_face(smallvec![u, v, nv, nu], op_id, Some("wall"));
        if let Some(&(src_fi, ci)) = edge_source.get(&(u, v)) {
            apply_wall_attributes(&mesh, src_fi, ci, &mut out.faces[wall_fi]);
            push_wall_layers(mesh, &mut out, src_fi, ci, wall_fi, &mut face_sources);
        }
    }
    if !mesh.named_attributes.is_empty() {
        PolyMesh::remap_face_corner_attrs_from_sources(mesh, &mut out, &face_sources);
    }

    out.compact_unused_verts();
    out.ensure_outward_winding();
    Ok(out)
}

/// Extrudes each selected face individually along its own normal (Blender BMesh
/// `extrude_face_region` individual mode, §3): unlike [`extrude_faces`],
/// adjacent selected faces are NOT merged into a shared cap — each face gets
/// its own duplicated cap vertices and complete ring of side walls.
pub fn extrude_faces_individual(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    dist: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !dist.is_finite() {
        return Err(format!(
            "[CHECK] extrude_faces_individual: distance must be finite (got {dist})"
        ));
    }
    let mut sorted_selected: Vec<usize> = sel.select(mesh);
    sorted_selected.sort_unstable();
    sorted_selected.dedup();
    if sorted_selected.is_empty() {
        return Err("[CHECK] extrude_faces_individual: face selector matched 0 faces".into());
    }
    if dist.abs() <= 1e-12 {
        return Ok(mesh.clone());
    }

    let mut out = mesh.clone();
    let mut face_sources: Vec<(usize, Vec<usize>)> = (0..mesh.faces.len())
        .map(|fi| (fi, (0..mesh.faces[fi].verts.len()).collect()))
        .collect();
    for &fi in &sorted_selected {
        let n = mesh.face_normal(fi).normalized();
        if n.len_sq() < 1e-12 {
            return Err(format!(
                "[CHECK] extrude_faces_individual: selected face {fi} has zero normal"
            ));
        }
        let offset = n * dist;
        let orig_verts: Vec<usize> = out.faces[fi].verts.iter().copied().collect();
        let m = orig_verts.len();
        if m < 3 {
            continue;
        }
        let mut new_verts: SmallVec<[usize; 4]> = SmallVec::with_capacity(m);
        for &vi in &orig_verts {
            new_verts.push(out.add_vert(mesh.verts[vi] + offset));
        }
        for i in 0..m {
            let u = orig_verts[i];
            let v = orig_verts[(i + 1) % m];
            let nu = new_verts[i];
            let nv = new_verts[(i + 1) % m];
            let wall_fi = out.add_face(smallvec![u, v, nv, nu], op_id, Some("wall"));
            // Audit A6: walls inherit material/UV/color from their face.
            apply_wall_attributes(&mesh, fi, i, &mut out.faces[wall_fi]);
            push_wall_layers(mesh, &mut out, fi, i, wall_fi, &mut face_sources);
        }
        out.faces[fi].verts = new_verts;
        if let Some(sr) = out.faces[fi].surface {
            if let Some(base) = out.surfaces.get(sr.id as usize).copied() {
                let new_id = out.add_surface(base.translated(offset));
                out.faces[fi].surface = Some(SurfaceRef::new(new_id, sr.same_sense));
            } else {
                out.faces[fi].surface = None;
            }
        }
        out.faces[fi].add_tag("cap");
        out.faces[fi].op_id = op_id;
    }
    if !mesh.named_attributes.is_empty() {
        PolyMesh::remap_face_corner_attrs_from_sources(mesh, &mut out, &face_sources);
    }

    out.compact_unused_verts();
    out.ensure_outward_winding();
    Ok(out)
}

/// Extrudes selected vertices (Blender BMesh `extrude_vert_indiv`, audit A7):
/// creates a duplicate vertex at `+offset` and a bare wireframe edge in
/// `PolyMesh::loose_edges` connecting `(v, nv)` without stretching or detaching
/// any existing incident faces.
pub fn extrude_verts(
    mesh: &PolyMesh,
    vert_indices: &[usize],
    offset: Vec3,
    _op_id: u32,
) -> Result<PolyMesh, String> {
    if !offset.is_finite() {
        return Err("[CHECK] extrude_verts offset must be finite".into());
    }
    let mut selected: Vec<usize> = vert_indices.to_vec();
    selected.sort_unstable();
    selected.dedup();
    if selected.is_empty() {
        return Err("extrude_verts: no vertices selected".into());
    }
    for &vi in &selected {
        if vi >= mesh.verts.len() {
            return Err(format!("[CHECK] extrude_verts index {vi} out of range"));
        }
    }
    let mut out = mesh.clone();
    for &v in &selected {
        let nv = out.add_vert(mesh.verts[v] + offset);
        out.add_loose_edge(v, nv);
    }
    Ok(out)
}

/// Extrudes selected edges (Blender BMesh `extrude_edge_only`, kernel parity K3 / audit A7):
/// original faces stay attached to their original vertices; each selected edge creates
/// a wall quad connecting `(a, b)` to duplicated `(db, da)` at `+offset` with winding
/// consistent with any incident face.
pub fn extrude_edges(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    offset: Vec3,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !offset.is_finite() {
        return Err("[CHECK] extrude_edges offset must be finite".into());
    }
    let mut edges: Vec<(usize, usize)> = sel.select(mesh);
    edges.sort_unstable();
    edges.dedup();
    if edges.is_empty() {
        return Err("extrude_edges: edge selector matched 0 edges".into());
    }
    let map = edge_face_map(mesh);
    let mut out = mesh.clone();
    let mut dup: HashMap<usize, usize> = HashMap::new();
    let mut endpoints: Vec<usize> = edges.iter().flat_map(|&(a, b)| [a, b]).collect();
    endpoints.sort_unstable();
    endpoints.dedup();
    for v in endpoints {
        let nv = out.add_vert(mesh.verts[v] + offset);
        dup.insert(v, nv);
    }
    for &(a, b) in &edges {
        let (da, db) = (dup[&a], dup[&b]);
        let mut verts = smallvec![a, b, db, da];
        let mut mat_id = 0;
        if let Some(faces) = map.get(&(a, b)) {
            if let Some(&fi) = faces.first() {
                mat_id = mesh.faces[fi].mat_id;
                let fv = &mesh.faces[fi].verts;
                let m = fv.len();
                let forward = (0..m).any(|i| fv[i] == a && fv[(i + 1) % m] == b);
                if forward {
                    // Wall quad shares edge `(a, b)` in opposite half-edge direction `(b -> a)`
                    // for consistent manifold orientation with Blender `extrude_edge_only`.
                    verts = smallvec![b, a, da, db];
                }
            }
        }
        let first_vert = verts[0];
        let wall_fi = out.add_face(verts, op_id, Some("wall"));
        out.faces[wall_fi].mat_id = mat_id;
        if let Some(faces) = map.get(&(a, b)) {
            if let Some(&fi) = faces.first() {
                if let Some(ci) = mesh.faces[fi].verts.iter().position(|&x| x == first_vert) {
                    apply_wall_attributes(&mesh, fi, ci, &mut out.faces[wall_fi]);
                }
            }
        }
    }
    Ok(out)
}

/// Inward `extrude`: removes the prism swept by the selected faces along `offset`.
fn extrude_inward_pocket(
    mesh: &PolyMesh,
    selected: &HashSet<usize>,
    offset: Vec3,
    dist: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let mut sel_sorted: Vec<usize> = selected.iter().copied().collect();
    sel_sorted.sort_unstable();
    let mut tool = PolyMesh::new();
    let mut top: HashMap<usize, usize> = HashMap::new();
    let mut bot: HashMap<usize, usize> = HashMap::new();
    let mut dir_edges: HashSet<(usize, usize)> = HashSet::new();
    for &fi in &sel_sorted {
        let fv = &mesh.faces[fi].verts;
        let n = fv.len();
        for i in 0..n {
            let v = fv[i];
            top.entry(v).or_insert_with(|| {
                let t = tool.add_vert(mesh.verts[v]);
                let b = tool.add_vert(mesh.verts[v] + offset);
                bot.insert(v, b);
                t
            });
            dir_edges.insert((v, fv[(i + 1) % n]));
        }
    }
    for &fi in &sel_sorted {
        let fv = &mesh.faces[fi].verts;
        let up: SmallVec<[usize; 4]> = fv.iter().map(|v| top[v]).collect();
        let down: SmallVec<[usize; 4]> = fv.iter().rev().map(|v| bot[v]).collect();
        tool.add_face(up, op_id, None);
        tool.add_face(down, op_id, None);
    }
    let mut walls: Vec<(usize, usize)> = dir_edges.iter().copied().filter(|&(u, v)| !dir_edges.contains(&(v, u))).collect();
    walls.sort_unstable();
    for (u, v) in walls {
        tool.add_face(smallvec![top[&v], top[&u], bot[&u], bot[&v]], op_id, None);
    }
    let tool_vol = tool.signed_volume();
    if !tool_vol.is_finite() || tool_vol.abs() < 1e-300 {
        return Err(format!("extrude: distance {dist} sweeps no volume (selected faces are parallel to the extrusion direction)"));
    }
    if tool_vol < 0.0 {
        tool.flip_winding();
    }
    let mut out = crate::boolean::boolean_op(mesh, &tool, crate::boolean::BoolOp::Difference, Some("extrude"), op_id)
        .map_err(|e| format!("extrude: inward distance {dist} could not be cut as a pocket ({e})"))?;
    if out.faces.is_empty() {
        return Err(format!("extrude: inward distance {dist} pushes the selected faces through the whole part (nothing would remain)"));
    }
    let dir = offset.normalized();
    for fi in 0..out.faces.len() {
        if out.faces[fi].has_tag("bool:extrude") {
            let tag = if out.face_normal(fi).dot(dir) < -0.5 { "cap" } else { "wall" };
            out.faces[fi].add_tag(tag);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extrude_verts_creates_loose_connector_edge_like_blender() {
        let base = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        let orig = base.verts[0];
        let edges_before = crate::core::model::attributes::mesh_edge_list(&base).len();
        let mut out = extrude_verts(&base, &[0], Vec3::new(0.0, 0.0, 1.0), 5).unwrap();
        assert_eq!(out.verts.len(), base.verts.len() + 1);
        let dup_idx = base.verts.len();
        assert_eq!(out.verts[dup_idx], orig + Vec3::new(0.0, 0.0, 1.0));
        // Blender parity: original vertex keeps its incident faces; new vertex has
        // 0 faces and 1 bare connector edge `(0, dup_idx)` in `loose_edges`.
        let before = base.faces.iter().filter(|f| f.verts.contains(&0)).count();
        let after = out.faces.iter().filter(|f| f.verts.contains(&0)).count();
        assert_eq!(before, after);
        assert!(!out.faces.iter().any(|f| f.verts.contains(&dup_idx)));
        assert!(out.loose_edges.contains(&(0, dup_idx)));
        assert_eq!(
            crate::core::model::attributes::mesh_edge_list(&out).len(),
            edges_before + 1
        );
        out.compact_unused_verts();
        assert_eq!(out.verts.len(), base.verts.len() + 1, "loose edge endpoint survives compact");
        // Errors: empty selection, out-of-range index, non-finite offset.
        assert!(extrude_verts(&base, &[], Vec3::Z, 5).is_err());
        assert!(extrude_verts(&base, &[999], Vec3::Z, 5).is_err());
        assert!(extrude_verts(&base, &[0], Vec3::new(f64::NAN, 0.0, 0.0), 5).is_err());
    }

    #[test]
    fn extrude_edges_builds_wall_and_keeps_original_face_manifold() {
        // Single quad: extruding all four edges up by 1 yields the original base
        // quad at z=0 plus four walls up to z=1 (matching Blender `extrude_edge_only`).
        let mut mesh = PolyMesh::new();
        for &(x, y) in &[(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            mesh.add_vert(Vec3::new(x, y, 0.0));
        }
        mesh.faces.push(Face::new(smallvec![0, 1, 2, 3], 1, 1));
        let out = extrude_edges(&mesh, &EdgeSelector::All, Vec3::new(0.0, 0.0, 1.0), 5).unwrap();
        assert_eq!(out.verts.len(), 8);
        assert_eq!(out.faces.len(), 5, "base quad + 4 walls");
        assert_eq!(out.faces.iter().filter(|f| f.has_tag("wall")).count(), 4);
        assert_eq!(out.faces[0].verts.as_slice(), &[0, 1, 2, 3]);
        assert!(extrude_edges(
            &mesh,
            &EdgeSelector::All,
            Vec3::new(f64::INFINITY, 0.0, 0.0),
            5
        )
        .is_err());
    }

    #[test]
    fn extrude_faces_individual_separates_adjacent_faces() {
        // Build a 2x1 subdivided box manually: verts at x in {-2, 0, 2}, y in {-1, 1}, z in {-1, 1}.
        let top_sel = FaceSelector::Top;
        let mut m = PolyMesh::new();
        let coords = [
            (-2.0, -1.0, -1.0), // 0
            (0.0, -1.0, -1.0),  // 1
            (2.0, -1.0, -1.0),  // 2
            (2.0, 1.0, -1.0),   // 3
            (0.0, 1.0, -1.0),   // 4
            (-2.0, 1.0, -1.0),  // 5
            (-2.0, -1.0, 1.0),  // 6
            (0.0, -1.0, 1.0),   // 7
            (2.0, -1.0, 1.0),   // 8
            (2.0, 1.0, 1.0),    // 9
            (0.0, 1.0, 1.0),    // 10
            (-2.0, 1.0, 1.0),   // 11
        ];
        for &(x, y, z) in &coords {
            m.add_vert(Vec3::new(x, y, z));
        }
        // Bottom (CCW looking from outside -Z)
        m.add_face(smallvec![0, 5, 4, 1], 1, None);
        m.add_face(smallvec![1, 4, 3, 2], 1, None);
        // Top (+Z)
        m.add_face(smallvec![6, 7, 10, 11], 1, None);
        m.add_face(smallvec![7, 8, 9, 10], 1, None);
        // Sides
        m.add_face(smallvec![0, 1, 7, 6], 1, None);
        m.add_face(smallvec![1, 2, 8, 7], 1, None);
        m.add_face(smallvec![2, 3, 9, 8], 1, None);
        m.add_face(smallvec![3, 4, 10, 9], 1, None);
        m.add_face(smallvec![4, 5, 11, 10], 1, None);
        m.add_face(smallvec![5, 0, 6, 11], 1, None);
        let two_quad_box = m;

        let region = extrude_faces(&two_quad_box, &top_sel, 1.0, None, 3).unwrap();
        let indiv = extrude_faces_individual(&two_quad_box, &top_sel, 1.0, 3).unwrap();
        let reg_walls = region.faces.iter().filter(|f| f.has_tag("wall")).count();
        let ind_walls = indiv.faces.iter().filter(|f| f.has_tag("wall")).count();
        assert_eq!(reg_walls, 6, "region extrude merges shared edge (6 outer walls)");
        assert_eq!(ind_walls, 8, "individual extrude emits 4 walls per face (8 total)");
        // Both extruded caps are independent (no shared verts between the 2 caps in `indiv`)
        let caps: Vec<&Face> = indiv.faces.iter().filter(|f| f.has_tag("cap")).collect();
        assert_eq!(caps.len(), 2);
        assert!(caps[0].verts.iter().all(|v| !caps[1].verts.contains(v)));
        let inv = crate::invariants::MeshInvariants::compute(&indiv);
        assert!(inv.watertight && inv.non_manifold_edges == 0, "{inv:?}");
        // Analytical volume: original 4*2*2=16 + two 2*2*1=8 => 24.
        assert!((indiv.signed_volume() - 24.0).abs() < 1e-6);
    }

    #[test]
    fn extrude_walls_inherit_material_and_uv() {
        // Audit A6 regression: wall faces must carry the source face's
        // material and corner UVs, not default mat 0 / empty UVs.
        let mut b = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        for f in &mut b.faces {
            f.mat_id = 2;
            f.uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        }
        let region = extrude_faces(&b, &FaceSelector::Top, 0.5, None, 3).unwrap();
        let walls: Vec<&Face> = region.faces.iter().filter(|f| f.has_tag("wall")).collect();
        assert!(!walls.is_empty());
        assert!(walls.iter().all(|f| f.mat_id == 2), "region wall mat_ids: {:?}", walls.iter().map(|f| f.mat_id).collect::<Vec<_>>());
        assert!(walls.iter().all(|f| f.uvs.len() == 4), "region walls must carry UVs");

        let indiv = extrude_faces_individual(&b, &FaceSelector::Top, 0.5, 3).unwrap();
        let walls: Vec<&Face> = indiv.faces.iter().filter(|f| f.has_tag("wall")).collect();
        assert!(!walls.is_empty());
        assert!(walls.iter().all(|f| f.mat_id == 2), "individual wall mat_ids: {:?}", walls.iter().map(|f| f.mat_id).collect::<Vec<_>>());
        assert!(walls.iter().all(|f| f.uvs.len() == 4), "individual walls must carry UVs");
    }
}

