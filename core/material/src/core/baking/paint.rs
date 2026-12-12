//! CPU 2D UV and 3D BVH seam-crossing brush painting kernel (`paint.rs`).
//!
//! Adapted from TextureCraft `crates/engine/src/paint.rs` & `crates/geom/src/bvh.rs`
//! (MIT OR Apache-2.0, Copyright (c) 2026 ArtCraft Team and the TextureCraft contributors).
//! Pure CPU, deterministic, WASM-safe.

use crate::bake::{linear_to_srgb, BakedMaterialMaps};
use crate::blend::{blend1, blend3, mix3, BlendMode};
use crate::image_buf::{clamp_u8, DilationMap};
use geometry::core::bvh::MeshBvh;
use geometry::core::math::Vec3;
use geometry::core::mesh::PolyMesh;
use geometry::core::uv_gbuffer::UvGBuffer;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::f32::consts::TAU;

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
    /// K-MAT6 emissive channel (linear RGB, zero = none).
    pub emissive_linear: Vec<[f32; 3]>,
    /// K-MAT6 tangent-space normal channel (encoded 0..1, flat = [0.5,0.5,1]).
    pub normal_rgb: Vec<[f32; 3]>,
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
            emissive_linear: vec![[0.0; 3]; total],
            normal_rgb: vec![[0.5, 0.5, 1.0]; total],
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
        let mut emissive_linear = vec![[0.0f32; 3]; total];
        let mut normal_rgb = vec![[0.5f32, 0.5, 1.0]; total];
        if let Some(em) = &maps.emissive {
            for i in 0..total {
                let x = (i as u32) % maps.width.max(1);
                let y = (i as u32) / maps.width.max(1);
                let e = em.get(x, y);
                emissive_linear[i] = [srgb_to_linear(e[0]), srgb_to_linear(e[1]), srgb_to_linear(e[2])];
            }
        }
        for i in 0..total {
            let x = (i as u32) % maps.width.max(1);
            let y = (i as u32) / maps.width.max(1);
            let n = maps.normal.get(x, y);
            normal_rgb[i] = [n[0], n[1], n[2]];
        }
        let base_height = height_val.clone();
        Self {
            width: maps.width,
            height: maps.height,
            albedo_linear,
            roughness,
            metallic,
            height_val,
            covered: cov,
            emissive_linear,
            normal_rgb,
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

    // K-MAT6: emissive + normal channels round-trip when present.
    if canvas
        .emissive_linear
        .iter()
        .any(|e| e.iter().any(|c| c.abs() > 1e-6))
    {
        let em = maps
            .emissive
            .get_or_insert_with(|| crate::image_buf::TextureRgba::filled(maps.width, maps.height, [0, 0, 0, 255]));
        for i in 0..total {
            if canvas.covered[i] {
                let x = (i as u32) % canvas.width;
                let y = (i as u32) / canvas.width;
                let e = canvas.emissive_linear[i];
                em.set(x, y, [linear_to_srgb(e[0]), linear_to_srgb(e[1]), linear_to_srgb(e[2]), 1.0]);
            }
        }
    }
    if canvas.emissive_linear.len() == total {
        for i in 0..total {
            if canvas.covered[i] {
                let x = (i as u32) % canvas.width;
                let y = (i as u32) / canvas.width;
                let n = canvas.normal_rgb[i];
                maps.normal.set(x, y, [n[0], n[1], n[2], 1.0]);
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

/// Symmetry replication config (mirror planes X/Y/Z and optional radial rotational symmetry around axis).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Symmetry {
    pub enabled: bool,
    pub mirror_x: bool,
    pub mirror_y: bool,
    pub mirror_z: bool,
    /// `0..=32` rotational copies around `radial_axis`.
    pub radial_count: u8,
    /// `0 = X`, `1 = Y`, `2 = Z`.
    pub radial_axis: u8,
    pub angle_span_rad: f32,
    pub offset: [f32; 3],
}

impl Default for Symmetry {
    fn default() -> Self {
        Self {
            enabled: false,
            mirror_x: false,
            mirror_y: false,
            mirror_z: false,
            radial_count: 0,
            radial_axis: 2,
            angle_span_rad: TAU,
            offset: [0.0, 0.0, 0.0],
        }
    }
}

impl Symmetry {
    /// Expands a brush position into symmetry-replicated `(lane_id, world_pos, world_normal)` tuples.
    /// Mirror passes apply before radial rotation; each symmetry lane receives a unique `u16` lane ID.
    pub fn expand(&self, p: Vec3, n: Vec3, pivot: Vec3) -> Vec<(u16, Vec3, Vec3)> {
        let origin = Vec3::new(
            pivot.x + self.offset[0] as f64,
            pivot.y + self.offset[1] as f64,
            pivot.z + self.offset[2] as f64,
        );
        if !self.enabled {
            return vec![(0, p, n)];
        }
        let xs: &[f64] = if self.mirror_x { &[1.0, -1.0] } else { &[1.0] };
        let ys: &[f64] = if self.mirror_y { &[1.0, -1.0] } else { &[1.0] };
        let zs: &[f64] = if self.mirror_z { &[1.0, -1.0] } else { &[1.0] };

        let rel = p - origin;
        let mut mirrored = Vec::with_capacity(8);
        for &sx in xs {
            for &sy in ys {
                for &sz in zs {
                    let mp = origin + Vec3::new(rel.x * sx, rel.y * sy, rel.z * sz);
                    let mn = Vec3::new(n.x * sx, n.y * sy, n.z * sz);
                    mirrored.push((mp, mn));
                }
            }
        }

        let rcount = (self.radial_count as usize).clamp(1, 32);
        let span = self.angle_span_rad as f64;
        let full_turn = (span - std::f64::consts::TAU).abs() < 1e-3 || span <= 0.0;
        let mut out = Vec::with_capacity(mirrored.len() * rcount);
        let mut lane = 0u16;
        for (mp, mn) in mirrored {
            let mrel = mp - origin;
            for ri in 0..rcount {
                let ang = if rcount == 1 {
                    0.0
                } else if full_turn {
                    (ri as f64) * std::f64::consts::TAU / (rcount as f64)
                } else {
                    (ri as f64) * span / ((rcount - 1) as f64)
                };
                let (rp, rn) = match self.radial_axis {
                    0 => (origin + mrel.rotate_x(ang), mn.rotate_x(ang)),
                    1 => (origin + mrel.rotate_y(ang), mn.rotate_y(ang)),
                    _ => (origin + mrel.rotate_z(ang), mn.rotate_z(ang)),
                };
                out.push((lane, rp, rn));
                lane = lane.wrapping_add(1);
            }
        }
        out
    }
}

/// Stroke spacing, lazy mouse drag radius, and deterministic `pcg3d` jitter settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StrokeConfig {
    pub spacing: f32,
    pub lazy_radius: f32,
    pub jitter_size: f32,
    pub jitter_flow: f32,
    pub seed: u32,
}

impl Default for StrokeConfig {
    fn default() -> Self {
        Self {
            spacing: 0.25,
            lazy_radius: 0.0,
            jitter_size: 0.0,
            jitter_flow: 0.0,
            seed: 1337,
        }
    }
}

/// Sampled dab along a continuous stroke polyline `(world_pos, size_mul, flow_mul)`.
#[derive(Debug, Clone, Copy)]
pub struct StrokeDab {
    pub pos: Vec3,
    pub size_mul: f32,
    pub flow_mul: f32,
}

#[inline]
fn pcg_unit(idx: u32, salt: u32) -> f32 {
    let state = idx
        .wrapping_mul(747_796_405)
        .wrapping_add(2_891_336_453)
        .wrapping_add(salt.wrapping_mul(277_803_737));
    let word = ((state >> ((state >> 28).wrapping_add(4))) ^ state).wrapping_mul(277_803_737);
    let r = (word >> 22) ^ word;
    (r as f32) / (u32::MAX as f32)
}

/// Samples spaced dabs along `points` with lazy-mouse smoothing and deterministic jitter.
pub fn sample_stroke_points(points: &[Vec3], base_radius: f32, cfg: &StrokeConfig) -> Vec<StrokeDab> {
    if points.is_empty() {
        return Vec::new();
    }
    let mut filtered = Vec::with_capacity(points.len());
    let mut anchor = points[0];
    filtered.push(anchor);
    let drag_r = cfg.lazy_radius.max(0.0) as f64;
    for &p in &points[1..] {
        if drag_r > 1e-6 {
            let off = p - anchor;
            let dist = off.len();
            if dist > drag_r {
                anchor += off * (1.0 - drag_r / dist);
                filtered.push(anchor);
            }
        } else {
            filtered.push(p);
        }
    }

    let step = (cfg.spacing.max(0.05) * 2.0 * base_radius.max(1e-4)) as f64;
    let mut dabs = Vec::new();
    let mut carry = 0.0f64;
    let mut dab_idx = 0u32;

    let mut emit = |pos: Vec3| {
        let j_size = 1.0 + (pcg_unit(dab_idx, cfg.seed) * 2.0 - 1.0) * cfg.jitter_size;
        let j_flow = 1.0 + (pcg_unit(dab_idx, cfg.seed.wrapping_add(97)) * 2.0 - 1.0) * cfg.jitter_flow;
        dabs.push(StrokeDab {
            pos,
            size_mul: j_size.max(0.05),
            flow_mul: j_flow.clamp(0.05, 1.0),
        });
        dab_idx = dab_idx.wrapping_add(1);
    };

    emit(filtered[0]);
    for w in filtered.windows(2) {
        let a = w[0];
        let b = w[1];
        let seg = b - a;
        let slen = seg.len();
        if slen < 1e-8 {
            continue;
        }
        let dir = seg / slen;
        let mut cursor = step - carry;
        while cursor <= slen {
            emit(a + dir * cursor);
            cursor += step;
        }
        carry = slen - (cursor - step);
    }
    dabs
}

/// Camera visibility result returned by [`EyeDepth`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisibilityResult {
    Visible,
    Uncertain,
    Occluded,
}

/// Software eye-depth z-buffer testing front-facing brush stamp visibility across a 3×3 neighborhood.
#[derive(Debug, Clone)]
pub struct EyeDepth {
    pub width: u32,
    pub height: u32,
    pub view_proj: [[f32; 4]; 4],
    pub eye: Vec3,
    depths: Vec<f32>,
}

#[inline]
fn mul_mat4_pos(m: &[[f32; 4]; 4], p: Vec3) -> [f32; 4] {
    let x = p.x as f32;
    let y = p.y as f32;
    let z = p.z as f32;
    [
        m[0][0] * x + m[1][0] * y + m[2][0] * z + m[3][0],
        m[0][1] * x + m[1][1] * y + m[2][1] * z + m[3][1],
        m[0][2] * x + m[1][2] * y + m[2][2] * z + m[3][2],
        m[0][3] * x + m[1][3] * y + m[2][3] * z + m[3][3],
    ]
}

impl EyeDepth {
    /// Rasterizes a software eye-depth map over all mesh triangles using column-major `view_proj`.
    pub fn build(mesh: &PolyMesh, view_proj: [[f32; 4]; 4], eye: Vec3, width: u32, height: u32) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        let wi = w as usize;
        let hi = h as usize;
        let mut depths = vec![f32::MAX; wi * hi];
        let wf = w as f32;
        let hf = h as f32;

        for (fi, f) in mesh.faces.iter().enumerate() {
            if f.verts.len() < 3 || f.verts.iter().any(|&vi| vi >= mesh.verts.len()) {
                continue;
            }
            for [c0, c1, c2] in mesh.triangulate_face_corners(fi) {
                let p0 = mesh.verts[f.verts[c0]];
                let p1 = mesh.verts[f.verts[c1]];
                let p2 = mesh.verts[f.verts[c2]];
                let q0 = mul_mat4_pos(&view_proj, p0);
                let q1 = mul_mat4_pos(&view_proj, p1);
                let q2 = mul_mat4_pos(&view_proj, p2);
                if q0[3] <= 1e-4 || q1[3] <= 1e-4 || q2[3] <= 1e-4 {
                    continue;
                }
                let s0 = [
                    (q0[0] / q0[3] * 0.5 + 0.5) * wf,
                    (0.5 - q0[1] / q0[3] * 0.5) * hf,
                ];
                let s1 = [
                    (q1[0] / q1[3] * 0.5 + 0.5) * wf,
                    (0.5 - q1[1] / q1[3] * 0.5) * hf,
                ];
                let s2 = [
                    (q2[0] / q2[3] * 0.5 + 0.5) * wf,
                    (0.5 - q2[1] / q2[3] * 0.5) * hf,
                ];
                let d0 = (p0 - eye).len() as f32;
                let d1 = (p1 - eye).len() as f32;
                let d2 = (p2 - eye).len() as f32;

                let area = (s1[0] - s0[0]) * (s2[1] - s0[1]) - (s2[0] - s0[0]) * (s1[1] - s0[1]);
                if area.abs() < 1e-4 {
                    continue;
                }
                let min_x = s0[0].min(s1[0]).min(s2[0]).floor().clamp(0.0, wf - 1.0) as usize;
                let max_x = s0[0].max(s1[0]).max(s2[0]).ceil().clamp(0.0, wf - 1.0) as usize;
                let min_y = s0[1].min(s1[1]).min(s2[1]).floor().clamp(0.0, hf - 1.0) as usize;
                let max_y = s0[1].max(s1[1]).max(s2[1]).ceil().clamp(0.0, hf - 1.0) as usize;

                for py in min_y..=max_y {
                    let cy = py as f32 + 0.5;
                    for px in min_x..=max_x {
                        let cx = px as f32 + 0.5;
                        let b0 = ((s1[0] - cx) * (s2[1] - cy) - (s2[0] - cx) * (s1[1] - cy)) / area;
                        let b1 = ((s2[0] - cx) * (s0[1] - cy) - (s0[0] - cx) * (s2[1] - cy)) / area;
                        let b2 = 1.0 - b0 - b1;
                        if b0 < -1e-3 || b1 < -1e-3 || b2 < -1e-3 {
                            continue;
                        }
                        let depth = d0 * b0 + d1 * b1 + d2 * b2;
                        let idx = py * wi + px;
                        if depth < depths[idx] {
                            depths[idx] = depth;
                        }
                    }
                }
            }
        }
        Self {
            width: w,
            height: h,
            view_proj,
            eye,
            depths,
        }
    }

    /// Queries 3×3 neighborhood around the projected pixel of `world_pos`.
    pub fn is_visible(&self, world_pos: Vec3, scene_radius: f32) -> VisibilityResult {
        let q = mul_mat4_pos(&self.view_proj, world_pos);
        if q[3] <= 1e-4 {
            return VisibilityResult::Occluded;
        }
        let sx = ((q[0] / q[3] * 0.5 + 0.5) * (self.width as f32)).floor() as isize;
        let sy = ((0.5 - q[1] / q[3] * 0.5) * (self.height as f32)).floor() as isize;
        if sx < 0 || sy < 0 || sx >= self.width as isize || sy >= self.height as isize {
            return VisibilityResult::Occluded;
        }
        let d = (world_pos - self.eye).len() as f32;
        let bias = 0.004 * scene_radius.max(1e-3);
        let mut near = f32::MAX;
        let mut far = 0.0f32;
        let mut has_empty = false;
        let wi = self.width as isize;
        let hi = self.height as isize;
        for oy in -1..=1 {
            for ox in -1..=1 {
                let x = sx + ox;
                let y = sy + oy;
                if x < 0 || y < 0 || x >= wi || y >= hi {
                    has_empty = true;
                    continue;
                }
                let sd = self.depths[(y as usize) * (self.width as usize) + (x as usize)];
                if sd >= f32::MAX * 0.5 {
                    has_empty = true;
                } else {
                    near = near.min(sd);
                    far = far.max(sd);
                }
            }
        }
        if near >= f32::MAX * 0.5 {
            return VisibilityResult::Visible;
        }
        if d <= near + bias {
            VisibilityResult::Visible
        } else if has_empty || d <= far + bias + far * 0.002 {
            VisibilityResult::Uncertain
        } else {
            VisibilityResult::Occluded
        }
    }
}

