use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderItem {
    pub id: String,
    pub name: String,
    pub provider_type: String,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub models: Vec<String>,
    pub active: bool,
    pub priority: u64,
    pub is_cli: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CliQuotaWindow {
    pub label: String,
    pub remaining: f64,
    pub exhausted: bool,
    pub used: f64,
    pub total: f64,
    pub remaining_value: f64,
    pub unit: String,
    pub unlimited: bool,
    pub reset_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CliSourceItem {
    pub id: String,
    pub display_name: String,
    pub vendor: String,
    pub login_command: String,
    pub docs_url: String,
    pub version: String,
    pub models: Vec<String>,
    pub default_model: String,
    pub connected: bool,
    pub active: bool,
    pub expired: bool,
    pub account_email: String,
    pub quota_summary: String,
    pub plan: String,
    pub quota_message: String,
    pub expires_at: Option<u64>,
    pub has_refresh_token: bool,
    pub quota_windows: Vec<CliQuotaWindow>,
}

pub fn provider_presets() -> &'static [(&'static str, &'static str, &'static str)] {
    &[
        ("openai", "OpenAI", "https://api.openai.com/v1"),
        ("anthropic", "Anthropic", "https://api.anthropic.com/v1"),
        (
            "google",
            "Google Gemini",
            "https://generativelanguage.googleapis.com/v1beta/openai",
        ),
        ("groq", "Groq", "https://api.groq.com/openai/v1"),
        ("openrouter", "OpenRouter", "https://openrouter.ai/api/v1"),
        ("ollama", "Ollama Local", "http://127.0.0.1:11434/v1"),
        ("custom", "Custom OpenAI-Compatible", ""),
    ]
}

pub fn cli_catalog_descriptors()
-> &'static [(&'static str, &'static str, &'static str, &'static str, &'static str)] {
    &[
        ("claude", "Claude Code", "Anthropic", "claude auth login", "https://claude.ai"),
        ("codex", "Codex CLI", "OpenAI", "codex login", "https://chatgpt.com"),
        ("antigravity", "Antigravity CLI", "Google DeepMind", "agy", "https://antigravity.google.com"),
        ("opencode", "OpenCode CLI", "OpenCode", "opencode auth login", "https://opencode.ai"),
        ("kiro", "Kiro CLI", "AWS", "kiro login", "https://kiro.dev"),
        ("9router", "9Router", "9Router", "9router", "https://github.com/decolua/9router"),
    ]
}

pub fn format_cli_model_label(model_id: &str) -> String {
    let trimmed = model_id.split('/').next_back().unwrap_or(model_id).trim();
    if trimmed.is_empty() {
        return "Select model".to_string();
    }
    trimmed.to_string()
}

