
use crate::bake::{bake_material, BakeParams, BakedMaterialMaps};
use crate::evaluator::CompiledGraph;
use crate::image_buf::TextureRgba;
use crate::ir::{MaterialRef, ParamValue};
use crate::presets::PresetRegistry;
use crate::procedural::evaluate_swatch_bundle;
use geometry::core::mesh::PolyMesh;
use geometry::core::surface_signals::VertexSurfaceSignals;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FacialSurfaceStyle {
    #[default]
    StylizedCel,
    Painted,
    SemiRealistic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FacialExpression {
    #[default]
    Neutral,
    Happy,
    Surprised,
    Serious,
    Shy,
}

#[derive(Debug, Clone, Default)]
pub struct FacialSurfaceParams {
    pub style: FacialSurfaceStyle,
    pub expression: FacialExpression,
    pub base_color: Option<[f32; 3]>,
    pub iris_color: Option<[f32; 3]>,
    pub iris_dark: Option<[f32; 3]>,
    pub lash_color: Option<[f32; 3]>,
    pub brow_color: Option<[f32; 3]>,
    pub blush_color: Option<[f32; 3]>,
    pub lip_color: Option<[f32; 3]>,
    pub blush_strength: Option<f32>,
    pub anchor_point: Option<[f32; 3]>,
    pub anchor_up: Option<[f32; 3]>,
    pub anchor_normal: Option<[f32; 3]>,
    pub anchor_scale: Option<[f32; 2]>,
}

fn build_overrides(params: &FacialSurfaceParams) -> BTreeMap<String, ParamValue> {
    let mut ov = BTreeMap::new();
    let finite_vec3 = |c: [f32; 3]| c.iter().all(|v| v.is_finite());
    if let Some(c) = params.base_color.filter(|c| finite_vec3(*c)) {
        ov.insert("base_color".into(), ParamValue::Vec3(c));
    }
    if let Some(c) = params.iris_color.filter(|c| finite_vec3(*c)) {
        ov.insert("iris_color".into(), ParamValue::Vec3(c));
    }
    if let Some(c) = params.iris_dark.filter(|c| finite_vec3(*c)) {
        ov.insert("iris_dark".into(), ParamValue::Vec3(c));
    }
    if let Some(c) = params.lash_color.filter(|c| finite_vec3(*c)) {
        ov.insert("lash_color".into(), ParamValue::Vec3(c));
    }
    if let Some(c) = params.brow_color.filter(|c| finite_vec3(*c)) {
        ov.insert("brow_color".into(), ParamValue::Vec3(c));
    }
    if let Some(c) = params.blush_color.filter(|c| finite_vec3(*c)) {
        ov.insert("blush_color".into(), ParamValue::Vec3(c));
    }
    if let Some(c) = params.lip_color.filter(|c| finite_vec3(*c)) {
        ov.insert("lip_color".into(), ParamValue::Vec3(c));
    }
    let style_blush = match params.style {
        FacialSurfaceStyle::StylizedCel => 0.36,
        FacialSurfaceStyle::Painted => 0.44,
        FacialSurfaceStyle::SemiRealistic => 0.24,
    };
    let style_rough = match params.style {
        FacialSurfaceStyle::StylizedCel => 0.80,
        FacialSurfaceStyle::Painted => 0.72,
        FacialSurfaceStyle::SemiRealistic => 0.58,
    };
    ov.insert("roughness".into(), ParamValue::Scalar(style_rough));
    let expr_blush_mul = match params.expression {
        FacialExpression::Shy => Some(1.6),
        FacialExpression::Happy => Some(1.2),
        FacialExpression::Serious => Some(0.5),
        _ => None,
    };
    if let Some(bs) = params.blush_strength.filter(|v| v.is_finite()) {
        ov.insert("blush_strength".into(), ParamValue::Scalar(bs.clamp(0.0, 2.0)));
    } else if let Some(mul) = expr_blush_mul {
        ov.insert("blush_strength".into(), ParamValue::Scalar(style_blush * mul));
    } else {
        ov.insert("blush_strength".into(), ParamValue::Scalar(style_blush));
    }
    if let Some(p) = params.anchor_point.filter(|c| finite_vec3(*c)) {
        ov.insert("anchor_point".into(), ParamValue::Vec3(p));
    }
    if let Some(u) = params.anchor_up.filter(|c| finite_vec3(*c)) {
        ov.insert("anchor_up".into(), ParamValue::Vec3(u));
    }
    if let Some(n) = params.anchor_normal.filter(|c| finite_vec3(*c)) {
        ov.insert("anchor_normal".into(), ParamValue::Vec3(n));
    }
    if let Some(s) = params.anchor_scale.filter(|s| s[0].is_finite() && s[1].is_finite()) {
        ov.insert("anchor_scale".into(), ParamValue::Vec3([s[0], s[1], 1.0]));
    }
    ov
}

pub fn compile_anchored_visage(params: &FacialSurfaceParams) -> Result<CompiledGraph, String> {
    let reg = PresetRegistry::builtin();
    let ov = build_overrides(params);
    reg.compile_ref(
        &MaterialRef::Preset {
            preset: "anchored_visage".into(),
            params: ov.clone(),
        },
        "presets.anchored_visage",
        &ov,
    )
}

pub fn bake_anchored_visage_on_mesh(
    part_name: &str,
    mesh: &PolyMesh,
    signals: &VertexSurfaceSignals,
    params: &FacialSurfaceParams,
    bake_params: &BakeParams,
) -> Result<BakedMaterialMaps, String> {
    let compiled = compile_anchored_visage(params)?;
    bake_material(part_name, mesh, signals, &compiled, bake_params)
}

pub fn synthesize_facial_surface_rgba(params: &FacialSurfaceParams, size: u32) -> TextureRgba {
    let compiled = compile_anchored_visage(params).unwrap_or_else(|_| {
        compile_anchored_visage(&FacialSurfaceParams::default())
            .expect("default anchored_visage preset must compile")
    });
    evaluate_swatch_bundle(&compiled, size).albedo
}

pub fn synthesize_facial_surface_png(
    params: &FacialSurfaceParams,
    size: u32,
) -> Result<Vec<u8>, String> {
    synthesize_facial_surface_rgba(params, size).encode_png()
}

#[derive(Debug, Clone)]
pub struct CharacterPbrMaps {
    pub albedo: TextureRgba,
    pub normal: TextureRgba,
    pub metallic_roughness: TextureRgba,
}

#[inline]
fn hash2_tile(x: i32, y: i32, period: i32, seed: u32) -> f32 {
    let wx = x.rem_euclid(period) as u32;
    let wy = y.rem_euclid(period) as u32;
    let mut h = wx
        .wrapping_mul(374_761_393)
        .wrapping_add(wy.wrapping_mul(668_265_263))
        .wrapping_add(seed.wrapping_mul(1_442_695_041));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0x00ff_ffff) as f32 / 16_777_215.0
}

