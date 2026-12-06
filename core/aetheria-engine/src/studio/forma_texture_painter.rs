//! Thin studio adapter delegating procedural surface & facial texture synthesis strictly to `core/material-core`.

use crate::studio::character_style::{classify_material_class, MaterialClass};
use material_core::{
    synthesize_facial_surface_png, synthesize_strand_textures, synthesize_surface_maps,
    FacialSurfaceParams, ProceduralSurfaceKind, StrandTextureParams, SurfaceMaterialSpec,
};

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

    match classify_material_class(part_name, metallic, emissive) {
        MaterialClass::Hair => {
            let sp = StrandTextureParams::from_base_rgb(base_rgb);
            let (albedo, _spec_mask) = synthesize_strand_textures(&sp, 192);
            albedo.encode_png().ok()
        }
        MaterialClass::Cloth => {
            let kind = if lower.contains("skirt") || lower.contains("sleeve") {
                ProceduralSurfaceKind::TunicHemTrim
            } else if lower.contains("cloak") || lower.contains("cape") || lower.contains("hood") {
                ProceduralSurfaceKind::DrapedCloak
            } else {
                ProceduralSurfaceKind::ClothPleated
            };
            let bundle = synthesize_surface_maps(&SurfaceMaterialSpec::new(kind, base_rgb), 192);
            bundle.albedo.encode_png().ok()
        }
        MaterialClass::Leather => {
            let kind = if lower.contains("staff") || lower.contains("wood") || lower.contains("wand") {
                ProceduralSurfaceKind::WoodGrain
            } else {
                ProceduralSurfaceKind::Leather
            };
            let bundle = synthesize_surface_maps(&SurfaceMaterialSpec::new(kind, base_rgb), 192);
            bundle.albedo.encode_png().ok()
        }
        MaterialClass::Skin => {
            let bundle = synthesize_surface_maps(
                &SurfaceMaterialSpec::new(ProceduralSurfaceKind::SkinMatte, base_rgb),
                128,
            );
            bundle.albedo.encode_png().ok()
        }
        MaterialClass::Metal | MaterialClass::Solid => None,
    }
}
