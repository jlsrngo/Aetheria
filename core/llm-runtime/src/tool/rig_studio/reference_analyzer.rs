//! Pure-Rust geometric reference image analyzer for non-vision LLMs.
//!
//! Converts any raster reference image (PNG/JPEG/WebP) into compact, structured JSON
//! containing foreground bounds, aspect/fill ratios, symmetry, quadrant occupancy,
//! Sobel edge orientation, dominant material palette, a simplified 2D contour polygon
//! ready for Forma-Pipe `extrude2d(...)`, and optional silhouette IoU comparison
//! against a rendered 3D preview.

use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, Rgba};
use serde_json::{json, Value};
use std::collections::HashMap;

const WORK_DIM: usize = 320;
const COMPARE_DIM: usize = 128;

#[derive(Debug, Clone)]
pub struct ReferenceMask {
    pub width: usize,
    pub height: usize,
    pub mask: Vec<bool>,
    pub bg_rgb: [u8; 3],
    pub used_alpha: bool,
}

#[derive(Debug, Clone)]
pub struct ReferenceMetrics {
    pub bbox: [f32; 4],
    pub aspect_ratio: f32,
    pub fill_ratio: f32,
    pub area_fraction: f32,
    pub centroid: [f32; 2],
    pub symmetry_x: f32,
    pub symmetry_y: f32,
    pub quadrants: [f32; 4],
    pub horiz_vs_vert_edges: f32,
    pub edge_density: f32,
}

fn rgb_dist(a: [u8; 3], b: [u8; 3]) -> f32 {
    let dr = a[0] as f32 - b[0] as f32;
    let dg = a[1] as f32 - b[1] as f32;
    let db = a[2] as f32 - b[2] as f32;
    (dr * dr + dg * dg + db * db).sqrt()
}

fn estimate_border_bg(img: &image::RgbaImage) -> [u8; 3] {
    let (w, h) = img.dimensions();
    let mut rs = Vec::new();
    let mut gs = Vec::new();
    let mut bs = Vec::new();
    let step_x = (w / 24).max(1);
    let step_y = (h / 24).max(1);
    for x in (0..w).step_by(step_x as usize) {
        for y in [0, h.saturating_sub(1)] {
            let p = img.get_pixel(x, y);
            rs.push(p[0]);
            gs.push(p[1]);
            bs.push(p[2]);
        }
    }
    for y in (0..h).step_by(step_y as usize) {
        for x in [0, w.saturating_sub(1)] {
            let p = img.get_pixel(x, y);
            rs.push(p[0]);
            gs.push(p[1]);
            bs.push(p[2]);
        }
    }
    if rs.is_empty() {
        return [255, 255, 255];
    }
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let mid = rs.len() / 2;
    [rs[mid], gs[mid], bs[mid]]
}

