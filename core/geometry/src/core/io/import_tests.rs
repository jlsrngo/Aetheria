use super::*;

#[test]
fn abc_xform_sample_offsets_imported_points() {
    let mesh = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
    let mut xf = [0.0f64; 16];
    xf[0] = 1.0;
    xf[5] = 1.0;
    xf[10] = 1.0;
    xf[15] = 1.0;
    xf[12] = 10.0;
    let sample = crate::core::io::alembic::AlembicObjectSample {
        name: "box",
        xform_frames: vec![xf],
        mesh_frames: vec![&mesh],
    };
    let bytes = crate::core::io::alembic::write_alembic_ogawa_bytes(
        &[sample],
        crate::core::io::alembic::AlembicExportOptions::default(),
    )
    .unwrap();
    let back = import_mesh_bytes_with_options(&bytes, "abc", &ImportOptions::default()).unwrap();
    let bb = back.aabb();
    assert!(
        (bb.min.x - 9.0).abs() < 1e-6 && (bb.max.x - 11.0).abs() < 1e-6,
        "xform +10 x must shift box to [9, 11], got min={} max={}",
        bb.min.x,
        bb.max.x
    );
}

#[test]
fn obj_import_stores_vertex_normals() {
    let obj = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvn 0 0 2\nf 1//1 2//1 3//1 4//1\n";
    let m = read_obj_bytes_with_limits(obj.as_bytes(), 1024 * 1024, 1000).unwrap();
    assert_eq!(m.vertex_normals.len(), m.verts.len());
    assert!(
        m.vertex_normals.iter().all(|n| (n.len() - 1.0).abs() < 1e-12 && n.y < -0.999 && n.z.abs() < 1e-12),
        "normalized stored normals expected: {:?}",
        m.vertex_normals
    );
}

#[test]
fn obj_split_normals_survive_roundtrip_per_corner() {
    let obj = "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 1 1 0\nvn 0 0 1\nvn 0 1 0\nf 1//1 2//1 3//1\nf 2//2 4//2 3//2\n";
    let m = read_obj_bytes_with_limits(obj.as_bytes(), 1024 * 1024, 1000).unwrap();
    assert_eq!(m.faces.len(), 2);
    assert!(
        m.faces[0]
            .corner_normals
            .iter()
            .all(|n| (n.y + 1.0).abs() < 1e-9 && n.x.abs() < 1e-9 && n.z.abs() < 1e-9),
        "face0 split normals: {:?}",
        m.faces[0].corner_normals
    );
    assert!(
        m.faces[1]
            .corner_normals
            .iter()
            .all(|n| (n.z - 1.0).abs() < 1e-9 && n.x.abs() < 1e-9 && n.y.abs() < 1e-9),
        "face1 split normals: {:?}",
        m.faces[1].corner_normals
    );
    let bytes = crate::core::io::export::write_obj_bytes(&m).unwrap();
    let m2 = read_obj_bytes_with_limits(&bytes, 1024 * 1024, 1000).unwrap();
    assert_eq!(m2.faces.len(), 2);
    assert!(
        m2.faces[0]
            .corner_normals
            .iter()
            .all(|n| (n.y + 1.0).abs() < 1e-5),
        "roundtrip face0 split normals: {:?}",
        m2.faces[0].corner_normals
    );
    assert!(
        m2.faces[1]
            .corner_normals
            .iter()
            .all(|n| (n.z - 1.0).abs() < 1e-5),
        "roundtrip face1 split normals: {:?}",
        m2.faces[1].corner_normals
    );
}

#[test]
fn obj_axes_convert_to_blender_zup_on_import_and_export() {
    let obj = "v 3 7 -5\nv 4 7 -5\nv 4 8 -5\nv 3 8 -5\nf 1 2 3 4\n";
    let m = read_obj_bytes_with_limits(obj.as_bytes(), 1024 * 1024, 1000).unwrap();
    assert!(
        m.verts.iter().any(|v| (v.x - 3.0).abs() < 1e-12 && (v.y - 5.0).abs() < 1e-12 && (v.z - 7.0).abs() < 1e-12),
        "OBJ (3,7,-5) must land at engine (3,5,7): {:?}",
        m.verts
    );
    let bytes = crate::core::io::export::write_obj_bytes(&m).unwrap();
    let text = String::from_utf8(bytes).unwrap();
    assert!(
        text.contains("v 3.000000 7.000000 -5.000000"),
        "export must emit Blender-default OBJ axes, got:\n{text}"
    );
}

