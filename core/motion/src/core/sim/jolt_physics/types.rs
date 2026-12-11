//! Shared handles and enums for the pure-Rust JoltPhysics port.
use serde::{Deserialize, Serialize};

/// Stable handle for a rigid body inside [`JoltPhysicsSystem`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct JoltBodyId(pub u32);

/// Motion type mirroring `JPH::EMotionType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionType {
    Static,
    Kinematic,
    Dynamic,
}

/// Broadphase layer mirroring `JPH::BroadPhaseLayer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BroadPhaseLayer {
    NonMoving,
    Moving,
}
