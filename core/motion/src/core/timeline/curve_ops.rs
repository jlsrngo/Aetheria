//! Graph Editor curve utilities (kernel K-MOT5): Euler discontinuity filter,
//! curve simplify/clean, bake keys ↔ dense samples, handle ops, and
//! sound-to-F-Curve conversion. All pure/deterministic; invalid bake inputs
//! are `[CHECK]` errors rather than silent fallbacks.

use crate::core::interpolation::{
    interpolate_keyframes_scalar_ex, FcurveSpec, HandleType, InterpMode, ScalarKeyframe,
};
use serde::{Deserialize, Serialize};

/// Unwraps `±period` discontinuities per Euler axis (Blender
/// `euler_discontinuity_filter` core behaviour): each axis is made continuous by
/// walking wrapped shortest deltas, so a rotation spinning through multiple
/// full turns no longer spikes by one period at the wrap point.
/// `period` is `TAU` for radians or `360.0` for degrees.
pub fn euler_discontinuity_filter(samples: &[[f32; 3]], period: f32) -> Vec<[f32; 3]> {
    euler_discontinuity_filter_report(samples, period).0
}

/// Same as [`euler_discontinuity_filter`], also returning how many per-axis
/// wrap corrections were applied.
pub fn euler_discontinuity_filter_report(samples: &[[f32; 3]], period: f32) -> (Vec<[f32; 3]>, usize) {
    if samples.is_empty() || !period.is_finite() || period <= 0.0 {
        return (samples.to_vec(), 0);
    }
    let half = period * 0.5;
    let mut out = Vec::with_capacity(samples.len());
    let mut corrections = 0usize;
    let mut prev_raw = samples[0];
    let mut acc = samples[0];
    out.push(acc);
    for cur in &samples[1..] {
        for axis in 0..3 {
            let mut diff = cur[axis] - prev_raw[axis];
            // Wrap the raw delta into [-period/2, period/2].
            let turns = (diff / period).floor();
            if turns != 0.0 {
                diff -= turns * period;
                if diff > half {
                    diff -= period;
                }
                corrections += 1;
            }
            if diff > half {
                diff -= period;
                corrections += 1;
            } else if diff < -half {
                diff += period;
                corrections += 1;
            }
            acc[axis] += diff;
        }
        prev_raw = *cur;
        out.push(acc);
    }
    (out, corrections)
}

/// Bakes a curve to dense `(time, value)` samples at fixed `dt` over `[t0, t1]`
/// (Blender Keys → Samples / `fcurve_eval_samples` cache fill). The final
/// sample lands exactly on `t1`.
pub fn bake_fcurve_to_samples(
    keys: &[ScalarKeyframe],
    spec: &FcurveSpec,
    t0: f32,
    t1: f32,
    dt: f32,
) -> Result<Vec<[f32; 2]>, String> {
    if !dt.is_finite() || dt <= 0.0 {
        return Err("[CHECK] bake_fcurve_to_samples dt must be finite and > 0".into());
    }
    if !t0.is_finite() || !t1.is_finite() || t1 < t0 {
        return Err("[CHECK] bake_fcurve_to_samples requires finite t0 <= t1".into());
    }
    if keys.is_empty() && spec.samples.is_empty() {
        return Err("[CHECK] bake_fcurve_to_samples requires keys or samples".into());
    }
    let steps = ((t1 - t0) / dt).ceil() as u64;
    if steps > 1_000_000 {
        return Err("[CHECK] bake_fcurve_to_samples exceeds 1e6 samples".into());
    }
    let mut out = Vec::with_capacity(steps as usize + 1);
    for i in 0..steps {
        let t = t0 + i as f32 * dt;
        out.push([t, interpolate_keyframes_scalar_ex(keys, t, 0.0, spec)]);
    }
    out.push([t1, interpolate_keyframes_scalar_ex(keys, t1, 0.0, spec)]);
    Ok(out)
}

/// Alias matching the Blender "Keys to Samples" naming.
pub fn keys_to_samples(
    keys: &[ScalarKeyframe],
    spec: &FcurveSpec,
    t0: f32,
    t1: f32,
    dt: f32,
) -> Result<Vec<[f32; 2]>, String> {
    bake_fcurve_to_samples(keys, spec, t0, t1, dt)
}

/// Wraps dense samples as an `FPoint` spec (Samples → curve conversion).
pub fn samples_to_fcurve_spec(samples: &[[f32; 2]]) -> FcurveSpec {
    FcurveSpec {
        samples: samples.to_vec(),
        ..Default::default()
    }
}

