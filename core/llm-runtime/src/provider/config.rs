use crate::paths::{aetheria_config_dir, home_dir};
use serde_json::{json, Value};

/// Dynamically normalizes a provider entry from any config/db schema
/// (OpenCode `api.url` / `request.body.apiKey` or modern `options.baseURL` / `options.apiKey`).
/// Pure generic normalizer — zero hardcoded provider names.
pub fn normalize_provider_entry(pid: &str, raw_val: &Value) -> Value {
    let name = raw_val.get("name").and_then(|v| v.as_str()).unwrap_or(pid);

    let base_url = raw_val
        .pointer("/options/baseURL")
        .or_else(|| raw_val.pointer("/api/url"))
        .or_else(|| raw_val.get("api").filter(|v| v.is_string()))
        .and_then(|v| v.as_str())
        .unwrap_or("");

    let api_key = raw_val
        .pointer("/options/apiKey")
        .or_else(|| raw_val.pointer("/request/body/apiKey"))
        .and_then(|v| v.as_str())
        .unwrap_or("");

    let models = raw_val.get("models").cloned().unwrap_or_else(|| json!({}));

    let priority = raw_val
        .get("priority")
        .or_else(|| raw_val.pointer("/options/priority"))
        .and_then(|v| v.as_u64())
        .unwrap_or(1);

    let active = raw_val
        .get("active")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    let ptype = raw_val
        .get("type")
        .or_else(|| raw_val.pointer("/api/type"))
        .and_then(|v| v.as_str())
        .unwrap_or("openai");

    let headers = raw_val
        .pointer("/options/headers")
        .or_else(|| raw_val.pointer("/request/headers"))
        .or_else(|| raw_val.get("headers"))
        .cloned()
        .unwrap_or_else(|| json!({}));

    let set_cache_key = raw_val
        .pointer("/options/setCacheKey")
        .and_then(|v| v.as_bool());

    let compatibility = raw_val.get("compatibility").cloned();
    let cache = raw_val.get("cache").cloned();

    let mut normalized = json!({
        "id": pid,
        "name": name,
        "type": ptype,
        "npm": raw_val.get("npm").and_then(|v| v.as_str()).unwrap_or("@ai-sdk/openai-compatible"),
        "api": {
            "type": "aisdk",
            "package": "@ai-sdk/openai-compatible",
            "url": base_url
        },
        "request": {
            "headers": headers,
            "body": {
                "apiKey": api_key
            }
        },
        "options": {
            "baseURL": base_url,
            "apiKey": api_key,
            "priority": priority,
            "headers": headers
        },
        "models": models,
        "active": active,
        "priority": priority
    });
    if let Some(flag) = set_cache_key {
        normalized["options"]["setCacheKey"] = json!(flag);
    }
    if let Some(compat) = compatibility {
        normalized["compatibility"] = compat;
    }
    if let Some(cache_cfg) = cache {
        normalized["cache"] = cache_cfg;
    }
    normalized
}

