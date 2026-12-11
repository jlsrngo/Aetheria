//! Face-set data & workflow ops (`geometry::core::shaping::deform::face_sets`,
//! kernel parity §6): connected face components as stable per-face set ids
//! (the data form behind the FaceSets sculpt mode), extraction of a set to
//! its own mesh, and per-vertex sculpt masks restricting deformation to or
//! away from a set (compatible with `SculptParams::mask`).

use super::*;
use std::collections::{BTreeMap, BTreeSet};

/// Face adjacency via shared undirected edges: face index -> neighbor faces.
fn face_adjacency(mesh: &PolyMesh) -> Vec<Vec<usize>> {
    let mut edge_faces: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        let m = face.verts.len();
        for i in 0..m {
            let (a, b) = (face.verts[i], face.verts[(i + 1) % m]);
            if a != b {
                let key = if a < b { (a, b) } else { (b, a) };
                edge_faces.entry(key).or_default().push(fi);
            }
        }
    }
    let mut adjacency = vec![Vec::new(); mesh.faces.len()];
    for neighbors in edge_faces.values() {
        for &a in neighbors {
            for &b in neighbors {
                if a != b {
                    adjacency[a].push(b);
                }
            }
        }
    }
    adjacency
}

/// Connected component (shared-edge connectivity) containing `seed_face`,
/// as sorted face indices.
pub fn connected_face_component(mesh: &PolyMesh, seed_face: usize) -> Vec<usize> {
    if seed_face >= mesh.faces.len() || mesh.faces.is_empty() {
        return Vec::new();
    }
    let adjacency = face_adjacency(mesh);
    let mut visited = BTreeSet::new();
    let mut stack = vec![seed_face];
    visited.insert(seed_face);
    while let Some(fi) = stack.pop() {
        for &nb in &adjacency[fi] {
            if visited.insert(nb) {
                stack.push(nb);
            }
        }
    }
    visited.into_iter().collect()
}

/// Stable face-set id per face: connected components numbered in order of
/// first face appearance (`0, 1, 2, …`). Empty mesh yields an empty vec.
pub fn face_set_ids(mesh: &PolyMesh) -> Vec<u32> {
    let mut ids = vec![u32::MAX; mesh.faces.len()];
    let adjacency = face_adjacency(mesh);
    let mut next_id = 0u32;
    for seed in 0..mesh.faces.len() {
        if ids[seed] != u32::MAX {
            continue;
        }
        let mut stack = vec![seed];
        ids[seed] = next_id;
        while let Some(fi) = stack.pop() {
            for &nb in &adjacency[fi] {
                if ids[nb] == u32::MAX {
                    ids[nb] = next_id;
                    stack.push(nb);
                }
            }
        }
        next_id += 1;
    }
    ids
}

/// Extracts the faces belonging to the given face-set ids (from
/// [`face_set_ids`]) into a new mesh: only referenced vertices are kept, in
/// original order; face data (tags, material, lineage, UVs, colors,
/// analytic surface refs) is preserved.
pub fn extract_face_sets(mesh: &PolyMesh, set_ids: &[u32]) -> Result<PolyMesh, String> {
    if mesh.faces.is_empty() {
        return Err("[CHECK] extract_face_sets: mesh has no faces".into());
    }
    if set_ids.is_empty() {
        return Err("[CHECK] extract_face_sets: no face sets selected".into());
    }
    let assignment = face_set_ids(mesh);
    let n_sets = assignment.iter().max().map(|m| *m + 1).unwrap_or(0);
    for &id in set_ids {
        if id >= n_sets {
            return Err(format!(
                "[CHECK] extract_face_sets: face set id {id} out of range (mesh has {n_sets} sets)"
            ));
        }
    }
    let wanted: BTreeSet<u32> = set_ids.iter().copied().collect();
    let mut remap = vec![usize::MAX; mesh.verts.len()];
    let mut out = PolyMesh::new();
    out.materials = mesh.materials.clone();
    out.surfaces = mesh.surfaces.clone();
    out.smooth_angle_deg = mesh.smooth_angle_deg;
    out.weighted_normals = mesh.weighted_normals;
    for (fi, face) in mesh.faces.iter().enumerate() {
        if !wanted.contains(&assignment[fi]) {
            continue;
        }
        let mut nf = face.clone();
        for v in nf.verts.iter_mut() {
            if remap[*v] == usize::MAX {
                remap[*v] = out.verts.len();
                out.verts.push(mesh.verts[*v]);
            }
            *v = remap[*v];
        }
        out.faces.push(nf);
    }
    if out.faces.is_empty() {
        return Err("[CHECK] extract_face_sets: selection produced no faces".into());
    }
    Ok(out)
}

