//! Agent tool `rig_studio` â€” exposes Aetheria's pure-Rust 3D/2.5D anime rigging & GPU render
//! engine directly to the LLM so the agent can drive characters via `rig-film.json`, inspect
//! rendered PNG frames & motion QA strips via vision, ingest 2D SpriteClips, and export MP4.

use aetheria_render::{
    evaluate_rig_channel_qa, evaluate_rig_motion_qa, list_character_presets,
    render_travel_qa_strip_png, supported_expressions, CatalogMeta, CharacterCatalog,
    ControlChannels, MotionLibrary, RigFilmSpec, RigRenderer, RigScene,
};
use base64::prelude::*;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

use crate::paths::{contains_path, now_ms};
use crate::studio::rig_bridge::{render_rig_film_mp4_sync, render_rig_preview_png_sync};
use crate::tool::path_guard::{resolve_isolated_path, resolve_writable_isolated_path};

pub fn rig_studio_tool_definition() -> Value {
    let mut props = match json!({
        "action": {
            "type": "string",
            "enum": ["describe", "presets", "list_clips", "design_preview", "preview", "qa", "render", "forma_pipe", "forma_tx", "forma_inspect", "forma_export", "forma_dfm", "universal_build", "unified_character"],
            "description": "Operation: `describe`, `presets`, `list_clips`, `design_preview`, `preview`, `qa`, `render`, Forma tools (`forma_pipe`, `forma_tx`, `forma_inspect`, `forma_export`, `forma_dfm`), `universal_build`, and `unified_character` (full ConstructionIr/prompt -> Forma -> Hullyeah -> BoneDry/RigCore -> Motion/Jolt/XPBD -> Material Core -> wgpu/Jolteon -> GLB unified pipeline registered live for Studio)."
        },
        "specPath": { "type": "string", "description": "Workspace-relative path to `rig-film.json` (default: `rig-film.json`)." },
        "topic": { "type": "string", "enum": ["recipes", "channels", "semantics", "errors", "capabilities", "styles", "props", "plan", "geometry_ops", "forma_pipe", "character_forma", "forma_compact", "forma_gbnf", "material", "deform", "curves", "uv", "remesh", "scene", "print"], "description": "For `describe`: compact topic (`<= 2 KiB` or Forma progressive spec topic)." },
        "timestamps": { "type": "array", "items": { "type": "number" }, "description": "For `preview`: 1..4 timestamps in seconds (defaults to [0.5, mid, 85%] of duration)." },
        "outputName": { "type": "string", "description": "For `render`: output MP4 filename saved inside workspace `output/`." },
        "writeStripPath": { "type": "string", "description": "For `qa`: workspace-relative PNG path for contact-travel review strip." },
        "inputVideoPath": { "type": "string", "description": "For `sprite_ingest`: workspace-relative video/GIF path." },
        "outputDir": { "type": "string", "description": "Workspace-relative output directory for sprite/sheet/turnaround packages." },
        "mode": { "type": "string", "enum": ["loop", "one_shot"], "description": "For `sprite_ingest`: `loop` or `one_shot`." },
        "fps": { "type": "integer", "description": "For `sprite_ingest`: sample FPS (6..30, default 12)." },
        "keyColor": { "type": "string", "description": "For `sprite_ingest` or `sheet_split`: `auto` or `#RRGGBB` chroma key." },
        "inputImagePath": { "type": "string", "description": "For `sheet_split`: workspace-relative model sheet PNG path." },
        "propPath": { "type": "string", "description": "For `bake_turnaround`: workspace-relative `.glb` path." },
        "glbPath": { "type": "string", "description": "Workspace-relative `.glb` path." },
        "tSec": { "type": "number", "description": "Optional animation evaluation timestamp in seconds." },
        "margin": { "type": "number", "description": "Framing padding ratio." },
        "turnaroundFrames": { "type": "integer", "description": "Turnaround angle frame count." }
    }) {
        Value::Object(map) => map,
        _ => serde_json::Map::new(),
    };
    if let Value::Object(extra2) = json!({
        "frameCount": { "type": "integer", "description": "For `bake_turnaround`: number of angles (4..64)." },
        "frameWidth": { "type": "integer", "description": "Turnaround tile width in px (32..1024, default 256)." },
        "frameHeight": { "type": "integer", "description": "Turnaround tile height in px (32..1024, default 256)." },
        "angleOffsetDeg": { "type": "number", "description": "Starting yaw angle offset in degrees." },
        "pitchDeg": { "type": "number", "description": "Elevation pitch angle in degrees." },
        "ortho": { "type": "boolean", "description": "Use locked orthographic projection." },
        "pixelQuantize": { "type": "object", "description": "Optional `{ targetW, targetH, maxColors }` pixel-art grid & OKLab quantization pass." },
        "outputPrefix": { "type": "string", "description": "For `bake_turnaround`: output filename prefix inside `outputDir`." },
        "saveFrames": { "type": "boolean", "description": "For `bake_turnaround`: also write individual `<prefix>_frame_XX.png` files." },
        "expectedViews": { "type": "integer", "description": "For `sheet_split`: expected horizontal character view columns." },
        "separateProps": { "type": "boolean", "description": "For `sheet_split`: save secondary disconnected props into `props/`." }
    }) {
        props.extend(extra2);
    }
    if let Value::Object(extra_forma) = json!({
        "script": { "type": "string", "description": "For `forma_pipe` / `forma_export` / `forma_dfm`: Forma-Pipe (`Dialect::Pipe`) or Compact DSL (`Dialect::Compact`) script." },
        "dialect": { "type": "string", "enum": ["pipe", "compact"], "description": "For `forma_pipe`: DSL dialect (`pipe` default)." },
        "strict": { "type": "boolean", "description": "For `forma_pipe`: reject non-manifold / non-watertight solids (default true)." },
        "session": { "type": "boolean", "description": "For `forma_pipe`: reuse persistent workspace Forma session across calls (default true; false = ephemeral)." },
        "assets": { "type": "array", "items": { "type": "string" }, "description": "Workspace-relative asset paths preloaded into Forma session memory for `load(...)`." },
        "txAction": { "type": "string", "enum": ["checkpoint", "rollback", "undo", "reset", "status"], "description": "For `forma_tx`: transaction command on the workspace Forma session." },
        "tag": { "type": "string", "description": "For `forma_tx` (`checkpoint`/`rollback`): snapshot tag name." },
        "lint": { "type": "boolean", "description": "For `forma_inspect`: run full scene lint on the active workspace Forma session." },
        "scene": { "type": "boolean", "description": "For `forma_pipe` / `forma_export`: export all named parts as a multi-part scene." },
        "part": { "type": "string", "description": "Optional part name to inspect/export from Forma scene." },
        "inputPath": { "type": "string", "description": "Workspace-relative `.glb`/`.obj`/`.stl` file for `forma_inspect`, `forma_export`, or `forma_dfm`." },
        "referencePath": { "type": "string", "description": "Optional workspace-relative reference `.glb`/`.obj`/`.stl` for `forma_inspect` quantitative comparison (Chamfer, Hausdorff, Volumetric IoU, Normal Consistency)." },
        "outputPath": { "type": "string", "description": "Workspace-relative destination file for `forma_export` / `forma_dfm` (`.glb`, `.obj`, `.stl`, `.step`, `.3mf`, `.svg`, `.png`, `.blend`)." },
        "outputPaths": { "type": "array", "items": { "type": "string" }, "description": "Batch workspace-relative destination files for `forma_pipe` / `forma_export`." },
        "outputFormat": { "type": "string", "enum": ["glb", "obj", "stl", "step", "3mf", "svg", "png", "blend"], "description": "Target export format for `forma_export` or `forma_pipe`." },
        "printOp": { "type": "string", "enum": ["check", "prep", "orient", "export", "profiles"], "description": "For `forma_dfm`: `check` (default DFM audit), `prep`/`orient` (auto-orient + re-audit), `export` (slicer-ready 3mf/step/stl/obj/glb), or `profiles` (list printers/materials/heat-inserts)." },
        "tech": { "type": "string", "enum": ["fdm", "sla", "msla", "sls"], "description": "Optional print technology filter for `forma_dfm` `profiles`." },
        "heatmapPath": { "type": "string", "description": "Optional workspace-relative PNG output path for DFM diagnostic heatmap (`forma_dfm` `check`/`prep`)." },
        "orient": { "type": "boolean", "description": "For `forma_dfm` `export`: auto-orient before exporting (default false)." },
        "scale": { "type": "number", "description": "Optional positive scale multiplier for `forma_dfm` unit resolution." },
        "printerId": { "type": "string", "description": "Optional printer profile ID for `forma_dfm` or `3mf` export (e.g. `bambu_p1s`)." },
        "materialId": { "type": "string", "description": "Optional material profile ID for `forma_dfm` (e.g. `pla_basic`)." },
        "unit": { "type": "string", "enum": ["m", "cm", "mm", "um", "in", "ft"], "description": "Model unit for Forma inspection/export (default `m`)." },
        "size": { "type": "integer", "description": "Optional PNG preview resolution for `forma_export` / `forma_pipe` (default 256)." },
        "view": { "type": "string", "description": "Optional preview view angle (`iso`, `front`, `top`, `side`) for `forma_export`." }
    }) {
        props.extend(extra_forma);
    }
    if let Value::Object(extra_universal) = json!({
        "constructionIr": {
            "type": "object",
            "description": "For `universal_build`: structured domain-agnostic `ConstructionIr` JSON (`objectId`, `description`, `unit`, `materials`, `components`, `constraints`, optional `referenceHints`). Compiled deterministically to Forma-Pipe and executed on Forma (`KernelProfile::Enhanced`)."
        },
        "autoRig": {
            "type": "boolean",
            "description": "For `forma_pipe` / `universal_build`: automatically bind all named scene parts using Aetheria's mature `rig-core` + `BoneDry` GVB/auto skinning kernel + Material Core PBR baking into an animated skinned `.glb`."
        },
        "style": {
            "type": "string",
            "description": "Optional character proportion preset (`chibi` | `anime` | `hero`) for `forma_pipe(autoRig=true)` or `universal_build(autoRig=true)`."
        },
        "materialPath": {
            "type": "string",
            "description": "Optional workspace-relative `.material.json` document applied during `autoRig` material baking."
        },
        "materialDoc": {
            "type": "string",
            "description": "Optional inline `MaterialDocument` JSON string applied during `autoRig` or `unified_character` material baking."
        },
        "prompt": {
            "type": "string",
            "description": "For `unified_character`: natural-language character & action description (e.g., 'knight in blue cloak walking forward, stopping, looking around, and raising hand')."
        },
        "sequence": {
            "type": "object",
            "description": "For `unified_character`: explicit `CharacterActionSequence` JSON (`actor`, `duration`, `sequence`)."
        },
        "conditionTorso": {
            "type": "boolean",
            "description": "For `unified_character`: run Hullyeah conditioning on torso (default true)."
        },
        "bakeMaterials": {
            "type": "boolean",
            "description": "For `unified_character`: bake Material Core PBR maps (default true)."
        }
    }) {
        props.extend(extra_universal);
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
) -> Result<
    (
        RigFilmSpec,
        PathBuf,
        aetheria_render::intent_feedback::TolerantInspection,
    ),
    (
        String,
        Option<aetheria_render::intent_feedback::TolerantInspection>,
    ),
> {
    let ws_root = Path::new(ws_dir);
    let full = resolve_isolated_path(ws_dir, spec_rel).map_err(|e| (e, None))?;
    if !contains_path(ws_root, &full) {
        return Err((
            format!("specPath '{}' escapes isolated workspace", spec_rel),
            None,
        ));
    }
    let raw = std::fs::read_to_string(&full)
        .map_err(|e| (format!("Failed reading '{}': {}", spec_rel, e), None))?;
    let raw_val: Value = serde_json::from_str(&raw)
        .map_err(|e| (format!("Invalid JSON in '{}': {}", spec_rel, e), None))?;
    let tol = aetheria_render::intent_feedback::inspect_rig_film_raw(&raw_val);
    let spec: RigFilmSpec = serde_json::from_value(tol.normalized_doc.clone()).map_err(|e| {
        (
            format!("[CHECK] Invalid schema '{}': {}", spec_rel, e),
            Some(tol.clone()),
        )
    })?;
    spec.validate().map_err(|e| (e, Some(tol.clone())))?;
    let proj_root = full.parent().unwrap_or(ws_root).to_path_buf();
    Ok((spec, proj_root, tol))
}

fn attach_tolerant_feedback(
    resp: &mut Value,
    tol: &aetheria_render::intent_feedback::TolerantInspection,
) {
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
        return Err(format!(
            "specPath '{}' escapes isolated workspace",
            spec_rel
        ));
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
            if let Some(topic) = args
                .get("topic")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if topic.eq_ignore_ascii_case("capabilities") {
                    return crate::studio::motion_registry::discover_motion_engines()
                        .describe_capabilities_compact();
                }
                if topic.eq_ignore_ascii_case("styles") {
                    let styles: Vec<String> =
                        aetheria_render::world_catalog::StylePackCatalog::load_embedded()
                            .styles
                            .into_iter()
                            .map(|s| s.id)
                            .collect();
                    return json!({ "ok": true, "topic": "styles", "schema": "aetheria.style/v1", "usage": "Set RigFilmSpec.style or scenePlan.style to an id or *.style.json path", "styles": styles });
                }
                if topic.eq_ignore_ascii_case("props") {
                    let kinds = aetheria_render::world_catalog::PropCatalog::cached().all_kinds();
                    return json!({ "ok": true, "topic": "props", "usage": "Use kind from catalog, *.prop.json, sdf_mesh:<glb>, or Construction IR -> Sculta", "kinds": kinds });
                }
                if topic.eq_ignore_ascii_case("plan") {
                    return json!({ "ok": true, "topic": "plan", "schema": "SceneMotionIntent.scenePlan", "fields": ["actors[{id,preset|blueprintPath,pos,yaw}]", "props[{id,kind,pos,color}]", "beats[{id,t,actor,base,intent,expression}]", "camera", "physics", "style"] });
                }
                if topic.eq_ignore_ascii_case("forma_pipe") {
                    return json!({
                        "ok": true,
                        "topic": "forma_pipe",
                        "spec": aetheria_render::parametric::forma_bridge::SPEC_PIPE,
                        "characterHint": "For high-detail stylized 3D characters, call describe(topic='character_forma') and pass `autoRig: true` to `forma_pipe`."
                    });
                }
                if topic.eq_ignore_ascii_case("character_forma") {
                    return json!({
                        "ok": true,
                        "topic": "character_forma",
                        "guide": "Forma-Pipe Organic 3D Character Recipe (Z-up, -Y=front, +Z=up, feet at z=0, pass `autoRig: true, scene: true`):\n1. Define reusable ring helper: `def ring(rx, ry, oy=0, n=24) = [(rx*cos(2*pi*i/n), oy+ry*sin(2*pi*i/n)) for i in range(n)]`.\n2. Head & 3D Anime Face (NEVER project flat 2D stickers): `head = loft([...], segs=24) | subsurf(1) | smooth(65)` + `ear_l/r` + layered 3D eyes (`eye_white_l/r`, `eye_iris_l/r` with subtle `emissive`, `eye_pupil_l/r`, `eye_hi_l/r` white specular dots) + `lash_l/r = tube(bezier([...]), r=...)` + `brow_l/r = tube(bezier([...]), r=...)` + flattened `blush_l/r`, `nose`, `mouth`.\n3. Sculpted Hair: `hair_dome = loft(...) | subsurf(1)` + parted bangs & curls via `sweep(curl_prof, bezier([...]), scale_end=0.35, twist=50)` rooted INSIDE `hair_dome` (zero detached balls) + `hair_back = loft(...) | subsurf(1)`.\n4. Clothing & Draped Cloak: `torso` & A-line `tunic_skirt` via `loft(...)` + `skirt_trim` gold hem + `hood_collar = loft(..., t=0.016)` + `brooch_gold`/`brooch_gem` + `belt_main`/`belt_sash`/`pouch_r` + billowing cloak via `sheet([[... for u in range(21)] for v in range(8)], t=0.02, closed=false)` + bell `sleeve_l/r` with fitted gold `torus` cuffs.\n5. Boots & Props: grounded `boot_l/r` (`z=0`) + `cuff_l/r`; held staffs/weapons via `tube(bezier([...]))`, `revolve(...)` brass collar, `sweep(..., bezier(...))` crook, and `sphere(...) | mat(..., emissive=(...))` glowing crystal orb.\n6. Export rigged 22-bone `.glb` + preview PNG by passing `autoRig: true, style: 'chibi'|'anime', outputPaths: ['output/char.glb', 'output/char_quad.png']` (or `view: 'mtoon'` for GPU cel-shaded 3-view)."
                    });
                }
                if topic.eq_ignore_ascii_case("forma_compact") {
                    return json!({ "ok": true, "topic": "forma_compact", "spec": aetheria_render::parametric::forma_bridge::SPEC_COMPACT });
                }
                if topic.eq_ignore_ascii_case("forma_gbnf") {
                    return json!({ "ok": true, "topic": "forma_gbnf", "gbnf": aetheria_render::parametric::forma_bridge::SPEC_PIPE_GBNF });
                }
                if topic.eq_ignore_ascii_case("material") {
                    return json!({
                        "ok": true,
                        "topic": "material",
                        "spec": material_lang::SPEC_MATERIAL,
                        "gbnf": material_lang::SPEC_MATERIAL_GBNF
                    });
                }
                if let Ok(forma_doc) = aetheria_render::parametric::forma_bridge::spec_topic(topic)
                {
                    return json!({ "ok": true, "topic": topic, "spec": forma_doc });
                }
                return match aetheria_render::intent_feedback::describe_topic_compact(topic) {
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
            let recipe_ids = aetheria_render::recipe::RecipeCatalog::load_embedded().ids();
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
            let (spec, proj_root, tol) =
                match load_workspace_rig_spec_tolerant(workspace_dir, &spec_rel) {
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
            let digest = aetheria_render::intent_feedback::build_scene_digest(&scene);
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
                    if let Ok(png) = render_rig_preview_png_sync(
                        spec.clone(),
                        Some(proj_root.clone()),
                        t,
                        360,
                        640,
                    ) {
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
            let res = tokio::task::spawn_blocking(
                move || -> Result<(Vec<Value>, Vec<Value>, Vec<String>), String> {
                    std::fs::create_dir_all(&out_dir)
                        .map_err(|e| format!("Failed creating rig preview dir: {}", e))?;
                    let mut imgs = Vec::new();
                    let mut labels = Vec::new();
                    let mut files = Vec::new();
                    for (i, t) in times.into_iter().enumerate() {
                        let png = render_rig_preview_png_sync(
                            spec.clone(),
                            Some(proj_root.clone()),
                            t,
                            w,
                            h,
                        )?;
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
                },
            )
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
                Err(e) => {
                    json!({ "ok": false, "error": format!("Rig preview worker failed: {}", e) })
                }
            }
        }
        "qa" => {
            let (spec, proj_root, tol) =
                match load_workspace_rig_spec_tolerant(workspace_dir, &spec_rel) {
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
                Ok(_) => {
                    return json!({ "ok": false, "error": "writeStripPath escapes isolated workspace" })
                }
                Err(e) => return json!({ "ok": false, "error": e }),
            };
            let strip_rel_clone = strip_rel.clone();
            let res = tokio::task::spawn_blocking(
                move || -> Result<(String, Value, Value, Value, String), String> {
                    let mut scene = RigScene::new(spec, Some(proj_root))?;
                    let digest = aetheria_render::intent_feedback::build_scene_digest(&scene);
                    let report = evaluate_rig_motion_qa(&scene, None);
                    let gate_report =
                        aetheria_render::motion_qa::evaluate_rig_qa_gate(&report, None);
                    let qa_v2 = evaluate_rig_channel_qa(&scene, None);
                    if let Some(parent) = strip_full.parent() {
                        std::fs::create_dir_all(parent)
                            .map_err(|e| format!("Failed creating QA strip dir: {}", e))?;
                    }
                    let mut renderer = RigRenderer::new()?;
                    renderer.apply_spec_render_settings(
                        scene.spec.render_profile.as_deref(),
                        scene.spec.painterly_strength,
                        aetheria_render::RenderProfile::NprV2,
                    );
                    let dur = scene.spec.duration_sec();
                    let png = render_travel_qa_strip_png(
                        &mut scene,
                        &mut renderer,
                        0.0,
                        dur,
                        4,
                        2,
                        320,
                        180,
                    )?;
                    std::fs::write(&strip_full, &png).map_err(|e| {
                        format!("Failed writing QA strip '{}': {}", strip_rel_clone, e)
                    })?;
                    let data_url =
                        format!("data:image/png;base64,{}", BASE64_STANDARD.encode(&png));
                    let report_val = serde_json::to_value(report).map_err(|e| e.to_string())?;
                    let gate_val = serde_json::to_value(gate_report).map_err(|e| e.to_string())?;
                    let qa_v2_val = serde_json::to_value(qa_v2).map_err(|e| e.to_string())?;
                    Ok((digest, report_val, gate_val, qa_v2_val, data_url))
                },
            )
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
                .map(|s| {
                    if s.ends_with(".mp4") {
                        s.to_string()
                    } else {
                        format!("{}.mp4", s)
                    }
                })
                .unwrap_or_else(|| format!("rig-{}.mp4", now_ms()));
            let ws_root = Path::new(workspace_dir);
            let out_full = match resolve_isolated_path(
                workspace_dir,
                &format!("output/{}", out_name),
            ) {
                Ok(p) if contains_path(ws_root, &p) => p,
                Ok(_) => {
                    return json!({ "ok": false, "error": "outputName escapes isolated workspace" })
                }
                Err(e) => return json!({ "ok": false, "error": e }),
            };
            match tokio::task::spawn_blocking(move || {
                render_rig_film_mp4_sync(spec, Some(proj_root), &out_full)
            })
            .await
            {
                Ok(Ok(r)) => json!({
                    "ok": true,
                    "result": r,
                    "output": format!("Rendered {} ({}x{} @ {}fps, {} frames in {}ms).", out_name, r.width, r.height, r.fps, r.total_frames, r.render_ms),
                }),
                Ok(Err(e)) => json!({ "ok": false, "error": e }),
                Err(e) => {
                    json!({ "ok": false, "error": format!("Rig render worker failed: {}", e) })
                }
            }
        }
        "forma_pipe" | "forma_tx" | "forma_inspect" | "forma_export" | "forma_dfm" => {
            execute_forma_studio_action(workspace_dir, &action, args)
        }
        "universal_build" => execute_universal_build_action(workspace_dir, args),
        "unified_character" => execute_unified_character_action(workspace_dir, args),
        other => json!({
            "ok": false,
            "error": format!("Unknown rig_studio action '{}'. Use describe | design_preview | presets | list_clips | preview | qa | render | forma_pipe | forma_tx | forma_inspect | forma_export | forma_dfm | universal_build | unified_character.", other)
        }),
    }
}

fn forma_str_arg<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn forma_write_workspace_file(out_abs: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = out_abs.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(out_abs, bytes).map_err(|e| e.to_string())
}

fn forma_parse_dialect(args: &Value) -> aetheria_render::parametric::forma_bridge::Dialect {
    use aetheria_render::parametric::forma_bridge::Dialect;
    match forma_str_arg(args, "dialect")
        .unwrap_or("pipe")
        .to_ascii_lowercase()
        .as_str()
    {
        "compact" | "dsl" | "forma-dsl" => Dialect::Compact,
        _ => Dialect::Pipe,
    }
}

/// Loads workspace-relative `assets` (isolated, no `..`, no symlink escape) into the session
/// so Forma scripts can `load("<rel path>")` without any filesystem import.
fn forma_load_assets(
    sess: &mut aetheria_render::parametric::forma_bridge::FormaSceneSession,
    ws_root: &Path,
    args: &Value,
) -> Result<Vec<String>, String> {
    let Some(raw) = args.get("assets") else {
        return Ok(Vec::new());
    };
    let arr = raw.as_array().ok_or_else(|| {
        "[CHECK] `assets` must be an array of workspace-relative paths".to_string()
    })?;
    let mut loaded = Vec::with_capacity(arr.len());
    for v in arr {
        let rel = v
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "[CHECK] `assets` entries must be non-empty strings".to_string())?;
        sess.insert_workspace_asset(ws_root, rel)?;
        loaded.push(rel.to_string());
    }
    Ok(loaded)
}

/// Collects `outputPath` + `outputPaths` (batch export, upstream `export(paths=[...])`).
fn forma_collect_output_paths(args: &Value) -> Result<Vec<String>, Value> {
    let mut paths = Vec::new();
    if let Some(p) = forma_str_arg(args, "outputPath") {
        paths.push(p.to_string());
    }
    if let Some(raw) = args.get("outputPaths") {
        let Some(arr) = raw.as_array() else {
            return Err(
                json!({ "ok": false, "errorCode": "INVALID_ARGUMENT", "error": "[CHECK] `outputPaths` must be an array" }),
            );
        };
        for v in arr {
            match v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                Some(s) => paths.push(s.to_string()),
                None => {
                    return Err(
                        json!({ "ok": false, "errorCode": "INVALID_ARGUMENT", "error": "[CHECK] `outputPaths` entries must be non-empty strings" }),
                    )
                }
            }
        }
    }
    Ok(paths)
}

