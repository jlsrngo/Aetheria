//! Pilar 1: Raster -> Edge-Weighted OKLab Quantized Regions + Vector Outline -> Smooth SVG / Crisp Cutout.
//!
//! Clean-room Rust pipeline connecting Chickxel-inspired perceptual quantization, ink skeleton cleanup,
//! crack-edge contour tracing, and Schneider Bezier / tiny-skia rendering to `cutout_slice`.

use crate::oklab::{
    closest_palette_with_shade_guard, hue_diff_deg, oklab_dist, oklab_dist_sq, oklab_hue_weighted_dist,
    rgb_to_hex, shift_lightness, srgb_u8_to_oklab, Oklab,
};
use crate::raster_vectorize_grid::{
    detect_and_snap_grid, fit_closed_polyline_to_beziers, trace_crack_contours, CubicSeg,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use tiny_skia::{Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

const DARKNESS_L: f32 = 0.24;
const EDGE_WEIGHT: f32 = 0.25;
const MODE_RADIUS_OKLAB: f32 = 0.04;
const ORPHAN_MAX_CONTRAST: f32 = 0.18;
/// Default OKLab perceptual distance tolerance for multi-frame `TemporalMajority` cleanup.
pub const TEMPORAL_MAJORITY_OKLAB_TOL: f32 = 0.12;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VectorizeOptions {
    /// Target max palette colors (`0` = deterministic auto-k elbow/tail in `2..=32`).
    pub max_colors: usize,
    /// Perceptual OKLab merge threshold for small palette cleanup (default `0.03`).
    pub oklab_merge_dist: f32,
    /// Regions smaller than this pixel count merge into nearest OKLab neighbor (default `8`).
    pub min_region_px: usize,
    /// Maximum cubic Bézier fitting error in pixels (default `0.75`).
    pub bezier_error_px: f32,
    /// Corner detection angle threshold in degrees (default `40.0`).
    pub corner_angle_deg: f32,
    /// SVG/raster stroke width in pixels (default `1.5`).
    pub outline_width_px: f32,
    /// OKLab lightness darkening for region strokes via `shift_lightness` (default `0.50`).
    pub outline_darken_l: f32,
    /// Upscale factor when rasterizing crisp PNG via `tiny-skia` (default `2.0`).
    pub render_scale: f32,
    /// Enable Stage A grid detection & DP `FitCuts` snapping for pixel/mixel AI art.
    pub grid_snap: bool,
    /// Optional non-destructive `PaletteEdits` (pinned/excluded RGB colors).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette_edits: Option<PaletteEdits>,
}

impl Default for VectorizeOptions {
    fn default() -> Self {
        Self {
            max_colors: 0,
            oklab_merge_dist: 0.03,
            min_region_px: 8,
            bezier_error_px: 0.75,
            corner_angle_deg: 40.0,
            outline_width_px: 1.5,
            outline_darken_l: 0.50,
            render_scale: 2.0,
            grid_snap: false,
            palette_edits: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaletteEdits {
    #[serde(default)]
    pub pinned_rgb: Vec<[u8; 3]>,
    #[serde(default)]
    pub excluded_rgb: Vec<[u8; 3]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VectorizedRegion {
    pub palette_idx: usize,
    pub color_hex: String,
    #[serde(skip)]
    pub color_oklab: Oklab,
    pub area_px: usize,
    pub start: [f32; 2],
    pub outer_path: Vec<CubicSeg>,
    pub hole_starts: Vec<[f32; 2]>,
    pub holes: Vec<Vec<CubicSeg>>,
}

#[derive(Debug, Clone)]
pub struct QuantizedRaster {
    pub width: u32,
    pub height: u32,
    pub palette_rgb: Vec<[u8; 3]>,
    pub palette_lab: Vec<Oklab>,
    pub source_bins: Vec<Option<u16>>,
    pub palette_idx_map: Vec<Option<usize>>,
    pub region_labels: Vec<u32>,
    pub region_palette: HashMap<u32, usize>,
}

#[derive(Debug, Clone)]
pub struct VectorizeResult {
    pub svg_text: String,
    pub palette_hex: Vec<String>,
    pub regions: Vec<VectorizedRegion>,
    pub crisp_width: u32,
    pub crisp_height: u32,
    pub crisp_rgba: Vec<u8>,
    pub grid_confidence: f32,
}

/// Checks if pixel `p` is an anti-aliased linear blend lying between `a` and `b` in OKLab.
#[inline]
pub fn is_blend_oklab(p: Oklab, a: Oklab, b: Oklab) -> bool {
    if oklab_dist(p, a).min(oklab_dist(p, b)) < 0.05 {
        return false;
    }
    let ab_l = b.l - a.l;
    let ab_a = b.a - a.a;
    let ab_b = b.b - a.b;
    let ab_len2 = ab_l * ab_l + ab_a * ab_a + ab_b * ab_b;
    if ab_len2 < 1e-6 {
        return false;
    }
    let ap_l = p.l - a.l;
    let ap_a = p.a - a.a;
    let ap_b = p.b - a.b;
    let t = (ap_l * ab_l + ap_a * ab_a + ap_b * ab_b) / ab_len2;
    if t <= 0.0 || t >= 1.0 {
        return false;
    }
    let proj = Oklab::new(a.l + t * ab_l, a.a + t * ab_a, a.b + t * ab_b);
    oklab_dist(p, proj) <= 0.03
}

#[inline]
fn bin5_key(rgb: [u8; 3]) -> u16 {
    (((rgb[0] as u16) >> 3) << 10) | (((rgb[1] as u16) >> 3) << 5) | ((rgb[2] as u16) >> 3)
}

#[derive(Clone, Copy)]
struct WeightedBin {
    key: u16,
    rgb: [u8; 3],
    lab: Oklab,
    raw_count: usize,
    eff_weight: f32,
}

fn build_weighted_bins(w: usize, h: usize, rgba: &[u8]) -> (Vec<Option<u16>>, Vec<WeightedBin>) {
    let mut source_bins = vec![None; w * h];
    let mut labs = vec![None; w * h];
    for (i, px) in rgba.chunks_exact(4).enumerate() {
        if px[3] > 128 {
            labs[i] = Some(srgb_u8_to_oklab([px[0], px[1], px[2]]));
            source_bins[i] = Some(bin5_key([px[0], px[1], px[2]]));
        }
    }

    let mut map: HashMap<u16, (usize, f32, [u64; 3], Oklab, [u8; 3])> = HashMap::new();
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            let Some(p) = labs[idx] else { continue };
            let px = &rgba[idx * 4..idx * 4 + 4];
            let weight = if p.l <= DARKNESS_L {
                1.0
            } else {
                let adj_transp = [(-1i32, 0), (1, 0), (0, -1), (0, 1)].iter().any(|&(dx, dy)| {
                    let nx = x as i32 + dx;
                    let ny = y as i32 + dy;
                    nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h
                        || labs[ny as usize * w + nx as usize].is_none()
                });
                let horiz_blend = if x > 0 && x + 1 < w {
                    match (labs[idx - 1], labs[idx + 1]) {
                        (Some(a), Some(b)) => is_blend_oklab(p, a, b),
                        _ => false,
                    }
                } else {
                    false
                };
                let vert_blend = if y > 0 && y + 1 < h {
                    match (labs[idx - w], labs[idx + w]) {
                        (Some(a), Some(b)) => is_blend_oklab(p, a, b),
                        _ => false,
                    }
                } else {
                    false
                };
                if adj_transp || horiz_blend || vert_blend {
                    EDGE_WEIGHT
                } else {
                    1.0
                }
            };

            let key = source_bins[idx].unwrap();
            let entry = map.entry(key).or_insert((0, 0.0, [0; 3], p, [px[0], px[1], px[2]]));
            entry.0 += 1;
            entry.1 += weight;
            entry.2[0] += px[0] as u64;
            entry.2[1] += px[1] as u64;
            entry.2[2] += px[2] as u64;
        }
    }

    let mut bins: Vec<WeightedBin> = map
        .into_iter()
        .map(|(key, (raw_count, eff_weight, sum_rgb, _p, _sample))| {
            let rgb = [
                (sum_rgb[0] / raw_count as u64) as u8,
                (sum_rgb[1] / raw_count as u64) as u8,
                (sum_rgb[2] / raw_count as u64) as u8,
            ];
            WeightedBin {
                key,
                rgb,
                lab: srgb_u8_to_oklab(rgb),
                raw_count,
                eff_weight: eff_weight.sqrt().max(0.05),
            }
        })
        .collect();
    bins.sort_by_key(|b| b.key);
    (source_bins, bins)
}

fn run_kmeans_k(bins: &[WeightedBin], k: usize) -> (Vec<Oklab>, f32, f32) {
    if bins.is_empty() {
        return (Vec::new(), 0.0, 0.0);
    }
    let k = k.clamp(1, bins.len());
    let mut centers = Vec::with_capacity(k);

    // Deterministic seed 0 = argmax w_i
    let first_idx = (0..bins.len())
        .max_by(|&a, &b| bins[a].eff_weight.total_cmp(&bins[b].eff_weight))
        .unwrap_or(0);
    centers.push(bins[first_idx].lab);

    let mut min_d2 = vec![f32::INFINITY; bins.len()];
    for _c in 1..k {
        let last = *centers.last().unwrap();
        let mut best_i = 0usize;
        let mut best_score = f32::NEG_INFINITY;
        for (i, bin) in bins.iter().enumerate() {
            let d2 = oklab_dist_sq(bin.lab, last);
            if d2 < min_d2[i] {
                min_d2[i] = d2;
            }
            let sc = min_d2[i] * bins[i].eff_weight.sqrt();
            if sc > best_score {
                best_score = sc;
                best_i = i;
            }
        }
        centers.push(bins[best_i].lab);
    }

    let mut assign = vec![0usize; bins.len()];
    for _iter in 0..24 {
        let mut changed = false;
        let mut sum_l = vec![0.0f32; k];
        let mut sum_a = vec![0.0f32; k];
        let mut sum_b = vec![0.0f32; k];
        let mut sum_w = vec![0.0f32; k];

        for (i, bin) in bins.iter().enumerate() {
            let mut bi = 0usize;
            let mut bd = f32::INFINITY;
            for (ci, &cent) in centers.iter().enumerate() {
                let d = oklab_dist_sq(bin.lab, cent);
                if d < bd {
                    bd = d;
                    bi = ci;
                }
            }
            if assign[i] != bi {
                assign[i] = bi;
                changed = true;
            }
            let w = bin.eff_weight;
            sum_l[bi] += bin.lab.l * w;
            sum_a[bi] += bin.lab.a * w;
            sum_b[bi] += bin.lab.b * w;
            sum_w[bi] += w;
        }
        for ci in 0..k {
            if sum_w[ci] > 1e-6 {
                centers[ci] = Oklab::new(sum_l[ci] / sum_w[ci], sum_a[ci] / sum_w[ci], sum_b[ci] / sum_w[ci]);
            }
        }
        if !changed {
            break;
        }
    }

    let mut weighted_errs = Vec::with_capacity(bins.len());
    let mut err_sum = 0.0f32;
    let mut w_total = 0.0f32;
    for (i, bin) in bins.iter().enumerate() {
        let d = oklab_dist(bin.lab, centers[assign[i]]);
        err_sum += d * bin.eff_weight;
        w_total += bin.eff_weight;
        weighted_errs.push((d, bin.raw_count));
    }
    let mean_err = if w_total > 0.0 { err_sum / w_total } else { 0.0 };
    weighted_errs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total_px: usize = weighted_errs.iter().map(|e| e.1).sum();
    let target_98 = (total_px as f32 * 0.98) as usize;
    let mut acc = 0usize;
    let mut p98 = 0.0f32;
    for (d, cnt) in weighted_errs {
        acc += cnt;
        p98 = d;
        if acc >= target_98 {
            break;
        }
    }
    (centers, mean_err, p98)
}

fn snap_to_real_representatives(
    centers: &[Oklab],
    bins: &[WeightedBin],
    max_colors_cap: usize,
) -> Vec<([u8; 3], Oklab)> {
    let total_raw: usize = bins.iter().map(|b| b.raw_count).sum();
    let mut palette: Vec<([u8; 3], Oklab)> = Vec::new();
    let mut used = HashSet::new();

    // Snap each K-Means cluster center to highest-density real pixel within ModeRadius = 0.04
    for &cent in centers {
        let mut best_bin: Option<&WeightedBin> = None;
        let mut best_score = f32::NEG_INFINITY;
        for b in bins {
            let d = oklab_dist(b.lab, cent);
            if d <= MODE_RADIUS_OKLAB {
                let sc = b.raw_count as f32;
                if sc > best_score {
                    best_score = sc;
                    best_bin = Some(b);
                }
            }
        }
        let chosen = best_bin.or_else(|| {
            bins.iter().min_by(|a, b| oklab_dist_sq(a.lab, cent).total_cmp(&oklab_dist_sq(b.lab, cent)))
        });
        if let Some(b) = chosen {
            if used.insert(b.key) {
                palette.push((b.rgb, b.lab));
            }
        }
    }

    // `keep_major_colors`: any peak >= 1% share more than 0.02 OKLab away from existing palette
    for b in bins {
        if total_raw > 0 && b.raw_count * 100 >= total_raw {
            let min_d = palette.iter().map(|p| oklab_dist(b.lab, p.1)).fold(f32::INFINITY, f32::min);
            if min_d > 0.02 && used.insert(b.key) {
                palette.push((b.rgb, b.lab));
            }
        }
    }

    // `keep_distinct_hues`: chromatic accents (C >= 0.04, hue diff >= 20°, >= 4 px/bins, not AA blend <= 0.02), max 8
    let mut accents_added = 0usize;
    let mut sorted_bins: Vec<&WeightedBin> = bins.iter().collect();
    sorted_bins.sort_by(|a, b| b.raw_count.cmp(&a.raw_count));
    for b in sorted_bins {
        if accents_added >= 8 || (max_colors_cap > 0 && palette.len() >= max_colors_cap) {
            break;
        }
        if b.lab.chroma() < 0.04 || b.raw_count < 4 || used.contains(&b.key) {
            continue;
        }
        let hue_novel = palette
            .iter()
            .all(|p| p.1.chroma() < 0.03 || hue_diff_deg(b.lab, p.1) >= 20.0);
        if !hue_novel {
            continue;
        }
        let mut is_pal_blend = false;
        for i in 0..palette.len() {
            for j in (i + 1)..palette.len() {
                let a = palette[i].1;
                let c = palette[j].1;
                let ac = [c.l - a.l, c.a - a.a, c.b - a.b];
                let len2 = ac[0] * ac[0] + ac[1] * ac[1] + ac[2] * ac[2];
                if len2 > 1e-6 {
                    let t = (((b.lab.l - a.l) * ac[0] + (b.lab.a - a.a) * ac[1] + (b.lab.b - a.b) * ac[2]) / len2).clamp(0.0, 1.0);
                    let proj = Oklab::new(a.l + t * ac[0], a.a + t * ac[1], a.b + t * ac[2]);
                    if oklab_dist(b.lab, proj) <= 0.02 {
                        is_pal_blend = true;
                        break;
                    }
                }
            }
            if is_pal_blend {
                break;
            }
        }
        if !is_pal_blend && used.insert(b.key) {
            palette.push((b.rgb, b.lab));
            accents_added += 1;
        }
    }

    palette
}

/// Applies Zhang-Suen topological thinning & prunes short degree-1 spurs on binary foreground mask.
fn thin_and_prune_spurs(w: usize, h: usize, mask: &mut [bool], min_spur: usize) {
    let mut changed = true;
    while changed {
        changed = false;
        for sub in 0..2 {
            let mut to_clear = Vec::new();
            for y in 1..(h.saturating_sub(1)) {
                for x in 1..(w.saturating_sub(1)) {
                    let idx = y * w + x;
                    if !mask[idx] {
                        continue;
                    }
                    let p2 = mask[(y - 1) * w + x] as u8;
                    let p3 = mask[(y - 1) * w + x + 1] as u8;
                    let p4 = mask[y * w + x + 1] as u8;
                    let p5 = mask[(y + 1) * w + x + 1] as u8;
                    let p6 = mask[(y + 1) * w + x] as u8;
                    let p7 = mask[(y + 1) * w + x - 1] as u8;
                    let p8 = mask[y * w + x - 1] as u8;
                    let p9 = mask[(y - 1) * w + x - 1] as u8;
                    let b = p2 + p3 + p4 + p5 + p6 + p7 + p8 + p9;
                    if !(2..=6).contains(&b) {
                        continue;
                    }
                    let seq = [p2, p3, p4, p5, p6, p7, p8, p9, p2];
                    let a: u8 = seq.windows(2).map(|pair| u8::from(pair[0] == 0 && pair[1] == 1)).sum();
                    if a != 1 {
                        continue;
                    }
                    let cond = if sub == 0 {
                        p2 * p4 * p6 == 0 && p4 * p6 * p8 == 0
                    } else {
                        p2 * p4 * p8 == 0 && p2 * p6 * p8 == 0
                    };
                    if cond {
                        to_clear.push(idx);
                    }
                }
            }
            if !to_clear.is_empty() {
                changed = true;
                for i in to_clear {
                    mask[i] = false;
                }
            }
        }
    }

    // Prune short hair/corner spurs (endpoints connected within `min_spur` steps to junction >= 3)
    if min_spur > 0 {
        let mut endpoints = Vec::new();
        for y in 1..(h.saturating_sub(1)) {
            for x in 1..(w.saturating_sub(1)) {
                let idx = y * w + x;
                if !mask[idx] {
                    continue;
                }
                let deg = [(-1i32, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)]
                    .iter()
                    .filter(|&&(dx, dy)| mask[(y as i32 + dy) as usize * w + (x as i32 + dx) as usize])
                    .count();
                if deg == 1 {
                    endpoints.push((x, y));
                }
            }
        }
        for (sx, sy) in endpoints {
            let mut path = Vec::new();
            let mut cur = (sx, sy);
            let mut prev = (usize::MAX, usize::MAX);
            for _step in 0..=min_spur {
                path.push(cur.1 * w + cur.0);
                let mut nbrs = Vec::new();
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        if dx == 0 && dy == 0 { continue; }
                        let nx = cur.0 as i32 + dx;
                        let ny = cur.1 as i32 + dy;
                        if nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h {
                            let nu = (nx as usize, ny as usize);
                            if mask[nu.1 * w + nu.0] && nu != prev {
                                nbrs.push(nu);
                            }
                        }
                    }
                }
                if nbrs.len() >= 2 {
                    for i in path { mask[i] = false; }
                    break;
                } else if let Some(nxt) = nbrs.first() {
                    prev = cur;
                    cur = *nxt;
                } else {
                    break;
                }
            }
        }
    }
}

/// Sequential cleanup on quantized index grid: RemoveOrphans (`0.18` contrast guard), FillHoles (1px),
/// and merge connected regions smaller than `min_region_px` to closest OKLab neighbor.
fn cleanup_regions(
    w: usize,
    h: usize,
    idx_map: &mut [Option<usize>],
    palette_lab: &[Oklab],
    protected_ink: &[bool],
    min_region_px: usize,
) -> (Vec<u32>, HashMap<u32, usize>) {
    // Pass 1: RemoveOrphans (1px islands surrounded by 4-neighbors, ONLY if contrast <= 0.18 OKLab)
    let orig = idx_map.to_vec();
    for y in 1..(h.saturating_sub(1)) {
        for x in 1..(w.saturating_sub(1)) {
            let i = y * w + x;
            let Some(me) = orig[i] else { continue };
            let nbrs = [orig[i - 1], orig[i + 1], orig[i - w], orig[i + w]];
            if let Some(first) = nbrs[0] {
                if nbrs.iter().all(|&n| n == Some(first)) && first != me {
                    if oklab_dist(palette_lab[me], palette_lab[first]) <= ORPHAN_MAX_CONTRAST {
                        idx_map[i] = Some(first);
                    }
                }
            }
        }
    }

    // Pass 2: FillHoles (4-connected 1px transparent holes completely surrounded by opaque pixels)
    let snap = idx_map.to_vec();
    for y in 1..(h.saturating_sub(1)) {
        for x in 1..(w.saturating_sub(1)) {
            let i = y * w + x;
            if snap[i].is_some() {
                continue;
            }
            let nbrs = [snap[i - 1], snap[i + 1], snap[i - w], snap[i + w]];
            if nbrs.iter().all(Option::is_some) {
                idx_map[i] = nbrs[0];
            }
        }
    }

    // Pass 3: Connected-component labeling + merge < min_region_px into closest OKLab neighbor
    let mut labels = vec![0u32; w * h];
    let mut region_pal: HashMap<u32, usize> = HashMap::new();
    let mut next_lbl = 1u32;
    let mut queue = VecDeque::new();
    let mut small_regions: Vec<(u32, usize, Vec<usize>)> = Vec::new();

    for sy in 0..h {
        for sx in 0..w {
            let s = sy * w + sx;
            if labels[s] != 0 || idx_map[s].is_none() {
                continue;
            }
            let pal_idx = idx_map[s].unwrap();
            let lbl = next_lbl;
            next_lbl += 1;
            labels[s] = lbl;
            queue.clear();
            queue.push_back((sx, sy));
            let mut pixels = Vec::new();
            while let Some((cx, cy)) = queue.pop_front() {
                let ci = cy * w + cx;
                pixels.push(ci);
                for (dx, dy) in [(-1i32, 0), (1, 0), (0, -1), (0, 1)] {
                    let nx = cx as i32 + dx;
                    let ny = cy as i32 + dy;
                    if nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h {
                        let ni = ny as usize * w + nx as usize;
                        if labels[ni] == 0 && idx_map[ni] == Some(pal_idx) {
                            labels[ni] = lbl;
                            queue.push_back((nx as usize, ny as usize));
                        }
                    }
                }
            }
            region_pal.insert(lbl, pal_idx);
            if pixels.len() < min_region_px && !pixels.iter().any(|&i| protected_ink[i]) {
                small_regions.push((lbl, pal_idx, pixels));
            }
        }
    }

    let resolve_lbl = |mut l: u32, redir: &HashMap<u32, u32>| -> u32 {
        while let Some(&next) = redir.get(&l) {
            if next == l {
                break;
            }
            l = next;
        }
        l
    };

    let mut redirect = HashMap::<u32, u32>::new();
    for (lbl, pal_idx, pixels) in small_regions {
        let mut best_nbr_lbl: Option<u32> = None;
        let mut best_dist = f32::INFINITY;
        for &pi in &pixels {
            let x = pi % w;
            let y = pi / w;
            for (dx, dy) in [(-1i32, 0), (1, 0), (0, -1), (0, 1)] {
                let nx = x as i32 + dx;
                let ny = y as i32 + dy;
                if nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h {
                    let raw_nl = labels[ny as usize * w + nx as usize];
                    if raw_nl == 0 {
                        continue;
                    }
                    let nl = resolve_lbl(raw_nl, &redirect);
                    if nl != 0 && nl != lbl {
                        if let Some(&n_pal) = region_pal.get(&nl) {
                            let d = oklab_dist(palette_lab[pal_idx], palette_lab[n_pal]);
                            if d < best_dist {
                                best_dist = d;
                                best_nbr_lbl = Some(nl);
                            }
                        }
                    }
                }
            }
        }
        if let Some(target_lbl) = best_nbr_lbl {
            let target_lbl = resolve_lbl(target_lbl, &redirect);
            if target_lbl != lbl && region_pal.contains_key(&target_lbl) {
                redirect.insert(lbl, target_lbl);
                region_pal.remove(&lbl);
            }
        }
    }

    if !redirect.is_empty() {
        for (i, l) in labels.iter_mut().enumerate() {
            if *l != 0 {
                let resolved = resolve_lbl(*l, &redirect);
                *l = resolved;
                if let Some(&p_idx) = region_pal.get(&resolved) {
                    idx_map[i] = Some(p_idx);
                }
            }
        }
    }

    (labels, region_pal)
}

/// Runs deterministic Stage B OKLab quantization (with optional `PaletteEdits` pin/exclude) and region cleanup.
pub fn quantize_oklab_regions(
    w: u32,
    h: u32,
    rgba: &[u8],
    opts: &VectorizeOptions,
    edits: Option<&PaletteEdits>,
) -> QuantizedRaster {
    let wu = w as usize;
    let hu = h as usize;
    let (source_bins, bins) = build_weighted_bins(wu, hu, rgba);
    if bins.is_empty() {
        return QuantizedRaster {
            width: w,
            height: h,
            palette_rgb: Vec::new(),
            palette_lab: Vec::new(),
            source_bins,
            palette_idx_map: vec![None; wu * hu],
            region_labels: vec![0; wu * hu],
            region_palette: HashMap::new(),
        };
    }

    let chosen_k = if opts.max_colors > 0 {
        opts.max_colors.clamp(1, bins.len())
    } else {
        let max_k = 32usize.min(bins.len()).max(2);
        let mut errs = Vec::with_capacity(max_k);
        let mut p98s = Vec::with_capacity(max_k);
        for k in 2..=max_k {
            let (_, e, p98) = run_kmeans_k(&bins, k);
            errs.push((k, e));
            p98s.push((k, p98));
        }
        let tail_k = p98s.iter().find(|&&(_, p)| p <= 0.04).map(|&(k, _)| k).unwrap_or(max_k);
        let e0 = errs.first().map(|x| x.1).unwrap_or(1.0);
        let e1 = errs.last().map(|x| x.1).unwrap_or(0.0);
        let span = (e0 - e1).max(1e-6);
        let k_span = (max_k.saturating_sub(2)).max(1) as f32;
        let elbow_k = errs
            .iter()
            .max_by(|a, b| {
                let xa = (a.0 - 2) as f32 / k_span;
                let ya = (a.1 - e1) / span;
                let xb = (b.0 - 2) as f32 / k_span;
                let yb = (b.1 - e1) / span;
                (1.0 - xa - ya).total_cmp(&(1.0 - xb - yb))
            })
            .map(|x| x.0)
            .unwrap_or(tail_k);
        elbow_k.max(tail_k)
    };

    let (centers, _, _) = run_kmeans_k(&bins, chosen_k);
    let mut raw_pal = snap_to_real_representatives(&centers, &bins, opts.max_colors);

    // Optional post-merge of nearly identical palette entries
    let merge_thresh = opts.oklab_merge_dist.max(0.0);
    if merge_thresh > 0.0 && raw_pal.len() > 2 {
        let mut merged: Vec<([u8; 3], Oklab)> = Vec::with_capacity(raw_pal.len());
        for cand in raw_pal {
            if merged.iter().all(|m| oklab_dist(cand.1, m.1) > merge_thresh) {
                merged.push(cand);
            }
        }
        raw_pal = merged;
    }

    // Apply non-destructive PaletteEdits (`excluded` removed, `pinned` injected without re-clustering)
    if let Some(ed) = edits {
        for &ex in &ed.excluded_rgb {
            let ex_lab = srgb_u8_to_oklab(ex);
            raw_pal.retain(|p| oklab_dist(p.1, ex_lab) > 0.03);
        }
        for &pin in &ed.pinned_rgb {
            let pin_lab = srgb_u8_to_oklab(pin);
            if raw_pal.iter().all(|p| oklab_dist(p.1, pin_lab) > 0.015) {
                raw_pal.push((pin, pin_lab));
            }
        }
    }

    let palette_rgb: Vec<[u8; 3]> = raw_pal.iter().map(|p| p.0).collect();
    let palette_lab: Vec<Oklab> = raw_pal.iter().map(|p| p.1).collect();

    // Map each pixel to best palette entry using OKLCh + Shade-Family Priority Guard + pin pull (0.03)
    let mut idx_map = vec![None; wu * hu];
    let mut bin_cache: HashMap<u16, usize> = HashMap::new();
    for (i, px) in rgba.chunks_exact(4).enumerate() {
        if px[3] <= 128 {
            continue;
        }
        let bkey = source_bins[i].unwrap_or_else(|| bin5_key([px[0], px[1], px[2]]));
        if let Some(&cached) = bin_cache.get(&bkey) {
            idx_map[i] = Some(cached);
            continue;
        }
        let qlab = srgb_u8_to_oklab([px[0], px[1], px[2]]);
        let picked = if let Some(ed) = edits {
            let mut pin_hit = None;
            for &pin in &ed.pinned_rgb {
                let plab = srgb_u8_to_oklab(pin);
                if oklab_dist(qlab, plab) <= 0.03 {
                    pin_hit = palette_lab
                        .iter()
                        .position(|c| oklab_dist(*c, plab) <= 0.015);
                    if pin_hit.is_some() {
                        break;
                    }
                }
            }
            pin_hit.or_else(|| closest_palette_with_shade_guard(qlab, &palette_lab))
        } else {
            closest_palette_with_shade_guard(qlab, &palette_lab)
        };
        if let Some(p) = picked {
            bin_cache.insert(bkey, p);
            idx_map[i] = Some(p);
        }
    }

    // Ink protection: preserve quantized dark ink AND thin high-contrast facial/detail strokes from source rgba
    let mut ink_mask = vec![false; wu * hu];
    let mut any_dark = false;
    for (i, &slot) in idx_map.iter().enumerate() {
        if let Some(pi) = slot {
            if palette_lab[pi].l <= DARKNESS_L {
                ink_mask[i] = true;
                any_dark = true;
            }
        }
    }
    if any_dark {
        thin_and_prune_spurs(wu, hu, &mut ink_mask, 2);
    }
    // Preserve thin dark-relative facial strokes (nose/mouth/brow/chin ridges) that exceed DARKNESS_L slightly
    let src_labs: Vec<Option<Oklab>> = rgba
        .chunks_exact(4)
        .map(|px| (px[3] > 128).then(|| srgb_u8_to_oklab([px[0], px[1], px[2]])))
        .collect();
    for y in 1..hu.saturating_sub(1) {
        for x in 1..wu.saturating_sub(1) {
            let idx = y * wu + x;
            let Some(cur) = src_labs[idx] else { continue };
            if cur.l > 0.62 {
                continue;
            }
            let mut sum_l = 0.0f32;
            let mut cnt = 0usize;
            for (dx, dy) in [(-1i32, 0), (1, 0), (0, -1), (0, 1)] {
                if let Some(nb) = src_labs[(y as i32 + dy) as usize * wu + (x as i32 + dx) as usize] {
                    sum_l += nb.l;
                    cnt += 1;
                }
            }
            if cnt >= 2 {
                let mean_l = sum_l / cnt as f32;
                if mean_l - cur.l >= 0.08 {
                    ink_mask[idx] = true;
                }
            }
        }
    }

    let (region_labels, region_palette) =
        cleanup_regions(wu, hu, &mut idx_map, &palette_lab, &ink_mask, opts.min_region_px.max(1));

    QuantizedRaster {
        width: w,
        height: h,
        palette_rgb,
        palette_lab,
        source_bins,
        palette_idx_map: idx_map,
        region_labels,
        region_palette,
    }
}

/// Formats SVG XML for a slice part (`viewBox="0 0 W H"`, `<path data-palette-idx="k" fill=... stroke=.../>`).
pub fn emit_svg(w: u32, h: u32, regions: &[VectorizedRegion], opts: &VectorizeOptions, palette_rgb: &[[u8; 3]]) -> String {
    let mut xml = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {} {}\">\n",
        w, h
    );
    let sw = opts.outline_width_px.max(0.0);
    for reg in regions {
        let mut d = String::new();
        let append_loop = |buf: &mut String, start: [f32; 2], segs: &[CubicSeg]| {
            if segs.is_empty() {
                return;
            }
            buf.push_str(&format!("M {:.2} {:.2} ", start[0], start[1]));
            for s in segs {
                buf.push_str(&format!(
                    "C {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} ",
                    s.p1[0], s.p1[1], s.p2[0], s.p2[1], s.p3[0], s.p3[1]
                ));
            }
            buf.push_str("Z ");
        };
        append_loop(&mut d, reg.start, &reg.outer_path);
        for (hs, hsegs) in reg.hole_starts.iter().zip(reg.holes.iter()) {
            append_loop(&mut d, *hs, hsegs);
        }
        if d.is_empty() {
            continue;
        }
        let rgb = palette_rgb.get(reg.palette_idx).copied().unwrap_or([128, 128, 128]);
        let is_ink_region = reg.color_oklab.l <= DARKNESS_L + 0.06;
        if sw > 0.0 && is_ink_region {
            let stroke_rgb = shift_lightness(rgb, -opts.outline_darken_l.clamp(0.0, 0.95));
            let stroke_hex = rgb_to_hex(stroke_rgb);
            xml.push_str(&format!(
                "  <path data-palette-idx=\"{}\" fill=\"{}\" fill-rule=\"evenodd\" stroke=\"{}\" stroke-width=\"{:.2}\" stroke-linejoin=\"round\" d=\"{}\"/>\n",
                reg.palette_idx,
                reg.color_hex,
                stroke_hex,
                sw,
                d.trim_end()
            ));
        } else {
            // Internal light/shading regions use zero darkened border to prevent blotchy patches;
            // hairline same-color stroke prevents subpixel gaps between neighboring crack-edge fills.
            xml.push_str(&format!(
                "  <path data-palette-idx=\"{}\" fill=\"{}\" fill-rule=\"evenodd\" stroke=\"{}\" stroke-width=\"0.35\" stroke-linejoin=\"round\" d=\"{}\"/>\n",
                reg.palette_idx,
                reg.color_hex,
                reg.color_hex,
                d.trim_end()
            ));
        }
    }
    xml.push_str("</svg>\n");
    xml
}

/// Rasterizes vectorized Bézier regions onto an anti-aliased `tiny-skia` canvas at `render_scale`.
pub fn rasterize_regions_tiny_skia(
    orig_w: u32,
    orig_h: u32,
    regions: &[VectorizedRegion],
    opts: &VectorizeOptions,
    palette_rgb: &[[u8; 3]],
) -> Result<(u32, u32, Vec<u8>), String> {
    let scale = opts.render_scale.clamp(1.0, 4.0);
    let out_w = ((orig_w as f32 * scale).round() as u32).max(1);
    let out_h = ((orig_h as f32 * scale).round() as u32).max(1);
    let mut pixmap = Pixmap::new(out_w, out_h)
        .ok_or_else(|| format!("Failed allocating tiny-skia Pixmap {}x{}", out_w, out_h))?;
    let xform = Transform::from_scale(scale, scale);

    for reg in regions {
        let mut pb = PathBuilder::new();
        if reg.outer_path.is_empty() {
            continue;
        }
        pb.move_to(reg.start[0], reg.start[1]);
        for s in &reg.outer_path {
            pb.cubic_to(s.p1[0], s.p1[1], s.p2[0], s.p2[1], s.p3[0], s.p3[1]);
        }
        pb.close();
        for (hs, hsegs) in reg.hole_starts.iter().zip(reg.holes.iter()) {
            if hsegs.is_empty() {
                continue;
            }
            pb.move_to(hs[0], hs[1]);
            for s in hsegs {
                pb.cubic_to(s.p1[0], s.p1[1], s.p2[0], s.p2[1], s.p3[0], s.p3[1]);
            }
            pb.close();
        }
        let Some(path) = pb.finish() else { continue };
        let rgb = palette_rgb.get(reg.palette_idx).copied().unwrap_or([128, 128, 128]);
        let mut fill_paint = Paint::default();
        fill_paint.anti_alias = true;
        fill_paint.set_color(Color::from_rgba8(rgb[0], rgb[1], rgb[2], 255));
        pixmap.fill_path(&path, &fill_paint, FillRule::EvenOdd, xform, None);

        let is_ink_region = reg.color_oklab.l <= DARKNESS_L + 0.06;
        let (stroke_rgb, stroke_w) = if opts.outline_width_px > 0.0 && is_ink_region {
            (
                shift_lightness(rgb, -opts.outline_darken_l.clamp(0.0, 0.95)),
                opts.outline_width_px,
            )
        } else {
            (rgb, 0.35)
        };
        let mut sp = Paint::default();
        sp.anti_alias = true;
        sp.set_color(Color::from_rgba8(stroke_rgb[0], stroke_rgb[1], stroke_rgb[2], 255));
        let stroke = Stroke {
            width: stroke_w,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        pixmap.stroke_path(&path, &sp, &stroke, xform, None);
    }

    let mut rgba = Vec::with_capacity((out_w * out_h * 4) as usize);
    for px in pixmap.pixels() {
        let d = px.demultiply();
        rgba.push(d.red());
        rgba.push(d.green());
        rgba.push(d.blue());
        rgba.push(d.alpha());
    }
    Ok((out_w, out_h, rgba))
}

/// Full end-to-end Pilar 1 vectorization for one RGBA part or image -> SVG XML + crisp PNG RGBA + palette.
pub fn vectorize_rgba_part(
    w: u32,
    h: u32,
    rgba: &[u8],
    opts: &VectorizeOptions,
) -> Result<VectorizeResult, String> {
    let (work_w, work_h, work_rgba, sx, sy, grid_confidence) = if opts.grid_snap {
        let g = detect_and_snap_grid(w, h, rgba);
        (g.width, g.height, g.rgba, g.scale_x, g.scale_y, g.confidence)
    } else {
        (w, h, rgba.to_vec(), 1.0, 1.0, 0.0)
    };

    let quant = quantize_oklab_regions(
        work_w,
        work_h,
        &work_rgba,
        opts,
        opts.palette_edits.as_ref(),
    );
    let mut sorted_labels: Vec<(u32, usize)> = quant
        .region_palette
        .iter()
        .map(|(&lbl, &pidx)| (lbl, pidx))
        .collect();
    sorted_labels.sort_by_key(|&(lbl, _)| lbl);

    let wu = work_w as usize;
    let hu = work_h as usize;
    let mut area_counts: HashMap<u32, usize> = HashMap::new();
    for &lbl in &quant.region_labels {
        if lbl != 0 {
            *area_counts.entry(lbl).or_insert(0) += 1;
        }
    }

    let mut regions = Vec::new();
    for (lbl, pidx) in sorted_labels {
        let loops = trace_crack_contours(wu, hu, &quant.region_labels, lbl);
        if loops.is_empty() {
            continue;
        }
        let mut outers = Vec::new();
        let mut holes = Vec::new();
        for (poly, area) in loops {
            let fitted = fit_closed_polyline_to_beziers(
                &poly,
                area,
                opts.corner_angle_deg,
                opts.bezier_error_px,
                sx,
                sy,
            );
            if area >= 0.0 {
                outers.push(fitted);
            } else {
                holes.push(fitted);
            }
        }
        // Fallback if largest loop wound negatively
        if outers.is_empty() && !holes.is_empty() {
            let first = holes.remove(0);
            outers.push(first);
        }
        if let Some(primary) = outers.into_iter().max_by(|a, b| a.signed_area.abs().total_cmp(&b.signed_area.abs())) {
            let rgb = quant.palette_rgb[pidx];
            regions.push(VectorizedRegion {
                palette_idx: pidx,
                color_hex: rgb_to_hex(rgb),
                color_oklab: quant.palette_lab[pidx],
                area_px: area_counts.get(&lbl).copied().unwrap_or(0),
                start: primary.start,
                outer_path: primary.segs,
                hole_starts: holes.iter().map(|h| h.start).collect(),
                holes: holes.into_iter().map(|h| h.segs).collect(),
            });
        }
    }

    // Painter's order: draw largest regions first so smaller accent regions (eyes/highlights) stay visible on top!
    regions.sort_by(|a, b| b.area_px.cmp(&a.area_px));

    let palette_hex: Vec<String> = quant.palette_rgb.iter().copied().map(rgb_to_hex).collect();
    let svg_text = emit_svg(w, h, &regions, opts, &quant.palette_rgb);
    let (crisp_w, crisp_h, crisp_rgba) = rasterize_regions_tiny_skia(w, h, &regions, opts, &quant.palette_rgb)?;

    Ok(VectorizeResult {
        svg_text,
        palette_hex,
        regions,
        crisp_width: crisp_w,
        crisp_height: crisp_h,
        crisp_rgba,
        grid_confidence,
    })
}

/// Evaluates closeness in OKLab without allocations (used for tests / helpers).
pub fn is_hue_weighted_close(a: [u8; 3], b: [u8; 3]) -> f32 {
    oklab_hue_weighted_dist(srgb_u8_to_oklab(a), srgb_u8_to_oklab(b))
}

/// Multi-frame OKLab color cleanup (`TemporalMajority`): replaces isolated opaque color outliers
/// across `N >= 3` aligned RGBA frames within `oklab_tol` (default `0.12`). Alpha is never changed,
/// preserving silhouettes that move between frames.
pub fn apply_temporal_majority(
    frames: &[(u32, u32, &[u8])],
    oklab_tol: f32,
) -> Result<Vec<Vec<u8>>, String> {
    if frames.is_empty() {
        return Ok(Vec::new());
    }
    let (w, h, first) = frames[0];
    let expected_len = (w as usize) * (h as usize) * 4;
    if first.len() != expected_len {
        return Err(format!(
            "[PERIKSA] TemporalMajority frame[0] byte len {} != {} ({}x{} RGBA)",
            first.len(),
            expected_len,
            w,
            h
        ));
    }
    for (idx, &(fw, fh, buf)) in frames.iter().enumerate().skip(1) {
        if fw != w || fh != h || buf.len() != expected_len {
            return Err(format!(
                "[PERIKSA] TemporalMajority frame[{}] dimension/len mismatch ({}x{}, {} bytes vs {}x{}, {})",
                idx,
                fw,
                fh,
                buf.len(),
                w,
                h,
                expected_len
            ));
        }
    }

    let n = frames.len();
    let tol = oklab_tol.max(0.0);
    if n < 3 {
        return Ok(frames.iter().map(|&(_, _, buf)| buf.to_vec()).collect());
    }

    let px_count = (w as usize) * (h as usize);
    let labs: Vec<Vec<Option<Oklab>>> = frames
        .iter()
        .map(|&(_, _, buf)| {
            (0..px_count)
                .map(|i| {
                    let p = i * 4;
                    if buf[p + 3] > 128 {
                        Some(srgb_u8_to_oklab([buf[p], buf[p + 1], buf[p + 2]]))
                    } else {
                        None
                    }
                })
                .collect()
        })
        .collect();

    let mut out: Vec<Vec<u8>> = frames.iter().map(|&(_, _, buf)| buf.to_vec()).collect();
    for i in 0..px_count {
        let p = i * 4;
        let mut best_k: Option<usize> = None;
        let mut best_votes = 0usize;
        for k in 0..n {
            let Some(lk) = labs[k][i] else { continue };
            let votes = (0..n)
                .filter(|&m| matches!(labs[m][i], Some(lm) if oklab_dist(lk, lm) <= tol))
                .count();
            if votes > best_votes {
                best_votes = votes;
                best_k = Some(k);
            }
        }

        let Some(win_k) = best_k else { continue };
        if best_votes * 2 <= n {
            continue;
        }
        let win_lab = labs[win_k][i].expect("winning frame is opaque");
        let win_rgba = &frames[win_k].2[p..p + 4];
        for f in 0..n {
            let is_color_outlier = matches!(labs[f][i], Some(lf) if oklab_dist(lf, win_lab) > tol);
            if is_color_outlier {
                out[f][p..p + 3].copy_from_slice(&win_rgba[..3]);
            }
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_blend_rejects_anti_aliased_halo_pixels() {
        let left = srgb_u8_to_oklab([240, 200, 160]);
        let right = srgb_u8_to_oklab([24, 96, 168]);
        let halo = Oklab::new(
            0.5 * (left.l + right.l),
            0.5 * (left.a + right.a),
            0.5 * (left.b + right.b),
        );
        let distinct_accent = srgb_u8_to_oklab([230, 45, 70]);
        assert!(is_blend_oklab(halo, left, right));
        assert!(!is_blend_oklab(distinct_accent, left, right));
    }

    #[test]
    fn quantize_oklab_regions_preserves_small_eye_accent_and_emits_valid_svg_and_png() {
        let w = 48u32;
        let h = 48u32;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        let fill_rect = |buf: &mut [u8], x0: u32, y0: u32, x1: u32, y1: u32, col: [u8; 4]| {
            for y in y0..y1 {
                for x in x0..x1 {
                    let p = ((y * w + x) * 4) as usize;
                    buf[p..p + 4].copy_from_slice(&col);
                }
            }
        };
        // Skin head
        fill_rect(&mut rgba, 6, 6, 42, 42, [242, 198, 165, 255]);
        // Small saturated cyan eye accent (~20 px out of 1300)
        fill_rect(&mut rgba, 16, 18, 22, 23, [20, 190, 235, 255]);
        // Small dark pupil
        fill_rect(&mut rgba, 30, 18, 34, 22, [22, 20, 28, 255]);

        let opts = VectorizeOptions {
            max_colors: 0,
            render_scale: 2.0,
            ..Default::default()
        };
        let res = vectorize_rgba_part(w, h, &rgba, &opts).expect("vectorize part");
        assert!(res.svg_text.starts_with("<svg ") && res.svg_text.contains("<path data-palette-idx="));
        assert!(res.svg_text.contains(" d=\"M ") && res.svg_text.contains("Z\"/>"));
        assert!(
            res.regions.len() >= 3,
            "expected skin + cyan eye + pupil regions, got {}",
            res.regions.len()
        );
        assert_eq!(res.crisp_width, 96);
        assert_eq!(res.crisp_height, 96);
        let center_alpha = res.crisp_rgba[((48 * 96 + 48) * 4 + 3) as usize];
        let corner_alpha = res.crisp_rgba[3];
        assert!(center_alpha > 200);
        assert_eq!(corner_alpha, 0);
    }

    #[test]
    fn grid_snap_detects_4x_pixel_blocks_and_palette_edits_pins_non_destructively() {
        let cell = 4u32;
        let gw = 12u32;
        let gh = 12u32;
        let w = gw * cell;
        let h = gh * cell;
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let gx = x / cell;
                let gy = y / cell;
                if gx >= 1 && gx <= 10 && gy >= 1 && gy <= 10 {
                    let col = if gx < 6 { [220, 80, 60, 255] } else { [50, 140, 220, 255] };
                    let p = ((y * w + x) * 4) as usize;
                    rgba[p..p + 4].copy_from_slice(&col);
                }
            }
        }
        let res = vectorize_rgba_part(
            w,
            h,
            &rgba,
            &VectorizeOptions {
                grid_snap: true,
                render_scale: 1.0,
                ..Default::default()
            },
        )
        .expect("grid_snap vectorize");
        assert!(res.regions.len() >= 2);
        assert!(res.grid_confidence >= 0.0);

        let edits = PaletteEdits {
            pinned_rgb: vec![[50, 140, 220]],
            excluded_rgb: vec![[220, 80, 60]],
        };
        let edited = quantize_oklab_regions(w, h, &rgba, &VectorizeOptions::default(), Some(&edits));
        assert!(edited.palette_rgb.contains(&[50, 140, 220]));
        assert!(!edited.palette_rgb.contains(&[220, 80, 60]));

        let via_opts = vectorize_rgba_part(
            w,
            h,
            &rgba,
            &VectorizeOptions {
                palette_edits: Some(edits),
                ..Default::default()
            },
        )
        .expect("vectorize with palette_edits");
        assert!(via_opts.palette_hex.iter().any(|c| c.eq_ignore_ascii_case("#328cdc")));
        assert!(!via_opts.palette_hex.iter().any(|c| c.eq_ignore_ascii_case("#dc503c")));
    }

    #[test]
    fn cleanup_regions_preserves_thinned_ink_pixels_in_tiny_dark_island() {
        let dark = srgb_u8_to_oklab([20, 20, 20]);
        let light = srgb_u8_to_oklab([220, 220, 220]);
        let mut idx = vec![Some(0); 9];
        idx[4] = Some(1);
        let mut ink = vec![false; 9];
        ink[4] = true;
        let (labels, palette) = cleanup_regions(3, 3, &mut idx, &[light, dark], &ink, 8);
        assert_ne!(labels[4], labels[0]);
        assert_eq!(palette[&labels[4]], 1);
    }

    #[test]
    fn cleanup_regions_cascading_small_merges_never_panics() {
        let p0 = srgb_u8_to_oklab([240, 240, 240]);
        let p1 = srgb_u8_to_oklab([200, 120, 120]);
        let p2 = srgb_u8_to_oklab([180, 110, 110]);
        let p3 = srgb_u8_to_oklab([150, 90, 90]);
        // Row of distinct 1px small regions followed by a large 4x4 region + tail 1px region touching merged pixels
        let mut idx = vec![Some(0); 20];
        idx[0] = Some(1);
        idx[1] = Some(2);
        idx[2] = Some(3);
        idx[19] = Some(1);
        // Adjacent 1px chain [1, 2, 3, 2, 1] across indices 0..5 where later merges touch stale labels
        idx[3] = Some(2);
        let ink = vec![false; 20];
        let (labels, palette) = cleanup_regions(5, 4, &mut idx, &[p0, p1, p2, p3], &ink, 8);
        for &l in &labels {
            if l != 0 {
                assert!(palette.contains_key(&l), "stale label {l} missing from palette map");
            }
        }
    }

    #[test]
    fn temporal_majority_removes_single_frame_noise_within_oklab_tol() {
        let w = 4u32;
        let h = 4u32;
        let base_col = [200u8, 120, 90, 255];
        let near_col = [204u8, 122, 92, 255]; // within 0.12 OKLab of base_col
        let outlier_col = [20u8, 220, 210, 255]; // distant single-frame speckle

        let mut f0 = vec![0u8; (w * h * 4) as usize];
        let mut f1 = vec![0u8; (w * h * 4) as usize];
        let mut f2 = vec![0u8; (w * h * 4) as usize];
        for i in 0..16 {
            let p = i * 4;
            f0[p..p + 4].copy_from_slice(&base_col);
            f1[p..p + 4].copy_from_slice(&near_col);
            f2[p..p + 4].copy_from_slice(&base_col);
        }
        // Single-frame speckle on frame 1 pixel 5
        f1[5 * 4..5 * 4 + 4].copy_from_slice(&outlier_col);

        let cleaned = apply_temporal_majority(
            &[(w, h, &f0), (w, h, &f1), (w, h, &f2)],
            TEMPORAL_MAJORITY_OKLAB_TOL,
        )
        .expect("temporal majority");
        assert_eq!(cleaned.len(), 3);
        assert_eq!(&cleaned[1][5 * 4..5 * 4 + 4], &base_col);
        assert_eq!(&cleaned[1][0..4], &near_col);
    }

    #[test]
    fn temporal_majority_preserves_moving_silhouette() {
        let (w, h) = (3u32, 1u32);
        let mut frames = [vec![0u8; 12], vec![0u8; 12], vec![0u8; 12]];
        for (frame, x) in frames.iter_mut().zip(0..3) {
            frame[x * 4..x * 4 + 4].copy_from_slice(&[200, 120, 90, 255]);
        }
        let cleaned = apply_temporal_majority(
            &[
                (w, h, &frames[0]),
                (w, h, &frames[1]),
                (w, h, &frames[2]),
            ],
            TEMPORAL_MAJORITY_OKLAB_TOL,
        )
        .expect("temporal majority");
        for (frame, output) in frames.iter().zip(cleaned) {
            assert_eq!(output, *frame);
        }
    }
}
