//! Smart mask evaluation & multi-layer smart material compositing (`layers.rs`).
//!
//! Adapted from TextureCraft `crates/engine/src/{smart_masks.rs, materials.rs}`
//! (MIT OR Apache-2.0, Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors).
//! Pure CPU, deterministic, data-driven via `presets/smart_masks.json` and `presets/smart_materials.json`.

use crate::bake::{linear_to_srgb, BakedMaterialMaps};
use crate::blend::{blend1, blend3, mix3, rnm, BlendMode};
use crate::filters::{
    bevel_f32, blur_f32, histogram_scan_f32, sharpen_f32, slope_blur_f32, warp_f32, BevelMode,
    BevelSmooth, SlopeBlurMode, WarpMode,
};
use crate::generators::{
    box_blur_scalar_3pass, compute_dripping_field, compute_uv_border_distance, evaluate_generator,
    sample_projection, GeneratorKind, ProjectionKind, WearInputs, WearParams,
};
use crate::image_buf::{clamp_u8, DilationMap, TextureGray, TextureRgba};
use crate::maps::BakedMeshMaps;
use crate::micro_detail::{
    micro_curvature, micro_occlusion_factor, CurvatureSizes, MicroCurvatureType, BROAD_WEIGHTS,
};
use crate::noise3d::fbm_3d;
use crate::presets::PresetRegistry;
use geometry::core::mesh::PolyMesh;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, VecDeque};

/// Intermediate named mask/scalar field snapshots emitted by anchored layers and read via [`MaskEffectDef::AnchorRead`].
#[derive(Debug, Clone, Default)]
pub struct AnchorStageMap {
    pub stages: BTreeMap<String, Vec<f32>>,
}

impl AnchorStageMap {
    pub fn insert(&mut self, name: impl Into<String>, mask: Vec<f32>) {
        self.stages.insert(name.into(), mask);
    }

    pub fn get(&self, name: &str) -> Option<&[f32]> {
        self.stages.get(name).map(|v| v.as_slice())
    }
}

/// Cached accumulated stack state below a hot layer index (single-threaded WASM-safe LRU).
#[derive(Debug, Clone)]
pub struct BelowCacheEntry {
    pub base_color: Vec<[f32; 3]>,
    pub roughness: Vec<f32>,
    pub metallic: Vec<f32>,
    pub height_val: Vec<f32>,
    pub normal_acc: Vec<[f32; 3]>,
}

impl BelowCacheEntry {
    fn approx_bytes(&self) -> usize {
        self.base_color.len() * (12 + 4 + 4 + 4 + 12)
    }
}

/// Deterministic byte-budgeted LRU cache storing composited stack state below layers.
#[derive(Debug, Clone)]
pub struct BelowCache {
    max_bytes: usize,
    used_bytes: usize,
    order: VecDeque<u64>,
    entries: HashMap<u64, BelowCacheEntry>,
}

impl Default for BelowCache {
    fn default() -> Self {
        Self::new(32 * 1024 * 1024)
    }
}

impl BelowCache {
    pub fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes: max_bytes.max(1024),
            used_bytes: 0,
            order: VecDeque::new(),
            entries: HashMap::new(),
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[inline]
    pub fn byte_usage(&self) -> usize {
        self.used_bytes
    }

    pub fn clear(&mut self) {
        self.order.clear();
        self.entries.clear();
        self.used_bytes = 0;
    }

    pub fn get(&mut self, key: u64) -> Option<&BelowCacheEntry> {
        if self.entries.contains_key(&key) {
            self.order.retain(|&k| k != key);
            self.order.push_back(key);
            self.entries.get(&key)
        } else {
            None
        }
    }

