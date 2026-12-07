//! Deterministic CPU image buffers, PNG encoding, UV gutter bleed dilation (Potemkin3D MIT),
//! 2D procedural noise (FBM & Worley), and anti-aliased SDF pixel compositing utilities.

use image::{ImageBuffer, ImageFormat, Rgba};
use std::io::Cursor;

/// Pure-CPU RGBA8 texture buffer (`width * height * 4` bytes, row-major top-to-bottom).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextureRgba {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Pure-CPU single-channel 8-bit grayscale mask/SDF buffer (`width * height` bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextureGray {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl TextureRgba {
    pub fn filled(width: u32, height: u32, rgba: [u8; 4]) -> Self {
        let mut pixels = Vec::with_capacity((width as usize) * (height as usize) * 4);
        for _ in 0..(width as usize * height as usize) {
            pixels.extend_from_slice(&rgba);
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    #[inline]
    pub fn get(&self, x: u32, y: u32) -> [f32; 4] {
        if x >= self.width || y >= self.height {
            return [0.0; 4];
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        [
            self.pixels[idx] as f32 / 255.0,
            self.pixels[idx + 1] as f32 / 255.0,
            self.pixels[idx + 2] as f32 / 255.0,
            self.pixels[idx + 3] as f32 / 255.0,
        ]
    }

    #[inline]
    pub fn set(&mut self, x: u32, y: u32, rgba: [f32; 4]) {
        if x >= self.width || y >= self.height {
            return;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        self.pixels[idx] = clamp_u8(rgba[0]);
        self.pixels[idx + 1] = clamp_u8(rgba[1]);
        self.pixels[idx + 2] = clamp_u8(rgba[2]);
        self.pixels[idx + 3] = clamp_u8(rgba[3]);
    }

    /// Porter-Duff source-over alpha blend at pixel `(x, y)` in sRGB space.
    #[inline]
    pub fn blend_over(&mut self, x: u32, y: u32, src_rgb: [f32; 3], alpha: f32) {
        if x >= self.width || y >= self.height || alpha <= 1e-4 {
            return;
        }
        let a = alpha.clamp(0.0, 1.0);
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        let dr = self.pixels[idx] as f32 / 255.0;
        let dg = self.pixels[idx + 1] as f32 / 255.0;
        let db = self.pixels[idx + 2] as f32 / 255.0;
        let da = self.pixels[idx + 3] as f32 / 255.0;
        let out_a = a + da * (1.0 - a);
        if out_a <= 1e-5 {
            return;
        }
        let inv_a = 1.0 / out_a;
        let r = (src_rgb[0] * a + dr * da * (1.0 - a)) * inv_a;
        let g = (src_rgb[1] * a + dg * da * (1.0 - a)) * inv_a;
        let b = (src_rgb[2] * a + db * da * (1.0 - a)) * inv_a;
        self.pixels[idx] = clamp_u8(r);
        self.pixels[idx + 1] = clamp_u8(g);
        self.pixels[idx + 2] = clamp_u8(b);
        self.pixels[idx + 3] = clamp_u8(out_a);
    }

    /// Encodes this RGBA buffer deterministically into PNG bytes (WASM-safe).
    pub fn encode_png(&self) -> Result<Vec<u8>, String> {
        let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
            ImageBuffer::from_raw(self.width, self.height, self.pixels.clone())
                .ok_or_else(|| "TextureRgba::encode_png: invalid buffer size".to_string())?;
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, ImageFormat::Png)
            .map_err(|e| format!("TextureRgba::encode_png: {e}"))?;
        Ok(out.into_inner())
    }
}

impl TextureGray {
    pub fn filled(width: u32, height: u32, val: u8) -> Self {
        Self {
            width,
            height,
            pixels: vec![val; (width as usize) * (height as usize)],
        }
    }

    #[inline]
    pub fn get(&self, x: u32, y: u32) -> f32 {
        let idx = (y as usize) * (self.width as usize) + (x as usize);
        self.pixels.get(idx).copied().unwrap_or(0) as f32 / 255.0
    }

    #[inline]
    pub fn set(&mut self, x: u32, y: u32, val: f32) {
        if x >= self.width || y >= self.height {
            return;
        }
        let idx = (y as usize) * (self.width as usize) + (x as usize);
        self.pixels[idx] = clamp_u8(val);
    }

    /// Expands this grayscale mask into an opaque RGBA texture (`[v, v, v, 255]`).
    pub fn to_rgba(&self) -> TextureRgba {
        let mut pixels = Vec::with_capacity(self.pixels.len() * 4);
        for &v in &self.pixels {
            pixels.extend_from_slice(&[v, v, v, 255]);
        }
        TextureRgba {
            width: self.width,
            height: self.height,
            pixels,
        }
    }

    /// Encodes this 8-bit grayscale buffer deterministically into PNG bytes (WASM-safe).
    pub fn encode_png(&self) -> Result<Vec<u8>, String> {
        let img: ImageBuffer<image::Luma<u8>, Vec<u8>> =
            ImageBuffer::from_raw(self.width, self.height, self.pixels.clone())
                .ok_or_else(|| "TextureGray::encode_png: invalid buffer size".to_string())?;
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, ImageFormat::Png)
            .map_err(|e| format!("TextureGray::encode_png: {e}"))?;
        Ok(out.into_inner())
    }
}

#[inline]
pub fn clamp_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[inline]
pub fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
pub fn lerp_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[inline]
pub fn hash2_u32(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32)
        .wrapping_mul(374_761_393)
        .wrapping_add((y as u32).wrapping_mul(668_265_263))
        .wrapping_add(seed.wrapping_mul(1_442_695_041));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0xFFFF) as f32 / 65535.0
}

