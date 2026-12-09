//! Turn-Aware Relevance Filtering & Configurable Caps for Dynamic System Context (`F6`).
//! Keeps `<living_memory>` and `<knowledge_base>` bounded, focused on the current turn's intent,
//! and explicitly logged when truncated or filtered.

use crate::tool::is_greeting_prompt;
use serde_json::Value;
use std::collections::HashSet;

pub(crate) const DEFAULT_MAX_LIVING_MEMORY_CHARS: usize = 900;
pub(crate) const DEFAULT_MAX_KNOWLEDGE_CHARS: usize = 1500;
pub(crate) const DEFAULT_MAX_DYNAMIC_CHARS: usize = 3500;
const DEFAULT_MAX_CATALOG_FILES_IN_MEMORY: usize = 8;
const DEFAULT_MAX_KNOWLEDGE_NOTES: usize = 5;
const DEFAULT_MAX_NOTE_BODY_CHARS: usize = 320;

#[derive(Debug, Clone, Copy)]
pub(crate) struct DynamicContextCaps {
    pub living_memory_chars: usize,
    pub knowledge_chars: usize,
    pub total_dynamic_chars: usize,
}

impl Default for DynamicContextCaps {
    fn default() -> Self {
        Self {
            living_memory_chars: DEFAULT_MAX_LIVING_MEMORY_CHARS,
            knowledge_chars: DEFAULT_MAX_KNOWLEDGE_CHARS,
            total_dynamic_chars: DEFAULT_MAX_DYNAMIC_CHARS,
        }
    }
}

impl DynamicContextCaps {
    pub fn from_config(cfg: &Value) -> Self {
        let pick = |key: &str, fallback: usize| -> usize {
            cfg.pointer(&format!("/context/{}", key))
                .and_then(Value::as_u64)
                .map(|n| n as usize)
                .unwrap_or(fallback)
        };
        Self {
            living_memory_chars: pick("maxLivingMemoryChars", DEFAULT_MAX_LIVING_MEMORY_CHARS),
            knowledge_chars: pick("maxKnowledgeChars", DEFAULT_MAX_KNOWLEDGE_CHARS),
            total_dynamic_chars: pick("maxDynamicChars", DEFAULT_MAX_DYNAMIC_CHARS),
        }
    }
}

fn truncate_utf8_with_ellipsis(text: &str, max_chars: usize) -> (String, bool) {
    let total = text.chars().count();
    if total <= max_chars {
        return (text.to_string(), false);
    }
    if max_chars <= 3 {
        return (text.chars().take(max_chars).collect(), true);
    }
    let kept: String = text.chars().take(max_chars - 3).collect();
    (format!("{}...", kept.trim_end()), true)
}

fn is_actual_greeting(prompt_text: &str) -> bool {
    !prompt_text.trim().is_empty() && is_greeting_prompt(prompt_text)
}

fn tokenize_query(prompt_text: &str) -> Vec<String> {
    let stop: HashSet<&str> = [
        "the", "and", "for", "with", "that", "this", "from", "into", "your", "make", "create",
        "build", "please", "tolong", "buat", "buatkan", "video", "yang", "dan", "untuk", "dengan",
        "dari", "pada", "ini", "itu", "atau", "akan", "saya", "aku",
    ]
    .into_iter()
    .collect();

    prompt_text
        .split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| s.len() >= 3 && !stop.contains(s.as_str()))
        .collect()
}

fn score_relevance(tokens: &[String], haystack: &str) -> usize {
    if tokens.is_empty() {
        return 0;
    }
    let lower = haystack.to_ascii_lowercase();
    let mut hits = 0usize;
    for tok in tokens {
        if lower.contains(tok.as_str()) {
            hits += 1;
        }
    }
    hits
}

/// Compacts `## Workspace Catalog` bloat and enforces `max_chars` cap on `<living_memory>`.
pub(crate) fn filter_and_cap_living_memory(
    raw: &str,
    prompt_text: &str,
    max_chars: usize,
) -> (String, bool) {
    let trimmed = raw.trim();
    if trimmed.is_empty() || max_chars == 0 || is_actual_greeting(prompt_text) {
        return (String::new(), !trimmed.is_empty());
    }

    let mut out_lines: Vec<String> = Vec::new();
    let mut in_catalog = false;
    let mut catalog_kept = 0usize;
    let mut catalog_omitted = 0usize;
    let mut total_catalog_omitted = 0usize;

    for line in trimmed.lines() {
        let ltrim = line.trim_start();
        if ltrim.starts_with("## ") {
            if in_catalog && catalog_omitted > 0 {
                total_catalog_omitted += catalog_omitted;
                out_lines.push(format!(
                    "- ... ({} more files; inspect via `glob`)",
                    catalog_omitted
                ));
            }
            in_catalog = ltrim.starts_with("## Workspace Catalog");
            catalog_kept = 0;
            catalog_omitted = 0;
            out_lines.push(line.to_string());
            continue;
        }
        if ltrim.starts_with("<!--") && ltrim.ends_with("-->") {
            continue;
        }
        if in_catalog && ltrim.starts_with("- ") {
            if catalog_kept < DEFAULT_MAX_CATALOG_FILES_IN_MEMORY {
                out_lines.push(line.to_string());
                catalog_kept += 1;
            } else {
                catalog_omitted += 1;
            }
            continue;
        }
        out_lines.push(line.to_string());
    }
    if in_catalog && catalog_omitted > 0 {
        total_catalog_omitted += catalog_omitted;
        out_lines.push(format!(
            "- ... ({} more files; inspect via `glob`)",
            catalog_omitted
        ));
    }

    let compacted = out_lines.join("\n").trim().to_string();
    let (capped, hit_char_cap) = truncate_utf8_with_ellipsis(&compacted, max_chars);
    let was_reduced = hit_char_cap || total_catalog_omitted > 0;
    (capped, was_reduced)
}

