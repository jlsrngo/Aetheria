//! Software framebuffer (rasterization, Gouraud/blend triangles, labels) + render pool.
use std::cell::RefCell;

thread_local! {
    pub(crate) static RENDER_POOL: RefCell<Framebuffer> = const {
        RefCell::new(Framebuffer {
            w: 0,
            h: 0,
            rgb: Vec::new(),
            zbuf: Vec::new(),
        })
    };
}

pub(crate) struct Framebuffer {
    pub(crate) w: usize,
    pub(crate) h: usize,
    pub(crate) rgb: Vec<u8>,
    pub(crate) zbuf: Vec<f32>,
}

impl Framebuffer {
    pub(crate) fn reset(&mut self, w: usize, h: usize) {
        self.w = w;
        self.h = h;
        let rgb_len = w * h * 3;
        if self.rgb.len() != rgb_len {
            self.rgb.resize(rgb_len, 0);
        }
        let inv_h = 1.0f32 / (h.max(1) as f32);
        // Subtle studio vertical gradient — fill 8 pixels (24 bytes) at a time for SIMD stores
        for (y, row) in self.rgb.chunks_exact_mut(w * 3).enumerate() {
            let t = y as f32 * inv_h;
            let r = (246.0 - 12.0 * t) as u8;
            let g = (248.0 - 11.0 * t) as u8;
            let b = (252.0 - 8.0 * t) as u8;
            let pat = [
                r, g, b, r, g, b, r, g, b, r, g, b, r, g, b, r, g, b, r, g, b, r, g, b,
            ];
            let mut chunks = row.chunks_exact_mut(24);
            for dst in &mut chunks {
                dst.copy_from_slice(&pat);
            }
            for dst in chunks.into_remainder().chunks_exact_mut(3) {
                dst[0] = r;
                dst[1] = g;
                dst[2] = b;
            }
        }
        let z_len = w * h;
        if self.zbuf.len() != z_len {
            self.zbuf.resize(z_len, 2.0);
        }
        // Valid projected depth is strictly in [0.0, 1.0]; 2.0 is finite sentinel for fast branchless SSAO.
        self.zbuf.fill(2.0);
    }

