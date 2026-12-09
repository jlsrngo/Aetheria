//! Specialized Motion Engine Registry (`T009` / `unified-motion` Fase 1).
//!
//! Single capability-driven discovery catalog mapping every real motion solver in
//! Aetheria (`aetheria-motion`, `aetheria-render`, `studio::physics_bridge`, HTML runtime)
//! without duplicating runtimes or hardcoding ad-hoc engine switches.

use motion_core::UniversalDomain;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Functional motion capabilities selectable by scene context or LLM orchestrator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionCapabilityId {
    Locomotion,
    GaitBlending,
    TwoBoneIk,
    CcdIk,
    FootLock,
    RigidBodyPhysics,
    StaticMeshCollision,
    BallisticTrajectory,
    BvhRetarget,
    GltfRetarget,
    MocapCleanup,
    SpringSecondary,
    ClothDeform,
    BoneCollidedCloth,
    FacialExpression,
    LipSync,
    AttachmentHandoff,
    CameraTracking,
    MotionGraphicsHtml,
    KineticTypography,
    ParticleWind,
    ParticleEmitter3d,
    VideoPoseEstimation3d,
}

impl MotionCapabilityId {
    /// Parses snake_case or alias strings into canonical `MotionCapabilityId`.
    pub fn from_name(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "locomotion" => Some(Self::Locomotion),
            "gait_blending" | "gait" => Some(Self::GaitBlending),
            "two_bone_ik" | "ik" | "limb_ik" => Some(Self::TwoBoneIk),
            "ccd_ik" => Some(Self::CcdIk),
            "foot_lock" | "foot_ik" => Some(Self::FootLock),
            "rigid_body_physics" | "physics" => Some(Self::RigidBodyPhysics),
            "static_mesh_collision" | "trimesh" | "concave_collision" => {
                Some(Self::StaticMeshCollision)
            }
            "ballistic_trajectory" | "ballistic_physics" | "trajectory" => {
                Some(Self::BallisticTrajectory)
            }
            "bvh_retarget" | "bvh" => Some(Self::BvhRetarget),
            "gltf_retarget" => Some(Self::GltfRetarget),
            "mocap_cleanup" | "mocap" => Some(Self::MocapCleanup),
            "spring_secondary" | "secondary_motion" => Some(Self::SpringSecondary),
            "cloth_deform" | "cloth" => Some(Self::ClothDeform),
            "bone_collided_cloth" | "actor_cloth" => Some(Self::BoneCollidedCloth),
            "facial_expression" | "facial" => Some(Self::FacialExpression),
            "lip_sync" | "lipsync" | "facial_lipsync" => Some(Self::LipSync),
            "attachment_handoff" | "interaction" | "handoff" => Some(Self::AttachmentHandoff),
            "camera_tracking" | "camera" => Some(Self::CameraTracking),
            "motion_graphics_html" | "html_motion" | "mograph" => Some(Self::MotionGraphicsHtml),
            "kinetic_typography" | "typography" => Some(Self::KineticTypography),
            "particle_wind" | "wind" | "effects" => Some(Self::ParticleWind),
            "particle_emitter_3d" | "particles_3d" | "emitter_3d" => Some(Self::ParticleEmitter3d),
            "video_pose_estimation_3d" | "video_to_motion_3d" => Some(Self::VideoPoseEstimation3d),
            _ => None,
        }
    }
}

/// Truthful implementation & availability status in the shipped codebase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineReadiness {
    ProductionReady,
    ImplementedLimited,
    Stub,
    Unavailable,
}

impl EngineReadiness {
    pub fn is_usable(self) -> bool {
        matches!(self, Self::ProductionReady | Self::ImplementedLimited)
    }
}

/// Joint or transform ownership surface to coordinate multi-engine composition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JointOrTransformTarget {
    RootTransform,
    LowerBodyLimbs,
    UpperBodyLimbs,
    SpineNeckHead,
    HandsAndFingers,
    FacialChannels,
    SecondaryChains,
    ClothMesh,
    CameraRig,
    SceneObjects,
    Html2dStage,
    ScreenPostEffects,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpecializedEngineDescriptor {
    pub id: String,
    pub name: String,
    pub adapter_entrypoint: String,
    pub provides_capabilities: Vec<MotionCapabilityId>,
    pub supported_domains: Vec<UniversalDomain>,
    pub depends_on: Vec<MotionCapabilityId>,
    pub conflicts_with: Vec<MotionCapabilityId>,
    pub ownership_targets: Vec<JointOrTransformTarget>,
    pub readiness: EngineReadiness,
    pub notes: String,
}

