//! Cycles-Lite Path Tracer (`<2 MB` CPU / `<1 MB` WASM):
//! - `16×16` Morton-ordered tile megakernel over `BVH4`+WiVe+Woop `Tri4SoA`
//! - `ZSobol` + Burley (2020) hash-based Owen scrambling and table-free Sobol coordinates
//! - Many-light importance sampling (O(1) CDF / Local RIS `M=4`) + HDRI 2D CDF + MIS (Veach beta=2)
//! - Adaptive sampling with interleaved means and RGB standard error, plus luminance variance for denoising
//! - Indirect radiance clamping (`10.0`), Filter Glossy, Russian Roulette (`min_bounces = 3`),
//!   Transparent Architectural Glass shadow approx, Cycles X Shadow Catcher ratio estimator, thin-lens DoF
mod render;
mod sampling;
mod trace;

#[cfg(test)]
mod adaptive_tests;
#[cfg(test)]
mod lens_tests;

pub use render::{render_path_cycles, render_path_cycles_with_mode};
pub use sampling::MisMode;

pub(crate) use render::render_path_cycles_band;

#[cfg(test)]
pub(crate) use crate::bvh::SceneBvh;
#[cfg(test)]
pub(crate) use crate::cpu::sampler::ZSobolSampler;
#[cfg(test)]
pub(crate) use crate::ir::{Camera, Light, RenderConfig, Vec2, Vec3};
#[cfg(test)]
pub(crate) use sampling::PixelSamples;
#[cfg(test)]
pub(crate) use trace::{generate_camera_ray, trace_sss_random_walk};
