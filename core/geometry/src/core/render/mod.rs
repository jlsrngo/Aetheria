mod blueprint;
mod camera;
mod framebuffer;
mod ortho;
mod pipeline;
mod png;

#[cfg(test)]
mod camera_tests;
#[cfg(test)]
mod look_at_camera_tests;

pub use blueprint::{
    render_blueprint_svg_string, render_blueprint_svg_string_with_unit, write_blueprint_svg,
    write_blueprint_svg_with_unit,
};
pub use camera::Camera;

pub(crate) use crate::math::Vec3;
pub(crate) use crate::mesh::PolyMesh;
pub(crate) use ortho::OrthoCam;
pub use pipeline::{
    render_camera_png_bytes, render_quad_png, render_quad_png_bytes, render_view_png,
    render_view_png_bytes,
};

#[cfg(test)]
pub(crate) use framebuffer::RENDER_POOL;