/// Registry holding all built-in specialized motion engines.
#[derive(Debug, Clone)]
pub struct MotionEngineRegistry {
    engines: Vec<SpecializedEngineDescriptor>,
}

impl MotionEngineRegistry {
    pub fn engines(&self) -> &[SpecializedEngineDescriptor] {
        &self.engines
    }

    pub fn get(&self, id: &str) -> Option<&SpecializedEngineDescriptor> {
        self.engines.iter().find(|e| e.id == id)
    }

    /// Finds engines that provide a given capability and returns the highest-readiness match first.
    pub fn find_for_capability(
        &self,
        cap: MotionCapabilityId,
    ) -> Vec<&SpecializedEngineDescriptor> {
        let mut matches: Vec<&SpecializedEngineDescriptor> = self
            .engines
            .iter()
            .filter(|e| e.provides_capabilities.contains(&cap))
            .collect();
        matches.sort_by_key(|e| e.readiness);
        matches
    }

    /// Resolves a minimal topologically ordered chain of usable engines for the requested capabilities.
    /// Rejects `Stub` / `Unavailable` requirements with a structured `[CHECK]` error.
    pub fn resolve_execution_chain(
        &self,
        required: &[MotionCapabilityId],
    ) -> Result<Vec<SpecializedEngineDescriptor>, String> {
        if required.is_empty() {
            return Err("[CHECK] At least one motion capability must be requested".to_string());
        }

        let mut chosen_by_id: BTreeMap<String, SpecializedEngineDescriptor> = BTreeMap::new();
        let mut stack: Vec<MotionCapabilityId> = required.to_vec();
        let mut seen_caps: BTreeSet<MotionCapabilityId> = BTreeSet::new();

        while let Some(cap) = stack.pop() {
            if !seen_caps.insert(cap) {
                continue;
            }
            let candidates = self.find_for_capability(cap);
            let usable = candidates.iter().copied().find(|e| e.readiness.is_usable());

            let Some(engine) = usable else {
                let status_note = candidates
                    .first()
                    .map(|c| format!("{:?} ({})", c.readiness, c.notes))
                    .unwrap_or_else(|| "no engine registered".to_string());
                return Err(format!(
                    "[CHECK] Capability '{:?}' is unavailable: {}",
                    cap, status_note
                ));
            };

            for dep in &engine.depends_on {
                stack.push(*dep);
            }
            chosen_by_id.insert(engine.id.clone(), engine.clone());
        }

        // Verify explicit capability conflict constraints across selected engines.
        let selected_caps: BTreeSet<MotionCapabilityId> = chosen_by_id
            .values()
            .flat_map(|e| e.provides_capabilities.iter().copied())
            .collect();
        for eng in chosen_by_id.values() {
            for conflict in &eng.conflicts_with {
                if selected_caps.contains(conflict) {
                    return Err(format!(
                        "[CHECK] Selected engine '{}' conflicts with capability '{:?}'",
                        eng.id, conflict
                    ));
                }
            }
        }

        // Kahn topological sort so dependencies always execute before dependents.
        let ids: BTreeSet<String> = chosen_by_id.keys().cloned().collect();
        let mut in_degree: BTreeMap<String, usize> = ids.iter().map(|id| (id.clone(), 0)).collect();
        let mut adj: BTreeMap<String, Vec<String>> = BTreeMap::new();

        for (id, eng) in &chosen_by_id {
            let mut dep_ids = BTreeSet::new();
            for dep_cap in &eng.depends_on {
                if let Some(provider) = chosen_by_id
                    .values()
                    .find(|cand| cand.provides_capabilities.contains(dep_cap))
                {
                    if &provider.id != id {
                        dep_ids.insert(provider.id.clone());
                    }
                }
            }
            for dep_id in dep_ids {
                adj.entry(dep_id).or_default().push(id.clone());
                if let Some(deg) = in_degree.get_mut(id) {
                    *deg += 1;
                }
            }
        }

        let mut ready: BTreeSet<String> = in_degree
            .iter()
            .filter_map(|(id, &deg)| (deg == 0).then_some(id.clone()))
            .collect();
        let mut ordered = Vec::with_capacity(chosen_by_id.len());

        while let Some(next_id) = ready.pop_first() {
            if let Some(eng) = chosen_by_id.get(&next_id) {
                ordered.push(eng.clone());
            }
            if let Some(children) = adj.get(&next_id) {
                for child in children {
                    if let Some(deg) = in_degree.get_mut(child) {
                        *deg -= 1;
                        if *deg == 0 {
                            ready.insert(child.clone());
                        }
                    }
                }
            }
        }

        if ordered.len() != chosen_by_id.len() {
            return Err(
                "[CHECK] Cyclic dependency detected among selected motion engines".to_string(),
            );
        }

        Ok(ordered)
    }

