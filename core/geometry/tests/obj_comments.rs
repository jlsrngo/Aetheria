use geometry::core::export::{export_mesh_bytes, write_obj};
use geometry::core::import::{import_mesh_bytes_with_options, read_obj_bytes, ImportOptions};
use geometry::core::mesh::{Material, PolyMesh};
use geometry::core::primitives::make_box;
use geometry::core::uv::cube_project_ex;

#[test]
fn imports_face_records_with_inline_comments() {
    let obj = b"# triangle\nv 0 0 0\nv 1 0 0 # right\nv 0 1 0\nf -3 -2 -1 # face\n";
    let mesh = read_obj_bytes(obj).unwrap();
    assert_eq!(mesh.verts.len(), 3);
    assert_eq!(mesh.faces.len(), 1);
}

#[test]
fn obj_roundtrip_preserves_uvs_materials_colors_and_respects_custom_limits() {
    let mut cube = make_box(2.0, 2.0, 2.0, 1);
    cube_project_ex(&mut cube, 1.0, None, 0.0, false).unwrap();
    cube.materials = vec![
        Material { name: "mat_a".into(), color: [0.8, 0.2, 0.1, 1.0], ..Material::default() },
        Material { name: "mat_b".into(), color: [0.1, 0.7, 0.9, 1.0], ..Material::default() },
    ];
    for (fi, f) in cube.faces.iter_mut().enumerate() {
        f.mat_id = (fi % 2) as u16;
        f.colors = vec![[0.25, 0.5, 0.75, 1.0]; f.verts.len()];
    }
    let obj_bytes = export_mesh_bytes(&cube, "obj").unwrap();
    let text = String::from_utf8(obj_bytes.clone()).unwrap();
    assert!(text.contains("vt "));
    assert!(text.contains("vn "));
    assert!(text.contains("usemtl mat_a") && text.contains("usemtl mat_b"));

    let re = read_obj_bytes(&obj_bytes).unwrap();
    assert_eq!(re.faces.len(), 6);
    assert!(re.faces.iter().all(|f| f.uvs.len() == 4 && f.colors.len() == 4));
    assert!(re.materials.iter().any(|m| m.name == "mat_a"));
    assert!(re.materials.iter().any(|m| m.name == "mat_b"));
    assert!((re.signed_volume() - 8.0).abs() < 1e-4);

    // Custom face budget rejects oversized inputs cleanly while larger caps allow more.
    let tight = ImportOptions {
        max_bytes: 1024 * 1024,
        max_faces: 3,
        ..ImportOptions::default()
    };
    let err = import_mesh_bytes_with_options(&obj_bytes, "obj", &tight).unwrap_err();
    assert!(err.contains("max face budget"));

    // Companion .mtl emission via write_obj
    let dir = std::env::temp_dir();
    let obj_path = dir.join("aetheria_geo03_mtl_test.obj");
    let mtl_path = dir.join("aetheria_geo03_mtl_test.mtl");
    write_obj(&cube, &obj_path).unwrap();
    let obj_disk = std::fs::read_to_string(&obj_path).unwrap();
    let mtl_disk = std::fs::read_to_string(&mtl_path).unwrap();
    assert!(obj_disk.contains("mtllib aetheria_geo03_mtl_test.mtl"));
    assert!(mtl_disk.contains("newmtl mat_a") && mtl_disk.contains("newmtl mat_b"));
    let _ = std::fs::remove_file(&obj_path);
    let _ = std::fs::remove_file(&mtl_path);
    let _: PolyMesh = re;
}