/// Resolves an optional workspace `.material.json` or inline `materialDoc` JSON into a transactional `MaterialSystem`.
fn forma_resolve_material_system(
    workspace_dir: &str,
    args: &Value,
) -> Result<Option<material_lang::MaterialSystem>, String> {
    let mut sys = material_lang::MaterialSystem::new();
    let registry = material_core::PresetRegistry::builtin();
    let mut has_any = false;
    if let Some(rel) = forma_str_arg(args, "materialPath") {
        let abs = resolve_isolated_path(workspace_dir, rel)?;
        let src = std::fs::read_to_string(&abs)
            .map_err(|e| format!("[CHECK] failed reading '{}': {e}", rel))?;
        material_lang::eval_material_doc(&mut sys, &registry, &src)?;
        has_any = true;
    }
    if let Some(doc_json) = forma_str_arg(args, "materialDoc") {
        material_lang::eval_material_doc(&mut sys, &registry, doc_json)?;
        has_any = true;
    }
    if !has_any {
        let ws_root = Path::new(workspace_dir);
        let mut candidates: Vec<&str> = Vec::new();
        for key in ["inputPath", "scriptPath", "outputPath"] {
            if let Some(rel) = forma_str_arg(args, key) {
                candidates.push(rel);
            }
        }
        if let Some(arr) = args.get("outputPaths").and_then(Value::as_array) {
            for v in arr {
                if let Some(s) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    candidates.push(s);
                }
            }
        }
        for rel in candidates {
            let abs = resolve_isolated_path(workspace_dir, rel)
                .or_else(|_| resolve_writable_isolated_path(workspace_dir, rel));
            if let Ok(abs) = abs {
                if contains_path(ws_root, &abs) {
                    if let Some(sidecar) =
                        material_lang::load_sidecar_material_system(&abs, &registry)?
                    {
                        return Ok(Some(sidecar));
                    }
                }
            }
        }
    }
    Ok(if has_any { Some(sys) } else { None })
}