    /// Resolves capability name strings (e.g. `"locomotion"`, `"ballistic_physics"`).
    pub fn resolve_capability_names(
        &self,
        names: &[&str],
    ) -> Result<Vec<SpecializedEngineDescriptor>, String> {
        let mut caps = Vec::with_capacity(names.len());
        for &raw in names {
            let Some(cap) = MotionCapabilityId::from_name(raw) else {
                return Err(format!("[CHECK] Unknown motion capability '{}'", raw));
            };
            caps.push(cap);
        }
        self.resolve_execution_chain(&caps)
    }

    pub fn describe_capabilities_json(&self) -> Value {
        json!({
            "engineCount": self.engines.len(),
            "engines": self.engines,
        })
    }

    /// Compact `<= 2 KiB` capability summary generated directly from registry (U9).
    pub fn describe_capabilities_compact(&self) -> Value {
        let caps: Vec<Value> = self
            .engines
            .iter()
            .map(|e| {
                json!({
                    "id": e.id,
                    "caps": e.provides_capabilities,
                    "readiness": e.readiness,
                    "deps": e.depends_on,
                })
            })
            .collect();
        let mut out = json!({
            "ok": true,
            "topic": "capabilities",
            "usage": "universal_motion.orchestrate({ intent: { capabilities[], scenePlan: { beats[] } } })",
            "engines": caps,
        });
        if serde_json::to_string(&out).map_or(0, |s| s.len()) > 2048 {
            let slim: Vec<Value> = self
                .engines
                .iter()
                .map(|e| json!({ "id": e.id, "caps": e.provides_capabilities, "readiness": e.readiness }))
                .collect();
            out["engines"] = Value::Array(slim);
        }
        out
    }
}