/// Screen-space projected image stencil (`NDC` quad).
#[derive(Debug, Clone)]
pub struct StencilSpec {
    pub view_proj: [[f32; 4]; 4],
    pub center_ndc: [f32; 2],
    pub half_size_ndc: [f32; 2],
    pub rotation_rad: f32,
    pub tile: bool,
    pub use_color: bool,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl StencilSpec {
    /// Projects `world_pos` into stencil UV space returning `Some((linear_rgb, alpha))` if inside stencil bounds.
    pub fn sample_world(&self, world_pos: Vec3) -> Option<([f32; 3], f32)> {
        if self.width == 0
            || self.height == 0
            || self.rgba.len() < (self.width as usize) * (self.height as usize) * 4
        {
            return None;
        }
        let q = mul_mat4_pos(&self.view_proj, world_pos);
        if q[3] <= 1e-4 {
            return None;
        }
        let dx = q[0] / q[3] - self.center_ndc[0];
        let dy = q[1] / q[3] - self.center_ndc[1];
        let (s, c) = (-self.rotation_rad).sin_cos();
        let rx = dx * c - dy * s;
        let ry = dx * s + dy * c;
        let u_raw = rx / self.half_size_ndc[0].max(1e-4) * 0.5 + 0.5;
        let v_raw = 0.5 - ry / self.half_size_ndc[1].max(1e-4) * 0.5;
        let (u, v) = if self.tile {
            (u_raw.rem_euclid(1.0), v_raw.rem_euclid(1.0))
        } else if (0.0..=1.0).contains(&u_raw) && (0.0..=1.0).contains(&v_raw) {
            (u_raw, v_raw)
        } else {
            return None;
        };
        let px = ((u * (self.width as f32 - 1.0)).round() as usize).min(self.width as usize - 1);
        let py = ((v * (self.height as f32 - 1.0)).round() as usize).min(self.height as usize - 1);
        let i = (py * (self.width as usize) + px) * 4;
        let r = srgb_to_linear(self.rgba[i] as f32 / 255.0);
        let g = srgb_to_linear(self.rgba[i + 1] as f32 / 255.0);
        let b = srgb_to_linear(self.rgba[i + 2] as f32 / 255.0);
        let a = self.rgba[i + 3] as f32 / 255.0;
        if self.use_color {
            Some(([r, g, b], a))
        } else {
            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            Some(([luma, luma, luma], a * luma))
        }
    }
}

/// Pickup brush behavior (`Clone` from offset texel or `Smudge` carrying color along symmetry lanes).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PickupMode {
    Clone { offset: [i32; 2] },
    Smudge { strength: f32 },
}

