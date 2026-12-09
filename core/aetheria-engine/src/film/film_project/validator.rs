use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::schema::{AudioTrackKind, LoadedFilmBundle, FILM_SCHEMA_VERSION};

/// Returns true when `id` is safe for use as a directory/file slug under a film project.
pub fn is_safe_doc_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 96
        && id != "."
        && id != ".."
        && !id.contains('/')
        && !id.contains('\\')
        && !id.contains('\0')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Resolves a relative document or asset path strictly within `project_root`.
pub fn resolve_project_doc_path(project_root: &Path, rel_path: &str) -> Result<PathBuf, String> {
    let trimmed = rel_path.trim();
    if trimmed.is_empty()
        || trimmed.contains('\0')
        || trimmed.starts_with('/')
        || trimmed.starts_with('\\')
        || Path::new(trimmed).is_absolute()
    {
        return Err(format!(
            "[CHECK] Film document path must be relative inside the project: '{}'",
            rel_path
        ));
    }
    let candidate = project_root.join(trimmed);
    if !crate::paths::contains_path(project_root, &candidate) {
        return Err(format!(
            "[CHECK] Path '{}' escapes project directory '{}'",
            rel_path,
            project_root.display()
        ));
    }
    Ok(candidate)
}

pub fn check_schema_version(doc_name: &str, version: u32, errors: &mut Vec<String>) {
    if version != FILM_SCHEMA_VERSION {
        errors.push(format!(
            "[CHECK] {}: unsupported schemaVersion {} (expected {})",
            doc_name, version, FILM_SCHEMA_VERSION
        ));
    }
}

/// Validates schema versions, IDs, referential integrity, time intervals, and path isolation.
pub fn validate_film_bundle(
    bundle: &LoadedFilmBundle,
    project_root: Option<&Path>,
) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();

    validate_top_level_headers(bundle, project_root, &mut errors);
    let (char_ids, prop_ids, env_ids) = collect_bible_ids(bundle, project_root, &mut errors);
    let (scene_ids, shot_map) = validate_scenes_and_shots(
        bundle,
        project_root,
        &char_ids,
        &prop_ids,
        &env_ids,
        &mut errors,
    );
    validate_audio_arrangement(
        bundle,
        project_root,
        &scene_ids,
        &shot_map,
        &char_ids,
        &mut errors,
    );
    validate_timeline(bundle, &scene_ids, &shot_map, &mut errors);

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

fn validate_top_level_headers(
    bundle: &LoadedFilmBundle,
    project_root: Option<&Path>,
    errors: &mut Vec<String>,
) {
    check_schema_version("project.json", bundle.project.schema_version, errors);
    check_schema_version("screenplay.json", bundle.screenplay.schema_version, errors);
    check_schema_version("bible.json", bundle.bible.schema_version, errors);
    check_schema_version("arrangement.json", bundle.audio.schema_version, errors);
    check_schema_version("timeline.json", bundle.timeline.schema_version, errors);
    check_schema_version("render.json", bundle.render_config.schema_version, errors);

    if !is_safe_doc_id(&bundle.project.id) {
        errors.push(format!(
            "[CHECK] invalid project.id: '{}'",
            bundle.project.id
        ));
    }
    if bundle.project.fps == 0 || bundle.project.width == 0 || bundle.project.height == 0 {
        errors.push("[CHECK] project fps/width/height must be > 0".to_string());
    }
    if bundle.render_config.fps == 0
        || bundle.render_config.width == 0
        || bundle.render_config.height == 0
    {
        errors.push("[CHECK] render.json fps/width/height must be > 0".to_string());
    }
    if let Some(root) = project_root {
        for (label, rel) in [
            ("activeScreenplay", &bundle.project.active_screenplay),
            ("activeBible", &bundle.project.active_bible),
            ("activeTimeline", &bundle.project.active_timeline),
            ("activeAudio", &bundle.project.active_audio),
            ("activeRenderConfig", &bundle.project.active_render_config),
        ] {
            if let Err(e) = resolve_project_doc_path(root, rel) {
                errors.push(format!("{label}: {e}"));
            }
        }
    }
}