fn value_noise_tile(u: f32, v: f32, freq: i32, seed: u32) -> f32 {
    let fx = u * freq as f32;
    let fy = v * freq as f32;
    let ix = fx.floor() as i32;
    let iy = fy.floor() as i32;
    let tx = fx - ix as f32;
    let ty = fy - iy as f32;
    let sx = tx * tx * (3.0 - 2.0 * tx);
    let sy = ty * ty * (3.0 - 2.0 * ty);
    let n00 = hash2_tile(ix, iy, freq, seed);
    let n10 = hash2_tile(ix + 1, iy, freq, seed);
    let n01 = hash2_tile(ix, iy + 1, freq, seed);
    let n11 = hash2_tile(ix + 1, iy + 1, freq, seed);
    let nx0 = n00 + (n10 - n00) * sx;
    let nx1 = n01 + (n11 - n01) * sx;
    nx0 + (nx1 - nx0) * sy
}

fn fbm_tile(u: f32, v: f32, base_freq: i32, octaves: u32, seed: u32) -> f32 {
    let mut sum = 0.0f32;
    let mut amp = 0.5f32;
    let mut norm = 0.0f32;
    let mut f = base_freq.max(1);
    for oct in 0..octaves {
        sum += amp * value_noise_tile(u, v, f, seed.wrapping_add(oct * 97));
        norm += amp;
        amp *= 0.5;
        f = f.saturating_mul(2);
    }
    if norm > 0.0 { sum / norm } else { 0.5 }
}

