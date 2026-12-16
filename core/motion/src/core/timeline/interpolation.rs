//! Fase 1C — Unified Deterministic Motion Interpolation (`aetheria-motion`).
//!
//! Standardizes time sampling, duplicate-keyframe & zero-duration edge cases,
//! linear/cubic-Bézier/Catmull-Rom/Penner easing, shortest-path quaternion SLERP,
//! and unified `Transform3D` interpolation across characters, objects, and cameras.

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transform3D {
    pub pos: Vec3,
    pub rot: Quat,
    pub scale: Vec3,
}

impl Default for Transform3D {
    fn default() -> Self {
        Self {
            pos: Vec3::ZERO,
            rot: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }
}

/// Graph Editor handle mode (Blender `eBezTriple_Handle`, kernel K-MOT3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HandleType {
    /// Handles are free 2D points exactly as stored.
    #[default]
    Free,
    /// Both handles stay collinear through the keyframe (lengths preserved).
    Aligned,
    /// Handles point at the neighbouring keyframes (1/3 of the neighbour delta).
    Vector,
    /// Handles recomputed from neighbour slopes (`calchandleNurb_intern`).
    Auto,
    /// Auto handles clamped at extrema / neighbour values (`HD_AUTO_ANIM`).
    AutoClamped,
    /// Double-sided aligned handles (`HD_ALIGN_DOUBLESIDE`, Blender 6th handle type).
    AlignDoubleside,
}

/// Easing direction of a Penner interpolation mode (Blender `eBezTriple_Easing`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EasingDir {
    /// Blender default: same as EaseOut.
    #[default]
    Auto,
    EaseIn,
    EaseOut,
    EaseInOut,
}

/// Per-segment interpolation mode (Blender `eBezTriple_Interpolation`, K-MOT3).
/// Stored on the *first* keyframe of the segment, like Blender `prevbezt->ipo`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InterpMode {
    Constant,
    Linear,
    Bezier,
    Back,
    Bounce,
    Circ,
    Cubic,
    Elastic,
    Expo,
    Quad,
    Quart,
    Quint,
    Sine,
}

impl InterpMode {
    /// Penner family name for the non-Bezier ease modes (`elastic`/`back` are
    /// evaluated with their Blender parameters instead of the legacy presets).
    pub fn family(self) -> Option<&'static str> {
        match self {
            InterpMode::Constant
            | InterpMode::Linear
            | InterpMode::Bezier
            | InterpMode::Back
            | InterpMode::Elastic => None,
            InterpMode::Bounce => Some("bounce"),
            InterpMode::Circ => Some("circ"),
            InterpMode::Cubic => Some("cubic"),
            InterpMode::Expo => Some("expo"),
            InterpMode::Quad => Some("quad"),
            InterpMode::Quart => Some("quart"),
            InterpMode::Quint => Some("quint"),
            InterpMode::Sine => Some("sine"),
        }
    }
}

/// Semantic keyframe type (Blender `eBezTriple_KeyframeType`, K-MOT3/K-MOT6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KeyframeType {
    #[default]
    Keyframe,
    Breakdown,
    Extreme,
    Jitter,
    MovingHold,
    Generated,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ScalarKeyframe {
    pub t: f32,
    pub value: f32,
    pub ease: Option<String>,
    pub bezier: Option<[f32; 4]>,
    /// 2D `(time, value)` left handle (Blender `vec[0]`); `None` = resolved from `handle_type`.
    pub handle_left: Option<[f32; 2]>,
    /// 2D `(time, value)` right handle (Blender `vec[2]`); `None` = resolved from `handle_type`.
    pub handle_right: Option<[f32; 2]>,
    pub handle_type: HandleType,
    /// Optional per-side left handle type (`MOT-05`, Blender `h1`). Falls back to `handle_type`.
    pub handle_left_type: Option<HandleType>,
    /// Optional per-side right handle type (`MOT-05`, Blender `h2`). Falls back to `handle_type`.
    pub handle_right_type: Option<HandleType>,
    /// Explicit segment interpolation; `None` keeps the legacy `ease`/`bezier` path.
    pub interpolation: Option<InterpMode>,
    pub easing_dir: EasingDir,
    /// Blender `back` overshoot parameter (default 1.70158).
    pub back_overshoot: f32,
    /// Blender `amplitude` for Elastic (0 = auto: tracks the value change).
    pub elastic_amplitude: f32,
    /// Blender `period` for Elastic in segment-time units (0 = auto: 0.3 * duration).
    pub elastic_period: f32,
    pub keyframe_type: KeyframeType,
}

impl Default for ScalarKeyframe {
    fn default() -> Self {
        Self {
            t: 0.0,
            value: 0.0,
            ease: None,
            bezier: None,
            handle_left: None,
            handle_right: None,
            handle_type: HandleType::Free,
            handle_left_type: None,
            handle_right_type: None,
            interpolation: None,
            easing_dir: EasingDir::Auto,
            back_overshoot: 1.70158,
            elastic_amplitude: 0.0,
            elastic_period: 0.0,
            keyframe_type: KeyframeType::Keyframe,
        }
    }
}

impl ScalarKeyframe {
    pub fn new(t: f32, value: f32) -> Self {
        Self {
            t,
            value,
            ..Default::default()
        }
    }

    pub fn point(&self) -> [f32; 2] {
        [self.t, self.value]
    }
}

/// Clamps and sanitizes sample time `t` onto `[0, duration]` cleanly even for zero-duration timelines.
pub fn sample_time_clamped(t: f32, duration: f32) -> f32 {
    if !t.is_finite() || !duration.is_finite() || duration <= 0.0 {
        return 0.0;
    }
    t.clamp(0.0, duration)
}

/// Sorts keyframes by timestamp and deduplicates exact duplicate timestamps deterministically (last wins).
pub fn normalize_keyframes(mut keys: Vec<ScalarKeyframe>) -> Result<Vec<ScalarKeyframe>, String> {
    if keys
        .iter()
        .any(|k| !k.t.is_finite() || !k.value.is_finite())
    {
        return Err("[CHECK] Keyframe contains NaN/Inf time or value".into());
    }
    let mut indexed: Vec<(usize, ScalarKeyframe)> = keys.drain(..).enumerate().collect();
    indexed.sort_by(|(ia, a), (ib, b)| a.t.total_cmp(&b.t).then_with(|| ia.cmp(ib)));
    let mut out: Vec<ScalarKeyframe> = Vec::with_capacity(indexed.len());
    for (_, k) in indexed {
        if let Some(last) = out.last_mut() {
            if (last.t - k.t).abs() <= 1e-6 {
                *last = k;
                continue;
            }
        }
        out.push(k);
    }
    Ok(out)
}

pub fn eval_cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let cx1 = x1.clamp(0.0, 1.0);
    let cx2 = x2.clamp(0.0, 1.0);
    let sample_x = |u: f32| {
        let inv = 1.0 - u;
        3.0 * inv * inv * u * cx1 + 3.0 * inv * u * u * cx2 + u * u * u
    };
    let sample_dx = |u: f32| {
        let inv = 1.0 - u;
        3.0 * inv * inv * cx1 + 6.0 * inv * u * (cx2 - cx1) + 3.0 * u * u * (1.0 - cx2)
    };
    let mut u = t;
    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    for _ in 0..8 {
        let err = sample_x(u) - t;
        if err.abs() < 1e-5 {
            break;
        }
        if err < 0.0 {
            lo = u;
        } else {
            hi = u;
        }
        let d = sample_dx(u);
        if d.abs() > 1e-5 {
            let next = u - err / d;
            u = if next > lo && next < hi {
                next
            } else {
                0.5 * (lo + hi)
            };
        } else {
            u = 0.5 * (lo + hi);
        }
    }
    let inv = 1.0 - u;
    3.0 * inv * inv * u * y1 + 3.0 * inv * u * u * y2 + u * u * u
}

/// Blender `BKE_fcurve_correct_bezpart` (pin `065ab41f`): clamp handle time-lengths
/// so a Bezier segment's handles cannot exceed the keyframe span (anti-looping).
/// `v2`/`v3` are the mutable segment handles; `v1`/`v4` are the keyframe points.
pub fn correct_bezpart(v1: [f32; 2], v2: &mut [f32; 2], v3: &mut [f32; 2], v4: [f32; 2]) {
    let h1 = [v1[0] - v2[0], v1[1] - v2[1]];
    let h2 = [v4[0] - v3[0], v4[1] - v3[1]];
    let len = v4[0] - v1[0];
    let len1 = h1[0].abs();
    let len2 = h2[0].abs();
    if (len1 + len2) == 0.0 {
        return;
    }
    if len1 > len {
        let fac = len / len1;
        v2[0] = v1[0] - fac * h1[0];
        v2[1] = v1[1] - fac * h1[1];
    }
    if len2 > len {
        let fac = len / len2;
        v3[0] = v4[0] - fac * h2[0];
        v3[1] = v4[1] - fac * h2[1];
    }
}

fn bezier2d(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], p3: [f32; 2], u: f32) -> [f32; 2] {
    let v = 1.0 - u;
    let a = v * v * v;
    let b = 3.0 * v * v * u;
    let c = 3.0 * v * u * u;
    let d = u * u * u;
    [
        a * p0[0] + b * p1[0] + c * p2[0] + d * p3[0],
        a * p0[1] + b * p1[1] + c * p2[1] + d * p3[1],
    ]
}

/// Evaluates a corrected 2D Bezier segment at absolute time `t` (Blender
/// `findzero` + `berekeny`): scan for the first `x(u) = t` crossing, then bisect.
/// On monotonic segments this matches Blender's cubic-root result; the scan also
/// stays defined for the (post-correction) mildly non-monotonic handle case.
pub fn eval_bezier_segment_2d(
    v1: [f32; 2],
    v2_in: [f32; 2],
    v3_in: [f32; 2],
    v4: [f32; 2],
    t: f32,
) -> f32 {
    if (v1[1] - v4[1]).abs() < f32::EPSILON
        && (v2_in[1] - v3_in[1]).abs() < f32::EPSILON
        && (v3_in[1] - v4[1]).abs() < f32::EPSILON
    {
        return v1[1];
    }
    let mut v2 = v2_in;
    let mut v3 = v3_in;
    correct_bezpart(v1, &mut v2, &mut v3, v4);
    let x_at = |u: f32| bezier2d(v1, v2, v3, v4, u)[0];
    let lo_t = v1[0].min(v4[0]);
    let hi_t = v1[0].max(v4[0]);
    let tt = t.clamp(lo_t.min(x_at(0.0)), hi_t.max(x_at(1.0)));
    // First crossing scan (deterministic), then bisection refinement.
    let steps = 64usize;
    let mut prev_u = 0.0f32;
    let mut prev_err = x_at(0.0) - tt;
    let mut bracket: Option<(f32, f32)> = if prev_err.abs() <= 1e-7 {
        Some((0.0, 0.0))
    } else {
        None
    };
    if bracket.is_none() {
        for i in 1..=steps {
            let u = i as f32 / steps as f32;
            let err = x_at(u) - tt;
            if err.abs() <= 1e-7 || (prev_err < 0.0) != (err < 0.0) {
                bracket = Some((prev_u, u));
                break;
            }
            prev_u = u;
            prev_err = err;
        }
    }
    let Some((mut a, mut b)) = bracket else {
        // No crossing inside the segment: clamp to the nearer endpoint value.
        return if (x_at(1.0) - tt).abs() < (x_at(0.0) - tt).abs() {
            v4[1]
        } else {
            v1[1]
        };
    };
    let fa = x_at(a) - tt;
    for _ in 0..48 {
        let m = 0.5 * (a + b);
        let fm = x_at(m) - tt;
        if fm.abs() < 1e-7 || (b - a) < 1e-7 {
            a = m;
            b = m;
            break;
        }
        if (fa < 0.0) == (fm < 0.0) {
            a = m;
        } else {
            b = m;
        }
    }
    bezier2d(v1, v2, v3, v4, 0.5 * (a + b))[1]
}

