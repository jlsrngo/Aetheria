//! Feature tracking (`aetheria-motion`, roadmap M10) — deterministic marker tracking
//! over grayscale frame sequences, in the spirit of Blender's libmv tracking pipeline
//! (`intern/libmv/libmv/{tracking,autotrack}`) but implemented natively:
//!
//! - Harris corner detection for automatic track seeding (`autotrack`).
//! - Normalized cross-correlation (NCC) patch tracking with parabolic subpixel refinement.
//! - Forward track propagation with explicit lost-track handling (a lost track stays lost).
//!
//! All computations are pure functions of the input frames: identical sequences produce
//! bit-identical tracks. Camera solving from the resulting 2D tracks lives in
//! [`super::camera_solve`] (M11).

use serde::{Deserialize, Serialize};

/// Single-channel float image, row-major, values conventionally in `[0, 1]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GrayImage {
    pub width: u32,
    pub height: u32,
    pub data: Vec<f32>,
}

impl GrayImage {
    pub fn new(width: u32, height: u32, data: Vec<f32>) -> Result<Self, String> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .ok_or("[CHECK] Tracking image dimensions overflow")?;
        if data.len() != expected {
            return Err(format!(
                "[CHECK] Tracking image data length {} does not match {width}x{height}",
                data.len()
            ));
        }
        if data.iter().any(|v| !v.is_finite()) {
            return Err("[CHECK] Tracking image contains NaN/Inf".into());
        }
        Ok(Self {
            width,
            height,
            data,
        })
    }

    pub fn pixel(&self, x: i32, y: i32) -> f32 {
        if x < 0 || y < 0 || x as u32 >= self.width || y as u32 >= self.height {
            return 0.0;
        }
        self.data[y as usize * self.width as usize + x as usize]
    }
}

/// Tracking parameters (patch template size, search window, acceptance threshold).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TrackingConfig {
    pub patch_radius: i32,
    pub search_radius: i32,
    /// Minimum NCC score (`-1..=1`) to accept a tracked position.
    pub min_correlation: f32,
    /// Maximum auto-detected seed points.
    pub max_points: usize,
    /// Minimum pixel distance between auto-detected seeds.
    pub min_point_separation: f32,
    /// Relative Harris response threshold (fraction of the maximum response).
    pub corner_threshold_rel: f32,
    pub subpixel: bool,
}

impl Default for TrackingConfig {
    fn default() -> Self {
        Self {
            patch_radius: 4,
            search_radius: 6,
            min_correlation: 0.7,
            max_points: 200,
            min_point_separation: 5.0,
            corner_threshold_rel: 0.01,
            subpixel: true,
        }
    }
}

/// One accepted track observation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TrackPoint {
    pub x: f32,
    pub y: f32,
    pub score: f32,
}

/// A feature track across a frame sequence; positions are `None` before seeding is
/// impossible and after the track is lost (tracks never resurrect).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeatureTrack {
    pub id: usize,
    pub start_frame: usize,
    pub positions: Vec<Option<TrackPoint>>,
}

fn patch_samples(
    image: &GrayImage,
    cx: i32,
    cy: i32,
    radius: i32,
) -> Option<Vec<f32>> {
    if radius < 0 {
        return None;
    }
    let mut out = Vec::with_capacity(((2 * radius + 1) * (2 * radius + 1)) as usize);
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            let x = cx + dx;
            let y = cy + dy;
            if x < 0 || y < 0 || x as u32 >= image.width || y as u32 >= image.height {
                return None;
            }
            out.push(image.pixel(x, y));
        }
    }
    Some(out)
}

fn ncc(a: &[f32], b: &[f32]) -> Option<f32> {
    if a.len() != b.len() || a.is_empty() {
        return None;
    }
    let n = a.len() as f32;
    let ma: f32 = a.iter().sum::<f32>() / n;
    let mb: f32 = b.iter().sum::<f32>() / n;
    let mut num = 0.0f32;
    let mut da = 0.0f32;
    let mut db = 0.0f32;
    for (x, y) in a.iter().zip(b.iter()) {
        let xa = *x - ma;
        let yb = *y - mb;
        num += xa * yb;
        da += xa * xa;
        db += yb * yb;
    }
    if da <= 1e-12 || db <= 1e-12 {
        return None;
    }
    Some(num / (da.sqrt() * db.sqrt()))
}

