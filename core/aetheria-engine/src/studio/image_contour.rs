//! Silhouette scanning, held-prop detection, and dilated foreground UV matte extraction for
//! Aetheria's Option A (`Visual Understanding -> UniversalConstructionIR -> Forma`) character path.
//!
//! All measurements are returned in normalized primary-view box space (`x, y` in `[0, 1]`,
//! top-down Y) so the sculpt layer can map them consistently into Y-up metres and so the
//! orthographic texture projection used by the rigged `.glb` exporter lines up exactly.

#[derive(Debug, Clone)]
pub struct HeldStaffDetection {
    /// `-1.0` when the prop is on the viewer-left (`-X`), `+1.0` on the viewer-right (`+X`).
    pub side_sign: f32,
    pub x_top_norm: f32,
    pub x_bot_norm: f32,
    pub y_top_norm: f32,
    pub y_bot_norm: f32,
    pub pole_radius_norm: f32,
    pub pole_hex: String,
    /// `(center_x_norm, center_y_norm, radius_norm_x, hex_color)` of a glowing finial orb.
    pub orb: Option<(f32, f32, f32, String)>,
}

impl HeldStaffDetection {
    #[inline]
    pub fn x_at(&self, y_norm: f32) -> f32 {
        let span = (self.y_bot_norm - self.y_top_norm).max(1e-4);
        let t = ((y_norm - self.y_top_norm) / span).clamp(0.0, 1.0);
        self.x_top_norm + (self.x_bot_norm - self.x_top_norm) * t
    }
}

#[derive(Debug, Clone)]
pub struct SilhouetteCharacterScan {
    pub core_center_x_norm: f32,
    pub head_top_norm: f32,
    pub face_top_norm: f32,
    pub chin_norm: f32,
    pub face_center_x_norm: f32,
    pub face_w_norm: f32,
    pub face_detected: bool,
    pub ground_norm: f32,
    pub hair_hex: Option<String>,
    /// Normalized `[u, v]` of a clean interior hair pixel (never an outline or paper edge).
    pub hair_sample_uv: Option<[f32; 2]>,
    /// `(y_norm, left_x_norm, right_x_norm)` extents of hair-coloured pixels per band.
    pub hair_rows: Vec<(f32, f32, f32)>,
    /// `(y_norm, left_x_norm, right_x_norm)` main body silhouette span (held prop excluded).
    pub body_rows: Vec<(f32, f32, f32)>,
    pub leg_split_norm: Option<f32>,
    pub leg_centers_norm: Option<(f32, f32)>,
    /// Exposed-skin hand centroids `[viewer-left, viewer-right]` as `[x_norm, y_norm]`.
    pub hands: [Option<[f32; 2]>; 2],
    pub held_staff: Option<HeldStaffDetection>,
    pub chibi: bool,
}

impl SilhouetteCharacterScan {
    /// Interpolated main-body silhouette span `(left, right)` at `y_norm`.
    pub fn body_span_at(&self, y_norm: f32) -> (f32, f32) {
        if self.body_rows.is_empty() {
            return (0.25, 0.75);
        }
        let mut best = self.body_rows[0];
        for r in &self.body_rows {
            if (r.0 - y_norm).abs() < (best.0 - y_norm).abs() {
                best = *r;
            }
        }
        (best.1, best.2)
    }
}

pub struct BoxRaster<'a> {
    pub rgba: &'a [u8],
    pub img_w: u32,
    pub mask: &'a [bool],
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
}

