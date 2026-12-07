//! Unified Motion Fase 2 — Joint/Transform Ownership & Conflict Coordinator (`aetheria-motion`).
//!
//! Validates overlapping multi-engine motion claims (`Mocap`, `Locomotion`, `IK`, `Physics`,
//! `Secondary`, `Facial`, `Camera`, `Html2d`), rejects conflicting simultaneous `Override`
//! writes without blend rules (`[PERIKSA]`), arbitrates `Carry` vs `Physics` handoffs, and
//! emits a deterministic 8-stage execution schedule.

use crate::interaction::InteractionActionKind;
use crate::overlay::BlendMode;
use serde::{Deserialize, Serialize};

/// Fixed deterministic DAG evaluation order across all specialized engines.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoordinatorPassStage {
    BasePose = 0,
    AdditiveOverlay = 1,
    PhysicsSim = 2,
    AttachmentAndContactIk = 3,
    SecondarySpringCloth = 4,
    FacialLipSync = 5,
    CameraTracking = 6,
    Html2dAndEffectsComposite = 7,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KinematicsSource {
    MocapRetarget,
    ProceduralLocomotion,
    KeyframeReplace,
    AdditivePersonality,
    RigidBodyPhysics,
    ContactIk,
    SecondaryDynamics,
    FacialRig,
    CameraRig,
    HtmlMotionStage,
    EffectsStack,
}

impl KinematicsSource {
    pub fn stage(self) -> CoordinatorPassStage {
        match self {
            Self::MocapRetarget | Self::ProceduralLocomotion | Self::KeyframeReplace => {
                CoordinatorPassStage::BasePose
            }
            Self::AdditivePersonality => CoordinatorPassStage::AdditiveOverlay,
            Self::RigidBodyPhysics => CoordinatorPassStage::PhysicsSim,
            Self::ContactIk => CoordinatorPassStage::AttachmentAndContactIk,
            Self::SecondaryDynamics => CoordinatorPassStage::SecondarySpringCloth,
            Self::FacialRig => CoordinatorPassStage::FacialLipSync,
            Self::CameraRig => CoordinatorPassStage::CameraTracking,
            Self::HtmlMotionStage | Self::EffectsStack => {
                CoordinatorPassStage::Html2dAndEffectsComposite
            }
        }
    }

