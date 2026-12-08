//! Data-driven character style table (`character_style.json`, Prompt 30 D2) and shared
//! material-class classifier used by both `forma_texture_painter` and `character_preview`.

use aetheria_render::oklab::{
    clamp_oklab_to_gamut, linear_rgb_to_oklab, oklab_to_linear_rgb, Oklab,
};
use aetheria_render::rigged_glb::RiggedMToonSpec;
use glam::Vec3;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaterialClass {
    Skin,
    Hair,
    Cloth,
    Leather,
    Metal,
    Solid,
}

impl MaterialClass {
    pub fn key(self) -> &'static str {
        match self {
            Self::Skin => "skin",
            Self::Hair => "hair",
            Self::Cloth => "cloth",
            Self::Leather => "leather",
            Self::Metal => "metal",
            Self::Solid => "solid",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FacePlacementSpec {
    pub y_min_frac: f32,
    pub y_max_frac: f32,
    pub x_half_frac: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetRatiosSpec {
    pub head_jaw_max: f32,
    pub hand_head_min: f32,
    pub hand_head_max: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialShadeSpec {
    pub shade_l: f32,
    pub shade_chroma: f32,
    pub shade_hue_deg: f32,
    pub shift: f32,
    pub toony: f32,
    pub rim_strength: f32,
    pub rim_power: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterStyleEntry {
    pub light_dir: [f32; 3],
    pub bg: [f32; 4],
    pub face_placement: FacePlacementSpec,
    pub target_ratios: TargetRatiosSpec,
    pub materials: BTreeMap<String, MaterialShadeSpec>,
}

#[derive(Debug, Clone, Deserialize)]
struct CharacterStyleTable {
    styles: BTreeMap<String, CharacterStyleEntry>,
}

fn load_table() -> &'static CharacterStyleTable {
    static TABLE: OnceLock<CharacterStyleTable> = OnceLock::new();
    TABLE.get_or_init(|| {
        serde_json::from_str(include_str!("character_style.json"))
            .expect("embedded character_style.json must be valid")
    })
}

pub fn available_styles() -> Vec<String> {
    load_table().styles.keys().cloned().collect()
}

pub fn resolve_style_entry(style: Option<&str>) -> Result<&'static CharacterStyleEntry, String> {
    let t = load_table();
    let Some(raw) = style.map(|s| s.trim()).filter(|s| !s.is_empty()) else {
        return t
            .styles
            .get("chibi")
            .ok_or_else(|| "[CHECK] embedded character_style.json missing default entry".to_string());
    };
    let key = raw.to_ascii_lowercase();
    t.styles.get(&key).ok_or_else(|| {
        let valid: Vec<&str> = t.styles.keys().map(|k| k.as_str()).collect();
        format!("[CHECK] Unknown character style '{raw}' (valid: {valid:?})")
    })
}

pub fn style_entry(style: Option<&str>) -> &'static CharacterStyleEntry {
    resolve_style_entry(style).unwrap_or_else(|_| {
        load_table()
            .styles
            .get("chibi")
            .expect("chibi default style entry")
    })
}

pub fn style_light_dir(style: Option<&str>) -> Vec3 {
    let l = style_entry(style).light_dir;
    Vec3::from_array(l).normalize_or_zero()
}

/// Single shared material-class classifier used by both `forma_texture_painter` and `character_preview`.
#[deprecated(note = "compatibility fallback for scenarios without Material IR (B6)")]
pub fn classify_material_class(
    part_name: &str,
    metallic: f32,
    emissive: [f32; 3],
) -> MaterialClass {
    if emissive.iter().any(|e| *e > 0.05) {
        return MaterialClass::Solid;
    }
    if metallic > 0.4 {
        return MaterialClass::Metal;
    }
    let n = part_name.to_ascii_lowercase();
    if n.contains("eye")
        || n.contains("lash")
        || n.contains("brow")
        || n.contains("blush")
        || n.contains("nose")
        || n.contains("mouth")
        || n.contains("face_decal")
        || n.contains("orb")
        || n.contains("gem")
    {
        return MaterialClass::Solid;
    }
    if n.contains("gold")
        || n.contains("steel")
        || n.contains("metal")
        || n.contains("brooch")
        || n.contains("blade")
    {
        return MaterialClass::Metal;
    }
    if n.contains("hair")
        || n.contains("bang")
        || n.contains("curl")
        || n.contains("ahoge")
        || n.contains("braid")
    {
        MaterialClass::Hair
    } else if n.contains("skirt")
        || n.contains("sleeve")
        || n.contains("torso")
        || n.contains("tunic")
        || n.contains("shirt")
        || n.contains("cloak")
        || n.contains("cape")
        || n.contains("hood")
        || n.contains("legging")
        || n.contains("leg_")
    {
        MaterialClass::Cloth
    } else if n.contains("belt")
        || n.contains("pouch")
        || n.contains("glove")
        || n.contains("boot")
        || n.contains("cuff")
        || n.contains("leather")
        || n.contains("strap")
        || n.contains("staff")
        || n.contains("wood")
        || n.contains("wand")
    {
        MaterialClass::Leather
    } else if n.contains("head")
        || n.contains("neck")
        || n.contains("ear")
        || n.contains("hand")
        || n.contains("forearm")
        || n.contains("skin")
    {
        MaterialClass::Skin
    } else {
        MaterialClass::Solid
    }
}

/// Exact legacy outline width defaults (D3 / Q1c) so adding `VRMC_materials_mtoon` preserves all outlines.
pub fn default_outline_width_for_part(part_name: &str) -> f32 {
    let n = part_name.to_ascii_lowercase();
    let no_outline = [
        "eye",
        "iris",
        "lash",
        "brow",
        "mouth",
        "teeth",
        "tongue",
        "highlight",
        "blush",
        "cheek",
        "tear",
        "sclera",
        "cornea",
        "lip",
        "face_decal",
    ]
    .iter()
    .any(|k| n.contains(k));
    if no_outline {
        0.0
    } else if n.contains("face") || n.contains("head") || n.contains("skin") {
        0.0024
    } else {
        0.0072
    }
}

/// Computes Oklab hue-shifted cel shadow multiplier/color and builds `RiggedMToonSpec` for a part.
pub fn build_mtoon_spec_for_part(
    part_name: &str,
    base_rgba: [f32; 4],
    metallic: f32,
    emissive: [f32; 3],
    has_texture: bool,
    style: Option<&str>,
) -> RiggedMToonSpec {
    let entry = style_entry(style);
    #[allow(deprecated)]
    let class = classify_material_class(part_name, metallic, emissive);
    let spec = entry
        .materials
        .get(class.key())
        .or_else(|| entry.materials.get("solid"))
        .expect("solid fallback spec");

    let base_lab = linear_rgb_to_oklab(
        base_rgba[0].clamp(0.02, 1.0),
        base_rgba[1].clamp(0.02, 1.0),
        base_rgba[2].clamp(0.02, 1.0),
    );
    let rad = spec.shade_hue_deg.to_radians();
    let (s, c) = rad.sin_cos();
    let rot_a = base_lab.a * c - base_lab.b * s;
    let rot_b = base_lab.a * s + base_lab.b * c;
    // Ensure non-metal achromatic parts still get a gentle cool/warm hue tint >= 4 deg
    let base_chroma = base_lab.chroma();
    let (sa, sb) = if base_chroma < 0.015 && class != MaterialClass::Metal {
        let tint_a = if class == MaterialClass::Skin {
            0.020
        } else {
            -0.012
        };
        let tint_b = if class == MaterialClass::Skin {
            0.012
        } else {
            -0.022
        };
        (tint_a, tint_b)
    } else {
        (rot_a * spec.shade_chroma, rot_b * spec.shade_chroma)
    };
    let shade_lab = clamp_oklab_to_gamut(Oklab::new(
        (base_lab.l * spec.shade_l).clamp(0.06, 0.92),
        sa,
        sb,
    ));
    let shade_rgb = oklab_to_linear_rgb(shade_lab);

    // For textured parts `toon.wgsl` multiplies `albedo * shadow_mul`; for untextured parts
    // `shadow_color` is used directly as the dark band color.
    let shade_factor = if has_texture {
        [
            (shade_rgb[0] / base_rgba[0].max(0.06)).clamp(0.35, 0.95),
            (shade_rgb[1] / base_rgba[1].max(0.06)).clamp(0.35, 0.95),
            (shade_rgb[2] / base_rgba[2].max(0.06)).clamp(0.35, 0.95),
        ]
    } else {
        [
            shade_rgb[0].clamp(0.02, 1.0),
            shade_rgb[1].clamp(0.02, 1.0),
            shade_rgb[2].clamp(0.02, 1.0),
        ]
    };

    let rim_v = (spec.rim_strength / 0.72).clamp(0.05, 1.0);
    RiggedMToonSpec {
        shade_color: shade_factor,
        shading_shift: spec.shift,
        shading_toony: spec.toony,
        rim_color: [rim_v, (rim_v * 0.96).min(1.0), (rim_v * 0.90).min(1.0)],
        rim_power: spec.rim_power,
        rim_lift: 0.0,
        outline_width: default_outline_width_for_part(part_name),
        shade_exact: true,
        surface_mode: 0,
    }
}

/// Applies explicit `material-core::ToonOverride` parameters from an IR graph over the style table default.
pub fn apply_toon_override(spec: &mut RiggedMToonSpec, ovr: &material_core::ToonOverride) {
    if let Some(s) = ovr.shade_shift {
        spec.shading_shift = s;
        spec.shade_exact = true;
    }
    if let Some(t) = ovr.shade_toony {
        spec.shading_toony = t;
        spec.shade_exact = true;
    }
    if let Some(c) = ovr.shade_tint {
        spec.shade_color = c;
        spec.shade_exact = true;
    }
    if let Some(rs) = ovr.rim_strength {
        let rv = rs.clamp(0.0, 1.0);
        spec.rim_color = [rv, (rv * 0.96).min(1.0), (rv * 0.90).min(1.0)];
    }
    if let Some(rp) = ovr.rim_power {
        spec.rim_power = rp;
    }
    if let Some(ow) = ovr.outline_width {
        spec.outline_width = ow;
    }
    if let Some(sm) = ovr.surface_mode {
        spec.surface_mode = match sm {
            material_core::SurfaceShaderMode::Standard => 0,
            material_core::SurfaceShaderMode::FaceSdf => 1,
            material_core::SurfaceShaderMode::AnisotropicStrand => 2,
        };
    }
}
