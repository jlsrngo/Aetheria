//! Workspace document change tracking and baseline review lifecycle.

use crate::file_text_extract::is_binary_doc_ext;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

pub static DOCUMENT_CHANGES: OnceLock<Mutex<HashMap<String, (String, String, u64)>>> =
    OnceLock::new();

pub(crate) fn is_ignored_change_path(rel_path: &str) -> bool {
    let norm = rel_path.replace('\\', "/");
    let trimmed = norm.trim_start_matches("./").trim_start_matches('/');
    if trimmed.is_empty()
        || trimmed.starts_with('.')
        || trimmed.starts_with("~$")
        || trimmed.contains("/.")
        || trimmed.contains("/~$")
        || trimmed.ends_with(".__new__")
    {
        return true;
    }
    let fname = Path::new(trimmed)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(trimmed);
    if fname.starts_with('.') || fname.starts_with("~$") || fname.ends_with(".__new__") {
        return true;
    }
    let ext = Path::new(fname)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "py" | "ps1" | "sh" | "bat" | "cmd" | "bak" | "tmp"
    )
}

pub fn ensure_workspace_baseline(_base_dir: &Path) {
    // Baseline auto-spawning removed
}

pub fn capture_baseline_before_write(_workspace_dir: &str, _file: &str) {
    // Baseline auto-spawning removed
}

pub fn remove_baseline_for_path(workspace_dir: &str, file: &str) {
    if workspace_dir.trim().is_empty() {
        return;
    }
    let base = Path::new(workspace_dir);
    let rel = normalize_rel_file(base, file);
    remove_document_change(&rel);
}

pub fn record_document_change(workspace_dir: &str, file: &str, before: &str, after: &str) {
    if is_ignored_change_path(file) {
        return;
    }
    capture_baseline_before_write(workspace_dir, file);

    let base = Path::new(workspace_dir);
    let rel = if !workspace_dir.trim().is_empty() {
        normalize_rel_file(base, file)
    } else {
        file.replace('\\', "/")
    };

    if !is_binary_doc_ext(Path::new(&rel)) {
        let store = DOCUMENT_CHANGES.get_or_init(|| Mutex::new(HashMap::new()));
        if let Ok(mut lock) = store.lock() {
            lock.insert(
                rel.clone(),
                (
                    before.to_string(),
                    after.to_string(),
                    crate::paths::now_ms(),
                ),
            );
        }
    }
}

pub(crate) fn normalize_rel_file(base_dir: &Path, raw: &str) -> String {
    let base_norm = base_dir
        .to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_string();
    let raw_norm = raw.replace('\\', "/");
    let raw_lower = raw_norm.to_ascii_lowercase();
    let prefix_lower = format!("{}/", base_norm.to_ascii_lowercase());
    let rel = if raw_lower.starts_with(&prefix_lower) {
        &raw_norm[prefix_lower.len()..]
    } else {
        raw_norm.as_str()
    };
    rel.trim_start_matches("./")
        .trim_start_matches('/')
        .to_string()
}

pub fn remove_document_change(file: &str) {
    let store = DOCUMENT_CHANGES.get_or_init(|| Mutex::new(HashMap::new()));
    let norm_target = file.replace('\\', "/");
    let fname_target = Path::new(&norm_target)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&norm_target)
        .to_ascii_lowercase();
    if let Ok(mut lock) = store.lock() {
        lock.retain(|k, _| {
            let k_norm = k.replace('\\', "/");
            let k_fname = Path::new(&k_norm)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&k_norm)
                .to_ascii_lowercase();
            !k_norm.eq_ignore_ascii_case(&norm_target) && k_fname != fname_target
        });
    }
}
