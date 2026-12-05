//! End-to-End Integration Tests for Unified Image-to-3D / Image-to-Character Workflow
//! (`core/aetheria-engine/tests/unify_image_to_3d_integration.rs`).
//!
//! Covers without mocks:
//! 1. Single-view character reconstruction + explicit `Inferred`/`PartiallyOccluded` hidden geometry + Forma execution + DQS rig check
//! 2. Multi-view turnaround sheet (front + side + back panels) -> multiple IdentifiedViews + higher confidence
//! 3. Non-character workflows (`vehicle`, `building`, `furniture`) reusing the SAME Visual Understanding -> UniversalConstructionIR -> Forma pipeline
//! 4. Targeted single-component repair (`repairComponent`) updating only the target part while preserving sibling components
//! 5. Tool routing via BOTH `rig_studio(action='image_to_character' | 'image_to_asset')` AND `image_to_3d(mode='auto')`

use aetheria_engine::studio::visual_understanding::GeometryVisibility;
use aetheria_engine::tool::image_to_3d::execute_image_to_3d;
use aetheria_engine::tool::rig_studio::execute_rig_studio;
use serde_json::json;

fn draw_rect(buf: &mut [u8], w: u32, x0: u32, y0: u32, x1: u32, y1: u32, rgba: [u8; 4]) {
    for y in y0..=y1 {
        for x in x0..=x1 {
            let i = ((y * w + x) * 4) as usize;
            buf[i..i + 4].copy_from_slice(&rgba);
        }
    }
}

fn make_single_view_character_png() -> Vec<u8> {
    let (w, h) = (128u32, 256u32);
    let mut buf = vec![245u8; (w * h * 4) as usize];
    draw_rect(&mut buf, w, 48, 20, 80, 56, [245, 205, 180, 255]); // head skin
    draw_rect(&mut buf, w, 44, 14, 84, 30, [40, 62, 125, 255]); // hair crown
    draw_rect(&mut buf, w, 34, 60, 94, 128, [160, 195, 235, 255]); // torso
    draw_rect(&mut buf, w, 24, 128, 104, 178, [45, 70, 140, 255]); // flared skirt
    draw_rect(&mut buf, w, 46, 178, 58, 240, [245, 205, 180, 255]); // leg L
    draw_rect(&mut buf, w, 70, 178, 82, 240, [245, 205, 180, 255]); // leg R
    aetheria_rig::encode_rgba_png(w, h, buf).expect("encode single view png")
}

fn make_turnaround_sheet_png() -> Vec<u8> {
    let (w, h) = (384u32, 256u32);
    let mut buf = vec![245u8; (w * h * 4) as usize];
    // Panel 0 (front), Panel 1 (side), Panel 2 (back) well separated horizontally
    for cx in [64u32, 192u32, 320u32] {
        let half_w = if cx == 192 { 14 } else { 24 };
        draw_rect(&mut buf, w, cx - 14, 18, cx + 14, 52, [242, 202, 178, 255]);
        draw_rect(&mut buf, w, cx - half_w, 56, cx + half_w, 136, [65, 95, 165, 255]);
        draw_rect(&mut buf, w, cx - half_w + 4, 136, cx + half_w - 4, 240, [48, 56, 82, 255]);
    }
    aetheria_rig::encode_rgba_png(w, h, buf).expect("encode turnaround png")
}

fn make_vehicle_png() -> Vec<u8> {
    let (w, h) = (256u32, 128u32);
    let mut buf = vec![242u8; (w * h * 4) as usize];
    draw_rect(&mut buf, w, 24, 52, 232, 92, [195, 45, 45, 255]); // chassis
    draw_rect(&mut buf, w, 66, 26, 178, 54, [150, 195, 225, 255]); // cabin
    draw_rect(&mut buf, w, 46, 86, 76, 114, [35, 35, 40, 255]); // wheel 1
    draw_rect(&mut buf, w, 176, 86, 206, 114, [35, 35, 40, 255]); // wheel 2
    aetheria_rig::encode_rgba_png(w, h, buf).expect("encode vehicle png")
}