#[test]
fn abc_blender_fixture_imports_mesh_uvs_and_averaged_normals() {
    let bytes = include_bytes!("test_fixtures/blender_cube.abc");
    let m = import_mesh_bytes_with_options(bytes, "abc", &ImportOptions::default()).unwrap();
    assert_eq!(m.verts.len(), 8, "cube verts");
    assert_eq!(m.faces.len(), 6, "cube faces");
    let inv = crate::invariants::MeshInvariants::compute(&m);
    assert!(inv.watertight && inv.non_manifold_edges == 0, "{inv:?}");
    assert!((inv.volume - 8.0).abs() < 1e-4, "cube volume 8, got {}", inv.volume);
    assert!(
        m.faces.iter().all(|f| f.uvs.len() == f.verts.len()),
        "every face must carry per-corner UVs"
    );
    assert!(
        m.faces.iter().all(|f| f.corner_normals.len() == f.verts.len()),
        "F6: every face must carry per-corner split normals"
    );
    assert_eq!(m.vertex_normals.len(), 8, "averaged per-vertex normals");
    assert!(
        m.vertex_normals.iter().all(|n| (n.len() - 1.0).abs() < 1e-3),
        "unit averaged normals: {:?}",
        m.vertex_normals
    );
}

#[test]
fn abc_sample_index_selects_point_sample() {
    let m0 = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
    let mut m1 = m0.clone();
    for v in &mut m1.verts {
        v.x *= 3.0;
    }
    let sample = crate::core::io::alembic::AlembicObjectSample {
        name: "box",
        xform_frames: vec![],
        mesh_frames: vec![&m0, &m1],
    };
    let bytes = crate::core::io::alembic::write_alembic_ogawa_bytes(
        &[sample],
        crate::core::io::alembic::AlembicExportOptions::default(),
    )
    .unwrap();
    let back0 = import_mesh_bytes_with_options(&bytes, "abc", &ImportOptions::default()).unwrap();
    assert!((back0.aabb().size().x - 2.0).abs() < 1e-6, "sample 0 span {}", back0.aabb().size().x);
    let opts1 = ImportOptions {
        sample_index: 1,
        ..ImportOptions::default()
    };
    let back1 = import_mesh_bytes_with_options(&bytes, "abc", &opts1).unwrap();
    assert!((back1.aabb().size().x - 6.0).abs() < 1e-6, "sample 1 span {}", back1.aabb().size().x);
    assert_eq!(back1.vertex_normals.len(), back1.verts.len(), "stored normals follow the selected sample");
}

#[test]
fn glb_roundtrip_preserves_uvs_and_normals() {
    let mut m = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
    for f in &mut m.faces {
        f.uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    }
    let bytes = crate::core::export::export_mesh_bytes(&m, "glb").unwrap();
    let back = read_glb_bytes(&bytes).unwrap();
    assert!(
        back.faces.iter().all(|f| f.uvs.len() == f.verts.len()),
        "F5: GLB roundtrip must preserve per-corner UVs"
    );
    assert_eq!(back.vertex_normals.len(), back.verts.len(), "F5: GLB NORMAL must be stored per-vertex");
    assert!(
        back.vertex_normals.iter().all(|n| n.len_sq() < 1e-12 || ((n.len() - 1.0).abs() < 1e-4)),
        "stored GLB normals must be unit length: {:?}",
        back.vertex_normals
    );
    assert!(
        back.faces
            .iter()
            .all(|f| f.corner_normals.len() == f.verts.len()),
        "F6: GLB roundtrip must preserve per-corner normals"
    );
}