pub fn build_foreground_mask(dyn_img: &DynamicImage, max_dim: usize) -> (image::RgbaImage, ReferenceMask) {
    let (ow, oh) = dyn_img.dimensions();
    let scale = if ow.max(oh) as usize > max_dim {
        max_dim as f32 / ow.max(oh) as f32
    } else {
        1.0
    };
    let nw = ((ow as f32 * scale).round() as u32).max(8);
    let nh = ((oh as f32 * scale).round() as u32).max(8);
    let rgba = dyn_img.resize_exact(nw, nh, FilterType::Triangle).to_rgba8();
    let w = nw as usize;
    let h = nh as usize;
    let total = w * h;

    let transparent_count = rgba.pixels().filter(|p| p[3] < 200).count();
    let used_alpha = transparent_count > total / 50;
    let bg_rgb = estimate_border_bg(&rgba);

    let mask = if used_alpha {
        rgba.pixels().map(|p| p[3] >= 128).collect::<Vec<bool>>()
    } else {
        // Flood-fill background strictly from the image border so light/dark interior
        // parts of the object (e.g. a white desk on a light grey studio sweep) stay solid.
        let mut border_dists = Vec::new();
        for x in 0..w {
            for y in [0, h - 1] {
                let p = rgba.get_pixel(x as u32, y as u32);
                border_dists.push(rgb_dist([p[0], p[1], p[2]], bg_rgb));
            }
        }
        for y in 0..h {
            for x in [0, w - 1] {
                let p = rgba.get_pixel(x as u32, y as u32);
                border_dists.push(rgb_dist([p[0], p[1], p[2]], bg_rgb));
            }
        }
        border_dists.sort_by(|a, b| a.total_cmp(b));
        let p80 = border_dists
            .get((border_dists.len() as f32 * 0.80) as usize)
            .copied()
            .unwrap_or(12.0);
        let tol = (p80 * 1.45).clamp(18.0, 62.0);

        let mut is_bg = vec![false; total];
        let mut stack = Vec::with_capacity(w * 2 + h * 2);
        let push_if_bg = |x: usize, y: usize, is_bg: &mut [bool], stack: &mut Vec<(usize, usize)>| {
            let idx = y * w + x;
            if is_bg[idx] {
                return;
            }
            let p: &Rgba<u8> = rgba.get_pixel(x as u32, y as u32);
            if rgb_dist([p[0], p[1], p[2]], bg_rgb) <= tol {
                is_bg[idx] = true;
                stack.push((x, y));
            }
        };
        for x in 0..w {
            push_if_bg(x, 0, &mut is_bg, &mut stack);
            push_if_bg(x, h - 1, &mut is_bg, &mut stack);
        }
        for y in 0..h {
            push_if_bg(0, y, &mut is_bg, &mut stack);
            push_if_bg(w - 1, y, &mut is_bg, &mut stack);
        }
        while let Some((x, y)) = stack.pop() {
            if x > 0 {
                push_if_bg(x - 1, y, &mut is_bg, &mut stack);
            }
            if x + 1 < w {
                push_if_bg(x + 1, y, &mut is_bg, &mut stack);
            }
            if y > 0 {
                push_if_bg(x, y - 1, &mut is_bg, &mut stack);
            }
            if y + 1 < h {
                push_if_bg(x, y + 1, &mut is_bg, &mut stack);
            }
        }
        is_bg.into_iter().map(|b| !b).collect::<Vec<bool>>()
    };

    (
        rgba,
        ReferenceMask {
            width: w,
            height: h,
            mask,
            bg_rgb,
            used_alpha,
        },
    )
}