/// Deterministic smooth value noise in `[0, 1]`.
pub fn value_noise_2d(x: f32, y: f32, seed: u32) -> f32 {
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let fx = x - ix as f32;
    let fy = y - iy as f32;
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);
    let a = hash2_u32(ix, iy, seed);
    let b = hash2_u32(ix + 1, iy, seed);
    let c = hash2_u32(ix, iy + 1, seed);
    let d = hash2_u32(ix + 1, iy + 1, seed);
    lerp(lerp(a, b, ux), lerp(c, d, ux), uy)
}

/// Deterministic 2D Fractal Brownian Motion in `[0, 1]`.
pub fn fbm_2d(x: f32, y: f32, octaves: u32, seed: u32) -> f32 {
    let mut freq = 1.0f32;
    let mut amp = 0.5f32;
    let mut acc = 0.0f32;
    let mut norm = 0.0f32;
    for o in 0..octaves.clamp(1, 6) {
        acc += value_noise_2d(x * freq, y * freq, seed.wrapping_add(o * 97)) * amp;
        norm += amp;
        freq *= 2.03;
        amp *= 0.5;
    }
    if norm > 1e-6 {
        acc / norm
    } else {
        0.5
    }
}

/// Deterministic 2D Worley/Voronoi cellular distance `(F1, F2 - F1)`.
pub fn worley_2d(x: f32, y: f32, seed: u32) -> (f32, f32) {
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let mut f1 = f32::INFINITY;
    let mut f2 = f32::INFINITY;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let cx = ix + dx;
            let cy = iy + dy;
            let jx = hash2_u32(cx, cy, seed);
            let jy = hash2_u32(cx, cy, seed.wrapping_add(7919));
            let px = cx as f32 + jx - x;
            let py = cy as f32 + jy - y;
            let d2 = px * px + py * py;
            if d2 < f1 {
                f2 = f1;
                f1 = d2;
            } else if d2 < f2 {
                f2 = d2;
            }
        }
    }
    let d1 = f1.sqrt();
    let d2 = f2.sqrt();
    (d1, (d2 - d1).max(0.0))
}

