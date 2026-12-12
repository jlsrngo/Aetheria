//! Motion Core — deterministic motion IR, kinematic interpolation, coordination, rigid-body
//! physics, character ground contact, ragdolls, secondary springs, particles, and XPBD
//! cloth/soft-body simulation.
//!
//! Grouped by concern: [`ir`] (contract/registry), [`timeline`] (sampling & evaluation),
//! [`sim`] (physics & simulation), and [`fx`] (effects/compositing). Every module is also
//! re-exported at `core::<module>` so existing public paths stay stable.

pub mod fx;
pub mod ir;
pub mod sim;
pub mod timeline;

pub use fx::{effects, visual_effects};
pub use ir::{contract, motion_ir, registry};
pub use sim::{
    forma_bridge, jolt_physics, particles, physics, secondary_physics, volume_sim, xpbd_softbody,
};
pub use timeline::{
    action, anim_data, character_actions, coordinator, curve_ops, dope_ops, interaction,
    interpolation, kernel, overlay, runtime, world,
};
