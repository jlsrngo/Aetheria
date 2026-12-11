//! Provider/model capability detection for vision and reasoning support.
use serde_json::Value;

pub(crate) fn find_model_config<'a>(
    cfg: &'a Value,
    provider_id: &str,
    model_id: &str,
) -> Option<&'a Value> {
    if !provider_id.is_empty() {
        if let Some(m) = cfg
            .pointer("/provider")
            .and_then(|p| p.get(provider_id))
            .and_then(|p| p.get("models"))
            .and_then(|ms| ms.get(model_id))
        {
            return Some(m);
        }
    }
    cfg.pointer("/provider")
        .and_then(|p| p.as_object())
        .and_then(|providers| {
            providers
                .values()
                .find_map(|p| p.get("models").and_then(|ms| ms.get(model_id)))
        })
}

pub(crate) fn model_supports_vision_from_config(
    cfg: Option<&Value>,
    provider_id: &str,
    model_id: &str,
) -> bool {
    if let Some(model_cfg) = cfg.and_then(|c| find_model_config(c, provider_id, model_id)) {
        if let Some(v) = model_cfg
            .get("vision")
            .or_else(|| model_cfg.pointer("/capabilities/vision"))
            .or_else(|| model_cfg.pointer("/capabilities/image"))
            .and_then(|v| v.as_bool())
        {
            return v;
        }
        if let Some(inputs) = model_cfg
            .pointer("/modalities/input")
            .or_else(|| model_cfg.get("input"))
            .and_then(|v| v.as_array())
        {
            return inputs
                .iter()
                .filter_map(|v| v.as_str())
                .any(|m| m.eq_ignore_ascii_case("image"));
        }
    }

    let lower = model_id.trim().to_ascii_lowercase();
    let has_openai_reasoning_vision = ["o1", "o3", "o4"].iter().any(|prefix| {
        lower == *prefix
            || lower.starts_with(&format!("{prefix}-"))
            || lower.contains(&format!("/{prefix}-"))
            || lower.ends_with(&format!("/{prefix}"))
    });

    let is_kiro_auto = lower == "kiro/auto"
        || ((provider_id.eq_ignore_ascii_case("kiro")
            || provider_id.eq_ignore_ascii_case("local-cli"))
            && lower == "auto");

    is_kiro_auto
        || lower.contains("vl")
        || lower.contains("vision")
        || lower.contains("gemini")
        || lower.contains("claude")
        || lower.contains("gpt-4")
        || lower.contains("gpt-5")
        || lower.contains("4o")
        || lower.contains("glm-4v")
        || lower.contains("glm-4.5v")
        || lower.contains("glm-4.6v")
        || lower.contains("glm-5v")
        || lower.contains("kimi")
        || lower.contains("pixtral")
        || lower.contains("llava")
        || lower.contains("qvq")
        || lower.contains("minicpm-v")
        || has_openai_reasoning_vision
}

pub(crate) fn local_bridge_supports_reasoning_effort(
    provider_id: &str,
    model_id: &str,
) -> Option<bool> {
    let p = provider_id.trim().to_ascii_lowercase();
    let m = model_id.trim().to_ascii_lowercase();
    let uses_bridge = matches!(
        p.as_str(),
        "local-cli" | "antigravity" | "antigravity-local" | "kiro" | "opencode"
    );
    if !uses_bridge && !m.starts_with("kiro/") && !m.starts_with("opencode/") {
        return None;
    }
    if m.starts_with("kiro/")
        || m.starts_with("opencode/")
        || m == "big-pickle"
        || m.ends_with("-free")
    {
        return Some(false);
    }
    if m.starts_with("gemini-") {
        return Some(true);
    }
    if m.starts_with("claude-") {
        // Antigravity/Claude OAuth bridge uses fixed model variants and ignores OpenAI reasoning_effort.
        return Some(false);
    }
    let is_openai_reasoning = m.starts_with("gpt-5")
        || m.starts_with("o1")
        || m.starts_with("o3")
        || m.starts_with("o4")
        || m.contains("codex");
    Some(is_openai_reasoning)
}

/// Checks whether a provider/model advertises configurable reasoning effort in config or bridge routing.
pub(crate) fn model_supports_reasoning_from_config(
    cfg: Option<&Value>,
    provider_id: &str,
    model_id: &str,
) -> bool {
    let explicit = cfg
        .and_then(|c| find_model_config(c, provider_id, model_id))
        .and_then(|m| {
            m.get("reasoning")
                .or_else(|| m.pointer("/capabilities/reasoning"))
                .and_then(Value::as_bool)
        });
    if explicit == Some(false) {
        return false;
    }
    if let Some(bridge_supported) = local_bridge_supports_reasoning_effort(provider_id, model_id) {
        return bridge_supported;
    }
    if let Some(v) = explicit {
        return v;
    }
    let lower = model_id.trim().to_ascii_lowercase();
    [
        "o1",
        "o3",
        "o4",
        "gpt-5",
        "gemini-2.5",
        "gemini-3",
        "deepseek-r",
    ]
    .iter()
    .any(|prefix| lower.contains(prefix))
}

/// Resolves the effective `reasoning_effort` for a turn, preferring an explicit
/// session `model.variant` (e.g. `9router/ComboMaut` with `variant: "high"`) and
/// falling back to global `/agent/default/reasoning` or `/reasoning_effort`.
pub(crate) fn resolve_session_reasoning_effort(
    session_id: &str,
    cfg: &Value,
    provider_id: &str,
    model_id: &str,
) -> Option<String> {
    let explicitly_disabled = find_model_config(cfg, provider_id, model_id).and_then(|m| {
        m.get("reasoning")
            .or_else(|| m.pointer("/capabilities/reasoning"))
            .and_then(Value::as_bool)
    }) == Some(false)
        || local_bridge_supports_reasoning_effort(provider_id, model_id) == Some(false);
    if explicitly_disabled {
        return None;
    }

    let session_variant = crate::session::session::with_store(|s| {
        s.sessions
            .get(session_id)
            .and_then(|sess| sess.pointer("/model/variant"))
            .and_then(Value::as_str)
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("default"))
    });
    if let Some(variant) = session_variant {
        return Some(variant);
    }

    let cfg_effort = cfg
        .pointer("/agent/default/reasoning")
        .or_else(|| cfg.pointer("/reasoning_effort"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)?;
    if model_supports_reasoning_from_config(Some(cfg), provider_id, model_id) {
        Some(cfg_effort)
    } else {
        None
    }
}
