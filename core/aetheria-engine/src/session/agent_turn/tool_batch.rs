//! Parallel Supervised Tool Batch Executor for Agent Turn
//! Handles JSON repair, doom-loop blocking, concurrent supervised `execute_tool_call`,
//! UI telemetry emission, and bounded tool result history updates.

use crate::paths::{gen_id, now_ms};
use crate::session::doom_loop::DoomLoopDetector;
use crate::session::message::emit_event;
use crate::session::tools::execute_tool_call;
use serde_json::{json, Value};

struct PreparedCall {
    call_id: String,
    display_name: String,
    fn_name: String,
    args_str: String,
    args_val: Value,
    extra_content: Option<Value>,
    syntax_error: Option<String>,
    policy_error: Option<String>,
    loop_warning: Option<String>,
    tool_start: u64,
}

pub(crate) struct ToolBatchOutcome {
    pub was_interrupted: bool,
    pub all_blocked: bool,
}

fn normalize_rel_target(workspace_dir: &str, raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let abs = crate::tool::resolve_isolated_path(workspace_dir, trimmed).ok()?;
    let ws = std::path::Path::new(workspace_dir);
    let rel = abs
        .strip_prefix(ws)
        .ok()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|| trimmed.trim_start_matches("./").replace('\\', "/"));
    let clean = rel
        .trim_start_matches("./")
        .trim_start_matches('/')
        .to_string();
    (!clean.is_empty()).then_some(clean)
}