fn perpendicular_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len = (dx * dx + dy * dy).sqrt();
    if len <= 1e-12 {
        let ex = p[0] - a[0];
        let ey = p[1] - a[1];
        (ex * ex + ey * ey).sqrt()
    } else {
        ((p[1] - a[1]) * dx - (p[0] - a[0]) * dy).abs() / len
    }
}

fn rdp_keep(samples: &[[f32; 2]], tolerance: f32) -> Vec<bool> {
    let n = samples.len();
    let mut keep = vec![false; n];
    if n == 0 {
        return keep;
    }
    keep[0] = true;
    keep[n - 1] = true;
    let tol = if tolerance.is_finite() {
        tolerance.max(0.0)
    } else {
        0.0
    };
    fn recur(samples: &[[f32; 2]], lo: usize, hi: usize, tol: f32, keep: &mut [bool]) {
        if hi <= lo + 1 {
            return;
        }
        let (a, b) = (samples[lo], samples[hi]);
        let mut max_dist = -1.0f32;
        let mut max_idx = lo;
        for i in (lo + 1)..hi {
            let d = perpendicular_distance(samples[i], a, b);
            if d > max_dist {
                max_dist = d;
                max_idx = i;
            }
        }
        if max_dist > tol {
            keep[max_idx] = true;
            recur(samples, lo, max_idx, tol, keep);
            recur(samples, max_idx, hi, tol, keep);
        }
    }
    recur(samples, 0, n - 1, tol, &mut keep);
    keep
}

/// Simplifies dense samples (mocap/physics bake) to a minimal linear keyframe
/// set within `tolerance` (Ramer–Douglas–Peucker, Blender Simplify F-Curve).
/// Endpoints are always kept.
pub fn simplify_fcurve(samples: &[[f32; 2]], tolerance: f32) -> Vec<ScalarKeyframe> {
    if samples.is_empty() {
        return Vec::new();
    }
    let keep = rdp_keep(samples, tolerance);
    samples
        .iter()
        .zip(keep.iter())
        .filter(|(_, &k)| k)
        .map(|(s, _)| {
            let mut key = ScalarKeyframe::new(s[0], s[1]);
            key.interpolation = Some(InterpMode::Linear);
            key
        })
        .collect()
}

/// Samples → Keys conversion (Blender `fcurve_samples_to_keys` equivalent):
/// simplify dense samples to keyframes within `tolerance`.
pub fn samples_to_keys(samples: &[[f32; 2]], tolerance: f32) -> Vec<ScalarKeyframe> {
    simplify_fcurve(samples, tolerance)
}

/// Removes interior keyframes lying within `epsilon` (perpendicular distance)
/// of the chord between their neighbours (Blender Clean F-Curve).
pub fn clean_keyframes(keys: &[ScalarKeyframe], epsilon: f32) -> Vec<ScalarKeyframe> {
    if keys.len() < 3 {
        return keys.to_vec();
    }
    let eps = if epsilon.is_finite() { epsilon.max(0.0) } else { 0.0 };
    let mut out: Vec<ScalarKeyframe> = Vec::with_capacity(keys.len());
    for (i, key) in keys.iter().enumerate() {
        if i == 0 || i + 1 == keys.len() {
            out.push(key.clone());
            continue;
        }
        let prev = out.last().expect("prev kept");
        let next = &keys[i + 1];
        let d = perpendicular_distance(key.point(), prev.point(), next.point());
        if d > eps {
            out.push(key.clone());
        }
    }
    out
}

/// Smooths key values toward neighbour averages (legacy Smooth modifier core,
/// also the Blender `smooth_keys` graph op).
pub fn smooth_keys(keys: &[ScalarKeyframe], iterations: usize, factor: f32) -> Vec<ScalarKeyframe> {
    crate::core::interpolation::smooth_key_values_pub(keys, iterations, factor)
}

