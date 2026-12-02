//! Workspace-local visual reference library and extracted style-rule reader.

use crate::paths::resolve_workspace_root;
use crate::tool::path_guard::resolve_isolated_path;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;

const INDEX_PATH: &str = ".aetheria/reference-library.json";
const MAX_STYLE_BYTES: u64 = 1_048_576;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct ReferenceRecord {
    id: String,
    name: String,
    path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    notes: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
}

fn definitions() -> [Value; 3] {
    [
        json!({"type":"function","function":{"name":"add_reference","description":"Copy a workspace image into the workspace-local reference library and record optional notes/tags.","parameters":{"type":"object","properties":{"path":{"type":"string","description":"Workspace-relative image path"},"name":{"type":"string"},"notes":{"type":"string"},"tags":{"type":"array","items":{"type":"string"}}},"required":["path"]}}}),
        json!({"type":"function","function":{"name":"get_reference","description":"Get one reference-library record by ID or name.","parameters":{"type":"object","properties":{"id":{"type":"string"},"name":{"type":"string"}}}}}),
        json!({"type":"function","function":{"name":"get_style_rules","description":"Read extracted project reference style rules from ref/extracted/style.json.","parameters":{"type":"object","properties":{}}}}),
    ]
}

pub fn tool_definitions() -> [Value; 3] {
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

    let index_path = match isolated_storage_path(workspace_dir, root, INDEX_PATH) {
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
    let id = crate::paths::gen_id("ref");
    let file_name = format!("{}.{}", id, ext);
    let dest = refs_dir.join(&file_name);
    if std::fs::create_dir_all(&refs_dir).is_err() || !crate::paths::contains_path(root, &dest) {
        return json!({"ok":false,"error":"Could not prepare isolated reference storage"});
    }
    if let Err(error) = std::fs::write(&dest, bytes) {
        return json!({"ok":false,"error":format!("Could not store reference: {error}")});
    }
    let record = ReferenceRecord {
        id,
        name: args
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
            .to_string(),
        path: format!(".aetheria/references/{file_name}"),
        notes: args
            .get("notes")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        tags: args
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
            .unwrap_or_default(),
    };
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
    let index_path = match isolated_storage_path(workspace_dir, root, INDEX_PATH) {
        Ok(path) => path,
        Err(error) => return json!({"ok":false,"error":error}),
    };
    let records = match read_records(&index_path) {
        Ok(records) => records,
        Err(error) => return json!({"ok":false,"error":error}),
    };
    let Some(reference) = records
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
    json!({"ok":true,"reference":reference})
}

fn isolated_storage_path(workspace_dir: &str, root: &Path, relative: &str) -> Result<std::path::PathBuf, String> {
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

fn read_records(path: &Path) -> Result<Vec<ReferenceRecord>, String> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("Could not read reference index: {error}")),
    };
    serde_json::from_slice(&bytes).map_err(|error| format!("Reference index is invalid: {error}"))
}

fn write_records(path: &Path, records: &[ReferenceRecord]) -> Result<(), String> {
    let body = serde_json::to_vec_pretty(records).map_err(|e| e.to_string())?;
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
        assert_eq!(
            execute(&ws, "add_reference", &json!({"path":"../outside.png"}))["ok"],
            false
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
