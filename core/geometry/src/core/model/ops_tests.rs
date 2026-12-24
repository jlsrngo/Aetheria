use super::*;
use crate::core::model::primitives::make_box;

#[test]
fn dissolve_faces_joins_region_into_single_face() {
    let base = make_box(2.0, 2.0, 2.0, 1);
    let sel = FaceSelector::Or(Box::new(FaceSelector::Top), Box::new(FaceSelector::Front));
    let out = dissolve_faces(&base, &sel, 9).unwrap();
    assert_eq!(out.faces.len(), 5, "joined region replaces 2 faces with 1");
    assert_eq!(out.verts.len(), base.verts.len(), "join creates no new verts");
    assert!(
        out.faces.iter().any(|f| f.verts.len() == 6),
        "joined face must be a hexagon: {:?}",
        out.faces.iter().map(|f| f.verts.len()).collect::<Vec<_>>()
    );
    let inv = crate::invariants::MeshInvariants::compute(&out);
    assert_eq!(inv.non_manifold_edges, 0, "joined mesh stays manifold: {inv:?}");
    assert_eq!(inv.boundary_edges, 0, "joined mesh stays watertight: {inv:?}");
}

#[test]
fn dissolve_faces_leaves_preexisting_holes_open() {
    let mut b = make_box(2.0, 2.0, 2.0, 1);
    b.faces.retain(|f| !f.verts.iter().all(|&vi| (b.verts[vi].z - 1.0).abs() < 1e-9));
    let before = crate::invariants::MeshInvariants::compute(&b);
    assert!(before.boundary_edges > 0, "fixture must start open: {before:?}");
    let out = dissolve_faces(&b, &FaceSelector::Front, 6).unwrap();
    let inv = crate::invariants::MeshInvariants::compute(&out);
    assert!(
        inv.boundary_edges > 0,
        "AC-N2: pre-existing top hole must stay open, got {inv:?}"
    );
}

#[test]
fn flip_winding_reverses_uv_layers_and_negates_normals() {
    let mut m = make_box(2.0, 2.0, 2.0, 1);
    m.faces[0].uvs = vec![[0.0, 0.0], [0.25, 0.0], [0.25, 0.25], [0.0, 0.25]];
    let layer0: Vec<[f32; 2]> = vec![[9.0, 9.0], [8.0, 0.0], [8.0, 8.0], [0.0, 8.0]];
    m.uv_layers.insert(
        "L".to_string(),
        (0..m.faces.len()).map(|i| if i == 0 { layer0.clone() } else { vec![[0.0, 0.0]; 4] }).collect(),
    );
    m.vertex_normals = vec![Vec3::new(0.0, 0.0, 2.0); m.verts.len()];
    m.flip_winding();
    assert_eq!(m.faces[0].uvs, vec![[0.0, 0.25], [0.25, 0.25], [0.25, 0.0], [0.0, 0.0]]);
    assert_eq!(m.uv_layers["L"][0], vec![[0.0, 8.0], [8.0, 8.0], [8.0, 0.0], [9.0, 9.0]]);
    assert!(m.vertex_normals.iter().all(|n| *n == Vec3::new(0.0, 0.0, -2.0)));
}

#[test]
fn dissolve_verts_keeps_corner_and_vertex_layers_aligned() {
    let mut m = make_box(2.0, 2.0, 2.0, 1);
    let mut named: Vec<Vec<[f32; 2]>> = Vec::new();
    for (fi, f) in m.faces.iter_mut().enumerate() {
        f.uvs = (0..f.verts.len()).map(|c| [fi as f32, c as f32]).collect();
        f.colors = (0..f.verts.len()).map(|c| [c as f32, fi as f32, 0.0, 1.0]).collect();
        f.corner_normals = (0..f.verts.len())
            .map(|c| Vec3::new(c as f64, fi as f64, 0.0))
            .collect();
        named.push((0..f.verts.len()).map(|c| [100.0 + c as f32, fi as f32]).collect());
    }
    m.uv_layers.insert("UVMap".to_string(), named);
    m.vertex_normals = m
        .verts
        .iter()
        .enumerate()
        .map(|(i, _)| Vec3::new(i as f64, 0.0, 0.0))
        .collect();
    m.edge_creases.insert((0, 1), 0.75);
    let dissolved = dissolve_verts(&m, &[0], 6).unwrap();
    assert!(dissolved.verts.len() < m.verts.len());
    for f in &dissolved.faces {
        assert_eq!(f.uvs.len(), f.verts.len(), "face uvs misaligned");
        assert_eq!(f.colors.len(), f.verts.len(), "face colors misaligned");
        assert_eq!(
            f.corner_normals.len(),
            f.verts.len(),
            "face corner_normals misaligned"
        );
        for k in 0..f.verts.len() {
            assert_eq!(f.colors[k][0], f.uvs[k][1]);
            assert_eq!(f.corner_normals[k].x, f.uvs[k][1] as f64);
        }
    }
    let layers = &dissolved.uv_layers["UVMap"];
    assert_eq!(layers.len(), dissolved.faces.len(), "named uv layer misaligned");
    for (layer, f) in layers.iter().zip(&dissolved.faces) {
        assert_eq!(layer.len(), f.verts.len(), "named uv layer corners misaligned");
    }
    assert_eq!(dissolved.vertex_normals.len(), dissolved.verts.len());
    assert!(
        dissolved
            .edge_creases
            .keys()
            .all(|&(a, b)| a < b && b < dissolved.verts.len()),
        "edge crease keys not remapped: {:?}",
        dissolved.edge_creases.keys().collect::<Vec<_>>()
    );
}

#[test]
fn dissolve_verts_box_corner_joins_faces() {
    let base = make_box(2.0, 2.0, 2.0, 1);
    let out = dissolve_verts(&base, &[0], 6).unwrap();
    assert_eq!(out.verts.len(), 7, "corner vert removed");
    assert_eq!(out.faces.len(), 4, "three faces joined into one");
    assert!(
        !out.verts.contains(&Vec3::new(-1.0, -1.0, -1.0)),
        "dissolved corner position must be gone"
    );
    let inv = crate::invariants::MeshInvariants::compute(&out);
    assert!(inv.watertight && inv.non_manifold_edges == 0, "{inv:?}");
    assert!(
        out.faces.iter().any(|f| f.verts.len() == 6),
        "joined hexagon face expected"
    );
}

