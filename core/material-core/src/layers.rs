//! Smart mask evaluation & multi-layer smart material compositing (`layers.rs`).
//!
//! Adapted from TextureCraft `crates/engine/src/{smart_masks.rs, materials.rs}`
//! (MIT OR Apache-2.0, Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors).
//! Pure CPU, deterministic, data-driven via `presets/smart_masks.json` and `presets/smart_materials.json`.

use crate::bake::{linear_to_srgb, BakedMaterialMaps};
use crate::blend::{blend1, blend3, mix3, rnm, BlendMode};
use crate::generators::{
    box_blur_scalar_3pass, compute_dripping_field, compute_uv_border_distance, evaluate_generator,
    sample_projection, GeneratorKind, ProjectionKind, WearInputs, WearParams,
};
use crate::image_buf::{clamp_u8, DilationMap, TextureGray, TextureRgba};
use crate::maps::BakedMeshMaps;
use crate::noise3d::fbm_3d;
use crate::presets::PresetRegistry;
use forma_core::mesh::PolyMesh;
use serde::{Deserialize, Serialize};

/// Single effect step inside a [`SmartMaskDef`] stack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "effect", rename_all = "snake_case")]
pub enum MaskEffectDef {
    Generator {
        kind: GeneratorKind,
        #[serde(default)]
        params: WearParams,
    },
    Levels {
        in_low: f32,
        in_high: f32,
        #[serde(default = "def_one")]
        gamma: f32,
        #[serde(default)]
        out_low: f32,
        #[serde(default = "def_one")]
        out_high: f32,
    },
    Blur {
        #[serde(default = "def_blur_r")]
        radius: usize,
    },
    Invert,
    Contrast {
        #[serde(default = "def_one")]
        amount: f32,
    },
    Clamp {
        #[serde(default)]
        min: f32,
        #[serde(default = "def_one")]
        max: f32,
    },
    Noise {
        #[serde(default = "def_noise_s")]
        scale: f32,
        #[serde(default = "def_seed")]
        seed: u32,
        #[serde(default = "def_one")]
        contrast: f32,
        #[serde(default)]
        projection: ProjectionKind,
    },
}

fn def_one() -> f32 {
    1.0
}
fn def_blur_r() -> usize {
    2
}
fn def_noise_s() -> f32 {
    4.0
}
fn def_seed() -> u32 {
    9
}

/// Ordered effect step plus blend mode inside a [`SmartMaskDef`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaskStepDef {
    #[serde(flatten)]
    pub effect: MaskEffectDef,
    #[serde(default)]
    pub blend: BlendMode,
}

/// Declarative procedural smart mask definition (evaluated bottom-to-top).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartMaskDef {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub background_white: bool,
    pub effects: Vec<MaskStepDef>,
}

/// Single fill layer inside a multi-layer [`SmartMaterialDef`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartMaterialLayer {
    pub name: String,
    pub base_color: [f32; 3],
    #[serde(default)]
    pub base_color_hi: Option<[f32; 3]>,
    #[serde(default = "def_rough")]
    pub roughness: f32,
    #[serde(default)]
    pub roughness_hi: Option<f32>,
    #[serde(default)]
    pub metallic: f32,
    #[serde(default = "def_half")]
    pub height: f32,
    #[serde(default)]
    pub height_scale: f32,
    #[serde(default = "def_noise_s")]
    pub noise_scale: f32,
    #[serde(default = "def_seed")]
    pub noise_seed: u32,
    #[serde(default = "def_one")]
    pub opacity: f32,
    #[serde(default)]
    pub blend: BlendMode,
    #[serde(default = "def_norm_detail")]
    pub normal_blend: BlendMode,
    #[serde(default)]
    pub mask_id: Option<String>,
    #[serde(default)]
    pub mask_invert: bool,
    #[serde(default)]
    pub inline_mask: Option<SmartMaskDef>,
}

fn def_rough() -> f32 {
    0.5
}
fn def_half() -> f32 {
    0.5
}
fn def_norm_detail() -> BlendMode {
    BlendMode::NormalMapDetail
}

/// Complete multi-layer smart material stack loaded from JSON presets or custom inputs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartMaterialDef {
    pub id: String,
    pub label: String,
    pub category: String,
    pub layers: Vec<SmartMaterialLayer>,
}

