//! M2.2 — Semi-open procedural 3D part mesh generator (`box`, `sphere`, `capsule`, `lathe`, `sweep`).
//!
//! Guarantees:
//! - Deterministic vertex/index buffers (G1).
//! - Welded smooth normals (`compute_welded_smooth_normals`) for spike-free inverted-hull outlines.
//! - Separate CCW geometry for `mirror_x` (never negative scale, preserving `wgpu::Face::Back` culling).
//! - Hard vertex budget `<= 4,000` vertices per part (G3).

use crate::mesh::{MeshData, Vertex};
use crate::part_spec::PartSpec;
use glam::{Vec2, Vec3};
use std::f32::consts::{PI, TAU};

pub const MAX_VERTS_PER_PART: usize = 4_000;

#[derive(Debug, Clone, Copy)]
pub struct MeshBounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl MeshBounds {
    pub fn half_extents(self) -> Vec3 {
        (self.max - self.min) * 0.5
    }

    pub fn center(self) -> Vec3 {
        (self.min + self.max) * 0.5
    }
}

pub fn compute_bounds(mesh: &MeshData) -> MeshBounds {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for v in &mesh.vertices {
        let p = Vec3::from_array(v.pos);
        min = min.min(p);
        max = max.max(p);
    }
    if !min.is_finite() || !max.is_finite() {
        return MeshBounds {
            min: Vec3::ZERO,
            max: Vec3::ZERO,
        };
    }
    MeshBounds { min, max }
}

/// Builds a `MeshData` from a validated `PartSpec`.
/// When `mirror_x` is true, mirrors geometry across X=0 and flips triangle winding to preserve CCW.
pub fn build_part_mesh(spec: &PartSpec, mirror_x: bool) -> Result<MeshData, String> {
    let mut mesh = match spec.prim.as_str() {
        "box" => {
            let sz = spec
                .size
                .ok_or_else(|| format!("[PERIKSA] part '{}': size wajib untuk box", spec.id))?;
            let round = spec.round.unwrap_or(0.0);
            build_rounded_box(sz, round)
        }
        "sphere" => {
            let sz = spec
                .size
                .ok_or_else(|| format!("[PERIKSA] part '{}': size wajib untuk sphere", spec.id))?;
            build_ellipsoid(sz, 16, 20)
        }
        "capsule" => {
            let sz = spec
                .size
                .ok_or_else(|| format!("[PERIKSA] part '{}': size wajib untuk capsule", spec.id))?;
            build_capsule_scaled(sz, 18, 6)
        }
        "lathe" => {
            let prof = spec
                .profile
                .as_ref()
                .ok_or_else(|| format!("[PERIKSA] part '{}': profile wajib untuk lathe", spec.id))?;
            build_lathe(prof, 24)
        }
        "sweep" => {
            let path = spec
                .path
                .as_ref()
                .ok_or_else(|| format!("[PERIKSA] part '{}': path wajib untuk sweep", spec.id))?;
            let radii = spec.radius_profile.as_ref().ok_or_else(|| {
                format!("[PERIKSA] part '{}': radiusProfile wajib untuk sweep", spec.id)
            })?;
            build_sweep(path, radii, spec.size, 14)
        }
        other => {
            return Err(format!(
                "[PERIKSA] part '{}': prim '{}' tidak dikenal",
                spec.id, other
            ));
        }
    };

    if !spec.modifiers.is_empty() {
        crate::mesh_modifiers::apply_modifiers(&mut mesh, &spec.modifiers, &spec.id)?;
    }

    if mirror_x {
        mirror_mesh_x_ccw(&mut mesh);
    }

    if mesh.vertices.len() > MAX_VERTS_PER_PART {
        return Err(format!(
            "[PERIKSA] part '{}': jumlah vertex {} melebihi batas G3 ({})",
            spec.id,
            mesh.vertices.len(),
            MAX_VERTS_PER_PART
        ));
    }

    mesh.compute_welded_smooth_normals();
    Ok(mesh)
}

fn mirror_mesh_x_ccw(mesh: &mut MeshData) {
    for v in &mut mesh.vertices {
        v.pos[0] = -v.pos[0];
        v.normal[0] = -v.normal[0];
        v.uv[0] = 1.0 - v.uv[0];
    }
    for tri in mesh.indices.chunks_exact_mut(3) {
        tri.swap(1, 2);
    }
}