/// Resolves Auto/AutoClamped handles for every key; `continuous_acceleration`
/// requests Blender `FCURVE_SMOOTH_CONT_ACCEL` handling (uniform 1/3 spans).
/// Faithful 2D port of `calchandleNurb_intern`'s F-Curve branch.
pub fn recompute_auto_handles(
    keys: &[ScalarKeyframe],
    continuous_acceleration: bool,
) -> Vec<ScalarKeyframe> {
    let mut out = keys.to_vec();
    let n = out.len();
    if n < 2 {
        return out;
    }
    let pts: Vec<[f32; 2]> = out.iter().map(|k| k.point()).collect();
    let pt = |i: isize| -> [f32; 2] {
        if i < 0 {
            let a = pts[0];
            let b = pts[1];
            [2.0 * a[0] - b[0], 2.0 * a[1] - b[1]]
        } else if i as usize >= n {
            let a = pts[n - 1];
            let b = pts[n - 2];
            [2.0 * a[0] - b[0], 2.0 * a[1] - b[1]]
        } else {
            pts[i as usize]
        }
    };
    for idx in 0..n {
        let p2 = out[idx].point();
        let p1 = pt(idx as isize - 1);
        let p3 = pt(idx as isize + 1);
        let dvec_a = [p2[0] - p1[0], p2[1] - p1[1]];
        let dvec_b = [p3[0] - p2[0], p3[1] - p2[1]];
        let mut len_a = dvec_a[0];
        let mut len_b = dvec_b[0];
        if len_a == 0.0 {
            len_a = 1.0;
        }
        if len_b == 0.0 {
            len_b = 1.0;
        }
        let ht_l = out[idx].handle_left_type.unwrap_or(out[idx].handle_type);
        let ht_r = out[idx].handle_right_type.unwrap_or(out[idx].handle_type);
        let is_auto = |h: HandleType| matches!(h, HandleType::Auto | HandleType::AutoClamped);
        if is_auto(ht_l) || is_auto(ht_r) {
            let tvec = [
                dvec_b[0] / len_b + dvec_a[0] / len_a,
                dvec_b[1] / len_b + dvec_a[1] / len_a,
            ];
            let mut len = if continuous_acceleration {
                6.0 / 2.5614
            } else {
                tvec[0]
            };
            len *= 2.5614;
            if len != 0.0 {
                if !continuous_acceleration {
                    len_a = len_a.min(5.0 * len_b);
                    len_b = len_b.min(5.0 * len_a);
                }
                let clamped = ht_l == HandleType::AutoClamped || ht_r == HandleType::AutoClamped;
                let has_both = idx > 0 && idx + 1 < n;
                let mut left_violate = false;
                let mut right_violate = false;
                let mut hl = [p2[0] - tvec[0] * (len_a / len), p2[1] - tvec[1] * (len_a / len)];
                let mut hr = [p2[0] + tvec[0] * (len_b / len), p2[1] + tvec[1] * (len_b / len)];
                if clamped && has_both {
                    let prev_y = out[idx - 1].value;
                    let next_y = out[idx + 1].value;
                    let ydiff1 = prev_y - p2[1];
                    let ydiff2 = next_y - p2[1];
                    if (ydiff1 <= 0.0 && ydiff2 <= 0.0) || (ydiff1 >= 0.0 && ydiff2 >= 0.0) {
                        hl[1] = p2[1];
                        hr[1] = p2[1];
                    } else {
                        if ydiff1 <= 0.0 {
                            if prev_y > hl[1] {
                                hl[1] = prev_y;
                                left_violate = true;
                            }
                        } else if prev_y < hl[1] {
                            hl[1] = prev_y;
                            left_violate = true;
                        }
                        if ydiff2 <= 0.0 {
                            if next_y < hr[1] {
                                hr[1] = next_y;
                                right_violate = true;
                            }
                        } else if next_y > hr[1] {
                            hr[1] = next_y;
                            right_violate = true;
                        }
                    }
                }
                if left_violate || right_violate {
                    let h1_x = hl[0] - p2[0];
                    let h2_x = p2[0] - hr[0];
                    if left_violate {
                        if h1_x.abs() > 1e-9 {
                            hr[1] = p2[1] + ((p2[1] - hl[1]) / h1_x) * h2_x;
                        }
                    } else if h2_x.abs() > 1e-9 {
                        hl[1] = p2[1] + ((p2[1] - hr[1]) / h2_x) * h1_x;
                    }
                }
                if is_auto(ht_l) {
                    out[idx].handle_left = Some(hl);
                }
                if is_auto(ht_r) {
                    out[idx].handle_right = Some(hr);
                }
            }
        }
        if ht_l == HandleType::Vector {
            out[idx].handle_left = Some([p2[0] - dvec_a[0] / 3.0, p2[1] - dvec_a[1] / 3.0]);
        }
        if ht_r == HandleType::Vector {
            out[idx].handle_right = Some([p2[0] + dvec_b[0] / 3.0, p2[1] + dvec_b[1] / 3.0]);
        }
        if matches!(ht_l, HandleType::Aligned | HandleType::AlignDoubleside)
            || matches!(ht_r, HandleType::Aligned | HandleType::AlignDoubleside)
        {
            // Enforce per-keyframe collinearity through `p2` preserving handle lengths (`MOT-05`).
            let hl_cur = out[idx]
                .handle_left
                .unwrap_or([p2[0] - dvec_a[0] / 3.0, p2[1] - dvec_a[1] / 3.0]);
            let hr_cur = out[idx]
                .handle_right
                .unwrap_or([p2[0] + dvec_b[0] / 3.0, p2[1] + dvec_b[1] / 3.0]);
            let dl_vec = [p2[0] - hl_cur[0], p2[1] - hl_cur[1]];
            let dr_vec = [hr_cur[0] - p2[0], hr_cur[1] - p2[1]];
            let l_len = (dl_vec[0] * dl_vec[0] + dl_vec[1] * dl_vec[1]).sqrt();
            let r_len = (dr_vec[0] * dr_vec[0] + dr_vec[1] * dr_vec[1]).sqrt();
            let dir = if r_len > 1e-6 && !matches!(ht_r, HandleType::Aligned | HandleType::AlignDoubleside) {
                [dr_vec[0] / r_len, dr_vec[1] / r_len]
            } else if l_len > 1e-6 && !matches!(ht_l, HandleType::Aligned | HandleType::AlignDoubleside) {
                [dl_vec[0] / l_len, dl_vec[1] / l_len]
            } else {
                let sum = [dl_vec[0] + dr_vec[0], dl_vec[1] + dr_vec[1]];
                let sl = (sum[0] * sum[0] + sum[1] * sum[1]).sqrt();
                if sl > 1e-6 {
                    [sum[0] / sl, sum[1] / sl]
                } else {
                    [1.0, 0.0]
                }
            };
            if matches!(ht_l, HandleType::Aligned | HandleType::AlignDoubleside) {
                out[idx].handle_left = Some([p2[0] - dir[0] * l_len, p2[1] - dir[1] * l_len]);
            }
            if matches!(ht_r, HandleType::Aligned | HandleType::AlignDoubleside) {
                out[idx].handle_right = Some([p2[0] + dir[0] * r_len, p2[1] + dir[1] * r_len]);
            }
        }
    }
    out
}

/// Segment handles `(right handle of k0, left handle of k1)` resolved from stored
/// 2D handles / handle types for the pair (Auto types take pre-resolved handles
/// when `resolved` is supplied by the caller).
fn resolve_segment_handles(
    k0: &ScalarKeyframe,
    k1: &ScalarKeyframe,
    resolved: Option<&[ScalarKeyframe]>,
    idx0: usize,
) -> ([f32; 2], [f32; 2]) {
    let p0 = k0.point();
    let p1 = k1.point();
    let span = p1[0] - p0[0];
    let get = |k: &ScalarKeyframe, idx: usize, right: bool| -> Option<[f32; 2]> {
        let side_ht = if right {
            k.handle_right_type.unwrap_or(k.handle_type)
        } else {
            k.handle_left_type.unwrap_or(k.handle_type)
        };
        if matches!(
            side_ht,
            HandleType::Auto
                | HandleType::AutoClamped
                | HandleType::Aligned
                | HandleType::AlignDoubleside
        ) {
            if let Some(res) = resolved {
                let stored = if right {
                    res[idx].handle_right
                } else {
                    res[idx].handle_left
                };
                if stored.is_some() {
                    return stored;
                }
            }
        }
        if side_ht == HandleType::Vector {
            if right {
                Some([
                    p0[0] + (p1[0] - p0[0]) / 3.0,
                    p0[1] + (p1[1] - p0[1]) / 3.0,
                ])
            } else {
                Some([
                    p1[0] - (p1[0] - p0[0]) / 3.0,
                    p1[1] - (p1[1] - p0[1]) / 3.0,
                ])
            }
        } else if right {
            k.handle_right
        } else {
            k.handle_left
        }
    };
    let hr0 = get(k0, idx0, true).unwrap_or([p0[0] + span / 3.0, p0[1]]);
    let hl1 = get(k1, idx0 + 1, false).unwrap_or([p1[0] - span / 3.0, p1[1]]);
    (hr0, hl1)
}

/// Blender-parameterized Back easing (`BLI_easing_back_*`).
pub fn eval_back_param(dir: EasingDir, t: f32, overshoot: f32) -> f32 {
    let u = t.clamp(0.0, 1.0);
    let s = overshoot;
    match dir {
        EasingDir::EaseIn => u * u * ((s + 1.0) * u - s),
        EasingDir::EaseInOut => {
            let so = s * 1.525;
            if u < 0.5 {
                let v = u * 2.0;
                0.5 * (v * v * ((so + 1.0) * v - so))
            } else {
                let v = u * 2.0 - 2.0;
                0.5 * (v * v * ((so + 1.0) * v + so) + 2.0)
            }
        }
        // EaseOut (and Auto, Blender's default).
        _ => {
            let v = u - 1.0;
            v * v * ((s + 1.0) * v + s) + 1.0
        }
    }
}

/// Blender-parameterized Elastic easing (`BLI_easing_elastic_*`, normalized duration 1).
pub fn eval_elastic_param(
    dir: EasingDir,
    t: f32,
    amplitude: f32,
    period: f32,
    change: f32,
) -> f32 {
    let u = t.clamp(0.0, 1.0);
    let pi = std::f32::consts::PI;
    let out_val = |u: f32| -> f32 {
        if u <= 0.0 || u >= 1.0 {
            return u;
        }
        let mut amp = amplitude;
        let mut per = period;
        if per <= 0.0 {
            per = 0.3;
        }
        let mut s = per / 4.0;
        if amp <= 0.0 || amp < change.abs() {
            amp = change;
            if amp.abs() < 1e-9 {
                return u;
            }
        } else {
            s = per / (2.0 * pi) * (change / amp).clamp(-1.0, 1.0).asin();
        }
        let time = -u;
        amp * 2.0f32.powf(10.0 * time) * ((time - s) * (2.0 * pi) / per).sin() / change + 1.0
    };
    let in_val = |u: f32| -> f32 {
        if u <= 0.0 || u >= 1.0 {
            return u;
        }
        let mut amp = amplitude;
        let mut per = period;
        if per <= 0.0 {
            per = 0.3;
        }
        let mut s = per / 4.0;
        if amp <= 0.0 || amp < change.abs() {
            amp = change;
            if amp.abs() < 1e-9 {
                return u;
            }
        } else {
            s = per / (2.0 * pi) * (change / amp).clamp(-1.0, 1.0).asin();
        }
        let time = u - 1.0;
        -(amp * 2.0f32.powf(10.0 * time) * ((time + s) * (2.0 * pi) / per).sin()) / change
    };
    match dir {
        EasingDir::EaseIn => in_val(u),
        EasingDir::EaseInOut => {
            if u < 0.5 {
                0.5 * in_val(u * 2.0)
            } else {
                0.5 * out_val(u * 2.0 - 1.0) + 0.5
            }
        }
        _ => out_val(u),
    }
}

pub fn is_supported_ease(name: &str) -> bool {
    let k = name.trim().to_ascii_lowercase();
    if matches!(
        k.as_str(),
        "" | "linear"
            | "ease_in"
            | "ease_out"
            | "step"
            | "constant"
            | "anime_snap"
            | "snap"
            | "anime_anticipation"
            | "anticipation"
            | "anime_overshoot"
            | "overshoot"
            | "anime_hold"
            | "hold"
            | "snappy_in_out"
    ) {
        return true;
    }
    const FAMS: [&str; 10] = [
        "quad", "cubic", "quart", "quint", "sine", "circ", "back", "bounce", "elastic", "expo",
    ];
    ["in_", "out_", "in_out_"]
        .iter()
        .any(|p| k.strip_prefix(p).is_some_and(|r| FAMS.contains(&r)))
}

fn bounce_out(t: f32) -> f32 {
    let n1 = 7.5625;
    let d1 = 2.75;
    if t < 1.0 / d1 {
        n1 * t * t
    } else if t < 2.0 / d1 {
        let u = t - 1.5 / d1;
        n1 * u * u + 0.75
    } else if t < 2.5 / d1 {
        let u = t - 2.25 / d1;
        n1 * u * u + 0.9375
    } else {
        let u = t - 2.625 / d1;
        n1 * u * u + 0.984375
    }
}

