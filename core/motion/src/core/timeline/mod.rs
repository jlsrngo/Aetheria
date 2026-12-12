//! Motion Timeline — deterministic time sampling, interpolation, blending, coordination,
//! overlay/NLA evaluation, semantic interaction, and world-level evaluation.

pub mod action;
pub mod anim_data;
pub mod character_actions;
pub mod camera_solve;
pub mod curve_ops;
pub mod coordinator;
pub mod dope_ops;
pub mod driver_eval;
pub mod interaction;
pub mod interpolation;
pub mod mocap_import;
pub mod kernel;
pub mod tracking_solve;
pub mod overlay;
pub mod runtime;
pub mod world;