impl<'a> BoxRaster<'a> {
    pub fn new(rgba: &'a [u8], img_w: u32, img_h: u32, mask: &'a [bool], box_px: [u32; 4]) -> Self {
        let x0 = box_px[0].min(img_w.saturating_sub(1));
        let y0 = box_px[1].min(img_h.saturating_sub(1));
        let x1 = box_px[2].clamp(x0, img_w.saturating_sub(1));
        let y1 = box_px[3].clamp(y0, img_h.saturating_sub(1));
        Self { rgba, img_w, mask, x0, y0, x1, y1 }
    }
    #[inline]
    pub fn bw(&self) -> f32 {
        (self.x1 - self.x0 + 1) as f32
    }
    #[inline]
    pub fn bh(&self) -> f32 {
        (self.y1 - self.y0 + 1) as f32
    }
    #[inline]
    pub fn row_of(&self, y_norm: f32) -> u32 {
        (self.y0 + (y_norm.clamp(0.0, 1.0) * (self.bh() - 1.0)).round() as u32).clamp(self.y0, self.y1)
    }
    #[inline]
    pub fn col_of(&self, x_norm: f32) -> u32 {
        (self.x0 + (x_norm.clamp(0.0, 1.0) * (self.bw() - 1.0)).round() as u32).clamp(self.x0, self.x1)
    }
    #[inline]
    pub fn xn(&self, x: u32) -> f32 {
        (x.saturating_sub(self.x0)) as f32 / self.bw()
    }
    #[inline]
    pub fn yn(&self, y: u32) -> f32 {
        (y.saturating_sub(self.y0)) as f32 / self.bh()
    }
    #[inline]
    pub fn fg(&self, x: u32, y: u32) -> bool {
        self.mask.get((y * self.img_w + x) as usize).copied().unwrap_or(false)
    }
    #[inline]
    pub fn rgb(&self, x: u32, y: u32) -> [u8; 3] {
        let p = ((y * self.img_w + x) * 4) as usize;
        if p + 2 < self.rgba.len() {
            [self.rgba[p], self.rgba[p + 1], self.rgba[p + 2]]
        } else {
            [0, 0, 0]
        }
    }

    /// Average foreground colour inside the normalized window, as `#rrggbb`.
    pub fn sample_hex(&self, win: [f32; 4]) -> Option<String> {
        let (cx0, cx1) = (self.col_of(win[0].min(win[2])), self.col_of(win[0].max(win[2])));
        let (ry0, ry1) = (self.row_of(win[1].min(win[3])), self.row_of(win[1].max(win[3])));
        let mut acc = [0u64; 3];
        let mut n = 0u64;
        for y in ry0..=ry1 {
            for x in cx0..=cx1 {
                if self.fg(x, y) {
                    let c = self.rgb(x, y);
                    acc[0] += c[0] as u64;
                    acc[1] += c[1] as u64;
                    acc[2] += c[2] as u64;
                    n += 1;
                }
            }
        }
        (n > 0).then(|| rgb_to_hex([(acc[0] / n) as u8, (acc[1] / n) as u8, (acc[2] / n) as u8]))
    }

    /// Contiguous foreground spans on row `y`, merging gaps `<= min_gap_px`.
    fn row_spans(&self, y: u32, min_gap_px: u32) -> Vec<(u32, u32)> {
        let mut spans = Vec::new();
        let mut run: Option<(u32, u32)> = None;
        for x in self.x0..=self.x1 {
            if !self.fg(x, y) {
                continue;
            }
            run = match run {
                Some((a, b)) if x - b <= min_gap_px + 1 => Some((a, x)),
                Some(done) => {
                    spans.push(done);
                    Some((x, x))
                }
                None => Some((x, x)),
            };
        }
        if let Some(done) = run {
            spans.push(done);
        }
        spans
    }
}

#[inline]
pub(crate) fn rgb_to_hex(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

#[inline]
fn rgb_luma(rgb: [u8; 3]) -> f32 {
    (0.2126 * rgb[0] as f32 + 0.7152 * rgb[1] as f32 + 0.0722 * rgb[2] as f32) / 255.0
}

#[inline]
fn rgb_sat(rgb: [u8; 3]) -> f32 {
    let mx = rgb[0].max(rgb[1]).max(rgb[2]) as f32;
    let mn = rgb[0].min(rgb[1]).min(rgb[2]) as f32;
    if mx > 1.0 {
        (mx - mn) / mx
    } else {
        0.0
    }
}

/// Bright warm skin test (rejects beige paper backgrounds, brown wood, and saturated orange hair).
#[inline]
fn is_skin(rgb: [u8; 3]) -> bool {
    let (r, g, b) = (rgb[0] as f32, rgb[1] as f32, rgb[2] as f32);
    if r < 185.0 || g < 135.0 || b < 95.0 {
        return false;
    }
    let gr = g / r;
    let br = b / r;
    let rb_diff = r - b;
    let gb_diff = g - b;
    // Skin is warm peach/cream (r > g > b, r-b >= 24) and less orange-saturated than ginger hair
    rgb[0] >= rgb[1]
        && rgb[1] >= rgb[2]
        && rb_diff >= 24.0
        && rb_diff <= 115.0
        && gb_diff >= 8.0
        && (0.72..=0.93).contains(&gr)
        && (0.50..=0.86).contains(&br)
}

#[inline]
fn is_glow(rgb: [u8; 3]) -> bool {
    let lum = rgb_luma(rgb);
    let warm = rgb[0] > rgb[1] && rgb[0] > rgb[2];
    (lum > 0.50 && rgb_sat(rgb) > 0.28 && !warm) || lum > 0.90
}

#[inline]
fn rgb_dist(a: [u8; 3], b: [u8; 3]) -> f32 {
    let d0 = a[0] as f32 - b[0] as f32;
    let d1 = a[1] as f32 - b[1] as f32;
    let d2 = a[2] as f32 - b[2] as f32;
    (d0 * d0 + d1 * d1 + d2 * d2).sqrt()
}

fn parse_hex(hex: &str) -> [u8; 3] {
    let h = hex.trim_start_matches('#');
    let p = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or("80"), 16).unwrap_or(128);
    [p(0), p(2), p(4)]
}

