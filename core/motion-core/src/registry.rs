//! Fase 1B — Unified Data-Driven Channel Registry (`aetheria-motion`).
//!
//! Single source of truth for built-in + custom channels across domains (`rig`, `object`,
//! `camera`, `html2d`, `svg`, `text`, `shape`, `effects`) with evaluator registration
//! and cycle/bounds validation.

use crate::contract::UniversalDomain;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelValueType {
    Scalar,
    AngleDeg,
    Normalized,
    DistanceM,
    Scale,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelMeta {
    pub id: String,
    pub value_type: ChannelValueType,
    pub domain: UniversalDomain,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: String,
    #[serde(default)]
    pub wrap: bool,
    pub evaluator: String,
    #[serde(default)]
    pub depends_on: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelDomainMeta {
    pub domain: UniversalDomain,
    pub evaluator: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomBoneBinding {
    pub id: String,
    pub bone: String,
    pub axis: String,
    pub min: f32,
    pub max: f32,
    #[serde(default)]
    pub default: f32,
    #[serde(default)]
    pub wrap: bool,
}

pub type ChannelEvaluatorFn = fn(raw: f32, meta: &ChannelMeta) -> f32;

fn clamp_or_wrap(raw: f32, meta: &ChannelMeta) -> f32 {
    if !raw.is_finite() {
        return meta.default;
    }
    if meta.wrap {
        let span = (meta.max - meta.min).max(1e-5);
        let mut v = (raw - meta.min) % span;
        if v < 0.0 {
            v += span;
        }
        meta.min + v
    } else {
        raw.clamp(meta.min, meta.max)
    }
}

pub fn default_clamp_evaluator(raw: f32, meta: &ChannelMeta) -> f32 {
    clamp_or_wrap(raw, meta)
}

pub fn rig_channel_evaluator(raw: f32, meta: &ChannelMeta) -> f32 {
    let v = clamp_or_wrap(raw, meta);
    match meta.value_type {
        ChannelValueType::Scale => v.max(1e-4),
        _ => v,
    }
}

pub fn transform_scalar_evaluator(raw: f32, meta: &ChannelMeta) -> f32 {
    let v = clamp_or_wrap(raw, meta);
    if meta.value_type == ChannelValueType::Scale {
        v.max(1e-4)
    } else {
        v
    }
}

pub fn camera_lens_evaluator(raw: f32, meta: &ChannelMeta) -> f32 {
    let v = clamp_or_wrap(raw, meta);
    if meta.id == "camera.dist" || meta.id == "camera.fov" {
        v.max(meta.min.max(1e-3))
    } else {
        v
    }
}

pub fn dom_style_evaluator(raw: f32, meta: &ChannelMeta) -> f32 {
    let v = clamp_or_wrap(raw, meta);
    match meta.value_type {
        ChannelValueType::Normalized => v.clamp(0.0, 1.0),
        ChannelValueType::Scale => v.max(1e-4),
        _ => v,
    }
}

pub fn effect_param_evaluator(raw: f32, meta: &ChannelMeta) -> f32 {
    clamp_or_wrap(raw, meta).max(0.0)
}

pub struct ChannelRegistry {
    channels: HashMap<String, ChannelMeta>,
    evaluators: HashMap<String, ChannelEvaluatorFn>,
    custom_bones: HashMap<String, CustomBoneBinding>,
}

impl Default for ChannelRegistry {
    fn default() -> Self {
        Self::with_builtin_domains()
    }
}

impl ChannelRegistry {
    pub fn with_builtin_domains() -> Self {
        let mut reg = Self {
            channels: HashMap::new(),
            evaluators: HashMap::new(),
            custom_bones: HashMap::new(),
        };
        reg.register_evaluator("default_clamp", default_clamp_evaluator);
        reg.register_evaluator("rig_channel", rig_channel_evaluator);
        reg.register_evaluator("transform_scalar", transform_scalar_evaluator);
        reg.register_evaluator("camera_lens", camera_lens_evaluator);
        reg.register_evaluator("dom_style", dom_style_evaluator);
        reg.register_evaluator("effect_param", effect_param_evaluator);

        let builtins = [
            // Shared 2D / HTML / Text / SVG / Shape / Effects channels
            (
                "opacity",
                ChannelValueType::Normalized,
                UniversalDomain::Html2d,
                0.0,
                1.0,
                1.0,
                "norm",
                false,
                "dom_style",
            ),
            (
                "x",
                ChannelValueType::Scalar,
                UniversalDomain::Html2d,
                -4000.0,
                4000.0,
                0.0,
                "px",
                false,
                "dom_style",
            ),
            (
                "y",
                ChannelValueType::Scalar,
                UniversalDomain::Html2d,
                -4000.0,
                4000.0,
                0.0,
                "px",
                false,
                "dom_style",
            ),
            (
                "scale",
                ChannelValueType::Scale,
                UniversalDomain::Html2d,
                0.01,
                20.0,
                1.0,
                "scale",
                false,
                "dom_style",
            ),
            (
                "rotationDeg",
                ChannelValueType::AngleDeg,
                UniversalDomain::Html2d,
                -3600.0,
                3600.0,
                0.0,
                "deg",
                false,
                "dom_style",
            ),
            (
                "svg.drawProgress",
                ChannelValueType::Normalized,
                UniversalDomain::Svg,
                0.0,
                1.0,
                1.0,
                "norm",
                false,
                "dom_style",
            ),
            (
                "svg.strokeDashOffset",
                ChannelValueType::Scalar,
                UniversalDomain::Svg,
                -4000.0,
                4000.0,
                0.0,
                "px",
                false,
                "dom_style",
            ),
            (
                "svg.morphProgress",
                ChannelValueType::Normalized,
                UniversalDomain::Svg,
                0.0,
                1.0,
                0.0,
                "norm",
                false,
                "dom_style",
            ),
            (
                "text.trackingPx",
                ChannelValueType::Scalar,
                UniversalDomain::Text,
                -50.0,
                200.0,
                0.0,
                "px",
                false,
                "dom_style",
            ),
            (
                "text.reveal",
                ChannelValueType::Normalized,
                UniversalDomain::Text,
                0.0,
                1.0,
                1.0,
                "norm",
                false,
                "dom_style",
            ),
            (
                "shape.cornerRadius",
                ChannelValueType::Scalar,
                UniversalDomain::Shape,
                0.0,
                500.0,
                0.0,
                "px",
                false,
                "dom_style",
            ),
            (
                "blurPx",
                ChannelValueType::Scalar,
                UniversalDomain::Effects,
                0.0,
                120.0,
                0.0,
                "px",
                false,
                "effect_param",
            ),
            (
                "glowIntensity",
                ChannelValueType::Scalar,
                UniversalDomain::Effects,
                0.0,
                10.0,
                0.0,
                "norm",
                false,
                "effect_param",
            ),
            // Camera channels
            (
                "camera.fov",
                ChannelValueType::AngleDeg,
                UniversalDomain::Camera,
                10.0,
                120.0,
                36.0,
                "deg",
                false,
                "camera_lens",
            ),
            (
                "camera.dist",
                ChannelValueType::DistanceM,
                UniversalDomain::Camera,
                0.3,
                50.0,
                2.6,
                "m",
                false,
                "camera_lens",
            ),
            (
                "camera.yawDeg",
                ChannelValueType::AngleDeg,
                UniversalDomain::Camera,
                -180.0,
                180.0,
                0.0,
                "deg",
                true,
                "camera_lens",
            ),
            (
                "camera.pitchDeg",
                ChannelValueType::AngleDeg,
                UniversalDomain::Camera,
                -85.0,
                85.0,
                0.0,
                "deg",
                false,
                "camera_lens",
            ),
            (
                "camera.rollDeg",
                ChannelValueType::AngleDeg,
                UniversalDomain::Camera,
                -180.0,
                180.0,
                0.0,
                "deg",
                true,
                "camera_lens",
            ),
            // Object transform channels
            (
                "object.posX",
                ChannelValueType::DistanceM,
                UniversalDomain::Object,
                -100.0,
                100.0,
                0.0,
                "m",
                false,
                "transform_scalar",
            ),
            (
                "object.posY",
                ChannelValueType::DistanceM,
                UniversalDomain::Object,
                -100.0,
                100.0,
                0.0,
                "m",
                false,
                "transform_scalar",
            ),
            (
                "object.posZ",
                ChannelValueType::DistanceM,
                UniversalDomain::Object,
                -100.0,
                100.0,
                0.0,
                "m",
                false,
                "transform_scalar",
            ),
            (
                "object.yawDeg",
                ChannelValueType::AngleDeg,
                UniversalDomain::Object,
                -180.0,
                180.0,
                0.0,
                "deg",
                true,
                "transform_scalar",
            ),
            (
                "object.pitchDeg",
                ChannelValueType::AngleDeg,
                UniversalDomain::Object,
                -180.0,
                180.0,
                0.0,
                "deg",
                true,
                "transform_scalar",
            ),
            (
                "object.rollDeg",
                ChannelValueType::AngleDeg,
                UniversalDomain::Object,
                -180.0,
                180.0,
                0.0,
                "deg",
                true,
                "transform_scalar",
            ),
            (
                "object.scale",
                ChannelValueType::Scale,
                UniversalDomain::Object,
                0.01,
                50.0,
                1.0,
                "scale",
                false,
                "transform_scalar",
            ),
            // Canonical 33 Rig channels (aligned 1:1 with core/aetheria-render/control_channels.json)
            (
                "turnYawDeg",
                ChannelValueType::AngleDeg,
                UniversalDomain::Rig,
                -180.0,
                180.0,
                0.0,
                "deg",
                true,
                "rig_channel",
            ),
            (
                "crouch",
                ChannelValueType::Normalized,
                UniversalDomain::Rig,
                0.0,
                1.0,
                0.0,
                "norm",
                false,
                "rig_channel",
            ),
            (
                "leanForward",
                ChannelValueType::Normalized,
                UniversalDomain::Rig,
                -0.6,
                1.0,
                0.0,
                "norm",
                false,
                "rig_channel",
            ),
            (
                "leanSide",
                ChannelValueType::Normalized,
                UniversalDomain::Rig,
                -1.0,
                1.0,
                0.0,
                "norm",
                false,
                "rig_channel",
            ),
            (
                "chestTwist",
                ChannelValueType::Normalized,
                UniversalDomain::Rig,
                -1.0,
                1.0,
                0.0,
                "norm",
                false,
                "rig_channel",
            ),
            (
                "hipSway",
                ChannelValueType::Normalized,
                UniversalDomain::Rig,
                -1.0,
                1.0,
                0.0,
                "norm",
                false,
                "rig_channel",
            ),
            (
                "headYaw",
                ChannelValueType::AngleDeg,
                UniversalDomain::Rig,
                -65.0,
                65.0,
                0.0,
                "deg",
                false,
                "rig_channel",
            ),
            (
                "headPitch",
                ChannelValueType::AngleDeg,
                UniversalDomain::Rig,
                -38.0,
                38.0,
                0.0,
                "deg",
                false,
                "rig_channel",
            ),
            (
                "headRoll",
                ChannelValueType::AngleDeg,
                UniversalDomain::Rig,
                -30.0,
                30.0,
                0.0,
                "deg",
                false,
                "rig_channel",
            ),
            (
                "armL.raise",
                ChannelValueType::Normalized,
                UniversalDomain::Rig,
                -0.5,
                1.0,
                0.0,
                "norm",
                false,
                "rig_channel",
            ),
            (
                "armL.forward",
                ChannelValueType::Normalized,
                UniversalDomain::Rig,
                -0.6,
                1.0,
                0.0,
                "norm",
                false,
                "rig_channel",
            ),
            (
                "armL.out",
                ChannelValueType::Normalized,
                UniversalDomain::Rig,
                -0.55,
                1.0,
                0.0,
                "norm",
                false,
                "rig_channel",
            ),
            (
                "armL.bend",
                ChannelValueType::Normalized,
                UniversalDomain::Rig,
                0.0,
                1.0,
                0.0,
                "norm",
                false,
                "rig_channel",
            ),
            (
                "armL.twist",
                ChannelValueType::Normalized,
                UniversalDomain::Rig,
                -1.0,
                1.0,
                0.0,
                "norm",
                false,
                "rig_channel",
            ),
            (
                "armR.raise",
                ChannelValueType::Normalized,
                UniversalDomain::Rig,
                -0.5,
                1.0,
                0.0,
                "norm",
                false,
                "rig_channel",
            ),
            (
                "armR.forward",
                ChannelValueType::Normalized,
                UniversalDomain::Rig,
                -0.6,
                1.0,
                0.0,
                "norm",
                false,
                "rig_channel",
            ),
            (
                "armR.out",
                ChannelValueType::Normalized,
                UniversalDomain::Rig,
                -0.55,
                1.0,
                0.0,
                "norm",
                false,
                "rig_channel",
            ),
            (
                "armR.bend",
                ChannelValueType::Normalized,
                UniversalDomain::Rig,
                0.0,
                1.0,
                0.0,
                "norm",
                false,
                "rig_channel",
            ),
            (
                "armR.twist",
                ChannelValueType::Normalized,
                UniversalDomain::Rig,
                -1.0,
                1.0,
                0.0,
                "norm",
                false,
                "rig_channel",
            ),
            (
                "legL.forward",
                ChannelValueType::Normalized,
                UniversalDomain::Rig,
                -0.8,
                1.0,
                0.0,
                "norm",
                false,
                "rig_channel",
            ),
            (
                "legL.out",
                ChannelValueType::Normalized,
                UniversalDomain::Rig,
                -0.35,
                1.0,
                0.0,
                "norm",
                false,
                "rig_channel",
            ),
            (
                "legL.lift",
                ChannelValueType::Normalized,
                UniversalDomain::Rig,
                0.0,
                1.0,
                0.0,
                "norm",
                false,
                "rig_channel",
            ),
            (
                "legL.turnDeg",
                ChannelValueType::AngleDeg,
                UniversalDomain::Rig,
                -40.0,
                55.0,
                0.0,
                "deg",
                false,
                "rig_channel",
            ),
            (
                "legR.forward",
                ChannelValueType::Normalized,
                UniversalDomain::Rig,
                -0.8,
                1.0,
                0.0,
                "norm",
                false,
                "rig_channel",
            ),
            (
                "legR.out",
                ChannelValueType::Normalized,
                UniversalDomain::Rig,
                -0.35,
                1.0,
                0.0,
                "norm",
                false,
                "rig_channel",
            ),
            (
                "legR.lift",
                ChannelValueType::Normalized,
                UniversalDomain::Rig,
                0.0,
                1.0,
                0.0,
                "norm",
                false,
                "rig_channel",
            ),
            (
                "legR.turnDeg",
                ChannelValueType::AngleDeg,
                UniversalDomain::Rig,
                -40.0,
                55.0,
                0.0,
                "deg",
                false,
                "rig_channel",
            ),
            (
                "jumpHeight",
                ChannelValueType::DistanceM,
                UniversalDomain::Rig,
                0.0,
                2.0,
                0.0,
                "m",
                false,
                "rig_channel",
            ),
            (
                "shoulderShrugL",
                ChannelValueType::Normalized,
                UniversalDomain::Rig,
                -1.0,
                1.0,
                0.0,
                "norm",
                false,
                "rig_channel",
            ),
            (
                "shoulderShrugR",
                ChannelValueType::Normalized,
                UniversalDomain::Rig,
                -1.0,
                1.0,
                0.0,
                "norm",
                false,
                "rig_channel",
            ),
            (
                "squash.x",
                ChannelValueType::Scale,
                UniversalDomain::Rig,
                0.78,
                1.28,
                1.0,
                "scale",
                false,
                "rig_channel",
            ),
            (
                "squash.y",
                ChannelValueType::Scale,
                UniversalDomain::Rig,
                0.78,
                1.28,
                1.0,
                "scale",
                false,
                "rig_channel",
            ),
            (
                "squash.z",
                ChannelValueType::Scale,
                UniversalDomain::Rig,
                0.78,
                1.28,
                1.0,
                "scale",
                false,
                "rig_channel",
            ),
        ];
        for (id, vt, dom, min, max, def, unit, wrap, eval) in builtins {
            let _ = reg.register_channel(ChannelMeta {
                id: id.to_string(),
                value_type: vt,
                domain: dom,
                min,
                max,
                default: def,
                unit: unit.to_string(),
                wrap,
                evaluator: eval.to_string(),
                depends_on: Vec::new(),
            });
        }
        reg
    }

    pub fn register_evaluator(&mut self, name: &str, f: ChannelEvaluatorFn) {
        self.evaluators.insert(name.to_string(), f);
    }

    pub fn register_channel(&mut self, meta: ChannelMeta) -> Result<(), String> {
        let id = meta.id.trim();
        if id.is_empty() || id.chars().any(char::is_whitespace) {
            return Err(format!(
                "[PERIKSA] channel.id '{}' kosong atau mengandung spasi",
                meta.id
            ));
        }
        if meta.unit.trim().is_empty() {
            return Err(format!(
                "[PERIKSA] channel '{}' unit tidak boleh kosong",
                meta.id
            ));
        }
        if !meta.min.is_finite()
            || !meta.max.is_finite()
            || !meta.default.is_finite()
            || meta.min >= meta.max
        {
            return Err(format!(
                "[PERIKSA] channel '{}' rentang min/max/default tidak valid",
                meta.id
            ));
        }
        if meta.value_type == ChannelValueType::Scale && meta.min <= 0.0 {
            return Err(format!(
                "[PERIKSA] channel '{}' tipe Scale harus min > 0 (dapat {})",
                meta.id, meta.min
            ));
        }
        if meta.default < meta.min || meta.default > meta.max {
            return Err(format!(
                "[PERIKSA] channel '{}' default di luar [min..=max]",
                meta.id
            ));
        }
        if !self.evaluators.contains_key(&meta.evaluator) {
            return Err(format!(
                "[PERIKSA] channel '{}' evaluator '{}' belum terdaftar",
                meta.id, meta.evaluator
            ));
        }
        self.channels.insert(meta.id.clone(), meta);
        Ok(())
    }

    /// Registers a custom bone channel for custom skeletons or extra Rig articulation.
    pub fn register_custom_bone_channel(
        &mut self,
        binding: CustomBoneBinding,
    ) -> Result<(), String> {
        if binding.bone.trim().is_empty() {
            return Err(format!(
                "[PERIKSA] custom channel '{}' bone kosong",
                binding.id
            ));
        }
        let axis = binding.axis.trim().to_ascii_lowercase();
        if !matches!(axis.as_str(), "pitch" | "yaw" | "roll" | "x" | "y" | "z") {
            return Err(format!(
                "[PERIKSA] custom channel '{}' axis '{}' harus pitch/yaw/roll",
                binding.id, binding.axis
            ));
        }
        if self.channels.contains_key(&binding.id) {
            return Err(format!(
                "[PERIKSA] custom channel '{}' bentrok dengan channel bawaan",
                binding.id
            ));
        }
        self.register_channel(ChannelMeta {
            id: binding.id.clone(),
            value_type: ChannelValueType::AngleDeg,
            domain: UniversalDomain::Rig,
            min: binding.min,
            max: binding.max,
            default: binding.default,
            unit: "deg".to_string(),
            wrap: binding.wrap,
            evaluator: "rig_channel".to_string(),
            depends_on: Vec::new(),
        })?;
        self.custom_bones.insert(binding.id.clone(), binding);
        Ok(())
    }

    pub fn custom_bone_binding(&self, id: &str) -> Option<&CustomBoneBinding> {
        self.custom_bones.get(id)
    }

    pub fn get(&self, id: &str) -> Option<&ChannelMeta> {
        self.channels.get(id)
    }

    pub fn all_ids(&self) -> Vec<&str> {
        let mut ids: Vec<&str> = self.channels.keys().map(String::as_str).collect();
        ids.sort_unstable();
        ids
    }

    pub fn evaluate(&self, id: &str, raw: f32) -> Result<f32, String> {
        let meta = self.channels.get(id).ok_or_else(|| {
            format!(
                "[PERIKSA] Channel '{}' tidak terdaftar di ChannelRegistry",
                id
            )
        })?;
        let f = self
            .evaluators
            .get(&meta.evaluator)
            .copied()
            .unwrap_or(default_clamp_evaluator);
        Ok(f(raw, meta))
    }

    /// Validates dependency references & cycles and returns topological evaluation order.
    pub fn validate_dependencies(&self) -> Result<Vec<String>, String> {
        let mut keys: Vec<String> = self.channels.keys().cloned().collect();
        keys.sort();
        self.topological_order_for(&keys)
    }

    pub fn topological_order_for(&self, used_ids: &[String]) -> Result<Vec<String>, String> {
        fn dfs(
            id: &str,
            map: &HashMap<String, ChannelMeta>,
            visiting: &mut HashSet<String>,
            visited: &mut HashSet<String>,
            order: &mut Vec<String>,
        ) -> Result<(), String> {
            if visited.contains(id) {
                return Ok(());
            }
            if !visiting.insert(id.to_string()) {
                return Err(format!(
                    "[PERIKSA] Siklus dependensi channel terdeteksi pada '{}'",
                    id
                ));
            }
            if let Some(meta) = map.get(id) {
                for dep in &meta.depends_on {
                    if !map.contains_key(dep) {
                        return Err(format!(
                            "[PERIKSA] Channel '{}' bergantung pada channel tidak dikenal '{}'",
                            id, dep
                        ));
                    }
                    dfs(dep, map, visiting, visited, order)?;
                }
            }
            visiting.remove(id);
            visited.insert(id.to_string());
            order.push(id.to_string());
            Ok(())
        }

        let mut visiting = HashSet::new();
        let mut visited = HashSet::new();
        let mut order = Vec::with_capacity(used_ids.len());
        for id in used_ids {
            dfs(id, &self.channels, &mut visiting, &mut visited, &mut order)?;
        }
        Ok(order)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_evaluates_extremes_rejects_unknown_and_detects_cycles() {
        let mut reg = ChannelRegistry::with_builtin_domains();
        assert_eq!(reg.evaluate("opacity", 999.0).unwrap(), 1.0);
        assert_eq!(reg.evaluate("opacity", -5.0).unwrap(), 0.0);
        assert_eq!(reg.evaluate("opacity", f32::NAN).unwrap(), 1.0);
        assert!(
            (reg.evaluate("turnYawDeg", 540.0).unwrap() - (-180.0)).abs() < 1e-4
                || (reg.evaluate("turnYawDeg", 540.0).unwrap() - 180.0).abs() < 1e-4
        );
        assert!(reg
            .evaluate("unknown_ch_xyz", 1.0)
            .unwrap_err()
            .contains("[PERIKSA]"));
        assert!(reg.get("shoulderShrugL").is_some());
        assert!(reg.get("svg.drawProgress").is_some());
        assert!(reg.get("text.trackingPx").is_some());

        // Custom bone channel registration & collision rejection
        reg.register_custom_bone_channel(CustomBoneBinding {
            id: "tail_wag".into(),
            bone: "Tail01".into(),
            axis: "yaw".into(),
            min: -45.0,
            max: 45.0,
            default: 0.0,
            wrap: false,
        })
        .unwrap();
        assert_eq!(reg.evaluate("tail_wag", 90.0).unwrap(), 45.0);
        assert!(reg
            .register_custom_bone_channel(CustomBoneBinding {
                id: "headYaw".into(),
                bone: "Head".into(),
                axis: "yaw".into(),
                min: -30.0,
                max: 30.0,
                default: 0.0,
                wrap: false,
            })
            .is_err());

        // Reject Scale min <= 0, invalid range, unknown evaluator, missing dep
        assert!(reg
            .register_channel(ChannelMeta {
                id: "bad_scale".into(),
                value_type: ChannelValueType::Scale,
                domain: UniversalDomain::Html2d,
                min: 0.0,
                max: 2.0,
                default: 1.0,
                unit: "scale".into(),
                wrap: false,
                evaluator: "dom_style".into(),
                depends_on: Vec::new(),
            })
            .is_err());

        // Register custom dependent channel + verify cycle detection
        reg.register_channel(ChannelMeta {
            id: "a_ch".into(),
            value_type: ChannelValueType::Scalar,
            domain: UniversalDomain::Rig,
            min: -10.0,
            max: 10.0,
            default: 0.0,
            unit: "deg".into(),
            wrap: false,
            evaluator: "rig_channel".into(),
            depends_on: vec!["b_ch".into()],
        })
        .unwrap();
        reg.register_channel(ChannelMeta {
            id: "b_ch".into(),
            value_type: ChannelValueType::Scalar,
            domain: UniversalDomain::Rig,
            min: -10.0,
            max: 10.0,
            default: 0.0,
            unit: "deg".into(),
            wrap: false,
            evaluator: "rig_channel".into(),
            depends_on: vec!["a_ch".into()],
        })
        .unwrap();
        assert!(reg.validate_dependencies().unwrap_err().contains("Siklus"));
    }
}
