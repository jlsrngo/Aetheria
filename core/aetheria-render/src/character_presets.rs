//! Data-driven character preset catalog & style resolver backed by `assets/characters/catalog.json`.
//!
//! Zero hardcoded preset match arms, zero `HairStyle` enum, and zero silent fallback to a default
//! identity (Prompt 21 M1 G3/G4: unknown IDs fail loudly with `[CHECK]` + list of valid IDs).

use crate::character_def::{
    parse_glasses_style, resolve_palette_color, CharacterCatalog, CharacterDef, ClothModuleSpec,
    ModulePrimitiveSpec,
};
use crate::face_atlas::GlassesStyle;
use crate::schema::{parse_hex_rgba, StyleOverride};
use motion_core::secondary_physics::SpringParams;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterPresetInfo {
    pub id: String,
    pub label: String,
    pub description: String,
    pub hair_style: String,
    pub default_glasses: bool,
    pub shirt_hex: String,
    pub pants_hex: String,
    pub hair_hex: String,
}

#[derive(Debug, Clone)]
pub struct CharacterStyle {
    pub skin: [f32; 4],
    pub hair: [f32; 4],
    pub shirt: [f32; 4],
    pub bowtie: [f32; 4],
    pub pants: [f32; 4],
    pub shoes: [f32; 4],
    pub outline: [f32; 4],
    pub scarf: [f32; 4],
    pub cape: [f32; 4],
    pub palette: HashMap<String, String>,
    pub glasses: GlassesStyle,
    pub is_mannequin: bool,
    pub hide_ears: bool,
    pub hair_spring: SpringParams,
    pub cloth: Option<ClothModuleSpec>,
    pub module_primitives: Vec<ModulePrimitiveSpec>,
}

pub fn list_character_presets() -> Vec<CharacterPresetInfo> {
    let cat = CharacterCatalog::load_embedded();
    cat.characters
        .iter()
        .map(|c| {
            let hair_id = c
                .include
                .iter()
                .find_map(|mid| {
                    cat.find_module(mid)
                        .ok()
                        .filter(|m| m.category.eq_ignore_ascii_case("hair"))
                        .map(|m| m.id.clone())
                })
                .unwrap_or_else(|| "none".to_string());
            let glasses_on = !matches!(c.glasses.as_deref().unwrap_or("none"), "none" | "");
            CharacterPresetInfo {
                id: c.id.clone(),
                label: c.label.clone(),
                description: c.description.clone(),
                hair_style: hair_id,
                default_glasses: glasses_on,
                shirt_hex: c
                    .palette
                    .get("shirt")
                    .cloned()
                    .unwrap_or_else(|| "#888888".into()),
                pants_hex: c
                    .palette
                    .get("pants")
                    .cloned()
                    .unwrap_or_else(|| "#444444".into()),
                hair_hex: c
                    .palette
                    .get("hair")
                    .cloned()
                    .unwrap_or_else(|| "#222222".into()),
            }
        })
        .collect()
}

pub fn resolve_character_from_def(
    def: &CharacterDef,
    ov: Option<&StyleOverride>,
) -> Result<CharacterStyle, String> {
    resolve_character_from_catalog(CharacterCatalog::load_embedded(), def, ov)
}

