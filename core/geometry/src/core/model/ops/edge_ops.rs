//! BMesh-style operators: edge_ops (`geometry::core::model::ops::edge_ops`, parity G39 split).

use super::*;

/// Splits selected edges at their midpoints, inserting the new vertex into
/// every incident face (Blender BMesh `split_edges`).
pub fn split_edges(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    op_id: u32,
) -> Result<PolyMesh, String> {
    subdivide_edgering(mesh, sel, 2, op_id)
}
/// Subdivides selected edges into `cuts` segments (Blender BMesh
/// `subdivide_edgering`): intermediate points are inserted into incident
/// faces in edge order.
pub fn subdivide_edgering(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    cuts: usize,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let cuts = cuts.clamp(1, 64);
    let selected: BTreeSet<(usize, usize)> = sel.select(mesh).into_iter().collect();
    if cuts <= 1 || selected.is_empty() {
        return Ok(mesh.clone());
    }
    let mut out = mesh.clone();
    // chain[edge] = intermediate vert indices between edge.0 -> edge.1 in order.
    let mut chain: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for &(a, b) in &selected {
        if a >= mesh.verts.len() || b >= mesh.verts.len() {
            continue;
        }
        let mut mids: Vec<usize> = Vec::new();
        for i in 1..cuts {
            let t = i as f64 / cuts as f64;
            let p = mesh.verts[a] + (mesh.verts[b] - mesh.verts[a]) * t;
            mids.push(out.verts.len());
            out.verts.push(p);
        }
        chain.insert((a, b), mids);
    }
    let mut new_faces: Vec<Face> = Vec::new();
    for face in &mesh.faces {
        let uv_map = op_uv_map(face);
        let m = face.verts.len();
        let mut loop_verts: Vec<usize> = Vec::new();
        let mut changed = false;
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            loop_verts.push(a);
            let key = if a < b { (a, b) } else { (b, a) };
            if let Some(mids) = chain.get(&key) {
                changed = true;
                if a == key.0 {
                    loop_verts.extend(mids.iter().copied());
                } else {
                    loop_verts.extend(mids.iter().rev().copied());
                }
            }
        }
        if changed {
            if let Some(clean) = op_clean_loop(loop_verts) {
                new_faces.push(op_make_face(face, clean, op_id, &uv_map));
            }
        } else {
            new_faces.push(face.clone());
        }
    }
    out.faces = new_faces;
    Ok(out)
}
/// Rotates (flips) selected interior edges to the other diagonal of their quad
/// (Blender BMesh `rotate_edges`).
pub fn rotate_edges(mesh: &PolyMesh, sel: &EdgeSelector, op_id: u32) -> Result<PolyMesh, String> {
    let targets = sel.select(mesh);
    let mut out = mesh.clone();
    for edge in targets {
        op_try_flip_edge(&mut out, edge, op_id);
    }
    Ok(out)
}
/// Flips selected interior edges when the flip improves triangle quality
/// (opposite-angle sum > 180°, the Delaunay criterion; Blender `beautify`).
pub fn beautify_faces(mesh: &PolyMesh, sel: &FaceSelector, op_id: u32) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut out = mesh.clone();
    for _pass in 0..10 {
        let mut flipped_any = false;
        let edges: Vec<(usize, usize)> = crate::core::attributes::mesh_edge_list(&out);
        for edge in edges {
            let map = edge_face_map(&out);
            let Some(faces) = map.get(&edge) else { continue };
            if faces.len() != 2 || !faces.iter().all(|f| selected.contains(f)) {
                continue;
            }
            let (f1, f2) = (faces[0], faces[1]);
            if out.faces[f1].verts.len() != 3 || out.faces[f2].verts.len() != 3 {
                continue;
            }
            let opp = |fi: usize, skip: (usize, usize)| {
                out.faces[fi]
                    .verts
                    .iter()
                    .copied()
                    .find(|v| *v != skip.0 && *v != skip.1)
            };
            let (Some(c), Some(d)) = (opp(f1, edge), opp(f2, edge)) else {
                continue;
            };
            let angle_at = |p: Vec3, a: Vec3, b: Vec3| {
                let u = (a - p).normalized();
                let v = (b - p).normalized();
                if u.len() <= 1e-15 || v.len() <= 1e-15 {
                    0.0
                } else {
                    u.dot(v).clamp(-1.0, 1.0).acos()
                }
            };
            let sum = angle_at(out.verts[c], out.verts[edge.0], out.verts[edge.1])
                + angle_at(out.verts[d], out.verts[edge.0], out.verts[edge.1]);
            if sum > PI && op_try_flip_edge(&mut out, edge, op_id) {
                flipped_any = true;
            }
        }
        if !flipped_any {
            break;
        }
    }
    Ok(out)
}
/// Beams the edges of selected faces into a wireframe shell
/// (Blender BMesh `wireframe`, selector-scoped).
pub fn wireframe_faces(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    thickness: f64,
    offset: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !(thickness > 0.0 && thickness.is_finite()) || !offset.is_finite() {
        return Err("[CHECK] wireframe_faces thickness must be positive/finite and offset finite".into());
    }
    use crate::core::model::primitives::make_box;
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut edge_set: BTreeSet<(usize, usize)> = BTreeSet::new();
    for &fi in &selected {
        let face = &mesh.faces[fi];
        let m = face.verts.len();
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            if a != b {
                edge_set.insert(if a < b { (a, b) } else { (b, a) });
            }
        }
    }
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    for &(a, b) in &edge_set {
        let pa = mesh.verts[a];
        let pb = mesh.verts[b];
        let dir = pb - pa;
        let len = dir.len();
        if len <= 1e-12 {
            continue;
        }
        let diru = dir * (1.0 / len);
        let reference = if diru.z.abs() > 0.9 { Vec3::X } else { Vec3::Z };
        let u = diru.cross(reference).normalized();
        let v = diru.cross(u);
        let center = (pa + pb) * 0.5;
        let mut beam = make_box(len, thickness, thickness, op_id);
        for vert in beam.verts.iter_mut() {
            *vert = center + diru * vert.x + u * vert.y + v * vert.z
                + Vec3::new(0.0, 0.0, offset * thickness * 0.5);
        }
        out.append_mesh(&beam);
    }
    Ok(out)
}
/// Walks the edge loop containing `start_edge` (shared utility core for
/// loop-based operators; Blender BMesh `utils` loop extraction equivalent).
pub fn edge_loop_from_edge(mesh: &PolyMesh, start_edge: (usize, usize)) -> Vec<usize> {
    let adjacency = op_adjacency(mesh);
    // Boundary-aware walk: prefer neighbors that keep a single-face boundary
    // chain when available, else any unvisited neighbor (deterministic order).
    let mut edge_faces: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for face in &mesh.faces {
        let m = face.verts.len();
        for i in 0..m {
            let a = face.verts[i];
            let b = face.verts[(i + 1) % m];
            let key = if a < b { (a, b) } else { (b, a) };
            *edge_faces.entry(key).or_insert(0) += 1;
        }
    }
    let key = if start_edge.0 < start_edge.1 {
        start_edge
    } else {
        (start_edge.1, start_edge.0)
    };
    if !edge_faces.contains_key(&key) {
        return Vec::new();
    }
    let mut loop_verts: Vec<usize> = vec![key.0, key.1];
    // Extend forward from key.1.
    let mut current = key.1;
    loop {
        let next = adjacency[current]
            .iter()
            .copied()
            .filter(|&n| !loop_verts.contains(&n))
            .find(|&n| {
                let k = if current < n { (current, n) } else { (n, current) };
                edge_faces.get(&k).copied().unwrap_or(0) == 1
            })
            .or_else(|| {
                adjacency[current]
                    .iter()
                    .copied()
                    .find(|&n| !loop_verts.contains(&n))
            });
            match next {
                Some(n) if !(loop_verts.len() > 2 && n == loop_verts[0]) => {
                    loop_verts.push(n);
                    current = n;
                }
                _ => break,
            }
        if loop_verts.len() > mesh.verts.len() + 2 {
            break;
        }
    }
    loop_verts
}
