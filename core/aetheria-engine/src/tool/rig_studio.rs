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
            "enum": ["describe", "presets", "list_clips", "design_preview", "preview", "qa", "render", "sprite_ingest", "cutout_slice", "cutout_bind", "list_skins", "set_skin_preset", "blueprint_validate", "blueprint_build", "compare_silhouette", "sheet_ingest", "sdf_extrude", "sheet_split", "visual_hull", "auto_rig_hull", "bake_turnaround", "asset_validate", "cutout_propose", "cutout_adjust", "job_ledger", "artist_plan", "artist_repair"],
            "description": "Operation: `describe`, `presets`, `list_clips`, `design_preview`, `preview`, `qa`, `render`, ..., `artist_plan` (compile & validate `Artist3dConstructionPlan` + optional preview PNG), `artist_repair` (targeted single-component repair on an `Artist3dConstructionPlan`)."
        },
        "specPath": { "type": "string", "description": "Workspace-relative path to `rig-film.json` (default: `rig-film.json`)." },
        "topic": { "type": "string", "enum": ["recipes", "channels", "semantics", "errors", "capabilities", "styles", "props", "plan", "geometry_ops"], "description": "For `describe`: optional compact topic (`<= 2 KiB`, generated from data)." },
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
        "view": { "type": "string", "enum": ["front", "three_quarter", "side", "three_quarter_back", "back"], "description": "For `cutout_bind`: camera view slot (`front` default, `three_quarter`, `side`, `three_quarter_back`, or `back`)." },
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
        "renderTurnaround": { "type": "boolean", "description": "For `sdf_extrude`: render N-angle orthographic turnaround atlas & preview frames into `.aetheria/rig-preview/` and attach to vision context." },
        "propPath": { "type": "string", "description": "For `bake_turnaround`: workspace-relative `.glb` prop/mesh path to orbit in orthographic view." }
    }) {
        props.extend(extra);
    }
    if let Value::Object(extra2) = json!({
        "frameCount": { "type": "integer", "description": "For `bake_turnaround` or `renderTurnaround`: number of angles (4..64, default 8 or 16)." },
        "frameWidth": { "type": "integer", "description": "Turnaround tile width in px (32..1024, default 256)." },
        "frameHeight": { "type": "integer", "description": "Turnaround tile height in px (32..1024, default 256)." },
        "angleOffsetDeg": { "type": "number", "description": "Starting yaw angle offset in degrees (default 0)." },
        "pitchDeg": { "type": "number", "description": "Elevation pitch angle in degrees (default 0)." },
        "ortho": { "type": "boolean", "description": "Use locked orthographic projection (default true)." },
        "pixelQuantize": { "type": "object", "description": "Optional `{ targetW, targetH, maxColors }` pixel-art grid & OKLab quantization pass per frame." },
        "outputPrefix": { "type": "string", "description": "For `bake_turnaround`: output filename prefix inside `outputDir` (default `turnaround`)." },
        "saveFrames": { "type": "boolean", "description": "For `bake_turnaround`: also write individual `<prefix>_frame_XX.png` files (default true when frameCount <= 8)." },
        "views": { "type": "array", "items": { "type": "object" }, "description": "For `visual_hull`: array of `{ angleDeg, pitchDeg?, centerlineXNorm?, imagePath }` calibrated view images (2..12 views, e.g. front 0, right 90, back 180, left 270), or `manifestPath` to `views.json`." },
        "manifestPath": { "type": "string", "description": "For `visual_hull` (`views.json`) or `asset_validate` (`assets.json`)." },
        "autoMirror": { "type": "boolean", "description": "For `visual_hull` (default false): mirror asymmetric 1..179 deg views cleanly to 181..359 deg (e.g. fill 225/270/315 from 135/90/45 on 5-view 0..180 sheets)." },
        "inputGlbPath": { "type": "string", "description": "For `auto_rig_hull`: workspace-relative static `.glb` path (e.g. from `visual_hull`)." },
        "armAngleDeg": { "type": "number", "description": "For `auto_rig_hull`: optional outward A-pose arm angle in degrees (omit for auto estimate)." },
        "renderPreview": { "type": "boolean", "description": "For `auto_rig_hull`: render multi-angle posed skeletal deformation strip into `.aetheria/rig-preview/`." },
        "expectedViews": { "type": "integer", "description": "For `sheet_split`: expected horizontal character view columns (e.g. 5 for front/3/4/side/3/4-back/back)." },
        "separateProps": { "type": "boolean", "description": "For `sheet_split`: save secondary disconnected props into `props/` and omit from views." },
        "propId": { "type": "string" },
        "position": { "type": "array", "items": { "type": "number" } },
        "scale": { "type": "number" },
        "color": { "type": "string" },
        "renderImagePath": { "type": "string", "description": "For `compare_silhouette`: workspace-relative rendered frame path." },
        "sheetPath": { "type": "string", "description": "For `sheet_ingest` or multi-view `compare_silhouette`: workspace-relative model sheet image path." },
        "characterId": { "type": "string", "description": "For `sheet_ingest` or multi-view `compare_silhouette`: character folder id under `characters/<id>`." },
        "sidecarPath": { "type": "string", "description": "For multi-view `compare_silhouette`: workspace-relative path to `sheet.json`." },
        "paletteRulesPath": { "type": "string", "description": "For `sheet_ingest`: optional workspace-relative OKLab palette slot rules JSON override." },
        "alignment": { "type": "string", "enum": ["feetBottom+bboxCenter", "feetBottom+medianTorsoX"], "description": "For multi-view `compare_silhouette`: silhouette alignment mode." }
    }) {
        props.extend(extra2);
    }
    if let Value::Object(extra3) = json!({
        "reviewPath": { "type": "string", "description": "For `asset_validate`: workspace-relative path to `review.json`." },
        "assembledImagePath": { "type": "string", "description": "For `cutout_propose`: assembled reference view PNG path." },
        "partsManifestPath": { "type": "string", "description": "For `cutout_propose`: workspace-relative path to `cutout-slices.json`." },
        "scales": { "type": "array", "items": { "type": "number" }, "description": "Optional candidate scale multipliers for `cutout_propose`." },
        "initLedger": { "type": "boolean", "description": "For `cutout_propose`: initialize `cutout-adjustments.json` if missing (default true)." },
        "ledgerPath": { "type": "string", "description": "For `cutout_adjust` or `job_ledger`: path to ledger JSON." },
        "subAction": { "type": "string", "description": "For `cutout_adjust` (`apply|revert_last|approve`) or `job_ledger` (`status|record_intent|transition`)." },
        "partId": { "type": "string", "description": "For `cutout_adjust`: target part ID." },
        "dxPx": { "type": "number" },
        "dyPx": { "type": "number" },
        "pivotDx": { "type": "number" },
        "pivotDy": { "type": "number" },
        "zOrderDelta": { "type": "integer" },
        "scaleMul": { "type": "number" },
        "evidence": { "type": "string" },
        "recordId": { "type": "integer" },
        "verdict": { "type": "string" },
        "assetId": { "type": "string" },
        "step": { "type": "string" },
        "generator": { "type": "string" },
        "model": { "type": "string" },
        "promptSummary": { "type": "string" },
        "seed": { "type": "integer" },
        "license": { "type": "string" },
        "allowRetryFailed": { "type": "boolean" },
        "jobId": { "type": "string" },
        "nextStatus": { "type": "string" },
        "costUsd": { "type": "number" },
        "jobError": { "type": "string" },
        "plan": {
            "type": "object",
            "description": "For `artist_plan` and `artist_repair`: `Artist3dConstructionPlan` JSON (`intent`, `design`, `complexity`, `seed`, `components`, `relationships`, `allowFloating`)."
        },
        "previewOutPath": {
            "type": "string",
            "description": "For `artist_plan` and `artist_repair`: workspace-relative PNG output path for headless preview rendering."
        },
        "componentId": {
            "type": "string",
            "description": "For `artist_repair`: target component ID inside `plan.components` to replace without rebuilding unaffected components."
        },
        "replacement": {
            "type": "object",
            "description": "For `artist_repair`: replacement `ArtistComponentSpec` JSON (must keep `id == componentId`)."
        },
        "planIteration": {
            "type": "integer",
            "description": "Optional 1-based planning iteration counter for `artist_plan` budget enforcement."
        },
        "repairIteration": {
            "type": "integer",
            "description": "Optional 1-based repair iteration counter for `artist_repair` budget enforcement."
        },
        "toolCallCount": {
            "type": "integer",
            "description": "Optional cumulative tool call counter for budget enforcement."
        }
    }) {
        props.extend(extra3);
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

fn load_workspace_rig_spec_tolerant(
    ws_dir: &str,
    spec_rel: &str,
) -> Result<(RigFilmSpec, PathBuf, aetheria_rig::intent_feedback::TolerantInspection), (String, Option<aetheria_rig::intent_feedback::TolerantInspection>)> {
    let ws_root = Path::new(ws_dir);
    let full = resolve_isolated_path(ws_dir, spec_rel).map_err(|e| (e, None))?;
    if !contains_path(ws_root, &full) {
        return Err((format!("specPath '{}' escapes isolated workspace", spec_rel), None));
    }
    let raw = std::fs::read_to_string(&full)
        .map_err(|e| (format!("Failed reading '{}': {}", spec_rel, e), None))?;
    let raw_val: Value = serde_json::from_str(&raw)
        .map_err(|e| (format!("Invalid JSON in '{}': {}", spec_rel, e), None))?;
    let tol = aetheria_rig::intent_feedback::inspect_rig_film_raw(&raw_val);
    let spec: RigFilmSpec = serde_json::from_value(tol.normalized_doc.clone())
        .map_err(|e| (format!("[PERIKSA] Skema '{}' tidak valid: {}", spec_rel, e), Some(tol.clone())))?;
    spec.validate().map_err(|e| (e, Some(tol.clone())))?;
    let proj_root = full.parent().unwrap_or(ws_root).to_path_buf();
    Ok((spec, proj_root, tol))
}

fn attach_tolerant_feedback(resp: &mut Value, tol: &aetheria_rig::intent_feedback::TolerantInspection) {
    if !tol.unknown_keys.is_empty() {
        resp["unknownKeys"] = json!(tol.unknown_keys);
    }
    if !tol.normalized.is_empty() {
        resp["normalized"] = json!(tol.normalized);
    }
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
            if let Some(topic) = args.get("topic").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                if topic.eq_ignore_ascii_case("capabilities") {
                    return crate::studio::motion_registry::discover_motion_engines().describe_capabilities_compact();
                }
                if topic.eq_ignore_ascii_case("styles") {
                    let styles: Vec<String> = aetheria_rig::world_catalog::StylePackCatalog::load_embedded()
                        .styles.into_iter().map(|s| s.id).collect();
                    return json!({ "ok": true, "topic": "styles", "schema": "aetheria.style/v1", "usage": "Set RigFilmSpec.style or scenePlan.style to an id or *.style.json path", "styles": styles });
                }
                if topic.eq_ignore_ascii_case("geometry_ops") {
                    return crate::studio::artist_3d::describe_geometry_ops_compact();
                }
                if topic.eq_ignore_ascii_case("props") {
                    let kinds = aetheria_rig::world_catalog::PropCatalog::cached().all_kinds();
                    return json!({ "ok": true, "topic": "props", "usage": "Use kind from catalog, *.prop.json, sdf_mesh:<glb>, or PropSpec.generator", "kinds": kinds });
                }
                if topic.eq_ignore_ascii_case("plan") {
                    return json!({ "ok": true, "topic": "plan", "schema": "SceneMotionIntent.scenePlan", "fields": ["actors[{id,preset|blueprintPath,pos,yaw}]", "props[{id,kind,pos,color}]", "beats[{id,t,actor,base,intent,expression}]", "camera", "physics", "style"] });
                }
                return match aetheria_rig::intent_feedback::describe_topic_compact(topic) {
                    Ok(v) => v,
                    Err(e) => json!({ "ok": false, "error": e }),
                };
            }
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
            let recipe_ids = aetheria_rig::recipe::RecipeCatalog::load_embedded().ids();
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
                "recipes": recipe_ids,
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
            let (spec, proj_root, tol) = match load_workspace_rig_spec_tolerant(workspace_dir, &spec_rel) {
                Ok(v) => v,
                Err((e, tol_opt)) => {
                    let mut err_resp = json!({ "ok": false, "error": e });
                    if let Some(ref t) = tol_opt {
                        attach_tolerant_feedback(&mut err_resp, t);
                        if !t.suggestions.is_empty() {
                            err_resp["suggestions"] = json!(t.suggestions);
                        }
                    }
                    return err_resp;
                }
            };
            let scene = match RigScene::new(spec.clone(), Some(proj_root.clone())) {
                Ok(s) => s,
                Err(e) => {
                    let mut err_resp = json!({ "ok": false, "error": e });
                    attach_tolerant_feedback(&mut err_resp, &tol);
                    if !tol.suggestions.is_empty() {
                        err_resp["suggestions"] = json!(tol.suggestions);
                    }
                    return err_resp;
                }
            };
            let digest = aetheria_rig::intent_feedback::build_scene_digest(&scene);
            let qa_report = evaluate_rig_motion_qa(&scene, Some(12));
            let qa_v2 = evaluate_rig_channel_qa(&scene, Some(12));
            let mut combined_sugg = tol.suggestions.clone();
            combined_sugg.extend(qa_v2.suggestions.clone());
            combined_sugg.truncate(6);
            let mut resp = json!({
                "ok": true,
                "specPath": spec_rel,
                "durationSec": spec.duration_sec(),
                "actorCount": spec.actors.len(),
                "digest": digest,
                "qa": qa_report,
                "qaV2": qa_v2,
            });
            attach_tolerant_feedback(&mut resp, &tol);
            if !combined_sugg.is_empty() {
                resp["suggestions"] = json!(combined_sugg);
            }
            let include_images = args
                .get("includeImages")
                .and_then(Value::as_bool)
                .unwrap_or(false);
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
            let (spec, proj_root, tol) = match load_workspace_rig_spec_tolerant(workspace_dir, &spec_rel) {
                Ok(v) => v,
                Err((e, tol_opt)) => {
                    let mut err_resp = json!({ "ok": false, "error": e });
                    if let Some(ref t) = tol_opt {
                        attach_tolerant_feedback(&mut err_resp, t);
                        if !t.suggestions.is_empty() {
                            err_resp["suggestions"] = json!(t.suggestions);
                        }
                    }
                    return err_resp;
                }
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
            let res = tokio::task::spawn_blocking(move || -> Result<(String, Value, Value, Value, String), String> {
                let mut scene = RigScene::new(spec, Some(proj_root))?;
                let digest = aetheria_rig::intent_feedback::build_scene_digest(&scene);
                let report = evaluate_rig_motion_qa(&scene, None);
                let gate_report = aetheria_rig::motion_qa::evaluate_rig_qa_gate(&report, None);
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
                let gate_val = serde_json::to_value(gate_report).map_err(|e| e.to_string())?;
                let qa_v2_val = serde_json::to_value(qa_v2).map_err(|e| e.to_string())?;
                Ok((digest, report_val, gate_val, qa_v2_val, data_url))
            })
            .await;

            match res {
                Ok(Ok((digest, report, gate_report, qa_v2, data_url))) => {
                    let mut out = json!({
                        "ok": true,
                        "digest": digest,
                        "report": report,
                        "gateReport": gate_report,
                        "qaV2": qa_v2,
                        "stripPath": strip_rel,
                        "output": format!("Rig motion QA completed and attached contact-travel strip ({}) to vision context.", strip_rel),
                        "_vision_images": [data_url],
                        "_vision_image_labels": [format!("{} (green=planted foot, amber=swing)", strip_rel)],
                    });
                    attach_tolerant_feedback(&mut out, &tol);
                    if !tol.suggestions.is_empty() {
                        out["suggestions"] = json!(tol.suggestions);
                    }
                    out
                }
                Ok(Err(e)) => {
                    let mut out = json!({ "ok": false, "error": e });
                    attach_tolerant_feedback(&mut out, &tol);
                    out
                }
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
                let mut cfg = parse_turnaround_config(args, "sdf_relief", 4, 320, 480);
                let out_dir_rel = ".aetheria/rig-preview".to_string();
                let out_dir = match resolve_isolated_path(workspace_dir, &out_dir_rel) {
                    Ok(p) => p,
                    Err(e) => return json!({"ok": false, "error": e}),
                };
                let glb_bytes = glb.clone();
                let save_frames = args.get("saveFrames").and_then(Value::as_bool).unwrap_or(cfg.frame_count <= 8);
                let res = tokio::task::spawn_blocking(move || -> Result<Value, String> {
                    let (loaded_mesh, tex_opt) = aetheria_rig::stage::load_static_glb_prop_mesh(&glb_bytes, "sdf_extrude")?;
                    let mut renderer = RigRenderer::new()?;
                    renderer.upload_mesh(9901, &loaded_mesh);
                    let tex_key = tex_opt.map(|(tw, th, rgba)| {
                        renderer.upload_rgba_texture(9902, tw, th, &rgba);
                        9902u64
                    });
                    if cfg.frame_count > 8 && cfg.columns.is_none() {
                        cfg.columns = Some(4);
                    }
                    let baked = aetheria_rig::turnaround_bake::bake_mesh_turnaround(
                        &mut renderer,
                        9901,
                        tex_key,
                        &loaded_mesh,
                        [1.0, 1.0, 1.0, 1.0],
                        &cfg,
                    )?;
                    persist_turnaround_outputs(&out_dir, &out_dir_rel, "sdf_turnaround", &baked, save_frames)
                })
                .await;

                return match res {
                    Ok(Ok(mut payload)) => {
                        if let Some(obj) = payload.as_object_mut() {
                            obj.insert("outputPath".into(), json!(output_rel));
                            obj.insert("vertices".into(), json!(mesh.vertices.len()));
                            obj.insert("triangles".into(), json!(mesh.indices.len() / 3));
                            obj.insert("prop".into(), prop_val);
                            obj.insert("usage".into(), json!("2.5D textured relief GLB created and baked into N-angle orthographic turnaround atlas."));
                        }
                        payload
                    }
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
        "sheet_split" => execute_sheet_split(workspace_dir, args).await,
        "visual_hull" => execute_visual_hull(workspace_dir, args).await,
        "auto_rig_hull" => execute_auto_rig_hull(workspace_dir, args).await,
        "bake_turnaround" => execute_bake_turnaround(workspace_dir, args).await,
        "blueprint_validate" => crate::tool::rig_blueprint_cmds::execute_blueprint_validate(workspace_dir, args).await,
        "blueprint_build" => crate::tool::rig_blueprint_cmds::execute_blueprint_build(workspace_dir, args).await,
        "compare_silhouette" => crate::tool::rig_blueprint_cmds::execute_compare_silhouette(workspace_dir, args).await,
        "sheet_ingest" => crate::tool::rig_blueprint_cmds::execute_sheet_ingest(workspace_dir, args).await,
        "asset_validate" => crate::tool::rig_pipeline_cmds::execute_asset_validate(workspace_dir, args).await,
        "cutout_propose" => crate::tool::rig_pipeline_cmds::execute_cutout_propose(workspace_dir, args).await,
        "cutout_adjust" => crate::tool::rig_pipeline_cmds::execute_cutout_adjust(workspace_dir, args).await,
        "job_ledger" => crate::tool::rig_pipeline_cmds::execute_job_ledger(workspace_dir, args).await,
        "artist_plan" => {
            let Some(plan_val) = args.get("plan") else {
                return json!({ "ok": false, "errorCode": "MISSING_ARGUMENT", "error": "[PERIKSA] artist_plan requires `plan` object" });
            };
            let plan: crate::studio::artist_3d::Artist3dConstructionPlan = match serde_json::from_value(plan_val.clone()) {
                Ok(p) => p,
                Err(e) => return json!({ "ok": false, "errorCode": "INVALID_PLAN_SCHEMA", "error": format!("[PERIKSA] invalid Artist3dConstructionPlan: {e}") }),
            };
            let preview_path = match args.get("previewOutPath").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                Some(rel) => match resolve_isolated_path(workspace_dir, rel) {
                    Ok(p) => Some(p),
                    Err(e) => return json!({ "ok": false, "errorCode": "PATH_ISOLATION_ERROR", "error": e }),
                },
                None => None,
            };
            let plan_iter = args.get("planIteration").and_then(Value::as_u64).unwrap_or(1) as usize;
            let tool_calls = args.get("toolCallCount").and_then(Value::as_u64).unwrap_or(1) as usize;
            match crate::studio::artist_3d::execute_artist_plan_with_usage(&plan, preview_path.as_deref(), plan_iter, tool_calls) {
                Ok(rep) => serde_json::to_value(rep).unwrap_or_else(|e| json!({ "ok": false, "error": e.to_string() })),
                Err(e) => {
                    let code = crate::studio::artist_3d::classify_artist_error(&e);
                    json!({ "ok": false, "errorCode": code, "error": e })
                }
            }
        }
        "artist_repair" => {
            let (Some(plan_val), Some(comp_id), Some(repl_val)) = (
                args.get("plan"),
                args.get("componentId").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()),
                args.get("replacement"),
            ) else {
                return json!({ "ok": false, "errorCode": "MISSING_ARGUMENT", "error": "[PERIKSA] artist_repair requires `plan`, non-empty `componentId`, and `replacement`" });
            };
            let mut plan: crate::studio::artist_3d::Artist3dConstructionPlan = match serde_json::from_value(plan_val.clone()) {
                Ok(p) => p,
                Err(e) => return json!({ "ok": false, "errorCode": "INVALID_PLAN_SCHEMA", "error": format!("[PERIKSA] invalid plan: {e}") }),
            };
            let repl: crate::studio::artist_3d::ArtistComponentSpec = match serde_json::from_value(repl_val.clone()) {
                Ok(r) => r,
                Err(e) => return json!({ "ok": false, "errorCode": "INVALID_COMPONENT_SCHEMA", "error": format!("[PERIKSA] invalid replacement: {e}") }),
            };
            let preview_path = match args.get("previewOutPath").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                Some(rel) => match resolve_isolated_path(workspace_dir, rel) {
                    Ok(p) => Some(p),
                    Err(e) => return json!({ "ok": false, "errorCode": "PATH_ISOLATION_ERROR", "error": e }),
                },
                None => None,
            };
            let repair_iter = args.get("repairIteration").and_then(Value::as_u64).unwrap_or(1) as usize;
            let tool_calls = args.get("toolCallCount").and_then(Value::as_u64).unwrap_or(1) as usize;
            match crate::studio::artist_3d::repair_artist_component_with_usage(&mut plan, comp_id, repl, preview_path.as_deref(), repair_iter, tool_calls) {
                Ok(rep) => json!({ "ok": true, "report": rep, "updatedPlan": plan }),
                Err(e) => {
                    let code = crate::studio::artist_3d::classify_artist_error(&e);
                    json!({ "ok": false, "errorCode": code, "error": e })
                }
            }
        }
        other => json!({
            "ok": false,
            "error": format!("Unknown rig_studio action '{}'. Use describe | design_preview | presets | list_clips | preview | qa | render | sprite_ingest | cutout_slice | cutout_bind | blueprint_validate | blueprint_build | compare_silhouette | sheet_ingest | sdf_extrude | sheet_split | visual_hull | auto_rig_hull | bake_turnaround | asset_validate | cutout_propose | cutout_adjust | job_ledger.", other)
        }),
    }
}

