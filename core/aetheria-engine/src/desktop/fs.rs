//! Desktop file system tree & workspace CRUD operations (tree, read, write, mkdir, delete, rename, binary read).

pub use super::fs_shell::{
    copy_dir_recursive, handle_backup_folder, handle_open_path, handle_pick_folder,
    handle_read_clipboard_image,
};

use super::workspace::{check_allowed_path, get_active_workspace_root};
use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use base64::Engine as _;
use serde_json::{json, Value};
use std::path::Path;

fn is_binary_ext(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "pdf"
            | "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "bmp"
            | "ico"
            | "wav"
            | "mp3"
            | "ogg"
            | "m4a"
            | "aac"
            | "flac"
            | "mp4"
            | "mov"
            | "webm"
            | "avi"
            | "mkv"
            | "xlsx"
            | "xls"
            | "docx"
            | "doc"
            | "pptx"
            | "ppt"
            | "zip"
    )
}

pub fn build_tree_recursive(dir: &Path, depth: usize) -> Vec<Value> {
    if depth > 6 {
        return Vec::new();
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs = Vec::new();
    let mut files = Vec::new();

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.')
            || name.starts_with("~$")
            || matches!(
                name.as_str(),
                "node_modules" | "dist" | "build" | "__pycache__" | ".git" | "target"
            )
        {
            continue;
        }
        let full_path = entry.path();
        let full_str = full_path.to_string_lossy().to_string();
        if let Ok(ft) = entry.file_type() {
            if ft.is_dir() {
                let children = build_tree_recursive(&full_path, depth + 1);
                dirs.push((
                    name.to_lowercase(),
                    json!({
                        "name": name,
                        "path": full_str,
                        "type": "directory",
                        "children": children
                    }),
                ));
            } else if ft.is_file() {
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                let ext = full_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| format!(".{}", e.to_lowercase()))
                    .unwrap_or_default();
                files.push((
                    name.to_lowercase(),
                    json!({
                        "name": name,
                        "path": full_str,
                        "type": "file",
                        "size": size,
                        "ext": ext
                    }),
                ));
            }
        }
    }

    dirs.sort_by(|a, b| a.0.cmp(&b.0));
    files.sort_by(|a, b| a.0.cmp(&b.0));

    dirs.into_iter()
        .map(|(_, v)| v)
        .chain(files.into_iter().map(|(_, v)| v))
        .collect()
}

fn forbidden_desktop_resp(err: String) -> Response {
    (StatusCode::FORBIDDEN, Json(json!({ "error": err }))).into_response()
}

pub async fn handle_folder_tree(Json(body): Json<Value>) -> Response {
    let folder_path = body
        .get("folderPath")
        .or_else(|| body.get("path"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if folder_path.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "folderPath is required" })),
        )
            .into_response();
    }
    let allowed = match check_allowed_path(Path::new(folder_path)) {
        Ok(p) => p,
        Err(e) => return forbidden_desktop_resp(e),
    };
    let folder_name = allowed
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(folder_path)
        .to_string();
    let allowed_clone = allowed.clone();
    let tree = tokio::task::spawn_blocking(move || build_tree_recursive(&allowed_clone, 0))
        .await
        .unwrap_or_default();
    Json(json!({
        "tree": tree,
        "folderName": folder_name,
        "folderPath": allowed.to_string_lossy()
    }))
    .into_response()
}

