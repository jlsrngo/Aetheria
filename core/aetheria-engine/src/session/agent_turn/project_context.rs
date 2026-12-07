//! Unified, Versioned Project Context Snapshot, Task-Scoped Retrieval & Freshness (`Pilar 9`).
//! Aggregates facts from `project_registry`, `film_state`, `film_inspector`, `.aetheria/rig*`,
//! `.aetheria/reference-library.json`, and workspace diagnostics without duplicating persistence.

use crate::paths::{contains_path, now_ms};
use crate::studio::film_inspector::inspect_workspace_film;
use crate::studio::motion::resolve_active_html_film_path;
use crate::studio::project_registry::{list_studio_projects, resolve_active_film_root};
use crate::tool::film_state::collect_film_scene_progress;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub const PROJECT_CONTEXT_SCHEMA: &str = "aetheria.project-context/v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EvidenceConfidence {
    Verified,
    Derived,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ContextDomain {
    Scene,
    Rig,
    Camera,
    Timeline,
    Assets,
    References,
    Diagnostics,
}

impl ContextDomain {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "scene" | "scenes" => Some(Self::Scene),
            "rig" | "rigs" | "character" | "characters" => Some(Self::Rig),
            "camera" | "cameras" => Some(Self::Camera),
            "timeline" | "composition" | "compositions" => Some(Self::Timeline),
            "asset" | "assets" | "object" | "objects" | "prop" | "props" => Some(Self::Assets),
            "reference" | "references" | "ref" | "refs" => Some(Self::References),
            "diagnostic" | "diagnostics" | "error" | "errors" => Some(Self::Diagnostics),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectIdentity {
    pub open: bool,
    pub name: Option<String>,
    pub path: Option<String>,
    pub temp_title: Option<String>,
    pub active_film_dir: Option<String>,
    pub project_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ActiveEditorState {
    pub composition_id: String,
    pub active_scene_id: Option<String>,
    pub active_rig_spec: Option<String>,
    pub dirty_snapshot_count: usize,
    pub edit_scope_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SceneContext {
    pub id: String,
    pub title: String,
    pub script: String,
    pub status: String,
    pub start_sec: f64,
    pub duration_sec: f64,
    pub start_frame: u32,
    pub duration_frames: u32,
    pub has_audio: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RigContext {
    pub id: String,
    pub path: String,
    pub available: bool,
    pub skeleton_present: bool,
    pub actor_count: usize,
    pub capabilities: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CameraContext {
    pub width: u32,
    pub height: u32,
    pub ratio: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TimelineContext {
    pub fps: u32,
    pub duration_sec: f64,
    pub total_frames: u32,
    pub scene_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AssetContext {
    pub path: String,
    pub kind: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReferenceContextSummary {
    pub count: usize,
    pub style_rules_present: bool,
    pub names: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ContextDiagnostic {
    pub code: String,
    pub severity: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ContextEvidence {
    pub fact: String,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub object_id: Option<String>,
    pub value: Value,
    pub confidence: EvidenceConfidence,
    pub revision: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectContextSnapshot {
    pub schema: String,
    pub revision: u64,
    pub captured_at_ms: u64,
    pub project: ProjectIdentity,
    pub active: ActiveEditorState,
    pub camera: CameraContext,
    pub scenes: Vec<SceneContext>,
    pub rigs: Vec<RigContext>,
    pub timeline: TimelineContext,
    pub assets: Vec<AssetContext>,
    pub references: ReferenceContextSummary,
    pub diagnostics: Vec<ContextDiagnostic>,
    pub evidence: Vec<ContextEvidence>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextQuery {
    #[serde(default)]
    pub domains: Vec<ContextDomain>,
    #[serde(default)]
    pub entity_ids: Vec<String>,
    #[serde(default)]
    pub prompt_keywords: Vec<String>,
    pub max_tokens: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectContextSlice {
    pub schema: String,
    pub revision: u64,
    pub open: bool,
    pub included_domains: Vec<ContextDomain>,
    pub project: ProjectIdentity,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub camera: Option<CameraContext>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scenes: Option<Vec<SceneContext>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rigs: Option<Vec<RigContext>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeline: Option<TimelineContext>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assets: Option<Vec<AssetContext>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub references: Option<ReferenceContextSummary>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<ContextDiagnostic>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<ContextEvidence>,
    pub truncated: bool,
}

pub trait ContextRevisionSource {
    fn revision(&self) -> u64;
}

impl ContextRevisionSource for ProjectContextSnapshot {
    fn revision(&self) -> u64 {
        self.revision
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ContextFreshness {
    Fresh,
    Stale { expected: u64, actual: u64 },
    InvalidReference { fact: String, id: String },
}

fn hash_file_metadata(hasher: &mut Sha256, root: &Path, path: &Path) {
    let rel = path
        .strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/");
    hasher.update(rel.as_bytes());
    if let Ok(meta) = std::fs::metadata(path) {
        hasher.update(meta.len().to_le_bytes());
        let modified_nanos = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        hasher.update(modified_nanos.to_le_bytes());
        // Include SHA of small project manifests/scripts (text) so same-second writes always advance revision,
        // without hashing large binary files or images repeatedly on every turn.
        let lower_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let is_text_manifest = lower_name.ends_with(".json")
            || lower_name.ends_with(".js")
            || lower_name.ends_with(".html")
            || lower_name.ends_with(".css");
        if is_text_manifest && meta.len() <= 262_144 {
            if let Ok(bytes) = std::fs::read(path) {
                hasher.update(&bytes);
            }
        }
    }
}

fn collect_revision_targets(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 4 || !dir.is_dir() {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.filter_map(Result::ok).collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().to_string();
        if matches!(
            name.as_str(),
            "node_modules"
                | ".git"
                | "target"
                | "output"
                | "tx"
                | "baseline"
                | "snapshots"
                | "sessions"
                | "cache"
        ) {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            if matches!(
                name.as_str(),
                "script" | "projects" | "assets" | "audio" | ".aetheria" | "ref"
            ) || depth > 0
            {
                collect_revision_targets(&path, out, depth + 1);
            }
        } else if path.is_file() {
            let lower = name.to_ascii_lowercase();
            if lower == "tx-history.json" {
                continue;
            }
            if matches!(
                lower.as_str(),
                "film.json" | "index.html" | "reference-library.json" | "style.json"
            ) || lower.ends_with(".js")
                || lower.ends_with(".json")
                || lower.ends_with(".png")
                || lower.ends_with(".jpg")
                || lower.ends_with(".webp")
                || lower.ends_with(".svg")
                || lower.ends_with(".glb")
                || lower.ends_with(".vrm")
            {
                out.push(path);
            }
        }
    }
}

/// Computes deterministic non-zero workspace state revision from relevant project artifacts.
pub fn compute_workspace_revision(workspace_dir: &str) -> u64 {
    let trimmed = workspace_dir.trim();
    if trimmed.is_empty() {
        return 0;
    }
    let root = Path::new(trimmed);
    if !root.exists() || !root.is_dir() {
        return 0;
    }
    let mut files = Vec::new();
    collect_revision_targets(root, &mut files, 0);
    files.sort();
    files.dedup();
    let mut hasher = Sha256::new();
    hasher.update(trimmed.as_bytes());
    for f in &files {
        hash_file_metadata(&mut hasher, root, f);
    }
    let digest = hasher.finalize();
    let val = u64::from_le_bytes([
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7],
    ]);
    val.max(1)
}

fn inspect_rig_files(
    ws_root: &Path,
    film_dir: &Path,
    revision: u64,
    diagnostics: &mut Vec<ContextDiagnostic>,
    evidence: &mut Vec<ContextEvidence>,
) -> Vec<RigContext> {
    let mut candidates = Vec::new();
    for dir in [ws_root, film_dir] {
        for rel in [
            "rig-film.json",
            "rig.json",
            ".aetheria/rig-film.json",
            ".aetheria/rig.json",
        ] {
            let p = dir.join(rel);
            if p.is_file() && contains_path(ws_root, &p) && !candidates.contains(&p) {
                candidates.push(p);
            }
        }
    }
    let mut rigs = Vec::new();
    for path in candidates {
        let rel = path
            .strip_prefix(ws_root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        match std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        {
            Some(v) => {
                let actors = v
                    .get("actors")
                    .and_then(Value::as_array)
                    .map(|a| a.len())
                    .unwrap_or(0);
                let has_skeleton = v
                    .get("actors")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter().any(|actor| {
                            actor.get("skeleton").is_some()
                                || actor
                                    .get("modelPath")
                                    .and_then(Value::as_str)
                                    .map(|s| !s.is_empty())
                                    .unwrap_or(false)
                                || actor.get("rigBlueprint").is_some()
                        })
                    })
                    .unwrap_or(false);
                let mut capabilities = Vec::new();
                if has_skeleton {
                    capabilities.push("skeleton".to_string());
                    capabilities.push("rig_studio".to_string());
                }
                if v.get("camera").is_some() || v.get("cameras").is_some() {
                    capabilities.push("camera3d".to_string());
                }
                if actors > 0 && !has_skeleton {
                    diagnostics.push(ContextDiagnostic {
                        code: "rigMissingSkeleton".to_string(),
                        severity: "warning".to_string(),
                        message: format!("Rig spec '{}' defines {} actor(s) without skeleton/modelPath/blueprint.", rel, actors),
                        source: Some(rel.clone()),
                    });
                }
                let id = v
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or(rel.as_str())
                    .to_string();
                evidence.push(ContextEvidence {
                    fact: format!("rig.{}.available", id),
                    source: rel.clone(),
                    object_id: Some(id.clone()),
                    value: json!(has_skeleton),
                    confidence: EvidenceConfidence::Verified,
                    revision,
                });
                rigs.push(RigContext {
                    id,
                    path: rel,
                    available: has_skeleton,
                    skeleton_present: has_skeleton,
                    actor_count: actors,
                    capabilities,
                });
            }
            None => {
                diagnostics.push(ContextDiagnostic {
                    code: "corruptRigSpec".to_string(),
                    severity: "error".to_string(),
                    message: format!("Rig JSON '{}' could not be parsed cleanly.", rel),
                    source: Some(rel),
                });
            }
        }
    }
    rigs
}

fn collect_assets_summary(ws_root: &Path, film_dir: &Path) -> Vec<AssetContext> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let roots: Vec<&Path> = if film_dir != ws_root {
        vec![film_dir, ws_root]
    } else {
        vec![ws_root]
    };
    for base in roots {
        for folder_name in ["assets", "img", "audio", "ref"] {
            let dir = base.join(folder_name);
            if !dir.is_dir() || !contains_path(ws_root, &dir) {
                continue;
            }
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut entries: Vec<_> = rd.filter_map(Result::ok).collect();
            entries.sort_by_key(|e| e.file_name());
            for entry in entries.into_iter().take(32) {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let ext = path
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let kind = match ext.as_str() {
                    "png" | "jpg" | "jpeg" | "webp" | "svg" | "gif" => "image",
                    "wav" | "mp3" | "ogg" | "m4a" => "audio",
                    "glb" | "gltf" | "vrm" => "model3d",
                    "mp4" | "webm" | "mov" => "video",
                    _ => "data",
                };
                let rel = path
                    .strip_prefix(ws_root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                if !seen.insert(rel.clone()) {
                    continue;
                }
                let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                out.push(AssetContext {
                    path: rel,
                    kind: kind.to_string(),
                    bytes,
                });
                if out.len() >= 32 {
                    return out;
                }
            }
        }
    }
    out
}

fn extract_reference_index_items(raw: &str) -> Vec<Value> {
    let Ok(parsed) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    match parsed {
        Value::Array(items) => items,
        Value::Object(mut obj) => obj
            .remove("records")
            .or_else(|| obj.remove("items"))
            .and_then(|v| match v {
                Value::Array(items) => Some(items),
                _ => None,
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn read_references_summary(ws_root: &Path) -> ReferenceContextSummary {
    let index_path = ws_root.join(".aetheria").join("reference-library.json");
    let names = if index_path.is_file() {
        std::fs::read_to_string(&index_path)
            .ok()
            .map(|raw| {
                extract_reference_index_items(&raw)
                    .iter()
                    .filter_map(|v| {
                        v.get("name")
                            .or_else(|| v.get("title"))
                            .and_then(Value::as_str)
                            .or_else(|| v.get("id").and_then(Value::as_str))
                            .map(str::to_string)
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let style_rules_present = ws_root
        .join("ref")
        .join("extracted")
        .join("style.json")
        .is_file();
    ReferenceContextSummary {
        count: names.len(),
        style_rules_present,
        names: names.into_iter().take(24).collect(),
    }
}

/// Builds a verified `ProjectContextSnapshot` from the active workspace without guessing missing fields.
pub fn build_project_context(workspace_dir: &str) -> ProjectContextSnapshot {
    let trimmed = workspace_dir.trim();
    let captured_at_ms = now_ms();
    if trimmed.is_empty() || !Path::new(trimmed).is_dir() {
        return ProjectContextSnapshot {
            schema: PROJECT_CONTEXT_SCHEMA.to_string(),
            revision: 0,
            captured_at_ms,
            project: ProjectIdentity {
                open: false,
                name: None,
                path: None,
                temp_title: None,
                active_film_dir: None,
                project_count: 0,
                message: Some("No active workspace project folder is open.".to_string()),
            },
            active: ActiveEditorState {
                composition_id: String::new(),
                active_scene_id: None,
                active_rig_spec: None,
                dirty_snapshot_count: 0,
                edit_scope_note: "No open workspace.".to_string(),
            },
            camera: CameraContext {
                width: 1080,
                height: 1920,
                ratio: "9:16".to_string(),
            },
            scenes: Vec::new(),
            rigs: Vec::new(),
            timeline: TimelineContext {
                fps: 30,
                duration_sec: 0.0,
                total_frames: 0,
                scene_count: 0,
            },
            assets: Vec::new(),
            references: ReferenceContextSummary {
                count: 0,
                style_rules_present: false,
                names: Vec::new(),
            },
            diagnostics: Vec::new(),
            evidence: Vec::new(),
        };
    }

    let ws_root = Path::new(trimmed);
    let revision = compute_workspace_revision(trimmed);
    let projects_state = list_studio_projects(ws_root);
    let active_film_dir =
        resolve_active_film_root(ws_root).unwrap_or_else(|| ws_root.to_path_buf());
    let active_film_rel = active_film_dir
        .strip_prefix(ws_root)
        .ok()
        .map(|p| {
            let s = p.to_string_lossy().replace('\\', "/");
            if s.is_empty() {
                ".".to_string()
            } else {
                s
            }
        })
        .unwrap_or_else(|| ".".to_string());

    let mut diagnostics = Vec::new();
    let mut evidence = Vec::new();

    let film_json_path = active_film_dir.join("film.json");
    let film_json_val: Option<Value> = if film_json_path.is_file() {
        match std::fs::read_to_string(&film_json_path)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        {
            Some(v) => Some(v),
            None => {
                diagnostics.push(ContextDiagnostic {
                    code: "corruptFilmJson".to_string(),
                    severity: "error".to_string(),
                    message: "film.json exists but could not be parsed as valid JSON.".to_string(),
                    source: Some("film.json".to_string()),
                });
                None
            }
        }
    } else {
        None
    };

    let progress = collect_film_scene_progress(&active_film_dir);
    let html_path = resolve_active_html_film_path(active_film_dir.to_str());
    let meta = html_path.as_deref().map(inspect_workspace_film);

    if html_path.is_none() && film_json_path.is_file() {
        diagnostics.push(ContextDiagnostic {
            code: "missingHtmlStage".to_string(),
            severity: "warning".to_string(),
            message: "film.json found but index.html is missing in the active film folder."
                .to_string(),
            source: Some(active_film_rel.clone()),
        });
    }

    let mut scenes = Vec::new();
    if let Some(ref fm) = meta {
        for s in &fm.scenes {
            let status = progress
                .as_ref()
                .and_then(|p| p.scenes.iter().find(|pe| pe.id == s.id))
                .map(|pe| pe.status.as_str().to_string())
                .unwrap_or_else(|| "unknown".to_string());
            let script = progress
                .as_ref()
                .and_then(|p| p.scenes.iter().find(|pe| pe.id == s.id))
                .map(|pe| pe.script.clone())
                .unwrap_or_default();
            if status == "missing" {
                diagnostics.push(ContextDiagnostic {
                    code: "missingAsset".to_string(),
                    severity: "warning".to_string(),
                    message: format!("Scene '{}' script '{}' is missing on disk.", s.id, script),
                    source: Some(script.clone()),
                });
            }
            evidence.push(ContextEvidence {
                fact: format!("scene.{}.status", s.id),
                source: "index.html+film_state".to_string(),
                object_id: Some(s.id.clone()),
                value: json!({ "status": status, "duration": s.duration }),
                confidence: EvidenceConfidence::Verified,
                revision,
            });
            scenes.push(SceneContext {
                id: s.id.clone(),
                title: s.title.clone(),
                script,
                status,
                start_sec: s.start,
                duration_sec: s.duration,
                start_frame: s.start_frame,
                duration_frames: s.duration_frames,
                has_audio: s.audio.is_some(),
            });
        }
        for issue in &fm.lint.issues {
            diagnostics.push(ContextDiagnostic {
                code: issue.code.clone(),
                severity: issue.severity.clone(),
                message: issue.message.clone(),
                source: Some("index.html".to_string()),
            });
        }
    } else if let Some(ref prog) = progress {
        for pe in &prog.scenes {
            if pe.status.as_str() == "missing" {
                diagnostics.push(ContextDiagnostic {
                    code: "missingAsset".to_string(),
                    severity: "warning".to_string(),
                    message: format!(
                        "Scene '{}' script '{}' is missing on disk.",
                        pe.id, pe.script
                    ),
                    source: Some(pe.script.clone()),
                });
            }
            evidence.push(ContextEvidence {
                fact: format!("scene.{}.status", pe.id),
                source: "film.json".to_string(),
                object_id: Some(pe.id.clone()),
                value: json!(pe.status.as_str()),
                confidence: EvidenceConfidence::Verified,
                revision,
            });
            scenes.push(SceneContext {
                id: pe.id.clone(),
                title: pe.id.clone(),
                script: pe.script.clone(),
                status: pe.status.as_str().to_string(),
                start_sec: 0.0,
                duration_sec: 0.0,
                start_frame: 0,
                duration_frames: 0,
                has_audio: false,
            });
        }
    } else if let Some(arr) = film_json_val
        .as_ref()
        .and_then(|v| v.get("scenes"))
        .and_then(Value::as_array)
    {
        for (idx, item) in arr.iter().enumerate() {
            let sid = item
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("scene{}", idx + 1));
            let script = item
                .get("script")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim_start_matches("./")
                .replace('\\', "/");
            let script_path = active_film_dir.join(&script);
            let status = if !script.is_empty()
                && contains_path(ws_root, &script_path)
                && script_path.is_file()
            {
                "drafted".to_string()
            } else {
                "missing".to_string()
            };
            scenes.push(SceneContext {
                id: sid,
                title: item
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                script,
                status,
                start_sec: item.get("start").and_then(Value::as_f64).unwrap_or(0.0),
                duration_sec: item.get("duration").and_then(Value::as_f64).unwrap_or(0.0),
                start_frame: 0,
                duration_frames: 0,
                has_audio: item.get("audio").is_some(),
            });
        }
    }

    let (width, height, fps, duration_sec, total_frames) = match &meta {
        Some(m) => (
            m.width.max(16),
            m.height.max(16),
            m.fps.max(1),
            m.duration,
            m.total_frames,
        ),
        None => (1080, 1920, 30, 0.0, 0),
    };
    let ratio = if width == 1920 && height == 1080 {
        "16:9"
    } else if width == height {
        "1:1"
    } else if width == 1080 && height == 1350 {
        "4:5"
    } else {
        "9:16"
    }
    .to_string();

    let rigs = inspect_rig_files(
        ws_root,
        &active_film_dir,
        revision,
        &mut diagnostics,
        &mut evidence,
    );
    let assets = collect_assets_summary(ws_root, &active_film_dir);
    let references = read_references_summary(ws_root);

    let baseline_dir = ws_root.join(".aetheria").join("baseline");
    let dirty_snapshot_count = if baseline_dir.is_dir() {
        let mut files = Vec::new();
        crate::files::collect_files_recursive(&baseline_dir, &baseline_dir, &mut files, 200);
        files.len()
    } else {
        0
    };

    let active_proj = projects_state
        .active_project
        .as_deref()
        .and_then(|aid| projects_state.projects.iter().find(|p| p.id == aid));
    let proj_name = active_proj
        .map(|p| p.title.clone())
        .or_else(|| {
            meta.as_ref()
                .map(|m| m.title.clone())
                .filter(|t| !t.is_empty())
        })
        .or_else(|| {
            ws_root
                .file_name()
                .and_then(|s| s.to_str())
                .map(str::to_string)
        });
    let comp_id = if meta.is_some() {
        "HtmlMotionFilm".to_string()
    } else if !rigs.is_empty() {
        rigs[0].id.clone()
    } else {
        "WorkspaceDraft".to_string()
    };

    evidence.push(ContextEvidence {
        fact: "project.workspace".to_string(),
        source: "project_registry".to_string(),
        object_id: active_proj.map(|p| p.id.clone()),
        value: json!({ "name": proj_name, "activeFilmDir": active_film_rel }),
        confidence: EvidenceConfidence::Verified,
        revision,
    });

    ProjectContextSnapshot {
        schema: PROJECT_CONTEXT_SCHEMA.to_string(),
        revision,
        captured_at_ms,
        project: ProjectIdentity {
            open: true,
            name: proj_name,
            path: Some(trimmed.to_string()),
            temp_title: active_proj.map(|p| p.id.clone()),
            active_film_dir: Some(active_film_rel.clone()),
            project_count: projects_state.projects.len(),
            message: None,
        },
        active: ActiveEditorState {
            composition_id: comp_id,
            active_scene_id: scenes.first().map(|s| s.id.clone()),
            active_rig_spec: rigs.first().map(|r| r.path.clone()),
            dirty_snapshot_count,
            edit_scope_note: format!("Scoped to active workspace '{}'", active_film_rel),
        },
        camera: CameraContext {
            width,
            height,
            ratio,
        },
        scenes: scenes.clone(),
        rigs,
        timeline: TimelineContext {
            fps,
            duration_sec,
            total_frames,
            scene_count: scenes.len(),
        },
        assets,
        references,
        diagnostics,
        evidence,
    }
}

/// Infers relevant domains from prompt/keywords when `domains` is left empty.
pub fn infer_domains_for_query(query: &ContextQuery) -> BTreeSet<ContextDomain> {
    let mut set: BTreeSet<ContextDomain> = query.domains.iter().copied().collect();
    if set.is_empty() {
        let joined = query.prompt_keywords.join(" ").to_ascii_lowercase();
        if joined.contains("rig")
            || joined.contains("karakter")
            || joined.contains("character")
            || joined.contains("pose")
        {
            set.insert(ContextDomain::Rig);
            set.insert(ContextDomain::Timeline);
            set.insert(ContextDomain::Scene);
        }
        if joined.contains("kamera") || joined.contains("camera") {
            set.insert(ContextDomain::Camera);
            set.insert(ContextDomain::Scene);
            set.insert(ContextDomain::Timeline);
        }
        if joined.contains("objek")
            || joined.contains("object")
            || joined.contains("prop")
            || joined.contains("asset")
            || joined.contains("gambar")
            || joined.contains("image")
            || joined.contains("foto")
            || joined.contains("sprite")
            || joined.contains("pixel")
            || joined.contains("angin")
            || joined.contains("wind")
        {
            set.insert(ContextDomain::Scene);
            set.insert(ContextDomain::Assets);
            set.insert(ContextDomain::Rig);
        }
        if joined.contains("motion")
            || joined.contains("effect")
            || joined.contains("scene")
            || joined.contains("timeline")
        {
            set.insert(ContextDomain::Scene);
            set.insert(ContextDomain::Timeline);
            set.insert(ContextDomain::Assets);
        }
        if joined.contains("ref") || joined.contains("referensi") || joined.contains("style") {
            set.insert(ContextDomain::References);
            set.insert(ContextDomain::Assets);
        }
    }
    if set.is_empty() {
        set.insert(ContextDomain::Scene);
        set.insert(ContextDomain::Timeline);
    }
    set
}

/// Returns a task-scoped slice of `ProjectContextSnapshot`, bounded by requested domains & `max_tokens`.
pub fn retrieve_context(
    snapshot: &ProjectContextSnapshot,
    query: &ContextQuery,
) -> ProjectContextSlice {
    let mut domains = infer_domains_for_query(query);
    if !snapshot.diagnostics.is_empty() {
        domains.insert(ContextDomain::Diagnostics);
    }

    let filter_id = |id: &str| {
        query.entity_ids.is_empty()
            || query
                .entity_ids
                .iter()
                .any(|target| target.eq_ignore_ascii_case(id))
    };

    let mut slice = ProjectContextSlice {
        schema: snapshot.schema.clone(),
        revision: snapshot.revision,
        open: snapshot.project.open,
        included_domains: domains.iter().copied().collect(),
        project: snapshot.project.clone(),
        camera: domains
            .contains(&ContextDomain::Camera)
            .then(|| snapshot.camera.clone()),
        scenes: domains.contains(&ContextDomain::Scene).then(|| {
            snapshot
                .scenes
                .iter()
                .filter(|s| filter_id(&s.id))
                .cloned()
                .collect()
        }),
        rigs: domains.contains(&ContextDomain::Rig).then(|| {
            snapshot
                .rigs
                .iter()
                .filter(|r| filter_id(&r.id))
                .cloned()
                .collect()
        }),
        timeline: domains
            .contains(&ContextDomain::Timeline)
            .then(|| snapshot.timeline.clone()),
        assets: domains.contains(&ContextDomain::Assets).then(|| {
            snapshot
                .assets
                .iter()
                .filter(|a| filter_id(&a.path))
                .cloned()
                .collect()
        }),
        references: domains
            .contains(&ContextDomain::References)
            .then(|| snapshot.references.clone()),
        diagnostics: if domains.contains(&ContextDomain::Diagnostics) {
            snapshot.diagnostics.clone()
        } else {
            Vec::new()
        },
        evidence: snapshot
            .evidence
            .iter()
            .filter(|ev| {
                ev.object_id
                    .as_deref()
                    .map(filter_id)
                    .unwrap_or(query.entity_ids.is_empty())
            })
            .cloned()
            .collect(),
        truncated: false,
    };

    if let Some(max_tokens) = query.max_tokens {
        let budget_chars = max_tokens.saturating_mul(4);
        let serialized_len = serde_json::to_string(&slice).map(|s| s.len()).unwrap_or(0);
        if serialized_len > budget_chars && !slice.evidence.is_empty() {
            slice.evidence.clear();
            slice.truncated = true;
        }
        let serialized_len2 = serde_json::to_string(&slice).map(|s| s.len()).unwrap_or(0);
        if serialized_len2 > budget_chars {
            if let Some(ref mut a) = slice.assets {
                a.truncate(4);
                slice.truncated = true;
            }
            if let Some(ref mut s) = slice.scenes {
                if s.len() > 8 {
                    s.truncate(8);
                    slice.truncated = true;
                }
            }
        }
    }
    slice
}

/// Verifies snapshot freshness against live workspace revision and required entity references.
pub fn validate_freshness(
    snapshot: &ProjectContextSnapshot,
    workspace_dir: &str,
    expected_revision: Option<u64>,
    required_scene_or_rig_ids: &[String],
) -> ContextFreshness {
    let actual_rev = compute_workspace_revision(workspace_dir);
    let expected = expected_revision.unwrap_or(snapshot.revision);
    if expected != actual_rev {
        return ContextFreshness::Stale {
            expected,
            actual: actual_rev,
        };
    }
    for req_id in required_scene_or_rig_ids {
        let has_scene = snapshot.scenes.iter().any(|s| s.id == *req_id);
        let has_rig = snapshot.rigs.iter().any(|r| r.id == *req_id);
        if !has_scene && !has_rig {
            return ContextFreshness::InvalidReference {
                fact: "scene_or_rig".to_string(),
                id: req_id.clone(),
            };
        }
    }
    ContextFreshness::Fresh
}

/// Renders a compact summary block for system prompt injection (never embeds full raw file JSON).
pub fn render_prompt_summary(snapshot: &ProjectContextSnapshot) -> String {
    if !snapshot.project.open {
        return format!(
            "<project_context schema=\"{}\" revision=\"0\" open=\"false\">\n  note: No workspace open. Call `get_project_context` if a workspace is opened later.\n</project_context>",
            snapshot.schema
        );
    }
    let scene_names: Vec<String> = snapshot
        .scenes
        .iter()
        .take(6)
        .map(|s| format!("{}({})", s.id, s.status))
        .collect();
    let rig_names: Vec<String> = snapshot
        .rigs
        .iter()
        .take(4)
        .map(|r| format!("{}(avail={})", r.id, r.available))
        .collect();
    let diag_summary = if snapshot.diagnostics.is_empty() {
        "none".to_string()
    } else {
        snapshot
            .diagnostics
            .iter()
            .take(3)
            .map(|d| d.code.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };

    format!(
        "<project_context schema=\"{}\" revision=\"{}\">\n  project: {} (dir={}, projects={})\n  active: comp={}, fps={}, ratio={} ({}x{})\n  scenes: [{}]\n  rigs: [{}]\n  refs: count={} | diagnostics: {}\n  tool_hint: Call `get_project_context` for full evidence & task-scoped slices.\n</project_context>",
        snapshot.schema,
        snapshot.revision,
        snapshot.project.name.as_deref().unwrap_or("unnamed"),
        snapshot.project.active_film_dir.as_deref().unwrap_or("."),
        snapshot.project.project_count,
        snapshot.active.composition_id,
        snapshot.timeline.fps,
        snapshot.camera.ratio,
        snapshot.camera.width,
        snapshot.camera.height,
        scene_names.join(", "),
        rig_names.join(", "),
        snapshot.references.count,
        diag_summary,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::gen_id;

    fn temp_ws(prefix: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("{}_{}", prefix, gen_id("pc")));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn missing_workspace_returns_open_false_without_panic() {
        let snap = build_project_context("Z:/definitely/does/not/exist/aetheria_missing_ws");
        assert!(!snap.project.open);
        assert_eq!(snap.revision, 0);
        assert!(snap.scenes.is_empty());
    }

    #[test]
    fn corrupt_film_json_records_diagnostic_without_inventing_scenes() {
        let ws = temp_ws("corrupt_film");
        std::fs::write(ws.join("film.json"), "{ invalid json !!!").unwrap();

        let snap = build_project_context(&ws.to_string_lossy());
        assert!(snap.project.open);
        assert!(snap.scenes.is_empty());
        assert!(snap.diagnostics.iter().any(|d| d.code == "corruptFilmJson"));
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn editing_scene_script_advances_revision_and_triggers_stale_freshness() {
        let ws = temp_ws("rev_advance");
        std::fs::create_dir_all(ws.join("script")).unwrap();
        std::fs::write(
            ws.join("film.json"),
            r#"{"title":"Demo","scenes":[{"id":"scene1","script":"script/scene1.js"}]}"#,
        )
        .unwrap();
        std::fs::write(
            ws.join("script/scene1.js"),
            "/* custom animation */ console.log(1);",
        )
        .unwrap();

        let snap1 = build_project_context(&ws.to_string_lossy());
        assert!(snap1.project.open);
        assert_eq!(snap1.scenes.len(), 1);
        assert_eq!(snap1.scenes[0].id, "scene1");
        assert_eq!(
            validate_freshness(&snap1, &ws.to_string_lossy(), None, &["scene1".to_string()]),
            ContextFreshness::Fresh
        );
        assert!(matches!(
            validate_freshness(
                &snap1,
                &ws.to_string_lossy(),
                None,
                &["nonexistent".to_string()]
            ),
            ContextFreshness::InvalidReference { .. }
        ));

        std::fs::write(
            ws.join("script/scene1.js"),
            "/* modified scene */ console.log(2); AM.registerScene('scene1', ()=>{});",
        )
        .unwrap();
        let snap2 = build_project_context(&ws.to_string_lossy());
        assert_ne!(snap1.revision, snap2.revision);
        assert!(matches!(
            validate_freshness(&snap1, &ws.to_string_lossy(), None, &[]),
            ContextFreshness::Stale { .. }
        ));

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn retrieve_context_filters_domains_and_keeps_smaller_payload() {
        let ws = temp_ws("retrieve_slice");
        std::fs::create_dir_all(ws.join("assets")).unwrap();
        for i in 0..10 {
            std::fs::write(ws.join(format!("assets/img_{}.png", i)), vec![1u8; 32]).unwrap();
        }
        std::fs::write(
            ws.join("film.json"),
            r#"{"title":"Demo","scenes":[{"id":"intro","script":"script/intro.js"}]}"#,
        )
        .unwrap();

        let snap = build_project_context(&ws.to_string_lossy());
        let slice = retrieve_context(
            &snap,
            &ContextQuery {
                domains: vec![ContextDomain::Camera],
                entity_ids: vec![],
                prompt_keywords: vec![],
                max_tokens: Some(180),
            },
        );
        assert!(slice.camera.is_some());
        assert!(slice.assets.is_none());
        assert!(!slice.diagnostics.is_empty()); // Diagnostics always included when present!
        let slice_len = serde_json::to_string(&slice).unwrap().len();
        let full_len = serde_json::to_string(&snap).unwrap().len();
        assert!(slice_len < full_len);

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn rig_without_skeleton_reports_unavailable_without_panic() {
        let ws = temp_ws("rig_noskel");
        std::fs::write(
            ws.join("rig-film.json"),
            r#"{"id":"NoSkelRig","actors":[{"name":"Hero"}]}"#,
        )
        .unwrap();
        let snap = build_project_context(&ws.to_string_lossy());
        assert_eq!(snap.rigs.len(), 1);
        assert!(!snap.rigs[0].available);
        assert!(snap.rigs[0].capabilities.is_empty());
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn read_references_summary_supports_v2_and_legacy_v1_index() {
        let ws = temp_ws("ref_summary_v2");
        std::fs::create_dir_all(ws.join(".aetheria")).unwrap();

        std::fs::write(
            ws.join(".aetheria/reference-library.json"),
            r#"{"schema_version":2,"records":[{"id":"r1","name":"Hero Walk"},{"id":"r2","title":"Boss Idle"}]}"#,
        )
        .unwrap();
        let snap_v2 = build_project_context(&ws.to_string_lossy());
        assert_eq!(snap_v2.references.count, 2);
        assert_eq!(snap_v2.references.names, vec!["Hero Walk", "Boss Idle"]);

        std::fs::write(
            ws.join(".aetheria/reference-library.json"),
            r#"[{"id":"r0","name":"Legacy Ref"}]"#,
        )
        .unwrap();
        let snap_v1 = build_project_context(&ws.to_string_lossy());
        assert_eq!(snap_v1.references.count, 1);
        assert_eq!(snap_v1.references.names, vec!["Legacy Ref"]);

        let _ = std::fs::remove_dir_all(&ws);
    }
}