fn voronoi_pores_tile(u: f32, v: f32, cells: i32, seed: u32) -> f32 {
    let fx = u * cells as f32;
    let fy = v * cells as f32;
    let ix = fx.floor() as i32;
    let iy = fy.floor() as i32;
    let mut d1 = 4.0f32;
    for oy in -1..=1 {
        for ox in -1..=1 {
            let cx = ix + ox;
            let cy = iy + oy;
            let jx = 0.15 + 0.70 * hash2_tile(cx, cy, cells, seed);
            let jy = 0.15 + 0.70 * hash2_tile(cx, cy, cells, seed.wrapping_add(313));
            let dx = (cx as f32 + jx) - fx;
            let dy = (cy as f32 + jy) - fy;
            let d2 = dx * dx + dy * dy;
            if d2 < d1 {
                d1 = d2;
            }
        }
    }
    d1.sqrt().clamp(0.0, 1.0)
}

fn height_to_normal_map(height: &[f32], size: u32, strength: f32) -> TextureRgba {
    let w = size as usize;
    let mut out = TextureRgba::filled(size, size, [128, 128, 255, 255]);
    let at = |x: isize, y: isize| -> f32 {
        let wx = x.rem_euclid(w as isize) as usize;
        let wy = y.rem_euclid(w as isize) as usize;
        height[wy * w + wx]
    };
    for y in 0..w {
        let yi = y as isize;
        for x in 0..w {
            let xi = x as isize;
            let tl = at(xi - 1, yi - 1);
            let t = at(xi, yi - 1);
            let tr = at(xi + 1, yi - 1);
            let l = at(xi - 1, yi);
            let r = at(xi + 1, yi);
            let bl = at(xi - 1, yi + 1);
            let b = at(xi, yi + 1);
            let br = at(xi + 1, yi + 1);
            let dx = (tr + 2.0 * r + br - tl - 2.0 * l - bl) * strength;
            let dy = (bl + 2.0 * b + br - tl - 2.0 * t - tr) * strength;
            let mut nx = -dx;
            let mut ny = -dy;
            let mut nz = 1.0f32;
            let len = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-6);
            nx /= len;
            ny /= len;
            nz /= len;
            out.set(
                x as u32,
                y as u32,
                [nx * 0.5 + 0.5, ny * 0.5 + 0.5, nz * 0.5 + 0.5, 1.0],
            );
        }
    }
    out
}

