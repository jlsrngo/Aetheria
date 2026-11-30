//! Isolated workspace asset preloader for `RigScene` (`.bvh` mocap clips, 2.5D `SpriteClip`
//! packages, `.glb`/`.vrm` anime character models, and WAV lip-sync tracks).

use crate::bvh::BvhClip;
use crate::cutout_rig::LoadedCutoutRig;
use crate::gltf_model::LoadedGltfModel;
use crate::lipsync::{load_wav_lipsync_track, LipSyncTrack};
use crate::marker_solver::MarkerTrack;
use crate::motion_library::MotionLibrary;
use crate::part_attach::{prepare_part_set, PreparedPartSet};
use crate::schema::RigFilmSpec;
use crate::sprite_clip::LoadedSpriteClip;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub(crate) struct SceneAssetCaches {
    pub bvh_cache: HashMap<String, BvhClip>,
    pub sprite_clips_cache: HashMap<String, LoadedSpriteClip>,
    pub gltf_models_cache: HashMap<String, LoadedGltfModel>,
    pub cutout_rigs_cache: HashMap<String, LoadedCutoutRig>,
    pub marker_tracks_cache: HashMap<String, MarkerTrack>,
    pub part_sets_cache: HashMap<String, PreparedPartSet>,
    pub vo_lipsync: Option<LipSyncTrack>,
}

