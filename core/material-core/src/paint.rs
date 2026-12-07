//! CPU 2D UV and 3D BVH seam-crossing brush painting kernel (`paint.rs`).
//!
//! Adapted from TextureCraft `crates/engine/src/paint.rs` & `crates/geom/src/bvh.rs`
//! (MIT OR Apache-2.0, Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors).
//! Pure CPU, deterministic, WASM-safe.

use crate::bake::{linear_to_srgb, BakedMaterialMaps};
use crate::blend::{blend1, blend3, mix3, BlendMode};
use crate::image_buf::{clamp_u8, DilationMap};
use forma_core::enhanced::bvh::MeshBvh;
use forma_core::enhanced::uv_gbuffer::UvGBuffer;
use forma_core::math::Vec3;
use forma_core::mesh::PolyMesh;

/// Brush stroke dab parameters operating in linear space.
#[derive(Debug, Clone, Copy)]
pub struct BrushStamp {
    pub color: [f32; 3],
    pub roughness: Option<f32>,
    pub metallic: Option<f32>,
    pub height: Option<f32>,
    /// Radius in UV units (for `rasterize_uv_stamp`) or world metres (for `rasterize_3d_stamp`).
    pub radius: f32,
    /// Inner solid-core ratio (`0.0` soft falloff, `1.0` hard edge).
    pub hardness: f32,
    pub opacity: f32,
    pub blend: BlendMode,
}

impl Default for BrushStamp {
    fn default() -> Self {
        Self {
            color: [0.8, 0.2, 0.15],
            roughness: None,
            metallic: None,
            height: None,
            radius: 0.08,
            hardness: 0.5,
            opacity: 1.0,
            blend: BlendMode::Normal,
        }
    }
}

/// Multi-channel linear float canvas supporting iterative 2D and 3D brush strokes.
#[derive(Debug, Clone)]
pub struct PaintCanvas {
    pub width: u32,
    pub height: u32,
    pub albedo_linear: Vec<[f32; 3]>,
    pub roughness: Vec<f32>,
    pub metallic: Vec<f32>,
    pub height_val: Vec<f32>,
    pub covered: Vec<bool>,
    base_height: Vec<f32>,
}