/// Signed distance from point `(px, py)` to line segment `(ax, ay) -> (bx, by)`.
#[inline]
pub fn sd_segment_2d(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let h = ((pax * bax + pay * bay) / (bax * bax + bay * bay).max(1e-8)).clamp(0.0, 1.0);
    (pax - bax * h).hypot(pay - bay * h)
}

/// For every texel, stores the source index of the nearest covered texel (`NONE` if unreachable).
///
/// Computed in `O(W * H)` via 8-connected multi-source BFS (adapted from TextureCraft
/// `crates/texel/src/dilate.rs`, MIT OR Apache-2.0) and reused across all maps of a UV layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DilationMap {
    pub width: u32,
    pub height: u32,
    pub src: Vec<u32>,
}

impl DilationMap {
    /// Sentinel indicating no covered source texel reached this pixel.
    pub const NONE: u32 = u32::MAX;

    /// Builds a dilation map using at most `max_dist` 8-connected Chebyshev steps (`None` = unlimited).
    pub fn new(covered: &[bool], width: u32, height: u32, max_dist: Option<u32>) -> Self {
        Self::in_rectangular_blocks(covered, width, height, max_dist, (0, 0))
    }

    /// Square-block-restricted dilation map (prevents bleeding across UDIM tiles).
    pub fn in_blocks(
        covered: &[bool],
        width: u32,
        height: u32,
        max_dist: Option<u32>,
        block: u32,
    ) -> Self {
        Self::in_rectangular_blocks(covered, width, height, max_dist, (block, block))
    }

    /// Rectangular-block-restricted dilation map (`block == (0, 0)` treats the whole image as one block).
    pub fn in_rectangular_blocks(
        covered: &[bool],
        width: u32,
        height: u32,
        max_dist: Option<u32>,
        block: (u32, u32),
    ) -> Self {
        let w = width as usize;
        let h = height as usize;
        let n = w.saturating_mul(h);
        let mut src = vec![Self::NONE; n];
        if w == 0 || h == 0 {
            return Self { width, height, src };
        }
        let block_size = (
            if block.0 == 0 { u32::MAX } else { block.0 },
            if block.1 == 0 { u32::MAX } else { block.1 },
        );
        let limit = max_dist.unwrap_or(u32::MAX);
        if limit == 0 {
            for (i, (slot, &present)) in src.iter_mut().zip(covered.iter()).enumerate() {
                if present {
                    *slot = i as u32;
                }
            }
            return Self { width, height, src };
        }

        let is_covered = |i: usize| covered.get(i).copied().unwrap_or(false);
        let mut frontier = Vec::new();
        for (y, row) in src.chunks_mut(w).enumerate() {
            let center = y * w;
            let above = if y % (block_size.1 as usize) == 0 {
                center
            } else {
                center - w
            };
            let below = if y + 1 == h || (y + 1) % (block_size.1 as usize) == 0 {
                center
            } else {
                center + w
            };
            let full_col = |x: usize| {
                is_covered(center + x) && is_covered(above + x) && is_covered(below + x)
            };

            for (block_x, slots) in row.chunks_mut(block_size.0 as usize).enumerate() {
                let start = block_x * (block_size.0 as usize);
                let cols = slots.len();
                let mut left = true;
                let mut middle = full_col(start);
                for (offset, slot) in slots.iter_mut().enumerate() {
                    let x = start + offset;
                    let right = offset + 1 == cols || full_col(x + 1);
                    let idx = center + x;
                    if is_covered(idx) {
                        *slot = idx as u32;
                        if !(left && middle && right) {
                            frontier.push(idx as u32);
                        }
                    }
                    left = middle;
                    middle = right;
                }
            }
        }

        let mut dist = 0u32;
        while dist < limit && !frontier.is_empty() {
            let mut next = Vec::new();
            for &i in &frontier {
                let from = src[i as usize];
                let x = (i as usize % w) as u32;
                let y = (i as usize / w) as u32;
                let l = x > 0 && x % block_size.0 != 0;
                let r = x + 1 < width && (x + 1) % block_size.0 != 0;
                let u = y > 0 && y % block_size.1 != 0;
                let d = y + 1 < height && (y + 1) % block_size.1 != 0;
                let iu = i as usize;
                let cand = [
                    (l, iu.wrapping_sub(1)),
                    (r, iu + 1),
                    (u, iu.wrapping_sub(w)),
                    (d, iu + w),
                    (l && u, iu.wrapping_sub(w + 1)),
                    (r && u, iu.wrapping_sub(w).wrapping_add(1)),
                    (l && d, (iu + w).wrapping_sub(1)),
                    (r && d, iu + w + 1),
                ];
                for (ok, j) in cand {
                    if ok && src[j] == Self::NONE {
                        src[j] = from;
                        next.push(j as u32);
                    }
                }
            }
            frontier = next;
            dist += 1;
        }
        Self { width, height, src }
    }

