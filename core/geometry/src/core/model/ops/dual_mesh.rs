//! Dual mesh construction (Blender Dual Mesh geometry node, kernel
//! parity K2-adjacent): new vertices at face centroids, new faces
//! around each original vertex. Closed-manifold input only.

use super::*;

/// Builds the dual mesh of a closed manifold `mesh` (Blender
/// `node_geo_dual_mesh`): one output vertex per input face (at its
/// centroid) and one output face per input vertex (the cycle of
/// incident face centroids). Non-closed or non-manifold input is
/// rejected with an explicit error; per-face materials are not
/// carried over (output faces use material 0).
pub fn dual_mesh(mesh: &PolyMesh, op_id: u32) -> Result<PolyMesh, String> {
    if mesh.faces.is_empty() || mesh.verts.is_empty() {
        return Err("[CHECK] dual mesh: empty mesh".into());
    }
    let nv = mesh.verts.len();
    // Closed-manifold check: every undirected edge incident to exactly 2 faces.
    let mut edge_faces: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for face in &mesh.faces {
        let m = face.verts.len();
        if m < 3 {
            return Err(format!("[CHECK] dual mesh: face with {m} corners is degenerate"));
        }
        for k in 0..m {
            let a = face.verts[k];
            let b = face.verts[(k + 1) % m];
            if a == b || a >= nv || b >= nv {
                return Err("[CHECK] dual mesh: face references an out-of-range vertex".into());
            }
            *edge_faces.entry(edge_key(a, b)).or_insert(0) += 1;
        }
    }
    for (&(a, b), &count) in &edge_faces {
        if count != 2 {
            return Err(format!(
                "[CHECK] dual mesh requires a closed manifold mesh (edge ({a}, {b}) incident to {count} faces)"
            ));
        }
    }
    // Per-vertex incident faces (fi, prev_v, next_v) for the fan walk.
    let mut v_inc: Vec<Vec<(usize, usize, usize)>> = vec![Vec::new(); nv];
    for (fi, f) in mesh.faces.iter().enumerate() {
        let m = f.verts.len();
        for i in 0..m {
            v_inc[f.verts[i]].push((fi, f.verts[(i + m - 1) % m], f.verts[(i + 1) % m]));
        }
    }
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;
    // Dual vertices at input face centroids (vertex average).
    let mut centroid_of_face: Vec<usize> = Vec::with_capacity(mesh.faces.len());
    for f in &mesh.faces {
        let c = f
            .verts
            .iter()
            .map(|&vi| mesh.verts[vi])
            .fold(Vec3::ZERO, |acc, p| acc + p)
            * (1.0 / f.verts.len().max(1) as f64);
        centroid_of_face.push(out.add_vert(c));
    }
    for vi in 0..nv {
        let inc = &v_inc[vi];
        if inc.is_empty() {
            return Err(format!("[CHECK] dual mesh: isolated vertex {vi}"));
        }
        // Walk the cyclic fan via prev->next pairing (same scheme as the
        // bevel general path); a broken cycle means a non-manifold vertex.
        let mut by_prev: HashMap<usize, (usize, usize)> = HashMap::with_capacity(inc.len());
        let mut fan_valid = true;
        for &(fi, prev_v, next_v) in inc {
            if by_prev.insert(prev_v, (fi, next_v)).is_some() {
                fan_valid = false;
                break;
            }
        }
        let mut fan_faces: Vec<usize> = Vec::with_capacity(inc.len());
        if fan_valid {
            let (mut cur_fi, mut cur_prev, mut cur_next) = inc[0];
            for _ in 0..inc.len() {
                fan_faces.push(cur_fi);
                if let Some(&(nfi, nnext)) = by_prev.get(&cur_next) {
                    cur_prev = cur_next;
                    cur_fi = nfi;
                    cur_next = nnext;
                } else {
                    fan_valid = false;
                    break;
                }
            }
            if cur_fi != inc[0].0 || cur_prev != inc[0].1 || fan_faces.len() != inc.len() {
                fan_valid = false;
            }
        }
        if !fan_valid {
            return Err(format!("[CHECK] dual mesh: vertex {vi} has a non-manifold fan"));
        }
        let mut dual_loop: Vec<usize> = fan_faces.iter().map(|&fi| centroid_of_face[fi]).collect();
        // Orient the dual face outward: its Newell normal must agree with
        // the summed incident face normals at the primal vertex.
        let mut newell = Vec3::ZERO;
        let mut ref_n = Vec3::ZERO;
        for w in 0..dual_loop.len() {
            let p = out.verts[dual_loop[w]];
            let q = out.verts[dual_loop[(w + 1) % dual_loop.len()]];
            newell += p.cross(q);
        }
        for &fi in &fan_faces {
            ref_n += mesh.face_normal(fi);
        }
        if newell.dot(ref_n) < 0.0 {
            dual_loop.reverse();
        }
        out.add_face(dual_loop, op_id, Some("dual"));
    }
    out.ensure_outward_winding();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::primitives::make_box;

    #[test]
    fn dual_mesh_of_cube_is_octahedron() {
        // Cube dual: 6 face-centroid verts at axis poles, 8 corner faces,
        // closed octahedron volume 4/3 (Blender Dual Mesh on a cube).
        let mesh = make_box(2.0, 2.0, 2.0, 1);
        let out = dual_mesh(&mesh, 1).unwrap();
        assert_eq!(out.verts.len(), 6, "one dual vert per cube face");
        assert_eq!(out.faces.len(), 8, "one dual face per cube corner");
        for p in [Vec3::new(1.0,0.0,0.0), Vec3::new(-1.0,0.0,0.0), Vec3::new(0.0,1.0,0.0), Vec3::new(0.0,-1.0,0.0), Vec3::new(0.0,0.0,1.0), Vec3::new(0.0,0.0,-1.0)] {
            assert!(out.verts.iter().any(|&v| (v - p).len() < 1e-12), "missing pole {p:?}");
        }
        let inv = crate::invariants::MeshInvariants::compute(&out);
        assert!(inv.watertight && inv.non_manifold_edges == 0, "dual must be watertight: {inv:?}");
        assert!((inv.volume.abs() - 4.0 / 3.0).abs() < 1e-9, "octahedron volume 4/3: {}", inv.volume);
    }

    #[test]
    fn dual_mesh_rejects_open_and_nonmanifold_input() {
        // Open sheet: boundary edges incident to 1 face.
        let mut sheet = PolyMesh::new();
        for &(x, y) in &[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
            sheet.add_vert(Vec3::new(x, y, 0.0));
        }
        sheet.add_face(smallvec![0, 1, 2, 3], 1, None);
        let err = dual_mesh(&sheet, 1).unwrap_err();
        assert!(err.contains("closed manifold"), "open sheet error: {err}");
        // Three sheets on one edge: incident count 3.
        let mut bad = PolyMesh::new();
        for &(x, y, z) in &[(0.0,0.0,0.0),(1.0,0.0,0.0),(1.0,1.0,0.0),(0.0,1.0,0.0),(1.0,-1.0,0.0),(0.0,-1.0,0.0),(1.0,0.0,1.0),(0.0,0.0,1.0)] {
            bad.add_vert(Vec3::new(x, y, z));
        }
        bad.add_face(smallvec![0, 1, 2, 3], 1, None);
        bad.add_face(smallvec![0, 1, 4, 5], 1, None);
        bad.add_face(smallvec![0, 1, 6, 7], 1, None);
        let err = dual_mesh(&bad, 1).unwrap_err();
        assert!(err.contains("closed manifold"), "non-manifold error: {err}");
    }
}
