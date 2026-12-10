//! CPU compositing for visual effect kinds kept separate from the effect state-machine module.
use crate::core::effects::{eval_effect_at_time, EffectSpec, EffectStackEvaluation};

fn color(effect: &EffectSpec) -> [u8; 4] {
    effect.color.unwrap_or([255, 220, 90, 255])
}

/// Returns active visual overlay descriptors for renderer consumers.
pub fn evaluate_visual_effects(effects: &[EffectSpec], t: f32) -> Vec<serde_json::Value> {
    effects
        .iter()
        .filter_map(|effect| {
            let kind = effect.kind.trim().to_ascii_lowercase();
            if !matches!(
                kind.as_str(),
                "shockwave"
                    | "hitflash"
                    | "rimlight"
                    | "innerglow"
                    | "hologram"
                    | "shine"
                    | "squash"
                    | "shake"
                    | "bob"
                    | "explode"
                    | "melt"
                    | "appear"
                    | "fade"
            ) {
                return None;
            }
            let sample = eval_effect_at_time(effect, t, effect.linked_content == Some(false));
            (sample.active && sample.factor > 1e-4).then(|| {
                let amount = (sample.factor * effect.intensity).clamp(0.0, 1.0);
                let phase =
                    t * effect.params.get("speed").copied().unwrap_or(1.0) * std::f32::consts::TAU;
                let mut descriptor = serde_json::json!({
                    "id": effect.id, "kind": kind, "factor": sample.factor,
                    "intensity": effect.intensity, "radius": effect.radius, "color": color(effect),
                    "params": effect.params,
                });
                match kind.as_str() {
                    "shake" => {
                        descriptor["offset"] = serde_json::json!([
                            phase.sin() * effect.delta[0].abs().max(effect.radius) * amount,
                            (phase * 1.37).cos()
                                * effect.delta[1].abs().max(effect.radius)
                                * amount,
                        ])
                    }
                    "bob" => {
                        descriptor["offset"] = serde_json::json!([
                            0.0,
                            phase.sin() * effect.delta[1].abs().max(effect.radius) * amount
                        ])
                    }
                    "squash" => {
                        let squeeze = (phase.sin() * 0.5 + 0.5) * amount * 0.2;
                        descriptor["scale"] = serde_json::json!([1.0 + squeeze, 1.0 - squeeze]);
                    }
                    "explode" => {
                        descriptor["scale"] =
                            serde_json::json!(1.0 + amount * effect.radius.max(1.0) * 0.1)
                    }
                    "melt" => {
                        descriptor["offset"] =
                            serde_json::json!([0.0, amount * effect.radius.max(1.0)])
                    }
                    "appear" => descriptor["opacity"] = serde_json::json!(amount),
                    "fade" => descriptor["opacity"] = serde_json::json!(1.0 - amount),
                    _ => {}
                }
                descriptor
            })
        })
        .collect()
}

