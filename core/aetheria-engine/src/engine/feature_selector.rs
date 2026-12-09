//! Unified Motion Fase 3 — Contextual Intelligent Feature Selector (`T016`).
//!
//! Translates `SceneMotionIntent` from LLM / Storyboard into a minimal,
//! dependency-ordered `FeatureSelectionPlan` classifying capabilities as
//! `Required | Optional | Irrelevant | Unavailable` rather than blindly
//! activating every solver in `MotionEngineRegistry`.

use crate::engine::motion_registry::{
    discover_motion_engines, EngineReadiness, MotionCapabilityId, MotionEngineRegistry,
    SpecializedEngineDescriptor,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

fn levenshtein(a: &str, b: &str) -> usize {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    if ac.is_empty() {
        return bc.len();
    }
    if bc.is_empty() {
        return ac.len();
    }
    let mut prev: Vec<usize> = (0..=bc.len()).collect();
    let mut curr = vec![0usize; bc.len() + 1];
    for (i, &ca) in ac.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &cb) in bc.iter().enumerate() {
            let cost = usize::from(ca != cb);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[bc.len()]
}

fn closest_candidates<'a, I>(query: &str, candidates: I, limit: usize) -> Vec<String>
where
    I: IntoIterator<Item = &'a str>,
{
    let q = query.trim().to_ascii_lowercase();
    let mut scored: Vec<(usize, &'a str)> = candidates
        .into_iter()
        .map(|c| (levenshtein(&q, &c.to_ascii_lowercase()), c))
        .collect();
    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
    scored
        .into_iter()
        .take(limit)
        .map(|(_, c)| c.to_string())
        .collect()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnavailableAliasInfo {
    pub reason: String,
    pub local_fallback: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityAliasCatalog {
    pub version: u32,
    pub aliases: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub unavailable_external: BTreeMap<String, UnavailableAliasInfo>,
}

impl CapabilityAliasCatalog {
    pub fn load_embedded() -> Result<Self, String> {
        Self::from_json_str(include_str!("../../assets/motion_capability_aliases.json"))
    }

    pub fn from_json_str(raw: &str) -> Result<Self, String> {
        let parsed: Self = serde_json::from_str(raw)
            .map_err(|e| format!("[CHECK] invalid motion_capability_aliases.json: {e}"))?;
        if parsed.version != 1 {
            return Err("[CHECK] motion_capability_aliases.json version must be 1".into());
        }
        Ok(parsed)
    }
}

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
    /// Typed capabilities explicitly selected by the LLM (`MotionCapabilityId` snake_case names).
    #[serde(default)]
    pub capabilities: Vec<String>,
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
    /// Typed scene plan (`beats[]`, actors, props, camera, physics, style) for lossless M2 compilation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene_plan: Option<super::scene_plan::ScenePlanSpec>,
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
    #[serde(default)]
    pub normalized: Vec<String>,
    #[serde(default)]
    pub unsupported: Vec<String>,
}

fn cap_snake_name(cap: MotionCapabilityId) -> String {
    serde_json::to_value(cap)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

fn parse_canonical_capability(
    raw: &str,
    registry: &MotionEngineRegistry,
) -> Result<MotionCapabilityId, String> {
    let norm = raw.trim().to_ascii_lowercase().replace('-', "_");
    let all_caps = [
        MotionCapabilityId::Locomotion,
        MotionCapabilityId::GaitBlending,
        MotionCapabilityId::TwoBoneIk,
        MotionCapabilityId::CcdIk,
        MotionCapabilityId::FootLock,
        MotionCapabilityId::RigidBodyPhysics,
        MotionCapabilityId::BallisticTrajectory,
        MotionCapabilityId::BvhRetarget,
        MotionCapabilityId::GltfRetarget,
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
    let mut valid_names: Vec<String> = Vec::new();
    for cap in all_caps {
        let name = cap_snake_name(cap);
        if name == norm {
            return Ok(cap);
        }
        if !registry.find_for_capability(cap).is_empty()
            || cap == MotionCapabilityId::VideoPoseEstimation3d
        {
            valid_names.push(name);
        }
    }
    let refs: Vec<&str> = valid_names.iter().map(String::as_str).collect();
    let cand = closest_candidates(&norm, refs, 3);
    Err(format!(
        "[CHECK] capability '{}' is unknown in registry; didYouMean: {:?}",
        raw, cand
    ))
}

/// Evaluates `SceneMotionIntent` against `MotionEngineRegistry` using LLM-selected `capabilities[]`
/// or exact data-driven aliases (`assets/motion_capability_aliases.json`), never substring guessing.
pub fn select_motion_features(
    intent: &SceneMotionIntent,
    registry: &MotionEngineRegistry,
) -> Result<FeatureSelectionPlan, String> {
    if intent.summary.trim().is_empty()
        && intent.capabilities.is_empty()
        && intent.actions.is_empty()
        && intent.scene_plan.is_none()
    {
        return Err(
            "[CHECK] SceneMotionIntent requires summary, capabilities, actions, or scenePlan"
                .to_string(),
        );
    }
    let catalog = CapabilityAliasCatalog::load_embedded()?;
    select_motion_features_with_catalog(intent, registry, &catalog)
}

fn push_unavailable_alias(
    catalog: &CapabilityAliasCatalog,
    key: &str,
    raw_req: &str,
    seen_ext: &mut BTreeSet<String>,
    statuses: &mut BTreeMap<MotionCapabilityId, (FeatureNeedStatus, String)>,
    unavailable_requests: &mut Vec<UnavailableFeatureRequest>,
) -> bool {
    if let Some(info) = catalog.unavailable_external.get(key) {
        if seen_ext.insert(key.to_string()) {
            if key.contains("video") || key == "wham" || key == "gvhmr" {
                statuses.insert(
                    MotionCapabilityId::VideoPoseEstimation3d,
                    (FeatureNeedStatus::Unavailable, info.reason.clone()),
                );
            }
            unavailable_requests.push(UnavailableFeatureRequest {
                requested: raw_req.to_string(),
                reason: info.reason.clone(),
                local_fallback: info.local_fallback.clone(),
            });
        }
        true
    } else {
        false
    }
}

pub fn select_motion_features_with_catalog(
    intent: &SceneMotionIntent,
    registry: &MotionEngineRegistry,
    catalog: &CapabilityAliasCatalog,
) -> Result<FeatureSelectionPlan, String> {
    if intent.summary.trim().is_empty()
        && intent.capabilities.is_empty()
        && intent.actions.is_empty()
        && intent.scene_plan.is_none()
    {
        return Err(
            "[CHECK] SceneMotionIntent requires summary, capabilities, actions, or scenePlan"
                .to_string(),
        );
    }

    let mut statuses: BTreeMap<MotionCapabilityId, (FeatureNeedStatus, String)> = BTreeMap::new();
    let mut active_caps: BTreeSet<MotionCapabilityId> = BTreeSet::new();
    let mut conflict_rules: Vec<String> = Vec::new();
    let mut missing_inputs: Vec<String> = Vec::new();
    let mut unavailable_requests: Vec<UnavailableFeatureRequest> = Vec::new();
    let mut normalized: Vec<String> = Vec::new();
    let mut unsupported: Vec<String> = Vec::new();

    let mut seen_ext = BTreeSet::new();

    // 1. Explicit typed capabilities[] chosen by LLM (validated strictly against registry)
    for (idx, raw_cap) in intent.capabilities.iter().enumerate() {
        let cap = parse_canonical_capability(raw_cap, registry)?;
        let canonical = cap_snake_name(cap);
        if raw_cap.trim() != canonical {
            normalized.push(format!(
                "capabilities[{idx}]='{}' -> '{}'",
                raw_cap.trim(),
                canonical
            ));
        }
        if cap == MotionCapabilityId::VideoPoseEstimation3d {
            let _ = push_unavailable_alias(
                catalog,
                "video_pose_estimation_3d",
                raw_cap,
                &mut seen_ext,
                &mut statuses,
                &mut unavailable_requests,
            );
            continue;
        }
        statuses.insert(
            cap,
            (
                FeatureNeedStatus::Required,
                "Explicitly selected in intent.capabilities".into(),
            ),
        );
        active_caps.insert(cap);
    }

    // 2. Legacy actions[] accepted ONLY via exact match in CapabilityAliasCatalog (recorded in normalized[])
    if intent.capabilities.is_empty() {
        let mut alias_keys: Vec<&str> = catalog.aliases.keys().map(String::as_str).collect();
        alias_keys.extend(catalog.unavailable_external.keys().map(String::as_str));
        for (idx, raw_act) in intent.actions.iter().enumerate() {
            let key = raw_act.trim().to_ascii_lowercase().replace('-', "_");
            if key.is_empty() {
                continue;
            }
            if push_unavailable_alias(
                catalog,
                &key,
                raw_act,
                &mut seen_ext,
                &mut statuses,
                &mut unavailable_requests,
            ) {
                continue;
            }
            if let Some(mapped) = catalog.aliases.get(&key) {
                normalized.push(format!(
                    "actions[{idx}]='{}' -> {:?}",
                    raw_act.trim(),
                    mapped
                ));
                for cap_name in mapped {
                    let cap = parse_canonical_capability(cap_name, registry)?;
                    statuses.insert(
                        cap,
                        (
                            FeatureNeedStatus::Required,
                            format!("Exact data alias from actions[{idx}]"),
                        ),
                    );
                    active_caps.insert(cap);
                }
            } else {
                let cand = closest_candidates(&key, alias_keys.iter().copied(), 3);
                if cand.first().is_some_and(|c| levenshtein(&key, c) <= 2) {
                    return Err(format!(
                        "[CHECK] action '{}' is unknown; didYouMean: {:?}",
                        raw_act, cand
                    ));
                }
                unsupported.push(format!(
                    "action '{}' is not in the capabilities catalog; select capabilities[] or an explicit recipe",
                    raw_act
                ));
            }
        }
    }

    // 3. Structured actor / prop / camera / mograph flags (no free-text summary guessing)
    if intent
        .actors
        .iter()
        .any(|a| a.has_mocap_ref || a.mocap_path.is_some())
    {
        statuses.insert(
            MotionCapabilityId::BvhRetarget,
            (
                FeatureNeedStatus::Required,
                "Actor provides mocap ref".into(),
            ),
        );
        statuses.insert(
            MotionCapabilityId::MocapCleanup,
            (
                FeatureNeedStatus::Required,
                "Clean/ground mocap clip".into(),
            ),
        );
        active_caps.insert(MotionCapabilityId::BvhRetarget);
        active_caps.insert(MotionCapabilityId::MocapCleanup);
    }
    if intent.actors.iter().any(|a| a.clothing_or_hair) {
        statuses
            .entry(MotionCapabilityId::SpringSecondary)
            .or_insert((
                FeatureNeedStatus::Optional,
                "Secondary hair/ribbon spring follow-through".into(),
            ));
        active_caps.insert(MotionCapabilityId::SpringSecondary);
    }
    if intent.actors.iter().any(|a| a.cloth_sim_deform) {
        statuses.entry(MotionCapabilityId::ClothDeform).or_insert((
            FeatureNeedStatus::Optional,
            "XPBD cloth deformation requested".into(),
        ));
        active_caps.insert(MotionCapabilityId::ClothDeform);
    }
    if intent
        .actors
        .iter()
        .any(|a| a.speech_active || a.emotion.is_some())
    {
        statuses
            .entry(MotionCapabilityId::FacialExpression)
            .or_insert((
                FeatureNeedStatus::Required,
                "Actor emotion/speech active".into(),
            ));
        active_caps.insert(MotionCapabilityId::FacialExpression);
        if intent.actors.iter().any(|a| a.speech_active) {
            statuses
                .entry(MotionCapabilityId::LipSync)
                .or_insert((FeatureNeedStatus::Required, "Actor speech active".into()));
            active_caps.insert(MotionCapabilityId::LipSync);
        }
    }
    if intent.props.iter().any(|p| p.physics_body) {
        statuses
            .entry(MotionCapabilityId::RigidBodyPhysics)
            .or_insert((FeatureNeedStatus::Required, "Prop physics_body=true".into()));
        active_caps.insert(MotionCapabilityId::RigidBodyPhysics);
    }
    if intent.props.iter().any(|p| p.carried) {
        statuses
            .entry(MotionCapabilityId::AttachmentHandoff)
            .or_insert((FeatureNeedStatus::Required, "Prop carried=true".into()));
        statuses.entry(MotionCapabilityId::TwoBoneIk).or_insert((
            FeatureNeedStatus::Required,
            "Hand IK for carried prop".into(),
        ));
        active_caps.insert(MotionCapabilityId::AttachmentHandoff);
        active_caps.insert(MotionCapabilityId::TwoBoneIk);
    }
    if intent
        .camera_goal
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
    {
        statuses
            .entry(MotionCapabilityId::CameraTracking)
            .or_insert((FeatureNeedStatus::Required, "cameraGoal active".into()));
        active_caps.insert(MotionCapabilityId::CameraTracking);
    }
    if !intent.mograph_elements.is_empty() {
        statuses
            .entry(MotionCapabilityId::MotionGraphicsHtml)
            .or_insert((
                FeatureNeedStatus::Required,
                "mographElements non-empty".into(),
            ));
        statuses
            .entry(MotionCapabilityId::KineticTypography)
            .or_insert((
                FeatureNeedStatus::Optional,
                "mographElements text/card support".into(),
            ));
        active_caps.insert(MotionCapabilityId::MotionGraphicsHtml);
        active_caps.insert(MotionCapabilityId::KineticTypography);
    }
    if intent.wind_active {
        statuses
            .entry(MotionCapabilityId::ParticleWind)
            .or_insert((FeatureNeedStatus::Optional, "windActive=true".into()));
        active_caps.insert(MotionCapabilityId::ParticleWind);
    }

    // 4. Exact requested_external checks
    for raw in &intent.requested_external {
        let key = raw.trim().to_ascii_lowercase().replace('-', "_");
        if key.is_empty() {
            continue;
        }
        if !push_unavailable_alias(
            catalog,
            &key,
            raw,
            &mut seen_ext,
            &mut statuses,
            &mut unavailable_requests,
        ) {
            unsupported.push(format!(
                "requestedExternal '{}' is not available in registry",
                raw
            ));
        }
    }

    // 5. Dependency-derived conflict rules & missing input checks
    if active_caps.contains(&MotionCapabilityId::BvhRetarget) {
        if active_caps.contains(&MotionCapabilityId::Locomotion) {
            conflict_rules.push(
                "Coordinate MocapRetarget and ProceduralLocomotion on separate windows or BlendMode::Additive with blendWindowSec".to_string(),
            );
        }
        if intent.actors.iter().all(|a| a.mocap_path.is_none()) {
            missing_inputs.push(
                "Provide mocap_path (.bvh/.gltf) or markerTrack JSON for mocap retargeting"
                    .to_string(),
            );
        }
    }
    if active_caps.contains(&MotionCapabilityId::BallisticTrajectory)
        && active_caps.contains(&MotionCapabilityId::FootLock)
    {
        conflict_rules.push(
            "Disable FootLock stance pinning during airborne jump arc; re-engage TwoBoneIk upon landing recovery".to_string(),
        );
    }
    if active_caps.contains(&MotionCapabilityId::AttachmentHandoff)
        && active_caps.contains(&MotionCapabilityId::RigidBodyPhysics)
    {
        conflict_rules.push(
            "Attachment Carry precedes RigidBodyPhysics on carried prop until explicit Release/Detach".to_string(),
        );
    }
    if active_caps.contains(&MotionCapabilityId::LipSync)
        && intent.actors.iter().all(|a| a.audio_lipsync_path.is_none())
    {
        missing_inputs.push(
            "Provide WAV audio or precomputed lipsync track (.levels.json) for spoken dialogue"
                .to_string(),
        );
    }

    // Never silently pretend an empty free-text summary succeeded
    if active_caps.is_empty() && unavailable_requests.is_empty() && unsupported.is_empty() {
        unsupported.push(
            "No capabilities[] or explicit action aliases in SceneMotionIntent; pick capabilities[] via discover_capabilities or use a recipe".to_string(),
        );
    }

    let selected_caps_vec: Vec<MotionCapabilityId> = active_caps.iter().copied().collect();
    let selected_engines = if selected_caps_vec.is_empty() {
        Vec::new()
    } else {
        registry.resolve_execution_chain(&selected_caps_vec)?
    };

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
        } else if engine_opt.is_some_and(|e| {
            matches!(
                e.readiness,
                EngineReadiness::Unavailable | EngineReadiness::Stub
            )
        }) {
            (
                FeatureNeedStatus::Unavailable,
                "Engine not ready or unlicensed".to_string(),
            )
        } else {
            (
                FeatureNeedStatus::Irrelevant,
                "Not needed by current scene context".to_string(),
            )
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
        normalized,
        unsupported,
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
        assert_eq!(
            status_of(&plan, MotionCapabilityId::Locomotion),
            FeatureNeedStatus::Required
        );
        assert_eq!(
            status_of(&plan, MotionCapabilityId::TwoBoneIk),
            FeatureNeedStatus::Required
        );
        assert_eq!(
            status_of(&plan, MotionCapabilityId::SpringSecondary),
            FeatureNeedStatus::Optional
        );
        assert_eq!(
            status_of(&plan, MotionCapabilityId::LipSync),
            FeatureNeedStatus::Irrelevant
        );
        assert_eq!(
            status_of(&plan, MotionCapabilityId::RigidBodyPhysics),
            FeatureNeedStatus::Irrelevant
        );
    }

    #[test]
    fn run_jump_land_enables_ballistic_physics_and_recovery_rule() {
        let intent = SceneMotionIntent {
            summary: "Karakter berlari kencang lalu melompat rintangan dan mendarat".to_string(),
            actors: vec![SceneActorIntent {
                id: "runner".into(),
                ..Default::default()
            }],
            actions: vec!["run_jump_land".into()],
            ..Default::default()
        };
        let plan = select_motion_features_default(&intent).expect("run_jump_land plan");
        assert!(plan
            .selected_capabilities
            .contains(&MotionCapabilityId::Locomotion));
        assert!(plan
            .selected_capabilities
            .contains(&MotionCapabilityId::BallisticTrajectory));
        assert!(plan
            .selected_capabilities
            .contains(&MotionCapabilityId::RigidBodyPhysics));
        assert!(plan
            .conflict_resolution_rules
            .iter()
            .any(|r| r.contains("FootLock")));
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
        assert_eq!(
            status_of(&plan, MotionCapabilityId::FacialExpression),
            FeatureNeedStatus::Required
        );
        assert_eq!(
            status_of(&plan, MotionCapabilityId::LipSync),
            FeatureNeedStatus::Required
        );
        assert_eq!(
            status_of(&plan, MotionCapabilityId::RigidBodyPhysics),
            FeatureNeedStatus::Irrelevant
        );
        assert_eq!(
            status_of(&plan, MotionCapabilityId::Locomotion),
            FeatureNeedStatus::Irrelevant
        );
        assert!(!plan.missing_inputs.is_empty());
    }

    #[test]
    fn unavailable_external_requests_surface_honest_fallbacks() {
        let intent = SceneMotionIntent {
            summary: "Import karakter fbx lalu render via remotion".to_string(),
            requested_external: vec![
                "fbx_import".into(),
                "remotion".into(),
                "video_to_motion_3d".into(),
            ],
            ..Default::default()
        };
        let plan = select_motion_features_default(&intent).expect("unavailable check");
        assert_eq!(plan.unavailable_requests.len(), 3);
        assert_eq!(
            status_of(&plan, MotionCapabilityId::VideoPoseEstimation3d),
            FeatureNeedStatus::Unavailable
        );
    }

    #[test]
    fn u2_explicit_capabilities_25_typos_12_counter_briefs_and_12_free_verbs() {
        let reg = discover_motion_engines();
        // 1. Explicit LLM-selected capabilities[] resolve chain cleanly
        let exp = SceneMotionIntent {
            summary: "custom scene".into(),
            capabilities: vec!["locomotion".into(), "camera_tracking".into()],
            ..Default::default()
        };
        let plan_exp = select_motion_features(&exp, &reg).expect("explicit caps");
        assert!(plan_exp
            .selected_capabilities
            .contains(&MotionCapabilityId::Locomotion));
        assert!(plan_exp
            .selected_capabilities
            .contains(&MotionCapabilityId::CameraTracking));
        assert!(plan_exp.unsupported.is_empty());

        // 2. >= 25 capability typos -> 100% rejected with [CHECK] and >= 90% top-1 didYouMean
        let typos = [
            ("locomotn", "locomotion"),
            ("locomoton", "locomotion"),
            ("gait_blendng", "gait_blending"),
            ("two_bon_ik", "two_bone_ik"),
            ("ccd_k", "ccd_ik"),
            ("fot_lock", "foot_lock"),
            ("foot_lok", "foot_lock"),
            ("rigd_body_physics", "rigid_body_physics"),
            ("rigid_body_physic", "rigid_body_physics"),
            ("balistic_trajectory", "ballistic_trajectory"),
            ("bvh_retaget", "bvh_retarget"),
            ("gltf_retaget", "gltf_retarget"),
            ("mocap_cleanp", "mocap_cleanup"),
            ("spring_secondry", "spring_secondary"),
            ("cloth_defrm", "cloth_deform"),
            ("facial_expresson", "facial_expression"),
            ("facal_expression", "facial_expression"),
            ("lip_syn", "lip_sync"),
            ("attachment_handof", "attachment_handoff"),
            ("camera_trackng", "camera_tracking"),
            ("camra_tracking", "camera_tracking"),
            ("motion_graphcs_html", "motion_graphics_html"),
            ("kinetic_typogrphy", "kinetic_typography"),
            ("particle_wnd", "particle_wind"),
            ("partcle_wind", "particle_wind"),
        ];
        let mut top1_hits = 0usize;
        for (bad, expected) in typos {
            let err = select_motion_features(
                &SceneMotionIntent {
                    summary: "typo".into(),
                    capabilities: vec![bad.into()],
                    ..Default::default()
                },
                &reg,
            )
            .unwrap_err();
            assert!(
                err.contains("[CHECK]"),
                "missing [CHECK] for {bad}: {err}"
            );
            if err.contains(&format!("didYouMean: [\"{expected}\"")) {
                top1_hits += 1;
            }
        }
        assert!(
            top1_hits * 10 >= typos.len() * 9,
            "top-1 didYouMean {top1_hits}/{} < 90%",
            typos.len()
        );

        // 3. 12 counter-briefs (landscape, panik, panci, jalan raya, air terjun, etc.) trigger ZERO capabilities
        for counter in [
            "A calm landscape with a small island",
            "Anak panik melihat kupu-kupu",
            "Uap naik dari panci di atas meja",
            "Mobil melaju di jalan raya yang sepi",
            "Prune old branches before autumn waterfall",
            "Passing passport control at the airport",
            "Windmill company banner on a quiet hill",
            "Running water in a shallow stream",
            "Throwback photo of an old bridge",
            "Ballad of a quiet harbor",
            "Dialog kotak kayu di gudang tua",
            "Title deed of the farmhouse",
        ] {
            let p = select_motion_features(
                &SceneMotionIntent {
                    summary: counter.into(),
                    ..Default::default()
                },
                &reg,
            )
            .unwrap();
            assert!(
                p.selected_capabilities.is_empty(),
                "counter '{counter}' triggered {:?}",
                p.selected_capabilities
            );
            assert!(
                !p.unsupported.is_empty(),
                "empty free-text '{counter}' must report unsupported"
            );
        }

        // 4. 12 free verbs outside catalog -> honest unsupported, never silent empty success
        for verb in [
            "terbang",
            "menari_balet",
            "memotong_sayur",
            "memanjat_tebing",
            "berenang",
            "mendayung",
            "meluncur_es",
            "menyelam",
            "memanah",
            "mengukir",
            "menyulam",
            "bersepeda",
        ] {
            let p = select_motion_features(
                &SceneMotionIntent {
                    summary: "free verb".into(),
                    actions: vec![verb.into()],
                    ..Default::default()
                },
                &reg,
            )
            .unwrap();
            assert!(p.selected_capabilities.is_empty());
            assert!(
                !p.unsupported.is_empty(),
                "free verb '{verb}' must report unsupported"
            );
        }

        // 5. U2 rg check: non-test feature_selector.rs has zero `has_token` substring matcher
        let src = include_str!("feature_selector.rs");
        let non_test = src.split("#[cfg(test)]").next().unwrap_or(src);
        assert!(
            !non_test.contains("has_token"),
            "has_token must not exist in non-test Rust"
        );
    }
}
