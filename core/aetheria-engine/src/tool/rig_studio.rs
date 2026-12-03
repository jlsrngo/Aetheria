//! Agent tool `rig_studio` — exposes Aetheria's pure-Rust 3D/2.5D anime rigging & GPU render
//! engine directly to the LLM so the agent can drive characters via `rig-film.json`, inspect
//! rendered PNG frames & motion QA strips via vision, ingest 2D SpriteClips, and export MP4.

use aetheria_rig::{
    evaluate_rig_channel_qa, evaluate_rig_motion_qa, list_character_presets,
    render_travel_qa_strip_png, supported_expressions, write_sprite_clip_package, CatalogMeta,
    CharacterCatalog, ControlChannels, MotionLibrary, RigFilmSpec, RigRenderer, RigScene,
    SpriteIngestOptions,
};
use base64::prelude::*;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

use crate::paths::{contains_path, locate_ffmpeg_binary, now_ms};
use crate::studio::rig_bridge::{
    build_vectorize_options, decode_video_to_rgba_frames, parse_key_rgb_opt,
    render_rig_film_mp4_sync, render_rig_preview_png_sync, run_cutout_bind_isolated,
    run_cutout_slice_isolated,
};
use crate::tool::path_guard::resolve_isolated_path;

pub fn rig_studio_tool_definition() -> Value {
    let mut props = match json!({
        "action": {
            "type": "string",
            "enum": ["describe", "presets", "list_clips", "design_preview", "preview", "qa", "render", "sprite_ingest", "cutout_slice", "cutout_bind", "list_skins", "set_skin_preset", "blueprint_validate", "blueprint_build", "compare_silhouette", "sdf_extrude"],
            "description": "Operation: `describe` (full data-generated catalog: characters, modules, bones, controlRig ranges, stages, actions, clips), `presets` (compact catalog), `list_clips` (closed motion clip vocabulary), `design_preview` (validate spec + numeric QA JSON <= 4 KiB; renders PNGs only if includeImages=true), `preview` (render PNG frames into vision context), `qa` (quantitative motion metrics + contact-travel strip), `render` (export H.264 MP4), `sprite_ingest`, `cutout_slice`, `cutout_bind`, `list_skins`, `set_skin_preset` (set actor skinPreset without changing cutout rig), `blueprint_validate`, `blueprint_build`, `compare_silhouette`, `sdf_extrude`."
        },
        "specPath": { "type": "string", "description": "Workspace-relative path to `rig-film.json` (default: `rig-film.json`)." },
        "timestamps": { "type": "array", "items": { "type": "number" }, "description": "For `preview`: 1..4 timestamps in seconds (defaults to [0.5, mid, 85%] of duration)." },
        "outputName": { "type": "string", "description": "For `render`: output MP4 filename saved inside workspace `output/` (e.g. `anime-short.mp4`)." },
        "writeStripPath": { "type": "string", "description": "For `qa`: workspace-relative PNG path for contact-travel review strip (default: `output/rig-qa-strip.png`)." },
        "inputVideoPath": { "type": "string", "description": "For `sprite_ingest`: workspace-relative video/GIF path (e.g. `raw/aria-walk.mp4`)." },
        "outputDir": { "type": "string", "description": "For `sprite_ingest`: workspace-relative output directory (e.g. `sprites/aria-walk`)." },
        "mode": { "type": "string", "enum": ["loop", "one_shot"], "description": "For `sprite_ingest`: `loop` (auto-loop seam picker) or `one_shot`." },
        "fps": { "type": "integer", "description": "For `sprite_ingest`: sample FPS (6..30, default 12 for anime)." },
        "keyColor": { "type": "string", "description": "For `sprite_ingest` or `cutout_slice`: `auto` or `#RRGGBB` chroma key color." },
        "inputImagePath": { "type": "string", "description": "For `cutout_slice` or `sdf_extrude`: workspace-relative image path (e.g. `img/chihiro.jpg` or `characters/girl/sheet.png`)." },
        "vectorize": { "type": "boolean", "description": "For `cutout_slice`: run OKLab quantization + smooth SVG Bezier + crisp tiny-skia PNG reconstruction per sliced part." },
        "maxColors": { "type": "integer", "description": "For `cutout_slice` with `vectorize=true`: max palette colors (`0` = auto elbow/tail 2..32)." },
        "atlasMaxSize": { "type": "integer", "description": "Optional max square atlas size (128..4096) for `cutout_slice` packed cutout-atlas.png output." },
        "gridSnap": { "type": "boolean", "description": "For `cutout_slice` with `vectorize=true`: detect pixel/mixel grid scale and snap cleanly before vectorizing." },
        "outlineWidthPx": { "type": "number", "description": "For `cutout_slice` with `vectorize=true`: stroke outline width in pixels (default `1.5`)." },
        "pinnedColors": { "type": "array", "items": { "type": "string" }, "description": "For `cutout_slice` with `vectorize=true`: list of `#RRGGBB` hex colors to pin non-destructively (PaletteEdits, OKLab match <= 0.03)." },
        "excludedColors": { "type": "array", "items": { "type": "string" }, "description": "For `cutout_slice` with `vectorize=true`: list of `#RRGGBB` hex colors to exclude and remap without re-clustering." }
    }) {
        Value::Object(map) => map,
        _ => serde_json::Map::new(),
    };
    if let Value::Object(extra) = json!({
        "characterDir": { "type": "string", "description": "For `cutout_bind`: workspace-relative character folder (e.g. `characters/girl`) containing `cutout-slices.json`." },
        "name": { "type": "string", "description": "For `cutout_bind`: actor rig display name." },
        "proportions": { "type": "string", "enum": ["anime", "chibi"], "description": "For `cutout_bind`: skeleton proportions (default `anime`)." },
        "view": { "type": "string", "enum": ["front", "side"], "description": "For `cutout_bind`: camera view slot (`front` default or `side`)." },
        "bindings": { "description": "For `cutout_bind`: map `{ \"1\": \"Head\", \"2\": \"SpineUpper\", ... }` OR array `[{ \"part\": \"1\", \"target\": \"UpperArmL\", \"skinBones\": [\"UpperArmL\", \"ForeArmL\"] }]`." },
        "partTree": { "type": "array", "items": { "type": "object" }, "description": "Optional `cutout_bind` PartTreeNodeSpec list; replaces only partTree in cutout-rig.json." },
        "skins": { "type": "array", "items": { "type": "object" }, "description": "Optional `cutout_bind` CutoutSkinSpec list; replaces only skins in cutout-rig.json." },
        "skinPresets": { "type": "array", "items": { "type": "object" }, "description": "Optional `cutout_bind` SkinPresetSpec list; replaces only skinPresets in cutout-rig.json." },
        "presetId": { "type": "string", "description": "For `set_skin_preset`: skin preset ID; writes non-destructively to rig-film.json actor or timeline." },
        "actorId": { "type": "string", "description": "For `set_skin_preset`: actor ID in rig-film.json (defaults to sole matching cutout rig actor)." },
        "blueprint": { "description": "For `blueprint_validate` / `blueprint_build`: inline `aetheria.character-blueprint/v1` JSON." },
        "blueprintPath": { "type": "string", "description": "For `blueprint_validate` / `blueprint_build`: workspace-relative path to `*.blueprint.json`." },
        "referenceImagePath": { "type": "string", "description": "For `compare_silhouette`: workspace-relative reference image path." },
        "outline": { "type": "array", "items": { "type": "array", "items": { "type": "number" } }, "description": "For sdf_extrude: closed polygon [[x,y], ...]." },
        "guides": { "type": "array", "items": { "type": "object" }, "description": "For sdf_extrude: guide segments [{start:[x,y],end:[x,y],width:number}]." },
        "voxelSize": { "type": "number" },
        "depth": { "type": "number" },
        "outputPath": { "type": "string", "description": "Workspace-relative output GLB path." },
        "renderTurnaround": { "type": "boolean", "description": "For `sdf_extrude`: render 4-angle (0, 90, 180, 270 deg) 360 turntable PNG frames into `.aetheria/rig-preview/` and attach to vision context." },
        "propId": { "type": "string" },
        "position": { "type": "array", "items": { "type": "number" } },
        "scale": { "type": "number" },
        "color": { "type": "string" },
        "renderImagePath": { "type": "string", "description": "For `compare_silhouette`: workspace-relative rendered frame path." }
    }) {
        props.extend(extra);
    }
    json!({
        "type": "function",
        "function": {
            "name": "rig_studio",
            "description": "Drives Aetheria's headless GPU character rigging & anime animation engine from declarative `rig-film.json` (`.vrm`/`.glb` MToon + VRM SpringBone + pose-driven cloth folds, `.bvh` grounded mocap, LLM-directed Anatomical Control Rig `controlRigKeys` with 360-deg turns/crouch/arms/legs/anti-clipping, Prompted Motion Capture Markers `markerTrackPath`, 2D SpriteClip, Blender Bezier F-Curves, 9:16 TikTok framing). Use `preview` or `qa` to visually inspect rendered PNG frames and foot-lock metrics before `render`.",
            "parameters": {
                "type": "object",
                "properties": Value::Object(props),
                "required": ["action"]
            }
        }
    })
}