pub fn compute_metrics(img: &image::RgbaImage, fm: &ReferenceMask) -> ReferenceMetrics {
    let w = fm.width;
    let h = fm.height;
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0usize;
    let mut max_y = 0usize;
    let mut fg_count = 0usize;
    let mut sum_x = 0.0f64;
    let mut sum_y = 0.0f64;

    for y in 0..h {
        for x in 0..w {
            if fm.mask[y * w + x] {
                fg_count += 1;
                sum_x += x as f64;
                sum_y += y as f64;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }

    if fg_count == 0 {
        return ReferenceMetrics {
            bbox: [0.0, 0.0, 0.0, 0.0],
            aspect_ratio: 1.0,
            fill_ratio: 0.0,
            area_fraction: 0.0,
            centroid: [0.5, 0.5],
            symmetry_x: 1.0,
            symmetry_y: 1.0,
            quadrants: [0.0; 4],
            horiz_vs_vert_edges: 1.0,
            edge_density: 0.0,
        };
    }

    let bw = (max_x - min_x + 1) as f32;
    let bh = (max_y - min_y + 1) as f32;
    let bbox = [
        min_x as f32 / w as f32,
        min_y as f32 / h as f32,
        (max_x + 1) as f32 / w as f32,
        (max_y + 1) as f32 / h as f32,
    ];
    let aspect_ratio = bw / bh.max(1.0);
    let fill_ratio = fg_count as f32 / (bw * bh).max(1.0);
    let area_fraction = fg_count as f32 / (w * h) as f32;
    let centroid = [
        ((sum_x / fg_count as f64) - min_x as f64) as f32 / bw.max(1.0),
        ((sum_y / fg_count as f64) - min_y as f64) as f32 / bh.max(1.0),
    ];

    let mid_x = (min_x + max_x) as f32 * 0.5;
    let mid_y = (min_y + max_y) as f32 * 0.5;
    let mut inter_x = 0usize;
    let mut union_x = 0usize;
    let mut inter_y = 0usize;
    let mut union_y = 0usize;
    let mut q_fg = [0usize; 4];
    let mut q_tot = [0usize; 4];

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let a = fm.mask[y * w + x];
            let mx = ((2.0 * mid_x - x as f32).round() as isize).clamp(0, (w - 1) as isize) as usize;
            let my = ((2.0 * mid_y - y as f32).round() as isize).clamp(0, (h - 1) as isize) as usize;
            let bx = fm.mask[y * w + mx];
            let by = fm.mask[my * w + x];
            if a || bx {
                union_x += 1;
                if a && bx {
                    inter_x += 1;
                }
            }
            if a || by {
                union_y += 1;
                if a && by {
                    inter_y += 1;
                }
            }
            let qi = (if (y as f32) >= mid_y { 2 } else { 0 })
                + (if (x as f32) >= mid_x { 1 } else { 0 });
            q_tot[qi] += 1;
            if a {
                q_fg[qi] += 1;
            }
        }
    }

    let symmetry_x = if union_x > 0 {
        inter_x as f32 / union_x as f32
    } else {
        1.0
    };
    let symmetry_y = if union_y > 0 {
        inter_y as f32 / union_y as f32
    } else {
        1.0
    };
    let quadrants = [
        q_fg[0] as f32 / q_tot[0].max(1) as f32,
        q_fg[1] as f32 / q_tot[1].max(1) as f32,
        q_fg[2] as f32 / q_tot[2].max(1) as f32,
        q_fg[3] as f32 / q_tot[3].max(1) as f32,
    ];

    let luma = |x: usize, y: usize| -> f32 {
        let p = img.get_pixel(x as u32, y as u32);
        0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32
    };
    let mut gx_sum = 0.0f32;
    let mut gy_sum = 0.0f32;
    let mut edge_hits = 0usize;
    let mut inner_samples = 0usize;
    for y in (min_y.max(1))..(max_y.min(h - 1)) {
        for x in (min_x.max(1))..(max_x.min(w - 1)) {
            if !fm.mask[y * w + x] {
                continue;
            }
            inner_samples += 1;
            let gx = (luma(x + 1, y - 1) + 2.0 * luma(x + 1, y) + luma(x + 1, y + 1))
                - (luma(x - 1, y - 1) + 2.0 * luma(x - 1, y) + luma(x - 1, y + 1));
            let gy = (luma(x - 1, y + 1) + 2.0 * luma(x, y + 1) + luma(x + 1, y + 1))
                - (luma(x - 1, y - 1) + 2.0 * luma(x, y - 1) + luma(x + 1, y - 1));
            let mag = (gx * gx + gy * gy).sqrt();
            if mag > 45.0 {
                edge_hits += 1;
                gx_sum += gx.abs();
                gy_sum += gy.abs();
            }
        }
    }
    let horiz_vs_vert_edges = if gx_sum > 1e-3 {
        gy_sum / gx_sum
    } else {
        1.0
    };
    let edge_density = edge_hits as f32 / inner_samples.max(1) as f32;

    ReferenceMetrics {
        bbox,
        aspect_ratio,
        fill_ratio,
        area_fraction,
        centroid,
        symmetry_x,
        symmetry_y,
        quadrants,
        horiz_vs_vert_edges,
        edge_density,
    }
}

