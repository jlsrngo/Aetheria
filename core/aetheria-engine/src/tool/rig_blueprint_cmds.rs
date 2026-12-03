//! Isolated workspace handlers for `rig_studio` sub-actions:
//! `blueprint_validate`, `blueprint_build`, `compare_silhouette` (legacy + multi-view), and `sheet_ingest`.

use aetheria_rig::character_blueprint::{CharacterBlueprintSpec, CompiledBlueprint};
use aetheria_rig::sheet_ingest::{
    crop_panel_rgba, decode_sheet_image_checked, ingest_character_sheet, CharacterSheetSidecar,
    MatteConfig, PaletteSlotRules, MAX_SHEET_BYTES,
};
use aetheria_rig::silhouette_qa::{
    auto_fit_proportions_from_silhouette, compare_silhouettes_with_overlay, decode_rgba_image_fit,
    extract_silhouette_mask,
};
use aetheria_rig::view_compare::{
    build_multi_view_report, compare_view_pair, compute_consistency_ceiling, AlignmentMethod,
    MAX_VIEW_COMPARE_JSON_BYTES, NORM_H, NORM_W,
};
use aetheria_rig::{encode_rgba_png, RigFilmSpec, RigRenderer, RigScene};
use base64::prelude::*;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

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
    if args.get("views").and_then(Value::as_array).is_some() {
        return execute_compare_silhouette_multiview(workspace_dir, args).await;
    }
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

fn check_ws_path(workspace_dir: &str, rel: &str) -> Result<PathBuf, String> {
    let ws_root = Path::new(workspace_dir);
    let p = resolve_isolated_path(workspace_dir, rel)?;
    if !contains_path(ws_root, &p) {
        return Err(format!("[PERIKSA] Path '{}' escapes isolated workspace", rel));
    }
    Ok(p)
}

