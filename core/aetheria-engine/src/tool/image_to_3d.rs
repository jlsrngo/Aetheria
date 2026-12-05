//! Agent tool `image_to_3d` (AI Artist Workflow Coordinator):
//! Bridges workspace raster image(s) through Aetheria's unified Visual Understanding ->
//! `UniversalConstructionIR` -> Forma single geometry engine + Aetheria DQS rigging pipeline.
//! All 3D geometry construction runs strictly through Forma (no external HTTP sidecar GLB bypass).

use serde_json::{json, Value};
use std::path::Path;

use crate::paths::contains_path;
use crate::studio::image_to_3d_workflow::{
    build_workflow_provenance_json, execute_image_to_3d_workflow, ImageTo3dWorkflowRequest,
};
use crate::tool::path_guard::{resolve_isolated_path, resolve_writable_isolated_path};

pub fn image_to_3d_tool_definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "image_to_3d",
            "description": "AI Artist Image-to-3D & Image-to-Character workflow tool. Runs Visual Understanding -> Universal Construction IR -> Forma single-source geometry execution + quantitative QA + targeted repair + Aetheria DQS rigging + GLB export.",
            "parameters": {
                "type": "object",
                "properties": {
                    "inputImagePath": {
                        "type": "string",
                        "description": "Workspace-relative path to the source PNG/JPG image or turnaround sheet."
                    },
                    "imagePath": {
                        "type": "string",
                        "description": "Alias for `inputImagePath`."
                    },
                    "outputPath": {
                        "type": "string",
                        "description": "Workspace-relative output `.glb` path (default: `assets/models/reconstructed.glb`)."
                    },
                    "outputGlbPath": {
                        "type": "string",
                        "description": "Alias for `outputPath`."
                    },
                    "previewOutPath": {
                        "type": "string",
                        "description": "Optional workspace-relative preview PNG path rendered from the Forma assembly."
                    },
                    "category": {
                        "type": "string",
                        "enum": ["character", "vehicle", "building", "furniture", "mechanical", "generic"],
                        "description": "Optional semantic asset category hint (`character` default when `image_to_character` workflow)."
                    },
                    "workflow": {
                        "type": "string",
                        "description": "Workflow identifier (`image_to_character`, `image_to_asset`, or `image_to_3d`)."
                    },
                    "mode": {
                        "type": "string",
                        "enum": ["auto", "forma_workflow"],
                        "description": "Execution mode: `auto` or `forma_workflow` (both run Visual Understanding -> Universal Construction IR -> Forma Engine)."
                    },
                    "prompt": {
                        "type": "string",
                        "description": "Optional text prompt hint guiding semantic decomposition."
                    },
                    "semanticAnnotation": {
                        "type": "object",
                        "description": "Optional structured multimodal vision annotation JSON (`category`, `poseOrientation`, `components`) to enrich visual understanding."
                    },
                    "style": {
                        "type": "string",
                        "description": "Optional character proportion/style hint (`anime`, `chibi`, `hero`)."
                    },
                    "enableRig": {
                        "type": "boolean",
                        "description": "Verify WorldSkeleton + auto_weight + DQS skinning compatibility (default true for character)."
                    },
                    "verifyWasmPipe": {
                        "type": "boolean",
                        "description": "Verify generated `UniversalConstructionIR::to_forma_pipe()` script via `forma-lang` Pipe evaluator."
                    },
                    "repairComponent": {
                        "type": "string",
                        "description": "Optional target component ID for targeted single-part repair."
                    },
                    "bakeTurnaround": {
                        "type": "boolean",
                        "description": "When true, immediately bakes the reconstructed GLB into an orthographic N-angle sprite atlas + QA report."
                    },
                    "frameCount": {
                        "type": "integer",
                        "description": "Turnaround angle count when `bakeTurnaround=true` (4..64, default 8)."
                    }
                },
                "required": ["inputImagePath"]
            }
        }
    })
}