pub(crate) fn preload_scene_assets(
    spec: &RigFilmSpec,
    project_root: Option<&Path>,
) -> Result<SceneAssetCaches, String> {
    let mut bvh_cache = HashMap::new();
    let mut sprite_clips_cache = HashMap::new();

    // Validate & preload closed-vocabulary `clip_id` beats via `[PERIKSA]`
    let mut loaded_lib: Option<MotionLibrary> = None;
    for beat in &spec.timeline {
        if let Some(ref raw_id) = beat.clip_id {
            let id = raw_id.trim();
            if id.is_empty() {
                continue;
            }
            let lib = match loaded_lib {
                Some(ref l) => l,
                None => {
                    loaded_lib = Some(MotionLibrary::load_embedded()?);
                    loaded_lib
                        .as_ref()
                        .ok_or_else(|| "[PERIKSA] Gagal inisialisasi MotionLibrary".to_string())?
                }
            };
            let entry = lib.validate_selection(id, &[])?;
            let cache_key = format!("clip:{}", id);
            if !bvh_cache.contains_key(&cache_key) {
                let clip_path = MotionLibrary::resolve_clip_file(entry, project_root)?;
                let txt = std::fs::read_to_string(&clip_path)
                    .map_err(|e| format!("[PERIKSA] Gagal baca klip '{}': {}", id, e))?;
                let clip = BvhClip::parse(&txt)
                    .map_err(|e| format!("[PERIKSA] Gagal parse BVH klip '{}': {}", id, e))?;
                bvh_cache.insert(cache_key, clip);
            }
        }
    }
    if let Some(root) = project_root {
        for beat in &spec.timeline {
            if let Some(ref rel) = beat.bvh {
                if !rel.contains("..") && !bvh_cache.contains_key(rel) {
                    let p = root.join(rel);
                    if p.is_file() {
                        if let Ok(txt) = std::fs::read_to_string(&p) {
                            if let Ok(clip) = BvhClip::parse(&txt) {
                                bvh_cache.insert(rel.clone(), clip);
                            }
                        }
                    }
                }
            }
        }
        for a in &spec.actors {
            for rel_dir in a.sprite_clips.values() {
                if !rel_dir.trim().is_empty()
                    && !rel_dir.contains("..")
                    && !sprite_clips_cache.contains_key(rel_dir)
                {
                    let p = root.join(rel_dir);
                    if let Some(loaded) = LoadedSpriteClip::load_from_dir(&p) {
                        sprite_clips_cache.insert(rel_dir.clone(), loaded);
                    }
                }
            }
        }
    }

    // Preload `.glb` / `.gltf` / `.vrm` models strictly inside project_root
    let mut gltf_models_cache = HashMap::new();
    for a in &spec.actors {
        if let Some(ref rel_model) = a.model_path {
            let rel = rel_model.trim();
            if rel.is_empty() {
                continue;
            }
            if rel.contains("..") || PathBuf::from(rel).is_absolute() {
                return Err(format!("Actor '{}' model_path '{}' escapes isolated workspace", a.id, rel));
            }
            let root = project_root.ok_or_else(|| {
                format!("Actor '{}' model_path '{}' requires an isolated project root", a.id, rel)
            })?;
            if !gltf_models_cache.contains_key(rel) {
                let full = root.join(rel);
                let canon_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
                let canon_file = full
                    .canonicalize()
                    .map_err(|e| format!("Failed locating model_path '{}': {}", rel, e))?;
                if !canon_file.starts_with(&canon_root) {
                    return Err(format!("Actor '{}' model_path '{}' escapes isolated workspace", a.id, rel));
                }
                let loaded = LoadedGltfModel::load_from_path(&canon_file)?;
                gltf_models_cache.insert(rel.to_string(), loaded);
            }
        }
    }

    // Preload 2.5D Cut-Out Puppet rigs (`cutout-rig.json`) strictly inside project_root
    let mut cutout_rigs_cache = HashMap::new();
    for a in &spec.actors {
        if let Some(ref rel_rig) = a.cutout_rig {
            let rel = rel_rig.trim();
            if !rel.is_empty() {
                if rel.contains("..") || PathBuf::from(rel).is_absolute() {
                    return Err(format!("Actor '{}' cutout_rig '{}' escapes isolated workspace", a.id, rel));
                }
                let root = project_root.ok_or_else(|| {
                    format!("Actor '{}' cutout_rig '{}' requires an isolated project root", a.id, rel)
                })?;
                if !cutout_rigs_cache.contains_key(rel) {
                    let full = root.join(rel);
                    let canon_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
                    let canon_file = full
                        .canonicalize()
                        .map_err(|e| format!("Failed locating cutout_rig '{}': {}", rel, e))?;
                    if !canon_file.starts_with(&canon_root) {
                        return Err(format!("Actor '{}' cutout_rig '{}' escapes isolated workspace", a.id, rel));
                    }
                    let loaded = LoadedCutoutRig::load_from_path(&canon_file)?;
                    cutout_rigs_cache.insert(rel.to_string(), loaded);
                }
            }
        }
    }

    // Preload isolated workspace Motion Capture Marker tracks (`markers/*.json`)
    let mut marker_tracks_cache = HashMap::new();
    for a in &spec.actors {
        if let Some(ref rel_mk) = a.marker_track_path {
            let rel = rel_mk.trim();
            if rel.is_empty() {
                continue;
            }
            if rel.contains("..") || PathBuf::from(rel).is_absolute() {
                return Err(format!("Actor '{}' marker_track_path '{}' escapes isolated workspace", a.id, rel));
            }
            let root = project_root.ok_or_else(|| {
                format!("Actor '{}' marker_track_path '{}' requires an isolated project root", a.id, rel)
            })?;
            if !marker_tracks_cache.contains_key(rel) {
                let full = root.join(rel);
                let canon_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
                let canon_file = full
                    .canonicalize()
                    .map_err(|e| format!("Failed locating marker_track_path '{}': {}", rel, e))?;
                if !canon_file.starts_with(&canon_root) {
                    return Err(format!("Actor '{}' marker_track_path '{}' escapes isolated workspace", a.id, rel));
                }
                let loaded = MarkerTrack::load_from_file(&canon_file)?;
                marker_tracks_cache.insert(rel.to_string(), loaded);
            }
        }
    }

    let mut part_sets_cache = HashMap::new();
    for a in &spec.actors {
        if let Some(ref rel_ps) = a.part_set {
            let rel = rel_ps.trim();
            if !rel.is_empty() {
                if rel.contains("..") || PathBuf::from(rel).is_absolute() {
                    return Err(format!("Actor '{}' part_set '{}' escapes isolated workspace", a.id, rel));
                }
                let root = project_root.ok_or_else(|| {
                    format!("Actor '{}' part_set '{}' requires an isolated project root", a.id, rel)
                })?;
                if !part_sets_cache.contains_key(rel) {
                    let full = root.join(rel);
                    let canon_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
                    let canon_file = full
                        .canonicalize()
                        .map_err(|e| format!("Failed locating part_set '{}': {}", rel, e))?;
                    if !canon_file.starts_with(&canon_root) {
                        return Err(format!("Actor '{}' part_set '{}' escapes isolated workspace", a.id, rel));
                    }
                    let raw = std::fs::read_to_string(&canon_file)
                        .map_err(|e| format!("Failed reading part_set '{}': {}", rel, e))?;
                    let ps_spec: crate::part_spec::PartSetSpec = serde_json::from_str(&raw)
                        .map_err(|e| format!("[PERIKSA] Invalid part_set JSON '{}': {}", rel, e))?;
                    let prepared = prepare_part_set(&ps_spec, &HashMap::new(), canon_file.parent())?;
                    part_sets_cache.insert(rel.to_string(), prepared);
                }
            }
        }
        if let Some(ref inline_ps) = a.inline_part_set {
            let key = format!("inline:{}", a.id);
            let prepared = prepare_part_set(inline_ps, &HashMap::new(), project_root)?;
            part_sets_cache.insert(key, prepared);
        }
    }

    let vo_lipsync = project_root.and_then(|root| {
        let vo_rel = spec.audio.as_ref()?.vo.as_deref()?;
        let vo_path = root.join(vo_rel);
        if vo_path.is_file() && vo_rel.to_ascii_lowercase().ends_with(".wav") {
            load_wav_lipsync_track(&vo_path, spec.fps).ok()
        } else {
            None
        }
    });

    Ok(SceneAssetCaches {
        bvh_cache,
        sprite_clips_cache,
        gltf_models_cache,
        cutout_rigs_cache,
        marker_tracks_cache,
        part_sets_cache,
        vo_lipsync,
    })
}
