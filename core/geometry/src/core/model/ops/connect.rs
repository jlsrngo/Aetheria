//! BMesh-style operators: connect (`geometry::core::model::ops::connect`, parity G39 split).

use super::*;

/// Connects vertex pairs by splitting every face that contains both endpoints
/// along the new diagonal (Blender BMesh `connect` / `connect_pair` core;
/// pairs not sharing a face are an error).
pub fn connect_verts(
    mesh: &PolyMesh,
    pairs: &[(usize, usize)],
    op_id: u32,
) -> Result<PolyMesh, String> {
    let mut out = mesh.clone();
    for &(a, b) in pairs {
        if a >= out.verts.len() || b >= out.verts.len() || a == b {
            return Err(format!("[CHECK] connect_verts pair ({a}, {b}) invalid"));
        }
        let mut connected = false;
        let mut new_faces: Vec<Face> = Vec::new();
        for face in &out.faces.clone() {
            if face.verts.contains(&a) && face.verts.contains(&b) {
                if let Some((p1, p2)) = op_split_loop(&face.verts, a, b) {
                    if let (Some(s1), Some(s2)) = (op_clean_loop(p1), op_clean_loop(p2)) {
                        let uv_map = op_uv_map(face);
                        new_faces.push(op_make_face(face, s1, op_id, &uv_map));
                        new_faces.push(op_make_face(face, s2, op_id, &uv_map));
                        connected = true;
                        continue;
                    }
                }
            }
            new_faces.push(face.clone());
        }
        if !connected {
            return Err(format!(
                "[CHECK] connect_verts pair ({a}, {b}) share no face to split"
            ));
        }
        out.faces = new_faces;
    }
    Ok(out)
}
/// Alias entry point for connecting explicit vertex pairs (Blender BMesh
/// `connect_pair`); semantics documented on [`connect_verts`].
pub fn connect_pair(
    mesh: &PolyMesh,
    pairs: &[(usize, usize)],
    op_id: u32,
) -> Result<PolyMesh, String> {
    connect_verts(mesh, pairs, op_id)
}
/// Connects concave corners within selected faces (Blender BMesh `connect_concave`):
/// splits any selected face with at least 1 concave corner into minimal convex polygons
/// (ear-clip triangulation followed by greedy convex merging), preserving corner attributes.
pub fn connect_concave(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut out = mesh.clone();
    let layer_names: Vec<String> = mesh.uv_layers.keys().cloned().collect();
    let old_layers = std::mem::take(&mut out.uv_layers);
    let old_sharp_faces = std::mem::take(&mut out.sharp_faces);
    for lname in &layer_names {
        out.uv_layers.insert(lname.clone(), Vec::new());
    }
    let mut new_faces: Vec<Face> = Vec::new();
    let mut face_sources: Vec<(usize, Vec<usize>)> = Vec::new();
    let is_convex_poly = |poly: &[usize], n_ref: Vec3| -> bool {
        let k = poly.len();
        if k < 3 {
            return false;
        }
        let mut uniq = poly.to_vec();
        uniq.sort_unstable();
        uniq.dedup();
        if uniq.len() != k {
            return false;
        }
        for i in 0..k {
            let p_prev = mesh.verts[poly[(i + k - 1) % k]];
            let p_curr = mesh.verts[poly[i]];
            let p_next = mesh.verts[poly[(i + 1) % k]];
            if (p_curr - p_prev).cross(p_next - p_curr).dot(n_ref) < -1e-7 {
                return false;
            }
        }
        true
    };
    for (fi, face) in mesh.faces.iter().enumerate() {
        let f_sharp = old_sharp_faces.contains(&fi);
        if selected.contains(&fi) && face.verts.len() > 3 && !op_concave_corners(mesh, face).is_empty() {
            let uv_map = op_uv_map(face);
            let fn_raw = mesh.face_normal(fi);
            let fn_u = if fn_raw.len_sq() > 1e-24 { fn_raw.normalized() } else { Vec3::Z };
            let tris = op_triangulate_face(mesh, face);
            let mut polys: Vec<Vec<usize>> = tris.into_iter().map(|t| t.into_iter().collect()).collect();
            // Greedy Blender `BM_face_convex_dissolve`: merge adjacent coplanar polygons whose
            // shared diagonal dissolves into a strictly convex polygon.
            loop {
                let mut best_merge: Option<(usize, usize, Vec<usize>)> = None;
                'search: for i in 0..polys.len() {
                    let pi = &polys[i];
                    for e in 0..pi.len() {
                        let (a, b) = (pi[e], pi[(e + 1) % pi.len()]);
                        for j in (i + 1)..polys.len() {
                            let pj = &polys[j];
                            let has_rev = (0..pj.len()).any(|je| pj[je] == b && pj[(je + 1) % pj.len()] == a);
                            if !has_rev {
                                continue;
                            }
                            if let Some(merged) = super::merge_face_pair(pi, pj, (a, b)) {
                                if is_convex_poly(&merged, fn_u) {
                                    best_merge = Some((i, j, merged));
                                    break 'search;
                                }
                            }
                        }
                    }
                }
                if let Some((i, j, merged)) = best_merge {
                    polys[i] = merged;
                    polys.remove(j);
                } else {
                    break;
                }
            }
            for poly in polys {
                let nfi = new_faces.len();
                let nf = op_make_face(face, SmallVec::from_vec(poly), op_id, &uv_map);
                let corners: Vec<usize> = nf
                    .verts
                    .iter()
                    .filter_map(|v| face.verts.iter().position(|fv| fv == v))
                    .collect();
                face_sources.push((fi, corners));
                new_faces.push(nf);
                if f_sharp {
                    out.sharp_faces.insert(nfi);
                }
            }
        } else {
            let nfi = new_faces.len();
            face_sources.push((fi, (0..face.verts.len()).collect()));
            new_faces.push(face.clone());
            if f_sharp {
                out.sharp_faces.insert(nfi);
            }
        }
    }
    let _ = (old_layers, layer_names);
    out.faces = new_faces;
    PolyMesh::remap_face_corner_attrs_from_sources(mesh, &mut out, &face_sources);
    Ok(out)
}
/// Splits selected non-planar faces along their sharpest dihedral diagonals until sub-faces are
/// flatter than `angle_limit_rad` (Blender `bmo_connect_nonplanar`).
pub fn connect_nonplanar(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    op_id: u32,
) -> Result<PolyMesh, String> {
    connect_nonplanar_ex(mesh, sel, 1e-4, op_id)
}

