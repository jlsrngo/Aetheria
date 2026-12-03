//! Isolated workspace asset preloader for `RigScene` (`.bvh` mocap clips, 2.5D `SpriteClip`
//! packages, `.glb`/`.vrm` anime character models, and WAV lip-sync tracks).

use crate::bvh::BvhClip;
use crate::channel_motion::{ChannelMotionDoc, CompiledChannelMotion};
use crate::character::{resolve_character_from_def, resolve_character_style, CharacterStyle};
use crate::character_blueprint::{CharacterBlueprintSpec, CompiledBlueprint};
use crate::control_channels::ControlChannels;
use crate::character_def::{CharacterCatalog, CharacterDef};
use crate::cutout_rig::LoadedCutoutRig;
use crate::gltf_clip_retarget::retarget_gltf_clip_to_target;
use crate::gltf_model::{GltfAnimClip, LoadedGltfModel};
use crate::gltf_profile::ModelProfileSpec;
use crate::gltf_variant::build_gltf_model_variant;
use crate::lipsync::{load_wav_lipsync_track, LipSyncTrack};
use crate::marker_solver::MarkerTrack;
use crate::motion_clip_def::MotionClipDef;
use crate::motion_library::MotionLibrary;
use crate::part_attach::{prepare_part_set_with_palette, PreparedPartSet};
use crate::schema::RigFilmSpec;
use crate::skeleton::RigProportions;
use crate::sprite_clip::LoadedSpriteClip;
use crate::unified_anime_base::UnifiedAnimeRig;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub(crate) struct SceneAssetCaches {
    pub bvh_cache: HashMap<String, BvhClip>,
    pub motion_clips_cache: HashMap<String, MotionClipDef>,
    pub sprite_clips_cache: HashMap<String, LoadedSpriteClip>,
    pub gltf_models_cache: HashMap<String, LoadedGltfModel>,
    pub model_profiles_cache: HashMap<String, ModelProfileSpec>,
    pub cutout_rigs_cache: HashMap<String, LoadedCutoutRig>,
    pub marker_tracks_cache: HashMap<String, MarkerTrack>,
    pub channel_motions_cache: HashMap<String, CompiledChannelMotion>,
    pub beat_intents_cache: HashMap<usize, Vec<(f32, CompiledChannelMotion)>>,
    pub beat_intent_warnings: Vec<String>,
    pub part_sets_cache: HashMap<String, PreparedPartSet>,
    pub blueprints_cache: HashMap<String, CompiledBlueprint>,
    pub unified_rigs_cache: HashMap<String, UnifiedAnimeRig>,
    pub retargeted_clips_cache: HashMap<String, GltfAnimClip>,
    pub vo_lipsync: Option<LipSyncTrack>,
}

pub(crate) fn resolve_isolated_file(
    project_root: Option<&Path>,
    rel: &str,
    owner: &str,
    field: &str,
) -> Result<PathBuf, String> {
    let trimmed = rel.trim();
    if trimmed.contains("..") || PathBuf::from(trimmed).is_absolute() {
        return Err(format!("{} {} '{}' escapes isolated workspace", owner, field, trimmed));
    }
    let root = project_root.ok_or_else(|| {
        format!("{} {} '{}' requires an isolated project root", owner, field, trimmed)
    })?;
    let full = root.join(trimmed);
    let canon_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let canon_file = full
        .canonicalize()
        .map_err(|e| format!("Failed locating {} '{}': {}", field, trimmed, e))?;
    if !canon_file.starts_with(&canon_root) {
        return Err(format!("{} {} '{}' escapes isolated workspace", owner, field, trimmed));
    }
    Ok(canon_file)
}

