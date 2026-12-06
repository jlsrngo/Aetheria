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
}
