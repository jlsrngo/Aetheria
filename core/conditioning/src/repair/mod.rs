//! Mesh repair pipeline: weld, non-manifold repair, prune, normals, hole fill, QEM decimation.

mod fill_holes;
mod manifold;
mod normals;
mod prune;
mod qem;
mod transform;
mod weld;

#[cfg(test)]
mod tests;

pub use fill_holes::fill_holes;
pub use manifold::repair_non_manifold;
pub use normals::fix_normals;
pub use prune::{prune_components, prune_components_ex};
pub use qem::decimate_qem;
pub use transform::{normalize, reorient_up, rotate_euler};
pub use weld::{compact_unused_verts, weld, weld_ex};

#[cfg(test)]
pub(crate) use crate::math::Vec3;
#[cfg(test)]
pub(crate) use crate::mesh::Mesh;
