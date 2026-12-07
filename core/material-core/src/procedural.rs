//! Domain-agnostic procedural grid evaluation helpers over [`CompiledGraph`] (`procedural.rs`).
//!
//! Replaces the legacy object-typed switch dispatcher with uniform IR graph evaluation
//! across planar `[0, 1]^2` surface domains when evaluating standalone material swatches.

use crate::evaluator::{CompiledGraph, SurfaceSample};
use crate::image_buf::{clamp_u8, TextureGray, TextureRgba};

/// Standalone CPU material swatch channels (`albedo`, optional tangent-space `normal`,
/// packed linear ORM `roughness_metallic` where `R=AO, G=roughness, B=metallic`, plus
/// optional `height`, `ao`, `opacity`, `emissive`).
#[derive(Debug, Clone)]
pub struct MaterialBundle {
    pub albedo: TextureRgba,
    pub normal: Option<TextureRgba>,
    pub roughness_metallic: Option<TextureRgba>,
    pub height: Option<TextureGray>,
    pub ao: Option<TextureGray>,
    pub opacity: Option<TextureGray>,
    pub emissive: Option<TextureRgba>,
}

/// Evaluates any compiled IR graph over a flat `size x size` unit swatch (`[-0.5, 0.5]` XY)
/// and returns a complete [`MaterialBundle`] (linear roughness/metallic, derived tangent normal).
pub fn evaluate_swatch_bundle(compiled: &CompiledGraph, size: u32) -> MaterialBundle {
    let size = size.clamp(32, 1024);
    let w = size as usize;
    let inv = 1.0 / (size - 1).max(1) as f32;
    let mut albedo = TextureRgba::filled(size, size, [0, 0, 0, 255]);
    let mut rm = TextureRgba::filled(size, size, [255, 180, 0, 255]);
    let mut normal = TextureRgba::filled(size, size, [128, 128, 255, 255]);
    let mut height_tex = TextureGray::filled(size, size, 128);
    let mut ao_tex = TextureGray::filled(size, size, 255);
    let mut opacity_tex = TextureGray::filled(size, size, 255);
    let mut emissive_tex = TextureRgba::filled(size, size, [0, 0, 0, 255]);
    let mut has_emissive = false;
    let step = inv.max(1e-3);

    for y in 0..size {
        let v = y as f32 * inv;
        let py = 0.5 - v;
        for x in 0..size {
            let u = x as f32 * inv;
            let px = u - 0.5;
            let sample = SurfaceSample {
                position_obj: [px, py, 0.0],
                position_world: [px, py, 0.0],
                normal: [0.0, 0.0, 1.0],
                tangent: [1.0, 0.0, 0.0],
                bitangent: [0.0, -1.0, 0.0],
                uv: [u, v],
                axis_height: 1.0 - v,
                boundary_dist: (u.min(1.0 - u)).min(v.min(1.0 - v)),
                curvature: 0.0,
                ao: 1.0,
                edge_wear: 0.0,
                ..SurfaceSample::default()
            };
            let res = compiled.evaluate(&sample);
            albedo.set(
                x,
                y,
                [
                    crate::bake::linear_to_srgb(res.base_color[0]),
                    crate::bake::linear_to_srgb(res.base_color[1]),
                    crate::bake::linear_to_srgb(res.base_color[2]),
                    res.opacity,
                ],
            );

            let pix_i = (y as usize) * w + (x as usize);
            let rm_idx = pix_i * 4;
            let ao_u8 = clamp_u8(res.ao);
            rm.pixels[rm_idx] = ao_u8;
            rm.pixels[rm_idx + 1] = clamp_u8(res.roughness);
            rm.pixels[rm_idx + 2] = clamp_u8(res.metallic);
            rm.pixels[rm_idx + 3] = 255;

            ao_tex.pixels[pix_i] = ao_u8;
            opacity_tex.pixels[pix_i] = clamp_u8(res.opacity);
            height_tex.pixels[pix_i] = clamp_u8(compiled.evaluate_height(&sample));
            if res.emissive.iter().any(|&v| v > 1e-4) {
                has_emissive = true;
                emissive_tex.set(
                    x,
                    y,
                    [
                        crate::bake::linear_to_srgb(res.emissive[0]),
                        crate::bake::linear_to_srgb(res.emissive[1]),
                        crate::bake::linear_to_srgb(res.emissive[2]),
                        1.0,
                    ],
                );
            }

            let mut sxp = sample.clone();
            sxp.position_obj[0] += step;
            sxp.position_world[0] += step;
            sxp.uv[0] += inv;
            let mut sxm = sample.clone();
            sxm.position_obj[0] -= step;
            sxm.position_world[0] -= step;
            sxm.uv[0] -= inv;
            let mut syp = sample.clone();
            syp.position_obj[1] -= step;
            syp.position_world[1] -= step;
            syp.uv[1] += inv;
            let mut sym = sample;
            sym.position_obj[1] += step;
            sym.position_world[1] += step;
            sym.uv[1] -= inv;

            let dh_dt =
                (compiled.evaluate_height(&sxp) - compiled.evaluate_height(&sxm)) / (2.0 * step);
            let dh_db =
                (compiled.evaluate_height(&syp) - compiled.evaluate_height(&sym)) / (2.0 * step);
            let len = (dh_dt * dh_dt + dh_db * dh_db + 1.0).sqrt().max(1e-6);
            normal.set(
                x,
                y,
                [
                    (-dh_dt / len) * 0.5 + 0.5,
                    (-dh_db / len) * 0.5 + 0.5,
                    (1.0 / len) * 0.5 + 0.5,
                    1.0,
                ],
            );
        }
    }

    MaterialBundle {
        albedo,
        normal: Some(normal),
        roughness_metallic: Some(rm),
        height: Some(height_tex),
        ao: Some(ao_tex),
        opacity: Some(opacity_tex),
        emissive: has_emissive.then_some(emissive_tex),
    }
}
