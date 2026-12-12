//! Anime 2D-in-3D Vector Stroke FX (`geometry::stroke_fx`).
//!
//! Converts expressive 3D polylines (sword slash arcs, motion speed-lines, cartoon cel strokes)
//! into clean watertight volumetric ribbon [`PolyMesh`] geometry ready for `render-gpu` toon
//! shading and `.glb` export — reinforcing Aetheria's #1 Smooth Anime Film target.

use crate::core::math::Vec3;
use crate::core::mesh::{Material, PolyMesh};
use serde::{Deserialize, Serialize};
use smallvec::smallvec;
use std::f64::consts::PI;

/// Single sample along a 3D stylized vector stroke.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StrokePoint {
    pub pos: [f64; 3],
    pub radius: f64,
}

/// Vector stroke curve definition with stylized taper & color.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnimeStrokeSpec {
    pub points: Vec<StrokePoint>,
    #[serde(default = "default_stroke_sides")]
    pub radial_sides: usize,
    #[serde(default = "default_stroke_color")]
    pub color: [f32; 4],
    #[serde(default = "default_stroke_emissive")]
    pub emissive: [f32; 3],
}

fn default_stroke_sides() -> usize {
    4
}
fn default_stroke_color() -> [f32; 4] {
    [1.0, 0.96, 0.85, 1.0]
}
fn default_stroke_emissive() -> [f32; 3] {
    [0.45, 0.42, 0.35]
}

/// Converts a 3D [`AnimeStrokeSpec`] polyline into a watertight closed tubular [`PolyMesh`]
/// using parallel-transport Frenet frames so twisted ribbons never pinch or invert.
pub fn stroke_to_polymesh(spec: &AnimeStrokeSpec, op_id: u32) -> Result<PolyMesh, String> {
    if spec.points.len() < 2 {
        return Err("stroke_fx requires at least 2 stroke points".to_string());
    }
    let sides = spec.radial_sides.clamp(3, 16);
    let mut mesh = PolyMesh::new();
    mesh.materials.push(Material {
        name: "anime_stroke_fx".to_string(),
        color: spec.color,
        metallic: 0.0,
        roughness: 0.25,
        emissive: spec.emissive,
        emissive_strength: 1.0,
        transmission: 0.0,
        ior: 1.0,
        double_sided: true,
        ..Default::default()
    });

    let pts: Vec<Vec3> = spec
        .points
        .iter()
        .map(|p| Vec3::new(p.pos[0], p.pos[1], p.pos[2]))
        .collect();

    // Compute tangents per station
    let n_pts = pts.len();
    let mut tangents = Vec::with_capacity(n_pts);
    for i in 0..n_pts {
        let dir = if i == 0 {
            pts[1] - pts[0]
        } else if i + 1 == n_pts {
            pts[i] - pts[i - 1]
        } else {
            pts[i + 1] - pts[i - 1]
        };
        let t = dir.normalized();
        tangents.push(if t.len_sq() > 1e-12 { t } else { Vec3::Z });
    }

    // Parallel transport frame
    let t0 = tangents[0];
    let up_seed = if t0.z.abs() < 0.9 { Vec3::Z } else { Vec3::X };
    let mut normal = t0.cross(up_seed).normalized();
    let mut rings: Vec<Vec<usize>> = Vec::with_capacity(n_pts);

    for i in 0..n_pts {
        if i > 0 {
            let prev_t = tangents[i - 1];
            let cur_t = tangents[i];
            let axis = prev_t.cross(cur_t);
            let axis_len = axis.len();
            if axis_len > 1e-7 {
                let k = axis * (1.0 / axis_len);
                let cos_a = prev_t.dot(cur_t).clamp(-1.0, 1.0);
                let sin_a = axis_len.min(1.0);
                // Rodrigues rotation formula
                normal = (normal * cos_a
                    + k.cross(normal) * sin_a
                    + k * (k.dot(normal) * (1.0 - cos_a)))
                .normalized();
            }
        }
        let binormal = tangents[i].cross(normal).normalized();
        let rad = spec.points[i].radius.max(0.0008);
        let mut ring = Vec::with_capacity(sides);
        for s in 0..sides {
            let theta = (s as f64) * (2.0 * PI / (sides as f64));
            let p = pts[i] + (normal * theta.cos() + binormal * theta.sin()) * rad;
            ring.push(mesh.add_vert(p));
        }
        rings.push(ring);
    }

    // Connect rings
    for i in 0..(n_pts - 1) {
        let r0 = &rings[i];
        let r1 = &rings[i + 1];
        for s in 0..sides {
            let sn = (s + 1) % sides;
            let fi = mesh.add_face(smallvec![r0[s], r0[sn], r1[sn], r1[s]], op_id, None);
            mesh.faces[fi].tags.push("stroke_fx".to_string());
        }
    }

    // Cap both ends for watertightness
    let start_cap: Vec<usize> = rings[0].iter().copied().rev().collect();
    let f_start = mesh.add_face(start_cap, op_id, None);
    mesh.faces[f_start].tags.push("stroke_cap".to_string());

    let end_cap: Vec<usize> = rings[n_pts - 1].clone();
    let f_end = mesh.add_face(end_cap, op_id, None);
    mesh.faces[f_end].tags.push("stroke_cap".to_string());

    Ok(mesh)
}

/// Generates an anime sword-slash crescent arc polyline mesh centered at `origin`.
pub fn generate_slash_arc_mesh(
    origin: [f64; 3],
    radius: f64,
    start_deg: f64,
    end_deg: f64,
    max_width: f64,
    segments: usize,
    color: [f32; 4],
    op_id: u32,
) -> Result<PolyMesh, String> {
    let segs = segments.clamp(6, 48);
    let r = radius.max(0.05);
    let mut points = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let u = (i as f64) / (segs as f64);
        let ang = (start_deg + (end_deg - start_deg) * u).to_radians();
        // Sharp tapered ends with broad blade belly
        let envelope = (PI * u).sin().powf(0.85);
        points.push(StrokePoint {
            pos: [
                origin[0] + r * ang.cos(),
                origin[1] + r * ang.sin(),
                origin[2],
            ],
            radius: (max_width * envelope).max(0.001),
        });
    }
    stroke_to_polymesh(
        &AnimeStrokeSpec {
            points,
            radial_sides: 4,
            color,
            emissive: [color[0] * 0.5, color[1] * 0.5, color[2] * 0.5],
        },
        op_id,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::invariants::MeshInvariants;

    #[test]
    fn anime_slash_arc_stroke_fx_is_watertight_and_zero_non_manifold() {
        let mesh = generate_slash_arc_mesh(
            [0.0, 0.0, 1.1],
            0.85,
            -35.0,
            135.0,
            0.045,
            18,
            [0.45, 0.85, 1.0, 1.0],
            10,
        )
        .expect("slash arc builds");
        let inv = MeshInvariants::compute(&mesh);
        assert!(inv.watertight, "slash arc stroke must be watertight");
        assert_eq!(inv.non_manifold_edges, 0);
        assert!(inv.faces >= 40);
    }
}
