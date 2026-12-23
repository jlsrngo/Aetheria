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