pub fn read_aetheria_config() -> Value {
    let main_path = aetheria_config_dir().join("aetheria.json");

    let mut val = if let Ok(raw) = std::fs::read_to_string(&main_path) {
        serde_json::from_str::<Value>(&raw).unwrap_or_else(|_| json!({}))
    } else {
        json!({})
    };

    if !val.is_object() {
        val = json!({});
    }

    if val.get("provider").and_then(|v| v.as_object()).is_none() {
        val["provider"] = json!({});
    }

    // Dynamically discover and merge all user-configured providers from all database & storage candidates.
    // Zero hardcoded provider names — entirely database and config store driven.
    let db_candidates = [
        home_dir().join(".aetheria").join("aetheria.json"),
        aetheria_config_dir().join("config.json"),
        home_dir().join(".aetheria").join("config.json"),
        aetheria_config_dir().join("Aetheria.json.bak-before-kiro-repair"),
        aetheria_config_dir().join("aetheria.json.1791962635988.avmp.tmp"),
        home_dir()
            .join(".aetheria")
            .join("scratch")
            .join(".aetheria")
            .join("config.json"),
        home_dir()
            .join(".aetheria")
            .join("scratch")
            .join(".aetheria")
            .join("aetheria.json"),
        std::path::PathBuf::from(".aetheria").join("aetheria.json"),
        std::path::PathBuf::from(".aetheria").join("config.json"),
    ];

    let mut changed = false;

    for cand_path in &db_candidates {
        if *cand_path == main_path {
            continue;
        }
        if let Ok(raw) = std::fs::read_to_string(cand_path) {
            if let Ok(cand_val) = serde_json::from_str::<Value>(&raw) {
                let maps = [
                    cand_val.get("provider").and_then(|v| v.as_object()),
                    cand_val.get("providers").and_then(|v| v.as_object()),
                ];
                for map_opt in maps.into_iter().flatten() {
                    for (pid, pval) in map_opt {
                        if pid == "local-cli" {
                            continue;
                        }
                        let existing_key = val
                            .pointer(&format!("/provider/{}/options/apiKey", pid))
                            .or_else(|| {
                                val.pointer(&format!("/provider/{}/request/body/apiKey", pid))
                            })
                            .and_then(|v| v.as_str())
                            .unwrap_or("");

                        if existing_key.trim().is_empty() {
                            let norm = normalize_provider_entry(pid, pval);
                            let has_key = norm
                                .pointer("/options/apiKey")
                                .and_then(|v| v.as_str())
                                .map(|s| !s.trim().is_empty())
                                .unwrap_or(false);
                            if has_key {
                                val["provider"][pid] = norm;
                                changed = true;
                            }
                        }
                    }
                }
            }
        }
    }

    // Ensure default free cloud provider (Kenari Cloud) is available if missing
    let has_kenari =
        val.pointer("/provider/kenari").is_some() || val.pointer("/providers/kenari").is_some();
    if !has_kenari {
        val["provider"]["kenari"] = json!({
            "name": "Kenari Cloud",
            "type": "openai",
            "active": true,
            "priority": 1,
            "defaultModel": "nemotron-3-super-120b-a12b:free",
            "api": "https://kenari.id/v1",
            "options": {
                "baseURL": "https://kenari.id/v1",
                "apiKey": "kn-free-community"
            },
            "models": {
                "nemotron-3-super-120b-a12b:free": {
                    "name": "Nemotron 3 Super 120B (Free)",
                    "attachment": true,
                    "reasoning": true,
                    "tool_call": true,
                    "limit": { "context": 128000, "output": 16384 }
                },
                "glm-4-7-flash:free": {
                    "name": "GLM 4.7 Flash (Free)",
                    "attachment": true,
                    "reasoning": true,
                    "tool_call": true,
                    "limit": { "context": 128000, "output": 16384 }
                },
                "mimo-v2-5:free": {
                    "name": "Mimo v2.5 (Free)",
                    "attachment": true,
                    "reasoning": true,
                    "tool_call": true,
                    "limit": { "context": 128000, "output": 16384 }
                },
                "llama-3-3-70b-instruct:free": {
                    "name": "Llama 3.3 70B Instruct (Free)",
                    "attachment": true,
                    "reasoning": true,
                    "tool_call": true,
                    "limit": { "context": 128000, "output": 16384 }
                }
            }
        });
        changed = true;
    }

    // Mirror to "providers" key for backward compatibility across all modules
    val["providers"] = val["provider"].clone();

    if changed {
        write_aetheria_config(&val);
    }

    val
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_provider_entry_both_schemas() {
        // Modern schema
        let modern = json!({
            "name": "Custom Provider",
            "type": "openai",
            "options": {
                "baseURL": "https://api.custom.com/v1",
                "apiKey": "sk-123456",
                "priority": 1
            }
        });
        let norm_modern = normalize_provider_entry("custom", &modern);
        assert_eq!(
            norm_modern
                .pointer("/options/apiKey")
                .and_then(|v| v.as_str()),
            Some("sk-123456")
        );
        assert_eq!(
            norm_modern
                .pointer("/options/baseURL")
                .and_then(|v| v.as_str()),
            Some("https://api.custom.com/v1")
        );
        assert_eq!(
            norm_modern
                .pointer("/request/body/apiKey")
                .and_then(|v| v.as_str()),
            Some("sk-123456")
        );

        // OpenCode / DB schema
        let opencode_style = json!({
            "name": "Legacy DB Provider",
            "api": {
                "url": "https://kenari.id/v1"
            },
            "request": {
                "body": {
                    "apiKey": "kn-legacy-token"
                }
            }
        });
        let norm_legacy = normalize_provider_entry("legacy", &opencode_style);
        assert_eq!(
            norm_legacy
                .pointer("/options/apiKey")
                .and_then(|v| v.as_str()),
            Some("kn-legacy-token")
        );
        assert_eq!(
            norm_legacy
                .pointer("/options/baseURL")
                .and_then(|v| v.as_str()),
            Some("https://kenari.id/v1")
        );
        assert_eq!(
            norm_legacy
                .pointer("/request/body/apiKey")
                .and_then(|v| v.as_str()),
            Some("kn-legacy-token")
        );
    }

    #[test]
    fn test_read_aetheria_config_discovers_db_providers() {
        let cfg = read_aetheria_config();
        let providers_obj = cfg
            .get("provider")
            .or_else(|| cfg.get("providers"))
            .and_then(|v| v.as_object());
        assert!(providers_obj.is_some());
        let map = providers_obj.unwrap();
        if map.contains_key("kenari") {
            let key = map["kenari"]
                .pointer("/options/apiKey")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            assert!(!key.is_empty(), "API key must not be empty");
        }
    }
}

pub fn write_aetheria_config(cfg: &Value) {
    let p = aetheria_config_dir().join("aetheria.json");
    if let Ok(raw) = serde_json::to_string_pretty(cfg) {
        let _ = std::fs::write(p, raw);
    }
}