fn parse_turnaround_config(
    args: &Value,
    default_source_type: &str,
    default_frames: usize,
    default_w: u32,
    default_h: u32,
) -> aetheria_rig::turnaround_bake::TurnaroundBakeConfig {
    let frame_count = args
        .get("frameCount")
        .or_else(|| args.get("turnaroundFrames"))
        .and_then(Value::as_u64)
        .map(|v| (v as usize).clamp(4, 64))
        .unwrap_or(default_frames);
    let fw = args
        .get("frameWidth")
        .and_then(Value::as_u64)
        .map(|v| (v as u32).clamp(32, 1024))
        .unwrap_or(default_w);
    let fh = args
        .get("frameHeight")
        .and_then(Value::as_u64)
        .map(|v| (v as u32).clamp(32, 1024))
        .unwrap_or(default_h);
    let ortho = args.get("ortho").and_then(Value::as_bool).unwrap_or(true);
    let pitch_deg = args.get("pitchDeg").and_then(Value::as_f64).unwrap_or(0.0) as f32;
    let angle_offset_deg = args.get("angleOffsetDeg").and_then(Value::as_f64).unwrap_or(0.0) as f32;
    let columns = args
        .get("columns")
        .and_then(Value::as_u64)
        .map(|v| (v as usize).clamp(1, frame_count));
    let source_type = args
        .get("sourceType")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_source_type)
        .to_string();
    let pixel_quantize: Option<aetheria_rig::turnaround_bake::TurnaroundPixelQuantize> = args
        .get("pixelQuantize")
        .and_then(|v| serde_json::from_value(v.clone()).ok());
    aetheria_rig::turnaround_bake::TurnaroundBakeConfig {
        frame_width: fw,
        frame_height: fh,
        frame_count,
        angle_offset_deg,
        pitch_deg,
        ortho,
        margin: args.get("margin").and_then(Value::as_f64).unwrap_or(0.08) as f32,
        columns,
        source_type,
        pixel_quantize,
    }
}

