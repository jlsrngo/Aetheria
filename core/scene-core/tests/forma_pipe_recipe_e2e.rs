use scene_core::construction::{
    build_parametric_ir_from_measure, plan_and_build, ComponentNode, ConstructionIr,
    GeometryIntent, MaterialSpec, MeasureDoc, ParametricMapCatalog, SliceWidthSample,
    SpatialRelation,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn build_recipe_ir(id: &str, builder: &str, spec: Value, color: [f64; 3], metallic: f64) -> ConstructionIr {
    let mut materials = BTreeMap::new();
    materials.insert(
        "surface".to_string(),
        MaterialSpec {
            color,
            metallic,
            roughness: if metallic > 0.5 { 0.30 } else { 0.68 },
            alpha: 1.0,
            double_sided: false,
        },
    );
    ConstructionIr {
        object_id: id.to_string(),
        description: format!("FormaPipeRecipe builder {builder} case {id}"),
        unit: "m".to_string(),
        materials,
        components: vec![ComponentNode {
            id: "subject".to_string(),
            role: "subject".to_string(),
            parent: None,
            geometry: GeometryIntent::ParametricSpec {
                builder: builder.to_string(),
                spec,
                include_attachments: None,
            },
            modifiers: vec![],
            placement: SpatialRelation::default(),
            material: Some("surface".to_string()),
            rig_group: None,
        }],
        ..ConstructionIr::default()
    }
}

#[test]
fn forma_pipe_recipes_build_both_organic_and_cad_watertight_and_responsive() {
    let ir_def = build_recipe_ir(
        "bust_default",
        "sculpted_bust_pipe",
        json!({ "height": 0.24, "width_ratio": 0.74, "depth_ratio": 0.80, "jaw_width": 0.70, "sub": 4 }),
        [0.80, 0.68, 0.58],
        0.0,
    );
    let ir_narrow = build_recipe_ir(
        "bust_narrow",
        "sculpted_bust_pipe",
        json!({ "height": 0.24, "width_ratio": 0.60, "depth_ratio": 0.76, "jaw_width": 0.45, "sub": 4 }),
        [0.80, 0.68, 0.58],
        0.0,
    );
    let ir_wide = build_recipe_ir(
        "bust_wide",
        "sculpted_bust_pipe",
        json!({ "height": 0.24, "width_ratio": 0.92, "depth_ratio": 0.84, "jaw_width": 0.98, "sub": 4 }),
        [0.80, 0.68, 0.58],
        0.0,
    );

    let (res_def, _) = plan_and_build(&ir_def).expect("sculpted_bust_pipe default");
    let (res_narrow, _) = plan_and_build(&ir_narrow).expect("sculpted_bust_pipe narrow");
    let (res_wide, _) = plan_and_build(&ir_wide).expect("sculpted_bust_pipe wide");

    let q_def = res_def.part_qualities.get("subject").expect("def quality");
    let q_narrow = res_narrow.part_qualities.get("subject").expect("narrow quality");
    let q_wide = res_wide.part_qualities.get("subject").expect("wide quality");

    for (tag, q) in [("default", q_def), ("narrow", q_narrow), ("wide", q_wide)] {
        assert!(q.invariants.watertight, "{tag} sculpted_bust_pipe must be watertight");
        assert_eq!(q.invariants.non_manifold_edges, 0, "{tag} non_manifold_edges");
        assert!(q.invariants.verts >= 1000, "{tag} verts={}", q.invariants.verts);
    }
    assert!(
        q_narrow.invariants.size[0] < q_def.invariants.size[0]
            && q_def.invariants.size[0] < q_wide.invariants.size[0],
        "sculpted_bust_pipe width must respond monotonically: narrow={} < def={} < wide={}",
        q_narrow.invariants.size[0],
        q_def.invariants.size[0],
        q_wide.invariants.size[0]
    );

    let cad_std = build_recipe_ir(
        "collar_std",
        "flanged_collar_pipe",
        json!({ "height": 0.40, "outer_radius": 0.14, "flange_ratio": 1.40 }),
        [0.72, 0.75, 0.80],
        0.75,
    );
    let cad_wide = build_recipe_ir(
        "collar_wide",
        "flanged_collar_pipe",
        json!({ "height": 0.40, "outer_radius": 0.14, "flange_ratio": 2.00 }),
        [0.72, 0.75, 0.80],
        0.75,
    );
    let (res_c1, _) = plan_and_build(&cad_std).expect("flanged_collar_pipe std");
    let (res_c2, _) = plan_and_build(&cad_wide).expect("flanged_collar_pipe wide");
    let qc1 = res_c1.part_qualities.get("subject").expect("collar std quality");
    let qc2 = res_c2.part_qualities.get("subject").expect("collar wide quality");
    assert!(qc1.invariants.watertight && qc2.invariants.watertight);
    assert_eq!(qc1.invariants.non_manifold_edges, 0);
    assert_eq!(qc2.invariants.non_manifold_edges, 0);
    assert!(
        qc2.invariants.size[0] > qc1.invariants.size[0] * 1.35,
        "flange width must scale with flange_ratio: {} vs {}",
        qc2.invariants.size[0],
        qc1.invariants.size[0]
    );

    let doc = MeasureDoc {
        version: 1,
        source: "recipe_test.png".into(),
        reference_height_m: 0.26,
        aspect_ratio: 0.78,
        depth_ratio: Some(0.84),
        symmetry_x: Some(0.98),
        slice_widths: vec![
            SliceWidthSample { z_frac: 0.30, width_ratio: 0.62, center_x_offset: 0.0 },
            SliceWidthSample { z_frac: 0.50, width_ratio: 0.76, center_x_offset: 0.0 },
        ],
        landmarks: BTreeMap::new(),
        pair_ratios: vec![],
        palette: vec![],
        default_tolerance: 0.08,
    };
    let catalog = ParametricMapCatalog::load_embedded();
    let from_doc_ir = build_parametric_ir_from_measure(
        "bust_from_measure",
        "sculpted_bust_pipe",
        &doc,
        None,
        &catalog,
    )
    .expect("build sculpted_bust_pipe IR from MeasureDoc");
    let (res_doc, _) = plan_and_build(&from_doc_ir).expect("plan_and_build MeasureDoc sculpted_bust_pipe");
    let q_doc = res_doc.part_qualities.get("subject").expect("doc bust quality");
    assert!(q_doc.invariants.watertight);
    assert_eq!(q_doc.invariants.non_manifold_edges, 0);
}

#[test]
#[ignore]
fn render_before_after_forma_pipe_gate() {
    use glam::Vec3;
    use image::{ImageBuffer, RgbaImage};
    use render_gpu::camera::Camera3D;
    use render_gpu::renderer::RigRenderer;
    use scene_core::unified_scene::UnifiedScene;

    let out_dir = std::env::var("AETHERIA_BATCH4_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir().join("batch4_forma_pipe_gate"));
    std::fs::create_dir_all(&out_dir).expect("create gate dir");

    let mut renderer = RigRenderer::new().expect("headless RigRenderer");
    let bg = [0.11, 0.13, 0.17, 1.0];
    let light = Vec3::new(0.45, 0.55, 0.80).normalize();
    let w = 384u32;
    let h = 384u32;

    let specs = [
        (
            "default",
            json!({ "height": 0.24, "width_ratio": 0.74, "depth_ratio": 0.80, "jaw_width": 0.70, "sub": 4 }),
        ),
        (
            "narrow",
            json!({ "height": 0.24, "width_ratio": 0.62, "depth_ratio": 0.76, "jaw_width": 0.48, "sub": 4 }),
        ),
        (
            "wide",
            json!({ "height": 0.24, "width_ratio": 0.90, "depth_ratio": 0.84, "jaw_width": 0.96, "sub": 4 }),
        ),
    ];

    for (tag, spec) in specs {
        let ir_before = build_recipe_ir(tag, "head_form", spec.clone(), [0.80, 0.68, 0.58], 0.0);
        let ir_after = build_recipe_ir(tag, "sculpted_bust_pipe", spec, [0.80, 0.68, 0.58], 0.0);
        let sc_b = UnifiedScene::from_construction_ir(&ir_before).expect("before scene");
        let sc_a = UnifiedScene::from_construction_ir(&ir_after).expect("after scene");
        let qb = sc_b.construction_result.as_ref().unwrap().part_qualities.get("subject").unwrap();
        let qa = sc_a.construction_result.as_ref().unwrap().part_qualities.get("subject").unwrap();
        println!(
            "GATE_METRICS | {tag} | BEFORE(head_form): verts={} faces={} wt={} size=[{:.4},{:.4},{:.4}] | AFTER(sculpted_bust_pipe): verts={} faces={} wt={} size=[{:.4},{:.4},{:.4}]",
            qb.invariants.verts, qb.invariants.faces, qb.invariants.watertight,
            qb.invariants.size[0], qb.invariants.size[1], qb.invariants.size[2],
            qa.invariants.verts, qa.invariants.faces, qa.invariants.watertight,
            qa.invariants.size[0], qa.invariants.size[1], qa.invariants.size[2],
        );

        let cam = Camera3D {
            eye: Vec3::new(0.16, 0.03, 0.52),
            target: Vec3::new(0.0, 0.0, 0.0),
            ..Camera3D::default()
        };
        let (_, rgba_b) = sc_b.render_frame_rgba(&mut renderer, w, h, &cam, 0.0, bg, light).expect("render before");
        let (_, rgba_a) = sc_a.render_frame_rgba(&mut renderer, w, h, &cam, 0.0, bg, light).expect("render after");

        let mut strip = RgbaImage::new(w * 2 + 4, h);
        for y in 0..h {
            for x in 0..w {
                let ib = ((y * w + x) * 4) as usize;
                strip.put_pixel(x, y, image::Rgba([rgba_b[ib], rgba_b[ib + 1], rgba_b[ib + 2], rgba_b[ib + 3]]));
                strip.put_pixel(w + 4 + x, y, image::Rgba([rgba_a[ib], rgba_a[ib + 1], rgba_a[ib + 2], rgba_a[ib + 3]]));
            }
            for x in w..(w + 4) {
                strip.put_pixel(x, y, image::Rgba([90, 100, 120, 255]));
            }
        }
        strip.save(out_dir.join(format!("batch4_bust_{tag}_before_after.png"))).expect("save strip");
    }

    let ir_cad = build_recipe_ir(
        "flanged_collar",
        "flanged_collar_pipe",
        json!({ "height": 0.40, "outer_radius": 0.14, "flange_ratio": 1.65 }),
        [0.72, 0.75, 0.80],
        0.75,
    );
    let sc_cad = UnifiedScene::from_construction_ir(&ir_cad).expect("cad scene");
    let cam_cad = Camera3D {
        eye: Vec3::new(0.42, 0.45, 0.62),
        target: Vec3::new(0.0, 0.18, 0.0),
        ..Camera3D::default()
    };
    let (_, rgba_c) = sc_cad.render_frame_rgba(&mut renderer, w, h, &cam_cad, 0.0, bg, light).expect("render cad");
    let img_c: RgbaImage = ImageBuffer::from_raw(w, h, rgba_c).expect("cad img");
    img_c.save(out_dir.join("batch4_flanged_collar_pipe.png")).expect("save cad png");
}
