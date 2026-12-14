//! Grease Pencil inbetweening (kernel parity K-GP8, section II.1): stroke
//! interpolation between keyframes with auto-flip correction, padded
//! resampling to a common point count, per-attribute interpolation
//! (position, Bezier handles, radius, color) under the Blender easing
//! families (`BLI_easing` at the pinned revision, operator defaults
//! back=1.702, amplitude=0.15, period=0.15), and full sequence generation.
//! Stroke data is plain slices/records so `geometry` stays independent of
//! the `scene-core` datablock; callers convert at the bridge boundary.

use super::{smooth_stroke, stroke_length};
use crate::core::math::Vec3;

/// One GP stroke in geometry-space interop form: points with Bezier
/// handles, per-point radius and RGBA color, and a cyclic flag.
#[derive(Debug, Clone, PartialEq)]
pub struct GpStrokeData {
    pub points: Vec<Vec3>,
    pub handles_left: Vec<Vec3>,
    pub handles_right: Vec<Vec3>,
    pub radii: Vec<f64>,
    pub colors: Vec<[f64; 4]>,
    pub cyclic: bool,
}

impl GpStrokeData {
    /// Stroke from points only: handles on the points, radius 1, opaque black.
    pub fn new(points: Vec<Vec3>) -> Self {
        let n = points.len();
        Self {
            handles_left: points.clone(),
            handles_right: points.clone(),
            points,
            radii: vec![1.0; n],
            colors: vec![[0.0, 0.0, 0.0, 1.0]; n],
            cyclic: false,
        }
    }

    pub fn with_radii_colors_cyclic(
        points: Vec<Vec3>,
        radii: Vec<f64>,
        colors: Vec<[f64; 4]>,
        cyclic: bool,
    ) -> Self {
        let mut s = Self::new(points);
        s.radii = radii;
        s.colors = colors;
        s.cyclic = cyclic;
        s
    }

    fn handle_left_at(&self, i: usize) -> Vec3 {
        self.handles_left
            .get(i)
            .copied()
            .unwrap_or_else(|| self.points[i.min(self.points.len().saturating_sub(1))])
    }

    fn handle_right_at(&self, i: usize) -> Vec3 {
        self.handles_right
            .get(i)
            .copied()
            .unwrap_or_else(|| self.points[i.min(self.points.len().saturating_sub(1))])
    }

    fn radius_at(&self, i: usize) -> f64 {
        if self.radii.is_empty() {
            1.0
        } else {
            self.radii[i.min(self.radii.len() - 1)]
        }
    }

    fn color_at(&self, i: usize) -> [f64; 4] {
        if self.colors.is_empty() {
            [0.0, 0.0, 0.0, 1.0]
        } else {
            self.colors[i.min(self.colors.len() - 1)]
        }
    }

    /// Stroke drawn in the opposite direction (points reversed, left/right
    /// handles swapped accordingly).
    pub fn reversed(&self) -> Self {
        let n = self.points.len();
        let points: Vec<Vec3> = self.points.iter().rev().copied().collect();
        let handles_left: Vec<Vec3> = (0..n)
            .map(|i| self.handle_right_at(n - 1 - i))
            .collect();
        let handles_right: Vec<Vec3> = (0..n)
            .map(|i| self.handle_left_at(n - 1 - i))
            .collect();
        Self {
            points,
            handles_left,
            handles_right,
            radii: (0..n).map(|i| self.radius_at(n - 1 - i)).collect(),
            colors: (0..n).map(|i| self.color_at(n - 1 - i)).collect(),
            cyclic: self.cyclic,
        }
    }
}

/// Easing families of the GP interpolate operator (`InterpolationType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpEaseKind {
    Linear,
    Sine,
    Quad,
    Cubic,
    Quart,
    Quint,
    Expo,
    Circ,
    Back,
    Bounce,
    Elastic,
    CustomCurve,
}

/// Easing direction (`eBezTriple_Easing` subset; Auto resolves to Out,
/// matching the operator switch defaults at the pin).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GpEaseDir {
    In,
    #[default]
    Out,
    InOut,
}

/// Numeric easing parameters (operator defaults at the pin).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GpEasingParams {
    pub back: f64,
    pub amplitude: f64,
    pub period: f64,
    #[serde(default)]
    pub custom_curve: Vec<(f64, f64)>,
}

impl Default for GpEasingParams {
    fn default() -> Self {
        Self {
            back: 1.702,
            amplitude: 0.15,
            period: 0.15,
            custom_curve: Vec::new(),
        }
    }
}