pub fn synthesize_dermis_pbr_maps(base_rgb: [f32; 3], size: u32) -> CharacterPbrMaps {
    let s = size.clamp(64, 2048);
    let w = s as usize;
    let mut albedo = TextureRgba::filled(s, s, [200, 160, 140, 255]);
    let mut mr = TextureRgba::filled(s, s, [0, 115, 0, 255]);
    let mut height = vec![0.5f32; w * w];

    for y in 0..w {
        let v = (y as f32 + 0.5) / (w as f32);
        for x in 0..w {
            let u = (x as f32 + 0.5) / (w as f32);
            let macro_mel = fbm_tile(u, v, 4, 3, 17) - 0.5;
            let micro_hemo = fbm_tile(u, v, 12, 3, 53) - 0.5;
            let pore_d = voronoi_pores_tile(u, v, 44, 101);
            let pore_pit = (1.0 - (pore_d / 0.28).clamp(0.0, 1.0)).powi(2);
            let grain = fbm_tile(u, v, 32, 3, 211) - 0.5;
            let h_val = (0.5 + 0.22 * grain - 0.42 * pore_pit).clamp(0.0, 1.0);
            height[y * w + x] = h_val;

            let r = (base_rgb[0] * (1.0 + 0.08 * macro_mel + 0.06 * micro_hemo - 0.04 * pore_pit))
                .clamp(0.0, 1.0);
            let g = (base_rgb[1] * (1.0 + 0.06 * macro_mel - 0.07 * micro_hemo - 0.05 * pore_pit))
                .clamp(0.0, 1.0);
            let b = (base_rgb[2] * (1.0 + 0.05 * macro_mel - 0.08 * micro_hemo - 0.05 * pore_pit))
                .clamp(0.0, 1.0);
            albedo.set(x as u32, y as u32, [r, g, b, 1.0]);

            let rough = (0.42 + 0.09 * macro_mel + 0.14 * pore_pit - 0.05 * grain).clamp(0.26, 0.68);
            mr.set(x as u32, y as u32, [1.0, rough, 0.0, 1.0]);
        }
    }

    let normal = height_to_normal_map(&height, s, 0.85);
    CharacterPbrMaps {
        albedo,
        normal,
        metallic_roughness: mr,
    }
}

pub fn synthesize_iris_pbr_maps(iris_rgb: [f32; 3], size: u32) -> CharacterPbrMaps {
    let s = size.clamp(64, 2048);
    let w = s as usize;
    let mut albedo = TextureRgba::filled(s, s, [245, 243, 240, 255]);
    let mut mr = TextureRgba::filled(s, s, [255, 20, 0, 255]);
    let mut height = vec![0.5f32; w * w];

    for y in 0..w {
        let v = (y as f32 + 0.5) / (w as f32);
        let phi = v * std::f32::consts::PI;
        for x in 0..w {
            let u = (x as f32 + 0.5) / (w as f32);
            let theta = u * std::f32::consts::TAU;

            let (r, g, b, rough, h_val) = if phi <= 0.144 {
                (0.015, 0.015, 0.02, 0.03, 0.35)
            } else if phi <= 0.355 {
                let rad_t = ((phi - 0.144) / (0.355 - 0.144)).clamp(0.0, 1.0);
                let f1 = (theta * 28.0 + 1.5 * fbm_tile(u, v, 8, 2, 13)).sin();
                let f2 = (theta * 62.0 - 2.0 * fbm_tile(u, v, 16, 2, 41)).cos();
                let crypt = fbm_tile(u * 4.0, rad_t * 2.0, 8, 3, 73);
                let fiber = 0.55 + 0.25 * f1 + 0.18 * f2 + 0.22 * (crypt - 0.5);
                let collarette = (-0.5 * ((rad_t - 0.24) / 0.14).powi(2)).exp();
                let limbal = ((rad_t - 0.80) / 0.20).clamp(0.0, 1.0).powi(2);
                let warm_r = iris_rgb[0] * fiber + 0.20 * collarette;
                let warm_g = iris_rgb[1] * fiber + 0.13 * collarette;
                let warm_b = iris_rgb[2] * fiber + 0.02 * collarette;
                let darken = 1.0 - 0.72 * limbal;
                (
                    (warm_r * darken).clamp(0.02, 0.95),
                    (warm_g * darken).clamp(0.02, 0.95),
                    (warm_b * darken).clamp(0.02, 0.95),
                    0.05,
                    (0.5 + 0.35 * (fiber - 0.55)).clamp(0.0, 1.0),
                )
            } else if phi <= 0.392 {
                let t = ((phi - 0.355) / (0.392 - 0.355)).clamp(0.0, 1.0);
                let s_blend = t * t * (3.0 - 2.0 * t);
                let lr = iris_rgb[0] * 0.22 * (1.0 - s_blend) + 0.96 * s_blend;
                let lg = iris_rgb[1] * 0.24 * (1.0 - s_blend) + 0.95 * s_blend;
                let lb = iris_rgb[2] * 0.28 * (1.0 - s_blend) + 0.93 * s_blend;
                (lr, lg, lb, 0.07, 0.50)
            } else {
                let edge = ((phi - 0.392) / 1.5).clamp(0.0, 1.0);
                let vein = (fbm_tile(u, v, 14, 3, 199) - 0.62).max(0.0) * 1.4 * edge;
                (
                    (0.97 - 0.04 * edge + 0.03 * vein).clamp(0.0, 1.0),
                    (0.96 - 0.09 * edge - 0.16 * vein).clamp(0.0, 1.0),
                    (0.94 - 0.10 * edge - 0.18 * vein).clamp(0.0, 1.0),
                    0.09,
                    0.50,
                )
            };

            height[y * w + x] = h_val;
            albedo.set(x as u32, y as u32, [r, g, b, 1.0]);
            mr.set(x as u32, y as u32, [1.0, rough, 0.0, 1.0]);
        }
    }

    let normal = height_to_normal_map(&height, s, 0.55);
    CharacterPbrMaps {
        albedo,
        normal,
        metallic_roughness: mr,
    }
}

