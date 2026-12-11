//! Session-history conversion into OpenAI-compatible chat messages.
use serde_json::{json, Value};

use super::failures::{
    build_historical_turn_warning, collect_unresolved_failures_with_buckets,
    extract_subagent_session_id, normalize_tool_failure_buckets, partner_resolved_buckets,
};

/// Converts session history into formatted OpenAI-compatible chat messages (default vision enabled).
pub fn build_chat_messages(effective_history: &[Value], sys_prompt: &str) -> Vec<Value> {
    build_chat_messages_with_options(effective_history, sys_prompt, true)
}

/// Converts session history into formatted OpenAI-compatible chat messages, respecting
/// `model_supports_vision` and preserving multi-step causal ordering and `extra_content`.
pub fn build_chat_messages_with_options(
    effective_history: &[Value],
    sys_prompt: &str,
    model_supports_vision: bool,
) -> Vec<Value> {
    let mut chat_messages = vec![json!({ "role": "system", "content": sys_prompt })];
    let compact_start_idx = effective_history
        .iter()
        .rposition(|m| {
            m.get("compactedSummary").and_then(|v| v.as_bool()) == Some(true)
                || m.get("compacted").and_then(|v| v.as_bool()) == Some(true)
        })
        .unwrap_or(0);
    let active_history = &effective_history[compact_start_idx..];

    // Pre-scan clean assistant turns so buckets resolved in a later turn j > i
    // do not keep carrying stale `[UNRESOLVED TOOL ERRORS IN TURN]` warnings on turn i.
    let mut latest_resolved_turn_by_bucket: std::collections::HashMap<(String, String), usize> =
        std::collections::HashMap::new();
    let mut cross_turn_failed_subagent_buckets: std::collections::HashMap<
        String,
        Vec<(String, String)>,
    > = std::collections::HashMap::new();
    for (idx, m) in active_history.iter().enumerate() {
        if m.get("type").and_then(|v| v.as_str()) != Some("assistant") {
            continue;
        }
        if m.get("error").is_some()
            || m.get("finish").and_then(|v| v.as_str()) == Some("interrupted")
        {
            continue;
        }
        if let Some(parts) = m.get("content").and_then(|v| v.as_array()) {
            let unresolved_in_turn: std::collections::HashSet<(String, String)> =
                collect_unresolved_failures_with_buckets(parts)
                    .into_iter()
                    .map(|(b, _)| b)
                    .collect();
            for p in parts {
                if p.get("type").and_then(Value::as_str) != Some("tool") {
                    continue;
                }
                if p.pointer("/state/structured/syntaxError")
                    .and_then(Value::as_bool)
                    == Some(true)
                {
                    continue;
                }
                let name = p.get("name").and_then(Value::as_str).unwrap_or("");
                let lower = name.trim().to_ascii_lowercase();
                let input = p.pointer("/state/input").unwrap_or(&Value::Null);
                let sub_sid = extract_subagent_session_id(&lower, p, input);
                let buckets = normalize_tool_failure_buckets(name, input);
                let status = p
                    .pointer("/state/status")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let structured_failed =
                    p.pointer("/state/structured/ok").and_then(Value::as_bool) == Some(false);
                if status == "error" || (status == "completed" && structured_failed) {
                    if let Some(sid) = sub_sid {
                        cross_turn_failed_subagent_buckets
                            .entry(sid)
                            .or_default()
                            .extend(buckets);
                    }
                    continue;
                }
                if status != "completed" {
                    continue;
                }
                if let Some(ref sid) = sub_sid {
                    if let Some(prev_buckets) = cross_turn_failed_subagent_buckets.remove(sid) {
                        for prev in prev_buckets {
                            latest_resolved_turn_by_bucket.insert(prev, idx);
                        }
                    }
                }
                for bucket in buckets {
                    if !unresolved_in_turn.contains(&bucket) {
                        for partner in partner_resolved_buckets(&lower, &bucket) {
                            latest_resolved_turn_by_bucket.insert(partner, idx);
                        }
                        latest_resolved_turn_by_bucket.insert(bucket, idx);
                    }
                }
            }
        }
    }

    const HISTORICAL_TEXT_ATTACHMENT_CAP: usize = 60_000;
    const HISTORICAL_TOOL_OUTPUT_CAP: usize = 50_000;
    for (turn_idx, m) in active_history.iter().enumerate() {
        let mtype = m.get("type").and_then(|v| v.as_str()).unwrap_or("");
        if mtype == "synthetic" {
            let txt = m.get("text").and_then(|v| v.as_str()).unwrap_or("");
            if !txt.is_empty() {
                chat_messages.push(json!({ "role": "user", "content": txt }));
            }
        } else if mtype == "user" {
            let txt = m.get("text").and_then(|v| v.as_str()).unwrap_or("");
            let mut enriched_txt = txt.to_string();
            let mut img_urls: Vec<String> = Vec::new();
            let mut omitted_img_count = 0usize;
            let text_att_cap = HISTORICAL_TEXT_ATTACHMENT_CAP;
            if let Some(arr) = m.get("files").and_then(|v| v.as_array()) {
                for f in arr {
                    let fname = f
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("attached_file");
                    let uri = f
                        .get("uri")
                        .or_else(|| f.get("url"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let mime = f.get("mime").and_then(|v| v.as_str()).unwrap_or("");
                    if uri.starts_with("data:image/") && !uri.starts_with("data:image/svg") {
                        if model_supports_vision {
                            img_urls.push(uri.to_string());
                        } else {
                            omitted_img_count += 1;
                        }
                    } else if crate::session::agent_turn::vision::is_text_or_code_attachment(fname, uri, mime) {
                        if let Some(decoded) = crate::session::agent_turn::vision::decode_data_uri_text(uri) {
                            let snippet: String = decoded.chars().take(text_att_cap).collect();
                            enriched_txt.push_str(&format!(
                                "\n\n[Attached File: '{}']:\n```\n{}\n```",
                                fname, snippet
                            ));
                        }
                    }
                }
            }
            if omitted_img_count > 0 {
                enriched_txt.push_str(&format!(
                    "\n\n[{} historical image attachment(s) omitted for text-only model]",
                    omitted_img_count
                ));
            }
            if img_urls.is_empty() {
                chat_messages.push(json!({ "role": "user", "content": enriched_txt }));
            } else {
                let mut parts = vec![json!({ "type": "text", "text": enriched_txt })];
                for u in img_urls {
                    parts.push(json!({ "type": "image_url", "image_url": { "url": u } }));
                }
                chat_messages.push(json!({ "role": "user", "content": parts }));
            }
        } else if mtype == "assistant" {
            let parts = m.get("content").and_then(|v| v.as_array());

            // Preserve multi-step causal boundaries: walk `parts` in order so intervening text
            // between tool batches emits separate (assistant -> tool -> assistant) steps instead
            // of collapsing every step into one synthetic parallel batch. Keep outputs/args stable
            // across turns so provider KV prompt-cache prefixes never invalidate.
            let mut pending_text = String::new();
            let mut pending_reasoning = String::new();
            let mut pending_reasoning_field: Option<String> = None;
            let mut pending_tool_calls: Vec<Value> = Vec::new();
            let mut pending_tool_results: Vec<Value> = Vec::new();
            let mut emitted_any_step = false;

            let flush_tool_step = |msgs: &mut Vec<Value>,
                                   pre_text: &mut String,
                                   pre_reasoning: &mut String,
                                   pre_reasoning_field: &mut Option<String>,
                                   tcs: &mut Vec<Value>,
                                   trs: &mut Vec<Value>,
                                   emitted: &mut bool| {
                if tcs.is_empty() {
                    return;
                }
                let content_val = if pre_text.trim().is_empty() {
                    Value::Null
                } else {
                    Value::String(std::mem::take(pre_text))
                };
                pre_text.clear();
                let mut step_msg = json!({
                    "role": "assistant",
                    "content": content_val,
                    "tool_calls": std::mem::take(tcs)
                });
                let r_txt = std::mem::take(pre_reasoning);
                let r_field = pre_reasoning_field.take();
                if !r_txt.trim().is_empty() {
                    let field = r_field.as_deref().unwrap_or("reasoning_content");
                    step_msg[field] = Value::String(r_txt);
                }
                msgs.push(step_msg);
                for tr in trs.drain(..) {
                    msgs.push(tr);
                }
                *emitted = true;
            };

            if let Some(arr) = parts {
                for p in arr {
                    let ptype = p.get("type").and_then(|t| t.as_str()).unwrap_or("");
                    if ptype == "reasoning" {
                        if !pending_tool_calls.is_empty() {
                            flush_tool_step(
                                &mut chat_messages,
                                &mut pending_text,
                                &mut pending_reasoning,
                                &mut pending_reasoning_field,
                                &mut pending_tool_calls,
                                &mut pending_tool_results,
                                &mut emitted_any_step,
                            );
                        }
                        if pending_reasoning_field.is_none() {
                            if let Some(f) = p.get("reasoningField").and_then(Value::as_str) {
                                if !f.trim().is_empty() {
                                    pending_reasoning_field = Some(f.to_string());
                                }
                            }
                        }
                        if let Some(r) = p.get("text").and_then(Value::as_str) {
                            pending_reasoning.push_str(r);
                        }
                    } else if ptype == "text" {
                        if !pending_tool_calls.is_empty() {
                            flush_tool_step(
                                &mut chat_messages,
                                &mut pending_text,
                                &mut pending_reasoning,
                                &mut pending_reasoning_field,
                                &mut pending_tool_calls,
                                &mut pending_tool_results,
                                &mut emitted_any_step,
                            );
                        }
                        if let Some(t) = p.get("text").and_then(|s| s.as_str()) {
                            pending_text.push_str(t);
                        }
                    } else if ptype == "tool" {
                        let cid = p.get("id").and_then(|v| v.as_str()).unwrap_or("call_0");
                        let fn_name = p.get("name").and_then(|v| v.as_str()).unwrap_or("tool");
                        let input_val = p
                            .pointer("/state/input")
                            .cloned()
                            .unwrap_or_else(|| json!({}));
                        let out_str_raw = p
                            .pointer("/state/structured")
                            .map(|v| {
                                crate::tool::truncator::format_tool_result_for_model(fn_name, v)
                            })
                            .filter(|s| !s.is_empty())
                            .or_else(|| {
                                p.pointer("/state/content/0/text")
                                    .and_then(|v| v.as_str())
                                    .map(|s| s.to_string())
                            })
                            .unwrap_or_else(|| "{}".to_string());
                        let out_str: String = if out_str_raw.len() > HISTORICAL_TOOL_OUTPUT_CAP {
                            let mut truncated: String = out_str_raw
                                .chars()
                                .take(HISTORICAL_TOOL_OUTPUT_CAP)
                                .collect();
                            truncated.push_str("...[truncated historical output]");
                            truncated
                        } else {
                            out_str_raw
                        };

                        let args_raw =
                            serde_json::to_string(&input_val).unwrap_or_else(|_| "{}".to_string());
                        let mut tc_obj = json!({
                            "id": cid,
                            "type": "function",
                            "function": {
                                "name": fn_name,
                                "arguments": args_raw
                            }
                        });
                        if let Some(extra) = p.get("extra_content").filter(|v| !v.is_null()) {
                            tc_obj["extra_content"] = extra.clone();
                        }
                        pending_tool_calls.push(tc_obj);

                        pending_tool_results.push(json!({
                            "role": "tool",
                            "tool_call_id": cid,
                            "name": fn_name,
                            "content": out_str
                        }));
                    }
                }
            }

            if !pending_tool_calls.is_empty() {
                flush_tool_step(
                    &mut chat_messages,
                    &mut pending_text,
                    &mut pending_reasoning,
                    &mut pending_reasoning_field,
                    &mut pending_tool_calls,
                    &mut pending_tool_results,
                    &mut emitted_any_step,
                );
            }

            let mut clean_txt = pending_text;
            if clean_txt.starts_with("[Tools executed in this past turn:") {
                if let Some(pos) = clean_txt.find("]\n") {
                    clean_txt = clean_txt[pos + 2..].to_string();
                } else if let Some(pos) = clean_txt.find(']') {
                    clean_txt = clean_txt[pos + 1..].trim_start().to_string();
                }
            }

            let unresolved_errors: Vec<String> = parts
                .map(|arr| {
                    collect_unresolved_failures_with_buckets(arr)
                        .into_iter()
                        .filter(|(bucket, _)| {
                            latest_resolved_turn_by_bucket
                                .get(bucket)
                                .copied()
                                .map(|resolved_idx| resolved_idx <= turn_idx)
                                .unwrap_or(true)
                        })
                        .map(|(_, desc)| desc)
                        .collect()
                })
                .unwrap_or_default();
            if let Some(turn_warning) = build_historical_turn_warning(m, &unresolved_errors) {
                if clean_txt.is_empty() {
                    clean_txt = turn_warning;
                } else {
                    clean_txt.push_str("\n\n");
                    clean_txt.push_str(&turn_warning);
                }
            }

            if !clean_txt.is_empty() || !emitted_any_step {
                if !clean_txt.is_empty() || !pending_reasoning.trim().is_empty() {
                    let mut final_msg = json!({ "role": "assistant", "content": clean_txt });
                    if !pending_reasoning.trim().is_empty() {
                        let field = pending_reasoning_field
                            .as_deref()
                            .unwrap_or("reasoning_content");
                        final_msg[field] = Value::String(pending_reasoning);
                    }
                    chat_messages.push(final_msg);
                }
            }
        }
    }

    chat_messages
}