/// Per-vertex sculpt mask (1.0 = protected, cf. `SculptParams::mask`)
/// restricting sculpting relative to one face set: with `sculpt_inside`,
/// vertices touching the set stay sculptable (mask 0) and all others are
/// protected; without it, vertices touching the set are protected.
/// Boundary vertices shared with neighboring sets count as touching.
pub fn face_set_sculpt_mask(
    mesh: &PolyMesh,
    assignment: &[u32],
    target_set: u32,
    sculpt_inside: bool,
) -> Result<Vec<f32>, String> {
    if assignment.len() != mesh.faces.len() {
        return Err(format!(
            "[CHECK] face_set_sculpt_mask: assignment has {} entries but mesh has {} faces",
            assignment.len(),
            mesh.faces.len()
        ));
    }
    if !assignment.contains(&target_set) {
        return Err(format!(
            "[CHECK] face_set_sculpt_mask: face set {target_set} not present in assignment"
        ));
    }
    let mut touches = vec![false; mesh.verts.len()];
    for (fi, face) in mesh.faces.iter().enumerate() {
        if assignment[fi] == target_set {
            for &v in &face.verts {
                if v < touches.len() {
                    touches[v] = true;
                }
            }
        }
    }
    Ok(touches
        .iter()
        .map(|&t| {
            if sculpt_inside {
                if t { 0.0 } else { 1.0 }
            } else if t {
                1.0
            } else {
                0.0
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::primitives::make_box;

    fn two_boxes_mesh() -> PolyMesh {
        // Two disjoint boxes merged vertex-wise (independent components).
        let a = make_box(2.0, 2.0, 2.0, 1);
        let offset = a.verts.len();
        let mut b = make_box(2.0, 2.0, 2.0, 1);
        for v in &mut b.verts {
            v.x += 5.0;
        }
        let mut mesh = a;
        mesh.verts.extend_from_slice(&b.verts);
        for fc in &b.faces {
            let mut nf = fc.clone();
            for v in nf.verts.iter_mut() {
                *v += offset;
            }
            mesh.faces.push(nf);
        }
        mesh
    }

    #[test]
    fn face_set_ids_and_extraction() {
        let mesh = two_boxes_mesh();
        let ids = face_set_ids(&mesh);
        assert_eq!(ids.len(), mesh.faces.len());
        let first_set = ids[0];
        // Each box is one connected set; the two sets differ.
        assert!(ids[..6].iter().all(|&id| id == first_set));
        assert!(ids[6..].iter().all(|&id| id != first_set));
        assert_eq!(ids[6], first_set + 1);

        let extracted = extract_face_sets(&mesh, &[first_set]).unwrap();
        assert_eq!(extracted.faces.len(), 6);
        assert_eq!(extracted.verts.len(), 8);
        // Extracted geometry sits at the original (unshifted) box location.
        assert!(extracted.verts.contains(&Vec3::new(-1.0, -1.0, -1.0)));
        assert!(extracted.verts.contains(&Vec3::new(1.0, 1.0, 1.0)));
        assert!(!extracted.verts.contains(&Vec3::new(6.0, 1.0, 1.0)));

        // Errors are [CHECK]-prefixed.
        assert!(extract_face_sets(&mesh, &[]).unwrap_err().contains("[CHECK]"));
        assert!(extract_face_sets(&mesh, &[99]).unwrap_err().contains("[CHECK]"));
        assert!(extract_face_sets(&PolyMesh::new(), &[0]).is_err());
    }

    #[test]
    fn connected_component_and_sculpt_mask() {
        let mesh = two_boxes_mesh();
        let comp = connected_face_component(&mesh, 0);
        assert_eq!(comp, vec![0, 1, 2, 3, 4, 5]);
        assert!(connected_face_component(&mesh, usize::MAX).is_empty());

        let ids = face_set_ids(&mesh);
        let inside = face_set_sculpt_mask(&mesh, &ids, ids[0], true).unwrap();
        // Sculpt inside set 0: its 8 verts sculptable (0), the other box protected (1).
        assert_eq!(&inside[..8], &[0.0; 8]);
        assert_eq!(&inside[8..], &[1.0; 8]);
        let outside = face_set_sculpt_mask(&mesh, &ids, ids[0], false).unwrap();
        assert_eq!(&outside[..8], &[1.0; 8]);
        assert_eq!(&outside[8..], &[0.0; 8]);

        assert!(face_set_sculpt_mask(&mesh, &ids[..3], ids[0], true).is_err());
        assert!(face_set_sculpt_mask(&mesh, &ids, 99, true).is_err());

        // The mask plugs into the existing sculpt restriction machinery:
        // sculpting with it (target = second box's set, sculpt inside)
        // displaces only that box's verts.
        let mask = face_set_sculpt_mask(&mesh, &ids, ids[6], true).unwrap();
        let params = SculptParams {
            mask: Some(&mask),
            ..Default::default()
        };
        let base = mesh.clone();
        let out = crate::core::shaping::deform::deform_sculpt_ex(
            &mesh,
            SculptMode::Grab,
            Vec3::new(2.5, 0.0, 0.0), // near the second box
            10.0,
            1.0,
            Vec3::new(0.0, 1.0, 0.0),
            0,
            params,
            1,
        )
        .unwrap();
        for i in 0..8 {
            assert_eq!(out.verts[i], base.verts[i], "protected vert {i} moved");
        }
        assert!(
            out.verts[8..].iter().zip(&base.verts[8..]).any(|(a, b)| a != b),
            "sculptable box must deform"
        );
    }
}