    /// Copies all `comps` components from the nearest covered source texel into uncovered texels.
    pub fn apply<T: Copy>(&self, data: &mut [T], comps: usize) {
        for (i, &s) in self.src.iter().enumerate() {
            let s = s as usize;
            if s == i || s == Self::NONE as usize {
                continue;
            }
            for c in 0..comps {
                if let Some(&v) = data.get(s * comps + c) {
                    if let Some(dst) = data.get_mut(i * comps + c) {
                        *dst = v;
                    }
                }
            }
        }
    }

    /// Copies only RGB channels (`[0..3]`) from the source texel into RGBA8 data, leaving alpha untouched.
    pub fn apply_rgba_rgb_only(&self, rgba: &mut [u8]) {
        for (i, &s) in self.src.iter().enumerate() {
            let s = s as usize;
            if s == i || s == Self::NONE as usize {
                continue;
            }
            if s * 4 + 2 < rgba.len() && i * 4 + 2 < rgba.len() {
                rgba[i * 4] = rgba[s * 4];
                rgba[i * 4 + 1] = rgba[s * 4 + 1];
                rgba[i * 4 + 2] = rgba[s * 4 + 2];
            }
        }
    }

    /// Returns the source texel `(sx, sy)` of `(x, y)` if covered or dilated.
    pub fn source(&self, x: u32, y: u32) -> Option<(u32, u32)> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let s = *self.src.get((y * self.width + x) as usize)?;
        (s != Self::NONE).then(|| (s % self.width, s / self.width))
    }

    /// Returns `true` if flat texel `idx` is valid (covered or filled by BFS dilation).
    #[inline]
    pub fn is_filled(&self, idx: usize) -> bool {
        self.src.get(idx).copied().is_some_and(|s| s != Self::NONE)
    }
}

/// Dilates RGB colors outward into transparent gutter pixels (`alpha == 0`) by `iterations`
/// 8-connected BFS steps (`O(W * H)`) to prevent UV mipmap seams.
pub fn dilate_rgba_gutters(tex: &mut TextureRgba, iterations: u32) {
    let w = tex.width as usize;
    let h = tex.height as usize;
    if w == 0 || h == 0 || iterations == 0 {
        return;
    }
    let covered: Vec<bool> = (0..(w * h)).map(|i| tex.pixels[i * 4 + 3] > 0).collect();
    let dmap = DilationMap::new(&covered, tex.width, tex.height, Some(iterations));
    dmap.apply_rgba_rgb_only(&mut tex.pixels);
}

/// Dilates single-channel grayscale values outward from `covered` texels by `iterations` BFS steps.
pub fn dilate_gray_gutters(tex: &mut TextureGray, covered: &[bool], iterations: u32) {
    if tex.width == 0 || tex.height == 0 || iterations == 0 {
        return;
    }
    let dmap = DilationMap::new(covered, tex.width, tex.height, Some(iterations));
    dmap.apply(&mut tex.pixels, 1);
}