    pub fn insert(&mut self, key: u64, entry: BelowCacheEntry) {
        let sz = entry.approx_bytes();
        if sz > self.max_bytes {
            return;
        }
        if let Some(old) = self.entries.remove(&key) {
            self.used_bytes = self.used_bytes.saturating_sub(old.approx_bytes());
            self.order.retain(|&k| k != key);
        }
        while self.used_bytes + sz > self.max_bytes {
            let Some(evict) = self.order.pop_front() else {
                break;
            };
            if let Some(old) = self.entries.remove(&evict) {
                self.used_bytes = self.used_bytes.saturating_sub(old.approx_bytes());
            }
        }
        self.used_bytes += sz;
        self.order.push_back(key);
        self.entries.insert(key, entry);
    }
}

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
    Sharpen {
        #[serde(default = "def_one")]
        amount: f32,
    },
    SlopeBlur {
        #[serde(default = "def_half")]
        intensity: f32,
        #[serde(default = "def_one")]
        quality: f32,
        #[serde(default)]
        mode: SlopeBlurMode,
    },
    Warp {
        #[serde(default = "def_half")]
        intensity: f32,
        #[serde(default)]
        angle_deg: f32,
        #[serde(default)]
        mode: WarpMode,
    },
    Bevel {
        #[serde(default = "def_blur_f")]
        distance: f32,
        #[serde(default)]
        bevel_mode: BevelMode,
        #[serde(default)]
        smooth: BevelSmooth,
    },
    HistogramScan {
        #[serde(default = "def_half")]
        position: f32,
        #[serde(default = "def_half")]
        contrast: f32,
    },
    MicroCurvature {
        #[serde(default)]
        kind: MicroCurvatureType,
        #[serde(default = "def_one")]
        height_intensity: f32,
        #[serde(default = "def_one")]
        curvature_intensity: f32,
    },
    MicroAo {
        #[serde(default = "def_half")]
        radius: f32,
        #[serde(default = "def_half")]
        depth: f32,
    },
    MultiScaleCurvature {
        #[serde(default = "def_broad_weights")]
        weights: Vec<f32>,
    },
    AnchorRead {
        name: String,
    },
}

