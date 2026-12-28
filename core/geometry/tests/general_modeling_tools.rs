use geometry::core::{MeshInvariants, Scene};
use geometry::lang::{eval_script, Dialect};

#[test]
fn poly_mesh_creased_cage_evaluates_via_forma_pipe() {
    let script = r#"
        cage = poly_mesh(
            verts=[
                (-1,-1,-1),(1,-1,-1),(1,1,-1),(-1,1,-1),
                (-1,-1, 1),(1,-1, 1),(1,1, 1),(-1,1, 1)
            ],
            faces=[
                [0,1,2,3],
                [4,5,6,7],
                [0,1,5,4],
                [1,2,6,5],
                [2,3,7,6],
                [3,0,4,7]
            ],
            creases=[(0,1,1.0),(1,2,1.0),(2,3,1.0),(3,0,1.0)]
        ) | subsurf(levels=2)
    "#;
    let mut scene = Scene::new();
    eval_script(&mut scene, Dialect::Pipe, script).expect("eval poly_mesh");
    let mesh = scene.get_part("cage").expect("cage mesh");
    let inv = MeshInvariants::compute(mesh);
    assert!(inv.watertight && inv.non_manifold_edges == 0, "{inv:?}");
    let bottom_z = mesh.verts.iter().map(|v| v.z).fold(f64::INFINITY, f64::min);
    let top_z = mesh.verts.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
    assert!((bottom_z + 1.0).abs() < 0.05, "creased base stayed flat: {bottom_z}");
    assert!(top_z < 0.90, "uncreased top rounded: {top_z}");
}

#[test]
fn sculpt_stroke_path_mirrors_symmetrically_via_forma_pipe() {
    let script = r#"
        sculpted = sphere(1.0, segs=24)
            | sculpt(
                mode="flatten",
                path=[(0.85, -0.35, -0.15), (0.85, 0.0, 0.0), (0.85, 0.35, 0.15)],
                radius=0.45,
                strength=0.45,
                mirror_x=true
            )
    "#;
    let mut scene = Scene::new();
    eval_script(&mut scene, Dialect::Pipe, script).expect("eval sculpt path");
    let mesh = scene.get_part("sculpted").expect("sculpted mesh");
    let max_x = mesh.verts.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max);
    let min_x = mesh.verts.iter().map(|v| v.x).fold(f64::INFINITY, f64::min);
    assert!(max_x < 0.99, "positive side should be flattened: {max_x}");
    assert!((max_x + min_x).abs() < 0.05, "mirror_x symmetry: min_x={min_x}, max_x={max_x}");
}

#[test]
fn skin_graph_branching_mesh_evaluates_via_forma_pipe() {
    let script = r#"
        branch = skin_graph(
            nodes=[
                (0.0, 0.0, 0.0, 0.05, 0.025, 0.05),
                (0.0, 0.0, 0.08, 0.04, 0.02, 0.035),
                (0.045, 0.0, 0.14, 0.012),
                (0.015, 0.0, 0.16, 0.011)
            ],
            edges=[
                (0, 1, 0.015),
                (1, 2, 0.004),
                (1, 3, 0.004)
            ],
            smooth=0.01,
            voxel_size=0.005,
            smooth_iters=2,
            mirror_x=true
        )
    "#;
    let mut scene = Scene::new();
    eval_script(&mut scene, Dialect::Pipe, script).expect("eval skin_graph");
    let mesh = scene.get_part("branch").expect("branch mesh");
    let inv = MeshInvariants::compute(mesh);
    assert!(inv.watertight && inv.consistent_winding && inv.non_manifold_edges == 0, "{inv:?}");
    let bb = mesh.aabb();
    assert!(bb.min.x < -0.045 && bb.max.x > 0.045, "symmetric X span: {bb:?}");
    assert!((bb.max.x + bb.min.x).abs() < 0.01, "mirror_x centered: {bb:?}");
    assert!(bb.max.z > 0.16, "branch tip Z extent: {bb:?}");
}

#[test]
fn planar_uv_and_embedded_base_color_texture_export_to_glb() {
    let dir = std::env::temp_dir().join(format!("aetheria_tex_test_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let png_path = dir.join("tiny.png");
    let png_bytes: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48,
        0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
        0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0a, 0x49, 0x44, 0x41, 0x54, 0x78,
        0x9c, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00,
        0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];
    std::fs::write(&png_path, png_bytes).expect("write tiny png");

    let mut scene = Scene::new();
    scene.fs_import_root = Some(dir.clone());
    let script = r#"
        panel = box(1.0, 0.2, 1.0)
            | uv(mode="planar", axis="-y", only_front=true)
            | mat("face", texture="tiny.png", roughness=0.9)
    "#;
    eval_script(&mut scene, Dialect::Pipe, script).expect("eval planar uv + texture");
    let mesh = scene.get_part("panel").expect("panel mesh");
    assert!(mesh.materials[0].base_color_png.is_some());
    assert!(mesh.faces.iter().any(|f| !f.uvs.is_empty()));
    let glb = geometry::core::io::export::write_glb_bytes(mesh, true).expect("export glb");
    let glb_txt = String::from_utf8_lossy(&glb);
    assert!(glb_txt.contains("\"baseColorTexture\""), "missing baseColorTexture");
    assert!(glb_txt.contains("\"images\""), "missing images array");
    assert!(glb_txt.contains("\"textures\""), "missing textures array");
    let sglb = geometry::core::io::export::write_scene_glb_bytes(
        &[("panel", mesh, [0.0, 0.0, 0.0])],
        true,
    )
        .expect("export scene glb");
    let sglb_txt = String::from_utf8_lossy(&sglb);
    assert!(sglb_txt.contains("\"baseColorTexture\""), "scene missing baseColorTexture");
    assert!(sglb_txt.contains("\"images\""), "scene missing images array");
    assert!(sglb_txt.contains("\"textures\""), "scene missing textures array");
    let _ = std::fs::remove_dir_all(&dir);
}