pub async fn handle_read_file(Json(body): Json<Value>) -> Response {
    let fp = body
        .get("filePath")
        .or_else(|| body.get("path"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let path = match check_allowed_path(Path::new(fp)) {
        Ok(p) => p,
        Err(e) => return forbidden_desktop_resp(e),
    };
    if is_binary_ext(&path) {
        match tokio::fs::read(&path).await {
            Ok(bytes) => {
                let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                Json(json!({ "content": b64, "encoding": "base64" })).into_response()
            }
            Err(e) => Json(json!({ "error": e.to_string() })).into_response(),
        }
    } else {
        match tokio::fs::read_to_string(&path).await {
            Ok(txt) => Json(json!({ "content": txt, "encoding": "utf-8" })).into_response(),
            Err(e) => Json(json!({ "error": e.to_string() })).into_response(),
        }
    }
}

pub async fn handle_write_file(Json(body): Json<Value>) -> Response {
    let fp = body
        .get("filePath")
        .or_else(|| body.get("path"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let content = body.get("content").and_then(|v| v.as_str()).unwrap_or("");
    let path = match check_allowed_path(Path::new(fp)) {
        Ok(p) => p,
        Err(e) => return forbidden_desktop_resp(e),
    };
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
    }
    let ws_root = get_active_workspace_root().unwrap_or_else(|| {
        path.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| {
                std::env::current_dir()
                    .map(|c| c.to_string_lossy().to_string())
                    .unwrap_or_default()
            })
    });
    crate::files::capture_baseline_before_write(&ws_root, &path.to_string_lossy());

    let write_bytes = if content.starts_with("data:") && content.contains(";base64,") {
        content.split_once(";base64,").and_then(|(_, b64)| {
            base64::engine::general_purpose::STANDARD
                .decode(b64.trim())
                .ok()
        })
    } else if is_binary_ext(&path) || content.starts_with("UEsDB") || content.starts_with("JVBER") {
        base64::engine::general_purpose::STANDARD
            .decode(content.trim())
            .ok()
    } else {
        None
    };

    let final_res = if let Some(bytes) = write_bytes {
        tokio::fs::write(&path, bytes).await
    } else {
        tokio::fs::write(&path, content).await
    };

    match final_res {
        Ok(_) => {
            crate::session::message::emit_event(
                &ws_root,
                "file.edited",
                json!({ "file": path.to_string_lossy() }),
            );
            Json(json!({ "success": true })).into_response()
        }
        Err(e) => Json(json!({ "error": e.to_string() })).into_response(),
    }
}

pub async fn handle_create_folder(Json(body): Json<Value>) -> Response {
    let fp = body
        .get("folderPath")
        .or_else(|| body.get("path"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let path = match check_allowed_path(Path::new(fp)) {
        Ok(p) => p,
        Err(e) => return forbidden_desktop_resp(e),
    };
    match tokio::fs::create_dir_all(&path).await {
        Ok(_) => Json(json!({ "success": true })).into_response(),
        Err(e) => Json(json!({ "error": e.to_string() })).into_response(),
    }
}

pub async fn handle_delete_path(Json(body): Json<Value>) -> Response {
    let tp = body
        .get("targetPath")
        .or_else(|| body.get("path"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let path = match check_allowed_path(Path::new(tp)) {
        Ok(p) => p,
        Err(e) => return forbidden_desktop_resp(e),
    };
    let is_dir = tokio::fs::metadata(&path)
        .await
        .map(|m| m.is_dir())
        .unwrap_or(false);
    let res = if is_dir {
        tokio::fs::remove_dir_all(&path).await
    } else {
        tokio::fs::remove_file(&path).await
    };
    match res {
        Ok(_) => {
            if let Some(ws_root) = get_active_workspace_root() {
                crate::files::remove_baseline_for_path(&ws_root, &path.to_string_lossy());
            }
            Json(json!({ "success": true })).into_response()
        }
        Err(e) => Json(json!({ "error": e.to_string() })).into_response(),
    }
}

pub async fn handle_rename_path(Json(body): Json<Value>) -> Response {
    let old_p = body.get("oldPath").and_then(|v| v.as_str()).unwrap_or("");
    let new_p = body.get("newPath").and_then(|v| v.as_str()).unwrap_or("");
    let old_path = match check_allowed_path(Path::new(old_p)) {
        Ok(p) => p,
        Err(e) => return forbidden_desktop_resp(e),
    };
    let new_path = match check_allowed_path(Path::new(new_p)) {
        Ok(p) => p,
        Err(e) => return forbidden_desktop_resp(e),
    };
    match tokio::fs::rename(&old_path, &new_path).await {
        Ok(_) => Json(json!({ "success": true })).into_response(),
        Err(e) => Json(json!({ "error": e.to_string() })).into_response(),
    }
}

pub async fn handle_read_binary(Json(body): Json<Value>) -> Response {
    let fp = body
        .get("filePath")
        .or_else(|| body.get("path"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let path = match check_allowed_path(Path::new(fp)) {
        Ok(p) => p,
        Err(e) => return forbidden_desktop_resp(e),
    };
    match tokio::fs::read(&path).await {
        Ok(bytes) => {
            let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
            Json(json!({ "success": true, "base64": b64 })).into_response()
        }
        Err(e) => Json(json!({ "error": e.to_string() })).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::workspace::{
        restore_active_workspace_root_for_test, set_active_workspace_root, test_workspace_lock,
    };

    #[tokio::test]
    async fn desktop_fs_handlers_reject_outside_paths_without_mutating_active_workspace() {
        let _ws_guard = test_workspace_lock().lock().await;
        let prev_root = get_active_workspace_root();
        let base = std::env::temp_dir().join(format!("aetheria_fs_iso_{}", crate::paths::now_ms()));
        let ws = base.join("ws_active");
        let outside_dir = base.join("outside");
        let _ = std::fs::create_dir_all(&ws);
        let _ = std::fs::create_dir_all(&outside_dir);
        let outside_file = outside_dir.join("secret.txt");
        let _ = std::fs::write(&outside_file, "TOP_SECRET");

        set_active_workspace_root(&ws.to_string_lossy());
        let before_root = get_active_workspace_root();

        let tree_resp = handle_folder_tree(Json(json!({
            "folderPath": outside_dir.to_string_lossy()
        })))
        .await;
        assert_eq!(tree_resp.status(), StatusCode::FORBIDDEN);
        assert_eq!(get_active_workspace_root(), before_root);

        let read_resp = handle_read_file(Json(json!({
            "directory": outside_dir.to_string_lossy(),
            "filePath": outside_file.to_string_lossy()
        })))
        .await;
        assert_eq!(read_resp.status(), StatusCode::FORBIDDEN);
        assert_eq!(get_active_workspace_root(), before_root);

        let write_resp = handle_write_file(Json(json!({
            "workspacePath": outside_dir.to_string_lossy(),
            "filePath": outside_file.to_string_lossy(),
            "content": "OVERWRITTEN"
        })))
        .await;
        assert_eq!(write_resp.status(), StatusCode::FORBIDDEN);
        assert_eq!(get_active_workspace_root(), before_root);
        assert_eq!(
            std::fs::read_to_string(&outside_file).unwrap(),
            "TOP_SECRET"
        );

        restore_active_workspace_root_for_test(prev_root);
        let _ = std::fs::remove_dir_all(&base);
    }
}