/// Fills interior holes in `mask` inside `box_px` via 4-neighbor BFS from exterior border pixels.
/// Prevents light skin/eyes/clothes enclosed by outlines from being punched out as background.
pub fn fill_interior_mask_holes(mask: &[bool], img_w: u32, img_h: u32, box_px: [u32; 4]) -> Vec<bool> {
    let x0 = box_px[0].min(img_w.saturating_sub(1));
    let y0 = box_px[1].min(img_h.saturating_sub(1));
    let x1 = box_px[2].clamp(x0, img_w.saturating_sub(1));
    let y1 = box_px[3].clamp(y0, img_h.saturating_sub(1));
    let bw = (x1 - x0 + 1) as usize;
    let bh = (y1 - y0 + 1) as usize;
    let mut exterior = vec![false; bw * bh];
    let mut queue = std::collections::VecDeque::new();

    let push_if_bg = |lx: usize, ly: usize, exterior: &mut [bool], queue: &mut std::collections::VecDeque<(usize, usize)>| {
        let li = ly * bw + lx;
        if exterior[li] {
            return;
        }
        let gx = x0 as usize + lx;
        let gy = y0 as usize + ly;
        let gi = gy * (img_w as usize) + gx;
        if gi < mask.len() && !mask[gi] {
            exterior[li] = true;
            queue.push_back((lx, ly));
        }
    };

    for lx in 0..bw {
        push_if_bg(lx, 0, &mut exterior, &mut queue);
        push_if_bg(lx, bh - 1, &mut exterior, &mut queue);
    }
    for ly in 0..bh {
        push_if_bg(0, ly, &mut exterior, &mut queue);
        push_if_bg(bw - 1, ly, &mut exterior, &mut queue);
    }

    while let Some((cx, cy)) = queue.pop_front() {
        if cx > 0 {
            push_if_bg(cx - 1, cy, &mut exterior, &mut queue);
        }
        if cx + 1 < bw {
            push_if_bg(cx + 1, cy, &mut exterior, &mut queue);
        }
        if cy > 0 {
            push_if_bg(cx, cy - 1, &mut exterior, &mut queue);
        }
        if cy + 1 < bh {
            push_if_bg(cx, cy + 1, &mut exterior, &mut queue);
        }
    }

    let mut solid = mask.to_vec();
    for ly in 0..bh {
        for lx in 0..bw {
            if !exterior[ly * bw + lx] {
                let gi = (y0 as usize + ly) * (img_w as usize) + (x0 as usize + lx);
                if gi < solid.len() {
                    solid[gi] = true;
                }
            }
        }
    }
    solid
}

