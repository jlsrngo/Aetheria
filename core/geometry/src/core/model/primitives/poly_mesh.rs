use crate::invariants::MeshInvariants;
use crate::math::Vec3;
use crate::mesh::PolyMesh;
use smallvec::SmallVec;
use std::collections::{HashMap, HashSet, VecDeque};

pub fn make_poly_mesh(
    verts: &[Vec3],
    faces: &[Vec<usize>],
    creases: &[(usize, usize, f32)],
    auto_orient: bool,
    op_id: u32,
) -> Result<PolyMesh, String> {
    if verts.is_empty() {
        return Err("[CHECK] poly_mesh requires at least 3 vertices".into());
    }
    if verts.iter().any(|v| !v.is_finite()) {
        return Err("[CHECK] poly_mesh vertices must be finite".into());
    }
    if faces.is_empty() {
        return Err("[CHECK] poly_mesh requires at least 1 face".into());
    }
    let mut mesh = PolyMesh::new();
    for &v in verts {
        mesh.add_vert(v);
    }
    let n_verts = verts.len();
    for (fi, face) in faces.iter().enumerate() {
        if face.len() < 3 {
            return Err(format!(
                "[CHECK] poly_mesh face {fi} must have at least 3 vertices (got {})",
                face.len()
            ));
        }
        let mut seen = HashSet::with_capacity(face.len());
        let mut indices: SmallVec<[usize; 4]> = SmallVec::with_capacity(face.len());
        for &idx in face {
            if idx >= n_verts {
                return Err(format!(
                    "[CHECK] poly_mesh face {fi} vertex index {idx} out of range (0..{n_verts})"
                ));
            }
            if !seen.insert(idx) {
                return Err(format!(
                    "[CHECK] poly_mesh face {fi} contains duplicate vertex index {idx}"
                ));
            }
            indices.push(idx);
        }
        mesh.add_face(indices, op_id, Some("poly_mesh"));
    }
    for (ci, &(a, b, w)) in creases.iter().enumerate() {
        if a >= n_verts || b >= n_verts {
            return Err(format!(
                "[CHECK] poly_mesh crease {ci} indices ({a}, {b}) out of range (0..{n_verts})"
            ));
        }
        if a == b {
            return Err(format!(
                "[CHECK] poly_mesh crease {ci} requires two distinct vertex indices"
            ));
        }
        if !w.is_finite() {
            return Err(format!(
                "[CHECK] poly_mesh crease {ci} weight must be finite"
            ));
        }
        mesh.set_edge_crease(a, b, w.clamp(0.0, 1.0));
    }
    if auto_orient {
        let inv = MeshInvariants::compute(&mesh);
        if inv.non_manifold_edges == 0 {
            let mut adj: HashMap<(usize, usize), Vec<(usize, bool)>> = HashMap::new();
            for (fi, f) in mesh.faces.iter().enumerate() {
                let k = f.verts.len();
                for ci in 0..k {
                    let a = f.verts[ci];
                    let b = f.verts[(ci + 1) % k];
                    let key = if a < b { (a, b) } else { (b, a) };
                    adj.entry(key).or_default().push((fi, a < b));
                }
            }
            let nf = mesh.faces.len();
            let mut visited = vec![false; nf];
            let mut flip = vec![false; nf];
            let mut queue = VecDeque::new();
            for start in 0..nf {
                if visited[start] {
                    continue;
                }
                visited[start] = true;
                queue.push_back(start);
                while let Some(fi) = queue.pop_front() {
                    let k = mesh.faces[fi].verts.len();
                    for ci in 0..k {
                        let a = mesh.faces[fi].verts[ci];
                        let b = mesh.faces[fi].verts[(ci + 1) % k];
                        let key = if a < b { (a, b) } else { (b, a) };
                        let dir_fi = (a < b) ^ flip[fi];
                        if let Some(inc) = adj.get(&key) {
                            for &(nb, nb_asc) in inc {
                                if nb == fi || visited[nb] {
                                    continue;
                                }
                                visited[nb] = true;
                                flip[nb] = dir_fi == nb_asc;
                                queue.push_back(nb);
                            }
                        }
                    }
                }
            }
            for (fi, do_flip) in flip.into_iter().enumerate() {
                if do_flip {
                    mesh.faces[fi].verts.reverse();
                }
            }
            if inv.boundary_edges == 0 {
                mesh.ensure_outward_winding();
            }
        }
    }
    Ok(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::ops::{try_subsurf_with_options, SubsurfOptions, SubsurfType};

    fn cube_cage(invert: bool) -> (Vec<Vec3>, Vec<Vec<usize>>) {
        let verts = vec![
            Vec3::new(-1.0, -1.0, -1.0),
            Vec3::new(1.0, -1.0, -1.0),
            Vec3::new(1.0, 1.0, -1.0),
            Vec3::new(-1.0, 1.0, -1.0),
            Vec3::new(-1.0, -1.0, 1.0),
            Vec3::new(1.0, -1.0, 1.0),
            Vec3::new(1.0, 1.0, 1.0),
            Vec3::new(-1.0, 1.0, 1.0),
        ];
        let mut faces = vec![
            vec![0, 3, 2, 1],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ];
        if invert {
            for f in &mut faces {
                f.reverse();
            }
        }
        (verts, faces)
    }

    #[test]
    fn poly_mesh_auto_orients_and_preserves_creases_through_subsurf() {
        let (verts, faces) = cube_cage(true);
        let creases = vec![(0, 1, 1.0), (1, 2, 1.0), (2, 3, 1.0), (3, 0, 1.0)];
        let cage = make_poly_mesh(&verts, &faces, &creases, true, 1).expect("build cage");
        assert!(cage.signed_volume() > 0.0);
        let inv = MeshInvariants::compute(&cage);
        assert!(inv.watertight && inv.non_manifold_edges == 0);
        let opts = SubsurfOptions {
            subdivision_type: SubsurfType::CatmullClark,
            levels: 2,
            use_creases: true,
            ..SubsurfOptions::default()
        };
        let sub = try_subsurf_with_options(&cage, &opts, 2).expect("subsurf creased cage");
        let sinv = MeshInvariants::compute(&sub);
        assert!(sinv.watertight && sinv.non_manifold_edges == 0);
        let bottom_z = sub.verts.iter().map(|v| v.z).fold(f64::INFINITY, f64::min);
        let top_z = sub.verts.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
        assert!((bottom_z + 1.0).abs() < 0.05, "creased base stays flat: {bottom_z}");
        assert!(top_z < 0.90, "uncreased top rounds down: {top_z}");
    }

    #[test]
    fn poly_mesh_rejects_invalid_inputs() {
        let (verts, faces) = cube_cage(false);
        assert!(make_poly_mesh(&[], &faces, &[], true, 1).is_err());
        assert!(make_poly_mesh(&verts, &[], &[], true, 1).is_err());
        assert!(make_poly_mesh(&verts, &[vec![0, 1]], &[], true, 1).is_err());
        assert!(make_poly_mesh(&verts, &[vec![0, 1, 99]], &[], true, 1).is_err());
        assert!(make_poly_mesh(&verts, &[vec![0, 0, 1]], &[], true, 1).is_err());
        assert!(make_poly_mesh(&verts, &faces, &[(0, 99, 1.0)], true, 1).is_err());
        assert!(make_poly_mesh(&verts, &faces, &[(0, 0, 1.0)], true, 1).is_err());
        let mut bad_verts = verts;
        bad_verts[0].x = f64::NAN;
        assert!(make_poly_mesh(&bad_verts, &faces, &[], true, 1).is_err());
    }
}