#[test]
fn dissolve_verts_edge_pair_collapses() {
    let mut m = PolyMesh::new();
    for v in [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(2.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(1.0, 1.0, 0.0),
        Vec3::new(2.0, 1.0, 0.0),
    ] {
        m.add_vert(v);
    }
    m.add_face(smallvec::smallvec![0, 1, 4, 3], 1, None);
    m.add_face(smallvec::smallvec![1, 2, 5, 4], 1, None);
    let out = dissolve_verts(&m, &[0], 6).unwrap();
    assert_eq!(out.verts.len(), 5, "edge-pair vert collapsed");
    assert!(!out.verts.contains(&Vec3::new(0.0, 0.0, 0.0)));
    assert!(out.faces.iter().all(|f| f.verts.len() == 3 || f.verts.len() == 4));
}

#[test]
fn op_face_normal_uses_whole_loop_newell() {
    let mut m = PolyMesh::new();
    for v in [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(2.0, 0.0, 0.0),
        Vec3::new(2.0, 0.0, 1.0),
        Vec3::new(0.0, 0.0, 1.0),
    ] {
        m.add_vert(v);
    }
    let f = m.add_face(smallvec::smallvec![0, 1, 2, 3, 4], 1, None);
    let n = op_face_normal(&m, &m.faces[f]);
    assert!(n.y.abs() > 0.999, "whole-loop normal must be +/-Y, got {n:?}");
    assert!(n.z.abs() < 1e-9, "must not fall back to +Z, got {n:?}");
}

#[test]
fn unsubdivide_selection_survives_index_shifts() {
    let mut m = PolyMesh::new();
    for i in 0..4 {
        m.add_vert(Vec3::new(i as f64, 0.0, 0.0));
    }
    for i in 0..4 {
        m.add_vert(Vec3::new(i as f64, 1.0, 0.0));
    }
    let quad_tris = [
        [0usize, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
    ];
    for (i, t) in quad_tris.iter().enumerate() {
        let fi = m.add_face(smallvec::smallvec![t[0], t[1], t[2]], 1, None);
        if i != 2 && i != 3 {
            m.faces[fi].tags.push("sel".to_string());
        }
    }
    let out = unsubdivide_faces(&m, &FaceSelector::Tag("sel".to_string()), 5).unwrap();
    assert_eq!(out.faces.len(), 4, "both selected quads must merge: {:?}", out.faces.len());
    assert_eq!(
        out.faces.iter().filter(|f| f.verts.len() == 4).count(),
        2,
        "exactly the two selected quads merged back"
    );
}

#[test]
fn beautify_selection_survives_flip_index_shifts() {
    let mut m = PolyMesh::new();
    for v in [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(4.0, 0.0, 0.0),
        Vec3::new(7.0, 0.0, 0.0),
        Vec3::new(10.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(1.0, 1.0, 0.0),
        Vec3::new(6.5, 1.0, 0.0),
        Vec3::new(9.5, 1.0, 0.0),
    ] {
        m.add_vert(v);
    }
    let tris = [
        [0usize, 1, 4],
        [1, 5, 4],
        [1, 2, 5],
        [2, 6, 5],
        [2, 3, 6],
        [3, 7, 6],
    ];
    for (i, t) in tris.iter().enumerate() {
        let fi = m.add_face(smallvec::smallvec![t[0], t[1], t[2]], 1, None);
        if i != 2 && i != 3 {
            m.faces[fi].tags.push("sel".to_string());
        }
    }
    let has_edge = |mesh: &PolyMesh, a: usize, b: usize| {
        mesh.faces.iter().any(|f| {
            let k = f.verts.len();
            (0..k).any(|i| {
                let (u, v) = (f.verts[i], f.verts[(i + 1) % k]);
                (u == a && v == b) || (u == b && v == a)
            })
        })
    };
    let out = beautify_faces_with_method(
        &m,
        &FaceSelector::Tag("sel".to_string()),
        BeautifyMethod::Area,
        5,
    )
    .unwrap();
    assert!(has_edge(&out, 0, 5), "first selected quad diagonal flipped to beauty");
    assert!(has_edge(&out, 2, 7), "last selected quad diagonal flipped despite earlier index shifts");
    assert!(has_edge(&out, 2, 5), "unselected middle quad keeps its diagonal");
    assert!(!has_edge(&out, 1, 4), "old bad diagonal of first quad gone");
}

#[test]
fn split_edges_duplicates_verts_along_selected_edges() {
    let base = make_box(2.0, 2.0, 2.0, 1);
    let out = split_edges(&base, &EdgeSelector::All, 3).unwrap();
    assert_eq!(out.verts.len(), 24, "one vert copy per face corner");
    assert_eq!(out.faces.len(), 6);
    assert!(out.faces.iter().all(|f| f.verts.len() == 4), "faces keep their loops");
    let sharp = split_edges_by_angle(&base, 30.0, 3).unwrap();
    assert_eq!(sharp.verts.len(), 24);
    let smooth = split_edges_by_angle(&base, 100.0, 3).unwrap();
    assert_eq!(smooth.verts.len(), 8);
}

#[test]
fn split_edges_preserves_vertex_layers() {
    let mut base = make_box(2.0, 2.0, 2.0, 1);
    base.vertex_normals = base
        .verts
        .iter()
        .enumerate()
        .map(|(i, _)| Vec3::new(i as f64 + 1.0, 0.0, 0.0))
        .collect();
    base.skin_vertices = base
        .verts
        .iter()
        .map(|_| crate::core::mesh::SkinVertex {
            radius: [0.4, 0.4],
            root: false,
        })
        .collect();
    let orig_normals: Vec<Vec3> = base.vertex_normals.clone();
    let out = split_edges(&base, &EdgeSelector::All, 3).unwrap();
    assert_eq!(out.vertex_normals.len(), out.verts.len());
    assert_eq!(out.skin_vertices.len(), out.verts.len());
    assert!(
        out.vertex_normals.iter().all(|n| orig_normals.contains(n)),
        "split copies inherit source vertex normals"
    );
}

#[test]
fn dissolve_edges_splices_corner_layers() {
    let mut m = PolyMesh::new();
    for v in [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(1.0, 1.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
    ] {
        m.add_vert(v);
    }
    let f0 = m.add_face(smallvec::smallvec![0, 1, 2], 1, None);
    let f1 = m.add_face(smallvec::smallvec![0, 2, 3], 1, None);
    m.faces[f0].uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]];
    m.faces[f1].uvs = vec![[0.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    m.faces[f0].corner_normals = vec![Vec3::X; 3];
    m.faces[f1].corner_normals = vec![Vec3::Y; 3];
    m.uv_layers.insert(
        "L".to_string(),
        vec![
            vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]],
            vec![[0.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        ],
    );
    let out = dissolve_edges(&m, &EdgeSelector::All, 5).unwrap();
    assert_eq!(out.faces.len(), 1, "diagonal dissolved into one quad");
    let f = &out.faces[0];
    assert_eq!(f.verts.len(), 4);
    let start = f
        .uvs
        .iter()
        .position(|uv| *uv == [0.0, 0.0])
        .expect("corner uv present");
    let rotated: Vec<[f32; 2]> = (0..f.uvs.len()).map(|i| f.uvs[(start + i) % f.uvs.len()]).collect();
    assert_eq!(rotated, vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
    assert_eq!(f.corner_normals.len(), 4);
    let layers = &out.uv_layers["L"];
    assert_eq!(layers.len(), 1);
    assert_eq!(layers[0], f.uvs);
}

#[test]
fn dissolve_edges_use_verts_collapses_straight_endpoint() {
    let mut m = PolyMesh::new();
    for v in [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(2.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(1.0, 1.0, 0.0),
        Vec3::new(2.0, 1.0, 0.0),
    ] {
        m.add_vert(v);
    }
    m.add_face(smallvec::smallvec![0, 1, 4, 3], 1, None);
    m.add_face(smallvec::smallvec![1, 2, 5, 4], 1, None);
    let opts = DissolveEdgesOptions {
        angle_threshold_deg: 180.0,
        use_verts: true,
        use_preserve_quads: false,
    };
    let out = dissolve_edges_ex(&m, &EdgeSelector::All, &opts, 5).unwrap();
    assert_eq!(out.faces.len(), 1, "merged strip is one face: {:?}", out.faces.len());
    assert_eq!(out.verts.len(), 4, "straight middle verts dissolved away");
    assert_eq!(out.faces[0].verts.len(), 4);
}

#[test]
fn spin_extrude_creates_step_face_copies() {
    let base = make_box(2.0, 2.0, 2.0, 1);
    let top: Vec<usize> = base.faces[0].verts.iter().copied().collect();
    let out = spin_verts(&base, &top, Vec3::ZERO, Vec3::Z, 45.0, 1, 0.0, 3).unwrap();
    let n0 = base.verts.len();
    assert!(
        out.faces.iter().any(|f| f.verts.iter().all(|&vi| vi >= n0)),
        "a fully-copied step face must exist (all verts new)"
    );
}

#[test]
fn spin_duplicate_mode_copies_without_walls() {
    let base = make_box(2.0, 2.0, 2.0, 1);
    let top: Vec<usize> = base.faces[0].verts.iter().copied().collect();
    let opts = SpinOptions {
        angle_deg: 90.0,
        steps: 2,
        screw_offset: 0.0,
        duplicate: true,
        merge: false,
    };
    let out = spin_verts_ex(&base, &top, Vec3::ZERO, Vec3::Z, &opts, 3).unwrap();
    assert_eq!(out.faces.len(), 6 + 2 * 5);
    let n0 = base.verts.len();
    assert!(
        out.faces[6..].iter().all(|f| f.verts.iter().all(|&vi| vi >= n0)),
        "duplicate copies are fully disjoint"
    );
}

#[test]
fn spin_merge_closes_full_turn_and_validates() {
    let base = make_box(2.0, 2.0, 2.0, 1);
    let top: Vec<usize> = base.faces[0].verts.iter().copied().collect();
    let opts = SpinOptions {
        angle_deg: 360.0,
        steps: 4,
        screw_offset: 0.0,
        duplicate: false,
        merge: true,
    };
    let out = spin_verts_ex(&base, &top, Vec3::ZERO, Vec3::Z, &opts, 3).unwrap();
    assert_eq!(out.verts.len(), base.verts.len() + 12);
    let bad = SpinOptions {
        angle_deg: 360.0,
        steps: 4,
        screw_offset: 0.5,
        duplicate: false,
        merge: true,
    };
    assert!(spin_verts_ex(&base, &top, Vec3::ZERO, Vec3::Z, &bad, 3).is_err());
    assert!(spin_verts(&base, &top, Vec3::ZERO, Vec3::Z, 90.0, 0, 0.0, 3).is_err());
    assert!(spin_verts(&base, &top, Vec3::ZERO, Vec3::Z, 90.0, 257, 0.0, 3).is_err());
}

#[test]
fn inset_region_outset_expands_selection() {
    let base = make_box(2.0, 2.0, 2.0, 1);
    let opts = InsetOptions {
        amount: 0.2,
        depth: 0.0,
        individual: false,
        even_offset: true,
        relative_offset: false,
        outset: true,
        boundary: true,
        edge_rail: false,
        interpolate: true,
    };
    let out = inset_faces_with_options(&base, &FaceSelector::Top, opts, 5).unwrap();
    assert_eq!(out.faces.len(), 10, "4 rim walls added around the top face");
    assert!(
        out.verts.iter().any(|v| v.z > 0.79 && v.z < 0.81 && v.x.abs() > 0.99),
        "rim band descends the side faces"
    );
}

#[test]
fn inset_region_boundary_false_leaves_mesh_edge_alone() {
    let mut m = PolyMesh::new();
    for v in [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(2.0, 0.0, 0.0),
        Vec3::new(2.0, 2.0, 0.0),
        Vec3::new(0.0, 2.0, 0.0),
    ] {
        m.add_vert(v);
    }
    m.add_face(smallvec::smallvec![0, 1, 2, 3], 1, None);
    let opts = InsetOptions {
        amount: 0.2,
        depth: 0.0,
        individual: false,
        even_offset: true,
        relative_offset: false,
        outset: false,
        boundary: false,
        edge_rail: false,
        interpolate: true,
    };
    let out = inset_faces_with_options(&m, &FaceSelector::All, opts, 5).unwrap();
    assert_eq!(out.faces.len(), 1);
    assert_eq!(out.verts.len(), 4);
}

#[test]
fn inset_edge_rail_slides_along_prev_edge() {
    let mut m = PolyMesh::new();
    for v in [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(2.0, 0.0, 0.0),
        Vec3::new(2.0, 2.0, 0.0),
        Vec3::new(0.0, 2.0, 0.0),
    ] {
        m.add_vert(v);
    }
    m.add_face(smallvec::smallvec![0, 1, 2, 3], 1, None);
    let opts = InsetOptions {
        amount: 0.2,
        depth: 0.0,
        individual: false,
        even_offset: true,
        relative_offset: false,
        outset: false,
        boundary: true,
        edge_rail: true,
        interpolate: true,
    };
    let out = inset_faces_with_options(&m, &FaceSelector::All, opts, 5).unwrap();
    assert!(
        out.verts
            .iter()
            .any(|v| (v.x - 0.0).abs() < 1e-9 && (v.y - 0.2).abs() < 1e-9),
        "rail corner at (0, 0.2) expected, verts: {:?}",
        out.verts
    );
}

#[test]
fn inset_no_interpolate_copies_source_uvs() {
    let mut m = PolyMesh::new();
    for v in [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(2.0, 0.0, 0.0),
        Vec3::new(2.0, 2.0, 0.0),
        Vec3::new(0.0, 2.0, 0.0),
    ] {
        m.add_vert(v);
    }
    let f = m.add_face(smallvec::smallvec![0, 1, 2, 3], 1, None);
    m.faces[f].uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let opts = InsetOptions {
        amount: 0.2,
        depth: 0.0,
        individual: false,
        even_offset: true,
        relative_offset: false,
        outset: false,
        boundary: true,
        edge_rail: false,
        interpolate: false,
    };
    let out = inset_faces_with_options(&m, &FaceSelector::All, opts, 5).unwrap();
    let inner = out
        .faces
        .iter()
        .find(|f| f.verts.len() == 4 && f.verts.iter().all(|&vi| vi >= 4))
        .expect("inner quad exists");
    assert_eq!(
        inner.uvs,
        vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        "inner corners copy source corner UVs without interpolation"
    );
}

#[test]
fn wireframe_connected_shell_box() {
    let base = make_box(2.0, 2.0, 2.0, 1);
    let out = wireframe_faces(&base, &FaceSelector::All, 0.2, 0.0, 3).unwrap();
    assert_eq!(out.verts.len(), 40, "16 outer corner pairs + 24 inner inset corners");
    assert_eq!(out.faces.len(), 48, "24 inner-to-neg + 24 inner-to-pos quads");
    let inv = crate::invariants::MeshInvariants::compute(&out);
    assert_eq!(inv.boundary_edges, 0, "{inv:?}");
    assert_eq!(inv.non_manifold_edges, 0, "{inv:?}");
}

#[test]
fn wireframe_boundary_terminal_caps() {
    let mut m = PolyMesh::new();
    for v in [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(2.0, 0.0, 0.0),
        Vec3::new(2.0, 2.0, 0.0),
        Vec3::new(0.0, 2.0, 0.0),
    ] {
        m.add_vert(v);
    }
    m.add_face(smallvec::smallvec![0, 1, 2, 3], 1, None);
    let out = wireframe_faces(&m, &FaceSelector::All, 0.2, 0.0, 3).unwrap();
    assert_eq!(out.verts.len(), 12, "8 outer corner pairs + 4 inner corners");
    assert_eq!(out.faces.len(), 12, "8 bevel quads + 4 boundary caps");
    let inv = crate::invariants::MeshInvariants::compute(&out);
    assert_eq!(inv.boundary_edges, 0, "{inv:?}");
    assert_eq!(inv.non_manifold_edges, 0, "{inv:?}");
}

#[test]
fn poke_dissolve_and_spin_work() {
    let base = make_box(2.0, 2.0, 2.0, 1);
    let poked = poke_faces(&base, &FaceSelector::All, 5).unwrap();
    assert!(poked.faces.len() > base.faces.len());
    assert!(poked.faces.iter().all(|f| f.verts.len() == 3));
    assert!(poked.verts.len() > base.verts.len());

    let dissolved = dissolve_verts(&base, &[0], 6).unwrap();
    assert!(dissolved.verts.len() < base.verts.len());
    assert!(!dissolved.faces.is_empty());
    assert!(dissolve_verts(&base, &[9999], 6).is_err());

    let pair = dissolve_verts(&base, &[0, 1], 6).unwrap();
    assert!(pair.verts.len() < base.verts.len());
    assert!(!pair.faces.is_empty());

    assert!(flatten_verts(&base, &[0], Vec3::Z, f64::NAN, 6).is_err());
    assert!(flatten_verts(&base, &[0], Vec3::new(f64::NAN, 0.0, 0.0), 0.0, 6).is_err());
    assert!(spin_verts(&base, &[0], Vec3::ZERO, Vec3::new(f64::NAN, 0.0, 0.0), 90.0, 2, 0.0, 6).is_err());

    let top_face_verts: Vec<usize> = {
        let mut v: Vec<usize> = base.faces[0].verts.iter().copied().collect();
        v.sort_unstable();
        v.dedup();
        v
    };
    let spun = spin_verts(
        &base,
        &top_face_verts,
        Vec3::ZERO,
        Vec3::Z,
        90.0,
        2,
        0.0,
        7,
    )
    .unwrap();
    assert!(spun.verts.len() > base.verts.len());
    assert!(spun.faces.len() > base.faces.len());
    assert!(spin_verts(&base, &[], Vec3::ZERO, Vec3::Z, 90.0, 2, 0.0, 7).is_err());
}
#[test]
fn poke_center_modes_match_blender_formulas() {
    let mut mesh = PolyMesh::new();
    let a = mesh.add_vert(Vec3::new(0.0, 0.0, 0.0));
    let b = mesh.add_vert(Vec3::new(3.0, 0.0, 0.0));
    let c = mesh.add_vert(Vec3::new(1.0, 1.0, 0.0));
    let d = mesh.add_vert(Vec3::new(0.0, 1.0, 0.0));
    let mut f = Face::new(smallvec::smallvec![a, b, c, d], 1, 1);
    f.uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    mesh.faces.push(f);

    let center_of = |mode, relative, offset| {
        let out =
            poke_faces_with_mode(&mesh, &FaceSelector::All, mode, relative, offset, 1).unwrap();
        out.verts[4]
    };
    let median = center_of(PokeCenterMode::Median, false, 0.0);
    assert!(
        (median.x - 1.0).abs() < 1e-12 && (median.y - 0.5).abs() < 1e-12 && median.z.abs() < 1e-12,
        "median {median:?}"
    );
    let bounds = center_of(PokeCenterMode::Bounds, false, 0.0);
    assert!(
        (bounds.x - 1.5).abs() < 1e-12 && (bounds.y - 0.5).abs() < 1e-12,
        "bounds {bounds:?}"
    );
    let weighted = center_of(PokeCenterMode::MedianWeighted, false, 0.0);
    assert!(
        (weighted.x - 1.309017).abs() < 1e-5 && (weighted.y - 0.361806).abs() < 1e-5,
        "weighted {weighted:?}"
    );
    let rel = center_of(PokeCenterMode::Median, true, 0.1);
    assert!((rel.z - 0.119941).abs() < 1e-5, "relative offset z {rel:?}");
    let abs = center_of(PokeCenterMode::Median, false, 0.2);
    assert!((abs.z - 0.2).abs() < 1e-12, "absolute offset z {abs:?}");
}

#[test]
fn dissolve_edges_faces_and_join_triangles_work() {
    use crate::core::selector::EdgeSelector;
    let base = make_box(2.0, 2.0, 2.0, 1);

    let one_edge = EdgeSelector::Vertical;
    let dissolved = dissolve_edges(&base, &one_edge, 9).unwrap();
    assert!(dissolved.faces.len() < base.faces.len(), "faces {} -> {}", base.faces.len(), dissolved.faces.len());
    assert!(dissolved.faces.iter().any(|f| f.verts.len() > 4), "merged face is a hexagon");

    let no_top = dissolve_faces(&base, &FaceSelector::Top, 9).unwrap();
    assert_eq!(no_top.faces.len(), base.faces.len(), "single-face dissolve is unchanged");
    assert_eq!(no_top.verts.len(), base.verts.len());

    let mut manual = base.clone();
    let first = manual.faces[0].clone();
    manual.faces.remove(0);
    for i in 1..first.verts.len() - 1 {
        let mut tri = first.clone();
        tri.verts = smallvec![first.verts[0], first.verts[i], first.verts[i + 1]];
        manual.faces.push(tri);
    }
    let joined = join_triangles(&manual, &EdgeSelector::All, 9).unwrap();
    assert!(joined.faces.len() < manual.faces.len(), "joined {} vs {}", joined.faces.len(), manual.faces.len());
    assert!(joined.faces.iter().any(|f| f.verts.len() == 4), "a quad is re-formed");
}

#[test]
fn dissolve_limited_matches_blender_angle_criterion() {
    use crate::core::selector::EdgeSelector;
    let grid = |pts: &[(f64, f64, f64)], faces: &[[usize; 4]]| {
        let mut mesh = crate::mesh::PolyMesh::new();
        for &(x, y, z) in pts {
            mesh.add_vert(Vec3::new(x, y, z));
        }
        for f in faces {
            mesh.faces
                .push(Face::new(smallvec![f[0], f[1], f[2], f[3]], 1, 1));
        }
        mesh
    };
    let flat = grid(
        &[
            (-1.0, -1.0, 0.0),
            (0.0, -1.0, 0.0),
            (1.0, -1.0, 0.0),
            (-1.0, 0.0, 0.0),
            (0.0, 0.0, 0.0),
            (1.0, 0.0, 0.0),
            (-1.0, 1.0, 0.0),
            (0.0, 1.0, 0.0),
            (1.0, 1.0, 0.0),
        ],
        &[[0, 1, 4, 3], [1, 2, 5, 4], [3, 4, 7, 6], [4, 5, 8, 7]],
    );
    let merged = dissolve_limited(&flat, &EdgeSelector::All, DissolveLimitedOptions::default(), 9).unwrap();
    assert_eq!(merged.faces.len(), 1, "coplanar grid dissolves to one face");
    assert_eq!(merged.faces[0].verts.len(), 4, "collinear boundary verts dissolved: {:?}", merged.faces[0].verts);
    let area = (0..4)
        .map(|i| {
            let a = merged.verts[merged.faces[0].verts[i]];
            let b = merged.verts[merged.faces[0].verts[(i + 1) % 4]];
            a.x * b.y - b.x * a.y
        })
        .sum::<f64>()
        * 0.5;
    assert!((area.abs() - 4.0).abs() < 1e-12, "area {area}");

    let cube = make_box(2.0, 2.0, 2.0, 1);
    let kept = dissolve_limited(
        &cube,
        &EdgeSelector::All,
        DissolveLimitedOptions { angle_limit_deg: 45.0, ..Default::default() },
        9,
    )
    .unwrap();
    assert_eq!(kept.faces.len(), cube.faces.len());

    let c30 = 30f64.to_radians().cos();
    let s30 = 30f64.to_radians().sin();
    let folded = grid(
        &[
            (0.0, 0.0, 0.0),
            (1.0, 0.0, 0.0),
            (1.0, 1.0, 0.0),
            (0.0, 1.0, 0.0),
            (1.0, -c30, s30),
            (0.0, -c30, s30),
        ],
        &[[0, 1, 2, 3], [1, 0, 5, 4]],
    );
    let keep = dissolve_limited(&folded, &EdgeSelector::All, DissolveLimitedOptions::default(), 9).unwrap();
    assert_eq!(keep.faces.len(), 2, "30deg > 5deg limit");
    let gone = dissolve_limited(
        &folded,
        &EdgeSelector::All,
        DissolveLimitedOptions { angle_limit_deg: 45.0, ..Default::default() },
        9,
    )
    .unwrap();
    assert_eq!(gone.faces.len(), 1, "30deg < 45deg limit");

    let mut two_mat = grid(
        &[
            (0.0, 0.0, 0.0),
            (1.0, 0.0, 0.0),
            (2.0, 0.0, 0.0),
            (0.0, 1.0, 0.0),
            (1.0, 1.0, 0.0),
            (2.0, 1.0, 0.0),
        ],
        &[[0, 1, 4, 3], [1, 2, 5, 4]],
    );
    two_mat.faces[1].mat_id = 2;
    let blocked = dissolve_limited(
        &two_mat,
        &EdgeSelector::All,
        DissolveLimitedOptions { angle_limit_deg: 45.0, delimit_material: true, delimit_uv: false },
        9,
    )
    .unwrap();
    assert_eq!(blocked.faces.len(), 2, "material delimiter");
    let open = dissolve_limited(
        &two_mat,
        &EdgeSelector::All,
        DissolveLimitedOptions { angle_limit_deg: 45.0, delimit_material: false, delimit_uv: false },
        9,
    )
    .unwrap();
    assert_eq!(open.faces.len(), 1, "delimiter disabled dissolves");

    assert!(dissolve_limited(
        &flat,
        &EdgeSelector::All,
        DissolveLimitedOptions { angle_limit_deg: f64::NAN, ..Default::default() },
        9,
    )
    .is_err());
}

#[test]
fn primitive_mesh_rejects_invalid_size_and_segments() {
    assert!(primitive_mesh("cube", f64::NAN, 8, 3).is_err());
    assert!(primitive_mesh("cube", 0.0, 8, 3).is_err());
    assert!(primitive_mesh("cube", -2.0, 8, 3).is_err());
    assert!(primitive_mesh("cube", 2.0, 0, 3).is_err());
    assert!(primitive_mesh("cube", 2.0, 8, 3).is_ok());
}

#[test]
fn cone_cap_ends_and_cap_tris_variants() {
    let open =
        crate::core::primitives::make_cone_ex(1.0, 1.0, 2.0, 8, false, false, false, 1).unwrap();
    assert_eq!(open.faces.len(), 8, "uncapped cylinder keeps side faces only");
    assert!(open.faces.iter().all(|f| f.has_tag("side")));
    let capped =
        crate::core::primitives::make_cone_ex(1.0, 1.0, 2.0, 8, true, false, false, 1).unwrap();
    assert_eq!(capped.faces.len(), 10, "n-gon caps: 8 sides + 2 caps");
    let tris =
        crate::core::primitives::make_cone_ex(1.0, 1.0, 2.0, 8, true, true, false, 1).unwrap();
    assert_eq!(tris.faces.len(), 8 + 16, "tri caps: 8 sides + 16 fan tris");
    let cap_tris: Vec<_> = tris.faces.iter().filter(|f| !f.has_tag("side")).collect();
    assert!(cap_tris.iter().all(|f| f.verts.len() == 3));
    let legacy = crate::core::primitives::make_cone(1.0, 1.0, 2.0, 8, 1);
    assert_eq!(legacy.faces.len(), 10);
    assert!(crate::core::primitives::make_cone_ex(1.0, 1.0, -2.0, 8, true, false, false, 1).is_err());
    assert!(crate::core::primitives::make_cone_ex(f64::NAN, 1.0, 2.0, 8, true, false, false, 1).is_err());
}

#[test]
fn primitive_calc_uvs_variants() {
    let bx = crate::core::primitives::make_box_ex(2.0, 2.0, 2.0, true, 1).unwrap();
    assert!(bx.faces.iter().all(|f| f.uvs.len() == f.verts.len()));
    assert!(bx
        .faces
        .iter()
        .flat_map(|f| f.uvs.iter())
        .all(|uv| uv[0] >= 0.0 && uv[0] <= 1.0 && uv[1] >= 0.0 && uv[1] <= 1.0));
    let bx_plain = crate::core::primitives::make_box_ex(2.0, 2.0, 2.0, false, 1).unwrap();
    assert!(bx_plain.faces.iter().all(|f| f.uvs.is_empty()));
    let sph = crate::core::primitives::make_sphere_ex(1.0, 8, 6, true, 1).unwrap();
    assert!(sph.faces.iter().all(|f| f.uvs.len() == f.verts.len()));
    let cone =
        crate::core::primitives::make_cone_ex(1.0, 0.5, 2.0, 8, true, false, true, 1).unwrap();
    assert!(cone.faces.iter().all(|f| f.uvs.len() == f.verts.len()));
    let tor = crate::core::primitives::make_torus_ex(1.0, 0.3, 12, 8, true, 1).unwrap();
    assert!(tor.faces.iter().all(|f| f.uvs.len() == f.verts.len()));
    let legacy = primitive_mesh("cylinder", 2.0, 8, 3).unwrap();
    assert!(legacy.faces.iter().all(|f| f.uvs.is_empty()));
    let with_uvs = primitive_mesh_ex("cylinder", 2.0, 8, true, false, true, 3).unwrap();
    assert!(with_uvs.faces.iter().all(|f| f.uvs.len() == f.verts.len()));
    let uncapped = primitive_mesh_ex("cylinder", 2.0, 8, false, false, true, 3).unwrap();
    assert_eq!(uncapped.faces.len(), 8);
}

#[test]
fn parity_g37_operators_work() {
    let base = make_box(2.0, 2.0, 2.0, 1);
    let top_face = base
        .faces
        .iter()
        .max_by(|a, b| {
            let ca = a.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + base.verts[vi]);
            let cb = b.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + base.verts[vi]);
            ca.z.partial_cmp(&cb.z).unwrap()
        })
        .unwrap()
        .clone();
    let top_verts: Vec<usize> = top_face.verts.iter().copied().collect();

    let tris = triangulate_faces(&base, &FaceSelector::All, 3).unwrap();
    assert!(tris.faces.iter().all(|f| f.verts.len() == 3));
    assert!(tris.faces.len() > base.faces.len());
    let rotated = rotate_edges(&tris, &EdgeSelector::All, 3).unwrap();
    assert_eq!(rotated.faces.len(), tris.faces.len());
    assert!(rotated.faces.iter().all(|f| f.verts.len() == 3));
    let beautified = beautify_faces(&tris, &FaceSelector::All, 3).unwrap();
    assert_eq!(beautified.faces.len(), tris.faces.len());
    let unsub = unsubdivide_faces(&tris, &FaceSelector::All, 3).unwrap();
    assert!(unsub.faces.len() < tris.faces.len(), "unsubdivide merges some tris: {} vs {}", unsub.faces.len(), tris.faces.len());
    let quads = mesh_convert(&tris, "quads", 3).unwrap();
    assert!(quads.faces.iter().any(|f| f.verts.len() == 4));
    assert!(mesh_convert(&base, "bogus", 3).is_err());

    let split = subdivide_edgering(&base, &EdgeSelector::All, 2, 3).unwrap();
    assert!(split.verts.len() > base.verts.len());
    assert!(split.faces.iter().any(|f| f.verts.len() > 4));
    let ring = subdivide_edgering(&base, &EdgeSelector::All, 3, 3).unwrap();
    assert!(ring.verts.len() > split.verts.len());

    let connected = connect_verts(&base, &[(top_verts[0], top_verts[2])], 3).unwrap();
    assert_eq!(connected.faces.len(), base.faces.len() + 1);
    assert!(connect_verts(&base, &[(0, 9999)], 3).is_err());

    let duped = dupe_faces(&base, &FaceSelector::Top, Vec3::new(0.0, 0.0, 1.0), 3).unwrap();
    assert_eq!(duped.faces.len(), base.faces.len() + 1);
    assert!(duped.verts.len() > base.verts.len());

    let created = create_geometry(
        &base,
        &[Vec3::new(3.0, 0.0, 0.0), Vec3::new(4.0, 0.0, 0.0), Vec3::new(3.0, 1.0, 0.0)],
        &[vec![0, 1, 2]],
        3,
    )
    .unwrap();
    assert_eq!(created.verts.len(), base.verts.len() + 3);
    assert!(create_geometry(&base, &[Vec3::ZERO], &[vec![0, 5, 9]], 3).is_err());

    let bottom_face = base
        .faces
        .iter()
        .min_by(|a, b| {
            let ca = a.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + base.verts[vi]);
            let cb = b.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + base.verts[vi]);
            ca.z.partial_cmp(&cb.z).unwrap()
        })
        .unwrap();
    let looped = fill_edgeloop(&base, &top_verts, &bottom_face.verts.clone(), 3).unwrap();
    assert!(looped.faces.len() > base.faces.len());
    let grid = fill_grid(&base, Vec3::new(-1.0, -1.0, 2.0), Vec3::new(2.0, 0.0, 0.0), Vec3::new(0.0, 2.0, 0.0), 2, 2, 3).unwrap();
    assert_eq!(grid.verts.len(), base.verts.len() + 9);
    assert_eq!(grid.faces.len(), base.faces.len() + 4);

    let mut perturbed = base.clone();
    let pv = top_verts[0];
    perturbed.verts[pv].z += 0.3;
    let planared = planar_faces(&perturbed, &FaceSelector::Top, 3).unwrap();
    assert!(planared.verts[pv] != perturbed.verts[pv], "planar moves the perturbed vert");
    let top_after = planared
        .faces
        .iter()
        .max_by(|a, b| {
            let ca = a.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + planared.verts[vi]);
            let cb = b.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + planared.verts[vi]);
            ca.z.partial_cmp(&cb.z).unwrap()
        })
        .unwrap()
        .clone();
    let (p0, p1, p2, p3) = (
        planared.verts[top_after.verts[0]],
        planared.verts[top_after.verts[1]],
        planared.verts[top_after.verts[2]],
        planared.verts[top_after.verts[3]],
    );
    assert!((p1 - p0).cross(p2 - p0).dot(p3 - p0).abs() < 1e-9, "top face coplanar after planar_faces");
    let flattened = flatten_verts(&base, &[pv], Vec3::Z, 0.5, 3).unwrap();
    assert!((flattened.verts[pv].z - 0.5).abs() < 1e-12);
    let circled = circularize_verts(&base, &top_verts, Vec3::ZERO, Vec3::Z, 2.0, 3).unwrap();
    for &vi in &top_verts {
        let r = (circled.verts[vi].x.powi(2) + circled.verts[vi].y.powi(2)).sqrt();
        assert!((r - 2.0).abs() < 1e-9, "circularized radius {r}");
    }

    let empty = PolyMesh::new();
    let hex = create_geometry(
        &empty,
        &[
            Vec3::new(0.0, 0.0, 0.0), Vec3::new(3.0, 0.0, 0.0), Vec3::new(3.0, 2.0, 0.0),
            Vec3::new(2.0, 2.0, 0.0), Vec3::new(2.0, 1.0, 0.0), Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(1.0, 2.0, 0.0), Vec3::new(0.0, 2.0, 0.0),
        ],
        &[vec![0, 1, 2, 3, 4, 5, 6, 7]],
        3,
    )
    .unwrap();
    let concave_done = connect_concave(&hex, &FaceSelector::All, 3).unwrap();
    assert!(concave_done.faces.len() > 1 && concave_done.faces.len() <= 3, "U-poly into <= 3 convex quads, got {}", concave_done.faces.len());
    assert!(concave_done.faces.iter().all(|f| f.verts.len() >= 3 && f.verts.len() <= 4));
    let mut warped = base.clone();
    warped.verts[top_verts[0]].z += 0.5;
    let warped_done = connect_nonplanar(&warped, &FaceSelector::Top, 3).unwrap();
    assert!(warped_done.faces.len() > base.faces.len());

    let fitted = fit_edge_loops_to_annotation(&base, &[0], &[Vec3::new(0.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0)], 3).unwrap();
    assert_eq!(fitted.verts[0].y, 0.0);
    assert_eq!(fitted.verts[0].z, 0.0);

    let all_verts: Vec<usize> = (0..base.verts.len()).collect();
    let hulled = hull_verts(&base, &all_verts, 3).unwrap();
    assert!(hulled.faces.len() > base.faces.len());

    let offsetted = offset_edgeloops(&base, &[top_verts.clone()], 0.5, 3).unwrap();
    let before_r = (base.verts[top_verts[0]].x.powi(2) + base.verts[top_verts[0]].y.powi(2)).sqrt();
    let after_r = (offsetted.verts[top_verts[0]].x.powi(2) + offsetted.verts[top_verts[0]].y.powi(2)).sqrt();
    assert!(after_r > before_r, "offset loop expands: {before_r} -> {after_r}");
    let relaxed = relax_edge_loops(&base, &[top_verts.clone()], 1, 3).unwrap();
    assert!(relaxed.verts.iter().zip(base.verts.iter()).any(|(a, b)| a != b));
    let spaced = space_edge_loops_evenly(&perturbed, &[top_verts.clone()], 3).unwrap();
    assert!(spaced.verts.iter().zip(perturbed.verts.iter()).any(|(a, b)| a != b));

    let filled_attr = fill_attribute_alpha(&base, &FaceSelector::Top, 0.5, 3).unwrap();
    let top_after = filled_attr
        .faces
        .iter()
        .max_by(|a, b| {
            let ca = a.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + filled_attr.verts[vi]);
            let cb = b.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + filled_attr.verts[vi]);
            ca.z.partial_cmp(&cb.z).unwrap()
        })
        .unwrap();
    assert!(top_after.colors.iter().all(|c| (c[3] - 0.5).abs() < 1e-7));

    for kind in ["cube", "uv_sphere", "ico_sphere", "cylinder", "cone", "torus", "plane", "circle"] {
        let p = primitive_mesh(kind, 2.0, 8, 3).unwrap();
        assert!(!p.verts.is_empty() && !p.faces.is_empty(), "primitive {kind}");
    }
    assert!(primitive_mesh("bogus", 2.0, 8, 3).is_err());

    let ico = primitive_mesh("ico_sphere", 2.0, 2, 3).unwrap();
    assert_eq!(ico.verts.len(), 42, "icosphere subdiv2 verts");
    assert_eq!(ico.faces.len(), 80, "icosphere subdiv2 faces");
    let ico_inv = crate::invariants::MeshInvariants::compute(&ico);
    assert!(ico_inv.watertight && ico_inv.non_manifold_edges == 0, "{ico_inv:?}");
    assert!(
        ico_inv.volume > 3.5 && ico_inv.volume < 4.19,
        "unit-radius icosphere polyhedron volume in (3.5, 4.19), got {}",
        ico_inv.volume
    );
    let ico3 = primitive_mesh("ico_sphere", 2.0, 3, 3).unwrap();
    assert_eq!(ico3.verts.len(), 162, "icosphere subdivisions=3 verts");

    let wired = wireframe_faces(&base, &FaceSelector::All, 0.1, 0.0, 3).unwrap();
    assert!(!wired.verts.is_empty() && wired.faces.len() > base.faces.len());

    let mut with_dup = base.clone();
    let dup_src = with_dup.verts[0];
    with_dup.verts.push(dup_src);
    let cleaned = remove_doubles(&with_dup, 0.1, 3).unwrap();
    assert_eq!(cleaned.verts.len(), base.verts.len());
    assert!(remove_doubles(&base, -1.0, 3).is_err());

    let all_verts: Vec<usize> = (0..base.verts.len()).collect();
    let smoothed = smooth_laplacian_verts(&base, &all_verts, 1.0, 1, 3).unwrap();
    assert!(smoothed.verts.iter().zip(&base.verts).any(|(a, b)| a != b));
    let single = smooth_laplacian_verts(&base, &[0], 1.0, 1, 3).unwrap();
    assert_eq!(single.verts, base.verts);

    let flipped = flip_faces(&base, &FaceSelector::Top, 3).unwrap();
    let top_flipped = flipped
        .faces
        .iter()
        .max_by(|a, b| {
            let ca = a.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + flipped.verts[vi]);
            let cb = b.verts.iter().fold(Vec3::ZERO, |acc, &vi| acc + flipped.verts[vi]);
            ca.z.partial_cmp(&cb.z).unwrap()
        })
        .unwrap();
    let mut expected: Vec<usize> = top_verts.clone();
    expected.reverse();
    assert_eq!(top_flipped.verts.iter().copied().collect::<Vec<_>>(), expected);
    let recalculated = recalc_outside_normals(&flipped, 3).unwrap();
    assert_eq!(recalculated.faces.len(), flipped.faces.len());

    let chained = curve_edge_loops_between_selected(&base, &[top_verts[0], top_verts[2]], 3).unwrap();
    assert!(chained.faces.len() > base.faces.len());
    let disjoint_pair = (0..base.verts.len())
        .flat_map(|a| (a + 1..base.verts.len()).map(move |b| (a, b)))
        .find(|&(a, b)| !base.faces.iter().any(|f| f.verts.contains(&a) && f.verts.contains(&b)))
        .expect("box has opposite corners sharing no face");
    assert!(curve_edge_loops_between_selected(&base, &[disjoint_pair.0, disjoint_pair.1], 3).is_err(), "opposite corners share no face");
    let netted = edgenet_faces(&base, &EdgeSelector::All, 3).unwrap();
    assert!(netted.faces.len() >= base.faces.len());
    let first_edge = crate::core::attributes::mesh_edge_list(&base)[0];
    let walked = edge_loop_from_edge(&base, first_edge);
    assert!(walked.len() >= 3, "edge loop walk: {walked:?}");
}