pub fn synthesize_fabric_pbr_maps(
    cloth_rgb: [f32; 3],
    weave_freq: f32,
    size: u32,
) -> CharacterPbrMaps {
    let s = size.clamp(64, 2048);
    let w = s as usize;
    let freq = weave_freq.clamp(16.0, 160.0);
    let mut albedo = TextureRgba::filled(s, s, [128, 128, 128, 255]);
    let mut mr = TextureRgba::filled(s, s, [255, 205, 0, 255]);
    let mut height = vec![0.5f32; w * w];

    for y in 0..w {
        let v = (y as f32 + 0.5) / (w as f32);
        for x in 0..w {
            let u = (x as f32 + 0.5) / (w as f32);
            let wx = (u * freq * std::f32::consts::TAU).sin();
            let wy = (v * freq * std::f32::consts::TAU).sin();
            let diag = ((u + v) * freq * 0.5 * std::f32::consts::TAU).sin();
            let thread = 0.5 + 0.25 * wx * wy + 0.18 * diag;
            let slub = fbm_tile(u, v, 10, 3, 307) - 0.5;
            let h_val = (thread + 0.12 * slub).clamp(0.0, 1.0);
            height[y * w + x] = h_val;

            let shade = 0.88 + 0.22 * h_val + 0.08 * slub;
            albedo.set(
                x as u32,
                y as u32,
                [
                    (cloth_rgb[0] * shade).clamp(0.0, 1.0),
                    (cloth_rgb[1] * shade).clamp(0.0, 1.0),
                    (cloth_rgb[2] * shade).clamp(0.0, 1.0),
                    1.0,
                ],
            );
            let rough = (0.86 - 0.14 * h_val + 0.06 * slub).clamp(0.55, 0.96);
            mr.set(x as u32, y as u32, [1.0, rough, 0.0, 1.0]);
        }
    }

    let normal = height_to_normal_map(&height, s, 1.35);
    CharacterPbrMaps {
        albedo,
        normal,
        metallic_roughness: mr,
    }
}