pub fn parse_providers_list(val: &Value) -> Vec<ProviderItem> {
    let arr = val
        .get("data")
        .and_then(|v| v.as_array())
        .or_else(|| val.as_array())
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::new();
    for item in arr {
        let id = item
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if id.is_empty() {
            continue;
        }
        let name = item
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(&id)
            .to_string();
        let provider_type = item
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("openai")
            .to_string();
        let base_url = item
            .get("baseUrl")
            .or_else(|| item.get("baseURL"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let api_key = item
            .get("apiKey")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let model = item
            .get("model")
            .or_else(|| item.get("defaultModel"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let mut models: Vec<String> = item
            .get("models")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| m.as_str().map(str::trim).filter(|s| !s.is_empty()))
                    .map(|s| s.to_string())
                    .collect()
            })
            .unwrap_or_default();
        if models.is_empty() && !model.is_empty() {
            models.push(model.clone());
        }
        let active = item.get("active").and_then(|v| v.as_bool()).unwrap_or(true);
        let priority = item.get("priority").and_then(|v| v.as_u64()).unwrap_or(1);
        let is_cli = item
            .get("isCli")
            .and_then(|v| v.as_bool())
            .unwrap_or_else(|| id == "local-cli" || provider_type == "local-cli");
        out.push(ProviderItem {
            id,
            name,
            provider_type,
            base_url,
            api_key,
            model,
            models,
            active,
            priority,
            is_cli,
        });
    }
    out
}

pub fn parse_cli_sources(val: &Value) -> Vec<CliSourceItem> {
    let sources = val.get("sources").and_then(|v| v.as_object());
    let data = val.get("data").and_then(|v| v.as_object());
    let active_cli = val
        .get("activeCli")
        .or_else(|| data.and_then(|d| d.get("activeCli")))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let registry = data
        .and_then(|d| d.get("registry"))
        .and_then(|v| v.as_array());
    cli_catalog_descriptors()
        .iter()
        .map(|(id, name, vendor, cmd, default_docs)| {
            let entry = sources.and_then(|m| m.get(*id));
            let slot = data.and_then(|d| {
                d.get(*id).or_else(|| {
                    if *id == "9router" {
                        d.get("nineRouter")
                    } else {
                        None
                    }
                })
            });
            let reg_entry = registry.and_then(|arr| {
                arr.iter().find(|item| {
                    let rid = item.get("id").and_then(|v| v.as_str());
                    rid == Some(*id) || (*id == "9router" && rid == Some("nineRouter"))
                })
            });
            let connected = entry
                .and_then(|e| e.get("connected"))
                .and_then(|v| v.as_bool())
                .or_else(|| {
                    if *id == "9router" {
                        slot.and_then(|s| s.get("running").and_then(|v| v.as_bool()))
                    } else {
                        None
                    }
                })
                .unwrap_or(false);
            let expired = entry
                .and_then(|e| e.get("expired"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let account_email = entry
                .and_then(|e| e.get("accountEmail").or_else(|| e.get("accountInfo")))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let version = slot
                .and_then(|s| s.get("version").or_else(|| s.get("agyVersion")))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let docs_url = reg_entry
                .and_then(|r| r.get("docsUrl"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(*default_docs)
                .to_string();
            let models: Vec<String> = if connected {
                entry
                    .and_then(|e| e.get("models"))
                    .and_then(|v| v.as_array())
                    .or_else(|| slot.and_then(|s| s.get("models")).and_then(|v| v.as_array()))
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str().map(str::trim).filter(|s| !s.is_empty()))
                            .map(|s| s.to_string())
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            let default_model = models.first().cloned().unwrap_or_default();
            let quota_obj = entry.and_then(|e| e.get("quota"));
            let quota_summary = format_quota_summary(quota_obj);
            let plan = quota_obj
                .and_then(|q| q.get("plan"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let quota_message = quota_obj
                .and_then(|q| q.get("message"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let expires_at = entry
                .and_then(|e| e.get("expiresAt"))
                .and_then(|v| v.as_u64());
            let has_refresh_token = entry
                .and_then(|e| e.get("hasRefreshToken"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let quota_windows = parse_windows_from_quota_value(quota_obj);
            CliSourceItem {
                id: (*id).to_string(),
                display_name: (*name).to_string(),
                vendor: (*vendor).to_string(),
                login_command: (*cmd).to_string(),
                docs_url,
                version,
                models,
                default_model,
                connected,
                active: active_cli.as_deref() == Some(*id),
                expired,
                account_email,
                quota_summary,
                plan,
                quota_message,
                expires_at,
                has_refresh_token,
                quota_windows,
            }
        })
        .collect()
}

fn parse_quota_window(w: &Value) -> CliQuotaWindow {
    let label = w
        .get("displayName")
        .or_else(|| w.get("label"))
        .or_else(|| w.get("name"))
        .and_then(|v| v.as_str())
        .unwrap_or("Usage")
        .to_string();
    let remaining = w
        .get("remainingPercentage")
        .or_else(|| w.get("remainingPercent"))
        .or_else(|| w.get("remaining_percent"))
        .or_else(|| w.get("remaining"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0)
        .clamp(0.0, 100.0);
    let total = w.get("total").and_then(|v| v.as_f64()).unwrap_or(0.0);
    let used = w.get("used").and_then(|v| v.as_f64()).unwrap_or_else(|| {
        if total > 0.0 {
            (total * (100.0 - remaining) / 100.0).max(0.0)
        } else {
            (100.0 - remaining).max(0.0)
        }
    });
    let remaining_value = w
        .get("remainingValue")
        .and_then(|v| v.as_f64())
        .unwrap_or_else(|| (total - used).max(0.0));
    let unit = w
        .get("unit")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let unlimited = w.get("unlimited").and_then(|v| v.as_bool()).unwrap_or(false);
    let reset_at = w
        .get("resetAt")
        .or_else(|| w.get("resetsAt"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let exhausted = w
        .get("exhausted")
        .and_then(|v| v.as_bool())
        .unwrap_or(!unlimited && remaining <= 0.0);
    CliQuotaWindow {
        label,
        remaining,
        exhausted,
        used,
        total,
        remaining_value,
        unit,
        unlimited,
        reset_at,
    }
}

fn parse_windows_from_quota_value(quota: Option<&Value>) -> Vec<CliQuotaWindow> {
    let Some(q) = quota else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(arr) = q.get("windows").and_then(|v| v.as_array()) {
        for w in arr {
            out.push(parse_quota_window(w));
        }
    }
    out
}

pub fn parse_cli_quota_buckets(
    val: &Value,
) -> std::collections::HashMap<String, Vec<CliQuotaWindow>> {
    let mut map = std::collections::HashMap::new();
    let Some(list) = val.get("data").and_then(|v| v.as_array()) else {
        return map;
    };
    for entry in list {
        let Some(provider) = entry.get("provider").and_then(|v| v.as_str()) else {
            continue;
        };
        let mut windows = Vec::new();
        if let Some(buckets) = entry.get("buckets").and_then(|v| v.as_array()) {
            for b in buckets {
                windows.push(parse_quota_window(b));
            }
        }
        map.insert(provider.to_string(), windows);
    }
    map
}

pub fn apply_cli_quota_meta(sources: &mut [CliSourceItem], val: &Value) {
    let Some(list) = val.get("data").and_then(|v| v.as_array()) else {
        return;
    };
    for entry in list {
        let Some(provider) = entry.get("provider").and_then(|v| v.as_str()) else {
            continue;
        };
        if let Some(src) = sources.iter_mut().find(|s| s.id == provider) {
            if let Some(plan) = entry.get("plan").and_then(|v| v.as_str()) {
                let trimmed = plan.trim();
                if !trimmed.is_empty() {
                    src.plan = trimmed.to_string();
                }
            }
            if let Some(msg) = entry.get("message").and_then(|v| v.as_str()) {
                src.quota_message = msg.trim().to_string();
            } else if entry.get("ok").and_then(|v| v.as_bool()) == Some(true) {
                src.quota_message.clear();
            }
        }
    }
}

pub fn quota_severity(remaining_pct: f64) -> &'static str {
    if remaining_pct > 70.0 {
        "ok"
    } else if remaining_pct >= 30.0 {
        "warn"
    } else {
        "danger"
    }
}

pub fn format_quota_number(v: f64) -> String {
    let rounded = (v * 100.0).round() / 100.0;
    let is_int = (rounded - rounded.round()).abs() < 1e-6;
    let raw = if is_int {
        format!("{:.0}", rounded.round())
    } else {
        let s = format!("{:.2}", rounded);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    let (int_part, frac_part) = match raw.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (raw.as_str(), None),
    };
    let neg = int_part.starts_with('-');
    let digits = int_part.trim_start_matches('-');
    let mut out = String::new();
    for (idx, ch) in digits.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if neg {
        out.push('-');
    }
    let formatted_int: String = out.chars().rev().collect();
    match frac_part {
        Some(f) if !f.is_empty() => format!("{}.{}", formatted_int, f),
        _ => formatted_int,
    }
}

pub fn format_quota_usage_line(w: &CliQuotaWindow) -> String {
    if w.unlimited {
        return format!("{} used · Unlimited", format_quota_number(w.used));
    }
    let total_str = if w.total > 0.0 {
        format_quota_number(w.total)
    } else {
        "∞".to_string()
    };
    if w.unit.is_empty() {
        format!("{} / {}", format_quota_number(w.used), total_str)
    } else if w.unit == "%" {
        format!("{} / {}%", format_quota_number(w.used), total_str)
    } else {
        format!(
            "{} / {} {}",
            format_quota_number(w.used),
            total_str,
            w.unit
        )
    }
}

pub fn parse_iso_utc_ms(iso: &str) -> Option<u64> {
    let s = iso.trim();
    if s.len() < 19 {
        return None;
    }
    let year: i64 = s.get(0..4)?.parse().ok()?;
    let month: u64 = s.get(5..7)?.parse().ok()?;
    let day: u64 = s.get(8..10)?.parse().ok()?;
    let hour: u64 = s.get(11..13)?.parse().ok()?;
    let min: u64 = s.get(14..16)?.parse().ok()?;
    let sec: u64 = s.get(17..19)?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || min > 59 || sec > 59 {
        return None;
    }
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m_adj = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * m_adj + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + (doe as i64) - 719_468;
    if days < 0 {
        return None;
    }
    let secs = (days as i64) * 86_400 + (hour * 3600 + min * 60 + sec) as i64;
    Some((secs as u64) * 1000)
}

pub fn format_quota_countdown_ms(reset_ms: u64, now_ms: u64) -> String {
    if reset_ms <= now_ms {
        return "Resetting soon".to_string();
    }
    let diff_mins = (reset_ms - now_ms) / 60_000;
    let days = diff_mins / 1440;
    let hours = (diff_mins % 1440) / 60;
    let mins = diff_mins % 60;
    if days > 0 {
        format!("{}d {}h", days, hours)
    } else if hours > 0 {
        format!("{}h {}m", hours, mins)
    } else {
        format!("{}m", mins.max(1))
    }
}

pub fn format_quota_reset_label(reset_at: Option<&str>, now_ms: u64) -> String {
    let Some(raw) = reset_at.map(str::trim).filter(|s| !s.is_empty()) else {
        return String::new();
    };
    let Some(reset_ms) = parse_iso_utc_ms(raw) else {
        return raw.to_string();
    };
    let countdown = format_quota_countdown_ms(reset_ms, now_ms);
    let secs = (reset_ms / 1000) as i64;
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400) as u64;
    let hour24 = sod / 3600;
    let min = (sod % 3600) / 60;
    let ampm = if hour24 >= 12 { "PM" } else { "AM" };
    let hour12 = match hour24 % 12 {
        0 => 12,
        h => h,
    };
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mon_str = MONTHS.get((m as usize).saturating_sub(1)).copied().unwrap_or("Jan");
    format!(
        "Resets in {} ({} {}, {}:{:02} {} UTC)",
        countdown, mon_str, d, hour12, min, ampm
    )
}

pub fn format_expiry_date(ms: u64) -> String {
    let secs = (ms / 1000) as i64;
    let days = secs.div_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{:02}/{:02}/{}", d, m, year)
}

fn format_quota_summary(quota: Option<&Value>) -> String {
    let Some(q) = quota else {
        return String::new();
    };
    if q.is_null() {
        return String::new();
    }
    if let Some(pct) = q
        .get("remainingPercent")
        .or_else(|| q.get("remaining_percent"))
        .and_then(|v| v.as_f64())
    {
        return format!("{:.0}% remaining", pct);
    }
    if let Some(label) = q
        .get("plan")
        .or_else(|| q.get("status"))
        .and_then(|v| v.as_str())
    {
        return label.to_string();
    }
    if q.get("available").and_then(|v| v.as_bool()) == Some(true) {
        return "Quota healthy".to_string();
    }
    String::new()
}

pub fn is_free_model(model_id: &str) -> bool {
    let lower = model_id.to_ascii_lowercase();
    lower.ends_with(":free") || lower.contains("-free") || lower.contains("/free")
}

pub fn model_family_tag(model_id: &str) -> &'static str {
    let lower = model_id.to_ascii_lowercase();
    if lower.contains("claude") {
        "Claude"
    } else if lower.contains("gemini") {
        "Gemini"
    } else if lower.contains("gpt")
        || lower.contains("codex")
        || lower.starts_with("o1")
        || lower.starts_with("o3")
    {
        "GPT"
    } else if lower.contains("glm") {
        "GLM"
    } else if lower.contains("nemotron") {
        "Nemotron"
    } else if lower.contains("grok") {
        "Grok"
    } else if lower.contains("kimi") {
        "Kimi"
    } else if lower.contains("deepseek") {
        "DeepSeek"
    } else if lower.contains("qwen") {
        "Qwen"
    } else if lower.contains("llama") {
        "Llama"
    } else {
        "Other"
    }
}

pub fn mask_secret(secret: &str) -> String {
    if secret.is_empty() {
        return "(not set)".to_string();
    }
    if secret.len() <= 8 {
        return "••••••••".to_string();
    }
    format!("{}••••{}", &secret[..4], &secret[secret.len() - 4..])
}
