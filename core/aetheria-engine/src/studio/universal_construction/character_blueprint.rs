//! Data-Driven Parametric Character Blueprint Compiler (`character_blueprint.rs`).
//!
//! Strictly adheres to `docs/CONSTRUCTION.md` & `docs/FORMA.md`:
//! - **Construction** owns semantic decomposition, proportions, garments, hair, accessories,
//!   and visual style parameters — all driven from external serializable JSON (`CharacterBlueprintSpec`).
//! - **Forma** executes 100% of geometry creation via `ConstructionIr` (`Loft`, `Sweep`,
//!   `SurfaceSheet`, `Primitive`) — zero secondary mesh kernel and zero hardcoded character geometry.
//! - **Rig Core** consumes the synthesized `Rig-Lang` script matched dynamically to body proportions.
//! - **Material Core** consumes the synthesized JSON material document referencing data-driven presets.

use crate::studio::universal_construction::{
    ComponentNode, ConstructionIr, GeometryIntent, ImageReferenceHints, LoftSectionSpec,
    MaterialSpec, PrimitiveKind, SpatialRelation,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::f64::consts::PI;

const PRESET_STYLIZED_ADVENTURER: &str =
    include_str!("../../../presets/characters/stylized_adventurer.json");
const PRESET_CHIBI_ADVENTURER: &str =
    include_str!("../../../presets/characters/chibi_adventurer.json");
const PRESET_CANONICAL_HUMANOID: &str =
    include_str!("../../../presets/characters/canonical_humanoid.json");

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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BodyProportionSpec {
    /// Total character height in meters (e.g. 1.42 stylized, 0.85 chibi, 1.76 heroic).
    #[serde(default = "default_height_m")]
    pub height_m: f64,
    /// Height expressed in head units (e.g. 2.6 chibi, 4.7 stylized anime, 6.6 heroic).
    #[serde(default = "default_head_ratio")]
    pub head_ratio: f64,
    #[serde(default = "default_one")]
    pub head_width_scale: f64,
    #[serde(default = "default_one")]
    pub cheek_fullness: f64,
    #[serde(default = "default_one")]
    pub shoulder_width_scale: f64,
    #[serde(default = "default_one")]
    pub waist_scale: f64,
    #[serde(default = "default_one")]
    pub leg_slenderness: f64,
    /// Expressive A-pose arm abduction angle in degrees (0 = straight down, 25..35 = stylized A-pose).
    #[serde(default = "default_arm_pose_deg")]
    pub arm_pose_deg: f64,
    #[serde(default)]
    pub ears: bool,
    #[serde(default)]
    pub hand_fingers: bool,
}

fn default_height_m() -> f64 {
    1.50
}
fn default_head_ratio() -> f64 {
    5.0
}
fn default_one() -> f64 {
    1.0
}
fn default_arm_pose_deg() -> f64 {
    24.0
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HairBackStyle {
    ShortBob,
    LongFlow,
    TwinBraids,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HeadpieceStyle {
    None,
    FlowerCrown,
    RibbonBand,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HairStyleSpec {
    #[serde(default = "default_one")]
    pub volume: f64,
    #[serde(default = "default_bang_count")]
    pub bang_count: usize,
    #[serde(default = "default_bang_length")]
    pub bang_length: f64,
    #[serde(default)]
    pub side_locks: bool,
    #[serde(default = "default_back_style")]
    pub back_style: HairBackStyle,
    #[serde(default = "default_headpiece")]
    pub headpiece: HeadpieceStyle,
    #[serde(default = "default_flower_count")]
    pub flower_count: usize,
}

fn default_bang_count() -> usize {
    5
}
fn default_bang_length() -> f64 {
    0.42
}
fn default_back_style() -> HairBackStyle {
    HairBackStyle::ShortBob
}
fn default_headpiece() -> HeadpieceStyle {
    HeadpieceStyle::None
}
fn default_flower_count() -> usize {
    7
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TorsoGarmentStyle {
    FittedTunic,
    ALineDress,
    ArmorPlate,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SleeveStyle {
    None,
    ShortCap,
    PuffSleeves,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LowerGarmentStyle {
    Pants,
    BareLegs,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FootwearStyle {
    SimpleBoots,
    LacedBoots,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutfitSpec {
    #[serde(default = "default_torso_style")]
    pub torso_style: TorsoGarmentStyle,
    #[serde(default = "default_sleeve_style")]
    pub sleeve_style: SleeveStyle,
    #[serde(default = "default_lower_style")]
    pub lower_style: LowerGarmentStyle,
    #[serde(default = "default_footwear_style")]
    pub footwear: FootwearStyle,
    #[serde(default)]
    pub inner_collar: bool,
    #[serde(default)]
    pub waist_belt: bool,
    #[serde(default)]
    pub crossbody_satchel: bool,
    #[serde(default)]
    pub hip_scabbard: bool,
    #[serde(default)]
    pub back_cloak: bool,
    #[serde(default = "default_skirt_flare")]
    pub skirt_flare: f64,
    #[serde(default = "default_pleat_count")]
    pub pleat_count: usize,
    #[serde(default)]
    pub embroidered_trim: bool,
}

fn default_torso_style() -> TorsoGarmentStyle {
    TorsoGarmentStyle::FittedTunic
}
fn default_sleeve_style() -> SleeveStyle {
    SleeveStyle::None
}
fn default_lower_style() -> LowerGarmentStyle {
    LowerGarmentStyle::Pants
}
fn default_footwear_style() -> FootwearStyle {
    FootwearStyle::SimpleBoots
}
fn default_skirt_flare() -> f64 {
    1.75
}
fn default_pleat_count() -> usize {
    8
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
    pub ribbon: [f64; 3],
    pub cloak: [f64; 3],
    pub pants: [f64; 3],
    #[serde(default = "default_flower_palette")]
    pub flower_colors: Vec<[f64; 3]>,
}

fn default_flower_palette() -> Vec<[f64; 3]> {
    vec![
        [0.98, 0.96, 0.90],
        [0.98, 0.72, 0.24],
        [0.36, 0.76, 0.86],
        [0.95, 0.56, 0.62],
        [0.74, 0.56, 0.88],
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterBlueprintSpec {
    pub archetype_id: String,
    #[serde(default)]
    pub description: String,
    pub proportions: BodyProportionSpec,
    pub hair: HairStyleSpec,
    pub outfit: OutfitSpec,
    pub palette: CharacterPaletteSpec,
    #[serde(default)]
    pub style: VisualStyleSpec,
}

#[derive(Debug, Clone)]
pub struct CompiledCharacterBlueprint {
    pub ir: ConstructionIr,
    pub rig_script: String,
    pub material_doc: String,
    pub style: VisualStyleSpec,
    pub cloth_parts: Vec<(String, String)>,
}

/// Loads a built-in data-driven character archetype JSON by name.
pub fn load_builtin_archetype(name: &str) -> Result<CharacterBlueprintSpec, String> {
    let key = name.trim().to_ascii_lowercase();
    let raw = match key.as_str() {
        "stylized_adventurer" | "stylized" | "storybook" | "anime_adventurer" => {
            PRESET_STYLIZED_ADVENTURER
        }
        "chibi_adventurer" | "chibi" => PRESET_CHIBI_ADVENTURER,
        "canonical_humanoid" | "canonical" | "humanoid" | "knight" | "default" => {
            PRESET_CANONICAL_HUMANOID
        }
        other => {
            return Err(format!(
                "[CHECK] Unknown character archetype '{other}'. Built-ins: stylized_adventurer, chibi_adventurer, canonical_humanoid"
            ));
        }
    };
    serde_json::from_str(raw)
        .map_err(|e| format!("[CHECK] Failed to parse archetype JSON '{key}': {e}"))
}

pub fn builtin_archetype_names() -> &'static [&'static str] {
    &["stylized_adventurer", "chibi_adventurer", "canonical_humanoid"]
}

/// Compiles a declarative [`CharacterBlueprintSpec`] into pure `ConstructionIr` (executed by Forma),
/// proportional `Rig-Lang` script (executed by Rig Core), and `Material Core` JSON document.
pub fn compile_character_blueprint(
    spec: &CharacterBlueprintSpec,
    object_id: &str,
) -> Result<CompiledCharacterBlueprint, String> {
    let p = &spec.proportions;
    let h = p.height_m.clamp(0.45, 2.6);
    let head_ratio = p.head_ratio.clamp(2.2, 8.5);
    let head_h = h / head_ratio;
    let body_h = (h - head_h).max(0.20);
    let is_chibi = head_ratio < 3.4;

    // Proportional anatomical vertical landmarks (Forma Z-up)
    let z_ankle = body_h * if is_chibi { 0.085 } else { 0.068 };
    let z_knee = body_h * if is_chibi { 0.26 } else { 0.295 };
    let z_hip = body_h * if is_chibi { 0.44 } else { 0.515 };
    let z_waist = body_h * if is_chibi { 0.64 } else { 0.685 };
    let z_chest = body_h * 0.82;
    let z_shoulder = body_h * 0.915;
    let z_neck_base = body_h * 0.935;
    let z_head_bot = body_h + head_h * 0.02;
    let z_head_top = h;

    // Proportional widths/depths
    let head_rx = head_h * 0.50 * p.head_width_scale.clamp(0.75, 1.35);
    let head_ry = head_h * 0.46;
    let sh_half = (head_rx * 1.18 * p.shoulder_width_scale.clamp(0.7, 1.4))
        .max(body_h * 0.115)
        .min(body_h * 0.24);
    let waist_rx = sh_half * 0.68 * p.waist_scale.clamp(0.65, 1.35);
    let waist_ry = waist_rx * 0.66;
    let hip_rx = sh_half * 0.86;
    let hip_ry = hip_rx * 0.68;
    let leg_x = hip_rx * 0.50;
    let leg_r = (body_h * 0.044 / p.leg_slenderness.clamp(0.65, 1.45)).clamp(0.022, 0.085);
    let arm_r = (leg_r * 0.72).clamp(0.018, 0.055);
    let arm_len = (z_shoulder - z_hip) * if is_chibi { 0.92 } else { 1.04 };
    let arm_deg = p.arm_pose_deg.clamp(0.0, 55.0);
    let arm_rad = arm_deg.to_radians();

    // Helper builders for ConstructionIr
    let ell = |z: f64, rx: f64, ry: f64, cx: f64, cy: f64| LoftSectionSpec::Ellipse {
        z,
        rx: rx.max(0.004),
        ry: ry.max(0.004),
        cx,
        cy,
    };
    let pleated_poly = |z: f64, rx: f64, ry: f64, cx: f64, cy: f64, segs: usize, pleats: usize, depth: f64| {
        let mut pts = Vec::with_capacity(segs);
        for i in 0..segs {
            let a = 2.0 * PI * (i as f64) / (segs as f64);
            let wave = if pleats > 0 {
                1.0 + depth * (a * (pleats as f64)).cos()
            } else {
                1.0
            };
            pts.push([cx + rx * wave * a.cos(), cy + ry * wave * a.sin()]);
        }
        LoftSectionSpec::Polygon { z, points: pts }
    };
    let circle_prof = |rx: f64, ry: f64, n: usize| -> Vec<[f64; 2]> {
        (0..n)
            .map(|i| {
                let a = 2.0 * PI * (i as f64) / (n as f64);
                [rx * a.cos(), ry * a.sin()]
            })
            .collect()
    };

    // Material specs in Forma IR
    let pal = &spec.palette;
    let mut ir_materials = BTreeMap::new();
    let mut add_mat = |name: &str, col: [f64; 3], met: f64, rgh: f64, ds: bool| {
        ir_materials.insert(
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
    add_mat("skin", pal.skin, 0.0, 0.78, false);
    add_mat("eyes", pal.iris, 0.05, 0.14, false);
    add_mat("hair", pal.hair, 0.02, 0.42, false);
    add_mat(
        "primary_cloth",
        pal.primary_cloth,
        if spec.outfit.torso_style == TorsoGarmentStyle::ArmorPlate {
            0.78
        } else {
            0.02
        },
        if spec.outfit.torso_style == TorsoGarmentStyle::ArmorPlate {
            0.28
        } else {
            0.84
        },
        false,
    );
    add_mat("secondary_cloth", pal.secondary_cloth, 0.01, 0.85, false);
    add_mat("pants_cloth", pal.pants, 0.02, 0.84, false);
    add_mat("leather", pal.leather, 0.05, 0.56, false);
    add_mat("metal", pal.metal, 0.88, 0.24, false);
    add_mat("ribbon", pal.ribbon, 0.04, 0.65, false);
    add_mat("cloak_cloth", pal.cloak, 0.02, 0.84, true);
    add_mat("foliage", [0.24, 0.52, 0.26], 0.02, 0.76, false);
    add_mat("flower_center", [0.96, 0.78, 0.20], 0.04, 0.62, false);
    for (idx, &fc) in pal.flower_colors.iter().enumerate() {
        add_mat(&format!("flower_{idx}"), fc, 0.02, 0.72, false);
    }

    let mut components: Vec<ComponentNode> = Vec::new();
    let mut part_bindings: Vec<(String, String, String)> = Vec::new(); // (part_id, bind_mode, bones_spec)
    let mut mat_bindings: Vec<(String, String)> = Vec::new(); // (part_id, mat_key)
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
        part_bindings.push((id.to_string(), rig_group.to_string(), bind_cmd));
        mat_bindings.push((id.to_string(), mc_mat.to_string()));
    };

    // 1. FEET / BOOTS (`foot_l`, `foot_r`)
    let boot_shaft_top = match spec.outfit.footwear {
        FootwearStyle::LacedBoots => z_ankle + (z_knee - z_ankle) * 0.62,
        FootwearStyle::SimpleBoots => z_ankle + (z_knee - z_ankle) * 0.18,
    };
    let foot_len = (head_rx * 0.76).clamp(0.055, 0.12);
    let foot_w = (leg_r * 1.18).clamp(0.032, 0.058);
    for (side, id, bone) in [(-1.0, "foot_l", "foot_l"), (1.0, "foot_r", "foot_r")] {
        let fx = side * leg_x;
        let sections = match spec.outfit.footwear {
            FootwearStyle::LacedBoots => vec![
                ell(0.0, foot_w * 1.08, foot_len * 1.04, fx, -foot_len * 0.30),
                ell(0.022, foot_w * 1.10, foot_len * 1.06, fx, -foot_len * 0.30),
                ell(0.048, foot_w * 0.98, foot_len * 0.92, fx, -foot_len * 0.22),
                ell(z_ankle * 1.15, leg_r * 1.12, leg_r * 1.18, fx, -0.005),
                ell(boot_shaft_top * 0.72, leg_r * 1.24, leg_r * 1.26, fx, 0.002),
                ell(boot_shaft_top, leg_r * 1.38, leg_r * 1.38, fx, 0.003),
            ],
            FootwearStyle::SimpleBoots => vec![
                ell(0.0, foot_w, foot_len, fx, -foot_len * 0.26),
                ell(0.032, foot_w * 1.02, foot_len * 1.02, fx, -foot_len * 0.28),
                ell(z_ankle, leg_r * 1.05, leg_r * 1.15, fx, -0.006),
                ell(boot_shaft_top, leg_r * 1.06, leg_r * 1.08, fx, 0.002),
            ],
        };
        push_part(
            id,
            "foot",
            None,
            GeometryIntent::Loft {
                sections,
                segments: Some(14),
                thickness: None,
                smooth: Some(true),
            },
            SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
            "leather",
            "m_leather",
            bone,
            format!("bind_auto(\"{id}\", bones=[\"{}\", \"{bone}\"])", if side < 0.0 { "shin_l" } else { "shin_r" }),
        );
    }

    // 2. LEGS (`leg_l`, `leg_r`)
    let leg_mat_ir = match spec.outfit.lower_style {
        LowerGarmentStyle::Pants => "pants_cloth",
        LowerGarmentStyle::BareLegs => "skin",
    };
    let leg_mat_mc = match spec.outfit.lower_style {
        LowerGarmentStyle::Pants => "m_pants",
        LowerGarmentStyle::BareLegs => "m_skin",
    };
    for (side, id, foot_id, thigh_b, shin_b) in [
        (-1.0, "leg_l", "foot_l", "thigh_l", "shin_l"),
        (1.0, "leg_r", "foot_r", "thigh_r", "shin_r"),
    ] {
        let lx = side * leg_x;
        let z0 = (boot_shaft_top - 0.02).max(z_ankle * 0.8);
        push_part(
            id,
            "leg",
            Some(foot_id),
            GeometryIntent::Loft {
                sections: vec![
                    ell(z0, leg_r * 0.78, leg_r * 0.82, lx, 0.002),
                    ell(z_knee, leg_r * 0.90, leg_r * 0.94, lx, -0.002),
                    ell(0.5 * (z_knee + z_hip), leg_r * 1.14, leg_r * 1.18, lx, 0.002),
                    ell(z_hip + 0.015, leg_r * 1.24, leg_r * 1.26, lx, 0.0),
                ],
                segments: Some(12),
                thickness: None,
                smooth: Some(true),
            },
            SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
            leg_mat_ir,
            leg_mat_mc,
            thigh_b,
            format!("bind_auto(\"{id}\", bones=[\"{thigh_b}\", \"{shin_b}\"])"),
        );
    }

    // 3. PELVIS / PANTS (`pants`)
    let pants_mat_ir = match spec.outfit.lower_style {
        LowerGarmentStyle::Pants => "pants_cloth",
        LowerGarmentStyle::BareLegs => "primary_cloth",
    };
    let pants_mat_mc = match spec.outfit.lower_style {
        LowerGarmentStyle::Pants => "m_pants",
        LowerGarmentStyle::BareLegs => "m_primary_cloth",
    };
    let pelvis_scale = if spec.outfit.torso_style == TorsoGarmentStyle::ALineDress {
        0.82
    } else {
        1.0
    };
    push_part(
        "pants",
        "clothing",
        Some("leg_l"),
        GeometryIntent::Loft {
            sections: vec![
                ell(z_hip - 0.055, hip_rx * 0.92 * pelvis_scale, hip_ry * 0.88 * pelvis_scale, 0.0, 0.002),
                ell(z_hip + 0.01, hip_rx * 1.02 * pelvis_scale, hip_ry * 1.00 * pelvis_scale, 0.0, 0.002),
                ell(z_waist, waist_rx * 0.96 * pelvis_scale, waist_ry * 0.96 * pelvis_scale, 0.0, 0.0),
            ],
            segments: Some(14),
            thickness: None,
            smooth: Some(true),
        },
        SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
        pants_mat_ir,
        pants_mat_mc,
        "pelvis",
        "bind_auto(\"pants\", bones=[\"pelvis\", \"thigh_l\", \"thigh_r\"])".to_string(),
    );

    // 4. INNER ANATOMICAL TORSO (`torso` — always present for MVC Hullyeah conditioning)
    push_part(
        "torso",
        "torso",
        Some("pants"),
        GeometryIntent::Loft {
            sections: vec![
                ell(z_hip + 0.01, hip_rx * 0.78, hip_ry * 0.76, 0.0, 0.0),
                ell(z_waist, waist_rx * 0.80, waist_ry * 0.78, 0.0, 0.0),
                ell(z_chest, sh_half * 0.82, waist_ry * 0.94, 0.0, 0.0),
                ell(z_shoulder, sh_half * 0.88, waist_ry * 0.92, 0.0, 0.0),
                ell(z_neck_base + 0.015, head_rx * 0.34, head_rx * 0.32, 0.0, 0.0),
            ],
            segments: Some(14),
            thickness: None,
            smooth: Some(true),
        },
        SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
        "skin",
        "m_skin",
        "chest",
        "bind_gvb(\"torso\", bones=[\"pelvis\", \"spine\", \"chest\"], res=16)".to_string(),
    );

    // 5. PRIMARY TORSO GARMENT (`shirt` — FittedTunic, ArmorPlate, or Pleated A-Line Dress!)
    let shirt_mc = if spec.outfit.embroidered_trim {
        "m_primary_bordered"
    } else {
        "m_primary_cloth"
    };
    let shirt_sections = match spec.outfit.torso_style {
        TorsoGarmentStyle::ALineDress => {
            let z_hem = z_knee + (z_hip - z_knee) * 0.34;
            let flare = spec.outfit.skirt_flare.clamp(1.2, 2.5);
            let pleats = spec.outfit.pleat_count;
            let hem_rx = hip_rx * flare;
            let hem_ry = hip_ry * (flare * 0.96);
            vec![
                pleated_poly(z_hem, hem_rx, hem_ry, 0.0, 0.004, 24, pleats, 0.055),
                pleated_poly(
                    z_hem + (z_waist - z_hem) * 0.38,
                    hem_rx * 0.84,
                    hem_ry * 0.84,
                    0.0,
                    0.002,
                    24,
                    pleats,
                    0.042,
                ),
                pleated_poly(
                    z_hem + (z_waist - z_hem) * 0.74,
                    hip_rx * 1.14,
                    hip_ry * 1.12,
                    0.0,
                    0.001,
                    24,
                    pleats,
                    0.025,
                ),
                pleated_poly(z_waist, waist_rx * 1.05, waist_ry * 1.05, 0.0, 0.0, 24, pleats, 0.008),
                pleated_poly(z_chest, sh_half * 0.96, waist_ry * 1.14, 0.0, 0.0, 24, 0, 0.0),
                pleated_poly(z_shoulder, sh_half * 1.05, waist_ry * 1.12, 0.0, 0.0, 24, 0, 0.0),
                pleated_poly(
                    z_neck_base + 0.005,
                    head_rx * 0.44,
                    head_rx * 0.40,
                    0.0,
                    0.0,
                    24,
                    0,
                    0.0,
                ),
            ]
        }
        TorsoGarmentStyle::FittedTunic | TorsoGarmentStyle::ArmorPlate => vec![
            ell(z_hip - 0.015, hip_rx * 1.04, hip_ry * 1.04, 0.0, 0.002),
            ell(z_waist, waist_rx * 1.02, waist_ry * 1.02, 0.0, 0.0),
            ell(z_chest, sh_half * 0.96, waist_ry * 1.14, 0.0, 0.0),
            ell(z_shoulder, sh_half * 1.06, waist_ry * 1.12, 0.0, 0.0),
            ell(z_neck_base + 0.015, head_rx * 0.44, head_rx * 0.40, 0.0, 0.0),
        ],
    };
    push_part(
        "shirt",
        "clothing",
        Some("torso"),
        GeometryIntent::Loft {
            sections: shirt_sections,
            segments: Some(16),
            thickness: None,
            smooth: Some(true),
        },
        SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
        "primary_cloth",
        shirt_mc,
        "chest",
        "bind_auto(\"shirt\", bones=[\"pelvis\", \"spine\", \"chest\"])".to_string(),
    );

    // Optional inner cream blouse collar
    if spec.outfit.inner_collar {
        push_part(
            "inner_collar",
            "clothing",
            Some("shirt"),
            GeometryIntent::Loft {
                sections: vec![
                    ell(z_shoulder - 0.03, sh_half * 0.62, waist_ry * 0.82, 0.0, -0.008),
                    ell(z_neck_base + 0.015, head_rx * 0.40, head_rx * 0.38, 0.0, -0.004),
                    ell(z_neck_base + 0.048, head_rx * 0.36, head_rx * 0.35, 0.0, -0.002),
                ],
                segments: Some(18),
                thickness: None,
                smooth: Some(true),
            },
            SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
            "secondary_cloth",
            "m_secondary_cloth",
            "chest",
            "bind_rigid(\"inner_collar\", \"chest\")".to_string(),
        );
    }

    // 6. ARMS & HANDS (`arm_l`, `arm_r`, `hand_l`, `hand_r`) in expressive A-pose + optional sleeves
    let arm_point = |side: f64, frac: f64| -> [f64; 3] {
        let sx = side * (sh_half * 0.96);
        let sz = z_shoulder - 0.01;
        let dx = side * arm_len * frac * arm_rad.sin();
        let dz = -arm_len * frac * arm_rad.cos();
        let dy = -0.008 * frac;
        [sx + dx, dy, sz + dz]
    };

    for (side, arm_id, hand_id, sh_b, arm_b) in [
        (-1.0, "arm_l", "hand_l", "shoulder_l", "arm_l"),
        (1.0, "arm_r", "hand_r", "shoulder_r", "arm_r"),
    ] {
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
                profile_2d: circle_prof(arm_r, arm_r * 1.02, 10),
                profiles: None,
                path_3d: vec![p0, p1, p2, p3, p4],
                scale_end: None,
                scales: Some(vec![
                    [0.0, 0.55],
                    [0.14, 1.12],
                    [0.50, 0.92],
                    [0.85, 0.78],
                    [1.0, 0.68],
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

        // Palm + splayed fingers or smooth stylized mitten-hand
        let w = p4;
        let dir_x = side * arm_rad.sin();
        let dir_z = -arm_rad.cos();
        let hand_len = (head_rx * 0.44).clamp(0.048, 0.095);
        let palm_mid = [w[0] + dir_x * hand_len * 0.45, w[1] - 0.004, w[2] + dir_z * hand_len * 0.45];
        let palm_tip = [w[0] + dir_x * hand_len * 0.88, w[1] - 0.008, w[2] + dir_z * hand_len * 0.88];
        let palm_prof = if p.hand_fingers {
            circle_prof(arm_r * 0.76, arm_r * 0.44, 10)
        } else {
            circle_prof(arm_r * 1.04, arm_r * 0.76, 10)
        };
        let palm_scales = if p.hand_fingers {
            vec![[0.0, 0.85], [0.55, 1.05], [1.0, 0.52]]
        } else {
            vec![[0.0, 0.88], [0.55, 1.14], [1.0, 0.60]]
        };
        push_part(
            hand_id,
            "hand",
            Some(arm_id),
            GeometryIntent::Sweep {
                profile_2d: palm_prof,
                profiles: None,
                path_3d: vec![w, palm_mid, palm_tip],
                scale_end: None,
                scales: Some(palm_scales),
                twist_deg: None,
                closed: Some(false),
            },
            SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
            "skin",
            "m_skin",
            arm_b,
            format!("bind_rigid(\"{hand_id}\", \"{arm_b}\")"),
        );

        if p.hand_fingers {
            let finger_r = (arm_r * 0.21).clamp(0.0045, 0.009);
            let finger_specs = [
                ("thumb", -0.58, 0.52, 0.38),
                ("idx", -0.22, 0.72, 0.74),
                ("mid", 0.02, 0.82, 0.80),
                ("ring", 0.24, 0.74, 0.74),
                ("pinky", 0.46, 0.58, 0.62),
            ];
            for (fname, spread, flen_mul, start_frac) in finger_specs {
                let f_id = format!("{hand_id}_{fname}");
                let base = [
                    w[0] + dir_x * hand_len * start_frac + side * spread * hand_len * 0.22,
                    w[1] - 0.006,
                    w[2] + dir_z * hand_len * start_frac,
                ];
                let ang = arm_rad + spread * 0.48;
                let fx_d = side * ang.sin();
                let fz_d = -ang.cos();
                let flen = hand_len * flen_mul;
                let fmid = [base[0] + fx_d * flen * 0.55, base[1] - 0.004, base[2] + fz_d * flen * 0.55];
                let ftip = [base[0] + fx_d * flen, base[1] - 0.008, base[2] + fz_d * flen];
                push_part(
                    &f_id,
                    "hand",
                    Some(hand_id),
                    GeometryIntent::Sweep {
                        profile_2d: circle_prof(finger_r, finger_r * 0.92, 8),
                        profiles: None,
                        path_3d: vec![base, fmid, ftip],
                        scale_end: None,
                        scales: Some(vec![[0.0, 1.0], [0.65, 0.82], [1.0, 0.35]]),
                        twist_deg: None,
                        closed: Some(false),
                    },
                    SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
                    "skin",
                    "m_skin",
                    arm_b,
                    format!("bind_rigid(\"{f_id}\", \"{arm_b}\")"),
                );
            }
        }

        // Layered Sleeves (ShortCap or PuffSleeves: green short cap + voluminous cream puff + brown cuff)
        match spec.outfit.sleeve_style {
            SleeveStyle::ShortCap | SleeveStyle::PuffSleeves => {
                let cap_id = format!("sleeve_cap_{}", if side < 0.0 { "l" } else { "r" });
                push_part(
                    &cap_id,
                    "clothing",
                    Some("shirt"),
                    GeometryIntent::Sweep {
                        profile_2d: circle_prof(arm_r * 1.48, arm_r * 1.48, 16),
                        profiles: None,
                        path_3d: vec![
                            arm_point(side, -0.06),
                            arm_point(side, 0.16),
                            arm_point(side, 0.38),
                        ],
                        scale_end: None,
                        scales: Some(vec![[0.0, 0.72], [0.45, 1.15], [1.0, 1.38]]),
                        twist_deg: None,
                        closed: Some(false),
                    },
                    SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
                    "primary_cloth",
                    shirt_mc,
                    arm_b,
                    format!("bind_auto(\"{cap_id}\", bones=[\"chest\", \"{sh_b}\", \"{arm_b}\"])"),
                );

                if spec.outfit.sleeve_style == SleeveStyle::PuffSleeves {
                    let puff_id = format!("puff_sleeve_{}", if side < 0.0 { "l" } else { "r" });
                    push_part(
                        &puff_id,
                        "clothing",
                        Some(&cap_id),
                        GeometryIntent::Sweep {
                            profile_2d: circle_prof(arm_r * 1.65, arm_r * 1.55, 18),
                            profiles: None,
                            path_3d: vec![
                                arm_point(side, 0.30),
                                arm_point(side, 0.56),
                                arm_point(side, 0.78),
                                arm_point(side, 0.90),
                            ],
                            scale_end: None,
                            scales: Some(vec![
                                [0.0, 0.78],
                                [0.46, 1.38],
                                [0.80, 1.52],
                                [1.0, 0.68],
                            ]),
                            twist_deg: None,
                            closed: Some(false),
                        },
                        SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
                        "secondary_cloth",
                        "m_secondary_cloth",
                        arm_b,
                        format!("bind_auto(\"{puff_id}\", bones=[\"{sh_b}\", \"{arm_b}\"])"),
                    );

                    let cuff_id = format!("cuff_{}", if side < 0.0 { "l" } else { "r" });
                    push_part(
                        &cuff_id,
                        "clothing",
                        Some(&puff_id),
                        GeometryIntent::Sweep {
                            profile_2d: circle_prof(arm_r * 1.25, arm_r * 1.25, 14),
                            profiles: None,
                            path_3d: vec![
                                arm_point(side, 0.84),
                                arm_point(side, 0.92),
                                arm_point(side, 1.00),
                            ],
                            scale_end: None,
                            scales: Some(vec![[0.0, 1.14], [0.5, 1.02], [1.0, 0.94]]),
                            twist_deg: None,
                            closed: Some(false),
                        },
                        SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
                        "leather",
                        "m_leather",
                        arm_b,
                        format!("bind_rigid(\"{cuff_id}\", \"{arm_b}\")"),
                    );
                }
            }
            SleeveStyle::None => {}
        }
    }

    // 7. NECK, SCULPTED STYLIZED HEAD, EYES, OPTIONAL EARS
    let neck_r = (head_rx * 0.28).clamp(0.024, 0.054);
    push_part(
        "neck",
        "neck",
        Some("torso"),
        GeometryIntent::Loft {
            sections: vec![
                ell(z_neck_base - 0.01, neck_r * 1.12, neck_r * 1.08, 0.0, 0.002),
                ell(0.5 * (z_neck_base + z_head_bot + 0.02), neck_r * 0.96, neck_r * 0.96, 0.0, 0.0),
                ell(z_head_bot + head_h * 0.14, neck_r * 1.04, neck_r * 1.02, 0.0, 0.0),
            ],
            segments: Some(16),
            thickness: None,
            smooth: Some(true),
        },
        SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
        "skin",
        "m_skin",
        "neck",
        "bind_rigid(\"neck\", \"neck\")".to_string(),
    );

    let cf = p.cheek_fullness.clamp(0.82, 1.28);
    push_part(
        "head",
        "head",
        Some("neck"),
        GeometryIntent::Loft {
            sections: vec![
                ell(z_head_bot, head_rx * 0.22, head_ry * 0.22, 0.0, -head_ry * 0.12),
                ell(z_head_bot + head_h * 0.12, head_rx * 0.60 * cf, head_ry * 0.58 * cf, 0.0, -head_ry * 0.08),
                ell(z_head_bot + head_h * 0.26, head_rx * 0.88 * cf, head_ry * 0.84, 0.0, -head_ry * 0.05),
                ell(z_head_bot + head_h * 0.42, head_rx * 0.99 * cf, head_ry * 0.96, 0.0, -head_ry * 0.02),
                ell(z_head_bot + head_h * 0.60, head_rx * 0.98, head_ry * 0.98, 0.0, 0.0),
                ell(z_head_bot + head_h * 0.80, head_rx * 0.86, head_ry * 0.90, 0.0, head_ry * 0.03),
                ell(z_head_bot + head_h * 0.93, head_rx * 0.52, head_ry * 0.54, 0.0, head_ry * 0.04),
                ell(z_head_top, head_rx * 0.20, head_ry * 0.20, 0.0, head_ry * 0.03),
            ],
            segments: Some(18),
            thickness: None,
            smooth: Some(true),
        },
        SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
        "skin",
        "m_face",
        "head",
        "bind_rigid(\"head\", \"head\")".to_string(),
    );

    // Embedded eyeball parts (preserve gaze/blink articulation without poking through face_sdf)
    let eye_z = z_head_bot + head_h * 0.45;
    let eye_x = head_rx * 0.34;
    let eye_y = -head_ry * 0.62;
    let eye_d = (head_rx * 0.16).clamp(0.016, 0.028);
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
            SpatialRelation::Absolute {
                position: [side * eye_x, eye_y, eye_z],
            },
            "eyes",
            "m_eyes",
            bone,
            format!("bind_rigid(\"{id}\", \"{bone}\")"),
        );
    }

    if p.ears {
        let ear_r = head_rx * 0.20;
        for (side, id) in [(-1.0, "ear_l"), (1.0, "ear_r")] {
            push_part(
                id,
                "ear",
                Some("head"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Sphere,
                    dims: [ear_r * 0.95, ear_r * 0.62, ear_r * 1.15],
                    segments: Some(12),
                },
                SpatialRelation::Absolute {
                    position: [side * head_rx * 0.98 * cf, head_ry * 0.04, z_head_bot + head_h * 0.38],
                },
                "skin",
                "m_skin",
                "head",
                format!("bind_rigid(\"{id}\", \"head\")"),
            );
        }
    }

    // 8. MULTI-MODULE HAIR (`hair` base cap + curved bangs + side locks + twin braids + flower crown)
    let hv = spec.hair.volume.clamp(0.85, 1.35);
    let hair_bot_z = match spec.hair.back_style {
        HairBackStyle::LongFlow => z_shoulder - body_h * 0.12,
        HairBackStyle::ShortBob | HairBackStyle::TwinBraids => z_head_bot + head_h * 0.06,
    };
    push_part(
        "hair",
        "hair",
        Some("head"),
        GeometryIntent::Loft {
            sections: vec![
                ell(hair_bot_z, head_rx * 1.02 * hv, head_ry * 0.62 * hv, 0.0, head_ry * 0.56),
                ell(z_head_bot + head_h * 0.36, head_rx * 1.10 * hv, head_ry * 0.82 * hv, 0.0, head_ry * 0.42),
                ell(z_head_bot + head_h * 0.64, head_rx * 1.12 * hv, head_ry * 0.96 * hv, 0.0, head_ry * 0.28),
                ell(z_head_bot + head_h * 0.86, head_rx * 1.02 * hv, head_ry * 0.98 * hv, 0.0, head_ry * 0.16),
                ell(z_head_top + head_h * 0.06 * hv, head_rx * 0.64 * hv, head_ry * 0.64 * hv, 0.0, head_ry * 0.08),
                ell(z_head_top + head_h * 0.11 * hv, head_rx * 0.22 * hv, head_ry * 0.22 * hv, 0.0, head_ry * 0.05),
            ],
            segments: Some(18),
            thickness: None,
            smooth: Some(true),
        },
        SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
        "hair",
        "m_hair",
        "head",
        "bind_rigid(\"hair\", \"head\")".to_string(),
    );

    // Layered curved front bangs (Sweep)
    let bang_n = spec.hair.bang_count.min(9);
    if bang_n > 0 {
        let bang_len_z = head_h * spec.hair.bang_length.clamp(0.22, 0.56);
        let bang_w = (head_rx * 0.34).clamp(0.018, 0.055);
        let bang_t = (bang_w * 0.36).clamp(0.008, 0.022);
        for bi in 0..bang_n {
            let u = if bang_n == 1 {
                0.0
            } else {
                (bi as f64 / (bang_n - 1) as f64) * 2.0 - 1.0
            };
            let ang = u * 0.72; // radians across forehead
            let length_mod = 1.0 - 0.14 * (u.abs() - 0.35).abs() + if bi % 2 == 0 { 0.05 } else { -0.05 };
            let tip_z = (z_head_top - bang_len_z * length_mod).max(z_head_bot + head_h * 0.48);
            let r_outer = head_rx * 1.06 * hv;
            let ry_outer = head_ry * 1.06 * hv;
            let bx0 = r_outer * 0.28 * ang.sin();
            let by0 = -ry_outer * 0.35 * ang.cos();
            let bz0 = z_head_top + head_h * 0.06;
            let bx1 = r_outer * 0.88 * ang.sin();
            let by1 = -ry_outer * 0.96 * ang.cos();
            let bz1 = z_head_bot + head_h * 0.84;
            let bx2 = r_outer * 1.03 * ang.sin();
            let by2 = -ry_outer * 1.05 * ang.cos();
            let bz2 = 0.5 * (bz1 + tip_z);
            let bx3 = r_outer * 0.98 * (ang * 0.92).sin();
            let by3 = -ry_outer * 1.02 * (ang * 0.92).cos();
            let bz3 = tip_z;

            let bid = format!("hair_bang_{bi}");
            push_part(
                &bid,
                "hair",
                Some("hair"),
                GeometryIntent::Sweep {
                    profile_2d: circle_prof(bang_w, bang_t, 10),
                    profiles: None,
                    path_3d: vec![[bx0, by0, bz0], [bx1, by1, bz1], [bx2, by2, bz2], [bx3, by3, bz3]],
                    scale_end: None,
                    scales: Some(vec![[0.0, 0.55], [0.35, 1.05], [0.76, 0.72], [1.0, 0.16]]),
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
    }

    // Cheek-framing side locks (Sweep)
    if spec.hair.side_locks {
        let lock_r = (head_rx * 0.22).clamp(0.016, 0.040);
        for (side, lid) in [(-1.0, "hair_sidelock_l"), (1.0, "hair_sidelock_r")] {
            push_part(
                lid,
                "hair",
                Some("hair"),
                GeometryIntent::Sweep {
                    profile_2d: circle_prof(lock_r, lock_r * 0.65, 10),
                    profiles: None,
                    path_3d: vec![
                        [side * head_rx * 0.72, -head_ry * 0.22, z_head_bot + head_h * 0.86],
                        [side * head_rx * 1.08, -head_ry * 0.36, z_head_bot + head_h * 0.54],
                        [side * head_rx * 1.06, -head_ry * 0.26, z_head_bot + head_h * 0.20],
                        [side * head_rx * 0.86, -head_ry * 0.20, z_head_bot - head_h * 0.12],
                    ],
                    scale_end: None,
                    scales: Some(vec![[0.0, 0.65], [0.38, 1.10], [0.80, 0.85], [1.0, 0.24]]),
                    twist_deg: None,
                    closed: Some(false),
                },
                SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
                "hair",
                "m_hair",
                "head",
                format!("bind_rigid(\"{lid}\", \"head\")"),
            );
        }
    }

    // Twin Braids + Ribbon Ties (Sweep with helical twist & scalloped silhouette)
    if spec.hair.back_style == HairBackStyle::TwinBraids {
        let braid_r = (head_rx * 0.18).clamp(0.015, 0.036);
        let braid_prof = vec![
            [braid_r, 0.0],
            [braid_r * 0.55, braid_r * 0.78],
            [-braid_r * 0.55, braid_r * 0.78],
            [-braid_r, 0.0],
            [-braid_r * 0.55, -braid_r * 0.78],
            [braid_r * 0.55, -braid_r * 0.78],
        ];
        for (side, bid, rid) in [
            (-1.0, "hair_braid_l", "hair_ribbon_l"),
            (1.0, "hair_braid_r", "hair_ribbon_r"),
        ] {
            let p_tip = [
                side * (head_rx * 1.62),
                head_ry * 0.18,
                z_head_bot - head_h * 0.22,
            ];
            let p_end = [
                side * (head_rx * 1.82),
                head_ry * 0.06,
                z_head_bot - head_h * 0.12,
            ];
            push_part(
                bid,
                "hair",
                Some("hair"),
                GeometryIntent::Sweep {
                    profile_2d: braid_prof.clone(),
                    profiles: None,
                    path_3d: vec![
                        [side * head_rx * 0.92, head_ry * 0.36, z_head_bot + head_h * 0.40],
                        [side * head_rx * 1.18, head_ry * 0.34, z_head_bot + head_h * 0.12],
                        [side * head_rx * 1.40, head_ry * 0.28, z_head_bot - head_h * 0.12],
                        p_tip,
                        p_end,
                    ],
                    scale_end: None,
                    scales: Some(vec![
                        [0.0, 0.95],
                        [0.35, 1.05],
                        [0.68, 0.85],
                        [0.86, 0.55],
                        [1.0, 0.25],
                    ]),
                    twist_deg: Some(side * 420.0),
                    closed: Some(false),
                },
                SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
                "hair",
                "m_hair",
                "head",
                format!("bind_rigid(\"{bid}\", \"head\")"),
            );

            // Cute ribbon knot near braid tip
            let rib_s = (braid_r * 1.55).clamp(0.022, 0.050);
            push_part(
                rid,
                "accessory",
                Some(bid),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Sphere,
                    dims: [rib_s * 1.4, rib_s * 0.85, rib_s * 1.1],
                    segments: Some(10),
                },
                SpatialRelation::Absolute { position: p_tip },
                "ribbon",
                "m_ribbon",
                "head",
                format!("bind_rigid(\"{rid}\", \"head\")"),
            );
        }
    }

    // Flower Crown / Ribbon Band Headpiece
    if spec.hair.headpiece == HeadpieceStyle::FlowerCrown {
        let crown_z = z_head_bot + head_h * 0.86;
        let crown_rx = head_rx * 1.16 * hv;
        let crown_ry = head_ry * 1.12 * hv;
        // Leafy green vine band
        let vine_pts: Vec<[f64; 3]> = (0..18)
            .map(|i| {
                let a = 2.0 * PI * (i as f64) / 18.0;
                [
                    crown_rx * a.cos(),
                    crown_ry * a.sin() + head_ry * 0.04,
                    crown_z + head_h * 0.03 * a.sin(),
                ]
            })
            .collect();
        push_part(
            "flower_crown_vine",
            "accessory",
            Some("hair"),
            GeometryIntent::Sweep {
                profile_2d: circle_prof(head_rx * 0.08, head_rx * 0.08, 8),
                profiles: None,
                path_3d: vine_pts,
                scale_end: None,
                scales: None,
                twist_deg: None,
                closed: Some(true),
            },
            SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
            "foliage",
            "m_foliage",
            "head",
            "bind_rigid(\"flower_crown_vine\", \"head\")".to_string(),
        );

        let f_count = spec.hair.flower_count.clamp(5, 11);
        let f_colors = pal.flower_colors.len().max(1);
        let f_d = (head_rx * 0.34).clamp(0.030, 0.068);
        for fi in 0..f_count {
            let u = (fi as f64) / ((f_count - 1).max(1) as f64); // 0..1 across front/top arc
            let ang = -PI * 0.88 + u * PI * 0.76; // arc around front -Y side (-160 deg .. -20 deg)
            let fx = crown_rx * 1.03 * ang.cos();
            let fy = crown_ry * 1.03 * ang.sin() + head_ry * 0.02;
            let fz = crown_z + head_h * 0.075 * (u * PI).sin();
            let c_idx = fi % f_colors;
            let fid = format!("crown_flower_{fi}");
            push_part(
                &fid,
                "accessory",
                Some("flower_crown_vine"),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Sphere,
                    dims: [f_d, f_d * 0.65, f_d],
                    segments: Some(12),
                },
                SpatialRelation::Absolute { position: [fx, fy, fz] },
                &format!("flower_{c_idx}"),
                &format!("m_flower_{c_idx}"),
                "head",
                format!("bind_rigid(\"{fid}\", \"head\")"),
            );
            let cid = format!("crown_flower_core_{fi}");
            push_part(
                &cid,
                "accessory",
                Some(&fid),
                GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Sphere,
                    dims: [f_d * 0.44, f_d * 0.46, f_d * 0.44],
                    segments: Some(8),
                },
                SpatialRelation::Absolute {
                    position: [fx * 1.03, fy - f_d * 0.24, fz],
                },
                "flower_center",
                "m_flower_center",
                "head",
                format!("bind_rigid(\"{cid}\", \"head\")"),
            );
        }
    }

    // 9. ACCESSORIES (Waist Belt + Buckle, Crossbody Satchel + Strap, Hip Scabbard, Back Cloak)
    if spec.outfit.waist_belt {
        let belt_h = (body_h * 0.044).clamp(0.028, 0.056);
        let brx = waist_rx * 1.13;
        let bry = waist_ry * 1.15;
        push_part(
            "waist_belt",
            "accessory",
            Some("shirt"),
            GeometryIntent::Loft {
                sections: vec![
                    ell(z_waist - belt_h * 0.5, brx, bry, 0.0, 0.0),
                    ell(z_waist, brx * 1.03, bry * 1.03, 0.0, 0.0),
                    ell(z_waist + belt_h * 0.5, brx, bry, 0.0, 0.0),
                ],
                segments: Some(22),
                thickness: None,
                smooth: Some(true),
            },
            SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
            "leather",
            "m_leather",
            "spine",
            "bind_rigid(\"waist_belt\", \"spine\")".to_string(),
        );
        let bk = belt_h * 1.25;
        push_part(
            "belt_buckle",
            "accessory",
            Some("waist_belt"),
            GeometryIntent::Primitive {
                primitive: PrimitiveKind::Box,
                dims: [bk * 1.05, bk * 0.35, bk * 0.92],
                segments: Some(8),
            },
            SpatialRelation::Absolute {
                position: [0.0, -(bry * 1.04), z_waist],
            },
            "metal",
            "m_metal",
            "spine",
            "bind_rigid(\"belt_buckle\", \"spine\")".to_string(),
        );
    }

    if spec.outfit.crossbody_satchel {
        let strap_w = (body_h * 0.026).clamp(0.014, 0.032);
        let strap_t = strap_w * 0.38;
        let sx_top = -sh_half * 0.44;
        let bag_w = (head_rx * 0.62).clamp(0.075, 0.14);
        let bag_d = bag_w * 0.52;
        let bag_h = bag_w * 0.88;
        let skirt_out = if spec.outfit.torso_style == TorsoGarmentStyle::ALineDress {
            hip_rx * spec.outfit.skirt_flare.clamp(1.2, 2.5) * 0.84
        } else {
            hip_rx * 1.16
        };
        let sx_hip = skirt_out + bag_w * 0.28;
        let bag_z = z_hip - body_h * 0.05;
        push_part(
            "satchel_strap",
            "accessory",
            Some("shirt"),
            GeometryIntent::Sweep {
                profile_2d: circle_prof(strap_w * 0.55, strap_t, 8),
                profiles: None,
                path_3d: vec![
                    [sx_top, waist_ry * 1.12, z_shoulder + 0.005],
                    [sx_top * 0.92, -waist_ry * 1.16, z_shoulder - 0.01],
                    [0.0, -waist_ry * 1.24, z_chest - 0.02],
                    [waist_rx * 0.96, -waist_ry * 1.16, z_waist],
                    [sx_hip, -hip_ry * 0.28, bag_z + bag_h * 0.38],
                    [waist_rx * 1.04, waist_ry * 1.18, z_waist + 0.02],
                ],
                scale_end: None,
                scales: None,
                twist_deg: None,
                closed: Some(true),
            },
            SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
            "leather",
            "m_leather",
            "chest",
            "bind_auto(\"satchel_strap\", bones=[\"pelvis\", \"spine\", \"chest\"])".to_string(),
        );

        push_part(
            "satchel_bag",
            "accessory",
            Some("satchel_strap"),
            GeometryIntent::Loft {
                sections: vec![
                    ell(bag_z - bag_h * 0.5, bag_w * 0.58, bag_d * 0.68, sx_hip + bag_w * 0.08, -0.04),
                    ell(bag_z, bag_w * 0.66, bag_d * 0.74, sx_hip + bag_w * 0.10, -0.04),
                    ell(bag_z + bag_h * 0.45, bag_w * 0.54, bag_d * 0.58, sx_hip + bag_w * 0.04, -0.04),
                ],
                segments: Some(16),
                thickness: None,
                smooth: Some(true),
            },
            SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
            "leather",
            "m_leather",
            "pelvis",
            "bind_rigid(\"satchel_bag\", \"pelvis\")".to_string(),
        );
        push_part(
            "satchel_clasp",
            "accessory",
            Some("satchel_bag"),
            GeometryIntent::Primitive {
                primitive: PrimitiveKind::Sphere,
                dims: [bag_w * 0.24, bag_w * 0.18, bag_w * 0.24],
                segments: Some(10),
            },
            SpatialRelation::Absolute {
                position: [sx_hip + bag_w * 0.10, -0.04 - bag_d * 0.74, bag_z + bag_h * 0.06],
            },
            "metal",
            "m_metal",
            "pelvis",
            "bind_rigid(\"satchel_clasp\", \"pelvis\")".to_string(),
        );
    }

    if spec.outfit.hip_scabbard {
        let sc_x = waist_rx * 0.74;
        let sc_y = -waist_ry * 1.18;
        let sc_r = (body_h * 0.015).clamp(0.010, 0.020);
        let sc_len = body_h * 0.22;
        push_part(
            "hip_scabbard",
            "accessory",
            Some("shirt"),
            GeometryIntent::Loft {
                sections: vec![
                    ell(z_waist - sc_len, sc_r * 0.45, sc_r * 0.35, sc_x, sc_y),
                    ell(z_waist - sc_len * 0.22, sc_r * 1.05, sc_r * 0.78, sc_x, sc_y),
                    ell(z_waist, sc_r * 1.25, sc_r * 0.92, sc_x, sc_y),
                ],
                segments: Some(12),
                thickness: None,
                smooth: Some(true),
            },
            SpatialRelation::Absolute { position: [0.0, 0.0, 0.0] },
            "metal",
            "m_metal",
            "pelvis",
            "bind_rigid(\"hip_scabbard\", \"pelvis\")".to_string(),
        );
    }

    if spec.outfit.back_cloak {
        let mut cloak_rows: Vec<Vec<[f64; 3]>> = Vec::with_capacity(6);
        let rows_n = 6usize;
        let cols_n = 7usize;
        let cloak_len = (z_shoulder - z_knee) * 0.88;
        for r in 0..rows_n {
            let v = (r as f64) / ((rows_n - 1) as f64);
            let z = z_shoulder - v * cloak_len;
            let half_w = sh_half * (0.94 + v * 0.68);
            let base_y = waist_ry * 1.26 + v * 0.14;
            let mut row = Vec::with_capacity(cols_n);
            for c in 0..cols_n {
                let u = ((c as f64) / ((cols_n - 1) as f64)) * 2.0 - 1.0;
                let x = u * half_w;
                let back_arch = (1.0 - v) * (1.0 - u * u) * 0.016;
                let pleat = v * (u * PI * 2.0).cos() * 0.015;
                row.push([x, base_y + back_arch + pleat, z]);
            }
            cloak_rows.push(row);
        }
        push_part(
            "cloak",
            "cloth",
            Some("torso"),
            GeometryIntent::SurfaceSheet {
                grid_rows: cloak_rows,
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

    // Assemble dynamic proportional Rig-Lang script
    let arm_l_end = arm_point(-1.0, 1.0);
    let arm_r_end = arm_point(1.0, 1.0);
    let sh_l_pos = arm_point(-1.0, 0.0);
    let sh_r_pos = arm_point(1.0, 0.0);
    let mut rig_lines = vec![
        format!("bone(\"root\", head=(0, 0, 0), tail=(0, 0, {z_hip:.4}))"),
        format!("bone(\"pelvis\", parent=\"root\", head=(0, 0, {z_hip:.4}), tail=(0, 0, {z_waist:.4}))"),
        format!("bone(\"spine\", parent=\"pelvis\", head=(0, 0, {z_waist:.4}), tail=(0, 0, {z_chest:.4}))"),
        format!("bone(\"chest\", parent=\"spine\", head=(0, 0, {z_chest:.4}), tail=(0, 0, {z_shoulder:.4}))"),
        format!("bone(\"neck\", parent=\"chest\", head=(0, 0, {z_shoulder:.4}), tail=(0, 0, {z_head_bot:.4}))"),
        format!("bone(\"head\", parent=\"neck\", head=(0, 0, {z_head_bot:.4}), tail=(0, 0, {z_head_top:.4}))"),
        format!(
            "bone(\"eye_l\", parent=\"head\", head=({:.4}, {:.4}, {:.4}), tail=({:.4}, {:.4}, {:.4}))",
            -eye_x, eye_y, eye_z, -eye_x, eye_y - 0.04, eye_z
        ),
        format!(
            "bone(\"eye_r\", parent=\"head\", head=({:.4}, {:.4}, {:.4}), tail=({:.4}, {:.4}, {:.4}))",
            eye_x, eye_y, eye_z, eye_x, eye_y - 0.04, eye_z
        ),
        format!(
            "bone(\"jaw\", parent=\"head\", head=(0, {:.4}, {:.4}), tail=(0, {:.4}, {:.4}))",
            -head_ry * 0.35,
            z_head_bot + head_h * 0.22,
            -head_ry * 0.85,
            z_head_bot + head_h * 0.18
        ),
        format!(
            "bone(\"shoulder_l\", parent=\"chest\", head=(0, 0, {z_shoulder:.4}), tail=({:.4}, {:.4}, {:.4}))",
            sh_l_pos[0], sh_l_pos[1], sh_l_pos[2]
        ),
        format!(
            "bone(\"arm_l\", parent=\"shoulder_l\", head=({:.4}, {:.4}, {:.4}), tail=({:.4}, {:.4}, {:.4}))",
            sh_l_pos[0], sh_l_pos[1], sh_l_pos[2], arm_l_end[0], arm_l_end[1], arm_l_end[2]
        ),
        format!(
            "bone(\"shoulder_r\", parent=\"chest\", head=(0, 0, {z_shoulder:.4}), tail=({:.4}, {:.4}, {:.4}))",
            sh_r_pos[0], sh_r_pos[1], sh_r_pos[2]
        ),
        format!(
            "bone(\"arm_r\", parent=\"shoulder_r\", head=({:.4}, {:.4}, {:.4}), tail=({:.4}, {:.4}, {:.4}))",
            sh_r_pos[0], sh_r_pos[1], sh_r_pos[2], arm_r_end[0], arm_r_end[1], arm_r_end[2]
        ),
        format!("bone(\"thigh_l\", parent=\"pelvis\", head=({:.4}, 0, {z_hip:.4}), tail=({:.4}, 0, {z_knee:.4}))", -leg_x, -leg_x),
        format!("bone(\"shin_l\", parent=\"thigh_l\", head=({:.4}, 0, {z_knee:.4}), tail=({:.4}, 0, {z_ankle:.4}))", -leg_x, -leg_x),
        format!("bone(\"foot_l\", parent=\"shin_l\", head=({:.4}, 0, {z_ankle:.4}), tail=({:.4}, {:.4}, 0.02))", -leg_x, -leg_x, -foot_len),
        format!("bone(\"thigh_r\", parent=\"pelvis\", head=({:.4}, 0, {z_hip:.4}), tail=({:.4}, 0, {z_knee:.4}))", leg_x, leg_x),
        format!("bone(\"shin_r\", parent=\"thigh_r\", head=({:.4}, 0, {z_knee:.4}), tail=({:.4}, 0, {z_ankle:.4}))", leg_x, leg_x),
        format!("bone(\"foot_r\", parent=\"shin_r\", head=({:.4}, 0, {z_ankle:.4}), tail=({:.4}, {:.4}, 0.02))", leg_x, leg_x, -foot_len),
    ];
    for (_, _, cmd) in &part_bindings {
        rig_lines.push(cmd.clone());
    }
    let rig_script = rig_lines.join("\n");

    // Assemble Material Core JSON document dynamically from palette & style
    let c3 = |c: [f64; 3]| [c[0] as f32, c[1] as f32, c[2] as f32];
    let primary_preset = if spec.outfit.torso_style == TorsoGarmentStyle::ArmorPlate {
        "anisotropic_alloy"
    } else {
        "woven_plain"
    };
    let mut mc_mats = serde_json::Map::new();
    mc_mats.insert(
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
    mc_mats.insert(
        "m_skin".into(),
        serde_json::json!({ "preset": "matte_subsurface", "params": { "base_color": c3(pal.skin) } }),
    );
    mc_mats.insert(
        "m_eyes".into(),
        serde_json::json!({ "preset": "veined_mineral", "params": { "base_color": c3(pal.iris) } }),
    );
    mc_mats.insert(
        "m_hair".into(),
        serde_json::json!({ "preset": "anisotropic_fiber", "params": { "base_color": c3(pal.hair) } }),
    );
    mc_mats.insert(
        "m_primary_cloth".into(),
        serde_json::json!({ "preset": primary_preset, "params": { "base_color": c3(pal.primary_cloth) } }),
    );
    mc_mats.insert(
        "m_primary_bordered".into(),
        serde_json::json!({
            "preset": "woven_bordered",
            "params": {
                "base_color": c3(pal.primary_cloth),
                "accent_color": c3(pal.trim_accent)
            }
        }),
    );
    mc_mats.insert(
        "m_secondary_cloth".into(),
        serde_json::json!({ "preset": "woven_plain", "params": { "base_color": c3(pal.secondary_cloth) } }),
    );
    mc_mats.insert(
        "m_pants".into(),
        serde_json::json!({ "preset": "woven_plain", "params": { "base_color": c3(pal.pants) } }),
    );
    mc_mats.insert(
        "m_leather".into(),
        serde_json::json!({ "preset": "pebbled_hide", "params": { "base_color": c3(pal.leather) } }),
    );
    mc_mats.insert(
        "m_metal".into(),
        serde_json::json!({ "preset": "anisotropic_alloy", "params": { "base_color": c3(pal.metal) } }),
    );
    mc_mats.insert(
        "m_ribbon".into(),
        serde_json::json!({ "preset": "woven_plain", "params": { "base_color": c3(pal.ribbon) } }),
    );
    mc_mats.insert(
        "m_cloak".into(),
        serde_json::json!({ "preset": "draped_weave", "params": { "base_color": c3(pal.cloak) } }),
    );
    mc_mats.insert(
        "m_foliage".into(),
        serde_json::json!({ "preset": "dappled_organic", "params": { "base_color": [0.24, 0.52, 0.26] } }),
    );
    mc_mats.insert(
        "m_flower_center".into(),
        serde_json::json!({ "preset": "matte_subsurface", "params": { "base_color": [0.96, 0.78, 0.20] } }),
    );
    for (idx, &fc) in pal.flower_colors.iter().enumerate() {
        mc_mats.insert(
            format!("m_flower_{idx}"),
            serde_json::json!({ "preset": "matte_subsurface", "params": { "base_color": c3(fc) } }),
        );
    }

    let mc_bind_arr: Vec<serde_json::Value> = mat_bindings
        .iter()
        .map(|(pid, mkey)| serde_json::json!({ "select": { "part": pid }, "material": mkey }))
        .collect();
    let material_doc = serde_json::json!({
        "version": 1,
        "materials": mc_mats,
        "bindings": mc_bind_arr
    })
    .to_string();

    let ir = ConstructionIr {
        object_id: object_id.to_string(),
        description: if spec.description.is_empty() {
            format!("Data-driven character compiled from blueprint '{}'", spec.archetype_id)
        } else {
            spec.description.clone()
        },
        unit: "m".into(),
        overall_bounds: Some([(sh_half * 4.5).max(0.6), (head_ry * 4.0).max(0.45), h + head_h * 0.14]),
        reference_hints: Some(ImageReferenceHints {
            bilateral_symmetry: true,
            ..Default::default()
        }),
        materials: ir_materials,
        components,
        constraints: vec![],
    };

    Ok(CompiledCharacterBlueprint {
        ir,
        rig_script,
        material_doc,
        style: spec.style.clone(),
        cloth_parts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::unified_scene::UnifiedScene;

    #[test]
    fn all_builtin_character_archetype_jsons_compile_and_pass_rig_hygiene() {
        for name in builtin_archetype_names() {
            let spec = load_builtin_archetype(name).expect("load archetype JSON");
            let scene = UnifiedScene::build_from_blueprint(&spec, name)
                .unwrap_or_else(|e| panic!("build archetype '{name}' failed: {e}"));
            let hygiene = scene
                .lint_rig_hygiene()
                .unwrap_or_else(|e| panic!("rig hygiene '{name}' failed: {e}"));
            assert!(
                hygiene.passed,
                "archetype '{name}' rig hygiene issues: {:?}",
                hygiene.issues
            );
            assert!(
                scene.entities.contains_key("head")
                    && scene.entities.contains_key("torso")
                    && scene.entities.contains_key("shirt"),
                "archetype '{name}' must contain core body/garment parts"
            );
        }
        let canonical = UnifiedScene::build_canonical_humanoid("canon_check").unwrap();
        assert_eq!(
            canonical.entities.len(),
            17,
            "canonical_humanoid.json must preserve exact 17 MVC canonical entities"
        );
    }
}
