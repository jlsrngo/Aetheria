//! Imports shared by the renderer submodules.
pub(super) use crate::camera::Camera3D;
pub(super) use crate::mesh::{MeshData, Vertex};
pub(super) use bytemuck::{Pod, Zeroable};
pub(super) use glam::{Mat4, Vec3};
pub(super) use std::collections::HashMap;
pub(super) use wgpu::util::DeviceExt;
