//! Unified Multi-Strategy Reference Search (`search_references`) Combining Text + Visual Hash (`Pilar 15` — Fase 6).

use crate::paths::{contains_path, resolve_workspace_root};
use crate::studio::visual_hash::{
    compute_visual_fingerprint_bytes, visual_similarity, VisualFingerprint,
};
use crate::tool::path_guard::resolve_isolated_path;
use crate::tool::reference_management::{
    rescan_workspace_references, ReferenceKind, ReferenceRecord,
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReferenceNoteHit {
    pub path: String,
    pub title: String,
    pub snippet: String,
    pub score: f64,
}

fn tokenize_bm25(raw: &str) -> Vec<String> {
    raw.split(|c: char| !c.is_alphanumeric())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| s.len() >= 2)
        .collect()
}

fn score_text(record: &ReferenceRecord, needle: &str) -> f64 {
    let terms = tokenize_bm25(needle);
    if terms.is_empty() {
        return 0.0;
    }
    let title = record.name.to_ascii_lowercase();
    let tags = record.tags.join(" ").to_ascii_lowercase();
    let notes = record.notes.as_deref().unwrap_or("").to_ascii_lowercase();
    let path_words = record
        .path
        .replace(['/', '_', '-', '.'], " ")
        .to_ascii_lowercase();
    let k1 = 1.2f64;
    let mut score_sum = 0.0f64;
    for tl in &terms {
        let tf = (title.matches(tl.as_str()).count() as f64) * 3.0
            + (tags.matches(tl.as_str()).count() as f64) * 2.5
            + (notes.matches(tl.as_str()).count() as f64) * 1.2
            + (path_words.matches(tl.as_str()).count() as f64) * 0.8;
        if tf > 0.0 {
            score_sum += (tf * (k1 + 1.0)) / (tf + k1);
        }
    }
    (score_sum / ((terms.len() as f64) * (k1 + 1.0))).min(1.0)
}

pub fn search_reference_notes(
    workspace_dir: &str,
    needle: &str,
    limit: usize,
) -> Vec<ReferenceNoteHit> {
    let terms = tokenize_bm25(needle);
    if terms.is_empty() {
        return Vec::new();
    }
    let Ok(ws_root) = resolve_workspace_root(Some(workspace_dir)) else {
        return Vec::new();
    };
    let mut files = Vec::new();
    for rel_dir in ["ref", ".aetheria/references", ".aetheria/skills"] {
        let dir = ws_root.join(rel_dir);
        if dir.is_dir() && contains_path(&ws_root, &dir) {
            crate::files::collect_files_recursive(&dir, &dir, &mut files, 120);
        }
    }
    let mut hits = Vec::new();
    for path in files {
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(ext.as_str(), "md" | "txt") {
            continue;
        }
        let Ok(canon) = path.canonicalize() else {
            continue;
        };
        if !contains_path(&ws_root, &canon) || !canon.is_file() {
            continue;
        }
        let Ok(body) = std::fs::read_to_string(&canon) else {
            continue;
        };
        let lower = body.to_ascii_lowercase();
        let mut matched = 0usize;
        for t in &terms {
            if lower.contains(t.as_str()) {
                matched += 1;
            }
        }
        if matched == 0 {
            continue;
        }
        let score = (matched as f64 / terms.len() as f64).min(1.0);
        let rel = path
            .strip_prefix(&ws_root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let title = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("note")
            .to_string();
        let snippet: String = body
            .lines()
            .take(4)
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(240)
            .collect();
        hits.push(ReferenceNoteHit {
            path: rel,
            title,
            snippet,
            score,
        });
    }
    hits.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.path.cmp(&b.path))
    });
    hits.truncate(limit.clamp(1, 20));
    hits
}

fn resolve_query_fingerprint(
    ws_root: &Path,
    ws_str: &str,
    sim: &str,
    records: &[ReferenceRecord],
) -> Option<VisualFingerprint> {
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
pub fn search_references(
    workspace_dir: &str,
    query: &ReferenceQuery,
) -> Result<Vec<ReferenceHit>, String> {
    let ws_root = resolve_workspace_root(Some(workspace_dir))?;
    let records = rescan_workspace_references(workspace_dir, &ws_root)?;

    let query_fp = query
        .similar_to_path
        .as_deref()
        .and_then(|s| resolve_query_fingerprint(&ws_root, workspace_dir, s, &records));

    let text_needle = query
        .text
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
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
        min_width: args
            .get("minWidth")
            .and_then(Value::as_u64)
            .map(|n| n as u32),
        max_width: args
            .get("maxWidth")
            .and_then(Value::as_u64)
            .map(|n| n as u32),
        max_colors: args
            .get("maxColors")
            .and_then(Value::as_u64)
            .map(|n| n as u32),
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
    let has_image_filters = !q.kinds.is_empty()
        || q.min_width.is_some()
        || q.max_width.is_some()
        || q.max_colors.is_some()
        || q.similar_to_path.is_some();
    let notes = if !has_image_filters {
        q.text
            .as_deref()
            .map(|t| search_reference_notes(workspace_dir, t, q.limit))
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    match search_references(workspace_dir, &q) {
        Ok(hits) => json!({
            "ok": true,
            "count": hits.len(),
            "references": hits,
            "notes": notes,
            "reason": if hits.is_empty() && notes.is_empty() { Some("No reference matched filters.") } else { None::<&str> }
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
        let encoded = aetheria_render::encode_rgba_png(w, h, rgba).expect("encode test png");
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
        let add1 = exec_ref_mgmt(
            &ws_str,
            "add_reference",
            &json!({"path":"dup_a.png","name":"A"}),
        );
        let add2 = exec_ref_mgmt(
            &ws_str,
            "add_reference",
            &json!({"path":"dup_b.png","name":"B"}),
        );
        assert_eq!(add1["ok"], true);
        assert_eq!(add2["deduplicated"], true);

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn rescan_discovers_dropped_image_and_notes_search_finds_markdown_guides() {
        let ws = std::env::temp_dir().join(crate::paths::gen_id("ref_rescan_notes"));
        std::fs::create_dir_all(ws.join(".aetheria/references")).unwrap();
        std::fs::create_dir_all(ws.join("ref")).unwrap();
        let ws_str = ws.to_string_lossy().to_string();

        write_test_png(
            &ws.join(".aetheria/references/slime_jump.png"),
            12,
            12,
            30,
            210,
            80,
        );
        std::fs::write(
            ws.join("ref/shading_guide.md"),
            "# Shading Rules\nAlways use crisp top-left rim highlight for slime poses.",
        )
        .unwrap();

        let res = execute_search_references(&ws_str, &json!({ "query": "slime" }));
        assert_eq!(res["ok"], true);
        assert_eq!(res["count"], 1);
        assert!(res["notes"].as_array().is_some_and(|a| !a.is_empty()));

        let _ = std::fs::remove_dir_all(&ws);
    }
}
