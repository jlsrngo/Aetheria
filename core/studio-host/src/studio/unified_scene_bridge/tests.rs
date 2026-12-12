use crate::handle_local_request;
use crate::server_auth::server_auth_header;
use base64::Engine as _;

fn json_auth_headers() -> Vec<(String, String)> {
    vec![
        ("authorization".to_string(), server_auth_header()),
        ("content-type".to_string(), "application/json".to_string()),
    ]
}

#[tokio::test]
async fn unified_studio_http_build_evaluate_render_export_and_isolation() {
    // 0. Production guard: missing `constructionIr` without `useDemoFixture: true` MUST be rejected
    // (zero silent fallback to hardcoded canonical humanoid).
    let missing_ir_payload = serde_json::json!({
        "objectId": "studio_hero",
        "conditionTorso": true,
        "bakeMaterials": false
    });
    let (st_missing, _, body_missing) = handle_local_request(
        "POST",
        "/api/studio/unified/build",
        json_auth_headers(),
        Some(missing_ir_payload.to_string().into_bytes()),
    )
    .await;
    assert_eq!(
        st_missing,
        400,
        "production build without constructionIr must return 400: {}",
        String::from_utf8_lossy(&body_missing)
    );
    let err_json: serde_json::Value = serde_json::from_slice(&body_missing).unwrap();
    assert_eq!(err_json["success"], false);
    assert!(
        err_json["error"]
            .as_str()
            .unwrap_or("")
            .contains("constructionIr"),
        "error must explicitly mention missing constructionIr: {err_json}"
    );

    // 0b. Production build with an explicit non-humanoid ConstructionIr succeeds with exact custom parts
    // and does NOT inject a default humanoid walk sequence.
    let custom_ir_payload = serde_json::json!({
        "objectId": "studio_beacon",
        "bakeMaterials": false,
        "constructionIr": {
            "objectId": "studio_beacon",
            "description": "Custom 2-part geometric beacon",
            "unit": "m",
            "materials": {
                "alloy": { "color": [0.7, 0.72, 0.78], "metallic": 0.85, "roughness": 0.25 }
            },
            "components": [
                {
                    "id": "base",
                    "role": "base",
                    "geometry": { "kind": "primitive", "primitive": "cylinder", "dims": [0.35, 0.35, 0.20], "segments": 16 },
                    "placement": { "mode": "absolute", "position": [0.0, 0.0, 0.10] },
                    "material": "alloy",
                    "rigGroup": "root"
                },
                {
                    "id": "spire",
                    "role": "spire",
                    "parent": "base",
                    "geometry": { "kind": "primitive", "primitive": { "cone": { "top_ratio": 0.2 } }, "dims": [0.18, 0.18, 0.75], "segments": 16 },
                    "placement": { "mode": "onTopOf", "target": "base", "gap": 0.0 },
                    "material": "alloy",
                    "rigGroup": "spire"
                }
            ]
        }
    });
    let (st_custom, _, body_custom) = handle_local_request(
        "POST",
        "/api/studio/unified/build",
        json_auth_headers(),
        Some(custom_ir_payload.to_string().into_bytes()),
    )
    .await;
    assert_eq!(
        st_custom,
        200,
        "custom ConstructionIr build failed: {}",
        String::from_utf8_lossy(&body_custom)
    );
    let custom_json: serde_json::Value = serde_json::from_slice(&body_custom).unwrap();
    assert_eq!(custom_json["data"]["entities"].as_array().unwrap().len(), 2);
    assert_eq!(custom_json["data"]["motionFrameCount"].as_u64().unwrap(), 0);
    assert!(custom_json["data"]["sequence"]["sequence"]
        .as_array()
        .unwrap()
        .is_empty());

    // 1. Explicit opt-in demo fixture (`useDemoFixture: true`) with Hullyeah conditioning + fast no-bake smoke
    let build_payload = serde_json::json!({
        "objectId": "studio_hero",
        "useDemoFixture": true,
        "conditionTorso": true,
        "bakeMaterials": false
    });
    let (st, _, body) = handle_local_request(
        "POST",
        "/api/studio/unified/build",
        json_auth_headers(),
        Some(build_payload.to_string().into_bytes()),
    )
    .await;
    assert_eq!(
        st,
        200,
        "build response: {}",
        String::from_utf8_lossy(&body)
    );
    let build_json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(build_json["success"], true);
    let scene_id = build_json["data"]["sceneId"].as_str().unwrap().to_string();
    assert_eq!(build_json["data"]["entities"].as_array().unwrap().len(), 17);
    assert!(build_json["data"]["rigHygiene"]["passed"]
        .as_bool()
        .unwrap());
    assert!(
        build_json["data"]["rigHygiene"]["boneCount"]
            .as_u64()
            .unwrap()
            >= 14
    );
    assert!(
        build_json["data"]["rigHygiene"]["bindingCount"]
            .as_u64()
            .unwrap()
            >= 15
    );
    assert_eq!(
        build_json["data"]["rigHygiene"]["nonUnitWeightVertices"]
            .as_u64()
            .unwrap(),
        0
    );
    let torso_ent = build_json["data"]["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == "torso")
        .expect("torso entity");
    assert!(
        torso_ent["conditioningProvenance"]["outputVerts"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert!(torso_ent["conditioningProvenance"]["preservedUvs"].is_boolean());
    assert_eq!(
        torso_ent["conditioningProvenance"]["preservedMaterials"],
        true
    );
    assert_eq!(
        build_json["data"]["clothBindings"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(build_json["data"]["clothBindings"][0]["entityId"], "cloak");
    assert!(!build_json["data"]["clothBindings"][0]["pinnedVertices"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(!build_json["data"]["clothBindings"][0]["restPositionsYup"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(!build_json["data"]["clothBindings"][0]["indices"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(
        !build_json["data"]["sequence"]["sequence"]
            .as_array()
            .unwrap()
            .is_empty(),
        "build response must return active compiled CharacterActionSequence"
    );
    let cloak_y0 = build_json["data"]["clothBindings"][0]["restPositionsYup"][0][1]
        .as_f64()
        .unwrap();

    // 2. Evaluate at t=0.0 and t=1.5 with Jolt physics + XPBD cloth stepping
    let eval_payload = serde_json::json!({
        "sceneId": scene_id,
        "timeS": 1.5,
        "stepPhysics": true,
        "stepCloth": true,
        "horizontalVel": [0.0, 0.0, 0.8]
    });
    let (st, _, body) = handle_local_request(
        "POST",
        "/api/studio/unified/evaluate",
        json_auth_headers(),
        Some(eval_payload.to_string().into_bytes()),
    )
    .await;
    assert_eq!(
        st,
        200,
        "evaluate response: {}",
        String::from_utf8_lossy(&body)
    );
    let eval_json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(eval_json["success"], true);
    assert_eq!(eval_json["data"]["partCount"], 17);
    assert!(eval_json["data"]["bonePoses"]["root"].is_object());
    assert!(eval_json["data"]["clothMaxDisplacement"].as_f64().unwrap() > 0.0);
    assert!(!eval_json["data"]["bodyCapsules"]
        .as_array()
        .unwrap()
        .is_empty());

    // 3. Render PNG preview frame via wgpu backend
    let render_payload = serde_json::json!({
        "sceneId": scene_id,
        "timeS": 1.5,
        "width": 128,
        "height": 128,
        "backend": "wgpu",
        "cameraOrbitDeg": 20.0
    });
    let (st, _, body) = handle_local_request(
        "POST",
        "/api/studio/unified/render",
        json_auth_headers(),
        Some(render_payload.to_string().into_bytes()),
    )
    .await;
    assert_eq!(
        st,
        200,
        "render response: {}",
        String::from_utf8_lossy(&body)
    );
    let render_json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(render_json["success"], true);
    let png_bytes = base64::engine::general_purpose::STANDARD
        .decode(render_json["data"]["pngBase64"].as_str().unwrap())
        .unwrap();
    assert_eq!(&png_bytes[0..4], b"\x89PNG");

    // 3b. Render second frame via cached RigRenderer to prove device reuse works cleanly
    let render_payload_2 = serde_json::json!({
        "sceneId": scene_id,
        "timeS": 2.0,
        "width": 128,
        "height": 128,
        "backend": "wgpu",
        "cameraOrbitDeg": -25.0
    });
    let (st2, _, body2) = handle_local_request(
        "POST",
        "/api/studio/unified/render",
        json_auth_headers(),
        Some(render_payload_2.to_string().into_bytes()),
    )
    .await;
    assert_eq!(
        st2,
        200,
        "second render response: {}",
        String::from_utf8_lossy(&body2)
    );
    let render_json_2: serde_json::Value = serde_json::from_slice(&body2).unwrap();
    let png_bytes_2 = base64::engine::general_purpose::STANDARD
        .decode(render_json_2["data"]["pngBase64"].as_str().unwrap())
        .unwrap();
    assert_eq!(&png_bytes_2[0..4], b"\x89PNG");
    assert_ne!(
        png_bytes, png_bytes_2,
        "second camera angle/time frame must differ"
    );

    // 3c. Interactive 3D ray picking at viewport center hits a character part
    let pick_payload = serde_json::json!({
        "sceneId": scene_id,
        "timeS": 0.0,
        "u": 0.5,
        "v": 0.5,
        "aspect": 1.0,
        "cameraOrbitDeg": 0.0,
        "cameraPitchDeg": 5.0,
        "cameraDistance": 3.0,
        "cameraPan": [0.0, 0.0]
    });
    let (st_pick, _, body_pick) = handle_local_request(
        "POST",
        "/api/studio/unified/pick",
        json_auth_headers(),
        Some(pick_payload.to_string().into_bytes()),
    )
    .await;
    assert_eq!(
        st_pick,
        200,
        "pick response: {}",
        String::from_utf8_lossy(&body_pick)
    );
    let pick_json: serde_json::Value = serde_json::from_slice(&body_pick).unwrap();
    assert!(
        pick_json["data"]["entityId"].as_str().is_some(),
        "center viewport ray must pick a 3D character entity: {pick_json}"
    );

    // 3d. Live Transform Gizmo (resyncs XPBD cloth!) + Material ORM Re-Bake (with UV unwrap)
    let edit_payload = serde_json::json!({
        "sceneId": scene_id,
        "entityId": "cloak",
        "translate": [0.0, 0.12, 0.0],
        "material": {
            "baseColor": [0.15, 0.45, 0.82],
            "metallic": 0.80,
            "roughness": 0.25,
            "preset": "draped_weave"
        },
        "rebakeMaterial": true
    });
    let (st_edit, _, body_edit) = handle_local_request(
        "POST",
        "/api/studio/unified/edit",
        json_auth_headers(),
        Some(edit_payload.to_string().into_bytes()),
    )
    .await;
    assert_eq!(
        st_edit,
        200,
        "edit response: {}",
        String::from_utf8_lossy(&body_edit)
    );
    let edit_json: serde_json::Value = serde_json::from_slice(&body_edit).unwrap();
    let cloak_after = edit_json["data"]["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == "cloak")
        .expect("cloak entity after edit");
    assert!(cloak_after["meshRevision"].as_u64().unwrap() >= 2);
    assert!((cloak_after["roughness"].as_f64().unwrap() - 0.25).abs() < 1e-3);
    assert_eq!(cloak_after["hasBakedMaterial"], true);
    let cloak_y1 = edit_json["data"]["clothBindings"][0]["restPositionsYup"][0][1]
        .as_f64()
        .unwrap();
    assert!(
        (cloak_y1 - cloak_y0 - 0.12).abs() < 0.02,
        "Transform gizmo on cloth entity must resync XPBD/ClothBindingSpec rest mesh (y0={cloak_y0:.3}, y1={cloak_y1:.3})"
    );
    // Verify baked ORM map channels G (roughness ~0.25) & B (metallic ~0.80) reflect Material Inspector overrides
    {
        let reg = super::scene_registry().lock().unwrap();
        let sc = reg.get(&scene_id).unwrap();
        let (maps, _) = sc.baked_materials.get("cloak").expect("rebaked cloak maps");
        let n = (maps.orm.pixels.len() / 4).max(1) as f32;
        let mean_g: f32 = maps
            .orm
            .pixels
            .chunks_exact(4)
            .map(|p| p[1] as f32 / 255.0)
            .sum::<f32>()
            / n;
        let mean_b: f32 = maps
            .orm
            .pixels
            .chunks_exact(4)
            .map(|p| p[2] as f32 / 255.0)
            .sum::<f32>()
            / n;
        assert!(
            (mean_g - 0.25).abs() < 0.08,
            "ORM roughness channel must reflect edit (mean_g={mean_g:.3})"
        );
        assert!(
            (mean_b - 0.80).abs() < 0.08,
            "ORM metallic channel must reflect edit (mean_b={mean_b:.3})"
        );
    }

    // 3e. Evaluated mesh snapshot for 60fps client-side WebGL2 + live tinyNeDO viewport
    let mesh_payload = serde_json::json!({
        "sceneId": scene_id,
        "timeS": 1.2
    });
    let (st_mesh, _, body_mesh) = handle_local_request(
        "POST",
        "/api/studio/unified/mesh",
        json_auth_headers(),
        Some(mesh_payload.to_string().into_bytes()),
    )
    .await;
    assert_eq!(
        st_mesh,
        200,
        "mesh response: {}",
        String::from_utf8_lossy(&body_mesh)
    );
    let mesh_json: serde_json::Value = serde_json::from_slice(&body_mesh).unwrap();
    let mesh_parts = mesh_json["data"]["parts"].as_array().unwrap();
    assert_eq!(mesh_parts.len(), 17);
    let cloak_mesh = mesh_parts
        .iter()
        .find(|p| p["id"] == "cloak")
        .expect("cloak mesh part");
    assert_eq!(cloak_mesh["isCloth"], true);
    assert!(!cloak_mesh["positions"].as_array().unwrap().is_empty());
    assert!(!mesh_json["data"]["clothPinTargets"]["cloak"]
        .as_array()
        .unwrap()
        .is_empty());

    // 3f. Transparent background PNG (`MVC §2.6`), per-bone keyframe track (`MVC §2.7`), and Jolt Ragdoll toggle (`MVC §2.4`)
    let tr_payload = serde_json::json!({
        "sceneId": scene_id,
        "timeS": 0.5,
        "width": 96,
        "height": 96,
        "backend": "wgpu",
        "transparentBackground": true
    });
    let (st_tr, _, body_tr) = handle_local_request(
        "POST",
        "/api/studio/unified/render",
        json_auth_headers(),
        Some(tr_payload.to_string().into_bytes()),
    )
    .await;
    assert_eq!(
        st_tr,
        200,
        "transparent render response: {}",
        String::from_utf8_lossy(&body_tr)
    );
    let tr_json: serde_json::Value = serde_json::from_slice(&body_tr).unwrap();
    let tr_png = base64::engine::general_purpose::STANDARD
        .decode(tr_json["data"]["pngBase64"].as_str().unwrap())
        .unwrap();
    let (_tr_w, _tr_h, tr_rgba) =
        render_gpu::decode_rgba_image(&tr_png).expect("decode transparent PNG");
    assert_eq!(
        tr_rgba[3], 0,
        "transparentBackground=true must produce alpha=0 background pixels"
    );
    assert!(
        tr_rgba.chunks_exact(4).any(|p| p[3] == 255),
        "transparentBackground=true must keep opaque character foreground pixels"
    );

    let kf_rag_payload = serde_json::json!({
        "sceneId": scene_id,
        "boneKeyframes": [
            { "bone": "head", "timeS": 0.0, "rotationDeg": [0.0, 0.0, 0.0] },
            { "bone": "head", "timeS": 1.0, "rotationDeg": [0.0, 0.0, 42.0] }
        ],
        "ragdollEnabled": true
    });
    let (st_kr, _, body_kr) = handle_local_request(
        "POST",
        "/api/studio/unified/edit",
        json_auth_headers(),
        Some(kf_rag_payload.to_string().into_bytes()),
    )
    .await;
    assert_eq!(
        st_kr,
        200,
        "ragdoll+keyframe edit: {}",
        String::from_utf8_lossy(&body_kr)
    );
    let kr_json: serde_json::Value = serde_json::from_slice(&body_kr).unwrap();
    assert_eq!(kr_json["data"]["ragdollEnabled"], true);
    assert!(kr_json["data"]["ragdollBodyCount"].as_u64().unwrap() >= 12);
    assert_eq!(
        kr_json["data"]["boneKeyframes"].as_array().unwrap().len(),
        2
    );

    let eval_rag_payload = serde_json::json!({
        "sceneId": scene_id,
        "timeS": 1.0,
        "stepPhysics": true,
        "stepCloth": false
    });
    let (st_er, _, body_er) = handle_local_request(
        "POST",
        "/api/studio/unified/evaluate",
        json_auth_headers(),
        Some(eval_rag_payload.to_string().into_bytes()),
    )
    .await;
    assert_eq!(st_er, 200);
    let er_json: serde_json::Value = serde_json::from_slice(&body_er).unwrap();
    assert_eq!(er_json["data"]["ragdollEnabled"], true);

    // Disable ragdoll before exporting rigged rest GLB
    let dis_rag_payload = serde_json::json!({
        "sceneId": scene_id,
        "ragdollEnabled": false
    });
    let (st_dr, _, _) = handle_local_request(
        "POST",
        "/api/studio/unified/edit",
        json_auth_headers(),
        Some(dis_rag_payload.to_string().into_bytes()),
    )
    .await;
    assert_eq!(st_dr, 200);

    // 3f. Extended viewport sculpt (falloff + cavity automask + persistent session) + face-set extract + landmark retopo
    let brush_extract_payload = serde_json::json!({
        "sceneId": scene_id,
        "entityId": "cloak",
        "rebakeMaterial": false,
        "brush": {
            "mode": "sculpt",
            "hitPoint": [0.0, 0.9, -0.15],
            "radius": 0.25,
            "strength": 0.5,
            "sculptKind": "clay_strips",
            "falloff": "smoothstep",
            "cavityAutomask": 0.25,
            "cavityInvert": false
        },
        "extractFaceSet": {
            "setIds": [0],
            "targetEntityId": "cloak_fs0"
        }
    });
    let (st_bx, _, body_bx) = handle_local_request(
        "POST",
        "/api/studio/unified/edit",
        json_auth_headers(),
        Some(brush_extract_payload.to_string().into_bytes()),
    )
    .await;
    assert_eq!(
        st_bx,
        200,
        "extended brush/extract failed: {}",
        String::from_utf8_lossy(&body_bx)
    );
    let bx_json: serde_json::Value = serde_json::from_slice(&body_bx).unwrap();
    assert!(
        bx_json["data"]["entities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["id"] == "cloak_fs0"),
        "extractFaceSet must register new entity 'cloak_fs0'"
    );

    let retopo_payload = serde_json::json!({
        "sceneId": scene_id,
        "entityId": "cloak_fs0",
        "rebakeMaterial": false,
        "retopoLandmarks": {
            "curves": [[[0.0, 0.9, -0.15], [0.1, 0.9, -0.15]]],
            "maxAngleDeg": 45.0,
            "retopo": false
        }
    });
    let (st_rt, _, body_rt) = handle_local_request(
        "POST",
        "/api/studio/unified/edit",
        json_auth_headers(),
        Some(retopo_payload.to_string().into_bytes()),
    )
    .await;
    assert_eq!(
        st_rt,
        200,
        "retopoLandmarks failed: {}",
        String::from_utf8_lossy(&body_rt)
    );
    // Audit Fase 1: HTTP 200 alone is not evidence the retopo ran. The
    // edit must report success and bump cloak_fs0's meshRevision exactly
    // once (retopologize_entity_with_landmarks -> update_part_geometry).
    let rt_json: serde_json::Value = serde_json::from_slice(&body_rt).unwrap();
    assert_eq!(
        rt_json["success"], true,
        "retopoLandmarks response must succeed: {}",
        String::from_utf8_lossy(&body_rt)
    );
    let rev_before = bx_json["data"]["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == "cloak_fs0")
        .expect("cloak_fs0 before retopo")["meshRevision"]
        .as_u64()
        .expect("meshRevision before retopo");
    let rev_after = rt_json["data"]["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == "cloak_fs0")
        .expect("cloak_fs0 after retopo")["meshRevision"]
        .as_u64()
        .expect("meshRevision after retopo");
    assert_eq!(
        rev_after,
        rev_before + 1,
        "retopoLandmarks must bump meshRevision exactly once ({rev_before} -> {rev_after})"
    );

    // 4. Export validated GLB bytes
    let export_payload = serde_json::json!({
        "sceneId": scene_id,
        "format": "glb"
    });
    let (st, _, body) = handle_local_request(
        "POST",
        "/api/studio/unified/export",
        json_auth_headers(),
        Some(export_payload.to_string().into_bytes()),
    )
    .await;
    assert_eq!(
        st,
        200,
        "export response: {}",
        String::from_utf8_lossy(&body)
    );
    let export_json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(export_json["success"], true);
    assert_eq!(export_json["data"]["validated"], true);
    let glb_bytes = base64::engine::general_purpose::STANDARD
        .decode(export_json["data"]["glbBase64"].as_str().unwrap())
        .unwrap();
    assert_eq!(&glb_bytes[0..4], b"glTF");

    // 5. Workspace isolation check: path traversal must be rejected with HTTP 403
    let tmp_ws = std::env::temp_dir().join("aetheria_unified_export_test_ws");
    let _ = std::fs::create_dir_all(&tmp_ws);
    let escape_payload = serde_json::json!({
        "sceneId": scene_id,
        "format": "glb",
        "workspaceDir": tmp_ws.to_string_lossy(),
        "outputPath": "../escaped_character.glb"
    });
    let (st, _, _body) = handle_local_request(
        "POST",
        "/api/studio/unified/export",
        json_auth_headers(),
        Some(escape_payload.to_string().into_bytes()),
    )
    .await;
    assert_eq!(st, 403, "workspace escape must be rejected with 403");

    // 6. Valid isolated export inside tmp workspace succeeds
    let safe_payload = serde_json::json!({
        "sceneId": scene_id,
        "format": "glb",
        "workspaceDir": tmp_ws.to_string_lossy(),
        "outputPath": "exports/hero.glb"
    });
    let (st, _, body) = handle_local_request(
        "POST",
        "/api/studio/unified/export",
        json_auth_headers(),
        Some(safe_payload.to_string().into_bytes()),
    )
    .await;
    assert_eq!(
        st,
        200,
        "safe export failed: {}",
        String::from_utf8_lossy(&body)
    );
    assert!(tmp_ws.join("exports").join("hero.glb").is_file());
    let _ = std::fs::remove_dir_all(&tmp_ws);
}
