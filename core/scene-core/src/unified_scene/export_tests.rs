use super::*;

#[test]
fn jolteon_cpu_gp_rasterize_ex_multi_mask_and_flat_caps() {
    use crate::grease_pencil::{
        GpCapType, GpLayer, GpLayerMask, GpPoint, GpStroke, GreasePencilDatablock,
    };

    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.0, 3.0),
        target: Vec3::ZERO,
        up: Vec3::Y,
        fov_deg: 38.0,
        ..Default::default()
    };
    let sun = Vec3::new(0.0, 0.0, 1.0);
    let w = 64u32;
    let h = 64u32;

    let render_caps = |cap: GpCapType| {
        let mut scene = UnifiedScene::from_forma_script(
            "gp_cpu_caps",
            Some("a = box(0.005, 0.005, 0.005)"),
        )
        .expect("scene");
        let mut layer = GpLayer::new("ink");
        let mut p0 = GpPoint::new(-0.35, 0.0, 0.0);
        p0.radius = 0.15;
        p0.color = [0.0, 1.0, 0.0, 1.0];
        let mut p1 = GpPoint::new(0.35, 0.0, 0.0);
        p1.radius = 0.15;
        p1.color = [0.0, 1.0, 0.0, 1.0];
        let mut s = GpStroke::new(vec![p0, p1]);
        s.start_cap = cap;
        s.end_cap = cap;
        layer.add_stroke(0, s);
        let mut db = GreasePencilDatablock::new("hero");
        db.add_layer(layer);
        scene.register_grease_pencil(db);
        let (_, rgba, _) = scene
            .render_frame_with_backend_raw_ex(
                RenderBackend::JolteonCpu {
                    path_traced: false,
                    spp: 1,
                },
                None,
                w,
                h,
                &cam,
                0.0,
                [0.0, 0.0, 0.0, 0.0],
                sun,
                &Default::default(),
            )
            .expect("cpu render");
        rgba
    };
    let round_rgba = render_caps(GpCapType::Round);
    let flat_rgba = render_caps(GpCapType::Flat);
    let cap_ext_px = (32 * 64 + 19) * 4;
    assert!(
        round_rgba[cap_ext_px + 3] > 180 && round_rgba[cap_ext_px + 1] > 180,
        "round cap extends past start endpoint: {:?}",
        &round_rgba[cap_ext_px..cap_ext_px + 4]
    );
    assert_eq!(
        flat_rgba[cap_ext_px + 3],
        0,
        "flat cap must clip cleanly at start endpoint: {:?}",
        &flat_rgba[cap_ext_px..cap_ext_px + 4]
    );

    let mut scene = UnifiedScene::from_forma_script(
        "gp_cpu_multimask",
        Some("a = box(0.005, 0.005, 0.005)"),
    )
    .expect("scene");
    let mut ink = GpLayer::new("ink");
    let mut s0 = GpPoint::new(-0.5, 0.0, 0.0);
    s0.radius = 0.12;
    s0.color = [1.0, 0.0, 0.0, 1.0];
    let mut s1 = GpPoint::new(0.5, 0.0, 0.0);
    s1.radius = 0.12;
    s1.color = [1.0, 0.0, 0.0, 1.0];
    ink.add_stroke(0, GpStroke::new(vec![s0, s1]));
    ink.masks.push(GpLayerMask {
        layer_name: "band".to_string(),
        invert: false,
        hide: true,
    });
    ink.masks.push(GpLayerMask {
        layer_name: "punch".to_string(),
        invert: true,
        hide: true,
    });

    let mut band = GpLayer::new("band");
    band.hide = true;
    let mut b0 = GpPoint::new(0.0, 0.0, -0.5);
    b0.radius = 0.28;
    let mut b1 = GpPoint::new(0.0, 0.0, 0.5);
    b1.radius = 0.28;
    band.add_stroke(0, GpStroke::new(vec![b0, b1]));

    let mut punch = GpLayer::new("punch");
    punch.hide = true;
    let mut m0 = GpPoint::new(0.14, 0.0, -0.5);
    m0.radius = 0.08;
    let mut m1 = GpPoint::new(0.14, 0.0, 0.5);
    m1.radius = 0.08;
    punch.add_stroke(0, GpStroke::new(vec![m0, m1]));

    let mut db = GreasePencilDatablock::new("hero");
    db.add_layer(ink);
    db.add_layer(band);
    db.add_layer(punch);
    scene.register_grease_pencil(db);

    let (_, mask_rgba, _) = scene
        .render_frame_with_backend_raw_ex(
            RenderBackend::JolteonCpu {
                path_traced: false,
                spp: 1,
            },
            None,
            w,
            h,
            &cam,
            0.0,
            [0.0, 0.0, 0.0, 0.0],
            sun,
            &Default::default(),
        )
        .expect("cpu multimask render");

    let punched_right = (32 * 64 + 36) * 4;
    let allowed_left = (32 * 64 + 27) * 4;
    let outside_right = (32 * 64 + 45) * 4;
    assert_eq!(
        mask_rgba[punched_right + 3],
        0,
        "inverted mask 2 must punch out x=+0.14 pixel"
    );
    assert!(
        mask_rgba[allowed_left] > 180 && mask_rgba[allowed_left + 3] > 180,
        "pixel inside band and outside punch must remain red: {:?}",
        &mask_rgba[allowed_left..allowed_left + 4]
    );
    assert_eq!(
        mask_rgba[outside_right + 3],
        0,
        "pixel outside band mask 1 must be clipped"
    );
}