pub fn resolve_character_from_catalog(
    cat: &CharacterCatalog,
    def: &CharacterDef,
    ov: Option<&StyleOverride>,
) -> Result<CharacterStyle, String> {
    let mut palette = def.palette.clone();
    let mut glasses = parse_glasses_style(def.glasses.as_deref())?;
    let mut include_ids = def.include.clone();

    if let Some(o) = ov {
        for (k, v) in &o.palette {
            palette.insert(k.clone(), v.clone());
        }
        if let Some(ref s) = o.skin {
            palette.insert("skin".into(), s.clone());
        }
        if let Some(ref s) = o.hair {
            palette.insert("hair".into(), s.clone());
        }
        if let Some(ref s) = o.shirt {
            palette.insert("shirt".into(), s.clone());
        }
        if let Some(ref s) = o.pants {
            palette.insert("pants".into(), s.clone());
        }
        if let Some(ref s) = o.shoes {
            palette.insert("shoes".into(), s.clone());
        }
        if let Some(ref s) = o.outline {
            palette.insert("outline".into(), s.clone());
        }
        if let Some(ref s) = o.bowtie {
            palette.insert("bowtie".into(), s.clone());
            if !include_ids.iter().any(|m| m.eq_ignore_ascii_case("bowtie")) {
                include_ids.push("bowtie".into());
            }
        }
        if let Some(g) = o.glasses {
            glasses = if g {
                GlassesStyle::Round
            } else {
                GlassesStyle::None
            };
        }
        if let Some(ref hs) = o.hair_style {
            // Validate hair module ID loudly via catalog (no silent ignore!)
            let hair_mod = cat.find_module(hs)?;
            if !hair_mod.category.eq_ignore_ascii_case("hair") {
                return Err(format!(
                    "[CHECK] hair_style='{}' is not a 'hair' category module (valid values: [{}])",
                    hs,
                    cat.valid_module_ids(Some("hair")).join(", ")
                ));
            }
            include_ids.retain(|mid| {
                cat.find_module(mid)
                    .map(|m| !m.category.eq_ignore_ascii_case("hair"))
                    .unwrap_or(true)
            });
            include_ids.insert(0, hair_mod.id.clone());
        }
        for (cat_name, mod_id) in &o.modules {
            let m = cat.find_module(mod_id)?;
            include_ids.retain(|mid| {
                cat.find_module(mid)
                    .map(|em| !em.category.eq_ignore_ascii_case(cat_name))
                    .unwrap_or(true)
            });
            include_ids.push(m.id.clone());
        }
    }

    let mut visiting = HashSet::new();
    let mut resolved_mods = Vec::new();
    cat.collect_modules(&include_ids, 0, &mut visiting, &mut resolved_mods)?;

    let mut hide_ears = false;
    let mut hair_spring = cat.default_hair_spring.to_spring_params();
    let mut cloth: Option<ClothModuleSpec> = None;
    let mut module_primitives = Vec::new();

    for m in resolved_mods {
        if m.hide_ears {
            hide_ears = true;
        }
        if let Some(sp) = m.hair_spring {
            hair_spring = sp.to_spring_params();
        }
        if let Some(ref c) = m.cloth {
            cloth = Some(c.clone());
        }
        module_primitives.extend(m.primitives.iter().cloned());
    }
    module_primitives.extend(def.primitives.iter().cloned());

    // Validate all primitive colors against the resolved palette
    for (i, p) in module_primitives.iter().enumerate() {
        let _ = resolve_palette_color(
            &p.color,
            &palette,
            &format!("character '{}'.primitives[{i}]", def.id),
        )?;
    }

    let slot = |k: &str, fb: [f32; 4]| -> [f32; 4] {
        palette.get(k).map(|h| parse_hex_rgba(h, fb)).unwrap_or(fb)
    };

    Ok(CharacterStyle {
        skin: slot("skin", [0.96, 0.84, 0.73, 1.0]),
        hair: slot("hair", [0.14, 0.11, 0.10, 1.0]),
        shirt: slot("shirt", [0.17, 0.18, 0.20, 1.0]),
        bowtie: slot("bowtie", [0.27, 0.54, 0.56, 1.0]),
        pants: slot("pants", [0.64, 0.66, 0.68, 1.0]),
        shoes: slot("shoes", [0.21, 0.19, 0.18, 1.0]),
        outline: slot("outline", [0.16, 0.13, 0.11, 1.0]),
        scarf: slot("scarf", [0.79, 0.16, 0.16, 1.0]),
        cape: slot("cape", [0.18, 0.51, 0.54, 1.0]),
        palette,
        glasses,
        is_mannequin: def.is_mannequin,
        hide_ears,
        hair_spring,
        cloth,
        module_primitives,
    })
}

pub fn resolve_character_style(
    preset: &str,
    ov: Option<&StyleOverride>,
) -> Result<CharacterStyle, String> {
    let cat = CharacterCatalog::load_embedded();
    let def = cat.find_character(preset)?;
    resolve_character_from_def(def, ov)
}
