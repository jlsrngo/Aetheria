//! Studio material surface synthesis adapter:
//! - Material IR path (`material-lang` + `material-core` 3D baker via `MaterialSystem`)
//! - Compatibility fallback path for scenarios without Material IR (B6)

#[allow(deprecated)]
use crate::studio::character_style::{classify_material_class, MaterialClass};
use forma_core::enhanced::surface_signals::{compute_surface_signals, SurfaceSignalBudget};
use forma_core::math::Vec3;
use forma_core::mesh::PolyMesh;
use material_core::{
    bake_material, evaluate_swatch_bundle, synthesize_facial_surface_png, BakeParams,
    BakedMaterialMaps, FacialSurfaceParams, ParamValue, PresetRegistry, ToonOverride,
};
use material_lang::{resolve_binding, MaterialSystem};
use std::collections::BTreeMap;

/// Bakes geometry-aware [`BakedMaterialMaps`] onto an unwrapped Forma `PolyMesh` via explicit `MaterialSystem` bindings.
/// Returns `Ok(None)` if no selector matches `(mesh, part_name, group)` so unbound parts retain constant Forma material.
pub fn bake_part_with_material_system(
    part_name: &str,
    group: Option<&str>,
    poly: &PolyMesh,
    base_rgba: [f32; 4],
    sys: &MaterialSystem,
    registry: &PresetRegistry,
) -> Result<Option<(BakedMaterialMaps, Option<ToonOverride>)>, String> {
    let mut fallback_overrides = BTreeMap::new();
    fallback_overrides.insert(
        "base_color".to_string(),
        ParamValue::Vec3([base_rgba[0], base_rgba[1], base_rgba[2]]),
    );
    let Some(resolved) =
        resolve_binding(sys, registry, poly, Some(part_name), group, &fallback_overrides)?
    else {
        return Ok(None);
    };
    let signals = compute_surface_signals(poly, Vec3::Z, &SurfaceSignalBudget::default());
    let params = BakeParams {
        texels_per_meter: 384.0,
        min_res: 128,
        max_res: 512,
        padding: 8,
        normal_strength: 1.0,
    };
    let maps = bake_material(part_name, poly, &signals, &resolved.compiled, &params)?;
    Ok(Some((maps, resolved.graph.toon)))
}

#[allow(deprecated)]
fn resolve_preset_for_part(
    part_name: &str,
    metallic: f32,
    emissive: [f32; 3],
) -> Option<(&'static str, u32)> {
    let lower = part_name.to_ascii_lowercase();
    match classify_material_class(part_name, metallic, emissive) {
        MaterialClass::Hair => Some(("anisotropic_fiber", 256)),
        MaterialClass::Cloth => {
            if lower.contains("skirt") || lower.contains("sleeve") {
                Some(("woven_bordered", 256))
            } else if lower.contains("cloak") || lower.contains("cape") || lower.contains("hood") {
                Some(("draped_weave", 256))
            } else {
                Some(("woven_plain", 256))
            }
        }
        MaterialClass::Leather => {
            if lower.contains("staff") || lower.contains("wood") || lower.contains("wand") {
                Some(("ringed_grain", 256))
            } else {
                Some(("pebbled_hide", 256))
            }
        }
        MaterialClass::Skin => Some(("matte_subsurface", 128)),
        MaterialClass::Metal | MaterialClass::Solid => None,
    }
}

/// Bakes geometry-aware [`BakedMaterialMaps`] onto an already-unwrapped Forma `PolyMesh`.
pub fn bake_part_maps_for_studio(
    part_name: &str,
    poly: &PolyMesh,
    base_rgba: [f32; 4],
    metallic: f32,
    emissive: [f32; 3],
) -> Result<Option<BakedMaterialMaps>, String> {
    let lower = part_name.to_ascii_lowercase();
    if lower == "head" || lower == "face" || lower == "anime_head" {
        return Ok(None);
    }
    let Some((preset_name, _)) = resolve_preset_for_part(part_name, metallic, emissive) else {
        return Ok(None);
    };
    let reg = PresetRegistry::builtin();
    let mut overrides = BTreeMap::new();
    overrides.insert(
        "base_color".to_string(),
        ParamValue::Vec3([base_rgba[0], base_rgba[1], base_rgba[2]]),
    );
    let compiled = reg.compile_preset(preset_name, &overrides)?;
    let signals = compute_surface_signals(poly, Vec3::Z, &SurfaceSignalBudget::default());
    let params = BakeParams {
        texels_per_meter: 384.0,
        min_res: 128,
        max_res: 512,
        padding: 8,
        normal_strength: 1.0,
    };
    let maps = bake_material(part_name, poly, &signals, &compiled, &params)?;
    Ok(Some(maps))
}

/// Returns `true` if `part_name` will receive a baked or facial texture in the legacy fallback path.
pub fn part_wants_texture(part_name: &str, metallic: f32, emissive: [f32; 3]) -> bool {
    let lower = part_name.to_ascii_lowercase();
    lower == "head"
        || lower == "face"
        || lower == "anime_head"
        || resolve_preset_for_part(part_name, metallic, emissive).is_some()
}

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

    let (preset_name, size) = resolve_preset_for_part(part_name, metallic, emissive)?;
    let reg = PresetRegistry::builtin();
    let mut overrides = BTreeMap::new();
    overrides.insert("base_color".to_string(), ParamValue::Vec3(base_rgb));
    let compiled = reg.compile_preset(preset_name, &overrides).ok()?;
    let bundle = evaluate_swatch_bundle(&compiled, size);
    bundle.albedo.encode_png().ok()
}