fn load_workspace_rig_spec(ws_dir: &str, spec_rel: &str) -> Result<(RigFilmSpec, PathBuf), String> {
    let ws_root = Path::new(ws_dir);
    let full = resolve_isolated_path(ws_dir, spec_rel)?;
    if !contains_path(ws_root, &full) {
        return Err(format!("specPath '{}' escapes isolated workspace", spec_rel));
    }
    let raw = std::fs::read_to_string(&full)
        .map_err(|e| format!("Failed reading '{}': {}", spec_rel, e))?;
    let spec: RigFilmSpec =
        serde_json::from_str(&raw).map_err(|e| format!("Invalid JSON in '{}': {}", spec_rel, e))?;
    spec.validate()?;
    let proj_root = full.parent().unwrap_or(ws_root).to_path_buf();
    Ok((spec, proj_root))
}

fn preview_dimensions(spec: &RigFilmSpec) -> (u32, u32) {
    if spec.height > spec.width {
        let h = 640u32;
        let w = ((spec.width as f32 / spec.height.max(1) as f32) * h as f32).round() as u32;
        ((w / 2 * 2).clamp(160, 640), h)
    } else {
        let w = 640u32;
        let h = ((spec.height as f32 / spec.width.max(1) as f32) * w as f32).round() as u32;
        (w, (h / 2 * 2).clamp(160, 640))
    }
}

