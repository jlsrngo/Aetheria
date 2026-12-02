//! Unified Multi-Strategy Reference Search (`search_references`) Combining Text + Visual Hash (`Pilar 15` — Fase 6).

use crate::paths::{contains_path, resolve_workspace_root};
use crate::studio::visual_hash::{
    compute_visual_fingerprint_bytes, visual_similarity, VisualFingerprint,
};
use crate::tool::path_guard::resolve_isolated_path;
use crate::tool::reference_management::{
    isolated_storage_path, read_records, ReferenceKind, ReferenceRecord, REFERENCE_INDEX_PATH,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct ReferenceQuery {
    pub text: Option<String>,
    pub kinds: Vec<ReferenceKind>,
    pub min_width: Option<u32>,
    pub max_width: Option<u32>,
    pub max_colors: Option<u32>,
    pub similar_to_path: Option<String>,
    pub exclude_id: Option<String>,
    pub limit: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReferenceHit {
    pub record: ReferenceRecord,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_score: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visual_score: Option<f64>,
    pub score: f64,
    pub stale: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snippet: Option<String>,
}

pub fn search_references_tool_definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "search_references",
            "description": "Search the workspace reference library by text, kind, dimensions, color count, and optional visual similarity (palette + silhouette). Returns metadata + path + score without loading large images into prompts.",
            "parameters": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Optional text keywords to match reference name, notes, tags, and annotations." },
                    "kind": { "type": "string", "description": "Optional ReferenceKind filter (character, pose, motion, camera, composition, style, effect, transition, asset)." },
                    "minWidth": { "type": "integer" },
                    "maxWidth": { "type": "integer" },
                    "maxColors": { "type": "integer" },
                    "similarTo": { "type": "string", "description": "Optional workspace-relative image path or reference ID to rank visual similarity against." },
                    "excludeId": { "type": "string" },
                    "limit": { "type": "integer", "description": "Max hits to return (default 5, max 25)." }
                }
            }
        }
    })
}

fn score_text(record: &ReferenceRecord, needle: &str) -> f64 {
    let terms: Vec<&str> = needle
        .split(|c: char| !c.is_alphanumeric())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if terms.is_empty() {
        return 0.0;
    }
    let title = record.name.to_ascii_lowercase();
    let tags = record.tags.join(" ").to_ascii_lowercase();
    let notes = record.notes.as_deref().unwrap_or("").to_ascii_lowercase();
    let mut hits = 0.0f64;
    for t in &terms {
        let tl = t.to_ascii_lowercase();
        if title.contains(&tl) {
            hits += 2.0;
        }
        if tags.contains(&tl) {
            hits += 1.5;
        }
        if notes.contains(&tl) {
            hits += 1.0;
        }
    }
    (hits / (terms.len() as f64 * 3.0)).min(1.0)
}

fn resolve_query_fingerprint(ws_root: &Path, ws_str: &str, sim: &str, records: &[ReferenceRecord]) -> Option<VisualFingerprint> {
    let target_rel = records
        .iter()
        .find(|r| r.id == sim)
        .map(|r| r.path.as_str())
        .unwrap_or(sim);
    let abs = resolve_isolated_path(ws_str, target_rel).ok()?;
    let canon = abs.canonicalize().ok()?;
    if !contains_path(ws_root, &canon) || !canon.is_file() {
        return None;
    }
    let bytes = std::fs::read(&canon).ok()?;
    compute_visual_fingerprint_bytes(&bytes)
}

/// Executes deterministic weighted reference retrieval (`0.65 * text + 0.35 * visual`).
pub fn search_references(workspace_dir: &str, query: &ReferenceQuery) -> Result<Vec<ReferenceHit>, String> {
    let ws_root = resolve_workspace_root(Some(workspace_dir))?;
    let index_path = isolated_storage_path(workspace_dir, &ws_root, REFERENCE_INDEX_PATH)?;
    let records = read_records(&index_path)?;

    let query_fp = query
        .similar_to_path
        .as_deref()
        .and_then(|s| resolve_query_fingerprint(&ws_root, workspace_dir, s, &records));

    let text_needle = query.text.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let mut hits = Vec::new();

    for rec in records {
        if query.exclude_id.as_deref() == Some(rec.id.as_str()) {
            continue;
        }
        if !query.kinds.is_empty() && !query.kinds.contains(&rec.kind) {
            continue;
        }
        if let Some(min_w) = query.min_width {
            if rec.width > 0 && rec.width < min_w {
                continue;
            }
        }
        if let Some(max_w) = query.max_width {
            if rec.width > max_w {
                continue;
            }
        }
        if let Some(max_c) = query.max_colors {
            if rec.colors > max_c {
                continue;
            }
        }

        let abs_opt = resolve_isolated_path(workspace_dir, &rec.path).ok();
        let file_exists = abs_opt
            .as_ref()
            .and_then(|p| p.canonicalize().ok())
            .is_some_and(|c| contains_path(&ws_root, &c) && c.is_file());
        let stale = !file_exists;

        let t_score = text_needle.map(|n| score_text(&rec, n));
        let v_score = match (&query_fp, file_exists) {
            (Some(qfp), true) => abs_opt
                .and_then(|p| std::fs::read(p).ok())
                .and_then(|b| compute_visual_fingerprint_bytes(&b))
                .map(|rfp| visual_similarity(qfp, &rfp).0),
            _ => None,
        };

        // Filter mismatches stay empty instead of silently falling back to unrelated items.
        if let Some(ts) = t_score {
            if ts <= 0.0 && v_score.is_none() {
                continue;
            }
        }

        let combined = match (t_score, v_score) {
            (Some(t), Some(v)) => 0.65 * t + 0.35 * v,
            (Some(t), None) => t,
            (None, Some(v)) => v,
            (None, None) => 1.0,
        };

        let snippet = rec.notes.clone().or_else(|| {
            if rec.tags.is_empty() {
                None
            } else {
                Some(format!("tags: {}", rec.tags.join(", ")))
            }
        });
        hits.push(ReferenceHit {
            record: rec,
            text_score: t_score,
            visual_score: v_score,
            score: combined,
            stale,
            snippet,
        });
    }

    hits.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.record.id.cmp(&b.record.id))
    });
    let cap = query.limit.clamp(1, 25);
    hits.truncate(cap);
    Ok(hits)
}

