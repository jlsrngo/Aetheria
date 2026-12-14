//! CPU Grease Pencil stroke & fill rasterizer for `jolteon-cpu`.
//!
//! Rasterizes evaluated GP stroke capsules and triangulated fill polygons over
//! an RGBA8 framebuffer using view-projection projection, optional depth
//! comparison, holdout masking, and Blender GP layer blend modes.

/// One CPU Grease Pencil stroke segment in world space.
#[derive(Clone, Copy, Debug)]
pub struct CpuGpStrokeSegment {
    pub a: [f32; 3],
    pub b: [f32; 3],
    pub color_a: [f32; 4],
    pub color_b: [f32; 4],
    pub radius_a: f32,
    pub radius_b: f32,
    pub holdout: bool,
}

/// One CPU Grease Pencil fill triangle in world space.
#[derive(Clone, Copy, Debug)]
pub struct CpuGpFillTriangle {
    pub p0: [f32; 3],
    pub p1: [f32; 3],
    pub p2: [f32; 3],
    pub color: [f32; 4],
    pub holdout: bool,
}

/// Layer blend mode matching `GpBlendMode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CpuGpBlendMode {
    #[default]
    Regular,
    Multiply,
    Add,
    Subtract,
    Divide,
    HardLight,
    Overlay,
}

/// One CPU Grease Pencil layer of fills and stroke segments.
#[derive(Clone, Debug, Default)]
pub struct CpuGpLayer {
    pub opacity: f32,
    pub blend_mode: CpuGpBlendMode,
    pub fills: Vec<CpuGpFillTriangle>,
    pub segments: Vec<CpuGpStrokeSegment>,
}

#[inline]
fn project_world(p: [f32; 3], vp: &[[f32; 4]; 4], w: f32, h: f32) -> Option<(f32, f32, f32, f32)> {
    // `vp` is column-major (`Mat4::to_cols_array_2d()`).
    let cx = vp[0][0] * p[0] + vp[1][0] * p[1] + vp[2][0] * p[2] + vp[3][0];
    let cy = vp[0][1] * p[0] + vp[1][1] * p[1] + vp[2][1] * p[2] + vp[3][1];
    let cz = vp[0][2] * p[0] + vp[1][2] * p[1] + vp[2][2] * p[2] + vp[3][2];
    let cw = vp[0][3] * p[0] + vp[1][3] * p[1] + vp[2][3] * p[2] + vp[3][3];
    if cw <= 1e-5 {
        return None;
    }
    let inv_w = 1.0 / cw;
    let ndc_x = cx * inv_w;
    let ndc_y = cy * inv_w;
    let ndc_z = cz * inv_w;
    let sx = (ndc_x * 0.5 + 0.5) * w;
    let sy = (0.5 - ndc_y * 0.5) * h;
    Some((sx, sy, ndc_z, cw))
}

