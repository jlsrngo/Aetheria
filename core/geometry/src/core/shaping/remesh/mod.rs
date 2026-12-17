//! Pure-Rust Surface Nets Voxel Remesher (~15 KB compiled vs Blender's 63 MB OpenVDB)
//! + Exact Watertight Plane Bisect (`bisect_mesh`).
mod bisect;
mod dual;
mod sdf;
mod voxel;

pub use bisect::bisect_mesh;
pub use sdf::sdf_boolean_blend;
pub use voxel::{remesh_voxel, remesh_voxel_ext, remesh_with_mode, RemeshMode, VoxelRemeshOptions};