pub fn synthesize_fiber_strand_pbr_maps(fiber_rgb: [f32; 3], size: u32) -> CharacterPbrMaps {
    let s = size.clamp(64, 2048);
    let w = s as usize;
    let mut albedo = TextureRgba::filled(s, s, [40, 30, 24, 255]);
    let mut mr = TextureRgba::filled(s, s, [255, 84, 0, 255]);
    let mut height = vec![0.5f32; w * w];

    for y in 0..w {
        let v = (y as f32 + 0.5) / (w as f32);
        let root_tip = 0.72 + 0.36 * (v * 0.85).clamp(0.0, 1.0);
        for x in 0..w {
            let u = (x as f32 + 0.5) / (w as f32);
            let fine = value_noise_tile(u, v * 0.125, 96, 401);
            let med = value_noise_tile(u, v * 0.25, 32, 419);
            let streak = 0.55 * fine + 0.45 * med;
            let strand_wave = (u * 56.0 * std::f32::consts::TAU + med * 3.0).sin() * 0.5 + 0.5;
            let h_val = (0.55 * streak + 0.45 * strand_wave).clamp(0.0, 1.0);
            height[y * w + x] = h_val;

            let tone = (0.72 + 0.52 * streak) * root_tip;
            let warm = 1.0 + 0.12 * (med - 0.5);
            albedo.set(
                x as u32,
                y as u32,
                [
                    (fiber_rgb[0] * tone * warm).clamp(0.0, 1.0),
                    (fiber_rgb[1] * tone).clamp(0.0, 1.0),
                    (fiber_rgb[2] * tone / warm).clamp(0.0, 1.0),
                    1.0,
                ],
            );
            let rough = (0.36 - 0.14 * h_val + 0.08 * (1.0 - v)).clamp(0.16, 0.58);
            mr.set(x as u32, y as u32, [1.0, rough, 0.0, 1.0]);
        }
    }

    let normal = height_to_normal_map(&height, s, 1.25);
    CharacterPbrMaps {
        albedo,
        normal,
        metallic_roughness: mr,
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct FacialZonePbrParams {
    pub skin_rgb: [f32; 3],
    pub lip_rgb: [f32; 3],
    pub blush_strength: f32,
    pub pore_strength: f32,
    pub stubble_strength: f32,
}

impl Default for FacialZonePbrParams {
    fn default() -> Self {
        Self {
            skin_rgb: [0.78, 0.54, 0.42],
            lip_rgb: [0.68, 0.36, 0.34],
            blush_strength: 0.35,
            pore_strength: 1.0,
            stubble_strength: 0.0,
        }
    }
}

#[inline]
fn fz_gauss(d: f32, sigma: f32) -> f32 {
    let t = d / sigma.max(1e-5);
    (-0.5 * t * t).exp()
}

#[inline]
fn fz_smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn synthesize_facial_zone_pbr_maps(
    params: &FacialZonePbrParams,
    size: u32,
) -> CharacterPbrMaps {
    let s = size.clamp(128, 2048);
    let w = s as usize;
    let mut albedo = TextureRgba::filled(s, s, [200, 160, 140, 255]);
    let mut mr = TextureRgba::filled(s, s, [255, 118, 0, 255]);
    let mut height = vec![0.5f32; w * w];
    let blush = params.blush_strength.clamp(0.0, 1.5);
    let pore_s = params.pore_strength.clamp(0.0, 2.0);
    let stubble = params.stubble_strength.clamp(0.0, 1.0);

    for y in 0..w {
        let v = (y as f32 + 0.5) / (w as f32);
        for x in 0..w {
            let u = (x as f32 + 0.5) / (w as f32);
            let du = (u - 0.5).abs();

            let tu = (u * 3.0).fract();
            let tv = (v * 3.0).fract();
            let macro_mel = fbm_tile(tu, tv, 4, 3, 17) - 0.5;
            let micro_hemo = fbm_tile(tu, tv, 12, 3, 53) - 0.5;
            let grain = fbm_tile(tu, tv, 36, 3, 211) - 0.5;

            let nose_cheek_zone = fz_gauss(du - 0.04, 0.055) * fz_gauss(v - 0.49, 0.095);
            let pore_d = voronoi_pores_tile(tu, tv, 48, 101);
            let pore_pit = (1.0 - (pore_d / 0.27).clamp(0.0, 1.0)).powi(2)
                * (0.55 + 0.75 * nose_cheek_zone)
                * pore_s;

            let lip_width = 0.044;
            let lip_x_env = (1.0 - (du / lip_width).powi(2)).max(0.0).sqrt();
            let cupids_bow = 0.0040 * (du / 0.014).min(1.8).sin().max(-0.5) * fz_gauss(du, 0.024);
            let upper_edge = 0.356 + 0.015 * lip_x_env + cupids_bow;
            let lower_edge = 0.344 - 0.025 * lip_x_env;
            let in_lip_x = 1.0 - fz_smoothstep(lip_width * 0.78, lip_width * 1.14, du);
            let in_lip_v = fz_smoothstep(lower_edge - 0.009, lower_edge + 0.006, v)
                * (1.0 - fz_smoothstep(upper_edge - 0.005, upper_edge + 0.007, v));
            let lip_mask = (in_lip_x * in_lip_v).clamp(0.0, 1.0);
            let lip_seam = fz_gauss(v - (0.351 + 0.002 * (du / 0.04).min(1.0)), 0.0030) * in_lip_x;
            let lip_creases = ((u * 420.0 + macro_mel * 5.0).sin() * 0.5 + 0.5) * lip_mask;

            let cheek_w = fz_gauss(du - 0.105, 0.048) * fz_gauss(v - 0.51, 0.072);
            let nose_tip_w = fz_gauss(du, 0.024) * fz_gauss(v - 0.465, 0.036);
            let forehead_w = fz_gauss(du, 0.105) * fz_gauss(v - 0.75, 0.075);
            let nose_bridge_w = fz_gauss(du, 0.022) * fz_gauss(v - 0.53, 0.085);
            let chin_w = fz_gauss(du, 0.045) * fz_gauss(v - 0.255, 0.045);
            let t_zone = (forehead_w * 0.85 + nose_bridge_w + nose_tip_w + chin_w * 0.75).clamp(0.0, 1.0);

            let eye_socket_w = fz_gauss(du - 0.074, 0.034) * fz_gauss(v - 0.625, 0.028);
            let upper_crease_w = fz_gauss(du - 0.074, 0.026) * fz_gauss(v - 0.648, 0.0085);
            let under_eye_w = fz_gauss(du - 0.074, 0.030) * fz_gauss(v - 0.596, 0.014);
            let nostril_w = fz_gauss(du - 0.018, 0.010) * fz_gauss(v - 0.432, 0.010);
            let brow_bed_w = fz_gauss(du - 0.078, 0.038) * fz_gauss(v - 0.680, 0.013);
            let neck_shadow = (1.0 - fz_smoothstep(0.10, 0.22, v)) * (1.0 - fz_smoothstep(0.08, 0.20, du));

            let jaw_zone = fz_smoothstep(0.20, 0.30, v)
                * (1.0 - fz_smoothstep(0.37, 0.44, v))
                * (1.0 - fz_smoothstep(0.10, 0.16, du))
                * (1.0 - lip_mask);
            let beard_noise = if stubble > 0.01 && jaw_zone > 0.01 {
                let d_st = voronoi_pores_tile(tu, tv, 112, 313);
                ((1.0 - (d_st / 0.24).clamp(0.0, 1.0)).powi(2) * 0.5 + 0.5) * jaw_zone * stubble
            } else {
                0.0
            };

            let mut r = params.skin_rgb[0]
                * (1.0 + 0.065 * macro_mel + 0.055 * micro_hemo - 0.035 * pore_pit);
            let mut g = params.skin_rgb[1]
                * (1.0 + 0.050 * macro_mel - 0.055 * micro_hemo - 0.042 * pore_pit);
            let mut b = params.skin_rgb[2]
                * (1.0 + 0.040 * macro_mel - 0.062 * micro_hemo - 0.045 * pore_pit);

            let warm_zone = (cheek_w + 0.55 * nose_tip_w) * blush;
            r *= 1.0 + 0.085 * warm_zone;
            g *= 1.0 - 0.075 * warm_zone;
            b *= 1.0 - 0.085 * warm_zone;

            r *= 1.0 - 0.035 * under_eye_w;
            g *= 1.0 - 0.055 * under_eye_w;
            b *= 1.0 - 0.030 * under_eye_w;

            let ao = (0.14 * upper_crease_w
                + 0.07 * eye_socket_w
                + 0.22 * nostril_w
                + 0.09 * brow_bed_w
                + 0.12 * neck_shadow
                + 0.18 * lip_seam)
                .clamp(0.0, 0.42);
            r *= 1.0 - ao;
            g *= 1.0 - ao * 1.12;
            b *= 1.0 - ao * 1.16;

            if beard_noise > 0.001 {
                r *= 1.0 - 0.22 * beard_noise;
                g *= 1.0 - 0.24 * beard_noise;
                b *= 1.0 - 0.25 * beard_noise;
            }

            if lip_mask > 0.001 {
                let lip_var = 0.94 + 0.12 * lip_creases;
                let lr = params.lip_rgb[0] * lip_var * (1.0 - 0.22 * lip_seam);
                let lg = params.lip_rgb[1] * lip_var * (1.0 - 0.25 * lip_seam);
                let lb = params.lip_rgb[2] * lip_var * (1.0 - 0.25 * lip_seam);
                r = r * (1.0 - lip_mask) + lr * lip_mask;
                g = g * (1.0 - lip_mask) + lg * lip_mask;
                b = b * (1.0 - lip_mask) + lb * lip_mask;
            }

            albedo.set(
                x as u32,
                y as u32,
                [r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0), 1.0],
            );

            let base_rough = 0.48 - 0.13 * t_zone - 0.05 * eye_socket_w + 0.07 * macro_mel;
            let lip_rough = 0.27 + 0.05 * (1.0 - lip_creases);
            let rough = (base_rough * (1.0 - lip_mask)
                + lip_rough * lip_mask
                + 0.10 * pore_pit
                + 0.06 * beard_noise)
                .clamp(0.22, 0.68);
            mr.set(x as u32, y as u32, [1.0, rough, 0.0, 1.0]);

            let fh_lines = ((v * 155.0 + macro_mel * 2.5).sin() * 0.5 + 0.5) * forehead_w * 0.10;
            let h_val = (0.5
                + 0.18 * grain
                - 0.36 * pore_pit
                - 0.20 * lip_creases
                - 0.24 * lip_seam
                - 0.12 * upper_crease_w
                + fh_lines
                + 0.14 * beard_noise)
                .clamp(0.0, 1.0);
            height[y * w + x] = h_val;
        }
    }

    let normal = height_to_normal_map(&height, s, 0.90);
    CharacterPbrMaps {
        albedo,
        normal,
        metallic_roughness: mr,
    }
}

#[cfg(test)]
mod character_pbr_tests {
    use super::*;

    #[test]
    fn character_pbr_map_synthesizers_produce_valid_non_uniform_maps() {
        let dermis = synthesize_dermis_pbr_maps([0.75, 0.52, 0.40], 128);
        let iris = synthesize_iris_pbr_maps([0.16, 0.34, 0.52], 128);
        let fabric = synthesize_fabric_pbr_maps([0.55, 0.18, 0.22], 48.0, 128);
        let fiber = synthesize_fiber_strand_pbr_maps([0.16, 0.09, 0.06], 128);
        let face = synthesize_facial_zone_pbr_maps(&FacialZonePbrParams::default(), 128);

        for maps in [&dermis, &iris, &fabric, &fiber, &face] {
            assert_eq!(maps.albedo.width, 128);
            assert_eq!(maps.normal.width, 128);
            assert_eq!(maps.metallic_roughness.width, 128);
            let first = maps.albedo.get(0, 0);
            let varied = (0..128u32)
                .step_by(4)
                .any(|y| (0..128u32).step_by(4).any(|x| (maps.albedo.get(x, y)[0] - first[0]).abs() > 0.01));
            assert!(varied);
            let n_varied = (0..128u32)
                .step_by(4)
                .any(|y| (0..128u32).step_by(4).any(|x| (maps.normal.get(x, y)[0] - 0.5).abs() > 0.01));
            assert!(n_varied);
        }

        let lip_px = face.metallic_roughness.get(64, 45);
        let cheek_px = face.metallic_roughness.get(77, 65);
        assert!(
            lip_px[1] < cheek_px[1] - 0.05,
            "lips should be smoother than matte cheeks ({} vs {})",
            lip_px[1],
            cheek_px[1]
        );
    }
}
