//! Render-side 3D particle billboard batcher & sprite rasterizer (`particle_3d.rs`).
//!
//! All ballistic particle kinematics, gravity, drag, and emitter specs are owned by
//! `motion_core::particles` (single-authority Motion & Physics Kernel); this module keeps only
//! GPU billboard quad assembly and sprite texture generation inside `aetheria-render`.

use crate::camera::Camera3D;
use crate::mesh::{MeshData, Vertex};
use glam::Vec3;

pub use motion_core::particles::{
    available_emitter_ids, evaluate_emitter_particles, load_emitter_preset, validate_emitter_spec,
    EmitterSourceShape, EmitterSpecV1, Particle3dSample, GRAVITY_Y, MAX_PARTICLES_3D,
};

/// Builds a single camera-facing billboard quad `MeshData` for `samples`.
pub fn build_billboard_mesh(samples: &[Particle3dSample], cam: &Camera3D) -> MeshData {
    let to_cam = (cam.eye - cam.target).normalize_or_zero();
    let forward = if to_cam.length_squared() < 1e-6 {
        Vec3::Z
    } else {
        to_cam
    };
    let cam_right = cam.up.cross(forward).normalize_or_zero();
    let cam_right = if cam_right.length_squared() < 1e-6 {
        Vec3::X
    } else {
        cam_right
    };
    let cam_up = forward.cross(cam_right).normalize();

    let mut vertices = Vec::with_capacity(samples.len() * 4);
    let mut indices = Vec::with_capacity(samples.len() * 6);
    let n = forward.to_array();
    let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];

    for (idx, s) in samples.iter().enumerate() {
        let base = (idx * 4) as u32;
        let r = cam_right * s.size;
        let u = cam_up * s.size;
        let corners = [
            s.world_pos - r - u,
            s.world_pos + r - u,
            s.world_pos + r + u,
            s.world_pos - r + u,
        ];
        for k in 0..4 {
            vertices.push(Vertex {
                pos: corners[k].to_array(),
                normal: n,
                smooth_normal: n,
                uv: uvs[k],
                tangent: [1.0, 0.0, 0.0, 1.0],
            });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    MeshData { vertices, indices }
}

/// Generates a 32x32 procedural white-RGB alpha-masked RGBA8 sprite texture for `sprite_kind`.
pub fn build_particle_sprite_rgba(sprite_kind: &str) -> (u32, u32, Vec<u8>) {
    let w = 32u32;
    let h = 32u32;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32 - 0.5;
            let v = (y as f32 + 0.5) / h as f32 - 0.5;
            let inside = match sprite_kind.trim() {
                "rain_streak" => u.abs() <= 0.11 && v.abs() <= 0.44,
                "spark_streak" => {
                    (u.abs() + v.abs() <= 0.34)
                        || (u.abs() <= 0.08 && v.abs() <= 0.44)
                        || (v.abs() <= 0.08 && u.abs() <= 0.44)
                }
                "petal" => {
                    let rx = u * 1.35;
                    let ry = v * 0.95;
                    let notch = v < -0.24 && u.abs() < 0.09;
                    (rx * rx + ry * ry <= 0.18) && !notch
                }
                _ => {
                    // Stylized 3-lobe anime dust / puff silhouette
                    let d0 = u * u + (v + 0.04) * (v + 0.04);
                    let d1 = (u + 0.14) * (u + 0.14) + (v - 0.06) * (v - 0.06);
                    let d2 = (u - 0.14) * (u - 0.14) + (v - 0.06) * (v - 0.06);
                    d0 <= 0.14 || d1 <= 0.09 || d2 <= 0.09
                }
            };
            let idx = ((y * w + x) * 4) as usize;
            rgba[idx] = 255;
            rgba[idx + 1] = 255;
            rgba[idx + 2] = 255;
            rgba[idx + 3] = if inside { 255 } else { 0 };
        }
    }
    (w, h, rgba)
}
