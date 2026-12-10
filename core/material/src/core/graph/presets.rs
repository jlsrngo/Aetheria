//! Data-driven material preset registry (`presets.rs`).
//!
//! All built-in surface presets live in external JSON graphs (`presets/*.json`) and can be
//! extended or composed at runtime from JSON strings without modifying Rust code.

use crate::evaluator::CompiledGraph;
use crate::ir::{MaterialGraph, MaterialRef, ParamValue};
use crate::layers::{SmartMaskDef, SmartMaterialDef};
use std::collections::BTreeMap;

const BUILTIN_SMART_MASKS_JSON: &str = include_str!("../../../presets/smart_masks.json");
const BUILTIN_SMART_MATERIALS_JSON: &str = include_str!("../../../presets/smart_materials.json");

/// Embedded JSON presets resolved purely as generic data graphs.
const BUILTIN_PRESETS: &[(&str, &str)] = &[
    (
        "anchored_visage",
        include_str!("../../../presets/anchored_visage.json"),
    ),
    (
        "anchored_visage_stylized",
        include_str!("../../../presets/anchored_visage_stylized.json"),
    ),
    (
        "anisotropic_alloy",
        include_str!("../../../presets/anisotropic_alloy.json"),
    ),
    (
        "anisotropic_fiber",
        include_str!("../../../presets/anisotropic_fiber.json"),
    ),
    (
        "dappled_organic",
        include_str!("../../../presets/dappled_organic.json"),
    ),
    ("draped_weave", include_str!("../../../presets/draped_weave.json")),
    (
        "matte_subsurface",
        include_str!("../../../presets/matte_subsurface.json"),
    ),
    ("pebbled_hide", include_str!("../../../presets/pebbled_hide.json")),
    ("ringed_grain", include_str!("../../../presets/ringed_grain.json")),
    (
        "veined_mineral",
        include_str!("../../../presets/veined_mineral.json"),
    ),
    (
        "woven_bordered",
        include_str!("../../../presets/woven_bordered.json"),
    ),
    ("woven_plain", include_str!("../../../presets/woven_plain.json")),
];

/// Deterministic registry of named [`MaterialRef`] presets, [`SmartMaskDef`]s, and
/// [`SmartMaterialDef`]s loaded from JSON data.
#[derive(Debug, Clone, Default)]
pub struct PresetRegistry {
    presets: BTreeMap<String, MaterialRef>,
    smart_masks: BTreeMap<String, SmartMaskDef>,
    smart_materials: BTreeMap<String, SmartMaterialDef>,
}

