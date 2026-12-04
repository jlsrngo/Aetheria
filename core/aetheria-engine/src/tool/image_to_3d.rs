//! Agent tool `image_to_3d` (Tier 1 Sidecar Bridge):
//! Bridges a workspace raster character image to an external local/remote Image-to-3D `.glb` service
//! (`AETHERIA_IMAGE_TO_3D_URL` — e.g. Pixal3D / Hunyuan3D-2.1 / TripoSR wrapper), validates the
//! returned `.glb`, writes provenance metadata, optionally chains `bake_turnaround`, and fails
//! honestly with `[PERIKSA]` when no external 3D reconstruction sidecar is configured.

use aetheria_rig::stage::load_static_glb_prop_mesh;
use base64::prelude::*;
use serde_json::{json, Value};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::time::Duration;

use crate::paths::contains_path;
use crate::tool::path_guard::resolve_isolated_path;

pub fn image_to_3d_tool_definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "image_to_3d",
            "description": "Bridges a workspace raster image to an external Image-to-3D sidecar service (`AETHERIA_IMAGE_TO_3D_URL`, e.g. Pixal3D / Hunyuan3D-2.1 / TripoSR) to generate a true 3D `.glb` mesh with provenance tracking and optional orthographic turnaround baking. Reports honest setup guidance when no 3D sidecar is configured.",
            "parameters": {
                "type": "object",
                "properties": {
                    "inputImagePath": {
                        "type": "string",
                        "description": "Workspace-relative path to the source PNG/JPG image."
                    },
                    "outputPath": {
                        "type": "string",
                        "description": "Workspace-relative output `.glb` path (default: `assets/models/reconstructed.glb`)."
                    },
                    "backend": {
                        "type": "string",
                        "enum": ["auto", "pixal3d", "hunyuan3d", "triposr", "http"],
                        "description": "Target 3D sidecar family hint forwarded to the sidecar service (default `auto`)."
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
    let input_rel = args
        .get("inputImagePath")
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
        .get("outputPath")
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
    let out_full = match resolve_isolated_path(workspace_dir, output_rel) {
        Ok(p) if contains_path(ws_root, &p) => p,
        Ok(_) => return json!({ "ok": false, "error": format!("outputPath '{}' escapes isolated workspace", output_rel) }),
        Err(e) => return json!({ "ok": false, "error": e }),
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

    let Some(base_url) = sidecar_url else {
        return json!({
            "ok": false,
            "honestTier": "tier1_ai_3d_sidecar_unconfigured",
            "error": "[PERIKSA] Sidecar Image-to-3D belum terkonfigurasi (`AETHERIA_IMAGE_TO_3D_URL` kosong dan `sidecarUrl` tidak diberikan). Jalankan sidecar lokal (Pixal3D / Hunyuan3D-2.1 / TripoSR HTTP endpoint POST /reconstruct -> binary `.glb`), ATAU gunakan jalur non-AI `rig_studio(action='visual_hull')` dengan minimal 2-4 foto multi-view."
        });
    };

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

        // 2. Unconfigured sidecar reports honest [PERIKSA] error
        let dummy_png = aetheria_rig::encode_rgba_png(8, 8, vec![220u8; 8 * 8 * 4]).expect("png");
        std::fs::write(tmp.join("img/hero.png"), &dummy_png).expect("write hero");
        if std::env::var_os("AETHERIA_IMAGE_TO_3D_URL").is_none() {
            let unconf = execute_image_to_3d(&ws, &json!({ "inputImagePath": "img/hero.png" })).await;
            assert_eq!(unconf["ok"], false);
            assert!(unconf["error"].as_str().unwrap_or("").contains("[PERIKSA]"));
        }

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