/// Crops primary view `box_px`, fills interior foreground holes so face/eyes/skin stay 100% intact,
/// bleeds silhouette edge colours outward over exterior background pixels, downsizes to `<= 512px`,
/// and encodes an opaque PNG.
pub fn build_projected_foreground_texture_png(
    rgba: &[u8],
    img_w: u32,
    img_h: u32,
    mask: &[bool],
    box_px: [u32; 4],
) -> Result<Vec<u8>, String> {
    let solid_mask = fill_interior_mask_holes(mask, img_w, img_h, box_px);
    let r = BoxRaster::new(rgba, img_w, img_h, &solid_mask, box_px);
    let (bw, bh) = (r.bw() as u32, r.bh() as u32);
    let scale = (bw.max(bh) as f32 / 512.0).max(1.0);
    let tw = ((bw as f32 / scale).round() as u32).clamp(16, 512);
    let th = ((bh as f32 / scale).round() as u32).clamp(16, 512);
    let n = (tw * th) as usize;
    let mut rgb = vec![[0u8; 3]; n];
    let mut fg = vec![false; n];

    for ty in 0..th {
        let sy0 = r.y0 + ty * bh / th;
        let sy1 = (r.y0 + ((ty + 1) * bh).div_ceil(th)).min(r.y1 + 1).max(sy0 + 1);
        for tx in 0..tw {
            let sx0 = r.x0 + tx * bw / tw;
            let sx1 = (r.x0 + ((tx + 1) * bw).div_ceil(tw)).min(r.x1 + 1).max(sx0 + 1);
            let mut acc = [0u32; 3];
            let mut cnt = 0u32;
            for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    if r.fg(sx, sy) {
                        let c = r.rgb(sx, sy);
                        acc[0] += c[0] as u32;
                        acc[1] += c[1] as u32;
                        acc[2] += c[2] as u32;
                        cnt += 1;
                    }
                }
            }
            if cnt > 0 {
                let i = (ty * tw + tx) as usize;
                rgb[i] = [(acc[0] / cnt) as u8, (acc[1] / cnt) as u8, (acc[2] / cnt) as u8];
                fg[i] = true;
            }
        }
    }

    for _ in 0..32 {
        let mut changed = false;
        let prev_fg = fg.clone();
        let prev_rgb = rgb.clone();
        for ty in 0..th as i32 {
            for tx in 0..tw as i32 {
                let i = (ty as u32 * tw + tx as u32) as usize;
                if prev_fg[i] {
                    continue;
                }
                let mut acc = [0u32; 3];
                let mut cnt = 0u32;
                for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1)] {
                    let (nx, ny) = (tx + dx, ty + dy);
                    if nx < 0 || ny < 0 || nx >= tw as i32 || ny >= th as i32 {
                        continue;
                    }
                    let ni = (ny as u32 * tw + nx as u32) as usize;
                    if prev_fg[ni] {
                        acc[0] += prev_rgb[ni][0] as u32;
                        acc[1] += prev_rgb[ni][1] as u32;
                        acc[2] += prev_rgb[ni][2] as u32;
                        cnt += 1;
                    }
                }
                if cnt > 0 {
                    rgb[i] = [(acc[0] / cnt) as u8, (acc[1] / cnt) as u8, (acc[2] / cnt) as u8];
                    fg[i] = true;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }

    // Far-exterior residue: inherit nearest filled pixel along the row (or neutral mid-grey).
    for ty in 0..th {
        let row = (ty * tw) as usize;
        let first = (0..tw as usize).find(|&x| fg[row + x]).map(|x| rgb[row + x]);
        let mut last = first.unwrap_or([128, 120, 116]);
        for x in 0..tw as usize {
            if fg[row + x] {
                last = rgb[row + x];
            } else {
                rgb[row + x] = last;
            }
        }
    }

    let mut out = Vec::with_capacity(n * 4);
    for c in rgb {
        out.extend_from_slice(&[c[0], c[1], c[2], 255]);
    }
    aetheria_rig::encode_rgba_png(tw, th, out)
}