#[inline]
fn blend_pixel(dst: &mut [u8], src: [f32; 4], layer_opacity: f32, mode: CpuGpBlendMode, holdout: bool) {
    let sa = (src[3] * layer_opacity).clamp(0.0, 1.0);
    if sa <= 1e-5 {
        return;
    }
    if holdout {
        let keep = 1.0 - sa;
        for c in 0..4 {
            dst[c] = ((dst[c] as f32) * keep).clamp(0.0, 255.0).round() as u8;
        }
        return;
    }
    let dr = dst[0] as f32 / 255.0;
    let dg = dst[1] as f32 / 255.0;
    let db = dst[2] as f32 / 255.0;
    let da = dst[3] as f32 / 255.0;
    let sr = src[0].clamp(0.0, 1.0);
    let sg = src[1].clamp(0.0, 1.0);
    let sb = src[2].clamp(0.0, 1.0);
    let (br, bg, bb) = match mode {
        CpuGpBlendMode::Regular => (sr, sg, sb),
        CpuGpBlendMode::Multiply => (dr * sr, dg * sg, db * sb),
        CpuGpBlendMode::Add => ((dr + sr).min(1.0), (dg + sg).min(1.0), (db + sb).min(1.0)),
        CpuGpBlendMode::Subtract => ((dr - sr).max(0.0), (dg - sg).max(0.0), (db - sb).max(0.0)),
        CpuGpBlendMode::Divide => (
            (dr / sr.max(1e-4)).min(1.0),
            (dg / sg.max(1e-4)).min(1.0),
            (db / sb.max(1e-4)).min(1.0),
        ),
        CpuGpBlendMode::HardLight => {
            let hl = |d: f32, s: f32| {
                if s < 0.5 { 2.0 * d * s } else { 1.0 - 2.0 * (1.0 - d) * (1.0 - s) }
            };
            (hl(dr, sr), hl(dg, sg), hl(db, sb))
        }
        CpuGpBlendMode::Overlay => {
            let ov = |d: f32, s: f32| {
                if d < 0.5 { 2.0 * d * s } else { 1.0 - 2.0 * (1.0 - d) * (1.0 - s) }
            };
            (ov(dr, sr), ov(dg, sg), ov(db, sb))
        }
    };
    let out_r = br * sa + dr * (1.0 - sa);
    let out_g = bg * sa + dg * (1.0 - sa);
    let out_b = bb * sa + db * (1.0 - sa);
    let out_a = (sa + da * (1.0 - sa)).clamp(0.0, 1.0);
    dst[0] = (out_r * 255.0).clamp(0.0, 255.0).round() as u8;
    dst[1] = (out_g * 255.0).clamp(0.0, 255.0).round() as u8;
    dst[2] = (out_b * 255.0).clamp(0.0, 255.0).round() as u8;
    dst[3] = (out_a * 255.0).clamp(0.0, 255.0).round() as u8;
}

