//! Unresolved tool-failure collection and historical turn warnings.
use serde_json::Value;

pub(crate) fn normalize_tool_failure_buckets(name: &str, input: &Value) -> Vec<(String, String)> {
    let lower = name.trim().to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "edit" | "write" | "apply_patch" | "film_audio" | "codemode" | "rig_studio"
    ) {
        return crate::session::doom_loop::extract_tool_target_keys(&lower, input)
            .into_iter()
            .map(|target| ("mutate".to_string(), target))
            .collect();
    }
    if matches!(lower.as_str(), "render_video" | "universal_motion") {
        return vec![(lower, String::new())];
    }
    if lower == "lsp" {
        return crate::session::doom_loop::extract_tool_target_keys("lsp", input)
            .into_iter()
            .map(|target| ("lsp".to_string(), target))
            .collect();
    }
    if lower == "bash" {
        let cmd_key: String = input
            .get("command")
            .and_then(Value::as_str)
            .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
            .unwrap_or_default()
            .chars()
            .take(64)
            .collect();
        return vec![("bash".to_string(), cmd_key)];
    }
    if matches!(lower.as_str(), "task" | "subagent") {
        return crate::session::doom_loop::extract_tool_target_keys(&lower, input)
            .into_iter()
            .map(|target| ("subagent".to_string(), target))
            .collect();
    }
    Vec::new()
}

pub(crate) fn partner_resolved_buckets(
    tool_lower: &str,
    bucket: &(String, String),
) -> Vec<(String, String)> {
    let mut extras = Vec::new();
    if bucket.0 == "mutate" {
        if matches!(tool_lower, "write" | "edit" | "apply_patch")
            && (bucket.1 == "index.html" || bucket.1.ends_with("/index.html"))
        {
            extras.push(("mutate".to_string(), "__workspace__".to_string()));
        } else if matches!(tool_lower, "film_audio" | "codemode" | "rig_studio")
            && bucket.1 == "__workspace__"
        {
            extras.push(("mutate".to_string(), "index.html".to_string()));
        }
    }
    extras
}

pub(crate) fn extract_subagent_session_id(
    lower_name: &str,
    p: &Value,
    input: &Value,
) -> Option<String> {
    if lower_name != "task" && lower_name != "subagent" {
        return None;
    }
    p.pointer("/state/structured/sessionID")
        .or_else(|| p.pointer("/state/structured/session_id"))
        .or_else(|| p.pointer("/state/structured/sessionId"))
        .or_else(|| input.get("sessionID"))
        .or_else(|| input.get("session_id"))
        .or_else(|| input.get("sessionId"))
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
}

pub(crate) fn collect_unresolved_failures_with_buckets(
    parts: &[Value],
) -> Vec<((String, String), String)> {
    let mut order: Vec<(String, String)> = Vec::new();
    let mut latest: std::collections::HashMap<(String, String), Option<String>> =
        std::collections::HashMap::new();
    let mut failed_subagent_buckets: std::collections::HashMap<String, Vec<(String, String)>> =
        std::collections::HashMap::new();

    for p in parts {
        if p.get("type").and_then(Value::as_str) != Some("tool") {
            continue;
        }
        if p.pointer("/state/structured/syntaxError")
            .and_then(Value::as_bool)
            == Some(true)
            || p.pointer("/state/structured/blocked")
                .and_then(Value::as_bool)
                == Some(true)
        {
            continue;
        }
        let name = p.get("name").and_then(Value::as_str).unwrap_or("");
        let lower = name.trim().to_ascii_lowercase();
        let input = p.pointer("/state/input").unwrap_or(&Value::Null);
        let buckets = normalize_tool_failure_buckets(name, input);
        let sub_sid = extract_subagent_session_id(&lower, p, input);
        if buckets.is_empty() && sub_sid.is_none() {
            continue;
        }
        let status = p
            .pointer("/state/status")
            .and_then(Value::as_str)
            .unwrap_or("");
        let structured_failed =
            p.pointer("/state/structured/ok").and_then(Value::as_bool) == Some(false);
        let is_completed_ok = status == "completed" && !structured_failed;
        let is_failed = status == "error" || (status == "completed" && structured_failed);

        if is_completed_ok {
            if let Some(ref sid) = sub_sid {
                if let Some(prev_buckets) = failed_subagent_buckets.remove(sid) {
                    for prev in prev_buckets {
                        latest.insert(prev, None);
                    }
                }
            }
        }

        for bucket in buckets {
            if !latest.contains_key(&bucket) {
                order.push(bucket.clone());
            }
            if is_completed_ok {
                for partner in partner_resolved_buckets(&lower, &bucket) {
                    latest.insert(partner, None);
                }
                latest.insert(bucket, None);
            } else if is_failed {
                if let Some(ref sid) = sub_sid {
                    failed_subagent_buckets
                        .entry(sid.clone())
                        .or_default()
                        .push(bucket.clone());
                }
                let err_raw = p
                    .pointer("/state/structured/error")
                    .or_else(|| p.pointer("/state/error/message"))
                    .or_else(|| p.pointer("/state/structured/message"))
                    .and_then(Value::as_str)
                    .unwrap_or("tool error");
                let snippet: String = err_raw.trim().chars().take(120).collect();
                let desc = if bucket.1.is_empty() {
                    format!("{}: {}", name, snippet)
                } else {
                    format!("{}({}): {}", name, bucket.1, snippet)
                };
                latest.insert(bucket, Some(desc));
            }
        }
    }

    order
        .into_iter()
        .filter_map(|k| latest.remove(&k).flatten().map(|desc| (k, desc)))
        .collect()
}

pub(crate) fn collect_unresolved_mutating_or_verify_failures(parts: &[Value]) -> Vec<String> {
    collect_unresolved_failures_with_buckets(parts)
        .into_iter()
        .map(|(_, desc)| desc)
        .collect()
}

/// Shared fact-based completion blocker check for unresolved tool errors.
pub(crate) fn collect_turn_completion_blockers(
    parts: &[Value],
    _workspace_dir: &str,
) -> Vec<String> {
    collect_unresolved_mutating_or_verify_failures(parts)
}

pub(crate) fn build_historical_turn_warning(msg: &Value, unresolved: &[String]) -> Option<String> {
    let mut notes = Vec::new();

    if let Some(err) = msg.get("error") {
        let err_type = err
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("provider.error");
        let err_msg = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("unknown turn error");
        let snippet: String = err_msg.trim().chars().take(180).collect();
        notes.push(format!(
            "[FAILED TURN ({}: {}): this turn aborted with an error; do NOT treat its text claims or partial plans as completed work.]",
            err_type, snippet
        ));
    } else if msg.get("finish").and_then(Value::as_str) == Some("interrupted") {
        notes.push(
            "[INTERRUPTED TURN: the previous turn stopped before completion; verify workspace files before continuing.]"
                .to_string(),
        );
    }

    if !unresolved.is_empty() {
        notes.push(format!(
            "[UNRESOLVED TOOL ERRORS IN TURN: {} — do NOT assume these edits or verifications succeeded.]",
            unresolved.join("; ")
        ));
    }

    if notes.is_empty() {
        None
    } else {
        Some(notes.join("\n"))
    }
}