fn collect_bible_ids(
    bundle: &LoadedFilmBundle,
    project_root: Option<&Path>,
    errors: &mut Vec<String>,
) -> (HashSet<String>, HashSet<String>, HashSet<String>) {
    let mut char_ids = HashSet::new();
    for ch in &bundle.bible.characters {
        if !is_safe_doc_id(&ch.id) {
            errors.push(format!(
                "[CHECK] unsafe bible character id: '{}'",
                ch.id
            ));
        } else if !char_ids.insert(ch.id.clone()) {
            errors.push(format!(
                "[CHECK] Duplicate character id in bible.json: '{}'",
                ch.id
            ));
        }
        if let Some(root) = project_root {
            for img in &ch.reference_images {
                if let Err(e) = resolve_project_doc_path(root, img) {
                    errors.push(format!("character '{}' ref: {e}", ch.id));
                }
            }
        }
    }
    let mut prop_ids = HashSet::new();
    for prop in &bundle.bible.props {
        if !is_safe_doc_id(&prop.id) || !prop_ids.insert(prop.id.clone()) {
            errors.push(format!(
                "[CHECK] Invalid/duplicate prop id in bible.json: '{}'",
                prop.id
            ));
        }
    }
    let mut env_ids = HashSet::new();
    for env in &bundle.bible.environments {
        if !is_safe_doc_id(&env.id) || !env_ids.insert(env.id.clone()) {
            errors.push(format!(
                "[CHECK] Invalid/duplicate environment id in bible.json: '{}'",
                env.id
            ));
        }
    }
    (char_ids, prop_ids, env_ids)
}

fn validate_scenes_and_shots<'a>(
    bundle: &'a LoadedFilmBundle,
    project_root: Option<&Path>,
    char_ids: &HashSet<String>,
    prop_ids: &HashSet<String>,
    env_ids: &HashSet<String>,
    errors: &mut Vec<String>,
) -> (
    HashSet<String>,
    HashMap<String, &'a super::schema::ShotSchema>,
) {
    let mut scene_ids = HashSet::new();
    for sc in &bundle.scenes {
        check_schema_version(&format!("scene {}", sc.id), sc.schema_version, errors);
        if !is_safe_doc_id(&sc.id) || !scene_ids.insert(sc.id.clone()) {
            errors.push(format!("[CHECK] Invalid/duplicate scene id: '{}'", sc.id));
        }
        if !sc.location_id.is_empty() && !env_ids.is_empty() && !env_ids.contains(&sc.location_id) {
            errors.push(format!(
                "[CHECK] Scene '{}' references missing locationId '{}' in bible.json",
                sc.id, sc.location_id
            ));
        }
    }

    let mut shot_map = HashMap::new();
    for shot in &bundle.shots {
        check_schema_version(&format!("shot {}", shot.id), shot.schema_version, errors);
        if !is_safe_doc_id(&shot.id) || shot_map.insert(shot.id.clone(), shot).is_some() {
            errors.push(format!("[CHECK] Invalid/duplicate shot id: '{}'", shot.id));
        }
        if !is_safe_doc_id(&shot.scene_id) || !scene_ids.contains(&shot.scene_id) {
            errors.push(format!(
                "[CHECK] Shot '{}' references unregistered sceneId '{}'",
                shot.id, shot.scene_id
            ));
        }
        if !shot.duration_sec.is_finite() || shot.duration_sec <= 0.0 {
            errors.push(format!(
                "[CHECK] Shot '{}' durationSec must be > 0 and finite ({})",
                shot.id, shot.duration_sec
            ));
        }
        for cid in &shot.character_ids {
            if !char_ids.contains(cid) {
                errors.push(format!(
                    "[CHECK] Shot '{}' references missing characterId '{}' in bible.json",
                    shot.id, cid
                ));
            }
        }
        for state in &shot.character_states {
            if !char_ids.contains(&state.character_id) {
                errors.push(format!(
                    "[CHECK] Shot '{}' characterStates references unknown characterId '{}'",
                    shot.id, state.character_id
                ));
            }
        }
        for pid in &shot.prop_ids {
            if !prop_ids.is_empty() && !prop_ids.contains(pid) {
                errors.push(format!(
                    "[CHECK] Shot '{}' references unknown propId '{}' in bible.json",
                    shot.id, pid
                ));
            }
        }
        if let (Some(root), Some(ref mref)) = (project_root, &shot.motion_ref) {
            if let Err(e) = resolve_project_doc_path(root, mref) {
                errors.push(format!("shot '{}' motionRef: {e}", shot.id));
            }
        }
    }
    (scene_ids, shot_map)
}

