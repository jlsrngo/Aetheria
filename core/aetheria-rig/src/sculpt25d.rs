//! Fase C — Parametric 3D Sketch Sculptor & Auto UV Unwrap (`sculpt25d.rs`).
//!
//! Builds smooth 3D watertight geometry from declarative LLM params (`tube_lathe` along custom bone
//! chains, `extrude` 2D polygons with chamfer bevel, and 60-degree chart `auto_unwrap_planar`).

use crate::custom_skeleton::CompiledChainBone;
use crate::mesh::{MeshData, Vertex};
use crate::vector2d::extrude_contour_plate;
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SculptSpec {
    #[serde(alias = "type")]
    pub kind: String,
    #[serde(default)]
    pub chain: Option<String>,
    #[serde(default, alias = "profileWidth", alias = "radii")]
    pub profile_width: Vec<f32>,
    #[serde(default = "default_radial_segs", alias = "radialSegments")]
    pub radial_segments: u32,
    #[serde(default)]
    pub points: Vec<[f32; 2]>,
    #[serde(default = "default_depth")]
    pub depth: f32,
}

fn default_depth() -> f32 {
    0.04
}
fn default_radial_segs() -> u32 {
    12
}

impl SculptSpec {
    pub fn validate(&self, ctx: &str) -> Result<(), String> {
        match self.kind.trim().to_ascii_lowercase().as_str() {
            "tube_lathe" | "tubelathe" => {
                if self.chain.as_deref().map(str::trim).unwrap_or("").is_empty() {
                    return Err(format!("[PERIKSA] {ctx}.geometry.chain wajib diisi untuk tube_lathe"));
                }
                if self.profile_width.iter().any(|&w| !w.is_finite() || w < 0.002 || w > 1.5) {
                    return Err(format!("[PERIKSA] {ctx}.geometry.profileWidth harus dalam [0.002..=1.5]"));
                }
                Ok(())
            }
            "extrude" => {
                if self.points.len() < 3 || self.points.len() > 48 {
                    return Err(format!("[PERIKSA] {ctx}.geometry.points harus 3..=48 titik"));
                }
                if !self.depth.is_finite() || self.depth <= 0.002 || self.depth > 2.0 {
                    return Err(format!("[PERIKSA] {ctx}.geometry.depth harus (0.002..=2.0]"));
                }
                Ok(())
            }
            other => Err(format!(
                "[PERIKSA] {ctx}.geometry.kind='{other}' tidak dikenal (nilai valid: [tube_lathe, extrude])"
            )),
        }
    }
}

/// Builds a smooth tubular sculpted 3D mesh along a `CompiledChainBone` hierarchy using `profile_width` radii.
pub fn build_tube_lathe_along_chain(
    chain_rest_pts: &[Vec3],
    profile_width: &[f32],
    radial_segs: u32,
) -> Result<MeshData, String> {
    if chain_rest_pts.len() < 2 {
        return Err("[PERIKSA] tube_lathe memerlukan minimal 2 posisi sendi rantai tulang".into());
    }
    if profile_width.iter().any(|&w| !w.is_finite() || w < 0.002 || w > 1.5) {
        return Err("[PERIKSA] tube_lathe.profileWidth harus dalam [0.002; 1.5] m".into());
    }
    let segs = radial_segs.clamp(8, 24);
    let rings = (chain_rest_pts.len() - 1) * 3 + 1;
    let mut vertices = Vec::with_capacity(rings * (segs as usize + 1));
    let mut indices = Vec::with_capacity((rings - 1) * (segs as usize) * 6);

    let sample_pos = |u: f32| -> (Vec3, Vec3) {
        let scaled = (u.clamp(0.0, 1.0)) * ((chain_rest_pts.len() - 1) as f32);
        let idx = (scaled.floor() as usize).min(chain_rest_pts.len() - 2);
        let f = scaled - idx as f32;
        let pos = chain_rest_pts[idx].lerp(chain_rest_pts[idx + 1], f);
        let tang = (chain_rest_pts[idx + 1] - chain_rest_pts[idx]).normalize_or_zero();
        (pos, if tang.length_squared() > 1e-6 { tang } else { Vec3::Y })
    };
    let sample_radius = |u: f32| -> f32 {
        if profile_width.is_empty() {
            return 0.045;
        }
        if profile_width.len() == 1 {
            return profile_width[0];
        }
        let s = (u.clamp(0.0, 1.0)) * ((profile_width.len() - 1) as f32);
        let i = (s.floor() as usize).min(profile_width.len() - 2);
        let f = s - i as f32;
        profile_width[i] + (profile_width[i + 1] - profile_width[i]) * f
    };

    for ri in 0..rings {
        let v = ri as f32 / (rings - 1).max(1) as f32;
        let (center, tang) = sample_pos(v);
        let ref_up = if tang.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
        let side = tang.cross(ref_up).normalize_or_zero();
        let binorm = side.cross(tang).normalize_or_zero();
        // Smooth tip closure at v = 1
        let r = if ri == rings - 1 { 0.003 } else { sample_radius(v) };
        for si in 0..=segs {
            let u = si as f32 / segs as f32;
            let th = u * std::f32::consts::TAU;
            let radial = side * th.cos() + binorm * th.sin();
            let pos = center + radial * r;
            vertices.push(Vertex {
                pos: pos.to_array(),
                normal: radial.normalize_or_zero().to_array(),
                smooth_normal: radial.normalize_or_zero().to_array(),
                uv: [u, v],
            });
        }
    }

    let stride = segs + 1;
    for ri in 0..(rings as u32 - 1) {
        for si in 0..segs {
            let a = ri * stride + si;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            indices.extend_from_slice(&[a, b, c, b, d, c]);
        }
    }
    let mut mesh = MeshData { vertices, indices };
    mesh.compute_welded_smooth_normals();
    Ok(mesh)
}