/// Shared unified execution entrypoint used by `image_to_3d` and `rig_studio(action='image_to_character' | 'image_to_asset')`.
pub async fn execute_unified_image_to_3d(
    workspace_dir: &str,
    args: &Value,
    default_workflow: &str,
    default_category: Option<&str>,
) -> Value {
    let input_rel = args
        .get("inputImagePath")
        .or_else(|| args.get("imagePath"))
        .or_else(|| args.get("input_image_path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if input_rel.is_empty() {
        return json!({
            "ok": false,
            "errorCode": "MISSING_IMAGE_PATH",
            "error": "[PERIKSA] Diperlukan `inputImagePath` (atau `imagePath`) relatif di dalam workspace."
        });
    }
    let output_rel = args
        .get("outputGlbPath")
        .or_else(|| args.get("outputPath"))
        .or_else(|| args.get("output_path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("assets/models/reconstructed.glb");

    let ws_root = Path::new(workspace_dir);
    let in_full = match resolve_isolated_path(workspace_dir, input_rel) {
        Ok(p) if contains_path(ws_root, &p) => p,
        Ok(_) => return json!({ "ok": false, "errorCode": "PATH_ISOLATION_ERROR", "error": format!("inputImagePath '{}' escapes isolated workspace", input_rel) }),
        Err(e) => return json!({ "ok": false, "errorCode": "PATH_ISOLATION_ERROR", "error": e }),
    };
    let out_full = match resolve_writable_isolated_path(workspace_dir, output_rel) {
        Ok(p) if contains_path(ws_root, &p) => p,
        Ok(_) => return json!({ "ok": false, "errorCode": "PATH_ISOLATION_ERROR", "error": format!("outputPath '{}' escapes isolated workspace", output_rel) }),
        Err(e) => return json!({ "ok": false, "errorCode": "PATH_ISOLATION_ERROR", "error": e }),
    };

    let preview_rel = args
        .get("previewOutPath")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let preview_abs = match preview_rel {
        Some(rel) => match resolve_writable_isolated_path(workspace_dir, rel) {
            Ok(p) if contains_path(ws_root, &p) => Some((rel.to_string(), p)),
            Ok(_) => return json!({ "ok": false, "errorCode": "PATH_ISOLATION_ERROR", "error": format!("previewOutPath '{}' escapes isolated workspace", rel) }),
            Err(e) => return json!({ "ok": false, "errorCode": "PATH_ISOLATION_ERROR", "error": e }),
        },
        None => None,
    };

    let image_bytes = match tokio::fs::read(&in_full).await {
        Ok(b) if !b.is_empty() => b,
        Ok(_) => return json!({ "ok": false, "errorCode": "EMPTY_IMAGE", "error": "[PERIKSA] File image input kosong." }),
        Err(e) => return json!({ "ok": false, "errorCode": "IMAGE_READ_ERROR", "error": format!("Gagal membaca inputImagePath '{}': {}", input_rel, e) }),
    };

    let stem = in_full
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("asset");
    let category_hint = args
        .get("category")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| default_category.map(str::to_string));
    let workflow_hint = args
        .get("workflow")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_workflow)
        .to_string();

    let req = ImageTo3dWorkflowRequest {
        asset_name: stem.to_string(),
        image_bytes,
        input_source_label: input_rel.to_string(),
        output_glb_path: Some(output_rel.to_string()),
        preview_out_path: preview_abs.as_ref().map(|(r, _)| r.clone()),
        category_hint,
        workflow_hint: Some(workflow_hint),
        prompt_hint: args.get("prompt").and_then(Value::as_str).map(str::to_string),
        style_hint: args.get("style").and_then(Value::as_str).map(str::to_string),
        enable_rig: args.get("enableRig").and_then(Value::as_bool),
        verify_wasm_pipe: args
            .get("verifyWasmPipe")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        force_repair_component: args
            .get("repairComponent")
            .and_then(Value::as_str)
            .map(str::to_string),
        semantic_annotation: args.get("semanticAnnotation").cloned(),
    };

    let mut artifacts = match execute_image_to_3d_workflow(
        preview_abs.as_ref().map(|(_, p)| p.as_path()),
        &req,
    ) {
        Ok(a) => a,
        Err(e) => return json!({ "ok": false, "errorCode": "WORKFLOW_EXECUTION_ERROR", "error": e }),
    };

    if let Some(parent) = out_full.parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            return json!({ "ok": false, "errorCode": "WRITE_DIR_ERROR", "error": e.to_string() });
        }
    }
    if let Err(e) = std::fs::write(&out_full, &artifacts.glb_bytes) {
        return json!({ "ok": false, "errorCode": "GLB_WRITE_ERROR", "error": e.to_string() });
    }

    let ir_abs = out_full.with_extension("construction-ir.json");
    let pipe_abs = out_full.with_extension("forma.pipe");
    let prov_abs = out_full.with_extension("provenance.json");
    let ir_rel = Path::new(output_rel)
        .with_extension("construction-ir.json")
        .to_string_lossy()
        .replace('\\', "/");
    let prov_rel = Path::new(output_rel)
        .with_extension("provenance.json")
        .to_string_lossy()
        .replace('\\', "/");

    if let Ok(ir_json) = serde_json::to_string_pretty(&artifacts.report.construction_ir) {
        let _ = std::fs::write(&ir_abs, ir_json);
    }
    let _ = std::fs::write(&pipe_abs, &artifacts.report.forma_pipe_script);
    artifacts.report.construction_ir_path = Some(ir_rel);
    artifacts.report.provenance_path = Some(prov_rel);
    artifacts.report.preview_path = preview_abs.map(|(r, _)| r);

    let prov = build_workflow_provenance_json(&artifacts.report, input_rel);
    if let Ok(prov_s) = serde_json::to_string_pretty(&prov) {
        let _ = std::fs::write(&prov_abs, prov_s);
    }

    serde_json::to_value(&artifacts.report)
        .unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() }))
}

