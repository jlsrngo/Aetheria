//! Data-driven declarative character & module catalog (`assets/characters/catalog.json`).
//!
//! Replaces hardcoded hair enums, preset match arms, and accessory flags with validated JSON
//! definitions (Prompt 21 M1). Unknown IDs fail loudly with `[PERIKSA]` + list of valid values.

use crate::face_atlas::GlassesStyle;
use crate::schema::parse_hex_rgba;
use crate::skeleton::BoneId;
use crate::spring::SpringParams;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

pub const MAX_CHARACTER_DEF_BYTES: usize = 64 * 1024;
pub const MAX_MODULE_PRIMITIVES: usize = 24;
pub const MAX_INCLUDE_DEPTH: usize = 4;

const EMBEDDED_CATALOG_JSON: &str = include_str!("../assets/characters/catalog.json");

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpringParamsSpec {
    pub stiffness: f32,
    pub damping: f32,
    pub mass: f32,
    pub max_offset: f32,
    pub gravity_sag: f32,
}

impl SpringParamsSpec {
    pub fn to_spring_params(self) -> SpringParams {
        SpringParams {
            stiffness: self.stiffness,
            damping: self.damping,
            mass: self.mass,
            max_offset: self.max_offset,
            gravity_sag: self.gravity_sag,
        }
    }

