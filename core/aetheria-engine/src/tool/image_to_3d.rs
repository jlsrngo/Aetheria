//! Agent tool `image_to_3d` (AI Artist Workflow Coordinator + Optional Neural Sidecar):
//! Bridges workspace raster image(s) through Aetheria's unified Visual Understanding ->
//! `UniversalConstructionIR` -> Forma single geometry engine + Aetheria DQS rigging pipeline
//! (`mode='auto' | 'forma_workflow'`), OR delegates to an optional external neural sidecar service
//! (`AETHERIA_IMAGE_TO_3D_URL` / `sidecarUrl` — Pixal3D / Hunyuan3D-2.1 / TripoSR).

use aetheria_rig::stage::load_static_glb_prop_mesh;
use base64::prelude::*;
use serde_json::{json, Value};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::time::Duration;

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
            "description": "AI Artist Image-to-3D & Image-to-Character workflow tool. Runs Visual Understanding -> Universal Construction IR -> Forma single-source geometry execution + quantitative QA + targeted repair + Aetheria DQS rigging + GLB export by default, or bridges to an optional external Image-to-3D sidecar service (`sidecarUrl` / `AETHERIA_IMAGE_TO_3D_URL`).",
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
                        "enum": ["auto", "forma_workflow", "sidecar"],
                        "description": "Execution mode: `auto` (Forma AI workflow by default, or HTTP sidecar if URL configured), `forma_workflow`, or `sidecar`."
                    },
                    "prompt": {
                        "type": "string",
                        "description": "Optional text prompt hint guiding semantic decomposition."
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
                    "backend": {
                        "type": "string",
                        "enum": ["auto", "forma_workflow", "pixal3d", "hunyuan3d", "triposr", "http"],
                        "description": "Target 3D execution backend (`auto` / `forma_workflow` / external sidecar family)."
                    },
                    "sidecarUrl": {
                        "type": "string",
                        "description": "Optional HTTP endpoint URL overriding `AETHERIA_IMAGE_TO_3D_URL`."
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

fn sha_like_fingerprint(bytes: &[u8]) -> String {
    let mut h1 = DefaultHasher::new();
    0xA37E_5123u64.hash(&mut h1);
    bytes.hash(&mut h1);
    let mut h2 = DefaultHasher::new();
    0x9F11_C20Bu64.hash(&mut h2);
    bytes.len().hash(&mut h2);
    bytes.hash(&mut h2);
    format!("{:016x}{:016x}", h1.finish(), h2.finish())
}

pub async fn execute_image_to_3d(workspace_dir: &str, args: &Value) -> Value {
    let mode = args
        .get("mode")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("auto")
        .to_ascii_lowercase();

    let sidecar_url = args
        .get("sidecarUrl")
        .or_else(|| args.get("sidecar_url"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            std::env::var("AETHERIA_IMAGE_TO_3D_URL")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        });

    if mode != "sidecar" && (mode == "forma_workflow" || sidecar_url.is_none()) {
        return execute_unified_image_to_3d(workspace_dir, args, "image_to_character", None).await;
    }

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
            "error": "[PERIKSA] image_to_3d memerlukan `inputImagePath` relatif di dalam workspace."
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
        Ok(_) => return json!({ "ok": false, "error": format!("inputImagePath '{}' escapes isolated workspace", input_rel) }),
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let out_full = match resolve_writable_isolated_path(workspace_dir, output_rel) {
        Ok(p) if contains_path(ws_root, &p) => p,
        Ok(_) => return json!({ "ok": false, "error": format!("outputPath '{}' escapes isolated workspace", output_rel) }),
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    let Some(base_url) = sidecar_url else {
        return json!({
            "ok": false,
            "honestTier": "tier1_ai_3d_sidecar_unconfigured",
            "error": "[PERIKSA] Sidecar Image-to-3D belum terkonfigurasi (`AETHERIA_IMAGE_TO_3D_URL` kosong dan `sidecarUrl` tidak diberikan). Jalankan sidecar lokal (Pixal3D / Hunyuan3D-2.1 / TripoSR HTTP endpoint POST /reconstruct -> binary `.glb`), ATAU gunakan mode default `forma_workflow` / `rig_studio(action='image_to_character')` untuk rekonstruksi deterministik via Visual Understanding + Universal Construction IR + Forma Engine."
        });
    };

    let img_bytes = match tokio::fs::read(&in_full).await {
        Ok(b) => b,
        Err(e) => {
            return json!({
                "ok": false,
                "error": format!("Gagal membaca inputImagePath '{}': {}", input_rel, e)
            });
        }
    };
    let source_hash = sha_like_fingerprint(&img_bytes);
    let backend = args
        .get("backend")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("auto");

    let endpoint = if base_url.ends_with("/reconstruct") {
        base_url.clone()
    } else {
        format!("{}/reconstruct", base_url.trim_end_matches('/'))
    };

    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
    {
        Ok(c) => c,
        Err(e) => return json!({ "ok": false, "error": format!("Failed building HTTP client: {e}") }),
    };

    let filename = in_full
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("input.png");
    let body = json!({
        "imageBase64": BASE64_STANDARD.encode(&img_bytes),
        "filename": filename,
        "backend": backend,
        "format": "glb",
    });

    let resp = match client.post(&endpoint).json(&body).send().await {
        Ok(r) => r,
        Err(e) => {
            return json!({
                "ok": false,
                "error": format!("[PERIKSA] Gagal menghubungi sidecar Image-to-3D '{}': {}. Pastikan layanan 3D sidecar sedang berjalan.", endpoint, e)
            });
        }
    };
    if !resp.status().is_success() {
        let code = resp.status();
        let detail = resp.text().await.unwrap_or_default();
        return json!({
            "ok": false,
            "error": format!("[PERIKSA] Sidecar Image-to-3D '{}' merespons HTTP {}: {}", endpoint, code, detail)
        });
    }

    let ctype = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let raw_bytes = match resp.bytes().await {
        Ok(b) => b.to_vec(),
        Err(e) => return json!({ "ok": false, "error": format!("Gagal membaca respons GLB: {e}") }),
    };

    let glb_bytes = if raw_bytes.starts_with(b"glTF") {
        raw_bytes
    } else if ctype.contains("json") || raw_bytes.first() == Some(&b'{') {
        let parsed: Value = serde_json::from_slice(&raw_bytes).unwrap_or(Value::Null);
        let b64 = parsed
            .get("glbBase64")
            .or_else(|| parsed.get("glb_base64"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if b64.is_empty() {
            return json!({
                "ok": false,
                "error": format!("[PERIKSA] Respons JSON sidecar tidak berisi field `glbBase64`.")
            });
        }
        match BASE64_STANDARD.decode(b64) {
            Ok(b) => b,
            Err(e) => return json!({ "ok": false, "error": format!("Invalid glbBase64 from sidecar: {e}") }),
        }
    } else {
        return json!({
            "ok": false,
            "error": "[PERIKSA] Respons sidecar bukan binary GLB (`glTF`) yang valid."
        });
    };

    let (loaded_mesh, tex_opt) = match load_static_glb_prop_mesh(&glb_bytes, output_rel) {
        Ok(m) => m,
        Err(e) => return json!({ "ok": false, "error": format!("[PERIKSA] GLB hasil sidecar rusak: {e}") }),
    };

    if let Some(parent) = out_full.parent() {
        if let Err(e) = tokio::fs::create_dir_all(parent).await {
            return json!({ "ok": false, "error": format!("Failed creating output dir: {e}") });
        }
    }
    if let Err(e) = tokio::fs::write(&out_full, &glb_bytes).await {
        return json!({ "ok": false, "error": format!("Failed writing GLB: {e}") });
    }

    let prov_path = format!("{output_rel}.provenance.json");
    if let Ok(prov_full) = resolve_isolated_path(workspace_dir, &prov_path) {
        let prov = json!({
            "schema": "aetheria.image-to-3d-provenance/v1",
            "sourceImagePath": input_rel,
            "sourceImageShaLike": source_hash,
            "backend": backend,
            "endpoint": endpoint,
            "outputPath": output_rel,
            "vertices": loaded_mesh.vertices.len(),
            "triangles": loaded_mesh.indices.len() / 3,
            "hasTexture": tex_opt.is_some(),
        });
        let _ = tokio::fs::write(prov_full, serde_json::to_string_pretty(&prov).unwrap_or_default()).await;
    }

    let want_bake = args
        .get("bakeTurnaround")
        .or_else(|| args.get("bake_turnaround"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if want_bake {
        let bake_args = json!({
            "action": "bake_turnaround",
            "propPath": output_rel,
            "sourceType": "image_to_3d",
            "frameCount": args.get("frameCount").cloned().unwrap_or(json!(8)),
            "ortho": true,
            "outputPrefix": "image3d_turnaround"
        });
        let mut baked = crate::tool::rig_studio::execute_rig_studio(workspace_dir, &bake_args).await;
        if let Some(obj) = baked.as_object_mut() {
            obj.insert("glbPath".into(), json!(output_rel));
            obj.insert("provenancePath".into(), json!(prov_path));
            obj.insert("sourceHash".into(), json!(source_hash));
        }
        return baked;
    }

    json!({
        "ok": true,
        "outputPath": output_rel,
        "provenancePath": prov_path,
        "sourceHash": source_hash,
        "backend": backend,
        "vertices": loaded_mesh.vertices.len(),
        "triangles": loaded_mesh.indices.len() / 3,
        "hasTexture": tex_opt.is_some(),
        "honestTier": "tier1_ai_3d_sidecar",
        "usage": "True 3D GLB saved; pass outputPath to rig_studio(action='bake_turnaround') or StageSpec.props."
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn image_to_3d_blocks_traversal_reports_unconfigured_and_roundtrips_mock_glb() {
        let tmp = std::env::temp_dir().join(format!("aetheria_img3d_test_{}", crate::paths::now_ms()));
        std::fs::create_dir_all(tmp.join("img")).expect("mkdir");
        let ws = tmp.to_string_lossy().to_string();

        // 1. Traversal blocked
        let bad = execute_image_to_3d(&ws, &json!({ "inputImagePath": "../../outside.png" })).await;
        assert_eq!(bad["ok"], false);

        // 2. Explicit `mode='sidecar'` without URL reports honest [PERIKSA] error without removed visual_hull fallback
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
        std::env::remove_var("AETHERIA_IMAGE_TO_3D_URL");
        let unconf = execute_image_to_3d(
            &ws,
            &json!({ "inputImagePath": "img/hero.png", "mode": "sidecar" }),
        )
        .await;
        assert_eq!(unconf["ok"], false);
        assert_eq!(unconf["honestTier"], "tier1_ai_3d_sidecar_unconfigured");
        assert!(unconf["error"].as_str().unwrap_or("").contains("[PERIKSA]"));
        assert!(!unconf["error"].as_str().unwrap_or("").contains("visual_hull"));

        // 2b. Default `mode='auto'` runs AI Artist Visual Understanding + UniversalConstructionIR + Forma + DQS Rig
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

        // 3. Round-trip with local mock HTTP GLB sidecar
        let sphere = aetheria_rig::mesh::uv_sphere(0.5, 12, 16);
        let glb = aetheria_rig::parametric::forma_bridge::forma_mesh_to_glb(&sphere).expect("glb");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let srv = tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 4096];
                let _ = sock.read(&mut buf).await;
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: model/gltf-binary\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    glb.len()
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(&glb).await;
                let _ = sock.shutdown().await;
            }
        });

        let ok_res = execute_image_to_3d(
            &ws,
            &json!({
                "inputImagePath": "img/hero.png",
                "outputPath": "assets/models/hero.glb",
                "backend": "pixal3d",
                "sidecarUrl": format!("http://{}", addr),
            }),
        )
        .await;
        let _ = srv.await;
        assert_eq!(ok_res["ok"], true, "mock sidecar failed: {:?}", ok_res);
        assert_eq!(ok_res["honestTier"], "tier1_ai_3d_sidecar");
        assert!(tmp.join("assets/models/hero.glb").is_file());
        assert!(tmp.join("assets/models/hero.glb.provenance.json").is_file());

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