#[derive(Debug, Clone)]
struct SmudgeLane {
    prev_uv: Option<[f32; 2]>,
    carried: [f32; 3],
    has_carry: bool,
}

/// Per-symmetry-lane isolated smudge trail state so mirror copies do not bleed into one another.
#[derive(Debug, Clone, Default)]
pub struct SmudgeState {
    lanes: BTreeMap<u16, SmudgeLane>,
}

impl SmudgeState {
    pub fn lane_count(&self) -> usize {
        self.lanes.len()
    }

    fn step_lane(&mut self, lane_id: u16, uv: [f32; 2], sampled: [f32; 3], strength: f32) -> [f32; 3] {
        let s = strength.clamp(0.0, 1.0);
        let entry = self.lanes.entry(lane_id).or_insert(SmudgeLane {
            prev_uv: None,
            carried: sampled,
            has_carry: false,
        });
        let jumped = entry
            .prev_uv
            .is_some_and(|p| (p[0] - uv[0]).hypot(p[1] - uv[1]) > 0.35);
        let out = if !entry.has_carry || jumped {
            entry.carried = sampled;
            entry.has_carry = true;
            sampled
        } else {
            let mixed = mix3(sampled, entry.carried, s);
            entry.carried = mix3(entry.carried, sampled, 1.0 - s * 0.85);
            mixed
        };
        entry.prev_uv = Some(uv);
        out
    }
}

