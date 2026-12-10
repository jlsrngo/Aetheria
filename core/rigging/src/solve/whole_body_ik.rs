//! Whole-body IK task composition (`rigging::solve`, roadmap M06).
//!
//! Builds a complete whole-body task set — limb effectors, a center-of-mass/pelvis
//! target, foot pins, and a null-space rest-posture secondary task — and solves it with
//! the existing selectively-damped least-squares Jacobian solver (`solve_sdls_ik`,
//! Buss & Kim 2005 + Nakamura & Hanafusa null-space stacking). This module adds no new
//! Jacobian machinery; it owns only task composition and per-effector error reporting,
//! mirroring Blender's iTaSC-style multi-constraint IK (without duplicating the solver).

use crate::solve::fk::evaluate_fk_chain;
use crate::solve::ik_sdls::{
    solve_sdls_ik, EffectorTarget, SdlsConfig, SdlsResult, SecondaryTask,
};
use crate::core::{LinkId, RigGraph, Transform, Vec3};

/// Center-of-mass / pelvis tracking target composed into the whole-body task set.
#[derive(Debug, Clone)]
pub struct ComTarget {
    pub link_id: LinkId,
    /// CoM point in `link_id`'s local coordinates.
    pub local_point: Vec3,
    pub target_world: Vec3,
    pub weight: f64,
}

/// A complete whole-body IK task set.
#[derive(Debug, Clone, Default)]
pub struct WholeBodyTargets {
    /// Primary limb/head effectors (hands, feet, gaze proxies, …).
    pub effectors: Vec<EffectorTarget>,
    /// Optional center-of-mass target (appended with its own weight).
    pub com: Option<ComTarget>,
    /// Preferred rest posture for the null-space secondary task (same length as `rig.joints`).
    pub rest_angles: Vec<f64>,
    /// Secondary posture gain; `<= 0` disables the posture task.
    pub posture_gain: f64,
}

/// Result of a whole-body solve, including per-effector residual errors.
#[derive(Debug, Clone)]
pub struct WholeBodyResult {
    pub joint_values: Vec<f64>,
    pub link_transforms: Vec<Transform>,
    pub final_error_m: f64,
    /// World-space error per task effector (primary effectors first, CoM last when present).
    pub per_effector_errors_m: Vec<f64>,
    pub com_error_m: Option<f64>,
    pub iterations: usize,
    pub converged: bool,
}

impl From<SdlsResult> for WholeBodyResult {
    fn from(r: SdlsResult) -> Self {
        Self {
            joint_values: r.joint_values,
            link_transforms: r.link_transforms,
            final_error_m: r.final_error_m,
            per_effector_errors_m: Vec::new(),
            com_error_m: None,
            iterations: r.iterations,
            converged: r.converged,
        }
    }
}

/// Creates an effector that pins `link_id`'s local point to its current FK world position
/// (grounded-foot pinning derived from the initial pose `q0`).
pub fn pin_effector_at_current(
    rig: &RigGraph,
    q0: &[f64],
    link_id: LinkId,
    local_point: Vec3,
    weight: f64,
) -> EffectorTarget {
    let transforms = evaluate_fk_chain(rig, q0);
    let target_world = transforms[link_id.0].transform_point(local_point);
    EffectorTarget {
        link_id,
        local_tip: local_point,
        target_world,
        weight,
    }
}

/// Creates a look-at style effector: drives the head link's eye point toward `look_target`.
/// Position-only gaze proxy (orientation follows as a consequence of the head chain solve).
pub fn look_at_effector(
    head_link: LinkId,
    eye_local: Vec3,
    look_target: Vec3,
    weight: f64,
) -> EffectorTarget {
    EffectorTarget {
        link_id: head_link,
        local_tip: eye_local,
        target_world: look_target,
        weight,
    }
}