#[test]
fn glb_roundtrip_preserves_second_uv_layer_as_texcoord_1() {
    let mut m = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
    for f in &mut m.faces {
        f.uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    }
    m.uv_layers.insert(
        "LightMap".to_string(),
        m.faces
            .iter()
            .map(|f| f.uvs.iter().map(|uv| [1.0 - uv[0], uv[1]]).collect())
            .collect(),
    );
    let bytes = crate::core::export::export_mesh_bytes(&m, "glb").unwrap();
    let back = read_glb_bytes(&bytes).unwrap();
    assert!(
        back.faces.iter().all(|f| f.uvs.len() == f.verts.len()),
        "TEXCOORD_0 survives"
    );
    let layer = back
        .uv_layers
        .get("UVMap.1")
        .expect("second layer imported as UVMap.1");
    assert_eq!(layer.len(), back.faces.len());
    assert!(layer.iter().all(|row| row.len() == 3));
    for (fi, f) in back.faces.iter().enumerate() {
        for ci in 0..f.verts.len() {
            assert!(
                ((f.uvs[ci][0] + layer[fi][ci][0]) - 1.0).abs() < 1e-6,
                "layer uv complements active uv at face {fi} corner {ci}"
            );
            assert!((f.uvs[ci][1] - layer[fi][ci][1]).abs() < 1e-6);
        }
    }
}