fn eval_custom_curve(curve: &[(f64, f64)], t: f64) -> f64 {
    let mut pts: Vec<(f64, f64)> = curve
        .iter()
        .copied()
        .filter(|(x, y)| x.is_finite() && y.is_finite())
        .collect();
    if pts.is_empty() {
        return t;
    }
    pts.sort_by(|a, b| a.0.total_cmp(&b.0));
    if t <= pts[0].0 {
        return pts[0].1;
    }
    let last = pts[pts.len() - 1];
    if t >= last.0 {
        return last.1;
    }
    for w in pts.windows(2) {
        let (x0, y0) = w[0];
        let (x1, y1) = w[1];
        if t <= x1 {
            let dx = x1 - x0;
            if dx <= 1e-12 {
                return y1;
            }
            let u = ((t - x0) / dx).clamp(0.0, 1.0);
            let s = u * u * (3.0 - 2.0 * u);
            return y0 + (y1 - y0) * s;
        }
    }
    last.1
}

fn bounce_out_unit(t: f64) -> f64 {
    if t < 1.0 / 2.75 {
        7.5625 * t * t
    } else if t < 2.0 / 2.75 {
        let t = t - 1.5 / 2.75;
        7.5625 * t * t + 0.75
    } else if t < 2.5 / 2.75 {
        let t = t - 2.25 / 2.75;
        7.5625 * t * t + 0.9375
    } else {
        let t = t - 2.625 / 2.75;
        7.5625 * t * t + 0.984375
    }
}

fn elastic_blend(time: f64, amplitude: f64, s: f64, mut f: f64) -> f64 {
    // BLI_easing elastic_blend with change=duration=1.
    let t = s.abs();
    if amplitude != 0.0 {
        f *= amplitude;
    } else {
        f = 0.0;
    }
    if time.abs() < t && t > 0.0 {
        let l = time.abs() / t;
        f = f * l + (1.0 - l);
    }
    f
}

fn elastic_in_unit(t: f64, params: &GpEasingParams) -> f64 {
    if t == 0.0 {
        return 0.0;
    }
    if t == 1.0 {
        return 1.0;
    }
    let time = t - 1.0;
    let mut amplitude = params.amplitude;
    let mut period = params.period;
    if period == 0.0 {
        period = 0.3;
    }
    let mut f = 1.0;
    let s;
    if amplitude == 0.0 || amplitude < 1.0 {
        s = period / 4.0;
        f = elastic_blend(time, amplitude, s, f);
        amplitude = 1.0;
    } else {
        s = period / (2.0 * std::f64::consts::PI) * (1.0f64 / amplitude).asin();
    }
    -f * (amplitude * (2f64).powf(10.0 * time) * ((time - s) * 2.0 * std::f64::consts::PI / period).sin())
}

fn elastic_out_unit(t: f64, params: &GpEasingParams) -> f64 {
    if t == 0.0 {
        return 0.0;
    }
    if t == 1.0 {
        return 1.0;
    }
    let time = -t;
    let mut amplitude = params.amplitude;
    let mut period = params.period;
    if period == 0.0 {
        period = 0.3;
    }
    let mut f = 1.0;
    let s;
    if amplitude == 0.0 || amplitude < 1.0 {
        s = period / 4.0;
        f = elastic_blend(time, amplitude, s, f);
        amplitude = 1.0;
    } else {
        s = period / (2.0 * std::f64::consts::PI) * (1.0f64 / amplitude).asin();
    }
    f * (amplitude * (2f64).powf(10.0 * time) * ((time - s) * 2.0 * std::f64::consts::PI / period).sin()) + 1.0
}

fn expo_in_unit(t: f64) -> f64 {
    if t == 0.0 {
        return 0.0;
    }
    const POW_MIN: f64 = 0.0009765625;
    ((2f64).powf(10.0 * (t - 1.0)) - POW_MIN) / (1.0 - POW_MIN)
}

fn expo_out_unit(t: f64) -> f64 {
    if t == 0.0 {
        return 0.0;
    }
    const POW_MIN: f64 = 0.0009765625;
    1.0 - ((2f64).powf(-10.0 * t) - POW_MIN) / (1.0 - POW_MIN)
}