/// Tracks one patch from `prev` to `curr` by exhaustive NCC search around `start`.
/// Returns the best position (with optional parabolic subpixel refinement) when its
/// correlation reaches `cfg.min_correlation`.
pub fn track_patch(
    prev: &GrayImage,
    curr: &GrayImage,
    start: (f32, f32),
    cfg: &TrackingConfig,
) -> Option<TrackPoint> {
    if prev.width != curr.width || prev.height != curr.height {
        return None;
    }
    let sx = start.0.round() as i32;
    let sy = start.1.round() as i32;
    let template = patch_samples(prev, sx, sy, cfg.patch_radius)?;
    let search = cfg.search_radius.max(0);

    let score_at = |cx: i32, cy: i32| -> Option<f32> {
        let candidate = patch_samples(curr, cx, cy, cfg.patch_radius)?;
        ncc(&template, &candidate)
    };

    let mut best: Option<(i32, i32, f32)> = None;
    for dy in -search..=search {
        for dx in -search..=search {
            let cx = sx + dx;
            let cy = sy + dy;
            let Some(score) = score_at(cx, cy) else { continue };
            if best.is_none_or(|(_, _, s)| score > s) {
                best = Some((cx, cy, score));
            }
        }
    }
    let (bx, by, score) = best?;
    if score < cfg.min_correlation {
        return None;
    }

    let (mut fx, mut fy) = (bx as f32, by as f32);
    if cfg.subpixel {
        let parabola = |sm: f32, s0: f32, sp: f32| -> f32 {
            let denom = sm - 2.0 * s0 + sp;
            if denom.abs() <= 1e-9 {
                0.0
            } else {
                (0.5 * (sm - sp) / denom).clamp(-0.5, 0.5)
            }
        };
        if let (Some(sm), Some(sp)) = (score_at(bx - 1, by), score_at(bx + 1, by)) {
            fx += parabola(sm, score, sp);
        }
        if let (Some(sm), Some(sp)) = (score_at(bx, by - 1), score_at(bx, by + 1)) {
            fy += parabola(sm, score, sp);
        }
    }
    Some(TrackPoint {
        x: fx,
        y: fy,
        score,
    })
}

/// Harris corner detection with greedy min-separation non-maximum suppression.
pub fn detect_corners(image: &GrayImage, cfg: &TrackingConfig) -> Vec<(f32, f32)> {
    let w = image.width as i32;
    let h = image.height as i32;
    let margin = (cfg.patch_radius + cfg.search_radius).max(1);
    if w <= 2 * margin || h <= 2 * margin || cfg.max_points == 0 {
        return Vec::new();
    }
    // Image gradients (central differences) and smoothed structure-tensor sums (3x3 box).
    let grad = |x: i32, y: i32| -> (f32, f32) {
        let ix = (image.pixel(x + 1, y) - image.pixel(x - 1, y)) * 0.5;
        let iy = (image.pixel(x, y + 1) - image.pixel(x, y - 1)) * 0.5;
        (ix, iy)
    };
    let mut scored: Vec<(f32, f32, f32)> = Vec::new(); // (response, x, y)
    let mut max_response = 0.0f32;
    for y in (margin..h - margin) {
        for x in (margin..w - margin) {
            let (mut sxx, mut syy, mut sxy) = (0.0f32, 0.0f32, 0.0f32);
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (gx, gy) = grad(x + dx, y + dy);
                    sxx += gx * gx;
                    syy += gy * gy;
                    sxy += gx * gy;
                }
            }
            let det = sxx * syy - sxy * sxy;
            let trace = sxx + syy;
            let response = det - 0.04 * trace * trace;
            if response > max_response {
                max_response = response;
            }
            scored.push((response, x as f32, y as f32));
        }
    }
    if max_response <= 0.0 {
        return Vec::new();
    }
    let threshold = cfg.corner_threshold_rel.clamp(0.0, 1.0) * max_response;
    scored.retain(|(r, _, _)| *r >= threshold);
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));

    let min_sep2 = cfg.min_point_separation.max(0.0).powi(2);
    let mut chosen: Vec<(f32, f32)> = Vec::new();
    for (_, x, y) in scored {
        if chosen.len() >= cfg.max_points {
            break;
        }
        let clear = chosen
            .iter()
            .all(|(cx, cy)| (x - cx) * (x - cx) + (y - cy) * (y - cy) >= min_sep2);
        if clear {
            chosen.push((x, y));
        }
    }
    chosen
}

/// Tracks every seed point forward through the sequence. Once a track is lost it stays
/// lost (`None` for all remaining frames).
pub fn track_sequence(
    frames: &[GrayImage],
    initial_points: &[(f32, f32)],
    cfg: &TrackingConfig,
) -> Result<Vec<FeatureTrack>, String> {
    if frames.is_empty() {
        return Err("[CHECK] Tracking needs at least one frame".into());
    }
    let (w, h) = (frames[0].width, frames[0].height);
    if frames.iter().any(|f| f.width != w || f.height != h) {
        return Err("[CHECK] Tracking frames must all share dimensions".into());
    }
    let mut tracks: Vec<FeatureTrack> = initial_points
        .iter()
        .enumerate()
        .map(|(id, &(x, y))| FeatureTrack {
            id,
            start_frame: 0,
            positions: vec![
                Some(TrackPoint {
                    x,
                    y,
                    score: 1.0,
                });
                frames.len()
            ],
        })
        .collect();

    for (id, track) in tracks.iter_mut().enumerate() {
        let mut current = initial_points[id];
        let mut alive = true;
        for f in 1..frames.len() {
            if !alive {
                track.positions[f] = None;
                continue;
            }
            match track_patch(&frames[f - 1], &frames[f], current, cfg) {
                Some(point) => {
                    current = (point.x, point.y);
                    track.positions[f] = Some(point);
                }
                None => {
                    alive = false;
                    track.positions[f] = None;
                }
            }
        }
    }
    Ok(tracks)
}

