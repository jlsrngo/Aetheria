//! Pure-Rust JoltPhysics Architecture Port (`jolt_physics`).
//!
//! Faithful pure-Rust, deterministic, WASM-safe port of the core `JoltPhysics`
//! (`wrong-nebula/JoltPhysics @ 33df8bcb0d86d9d502d972ff232372a3060e9639`, MIT License)
//! rigid-body, collision, constraint, character-controller, and ragdoll subsystems:
//! - `JoltPhysicsSystem`: broadphase AABB layer pruning + narrowphase (`Sphere`, `Box`, `Capsule`, `Plane`)
//! - Sequential Impulse (Projected Gauss-Seidel) solver with Baumgarte stabilization, Coulomb friction & restitution
//! - Joint constraints: `Fixed`, `Point` (ball-socket), `Distance`, `Hinge` (with angle limits), `SwingTwist` (cone/twist limits)
//! - `JoltCharacterVirtual`: capsule character controller with gravity, ground contact, slope limit, and obstacle slide
//! - `JoltRagdoll`: multi-body articulated ragdoll synced back to `BTreeMap<String, (Vec3, Quat)>` bone poses
//! - `PhysicsAdapter` trait connecting Jolt cleanly behind Motion Core's authoritative ownership boundary.

mod body;
mod character;
mod collision;
mod contact;
mod joint;
mod math;
mod ragdoll;
mod shape;
mod step;
mod system;
mod types;

pub use body::{mass_from_mesh, BodyCreationSettings, JoltBody};
pub use character::{GroundState, JoltCharacterVirtual};
pub use collision::collide_shapes;
pub use contact::JoltContactManifold;
pub use joint::{constraint_bodies, constraint_meta, JoltConstraint};
pub use ragdoll::JoltRagdoll;
pub use shape::{CompoundChild, JoltShape};
pub use system::{
    BrokenConstraintEvent, JoltBodySnapshot, JoltPhysicsSystem, JoltWorldSnapshot, PhysicsAdapter,
};
pub use types::{BroadPhaseLayer, JoltBodyId, MotionType};

#[cfg(test)]
mod tests;