/// Rasterizes CPU Grease Pencil layers into an RGBA8 buffer `(width * height * 4)`.
pub fn rasterize_gp_layers_rgba(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    view_proj: [[f32; 4]; 4],
    proj_11: f32,
    depth_buffer: Option<&[f32]>,
    layers: &[CpuGpLayer],
) {
    if width == 0 || height == 0 || rgba.len() < (width as usize) * (height as usize) * 4 {
        return;
    }
    let wf = width as f32;
    let hf = height as f32;
    let iw = width as i32;
    let ih = height as i32;

    for layer in layers {
        let layer_op = layer.opacity.clamp(0.0, 1.0);
        if layer_op <= 1e-5 {
            continue;
        }
        // 1. Fills first.
        for tri in &layer.fills {
            let (Some((x0, y0, z0, _)), Some((x1, y1, z1, _)), Some((x2, y2, z2, _))) = (
                project_world(tri.p0, &view_proj, wf, hf),
                project_world(tri.p1, &view_proj, wf, hf),
                project_world(tri.p2, &view_proj, wf, hf),
            ) else {
                continue;
            };
            let area = (x1 - x0) * (y2 - y0) - (y1 - y0) * (x2 - x0);
            if area.abs() < 1e-5 {
                continue;
            }
            let inv_area = 1.0 / area;
            let min_x = x0.min(x1).min(x2).floor().max(0.0) as i32;
            let max_x = x0.max(x1).max(x2).ceil().min((iw - 1) as f32) as i32;
            let min_y = y0.min(y1).min(y2).floor().max(0.0) as i32;
            let max_y = y0.max(y1).max(y2).ceil().min((ih - 1) as f32) as i32;
            for py in min_y..=max_y {
                for px in min_x..=max_x {
                    let cx = px as f32 + 0.5;
                    let cy = py as f32 + 0.5;
                    let w0 = ((x1 - cx) * (y2 - cy) - (y1 - cy) * (x2 - cx)) * inv_area;
                    let w1 = ((x2 - cx) * (y0 - cy) - (y2 - cy) * (x0 - cx)) * inv_area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                        let pidx = (py as usize) * (width as usize) + (px as usize);
                        if let Some(db) = depth_buffer {
                            let z = w0 * z0 + w1 * z1 + w2 * z2;
                            if z > db[pidx] + 1e-4 {
                                continue;
                            }
                        }
                        let off = pidx * 4;
                        blend_pixel(&mut rgba[off..off + 4], tri.color, layer_op, layer.blend_mode, tri.holdout);
                    }
                }
            }
        }
        // 2. Stroke capsule segments.
        for seg in &layer.segments {
            let (Some((ax, ay, az, aw)), Some((bx, by, bz, bw))) = (
                project_world(seg.a, &view_proj, wf, hf),
                project_world(seg.b, &view_proj, wf, hf),
            ) else {
                continue;
            };
            let ra = (seg.radius_a * proj_11 * (hf * 0.5) / aw.max(1e-4)).max(0.75);
            let rb = (seg.radius_b * proj_11 * (hf * 0.5) / bw.max(1e-4)).max(0.75);
            let r_max = ra.max(rb) + 1.5;
            let min_x = (ax.min(bx) - r_max).floor().max(0.0) as i32;
            let max_x = (ax.max(bx) + r_max).ceil().min((iw - 1) as f32) as i32;
            let min_y = (ay.min(by) - r_max).floor().max(0.0) as i32;
            let max_y = (ay.max(by) + r_max).ceil().min((ih - 1) as f32) as i32;
            let dx = bx - ax;
            let dy = by - ay;
            let len_sq = dx * dx + dy * dy;
            for py in min_y..=max_y {
                for px in min_x..=max_x {
                    let cx = px as f32 + 0.5;
                    let cy = py as f32 + 0.5;
                    let t = if len_sq > 1e-6 {
                        (((cx - ax) * dx + (cy - ay) * dy) / len_sq).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let qx = ax + dx * t;
                    let qy = ay + dy * t;
                    let dist = ((cx - qx) * (cx - qx) + (cy - qy) * (cy - qy)).sqrt();
                    let r = ra + (rb - ra) * t;
                    let cov = (r + 0.5 - dist).clamp(0.0, 1.0);
                    if cov <= 1e-4 {
                        continue;
                    }
                    let pidx = (py as usize) * (width as usize) + (px as usize);
                    if let Some(db) = depth_buffer {
                        let z = az + (bz - az) * t;
                        if z > db[pidx] + 1e-4 {
                            continue;
                        }
                    }
                    let c = [
                        seg.color_a[0] + (seg.color_b[0] - seg.color_a[0]) * t,
                        seg.color_a[1] + (seg.color_b[1] - seg.color_a[1]) * t,
                        seg.color_a[2] + (seg.color_b[2] - seg.color_a[2]) * t,
                        (seg.color_a[3] + (seg.color_b[3] - seg.color_a[3]) * t) * cov,
                    ];
                    let off = pidx * 4;
                    blend_pixel(&mut rgba[off..off + 4], c, layer_op, layer.blend_mode, seg.holdout);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_gp_rasterizes_stroke_and_fill() {
        let w = 64u32;
        let h = 64u32;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        // Identity view_proj maps [-1, 1] NDC directly to [0, 64].
        let id = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let layer = CpuGpLayer {
            opacity: 1.0,
            blend_mode: CpuGpBlendMode::Regular,
            fills: vec![CpuGpFillTriangle {
                p0: [-0.5, -0.5, 0.5],
                p1: [0.5, -0.5, 0.5],
                p2: [0.0, 0.5, 0.5],
                color: [0.0, 1.0, 0.0, 1.0],
                holdout: false,
            }],
            segments: vec![CpuGpStrokeSegment {
                a: [-0.8, 0.0, 0.2],
                b: [0.8, 0.0, 0.2],
                color_a: [1.0, 0.0, 0.0, 1.0],
                color_b: [1.0, 0.0, 0.0, 1.0],
                radius_a: 0.08,
                radius_b: 0.08,
                holdout: false,
            }],
        };
        rasterize_gp_layers_rgba(&mut rgba, w, h, id, 1.0, None, &[layer]);
        let center = ((32 * w + 32) * 4) as usize;
        assert!(rgba[center] > 200 && rgba[center + 3] > 200, "expected red stroke at center: {:?}", &rgba[center..center + 4]);
        let fill_px = ((40 * w + 32) * 4) as usize;
        assert!(rgba[fill_px + 1] > 200 && rgba[fill_px + 3] > 200, "expected green fill below center: {:?}", &rgba[fill_px..fill_px + 4]);
    }
}