fn ease_in_family(fam: &str, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let pi = std::f32::consts::PI;
    match fam {
        "quad" => t * t,
        "cubic" => t * t * t,
        "quart" => t * t * t * t,
        "quint" => t * t * t * t * t,
        "sine" => 1.0 - (t * pi * 0.5).cos(),
        "circ" => 1.0 - (1.0 - t * t).max(0.0).sqrt(),
        "expo" => {
            if t <= 0.0 {
                0.0
            } else {
                2.0f32.powf(10.0 * (t - 1.0))
            }
        }
        "back" => {
            let c1 = 1.70158;
            (c1 + 1.0) * t * t * t - c1 * t * t
        }
        "bounce" => 1.0 - bounce_out(1.0 - t),
        "elastic" => {
            if t <= 0.0 {
                0.0
            } else if t >= 1.0 {
                1.0
            } else {
                let c4 = (2.0 * pi) / 3.0;
                -(2.0f32.powf(10.0 * t - 10.0)) * ((t * 10.0 - 10.75) * c4).sin()
            }
        }
        _ => t,
    }
}

fn ease_in_out_family(fam: &str, t: f32) -> f32 {
    if t < 0.5 {
        0.5 * ease_in_family(fam, t * 2.0)
    } else {
        1.0 - 0.5 * ease_in_family(fam, (1.0 - t) * 2.0)
    }
}

pub fn eval_penner_ease(name: Option<&str>, t: f32) -> f32 {
    let u = t.clamp(0.0, 1.0);
    let key = name.unwrap_or("linear").trim().to_ascii_lowercase();
    match key.as_str() {
        "linear" | "" => u,
        "ease_in" => ease_in_family("quad", u),
        "ease_out" => 1.0 - ease_in_family("quad", 1.0 - u),
        "step" | "constant" => {
            if u >= 0.999 {
                1.0
            } else {
                0.0
            }
        }
        other => {
            if let Some(fam) = other.strip_prefix("in_out_") {
                ease_in_out_family(fam, u)
            } else if let Some(fam) = other.strip_prefix("in_") {
                ease_in_family(fam, u)
            } else if let Some(fam) = other.strip_prefix("out_") {
                1.0 - ease_in_family(fam, 1.0 - u)
            } else {
                u
            }
        }
    }
}

pub fn eval_ease(ease_name: Option<&str>, bezier: Option<[f32; 4]>, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if let Some([x1, y1, x2, y2]) = bezier {
        return eval_cubic_bezier(x1, y1, x2, y2, t);
    }
    match ease_name
        .unwrap_or("linear")
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "anime_snap" | "snap" => eval_cubic_bezier(0.14, 0.96, 0.22, 1.0, t),
        "anime_anticipation" | "anticipation" => eval_cubic_bezier(0.45, -0.32, 0.22, 1.0, t),
        "anime_overshoot" | "overshoot" => eval_cubic_bezier(0.20, 0.92, 0.34, 1.24, t),
        "anime_hold" | "hold" => {
            if t < 0.72 {
                0.0
            } else {
                eval_cubic_bezier(0.18, 0.95, 0.25, 1.0, (t - 0.72) / 0.28)
            }
        }
        "snappy_in_out" => eval_cubic_bezier(0.76, 0.0, 0.24, 1.0, t),
        other => eval_penner_ease(Some(other), t),
    }
}

fn resolved_auto_keys(keys: &[ScalarKeyframe]) -> Option<Vec<ScalarKeyframe>> {
    if keys.iter().any(|k| {
        let l = k.handle_left_type.unwrap_or(k.handle_type);
        let r = k.handle_right_type.unwrap_or(k.handle_type);
        matches!(
            l,
            HandleType::Auto
                | HandleType::AutoClamped
                | HandleType::Vector
                | HandleType::Aligned
                | HandleType::AlignDoubleside
        ) || matches!(
            r,
            HandleType::Auto
                | HandleType::AutoClamped
                | HandleType::Vector
                | HandleType::Aligned
                | HandleType::AlignDoubleside
        )
    }) {
        Some(recompute_auto_handles(keys, false))
    } else {
        None
    }
}

/// Evaluates segment `idx -> idx+1` at `t`. Explicit `interpolation` on the first
/// key wins (Blender semantics); otherwise stored 2D handles select the 2D Bezier
/// path, and legacy `ease`/`bezier` behaviour is preserved exactly.
fn eval_segment_at(
    keys: &[ScalarKeyframe],
    resolved: Option<&[ScalarKeyframe]>,
    idx: usize,
    t: f32,
) -> f32 {
    let k0 = &keys[idx];
    let k1 = &keys[(idx + 1).min(keys.len() - 1)];
    let span = k1.t - k0.t;
    if span <= 1e-6 {
        return k1.value;
    }
    let u = ((t - k0.t) / span).clamp(0.0, 1.0);
    let delta = k1.value - k0.value;
    if let Some(mode) = k0.interpolation {
        return match mode {
            InterpMode::Constant => k0.value,
            InterpMode::Linear => k0.value + delta * u,
            InterpMode::Bezier => {
                let (hr, hl) = resolve_segment_handles(k0, k1, resolved, idx);
                eval_bezier_segment_2d(k0.point(), hr, hl, k1.point(), t)
            }
            InterpMode::Back => {
                k0.value + delta * eval_back_param(k0.easing_dir, u, k0.back_overshoot)
            }
            InterpMode::Elastic => {
                let period_norm = if k0.elastic_period > 0.0 {
                    k0.elastic_period / span
                } else {
                    0.0
                };
                k0.value
                    + delta
                        * eval_elastic_param(
                            k0.easing_dir,
                            u,
                            k0.elastic_amplitude,
                            period_norm,
                            delta,
                        )
            }
            _ => {
                let fam = mode.family().unwrap_or("linear");
                let w = match k0.easing_dir {
                    EasingDir::EaseIn => ease_in_family(fam, u),
                    EasingDir::EaseInOut => ease_in_out_family(fam, u),
                    EasingDir::Auto | EasingDir::EaseOut => 1.0 - ease_in_family(fam, 1.0 - u),
                };
                k0.value + delta * w
            }
        };
    }
    let has_2d_handles = k0.handle_right.is_some()
        || k1.handle_left.is_some()
        || matches!(
            k0.handle_right_type.unwrap_or(k0.handle_type),
            HandleType::Auto
                | HandleType::AutoClamped
                | HandleType::Vector
                | HandleType::Aligned
                | HandleType::AlignDoubleside
        )
        || matches!(
            k1.handle_left_type.unwrap_or(k1.handle_type),
            HandleType::Auto
                | HandleType::AutoClamped
                | HandleType::Vector
                | HandleType::Aligned
                | HandleType::AlignDoubleside
        );
    if has_2d_handles {
        let (hr, hl) = resolve_segment_handles(k0, k1, resolved, idx);
        return eval_bezier_segment_2d(k0.point(), hr, hl, k1.point(), t);
    }
    let w = eval_ease(
        k1.ease.as_deref().or(k0.ease.as_deref()),
        k1.bezier.or(k0.bezier),
        u,
    );
    k0.value + delta * w
}

pub fn interpolate_keyframes_scalar(keys: &[ScalarKeyframe], t: f32, default_val: f32) -> f32 {
    if keys.is_empty() {
        return default_val;
    }
    if keys.len() == 1 || t <= keys[0].t {
        return keys[0].value;
    }
    let last = &keys[keys.len() - 1];
    if t >= last.t {
        return last.value;
    }
    let idx = keys.partition_point(|k| k.t <= t).saturating_sub(1);
    let resolved = resolved_auto_keys(keys);
    let resolved_ref = resolved.as_deref();
    eval_segment_at(keys, resolved_ref, idx, t)
}

// ============================================================================
// Per-curve extrapolation & F-Curve modifier stack (Blender parity: M01)
// ============================================================================

/// Extrapolation mode used outside `[first.t, last.t]` (Blender FCurve extrapolation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExtrapolationMode {
    /// Hold the edge keyframe value (default; matches legacy behavior).
    #[default]
    Constant,
    /// Extend the first/last segment slope.
    Linear,
    /// Repeat the keyframe span cyclically.
    Cycle,
    /// Repeat cyclically, accumulating the value span on every cycle.
    CycleWithOffset,
    /// Mirror the span back and forth (ping-pong).
    Bounce,
}

/// Shape of a function-generator modifier (Blender FModifier FnGenerator).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FnGeneratorKind {
    Sine,
    Cosine,
    Tan,
    Sqrt,
    Ln,
    Sinc,
    Square,
    Triangle,
    Sawtooth,
}

/// How a `Cycles` modifier repeats the curve (Blender FModifier Cycles modes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CycleRepeatMode {
    /// Repeat the motion as-is.
    Absolute,
    /// Repeat with offset: each cycle shifts by the curve's value span.
    Offset,
    /// Mirror (ping-pong) every odd cycle (`MOT-04`, Blender `FCM_EXTRAPOLATE_MIRROR`).
    Mirror,
}

fn default_one_f32() -> f32 {
    1.0
}
fn default_noise_roughness() -> f32 {
    0.5
}
fn default_noise_lacunarity() -> f32 {
    2.0
}
fn default_smooth_sigma() -> f32 {
    0.33
}
fn default_filter_width() -> f32 {
    6.0
}

/// How a Noise modifier combines with the curve (Blender `FCM_NOISE_MODIF_*`).
/// Default is `Add` for backward compatibility with legacy Aetheria noise spec
/// (Blender's own default is Replace; select it explicitly for Blender parity).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NoiseBlendMode {
    #[default]
    Add,
    Subtract,
    Multiply,
    Replace,
}

/// One entry of a Blender-style F-Curve modifier stack (kernel K-MOT4).
/// Execution order follows Blender `evaluate_fcurve_ex`: time modifiers
/// (Stepped/Cycles/Limits-time) run in *reverse* stack order, then the base
/// curve, then value modifiers in forward order — each blended by its
/// `influence` including `restrict_range`/`blend_in`/`blend_out` ramps
/// (`eval_fmodifier_influence`, ported from `fmodifier.cc`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum FcurveModifier {
    /// Polynomial generator `a*t^3 + b*t^2 + c*t + d`; replaces the curve unless `additive`.
    Generator {
        coefficients: [f32; 4],
        additive: bool,
    },
    /// Function generator: `offset + amplitude * kind(frequency*t + phase)`;
    /// `additive` adds to the curve instead of replacing it (Blender flag).
    FnGenerator {
        kind: FnGeneratorKind,
        amplitude: f32,
        phase: f32,
        frequency: f32,
        offset: f32,
        #[serde(default)]
        additive: bool,
    },
    /// Envelope. Legacy form (`points` multipliers blended by `influence`) is
    /// kept for backward compatibility; when `points_minmax` is non-empty the
    /// true Blender model applies: `fac = (v - (midval + ref_min)) /
    /// (ref_max - ref_min)`, result `min(t) + fac * (max(t) - min(t))` with
    /// `(min, max)` interpolated from the `(time, min, max)` points.
    Envelope {
        points: Vec<(f32, f32)>,
        influence: f32,
        #[serde(default)]
        midval: f32,
        #[serde(default)]
        ref_min: f32,
        #[serde(default = "default_one_f32")]
        ref_max: f32,
        #[serde(default)]
        points_minmax: Vec<(f32, f32, f32)>,
    },
    /// Repeat the curve outside its range; `-1` repeats forever in that direction.
    Cycles {
        before: i32,
        after: i32,
        mode: CycleRepeatMode,
        #[serde(default)]
        before_mode: Option<CycleRepeatMode>,
        #[serde(default)]
        after_mode: Option<CycleRepeatMode>,
    },
    /// Deterministic value noise. `roughness` is the per-octave amplitude
    /// factor and `lacunarity` the per-octave frequency factor (Blender
    /// `FMod_Noise`); defaults 0.5 / 2.0 reproduce the legacy octaves exactly.
    Noise {
        scale: f32,
        strength: f32,
        phase: f32,
        depth: u32,
        #[serde(default)]
        offset: f32,
        #[serde(default)]
        modification: NoiseBlendMode,
        #[serde(default = "default_noise_roughness")]
        roughness: f32,
        #[serde(default = "default_noise_lacunarity")]
        lacunarity: f32,
    },
    /// Clamp evaluated value (`min`/`max`) and optionally evaluation time
    /// (`time_min`/`time_max`, Blender `rect.xmin/xmax` limits).
    Limits {
        min: Option<f32>,
        max: Option<f32>,
        #[serde(default)]
        time_min: Option<f32>,
        #[serde(default)]
        time_max: Option<f32>,
    },
    /// Quantize evaluation time to a fixed step (Blender Stepped modifier).
    Stepped {
        step: f32,
        offset: f32,
        #[serde(default)]
        no_before: bool,
        #[serde(default)]
        no_after: bool,
    },
    /// Legacy key-value smoothing (`gaussian: false`, pre-pass over key values,
    /// backward compatible) or Blender Gaussian sample smoothing
    /// (`gaussian: true`, sigma/filter_width over the unmodified curve).
    Smooth {
        iterations: usize,
        factor: f32,
        #[serde(default = "default_smooth_sigma")]
        sigma: f32,
        #[serde(default = "default_filter_width")]
        filter_width: f32,
        #[serde(default)]
        gaussian: bool,
    },
}