/// Filters active knowledge notes by turn relevance and enforces char/note budget.
pub(crate) fn filter_and_cap_knowledge(
    nodes: &[Value],
    prompt_text: &str,
    max_chars: usize,
) -> (String, usize, usize, bool) {
    let total = nodes.len();
    if nodes.is_empty() || max_chars == 0 || is_actual_greeting(prompt_text) {
        return (String::new(), 0, total, total > 0);
    }

    let query_tokens = tokenize_query(prompt_text);
    let has_query = !prompt_text.trim().is_empty() && !query_tokens.is_empty();

    let mut ranked: Vec<(bool, usize, usize, String, String)> = Vec::new();
    for (idx, n) in nodes.iter().enumerate() {
        let title = n
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("Note")
            .trim();
        let content = n
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let tags = n
            .get("tags")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default();
        let pinned = n
            .get("pinned")
            .or_else(|| n.get("alwaysInject"))
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let haystack = format!("{} {} {}", title, tags, content);
        let score = score_relevance(&query_tokens, &haystack);
        if has_query && !pinned && score == 0 {
            continue;
        }
        let (short_body, _) = truncate_utf8_with_ellipsis(content, DEFAULT_MAX_NOTE_BODY_CHARS);
        ranked.push((pinned, score, idx, title.to_string(), short_body));
    }

    ranked.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.2.cmp(&b.2))
    });

    let mut out = String::new();
    let mut kept = 0usize;
    let mut truncated = ranked.len() < total;

    for (_, _, _, title, body) in ranked.into_iter().take(DEFAULT_MAX_KNOWLEDGE_NOTES) {
        let entry = format!("--- {} ---\n{}\n", title, body);
        if out.len() + entry.len() > max_chars {
            let remaining = max_chars.saturating_sub(out.len());
            if remaining > 32 && kept == 0 {
                let (partial, _) = truncate_utf8_with_ellipsis(&entry, remaining);
                out.push_str(&partial);
                kept += 1;
            }
            truncated = true;
            break;
        }
        out.push_str(&entry);
        kept += 1;
    }

    if total > kept {
        truncated = true;
    }
    (out.trim_end().to_string(), kept, total, truncated)
}

/// Applies the overall `maxDynamicChars` budget across already per-block-capped dynamic blocks,
/// trimming `living_memory` then `knowledge` only if combined size overflows.
pub(crate) fn apply_global_dynamic_budget(
    living_mem: &mut String,
    knowledge_block: &mut String,
    total_budget: usize,
) -> bool {
    let mut cur_total = living_mem.chars().count() + knowledge_block.chars().count();
    let mut trimmed = false;
    if cur_total <= total_budget {
        return false;
    }

    for slot in [living_mem, knowledge_block] {
        if cur_total <= total_budget {
            break;
        }
        let excess = cur_total - total_budget;
        let slot_chars = slot.chars().count();
        if slot_chars == 0 {
            continue;
        }
        let new_cap = slot_chars.saturating_sub(excess);
        if new_cap < 48 {
            slot.clear();
            cur_total = cur_total.saturating_sub(slot_chars);
        } else {
            let (shortened, _) = truncate_utf8_with_ellipsis(slot, new_cap);
            let new_len = shortened.chars().count();
            *slot = shortened;
            cur_total = cur_total.saturating_sub(slot_chars.saturating_sub(new_len));
        }
        trimmed = true;
    }
    trimmed
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn relevance_filtering_drops_noise_on_greetings_and_caps_overflow() {
        // Greeting gets zero living memory
        assert!(filter_and_cap_living_memory(
            "# Memory\ncontent",
            "hi",
            DEFAULT_MAX_LIVING_MEMORY_CHARS
        )
        .0
        .is_empty());

        // Living memory compacts >8 catalog lines cleanly and honors strict char cap
        let bloated_mem = format!(
            "# LOCAL RULES\n## Domain Profile\nHTML5\n\n## Workspace Catalog\n{}\n## Operating Invariants\n- Stay isolated\n",
            (1..=30).map(|i| format!("- file_{}.js", i)).collect::<Vec<_>>().join("\n")
        );
        let (capped_mem, reduced) =
            filter_and_cap_living_memory(&bloated_mem, "buatkan video", 320);
        assert!(reduced);
        assert!(capped_mem.chars().count() <= 320);
        assert!(capped_mem.contains("more files; inspect via `glob`"));

        // Knowledge base filters irrelevant notes and keeps pinned/relevant ones under cap
        let kn_nodes = vec![
            json!({ "id": "k1", "title": "Coffee Roasting Notes", "content": "Dark roast beans smell great." }),
            json!({ "id": "k2", "title": "Kubernetes YAML", "content": "Pod replica limits for cloud cluster." }),
            json!({ "id": "k3", "title": "Pinned Brand Palette", "content": "Always use cobalt blue.", "pinned": true }),
        ];
        let (kn_out, kn_kept, kn_total, kn_trunc) =
            filter_and_cap_knowledge(&kn_nodes, "buatkan video roasting coffee", 1500);
        assert_eq!(kn_total, 3);
        assert_eq!(kn_kept, 2);
        assert!(kn_trunc);
        assert!(kn_out.contains("Coffee Roasting Notes"));
        assert!(kn_out.contains("Pinned Brand Palette"));
        assert!(!kn_out.contains("Kubernetes YAML"));
    }
}