/// Evaluates an easing family at `t` (clamped to `[0, 1]`), begin=0,
/// change=1, duration=1 — the normalized form the GP operator uses.
pub fn gp_ease(kind: GpEaseKind, dir: GpEaseDir, t: f64, params: &GpEasingParams) -> f64 {
    let t = t.clamp(0.0, 1.0);
    match kind {
        GpEaseKind::Linear => t,
        GpEaseKind::Sine => match dir {
            GpEaseDir::In => 1.0 - (t * std::f64::consts::FRAC_PI_2).cos(),
            GpEaseDir::Out => (t * std::f64::consts::FRAC_PI_2).sin(),
            GpEaseDir::InOut => -((std::f64::consts::PI * t).cos() - 1.0) / 2.0,
        },
        GpEaseKind::Quad => match dir {
            GpEaseDir::In => t * t,
            GpEaseDir::Out => -t * (t - 2.0),
            GpEaseDir::InOut => {
                if t < 0.5 {
                    2.0 * t * t
                } else {
                    1.0 - (2.0 - 2.0 * t).powi(2) / 2.0
                }
            }
        },
        GpEaseKind::Cubic => match dir {
            GpEaseDir::In => t * t * t,
            GpEaseDir::Out => {
                let u = t - 1.0;
                u * u * u + 1.0
            }
            GpEaseDir::InOut => {
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    let u = 2.0 * t - 2.0;
                    (u * u * u + 2.0) / 2.0
                }
            }
        },
        GpEaseKind::Quart => match dir {
            GpEaseDir::In => t * t * t * t,
            GpEaseDir::Out => {
                let u = t - 1.0;
                -(u * u * u * u - 1.0)
            }
            GpEaseDir::InOut => {
                if t < 0.5 {
                    8.0 * t * t * t * t
                } else {
                    let u = 2.0 * t - 2.0;
                    -(u * u * u * u - 2.0) / 2.0
                }
            }
        },
        GpEaseKind::Quint => match dir {
            GpEaseDir::In => t * t * t * t * t,
            GpEaseDir::Out => {
                let u = t - 1.0;
                u * u * u * u * u + 1.0
            }
            GpEaseDir::InOut => {
                if t < 0.5 {
                    16.0 * t * t * t * t * t
                } else {
                    let u = 2.0 * t - 2.0;
                    (u * u * u * u * u + 2.0) / 2.0
                }
            }
        },
        GpEaseKind::Expo => match dir {
            GpEaseDir::In => expo_in_unit(t),
            GpEaseDir::Out => expo_out_unit(t),
            GpEaseDir::InOut => {
                if t <= 0.5 {
                    expo_in_unit(2.0 * t) * 0.5
                } else {
                    0.5 + expo_out_unit(2.0 * t - 1.0) * 0.5
                }
            }
        },
        GpEaseKind::Circ => match dir {
            GpEaseDir::In => 1.0 - (1.0 - t * t).max(0.0).sqrt(),
            GpEaseDir::Out => {
                let u = t - 1.0;
                (1.0 - u * u).max(0.0).sqrt()
            }
            GpEaseDir::InOut => {
                let u = t * 2.0;
                if u < 1.0 {
                    -( (1.0 - u * u).max(0.0).sqrt() - 1.0) / 2.0
                } else {
                    let u = u - 2.0;
                    ((1.0 - u * u).max(0.0).sqrt() + 1.0) / 2.0
                }
            }
        },
        GpEaseKind::Back => {
            let s = params.back;
            match dir {
                GpEaseDir::In => t * t * ((s + 1.0) * t - s),
                GpEaseDir::Out => {
                    let u = t - 1.0;
                    u * u * ((s + 1.0) * u + s) + 1.0
                }
                GpEaseDir::InOut => {
                    let s2 = s * 1.525;
                    let u = t * 2.0;
                    if u < 1.0 {
                        u * u * ((s2 + 1.0) * u - s2) / 2.0
                    } else {
                        let u = u - 2.0;
                        (u * u * ((s2 + 1.0) * u + s2) + 2.0) / 2.0
                    }
                }
            }
        }
        GpEaseKind::Bounce => match dir {
            GpEaseDir::Out => bounce_out_unit(t),
            GpEaseDir::In => 1.0 - bounce_out_unit(1.0 - t),
            GpEaseDir::InOut => {
                if t < 0.5 {
                    (1.0 - bounce_out_unit(1.0 - 2.0 * t)) * 0.5
                } else {
                    bounce_out_unit(2.0 * t - 1.0) * 0.5 + 0.5
                }
            }
        },
        GpEaseKind::Elastic => match dir {
            GpEaseDir::In => elastic_in_unit(t, params),
            GpEaseDir::Out => elastic_out_unit(t, params),
            GpEaseDir::InOut => {
                if t == 0.0 {
                    0.0
                } else if t == 1.0 {
                    1.0
                } else {
                    let time = 2.0 * t - 1.0;
                    let mut amplitude = params.amplitude;
                    let mut period = params.period;
                    if period == 0.0 {
                        period = 0.3 * 1.5;
                    }
                    let mut f = 1.0;
                    let s;
                    if amplitude == 0.0 || amplitude < 1.0 {
                        s = period / 4.0;
                        f = elastic_blend(time, amplitude, s, f);
                        amplitude = 1.0;
                    } else {
                        s = period / (2.0 * std::f64::consts::PI) * (1.0f64 / amplitude).asin();
                    }
                    if time < 0.0 {
                        f *= -0.5;
                        f * (amplitude
                            * (2f64).powf(10.0 * time)
                            * ((time - s) * 2.0 * std::f64::consts::PI / period).sin())
                    } else {
                        let time = -time;
                        f *= 0.5;
                        f * (amplitude
                            * (2f64).powf(10.0 * time)
                            * ((time - s) * 2.0 * std::f64::consts::PI / period).sin())
                            + 1.0
                    }
                }
            }
        },
        GpEaseKind::CustomCurve => eval_custom_curve(&params.custom_curve, t),
    }
}