/// Box (or bevelled rounded box when `round > 0.0005`) centered at origin.
/// Each of the 6 faces carries `[0,1]x[0,1]` UV so decals map cleanly onto any face.
fn build_rounded_box(size: [f32; 3], round: f32) -> MeshData {
    let half = Vec3::new(size[0] * 0.5, size[1] * 0.5, size[2] * 0.5);
    let min_half = half.x.min(half.y).min(half.z);
    let r = round.clamp(0.0, min_half * 0.45);
    let sub: u32 = if r > 0.0005 { 4 } else { 1 };
    let inner = (half - Vec3::splat(r)).max(Vec3::ZERO);

    let faces: [(Vec3, Vec3, Vec3); 6] = [
        // (normal, right (+u), up (-v so v=0 is top))
        (Vec3::Z, Vec3::X, Vec3::Y),     // +Z front
        (Vec3::NEG_Z, Vec3::NEG_X, Vec3::Y), // -Z back
        (Vec3::X, Vec3::NEG_Z, Vec3::Y), // +X right
        (Vec3::NEG_X, Vec3::Z, Vec3::Y), // -X left
        (Vec3::Y, Vec3::X, Vec3::NEG_Z), // +Y top
        (Vec3::NEG_Y, Vec3::X, Vec3::Z), // -Y bottom
    ];

    let mut vertices = Vec::with_capacity((6 * (sub + 1) * (sub + 1)) as usize);
    let mut indices = Vec::with_capacity((6 * sub * sub * 6) as usize);

    for (fnorm, right, up) in faces {
        let base = vertices.len() as u32;
        for iy in 0..=sub {
            let v = iy as f32 / sub as f32;
            let sy = 1.0 - 2.0 * v; // +1 at top (v=0), -1 at bottom (v=1)
            for ix in 0..=sub {
                let u = ix as f32 / sub as f32;
                let sx = 2.0 * u - 1.0; // -1 at left (u=0), +1 at right (u=1)
                let raw = fnorm * half + right * (sx * half) + up * (sy * half);
                let (pos, n) = if r > 0.0005 {
                    let clamped = Vec3::new(
                        raw.x.clamp(-inner.x, inner.x),
                        raw.y.clamp(-inner.y, inner.y),
                        raw.z.clamp(-inner.z, inner.z),
                    );
                    let delta = raw - clamped;
                    let n = if delta.length_squared() > 1e-10 {
                        delta.normalize()
                    } else {
                        fnorm
                    };
                    (clamped + n * r, n)
                } else {
                    (raw, fnorm)
                };
                vertices.push(Vertex {
                    pos: pos.to_array(),
                    normal: n.to_array(),
                    smooth_normal: n.to_array(),
                    uv: [u, v],
                });
            }
        }
        let stride = sub + 1;
        for iy in 0..sub {
            for ix in 0..sub {
                let a = base + iy * stride + ix;
                let b = a + 1;
                let c = a + stride;
                let d = c + 1;
                // (u right, v down) => a(tl), c(bl), b(tr) is CCW looking against +fnorm
                indices.extend_from_slice(&[a, c, b, b, c, d]);
            }
        }
    }

    MeshData { vertices, indices }
}

