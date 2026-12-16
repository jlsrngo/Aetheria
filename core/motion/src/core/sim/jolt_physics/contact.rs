//! Contact manifold summary emitted per `JoltPhysicsSystem::update(dt)`.
use super::types::JoltBodyId;
use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Narrowphase contact manifold produced per step (`normal` points from body A toward body B).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoltContactManifold {
    pub body_a: JoltBodyId,
    pub body_b: JoltBodyId,
    pub label_a: String,
    pub label_b: String,
    pub point: Vec3,
    pub normal: Vec3,
    pub penetration: f32,
    pub friction: f32,
    pub restitution: f32,
    pub normal_impulse: f32,
}
