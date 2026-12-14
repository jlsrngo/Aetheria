//! GP sculpt brushes and vertex paint (kernel K-GP10 / C4): pure
//! functions over [`GpStrokeData`] with a smooth radial falloff.
//! Strength semantics per mode are documented on [`gp_sculpt_stroke`].

use crate::core::math::Vec3;
use crate::grease_pencil::interpolate::GpStrokeData;

/// Sculpt brush mode (subset of Blender's 9 GP sculpt brushes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpSculptMode {
    Smooth,
    Thickness,
    Strength,
    Randomize,
    Grab,
    Push,
    Pinch,
    Twist,
    Clone,
}

/// Brush parameters shared by sculpt modes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GpSculptParams {
    pub mode: GpSculptMode,
    pub center: Vec3,
    pub radius: f64,
    /// Mode amount: radius delta (Thickness), pressure scale factor
    /// delta (Strength), max offset in meters (Randomize/Push), blend
    /// factor 0..1 (Pinch), angle in radians (Twist).
    pub strength: f64,
    /// Drag vector for Grab; clone offset for Clone.
    pub delta: Vec3,
    /// Twist axis through `center`.
    pub axis: Vec3,
    pub seed: u64,
}

impl Default for GpSculptParams {
    fn default() -> Self {
        Self {
            mode: GpSculptMode::Smooth,
            center: Vec3::ZERO,
            radius: 1.0,
            strength: 1.0,
            delta: Vec3::ZERO,
            axis: Vec3::new(0.0, 0.0, 1.0),
            seed: 0,
        }
    }
}

