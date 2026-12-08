//! Data-driven Prop, Set (`*.set.json`), and Style Pack (`aetheria.style/v1`) catalogs (Prompt 25 M3 — U5, U6).

use crate::character::{MESH_BOX_UNIT, MESH_SPHERE};
use crate::mesh::MeshData;
use crate::renderer::{DrawItem, DrawKind, RigRenderer};
use crate::schema::{parse_hex_rgba, NprV3Settings, PropSpec, RigFilmSpec};
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub const STYLE_SCHEMA_V1: &str = "aetheria.style/v1";
const MESH_PROP_CYLINDER: u64 = 0x5052_4F50_4359_4C31;
const MESH_PROP_CONE: u64 = 0x5052_4F50_434F_4E31;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PropPartDef {
    pub shape: String,
    pub pos: [f32; 3],
    pub size: [f32; 3],
    #[serde(default)]
    pub default_color: String,
    #[serde(default)]
    pub use_prop_color: bool,
    #[serde(default)]
    pub pos_y_by_seat_height: bool,
    #[serde(default)]
    pub pos_y_offset_seat_height: bool,
    #[serde(default)]
    pub size_y_by_seat_height: bool,
    #[serde(default)]
    pub size_uniform_by_seat_height: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PropDef {
    pub kind: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub default_seat_height: Option<f32>,
    #[serde(default)]
    pub min_seat_height: Option<f32>,
    #[serde(default)]
    pub contact_shadow: Option<[f32; 2]>,
    pub parts: Vec<PropPartDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PropCatalog {
    pub version: u32,
    pub props: Vec<PropDef>,
}

impl PropCatalog {
    pub fn cached() -> &'static Self {
        static CACHE: std::sync::OnceLock<PropCatalog> = std::sync::OnceLock::new();
        CACHE.get_or_init(|| {
            Self::from_json_str(include_str!("../assets/prop_catalog.json"))
                .expect("embedded prop_catalog.json valid")
        })
    }

    pub fn load_embedded() -> Self {
        Self::cached().clone()
    }

    pub fn from_json_str(raw: &str) -> Result<Self, String> {
        let parsed: Self = serde_json::from_str(raw)
            .map_err(|e| format!("[CHECK] invalid prop_catalog.json: {e}"))?;
        if parsed.version != 1 || parsed.props.is_empty() {
            return Err("[CHECK] invalid prop_catalog.json version/props".into());
        }
        Ok(parsed)
    }

    pub fn all_kinds(&self) -> Vec<String> {
        self.props.iter().map(|p| p.kind.clone()).collect()
    }

    pub fn find(&self, kind: &str) -> Option<&PropDef> {
        let low = kind.trim().to_ascii_lowercase();
        self.props.iter().find(|p| {
            p.kind.eq_ignore_ascii_case(&low)
                || p.aliases.iter().any(|a| a.eq_ignore_ascii_case(&low))
        })
    }

    pub fn closest_kinds(&self, query: &str, limit: usize) -> Vec<String> {
        let q = query.trim().to_ascii_lowercase();
        let mut candidates: Vec<(usize, String)> = self
            .props
            .iter()
            .map(|p| {
                (
                    crate::intent_feedback::levenshtein(&q, &p.kind),
                    p.kind.clone(),
                )
            })
            .collect();
        candidates.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        candidates.into_iter().take(limit).map(|x| x.1).collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetDef {
    pub schema: String,
    pub id: String,
    #[serde(default)]
    pub stage_preset: Option<String>,
    #[serde(default)]
    pub props: Vec<PropSpec>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StyleFaceSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eye_style: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iris_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eye_width_frac: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eye_height_frac: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iris_ratio: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iris_hex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight_count: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight_size: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lid_ink_hex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lid_weight: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lash_weight: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blush_radius: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blush_strength: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blush_hex: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brow_weight: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mouth_width: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mouth_curve: Option<f32>,
}

impl StyleFaceSpec {
    pub fn to_face_look(&self) -> crate::face_atlas::FaceLook {
        let mut look = crate::face_atlas::FaceLook {
            eye_width_frac: self.eye_width_frac,
            eye_height_frac: self.eye_height_frac,
            iris_ratio: self.iris_ratio,
            iris_hex: self.iris_hex.clone().or_else(|| self.iris_color.clone()),
            highlight_count: self.highlight_count,
            highlight_size: self.highlight_size,
            lid_ink_hex: self.lid_ink_hex.clone(),
            lid_weight: self.lid_weight,
            lash_weight: self.lash_weight,
            blush_radius: self.blush_radius,
            blush_strength: self.blush_strength,
            blush_hex: self.blush_hex.clone(),
            brow_weight: self.brow_weight,
            mouth_width: self.mouth_width,
            mouth_curve: self.mouth_curve,
        };
        if let Some(ref style_name) = self.eye_style {
            let preset = crate::face_atlas::resolve_face_preset_look(style_name);
            look.merge_missing(&preset);
        }
        look
    }

    pub fn validate(&self) -> Result<(), String> {
        if let Some(ref hex) = self.iris_color {
            crate::schema::parse_strict_hex_rgb(hex)?;
        }
        self.to_face_look().validate()
    }

    pub fn merge_missing(&mut self, fallback: &StyleFaceSpec) {
        if self.eye_style.is_none() {
            self.eye_style = fallback.eye_style.clone();
        }
        if self.iris_color.is_none() {
            self.iris_color = fallback.iris_color.clone();
        }
        if self.eye_width_frac.is_none() {
            self.eye_width_frac = fallback.eye_width_frac;
        }
        if self.eye_height_frac.is_none() {
            self.eye_height_frac = fallback.eye_height_frac;
        }
        if self.iris_ratio.is_none() {
            self.iris_ratio = fallback.iris_ratio;
        }
        if self.iris_hex.is_none() {
            self.iris_hex = fallback.iris_hex.clone();
        }
        if self.highlight_count.is_none() {
            self.highlight_count = fallback.highlight_count;
        }
        if self.highlight_size.is_none() {
            self.highlight_size = fallback.highlight_size;
        }
        if self.lid_ink_hex.is_none() {
            self.lid_ink_hex = fallback.lid_ink_hex.clone();
        }
        if self.lid_weight.is_none() {
            self.lid_weight = fallback.lid_weight;
        }
        if self.lash_weight.is_none() {
            self.lash_weight = fallback.lash_weight;
        }
        if self.blush_radius.is_none() {
            self.blush_radius = fallback.blush_radius;
        }
        if self.blush_strength.is_none() {
            self.blush_strength = fallback.blush_strength;
        }
        if self.blush_hex.is_none() {
            self.blush_hex = fallback.blush_hex.clone();
        }
        if self.brow_weight.is_none() {
            self.brow_weight = fallback.brow_weight;
        }
        if self.mouth_width.is_none() {
            self.mouth_width = fallback.mouth_width;
        }
        if self.mouth_curve.is_none() {
            self.mouth_curve = fallback.mouth_curve;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StylePackSpec {
    pub schema: String,
    pub id: String,
    #[serde(default)]
    pub render_profile: Option<String>,
    #[serde(default)]
    pub painterly_strength: Option<f32>,
    #[serde(default)]
    pub npr_v3_settings: Option<NprV3Settings>,
    #[serde(default)]
    pub stage_preset: Option<String>,
    #[serde(default)]
    pub palette: BTreeMap<String, String>,
    #[serde(default)]
    pub face_style: Option<StyleFaceSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proportions_override: Option<crate::skeleton::RigProportionsOverride>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material_style: Option<String>,
}

impl StylePackSpec {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema.trim() != STYLE_SCHEMA_V1 {
            return Err(format!(
                "[CHECK] style.schema must be '{STYLE_SCHEMA_V1}' (got '{}')",
                self.schema
            ));
        }
        if let Some(ps) = self.painterly_strength {
            if !ps.is_finite() || !(0.0..=1.0).contains(&ps) {
                return Err(format!(
                    "[CHECK] style.painterlyStrength={ps} must be in 0..=1"
                ));
            }
        }
        if let Some(ref s) = self.npr_v3_settings {
            s.validate()?;
        }
        if let Some(ref fs) = self.face_style {
            fs.validate()?;
        }
        if let Some(ref po) = self.proportions_override {
            if let Some(htb) = po.head_to_body {
                if !htb.is_finite() || !(1.5..=12.0).contains(&htb) {
                    return Err(format!(
                        "[CHECK] style.proportionsOverride.headToBody={htb} must be in 1.5..=12.0"
                    ));
                }
            }
            if let Some(hm) = po.height_m {
                if !hm.is_finite() || !(0.2..=4.0).contains(&hm) {
                    return Err(format!(
                        "[CHECK] style.proportionsOverride.heightM={hm} must be in 0.2..=4.0"
                    ));
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StylePackCatalog {
    pub version: u32,
    pub styles: Vec<StylePackSpec>,
}

impl StylePackCatalog {
    pub fn load_embedded() -> Self {
        Self::from_json_str(include_str!("../assets/style_packs.json"))
            .expect("embedded style_packs.json valid")
    }

    pub fn from_json_str(raw: &str) -> Result<Self, String> {
        let parsed: Self = serde_json::from_str(raw)
            .map_err(|e| format!("[CHECK] invalid style_packs.json: {e}"))?;
        if parsed.version != 1 {
            return Err("[CHECK] style_packs.json version must be 1".into());
        }
        for s in &parsed.styles {
            s.validate()?;
        }
        Ok(parsed)
    }

    pub fn find(&self, id: &str) -> Option<&StylePackSpec> {
        let low = id.trim();
        self.styles.iter().find(|s| s.id.eq_ignore_ascii_case(low))
    }
}

pub fn resolve_style_pack(
    id_or_path: &str,
    project_root: Option<&Path>,
) -> Result<StylePackSpec, String> {
    let trimmed = id_or_path.trim();
    if trimmed.ends_with(".style.json") || trimmed.ends_with(".json") {
        let path = crate::scene_assets::resolve_isolated_file(
            project_root,
            trimmed,
            "StylePack",
            "style",
        )?;
        let raw = std::fs::read_to_string(&path)
            .map_err(|e| format!("[CHECK] Failed to read style '{trimmed}': {e}"))?;
        let pack: StylePackSpec = serde_json::from_str(&raw)
            .map_err(|e| format!("[CHECK] Invalid style JSON '{trimmed}': {e}"))?;
        pack.validate()?;
        return Ok(pack);
    }
    let cat = StylePackCatalog::load_embedded();
    if let Some(found) = cat.find(trimmed) {
        return Ok(found.clone());
    }
    let valid: Vec<String> = cat.styles.iter().map(|s| s.id.clone()).collect();
    Err(format!(
        "[CHECK] Unknown style '{trimmed}' (valid: {:?})",
        valid
    ))
}

pub fn apply_style_pack_to_spec(
    spec: &mut RigFilmSpec,
    project_root: Option<&Path>,
) -> Result<(), String> {
    let Some(ref style_ref) = spec.style.clone() else {
        return Ok(());
    };
    let pack = resolve_style_pack(style_ref, project_root)?;
    if pack.render_profile.is_some() {
        spec.render_profile = pack.render_profile;
    }
    if pack.painterly_strength.is_some() {
        spec.painterly_strength = pack.painterly_strength;
    }
    if pack.npr_v3_settings.is_some() {
        spec.npr_v3_settings = pack.npr_v3_settings;
    }
    if spec.stage.preset.is_none() && pack.stage_preset.is_some() {
        spec.stage.preset = pack.stage_preset;
    }
    if !pack.palette.is_empty() || pack.face_style.is_some() || pack.proportions_override.is_some()
    {
        for actor in &mut spec.actors {
            if !pack.palette.is_empty() || pack.face_style.is_some() {
                let mut ov = actor.style_override.clone().unwrap_or_default();
                for (slot, hex) in &pack.palette {
                    ov.palette
                        .entry(slot.clone())
                        .or_insert_with(|| hex.clone());
                }
                if let Some(ref pack_face) = pack.face_style {
                    match ov.face_style {
                        None => ov.face_style = Some(pack_face.clone()),
                        Some(ref mut existing) => existing.merge_missing(pack_face),
                    }
                }
                actor.style_override = Some(ov);
            }
            if actor.proportions_override.is_none() && pack.proportions_override.is_some() {
                actor.proportions_override = pack.proportions_override.clone();
            }
        }
    }
    Ok(())
}

fn build_unit_cylinder_or_cone(is_cone: bool) -> MeshData {
    let mut poly = if is_cone {
        forma_core::primitives::make_cone(0.5, 0.01, 1.0, 16, 1)
    } else {
        forma_core::primitives::make_cylinder(0.5, 1.0, 16, 1)
    };
    forma_core::enhanced::surfaces::apply_box_face_uvs(&mut poly);
    crate::parametric::forma_bridge::poly_mesh_to_mesh_data(&poly)
}

pub fn emit_data_prop(
    prop: &PropSpec,
    base: Vec3,
    rot: Quat,
    s: f32,
    ol: [f32; 4],
    project_root: Option<&Path>,
    renderer: &mut RigRenderer,
    out: &mut Vec<DrawItem>,
) -> Result<(), String> {
    let cat = PropCatalog::cached();
    let owned_def: Option<PropDef> = if let Some(found) = cat.find(&prop.kind) {
        Some(found.clone())
    } else if prop.kind.trim().ends_with(".prop.json") {
        let path = crate::scene_assets::resolve_isolated_file(
            project_root,
            prop.kind.trim(),
            "PropDef",
            "prop",
        )?;
        let raw = std::fs::read_to_string(&path)
            .map_err(|e| format!("[CHECK] Failed to read prop '{}': {e}", prop.kind))?;
        Some(
            serde_json::from_str(&raw)
                .map_err(|e| format!("[CHECK] invalid prop JSON '{}': {e}", prop.kind))?,
        )
    } else {
        None
    };

    let Some(def) = owned_def else {
        let cands = cat.closest_kinds(&prop.kind, 3);
        return Err(format!(
            "[CHECK] unknown prop kind '{}'; didYouMean: {:?}",
            prop.kind, cands
        ));
    };

    let mut seat_h = prop.seat_height.or(def.default_seat_height).unwrap_or(0.32);
    if let Some(min_h) = def.min_seat_height {
        seat_h = seat_h.max(min_h);
    }

    let tf = |local_pos: Vec3, size: Vec3| -> Mat4 {
        Mat4::from_scale_rotation_translation(size * s, rot, base + rot * (local_pos * s))
    };

    for part in &def.parts {
        let mut p_pos = Vec3::from_array(part.pos);
        if part.pos_y_by_seat_height {
            p_pos.y *= seat_h;
        } else if part.pos_y_offset_seat_height {
            p_pos.y += seat_h;
        }
        let mut p_size = Vec3::from_array(part.size);
        if part.size_y_by_seat_height {
            p_size.y *= seat_h;
        } else if part.size_uniform_by_seat_height {
            p_size = Vec3::splat(seat_h);
        }

        let def_rgba = parse_hex_rgba(&part.default_color, [0.68, 0.56, 0.44, 1.0]);
        let col = if part.use_prop_color {
            prop.color
                .as_deref()
                .map(|c| parse_hex_rgba(c, def_rgba))
                .unwrap_or(def_rgba)
        } else {
            def_rgba
        };
        let mesh_key = match part.shape.trim().to_ascii_lowercase().as_str() {
            "sphere" => MESH_SPHERE,
            "cylinder" | "capsule" => {
                if !renderer.has_mesh(MESH_PROP_CYLINDER) {
                    renderer.upload_mesh(MESH_PROP_CYLINDER, &build_unit_cylinder_or_cone(false));
                }
                MESH_PROP_CYLINDER
            }
            "cone" => {
                if !renderer.has_mesh(MESH_PROP_CONE) {
                    renderer.upload_mesh(MESH_PROP_CONE, &build_unit_cylinder_or_cone(true));
                }
                MESH_PROP_CONE
            }
            _ => MESH_BOX_UNIT,
        };
        out.push(DrawItem {
            mesh_key,
            model: tf(p_pos, p_size),
            base_color: col,
            shadow_color: crate::schema::derive_cel_shadow(col),
            outline_color: ol,
            outline_width: 0.015,
            rim_strength: 0.25,
            fog_strength: 0.15,
            texture_key: None,
            kind: DrawKind::Toon,
            ..Default::default()
        });
    }

    if let Some([sx, sz]) = def.contact_shadow {
        out.push(DrawItem {
            mesh_key: crate::character::MESH_GROUND_QUAD,
            model: Mat4::from_scale_rotation_translation(
                Vec3::new(sx * s, 1.0, sz * s),
                rot,
                Vec3::new(base.x, 0.003, base.z),
            ),
            base_color: [0.12, 0.10, 0.14, 0.35],
            shadow_color: [0.12, 0.10, 0.14, 0.35],
            outline_color: [0.0; 4],
            outline_width: 0.0,
            rim_strength: 0.0,
            fog_strength: 0.0,
            texture_key: None,
            kind: DrawKind::ContactShadow,
            ..Default::default()
        });
    }
    Ok(())
}

#[cfg(test)]
mod style_pack_tests {
    use super::*;
    use crate::schema::ActorSpec;

    #[test]
    fn cel_bold_npr_v3_settings_do_not_silently_drop_json_keys() {
        let cat = StylePackCatalog::load_embedded();
        let cel = cat.find("cel_bold").expect("cel_bold style pack must exist");
        let npr = cel
            .npr_v3_settings
            .as_ref()
            .expect("cel_bold must have nprV3Settings");
        assert_eq!(npr.outline_width_scale, Some(2.4));
        assert_eq!(npr.outline_ink_hex.as_deref(), Some("#0f0d14"));
        assert_eq!(npr.rim_strength, Some(0.85));
        assert_eq!(npr.shade_steps, 2);
        let got_json = serde_json::to_value(npr).expect("serialize npr");
        let def_json = serde_json::to_value(NprV3Settings::default()).expect("serialize default");
        assert_ne!(got_json, def_json);
    }

    #[test]
    fn unknown_json_keys_in_style_pack_and_npr_settings_are_rejected() {
        let bad_npr = r#"{ "outlineWidthPx": 1.0, "unknownMagicKnob": 42 }"#;
        let err = serde_json::from_str::<NprV3Settings>(bad_npr)
            .expect_err("unknown field in NprV3Settings must fail");
        assert!(err.to_string().contains("unknown field"));

        let bad_pack = r#"{
            "schema": "aetheria.style/v1",
            "id": "bad_pack",
            "bogusTopLevel": true
        }"#;
        let err_pack = serde_json::from_str::<StylePackSpec>(bad_pack)
            .expect_err("unknown field in StylePackSpec must fail");
        assert!(err_pack.to_string().contains("unknown field"));

        let bad_face = r##"{ "irisColor": "#2f6fd0", "unknownFaceParam": 1 }"##;
        let err_face = serde_json::from_str::<StyleFaceSpec>(bad_face)
            .expect_err("unknown field in StyleFaceSpec must fail");
        assert!(err_face.to_string().contains("unknown field"));
    }

    #[test]
    fn apply_style_pack_propagates_face_style_and_palette_to_actors() {
        let mut spec = RigFilmSpec {
            style: Some("cel_bold".into()),
            actors: vec![ActorSpec {
                id: "hero".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        apply_style_pack_to_spec(&mut spec, None).expect("apply cel_bold");
        let ov = spec.actors[0]
            .style_override
            .as_ref()
            .expect("actor must receive style_override");
        assert_eq!(ov.palette.get("shirt").map(String::as_str), Some("#e03a3e"));
        let fs = ov
            .face_style
            .as_ref()
            .expect("actor must receive pack face_style");
        assert_eq!(fs.eye_style.as_deref(), Some("sharp"));
        assert_eq!(fs.iris_color.as_deref(), Some("#2563eb"));
    }

    #[test]
    fn npr_v3_shade_steps_allows_flat_1_band_and_rejects_out_of_range() {
        let mut s = NprV3Settings::default();
        s.shade_steps = 1;
        s.validate().expect("shade_steps=1 must be valid for flat shading");
        s.shade_steps = 0;
        assert!(s.validate().is_err());
        s.shade_steps = 9;
        assert!(s.validate().is_err());
    }

    #[test]
    fn unknown_style_pack_returns_explicit_check_error_with_valid_list() {
        let err = resolve_style_pack("nonexistent_typo_style", None)
            .expect_err("unknown style must fail loudly");
        assert!(err.contains("[CHECK]"), "expected [CHECK], got: {err}");
        assert!(err.contains("cel_bold"), "expected valid list, got: {err}");
        assert!(err.contains("storybook_soft"), "expected embedded pack in list, got: {err}");
    }

    #[test]
    fn embedded_catalog_contains_legacy_packs_and_storybook_soft_data() {
        let cat = StylePackCatalog::load_embedded();
        for id in ["cel_bold", "watercolor_soft", "flat_graphic", "storybook_soft"] {
            let pack = cat.find(id).unwrap_or_else(|| panic!("missing pack {id}"));
            pack.validate().unwrap_or_else(|e| panic!("invalid pack {id}: {e}"));
        }
        let sb = cat.find("storybook_soft").unwrap();
        let npr = sb.npr_v3_settings.as_ref().unwrap();
        assert_eq!(npr.outline_ink_hex.as_deref(), Some("#2b1910"));
        assert!(npr.effective_outline_width_px() <= 1.0);
        assert_eq!(npr.shade_steps, 2);
        assert_eq!(sb.palette.get("dress_main").map(String::as_str), Some("#49a494"));
    }
}