pub async fn execute_image_to_3d(workspace_dir: &str, args: &Value) -> Value {
    let mode = args
        .get("mode")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("auto")
        .to_ascii_lowercase();
    let has_sidecar_url = args
        .get("sidecarUrl")
        .or_else(|| args.get("sidecar_url"))
        .and_then(Value::as_str)
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    if mode == "sidecar" || has_sidecar_url {
        return json!({
            "ok": false,
            "errorCode": "SIDECAR_REMOVED",
            "error": "[PERIKSA] External HTTP neural sidecar GLB bypass (`mode='sidecar'` / `sidecarUrl`) telah dihapus; seluruh rekonstruksi Image-to-3D dijalankan melalui single-path Forma (`Visual Understanding -> UniversalConstructionIR -> Forma`)."
        });
    }

    let mut out = execute_unified_image_to_3d(workspace_dir, args, "image_to_character", None).await;
    if out.get("ok").and_then(Value::as_bool) == Some(true)
        && args
            .get("bakeTurnaround")
            .or_else(|| args.get("bake_turnaround"))
            .and_then(Value::as_bool)
            == Some(true)
    {
        let output_rel = out
            .get("outputGlbPath")
            .or_else(|| out.get("outputPath"))
            .and_then(Value::as_str)
            .unwrap_or("assets/models/reconstructed.glb")
            .to_string();
        let bake_args = json!({
            "action": "bake_turnaround",
            "propPath": output_rel,
            "sourceType": "image_to_3d",
            "frameCount": args.get("frameCount").cloned().unwrap_or(json!(8)),
            "ortho": true,
            "outputPrefix": "image3d_turnaround"
        });
        let baked = crate::tool::rig_studio::execute_rig_studio(workspace_dir, &bake_args).await;
        if let Some(obj) = out.as_object_mut() {
            obj.insert("turnaround".into(), baked);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn image_to_3d_blocks_traversal_rejects_removed_sidecar_and_runs_unified_forma() {
        let tmp = std::env::temp_dir().join(format!("aetheria_img3d_test_{}", crate::paths::now_ms()));
        std::fs::create_dir_all(tmp.join("img")).expect("mkdir");
        let ws = tmp.to_string_lossy().to_string();

        // 1. Traversal blocked
        let bad = execute_image_to_3d(&ws, &json!({ "inputImagePath": "../../outside.png" })).await;
        assert_eq!(bad["ok"], false);

        // 2. Removed sidecar bypass explicitly reports SIDECAR_REMOVED
        let (w, h) = (128u32, 256u32);
        let mut buf = vec![245u8; (w * h * 4) as usize];
        for y in 20..=240 {
            for x in 40..=88 {
                let i = ((y * w + x) * 4) as usize;
                buf[i..i + 4].copy_from_slice(&[70, 110, 200, 255]);
            }
        }
        let dummy_png = aetheria_rig::encode_rgba_png(w, h, buf).expect("png");
        std::fs::write(tmp.join("img/hero.png"), &dummy_png).expect("write hero");
        let rejected = execute_image_to_3d(
            &ws,
            &json!({ "inputImagePath": "img/hero.png", "mode": "sidecar" }),
        )
        .await;
        assert_eq!(rejected["ok"], false);
        assert_eq!(rejected["errorCode"], "SIDECAR_REMOVED");

        // 3. Default `mode='auto'` runs AI Artist Visual Understanding + UniversalConstructionIR + Forma + DQS Rig
        let unified = execute_image_to_3d(
            &ws,
            &json!({
                "inputImagePath": "img/hero.png",
                "outputPath": "assets/models/hero_forma.glb",
                "category": "character",
                "workflow": "image_to_character"
            }),
        )
        .await;
        assert_eq!(unified["ok"], true, "unified Forma workflow failed: {:?}", unified);
        assert_eq!(unified["honestTier"], "tier0_true_3d_forma_ai_workflow");
        assert_eq!(unified["rigging"]["passed"], true);
        assert!(tmp.join("assets/models/hero_forma.glb").is_file());
        assert!(tmp.join("assets/models/hero_forma.construction-ir.json").is_file());
        assert!(tmp.join("assets/models/hero_forma.provenance.json").is_file());

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
