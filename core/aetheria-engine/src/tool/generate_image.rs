//! Agent tool `generate_image` (Cut-out 2.5D Blok 2):
//! Generates character cut-out sheets or backdrops into the isolated workspace using connected
//! Gemini/OpenAI credentials, with preset layout injection (`cutout_front` / `cutout_side` /
//! `backdrop` / `custom`) and honest error reporting when no image-gen provider is configured.

use base64::prelude::*;
use serde_json::{json, Value};
use std::path::Path;

use crate::paths::contains_path;
use crate::tool::path_guard::resolve_isolated_path;

pub fn generate_image_tool_definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "generate_image",
            "description": "Generates a PNG image (e.g. a separated 2.5D cut-out character sheet or painted backdrop) into the isolated workspace via connected Gemini/OpenAI credentials. Only needed when converting a whole character image into a separated cut-out sheet or generating new art from text.",
            "parameters": {
                "type": "object",
                "properties": {
                    "prompt": {
                        "type": "string",
                        "description": "Visual description of the character or scene."
                    },
                    "referenceImagePath": {
                        "type": "string",
                        "description": "Optional workspace-relative path to a reference character image to preserve style/identity. Required when style_reference_mode is `specific`."
                    },
                    "style_reference_mode": {
                        "type": "string",
                        "enum": ["auto", "none", "specific"],
                        "description": "Use supplied reference automatically, disable style reference, or require the supplied specific reference. Defaults to `auto`."
                    },
                    "preset": {
                        "type": "string",
                        "enum": ["cutout_front", "cutout_side", "cutout_back", "turnaround_sheet", "backdrop", "custom"],
                        "description": "Layout preset: `cutout_front`/`cutout_side`/`cutout_back` injects separated-limbs sheet layout rules on solid #F8F5E8; `turnaround_sheet` generates a locked 4-view T/A-pose orthographic sheet (front, side, back, 3/4) for visual hull reconstruction."
                    },
                    "outputPath": {
                        "type": "string",
                        "description": "Workspace-relative output PNG path (e.g. `characters/hero/sheet_front.png`)."
                    }
                },
                "required": ["prompt", "outputPath"]
            }
        }
    })
}

pub fn build_effective_prompt(prompt: &str, preset: &str) -> String {
    let base = prompt.trim();
    match preset.trim().to_ascii_lowercase().as_str() {
        "cutout_front" => format!(
            "{base}. Front-view 2.5D puppet cut-out sprite sheet on a solid flat cream background (#F8F5E8), \
             wide empty spacing between every limb, crisp dark ink outlines, strictly separated parts \
             (head, torso, left/right upper arms, left/right forearms with hands, left/right thighs, \
             left/right shins, left/right boots), zero overlapping parts, no text, no labels, no drop shadows."
        ),
        "cutout_side" => format!(
            "{base}. Side-profile 2.5D puppet cut-out sprite sheet facing right on a solid flat cream background (#F8F5E8), \
             wide empty spacing between every limb, crisp dark ink outlines, strictly separated parts \
             (head, torso, upper arms, forearms with hands, thighs, shins, boots), zero overlapping parts, no text, no labels."
        ),
        "cutout_back" => format!(
            "{base}. Rear back-view 2.5D puppet cut-out sprite sheet (back of hair, back of outfit, no face) on a solid flat cream background (#F8F5E8), \
             wide empty spacing between every limb, crisp dark ink outlines, strictly separated parts \
             (head back, back torso, upper arms, forearms, thighs, shins, boots), zero overlapping parts, no text, no labels, no drop shadows."
        ),
        "turnaround_sheet" => format!(
            "{base}. Locked orthographic 4-view character turnaround sheet in consistent standing A-pose on a solid flat cream background (#F8F5E8), \
             arranged left-to-right at identical head-top and foot-bottom height: front view, right side profile, back view (rear hair and clothes), left 3/4 view. \
             Consistent colors, clean dark ink outlines, no text, no labels, no perspective distortion."
        ),
        "backdrop" => format!("{base}. Clean stylized 2D animation background illustration, no characters, no text."),
        _ => base.to_string(),
    }
}

fn detect_image_provider_key() -> Option<(&'static str, String)> {
    if let Ok(k) = std::env::var("GEMINI_API_KEY") {
        let t = k.trim().to_string();
        if !t.is_empty() {
            return Some(("gemini", t));
        }
    }
    if let Ok(k) = std::env::var("OPENAI_API_KEY") {
        let t = k.trim().to_string();
        if !t.is_empty() {
            return Some(("openai", t));
        }
    }
    for (prov, env_kind) in [
        ("google", "gemini"),
        ("gemini", "gemini"),
        ("openai", "openai"),
    ] {
        if let Some(entry) = crate::cred_store::get_credential(prov) {
            let key = entry.access_token.trim();
            if !key.is_empty() {
                return Some((env_kind, key.to_string()));
            }
        }
    }
    None
}

