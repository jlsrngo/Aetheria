//! Authoritative Versioned Generative Character Specification IR (`character_spec.rs`).
//!
//! Strictly adheres to `docs/CONSTRUCTION.md`, `docs/FORMA.md`, `docs/RIG.md`, and `docs/MATERIAL.md`:
//! - **Zero hardcoded character templates or preset catalogs.** Every character's anatomy,
//!   silhouette, skeleton topology, and surface materials are synthesized directly from
//!   continuous parameters in [`CharacterSpecIr`].
//! - **Forma** executes 100% of geometry construction (`Loft`, `Sweep`, `SurfaceSheet`, `Primitive`).
//! - **Rig Core** receives an adaptive `Rig-Lang` skeleton derived directly from the generated
//!   anatomical joint positions and species topology (humanoid, tailed reptilian, quadruped, mechanical).
//! - **Zero silent fallbacks:** invalid or incomplete specs return explicit `[CHECK]` errors.

use crate::studio::universal_construction::{
    ComponentNode, ConstructionIr, GeometryIntent, ImageReferenceHints, LoftSectionSpec,
    MaterialSpec, PrimitiveKind, SpatialRelation,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::f64::consts::PI;

pub const CHARACTER_SPEC_VERSION: &str = "1.0";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VisualStyleSpec {
    #[serde(default = "default_face_preset")]
    pub face_preset: String,
    #[serde(default = "default_outline_color")]
    pub outline_color: [f32; 4],
    #[serde(default = "default_outline_width")]
    pub outline_width: f32,
    #[serde(default = "default_shadow_tint")]
    pub shadow_tint: [f32; 3],
    #[serde(default = "default_shade_toony")]
    pub shade_toony: f32,
    #[serde(default = "default_shade_shift")]
    pub shade_shift: f32,
    #[serde(default = "default_rim_strength")]
    pub rim_strength: f32,
    #[serde(default = "default_normal_scale")]
    pub normal_scale: f32,
    #[serde(default = "default_clear_color")]
    pub background_color: [f32; 4],
}

fn default_face_preset() -> String {
    "anchored_visage".to_string()
}
fn default_outline_color() -> [f32; 4] {
    [0.14, 0.11, 0.14, 1.0]
}
fn default_outline_width() -> f32 {
    0.0022
}
fn default_shadow_tint() -> [f32; 3] {
    [0.74, 0.70, 0.76]
}
fn default_shade_toony() -> f32 {
    0.88
}
fn default_shade_shift() -> f32 {
    0.04
}
fn default_rim_strength() -> f32 {
    0.28
}
fn default_normal_scale() -> f32 {
    0.12
}
fn default_clear_color() -> [f32; 4] {
    [0.10, 0.12, 0.16, 1.0]
}

impl Default for VisualStyleSpec {
    fn default() -> Self {
        Self {
            face_preset: default_face_preset(),
            outline_color: default_outline_color(),
            outline_width: default_outline_width(),
            shadow_tint: default_shadow_tint(),
            shade_toony: default_shade_toony(),
            shade_shift: default_shade_shift(),
            rim_strength: default_rim_strength(),
            normal_scale: default_normal_scale(),
            background_color: default_clear_color(),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SpeciesTopology {
    BipedHumanoid,
    BipedReptilian,
    Quadruped,
    MechanicalBiped,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterIdentitySpec {
    pub species: SpeciesTopology,
    #[serde(default = "default_presentation")]
    pub presentation: String,
    #[serde(default = "default_age")]
    pub age_appearance: String,
    #[serde(default = "default_style_label")]
    pub style: String,
}

fn default_presentation() -> String {
    "neutral".to_string()
}
fn default_age() -> String {
    "adult".to_string()
}
fn default_style_label() -> String {
    "stylized".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeadAnatomySpec {
    /// Total height divided by head height (e.g. 2.5 compact, 4.8 stylized, 7.2 realistic).
    pub head_to_body_ratio: f64,
    #[serde(default = "default_one")]
    pub width_ratio: f64,
    #[serde(default = "default_one")]
    pub depth_ratio: f64,
    #[serde(default = "default_jaw_taper")]
    pub jaw_taper: f64,
    /// Optional forward muzzle/snout projection ratio (0.0 for human, >0.35 for reptilian/quadruped).
    #[serde(default)]
    pub snout_length: f64,
    /// Optional dorsal cranial crest height ratio.
    #[serde(default)]
    pub cranial_crest: f64,
}

fn default_one() -> f64 {
    1.0
}
fn default_jaw_taper() -> f64 {
    0.72
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TorsoAnatomySpec {
    /// Full bi-acromial shoulder width in meters (or quadruped chest breadth).
    pub shoulder_width_m: f64,
    pub waist_width_m: f64,
    pub pelvis_width_m: f64,
    pub chest_depth_m: f64,
    /// Horizontal torso length in meters for quadrupeds (ignored for upright bipeds if <= 0).
    #[serde(default)]
    pub spine_length_m: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimbAnatomySpec {
    /// Arm length relative to body height excluding head (typical 0.36..0.52).
    pub arm_length_ratio: f64,
    /// Leg length relative to body height excluding head (typical 0.42..0.58).
    pub leg_length_ratio: f64,
    #[serde(default = "default_one")]
    pub thickness_scale: f64,
    #[serde(default = "default_one")]
    pub hand_scale: f64,
    #[serde(default = "default_one")]
    pub foot_scale: f64,
    /// Tail length relative to height_m (0.0 = no tail, 0.55..0.95 = reptilian/quadruped tail).
    #[serde(default)]
    pub tail_length_ratio: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnatomySpec {
    pub height_m: f64,
    /// Overall soft-tissue/mass multiplier (0.65 slender .. 1.0 average .. 1.55 heavyset).
    #[serde(default = "default_one")]
    pub body_mass: f64,
    /// Upper-body muscular taper factor (0.0 .. 1.0).
    #[serde(default = "default_muscle")]
    pub muscularity: f64,
    /// Forward upper-spine kyphosis / hunch angle in degrees (-5 .. 30).
    #[serde(default)]
    pub posture_hunch_deg: f64,
    /// Left/right silhouette asymmetry ratio (-0.30 .. 0.30).
    #[serde(default)]
    pub asymmetry_x: f64,
    /// Expressive A-pose abduction angle in degrees (0 .. 50).
    #[serde(default = "default_abduction")]
    pub arm_abduction_deg: f64,
    pub head: HeadAnatomySpec,
    pub torso: TorsoAnatomySpec,
    pub limbs: LimbAnatomySpec,
}

fn default_muscle() -> f64 {
    0.25
}
fn default_abduction() -> f64 {
    14.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EquipmentAttachmentSpec {
    pub id: String,
    pub bone: String,
    pub offset: [f64; 3],
    pub dims: [f64; 3],
    pub material_slot: String,
    #[serde(default)]
    pub shape: AttachmentShape,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentShape {
    #[default]
    RoundedVolume,
    FacetedPlate,
    SweptBand,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GarmentProfileSpec {
    /// 0.0 = fitted waist-length upper garment, > 0.3 = extended hem skirt/tunic flare.
    #[serde(default)]
    pub upper_hem_drop: f64,
    #[serde(default = "default_one")]
    pub upper_flare: f64,
    #[serde(default)]
    pub hem_pleats: usize,
    #[serde(default)]
    pub sleeve_volume: f64,
    #[serde(default)]
    pub metallic_armor: bool,
    #[serde(default)]
    pub waist_band: bool,
    #[serde(default)]
    pub draped_back_panel: bool,
    #[serde(default)]
    pub lower_bare_legs: bool,
    #[serde(default = "default_boot_ratio")]
    pub footwear_shaft_ratio: f64,
    #[serde(default)]
    pub trimmed_hem: bool,
}

fn default_boot_ratio() -> f64 {
    0.22
}

impl Default for GarmentProfileSpec {
    fn default() -> Self {
        Self {
            upper_hem_drop: 0.0,
            upper_flare: 1.0,
            hem_pleats: 0,
            sleeve_volume: 0.0,
            metallic_armor: false,
            waist_band: false,
            draped_back_panel: false,
            lower_bare_legs: false,
            footwear_shaft_ratio: default_boot_ratio(),
            trimmed_hem: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HairVolumeSpec {
    #[serde(default = "default_hair_vol")]
    pub volume: f64,
    #[serde(default = "default_hair_len")]
    pub back_length_ratio: f64,
    #[serde(default)]
    pub front_strands: usize,
    #[serde(default)]
    pub side_strands: bool,
    #[serde(default)]
    pub twisted_rear_strands: usize,
    #[serde(default)]
    pub crown_ring_nodes: usize,
}

fn default_hair_vol() -> f64 {
    1.04
}
fn default_hair_len() -> f64 {
    0.20
}

impl Default for HairVolumeSpec {
    fn default() -> Self {
        Self {
            volume: default_hair_vol(),
            back_length_ratio: default_hair_len(),
            front_strands: 0,
            side_strands: false,
            twisted_rear_strands: 0,
            crown_ring_nodes: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterPaletteSpec {
    pub skin: [f64; 3],
    pub hair: [f64; 3],
    pub iris: [f64; 3],
    pub iris_dark: [f64; 3],
    pub blush: [f64; 3],
    pub primary_cloth: [f64; 3],
    pub secondary_cloth: [f64; 3],
    pub trim_accent: [f64; 3],
    pub leather: [f64; 3],
    pub metal: [f64; 3],
    pub cloak: [f64; 3],
    pub pants: [f64; 3],
    #[serde(default)]
    pub accent_nodes: Vec<[f64; 3]>,
}

impl Default for CharacterPaletteSpec {
    fn default() -> Self {
        Self {
            skin: [0.95, 0.80, 0.71],
            hair: [0.16, 0.14, 0.18],
            iris: [0.16, 0.44, 0.80],
            iris_dark: [0.06, 0.14, 0.34],
            blush: [0.95, 0.58, 0.56],
            primary_cloth: [0.22, 0.25, 0.30],
            secondary_cloth: [0.88, 0.86, 0.82],
            trim_accent: [0.86, 0.72, 0.30],
            leather: [0.30, 0.20, 0.15],
            metal: [0.68, 0.72, 0.78],
            cloak: [0.58, 0.18, 0.22],
            pants: [0.18, 0.26, 0.42],
            accent_nodes: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppearanceSpec {
    #[serde(default)]
    pub hair: HairVolumeSpec,
    #[serde(default)]
    pub garments: GarmentProfileSpec,
    #[serde(default)]
    pub attachments: Vec<EquipmentAttachmentSpec>,
    #[serde(default)]
    pub palette: CharacterPaletteSpec,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdaptiveRigSpec {
    #[serde(default = "default_true_val")]
    pub adaptive: bool,
    #[serde(default = "default_true_val")]
    pub required: bool,
}

fn default_true_val() -> bool {
    true
}

impl Default for AdaptiveRigSpec {
    fn default() -> Self {
        Self {
            adaptive: true,
            required: true,
        }
    }
}

/// Authoritative, versioned, preset-free Character Specification IR (`version = "1.0"`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterSpecIr {
    pub version: String,
    #[serde(default)]
    pub description: String,
    pub identity: CharacterIdentitySpec,
    pub anatomy: AnatomySpec,
    pub appearance: AppearanceSpec,
    #[serde(default)]
    pub rig: AdaptiveRigSpec,
    #[serde(default)]
    pub style: VisualStyleSpec,
    /// Optional style pack ID or workspace-relative `*.style.json` path (`aetheria.style/v1`)
    /// driving render profile, NprV3 outline/shading, palette, face look, and continuous proportions.
    #[serde(default, alias = "stylePack", skip_serializing_if = "Option::is_none")]
    pub style_pack: Option<String>,
    /// Explicit ambiguity/uncertainty notes surfaced when interpreted from underspecified prompts.
    #[serde(default)]
    pub uncertainty_notes: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct CompiledCharacterSpec {
    pub ir: ConstructionIr,
    pub rig_script: String,
    pub material_doc: String,
    pub style: VisualStyleSpec,
    pub cloth_parts: Vec<(String, String)>,
}

impl CharacterSpecIr {
    /// Applies a data-driven [`aetheria_render::world_catalog::StylePackSpec`] onto this
    /// character specification (continuous proportions, palette slots, outline/rim parameters)
    /// without branching on style names.
    pub fn apply_style_pack(&mut self, pack: &aetheria_render::world_catalog::StylePackSpec) {
        self.identity.style = pack.id.clone();
        self.style_pack = Some(pack.id.clone());
        if let Some(ref po) = pack.proportions_override {
            if let Some(htb) = po.head_to_body {
                self.anatomy.head.head_to_body_ratio = htb as f64;
            }
            if let Some(hm) = po.height_m {
                self.anatomy.height_m = hm as f64;
            }
        }
        let hex_f64 = |key: &str| -> Option<[f64; 3]> {
            pack.palette
                .get(key)
                .and_then(|h| aetheria_render::schema::parse_strict_hex_rgb(h).ok())
                .map(|rgb| [rgb[0] as f64, rgb[1] as f64, rgb[2] as f64])
        };
        let pal = &mut self.appearance.palette;
        if let Some(c) = hex_f64("skin") {
            pal.skin = c;
        }
        if let Some(c) = hex_f64("hair") {
            pal.hair = c;
        }
        if let Some(c) = hex_f64("eye_iris").or_else(|| {
            pack.face_style
                .as_ref()
                .and_then(|fs| fs.iris_hex.as_deref().or(fs.iris_color.as_deref()))
                .and_then(|h| aetheria_render::schema::parse_strict_hex_rgb(h).ok())
                .map(|rgb| [rgb[0] as f64, rgb[1] as f64, rgb[2] as f64])
        }) {
            pal.iris = c;
            pal.iris_dark = [c[0] * 0.45, c[1] * 0.45, c[2] * 0.55];
        }
        if let Some(c) = hex_f64("blush").or_else(|| {
            pack.face_style
                .as_ref()
                .and_then(|fs| fs.blush_hex.as_deref())
                .and_then(|h| aetheria_render::schema::parse_strict_hex_rgb(h).ok())
                .map(|rgb| [rgb[0] as f64, rgb[1] as f64, rgb[2] as f64])
        }) {
            pal.blush = c;
        }
        if let Some(c) = hex_f64("dress_main").or_else(|| hex_f64("shirt")) {
            pal.primary_cloth = c;
        }
        if let Some(c) = hex_f64("sleeve") {
            pal.secondary_cloth = c;
        }
        if let Some(c) = hex_f64("leather").or_else(|| hex_f64("shoes")) {
            pal.leather = c;
        }
        if let Some(c) = hex_f64("pants").or_else(|| hex_f64("leather_dark")) {
            pal.pants = c;
        }
        if let Some(c) = hex_f64("metal") {
            pal.metal = c;
        }
        if let Some(c) = hex_f64("belt") {
            pal.trim_accent = c;
        }
        if let Some(ref npr) = pack.npr_v3_settings {
            if let Some(ink) = npr.parsed_outline_ink_rgb() {
                self.style.outline_color = [ink[0], ink[1], ink[2], 1.0];
            }
            if let Some(rim) = npr.rim_strength {
                self.style.rim_strength = rim;
            }
        }
    }

    /// Explicit neutral 17-part humanoid specification used strictly by integration tests
    /// (`AT-01..AT-12`) without relying on any hidden character preset catalog.
    pub fn neutral_humanoid_spec() -> Self {
        Self {
            version: CHARACTER_SPEC_VERSION.to_string(),
            description: "Neutral articulated 17-part humanoid specification".to_string(),
            identity: CharacterIdentitySpec {
                species: SpeciesTopology::BipedHumanoid,
                presentation: "neutral".into(),
                age_appearance: "adult".into(),
                style: "stylized".into(),
            },
            anatomy: AnatomySpec {
                height_m: 1.74,
                body_mass: 1.0,
                muscularity: 0.25,
                posture_hunch_deg: 0.0,
                asymmetry_x: 0.0,
                arm_abduction_deg: 12.0,
                head: HeadAnatomySpec {
                    head_to_body_ratio: 6.1,
                    width_ratio: 1.02,
                    depth_ratio: 1.0,
                    jaw_taper: 0.72,
                    snout_length: 0.0,
                    cranial_crest: 0.0,
                },
                torso: TorsoAnatomySpec {
                    shoulder_width_m: 0.39,
                    waist_width_m: 0.28,
                    pelvis_width_m: 0.33,
                    chest_depth_m: 0.21,
                    spine_length_m: 0.0,
                },
                limbs: LimbAnatomySpec {
                    arm_length_ratio: 0.44,
                    leg_length_ratio: 0.51,
                    thickness_scale: 1.0,
                    hand_scale: 1.0,
                    foot_scale: 1.0,
                    tail_length_ratio: 0.0,
                },
            },
            appearance: AppearanceSpec {
                hair: HairVolumeSpec::default(),
                garments: GarmentProfileSpec {
                    draped_back_panel: true,
                    ..GarmentProfileSpec::default()
                },
                attachments: Vec::new(),
                palette: CharacterPaletteSpec::default(),
            },
            rig: AdaptiveRigSpec::default(),
            style: VisualStyleSpec::default(),
            style_pack: None,
            uncertainty_notes: Vec::new(),
        }
    }
}

/// Validates a [`CharacterSpecIr`] strictly. Rejects incomplete, non-finite, or out-of-range
/// anatomical specifications with explicit `[CHECK]` diagnostics — zero silent fallbacks.
pub fn validate_character_spec(spec: &CharacterSpecIr) -> Result<(), String> {
    if spec.version.trim() != CHARACTER_SPEC_VERSION {
        return Err(format!(
            "[CHECK] CharacterSpecIr.version must be '{}' (got '{}')",
            CHARACTER_SPEC_VERSION, spec.version
        ));
    }
    let a = &spec.anatomy;
    let check_range = |name: &str, v: f64, lo: f64, hi: f64| -> Result<(), String> {
        if !v.is_finite() || v < lo || v > hi {
            return Err(format!(
                "[CHECK] CharacterSpecIr.{name} ({v}) must be finite and within [{lo}, {hi}]"
            ));
        }
        Ok(())
    };
    check_range("anatomy.height_m", a.height_m, 0.35, 4.0)?;
    check_range("anatomy.body_mass", a.body_mass, 0.45, 2.2)?;
    check_range("anatomy.muscularity", a.muscularity, 0.0, 1.5)?;
    check_range("anatomy.posture_hunch_deg", a.posture_hunch_deg, -15.0, 40.0)?;
    check_range("anatomy.asymmetry_x", a.asymmetry_x, -0.35, 0.35)?;
    check_range("anatomy.arm_abduction_deg", a.arm_abduction_deg, 0.0, 65.0)?;
    check_range("anatomy.head.head_to_body_ratio", a.head.head_to_body_ratio, 2.0, 9.5)?;
    check_range("anatomy.head.width_ratio", a.head.width_ratio, 0.55, 1.8)?;
    check_range("anatomy.head.depth_ratio", a.head.depth_ratio, 0.55, 1.8)?;
    check_range("anatomy.head.jaw_taper", a.head.jaw_taper, 0.2, 1.4)?;
    check_range("anatomy.head.snout_length", a.head.snout_length, 0.0, 1.8)?;
    check_range("anatomy.torso.shoulder_width_m", a.torso.shoulder_width_m, 0.10, 1.6)?;
    check_range("anatomy.torso.waist_width_m", a.torso.waist_width_m, 0.08, 1.6)?;
    check_range("anatomy.torso.pelvis_width_m", a.torso.pelvis_width_m, 0.08, 1.6)?;
    check_range("anatomy.torso.chest_depth_m", a.torso.chest_depth_m, 0.06, 1.4)?;
    check_range("anatomy.limbs.arm_length_ratio", a.limbs.arm_length_ratio, 0.18, 0.75)?;
    check_range("anatomy.limbs.leg_length_ratio", a.limbs.leg_length_ratio, 0.25, 0.72)?;
    check_range("anatomy.limbs.thickness_scale", a.limbs.thickness_scale, 0.45, 2.2)?;
    check_range("anatomy.limbs.tail_length_ratio", a.limbs.tail_length_ratio, 0.0, 1.6)?;

    if !spec.rig.required {
        return Err("[CHECK] CharacterSpecIr.rig.required must be true for articulated characters".into());
    }
    Ok(())
}

/// Interprets a natural-language description (English or Indonesian) into a validated,
/// continuous [`CharacterSpecIr`] without selecting a legacy predefined character template.
/// Rejects empty or non-descriptive inputs explicitly with `[CHECK]`.
pub fn interpret_prompt_to_character_spec(prompt: &str) -> Result<CharacterSpecIr, String> {
    let trimmed = prompt.trim();
    if trimmed.len() < 3 || !trimmed.chars().any(|c| c.is_alphabetic()) {
        return Err(
            "[CHECK] Character prompt is empty or lacks descriptive terms; provide species, build, or appearance details."
                .into(),
        );
    }
    let lower = trimmed.to_ascii_lowercase();
    let mut notes: Vec<String> = Vec::new();

    // 1. Species & skeletal topology detection
    let species = if lower.contains("quadruped")
        || lower.contains("wolf")
        || lower.contains("dog")
        || lower.contains("lion")
        || lower.contains("horse")
        || lower.contains("hound")
        || lower.contains("cat creature")
        || lower.contains("four-legged")
        || lower.contains("berkaki empat")
        || lower.contains("serigala")
    {
        SpeciesTopology::Quadruped
    } else if lower.contains("reptilian")
        || lower.contains("lizard")
        || lower.contains("dragonborn")
        || lower.contains("dracon")
        || lower.contains("kadal")
        || lower.contains("reptil")
    {
        SpeciesTopology::BipedReptilian
    } else if lower.contains("mechanical")
        || lower.contains("robot")
        || lower.contains("android")
        || lower.contains("mecha")
        || lower.contains("cyborg")
        || lower.contains("automaton")
    {
        SpeciesTopology::MechanicalBiped
    } else {
        SpeciesTopology::BipedHumanoid
    };

    // 2. Age, presentation, build, height, head ratio, posture, asymmetry
    let is_chibi = lower.contains("chibi") || lower.contains("mini") || lower.contains("super-deformed");
    let is_childlike = lower.contains("childlike") || lower.contains("young") || lower.contains("small fantasy");
    let is_elderly = lower.contains("elderly") || lower.contains("old ") || lower.contains("aged") || lower.contains("tua");
    let is_hunched = lower.contains("hunched") || lower.contains("stooped") || lower.contains("bungkuk");
    let is_tall = lower.contains("tall") || lower.contains("tinggi") || lower.contains("lanky");
    let is_short = lower.contains("short") || lower.contains("pendek") || lower.contains("compact");
    let is_muscular = lower.contains("muscular") || lower.contains("warrior") || lower.contains("berotot") || lower.contains("brawny");
    let is_heavyset = lower.contains("heavyset")
        || lower.contains("heavy")
        || lower.contains("broad")
        || lower.contains("stout")
        || lower.contains("gemuk")
        || lower.contains("besar");
    let is_slender = lower.contains("slender") || lower.contains("thin") || lower.contains("slim") || lower.contains("ramping") || lower.contains("kurus");
    let is_stylized = lower.contains("stylized") || lower.contains("anime") || lower.contains("illustration") || lower.contains("cel");
    let is_realistic = lower.contains("realistic") || lower.contains("realistis") || lower.contains("adult human");
    let is_asym = lower.contains("asymmetr") || lower.contains("one-shoulder") || lower.contains("one arm") || lower.contains("pauldron") || lower.contains("asimetris");

    let height_m: f64 = if species == SpeciesTopology::Quadruped {
        if is_short { 0.78 } else if is_tall { 1.32 } else { 1.02 }
    } else if is_chibi {
        0.92
    } else if is_childlike {
        1.22
    } else if is_tall {
        1.94
    } else if is_short && is_muscular {
        1.58
    } else if is_short {
        1.48
    } else if is_elderly {
        1.64
    } else if is_stylized {
        1.50
    } else {
        1.74
    };

    let head_to_body_ratio = if species == SpeciesTopology::Quadruped {
        3.6
    } else if is_chibi {
        2.6
    } else if is_childlike {
        4.3
    } else if is_stylized {
        4.9
    } else if is_tall && is_slender {
        7.6
    } else if is_realistic {
        7.3
    } else if is_short && is_muscular {
        5.8
    } else if is_elderly {
        6.5
    } else {
        6.3
    };

    let mut body_mass: f64 = 1.0;
    if is_heavyset {
        body_mass = 1.48;
    } else if is_muscular {
        body_mass = 1.24;
    } else if is_slender || is_elderly {
        body_mass = 0.76;
    }
    let muscularity = if is_muscular {
        0.92
    } else if is_heavyset {
        0.45
    } else if is_slender || is_elderly {
        0.12
    } else {
        0.28
    };
    let posture_hunch_deg = if is_hunched {
        20.0
    } else if is_elderly {
        13.0
    } else if species == SpeciesTopology::BipedReptilian {
        10.0
    } else {
        0.0
    };
    let asymmetry_x = if is_asym { 0.16 } else { 0.0 };

    let shoulder_width_m = match species {
        SpeciesTopology::Quadruped => height_m * 0.34 * body_mass.sqrt(),
        _ => {
            let base = height_m * 0.225;
            let mult = if is_muscular {
                1.26
            } else if is_heavyset {
                1.24
            } else if is_slender || is_elderly {
                0.86
            } else if is_chibi || is_childlike {
                0.84
            } else {
                1.0
            };
            (base * mult).clamp(0.16, 0.68)
        }
    };
    let waist_width_m = if is_heavyset {
        shoulder_width_m * 1.02
    } else if is_muscular {
        shoulder_width_m * 0.66
    } else if is_slender {
        shoulder_width_m * 0.64
    } else {
        shoulder_width_m * 0.74
    };
    let pelvis_width_m = if is_heavyset {
        shoulder_width_m * 1.06
    } else {
        (waist_width_m * 1.14).max(shoulder_width_m * 0.78)
    };
    let chest_depth_m = (shoulder_width_m * if is_heavyset { 0.74 } else if is_muscular { 0.64 } else { 0.54 }).clamp(0.10, 0.52);

    let leg_length_ratio = if species == SpeciesTopology::Quadruped {
        0.54
    } else if is_chibi {
        0.43
    } else if is_tall && is_slender {
        0.56
    } else if is_short {
        0.47
    } else {
        0.51
    };
    let arm_length_ratio = if is_tall && is_slender {
        0.48
    } else if is_chibi {
        0.38
    } else {
        0.44
    };
    let thickness_scale = if is_heavyset {
        1.42
    } else if is_muscular {
        1.28
    } else if is_slender || is_elderly {
        0.78
    } else {
        1.0
    };
    let tail_length_ratio = match species {
        SpeciesTopology::BipedReptilian => 0.72,
        SpeciesTopology::Quadruped => 0.62,
        _ => if lower.contains("tail") || lower.contains("ekor") { 0.55 } else { 0.0 },
    };

    // 3. Appearance, garments, palette & attachments derived from prompt words
    let mut palette = CharacterPaletteSpec::default();
    if species == SpeciesTopology::BipedReptilian {
        palette.skin = [0.24, 0.48, 0.30];
        palette.iris = [0.88, 0.62, 0.14];
        palette.hair = [0.16, 0.34, 0.22];
    } else if species == SpeciesTopology::Quadruped {
        palette.skin = [0.54, 0.44, 0.36];
        palette.hair = [0.38, 0.30, 0.24];
        palette.iris = [0.82, 0.58, 0.18];
    } else if species == SpeciesTopology::MechanicalBiped {
        palette.skin = [0.56, 0.60, 0.66];
        palette.primary_cloth = [0.34, 0.42, 0.54];
        palette.pants = [0.24, 0.28, 0.34];
        palette.iris = [0.14, 0.82, 0.96];
    }
    if is_elderly || lower.contains("grey hair") || lower.contains("gray hair") || lower.contains("uban") {
        palette.hair = [0.72, 0.73, 0.76];
    } else if lower.contains("blonde") || lower.contains("pirang") {
        palette.hair = [0.90, 0.72, 0.42];
    } else if lower.contains("silver") || lower.contains("perak") {
        palette.hair = [0.82, 0.84, 0.88];
    } else if lower.contains("red hair") || lower.contains("merah") && lower.contains("rambut") {
        palette.hair = [0.68, 0.22, 0.16];
    } else if lower.contains("blue hair") {
        palette.hair = [0.20, 0.40, 0.78];
    }
    if lower.contains("blue cloak") || lower.contains("blue cape") || lower.contains("jubah biru") {
        palette.cloak = [0.16, 0.32, 0.70];
    } else if lower.contains("green cloak") || lower.contains("jubah hijau") {
        palette.cloak = [0.16, 0.48, 0.28];
    }
    if lower.contains("emerald") || lower.contains("green tunic") || lower.contains("green dress") || lower.contains("hijau") {
        palette.primary_cloth = [0.16, 0.54, 0.44];
    } else if lower.contains("crimson") || lower.contains("red tunic") || lower.contains("red dress") || lower.contains("red armor") {
        palette.primary_cloth = [0.68, 0.18, 0.22];
    } else if lower.contains("blue tunic") || lower.contains("blue shirt") || lower.contains("blue armor") {
        palette.primary_cloth = [0.20, 0.38, 0.68];
    } else if lower.contains("armor") || lower.contains("knight") || lower.contains("warrior") {
        palette.primary_cloth = [0.50, 0.54, 0.62];
    }

    let mut garments = GarmentProfileSpec::default();
    if lower.contains("dress") || lower.contains("skirt") || lower.contains("robe") || lower.contains("tunic") || lower.contains("gaun") || lower.contains("rok") {
        garments.upper_hem_drop = 0.62;
        garments.upper_flare = 1.75;
        garments.hem_pleats = 8;
        garments.trimmed_hem = true;
        if lower.contains("dress") || lower.contains("skirt") || lower.contains("gaun") {
            garments.lower_bare_legs = true;
        }
    }
    if lower.contains("sleeve") || lower.contains("puff") || lower.contains("lengan") || lower.contains("layered") {
        garments.sleeve_volume = 1.45;
    }
    if lower.contains("armor") || lower.contains("knight") || species == SpeciesTopology::MechanicalBiped {
        garments.metallic_armor = true;
    }
    if lower.contains("belt") || lower.contains("sabuk") || lower.contains("layered") || lower.contains("warrior") {
        garments.waist_band = true;
    }
    if lower.contains("cloak") || lower.contains("cape") || lower.contains("jubah") || lower.contains("layered") {
        garments.draped_back_panel = true;
    }
    if lower.contains("boot") || lower.contains("sepatu") || lower.contains("layered") {
        garments.footwear_shaft_ratio = 0.58;
    }

    let mut hair = HairVolumeSpec::default();
    if species == SpeciesTopology::BipedHumanoid {
        if is_stylized || is_chibi || is_childlike {
            hair.front_strands = 5;
            hair.side_strands = true;
        }
        if lower.contains("long hair") || lower.contains("rambut panjang") {
            hair.back_length_ratio = 0.46;
        }
        if lower.contains("twin") || lower.contains("pigtail") || lower.contains("kepang") {
            hair.twisted_rear_strands = 2;
        }
        if lower.contains("crown") || lower.contains("wreath") || lower.contains("mahkota") {
            hair.crown_ring_nodes = 7;
            palette.accent_nodes = vec![
                [0.98, 0.96, 0.90],
                [0.96, 0.70, 0.24],
                [0.34, 0.76, 0.84],
                [0.95, 0.54, 0.62],
                [0.72, 0.54, 0.86],
            ];
        }
    } else {
        hair.volume = 0.0;
    }

    let mut attachments = Vec::new();
    if is_asym {
        attachments.push(EquipmentAttachmentSpec {
            id: "asym_shoulder_guard".into(),
            bone: "shoulder_r".into(),
            offset: [shoulder_width_m * 0.62, 0.0, 0.04],
            dims: [shoulder_width_m * 0.42, chest_depth_m * 0.72, shoulder_width_m * 0.34],
            material_slot: "metal".into(),
            shape: AttachmentShape::FacetedPlate,
        });
        attachments.push(EquipmentAttachmentSpec {
            id: "asym_hip_pack".into(),
            bone: "pelvis".into(),
            offset: [-pelvis_width_m * 0.66, -0.02, -0.04],
            dims: [pelvis_width_m * 0.36, chest_depth_m * 0.46, pelvis_width_m * 0.42],
            material_slot: "leather".into(),
            shape: AttachmentShape::RoundedVolume,
        });
    } else if lower.contains("pack") || lower.contains("pouch") || lower.contains("bag") || lower.contains("tas") || lower.contains("accessory") || lower.contains("accessories") {
        attachments.push(EquipmentAttachmentSpec {
            id: "hip_pack".into(),
            bone: "pelvis".into(),
            offset: [pelvis_width_m * 0.68, -0.02, -0.04],
            dims: [pelvis_width_m * 0.38, chest_depth_m * 0.48, pelvis_width_m * 0.44],
            material_slot: "leather".into(),
            shape: AttachmentShape::RoundedVolume,
        });
    }

    let mut style = VisualStyleSpec::default();
    if is_stylized || is_chibi || is_childlike {
        style.face_preset = "anchored_visage_stylized".to_string();
        style.outline_color = [0.24, 0.14, 0.11, 1.0];
        style.outline_width = 0.0036;
        style.normal_scale = 0.08;
    }

    // Surface explicit uncertainty if prompt is very brief / underspecified
    if trimmed.split_whitespace().count() <= 3 {
        notes.push(format!(
            "Underspecified prompt '{}': inferred neutral defaults for unspecified garments/build parameters.",
            trimmed
        ));
    }

    let spec = CharacterSpecIr {
        version: CHARACTER_SPEC_VERSION.to_string(),
        description: trimmed.to_string(),
        identity: CharacterIdentitySpec {
            species,
            presentation: if lower.contains("female") || lower.contains("woman") || lower.contains("girl") || lower.contains("wanita") {
                "feminine".into()
            } else if lower.contains("male") || lower.contains("man") || lower.contains("boy") || lower.contains("pria") {
                "masculine".into()
            } else {
                "neutral".into()
            },
            age_appearance: if is_elderly {
                "elderly".into()
            } else if is_childlike || is_chibi {
                "young".into()
            } else {
                "adult".into()
            },
            style: if is_realistic {
                "semi_realistic".into()
            } else if is_chibi {
                "chibi".into()
            } else {
                "stylized".into()
            },
        },
        anatomy: AnatomySpec {
            height_m,
            body_mass,
            muscularity,
            posture_hunch_deg,
            asymmetry_x,
            arm_abduction_deg: if is_stylized || is_chibi || is_childlike { 26.0 } else { 14.0 },
            head: HeadAnatomySpec {
                head_to_body_ratio,
                width_ratio: if is_chibi { 1.16 } else if is_stylized { 1.08 } else if is_elderly { 0.90 } else { 1.0 },
                depth_ratio: if species == SpeciesTopology::BipedReptilian || species == SpeciesTopology::Quadruped { 1.24 } else { 1.0 },
                jaw_taper: if is_elderly || is_slender { 0.62 } else if is_heavyset { 0.92 } else { 0.74 },
                snout_length: match species {
                    SpeciesTopology::BipedReptilian => 0.68,
                    SpeciesTopology::Quadruped => 0.78,
                    _ => 0.0,
                },
                cranial_crest: if species == SpeciesTopology::BipedReptilian { 0.35 } else { 0.0 },
            },
            torso: TorsoAnatomySpec {
                shoulder_width_m,
                waist_width_m,
                pelvis_width_m,
                chest_depth_m,
                spine_length_m: if species == SpeciesTopology::Quadruped { height_m * 1.12 } else { 0.0 },
            },
            limbs: LimbAnatomySpec {
                arm_length_ratio,
                leg_length_ratio,
                thickness_scale,
                hand_scale: if is_muscular { 1.15 } else { 1.0 },
                foot_scale: if species == SpeciesTopology::BipedReptilian { 1.25 } else { 1.0 },
                tail_length_ratio,
            },
        },
        appearance: AppearanceSpec {
            hair,
            garments,
            attachments,
            palette,
        },
        rig: AdaptiveRigSpec::default(),
        style,
        style_pack: None,
        uncertainty_notes: notes,
    };
    validate_character_spec(&spec)?;
    Ok(spec)
}

fn circle_prof(rx: f64, ry: f64, n: usize) -> Vec<[f64; 2]> {
    (0..n)
        .map(|i| {
            let a = 2.0 * PI * (i as f64) / (n as f64);
            [rx * a.cos(), ry * a.sin()]
        })
        .collect()
}

fn ell(z: f64, rx: f64, ry: f64, cx: f64, cy: f64) -> LoftSectionSpec {
    LoftSectionSpec::Ellipse {
        z,
        rx: rx.max(0.004),
        ry: ry.max(0.004),
        cx,
        cy,
    }
}

fn pleated_or_faceted_poly(
    z: f64,
    rx: f64,
    ry: f64,
    cx: f64,
    cy: f64,
    segs: usize,
    pleats: usize,
    pleat_depth: f64,
) -> LoftSectionSpec {
    let mut pts = Vec::with_capacity(segs);
    for i in 0..segs {
        let a = 2.0 * PI * (i as f64) / (segs as f64);
        let wave = if pleats > 0 {
            1.0 + pleat_depth * (a * (pleats as f64)).cos()
        } else {
            1.0
        };
        pts.push([cx + rx * wave * a.cos(), cy + ry * wave * a.sin()]);
    }
    LoftSectionSpec::Polygon { z, points: pts }
}

/// Compiles a validated [`CharacterSpecIr`] procedurally into Forma `ConstructionIr`,
/// adaptive `Rig-Lang` skeleton/bindings, and a Material Core JSON document.
pub fn compile_character_spec(
    spec: &CharacterSpecIr,
    object_id: &str,
) -> Result<CompiledCharacterSpec, String> {
    validate_character_spec(spec)?;
    match spec.identity.species {
        SpeciesTopology::Quadruped => compile_quadruped_spec(spec, object_id),
        SpeciesTopology::BipedHumanoid
        | SpeciesTopology::BipedReptilian
        | SpeciesTopology::MechanicalBiped => compile_biped_spec(spec, object_id),
    }
}

fn build_material_specs(spec: &CharacterSpecIr) -> BTreeMap<String, MaterialSpec> {
    let pal = &spec.appearance.palette;
    let is_mech = spec.identity.species == SpeciesTopology::MechanicalBiped
        || spec.appearance.garments.metallic_armor;
    let mut m = BTreeMap::new();
    let mut add = |name: &str, col: [f64; 3], met: f64, rgh: f64, ds: bool| {
        m.insert(
            name.to_string(),
            MaterialSpec {
                color: col,
                metallic: met,
                roughness: rgh,
                alpha: 1.0,
                double_sided: ds,
            },
        );
    };
    add(
        "skin",
        pal.skin,
        if spec.identity.species == SpeciesTopology::MechanicalBiped { 0.82 } else { 0.0 },
        if spec.identity.species == SpeciesTopology::MechanicalBiped { 0.28 } else { 0.78 },
        false,
    );
    add("eyes", pal.iris, 0.05, 0.14, false);
    add("hair", pal.hair, 0.02, 0.44, false);
    add("primary_cloth", pal.primary_cloth, if is_mech { 0.80 } else { 0.02 }, if is_mech { 0.26 } else { 0.84 }, false);
    add("secondary_cloth", pal.secondary_cloth, 0.01, 0.85, false);
    add("pants_cloth", pal.pants, if spec.identity.species == SpeciesTopology::MechanicalBiped { 0.76 } else { 0.02 }, 0.78, false);
    add("leather", pal.leather, 0.05, 0.56, false);
    add("metal", pal.metal, 0.88, 0.24, false);
    add("cloak_cloth", pal.cloak, 0.02, 0.84, true);
    for (idx, &ac) in pal.accent_nodes.iter().enumerate() {
        add(&format!("accent_{idx}"), ac, 0.04, 0.68, false);
    }
    m
}

fn build_material_core_doc(
    spec: &CharacterSpecIr,
    mat_bindings: &[(String, String)],
) -> String {
    let pal = &spec.appearance.palette;
    let c3 = |c: [f64; 3]| [c[0] as f32, c[1] as f32, c[2] as f32];
    let is_mech = spec.identity.species == SpeciesTopology::MechanicalBiped;
    let is_rept = spec.identity.species == SpeciesTopology::BipedReptilian;
    let skin_preset = if is_mech {
        "anisotropic_alloy"
    } else if is_rept {
        "dappled_organic"
    } else {
        "matte_subsurface"
    };
    let primary_preset = if is_mech || spec.appearance.garments.metallic_armor {
        "anisotropic_alloy"
    } else {
        "woven_plain"
    };

    let mut mc = serde_json::Map::new();
    if is_mech || is_rept || spec.identity.species == SpeciesTopology::Quadruped {
        mc.insert(
            "m_face".into(),
            serde_json::json!({ "preset": skin_preset, "params": { "base_color": c3(pal.skin) } }),
        );
    } else {
        mc.insert(
            "m_face".into(),
            serde_json::json!({
                "preset": spec.style.face_preset,
                "params": {
                    "base_color": c3(pal.skin),
                    "iris_color": c3(pal.iris),
                    "iris_dark": c3(pal.iris_dark),
                    "blush_color": c3(pal.blush)
                }
            }),
        );
    }
    mc.insert("m_skin".into(), serde_json::json!({ "preset": skin_preset, "params": { "base_color": c3(pal.skin) } }));
    mc.insert("m_eyes".into(), serde_json::json!({ "preset": "veined_mineral", "params": { "base_color": c3(pal.iris) } }));
    mc.insert("m_hair".into(), serde_json::json!({ "preset": "anisotropic_fiber", "params": { "base_color": c3(pal.hair) } }));
    mc.insert("m_primary_cloth".into(), serde_json::json!({ "preset": primary_preset, "params": { "base_color": c3(pal.primary_cloth) } }));
    mc.insert(
        "m_primary_bordered".into(),
        serde_json::json!({
            "preset": "woven_bordered",
            "params": { "base_color": c3(pal.primary_cloth), "accent_color": c3(pal.trim_accent) }
        }),
    );
    mc.insert("m_secondary_cloth".into(), serde_json::json!({ "preset": "woven_plain", "params": { "base_color": c3(pal.secondary_cloth) } }));
    mc.insert("m_pants".into(), serde_json::json!({ "preset": if is_mech { "anisotropic_alloy" } else { "woven_plain" }, "params": { "base_color": c3(pal.pants) } }));
    mc.insert("m_leather".into(), serde_json::json!({ "preset": "pebbled_hide", "params": { "base_color": c3(pal.leather) } }));
    mc.insert("m_metal".into(), serde_json::json!({ "preset": "anisotropic_alloy", "params": { "base_color": c3(pal.metal) } }));
    mc.insert("m_cloak".into(), serde_json::json!({ "preset": "draped_weave", "params": { "base_color": c3(pal.cloak) } }));
    for (idx, &ac) in pal.accent_nodes.iter().enumerate() {
        mc.insert(
            format!("m_accent_{idx}"),
            serde_json::json!({ "preset": "matte_subsurface", "params": { "base_color": c3(ac) } }),
        );
    }
    let binds: Vec<serde_json::Value> = mat_bindings
        .iter()
        .map(|(pid, mkey)| serde_json::json!({ "select": { "part": pid }, "material": mkey }))
        .collect();
    serde_json::json!({ "version": 1, "materials": mc, "bindings": binds }).to_string()
}

fn compile_biped_spec(
    spec: &CharacterSpecIr,
    object_id: &str,
) -> Result<CompiledCharacterSpec, String> {
    let a = &spec.anatomy;
    let h = a.height_m;
    let head_h = (h / a.head.head_to_body_ratio).clamp(0.10, h * 0.45);
    let body_h = (h - head_h).max(0.24);
    let is_mech = spec.identity.species == SpeciesTopology::MechanicalBiped;
    let is_rept = spec.identity.species == SpeciesTopology::BipedReptilian;
    let seg_torso = if is_mech { 8 } else { 14 };
    let seg_limb = if is_mech { 8 } else { 12 };

    // Continuous anatomical landmarks derived strictly from AnatomySpec
    let z_hip = body_h * a.limbs.leg_length_ratio;
    let z_ankle = (z_hip * 0.13).clamp(0.04, 0.12);
    let z_knee = z_ankle + (z_hip - z_ankle) * 0.49;
    let torso_span = (body_h - z_hip).max(0.18);
    let z_waist = z_hip + torso_span * 0.34;
    let z_chest = z_hip + torso_span * 0.64;
    let z_shoulder = z_hip + torso_span * 0.86;
    let z_neck_base = z_hip + torso_span * 0.90;
    let z_head_bot = body_h + head_h * 0.02;
    let z_head_top = h;

    // Forward spine hunch displacement (Forma -Y is front!)
    let hunch_rad = a.posture_hunch_deg.to_radians();
    let y_chest = -torso_span * 0.30 * hunch_rad.sin();
    let y_shoulder = -torso_span * 0.56 * hunch_rad.sin();
    let y_head = -torso_span * 0.72 * hunch_rad.sin();

    // Cross-section half-extents scaled by body_mass & muscularity
    let mass = a.body_mass;
    let musc = a.muscularity;
    let sh_rx = (a.torso.shoulder_width_m * 0.5 * (1.0 + 0.14 * musc)).clamp(0.08, 0.42);
    let waist_rx = (a.torso.waist_width_m * 0.5 * mass.powf(0.55)).clamp(0.06, 0.40);
    let hip_rx = (a.torso.pelvis_width_m * 0.5 * mass.powf(0.45)).clamp(0.07, 0.40);
    let chest_ry = (a.torso.chest_depth_m * 0.5 * mass.powf(0.42)).clamp(0.05, 0.34);
    let waist_ry = (chest_ry * (0.80 + 0.16 * (mass - 1.0).max(0.0))).clamp(0.045, 0.32);
    let hip_ry = (chest_ry * 0.92).clamp(0.05, 0.32);
    let head_rx = (head_h * 0.46 * a.head.width_ratio).clamp(0.055, 0.28);
    let head_ry = (head_h * 0.45 * a.head.depth_ratio).clamp(0.055, 0.28);
    let leg_x = hip_rx * 0.52;
    let leg_r = (body_h * 0.046 * a.limbs.thickness_scale * mass.powf(0.32)).clamp(0.020, 0.11);
    let arm_r = (leg_r * (0.72 + 0.14 * musc)).clamp(0.016, 0.09);
    let arm_len = body_h * a.limbs.arm_length_ratio;
    let arm_rad = a.arm_abduction_deg.to_radians();
    let asym = a.asymmetry_x;

    let ir_materials = build_material_specs(spec);
    let mut components: Vec<ComponentNode> = Vec::new();
    let mut rig_binds: Vec<String> = Vec::new();
    let mut mat_bindings: Vec<(String, String)> = Vec::new();
    let mut cloth_parts: Vec<(String, String)> = Vec::new();

    let mut push_part = |id: &str,
                         role: &str,
                         parent: Option<&str>,
                         geometry: GeometryIntent,
                         placement: SpatialRelation,
                         ir_mat: &str,
                         mc_mat: &str,
                         rig_group: &str,
                         bind_cmd: String| {
        components.push(ComponentNode {
            id: id.to_string(),
            role: role.to_string(),
            parent: parent.map(ToString::to_string),
            geometry,
            modifiers: vec![],
            placement,
            material: Some(ir_mat.to_string()),
            rig_group: Some(rig_group.to_string()),
        });
        rig_binds.push(bind_cmd);
        mat_bindings.push((id.to_string(), mc_mat.to_string()));
    };

    // 1. FEET (`foot_l`, `foot_r`)
    let foot_len = (head_rx * 0.88 * a.limbs.foot_scale).clamp(0.06, 0.20);
    let foot_w = (leg_r * 1.15 * a.limbs.foot_scale).clamp(0.03, 0.09);
    let boot_top = z_ankle + (z_knee - z_ankle) * spec.appearance.garments.footwear_shaft_ratio.clamp(0.12, 0.72);
    let foot_ir_mat = if is_mech { "metal" } else if is_rept { "skin" } else { "leather" };
    let foot_mc_mat = if is_mech { "m_metal" } else if is_rept { "m_skin" } else { "m_leather" };
    for (side, id, shin_b, foot_b) in [
        (-1.0, "foot_l", "shin_l", "foot_l"),
        (1.0, "foot_r", "shin_r", "foot_r"),
    ] {
        let fx = side * leg_x;
        push_part(
            id,
            "foot",
            None,
            GeometryIntent::Loft {
                sections: vec![
                    ell(0.0, foot_w * 1.06, foot_len * 1.04, fx, -foot_len * 0.28),
                    ell(0.025, foot_w * 1.08, foot_len * 1.06, fx, -foot_len * 0.28),
                    ell(z_ankle, leg_r * 1.08, leg_r * 1.14, fx, -0.005),
                    ell(boot_top, leg_r * 1.16, leg_r * 1.16, fx, 0.002),
                ],
                segments: Some(seg_limb),
                thickness: None,
                smooth: Some(!is_mech),
            },
            SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
            foot_ir_mat,
            foot_mc_mat,
            foot_b,
            format!("bind_auto(\"{id}\", bones=[\"{shin_b}\", \"{foot_b}\"])"),
        );
    }

    // 2. LEGS (`leg_l`, `leg_r`)
    let leg_ir = if spec.appearance.garments.lower_bare_legs || is_rept { "skin" } else { "pants_cloth" };
    let leg_mc = if spec.appearance.garments.lower_bare_legs || is_rept { "m_skin" } else { "m_pants" };
    for (side, id, foot_id, thigh_b, shin_b) in [
        (-1.0, "leg_l", "foot_l", "thigh_l", "shin_l"),
        (1.0, "leg_r", "foot_r", "thigh_r", "shin_r"),
    ] {
        let lx = side * leg_x;
        let z0 = (boot_top - 0.015).max(z_ankle * 0.8);
        push_part(
            id,
            "leg",
            Some(foot_id),
            GeometryIntent::Loft {
                sections: vec![
                    ell(z0, leg_r * 0.80, leg_r * 0.84, lx, 0.002),
                    ell(z_knee, leg_r * 0.94, leg_r * 0.96, lx, -0.002),
                    ell(0.5 * (z_knee + z_hip), leg_r * (1.16 + 0.14 * musc), leg_r * 1.20, lx, 0.002),
                    ell(z_hip + 0.015, leg_r * 1.24, leg_r * 1.26, lx, 0.0),
                ],
                segments: Some(seg_limb),
                thickness: None,
                smooth: Some(!is_mech),
            },
            SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
            leg_ir,
            leg_mc,
            thigh_b,
            format!("bind_auto(\"{id}\", bones=[\"{thigh_b}\", \"{shin_b}\"])"),
        );
    }

    // 3. PELVIS (`pants`)
    let pelvis_scale = if spec.appearance.garments.upper_hem_drop > 0.3 { 0.84 } else { 1.0 };
    push_part(
        "pants",
        "clothing",
        Some("leg_l"),
        GeometryIntent::Loft {
            sections: vec![
                ell(z_hip - 0.05, hip_rx * 0.94 * pelvis_scale, hip_ry * 0.90 * pelvis_scale, 0.0, 0.002),
                ell(z_hip + 0.01, hip_rx * 1.02 * pelvis_scale, hip_ry * 1.00 * pelvis_scale, 0.0, 0.002),
                ell(z_waist, waist_rx * 0.96 * pelvis_scale, waist_ry * 0.96 * pelvis_scale, 0.0, 0.0),
            ],
            segments: Some(seg_torso),
            thickness: None,
            smooth: Some(!is_mech),
        },
        SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
        if is_rept { "skin" } else { "pants_cloth" },
        if is_rept { "m_skin" } else { "m_pants" },
        "pelvis",
        "bind_auto(\"pants\", bones=[\"pelvis\", \"thigh_l\", \"thigh_r\"])".to_string(),
    );

    // 4. INNER TORSO (`torso` — anatomical volume with continuous hunch & muscle/mass profile)
    push_part(
        "torso",
        "torso",
        Some("pants"),
        GeometryIntent::Loft {
            sections: vec![
                ell(z_hip + 0.01, hip_rx * 0.80, hip_ry * 0.78, 0.0, 0.0),
                ell(z_waist, waist_rx * 0.84, waist_ry * 0.82, 0.0, y_chest * 0.35),
                ell(z_chest, sh_rx * 0.84, chest_ry * 0.90, 0.0, y_chest),
                ell(z_shoulder, sh_rx * 0.90, chest_ry * 0.88, 0.0, y_shoulder),
                ell(z_neck_base + 0.015, head_rx * 0.36, head_rx * 0.34, 0.0, y_shoulder * 1.08),
            ],
            segments: Some(seg_torso),
            thickness: None,
            smooth: Some(!is_mech),
        },
        SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
        "skin",
        "m_skin",
        "chest",
        "bind_gvb(\"torso\", bones=[\"pelvis\", \"spine\", \"chest\"], res=16)".to_string(),
    );

    // 5. PRIMARY UPPER GARMENT (`shirt` — fitted, armored, or flared/pleated hem)
    let g = &spec.appearance.garments;
    let shirt_mc = if g.trimmed_hem { "m_primary_bordered" } else { "m_primary_cloth" };
    let shirt_sections = if g.upper_hem_drop > 0.25 {
        let z_hem = (z_hip - (z_hip - z_knee) * g.upper_hem_drop.clamp(0.25, 0.85)).max(z_knee + 0.04);
        let flare = g.upper_flare.clamp(1.15, 2.4);
        let pleats = g.hem_pleats;
        vec![
            pleated_or_faceted_poly(z_hem, hip_rx * flare, hip_ry * flare * 0.96, 0.0, 0.004, 24, pleats, 0.05),
            pleated_or_faceted_poly(0.5 * (z_hem + z_waist), hip_rx * (0.72 * flare + 0.28), hip_ry * (0.72 * flare + 0.28), 0.0, 0.002, 24, pleats, 0.03),
            pleated_or_faceted_poly(z_waist, waist_rx * 1.06, waist_ry * 1.06, 0.0, y_chest * 0.35, 24, pleats, 0.01),
            pleated_or_faceted_poly(z_chest, sh_rx * 0.98, chest_ry * 1.08, 0.0, y_chest, 24, 0, 0.0),
            pleated_or_faceted_poly(z_shoulder, sh_rx * 1.06, chest_ry * 1.04, 0.0, y_shoulder, 24, 0, 0.0),
            pleated_or_faceted_poly(z_neck_base + 0.01, head_rx * 0.44, head_rx * 0.40, 0.0, y_shoulder * 1.08, 24, 0, 0.0),
        ]
    } else {
        vec![
            ell(z_hip - 0.015, hip_rx * 1.04, hip_ry * 1.04, 0.0, 0.002),
            ell(z_waist, waist_rx * 1.04, waist_ry * 1.04, 0.0, y_chest * 0.35),
            ell(z_chest, sh_rx * 0.98, chest_ry * 1.08, 0.0, y_chest),
            ell(z_shoulder, sh_rx * 1.08, chest_ry * 1.06, 0.0, y_shoulder),
            ell(z_neck_base + 0.015, head_rx * 0.44, head_rx * 0.40, 0.0, y_shoulder * 1.08),
        ]
    };
    push_part(
        "shirt",
        "clothing",
        Some("torso"),
        GeometryIntent::Loft {
            sections: shirt_sections,
            segments: Some(if is_mech { 8 } else { 16 }),
            thickness: None,
            smooth: Some(!is_mech),
        },
        SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
        if is_rept && !g.metallic_armor { "skin" } else { "primary_cloth" },
        if is_rept && !g.metallic_armor { "m_skin" } else { shirt_mc },
        "chest",
        "bind_auto(\"shirt\", bones=[\"pelvis\", \"spine\", \"chest\"])".to_string(),
    );

    // 6. ARMS & HANDS (`arm_l`, `arm_r`, `hand_l`, `hand_r`) with asymmetry & sleeve volume
    let arm_point = |side: f64, frac: f64| -> [f64; 3] {
        let side_scale = 1.0 + if side > 0.0 { asym } else { -asym * 0.4 };
        let sx = side * sh_rx * 0.96 * side_scale;
        let sz = z_shoulder - 0.01;
        let dx = side * arm_len * frac * arm_rad.sin();
        let dz = -arm_len * frac * arm_rad.cos();
        let dy = y_shoulder - 0.01 * frac;
        [sx + dx, dy, sz + dz]
    };
    for (side, arm_id, hand_id, sh_b, arm_b) in [
        (-1.0, "arm_l", "hand_l", "shoulder_l", "arm_l"),
        (1.0, "arm_r", "hand_r", "shoulder_r", "arm_r"),
    ] {
        let thick_side = arm_r * (1.0 + if side > 0.0 { asym * 0.85 } else { 0.0 });
        let p0 = arm_point(side, -0.04);
        let p1 = arm_point(side, 0.16);
        let p2 = arm_point(side, 0.50);
        let p3 = arm_point(side, 0.82);
        let p4 = arm_point(side, 1.00);
        push_part(
            arm_id,
            "arm",
            Some("torso"),
            GeometryIntent::Sweep {
                profile_2d: circle_prof(thick_side, thick_side * 1.02, if is_mech { 8 } else { 10 }),
                profiles: None,
                path_3d: vec![p0, p1, p2, p3, p4],
                scale_end: None,
                scales: Some(vec![
                    [0.0, 0.58],
                    [0.14, 1.12 + 0.14 * musc],
                    [0.50, 0.94],
                    [0.85, 0.80],
                    [1.0, 0.70],
                ]),
                twist_deg: None,
                closed: Some(false),
            },
            SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
            "skin",
            "m_skin",
            arm_b,
            format!("bind_auto(\"{arm_id}\", bones=[\"{sh_b}\", \"{arm_b}\"])"),
        );

        let w = p4;
        let dir_x = side * arm_rad.sin();
        let dir_z = -arm_rad.cos();
        let hand_len = (head_rx * 0.46 * a.limbs.hand_scale).clamp(0.05, 0.13);
        let palm_mid = [w[0] + dir_x * hand_len * 0.45, w[1] - 0.004, w[2] + dir_z * hand_len * 0.45];
        let palm_tip = [w[0] + dir_x * hand_len * 0.90, w[1] - 0.008, w[2] + dir_z * hand_len * 0.90];
        push_part(
            hand_id,
            "hand",
            Some(arm_id),
            GeometryIntent::Sweep {
                profile_2d: circle_prof(thick_side * 0.92, thick_side * 0.62, if is_mech { 8 } else { 10 }),
                profiles: None,
                path_3d: vec![w, palm_mid, palm_tip],
                scale_end: None,
                scales: Some(vec![[0.0, 0.86], [0.55, 1.08], [1.0, 0.54]]),
                twist_deg: None,
                closed: Some(false),
            },
            SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
            "skin",
            "m_skin",
            arm_b,
            format!("bind_rigid(\"{hand_id}\", \"{arm_b}\")"),
        );

        if g.sleeve_volume > 0.2 {
            let sfx = if side < 0.0 { "l" } else { "r" };
            let sid = format!("sleeve_layer_{sfx}");
            let sv = g.sleeve_volume.clamp(0.8, 2.0);
            push_part(
                &sid,
                "clothing",
                Some("shirt"),
                GeometryIntent::Sweep {
                    profile_2d: circle_prof(thick_side * 1.42, thick_side * 1.38, 12),
                    profiles: None,
                    path_3d: vec![
                        arm_point(side, 0.04),
                        arm_point(side, 0.44),
                        arm_point(side, 0.78),
                        arm_point(side, 0.92),
                    ],
                    scale_end: None,
                    scales: Some(vec![[0.0, 0.82], [0.50, sv], [0.84, sv * 1.06], [1.0, 0.72]]),
                    twist_deg: None,
                    closed: Some(false),
                },
                SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
                "secondary_cloth",
                "m_secondary_cloth",
                arm_b,
                format!("bind_auto(\"{sid}\", bones=[\"{sh_b}\", \"{arm_b}\"])"),
            );
        }
    }

    // 7. NECK, HEAD (variable shape / jaw taper / snout / crest), EYES
    let neck_r = (head_rx * 0.30 * mass.powf(0.25)).clamp(0.024, 0.085);
    push_part(
        "neck",
        "neck",
        Some("torso"),
        GeometryIntent::Loft {
            sections: vec![
                ell(z_neck_base - 0.01, neck_r * 1.12, neck_r * 1.08, 0.0, y_shoulder),
                ell(0.5 * (z_neck_base + z_head_bot + 0.02), neck_r * 0.96, neck_r * 0.96, 0.0, 0.5 * (y_shoulder + y_head)),
                ell(z_head_bot + head_h * 0.14, neck_r * 1.04, neck_r * 1.02, 0.0, y_head),
            ],
            segments: Some(seg_limb),
            thickness: None,
            smooth: Some(!is_mech),
        },
        SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
        "skin",
        "m_skin",
        "neck",
        "bind_rigid(\"neck\", \"neck\")".to_string(),
    );

    let jt = a.head.jaw_taper;
    let snout_shift = -head_ry * 0.35 * a.head.snout_length;
    push_part(
        "head",
        "head",
        Some("neck"),
        GeometryIntent::Loft {
            sections: vec![
                ell(z_head_bot, head_rx * 0.26 * jt, head_ry * 0.28, 0.0, y_head - head_ry * 0.14 + snout_shift),
                ell(z_head_bot + head_h * 0.16, head_rx * 0.72 * jt, head_ry * 0.74, 0.0, y_head - head_ry * 0.08 + snout_shift * 0.8),
                ell(z_head_bot + head_h * 0.40, head_rx * 0.98, head_ry * 0.98, 0.0, y_head - head_ry * 0.03 + snout_shift * 0.35),
                ell(z_head_bot + head_h * 0.65, head_rx * 0.96, head_ry * 0.98, 0.0, y_head),
                ell(z_head_bot + head_h * 0.88, head_rx * 0.72, head_ry * 0.76, 0.0, y_head + head_ry * 0.03),
                ell(z_head_top, head_rx * 0.22, head_ry * 0.24, 0.0, y_head + head_ry * 0.03),
            ],
            segments: Some(if is_mech { 8 } else { 18 }),
            thickness: None,
            smooth: Some(!is_mech),
        },
        SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
        "skin",
        "m_face",
        "head",
        "bind_rigid(\"head\", \"head\")".to_string(),
    );

    if a.head.snout_length > 0.2 {
        let sn_len = head_ry * a.head.snout_length;
        push_part(
            "cranial_snout",
            "head",
            Some("head"),
            GeometryIntent::Sweep {
                profile_2d: circle_prof(head_rx * 0.52, head_h * 0.20, 10),
                profiles: None,
                path_3d: vec![
                    [0.0, y_head - head_ry * 0.45, z_head_bot + head_h * 0.38],
                    [0.0, y_head - head_ry * 0.85 - sn_len * 0.5, z_head_bot + head_h * 0.34],
                    [0.0, y_head - head_ry * 0.95 - sn_len, z_head_bot + head_h * 0.30],
                ],
                scale_end: None,
                scales: Some(vec![[0.0, 1.0], [0.6, 0.78], [1.0, 0.45]]),
                twist_deg: None,
                closed: Some(false),
            },
            SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
            "skin",
            "m_skin",
            "head",
            "bind_rigid(\"cranial_snout\", \"head\")".to_string(),
        );
    }

    let eye_z = z_head_bot + head_h * 0.46;
    let eye_x = head_rx * 0.35;
    let eye_y = y_head - head_ry * if is_rept || is_mech { 0.86 } else { 0.62 };
    let eye_d = (head_rx * 0.16).clamp(0.015, 0.032);
    for (side, id, bone) in [(-1.0, "eye_l", "eye_l"), (1.0, "eye_r", "eye_r")] {
        push_part(
            id,
            "eye",
            Some("head"),
            GeometryIntent::Primitive {
                primitive: PrimitiveKind::Sphere,
                dims: [eye_d, eye_d * 0.9, eye_d],
                segments: Some(10),
            },
            SpatialRelation::Absolute { position: [side * eye_x, eye_y, eye_z] },
            "eyes",
            "m_eyes",
            bone,
            format!("bind_rigid(\"{id}\", \"{bone}\")"),
        );
    }

    // 8. HAIR / CRANIAL CREST (`hair`)
    let hv = spec.appearance.hair.volume;
    if hv > 0.05 {
        let hair_bot = (z_head_bot + head_h * (0.28 - spec.appearance.hair.back_length_ratio.clamp(0.0, 0.7))).max(z_chest);
        push_part(
            "hair",
            "hair",
            Some("head"),
            GeometryIntent::Loft {
                sections: vec![
                    ell(hair_bot, head_rx * 1.02 * hv, head_ry * 0.64 * hv, 0.0, y_head + head_ry * 0.52),
                    ell(z_head_bot + head_h * 0.56, head_rx * 1.10 * hv, head_ry * 0.94 * hv, 0.0, y_head + head_ry * 0.28),
                    ell(z_head_bot + head_h * 0.86, head_rx * 1.02 * hv, head_ry * 0.98 * hv, 0.0, y_head + head_ry * 0.14),
                    ell(z_head_top + head_h * 0.07 * hv, head_rx * 0.56 * hv, head_ry * 0.58 * hv, 0.0, y_head + head_ry * 0.06),
                    ell(z_head_top + head_h * 0.11 * hv, head_rx * 0.20 * hv, head_ry * 0.20 * hv, 0.0, y_head + head_ry * 0.04),
                ],
                segments: Some(16),
                thickness: None,
                smooth: Some(true),
            },
            SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
            "hair",
            "m_hair",
            "head",
            "bind_rigid(\"hair\", \"head\")".to_string(),
        );
        for bi in 0..spec.appearance.hair.front_strands.min(7) {
            let n = spec.appearance.hair.front_strands.min(7);
            let u = if n == 1 { 0.0 } else { (bi as f64 / (n - 1) as f64) * 2.0 - 1.0 };
            let ang = u * 0.68;
            let bid = format!("hair_front_{bi}");
            push_part(
                &bid,
                "hair",
                Some("hair"),
                GeometryIntent::Sweep {
                    profile_2d: circle_prof(head_rx * 0.26, head_rx * 0.10, 8),
                    profiles: None,
                    path_3d: vec![
                        [head_rx * 0.3 * ang.sin(), y_head - head_ry * 0.35 * ang.cos(), z_head_top + head_h * 0.04],
                        [head_rx * 0.96 * ang.sin(), y_head - head_ry * 1.02 * ang.cos(), z_head_bot + head_h * 0.82],
                        [head_rx * 0.98 * ang.sin(), y_head - head_ry * 1.03 * ang.cos(), z_head_bot + head_h * 0.60],
                    ],
                    scale_end: None,
                    scales: Some(vec![[0.0, 0.6], [0.45, 1.0], [1.0, 0.18]]),
                    twist_deg: None,
                    closed: Some(false),
                },
                SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
                "hair",
                "m_hair",
                "head",
                format!("bind_rigid(\"{bid}\", \"head\")"),
            );
        }
        if spec.appearance.hair.twisted_rear_strands >= 2 {
            for (side, tid) in [(-1.0, "hair_rear_l"), (1.0, "hair_rear_r")] {
                push_part(
                    tid,
                    "hair",
                    Some("hair"),
                    GeometryIntent::Sweep {
                        profile_2d: circle_prof(head_rx * 0.16, head_rx * 0.14, 6),
                        profiles: None,
                        path_3d: vec![
                            [side * head_rx * 0.92, y_head + head_ry * 0.36, z_head_bot + head_h * 0.40],
                            [side * head_rx * 1.32, y_head + head_ry * 0.28, z_head_bot - head_h * 0.10],
                            [side * head_rx * 1.62, y_head + head_ry * 0.14, z_head_bot - head_h * 0.22],
                        ],
                        scale_end: None,
                        scales: Some(vec![[0.0, 0.95], [0.55, 0.90], [1.0, 0.28]]),
                        twist_deg: Some(side * 360.0),
                        closed: Some(false),
                    },
                    SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
                    "hair",
                    "m_hair",
                    "head",
                    format!("bind_rigid(\"{tid}\", \"head\")"),
                );
            }
        }
    } else if a.head.cranial_crest > 0.05 || is_mech {
        push_part(
            "hair",
            "crest",
            Some("head"),
            GeometryIntent::Loft {
                sections: vec![
                    ell(z_head_bot + head_h * 0.65, head_rx * 0.22, head_ry * 0.92, 0.0, y_head + head_ry * 0.18),
                    ell(z_head_top + head_h * 0.18 * a.head.cranial_crest.max(0.2), head_rx * 0.10, head_ry * 0.72, 0.0, y_head + head_ry * 0.24),
                ],
                segments: Some(8),
                thickness: None,
                smooth: Some(false),
            },
            SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
            if is_mech { "metal" } else { "hair" },
            if is_mech { "m_metal" } else { "m_hair" },
            "head",
            "bind_rigid(\"hair\", \"head\")".to_string(),
        );
    }

    // 9. OPTIONAL TAIL (`tail` — reptilian / tailed bipeds)
    let has_tail = a.limbs.tail_length_ratio > 0.1;
    let tail_len = h * a.limbs.tail_length_ratio;
    if has_tail {
        push_part(
            "tail",
            "tail",
            Some("pants"),
            GeometryIntent::Sweep {
                profile_2d: circle_prof(hip_rx * 0.44, hip_ry * 0.44, 10),
                profiles: None,
                path_3d: vec![
                    [0.0, hip_ry * 0.65, z_hip + 0.02],
                    [0.0, hip_ry * 0.80 + tail_len * 0.38, z_hip - tail_len * 0.18],
                    [0.0, hip_ry * 0.80 + tail_len * 0.75, z_hip - tail_len * 0.26],
                    [0.0, hip_ry * 0.80 + tail_len, z_hip - tail_len * 0.14],
                ],
                scale_end: None,
                scales: Some(vec![[0.0, 1.0], [0.35, 0.76], [0.72, 0.46], [1.0, 0.14]]),
                twist_deg: None,
                closed: Some(false),
            },
            SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
            "skin",
            "m_skin",
            "tail_0",
            "bind_auto(\"tail\", bones=[\"pelvis\", \"tail_0\", \"tail_1\"])".to_string(),
        );
    }

    // 10. OPTIONAL WAIST BAND, DRAPED BACK PANEL (`cloak`), AND GENERIC EQUIPMENT ATTACHMENTS
    if g.waist_band {
        let bh = (body_h * 0.042).clamp(0.026, 0.055);
        push_part(
            "waist_band",
            "accessory",
            Some("shirt"),
            GeometryIntent::Loft {
                sections: vec![
                    ell(z_waist - bh * 0.5, waist_rx * 1.12, waist_ry * 1.14, 0.0, y_chest * 0.35),
                    ell(z_waist + bh * 0.5, waist_rx * 1.12, waist_ry * 1.14, 0.0, y_chest * 0.35),
                ],
                segments: Some(16),
                thickness: None,
                smooth: Some(true),
            },
            SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
            "leather",
            "m_leather",
            "spine",
            "bind_rigid(\"waist_band\", \"spine\")".to_string(),
        );
    }

    if g.draped_back_panel {
        let mut rows: Vec<Vec<[f64; 3]>> = Vec::with_capacity(6);
        let cloak_len = (z_shoulder - z_knee) * 0.88;
        for r in 0..6 {
            let v = r as f64 / 5.0;
            let z = z_shoulder - v * cloak_len;
            let half_w = sh_rx * (0.94 + v * 0.66);
            let base_y = y_shoulder + chest_ry * 1.28 + v * 0.14;
            let mut row = Vec::with_capacity(7);
            for c in 0..7 {
                let u = (c as f64 / 6.0) * 2.0 - 1.0;
                let back_arch = (1.0 - v) * (1.0 - u * u) * 0.016;
                let pleat = v * (u * PI * 2.0).cos() * 0.015;
                row.push([u * half_w, base_y + back_arch + pleat, z]);
            }
            rows.push(row);
        }
        push_part(
            "cloak",
            "cloth",
            Some("torso"),
            GeometryIntent::SurfaceSheet {
                grid_rows: rows,
                thickness: 0.012,
                wrap_u: Some(false),
                smooth: Some(true),
            },
            SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
            "cloak_cloth",
            "m_cloak",
            "chest",
            "bind_auto(\"cloak\", bones=[\"chest\", \"spine\"])".to_string(),
        );
        cloth_parts.push(("cloak".to_string(), "chest".to_string()));
    }

    for att in &spec.appearance.attachments {
        let anchor_z = match att.bone.as_str() {
            "head" => z_head_bot + head_h * 0.5,
            "shoulder_l" | "shoulder_r" | "chest" => z_shoulder,
            "spine" => z_waist,
            _ => z_hip,
        };
        let pos = [att.offset[0], att.offset[1], anchor_z + att.offset[2]];
        let prim = match att.shape {
            AttachmentShape::FacetedPlate => PrimitiveKind::Box,
            AttachmentShape::RoundedVolume | AttachmentShape::SweptBand => PrimitiveKind::Sphere,
        };
        let mc_slot = format!("m_{}", att.material_slot);
        push_part(
            &att.id,
            "accessory",
            Some("shirt"),
            GeometryIntent::Primitive {
                primitive: prim,
                dims: att.dims,
                segments: Some(12),
            },
            SpatialRelation::Absolute { position: pos },
            &att.material_slot,
            &mc_slot,
            &att.bone,
            format!("bind_rigid(\"{}\", \"{}\")", att.id, att.bone),
        );
    }

    // Adaptive Rig-Lang skeleton strictly derived from generated joint coordinates
    let sh_l = arm_point(-1.0, 0.0);
    let sh_r = arm_point(1.0, 0.0);
    let arm_l_end = arm_point(-1.0, 1.0);
    let arm_r_end = arm_point(1.0, 1.0);
    let mut rig_lines = vec![
        format!("bone(\"root\", head=(0, 0, 0), tail=(0, 0, {z_hip:.4}))"),
        format!("bone(\"pelvis\", parent=\"root\", head=(0, 0, {z_hip:.4}), tail=(0, {:.4}, {z_waist:.4}))", y_chest * 0.35),
        format!("bone(\"spine\", parent=\"pelvis\", head=(0, {:.4}, {z_waist:.4}), tail=(0, {y_chest:.4}, {z_chest:.4}))", y_chest * 0.35),
        format!("bone(\"chest\", parent=\"spine\", head=(0, {y_chest:.4}, {z_chest:.4}), tail=(0, {y_shoulder:.4}, {z_shoulder:.4}))"),
        format!("bone(\"neck\", parent=\"chest\", head=(0, {y_shoulder:.4}, {z_shoulder:.4}), tail=(0, {y_head:.4}, {z_head_bot:.4}))"),
        format!("bone(\"head\", parent=\"neck\", head=(0, {y_head:.4}, {z_head_bot:.4}), tail=(0, {y_head:.4}, {z_head_top:.4}))"),
        format!("bone(\"eye_l\", parent=\"head\", head=({:.4}, {:.4}, {:.4}), tail=({:.4}, {:.4}, {:.4}))", -eye_x, eye_y, eye_z, -eye_x, eye_y - 0.04, eye_z),
        format!("bone(\"eye_r\", parent=\"head\", head=({:.4}, {:.4}, {:.4}), tail=({:.4}, {:.4}, {:.4}))", eye_x, eye_y, eye_z, eye_x, eye_y - 0.04, eye_z),
        format!("bone(\"jaw\", parent=\"head\", head=(0, {:.4}, {:.4}), tail=(0, {:.4}, {:.4}))", y_head - head_ry * 0.35, z_head_bot + head_h * 0.22, y_head - head_ry * 0.85, z_head_bot + head_h * 0.18),
        format!("bone(\"shoulder_l\", parent=\"chest\", head=(0, {y_shoulder:.4}, {z_shoulder:.4}), tail=({:.4}, {:.4}, {:.4}))", sh_l[0], sh_l[1], sh_l[2]),
        format!("bone(\"arm_l\", parent=\"shoulder_l\", head=({:.4}, {:.4}, {:.4}), tail=({:.4}, {:.4}, {:.4}))", sh_l[0], sh_l[1], sh_l[2], arm_l_end[0], arm_l_end[1], arm_l_end[2]),
        format!("bone(\"shoulder_r\", parent=\"chest\", head=(0, {y_shoulder:.4}, {z_shoulder:.4}), tail=({:.4}, {:.4}, {:.4}))", sh_r[0], sh_r[1], sh_r[2]),
        format!("bone(\"arm_r\", parent=\"shoulder_r\", head=({:.4}, {:.4}, {:.4}), tail=({:.4}, {:.4}, {:.4}))", sh_r[0], sh_r[1], sh_r[2], arm_r_end[0], arm_r_end[1], arm_r_end[2]),
        format!("bone(\"thigh_l\", parent=\"pelvis\", head=({:.4}, 0, {z_hip:.4}), tail=({:.4}, 0, {z_knee:.4}))", -leg_x, -leg_x),
        format!("bone(\"shin_l\", parent=\"thigh_l\", head=({:.4}, 0, {z_knee:.4}), tail=({:.4}, 0, {z_ankle:.4}))", -leg_x, -leg_x),
        format!("bone(\"foot_l\", parent=\"shin_l\", head=({:.4}, 0, {z_ankle:.4}), tail=({:.4}, {:.4}, 0.02))", -leg_x, -leg_x, -foot_len),
        format!("bone(\"thigh_r\", parent=\"pelvis\", head=({:.4}, 0, {z_hip:.4}), tail=({:.4}, 0, {z_knee:.4}))", leg_x, leg_x),
        format!("bone(\"shin_r\", parent=\"thigh_r\", head=({:.4}, 0, {z_knee:.4}), tail=({:.4}, 0, {z_ankle:.4}))", leg_x, leg_x),
        format!("bone(\"foot_r\", parent=\"shin_r\", head=({:.4}, 0, {z_ankle:.4}), tail=({:.4}, {:.4}, 0.02))", leg_x, leg_x, -foot_len),
    ];
    if has_tail {
        rig_lines.push(format!(
            "bone(\"tail_0\", parent=\"pelvis\", head=(0, {:.4}, {:.4}), tail=(0, {:.4}, {:.4}))",
            hip_ry * 0.65, z_hip + 0.02, hip_ry * 0.80 + tail_len * 0.45, z_hip - tail_len * 0.20
        ));
        rig_lines.push(format!(
            "bone(\"tail_1\", parent=\"tail_0\", head=(0, {:.4}, {:.4}), tail=(0, {:.4}, {:.4}))",
            hip_ry * 0.80 + tail_len * 0.45, z_hip - tail_len * 0.20, hip_ry * 0.80 + tail_len, z_hip - tail_len * 0.14
        ));
    }
    rig_lines.extend(rig_binds);

    let ir = ConstructionIr {
        object_id: object_id.to_string(),
        description: if spec.description.is_empty() {
            "Generative biped character compiled from CharacterSpecIr".into()
        } else {
            spec.description.clone()
        },
        unit: "m".into(),
        overall_bounds: Some([(sh_rx * 4.2).max(0.5), (head_ry * 4.5 + tail_len).max(0.45), h + head_h * 0.15]),
        reference_hints: Some(ImageReferenceHints {
            bilateral_symmetry: asym.abs() < 1e-4,
            ..Default::default()
        }),
        materials: ir_materials,
        components,
        constraints: vec![],
    };

    Ok(CompiledCharacterSpec {
        ir,
        rig_script: rig_lines.join("\n"),
        material_doc: build_material_core_doc(spec, &mat_bindings),
        style: spec.style.clone(),
        cloth_parts,
    })
}

/// Procedural quadruped compiler (4 legs, horizontal spine, arched neck, snouted head, tail)
/// with an adaptive 17-bone quadruped skeleton in Rig Core — zero humanoid skeleton lock-in!
fn compile_quadruped_spec(
    spec: &CharacterSpecIr,
    object_id: &str,
) -> Result<CompiledCharacterSpec, String> {
    let a = &spec.anatomy;
    let h = a.height_m;
    let spine_len = if a.torso.spine_length_m > 0.1 {
        a.torso.spine_length_m
    } else {
        h * 1.12
    };
    let z_belly = h * a.limbs.leg_length_ratio.clamp(0.38, 0.62);
    let z_back = z_belly + a.torso.chest_depth_m.clamp(0.18, h * 0.45);
    let z_spine = 0.5 * (z_belly + z_back);
    let y_front = -spine_len * 0.44;
    let y_rear = spine_len * 0.44;
    let body_rx = (a.torso.shoulder_width_m * 0.5 * a.body_mass.powf(0.4)).clamp(0.10, 0.42);
    let body_rz = (0.5 * (z_back - z_belly)).clamp(0.08, 0.35);
    let leg_r = (body_rx * 0.34 * a.limbs.thickness_scale).clamp(0.025, 0.10);
    let head_r = (h / a.head.head_to_body_ratio * 0.48).clamp(0.07, 0.24);
    let z_head = z_back + head_r * 0.55;
    let y_head = y_front - head_r * 1.45;
    let tail_len = h * a.limbs.tail_length_ratio.max(0.45);

    let ir_materials = build_material_specs(spec);
    let mut components: Vec<ComponentNode> = Vec::new();
    let mut rig_binds: Vec<String> = Vec::new();
    let mut mat_bindings: Vec<(String, String)> = Vec::new();

    let mut push_part = |id: &str,
                         role: &str,
                         parent: Option<&str>,
                         geometry: GeometryIntent,
                         placement: SpatialRelation,
                         ir_mat: &str,
                         mc_mat: &str,
                         rig_group: &str,
                         bind_cmd: String| {
        components.push(ComponentNode {
            id: id.to_string(),
            role: role.to_string(),
            parent: parent.map(ToString::to_string),
            geometry,
            modifiers: vec![],
            placement,
            material: Some(ir_mat.to_string()),
            rig_group: Some(rig_group.to_string()),
        });
        rig_binds.push(bind_cmd);
        mat_bindings.push((id.to_string(), mc_mat.to_string()));
    };

    // 1. Horizontal barrel torso (`torso` via 3D Sweep along Y spine!)
    push_part(
        "torso",
        "torso",
        None,
        GeometryIntent::Sweep {
            profile_2d: circle_prof(body_rx, body_rz, 14),
            profiles: None,
            path_3d: vec![
                [0.0, y_rear + 0.04, z_spine],
                [0.0, y_rear * 0.4, z_spine + 0.02],
                [0.0, 0.0, z_spine],
                [0.0, y_front * 0.5, z_spine + 0.02],
                [0.0, y_front - 0.04, z_spine + 0.03],
            ],
            scale_end: None,
            scales: Some(vec![[0.0, 0.68], [0.22, 0.96], [0.55, 0.88], [0.85, 1.05], [1.0, 0.78]]),
            twist_deg: None,
            closed: Some(false),
        },
        SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
        "skin",
        "m_skin",
        "spine",
        "bind_auto(\"torso\", bones=[\"pelvis\", \"spine\", \"chest\"])".to_string(),
    );

    // 2. Four articulated legs + paws (`leg_fl`, `leg_fr`, `leg_bl`, `leg_br` + `foot_*`)
    let leg_specs = [
        ("leg_fl", "foot_fl", -body_rx * 0.72, y_front * 0.78, "upper_fl", "lower_fl", "chest"),
        ("leg_fr", "foot_fr", body_rx * 0.72, y_front * 0.78, "upper_fr", "lower_fr", "chest"),
        ("leg_bl", "foot_bl", -body_rx * 0.72, y_rear * 0.78, "upper_bl", "lower_bl", "pelvis"),
        ("leg_br", "foot_br", body_rx * 0.72, y_rear * 0.78, "upper_br", "lower_br", "pelvis"),
    ];
    let z_knee = z_spine * 0.48;
    for (lid, fid, lx, ly, ub, lb, _) in leg_specs {
        push_part(
            lid,
            "leg",
            Some("torso"),
            GeometryIntent::Loft {
                sections: vec![
                    ell(0.04, leg_r * 0.78, leg_r * 0.84, lx, ly - 0.01),
                    ell(z_knee, leg_r * 0.92, leg_r * 0.96, lx, ly + 0.01),
                    ell(z_spine, leg_r * 1.24, leg_r * 1.26, lx, ly),
                ],
                segments: Some(12),
                thickness: None,
                smooth: Some(true),
            },
            SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
            "skin",
            "m_skin",
            ub,
            format!("bind_auto(\"{lid}\", bones=[\"{ub}\", \"{lb}\"])"),
        );
        push_part(
            fid,
            "foot",
            Some(lid),
            GeometryIntent::Primitive {
                primitive: PrimitiveKind::Sphere,
                dims: [leg_r * 2.1, leg_r * 2.6, leg_r * 1.3],
                segments: Some(10),
            },
            SpatialRelation::Absolute { position: [lx, ly - leg_r * 0.45, leg_r * 0.65] },
            "leather",
            "m_leather",
            lb,
            format!("bind_rigid(\"{fid}\", \"{lb}\")"),
        );
    }

    // 3. Arched neck, snouted head, eyes, ears, and tail
    push_part(
        "neck",
        "neck",
        Some("torso"),
        GeometryIntent::Sweep {
            profile_2d: circle_prof(head_r * 0.66, head_r * 0.68, 12),
            profiles: None,
            path_3d: vec![
                [0.0, y_front, z_spine + 0.02],
                [0.0, 0.5 * (y_front + y_head), 0.5 * (z_spine + z_head)],
                [0.0, y_head + head_r * 0.4, z_head - head_r * 0.15],
            ],
            scale_end: None,
            scales: Some(vec![[0.0, 1.12], [0.5, 0.92], [1.0, 0.84]]),
            twist_deg: None,
            closed: Some(false),
        },
        SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
        "skin",
        "m_skin",
        "neck",
        "bind_rigid(\"neck\", \"neck\")".to_string(),
    );

    let snout_len = head_r * (0.9 + a.head.snout_length);
    push_part(
        "head",
        "head",
        Some("neck"),
        GeometryIntent::Sweep {
            profile_2d: circle_prof(head_r * 0.92, head_r * 0.84, 14),
            profiles: None,
            path_3d: vec![
                [0.0, y_head + head_r * 0.55, z_head],
                [0.0, y_head - head_r * 0.25, z_head - head_r * 0.05],
                [0.0, y_head - head_r * 0.55 - snout_len, z_head - head_r * 0.16],
            ],
            scale_end: None,
            scales: Some(vec![[0.0, 0.88], [0.42, 1.04], [1.0, 0.44]]),
            twist_deg: None,
            closed: Some(false),
        },
        SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
        "skin",
        "m_face",
        "head",
        "bind_rigid(\"head\", \"head\")".to_string(),
    );

    for (side, eid) in [(-1.0, "eye_l"), (1.0, "eye_r")] {
        push_part(
            eid,
            "eye",
            Some("head"),
            GeometryIntent::Primitive {
                primitive: PrimitiveKind::Sphere,
                dims: [head_r * 0.24, head_r * 0.22, head_r * 0.24],
                segments: Some(10),
            },
            SpatialRelation::Absolute {
                position: [side * head_r * 0.54, y_head - head_r * 0.55, z_head + head_r * 0.18],
            },
            "eyes",
            "m_eyes",
            "head",
            format!("bind_rigid(\"{eid}\", \"head\")"),
        );
    }

    push_part(
        "tail",
        "tail",
        Some("torso"),
        GeometryIntent::Sweep {
            profile_2d: circle_prof(leg_r * 0.72, leg_r * 0.72, 10),
            profiles: None,
            path_3d: vec![
                [0.0, y_rear, z_spine + 0.02],
                [0.0, y_rear + tail_len * 0.50, z_spine + tail_len * 0.12],
                [0.0, y_rear + tail_len, z_spine + tail_len * 0.24],
            ],
            scale_end: None,
            scales: Some(vec![[0.0, 1.0], [0.55, 0.66], [1.0, 0.22]]),
            twist_deg: None,
            closed: Some(false),
        },
        SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
        "hair",
        "m_hair",
        "tail_0",
        "bind_auto(\"tail\", bones=[\"pelvis\", \"tail_0\", \"tail_1\"])".to_string(),
    );

    // Adaptive 17-bone quadruped skeleton in Rig-Lang
    let mut rig_lines = vec![
        format!("bone(\"root\", head=(0, 0, 0), tail=(0, 0, {z_spine:.4}))"),
        format!("bone(\"pelvis\", parent=\"root\", head=(0, 0, {z_spine:.4}), tail=(0, {y_rear:.4}, {z_spine:.4}))"),
        format!("bone(\"spine\", parent=\"root\", head=(0, {y_rear:.4}, {z_spine:.4}), tail=(0, 0, {z_spine:.4}))"),
        format!("bone(\"chest\", parent=\"spine\", head=(0, 0, {z_spine:.4}), tail=(0, {y_front:.4}, {z_spine:.4}))"),
        format!("bone(\"neck\", parent=\"chest\", head=(0, {y_front:.4}, {z_spine:.4}), tail=(0, {y_head:.4}, {z_head:.4}))"),
        format!("bone(\"head\", parent=\"neck\", head=(0, {y_head:.4}, {z_head:.4}), tail=(0, {:.4}, {z_head:.4}))", y_head - snout_len),
        format!("bone(\"tail_0\", parent=\"pelvis\", head=(0, {y_rear:.4}, {z_spine:.4}), tail=(0, {:.4}, {:.4}))", y_rear + tail_len * 0.5, z_spine + tail_len * 0.12),
        format!("bone(\"tail_1\", parent=\"tail_0\", head=(0, {:.4}, {:.4}), tail=(0, {:.4}, {:.4}))", y_rear + tail_len * 0.5, z_spine + tail_len * 0.12, y_rear + tail_len, z_spine + tail_len * 0.24),
    ];
    for (_, _, lx, ly, ub, lb, parent_b) in leg_specs {
        rig_lines.push(format!(
            "bone(\"{ub}\", parent=\"{parent_b}\", head=({lx:.4}, {ly:.4}, {z_spine:.4}), tail=({lx:.4}, {ly:.4}, {z_knee:.4}))"
        ));
        rig_lines.push(format!(
            "bone(\"{lb}\", parent=\"{ub}\", head=({lx:.4}, {ly:.4}, {z_knee:.4}), tail=({lx:.4}, {ly:.4}, 0.02))"
        ));
    }
    rig_lines.extend(rig_binds);

    let ir = ConstructionIr {
        object_id: object_id.to_string(),
        description: if spec.description.is_empty() {
            "Generative quadruped creature compiled from CharacterSpecIr".into()
        } else {
            spec.description.clone()
        },
        unit: "m".into(),
        overall_bounds: Some([(body_rx * 3.0).max(0.5), spine_len + snout_len + tail_len, z_head + head_r]),
        reference_hints: Some(ImageReferenceHints {
            bilateral_symmetry: true,
            ..Default::default()
        }),
        materials: ir_materials,
        components,
        constraints: vec![],
    };

    Ok(CompiledCharacterSpec {
        ir,
        rig_script: rig_lines.join("\n"),
        material_doc: build_material_core_doc(spec, &mat_bindings),
        style: spec.style.clone(),
        cloth_parts: Vec::new(),
    })
}
