use glam::Vec3;
use image::{ImageBuffer, RgbaImage};
use llm_runtime::tool::rig_studio::execute_rig_studio;
use render_gpu::camera::Camera3D;
use render_gpu::render_settings::NprV3Settings;
use render_gpu::renderer::RigRenderer;
use scene_core::construction::ConstructionIr;
use scene_core::style_pack::FaceLook;
use scene_core::unified_scene::UnifiedScene;
use serde_json::{json, Value};
use std::path::PathBuf;

#[tokio::test]
async fn critique_render_tool_exposes_three_metric_scoring_and_rejects_flat_blockout() {
    let tmp = std::env::temp_dir().join(format!(
        "aetheria_critic_3metric_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).expect("create tmp dir");

    let mut ref_img = RgbaImage::from_pixel(220, 220, image::Rgba([248, 249, 252, 255]));
    let mut flat_img = RgbaImage::from_pixel(220, 220, image::Rgba([248, 249, 252, 255]));
    for y in 24..196 {
        let fy = (y - 24) as f32 / 172.0;
        for x in 60..160 {
            let mut col = if fy < 0.34 {
                image::Rgba([76, 134, 68, 255])
            } else if fy < 0.67 {
                image::Rgba([218, 142, 82, 255])
            } else {
                image::Rgba([54, 72, 118, 255])
            };
            if (y - 24) % 16 == 8 || (x == 110 && fy > 0.15 && fy < 0.85) {
                col = image::Rgba([26, 20, 18, 255]);
            }
            ref_img.put_pixel(x, y, col);
            flat_img.put_pixel(x, y, image::Rgba([164, 164, 164, 255]));
        }
    }
    ref_img.save(tmp.join("ref.png")).expect("save ref");
    flat_img.save(tmp.join("flat.png")).expect("save flat");

    let ws = tmp.to_string_lossy().to_string();
    let strict_th = json!({
        "minIou": 0.78,
        "maxAspectDelta": 0.12,
        "maxSliceError": 0.10,
        "maxLandmarkError": 0.08,
        "minColorSimilarity": 0.78,
        "minInteriorEdgeSimilarity": 0.45
    });

    let bad = execute_rig_studio(
        &ws,
        &json!({
            "action": "critique_render",
            "referencePath": "ref.png",
            "renderPath": "flat.png",
            "thresholds": strict_th
        }),
    )
    .await;
    assert_eq!(bad["ok"], true, "tool call must succeed: {bad:?}");
    assert_eq!(bad["critic"]["passed"], false, "flat blockout must fail 3-metric critic: {bad:?}");
    assert!(bad["critic"]["silhouetteIoU"].as_f64().unwrap_or(0.0) > 0.95);
    assert!(bad["critic"]["colorSimilarity"].as_f64().unwrap_or(1.0) < 0.80);
    assert!(bad["critic"]["interiorEdgeSimilarity"].as_f64().unwrap_or(1.0) < 0.25);

    let ok = execute_rig_studio(
        &ws,
        &json!({
            "action": "critique_render",
            "referencePath": "ref.png",
            "renderPath": "ref.png",
            "thresholds": strict_th
        }),
    )
    .await;
    assert_eq!(ok["ok"], true);
    assert_eq!(ok["critic"]["passed"], true, "identical detailed image must pass: {ok:?}");
    assert!(ok["critic"]["colorSimilarity"].as_f64().unwrap_or(0.0) > 0.99);
    assert!(ok["critic"]["interiorEdgeSimilarity"].as_f64().unwrap_or(0.0) > 0.99);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
#[ignore]
async fn render_and_critique_ir_from_env() {
    let ir_path = std::env::var("AETHERIA_IR_JSON").expect("set AETHERIA_IR_JSON");
    let out_dir = PathBuf::from(std::env::var("AETHERIA_OUT_DIR").expect("set AETHERIA_OUT_DIR"));
    std::fs::create_dir_all(&out_dir).expect("create out_dir");

    let raw = std::fs::read_to_string(&ir_path).expect("read IR json");
    let mut doc: Value = serde_json::from_str(&raw).expect("parse raw JSON");
    let npr_opt: Option<NprV3Settings> = doc
        .as_object_mut()
        .and_then(|m| m.remove("nprV3"))
        .map(|v| serde_json::from_value(v).expect("parse nprV3 settings"));
    let face_look_opt: Option<FaceLook> = doc
        .as_object_mut()
        .and_then(|m| m.remove("faceLook"))
        .map(|v| serde_json::from_value(v).expect("parse faceLook"));
    let mat_doc_opt: Option<Value> = doc
        .as_object_mut()
        .and_then(|m| m.remove("materialDoc"));

    let ir: ConstructionIr = serde_json::from_value(doc).expect("parse ConstructionIr");
    let mut scene = UnifiedScene::from_construction_ir(&ir).expect("build UnifiedScene");
    if let Some(npr) = npr_opt {
        scene.set_lookdev_settings(npr);
    }
    if let Some(fl) = face_look_opt {
        fl.validate().expect("valid faceLook");
        scene.face_look = Some(fl);
    }
    let mut baked_count = 0usize;
    if let Some(mat_doc) = mat_doc_opt {
        let mat_json = serde_json::to_string(&mat_doc).expect("serialize materialDoc");
        scene.set_material_doc(&mat_json).expect("set materialDoc");
        baked_count = scene.bake_materials().expect("bake materials");
    }
    println!("MATERIAL_BAKE | baked_parts={baked_count}");

    let mut min_z = f64::INFINITY;
    let mut max_z = f64::NEG_INFINITY;
    let mut total_verts = 0usize;
    let mut total_faces = 0usize;
    for name in scene.session.part_names() {
        if let Ok(poly) = scene.session.get_poly_part(&name) {
            total_verts += poly.verts.len();
            total_faces += poly.faces.len();
            let bb = poly.aabb();
            min_z = min_z.min(bb.min.z);
            max_z = max_z.max(bb.max.z);
        }
    }
    let height = (max_z - min_z).max(0.1) as f32;
    let mid_y = ((min_z + max_z) * 0.5) as f32;
    let dist = height * 1.72;
    println!(
        "IR_BUILD_SUMMARY | parts={} verts={} faces={} z=[{:.3},{:.3}] height={:.3} npr={}",
        scene.session.part_names().len(),
        total_verts,
        total_faces,
        min_z,
        max_z,
        height,
        scene.npr_v3_settings.is_some()
    );

    let mut renderer = RigRenderer::new().expect("headless RigRenderer");
    let bg = [0.98_f32, 0.98, 0.99, 1.0];
    let views = [
        (
            "front",
            Vec3::new(0.0, mid_y, dist),
            Vec3::new(0.0, mid_y, 0.0),
            Vec3::new(0.22, 0.55, 0.80),
        ),
        (
            "back",
            Vec3::new(0.0, mid_y, -dist),
            Vec3::new(0.0, mid_y, 0.0),
            Vec3::new(-0.22, 0.55, -0.80),
        ),
        (
            "side",
            Vec3::new(dist, mid_y, 0.0),
            Vec3::new(0.0, mid_y, 0.0),
            Vec3::new(0.70, 0.55, 0.42),
        ),
        (
            "three_quarter",
            Vec3::new(dist * 0.54, mid_y + height * 0.12, dist * 0.85),
            Vec3::new(0.0, mid_y, 0.0),
            Vec3::new(0.35, 0.62, 0.70),
        ),
    ];

    for (label, eye, target, light) in views {
        let cam = Camera3D {
            eye,
            target,
            ..Camera3D::default()
        };
        let (_, rgba) = scene
            .render_frame_rgba(&mut renderer, 768, 768, &cam, 0.0, bg, light.normalize())
            .expect("render view");
        let img: RgbaImage = ImageBuffer::from_raw(768, 768, rgba).expect("rgba image");
        img.save(out_dir.join(format!("{label}.png")))
            .expect("save view png");
    }

    let ws = out_dir.to_string_lossy().to_string();
    let strict_th = json!({
        "minIou": 0.78,
        "maxAspectDelta": 0.12,
        "maxSliceError": 0.10,
        "maxLandmarkError": 0.08,
        "minColorSimilarity": 0.78,
        "minInteriorEdgeSimilarity": 0.45
    });

    for (env_key, render_file, tag) in [
        ("AETHERIA_REF_FRONT", "front.png", "FRONT"),
        ("AETHERIA_REF_BACK", "back.png", "BACK"),
        ("AETHERIA_REF_SIDE", "side.png", "SIDE"),
    ] {
        if let Ok(ref_src) = std::env::var(env_key) {
            let ref_copy = format!("ref_{}.png", tag.to_ascii_lowercase());
            std::fs::copy(&ref_src, out_dir.join(&ref_copy)).expect("copy ref image");
            let crit = execute_rig_studio(
                &ws,
                &json!({
                    "action": "critique_render",
                    "referencePath": ref_copy,
                    "renderPath": render_file,
                    "thresholds": strict_th
                }),
            )
            .await;
            println!(
                "CRITIC_3M_{tag} | iou={:.3} aspect_d={:+.3} max_slice={:.3} color={:.3} zones={} edge={:?} (ref_d={:.3}, ren_d={:.3}) passed={} hints={}",
                crit["critic"]["silhouetteIoU"].as_f64().unwrap_or(0.0),
                crit["critic"]["aspectDelta"].as_f64().unwrap_or(0.0),
                crit["critic"]["maxSliceError"].as_f64().unwrap_or(0.0),
                crit["critic"]["colorSimilarity"].as_f64().unwrap_or(0.0),
                crit["critic"]["zoneColorSimilarities"],
                crit["critic"]["interiorEdgeSimilarity"].as_f64(),
                crit["critic"]["refInteriorEdgeDensity"].as_f64().unwrap_or(0.0),
                crit["critic"]["renderInteriorEdgeDensity"].as_f64().unwrap_or(0.0),
                crit["critic"]["passed"],
                crit["critic"]["hints"]
            );
        }
    }

    if let Ok(old_front) = std::env::var("AETHERIA_BEFORE_FRONT") {
        std::fs::copy(&old_front, out_dir.join("before_front.png")).expect("copy before front");
        if std::env::var("AETHERIA_REF_FRONT").is_ok() {
            let crit = execute_rig_studio(
                &ws,
                &json!({
                    "action": "critique_render",
                    "referencePath": "ref_front.png",
                    "renderPath": "before_front.png",
                    "thresholds": strict_th
                }),
            )
            .await;
            println!(
                "CRITIC_3M_BEFORE_FRONT | iou={:.3} aspect_d={:+.3} max_slice={:.3} color={:.3} zones={} edge={:?} (ref_d={:.3}, ren_d={:.3}) passed={} hints={}",
                crit["critic"]["silhouetteIoU"].as_f64().unwrap_or(0.0),
                crit["critic"]["aspectDelta"].as_f64().unwrap_or(0.0),
                crit["critic"]["maxSliceError"].as_f64().unwrap_or(0.0),
                crit["critic"]["colorSimilarity"].as_f64().unwrap_or(0.0),
                crit["critic"]["zoneColorSimilarities"],
                crit["critic"]["interiorEdgeSimilarity"].as_f64(),
                crit["critic"]["refInteriorEdgeDensity"].as_f64().unwrap_or(0.0),
                crit["critic"]["renderInteriorEdgeDensity"].as_f64().unwrap_or(0.0),
                crit["critic"]["passed"],
                crit["critic"]["hints"]
            );
        }
    }
}