/// Common Blender `FModifier` properties wrapping one modifier kind (K-MOT4).
/// Serialized flat alongside the kind (legacy JSON without these fields reads
/// back as enabled / influence 1 / unrestricted).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FcurveModifierEntry {
    #[serde(flatten)]
    pub modifier: FcurveModifier,
    pub enabled: bool,
    pub influence: f32,
    /// Blender `sfra..efra` restriction (curve-time units); `None` = unrestricted.
    pub restrict_range: Option<(f32, f32)>,
    /// Blend-in/out ramps inside the restricted range (curve-time units).
    pub blend_in: f32,
    pub blend_out: f32,
}

impl Default for FcurveModifierEntry {
    fn default() -> Self {
        Self {
            modifier: FcurveModifier::Limits {
                min: None,
                max: None,
                time_min: None,
                time_max: None,
            },
            enabled: true,
            influence: 1.0,
            restrict_range: None,
            blend_in: 0.0,
            blend_out: 0.0,
        }
    }
}

impl FcurveModifierEntry {
    pub fn new(modifier: FcurveModifier) -> Self {
        Self {
            modifier,
            ..Default::default()
        }
    }

    pub fn with_influence(modifier: FcurveModifier, influence: f32) -> Self {
        Self {
            modifier,
            influence,
            ..Default::default()
        }
    }

    pub fn with_range(
        modifier: FcurveModifier,
        sfra: f32,
        efra: f32,
        blend_in: f32,
        blend_out: f32,
    ) -> Self {
        Self {
            modifier,
            restrict_range: Some((sfra, efra)),
            blend_in,
            blend_out,
            ..Default::default()
        }
    }

    /// Blender `eval_fmodifier_influence`: 0 when disabled or outside the
    /// restricted range, linear ramps across blend_in/blend_out, else influence.
    pub fn influence_at(&self, evaltime: f32) -> f32 {
        if !self.enabled {
            return 0.0;
        }
        let influence = if self.influence.is_finite() {
            self.influence
        } else {
            1.0
        };
        if let Some((sfra, efra)) = self.restrict_range {
            if evaltime < sfra || evaltime > efra {
                return 0.0;
            }
            if self.blend_in > 0.0 && (sfra..=sfra + self.blend_in).contains(&evaltime) {
                let a = sfra;
                let b = sfra + self.blend_in;
                return influence * (evaltime - a) / (b - a);
            }
            if self.blend_out > 0.0 && (efra - self.blend_out..=efra).contains(&evaltime) {
                let a = efra;
                let b = efra - self.blend_out;
                return influence * (evaltime - a) / (b - a);
            }
        }
        influence
    }
}

/// Full per-curve evaluation spec: extrapolation on both ends + modifier stack
/// + optional dense `FPoint` samples (Blender `fcurve_eval_samples`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FcurveSpec {
    pub extrapolate_before: ExtrapolationMode,
    pub extrapolate_after: ExtrapolationMode,
    pub modifiers: Vec<FcurveModifierEntry>,
    /// Dense `(time, value)` samples; when non-empty they are the base curve
    /// (evaluated piecewise-linearly) instead of `keys`.
    pub samples: Vec<[f32; 2]>,
}

fn eval_inside_range(keys: &[ScalarKeyframe], t: f32) -> f32 {
    if keys.len() == 1 {
        return keys[0].value;
    }
    let idx = keys.partition_point(|k| k.t <= t).saturating_sub(1);
    let resolved = resolved_auto_keys(keys);
    eval_segment_at(keys, resolved.as_deref(), idx, t)
}

fn edge_slope(keys: &[ScalarKeyframe], at_start: bool) -> f32 {
    if keys.len() < 2 {
        return 0.0;
    }
    let (a, b) = if at_start {
        (&keys[0], &keys[1])
    } else {
        (&keys[keys.len() - 2], &keys[keys.len() - 1])
    };
    let dt = b.t - a.t;
    if dt.abs() <= 1e-6 {
        0.0
    } else {
        (b.value - a.value) / dt
    }
}

/// Wraps `t` into `[first.t, last.t]`; returns `(wrapped_t, signed_cycle_count)`.
fn wrap_into_span(t: f32, first_t: f32, last_t: f32) -> (f32, i32) {
    let span = last_t - first_t;
    if span <= 1e-6 {
        return (first_t, 0);
    }
    let rel = t - first_t;
    let mut cycles = (rel / span).floor();
    let mut wrapped_rel = rel - cycles * span;
    if wrapped_rel > span - 1e-6 && rel > 0.0 {
        wrapped_rel = span;
        cycles -= 1.0;
    }
    (first_t + wrapped_rel.clamp(0.0, span), cycles as i32)
}

fn bounce_into_span(t: f32, first_t: f32, last_t: f32) -> f32 {
    let span = last_t - first_t;
    if span <= 1e-6 {
        return first_t;
    }
    let rel = (t - first_t).rem_euclid(2.0 * span);
    first_t + if rel <= span { rel } else { 2.0 * span - rel }
}

fn eval_extrapolated(
    keys: &[ScalarKeyframe],
    t: f32,
    before: ExtrapolationMode,
    after: ExtrapolationMode,
) -> f32 {
    let first = &keys[0];
    let last = &keys[keys.len() - 1];
    if t < first.t {
        match before {
            ExtrapolationMode::Constant => first.value,
            ExtrapolationMode::Linear => first.value + edge_slope(keys, true) * (t - first.t),
            ExtrapolationMode::Cycle => {
                let (w, _) = wrap_into_span(t, first.t, last.t);
                eval_inside_range(keys, w)
            }
            ExtrapolationMode::CycleWithOffset => {
                let (w, cyc) = wrap_into_span(t, first.t, last.t);
                eval_inside_range(keys, w) + cyc as f32 * (last.value - first.value)
            }
            ExtrapolationMode::Bounce => eval_inside_range(keys, bounce_into_span(t, first.t, last.t)),
        }
    } else if t > last.t {
        match after {
            ExtrapolationMode::Constant => last.value,
            ExtrapolationMode::Linear => last.value + edge_slope(keys, false) * (t - last.t),
            ExtrapolationMode::Cycle => {
                let (w, _) = wrap_into_span(t, first.t, last.t);
                eval_inside_range(keys, w)
            }
            ExtrapolationMode::CycleWithOffset => {
                let (w, cyc) = wrap_into_span(t, first.t, last.t);
                eval_inside_range(keys, w) + cyc as f32 * (last.value - first.value)
            }
            ExtrapolationMode::Bounce => eval_inside_range(keys, bounce_into_span(t, first.t, last.t)),
        }
    } else {
        eval_inside_range(keys, t)
    }
}

pub(crate) fn smooth_key_values_pub(
    keys: &[ScalarKeyframe],
    iterations: usize,
    factor: f32,
) -> Vec<ScalarKeyframe> {
    smooth_key_values(keys, iterations, factor)
}

fn smooth_key_values(keys: &[ScalarKeyframe], iterations: usize, factor: f32) -> Vec<ScalarKeyframe> {
    let mut out = keys.to_vec();
    if out.len() < 3 {
        return out;
    }
    let f = factor.clamp(0.0, 1.0);
    for _ in 0..iterations {
        let prev: Vec<f32> = out.iter().map(|k| k.value).collect();
        for i in 1..out.len() - 1 {
            let avg = (prev[i - 1] + prev[i + 1]) * 0.5;
            out[i].value = prev[i] + (avg - prev[i]) * f;
        }
    }
    out
}

fn lattice_hash(n: f32, phase: f32) -> f32 {
    let s = (n * 127.1 + phase * 311.7).sin() * 43758.5453123;
    s.rem_euclid(1.0) * 2.0 - 1.0
}

/// Deterministic 1D value noise in `[-1, 1]` (Blender Noise modifier equivalent).
/// `roughness` scales amplitude per octave, `lacunarity` frequency per octave
/// (defaults 0.5 / 2.0 reproduce the pre-K-MOT4 octaves exactly).
fn fcurve_noise_1d_params(
    t: f32,
    scale: f32,
    phase: f32,
    depth: u32,
    roughness: f32,
    lacunarity: f32,
) -> f32 {
    let scale = if scale.is_finite() && scale > 1e-6 { scale } else { 1.0 };
    let rough = if roughness.is_finite() && roughness > 0.0 {
        roughness
    } else {
        0.5
    };
    let lac = if lacunarity.is_finite() && lacunarity > 0.0 {
        lacunarity
    } else {
        2.0
    };
    let mut sum = 0.0f32;
    let mut amp = 1.0f32;
    let mut freq = scale;
    let mut norm = 0.0f32;
    for _ in 0..depth.clamp(1, 8) {
        let x = t * freq + phase;
        let n0 = x.floor();
        let frac = x - n0;
        let u = frac * frac * (3.0 - 2.0 * frac);
        let v = lattice_hash(n0, phase) * (1.0 - u) + lattice_hash(n0 + 1.0, phase) * u;
        sum += v * amp;
        norm += amp;
        amp *= rough;
        freq *= lac;
    }
    if norm > 1e-6 { sum / norm } else { 0.0 }
}

fn envelope_at(points: &[(f32, f32)], t: f32) -> f32 {
    if points.is_empty() {
        return 1.0;
    }
    let mut pts: Vec<(f32, f32)> = points.to_vec();
    pts.sort_by(|a, b| a.0.total_cmp(&b.0));
    if t <= pts[0].0 {
        return pts[0].1;
    }
    let last = pts[pts.len() - 1];
    if t >= last.0 {
        return last.1;
    }
    for w in pts.windows(2) {
        let (t0, v0) = w[0];
        let (t1, v1) = w[1];
        if t >= t0 && t <= t1 {
            let span = (t1 - t0).abs();
            if span <= 1e-6 {
                return v1;
            }
            return v0 + (v1 - v0) * ((t - t0) / span).clamp(0.0, 1.0);
        }
    }
    last.1
}

fn fn_generator_eval(kind: FnGeneratorKind, arg: f32) -> f32 {
    match kind {
        FnGeneratorKind::Sine => arg.sin(),
        FnGeneratorKind::Cosine => arg.cos(),
        FnGeneratorKind::Tan => arg.tan().clamp(-1e6, 1e6),
        FnGeneratorKind::Sqrt => {
            if arg >= 0.0 {
                arg.sqrt()
            } else {
                0.0
            }
        }
        FnGeneratorKind::Ln => {
            if arg > 1e-6 {
                arg.ln()
            } else {
                0.0
            }
        }
        FnGeneratorKind::Sinc => {
            if arg.abs() < 1e-5 {
                1.0
            } else {
                arg.sin() / arg
            }
        }
        FnGeneratorKind::Square => {
            if arg.sin() >= 0.0 { 1.0 } else { -1.0 }
        }
        FnGeneratorKind::Triangle => (2.0 / std::f32::consts::PI) * arg.sin().asin(),
        FnGeneratorKind::Sawtooth => {
            let x = arg / (2.0 * std::f32::consts::PI);
            2.0 * (x - x.floor()) - 1.0
        }
    }
}

/// Blender envelope `(min, max)` at `t` from `(time, min, max)` points
/// (`fcm_envelope_evaluate` interpolation, edge values extended outside).
fn envelope_minmax_at(points: &[(f32, f32, f32)], t: f32) -> (f32, f32) {
    if points.is_empty() {
        return (0.0, 1.0);
    }
    let mut pts: Vec<(f32, f32, f32)> = points.to_vec();
    pts.sort_by(|a, b| a.0.total_cmp(&b.0));
    if t <= pts[0].0 {
        return (pts[0].1, pts[0].2);
    }
    let last = pts[pts.len() - 1];
    if t >= last.0 {
        return (last.1, last.2);
    }
    for w in pts.windows(2) {
        let (t0, mn0, mx0) = w[0];
        let (t1, mn1, mx1) = w[1];
        if t >= t0 && t <= t1 {
            let diff = t1 - t0;
            if diff.abs() <= 1e-9 {
                return (mn1, mx1);
            }
            let afac = (t - t0) / diff;
            let bfac = (t1 - t) / diff;
            return (bfac * mn0 + afac * mn1, bfac * mx0 + afac * mx1);
        }
    }
    (last.1, last.2)
}

