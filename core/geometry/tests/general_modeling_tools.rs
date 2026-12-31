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

#[test]
fn pleat_ring_and_wrap_shell_evaluate_via_forma_pipe() {
    let script = r#"
        skirt = pleat_ring(r_top=0.10, r_bot=0.17, height=0.14, count=14, depth=0.012, thickness=0.005, profile="knife", ry_ratio=0.85)
        core = cyl(0.09, 0.40, 24)
        layer = core | wrap_shell(z_min=-0.10, z_max=0.10, offset=0.008, thickness=0.006, smooth_iters=2)
    "#;
    let mut scene = Scene::new();
    eval_script(&mut scene, Dialect::Pipe, script).expect("eval pleat_ring + wrap_shell");
    let skirt = scene.get_part("skirt").expect("skirt mesh");
    let layer = scene.get_part("layer").expect("layer mesh");
    let si = MeshInvariants::compute(skirt);
    let li = MeshInvariants::compute(layer);
    assert!(si.watertight && si.non_manifold_edges == 0, "skirt: {si:?}");
    assert!(li.watertight && li.non_manifold_edges == 0, "layer: {li:?}");
    let max_r = layer
        .verts
        .iter()
        .map(|v| (v.x * v.x + v.y * v.y).sqrt())
        .fold(0.0_f64, f64::max);
    assert!(max_r > 0.098, "layer should sit outside core: {max_r}");
}

#[test]
fn organic_surface_cad_ops_evaluate_via_forma_pipe() {
    let mut scene = Scene::new();
    let script = r#"
base = quadsphere(radius=0.14, sub=3) | ffd(res=[4,4,4], interp="bspline", mirror_x=true, offsets=[(0,1,1, 0.015,0.0,-0.01), (1,0,0, 0.02,0.01,0.0)]) | ellipsoid_recess(center=(0.05,-0.12,0.02), radii=(0.04,0.04,0.03), dir=(0,1,0), depth=0.012, mirror_x=true)
flat_front = quadsphere(radius=0.12, sub=2) | halfspace_profile(normal=(0,-1,0), offset=0.09, clamp_ratio=0.15)
patch = conformal_patch(radius=0.14, yaw_deg=24, pitch_deg=18, segs_u=12, segs_v=8, radial_scale=1.02)
thick_patch = conformal_patch(radius=0.14, yaw_deg=20, pitch_deg=14, segs_u=8, segs_v=6, radial_scale=1.02, thickness=0.005)
"#;
    let res = eval_script(&mut scene, Dialect::Pipe, script);
    assert!(res.is_ok(), "organic surface CAD script failed: {:?}", res.err());

    let base = scene.get_part("base").expect("base");
    let bi = MeshInvariants::compute(base);
    assert!(bi.watertight && bi.non_manifold_edges == 0, "base: {bi:?}");
    let sum_x: f64 = base.verts.iter().map(|v| v.x).sum();
    assert!(sum_x.abs() < 1e-6, "mirror_x ffd + recess should preserve x symmetry: sum_x={sum_x}");

    let ff = scene.get_part("flat_front").expect("flat_front");
    assert!(MeshInvariants::compute(ff).watertight);
    let min_y = ff.verts.iter().map(|v| v.y).fold(f64::INFINITY, f64::min);
    assert!(min_y > -0.115, "halfspace_profile should flatten -y front: min_y={min_y}");

    let patch = scene.get_part("patch").expect("patch");
    assert_eq!(patch.faces.len(), 96);
    assert!(patch.faces.iter().all(|f| f.uvs.len() == 4));
    let top_z = patch.verts.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
    let top_v = patch
        .faces
        .iter()
        .flat_map(|f| f.verts.iter().zip(f.uvs.iter()))
        .filter(|(&vi, _)| patch.verts[vi].z > top_z - 1e-5)
        .map(|(_, uv)| uv[1])
        .fold(0.0_f32, f32::max);
    assert!(top_v > 0.99, "conformal_patch top edge should have v=1.0 for PolyMesh: top_v={top_v}");

    let tp = scene.get_part("thick_patch").expect("thick_patch");
    assert!(MeshInvariants::compute(tp).watertight);
}

#[test]
fn dyntopo_and_shrinkwrap_evaluate_via_forma_pipe() {
    let script = r#"
base = quadsphere(radius=0.10, sub=2)
local_dense = base | dyntopo(max_edge=0.025, at=(0.04, -0.09, 0.0), radius=0.06, mirror_x=true)
sculpted = base | sculpt(mode="draw", at=(0.0, -0.10, 0.0), radius=0.05, strength=0.015, dyntopo=true, max_edge=0.022)
strip = box(0.06, 0.008, 0.012) | subdiv(2) | move(0.0, -0.15, 0.0)
wrapped = strip | shrinkwrap(target=base, offset=0.002, dir=(0,1,0))
rad = box(0.05, 0.05, 0.05) | subdiv(1) | shrinkwrap(mode="radial", r=0.08, center=(0,0,0), strength=1.0)
"#;
    let mut scene = Scene::new();
    let res = eval_script(&mut scene, Dialect::Pipe, script);
    assert!(res.is_ok(), "unexpected error: {:?}", res.err());

    let base = scene.get_part("base").expect("base");
    let local_dense = scene.get_part("local_dense").expect("local_dense");
    assert!(
        local_dense.verts.len() > base.verts.len(),
        "local dyntopo must increase detail: {} vs {}",
        local_dense.verts.len(),
        base.verts.len()
    );

    let sculpted = scene.get_part("sculpted").expect("sculpted");
    assert!(
        sculpted.verts.len() > base.verts.len(),
        "sculpt dyntopo must increase detail: {} vs {}",
        sculpted.verts.len(),
        base.verts.len()
    );

    let wrapped = scene.get_part("wrapped").expect("wrapped");
    let avg_r = wrapped
        .verts
        .iter()
        .map(|v| v.len())
        .sum::<f64>()
        / wrapped.verts.len() as f64;
    assert!(
        avg_r > 0.095 && avg_r < 0.115,
        "mesh shrinkwrap should hug r=0.10 sphere (+offset 0.002), got avg_r={avg_r}"
    );

    let rad = scene.get_part("rad").expect("rad");
    let max_err = rad
        .verts
        .iter()
        .map(|v| (v.len() - 0.08).abs())
        .fold(0.0_f64, f64::max);
    assert!(max_err < 1e-4, "radial shrinkwrap err={max_err}");
}