fn detect_held_staff_on_side(r: &BoxRaster<'_>, core_cx: f32, is_left: bool) -> Option<HeldStaffDetection> {
    let min_gap = ((r.bw() * 0.025).round() as u32).max(2);
    const BINS: usize = 64;
    let mut samples: Vec<(f32, f32, f32)> = Vec::new();
    for b in 0..BINS {
        let yn = (b as f32 + 0.5) / BINS as f32;
        let y = r.row_of(yn);
        let spans = r.row_spans(y, min_gap);
        if spans.len() < 2 {
            continue;
        }
        let pick = if is_left { spans.first() } else { spans.last() };
        if let Some(&(a, b2)) = pick {
            let cx = (r.xn(a) + r.xn(b2)) * 0.5;
            let wn = (b2 - a + 1) as f32 / r.bw();
            let side_ok = if is_left { cx < core_cx - 0.14 } else { cx > core_cx + 0.14 };
            // Only thin shaft segments feed the straight-line fit (finials/orbs are searched above y_top)
            if side_ok && wn <= 0.09 {
                samples.push((yn, cx, wn));
            }
        }
    }
    if samples.len() < 8 {
        return None;
    }
    // Least-squares line fit x = a + b*y (staffs are frequently tilted)
    let n = samples.len() as f32;
    let my = samples.iter().map(|s| s.0).sum::<f32>() / n;
    let mx = samples.iter().map(|s| s.1).sum::<f32>() / n;
    let sxy = samples.iter().map(|s| (s.0 - my) * (s.1 - mx)).sum::<f32>();
    let syy = samples.iter().map(|s| (s.0 - my) * (s.0 - my)).sum::<f32>().max(1e-6);
    let slope = sxy / syy;
    let resid = (samples
        .iter()
        .map(|s| {
            let e = s.1 - (mx + slope * (s.0 - my));
            e * e
        })
        .sum::<f32>()
        / n)
        .sqrt();
    if resid > 0.032 || slope.abs() > 0.45 {
        return None;
    }
    let mut y_top = samples.iter().map(|s| s.0).fold(1.0f32, f32::min);
    let mut y_bot = samples.iter().map(|s| s.0).fold(0.0f32, f32::max);
    if y_bot - y_top < 0.20 {
        return None;
    }
    let line_x = |y: f32| mx + slope * (y - my);
    // Extend shaft downward through hand/cloak overlap as long as foreground exists along the fitted line
    let mut ext_y = y_bot;
    while ext_y + 0.02 <= 0.96 {
        let ny = ext_y + 0.02;
        let nx = line_x(ny);
        if (0.02..=0.98).contains(&nx) && r.fg(r.col_of(nx), r.row_of(ny)) {
            ext_y = ny;
        } else {
            break;
        }
    }
    y_bot = ext_y;
    if y_bot - y_top < 0.44 {
        return None;
    }
    let mut widths: Vec<f32> = samples.iter().map(|s| s.2).collect();
    widths.sort_by(|a, b| a.total_cmp(b));
    let med_w = widths[widths.len() / 2].clamp(0.008, 0.05);

    // Pole colour from mid-shaft samples
    let mut acc = [0u64; 3];
    let mut cnt = 0u64;
    for &(yn, cx, _) in samples.iter().filter(|s| s.0 > y_top + 0.15 && s.0 < y_bot - 0.08) {
        let c = r.rgb(r.col_of(cx), r.row_of(yn));
        acc[0] += c[0] as u64;
        acc[1] += c[1] as u64;
        acc[2] += c[2] as u64;
        cnt += 1;
    }
    let pole_hex = if cnt > 0 {
        rgb_to_hex([(acc[0] / cnt) as u8, (acc[1] / cnt) as u8, (acc[2] / cnt) as u8])
    } else {
        "#5b4a48".into()
    };

    // Glowing finial orb search above / around the pole top
    let tx = line_x(y_top);
    let (wx0, wx1) = (r.col_of(tx - 0.16), r.col_of(tx + 0.16));
    let (wy0, wy1) = (r.row_of(0.0), r.row_of(y_top + 0.06));
    let mut gx = 0.0f32;
    let mut gy = 0.0f32;
    let mut gacc = [0u64; 3];
    let mut gcnt = 0u64;
    let mut top_fg = y_top;
    for y in wy0..=wy1 {
        for x in wx0..=wx1 {
            if !r.fg(x, y) {
                continue;
            }
            top_fg = top_fg.min(r.yn(y));
            let c = r.rgb(x, y);
            if is_glow(c) && !is_skin(c) {
                gx += r.xn(x);
                gy += r.yn(y);
                gacc[0] += c[0] as u64;
                gacc[1] += c[1] as u64;
                gacc[2] += c[2] as u64;
                gcnt += 1;
            }
        }
    }
    let min_glow = ((r.bw() * r.bh()) * 0.0006) as u64;
    let orb = (gcnt >= min_glow.max(6)).then(|| {
        let area = gcnt as f32;
        let rad_px = (area / std::f32::consts::PI).sqrt();
        (
            gx / gcnt as f32,
            gy / gcnt as f32,
            (rad_px / r.bw()).clamp(0.02, 0.10),
            rgb_to_hex([(gacc[0] / gcnt) as u8, (gacc[1] / gcnt) as u8, (gacc[2] / gcnt) as u8]),
        )
    });
    if orb.is_some() {
        y_top = y_top.min(top_fg + 0.01);
    } else if samples.len() < 16 {
        return None;
    }

    Some(HeldStaffDetection {
        side_sign: if is_left { -1.0 } else { 1.0 },
        x_top_norm: line_x(y_top),
        x_bot_norm: line_x(y_bot),
        y_top_norm: y_top,
        y_bot_norm: y_bot,
        pole_radius_norm: (med_w * 0.5).clamp(0.006, 0.03),
        pole_hex,
        orb,
    })
}

