use scene_core::construction::{
    plan_and_build, ComponentNode, ConstructionIr, GeometryIntent, MaterialSpec, SpatialRelation,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn build_parametric_ir(id: &str, builder: &str, spec: Value) -> ConstructionIr {
    let mut materials = BTreeMap::new();
    materials.insert(
        "clay".to_string(),
        MaterialSpec {
            color: [0.80, 0.70, 0.60],
            metallic: 0.0,
            roughness: 0.68,
            alpha: 1.0,
            double_sided: false,
        },
    );
    ConstructionIr {
        object_id: id.to_string(),
        description: format!("Golden parametric case {id}"),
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
            material: Some("clay".to_string()),
            rig_group: None,
        }],
        ..ConstructionIr::default()
    }
}

fn golden_cases() -> Vec<(&'static str, &'static str, Value)> {
    vec![
        (
            "flat_default",
            "head_form",
            json!({
                "height": 0.24,
                "width_ratio": 0.74,
                "depth_ratio": 0.80,
                "sub": 4
            }),
        ),
        (
            "morphs_mid",
            "head_bust",
            json!({
                "sub": 4,
                "base": {
                    "morphs": {
                        "scale": 1.0,
                        "jaw_width": 1.0,
                        "cheek_width": 1.0,
                        "nose_length": 1.0,
                        "nose_width": 1.0,
                        "nose_proj": 1.0,
                        "mouth_width": 1.0,
                        "lip_fullness": 1.0,
                        "brow_prominence": 1.0
                    }
                }
            }),
        ),
        (
            "morphs_clamp_low",
            "head_spec",
            json!({
                "sub": 4,
                "base": {
                    "morphs": {
                        "scale": 0.05,
                        "jaw_width": 0.10,
                        "cheek_width": 0.10,
                        "nose_length": 0.10,
                        "nose_width": 0.10,
                        "nose_proj": 0.05,
                        "mouth_width": 0.10,
                        "lip_fullness": 0.05,
                        "brow_prominence": -1.0
                    }
                }
            }),
        ),
        (
            "morphs_clamp_high",
            "head_form",
            json!({
                "sub": 4,
                "base": {
                    "morphs": {
                        "scale": 20.0,
                        "jaw_width": 3.0,
                        "cheek_width": 3.0,
                        "nose_length": 3.0,
                        "nose_width": 3.0,
                        "nose_proj": 3.0,
                        "mouth_width": 3.0,
                        "lip_fullness": 5.0,
                        "brow_prominence": 5.0
                    }
                }
            }),
        ),
        (
            "mixed_flat_and_morphs",
            "head_form",
            json!({
                "chin_width": 0.48,
                "eye_line": 0.54,
                "sub": 4,
                "base": {
                    "morphs": {
                        "scale": 1.10,
                        "jaw_width": 1.25,
                        "cheek_width": 1.15
                    }
                }
            }),
        ),
        (
            "stylized_narrow",
            "head_bust",
            json!({
                "sub": 4,
                "base": {
                    "morphs": {
                        "scale": 1.20,
                        "jaw_width": 0.72,
                        "cheek_width": 0.85,
                        "nose_length": 1.25,
                        "nose_width": 0.80,
                        "nose_proj": 1.15,
                        "mouth_width": 0.85,
                        "lip_fullness": 1.30,
                        "brow_prominence": 0.60
                    }
                }
            }),
        ),
    ]
}

