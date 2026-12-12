//! Non-Destructive Procedural Modifier Stack (`geometry::modifiers`).
//!
//! Mirrors Blender's modifier stack architecture on top of [`crate::core::PolyMesh`]:
//! - Stores an ordered list of toggleable modifier descriptors (`Mirror`, `Subsurf`, `Bevel`,
//!   `Solidify`, `DeformSimple`, `Repair`).
//! - Evaluates deterministically over a base rest mesh without losing topological lineage
mod deform_apply;
pub(crate) mod helpers;
mod stack;
mod topology_apply;
mod transfer_apply;
mod types;

#[cfg(test)]
mod tests;

pub use stack::ModifierStack;
pub use types::*;
pub(crate) use deform_apply::apply_laplacian_deform;

#[cfg(test)]
pub(crate) use crate::core::math::Vec3;
