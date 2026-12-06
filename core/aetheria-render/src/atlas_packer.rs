//! Optional deterministic skyline atlas packing for RGBA images.

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UvRect {
    /// Normalized top-left origin.
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AtlasImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// One rectangle per input image, in input order.
    pub rects: Vec<UvRect>,
}

#[derive(Debug, Clone, Copy)]
struct Skyline { x: u32, y: u32, width: u32 }

/// Packs images in input order, adding transparent padding around each image.
pub struct AtlasPacker {
    pub max_size: u32,
    pub padding: u32,
}

impl AtlasPacker {
    /// Input tuples are `(width, height, tightly-packed RGBA bytes)`.
    pub fn pack(&self, images: &[(u32, u32, Vec<u8>)]) -> Result<AtlasImage, String> {
        if images.is_empty() || self.max_size == 0 {
            return Err("Atlas requires images and nonzero maximum size".into());
        }
        let pad = self.padding.checked_mul(2).ok_or("Atlas padding too large")?;
        let mut skyline = vec![Skyline { x: 0, y: 0, width: self.max_size }];
        let mut placed = Vec::with_capacity(images.len());
        let (mut used_w, mut used_h) = (0, 0);

        for (w, h, pixels) in images {
            let expected = (*w as usize).checked_mul(*h as usize).and_then(|n| n.checked_mul(4));
            if *w == 0 || *h == 0 || expected != Some(pixels.len()) {
                return Err("Invalid RGBA image dimensions/data".into());
            }
            let pw = w.checked_add(pad).ok_or("Atlas image too large")?;
            let ph = h.checked_add(pad).ok_or("Atlas image too large")?;
            if pw > self.max_size || ph > self.max_size {
                return Err("Atlas maximum size cannot fit all images".into());
            }

            let mut best: Option<(usize, u32, u32)> = None;
            for i in 0..skyline.len() {
                let x = skyline[i].x;
                if x + pw > self.max_size { continue; }
                let (mut width_left, mut y, mut j) = (pw, skyline[i].y, i);
                while width_left > 0 && j < skyline.len() {
                    y = y.max(skyline[j].y);
                    if y + ph > self.max_size { break; }
                    width_left = width_left.saturating_sub(skyline[j].width);
                    j += 1;
                }
                if width_left == 0 && best.map_or(true, |(_, by, bx)| (y, x) < (by, bx)) {
                    best = Some((i, y, x));
                }
            }
            let (idx, y, x) = best.ok_or("Atlas maximum size cannot fit all images")?;
            skyline.insert(idx, Skyline { x, y: y + ph, width: pw });
            let i = idx + 1;
            while i < skyline.len() {
                if skyline[i].x >= x + pw { break; }
                let overlap = x + pw - skyline[i].x;
                if overlap >= skyline[i].width { skyline.remove(i); }
                else {
                    skyline[i].x += overlap;
                    skyline[i].width -= overlap;
                    break;
                }
            }
            let mut i = 0;
            while i + 1 < skyline.len() {
                if skyline[i].y == skyline[i + 1].y {
                    skyline[i].width += skyline[i + 1].width;
                    skyline.remove(i + 1);
                } else { i += 1; }
            }
            used_w = used_w.max(x + pw);
            used_h = used_h.max(y + ph);
            placed.push((x + self.padding, y + self.padding));
        }

        let byte_len = (used_w as usize).checked_mul(used_h as usize).and_then(|n| n.checked_mul(4))
            .ok_or("Atlas dimensions overflow")?;
        let mut rgba = vec![0; byte_len];
        let mut rects = Vec::with_capacity(images.len());
        for ((w, h, pixels), (x, y)) in images.iter().zip(placed) {
            for row in 0..*h as usize {
                let bytes = *w as usize * 4;
                let src = row * bytes;
                let dst = ((y as usize + row) * used_w as usize + x as usize) * 4;
                rgba[dst..dst + bytes].copy_from_slice(&pixels[src..src + bytes]);
            }
            rects.push(UvRect {
                x: x as f32 / used_w as f32,
                y: y as f32 / used_h as f32,
                width: *w as f32 / used_w as f32,
                height: *h as f32 / used_h as f32,
            });
        }
        Ok(AtlasImage { width: used_w, height: used_h, rgba, rects })
    }

