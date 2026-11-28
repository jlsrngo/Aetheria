//! Procedural smooth 3D mesh primitives with welded smooth normals for spike-free inverted-hull outlines.

use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec3};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    /// Averaged position-welded normal used by `outline.wgsl` so sharp corners never split or spike.
    pub smooth_normal: [f32; 3],
    pub uv: [f32; 2],
}

#[derive(Debug, Clone)]
pub struct MeshData {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl MeshData {
    /// Recomputes welded `smooth_normal` per unique quantized position so inverted-hull outlines stay watertight.
    pub fn compute_welded_smooth_normals(&mut self) {
        let mut accum: HashMap<(i32, i32, i32), Vec3> = HashMap::with_capacity(self.vertices.len());
        let quant = |p: [f32; 3]| {
            (
                (p[0] * 10_000.0).round() as i32,
                (p[1] * 10_000.0).round() as i32,
                (p[2] * 10_000.0).round() as i32,
            )
        };
        for v in &self.vertices {
            let n = Vec3::from_array(v.normal);
            accum
                .entry(quant(v.pos))
                .and_modify(|acc| *acc += n)
                .or_insert(n);
        }
        for v in &mut self.vertices {
            if let Some(sum) = accum.get(&quant(v.pos)) {
                let n = sum.normalize_or_zero();
                if n.length_squared() > 1e-6 {
                    v.smooth_normal = n.to_array();
                } else {
                    v.smooth_normal = v.normal;
                }
            }
        }
    }
}

/// Generates a smooth UV sphere centered at origin with radius `r`.
pub fn uv_sphere(r: f32, rings: u32, segs: u32) -> MeshData {
    let rings = rings.max(6);
    let segs = segs.max(8);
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
            let n = Vec3::new(sin_p * theta.sin(), cos_p, sin_p * theta.cos());
            let pos = n * r;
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

/// Generates a vertical capsule along `+Y` spanning `y = 0.0` (bottom hemisphere tip) to `y = length` (top tip),
/// OR centered when `centered = true`.
pub fn capsule(radius: f32, total_length: f32, segs: u32, hemi_rings: u32, centered: bool) -> MeshData {
    let segs = segs.max(8);
    let hemi = hemi_rings.max(4);
    let cyl_len = (total_length - 2.0 * radius).max(0.001);
    let y_shift = if centered { -total_length * 0.5 } else { 0.0 };

    // Build profile rings from top (+Y) to bottom (0)
    let mut ring_specs: Vec<(f32, f32, f32, f32)> = Vec::new(); // (y, ring_r, ny, nr)
    // Top hemisphere: phi from 0 to PI/2
    for i in 0..=hemi {
        let phi = (i as f32 / hemi as f32) * (PI * 0.5);
        let y = radius + cyl_len + radius * phi.cos() + y_shift;
        let rr = radius * phi.sin();
        ring_specs.push((y, rr, phi.cos(), phi.sin()));
    }
    // Bottom hemisphere: phi from PI/2 to PI
    for i in 0..=hemi {
        let phi = (PI * 0.5) + (i as f32 / hemi as f32) * (PI * 0.5);
        let y = radius + radius * phi.cos() + y_shift;
        let rr = radius * phi.sin();
        ring_specs.push((y, rr, phi.cos(), phi.sin()));
    }

    let ring_count = ring_specs.len() as u32;
    let mut vertices = Vec::with_capacity((ring_count * (segs + 1)) as usize);
    let mut indices = Vec::with_capacity(((ring_count - 1) * segs * 6) as usize);

    for (ri, &(y, rr, ny, nr)) in ring_specs.iter().enumerate() {
        let v = ri as f32 / (ring_count - 1).max(1) as f32;
        for ix in 0..=segs {
            let u = ix as f32 / segs as f32;
            let theta = u * TAU;
            let sx = theta.sin();
            let cz = theta.cos();
            let pos = [rr * sx, y, rr * cz];
            let n = Vec3::new(nr * sx, ny, nr * cz).normalize_or_zero();
            vertices.push(Vertex {
                pos,
                normal: n.to_array(),
                smooth_normal: n.to_array(),
                uv: [u, v],
            });
        }
    }

    let stride = segs + 1;
    for ri in 0..(ring_count - 1) {
        for ix in 0..segs {
            let a = ri * stride + ix;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }

    MeshData { vertices, indices }
}

/// Generates a tapered limb segment strictly spanning `y = 0.0` to `y = length`
/// with smooth rounded end caps inside `[0, length]` so sleeves/pants never overhang hands or ankles.
pub fn tapered_limb(r_bottom: f32, r_top: f32, length: f32, segs: u32) -> MeshData {
    let segs = segs.max(10);
    let hemi = 4u32;
    let body_stacks = 4u32;
    let cap_h = (length * 0.14).min(r_top.min(r_bottom) * 0.65);
    let y_top_cyl = (length - cap_h).max(length * 0.55);
    let y_bot_cyl = cap_h.min(length * 0.45);
    let mut rings: Vec<(f32, f32, f32, f32)> = Vec::new();

    // Top cap strictly within [y_top_cyl, length]
    for i in 0..=hemi {
        let phi = (i as f32 / hemi as f32) * (PI * 0.5);
        rings.push((y_top_cyl + cap_h * phi.cos(), r_top * phi.sin(), phi.cos(), phi.sin()));
    }
    // Tapered body between y_top_cyl and y_bot_cyl
    let body_len = (y_top_cyl - y_bot_cyl).max(1e-4);
    let slope = (r_top - r_bottom) / body_len;
    let body_n = Vec2::new(1.0, -slope).normalize();
    for i in 1..body_stacks {
        let f = i as f32 / body_stacks as f32;
        let y = y_top_cyl * (1.0 - f) + y_bot_cyl * f;
        let r = r_top * (1.0 - f) + r_bottom * f;
        rings.push((y, r, body_n.y, body_n.x));
    }
    // Bottom cap strictly within [0.0, y_bot_cyl]
    for i in 0..=hemi {
        let phi = (PI * 0.5) + (i as f32 / hemi as f32) * (PI * 0.5);
        rings.push((y_bot_cyl + cap_h * phi.cos(), r_bottom * phi.sin(), phi.cos(), phi.sin()));
    }

    let rc = rings.len() as u32;
    let mut vertices = Vec::with_capacity((rc * (segs + 1)) as usize);
    let mut indices = Vec::with_capacity(((rc - 1) * segs * 6) as usize);

    for (ri, &(y, rr, ny, nr)) in rings.iter().enumerate() {
        let v = ri as f32 / (rc - 1).max(1) as f32;
        for ix in 0..=segs {
            let u = ix as f32 / segs as f32;
            let theta = u * TAU;
            let sx = theta.sin();
            let cz = theta.cos();
            let n = Vec3::new(nr * sx, ny, nr * cz).normalize_or_zero();
            vertices.push(Vertex {
                pos: [rr * sx, y, rr * cz],
                normal: n.to_array(),
                smooth_normal: n.to_array(),
                uv: [u, v],
            });
        }
    }

    let stride = segs + 1;
    for ri in 0..(rc - 1) {
        for ix in 0..segs {
            let a = ri * stride + ix;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }

    let mut mesh = MeshData { vertices, indices };
    mesh.compute_welded_smooth_normals();
    mesh
}

/// Generates a crisp box centered at origin with welded smooth normals (prevents split corners in `outline.wgsl`).
pub fn box_mesh(half: [f32; 3]) -> MeshData {
    let [hx, hy, hz] = half;
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        // +Z front
        ([0.0, 0.0, 1.0], [[-hx, -hy, hz], [hx, -hy, hz], [hx, hy, hz], [-hx, hy, hz]]),
        // -Z back
        ([0.0, 0.0, -1.0], [[hx, -hy, -hz], [-hx, -hy, -hz], [-hx, hy, -hz], [hx, hy, -hz]]),
        // +X right
        ([1.0, 0.0, 0.0], [[hx, -hy, hz], [hx, -hy, -hz], [hx, hy, -hz], [hx, hy, hz]]),
        // -X left
        ([-1.0, 0.0, 0.0], [[-hx, -hy, -hz], [-hx, -hy, hz], [-hx, hy, hz], [-hx, hy, -hz]]),
        // +Y top
        ([0.0, 1.0, 0.0], [[-hx, hy, hz], [hx, hy, hz], [hx, hy, -hz], [-hx, hy, -hz]]),
        // -Y bottom
        ([0.0, -1.0, 0.0], [[-hx, -hy, -hz], [hx, -hy, -hz], [hx, -hy, hz], [-hx, -hy, hz]]),
    ];
    let uvs = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for (normal, corners) in faces {
        let base = vertices.len() as u32;
        for (i, pos) in corners.iter().enumerate() {
            vertices.push(Vertex {
                pos: *pos,
                normal,
                smooth_normal: normal,
                uv: uvs[i],
            });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    let mut mesh = MeshData { vertices, indices };
    mesh.compute_welded_smooth_normals();
    mesh
}

/// Generates a curved spherical patch mounted slightly proud (`radius * 1.015`) on the `+Z` front of a 3D head
/// so the 2D expressive face texture (`tiny-skia`) hugs the head smoothly with zero side-profile bulge.
pub fn curved_face_patch(
    radius: f32,
    yaw_half_rad: f32,
    pitch_half_rad: f32,
    segs_u: u32,
    segs_v: u32,
) -> MeshData {
    let segs_u = segs_u.max(8);
    let segs_v = segs_v.max(8);
    let r = radius * 1.014;
    let mut vertices = Vec::with_capacity(((segs_u + 1) * (segs_v + 1)) as usize);
    let mut indices = Vec::with_capacity((segs_u * segs_v * 6) as usize);

    for iv in 0..=segs_v {
        let v = iv as f32 / segs_v as f32; // 0 top, 1 bottom
        let pitch = (0.5 - v) * 2.0 * pitch_half_rad;
        let cp = pitch.cos();
        let sp = pitch.sin();
        for iu in 0..=segs_u {
            let u = iu as f32 / segs_u as f32; // 0 left (-X), 1 right (+X)
            let yaw = (u - 0.5) * 2.0 * yaw_half_rad;
            let n = Vec3::new(cp * yaw.sin(), sp, cp * yaw.cos()).normalize();
            vertices.push(Vertex {
                pos: (n * r).to_array(),
                normal: n.to_array(),
                smooth_normal: n.to_array(),
                uv: [u, v],
            });
        }
    }

    let stride = segs_u + 1;
    for iv in 0..segs_v {
        for iu in 0..segs_u {
            let a = iv * stride + iu;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            // Counter-clockwise when viewed from +Z
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }

    MeshData { vertices, indices }
}

/// Generates a horizontal XZ quad at `y = 0` for contact shadows and diorama floor patches.
pub fn ground_quad(half_w: f32, half_d: f32) -> MeshData {
    let vertices = vec![
        Vertex { pos: [-half_w, 0.0, half_d], normal: [0.0, 1.0, 0.0], smooth_normal: [0.0, 1.0, 0.0], uv: [0.0, 1.0] },
        Vertex { pos: [half_w, 0.0, half_d], normal: [0.0, 1.0, 0.0], smooth_normal: [0.0, 1.0, 0.0], uv: [1.0, 1.0] },
        Vertex { pos: [half_w, 0.0, -half_d], normal: [0.0, 1.0, 0.0], smooth_normal: [0.0, 1.0, 0.0], uv: [1.0, 0.0] },
        Vertex { pos: [-half_w, 0.0, -half_d], normal: [0.0, 1.0, 0.0], smooth_normal: [0.0, 1.0, 0.0], uv: [0.0, 0.0] },
    ];
    MeshData {
        vertices,
        indices: vec![0, 1, 2, 0, 2, 3],
    }
}

/// Generates an upright XY quad facing `+Z` for 2.5D Ghibli watercolor parallax cards.
pub fn quad_25d(width: f32, height: f32) -> MeshData {
    let hw = width * 0.5;
    let hh = height * 0.5;
    let vertices = vec![
        Vertex { pos: [-hw, -hh, 0.0], normal: [0.0, 0.0, 1.0], smooth_normal: [0.0, 0.0, 1.0], uv: [0.0, 1.0] },
        Vertex { pos: [hw, -hh, 0.0], normal: [0.0, 0.0, 1.0], smooth_normal: [0.0, 0.0, 1.0], uv: [1.0, 1.0] },
        Vertex { pos: [hw, hh, 0.0], normal: [0.0, 0.0, 1.0], smooth_normal: [0.0, 0.0, 1.0], uv: [1.0, 0.0] },
        Vertex { pos: [-hw, hh, 0.0], normal: [0.0, 0.0, 1.0], smooth_normal: [0.0, 0.0, 1.0], uv: [0.0, 0.0] },
    ];
    MeshData {
        vertices,
        indices: vec![0, 1, 2, 0, 2, 3],
    }
}
