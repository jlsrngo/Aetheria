use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::film_project::schema::{
    FilmRenderMode, LoadedFilmBundle, RenderConfigSchema, ShotSchema,
};
use super::film_project::validator::{is_safe_doc_id, resolve_project_doc_path};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ShotRenderCacheItem {
    pub scene_id: String,
    pub shot_id: String,
    pub content_hash: String,
    pub cache_rel_path: String,
    pub cache_hit: bool,
    pub needs_render: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PartialRenderPlan {
    pub mode: FilmRenderMode,
    pub total_target_shots: usize,
    pub cache_hits: usize,
    pub rendered_shots_needed: usize,
    pub items: Vec<ShotRenderCacheItem>,
}

fn hash_optional_asset_file(hasher: &mut Sha256, project_dir: &Path, rel_path: &str) {
    hasher.update(rel_path.as_bytes());
    if let Ok(abs) = resolve_project_doc_path(project_dir, rel_path) {
        if let Ok(bytes) = std::fs::read(&abs) {
            hasher.update(&(bytes.len() as u64).to_le_bytes());
            hasher.update(&bytes);
            return;
        }
    }
    hasher.update(b"<missing>");
}

/// Computes a deterministic SHA-256 content key covering shot JSON, referenced scripts/assets on
/// disk, and target render configuration (fps/resolution/codec/qualityPreset).
pub fn compute_shot_render_hash(
    project_dir: &Path,
    shot: &ShotSchema,
    render_config: &RenderConfigSchema,
) -> String {
    let mut hasher = Sha256::new();
    let mut normalized_shot = shot.clone();
    normalized_shot.render_cache_hash = None;
    normalized_shot.updated_at.clear();

    if let Ok(shot_bytes) = serde_json::to_vec(&normalized_shot) {
        hasher.update(&shot_bytes);
    }
    for eng_id in &normalized_shot.selected_engines {
        hasher.update(eng_id.as_bytes());
    }
    if let Some(ref ext) = normalized_shot
        .universal_motion
        .as_ref()
        .and_then(|u| u.extensions.as_ref())
    {
        if let Ok(ext_bytes) = serde_json::to_vec(ext) {
            hasher.update(&ext_bytes);
        }
    }
    if let Some(ref mref) = shot.motion_ref {
        hash_optional_asset_file(&mut hasher, project_dir, mref);
    }
    if let Some(ref href) = shot.html_scene_script {
        hash_optional_asset_file(&mut hasher, project_dir, href);
    }

    hasher.update(&render_config.width.to_le_bytes());
    hasher.update(&render_config.height.to_le_bytes());
    hasher.update(&render_config.fps.to_le_bytes());
    hasher.update(render_config.codec.as_bytes());
    hasher.update(render_config.quality_preset.as_bytes());

    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{:02x}", b)).collect()
}

/// Returns an isolated `.aetheria/render-cache/<shot_id>_<prefix>.mp4` path inside `project_dir`.
pub fn shot_cache_rel_path(shot_id: &str, hash: &str) -> Result<String, String> {
    if !is_safe_doc_id(shot_id) {
        return Err(format!("[PERIKSA] shotId cache tidak aman: '{shot_id}'"));
    }
    let prefix: String = hash.chars().take(16).collect();
    Ok(format!(".aetheria/render-cache/{shot_id}_{prefix}.mp4"))
}

pub fn write_shot_cache_artifact(
    project_dir: &Path,
    shot_id: &str,
    hash: &str,
    bytes: &[u8],
) -> Result<PathBuf, String> {
    let rel = shot_cache_rel_path(shot_id, hash)?;
    let full = resolve_project_doc_path(project_dir, &rel)?;
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Gagal membuat dir cache '{}': {e}", parent.display()))?;
    }
    std::fs::write(&full, bytes)
        .map_err(|e| format!("Gagal menyimpan cache shot '{}': {e}", full.display()))?;
    Ok(full)
}

