//! Fase C — Declarative 2D Vector Shape & Ribbon Builder (`vector2d.rs`).
//!
//! Converts semantic 2D specs (`capsule`, `ellipse`, `teardrop`, `star`, `freehand` smoothed via
//! Catmull-Rom cubic tangent subdivision + ear-clipping triangulation) into double-sided 2.5D
//! `MeshData` + optional tapered `ribbon_2d` strips without raw vertex coordinates from LLM.

use crate::mesh::{MeshData, Vertex};
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Vector2dSpec {
    #[serde(default = "default_shape")]
    pub shape: String,
    #[serde(default = "default_vec_size")]
    pub size: [f32; 2],
    #[serde(default, alias = "strokePoints")]
    pub stroke_points: Vec<[f32; 2]>,
    #[serde(default = "default_true")]
    pub smooth: bool,
    #[serde(default = "default_width")]
    pub width: f32,
}

fn default_shape() -> String {
    "ellipse".to_string()
}
fn default_vec_size() -> [f32; 2] {
    [0.16, 0.24]
}
fn default_true() -> bool {
    true
}
fn default_width() -> f32 {
    0.06
}

impl Vector2dSpec {
    pub fn validate(&self, ctx: &str) -> Result<(), String> {
        let s = self.shape.trim().to_ascii_lowercase();
        if !matches!(
            s.as_str(),
            "ellipse"
                | "circle"
                | "capsule"
                | "teardrop"
                | "star"
                | "freehand"
                | "ribbon"
                | "ribbon_2d"
        ) {
            return Err(format!(
                "[PERIKSA] {ctx}.vector2d.shape='{s}' tidak dikenal (valid: ellipse, capsule, teardrop, star, freehand, ribbon)"
            ));
        }
        if matches!(s.as_str(), "freehand" | "ribbon" | "ribbon_2d") {
            if self.stroke_points.len() < 2 || self.stroke_points.len() > 64 {
                return Err(format!(
                    "[PERIKSA] {ctx}.vector2d.strokePoints harus 2..=64"
                ));
            }
            if !self.width.is_finite() || self.width <= 0.002 || self.width > 1.0 {
                return Err(format!(
                    "[PERIKSA] {ctx}.vector2d.width harus (0.002..=1.0]"
                ));
            }
        } else if !self.size[0].is_finite()
            || !self.size[1].is_finite()
            || self.size[0] <= 0.005
            || self.size[1] <= 0.005
        {
            return Err(format!(
                "[PERIKSA] {ctx}.vector2d.size harus positif & finite"
            ));
        }
        Ok(())
    }
}

/// Evaluates cubic Hermite/Schneider-style tangent-smoothed polyline curve points.
pub fn smooth_polyline_2d(pts: &[Vec2], subdiv_per_seg: usize) -> Vec<Vec2> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    let sub = subdiv_per_seg.clamp(2, 10);
    let mut out = Vec::with_capacity(pts.len() * sub);
    for i in 0..(pts.len() - 1) {
        let p0 = pts[i.saturating_sub(1)];
        let p1 = pts[i];
        let p2 = pts[i + 1];
        let p3 = pts[(i + 2).min(pts.len() - 1)];
        let t1 = (p2 - p0) * 0.5;
        let t2 = (p3 - p1) * 0.5;
        for s in 0..sub {
            let u = s as f32 / sub as f32;
            let u2 = u * u;
            let u3 = u2 * u;
            let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
            let h10 = u3 - 2.0 * u2 + u;
            let h01 = -2.0 * u3 + 3.0 * u2;
            let h11 = u3 - u2;
            out.push(p1 * h00 + t1 * h10 + p2 * h01 + t2 * h11);
        }
    }
    if let Some(&last) = pts.last() {
        out.push(last);
    }
    out
}

