//! Isolated workspace handlers for `rig_studio` sub-actions:
//! `blueprint_validate`, `blueprint_build`, and `compare_silhouette`.

use aetheria_rig::character_blueprint::{CharacterBlueprintSpec, CompiledBlueprint};
use aetheria_rig::silhouette_qa::{
    auto_fit_proportions_from_silhouette, compare_silhouettes_with_overlay, decode_rgba_image_fit,
    extract_silhouette_mask,
};
use aetheria_rig::{encode_rgba_png, RigFilmSpec, RigRenderer, RigScene};
use base64::prelude::*;
use serde_json::{json, Value};
use std::path::Path;

use crate::paths::contains_path;
use crate::tool::path_guard::resolve_isolated_path;

fn parse_blueprint_from_args(workspace_dir: &str, args: &Value) -> Result<CharacterBlueprintSpec, String> {
    if let Some(bp_val) = args.get("blueprint") {
        return serde_json::from_value(bp_val.clone())
            .map_err(|e| format!("[PERIKSA] Invalid inline `blueprint` JSON: {}", e));
    }
    let rel = args
        .get("blueprintPath")
        .or_else(|| args.get("blueprint_path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "[PERIKSA] `blueprint_validate`/`blueprint_build` butuh `blueprint` atau `blueprintPath`".to_string())?;
    let ws_root = Path::new(workspace_dir);
    let full = resolve_isolated_path(workspace_dir, rel)?;
    if !contains_path(ws_root, &full) {
        return Err(format!("blueprintPath '{}' escapes isolated workspace", rel));
    }
    let raw = std::fs::read_to_string(&full)
        .map_err(|e| format!("Failed reading blueprintPath '{}': {}", rel, e))?;
    serde_json::from_str(&raw).map_err(|e| format!("[PERIKSA] Invalid blueprint JSON '{}': {}", rel, e))
}

pub async fn execute_blueprint_validate(workspace_dir: &str, args: &Value) -> Value {
    let bp = match parse_blueprint_from_args(workspace_dir, args) {
        Ok(b) => b,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    match CompiledBlueprint::compile(&bp, &bp.name) {
        Ok(compiled) => json!({
            "ok": true,
            "name": compiled.name,
            "vertexCount": compiled.vertex_count,
            "triangleCount": compiled.triangle_count,
            "hasUnifiedBase": compiled.has_unified_base(),
            "output": format!(
                "Blueprint '{}' valid ({} vertices, {} triangles, unifiedBase={}).",
                compiled.name, compiled.vertex_count, compiled.triangle_count, compiled.has_unified_base()
            ),
        }),
        Err(e) => json!({ "ok": false, "error": e }),
    }
}

pub async fn execute_blueprint_build(workspace_dir: &str, args: &Value) -> Value {
    let bp = match parse_blueprint_from_args(workspace_dir, args) {
        Ok(b) => b,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let compiled = match CompiledBlueprint::compile(&bp, &bp.name) {
        Ok(c) => c,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let out_rel = args
        .get("outputPath")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(".aetheria/rig-preview/blueprint_preview.png")
        .to_string();
    let ws_root = Path::new(workspace_dir);
    let out_full = match resolve_isolated_path(workspace_dir, &out_rel) {
        Ok(p) if contains_path(ws_root, &p) => p,
        Ok(_) => return json!({ "ok": false, "error": format!("outputPath '{}' escapes isolated workspace", out_rel) }),
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    let film_json = json!({
        "version": 1,
        "width": 512,
        "height": 512,
        "fps": 30,
        "duration": 1.0,
        "actors": [{
            "id": bp.name.clone(),
            "preset": "aria",
            "inlineBlueprint": bp,
        }],
        "timeline": [{ "t": [0.0, 1.0], "actor": bp.name, "base": "idle" }],
        "camera": [{ "t": [0.0, 1.0], "mode": "track", "target": bp.name, "dist": 2.4 }],
    });
    let film_spec: RigFilmSpec = match serde_json::from_value(film_json) {
        Ok(s) => s,
        Err(e) => return json!({ "ok": false, "error": format!("Failed building preview spec: {}", e) }),
    };

    let res = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, String> {
        let mut scene = RigScene::new(film_spec, None)?;
        let mut renderer = RigRenderer::new()?;
        renderer.apply_spec_render_settings(
            scene.spec.render_profile.as_deref(),
            scene.spec.painterly_strength,
            aetheria_rig::RenderProfile::NprV2,
        );
        let rgba = scene.render_frame_rgba(&mut renderer, 0.25, 512, 512)?;
        let png = encode_rgba_png(512, 512, rgba)?;
        if let Some(parent) = out_full.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("mkdir preview failed: {}", e))?;
        }
        std::fs::write(&out_full, &png).map_err(|e| format!("write preview failed: {}", e))?;
        Ok(png)
    })
    .await;

    match res {
        Ok(Ok(png)) => json!({
            "ok": true,
            "name": compiled.name,
            "vertexCount": compiled.vertex_count,
            "triangleCount": compiled.triangle_count,
            "previewPath": out_rel,
            "output": format!("Built & previewed blueprint '{}' to `{}`.", compiled.name, out_rel),
            "_vision_images": [format!("data:image/png;base64,{}", BASE64_STANDARD.encode(&png))],
            "_vision_image_labels": [format!("blueprint {} (512x512)", compiled.name)],
        }),
        Ok(Err(e)) => json!({ "ok": false, "error": e }),
        Err(e) => json!({ "ok": false, "error": format!("Blueprint build task failed: {}", e) }),
    }
}

pub async fn execute_compare_silhouette(workspace_dir: &str, args: &Value) -> Value {
    let ref_rel = args
        .get("referenceImagePath")
        .or_else(|| args.get("reference_image_path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let ren_rel = args
        .get("renderImagePath")
        .or_else(|| args.get("render_image_path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if ref_rel.is_empty() || ren_rel.is_empty() {
        return json!({ "ok": false, "error": "[PERIKSA] compare_silhouette butuh `referenceImagePath` dan `renderImagePath`" });
    }
    let diff_rel = args
        .get("outputPath")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("output/silhouette-diff.png")
        .to_string();

    let ws_root = Path::new(workspace_dir);
    let check_path = |rel: &str| -> Result<std::path::PathBuf, String> {
        let p = resolve_isolated_path(workspace_dir, rel)?;
        if !contains_path(ws_root, &p) {
            return Err(format!("Path '{}' escapes isolated workspace", rel));
        }
        Ok(p)
    };
    let (ref_p, ren_p, diff_p) = match (check_path(ref_rel), check_path(ren_rel), check_path(&diff_rel)) {
        (Ok(a), Ok(b), Ok(c)) => (a, b, c),
        (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => return json!({ "ok": false, "error": e }),
    };

    let res = tokio::task::spawn_blocking(move || -> Result<Value, String> {
        let ref_bytes = std::fs::read(&ref_p).map_err(|e| format!("Failed reading ref image: {}", e))?;
        let ren_bytes = std::fs::read(&ren_p).map_err(|e| format!("Failed reading render image: {}", e))?;
        let (w, h) = (256u32, 256u32);
        let ref_rgba = decode_rgba_image_fit(&ref_bytes, w, h)?;
        let ren_rgba = decode_rgba_image_fit(&ren_bytes, w, h)?;
        let (mask, bbox) = extract_silhouette_mask(&ref_rgba, w, h);
        let (meas, props) = auto_fit_proportions_from_silhouette(&mask, bbox, w, h);
        let (report, overlay) = compare_silhouettes_with_overlay(&ref_rgba, &ren_rgba, w, h)?;
        let png = encode_rgba_png(w, h, overlay)?;
        if let Some(parent) = diff_p.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("mkdir diff failed: {}", e))?;
        }
        std::fs::write(&diff_p, &png).map_err(|e| format!("write diff failed: {}", e))?;
        Ok(json!({
            "ok": true,
            "report": report,
            "measurements": meas,
            "suggestedProportions": {
                "shoulderHalfWidth": props.shoulder_half_width,
                "hipHalfWidth": props.hip_half_width,
                "headRadius": props.head_radius,
            },
            "diffPath": diff_rel,
            "output": format!("Silhouette IoU={:.3} (precision={:.3}, recall={:.3}). Diff overlay saved to `{}`.", report.iou, report.precision, report.recall, diff_rel),
            "_vision_images": [format!("data:image/png;base64,{}", BASE64_STANDARD.encode(&png))],
            "_vision_image_labels": ["silhouette diff (red=missing, blue=excess)"],
        }))
    })
    .await;

    match res {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => json!({ "ok": false, "error": e }),
        Err(e) => json!({ "ok": false, "error": format!("Silhouette compare task failed: {}", e) }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::now_ms;

    #[tokio::test]
    async fn blueprint_cmds_validate_build_compare_and_block_traversal() {
        let tmp = std::env::temp_dir().join(format!("aetheria_bp_cmd_test_{}", now_ms()));
        std::fs::create_dir_all(&tmp).expect("mkdir");
        let ws = tmp.to_string_lossy().to_string();

        let bp = json!({
            "schema": "aetheria.character-blueprint/v1",
            "name": "fox_chibi",
            "skeleton": {
                "mode": "humanoid22",
                "proportions": "chibi",
                "customChains": [
                    { "name": "tail", "attach": "Pelvis", "offset": [0, 0.05, -0.10], "dir": [0, 0.3, -1.0], "segments": 4, "length": 0.65, "spring": "fluffy" }
                ]
            },
            "base": { "unifiedAnime": true, "morphs": { "headRatio": 1.15, "cheekFullness": 0.35 } },
            "parts": [
                {
                    "id": "fox_tail",
                    "geometry": { "type": "tubeLathe", "chain": "tail", "radii": [0.05, 0.12, 0.02], "radialSegments": 10 },
                    "skin": { "bones": ["tail"], "autoWeight": "heat" },
                    "color": "#F2A65A"
                }
            ]
        });

        let val_ok = execute_blueprint_validate(&ws, &json!({ "blueprint": bp })).await;
        assert_eq!(val_ok["ok"], true, "val_ok: {:?}", val_ok);
        assert_eq!(val_ok["hasUnifiedBase"], true);

        let built = execute_blueprint_build(&ws, &json!({ "blueprint": bp })).await;
        assert_eq!(built["ok"], true, "built: {:?}", built);
        assert!(tmp.join(".aetheria/rig-preview/blueprint_preview.png").is_file());
        assert_eq!(built["_vision_images"].as_array().map(|a| a.len()), Some(1));

        let cmp = execute_compare_silhouette(&ws, &json!({
            "referenceImagePath": ".aetheria/rig-preview/blueprint_preview.png",
            "renderImagePath": ".aetheria/rig-preview/blueprint_preview.png",
            "outputPath": "output/diff.png"
        })).await;
        assert_eq!(cmp["ok"], true, "cmp: {:?}", cmp);
        assert!((cmp["report"]["iou"].as_f64().unwrap() - 1.0).abs() < 1e-3);
        assert!(tmp.join("output/diff.png").is_file());

        let bad = execute_blueprint_validate(&ws, &json!({ "blueprintPath": "../../escape.json" })).await;
        assert_eq!(bad["ok"], false);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