/// Exports the session (part or full scene) to every requested workspace path.
/// Supports `glb|obj|stl|step|stp|3mf|svg|png|blend`.
fn forma_export_session_outputs(
    sess: &mut aetheria_render::parametric::forma_bridge::FormaSceneSession,
    workspace_dir: &str,
    args: &Value,
    paths: &[String],
    part: Option<&str>,
) -> Result<Vec<Value>, Value> {
    use aetheria_render::parametric::forma_bridge::ExportTarget;
    let single_fmt = if paths.len() == 1 {
        forma_str_arg(args, "outputFormat")
    } else {
        None
    };
    let size = args.get("size").and_then(Value::as_u64).unwrap_or(256) as usize;
    let view = forma_str_arg(args, "view").unwrap_or("iso");
    let is_scene = args
        .get("scene")
        .and_then(Value::as_bool)
        .unwrap_or(part.is_none() && sess.scene.part_names().len() > 1);
    let auto_rig = args
        .get("autoRig")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let style_hint = forma_str_arg(args, "style");
    let mut cached_rig: Option<(
        Vec<u8>,
        aetheria_render::rigged_glb::RiggedGlbVerification,
        aetheria_render::WorldSkeleton,
        f32,
    )> = None;
    if auto_rig {
        let mat_sys = forma_resolve_material_system(workspace_dir, args)
            .map_err(|e| json!({ "ok": false, "errorCode": "MATERIAL_DOC_ERROR", "error": e }))?;
        let rigged = crate::studio::character_preview::forma_auto_rig_scene_with_materials(
            sess,
            style_hint,
            mat_sys.as_ref(),
        )
        .map_err(|e| json!({ "ok": false, "errorCode": "FORMA_AUTORIG_ERROR", "error": e }))?;
        cached_rig = Some(rigged);
    }

    let mut out = Vec::with_capacity(paths.len());
    for rel in paths {
        let out_abs = resolve_writable_isolated_path(workspace_dir, rel).map_err(|e| {
            json!({ "ok": false, "errorCode": "PATH_ISOLATION_ERROR", "error": e, "outputPath": rel })
        })?;
        let fmt = single_fmt
            .map(str::to_ascii_lowercase)
            .or_else(|| {
                out_abs
                    .extension()
                    .and_then(|s| s.to_str())
                    .map(str::to_ascii_lowercase)
            })
            .unwrap_or_else(|| "glb".to_string());
        if auto_rig && fmt == "glb" {
            if let Some((ref glb_bytes, ref ver, ..)) = cached_rig {
                forma_write_workspace_file(&out_abs, glb_bytes).map_err(|e| {
                    json!({ "ok": false, "errorCode": "WRITE_ERROR", "error": e, "outputPath": rel })
                })?;
                out.push(json!({
                    "outputPath": rel,
                    "format": "glb",
                    "bytes": glb_bytes.len(),
                    "scene": true,
                    "autoRig": true,
                    "rigging": ver,
                }));
                continue;
            }
        }
        if auto_rig && fmt == "png" && view.eq_ignore_ascii_case("mtoon") {
            if let Some((ref glb_bytes, _, ref rest_skel, total_h)) = cached_rig {
                if let Ok(png_bytes) =
                    crate::studio::character_preview::render_rigged_character_preview_png(
                        glb_bytes,
                        rest_skel,
                        total_h,
                        (size as u32).clamp(256, 1024),
                        &[0.0, 35.0, 160.0],
                    )
                {
                    forma_write_workspace_file(&out_abs, &png_bytes).map_err(|e| {
                        json!({ "ok": false, "errorCode": "WRITE_ERROR", "error": e, "outputPath": rel })
                    })?;
                    out.push(json!({
                        "outputPath": rel,
                        "format": "png",
                        "bytes": png_bytes.len(),
                        "scene": true,
                        "previewRenderer": "mtoon_gpu_rigged_glb",
                    }));
                    continue;
                }
            }
        }
        if fmt == "blend" {
            let n = sess
                .export_blend_to_path(part, is_scene, &out_abs)
                .map_err(|e| json!({ "ok": false, "errorCode": "FORMA_EXPORT_ERROR", "error": e, "outputPath": rel }))?;
            out.push(
                json!({ "outputPath": rel, "format": "blend", "bytes": n, "scene": is_scene }),
            );
            continue;
        }
        let (msg, bytes, note) = sess
            .export_target(ExportTarget {
                part,
                is_scene,
                format: &fmt,
                size,
                view,
            })
            .map_err(|e| json!({ "ok": false, "errorCode": "FORMA_EXPORT_ERROR", "error": e, "outputPath": rel }))?;
        forma_write_workspace_file(&out_abs, &bytes).map_err(
            |e| json!({ "ok": false, "errorCode": "WRITE_ERROR", "error": e, "outputPath": rel }),
        )?;
        out.push(json!({
            "outputPath": rel,
            "format": fmt,
            "bytes": bytes.len(),
            "scene": is_scene,
            "summary": msg,
            "note": note,
        }));
    }
    Ok(out)
}

