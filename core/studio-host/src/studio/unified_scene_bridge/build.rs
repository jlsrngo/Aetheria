//! `POST /api/studio/unified/build` handler.
use crate::engine::demo_fixtures::{
    build_canonical_humanoid_fixture_with_style, default_mvc_action_sequence,
};
use crate::engine::unified_scene::{CharacterActionSequence, ClothBindingSpec, UnifiedScene};
use crate::engine::universal_construction::grammar::validate_and_order_ir;
use crate::paths::gen_id;
use axum::{http::StatusCode, response::IntoResponse, Json};
use serde_json::json;

use super::summarize::summarize_entities;
use super::types::{UnifiedBuildRequest, UnifiedBuildResponse};
use scene_core::scene_registry::{scene_registry, MAX_ACTIVE_UNIFIED_SCENES};

/// `POST /api/studio/unified/build` — Constructs a stateful [`UnifiedScene`] with full
/// Forma + Hullyeah + BoneDry/RigCore + Motion + Material Core + Jolt + XPBD cloth wiring.
pub async fn handle_unified_build(Json(req): Json<UnifiedBuildRequest>) -> impl IntoResponse {
    let scene_id = req
        .scene_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| gen_id("uscene"));
    let object_id = req
        .object_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("hero_character")
        .to_string();

    let result = tokio::task::spawn_blocking(move || -> Result<(UnifiedScene, UnifiedBuildResponse), String> {
        let is_demo_fixture = req.construction_ir.is_none() && req.use_demo_fixture;
        let (mut scene, planned_seq) = if let Some(ref ir) = req.construction_ir {
            // Validate ConstructionIr upfront before invoking the Universal planner/Sculta pipeline
            let _ = validate_and_order_ir(ir)?;
            let mut s = if let Some(ref rs) = req.rig_script.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
                UnifiedScene::from_universal_scene(
                    ir,
                    Some(rs),
                    req.material_doc.as_deref(),
                    None,
                    &[],
                    req.bake_materials,
                )?
            } else {
                UnifiedScene::from_construction_ir_with_auto_rig_and_materials(
                    ir,
                    req.material_doc.as_deref(),
                )?
            };
            if let Some(ref sp) = req.style_pack.as_deref().map(str::trim).filter(|x| !x.is_empty()) {
                let _ = s.apply_style_pack(sp, None)?;
            }
            let seq = req
                .prompt
                .as_deref()
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(|p| UnifiedScene::parse_action_sequence_from_prompt(p, &s.object_id));
            (s, seq)
        } else if req.use_demo_fixture {
            let s = build_canonical_humanoid_fixture_with_style(
                &object_id,
                req.style_pack.as_deref(),
                None,
            )?;
            let seq = req
                .prompt
                .as_deref()
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(|p| UnifiedScene::parse_action_sequence_from_prompt(p, &s.object_id));
            (s, seq)
        } else {
            return Err(
                "[CHECK] missing required `constructionIr`: production `/api/studio/unified/build` requires a valid `ConstructionIr` (silent hardcoded canonical humanoid fallback is disabled; pass `useDemoFixture: true` only for explicit demo/benchmark fixtures)."
                    .to_string(),
            );
        };
        if let Some(ref profile) = req.render_profile {
            scene.render_profile = Some(super::types::parse_render_profile(profile)?);
        }
        if let Some(ref mat_doc) = req.material_doc {
            if is_demo_fixture {
                scene.set_material_doc(mat_doc)?;
            }
        }
        if req.condition_torso {
            let _ = scene.condition_primary_parts_with_hullyeah(false)?;
        }
        let (seq, motion_frame_count) = match req.sequence.or(planned_seq) {
            Some(active_seq) if !active_seq.sequence.is_empty() => {
                let frames = scene.apply_character_action_sequence(&active_seq)?;
                (active_seq, frames)
            }
            Some(empty_seq) => (empty_seq, 0),
            None if is_demo_fixture => {
                let demo_seq = default_mvc_action_sequence(&scene.object_id);
                let frames = scene.apply_character_action_sequence(&demo_seq)?;
                (demo_seq, frames)
            }
            None => (
                CharacterActionSequence {
                    actor: scene.object_id.clone(),
                    duration: 0.0,
                    sequence: Vec::new(),
                },
                0,
            ),
        };
        let baked_material_count = if req.bake_materials {
            if scene.baked_materials.is_empty() {
                scene.bake_materials()?
            } else {
                scene.baked_materials.len()
            }
        } else {
            scene.baked_materials.clear();
            0
        };
        let rig_hygiene = scene.lint_rig_hygiene()?;
        let ragdoll_body_count = if req.ragdoll_enabled == Some(true) {
            scene.enable_jolt_ragdoll()?
        } else {
            0
        };
        let entities = summarize_entities(&scene);
        let cloth_bindings: Vec<ClothBindingSpec> = scene.cloth_bindings.values().cloned().collect();
        let resp = UnifiedBuildResponse {
            scene_id: scene_id.clone(),
            object_id: scene.object_id.clone(),
            duration_sec: scene.motion_duration_s,
            sequence: seq,
            entities,
            rig_hygiene,
            cloth_bindings,
            baked_material_count,
            motion_frame_count,
            ragdoll_enabled: scene.jolt_ragdoll.is_some(),
            ragdoll_body_count,
            bone_keyframes: scene.bone_keyframes.clone(),
            motion_phase_tags: scene.motion_phase_tags.clone(),
        };
        Ok((scene, resp))
    })
    .await;

    match result {
        Ok(Ok((scene, resp))) => {
            if let Ok(mut reg) = scene_registry().lock() {
                if reg.len() >= MAX_ACTIVE_UNIFIED_SCENES && !reg.contains_key(&resp.scene_id) {
                    if let Some(oldest_key) = reg.keys().next().cloned() {
                        reg.remove(&oldest_key);
                    }
                }
                reg.insert(resp.scene_id.clone(), scene);
            }
            (StatusCode::OK, Json(json!({ "success": true, "data": resp }))).into_response()
        }
        Ok(Err(err)) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "success": false, "error": err })),
        )
            .into_response(),
        Err(join_err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "success": false, "error": format!("Unified build worker failed: {join_err}") })),
        )
            .into_response(),
    }
}