fn collect_mutation_targets_for_batch(workspace_dir: &str, calls: &[PreparedCall]) -> Vec<String> {
    if workspace_dir.trim().is_empty() || !std::path::Path::new(workspace_dir).is_dir() {
        return Vec::new();
    }
    let mut targets = std::collections::BTreeSet::new();
    for pc in calls {
        if pc.syntax_error.is_some() || pc.policy_error.is_some() || pc.loop_warning.is_some() {
            continue;
        }
        match pc.fn_name.as_str() {
            "write" | "edit" => {
                if let Some(raw) = pc
                    .args_val
                    .get("filePath")
                    .or_else(|| pc.args_val.get("path"))
                    .or_else(|| pc.args_val.get("file"))
                    .or_else(|| pc.args_val.get("target"))
                    .and_then(Value::as_str)
                {
                    if let Some(rel) = normalize_rel_target(workspace_dir, raw) {
                        targets.insert(rel);
                    }
                }
            }
            "apply_patch" => {
                let patch = pc
                    .args_val
                    .get("patchText")
                    .or_else(|| pc.args_val.get("patch"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                for line in patch.lines() {
                    let t = line.trim();
                    for prefix in [
                        "*** Add File:",
                        "*** Update File:",
                        "*** Delete File:",
                        "*** Move to:",
                    ] {
                        if let Some(rest) = t.strip_prefix(prefix) {
                            if let Some(rel) = normalize_rel_target(workspace_dir, rest) {
                                targets.insert(rel);
                            }
                        }
                    }
                }
            }
            "mesh_process" => {
                if let Some(raw) = pc.args_val.get("outputPath").and_then(Value::as_str) {
                    if let Some(rel) = normalize_rel_target(workspace_dir, raw) {
                        targets.insert(rel);
                    }
                }
            }
            "film_scaffold" | "film_audio" | "universal_motion" | "physics_intent"
            | "rig_studio" => {
                for manifest in ["film.json", "index.html", "rig-film.json", "rig.json"] {
                    if std::path::Path::new(workspace_dir).join(manifest).is_file() {
                        targets.insert(manifest.to_string());
                    }
                }
            }
            "add_reference" => {
                targets.insert(crate::tool::reference_management::REFERENCE_INDEX_PATH.to_string());
            }
            _ => {}
        }
    }
    targets.into_iter().collect()
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_tool_batch(
    session_id: &str,
    workspace_dir: &str,
    assistant_msg_id: &str,
    tool_calls: Vec<Value>,
    tools_disabled: bool,
    active_profile: crate::tool::profiles::ToolProfile,
    model_supports_vision: bool,
    doom_loop_detector: &mut DoomLoopDetector,
    content_parts: &mut Vec<Value>,
    chat_messages: &mut Vec<Value>,
    mut tx: Option<&mut super::transaction::AiTurnTransaction>,
) -> ToolBatchOutcome {
    let ctx_snap = super::project_context::build_project_context(workspace_dir);
    let caps = crate::tool::capability::capability_catalog();
    let mut prepared_calls = Vec::with_capacity(tool_calls.len());
    for tc in tool_calls {
        let call_id = tc
            .get("id")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| gen_id("call"));
        let raw_fn_name = tc
            .pointer("/function/name")
            .and_then(|v| v.as_str())
            .unwrap_or("tool");
        let fn_name = crate::tool::json_repair::canonicalize_tool_name(raw_fn_name).to_string();
        let display_name = if raw_fn_name.trim().eq_ignore_ascii_case("subagent") {
            "subagent".to_string()
        } else {
            fn_name.clone()
        };
        let args_str = tc
            .pointer("/function/arguments")
            .and_then(|v| v.as_str())
            .unwrap_or("{}")
            .to_string();

        let (mut args_val, syntax_error) =
            match crate::tool::json_repair::parse_or_repair_tool_args(&args_str) {
                Ok(val) => (val, None),
                Err(err) => (json!({}), Some(err)),
            };

        let tool_start = now_ms();
        crate::paths::log_engine(
            "tool",
            &format!(
                "🔧 Executing tool '{}' with input: {}",
                display_name, args_str
            ),
        );

        let policy_error = if tools_disabled || syntax_error.is_some() {
            None
        } else if let Err(err) =
            crate::tool::profiles::check_tool_allowed_runtime(active_profile, &fn_name)
        {
            Some(err)
        } else if let Some(cap) = caps.iter().find(|c| c.name == fn_name) {
            crate::tool::capability::validate_tool_call_for_profile(
                cap,
                &args_val,
                &ctx_snap,
                active_profile,
            )
            .err()
            .map(|e| e.to_string())
        } else {
            None
        };

        if fn_name == "capture_film_preview" {
            if let Some(obj) = args_val.as_object_mut() {
                obj.entry("_visionAvailable".to_string())
                    .or_insert_with(|| json!(model_supports_vision));
                obj.entry("_evalTurnId".to_string())
                    .or_insert_with(|| json!(assistant_msg_id));
            }
        }

        let loop_warning = if tools_disabled || syntax_error.is_some() || policy_error.is_some() {
            None
        } else {
            let args_canonical =
                serde_json::to_string(&args_val).unwrap_or_else(|_| args_str.clone());
            doom_loop_detector.check_and_record(&fn_name, &args_canonical)
        };
        let extra_content = tc.get("extra_content").filter(|v| !v.is_null()).cloned();
        prepared_calls.push(PreparedCall {
            call_id,
            display_name,
            fn_name,
            args_str,
            args_val,
            extra_content,
            syntax_error,
            policy_error,
            loop_warning,
            tool_start,
        });
    }

    if let Some(ref mut turn_tx) = tx {
        let mut_targets = collect_mutation_targets_for_batch(workspace_dir, &prepared_calls);
        if !mut_targets.is_empty() {
            let target_refs: Vec<&str> = mut_targets.iter().map(String::as_str).collect();
            let _ = turn_tx.checkpoint("pre-tool-batch", &target_refs, Vec::new(), false);
        }
    }

    let futures_vec = prepared_calls.iter().map(|pc| async move {
        if tools_disabled {
            let msg = "Tools are disabled after the maximum agent steps";
            (json!({ "ok": false, "error": msg, "blocked": true }), true)
        } else if let Some(err_msg) = &pc.syntax_error {
            crate::paths::log_engine(
                "tool",
                &format!(
                    "⚠️ JSON argument syntax error for tool '{}': {}",
                    pc.fn_name, err_msg
                ),
            );
            (
                json!({ "ok": false, "error": err_msg, "blocked": true, "syntaxError": true }),
                true,
            )
        } else if let Some(err_msg) = &pc.policy_error {
            crate::paths::log_engine(
                "tool",
                &format!(
                    "🛑 Tool '{}' blocked by active profile: {}",
                    pc.fn_name, err_msg
                ),
            );
            (
                json!({ "ok": false, "error": err_msg, "blocked": true }),
                true,
            )
        } else if let Some(warning) = &pc.loop_warning {
            crate::paths::log_engine(
                "tool",
                &format!(
                    "🛑 Doom-loop blocked: tool '{}' repeated identically with args: {}",
                    pc.fn_name, pc.args_str
                ),
            );
            (json!({ "error": warning, "blocked": true }), true)
        } else {
            let out = execute_tool_call(
                session_id,
                assistant_msg_id,
                &pc.call_id,
                &pc.fn_name,
                &pc.args_val,
                workspace_dir,
            )
            .await;
            let failed = out.get("aborted").and_then(|v| v.as_bool()) == Some(true)
                || out.get("denied").and_then(|v| v.as_bool()) == Some(true)
                || out.get("type").and_then(|v| v.as_str()) == Some("aborted")
                || out.get("ok").and_then(|v| v.as_bool()) == Some(false)
                || out.get("error").is_some();
            (out, failed)
        }
    });

    let serialize_heavy_calls = prepared_calls
        .iter()
        .filter(|pc| match pc.fn_name.as_str() {
            "capture_film_preview"
            | "film_render"
            | "mesh_process"
            | "edit"
            | "write"
            | "apply_patch"
            | "multiedit" => true,
            // Allow concurrent background `task` launches; only serialize blocking sync subagents
            // (including `motion-designer`, which always runs synchronously).
            "task" | "subagent" => {
                let st = pc
                    .args_val
                    .get("subagent_type")
                    .or_else(|| pc.args_val.get("agent"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                st.eq_ignore_ascii_case("motion-designer")
                    || pc.args_val.get("background").and_then(Value::as_bool) == Some(false)
            }
            _ => false,
        })
        .count()
        > 1;

    let results = if serialize_heavy_calls {
        let mut seq_results = Vec::with_capacity(prepared_calls.len());
        for fut in futures_vec {
            seq_results.push(fut.await);
        }
        seq_results
    } else {
        futures_util::future::join_all(futures_vec).await
    };
    let mut was_interrupted =
        crate::session::coordinator::is_session_interrupted(session_id).is_some();
    let all_blocked = !results.is_empty()
        && results
            .iter()
            .all(|(out, _)| out.get("blocked").and_then(|v| v.as_bool()) == Some(true));

    let mut collected_vision_images: Vec<(String, Option<String>)> = Vec::new();
    for (pc, (mut tool_out, is_failed)) in prepared_calls.into_iter().zip(results.into_iter()) {
        let call_id = pc.call_id;
        let display_name = pc.display_name;
        let fn_name = pc.fn_name;
        let args_val = pc.args_val;
        let tool_start = pc.tool_start;
        if pc.loop_warning.is_none() && !tools_disabled {
            if let Some(intervention) = doom_loop_detector.record_outcome(
                &fn_name,
                &args_val,
                is_failed || pc.syntax_error.is_some(),
            ) {
                if let Some(obj) = tool_out.as_object_mut() {
                    obj.insert("harnessIntervention".to_string(), json!(intervention));
                }
            }
        }
        if tool_out.get("aborted").and_then(|v| v.as_bool()) == Some(true) {
            was_interrupted = true;
        }
        if !tools_disabled
            && pc.syntax_error.is_none()
            && pc.policy_error.is_none()
            && pc.loop_warning.is_none()
        {
            if let Some(ref mut turn_tx) = tx {
                let cap_meta = caps.iter().find(|c| c.name == fn_name);
                let norm = crate::tool::capability::normalize_tool_result(
                    &fn_name,
                    &call_id,
                    &tool_out,
                    turn_tx.last_internal_revision,
                );
                let mut op_paths: Vec<String> = norm.changed.into_iter().map(|c| c.path).collect();
                if op_paths.is_empty() {
                    if let Some(p) = args_val
                        .get("filePath")
                        .or_else(|| args_val.get("path"))
                        .and_then(Value::as_str)
                        .and_then(|raw| normalize_rel_target(workspace_dir, raw))
                    {
                        op_paths.push(p);
                    }
                }
                let reversible = cap_meta.map(|c| c.reversible).unwrap_or(false);
                turn_tx.record_operation(&fn_name, op_paths, !is_failed && norm.ok, reversible);
            }
        }
        super::vision::extract_tool_vision_images_labeled_with_notice(
            &mut tool_out,
            &mut collected_vision_images,
            model_supports_vision,
        );

        let tool_out_str =
            serde_json::to_string_pretty(&tool_out).unwrap_or_else(|_| "{}".to_string());
        let tool_end = now_ms();
        let tool_failed_event = is_failed;
        let tool_dur = tool_end.saturating_sub(tool_start);

        if is_failed {
            let err_msg = tool_out
                .get("error")
                .and_then(|v| v.as_str())
                .or_else(|| tool_out.get("message").and_then(|v| v.as_str()))
                .unwrap_or("Execution failed or blocked");
            let event_kind = if tool_failed_event {
                "session.next.tool.failed"
            } else {
                "session.next.tool.success"
            };
            crate::paths::log_engine(
                "tool",
                &format!(
                    "⚠️ Tool '{}' failed in {}ms: {}",
                    display_name, tool_dur, err_msg
                ),
            );
            emit_event(
                workspace_dir,
                event_kind,
                json!({
                    "sessionID": session_id,
                    "messageID": assistant_msg_id,
                    "id": call_id,
                    "name": display_name,
                    "content": [{ "type": "text", "text": tool_out_str }],
                    "error": { "message": err_msg }
                }),
            );
        } else {
            crate::paths::log_engine(
                "tool",
                &format!("✅ Tool '{}' completed in {}ms", display_name, tool_dur),
            );
            emit_event(
                workspace_dir,
                "session.next.tool.success",
                json!({
                    "sessionID": session_id,
                    "messageID": assistant_msg_id,
                    "id": call_id,
                    "name": display_name,
                    "content": [{ "type": "text", "text": tool_out_str }],
                    "structured": tool_out
                }),
            );
        }

        let mut tool_part = json!({
            "type": "tool",
            "id": call_id,
            "name": display_name,
            "state": {
                "status": if is_failed { "error" } else { "completed" },
                "input": args_val,
                "structured": tool_out,
                "content": [{ "type": "text", "text": tool_out_str }],
                "attachments": []
            },
            "time": { "created": tool_start, "completed": tool_end }
        });
        if let Some(extra) = pc.extra_content {
            tool_part["extra_content"] = extra;
        }
        content_parts.push(tool_part);

        let model_text = crate::tool::truncator::format_tool_result_for_model(&fn_name, &tool_out);
        let direction = crate::tool::truncator::preferred_direction_for_tool(&fn_name);
        let (bounded_tool_out_str, was_truncated, spill_rel) =
            crate::tool::truncator::bound_tool_output_with_spill(
                &fn_name,
                &model_text,
                Some(workspace_dir),
                Some(&call_id),
                direction,
            );
        if was_truncated {
            crate::paths::log_engine(
                "tool",
                &format!(
                    "✂️ Tool '{}' output bounded by harness{}",
                    fn_name,
                    spill_rel
                        .as_deref()
                        .map(|p| format!(" (spilled to {})", p))
                        .unwrap_or_default()
                ),
            );
        }

        chat_messages.push(json!({
            "role": "tool",
            "tool_call_id": call_id,
            "name": fn_name,
            "content": bounded_tool_out_str
        }));
    }

    super::vision::append_labeled_tool_vision_message(
        chat_messages,
        model_supports_vision,
        collected_vision_images,
    );

    ToolBatchOutcome {
        was_interrupted,
        all_blocked,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn tool_batch_attaches_image_url_for_vision_model_and_skips_for_text_only() {
        let dir = std::env::temp_dir().join(format!("aetheria_tb_g6_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let tiny_png = [0x89u8, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        std::fs::write(dir.join("ref_test.png"), tiny_png).unwrap();

        let tc = vec![json!({
            "id": "call_read_1",
            "function": {
                "name": "read",
                "arguments": "{\"filePath\":\"ref_test.png\"}"
            }
        })];

        let mut detector1 = DoomLoopDetector::default();
        let mut parts1 = Vec::new();
        let mut msgs_vision = Vec::new();
        execute_tool_batch(
            "ses_test_g6",
            &dir.to_string_lossy(),
            "msg_test_g6",
            tc.clone(),
            false,
            crate::tool::profiles::ToolProfile::General,
            true,
            &mut detector1,
            &mut parts1,
            &mut msgs_vision,
            None,
        )
        .await;

        assert_eq!(msgs_vision.len(), 2);
        assert_eq!(
            msgs_vision[0].get("role").and_then(|v| v.as_str()),
            Some("tool")
        );
        assert!(!msgs_vision[0]
            .get("content")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .contains("_vision_images"));
        assert_eq!(
            msgs_vision[1].get("role").and_then(|v| v.as_str()),
            Some("user")
        );
        let img_url = msgs_vision[1]
            .pointer("/content/1/image_url/url")
            .and_then(|v| v.as_str())
            .expect("image_url present for vision model");
        assert!(img_url.starts_with("data:image/png;base64,"));

        let mut detector2 = DoomLoopDetector::default();
        let mut parts2 = Vec::new();
        let mut msgs_text_only = Vec::new();
        execute_tool_batch(
            "ses_test_g6_txt",
            &dir.to_string_lossy(),
            "msg_test_g6_txt",
            tc,
            false,
            crate::tool::profiles::ToolProfile::General,
            false,
            &mut detector2,
            &mut parts2,
            &mut msgs_text_only,
            None,
        )
        .await;

        assert_eq!(msgs_text_only.len(), 1);
        assert_eq!(
            msgs_text_only[0].get("role").and_then(|v| v.as_str()),
            Some("tool")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn tool_batch_validates_contracts_and_checkpoints_turn_transaction_for_undo() {
        let dir =
            std::env::temp_dir().join(format!("aetheria_tb_tx_val_{}", crate::paths::gen_id("tb")));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let target = dir.join("src/Scene.html");
        std::fs::write(&target, "<html><body>Original</body></html>").unwrap();
        let ws = dir.to_string_lossy().to_string();

        // 1. Contract validation rejects missing required parameter before tool execution
        let bad_tc = vec![json!({
            "id": "call_bad_write",
            "function": {
                "name": "write",
                "arguments": "{\"filePath\":\"src/Scene.html\"}"
            }
        })];
        let mut det = DoomLoopDetector::default();
        let mut parts = Vec::new();
        let mut msgs = Vec::new();
        let bad_out = execute_tool_batch(
            "ses_tx_val",
            &ws,
            "msg_tx_val",
            bad_tc,
            false,
            crate::tool::profiles::ToolProfile::General,
            false,
            &mut det,
            &mut parts,
            &mut msgs,
            None,
        )
        .await;
        assert!(bad_out.all_blocked);
        assert!(parts[0]["state"]["structured"]["error"]
            .as_str()
            .unwrap_or("")
            .contains("MissingParam"));

        // 2. Valid mutating tool inside AiTurnTransaction creates checkpoint & supports 1-turn tx_undo
        let mut tx = crate::session::agent_turn::transaction::AiTurnTransaction::begin(
            &ws,
            "turn_tb_1",
            "Update Scene",
        )
        .unwrap();
        let write_tc = vec![json!({
            "id": "call_good_write",
            "function": {
                "name": "write",
                "arguments": "{\"filePath\":\"src/Scene.html\",\"content\":\"<html><body>Updated</body></html>\"}"
            }
        })];
        execute_tool_batch(
            "ses_tx_val",
            &ws,
            "msg_tx_val2",
            write_tc,
            false,
            crate::tool::profiles::ToolProfile::General,
            false,
            &mut det,
            &mut parts,
            &mut msgs,
            Some(&mut tx),
        )
        .await;
        let rep = tx.commit();
        assert!(rep.committed);
        assert!(std::fs::read_to_string(&target)
            .unwrap()
            .contains("Updated"));

        let undone = crate::session::agent_turn::transaction::undo_last_turn(&ws).unwrap();
        assert_eq!(undone.turn_id, "turn_tb_1");
        assert!(std::fs::read_to_string(&target)
            .unwrap()
            .contains("Original"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
