//! Dev-only objective style fidelity evaluator (Prompt 35 Batch D).
//!
//! Reads ANY rendered character PNG (or evaluates a `.forma` file headlessly via `aetheria-render`)
//! and compares feature-level metrics against ANY `*.style-target.json` (`aetheria.style-target/v1`),
//! outputting structured JSON (with deterministic LLM-actionable delta hints) and an optional
//! side-by-side `render | reference` PNG.

use aetheria_render::camera::Camera3D;
use aetheria_render::oklab::{srgb_u8_to_oklab, Oklab};
use aetheria_render::parametric::forma_bridge::{poly_mesh_to_mesh_data, FormaSceneSession};
use aetheria_render::renderer::{DrawItem, DrawKind, RenderProfile, RigRenderer};
use aetheria_render::schema::{derive_cel_shadow, parse_strict_hex_rgb};
use glam::{Mat4, Vec3};
use image::{imageops, DynamicImage, Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct StyleTargetLine {
    pub ink_hex: Option<String>,
    pub width_frac_of_figure_height: Option<f32>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct StyleTargetShading {
    pub bands: Option<u32>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct StyleTargetProportions {
    pub adult_head_to_body: Option<[f32; 2]>,
    pub chibi_head_to_body: Option<[f32; 2]>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct StyleTargetFace {
    pub iris_diameter_over_face_width: Option<[f32; 2]>,
    pub iris_aspect_w_over_h: Option<[f32; 2]>,
    pub highlights: Option<u32>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct StyleTargetSpec {
    pub schema: String,
    #[serde(default)]
    pub reference: Option<String>,
    #[serde(default)]
    pub line: Option<StyleTargetLine>,
    #[serde(default)]
    pub shading: Option<StyleTargetShading>,
    #[serde(default)]
    pub palette_slots: BTreeMap<String, String>,
    #[serde(default)]
    pub proportions: Option<StyleTargetProportions>,
    #[serde(default)]
    pub face: Option<StyleTargetFace>,
}

#[derive(Debug, Clone, Serialize)]
struct FaceMeasured {
    iris_diameter_over_face_width: f32,
    iris_aspect_w_over_h: f32,
    highlights: usize,
    ink_rgb: [f32; 3],
}

#[derive(Debug, Clone, Serialize)]
struct FidelityReport {
    render_path: String,
    target_path: String,
    figure_bbox_px: [u32; 4],
    figure_height_px: u32,
    palette_mean_de: Option<f32>,
    palette_slot_de: BTreeMap<String, f32>,
    line_ink_hex: Option<String>,
    line_ink_de: Option<f32>,
    line_width_px_median: Option<f32>,
    line_width_frac: Option<f32>,
    shading_bands: u32,
    head_to_body: Option<f32>,
    face: Option<FaceMeasured>,
    llm_deltas: Vec<String>,
}

fn oklab_de100(a: Oklab, b: Oklab) -> f32 {
    let dl = a.l - b.l;
    let da = a.a - b.a;
    let db = a.b - b.b;
    (dl * dl + da * da + db * db).sqrt() * 100.0
}

fn hex_to_u8(hex: &str) -> Option<[u8; 3]> {
    let rgb = parse_strict_hex_rgb(hex).ok()?;
    Some([
        (rgb[0] * 255.0).round() as u8,
        (rgb[1] * 255.0).round() as u8,
        (rgb[2] * 255.0).round() as u8,
    ])
}

fn u8_to_hex(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

fn estimate_bg_oklab(img: &RgbaImage) -> Oklab {
    let (w, h) = img.dimensions();
    let corners = [
        img.get_pixel(0, 0).0,
        img.get_pixel(w.saturating_sub(1), 0).0,
        img.get_pixel(0, h.saturating_sub(1)).0,
        img.get_pixel(w.saturating_sub(1), h.saturating_sub(1)).0,
    ];
    let mut sum = [0.0f32; 3];
    for c in corners {
        let lab = srgb_u8_to_oklab([c[0], c[1], c[2]]);
        sum[0] += lab.l;
        sum[1] += lab.a;
        sum[2] += lab.b;
    }
    Oklab::new(sum[0] * 0.25, sum[1] * 0.25, sum[2] * 0.25)
}

fn kmeans_oklab(samples: &[Oklab], k: usize) -> Vec<(Oklab, usize)> {
    if samples.is_empty() || k == 0 {
        return Vec::new();
    }
    let k = k.min(samples.len());
    // Deterministic farthest-first seeding
    let mut centers = Vec::with_capacity(k);
    centers.push(samples[0]);
    for _ in 1..k {
        let mut best_idx = 0usize;
        let mut best_d = -1.0f32;
        for (i, &s) in samples.iter().enumerate() {
            let min_d = centers
                .iter()
                .map(|&c| {
                    let dl = s.l - c.l;
                    let da = s.a - c.a;
                    let db = s.b - c.b;
                    dl * dl + da * da + db * db
                })
                .fold(f32::INFINITY, f32::min);
            if min_d > best_d {
                best_d = min_d;
                best_idx = i;
            }
        }
        centers.push(samples[best_idx]);
    }

    let mut counts = vec![0usize; k];
    for _ in 0..16 {
        let mut acc = vec![[0.0f64; 3]; k];
        counts.fill(0);
        for &s in samples {
            let mut bi = 0usize;
            let mut bd = f32::INFINITY;
            for (ci, &c) in centers.iter().enumerate() {
                let dl = s.l - c.l;
                let da = s.a - c.a;
                let db = s.b - c.b;
                let d = dl * dl + da * da + db * db;
                if d < bd {
                    bd = d;
                    bi = ci;
                }
            }
            acc[bi][0] += s.l as f64;
            acc[bi][1] += s.a as f64;
            acc[bi][2] += s.b as f64;
            counts[bi] += 1;
        }
        for ci in 0..k {
            if counts[ci] > 0 {
                let n = counts[ci] as f64;
                centers[ci] = Oklab::new(
                    (acc[ci][0] / n) as f32,
                    (acc[ci][1] / n) as f32,
                    (acc[ci][2] / n) as f32,
                );
            }
        }
    }

    let mut out: Vec<(Oklab, usize)> = centers.into_iter().zip(counts).filter(|(_, c)| *c > 0).collect();
    out.sort_by(|a, b| b.1.cmp(&a.1));
    out
}

fn count_luminance_bands(l_values: &[f32]) -> u32 {
    if l_values.len() < 32 {
        return 1;
    }
    const BINS: usize = 32;
    let mut hist = [0.0f32; BINS];
    for &l in l_values {
        let idx = ((l.clamp(0.0, 0.9999)) * BINS as f32) as usize;
        hist[idx] += 1.0;
    }
    let total: f32 = hist.iter().sum();
    if total <= 0.0 {
        return 1;
    }
    // Gentle 3-tap smoothing to avoid noise peaks
    let mut smooth = [0.0f32; BINS];
    for i in 0..BINS {
        let prev = if i > 0 { hist[i - 1] } else { hist[i] };
        let next = if i + 1 < BINS { hist[i + 1] } else { hist[i] };
        smooth[i] = (prev * 0.25 + hist[i] * 0.50 + next * 0.25) / total;
    }
    let mut peaks = Vec::new();
    for i in 0..BINS {
        let v = smooth[i];
        if v < 0.035 {
            continue;
        }
        let left_ok = i == 0 || v >= smooth[i - 1];
        let right_ok = i + 1 == BINS || v > smooth[i + 1];
        if left_ok && right_ok {
            if let Some(&last_i) = peaks.last() {
                // Require separation >= 2 bins (~0.062 OKLab L*)
                if i - last_i < 2 {
                    if smooth[i] > smooth[last_i] {
                        *peaks.last_mut().unwrap() = i;
                    }
                    continue;
                }
            }
            peaks.push(i);
        }
    }
    (peaks.len() as u32).max(1)
}

fn measure_face_png(path: &Path, iris_hex: Option<&str>, ink_hex: Option<&str>) -> Result<FaceMeasured, String> {
    let img = image::open(path)
        .map_err(|e| format!("failed to open face png {}: {e}", path.display()))?
        .to_rgba8();
    let (w, h) = img.dimensions();
    let size = w.min(h);
    let iris_target = iris_hex.and_then(hex_to_u8).unwrap_or([47, 111, 208]);
    let ink_target = ink_hex.and_then(hex_to_u8).unwrap_or([42, 32, 28]);

    let ir_t = iris_target[0] as f32;
    let ig_t = iris_target[1] as f32;
    let ib_t = iris_target[2] as f32;
    let t_mean = (ir_t + ig_t + ib_t) / 3.0;
    let tv = [ir_t - t_mean, ig_t - t_mean, ib_t - t_mean];
    let t_norm = (tv[0] * tv[0] + tv[1] * tv[1] + tv[2] * tv[2]).sqrt().max(1e-3);

    let x0 = (w as f32 * 0.16) as u32;
    let x1 = (w as f32 * 0.49) as u32;
    let y0 = (h as f32 * 0.34) as u32;
    let y1 = (h as f32 * 0.72) as u32;

    let mut min_ix = w;
    let mut max_ix = 0u32;
    let mut min_iy = h;
    let mut max_iy = 0u32;
    let mut ink_sum = [0.0f32; 3];
    let mut ink_cnt = 0usize;

    for y in y0..y1 {
        for x in x0..x1 {
            let p = img.get_pixel(x, y).0;
            if p[3] < 180 {
                continue;
            }
            let (r, g, b) = (p[0], p[1], p[2]);
            let luma = r as f32 * 0.299 + g as f32 * 0.587 + b as f32 * 0.114;
            let chroma = (r.max(g).max(b) - r.min(g).min(b)) as f32;
            let dist_iris = ((r as f32 - ir_t).powi(2)
                + (g as f32 - ig_t).powi(2)
                + (b as f32 - ib_t).powi(2))
            .sqrt();
            let dist_ink = ((r as f32 - ink_target[0] as f32).powi(2)
                + (g as f32 - ink_target[1] as f32).powi(2)
                + (b as f32 - ink_target[2] as f32).powi(2))
            .sqrt();
            let p_mean = (r as f32 + g as f32 + b as f32) / 3.0;
            let pv = [r as f32 - p_mean, g as f32 - p_mean, b as f32 - p_mean];
            let p_norm = (pv[0] * pv[0] + pv[1] * pv[1] + pv[2] * pv[2]).sqrt().max(1e-3);
            let hue_cos = (pv[0] * tv[0] + pv[1] * tv[1] + pv[2] * tv[2]) / (p_norm * t_norm);
            if chroma > 32.0 && hue_cos > 0.85 && dist_iris < 72.0 && dist_ink > 48.0 {
                min_ix = min_ix.min(x);
                max_ix = max_ix.max(x);
                min_iy = min_iy.min(y);
                max_iy = max_iy.max(y);
            }
            if luma < 72.0 && y < (h as f32 * 0.52) as u32 {
                ink_sum[0] += r as f32;
                ink_sum[1] += g as f32;
                ink_sum[2] += b as f32;
                ink_cnt += 1;
            }
        }
    }

    let iris_w = if max_ix >= min_ix {
        (max_ix - min_ix + 1) as f32
    } else {
        0.0
    };
    let iris_h = if max_iy >= min_iy {
        (max_iy - min_iy + 1) as f32
    } else {
        0.0
    };
    let iris_diam_over_face = ((iris_w + iris_h) * 0.5) / size.max(1) as f32;
    let iris_aspect = if iris_h > 0.0 { iris_w / iris_h } else { 0.0 };

    let mut hl_blobs = 0usize;
    if iris_w > 4.0 && iris_h > 4.0 {
        let cx = (min_ix + max_ix) as f32 * 0.5;
        let cy = (min_iy + max_iy) as f32 * 0.5;
        let rx = (iris_w * 0.46).max(1.0);
        let ry = (iris_h * 0.46).max(1.0);
        let bw = (max_ix - min_ix + 1) as usize;
        let bh = (max_iy - min_iy + 1) as usize;
        let mut mask = vec![false; bw * bh];
        for ly in 0..bh {
            for lx in 0..bw {
                let gx = min_ix + lx as u32;
                let gy = min_iy + ly as u32;
                let dx = (gx as f32 - cx) / rx;
                let dy = (gy as f32 - cy) / ry;
                if dx * dx + dy * dy <= 0.88 {
                    let p = img.get_pixel(gx, gy).0;
                    if p[0] > 235 && p[1] > 235 && p[2] > 235 && p[3] > 200 {
                        mask[ly * bw + lx] = true;
                    }
                }
            }
        }
        let mut visited = vec![false; bw * bh];
        for ly in 0..bh {
            for lx in 0..bw {
                let start = ly * bw + lx;
                if !mask[start] || visited[start] {
                    continue;
                }
                let mut stack = vec![(lx, ly)];
                visited[start] = true;
                let mut area = 0usize;
                while let Some((px, py)) = stack.pop() {
                    area += 1;
                    for (dx, dy) in [(-1isize, 0), (1, 0), (0, -1), (0, 1)] {
                        let nx = px as isize + dx;
                        let ny = py as isize + dy;
                        if nx >= 0 && ny >= 0 && (nx as usize) < bw && (ny as usize) < bh {
                            let ni = ny as usize * bw + nx as usize;
                            if mask[ni] && !visited[ni] {
                                visited[ni] = true;
                                stack.push((nx as usize, ny as usize));
                            }
                        }
                    }
                }
                if area >= 6 {
                    hl_blobs += 1;
                }
            }
        }
    }

    let ink_rgb = if ink_cnt > 0 {
        [
            ink_sum[0] / ink_cnt as f32,
            ink_sum[1] / ink_cnt as f32,
            ink_sum[2] / ink_cnt as f32,
        ]
    } else {
        [0.0; 3]
    };

    Ok(FaceMeasured {
        iris_diameter_over_face_width: iris_diam_over_face,
        iris_aspect_w_over_h: iris_aspect,
        highlights: hl_blobs,
        ink_rgb,
    })
}

fn evaluate_image(
    render_img: &RgbaImage,
    render_path: &str,
    target_path: &str,
    target: &StyleTargetSpec,
    head_to_body: Option<f32>,
    face_png: Option<&Path>,
) -> Result<FidelityReport, String> {
    let (w, h) = render_img.dimensions();
    let bg_lab = estimate_bg_oklab(render_img);

    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut fg_mask = vec![false; (w * h) as usize];
    let mut fg_labs = Vec::new();
    let mut fg_dark_candidates: Vec<(f32, [u8; 3])> = Vec::new();

    for y in 0..h {
        for x in 0..w {
            let p = render_img.get_pixel(x, y).0;
            if p[3] < 128 {
                continue;
            }
            let lab = srgb_u8_to_oklab([p[0], p[1], p[2]]);
            if oklab_de100(lab, bg_lab) > 4.0 {
                let idx = (y * w + x) as usize;
                fg_mask[idx] = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
                if (x + y) % 2 == 0 {
                    fg_labs.push(lab);
                }
                if lab.l < 0.40 {
                    fg_dark_candidates.push((lab.l, [p[0], p[1], p[2]]));
                }
            }
        }
    }

    let figure_height_px = if max_y >= min_y {
        max_y - min_y + 1
    } else {
        0
    };
    let figure_bbox_px = if max_x >= min_x && max_y >= min_y {
        [min_x, min_y, max_x, max_y]
    } else {
        [0, 0, 0, 0]
    };

    // 1. Line ink color: prefer foreground silhouette-bordering dark pixels (immune to dark hair/cloth fills),
    // falling back to the darkest 1.5% of all foreground pixels when no clean backdrop silhouette exists.
    let mut silhouette_ink_candidates: Vec<(f32, [u8; 3])> = Vec::new();
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let idx = (y * w + x) as usize;
            if !fg_mask[idx] {
                continue;
            }
            let touches_bg = !fg_mask[((y - 1) * w + x) as usize]
                || !fg_mask[((y + 1) * w + x) as usize]
                || !fg_mask[(y * w + (x - 1)) as usize]
                || !fg_mask[(y * w + (x + 1)) as usize];
            if touches_bg {
                let p = render_img.get_pixel(x, y).0;
                let lab = srgb_u8_to_oklab([p[0], p[1], p[2]]);
                if lab.l < 0.42 {
                    silhouette_ink_candidates.push((lab.l, [p[0], p[1], p[2]]));
                }
            }
        }
    }

    let use_sil = silhouette_ink_candidates.len() >= 32;
    let ink_source: &mut Vec<(f32, [u8; 3])> = if use_sil {
        &mut silhouette_ink_candidates
    } else {
        &mut fg_dark_candidates
    };
    ink_source.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let fg_count = fg_mask.iter().filter(|&&b| b).count().max(1);
    let ink_take = if use_sil {
        ink_source.len()
    } else {
        ((fg_count as f32 * 0.015).round() as usize)
            .max(16)
            .min(ink_source.len())
    };
    let (line_ink_hex, line_ink_de, ink_med_lab) = if ink_take > 0 {
        let slice = &ink_source[..ink_take];
        let mut rs: Vec<u8> = slice.iter().map(|(_, rgb)| rgb[0]).collect();
        let mut gs: Vec<u8> = slice.iter().map(|(_, rgb)| rgb[1]).collect();
        let mut bs: Vec<u8> = slice.iter().map(|(_, rgb)| rgb[2]).collect();
        rs.sort_unstable();
        gs.sort_unstable();
        bs.sort_unstable();
        let med = [rs[rs.len() / 2], gs[gs.len() / 2], bs[bs.len() / 2]];
        let med_lab = srgb_u8_to_oklab(med);
        let de = target
            .line
            .as_ref()
            .and_then(|l| l.ink_hex.as_deref())
            .and_then(hex_to_u8)
            .map(|t_rgb| oklab_de100(med_lab, srgb_u8_to_oklab(t_rgb)));
        (Some(u8_to_hex(med)), de, Some(med_lab))
    } else {
        (None, None, None)
    };
    let ink_l_thresh = ink_med_lab.map(|m| (m.l + 0.08).min(0.38)).unwrap_or(0.25);

    // Line width from short ink-colored runs (<= 12px)
    let mut run_widths: Vec<u32> = Vec::new();
    if figure_height_px > 4 {
        let is_ink = |x: u32, y: u32| -> bool {
            if !fg_mask[(y * w + x) as usize] {
                return false;
            }
            let p = render_img.get_pixel(x, y).0;
            let lab = srgb_u8_to_oklab([p[0], p[1], p[2]]);
            if let Some(m) = ink_med_lab {
                oklab_de100(lab, m) < 8.0
            } else {
                lab.l <= ink_l_thresh
            }
        };
        for y in min_y..=max_y {
            let mut x = min_x;
            while x <= max_x {
                if is_ink(x, y) {
                    let start = x;
                    while x <= max_x && is_ink(x, y) {
                        x += 1;
                    }
                    let len = x - start;
                    if (1..=12).contains(&len) {
                        run_widths.push(len);
                    }
                } else {
                    x += 1;
                }
            }
        }
    }
    let (line_width_px_median, line_width_frac) = if !run_widths.is_empty() && figure_height_px > 0 {
        run_widths.sort_unstable();
        let med = run_widths[run_widths.len() / 2] as f32;
        (Some(med), Some(med / figure_height_px as f32))
    } else {
        (None, None)
    };

    // 2. Palette k-means in OKLab on non-ink foreground pixels
    let non_ink_labs: Vec<Oklab> = fg_labs
        .iter()
        .copied()
        .filter(|lab| lab.l > ink_l_thresh)
        .collect();
    let k = target.palette_slots.len().clamp(6, 12);
    let clusters = kmeans_oklab(&non_ink_labs, k);
    let mut palette_slot_de = BTreeMap::new();
    for (slot, hex) in &target.palette_slots {
        if let Some(rgb) = hex_to_u8(hex) {
            let t_lab = srgb_u8_to_oklab(rgb);
            if let Some(min_de) = clusters
                .iter()
                .map(|(c, _)| oklab_de100(*c, t_lab))
                .fold(None, |acc: Option<f32>, d| Some(acc.map_or(d, |a| a.min(d))))
            {
                palette_slot_de.insert(slot.clone(), (min_de * 100.0).round() / 100.0);
            }
        }
    }
    let palette_mean_de = if !palette_slot_de.is_empty() {
        let sum: f32 = palette_slot_de.values().sum();
        Some(((sum / palette_slot_de.len() as f32) * 100.0).round() / 100.0)
    } else {
        None
    };

    // 3. Shading bands on the largest chromatic foreground region (or closest to primary slot)
    let primary_chroma_center = clusters
        .iter()
        .find(|(c, _)| c.chroma() > 0.04)
        .or_else(|| clusters.first())
        .map(|(c, _)| *c);
    let mut region_l = Vec::new();
    if let Some(center) = primary_chroma_center {
        let c_norm = center.chroma().max(1e-4);
        let (ca, cb) = (center.a / c_norm, center.b / c_norm);
        for &lab in &non_ink_labs {
            let ch = lab.chroma();
            if ch > 0.025 {
                let hue_dot = (lab.a * ca + lab.b * cb) / ch;
                if hue_dot > 0.80 {
                    region_l.push(lab.l);
                }
            }
        }
    }
    let shading_bands = count_luminance_bands(&region_l);

    // 4. Optional face measurement
    let face = if let Some(fp) = face_png {
        let iris_hex = target.palette_slots.get("eye_iris").map(String::as_str);
        let ink_hex = target.line.as_ref().and_then(|l| l.ink_hex.as_deref());
        Some(measure_face_png(fp, iris_hex, ink_hex)?)
    } else {
        None
    };

    // 5. Deterministic LLM-actionable delta hints
    let mut llm_deltas = Vec::new();
    if let Some(ref line_t) = target.line {
        if let (Some(de), Some(ref got_hex), Some(ref want_hex)) =
            (line_ink_de, &line_ink_hex, &line_t.ink_hex)
        {
            if de > 10.0 {
                llm_deltas.push(format!(
                    "line_ink: dE {de:.1} ({got_hex} vs {want_hex}) -> set nprV3Settings.outlineInkHex {want_hex}"
                ));
            }
        }
        if let (Some(got_w), Some(want_w)) = (line_width_frac, line_t.width_frac_of_figure_height) {
            if want_w > 0.0 {
                let ratio = got_w / want_w;
                if ratio > 1.35 || ratio < 0.65 {
                    let suggested = (1.0 / ratio).clamp(0.4, 2.5);
                    let dir = if ratio > 1.0 { "terlalu tebal" } else { "terlalu tipis" };
                    llm_deltas.push(format!(
                        "line_width: x{ratio:.2} {dir} ({got_w:.4} vs {want_w:.4}) -> set nprV3Settings.outlineWidthPx {suggested:.2}"
                    ));
                }
            }
        }
    }
    if let Some(want_bands) = target.shading.as_ref().and_then(|s| s.bands) {
        if shading_bands != want_bands {
            llm_deltas.push(format!(
                "shading_bands: {shading_bands} vs target {want_bands} -> set nprV3Settings.shadeSteps {want_bands}"
            ));
        }
    }
    let mut worst_slots: Vec<(&String, &f32)> = palette_slot_de.iter().collect();
    worst_slots.sort_by(|a, b| b.1.partial_cmp(a.1).unwrap_or(std::cmp::Ordering::Equal));
    for (slot, &de) in worst_slots.into_iter().take(3) {
        if de > 12.0 {
            if let Some(hex) = target.palette_slots.get(slot) {
                llm_deltas.push(format!(
                    "palette.{slot}: dE {de:.1} -> align palette.{slot} toward {hex}"
                ));
            }
        }
    }
    if let (Some(htb), Some(ref prop_t)) = (head_to_body, &target.proportions) {
        let in_adult = prop_t
            .adult_head_to_body
            .map(|[lo, hi]| (lo..=hi).contains(&htb))
            .unwrap_or(false);
        let in_chibi = prop_t
            .chibi_head_to_body
            .map(|[lo, hi]| (lo..=hi).contains(&htb))
            .unwrap_or(false);
        if !in_adult && !in_chibi {
            if let Some([lo, hi]) = prop_t.adult_head_to_body.or(prop_t.chibi_head_to_body) {
                llm_deltas.push(format!(
                    "proportions.head_to_body: {htb:.2} outside [{lo:.1}, {hi:.1}] -> set proportionsOverride.headToBody {:.2}",
                    (lo + hi) * 0.5
                ));
            }
        }
    }
    if let (Some(ref fm), Some(ref ft)) = (&face, &target.face) {
        if let Some([lo, hi]) = ft.iris_diameter_over_face_width {
            if !(lo..=hi).contains(&fm.iris_diameter_over_face_width) {
                llm_deltas.push(format!(
                    "face.iris_diameter_over_face_width: {:.3} outside [{lo:.2}, {hi:.2}] -> adjust faceStyle.irisRatio/eyeWidthFrac",
                    fm.iris_diameter_over_face_width
                ));
            }
        }
        if let Some([lo, hi]) = ft.iris_aspect_w_over_h {
            if !(lo..=hi).contains(&fm.iris_aspect_w_over_h) {
                llm_deltas.push(format!(
                    "face.iris_aspect_w_over_h: {:.2} outside [{lo:.2}, {hi:.2}] -> match faceStyle.eyeWidthFrac and eyeHeightFrac",
                    fm.iris_aspect_w_over_h
                ));
            }
        }
        if let Some(want_hl) = ft.highlights {
            if fm.highlights != want_hl as usize {
                llm_deltas.push(format!(
                    "face.highlights: {} vs target {want_hl} -> set faceStyle.highlightCount {want_hl}",
                    fm.highlights
                ));
            }
        }
    }

    Ok(FidelityReport {
        render_path: render_path.to_string(),
        target_path: target_path.to_string(),
        figure_bbox_px,
        figure_height_px,
        palette_mean_de,
        palette_slot_de,
        line_ink_hex,
        line_ink_de: line_ink_de.map(|v| (v * 100.0).round() / 100.0),
        line_width_px_median,
        line_width_frac: line_width_frac.map(|v| (v * 100000.0).round() / 100000.0),
        shading_bands,
        head_to_body,
        face,
        llm_deltas,
    })
}

fn write_side_by_side(render: &RgbaImage, reference: &RgbaImage, out_path: &Path) -> Result<(), String> {
    let (rw, rh) = render.dimensions();
    let (ref_w, ref_h) = reference.dimensions();
    let scaled_ref_w = ((ref_w as f32 * rh as f32 / ref_h.max(1) as f32).round() as u32).max(1);
    let resized_ref = imageops::resize(reference, scaled_ref_w, rh, imageops::FilterType::Triangle);
    let divider = 4u32;
    let total_w = rw + divider + scaled_ref_w;
    let mut canvas = RgbaImage::from_pixel(total_w, rh, Rgba([220, 220, 220, 255]));
    imageops::overlay(&mut canvas, render, 0, 0);
    imageops::overlay(&mut canvas, &resized_ref, (rw + divider) as i64, 0);
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
    }
    DynamicImage::ImageRgba8(canvas)
        .save(out_path)
        .map_err(|e| format!("save side-by-side failed: {e}"))
}

fn render_forma_headless(
    forma_path: &Path,
    style_pack_id: Option<&str>,
    width: u32,
    height: u32,
) -> Result<(RgbaImage, Option<f32>), String> {
    let src = std::fs::read_to_string(forma_path)
        .map_err(|e| format!("read forma {} failed: {e}", forma_path.display()))?;
    let mut session = FormaSceneSession::new();
    session.eval_script(forma_lang::Dialect::Pipe, &src, false)?;
    let forma_sess = session.into_forma_session();
    let mut part_names = forma_sess.scene.part_names();
    part_names.sort();
    if part_names.is_empty() {
        return Err(format!("forma script {} produced 0 parts", forma_path.display()));
    }

    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_z = f32::INFINITY;
    let mut max_z = f32::NEG_INFINITY;
    let mut head_min_y = f32::INFINITY;
    let mut head_max_y = f32::NEG_INFINITY;

    let mut renderer = RigRenderer::new()?;
    let mut bg = [0.96, 0.96, 0.96, 1.0];
    if let Some(sid) = style_pack_id {
        let pack = aetheria_render::world_catalog::resolve_style_pack(sid, None)?;
        let prof = match pack.render_profile.as_deref() {
            Some("npr_v3") => RenderProfile::NprV3,
            Some("legacy") => RenderProfile::Legacy,
            _ => RenderProfile::NprV2,
        };
        renderer.set_render_profile(prof);
        renderer.set_npr_v3_settings(pack.npr_v3_settings);
        if let Some(ps) = pack.painterly_strength {
            renderer.set_painterly_strength(ps);
        }
        bg = [0.98, 0.97, 0.95, 1.0];
    } else {
        renderer.set_render_profile(RenderProfile::NprV3);
    }

    let mut items = Vec::new();
    for (idx, name) in part_names.iter().enumerate() {
        let Ok(poly) = forma_sess.scene.get_part(name) else {
            continue;
        };
        let mesh = poly_mesh_to_mesh_data(poly);
        if mesh.vertices.is_empty() {
            continue;
        }
        let is_head = name.to_ascii_lowercase().contains("head");
        for v in &mesh.vertices {
            min_x = min_x.min(v.pos[0]);
            max_x = max_x.max(v.pos[0]);
            min_y = min_y.min(v.pos[1]);
            max_y = max_y.max(v.pos[1]);
            min_z = min_z.min(v.pos[2]);
            max_z = max_z.max(v.pos[2]);
            if is_head {
                head_min_y = head_min_y.min(v.pos[1]);
                head_max_y = head_max_y.max(v.pos[1]);
            }
        }
        let key = (idx as u64) + 100;
        renderer.upload_mesh(key, &mesh);
        let col = poly
            .materials
            .first()
            .map(|m| m.color)
            .unwrap_or([0.75, 0.72, 0.70, 1.0]);
        items.push(DrawItem {
            mesh_key: key,
            object_id: (idx as u32) + 2,
            model: Mat4::IDENTITY,
            base_color: col,
            shadow_color: derive_cel_shadow(col),
            kind: DrawKind::Toon,
            ..Default::default()
        });
    }

    let total_h = (max_y - min_y).max(0.05);
    let head_to_body = if head_max_y > head_min_y {
        Some(total_h / (head_max_y - head_min_y))
    } else {
        None
    };

    let center = Vec3::new(
        (min_x + max_x) * 0.5,
        (min_y + max_y) * 0.5,
        (min_z + max_z) * 0.5,
    );
    let fov_deg = 34.0f32;
    let dist = (total_h * 0.58) / (fov_deg.to_radians() * 0.5).tan();
    let cam = Camera3D {
        eye: Vec3::new(center.x, center.y + total_h * 0.04, center.z + dist),
        target: center,
        fov_deg,
        ..Default::default()
    };
    let rgba = renderer.render_frame_rgba(
        width,
        height,
        bg,
        Vec3::new(0.45, 0.80, 0.55),
        &cam,
        &items,
    )?;
    let img = RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| "failed to assemble rendered RgbaImage".to_string())?;
    Ok((img, head_to_body))
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let mut render_path: Option<PathBuf> = None;
    let mut forma_path: Option<PathBuf> = None;
    let mut style_pack: Option<String> = None;
    let mut target_path: Option<PathBuf> = None;
    let mut reference_path: Option<PathBuf> = None;
    let mut face_png: Option<PathBuf> = None;
    let mut out_json: Option<PathBuf> = None;
    let mut out_compare: Option<PathBuf> = None;
    let mut out_render: Option<PathBuf> = None;
    let mut head_to_body_arg: Option<f32> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--render" => {
                i += 1;
                render_path = Some(PathBuf::from(&args[i]));
            }
            "--forma" => {
                i += 1;
                forma_path = Some(PathBuf::from(&args[i]));
            }
            "--style" => {
                i += 1;
                style_pack = Some(args[i].clone());
            }
            "--target" => {
                i += 1;
                target_path = Some(PathBuf::from(&args[i]));
            }
            "--reference" => {
                i += 1;
                reference_path = Some(PathBuf::from(&args[i]));
            }
            "--face-png" => {
                i += 1;
                face_png = Some(PathBuf::from(&args[i]));
            }
            "--out-json" => {
                i += 1;
                out_json = Some(PathBuf::from(&args[i]));
            }
            "--out-compare" => {
                i += 1;
                out_compare = Some(PathBuf::from(&args[i]));
            }
            "--out-render" => {
                i += 1;
                out_render = Some(PathBuf::from(&args[i]));
            }
            "--head-to-body" => {
                i += 1;
                head_to_body_arg = Some(
                    args[i]
                        .parse::<f32>()
                        .map_err(|_| format!("invalid --head-to-body '{}'", args[i]))?,
                );
            }
            other => {
                return Err(format!("unknown argument '{other}'"));
            }
        }
        i += 1;
    }

    let target_p = target_path.ok_or("missing required --target <path.style-target.json>")?;
    let target_raw = std::fs::read_to_string(&target_p)
        .map_err(|e| format!("failed to read {}: {e}", target_p.display()))?;
    let target: StyleTargetSpec = serde_json::from_str(&target_raw)
        .map_err(|e| format!("invalid style-target JSON {}: {e}", target_p.display()))?;
    if target.schema.trim() != "aetheria.style-target/v1" {
        return Err(format!(
            "[CHECK] unexpected style-target schema '{}' (expected aetheria.style-target/v1)",
            target.schema
        ));
    }

    let (render_img, label_render, computed_htb) = if let Some(ref fp) = forma_path {
        let (img, htb) = render_forma_headless(fp, style_pack.as_deref(), 768, 1080)?;
        if let Some(ref out_r) = out_render {
            if let Some(parent) = out_r.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            DynamicImage::ImageRgba8(img.clone())
                .save(out_r)
                .map_err(|e| format!("failed to save rendered png: {e}"))?;
        }
        (img, fp.display().to_string(), htb)
    } else if let Some(ref rp) = render_path {
        let img = image::open(rp)
            .map_err(|e| format!("failed to open render {}: {e}", rp.display()))?
            .to_rgba8();
        (img, rp.display().to_string(), None)
    } else {
        return Err("provide either --render <png> or --forma <file.forma>".into());
    };

    let report = evaluate_image(
        &render_img,
        &label_render,
        &target_p.display().to_string(),
        &target,
        head_to_body_arg.or(computed_htb),
        face_png.as_deref(),
    )?;

    let json_text =
        serde_json::to_string_pretty(&report).map_err(|e| format!("serialize report: {e}"))?;
    println!("{json_text}");
    if let Some(ref oj) = out_json {
        if let Some(parent) = oj.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
        }
        std::fs::write(oj, &json_text).map_err(|e| format!("write json failed: {e}"))?;
    }

    if let Some(ref oc) = out_compare {
        let ref_p = reference_path.or_else(|| {
            target
                .reference
                .as_deref()
                .and_then(|r| target_p.parent().map(|d| d.join(r)))
        });
        if let Some(rp) = ref_p {
            let ref_img = image::open(&rp)
                .map_err(|e| format!("failed to open reference {}: {e}", rp.display()))?
                .to_rgba8();
            write_side_by_side(&render_img, &ref_img, oc)?;
        }
    }

    Ok(())
}