fn build_ellipsoid(size: [f32; 3], rings: u32, segs: u32) -> MeshData {
    let half = Vec3::new(size[0] * 0.5, size[1] * 0.5, size[2] * 0.5);
    let inv_half = Vec3::new(1.0 / half.x, 1.0 / half.y, 1.0 / half.z);
    let mut vertices = Vec::with_capacity(((rings + 1) * (segs + 1)) as usize);
    let mut indices = Vec::with_capacity((rings * segs * 6) as usize);

    for iy in 0..=rings {
        let v = iy as f32 / rings as f32;
        let phi = v * PI;
        let sin_p = phi.sin();
        let cos_p = phi.cos();
        for ix in 0..=segs {
            let u = ix as f32 / segs as f32;
            let theta = u * TAU;
            let unit = Vec3::new(sin_p * theta.sin(), cos_p, sin_p * theta.cos());
            let pos = unit * half;
            let n = (unit * inv_half).normalize_or_zero();
            let n = if n.length_squared() > 1e-6 { n } else { unit };
            vertices.push(Vertex {
                pos: pos.to_array(),
                normal: n.to_array(),
                smooth_normal: n.to_array(),
                uv: [u, v],
            });
        }
    }

    let stride = segs + 1;
    for iy in 0..rings {
        for ix in 0..segs {
            let a = iy * stride + ix;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    MeshData { vertices, indices }
}

fn build_capsule_scaled(size: [f32; 3], segs: u32, hemi: u32) -> MeshData {
    let rx = size[0] * 0.5;
    let rz = size[2] * 0.5;
    let r_avg = ((rx + rz) * 0.5).min(size[1] * 0.48);
    let cyl_len = (size[1] - 2.0 * r_avg).max(0.001);
    let y_shift = -size[1] * 0.5;

    let mut rings: Vec<(f32, f32, f32, f32)> = Vec::new();
    for i in 0..=hemi {
        let phi = (i as f32 / hemi as f32) * (PI * 0.5);
        let y = r_avg + cyl_len + r_avg * phi.cos() + y_shift;
        rings.push((y, phi.sin(), phi.cos(), phi.sin()));
    }
    for i in 0..=hemi {
        let phi = (PI * 0.5) + (i as f32 / hemi as f32) * (PI * 0.5);
        let y = r_avg + r_avg * phi.cos() + y_shift;
        rings.push((y, phi.sin(), phi.cos(), phi.sin()));
    }

    let ring_count = rings.len() as u32;
    let mut vertices = Vec::with_capacity((ring_count * (segs + 1)) as usize);
    let mut indices = Vec::with_capacity(((ring_count - 1) * segs * 6) as usize);

    for (ri, &(y, s_rad, ny, nr)) in rings.iter().enumerate() {
        let v = ri as f32 / (ring_count - 1).max(1) as f32;
        for si in 0..=segs {
            let u = si as f32 / segs as f32;
            let theta = u * TAU;
            let pos = Vec3::new(rx * s_rad * theta.sin(), y, rz * s_rad * theta.cos());
            let n = Vec3::new(
                nr * theta.sin() / rx.max(1e-4),
                ny / r_avg.max(1e-4),
                nr * theta.cos() / rz.max(1e-4),
            )
            .normalize_or_zero();
            vertices.push(Vertex {
                pos: pos.to_array(),
                normal: n.to_array(),
                smooth_normal: n.to_array(),
                uv: [u, v],
            });
        }
    }

    let stride = segs + 1;
    for ri in 0..(ring_count - 1) {
        for si in 0..segs {
            let a = ri * stride + si;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    MeshData { vertices, indices }
}

/// Rotational lathe around Y axis from `profile = [[y, r], ...]`.
/// UV: `u = theta / TAU` around circumference, `v = normalized arc length` along profile.
fn build_lathe(profile: &[[f32; 2]], segs: u32) -> MeshData {
    // Ensure profile runs top-to-bottom (+Y to -Y) so ring order gives outward CCW winding.
    let mut pts: Vec<Vec2> = profile.iter().map(|&[y, r]| Vec2::new(y, r)).collect();
    if pts.len() >= 2 && pts.first().unwrap().x < pts.last().unwrap().x {
        pts.reverse();
    }

    let n_rings = pts.len();
    let mut cum_len = vec![0.0f32; n_rings];
    for i in 1..n_rings {
        cum_len[i] = cum_len[i - 1] + (pts[i] - pts[i - 1]).length();
    }
    let total_len = cum_len.last().copied().unwrap_or(1.0).max(1e-5);

    let mut vertices = Vec::with_capacity(n_rings * (segs as usize + 1) + 2 * (segs as usize + 2));
    let mut indices = Vec::with_capacity((n_rings - 1) * segs as usize * 6 + segs as usize * 6);

    for i in 0..n_rings {
        let y = pts[i].x;
        let r = pts[i].y;
        let v = cum_len[i] / total_len;

        // Profile tangent (dy, dr) as we move down the profile
        let prev = pts[i.saturating_sub(1)];
        let next = pts[(i + 1).min(n_rings - 1)];
        let dy = next.x - prev.x;
        let dr = next.y - prev.y;
        // Outward normal in (r, y) plane: since profile goes top->bottom (dy < 0), outward radial is (-dy, dr)
        let mut nr = -dy;
        let mut ny = dr;
        let len = (nr * nr + ny * ny).sqrt();
        if len > 1e-6 {
            nr /= len;
            ny /= len;
        } else {
            nr = 1.0;
            ny = 0.0;
        }

        for si in 0..=segs {
            let u = si as f32 / segs as f32;
            let theta = u * TAU;
            let pos = Vec3::new(r * theta.sin(), y, r * theta.cos());
            let n = Vec3::new(nr * theta.sin(), ny, nr * theta.cos()).normalize_or_zero();
            vertices.push(Vertex {
                pos: pos.to_array(),
                normal: n.to_array(),
                smooth_normal: n.to_array(),
                uv: [u, v],
            });
        }
    }

    let stride = segs + 1;
    for ri in 0..(n_rings as u32 - 1) {
        for si in 0..segs {
            let a = ri * stride + si;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }

    // Top cap (+Y) and bottom cap (-Y) so lathe solids are watertight
    append_lathe_cap(&mut vertices, &mut indices, pts[0].x, pts[0].y, true, segs);
    append_lathe_cap(
        &mut vertices,
        &mut indices,
        pts[n_rings - 1].x,
        pts[n_rings - 1].y,
        false,
        segs,
    );

    MeshData { vertices, indices }
}

fn append_lathe_cap(
    vertices: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
    y: f32,
    r: f32,
    top: bool,
    segs: u32,
) {
    if r <= 1e-4 {
        return;
    }
    let ny = if top { 1.0 } else { -1.0 };
    let center_idx = vertices.len() as u32;
    vertices.push(Vertex {
        pos: [0.0, y, 0.0],
        normal: [0.0, ny, 0.0],
        smooth_normal: [0.0, ny, 0.0],
        uv: [0.5, 0.5],
    });
    let rim_start = vertices.len() as u32;
    for si in 0..=segs {
        let theta = (si as f32 / segs as f32) * TAU;
        let pos = [r * theta.sin(), y, r * theta.cos()];
        vertices.push(Vertex {
            pos,
            normal: [0.0, ny, 0.0],
            smooth_normal: [0.0, ny, 0.0],
            uv: [0.5 + 0.5 * theta.sin(), 0.5 + 0.5 * theta.cos()],
        });
    }
    for si in 0..segs {
        let a = rim_start + si;
        let b = a + 1;
        if top {
            indices.extend_from_slice(&[center_idx, a, b]);
        } else {
            indices.extend_from_slice(&[center_idx, b, a]);
        }
    }
}

/// 3D tube/ribbon sweep along polyline `path` with `radius_profile`.
/// Uses rotation-minimizing parallel transport frames (no Frenet flips).
/// Optional `size: Some([width_scale, _, thick_scale])` scales the local cross-section axes `(right, binormal)`
/// so both round straps and wide flat cloaks/ribbons can be authored cleanly.
/// UV: `u` wraps around cross-section `[0,1]`, `v` runs `[0,1]` along path arc-length.
fn build_sweep(
    path: &[[f32; 3]],
    radii: &[f32],
    size_scale: Option<[f32; 3]>,
    ring_segs: u32,
) -> MeshData {
    let pts: Vec<Vec3> = path.iter().map(|&p| Vec3::from_array(p)).collect();
    let n_pts = pts.len();

    let mut cum_len = vec![0.0f32; n_pts];
    for i in 1..n_pts {
        cum_len[i] = cum_len[i - 1] + (pts[i] - pts[i - 1]).length();
    }
    let total_len = cum_len.last().copied().unwrap_or(1.0).max(1e-5);

    // Cross-section aspect ratios: default circular (1, 1); if `size` is set, use [sx, sz] as aspect multipliers
    let (scale_a, scale_b) = if let Some([sx, _, sz]) = size_scale {
        let s_ref = sx.max(sz).max(1e-4);
        (sx / s_ref, sz / s_ref)
    } else {
        (1.0, 1.0)
    };

    // Compute tangents & parallel-transport frames
    let mut tangents = Vec::with_capacity(n_pts);
    for i in 0..n_pts {
        let t = if i == 0 {
            pts[1] - pts[0]
        } else if i == n_pts - 1 {
            pts[n_pts - 1] - pts[n_pts - 2]
        } else {
            pts[i + 1] - pts[i - 1]
        };
        tangents.push(t.normalize_or_zero().max_element().is_finite().then(|| {
            if t.length_squared() > 1e-8 {
                t.normalize()
            } else {
                Vec3::NEG_Y
            }
        }).unwrap_or(Vec3::NEG_Y));
    }

    // Initial right vector: prefer world +X unless tangent is nearly parallel to X
    let t0 = tangents[0];
    let ref_axis = if t0.dot(Vec3::X).abs() < 0.9 {
        Vec3::X
    } else {
        Vec3::Z
    };
    let mut right = (ref_axis - t0 * ref_axis.dot(t0)).normalize_or_zero();
    if right.length_squared() < 1e-6 {
        right = Vec3::Z;
    }

    let mut frames: Vec<(Vec3, Vec3, Vec3)> = Vec::with_capacity(n_pts);
    for i in 0..n_pts {
        let t = tangents[i];
        if i > 0 {
            let prev_t = tangents[i - 1];
            let axis = prev_t.cross(t);
            let sin_a = axis.length();
            let cos_a = prev_t.dot(t).clamp(-1.0, 1.0);
            if sin_a > 1e-5 {
                let rot = glam::Quat::from_axis_angle(axis / sin_a, sin_a.atan2(cos_a));
                right = (rot * right).normalize_or_zero();
            }
            // Re-orthogonalize against t
            right = (right - t * right.dot(t)).normalize_or_zero();
            if right.length_squared() < 1e-6 {
                right = Vec3::X;
            }
        }
        let binormal = t.cross(right).normalize_or_zero();
        frames.push((t, right, binormal));
    }

    let sample_radius = |idx: usize| -> f32 {
        if radii.len() == 1 {
            return radii[0];
        }
        let f = (idx as f32 / (n_pts - 1).max(1) as f32) * (radii.len() - 1) as f32;
        let lo = (f.floor() as usize).min(radii.len() - 1);
        let hi = (lo + 1).min(radii.len() - 1);
        let frac = f - lo as f32;
        radii[lo] * (1.0 - frac) + radii[hi] * frac
    };

    let mut vertices = Vec::with_capacity(n_pts * (ring_segs as usize + 1));
    let mut indices = Vec::with_capacity((n_pts - 1) * ring_segs as usize * 6);

    for i in 0..n_pts {
        let p = pts[i];
        let (_, r_axis, b_axis) = frames[i];
        let rad = sample_radius(i);
        let ra = rad * scale_a;
        let rb = rad * scale_b;
        let v = cum_len[i] / total_len;

        for si in 0..=ring_segs {
            let u = si as f32 / ring_segs as f32;
            let theta = u * TAU;
            let ca = theta.cos();
            let sa = theta.sin();
            let offset = r_axis * (ra * ca) + b_axis * (rb * sa);
            let n = (r_axis * (ca / ra.max(1e-4)) + b_axis * (sa / rb.max(1e-4))).normalize_or_zero();
            vertices.push(Vertex {
                pos: (p + offset).to_array(),
                normal: n.to_array(),
                smooth_normal: n.to_array(),
                uv: [u, v],
            });
        }
    }

    let stride = ring_segs + 1;
    for i in 0..(n_pts as u32 - 1) {
        for si in 0..ring_segs {
            let a = i * stride + si;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            // Looking from outside with (right, binormal, tangent) right-handed: (a, b, c) & (b, d, c)
            indices.extend_from_slice(&[a, b, c, b, d, c]);
        }
    }

    // End caps at start and end of sweep
    append_sweep_cap(&mut vertices, &mut indices, pts[0], -frames[0].0, frames[0].1, frames[0].2, sample_radius(0) * scale_a, sample_radius(0) * scale_b, ring_segs, false);
    let last = n_pts - 1;
    append_sweep_cap(&mut vertices, &mut indices, pts[last], frames[last].0, frames[last].1, frames[last].2, sample_radius(last) * scale_a, sample_radius(last) * scale_b, ring_segs, true);

    MeshData { vertices, indices }
}

#[allow(clippy::too_many_arguments)]
fn append_sweep_cap(
    vertices: &mut Vec<Vertex>,
    indices: &mut Vec<u32>,
    center: Vec3,
    normal: Vec3,
    r_axis: Vec3,
    b_axis: Vec3,
    ra: f32,
    rb: f32,
    ring_segs: u32,
    flip: bool,
) {
    let c_idx = vertices.len() as u32;
    vertices.push(Vertex {
        pos: center.to_array(),
        normal: normal.to_array(),
        smooth_normal: normal.to_array(),
        uv: [0.5, 0.5],
    });
    let rim_start = vertices.len() as u32;
    for si in 0..=ring_segs {
        let theta = (si as f32 / ring_segs as f32) * TAU;
        let pos = center + r_axis * (ra * theta.cos()) + b_axis * (rb * theta.sin());
        vertices.push(Vertex {
            pos: pos.to_array(),
            normal: normal.to_array(),
            smooth_normal: normal.to_array(),
            uv: [0.5 + 0.5 * theta.cos(), 0.5 + 0.5 * theta.sin()],
        });
    }
    for si in 0..ring_segs {
        let a = rim_start + si;
        let b = a + 1;
        if flip {
            indices.extend_from_slice(&[c_idx, a, b]);
        } else {
            indices.extend_from_slice(&[c_idx, b, a]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_spec(prim: &str) -> PartSpec {
        PartSpec {
            id: format!("test_{}", prim),
            bone: "Pelvis".into(),
            prim: prim.into(),
            size: Some([0.2, 0.25, 0.12]),
            round: Some(0.02),
            profile: Some(vec![[0.2, 0.06], [0.1, 0.05], [0.0, 0.07]]),
            path: Some(vec![[0.0, 0.2, 0.0], [0.05, 0.0, 0.02], [0.0, -0.2, 0.0]]),
            radius_profile: Some(vec![0.03, 0.04, 0.03]),
            color: "#6b4a2f".into(),
            at: [0.0, 0.0, 0.0],
            rot_deg: [0.0, 0.0, 0.0],
            rel: None,
            decal: None,
            mirror_bone: None,
            modifiers: Vec::new(),
            spring: None,
        }
    }

    #[test]
    fn g1_and_g3_all_five_primitives_deterministic_and_under_budget() {
        for prim in ["box", "sphere", "capsule", "lathe", "sweep"] {
            let spec = base_spec(prim);
            let m1 = build_part_mesh(&spec, false).expect("mesh build 1");
            let m2 = build_part_mesh(&spec, false).expect("mesh build 2");
            assert!(!m1.vertices.is_empty());
            assert!(!m1.indices.is_empty());
            assert!(
                m1.vertices.len() <= MAX_VERTS_PER_PART,
                "{} verts {} > {}",
                prim,
                m1.vertices.len(),
                MAX_VERTS_PER_PART
            );
            assert_eq!(
                bytemuck::cast_slice::<Vertex, u8>(&m1.vertices),
                bytemuck::cast_slice::<Vertex, u8>(&m2.vertices),
                "G1 vertex bytes must match for {}",
                prim
            );
            assert_eq!(m1.indices, m2.indices, "G1 indices must match for {}", prim);
        }
    }

    #[test]
    fn mirrored_mesh_preserves_ccw_outward_winding() {
        let spec = base_spec("box");
        let mirrored = build_part_mesh(&spec, true).expect("mirrored box");
        let center = compute_bounds(&mirrored).center();
        let mut outward_count = 0usize;
        for tri in mirrored.indices.chunks_exact(3) {
            let a = Vec3::from_array(mirrored.vertices[tri[0] as usize].pos);
            let b = Vec3::from_array(mirrored.vertices[tri[1] as usize].pos);
            let c = Vec3::from_array(mirrored.vertices[tri[2] as usize].pos);
            let face_n = (b - a).cross(c - a);
            let tri_c = (a + b + c) / 3.0 - center;
            if face_n.dot(tri_c) > 0.0 {
                outward_count += 1;
            }
        }
        assert_eq!(
            outward_count,
            mirrored.indices.len() / 3,
            "All mirrored triangles must remain CCW outward-facing"
        );
    }
}