#[test]
fn cad_organic_helpers_evaluate_via_forma_pipe() {
    let script = r#"
head = loft(sections=[
    (0.00, superellipse(0.06, 0.05, ry_back=0.04, front_flat=0.22, segs=24)),
    (0.06, superellipse(0.10, 0.09, ry_back=0.10, front_flat=0.16, lobe_amp=0.006, segs=24)),
    (0.12, superellipse(0.05, 0.05, ry_back=0.05, segs=24))
], segs=24, smooth=true, v_segs=2)
anchor = surface_point(target=head, at=(0.0, -0.15, 0.06), dir=(0,1,0), offset=0.002)
marker = quadsphere(radius=0.008, sub=1) | move(anchor)
curve_src = bezier(points=[(-0.04,-0.15,0.08),(0.0,-0.15,0.09),(0.04,-0.15,0.08)], segs=8)
snapped = project_curve(target=head, points=curve_src, dir=(0,1,0), offset=0.002)
brow = tube(points=snapped, r=0.003, segs=8)
box_src = box(0.05, 0.008, 0.012) | subdiv(1) | move(0.0, -0.16, 0.06)
kept = box_src | shrinkwrap(target=head, offset=0.002, dir=(0,1,0), preserve_thickness=true)
"#;
    let mut scene = Scene::new();
    let res = eval_script(&mut scene, Dialect::Pipe, script);
    assert!(res.is_ok(), "unexpected error: {:?}", res.err());

    let head = scene.get_part("head").expect("head");
    assert!(head.faces.len() > 100);

    let marker = scene.get_part("marker").expect("marker");
    let mc = marker.aabb().center();
    assert!(
        mc.y < -0.08 && mc.y > -0.11,
        "surface_point should place marker on front of loft head, got y={}",
        mc.y
    );

    let brow = scene.get_part("brow").expect("brow");
    assert!(brow.verts.len() > 20);
    let b_min_y = brow.verts.iter().map(|v| v.y).fold(f64::INFINITY, f64::min);
    assert!(b_min_y < -0.07 && b_min_y > -0.12, "projected brow y={b_min_y}");

    let kept = scene.get_part("kept").expect("kept");
    let span_y = kept.aabb().max.y - kept.aabb().min.y;
    assert!(
        span_y > 0.006,
        "preserve_thickness shrinkwrap must keep box thickness >= 0.006m, got span_y={span_y}"
    );
    assert!(MeshInvariants::compute(kept).watertight);
}

#[test]
fn head_form_and_tapered_tube_evaluate_via_forma_pipe() {
    let script = r#"
h_oval = head_form(height=0.24, jaw_width=0.70, chin_width=0.34, eye_line=0.50, nose_projection=0.075, lip_fullness=0.022)
h_broad = head_form(height=0.24, width_ratio=0.88, depth_ratio=0.88, jaw_width=0.84, chin_width=0.58, cheek_fullness=0.38, eye_line=0.40, nose_projection=0.038, lip_fullness=0.010, mouth_curve=0.65)
eye_pos = head_landmark("eye_l", height=0.24, jaw_width=0.70, chin_width=0.34, eye_line=0.50)
frame = surface_frame(target=h_oval, at=(0.04, -0.15, 0.0), dir=(0,1,0), offset=0.002)
marker = quadsphere(radius=0.008, sub=1) | rot(frame[2]) | move(frame[0][0], eye_pos[1], eye_pos[2])
tapered = tube(points=bezier(points=[(-0.04,0.0,0.0),(0.0,0.0,0.012),(0.04,0.0,0.0)], segs=8), r=0.004, r_start=0.001, r_end=0.0008, mid_scale=1.25, aspect=0.7, segs=8)
"#;
    let mut scene = Scene::new();
    let res = eval_script(&mut scene, Dialect::Pipe, script);
    assert!(res.is_ok(), "unexpected error: {:?}", res.err());

    let h_oval = scene.get_part("h_oval").expect("h_oval");
    let inv = MeshInvariants::compute(h_oval);
    assert!(inv.watertight && inv.consistent_winding && inv.non_manifold_edges == 0);
    assert!(h_oval.faces.iter().all(|f| f.verts.len() == 4));

    let h_broad = scene.get_part("h_broad").expect("h_broad");
    assert!(MeshInvariants::compute(h_broad).watertight);
    assert!(h_broad.aabb().size().x > h_oval.aabb().size().x);

    let tapered = scene.get_part("tapered").expect("tapered");
    assert!(MeshInvariants::compute(tapered).watertight);
}