impl PresetRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn builtin() -> Self {
        let mut reg = Self::new();
        for (name, src) in BUILTIN_PRESETS {
            reg.register_json_str(name, src)
                .expect("built-in material preset JSON must be valid");
        }
        let masks: Vec<SmartMaskDef> = serde_json::from_str(BUILTIN_SMART_MASKS_JSON)
            .expect("built-in smart_masks.json must be valid");
        for m in masks {
            reg.smart_masks.insert(m.id.clone(), m);
        }
        let mats: Vec<SmartMaterialDef> = serde_json::from_str(BUILTIN_SMART_MATERIALS_JSON)
            .expect("built-in smart_materials.json must be valid");
        for m in mats {
            reg.smart_materials.insert(m.id.clone(), m);
        }
        reg
    }

    pub fn preset_names(&self) -> Vec<String> {
        self.presets.keys().cloned().collect()
    }

    pub fn smart_mask_names(&self) -> Vec<String> {
        self.smart_masks.keys().cloned().collect()
    }

    pub fn get_smart_mask(&self, id: &str) -> Option<&SmartMaskDef> {
        self.smart_masks.get(id)
    }

    pub fn register_smart_mask_json(&mut self, json_str: &str) -> Result<String, String> {
        let def: SmartMaskDef = serde_json::from_str(json_str)
            .map_err(|e| format!("[CHECK] smart_mask: invalid JSON: {e}"))?;
        let id = def.id.trim().to_string();
        if id.is_empty() {
            return Err("[CHECK] smart_mask id cannot be empty".into());
        }
        self.smart_masks.insert(id.clone(), def);
        Ok(id)
    }

    pub fn smart_material_names(&self) -> Vec<String> {
        self.smart_materials.keys().cloned().collect()
    }

    pub fn get_smart_material(&self, id: &str) -> Option<&SmartMaterialDef> {
        self.smart_materials.get(id)
    }

    pub fn register_smart_material_json(&mut self, json_str: &str) -> Result<String, String> {
        let def: SmartMaterialDef = serde_json::from_str(json_str)
            .map_err(|e| format!("[CHECK] smart_material: invalid JSON: {e}"))?;
        let id = def.id.trim().to_string();
        if id.is_empty() {
            return Err("[CHECK] smart_material id cannot be empty".into());
        }
        self.smart_materials.insert(id.clone(), def);
        Ok(id)
    }

    pub fn contains(&self, name: &str) -> bool {
        self.presets.contains_key(name)
    }

    pub fn register_json_str(&mut self, name: &str, json_str: &str) -> Result<(), String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("[CHECK] preset name cannot be empty".into());
        }
        let parsed: MaterialRef = serde_json::from_str(json_str)
            .map_err(|e| format!("[CHECK] preset '{trimmed}': invalid JSON: {e}"))?;
        // Validate eagerly (inline graph or composition target if already registered)
        if let MaterialRef::Inline(ref g) = parsed {
            crate::ir::validate_graph(g, &format!("presets.{trimmed}"))?;
        }
        self.presets.insert(trimmed.to_string(), parsed);
        Ok(())
    }

    pub fn resolve_ref(
        &self,
        mref: &MaterialRef,
        path: &str,
        overrides: &BTreeMap<String, ParamValue>,
    ) -> Result<MaterialGraph, String> {
        self.resolve_ref_inner(mref, path, overrides, 0)
    }

    fn resolve_ref_inner(
        &self,
        mref: &MaterialRef,
        path: &str,
        overrides: &BTreeMap<String, ParamValue>,
        depth: usize,
    ) -> Result<MaterialGraph, String> {
        if depth > 8 {
            return Err(format!(
                "[CHECK] {path}: preset composition recursion depth exceeded 8"
            ));
        }
        let mut graph = match mref {
            MaterialRef::Inline(g) => g.clone(),
            MaterialRef::Preset { preset, params } => {
                let target = self
                    .presets
                    .get(preset)
                    .ok_or_else(|| format!("[CHECK] {path}.preset: unknown preset '{preset}'"))?;
                let mut merged = params.clone();
                for (k, v) in overrides {
                    merged.insert(k.clone(), *v);
                }
                self.resolve_ref_inner(target, path, &merged, depth + 1)?
            }
        };
        for (k, v) in overrides {
            if !v.is_finite() {
                return Err(format!(
                    "[CHECK] {path}.params.{k}: non-finite parameter override"
                ));
            }
            graph.params.insert(k.clone(), *v);
        }
        crate::ir::validate_graph(&graph, path)?;
        Ok(graph)
    }

    pub fn compile_ref(
        &self,
        mref: &MaterialRef,
        path: &str,
        overrides: &BTreeMap<String, ParamValue>,
    ) -> Result<CompiledGraph, String> {
        let graph = self.resolve_ref(mref, path, overrides)?;
        CompiledGraph::compile(&graph, path)
    }

    pub fn compile_preset(
        &self,
        name: &str,
        overrides: &BTreeMap<String, ParamValue>,
    ) -> Result<CompiledGraph, String> {
        let mref = MaterialRef::Preset {
            preset: name.to_string(),
            params: overrides.clone(),
        };
        self.compile_ref(&mref, &format!("presets.{name}"), overrides)
    }
}