fn brush_falloff(dist: f64, radius: f64) -> f64 {
    if !(radius > 0.0) || dist >= radius {
        return 0.0;
    }
    let t = 1.0 - dist / radius;
    t * t * (3.0 - 2.0 * t)
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn hash_unit(seed: u64, index: usize, comp: u64) -> f64 {
    let h = splitmix64(seed ^ (index as u64).wrapping_mul(0x100_0000_01B3) ^ comp.wrapping_mul(0x9E37_79B1));
    ((h >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0
}

fn rotate_around_axis(p: Vec3, center: Vec3, axis: Vec3, angle: f64) -> Vec3 {
    let k = axis.normalized();
    let v = p - center;
    let c = angle.cos();
    let s = angle.sin();
    center + v * c + k.cross(v) * s + k * (k.dot(v) * (1.0 - c))
}

/// Applies a sculpt brush to one stroke.
pub fn gp_sculpt_stroke(stroke: &GpStrokeData, params: &GpSculptParams) -> GpStrokeData {
    let mut out = stroke.clone();
    let n = out.points.len();
    if n == 0 || !(params.radius > 0.0) && params.mode != GpSculptMode::Clone {
        return out;
    }
    let weights: Vec<f64> = out
        .points
        .iter()
        .map(|p| brush_falloff((*p - params.center).len(), params.radius) * params.strength)
        .collect();
    match params.mode {
        GpSculptMode::Smooth => {
            let orig = stroke.points.clone();
            let orig_hl = stroke.handles_left.clone();
            let orig_hr = stroke.handles_right.clone();
            for i in 0..n {
                let w = weights[i].clamp(0.0, 1.0);
                if w <= 0.0 {
                    continue;
                }
                let mut acc = Vec3::ZERO;
                let mut acc_hl = Vec3::ZERO;
                let mut acc_hr = Vec3::ZERO;
                let mut cnt = 0.0;
                if i > 0 {
                    acc = acc + orig[i - 1];
                    acc_hl = acc_hl + orig_hl.get(i - 1).copied().unwrap_or(orig[i - 1]);
                    acc_hr = acc_hr + orig_hr.get(i - 1).copied().unwrap_or(orig[i - 1]);
                    cnt += 1.0;
                }
                if i + 1 < n {
                    acc = acc + orig[i + 1];
                    acc_hl = acc_hl + orig_hl.get(i + 1).copied().unwrap_or(orig[i + 1]);
                    acc_hr = acc_hr + orig_hr.get(i + 1).copied().unwrap_or(orig[i + 1]);
                    cnt += 1.0;
                }
                if cnt > 0.0 {
                    let avg = acc * (1.0 / cnt);
                    out.points[i] = orig[i] + (avg - orig[i]) * (w * 0.5);
                    if i < out.handles_left.len() {
                        let avg_hl = acc_hl * (1.0 / cnt);
                        out.handles_left[i] = orig_hl[i] + (avg_hl - orig_hl[i]) * (w * 0.5);
                    }
                    if i < out.handles_right.len() {
                        let avg_hr = acc_hr * (1.0 / cnt);
                        out.handles_right[i] = orig_hr[i] + (avg_hr - orig_hr[i]) * (w * 0.5);
                    }
                }
            }
        }
        GpSculptMode::Thickness => {
            for i in 0..n {
                if i < out.radii.len() {
                    out.radii[i] = (out.radii[i] + weights[i]).max(0.0);
                }
            }
        }
        GpSculptMode::Strength => {
            for i in 0..n {
                if i < out.radii.len() {
                    out.radii[i] = (out.radii[i] * (1.0 + weights[i])).max(0.0);
                }
            }
        }
        GpSculptMode::Randomize => {
            for i in 0..n {
                let w = brush_falloff((stroke.points[i] - params.center).len(), params.radius);
                if w <= 0.0 {
                    continue;
                }
                let off = Vec3::new(
                    hash_unit(params.seed, i, 0),
                    hash_unit(params.seed, i, 1),
                    hash_unit(params.seed, i, 2),
                );
                out.points[i] = out.points[i] + off * (w * params.strength);
            }
        }
        GpSculptMode::Grab => {
            for i in 0..n {
                let dp = params.delta * weights[i];
                out.points[i] = out.points[i] + dp;
                if i < out.handles_left.len() {
                    out.handles_left[i] = out.handles_left[i] + dp;
                }
                if i < out.handles_right.len() {
                    out.handles_right[i] = out.handles_right[i] + dp;
                }
            }
        }
        GpSculptMode::Push => {
            for i in 0..n {
                let w = brush_falloff((stroke.points[i] - params.center).len(), params.radius);
                if w <= 0.0 {
                    continue;
                }
                let mut dir = stroke.points[i] - params.center;
                if dir.len_sq() < 1e-12 {
                    dir = params.delta;
                }
                dir = dir.normalized();
                out.points[i] = out.points[i] + dir * (w * params.strength);
            }
        }
        GpSculptMode::Pinch => {
            let k = params.strength.clamp(0.0, 1.0);
            for i in 0..n {
                let w = brush_falloff((stroke.points[i] - params.center).len(), params.radius) * k;
                out.points[i] = out.points[i] + (params.center - stroke.points[i]) * w;
                if i < out.handles_left.len() {
                    out.handles_left[i] =
                        out.handles_left[i] + (params.center - stroke.handles_left[i]) * w;
                }
                if i < out.handles_right.len() {
                    out.handles_right[i] =
                        out.handles_right[i] + (params.center - stroke.handles_right[i]) * w;
                }
            }
        }
        GpSculptMode::Twist => {
            for i in 0..n {
                let w = brush_falloff((stroke.points[i] - params.center).len(), params.radius);
                if w <= 0.0 {
                    continue;
                }
                let angle = w * params.strength;
                out.points[i] = rotate_around_axis(
                    stroke.points[i],
                    params.center,
                    params.axis,
                    angle,
                );
                if i < out.handles_left.len() {
                    out.handles_left[i] = rotate_around_axis(
                        stroke.handles_left[i],
                        params.center,
                        params.axis,
                        angle,
                    );
                }
                if i < out.handles_right.len() {
                    out.handles_right[i] = rotate_around_axis(
                        stroke.handles_right[i],
                        params.center,
                        params.axis,
                        angle,
                    );
                }
            }
        }
        GpSculptMode::Clone => {
            for p in &mut out.points {
                *p = *p + params.delta;
            }
        }
    }
    out
}

/// Weight paint brush mode (Blender GP weight paint equivalent).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpWeightPaintMode {
    Draw,
    Blur,
    Average,
    Smear,
}

/// Applies a weight-paint brush stroke to per-point vertex weights in `[0, 1]`.
#[allow(clippy::too_many_arguments)]
pub fn gp_weight_paint_stroke(
    weights: &mut [f32],
    points: &[Vec3],
    center: Vec3,
    radius: f64,
    strength: f64,
    target_weight: f64,
    delta: Vec3,
    mode: GpWeightPaintMode,
) {
    let n = weights.len().min(points.len());
    if n == 0 || !(radius > 0.0) {
        return;
    }
    let blend = strength.clamp(0.0, 1.0);
    if blend <= 0.0 {
        return;
    }
    let target_w = target_weight.clamp(0.0, 1.0);
    let orig: Vec<f32> = weights[..n].to_vec();

    let avg_weight = if mode == GpWeightPaintMode::Average {
        let mut sum = 0.0;
        let mut w_sum = 0.0;
        for j in 0..n {
            let wj = brush_falloff((points[j] - center).len(), radius);
            if wj > 0.0 {
                sum += orig[j] as f64 * wj;
                w_sum += wj;
            }
        }
        if w_sum > 1e-12 {
            Some(sum / w_sum)
        } else {
            None
        }
    } else {
        None
    };

    let smear_fallback = orig[points[..n]
        .iter()
        .enumerate()
        .min_by(|a, b| (*a.1 - center).len().total_cmp(&(*b.1 - center).len()))
        .map(|(idx, _)| idx)
        .unwrap_or(0)] as f64;

    for i in 0..n {
        let w = brush_falloff((points[i] - center).len(), radius) * blend;
        if w <= 0.0 {
            continue;
        }
        let target = match mode {
            GpWeightPaintMode::Draw => target_w,
            GpWeightPaintMode::Average => avg_weight.unwrap_or(orig[i] as f64),
            GpWeightPaintMode::Blur => {
                let mut acc = 0.0;
                let mut cnt = 0.0;
                if i > 0 {
                    acc += orig[i - 1] as f64;
                    cnt += 1.0;
                }
                if i + 1 < n {
                    acc += orig[i + 1] as f64;
                    cnt += 1.0;
                }
                if cnt > 0.0 {
                    acc / cnt
                } else {
                    orig[i] as f64
                }
            }
            GpWeightPaintMode::Smear => {
                if delta.len_sq() > 1e-12 {
                    let query = points[i] - delta;
                    (0..n)
                        .filter(|&j| (points[j] - points[i]).dot(delta) < -1e-9)
                        .min_by(|&a, &b| {
                            (points[a] - query)
                                .len_sq()
                                .total_cmp(&(points[b] - query).len_sq())
                        })
                        .map(|j| orig[j] as f64)
                        .unwrap_or(orig[i] as f64)
                } else {
                    smear_fallback
                }
            }
        };
        weights[i] = (orig[i] as f64 + (target - orig[i] as f64) * w).clamp(0.0, 1.0) as f32;
    }
}

/// Vertex color paint mode (subset of Blender's GP vertex paint).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpVertexPaintMode {
    Average,
    Blur,
    Replace,
    Smear,
}

/// Applies vertex paint to one stroke. `color` is the brush color;
/// `strength` blends 0..1 (clamped).
pub fn gp_vertex_paint_stroke(
    stroke: &GpStrokeData,
    mode: GpVertexPaintMode,
    center: Vec3,
    radius: f64,
    color: [f64; 4],
    strength: f64,
) -> GpStrokeData {
    let mut out = stroke.clone();
    let n = out.points.len();
    if n == 0 || out.colors.len() != n {
        return out;
    }
    let blend = strength.clamp(0.0, 1.0);
    let smear_src = stroke
        .points
        .iter()
        .enumerate()
        .min_by(|a, b| {
            (*a.1 - center)
                .len()
                .total_cmp(&(*b.1 - center).len())
        })
        .map(|(i, _)| stroke.colors[i])
        .unwrap_or(color);
    let orig = stroke.colors.clone();
    let avg_color = if mode == GpVertexPaintMode::Average {
        let mut sum = [0.0f64; 4];
        let mut w_sum = 0.0;
        for j in 0..n {
            let wj = brush_falloff((stroke.points[j] - center).len(), radius);
            if wj > 0.0 {
                for c in 0..4 {
                    sum[c] += orig[j][c] * wj;
                }
                w_sum += wj;
            }
        }
        if w_sum > 1e-12 {
            Some([
                sum[0] / w_sum,
                sum[1] / w_sum,
                sum[2] / w_sum,
                sum[3] / w_sum,
            ])
        } else {
            None
        }
    } else {
        None
    };
    for i in 0..n {
        let w = brush_falloff((stroke.points[i] - center).len(), radius) * blend;
        if w <= 0.0 {
            continue;
        }
        let target = match mode {
            GpVertexPaintMode::Average => avg_color.unwrap_or(orig[i]),
            GpVertexPaintMode::Replace => color,
            GpVertexPaintMode::Smear => smear_src,
            GpVertexPaintMode::Blur => {
                let mut acc = [0.0f64; 4];
                let mut cnt = 0.0;
                if i > 0 {
                    for c in 0..4 {
                        acc[c] += orig[i - 1][c];
                    }
                    cnt += 1.0;
                }
                if i + 1 < n {
                    for c in 0..4 {
                        acc[c] += orig[i + 1][c];
                    }
                    cnt += 1.0;
                }
                if cnt > 0.0 {
                    [acc[0] / cnt, acc[1] / cnt, acc[2] / cnt, acc[3] / cnt]
                } else {
                    orig[i]
                }
            }
        };
        for c in 0..4 {
            out.colors[i][c] = orig[i][c] + (target[c] - orig[i][c]) * w;
        }
    }
    out
}

/// Weight paint brush mode (Blender GP weight paint equivalent).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpWeightPaintMode {
    Draw,
    Blur,
    Average,
    Smear,
}