/// Advanced 3D stroke rasterizer supporting [`Symmetry`], [`EyeDepth`] visibility occlusion,
/// optional [`StencilSpec`] projection, and [`PickupMode`] (`Clone` / isolated-lane `Smudge`).
#[allow(clippy::too_many_arguments)]
pub fn rasterize_3d_stroke_advanced(
    canvas: &mut PaintCanvas,
    mesh: &PolyMesh,
    bvh: &MeshBvh,
    gbuf: &UvGBuffer,
    stroke_points: &[(Vec3, Vec3)],
    stamp: &BrushStamp,
    stroke_cfg: &StrokeConfig,
    symmetry: &Symmetry,
    eye_depth: Option<&EyeDepth>,
    stencil: Option<&StencilSpec>,
    pickup: Option<(PickupMode, &mut SmudgeState)>,
) {
    if stroke_points.is_empty() || canvas.width == 0 || canvas.height == 0 {
        return;
    }
    let bb = mesh.aabb();
    let pivot = if bb.is_valid() { bb.center() } else { Vec3::ZERO };
    let scene_r = if bb.is_valid() {
        (bb.max - bb.min).len() as f32 * 0.5
    } else {
        1.0
    };

    let raw_pts: Vec<Vec3> = stroke_points.iter().map(|&(p, _)| p).collect();
    let dabs = sample_stroke_points(&raw_pts, stamp.radius, stroke_cfg);
    let mut pickup_mut = pickup;

    for (di, dab) in dabs.iter().enumerate() {
        let wn = stroke_points
            .get(di.min(stroke_points.len() - 1))
            .map(|x| x.1)
            .unwrap_or(Vec3::Z);
        let copies = symmetry.expand(dab.pos, wn, pivot);
        for (lane_id, wp, copy_n) in copies {
            if let Some(ed) = eye_depth {
                if ed.is_visible(wp, scene_r) == VisibilityResult::Occluded {
                    continue;
                }
            }
            let mut copy_stamp = *stamp;
            copy_stamp.radius = (stamp.radius * dab.size_mul).max(1e-5);
            copy_stamp.opacity = (stamp.opacity * dab.flow_mul).clamp(0.0, 1.0);

            if let Some(st) = stencil {
                if let Some((sc, sa)) = st.sample_world(wp) {
                    copy_stamp.color = sc;
                    copy_stamp.opacity = (copy_stamp.opacity * sa).clamp(0.0, 1.0);
                } else {
                    continue;
                }
            }

            if let Some((mode, ref mut state)) = pickup_mut {
                if let Some(cp) = bvh.nearest_point(wp, (copy_stamp.radius as f64).powi(2) * 4.0) {
                    if let Some(tr) = bvh.tri_by_id(cp.tri) {
                        let w0 = (1.0 - cp.bary[0] - cp.bary[1]).max(0.0) as f32;
                        let w1 = cp.bary[0].max(0.0) as f32;
                        let w2 = cp.bary[1].max(0.0) as f32;
                        let uv = [
                            tr.uvs[0][0] * w0 + tr.uvs[1][0] * w1 + tr.uvs[2][0] * w2,
                            tr.uvs[0][1] * w0 + tr.uvs[1][1] * w1 + tr.uvs[2][1] * w2,
                        ];
                        let px = (uv[0] * (canvas.width as f32 - 1.0)).round() as i32;
                        let py = (uv[1] * (canvas.height as f32 - 1.0)).round() as i32;
                        match mode {
                            PickupMode::Clone { offset } => {
                                let sx = (px + offset[0]).clamp(0, canvas.width as i32 - 1) as usize;
                                let sy = (py + offset[1]).clamp(0, canvas.height as i32 - 1) as usize;
                                copy_stamp.color =
                                    canvas.albedo_linear[sy * (canvas.width as usize) + sx];
                            }
                            PickupMode::Smudge { strength } => {
                                let sx = px.clamp(0, canvas.width as i32 - 1) as usize;
                                let sy = py.clamp(0, canvas.height as i32 - 1) as usize;
                                let cur = canvas.albedo_linear[sy * (canvas.width as usize) + sx];
                                copy_stamp.color = state.step_lane(lane_id, uv, cur, strength);
                            }
                        }
                    }
                }
            }

            rasterize_3d_stamp(canvas, mesh, bvh, gbuf, wp, copy_n, &copy_stamp);
        }
    }
}

// ============================================================================
// K-MAT6/K-MAT7: paint layer stack, Soften/Sharpen, Flood/Gradient fill,
// seam bleed, Project Image, and UDIM tile painting.
// ============================================================================

/// Which material channel a [`PaintLayer`] writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaintSlot {
    Albedo,
    Roughness,
    Metallic,
    Height,
    Normal,
    Emissive,
    Opacity,
}

/// One non-destructive layer in a [`PaintStack`] (bottom-to-top order).
#[derive(Debug, Clone)]
pub struct PaintLayer {
    pub name: String,
    pub slot: PaintSlot,
    pub canvas: PaintCanvas,
    pub opacity: f32,
    pub blend: BlendMode,
    pub visible: bool,
    /// Optional per-pixel alpha mask (`width*height`, 0..1); `None` = full.
    pub mask: Option<Vec<f32>>,
}

impl PaintLayer {
    pub fn new(name: impl Into<String>, slot: PaintSlot, canvas: PaintCanvas) -> Self {
        Self {
            name: name.into(),
            slot,
            canvas,
            opacity: 1.0,
            blend: BlendMode::Normal,
            visible: true,
            mask: None,
        }
    }
}

/// Ordered layer stack composited onto a base [`PaintCanvas`].
#[derive(Debug, Clone)]
pub struct PaintStack {
    pub width: u32,
    pub height: u32,
    pub layers: Vec<PaintLayer>,
}

impl PaintStack {
    pub fn new(width: u32, height: u32) -> Self {
        Self { width, height, layers: Vec::new() }
    }

    pub fn layer(&self, name: &str) -> Option<&PaintLayer> {
        self.layers.iter().find(|l| l.name == name)
    }

    pub fn layer_mut(&mut self, name: &str) -> Option<&mut PaintLayer> {
        self.layers.iter_mut().find(|l| l.name == name)
    }

    /// Composites all visible layers (bottom first) onto `base`.
    pub fn composite_onto(&self, base: &mut PaintCanvas) {
        if base.width != self.width || base.height != self.height {
            return;
        }
        let total = (self.width as usize) * (self.height as usize);
        for layer in &self.layers {
            if !layer.visible || layer.opacity <= 0.0 {
                continue;
            }
            if layer.canvas.width != self.width || layer.canvas.height != self.height {
                continue;
            }
            for i in 0..total {
                if !layer.canvas.covered[i] {
                    continue;
                }
                let mask_w = layer.mask.as_ref().map(|m| m.get(i).copied().unwrap_or(1.0)).unwrap_or(1.0);
                let w = (layer.opacity * mask_w).clamp(0.0, 1.0);
                if w <= 1e-6 {
                    continue;
                }
                match layer.slot {
                    PaintSlot::Albedo => {
                        let b = blend3(layer.blend, base.albedo_linear[i], layer.canvas.albedo_linear[i]);
                        base.albedo_linear[i] = mix3(base.albedo_linear[i], b, w).map(|v| v.clamp(0.0, 1.0));
                    }
                    PaintSlot::Emissive => {
                        let b = blend3(layer.blend, base.emissive_linear[i], layer.canvas.emissive_linear[i]);
                        base.emissive_linear[i] = mix3(base.emissive_linear[i], b, w).map(|v| v.clamp(0.0, 1.0));
                    }
                    PaintSlot::Roughness => {
                        let b = blend1(layer.blend, base.roughness[i], layer.canvas.roughness[i]).clamp(0.04, 1.0);
                        base.roughness[i] += (b - base.roughness[i]) * w;
                    }
                    PaintSlot::Metallic => {
                        let b = blend1(layer.blend, base.metallic[i], layer.canvas.metallic[i]).clamp(0.0, 1.0);
                        base.metallic[i] += (b - base.metallic[i]) * w;
                    }
                    PaintSlot::Height => {
                        let b = blend1(layer.blend, base.height_val[i], layer.canvas.height_val[i]).clamp(0.0, 1.0);
                        base.height_val[i] += (b - base.height_val[i]) * w;
                    }
                    PaintSlot::Normal => {
                        let src = layer.canvas.normal_rgb[i];
                        let blended = blend3(layer.blend, base.normal_rgb[i], src);
                        base.normal_rgb[i] = mix3(base.normal_rgb[i], blended, w).map(|v| v.clamp(0.0, 1.0));
                    }
                    PaintSlot::Opacity => {
                        // Opacity slot blends metallic-channel alpha carrier is
                        // not modeled in PaintCanvas; documented no-op channel
                        // (alpha lives in the committed maps' opacity_map via
                        // layer mask export, not the float canvas).
                    }
                }
            }
        }
    }