/// Resolves per-actor `CharacterStyle` from `inline_character_def`, workspace `character_def` JSON,
/// or embedded `catalog.json` `preset` (failing loudly on unknown IDs).
pub(crate) fn resolve_actor_styles(
    spec: &RigFilmSpec,
    project_root: Option<&Path>,
) -> Result<HashMap<String, CharacterStyle>, String> {
    let embedded = CharacterCatalog::load_embedded();
    let mut actor_styles = HashMap::new();
    for a in &spec.actors {
        let st = if let Some(ref inline_def) = a.inline_character_def {
            inline_def.validate_against(embedded)?;
            resolve_character_from_def(inline_def, a.style_override.as_ref())?
        } else if let Some(ref rel_def) = a.character_def.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let canon = resolve_isolated_file(
                project_root,
                rel_def,
                &format!("Actor '{}'", a.id),
                "character_def",
            )?;
            let raw = std::fs::read_to_string(&canon)
                .map_err(|e| format!("[PERIKSA] Gagal baca character_def '{}': {}", rel_def, e))?;
            let def: CharacterDef = serde_json::from_str(&raw)
                .map_err(|e| format!("[PERIKSA] JSON character_def '{}' tidak valid: {}", rel_def, e))?;
            def.validate_against(embedded)?;
            resolve_character_from_def(&def, a.style_override.as_ref())?
        } else {
            resolve_character_style(&a.preset, a.style_override.as_ref())?
        };
        actor_styles.insert(a.id.clone(), st);
    }
    Ok(actor_styles)
}