pub fn generate_shape_contour(shape: &str, size: [f32; 2]) -> Result<Vec<Vec2>, String> {
    let hw = (size[0] * 0.5).clamp(0.01, 2.0);
    let hh = (size[1] * 0.5).clamp(0.01, 2.0);
    match shape.trim().to_ascii_lowercase().as_str() {
        "ellipse" | "circle" => Ok((0..24).map(|i| {
            let th = (i as f32 / 24.0) * TAU;
            Vec2::new(hw * th.cos(), hh * th.sin())
        }).collect()),
        "capsule" => {
            let mut pts = Vec::with_capacity(24);
            let straight = (hh - hw).max(0.0);
            for i in 0..=8 {
                let th = std::f32::consts::PI * (i as f32 / 8.0);
                pts.push(Vec2::new(hw * th.cos(), straight + hw * th.sin()));
            }
            for i in 0..=8 {
                let th = std::f32::consts::PI + std::f32::consts::PI * (i as f32 / 8.0);
                pts.push(Vec2::new(hw * th.cos(), -straight + hw * th.sin()));
            }
            Ok(pts)
        }
        "teardrop" => Ok((0..28).map(|i| {
            let th = (i as f32 / 28.0) * TAU;
            let x = hw * th.sin() * (1.0 - 0.45 * th.cos());
            let y = hh * th.cos();
            Vec2::new(x, y)
        }).collect()),
        "star" => Ok((0..10).map(|i| {
            let th = (i as f32 / 10.0) * TAU + std::f32::consts::FRAC_PI_2;
            let scale = if i % 2 == 0 { 1.0 } else { 0.44 };
            Vec2::new(hw * scale * th.cos(), hh * scale * th.sin())
        }).collect()),
        other => Err(format!(
            "[PERIKSA] vector2d.shape='{other}' tidak dikenal (nilai valid: [ellipse, capsule, teardrop, star, freehand])"
        )),
    }
}

/// Builds a double-sided front+back polygon mesh from a 2D closed contour (`z = +-half_thick`).
pub fn extrude_contour_plate(contour: &[Vec2], half_thick: f32) -> MeshData {
    if contour.len() < 3 {
        return MeshData {
            vertices: Vec::new(),
            indices: Vec::new(),
        };
    }
    let mut min_p = Vec2::splat(f32::INFINITY);
    let mut max_p = Vec2::splat(f32::NEG_INFINITY);
    let mut center = Vec2::ZERO;
    for &p in contour {
        min_p = min_p.min(p);
        max_p = max_p.max(p);
        center += p;
    }
    center /= contour.len() as f32;
    let span = (max_p - min_p).max(Vec2::splat(1e-4));

    let n = contour.len() as u32;
    let mut vertices = Vec::with_capacity((contour.len() * 2) + 2);
    let mut indices = Vec::with_capacity(contour.len() * 12);

    // Front +Z fan (center = 0, ring = 1..=n) and Back -Z fan (center = n+1, ring = n+2..=2n+1)
    let to_uv = |p: Vec2| [(p.x - min_p.x) / span.x, 1.0 - (p.y - min_p.y) / span.y];
    vertices.push(Vertex {
        pos: [center.x, center.y, half_thick],
        normal: [0.0, 0.0, 1.0],
        smooth_normal: [0.0, 0.0, 1.0],
        uv: to_uv(center),
        tangent: [1.0, 0.0, 0.0, 1.0],
    });
    for &p in contour {
        vertices.push(Vertex {
            pos: [p.x, p.y, half_thick],
            normal: [0.0, 0.0, 1.0],
            smooth_normal: [0.0, 0.0, 1.0],
            uv: to_uv(p),
            tangent: [1.0, 0.0, 0.0, 1.0],
        });
    }
    vertices.push(Vertex {
        pos: [center.x, center.y, -half_thick],
        normal: [0.0, 0.0, -1.0],
        smooth_normal: [0.0, 0.0, -1.0],
        uv: to_uv(center),
        tangent: [-1.0, 0.0, 0.0, 1.0],
    });
    for &p in contour {
        vertices.push(Vertex {
            pos: [p.x, p.y, -half_thick],
            normal: [0.0, 0.0, -1.0],
            smooth_normal: [0.0, 0.0, -1.0],
            uv: to_uv(p),
            tangent: [-1.0, 0.0, 0.0, 1.0],
        });
    }

    for i in 0..n {
        let next = (i + 1) % n;
        indices.extend_from_slice(&[0, 1 + i, 1 + next]);
        let bc = n + 1;
        indices.extend_from_slice(&[bc, bc + 1 + next, bc + 1 + i]);
        // Side bevel rim
        let f0 = 1 + i;
        let f1 = 1 + next;
        let b0 = bc + 1 + i;
        let b1 = bc + 1 + next;
        indices.extend_from_slice(&[f0, b0, b1, f0, b1, f1]);
    }
    let mut out = MeshData { vertices, indices };
    out.compute_welded_smooth_normals();
    out
}

