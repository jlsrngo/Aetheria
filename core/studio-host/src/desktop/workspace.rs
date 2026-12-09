//! Desktop active workspace tracking and security path checking.

use crate::paths::{contains_path, normalize_workspace_path};
pub use crate::paths::{
    ensure_workspace_scaffold, get_active_workspace_root, set_active_workspace_root,
    WORKSPACE_SUBDIRS,
};
use axum::{response::IntoResponse, Json};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub async fn handle_init_workspace(Json(payload): Json<Value>) -> impl IntoResponse {
    let raw = payload
        .get("folderPath")
        .or_else(|| payload.get("directory"))
        .or_else(|| payload.get("path"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();

    if raw.is_empty() {
        return Json(json!({ "ok": false, "error": "folderPath is required" }));
    }

    let norm = normalize_workspace_path(raw);
    let path = Path::new(&norm);
    if !path.is_dir() {
        return Json(json!({ "ok": false, "error": "Workspace folder does not exist" }));
    }

    let created = ensure_workspace_scaffold(path);
    set_active_workspace_root(&norm);
    Json(json!({
        "ok": true,
        "workspace": norm,
        "subdirs": WORKSPACE_SUBDIRS,
        "created": created
    }))
}

pub fn check_allowed_path(target: &Path) -> Result<PathBuf, String> {
    if let Some(root) = get_active_workspace_root() {
        let root_path = Path::new(&root);
        let resolved = if target.is_relative() {
            root_path.join(target)
        } else {
            target.to_path_buf()
        };
        if !contains_path(root_path, &resolved) {
            return Err(format!(
                "Security: Access denied for path outside active workspace: {}",
                target.display()
            ));
        }
        Ok(resolved)
    } else {
        Err("Access Denied: No active project workspace is open".to_string())
    }
}

#[cfg(test)]
pub(crate) fn test_workspace_lock() -> &'static tokio::sync::Mutex<()> {
    static TEST_WS_LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    TEST_WS_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

#[cfg(test)]
pub(crate) fn restore_active_workspace_root_for_test(prev: Option<String>) {
    crate::paths::restore_active_workspace_root(prev);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ensure_workspace_scaffold_creates_standard_subdirs_and_skips_engine_root() {
        let tmp =
            std::env::temp_dir().join(format!("aetheria_ws_scaffold_{}", crate::paths::now_ms()));
        let _ = std::fs::create_dir_all(&tmp);

        let created = ensure_workspace_scaffold(&tmp);
        assert_eq!(created.len(), WORKSPACE_SUBDIRS.len());
        for sub in WORKSPACE_SUBDIRS {
            assert!(tmp.join(sub).is_dir(), "Missing scaffold subdir {}", sub);
        }

        // Calling a second time is idempotent
        assert!(ensure_workspace_scaffold(&tmp).is_empty());

        // Engine root guard skips creation
        assert!(ensure_workspace_scaffold(&crate::paths::project_root()).is_empty());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn test_check_allowed_path_fails_closed_without_workspace_and_isolates_roots() {
        let _ws_guard = test_workspace_lock().lock().await;
        let prev = get_active_workspace_root();

        restore_active_workspace_root_for_test(None);
        assert!(check_allowed_path(Path::new("C:\\Windows\\win.ini")).is_err());

        let tmp =
            std::env::temp_dir().join(format!("aetheria_check_path_ws_{}", crate::paths::now_ms()));
        let _ = std::fs::create_dir_all(&tmp);
        set_active_workspace_root(&tmp.to_string_lossy());

        assert!(check_allowed_path(&tmp.join("inside.txt")).is_ok());
        assert!(check_allowed_path(&tmp.join("..").join("outside.txt")).is_err());

        restore_active_workspace_root_for_test(prev);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