#[test]
fn gpu_gp_shader_fx_and_compositor_aov_pass_wire_end_to_end() {
    use crate::compositor::{
        AovChannel, CompositorDag, DagLink, DagNode, DagNodeKind, ViewportCompositorMode,
    };
    use crate::grease_pencil::{
        fx::GpFlipAxis, GpLayer, GpPoint, GpShaderFx, GpShaderFxEntry, GpShaderFxStack,
        GpStroke, GreasePencilDatablock,
    };

    let mut scene =
        UnifiedScene::from_forma_script("gp_fx_gpu", Some("a = box(0.01, 0.01, 0.01)"))
            .expect("scene");
    let mut layer = GpLayer::new("ink");
    let mut p0 = GpPoint::new(0.35, 0.0, -0.35);
    p0.radius = 0.08;
    p0.color = [0.0, 1.0, 0.0, 1.0];
    let mut p1 = GpPoint::new(0.35, 0.0, 0.35);
    p1.radius = 0.08;
    p1.color = [0.0, 1.0, 0.0, 1.0];
    layer.add_stroke(0, GpStroke::new(vec![p0, p1]));

    let mut db = GreasePencilDatablock::new("hero");
    db.add_layer(layer);
    scene.register_grease_pencil(db);

    let mut renderer = render_gpu::RigRenderer::new().expect("wgpu renderer");
    renderer.set_render_profile(render_gpu::RenderProfile::NprV3);
    let cam = Camera3D {
        eye: Vec3::new(0.0, 0.0, 3.0),
        target: Vec3::ZERO,
        up: Vec3::Y,
        fov_deg: 38.0,
        ..Default::default()
    };
    let sun = Vec3::new(0.0, 0.0, 1.0);
    let (_, base) = scene
        .render_frame_rgba(&mut renderer, 64, 64, &cam, 0.0, [0.0, 0.0, 0.0, 0.0], sun)
        .expect("base gpu render");

    scene
        .grease_pencil_datablocks
        .get_mut("hero")
        .unwrap()
        .shader_fx = GpShaderFxStack {
        effects: vec![GpShaderFxEntry {
            effect: GpShaderFx::Flip { axis: GpFlipAxis::X },
            enabled: true,
        }],
    };
    let (_, flipped) = scene
        .render_frame_rgba(&mut renderer, 64, 64, &cam, 0.0, [0.0, 0.0, 0.0, 0.0], sun)
        .expect("flipped gpu render");
    let left_px = (32 * 64 + 21) * 4;
    let right_px = (32 * 64 + 43) * 4;
    assert!(base[right_px + 1] > 180, "base stroke renders on right: {:?}", &base[right_px..right_px + 4]);
    assert!(flipped[left_px + 1] > 180, "Flip FX must move stroke to left: {:?}", &flipped[left_px..left_px + 4]);
    assert_eq!(flipped[right_px + 3], 0, "Flip FX must clear right side");

    scene
        .grease_pencil_datablocks
        .get_mut("hero")
        .unwrap()
        .shader_fx = GpShaderFxStack::default();
    let (_, restored) = scene
        .render_frame_rgba(&mut renderer, 64, 64, &cam, 0.0, [0.0, 0.0, 0.0, 0.0], sun)
        .expect("restored gpu render");
    assert_eq!(restored, base, "clearing shader_fx restores base frame");

    scene.compositor_viewport_mode = ViewportCompositorMode::Always;
    scene.compositor_dag = Some(CompositorDag {
        nodes: vec![
            DagNode {
                id: "gp".to_string(),
                kind: DagNodeKind::AovImageInput {
                    channel: AovChannel::GreasePencil,
                },
            },
            DagNode {
                id: "out".to_string(),
                kind: DagNodeKind::Viewer,
            },
        ],
        links: vec![DagLink {
            from_node: "gp".to_string(),
            from_socket: "image".to_string(),
            to_node: "out".to_string(),
            to_socket: "image".to_string(),
        }],
    });
    let (_, dag_rgba, _) = scene
        .render_frame_with_backend(
            RenderBackend::AetheriaWgpu,
            Some(&mut renderer),
            64,
            64,
            &cam,
            0.0,
            [0.2, 0.2, 0.2, 1.0],
            sun,
        )
        .expect("dag gp aov");
    assert_eq!(dag_rgba[3], 0, "GP AOV background stays transparent even with gray clear_color");
    assert!(dag_rgba[right_px + 1] > 180, "GP AOV contains stroke");
}