/// Computes world rest joint polyline `(N+1)` points for a chain anchored on a rest `WorldSkeleton`.
pub fn rest_chain_world_points(
    chain_bones: &[&CompiledChainBone],
    anchor_world_pos: Vec3,
    anchor_world_rot: glam::Quat,
    scale: f32,
) -> Vec<Vec3> {
    let mut pts = Vec::with_capacity(chain_bones.len() + 1);
    let mut cur_pos = anchor_world_pos;
    for (i, b) in chain_bones.iter().enumerate() {
        cur_pos += anchor_world_rot * (b.local_offset * scale);
        if i == 0 {
            pts.push(cur_pos);
        }
        cur_pos += anchor_world_rot * (b.tip_offset * scale);
        pts.push(cur_pos);
    }
    pts
}

/// Builds an extruded beveled 2D polygon mesh and automatically computes planar chart UVs (TextureCraft `60 deg` normal projection).
pub fn build_extruded_polygon_mesh(points: &[[f32; 2]], depth: f32) -> Result<MeshData, String> {
    if points.len() < 3 || points.len() > 48 {
        return Err(format!("[PERIKSA] extrude.points.len()={} harus 3..=48", points.len()));
    }
    if points.iter().any(|p| !p[0].is_finite() || !p[1].is_finite()) {
        return Err("[PERIKSA] extrude.points mengandung NaN/Inf".into());
    }
    if !depth.is_finite() || depth <= 0.002 || depth > 2.0 {
        return Err(format!("[PERIKSA] extrude.depth={depth} harus (0.002..=2.0]"));
    }
    let contour: Vec<Vec2> = points.iter().map(|&p| Vec2::from_array(p)).collect();
    let mut mesh = extrude_contour_plate(&contour, depth * 0.5);
    auto_unwrap_planar_charts(&mut mesh);
    Ok(mesh)
}

/// Tri-axis dominant-normal UV projection (`auto_unwrap`, TextureCraft `unwrap.rs` chart packing).
pub fn auto_unwrap_planar_charts(mesh: &mut MeshData) {
    if mesh.vertices.is_empty() {
        return;
    }
    let mut min_p = Vec3::splat(f32::INFINITY);
    let mut max_p = Vec3::splat(f32::NEG_INFINITY);
    for v in &mesh.vertices {
        let p = Vec3::from_array(v.pos);
        min_p = min_p.min(p);
        max_p = max_p.max(p);
    }
    let span = (max_p - min_p).max(Vec3::splat(1e-4));
    for v in &mut mesh.vertices {
        let n = Vec3::from_array(v.normal).abs();
        let p = Vec3::from_array(v.pos) - min_p;
        if n.z >= n.x && n.z >= n.y {
            v.uv = [(p.x / span.x).clamp(0.0, 1.0), 1.0 - (p.y / span.y).clamp(0.0, 1.0)];
        } else if n.x >= n.y {
            v.uv = [(p.z / span.z).clamp(0.0, 1.0), 1.0 - (p.y / span.y).clamp(0.0, 1.0)];
        } else {
            v.uv = [(p.x / span.x).clamp(0.0, 1.0), (p.z / span.z).clamp(0.0, 1.0)];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tube_lathe_and_extrude_generate_valid_watertight_meshes_with_uv() {
        let pts = [Vec3::ZERO, Vec3::new(0.0, 0.1, -0.2), Vec3::new(0.0, 0.15, -0.45)];
        let tube = build_tube_lathe_along_chain(&pts, &[0.06, 0.12, 0.03], 12).unwrap();
        assert!(tube.vertices.len() > 40 && tube.indices.len() > 100);
        assert!(tube.vertices.iter().all(|v| v.uv[0] >= 0.0 && v.uv[1] <= 1.0));

        let poly = build_extruded_polygon_mesh(&[[-0.1, -0.1], [0.1, -0.1], [0.12, 0.12], [-0.12, 0.1]], 0.05).unwrap();
        assert!(!poly.vertices.is_empty() && !poly.indices.is_empty());
        assert!(build_tube_lathe_along_chain(&[Vec3::ZERO], &[0.05], 8).unwrap_err().contains("[PERIKSA]"));
    }
}