pub(crate) fn preload_scene_assets(
    spec: &RigFilmSpec,
    project_root: Option<&Path>,
    actor_styles: &HashMap<String, CharacterStyle>,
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

    // Preload open-authoring `*.motion.json` and `*.channel.json` clips strictly inside project_root
    let mut motion_clips_cache = HashMap::new();
    let mut channel_motions_cache = HashMap::new();
    let channels_reg = ControlChannels::load_embedded();
    for beat in &spec.timeline {
        if let Some(ref raw_mc) = beat.motion_clip {
            let rel = raw_mc.trim();
            if rel.is_empty() {
                continue;
            }
            if rel.to_ascii_lowercase().ends_with(".channel.json") {
                if !channel_motions_cache.contains_key(rel) {
                    let canon = resolve_isolated_file(project_root, rel, "Timeline beat", "motion_clip")?;
                    let doc = ChannelMotionDoc::load_from_file(&canon, channels_reg)?;
                    channel_motions_cache.insert(rel.to_string(), doc.compile(channels_reg)?);
                }
            } else if !motion_clips_cache.contains_key(rel) {
                let canon = resolve_isolated_file(project_root, rel, "Timeline beat", "motion_clip")?;
                let clip = MotionClipDef::load_from_file(&canon)?;
                motion_clips_cache.insert(rel.to_string(), clip);
            }
        }
    }
    for a in &spec.actors {
        for (ti, item) in a.animation_tracks.iter().enumerate() {
            if let Some(ref ic) = item.inline_clip {
                ic.validate()?;
            }
            if let Some(ref raw_cp) = item.clip_path {
                let rel = raw_cp.trim();
                if rel.is_empty() || motion_clips_cache.contains_key(rel) {
                    continue;
                }
                if rel == "embedded:joy_dance" {
                    motion_clips_cache.insert(
                        rel.to_string(),
                        MotionClipDef::load_embedded_joy_dance()?,
                    );
                } else {
                    let canon = resolve_isolated_file(
                        project_root,
                        rel,
                        &format!("Actor '{}' animationTracks[{ti}]", a.id),
                        "clipPath",
                    )?;
                    let clip = MotionClipDef::load_from_file(&canon)?;
                    motion_clips_cache.insert(rel.to_string(), clip);
                }
            }
        }
    }

    // Preload `.glb` / `.gltf` / `.vrm` models + optional per-actor `variant` & `model_profile`
    let mut gltf_models_cache = HashMap::new();
    let mut model_profiles_cache = HashMap::new();
    for a in &spec.actors {
        if let Some(ref rel_prof) = a.model_profile {
            let rel = rel_prof.trim();
            if !rel.is_empty() && !model_profiles_cache.contains_key(rel) {
                let canon = resolve_isolated_file(
                    project_root,
                    rel,
                    &format!("Actor '{}'", a.id),
                    "model_profile",
                )?;
                let prof = ModelProfileSpec::load_from_file(&canon)?;
                model_profiles_cache.insert(rel.to_string(), prof);
            }
        }
        if let Some(ref rel_model) = a.model_path {
            let rel = rel_model.trim();
            if rel.is_empty() {
                continue;
            }
            if !gltf_models_cache.contains_key(rel) {
                let canon_file = resolve_isolated_file(
                    project_root,
                    rel,
                    &format!("Actor '{}'", a.id),
                    "model_path",
                )?;
                let loaded = LoadedGltfModel::load_from_path(&canon_file)?;
                gltf_models_cache.insert(rel.to_string(), loaded);
            }
            if let Some(ref var_spec) = a.variant {
                let base = gltf_models_cache
                    .get(rel)
                    .ok_or_else(|| format!("[PERIKSA] model dasar '{}' tidak ditemukan", rel))?;
                let (variant_model, _) = build_gltf_model_variant(base, &a.id, var_spec)?;
                gltf_models_cache.insert(format!("{}::actor::{}", rel, a.id), variant_model);
            }
        }
    }

    // Preload and retarget external `.gltf`/`.glb` animation clips via hip-height ratio
    let mut retarget_clip_sources: HashMap<String, LoadedGltfModel> = HashMap::new();
    let mut retargeted_clips_cache: HashMap<String, GltfAnimClip> = HashMap::new();
    for a in &spec.actors {
        let Some(ref rel_model) = a.model_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let target_key = if a.variant.is_some() {
            format!("{}::actor::{}", rel_model, a.id)
        } else {
            rel_model.to_string()
        };
        let Some(target_model) = gltf_models_cache.get(&target_key).or_else(|| gltf_models_cache.get(*rel_model)) else {
            continue;
        };
        let mut clip_rels: Vec<String> = Vec::new();
        if let Some(rel_rc) = a.retarget_clip_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            clip_rels.push(rel_rc.to_string());
        }
        for b in &spec.timeline {
            if b.actor == a.id {
                if let Some(rel_rc) = b.retarget_clip_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    if !clip_rels.iter().any(|x| x == rel_rc) {
                        clip_rels.push(rel_rc.to_string());
                    }
                }
            }
        }
        for clip_rel in clip_rels {
            let cache_k = format!("{}::{}", a.id, clip_rel);
            if retargeted_clips_cache.contains_key(&cache_k) {
                continue;
            }
            if !retarget_clip_sources.contains_key(&clip_rel) {
                let canon_file = resolve_isolated_file(
                    project_root,
                    &clip_rel,
                    &format!("Actor '{}'", a.id),
                    "retarget_clip_path",
                )?;
                let loaded_src = LoadedGltfModel::load_from_path(&canon_file)?;
                retarget_clip_sources.insert(clip_rel.clone(), loaded_src);
            }
            let src_model = &retarget_clip_sources[&clip_rel];
            let src_clip = a
                .model_animation
                .as_deref()
                .and_then(|q| src_model.find_animation(q))
                .or_else(|| src_model.animations.first())
                .ok_or_else(|| {
                    format!(
                        "[PERIKSA] retarget_clip_path '{}' tidak memiliki animation clip",
                        clip_rel
                    )
                })?;
            let retargeted = retarget_gltf_clip_to_target(src_clip, src_model, target_model);
            retargeted_clips_cache.insert(cache_k, retargeted);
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

    // Preload stateless numerical channel motion documents (`channel_motion_path` & `inline_channel_motion`)
    for a in &spec.actors {
        if let Some(ref inline_cm) = a.inline_channel_motion {
            let compiled = inline_cm.compile(channels_reg)?;
            channel_motions_cache.insert(format!("inline:{}", a.id), compiled);
        }
        if let Some(ref rel_cm) = a.channel_motion_path {
            let rel = rel_cm.trim();
            if !rel.is_empty() && !channel_motions_cache.contains_key(rel) {
                let canon_file = resolve_isolated_file(
                    project_root,
                    rel,
                    &format!("Actor '{}'", a.id),
                    "channel_motion_path",
                )?;
                let doc = ChannelMotionDoc::load_from_file(&canon_file, channels_reg)?;
                let compiled = doc.compile(channels_reg)?;
                channel_motions_cache.insert(rel.to_string(), compiled);
            }
        }
    }

    // Compile beat-level declarative `intent` recipes into beat-local `ChannelMotionDoc` overlays
    let mut beat_intents_cache: HashMap<usize, Vec<(f32, CompiledChannelMotion)>> = HashMap::new();
    let mut beat_intent_warnings: Vec<String> = Vec::new();
    let recipe_cat = crate::recipe::RecipeCatalog::load_embedded();
    for (bi, beat) in spec.timeline.iter().enumerate() {
        if beat.intent.is_empty() {
            continue;
        }
        if let Some(actor) = spec.actors.iter().find(|a| a.id == beat.actor) {
            if let Some(rel_cm) = actor.channel_motion_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                if channel_motions_cache.get(rel_cm).is_some_and(|c| !c.is_overlay()) {
                    return Err(format!(
                        "[PERIKSA] timeline[{bi}].intent tidak berlaku bersama channelMotionPath mode replace pada aktor '{}' (ubah layerMode menjadi 'overlay')",
                        actor.id
                    ));
                }
            }
        }
        let beat_dur = (beat.t[1] - beat.t[0]).max(0.0);
        let mut compiled_list = Vec::with_capacity(beat.intent.len());
        for item in &beat.intent {
            let start_sec = item.start_sec.unwrap_or(0.0);
            let rdef = recipe_cat.require(item.recipe.trim())?;
            let outcome = rdef.compile(item.params.as_ref(), beat_dur, start_sec, channels_reg)?;
            beat_intent_warnings.extend(outcome.warnings);
            compiled_list.push((start_sec, outcome.compiled));
        }
        beat_intents_cache.insert(bi, compiled_list);
    }

    let empty_palette = HashMap::new();
    let mut part_sets_cache = HashMap::new();
    for a in &spec.actors {
        let palette = actor_styles
            .get(&a.id)
            .map(|st| &st.palette)
            .unwrap_or(&empty_palette);
        if let Some(ref rel_ps) = a.part_set {
            let rel = rel_ps.trim();
            if !rel.is_empty() {
                let key = format!("{}::{}", rel, a.id);
                let canon_file = resolve_isolated_file(
                    project_root,
                    rel,
                    &format!("Actor '{}'", a.id),
                    "part_set",
                )?;
                let raw = std::fs::read_to_string(&canon_file)
                    .map_err(|e| format!("Failed reading part_set '{}': {}", rel, e))?;
                let ps_spec: crate::part_spec::PartSetSpec = serde_json::from_str(&raw)
                    .map_err(|e| format!("[PERIKSA] Invalid part_set JSON '{}': {}", rel, e))?;
                let prepared =
                    prepare_part_set_with_palette(&ps_spec, palette, &HashMap::new(), canon_file.parent())?;
                part_sets_cache.insert(key, prepared);
            }
        }
        if let Some(ref inline_ps) = a.inline_part_set {
            let key = format!("inline:{}", a.id);
            let prepared =
                prepare_part_set_with_palette(inline_ps, palette, &HashMap::new(), project_root)?;
            part_sets_cache.insert(key, prepared);
        }
    }

    let mut blueprints_cache = HashMap::new();
    let mut unified_rigs_cache = HashMap::new();
    for a in &spec.actors {
        if let Some(ref rel_bp) = a.blueprint_path {
            let rel = rel_bp.trim();
            if !rel.is_empty() && !blueprints_cache.contains_key(rel) {
                let canon_file = resolve_isolated_file(project_root, rel, &a.id, "blueprint_path")?;
                let raw = std::fs::read_to_string(&canon_file)
                    .map_err(|e| format!("Failed reading blueprint_path '{}': {}", rel, e))?;
                let bp_spec: CharacterBlueprintSpec = serde_json::from_str(&raw)
                    .map_err(|e| format!("[PERIKSA] Invalid blueprint JSON '{}': {}", rel, e))?;
                let compiled = CompiledBlueprint::compile(&bp_spec, &a.id)?;
                blueprints_cache.insert(rel.to_string(), compiled);
            }
        }
        if let Some(ref inline_bp) = a.inline_blueprint {
            let compiled = CompiledBlueprint::compile(inline_bp, &a.id)?;
            blueprints_cache.insert(format!("inline:{}", a.id), compiled);
        }
        if matches!(
            a.skin_mode.as_deref().map(|s| s.trim().to_ascii_lowercase()).as_deref(),
            Some("unified" | "unified_anime")
        ) {
            let props = RigProportions::for_preset(&a.preset, a.proportions.as_deref());
            let morphs = a.morphs.clone().unwrap_or_default();
            unified_rigs_cache.insert(a.id.clone(), UnifiedAnimeRig::build(&a.id, props, &morphs));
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
        motion_clips_cache,
        sprite_clips_cache,
        gltf_models_cache,
        model_profiles_cache,
        cutout_rigs_cache,
        marker_tracks_cache,
        channel_motions_cache,
        beat_intents_cache,
        beat_intent_warnings,
        part_sets_cache,
        blueprints_cache,
        unified_rigs_cache,
        retargeted_clips_cache,
        vo_lipsync,
    })
}