/// Equalizes left/right 2D handle lengths at every key that has both handles
/// (Blender Equalize Handles): direction of each handle is preserved, both
/// lengths become their average.
pub fn equalize_handles(keys: &[ScalarKeyframe]) -> Vec<ScalarKeyframe> {
    let mut out = keys.to_vec();
    for key in &mut out {
        if let (Some(hl), Some(hr)) = (key.handle_left, key.handle_right) {
            let p = key.point();
            let dl = ((hl[0] - p[0]).powi(2) + (hl[1] - p[1]).powi(2)).sqrt();
            let dr = ((hr[0] - p[0]).powi(2) + (hr[1] - p[1]).powi(2)).sqrt();
            let avg = 0.5 * (dl + dr);
            if dl > 1e-9 {
                let s = avg / dl;
                key.handle_left = Some([p[0] + (hl[0] - p[0]) * s, p[1] + (hl[1] - p[1]) * s]);
            }
            if dr > 1e-9 {
                let s = avg / dr;
                key.handle_right = Some([p[0] + (hr[0] - p[0]) * s, p[1] + (hr[1] - p[1]) * s]);
            }
        }
    }
    out
}

/// Mirrors keys in time and/or value about the span midpoint (Blender Mirror
/// Keys). Handles swap sides accordingly; order is re-sorted when time mirrors.
pub fn mirror_keys(
    keys: &[ScalarKeyframe],
    mirror_time: bool,
    mirror_value: bool,
) -> Vec<ScalarKeyframe> {
    if keys.is_empty() {
        return Vec::new();
    }
    let t_mid = 0.5 * (keys.first().unwrap().t + keys.last().unwrap().t);
    let v_mid = 0.5 * (keys.first().unwrap().value + keys.last().unwrap().value);
    let mut out: Vec<ScalarKeyframe> = keys
        .iter()
        .map(|k| {
            let mut nk = k.clone();
            if mirror_time {
                nk.t = 2.0 * t_mid - k.t;
                if let Some(hl) = k.handle_left {
                    nk.handle_right = Some([2.0 * t_mid - hl[0], hl[1]]);
                }
                if let Some(hr) = k.handle_right {
                    nk.handle_left = Some([2.0 * t_mid - hr[0], hr[1]]);
                }
                nk.handle_type = if nk.handle_type == HandleType::Free {
                    HandleType::Free
                } else {
                    nk.handle_type
                };
            }
            if mirror_value {
                nk.value = 2.0 * v_mid - k.value;
                if let Some(hl) = nk.handle_left {
                    nk.handle_left = Some([hl[0], 2.0 * v_mid - hl[1]]);
                }
                if let Some(hr) = nk.handle_right {
                    nk.handle_right = Some([hr[0], 2.0 * v_mid - hr[1]]);
                }
            }
            nk
        })
        .collect();
    if mirror_time {
        out.sort_by(|a, b| a.t.total_cmp(&b.t));
    }
    out
}

/// Builds a lip-sync / beat F-Curve from an audio RMS envelope
/// (`(time_s, rms)` samples, e.g. from `core/audio` analysis): RDP-simplified
/// so an LLM-sized key set tracks the envelope within `tolerance`.
pub fn sound_to_fcurve(rms_samples: &[(f32, f32)], tolerance: f32) -> Vec<ScalarKeyframe> {
    let mut pts: Vec<[f32; 2]> = rms_samples
        .iter()
        .filter(|(t, r)| t.is_finite() && r.is_finite())
        .map(|(t, r)| [*t, *r])
        .collect();
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]));
    pts.dedup_by(|a, b| (a[0] - b[0]).abs() <= 1e-6);
    simplify_fcurve(&pts, tolerance)
}

/// Configuration mirroring Blender `GRAPH_OT_sound_to_samples` (`BKE_sound_read_file_buffer` +
/// Audaspace `Lowpass`/`Highpass`/`Envelope`/`Threshold` pipeline).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundToSamplesConfig {
    pub low_hz: f32,
    pub high_hz: f32,
    pub attack_s: f32,
    pub release_s: f32,
    pub threshold: f32,
    pub use_accumulate: bool,
    pub use_additive: bool,
    pub use_square: bool,
    pub sthreshold: f32,
}

impl Default for SoundToSamplesConfig {
    fn default() -> Self {
        Self {
            low_hz: 0.0,
            high_hz: 100_000.0,
            attack_s: 0.005,
            release_s: 0.2,
            threshold: 0.0,
            use_accumulate: false,
            use_additive: false,
            use_square: false,
            sthreshold: 0.1,
        }
    }
}