fn persist_turnaround_outputs(
    out_dir: &Path,
    out_dir_rel: &str,
    prefix: &str,
    baked: &aetheria_rig::turnaround_bake::TurnaroundBakeResult,
    save_frames: bool,
) -> Result<Value, String> {
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let atlas_name = format!("{prefix}.atlas.png");
    let meta_name = format!("{prefix}.atlas.json");
    let atlas_png = aetheria_rig::encode_rgba_png(
        baked.metadata.atlas_width,
        baked.metadata.atlas_height,
        baked.atlas_rgba.clone(),
    )?;
    std::fs::write(out_dir.join(&atlas_name), &atlas_png).map_err(|e| e.to_string())?;
    std::fs::write(
        out_dir.join(&meta_name),
        serde_json::to_string_pretty(&baked.metadata).unwrap_or_default(),
    )
    .map_err(|e| e.to_string())?;

    let prefix_rel = out_dir_rel.trim_end_matches('/').replace('\\', "/");
    let atlas_rel = format!("{prefix_rel}/{atlas_name}");
    let meta_rel = format!("{prefix_rel}/{meta_name}");
    let mut files = vec![atlas_rel.clone(), meta_rel.clone()];
    let mut imgs = vec![Value::String(format!(
        "data:image/png;base64,{}",
        BASE64_STANDARD.encode(&atlas_png)
    ))];
    let mut labels = vec![json!(format!(
        "{atlas_name} ({} angles, ortho={})",
        baked.metadata.frame_count, baked.metadata.ortho
    ))];

    if save_frames {
        for (idx, frame_rgba) in baked.frames_rgba.iter().enumerate() {
            let fpng = aetheria_rig::encode_rgba_png(
                baked.metadata.frame_width,
                baked.metadata.frame_height,
                frame_rgba.clone(),
            )?;
            let fname = format!("{prefix}_frame_{idx:02}.png");
            std::fs::write(out_dir.join(&fname), &fpng).map_err(|e| e.to_string())?;
            files.push(format!("{prefix_rel}/{fname}"));
            if baked.frames_rgba.len() <= 8 {
                imgs.push(Value::String(format!(
                    "data:image/png;base64,{}",
                    BASE64_STANDARD.encode(&fpng)
                )));
                labels.push(json!(format!(
                    "{fname} ({} deg)",
                    baked.metadata.frames[idx].angle_deg.round() as i32
                )));
            }
        }
    }

    Ok(json!({
        "ok": true,
        "atlasPath": atlas_rel,
        "metadataPath": meta_rel,
        "turnaroundFiles": files,
        "metadata": baked.metadata,
        "qa": baked.metadata.qa,
        "honestTier": baked.metadata.honest_tier,
        "_vision_images": imgs,
        "_vision_image_labels": labels,
    }))
}

