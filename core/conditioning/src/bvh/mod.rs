//! Pure-Rust binned-SAH 4-wide SIMD BVH4 (`QBVH`) + SoA 4-triangle leaf packets
//! for closest-point projection, occlusion/surface raycasting, and self-intersection audits.
//!
//! Uses hardware `aarch64` NEON (`float32x4_t`) on Apple Silicon / ARM64, hardware `x86_64` SSE2
//! (`__m128`) on x86_64, and auto-vectorizable 4-lane scalar loops on `wasm32` / other targets —
//! with zero external dependencies, zero per-query stack memset (`MaybeUninit`), single-`u32`
mod build;
mod codec;
mod core;
mod geom;
mod kernels;
mod stacks;
mod traverse;
mod types;

pub use core::{SelfIntersectionSplit, TriBvh};
pub use geom::closest_pt_on_tri;