#[test]
fn stl_import_preserves_facet_normals_per_corner() {
    fn tri_bytes(normal: [f32; 3], pts: [[f32; 3]; 3]) -> Vec<u8> {
        let mut v = Vec::new();
        for c in normal {
            v.extend_from_slice(&c.to_le_bytes());
        }
        for p in pts {
            for c in p {
                v.extend_from_slice(&c.to_le_bytes());
            }
        }
        v.extend_from_slice(&0u16.to_le_bytes());
        v
    }
    let mut bytes = vec![0u8; 80];
    bytes.extend_from_slice(&2u32.to_le_bytes());
    bytes.extend(tri_bytes(
        [1.0, 0.0, 0.0],
        [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
    ));
    bytes.extend(tri_bytes(
        [0.0, 0.0, 0.0],
        [[0.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]],
    ));
    let m = read_stl_bytes(&bytes).unwrap();
    assert_eq!(m.faces.len(), 2);
    assert_eq!(m.faces[0].corner_normals.len(), 3);
    assert!(
        m.faces[0]
            .corner_normals
            .iter()
            .all(|n| (n.x - 1.0).abs() < 1e-12 && n.y.abs() < 1e-12 && n.z.abs() < 1e-12),
        "{:?}",
        m.faces[0].corner_normals
    );
    assert!(
        m.faces[1].corner_normals.is_empty(),
        "zero facet normal means absent: {:?}",
        m.faces[1].corner_normals
    );

    let ascii = "solid t\n facet normal 0 2 0\n  outer loop\n   vertex 0 0 0\n   vertex 1 0 0\n   vertex 0 1 0\n  endloop\n endfacet\nendsolid t\n";
    let m2 = read_stl_bytes(ascii.as_bytes()).unwrap();
    assert_eq!(m2.faces.len(), 1);
    assert_eq!(m2.faces[0].corner_normals.len(), 3);
    assert!(
        m2.faces[0]
            .corner_normals
            .iter()
            .all(|n| (n.y - 1.0).abs() < 1e-12),
        "{:?}",
        m2.faces[0].corner_normals
    );
}

#[test]
fn obj_import_preserves_split_normals_and_marks_sharp_edges() {
    let obj = "\
v 0 0 0
v 1 0 0
v 1 1 0
v 0 1 0
v 0 0 1
v 0 1 1
vn 0 0 1
vn 1 0 0
f 1//1 2//1 3//1 4//1
f 1//2 4//2 6//2 5//2
";
    let m = import_mesh_bytes(obj.as_bytes(), "obj").unwrap();
    assert_eq!(m.faces.len(), 2);
    assert!(m.faces[0].corner_normals.iter().all(|n| (n.y + 1.0).abs() < 1e-6));
    assert!(m.faces[1].corner_normals.iter().all(|n| (n.x - 1.0).abs() < 1e-6));
    assert!(!m.sharp_edges.is_empty(), "E16: split-normal crease must populate sharp_edges");
    assert!(
        m.vertex_normals.is_empty() || m.vertex_normals.iter().any(|n| n.len_sq() < 1e-12),
        "E18: shared sharp corners must not synthesize diagonal averaged vertex_normals"
    );
}

#[test]
fn f4_import_preserves_inward_winding_unless_fix_winding_enabled() {
    let mut flipped = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
    flipped.flip_winding();
    assert!(flipped.signed_volume() < -7.9);
    let obj = crate::core::io::export::write_obj_bytes(&flipped).unwrap();

    let kept = import_mesh_bytes_with_options(&obj, "obj", &ImportOptions::default()).unwrap();
    assert!(
        kept.signed_volume() < -7.9,
        "F4: default import must preserve intentional inward winding, got {}",
        kept.signed_volume()
    );

    let fixed = import_mesh_bytes_with_options(
        &obj,
        "obj",
        &ImportOptions {
            fix_winding: true,
            ..ImportOptions::default()
        },
    )
    .unwrap();
    assert!(
        fixed.signed_volume() > 7.9,
        "F4: fix_winding=true flips closed negative-volume shell outward, got {}",
        fixed.signed_volume()
    );
}

#[test]
fn f5_f20_f21_f22_glb_roundtrips_tangent_joints_morph_color_layers_and_custom_attrs() {
    use crate::core::model::attributes::{AttributeDomain, AttributeStorage, NamedAttribute};
    let mut m = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
    let nv = m.verts.len();
    m.set_named_attribute(NamedAttribute::new(
        "tangent",
        AttributeDomain::Point,
        AttributeStorage::Quaternion(vec![[-1.0, 1.0, 0.0, 0.0]; nv]),
    ))
    .unwrap();
    m.set_named_attribute(NamedAttribute::new(
        "gltf_joints_0",
        AttributeDomain::Point,
        AttributeStorage::Quaternion(vec![[1.0, 2.0, 0.0, 0.0]; nv]),
    ))
    .unwrap();
    m.set_named_attribute(NamedAttribute::new(
        "gltf_weights_0",
        AttributeDomain::Point,
        AttributeStorage::Quaternion(vec![[0.75, 0.25, 0.0, 0.0]; nv]),
    ))
    .unwrap();
    m.set_named_attribute(NamedAttribute::new(
        "morph_target_0",
        AttributeDomain::Point,
        AttributeStorage::Float3(vec![Vec3::new(0.0, 0.0, 0.5); nv]),
    ))
    .unwrap();
    m.set_named_attribute(NamedAttribute::new(
        "heat",
        AttributeDomain::Point,
        AttributeStorage::Float((0..nv).map(|i| i as f64 * 0.1).collect()),
    ))
    .unwrap();
    for f in &mut m.faces {
        f.colors = vec![[1.0, 0.2, 0.2, 1.0]; f.verts.len()];
    }
    m.color_layers.insert(
        "MaskCol".into(),
        m.faces
            .iter()
            .map(|f| vec![[0.1, 0.8, 0.3, 1.0]; f.verts.len()])
            .collect(),
    );

    let glb = crate::core::io::export::export_mesh_bytes(&m, "glb").unwrap();
    let back = import_mesh_bytes(&glb, "glb").unwrap();
    assert!(back.named_attributes.get("tangent").is_some(), "F5: TANGENT imported");
    assert!(back.named_attributes.get("gltf_joints_0").is_some(), "F5: JOINTS_0 imported");
    assert!(back.named_attributes.get("gltf_weights_0").is_some(), "F5: WEIGHTS_0 imported");
    assert!(back.named_attributes.get("morph_target_0").is_some(), "F5: morph target imported");
    assert!(back.named_attributes.get("_heat").is_some(), "F21: custom scalar attribute roundtripped");
    assert!(!back.color_layers.is_empty(), "F22: extra COLOR_1 color_layer preserved");
}

#[test]
fn f14_f23_f24_obj_mtl_stl_ascii_3mf_and_open_step_roundtrip() {
    let mut cube = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
    cube.materials.push(Material {
        name: "copper".into(),
        color: [0.85, 0.45, 0.25, 0.9],
        metallic: 0.92,
        roughness: 0.22,
        ..Material::default()
    });
    let (obj_b, mtl_opt) = crate::core::io::export::write_obj_with_mtl_bytes(&cube).unwrap();
    let mtl_b = mtl_opt.expect("companion mtl");
    let obj_txt = std::str::from_utf8(&obj_b).unwrap();
    assert!(obj_txt.contains("mtllib model.mtl"));
    let obj_re = read_obj_with_mtl_bytes(&obj_b, Some(&mtl_b), MAX_IMPORT_BYTES, MAX_IMPORT_FACES).unwrap();
    assert_eq!(obj_re.materials[0].name, "copper");
    assert!((obj_re.materials[0].color[0] - 0.85).abs() < 1e-3);
    assert!((obj_re.materials[0].metallic - 0.92).abs() < 1e-3);

    let mut twist = PolyMesh::new();
    twist.add_vert(Vec3::new(0.0, 0.0, 0.0));
    twist.add_vert(Vec3::new(1.0, 0.0, 0.0));
    twist.add_vert(Vec3::new(1.0, 1.0, 0.5));
    twist.add_vert(Vec3::new(0.0, 1.0, 0.0));
    twist.add_face(SmallVec::from_slice(&[0, 1, 2, 3]), 0, None);
    let stl_ascii = crate::core::io::export::write_stl_ascii_bytes(&twist).unwrap();
    let stl_txt = std::str::from_utf8(&stl_ascii).unwrap();
    assert!(stl_txt.contains("solid aetheria_mesh") && stl_txt.contains("facet normal"));
    let stl_back = read_stl_bytes(&stl_ascii).unwrap();
    assert_eq!(stl_back.faces.len(), 2);
    let n0 = stl_back.faces[0].corner_normals[0];
    let n1 = stl_back.faces[1].corner_normals[0];
    assert!((n0 - n1).len() > 0.05, "F23: non-planar sub-tris keep distinct normals: {n0:?} vs {n1:?}");

    let mf_bytes = crate::core::io::export::write_3mf_bytes_with_unit(&cube, crate::units::Unit::Millimeter).unwrap();
    let mf_back = import_mesh_bytes(&mf_bytes, "3mf").unwrap();
    assert_eq!(mf_back.verts.len(), 8);
    assert_eq!(mf_back.faces.len(), 12);
    assert!(!mf_back.materials.is_empty(), "F24: 3MF basematerials restored");

    let step_open = crate::core::io::export::write_step_bytes(&twist).unwrap();
    let step_txt = std::str::from_utf8(&step_open).unwrap();
    assert!(step_txt.contains("OPEN_SHELL") && step_txt.contains("SHELL_BASED_SURFACE_MODEL"));
    let step_back = import_mesh_bytes(&step_open, "step").unwrap();
    assert_eq!(step_back.faces.len(), 2, "F24: non-planar quad triangulates into 2 planar STEP faces");
    assert_eq!(step_back.verts.len(), 4);
}

#[test]
fn f21_geonodes_named_attributes_sync_with_polymesh() {
    use crate::nodes::{FieldExpr, GeoNodeKind, GeometryNodeGraph};
    use crate::core::model::attributes::{AttributeDomain, AttributeStorage, NamedAttribute};
    let mut cube = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
    cube.set_named_attribute(NamedAttribute::new(
        "pre_attr",
        AttributeDomain::Point,
        AttributeStorage::Float(vec![2.5; cube.verts.len()]),
    ))
    .unwrap();
    let mut nodes = std::collections::BTreeMap::new();
    nodes.insert("in".to_string(), GeoNodeKind::ExternalMesh { input_key: "m".into() });
    nodes.insert(
        "store".to_string(),
        GeoNodeKind::StoreNamedAttribute {
            input: "in".into(),
            name: "post_attr".into(),
            domain: "point".into(),
            value_field: Box::new(FieldExpr::Const { value: 4.0 }),
        },
    );
    let g = GeometryNodeGraph {
        nodes,
        output_node: "store".into(),
    };
    let mut ext = std::collections::BTreeMap::new();
    ext.insert("m".into(), cube);
    let out_mesh = g.evaluate_mesh(&ext).unwrap();
    assert!(out_mesh.named_attributes.get("pre_attr").is_some(), "F21: input mesh named_attributes preserved");
    assert!(out_mesh.named_attributes.get("post_attr").is_some(), "F21: GeoNodes attribute synced to PolyMesh");
}
