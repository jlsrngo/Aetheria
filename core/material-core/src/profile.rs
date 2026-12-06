//! Universal surface classes and lookdev shading profiles shared across `material-core`,
//! `aetheria-engine`, and `aetheria-render`.

use crate::image_buf::{TextureGray, TextureRgba};
use serde::{Deserialize, Serialize};

/// Universal semantic surface material class (characters, props, architecture, vehicles, nature).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceClass {
    FaceSdf,
    SkinMatte,
    StrandAnisotropic,
    ClothSoft,
    Leather,
    Wood,
    Stone,
    MetalPbr,
    Ceramic,
    Foliage,
    EmissiveGem,
}

/// Declarative lookdev shading parameters consumed by `aetheria-render` (MToon / NprV2 / PBR).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LookdevProfile {
    pub surface_class: SurfaceClass,
    pub shade_shift: f32,
    pub shade_toony: f32,
    pub shade_hue_shift_deg: f32,
    pub shade_luma_ratio: f32,
    pub specular_intensity: f32,
    pub anisotropic_highlight_strength: f32,
    pub rim_strength: f32,
    pub rim_power: f32,
    pub outline_scale: f32,
    pub use_sdf_face_shadow: bool,
}

impl LookdevProfile {
    pub fn for_class(class: SurfaceClass) -> Self {
        match class {
            SurfaceClass::FaceSdf => Self {
                surface_class: class,
                shade_shift: 0.04,
                shade_toony: 0.92,
                shade_hue_shift_deg: -14.0,
                shade_luma_ratio: 0.84,
                specular_intensity: 0.0,
                anisotropic_highlight_strength: 0.0,
                rim_strength: 0.16,
                rim_power: 4.5,
                outline_scale: 0.50,
                use_sdf_face_shadow: true,
            },
            SurfaceClass::SkinMatte => Self {
                surface_class: class,
                shade_shift: 0.02,
                shade_toony: 0.88,
                shade_hue_shift_deg: -12.0,
                shade_luma_ratio: 0.82,
                specular_intensity: 0.0,
                anisotropic_highlight_strength: 0.0,
                rim_strength: 0.22,
                rim_power: 4.2,
                outline_scale: 0.65,
                use_sdf_face_shadow: false,
            },
            SurfaceClass::StrandAnisotropic => Self {
                surface_class: class,
                shade_shift: -0.02,
                shade_toony: 0.90,
                shade_hue_shift_deg: 10.0,
                shade_luma_ratio: 0.72,
                specular_intensity: 0.30,
                anisotropic_highlight_strength: 0.68,
                rim_strength: 0.34,
                rim_power: 3.4,
                outline_scale: 0.80,
                use_sdf_face_shadow: false,
            },
            SurfaceClass::ClothSoft => Self {
                surface_class: class,
                shade_shift: -0.03,
                shade_toony: 0.86,
                shade_hue_shift_deg: 8.0,
                shade_luma_ratio: 0.74,
                specular_intensity: 0.03,
                anisotropic_highlight_strength: 0.0,
                rim_strength: 0.24,
                rim_power: 3.8,
                outline_scale: 0.90,
                use_sdf_face_shadow: false,
            },
            SurfaceClass::Leather => Self {
                surface_class: class,
                shade_shift: -0.04,
                shade_toony: 0.82,
                shade_hue_shift_deg: 6.0,
                shade_luma_ratio: 0.70,
                specular_intensity: 0.16,
                anisotropic_highlight_strength: 0.0,
                rim_strength: 0.28,
                rim_power: 3.2,
                outline_scale: 0.95,
                use_sdf_face_shadow: false,
            },
            SurfaceClass::Wood => Self {
                surface_class: class,
                shade_shift: -0.04,
                shade_toony: 0.80,
                shade_hue_shift_deg: 5.0,
                shade_luma_ratio: 0.70,
                specular_intensity: 0.10,
                anisotropic_highlight_strength: 0.0,
                rim_strength: 0.18,
                rim_power: 3.6,
                outline_scale: 0.90,
                use_sdf_face_shadow: false,
            },
            SurfaceClass::Stone => Self {
                surface_class: class,
                shade_shift: -0.05,
                shade_toony: 0.78,
                shade_hue_shift_deg: 8.0,
                shade_luma_ratio: 0.68,
                specular_intensity: 0.06,
                anisotropic_highlight_strength: 0.0,
                rim_strength: 0.14,
                rim_power: 4.0,
                outline_scale: 1.0,
                use_sdf_face_shadow: false,
            },
            SurfaceClass::MetalPbr => Self {
                surface_class: class,
                shade_shift: -0.06,
                shade_toony: 0.92,
                shade_hue_shift_deg: 12.0,
                shade_luma_ratio: 0.64,
                specular_intensity: 0.75,
                anisotropic_highlight_strength: 0.0,
                rim_strength: 0.52,
                rim_power: 2.4,
                outline_scale: 0.90,
                use_sdf_face_shadow: false,
            },
            SurfaceClass::Ceramic => Self {
                surface_class: class,
                shade_shift: -0.02,
                shade_toony: 0.88,
                shade_hue_shift_deg: 6.0,
                shade_luma_ratio: 0.76,
                specular_intensity: 0.45,
                anisotropic_highlight_strength: 0.0,
                rim_strength: 0.35,
                rim_power: 3.0,
                outline_scale: 0.85,
                use_sdf_face_shadow: false,
            },
            SurfaceClass::Foliage => Self {
                surface_class: class,
                shade_shift: 0.02,
                shade_toony: 0.82,
                shade_hue_shift_deg: 14.0,
                shade_luma_ratio: 0.72,
                specular_intensity: 0.05,
                anisotropic_highlight_strength: 0.0,
                rim_strength: 0.30,
                rim_power: 3.2,
                outline_scale: 0.80,
                use_sdf_face_shadow: false,
            },
            SurfaceClass::EmissiveGem => Self {
                surface_class: class,
                shade_shift: 0.15,
                shade_toony: 0.85,
                shade_hue_shift_deg: 0.0,
                shade_luma_ratio: 0.92,
                specular_intensity: 0.90,
                anisotropic_highlight_strength: 0.0,
                rim_strength: 0.65,
                rim_power: 2.0,
                outline_scale: 0.70,
                use_sdf_face_shadow: false,
            },
        }
    }
}