pub fn extract_dominant_palette(img: &image::RgbaImage, fm: &ReferenceMask, max_colors: usize) -> Vec<Value> {
    let w = fm.width;
    let h = fm.height;
    let mut bins: HashMap<(u8, u8, u8), (usize, u64, u64, u64)> = HashMap::new();
    let mut total_fg = 0usize;
    for y in 0..h {
        for x in 0..w {
            if !fm.mask[y * w + x] {
                continue;
            }
            let p = img.get_pixel(x as u32, y as u32);
            let key = (p[0] >> 4, p[1] >> 4, p[2] >> 4);
            let entry = bins.entry(key).or_insert((0, 0, 0, 0));
            entry.0 += 1;
            entry.1 += p[0] as u64;
            entry.2 += p[1] as u64;
            entry.3 += p[2] as u64;
            total_fg += 1;
        }
    }
    if total_fg == 0 {
        return Vec::new();
    }

    let mut sorted: Vec<(usize, [u8; 3])> = bins
        .into_values()
        .map(|(cnt, rs, gs, bs)| {
            (
                cnt,
                [
                    (rs / cnt as u64) as u8,
                    (gs / cnt as u64) as u8,
                    (bs / cnt as u64) as u8,
                ],
            )
        })
        .collect();
    sorted.sort_by(|a, b| b.0.cmp(&a.0));

    let mut merged: Vec<(usize, [u8; 3])> = Vec::new();
    for (cnt, rgb) in sorted {
        if let Some(existing) = merged.iter_mut().find(|(_, c)| rgb_dist(*c, rgb) < 38.0) {
            let tot = existing.0 + cnt;
            existing.1 = [
                ((existing.1[0] as usize * existing.0 + rgb[0] as usize * cnt) / tot) as u8,
                ((existing.1[1] as usize * existing.0 + rgb[1] as usize * cnt) / tot) as u8,
                ((existing.1[2] as usize * existing.0 + rgb[2] as usize * cnt) / tot) as u8,
            ];
            existing.0 = tot;
        } else {
            merged.push((cnt, rgb));
        }
    }
    merged.sort_by(|a, b| b.0.cmp(&a.0));
    merged.truncate(max_colors);

    merged
        .into_iter()
        .map(|(cnt, rgb)| {
            let r = (rgb[0] as f32 / 255.0 * 100.0).round() / 100.0;
            let g = (rgb[1] as f32 / 255.0 * 100.0).round() / 100.0;
            let b = (rgb[2] as f32 / 255.0 * 100.0).round() / 100.0;
            let share = (cnt as f32 / total_fg as f32 * 1000.0).round() / 1000.0;
            json!({
                "hex": format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]),
                "rgb": [r, g, b],
                "share": share,
                "matHint": format!("mat(\"part\", color=({r:.2}, {g:.2}, {b:.2}))")
            })
        })
        .collect()
}

fn perp_dist(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len_sq = dx * dx + dy * dy;
    if len_sq < 1e-8 {
        return ((p[0] - a[0]).powi(2) + (p[1] - a[1]).powi(2)).sqrt();
    }
    let num = (dy * p[0] - dx * p[1] + b[0] * a[1] - b[1] * a[0]).abs();
    num / len_sq.sqrt()
}

fn rdp(pts: &[[f32; 2]], eps: f32) -> Vec<[f32; 2]> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    let mut max_d = 0.0f32;
    let mut idx = 0usize;
    let first = pts[0];
    let last = pts[pts.len() - 1];
    for (i, &p) in pts.iter().enumerate().take(pts.len() - 1).skip(1) {
        let d = perp_dist(p, first, last);
        if d > max_d {
            max_d = d;
            idx = i;
        }
    }
    if max_d > eps {
        let mut left = rdp(&pts[..=idx], eps);
        let right = rdp(&pts[idx..], eps);
        left.pop();
        left.extend(right);
        left
    } else {
        vec![first, last]
    }
}

fn smooth_closed_contour(pts: &[[f32; 2]], passes: usize) -> Vec<[f32; 2]> {
    if pts.len() < 4 {
        return pts.to_vec();
    }
    let mut cur = pts.to_vec();
    let n = cur.len();
    let sharp_cos = 55.0f32.to_radians().cos();
    let mut is_corner = vec![false; n];
    for i in 0..n {
        let prev = cur[(i + n - 1) % n];
        let p = cur[i];
        let nxt = cur[(i + 1) % n];
        let v1 = [p[0] - prev[0], p[1] - prev[1]];
        let v2 = [nxt[0] - p[0], nxt[1] - p[1]];
        let l1 = (v1[0] * v1[0] + v1[1] * v1[1]).sqrt();
        let l2 = (v2[0] * v2[0] + v2[1] * v2[1]).sqrt();
        if l1 > 1e-6 && l2 > 1e-6 {
            let cos_a = (v1[0] * v2[0] + v1[1] * v2[1]) / (l1 * l2);
            if cos_a < sharp_cos {
                is_corner[i] = true;
            }
        }
    }
    let step_taubin = |src: &[[f32; 2]], factor: f32| -> Vec<[f32; 2]> {
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            if is_corner[i] {
                out.push(src[i]);
                continue;
            }
            let prev = src[(i + n - 1) % n];
            let p = src[i];
            let nxt = src[(i + 1) % n];
            let avg_x = 0.5 * (prev[0] + nxt[0]);
            let avg_y = 0.5 * (prev[1] + nxt[1]);
            out.push([
                p[0] + factor * (avg_x - p[0]),
                p[1] + factor * (avg_y - p[1]),
            ]);
        }
        out
    };
    for _ in 0..passes {
        cur = step_taubin(&cur, 0.50);
        cur = step_taubin(&cur, -0.53);
    }
    cur
}