/// `forma_pipe` body shared by persistent workspace sessions and ephemeral (`session:false`) runs.
fn forma_pipe_on_session(
    sess: &mut aetheria_render::parametric::forma_bridge::FormaSceneSession,
    ws_root: &Path,
    workspace_dir: &str,
    args: &Value,
    script: &str,
    persistent: bool,
) -> Value {
    use aetheria_render::parametric::forma_bridge::InspectQuery;
    let assets = match forma_load_assets(sess, ws_root, args) {
        Ok(a) => a,
        Err(e) => return json!({ "ok": false, "errorCode": "FORMA_ASSET_ERROR", "error": e }),
    };
    let dialect = forma_parse_dialect(args);
    let strict = args.get("strict").and_then(Value::as_bool).unwrap_or(true);
    let res = match sess.eval_script(dialect, script, strict) {
        Ok(r) => r,
        Err(e) => {
            return json!({ "ok": false, "errorCode": "FORMA_EVAL_ERROR", "error": e, "session": persistent })
        }
    };
    let target_part = forma_str_arg(args, "part");
    let inspect_part = target_part
        .map(str::to_string)
        .or_else(|| sess.scene.last_part_name().map(str::to_string));
    let part_inspection = match inspect_part.as_deref() {
        Some(p) => match sess.inspect(InspectQuery::Part(p)) {
            Ok(text) => json!(text),
            Err(e) => json!({ "error": e }),
        },
        None => Value::Null,
    };
    let paths = match forma_collect_output_paths(args) {
        Ok(p) => p,
        Err(v) => return v,
    };
    let exports = if paths.is_empty() {
        Vec::new()
    } else {
        match forma_export_session_outputs(sess, workspace_dir, args, &paths, target_part) {
            Ok(v) => v,
            Err(v) => return v,
        }
    };
    json!({
        "ok": res.observation.ok,
        "session": persistent,
        "revision": res.revision,
        "parts": res.observation.parts,
        "warnings": res.observation.warnings,
        "summary": res.combined_text,
        "critique": res.critique_text,
        "partInspection": part_inspection,
        "assets": assets,
        "outputPath": paths.first(),
        "exports": exports,
    })
}

