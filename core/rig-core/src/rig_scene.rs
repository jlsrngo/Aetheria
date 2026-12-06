//! Complete Compositional Rig System (`rig_scene.rs`): Skeleton + Controls + Constraints + Skin Bindings.

use crate::constraints::{evaluate_rig_constraints, RigConstraint};
use crate::skeleton::{BoneWorldPose, RigSkeleton};
use crate::skinning::SkinBinding;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Self-contained arbitrary Rig System (analogous to `forma_core::Scene` and `motion_core::SimulationWorld`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RigSystem {
    pub skeleton: RigSkeleton,
    pub controls: BTreeMap<String, f32>,
    pub constraints: Vec<RigConstraint>,
    pub bindings: BTreeMap<String, SkinBinding>,
}

impl RigSystem {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_control(&mut self, name: impl Into<String>, value: f32) {
        self.controls.insert(name.into(), value);
    }

    /// Evaluates drivers, constraints (AimAt, CopyRot, FABRIK IK), joint limits, and returns
    /// world-space poses for every bone in topological order.
    pub fn evaluate(&mut self) -> Result<BTreeMap<String, BoneWorldPose>, String> {
        // Validate DAG first
        let _ = self.skeleton.topo_order()?;
        evaluate_rig_constraints(&mut self.skeleton, &self.controls, &self.constraints)?;
        self.skeleton.evaluate_world_poses()
    }
}
