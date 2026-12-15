//! Pure-Rust Rigid-Body, Collision, Constraint, Character-Controller, and Ragdoll Kernel (`jolt_physics`),
//! backed by `rapier3d` + `parry3d` behind Motion Core's authoritative `PhysicsAdapter` / `JoltPhysicsSystem` contract.

mod backend;
mod body;
mod character;
mod collision;
mod contact;
mod joint;
mod ragdoll;
mod shape;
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
