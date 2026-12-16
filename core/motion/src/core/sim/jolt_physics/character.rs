//! Kinematic capsule character controller (JPH::CharacterVirtual port).
use super::collision::collide_shapes;
use super::shape::JoltShape;
use super::system::JoltPhysicsSystem;
use super::types::JoltBodyId;
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Ground contact status mirroring `JPH::CharacterBase::EGroundState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroundState {
    OnGround,
    OnSteepGround,
    InAir,
}

/// Pure-Rust port of `JPH::CharacterVirtual` (kinematic-style capsule controller with gravity,
/// slope limits, floor locking, and dynamic obstacle separation).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoltCharacterVirtual {
    pub label: String,
    pub position: Vec3,
    pub linear_velocity: Vec3,
    pub half_height: f32,
    pub radius: f32,
    pub max_slope_rad: f32,
    pub step_up_height: f32,
    pub ground_state: GroundState,
    pub ground_normal: Vec3,
    pub ground_body: Option<JoltBodyId>,
}

impl JoltCharacterVirtual {
    pub fn new(label: impl Into<String>, position: Vec3, half_height: f32, radius: f32) -> Self {
        Self {
            label: label.into(),
            position,
            linear_velocity: Vec3::ZERO,
            half_height: half_height.max(0.05),
            radius: radius.max(0.05),
            max_slope_rad: 45.0f32.to_radians(),
            step_up_height: 0.35,
            ground_state: GroundState::InAir,
            ground_normal: Vec3::Y,
            ground_body: None,
        }
    }

    /// Bottom foot point of the capsule in world space (Y-up).
    pub fn foot_y(&self) -> f32 {
        self.position.y - self.half_height - self.radius
    }

    /// Advances the character controller by `dt` under `desired_horizontal_vel` against `world`.
    /// Substeps `dt > 0.05` (`MOT-03`) so low-FPS ticks integrate full elapsed time.
    pub fn update(&mut self, dt: f32, desired_horizontal_vel: Vec3, world: &JoltPhysicsSystem) {
        let total_dt = dt.max(1e-4);
        let substeps = ((total_dt / 0.05).ceil() as usize).clamp(1, 64);
        let sub_dt = total_dt / substeps as f32;
        for _ in 0..substeps {
            self.step_once(sub_dt, desired_horizontal_vel, world);
        }
    }

    fn step_once(&mut self, dt: f32, desired_horizontal_vel: Vec3, world: &JoltPhysicsSystem) {
        self.linear_velocity.x = desired_horizontal_vel.x;
        self.linear_velocity.z = desired_horizontal_vel.z;
        // Always integrate gravity before separation so steady floor contact is detected every tick
        // (mirrors JPH::CharacterVirtual::ExtendedUpdate stick-to-floor probe).
        self.linear_velocity += world.gravity * dt;
        self.position += self.linear_velocity * dt;

        self.ground_state = GroundState::InAir;
        self.ground_normal = Vec3::Y;
        self.ground_body = None;

        let cap_shape = JoltShape::Capsule {
            half_height: self.half_height,
            radius: self.radius,
        };
        let mut best_ground_cos = -1.0f32;
        let min_walkable_cos = self.max_slope_rad.cos();

        for body in world.bodies.values() {
            if let Some((_pt, normal_from_body, pen)) = collide_shapes(
                &body.shape,
                body.position,
                body.rotation,
                &cap_shape,
                self.position,
                Quat::IDENTITY,
            ) {
                if pen > 0.0 {
                    // Push character out along normal pointing away from `body` toward character.
                    self.position += normal_from_body * pen;
                    let vn = self.linear_velocity.dot(normal_from_body);
                    if vn < 0.0 {
                        self.linear_velocity -= normal_from_body * vn;
                    }
                    let up_cos = normal_from_body.dot(Vec3::Y);
                    if up_cos > best_ground_cos && up_cos > 0.15 {
                        best_ground_cos = up_cos;
                        self.ground_normal = normal_from_body;
                        self.ground_body = Some(body.id);
                        self.ground_state = if up_cos >= min_walkable_cos {
                            GroundState::OnGround
                        } else {
                            GroundState::OnSteepGround
                        };
                    }
                }
            }
        }
    }
}