/// Stroke direction flip correction mode (`InterpolateFlipMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GpFlipMode {
    None,
    Flip,
    #[default]
    Auto,
}

/// Parameters for stroke interpolation.
#[derive(Debug, Clone, PartialEq)]
pub struct GpInterpolateParams {
    pub ease_kind: GpEaseKind,
    pub ease_dir: GpEaseDir,
    pub easing: GpEasingParams,
    pub flip_mode: GpFlipMode,
    pub post_smooth_iterations: usize,
}

impl Default for GpInterpolateParams {
    fn default() -> Self {
        Self {
            ease_kind: GpEaseKind::Linear,
            ease_dir: GpEaseDir::Out,
            easing: GpEasingParams::default(),
            flip_mode: GpFlipMode::Auto,
            post_smooth_iterations: 0,
        }
    }
}

fn orient2d_sign_xy(a: Vec3, b: Vec3, c: Vec3) -> i32 {
    let v = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    if v > 0.0 {
        1
    } else if v < 0.0 {
        -1
    } else {
        0
    }
}

fn segments_cross_xy(p1: Vec3, p2: Vec3, p3: Vec3, p4: Vec3) -> bool {
    let d1 = orient2d_sign_xy(p3, p4, p1);
    let d2 = orient2d_sign_xy(p3, p4, p2);
    let d3 = orient2d_sign_xy(p1, p2, p3);
    let d4 = orient2d_sign_xy(p1, p2, p4);
    d1 * d2 < 0 && d3 * d4 < 0
}

/// Auto-flip detection (`compute_auto_flip` at the pin): true when the `to`
/// stroke was drawn in the opposite direction and should be reversed before
/// interpolating. Segment intersection is tested on XY projections.
pub fn compute_auto_flip(from_points: &[Vec3], to_points: &[Vec3]) -> bool {
    if from_points.len() < 2 || to_points.len() < 2 {
        return false;
    }
    let (from_first, from_last) = (from_points[0], from_points[from_points.len() - 1]);
    let (to_first, to_last) = (to_points[0], to_points[to_points.len() - 1]);
    const MIN_ANGLE_RAD: f64 = 15.0 * std::f64::consts::PI / 180.0;
    if segments_cross_xy(from_first, to_first, from_last, to_last) {
        let v1 = to_first - from_first;
        let v2 = to_last - from_last;
        let (l1, l2) = (v1.len(), v2.len());
        let angle_small = if l1 <= 1e-12 || l2 <= 1e-12 {
            false
        } else {
            (v1.dot(v2) / (l1 * l2)).clamp(-1.0, 1.0).acos() < MIN_ANGLE_RAD
        };
        if angle_small {
            if (from_first - to_first).len_sq() >= (from_last - to_first).len_sq() {
                return (from_last - to_first).len_sq() >= (from_last - to_last).len_sq();
            }
            return (from_first - to_first).len_sq() < (from_first - to_last).len_sq();
        }
        return true;
    }
    (from_last - from_first).dot(to_last - to_first) < 0.0
}