/// Cycles time remap (Blender `fcm_cycles_time`): `(wrapped_time, y_offset)`
/// where the value phase adds `y_offset` (`storage->cycyofs`).
fn cycles_time_remap(
    t: f32,
    first_t: f32,
    last_t: f32,
    first_v: f32,
    last_v: f32,
    before: i32,
    after: i32,
    before_mode: CycleRepeatMode,
    after_mode: CycleRepeatMode,
) -> (f32, f32) {
    let span_v = last_v - first_v;
    let (wrapped, cycles) = wrap_into_span(t, first_t, last_t);
    if t < first_t {
        let needed = -cycles;
        if before >= 0 && needed > before {
            return (
                first_t,
                match before_mode {
                    CycleRepeatMode::Absolute | CycleRepeatMode::Mirror => 0.0,
                    CycleRepeatMode::Offset => -before as f32 * span_v,
                },
            );
        }
        let wt = if before_mode == CycleRepeatMode::Mirror && (needed & 1) == 1 {
            first_t + last_t - wrapped
        } else {
            wrapped
        };
        (
            wt,
            match before_mode {
                CycleRepeatMode::Absolute | CycleRepeatMode::Mirror => 0.0,
                CycleRepeatMode::Offset => cycles as f32 * span_v,
            },
        )
    } else {
        let needed = cycles;
        if after >= 0 && needed > after {
            return (
                last_t,
                match after_mode {
                    CycleRepeatMode::Absolute | CycleRepeatMode::Mirror => 0.0,
                    CycleRepeatMode::Offset => after as f32 * span_v,
                },
            );
        }
        let wt = if after_mode == CycleRepeatMode::Mirror && (needed & 1) == 1 {
            first_t + last_t - wrapped
        } else {
            wrapped
        };
        (
            wt,
            match after_mode {
                CycleRepeatMode::Absolute | CycleRepeatMode::Mirror => 0.0,
                CycleRepeatMode::Offset => cycles as f32 * span_v,
            },
        )
    }
}

/// Blender Gaussian Smooth sample (`fcm_smooth_frame`): weighted average of the
/// unmodified curve at unit-spaced samples in `[t - filter_width, t + filter_width]`
/// with weights `exp(-((d / filter_width)^2) / (2 sigma^2))` (normalized).
/// Sub-unit times interpolate between the smoothed neighbouring unit frames,
/// exactly like `fcm_smooth_evaluate`.
pub fn gaussian_smooth_at(keys: &[ScalarKeyframe], t: f32, sigma: f32, filter_width: f32) -> f32 {
    if keys.is_empty() {
        return 0.0;
    }
    let fw = if filter_width.is_finite() && filter_width > 0.1 {
        filter_width
    } else {
        6.0
    };
    let sig = if sigma.is_finite() && sigma > 1e-6 { sigma } else { 0.33 };
    let frame = |ft: f32| -> f32 {
        let start = (ft - fw).floor();
        let end = (ft + fw).ceil();
        let two_sigma_sq = 2.0 * sig * sig;
        let mut weighted = 0.0f32;
        let mut total_w = 0.0f32;
        let mut sample_time = start;
        while sample_time <= end {
            let d = sample_time - ft;
            let dn = d / fw;
            let w = (-(dn * dn) / two_sigma_sq).exp();
            weighted += w * eval_inside_range(keys, sample_time.clamp(keys[0].t, keys[keys.len() - 1].t));
            total_w += w;
            sample_time += 1.0;
        }
        if total_w > 1e-12 {
            weighted / total_w
        } else {
            eval_inside_range(keys, ft.clamp(keys[0].t, keys[keys.len() - 1].t))
        }
    };
    let lo = t.floor();
    let frac = t - lo;
    if frac.abs() <= f32::EPSILON {
        frame(t)
    } else {
        let a = frame(lo);
        let b = frame(lo + 1.0);
        a + (b - a) * frac
    }
}

/// Evaluates a curve with per-curve extrapolation modes and an F-Curve modifier stack.
///
/// Pipeline (Blender `evaluate_fcurve_ex` parity, K-MOT4): legacy Smooth pre-pass
/// (compat) → time modifiers in reverse stack order (Stepped/Cycles/Limits-time,
/// each blended by its influence) → base evaluation at the modified time (FPoint
/// samples when present, else Cycles-remapped time inside the span, else
/// extrapolation) → value modifiers in forward stack order, each blended by
/// `eval_fmodifier_influence` (enabled/range/blend ramps).
pub fn interpolate_keyframes_scalar_ex(
    keys: &[ScalarKeyframe],
    t: f32,
    default_val: f32,
    spec: &FcurveSpec,
) -> f32 {
    if keys.is_empty() && spec.samples.is_empty() {
        return default_val;
    }
    // FPoint dense samples become the base curve (piecewise-linear keys).
    let sample_keys: Vec<ScalarKeyframe> = spec
        .samples
        .iter()
        .filter(|s| s[0].is_finite() && s[1].is_finite())
        .map(|s| {
            ScalarKeyframe {
                t: s[0],
                value: s[1],
                ease: Some("linear".into()),
                ..Default::default()
            }
        })
        .collect();
    // Legacy Smooth pre-pass (compat): first enabled non-Gaussian Smooth entry
    // smooths key values before base evaluation, as before K-MOT4.
    let smoothed;
    let working: &[ScalarKeyframe] = if !sample_keys.is_empty() {
        &sample_keys
    } else if let Some((iterations, factor)) =
        spec.modifiers.iter().find_map(|e| match &e.modifier {
            FcurveModifier::Smooth {
                iterations,
                factor,
                gaussian: false,
                ..
            } if e.enabled => Some((*iterations, *factor)),
            _ => None,
        }) {
        smoothed = smooth_key_values(keys, iterations, factor);
        &smoothed
    } else {
        keys
    };
    if working.is_empty() {
        return default_val;
    }
    let first = &working[0];
    let last = &working[working.len() - 1];
    let (first_t, last_t, first_v, last_v) = (first.t, last.t, first.value, last.value);

    // Time modifiers in reverse stack order (Blender evaluate_time_fmodifiers).
    let mut devaltime = t;
    let mut cycles_yofs: std::collections::HashMap<usize, f32> = std::collections::HashMap::new();
    let mut cycles_active = false;
    for (idx, entry) in spec.modifiers.iter().enumerate().rev() {
        if !entry.enabled {
            continue;
        }
        let fac = entry.influence_at(devaltime);
        if fac <= 0.0 {
            continue;
        }
        match &entry.modifier {
            FcurveModifier::Stepped { step, offset, no_before, no_after } => {
                let skip = (*no_before && devaltime < first_t) || (*no_after && devaltime > last_t);
                if !skip && *step > 1e-6 && step.is_finite() && offset.is_finite() {
                    let nval = offset + ((devaltime - offset) / step).floor() * step;
                    devaltime += (nval - devaltime) * fac;
                }
            }
            FcurveModifier::Cycles {
                before,
                after,
                mode,
                before_mode,
                after_mode,
            } => {
                let (nt, yofs) = cycles_time_remap(
                    devaltime,
                    first_t,
                    last_t,
                    first_v,
                    last_v,
                    *before,
                    *after,
                    before_mode.unwrap_or(*mode),
                    after_mode.unwrap_or(*mode),
                );
                cycles_yofs.insert(idx, yofs);
                cycles_active = true;
                devaltime += (nt - devaltime) * fac;
            }
            FcurveModifier::Limits {
                time_min, time_max, ..
            } => {
                let mut nt = devaltime;
                if let Some(lo) = time_min.filter(|v| v.is_finite()) {
                    nt = nt.max(lo);
                }
                if let Some(hi) = time_max.filter(|v| v.is_finite()) {
                    nt = nt.min(hi);
                }
                devaltime += (nt - devaltime) * fac;
            }
            _ => {}
        }
    }

    // Base evaluation at the modified time.
    let mut value = if devaltime < first_t || devaltime > last_t {
        if cycles_active {
            eval_inside_range(working, devaltime.clamp(first_t, last_t))
        } else {
            eval_extrapolated(working, devaltime, spec.extrapolate_before, spec.extrapolate_after)
        }
    } else {
        eval_inside_range(working, devaltime)
    };

    // Value modifiers in forward stack order (Blender evaluate_value_fmodifiers).
    for (idx, entry) in spec.modifiers.iter().enumerate() {
        if !entry.enabled {
            continue;
        }
        let fac = entry.influence_at(devaltime);
        if fac <= 0.0 {
            continue;
        }
        match &entry.modifier {
            FcurveModifier::Generator {
                coefficients,
                additive,
            } => {
                let [a, b, c, d] = *coefficients;
                let poly = ((a * devaltime + b) * devaltime + c) * devaltime + d;
                let nval = if *additive { value + poly } else { poly };
                value += (nval - value) * fac;
            }
            FcurveModifier::FnGenerator {
                kind,
                amplitude,
                phase,
                frequency,
                offset,
                additive,
            } => {
                let fnv =
                    offset + amplitude * fn_generator_eval(*kind, frequency * devaltime + phase);
                let nval = if *additive { value + fnv } else { fnv };
                value += (nval - value) * fac;
            }
            FcurveModifier::Envelope {
                points,
                influence,
                midval,
                ref_min,
                ref_max,
                points_minmax,
            } => {
                if points_minmax.is_empty() {
                    // Legacy multiplier form; entry influence and the variant's
                    // own influence combine (both default 1 in legacy data).
                    let env = envelope_at(points, devaltime);
                    let inf = influence.clamp(0.0, 1.0) * fac;
                    value *= 1.0 + inf * (env - 1.0);
                } else {
                    let (mn, mx) = envelope_minmax_at(points_minmax, devaltime);
                    let denom = ref_max - ref_min;
                    let ratio = if denom.abs() > 1e-9 {
                        (value - (midval + ref_min)) / denom
                    } else {
                        0.0
                    };
                    let nval = mn + ratio * (mx - mn);
                    value += (nval - value) * fac;
                }
            }
            FcurveModifier::Noise {
                scale,
                strength,
                phase,
                depth,
                offset,
                modification,
                roughness,
                lacunarity,
            } => {
                let n = fcurve_noise_1d_params(
                    devaltime - offset,
                    *scale,
                    *phase,
                    *depth,
                    *roughness,
                    *lacunarity,
                );
                let nval = match modification {
                    NoiseBlendMode::Add => value + n * strength,
                    NoiseBlendMode::Subtract => value - n * strength,
                    NoiseBlendMode::Multiply => value * n * strength,
                    // Blender Replace: cvalue + (noise01 - 0.5) * strength.
                    NoiseBlendMode::Replace => value + 0.5 * n * strength,
                };
                value += (nval - value) * fac;
            }
            FcurveModifier::Limits { min, max, .. } => {
                let mut nval = value;
                if let Some(lo) = min.filter(|v| v.is_finite()) {
                    nval = nval.max(lo);
                }
                if let Some(hi) = max.filter(|v| v.is_finite()) {
                    nval = nval.min(hi);
                }
                value += (nval - value) * fac;
            }
            FcurveModifier::Cycles { .. } => {
                if let Some(yofs) = cycles_yofs.get(&idx) {
                    value += yofs * fac;
                }
            }
            FcurveModifier::Smooth {
                sigma,
                filter_width,
                gaussian: true,
                ..
            } => {
                let src: &[ScalarKeyframe] = if !sample_keys.is_empty() {
                    &sample_keys
                } else {
                    keys
                };
                if !src.is_empty() {
                    let nval = gaussian_smooth_at(src, devaltime, *sigma, *filter_width);
                    value += (nval - value) * fac;
                }
            }
            FcurveModifier::Smooth { .. } | FcurveModifier::Stepped { .. } => {}
        }
    }
    value
}