pub async fn execute_generate_image(workspace_dir: &str, args: &Value) -> Value {
    let prompt = args
        .get("prompt")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if prompt.is_empty() {
        return json!({ "ok": false, "error": "[PERIKSA] generate_image memerlukan `prompt` yang tidak kosong." });
    }
    let out_rel = args
        .get("outputPath")
        .or_else(|| args.get("output_path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if out_rel.is_empty() {
        return json!({ "ok": false, "error": "[PERIKSA] generate_image memerlukan `outputPath` relatif di dalam workspace." });
    }
    let preset = args
        .get("preset")
        .and_then(Value::as_str)
        .unwrap_or("custom");
    let style_reference_mode = args
        .get("style_reference_mode")
        .or_else(|| args.get("styleReferenceMode"))
        .and_then(Value::as_str)
        .unwrap_or("auto");
    if !matches!(style_reference_mode, "auto" | "none" | "specific") {
        return json!({ "ok": false, "error": "style_reference_mode must be one of: auto, none, specific" });
    }
    let ws_root = Path::new(workspace_dir);
    let out_full = match resolve_isolated_path(workspace_dir, out_rel) {
        Ok(p) if contains_path(ws_root, &p) => p,
        Ok(_) => {
            return json!({ "ok": false, "error": format!("outputPath '{}' escapes isolated workspace", out_rel) })
        }
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    let reference_path = args
        .get("referenceImagePath")
        .or_else(|| args.get("reference_image_path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if style_reference_mode == "specific" && reference_path.is_none() {
        return json!({ "ok": false, "error": "style_reference_mode 'specific' requires referenceImagePath" });
    }
    let ref_b64 = if style_reference_mode != "none" {
        if let Some(ref_rel) = reference_path {
            let ref_full = match resolve_isolated_path(workspace_dir, ref_rel) {
                Ok(p) if contains_path(ws_root, &p) => p,
                Ok(_) => {
                    return json!({ "ok": false, "error": format!("referenceImagePath '{}' escapes isolated workspace", ref_rel) })
                }
                Err(e) => return json!({ "ok": false, "error": e }),
            };
            match tokio::fs::read(&ref_full).await {
                Ok(bytes) => Some(BASE64_STANDARD.encode(bytes)),
                Err(e) => {
                    return json!({ "ok": false, "error": format!("Gagal membaca referenceImagePath '{}': {}", ref_rel, e) })
                }
            }
        } else {
            None
        }
    } else {
        None
    };

    let Some((provider, api_key)) = detect_image_provider_key() else {
        return json!({
            "ok": false,
            "error": "Provider aktif belum mendukung pembuatan gambar; silakan unggah lembar cut-out langsung atau hubungkan provider Gemini/OpenAI."
        });
    };

    let full_prompt = build_effective_prompt(prompt, preset);
    let client = reqwest::Client::new();
    let png_bytes: Result<Vec<u8>, String> = match provider {
        "gemini" => {
            let mut parts = vec![json!({ "text": full_prompt })];
            if let Some(b64) = ref_b64.as_deref() {
                parts.push(json!({ "inlineData": { "mimeType": "image/png", "data": b64 } }));
            }
            let url = format!(
                "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.0-flash-exp-image-generation:generateContent?key={}",
                api_key
            );
            let body = json!({
                "contents": [{ "parts": parts }],
                "generationConfig": { "responseModalities": ["IMAGE", "TEXT"] }
            });
            match client.post(&url).json(&body).send().await {
                Ok(resp) if resp.status().is_success() => {
                    let v: Value = resp.json().await.unwrap_or_default();
                    let img_b64 = v["candidates"][0]["content"]["parts"]
                        .as_array()
                        .and_then(|arr| arr.iter().find_map(|p| p["inlineData"]["data"].as_str()))
                        .ok_or_else(|| "Gemini tidak mengembalikan data gambar base64".to_string());
                    img_b64.and_then(|b| BASE64_STANDARD.decode(b).map_err(|e| e.to_string()))
                }
                Ok(resp) => Err(format!(
                    "Gemini image API gagal dengan HTTP {}",
                    resp.status()
                )),
                Err(e) => Err(format!("Gagal menghubungi Gemini image API: {}", e)),
            }
        }
        _ => {
            let request = if let Some(b64) = ref_b64 {
                let image = match BASE64_STANDARD.decode(b64) {
                    Ok(image) => image,
                    Err(e) => return json!({ "ok": false, "error": e.to_string() }),
                };
                let part = match reqwest::multipart::Part::bytes(image)
                    .file_name("reference.png")
                    .mime_str("image/png")
                {
                    Ok(part) => part,
                    Err(e) => return json!({ "ok": false, "error": e.to_string() }),
                };
                let form = reqwest::multipart::Form::new()
                    .text("model", "gpt-image-1")
                    .text("prompt", full_prompt)
                    .text("size", "1024x1024")
                    .text("response_format", "b64_json")
                    .part("image", part);
                client
                    .post("https://api.openai.com/v1/images/edits")
                    .multipart(form)
            } else {
                let body = json!({
                    "model": "gpt-image-1",
                    "prompt": full_prompt,
                    "size": "1024x1024",
                    "response_format": "b64_json"
                });
                client
                    .post("https://api.openai.com/v1/images/generations")
                    .json(&body)
            };
            match request.bearer_auth(&api_key).send().await {
                Ok(resp) if resp.status().is_success() => {
                    let v: Value = resp.json().await.unwrap_or_default();
                    let b64 = v["data"][0]["b64_json"]
                        .as_str()
                        .ok_or_else(|| "OpenAI tidak mengembalikan b64_json".to_string());
                    b64.and_then(|b| BASE64_STANDARD.decode(b).map_err(|e| e.to_string()))
                }
                Ok(resp) => Err(format!(
                    "OpenAI image API gagal dengan HTTP {}",
                    resp.status()
                )),
                Err(e) => Err(format!("Gagal menghubungi OpenAI image API: {}", e)),
            }
        }
    };

    match png_bytes {
        Ok(bytes) => {
            if let Some(parent) = out_full.parent() {
                if let Err(e) = tokio::fs::create_dir_all(parent).await {
                    return json!({ "ok": false, "error": format!("Gagal membuat folder output: {}", e) });
                }
            }
            if let Err(e) = tokio::fs::write(&out_full, &bytes).await {
                return json!({ "ok": false, "error": format!("Gagal menyimpan PNG '{}': {}", out_rel, e) });
            }
            json!({
                "ok": true,
                "provider": provider,
                "outputPath": out_rel,
                "bytes": bytes.len(),
                "output": format!("Generated image via {} saved to `{}` ({} bytes).", provider, out_rel, bytes.len()),
                "_vision_images": [format!("data:image/png;base64,{}", BASE64_STANDARD.encode(&bytes))],
                "_vision_image_labels": [format!("{} ({})", out_rel, preset)],
            })
        }
        Err(e) => json!({ "ok": false, "error": e }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_prompt_injects_cutout_layout_rules() {
        let p = build_effective_prompt("chibi fox girl", "cutout_front");
        assert!(p.contains("#F8F5E8"));
        assert!(p.contains("strictly separated parts"));
        assert!(p.contains("chibi fox girl"));
    }

    #[tokio::test]
    async fn generate_image_blocks_traversal_and_reports_missing_provider_cleanly() {
        let tmp = std::env::temp_dir().join("aetheria_gen_img_test");
        let _ = std::fs::create_dir_all(&tmp);
        let ws = tmp.to_string_lossy().to_string();

        let bad = execute_generate_image(
            &ws,
            &json!({
                "prompt": "hero",
                "outputPath": "../../outside.png"
            }),
        )
        .await;
        assert_eq!(bad["ok"], false);
        assert!(
            !bad["error"].as_str().unwrap_or("").is_empty(),
            "expected path guard error"
        );

        let empty = execute_generate_image(
            &ws,
            &json!({
                "prompt": "",
                "outputPath": "characters/hero/sheet.png"
            }),
        )
        .await;
        assert_eq!(empty["ok"], false);
        assert!(empty["error"].as_str().unwrap_or("").contains("[PERIKSA]"));

        let bad_mode = execute_generate_image(
            &ws,
            &json!({
                "prompt": "hero", "outputPath": "hero.png", "style_reference_mode": "guess"
            }),
        )
        .await;
        assert_eq!(bad_mode["ok"], false);
        assert!(bad_mode["error"]
            .as_str()
            .unwrap_or("")
            .contains("auto, none, specific"));

        let missing_specific_ref = execute_generate_image(
            &ws,
            &json!({
                "prompt": "hero", "outputPath": "hero.png", "style_reference_mode": "specific"
            }),
        )
        .await;
        assert_eq!(missing_specific_ref["ok"], false);
        assert!(missing_specific_ref["error"]
            .as_str()
            .unwrap_or("")
            .contains("requires referenceImagePath"));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