/// Sample-index/factor pairs placing `dst_count` samples on a polyline
/// (Blender `sample_curve_padded` semantics): with at least as many
/// destination as source points, samples distribute over segments
/// proportionally to length (each source point keeps a sample at factor 0);
/// with fewer, samples are arc-length equidistant (last sample pinned to
/// the final point for open curves).
fn padded_samples(positions: &[Vec3], dst_count: usize, cyclic: bool) -> Vec<(usize, f64)> {
    let src = positions.len();
    if dst_count == 0 || src == 0 {
        return Vec::new();
    }
    if dst_count == 1 || src == 1 {
        return vec![(0, 0.0); dst_count];
    }
    let seg_len = |i: usize| -> f64 {
        let next = if cyclic {
            positions[(i + 1) % src]
        } else {
            positions[(i + 1).min(src - 1)]
        };
        (next - positions[i]).len()
    };
    let total: f64 = if cyclic {
        (0..src).map(&seg_len).sum()
    } else {
        (0..src - 1).map(&seg_len).sum()
    };
    let mut out: Vec<(usize, f64)> = Vec::with_capacity(dst_count);
    if dst_count >= src {
        let free = dst_count - src;
        // Point-to-sample map (arc lengths scaled into free-sample space).
        let mut map = Vec::with_capacity(src + 1);
        let mut acc = 0.0f64;
        map.push(0.0);
        for i in 1..src {
            acc += seg_len(i - 1);
            map.push(acc);
        }
        map.push(if cyclic { total } else { acc });
        if total <= 1e-4 {
            // Zero-length fallback: uniform by index (Blender fills the map
            // with the index range before scaling).
            for (i, m) in map.iter_mut().enumerate() {
                *m = i as f64;
            }
            let scale = free as f64 / map[src];
            for m in &mut map {
                *m *= scale;
            }
        } else {
            let scale = free as f64 / total;
            for m in &mut map {
                *m *= scale;
            }
        }
        let mut offsets: Vec<usize> = Vec::with_capacity(src + 1);
        let mut start = 0usize;
        for i in 0..src {
            offsets.push(start);
            let free_here = (map[i + 1].round() as i64 - map[i].round() as i64).max(0) as usize;
            start += 1 + free_here;
        }
        offsets.push(dst_count);
        for i in 0..src {
            let count = offsets[i + 1].saturating_sub(offsets[i]);
            for j in 0..count {
                out.push((i, j as f64 / count as f64));
            }
        }
        out.truncate(dst_count);
        out
    } else {
        // Arc-length equidistant placement.
        let denom = if cyclic { dst_count as f64 } else { (dst_count - 1) as f64 };
        let mut cum = vec![0.0f64; src];
        for i in 1..src {
            cum[i] = cum[i - 1] + seg_len(i - 1);
        }
        for s in 0..dst_count {
            if !cyclic && s == dst_count - 1 {
                out.push((src - 1, 0.0));
                continue;
            }
            let target = total * s as f64 / denom.max(1.0);
            let mut i = 0usize;
            while i + 1 < src && cum[i + 1] < target {
                i += 1;
            }
            let seg = seg_len(i).max(1e-12);
            let f = ((target - cum[i]) / seg).clamp(0.0, 1.0);
            out.push((i, f));
        }
        out
    }
}

/// Resamples a stroke to exactly `dst_count` points (all fields sampled
/// with the same indices/factors, `sample_curve_padded` semantics).
pub fn sample_stroke_padded(stroke: &GpStrokeData, dst_count: usize) -> GpStrokeData {
    let samples = padded_samples(&stroke.points, dst_count, stroke.cyclic);
    let src = stroke.points.len();
    let next_idx = |i: usize| -> usize {
        if stroke.cyclic {
            (i + 1) % src.max(1)
        } else {
            (i + 1).min(src.saturating_sub(1))
        }
    };
    let lerp3 = |a: &Vec<Vec3>, i: usize, f: f64| -> Vec3 {
        let (a0, a1) = (a[i], a[next_idx(i)]);
        a0 + (a1 - a0) * f
    };
    let mut out = GpStrokeData {
        points: Vec::with_capacity(samples.len()),
        handles_left: Vec::with_capacity(samples.len()),
        handles_right: Vec::with_capacity(samples.len()),
        radii: Vec::with_capacity(samples.len()),
        colors: Vec::with_capacity(samples.len()),
        cyclic: stroke.cyclic,
    };
    // Handles sample their own polylines with the same indices/factors.
    let hl: Vec<Vec3> = (0..src).map(|k| stroke.handle_left_at(k)).collect();
    let hr: Vec<Vec3> = (0..src).map(|k| stroke.handle_right_at(k)).collect();
    for &(i, f) in &samples {
        out.points.push(lerp3(&stroke.points, i, f));
        out.handles_left.push(lerp3(&hl, i, f));
        out.handles_right.push(lerp3(&hr, i, f));
        out.radii.push(
            stroke.radius_at(i) + (stroke.radius_at(next_idx(i)) - stroke.radius_at(i)) * f,
        );
        let c0 = stroke.color_at(i);
        let c1 = stroke.color_at(next_idx(i));
        out.colors.push([
            c0[0] + (c1[0] - c0[0]) * f,
            c0[1] + (c1[1] - c0[1]) * f,
            c0[2] + (c1[2] - c0[2]) * f,
            c0[3] + (c1[3] - c0[3]) * f,
        ]);
    }
    out
}