/// Builds a `forma-print` job from `script` (sandboxed ephemeral scene), `inputPath`
/// (isolated workspace mesh), or the persistent workspace session (default).
fn forma_resolve_print_job(
    ws_root: &Path,
    workspace_dir: &str,
    args: &Value,
) -> Result<aetheria_render::parametric::forma_bridge::FormaPrintJob, Value> {
    use aetheria_render::parametric::forma_bridge::{
        with_workspace_forma_session, FormaPrintJob, FormaSceneSession,
    };
    let printer = forma_str_arg(args, "printerId");
    let material = forma_str_arg(args, "materialId");
    let unit = forma_str_arg(args, "unit");
    let scale = args.get("scale").and_then(Value::as_f64);
    let err = |code: &str, e: String| json!({ "ok": false, "errorCode": code, "error": e });

    if let Some(script) = forma_str_arg(args, "script") {
        let mut sess = FormaSceneSession::new();
        forma_load_assets(&mut sess, ws_root, args).map_err(|e| err("FORMA_ASSET_ERROR", e))?;
        sess.eval_script(forma_parse_dialect(args), script, false)
            .map_err(|e| err("FORMA_EVAL_ERROR", e))?;
        let loaded = sess
            .print_input("forma script")
            .map_err(|e| err("FORMA_DFM_ERROR", e))?;
        return FormaPrintJob::resolve(loaded, unit, scale, printer, material)
            .map_err(|e| err("FORMA_DFM_ERROR", e));
    }
    if let Some(in_rel) = forma_str_arg(args, "inputPath") {
        let in_abs = resolve_isolated_path(workspace_dir, in_rel)
            .map_err(|e| err("PATH_ISOLATION_ERROR", e))?;
        let bytes = std::fs::read(&in_abs)
            .map_err(|e| err("READ_ERROR", format!("Failed reading '{}': {e}", in_rel)))?;
        let ext = in_abs.extension().and_then(|s| s.to_str()).unwrap_or("glb");
        return FormaPrintJob::from_mesh_bytes(&bytes, ext, in_rel, unit, scale, printer, material)
            .map_err(|e| err("FORMA_DFM_ERROR", e));
    }
    let loaded = with_workspace_forma_session(ws_root, |sess| sess.print_input("forma session"))
        .map_err(|e| err("FORMA_SESSION_ERROR", e))?
        .map_err(|e| err("FORMA_DFM_ERROR", e))?;
    FormaPrintJob::resolve(loaded, unit, scale, printer, material)
        .map_err(|e| err("FORMA_DFM_ERROR", e))
}

