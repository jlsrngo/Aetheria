//! Imports shared by the G-buffer submodules.
pub(super) use crate::camera::Camera3D;
pub(super) use crate::mesh::MeshData;
pub(super) use crate::renderer::{DrawItem, DrawKind, GpuMesh};
pub(super) use bytemuck::{Pod, Zeroable};
pub(super) use glam::Mat4;
pub(super) use std::collections::HashMap;
pub(super) use wgpu::util::DeviceExt;
