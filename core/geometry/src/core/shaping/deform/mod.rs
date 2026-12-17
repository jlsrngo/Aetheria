//! Pure-Rust Mesh Modifiers:
//! - True normal-offset `solidify_mesh` (angle-weighted vertex pseudonormals + miter clamping)
//! - Non-linear deformers: `deform_simple` (bend, twist, taper), `deform_curve`, `deform_lattice`
//!   with automatic edge pre-subdivision so coarse primitives deform smoothly!
use crate::math::Vec3;
use crate::mesh::PolyMesh;

pub mod face_sets;
pub mod sculpt;
pub mod sculpt_session;

pub use face_sets::{
    connected_face_component, extract_face_sets, face_set_ids, face_set_sculpt_mask,
    grow_face_set, relax_face_set_boundary,
};
pub use sculpt::{
    deform_sculpt, deform_sculpt_ex, deform_sculpt_stroke, SculptAutomaskFlags,
    SculptBoundaryDeform, SculptClothDeform, SculptElasticDeform, SculptFalloff, SculptMode,
    SculptParams, SculptPoseMode, SculptPoseOrigin, SculptTrimMode,
};
pub use sculpt_session::SculptSession;

mod deformers;
mod noise;
mod solidify;

#[cfg(test)]
mod tests;

pub use deformers::{
    deform_curve, deform_curve_ex, deform_lattice, deform_simple, deform_simple_opts,
    screw_profile, symmetrize_mesh, SimpleDeformOptions,
};
pub use noise::{deform_noise, deform_worley, worley_noise_3d};
pub use solidify::{solidify_mesh, solidify_mesh_ex, solidify_mesh_nonmanifold};
