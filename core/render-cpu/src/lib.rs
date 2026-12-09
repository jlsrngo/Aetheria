//! Aetheria Unified CPU/WASM Spatial BVH4 & Offline OpenPBR Path-Tracing Renderer (`render-cpu`).
//!
//! Consolidates:
//! - [`ir`]: Scene IR & OpenPBR v1.1.2 material definitions
//! - [`bvh`]: 16-bin SAH BVH4 + WiVe + Woop watertight ray intersection
//! - [`cpu`]: Fast EEVEE-Lite + Path-Traced OpenPBR renderer, AgX/PBR Neutral & 9-invariant visual oracle

pub mod bvh;
pub mod cpu;
pub mod ir;
