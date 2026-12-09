//! Data-driven anchored facial surface adapter (`facial_surface.rs`).
//!
//! All colors, SDF features, and layout defaults live in `presets/anchored_visage.json`.
//! This module only translates caller parameters into `ParamValue` overrides for the generic kernel.

use crate::bake::{bake_material, BakeParams, BakedMaterialMaps};
use crate::evaluator::CompiledGraph;
use crate::image_buf::TextureRgba;
use crate::ir::{MaterialRef, ParamValue};
use crate::presets::PresetRegistry;
use crate::procedural::evaluate_swatch_bundle;
use geometry::core::enhanced::surface_signals::VertexSurfaceSignals;
use geometry::core::mesh::PolyMesh;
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

/// Optional caller overrides layered over `presets/anchored_visage.json` (no Rust defaults).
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

/// Compiles `presets/anchored_visage.json` with caller overrides.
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

/// Bakes `presets/anchored_visage.json` directly onto an unwrapped 3D `PolyMesh` via 3D anchored SDF frames.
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

/// Evaluates `presets/anchored_visage.json` over a flat unit swatch.
pub fn synthesize_facial_surface_rgba(params: &FacialSurfaceParams, size: u32) -> TextureRgba {
    let compiled = compile_anchored_visage(params).unwrap_or_else(|_| {
        compile_anchored_visage(&FacialSurfaceParams::default())
            .expect("default anchored_visage preset must compile")
    });
    evaluate_swatch_bundle(&compiled, size).albedo
}

/// Evaluates `presets/anchored_visage.json` and encodes PNG bytes.
pub fn synthesize_facial_surface_png(
    params: &FacialSurfaceParams,
    size: u32,
) -> Result<Vec<u8>, String> {
    synthesize_facial_surface_rgba(params, size).encode_png()
}
