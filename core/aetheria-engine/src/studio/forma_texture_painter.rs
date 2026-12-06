//! Temporary studio adapter routing character surface synthesis via `core/material-core` JSON presets
//! until M4 replaces substring matching with explicit `material-lang` bindings.

use crate::studio::character_style::{classify_material_class, MaterialClass};
use material_core::{
    evaluate_swatch_bundle, synthesize_facial_surface_png, FacialSurfaceParams, ParamValue,
    PresetRegistry,
};
use std::collections::BTreeMap;

/// Synthesizes a stylized PNG texture tailored to `part_name` and its base PBR color via `material-core`,
/// or returns `None` for small crisp emissive/solid accents.
pub fn paint_procedural_part_texture_png(
    part_name: &str,
    base_rgba: [f32; 4],
    metallic: f32,
    emissive: [f32; 3],
) -> Option<Vec<u8>> {
    let lower = part_name.to_ascii_lowercase();
    let base_rgb = [base_rgba[0], base_rgba[1], base_rgba[2]];

    if lower == "head" || lower == "face" || lower == "anime_head" {
        let params = FacialSurfaceParams {
            skin_rgb: base_rgb,
            ..FacialSurfaceParams::default()
        };
        return synthesize_facial_surface_png(&params, 512).ok();
    }

    let (preset_name, size) = match classify_material_class(part_name, metallic, emissive) {
        MaterialClass::Hair => ("anisotropic_fiber", 192),
        MaterialClass::Cloth => {
            if lower.contains("skirt") || lower.contains("sleeve") {
                ("woven_bordered", 192)
            } else if lower.contains("cloak") || lower.contains("cape") || lower.contains("hood") {
                ("draped_weave", 192)
            } else {
                ("woven_plain", 192)
            }
        }
        MaterialClass::Leather => {
            if lower.contains("staff") || lower.contains("wood") || lower.contains("wand") {
                ("ringed_grain", 192)
            } else {
                ("pebbled_hide", 192)
            }
        }
        MaterialClass::Skin => ("matte_subsurface", 128),
        MaterialClass::Metal | MaterialClass::Solid => return None,
    };

    let reg = PresetRegistry::builtin();
    let mut overrides = BTreeMap::new();
    overrides.insert("base_color".to_string(), ParamValue::Vec3(base_rgb));
    let compiled = reg.compile_preset(preset_name, &overrides).ok()?;
    let bundle = evaluate_swatch_bundle(&compiled, size);
    bundle.albedo.encode_png().ok()
}
