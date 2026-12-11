//! Shared imports for the mesh IO submodules.
pub(crate) use crate::bake::{compute_seam_tangents, linear_to_srgb, seam_key};
pub(crate) use crate::form::compute_vertex_mean_curvature;
pub(crate) use crate::math::{Mat4, Vec2, Vec3};
pub(crate) use crate::mesh::{AssetState, Mesh, PbrMaterial, Texture2D};
pub(crate) use crate::physics::{compute_physics_report, BodyInertia};
pub(crate) use crate::png::{decode_png, encode_png_rgb};
pub(crate) use crate::quad::{quad_uvs_continuous, QuadFace, QuadReport};
pub(crate) use std::collections::BTreeMap;
pub(crate) use std::fmt::Write as FmtWrite;
pub(crate) use std::sync::Arc;