/// Shortest-arc scalar interpolation over a cyclic `[min, max]` interval (e.g. `-180..=180` deg).
pub fn interpolate_keyframes_wrapped_scalar(
    keys: &[ScalarKeyframe],
    t: f32,
    default_val: f32,
    min: f32,
    max: f32,
) -> f32 {
    if keys.is_empty() {
        return default_val;
    }
    if keys.len() == 1 || t <= keys[0].t {
        return keys[0].value;
    }
    let last = &keys[keys.len() - 1];
    if t >= last.t {
        return last.value;
    }
    let span_val = (max - min).max(1e-5);
    let idx = keys.partition_point(|k| k.t <= t).saturating_sub(1);
    let k0 = &keys[idx];
    let k1 = &keys[(idx + 1).min(keys.len() - 1)];
    let dt = k1.t - k0.t;
    if dt <= 1e-6 {
        return k1.value;
    }
    let u = ((t - k0.t) / dt).clamp(0.0, 1.0);
    let w = eval_ease(
        k1.ease.as_deref().or(k0.ease.as_deref()),
        k1.bezier.or(k0.bezier),
        u,
    );
    let mut delta = (k1.value - k0.value).rem_euclid(span_val);
    if delta > span_val * 0.5 {
        delta -= span_val;
    }
    let raw = k0.value + delta * w;
    min + (raw - min).rem_euclid(span_val)
}

fn safe_normalize_quat(q: Quat) -> Quat {
    if !q.is_finite() || q.length_squared() < 1e-8 {
        Quat::IDENTITY
    } else {
        q.normalize()
    }
}

/// Shortest-path quaternion SLERP guaranteeing hemisphere continuity (`dot >= 0`) and zero-quat safety.
pub fn slerp_shortest_path(q0: Quat, q1: Quat, t: f32) -> Quat {
    let a = safe_normalize_quat(q0);
    let mut b = safe_normalize_quat(q1);
    if a.dot(b) < 0.0 {
        b = -b;
    }
    safe_normalize_quat(a.slerp(b, t.clamp(0.0, 1.0)))
}

pub fn interpolate_transform3d(
    a: &Transform3D,
    b: &Transform3D,
    t: f32,
    ease: Option<&str>,
) -> Transform3D {
    let w = eval_ease(ease, None, t);
    Transform3D {
        pos: a.pos.lerp(b.pos, w),
        rot: slerp_shortest_path(a.rot, b.rot, w),
        scale: a.scale.lerp(b.scale, w),
    }
}

