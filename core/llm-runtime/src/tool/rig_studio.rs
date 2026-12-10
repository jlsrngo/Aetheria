//! Agent tool `rig_studio` — exposes Aetheria's single-authority 3D engine pipeline
//! (`ConstructionIr` -> Sculta/Forma -> Hullyeah -> BoneDry/RigCore -> Motion Core ->
//! Material Core -> Jolteon/wgpu Render -> GLB) directly to the LLM agent.

use serde_json::{json, Value};
use std::path::Path;

#[cfg(test)]
use crate::paths::now_ms;
use crate::tool::path_guard::{resolve_isolated_path, resolve_writable_isolated_path};

pub fn rig_studio_tool_definition() -> Value {
    let mut props = match json!({
        "action": {
            "type": "string",
            "enum": ["describe", "forma_pipe", "forma_tx", "forma_inspect", "forma_export", "universal_build", "unified_character", "unified_set_motion", "unified_render_video"],
            "description": "Operation: `describe`, Forma tools (`forma_pipe`, `forma_tx`, `forma_inspect`, `forma_export`), `universal_build`, `unified_character` (full 6-engine pipeline), `unified_set_motion` (apply `aetheria.universal-motion/v1` doc to a registered `sceneId`), and `unified_render_video` (native 3D scene -> wgpu/Jolteon frame loop -> FFmpeg H.264 MP4 + optional audio/SFX tracks)."
        },
        "topic": { "type": "string", "enum": ["capabilities", "styles", "plan", "forma_pipe", "character_forma", "forma_compact", "forma_gbnf", "material", "deform", "curves", "uv", "remesh", "scene", "print"], "description": "For `describe`: compact engine topic or Forma progressive spec topic." }
    }) {
        Value::Object(map) => map,
        _ => serde_json::Map::new(),
    };
    if let Value::Object(extra_forma) = json!({
        "script": { "type": "string", "description": "For `forma_pipe` / `forma_export`: Forma-Pipe (`Dialect::Pipe`) or Compact DSL (`Dialect::Compact`) script." },
        "dialect": { "type": "string", "enum": ["pipe", "compact"], "description": "For `forma_pipe`: DSL dialect (`pipe` default)." },
        "strict": { "type": "boolean", "description": "For `forma_pipe`: reject non-manifold / non-watertight solids (default true)." },
        "session": { "type": "boolean", "description": "For `forma_pipe`: reuse persistent workspace Forma session across calls (default true; false = ephemeral)." },
        "assets": { "type": "array", "items": { "type": "string" }, "description": "Workspace-relative asset paths preloaded into Forma session memory for `load(...)`." },
        "txAction": { "type": "string", "enum": ["checkpoint", "rollback", "undo", "reset", "status"], "description": "For `forma_tx`: transaction command on the workspace Forma session." },
        "tag": { "type": "string", "description": "For `forma_tx` (`checkpoint`/`rollback`): snapshot tag name." },
        "lint": { "type": "boolean", "description": "For `forma_inspect`: run full scene lint on the active workspace Forma session." },
        "scene": { "type": "boolean", "description": "For `forma_pipe` / `forma_export`: export all named parts as a multi-part scene." },
        "part": { "type": "string", "description": "Optional part name to inspect/export from Forma scene." },
        "inputPath": { "type": "string", "description": "Workspace-relative `.glb`/`.obj`/`.stl` file for `forma_inspect` or `forma_export`." },
        "referencePath": { "type": "string", "description": "Optional workspace-relative reference `.glb`/`.obj`/`.stl` for `forma_inspect` quantitative comparison (Chamfer, Hausdorff, Volumetric IoU, Normal Consistency)." },
        "outputPath": { "type": "string", "description": "Workspace-relative destination file for `forma_export` / `unified_character` / `unified_render_video` (`.glb`, `.obj`, `.stl`, `.step`, `.3mf`, `.svg`, `.png`, `.blend`, `.mp4`)." },
        "outputPaths": { "type": "array", "items": { "type": "string" }, "description": "Batch workspace-relative destination files for `forma_pipe` / `forma_export`." },
        "outputFormat": { "type": "string", "enum": ["glb", "obj", "stl", "step", "3mf", "svg", "png", "blend"], "description": "Target export format for `forma_export` or `forma_pipe`." },
        "unit": { "type": "string", "enum": ["m", "cm", "mm", "um", "in", "ft"], "description": "Model unit for Forma inspection/export (default `m`)." },
        "size": { "type": "integer", "description": "Optional PNG preview resolution for `forma_export` / `forma_pipe` (default 256)." },
        "view": { "type": "string", "description": "Optional preview view angle (`iso`, `front`, `top`, `side`) for `forma_export`." }
    }) {
        props.extend(extra_forma);
    }
    if let Value::Object(extra_universal) = json!({
        "constructionIr": {
            "type": "object",
            "description": "Required for `universal_build` and production `unified_character`: structured domain-agnostic `ConstructionIr` JSON (`objectId`, `description`, `unit`, `materials`, `components`, `constraints`, optional `referenceHints`)."
        },
        "materialPath": {
            "type": "string",
            "description": "Optional workspace-relative `.material.json` document applied during material baking."
        },
        "materialDoc": {
            "type": "string",
            "description": "Optional inline `MaterialDocument` JSON string applied during `unified_character` material baking."
        },
        "stylePack": {
            "type": "string",
            "description": "Optional StylePack ID (see `describe(topic: \"styles\")`) or workspace-relative `.style.json` applied during `unified_character`."
        },
        "rigScript": {
            "type": "string",
            "description": "Optional custom Rig-Lang script (skeleton, IK chains, constraints, `bind_gvb`) applied during `unified_character`."
        },
        "motionDoc": {
            "description": "Optional `aetheria.universal-motion/v1` JSON object or JSON string compiled and baked via Motion Core into `UnifiedScene` (`unified_character` or `unified_set_motion`)."
        },
        "ragdollEnabled": {
            "type": "boolean",
            "description": "For `unified_character`: enable JoltPhysics articulated ragdoll simulation (default false)."
        },
        "conditionAll": {
            "type": "boolean",
            "description": "For `unified_character`: run Hullyeah topological repair on all entities instead of only primary structural entities (default false)."
        },
        "prompt": {
            "type": "string",
            "description": "For `unified_character`: natural-language action description applied on top of `constructionIr`."
        },
        "useDemoFixture": {
            "type": "boolean",
            "description": "For `unified_character`: explicit opt-in (`false` by default) to build the isolated 17-part humanoid demo fixture when `constructionIr` is omitted."
        },
        "sequence": {
            "type": "object",
            "description": "For `unified_character`: explicit `CharacterActionSequence` JSON (`actor`, `duration`, `sequence`)."
        },
        "conditionTorso": {
            "type": "boolean",
            "description": "For `unified_character`: run generalized Hullyeah conditioning on primary structural parts (torso/chest/body/head/chassis or largest part; default true)."
        },
        "bakeMaterials": {
            "type": "boolean",
            "description": "For `unified_character`: bake Material Core PBR maps (default true)."
        },
        "sceneId": {
            "type": "string",
            "description": "For `unified_set_motion` / `unified_render_video`: registered `UnifiedScene` ID returned by `unified_character` or `/api/studio/unified/build`."
        },
        "width": { "type": "integer", "description": "For `unified_render_video`: video width in pixels (default 720, even)." },
        "height": { "type": "integer", "description": "For `unified_render_video`: video height in pixels (default 720, even)." },
        "fps": { "type": "integer", "description": "For `unified_render_video`: frame rate (default 24, max 60)." },
        "duration": { "type": "number", "description": "For `unified_render_video`: clip duration in seconds (default scene motion duration)." },
        "backend": { "type": "string", "enum": ["wgpu", "jolteon_cpu"], "description": "For `unified_render_video`: 3D render backend (`wgpu` fast GPU default or `jolteon_cpu` offline OpenPBR)." },
        "cameraOrbitDeg": { "type": "number", "description": "For `unified_render_video`: starting camera orbit angle in degrees (default 0)." },
        "cameraEndOrbitDeg": { "type": "number", "description": "For `unified_render_video`: optional ending camera orbit angle in degrees for smooth turntable/camera motion." },
        "lookdevFx": { "type": "object", "description": "Optional `NprV3Settings` JSON (`extraLights`, `iblIntensity`, `ssaoStrength`, `bloomStrength`, `dofStrength`, `pcssSoftness`, `agxTonemap`) for `unified_character` lookdev." },
        "visemeTrack": { "type": "array", "description": "Optional phoneme lip-sync track `[[timeS, phoneme, intensity], ...]` (`A|E|I|O|U|M|F|rest`)." },
        "audioTracks": {
            "type": "array",
            "description": "For `unified_render_video`: optional workspace-relative audio/SFX/voice tracks (`[{ path, startS, volume }]`) muxed directly into the MP4.",
            "items": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "startS": { "type": "number" },
                    "volume": { "type": "number" }
                },
                "required": ["path"]
            }
        }
    }) {
        props.extend(extra_universal);
    }
    json!({
        "type": "function",
        "function": {
            "name": "rig_studio",
            "description": "Drives Aetheria's single-authority 3D engine pipeline (ConstructionIr -> Sculta/Forma -> Hullyeah -> BoneDry/RigCore -> Motion Core -> Material Core -> Jolteon/wgpu Render -> GLB).",
            "parameters": {
                "type": "object",
                "properties": Value::Object(props),
                "required": ["action"]
            }
        }
    })
}