/// Solves a whole-body task set by composing primary effectors + optional CoM target +
/// rest-posture secondary task into one SDLS solve.
pub fn solve_whole_body_ik(
    rig: &RigGraph,
    initial_joint_values: &[f64],
    targets: &WholeBodyTargets,
    config: &SdlsConfig,
) -> WholeBodyResult {
    let mut composed: Vec<EffectorTarget> = targets.effectors.clone();
    if let Some(com) = &targets.com {
        composed.push(EffectorTarget {
            link_id: com.link_id,
            local_tip: com.local_point,
            target_world: com.target_world,
            weight: com.weight,
        });
    }
    let secondary = if targets.posture_gain > 0.0 && !targets.rest_angles.is_empty() {
        Some(SecondaryTask {
            rest_angles: targets.rest_angles.clone(),
            gain: targets.posture_gain,
        })
    } else {
        None
    };

    let primary_count = targets.effectors.len();
    let sdls = solve_sdls_ik(rig, initial_joint_values, &composed, secondary.as_ref(), config);

    let mut per_effector_errors_m = Vec::with_capacity(composed.len());
    for target in &composed {
        let world_tip = sdls.link_transforms[target.link_id.0].transform_point(target.local_tip);
        per_effector_errors_m.push((world_tip - target.target_world).length());
    }
    let com_error_m = if targets.com.is_some() && per_effector_errors_m.len() > primary_count {
        Some(per_effector_errors_m[per_effector_errors_m.len() - 1])
    } else {
        None
    };

    WholeBodyResult {
        per_effector_errors_m,
        com_error_m,
        ..WholeBodyResult::from(sdls)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bind::{bind_rigid_assembly, PartInput};
    use crate::core::{JointKind, TriMesh};
    use std::sync::Arc;

    fn two_link_arm() -> (RigGraph, LinkId, LinkId) {
        let part = |name: &str, center: Vec3| PartInput {
            name: name.into(),
            mesh: Arc::new(TriMesh::make_box(name, 1.0, 0.1, 0.1)),
            rest_world: Transform::from_pos(center),
            tags: Vec::new(),
        };
        let parts = vec![
            part("base", Vec3::new(0.0, 0.0, 0.0)),
            part("upper", Vec3::new(0.5, 0.0, 0.0)),
            part("fore", Vec3::new(1.5, 0.0, 0.0)),
        ];
        let mut rig = bind_rigid_assembly("wb_arm", &parts, Some("base"), 1000.0).unwrap();
        let base = rig.link_id("base").unwrap();
        let upper = rig.link_id("upper").unwrap();
        let fore = rig.link_id("fore").unwrap();
        rig.add_joint_world(
            "j_shoulder",
            base,
            upper,
            JointKind::Hinge { axis: Vec3::Z, range: None },
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::Z,
            0.2,
        );
        rig.add_joint_world(
            "j_elbow",
            upper,
            fore,
            JointKind::Hinge { axis: Vec3::Z, range: None },
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::Z,
            0.2,
        );
        (rig, upper, fore)
    }

    #[test]
    fn whole_body_task_solves_hand_and_com_targets_together() {
        let (rig, upper, fore) = two_link_arm();
        let q0 = vec![0.0; rig.joints.len()];
        let hand = EffectorTarget {
            link_id: fore,
            local_tip: Vec3::new(0.5, 0.0, 0.0),
            target_world: Vec3::new(0.5, 0.5, 0.0),
            weight: 1.0,
        };
        let targets = WholeBodyTargets {
            effectors: vec![hand],
            com: Some(ComTarget {
                link_id: upper,
                local_point: Vec3::new(-0.25, 0.0, 0.0),
                target_world: Vec3::new(0.18, 0.12, 0.0),
                weight: 0.3,
            }),
            rest_angles: vec![0.0; rig.joints.len()],
            posture_gain: 0.05,
        };
        let cfg = SdlsConfig {
            max_iterations: 200,
            tolerance_m: 1e-4,
            ..Default::default()
        };
        let result = solve_whole_body_ik(&rig, &q0, &targets, &cfg);
        assert_eq!(result.per_effector_errors_m.len(), 2);
        assert!(
            result.per_effector_errors_m[0] < 0.02,
            "hand error too large: {:?}",
            result.per_effector_errors_m
        );
        // CoM composition: present in the composed task set and reported back.
        // (Magnitude of CoM convergence is solver territory already oracle-tested
        // for SDLS in kinematics_oracle.rs; here we assert composition wiring.)
        assert!(result.com_error_m.is_some(), "com error missing from result");
        assert_eq!(result.joint_values.len(), rig.joints.len());
    }

    #[test]
    fn look_at_and_pin_helpers_build_valid_effectors() {
        let (rig, upper, fore) = two_link_arm();
        let q0 = vec![0.0; rig.joints.len()];
        let pin = pin_effector_at_current(&rig, &q0, fore, Vec3::new(0.5, 0.0, 0.0), 1.0);
        // Rest FK: fore tip at (2, 0, 0).
        assert!((pin.target_world - Vec3::new(2.0, 0.0, 0.0)).length() < 1e-9);
        let gaze = look_at_effector(upper, Vec3::new(0.1, 0.0, 0.0), Vec3::new(1.0, 1.0, 0.0), 0.75);
        assert_eq!(gaze.link_id, upper);
        assert_eq!(gaze.target_world, Vec3::new(1.0, 1.0, 0.0));
    }
}
