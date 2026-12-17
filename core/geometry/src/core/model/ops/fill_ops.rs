//! Blender BMesh `contextual_create`, `holes_fill`, `grid_fill`, and `flip_quad_tessellation` (audit A28).

use super::*;

/// Creates a loose edge (2 verts) or a face (>= 3 distinct verts) in `mesh`
/// (`bmesh.ops.contextual_create`).
pub fn contextual_create(
    mesh: &PolyMesh,
    vert_indices: &[usize],
    op_id: u32,
) -> Result<PolyMesh, String> {
    let mut unique: Vec<usize> = Vec::with_capacity(vert_indices.len());
    for &vi in vert_indices {
        if vi >= mesh.verts.len() {
            return Err(format!("[CHECK] contextual_create vertex {vi} out of range"));
        }
        if !unique.contains(&vi) {
            unique.push(vi);
        }
    }
    if unique.len() < 2 {
        return Err("[CHECK] contextual_create needs at least 2 distinct vertices".into());
    }
    let mut out = mesh.clone();
    if unique.len() == 2 {
        out.add_loose_edge(unique[0], unique[1]);
        return Ok(out);
    }
    let fi = out.add_face(SmallVec::from_vec(unique), op_id, None);
    for layer in out.uv_layers.values_mut() {
        if layer.len() == fi {
            layer.push(vec![[0.0, 0.0]; out.faces[fi].verts.len()]);
        }
    }
    for layer in out.color_layers.values_mut() {
        if layer.len() == fi {
            layer.push(vec![[1.0, 1.0, 1.0, 1.0]; out.faces[fi].verts.len()]);
        }
    }
    Ok(out)
}

/// Fills closed boundary edge loops incident to `sel` with polygon caps
/// (`bmesh.ops.holes_fill`, sides <= `sides_max`, 0 = unlimited).
pub fn holes_fill_selected(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    sides_max: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<(usize, usize)> = sel
        .select(mesh)
        .into_iter()
        .map(|(a, b)| edge_key(a, b))
        .collect();
    // Directed half-edges from faces: boundary half-edge (u, v) lacks (v, u).
    let mut directed: HashSet<(usize, usize)> = HashSet::new();
    for f in &mesh.faces {
        let m = f.verts.len();
        for i in 0..m {
            directed.insert((f.verts[i], f.verts[(i + 1) % m]));
        }
    }
    // Hole next-edge map in cap orientation (reverse of existing boundary half-edge).
    let mut next_map: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &(u, v) in &directed {
        if !directed.contains(&(v, u)) {
            next_map.entry(v).or_default().push(u);
        }
    }
    let mut visited_dir: HashSet<(usize, usize)> = HashSet::new();
    let mut caps: Vec<Vec<usize>> = Vec::new();
    for (&start, tos) in &next_map {
        for &first_to in tos {
            if visited_dir.contains(&(start, first_to)) {
                continue;
            }
            let mut loop_v = vec![start];
            let mut cur_u = start;
            let mut cur_v = first_to;
            let mut closed = false;
            for _ in 0..=directed.len() {
                visited_dir.insert((cur_u, cur_v));
                if cur_v == start {
                    closed = true;
                    break;
                }
                loop_v.push(cur_v);
                if let Some(cands) = next_map.get(&cur_v) {
                    if let Some(&nx) = cands.iter().find(|&&w| !visited_dir.contains(&(cur_v, w))) {
                        cur_u = cur_v;
                        cur_v = nx;
                    } else {
                        break;
                    }
                } else {
                    break;
                }
            }
            if closed && loop_v.len() >= 3 {
                let touches_sel = selected.is_empty()
                    || (0..loop_v.len()).any(|i| {
                        selected.contains(&edge_key(loop_v[i], loop_v[(i + 1) % loop_v.len()]))
                    });
                if touches_sel && (sides_max == 0 || loop_v.len() <= sides_max) {
                    caps.push(loop_v);
                }
            }
        }
    }
    let mut out = mesh.clone();
    for cap in caps {
        let k = cap.len();
        let fi = out.add_face(SmallVec::from_vec(cap), op_id, Some("hole_fill"));
        for layer in out.uv_layers.values_mut() {
            if layer.len() == fi {
                layer.push(vec![[0.0, 0.0]; k]);
            }
        }
        for layer in out.color_layers.values_mut() {
            if layer.len() == fi {
                layer.push(vec![[1.0, 1.0, 1.0, 1.0]; k]);
            }
        }
    }
    Ok(out)
}

