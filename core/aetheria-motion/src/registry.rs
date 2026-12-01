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

pub type ChannelEvaluatorFn = fn(raw: f32, meta: &ChannelMeta) -> f32;

pub fn default_clamp_evaluator(raw: f32, meta: &ChannelMeta) -> f32 {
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

pub struct ChannelRegistry {
    channels: HashMap<String, ChannelMeta>,
    evaluators: HashMap<String, ChannelEvaluatorFn>,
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
        };
        reg.register_evaluator("default_clamp", default_clamp_evaluator);
        reg.register_evaluator("rig_channel", default_clamp_evaluator);
        reg.register_evaluator("transform_scalar", default_clamp_evaluator);
        reg.register_evaluator("camera_lens", default_clamp_evaluator);
        reg.register_evaluator("dom_style", default_clamp_evaluator);
        reg.register_evaluator("effect_param", default_clamp_evaluator);

        let builtins = [
            // Shared 2D/HTML/Text/Shape/Effects channels
            ("opacity", ChannelValueType::Normalized, UniversalDomain::Html2d, 0.0, 1.0, 1.0, "norm", false, "dom_style"),
            ("x", ChannelValueType::Scalar, UniversalDomain::Html2d, -4000.0, 4000.0, 0.0, "px", false, "dom_style"),
            ("y", ChannelValueType::Scalar, UniversalDomain::Html2d, -4000.0, 4000.0, 0.0, "px", false, "dom_style"),
            ("scale", ChannelValueType::Scale, UniversalDomain::Html2d, 0.01, 20.0, 1.0, "scale", false, "dom_style"),
            ("rotationDeg", ChannelValueType::AngleDeg, UniversalDomain::Html2d, -3600.0, 3600.0, 0.0, "deg", false, "dom_style"),
            ("blurPx", ChannelValueType::Scalar, UniversalDomain::Effects, 0.0, 120.0, 0.0, "px", false, "effect_param"),
            // Camera channels
            ("camera.fov", ChannelValueType::AngleDeg, UniversalDomain::Camera, 10.0, 120.0, 36.0, "deg", false, "camera_lens"),
            ("camera.dist", ChannelValueType::DistanceM, UniversalDomain::Camera, 0.3, 50.0, 2.6, "m", false, "camera_lens"),
            ("camera.yawDeg", ChannelValueType::AngleDeg, UniversalDomain::Camera, -180.0, 180.0, 0.0, "deg", true, "camera_lens"),
            // Object transform channels
            ("object.posX", ChannelValueType::DistanceM, UniversalDomain::Object, -100.0, 100.0, 0.0, "m", false, "transform_scalar"),
            ("object.posY", ChannelValueType::DistanceM, UniversalDomain::Object, -100.0, 100.0, 0.0, "m", false, "transform_scalar"),
            ("object.posZ", ChannelValueType::DistanceM, UniversalDomain::Object, -100.0, 100.0, 0.0, "m", false, "transform_scalar"),
            ("object.yawDeg", ChannelValueType::AngleDeg, UniversalDomain::Object, -180.0, 180.0, 0.0, "deg", true, "transform_scalar"),
            // Core Rig channels
            ("turnYawDeg", ChannelValueType::AngleDeg, UniversalDomain::Rig, -180.0, 180.0, 0.0, "deg", true, "rig_channel"),
            ("crouch", ChannelValueType::Normalized, UniversalDomain::Rig, 0.0, 1.0, 0.0, "norm", false, "rig_channel"),
            ("headYaw", ChannelValueType::AngleDeg, UniversalDomain::Rig, -65.0, 65.0, 0.0, "deg", false, "rig_channel"),
            ("armR.raise", ChannelValueType::Normalized, UniversalDomain::Rig, -0.5, 1.2, 0.0, "norm", false, "rig_channel"),
            ("armL.raise", ChannelValueType::Normalized, UniversalDomain::Rig, -0.5, 1.2, 0.0, "norm", false, "rig_channel"),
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
        if meta.id.trim().is_empty() {
            return Err("[PERIKSA] channel.id tidak boleh kosong".into());
        }
        if !meta.min.is_finite() || !meta.max.is_finite() || !meta.default.is_finite() || meta.min >= meta.max {
            return Err(format!("[PERIKSA] channel '{}' rentang min/max/default tidak valid", meta.id));
        }
        if meta.default < meta.min || meta.default > meta.max {
            return Err(format!("[PERIKSA] channel '{}' default di luar [min..=max]", meta.id));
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

    pub fn get(&self, id: &str) -> Option<&ChannelMeta> {
        self.channels.get(id)
    }

    pub fn evaluate(&self, id: &str, raw: f32) -> Result<f32, String> {
        let meta = self.channels.get(id).ok_or_else(|| {
            format!("[PERIKSA] Channel '{}' tidak terdaftar di ChannelRegistry", id)
        })?;
        let f = self
            .evaluators
            .get(&meta.evaluator)
            .copied()
            .unwrap_or(default_clamp_evaluator);
        Ok(f(raw, meta))
    }

    /// Detects missing dependency references and cycles across registered channels.
    pub fn validate_dependencies(&self) -> Result<(), String> {
        fn dfs(
            id: &str,
            map: &HashMap<String, ChannelMeta>,
            visiting: &mut HashSet<String>,
            visited: &mut HashSet<String>,
        ) -> Result<(), String> {
            if visited.contains(id) {
                return Ok(());
            }
            if !visiting.insert(id.to_string()) {
                return Err(format!("[PERIKSA] Siklus dependensi channel terdeteksi pada '{}'", id));
            }
            if let Some(meta) = map.get(id) {
                for dep in &meta.depends_on {
                    if !map.contains_key(dep) {
                        return Err(format!(
                            "[PERIKSA] Channel '{}' bergantung pada channel tidak dikenal '{}'",
                            id, dep
                        ));
                    }
                    dfs(dep, map, visiting, visited)?;
                }
            }
            visiting.remove(id);
            visited.insert(id.to_string());
            Ok(())
        }

        let mut visiting = HashSet::new();
        let mut visited = HashSet::new();
        for id in self.channels.keys() {
            dfs(id, &self.channels, &mut visiting, &mut visited)?;
        }
        Ok(())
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
        assert!((reg.evaluate("turnYawDeg", 540.0).unwrap() - (-180.0)).abs() < 1e-4 || (reg.evaluate("turnYawDeg", 540.0).unwrap() - 180.0).abs() < 1e-4);
        assert!(reg.evaluate("unknown_ch_xyz", 1.0).unwrap_err().contains("[PERIKSA]"));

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