fn chaikin_subdivide_curved(pts: &[[f32; 2]], passes: usize) -> Vec<[f32; 2]> {
    if pts.len() < 4 {
        return pts.to_vec();
    }
    let sharp_cos = 60.0f32.to_radians().cos();
    let mut cur = pts.to_vec();
    for _ in 0..passes {
        let n = cur.len();
        let mut out = Vec::with_capacity(n * 2);
        for i in 0..n {
            let p = cur[i];
            let nxt = cur[(i + 1) % n];
            let prev = cur[(i + n - 1) % n];
            let v1 = [p[0] - prev[0], p[1] - prev[1]];
            let v2 = [nxt[0] - p[0], nxt[1] - p[1]];
            let l1 = (v1[0] * v1[0] + v1[1] * v1[1]).sqrt();
            let l2 = (v2[0] * v2[0] + v2[1] * v2[1]).sqrt();
            let is_sharp = l1 > 1e-6 && l2 > 1e-6 && ((v1[0] * v2[0] + v1[1] * v2[1]) / (l1 * l2)) < sharp_cos;
            if is_sharp {
                out.push(p);
            } else {
                out.push([0.75 * p[0] + 0.25 * nxt[0], 0.75 * p[1] + 0.25 * nxt[1]]);
                out.push([0.25 * p[0] + 0.75 * nxt[0], 0.25 * p[1] + 0.75 * nxt[1]]);
            }
        }
        cur = out;
    }
    cur
}

fn refine_contour_points(norm_pts: Vec<[f32; 2]>, eps: f32) -> Vec<[f32; 2]> {
    let smoothed = smooth_closed_contour(&norm_pts, 6);
    let mut simplified = rdp(&smoothed, eps);
    if simplified.len() > 64 {
        simplified = rdp(&smoothed, eps * 1.4);
    }
    if simplified.len() < 42 {
        let subdiv = chaikin_subdivide_curved(&simplified, 1);
        if subdiv.len() <= 72 {
            simplified = subdiv;
        }
    }
    if simplified.len() > 72 {
        simplified = rdp(&simplified, eps * 1.8);
    }
    simplified
        .into_iter()
        .map(|[x, y]| [(x * 1000.0).round() / 1000.0, (y * 1000.0).round() / 1000.0])
        .collect()
}

pub fn trace_outer_contour(fm: &ReferenceMask, eps: f32) -> Vec<[f32; 2]> {
    let w = fm.width;
    let h = fm.height;
    let get = |x: isize, y: isize| -> bool {
        if x < 0 || y < 0 || x >= w as isize || y >= h as isize {
            false
        } else {
            fm.mask[y as usize * w + x as usize]
        }
    };

    let mut start: Option<(isize, isize)> = None;
    'outer: for y in 0..h as isize {
        for x in 0..w as isize {
            if get(x, y) {
                start = Some((x, y));
                break 'outer;
            }
        }
    }
    let Some((sx, sy)) = start else {
        return Vec::new();
    };

    // 8-connected Moore neighborhood clockwise: E, SE, S, SW, W, NW, N, NE
    const DIRS: [(isize, isize); 8] = [
        (1, 0),
        (1, 1),
        (0, 1),
        (-1, 1),
        (-1, 0),
        (-1, -1),
        (0, -1),
        (1, -1),
    ];

    let mut contour = vec![(sx, sy)];
    let mut cx = sx;
    let mut cy = sy;
    let mut back_dir = 4usize; // entered from West
    let max_steps = (w * h * 2).max(256);

    for _ in 0..max_steps {
        let mut found = None;
        for step in 1..=8 {
            let d = (back_dir + step) % 8;
            let nx = cx + DIRS[d].0;
            let ny = cy + DIRS[d].1;
            if get(nx, ny) {
                found = Some((nx, ny, d));
                break;
            }
        }
        let Some((nx, ny, d)) = found else {
            break;
        };
        if nx == sx && ny == sy && contour.len() > 2 {
            break;
        }
        contour.push((nx, ny));
        cx = nx;
        cy = ny;
        back_dir = (d + 4) % 8;
    }

    if contour.len() < 3 {
        return Vec::new();
    }

    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for &(x, y) in &contour {
        min_x = min_x.min(x as f32);
        min_y = min_y.min(y as f32);
        max_x = max_x.max(x as f32);
        max_y = max_y.max(y as f32);
    }
    let span = (max_x - min_x).max(max_y - min_y).max(1.0);
    let mid_x = (min_x + max_x) * 0.5;
    let mid_y = (min_y + max_y) * 0.5;

    // Flip Y so top of image is +Y in Forma-Pipe 2D plane (XY)
    let norm_pts: Vec<[f32; 2]> = contour
        .into_iter()
        .map(|(x, y)| [(x as f32 - mid_x) / span, (mid_y - y as f32) / span])
        .collect();
    refine_contour_points(norm_pts, eps)
}