    /// Composites onto a fresh blank canvas and returns it.
    pub fn composite(&self, base_color: [f32; 3]) -> PaintCanvas {
        let mut base = PaintCanvas::blank(self.width, self.height, base_color, 0.5);
        self.composite_onto(&mut base);
        base
    }
}

fn gaussian_blurred_albedo(canvas: &PaintCanvas, x: usize, y: usize, radius: usize) -> [f32; 3] {
    let w = canvas.width as usize;
    let h = canvas.height as usize;
    let sigma = (radius.max(1) as f32) * 0.5;
    let mut sum = [0.0f32; 3];
    let mut wsum = 0.0f32;
    let x0 = x.saturating_sub(radius);
    let x1 = (x + radius).min(w - 1);
    let y0 = y.saturating_sub(radius);
    let y1 = (y + radius).min(h - 1);
    for yy in y0..=y1 {
        for xx in x0..=x1 {
            let dx = xx as f32 - x as f32;
            let dy = yy as f32 - y as f32;
            let gw = (-(dx * dx + dy * dy) / (2.0 * sigma * sigma)).exp();
            let c = canvas.albedo_linear[yy * w + xx];
            sum = [sum[0] + c[0] * gw, sum[1] + c[1] * gw, sum[2] + c[2] * gw];
            wsum += gw;
        }
    }
    if wsum > 1e-9 {
        [sum[0] / wsum, sum[1] / wsum, sum[2] / wsum]
    } else {
        canvas.albedo_linear[y * w + x]
    }
}

/// K-MAT7 Soften (2D UV dab): pulls texels toward their Gaussian blur.
/// `strength` 0..1, `radius_px` blur neighborhood.
pub fn soften_uv_stamp(canvas: &mut PaintCanvas, uv: [f32; 2], radius_uv: f32, hardness: f32, strength: f32) {
    sharpen_soften_uv(canvas, uv, radius_uv, hardness, strength, false);
}

/// K-MAT7 Sharpen (2D UV dab): unsharp mask `c + strength*(c - blur)`.
pub fn sharpen_uv_stamp(canvas: &mut PaintCanvas, uv: [f32; 2], radius_uv: f32, hardness: f32, strength: f32) {
    sharpen_soften_uv(canvas, uv, radius_uv, hardness, strength, true);
}

fn sharpen_soften_uv(canvas: &mut PaintCanvas, uv: [f32; 2], radius_uv: f32, hardness: f32, strength: f32, sharpen: bool) {
    let w = canvas.width as usize;
    let h = canvas.height as usize;
    if w == 0 || h == 0 || radius_uv <= 0.0 || strength <= 0.0 {
        return;
    }
    let wf = w as f32;
    let hf = h as f32;
    let blur_radius = (radius_uv * wf.min(hf) * 0.5).round().max(1.0) as usize;
    let snapshot = canvas.albedo_linear.clone();
    let x0 = ((uv[0] - radius_uv) * wf).floor().max(0.0) as usize;
    let x1 = ((uv[0] + radius_uv) * wf).ceil().min(wf - 1.0) as usize;
    let y0 = ((uv[1] - radius_uv) * hf).floor().max(0.0) as usize;
    let y1 = ((uv[1] + radius_uv) * hf).ceil().min(hf - 1.0) as usize;
    // Blur reads from the snapshot so dabs do not smear sequentially.
    let snap_canvas = PaintCanvas {
        albedo_linear: snapshot.clone(),
        ..PaintCanvas::blank(canvas.width, canvas.height, [0.0; 3], 0.5)
    };
    for y in y0..=y1 {
        for x in x0..=x1 {
            let idx = y * w + x;
            if !canvas.covered[idx] {
                continue;
            }
            let tu = (x as f32 + 0.5) / wf;
            let tv = (y as f32 + 0.5) / hf;
            let d = (tu - uv[0]).hypot(tv - uv[1]);
            let weight = dab_weight(d, radius_uv, hardness, 1.0);
            if weight <= 1e-5 {
                continue;
            }
            let blurred = gaussian_blurred_albedo(&snap_canvas, x, y, blur_radius);
            let cur = snapshot[idx];
            let target = if sharpen {
                [
                    cur[0] + (cur[0] - blurred[0]) * strength,
                    cur[1] + (cur[1] - blurred[1]) * strength,
                    cur[2] + (cur[2] - blurred[2]) * strength,
                ]
            } else {
                [
                    cur[0] + (blurred[0] - cur[0]) * strength,
                    cur[1] + (blurred[1] - cur[1]) * strength,
                    cur[2] + (blurred[2] - cur[2]) * strength,
                ]
            };
            canvas.albedo_linear[idx] = mix3(cur, target.map(|v| v.clamp(0.0, 1.0)), weight)
                .map(|v| v.clamp(0.0, 1.0));
        }
    }
}

/// Collects `(texel_idx, dist3) -> surface point` for a 3D dab, mirroring
/// `rasterize_3d_stamp`'s BVH/UV walk (shared by soften/project tools).
fn collect_3d_dab_texels(
    canvas: &PaintCanvas,
    bvh: &MeshBvh,
    world_pos: Vec3,
    world_normal: Vec3,
    radius: f32,
) -> Vec<(usize, f32, Vec3)> {
    let cw = canvas.width as usize;
    let ch = canvas.height as usize;
    let mut out = Vec::new();
    if cw == 0 || ch == 0 || radius <= 0.0 {
        return out;
    }
    let r = radius as f64;
    let hits = bvh.query_aabb(world_pos - Vec3::new(r, r, r), world_pos + Vec3::new(r, r, r));
    if hits.is_empty() {
        return out;
    }
    let wn = if world_normal.len_sq() > 1e-12 { world_normal.normalized() } else { Vec3::Z };
    let mut best: Vec<Option<(f32, Vec3)>> = vec![None; cw * ch];
    let wf = cw as f32;
    let hf = ch as f32;
    for ti in hits {
        let Some(tr) = bvh.tri_by_id(ti) else { continue };
        if tr.geo_normal.dot(wn) <= -0.15 {
            continue;
        }
        let (u0, u1, u2) = (tr.uvs[0], tr.uvs[1], tr.uvs[2]);
        let den = (u1[1] - u2[1]) * (u0[0] - u2[0]) + (u2[0] - u1[0]) * (u0[1] - u2[1]);
        if den.abs() < 1e-12 {
            continue;
        }
        let (min_u, max_u) = (u0[0].min(u1[0]).min(u2[0]).clamp(0.0, 1.0), u0[0].max(u1[0]).max(u2[0]).clamp(0.0, 1.0));
        let (min_v, max_v) = (u0[1].min(u1[1]).min(u2[1]).clamp(0.0, 1.0), u0[1].max(u1[1]).max(u2[1]).clamp(0.0, 1.0));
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
                let (s0, s1, s2) = (b0.max(0.0), b1.max(0.0), b2.max(0.0));
                let sum = (s0 + s1 + s2).max(1e-6);
                let (w0, w1, w2) = ((s0 / sum) as f64, (s1 / sum) as f64, (s2 / sum) as f64);
                let p = tr.verts[0] * w0 + tr.verts[1] * w1 + tr.verts[2] * w2;
                let d3 = (p - world_pos).len() as f32;
                if d3 < radius {
                    let n = (tr.shading_normals[0] * w0 + tr.shading_normals[1] * w1 + tr.shading_normals[2] * w2).normalized();
                    if n.dot(wn) > 0.1 {
                        let better = match &best[idx] {
                            None => true,
                            Some((bd, _)) => d3 < *bd,
                        };
                        if better {
                            best[idx] = Some((d3, p));
                        }
                    }
                }
            }
        }
    }
    for (idx, slot) in best.iter().enumerate() {
        if let Some((d, p)) = slot {
            out.push((idx, *d, *p));
        }
    }
    out
}

