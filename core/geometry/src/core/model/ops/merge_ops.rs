//! Blender BMesh `pointmerge`, `collapse` (edges), `weld_verts`, and `find_doubles` (audit A28).

use super::*;

/// Finds clusters/pairs of vertices within `dist` without modifying geometry
/// (`bmesh.ops.find_doubles`). Returns pairs `(keeper_idx, duplicate_idx)` with `keeper < duplicate`.
pub fn find_doubles(mesh: &PolyMesh, dist: f64) -> Result<Vec<(usize, usize)>, String> {
    if !dist.is_finite() || dist < 0.0 {
        return Err("[CHECK] find_doubles dist must be finite and >= 0".into());
    }
    let d2 = dist * dist;
    let mut pairs = Vec::new();
    for i in 0..mesh.verts.len() {
        for j in (i + 1)..mesh.verts.len() {
            if (mesh.verts[i] - mesh.verts[j]).len_sq() <= d2 {
                pairs.push((i, j));
            }
        }
    }
    Ok(pairs)
}

/// Merges all `vert_indices` onto `merge_co` (`bmesh.ops.pointmerge`), splitting self-repeating loops.
pub fn pointmerge_verts(
    mesh: &PolyMesh,
    vert_indices: &[usize],
    merge_co: Vec3,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !merge_co.is_finite() {
        return Err("[CHECK] pointmerge_verts merge_co must be finite".into());
    }
    let mut sorted: Vec<usize> = vert_indices.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    if sorted.len() < 2 {
        return Err("[CHECK] pointmerge_verts needs at least 2 distinct vertices".into());
    }
    for &vi in &sorted {
        if vi >= mesh.verts.len() {
            return Err(format!("[CHECK] pointmerge_verts index {vi} out of range"));
        }
    }
    let mut work = mesh.clone();
    work.verts[sorted[0]] = merge_co;
    let pairs: Vec<(usize, usize)> = sorted[1..].iter().map(|&v| (v, sorted[0])).collect();
    weld_verts(&work, &pairs, op_id)
}