pub fn execute_search_references(workspace_dir: &str, args: &Value) -> Value {
    let text = args
        .get("query")
        .or_else(|| args.get("text"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let kinds = args
        .get("kind")
        .and_then(Value::as_str)
        .and_then(|k| serde_json::from_value::<ReferenceKind>(json!(k)).ok())
        .into_iter()
        .collect();
    let q = ReferenceQuery {
        text,
        kinds,
        min_width: args.get("minWidth").and_then(Value::as_u64).map(|n| n as u32),
        max_width: args.get("maxWidth").and_then(Value::as_u64).map(|n| n as u32),
        max_colors: args.get("maxColors").and_then(Value::as_u64).map(|n| n as u32),
        similar_to_path: args
            .get("similarTo")
            .or_else(|| args.get("similar_to"))
            .and_then(Value::as_str)
            .map(str::to_string),
        exclude_id: args
            .get("excludeId")
            .and_then(Value::as_str)
            .map(str::to_string),
        limit: args.get("limit").and_then(Value::as_u64).unwrap_or(5) as usize,
    };
    match search_references(workspace_dir, &q) {
        Ok(hits) => json!({
            "ok": true,
            "count": hits.len(),
            "references": hits,
            "reason": if hits.is_empty() { Some("No reference matched filters.") } else { None::<&str> }
        }),
        Err(err) => json!({ "ok": false, "error": err }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tool::reference_management::execute as exec_ref_mgmt;

    fn write_test_png(path: &Path, w: u32, h: u32, r: u8, g: u8, b: u8) {
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..(w * h) {
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
        let encoded = aetheria_rig::encode_rgba_png(w, h, rgba).expect("encode test png");
        std::fs::write(path, encoded).unwrap();
    }

    #[test]
    fn legacy_index_migrates_and_weighted_search_ranks_accurately() {
        let ws = std::env::temp_dir().join(crate::paths::gen_id("ref_search"));
        std::fs::create_dir_all(ws.join(".aetheria/references")).unwrap();
        let ws_str = ws.to_string_lossy().to_string();

        // Legacy array format without schemaVersion or kind/palette fields
        write_test_png(&ws.join(".aetheria/references/r1.png"), 16, 16, 200, 40, 40);
        std::fs::write(
            ws.join(".aetheria/reference-library.json"),
            r#"[{"id":"r1","name":"Hero Walk Cycle","path":".aetheria/references/r1.png","notes":"key poses","tags":["walk"]}]"#,
        )
        .unwrap();

        let hits = search_references(
            &ws_str,
            &ReferenceQuery {
                text: Some("walk".into()),
                limit: 5,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].record.id, "r1");
        assert!(!hits[0].stale);

        // Missing filter returns empty cleanly (not random fallback)
        let none_hits = search_references(
            &ws_str,
            &ReferenceQuery {
                text: Some("spaceship".into()),
                limit: 5,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(none_hits.is_empty());

        // Missing stored file marks stale instead of crashing or silently deleting
        std::fs::remove_file(ws.join(".aetheria/references/r1.png")).unwrap();
        let stale_hits = search_references(
            &ws_str,
            &ReferenceQuery {
                text: Some("walk".into()),
                limit: 5,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(stale_hits.len(), 1);
        assert!(stale_hits[0].stale);
        assert!(stale_hits[0].visual_score.is_none());

        // Duplicate content deduplication on add_reference
        let p_a = ws.join("dup_a.png");
        let p_b = ws.join("dup_b.png");
        write_test_png(&p_a, 8, 8, 10, 200, 50);
        write_test_png(&p_b, 8, 8, 10, 200, 50);
        let add1 = exec_ref_mgmt(&ws_str, "add_reference", &json!({"path":"dup_a.png","name":"A"}));
        let add2 = exec_ref_mgmt(&ws_str, "add_reference", &json!({"path":"dup_b.png","name":"B"}));
        assert_eq!(add1["ok"], true);
        assert_eq!(add2["deduplicated"], true);

        let _ = std::fs::remove_dir_all(&ws);
    }
}