/// K-MAT7 Soften/Sharpen in 3D: affected texels are pulled toward (or pushed
/// from) their UV-Gaussian blur, crossing UV islands like a Draw dab.
#[allow(clippy::too_many_arguments)]
pub fn soften_sharpen_3d_stamp(
    canvas: &mut PaintCanvas,
    mesh: &PolyMesh,
    bvh: &MeshBvh,
    gbuf: &UvGBuffer,
    world_pos: Vec3,
    world_normal: Vec3,
    radius: f32,
    hardness: f32,
    strength: f32,
    sharpen: bool,
) {
    let _ = (mesh, gbuf);
    let texels = collect_3d_dab_texels(canvas, bvh, world_pos, world_normal, radius);
    if texels.is_empty() || strength <= 0.0 {
        return;
    }
    let w = canvas.width as usize;
    let blur_radius = ((radius * 40.0) as usize).clamp(1, 16);
    let mut snap_canvas = canvas.clone();
    snap_canvas.albedo_linear = canvas.albedo_linear.clone();
    for (idx, d3, _p) in texels {
        let weight = dab_weight(d3, radius, hardness, strength.clamp(0.0, 1.0));
        if weight <= 1e-5 {
            continue;
        }
        let x = idx % w;
        let y = idx / w;
        let blurred = gaussian_blurred_albedo(&snap_canvas, x, y, blur_radius);
        let cur = canvas.albedo_linear[idx];
        let target = if sharpen {
            [
                cur[0] + (cur[0] - blurred[0]),
                cur[1] + (cur[1] - blurred[1]),
                cur[2] + (cur[2] - blurred[2]),
            ]
        } else {
            blurred
        };
        canvas.albedo_linear[idx] = mix3(cur, target.map(|v| v.clamp(0.0, 1.0)), weight).map(|v| v.clamp(0.0, 1.0));
    }
}

/// K-MAT7 Flood Fill: 4-connected BFS from `seed_uv`; fills texels whose
/// linear RGB distance to the seed color is within `tolerance` (0..~1.7).
/// Returns the number of filled texels.
pub fn flood_fill(canvas: &mut PaintCanvas, seed_uv: [f32; 2], color: [f32; 3], tolerance: f32) -> usize {
    let w = canvas.width as usize;
    let h = canvas.height as usize;
    if w == 0 || h == 0 {
        return 0;
    }
    let sx = (seed_uv[0].clamp(0.0, 0.999_999) * w as f32) as usize;
    let sy = (seed_uv[1].clamp(0.0, 0.999_999) * h as f32) as usize;
    let seed_idx = sy * w + sx;
    let seed_color = canvas.albedo_linear[seed_idx];
    let tol = tolerance.max(0.0);
    let mut visited = vec![false; w * h];
    let mut stack = vec![seed_idx];
    visited[seed_idx] = true;
    let mut filled = 0usize;
    while let Some(idx) = stack.pop() {
        let c = canvas.albedo_linear[idx];
        let dist = ((c[0] - seed_color[0]).powi(2)
            + (c[1] - seed_color[1]).powi(2)
            + (c[2] - seed_color[2]).powi(2))
            .sqrt();
        if dist > tol {
            continue;
        }
        canvas.albedo_linear[idx] = color.map(|v| v.clamp(0.0, 1.0));
        filled += 1;
        let (x, y) = (idx % w, idx / w);
        for (nx, ny) in [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)] {
            if nx >= w || ny >= h {
                continue;
            }
            let ni = ny * w + nx;
            if !visited[ni] {
                visited[ni] = true;
                stack.push(ni);
            }
        }
    }
    filled
}

/// K-MAT7 Gradient Fill: linear ramp from `color_a` at `uv_a` to `color_b`
/// at `uv_b` across the whole canvas (covered texels only).
pub fn gradient_fill(canvas: &mut PaintCanvas, uv_a: [f32; 2], uv_b: [f32; 2], color_a: [f32; 3], color_b: [f32; 3]) {
    let w = canvas.width as usize;
    let h = canvas.height as usize;
    if w == 0 || h == 0 {
        return;
    }
    let d = [uv_b[0] - uv_a[0], uv_b[1] - uv_a[1]];
    let len2 = d[0] * d[0] + d[1] * d[1];
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            if !canvas.covered[idx] {
                continue;
            }
            let tu = (x as f32 + 0.5) / w as f32;
            let tv = (y as f32 + 0.5) / h as f32;
            let t = if len2 > 1e-12 {
                (((tu - uv_a[0]) * d[0] + (tv - uv_a[1]) * d[1]) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            canvas.albedo_linear[idx] = [
                color_a[0] + (color_b[0] - color_a[0]) * t,
                color_a[1] + (color_b[1] - color_a[1]) * t,
                color_a[2] + (color_b[2] - color_a[2]) * t,
            ]
            .map(|v| v.clamp(0.0, 1.0));
        }
    }
}