fn apply_butterworth_biquad(samples: &mut [f64], sr: f64, cutoff_hz: f64, highpass: bool, q: f64) {
    let omega = std::f64::consts::TAU * cutoff_hz / sr;
    let sn = omega.sin();
    let cs = omega.cos();
    let alpha = sn / (2.0 * q);
    let a0 = 1.0 + alpha;
    let (b0, b1, b2) = if highpass {
        ((1.0 + cs) * 0.5 / a0, -(1.0 + cs) / a0, (1.0 + cs) * 0.5 / a0)
    } else {
        ((1.0 - cs) * 0.5 / a0, (1.0 - cs) / a0, (1.0 - cs) * 0.5 / a0)
    };
    let a1 = (-2.0 * cs) / a0;
    let a2 = (1.0 - alpha) / a0;
    let (mut x1, mut x2, mut y1, mut y2) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for s in samples.iter_mut() {
        let x0 = *s;
        let y0 = b0 * x0 + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
        x2 = x1;
        x1 = x0;
        y2 = y1;
        y1 = y0;
        *s = y0;
    }
}

/// Runs Blender's `GRAPH_OT_sound_to_samples` DSP chain on mono audio samples:
/// bandpass (Butterworth lowpass `high_hz` + highpass `low_hz`), Audaspace
/// exponential `Envelope` (`pow(0.1, 1/(sr*t))` with `threshold`), linear
/// resample to `fps`, optional `use_square` gate (`sthreshold`), and optional
/// `use_accumulate` / `use_additive`. Returns `(time_s, value)` pairs.
pub fn bake_sound_to_samples(
    samples: &[f32],
    sample_rate: u32,
    fps: f32,
    config: &SoundToSamplesConfig,
) -> Result<Vec<(f32, f32)>, String> {
    if sample_rate == 0 {
        return Err("[CHECK] sound bake sample_rate must be > 0".into());
    }
    if !fps.is_finite() || fps <= 0.0 {
        return Err(format!("[CHECK] sound bake fps must be finite and > 0 (got {fps})"));
    }
    if samples.is_empty() {
        return Ok(Vec::new());
    }
    let sr = sample_rate as f64;
    let nyquist = sr * 0.5;
    let mut work: Vec<f64> = samples
        .iter()
        .map(|&s| if s.is_finite() { s as f64 } else { 0.0 })
        .collect();

    if config.high_hz.is_finite() && (config.high_hz as f64) > 0.0 && (config.high_hz as f64) < nyquist {
        // 4th-order Butterworth cascade (two 2nd-order sections) for crisp out-of-band rejection.
        apply_butterworth_biquad(&mut work, sr, config.high_hz as f64, false, 0.541196100146197);
        apply_butterworth_biquad(&mut work, sr, config.high_hz as f64, false, 1.3065629648763766);
    }
    if config.low_hz.is_finite() && (config.low_hz as f64) > 0.0 && (config.low_hz as f64) < nyquist {
        apply_butterworth_biquad(&mut work, sr, config.low_hz as f64, true, 0.541196100146197);
        apply_butterworth_biquad(&mut work, sr, config.low_hz as f64, true, 1.3065629648763766);
    }

    // Audaspace EnvelopeReader: out = coeff * (out - inp) + inp, coeff = 0.1^(1/(sr*t)).
    let att_coeff = if config.attack_s.is_finite() && config.attack_s > 0.0 {
        0.1_f64.powf(1.0 / (sr * config.attack_s as f64))
    } else {
        0.0
    };
    let rel_coeff = if config.release_s.is_finite() && config.release_s > 0.0 {
        0.1_f64.powf(1.0 / (sr * config.release_s as f64))
    } else {
        0.0
    };
    let thresh = config.threshold.max(0.0) as f64;
    let mut env = 0.0f64;
    for s in work.iter_mut() {
        let a = s.abs();
        let inp = if a < thresh { 0.0 } else { a };
        let coeff = if inp > env { att_coeff } else { rel_coeff };
        env = coeff * (env - inp) + inp;
        *s = env;
    }

    let n_frames = ((work.len() as f64 * fps as f64) / sr).ceil().max(1.0) as usize;
    let step = sr / fps as f64;
    let max_idx = work.len() - 1;
    let mut out = Vec::with_capacity(n_frames);
    let mut prev = 0.0f64;
    let mut acc = 0.0f64;
    for f in 0..n_frames {
        let pos = f as f64 * step;
        let x0 = (pos.floor() as usize).min(max_idx);
        let x1 = (x0 + 1).min(max_idx);
        let frac = pos - x0 as f64;
        let mut v = work[x0] * (1.0 - frac) + work[x1] * frac;
        if config.use_square {
            v = if v >= config.sthreshold as f64 { 1.0 } else { 0.0 };
        }
        if config.use_accumulate {
            acc += (v - prev).max(0.0);
            prev = v;
            v = acc;
        } else if config.use_additive {
            acc += v;
            v = acc;
        }
        out.push((f as f32 / fps, v as f32));
    }
    Ok(out)
}