fn resample_mask_to_bbox(fm: &ReferenceMask, size: usize) -> Vec<bool> {
    let w = fm.width;
    let h = fm.height;
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0usize;
    let mut max_y = 0usize;
    let mut any = false;
    for y in 0..h {
        for x in 0..w {
            if fm.mask[y * w + x] {
                any = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    let mut out = vec![false; size * size];
    if !any {
        return out;
    }
    let bw = (max_x - min_x + 1) as f32;
    let bh = (max_y - min_y + 1) as f32;
    for oy in 0..size {
        let sy = (min_y as f32 + (oy as f32 + 0.5) / size as f32 * bh) as usize;
        let sy = sy.min(h - 1);
        for ox in 0..size {
            let sx = (min_x as f32 + (ox as f32 + 0.5) / size as f32 * bw) as usize;
            let sx = sx.min(w - 1);
            out[oy * size + ox] = fm.mask[sy * w + sx];
        }
    }
    out
}

pub fn compare_reference_masks(
    ref_fm: &ReferenceMask,
    ref_m: &ReferenceMetrics,
    cand_fm: &ReferenceMask,
    cand_m: &ReferenceMetrics,
) -> Value {
    let a = resample_mask_to_bbox(ref_fm, COMPARE_DIM);
    let b = resample_mask_to_bbox(cand_fm, COMPARE_DIM);
    let mut inter = 0usize;
    let mut union = 0usize;
    for (x, y) in a.iter().zip(b.iter()) {
        if *x || *y {
            union += 1;
            if *x && *y {
                inter += 1;
            }
        }
    }
    let iou = if union > 0 {
        inter as f32 / union as f32
    } else {
        0.0
    };
    let aspect_delta = cand_m.aspect_ratio - ref_m.aspect_ratio;
    let fill_delta = cand_m.fill_ratio - ref_m.fill_ratio;
    let q_names = ["topLeft", "topRight", "bottomLeft", "bottomRight"];
    let mut q_deltas = serde_json::Map::new();
    let mut critique = Vec::new();

    if aspect_delta.abs() > 0.12 {
        critique.push(if aspect_delta > 0.0 {
            format!("Candidate is too wide vs reference (aspect delta {:+.2}).", aspect_delta)
        } else {
            format!("Candidate is too tall vs reference (aspect delta {:+.2}).", aspect_delta)
        });
    }
    if fill_delta.abs() > 0.10 {
        critique.push(if fill_delta > 0.0 {
            format!("Candidate silhouette is too solid/bulky (fill delta {:+.2}).", fill_delta)
        } else {
            format!("Candidate silhouette is too sparse/thin (fill delta {:+.2}).", fill_delta)
        });
    }
    for i in 0..4 {
        let d = cand_m.quadrants[i] - ref_m.quadrants[i];
        q_deltas.insert(q_names[i].to_string(), json!((d * 1000.0).round() / 1000.0));
        if d.abs() > 0.14 {
            critique.push(format!(
                "Quadrant {} differs by {:+.2} ({}).",
                q_names[i],
                d,
                if d > 0.0 { "too full" } else { "too empty" }
            ));
        }
    }
    if iou >= 0.85 && critique.is_empty() {
        critique.push("Silhouette closely matches reference (IoU >= 0.85).".to_string());
    }

    json!({
        "silhouetteIoU": (iou * 1000.0).round() / 1000.0,
        "aspectRatioDelta": (aspect_delta * 1000.0).round() / 1000.0,
        "fillRatioDelta": (fill_delta * 1000.0).round() / 1000.0,
        "quadrantDelta": q_deltas,
        "critique": critique,
    })
}

pub fn analyze_dynamic_image(dyn_img: &DynamicImage, label: &str) -> Value {
    let (rgba, fm) = build_foreground_mask(dyn_img, WORK_DIM);
    let m = compute_metrics(&rgba, &fm);
    let palette = extract_dominant_palette(&rgba, &fm, 5);
    let contour = trace_outer_contour(&fm, 0.0018);
    let forma_poly = contour
        .iter()
        .map(|[x, y]| format!("({x:.3},{y:.3})"))
        .collect::<Vec<_>>()
        .join(",");

    let r3 = |v: f32| (v * 1000.0).round() / 1000.0;
    let sym_label = if m.symmetry_x >= 0.85 {
        "symmetric_lr"
    } else {
        "asymmetric_lr"
    };
    let orientation_hint = if m.horiz_vs_vert_edges > 1.25 {
        "mostly_horizontal_edges"
    } else if m.horiz_vs_vert_edges < 0.8 {
        "mostly_vertical_edges"
    } else {
        "balanced_or_curved_edges"
    };

    json!({
        "ok": true,
        "source": label,
        "dimensions": [dyn_img.width(), dyn_img.height()],
        "backgroundRgb": fm.bg_rgb,
        "usedAlphaMask": fm.used_alpha,
        "bbox": m.bbox.map(r3),
        "aspectRatio": r3(m.aspect_ratio),
        "fillRatio": r3(m.fill_ratio),
        "areaFraction": r3(m.area_fraction),
        "centroid": m.centroid.map(r3),
        "symmetryX": r3(m.symmetry_x),
        "symmetryY": r3(m.symmetry_y),
        "symmetryLabel": sym_label,
        "quadrantOccupancy": {
            "topLeft": r3(m.quadrants[0]),
            "topRight": r3(m.quadrants[1]),
            "bottomLeft": r3(m.quadrants[2]),
            "bottomRight": r3(m.quadrants[3]),
        },
        "edgeDensity": r3(m.edge_density),
        "horizVsVertEdges": r3(m.horiz_vs_vert_edges),
        "orientationHint": orientation_hint,
        "palette": palette,
        "contourPointCount": contour.len(),
        "contourPoints": contour,
        "formaHint": format!("shape = extrude2d([{forma_poly}], 0.0, 0.02)"),
    })
}

pub fn execute_analyze_reference_action(workspace_dir: &str, args: &Value) -> Value {
    let raw_in = args
        .get("inputPath")
        .or_else(|| args.get("referencePath"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let Some(rel_in) = raw_in else {
        return json!({
            "ok": false,
            "error": "[CHECK] analyze_reference requires 'inputPath' (workspace-relative PNG/JPEG/WebP)."
        });
    };
    let in_path = match crate::tool::path_guard::resolve_isolated_path(workspace_dir, rel_in) {
        Ok(p) => p,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let img = match image::open(&in_path) {
        Ok(i) => i,
        Err(e) => {
            return json!({
                "ok": false,
                "error": format!("[CHECK] Failed decoding image '{}': {e}", rel_in)
            })
        }
    };

    let mut report = analyze_dynamic_image(&img, rel_in);

    if let Some(rel_cmp) = args
        .get("comparePath")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let cmp_path = match crate::tool::path_guard::resolve_isolated_path(workspace_dir, rel_cmp)
        {
            Ok(p) => p,
            Err(e) => return json!({ "ok": false, "error": e }),
        };
        let cmp_img = match image::open(&cmp_path) {
            Ok(i) => i,
            Err(e) => {
                return json!({
                    "ok": false,
                    "error": format!("[CHECK] Failed decoding compare image '{}': {e}", rel_cmp)
                })
            }
        };
        let (r_rgba, r_fm) = build_foreground_mask(&img, WORK_DIM);
        let r_m = compute_metrics(&r_rgba, &r_fm);
        let (c_rgba, c_fm) = build_foreground_mask(&cmp_img, WORK_DIM);
        let c_m = compute_metrics(&c_rgba, &c_fm);
        let cmp = compare_reference_masks(&r_fm, &r_m, &c_fm, &c_m);
        if let Some(obj) = report.as_object_mut() {
            obj.insert("comparison".to_string(), cmp);
        }
    }

    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    fn make_l_shape_sketch() -> DynamicImage {
        let mut img = RgbaImage::from_pixel(200, 140, Rgba([96, 96, 96, 255]));
        for y in 20..120 {
            for x in 20..180 {
                let dx = x as f32 - 180.0;
                let dy = y as f32 - 120.0;
                if dx * dx + dy * dy <= 70.0 * 70.0 {
                    continue;
                }
                img.put_pixel(x, y, Rgba([250, 250, 250, 255]));
            }
        }
        DynamicImage::ImageRgba8(img)
    }

    #[test]
    fn analyzes_asymmetric_l_shape_and_palette() {
        let sketch = make_l_shape_sketch();
        let report = analyze_dynamic_image(&sketch, "l_sketch.png");
        assert_eq!(report["ok"], true);
        assert!(report["symmetryX"].as_f64().unwrap() < 0.85, "L-shape must be asymmetric");
        let br = report["quadrantOccupancy"]["bottomRight"].as_f64().unwrap();
        let tl = report["quadrantOccupancy"]["topLeft"].as_f64().unwrap();
        assert!(br + 0.35 < tl, "bottomRight cutout should be much emptier than topLeft ({br} vs {tl})");
        assert!(report["contourPointCount"].as_u64().unwrap() >= 8);
        let top_rgb = report["palette"][0]["rgb"].as_array().unwrap();
        assert!(top_rgb[0].as_f64().unwrap() >= 0.95 && top_rgb[1].as_f64().unwrap() >= 0.95);
    }

    #[test]
    fn blind_compare_identical_and_real_user_images() {
        let sketch = make_l_shape_sketch();
        let (rgba1, fm1) = build_foreground_mask(&sketch, WORK_DIM);
        let m1 = compute_metrics(&rgba1, &fm1);
        let self_cmp = compare_reference_masks(&fm1, &m1, &fm1, &m1);
        assert!((self_cmp["silhouetteIoU"].as_f64().unwrap() - 1.0).abs() < 0.001);

        let user_l = std::path::Path::new(r"C:\Users\AMD\.gemini\antigravity\brain\f2e86698-5818-42b3-9095-2479720752cb\.user_uploaded\media_1798021103981_cfb68bf6.png");
        if user_l.is_file() {
            let img = image::open(user_l).unwrap();
            let rep = analyze_dynamic_image(&img, "user_l_sketch.png");
            println!("BLIND_TEST_L_SKETCH: {}", serde_json::to_string_pretty(&rep).unwrap());
            assert!(rep["quadrantOccupancy"]["bottomRight"].as_f64().unwrap() < 0.45);
        }

        let user_chair = std::path::Path::new(r"C:\Users\AMD\.gemini\antigravity\brain\f2e86698-5818-42b3-9095-2479720752cb\.user_uploaded\media_1798021263509_cd530a3d.jpg");
        let rendered_chair = std::path::Path::new(r"C:\Users\AMD\.gemini\antigravity\brain\f2e86698-5818-42b3-9095-2479720752cb\chitose_chair_hero.png");
        if user_chair.is_file() && rendered_chair.is_file() {
            let ref_img = image::open(user_chair).unwrap();
            let cand_img = image::open(rendered_chair).unwrap();
            let mut rep = analyze_dynamic_image(&ref_img, "user_chitose_photo.jpg");
            let (r_rgba, r_fm) = build_foreground_mask(&ref_img, WORK_DIM);
            let r_m = compute_metrics(&r_rgba, &r_fm);
            let (c_rgba, c_fm) = build_foreground_mask(&cand_img, WORK_DIM);
            let c_m = compute_metrics(&c_rgba, &c_fm);
            let cmp = compare_reference_masks(&r_fm, &r_m, &c_fm, &c_m);
            rep.as_object_mut().unwrap().insert("comparison".into(), cmp);
            println!("BLIND_TEST_CHITOSE_PHOTO: {}", serde_json::to_string_pretty(&rep).unwrap());
            assert!(rep["contourPointCount"].as_u64().unwrap() >= 8);
            assert!(rep["palette"].as_array().unwrap().len() >= 2);
        }
    }
}