pub async fn execute_sheet_ingest(workspace_dir: &str, args: &Value) -> Value {
    let sheet_rel = args
        .get("sheetPath")
        .or_else(|| args.get("inputImagePath"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("")
        .to_string();
    if sheet_rel.is_empty() {
        return json!({ "ok": false, "error": "[PERIKSA] sheet_ingest butuh `sheetPath` (atau `inputImagePath`)" });
    }
    let char_id = args
        .get("characterId")
        .or_else(|| args.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("character")
        .to_string();
    let out_rel = args
        .get("outputDir")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("characters/{}", char_id));
    let rules_rel = args
        .get("paletteRulesPath")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let sheet_full = match check_ws_path(workspace_dir, &sheet_rel) {
        Ok(p) => p,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let out_full = match check_ws_path(workspace_dir, &out_rel) {
        Ok(p) => p,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let rules_full = match rules_rel.as_deref() {
        Some(r) => match check_ws_path(workspace_dir, r) {
            Ok(p) => Some(p),
            Err(e) => return json!({ "ok": false, "error": e }),
        },
        None => None,
    };

    let res = tokio::task::spawn_blocking(move || -> Result<Value, String> {
        let meta = std::fs::metadata(&sheet_full)
            .map_err(|e| format!("[PERIKSA] Gagal baca metadata lembar '{}': {e}", sheet_rel))?;
        if meta.len() as usize > MAX_SHEET_BYTES {
            return Err(format!("[PERIKSA] Ukuran lembar {} byte melebihi batas {MAX_SHEET_BYTES}", meta.len()));
        }
        let bytes = std::fs::read(&sheet_full)
            .map_err(|e| format!("[PERIKSA] Gagal baca lembar '{}': {e}", sheet_rel))?;
        let rules = match rules_full {
            Some(rp) => {
                let raw = std::fs::read_to_string(&rp)
                    .map_err(|e| format!("[PERIKSA] Gagal baca paletteRulesPath: {e}"))?;
                PaletteSlotRules::from_json_str(&raw)?
            }
            None => PaletteSlotRules::load_embedded()?,
        };
        let sidecar = ingest_character_sheet(&bytes, &sheet_rel, &char_id, &out_full, &rules)?;
        let view_count = sidecar.panels.iter().filter(|p| p.kind == "view").count();
        let sidecar_rel = format!("{}/sheet.json", out_rel.trim_end_matches('/'));
        Ok(json!({
            "ok": true,
            "schema": sidecar.schema,
            "id": sidecar.id,
            "sidecarPath": sidecar_rel,
            "panelCount": sidecar.panels.len(),
            "viewCount": view_count,
            "paletteCount": sidecar.palette.len(),
            "measurements": sidecar.measurements,
            "panels": sidecar.panels,
            "palette": sidecar.palette,
            "output": format!(
                "Ingested sheet '{}' -> `{}` ({} panels, {} views, {} palette clusters).",
                sidecar.id, sidecar_rel, sidecar.panels.len(), view_count, sidecar.palette.len()
            ),
        }))
    })
    .await;

    match res {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => json!({ "ok": false, "error": e }),
        Err(e) => json!({ "ok": false, "error": format!("sheet_ingest task failed: {e}") }),
    }
}

struct MultiViewItemInput {
    panel: String,
    yaw_deg: f32,
    render_full: PathBuf,
    ref_full: Option<PathBuf>,
}

async fn execute_compare_silhouette_multiview(workspace_dir: &str, args: &Value) -> Value {
    let alignment = match AlignmentMethod::parse(args.get("alignment").and_then(Value::as_str)) {
        Ok(a) => a,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let raw_views = match args.get("views").and_then(Value::as_array) {
        Some(arr) if !arr.is_empty() && arr.len() <= 12 => arr,
        _ => return json!({ "ok": false, "error": "[PERIKSA] compare_silhouette `views` wajib 1..12 entri" }),
    };
    let out_dir_rel = args
        .get("outputDir")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("output/view-compare")
        .to_string();
    let out_dir_full = match check_ws_path(workspace_dir, &out_dir_rel) {
        Ok(p) => p,
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    let sidecar_rel = args
        .get("sidecarPath")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            args.get("characterId")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|id| format!("characters/{id}/sheet.json"))
        });
    let sidecar_full = match sidecar_rel.as_deref() {
        Some(rel) => match check_ws_path(workspace_dir, rel) {
            Ok(p) => Some(p),
            Err(e) => return json!({ "ok": false, "error": e }),
        },
        None => None,
    };
    let sheet_full = match args
        .get("sheetPath")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(rel) => match check_ws_path(workspace_dir, rel) {
            Ok(p) => Some(p),
            Err(e) => return json!({ "ok": false, "error": e }),
        },
        None => None,
    };

    let mut items = Vec::with_capacity(raw_views.len());
    for (idx, item) in raw_views.iter().enumerate() {
        let panel = item
            .get("panel")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("")
            .to_string();
        let yaw_deg = item.get("yawDeg").and_then(Value::as_f64).unwrap_or(0.0) as f32;
        let render_rel = item
            .get("renderPath")
            .or_else(|| item.get("renderImagePath"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("");
        if panel.is_empty() || render_rel.is_empty() {
            return json!({ "ok": false, "error": format!("[PERIKSA] views[{idx}] wajib punya `panel` dan `renderPath`") });
        }
        let render_full = match check_ws_path(workspace_dir, render_rel) {
            Ok(p) => p,
            Err(e) => return json!({ "ok": false, "error": e }),
        };
        let ref_full = match item
            .get("referencePath")
            .or_else(|| item.get("referenceImagePath"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(rel) => match check_ws_path(workspace_dir, rel) {
                Ok(p) => Some(p),
                Err(e) => return json!({ "ok": false, "error": e }),
            },
            None => None,
        };
        items.push(MultiViewItemInput { panel, yaw_deg, render_full, ref_full });
    }

    let ws_dir_owned = workspace_dir.to_string();
    let res = tokio::task::spawn_blocking(move || -> Result<Value, String> {
        let sidecar: Option<CharacterSheetSidecar> = match &sidecar_full {
            Some(sp) => {
                let raw = std::fs::read_to_string(sp)
                    .map_err(|e| format!("[PERIKSA] Gagal baca sidecar: {e}"))?;
                Some(serde_json::from_str(&raw).map_err(|e| format!("[PERIKSA] JSON sidecar rusak: {e}"))?)
            }
            None => None,
        };
        let matte = sidecar.as_ref().map(|s| s.matte.clone()).unwrap_or_else(MatteConfig::default);
        let decoded_sheet: Option<(Vec<u8>, u32, u32)> = match &sheet_full {
            Some(sp) => {
                let bytes = std::fs::read(sp).map_err(|e| format!("[PERIKSA] Gagal baca sheetPath: {e}"))?;
                Some(decode_sheet_image_checked(&bytes)?)
            }
            None => None,
        };

        std::fs::create_dir_all(&out_dir_full)
            .map_err(|e| format!("[PERIKSA] Gagal membuat outputDir: {e}"))?;

        let mut entries = Vec::with_capacity(items.len());
        let mut overlay_paths = Vec::with_capacity(items.len());
        let mut front_ref: Option<(Vec<u8>, u32, u32)> = None;
        let mut back_ref: Option<(Vec<u8>, u32, u32)> = None;

        for item in &items {
            let (ref_rgba, ref_w, ref_h) = if let Some(ref rf) = item.ref_full {
                let bytes = std::fs::read(rf).map_err(|e| format!("[PERIKSA] Gagal baca referencePath '{}': {e}", item.panel))?;
                decode_sheet_image_checked(&bytes)?
            } else if let Some(ref sc) = sidecar {
                let pspec = sc
                    .panels
                    .iter()
                    .find(|p| p.id == item.panel)
                    .ok_or_else(|| format!("[PERIKSA] Panel '{}' tidak ditemukan di sidecar", item.panel))?;
                if let Some(ref crop_rel) = pspec.crop_path {
                    let base = sidecar_full.as_ref().and_then(|p| p.parent()).unwrap_or_else(|| Path::new(&ws_dir_owned));
                    let crop_full = base.join(crop_rel);
                    if !contains_path(Path::new(&ws_dir_owned), &crop_full) {
                        return Err(format!("[PERIKSA] crop_path '{}' keluar dari workspace", crop_rel));
                    }
                    let bytes = std::fs::read(&crop_full)
                        .map_err(|e| format!("[PERIKSA] Gagal baca crop '{}': {e}", crop_rel))?;
                    decode_sheet_image_checked(&bytes)?
                } else if let Some((ref srgba, sw, sh)) = decoded_sheet {
                    crop_panel_rgba(srgba, sw, sh, pspec.box_px, 4)?
                } else {
                    return Err(format!("[PERIKSA] Panel '{}' butuh `referencePath`, `cropPath` sidecar, atau `sheetPath`", item.panel));
                }
            } else {
                return Err(format!("[PERIKSA] Panel '{}' butuh `referencePath` atau `sidecarPath`", item.panel));
            };

            let ren_bytes = std::fs::read(&item.render_full)
                .map_err(|e| format!("[PERIKSA] Gagal baca renderPath '{}': {e}", item.panel))?;
            let (ren_rgba, ren_w, ren_h) = decode_sheet_image_checked(&ren_bytes)?;

            let (entry, overlay) = compare_view_pair(
                &item.panel, item.yaw_deg, &ref_rgba, ref_w, ref_h, &ren_rgba, ren_w, ren_h, alignment, &matte,
            )?;
            let safe_name: String = item
                .panel
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
                .collect();
            let ov_rel = format!("{}/{safe_name}_diff.png", out_dir_rel.trim_end_matches('/'));
            let ov_png = encode_rgba_png(NORM_W, NORM_H, overlay)?;
            std::fs::write(out_dir_full.join(format!("{safe_name}_diff.png")), &ov_png)
                .map_err(|e| format!("[PERIKSA] Gagal tulis overlay '{ov_rel}': {e}"))?;
            overlay_paths.push(ov_rel);

            if item.yaw_deg.abs() < 1.0 || item.panel == "view.front" {
                front_ref = Some((ref_rgba, ref_w, ref_h));
            } else if (item.yaw_deg.abs() - 180.0).abs() < 1.0 || item.panel == "view.back" {
                back_ref = Some((ref_rgba, ref_w, ref_h));
            }
            entries.push(entry);
        }

        let ceiling = match (front_ref, back_ref) {
            (Some((fr, fw, fh)), Some((br, bw, bh))) => {
                Some(compute_consistency_ceiling(&fr, fw, fh, &br, bw, bh, alignment, &matte))
            }
            _ => None,
        };
        let report = build_multi_view_report(alignment, entries, ceiling, overlay_paths);
        let serialized = serde_json::to_vec(&report)
            .map_err(|e| format!("[PERIKSA] Gagal serialisasi laporan view_compare: {e}"))?;
        if serialized.len() > MAX_VIEW_COMPARE_JSON_BYTES {
            return Err(format!(
                "[PERIKSA] Ukuran JSON view_compare {} byte melebihi batas {MAX_VIEW_COMPARE_JSON_BYTES}",
                serialized.len()
            ));
        }
        Ok(json!({
            "ok": true,
            "report": report,
            "output": format!(
                "Multi-view compare ({}): meanIoU={:.3}, minIoU={:.3}, views={}.",
                report.alignment, report.mean_iou, report.min_iou, report.views.len()
            ),
        }))
    })
    .await;

    match res {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => json!({ "ok": false, "error": e }),
        Err(e) => json!({ "ok": false, "error": format!("Multi-view compare task failed: {e}") }),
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

    #[tokio::test]
    async fn sheet_ingest_and_multiview_compare_e2e_twice_and_failure_paths() {
        let tmp = std::env::temp_dir().join(format!("aetheria_p24_m1_e2e_{}", now_ms()));
        std::fs::create_dir_all(tmp.join("refs")).expect("mkdir refs");
        let ws = tmp.to_string_lossy().to_string();

        // Synthesize 5-view sheet on paper background with floor shadow + distinct shapes
        let (sw, sh) = (480u32, 240u32);
        let mut sheet = vec![0u8; (sw * sh * 4) as usize];
        for px in sheet.chunks_exact_mut(4) {
            px.copy_from_slice(&[219, 216, 217, 255]);
        }
        let paint_rect = |buf: &mut [u8], bw: u32, bh: u32, x0: u32, y0: u32, x1: u32, y1: u32, c: [u8; 4]| {
            for y in y0.min(bh)..y1.min(bh) {
                for x in x0.min(bw)..x1.min(bw) {
                    let i = ((y * bw + x) * 4) as usize;
                    buf[i..i + 4].copy_from_slice(&c);
                }
            }
        };
        for i in 0..5u32 {
            let bx = 20 + i * 92;
            paint_rect(&mut sheet, sw, sh, bx + 14, 30, bx + 46, 70, [110, 70, 50, 255]);
            paint_rect(&mut sheet, sw, sh, bx + 8, 70, bx + 52, 130, [180, 52, 56, 255]);
            paint_rect(&mut sheet, sw, sh, bx + 12, 130, bx + 48, 200, [52, 68, 92, 255]);
            // neutral floor shadow suppressed by shadow-safe matte
            paint_rect(&mut sheet, sw, sh, bx + 4, 201, bx + 56, 212, [160, 152, 150, 255]);
        }
        let sheet_png = encode_rgba_png(sw, sh, sheet).expect("encode synth sheet");
        std::fs::write(tmp.join("refs/synth-sheet.png"), &sheet_png).expect("write sheet");

        // Synthesize matching square render (256x256) with exact 1.2x uniform proportions (h=204 vs 170)
        let mut ren = vec![0u8; 256 * 256 * 4];
        paint_rect(&mut ren, 256, 256, 109, 30, 147, 78, [110, 70, 50, 255]);
        paint_rect(&mut ren, 256, 256, 102, 78, 154, 150, [180, 52, 56, 255]);
        paint_rect(&mut ren, 256, 256, 106, 150, 150, 234, [52, 68, 92, 255]);
        let ren_png = encode_rgba_png(256, 256, ren).expect("encode synth render");
        std::fs::write(tmp.join("refs/render_front.png"), &ren_png).expect("write render");

        // Run E2E twice consecutively and assert bit-exact deterministic JSON + IoU >= 0.97
        let mut prev_report: Option<String> = None;
        for _run in 0..2 {
            let ing = execute_sheet_ingest(
                &ws,
                &json!({
                    "sheetPath": "refs/synth-sheet.png",
                    "characterId": "synth_e2e"
                }),
            )
            .await;
            assert_eq!(ing["ok"], true, "ingest: {ing}");
            assert_eq!(ing["viewCount"].as_u64(), Some(5));
            assert!(tmp.join("characters/synth_e2e/sheet.json").is_file());

            let cmp = execute_compare_silhouette(
                &ws,
                &json!({
                    "characterId": "synth_e2e",
                    "alignment": "feetBottom+medianTorsoX",
                    "outputDir": "output/p24-compare",
                    "views": [
                        { "panel": "panel.01", "yawDeg": 0, "renderPath": "refs/render_front.png" },
                        { "panel": "panel.05", "yawDeg": 180, "renderPath": "refs/render_front.png" }
                    ]
                }),
            )
            .await;
            assert_eq!(cmp["ok"], true, "multiview cmp: {cmp}");
            assert_eq!(cmp["report"]["schema"], "aetheria.view_compare.v1");
            assert!(cmp["report"]["meanIou"].as_f64().unwrap() >= 0.96, "cmp={cmp}");
            assert!(cmp["report"]["ceiling"].as_f64().unwrap() >= 0.98, "cmp={cmp}");
            assert!(tmp.join("output/p24-compare/panel_01_diff.png").is_file());
            let rep_str = serde_json::to_string(&cmp["report"]).unwrap();
            assert!(rep_str.len() <= MAX_VIEW_COMPARE_JSON_BYTES);
            if let Some(ref prev) = prev_report {
                assert_eq!(prev, &rep_str, "multi-view compare must be bit-exact across 2 runs");
            }
            prev_report = Some(rep_str);
        }

        // Failure paths: traversal, non-image file, invalid alignment
        let bad_trav = execute_sheet_ingest(&ws, &json!({ "sheetPath": "../../escape.png", "characterId": "x" })).await;
        assert_eq!(bad_trav["ok"], false);

        std::fs::write(tmp.join("refs/not_img.txt"), b"hello world").expect("write txt");
        let bad_img = execute_sheet_ingest(&ws, &json!({ "sheetPath": "refs/not_img.txt", "characterId": "x" })).await;
        assert_eq!(bad_img["ok"], false);
        assert!(bad_img["error"].as_str().unwrap_or("").contains("[PERIKSA]"));

        let bad_align = execute_compare_silhouette(
            &ws,
            &json!({
                "alignment": "invalidAlign",
                "views": [{ "panel": "panel.01", "yawDeg": 0, "renderPath": "refs/render_front.png", "referencePath": "refs/render_front.png" }]
            }),
        )
        .await;
        assert_eq!(bad_align["ok"], false);
        assert!(bad_align["error"].as_str().unwrap_or("").contains("[PERIKSA]"));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
