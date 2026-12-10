//! Blender interop — evaluates a saved Blender scene in a background process and imports
//! its GLB (native hosts only; the exporter script ships alongside this module).

#[cfg(not(target_arch = "wasm32"))]
pub mod blender_bridge;