/// Scans the foreground character silhouette: detached held prop, face/skin rows, hair-colour
/// envelope, body span strata, leg split, and exposed hands — all in normalized box space.
pub fn scan_character_silhouette(
    rgba: &[u8],
    img_w: u32,
    img_h: u32,
    mask: &[bool],
    box_px: [u32; 4],
) -> SilhouetteCharacterScan {
    let solid_mask = fill_interior_mask_holes(mask, img_w, img_h, box_px);
    let r = BoxRaster::new(rgba, img_w, img_h, &solid_mask, box_px);
    let min_gap = ((r.bw() * 0.025).round() as u32).max(2);

    // Pass 1: coarse core centre from widest spans in the upper/middle body
    let mut wacc = 0.0f32;
    let mut wsum = 0.0f32;
    for s in 0..40 {
        let yn = 0.12 + 0.6 * (s as f32 / 39.0);
        let spans = r.row_spans(r.row_of(yn), min_gap);
        if let Some(&(a, b)) = spans.iter().max_by_key(|(a, b)| b - a) {
            let w = (b - a + 1) as f32 / r.bw();
            wacc += 0.5 * (r.xn(a) + r.xn(b)) * w;
            wsum += w;
        }
    }
    let core_cx = if wsum > 1e-4 { (wacc / wsum).clamp(0.2, 0.8) } else { 0.5 };

    let held_staff = match (
        detect_held_staff_on_side(&r, core_cx, true),
        detect_held_staff_on_side(&r, core_cx, false),
    ) {
        (Some(l), Some(rr)) => Some(if l.orb.is_some() || rr.orb.is_none() { l } else { rr }),
        (a, b) => a.or(b),
    };
    let is_staff_span = |a: u32, b: u32, yn: f32| -> bool {
        held_staff.as_ref().is_some_and(|st| {
            let cx = 0.5 * (r.xn(a) + r.xn(b));
            let w = (b - a + 1) as f32 / r.bw();
            yn >= st.y_top_norm - 0.02 && (cx - st.x_at(yn)).abs() < 0.06 && w < 0.12
        })
    };

    // Body rows (prop excluded)
    let mut body_rows = Vec::with_capacity(64);
    for s in 0..64 {
        let yn = (s as f32 + 0.5) / 64.0;
        let spans: Vec<(u32, u32)> = r
            .row_spans(r.row_of(yn), min_gap)
            .into_iter()
            .filter(|&(a, b)| !is_staff_span(a, b, yn))
            .collect();
        if spans.is_empty() {
            continue;
        }
        let near: Vec<&(u32, u32)> = spans
            .iter()
            .filter(|(a, b)| r.xn(*b) > core_cx - 0.45 && r.xn(*a) < core_cx + 0.45)
            .collect();
        if let (Some(f), Some(l)) = (near.first(), near.last()) {
            body_rows.push((yn, r.xn(f.0), r.xn(l.1) + 1.0 / r.bw()));
        }
    }

    // Head top: first row with foreground in the central band
    let mut head_top = 0.0f32;
    'outer: for y in r.y0..=r.y1 {
        for x in r.col_of(core_cx - 0.07)..=r.col_of(core_cx + 0.07) {
            if r.fg(x, y) {
                head_top = r.yn(y);
                break 'outer;
            }
        }
    }

    // Face rows from skin density in the upper 34% of the character
    let (fx0, fx1) = (r.col_of(core_cx - 0.24), r.col_of(core_cx + 0.24));
    let (fy0, fy1) = (r.row_of(head_top), r.row_of((head_top + 0.34).min(0.45)));
    let mut row_skin: Vec<(u32, u32, u32, u32)> = Vec::new(); // (y, count, minx, maxx)
    for y in fy0..=fy1 {
        let (mut c, mut mn, mut mxx) = (0u32, u32::MAX, 0u32);
        for x in fx0..=fx1 {
            if r.fg(x, y) && is_skin(r.rgb(x, y)) {
                c += 1;
                mn = mn.min(x);
                mxx = mxx.max(x);
            }
        }
        row_skin.push((y, c, mn, mxx));
    }
    let max_c = row_skin.iter().map(|t| t.1).max().unwrap_or(0);
    let face_detected = max_c as f32 >= (r.bw() * 0.04).max(3.0);
    let (mut face_top, mut chin, mut face_cx, mut face_w) = (head_top + 0.03, head_top + 0.18, core_cx, 0.18);
    if face_detected {
        let thr = (max_c as f32 * 0.42) as u32;
        let peak = row_skin.iter().position(|t| t.1 == max_c).unwrap_or(0);
        let mut a = peak;
        while a > 0 && row_skin[a - 1].1 >= thr {
            a -= 1;
        }
        let mut b = peak;
        let mut gap = 0usize;
        let mut last_good = peak;
        while b + 1 < row_skin.len() {
            b += 1;
            if row_skin[b].1 >= thr {
                last_good = b;
                gap = 0;
            } else {
                gap += 1;
                if gap > (row_skin.len() / 35).max(2) {
                    break;
                }
            }
        }
        face_top = r.yn(row_skin[a].0);
        chin = r.yn(row_skin[last_good].0).min(head_top + 0.28);
        let pk = row_skin[peak];
        face_cx = 0.5 * (r.xn(pk.2) + r.xn(pk.3));
        face_w = ((pk.3 - pk.2 + 1) as f32 / r.bw()).clamp(0.10, 0.42);
    }

    // Leg split: longest run of rows (lower body) showing >= 2 central spans
    let mut best_run: Option<(f32, f32)> = None;
    let mut cur: Option<(f32, f32)> = None;
    let mut leg_pair_at: Vec<(f32, f32, f32)> = Vec::new();
    for s in 0..80 {
        let yn = 0.55 + 0.45 * (s as f32 / 79.0);
        let spans: Vec<(u32, u32)> = r
            .row_spans(r.row_of(yn), min_gap)
            .into_iter()
            .filter(|&(a, b)| !is_staff_span(a, b, yn))
            .filter(|&(a, b)| {
                let cx = 0.5 * (r.xn(a) + r.xn(b));
                (cx - face_cx).abs() < 0.30 && (b - a + 1) as f32 / r.bw() > 0.025
            })
            .collect();
        if spans.len() >= 2 {
            let l = &spans[0];
            let rr = &spans[spans.len() - 1];
            leg_pair_at.push((yn, 0.5 * (r.xn(l.0) + r.xn(l.1)), 0.5 * (r.xn(rr.0) + r.xn(rr.1))));
            cur = Some(cur.map_or((yn, yn), |(a, _)| (a, yn)));
        } else if let Some(run) = cur.take() {
            if best_run.map_or(true, |b| run.1 - run.0 > b.1 - b.0) {
                best_run = Some(run);
            }
        }
    }
    if let Some(run) = cur {
        if best_run.map_or(true, |b| run.1 - run.0 > b.1 - b.0) {
            best_run = Some(run);
        }
    }
    let best_run = best_run.filter(|run| run.1 - run.0 > 0.04);
    let leg_split_norm = best_run.map(|run| run.0);
    let ground_norm = best_run.map(|run| (run.1 + 0.01).min(1.0)).unwrap_or(1.0);
    let leg_centers_norm = best_run.and_then(|run| {
        let pts: Vec<&(f32, f32, f32)> =
            leg_pair_at.iter().filter(|p| p.0 >= run.0 && p.0 <= run.1).collect();
        (!pts.is_empty()).then(|| {
            let n = pts.len() as f32;
            (pts.iter().map(|p| p.1).sum::<f32>() / n, pts.iter().map(|p| p.2).sum::<f32>() / n)
        })
    });

    // Hair colour: skip dark ink outlines (luma < 0.20) so we measure the true hair hue
    let hair_rgb = {
        let (hx0, hx1) = (r.col_of(face_cx - face_w * 0.55), r.col_of(face_cx + face_w * 0.55));
        let (hy0, hy1) = (r.row_of(head_top + 0.01), r.row_of((face_top + 0.01).max(head_top + 0.03)));
        let mut acc = [0u64; 3];
        let mut n = 0u64;
        for y in hy0..=hy1 {
            for x in hx0..=hx1 {
                let c = r.rgb(x, y);
                if r.fg(x, y) && !is_skin(c) && rgb_luma(c) > 0.20 {
                    acc[0] += c[0] as u64;
                    acc[1] += c[1] as u64;
                    acc[2] += c[2] as u64;
                    n += 1;
                }
            }
        }
        if n < 4 {
            for y in hy0..=hy1 {
                for x in hx0..=hx1 {
                    let c = r.rgb(x, y);
                    if r.fg(x, y) && !is_skin(c) {
                        acc[0] += c[0] as u64;
                        acc[1] += c[1] as u64;
                        acc[2] += c[2] as u64;
                        n += 1;
                    }
                }
            }
        }
        (n >= 4).then(|| [(acc[0] / n) as u8, (acc[1] / n) as u8, (acc[2] / n) as u8])
    };

    let hair_limit = leg_split_norm.unwrap_or(0.8).min(head_top + 0.56);
    let mut hair_rows = Vec::new();
    let mut hair_sample_uv: Option<[f32; 2]> = None;
    let mut best_hair_dist = f32::INFINITY;
    if let Some(hc) = hair_rgb {
        let hc_sat = rgb_sat(hc);
        let max_gap_px = ((r.bw() * 0.03).round() as u32).max(2);
        let cx_col = r.col_of(face_cx);
        let mut yn = head_top;
        while yn <= hair_limit {
            let y = r.row_of(yn);
            // Find the foreground span connected to the character's head/body so hair never jumps across air onto a held staff
            let mut span_l = cx_col;
            let mut span_r = cx_col;
            let mut gap = 0u32;
            for x in (r.x0..=cx_col).rev() {
                if r.fg(x, y) {
                    span_l = x;
                    gap = 0;
                } else {
                    gap += 1;
                    if gap > max_gap_px {
                        break;
                    }
                }
            }
            gap = 0;
            for x in cx_col..=r.x1 {
                if r.fg(x, y) {
                    span_r = x;
                    gap = 0;
                } else {
                    gap += 1;
                    if gap > max_gap_px {
                        break;
                    }
                }
            }
            let (mut mn, mut mxx, mut c) = (u32::MAX, 0u32, 0u32);
            for x in span_l..=span_r {
                if !r.fg(x, y) {
                    continue;
                }
                if held_staff.as_ref().is_some_and(|st| (r.xn(x) - st.x_at(yn)).abs() < 0.08) {
                    continue;
                }
                let px = r.rgb(x, y);
                let d = rgb_dist(px, hc);
                let sat_ok = hc_sat < 0.25 || rgb_sat(px) >= hc_sat * 0.55;
                if d < 64.0 && sat_ok && rgb_luma(px) > 0.16 {
                    mn = mn.min(x);
                    mxx = mxx.max(x);
                    c += 1;
                    if d < best_hair_dist && yn >= head_top + 0.025 && yn <= face_top + 0.04 {
                        best_hair_dist = d;
                        hair_sample_uv = Some([r.xn(x), yn]);
                    }
                }
            }
            if c >= 4 {
                hair_rows.push((yn, r.xn(mn), r.xn(mxx)));
            }
            yn += 0.012;
        }
    }

    // Exposed hands: skin clusters below the chin and above the leg split
    let mut hands = [None, None];
    {
        let (hy0, hy1) = (r.row_of(chin + 0.04), r.row_of(leg_split_norm.unwrap_or(0.85) - 0.02));
        let mut acc = [[0.0f32; 3]; 2];
        for y in hy0..=hy1 {
            for x in r.x0..=r.x1 {
                if r.fg(x, y) && is_skin(r.rgb(x, y)) {
                    let side = usize::from(r.xn(x) >= face_cx);
                    acc[side][0] += r.xn(x);
                    acc[side][1] += r.yn(y);
                    acc[side][2] += 1.0;
                }
            }
        }
        let min_px = (r.bw() * r.bh() * 0.0012).max(8.0);
        for side in 0..2 {
            if acc[side][2] >= min_px {
                hands[side] = Some([acc[side][0] / acc[side][2], acc[side][1] / acc[side][2]]);
            }
        }
    }

    let char_span = (ground_norm - head_top).max(0.2);
    let chibi = face_detected && (chin - head_top) / char_span > 0.20;

    SilhouetteCharacterScan {
        core_center_x_norm: core_cx,
        head_top_norm: head_top,
        face_top_norm: face_top,
        chin_norm: chin.max(face_top + 0.03),
        face_center_x_norm: face_cx,
        face_w_norm: face_w,
        face_detected,
        ground_norm,
        hair_hex: hair_rgb.map(rgb_to_hex),
        hair_sample_uv,
        hair_rows,
        body_rows,
        leg_split_norm,
        leg_centers_norm,
        hands,
        held_staff,
        chibi,
    }
}

/// Returns the nominal hex colour used as fallback when no region sample is available.
pub fn hex_or(hex: Option<String>, fallback: &str) -> String {
    hex.unwrap_or_else(|| fallback.to_string())
}

/// Scales an `#rrggbb` colour's brightness (used for rim/back variants).
pub fn shade_hex(hex: &str, k: f32) -> String {
    let c = parse_hex(hex);
    rgb_to_hex([
        (c[0] as f32 * k).clamp(0.0, 255.0) as u8,
        (c[1] as f32 * k).clamp(0.0, 255.0) as u8,
        (c[2] as f32 * k).clamp(0.0, 255.0) as u8,
    ])
}