fn lerp_stroke(a: &GpStrokeData, b: &GpStrokeData, u: f64) -> GpStrokeData {
    let n = a.points.len();
    let lerpv = |x: Vec3, y: Vec3| x + (y - x) * u;
    GpStrokeData {
        points: (0..n).map(|i| lerpv(a.points[i], b.points[i])).collect(),
        handles_left: (0..n)
            .map(|i| lerpv(a.handle_left_at(i), b.handle_left_at(i)))
            .collect(),
        handles_right: (0..n)
            .map(|i| lerpv(a.handle_right_at(i), b.handle_right_at(i)))
            .collect(),
        radii: (0..n)
            .map(|i| a.radius_at(i) + (b.radius_at(i) - a.radius_at(i)) * u)
            .collect(),
        colors: (0..n)
            .map(|i| {
                let (c0, c1) = (a.color_at(i), b.color_at(i));
                [
                    c0[0] + (c1[0] - c0[0]) * u,
                    c0[1] + (c1[1] - c0[1]) * u,
                    c0[2] + (c1[2] - c0[2]) * u,
                    c0[3] + (c1[3] - c0[3]) * u,
                ]
            })
            .collect(),
        cyclic: a.cyclic || b.cyclic,
    }
}

/// Interpolates between two keyframe stroke sets at mix factor `t`
/// (0 = `from`, 1 = `to`), pairing strokes by index. Direction flips are
/// corrected per `params.flip_mode`; both sides are padded to the larger
/// point count before lerping all attributes.
pub fn interpolate_strokes_between_frames(
    from: &[GpStrokeData],
    to: &[GpStrokeData],
    t: f64,
    params: &GpInterpolateParams,
) -> Result<Vec<GpStrokeData>, String> {
    if !t.is_finite() {
        return Err("[CHECK] interpolate_strokes_between_frames: t must be finite".into());
    }
    if from.len() != to.len() {
        return Err(format!(
            "[CHECK] interpolate_strokes_between_frames: stroke count mismatch ({} vs {})",
            from.len(),
            to.len()
        ));
    }
    let u = gp_ease(params.ease_kind, params.ease_dir, t, &params.easing);
    let mut out = Vec::with_capacity(from.len());
    for (a, b) in from.iter().zip(to.iter()) {
        let flip = match params.flip_mode {
            GpFlipMode::None => false,
            GpFlipMode::Flip => true,
            GpFlipMode::Auto => compute_auto_flip(&a.points, &b.points),
        };
        let b_eff;
        let b_ref = if flip {
            b_eff = b.reversed();
            &b_eff
        } else {
            b
        };
        let dst = a.points.len().max(b_ref.points.len());
        let pa = sample_stroke_padded(a, dst);
        let pb = sample_stroke_padded(b_ref, dst);
        let mut mixed = lerp_stroke(&pa, &pb, u);
        if params.post_smooth_iterations > 0 && mixed.points.len() >= 3 {
            let smoothed = smooth_stroke(&mixed.points, params.post_smooth_iterations);
            let hl = smooth_stroke(&mixed.handles_left, params.post_smooth_iterations);
            let hr = smooth_stroke(&mixed.handles_right, params.post_smooth_iterations);
            let attr_resampled = sample_stroke_padded(&mixed, smoothed.len());
            let mut s = GpStrokeData::new(smoothed);
            s.handles_left = hl;
            s.handles_right = hr;
            s.radii = attr_resampled.radii;
            s.colors = attr_resampled.colors;
            s.cyclic = mixed.cyclic;
            mixed = sample_stroke_padded(&s, dst);
        }
        out.push(mixed);
    }
    Ok(out)
}

