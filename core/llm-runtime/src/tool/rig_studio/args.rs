//! Shared JSON argument helpers.
use serde_json::Value;
use std::path::Path;

pub(crate) fn forma_str_arg<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub(crate) fn forma_write_workspace_file(out_abs: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = out_abs.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(out_abs, bytes).map_err(|e| e.to_string())
}
