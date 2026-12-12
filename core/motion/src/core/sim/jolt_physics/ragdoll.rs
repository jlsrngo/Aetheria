//! Articulated ragdoll assembly and pose readback.
use super::body::BodyCreationSettings;
use super::joint::JoltConstraint;
use super::system::JoltPhysicsSystem;
use super::types::JoltBodyId;
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Multi-body articulated ragdoll mirroring `JPH::Ragdoll`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoltRagdoll {
    pub bone_bodies: BTreeMap<String, JoltBodyId>,
    pub rest_positions: BTreeMap<String, Vec3>,
}

impl JoltRagdoll {
    /// Creates dynamic capsule bodies and `SwingTwist` constraints for a bone hierarchy inside `world`.
    pub fn create_from_bones(
        world: &mut JoltPhysicsSystem,
        bones: &[(String, Option<String>, Vec3, Vec3, f32)],
    ) -> Self {
        let mut bone_bodies = BTreeMap::new();
        let mut rest_positions = BTreeMap::new();
        for (name, _parent, head, tail, mass) in bones {
            let center = (*head + *tail) * 0.5;
            let len = (*tail - *head).length().max(0.08);
            let half_h = (len * 0.35).max(0.02);
            let rad = (len * 0.18).clamp(0.03, 0.12);
            let mut settings =
                BodyCreationSettings::dynamic_capsule(name.clone(), center, half_h, rad, *mass);
            let dir = (*tail - *head).normalize_or_zero();
            if dir.length_squared() > 0.5 {
                settings.rotation = Quat::from_rotation_arc(Vec3::Y, dir);
            }
            let id = world.add_body(settings);
            bone_bodies.insert(name.clone(), id);
            rest_positions.insert(name.clone(), center);
        }

        for (name, parent, head, _tail, _mass) in bones {
            if let Some(p_name) = parent {
                if let (Some(&bid), Some(&pid)) = (bone_bodies.get(name), bone_bodies.get(p_name)) {
                    let b_center = rest_positions[name];
                    let p_center = rest_positions[p_name];
                    let b_rot = world.bodies[&bid].rotation;
                    let p_rot = world.bodies[&pid].rotation;
                    world.add_constraint(JoltConstraint::SwingTwist {
                        body_a: pid,
                        body_b: bid,
                        anchor_a: p_rot.inverse() * (*head - p_center),
                        anchor_b: b_rot.inverse() * (*head - b_center),
                        max_swing_rad: 55.0f32.to_radians(),
                        max_twist_rad: 35.0f32.to_radians(),
                        break_threshold: 0.0,
                        // Preserve legacy ragdoll internal-pair exclusion.
                        disable_linked_collisions: true,
                        override_iterations: 0,
                    });
                }
            }
        }
        Self {
            bone_bodies,
            rest_positions,
        }
    }

    /// Reads current simulated ragdoll body transforms back as `(delta_pos, rot)` pose overrides.
    pub fn to_pose_map(&self, world: &JoltPhysicsSystem) -> BTreeMap<String, (Vec3, Quat)> {
        let mut out = BTreeMap::new();
        for (name, &bid) in &self.bone_bodies {
            if let Some(body) = world.bodies.get(&bid) {
                let rest = self.rest_positions.get(name).copied().unwrap_or(Vec3::ZERO);
                out.insert(name.clone(), (body.position - rest, body.rotation));
            }
        }
        out
    }
}
