//! Forma-Pipe / Forma-Compact / Forma transaction, inspect, and export actions.
use crate::tool::path_guard::{resolve_isolated_path, resolve_writable_isolated_path};
use serde_json::{json, Value};
use std::path::Path;

use super::args::{forma_str_arg, forma_write_workspace_file};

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

pub(crate) fn execute_forma_studio_action(
    workspace_dir: &str,
    action: &str,
    args: &Value,
) -> Value {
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