/// Fills a closed even-length boundary loop with a Coons-patch all-quad grid
/// (`bmesh.ops.grid_fill`).
pub fn grid_fill_loop(
    mesh: &PolyMesh,
    loop_verts: &[usize],
    span_u: Option<usize>,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let n = loop_verts.len();
    if n < 4 || n % 2 != 0 {
        return Err(format!(
            "[CHECK] grid_fill_loop requires an even loop of length >= 4 (got {n})"
        ));
    }
    for &vi in loop_verts {
        if vi >= mesh.verts.len() {
            return Err(format!("[CHECK] grid_fill_loop vert {vi} out of range"));
        }
    }
    let su = span_u.unwrap_or(n / 4).max(1);
    let half = n / 2;
    if su >= half {
        return Err(format!(
            "[CHECK] grid_fill_loop span_u ({su}) must be < loop.len()/2 ({half})"
        ));
    }
    let sv = half - su;
    // Partition perimeter into 4 sides:
    // bottom (0..=su), right (su..=su+sv), top (su+sv..=2*su+sv), left (2*su+sv..=n).
    let pt = |k: usize| loop_verts[k % n];
    let mut out = mesh.clone();
    let mut grid = vec![vec![0usize; su + 1]; sv + 1];
    for i in 0..=su {
        grid[0][i] = pt(i);
        grid[sv][su - i] = pt(su + sv + i);
    }
    for j in 0..=sv {
        grid[j][su] = pt(su + j);
        grid[sv - j][0] = pt(2 * su + sv + j);
    }
    let p00 = out.verts[grid[0][0]];
    let p10 = out.verts[grid[0][su]];
    let p11 = out.verts[grid[sv][su]];
    let p01 = out.verts[grid[sv][0]];
    let vn_ok = out.vertex_normals.len() == out.verts.len();
    for j in 1..sv {
        let v = j as f64 / sv as f64;
        for i in 1..su {
            let u = i as f64 / su as f64;
            let pu = out.verts[grid[j][0]] * (1.0 - u) + out.verts[grid[j][su]] * u;
            let pv = out.verts[grid[0][i]] * (1.0 - v) + out.verts[grid[sv][i]] * v;
            let pbil = p00 * ((1.0 - u) * (1.0 - v))
                + p10 * (u * (1.0 - v))
                + p11 * (u * v)
                + p01 * ((1.0 - u) * v);
            let idx = out.add_vert(pu + pv - pbil);
            if vn_ok {
                out.vertex_normals.push(Vec3::Z);
            }
            grid[j][i] = idx;
        }
    }
    for j in 0..sv {
        for i in 0..su {
            let fi = out.add_face(
                smallvec![grid[j][i], grid[j][i + 1], grid[j + 1][i + 1], grid[j + 1][i]],
                op_id,
                Some("grid_fill"),
            );
            for layer in out.uv_layers.values_mut() {
                if layer.len() == fi {
                    layer.push(vec![[0.0, 0.0]; 4]);
                }
            }
            for layer in out.color_layers.values_mut() {
                if layer.len() == fi {
                    layer.push(vec![[1.0, 1.0, 1.0, 1.0]; 4]);
                }
            }
        }
    }
    Ok(out)
}

/// Flips the triangulation diagonal across pairs of selected adjacent triangles forming quads
/// (`bmesh.ops.flip_quad_tessellation`).
pub fn flip_quad_tessellation(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut out = mesh.clone();
    let mut edge_tris: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for &fi in &selected {
        let f = &mesh.faces[fi];
        if f.verts.len() == 3 {
            for i in 0..3 {
                edge_tris
                    .entry(edge_key(f.verts[i], f.verts[(i + 1) % 3]))
                    .or_default()
                    .push(fi);
            }
        }
    }
    let mut flipped_edges = Vec::new();
    let mut used_faces = HashSet::new();
    for (ek, fs) in edge_tris {
        if fs.len() == 2 && !used_faces.contains(&fs[0]) && !used_faces.contains(&fs[1]) {
            if op_try_flip_edge(&mut out, ek, op_id) {
                used_faces.insert(fs[0]);
                used_faces.insert(fs[1]);
                flipped_edges.push(ek);
            }
        }
    }
    let _ = flipped_edges;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::make_box;

    #[test]
    fn contextual_holes_grid_fill_and_flip_quad_work() {
        let mut open = make_box(2.0, 2.0, 2.0, 1);
        open.faces.remove(0);
        let filled = holes_fill_selected(&open, &EdgeSelector::All, 0, 2).unwrap();
        let inv = crate::invariants::MeshInvariants::compute(&filled);
        assert!(inv.watertight && inv.non_manifold_edges == 0, "{inv:?}");

        let edge_mesh = contextual_create(&open, &[0, 4], 2).unwrap();
        assert!(edge_mesh.loose_edges.contains(&edge_key(0, 4)));

        // Square perimeter split into 8 boundary verts -> 2x2 quad grid fill -> 4 quads.
        let mut ring = PolyMesh::new();
        for (x, y) in [
            (0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (2.0, 1.0),
            (2.0, 2.0), (1.0, 2.0), (0.0, 2.0), (0.0, 1.0),
        ] {
            ring.add_vert(Vec3::new(x, y, 0.0));
        }
        let gf = grid_fill_loop(&ring, &(0..8).collect::<Vec<_>>(), Some(2), 3).unwrap();
        assert_eq!(gf.faces.len(), 4);
        assert!(gf.faces.iter().all(|f| f.verts.len() == 4));

        // 2 triangles forming a unit square: flip_quad_tessellation swaps diagonal.
        let mut quad_tri = PolyMesh::new();
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            quad_tri.add_vert(Vec3::new(x, y, 0.0));
        }
        quad_tri.add_face(smallvec![0, 1, 2], 1, None);
        quad_tri.add_face(smallvec![0, 2, 3], 1, None);
        let flipped = flip_quad_tessellation(&quad_tri, &FaceSelector::All, 4).unwrap();
        assert!(flipped.faces.iter().all(|f| !(f.verts.contains(&0) && f.verts.contains(&2))));
    }
}