pub fn interpolate_catmull_rom_vec3(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, t: f32) -> Vec3 {
    let u = t.clamp(0.0, 1.0);
    let u2 = u * u;
    let u3 = u2 * u;
    0.5 * ((2.0 * p1)
        + (-p0 + p2) * u
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * u2
        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * u3)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathSample {
    pub pos: Vec3,
    pub tangent: Vec3,
    pub total_length: f32,
}

fn lookup_path_pos(samples: &[Vec3], cum_len: &[f32], dist: f32) -> Vec3 {
    let idx = cum_len.partition_point(|&d| d < dist);
    if idx == 0 {
        return samples[0];
    }
    if idx >= samples.len() {
        return *samples.last().unwrap_or(&Vec3::ZERO);
    }
    let d0 = cum_len[idx - 1];
    let d1 = cum_len[idx];
    let f = if (d1 - d0).abs() > 1e-6 {
        ((dist - d0) / (d1 - d0)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    samples[idx - 1].lerp(samples[idx], f)
}

/// Evaluates an arc-length parameterized C1 Catmull-Rom 3D path from `start` through `waypoints` to `end`.
pub fn sample_arc_length_path(
    start: Vec3,
    waypoints: &[[f32; 3]],
    end: Vec3,
    u: f32,
) -> PathSample {
    let mut pts = Vec::with_capacity(waypoints.len() + 2);
    pts.push(start);
    for wp in waypoints {
        let v = Vec3::from_array(*wp);
        if v.is_finite() && v.distance_squared(*pts.last().unwrap_or(&start)) > 1e-6 {
            pts.push(v);
        }
    }
    if end.is_finite() && end.distance_squared(*pts.last().unwrap_or(&start)) > 1e-6 {
        pts.push(end);
    }
    if pts.len() < 2 {
        return PathSample {
            pos: start,
            tangent: Vec3::Z,
            total_length: 0.0,
        };
    }

    let spans = pts.len() - 1;
    let subs_per_span = 24usize;
    let total_samples = spans * subs_per_span;
    let mut samples = Vec::with_capacity(total_samples + 1);
    let mut cum_len = Vec::with_capacity(total_samples + 1);
    let mut acc = 0.0f32;

    for s in 0..spans {
        let p0 = if s == 0 { pts[0] } else { pts[s - 1] };
        let p1 = pts[s];
        let p2 = pts[s + 1];
        let p3 = if s + 2 < pts.len() {
            pts[s + 2]
        } else {
            pts[s + 1]
        };
        let start_k = if s == 0 { 0 } else { 1 };
        for k in start_k..=subs_per_span {
            let f = k as f32 / subs_per_span as f32;
            let p = interpolate_catmull_rom_vec3(p0, p1, p2, p3, f);
            if let Some(&prev) = samples.last() {
                acc += p.distance(prev);
            }
            samples.push(p);
            cum_len.push(acc);
        }
    }

    let total_len = *cum_len.last().unwrap_or(&0.0);
    if total_len < 1e-5 {
        return PathSample {
            pos: start,
            tangent: Vec3::Z,
            total_length: 0.0,
        };
    }

    let target_dist = u.clamp(0.0, 1.0) * total_len;
    let pos = lookup_path_pos(&samples, &cum_len, target_dist);
    let eps = (total_len * 0.025).clamp(0.01, 0.12);
    let p_back = lookup_path_pos(&samples, &cum_len, (target_dist - eps).max(0.0));
    let p_fwd = lookup_path_pos(&samples, &cum_len, (target_dist + eps).min(total_len));
    let tangent = (p_fwd - p_back).normalize_or_zero();

    PathSample {
        pos,
        tangent: if tangent.length_squared() > 1e-6 {
            tangent
        } else {
            (end - start).normalize_or_zero()
        },
        total_length: total_len,
    }
}

/// Converts a horizontal 3D travel tangent into yaw in degrees (`+Z` = 0 deg, `+X` = 90 deg).
pub fn tangent_to_yaw_deg(tangent: Vec3, fallback_yaw_deg: f32) -> f32 {
    if tangent.x * tangent.x + tangent.z * tangent.z < 1e-6 {
        fallback_yaw_deg
    } else {
        tangent.x.atan2(tangent.z).to_degrees()
    }
}

/// Monotonic piecewise-linear clip retiming map `source_time = f(output_time)` (`gerak/FASE-1`).
///
/// Each knot is `(output_t, source_t)`. Rejects non-finite, negative, duplicate-or-reversing knots
/// with `[CHECK]` so planted foot contacts and temporal landmarks are never silently reversed.
pub fn retime_monotonic_time(
    output_t: f32,
    knots: &[(f32, f32)],
    duration_out: f32,
) -> Result<f32, String> {
    if !output_t.is_finite() || !duration_out.is_finite() || duration_out <= 0.0 {
        return Err(
            "[CHECK] retime_monotonic_time requires finite output_t & duration_out > 0".into(),
        );
    }
    if knots.len() < 2 {
        return Err(
            "[CHECK] retime_monotonic_time requires at least 2 knots (output_t, source_t)".into(),
        );
    }
    for (i, &(ot, st)) in knots.iter().enumerate() {
        if !ot.is_finite() || !st.is_finite() || ot < 0.0 || st < 0.0 {
            return Err(format!(
                "[CHECK] knot[{i}] contains negative or non-finite time"
            ));
        }
        if i > 0 {
            let (prev_o, prev_s) = knots[i - 1];
            if ot <= prev_o {
                return Err(format!(
                    "[CHECK] retime output_t must be strictly increasing at knot[{i}] ({ot} <= {prev_o})"
                ));
            }
            if st < prev_s {
                return Err(format!(
                    "[CHECK] retime source_t must not reverse/decrease at knot[{i}] ({st} < {prev_s})"
                ));
            }
        }
    }
    let t = output_t.clamp(0.0, duration_out);
    if t <= knots[0].0 {
        return Ok(knots[0].1);
    }
    let last = knots[knots.len() - 1];
    if t >= last.0 {
        return Ok(last.1);
    }
    let idx = knots.partition_point(|&(ot, _)| ot <= t).saturating_sub(1);
    let (o0, s0) = knots[idx];
    let (o1, s1) = knots[(idx + 1).min(knots.len() - 1)];
    let u = ((t - o0) / (o1 - o0).max(1e-6)).clamp(0.0, 1.0);
    Ok(s0 + (s1 - s0) * u)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortest_path_slerp_duplicate_keys_and_cross_fps_determinism() {
        let q0 = Quat::from_rotation_y(0.1);
        let q1 = -Quat::from_rotation_y(0.3);
        let mid = slerp_shortest_path(q0, q1, 0.5);
        assert!(mid.angle_between(Quat::from_rotation_y(0.2)) < 1e-4);
        assert_eq!(
            slerp_shortest_path(Quat::from_array([0.0; 4]), Quat::IDENTITY, 0.5),
            Quat::IDENTITY
        );

        let keys = normalize_keyframes(vec![
            ScalarKeyframe {
                t: 0.0,
                value: 0.0,
                ease: None,
                bezier: None,
                ..Default::default()
            },
            ScalarKeyframe {
                t: 1.0,
                value: 5.0,
                ease: None,
                bezier: None,
                ..Default::default()
            },
            ScalarKeyframe {
                t: 1.0,
                value: 10.0,
                ease: Some("in_out_cubic".into()),
                bezier: None,
                ..Default::default()
            },
        ])
        .unwrap();
        assert_eq!(keys.len(), 2);
        assert_eq!(interpolate_keyframes_scalar(&keys, 1.0, 0.0), 10.0);
        assert_eq!(sample_time_clamped(5.0, 0.0), 0.0);

        let v_a = interpolate_keyframes_scalar(&keys, 0.5, 0.0);
        let v_b = interpolate_keyframes_scalar(&keys, 12.0 / 24.0, 0.0);
        let v_c = interpolate_keyframes_scalar(&keys, 30.0 / 60.0, 0.0);
        assert_eq!(v_a, v_b);
        assert_eq!(v_b, v_c);
    }

    #[test]
    fn all_penner_anime_curves_wrapped_angles_and_arc_spline_work() {
        for fam in [
            "quad", "cubic", "quart", "quint", "sine", "back", "circ", "bounce", "elastic",
        ] {
            for mode in ["in", "out", "in_out"] {
                let name = format!("{}_{}", mode, fam);
                assert!(is_supported_ease(&name));
                assert!(eval_ease(Some(&name), None, 0.0).abs() < 1e-3);
                assert!((eval_ease(Some(&name), None, 1.0) - 1.0).abs() < 1e-3);
            }
        }
        for preset in [
            "anime_snap",
            "anime_anticipation",
            "anime_overshoot",
            "anime_hold",
            "snappy_in_out",
            "step",
        ] {
            assert!(is_supported_ease(preset));
        }
        assert!(!is_supported_ease("unknown_curve_xyz"));
        assert_eq!(eval_ease(Some("anime_hold"), None, 0.5), 0.0);
        assert!(eval_ease(Some("anime_overshoot"), None, 0.65) > 1.02);

        // Wrapped angle shortest arc: +170 deg -> -170 deg goes across +-180 (mid = 180 or -180, not 0)
        let wrap_keys = vec![
            ScalarKeyframe {
                t: 0.0,
                value: 170.0,
                ease: Some("linear".into()),
                bezier: None,
                ..Default::default()
            },
            ScalarKeyframe {
                t: 1.0,
                value: -170.0,
                ease: Some("linear".into()),
                bezier: None,
                ..Default::default()
            },
        ];
        let mid_ang = interpolate_keyframes_wrapped_scalar(&wrap_keys, 0.5, 0.0, -180.0, 180.0);
        assert!(
            mid_ang.abs() > 179.0,
            "expected shortest wrap across +-180, got {mid_ang}"
        );

        // Reject NaN/Inf keyframes
        assert!(normalize_keyframes(vec![ScalarKeyframe {
            t: f32::NAN,
            value: 1.0,
            ease: None,
            bezier: None,
            ..Default::default()
        }])
        .is_err());

        // Arc-length spline maintains endpoints & uniform spacing
        let s0 = Vec3::ZERO;
        let e0 = Vec3::new(2.0, 0.0, 0.0);
        let path_mid = sample_arc_length_path(s0, &[[1.0, 0.0, 1.0]], e0, 0.5);
        assert!(path_mid.total_length > 2.2);
        assert!(path_mid.pos.z > 0.5);

        // Monotonic retiming preserves contact landmark and rejects reverse time
        let retime_knots = [(0.0, 0.0), (1.0, 0.5), (2.0, 2.0)];
        assert!((retime_monotonic_time(1.0, &retime_knots, 2.0).unwrap() - 0.5).abs() < 1e-5);
        assert!((retime_monotonic_time(1.5, &retime_knots, 2.0).unwrap() - 1.25).abs() < 1e-5);
        let reverse_err = retime_monotonic_time(0.5, &[(0.0, 1.0), (1.0, 0.5)], 1.0).unwrap_err();
        assert!(reverse_err.contains("[CHECK]"));
    }

    fn lin_keys(pairs: &[(f32, f32)]) -> Vec<ScalarKeyframe> {
        pairs
            .iter()
            .map(|&(t, value)| ScalarKeyframe {
                t,
                value,
                ease: Some("linear".into()),
                bezier: None,
                ..Default::default()
            })
            .collect()
    }

    #[test]
    fn fcurve_extrapolation_modes_match_blender_semantics() {
        let keys = lin_keys(&[(0.0, 0.0), (1.0, 10.0)]);

        // Default spec == legacy behavior everywhere.
        let legacy = FcurveSpec::default();
        for t in [-2.0, -0.5, 0.0, 0.25, 0.5, 1.0, 1.5, 3.0] {
            assert_eq!(
                interpolate_keyframes_scalar_ex(&keys, t, -99.0, &legacy),
                interpolate_keyframes_scalar(&keys, t, -99.0),
                "t={t}"
            );
        }

        let linear = FcurveSpec {
            extrapolate_before: ExtrapolationMode::Linear,
            extrapolate_after: ExtrapolationMode::Linear,
            modifiers: vec![],
            ..Default::default()
        };
        assert!((interpolate_keyframes_scalar_ex(&keys, -0.5, 0.0, &linear) + 5.0).abs() < 1e-4);
        assert!((interpolate_keyframes_scalar_ex(&keys, 1.5, 0.0, &linear) - 15.0).abs() < 1e-4);

        let cycle = FcurveSpec {
            extrapolate_before: ExtrapolationMode::Cycle,
            extrapolate_after: ExtrapolationMode::Cycle,
            modifiers: vec![],
            ..Default::default()
        };
        assert!((interpolate_keyframes_scalar_ex(&keys, 1.5, 0.0, &cycle) - 5.0).abs() < 1e-4);
        assert!((interpolate_keyframes_scalar_ex(&keys, -0.5, 0.0, &cycle) - 5.0).abs() < 1e-4);

        let cycle_off = FcurveSpec {
            extrapolate_before: ExtrapolationMode::CycleWithOffset,
            extrapolate_after: ExtrapolationMode::CycleWithOffset,
            modifiers: vec![],
            ..Default::default()
        };
        assert!((interpolate_keyframes_scalar_ex(&keys, 1.5, 0.0, &cycle_off) - 15.0).abs() < 1e-4);
        assert!((interpolate_keyframes_scalar_ex(&keys, 2.5, 0.0, &cycle_off) - 25.0).abs() < 1e-4);
        assert!((interpolate_keyframes_scalar_ex(&keys, -0.5, 0.0, &cycle_off) + 5.0).abs() < 1e-4);

        let bounce = FcurveSpec {
            extrapolate_before: ExtrapolationMode::Bounce,
            extrapolate_after: ExtrapolationMode::Bounce,
            modifiers: vec![],
            ..Default::default()
        };
        assert!((interpolate_keyframes_scalar_ex(&keys, 1.25, 0.0, &bounce) - 7.5).abs() < 1e-4);
        assert!((interpolate_keyframes_scalar_ex(&keys, 2.5, 0.0, &bounce) - 5.0).abs() < 1e-4);
        assert!((interpolate_keyframes_scalar_ex(&keys, -0.25, 0.0, &bounce) - 2.5).abs() < 1e-4);
    }

    #[test]
    fn fcurve_modifiers_generator_cycles_noise_limits_stepped_smooth_envelope() {
        let keys = lin_keys(&[(0.0, 0.0), (1.0, 10.0)]);

        // Generator (non-additive replaces, additive adds): poly = t + 2.
        let gen = FcurveSpec {
            modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Generator {
                coefficients: [0.0, 0.0, 1.0, 2.0],
                additive: false,
            })],
            ..Default::default()
        };
        assert!((interpolate_keyframes_scalar_ex(&keys, 0.5, 0.0, &gen) - 2.5).abs() < 1e-4);
        let gen_add = FcurveSpec {
            modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Generator {
                coefficients: [0.0, 0.0, 1.0, 2.0],
                additive: true,
            })],
            ..Default::default()
        };
        assert!((interpolate_keyframes_scalar_ex(&keys, 0.5, 0.0, &gen_add) - 7.5).abs() < 1e-4);

        // FnGenerator sine at phase PI/2 -> offset + amplitude.
        let fng = FcurveSpec {
            modifiers: vec![FcurveModifierEntry::new(FcurveModifier::FnGenerator {
                kind: FnGeneratorKind::Sine,
                amplitude: 2.0,
                phase: std::f32::consts::FRAC_PI_2,
                frequency: 0.0,
                offset: 1.0,
                additive: false,
            })],
            ..Default::default()
        };
        assert!((interpolate_keyframes_scalar_ex(&keys, 123.0, 0.0, &fng) - 3.0).abs() < 1e-4);

        // Cycles modifier, finite repeats then hold.
        let cyc_abs = FcurveSpec {
            modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Cycles {
                before: 0,
                after: 1,
                mode: CycleRepeatMode::Absolute,
                before_mode: None,
                after_mode: None,
            })],
            ..Default::default()
        };
        assert!((interpolate_keyframes_scalar_ex(&keys, 1.5, 0.0, &cyc_abs) - 5.0).abs() < 1e-4);
        assert!((interpolate_keyframes_scalar_ex(&keys, 2.5, 0.0, &cyc_abs) - 10.0).abs() < 1e-4);
        let cyc_off = FcurveSpec {
            modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Cycles {
                before: -1,
                after: 1,
                mode: CycleRepeatMode::Offset,
                before_mode: None,
                after_mode: None,
            })],
            ..Default::default()
        };
        assert!((interpolate_keyframes_scalar_ex(&keys, 1.5, 0.0, &cyc_off) - 15.0).abs() < 1e-4);
        assert!((interpolate_keyframes_scalar_ex(&keys, 2.5, 0.0, &cyc_off) - 20.0).abs() < 1e-4);

        // Noise: deterministic and bounded by strength around the base curve.
        let noisy = FcurveSpec {
            modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Noise {
                scale: 3.0,
                strength: 1.0,
                phase: 0.7,
                depth: 4,
                offset: 0.0,
                modification: NoiseBlendMode::Add,
                roughness: 0.5,
                lacunarity: 2.0,
            })],
            ..Default::default()
        };
        for t in [0.13, 0.37, 0.71, 0.99] {
            let a = interpolate_keyframes_scalar_ex(&keys, t, 0.0, &noisy);
            let b = interpolate_keyframes_scalar_ex(&keys, t, 0.0, &noisy);
            assert_eq!(a, b);
            let base = interpolate_keyframes_scalar(&keys, t, 0.0);
            assert!((a - base).abs() <= 1.0 + 1e-6, "t={t} a={a} base={base}");
        }

        // Limits clamp.
        let lim = FcurveSpec {
            modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Limits { min: Some(0.0), max: Some(5.0), time_min: None, time_max: None })],
            ..Default::default()
        };
        assert_eq!(interpolate_keyframes_scalar_ex(&keys, 1.0, 0.0, &lim), 5.0);
        assert!((interpolate_keyframes_scalar_ex(&keys, 0.25, 0.0, &lim) - 2.5).abs() < 1e-4);

        // Stepped quantizes base evaluation time.
        let stepped = FcurveSpec {
            modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Stepped {
                step: 0.5,
                offset: 0.0,
                no_before: false,
                no_after: false,
            })],
            ..Default::default()
        };
        assert!((interpolate_keyframes_scalar_ex(&keys, 0.7, 0.0, &stepped) - 5.0).abs() < 1e-4);
        assert_eq!(interpolate_keyframes_scalar_ex(&keys, 0.49, 0.0, &stepped), 0.0);

        // Envelope multiplies (influence 1): env(0.5)=1.5 over base 5 -> 7.5.
        let env = FcurveSpec {
            modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Envelope {
                points: vec![(0.0, 1.0), (1.0, 2.0)],
                influence: 1.0,
                midval: 0.0,
                ref_min: 0.0,
                ref_max: 1.0,
                points_minmax: vec![],
            })],
            ..Default::default()
        };
        assert!((interpolate_keyframes_scalar_ex(&keys, 0.5, 0.0, &env) - 7.5).abs() < 1e-4);

        // Smooth pulls the middle key toward the neighbor average.
        let tri = lin_keys(&[(0.0, 0.0), (1.0, 10.0), (2.0, 0.0)]);
        let smooth = FcurveSpec {
            modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Smooth { iterations: 1, factor: 1.0, sigma: 0.33, filter_width: 6.0, gaussian: false })],
            ..Default::default()
        };
        assert_eq!(interpolate_keyframes_scalar_ex(&tri, 1.0, 0.0, &smooth), 0.0);
    }

    #[test]
    fn kmot3_correct_bezpart_clamps_handle_time_lengths() {
        // Blender formula: len=2, len1=|0-5|=5 -> fac=0.4; h1=v1-v2=(-5,-10).
        let mut v2 = [5.0f32, 10.0];
        let mut v3 = [2.0f32, 2.0];
        correct_bezpart([0.0, 0.0], &mut v2, &mut v3, [2.0, 2.0]);
        assert!((v2[0] - 2.0).abs() < 1e-6 && (v2[1] - 4.0).abs() < 1e-5, "v2={v2:?}");
        // Handles already inside the span are untouched.
        let mut a = [0.5f32, 3.0];
        let mut b = [1.5f32, 3.0];
        correct_bezpart([0.0, 0.0], &mut a, &mut b, [2.0, 2.0]);
        assert_eq!(a, [0.5, 3.0]);
        assert_eq!(b, [1.5, 3.0]);
    }

    #[test]
    fn kmot3_bezier_2d_handles_and_auto_clamped_extremum() {
        // Free 2D handles above the chord: midpoint value 2.625, not linear 1.5.
        let mut k0 = ScalarKeyframe::new(0.0, 0.0);
        k0.interpolation = Some(InterpMode::Bezier);
        k0.handle_right = Some([1.0, 3.0]);
        let mut k1 = ScalarKeyframe::new(3.0, 3.0);
        k1.handle_left = Some([2.0, 3.0]);
        let keys = vec![k0, k1];
        let mid = interpolate_keyframes_scalar(&keys, 1.5, 0.0);
        assert!((mid - 2.625).abs() < 1e-3, "mid={mid}");

        // Same fixture with looping handles gets corrected (finite, monotonic-ish):
        // handle_right time overshoots the whole span.
        let mut k0 = ScalarKeyframe::new(0.0, 0.0);
        k0.interpolation = Some(InterpMode::Bezier);
        k0.handle_right = Some([30.0, -20.0]);
        let mut k1 = ScalarKeyframe::new(3.0, 3.0);
        k1.handle_left = Some([-30.0, 25.0]);
        let keys = vec![k0, k1];
        for t in [0.0, 0.75, 1.5, 2.25, 3.0] {
            let v = interpolate_keyframes_scalar(&keys, t, 0.0);
            assert!(v.is_finite(), "t={t} v={v}");
        }
        assert_eq!(interpolate_keyframes_scalar(&keys, 0.0, 0.0), 0.0);
        assert_eq!(interpolate_keyframes_scalar(&keys, 3.0, 0.0), 3.0);

        // AutoClamped extremum: middle key handles are locked horizontal (y = peak).
        let mk = |t: f32, v: f32| {
            let mut k = ScalarKeyframe::new(t, v);
            k.handle_type = HandleType::AutoClamped;
            k
        };
        let keys = vec![mk(0.0, 0.0), mk(1.0, 10.0), mk(2.0, 0.0)];
        let resolved = recompute_auto_handles(&keys, false);
        assert!((resolved[1].handle_left.unwrap()[1] - 10.0).abs() < 1e-6);
        assert!((resolved[1].handle_right.unwrap()[1] - 10.0).abs() < 1e-6);
    }

    #[test]
    fn kmot3_interp_modes_back_elastic_constant_vector() {
        // Constant holds the first key's value for the whole segment.
        let mut k0 = ScalarKeyframe::new(0.0, 2.0);
        k0.interpolation = Some(InterpMode::Constant);
        let k1 = ScalarKeyframe::new(2.0, 8.0);
        assert_eq!(interpolate_keyframes_scalar(&[k0.clone(), k1.clone()], 1.99, 0.0), 2.0);

        // Back EaseIn dips below zero; overshoot parameter changes the dip.
        let mut b0 = ScalarKeyframe::new(0.0, 0.0);
        b0.interpolation = Some(InterpMode::Back);
        b0.easing_dir = EasingDir::EaseIn;
        let dip_default = interpolate_keyframes_scalar(&[b0.clone(), ScalarKeyframe::new(1.0, 10.0)], 0.5, 0.0);
        assert!(dip_default < 0.0, "dip={dip_default}");
        b0.back_overshoot = 3.0;
        let dip3 = interpolate_keyframes_scalar(&[b0.clone(), ScalarKeyframe::new(1.0, 10.0)], 0.5, 0.0);
        assert!((dip3 - dip_default).abs() > 0.5, "dip3={dip3} dip={dip_default}");

        // Elastic with explicit period/amplitude differs from the auto preset
        // somewhere in (0,1) and still hits the endpoints exactly.
        let mut e0 = ScalarKeyframe::new(0.0, 0.0);
        e0.interpolation = Some(InterpMode::Elastic);
        e0.easing_dir = EasingDir::EaseOut;
        e0.elastic_period = 0.45;
        e0.elastic_amplitude = 2.0;
        let keys = vec![e0, ScalarKeyframe::new(1.0, 10.0)];
        assert_eq!(interpolate_keyframes_scalar(&keys, 0.0, 0.0), 0.0);
        assert_eq!(interpolate_keyframes_scalar(&keys, 1.0, 0.0), 10.0);
        let legacy = eval_penner_ease(Some("out_elastic"), 0.37);
        let paramd = interpolate_keyframes_scalar(&keys, 0.37, 0.0) / 10.0;
        assert!((paramd - legacy).abs() > 0.02, "param={paramd} legacy={legacy}");

        // Vector handles override stale stored handles (point at neighbours).
        let mut v0 = ScalarKeyframe::new(0.0, 0.0);
        v0.handle_type = HandleType::Vector;
        v0.handle_right = Some([0.1, -99.0]); // must be ignored
        let mut v1 = ScalarKeyframe::new(3.0, 9.0);
        v1.handle_type = HandleType::Vector;
        v1.handle_left = Some([2.9, 99.0]); // must be ignored
        let keys = vec![v0, v1];
        let v = interpolate_keyframes_scalar(&keys, 1.5, 0.0);
        assert!((v - 4.5).abs() < 1e-3, "vector mid={v}");

        // KeyframeType defaults and round-trips through struct update.
        let mut g = ScalarKeyframe::new(0.0, 0.0);
        assert_eq!(g.keyframe_type, KeyframeType::Keyframe);
        g.keyframe_type = KeyframeType::Breakdown;
        assert_eq!(g.keyframe_type, KeyframeType::Breakdown);
    }

    #[test]
    fn kmot4_modifier_common_props_range_influence_and_stack_order() {
        let keys = lin_keys(&[(0.0, 0.0), (1.0, 10.0)]);
        let gen = FcurveModifier::Generator {
            coefficients: [0.0, 0.0, 1.0, 2.0],
            additive: false,
        };

        // influence 0.5 blends halfway between base (5.0) and poly (2.5) at t=0.5.
        let half = FcurveSpec {
            modifiers: vec![FcurveModifierEntry::with_influence(gen.clone(), 0.5)],
            ..Default::default()
        };
        assert!((interpolate_keyframes_scalar_ex(&keys, 0.5, 0.0, &half) - 3.75).abs() < 1e-4);

        // restrict_range: outside [0.25, 0.75] the modifier contributes nothing.
        let ranged = FcurveSpec {
            modifiers: vec![FcurveModifierEntry::with_range(gen.clone(), 0.25, 0.75, 0.0, 0.0)],
            ..Default::default()
        };
        assert!((interpolate_keyframes_scalar_ex(&keys, 0.1, 0.0, &ranged) - 1.0).abs() < 1e-4);
        assert!((interpolate_keyframes_scalar_ex(&keys, 0.5, 0.0, &ranged) - 2.5).abs() < 1e-4);

        // blend_in ramp: at sfra+blend/2 the factor is 0.5 (Blender formula).
        let ramped = FcurveSpec {
            modifiers: vec![FcurveModifierEntry::with_range(gen.clone(), 0.0, 1.0, 0.4, 0.0)],
            ..Default::default()
        };
        // t=0.2: fac=0.5, base=2.0, poly=2.2 -> 2.1
        assert!((interpolate_keyframes_scalar_ex(&keys, 0.2, 0.0, &ramped) - 2.1).abs() < 1e-4);

        // disabled modifier is inert.
        let mut disabled = FcurveModifierEntry::new(gen.clone());
        disabled.enabled = false;
        let off = FcurveSpec {
            modifiers: vec![disabled],
            ..Default::default()
        };
        assert!((interpolate_keyframes_scalar_ex(&keys, 0.5, 0.0, &off) - 5.0).abs() < 1e-4);

        // Stack order: Limits after Generator clamps the replaced value;
        // reversed order lets the Generator overwrite the clamp (order matters).
        let lim = FcurveModifier::Limits {
            min: Some(0.0),
            max: Some(2.0),
            time_min: None,
            time_max: None,
        };
        let gen_then_lim = FcurveSpec {
            modifiers: vec![
                FcurveModifierEntry::new(gen.clone()),
                FcurveModifierEntry::new(lim.clone()),
            ],
            ..Default::default()
        };
        assert!((interpolate_keyframes_scalar_ex(&keys, 1.0, 0.0, &gen_then_lim) - 2.0).abs() < 1e-4);
        let lim_then_gen = FcurveSpec {
            modifiers: vec![
                FcurveModifierEntry::new(lim),
                FcurveModifierEntry::new(gen),
            ],
            ..Default::default()
        };
        assert!((interpolate_keyframes_scalar_ex(&keys, 1.0, 0.0, &lim_then_gen) - 3.0).abs() < 1e-4);
    }

    #[test]
    fn kmot4_fn_additive_noise_modes_envelope_blender_gaussian_and_samples() {
        let keys = lin_keys(&[(0.0, 0.0), (1.0, 10.0)]);

        // FnGenerator additive adds offset+amp*sin(...) to the base curve.
        let fng_add = FcurveSpec {
            modifiers: vec![FcurveModifierEntry::new(FcurveModifier::FnGenerator {
                kind: FnGeneratorKind::Sine,
                amplitude: 2.0,
                phase: std::f32::consts::FRAC_PI_2,
                frequency: 0.0,
                offset: 1.0,
                additive: true,
            })],
            ..Default::default()
        };
        assert!((interpolate_keyframes_scalar_ex(&keys, 0.5, 0.0, &fng_add) - 8.0).abs() < 1e-4);

        // Noise Subtract mirrors Add around the base curve for same params.
        let mk_noise = |mode: NoiseBlendMode| FcurveSpec {
            modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Noise {
                scale: 3.0,
                strength: 2.0,
                phase: 0.7,
                depth: 4,
                offset: 0.0,
                modification: mode,
                roughness: 0.5,
                lacunarity: 2.0,
            })],
            ..Default::default()
        };
        for t in [0.21, 0.5, 0.83] {
            let base = interpolate_keyframes_scalar(&keys, t, 0.0);
            let add = interpolate_keyframes_scalar_ex(&keys, t, 0.0, &mk_noise(NoiseBlendMode::Add));
            let sub = interpolate_keyframes_scalar_ex(&keys, t, 0.0, &mk_noise(NoiseBlendMode::Subtract));
            assert!(((add - base) + (sub - base)).abs() < 1e-5, "t={t} add={add} sub={sub} base={base}");
            let mul = interpolate_keyframes_scalar_ex(&keys, t, 0.0, &mk_noise(NoiseBlendMode::Multiply));
            assert!(mul.is_finite());
        }

        // Blender Envelope: midval=0 ref [0,10]; at t=0.5 points give min=1 max=3;
        // base=5 -> fac=0.5 -> 1 + 0.5*(3-1) = 2.0.
        let env = FcurveSpec {
            modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Envelope {
                points: vec![],
                influence: 1.0,
                midval: 0.0,
                ref_min: 0.0,
                ref_max: 10.0,
                points_minmax: vec![(0.0, 0.0, 2.0), (1.0, 2.0, 4.0)],
            })],
            ..Default::default()
        };
        assert!((interpolate_keyframes_scalar_ex(&keys, 0.5, 0.0, &env) - 2.0).abs() < 1e-4);

        // Gaussian Smooth flattens a spike toward neighbours (legacy Smooth differs).
        let spike = lin_keys(&[(0.0, 0.0), (1.0, 10.0), (2.0, 0.0), (3.0, 0.0), (4.0, 0.0)]);
        let gauss = FcurveSpec {
            modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Smooth {
                iterations: 0,
                factor: 0.0,
                sigma: 0.33,
                filter_width: 2.0,
                gaussian: true,
            })],
            ..Default::default()
        };
        let smoothed = interpolate_keyframes_scalar_ex(&spike, 1.0, 0.0, &gauss);
        assert!(smoothed > 2.0 && smoothed < 8.0, "gaussian smoothed spike={smoothed}");

        // FPoint samples are the base curve (piecewise linear), keys ignored.
        let sampled = FcurveSpec {
            samples: vec![[0.0, 0.0], [1.0, 4.0], [2.0, 4.0]],
            ..Default::default()
        };
        assert!((interpolate_keyframes_scalar_ex(&keys, 0.5, 0.0, &sampled) - 2.0).abs() < 1e-4);
        assert!((interpolate_keyframes_scalar_ex(&keys, 1.5, 0.0, &sampled) - 4.0).abs() < 1e-4);

        // Legacy JSON (bare kind objects, no common fields) still deserializes.
        let legacy_json = r#"{"extrapolateBefore":"constant","extrapolateAfter":"constant","modifiers":[{"type":"generator","coefficients":[0,0,1,2],"additive":false}]}"#;
        let spec: FcurveSpec = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(spec.modifiers.len(), 1);
        assert!(spec.modifiers[0].enabled);
        assert_eq!(spec.modifiers[0].influence, 1.0);
        assert!((interpolate_keyframes_scalar_ex(&keys, 0.5, 0.0, &spec) - 2.5).abs() < 1e-4);
    }

    #[test]
    fn mot04_mot05_fmodifiers_and_asymmetric_split_handles() {
        assert!((fn_generator_eval(FnGeneratorKind::Tan, 0.0) - 0.0).abs() < 1e-5);
        assert!((fn_generator_eval(FnGeneratorKind::Sqrt, 9.0) - 3.0).abs() < 1e-5);
        assert!((fn_generator_eval(FnGeneratorKind::Ln, std::f32::consts::E) - 1.0).abs() < 1e-5);
        assert!((fn_generator_eval(FnGeneratorKind::Sinc, 0.0) - 1.0).abs() < 1e-5);

        let keys = vec![
            ScalarKeyframe { t: 0.0, value: 0.0, ..Default::default() },
            ScalarKeyframe { t: 1.0, value: 10.0, ..Default::default() },
        ];
        let mirror = FcurveSpec {
            modifiers: vec![FcurveModifierEntry::new(FcurveModifier::Cycles {
                before: 0,
                after: -1,
                mode: CycleRepeatMode::Absolute,
                before_mode: Some(CycleRepeatMode::Absolute),
                after_mode: Some(CycleRepeatMode::Mirror),
            })],
            ..Default::default()
        };
        assert!((interpolate_keyframes_scalar_ex(&keys, 1.25, 0.0, &mirror) - 7.5).abs() < 1e-4);

        let asym = vec![
            ScalarKeyframe {
                t: 0.0,
                value: 0.0,
                handle_left_type: Some(HandleType::Free),
                handle_right_type: Some(HandleType::Vector),
                ..Default::default()
            },
            ScalarKeyframe {
                t: 1.0,
                value: 4.0,
                handle_left_type: Some(HandleType::AutoClamped),
                handle_right_type: Some(HandleType::Free),
                ..Default::default()
            },
            ScalarKeyframe { t: 2.0, value: 2.0, ..Default::default() },
        ];
        let v = interpolate_keyframes_scalar_ex(&asym, 0.5, 0.0, &FcurveSpec::default());
        assert!(v.is_finite() && v > 0.0 && v < 4.0);
    }
}
