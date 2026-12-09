//! Workspace Path Isolation Guard for all filesystem tools.
//!
//! Ensures every resolved relative/absolute path stays strictly inside the active workspace directory.

use crate::paths::contains_path;
use std::path::{Path, PathBuf};

pub fn resolve_isolated_path(workspace_dir: &str, raw_file: &str) -> Result<PathBuf, String> {
    let ws_buf = if workspace_dir.trim().is_empty() {
        if let Some(active) = crate::desktop::get_active_workspace_root() {
            PathBuf::from(active)
        } else {
            let scratch = crate::paths::aetheria_dot_dir().join("scratch");
            let _ = std::fs::create_dir_all(&scratch);
            scratch
        }
    } else {
        PathBuf::from(workspace_dir)
    };
    let base = ws_buf.as_path();
    let mut clean_raw = raw_file.trim();

    // Deduplicate redundant "workspace/" or "workspace\" prefix when base already ends in "workspace"
    let base_is_workspace = base
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.eq_ignore_ascii_case("workspace"))
        .unwrap_or(false);

    if base_is_workspace {
        while clean_raw.starts_with("workspace/") || clean_raw.starts_with("workspace\\") {
            clean_raw = &clean_raw["workspace/".len()..];
        }
        while clean_raw.starts_with("./workspace/") || clean_raw.starts_with(".\\workspace\\") {
            clean_raw = &clean_raw["./workspace/".len()..];
        }
    }

    let candidate = Path::new(clean_raw);
    let resolved = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        let mut clean_norm = clean_raw.replace('\\', "/");
        while let Some(stripped) = clean_norm.strip_prefix("./") {
            clean_norm = stripped.to_string();
        }
        let trimmed_norm = clean_norm.trim_start_matches('/');
        if is_film_artifact_rel(trimmed_norm) {
            if let Some(film_root) =
                crate::film::project_registry::resolve_active_project_or_film_root(base)
            {
                if contains_path(base, &film_root) {
                    film_root.join(trimmed_norm)
                } else {
                    base.join(clean_raw)
                }
            } else {
                base.join(clean_raw)
            }
        } else {
            base.join(clean_raw)
        }
    };
    if !contains_path(base, &resolved) {
        return Err(format!(
            "Project Folder Isolation Error: '{}' is outside the active project folder '{}'",
            raw_file,
            base.display()
        ));
    }
    Ok(resolved)
}

fn is_film_artifact_rel(norm_rel: &str) -> bool {
    let lower = norm_rel.to_ascii_lowercase();
    if lower == "scene.json"
        || lower == "rig-film.json"
        || lower == "construction.json"
        || lower == "rig.json"
        || lower == "motion.json"
        || lower == "material.json"
        || lower == "film.json"
        || lower == "index.html"
        || lower == "story.json"
        || lower == "kit.json"
        || lower == "microstock/manifest.json"
        || lower == ".aetheria/preview"
    {
        return true;
    }
    ["audio/", "output/", "script/", "img/", "images/", ".aetheria/preview/"]
        .iter()
        .any(|prefix| lower.starts_with(prefix))
}

/// Computes the workspace-relative `resolvedPath` and optional active `filmRoot` for tool outputs.
pub fn resolve_film_display_info(workspace_dir: &str, resolved: &Path) -> (String, Option<String>) {
    let ws = Path::new(workspace_dir);
    let resolved_rel = resolved
        .strip_prefix(ws)
        .ok()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| resolved.to_string_lossy().replace('\\', "/"));

    let film_root = crate::film::project_registry::resolve_active_project_or_film_root(ws)
        .and_then(|root| root.strip_prefix(ws).ok().map(|p| p.to_path_buf()))
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .filter(|s| !s.is_empty());

    (resolved_rel, film_root)
}

pub fn resolve_writable_isolated_path(
    workspace_dir: &str,
    raw_file: &str,
) -> Result<PathBuf, String> {
    resolve_isolated_path(workspace_dir, raw_file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resolve_isolated_path_deduplicates_workspace_prefix() {
        let ws = "E:\\JS\\ArunakiNexus\\workspace";

        let p1 = resolve_isolated_path(ws, "workspace/src/Root.tsx").unwrap();
        assert_eq!(
            p1,
            PathBuf::from("E:\\JS\\ArunakiNexus\\workspace\\src\\Root.tsx")
        );

        let p2 = resolve_isolated_path(ws, "workspace\\src\\Root.tsx").unwrap();
        assert_eq!(
            p2,
            PathBuf::from("E:\\JS\\ArunakiNexus\\workspace\\src\\Root.tsx")
        );

        let p3 = resolve_isolated_path(ws, "src/Root.tsx").unwrap();
        assert_eq!(
            p3,
            PathBuf::from("E:\\JS\\ArunakiNexus\\workspace\\src\\Root.tsx")
        );

        let p4 = resolve_isolated_path(ws, "./workspace/src/Root.tsx").unwrap();
        assert_eq!(
            p4,
            PathBuf::from("E:\\JS\\ArunakiNexus\\workspace\\src\\Root.tsx")
        );
    }

    #[test]
    fn test_film_artifacts_resolve_into_active_project_subfolder() {
        let dir = std::env::temp_dir().join(format!("aetheria_pg_film_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let proj =
            crate::film::project_registry::create_studio_project(&dir, "Globe Hero").unwrap();
        let ws = dir.to_string_lossy().to_string();

        let scene_p = resolve_isolated_path(&ws, "script/scene1.js").unwrap();
        assert_eq!(
            scene_p,
            dir.join("projects")
                .join(&proj.id)
                .join("script")
                .join("scene1.js")
        );

        let html_p = resolve_isolated_path(&ws, "./index.html").unwrap();
        assert_eq!(
            html_p,
            dir.join("projects").join(&proj.id).join("index.html")
        );

        let prev_p = resolve_isolated_path(&ws, ".aetheria/preview/preview_0.jpg").unwrap();
        assert_eq!(
            prev_p,
            dir.join("projects")
                .join(&proj.id)
                .join(".aetheria")
                .join("preview")
                .join("preview_0.jpg")
        );

        let active_ptr_p = resolve_isolated_path(&ws, ".aetheria/active-project.json").unwrap();
        assert_eq!(
            active_ptr_p,
            dir.join(".aetheria").join("active-project.json")
        );

        let ref_p = resolve_isolated_path(&ws, "ref/ref_report.md").unwrap();
        assert_eq!(ref_p, dir.join("ref").join("ref_report.md"));

        let (rel, film_root) = resolve_film_display_info(&ws, &scene_p);
        assert_eq!(rel, format!("projects/{}/script/scene1.js", proj.id));
        assert_eq!(
            film_root.as_deref(),
            Some(format!("projects/{}", proj.id).as_str())
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