#[test]
fn join_triangles_delimited_respects_material_uv_and_priority() {
    let mut m = PolyMesh::new();
    for &(x, y) in &[(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (0.0, 1.0), (1.0, 1.0), (2.0, 1.0)] {
        m.add_vert(Vec3::new(x, y, 0.0));
    }
    let mut f0 = Face::new(smallvec![0, 1, 4], 1, 0);
    f0.uvs = vec![[0.0, 0.0], [0.5, 0.0], [0.5, 1.0]];
    let mut f1 = Face::new(smallvec![0, 4, 3], 1, 0);
    f1.uvs = vec![[0.0, 0.0], [0.5, 1.0], [0.0, 1.0]];
    let mut f2 = Face::new(smallvec![1, 2, 4], 1, 1);
    f2.mat_id = 1;
    f2.uvs = vec![[0.8, 0.0], [1.0, 0.0], [0.8, 1.0]];
    let mut f3 = Face::new(smallvec![2, 5, 4], 1, 1);
    f3.mat_id = 1;
    f3.uvs = vec![[1.0, 0.0], [1.0, 1.0], [0.8, 1.0]];
    m.faces.extend([f0, f1, f2, f3]);

    let joined = join_triangles_delimited(
        &m,
        &EdgeSelector::All,
        0.7,
        0.7,
        JoinDelimit {
            material: true,
            uv: true,
            sharp: true,
            seam: true,
        },
        9,
    )
    .unwrap();
    assert_eq!(joined.faces.len(), 2);
    assert!(joined.faces.iter().all(|f| f.verts.len() == 4));
    assert_eq!(joined.faces[0].mat_id, 0);
    assert_eq!(joined.faces[1].mat_id, 1);
    assert_eq!(joined.faces[0].uvs.len(), 4);

    let mut p = PolyMesh::new();
    p.add_vert(Vec3::new(0.0, 0.0, 0.0));
    p.add_vert(Vec3::new(1.0, 0.0, 0.0));
    p.add_vert(Vec3::new(1.0, 1.0, 0.0));
    p.add_vert(Vec3::new(0.0, 1.0, 0.0));
    p.add_vert(Vec3::new(2.0, 0.5, 0.8));
    p.faces.push(Face::new(smallvec![0, 1, 3], 1, 0));
    p.faces.push(Face::new(smallvec![1, 2, 3], 1, 0));
    p.faces.push(Face::new(smallvec![1, 4, 2], 1, 0));
    let prioritized = join_triangles_delimited(
        &p,
        &EdgeSelector::All,
        1.2,
        1.2,
        JoinDelimit::default(),
        10,
    )
    .unwrap();
    assert_eq!(prioritized.faces.len(), 2);
    assert!(prioritized.faces.iter().any(|f| f.verts.len() == 4 && !f.verts.contains(&4)));
}