    #[inline]
    pub(crate) fn set_px(&mut self, x: i32, y: i32, r: u8, g: u8, b: u8) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return;
        }
        let idx = (y as usize * self.w + x as usize) * 3;
        self.rgb[idx] = r;
        self.rgb[idx + 1] = g;
        self.rgb[idx + 2] = b;
    }

    pub(crate) fn raster_tri(
        &mut self,
        p0: [f32; 3],
        p1: [f32; 3],
        p2: [f32; 3],
        color: [u8; 3],
        vp: (i32, i32, i32, i32), // (x0, y0, x1, y1)
    ) {
        let area = (p1[0] - p0[0]) * (p2[1] - p0[1]) - (p2[0] - p0[0]) * (p1[1] - p0[1]);
        let abs_area = area.abs();
        if abs_area < 1e-4 {
            return;
        }

        let min_x = p0[0].min(p1[0]).min(p2[0]).floor() as i32;
        let max_x = p0[0].max(p1[0]).max(p2[0]).ceil() as i32;
        let min_y = p0[1].min(p1[1]).min(p2[1]).floor() as i32;
        let max_y = p0[1].max(p1[1]).max(p2[1]).ceil() as i32;

        let x0 = min_x.max(vp.0);
        let x1 = max_x.min(vp.2 - 1);
        let y0 = min_y.max(vp.1);
        let y1 = max_y.min(vp.3 - 1);
        if x0 > x1 || y0 > y1 {
            return;
        }

        let sign = area.signum();
        let inv_area_s = 1.0 / abs_area;

        // Precompute exact partial derivatives of w0, w1, w2 wrt px and py (Pineda half-space rasterizer)
        // w0(px,py) = ((p1.x - px)*(p2.y - py) - (p2.x - px)*(p1.y - py)) * sign
        //   dw0/dpx = (p1.y - p2.y) * sign,  dw0/dpy = (p2.x - p1.x) * sign
        let e0_dx = (p1[1] - p2[1]) * sign;
        let e0_dy = (p2[0] - p1[0]) * sign;
        let e1_dx = (p2[1] - p0[1]) * sign;
        let e1_dy = (p0[0] - p2[0]) * sign;
        let e2_dx = (p0[1] - p1[1]) * sign;
        let e2_dy = (p1[0] - p0[0]) * sign;

        let z0_s = p0[2];
        let dz_dw1 = (p1[2] - p0[2]) * inv_area_s;
        let dz_dw2 = (p2[2] - p0[2]) * inv_area_s;
        let dz_dx = e1_dx * dz_dw1 + e2_dx * dz_dw2;
        let dz_dy = e1_dy * dz_dw1 + e2_dy * dz_dw2;

        let px0 = x0 as f32 + 0.5;
        let py0 = y0 as f32 + 0.5;
        let mut w0_row = ((p1[0] - px0) * (p2[1] - py0) - (p2[0] - px0) * (p1[1] - py0)) * sign;
        let mut w1_row = ((p2[0] - px0) * (p0[1] - py0) - (p0[0] - px0) * (p2[1] - py0)) * sign;
        let mut w2_row = ((p0[0] - px0) * (p1[1] - py0) - (p1[0] - px0) * (p0[1] - py0)) * sign;
        let mut z_row = z0_s + w1_row * dz_dw1 + w2_row * dz_dw2;

        let c0 = color[0];
        let c1 = color[1];
        let c2 = color[2];
        let x0u = x0 as usize;
        let x1u = x1 as usize;
        for y in y0..=y1 {
            let row = y as usize * self.w;
            let z_slice = &mut self.zbuf[row + x0u..=row + x1u];
            let rgb_slice = &mut self.rgb[(row + x0u) * 3..(row + x1u + 1) * 3];
            let mut w0 = w0_row;
            let mut w1 = w1_row;
            let mut w2 = w2_row;
            let mut z = z_row;
            let mut entered = false;
            for (dx, zslot) in z_slice.iter_mut().enumerate() {
                if w0 >= -1e-4 && w1 >= -1e-4 && w2 >= -1e-4 {
                    entered = true;
                    if z < *zslot {
                        *zslot = z;
                        let ci = dx * 3;
                        rgb_slice[ci] = c0;
                        rgb_slice[ci + 1] = c1;
                        rgb_slice[ci + 2] = c2;
                    }
                } else if entered {
                    // Triangle is convex: once we exit on this scanline we cannot re-enter!
                    break;
                }
                w0 += e0_dx;
                w1 += e1_dx;
                w2 += e2_dx;
                z += dz_dx;
            }
            w0_row += e0_dy;
            w1_row += e1_dy;
            w2_row += e2_dy;
            z_row += dz_dy;
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "hot software triangle rasterizer taking per-vertex positions, colors, and viewport"
    )]
    pub(crate) fn raster_tri_gouraud(
        &mut self,
        p0: [f32; 3],
        p1: [f32; 3],
        p2: [f32; 3],
        c0: [f32; 3],
        c1: [f32; 3],
        c2: [f32; 3],
        vp: (i32, i32, i32, i32),
    ) {
        let area = (p1[0] - p0[0]) * (p2[1] - p0[1]) - (p2[0] - p0[0]) * (p1[1] - p0[1]);
        let abs_area = area.abs();
        if abs_area < 1e-4 {
            return;
        }

        let min_x = p0[0].min(p1[0]).min(p2[0]).floor() as i32;
        let max_x = p0[0].max(p1[0]).max(p2[0]).ceil() as i32;
        let min_y = p0[1].min(p1[1]).min(p2[1]).floor() as i32;
        let max_y = p0[1].max(p1[1]).max(p2[1]).ceil() as i32;

        let x0 = min_x.max(vp.0);
        let x1 = max_x.min(vp.2 - 1);
        let y0 = min_y.max(vp.1);
        let y1 = max_y.min(vp.3 - 1);
        if x0 > x1 || y0 > y1 {
            return;
        }

        let sign = area.signum();
        let inv_area_s = 1.0 / abs_area;

        let e0_dx = (p1[1] - p2[1]) * sign;
        let e0_dy = (p2[0] - p1[0]) * sign;
        let e1_dx = (p2[1] - p0[1]) * sign;
        let e1_dy = (p0[0] - p2[0]) * sign;
        let e2_dx = (p0[1] - p1[1]) * sign;
        let e2_dy = (p1[0] - p0[0]) * sign;

        let dz_dw1 = (p1[2] - p0[2]) * inv_area_s;
        let dz_dw2 = (p2[2] - p0[2]) * inv_area_s;
        let dz_dx = e1_dx * dz_dw1 + e2_dx * dz_dw2;
        let dz_dy = e1_dy * dz_dw1 + e2_dy * dz_dw2;

        let dr_dw1 = (c1[0] - c0[0]) * inv_area_s;
        let dr_dw2 = (c2[0] - c0[0]) * inv_area_s;
        let dr_dx = e1_dx * dr_dw1 + e2_dx * dr_dw2;
        let dr_dy = e1_dy * dr_dw1 + e2_dy * dr_dw2;

        let dg_dw1 = (c1[1] - c0[1]) * inv_area_s;
        let dg_dw2 = (c2[1] - c0[1]) * inv_area_s;
        let dg_dx = e1_dx * dg_dw1 + e2_dx * dg_dw2;
        let dg_dy = e1_dy * dg_dw1 + e2_dy * dg_dw2;

        let db_dw1 = (c1[2] - c0[2]) * inv_area_s;
        let db_dw2 = (c2[2] - c0[2]) * inv_area_s;
        let db_dx = e1_dx * db_dw1 + e2_dx * db_dw2;
        let db_dy = e1_dy * db_dw1 + e2_dy * db_dw2;

        let px0 = x0 as f32 + 0.5;
        let py0 = y0 as f32 + 0.5;
        let mut w0_row = ((p1[0] - px0) * (p2[1] - py0) - (p2[0] - px0) * (p1[1] - py0)) * sign;
        let mut w1_row = ((p2[0] - px0) * (p0[1] - py0) - (p0[0] - px0) * (p2[1] - py0)) * sign;
        let mut w2_row = ((p0[0] - px0) * (p1[1] - py0) - (p1[0] - px0) * (p0[1] - py0)) * sign;
        let mut z_row = p0[2] + w1_row * dz_dw1 + w2_row * dz_dw2;
        let mut r_row = c0[0] + w1_row * dr_dw1 + w2_row * dr_dw2;
        let mut g_row = c0[1] + w1_row * dg_dw1 + w2_row * dg_dw2;
        let mut b_row = c0[2] + w1_row * db_dw1 + w2_row * db_dw2;

        let x0u = x0 as usize;
        let x1u = x1 as usize;
        for y in y0..=y1 {
            let row = y as usize * self.w;
            let z_slice = &mut self.zbuf[row + x0u..=row + x1u];
            let rgb_slice = &mut self.rgb[(row + x0u) * 3..(row + x1u + 1) * 3];
            let mut w0 = w0_row;
            let mut w1 = w1_row;
            let mut w2 = w2_row;
            let mut z = z_row;
            let mut r = r_row;
            let mut g = g_row;
            let mut b = b_row;
            let mut entered = false;
            for (dx, zslot) in z_slice.iter_mut().enumerate() {
                if w0 >= -1e-4 && w1 >= -1e-4 && w2 >= -1e-4 {
                    entered = true;
                    if z < *zslot {
                        *zslot = z;
                        let ci = dx * 3;
                        rgb_slice[ci] = r.clamp(0.0, 255.0) as u8;
                        rgb_slice[ci + 1] = g.clamp(0.0, 255.0) as u8;
                        rgb_slice[ci + 2] = b.clamp(0.0, 255.0) as u8;
                    }
                } else if entered {
                    break;
                }
                w0 += e0_dx;
                w1 += e1_dx;
                w2 += e2_dx;
                z += dz_dx;
                r += dr_dx;
                g += dg_dx;
                b += db_dx;
            }
            w0_row += e0_dy;
            w1_row += e1_dy;
            w2_row += e2_dy;
            z_row += dz_dy;
            r_row += dr_dy;
            g_row += dg_dy;
            b_row += db_dy;
        }
    }

    /// Alpha-blended Gouraud triangle rasterizer tested against opaque `zbuf` without writing depth.
    #[expect(
        clippy::too_many_arguments,
        reason = "hot alpha-blended software triangle rasterizer taking per-vertex positions, colors, alpha, and viewport"
    )]
    pub(crate) fn raster_tri_blend(
        &mut self,
        p0: [f32; 3],
        p1: [f32; 3],
        p2: [f32; 3],
        c0: [f32; 3],
        c1: [f32; 3],
        c2: [f32; 3],
        alpha: f32,
        vp: (i32, i32, i32, i32),
    ) {
        let a = alpha.clamp(0.0, 1.0);
        if a <= 1e-4 {
            return;
        }
        let inv_a = 1.0 - a;
        let area = (p1[0] - p0[0]) * (p2[1] - p0[1]) - (p2[0] - p0[0]) * (p1[1] - p0[1]);
        let abs_area = area.abs();
        if abs_area < 1e-4 {
            return;
        }

        let min_x = p0[0].min(p1[0]).min(p2[0]).floor() as i32;
        let max_x = p0[0].max(p1[0]).max(p2[0]).ceil() as i32;
        let min_y = p0[1].min(p1[1]).min(p2[1]).floor() as i32;
        let max_y = p0[1].max(p1[1]).max(p2[1]).ceil() as i32;

        let x0 = min_x.max(vp.0);
        let x1 = max_x.min(vp.2 - 1);
        let y0 = min_y.max(vp.1);
        let y1 = max_y.min(vp.3 - 1);
        if x0 > x1 || y0 > y1 {
            return;
        }

        let sign = area.signum();
        let inv_area_s = 1.0 / abs_area;

        let e0_dx = (p1[1] - p2[1]) * sign;
        let e0_dy = (p2[0] - p1[0]) * sign;
        let e1_dx = (p2[1] - p0[1]) * sign;
        let e1_dy = (p0[0] - p2[0]) * sign;
        let e2_dx = (p0[1] - p1[1]) * sign;
        let e2_dy = (p1[0] - p0[0]) * sign;

        let dz_dw1 = (p1[2] - p0[2]) * inv_area_s;
        let dz_dw2 = (p2[2] - p0[2]) * inv_area_s;
        let dz_dx = e1_dx * dz_dw1 + e2_dx * dz_dw2;
        let dz_dy = e1_dy * dz_dw1 + e2_dy * dz_dw2;

        let dr_dw1 = (c1[0] - c0[0]) * inv_area_s;
        let dr_dw2 = (c2[0] - c0[0]) * inv_area_s;
        let dr_dx = e1_dx * dr_dw1 + e2_dx * dr_dw2;
        let dr_dy = e1_dy * dr_dw1 + e2_dy * dr_dw2;

        let dg_dw1 = (c1[1] - c0[1]) * inv_area_s;
        let dg_dw2 = (c2[1] - c0[1]) * inv_area_s;
        let dg_dx = e1_dx * dg_dw1 + e2_dx * dg_dw2;
        let dg_dy = e1_dy * dg_dw1 + e2_dy * dg_dw2;

        let db_dw1 = (c1[2] - c0[2]) * inv_area_s;
        let db_dw2 = (c2[2] - c0[2]) * inv_area_s;
        let db_dx = e1_dx * db_dw1 + e2_dx * db_dw2;
        let db_dy = e1_dy * db_dw1 + e2_dy * db_dw2;

        let px0 = x0 as f32 + 0.5;
        let py0 = y0 as f32 + 0.5;
        let mut w0_row = ((p1[0] - px0) * (p2[1] - py0) - (p2[0] - px0) * (p1[1] - py0)) * sign;
        let mut w1_row = ((p2[0] - px0) * (p0[1] - py0) - (p0[0] - px0) * (p2[1] - py0)) * sign;
        let mut w2_row = ((p0[0] - px0) * (p1[1] - py0) - (p1[0] - px0) * (p0[1] - py0)) * sign;
        let mut z_row = p0[2] + w1_row * dz_dw1 + w2_row * dz_dw2;
        let mut r_row = c0[0] + w1_row * dr_dw1 + w2_row * dr_dw2;
        let mut g_row = c0[1] + w1_row * dg_dw1 + w2_row * dg_dw2;
        let mut b_row = c0[2] + w1_row * db_dw1 + w2_row * db_dw2;

        let x0u = x0 as usize;
        let x1u = x1 as usize;
        for y in y0..=y1 {
            let row = y as usize * self.w;
            let z_slice = &self.zbuf[row + x0u..=row + x1u];
            let rgb_slice = &mut self.rgb[(row + x0u) * 3..(row + x1u + 1) * 3];
            let mut w0 = w0_row;
            let mut w1 = w1_row;
            let mut w2 = w2_row;
            let mut z = z_row;
            let mut r = r_row;
            let mut g = g_row;
            let mut b = b_row;
            let mut entered = false;
            for (dx, &zslot) in z_slice.iter().enumerate() {
                if w0 >= -1e-4 && w1 >= -1e-4 && w2 >= -1e-4 {
                    entered = true;
                    if z < zslot {
                        let ci = dx * 3;
                        let dr = rgb_slice[ci] as f32;
                        let dg = rgb_slice[ci + 1] as f32;
                        let db = rgb_slice[ci + 2] as f32;
                        rgb_slice[ci] =
                            (r.clamp(0.0, 255.0) * a + dr * inv_a).clamp(0.0, 255.0) as u8;
                        rgb_slice[ci + 1] =
                            (g.clamp(0.0, 255.0) * a + dg * inv_a).clamp(0.0, 255.0) as u8;
                        rgb_slice[ci + 2] =
                            (b.clamp(0.0, 255.0) * a + db * inv_a).clamp(0.0, 255.0) as u8;
                    }
                } else if entered {
                    break;
                }
                w0 += e0_dx;
                w1 += e1_dx;
                w2 += e2_dx;
                z += dz_dx;
                r += dr_dx;
                g += dg_dx;
                b += db_dx;
            }
            w0_row += e0_dy;
            w1_row += e1_dy;
            w2_row += e2_dy;
            z_row += dz_dy;
            r_row += dr_dy;
            g_row += dg_dy;
            b_row += db_dy;
        }
    }

    pub(crate) fn draw_line_z(
        &mut self,
        p0: [f32; 3],
        p1: [f32; 3],
        color: [u8; 3],
        vp: (i32, i32, i32, i32),
    ) {
        let dx = p1[0] - p0[0];
        let dy = p1[1] - p0[1];
        let steps = dx.abs().max(dy.abs()).ceil() as i32;
        let max_steps = (self.w.max(self.h) * 2).max(2048) as i32;
        if steps <= 0 || steps > max_steps {
            return;
        }
        let inv = 1.0 / (steps as f32);
        for s in 0..=steps {
            let t = s as f32 * inv;
            let x = (p0[0] + dx * t).round() as i32;
            let y = (p0[1] + dy * t).round() as i32;
            if x < vp.0 || x >= vp.2 || y < vp.1 || y >= vp.3 {
                continue;
            }
            let z = p0[2] + (p1[2] - p0[2]) * t - 0.0025;
            let pi = y as usize * self.w + x as usize;
            if z <= self.zbuf[pi] + 0.001 {
                let ci = pi * 3;
                // Crisp dark blend
                self.rgb[ci] = ((self.rgb[ci] as u16 * 3 + color[0] as u16 * 5) / 8) as u8;
                self.rgb[ci + 1] = ((self.rgb[ci + 1] as u16 * 3 + color[1] as u16 * 5) / 8) as u8;
                self.rgb[ci + 2] = ((self.rgb[ci + 2] as u16 * 3 + color[2] as u16 * 5) / 8) as u8;
            }
        }
    }

    pub(crate) fn draw_label(&mut self, mut x: i32, y: i32, text: &str) {
        for ch in text.bytes() {
            let glyph: [u8; 5] = match ch {
                b'A' => [0b010, 0b101, 0b111, 0b101, 0b101],
                b'B' => [0b110, 0b101, 0b110, 0b101, 0b110],
                b'C' => [0b011, 0b100, 0b100, 0b100, 0b011],
                b'E' => [0b111, 0b100, 0b110, 0b100, 0b111],
                b'F' => [0b111, 0b100, 0b110, 0b100, 0b100],
                b'G' => [0b011, 0b100, 0b101, 0b101, 0b011],
                b'H' => [0b101, 0b101, 0b111, 0b101, 0b101],
                b'I' => [0b111, 0b010, 0b010, 0b010, 0b111],
                b'K' => [0b101, 0b101, 0b110, 0b101, 0b101],
                b'L' => [0b100, 0b100, 0b100, 0b100, 0b111],
                b'N' => [0b101, 0b111, 0b111, 0b101, 0b101],
                b'O' => [0b111, 0b101, 0b101, 0b101, 0b111],
                b'P' => [0b110, 0b101, 0b110, 0b100, 0b100],
                b'R' => [0b110, 0b101, 0b110, 0b101, 0b101],
                b'S' => [0b011, 0b100, 0b010, 0b001, 0b110],
                b'T' => [0b111, 0b010, 0b010, 0b010, 0b010],
                _ => [0; 5],
            };
            for (row, &bits) in glyph.iter().enumerate() {
                for col in 0..3 {
                    if (bits >> (2 - col)) & 1 != 0 {
                        for dy in 0..2 {
                            for dx in 0..2 {
                                self.set_px(x + col * 2 + dx, y + row as i32 * 2 + dy, 70, 82, 102);
                            }
                        }
                    }
                }
            }
            x += 8;
        }
    }
}