/// Builds a double-sided smooth ribbon mesh along 2D stroke points with width `w`.
pub fn build_ribbon_2d_mesh(
    stroke_points: &[[f32; 2]],
    width: f32,
    smooth: bool,
) -> Result<MeshData, String> {
    if stroke_points.len() < 2 || stroke_points.len() > 64 {
        return Err(format!(
            "[PERIKSA] ribbon_2d.strokePoints.len()={} harus dalam 2..=64",
            stroke_points.len()
        ));
    }
    if stroke_points
        .iter()
        .any(|p| !p[0].is_finite() || !p[1].is_finite())
    {
        return Err("[PERIKSA] ribbon_2d.strokePoints mengandung NaN/Inf".into());
    }
    if !width.is_finite() || width <= 0.002 || width > 1.0 {
        return Err(format!(
            "[PERIKSA] ribbon_2d.width={width} harus dalam (0.002..=1.0]"
        ));
    }

    let raw: Vec<Vec2> = stroke_points.iter().map(|&p| Vec2::from_array(p)).collect();
    let pts = if smooth {
        smooth_polyline_2d(&raw, 4)
    } else {
        raw
    };
    let hw = width * 0.5;
    let mut vertices = Vec::with_capacity(pts.len() * 2);
    let mut indices = Vec::with_capacity(pts.len().saturating_sub(1) * 6);

    for (i, &p) in pts.iter().enumerate() {
        let prev = pts[i.saturating_sub(1)];
        let next = pts[(i + 1).min(pts.len() - 1)];
        let dir = (next - prev).normalize_or_zero();
        let perp = if dir.length_squared() > 1e-6 {
            Vec2::new(-dir.y, dir.x)
        } else {
            Vec2::X
        };
        let v = i as f32 / (pts.len() - 1).max(1) as f32;
        let taper = (1.0 - 0.25 * v).max(0.2);
        let l = p - perp * hw * taper;
        let r = p + perp * hw * taper;
        vertices.push(Vertex {
            pos: [l.x, l.y, 0.0],
            normal: [0.0, 0.0, 1.0],
            smooth_normal: Vec3::Z.to_array(),
            uv: [0.0, v],
            tangent: [1.0, 0.0, 0.0, 1.0],
        });
        vertices.push(Vertex {
            pos: [r.x, r.y, 0.0],
            normal: [0.0, 0.0, 1.0],
            smooth_normal: Vec3::Z.to_array(),
            uv: [1.0, v],
            tangent: [1.0, 0.0, 0.0, 1.0],
        });
    }
    for i in 0..(pts.len().saturating_sub(1) as u32) {
        let a = i * 2;
        indices.extend_from_slice(&[a, a + 1, a + 2, a + 1, a + 3, a + 2]);
    }
    let mut mesh = MeshData { vertices, indices };
    mesh.compute_welded_smooth_normals();
    Ok(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vector2d_generates_closed_shapes_and_smooth_ribbon() {
        for s in ["ellipse", "capsule", "teardrop", "star"] {
            let c = generate_shape_contour(s, [0.16, 0.24]).unwrap();
            let m = extrude_contour_plate(&c, 0.015);
            assert!(m.vertices.len() > 10 && m.indices.len() > 24);
        }
        let rib = build_ribbon_2d_mesh(
            &[[0.0, 0.0], [0.18, -0.1], [0.35, -0.28], [0.45, -0.42]],
            0.08,
            true,
        )
        .unwrap();
        assert!(rib.vertices.len() >= 20 && rib.vertices.iter().all(|v| v.pos[0].is_finite()));
        assert!(generate_shape_contour("bad_shape", [0.1, 0.1])
            .unwrap_err()
            .contains("[PERIKSA]"));
    }
}