/// Applies a weight-paint brush stroke to per-point vertex weights in `[0, 1]`.
#[allow(clippy::too_many_arguments)]
pub fn gp_weight_paint_stroke(
    weights: &mut [f32],
    points: &[Vec3],
    center: Vec3,
    radius: f64,
    strength: f64,
    target_weight: f64,
    delta: Vec3,
    mode: GpWeightPaintMode,
) {
    let n = weights.len().min(points.len());
    if n == 0 || !(radius > 0.0) {
        return;
    }
    let blend = strength.clamp(0.0, 1.0);
    if blend <= 0.0 {
        return;
    }
    let target_w = target_weight.clamp(0.0, 1.0);
    let orig: Vec<f32> = weights[..n].to_vec();

    let avg_weight = if mode == GpWeightPaintMode::Average {
        let mut sum = 0.0;
        let mut w_sum = 0.0;
        for j in 0..n {
            let wj = brush_falloff((points[j] - center).len(), radius);
            if wj > 0.0 {
                sum += orig[j] as f64 * wj;
                w_sum += wj;
            }
        }
        if w_sum > 1e-12 {
            Some(sum / w_sum)
        } else {
            None
        }
    } else {
        None
    };

    let smear_fallback = orig[points[..n]
        .iter()
        .enumerate()
        .min_by(|a, b| (*a.1 - center).len().total_cmp(&(*b.1 - center).len()))
        .map(|(idx, _)| idx)
        .unwrap_or(0)] as f64;

    for i in 0..n {
        let w = brush_falloff((points[i] - center).len(), radius) * blend;
        if w <= 0.0 {
            continue;
        }
        let target = match mode {
            GpWeightPaintMode::Draw => target_w,
            GpWeightPaintMode::Average => avg_weight.unwrap_or(orig[i] as f64),
            GpWeightPaintMode::Blur => {
                let mut acc = 0.0;
                let mut cnt = 0.0;
                if i > 0 {
                    acc += orig[i - 1] as f64;
                    cnt += 1.0;
                }
                if i + 1 < n {
                    acc += orig[i + 1] as f64;
                    cnt += 1.0;
                }
                if cnt > 0.0 {
                    acc / cnt
                } else {
                    orig[i] as f64
                }
            }
            GpWeightPaintMode::Smear => {
                if delta.len_sq() > 1e-12 {
                    let query = points[i] - delta;
                    (0..n)
                        .filter(|&j| (points[j] - points[i]).dot(delta) < -1e-9)
                        .min_by(|&a, &b| {
                            (points[a] - query)
                                .len_sq()
                                .total_cmp(&(points[b] - query).len_sq())
                        })
                        .map(|j| orig[j] as f64)
                        .unwrap_or(orig[i] as f64)
                } else {
                    smear_fallback
                }
            }
        };
        weights[i] = (orig[i] as f64 + (target - orig[i] as f64) * w).clamp(0.0, 1.0) as f32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke3() -> GpStrokeData {
        let mut s = GpStrokeData::new(vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
        ]);
        s.radii = vec![1.0, 1.0, 1.0];
        s.colors = vec![[0.0, 0.0, 0.0, 1.0]; 3];
        s
    }

    #[test]
    fn sculpt_smooth_grab_pinch_thickness() {
        let s = stroke3();
        let smooth = gp_sculpt_stroke(
            &s,
            &GpSculptParams {
                mode: GpSculptMode::Smooth,
                center: Vec3::new(1.0, 1.0, 0.0),
                radius: 0.5,
                strength: 1.0,
                ..Default::default()
            },
        );
        assert!((smooth.points[1].y - 0.5).abs() < 1e-9, "spike moved halfway to avg y=0.5: {:?}", smooth.points[1]);
        assert_eq!(smooth.points[0], s.points[0], "outside brush untouched");

        let grab = gp_sculpt_stroke(
            &s,
            &GpSculptParams {
                mode: GpSculptMode::Grab,
                center: Vec3::new(1.0, 1.0, 0.0),
                radius: 0.5,
                strength: 1.0,
                delta: Vec3::new(0.0, 2.0, 0.0),
                ..Default::default()
            },
        );
        assert!((grab.points[1].y - 3.0).abs() < 1e-9, "grabbed +2y: {:?}", grab.points[1]);

        let pinch = gp_sculpt_stroke(
            &s,
            &GpSculptParams {
                mode: GpSculptMode::Pinch,
                center: Vec3::new(1.0, 0.0, 0.0),
                radius: 2.0,
                strength: 1.0,
                ..Default::default()
            },
        );
        let d0 = (s.points[1] - Vec3::new(1.0, 0.0, 0.0)).len();
        let d1 = (pinch.points[1] - Vec3::new(1.0, 0.0, 0.0)).len();
        assert!(d1 < d0, "pinch pulls to centre ({d1} < {d0})");

        let thick = gp_sculpt_stroke(
            &s,
            &GpSculptParams {
                mode: GpSculptMode::Thickness,
                center: Vec3::new(1.0, 1.0, 0.0),
                radius: 0.5,
                strength: 0.5,
                ..Default::default()
            },
        );
        assert!((thick.radii[1] - 1.5).abs() < 1e-9, "radius at centre +0.5");
        assert!((thick.radii[0] - 1.0).abs() < 1e-9);
    }

    #[test]
    fn sculpt_twist_and_randomize_deterministic() {
        let mut s = GpStrokeData::new(vec![Vec3::new(1.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0)]);
        s.radii = vec![1.0, 1.0];
        let twisted = gp_sculpt_stroke(
            &s,
            &GpSculptParams {
                mode: GpSculptMode::Twist,
                center: Vec3::ZERO,
                radius: 100.0,
                strength: std::f64::consts::FRAC_PI_2,
                axis: Vec3::new(0.0, 0.0, 1.0),
                ..Default::default()
            },
        );
        assert!(twisted.points[0].x.abs() < 0.01, "{:?}", twisted.points[0]);
        assert!((twisted.points[0].y - 1.0).abs() < 0.01);

        let params = GpSculptParams {
            mode: GpSculptMode::Randomize,
            center: Vec3::new(1.5, 0.0, 0.0),
            radius: 2.0,
            strength: 0.25,
            seed: 42,
            ..Default::default()
        };
        let a = gp_sculpt_stroke(&s, &params);
        let b = gp_sculpt_stroke(&s, &params);
        assert_eq!(a.points, b.points, "same seed deterministic");
        let mut other = params;
        other.seed = 7;
        let c = gp_sculpt_stroke(&s, &other);
        assert_ne!(a.points, c.points, "different seed differs");
    }

    #[test]
    fn vertex_paint_replace_and_blur() {
        let s = stroke3();
        let painted = gp_vertex_paint_stroke(
            &s,
            GpVertexPaintMode::Replace,
            Vec3::new(1.0, 1.0, 0.0),
            0.5,
            [1.0, 0.0, 0.0, 1.0],
            1.0,
        );
        assert!((painted.colors[1][0] - 1.0).abs() < 1e-9);
        assert_eq!(painted.colors[0], [0.0, 0.0, 0.0, 1.0]);
        let blurred = gp_vertex_paint_stroke(
            &s,
            GpVertexPaintMode::Blur,
            Vec3::new(1.0, 1.0, 0.0),
            0.5,
            [1.0, 0.0, 0.0, 1.0],
            1.0,
        );
        // Neighbours are black too, so blur keeps black (no crash, finite).
        assert!(blurred.colors[1].iter().all(|v| v.is_finite()));
    }

    #[test]
    fn vertex_paint_average_computes_weighted_average() {
        let mut s = GpStrokeData::new(vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(10.0, 0.0, 0.0),
        ]);
        s.colors = vec![
            [1.0, 0.0, 0.0, 1.0],
            [0.0, 0.0, 1.0, 1.0],
            [0.0, 1.0, 0.0, 1.0], // outside brush
        ];
        // Center equidistant from 0 and 1: weighted average is [0.5, 0, 0.5, 1.0].
        let avg = gp_vertex_paint_stroke(
            &s,
            GpVertexPaintMode::Average,
            Vec3::new(0.5, 0.0, 0.0),
            1.5,
            [0.0, 1.0, 0.0, 1.0], // ignored in Average mode
            1.0,
        );
        assert!((avg.colors[0][0] - avg.colors[0][2]).abs() < 1e-9);
        assert!((avg.colors[1][0] - avg.colors[1][2]).abs() < 1e-9);
        assert!(avg.colors[0][0] < 1.0 && avg.colors[0][2] > 0.0);
        assert_eq!(avg.colors[2], [0.0, 1.0, 0.0, 1.0]);
    }

    #[test]
    fn weight_paint_modes_draw_blur_average_smear() {
        let pts = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
        ];

        let mut w_draw = vec![0.0f32, 0.0, 0.0];
        gp_weight_paint_stroke(
            &mut w_draw,
            &pts,
            Vec3::new(1.0, 0.0, 0.0),
            0.5,
            1.0,
            0.75,
            Vec3::ZERO,
            GpWeightPaintMode::Draw,
        );
        assert!((w_draw[1] - 0.75).abs() < 1e-5);
        assert_eq!(w_draw[0], 0.0);

        let mut w_blur = vec![1.0f32, 0.0, 1.0];
        gp_weight_paint_stroke(
            &mut w_blur,
            &pts,
            Vec3::new(1.0, 0.0, 0.0),
            0.5,
            1.0,
            0.0,
            Vec3::ZERO,
            GpWeightPaintMode::Blur,
        );
        assert!((w_blur[1] - 1.0).abs() < 1e-5);

        let mut w_avg = vec![0.0f32, 1.0, 0.5];
        gp_weight_paint_stroke(
            &mut w_avg,
            &pts,
            Vec3::new(0.5, 0.0, 0.0),
            1.0,
            1.0,
            0.0,
            Vec3::ZERO,
            GpWeightPaintMode::Average,
        );
        // Points 0 and 1 are equidistant -> average is 0.5, both move toward 0.5.
        assert!(w_avg[0] > 0.0 && w_avg[1] < 1.0);
        assert_eq!(w_avg[2], 0.5);

        let mut w_smear = vec![1.0f32, 0.0, 0.0];
        gp_weight_paint_stroke(
            &mut w_smear,
            &pts,
            Vec3::new(1.0, 0.0, 0.0),
            0.5,
            1.0,
            0.0,
            Vec3::new(1.0, 0.0, 0.0),
            GpWeightPaintMode::Smear,
        );
        assert!((w_smear[1] - 1.0).abs() < 1e-5, "smeared from point 0");
    }

    #[test]
    fn sculpt_transforms_bezier_handles_alongside_points() {
        let mut s = stroke3();
        s.handles_left = vec![
            Vec3::new(-0.3, 0.0, 0.0),
            Vec3::new(0.7, 1.0, 0.0),
            Vec3::new(1.7, 0.0, 0.0),
        ];
        s.handles_right = vec![
            Vec3::new(0.3, 0.0, 0.0),
            Vec3::new(1.3, 1.0, 0.0),
            Vec3::new(2.3, 0.0, 0.0),
        ];

        let grab = gp_sculpt_stroke(
            &s,
            &GpSculptParams {
                mode: GpSculptMode::Grab,
                center: Vec3::new(1.0, 1.0, 0.0),
                radius: 0.5,
                strength: 1.0,
                delta: Vec3::new(0.0, 2.0, 0.0),
                ..Default::default()
            },
        );
        assert!((grab.handles_left[1].y - 3.0).abs() < 1e-9);
        assert!((grab.handles_right[1].y - 3.0).abs() < 1e-9);
        assert!((grab.handles_left[1].x - 0.7).abs() < 1e-9);

        let smooth = gp_sculpt_stroke(
            &s,
            &GpSculptParams {
                mode: GpSculptMode::Smooth,
                center: Vec3::new(1.0, 1.0, 0.0),
                radius: 0.5,
                strength: 1.0,
                ..Default::default()
            },
        );
        assert!((smooth.handles_left[1].y - 0.5).abs() < 1e-9);
        assert!((smooth.handles_right[1].y - 0.5).abs() < 1e-9);

        let pinch = gp_sculpt_stroke(
            &s,
            &GpSculptParams {
                mode: GpSculptMode::Pinch,
                center: Vec3::new(1.0, 0.0, 0.0),
                radius: 2.0,
                strength: 1.0,
                ..Default::default()
            },
        );
        assert!((pinch.handles_left[1] - Vec3::new(1.0, 0.0, 0.0)).len()
            < (s.handles_left[1] - Vec3::new(1.0, 0.0, 0.0)).len());

        let twist = gp_sculpt_stroke(
            &s,
            &GpSculptParams {
                mode: GpSculptMode::Twist,
                center: Vec3::ZERO,
                radius: 100.0,
                strength: std::f64::consts::FRAC_PI_2,
                axis: Vec3::new(0.0, 0.0, 1.0),
                ..Default::default()
            },
        );
        assert!((twist.handles_right[0].y - 0.3).abs() < 0.02);
    }
}