fn make_furniture_png() -> Vec<u8> {
    let (w, h) = (192u32, 160u32);
    let mut buf = vec![244u8; (w * h * 4) as usize];
    draw_rect(&mut buf, w, 24, 52, 168, 70, [145, 95, 58, 255]); // table top
    draw_rect(&mut buf, w, 34, 70, 50, 146, [110, 72, 42, 255]); // leg L
    draw_rect(&mut buf, w, 142, 70, 158, 146, [110, 72, 42, 255]); // leg R
    aetheria_rig::encode_rgba_png(w, h, buf).expect("encode furniture png")
}

#[tokio::test]
async fn unify_image_to_3d_executes_character_multiview_vehicle_furniture_repair_and_rig_dqs() {
    let tmp = std::env::temp_dir().join(format!("aetheria_unify_i23d_{}", aetheria_engine::paths::now_ms()));
    std::fs::create_dir_all(tmp.join("refs")).unwrap();
    let ws = tmp.to_string_lossy().to_string();

    std::fs::write(tmp.join("refs/char_single.png"), make_single_view_character_png()).unwrap();
    std::fs::write(tmp.join("refs/char_sheet.png"), make_turnaround_sheet_png()).unwrap();
    std::fs::write(tmp.join("refs/car.png"), make_vehicle_png()).unwrap();
    std::fs::write(tmp.join("refs/table.png"), make_furniture_png()).unwrap();

    // 1. Single-view character via `rig_studio(action='image_to_character')`
    let ch_single = execute_rig_studio(
        &ws,
        &json!({
            "action": "image_to_character",
            "inputImagePath": "refs/char_single.png",
            "outputGlbPath": "output/char_single.glb",
            "style": "anime",
            "verifyWasmPipe": true
        }),
    )
    .await;
    assert_eq!(ch_single["ok"], true, "single char failed: {ch_single}");
    assert_eq!(ch_single["geometryKernel"], "forma_core");
    assert_eq!(ch_single["wasmPipeOk"], true);
    assert_eq!(ch_single["visualUnderstanding"]["hasMultiView"], false);
    assert!(
        !ch_single["visualUnderstanding"]["uncertaintyNotes"].as_array().unwrap().is_empty(),
        "single view must declare inferred back/depth regions explicitly"
    );
    let hair_back_vis = ch_single["visualUnderstanding"]["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "hair_back")
        .and_then(|c| serde_json::from_value::<GeometryVisibility>(c["visibility"].clone()).ok());
    assert_eq!(hair_back_vis, Some(GeometryVisibility::Inferred));
    assert_eq!(ch_single["validation"]["watertight"], true);
    assert_eq!(ch_single["validation"]["nonManifoldEdges"], 0);
    assert_eq!(ch_single["validation"]["sliceability"]["passed"], true);
    assert_eq!(ch_single["rigging"]["passed"], true);
    assert!(ch_single["rigging"]["maxVertexDisplacementM"].as_f64().unwrap() > 0.02);
    assert_eq!(ch_single["rigging"]["riggedGlbVerification"]["passed"], true);
    assert_eq!(ch_single["rigging"]["riggedGlbVerification"]["skinCount"], 1);
    assert_eq!(ch_single["rigging"]["riggedGlbVerification"]["jointCount"], 22);
    assert_eq!(ch_single["rigging"]["riggedGlbVerification"]["animationCount"], 1);

    let single_glb_bytes = std::fs::read(tmp.join("output/char_single.glb")).unwrap();
    let loaded_single = aetheria_rig::gltf_model::LoadedGltfModel::load_from_bytes(
        &single_glb_bytes,
        "char_single.glb",
    )
    .expect("re-import exported rigged character GLB");
    assert_eq!(loaded_single.skins.len(), 1);
    assert_eq!(loaded_single.skins[0].joints.len(), 22);
    assert_eq!(loaded_single.skins[0].inverse_bind_matrices.len(), 22);
    assert!(!loaded_single.animations.is_empty());
    assert!(loaded_single.humanoid_map.len() >= 15);
    let total_prims: usize = loaded_single.meshes.iter().map(|m| m.primitives.len()).sum();
    assert!(total_prims >= 10, "expected multi-material anatomical primitives, got {total_prims}");
    for prim in &loaded_single.meshes[0].primitives {
        assert_eq!(prim.joints.len(), prim.positions.len());
        assert_eq!(prim.weights.len(), prim.positions.len());
        for w4 in &prim.weights {
            let sum: f32 = w4.iter().sum();
            assert!((sum - 1.0).abs() < 1e-3, "unnormalized skin weight sum {sum}");
        }
    }
    let glb_ver = aetheria_rig::rigged_glb::verify_rigged_glb_bytes(&single_glb_bytes, "char_single.glb")
        .expect("verify rigged GLB");
    assert!(glb_ver.passed && glb_ver.animated_max_displacement_m > 0.02);

    assert!(tmp.join("output/char_single.forma.pipe").is_file());

    // 2. Multi-view sheet via `image_to_3d(mode='auto')` + multimodal semanticAnnotation hook
    let ch_multi = execute_image_to_3d(
        &ws,
        &json!({
            "inputImagePath": "refs/char_sheet.png",
            "outputPath": "output/char_multi.glb",
            "category": "character",
            "workflow": "image_to_character",
            "repairComponent": "torso",
            "semanticAnnotation": {
                "poseOrientation": "turnaround_front_side_back",
                "components": [{
                    "id": "halo_crest",
                    "role": "accessory",
                    "shapeHint": "torus",
                    "colorHex": "#ffd700",
                    "dimensionsM": [0.24, 0.04, 0.24],
                    "centerM": [0.0, 1.78, 0.0],
                    "bone": "Head"
                }]
            }
        }),
    )
    .await;
    assert_eq!(ch_multi["ok"], true, "multi char failed: {ch_multi}");
    assert_eq!(ch_multi["visualUnderstanding"]["recognitionBackend"], "multimodal_vision_annotation");
    assert_eq!(ch_multi["visualUnderstanding"]["hasMultiView"], true);
    assert!(ch_multi["visualUnderstanding"]["views"].as_array().unwrap().len() >= 3);
    assert_eq!(ch_multi["repair"]["triggered"], true);
    assert_eq!(ch_multi["repair"]["repairedComponents"], json!(["torso"]));
    assert!(ch_multi["repair"]["untouchedComponents"].as_u64().unwrap() >= 8);
    assert_eq!(ch_multi["rigging"]["passed"], true);
    assert_eq!(ch_multi["rigging"]["riggedGlbVerification"]["passed"], true);
    let multi_glb_bytes = std::fs::read(tmp.join("output/char_multi.glb")).unwrap();
    let multi_ver = aetheria_rig::rigged_glb::verify_rigged_glb_bytes(&multi_glb_bytes, "char_multi.glb")
        .expect("re-import char_multi rigged GLB");
    assert!(multi_ver.passed && multi_ver.skin_count == 1 && multi_ver.animation_count == 1);

    // 3. Vehicle & Furniture via unified `rig_studio(action='image_to_asset')` (no humanoid hardcoding)
    let car_res = execute_rig_studio(
        &ws,
        &json!({
            "action": "image_to_asset",
            "inputImagePath": "refs/car.png",
            "outputGlbPath": "output/car.glb",
            "category": "vehicle",
            "verifyWasmPipe": true
        }),
    )
    .await;
    assert_eq!(car_res["ok"], true, "vehicle workflow failed: {car_res}");
    assert_eq!(car_res["assetCategory"], "vehicle");
    assert_eq!(car_res["wasmPipeOk"], true);
    assert!(car_res["rigging"].is_null());
    assert_eq!(car_res["validation"]["watertight"], true);
    assert!(tmp.join("output/car.glb").is_file());

    let table_res = execute_rig_studio(
        &ws,
        &json!({
            "action": "image_to_asset",
            "inputImagePath": "refs/table.png",
            "outputGlbPath": "output/table.glb",
            "category": "furniture",
            "verifyWasmPipe": true
        }),
    )
    .await;
    assert_eq!(table_res["ok"], true, "furniture workflow failed: {table_res}");
    assert_eq!(table_res["assetCategory"], "furniture");
    assert_eq!(table_res["wasmPipeOk"], true);
    assert!(tmp.join("output/table.glb").is_file());

    let _ = std::fs::remove_dir_all(&tmp);
}
