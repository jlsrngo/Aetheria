//! Headless `wgpu` 4x MSAA toon/outline/2.5D offscreen renderer with fast RGBA readback.

mod frame;
mod init;
mod mesh;
mod prelude;
mod settings;
mod targets;
mod texture;
mod types;

pub use types::{
    DrawItem, DrawKind, RenderProfile, RigRenderer, TextureColorSpace, OUTLINE_WGSL,
    SHADOW_25D_WGSL, SHADOW_DEPTH_WGSL, TOON_WGSL,
};
pub(crate) use types::{
    FrameUniform, GpuMesh, GpuTexture, ObjectUniform, RenderTargets, MSAA_SAMPLES, SHADOW_MAP_SIZE,
};