/// Automatic tracking: Harris-detect seeds on frame 0, then track them through the sequence.
pub fn autotrack_sequence(
    frames: &[GrayImage],
    cfg: &TrackingConfig,
) -> Result<Vec<FeatureTrack>, String> {
    if frames.is_empty() {
        return Err("[CHECK] Autotracking needs at least one frame".into());
    }
    let seeds = detect_corners(&frames[0], cfg);
    track_sequence(frames, &seeds, cfg)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash2(x: i32, y: i32) -> f32 {
        let s = ((x as f32) * 127.1 + (y as f32) * 311.7).sin() * 43758.5453;
        s.rem_euclid(1.0)
    }

    fn shifted_frame(w: u32, h: u32, shift_x: i32, shift_y: i32) -> GrayImage {
        let mut data = Vec::with_capacity((w * h) as usize);
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                data.push(hash2(x - shift_x, y - shift_y));
            }
        }
        GrayImage::new(w, h, data).unwrap()
    }

    #[test]
    fn patch_tracking_recovers_integer_pixel_motion() {
        let cfg = TrackingConfig::default();
        let f0 = shifted_frame(64, 48, 0, 0);
        let f1 = shifted_frame(64, 48, 2, 1);
        let f2 = shifted_frame(64, 48, 4, 2);

        let hit = track_patch(&f0, &f1, (30.0, 24.0), &cfg).expect("patch must track");
        assert!((hit.x - 32.0).abs() <= 0.75 && (hit.y - 25.0).abs() <= 0.75, "hit=({},{})", hit.x, hit.y);
        assert!(hit.score > 0.9);

        let tracks = track_sequence(&[f0, f1, f2], &[(30.0, 24.0)], &cfg).unwrap();
        assert_eq!(tracks.len(), 1);
        let last = tracks[0].positions[2].expect("track survives 2 frames");
        assert!((last.x - 34.0).abs() <= 0.75 && (last.y - 26.0).abs() <= 0.75);
    }

    #[test]
    fn lost_tracks_stay_lost_and_bad_inputs_are_rejected() {
        let cfg = TrackingConfig {
            search_radius: 2,
            ..Default::default()
        };
        let f0 = shifted_frame(64, 48, 0, 0);
        let f1 = shifted_frame(64, 48, 20, 0);
        let f2 = shifted_frame(64, 48, 22, 0);
        let tracks = track_sequence(&[f0, f1, f2], &[(30.0, 24.0)], &cfg).unwrap();
        assert!(tracks[0].positions[0].is_some());
        assert!(tracks[0].positions[1].is_none());
        assert!(tracks[0].positions[2].is_none(), "lost tracks never resurrect");

        assert!(track_sequence(&[], &[(1.0, 1.0)], &cfg).is_err());
        let other_size = shifted_frame(32, 32, 0, 0);
        let f0 = shifted_frame(64, 48, 0, 0);
        assert!(track_sequence(&[f0, other_size], &[(10.0, 10.0)], &cfg).is_err());
        assert!(GrayImage::new(4, 4, vec![0.0; 15]).is_err());
    }

    #[test]
    fn autotrack_seeds_corners_and_tracks_them() {
        // Checkerboard-ish texture with strong corners everywhere.
        let mut data = Vec::new();
        for y in 0..48 {
            for x in 0..64 {
                let checker = if (x / 8 + y / 8) % 2 == 0 { 0.9 } else { 0.1 };
                data.push(checker * 0.7 + hash2(x, y) * 0.3);
            }
        }
        let f0 = GrayImage::new(64, 48, data).unwrap();
        let cfg = TrackingConfig {
            max_points: 16,
            ..Default::default()
        };
        let corners = detect_corners(&f0, &cfg);
        assert!(!corners.is_empty() && corners.len() <= 16);

        let tracks = autotrack_sequence(&[f0.clone(), f0], &cfg).unwrap();
        assert_eq!(tracks.len(), corners.len());
        for track in &tracks {
            assert!(track.positions[1].is_some(), "identical frame must track at score 1");
        }
    }
}
