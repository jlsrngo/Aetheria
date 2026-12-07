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

/// Dilates RGB colors outward into transparent gutter pixels (`alpha == 0`) by `iterations`
/// 8-connected passes (Potemkin3D MIT gutter bleed algorithm) to prevent UV mipmap seams.
pub fn dilate_rgba_gutters(tex: &mut TextureRgba, iterations: u32) {
    let w = tex.width as usize;
    let h = tex.height as usize;
    if w == 0 || h == 0 || iterations == 0 {
        return;
    }
    let mut occupied: Vec<bool> = (0..(w * h)).map(|i| tex.pixels[i * 4 + 3] > 0).collect();
    let mut next_pixels = tex.pixels.clone();
    let mut next_occ = occupied.clone();

    for _ in 0..iterations {
        let mut changed = false;
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if occupied[i] {
                    continue;
                }
                let mut sum = [0u32; 3];
                let mut cnt = 0u32;
                for dy in -1i32..=1 {
                    let ny = y as i32 + dy;
                    if ny < 0 || ny >= h as i32 {
                        continue;
                    }
                    for dx in -1i32..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let nx = x as i32 + dx;
                        if nx < 0 || nx >= w as i32 {
                            continue;
                        }
                        let ni = ny as usize * w + nx as usize;
                        if occupied[ni] {
                            sum[0] += tex.pixels[ni * 4] as u32;
                            sum[1] += tex.pixels[ni * 4 + 1] as u32;
                            sum[2] += tex.pixels[ni * 4 + 2] as u32;
                            cnt += 1;
                        }
                    }
                }
                if let (Some(r), Some(g), Some(b)) = (
                    sum[0].checked_div(cnt),
                    sum[1].checked_div(cnt),
                    sum[2].checked_div(cnt),
                ) {
                    next_pixels[i * 4] = r as u8;
                    next_pixels[i * 4 + 1] = g as u8;
                    next_pixels[i * 4 + 2] = b as u8;
                    next_occ[i] = true;
                    changed = true;
                }
            }
        }
        tex.pixels.copy_from_slice(&next_pixels);
        occupied.copy_from_slice(&next_occ);
        if !changed {
            break;
        }
    }
}
