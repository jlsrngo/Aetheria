//! Analytical SDF Directional Shadow Map synthesizer (`sdf_lighting.rs`).
//!
//! Generates smooth signed-distance light-angle threshold maps across UV `(u, v) in [0, 1]^2`
//! for stylized facial shading and sculpted organic surfaces without spherical polygon shading.

use crate::image_buf::{clamp_u8, smoothstep, TextureGray};

/// Generates a deterministic `size x size` grayscale SDF shadow threshold map (`0..=255`).
#[deprecated(note = "legacy 2D SDF map; mesh-baked facial SDF deferred to P34")]
pub fn generate_face_sdf_shadow_map(size: u32) -> TextureGray {
    let size = size.clamp(32, 1024);
    let mut pixels = Vec::with_capacity((size as usize) * (size as usize));
    let inv = 1.0 / (size - 1).max(1) as f32;

    for y in 0..size {
        let v = y as f32 * inv;
        for x in 0..size {
            let u = x as f32 * inv;

            let mut thresh = 0.08 + 0.84 * u;

            let nose_v = ((v - 0.62) / 0.16).clamp(-1.5, 1.5);
            let nose_env = (1.0 - smoothstep(0.0, 1.0, nose_v.abs())).powf(1.3);
            let nose_wing = (-((u - 0.48) / 0.08).powi(2)).exp() * nose_env;
            thresh -= 0.14 * nose_wing;

            let cheek_v = 1.0 - smoothstep(0.0, 0.22, (v - 0.70).abs());
            let cheek_u = 1.0 - smoothstep(0.0, 0.24, (u - 0.26).abs());
            thresh -= 0.10 * cheek_v * cheek_u;

            let forehead_env = 1.0 - smoothstep(0.22, 0.46, v);
            let center_env = 1.0 - smoothstep(0.10, 0.45, (u - 0.5).abs());
            thresh += 0.09 * forehead_env * center_env;

            let chin_env = smoothstep(0.82, 0.98, v);
            thresh -= 0.12 * chin_env * (1.0 - 0.5 * u);

            pixels.push(clamp_u8(thresh));
        }
    }

    TextureGray {
        width: size,
        height: size,
        pixels,
    }
}

/// Evaluates lit ratio (`0.0..=1.0`) from an SDF shadow threshold map given horizontal light
/// projection `light_right` and forward light projection `light_fwd`.
#[deprecated(note = "legacy 2D SDF map; mesh-baked facial SDF deferred to P34")]
pub fn sample_sdf_shadow_lit(
    sdf: &TextureGray,
    u: f32,
    v: f32,
    light_right: f32,
    light_fwd: f32,
    softness: f32,
) -> f32 {
    if sdf.width == 0 || sdf.height == 0 {
        return 1.0;
    }
    let su = if light_right >= 0.0 {
        u.clamp(0.0, 1.0)
    } else {
        (1.0 - u).clamp(0.0, 1.0)
    };
    let sv = v.clamp(0.0, 1.0);
    let px = ((su * (sdf.width - 1) as f32).round() as usize).min(sdf.width as usize - 1);
    let py = ((sv * (sdf.height - 1) as f32).round() as usize).min(sdf.height as usize - 1);
    let threshold = sdf.pixels[py * sdf.width as usize + px] as f32 / 255.0;

    let light_angle_norm = (0.5 - 0.5 * light_fwd.clamp(-1.0, 1.0)).clamp(0.0, 1.0);
    let soft = softness.clamp(0.005, 0.15);
    smoothstep(light_angle_norm - soft, light_angle_norm + soft, threshold)
}