/// Discovers and constructs the authoritative catalog of Aetheria's motion engines.
pub fn discover_motion_engines() -> MotionEngineRegistry {
    MotionEngineRegistry {
        engines: vec![
            SpecializedEngineDescriptor {
                id: "engine.locomotion".to_string(),
                name: "Procedural Bipedal Locomotion".to_string(),
                adapter_entrypoint: "aetheria_render::procedural_locomotion".to_string(),
                provides_capabilities: vec![
                    MotionCapabilityId::Locomotion,
                    MotionCapabilityId::GaitBlending,
                ],
                supported_domains: vec![UniversalDomain::Rig],
                depends_on: vec![],
                conflicts_with: vec![],
                ownership_targets: vec![
                    JointOrTransformTarget::RootTransform,
                    JointOrTransformTarget::LowerBodyLimbs,
                    JointOrTransformTarget::SpineNeckHead,
                    JointOrTransformTarget::UpperBodyLimbs,
                ],
                readiness: EngineReadiness::ProductionReady,
                notes: "Speed-coupled walk/run/sneak gaits with zero-slip stance & airborne run phase.".to_string(),
            },
            SpecializedEngineDescriptor {
                id: "engine.ik".to_string(),
                name: "2-Bone Analytic IK & Bone Constraints".to_string(),
                adapter_entrypoint: "aetheria_render::{ik,constraints}".to_string(),
                provides_capabilities: vec![
                    MotionCapabilityId::TwoBoneIk,
                    MotionCapabilityId::FootLock,
                    MotionCapabilityId::CcdIk,
                ],
                supported_domains: vec![UniversalDomain::Rig],
                depends_on: vec![MotionCapabilityId::Locomotion],
                conflicts_with: vec![],
                ownership_targets: vec![
                    JointOrTransformTarget::LowerBodyLimbs,
                    JointOrTransformTarget::UpperBodyLimbs,
                ],
                readiness: EngineReadiness::ProductionReady,
                notes: "Analytic Law-of-Cosines leg/arm IK, pole vectors, Floor & TrackTo constraints.".to_string(),
            },
            SpecializedEngineDescriptor {
                id: "engine.physics_rapier".to_string(),
                name: "JoltPhysics (motion-core) Declarative Physics & Ballistics".to_string(),
                adapter_entrypoint: "studio::physics_bridge+motion_core::jolt_physics".to_string(),
                provides_capabilities: vec![
                    MotionCapabilityId::RigidBodyPhysics,
                    MotionCapabilityId::StaticMeshCollision,
                    MotionCapabilityId::BallisticTrajectory,
                ],
                supported_domains: vec![UniversalDomain::Rig, UniversalDomain::Object],
                depends_on: vec![],
                conflicts_with: vec![],
                ownership_targets: vec![
                    JointOrTransformTarget::RootTransform,
                    JointOrTransformTarget::SceneObjects,
                ],
                readiness: EngineReadiness::ProductionReady,
                notes: "Fixed-step motion-core CPU physics bake with strict physics_intent parameter guard.".to_string(),
            },
            SpecializedEngineDescriptor {
                id: "engine.mocap_retarget".to_string(),
                name: "BVH/glTF Mocap Retarget & Marker Tracker".to_string(),
                adapter_entrypoint: "aetheria_render::{bvh_retarget,gltf_clip_retarget,motion_qa}".to_string(),
                provides_capabilities: vec![
                    MotionCapabilityId::BvhRetarget,
                    MotionCapabilityId::GltfRetarget,
                    MotionCapabilityId::MocapCleanup,
                ],
                supported_domains: vec![UniversalDomain::Rig],
                depends_on: vec![],
                conflicts_with: vec![],
                ownership_targets: vec![
                    JointOrTransformTarget::RootTransform,
                    JointOrTransformTarget::LowerBodyLimbs,
                    JointOrTransformTarget::SpineNeckHead,
                    JointOrTransformTarget::UpperBodyLimbs,
                ],
                readiness: EngineReadiness::ImplementedLimited,
                notes: "Supports BVH (XSens/CMU), glTF clips, and 13-point optical-flow marker_tracker; foot-lock/cleanup assisted by IK.".to_string(),
            },
            SpecializedEngineDescriptor {
                id: "engine.vrm_spring".to_string(),
                name: "VRM SpringBone & Angular Secondary Dynamics".to_string(),
                adapter_entrypoint: "aetheria_render::{vrm_spring,angular_spring}".to_string(),
                provides_capabilities: vec![MotionCapabilityId::SpringSecondary],
                supported_domains: vec![UniversalDomain::Rig],
                depends_on: vec![],
                conflicts_with: vec![],
                ownership_targets: vec![JointOrTransformTarget::SecondaryChains],
                readiness: EngineReadiness::ImplementedLimited,
                notes: "Stateless deterministic spring follow-through for hair, ribbons, tails, and accessories.".to_string(),
            },
            SpecializedEngineDescriptor {
                id: "engine.cloth_sim".to_string(),
                name: "XPBD Cloth & Soft Garment Solver".to_string(),
                adapter_entrypoint: "motion_core::physics::ClothSim".to_string(),
                provides_capabilities: vec![
                    MotionCapabilityId::ClothDeform,
                    MotionCapabilityId::BoneCollidedCloth,
                ],
                supported_domains: vec![UniversalDomain::Rig, UniversalDomain::Object],
                depends_on: vec![],
                conflicts_with: vec![],
                ownership_targets: vec![JointOrTransformTarget::ClothMesh],
                readiness: EngineReadiness::ProductionReady,
                notes: "XPBD cloth particles with bone-pinned bindings, collider profiles, Coulomb friction, and gust wind.".to_string(),
            },
            SpecializedEngineDescriptor {
                id: "engine.particles_3d".to_string(),
                name: "Closed-Form 3D Stylized Particle Emitter".to_string(),
                adapter_entrypoint: "aetheria_render::particle_3d".to_string(),
                provides_capabilities: vec![MotionCapabilityId::ParticleEmitter3d],
                supported_domains: vec![UniversalDomain::Object, UniversalDomain::Rig],
                depends_on: vec![],
                conflicts_with: vec![],
                ownership_targets: vec![JointOrTransformTarget::SceneObjects],
                readiness: EngineReadiness::ProductionReady,
                notes: "Order-independent closed-form 3D billboard particles (aetheria.emitter/v1) with depth occlusion.".to_string(),
            },
            SpecializedEngineDescriptor {
                id: "engine.facial_lipsync".to_string(),
                name: "Formant WAV Lip-Sync & Face Atlas".to_string(),
                adapter_entrypoint: "aetheria_render::{lipsync,face_atlas,character_head}".to_string(),
                provides_capabilities: vec![
                    MotionCapabilityId::FacialExpression,
                    MotionCapabilityId::LipSync,
                ],
                supported_domains: vec![UniversalDomain::Rig],
                depends_on: vec![],
                conflicts_with: vec![],
                ownership_targets: vec![JointOrTransformTarget::FacialChannels],
                readiness: EngineReadiness::ProductionReady,
                notes: "Deterministic PCM WAV formant viseme extraction (A/I/U/E/O/M/F), blink, gaze, and expressions.".to_string(),
            },
            SpecializedEngineDescriptor {
                id: "engine.interaction_graph".to_string(),
                name: "Multi-Actor Attachment & Handoff Graph".to_string(),
                adapter_entrypoint: "motion_core::interaction".to_string(),
                provides_capabilities: vec![MotionCapabilityId::AttachmentHandoff],
                supported_domains: vec![UniversalDomain::Rig, UniversalDomain::Object],
                depends_on: vec![],
                conflicts_with: vec![],
                ownership_targets: vec![
                    JointOrTransformTarget::HandsAndFingers,
                    JointOrTransformTarget::SceneObjects,
                ],
                readiness: EngineReadiness::ProductionReady,
                notes: "Deterministic cycle-free attachment edges and timed partner object handoffs.".to_string(),
            },
            SpecializedEngineDescriptor {
                id: "engine.camera_3d".to_string(),
                name: "3D Camera Fit & Trajectory Evaluator".to_string(),
                adapter_entrypoint: "motion_core::runtime::CameraDomainEvaluator".to_string(),
                provides_capabilities: vec![MotionCapabilityId::CameraTracking],
                supported_domains: vec![UniversalDomain::Camera],
                depends_on: vec![],
                conflicts_with: vec![],
                ownership_targets: vec![JointOrTransformTarget::CameraRig],
                readiness: EngineReadiness::ProductionReady,
                notes: "Camera framing, union AABB fit, look-at, FOV, and shake curves synchronized to scene time.".to_string(),
            },
            SpecializedEngineDescriptor {
                id: "engine.html_am".to_string(),
                name: "HTML/CSS/SVG/Text Motion Graphics Stage".to_string(),
                adapter_entrypoint: "motion_core::runtime::Motion2dDomainEvaluator+apps/public/script".to_string(),
                provides_capabilities: vec![
                    MotionCapabilityId::MotionGraphicsHtml,
                    MotionCapabilityId::KineticTypography,
                ],
                supported_domains: vec![
                    UniversalDomain::Html2d,
                    UniversalDomain::Svg,
                    UniversalDomain::Text,
                    UniversalDomain::Shape,
                ],
                depends_on: vec![],
                conflicts_with: vec![],
                ownership_targets: vec![JointOrTransformTarget::Html2dStage],
                readiness: EngineReadiness::ProductionReady,
                notes: "Browser-first deterministic HTML/SVG/Text motion tracks, selectors, and trim paths without Remotion.".to_string(),
            },
            SpecializedEngineDescriptor {
                id: "engine.effects_cpu".to_string(),
                name: "Deterministic CPU Effects & Wind Field".to_string(),
                adapter_entrypoint: "motion_core::{effects,visual_effects}".to_string(),
                provides_capabilities: vec![MotionCapabilityId::ParticleWind],
                supported_domains: vec![UniversalDomain::Effects],
                depends_on: vec![],
                conflicts_with: vec![],
                ownership_targets: vec![JointOrTransformTarget::ScreenPostEffects],
                readiness: EngineReadiness::ProductionReady,
                notes: "Prefix-cached deterministic effects stack and ambient atmospheric wind/post-process passes.".to_string(),
            },
            SpecializedEngineDescriptor {
                id: "engine.video_pose_3d".to_string(),
                name: "Monocular 3D Video Pose Sidecar (Disabled/Unlicensed)".to_string(),
                adapter_entrypoint: "unconfigured".to_string(),
                provides_capabilities: vec![MotionCapabilityId::VideoPoseEstimation3d],
                supported_domains: vec![UniversalDomain::Rig],
                depends_on: vec![],
                conflicts_with: vec![],
                ownership_targets: vec![JointOrTransformTarget::RootTransform],
                readiness: EngineReadiness::Unavailable,
                notes: "No open-licensed monocular ML 3D pose weight bundle installed; use marker_tracker or BVH instead.".to_string(),
            },
        ],
    }
}