#[test]
fn parametric_spec_golden_hashes_verts_and_bounds_are_lossless() {
    let expected: &[(&str, &str, usize, usize, [f64; 3], [f64; 3])] = &[
        (
            "flat_default",
            "42b819ffeb162c3d",
            1538,
            1536,
            [-0.08968561167211762, -0.10748825045475524, -0.11675930353476018],
            [0.08968561167211762, 0.07608257468316527, 0.12],
        ),
        (
            "morphs_mid",
            "e16f94e78170dad9",
            1538,
            1536,
            [-0.08968554170660975, -0.1074765794022339, -0.11675930353476018],
            [0.08968554170660975, 0.07608257468316527, 0.12],
        ),
        (
            "morphs_clamp_low",
            "edc185bc1aadc2af",
            1538,
            1536,
            [-0.018684063473949714, -0.020504171836411896, -0.02432485490307504],
            [0.018684063473949714, 0.015850536392326104, 0.025],
        ),
        (
            "morphs_clamp_high",
            "6736209d1c0d41af",
            1538,
            1536,
            [-0.7474095219993646, -1.0376725855612636, -0.9729941961230014],
            [0.7474095219993646, 0.634021455693044, 1.0],
        ),
        (
            "mixed_flat_and_morphs",
            "1f518b9e8d9c92f3",
            1538,
            1536,
            [-0.0986614844554441, -0.1217146774263488, -0.128035622952495],
            [0.0986614844554441, 0.08364818090591933, 0.132],
        ),
        (
            "stylized_narrow",
            "6e5b596fe26ee8a2",
            1538,
            1536,
            [-0.1076212461199189, -0.13461647195396406, -0.1401111642417122],
            [0.1076212461199189, 0.09129908961979834, 0.144],
        ),
    ];

    let cases = golden_cases();
    assert_eq!(cases.len(), expected.len());
    for ((name, builder, spec), &(exp_name, exp_hash, exp_verts, exp_faces, exp_min, exp_max)) in
        cases.into_iter().zip(expected.iter())
    {
        assert_eq!(name, exp_name);
        let ir = build_parametric_ir(name, builder, spec);
        let (res, _) = plan_and_build(&ir).expect("plan_and_build golden case");
        let q = res.part_qualities.get("subject").expect("subject quality");
        assert!(q.invariants.watertight, "{name} must be watertight");
        assert_eq!(
            q.deterministic_hash, exp_hash,
            "vertex/mesh hash drift on {name}: got {}, expected {exp_hash}",
            q.deterministic_hash
        );
        assert_eq!(q.invariants.verts, exp_verts, "vert count drift on {name}");
        assert_eq!(q.invariants.faces, exp_faces, "face count drift on {name}");
        for k in 0..3 {
            assert!(
                (q.invariants.bbox_min[k] - exp_min[k]).abs() <= 1e-12,
                "bbox_min[{k}] drift on {name}: {} vs {}",
                q.invariants.bbox_min[k],
                exp_min[k]
            );
            assert!(
                (q.invariants.bbox_max[k] - exp_max[k]).abs() <= 1e-12,
                "bbox_max[{k}] drift on {name}: {} vs {}",
                q.invariants.bbox_max[k],
                exp_max[k]
            );
        }
    }
}

#[test]
#[ignore]
fn render_k1_head_specs() {
    use glam::Vec3;
    use image::{ImageBuffer, RgbaImage};
    use render_gpu::camera::Camera3D;
    use render_gpu::renderer::RigRenderer;
    use scene_core::unified_scene::UnifiedScene;

    let out_dir = std::env::var("AETHERIA_K1_RENDER_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir().join("k1_evidence"));
    let tag = std::env::var("AETHERIA_K1_TAG").unwrap_or_else(|_| "before".into());
    std::fs::create_dir_all(&out_dir).expect("create render dir");

    let mut renderer = RigRenderer::new().expect("headless RigRenderer");
    let bg = [0.11, 0.13, 0.17, 1.0];
    let light = Vec3::new(0.45, 0.55, 0.80).normalize();
    let w = 480u32;
    let h = 480u32;

    let selected = ["flat_default", "mixed_flat_and_morphs", "stylized_narrow"];
    for (name, builder, spec) in golden_cases() {
        if !selected.contains(&name) {
            continue;
        }
        let ir = build_parametric_ir(name, builder, spec);
        let scene = UnifiedScene::from_construction_ir(&ir).expect("unified scene");
        let res = scene.construction_result.as_ref().expect("result");
        let q = res.part_qualities.get("subject").expect("quality");
        let size = q.invariants.size;
        let max_s = size[0].max(size[1]).max(size[2]) as f32;
        let cam = Camera3D {
            eye: Vec3::new(max_s * 0.65, max_s * 0.10, max_s * 2.15),
            target: Vec3::new(0.0, 0.0, 0.0),
            ..Camera3D::default()
        };
        let (_, rgba) = scene
            .render_frame_rgba(&mut renderer, w, h, &cam, 0.0, bg, light)
            .expect("render");
        let img: RgbaImage = ImageBuffer::from_raw(w, h, rgba).expect("img");
        img.save(out_dir.join(format!("k1_{name}_{tag}.png")))
            .expect("save png");
    }
}