/// Plans partial rendering for `Preview`, `Shot`, `Scene`, or `FullFilm` using shot-level content hashes.
pub fn plan_partial_film_render(
    project_dir: &Path,
    bundle: &LoadedFilmBundle,
    mode: FilmRenderMode,
    target_shot_id: Option<&str>,
    target_scene_id: Option<&str>,
) -> Result<PartialRenderPlan, String> {
    let mut items = Vec::new();
    let mut cache_hits = 0usize;
    let mut rendered_shots_needed = 0usize;

    for shot in &bundle.shots {
        let include = match mode {
            FilmRenderMode::Shot => target_shot_id == Some(shot.id.as_str()),
            FilmRenderMode::Scene => target_scene_id == Some(shot.scene_id.as_str()),
            FilmRenderMode::Preview | FilmRenderMode::FullFilm => true,
        };
        if !include {
            continue;
        }
        let hash = compute_shot_render_hash(project_dir, shot, &bundle.render_config);
        let rel = shot_cache_rel_path(&shot.id, &hash)?;
        let abs = resolve_project_doc_path(project_dir, &rel)?;
        let hit = bundle.render_config.partial_render_enabled
            && mode != FilmRenderMode::Preview
            && abs.is_file()
            && std::fs::metadata(&abs)
                .map(|m| m.len() > 0)
                .unwrap_or(false);
        if hit {
            cache_hits += 1;
        } else {
            rendered_shots_needed += 1;
        }
        items.push(ShotRenderCacheItem {
            scene_id: shot.scene_id.clone(),
            shot_id: shot.id.clone(),
            content_hash: hash,
            cache_rel_path: rel,
            cache_hit: hit,
            needs_render: !hit,
        });
    }

    Ok(PartialRenderPlan {
        mode,
        total_target_shots: items.len(),
        cache_hits,
        rendered_shots_needed,
        items,
    })
}

/// Removes stale `.mp4` files inside `.aetheria/render-cache` not matching `active_hashes`.
pub fn prune_stale_shot_cache(
    project_dir: &Path,
    keep_rel_paths: &[String],
) -> Result<usize, String> {
    let cache_dir = resolve_project_doc_path(project_dir, ".aetheria/render-cache")?;
    if !cache_dir.is_dir() {
        return Ok(0);
    }
    let mut removed = 0usize;
    let entries = std::fs::read_dir(&cache_dir)
        .map_err(|e| format!("Gagal membaca cache dir '{}': {e}", cache_dir.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            let rel = path
                .strip_prefix(project_dir)
                .ok()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            if !keep_rel_paths.contains(&rel) && std::fs::remove_file(&path).is_ok() {
                removed += 1;
            }
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::film_project::tests::sample_two_scene_four_shot_bundle;

    #[test]
    fn partial_render_hits_unchanged_shots_and_invalidates_only_edited_shot() {
        let dir = std::env::temp_dir().join("aetheria_fp_render_cache_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut bundle = sample_two_scene_four_shot_bundle();
        let initial_plan =
            plan_partial_film_render(&dir, &bundle, FilmRenderMode::FullFilm, None, None).unwrap();
        assert_eq!(initial_plan.total_target_shots, 4);
        assert_eq!(initial_plan.rendered_shots_needed, 4);

        // Simulate completed cache write for all 4 shots
        for item in &initial_plan.items {
            write_shot_cache_artifact(&dir, &item.shot_id, &item.content_hash, b"MP4_CACHE_OK")
                .unwrap();
        }

        // Modify only Shot 2 duration
        bundle.shots[1].duration_sec += 1.0;
        let second_plan =
            plan_partial_film_render(&dir, &bundle, FilmRenderMode::FullFilm, None, None).unwrap();
        assert_eq!(second_plan.cache_hits, 3);
        assert_eq!(second_plan.rendered_shots_needed, 1);
        assert!(second_plan.items[1].needs_render);
        assert!(second_plan.items[0].cache_hit);

        let keep: Vec<String> = second_plan
            .items
            .iter()
            .map(|i| i.cache_rel_path.clone())
            .collect();
        let pruned = prune_stale_shot_cache(&dir, &keep).unwrap();
        assert_eq!(pruned, 1);

        let base_hash = compute_shot_render_hash(&dir, &bundle.shots[0], &bundle.render_config);
        bundle.shots[0]
            .selected_engines
            .push("engine.physics_rapier".to_string());
        let after_engine_hash =
            compute_shot_render_hash(&dir, &bundle.shots[0], &bundle.render_config);
        assert_ne!(
            base_hash, after_engine_hash,
            "selected_engines must invalidate shot hash"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