pub async fn execute_rig_studio(workspace_dir: &str, args: &Value) -> Value {
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("describe")
        .trim()
        .to_ascii_lowercase();

    match action.as_str() {
        "describe" => {
            if let Some(topic) = args
                .get("topic")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if topic.eq_ignore_ascii_case("capabilities") {
                    return json!({
                        "ok": true,
                        "topic": "capabilities",
                        "engines": [
                            "geometry (Forma/Sculta Geometry, Modifiers, Stroke FX)",
                            "conditioning (Hullyeah Mesh Repair, Remesh, UV Packing)",
                            "rigging (BoneDry + Rig Core, IK, DQS Skinning, Shape Keys)",
                            "motion (Motion IR, JoltPhysics, XPBD Cloth, Secondary Dynamics)",
                            "material (Material IR & 3D Surface-Signal Baker)",
                            "render-cpu + render-gpu (wgpu & CPU OpenPBR Rendering)"
                        ]
                    });
                }
                if topic.eq_ignore_ascii_case("styles") {
                    let styles: Vec<String> =
                        crate::engine::style_pack::StylePackCatalog::load_embedded()
                            .styles
                            .into_iter()
                            .map(|s| s.id)
                            .collect();
                    return json!({ "ok": true, "topic": "styles", "schema": "aetheria.style/v1", "styles": styles });
                }
                if topic.eq_ignore_ascii_case("plan") {
                    return json!({ "ok": true, "topic": "plan", "schema": "SceneMotionIntent.scenePlan", "fields": ["actors[{id,preset|blueprintPath,pos,yaw}]", "props[{id,kind,pos,color}]", "beats[{id,t,actor,base,intent,expression}]", "camera", "physics", "style"] });
                }
                if topic.eq_ignore_ascii_case("forma_pipe") {
                    return json!({
                        "ok": true,
                        "topic": "forma_pipe",
                        "spec": crate::engine::bridges::forma_bridge::SPEC_PIPE
                    });
                }
                if topic.eq_ignore_ascii_case("character_forma") {
                    return json!({
                        "ok": true,
                        "topic": "character_forma",
                        "guide": "Use ConstructionIr + UnifiedScene (`unified_character` / `universal_build`) so geometry executes through Sculta/Forma -> Hullyeah -> BoneDry/RigCore -> Motion Core -> Material Core."
                    });
                }
                if topic.eq_ignore_ascii_case("forma_compact") {
                    return json!({ "ok": true, "topic": "forma_compact", "spec": crate::engine::bridges::forma_bridge::SPEC_COMPACT });
                }
                if topic.eq_ignore_ascii_case("forma_gbnf") {
                    return json!({ "ok": true, "topic": "forma_gbnf", "gbnf": crate::engine::bridges::forma_bridge::SPEC_PIPE_GBNF });
                }
                if topic.eq_ignore_ascii_case("material") {
                    return json!({
                        "ok": true,
                        "topic": "material",
                        "spec": material::lang::SPEC_MATERIAL,
                        "gbnf": material::lang::SPEC_MATERIAL_GBNF
                    });
                }
                if let Ok(forma_doc) = crate::engine::bridges::forma_bridge::spec_topic(topic) {
                    return json!({ "ok": true, "topic": topic, "spec": forma_doc });
                }
                return json!({
                    "ok": false,
                    "error": format!("[CHECK] Unknown describe topic '{topic}'. Use capabilities | styles | plan | forma_pipe | character_forma | forma_compact | forma_gbnf | material | deform | curves | uv | remesh | scene | print.")
                });
            }
            json!({
                "ok": true,
                "architecture": "Single-Authority 6-Engine Pipeline (Sculta + Hullyeah + BoneDry + Jolteon + Motion Core + Material Core -> UnifiedScene)",
                "actions": ["describe", "forma_pipe", "forma_tx", "forma_inspect", "forma_export", "universal_build", "unified_character", "unified_set_motion", "unified_render_video"]
            })
        }
        "forma_pipe" | "forma_tx" | "forma_inspect" | "forma_export" => {
            execute_forma_studio_action(workspace_dir, &action, args)
        }
        "universal_build" => execute_universal_build_action(workspace_dir, args),
        "unified_character" => execute_unified_character_action(workspace_dir, args),
        "unified_set_motion" => execute_unified_set_motion_action(args),
        "unified_render_video" => execute_unified_render_video_action(workspace_dir, args),
        other => json!({
            "ok": false,
            "error": format!("Unknown rig_studio action '{}'. Use describe | forma_pipe | forma_tx | forma_inspect | forma_export | universal_build | unified_character | unified_set_motion | unified_render_video.", other)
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

fn forma_parse_dialect(args: &Value) -> crate::engine::bridges::forma_bridge::Dialect {
    use crate::engine::bridges::forma_bridge::Dialect;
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
    sess: &mut crate::engine::bridges::forma_bridge::FormaSceneSession,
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

/// Exports the session (part or full scene) to every requested workspace path.
/// Supports `glb|obj|stl|step|stp|3mf|svg|png|blend`.
fn forma_export_session_outputs(
    sess: &mut crate::engine::bridges::forma_bridge::FormaSceneSession,
    workspace_dir: &str,
    args: &Value,
    paths: &[String],
    part: Option<&str>,
) -> Result<Vec<Value>, Value> {
    use crate::engine::bridges::forma_bridge::ExportTarget;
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
    sess: &mut crate::engine::bridges::forma_bridge::FormaSceneSession,
    ws_root: &Path,
    workspace_dir: &str,
    args: &Value,
    script: &str,
    persistent: bool,
) -> Value {
    use crate::engine::bridges::forma_bridge::InspectQuery;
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

fn execute_forma_studio_action(workspace_dir: &str, action: &str, args: &Value) -> Value {
    use crate::engine::bridges::forma_bridge::{
        forma_inspect_mesh_bytes, forma_inspect_slice_and_uv_bytes, forma_process_mesh_bytes,
        forma_verify_mesh_bytes_against, spec_topic, with_workspace_forma_session,
        FormaSceneSession, InspectQuery, MeshProcessRequest, TxAction, Unit, VerifyOptions,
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
                            crate::engine::bridges::forma_bridge::forma_write_blend_from_glb(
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
    let ir: crate::engine::universal_construction::ConstructionIr =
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

    let (build, session) = match crate::engine::universal_construction::plan_and_build(&ir) {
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
            crate::engine::unified_scene::UnifiedScene::from_construction_ir_with_auto_rig_and_materials(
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
    async fn rig_studio_unified_character_action_builds_from_prompt_and_exports_glb() {
        let tmp = std::env::temp_dir().join(format!("aetheria_unified_tool_{}", now_ms()));
        let _ = std::fs::create_dir_all(&tmp);
        let ws = tmp.to_string_lossy().to_string();

        // 1. Prompt-only without `constructionIr` and without `useDemoFixture: true` must fail cleanly
        let rejected = execute_rig_studio(
            &ws,
            &json!({
                "action": "unified_character",
                "prompt": "knight walking forward",
                "bakeMaterials": false
            }),
        )
        .await;
        assert_eq!(rejected["ok"], false, "prompt-only without constructionIr must be rejected: {rejected:?}");
        assert_eq!(rejected["errorCode"], "MISSING_CONSTRUCTION_IR");

        // 2. Production build with explicit `constructionIr` + `prompt` succeeds and exports custom GLB
        let out_custom = execute_rig_studio(
            &ws,
            &json!({
                "action": "unified_character",
                "objectId": "automaton_unit",
                "constructionIr": {
                    "objectId": "automaton_unit",
                    "description": "2-part articulated automaton",
                    "unit": "m",
                    "materials": {
                        "steel": { "color": [0.62, 0.66, 0.72], "metallic": 0.8, "roughness": 0.3 }
                    },
                    "components": [
                        {
                            "id": "chassis",
                            "role": "torso",
                            "geometry": { "kind": "primitive", "primitive": "box", "dims": [0.40, 0.28, 0.55] },
                            "placement": { "mode": "absolute", "position": [0.0, 0.0, 0.60] },
                            "material": "steel",
                            "rigGroup": "spine"
                        },
                        {
                            "id": "sensor_head",
                            "role": "head",
                            "parent": "chassis",
                            "geometry": { "kind": "primitive", "primitive": "sphere", "dims": [0.22, 0.22, 0.22], "segments": 12 },
                            "placement": { "mode": "onTopOf", "target": "chassis", "gap": 0.02 },
                            "material": "steel",
                            "rigGroup": "head"
                        }
                    ]
                },
                "prompt": "walking forward, stopping, looking around",
                "bakeMaterials": false,
                "outputPath": "exports/automaton.glb"
            }),
        )
        .await;
        assert_eq!(out_custom["ok"], true, "unified_character custom IR output: {out_custom:?}");
        assert!(out_custom["sceneId"].as_str().unwrap_or("").starts_with("uscene_"));
        assert_eq!(out_custom["entityCount"].as_u64().unwrap_or(0), 2);
        assert_eq!(out_custom["rigHygiene"]["passed"], true);
        assert!(tmp.join("exports/automaton.glb").exists());

        // 3. Explicit opt-in demo fixture (`useDemoFixture: true`) still works for demos/benchmarks
        let out_demo = execute_rig_studio(
            &ws,
            &json!({
                "action": "unified_character",
                "useDemoFixture": true,
                "prompt": "knight in blue cloak walking forward, stopping, looking around, and raising hand",
                "bakeMaterials": false,
                "outputPath": "exports/knight.glb"
            }),
        )
        .await;
        assert_eq!(out_demo["ok"], true, "unified_character demo output: {out_demo:?}");
        assert!(out_demo["entityCount"].as_u64().unwrap_or(0) >= 17);
        assert_eq!(out_demo["rigHygiene"]["passed"], true);
        assert!(out_demo["conditionedParts"].as_array().is_some_and(|a| !a.is_empty()));
        assert!(out_demo["skinQuality"].as_object().is_some_and(|m| !m.is_empty()));
        assert!(tmp.join("exports/knight.glb").exists());

        // 4. Verify schema has no dead `forma_dfm`, and exposes `unified_set_motion`
        let def = rig_studio_tool_definition();
        let enum_vals: Vec<&str> = def["function"]["parameters"]["properties"]["action"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(!enum_vals.contains(&"forma_dfm"));
        assert!(enum_vals.contains(&"unified_set_motion"));

        // 5. Verify generalized Hullyeah conditioning (non-"torso" entity "chassis"), materialPath,
        //    stylePack, ragdollEnabled, and universal_motion -> UnifiedScene wiring!
        std::fs::create_dir_all(tmp.join("materials")).unwrap();
        std::fs::write(
            tmp.join("materials/automaton.material.json"),
            r#"{
              "version": 1,
              "materials": {
                "steel_mat": { "preset": "anisotropic_alloy", "params": { "base_color": [0.6, 0.65, 0.7] } }
              },
              "bindings": [
                { "select": { "part": "chassis" }, "material": "steel_mat" }
              ]
            }"#,
        )
        .unwrap();
        let out_wired = execute_rig_studio(
            &ws,
            &json!({
                "action": "unified_character",
                "constructionIr": {
                    "objectId": "wired_bot",
                    "description": "Two-part bot verifying full 6-engine tool parity",
                    "unit": "m",
                    "materials": { "steel": { "color": [0.6, 0.65, 0.7], "metallic": 0.8, "roughness": 0.3 } },
                    "components": [
                        {
                            "id": "chassis",
                            "role": "body",
                            "geometry": { "kind": "primitive", "primitive": "box", "dims": [0.5, 0.35, 0.7] },
                            "material": "steel",
                            "rigGroup": "chest"
                        },
                        {
                            "id": "sensor_head",
                            "role": "head",
                            "geometry": { "kind": "primitive", "primitive": "sphere", "dims": [0.22, 0.22, 0.22], "segments": 12 },
                            "placement": { "mode": "onTopOf", "target": "chassis", "gap": 0.02 },
                            "material": "steel",
                            "rigGroup": "head"
                        }
                    ]
                },
                "materialPath": "materials/automaton.material.json",
                "stylePack": "cel_bold",
                "ragdollEnabled": true,
                "bakeMaterials": true
            }),
        )
        .await;
        assert_eq!(out_wired["ok"], true, "out_wired: {out_wired:?}");
        let cond_parts: Vec<&str> = out_wired["conditionedParts"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(cond_parts.contains(&"chassis"), "expected generalized Hullyeah conditioning on chassis: {cond_parts:?}");
        assert_eq!(out_wired["stylePack"].as_str(), Some("cel_bold"));
        assert!(out_wired["bakedMaterialCount"].as_u64().unwrap_or(0) >= 1);
        assert!(out_wired["ragdollBodyCount"].as_u64().unwrap_or(0) >= 1);
        let wired_scene_id = out_wired["sceneId"].as_str().unwrap().to_string();

        // 6. Apply aetheria.universal-motion/v1 via both `universal_motion(action: "apply")` and `rig_studio(action: "unified_set_motion")`
        let um_doc = json!({
            "schema": "aetheria.universal-motion/v1",
            "schemaVersion": 1,
            "fps": 30,
            "duration": 1.5,
            "objects": [{ "id": "chest", "domain": "object", "kind": "body" }],
            "timeline": [
                {
                    "id": "t1",
                    "targetId": "chest",
                    "domain": "object",
                    "t": [0.0, 1.5],
                    "action": { "name": "rotate", "params": { "vec": [0.0, 0.0, 35.0] } }
                }
            ]
        });
        let applied_um = crate::tool::universal_motion_tool::execute_universal_motion(
            &ws,
            &json!({ "action": "apply", "sceneId": wired_scene_id, "doc": um_doc }),
        );
        assert_eq!(applied_um["success"], true, "universal_motion apply: {applied_um:?}");
        assert!(applied_um["bakedFrames"].as_u64().unwrap_or(0) > 0);

        let applied_rs = execute_rig_studio(
            &ws,
            &json!({ "action": "unified_set_motion", "sceneId": out_wired["sceneId"], "motionDoc": um_doc }),
        )
        .await;
        assert_eq!(applied_rs["ok"], true, "rig_studio unified_set_motion: {applied_rs:?}");
        assert!(applied_rs["motionFrames"].as_u64().unwrap_or(0) > 0);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}

fn extract_motion_doc_arg(args: &Value) -> Result<Option<(String, Option<f32>)>, String> {
    let Some(raw) = args.get("motionDoc") else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(None);
    }
    let val: Value = match raw {
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            serde_json::from_str(trimmed)
                .map_err(|e| format!("Invalid `motionDoc` JSON string: {e}"))?
        }
        Value::Object(_) => raw.clone(),
        _ => return Err("`motionDoc` must be a JSON object or JSON string".to_string()),
    };
    let migrated = motion::migrate_universal_motion_json(val)?;
    let dur = Some(migrated.duration);
    let normalized = serde_json::to_string(&migrated)
        .map_err(|e| format!("Failed to serialize normalized `motionDoc`: {e}"))?;
    Ok(Some((normalized, dur)))
}

fn execute_unified_set_motion_action(args: &Value) -> Value {
    let Some(scene_id) = forma_str_arg(args, "sceneId") else {
        return json!({ "ok": false, "error": "[CHECK] `unified_set_motion` requires `sceneId`" });
    };
    let (motion_json, doc_dur) = match extract_motion_doc_arg(args) {
        Ok(Some(v)) => v,
        Ok(None) => {
            return json!({ "ok": false, "error": "[CHECK] `unified_set_motion` requires `motionDoc`" });
        }
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let bake_dur = args
        .get("duration")
        .and_then(Value::as_f64)
        .map(|d| d as f32)
        .or(doc_dur)
        .unwrap_or(2.0)
        .max(0.1);
    match scene_core::scene_registry::with_unified_scene_mut(scene_id, |scene| {
        scene.set_motion_doc(&motion_json, bake_dur)
    }) {
        Ok(frames) => json!({
            "ok": true,
            "sceneId": scene_id,
            "durationSec": bake_dur,
            "motionFrames": frames,
            "output": format!("Applied Universal Motion doc to UnifiedScene '{}' ({} frames, {:.2}s).", scene_id, frames, bake_dur)
        }),
        Err(e) => json!({ "ok": false, "error": e }),
    }
}

fn execute_unified_character_action(workspace_dir: &str, args: &Value) -> Value {
    use crate::paths::gen_id;
    use crate::engine::demo_fixtures::build_canonical_humanoid_fixture;
    use crate::engine::unified_scene::{CharacterActionSequence, UnifiedScene};
    use scene_core::scene_registry::register_unified_scene;
    use crate::engine::universal_construction::grammar::validate_and_order_ir;
    use crate::engine::universal_construction::ConstructionIr;

    let object_id = forma_str_arg(args, "objectId")
        .or_else(|| forma_str_arg(args, "actor"))
        .unwrap_or("ai_character")
        .to_string();
    let owned_material_doc: Option<String> = if let Some(inline) = forma_str_arg(args, "materialDoc") {
        Some(inline.to_string())
    } else if let Some(rel_mat) = forma_str_arg(args, "materialPath") {
        let resolved = match resolve_isolated_path(workspace_dir, rel_mat) {
            Ok(p) => p,
            Err(e) => return json!({ "ok": false, "error": e }),
        };
        match std::fs::read_to_string(&resolved) {
            Ok(text) => Some(text),
            Err(e) => {
                return json!({
                    "ok": false,
                    "error": format!("Failed to read materialPath '{}': {e}", rel_mat)
                });
            }
        }
    } else {
        None
    };
    let material_doc = owned_material_doc.as_deref();
    let rig_script = forma_str_arg(args, "rigScript");
    let style_pack = forma_str_arg(args, "stylePack");
    let prompt = forma_str_arg(args, "prompt");
    let use_demo_fixture = args
        .get("useDemoFixture")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let bake_materials = args
        .get("bakeMaterials")
        .and_then(Value::as_bool)
        .unwrap_or(true);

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
        if let Err(e) = validate_and_order_ir(&ir) {
            return json!({
                "ok": false,
                "errorCode": "INVALID_CONSTRUCTION_IR",
                "error": e
            });
        }
        let built = if let Some(rs) = rig_script {
            UnifiedScene::from_universal_scene(&ir, Some(rs), material_doc, None, &[], false)
        } else {
            UnifiedScene::from_construction_ir_with_auto_rig_and_materials(&ir, material_doc)
        };
        match built {
            Ok(s) => {
                let seq = prompt.map(|p| UnifiedScene::parse_action_sequence_from_prompt(p, &s.object_id));
                (s, seq)
            }
            Err(e) => return json!({ "ok": false, "error": e }),
        }
    } else if use_demo_fixture {
        match build_canonical_humanoid_fixture(&object_id) {
            Ok(mut s) => {
                if let Some(rs) = rig_script {
                    if let Err(e) = s.set_rig_script(rs) {
                        return json!({ "ok": false, "error": e });
                    }
                }
                let seq = prompt.map(|p| UnifiedScene::parse_action_sequence_from_prompt(p, &s.object_id));
                (s, seq)
            }
            Err(e) => return json!({ "ok": false, "error": e }),
        }
    } else {
        return json!({
            "ok": false,
            "errorCode": "MISSING_CONSTRUCTION_IR",
            "error": "[CHECK] `unified_character` requires a valid `constructionIr` (silent hardcoded canonical humanoid fallback is disabled; pass `useDemoFixture: true` only for explicit demo/benchmark fixtures)."
        });
    };

    if let Some(doc) = material_doc {
        if args.get("constructionIr").is_none() && use_demo_fixture {
            if let Err(e) = scene.set_material_doc(doc) {
                return json!({ "ok": false, "error": e });
            }
        }
    }

    let applied_style_pack = if let Some(sp) = style_pack {
        let ws_root = Path::new(workspace_dir);
        let ws_opt = if !workspace_dir.trim().is_empty() && ws_root.is_dir() {
            Some(ws_root)
        } else {
            None
        };
        match scene.apply_style_pack(sp, ws_opt) {
            Ok(pack) => Some(pack.id),
            Err(e) => return json!({ "ok": false, "error": e }),
        }
    } else {
        None
    };

    let condition_all = args
        .get("conditionAll")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let condition_primary = args
        .get("conditionTorso")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let conditioned_parts: Vec<String> = if condition_all || condition_primary {
        match scene.condition_primary_parts_with_hullyeah(condition_all) {
            Ok(provs) => provs.into_iter().map(|p| p.entity_id).collect(),
            Err(e) => return json!({ "ok": false, "error": e }),
        }
    } else {
        Vec::new()
    };

    let motion_doc_opt = match extract_motion_doc_arg(args) {
        Ok(v) => v,
        Err(e) => return json!({ "ok": false, "error": e }),
    };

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

    let motion_frames = if let Some((motion_json, doc_dur)) = motion_doc_opt {
        let dur = args
            .get("duration")
            .and_then(Value::as_f64)
            .map(|d| d as f32)
            .or(doc_dur)
            .unwrap_or(2.0)
            .max(0.1);
        match scene.set_motion_doc(&motion_json, dur) {
            Ok(n) => n,
            Err(e) => return json!({ "ok": false, "error": e }),
        }
    } else if let Some(ref seq) = explicit_seq.or(planned_seq) {
        match scene.apply_character_action_sequence(seq) {
            Ok(n) => n,
            Err(e) => return json!({ "ok": false, "error": e }),
        }
    } else {
        0
    };

    let baked_material_count = if bake_materials {
        match scene.bake_materials() {
            Ok(n) => n,
            Err(e) => return json!({ "ok": false, "error": e }),
        }
    } else {
        0
    };

    let ragdoll_enabled = args
        .get("ragdollEnabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let ragdoll_body_count = if ragdoll_enabled {
        match scene.enable_jolt_ragdoll() {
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
    let skin_quality = scene.evaluate_skin_quality().unwrap_or_default();

    if let Some(lookdev_val) = args.get("lookdevFx") {
        if let Ok(npr) = serde_json::from_value::<render_gpu::schema::NprV3Settings>(lookdev_val.clone()) {
            scene.set_lookdev_settings(npr);
        }
    }
    if let Some(vis_val) = args.get("visemeTrack") {
        if let Ok(vis) = serde_json::from_value::<Vec<(f32, String, f32)>>(vis_val.clone()) {
            scene.set_viseme_track(vis);
        }
    }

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
        "conditionedParts": conditioned_parts,
        "stylePack": applied_style_pack,
        "durationSec": duration_sec,
        "motionFrames": motion_frames,
        "bakedMaterialCount": baked_material_count,
        "ragdollBodyCount": ragdoll_body_count,
        "groundState": ground_state,
        "footY": foot_y,
        "clothMaxDisplacement": cloth_max_displacement,
        "rigHygiene": rig_hygiene,
        "skinQuality": skin_quality,
        "exportedGlbPath": exported_path,
        "output": format!("Built unified 3D character '{}' (sceneId={}, {} parts, {} conditioned, {} baked PBR, ground={}).", obj_id_out, scene_id, entity_count, conditioned_parts.len(), baked_material_count, ground_state)
    })
}

fn execute_unified_render_video_action(workspace_dir: &str, args: &Value) -> Value {
    let Some(scene_id) = forma_str_arg(args, "sceneId") else {
        return json!({ "ok": false, "error": "[CHECK] `unified_render_video` requires `sceneId`" });
    };
    let output_path = forma_str_arg(args, "outputPath")
        .unwrap_or("output/unified_3d.mp4")
        .to_string();
    let audio_tracks: Vec<crate::tool::render::UnifiedAudioTrackInput> = args
        .get("audioTracks")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();

    let req = crate::tool::render::UnifiedRenderVideoRequest {
        scene_id: scene_id.to_string(),
        output_path,
        workspace_dir: Some(workspace_dir.to_string()),
        width: args.get("width").and_then(Value::as_u64).map(|v| v as u32),
        height: args.get("height").and_then(Value::as_u64).map(|v| v as u32),
        fps: args.get("fps").and_then(Value::as_u64).map(|v| v as u32),
        duration_s: args
            .get("duration")
            .or_else(|| args.get("durationS"))
            .and_then(Value::as_f64)
            .map(|v| v as f32),
        backend: forma_str_arg(args, "backend").map(str::to_string),
        path_traced: args
            .get("pathTraced")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        spp: args.get("spp").and_then(Value::as_u64).map(|v| v as u32),
        camera_orbit_deg: args
            .get("cameraOrbitDeg")
            .and_then(Value::as_f64)
            .unwrap_or(0.0) as f32,
        camera_end_orbit_deg: args
            .get("cameraEndOrbitDeg")
            .and_then(Value::as_f64)
            .map(|v| v as f32),
        camera_pitch_deg: args
            .get("cameraPitchDeg")
            .and_then(Value::as_f64)
            .map(|v| v as f32),
        camera_distance: args
            .get("cameraDistance")
            .and_then(Value::as_f64)
            .map(|v| v as f32),
        camera_pan: None,
        audio_tracks,
        sequencer: args
            .get("sequencer")
            .and_then(|v| serde_json::from_value(v.clone()).ok()),
        compositor: args
            .get("compositor")
            .and_then(|v| serde_json::from_value(v.clone()).ok()),
        lipsync_rms_track: args
            .get("lipsyncRmsTrack")
            .and_then(|v| serde_json::from_value(v.clone()).ok()),
    };

    match crate::tool::render::render_registered_scene_video_sync(req) {
        Ok(res) => json!({
            "ok": true,
            "data": res
        }),
        Err((_, err)) => json!({
            "ok": false,
            "error": err
        }),
    }
}
