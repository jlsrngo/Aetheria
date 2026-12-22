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