fn fill_pull_push(
    values: &mut [f32],
    valid: &[bool],
    width: usize,
    height: usize,
    components: usize,
) {
    if width <= 1 && height <= 1 {
        return;
    }
    let small_width = width.div_ceil(2);
    let small_height = height.div_ceil(2);
    let mut small = vec![0.0f32; small_width * small_height * components];
    let mut small_valid = vec![false; small_width * small_height];
    for (index, covered) in small_valid.iter_mut().enumerate() {
        let x = (index % small_width) * 2;
        let y = (index / small_width) * 2;
        let mut count = 0usize;
        for child_y in y..(y + 2).min(height) {
            for child_x in x..(x + 2).min(width) {
                let child = child_y * width + child_x;
                if valid.get(child) != Some(&true) {
                    continue;
                }
                count += 1;
                for c in 0..components {
                    small[index * components + c] += values[child * components + c];
                }
            }
        }
        *covered = count > 0;
        if count > 0 {
            let inv = 1.0 / count as f32;
            for c in 0..components {
                small[index * components + c] *= inv;
            }
        }
    }
    fill_pull_push(&mut small, &small_valid, small_width, small_height, components);
    for (index, &covered) in valid.iter().enumerate() {
        if covered {
            continue;
        }
        let x = (index % width) as f32 * 0.5 - 0.25;
        let y = (index / width) as f32 * 0.5 - 0.25;
        let fx = x - x.floor();
        let fy = y - y.floor();
        let sample = |ox: i32, oy: i32, c: usize| -> f32 {
            let sx = (x.floor() as i32 + ox).clamp(0, small_width as i32 - 1) as usize;
            let sy = (y.floor() as i32 + oy).clamp(0, small_height as i32 - 1) as usize;
            small[(sy * small_width + sx) * components + c]
        };
        for c in 0..components {
            let top = sample(0, 0, c) * (1.0 - fx) + sample(1, 0, c) * fx;
            let bot = sample(0, 1, c) * (1.0 - fx) + sample(1, 1, c) * fx;
            values[index * components + c] = top * (1.0 - fy) + bot * fy;
        }
    }
}

/// Multi-resolution hierarchical pull-push diffusion (TextureCraft `diffusion.rs`): smoothly fills
/// every `!covered` texel across an arbitrary float buffer without hard Voronoi seams.
pub fn diffuse_f32_pull_push(
    pixels: &mut [f32],
    components: usize,
    width: usize,
    height: usize,
    covered: &[bool],
) {
    if width == 0 || height == 0 || components == 0 || covered.len() < width * height {
        return;
    }
    if !covered[..width * height].iter().any(|&c| c) {
        return;
    }
    if pixels.len() < width * height * components {
        return;
    }
    fill_pull_push(
        &mut pixels[..width * height * components],
        &covered[..width * height],
        width,
        height,
        components,
    );
}

/// Applies hierarchical pull-push diffusion across the RGB channels of `tex` outside `covered`.
pub fn diffuse_rgba_pull_push(tex: &mut TextureRgba, covered: &[bool]) {
    let w = tex.width as usize;
    let h = tex.height as usize;
    if w == 0 || h == 0 || covered.len() < w * h {
        return;
    }
    let mut fbuf = vec![0.0f32; w * h * 3];
    for i in 0..(w * h) {
        fbuf[i * 3] = tex.pixels[i * 4] as f32 / 255.0;
        fbuf[i * 3 + 1] = tex.pixels[i * 4 + 1] as f32 / 255.0;
        fbuf[i * 3 + 2] = tex.pixels[i * 4 + 2] as f32 / 255.0;
    }
    diffuse_f32_pull_push(&mut fbuf, 3, w, h, covered);
    for i in 0..(w * h) {
        if !covered[i] {
            tex.pixels[i * 4] = clamp_u8(fbuf[i * 3]);
            tex.pixels[i * 4 + 1] = clamp_u8(fbuf[i * 3 + 1]);
            tex.pixels[i * 4 + 2] = clamp_u8(fbuf[i * 3 + 2]);
        }
    }
}
