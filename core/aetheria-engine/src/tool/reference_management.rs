//! Workspace-local visual reference library, schema v2 enrichment, & extracted style-rule reader (`Pilar 15` — Fase 6).

use crate::paths::resolve_workspace_root;
use crate::studio::visual_hash::compute_visual_fingerprint_bytes;
use crate::tool::path_guard::resolve_isolated_path;
use base64::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;

pub const REFERENCE_INDEX_PATH: &str = ".aetheria/reference-library.json";
const MAX_STYLE_BYTES: u64 = 1_048_576;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReferenceKind {
    Character,
    Pose,
    Motion,
    Camera,
    Composition,
    Style,
    Effect,
    Transition,
    MotionGraphics,
    Asset,
    #[default]
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReferenceRecord {
    pub id: String,
    pub name: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub kind: ReferenceKind,
    #[serde(default)]
    pub hash: String,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub frames: u32,
    #[serde(default)]
    pub colors: u32,
    #[serde(default)]
    pub palette: Vec<String>,
    #[serde(default)]
    pub silhouette: String,
    #[serde(default)]
    pub aspect: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    #[serde(default)]
    pub annotations: Vec<String>,
    #[serde(default)]
    pub related_assets: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum StoredIndexFormat {
    LegacyArray(Vec<ReferenceRecord>),
    Versioned {
        #[serde(default = "default_schema_version")]
        schema_version: u32,
        #[serde(default)]
        records: Vec<ReferenceRecord>,
    },
}

fn default_schema_version() -> u32 {
    2
}

pub(crate) fn infer_reference_kind(name: &str, path: &str, tags: &[String]) -> ReferenceKind {
    let hay = format!("{} {} {}", name, path, tags.join(" ")).to_ascii_lowercase();
    if hay.contains("character") || hay.contains("hero") || hay.contains("rig") {
        ReferenceKind::Character
    } else if hay.contains("pose") {
        ReferenceKind::Pose
    } else if hay.contains("walk") || hay.contains("run") || hay.contains("motion") {
        ReferenceKind::Motion
    } else if hay.contains("camera") || hay.contains("shot") || hay.contains("framing") {
        ReferenceKind::Camera
    } else if hay.contains("style") || hay.contains("palette") {
        ReferenceKind::Style
    } else if hay.contains("vfx") || hay.contains("effect") || hay.contains("glow") {
        ReferenceKind::Effect
    } else if hay.contains("transition") {
        ReferenceKind::Transition
    } else if hay.contains("composition") || hay.contains("layout") {
        ReferenceKind::Composition
    } else {
        ReferenceKind::Asset
    }
}

fn compute_sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{:02x}", b)).collect()
}

/// Computes visual stats (SHA-256, dimensions, palette hex, silhouette hex, aspect) strictly from bytes.
pub(crate) fn analyze_reference_bytes(bytes: &[u8], record: &mut ReferenceRecord) {
    record.hash = compute_sha256_hex(bytes);
    if let Ok((w, h, _rgba)) = aetheria_render::decode_rgba_image(bytes) {
        record.width = w;
        record.height = h;
        if record.height > 0 {
            record.aspect = record.width as f64 / record.height as f64;
        }
        record.frames = record.frames.max(1);
    }
    if let Some(fp) = compute_visual_fingerprint_bytes(bytes) {
        record.silhouette = fp.hash_hex;
        if fp.aspect > 0.0 {
            record.aspect = fp.aspect;
        }
        record.colors = fp.palette_top64.len() as u32;
        record.palette = fp
            .palette_top64
            .iter()
            .take(12)
            .map(|c| {
                format!(
                    "#{:02X}{:02X}{:02X}",
                    (c >> 16) & 0xff,
                    (c >> 8) & 0xff,
                    c & 0xff
                )
            })
            .collect();
    }
}

fn definitions() -> [Value; 4] {
    [
        json!({"type":"function","function":{"name":"add_reference","description":"Copy a workspace image into the workspace-local reference library, compute SHA-256 + visual palette/silhouette metadata, and record optional notes/tags/kind.","parameters":{"type":"object","properties":{"path":{"type":"string","description":"Workspace-relative image path"},"name":{"type":"string"},"notes":{"type":"string"},"tags":{"type":"array","items":{"type":"string"}},"kind":{"type":"string"}},"required":["path"]}}}),
        json!({"type":"function","function":{"name":"get_reference","description":"Get one reference-library record by ID or name, attaching its image to multimodal vision context when available.","parameters":{"type":"object","properties":{"id":{"type":"string"},"name":{"type":"string"},"includeImage":{"type":"boolean"}}}}}),
        json!({"type":"function","function":{"name":"set_reference_info","description":"Update title/name, notes, tags, kind, or style of an existing workspace reference record without touching scene files.","parameters":{"type":"object","properties":{"id":{"type":"string"},"name":{"type":"string"},"newName":{"type":"string"},"notes":{"type":"string"},"tags":{"type":"array","items":{"type":"string"}},"kind":{"type":"string"},"style":{"type":"string"}}}}}),
        json!({"type":"function","function":{"name":"get_style_rules","description":"Read extracted project reference style rules from ref/extracted/style.json.","parameters":{"type":"object","properties":{}}}}),
    ]
}

pub fn tool_definitions() -> [Value; 4] {
    definitions()
}

pub fn execute(workspace_dir: &str, name: &str, args: &Value) -> Value {
    let root = match resolve_workspace_root(Some(workspace_dir)) {
        Ok(root) => root,
        Err(error) => return json!({"ok":false,"error":error}),
    };
    match name {
        "add_reference" => add_reference(workspace_dir, &root, args),
        "get_reference" => get_reference(workspace_dir, &root, args),
        "set_reference_info" => set_reference_info(workspace_dir, &root, args),
        "get_style_rules" => get_style_rules(workspace_dir, &root),
        _ => json!({"ok":false,"error":"Unknown reference action"}),
    }
}

fn add_reference(workspace_dir: &str, root: &Path, args: &Value) -> Value {
    let Some(source_rel) = args
        .get("path")
        .or_else(|| args.get("source"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return json!({"ok":false,"error":"path is required"});
    };
    let source = match resolve_isolated_path(workspace_dir, source_rel) {
        Ok(path) => path,
        Err(error) => return json!({"ok":false,"error":error}),
    };
    let Ok(canonical) = source.canonicalize() else {
        return json!({"ok":false,"error":"Reference source does not exist"});
    };
    if !crate::paths::contains_path(root, &canonical) || !canonical.is_file() {
        return json!({"ok":false,"error":"Reference source must be a file inside the active workspace"});
    }
    let ext = canonical
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg"
    ) {
        return json!({"ok":false,"error":"Reference source must be PNG, JPEG, WebP, GIF, or SVG"});
    }
    let Ok(bytes) = std::fs::read(&canonical) else {
        return json!({"ok":false,"error":"Could not read reference source"});
    };
    if bytes.is_empty() {
        return json!({"ok":false,"error":"Reference source is empty"});
    }

    let index_path = match isolated_storage_path(workspace_dir, root, REFERENCE_INDEX_PATH) {
        Ok(path) => path,
        Err(error) => return json!({"ok":false,"error":error}),
    };
    let refs_dir = match isolated_storage_path(workspace_dir, root, ".aetheria/references") {
        Ok(path) => path,
        Err(error) => return json!({"ok":false,"error":error}),
    };
    let mut records = match read_records(&index_path) {
        Ok(records) => records,
        Err(error) => return json!({"ok":false,"error":error}),
    };

    let content_hash = compute_sha256_hex(&bytes);
    if let Some(existing) = records
        .iter()
        .find(|r| !r.hash.is_empty() && r.hash == content_hash)
    {
        return json!({"ok":true,"deduplicated":true,"reference":existing});
    }

    let id = crate::paths::gen_id("ref");
    let file_name = format!("{}.{}", id, ext);
    let dest = refs_dir.join(&file_name);
    if std::fs::create_dir_all(&refs_dir).is_err() || !crate::paths::contains_path(root, &dest) {
        return json!({"ok":false,"error":"Could not prepare isolated reference storage"});
    }
    if std::fs::write(&dest, &bytes).is_err() {
        return json!({"ok":false,"error":"Could not store reference"});
    }

    let name = args
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(
            source
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Reference"),
        )
        .to_string();
    let tags: Vec<String> = args
        .get("tags")
        .and_then(Value::as_array)
        .map(|tags| {
            tags.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let kind = args
        .get("kind")
        .and_then(Value::as_str)
        .and_then(|k| serde_json::from_value::<ReferenceKind>(json!(k)).ok())
        .unwrap_or_else(|| infer_reference_kind(&name, source_rel, &tags));

    let mut record = ReferenceRecord {
        id,
        name,
        path: format!(".aetheria/references/{file_name}"),
        notes: args
            .get("notes")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        tags,
        kind,
        hash: String::new(),
        width: 0,
        height: 0,
        frames: 0,
        colors: 0,
        palette: Vec::new(),
        silhouette: String::new(),
        aspect: 1.0,
        style: args
            .get("style")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        annotations: Vec::new(),
        related_assets: Vec::new(),
    };
    analyze_reference_bytes(&bytes, &mut record);

    records.push(record.clone());
    if let Err(error) = write_records(&index_path, &records) {
        let _ = std::fs::remove_file(dest);
        return json!({"ok":false,"error":error});
    }
    json!({"ok":true,"reference":record})
}

fn get_reference(workspace_dir: &str, root: &Path, args: &Value) -> Value {
    let key = args
        .get("id")
        .or_else(|| args.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let Some(key) = key else {
        return json!({"ok":false,"error":"id or name is required"});
    };
    let index_path = match isolated_storage_path(workspace_dir, root, REFERENCE_INDEX_PATH) {
        Ok(path) => path,
        Err(error) => return json!({"ok":false,"error":error}),
    };
    let records = match read_records(&index_path) {
        Ok(records) => records,
        Err(error) => return json!({"ok":false,"error":error}),
    };
    let Some(mut reference) = records
        .into_iter()
        .find(|r| r.id == key || r.name.eq_ignore_ascii_case(key))
    else {
        return json!({"ok":false,"error":"Reference not found"});
    };
    let path = match resolve_isolated_path(workspace_dir, &reference.path) {
        Ok(path) => path,
        Err(error) => return json!({"ok":false,"error":error}),
    };
    let Ok(canonical) = path.canonicalize() else {
        return json!({"ok":false,"error":"Stored reference file does not exist"});
    };
    if !crate::paths::contains_path(root, &canonical) || !canonical.is_file() {
        return json!({"ok":false,"error":"Stored reference must be a file inside the active workspace"});
    }
    let include_image = args
        .get("includeImage")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let mut vision_images: Vec<String> = Vec::new();
    let mut vision_labels: Vec<String> = Vec::new();
    if let Ok(bytes) = std::fs::read(&canonical) {
        let live_hash = compute_sha256_hex(&bytes);
        if live_hash != reference.hash {
            analyze_reference_bytes(&bytes, &mut reference);
        }
        if include_image && bytes.len() <= 4 * 1024 * 1024 {
            let ext = canonical
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let mime = match ext.as_str() {
                "png" => Some("image/png"),
                "jpg" | "jpeg" => Some("image/jpeg"),
                "webp" => Some("image/webp"),
                "gif" => Some("image/gif"),
                _ => None,
            };
            if let Some(m) = mime {
                vision_images.push(format!(
                    "data:{};base64,{}",
                    m,
                    BASE64_STANDARD.encode(&bytes)
                ));
                vision_labels.push(reference.name.clone());
            }
        }
    }
    let mut out = json!({"ok":true,"reference":reference});
    if !vision_images.is_empty() {
        out["_vision_images"] = json!(vision_images);
        out["_vision_image_labels"] = json!(vision_labels);
    }
    out
}

fn set_reference_info(workspace_dir: &str, root: &Path, args: &Value) -> Value {
    let key = args
        .get("id")
        .or_else(|| args.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let Some(key) = key else {
        return json!({"ok":false,"error":"id or name is required"});
    };
    let index_path = match isolated_storage_path(workspace_dir, root, REFERENCE_INDEX_PATH) {
        Ok(path) => path,
        Err(error) => return json!({"ok":false,"error":error}),
    };
    let mut records = match read_records(&index_path) {
        Ok(records) => records,
        Err(error) => return json!({"ok":false,"error":error}),
    };
    let Some(pos) = records
        .iter()
        .position(|r| r.id == key || r.name.eq_ignore_ascii_case(key))
    else {
        return json!({"ok":false,"error":"Reference not found"});
    };
    if let Some(new_name) = args
        .get("newName")
        .or_else(|| args.get("title"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        records[pos].name = new_name.to_string();
    }
    if let Some(notes) = args
        .get("notes")
        .or_else(|| args.get("description"))
        .and_then(Value::as_str)
        .map(str::trim)
    {
        records[pos].notes = (!notes.is_empty()).then(|| notes.to_string());
    }
    if let Some(tags) = args.get("tags").and_then(Value::as_array) {
        records[pos].tags = tags
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
    }
    if let Some(kind) = args
        .get("kind")
        .and_then(Value::as_str)
        .and_then(|k| serde_json::from_value::<ReferenceKind>(json!(k)).ok())
    {
        records[pos].kind = kind;
    }
    if let Some(style) = args.get("style").and_then(Value::as_str).map(str::trim) {
        records[pos].style = (!style.is_empty()).then(|| style.to_string());
    }
    let updated = records[pos].clone();
    if let Err(error) = write_records(&index_path, &records) {
        return json!({"ok":false,"error":error});
    }
    json!({"ok":true,"reference":updated})
}

/// Automatically scans `.aetheria/references/` for newly dropped images not yet recorded in the index.
pub(crate) fn rescan_workspace_references(
    workspace_dir: &str,
    ws_root: &Path,
) -> Result<Vec<ReferenceRecord>, String> {
    let index_path = isolated_storage_path(workspace_dir, ws_root, REFERENCE_INDEX_PATH)?;
    let refs_dir = isolated_storage_path(workspace_dir, ws_root, ".aetheria/references")?;
    let mut records = read_records(&index_path)?;
    if !refs_dir.is_dir() {
        return Ok(records);
    }
    let Ok(rd) = std::fs::read_dir(&refs_dir) else {
        return Ok(records);
    };
    let mut entries: Vec<_> = rd.filter_map(Result::ok).collect();
    entries.sort_by_key(|e| e.file_name());
    let mut changed = false;
    for entry in entries {
        let p = entry.path();
        if !p.is_file() || !crate::paths::contains_path(ws_root, &p) {
            continue;
        }
        let ext = p
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(
            ext.as_str(),
            "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg"
        ) {
            continue;
        }
        let rel = format!(
            ".aetheria/references/{}",
            p.file_name().and_then(|s| s.to_str()).unwrap_or("")
        );
        if records.iter().any(|r| r.path == rel) {
            continue;
        }
        let Ok(bytes) = std::fs::read(&p) else {
            continue;
        };
        if bytes.is_empty() {
            continue;
        }
        let content_hash = compute_sha256_hex(&bytes);
        if records
            .iter()
            .any(|r| !r.hash.is_empty() && r.hash == content_hash)
        {
            continue;
        }
        let stem = p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Reference");
        let name = stem.replace(['_', '-'], " ");
        let kind = infer_reference_kind(&name, &rel, &[]);
        let mut rec = ReferenceRecord {
            id: crate::paths::gen_id("ref"),
            name,
            path: rel,
            notes: None,
            tags: Vec::new(),
            kind,
            hash: String::new(),
            width: 0,
            height: 0,
            frames: 0,
            colors: 0,
            palette: Vec::new(),
            silhouette: String::new(),
            aspect: 1.0,
            style: None,
            annotations: Vec::new(),
            related_assets: Vec::new(),
        };
        analyze_reference_bytes(&bytes, &mut rec);
        records.push(rec);
        changed = true;
    }
    if changed {
        if let Some(parent) = index_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        write_records(&index_path, &records)?;
    }
    Ok(records)
}

pub(crate) fn isolated_storage_path(
    workspace_dir: &str,
    root: &Path,
    relative: &str,
) -> Result<std::path::PathBuf, String> {
    let path = resolve_isolated_path(workspace_dir, relative)?;
    if !crate::paths::contains_path(root, &path) {
        return Err("Reference storage must remain inside the active workspace".to_string());
    }
    Ok(path)
}

fn get_style_rules(workspace_dir: &str, root: &Path) -> Value {
    let path = match isolated_storage_path(workspace_dir, root, "ref/extracted/style.json") {
        Ok(path) => path,
        Err(error) => return json!({"ok":false,"error":error}),
    };
    match std::fs::metadata(&path) {
        Ok(metadata) if metadata.is_file() && metadata.len() <= MAX_STYLE_BYTES => {}
        Ok(_) => {
            return json!({"ok":false,"error":"Style rules file exceeds 1 MiB or is not a file"})
        }
        Err(error) => {
            return json!({"ok":false,"error":format!("Style rules unavailable: {error}")})
        }
    }
    match std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
    {
        Some(rules) => json!({"ok":true,"styleRules":rules}),
        None => json!({"ok":false,"error":"Style rules file is not valid JSON"}),
    }
}

pub(crate) fn read_records(path: &Path) -> Result<Vec<ReferenceRecord>, String> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("Could not read reference index: {error}")),
    };
    let parsed: StoredIndexFormat = serde_json::from_slice(&bytes)
        .map_err(|error| format!("Reference index is invalid: {error}"))?;
    let mut records = match parsed {
        StoredIndexFormat::LegacyArray(arr) => arr,
        StoredIndexFormat::Versioned { records, .. } => records,
    };
    for r in &mut records {
        if r.kind == ReferenceKind::Other {
            r.kind = infer_reference_kind(&r.name, &r.path, &r.tags);
        }
    }
    Ok(records)
}

pub(crate) fn write_records(path: &Path, records: &[ReferenceRecord]) -> Result<(), String> {
    let stored = StoredIndexFormat::Versioned {
        schema_version: 2,
        records: records.to_vec(),
    };
    let body = serde_json::to_vec_pretty(&stored).map_err(|e| e.to_string())?;
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, body).map_err(|e| format!("Could not write reference index: {e}"))?;
    std::fs::rename(&temp, path).map_err(|e| format!("Could not commit reference index: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reference_actions_round_trip_and_reject_escape() {
        let root = std::env::temp_dir().join(crate::paths::gen_id("refs-test"));
        std::fs::create_dir_all(&root).unwrap();
        let image = root.join("sample.png");
        std::fs::write(&image, b"image bytes").unwrap();
        let ws = root.to_string_lossy().to_string();
        let added = execute(
            &ws,
            "add_reference",
            &json!({"path":"sample.png","name":"Sample","tags":["hero"]}),
        );
        assert_eq!(added["ok"], true);
        let id = added["reference"]["id"].as_str().unwrap();
        let fetched = execute(&ws, "get_reference", &json!({"id":id}));
        assert_eq!(fetched["reference"]["name"], "Sample");
        assert_eq!(fetched["reference"]["kind"], "character");
        assert!(fetched["_vision_images"]
            .as_array()
            .is_some_and(|a| !a.is_empty()));

        let updated = execute(
            &ws,
            "set_reference_info",
            &json!({"id": id, "newName": "Renamed Hero", "notes": "Updated silhouette rule", "tags": ["hero", "idle"]}),
        );
        assert_eq!(updated["ok"], true);
        assert_eq!(updated["reference"]["name"], "Renamed Hero");
        assert_eq!(updated["reference"]["notes"], "Updated silhouette rule");

        assert_eq!(
            execute(&ws, "add_reference", &json!({"path":"../outside.png"}))["ok"],
            false
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