/// Applies evaluated transform-effect descriptors to standard snapshot fields consumed by renderers.
pub fn apply_transform_effects(entity: &mut serde_json::Value, descriptors: &[serde_json::Value]) {
    let Some(map) = entity.as_object_mut() else {
        return;
    };
    for effect in descriptors {
        match effect.get("kind").and_then(serde_json::Value::as_str) {
            Some("shake" | "bob" | "melt") => {
                if let Some(offset) = effect.get("offset").and_then(serde_json::Value::as_array) {
                    let dx = offset
                        .first()
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(0.0);
                    let dy = offset
                        .get(1)
                        .and_then(serde_json::Value::as_f64)
                        .unwrap_or(0.0);
                    for (key, delta) in [("x", dx), ("y", dy)] {
                        if let Some(value) = map.get_mut(key) {
                            *value = serde_json::json!(value.as_f64().unwrap_or(0.0) + delta);
                        }
                    }
                    if let Some(pos) = map.get_mut("pos").and_then(serde_json::Value::as_array_mut)
                    {
                        if let Some(slot) = pos.get_mut(0) {
                            if let Some(x) = slot.as_f64() {
                                *slot = serde_json::json!(x + dx);
                            }
                        }
                        if let Some(slot) = pos.get_mut(1) {
                            if let Some(y) = slot.as_f64() {
                                *slot = serde_json::json!(y + dy);
                            }
                        }
                    }
                }
            }
            Some("squash" | "explode") => {
                let multiplier = effect
                    .get("scale")
                    .cloned()
                    .unwrap_or(serde_json::json!(1.0));
                if let Some(values) = multiplier.as_array() {
                    for (key, index) in [("scaleX", 0), ("scaleY", 1)] {
                        if let (Some(value), Some(factor)) = (
                            map.get(key).and_then(serde_json::Value::as_f64),
                            values.get(index).and_then(serde_json::Value::as_f64),
                        ) {
                            map.insert(key.into(), serde_json::json!(value * factor));
                        }
                    }
                }
                if let Some(scale) = map.get_mut("scale") {
                    if let Some(value) = scale.as_f64() {
                        let factor = multiplier
                            .as_f64()
                            .or_else(|| {
                                let values = multiplier.as_array()?;
                                Some((values.first()?.as_f64()? * values.get(1)?.as_f64()?).sqrt())
                            })
                            .unwrap_or(1.0);
                        *scale = serde_json::json!(value * factor);
                    } else if let Some(values) = scale.as_array_mut() {
                        if let Some(factors) = multiplier.as_array() {
                            for (value, factor) in values.iter_mut().zip(factors) {
                                *value = serde_json::json!(
                                    value.as_f64().unwrap_or(1.0) * factor.as_f64().unwrap_or(1.0)
                                );
                            }
                        } else {
                            let factor = multiplier.as_f64().unwrap_or(1.0);
                            for value in values {
                                *value = serde_json::json!(value.as_f64().unwrap_or(1.0) * factor);
                            }
                        }
                    }
                } else if let Some(factor) = multiplier.as_f64() {
                    map.insert("scale".into(), serde_json::json!(factor));
                }
            }
            Some("appear" | "fade") => {
                if let (Some(opacity), Some(multiplier)) = (
                    map.get_mut("opacity"),
                    effect.get("opacity").and_then(serde_json::Value::as_f64),
                ) {
                    let value = opacity.as_f64().unwrap_or(1.0);
                    *opacity = serde_json::json!(value * multiplier);
                }
            }
            _ => {}
        }
    }
}

/// Applies supported visual effect kinds in stack order to an RGBA8 image.
/// Unknown/non-visual kinds remain no-ops here; transform and scheduling semantics stay in `effects`.
pub fn composite_visual_effects_rgba(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    effects: &[EffectSpec],
    t: f32,
) {
    let (w, h) = (width as usize, height as usize);
    let Some(len) = w.checked_mul(h).and_then(|n| n.checked_mul(4)) else {
        return;
    };
    if w == 0 || h == 0 || rgba.len() < len {
        return;
    }
    for effect in effects {
        let sample = eval_effect_at_time(effect, t, effect.linked_content == Some(false));
        let amount = (sample.factor * effect.intensity).clamp(0.0, 1.0);
        if amount <= 1e-4 {
            continue;
        }
        let kind = effect.kind.trim().to_ascii_lowercase();
        let tint = color(effect);
        let src = rgba[..len].to_vec();
        let radius = effect.radius.max(1.0);
        for y in 0..h {
            for x in 0..w {
                let off = (y * w + x) * 4;
                let alpha = src[off + 3];
                if alpha == 0 {
                    continue;
                }
                let neighbors = [
                    (-1, 0),
                    (1, 0),
                    (0, -1),
                    (0, 1),
                    (-1, -1),
                    (1, -1),
                    (-1, 1),
                    (1, 1),
                ];
                let edge_distance = neighbors
                    .iter()
                    .map(|&(dx, dy)| {
                        let nx = x as isize + dx;
                        let ny = y as isize + dy;
                        if nx < 0 || ny < 0 || nx >= w as isize || ny >= h as isize {
                            return 0.0;
                        }
                        src[(ny as usize * w + nx as usize) * 4 + 3] as f32 / 255.0
                    })
                    .fold(1.0_f32, f32::min);
                let cx = (w as f32 - 1.0) * 0.5;
                let cy = (h as f32 - 1.0) * 0.5;
                let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
                let wave = ((d - (t * effect.params.get("speed").copied().unwrap_or(80.0)))
                    / radius)
                    .abs();
                let strength = match kind.as_str() {
                    "hitflash" | "tint" => amount,
                    "rimlight" => amount * (1.0 - edge_distance).clamp(0.0, 1.0),
                    "innerglow" => amount * edge_distance.clamp(0.0, 1.0),
                    "shockwave" => amount * (1.0 - wave).clamp(0.0, 1.0),
                    "hologram" => amount * if y % 4 == 0 { 0.72 } else { 0.16 },
                    "shine" => {
                        let band = (x as f32 + y as f32
                            - t * effect.params.get("speed").copied().unwrap_or(24.0))
                        .rem_euclid((w + h) as f32);
                        amount
                            * (1.0 - (band - w as f32 * 0.5).abs() / radius.max(1.0))
                                .clamp(0.0, 1.0)
                    }
                    _ => 0.0,
                };
                if strength <= 0.0 {
                    continue;
                }
                for c in 0..3 {
                    rgba[off + c] = (src[off + c] as f32 * (1.0 - strength)
                        + tint[c] as f32 * strength)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                }
                if kind == "hologram" {
                    rgba[off + 3] = (alpha as f32 * (1.0 - 0.28 * strength)).round() as u8;
                }
            }
        }
    }
}

