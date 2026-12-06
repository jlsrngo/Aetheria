//! Universal Procedural Surface Map Synthesizer (`procedural.rs`).
//!
//! Pure-CPU, deterministic, domain-agnostic surface texture generator covering clothing, cloaks,
//! leather, wood, stone/marble, brushed metal, skin, and foliage — outputting albedo, tangent-space
//! normal maps, roughness/metallic maps, and calibrated `LookdevProfile`s.

use crate::image_buf::{clamp_u8, fbm_2d, lerp, worley_2d, TextureRgba};
use crate::profile::{LookdevProfile, MaterialBundle, SurfaceClass};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProceduralSurfaceKind {
    ClothPleated,
    TunicHemTrim,
    DrapedCloak,
    Leather,
    WoodGrain,
    StoneMarble,
    BrushedMetal,
    SkinMatte,
    Foliage,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceMaterialSpec {
    pub kind: ProceduralSurfaceKind,
    pub base_rgb: [f32; 3],
    pub accent_rgb: [f32; 3],
    pub seed: u32,
}

impl SurfaceMaterialSpec {
    pub fn new(kind: ProceduralSurfaceKind, base_rgb: [f32; 3]) -> Self {
        Self {
            kind,
            base_rgb,
            accent_rgb: [0.88, 0.72, 0.28], // default warm gold embroidery/trim accent
            seed: 101,
        }
    }
}

/// Converts a scalar heightfield `[0, 1]` into a tangent-space normal map `TextureRgba`.
fn heightfield_to_normal_map(heights: &[f32], size: u32, strength: f32) -> TextureRgba {
    let w = size as usize;
    let mut out = TextureRgba::filled(size, size, [128, 128, 255, 255]);
    for y in 0..w {
        let ym = (y + w - 1) % w;
        let yp = (y + 1) % w;
        for x in 0..w {
            let xm = (x + w - 1) % w;
            let xp = (x + 1) % w;
            let dx = (heights[y * w + xp] - heights[y * w + xm]) * strength;
            let dy = (heights[yp * w + x] - heights[ym * w + x]) * strength;
            let len = (dx * dx + dy * dy + 1.0).sqrt().max(1e-6);
            let nx = (-dx / len) * 0.5 + 0.5;
            let ny = (-dy / len) * 0.5 + 0.5;
            let nz = (1.0 / len) * 0.5 + 0.5;
            out.set(x as u32, y as u32, [nx, ny, nz, 1.0]);
        }
    }
    out
}

/// Synthesizes a complete `MaterialBundle` (albedo + normal + roughness/metallic + lookdev profile)
/// for any universal `SurfaceMaterialSpec`.
pub fn synthesize_surface_maps(spec: &SurfaceMaterialSpec, size: u32) -> MaterialBundle {
    let size = size.clamp(64, 1024);
    let w = size as usize;
    let inv = 1.0 / (size - 1).max(1) as f32;
    let mut albedo = TextureRgba::filled(size, size, [0, 0, 0, 255]);
    let mut rm = TextureRgba::filled(size, size, [0, 180, 0, 255]);
    let mut heights = vec![0.5f32; w * w];

    let [br, bg, bb] = spec.base_rgb;
    let [ar, ag, ab] = spec.accent_rgb;

    let (surface_class, normal_strength) = match spec.kind {
        ProceduralSurfaceKind::ClothPleated
        | ProceduralSurfaceKind::TunicHemTrim
        | ProceduralSurfaceKind::DrapedCloak => (SurfaceClass::ClothSoft, 1.6),
        ProceduralSurfaceKind::Leather => (SurfaceClass::Leather, 2.2),
        ProceduralSurfaceKind::WoodGrain => (SurfaceClass::Wood, 2.4),
        ProceduralSurfaceKind::StoneMarble => (SurfaceClass::Stone, 2.8),
        ProceduralSurfaceKind::BrushedMetal => (SurfaceClass::MetalPbr, 1.4),
        ProceduralSurfaceKind::SkinMatte => (SurfaceClass::SkinMatte, 0.3),
        ProceduralSurfaceKind::Foliage => (SurfaceClass::Foliage, 1.8),
    };

    for y in 0..size {
        let v = y as f32 * inv;
        for x in 0..size {
            let u = x as f32 * inv;
            let (mut r, mut g, mut b) = (br, bg, bb);
            let mut height: f32;
            let mut rough: f32;
            let mut metal = 0.0f32;

            match spec.kind {
                ProceduralSurfaceKind::ClothPleated | ProceduralSurfaceKind::TunicHemTrim => {
                    let pleat = (u * 9.0 * TAU).sin() * 0.055;
                    let weave = (((x / 2 + y / 2) & 1) as f32 - 0.5) * 0.028;
                    let ao = 0.90 + 0.14 * (1.0 - v);
                    let m = (ao + pleat + weave).clamp(0.65, 1.15);
                    r *= m;
                    g *= m;
                    b *= m;
                    height = (0.5 + pleat * 2.5 + weave * 1.2).clamp(0.0, 1.0);
                    rough = 0.84;

                    if spec.kind == ProceduralSurfaceKind::TunicHemTrim {
                        // Crisp ornamental double border & diamond embroidery near hem
                        let band1 = (v - 0.86).abs() < 0.022;
                        let band2 = (v - 0.92).abs() < 0.011;
                        let cell = (u * 14.0).fract() - 0.5;
                        let diamond = cell.abs() + ((v - 0.89) / 0.022).abs() < 0.42;
                        if band1 || band2 || diamond {
                            r = ar;
                            g = ag;
                            b = ab;
                            height = 0.78;
                            rough = 0.38;
                            metal = 0.65;
                        }
                    }
                }
                ProceduralSurfaceKind::DrapedCloak => {
                    let drape = (u * 6.0 * TAU + v * 1.1).sin() * 0.075
                        + (u * 13.0 * TAU).sin() * 0.024;
                    let weave = (fbm_2d(u * 26.0, v * 26.0, 2, spec.seed) - 0.5) * 0.04;
                    let grad = 0.84 + 0.18 * (1.0 - v);
                    let m = (grad + drape + weave).clamp(0.58, 1.14);
                    r *= m;
                    g *= m;
                    b *= m;
                    height = (0.5 + drape * 2.4 + weave).clamp(0.0, 1.0);
                    rough = 0.86;
                    if (v - 0.90).abs() < 0.015 {
                        r = lerp(r, ar, 0.78);
                        g = lerp(g, ag, 0.78);
                        b = lerp(b, ab, 0.78);
                        rough = 0.45;
                        metal = 0.45;
                    }
                }
                ProceduralSurfaceKind::Leather => {
                    let (f1, f2_f1) = worley_2d(u * 18.0, v * 18.0, spec.seed);
                    let pebble = (1.0 - f1).clamp(0.0, 1.0) * 0.10;
                    let crease = (1.0 - (f2_f1 * 5.0).clamp(0.0, 1.0)) * 0.06;
                    let patina = 0.92 + 0.10 * (1.0 - v);
                    let m = (patina + pebble - crease).clamp(0.70, 1.12);
                    r *= m;
                    g *= m;
                    b *= m;
                    height = (0.5 + pebble * 2.0 - crease * 2.2).clamp(0.0, 1.0);
                    rough = 0.58;
                    // Subtle saddle stitch along seams
                    if ((v - 0.10).abs() < 0.012 || (v - 0.90).abs() < 0.012) && ((x / 5) % 2 == 0) {
                        r = lerp(r, 0.94, 0.55);
                        g = lerp(g, 0.84, 0.55);
                        b = lerp(b, 0.62, 0.55);
                    }
                }
                ProceduralSurfaceKind::WoodGrain => {
                    let warp = fbm_2d(u * 5.0, v * 14.0, 3, spec.seed) * 1.6;
                    let rings = ((u * 9.0 + warp) * TAU).sin() * 0.5 + 0.5;
                    let fiber = (fbm_2d(u * 32.0, v * 4.0, 2, spec.seed + 7) - 0.5) * 0.08;
                    let m = 0.76 + rings * 0.28 + fiber;
                    r *= m;
                    g *= m * 0.97;
                    b *= m * 0.93;
                    height = (0.35 + rings * 0.45 + fiber).clamp(0.0, 1.0);
                    rough = 0.72 - rings * 0.12;
                }
                ProceduralSurfaceKind::StoneMarble => {
                    let n1 = fbm_2d(u * 6.0, v * 6.0, 4, spec.seed);
                    let vein = ((u * 4.0 + v * 2.5 + n1 * 3.5) * std::f32::consts::PI).sin().abs();
                    let vein_mask = (1.0 - vein).powf(5.0);
                    let micro = (fbm_2d(u * 28.0, v * 28.0, 2, spec.seed + 19) - 0.5) * 0.08;
                    let m = (0.86 + n1 * 0.20 + micro).clamp(0.65, 1.12);
                    r = lerp(r * m, ar * 0.65, vein_mask * 0.35);
                    g = lerp(g * m, ag * 0.65, vein_mask * 0.35);
                    b = lerp(b * m, ab * 0.68, vein_mask * 0.35);
                    height = (0.5 + micro * 2.0 - vein_mask * 0.18).clamp(0.0, 1.0);
                    rough = 0.68 + micro * 0.5;
                }
                ProceduralSurfaceKind::BrushedMetal => {
                    let streak = (fbm_2d(u * 48.0, v * 3.0, 3, spec.seed) - 0.5) * 0.14;
                    let edge_wear = ((u - 0.5).abs().max((v - 0.5).abs()) * 2.0).powf(4.0) * 0.12;
                    let m = (0.94 + streak + edge_wear).clamp(0.72, 1.18);
                    r *= m;
                    g *= m;
                    b *= m;
                    height = (0.5 + streak * 1.8).clamp(0.0, 1.0);
                    rough = (0.28 - edge_wear * 0.4 + streak.abs() * 0.3).clamp(0.12, 0.45);
                    metal = 0.90;
                }
                ProceduralSurfaceKind::SkinMatte => {
                    // Warm matte anime skin with subtle top-to-bottom subsurface warmth
                    let grad = 1.02 - 0.05 * v;
                    r *= grad;
                    g *= grad * 0.992;
                    b *= grad * 0.985;
                    height = 0.5;
                    rough = 0.92;
                }
                ProceduralSurfaceKind::Foliage => {
                    let dapple = fbm_2d(u * 8.0, v * 8.0, 3, spec.seed);
                    let vein = ((u - 0.5).abs() * 14.0 + v * 6.0).sin() * 0.04;
                    let m = 0.78 + dapple * 0.32 + vein;
                    r *= m * 0.96;
                    g *= m * 1.04;
                    b *= m * 0.92;
                    height = (0.4 + dapple * 0.4 + vein).clamp(0.0, 1.0);
                    rough = 0.76;
                }
            }

            albedo.set(x, y, [r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0), 1.0]);
            // glTF metallicRoughnessTexture convention: G = roughness, B = metallic
            let rm_idx = ((y as usize) * w + (x as usize)) * 4;
            rm.pixels[rm_idx] = 255;
            rm.pixels[rm_idx + 1] = clamp_u8(rough);
            rm.pixels[rm_idx + 2] = clamp_u8(metal);
            rm.pixels[rm_idx + 3] = 255;
            heights[(y as usize) * w + (x as usize)] = height;
        }
    }

    let normal = heightfield_to_normal_map(&heights, size, normal_strength);
    MaterialBundle {
        albedo,
        normal: Some(normal),
        roughness_metallic: Some(rm),
        sdf_shadow: None,
        specular_mask: None,
        profile: LookdevProfile::for_class(surface_class),
    }
}