/// K-MAT6 on-the-fly seam bleed: dilates painted colors into uncovered
/// texels up to `radius_px` (Blender's 2..8 px paint bleed). Returns the
/// number of newly bled texels. All float channels dilate together.
pub fn bleed_seams(canvas: &mut PaintCanvas, radius_px: usize) -> usize {
    let w = canvas.width as usize;
    let h = canvas.height as usize;
    if w == 0 || h == 0 || radius_px == 0 {
        return 0;
    }
    let mut total_bled = 0usize;
    for _ in 0..radius_px {
        let mut additions: Vec<(usize, [f32; 3], f32, f32, f32, [f32; 3], [f32; 3])> = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let idx = y * w + x;
                if canvas.covered[idx] {
                    continue;
                }
                let mut source: Option<usize> = None;
                for (nx, ny) in [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)] {
                    if nx >= w || ny >= h {
                        continue;
                    }
                    let ni = ny * w + nx;
                    if canvas.covered[ni] {
                        source = Some(ni);
                        break;
                    }
                }
                if let Some(si) = source {
                    additions.push((
                        idx,
                        canvas.albedo_linear[si],
                        canvas.roughness[si],
                        canvas.metallic[si],
                        canvas.height_val[si],
                        canvas.emissive_linear[si],
                        canvas.normal_rgb[si],
                    ));
                }
            }
        }
        if additions.is_empty() {
            break;
        }
        for (idx, alb, rgh, met, hei, emi, nor) in additions {
            canvas.albedo_linear[idx] = alb;
            canvas.roughness[idx] = rgh;
            canvas.metallic[idx] = met;
            canvas.height_val[idx] = hei;
            canvas.emissive_linear[idx] = emi;
            canvas.normal_rgb[idx] = nor;
            canvas.covered[idx] = true;
            total_bled += 1;
        }
    }
    total_bled
}

/// Image-space transform for Project Image (`rasterize_3d_project_image`).
#[derive(Debug, Clone, Copy)]
pub struct ProjectImageTransform {
    /// Camera basis (eye/right/up/forward + tan-half-fov/aspect).
    pub eye: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub forward: Vec3,
    pub tan_half_fov_y: f32,
    pub aspect: f32,
    /// Offset/scale/rotation applied in image UV space.
    pub offset: [f32; 2],
    pub scale: f32,
    pub rotation_rad: f32,
}

/// K-MAT7 Project Image: decal-stamps an external linear-RGB image through
/// the camera onto the mesh surface (crossing UV islands). Bilinear sample,
/// dab-weighted by 3D distance falloff.
#[allow(clippy::too_many_arguments)]
pub fn rasterize_3d_project_image(
    canvas: &mut PaintCanvas,
    mesh: &PolyMesh,
    bvh: &MeshBvh,
    gbuf: &UvGBuffer,
    world_pos: Vec3,
    world_normal: Vec3,
    radius: f32,
    hardness: f32,
    opacity: f32,
    image: &[[f32; 3]],
    image_w: u32,
    image_h: u32,
    tf: &ProjectImageTransform,
) {
    let _ = (mesh, gbuf);
    if image_w == 0 || image_h == 0 || image.len() < (image_w * image_h) as usize {
        return;
    }
    let texels = collect_3d_dab_texels(canvas, bvh, world_pos, world_normal, radius);
    let cosr = tf.rotation_rad.cos();
    let sinr = tf.rotation_rad.sin();
    for (idx, d3, p) in texels {
        let weight = dab_weight(d3, radius, hardness, opacity);
        if weight <= 1e-5 {
            continue;
        }
        let d = p - tf.eye;
        let z = d.dot(tf.forward).max(1e-6);
        let t = tf.tan_half_fov_y as f64;
        let t = t.max(1e-6);
        let mut iu = 0.5 + 0.5 * d.dot(tf.right) / (z * t * (tf.aspect as f64).max(1e-6));
        let mut iv = 0.5 + 0.5 * d.dot(tf.up) / (z * t);
        // Center, rotate/scale, offset.
        iu = (iu - 0.5) * tf.scale as f64;
        iv = (iv - 0.5) * tf.scale as f64;
        let (cosr, sinr) = (cosr as f64, sinr as f64);
        let (ru, rv) = (iu * cosr - iv * sinr, iu * sinr + iv * cosr);
        let iu = (ru + 0.5 + tf.offset[0] as f64) as f32;
        let iv = (rv + 0.5 + tf.offset[1] as f64) as f32;
        if !(0.0..=1.0).contains(&iu) || !(0.0..=1.0).contains(&iv) {
            continue;
        }
        // Bilinear sample of the source image.
        let fx = (iu * image_w as f32 - 0.5).clamp(0.0, (image_w - 1) as f32);
        let fy = (iv * image_h as f32 - 0.5).clamp(0.0, (image_h - 1) as f32);
        let x0 = fx.floor() as usize;
        let y0 = fy.floor() as usize;
        let x1 = (x0 + 1).min(image_w as usize - 1);
        let y1 = (y0 + 1).min(image_h as usize - 1);
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let iw = image_w as usize;
        let sample = |x: usize, y: usize| image[y * iw + x];
        let (c00, c10, c01, c11) = (sample(x0, y0), sample(x1, y0), sample(x0, y1), sample(x1, y1));
        let col = [
            (c00[0] * (1.0 - tx) + c10[0] * tx) * (1.0 - ty) + (c01[0] * (1.0 - tx) + c11[0] * tx) * ty,
            (c00[1] * (1.0 - tx) + c10[1] * tx) * (1.0 - ty) + (c01[1] * (1.0 - tx) + c11[1] * tx) * ty,
            (c00[2] * (1.0 - tx) + c10[2] * tx) * (1.0 - ty) + (c01[2] * (1.0 - tx) + c11[2] * tx) * ty,
        ];
        let cur = canvas.albedo_linear[idx];
        canvas.albedo_linear[idx] = mix3(cur, col.map(|v| v.clamp(0.0, 1.0)), weight).map(|v| v.clamp(0.0, 1.0));
    }
}

/// K-MAT7 UDIM tile set: per-tile float canvases keyed by UDIM tile id
/// (`1001 + floor(u) + floor(v)*10`), created on demand by strokes.
#[derive(Debug, Clone)]
pub struct UdimPaintSet {
    pub width: u32,
    pub height: u32,
    pub tiles: BTreeMap<u32, PaintCanvas>,
}

impl UdimPaintSet {
    pub fn new(width: u32, height: u32) -> Self {
        Self { width, height, tiles: BTreeMap::new() }
    }

    /// Blender `tile_add`: creates (or returns) a tile filled with `fill`.
    pub fn tile_add(&mut self, tile: u32) -> &mut PaintCanvas {
        self.tiles
            .entry(tile)
            .or_insert_with(|| PaintCanvas::blank(self.width, self.height, [0.0; 3], 0.5))
    }

    pub fn tile_remove(&mut self, tile: u32) -> bool {
        self.tiles.remove(&tile).is_some()
    }

    /// Blender `tile_fill` UV Grid: checkerboard of the tile's own UV space.
    pub fn tile_fill_uv_grid(&mut self, tile: u32, cells: u32, color_a: [f32; 3], color_b: [f32; 3]) {
        let canvas = self.tile_add(tile);
        let cells = cells.max(1);
        for y in 0..canvas.height as usize {
            for x in 0..canvas.width as usize {
                let idx = y * canvas.width as usize + x;
                let checker = ((x as u32 / (canvas.width / cells).max(1)) + (y as u32 / (canvas.height / cells).max(1))) % 2 == 0;
                canvas.albedo_linear[idx] = if checker { color_a } else { color_b };
                canvas.covered[idx] = true;
            }
        }
    }

    /// Routes a UV stamp to the UDIM tile containing `uv` (creating it),
    /// stamping at the tile-local fractional coordinate.
    pub fn stamp_uv(&mut self, uv: [f32; 2], stamp: &BrushStamp) {
        let tile = geometry::core::uv::udim_tile_of_uv([uv[0] as f64, uv[1] as f64]);
        let local = [uv[0] - uv[0].floor(), uv[1] - uv[1].floor()];
        let canvas = self.tile_add(tile);
        rasterize_uv_stamp(canvas, local, stamp);
    }