/// Backward-compatible combined entry point: existing movement/deferred compositing, then visual overlays.
pub fn composite_runtime_effects_rgba(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    effects: &[EffectSpec],
    prev_frame_rgba: Option<&[u8]>,
    t: f32,
) -> EffectStackEvaluation {
    let evaluation =
        crate::core::effects::composite_effects_rgba(rgba, width, height, effects, prev_frame_rgba, t);
    composite_visual_effects_rgba(rgba, width, height, effects, t);
    evaluation
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn effect(kind: &str) -> EffectSpec {
        EffectSpec {
            id: kind.into(),
            kind: kind.into(),
            t: None,
            delta: [0.0; 2],
            intensity: 1.0,
            radius: 3.0,
            base_pivot: [0.0; 2],
            move_pivot: false,
            hold_end: false,
            clip_to_previous: false,
            deferred: false,
            linked_content: None,
            color: Some([255, 0, 0, 255]),
            params: HashMap::new(),
        }
    }

    #[test]
    fn visual_effects_change_pixels_and_are_time_deterministic() {
        let kinds = [
            "shockwave",
            "hitflash",
            "rimlight",
            "innerglow",
            "hologram",
            "shine",
        ];
        for kind in kinds {
            let mut image = vec![0; 9 * 9 * 4];
            for y in 2..7 {
                for x in 2..7 {
                    let p = (y * 9 + x) * 4;
                    image[p..p + 4].copy_from_slice(&[20, 40, 80, 255]);
                }
            }
            let before = image.clone();
            composite_visual_effects_rgba(&mut image, 9, 9, &[effect(kind)], 0.0);
            assert_ne!(image, before, "{kind} must produce visible pixel output");
            let once = image.clone();
            composite_visual_effects_rgba(&mut image, 9, 9, &[effect(kind)], 0.0);
            let mut duplicate = before;
            composite_visual_effects_rgba(&mut duplicate, 9, 9, &[effect(kind)], 0.0);
            assert_eq!(once, duplicate, "{kind} output must be deterministic");
        }
    }

    #[test]
    fn combined_entry_point_preserves_stack_evaluation_and_changes_visual_pixels() {
        let mut image = vec![0; 4 * 4 * 4];
        image[5 * 4..6 * 4].copy_from_slice(&[20, 40, 80, 255]);
        let evaluation =
            composite_runtime_effects_rgba(&mut image, 4, 4, &[effect("hitflash")], None, 0.0);
        assert_eq!(evaluation.steps.len(), 1);
        assert_eq!(&image[5 * 4..6 * 4], &[255, 0, 0, 255]);
    }
}