    /// Packs images and dilates opaque UV island borders into transparent gutter pixels
    /// (`dilate_rgba_gutters`) so bilinear / mipmap filtering never bleeds dark transparent seams.
    pub fn pack_with_bleed(&self, images: &[(u32, u32, Vec<u8>)]) -> Result<AtlasImage, String> {
        let mut atlas = self.pack(images)?;
        if self.padding > 0 {
            dilate_rgba_gutters(&mut atlas.rgba, atlas.width, atlas.height, self.padding);
        }
        Ok(atlas)
    }
}

/// Iterative 8-neighbor UV gutter dilation / edge bleeding for RGBA8 atlases.
///
/// Copies nearest valid opaque RGB colors outward across transparent gutter pixels (`alpha == 0`)
/// for `radius` passes, preventing bilinear/mipmap dark seam artifacts around unwrapped UV islands
/// (adapted from `wrong-nebula/potemkin3D` `atlas.ts:DILATE_FRAG` / `ao.ts:finishAo`, Apache-2.0).
pub fn dilate_rgba_gutters(rgba: &mut [u8], width: u32, height: u32, radius: u32) {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || radius == 0 || rgba.len() < w * h * 4 {
        return;
    }
    let mut filled: Vec<bool> = (0..w * h).map(|i| rgba[i * 4 + 3] > 0).collect();
    for _ in 0..radius.min(32) {
        let prev_rgba = rgba.to_vec();
        let prev_filled = filled.clone();
        let mut changed = false;
        for y in 0..h {
            for x in 0..w {
                let idx = y * w + x;
                if prev_filled[idx] {
                    continue;
                }
                let mut sum_r = 0u32;
                let mut sum_g = 0u32;
                let mut sum_b = 0u32;
                let mut cnt = 0u32;
                for dy in -1isize..=1 {
                    for dx in -1isize..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let nx = x as isize + dx;
                        let ny = y as isize + dy;
                        if nx < 0 || ny < 0 || nx >= w as isize || ny >= h as isize {
                            continue;
                        }
                        let nidx = ny as usize * w + nx as usize;
                        if prev_filled[nidx] {
                            let off = nidx * 4;
                            sum_r += prev_rgba[off] as u32;
                            sum_g += prev_rgba[off + 1] as u32;
                            sum_b += prev_rgba[off + 2] as u32;
                            cnt += 1;
                        }
                    }
                }
                if cnt > 0 {
                    let off = idx * 4;
                    rgba[off] = (sum_r / cnt) as u8;
                    rgba[off + 1] = (sum_g / cnt) as u8;
                    rgba[off + 2] = (sum_b / cnt) as u8;
                    // Keep alpha = 0 for transparent padding semantics while bleeding valid RGB color.
                    filled[idx] = true;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_rgba_with_non_overlapping_uvs_and_transparent_padding() {
        let images = vec![
            (3, 2, vec![11; 24]),
            (2, 4, vec![22; 32]),
            (2, 2, vec![33; 16]),
        ];
        let atlas = AtlasPacker { max_size: 16, padding: 1 }.pack(&images).unwrap();
        assert_eq!(atlas.rects.len(), images.len());
        assert_eq!(atlas.rgba.len(), atlas.width as usize * atlas.height as usize * 4);
        for (i, a) in atlas.rects.iter().enumerate() {
            for b in &atlas.rects[i + 1..] {
                assert!(a.x + a.width <= b.x || b.x + b.width <= a.x
                    || a.y + a.height <= b.y || b.y + b.height <= a.y);
            }
        }
        for (i, (w, h, _)) in images.iter().enumerate() {
            assert!((atlas.rects[i].width * atlas.width as f32 - *w as f32).abs() < 0.001);
            assert!((atlas.rects[i].height * atlas.height as f32 - *h as f32).abs() < 0.001);
        }
    }

    #[test]
    fn rejects_invalid_input_and_oversized_images() {
        assert!(AtlasPacker { max_size: 8, padding: 0 }.pack(&[(1, 1, vec![])]).is_err());
        assert!(AtlasPacker { max_size: 8, padding: 1 }.pack(&[(8, 8, vec![0; 256])]).is_err());
    }

    #[test]
    fn pack_with_bleed_dilates_rgb_into_transparent_gutters() {
        let red_2x2 = vec![
            220, 40, 30, 255, 220, 40, 30, 255,
            220, 40, 30, 255, 220, 40, 30, 255,
        ];
        let atlas = AtlasPacker { max_size: 8, padding: 1 }
            .pack_with_bleed(&[(2, 2, red_2x2)])
            .unwrap();
        // Corner (0, 0) is a gutter pixel touching the 2x2 opaque tile at (1, 1): RGB bled, alpha 0
        assert_eq!(&atlas.rgba[0..4], &[220, 40, 30, 0]);
    }
}
