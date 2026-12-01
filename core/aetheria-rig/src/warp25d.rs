//! Fase A — Closed-form Rigid Moving Least Squares (MLS) 2.5D pin warp (`ADR 0079`).
//!
//! Lets JSON declaratively deform 2.5D artwork, vector ribbons, hair strands, or cloth cards via
//! `{ id, rest, at, windFlutter }` control pins (`2..=48` grid, max `128` pins) without manual vertex skinning.

use crate::mesh::MeshData;
use glam::Vec2;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const MAX_WARP_PINS: usize = 128;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WarpPinSpec {
    pub id: String,
    #[serde(default)]
    pub rest: Option<[f32; 2]>,
    #[serde(default)]
    pub at: Option<[f32; 2]>,
    /// Semantic convenience anchor (`"start" | "end"`) mapped to mesh min/max Y when `rest` omitted.
    #[serde(default)]
    pub anchor: Option<String>,
    /// Optional stateless wind oscillation preset (`"gentle" | "breeze" | "strong"`).
    #[serde(default, alias = "windFlutter")]
    pub wind_flutter: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WarpOverrideSpec {
    pub target: String,
    #[serde(default = "default_mls_mode")]
    pub mode: String,
    #[serde(default)]
    pub pins: Vec<WarpPinSpec>,
}

fn default_mls_mode() -> String {
    "mls_grid".to_string()
}

#[derive(Debug, Clone, Copy)]
pub struct ResolvedWarpPin {
    pub rest: Vec2,
    pub target: Vec2,
}

pub fn validate_warp_override(spec: &WarpOverrideSpec, ctx: &str) -> Result<(), String> {
    if spec.target.trim().is_empty() {
        return Err(format!("[PERIKSA] {ctx}.target kosong"));
    }
    let m = spec.mode.trim().to_ascii_lowercase();
    if !matches!(m.as_str(), "" | "mls_grid" | "mls") {
        return Err(format!(
            "[PERIKSA] {ctx}.mode='{}' tidak valid (nilai valid: [mls_grid])",
            spec.mode
        ));
    }
    if spec.pins.len() > MAX_WARP_PINS {
        return Err(format!(
            "[PERIKSA] {ctx}.pins.len()={} melebihi batas {MAX_WARP_PINS}",
            spec.pins.len()
        ));
    }
    let mut ids = HashSet::with_capacity(spec.pins.len());
    for (pi, p) in spec.pins.iter().enumerate() {
        let id = p.id.trim();
        if id.is_empty() || !ids.insert(id) {
            return Err(format!("[PERIKSA] {ctx}.pins[{pi}].id '{}' kosong atau ganda", p.id));
        }
        if let Some(r) = p.rest {
            if !r[0].is_finite() || !r[1].is_finite() {
                return Err(format!("[PERIKSA] {ctx}.pins[{pi}].rest non-finite"));
            }
        }
        if let Some(a) = p.at {
            if !a[0].is_finite() || !a[1].is_finite() {
                return Err(format!("[PERIKSA] {ctx}.pins[{pi}].at non-finite"));
            }
        }
        if let Some(ref wf) = p.wind_flutter {
            let low = wf.trim().to_ascii_lowercase();
            if !low.is_empty() && !matches!(low.as_str(), "gentle" | "breeze" | "strong" | "none") {
                return Err(format!(
                    "[PERIKSA] {ctx}.pins[{pi}].windFlutter='{wf}' tidak valid (nilai valid: [gentle, breeze, strong, none])"
                ));
            }
        }
    }
    Ok(())
}

/// Evaluates closed-form 2D Rigid Moving Least Squares (Schaefer et al. / AniCraft ADR 0079)
/// at point `v` given `(rest, target)` control pins. Preserves local shape without stretching.
pub fn eval_rigid_mls_point(v: Vec2, pins: &[ResolvedWarpPin]) -> Vec2 {
    if pins.is_empty() {
        return v;
    }
    if pins.len() == 1 {
        return v + (pins[0].target - pins[0].rest);
    }

    let mut weights = Vec::with_capacity(pins.len());
    let mut w_sum = 0.0f32;
    let mut p_star = Vec2::ZERO;
    let mut q_star = Vec2::ZERO;
    for pin in pins {
        let d2 = v.distance_squared(pin.rest);
        if d2 < 1e-8 {
            return pin.target;
        }
        let w = 1.0 / d2;
        weights.push(w);
        w_sum += w;
        p_star += pin.rest * w;
        q_star += pin.target * w;
    }
    if w_sum <= 1e-8 {
        return v;
    }
    p_star /= w_sum;
    q_star /= w_sum;

    // Rigid rotation matrix sum over weighted relative pin coordinates
    let vp = v - p_star;
    let mut m00 = 0.0f32;
    let mut m01 = 0.0f32;
    for (pin, &w) in pins.iter().zip(weights.iter()) {
        let ph = pin.rest - p_star;
        let qh = pin.target - q_star;
        m00 += w * (ph.x * qh.x + ph.y * qh.y);
        m01 += w * (ph.x * qh.y - ph.y * qh.x);
    }
    let norm = (m00 * m00 + m01 * m01).sqrt();
    if norm <= 1e-7 {
        return v + (q_star - p_star);
    }
    let cos_r = m00 / norm;
    let sin_r = m01 / norm;
    let rotated = Vec2::new(cos_r * vp.x - sin_r * vp.y, sin_r * vp.x + cos_r * vp.y);
    q_star + rotated
}

/// Resolves semantic anchors (`"start"` / `"end"`) and stateless wind flutter onto concrete 2D pin positions,
/// then warps `mesh` XY coordinates in place using Rigid MLS.
pub fn apply_warp_override_to_mesh(mesh: &mut MeshData, spec: &WarpOverrideSpec, time_sec: f32) {
    if mesh.vertices.is_empty() || spec.pins.is_empty() {
        return;
    }
    let (mut min_p, mut max_p) = (Vec2::splat(f32::INFINITY), Vec2::splat(f32::NEG_INFINITY));
    for v in &mesh.vertices {
        min_p.x = min_p.x.min(v.pos[0]);
        min_p.y = min_p.y.min(v.pos[1]);
        max_p.x = max_p.x.max(v.pos[0]);
        max_p.y = max_p.y.max(v.pos[1]);
    }
    let mid_x = 0.5 * (min_p.x + max_p.x);

    let resolved: Vec<ResolvedWarpPin> = spec
        .pins
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let rest = if let Some(r) = p.rest {
                Vec2::from_array(r)
            } else {
                match p.anchor.as_deref().map(str::trim) {
                    Some("start") => Vec2::new(mid_x, max_p.y),
                    Some("end") => Vec2::new(mid_x, min_p.y),
                    _ => Vec2::new(mid_x, 0.5 * (min_p.y + max_p.y)),
                }
            };
            let mut target = p.at.map(Vec2::from_array).unwrap_or(rest);
            let (amp, hz) = match p.wind_flutter.as_deref().map(str::trim) {
                Some("gentle") => (0.025, 1.4),
                Some("breeze") => (0.048, 2.2),
                Some("strong") => (0.085, 3.3),
                _ => (0.0, 0.0),
            };
            if amp > 0.0 {
                let ph = i as f32 * 0.7;
                target.x += amp * (time_sec * std::f32::consts::TAU * hz + ph).sin();
                target.y += amp * 0.35 * (time_sec * std::f32::consts::TAU * (hz * 1.3) + ph).cos();
            }
            ResolvedWarpPin { rest, target }
        })
        .collect();

    for v in &mut mesh.vertices {
        let warped = eval_rigid_mls_point(Vec2::new(v.pos[0], v.pos[1]), &resolved);
        v.pos[0] = warped.x;
        v.pos[1] = warped.y;
    }
    mesh.compute_welded_smooth_normals();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::Vertex;

    #[test]
    fn rigid_mls_exact_at_pins_deterministic_and_rejects_excess_pins() {
        let pins = vec![
            ResolvedWarpPin { rest: Vec2::new(0.0, 0.0), target: Vec2::new(0.0, 0.0) },
            ResolvedWarpPin { rest: Vec2::new(0.0, 1.0), target: Vec2::new(0.4, 0.9) },
        ];
        assert!(eval_rigid_mls_point(pins[0].rest, &pins).distance(pins[0].target) < 1e-5);
        assert!(eval_rigid_mls_point(pins[1].rest, &pins).distance(pins[1].target) < 1e-5);

        let mut m1 = MeshData {
            vertices: vec![
                Vertex { pos: [0.0, 0.0, 0.0], normal: [0.0, 0.0, 1.0], smooth_normal: [0.0, 0.0, 1.0], uv: [0.0, 0.0] },
                Vertex { pos: [0.0, 0.5, 0.0], normal: [0.0, 0.0, 1.0], smooth_normal: [0.0, 0.0, 1.0], uv: [0.5, 0.5] },
                Vertex { pos: [0.0, 1.0, 0.0], normal: [0.0, 0.0, 1.0], smooth_normal: [0.0, 0.0, 1.0], uv: [1.0, 1.0] },
            ],
            indices: vec![0, 1, 2],
        };
        let mut m2 = m1.clone();
        let spec = WarpOverrideSpec {
            target: "scarf".into(),
            mode: "mls_grid".into(),
            pins: vec![
                WarpPinSpec { id: "root".into(), rest: None, at: None, anchor: Some("start".into()), wind_flutter: None },
                WarpPinSpec { id: "tip".into(), rest: None, at: Some([0.1, 0.1]), anchor: Some("end".into()), wind_flutter: Some("breeze".into()) },
            ],
        };
        apply_warp_override_to_mesh(&mut m1, &spec, 1.25);
        apply_warp_override_to_mesh(&mut m2, &spec, 1.25);
        for (a, b) in m1.vertices.iter().zip(m2.vertices.iter()) {
            assert_eq!(a.pos, b.pos);
        }

        let too_many = WarpOverrideSpec {
            target: "x".into(),
            mode: "mls_grid".into(),
            pins: (0..129).map(|i| WarpPinSpec { id: format!("p{i}"), rest: None, at: None, anchor: None, wind_flutter: None }).collect(),
        };
        assert!(validate_warp_override(&too_many, "w").unwrap_err().contains("[PERIKSA]"));
    }
}