fn execute_forma_studio_action(workspace_dir: &str, action: &str, args: &Value) -> Value {
    use aetheria_render::parametric::forma_bridge::{
        forma_inspect_mesh_bytes, forma_inspect_slice_and_uv_bytes, forma_print_profiles,
        forma_process_mesh_bytes, forma_verify_mesh_bytes_against, spec_topic,
        with_workspace_forma_session, FormaSceneSession, InspectQuery, MeshProcessRequest,
        TxAction, Unit, VerifyOptions,
    };

    let ws_root = Path::new(workspace_dir);
    let unit_str = args.get("unit").and_then(Value::as_str).unwrap_or("m");
    let unit = match Unit::parse(unit_str) {
        Ok(u) => u,
        Err(e) => return json!({ "ok": false, "errorCode": "INVALID_UNIT", "error": e }),
    };

    match action {
        // eval (+ out[] + auto-critique) — upstream `forma eval` / MCP `eval` / `POST /v1/eval`.
        "forma_pipe" => {
            let Some(script) = forma_str_arg(args, "script") else {
                return json!({ "ok": false, "errorCode": "MISSING_ARGUMENT", "error": "[CHECK] forma_pipe requires non-empty `script`" });
            };
            let persistent = args.get("session").and_then(Value::as_bool).unwrap_or(true);
            if persistent {
                match with_workspace_forma_session(ws_root, |sess| {
                    forma_pipe_on_session(sess, ws_root, workspace_dir, args, script, true)
                }) {
                    Ok(v) => v,
                    Err(e) => {
                        json!({ "ok": false, "errorCode": "FORMA_SESSION_ERROR", "error": e })
                    }
                }
            } else {
                let mut sess = FormaSceneSession::new();
                forma_pipe_on_session(&mut sess, ws_root, workspace_dir, args, script, false)
            }
        }
        // tx checkpoint/rollback/undo/reset/status — upstream MCP `tx`.
        "forma_tx" => {
            let op = forma_str_arg(args, "txAction")
                .unwrap_or("status")
                .to_ascii_lowercase();
            let tag = forma_str_arg(args, "tag");
            let res = with_workspace_forma_session(ws_root, |sess| -> Result<String, String> {
                match op.as_str() {
                    "checkpoint" => sess.tx(TxAction::Checkpoint(
                        tag.ok_or("[CHECK] forma_tx checkpoint requires `tag`")?,
                    )),
                    "rollback" => sess.tx(TxAction::Rollback(
                        tag.ok_or("[CHECK] forma_tx rollback requires `tag`")?,
                    )),
                    "undo" => sess.tx(TxAction::Undo),
                    "reset" => sess.tx(TxAction::Reset),
                    "status" => sess.inspect(InspectQuery::Overview),
                    other => Err(format!(
                        "[CHECK] unknown txAction '{other}' (use checkpoint | rollback | undo | reset | status)"
                    )),
                }
            });
            match res {
                Ok(Ok(text)) => json!({ "ok": true, "txAction": op, "summary": text }),
                Ok(Err(e)) => json!({ "ok": false, "errorCode": "FORMA_TX_ERROR", "error": e }),
                Err(e) => json!({ "ok": false, "errorCode": "FORMA_SESSION_ERROR", "error": e }),
            }
        }
        // inspect: file (`inputPath` [+ `referencePath`]) or session (`topic` | `lint` | `part` | overview).
        "forma_inspect" => {
            if let Some(in_rel) = forma_str_arg(args, "inputPath") {
                let full = match resolve_isolated_path(workspace_dir, in_rel) {
                    Ok(p) => p,
                    Err(e) => {
                        return json!({ "ok": false, "errorCode": "PATH_ISOLATION_ERROR", "error": e })
                    }
                };
                let bytes = match std::fs::read(&full) {
                    Ok(b) => b,
                    Err(e) => {
                        return json!({ "ok": false, "error": format!("Failed reading '{}': {e}", in_rel) })
                    }
                };
                let ext = full.extension().and_then(|s| s.to_str()).unwrap_or("glb");
                let rep = match forma_inspect_mesh_bytes(&bytes, ext, None, in_rel, unit) {
                    Ok(r) => r,
                    Err(e) => {
                        return json!({ "ok": false, "errorCode": "FORMA_INSPECT_ERROR", "error": e })
                    }
                };
                let (sliceability, uv_audit) =
                    match forma_inspect_slice_and_uv_bytes(&bytes, ext, None, 16) {
                        Ok((s, u)) => (json!(s), json!(u)),
                        Err(e) => (json!({ "error": e }), Value::Null),
                    };
                let verification = match forma_str_arg(args, "referencePath") {
                    Some(ref_rel) => {
                        let ref_abs = match resolve_isolated_path(workspace_dir, ref_rel) {
                            Ok(p) => p,
                            Err(e) => {
                                return json!({ "ok": false, "errorCode": "PATH_ISOLATION_ERROR", "error": e })
                            }
                        };
                        let ref_bytes = match std::fs::read(&ref_abs) {
                            Ok(b) => b,
                            Err(e) => {
                                return json!({ "ok": false, "error": format!("Failed reading reference '{}': {e}", ref_rel) })
                            }
                        };
                        let ref_ext = ref_abs
                            .extension()
                            .and_then(|s| s.to_str())
                            .unwrap_or("glb");
                        match forma_verify_mesh_bytes_against(
                            &bytes,
                            ext,
                            &ref_bytes,
                            ref_ext,
                            &VerifyOptions::default(),
                        ) {
                            Ok(v) => json!(v),
                            Err(e) => {
                                return json!({ "ok": false, "errorCode": "FORMA_VERIFY_ERROR", "error": e })
                            }
                        }
                    }
                    None => Value::Null,
                };
                return json!({
                    "ok": true,
                    "inputPath": in_rel,
                    "invariants": rep.invariants,
                    "features": rep.features,
                    "sliceability": sliceability,
                    "uvAudit": uv_audit,
                    "verification": verification,
                    "summary": rep.summary_text,
                });
            }
            if let Some(topic) = forma_str_arg(args, "topic") {
                return match spec_topic(topic) {
                    Ok(spec) => json!({ "ok": true, "topic": topic, "spec": spec }),
                    Err(e) => {
                        json!({ "ok": false, "errorCode": "FORMA_INSPECT_ERROR", "error": format!("[CHECK] {e}") })
                    }
                };
            }
            let lint = args.get("lint").and_then(Value::as_bool).unwrap_or(false);
            let part = forma_str_arg(args, "part");
            let (query_name, res) = with_workspace_forma_session(ws_root, |sess| {
                if lint {
                    ("lint", sess.inspect(InspectQuery::Lint))
                } else if let Some(p) = part {
                    ("part", sess.inspect(InspectQuery::Part(p)))
                } else {
                    ("overview", sess.inspect(InspectQuery::Overview))
                }
            })
            .unwrap_or_else(|e| ("session", Err(e)));
            match res {
                Ok(text) => {
                    json!({ "ok": true, "query": query_name, "part": part, "summary": text })
                }
                Err(e) => {
                    json!({ "ok": false, "errorCode": "FORMA_INSPECT_ERROR", "query": query_name, "error": e })
                }
            }
        }
        // export: `script` (ephemeral) | `inputPath` (stateless process) | persistent session (default).
        "forma_export" => {
            let paths = match forma_collect_output_paths(args) {
                Ok(p) if !p.is_empty() => p,
                Ok(_) => {
                    return json!({ "ok": false, "errorCode": "MISSING_ARGUMENT", "error": "[CHECK] forma_export requires `outputPath` or `outputPaths`" })
                }
                Err(v) => return v,
            };
            let part = forma_str_arg(args, "part");

            if let Some(script) = forma_str_arg(args, "script") {
                let mut sess = FormaSceneSession::new();
                if let Err(e) = forma_load_assets(&mut sess, ws_root, args) {
                    return json!({ "ok": false, "errorCode": "FORMA_ASSET_ERROR", "error": e });
                }
                if let Err(e) = sess.eval_script(forma_parse_dialect(args), script, false) {
                    return json!({ "ok": false, "errorCode": "FORMA_EVAL_ERROR", "error": e });
                }
                return match forma_export_session_outputs(
                    &mut sess,
                    workspace_dir,
                    args,
                    &paths,
                    part,
                ) {
                    Ok(exports) => {
                        json!({ "ok": true, "source": "script", "outputPath": paths.first(), "exports": exports })
                    }
                    Err(v) => v,
                };
            }

            if let Some(in_rel) = forma_str_arg(args, "inputPath") {
                let in_abs = match resolve_isolated_path(workspace_dir, in_rel) {
                    Ok(p) => p,
                    Err(e) => {
                        return json!({ "ok": false, "errorCode": "PATH_ISOLATION_ERROR", "error": e })
                    }
                };
                let in_bytes = match std::fs::read(&in_abs) {
                    Ok(b) => b,
                    Err(e) => {
                        return json!({ "ok": false, "error": format!("Failed reading '{}': {e}", in_rel) })
                    }
                };
                let in_fmt = in_abs.extension().and_then(|s| s.to_str()).unwrap_or("glb");
                let size = args.get("size").and_then(Value::as_u64).unwrap_or(256) as usize;
                let single_fmt = if paths.len() == 1 {
                    forma_str_arg(args, "outputFormat")
                } else {
                    None
                };
                let mut exports = Vec::with_capacity(paths.len());
                for rel in &paths {
                    let out_abs = match resolve_writable_isolated_path(workspace_dir, rel) {
                        Ok(p) => p,
                        Err(e) => {
                            return json!({ "ok": false, "errorCode": "PATH_ISOLATION_ERROR", "error": e, "outputPath": rel })
                        }
                    };
                    let fmt = single_fmt
                        .map(str::to_ascii_lowercase)
                        .or_else(|| {
                            out_abs
                                .extension()
                                .and_then(|s| s.to_str())
                                .map(str::to_ascii_lowercase)
                        })
                        .unwrap_or_else(|| "glb".to_string());
                    let process_fmt = if fmt == "blend" { "glb" } else { fmt.as_str() };
                    let res = match forma_process_mesh_bytes(MeshProcessRequest {
                        bytes: &in_bytes,
                        input_format: in_fmt,
                        output_format: process_fmt,
                        yup: args.get("yup").and_then(Value::as_bool),
                        scale: None,
                        center_z0: args
                            .get("centerZ0")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                        decimate_ratio: args.get("decimate").and_then(Value::as_f64),
                        target_faces: args
                            .get("targetFaces")
                            .and_then(Value::as_u64)
                            .map(|n| n as usize),
                        preview_size: size,
                        output_unit: unit,
                    }) {
                        Ok(r) => r,
                        Err(e) => {
                            return json!({ "ok": false, "errorCode": "FORMA_EXPORT_ERROR", "error": e, "outputPath": rel })
                        }
                    };
                    let written = if fmt == "blend" {
                        if let Err(e) =
                            aetheria_render::parametric::forma_bridge::forma_write_blend_from_glb(
                                &res.bytes, &out_abs,
                            )
                        {
                            return json!({ "ok": false, "errorCode": "FORMA_EXPORT_ERROR", "error": e, "outputPath": rel });
                        }
                        std::fs::metadata(&out_abs)
                            .map(|m| m.len() as usize)
                            .unwrap_or(0)
                    } else {
                        if let Err(e) = forma_write_workspace_file(&out_abs, &res.bytes) {
                            return json!({ "ok": false, "errorCode": "WRITE_ERROR", "error": e, "outputPath": rel });
                        }
                        res.bytes.len()
                    };
                    exports.push(json!({ "outputPath": rel, "format": fmt, "bytes": written, "invariants": res.invariants }));
                }
                return json!({ "ok": true, "source": "inputPath", "inputPath": in_rel, "outputPath": paths.first(), "exports": exports });
            }

            match with_workspace_forma_session(ws_root, |sess| {
                if sess.scene.part_names().is_empty() {
                    return Err(
                        json!({ "ok": false, "errorCode": "FORMA_SESSION_EMPTY", "error": "[CHECK] forma_export: workspace Forma session is empty; run `forma_pipe` first or pass `script` / `inputPath`" }),
                    );
                }
                forma_export_session_outputs(sess, workspace_dir, args, &paths, part)
            }) {
                Ok(Ok(exports)) => {
                    json!({ "ok": true, "source": "session", "outputPath": paths.first(), "exports": exports })
                }
                Ok(Err(v)) => v,
                Err(e) => json!({ "ok": false, "errorCode": "FORMA_SESSION_ERROR", "error": e }),
            }
        }
        // forma-print: `printOp` = check (default) | prep (auto-orient) | export (3mf/step/...) | profiles.
        "forma_dfm" => {
            let op = forma_str_arg(args, "printOp")
                .unwrap_or("check")
                .to_ascii_lowercase();
            if op == "profiles" {
                return match forma_print_profiles(forma_str_arg(args, "tech")) {
                    Ok(v) => json!({ "ok": true, "printOp": "profiles", "profiles": v }),
                    Err(e) => json!({ "ok": false, "errorCode": "FORMA_DFM_ERROR", "error": e }),
                };
            }
            let heatmap_rel = forma_str_arg(args, "heatmapPath");
            let heatmap_abs = match heatmap_rel {
                Some(rel) => match resolve_writable_isolated_path(workspace_dir, rel) {
                    Ok(p) => Some(p),
                    Err(e) => {
                        return json!({ "ok": false, "errorCode": "PATH_ISOLATION_ERROR", "error": e })
                    }
                },
                None => None,
            };
            let heatmap_size = heatmap_abs
                .as_ref()
                .map(|_| args.get("size").and_then(Value::as_u64).unwrap_or(512) as usize);
            let out_rel = forma_str_arg(args, "outputPath");
            let out_abs = match out_rel {
                Some(rel) => match resolve_writable_isolated_path(workspace_dir, rel) {
                    Ok(p) => Some(p),
                    Err(e) => {
                        return json!({ "ok": false, "errorCode": "PATH_ISOLATION_ERROR", "error": e })
                    }
                },
                None => None,
            };
            let out_ext = out_abs.as_ref().map(|p| {
                forma_str_arg(args, "outputFormat")
                    .map(str::to_ascii_lowercase)
                    .or_else(|| {
                        p.extension()
                            .and_then(|s| s.to_str())
                            .map(str::to_ascii_lowercase)
                    })
                    .unwrap_or_else(|| "3mf".to_string())
            });

            let job = match forma_resolve_print_job(ws_root, workspace_dir, args) {
                Ok(j) => j,
                Err(v) => return v,
            };
            let artifacts = match op.as_str() {
                "check" => job.check(heatmap_size),
                "prep" | "orient" => job.prep(out_ext.as_deref(), heatmap_size),
                "export" => match out_ext.as_deref() {
                    Some(ext) => job.export(
                        ext,
                        args.get("orient").and_then(Value::as_bool).unwrap_or(false),
                    ),
                    None => Err("[CHECK] forma_dfm export requires `outputPath`".to_string()),
                },
                other => Err(format!(
                    "[CHECK] unknown printOp '{other}' (use check | prep | export | profiles)"
                )),
            };
            let artifacts = match artifacts {
                Ok(a) => a,
                Err(e) => {
                    return json!({ "ok": false, "errorCode": "FORMA_DFM_ERROR", "printOp": op, "error": e })
                }
            };
            if let (Some(abs), Some(bytes)) = (out_abs.as_ref(), artifacts.output_bytes.as_ref()) {
                if let Err(e) = forma_write_workspace_file(abs, bytes) {
                    return json!({ "ok": false, "errorCode": "WRITE_ERROR", "error": e });
                }
            }
            if let (Some(abs), Some(png)) = (heatmap_abs.as_ref(), artifacts.heatmap_png.as_ref()) {
                if let Err(e) = forma_write_workspace_file(abs, png) {
                    return json!({ "ok": false, "errorCode": "WRITE_ERROR", "error": e });
                }
            }
            json!({
                "ok": true,
                "printOp": op,
                "report": artifacts.summary.get("report"),
                "result": artifacts.summary,
                "outputPath": artifacts.output_bytes.as_ref().and(out_rel),
                "heatmapPath": artifacts.heatmap_png.as_ref().and(heatmap_rel),
            })
        }
        _ => unreachable!(),
    }
}