#[test]
fn mat02_ren07_production_wgsl_gpu_registration_and_jolteon_aov_passes() {
    use crate::compositor::{
        AovChannel, CompositorDag, DagLink, DagNode, DagNodeKind, ViewportCompositorMode,
    };
    let mut scene = UnifiedScene::from_forma_script(
        "mat02_ren07",
        Some("hero = box(0.8, 0.8, 0.8) | uv() | mat(name=\"hero_mat\", color=(0.7, 0.3, 0.2))"),
    )
    .unwrap();
    let mat_doc = r#"{
      "version": 1,
      "materials": {
        "hero_mat": {
          "version": 1,
          "params": {},
          "nodes": {
            "uv": { "op": "uv_map" },
            "m": { "op": "mapping", "vector": "uv", "location": [0.1, 0.0, 0.0], "scale": [1.0, 1.0, 1.0] },
            "g": { "op": "gradient_texture", "coord": "m", "kind": "linear" }
          },
          "outputs": { "base_color": "g", "roughness": 0.4, "metallic": 0.0, "height": 0.0, "ao": 1.0 }
        }
      },
      "bindings": [{ "select": { "part": "hero" }, "material": "hero_mat" }]
    }"#;
    scene.set_material_doc(mat_doc).unwrap();
    scene.bake_materials().unwrap();
    let wgsl = scene
        .compiled_wgsl_materials
        .get("hero")
        .expect("MAT-02: bake_materials must compile WGSL for production material graph");
    assert!(wgsl.contains("fn eval_graph"));

    let mut renderer = RigRenderer::new().expect("gpu renderer");
    let gpu_eval = renderer
        .evaluate_material_wgsl_rgba(wgsl, 8, 8)
        .expect("MAT-02: GPU compute execution of MaterialGraph WGSL");
    assert_eq!(gpu_eval.len(), 8 * 8 * 4);
    assert!(gpu_eval[0] != gpu_eval[7 * 4], "gradient varies horizontally: {:?}", &gpu_eval[..8]);

    let cam = Camera3D::default();
    let sun = Vec3::new(0.4, 0.8, 0.6).normalize();
    let _ = scene
        .render_frame_rgba(&mut renderer, 32, 32, &cam, 0.0, [0.1, 0.1, 0.1, 1.0], sun)
        .unwrap();
    assert!(renderer.has_compiled_material_wgsl("hero"), "render_frame_rgba must register WGSL module on GPU");

    scene.compositor_viewport_mode = ViewportCompositorMode::Always;
    scene.compositor_dag = Some(CompositorDag {
        nodes: vec![
            DagNode {
                id: "obj".to_string(),
                kind: DagNodeKind::AovImageInput {
                    channel: AovChannel::ObjectMask,
                },
            },
            DagNode {
                id: "out".to_string(),
                kind: DagNodeKind::Viewer,
            },
        ],
        links: vec![DagLink {
            from_node: "obj".to_string(),
            from_socket: "image".to_string(),
            to_node: "out".to_string(),
            to_socket: "image".to_string(),
        }],
    });
    let (_, cpu_aov_rgba, _) = scene
        .render_frame_with_backend(
            RenderBackend::JolteonCpu { path_traced: false, spp: 1 },
            None,
            32,
            32,
            &cam,
            0.0,
            [0.0, 0.0, 0.0, 1.0],
            sun,
        )
        .expect("REN-07: JolteonCpu ObjectMask AOV must feed CompositorDag");
    assert!(
        cpu_aov_rgba.chunks_exact(4).any(|px| px[0] > 0),
        "ObjectMask AOV must capture non-zero object ID pixels"
    );
}