    pub fn is_base_kinematics(self) -> bool {
        matches!(
            self,
            Self::MocapRetarget | Self::ProceduralLocomotion | Self::KeyframeReplace
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JointGroup {
    Root,
    LowerBody,
    UpperBody,
    SpineHead,
    Hands,
    Facial,
    Secondary,
    Cloth,
    PropTransform,
    Camera,
    Stage2d,
    Effects,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionClaim {
    pub claim_id: String,
    pub entity_id: String,
    pub source: KinematicsSource,
    pub joints: Vec<JointGroup>,
    pub from_t: f32,
    pub to_t: f32,
    #[serde(default)]
    pub blend_mode: BlendMode,
    #[serde(default)]
    pub blend_window_sec: Option<f32>,
    #[serde(default = "default_one")]
    pub weight: f32,
    #[serde(default)]
    pub handoff_phase: Option<InteractionActionKind>,
}

fn default_one() -> f32 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledMotionPass {
    pub claim_id: String,
    pub entity_id: String,
    pub stage: CoordinatorPassStage,
    pub source: KinematicsSource,
    pub suppressed_for_carry: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ArbitrationRecord {
    pub entity_id: String,
    pub winner_claim_id: String,
    pub yielded_claim_id: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CoordinatedExecutionPlan {
    pub ordered_passes: Vec<ScheduledMotionPass>,
    pub arbitrations: Vec<ArbitrationRecord>,
}

fn intervals_overlap(a0: f32, a1: f32, b0: f32, b1: f32) -> bool {
    a0.max(b0) + 1e-4 < a1.min(b1)
}

fn shared_joint(a: &[JointGroup], b: &[JointGroup]) -> Option<JointGroup> {
    a.iter().copied().find(|j| b.contains(j))
}

/// Coordinates multi-engine claims, enforces single-owner transform windows, and orders passes.
pub fn coordinate_motion_claims(
    claims: &[MotionClaim],
) -> Result<CoordinatedExecutionPlan, String> {
    for c in claims {
        if c.claim_id.trim().is_empty() || c.entity_id.trim().is_empty() {
            return Err(
                "[PERIKSA] MotionClaim requires non-empty claimId and entityId".to_string(),
            );
        }
        if c.joints.is_empty() {
            return Err(format!(
                "[PERIKSA] MotionClaim '{}' must declare at least one JointGroup",
                c.claim_id
            ));
        }
        if !c.from_t.is_finite() || !c.to_t.is_finite() || c.from_t < 0.0 || c.to_t <= c.from_t {
            return Err(format!(
                "[PERIKSA] MotionClaim '{}' invalid time interval [{}, {}]",
                c.claim_id, c.from_t, c.to_t
            ));
        }
        if !c.weight.is_finite() || c.weight < 0.0 || c.weight > 1.0 {
            return Err(format!(
                "[PERIKSA] MotionClaim '{}' weight {} must be within [0, 1]",
                c.claim_id, c.weight
            ));
        }
        if let Some(bw) = c.blend_window_sec {
            if !bw.is_finite() || bw < 0.0 {
                return Err(format!(
                    "[PERIKSA] MotionClaim '{}' blendWindowSec {} must be >= 0",
                    c.claim_id, bw
                ));
            }
        }
    }

    let mut suppressed_ids: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut arbitrations = Vec::new();

    for i in 0..claims.len() {
        for j in (i + 1)..claims.len() {
            let a = &claims[i];
            let b = &claims[j];
            if a.entity_id != b.entity_id || !intervals_overlap(a.from_t, a.to_t, b.from_t, b.to_t)
            {
                continue;
            }
            let Some(joint) = shared_joint(&a.joints, &b.joints) else {
                continue;
            };

            // 1. Exclusive Base Kinematics Window
            if a.source.is_base_kinematics()
                && b.source.is_base_kinematics()
                && a.blend_mode == BlendMode::Override
                && b.blend_mode == BlendMode::Override
            {
                let has_blend = a.blend_window_sec.unwrap_or(0.0) > 1e-4
                    || b.blend_window_sec.unwrap_or(0.0) > 1e-4;
                if !has_blend {
                    return Err(format!(
                        "[PERIKSA] Conflict on entity '{}' joint '{:?}' in [{:.2}s..{:.2}s]: \
                         claims '{}' ({:?}) and '{}' ({:?}) both request Override without BlendMode::Additive or blendWindowSec",
                        a.entity_id,
                        joint,
                        a.from_t.max(b.from_t),
                        a.to_t.min(b.to_t),
                        a.claim_id,
                        a.source,
                        b.claim_id,
                        b.source
                    ));
                }
            }

            // 2. Carry / Contact vs Physics Arbitration
            let a_is_carry = matches!(
                a.handoff_phase,
                Some(InteractionActionKind::Grab | InteractionActionKind::Attach)
            );
            let b_is_carry = matches!(
                b.handoff_phase,
                Some(InteractionActionKind::Grab | InteractionActionKind::Attach)
            );
            if a_is_carry && b.source == KinematicsSource::RigidBodyPhysics {
                suppressed_ids.insert(b.claim_id.clone());
                arbitrations.push(ArbitrationRecord {
                    entity_id: a.entity_id.clone(),
                    winner_claim_id: a.claim_id.clone(),
                    yielded_claim_id: b.claim_id.clone(),
                    reason: "Attachment Carry precedes RigidBodyPhysics until Release".to_string(),
                });
                continue;
            }
            if b_is_carry && a.source == KinematicsSource::RigidBodyPhysics {
                suppressed_ids.insert(a.claim_id.clone());
                arbitrations.push(ArbitrationRecord {
                    entity_id: a.entity_id.clone(),
                    winner_claim_id: b.claim_id.clone(),
                    yielded_claim_id: a.claim_id.clone(),
                    reason: "Attachment Carry precedes RigidBodyPhysics until Release".to_string(),
                });
                continue;
            }

            // Reject un-arbitrated simultaneous Override on RigidBodyPhysics vs KeyframeReplace for Props
            if joint == JointGroup::PropTransform
                && a.blend_mode == BlendMode::Override
                && b.blend_mode == BlendMode::Override
                && matches!(
                    (a.source, b.source),
                    (
                        KinematicsSource::RigidBodyPhysics,
                        KinematicsSource::KeyframeReplace
                    ) | (
                        KinematicsSource::KeyframeReplace,
                        KinematicsSource::RigidBodyPhysics
                    )
                )
            {
                return Err(format!(
                    "[PERIKSA] Un-arbitrated PropTransform Override conflict on '{}' between '{}' and '{}'",
                    a.entity_id, a.claim_id, b.claim_id
                ));
            }
        }
    }

    let mut sorted: Vec<(usize, &MotionClaim)> = claims.iter().enumerate().collect();
    sorted.sort_by(|(ia, a), (ib, b)| {
        a.source
            .stage()
            .cmp(&b.source.stage())
            .then_with(|| a.from_t.total_cmp(&b.from_t))
            .then_with(|| a.claim_id.cmp(&b.claim_id))
            .then_with(|| ia.cmp(ib))
    });

    let ordered_passes = sorted
        .into_iter()
        .map(|(_, c)| ScheduledMotionPass {
            claim_id: c.claim_id.clone(),
            entity_id: c.entity_id.clone(),
            stage: c.source.stage(),
            source: c.source,
            suppressed_for_carry: suppressed_ids.contains(&c.claim_id),
        })
        .collect();

    Ok(CoordinatedExecutionPlan {
        ordered_passes,
        arbitrations,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_overlapping_base_override_without_blend_with_periksa() {
        let claims = vec![
            MotionClaim {
                claim_id: "mocap_base".to_string(),
                entity_id: "hero".to_string(),
                source: KinematicsSource::MocapRetarget,
                joints: vec![JointGroup::LowerBody, JointGroup::SpineHead],
                from_t: 0.0,
                to_t: 2.0,
                blend_mode: BlendMode::Override,
                blend_window_sec: None,
                weight: 1.0,
                handoff_phase: None,
            },
            MotionClaim {
                claim_id: "walk_base".to_string(),
                entity_id: "hero".to_string(),
                source: KinematicsSource::ProceduralLocomotion,
                joints: vec![JointGroup::LowerBody],
                from_t: 1.0,
                to_t: 3.0,
                blend_mode: BlendMode::Override,
                blend_window_sec: None,
                weight: 1.0,
                handoff_phase: None,
            },
        ];
        let err =
            coordinate_motion_claims(&claims).expect_err("overlapping base override must fail");
        assert!(err.starts_with("[PERIKSA]"));
        assert!(err.contains("LowerBody"));
    }

    #[test]
    fn arbitrates_grab_carry_release_and_orders_stages_deterministically() {
        let claims = vec![
            MotionClaim {
                claim_id: "cam_track".to_string(),
                entity_id: "main_cam".to_string(),
                source: KinematicsSource::CameraRig,
                joints: vec![JointGroup::Camera],
                from_t: 0.0,
                to_t: 4.0,
                blend_mode: BlendMode::Override,
                blend_window_sec: None,
                weight: 1.0,
                handoff_phase: None,
            },
            MotionClaim {
                claim_id: "crate_carry".to_string(),
                entity_id: "crate".to_string(),
                source: KinematicsSource::ContactIk,
                joints: vec![JointGroup::PropTransform],
                from_t: 0.5,
                to_t: 2.0,
                blend_mode: BlendMode::Override,
                blend_window_sec: None,
                weight: 1.0,
                handoff_phase: Some(InteractionActionKind::Attach),
            },
            MotionClaim {
                claim_id: "crate_physics".to_string(),
                entity_id: "crate".to_string(),
                source: KinematicsSource::RigidBodyPhysics,
                joints: vec![JointGroup::PropTransform],
                from_t: 0.5,
                to_t: 3.5,
                blend_mode: BlendMode::Override,
                blend_window_sec: None,
                weight: 1.0,
                handoff_phase: Some(InteractionActionKind::Release),
            },
            MotionClaim {
                claim_id: "hero_walk".to_string(),
                entity_id: "hero".to_string(),
                source: KinematicsSource::ProceduralLocomotion,
                joints: vec![JointGroup::Root, JointGroup::LowerBody],
                from_t: 0.0,
                to_t: 4.0,
                blend_mode: BlendMode::Override,
                blend_window_sec: None,
                weight: 1.0,
                handoff_phase: None,
            },
        ];

        let plan = coordinate_motion_claims(&claims).expect("valid coordinated plan");
        assert_eq!(plan.arbitrations.len(), 1);
        assert_eq!(plan.arbitrations[0].winner_claim_id, "crate_carry");
        assert_eq!(plan.arbitrations[0].yielded_claim_id, "crate_physics");

        let stages: Vec<CoordinatorPassStage> =
            plan.ordered_passes.iter().map(|p| p.stage).collect();
        assert_eq!(
            stages,
            vec![
                CoordinatorPassStage::BasePose,
                CoordinatorPassStage::PhysicsSim,
                CoordinatorPassStage::AttachmentAndContactIk,
                CoordinatorPassStage::CameraTracking,
            ]
        );
        let phys_pass = plan
            .ordered_passes
            .iter()
            .find(|p| p.claim_id == "crate_physics")
            .unwrap();
        assert!(phys_pass.suppressed_for_carry);
    }
}