/// Evaluates a [`SmartMaskDef`] across all texels of `maps` (`0.0..1.0` scalar mask).
pub fn evaluate_smart_mask(def: &SmartMaskDef, maps: &BakedMeshMaps, _mesh: &PolyMesh) -> Vec<f32> {
    let w = maps.width as usize;
    let h = maps.height as usize;
    let total = w * h;
    if total == 0 || maps.covered.len() < total {
        return Vec::new();
    }

    let curv: Vec<f32> = maps
        .curvature
        .as_ref()
        .map(|g| g.pixels.iter().map(|&v| v as f32 / 255.0).collect())
        .unwrap_or_else(|| vec![0.5; total]);
    let mut blurred_curv = curv.clone();
    box_blur_scalar_3pass(&mut blurred_curv, w, h, (w / 64).max(1));

    let ao: Vec<f32> = maps
        .ao
        .as_ref()
        .map(|g| g.pixels.iter().map(|&v| v as f32 / 255.0).collect())
        .unwrap_or_else(|| vec![1.0; total]);
    let thick: Vec<f32> = maps
        .thickness
        .as_ref()
        .map(|g| g.pixels.iter().map(|&v| v as f32 / 255.0).collect())
        .unwrap_or_else(|| vec![1.0; total]);

    let need_border = def.effects.iter().any(|s| {
        matches!(
            s.effect,
            MaskEffectDef::Generator {
                kind: GeneratorKind::UvBorderDistance,
                ..
            }
        )
    });
    let border_dist = if need_border {
        compute_uv_border_distance(&maps.covered, maps.width, maps.height, 0.25)
    } else {
        vec![0.0; total]
    };
    let need_drip = def.effects.iter().any(|s| {
        matches!(
            s.effect,
            MaskEffectDef::Generator {
                kind: GeneratorKind::Drip | GeneratorKind::Streaks,
                ..
            }
        )
    });
    let drip = if need_drip {
        compute_dripping_field(&ao, &maps.covered, w, h, 0.2)
    } else {
        vec![0.0; total]
    };

    let init_val = if def.background_white { 1.0f32 } else { 0.0f32 };
    let mut mask = vec![init_val; total];

    for step in &def.effects {
        match &step.effect {
            MaskEffectDef::Invert => {
                for (i, m) in mask.iter_mut().enumerate() {
                    let v = 1.0 - *m;
                    *m = blend1(step.blend, *m, v).clamp(0.0, 1.0);
                    if !maps.covered[i] {
                        *m = 0.0;
                    }
                }
            }
            MaskEffectDef::Blur { radius } => {
                let mut blurred = mask.clone();
                box_blur_scalar_3pass(&mut blurred, w, h, *radius);
                for i in 0..total {
                    mask[i] = if maps.covered[i] {
                        blend1(step.blend, mask[i], blurred[i]).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                }
            }
            MaskEffectDef::Levels {
                in_low,
                in_high,
                gamma,
                out_low,
                out_high,
            } => {
                let denom = (*in_high - *in_low).max(1e-5);
                let g = gamma.max(0.05);
                for (i, m) in mask.iter_mut().enumerate() {
                    let t = ((*m - *in_low) / denom).clamp(0.0, 1.0).powf(g);
                    let v = (*out_low + (*out_high - *out_low) * t).clamp(0.0, 1.0);
                    *m = blend1(step.blend, *m, v).clamp(0.0, 1.0);
                    if !maps.covered[i] {
                        *m = 0.0;
                    }
                }
            }
            MaskEffectDef::Contrast { amount } => {
                let slope = 1.0 + amount.clamp(-0.9, 8.0);
                for (i, m) in mask.iter_mut().enumerate() {
                    let v = ((*m - 0.5) * slope + 0.5).clamp(0.0, 1.0);
                    *m = blend1(step.blend, *m, v).clamp(0.0, 1.0);
                    if !maps.covered[i] {
                        *m = 0.0;
                    }
                }
            }
            MaskEffectDef::Clamp { min, max } => {
                for (i, m) in mask.iter_mut().enumerate() {
                    let v = m.clamp(*min, *max);
                    *m = blend1(step.blend, *m, v).clamp(0.0, 1.0);
                    if !maps.covered[i] {
                        *m = 0.0;
                    }
                }
            }
            MaskEffectDef::Generator { kind, params } => {
                for i in 0..total {
                    if !maps.covered[i] {
                        mask[i] = 0.0;
                        continue;
                    }
                    let (pos, wn) = pos_and_wn_at(maps, i);
                    let u = ((i % w) as f32 + 0.5) / maps.width as f32;
                    let v = ((i / w) as f32 + 0.5) / maps.height as f32;
                    let inputs = WearInputs {
                        curvature: curv[i],
                        blurred_curvature: blurred_curv[i],
                        ao: ao[i],
                        thickness: thick[i],
                        position: pos,
                        world_normal: wn,
                        uv: [u, v],
                        uv_border_dist: border_dist[i],
                        drip_field: drip[i],
                    };
                    let val = evaluate_generator(*kind, params, &inputs);
                    mask[i] = blend1(step.blend, mask[i], val).clamp(0.0, 1.0);
                }
            }
            MaskEffectDef::Noise {
                scale,
                seed,
                contrast,
                projection,
            } => {
                for i in 0..total {
                    if !maps.covered[i] {
                        mask[i] = 0.0;
                        continue;
                    }
                    let (pos, wn) = pos_and_wn_at(maps, i);
                    let u = ((i % w) as f32 + 0.5) / maps.width as f32;
                    let v = ((i / w) as f32 + 0.5) / maps.height as f32;
                    let n = sample_projection(*projection, pos, wn, [u, v], *scale, 4.0, |p| {
                        fbm_3d(1, p[0], p[1], p[2], 4, *seed)
                    });
                    let c = ((n - 0.5) * contrast.max(0.1) + 0.5).clamp(0.0, 1.0);
                    mask[i] = blend1(step.blend, mask[i], c).clamp(0.0, 1.0);
                }
            }
        }
    }
    mask
}

#[inline]
fn pos_and_wn_at(maps: &BakedMeshMaps, i: usize) -> ([f32; 3], [f32; 3]) {
    let pos = if let Some(ref p) = maps.position {
        let b = i * 4;
        [
            p.pixels[b] as f32 / 255.0,
            p.pixels[b + 1] as f32 / 255.0,
            p.pixels[b + 2] as f32 / 255.0,
        ]
    } else {
        [0.5, 0.5, 0.5]
    };
    let wn = if let Some(ref n) = maps.world_normal {
        let b = i * 4;
        [
            (n.pixels[b] as f32 / 255.0) * 2.0 - 1.0,
            (n.pixels[b + 1] as f32 / 255.0) * 2.0 - 1.0,
            (n.pixels[b + 2] as f32 / 255.0) * 2.0 - 1.0,
        ]
    } else {
        [0.0, 0.0, 1.0]
    };
    (pos, wn)
}

/// Evaluates and composites all layers of `def` onto `maps`, returning a complete [`BakedMaterialMaps`]
/// ready for glTF/renderer consumption.
pub fn bake_smart_material(
    def: &SmartMaterialDef,
    registry: &PresetRegistry,
    mesh: &PolyMesh,
    maps: &BakedMeshMaps,
) -> Result<BakedMaterialMaps, String> {
    if def.layers.is_empty() {
        return Err(format!(
            "[PERIKSA] bake_smart_material: material '{}' has no layers",
            def.id
        ));
    }
    let w = maps.width as usize;
    let h = maps.height as usize;
    let total = w * h;
    if w == 0 || h == 0 || maps.covered.len() < total {
        return Err("[PERIKSA] bake_smart_material: invalid map dimensions or coverage mask".into());
    }
    let h = maps.height as usize;
    let total = w * h;
    let corner_tangents = forma_core::enhanced::uv_gbuffer::compute_corner_tangents(mesh)?;

    let mut base_color = vec![[0.5f32; 3]; total];
    let mut roughness = vec![0.5f32; total];
    let mut metallic = vec![0.0f32; total];
    let mut height_val = vec![0.5f32; total];
    let mut normal_acc = vec![[0.5f32, 0.5, 1.0]; total];

    let mut mask_cache = std::collections::BTreeMap::<String, Vec<f32>>::new();

    for layer in &def.layers {
        let layer_mask: Option<Vec<f32>> = if let Some(ref inline) = layer.inline_mask {
            let mut m = evaluate_smart_mask(inline, maps, mesh);
            if layer.mask_invert {
                for v in &mut m {
                    *v = 1.0 - *v;
                }
            }
            Some(m)
        } else if let Some(ref mask_id) = layer.mask_id {
            let cached = if let Some(c) = mask_cache.get(mask_id) {
                c.clone()
            } else {
                let mdef = registry.get_smart_mask(mask_id).ok_or_else(|| {
                    format!(
                        "[PERIKSA] bake_smart_material: unknown smart mask '{}'",
                        mask_id
                    )
                })?;
                let eval = evaluate_smart_mask(mdef, maps, mesh);
                mask_cache.insert(mask_id.clone(), eval.clone());
                eval
            };
            Some(if layer.mask_invert {
                cached.into_iter().map(|v| 1.0 - v).collect()
            } else {
                cached
            })
        } else {
            None
        };

        let mut layer_h = vec![layer.height; total];
        for i in 0..total {
            let (pos, _) = pos_and_wn_at(maps, i);
            let n = if layer.base_color_hi.is_some()
                || layer.roughness_hi.is_some()
                || layer.height_scale.abs() > 1e-5
            {
                fbm_3d(
                    1,
                    pos[0] * layer.noise_scale,
                    pos[1] * layer.noise_scale,
                    pos[2] * layer.noise_scale,
                    3,
                    layer.noise_seed,
                )
            } else {
                0.5
            };
            let lc = match layer.base_color_hi {
                Some(hi) => [
                    layer.base_color[0] + (hi[0] - layer.base_color[0]) * n,
                    layer.base_color[1] + (hi[1] - layer.base_color[1]) * n,
                    layer.base_color[2] + (hi[2] - layer.base_color[2]) * n,
                ],
                None => layer.base_color,
            };
            let lr = match layer.roughness_hi {
                Some(hi) => (layer.roughness + (hi - layer.roughness) * n).clamp(0.04, 1.0),
                None => layer.roughness.clamp(0.04, 1.0),
            };
            let lh = (layer.height + (n - 0.5) * layer.height_scale).clamp(0.0, 1.0);
            layer_h[i] = lh;

            let m = layer_mask.as_ref().map_or(1.0, |v| v[i]);
            let weight = (layer.opacity * m).clamp(0.0, 1.0);
            if weight <= 1e-5 {
                continue;
            }
            let b_col = blend3(layer.blend, base_color[i], lc);
            base_color[i] = mix3(base_color[i], b_col, weight).map(|v| v.clamp(0.0, 1.0));
            let b_r = blend1(layer.blend, roughness[i], lr).clamp(0.04, 1.0);
            roughness[i] = roughness[i] + (b_r - roughness[i]) * weight;
            let b_m = blend1(layer.blend, metallic[i], layer.metallic).clamp(0.0, 1.0);
            metallic[i] = metallic[i] + (b_m - metallic[i]) * weight;
            height_val[i] = height_val[i] + (lh - height_val[i]) * weight;
        }

        if layer.height_scale.abs() > 1e-5 {
            for y in 0..h {
                for x in 0..w {
                    let i = y * w + x;
                    if !maps.covered[i] {
                        continue;
                    }
                    let m = layer_mask.as_ref().map_or(1.0, |v| v[i]);
                    let weight = (layer.opacity * m).clamp(0.0, 1.0);
                    if weight <= 1e-5 {
                        continue;
                    }
                    let sample_h = |nx: usize, ny: usize| -> f32 {
                        let ni = ny * w + nx;
                        if maps.covered[ni] {
                            layer_h[ni]
                        } else {
                            layer_h[i]
                        }
                    };
                    let xp = sample_h((x + 1).min(w - 1), y);
                    let xm = sample_h(x.saturating_sub(1), y);
                    let yp = sample_h(x, (y + 1).min(h - 1));
                    let ym = sample_h(x, y.saturating_sub(1));
                    let dx = (xp - xm) * 4.0;
                    let dy = (yp - ym) * 4.0;
                    let len = (dx * dx + dy * dy + 1.0).sqrt();
                    let detail = [
                        (-dx / len) * 0.5 + 0.5,
                        (-dy / len) * 0.5 + 0.5,
                        (1.0 / len) * 0.5 + 0.5,
                    ];
                    let combined = match layer.normal_blend {
                        BlendMode::NormalMapDetail => rnm(normal_acc[i], detail),
                        other => blend3(other, normal_acc[i], detail),
                    };
                    let mixed = mix3(normal_acc[i], combined, weight);
                    let nx = mixed[0] * 2.0 - 1.0;
                    let ny = mixed[1] * 2.0 - 1.0;
                    let nz = mixed[2] * 2.0 - 1.0;
                    let nl = (nx * nx + ny * ny + nz * nz).sqrt();
                    normal_acc[i] = if nl > 1e-4 {
                        [nx / nl * 0.5 + 0.5, ny / nl * 0.5 + 0.5, nz / nl * 0.5 + 0.5]
                    } else {
                        [0.5, 0.5, 1.0]
                    };
                }
            }
        }
    }

    let mut albedo = TextureRgba::filled(maps.width, maps.height, [0, 0, 0, 0]);
    let mut normal = TextureRgba::filled(maps.width, maps.height, [128, 128, 255, 0]);
    let mut orm = TextureRgba::filled(maps.width, maps.height, [255, 180, 0, 0]);
    let mut height_map = TextureGray::filled(maps.width, maps.height, 128);
    let mut ao_map = TextureGray::filled(maps.width, maps.height, 255);
    let opacity_map = maps
        .opacity
        .clone()
        .unwrap_or_else(|| TextureGray::filled(maps.width, maps.height, 255));

    for i in 0..total {
        let ao_v = maps
            .ao
            .as_ref()
            .and_then(|g| g.pixels.get(i))
            .copied()
            .unwrap_or(255);
        ao_map.pixels[i] = ao_v;
        height_map.pixels[i] = clamp_u8(height_val[i]);

        if maps.covered[i] {
            let x = (i % w) as u32;
            let y = (i / w) as u32;
            albedo.set(
                x,
                y,
                [
                    linear_to_srgb(base_color[i][0]),
                    linear_to_srgb(base_color[i][1]),
                    linear_to_srgb(base_color[i][2]),
                    1.0,
                ],
            );
            let base_n = if let Some(ref mn) = maps.normal {
                let p = mn.get(x, y);
                rnm([p[0], p[1], p[2]], normal_acc[i])
            } else {
                normal_acc[i]
            };
            let bnx = base_n[0] * 2.0 - 1.0;
            let bny = base_n[1] * 2.0 - 1.0;
            let bnz = base_n[2] * 2.0 - 1.0;
            let bnl = (bnx * bnx + bny * bny + bnz * bnz).sqrt();
            let norm_n = if bnl > 1e-4 {
                [bnx / bnl * 0.5 + 0.5, bny / bnl * 0.5 + 0.5, bnz / bnl * 0.5 + 0.5]
            } else {
                [0.5, 0.5, 1.0]
            };
            normal.set(x, y, [norm_n[0], norm_n[1], norm_n[2], 1.0]);
            let o_i = i * 4;
            orm.pixels[o_i] = ao_v;
            orm.pixels[o_i + 1] = clamp_u8(roughness[i]);
            orm.pixels[o_i + 2] = clamp_u8(metallic[i]);
            orm.pixels[o_i + 3] = 255;
        }
    }

    let dmap = DilationMap::new(&maps.covered, maps.width, maps.height, Some(8));
    dmap.apply_rgba_rgb_only(&mut albedo.pixels);
    dmap.apply_rgba_rgb_only(&mut normal.pixels);
    dmap.apply_rgba_rgb_only(&mut orm.pixels);
    dmap.apply(&mut height_map.pixels, 1);

    for i in 0..total {
        albedo.pixels[i * 4 + 3] = opacity_map.pixels.get(i).copied().unwrap_or(255);
        normal.pixels[i * 4 + 3] = 255;
        orm.pixels[i * 4 + 3] = 255;
    }

    Ok(BakedMaterialMaps {
        albedo,
        normal,
        orm,
        emissive: None,
        height_map: Some(height_map),
        ao_map: Some(ao_map),
        opacity_map: Some(opacity_map),
        thickness_map: maps.thickness.clone(),
        bent_normal: maps.bent_normal.clone(),
        position_map: maps.position.clone(),
        id_map: maps.id.clone(),
        width: maps.width,
        height: maps.height,
        target_texels_per_meter: 512.0,
        corner_tangents,
    })
}