/// Generates a compact (`<= 2 KiB`) physics capability & emitter summary from the live registry and data presets.
pub fn describe_physics_topic() -> String {
    let reg = discover_motion_engines();
    let emitters = aetheria_render::available_emitter_ids();
    let mut lines = vec![
        "Physics & 3D FX (declarative only — no inline vertices/keyframes):".to_string(),
        format!("Emitters (aetheria.emitter/v1): {}", emitters.join(", ")),
        "Shapes: Sphere, Box, Capsule, Plane, ConvexHull, TriMesh(Fixed<=20k), MeshRef(prop:<id>|asset), Compound(<=16 convex)".to_string(),
        "Cloth: pinnedBindings([{index,bone,offsetLocal}]), collidersFrom(\"anime_humanoid\"), friction(0..5)".to_string(),
    ];
    for eng in reg.engines {
        if matches!(
            eng.id.as_str(),
            "engine.physics_rapier"
                | "engine.cloth_sim"
                | "engine.particles_3d"
                | "engine.vrm_spring"
        ) {
            lines.push(format!("- {} [{:?}]: {}", eng.id, eng.readiness, eng.notes));
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_capabilities_in_topological_order() {
        let reg = discover_motion_engines();
        let chain = reg
            .resolve_capability_names(&["two_bone_ik", "facial_lipsync", "ballistic_physics"])
            .expect("usable capabilities resolve");
        let ids: Vec<&str> = chain.iter().map(|e| e.id.as_str()).collect();
        assert!(ids.contains(&"engine.locomotion"));
        assert!(ids.contains(&"engine.ik"));
        assert!(ids.contains(&"engine.physics_rapier"));
        assert!(ids.contains(&"engine.facial_lipsync"));
        let loco_idx = ids
            .iter()
            .position(|&id| id == "engine.locomotion")
            .unwrap();
        let ik_idx = ids.iter().position(|&id| id == "engine.ik").unwrap();
        assert!(
            loco_idx < ik_idx,
            "dependency locomotion must execute before ik"
        );
    }

    #[test]
    fn rejects_unavailable_engine_with_periksa() {
        let reg = discover_motion_engines();
        let err = reg
            .resolve_execution_chain(&[MotionCapabilityId::VideoPoseEstimation3d])
            .expect_err("unavailable engine must fail honestly");
        assert!(err.starts_with("[CHECK]"), "unexpected error: {}", err);
        assert!(err.contains("Unavailable"));
    }

    #[test]
    fn every_registered_engine_declares_capabilities_and_ownership() {
        let reg = discover_motion_engines();
        assert!(reg.engines().len() >= 11);
        for eng in reg.engines() {
            assert!(
                !eng.provides_capabilities.is_empty(),
                "empty caps on {}",
                eng.id
            );
            assert!(
                !eng.ownership_targets.is_empty(),
                "empty ownership on {}",
                eng.id
            );
            assert!(
                !eng.adapter_entrypoint.is_empty(),
                "empty entrypoint on {}",
                eng.id
            );
        }
    }

    #[test]
    fn p26_f8_registry_capabilities_and_describe_physics_under_2kib() {
        let reg = discover_motion_engines();
        assert!(!reg
            .find_for_capability(MotionCapabilityId::StaticMeshCollision)
            .is_empty());
        assert!(!reg
            .find_for_capability(MotionCapabilityId::BoneCollidedCloth)
            .is_empty());
        assert!(!reg
            .find_for_capability(MotionCapabilityId::ParticleEmitter3d)
            .is_empty());
        let desc = describe_physics_topic();
        assert!(
            desc.len() <= 2048,
            "describe_physics_topic {} bytes > 2048",
            desc.len()
        );
        assert!(desc.contains("footstep_dust"));
    }
}
