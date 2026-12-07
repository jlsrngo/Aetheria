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
            .map_err(|e| format!("[PERIKSA] prop_catalog.json tidak valid: {e}"))?;
        if parsed.version != 1 || parsed.props.is_empty() {
            return Err("[PERIKSA] prop_catalog.json version/props tidak valid".into());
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StyleFaceSpec {
    #[serde(default)]
    pub eye_style: Option<String>,
    #[serde(default)]
    pub iris_color: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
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
}

impl StylePackSpec {
    pub fn validate(&self) -> Result<(), String> {
        if self.schema.trim() != STYLE_SCHEMA_V1 {
            return Err(format!(
                "[PERIKSA] style.schema harus '{STYLE_SCHEMA_V1}' (dapat '{}')",
                self.schema
            ));
        }
        if let Some(ps) = self.painterly_strength {
            if !ps.is_finite() || !(0.0..=1.0).contains(&ps) {
                return Err(format!(
                    "[PERIKSA] style.painterlyStrength={ps} harus dalam 0..=1"
                ));
            }
        }
        if let Some(s) = self.npr_v3_settings {
            s.validate()?;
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
            .map_err(|e| format!("[PERIKSA] style_packs.json tidak valid: {e}"))?;
        if parsed.version != 1 {
            return Err("[PERIKSA] style_packs.json version harus 1".into());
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
            .map_err(|e| format!("[PERIKSA] Gagal baca style '{trimmed}': {e}"))?;
        let pack: StylePackSpec = serde_json::from_str(&raw)
            .map_err(|e| format!("[PERIKSA] JSON style '{trimmed}' tidak valid: {e}"))?;
        pack.validate()?;
        return Ok(pack);
    }
    let cat = StylePackCatalog::load_embedded();
    if let Some(found) = cat.find(trimmed) {
        return Ok(found.clone());
    }
    let valid: Vec<String> = cat.styles.iter().map(|s| s.id.clone()).collect();
    Err(format!(
        "[PERIKSA] style '{trimmed}' tidak dikenal (valid: {:?})",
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
    if !pack.palette.is_empty() {
        for actor in &mut spec.actors {
            let mut ov = actor.style_override.clone().unwrap_or_default();
            for (slot, hex) in &pack.palette {
                ov.palette
                    .entry(slot.clone())
                    .or_insert_with(|| hex.clone());
            }
            actor.style_override = Some(ov);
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
            .map_err(|e| format!("[PERIKSA] Gagal baca prop '{}': {e}", prop.kind))?;
        Some(
            serde_json::from_str(&raw)
                .map_err(|e| format!("[PERIKSA] prop JSON '{}' tidak valid: {e}", prop.kind))?,
        )
    } else {
        None
    };

    let Some(def) = owned_def else {
        let cands = cat.closest_kinds(&prop.kind, 3);
        return Err(format!(
            "[PERIKSA] prop kind '{}' tidak dikenal; didYouMean: {:?}",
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