fn def_one() -> f32 {
    1.0
}
fn def_blur_r() -> usize {
    2
}
fn def_blur_f() -> f32 {
    2.0
}
fn def_broad_weights() -> Vec<f32> {
    BROAD_WEIGHTS.to_vec()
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
pub fn evaluate_smart_mask(def: &SmartMaskDef, maps: &BakedMeshMaps, mesh: &PolyMesh) -> Vec<f32> {
    evaluate_smart_mask_with_anchors(def, maps, mesh, None, None)
}

/// Evaluates a [`SmartMaskDef`] with optional [`AnchorStageMap`] snapshots and prebuilt [`CurvatureSizes`].
pub fn evaluate_smart_mask_with_anchors(
    def: &SmartMaskDef,
    maps: &BakedMeshMaps,
    _mesh: &PolyMesh,
    anchors: Option<&AnchorStageMap>,
    curv_pyramid: Option<&CurvatureSizes>,
) -> Vec<f32> {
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
            MaskEffectDef::Sharpen { amount } => {
                let res = sharpen_f32(&mask, maps.width, maps.height, *amount);
                for i in 0..total {
                    mask[i] = if maps.covered[i] {
                        blend1(step.blend, mask[i], res[i]).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                }
            }
            MaskEffectDef::SlopeBlur {
                intensity,
                quality,
                mode,
            } => {
                let res = slope_blur_f32(&mask, &curv, maps.width, maps.height, *intensity, *quality, *mode);
                for i in 0..total {
                    mask[i] = if maps.covered[i] {
                        blend1(step.blend, mask[i], res[i]).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                }
            }
            MaskEffectDef::Warp {
                intensity,
                angle_deg,
                mode,
            } => {
                let res = warp_f32(&mask, &curv, maps.width, maps.height, *intensity, *angle_deg, *mode);
                for i in 0..total {
                    mask[i] = if maps.covered[i] {
                        blend1(step.blend, mask[i], res[i]).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                }
            }
            MaskEffectDef::Bevel {
                distance,
                bevel_mode,
                smooth,
            } => {
                let res = bevel_f32(&mask, maps.width, maps.height, *distance, *bevel_mode, *smooth);
                for i in 0..total {
                    mask[i] = if maps.covered[i] {
                        blend1(step.blend, mask[i], res[i]).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                }
            }
            MaskEffectDef::HistogramScan { position, contrast } => {
                let res = histogram_scan_f32(&mask, *position, *contrast);
                for i in 0..total {
                    mask[i] = if maps.covered[i] {
                        blend1(step.blend, mask[i], res[i]).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                }
            }
            MaskEffectDef::MicroCurvature {
                kind,
                height_intensity,
                curvature_intensity,
            } => {
                let ht: Option<Vec<f32>> = maps
                    .height_map
                    .as_ref()
                    .filter(|g| g.pixels.len() >= total)
                    .map(|g| g.pixels[..total].iter().map(|&v| v as f32 / 255.0).collect());
                let mc = micro_curvature(
                    ht.as_deref(),
                    None,
                    maps.width,
                    maps.height,
                    *kind,
                    *height_intensity,
                    *curvature_intensity,
                );
                for i in 0..total {
                    let val = (0.5 + mc[i]).clamp(0.0, 1.0);
                    mask[i] = if maps.covered[i] {
                        blend1(step.blend, mask[i], val).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                }
            }
            MaskEffectDef::MicroAo { radius, depth } => {
                let ht: Vec<f32> = maps
                    .height_map
                    .as_ref()
                    .filter(|g| g.pixels.len() >= total)
                    .map(|g| g.pixels[..total].iter().map(|&v| v as f32 / 255.0).collect())
                    .unwrap_or_else(|| mask.clone());
                let occ = micro_occlusion_factor(&ht, maps.width, maps.height, *radius, *depth);
                for i in 0..total {
                    mask[i] = if maps.covered[i] {
                        blend1(step.blend, mask[i], occ[i]).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                }
            }
            MaskEffectDef::MultiScaleCurvature { weights } => {
                let owned_pyr;
                let pyr = match curv_pyramid {
                    Some(p) => p,
                    None => {
                        owned_pyr = CurvatureSizes::build(&curv, &maps.covered, maps.width, maps.height);
                        &owned_pyr
                    }
                };
                for y in 0..h {
                    for x in 0..w {
                        let i = y * w + x;
                        let val = pyr.sample_weighted(x as f32, y as f32, weights);
                        mask[i] = if maps.covered[i] {
                            blend1(step.blend, mask[i], val).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                    }
                }
            }
            MaskEffectDef::AnchorRead { name } => {
                if let Some(stage) = anchors.and_then(|a| a.get(name)) {
                    for i in 0..total {
                        let v = stage.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                        mask[i] = if maps.covered[i] {
                            blend1(step.blend, mask[i], v).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                    }
                }
            }
        }
    }
    let _ = blur_f32;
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
    bake_smart_material_with_cache(def, registry, mesh, maps, None, None)
}

fn hash_layer_signature(layer: &SmartMaterialLayer, prev_hash: u64, w: usize, h: usize) -> u64 {
    let mut hash = prev_hash ^ ((w as u64) << 32) ^ (h as u64);
    let mix_u32 = |acc: &mut u64, v: u32| {
        *acc = acc.wrapping_mul(0x517c_c1b7_2722_0a95) ^ (v as u64);
    };
    for &b in layer.name.as_bytes() {
        mix_u32(&mut hash, b as u32);
    }
    for &c in &layer.base_color {
        mix_u32(&mut hash, c.to_bits());
    }
    mix_u32(&mut hash, layer.roughness.to_bits());
    mix_u32(&mut hash, layer.metallic.to_bits());
    mix_u32(&mut hash, layer.height.to_bits());
    mix_u32(&mut hash, layer.height_scale.to_bits());
    mix_u32(&mut hash, layer.opacity.to_bits());
    hash
}

/// Evaluates and composites all layers of `def` with optional [`BelowCache`] reuse and [`AnchorStageMap`] snapshots.
pub fn bake_smart_material_with_cache(
    def: &SmartMaterialDef,
    registry: &PresetRegistry,
    mesh: &PolyMesh,
    maps: &BakedMeshMaps,
    mut cache: Option<&mut BelowCache>,
    anchors: Option<&mut AnchorStageMap>,
) -> Result<BakedMaterialMaps, String> {
    if def.layers.is_empty() {
        return Err(format!(
            "[CHECK] bake_smart_material: material '{}' has no layers",
            def.id
        ));
    }
    let w = maps.width as usize;
    let h = maps.height as usize;
    let total = w * h;
    if w == 0 || h == 0 || maps.covered.len() < total {
        return Err("[CHECK] bake_smart_material: invalid map dimensions or coverage mask".into());
    }
    let corner_tangents = geometry::core::uv_gbuffer::compute_corner_tangents(mesh)?;

    let mut base_color = vec![[0.5f32; 3]; total];
    let mut roughness = vec![0.5f32; total];
    let mut metallic = vec![0.0f32; total];
    let mut height_val = vec![0.5f32; total];
    let mut normal_acc = vec![[0.5f32, 0.5, 1.0]; total];

    let mut mask_cache = std::collections::BTreeMap::<String, Vec<f32>>::new();
    let mut local_anchors = AnchorStageMap::default();
    let has_anchor_reads = def.layers.iter().any(|l| {
        l.inline_mask.as_ref().is_some_and(|m| {
            m.effects
                .iter()
                .any(|s| matches!(s.effect, MaskEffectDef::AnchorRead { .. }))
        })
    });
    let mut stack_hash = 0xcbf2_9ce4_8422_2325u64;

    for (li, layer) in def.layers.iter().enumerate() {
        stack_hash = hash_layer_signature(layer, stack_hash ^ (li as u64), w, h);
        let cache_eligible = !has_anchor_reads && layer.mask_id.is_none() && layer.inline_mask.is_none();
        if cache_eligible {
            if let Some(ref mut c) = cache {
                if let Some(hit) = c.get(stack_hash) {
                    base_color = hit.base_color.clone();
                    roughness = hit.roughness.clone();
                    metallic = hit.metallic.clone();
                    height_val = hit.height_val.clone();
                    normal_acc = hit.normal_acc.clone();
                    continue;
                }
            }
        }
        let layer_mask: Option<Vec<f32>> = if let Some(ref inline) = layer.inline_mask {
            let mut m = evaluate_smart_mask_with_anchors(
                inline,
                maps,
                mesh,
                Some(&local_anchors),
                None,
            );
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
                        "[CHECK] bake_smart_material: unknown smart mask '{}'",
                        mask_id
                    )
                })?;
                let eval = evaluate_smart_mask_with_anchors(
                    mdef,
                    maps,
                    mesh,
                    Some(&local_anchors),
                    None,
                );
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

        if let Some(ref m_snap) = layer_mask {
            local_anchors.insert(layer.name.clone(), m_snap.clone());
        } else {
            local_anchors.insert(layer.name.clone(), vec![layer.opacity.clamp(0.0, 1.0); total]);
        }
        if let Some(ref mut c) = cache {
            if !has_anchor_reads {
                c.insert(
                    stack_hash,
                    BelowCacheEntry {
                        base_color: base_color.clone(),
                        roughness: roughness.clone(),
                        metallic: metallic.clone(),
                        height_val: height_val.clone(),
                        normal_acc: normal_acc.clone(),
                    },
                );
            }
        }
    }
    if let Some(out_anchors) = anchors {
        for (k, v) in local_anchors.stages {
            out_anchors.insert(k, v);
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
        surface_lobes: None,
    })
}