#[inline]
fn srgb_to_linear(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn dab_weight(dist: f32, radius: f32, hardness: f32, opacity: f32) -> f32 {
    let r = radius.max(1e-6);
    if dist >= r {
        return 0.0;
    }
    let h = hardness.clamp(0.0, 0.99);
    let inner = r * h;
    let falloff = if dist <= inner {
        1.0
    } else {
        let t = ((dist - inner) / (r - inner)).clamp(0.0, 1.0);
        1.0 - t * t * (3.0 - 2.0 * t)
    };
    (falloff * opacity.clamp(0.0, 1.0)).clamp(0.0, 1.0)
}

impl PaintCanvas {
    /// Creates an empty uniform canvas (`covered` marks every pixel active).
    pub fn blank(width: u32, height: u32, base_color: [f32; 3], roughness: f32) -> Self {
        let total = (width as usize) * (height as usize);
        Self {
            width,
            height,
            albedo_linear: vec![base_color; total],
            roughness: vec![roughness.clamp(0.04, 1.0); total],
            metallic: vec![0.0; total],
            height_val: vec![0.5; total],
            covered: vec![true; total],
            base_height: vec![0.5; total],
        }
    }

    /// Initializes a live linear canvas from baked material maps and optional UV coverage mask.
    pub fn from_maps(maps: &BakedMaterialMaps, covered: Option<&[bool]>) -> Self {
        let total = (maps.width as usize) * (maps.height as usize);
        let mut albedo_linear = vec![[0.0; 3]; total];
        let mut roughness = vec![0.5; total];
        let mut metallic = vec![0.0; total];
        let mut height_val = vec![0.5; total];

        for i in 0..total {
            let x = (i as u32) % maps.width.max(1);
            let y = (i as u32) / maps.width.max(1);
            let a = maps.albedo.get(x, y);
            albedo_linear[i] = [
                srgb_to_linear(a[0]),
                srgb_to_linear(a[1]),
                srgb_to_linear(a[2]),
            ];
            let o = maps.orm.get(x, y);
            roughness[i] = o[1].clamp(0.04, 1.0);
            metallic[i] = o[2];
            if let Some(ref hm) = maps.height_map {
                height_val[i] = hm.pixels.get(i).copied().unwrap_or(128) as f32 / 255.0;
            }
        }

        let cov = match covered {
            Some(c) if c.len() == total => c.to_vec(),
            _ => vec![true; total],
        };
        let base_height = height_val.clone();
        Self {
            width: maps.width,
            height: maps.height,
            albedo_linear,
            roughness,
            metallic,
            height_val,
            covered: cov,
            base_height,
        }
    }

    fn apply_texel(&mut self, idx: usize, w: f32, stamp: &BrushStamp) {
        if w <= 1e-5 {
            return;
        }
        let b = blend3(stamp.blend, self.albedo_linear[idx], stamp.color);
        self.albedo_linear[idx] = mix3(self.albedo_linear[idx], b, w).map(|v| v.clamp(0.0, 1.0));
        if let Some(r) = stamp.roughness {
            let br = blend1(stamp.blend, self.roughness[idx], r).clamp(0.04, 1.0);
            self.roughness[idx] = self.roughness[idx] + (br - self.roughness[idx]) * w;
        }
        if let Some(m) = stamp.metallic {
            let bm = blend1(stamp.blend, self.metallic[idx], m).clamp(0.0, 1.0);
            self.metallic[idx] = self.metallic[idx] + (bm - self.metallic[idx]) * w;
        }
        if let Some(h) = stamp.height {
            let bh = blend1(stamp.blend, self.height_val[idx], h).clamp(0.0, 1.0);
            self.height_val[idx] = self.height_val[idx] + (bh - self.height_val[idx]) * w;
        }
    }
}

/// Stamps a circular dab in 2D UV space (`uv` in `0..1`, `stamp.radius` in UV units).
pub fn rasterize_uv_stamp(canvas: &mut PaintCanvas, uv: [f32; 2], stamp: &BrushStamp) {
    let w = canvas.width as usize;
    let h = canvas.height as usize;
    if w == 0 || h == 0 || stamp.radius <= 0.0 || stamp.opacity <= 0.0 {
        return;
    }
    let wf = w as f32;
    let hf = h as f32;
    let x0 = ((uv[0] - stamp.radius) * wf).floor().max(0.0) as usize;
    let x1 = ((uv[0] + stamp.radius) * wf).ceil().min(wf - 1.0) as usize;
    let y0 = ((uv[1] - stamp.radius) * hf).floor().max(0.0) as usize;
    let y1 = ((uv[1] + stamp.radius) * hf).ceil().min(hf - 1.0) as usize;

    for y in y0..=y1 {
        let tv = (y as f32 + 0.5) / hf;
        for x in x0..=x1 {
            let tu = (x as f32 + 0.5) / wf;
            let d = (tu - uv[0]).hypot(tv - uv[1]);
            let weight = dab_weight(d, stamp.radius, stamp.hardness, stamp.opacity);
            canvas.apply_texel(y * w + x, weight, stamp);
        }
    }
}

/// Projects a 3D spherical brush dab across all triangles intersecting its AABB in `bvh`,
/// painting seamlessly across UV island borders (`stamp.radius` in world metres).
#[allow(clippy::too_many_arguments)]
pub fn rasterize_3d_stamp(
    canvas: &mut PaintCanvas,
    _mesh: &PolyMesh,
    bvh: &MeshBvh,
    _gbuf: &UvGBuffer,
    world_pos: Vec3,
    world_normal: Vec3,
    stamp: &BrushStamp,
) {
    let cw = canvas.width as usize;
    let ch = canvas.height as usize;
    if cw == 0 || ch == 0 || stamp.radius <= 0.0 || stamp.opacity <= 0.0 {
        return;
    }
    let r = stamp.radius as f64;
    let bmin = world_pos - Vec3::new(r, r, r);
    let bmax = world_pos + Vec3::new(r, r, r);
    let hits = bvh.query_aabb(bmin, bmax);
    if hits.is_empty() {
        return;
    }

    let wn = if world_normal.len_sq() > 1e-12 {
        world_normal.normalized()
    } else {
        Vec3::Z
    };
    let mut best_dist = vec![f32::INFINITY; cw * ch];
    let wf = cw as f32;
    let hf = ch as f32;

    for ti in hits {
        let Some(tr) = bvh.tri_by_id(ti) else {
            continue;
        };
        if tr.geo_normal.dot(wn) <= -0.15 {
            continue;
        }
        let u0 = tr.uvs[0];
        let u1 = tr.uvs[1];
        let u2 = tr.uvs[2];
        let den = (u1[1] - u2[1]) * (u0[0] - u2[0]) + (u2[0] - u1[0]) * (u0[1] - u2[1]);
        if den.abs() < 1e-12 {
            continue;
        }
        let min_u = u0[0].min(u1[0]).min(u2[0]).clamp(0.0, 1.0);
        let max_u = u0[0].max(u1[0]).max(u2[0]).clamp(0.0, 1.0);
        let min_v = u0[1].min(u1[1]).min(u2[1]).clamp(0.0, 1.0);
        let max_v = u0[1].max(u1[1]).max(u2[1]).clamp(0.0, 1.0);

        let x0 = ((min_u * wf).floor() as i32 - 1).clamp(0, cw as i32 - 1) as usize;
        let x1 = ((max_u * wf).ceil() as i32 + 1).clamp(0, cw as i32 - 1) as usize;
        let y0 = ((min_v * hf).floor() as i32 - 1).clamp(0, ch as i32 - 1) as usize;
        let y1 = ((max_v * hf).ceil() as i32 + 1).clamp(0, ch as i32 - 1) as usize;

        for py in y0..=y1 {
            let v = (py as f32 + 0.5) / hf;
            for px in x0..=x1 {
                let idx = py * cw + px;
                if !canvas.covered[idx] {
                    continue;
                }
                let u = (px as f32 + 0.5) / wf;
                let b0 = ((u1[1] - u2[1]) * (u - u2[0]) + (u2[0] - u1[0]) * (v - u2[1])) / den;
                let b1 = ((u2[1] - u0[1]) * (u - u2[0]) + (u0[0] - u2[0]) * (v - u2[1])) / den;
                let b2 = 1.0 - b0 - b1;
                if b0 < -0.02 || b1 < -0.02 || b2 < -0.02 {
                    continue;
                }
                let s0 = b0.max(0.0);
                let s1 = b1.max(0.0);
                let s2 = b2.max(0.0);
                let sum = (s0 + s1 + s2).max(1e-6);
                let w0 = (s0 / sum) as f64;
                let w1 = (s1 / sum) as f64;
                let w2 = (s2 / sum) as f64;
                let p = tr.verts[0] * w0 + tr.verts[1] * w1 + tr.verts[2] * w2;
                let d3 = (p - world_pos).len() as f32;
                if d3 < stamp.radius && d3 < best_dist[idx] {
                    let n = (tr.shading_normals[0] * w0
                        + tr.shading_normals[1] * w1
                        + tr.shading_normals[2] * w2)
                        .normalized();
                    if n.dot(wn) > 0.1 {
                        best_dist[idx] = d3;
                    }
                }
            }
        }
    }

    for (idx, &d) in best_dist.iter().enumerate() {
        if d.is_finite() {
            let w = dab_weight(d, stamp.radius, stamp.hardness, stamp.opacity);
            canvas.apply_texel(idx, w, stamp);
        }
    }
}

/// Writes `canvas` back onto `maps` (sRGB albedo, linear ORM roughness/metallic, height_map)
/// and re-runs BFS gutter dilation using `canvas.covered`.
pub fn commit_paint_onto_maps(canvas: &PaintCanvas, maps: &mut BakedMaterialMaps) {
    let total = (canvas.width as usize) * (canvas.height as usize);
    if maps.width != canvas.width || maps.height != canvas.height || total == 0 {
        return;
    }
    let mut hm = maps
        .height_map
        .take()
        .unwrap_or_else(|| crate::image_buf::TextureGray::filled(maps.width, maps.height, 128));
    let saved_alpha: Vec<u8> = (0..total).map(|i| maps.albedo.pixels[i * 4 + 3]).collect();

    for i in 0..total {
        if canvas.covered[i] {
            let x = (i as u32) % canvas.width;
            let y = (i as u32) / canvas.width;
            let rgb = canvas.albedo_linear[i];
            maps.albedo.set(
                x,
                y,
                [
                    linear_to_srgb(rgb[0]),
                    linear_to_srgb(rgb[1]),
                    linear_to_srgb(rgb[2]),
                    1.0,
                ],
            );
            maps.orm.pixels[i * 4 + 1] = clamp_u8(canvas.roughness[i]);
            maps.orm.pixels[i * 4 + 2] = clamp_u8(canvas.metallic[i]);
            hm.pixels[i] = clamp_u8(canvas.height_val[i]);
        }
    }

    let cw = canvas.width as usize;
    let ch = canvas.height as usize;
    let height_changed = canvas
        .base_height
        .len()
        == total
        && (0..total).any(|i| canvas.covered[i] && (canvas.height_val[i] - canvas.base_height[i]).abs() > 1e-4);
    if height_changed {
        let mut orig_normals = Vec::with_capacity(total);
        for i in 0..total {
            let x = (i % cw) as u32;
            let y = (i / cw) as u32;
            let p = maps.normal.get(x, y);
            orig_normals.push([p[0], p[1], p[2]]);
        }
        for y in 0..ch {
            for x in 0..cw {
                let i = y * cw + x;
                if !canvas.covered[i] {
                    continue;
                }
                let dh = |nx: usize, ny: usize| -> f32 {
                    let ni = ny * cw + nx;
                    if canvas.covered[ni] {
                        canvas.height_val[ni] - canvas.base_height[ni]
                    } else {
                        canvas.height_val[i] - canvas.base_height[i]
                    }
                };
                let dx = (dh((x + 1).min(cw - 1), y) - dh(x.saturating_sub(1), y)) * 4.0;
                let dy = (dh(x, (y + 1).min(ch - 1)) - dh(x, y.saturating_sub(1))) * 4.0;
                if dx.abs() < 1e-5 && dy.abs() < 1e-5 {
                    continue;
                }
                let len = (dx * dx + dy * dy + 1.0).sqrt();
                let bump = [
                    (-dx / len) * 0.5 + 0.5,
                    (-dy / len) * 0.5 + 0.5,
                    (1.0 / len) * 0.5 + 0.5,
                ];
                let combined = crate::blend::rnm(orig_normals[i], bump);
                maps.normal.set(x as u32, y as u32, [combined[0], combined[1], combined[2], 1.0]);
            }
        }
    }

    let dmap = DilationMap::new(&canvas.covered, canvas.width, canvas.height, Some(8));
    dmap.apply_rgba_rgb_only(&mut maps.albedo.pixels);
    if height_changed {
        dmap.apply_rgba_rgb_only(&mut maps.normal.pixels);
    }
    dmap.apply_rgba_rgb_only(&mut maps.orm.pixels);
    dmap.apply(&mut hm.pixels, 1);

    for (i, &a) in saved_alpha.iter().enumerate() {
        maps.albedo.pixels[i * 4 + 3] = a;
        maps.normal.pixels[i * 4 + 3] = 255;
        maps.orm.pixels[i * 4 + 3] = 255;
    }
    maps.height_map = Some(hm);
}