/// Generates the full interpolate sequence between two keyframe stroke
/// sets: `steps + 1` frames at `t = i / steps` (both keyframes included).
pub fn interpolate_sequence(
    from: &[GpStrokeData],
    to: &[GpStrokeData],
    steps: usize,
    params: &GpInterpolateParams,
) -> Result<Vec<Vec<GpStrokeData>>, String> {
    if steps == 0 {
        return Err("[CHECK] interpolate_sequence: steps must be >= 1".into());
    }
    (0..=steps)
        .map(|i| {
            interpolate_strokes_between_frames(from, to, i as f64 / steps as f64, params)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(x: f64, y: f64) -> Vec3 {
        Vec3::new(x, y, 0.0)
    }

    #[test]
    fn easing_values_match_blender_formulas() {
        let p = GpEasingParams::default();
        assert_eq!(gp_ease(GpEaseKind::Linear, GpEaseDir::Out, 0.3, &p), 0.3);
        assert!((gp_ease(GpEaseKind::Quad, GpEaseDir::In, 0.5, &p) - 0.25).abs() < 1e-12);
        assert!((gp_ease(GpEaseKind::Quad, GpEaseDir::Out, 0.5, &p) - 0.75).abs() < 1e-12);
        assert!(
            (gp_ease(GpEaseKind::Sine, GpEaseDir::Out, 0.5, &p)
                - std::f64::consts::FRAC_1_SQRT_2)
                .abs()
                < 1e-12
        );
        // Bounce out at t=0.5: second branch, 7.5625*(0.5-1.5/2.75)^2+0.75.
        let t = 0.5 - 1.5 / 2.75;
        let expect = 7.5625 * t * t + 0.75;
        assert!((gp_ease(GpEaseKind::Bounce, GpEaseDir::Out, 0.5, &p) - expect).abs() < 1e-12);
        // Back/elastic/expo endpoints are exact.
        for kind in [
            GpEaseKind::Back,
            GpEaseKind::Bounce,
            GpEaseKind::Elastic,
            GpEaseKind::Expo,
            GpEaseKind::Circ,
            GpEaseKind::Cubic,
        ] {
            for dir in [GpEaseDir::In, GpEaseDir::Out, GpEaseDir::InOut] {
                assert_eq!(gp_ease(kind, dir, 0.0, &p), 0.0, "{kind:?} {dir:?} at 0");
                assert!((gp_ease(kind, dir, 1.0, &p) - 1.0).abs() < 1e-9, "{kind:?} {dir:?} at 1");
            }
        }
        // Back overshoots past 1 before settling (Out).
        assert!(gp_ease(GpEaseKind::Back, GpEaseDir::Out, 0.8, &p) > 1.0);
    }

    #[test]
    fn auto_flip_detection() {
        let from = vec![v(0.0, 0.0), v(1.0, 0.0), v(2.0, 0.0)];
        let same_dir = vec![v(0.0, 1.0), v(1.0, 1.0), v(2.0, 1.0)];
        assert!(!compute_auto_flip(&from, &same_dir));
        let reversed = vec![v(2.0, 1.0), v(1.0, 1.0), v(0.0, 1.0)];
        assert!(compute_auto_flip(&from, &reversed));
        // Crossing endpoint segments (the two diagonals) at a wide angle -> flip.
        let from2 = vec![v(0.0, 0.0), v(3.0, 0.0)];
        let to2 = vec![v(3.0, 3.0), v(0.0, 3.0)];
        assert!(compute_auto_flip(&from2, &to2));
        assert!(!compute_auto_flip(&[], &to2));
    }

    #[test]
    fn padded_sampling_distributes_by_segment_length() {
        let stroke = GpStrokeData::new(vec![v(0.0, 0.0), v(1.0, 0.0), v(3.0, 0.0)]);
        let padded = sample_stroke_padded(&stroke, 5);
        assert_eq!(
            padded.points,
            vec![v(0.0, 0.0), v(0.5, 0.0), v(1.0, 0.0), v(2.0, 0.0), v(3.0, 0.0)]
        );
        // Equal counts: identity (Blender's dst>=src branch, free=0).
        let same = sample_stroke_padded(&stroke, 3);
        assert_eq!(same.points, stroke.points);
        // One extra sample lands in the longer segment (length-proportional).
        let four = sample_stroke_padded(&stroke, 4);
        assert_eq!(
            four.points,
            vec![v(0.0, 0.0), v(1.0, 0.0), v(2.0, 0.0), v(3.0, 0.0)]
        );
        // Fewer destination points: arc-equidistant with pinned endpoints.
        let shrunk = sample_stroke_padded(&stroke, 2);
        assert_eq!(shrunk.points, vec![v(0.0, 0.0), v(3.0, 0.0)]);
    }

    #[test]
    fn interpolation_corrects_flip_and_easing() {
        let from = vec![GpStrokeData::with_radii_colors_cyclic(
            vec![v(0.0, 0.0), v(1.0, 0.0), v(2.0, 0.0)],
            vec![0.1, 0.1, 0.1],
            vec![[1.0, 0.0, 0.0, 1.0]; 3],
            false,
        )];
        // Drawn right-to-left one unit up: must not twist through itself.
        let to = vec![GpStrokeData::with_radii_colors_cyclic(
            vec![v(2.0, 1.0), v(1.0, 1.0), v(0.0, 1.0)],
            vec![0.2, 0.2, 0.2],
            vec![[0.0, 0.0, 1.0, 1.0]; 3],
            false,
        )];
        let params = GpInterpolateParams::default();
        let mid = interpolate_strokes_between_frames(&from, &to, 0.5, &params).unwrap();
        assert_eq!(mid[0].points, vec![v(0.0, 0.5), v(1.0, 0.5), v(2.0, 0.5)]);
        assert!((mid[0].radii[0] - 0.15).abs() < 1e-12);
        assert!((mid[0].colors[0][0] - 0.5).abs() < 1e-12);
        assert!((mid[0].colors[0][2] - 0.5).abs() < 1e-12);

        // QuadIn at t=0.5 eases to u=0.25.
        let eased = interpolate_strokes_between_frames(
            &from,
            &to,
            0.5,
            &GpInterpolateParams {
                ease_kind: GpEaseKind::Quad,
                ease_dir: GpEaseDir::In,
                ..Default::default()
            },
        )
        .unwrap();
        assert!((eased[0].points[0].y - 0.25).abs() < 1e-12, "y={}", eased[0].points[0].y);

        // Count mismatch is a [CHECK] error.
        let err =
            interpolate_strokes_between_frames(&from, &[], 0.5, &params).unwrap_err();
        assert!(err.contains("[CHECK]"), "{err}");
    }

    #[test]
    fn sequence_pads_differing_point_counts() {
        let from = vec![GpStrokeData::new(vec![v(0.0, 0.0), v(1.0, 0.0), v(2.0, 0.0)])];
        let to = vec![GpStrokeData::new(vec![
            v(0.0, 1.0),
            v(0.5, 1.0),
            v(1.0, 1.0),
            v(1.5, 1.0),
            v(2.0, 1.0),
        ])];
        let frames = interpolate_sequence(&from, &to, 2, &GpInterpolateParams::default()).unwrap();
        assert_eq!(frames.len(), 3);
        for frame in &frames {
            assert_eq!(frame[0].points.len(), 5, "all frames padded to max count");
        }
        assert!(frames[1][0].points.iter().all(|p| (p.y - 0.5).abs() < 1e-12));
        assert_eq!(frames[2][0].points, to[0].points);
        assert!(interpolate_sequence(&from, &to, 0, &GpInterpolateParams::default()).is_err());
    }

    #[test]
    fn custom_curve_easing_evaluates_sorted_hermite_lut() {
        let empty = GpEasingParams::default();
        assert!((gp_ease(GpEaseKind::CustomCurve, GpEaseDir::Out, 0.37, &empty) - 0.37).abs() < 1e-12);

        // Unsorted control points should be sorted by x and evaluated smoothly.
        let custom = GpEasingParams {
            custom_curve: vec![(1.0, 1.0), (0.5, 0.8), (0.0, 0.0)],
            ..Default::default()
        };
        assert!((gp_ease(GpEaseKind::CustomCurve, GpEaseDir::In, 0.0, &custom) - 0.0).abs() < 1e-12);
        assert!((gp_ease(GpEaseKind::CustomCurve, GpEaseDir::Out, 0.5, &custom) - 0.8).abs() < 1e-12);
        assert!((gp_ease(GpEaseKind::CustomCurve, GpEaseDir::InOut, 1.0, &custom) - 1.0).abs() < 1e-12);
        // Midpoint of [0, 0.5] hits 0.4; smoothstep at u=0.25 gives 0.8 * 0.15625 = 0.125.
        assert!((gp_ease(GpEaseKind::CustomCurve, GpEaseDir::Out, 0.25, &custom) - 0.4).abs() < 1e-12);
        assert!((gp_ease(GpEaseKind::CustomCurve, GpEaseDir::Out, 0.125, &custom) - 0.125).abs() < 1e-12);

        // Deserializing without `custom_curve` defaults to empty vec.
        let de: GpEasingParams = serde_json::from_str(r#"{"back":1.7,"amplitude":0.15,"period":0.15}"#).unwrap();
        assert!(de.custom_curve.is_empty());
    }
}
