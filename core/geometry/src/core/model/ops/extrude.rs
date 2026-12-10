//! Mesh operator: extrude (`geometry::core::model::ops::extrude`, parity G41 split).

use super::*;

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

    // Stitch boundary edges of the selected region with quad walls
    let mut wall_edges: Vec<(usize, usize)> = sel_dir_edges
        .iter()
        .copied()
        .filter(|&(u, v)| !sel_dir_edges.contains(&(v, u)))
        .collect();
    wall_edges.sort_unstable();
    for (u, v) in wall_edges {
        let nu = dup_map[&u];
        let nv = dup_map[&v];
        out.add_face(smallvec![u, v, nv, nu], op_id, Some("wall"));
    }

    out.compact_unused_verts();
    out.ensure_outward_winding();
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

