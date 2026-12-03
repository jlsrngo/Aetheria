//! Unified Motion Fase 3 — Contextual Intelligent Feature Selector (`T016`).
//!
//! Translates `SceneMotionIntent` from LLM / Storyboard into a minimal,
//! dependency-ordered `FeatureSelectionPlan` classifying capabilities as
//! `Required | Optional | Irrelevant | Unavailable` rather than blindly
//! activating every solver in `MotionEngineRegistry`.

use super::motion_registry::{
    discover_motion_engines, EngineReadiness, MotionCapabilityId, MotionEngineRegistry,
    SpecializedEngineDescriptor,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeatureNeedStatus {
    Required,
    Optional,
    Irrelevant,
    Unavailable,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneActorIntent {
    pub id: String,
    #[serde(default)]
    pub speech_active: bool,
    #[serde(default)]
    pub clothing_or_hair: bool,
    #[serde(default)]
    pub cloth_sim_deform: bool,
    #[serde(default)]
    pub emotion: Option<String>,
    #[serde(default)]
    pub has_mocap_ref: bool,
    #[serde(default)]
    pub mocap_path: Option<String>,
    #[serde(default)]
    pub audio_lipsync_path: Option<String>,
    #[serde(default)]
    pub personality: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScenePropIntent {
    pub id: String,
    #[serde(default)]
    pub carried: bool,
    #[serde(default)]
    pub physics_body: bool,
    #[serde(default)]
    pub collidable: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneMotionIntent {
    pub summary: String,
    #[serde(default)]
    pub actors: Vec<SceneActorIntent>,
    #[serde(default)]
    pub actions: Vec<String>,
    #[serde(default)]
    pub props: Vec<ScenePropIntent>,
    #[serde(default)]
    pub camera_goal: Option<String>,
    #[serde(default)]
    pub mograph_elements: Vec<String>,
    #[serde(default)]
    pub wind_active: bool,
    #[serde(default)]
    pub requested_external: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FeatureClassificationItem {
    pub capability: MotionCapabilityId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_id: Option<String>,
    pub status: FeatureNeedStatus,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnavailableFeatureRequest {
    pub requested: String,
    pub reason: String,
    pub local_fallback: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeatureSelectionPlan {
    pub selected_engines: Vec<SpecializedEngineDescriptor>,
    pub selected_capabilities: Vec<MotionCapabilityId>,
    pub classification: Vec<FeatureClassificationItem>,
    pub unavailable_requests: Vec<UnavailableFeatureRequest>,
    pub conflict_resolution_rules: Vec<String>,
    pub missing_inputs: Vec<String>,
}

fn has_token(intent: &SceneMotionIntent, needles: &[&str]) -> bool {
    let summary = intent.summary.to_ascii_lowercase();
    if needles.iter().any(|n| summary.contains(n)) {
        return true;
    }
    intent.actions.iter().any(|a| {
        let low = a.to_ascii_lowercase();
        needles.iter().any(|n| low.contains(n))
    })
}

/// Evaluates `SceneMotionIntent` against `MotionEngineRegistry` to select only
/// scene-relevant specialized engines plus dependency/conflict rules.
pub fn select_motion_features(
    intent: &SceneMotionIntent,
    registry: &MotionEngineRegistry,
) -> Result<FeatureSelectionPlan, String> {
    if intent.summary.trim().is_empty() && intent.actions.is_empty() {
        return Err("[PERIKSA] SceneMotionIntent requires summary or actions".to_string());
    }

    let mut statuses: BTreeMap<MotionCapabilityId, (FeatureNeedStatus, String)> = BTreeMap::new();
    let mut active_caps: BTreeSet<MotionCapabilityId> = BTreeSet::new();
    let mut conflict_rules: Vec<String> = Vec::new();
    let mut missing_inputs: Vec<String> = Vec::new();
    let mut unavailable_requests: Vec<UnavailableFeatureRequest> = Vec::new();

    let wants_walk = has_token(intent, &["walk", "jalan", "berjalan", "stroll", "sneak"]);
    let wants_run_jump = has_token(
        intent,
        &["run_jump_land", "run", "lari", "berlari", "jump", "lompat", "melompat", "land"],
    );
    let wants_two_actor = intent.actors.len() >= 2
        && has_token(
            intent,
            &[
                "two_actor_interaction",
                "interaction",
                "interaksi",
                "handoff",
                "serah",
                "grab",
                "pass",
                "shake",
            ],
        );
    let wants_dialogue = has_token(
        intent,
        &["emotional_dialogue", "dialogue", "dialog", "talk", "bicara", "speech"],
    ) || intent.actors.iter().any(|a| a.speech_active || a.emotion.is_some());
    let wants_mocap = has_token(intent, &["mocap_import", "mocap", "bvh", "retarget"])
        || intent.actors.iter().any(|a| a.has_mocap_ref || a.mocap_path.is_some());
    let wants_secondary = intent.actors.iter().any(|a| a.clothing_or_hair)
        || has_token(intent, &["hair", "rambut", "cape", "jubah", "scarf", "syal", "skirt"]);
    let wants_cloth = intent.actors.iter().any(|a| a.cloth_sim_deform)
        || has_token(intent, &["cloth_deform", "cloth", "kain", "pakaian"]);
    let wants_physics = has_token(intent, &["physics_impact", "physics", "ballistic", "fall", "throw"])
        || wants_run_jump
        || intent.props.iter().any(|p| p.physics_body);
    let wants_prop_carry = intent.props.iter().any(|p| p.carried) || wants_two_actor;
    let wants_camera = intent
        .camera_goal
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
        || has_token(intent, &["camera_follow", "camera", "kamera", "pan", "orbit", "follow"]);
    let wants_mograph = !intent.mograph_elements.is_empty()
        || has_token(intent, &["mograph_overlay", "mograph", "motion_graphics", "typography", "title", "lower_third"]);
    let wants_wind = intent.wind_active || has_token(intent, &["wind", "angin", "particle", "dust", "sparkles"]);

    // 1. Base locomotion vs mocap arbitration
    if wants_mocap {
        statuses.insert(
            MotionCapabilityId::BvhRetarget,
            (FeatureNeedStatus::Required, "Scene provides mocap reference".into()),
        );
        statuses.insert(
            MotionCapabilityId::MocapCleanup,
            (FeatureNeedStatus::Required, "Clean/ground mocap clip before evaluation".into()),
        );
        active_caps.insert(MotionCapabilityId::BvhRetarget);
        active_caps.insert(MotionCapabilityId::MocapCleanup);
        if wants_walk || wants_run_jump {
            conflict_rules.push(
                "Coordinate MocapRetarget and ProceduralLocomotion on separate windows or BlendMode::Additive with blendWindowSec".to_string(),
            );
        }
        if intent.actors.iter().all(|a| a.mocap_path.is_none()) {
            missing_inputs.push("Provide mocap_path (.bvh/.gltf) or markerTrack JSON for mocap retargeting".to_string());
        }
    }

    if wants_walk || wants_run_jump {
        statuses.insert(
            MotionCapabilityId::Locomotion,
            (FeatureNeedStatus::Required, "Character traversal / gait action requested".into()),
        );
        statuses.insert(
            MotionCapabilityId::GaitBlending,
            (FeatureNeedStatus::Required, "Smooth speed & stance-swing phase blending".into()),
        );
        statuses.insert(
            MotionCapabilityId::TwoBoneIk,
            (FeatureNeedStatus::Required, "Foot planting & limb reach IK".into()),
        );
        statuses.insert(
            MotionCapabilityId::FootLock,
            (FeatureNeedStatus::Required, "Prevent foot sliding during stance phase".into()),
        );
        active_caps.insert(MotionCapabilityId::Locomotion);
        active_caps.insert(MotionCapabilityId::GaitBlending);
        active_caps.insert(MotionCapabilityId::TwoBoneIk);
        active_caps.insert(MotionCapabilityId::FootLock);
    }

    if wants_run_jump {
        statuses.insert(
            MotionCapabilityId::BallisticTrajectory,
            (FeatureNeedStatus::Required, "Airborne jump arc & landing velocity continuity".into()),
        );
        statuses.insert(
            MotionCapabilityId::RigidBodyPhysics,
            (FeatureNeedStatus::Required, "Physics-coupled jump trajectory & landing impulse".into()),
        );
        active_caps.insert(MotionCapabilityId::BallisticTrajectory);
        active_caps.insert(MotionCapabilityId::RigidBodyPhysics);
        conflict_rules.push(
            "Disable FootLock stance pinning during airborne jump arc; re-engage TwoBoneIk upon landing recovery".to_string(),
        );
    } else if wants_physics {
        statuses.insert(
            MotionCapabilityId::RigidBodyPhysics,
            (FeatureNeedStatus::Required, "Dynamic physics props / collision requested".into()),
        );
        active_caps.insert(MotionCapabilityId::RigidBodyPhysics);
    }

    if wants_prop_carry || wants_two_actor {
        statuses.insert(
            MotionCapabilityId::AttachmentHandoff,
            (FeatureNeedStatus::Required, "Multi-actor interaction / prop carry-handoff graph".into()),
        );
        statuses.insert(
            MotionCapabilityId::TwoBoneIk,
            (FeatureNeedStatus::Required, "Contact-aware hand/arm IK during interaction".into()),
        );
        active_caps.insert(MotionCapabilityId::AttachmentHandoff);
        active_caps.insert(MotionCapabilityId::TwoBoneIk);
        if wants_physics {
            conflict_rules.push(
                "Attachment Carry precedes RigidBodyPhysics on carried prop until explicit Release/Detach".to_string(),
            );
        }
    }

    if wants_dialogue {
        statuses.insert(
            MotionCapabilityId::FacialExpression,
            (FeatureNeedStatus::Required, "Emotional expression, gaze, and blinking".into()),
        );
        active_caps.insert(MotionCapabilityId::FacialExpression);
        let speech_needed = intent.actors.iter().any(|a| a.speech_active)
            || has_token(intent, &["dialogue", "dialog", "lipsync", "lip_sync", "speech", "talk"]);
        if speech_needed {
            statuses.insert(
                MotionCapabilityId::LipSync,
                (FeatureNeedStatus::Required, "Speech viseme synchronization".into()),
            );
            active_caps.insert(MotionCapabilityId::LipSync);
            if intent.actors.iter().all(|a| a.audio_lipsync_path.is_none()) {
                missing_inputs.push("Provide WAV audio or precomputed lipsync track (.levels.json) for spoken dialogue".to_string());
            }
        }
    }

    if wants_secondary {
        statuses.insert(
            MotionCapabilityId::SpringSecondary,
            (FeatureNeedStatus::Optional, "Secondary hair/ribbon spring follow-through".into()),
        );
        active_caps.insert(MotionCapabilityId::SpringSecondary);
    }
    if wants_cloth {
        statuses.insert(
            MotionCapabilityId::ClothDeform,
            (FeatureNeedStatus::Optional, "XPBD cloth deformation requested".into()),
        );
        active_caps.insert(MotionCapabilityId::ClothDeform);
    }

    if wants_camera {
        statuses.insert(
            MotionCapabilityId::CameraTracking,
            (FeatureNeedStatus::Required, "Camera follow / framing goal active".into()),
        );
        active_caps.insert(MotionCapabilityId::CameraTracking);
    }

    if wants_mograph {
        statuses.insert(
            MotionCapabilityId::MotionGraphicsHtml,
            (FeatureNeedStatus::Required, "2D HTML/SVG/Shape motion graphics overlay".into()),
        );
        statuses.insert(
            MotionCapabilityId::KineticTypography,
            (FeatureNeedStatus::Optional, "Title/text animation alongside scene".into()),
        );
        active_caps.insert(MotionCapabilityId::MotionGraphicsHtml);
        active_caps.insert(MotionCapabilityId::KineticTypography);
    }

    if wants_wind {
        statuses.insert(
            MotionCapabilityId::ParticleWind,
            (FeatureNeedStatus::Optional, "Ambient wind / CPU effect pass".into()),
        );
        active_caps.insert(MotionCapabilityId::ParticleWind);
    }

    // Check explicit or implicit requests for Unavailable external capabilities
    let mut ext_checks: Vec<String> = intent.requested_external.clone();
    for tok in ["fbx", "remotion", "video_pose_estimation_3d", "video_to_motion_3d", "wham", "gvhmr"] {
        if has_token(intent, &[tok]) {
            ext_checks.push(tok.to_string());
        }
    }
    let mut seen_ext = BTreeSet::new();
    for raw in ext_checks {
        let norm = raw.trim().to_ascii_lowercase();
        if norm.is_empty() {
            continue;
        }
        if norm.contains("remotion") && seen_ext.insert("remotion".to_string()) {
            unavailable_requests.push(UnavailableFeatureRequest {
                requested: raw,
                reason: "Remotion is forbidden by browser-first architecture; use native HtmlMotion runtime".into(),
                local_fallback: "engine.html_am (aetheria-motion.js + headless Chromium CDP)".into(),
            });
        } else if norm.contains("fbx") && seen_ext.insert("fbx".to_string()) {
            unavailable_requests.push(UnavailableFeatureRequest {
                requested: raw,
                reason: "Proprietary FBX parser is not bundled natively in aetheria-rig".into(),
                local_fallback: "Convert asset externally to .glb/.gltf or .bvh before ingestion".into(),
            });
        } else if (norm.contains("video_pose")
            || norm.contains("video_to_motion")
            || norm.contains("wham")
            || norm.contains("gvhmr"))
            && seen_ext.insert("video_pose_estimation_3d".to_string())
        {
            statuses.insert(
                MotionCapabilityId::VideoPoseEstimation3d,
                (FeatureNeedStatus::Unavailable, "Unlicensed / uninstalled monocular 3D ML model weights".into()),
            );
            unavailable_requests.push(UnavailableFeatureRequest {
                requested: raw,
                reason: "Monocular 3D video pose sidecar is Unavailable (license/weight gate)".into(),
                local_fallback: "core/ref_extractor/marker_tracker.py + engine.mocap_retarget (BVH/marker solver)".into(),
            });
        }
    }

    // Fallback when a simple scene didn't match specific tags: keep minimal Html2d or Camera/Locomotion
    if active_caps.is_empty() && !unavailable_requests.is_empty() {
        statuses.insert(
            MotionCapabilityId::Locomotion,
            (FeatureNeedStatus::Optional, "Fallback base idle/pose evaluator".into()),
        );
        active_caps.insert(MotionCapabilityId::Locomotion);
    }

    let selected_caps_vec: Vec<MotionCapabilityId> = active_caps.iter().copied().collect();
    let selected_engines = if selected_caps_vec.is_empty() {
        Vec::new()
    } else {
        registry.resolve_execution_chain(&selected_caps_vec)?
    };

    // Populate Irrelevant / Unavailable classifications across full catalog for transparent inspection
    let all_caps = [
        MotionCapabilityId::Locomotion,
        MotionCapabilityId::GaitBlending,
        MotionCapabilityId::TwoBoneIk,
        MotionCapabilityId::FootLock,
        MotionCapabilityId::RigidBodyPhysics,
        MotionCapabilityId::BallisticTrajectory,
        MotionCapabilityId::BvhRetarget,
        MotionCapabilityId::MocapCleanup,
        MotionCapabilityId::SpringSecondary,
        MotionCapabilityId::ClothDeform,
        MotionCapabilityId::FacialExpression,
        MotionCapabilityId::LipSync,
        MotionCapabilityId::AttachmentHandoff,
        MotionCapabilityId::CameraTracking,
        MotionCapabilityId::MotionGraphicsHtml,
        MotionCapabilityId::KineticTypography,
        MotionCapabilityId::ParticleWind,
        MotionCapabilityId::VideoPoseEstimation3d,
    ];

    let mut classification = Vec::with_capacity(all_caps.len());
    for cap in all_caps {
        let engine_opt = registry.find_for_capability(cap).into_iter().next();
        let engine_id = engine_opt.map(|e| e.id.clone());
        let (status, reason) = if let Some(pair) = statuses.get(&cap) {
            pair.clone()
        } else if engine_opt.is_some_and(|e| matches!(e.readiness, EngineReadiness::Unavailable | EngineReadiness::Stub)) {
            (FeatureNeedStatus::Unavailable, "Engine not ready or unlicensed".to_string())
        } else {
            (FeatureNeedStatus::Irrelevant, "Not needed by current scene context".to_string())
        };
        classification.push(FeatureClassificationItem {
            capability: cap,
            engine_id,
            status,
            reason,
        });
    }

    Ok(FeatureSelectionPlan {
        selected_engines,
        selected_capabilities: selected_caps_vec,
        classification,
        unavailable_requests,
        conflict_resolution_rules: conflict_rules,
        missing_inputs,
    })
}

pub fn select_motion_features_default(
    intent: &SceneMotionIntent,
) -> Result<FeatureSelectionPlan, String> {
    let reg = discover_motion_engines();
    select_motion_features(intent, &reg)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status_of(plan: &FeatureSelectionPlan, cap: MotionCapabilityId) -> FeatureNeedStatus {
        plan.classification
            .iter()
            .find(|c| c.capability == cap)
            .map(|c| c.status)
            .unwrap()
    }

    #[test]
    fn simple_walk_selects_locomotion_ik_secondary_and_marks_dialogue_physics_irrelevant() {
        let intent = SceneMotionIntent {
            summary: "Satu karakter berjalan santai dengan rambut tertiup ringan".to_string(),
            actors: vec![SceneActorIntent {
                id: "hero".to_string(),
                clothing_or_hair: true,
                ..Default::default()
            }],
            actions: vec!["walk".to_string()],
            ..Default::default()
        };
        let plan = select_motion_features_default(&intent).expect("walk plan");
        assert_eq!(status_of(&plan, MotionCapabilityId::Locomotion), FeatureNeedStatus::Required);
        assert_eq!(status_of(&plan, MotionCapabilityId::TwoBoneIk), FeatureNeedStatus::Required);
        assert_eq!(status_of(&plan, MotionCapabilityId::SpringSecondary), FeatureNeedStatus::Optional);
        assert_eq!(status_of(&plan, MotionCapabilityId::LipSync), FeatureNeedStatus::Irrelevant);
        assert_eq!(status_of(&plan, MotionCapabilityId::RigidBodyPhysics), FeatureNeedStatus::Irrelevant);
    }

    #[test]
    fn run_jump_land_enables_ballistic_physics_and_recovery_rule() {
        let intent = SceneMotionIntent {
            summary: "Karakter berlari kencang lalu melompat rintangan dan mendarat".to_string(),
            actors: vec![SceneActorIntent { id: "runner".into(), ..Default::default() }],
            actions: vec!["run_jump_land".into()],
            ..Default::default()
        };
        let plan = select_motion_features_default(&intent).expect("run_jump_land plan");
        assert!(plan.selected_capabilities.contains(&MotionCapabilityId::Locomotion));
        assert!(plan.selected_capabilities.contains(&MotionCapabilityId::BallisticTrajectory));
        assert!(plan.selected_capabilities.contains(&MotionCapabilityId::RigidBodyPhysics));
        assert!(plan.conflict_resolution_rules.iter().any(|r| r.contains("FootLock")));
    }

    #[test]
    fn emotional_dialogue_excludes_running_and_reports_missing_audio_honestly() {
        let intent = SceneMotionIntent {
            summary: "Dialog emosional dekat dengan kontak mata".to_string(),
            actors: vec![SceneActorIntent {
                id: "speaker".into(),
                speech_active: true,
                emotion: Some("sad".into()),
                ..Default::default()
            }],
            actions: vec!["emotional_dialogue".into()],
            ..Default::default()
        };
        let plan = select_motion_features_default(&intent).expect("dialogue plan");
        assert_eq!(status_of(&plan, MotionCapabilityId::FacialExpression), FeatureNeedStatus::Required);
        assert_eq!(status_of(&plan, MotionCapabilityId::LipSync), FeatureNeedStatus::Required);
        assert_eq!(status_of(&plan, MotionCapabilityId::RigidBodyPhysics), FeatureNeedStatus::Irrelevant);
        assert_eq!(status_of(&plan, MotionCapabilityId::Locomotion), FeatureNeedStatus::Irrelevant);
        assert!(!plan.missing_inputs.is_empty());
    }

    #[test]
    fn unavailable_external_requests_surface_honest_fallbacks() {
        let intent = SceneMotionIntent {
            summary: "Import karakter fbx lalu render via remotion".to_string(),
            requested_external: vec!["fbx_import".into(), "remotion".into(), "video_to_motion_3d".into()],
            ..Default::default()
        };
        let plan = select_motion_features_default(&intent).expect("unavailable check");
        assert_eq!(plan.unavailable_requests.len(), 3);
        assert_eq!(status_of(&plan, MotionCapabilityId::VideoPoseEstimation3d), FeatureNeedStatus::Unavailable);
    }
}