pub async fn execute_rig_studio(workspace_dir: &str, args: &Value) -> Value {
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("preview")
        .trim()
        .to_ascii_lowercase();
    let spec_rel = args
        .get("specPath")
        .or_else(|| args.get("spec_path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("rig-film.json")
        .to_string();

    match action.as_str() {
        "describe" => {
            let meta = CatalogMeta::load_embedded();
            let reg = ControlChannels::load_embedded();
            let cat = CharacterCatalog::load_embedded();
            let mut mods_by_cat: std::collections::BTreeMap<String, Vec<String>> =
                std::collections::BTreeMap::new();
            for m in &cat.modules {
                mods_by_cat
                    .entry(m.category.clone())
                    .or_default()
                    .push(m.id.clone());
            }
            let clips = MotionLibrary::load_embedded()
                .map(|l| l.to_llm_catalog())
                .unwrap_or_default();
            json!({
                "ok": true,
                "defaultCharacter": cat.default_character,
                "characters": list_character_presets(),
                "modulesByCategory": mods_by_cat,
                "stages": meta.stage_ids(),
                "actionsBase": meta.actions_base,
                "actionsUpper": meta.actions_upper,
                "fcurvePresets": meta.fcurve_presets,
                "bones": meta.bones,
                "controlRigRanges": reg.ranges_map(),
                "controlChannels": {
                    "channels": &reg.channels,
                    "discreteChannels": &reg.discrete_channels
                },
                "clips": clips,
                "referenceDoc": ".aetheria/reference/RIG_API.md"
            })
        }
        "presets" => {
            let meta = CatalogMeta::load_embedded();
            json!({
                "ok": true,
                "characters": list_character_presets(),
                "expressions": supported_expressions(),
                "stages": meta.stage_ids(),
                "actionsBase": meta.actions_base,
                "actionsUpper": meta.actions_upper,
                "fcurvePresets": meta.fcurve_presets,
                "referenceDoc": ".aetheria/reference/RIG_API.md"
            })
        }
        "design_preview" => {
            let (spec, proj_root) = match load_workspace_rig_spec(workspace_dir, &spec_rel) {
                Ok(v) => v,
                Err(e) => return json!({ "ok": false, "error": e }),
            };
            let scene = match RigScene::new(spec.clone(), Some(proj_root.clone())) {
                Ok(s) => s,
                Err(e) => return json!({ "ok": false, "error": e }),
            };
            let qa_report = evaluate_rig_motion_qa(&scene, Some(12));
            let qa_v2 = evaluate_rig_channel_qa(&scene, Some(12));
            let include_images = args
                .get("includeImages")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let mut resp = json!({
                "ok": true,
                "specPath": spec_rel,
                "durationSec": spec.duration_sec(),
                "actorCount": spec.actors.len(),
                "qa": qa_report,
                "qaV2": qa_v2,
            });
            if include_images {
                let dur = spec.duration_sec();
                let ts = [0.0f32, (dur * 0.5).min(dur), (dur * 0.9).min(dur)];
                let mut b64s = Vec::new();
                for t in ts {
                    if let Ok(png) = render_rig_preview_png_sync(spec.clone(), Some(proj_root.clone()), t, 360, 640) {
                        b64s.push(json!({
                            "t": t,
                            "dataUrl": format!("data:image/png;base64,{}", BASE64_STANDARD.encode(&png))
                        }));
                    }
                }
                resp["frames"] = Value::Array(b64s);
            }
            resp
        }
        "list_clips" => match MotionLibrary::load_embedded() {
            Ok(lib) => json!({
                "ok": true,
                "allowedTags": lib.allowed_tags,
                "clips": lib.to_llm_catalog(),
            }),
            Err(e) => json!({ "ok": false, "error": e }),
        },
        "preview" => {
            let (spec, proj_root) = match load_workspace_rig_spec(workspace_dir, &spec_rel) {
                Ok(v) => v,
                Err(e) => return json!({ "ok": false, "error": e }),
            };
            let dur = spec.duration_sec();
            let mut times: Vec<f32> = args
                .get("timestamps")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_f64)
                        .map(|v| (v as f32).clamp(0.0, dur))
                        .take(4)
                        .collect()
                })
                .unwrap_or_default();
            if times.is_empty() {
                times = vec![(dur * 0.15).min(0.5), dur * 0.5, dur * 0.85];
            }
            let (w, h) = preview_dimensions(&spec);
            let out_dir = match resolve_isolated_path(workspace_dir, ".aetheria/rig-preview") {
                Ok(p) => p,
                Err(e) => return json!({ "ok": false, "error": e }),
            };
            let res = tokio::task::spawn_blocking(move || -> Result<(Vec<Value>, Vec<Value>, Vec<String>), String> {
                std::fs::create_dir_all(&out_dir)
                    .map_err(|e| format!("Failed creating rig preview dir: {}", e))?;
                let mut imgs = Vec::new();
                let mut labels = Vec::new();
                let mut files = Vec::new();
                for (i, t) in times.into_iter().enumerate() {
                    let png = render_rig_preview_png_sync(spec.clone(), Some(proj_root.clone()), t, w, h)?;
                    let fname = format!("rig_preview_{}.png", i);
                    let fpath = out_dir.join(&fname);
                    std::fs::write(&fpath, &png)
                        .map_err(|e| format!("Failed writing preview PNG: {}", e))?;
                    imgs.push(Value::String(format!(
                        "data:image/png;base64,{}",
                        BASE64_STANDARD.encode(&png)
                    )));
                    labels.push(json!(format!("{} @ t={:.2}s ({}x{})", fname, t, w, h)));
                    files.push(format!(".aetheria/rig-preview/{}", fname));
                }
                Ok((imgs, labels, files))
            })
            .await;

            match res {
                Ok(Ok((imgs, labels, files))) => json!({
                    "ok": true,
                    "specPath": spec_rel,
                    "width": w,
                    "height": h,
                    "files": files,
                    "output": format!("Rendered {} rig preview frame(s) ({}x{}) and attached to vision context.", files.len(), w, h),
                    "_vision_images": imgs,
                    "_vision_image_labels": labels,
                }),
                Ok(Err(e)) => json!({ "ok": false, "error": e }),
                Err(e) => json!({ "ok": false, "error": format!("Rig preview worker failed: {}", e) }),
            }
        }
        "qa" => {
            let (spec, proj_root) = match load_workspace_rig_spec(workspace_dir, &spec_rel) {
                Ok(v) => v,
                Err(e) => return json!({ "ok": false, "error": e }),
            };
            let strip_rel = args
                .get("writeStripPath")
                .or_else(|| args.get("write_strip_path"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("output/rig-qa-strip.png")
                .to_string();
            let ws_root = Path::new(workspace_dir);
            let strip_full = match resolve_isolated_path(workspace_dir, &strip_rel) {
                Ok(p) if contains_path(ws_root, &p) => p,
                Ok(_) => return json!({ "ok": false, "error": "writeStripPath escapes isolated workspace" }),
                Err(e) => return json!({ "ok": false, "error": e }),
            };
            let strip_rel_clone = strip_rel.clone();
            let res = tokio::task::spawn_blocking(move || -> Result<(Value, Value, String), String> {
                let mut scene = RigScene::new(spec, Some(proj_root))?;
                let report = evaluate_rig_motion_qa(&scene, None);
                let qa_v2 = evaluate_rig_channel_qa(&scene, None);
                if let Some(parent) = strip_full.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| format!("Failed creating QA strip dir: {}", e))?;
                }
                let mut renderer = RigRenderer::new()?;
                renderer.apply_spec_render_settings(
                    scene.spec.render_profile.as_deref(),
                    scene.spec.painterly_strength,
                    aetheria_rig::RenderProfile::NprV2,
                );
                let dur = scene.spec.duration_sec();
                let png = render_travel_qa_strip_png(&mut scene, &mut renderer, 0.0, dur, 4, 2, 320, 180)?;
                std::fs::write(&strip_full, &png)
                    .map_err(|e| format!("Failed writing QA strip '{}': {}", strip_rel_clone, e))?;
                let data_url = format!("data:image/png;base64,{}", BASE64_STANDARD.encode(&png));
                let report_val = serde_json::to_value(report).map_err(|e| e.to_string())?;
                let qa_v2_val = serde_json::to_value(qa_v2).map_err(|e| e.to_string())?;
                Ok((report_val, qa_v2_val, data_url))
            })
            .await;

            match res {
                Ok(Ok((report, qa_v2, data_url))) => json!({
                    "ok": true,
                    "report": report,
                    "qaV2": qa_v2,
                    "stripPath": strip_rel,
                    "output": format!("Rig motion QA completed and attached contact-travel strip ({}) to vision context.", strip_rel),
                    "_vision_images": [data_url],
                    "_vision_image_labels": [format!("{} (green=planted foot, amber=swing)", strip_rel)],
                }),
                Ok(Err(e)) => json!({ "ok": false, "error": e }),
                Err(e) => json!({ "ok": false, "error": format!("Rig QA worker failed: {}", e) }),
            }
        }
        "render" => {
            let (spec, proj_root) = match load_workspace_rig_spec(workspace_dir, &spec_rel) {
                Ok(v) => v,
                Err(e) => return json!({ "ok": false, "error": e }),
            };
            let out_name = args
                .get("outputName")
                .or_else(|| args.get("output_name"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| if s.ends_with(".mp4") { s.to_string() } else { format!("{}.mp4", s) })
                .unwrap_or_else(|| format!("rig-{}.mp4", now_ms()));
            let ws_root = Path::new(workspace_dir);
            let out_full = match resolve_isolated_path(workspace_dir, &format!("output/{}", out_name)) {
                Ok(p) if contains_path(ws_root, &p) => p,
                Ok(_) => return json!({ "ok": false, "error": "outputName escapes isolated workspace" }),
                Err(e) => return json!({ "ok": false, "error": e }),
            };
            match tokio::task::spawn_blocking(move || render_rig_film_mp4_sync(spec, Some(proj_root), &out_full)).await {
                Ok(Ok(r)) => json!({
                    "ok": true,
                    "result": r,
                    "output": format!("Rendered {} ({}x{} @ {}fps, {} frames in {}ms).", out_name, r.width, r.height, r.fps, r.total_frames, r.render_ms),
                }),
                Ok(Err(e)) => json!({ "ok": false, "error": e }),
                Err(e) => json!({ "ok": false, "error": format!("Rig render worker failed: {}", e) }),
            }
        }
        "sprite_ingest" => {
            let input_rel = args
                .get("inputVideoPath")
                .or_else(|| args.get("input_video_path"))
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let out_rel = args
                .get("outputDir")
                .or_else(|| args.get("output_dir"))
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if input_rel.is_empty() || out_rel.is_empty() {
                return json!({ "ok": false, "error": "sprite_ingest requires `inputVideoPath` and `outputDir`" });
            }
            let ws_root = Path::new(workspace_dir);
            let input_full = match resolve_isolated_path(workspace_dir, input_rel) {
                Ok(p) if contains_path(ws_root, &p) && p.is_file() => p,
                Ok(p) if !contains_path(ws_root, &p) => return json!({ "ok": false, "error": "inputVideoPath escapes isolated workspace" }),
                Ok(_) => return json!({ "ok": false, "error": format!("Input video not found: {}", input_rel) }),
                Err(e) => return json!({ "ok": false, "error": e }),
            };
            let out_full = match resolve_isolated_path(workspace_dir, out_rel) {
                Ok(p) if contains_path(ws_root, &p) => p,
                Ok(_) => return json!({ "ok": false, "error": "outputDir escapes isolated workspace" }),
                Err(e) => return json!({ "ok": false, "error": e }),
            };
            let Some(ffmpeg) = locate_ffmpeg_binary() else {
                return json!({ "ok": false, "error": "FFmpeg binary not found for sprite_ingest" });
            };
            let fps = args.get("fps").and_then(Value::as_u64).unwrap_or(12).clamp(6, 30) as u32;
            let mode = args.get("mode").and_then(Value::as_str).unwrap_or("loop").to_string();
            let opts = SpriteIngestOptions {
                name: out_rel.rsplit('/').next().unwrap_or("sprite_clip").to_string(),
                mode,
                fps,
                world_height_m: 1.65,
                key_rgb: parse_key_rgb_opt(args.get("keyColor").and_then(Value::as_str)),
                tolerance: 0.22,
                min_loop_frames: 8,
            };
            let out_rel_owned = out_rel.to_string();
            let res = tokio::task::spawn_blocking(move || -> Result<(Value, Option<String>), String> {
                let raw = decode_video_to_rgba_frames(&ffmpeg, &input_full, fps, 320, 180)?;
                let manifest = write_sprite_clip_package(raw, &opts, &out_full)?;
                let sheet_url = std::fs::read(out_full.join("review-sheet.png"))
                    .ok()
                    .map(|b| format!("data:image/png;base64,{}", BASE64_STANDARD.encode(&b)));
                Ok((serde_json::to_value(manifest).map_err(|e| e.to_string())?, sheet_url))
            })
            .await;

            match res {
                Ok(Ok((manifest, sheet_url))) => {
                    let mut out = json!({
                        "ok": true,
                        "manifest": manifest,
                        "outputDir": out_rel_owned,
                        "output": format!("Extracted 2D SpriteClip into `{}` (bind via `actors[].sprite_clips`).", out_rel_owned),
                    });
                    if let (Some(url), Some(obj)) = (sheet_url, out.as_object_mut()) {
                        obj.insert("_vision_images".into(), json!([url]));
                        obj.insert("_vision_image_labels".into(), json!([format!("{}/review-sheet.png", out_rel_owned)]));
                    }
                    out
                }
                Ok(Err(e)) => json!({ "ok": false, "error": e }),
                Err(e) => json!({ "ok": false, "error": format!("sprite_ingest worker failed: {}", e) }),
            }
        }
        "cutout_slice" => {
            let input_rel = args
                .get("inputImagePath")
                .or_else(|| args.get("input_image_path"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let out_rel = args
                .get("outputDir")
                .or_else(|| args.get("output_dir"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let ws_root = Path::new(workspace_dir);
            let key_col = args.get("keyColor").or_else(|| args.get("key_color")).and_then(Value::as_str);
            let tol = args.get("tolerance").and_then(Value::as_f64).map(|v| v as f32);
            let pad = args.get("paddingPx").and_then(Value::as_u64).map(|v| v as u32);
            let vectorize = args.get("vectorize").and_then(Value::as_bool);
            let max_colors = args.get("maxColors").or_else(|| args.get("max_colors")).and_then(Value::as_u64).map(|v| v as usize);
            let grid_snap = args.get("gridSnap").or_else(|| args.get("grid_snap")).and_then(Value::as_bool);
            let outline_width_px = args.get("outlineWidthPx").or_else(|| args.get("outline_width_px")).and_then(Value::as_f64).map(|v| v as f32);
            let pinned_colors: Option<Vec<String>> = args
                .get("pinnedColors")
                .or_else(|| args.get("pinned_colors"))
                .and_then(Value::as_array)
                .map(|arr| arr.iter().filter_map(Value::as_str).map(str::to_string).collect());
            let excluded_colors: Option<Vec<String>> = args
                .get("excludedColors")
                .or_else(|| args.get("excluded_colors"))
                .and_then(Value::as_array)
                .map(|arr| arr.iter().filter_map(Value::as_str).map(str::to_string).collect());
            let vopts = match build_vectorize_options(
                vectorize,
                max_colors,
                grid_snap,
                outline_width_px,
                pinned_colors.as_deref(),
                excluded_colors.as_deref(),
                None,
            ) {
                Ok(opts) => opts,
                Err(e) => return json!({ "ok": false, "error": e }),
            };
            let atlas_max_size = args.get("atlasMaxSize").or_else(|| args.get("atlas_max_size"))
                .and_then(Value::as_u64).and_then(|size| u32::try_from(size).ok());
            match run_cutout_slice_isolated(ws_root, input_rel, out_rel, key_col, tol, pad, vopts, atlas_max_size).await {
                Ok((manifest, grid_bytes)) => {
                    let count = manifest.parts.len();
                    let grid_rel = format!("{}/{}", out_rel.trim().trim_end_matches('/'), manifest.grid_preview);
                    let mut out = json!({
                        "ok": true,
                        "manifest": manifest,
                        "outputDir": out_rel.trim(),
                        "output": format!("Sliced {} transparent cut-out parts into `{}` and rendered `{}` for vision mapping.", count, out_rel.trim(), grid_rel),
                    });
                    if let (Some(bytes), Some(obj)) = (grid_bytes, out.as_object_mut()) {
                        obj.insert("_vision_images".into(), json!([format!("data:image/png;base64,{}", BASE64_STANDARD.encode(&bytes))]));
                        obj.insert("_vision_image_labels".into(), json!([format!("{} (map #N -> BoneId using cutout_bind)", grid_rel)]));
                    }
                    out
                }
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "list_skins" => {
            let char_rel = args.get("characterDir").or_else(|| args.get("character_dir")).and_then(Value::as_str).unwrap_or("");
            let rig_rel = format!("{}/cutout-rig.json", char_rel.trim().trim_end_matches('/'));
            let rig_path = match resolve_isolated_path(workspace_dir, &rig_rel) {
                Ok(p) if contains_path(Path::new(workspace_dir), &p) => p,
                Ok(_) => return json!({ "ok": false, "error": "characterDir escapes isolated workspace" }),
                Err(e) => return json!({ "ok": false, "error": e }),
            };
            let raw = match tokio::fs::read_to_string(&rig_path).await { Ok(v) => v, Err(e) => return json!({ "ok": false, "error": format!("Failed reading cutout-rig.json: {}", e) }) };
            match serde_json::from_str::<aetheria_rig::CutoutRigSpec>(&raw) {
                Ok(rig) => json!({ "ok": true, "partTree": rig.part_tree, "skins": rig.skins, "skinPresets": rig.skin_presets }),
                Err(e) => json!({ "ok": false, "error": format!("Invalid cutout-rig.json: {}", e) }),
            }
        }
        "set_skin_preset" => {
            let preset_id = args.get("presetId").or_else(|| args.get("preset_id")).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
            let Some(preset_id) = preset_id else { return json!({ "ok": false, "error": "set_skin_preset requires `presetId`" }); };
            let (_spec, _) = match load_workspace_rig_spec(workspace_dir, &spec_rel) { Ok(v) => v, Err(e) => return json!({ "ok": false, "error": e }) };
            let spec_path = match resolve_isolated_path(workspace_dir, &spec_rel) {
                Ok(p) if contains_path(Path::new(workspace_dir), &p) => p,
                Ok(_) => return json!({ "ok": false, "error": format!("specPath '{}' escapes isolated workspace", spec_rel) }),
                Err(e) => return json!({ "ok": false, "error": e }),
            };
            let char_rel = args.get("characterDir").or_else(|| args.get("character_dir")).and_then(Value::as_str).unwrap_or("");
            let rig_path = match resolve_isolated_path(workspace_dir, &format!("{}/cutout-rig.json", char_rel.trim().trim_end_matches('/'))) { Ok(p) if contains_path(Path::new(workspace_dir), &p) => p, Ok(_) => return json!({ "ok": false, "error": "characterDir escapes isolated workspace" }), Err(e) => return json!({ "ok": false, "error": e }) };
            let rig_raw = match tokio::fs::read_to_string(&rig_path).await { Ok(v) => v, Err(e) => return json!({ "ok": false, "error": format!("Failed reading cutout-rig.json: {}", e) }) };
            let rig: aetheria_rig::CutoutRigSpec = match serde_json::from_str(&rig_raw) { Ok(v) => v, Err(e) => return json!({ "ok": false, "error": format!("Invalid cutout-rig.json: {}", e) }) };
            if !rig.skin_presets.iter().any(|p| p.id == preset_id) { return json!({ "ok": false, "error": format!("Unknown skin preset '{}'.", preset_id) }); }
            let film_raw = match tokio::fs::read_to_string(&spec_path).await { Ok(v) => v, Err(e) => return json!({ "ok": false, "error": format!("Failed reading rig-film: {}", e) }) };
            let mut film = match serde_json::from_str::<Value>(&film_raw) { Ok(v) => v, Err(_) => return json!({ "ok": false, "error": "Invalid rig-film JSON" }) };
            let Some(actors) = film.get_mut("actors").and_then(Value::as_array_mut) else { return json!({ "ok": false, "error": "rig-film actors must be an array" }); };
            let actor_id = args.get("actorId").or_else(|| args.get("actor_id")).and_then(Value::as_str);
            if actor_id.is_none() && char_rel.trim().is_empty() { return json!({ "ok": false, "error": "set_skin_preset requires `actorId` or `characterDir`" }); }
            let char_rig_suffix = format!("{}/cutout-rig.json", char_rel.trim_matches('/'));
            let matching: Vec<usize> = actors.iter().enumerate().filter(|(_, a)| {
                if let Some(id) = actor_id {
                    a.get("id").and_then(Value::as_str) == Some(id)
                } else {
                    a.get("cutoutRig")
                        .or_else(|| a.get("cutout_rig"))
                        .and_then(Value::as_str)
                        .is_some_and(|r| r.trim_start_matches("./").ends_with(&char_rig_suffix))
                }
            }).map(|(i, _)| i).collect();
            if matching.len() != 1 { return json!({ "ok": false, "error": "set_skin_preset must identify exactly one actor using actorId or characterDir" }); }
            if let Some(actor_obj) = actors[matching[0]].as_object_mut() {
                actor_obj.remove("skin_preset");
                actor_obj.insert("skinPreset".to_string(), json!(preset_id));
            }
            let matched_actor_id = actors[matching[0]]["id"].clone();
            let output = match serde_json::to_string_pretty(&film) { Ok(v) => v, Err(e) => return json!({ "ok": false, "error": format!("Failed serializing rig-film: {}", e) }) };
            match tokio::fs::write(&spec_path, output).await { Ok(()) => json!({ "ok": true, "actorId": matched_actor_id, "skinPreset": preset_id, "specPath": spec_rel }), Err(e) => json!({ "ok": false, "error": format!("Failed writing rig-film: {}", e) }) }
        }
        "cutout_bind" => {
            let char_rel = args
                .get("characterDir")
                .or_else(|| args.get("character_dir"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let Some(bindings) = args.get("bindings") else {
                return json!({ "ok": false, "error": "cutout_bind requires `bindings`" });
            };
            let ws_root = Path::new(workspace_dir);
            match run_cutout_bind_isolated(
                ws_root,
                char_rel,
                args.get("name").and_then(Value::as_str),
                args.get("proportions").and_then(Value::as_str),
                args.get("view").and_then(Value::as_str),
                bindings,
                match args.get("partTree").or_else(|| args.get("part_tree")) { Some(v) => match serde_json::from_value(v.clone()) { Ok(x) => Some(x), Err(e) => return json!({ "ok": false, "error": format!("Invalid partTree: {}", e) }) }, None => None },
                match args.get("skins") { Some(v) => match serde_json::from_value(v.clone()) { Ok(x) => Some(x), Err(e) => return json!({ "ok": false, "error": format!("Invalid skins: {}", e) }) }, None => None },
                match args.get("skinPresets").or_else(|| args.get("skin_presets")) { Some(v) => match serde_json::from_value(v.clone()) { Ok(x) => Some(x), Err(e) => return json!({ "ok": false, "error": format!("Invalid skinPresets: {}", e) }) }, None => None },
            )
            .await
            {
                Ok(rig_spec) => json!({
                    "ok": true,
                    "rig": rig_spec,
                    "rigPath": format!("{}/cutout-rig.json", char_rel.trim().trim_end_matches('/')),
                    "output": format!("Bound cut-out puppet into `{}/cutout-rig.json`. Reference via `actors[].cutout_rig` in rig-film.json.", char_rel.trim().trim_end_matches('/')),
                }),
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "sdf_extrude" => {
            let output_rel = args.get("outputPath").or_else(|| args.get("output_path")).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).unwrap_or("assets/props/sdf-prop.glb");
            let output_path = match crate::tool::resolve_writable_isolated_path(workspace_dir, output_rel) {
                Ok(p) if contains_path(Path::new(workspace_dir), &p) => p,
                Ok(_) => return json!({"ok": false, "error": "outputPath escapes isolated workspace"}),
                Err(e) => return json!({"ok": false, "error": e}),
            };
            let options = aetheria_rig::sdf_extrude::ExtrudeOptions {
                voxel_size: args.get("voxelSize").or_else(|| args.get("voxel_size")).and_then(Value::as_f64).unwrap_or(0.03) as f32,
                depth: args.get("depth").and_then(Value::as_f64).unwrap_or(0.35) as f32,
            };
            let input_img_rel = args
                .get("inputImagePath")
                .or_else(|| args.get("input_image_path"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());

            let (mesh, glb) = if let Some(img_rel) = input_img_rel {
                let img_path = match resolve_isolated_path(workspace_dir, img_rel) {
                    Ok(p) if contains_path(Path::new(workspace_dir), &p) => p,
                    Ok(_) => return json!({"ok": false, "error": "inputImagePath escapes isolated workspace"}),
                    Err(e) => return json!({"ok": false, "error": e}),
                };
                let bytes = match std::fs::read(&img_path) {
                    Ok(b) => b,
                    Err(e) => return json!({"ok": false, "error": format!("Failed reading inputImagePath '{}': {}", img_rel, e)}),
                };
                let (iw, ih, irgba) = match aetheria_rig::decode_rgba_image(&bytes) {
                    Ok(v) => v,
                    Err(e) => return json!({"ok": false, "error": e}),
                };
                let (mesh, cw, ch, crop_rgba) = match aetheria_rig::sdf_extrude::extrude_rgba_image(iw, ih, &irgba, &options) {
                    Ok(v) => v,
                    Err(e) => return json!({"ok": false, "error": e}),
                };
                let glb = match aetheria_rig::sdf_extrude::mesh_to_textured_glb(&mesh, cw, ch, &crop_rgba) {
                    Ok(v) => v,
                    Err(e) => return json!({"ok": false, "error": e}),
                };
                (mesh, glb)
            } else {
                let outline = match args.get("outline").cloned().and_then(|v| serde_json::from_value::<Vec<[f32; 2]>>(v).ok()) {
                    Some(v) => v,
                    None => return json!({"ok": false, "error": "sdf_extrude requires inputImagePath or outline as [[x,y], ...]"}),
                };
                let guides = match args.get("guides") {
                    Some(v) => match serde_json::from_value::<Vec<aetheria_rig::sdf_extrude::GuideCurve>>(v.clone()) {
                        Ok(v) => v,
                        Err(e) => return json!({"ok": false, "error": format!("Invalid guides: {e}")}),
                    },
                    None => Vec::new(),
                };
                let mesh = match aetheria_rig::sdf_extrude::extrude_sketch_points(&outline, &guides, &options) {
                    Ok(m) => m,
                    Err(e) => return json!({"ok": false, "error": e}),
                };
                let glb = match aetheria_rig::sdf_extrude::mesh_to_glb(&mesh) {
                    Ok(v) => v,
                    Err(e) => return json!({"ok": false, "error": e}),
                };
                (mesh, glb)
            };

            if let Some(parent) = output_path.parent() {
                if let Err(e) = std::fs::create_dir_all(parent) {
                    return json!({"ok": false, "error": format!("Failed creating output directory: {e}")});
                }
            }
            if let Err(e) = std::fs::write(&output_path, &glb) {
                return json!({"ok": false, "error": format!("Failed writing GLB: {e}")});
            }
            let key = output_rel.replace('\\', "/");
            let mut prop_spec = aetheria_rig::sdf_extrude::stage_prop(
                0,
                args.get("propId").or_else(|| args.get("prop_id")).and_then(Value::as_str).unwrap_or("sdf-prop"),
                args.get("position").and_then(|v| serde_json::from_value::<[f32; 3]>(v.clone()).ok()).unwrap_or([0.0; 3]),
                args.get("scale").and_then(Value::as_f64).unwrap_or(1.0) as f32,
                args.get("color").and_then(Value::as_str).map(str::to_string),
            );
            prop_spec.kind = format!("sdf_mesh:{key}");
            let prop_val = serde_json::to_value(&prop_spec).unwrap_or(Value::Null);

            let want_turnaround = args
                .get("renderTurnaround")
                .or_else(|| args.get("render_turnaround"))
                .and_then(Value::as_bool)
                .unwrap_or(false);

            if want_turnaround {
                let ws_root = PathBuf::from(workspace_dir);
                let out_dir = match resolve_isolated_path(workspace_dir, ".aetheria/rig-preview") {
                    Ok(p) => p,
                    Err(e) => return json!({"ok": false, "error": e}),
                };
                let angles = [0.0f32, 90.0, 180.0, 270.0];
                let res = tokio::task::spawn_blocking(move || -> Result<(Vec<Value>, Vec<Value>, Vec<String>), String> {
                    std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
                    let mut imgs = Vec::new();
                    let mut labels = Vec::new();
                    let mut files = Vec::new();
                    for (idx, deg) in angles.iter().enumerate() {
                        let mut spec = aetheria_rig::demo_12s_film_spec();
                        spec.actors.clear();
                        spec.timeline.clear();
                        spec.width = 480;
                        spec.height = 720;
                        let mut turn_prop = prop_spec.clone();
                        turn_prop.yaw = *deg;
                        turn_prop.pos = [0.0, 0.0, 0.0];
                        spec.stage.props.push(turn_prop);
                        spec.camera = vec![aetheria_rig::schema::CameraBeat {
                            t: [0.0, 1.0],
                            mode: "track".to_string(),
                            eye_pos: Some([0.0, 0.90, 2.55]),
                            target_pos: Some([0.0, 0.80, 0.0]),
                            fov: Some(38.0),
                            ..Default::default()
                        }];
                        let png = render_rig_preview_png_sync(spec, Some(ws_root.clone()), 0.1, 480, 720)?;
                        let fname = format!("sdf_turn_{}.png", idx);
                        std::fs::write(out_dir.join(&fname), &png).map_err(|e| e.to_string())?;
                        imgs.push(Value::String(format!("data:image/png;base64,{}", BASE64_STANDARD.encode(&png))));
                        labels.push(json!(format!("{} ({} deg)", fname, *deg as i32)));
                        files.push(format!(".aetheria/rig-preview/{}", fname));
                    }
                    Ok((imgs, labels, files))
                })
                .await;

                return match res {
                    Ok(Ok((imgs, labels, files))) => json!({
                        "ok": true,
                        "outputPath": output_rel,
                        "vertices": mesh.vertices.len(),
                        "triangles": mesh.indices.len() / 3,
                        "prop": prop_val,
                        "turnaroundFiles": files,
                        "_vision_images": imgs,
                        "_vision_image_labels": labels,
                        "usage": "Textured 3D GLB created and rendered across 0/90/180/270 deg turnaround."
                    }),
                    Ok(Err(e)) => json!({"ok": false, "error": e}),
                    Err(e) => json!({"ok": false, "error": format!("Turnaround render failed: {e}")}),
                };
            }

            json!({
                "ok": true,
                "outputPath": output_rel,
                "vertices": mesh.vertices.len(),
                "triangles": mesh.indices.len() / 3,
                "prop": prop_val,
                "usage": "Add returned prop to StageSpec.props; GLB saved at outputPath."
            })
        }
        "blueprint_validate" => crate::tool::rig_blueprint_cmds::execute_blueprint_validate(workspace_dir, args).await,
        "blueprint_build" => crate::tool::rig_blueprint_cmds::execute_blueprint_build(workspace_dir, args).await,
        "compare_silhouette" => crate::tool::rig_blueprint_cmds::execute_compare_silhouette(workspace_dir, args).await,
        other => json!({
            "ok": false,
            "error": format!("Unknown rig_studio action '{}'. Use describe | design_preview | presets | list_clips | preview | qa | render | sprite_ingest | cutout_slice | cutout_bind | blueprint_validate | blueprint_build | compare_silhouette.", other)
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rig_studio_tool_executes_presets_preview_qa_and_blocks_traversal() {
        let tmp = std::env::temp_dir().join(format!("aetheria_rig_tool_test_{}", now_ms()));
        std::fs::create_dir_all(&tmp).expect("mkdir tmp");
        let ws = tmp.to_string_lossy().to_string();

        let presets = execute_rig_studio(&ws, &json!({ "action": "presets" })).await;
        assert_eq!(presets["ok"], true);
        assert!(presets["characters"].as_array().is_some_and(|a| a.len() >= 8));
        assert!(presets["fcurvePresets"].as_array().is_some_and(|a| a.len() >= 6));

        let desc = execute_rig_studio(&ws, &json!({ "action": "describe" })).await;
        assert_eq!(desc["ok"], true);
        assert_eq!(desc["controlChannels"]["channels"].as_array().map(|a| a.len()), Some(33));
        assert_eq!(desc["controlRigRanges"]["jumpHeight"], json!([0.0, 2.0]));

        let clips = execute_rig_studio(&ws, &json!({ "action": "list_clips" })).await;
        assert_eq!(clips["ok"], true);
        assert!(clips["clips"].as_array().is_some_and(|a| a.len() >= 7));
        let clips_str = clips.to_string();
        assert!(!clips_str.contains(".bvh"), "LLM view must never expose raw .bvh paths");

        // Write valid 9:16 rig-film.json inside temp workspace
        let mut spec = aetheria_rig::demo_12s_film_spec();
        spec.width = 540;
        spec.height = 960;
        spec.anime_stepped_fps = Some(12);
        std::fs::write(tmp.join("rig-film.json"), serde_json::to_string_pretty(&spec).expect("json"))
            .expect("write spec");

        let prev = execute_rig_studio(&ws, &json!({ "action": "preview", "timestamps": [0.5] })).await;
        assert_eq!(prev["ok"], true, "preview failed: {:?}", prev);
        assert_eq!(prev["_vision_images"].as_array().map(|a| a.len()), Some(1));
        assert!(tmp.join(".aetheria/rig-preview/rig_preview_0.png").is_file());

        let dp = execute_rig_studio(&ws, &json!({ "action": "design_preview" })).await;
        assert_eq!(dp["ok"], true);
        assert_eq!(dp["qaV2"]["schema"], "aetheria.channel_qa.v1");

        let qa = execute_rig_studio(&ws, &json!({ "action": "qa" })).await;
        assert_eq!(qa["ok"], true, "qa failed: {:?}", qa);
        assert_eq!(qa["report"]["schema"], "aetheria.rig_qa.v1");
        assert_eq!(qa["qaV2"]["schema"], "aetheria.channel_qa.v1");
        assert!(tmp.join("output/rig-qa-strip.png").is_file());

        // Unknown clip_id must be rejected cleanly by [PERIKSA]
        let mut bad_clip_spec = aetheria_rig::demo_12s_film_spec();
        bad_clip_spec.timeline[0].clip_id = Some("wild_unknown_backflip".to_string());
        std::fs::write(tmp.join("bad-clip.json"), serde_json::to_string(&bad_clip_spec).expect("json"))
            .expect("write bad spec");
        let bad_clip = execute_rig_studio(&ws, &json!({ "action": "qa", "specPath": "bad-clip.json" })).await;
        assert_eq!(bad_clip["ok"], false);
        assert!(bad_clip["error"].as_str().unwrap_or("").contains("[PERIKSA]"));

        // Path traversal must be rejected cleanly
        let bad = execute_rig_studio(&ws, &json!({ "action": "preview", "specPath": "../../outside.json" })).await;
        assert_eq!(bad["ok"], false);

        // Cut-out 2.5D slice + bind via rig_studio + path traversal rejection
        let mut sheet_rgba = vec![247u8; 100 * 80 * 4];
        for i in (0..sheet_rgba.len()).step_by(4) {
            sheet_rgba[i + 1] = 242;
            sheet_rgba[i + 2] = 224;
            sheet_rgba[i + 3] = 255;
        }
        for y in 15..55 {
            for x in 20..70 {
                let p = (y * 100 + x) * 4;
                sheet_rgba[p] = 215;
                sheet_rgba[p + 1] = 155;
                sheet_rgba[p + 2] = 120;
            }
        }
        let char_dir = tmp.join("characters").join("unit_girl");
        std::fs::create_dir_all(&char_dir).expect("mkdir char");
        let sheet_png = aetheria_rig::encode_rgba_png(100, 80, sheet_rgba).expect("png");
        std::fs::write(char_dir.join("sheet.png"), sheet_png).expect("write sheet");

        let cs = execute_rig_studio(
            &ws,
            &json!({
                "action": "cutout_slice",
                "inputImagePath": "characters/unit_girl/sheet.png",
                "outputDir": "characters/unit_girl"
            }),
        )
        .await;
        assert_eq!(cs["ok"], true, "cutout_slice failed: {:?}", cs);
        assert_eq!(cs["manifest"]["parts"].as_array().map(|a| a.len()), Some(1));
        assert_eq!(cs["_vision_images"].as_array().map(|a| a.len()), Some(1));

        let cb = execute_rig_studio(
            &ws,
            &json!({
                "action": "cutout_bind",
                "characterDir": "characters/unit_girl",
                "name": "unit_girl",
                "bindings": { "1": "Head" },
                "partTree": [{ "id": "root", "slot": "body" }],
                "skins": [{ "id": "winter", "overrides": [{ "slot": "body", "visible": true }] }],
                "skinPresets": [{ "id": "winter-look", "skins": ["winter"] }]
            }),
        )
        .await;
        assert_eq!(cb["ok"], true, "cutout_bind failed: {:?}", cb);
        assert!(char_dir.join("cutout-rig.json").is_file());
        let ls = execute_rig_studio(&ws, &json!({ "action": "list_skins", "characterDir": "characters/unit_girl" })).await;
        assert_eq!(ls["ok"], true, "list_skins failed: {:?}", ls);
        assert_eq!(ls["skinPresets"][0]["id"], "winter-look");
        let mut set_skin_spec = aetheria_rig::demo_12s_film_spec();
        set_skin_spec.actors[0].cutout_rig = Some("characters/unit_girl/cutout-rig.json".into());
        std::fs::write(tmp.join("skin-film.json"), serde_json::to_string_pretty(&set_skin_spec).unwrap()).unwrap();
        let set_skin = execute_rig_studio(&ws, &json!({ "action": "set_skin_preset", "specPath": "skin-film.json", "characterDir": "characters/unit_girl", "presetId": "winter-look" })).await;
        assert_eq!(set_skin["ok"], true, "set_skin_preset failed: {:?}", set_skin);
        let changed: Value = serde_json::from_slice(&std::fs::read(tmp.join("skin-film.json")).unwrap()).unwrap();
        assert_eq!(changed["actors"][0]["skinPreset"], "winter-look");

        let cs_bad = execute_rig_studio(
            &ws,
            &json!({
                "action": "cutout_slice",
                "inputImagePath": "../../outside.png",
                "outputDir": "characters/unit_girl"
            }),
        )
        .await;
        assert_eq!(cs_bad["ok"], false);

        let cs_edits = execute_rig_studio(
            &ws,
            &json!({
                "action": "cutout_slice",
                "inputImagePath": "characters/unit_girl/sheet.png",
                "outputDir": "characters/unit_girl_edits",
                "vectorize": true,
                "pinnedColors": ["#e04868"],
                "excludedColors": ["#d79b78"]
            }),
        )
        .await;
        assert_eq!(cs_edits["ok"], true, "cutout_slice PaletteEdits failed: {:?}", cs_edits);
        let pal = cs_edits["manifest"]["parts"][0]["paletteHex"]
            .as_array()
            .expect("paletteHex array");
        assert!(pal.iter().any(|v| v.as_str() == Some("#e04868")), "pinned color missing: {:?}", pal);
        assert!(!pal.iter().any(|v| v.as_str() == Some("#d79b78")), "excluded color present: {:?}", pal);

        let cs_bad_hex = execute_rig_studio(
            &ws,
            &json!({
                "action": "cutout_slice",
                "inputImagePath": "characters/unit_girl/sheet.png",
                "outputDir": "characters/unit_girl_edits",
                "vectorize": true,
                "pinnedColors": ["not-a-color"]
            }),
        )
        .await;
        assert_eq!(cs_bad_hex["ok"], false);
        assert!(cs_bad_hex["error"].as_str().unwrap_or("").contains("[PERIKSA]"));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