/// Angle-threshold variant of [`connect_nonplanar`] (audit A26).
pub fn connect_nonplanar_ex(
    mesh: &PolyMesh,
    sel: &FaceSelector,
    angle_limit_rad: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if !angle_limit_rad.is_finite() || angle_limit_rad < 0.0 {
        return Err("[CHECK] connect_nonplanar_ex angle_limit_rad must be finite and >= 0".into());
    }
    let selected: BTreeSet<usize> = sel.select(mesh).into_iter().collect();
    let mut out = mesh.clone();
    let layer_names: Vec<String> = mesh.uv_layers.keys().cloned().collect();
    let old_layers = std::mem::take(&mut out.uv_layers);
    let old_sharp_faces = std::mem::take(&mut out.sharp_faces);
    for lname in &layer_names {
        out.uv_layers.insert(lname.clone(), Vec::new());
    }
    let tri_nrm = |a: Vec3, b: Vec3, c: Vec3| -> Vec3 {
        let n = (b - a).cross(c - a);
        if n.len_sq() > 1e-24 { n.normalized() } else { Vec3::Z }
    };
    let poly_max_angle = |poly: &[usize]| -> Option<(usize, usize, f64)> {
        let k = poly.len();
        if k < 4 {
            return None;
        }
        let mut worst: Option<(usize, usize, f64)> = None;
        for i in 0..k {
            for j in (i + 2)..k {
                if i == 0 && j == k - 1 {
                    continue;
                }
                let mut l1 = Vec::new();
                let mut x = i;
                loop {
                    l1.push(poly[x]);
                    if x == j { break; }
                    x = (x + 1) % k;
                }
                let mut l2 = Vec::new();
                let mut y = j;
                loop {
                    l2.push(poly[y]);
                    if y == i { break; }
                    y = (y + 1) % k;
                }
                if l1.len() < 3 || l2.len() < 3 {
                    continue;
                }
                let n1 = tri_nrm(mesh.verts[l1[0]], mesh.verts[l1[1]], mesh.verts[l1[2]]);
                let n2 = tri_nrm(mesh.verts[l2[0]], mesh.verts[l2[1]], mesh.verts[l2[2]]);
                let ang = n1.dot(n2).clamp(-1.0, 1.0).acos();
                if worst.is_none_or(|(_, _, w)| ang > w) {
                    worst = Some((i, j, ang));
                }
            }
        }
        worst
    };
    let mut new_faces: Vec<Face> = Vec::new();
    let mut face_sources: Vec<(usize, Vec<usize>)> = Vec::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let f_sharp = old_sharp_faces.contains(&fi);
        if selected.contains(&fi) && face.verts.len() > 3 && !op_is_planar(mesh, face, 1e-6) {
            let uv_map = op_uv_map(face);
            let mut queue: Vec<Vec<usize>> = vec![face.verts.iter().copied().collect()];
            let mut result_polys: Vec<Vec<usize>> = Vec::new();
            while let Some(poly) = queue.pop() {
                if let Some((i, j, max_ang)) = poly_max_angle(&poly) {
                    if max_ang > angle_limit_rad {
                        let k = poly.len();
                        let mut l1 = Vec::new();
                        let mut x = i;
                        loop {
                            l1.push(poly[x]);
                            if x == j { break; }
                            x = (x + 1) % k;
                        }
                        let mut l2 = Vec::new();
                        let mut y = j;
                        loop {
                            l2.push(poly[y]);
                            if y == i { break; }
                            y = (y + 1) % k;
                        }
                        queue.push(l1);
                        queue.push(l2);
                        continue;
                    }
                }
                result_polys.push(poly);
            }
            for poly in result_polys {
                let nfi = new_faces.len();
                let nf = op_make_face(face, SmallVec::from_vec(poly), op_id, &uv_map);
                let corners: Vec<usize> = nf
                    .verts
                    .iter()
                    .filter_map(|v| face.verts.iter().position(|fv| fv == v))
                    .collect();
                face_sources.push((fi, corners));
                new_faces.push(nf);
                if f_sharp {
                    out.sharp_faces.insert(nfi);
                }
            }
        } else {
            let nfi = new_faces.len();
            face_sources.push((fi, (0..face.verts.len()).collect()));
            new_faces.push(face.clone());
            if f_sharp {
                out.sharp_faces.insert(nfi);
            }
        }
    }
    let _ = (old_layers, layer_names);
    out.faces = new_faces;
    PolyMesh::remap_face_corner_attrs_from_sources(mesh, &mut out, &face_sources);
    Ok(out)
}

