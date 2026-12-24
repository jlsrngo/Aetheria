use super::*;

#[test]
fn stored_split_normals_win_and_flip_negates() {
    let mut m = PolyMesh::new();
    for v in [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(1.0, 1.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
    ] {
        m.add_vert(v);
    }
    m.smooth_angle_deg = None;
    let f = m.add_face(smallvec::smallvec![0, 1, 2, 3], 1, None);
    m.faces[f].corner_normals = vec![Vec3::Y; 4];
    let cn = m.compute_corner_normals();
    assert!(
        cn[f].iter().all(|n| (*n - Vec3::Y).len() < 1e-12),
        "stored split normals must win: {:?}",
        cn[f]
    );
    m.flip_winding();
    assert_eq!(m.faces[f].verts.as_slice(), &[3, 2, 1, 0]);
    assert!(
        m.faces[f].corner_normals.iter().all(|n| (*n + Vec3::Y).len() < 1e-12),
        "flip must negate split normals: {:?}",
        m.faces[f].corner_normals
    );
    let cn2 = m.compute_corner_normals();
    assert!(cn2[f].iter().all(|n| (*n + Vec3::Y).len() < 1e-12));
}

#[test]
fn triangulated_preserves_all_layers() {
    let mut m = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
    let mut named: Vec<Vec<[f32; 2]>> = Vec::new();
    for (fi, f) in m.faces.iter_mut().enumerate() {
        f.uvs = (0..f.verts.len()).map(|c| [fi as f32, c as f32]).collect();
        f.colors = (0..f.verts.len()).map(|c| [c as f32, fi as f32, 0.0, 1.0]).collect();
        f.corner_normals = (0..f.verts.len())
            .map(|c| Vec3::new(c as f64, fi as f64, 0.0))
            .collect();
        named.push((0..f.verts.len()).map(|c| [50.0 + c as f32, fi as f32]).collect());
    }
    m.uv_layers.insert("UVMap".to_string(), named);
    m.active_uv_layer = Some("UVMap".to_string());
    m.vertex_normals = m
        .verts
        .iter()
        .enumerate()
        .map(|(i, _)| Vec3::new(i as f64, 0.0, 0.0))
        .collect();
    m.skin_vertices = m
        .verts
        .iter()
        .map(|_| SkinVertex {
            radius: [0.4, 0.4],
            root: false,
        })
        .collect();
    m.edge_creases.insert((0, 1), 0.5);
    let out = m.triangulated();
    assert_eq!(out.verts.len(), m.verts.len());
    assert!(out.faces.iter().all(|f| f.verts.len() == 3));
    assert_eq!(out.vertex_normals.len(), out.verts.len());
    assert_eq!(out.skin_vertices.len(), out.verts.len());
    assert_eq!(out.edge_creases.get(&(0, 1)), Some(&0.5));
    assert_eq!(out.active_uv_layer.as_deref(), Some("UVMap"));
    for f in &out.faces {
        assert_eq!(f.uvs.len(), 3);
        assert_eq!(f.colors.len(), 3);
        assert_eq!(f.corner_normals.len(), 3, "corner_normals dropped by triangulated()");
    }
    let layers = out
        .uv_layers
        .get("UVMap")
        .expect("named layer dropped by triangulated()");
    assert_eq!(layers.len(), out.faces.len());
    assert!(layers.iter().all(|l| l.len() == 3));
}

#[test]
fn compact_unused_verts_remaps_vertex_layers_and_creases() {
    let mut m = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
    let n0 = m.verts.len();
    m.vertex_normals = m
        .verts
        .iter()
        .enumerate()
        .map(|(i, _)| Vec3::new(i as f64, 0.0, 0.0))
        .collect();
    m.skin_vertices = m
        .verts
        .iter()
        .map(|_| SkinVertex {
            radius: [0.4, 0.4],
            root: false,
        })
        .collect();
    m.edge_creases.insert((0, 1), 0.5);
    let orphan = m.add_vert(Vec3::new(9.0, 9.0, 9.0));
    m.vertex_normals.push(Vec3::new(999.0, 0.0, 0.0));
    m.skin_vertices.push(SkinVertex {
        radius: [9.0, 9.0],
        root: true,
    });
    m.edge_creases.insert((0, orphan), 0.7);
    m.compact_unused_verts();
    assert_eq!(m.verts.len(), n0);
    assert_eq!(m.vertex_normals.len(), n0);
    assert_eq!(m.skin_vertices.len(), n0);
    for (i, n) in m.vertex_normals.iter().enumerate() {
        assert_eq!(n.x, i as f64, "vertex {i} normal not remapped");
    }
    assert!(m.skin_vertices.iter().all(|s| s.radius == [0.4, 0.4]));
    assert_eq!(m.edge_creases.get(&(0, 1)), Some(&0.5));
    assert!(
        m.edge_creases
            .keys()
            .all(|&(a, b)| a < b && b < m.verts.len()),
        "crease keys not remapped: {:?}",
        m.edge_creases.keys().collect::<Vec<_>>()
    );
}

#[test]
fn ensure_outward_winding_flips_each_component_independently() {
    let mut a = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
    let mut b = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
    for v in &mut b.verts {
        v.x += 5.0;
    }
    for f in &mut b.faces {
        f.verts.reverse();
    }
    a.append_mesh(&b);
    assert!(
        a.signed_volume().abs() < 1e-9,
        "precondition: +8 and -8 cancel, got {}",
        a.signed_volume()
    );
    let flipped = a.ensure_outward_winding();
    assert!(flipped, "negative component must flip");
    assert!(
        (a.signed_volume() - 16.0).abs() < 1e-6,
        "both islands outward after fix, volume {}",
        a.signed_volume()
    );
    assert!(!a.ensure_outward_winding());
    assert!((a.signed_volume() - 16.0).abs() < 1e-6);
}

#[test]
fn ensure_outward_winding_negates_only_flipped_component_vertex_normals() {
    let mut a = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
    let mut b = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
    for v in &mut b.verts {
        v.x += 5.0;
    }
    for f in &mut b.faces {
        f.verts.reverse();
    }
    let na = a.verts.len();
    a.append_mesh(&b);
    a.vertex_normals = a
        .verts
        .iter()
        .enumerate()
        .map(|(i, _)| Vec3::new(i as f64 + 1.0, 0.0, 0.0))
        .collect();
    assert!(a.ensure_outward_winding());
    for (i, n) in a.vertex_normals.iter().enumerate() {
        if i < na {
            assert_eq!(n.x, i as f64 + 1.0, "outward island vert {i} must keep its normal");
        } else {
            assert_eq!(n.x, -(i as f64 + 1.0), "flipped island vert {i} must negate");
        }
    }
}

#[test]
fn sharp_edges_split_corner_normals() {
    let mut m = PolyMesh::new();
    m.smooth_angle_deg = Some(180.0);
    for v in [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(1.0, 1.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(2.0, 0.0, 1.0),
        Vec3::new(2.0, 1.0, 1.0),
    ] {
        m.add_vert(v);
    }
    m.faces.push(Face::new(smallvec::smallvec![0, 1, 2, 3], 1, 1));
    m.faces.push(Face::new(smallvec::smallvec![1, 4, 5, 2], 1, 1));
    let smooth = m.compute_corner_normals();
    let c_smooth = smooth[0][1];
    assert!(c_smooth.z < 0.99, "unmarked shared edge smooths: {c_smooth:?}");
    m.mark_sharp_edges(&[(1, 2)]);
    let sharp = m.compute_corner_normals();
    let c0 = sharp[0][1];
    assert!(
        (c0 - Vec3::new(0.0, 0.0, 1.0)).len() < 1e-9,
        "sharp edge keeps face0 normal: {c0:?}"
    );
    let c1 = sharp[1][0];
    let fn1 = m.face_normal(1).normalized();
    assert!(
        (c1 - fn1).len() < 1e-9,
        "sharp edge keeps face1 normal: {c1:?} vs {fn1:?}"
    );
}

#[test]
fn weighted_normals_keep_sharp_splits_at_sharp_hinge() {
    let mut m = PolyMesh::new();
    for v in [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 1.0),
        Vec3::new(0.0, 0.0, 1.0),
        Vec3::new(1.0, 1.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
    ] {
        m.add_vert(v);
    }
    m.smooth_angle_deg = Some(35.0);
    let fa = m.add_face(smallvec::smallvec![0, 1, 2, 3], 1, None);
    let fb = m.add_face(smallvec::smallvec![1, 0, 5, 4], 1, None);
    let na = m.face_normal(fa);
    let nb = m.face_normal(fb);
    assert!(na.dot(nb).abs() < 0.01, "hinge faces must be perpendicular");
    let blended = m.compute_weighted_corner_normals(WeightedNormalMode::Face, 1.0, 0.01);
    let sharp =
        m.compute_weighted_corner_normals_ex(WeightedNormalMode::Face, 1.0, 0.01, true, None, false);
    assert_eq!(blended[0], blended[4], "per-vertex broadcast without keep_sharp");
    assert_ne!(sharp[0], sharp[4], "keep_sharp must split hinge corners");
    assert!(sharp[0].dot(na).abs() > 0.999, "face A corner keeps its face normal");
    assert!(sharp[4].dot(nb).abs() > 0.999, "face B corner keeps its face normal");

    m.smooth_angle_deg = None;
    let smooth_unmarked =
        m.compute_weighted_corner_normals_ex(WeightedNormalMode::Face, 1.0, 0.01, true, None, false);
    assert_eq!(smooth_unmarked[0], smooth_unmarked[4], "unmarked hinge stays smooth when smooth_angle_deg is None");
    m.mark_sharp_edges(&[(0, 1)]);
    let marked_sharp =
        m.compute_weighted_corner_normals_ex(WeightedNormalMode::Face, 1.0, 0.01, true, None, false);
    assert_ne!(marked_sharp[0], marked_sharp[4], "explicit sharp edge still splits corner spaces");
}

#[test]
fn weighted_normals_vertex_group_gates_accumulation() {
    let mut m = PolyMesh::new();
    for v in [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(4.0, 0.0, 0.0),
        Vec3::new(4.0, 4.0, 0.0),
        Vec3::new(0.0, 4.0, 0.0),
        Vec3::new(0.0, 0.0, 1.0),
        Vec3::new(0.0, 1.0, 1.0),
    ] {
        m.add_vert(v);
    }
    m.smooth_angle_deg = Some(35.0);
    m.add_face(smallvec::smallvec![0, 1, 2, 3], 1, None);
    m.add_face(smallvec::smallvec![0, 4, 5], 1, None);
    let weights = [0.0f64, 1.0, 1.0, 1.0, 1.0, 1.0];
    let plain =
        m.compute_weighted_corner_normals_ex(WeightedNormalMode::Face, 1.0, 0.01, false, None, false);
    assert_eq!(plain[0], plain[4], "ungated vert 0 broadcasts one blended normal");
    let gated = m.compute_weighted_corner_normals_ex(
        WeightedNormalMode::Face,
        1.0,
        0.01,
        false,
        Some(&weights),
        false,
    );
    assert_ne!(gated[0], gated[4], "gated-out vert 0 must not blend across faces");
    let inverted = m.compute_weighted_corner_normals_ex(
        WeightedNormalMode::Face,
        1.0,
        0.01,
        false,
        Some(&weights),
        true,
    );
    assert_eq!(inverted[0], inverted[4], "inverted gate includes vert 0 again");
}

#[test]
fn sharp_faces_match_blender_corner_normals_and_survive_triangulation() {
    let mut m = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
    m.smooth_angle_deg = Some(180.0);
    let top_fi = m
        .faces
        .iter()
        .enumerate()
        .max_by(|(a, _), (b, _)| m.face_normal(*a).z.total_cmp(&m.face_normal(*b).z))
        .map(|(i, _)| i)
        .unwrap();
    m.mark_sharp_faces(&[top_fi]);
    let cn = m.compute_corner_normals();
    let top_n = m.face_normal(top_fi).normalized();
    for n in &cn[top_fi] {
        assert!((*n - top_n).len() < 1e-9, "sharp face keeps its own flat normal");
    }
    let adj_fi = m
        .faces
        .iter()
        .enumerate()
        .find(|(fi, f)| {
            *fi != top_fi
                && f.verts.iter().filter(|v| m.faces[top_fi].verts.contains(v)).count() == 2
        })
        .map(|(i, _)| i)
        .unwrap();
    let shared_corner = m.faces[adj_fi]
        .verts
        .iter()
        .position(|v| m.faces[top_fi].verts.contains(v))
        .unwrap();
    assert!(
        cn[adj_fi][shared_corner].z.abs() < 1e-6,
        "neighbor at shared sharp_face vertex must not tilt toward top_fi: {:?}",
        cn[adj_fi][shared_corner]
    );
    let tri = m.triangulated();
    assert_eq!(tri.sharp_faces.len(), 2, "triangulated sharp quad yields 2 sharp tris");
}

#[test]
fn append_mesh_preserves_layers_loose_edges_masks_and_named_attrs() {
    use crate::core::model::attributes::{AttributeDomain, AttributeStorage, NamedAttribute};
    let mut a = crate::core::primitives::make_box(1.0, 1.0, 1.0, 1);
    a.sculpt_mask = vec![0.25; a.verts.len()];
    a.mark_uv_seams(&[(0, 1)]);
    a.set_vertex_crease(0, 0.5);
    a.mark_sharp_faces(&[0]);
    a.set_named_attribute(NamedAttribute::new(
        "weight",
        AttributeDomain::Point,
        AttributeStorage::Float(vec![1.5; a.verts.len()]),
    ))
    .unwrap();
    let mut b = crate::core::primitives::make_box(1.0, 1.0, 1.0, 2);
    b.translate(Vec3::new(3.0, 0.0, 0.0));
    let bv = b.add_vert(Vec3::new(5.0, 0.0, 0.0));
    b.add_loose_edge(0, bv);
    b.sculpt_mask = vec![0.75; b.verts.len()];
    b.mark_sharp_faces(&[0]);
    b.set_named_attribute(NamedAttribute::new(
        "weight",
        AttributeDomain::Point,
        AttributeStorage::Float(vec![2.5; b.verts.len()]),
    ))
    .unwrap();
    a.append_mesh(&b);
    assert_eq!(a.sculpt_mask.len(), a.verts.len());
    assert_eq!(a.loose_edges.len(), 1);
    assert_eq!(a.sharp_faces.len(), 2);
    assert_eq!(a.uv_seams.len(), 1);
    assert!((a.vertex_crease(0) - 0.5).abs() < 1e-6);
    let attr = a.named_attributes.get("weight").unwrap();
    assert_eq!(attr.storage.len(), a.verts.len());
    a.compact_unused_verts();
    assert_eq!(a.loose_edges.len(), 1, "loose edge endpoint survives compaction");
}