/// Runs [`bake_sound_to_samples`] then RDP-simplifies into an F-Curve key set.
pub fn bake_sound_to_fcurve(
    samples: &[f32],
    sample_rate: u32,
    fps: f32,
    config: &SoundToSamplesConfig,
    tolerance: f32,
) -> Result<Vec<ScalarKeyframe>, String> {
    let env = bake_sound_to_samples(samples, sample_rate, fps, config)?;
    Ok(sound_to_fcurve(&env, tolerance))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::interpolation::{interpolate_keyframes_scalar, InterpMode};

    fn lin(t: f32, v: f32) -> ScalarKeyframe {
        let mut k = ScalarKeyframe::new(t, v);
        k.interpolation = Some(InterpMode::Linear);
        k
    }

    #[test]
    fn kmot5_euler_filter_removes_full_turn_spikes() {
        // True rotation 0..720deg in 45deg steps, stored wrapped to [-180,180].
        let wrapped: Vec<[f32; 3]> = (0..=16)
            .map(|i| {
                let deg = i as f32 * 45.0;
                let mut w = deg % 360.0;
                if w > 180.0 {
                    w -= 360.0;
                }
                [w, 0.0, 10.0]
            })
            .collect();
        let (out, corrections) = euler_discontinuity_filter_report(&wrapped, 360.0);
        assert!(corrections >= 2, "corrections={corrections}");
        assert!((out[16][0] - 720.0).abs() < 1e-3, "final={}", out[16][0]);
        for w in out.windows(2) {
            assert!((w[1][0] - w[0][0] - 45.0).abs() < 1e-3);
        }
        // Radians path: wrapping at ±pi also unwraps.
        let rad: Vec<[f32; 3]> = vec![
            [3.0, 0.0, 0.0],
            [-3.0, 0.0, 0.0],
        ];
        let out = euler_discontinuity_filter(&rad, std::f32::consts::TAU);
        assert!(out[1][0] > 3.0, "rad unwrap={}", out[1][0]);
    }

    #[test]
    fn kmot5_simplify_bake_clean_sound_mirror_equalize() {
        // 300-sample sine: simplify to <= 25 keys within tolerance.
        let samples: Vec<[f32; 2]> = (0..=300)
            .map(|i| {
                let t = i as f32 / 300.0 * 10.0;
                [t, 10.0 * (t * 0.9).sin()]
            })
            .collect();
        let keys = simplify_fcurve(&samples, 0.08);
        assert!(keys.len() <= 25, "keys={}", keys.len());
        let mut max_err = 0.0f32;
        for s in &samples {
            let v = interpolate_keyframes_scalar(&keys, s[0], 0.0);
            max_err = max_err.max((v - s[1]).abs());
        }
        assert!(max_err < 0.6, "max_err={max_err}");

        // Bake round-trip: baked values equal direct evaluation; Samples spec
        // evaluates identically to its source keys on the bake grid.
        let curve = vec![lin(0.0, 0.0), lin(1.0, 10.0), lin(3.0, -5.0)];
        let spec = FcurveSpec::default();
        let baked = bake_fcurve_to_samples(&curve, &spec, 0.0, 3.0, 0.1).unwrap();
        assert_eq!(baked.len(), 31);
        assert!((baked[30][1] - (-5.0)).abs() < 1e-4);
        let sspec = samples_to_fcurve_spec(&baked);
        for s in baked.iter().step_by(3) {
            let a = interpolate_keyframes_scalar_ex(&curve, s[0], 0.0, &spec);
            let b = interpolate_keyframes_scalar_ex(&curve, s[0], 0.0, &sspec);
            assert!((a - b).abs() < 1e-4, "t={} a={a} b={b}", s[0]);
        }
        assert!(bake_fcurve_to_samples(&curve, &spec, 0.0, 1.0, 0.0).is_err());

        // Clean removes a collinear interior key but keeps the spike.
        let collinear = vec![lin(0.0, 0.0), lin(1.0, 1.0), lin(2.0, 2.0), lin(3.0, 9.0), lin(4.0, 4.0)];
        let cleaned = clean_keyframes(&collinear, 1e-4);
        assert_eq!(cleaned.len(), 4, "cleaned={:?}", cleaned.iter().map(|k| k.t).collect::<Vec<_>>());

        // Sound envelope: pulse peaks survive simplification, count drops.
        let mut rms: Vec<(f32, f32)> = Vec::new();
        for i in 0..200 {
            let t = i as f32 * 0.05;
            let v = if (t - 3.0).abs() < 0.15 || (t - 7.0).abs() < 0.15 {
                0.9
            } else {
                0.05 * (t * 3.0).sin().abs()
            };
            rms.push((t, v));
        }
        rms.push((10.0, 0.9));
        let skeys = sound_to_fcurve(&rms, 0.05);
        assert!(skeys.len() < rms.len() / 2, "sound keys={}", skeys.len());
        let peak = skeys.iter().map(|k| k.value).fold(0.0f32, f32::max);
        assert!(peak >= 0.85, "peak={peak}");

        // Mirror time reverses the shape; mirror value inverts around mid.
        let asym = vec![lin(0.0, 0.0), lin(1.0, 2.0), lin(4.0, 4.0)];
        let mirrored = mirror_keys(&asym, true, false);
        assert_eq!(mirrored[0].t, 0.0);
        assert!((mirrored[0].value - 4.0).abs() < 1e-6);
        assert!((mirrored[2].value - 0.0).abs() < 1e-6);
        let vinv = mirror_keys(&asym, false, true);
        assert!((vinv[0].value - 4.0).abs() < 1e-6 && (vinv[2].value - 0.0).abs() < 1e-6);

        // Equalize: handles of unequal length become equal-length.
        let mut h0 = lin(0.0, 0.0);
        h0.handle_left = Some([-2.0, 0.0]);
        h0.handle_right = Some([0.5, 0.0]);
        let eq = equalize_handles(&[h0]);
        let (hl, hr) = (eq[0].handle_left.unwrap(), eq[0].handle_right.unwrap());
        let dl = (hl[0] - 0.0).abs();
        let dr = (hr[0] - 0.0).abs();
        assert!((dl - dr).abs() < 1e-6 && (dl - 1.25).abs() < 1e-6, "dl={dl} dr={dr}");

        // smooth_keys pulls the spike toward neighbours.
        let spike = vec![lin(0.0, 0.0), lin(1.0, 10.0), lin(2.0, 0.0)];
        let sm = smooth_keys(&spike, 1, 1.0);
        assert_eq!(sm[1].value, 0.0);
    }

    #[test]
    fn kmot5_bake_sound_to_samples_matches_blender_envelope_and_bandpass() {
        let sr = 48_000u32;
        let fps = 25.0f32;
        let n = (1.2 * sr as f32) as usize;
        let t_440_start = (0.4 * sr as f32) as usize;
        let t_440_end = (0.8 * sr as f32) as usize;
        let mut samples = Vec::with_capacity(n);
        for i in 0..n {
            let t = i as f32 / sr as f32;
            let mut v = 0.0f32;
            if i < t_440_end {
                v += 0.5 * (std::f32::consts::TAU * 4000.0 * t).sin();
            }
            if i >= t_440_start && i < t_440_end {
                v += 0.5 * (std::f32::consts::TAU * 440.0 * t).sin();
            }
            samples.push(v);
        }
        let cfg = SoundToSamplesConfig {
            low_hz: 200.0,
            high_hz: 1000.0,
            attack_s: 0.005,
            release_s: 0.2,
            threshold: 0.05,
            ..Default::default()
        };
        let baked = bake_sound_to_samples(&samples, sr, fps, &cfg).unwrap();
        assert_eq!(baked.len(), 30);
        // Frames 0..10 (only 4 kHz) are rejected below threshold.
        for f in 0..10 {
            assert!(baked[f].1 < 0.02, "frame {f} should reject 4kHz, got {}", baked[f].1);
        }
        // Frames 12..20 (440 Hz active) sit high.
        for f in 12..20 {
            assert!(baked[f].1 > 0.45, "frame {f} should track 440Hz, got {}", baked[f].1);
        }
        // Release decay per frame @ 25 fps with release=0.2s matches 0.1^(0.04/0.2) = 0.63095.
        let expected_ratio = 0.1_f32.powf(1.0 / (fps * 0.2));
        for f in 21..26 {
            let ratio = baked[f].1 / baked[f - 1].1;
            assert!(
                (ratio - expected_ratio).abs() < 0.02,
                "release ratio frame {f}: {ratio} vs {expected_ratio}"
            );
        }
        let keys = bake_sound_to_fcurve(&samples, sr, fps, &cfg, 0.01).unwrap();
        assert!(!keys.is_empty());
    }
}