async fn execute_sheet_split(workspace_dir: &str, args: &Value) -> Value {
    let input_rel = match args
        .get("inputImagePath")
        .or_else(|| args.get("input_image_path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(v) => v.to_string(),
        None => {
            return json!({
                "ok": false,
                "error": "[PERIKSA] sheet_split memerlukan `inputImagePath` ke gambar character turnaround sheet."
            });
        }
    };
    let output_rel = args
        .get("outputDir")
        .or_else(|| args.get("output_dir"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("characters/sheet_views")
        .trim_end_matches('/')
        .to_string();

    let input_path = match resolve_isolated_path(workspace_dir, &input_rel) {
        Ok(p) if contains_path(Path::new(workspace_dir), &p) => p,
        Ok(_) => return json!({ "ok": false, "error": "inputImagePath escapes isolated workspace" }),
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let output_dir = match crate::tool::resolve_writable_isolated_path(workspace_dir, &output_rel) {
        Ok(p) if contains_path(Path::new(workspace_dir), &p) => p,
        Ok(_) => return json!({ "ok": false, "error": "outputDir escapes isolated workspace" }),
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    let labels: Vec<aetheria_rig::sheet_split::SheetViewLabel> = args
        .get("labels")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();

    let key_rgb = args
        .get("keyColor")
        .or_else(|| args.get("key_color"))
        .and_then(Value::as_str)
        .and_then(|raw| {
            let hex = raw.trim().trim_start_matches('#');
            if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            Some([
                u8::from_str_radix(&hex[0..2], 16).ok()?,
                u8::from_str_radix(&hex[2..4], 16).ok()?,
                u8::from_str_radix(&hex[4..6], 16).ok()?,
            ])
        });

    let opts = aetheria_rig::sheet_split::SheetSplitOptions {
        expected_views: args
            .get("expectedViews")
            .or_else(|| args.get("expected_views"))
            .and_then(Value::as_u64)
            .map(|n| (n as usize).clamp(2, 12)),
        labels,
        key_rgb,
        tolerance: args
            .get("tolerance")
            .and_then(Value::as_f64)
            .unwrap_or(0.14) as f32,
        target_width: args
            .get("targetWidth")
            .or_else(|| args.get("frameWidth"))
            .and_then(Value::as_u64)
            .unwrap_or(384) as u32,
        target_height: args
            .get("targetHeight")
            .or_else(|| args.get("frameHeight"))
            .and_then(Value::as_u64)
            .unwrap_or(512) as u32,
        body_height_frac: args
            .get("bodyHeightFrac")
            .and_then(Value::as_f64)
            .unwrap_or(0.86) as f32,
        separate_props: args
            .get("separateProps")
            .or_else(|| args.get("separate_props"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
    };

    let out_dir_clone = output_dir.clone();
    let res = tokio::task::spawn_blocking(move || {
        aetheria_rig::sheet_split::split_character_sheet(&input_path, &out_dir_clone, &opts)
    })
    .await;

    match res {
        Ok(Ok(manifest)) => {
            let mut imgs = Vec::new();
            let mut img_labels = Vec::new();
            if let Ok(prev_bytes) = std::fs::read(output_dir.join(&manifest.preview_image)) {
                imgs.push(Value::String(format!(
                    "data:image/png;base64,{}",
                    BASE64_STANDARD.encode(&prev_bytes)
                )));
                img_labels.push(json!(format!(
                    "sheet_views_preview ({} views, height var {:.2}%, baseline drift {:.2} px)",
                    manifest.views.len(),
                    manifest.max_body_height_variance_pct,
                    manifest.max_baseline_drift_px
                )));
            }
            let norm_out = output_rel.replace('\\', "/");
            json!({
                "ok": true,
                "outputDir": norm_out,
                "manifestPath": format!("{norm_out}/views.json"),
                "previewPath": format!("{norm_out}/{}", manifest.preview_image),
                "manifest": manifest,
                "_vision_images": imgs,
                "_vision_image_labels": img_labels,
            })
        }
        Ok(Err(e)) => json!({ "ok": false, "error": e }),
        Err(e) => json!({ "ok": false, "error": format!("sheet_split worker failed: {e}") }),
    }
}

async fn execute_visual_hull(workspace_dir: &str, args: &Value) -> Value {
    let output_rel = args
        .get("outputPath")
        .or_else(|| args.get("output_path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("assets/props/visual-hull.glb")
        .to_string();
    let output_path = match crate::tool::resolve_writable_isolated_path(workspace_dir, &output_rel) {
        Ok(p) if contains_path(Path::new(workspace_dir), &p) => p,
        Ok(_) => return json!({ "ok": false, "error": "outputPath escapes isolated workspace" }),
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    let mut views = Vec::new();
    if let Some(man_rel) = args
        .get("manifestPath")
        .or_else(|| args.get("manifest_path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let man_full = match resolve_isolated_path(workspace_dir, man_rel) {
            Ok(p) if contains_path(Path::new(workspace_dir), &p) => p,
            Ok(_) => return json!({ "ok": false, "error": "manifestPath escapes isolated workspace" }),
            Err(e) => return json!({ "ok": false, "error": e }),
        };
        let raw_man = match std::fs::read_to_string(&man_full) {
            Ok(s) => s,
            Err(e) => return json!({ "ok": false, "error": format!("Failed reading manifestPath '{}': {e}", man_rel) }),
        };
        let manifest: aetheria_rig::sheet_split::SheetSplitManifest = match serde_json::from_str(&raw_man) {
            Ok(m) => m,
            Err(e) => return json!({ "ok": false, "error": format!("Invalid views.json '{}': {e}", man_rel) }),
        };
        if let Err(e) = aetheria_rig::sheet_split::validate_sheet_split_manifest(&manifest, 1.5, 1.5) {
            return json!({ "ok": false, "error": e });
        }
        let man_dir = man_full.parent().unwrap_or_else(|| Path::new(workspace_dir));
        for entry in manifest.views {
            let img_full = man_dir.join(&entry.file);
            if !contains_path(Path::new(workspace_dir), &img_full) {
                return json!({ "ok": false, "error": format!("Manifest view '{}' escapes workspace", entry.file) });
            }
            let bytes = match std::fs::read(&img_full) {
                Ok(b) => b,
                Err(e) => return json!({ "ok": false, "error": format!("Gagal membaca view '{}': {e}", entry.file) }),
            };
            let (vw, vh, rgba) = match aetheria_rig::decode_rgba_image(&bytes) {
                Ok(v) => v,
                Err(e) => return json!({ "ok": false, "error": format!("Gagal decode view '{}': {e}", entry.file) }),
            };
            views.push(aetheria_rig::visual_hull::VisualHullView {
                yaw_deg: entry.angle_deg,
                pitch_deg: entry.pitch_deg,
                width: vw,
                height: vh,
                rgba,
                centerline_x_norm: Some(entry.centerline_x_norm),
            });
        }
    } else {
        let raw_views = match args.get("views").and_then(Value::as_array) {
            Some(v) if v.len() >= 2 => v,
            _ => {
                return json!({
                    "ok": false,
                    "error": "[PERIKSA] visual_hull memerlukan `manifestPath` ke `views.json` atau array `views` minimal 2 entri `{ angleDeg, pitchDeg?, imagePath }`."
                });
            }
        };

        for (idx, item) in raw_views.iter().enumerate() {
            let img_rel = match item
                .get("imagePath")
                .or_else(|| item.get("image_path"))
                .or_else(|| item.get("path"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(s) => s,
                None => {
                    return json!({
                        "ok": false,
                        "error": format!("[PERIKSA] visual_hull views[{idx}] wajib menyertakan `imagePath`.")
                    });
                }
            };
            let img_full = match resolve_isolated_path(workspace_dir, img_rel) {
                Ok(p) if contains_path(Path::new(workspace_dir), &p) => p,
                Ok(_) => return json!({ "ok": false, "error": "view imagePath escapes isolated workspace" }),
                Err(e) => return json!({ "ok": false, "error": e }),
            };
            let bytes = match std::fs::read(&img_full) {
                Ok(b) => b,
                Err(e) => {
                    return json!({
                        "ok": false,
                        "error": format!("Gagal membaca views[{idx}] '{}': {e}", img_rel)
                    });
                }
            };
            let (vw, vh, rgba) = match aetheria_rig::decode_rgba_image(&bytes) {
                Ok(v) => v,
                Err(e) => {
                    return json!({
                        "ok": false,
                        "error": format!("Gagal decode views[{idx}] '{}': {e}", img_rel)
                    });
                }
            };
            let yaw_deg = item
                .get("angleDeg")
                .or_else(|| item.get("angle_deg"))
                .or_else(|| item.get("yawDeg"))
                .and_then(Value::as_f64)
                .unwrap_or((idx as f64) * (360.0 / raw_views.len() as f64)) as f32;
            let pitch_deg = item
                .get("pitchDeg")
                .or_else(|| item.get("pitch_deg"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0) as f32;
            let centerline_x_norm = item
                .get("centerlineXNorm")
                .or_else(|| item.get("centerline_x_norm"))
                .and_then(Value::as_f64)
                .map(|v| v as f32);
            views.push(aetheria_rig::visual_hull::VisualHullView {
                yaw_deg,
                pitch_deg,
                width: vw,
                height: vh,
                rgba,
                centerline_x_norm,
            });
        }
    }

    let opts = aetheria_rig::visual_hull::VisualHullOptions {
        voxel_size: args
            .get("voxelSize")
            .or_else(|| args.get("voxel_size"))
            .and_then(Value::as_f64)
            .unwrap_or(0.026) as f32,
        auto_mirror: args
            .get("autoMirror")
            .or_else(|| args.get("auto_mirror"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        ..Default::default()
    };

    let (mesh, glb) = match aetheria_rig::visual_hull::reconstruct_visual_hull_glb(&views, &opts) {
        Ok(r) => r,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let hull_qa = aetheria_rig::visual_hull::evaluate_visual_hull_view_iou(&mesh, &views, &opts).ok();

    if let Some(parent) = output_path.parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            return json!({ "ok": false, "error": format!("Failed creating output dir: {e}") });
        }
    }
    if let Err(e) = std::fs::write(&output_path, &glb) {
        return json!({ "ok": false, "error": format!("Failed writing GLB: {e}") });
    }

    let key = output_rel.replace('\\', "/");
    let mut prop_spec = aetheria_rig::sdf_extrude::stage_prop(
        0,
        args.get("propId").or_else(|| args.get("prop_id")).and_then(Value::as_str).unwrap_or("hull-prop"),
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
        let cfg = parse_turnaround_config(args, "visual_hull", views.len().max(8), 256, 384);
        let out_dir_rel = ".aetheria/rig-preview".to_string();
        let out_dir = match resolve_isolated_path(workspace_dir, &out_dir_rel) {
            Ok(p) => p,
            Err(e) => return json!({ "ok": false, "error": e }),
        };
        let save_frames = args
            .get("saveFrames")
            .and_then(Value::as_bool)
            .unwrap_or(cfg.frame_count <= 8);
        let glb_bytes = glb.clone();
        let res = tokio::task::spawn_blocking(move || -> Result<Value, String> {
            let (loaded_mesh, tex_opt) =
                aetheria_rig::stage::load_static_glb_prop_mesh(&glb_bytes, "visual_hull")?;
            let mut renderer = RigRenderer::new()?;
            renderer.upload_mesh(9905, &loaded_mesh);
            let tex_key = tex_opt.map(|(tw, th, rgba)| {
                renderer.upload_rgba_texture(9906, tw, th, &rgba);
                9906u64
            });
            let baked = aetheria_rig::turnaround_bake::bake_mesh_turnaround(
                &mut renderer,
                9905,
                tex_key,
                &loaded_mesh,
                [1.0, 1.0, 1.0, 1.0],
                &cfg,
            )?;
            persist_turnaround_outputs(&out_dir, &out_dir_rel, "hull_turnaround", &baked, save_frames)
        })
        .await;

        return match res {
            Ok(Ok(mut payload)) => {
                if let Some(obj) = payload.as_object_mut() {
                    obj.insert("outputPath".into(), json!(output_rel));
                    obj.insert("viewCount".into(), json!(views.len()));
                    obj.insert("vertices".into(), json!(mesh.vertices.len()));
                    obj.insert("triangles".into(), json!(mesh.indices.len() / 3));
                    obj.insert("prop".into(), prop_val);
                    if let Some(ref qa) = hull_qa {
                        obj.insert("silhouetteQa".into(), json!(qa));
                    }
                }
                payload
            }
            Ok(Err(e)) => json!({ "ok": false, "error": e }),
            Err(e) => json!({ "ok": false, "error": format!("Visual hull turnaround render failed: {e}") }),
        };
    }

    json!({
        "ok": true,
        "outputPath": output_rel,
        "viewCount": views.len(),
        "vertices": mesh.vertices.len(),
        "triangles": mesh.indices.len() / 3,
        "honestTier": "tier2_multiview_visual_hull",
        "prop": prop_val,
        "silhouetteQa": hull_qa,
        "usage": "Multi-view Visual Hull 3D GLB created; add returned prop to StageSpec.props, bake_turnaround, or upgrade to articulated rig via action=`auto_rig_hull`."
    })
}

async fn execute_auto_rig_hull(workspace_dir: &str, args: &Value) -> Value {
    let input_rel = match args
        .get("inputGlbPath")
        .or_else(|| args.get("input_glb_path"))
        .or_else(|| args.get("meshPath"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(v) => v.to_string(),
        None => {
            return json!({
                "ok": false,
                "error": "[PERIKSA] auto_rig_hull memerlukan `inputGlbPath` menuju `.glb` statis (misal hasil `visual_hull` atau `sdf_extrude`)."
            });
        }
    };
    let output_rel = args
        .get("outputPath")
        .or_else(|| args.get("output_path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("assets/characters/hull-rigged.glb")
        .to_string();

    let input_path = match resolve_isolated_path(workspace_dir, &input_rel) {
        Ok(p) if contains_path(Path::new(workspace_dir), &p) => p,
        Ok(_) => return json!({ "ok": false, "error": "inputGlbPath escapes isolated workspace" }),
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let output_path = match crate::tool::resolve_writable_isolated_path(workspace_dir, &output_rel) {
        Ok(p) if contains_path(Path::new(workspace_dir), &p) => p,
        Ok(_) => return json!({ "ok": false, "error": "outputPath escapes isolated workspace" }),
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    let glb_in = match std::fs::read(&input_path) {
        Ok(b) => b,
        Err(e) => return json!({ "ok": false, "error": format!("Failed reading '{}': {e}", input_rel) }),
    };
    let opts = aetheria_rig::auto_rig_hull::AutoRigHullOptions {
        proportions: args
            .get("proportions")
            .and_then(Value::as_str)
            .unwrap_or("anime")
            .to_string(),
        arm_angle_deg: args
            .get("armAngleDeg")
            .or_else(|| args.get("arm_angle_deg"))
            .and_then(Value::as_f64)
            .map(|v| v as f32),
        heat_weight_smoothing: args
            .get("heatSmoothing")
            .and_then(Value::as_bool)
            .unwrap_or(true),
    };
    let render_preview = args
        .get("renderPreview")
        .or_else(|| args.get("render_preview"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let out_prev_dir = match resolve_isolated_path(workspace_dir, ".aetheria/rig-preview") {
        Ok(p) => p,
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    let res = tokio::task::spawn_blocking(move || -> Result<(Vec<u8>, aetheria_rig::auto_rig_hull::AutoRigHullReport, Option<Vec<u8>>), String> {
        let (mesh, tex_opt) = aetheria_rig::stage::load_static_glb_prop_mesh(&glb_in, "hull_in")?;
        let tex_slice = tex_opt.as_ref().map(|(w, h, rgba)| (*w, *h, rgba.as_slice()));
        let (rigged_glb, report) =
            aetheria_rig::auto_rig_hull::auto_rig_mesh_to_glb(&mesh, tex_slice, &opts)?;

        let preview_png = if render_preview {
            Some(aetheria_rig::auto_rig_hull::render_auto_rig_preview_strip(
                &rigged_glb,
                &opts.proportions,
            )?)
        } else {
            None
        };
        Ok((rigged_glb, report, preview_png))
    })
    .await;

    match res {
        Ok(Ok((glb_bytes, report, prev_png))) => {
            if let Some(parent) = output_path.parent() {
                if let Err(e) = std::fs::create_dir_all(parent) {
                    return json!({ "ok": false, "error": format!("Failed creating output dir: {e}") });
                }
            }
            if let Err(e) = std::fs::write(&output_path, &glb_bytes) {
                return json!({ "ok": false, "error": format!("Failed writing GLB: {e}") });
            }
            let mut imgs = Vec::new();
            let mut labels = Vec::new();
            let mut preview_rel = None;
            if let Some(png) = prev_png {
                let _ = std::fs::create_dir_all(&out_prev_dir);
                let _ = std::fs::write(out_prev_dir.join("hull_rigged_preview.png"), &png);
                preview_rel = Some(".aetheria/rig-preview/hull_rigged_preview.png".to_string());
                imgs.push(Value::String(format!(
                    "data:image/png;base64,{}",
                    BASE64_STANDARD.encode(&png)
                )));
                labels.push(json!(format!(
                    "auto_rig_hull posed preview ({} joints, weight err {:.5})",
                    report.joint_count, report.max_weight_sum_err
                )));
            }
            json!({
                "ok": true,
                "outputPath": output_rel.replace('\\', "/"),
                "previewPath": preview_rel,
                "report": report,
                "honestTier": "tier3_rigged_skinned_glb",
                "usage": "Skinned 19-bone humanoid GLB ready for `actors[].modelPath` in rig-film.json.",
                "_vision_images": imgs,
                "_vision_image_labels": labels,
            })
        }
        Ok(Err(e)) => json!({ "ok": false, "error": e }),
        Err(e) => json!({ "ok": false, "error": format!("auto_rig_hull failed: {e}") }),
    }
}

async fn execute_bake_turnaround(workspace_dir: &str, args: &Value) -> Value {
    let out_dir_rel = args
        .get("outputDir")
        .or_else(|| args.get("output_dir"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(".aetheria/rig-preview")
        .to_string();
    let out_dir = match resolve_isolated_path(workspace_dir, &out_dir_rel) {
        Ok(p) => p,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let prefix = args
        .get("outputPrefix")
        .or_else(|| args.get("output_prefix"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.contains('/') && !s.contains('\\') && !s.contains(".."))
        .unwrap_or("turnaround")
        .to_string();

    let prop_rel_opt = args
        .get("propPath")
        .or_else(|| args.get("glbPath"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let save_frames = args.get("saveFrames").and_then(Value::as_bool);

    if let Some(prop_rel) = prop_rel_opt {
        let prop_full = match resolve_isolated_path(workspace_dir, &prop_rel) {
            Ok(p) => p,
            Err(e) => return json!({ "ok": false, "error": e }),
        };
        let bytes = match std::fs::read(&prop_full) {
            Ok(b) => b,
            Err(e) => return json!({ "ok": false, "error": format!("Gagal membaca GLB '{}': {}", prop_rel, e) }),
        };
        let cfg = parse_turnaround_config(args, "glb", 8, 256, 256);
        let save_each = save_frames.unwrap_or(cfg.frame_count <= 8);
        let res = tokio::task::spawn_blocking(move || -> Result<Value, String> {
            let (loaded_mesh, tex_opt) =
                aetheria_rig::stage::load_static_glb_prop_mesh(&bytes, &prop_rel)?;
            let mut renderer = RigRenderer::new()?;
            renderer.upload_mesh(9903, &loaded_mesh);
            let tex_key = tex_opt.map(|(tw, th, rgba)| {
                renderer.upload_rgba_texture(9904, tw, th, &rgba);
                9904u64
            });
            let baked = aetheria_rig::turnaround_bake::bake_mesh_turnaround(
                &mut renderer,
                9903,
                tex_key,
                &loaded_mesh,
                [1.0, 1.0, 1.0, 1.0],
                &cfg,
            )?;
            persist_turnaround_outputs(&out_dir, &out_dir_rel, &prefix, &baked, save_each)
        })
        .await;
        return match res {
            Ok(Ok(v)) => v,
            Ok(Err(e)) => json!({ "ok": false, "error": e }),
            Err(e) => json!({ "ok": false, "error": format!("bake_turnaround task failed: {e}") }),
        };
    }

    let spec_rel = args
        .get("specPath")
        .or_else(|| args.get("spec_path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("rig-film.json");
    let (spec, _) = match load_workspace_rig_spec(workspace_dir, spec_rel) {
        Ok(s) => s,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let default_src = if spec.actors.iter().any(|a| a.model_path.is_some()) {
        "glb"
    } else if spec.actors.iter().any(|a| a.cutout_rig.is_some()) {
        "cutout_25d"
    } else {
        "procedural"
    };
    let cfg = parse_turnaround_config(args, default_src, 8, 256, 256);
    let save_each = save_frames.unwrap_or(cfg.frame_count <= 8);
    let t_sec = args.get("tSec").and_then(Value::as_f64).unwrap_or(0.0) as f32;
    let ws_root = PathBuf::from(workspace_dir);
    let res = tokio::task::spawn_blocking(move || -> Result<Value, String> {
        let mut renderer = RigRenderer::new()?;
        let baked = aetheria_rig::turnaround_bake::bake_scene_turnaround(
            &mut renderer,
            &spec,
            Some(ws_root.as_path()),
            t_sec,
            &cfg,
            None,
        )?;
        persist_turnaround_outputs(&out_dir, &out_dir_rel, &prefix, &baked, save_each)
    })
    .await;
    match res {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => json!({ "ok": false, "error": e }),
        Err(e) => json!({ "ok": false, "error": format!("bake_turnaround task failed: {e}") }),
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

        // Bake orthographic turnaround atlas via rig_studio
        let bt = execute_rig_studio(
            &ws,
            &json!({
                "action": "bake_turnaround",
                "specPath": "rig-film.json",
                "frameCount": 8,
                "frameWidth": 128,
                "frameHeight": 128,
                "ortho": true,
                "outputPrefix": "unit_turnaround",
                "saveFrames": true
            }),
        )
        .await;
        assert_eq!(bt["ok"], true, "bake_turnaround failed: {:?}", bt);
        assert_eq!(bt["metadata"]["frameCount"], 8);
        assert_eq!(bt["qa"]["missingFrames"], 0);
        assert!(tmp.join(".aetheria/rig-preview/unit_turnaround.atlas.png").is_file());
        assert!(tmp.join(".aetheria/rig-preview/unit_turnaround.atlas.json").is_file());

        // Multi-view visual hull via rig_studio using generated front/side/back frames
        let vh = execute_rig_studio(
            &ws,
            &json!({
                "action": "visual_hull",
                "views": [
                    { "angleDeg": 0, "imagePath": ".aetheria/rig-preview/unit_turnaround_frame_00.png" },
                    { "angleDeg": 90, "imagePath": ".aetheria/rig-preview/unit_turnaround_frame_02.png" },
                    { "angleDeg": 180, "imagePath": ".aetheria/rig-preview/unit_turnaround_frame_04.png" },
                    { "angleDeg": 270, "imagePath": ".aetheria/rig-preview/unit_turnaround_frame_06.png" }
                ],
                "voxelSize": 0.04,
                "outputPath": "assets/props/unit_hull.glb"
            }),
        )
        .await;
        assert_eq!(vh["ok"], true, "visual_hull failed: {:?}", vh);
        assert_eq!(vh["honestTier"], "tier2_multiview_visual_hull");
        assert!(tmp.join("assets/props/unit_hull.glb").is_file());

        // Auto-rig static hull GLB into articulated 19-bone humanoid GLB
        let ar = execute_rig_studio(
            &ws,
            &json!({
                "action": "auto_rig_hull",
                "inputGlbPath": "assets/props/unit_hull.glb",
                "outputPath": "assets/characters/unit_hull_rigged.glb",
                "proportions": "anime",
                "renderPreview": true
            }),
        )
        .await;
        assert_eq!(ar["ok"], true, "auto_rig_hull failed: {:?}", ar);
        assert_eq!(ar["honestTier"], "tier3_rigged_skinned_glb");
        assert_eq!(ar["report"]["jointCount"], 19);
        assert!(tmp.join("assets/characters/unit_hull_rigged.glb").is_file());
        assert!(tmp.join(".aetheria/rig-preview/hull_rigged_preview.png").is_file());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn m2_and_m3_describe_intent_and_tolerant_patch_e2e_twice() {
        let tmp = std::env::temp_dir().join("aetheria_p23_rig_studio_e2e");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).expect("mkdir tmp");
        let ws = tmp.to_string_lossy().to_string();

        for topic in ["recipes", "channels", "semantics", "errors"] {
            let td = execute_rig_studio(&ws, &json!({ "action": "describe", "topic": topic })).await;
            assert_eq!(td["ok"], true, "topic {topic} failed: {td:?}");
            assert!(td.to_string().len() <= 2048, "topic {topic} exceeded 2 KiB");
        }
        let bad_topic = execute_rig_studio(&ws, &json!({ "action": "describe", "topic": "nope" })).await;
        assert_eq!(bad_topic["ok"], false);
        assert!(bad_topic["error"].as_str().unwrap_or("").contains("[PERIKSA]"));

        for pass_idx in 0..2 {
            // M2 pass + M2 fail
            std::fs::write(
                tmp.join("ok-wave.json"),
                r#"{"actors":[{"id":"hero","preset":"aria"}],"timeline":[{"t":[0,2],"actor":"hero","intent":[{"recipe":"wave","params":{"side":"right","intensity":0.7}}]}]}"#,
            ).unwrap();
            let ok_dp = execute_rig_studio(&ws, &json!({ "action": "design_preview", "specPath": "ok-wave.json" })).await;
            assert_eq!(ok_dp["ok"], true, "run {pass_idx}: {ok_dp:?}");
            assert!(ok_dp["digest"].as_str().unwrap_or("").contains("wave("));

            std::fs::write(
                tmp.join("bad-param.json"),
                r#"{"actors":[{"id":"hero","preset":"aria"}],"timeline":[{"t":[0,2],"actor":"hero","intent":[{"recipe":"wave","params":{"intensity":9.0}}]}]}"#,
            ).unwrap();
            let bad_dp = execute_rig_studio(&ws, &json!({ "action": "design_preview", "specPath": "bad-param.json" })).await;
            assert_eq!(bad_dp["ok"], false);
            assert!(bad_dp["error"].as_str().unwrap_or("").contains("[PERIKSA]"));
            assert!(!bad_dp["suggestions"].as_array().unwrap().is_empty());

            // M3 fail -> apply RFC 6902 patch -> pass
            let broken_raw = r#"{"actors":[{"id":"hero","preset":"aria"}],"timeline":[{"t":[0,2],"actor":"hero","yawTO":45.0,"intent":[{"recipe":"wve"}]}]}"#;
            std::fs::write(tmp.join("typo.json"), broken_raw).unwrap();
            let fail_dp = execute_rig_studio(&ws, &json!({ "action": "design_preview", "specPath": "typo.json" })).await;
            assert_eq!(fail_dp["ok"], false);
            assert!(!fail_dp["unknownKeys"].as_array().unwrap().is_empty());
            let mut doc: Value = serde_json::from_str(broken_raw).unwrap();
            let mut ops: Vec<aetheria_rig::intent_feedback::Rfc6902Op> = Vec::new();
            for item in fail_dp["unknownKeys"].as_array().unwrap() {
                if let Ok(p) = serde_json::from_value::<Vec<aetheria_rig::intent_feedback::Rfc6902Op>>(item["patch"].clone()) {
                    ops.extend(p);
                }
            }
            for item in fail_dp["suggestions"].as_array().unwrap() {
                if let Ok(p) = serde_json::from_value::<Vec<aetheria_rig::intent_feedback::Rfc6902Op>>(item["patch"].clone()) {
                    ops.extend(p);
                }
            }
            aetheria_rig::intent_feedback::apply_rfc6902_patch(&mut doc, &ops).unwrap();
            std::fs::write(tmp.join("fixed.json"), serde_json::to_string_pretty(&doc).unwrap()).unwrap();
            let fixed_dp = execute_rig_studio(&ws, &json!({ "action": "design_preview", "specPath": "fixed.json" })).await;
            assert_eq!(fixed_dp["ok"], true, "fixed run {pass_idx}: {fixed_dp:?}");
            assert!(fixed_dp["digest"].as_str().unwrap_or("").contains("yawTo=45deg"));
        }

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