fn execute_universal_build_action(workspace_dir: &str, args: &Value) -> Value {
    let Some(raw_ir) = args.get("constructionIr") else {
        return json!({
            "ok": false,
            "errorCode": "MISSING_CONSTRUCTION_IR",
            "error": "`universal_build` requires `constructionIr` JSON object."
        });
    };
    let ir: crate::studio::universal_construction::ConstructionIr =
        match serde_json::from_value(raw_ir.clone()) {
            Ok(v) => v,
            Err(e) => {
                return json!({
                    "ok": false,
                    "errorCode": "INVALID_CONSTRUCTION_IR",
                    "error": format!("[CHECK] Invalid ConstructionIr JSON: {e}")
                });
            }
        };

    let (build, session) = match crate::studio::universal_construction::plan_and_build(&ir) {
        Ok(pair) => pair,
        Err(e) => {
            return json!({
                "ok": false,
                "errorCode": "UNIVERSAL_BUILD_ERROR",
                "error": e
            });
        }
    };

    let auto_rig = args
        .get("autoRig")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut exported_path: Option<String> = None;
    let mut exported_bytes: usize = 0;

    if let Some(rel_out) = forma_str_arg(args, "outputPath") {
        let out_abs = match resolve_writable_isolated_path(workspace_dir, rel_out) {
            Ok(p) => p,
            Err(e) => {
                return json!({
                    "ok": false,
                    "errorCode": "PATH_ISOLATION_ERROR",
                    "error": e
                });
            }
        };
        let bytes_res: Result<Vec<u8>, String> = if auto_rig {
            // Route `universal_build(autoRig=true)` through the mature `UnifiedScene` + `rig-core`/`BoneDry`
            // arbitrary compositional rig kernel + Material Core PBR baker (free of 22-bone humanoid lock-in).
            let inline_mat_doc = forma_str_arg(args, "materialDoc").map(ToString::to_string).or_else(|| {
                forma_str_arg(args, "materialPath").and_then(|rel| {
                    resolve_isolated_path(workspace_dir, rel)
                        .ok()
                        .and_then(|p| std::fs::read_to_string(p).ok())
                })
            });
            crate::studio::unified_scene::UnifiedScene::from_construction_ir_with_auto_rig_and_materials(
                &ir,
                inline_mat_doc.as_deref(),
            )
            .and_then(|mut unified| {
                let _ = unified.bake_materials()?;
                unified.export_glb_bytes()
            })
        } else {
            let ext = out_abs
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("glb")
                .to_ascii_lowercase();
            session
                .scene
                .export_scene_bytes(&ext)
                .map_err(|e| format!("[CHECK] {e}"))
        };
        match bytes_res {
            Ok(bytes) => {
                if let Err(e) = forma_write_workspace_file(&out_abs, &bytes) {
                    return json!({
                        "ok": false,
                        "errorCode": "EXPORT_WRITE_ERROR",
                        "error": e
                    });
                }
                exported_bytes = bytes.len();
                exported_path = Some(rel_out.to_string());
            }
            Err(e) => {
                return json!({
                    "ok": false,
                    "errorCode": "EXPORT_ERROR",
                    "error": e
                });
            }
        }
    }

    json!({
        "ok": build.overall_passed,
        "build": build,
        "outputPath": exported_path,
        "outputBytes": exported_bytes,
        "autoRig": auto_rig
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rig_studio_tool_executes_presets_preview_qa_and_blocks_traversal() {
        let tmp = std::env::temp_dir().join(format!("aetheria_render_tool_test_{}", now_ms()));
        std::fs::create_dir_all(&tmp).expect("mkdir tmp");
        let ws = tmp.to_string_lossy().to_string();

        let presets = execute_rig_studio(&ws, &json!({ "action": "presets" })).await;
        assert_eq!(presets["ok"], true);
        assert!(presets["characters"]
            .as_array()
            .is_some_and(|a| a.len() >= 8));
        assert!(presets["fcurvePresets"]
            .as_array()
            .is_some_and(|a| a.len() >= 6));

        let desc = execute_rig_studio(&ws, &json!({ "action": "describe" })).await;
        assert_eq!(desc["ok"], true);
        assert_eq!(
            desc["controlChannels"]["channels"]
                .as_array()
                .map(|a| a.len()),
            Some(33)
        );
        assert_eq!(desc["controlRigRanges"]["jumpHeight"], json!([0.0, 2.0]));

        let clips = execute_rig_studio(&ws, &json!({ "action": "list_clips" })).await;
        assert_eq!(clips["ok"], true);
        assert!(clips["clips"].as_array().is_some_and(|a| a.len() >= 7));
        let clips_str = clips.to_string();
        assert!(
            !clips_str.contains(".bvh"),
            "LLM view must never expose raw .bvh paths"
        );

        // Write valid 9:16 rig-film.json inside temp workspace
        let mut spec = aetheria_render::demo_12s_film_spec();
        spec.width = 540;
        spec.height = 960;
        spec.anime_stepped_fps = Some(12);
        std::fs::write(
            tmp.join("rig-film.json"),
            serde_json::to_string_pretty(&spec).expect("json"),
        )
        .expect("write spec");

        let prev =
            execute_rig_studio(&ws, &json!({ "action": "preview", "timestamps": [0.5] })).await;
        assert_eq!(prev["ok"], true, "preview failed: {:?}", prev);
        assert_eq!(prev["_vision_images"].as_array().map(|a| a.len()), Some(1));
        assert!(tmp
            .join(".aetheria/rig-preview/rig_preview_0.png")
            .is_file());

        let dp = execute_rig_studio(&ws, &json!({ "action": "design_preview" })).await;
        assert_eq!(dp["ok"], true);
        assert_eq!(dp["qaV2"]["schema"], "aetheria.channel_qa.v1");

        let qa = execute_rig_studio(&ws, &json!({ "action": "qa" })).await;
        assert_eq!(qa["ok"], true, "qa failed: {:?}", qa);
        assert_eq!(qa["report"]["schema"], "aetheria.rig_qa.v1");
        assert_eq!(qa["qaV2"]["schema"], "aetheria.channel_qa.v1");
        assert!(tmp.join("output/rig-qa-strip.png").is_file());

        // Unknown clip_id must be rejected cleanly by [CHECK]
        let mut bad_clip_spec = aetheria_render::demo_12s_film_spec();
        bad_clip_spec.timeline[0].clip_id = Some("wild_unknown_backflip".to_string());
        std::fs::write(
            tmp.join("bad-clip.json"),
            serde_json::to_string(&bad_clip_spec).expect("json"),
        )
        .expect("write bad spec");
        let bad_clip =
            execute_rig_studio(&ws, &json!({ "action": "qa", "specPath": "bad-clip.json" })).await;
        assert_eq!(bad_clip["ok"], false);
        assert!(bad_clip["error"]
            .as_str()
            .unwrap_or("")
            .contains("[CHECK]"));

        // Path traversal must be rejected cleanly
        let bad = execute_rig_studio(
            &ws,
            &json!({ "action": "preview", "specPath": "../../outside.json" }),
        )
        .await;
        assert_eq!(bad["ok"], false);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn m2_and_m3_describe_intent_and_tolerant_patch_e2e_twice() {
        let tmp = std::env::temp_dir().join("aetheria_p23_rig_studio_e2e");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).expect("mkdir tmp");
        let ws = tmp.to_string_lossy().to_string();

        for topic in ["recipes", "channels", "semantics", "errors"] {
            let td =
                execute_rig_studio(&ws, &json!({ "action": "describe", "topic": topic })).await;
            assert_eq!(td["ok"], true, "topic {topic} failed: {td:?}");
            assert!(td.to_string().len() <= 2048, "topic {topic} exceeded 2 KiB");
        }
        let bad_topic =
            execute_rig_studio(&ws, &json!({ "action": "describe", "topic": "nope" })).await;
        assert_eq!(bad_topic["ok"], false);
        assert!(bad_topic["error"]
            .as_str()
            .unwrap_or("")
            .contains("[CHECK]"));

        for pass_idx in 0..2 {
            // M2 pass + M2 fail
            std::fs::write(
                tmp.join("ok-wave.json"),
                r#"{"actors":[{"id":"hero","preset":"aria"}],"timeline":[{"t":[0,2],"actor":"hero","intent":[{"recipe":"wave","params":{"side":"right","intensity":0.7}}]}]}"#,
            ).unwrap();
            let ok_dp = execute_rig_studio(
                &ws,
                &json!({ "action": "design_preview", "specPath": "ok-wave.json" }),
            )
            .await;
            assert_eq!(ok_dp["ok"], true, "run {pass_idx}: {ok_dp:?}");
            assert!(ok_dp["digest"].as_str().unwrap_or("").contains("wave("));

            std::fs::write(
                tmp.join("bad-param.json"),
                r#"{"actors":[{"id":"hero","preset":"aria"}],"timeline":[{"t":[0,2],"actor":"hero","intent":[{"recipe":"wave","params":{"intensity":9.0}}]}]}"#,
            ).unwrap();
            let bad_dp = execute_rig_studio(
                &ws,
                &json!({ "action": "design_preview", "specPath": "bad-param.json" }),
            )
            .await;
            assert_eq!(bad_dp["ok"], false);
            assert!(bad_dp["error"].as_str().unwrap_or("").contains("[CHECK]"));
            assert!(!bad_dp["suggestions"].as_array().unwrap().is_empty());

            // M3 fail -> apply RFC 6902 patch -> pass
            let broken_raw = r#"{"actors":[{"id":"hero","preset":"aria"}],"timeline":[{"t":[0,2],"actor":"hero","yawTO":45.0,"intent":[{"recipe":"wve"}]}]}"#;
            std::fs::write(tmp.join("typo.json"), broken_raw).unwrap();
            let fail_dp = execute_rig_studio(
                &ws,
                &json!({ "action": "design_preview", "specPath": "typo.json" }),
            )
            .await;
            assert_eq!(fail_dp["ok"], false);
            assert!(!fail_dp["unknownKeys"].as_array().unwrap().is_empty());
            let mut doc: Value = serde_json::from_str(broken_raw).unwrap();
            let mut ops: Vec<aetheria_render::intent_feedback::Rfc6902Op> = Vec::new();
            for item in fail_dp["unknownKeys"].as_array().unwrap() {
                if let Ok(p) = serde_json::from_value::<
                    Vec<aetheria_render::intent_feedback::Rfc6902Op>,
                >(item["patch"].clone())
                {
                    ops.extend(p);
                }
            }
            for item in fail_dp["suggestions"].as_array().unwrap() {
                if let Ok(p) = serde_json::from_value::<
                    Vec<aetheria_render::intent_feedback::Rfc6902Op>,
                >(item["patch"].clone())
                {
                    ops.extend(p);
                }
            }
            aetheria_render::intent_feedback::apply_rfc6902_patch(&mut doc, &ops).unwrap();
            std::fs::write(
                tmp.join("fixed.json"),
                serde_json::to_string_pretty(&doc).unwrap(),
            )
            .unwrap();
            let fixed_dp = execute_rig_studio(
                &ws,
                &json!({ "action": "design_preview", "specPath": "fixed.json" }),
            )
            .await;
            assert_eq!(fixed_dp["ok"], true, "fixed run {pass_idx}: {fixed_dp:?}");
            assert!(fixed_dp["digest"]
                .as_str()
                .unwrap_or("")
                .contains("yawTo=45deg"));
        }

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn rig_studio_unified_character_action_builds_from_prompt_and_exports_glb() {
        let tmp = std::env::temp_dir().join(format!("aetheria_unified_tool_{}", now_ms()));
        let _ = std::fs::create_dir_all(&tmp);
        let ws = tmp.to_string_lossy().to_string();

        let out = execute_rig_studio(
            &ws,
            &json!({
                "action": "unified_character",
                "prompt": "knight in blue cloak walking forward, stopping, looking around, and raising hand",
                "bakeMaterials": false,
                "outputPath": "exports/knight.glb"
            }),
        )
        .await;
        assert_eq!(out["ok"], true, "unified_character output: {out:?}");
        assert!(out["sceneId"].as_str().unwrap_or("").starts_with("uscene_"));
        assert!(out["entityCount"].as_u64().unwrap_or(0) >= 17);
        assert_eq!(out["rigHygiene"]["passed"], true);
        assert!(tmp.join("exports/knight.glb").exists());

        let _ = std::fs::remove_dir_all(&tmp);
    }
}

fn execute_unified_character_action(workspace_dir: &str, args: &Value) -> Value {
    use crate::paths::gen_id;
    use crate::studio::unified_scene::{CharacterActionSequence, UnifiedScene};
    use crate::studio::unified_scene_bridge::register_unified_scene;
    use crate::studio::universal_construction::ConstructionIr;
    use aetheria_render::parametric::hullyeah_bridge::ConditioningOp;

    let object_id = forma_str_arg(args, "objectId")
        .or_else(|| forma_str_arg(args, "actor"))
        .unwrap_or("ai_character")
        .to_string();
    let material_doc = forma_str_arg(args, "materialDoc");
    let prompt = forma_str_arg(args, "prompt");

    let (mut scene, planned_seq) = if let Some(raw_ir) = args.get("constructionIr") {
        let ir: ConstructionIr = match serde_json::from_value(raw_ir.clone()) {
            Ok(v) => v,
            Err(e) => {
                return json!({
                    "ok": false,
                    "errorCode": "INVALID_CONSTRUCTION_IR",
                    "error": format!("Invalid `constructionIr`: {e}")
                });
            }
        };
        match UnifiedScene::from_construction_ir_with_auto_rig_and_materials(&ir, material_doc) {
            Ok(s) => (s, None),
            Err(e) => return json!({ "ok": false, "error": e }),
        }
    } else if let Some(p) = prompt {
        match UnifiedScene::build_canonical_humanoid(&object_id) {
            Ok(s) => (
                s,
                Some(UnifiedScene::parse_action_sequence_from_prompt(p, &object_id)),
            ),
            Err(e) => return json!({ "ok": false, "error": e }),
        }
    } else {
        match UnifiedScene::build_canonical_humanoid(&object_id) {
            Ok(s) => (s, None),
            Err(e) => return json!({ "ok": false, "error": e }),
        }
    };

    if let Some(doc) = material_doc {
        if args.get("constructionIr").is_none() {
            if let Err(e) = scene.set_material_doc(doc) {
                return json!({ "ok": false, "error": e });
            }
        }
    }

    let condition_torso = args
        .get("conditionTorso")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    if condition_torso && scene.entities.contains_key("torso") {
        if let Err(e) = scene.condition_part_with_hullyeah(
            "torso",
            ConditioningOp::Repair {
                weld_eps: 1e-4,
                max_hole_edges: 16,
            },
        ) {
            return json!({ "ok": false, "error": e });
        }
    }

    let explicit_seq: Option<CharacterActionSequence> = match args.get("sequence") {
        Some(raw) => match serde_json::from_value(raw.clone()) {
            Ok(s) => Some(s),
            Err(e) => {
                return json!({
                    "ok": false,
                    "errorCode": "INVALID_ACTION_SEQUENCE",
                    "error": format!("Invalid `sequence`: {e}")
                });
            }
        },
        None => None,
    };

    let motion_frames = if let Some(ref seq) = explicit_seq.or(planned_seq) {
        match scene.apply_character_action_sequence(seq) {
            Ok(n) => n,
            Err(e) => return json!({ "ok": false, "error": e }),
        }
    } else {
        0
    };

    let bake_materials = args
        .get("bakeMaterials")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let baked_material_count = if bake_materials {
        match scene.bake_materials() {
            Ok(n) => n,
            Err(e) => return json!({ "ok": false, "error": e }),
        }
    } else {
        0
    };

    let (ground_state, foot_y) = match scene.step_jolt_physics(30, 1.0 / 60.0, glam::Vec3::ZERO) {
        Ok((gs, fy, _)) => (format!("{gs:?}"), fy),
        Err(_) => ("Disabled".to_string(), 0.0),
    };
    let cloth_max_displacement = scene.step_cloth(0.5, 10, 1.0 / 60.0).unwrap_or(0.0);
    let rig_hygiene = match scene.lint_rig_hygiene() {
        Ok(h) => h,
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    let mut exported_path: Option<String> = None;
    if let Some(rel_out) = forma_str_arg(args, "outputPath") {
        let target = match resolve_writable_isolated_path(workspace_dir, rel_out) {
            Ok(p) => p,
            Err(e) => return json!({ "ok": false, "error": e }),
        };
        let bytes = match scene.export_glb_bytes() {
            Ok(b) => b,
            Err(e) => return json!({ "ok": false, "error": e }),
        };
        if let Some(parent) = target.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(e) = std::fs::write(&target, &bytes) {
            return json!({ "ok": false, "error": format!("Failed to write GLB: {e}") });
        }
        exported_path = Some(target.to_string_lossy().to_string());
    }

    let scene_id = gen_id("uscene");
    let entity_count = scene.entities.len();
    let duration_sec = scene.motion_duration_s;
    let obj_id_out = scene.object_id.clone();
    register_unified_scene(scene_id.clone(), scene);

    json!({
        "ok": true,
        "sceneId": scene_id,
        "objectId": obj_id_out,
        "entityCount": entity_count,
        "durationSec": duration_sec,
        "motionFrames": motion_frames,
        "bakedMaterialCount": baked_material_count,
        "groundState": ground_state,
        "footY": foot_y,
        "clothMaxDisplacement": cloth_max_displacement,
        "rigHygiene": rig_hygiene,
        "exportedGlbPath": exported_path,
        "output": format!("Built unified 3D character '{}' (sceneId={}, {} parts, {} baked PBR, ground={}).", obj_id_out, scene_id, entity_count, baked_material_count, ground_state)
    })
}