#[derive(Debug, Clone)]
pub struct MaterialBundle {
    pub albedo: TextureRgba,
    pub normal: Option<TextureRgba>,
    pub roughness_metallic: Option<TextureRgba>,
    pub sdf_shadow: Option<TextureGray>,
    pub specular_mask: Option<TextureGray>,
    pub profile: LookdevProfile,
}

pub fn classify_surface_class(part_name: &str, metallic: f32, emissive: [f32; 3]) -> SurfaceClass {
    if emissive.iter().any(|&e| e > 0.05) {
        return SurfaceClass::EmissiveGem;
    }
    if metallic > 0.45 {
        return SurfaceClass::MetalPbr;
    }
    let n = part_name.to_ascii_lowercase();
    if n == "head" || n == "face" || n == "anime_head" || n.contains("face_decal") {
        SurfaceClass::FaceSdf
    } else if n.contains("hair")
        || n.contains("bang")
        || n.contains("ahoge")
        || n.contains("ponytail")
        || n.contains("twintail")
        || n.contains("curl")
        || n.contains("fringe")
        || n.contains("fur")
        || n.contains("lock_")
    {
        SurfaceClass::StrandAnisotropic
    } else if n.contains("skin")
        || n.contains("neck")
        || n.contains("ear")
        || n.contains("hand")
        || n.contains("finger")
    {
        SurfaceClass::SkinMatte
    } else if n.contains("staff") || n.contains("wood") || n.contains("bark") || n.contains("plank") {
        SurfaceClass::Wood
    } else if n.contains("boot")
        || n.contains("belt")
        || n.contains("strap")
        || n.contains("pouch")
        || n.contains("glove")
        || n.contains("leather")
        || n.contains("shoe")
    {
        SurfaceClass::Leather
    } else if n.contains("stone") || n.contains("rock") || n.contains("brick") || n.contains("marble") {
        SurfaceClass::Stone
    } else if n.contains("leaf") || n.contains("foliage") || n.contains("grass") || n.contains("canopy") {
        SurfaceClass::Foliage
    } else if n.contains("blade")
        || n.contains("sword")
        || n.contains("buckle")
        || n.contains("brooch")
        || n.contains("armor")
        || n.contains("metal")
        || n.contains("steel")
        || n.contains("gold")
    {
        SurfaceClass::MetalPbr
    } else if n.contains("ceramic") || n.contains("porcelain") || n.contains("pottery") {
        SurfaceClass::Ceramic
    } else {
        SurfaceClass::ClothSoft
    }
}