    pub fn tile(&self, tile: u32) -> Option<&PaintCanvas> {
        self.tiles.get(&tile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kmot_mat7_flood_gradient_bleed_tools() {
        // Canvas: left half white, right half black, vertical border at x=32.
        let mut c = PaintCanvas::blank(64, 32, [1.0, 1.0, 1.0], 0.5);
        for y in 0..32 {
            for x in 32..64 {
                c.albedo_linear[y * 64 + x] = [0.0, 0.0, 0.0];
            }
        }
        // Flood fill from left seed with tolerance 0.05 must stop at border.
        let n = flood_fill(&mut c, [0.1, 0.5], [1.0, 0.0, 0.0], 0.05);
        assert_eq!(n, 32 * 32, "flood must fill exactly the left half, got {n}");
        assert_eq!(c.albedo_linear[16 * 64 + 31], [1.0, 0.0, 0.0]);
        assert_eq!(c.albedo_linear[16 * 64 + 33], [0.0, 0.0, 0.0]);

        // Gradient: left edge = color_a, right edge = color_b.
        let mut g = PaintCanvas::blank(16, 4, [0.0; 3], 0.5);
        gradient_fill(&mut g, [0.0, 0.5], [1.0, 0.5], [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
        assert!(g.albedo_linear[0][0] < 0.1, "gradient left must be dark: {:?}", g.albedo_linear[0]);
        assert!(g.albedo_linear[15][0] > 0.9, "gradient right must be bright: {:?}", g.albedo_linear[15]);

        // Bleed: uncover a 3px gutter column, bleed must re-cover it.
        let mut b = PaintCanvas::blank(16, 16, [0.8, 0.2, 0.1], 0.5);
        for y in 0..16 {
            b.covered[y * 16 + 8] = false;
            b.covered[y * 16 + 9] = false;
        }
        let bled = bleed_seams(&mut b, 4);
        assert_eq!(bled, 32, "bleed must cover the 2px gutter (32 texels), got {bled}");
        assert!(b.covered.iter().all(|&v| v));
    }

    #[test]
    fn kmot_mat7_soften_sharpen_and_layer_stack() {
        // Stripe canvas: alternating columns; soften reduces contrast,
        // sharpen increases it.
        let make = || {
            let mut c = PaintCanvas::blank(32, 8, [0.0; 3], 0.5);
            for y in 0..8 {
                for x in 0..32 {
                    c.albedo_linear[y * 32 + x] = if x % 2 == 0 { [0.0; 3] } else { [1.0; 3] };
                }
            }
            c
        };
        let contrast = |c: &PaintCanvas, x: usize| {
            (c.albedo_linear[4 * 32 + x][0] - c.albedo_linear[4 * 32 + x + 1][0]).abs()
        };
        let mut soft = make();
        let before = contrast(&soft, 10);
        soften_uv_stamp(&mut soft, [0.5, 0.5], 0.2, 0.5, 1.0);
        let after_soft = contrast(&soft, 16);
        assert!(after_soft < before * 0.7, "soften must reduce stripe contrast ({before} -> {after_soft})");

        let mut sharp = make();
        sharpen_uv_stamp(&mut sharp, [0.5, 0.5], 0.2, 0.5, 1.0);
        let after_sharp = contrast(&sharp, 16);
        assert!(after_sharp >= before, "sharpen must not reduce contrast ({before} -> {after_sharp})");

        // Layer stack: base white, Multiply layer at 0.5 grey opacity 1
        // halves the albedo; hidden layer has no effect.
        let mut stack = PaintStack::new(8, 8);
        let mut layer_canvas = PaintCanvas::blank(8, 8, [0.5, 0.5, 0.5], 0.5);
        layer_canvas.covered = vec![true; 64];
        let mut layer = PaintLayer::new("mul", PaintSlot::Albedo, layer_canvas);
        layer.blend = BlendMode::Multiply;
        stack.layers.push(layer);
        let mut hidden = PaintLayer::new("hidden", PaintSlot::Albedo, PaintCanvas::blank(8, 8, [0.0; 3], 0.5));
        hidden.visible = false;
        stack.layers.push(hidden);
        let out = stack.composite([1.0, 1.0, 1.0]);
        assert!(
            (out.albedo_linear[0][0] - 0.5).abs() < 1e-6,
            "multiply 0.5 over white must give 0.5, got {:?}",
            out.albedo_linear[0]
        );

        // UDIM routing: u in [1,2) lands in tile 1002 at local u-1.
        let mut udim = UdimPaintSet::new(32, 32);
        let stamp = BrushStamp { color: [1.0, 0.0, 0.0], radius: 0.1, hardness: 1.0, opacity: 1.0, ..Default::default() };
        udim.stamp_uv([1.5, 0.5], &stamp);
        udim.stamp_uv([0.5, 0.5], &stamp);
        assert!(udim.tile(1002).is_some() && udim.tile(1001).is_some());
        let t1002 = udim.tile(1002).unwrap();
        let mid = t1002.albedo_linear[16 * 32 + 16];
        assert!(mid[0] > 0.8, "UDIM tile 1002 center must be painted red: {mid:?}");
    }

    #[test]
    fn kmot_mat7_project_image_decal() {
        use geometry::core::bvh::MeshBvh;
        use geometry::core::math::Vec3 as GVec3;
        use geometry::core::primitives::make_box;
        let mut mesh = make_box(2.0, 2.0, 2.0, 1);
        geometry::core::uv::unwrap_lscm(&mut mesh, 66.0, 0.001).unwrap();
        let bvh = MeshBvh::build(&mesh);
        let gbuf = geometry::core::uv_gbuffer::UvGBuffer::build(&mesh, None, 64, 64).unwrap();
        let mut canvas = PaintCanvas::blank(64, 64, [1.0, 1.0, 1.0], 0.5);
        // Solid red 4x4 decal image through a camera at +Z looking at origin.
        let image = vec![[1.0f32, 0.0, 0.0]; 16];
        let tf = ProjectImageTransform {
            eye: GVec3::new(0.0, 0.0, 6.0),
            right: GVec3::X,
            up: GVec3::Y,
            forward: GVec3::new(0.0, 0.0, -1.0),
            tan_half_fov_y: 0.67,
            aspect: 1.0,
            offset: [0.0, 0.0],
            scale: 1.0,
            rotation_rad: 0.0,
        };
        rasterize_3d_project_image(
            &mut canvas,
            &mesh,
            &bvh,
            &gbuf,
            GVec3::new(0.0, 0.0, 1.0),
            GVec3::new(0.0, 0.0, 1.0),
            0.6,
            0.5,
            1.0,
            &image,
            4,
            4,
            &tf,
        );
        let reddish = canvas
            .albedo_linear
            .iter()
            .filter(|c| c[0] > 0.7 && c[1] < 0.3)
            .count();
        assert!(reddish > 20, "projected decal must paint texels red, got {reddish}");
    }
}