/// Collapses selected edges to their midpoints (`bmesh.ops.collapse`).
pub fn collapse_edges(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let edges = sel.select(mesh);
    if edges.is_empty() {
        return Ok(mesh.clone());
    }
    let mut parent: Vec<usize> = (0..mesh.verts.len()).collect();
    fn find(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    for (a, b) in edges {
        if a < parent.len() && b < parent.len() {
            let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
            if ra != rb {
                parent[rb] = ra;
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..mesh.verts.len() {
        groups.entry(find(&mut parent, i)).or_default().push(i);
    }
    let mut work = mesh.clone();
    let mut pairs = Vec::new();
    for (root, members) in groups {
        if members.len() > 1 {
            let avg = members
                .iter()
                .fold(Vec3::ZERO, |acc, &v| acc + mesh.verts[v])
                * (1.0 / members.len() as f64);
            work.verts[root] = avg;
            for &m in &members {
                if m != root {
                    pairs.push((m, root));
                }
            }
        }
    }
    let _ = op_id;
    weld_verts(&work, &pairs, op_id)
}

/// Welds explicit `(from, into)` vertex pairs (`bmesh.ops.weld_verts`), cleaning degenerate faces
/// and keeping vertex/edge/corner layers synchronized.
pub fn weld_verts(
    mesh: &PolyMesh,
    pairs: &[(usize, usize)],
    op_id: u32,
) -> Result<PolyMesh, String> {
    let nv = mesh.verts.len();
    let mut remap: Vec<usize> = (0..nv).collect();
    for &(from, into) in pairs {
        if from >= nv || into >= nv {
            return Err(format!("[CHECK] weld_verts pair ({from}, {into}) out of range"));
        }
        remap[from] = into;
    }
    for i in 0..nv {
        let mut cur = remap[i];
        let mut guard = nv;
        while remap[cur] != cur && guard > 0 {
            cur = remap[cur];
            guard -= 1;
        }
        remap[i] = cur;
    }
    let mut out = mesh.clone();
    let layer_names: Vec<String> = mesh.uv_layers.keys().cloned().collect();
    let old_layers = std::mem::take(&mut out.uv_layers);
    let old_sharp_faces = std::mem::take(&mut out.sharp_faces);
    for lname in &layer_names {
        out.uv_layers.insert(lname.clone(), Vec::new());
    }
    let mut clean_faces = Vec::with_capacity(out.faces.len());
    for (fi, f) in mesh.faces.iter().enumerate() {
        let m = f.verts.len();
        let mut verts = SmallVec::<[usize; 4]>::new();
        let mut uvs = Vec::new();
        let mut cols = Vec::new();
        let mut cns = Vec::new();
        let has_uv = f.uvs.len() == m;
        let has_col = f.colors.len() == m;
        let has_cn = f.corner_normals.len() == m;
        for (ci, &v) in f.verts.iter().enumerate() {
            let rv = remap[v];
            if verts.last().copied() != Some(rv) {
                verts.push(rv);
                if has_uv { uvs.push(f.uvs[ci]); }
                if has_col { cols.push(f.colors[ci]); }
                if has_cn { cns.push(f.corner_normals[ci]); }
            }
        }
        if verts.len() > 1 && verts.first() == verts.last() {
            verts.pop();
            if has_uv { uvs.pop(); }
            if has_col { cols.pop(); }
            if has_cn { cns.pop(); }
        }
        if verts.len() < 3 {
            continue;
        }
        let mut nf = f.clone();
        nf.verts = verts;
        nf.op_id = op_id;
        if has_uv { nf.uvs = uvs; }
        if has_col { nf.colors = cols; }
        if has_cn { nf.corner_normals = cns; }
        let nfi = clean_faces.len();
        clean_faces.push(nf);
        if old_sharp_faces.contains(&fi) {
            out.sharp_faces.insert(nfi);
        }
        for lname in &layer_names {
            let row = old_layers
                .get(lname)
                .and_then(|l| l.get(fi))
                .cloned()
                .unwrap_or_default();
            let trimmed = if row.len() == m && row.len() >= clean_faces[nfi].verts.len() {
                row[..clean_faces[nfi].verts.len()].to_vec()
            } else {
                Vec::new()
            };
            out.uv_layers.get_mut(lname).expect("seeded").push(trimmed);
        }
    }
    out.faces = clean_faces;
    out.edge_creases = mesh
        .edge_creases
        .iter()
        .filter_map(|(&(a, b), &w)| {
            let (na, nb) = (remap[a], remap[b]);
            (na != nb).then_some((edge_key(na, nb), w))
        })
        .collect();
    out.sharp_edges = mesh
        .sharp_edges
        .iter()
        .filter_map(|&(a, b)| {
            let (na, nb) = (remap[a], remap[b]);
            (na != nb).then_some(edge_key(na, nb))
        })
        .collect();
    out.uv_seams = mesh
        .uv_seams
        .iter()
        .filter_map(|&(a, b)| {
            let (na, nb) = (remap[a], remap[b]);
            (na != nb).then_some(edge_key(na, nb))
        })
        .collect();
    out.compact_unused_verts();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::make_box;

    #[test]
    fn find_doubles_collapse_and_pointmerge_work() {
        let mut b = make_box(2.0, 2.0, 2.0, 1);
        let p0 = b.verts[0];
        let dup = b.add_vert(p0 + Vec3::new(1e-5, 0.0, 0.0));
        let doubles = find_doubles(&b, 1e-3).unwrap();
        assert_eq!(doubles, vec![(0, dup)]);

        let pm = pointmerge_verts(&b, &[0, 1], Vec3::new(0.0, -1.0, -1.0), 2).unwrap();
        assert!(pm.verts.len() < b.verts.len());

        let collapsed = collapse_edges(
            &make_box(2.0, 2.0, 2.0, 1),
            &crate::selector::EdgeSelector::Between(
                crate::selector::FaceSelector::Bottom,
                crate::selector::FaceSelector::Front,
            ),
            3,
        )
        .unwrap();
        assert_eq!(collapsed.verts.len(), 7, "collapsing shared bottom-front edge merges its endpoints (8 -> 7)");
    }
}