/// Multi-segment cubic Hermite spline loft between two equal-length vertex loops
/// (Blender BMesh `bmo_curve_edge_loops_between_selected`, audit A26).
pub fn curve_edge_loops_spline(
    mesh: &PolyMesh,
    loop_a: &[usize],
    loop_b: &[usize],
    cuts: usize,
    smoothness: f64,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if loop_a.len() < 3 || loop_a.len() != loop_b.len() {
        return Err("[CHECK] curve_edge_loops_spline needs loops of equal length >= 3".into());
    }
    if cuts == 0 || !smoothness.is_finite() {
        return Err("[CHECK] curve_edge_loops_spline cuts must be >= 1 and smoothness finite".into());
    }
    let n = loop_a.len();
    let compute_loop_norm = |l: &[usize]| -> Vec3 {
        let mut acc = Vec3::ZERO;
        let c = l.iter().fold(Vec3::ZERO, |s, &vi| s + mesh.verts[vi]) * (1.0 / l.len() as f64);
        for i in 0..l.len() {
            let a = mesh.verts[l[i]] - c;
            let b = mesh.verts[l[(i + 1) % l.len()]] - c;
            acc += a.cross(b);
        }
        if acc.len_sq() > 1e-24 { acc.normalized() } else { Vec3::Z }
    };
    let na = compute_loop_norm(loop_a);
    let nb = compute_loop_norm(loop_b);
    let nb_aligned = if na.dot(nb) < 0.0 { -nb } else { nb };

    let mut out = mesh.clone();
    let segs = cuts + 1;
    let mut rings: Vec<Vec<usize>> = Vec::with_capacity(segs + 1);
    rings.push(loop_a.to_vec());
    for s in 1..segs {
        let t = s as f64 / segs as f64;
        let h00 = 2.0 * t * t * t - 3.0 * t * t + 1.0;
        let h10 = t * t * t - 2.0 * t * t + t;
        let h01 = -2.0 * t * t * t + 3.0 * t * t;
        let h11 = t * t * t - t * t;
        let mut ring = Vec::with_capacity(n);
        for i in 0..n {
            let p0 = mesh.verts[loop_a[i]];
            let p1 = mesh.verts[loop_b[i]];
            let span = (p1 - p0).len();
            let t0 = na * (span * smoothness);
            let t1 = nb_aligned * (span * smoothness);
            let p = p0 * h00 + t0 * h10 + p1 * h01 + t1 * h11;
            ring.push(out.add_vert(p));
        }
        rings.push(ring);
    }
    rings.push(loop_b.to_vec());
    for r in 0..segs {
        out = fill_edgeloop(&out, &rings[r], &rings[r + 1], op_id)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connect_concave_nonplanar_ex_and_spline_bridge_work() {
        // 1 concave corner L-polygon (6 verts): connect_concave splits into 2 convex quads!
        let mut lpoly = PolyMesh::new();
        for (x, y) in [(0.0, 0.0), (2.0, 0.0), (2.0, 1.0), (1.0, 1.0), (1.0, 2.0), (0.0, 2.0)] {
            lpoly.add_vert(Vec3::new(x, y, 0.0));
        }
        lpoly.add_face(smallvec![0, 1, 2, 3, 4, 5], 1, None);
        let c_out = connect_concave(&lpoly, &FaceSelector::All, 2).unwrap();
        assert_eq!(c_out.faces.len(), 2, "2 convex quads of 6-vert L-poly: {}", c_out.faces.len());
        assert!(c_out.faces.iter().all(|f| f.verts.len() == 4));

        // Non-planar quad with dihedral angle ~ 54 deg: below limit -> kept, above -> split.
        let mut np = PolyMesh::new();
        for (x, y, z) in [(0.0, 0.0, 0.0), (1.0, 0.0, 0.0), (1.0, 1.0, 1.0), (0.0, 1.0, 0.0)] {
            np.add_vert(Vec3::new(x, y, z));
        }
        np.add_face(smallvec![0, 1, 2, 3], 1, None);
        let kept = connect_nonplanar_ex(&np, &FaceSelector::All, 1.5, 3).unwrap();
        assert_eq!(kept.faces.len(), 1);
        let split = connect_nonplanar_ex(&np, &FaceSelector::All, 0.1, 3).unwrap();
        assert_eq!(split.faces.len(), 2);

        // Curve edge loops spline between two open square loops.
        let mut tubes = PolyMesh::new();
        for z in [0.0, 2.0] {
            for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                tubes.add_vert(Vec3::new(x, y, z));
            }
        }
        let bridged = curve_edge_loops_spline(&tubes, &[0, 1, 2, 3], &[4, 5, 6, 7], 3, 0.4, 4).unwrap();
        assert_eq!(bridged.faces.len(), 16, "4 sides * 4 rings = 16 quads");
    }
}
/// Connects an ordered chain of vertices with face splits along consecutive
/// pairs (Blender BMesh flow `curve_edge_loops_between_selected`: the ordered
/// vertex sequence is the curve; each consecutive pair must share a face).
pub fn curve_edge_loops_between_selected(
    mesh: &PolyMesh,
    vert_indices: &[usize],
    op_id: u32,
) -> Result<PolyMesh, String> {
    if vert_indices.len() < 2 {
        return Err("[CHECK] curve_edge_loops_between_selected needs at least 2 verts".into());
    }
    let pairs: Vec<(usize, usize)> = vert_indices.windows(2).map(|w| (w[0], w[1])).collect();
    connect_verts(mesh, &pairs, op_id)
}
/// Bridges two equal-length vertex loops with a quad strip (Blender BMesh
/// `fill_edgeloop`); the second loop is reversed when that is shorter overall.
pub fn fill_edgeloop(
    mesh: &PolyMesh,
    loop_a: &[usize],
    loop_b: &[usize],
    op_id: u32,
) -> Result<PolyMesh, String> {
    if loop_a.is_empty() || loop_a.len() != loop_b.len() {
        return Err(format!(
            "[CHECK] fill_edgeloop loops must be non-empty and equal length ({} vs {})",
            loop_a.len(),
            loop_b.len()
        ));
    }
    let mut out = mesh.clone();
    let n = loop_a.len();
    let forward: f64 = (0..n)
        .map(|i| {
            (out.verts[loop_a[i]] - out.verts[loop_b[i]])
                .len()
        })
        .sum();
    let reversed: f64 = (0..n)
        .map(|i| (out.verts[loop_a[i]] - out.verts[loop_b[n - 1 - i]]).len())
        .sum();
    let flipped = reversed < forward;
    for i in 0..n {
        let a0 = loop_a[i];
        let a1 = loop_a[(i + 1) % n];
        let b0 = if flipped { loop_b[n - 1 - i] } else { loop_b[i] };
        let b1 = if flipped {
            loop_b[n - 1 - ((i + 1) % n)]
        } else {
            loop_b[(i + 1) % n]
        };
        if let Some(loop4) = op_clean_loop(vec![a0, a1, b1, b0]) {
            out.add_face(loop4, op_id, None);
        }
    }
    Ok(out)
}
/// Creates quad faces from 4-cycles in the selected edge graph (Blender
/// BMesh `edgenet`): every pair of vertices with two distinct common
/// neighbors that are not already face-mates yields one quad.
pub fn edgenet_faces(
    mesh: &PolyMesh,
    sel: &EdgeSelector,
    op_id: u32,
) -> Result<PolyMesh, String> {
    let edges: BTreeSet<(usize, usize)> = sel.select(mesh).into_iter().collect();
    let mut adjacency: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); mesh.verts.len()];
    for &(a, b) in &edges {
        if a < adjacency.len() && b < adjacency.len() {
            adjacency[a].insert(b);
            adjacency[b].insert(a);
        }
    }
    let existing: BTreeSet<BTreeSet<usize>> = mesh
        .faces
        .iter()
        .map(|f| f.verts.iter().copied().collect())
        .collect();
    let mut out = mesh.clone();
    let mut added: BTreeSet<BTreeSet<usize>> = BTreeSet::new();
    for a in 0..mesh.verts.len() {
        for c in (a + 1)..mesh.verts.len() {
            let common: Vec<usize> = adjacency[a].intersection(&adjacency[c]).copied().collect();
            if common.len() < 2 {
                continue;
            }
            for i in 0..common.len() {
                for j in (i + 1)..common.len() {
                    // Only emit cycles whose four edges are all selected (common neighbors guarantee a-b, a-d, c-b, c-d).
                    let quad = [a, common[i], c, common[j]];
                    let key: BTreeSet<usize> = quad.iter().copied().collect();
                    if key.len() != 4 || existing.contains(&key) || !added.insert(key) {
                        continue;
                    }
                    out.add_face(smallvec![quad[0], quad[1], quad[2], quad[3]], op_id, None);
                }
            }
        }
    }
    Ok(out)
}