    pub fn validate(&self, ctx: &str) -> Result<(), String> {
        let vals = [
            self.stiffness,
            self.damping,
            self.mass,
            self.max_offset,
            self.gravity_sag,
        ];
        if vals.iter().any(|v| !v.is_finite()) {
            return Err(format!(
                "[PERIKSA] {ctx}: parameter spring mengandung NaN/Inf"
            ));
        }
        if !(1.0..=2000.0).contains(&self.stiffness) || !(0.1..=200.0).contains(&self.damping) {
            return Err(format!(
                "[PERIKSA] {ctx}: stiffness/damping di luar rentang valid"
            ));
        }
        if !(0.05..=20.0).contains(&self.mass) || !(0.0..=1.0).contains(&self.max_offset) {
            return Err(format!(
                "[PERIKSA] {ctx}: mass/maxOffset di luar rentang valid"
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SegmentSpec {
    pub dir_local: [f32; 3],
    pub start_dist: f32,
    pub end_dist: f32,
    pub radius: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SegmentOffsetSpec {
    pub dir_local: [f32; 3],
    pub dist: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModulePrimitiveSpec {
    pub mesh: String,
    pub anchor_bone: String,
    #[serde(default)]
    pub rot_bone: Option<String>,
    #[serde(default)]
    pub offset: [f32; 3],
    #[serde(default)]
    pub offset_head_radius_scale: [f32; 3],
    #[serde(default = "default_one3")]
    pub scale: [f32; 3],
    #[serde(default)]
    pub scale_mode: Option<String>,
    #[serde(default)]
    pub rot_euler: [f32; 3],
    pub color: String,
    #[serde(default)]
    pub color_rgba: Option<[f32; 4]>,
    #[serde(default = "default_one")]
    pub outline_scale: f32,
    #[serde(default)]
    pub spring_channel: Option<String>,
    #[serde(default)]
    pub spring_weight: f32,
    #[serde(default)]
    pub segment: Option<SegmentSpec>,
    #[serde(default)]
    pub segment_offset: Option<SegmentOffsetSpec>,
}

fn default_one3() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}
fn default_one() -> f32 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClothModuleSpec {
    pub scarf_color: String,
    pub cape_color: String,
    #[serde(default = "default_cloth_nodes")]
    pub scarf_nodes: usize,
    #[serde(default = "default_cloth_nodes")]
    pub cape_nodes: usize,
}

fn default_cloth_nodes() -> usize {
    6
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterModule {
    pub id: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub category: String,
    #[serde(default)]
    pub include: Vec<String>,
    #[serde(default)]
    pub hide_ears: bool,
    #[serde(default)]
    pub hair_spring: Option<SpringParamsSpec>,
    #[serde(default)]
    pub cloth: Option<ClothModuleSpec>,
    #[serde(default)]
    pub primitives: Vec<ModulePrimitiveSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterDef {
    #[serde(default = "default_ver")]
    pub version: u32,
    pub id: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub include: Vec<String>,
    #[serde(default)]
    pub glasses: Option<String>,
    #[serde(default)]
    pub is_mannequin: bool,
    #[serde(default)]
    pub palette: HashMap<String, String>,
    #[serde(default)]
    pub primitives: Vec<ModulePrimitiveSpec>,
}

impl CharacterDef {
    /// Validates a standalone `CharacterDef` (inline or loaded from workspace JSON) against a catalog.
    pub fn validate_against(&self, catalog: &CharacterCatalog) -> Result<(), String> {
        let id = self.id.trim();
        if id.is_empty() || id.contains("..") || id.contains('/') || id.contains('\\') {
            return Err(format!(
                "[PERIKSA] CharacterDef.id '{}' tidak valid",
                self.id
            ));
        }
        let _ = parse_glasses(self.glasses.as_deref())?;
        if self.primitives.len() > MAX_MODULE_PRIMITIVES {
            return Err(format!(
                "[PERIKSA] character '{}'.primitives ({}) melebihi batas {}",
                self.id,
                self.primitives.len(),
                MAX_MODULE_PRIMITIVES
            ));
        }
        for (i, p) in self.primitives.iter().enumerate() {
            validate_primitive(p, &format!("character '{}'.primitives[{i}]", self.id))?;
        }
        for mid in &self.include {
            catalog.find_module(mid)?;
        }
        Ok(())
    }
}

fn default_ver() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterCatalog {
    pub version: u32,
    pub default_character: String,
    pub default_hair_spring: SpringParamsSpec,
    pub modules: Vec<CharacterModule>,
    pub characters: Vec<CharacterDef>,
}

fn parse_glasses(raw: Option<&str>) -> Result<GlassesStyle, String> {
    match raw.unwrap_or("none").trim().to_ascii_lowercase().as_str() {
        "none" | "" => Ok(GlassesStyle::None),
        "round" => Ok(GlassesStyle::Round),
        "square" => Ok(GlassesStyle::Square),
        other => Err(format!(
            "[PERIKSA] glasses='{other}' tidak dikenal (nilai valid: [none, round, square])"
        )),
    }
}

pub fn resolve_palette_color(
    color: &str,
    palette: &HashMap<String, String>,
    ctx: &str,
) -> Result<[f32; 4], String> {
    let trimmed = color.trim();
    if let Some(slot) = trimmed.strip_prefix('@') {
        let Some(hex) = palette.get(slot) else {
            let mut valid: Vec<&str> = palette.keys().map(String::as_str).collect();
            valid.sort_unstable();
            valid.truncate(20);
            return Err(format!(
                "[PERIKSA] {ctx}: slot palet '@{slot}' tidak dikenal (nilai valid: [{}])",
                valid.join(", ")
            ));
        };
        return Ok(parse_hex_rgba(hex, [0.5, 0.5, 0.5, 1.0]));
    }
    if trimmed.starts_with('#') && (trimmed.len() == 7 || trimmed.len() == 9) {
        return Ok(parse_hex_rgba(trimmed, [0.5, 0.5, 0.5, 1.0]));
    }
    Err(format!(
        "[PERIKSA] {ctx}: warna '{trimmed}' harus berupa '#RRGGBB' atau '@slot'"
    ))
}

fn validate_primitive(p: &ModulePrimitiveSpec, ctx: &str) -> Result<(), String> {
    if !matches!(p.mesh.as_str(), "sphere" | "box" | "limb") {
        return Err(format!(
            "[PERIKSA] {ctx}.mesh='{}' tidak valid (nilai valid: [sphere, box, limb])",
            p.mesh
        ));
    }
    if BoneId::from_name(&p.anchor_bone).is_none() {
        return Err(format!(
            "[PERIKSA] {ctx}.anchorBone='{}' tidak dikenal (contoh valid: Head, Neck, SpineUpper, HandR)",
            p.anchor_bone
        ));
    }
    if let Some(ref rb) = p.rot_bone {
        if BoneId::from_name(rb).is_none() {
            return Err(format!("[PERIKSA] {ctx}.rotBone='{rb}' tidak dikenal"));
        }
    }
    let floats_ok = p.offset.iter().all(|v| v.is_finite())
        && p.offset_head_radius_scale.iter().all(|v| v.is_finite())
        && p.scale
            .iter()
            .all(|v| v.is_finite() && *v > 0.0 && *v <= 5.0)
        && p.rot_euler.iter().all(|v| v.is_finite())
        && p.outline_scale.is_finite()
        && p.spring_weight.is_finite();
    if !floats_ok {
        return Err(format!(
            "[PERIKSA] {ctx}: parameter numerik mengandung NaN/Inf atau di luar rentang"
        ));
    }
    Ok(())
}

impl CharacterCatalog {
    pub fn load_embedded() -> &'static Self {
        static CACHE: OnceLock<CharacterCatalog> = OnceLock::new();
        CACHE.get_or_init(|| {
            Self::from_json_str(EMBEDDED_CATALOG_JSON)
                .expect("embedded assets/characters/catalog.json must be valid")
        })
    }

    pub fn from_json_str(raw: &str) -> Result<Self, String> {
        if raw.len() > MAX_CHARACTER_DEF_BYTES {
            return Err(format!(
                "[PERIKSA] Ukuran katalog ({} byte) melebihi batas {} byte",
                raw.len(),
                MAX_CHARACTER_DEF_BYTES
            ));
        }
        let cat: Self = serde_json::from_str(raw)
            .map_err(|e| format!("[PERIKSA] JSON katalog karakter tidak valid: {e}"))?;
        cat.validate()?;
        Ok(cat)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err(format!(
                "[PERIKSA] catalog.version={} tidak didukung (nilai valid: [1])",
                self.version
            ));
        }
        self.default_hair_spring.validate("defaultHairSpring")?;
        let mut mod_ids = HashSet::new();
        for m in &self.modules {
            let id = m.id.trim().to_ascii_lowercase();
            if id.is_empty() || !mod_ids.insert(id.clone()) {
                return Err(format!("[PERIKSA] Module id '{}' kosong atau ganda", m.id));
            }
            if m.primitives.len() > MAX_MODULE_PRIMITIVES {
                return Err(format!(
                    "[PERIKSA] Module '{}' memiliki {} primitif (maks {})",
                    m.id,
                    m.primitives.len(),
                    MAX_MODULE_PRIMITIVES
                ));
            }
            if let Some(sp) = m.hair_spring {
                sp.validate(&format!("module '{}'.hairSpring", m.id))?;
            }
            for (i, p) in m.primitives.iter().enumerate() {
                validate_primitive(p, &format!("module '{}'.primitives[{i}]", m.id))?;
            }
        }
        let mut char_ids = HashSet::new();
        for c in &self.characters {
            let id = c.id.trim().to_ascii_lowercase();
            if id.is_empty() || !char_ids.insert(id.clone()) {
                return Err(format!(
                    "[PERIKSA] Character id '{}' kosong atau ganda",
                    c.id
                ));
            }
            let _ = parse_glasses(c.glasses.as_deref())?;
            for (i, p) in c.primitives.iter().enumerate() {
                validate_primitive(p, &format!("character '{}'.primitives[{i}]", c.id))?;
            }
        }
        if !char_ids.contains(&self.default_character.to_ascii_lowercase()) {
            return Err(format!(
                "[PERIKSA] defaultCharacter '{}' tidak ada di daftar characters",
                self.default_character
            ));
        }
        // Check module include graph for cycles & depth <= MAX_INCLUDE_DEPTH
        for m in &self.modules {
            let mut visiting = HashSet::new();
            self.check_module_includes(&m.id, 0, &mut visiting)?;
        }
        Ok(())
    }

    fn check_module_includes(
        &self,
        id: &str,
        depth: usize,
        visiting: &mut HashSet<String>,
    ) -> Result<(), String> {
        if depth > MAX_INCLUDE_DEPTH {
            return Err(format!(
                "[PERIKSA] Kedalaman include modul '{}' melebihi batas {}",
                id, MAX_INCLUDE_DEPTH
            ));
        }
        let key = id.to_ascii_lowercase();
        if !visiting.insert(key.clone()) {
            return Err(format!(
                "[PERIKSA] Rujukan siklik pada include modul '{id}'"
            ));
        }
        let m = self.find_module(id)?;
        for child in &m.include {
            self.check_module_includes(child, depth + 1, visiting)?;
        }
        visiting.remove(&key);
        Ok(())
    }

    pub fn valid_character_ids(&self) -> Vec<String> {
        self.characters
            .iter()
            .take(20)
            .map(|c| c.id.clone())
            .collect()
    }

    pub fn valid_module_ids(&self, category: Option<&str>) -> Vec<String> {
        self.modules
            .iter()
            .filter(|m| category.is_none_or(|c| m.category.eq_ignore_ascii_case(c)))
            .take(20)
            .map(|m| m.id.clone())
            .collect()
    }

    pub fn find_character(&self, query: &str) -> Result<&CharacterDef, String> {
        let q = query.trim().to_ascii_lowercase();
        self.characters
            .iter()
            .find(|c| {
                c.id.eq_ignore_ascii_case(&q)
                    || c.aliases.iter().any(|a| a.eq_ignore_ascii_case(&q))
            })
            .ok_or_else(|| {
                format!(
                    "[PERIKSA] Preset karakter '{}' tidak dikenal (nilai valid: [{}])",
                    query,
                    self.valid_character_ids().join(", ")
                )
            })
    }

    pub fn find_module(&self, query: &str) -> Result<&CharacterModule, String> {
        let q = query.trim().to_ascii_lowercase();
        self.modules
            .iter()
            .find(|m| {
                m.id.eq_ignore_ascii_case(&q)
                    || m.aliases.iter().any(|a| a.eq_ignore_ascii_case(&q))
            })
            .ok_or_else(|| {
                format!(
                    "[PERIKSA] Modul karakter '{}' tidak dikenal (nilai valid: [{}])",
                    query,
                    self.valid_module_ids(None).join(", ")
                )
            })
    }

    pub fn collect_modules<'a>(
        &'a self,
        ids: &[String],
        depth: usize,
        visiting: &mut HashSet<String>,
        out: &mut Vec<&'a CharacterModule>,
    ) -> Result<(), String> {
        if depth > MAX_INCLUDE_DEPTH {
            return Err(format!(
                "[PERIKSA] Kedalaman include modul melebihi batas {}",
                MAX_INCLUDE_DEPTH
            ));
        }
        for id in ids {
            let key = id.to_ascii_lowercase();
            if !visiting.insert(key.clone()) {
                return Err(format!(
                    "[PERIKSA] Rujukan siklik pada include modul '{id}'"
                ));
            }
            let m = self.find_module(id)?;
            self.collect_modules(&m.include, depth + 1, visiting, out)?;
            out.push(m);
            visiting.remove(&key);
        }
        Ok(())
    }
}

pub fn parse_glasses_style(raw: Option<&str>) -> Result<GlassesStyle, String> {
    parse_glasses(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_catalog_loads_all_8_characters_and_modules_validly() {
        let cat = CharacterCatalog::load_embedded();
        assert_eq!(cat.characters.len(), 8);
        assert!(cat.modules.len() >= 10);
        assert!(cat.find_character(&cat.default_character).is_ok());
    }

    #[test]
    fn g2_and_g4_validator_rejects_adversarial_inputs_and_unknown_ids() {
        let cat = CharacterCatalog::load_embedded();
        // G4: unknown character, module, palette slot, glasses
        assert!(cat
            .find_character("alien_unknown")
            .unwrap_err()
            .contains("[PERIKSA]"));
        assert!(cat
            .find_module("laser_wings_unknown")
            .unwrap_err()
            .contains("[PERIKSA]"));
        assert!(parse_glasses_style(Some("monocle"))
            .unwrap_err()
            .contains("[PERIKSA]"));
        let pal = HashMap::from([("hair".into(), "#112233".into())]);
        assert!(resolve_palette_color("@missing", &pal, "test")
            .unwrap_err()
            .contains("[PERIKSA]"));
        assert!(resolve_palette_color("not_a_color", &pal, "test")
            .unwrap_err()
            .contains("[PERIKSA]"));

        // G2: adversarial catalog JSONs (size, version, duplicate IDs, cyclic include, depth > 4, bad bone, bad mesh, NaN)
        let huge = " ".repeat(MAX_CHARACTER_DEF_BYTES + 10);
        assert!(CharacterCatalog::from_json_str(&huge)
            .unwrap_err()
            .contains("[PERIKSA]"));
        assert!(CharacterCatalog::from_json_str("{bad json")
            .unwrap_err()
            .contains("[PERIKSA]"));

        let mut dup = cat.clone();
        dup.characters.push(dup.characters[0].clone());
        assert!(dup.validate().unwrap_err().contains("[PERIKSA]"));

        let mut dup_m = cat.clone();
        dup_m.modules.push(dup_m.modules[0].clone());
        assert!(dup_m.validate().unwrap_err().contains("[PERIKSA]"));

        let mut bad_ver = cat.clone();
        bad_ver.version = 99;
        assert!(bad_ver.validate().unwrap_err().contains("[PERIKSA]"));

        let mut bad_def = cat.clone();
        bad_def.default_character = "ghost".into();
        assert!(bad_def.validate().unwrap_err().contains("[PERIKSA]"));

        let mut cyc = cat.clone();
        cyc.modules[0].include = vec![cyc.modules[0].id.clone()];
        assert!(cyc.validate().unwrap_err().contains("[PERIKSA]"));

        let mut deep = cat.clone();
        deep.modules[0].include = vec!["m1".into()];
        for idx in 1..=5 {
            deep.modules.push(CharacterModule {
                id: format!("m{idx}"),
                aliases: vec![],
                category: "test".into(),
                include: if idx < 5 {
                    vec![format!("m{}", idx + 1)]
                } else {
                    vec![]
                },
                hide_ears: false,
                hair_spring: None,
                cloth: None,
                primitives: vec![],
            });
        }
        assert!(deep.validate().unwrap_err().contains("[PERIKSA]"));

        let mut bad_bone = cat.clone();
        bad_bone.modules[1].primitives[0].anchor_bone = "TailBone99".into();
        assert!(bad_bone.validate().unwrap_err().contains("[PERIKSA]"));

        let mut bad_mesh = cat.clone();
        bad_mesh.modules[1].primitives[0].mesh = "torus_invalid".into();
        assert!(bad_mesh.validate().unwrap_err().contains("[PERIKSA]"));

        let mut nan_scale = cat.clone();
        nan_scale.modules[1].primitives[0].scale[0] = f32::NAN;
        assert!(nan_scale.validate().unwrap_err().contains("[PERIKSA]"));

        let mut inf_spring = cat.clone();
        inf_spring.default_hair_spring.stiffness = f32::INFINITY;
        assert!(inf_spring.validate().unwrap_err().contains("[PERIKSA]"));

        let mut too_many_prims = cat.clone();
        let p0 = too_many_prims.modules[1].primitives[0].clone();
        too_many_prims.modules[1].primitives = vec![p0; MAX_MODULE_PRIMITIVES + 1];
        assert!(too_many_prims.validate().unwrap_err().contains("[PERIKSA]"));
    }
}
