use super::types::JoltBodyId;
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum JoltConstraint {
    Fixed {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        rel_rot: Quat,
        #[serde(default)]
        break_threshold: f32,
        #[serde(default)]
        disable_linked_collisions: bool,
        #[serde(default)]
        override_iterations: u32,
    },
    Point {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        #[serde(default)]
        break_threshold: f32,
        #[serde(default)]
        disable_linked_collisions: bool,
        #[serde(default)]
        override_iterations: u32,
    },
    Distance {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        min_dist: f32,
        max_dist: f32,
        #[serde(default)]
        break_threshold: f32,
        #[serde(default)]
        disable_linked_collisions: bool,
        #[serde(default)]
        override_iterations: u32,
    },
    Hinge {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        axis_a: Vec3,
        axis_b: Vec3,
        min_angle_rad: f32,
        max_angle_rad: f32,
        #[serde(default)]
        break_threshold: f32,
        #[serde(default)]
        disable_linked_collisions: bool,
        #[serde(default)]
        override_iterations: u32,
    },
    SwingTwist {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        max_swing_rad: f32,
        max_twist_rad: f32,
        #[serde(default)]
        break_threshold: f32,
        #[serde(default)]
        disable_linked_collisions: bool,
        #[serde(default)]
        override_iterations: u32,
    },
    Spring {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        rest_length: f32,
        stiffness: f32,
        damping: f32,
        #[serde(default)]
        break_threshold: f32,
        #[serde(default)]
        disable_linked_collisions: bool,
        #[serde(default)]
        override_iterations: u32,
    },
    Universal {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        axis_a: Vec3,
        axis_b: Vec3,
        axis2_a: Vec3,
        axis2_b: Vec3,
        #[serde(default)]
        break_threshold: f32,
        #[serde(default)]
        disable_linked_collisions: bool,
        #[serde(default)]
        override_iterations: u32,
    },
    Slider {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        axis_a: Vec3,
        axis_b: Vec3,
        limit_min: f32,
        limit_max: f32,
        #[serde(default)]
        break_threshold: f32,
        #[serde(default)]
        disable_linked_collisions: bool,
        #[serde(default)]
        override_iterations: u32,
    },
    Piston {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        axis_a: Vec3,
        axis_b: Vec3,
        limit_min: f32,
        limit_max: f32,
        motor_speed: f32,
        motor_max_force: f32,
        #[serde(default)]
        break_threshold: f32,
        #[serde(default)]
        disable_linked_collisions: bool,
        #[serde(default)]
        override_iterations: u32,
    },
    Motor {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        axis_a: Vec3,
        axis_b: Vec3,
        target_speed: f32,
        max_impulse: f32,
        #[serde(default)]
        break_threshold: f32,
        #[serde(default)]
        disable_linked_collisions: bool,
        #[serde(default)]
        override_iterations: u32,
    },
    Generic6Dof {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        linear_min: Vec3,
        linear_max: Vec3,
        angular_min: Vec3,
        angular_max: Vec3,
        linear_drive_velocity: Vec3,
        angular_drive_velocity: Vec3,
        drive_max_force: f32,
        #[serde(default)]
        break_threshold: f32,
        #[serde(default)]
        disable_linked_collisions: bool,
        #[serde(default)]
        override_iterations: u32,
    },
    Generic6DofSpring {
        body_a: JoltBodyId,
        body_b: JoltBodyId,
        anchor_a: Vec3,
        anchor_b: Vec3,
        linear_stiffness: Vec3,
        linear_damping: Vec3,
        angular_stiffness: Vec3,
        angular_damping: Vec3,
        #[serde(default)]
        break_threshold: f32,
        #[serde(default)]
        disable_linked_collisions: bool,
        #[serde(default)]
        override_iterations: u32,
    },
}

pub fn constraint_meta(jc: &JoltConstraint) -> (f32, bool, u32) {
    match jc {
        JoltConstraint::Fixed { break_threshold, disable_linked_collisions, override_iterations, .. }
        | JoltConstraint::Point { break_threshold, disable_linked_collisions, override_iterations, .. }
        | JoltConstraint::Distance { break_threshold, disable_linked_collisions, override_iterations, .. }
        | JoltConstraint::Hinge { break_threshold, disable_linked_collisions, override_iterations, .. }
        | JoltConstraint::SwingTwist { break_threshold, disable_linked_collisions, override_iterations, .. }
        | JoltConstraint::Spring { break_threshold, disable_linked_collisions, override_iterations, .. }
        | JoltConstraint::Universal { break_threshold, disable_linked_collisions, override_iterations, .. }
        | JoltConstraint::Slider { break_threshold, disable_linked_collisions, override_iterations, .. }
        | JoltConstraint::Piston { break_threshold, disable_linked_collisions, override_iterations, .. }
        | JoltConstraint::Motor { break_threshold, disable_linked_collisions, override_iterations, .. }
        | JoltConstraint::Generic6Dof { break_threshold, disable_linked_collisions, override_iterations, .. }
        | JoltConstraint::Generic6DofSpring { break_threshold, disable_linked_collisions, override_iterations, .. } => {
            (*break_threshold, *disable_linked_collisions, *override_iterations)
        }
    }
}

pub fn constraint_bodies(jc: &JoltConstraint) -> (JoltBodyId, JoltBodyId) {
    match jc {
        JoltConstraint::Fixed { body_a, body_b, .. }
        | JoltConstraint::Point { body_a, body_b, .. }
        | JoltConstraint::Distance { body_a, body_b, .. }
        | JoltConstraint::Hinge { body_a, body_b, .. }
        | JoltConstraint::SwingTwist { body_a, body_b, .. }
        | JoltConstraint::Spring { body_a, body_b, .. }
        | JoltConstraint::Universal { body_a, body_b, .. }
        | JoltConstraint::Slider { body_a, body_b, .. }
        | JoltConstraint::Piston { body_a, body_b, .. }
        | JoltConstraint::Motor { body_a, body_b, .. }
        | JoltConstraint::Generic6Dof { body_a, body_b, .. }
        | JoltConstraint::Generic6DofSpring { body_a, body_b, .. } => (*body_a, *body_b),
    }
}
