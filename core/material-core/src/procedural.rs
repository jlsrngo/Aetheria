//! Domain-agnostic procedural grid evaluation helpers over [`CompiledGraph`] (`procedural.rs`).
//!
//! Replaces the legacy object-typed switch dispatcher with uniform IR graph evaluation
//! across planar `[0, 1]^2` surface domains when evaluating standalone material swatches.

use crate::evaluator::{CompiledGraph, SurfaceSample};
use crate::image_buf::{clamp_u8, TextureRgba};

/// Standalone CPU material swatch channels (`albedo`, optional tangent-space `normal`,
/// and packed linear ORM `roughness_metallic` where `R=AO, G=roughness, B=metallic`).
#[derive(Debug, Clone)]
pub struct MaterialBundle {
    pub albedo: TextureRgba,
    pub normal: Option<TextureRgba>,
    pub roughness_metallic: Option<TextureRgba>,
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
                tags: Default::default(),
            };
            let res = compiled.evaluate(&sample);
            albedo.set(
                x,
                y,
                [
                    res.base_color[0],
                    res.base_color[1],
                    res.base_color[2],
                    res.opacity,
                ],
            );

            let rm_idx = ((y as usize) * w + (x as usize)) * 4;
            rm.pixels[rm_idx] = clamp_u8(res.ao);
            rm.pixels[rm_idx + 1] = clamp_u8(res.roughness);
            rm.pixels[rm_idx + 2] = clamp_u8(res.metallic);
            rm.pixels[rm_idx + 3] = 255;

            let mut sxp = sample.clone();
            sxp.position_obj[0] += step;
            sxp.position_world[0] += step;
            let mut sxm = sample.clone();
            sxm.position_obj[0] -= step;
            sxm.position_world[0] -= step;
            let mut syp = sample.clone();
            syp.position_obj[1] -= step;
            syp.position_world[1] -= step;
            let mut sym = sample;
            sym.position_obj[1] += step;
            sym.position_world[1] += step;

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
    }
}