fn validate_audio_arrangement(
    bundle: &LoadedFilmBundle,
    project_root: Option<&Path>,
    scene_ids: &HashSet<String>,
    shot_map: &HashMap<String, &super::schema::ShotSchema>,
    char_ids: &HashSet<String>,
    errors: &mut Vec<String>,
) {
    let mut clip_ids = HashSet::new();
    let mut dialogue_ranges: Vec<(String, f64, f64)> = Vec::new();

    for clip in &bundle.audio.clips {
        if !is_safe_doc_id(&clip.id) || !clip_ids.insert(clip.id.clone()) {
            errors.push(format!(
                "[CHECK] Invalid/duplicate AudioClip id: '{}'",
                clip.id
            ));
        }
        if !clip.start_sec.is_finite()
            || !clip.end_sec.is_finite()
            || clip.start_sec < 0.0
            || clip.end_sec <= clip.start_sec
        {
            errors.push(format!(
                "[CHECK] AudioClip '{}' invalid time range (start={}, end={})",
                clip.id, clip.start_sec, clip.end_sec
            ));
        }
        if !clip.in_offset_sec.is_finite() || clip.in_offset_sec < 0.0 {
            errors.push(format!(
                "[CHECK] AudioClip '{}' inOffsetSec must be >= 0",
                clip.id
            ));
        }
        if let Some(ref sid) = clip.scene_id {
            if !scene_ids.contains(sid) {
                errors.push(format!(
                    "[CHECK] AudioClip '{}' references unknown sceneId '{}'",
                    clip.id, sid
                ));
            }
        }
        if let Some(ref shid) = clip.shot_id {
            if !shot_map.contains_key(shid) {
                errors.push(format!(
                    "[CHECK] AudioClip '{}' references unknown shotId '{}'",
                    clip.id, shid
                ));
            }
        }
        if let Some(ref cid) = clip.character_id {
            if !char_ids.contains(cid) {
                errors.push(format!(
                    "[CHECK] AudioClip '{}' references unknown characterId '{}'",
                    clip.id, cid
                ));
            }
        }
        if let Some(root) = project_root {
            if let Err(e) = resolve_project_doc_path(root, &clip.asset_path) {
                errors.push(format!("audioClip '{}' assetPath: {e}", clip.id));
            }
            if let Some(ref wp) = clip.words_path {
                if let Err(e) = resolve_project_doc_path(root, wp) {
                    errors.push(format!("audioClip '{}' wordsPath: {e}", clip.id));
                }
            }
            if let Some(ref lp) = clip.levels_path {
                if let Err(e) = resolve_project_doc_path(root, lp) {
                    errors.push(format!("audioClip '{}' levelsPath: {e}", clip.id));
                }
            }
        }
        if clip.track == AudioTrackKind::Dialogue && !clip.allow_dialogue_overlap {
            dialogue_ranges.push((clip.id.clone(), clip.start_sec, clip.end_sec));
        }
    }

    dialogue_ranges.sort_by(|a, b| a.1.total_cmp(&b.1));
    for win in dialogue_ranges.windows(2) {
        if win[1].1 < win[0].2 - 1e-4 {
            errors.push(format!(
                "[CHECK] Illegal dialogue overlap between '{}' (..{:.3}s) and '{}' ({:.3}s..)",
                win[0].0, win[0].2, win[1].0, win[1].1
            ));
        }
    }
}

fn validate_timeline(
    bundle: &LoadedFilmBundle,
    scene_ids: &HashSet<String>,
    shot_map: &HashMap<String, &super::schema::ShotSchema>,
    errors: &mut Vec<String>,
) {
    if bundle.timeline.fps == 0 {
        errors.push("[CHECK] timeline.fps must be > 0".to_string());
    }
    let mut clip_ids = HashSet::new();
    let mut intervals: Vec<(String, u32, u32)> = Vec::new();
    for vc in &bundle.timeline.video_clips {
        if !is_safe_doc_id(&vc.id) || !clip_ids.insert(vc.id.clone()) {
            errors.push(format!(
                "[CHECK] Invalid/duplicate timeline clip id: '{}'",
                vc.id
            ));
        }
        if !scene_ids.contains(&vc.scene_id) {
            errors.push(format!(
                "[CHECK] Timeline clip '{}' references unregistered sceneId '{}'",
                vc.id, vc.scene_id
            ));
        }
        if !shot_map.contains_key(&vc.shot_id) {
            errors.push(format!(
                "[CHECK] Timeline clip '{}' references unregistered shotId '{}'",
                vc.id, vc.shot_id
            ));
        }
        if vc.out_frame <= vc.in_frame {
            errors.push(format!(
                "[CHECK] Timeline clip '{}' outFrame ({}) must be > inFrame ({})",
                vc.id, vc.out_frame, vc.in_frame
            ));
        } else {
            let dur = vc.out_frame - vc.in_frame;
            intervals.push((vc.id.clone(), vc.start_frame, vc.start_frame + dur));
        }
    }
    intervals.sort_by_key(|item| item.1);
    for win in intervals.windows(2) {
        if win[1].1 < win[0].2 {
            errors.push(format!(
                "[CHECK] Illegal frame overlap on video track between '{}' (..{}) and '{}' ({}..)",
                win[0].0, win[0].2, win[1].0, win[1].1
            ));
        }
    }
}
