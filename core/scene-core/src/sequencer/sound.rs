//! Sound strip DSP modifiers (`scene_core::sequencer::sound`, K-CMP11.2).
//!
//! Pure-Rust f32 sample processing for the four audio strip modifiers:
//! RBJ peaking-EQ bands, an envelope-follower dynamics compressor,
//! a feedback echo, and playback-rate pitch resampling (linear
//! interpolation; duration changes with pitch). Pitch-corrected
//! time-stretching (WSOLA, K-CMP13.2) lives below as
//! `pitch_correct_time_stretch`. Video modifiers pass through
//! unchanged here (mirroring how audio modifiers pass through the
//! image path in `strips::apply_strip_modifier`).

use super::strips::{EqBand, StripModifier};

struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Biquad {
    fn peaking(frequency_hz: f32, gain_db: f32, q: f32, sample_rate: u32) -> Result<Self, String> {
        if sample_rate == 0 {
            return Err("[CHECK] EQ sample rate must be > 0".into());
        }
        let fs = sample_rate as f32;
        if !frequency_hz.is_finite() || frequency_hz <= 0.0 || frequency_hz >= fs * 0.5 {
            return Err(format!(
                "[CHECK] EQ frequency {frequency_hz} outside (0, {})",
                fs * 0.5
            ));
        }
        if !gain_db.is_finite() || !q.is_finite() || q <= 0.0 {
            return Err("[CHECK] EQ gain/q must be finite with q > 0".into());
        }
        let a = 10f32.powf(gain_db / 40.0);
        let w0 = 2.0 * std::f32::consts::PI * frequency_hz / fs;
        let alpha = w0.sin() / (2.0 * q);
        let cos_w0 = w0.cos();
        let a0 = 1.0 + alpha / a;
        Ok(Self {
            b0: (1.0 + alpha * a) / a0,
            b1: (-2.0 * cos_w0) / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: (-2.0 * cos_w0) / a0,
            a2: (1.0 - alpha / a) / a0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        })
    }

    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2 - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// Applies peaking-EQ bands in order (K-CMP11.2 SoundEqualizer).
pub fn apply_eq(
    samples: &[f32],
    sample_rate: u32,
    bands: &[EqBand],
) -> Result<Vec<f32>, String> {
    let mut filters = Vec::with_capacity(bands.len());
    for band in bands {
        filters.push(Biquad::peaking(band.frequency_hz, band.gain_db, band.q, sample_rate)?);
    }
    let mut out = samples.to_vec();
    for f in &mut filters {
        for s in &mut out {
            *s = f.process(*s);
        }
    }
    Ok(out)
}

/// Unnormalized radix-2 Cooley-Tukey FFT/IFFT matching FFTW sign conventions
/// (`inverse = false`: `-i*2*pi*k*n/N`; `inverse = true`: `+i*2*pi*k*n/N`).
fn fft_in_place(buf: &mut [(f64, f64)], inverse: bool) {
    let n = buf.len();
    debug_assert!(n.is_power_of_two());
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            buf.swap(i, j);
        }
    }
    let sign = if inverse { 1.0 } else { -1.0 };
    let mut len = 2usize;
    while len <= n {
        let half = len >> 1;
        let ang = sign * std::f64::consts::TAU / len as f64;
        let (w_sin, w_cos) = ang.sin_cos();
        let mut start = 0usize;
        while start < n {
            let (mut wr, mut wi) = (1.0f64, 0.0f64);
            for k in 0..half {
                let (ur, ui) = buf[start + k];
                let (vr, vi) = buf[start + k + half];
                let tr = vr * wr - vi * wi;
                let ti = vr * wi + vi * wr;
                buf[start + k] = (ur + tr, ui + ti);
                buf[start + k + half] = (ur - tr, ui - ti);
                let next_wr = wr * w_cos - wi * w_sin;
                wi = wr * w_sin + wi * w_cos;
                wr = next_wr;
            }
            start += len;
        }
        len <<= 1;
    }
}

/// Monotone cubic Hermite (Fritsch-Carlson) interpolation mirroring
/// Blender's smooth `CurveMapping` evaluation between `(freq_hz, gain_db)` points.
fn eval_eq_curve_db(sorted: &[[f64; 2]], freq: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    if sorted.len() == 1 || freq <= sorted[0][0] {
        return sorted[0][1];
    }
    let last = sorted.len() - 1;
    if freq >= sorted[last][0] {
        return sorted[last][1];
    }
    let mut lo = 0usize;
    let mut hi = last;
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        if sorted[mid][0] <= freq {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let n = sorted.len();
    let slope = |i: usize| -> f64 {
        let dx = sorted[i + 1][0] - sorted[i][0];
        if dx > 1e-9 {
            (sorted[i + 1][1] - sorted[i][1]) / dx
        } else {
            0.0
        }
    };
    let tangent = |i: usize| -> f64 {
        if i == 0 {
            slope(0)
        } else if i == n - 1 {
            slope(n - 2)
        } else {
            let d0 = slope(i - 1);
            let d1 = slope(i);
            if d0 * d1 <= 0.0 {
                0.0
            } else {
                0.5 * (d0 + d1)
            }
        }
    };
    let x0 = sorted[lo][0];
    let x1 = sorted[lo + 1][0];
    let dx = (x1 - x0).max(1e-9);
    let t = ((freq - x0) / dx).clamp(0.0, 1.0);
    let t2 = t * t;
    let t3 = t2 * t;
    let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
    let h10 = t3 - 2.0 * t2 + t;
    let h01 = -2.0 * t3 + 3.0 * t2;
    let h11 = t3 - t2;
    h00 * sorted[lo][1] + h10 * dx * tangent(lo) + h01 * sorted[lo + 1][1] + h11 * dx * tangent(lo + 1)
}

/// Arbitrary frequency-vs-dB curve equalizer matching Blender 5.3.1's
/// `SOUND_EQUALIZER` modifier (`audaspace/src/fx/Equalizer.cpp`): builds a
/// 1000-bin `20 kHz` gain table clamped to `±35 dB`, Hamming-windows a 2048-tap
/// linear-phase response, extracts a causal 1024-tap minimum-phase FIR via
/// homomorphic cepstral factoring, and applies FFT overlap-add convolution.
pub fn apply_eq_curve(
    samples: &[f32],
    sample_rate: u32,
    curve_points: &[[f32; 2]],
) -> Result<Vec<f32>, String> {
    if sample_rate == 0 {
        return Err("[CHECK] EQ curve sample rate must be > 0".into());
    }
    for &[freq, db] in curve_points {
        if !freq.is_finite() || !db.is_finite() || freq < 0.0 {
            return Err(format!(
                "[CHECK] EQ curve points must be finite with freq_hz >= 0 (got [{freq}, {db}])"
            ));
        }
    }
    if samples.is_empty() || curve_points.is_empty() {
        return Ok(samples.to_vec());
    }

    const SIZE_DEF: usize = 1000;
    const MAX_FREQ: f64 = 20_000.0;
    const MAX_DB: f64 = 35.0;
    const FILTER_LEN: usize = 2048;
    const L_WORK: usize = 32768;

    let mut pts: Vec<[f64; 2]> = curve_points
        .iter()
        .map(|&[f, d]| [f as f64, (d as f64).clamp(-MAX_DB, MAX_DB)])
        .collect();
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]));
    pts.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-6);

    let interval = MAX_FREQ / SIZE_DEF as f64;
    let mut buf_eq = [0.0f64; SIZE_DEF];
    for (i, slot) in buf_eq.iter_mut().enumerate() {
        *slot = eval_eq_curve_db(&pts, i as f64 * interval).clamp(-MAX_DB, MAX_DB);
    }

    // Build squared-magnitude linear-phase impulse response with exact Hermitian symmetry.
    let sr = sample_rate as f64;
    let mut spec = vec![(0.0f64, 0.0f64); FILTER_LEN];
    let delay_samples = (FILTER_LEN - 1) as f64 * 0.5;
    for i in 0..=(FILTER_LEN / 2) {
        let freq = (i as f64 / FILTER_LEN as f64) * sr;
        let db = if freq <= 0.0 {
            buf_eq[0]
        } else if freq >= MAX_FREQ {
            buf_eq[SIZE_DEF - 1]
        } else {
            let idx = ((freq / interval) as usize).min(SIZE_DEF - 1);
            buf_eq[idx]
        };
        let mut gain = 10.0_f64.powf(db / 20.0);
        if i >= FILTER_LEN / 2 - 1 {
            gain = 0.0;
        }
        gain *= gain;
        let phi = -std::f64::consts::TAU * (i as f64) * delay_samples / FILTER_LEN as f64;
        let (re, im) = (gain * phi.cos(), gain * phi.sin());
        if i == 0 || i == FILTER_LEN / 2 {
            spec[i] = (gain, 0.0);
        } else {
            spec[i] = (re, im);
            spec[FILTER_LEN - i] = (re, -im);
        }
    }
    fft_in_place(&mut spec, true);

    let mut b2 = vec![0.0f64; FILTER_LEN];
    for i in 0..FILTER_LEN {
        let win = 0.54 - 0.46 * (std::f64::consts::TAU * i as f64 / (FILTER_LEN - 1) as f64).cos();
        b2[i] = (spec[i].0 * win) / FILTER_LEN as f64;
    }

    // Homomorphic minimum-phase extraction (Equalizer.cpp::minimumPhaseFilterHomomorphic).
    let mut work = vec![(0.0f64, 0.0f64); L_WORK];
    for i in 0..FILTER_LEN {
        work[i].0 = b2[i];
    }
    fft_in_place(&mut work, false);
    let threshold = 1.0e-7_f64;
    for slot in &mut work {
        let m = slot.0.hypot(slot.1).max(threshold);
        *slot = (0.5 * m.ln(), 0.0);
    }
    fft_in_place(&mut work, true);
    work[0] = (work[0].0 / L_WORK as f64, 0.0);
    for slot in &mut work[1..(L_WORK / 2)] {
        *slot = (2.0 * slot.0 / L_WORK as f64, 0.0);
    }
    work[L_WORK / 2] = (work[L_WORK / 2].0 / L_WORK as f64, 0.0);
    for slot in &mut work[(L_WORK / 2 + 1)..] {
        *slot = (0.0, 0.0);
    }
    fft_in_place(&mut work, false);
    for slot in &mut work {
        let e = slot.0.exp();
        *slot = (e * slot.1.cos(), e * slot.1.sin());
    }
    fft_in_place(&mut work, true);

    let ir_len = FILTER_LEN / 2;
    let mut ir_fft = vec![(0.0f64, 0.0f64); FILTER_LEN];
    for i in 0..ir_len {
        ir_fft[i].0 = work[i].0 / L_WORK as f64;
    }
    fft_in_place(&mut ir_fft, false);

    // Causal FFT overlap-add convolution (block = 1024, FFT = 2048).
    let block = ir_len;
    let mut out = vec![0.0f32; samples.len()];
    let mut blk_buf = vec![(0.0f64, 0.0f64); FILTER_LEN];
    let inv_n = 1.0 / FILTER_LEN as f64;
    let mut pos = 0usize;
    while pos < samples.len() {
        let take = block.min(samples.len() - pos);
        blk_buf.fill((0.0, 0.0));
        for i in 0..take {
            blk_buf[i].0 = samples[pos + i] as f64;
        }
        fft_in_place(&mut blk_buf, false);
        for i in 0..FILTER_LEN {
            let (ar, ai) = blk_buf[i];
            let (br, bi) = ir_fft[i];
            blk_buf[i] = (ar * br - ai * bi, ar * bi + ai * br);
        }
        fft_in_place(&mut blk_buf, true);
        let write_len = FILTER_LEN.min(samples.len() - pos);
        for i in 0..write_len {
            out[pos + i] += (blk_buf[i].0 * inv_n) as f32;
        }
        pos += block;
    }
    Ok(out)
}

/// Dynamics compressor (K-CMP11.2 SoundCompressor): one-pole envelope
/// follower with attack/release coefficients from milliseconds,
/// static threshold/ratio curve plus makeup gain.
pub fn apply_compressor(
    samples: &[f32],
    sample_rate: u32,
    threshold_db: f32,
    ratio: f32,
    attack_ms: f32,
    release_ms: f32,
    makeup_db: f32,
) -> Result<Vec<f32>, String> {
    if sample_rate == 0 {
        return Err("[CHECK] compressor sample rate must be > 0".into());
    }
    for v in [threshold_db, ratio, attack_ms, release_ms, makeup_db] {
        if !v.is_finite() {
            return Err("[CHECK] compressor parameters must be finite".into());
        }
    }
    if ratio < 1.0 {
        return Err("[CHECK] compressor ratio must be >= 1".into());
    }
    if attack_ms < 0.0 || release_ms < 0.0 {
        return Err("[CHECK] compressor attack/release must be >= 0".into());
    }
    let fs = sample_rate as f32;
    let attack_coeff = (-1.0 / (attack_ms.max(0.01) * 0.001 * fs)).exp();
    let release_coeff = (-1.0 / (release_ms.max(0.01) * 0.001 * fs)).exp();
    let makeup = 10f32.powf(makeup_db / 20.0);
    let mut envelope = 0.0f32;
    let mut out = Vec::with_capacity(samples.len());
    for &x in samples {
        let input = x.abs();
        let coeff = if input > envelope {
            attack_coeff
        } else {
            release_coeff
        };
        envelope = coeff * envelope + (1.0 - coeff) * input;
        let level_db = 20.0 * envelope.max(1e-9).log10();
        let gain_db = if level_db > threshold_db {
            (threshold_db + (level_db - threshold_db) / ratio) - level_db
        } else {
            0.0
        };
        out.push(x * 10f32.powf(gain_db / 20.0) * makeup);
    }
    Ok(out)
}

/// Feedback echo (K-CMP11.2 SoundEcho): wet signal
/// `wet[i] = in[i] + feedback * wet[i - delay]`, output mixes dry/wet
/// by `mix` (0 = dry passthrough, 1 = full wet+dry echoes).
pub fn apply_echo(
    samples: &[f32],
    sample_rate: u32,
    delay_ms: f32,
    feedback: f32,
    mix: f32,
) -> Result<Vec<f32>, String> {
    if sample_rate == 0 {
        return Err("[CHECK] echo sample rate must be > 0".into());
    }
    if !delay_ms.is_finite() || delay_ms < 0.0 {
        return Err("[CHECK] echo delay must be finite and >= 0".into());
    }
    if !feedback.is_finite() || feedback.abs() >= 1.0 {
        return Err("[CHECK] echo feedback must be finite with |feedback| < 1".into());
    }
    if !mix.is_finite() || !(0.0..=1.0).contains(&mix) {
        return Err("[CHECK] echo mix must be within 0..=1".into());
    }
    let delay = ((delay_ms * 0.001) * sample_rate as f32).floor() as usize;
    let mut wet = vec![0.0f32; samples.len()];
    let mut out = vec![0.0f32; samples.len()];
    for i in 0..samples.len() {
        let delayed = if delay > 0 && i >= delay {
            wet[i - delay]
        } else {
            0.0
        };
        wet[i] = samples[i] + feedback * delayed;
        out[i] = samples[i] * (1.0 - mix) + wet[i] * mix;
    }
    Ok(out)
}

/// Playback-rate pitch shift (K-CMP11.2 SoundPitch): linear-interp
/// resampling by `2^((semitones + cents/100)/12)`; output duration
/// scales inversely (documented v1 semantics).
pub fn apply_pitch(
    samples: &[f32],
    semitones: f32,
    cents: f32,
) -> Result<Vec<f32>, String> {
    if !semitones.is_finite() || !cents.is_finite() {
        return Err("[CHECK] pitch semitones/cents must be finite".into());
    }
    let factor = 2f32.powf((semitones + cents / 100.0) / 12.0);
    if !(factor > 0.0) || !factor.is_finite() {
        return Err("[CHECK] pitch factor must be positive".into());
    }
    if samples.is_empty() {
        return Ok(Vec::new());
    }
    let out_len = ((samples.len() as f32) / factor).round().max(1.0) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f32 * factor;
        let x0 = pos.floor() as usize;
        let frac = pos - x0 as f32;
        let a = samples[x0.min(samples.len() - 1)];
        let b = samples[(x0 + 1).min(samples.len() - 1)];
        out.push(a * (1.0 - frac) + b * frac);
    }
    Ok(out)
}

/// Duration-preserving pitch shift (`SEQ_MOD_SOUND_PITCH`): stretches duration
/// inversely by `1 / factor` via WSOLA (`pitch_correct_time_stretch`) then
/// resamples by `factor = 2^((semitones + cents/100)/12)` so duration matches
/// Blender's `aud::TimeStretchPitchScale(sound, 1.0, pitch_scale, ...)`
/// while shifting frequency by `factor`.
pub fn apply_pitch_preserve_duration(
    samples: &[f32],
    sample_rate: u32,
    semitones: f32,
    cents: f32,
) -> Result<Vec<f32>, String> {
    if sample_rate == 0 {
        return Err("[CHECK] pitch modifier sample rate must be > 0".into());
    }
    if !semitones.is_finite() || !cents.is_finite() {
        return Err("[CHECK] pitch semitones/cents must be finite".into());
    }
    let factor = 2f32.powf((semitones + cents / 100.0) / 12.0);
    if !(factor > 0.0) || !factor.is_finite() {
        return Err("[CHECK] pitch factor must be positive".into());
    }
    if samples.is_empty() || (factor - 1.0).abs() < 1e-6 {
        return Ok(samples.to_vec());
    }
    let stretched = pitch_correct_time_stretch(samples, 1.0 / factor, sample_rate)?;
    let mut resampled = apply_pitch(&stretched, semitones, cents)?;
    resampled.resize(samples.len(), 0.0);
    Ok(resampled)
}

/// Pitch-preserving time-stretch (K-CMP13.2, WSOLA): output length
/// scales by `1/speed` (speed 2 = twice as fast/short, 0.5 = half
/// speed/long) while pitch stays at the input pitch — the
/// `SEQ_AUDIO_PITCH_CORRECTION` behavior. Hann-window overlap-add
/// (window ≤ 1024, synthesis hop = window/4) with a correlation
/// search (±window/2) for the most continuous analysis position.
/// Inputs shorter than the minimum window fall back to linear
/// resampling (documented). Speed 1.0 returns a bit-exact copy.
pub fn pitch_correct_time_stretch(
    samples: &[f32],
    speed: f32,
    sample_rate: u32,
) -> Result<Vec<f32>, String> {
    if sample_rate == 0 {
        return Err("[CHECK] pitch correction sample rate must be > 0".into());
    }
    if !speed.is_finite() || speed <= 0.0 {
        return Err(format!(
            "[CHECK] pitch correction speed must be finite and > 0 (got {speed})"
        ));
    }
    if samples.is_empty() {
        return Ok(Vec::new());
    }
    if (speed - 1.0).abs() < 1e-6 {
        return Ok(samples.to_vec());
    }
    let out_len = ((samples.len() as f32) / speed).round().max(1.0) as usize;
    let win = if samples.len() >= 32 {
        (samples.len() / 2).min(1024)
    } else {
        samples.len()
    };
    if win < 16 {
        // Documented fallback for tiny inputs: linear resampling.
        let mut out = Vec::with_capacity(out_len);
        for i in 0..out_len {
            let pos = i as f32 * speed;
            let x0 = pos.floor() as usize;
            let frac = pos - x0 as f32;
            let a = samples[x0.min(samples.len() - 1)];
            let b = samples[(x0 + 1).min(samples.len() - 1)];
            out.push(a * (1.0 - frac) + b * frac);
        }
        return Ok(out);
    }
    let hs = (win / 4).max(1);
    let ha = hs as f32 * speed;
    let window: Vec<f32> = (0..win)
        .map(|i| {
            0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / (win - 1) as f32).cos()
        })
        .collect();
    let mut out = vec![0.0f32; out_len + win];
    let mut weights = vec![0.0f32; out_len + win];
    let mut in_pos = 0.0f32;
    let mut prev_in_pos: i32 = 0;
    let mut out_pos = 0usize;
    let max_in = (samples.len() - win) as i32;
    while out_pos < out_len {
        let nominal = in_pos.round() as i32;
        let chosen = if out_pos == 0 {
            0
        } else {
            // WSOLA search: maximize correlation of the candidate
            // segment against the natural continuation of the
            // previous frame's tail.
            let template_start = (prev_in_pos + hs as i32).clamp(0, max_in);
            let overlap = (win - hs).min((samples.len() as i32 - template_start) as usize);
            let search = (win / 2) as i32;
            let mut best = nominal.clamp(0, max_in);
            let mut best_score = f32::NEG_INFINITY;
            let mut cand = (nominal - search).max(0);
            while cand <= (nominal + search).min(max_in) {
                let mut score = 0.0f32;
                for i in 0..overlap {
                    score += samples[(template_start as usize) + i]
                        * samples[(cand as usize) + i];
                }
                if score > best_score {
                    best_score = score;
                    best = cand;
                }
                cand += 1;
            }
            best
        };
        prev_in_pos = chosen;
        for i in 0..win {
            let oi = out_pos + i;
            if oi >= out.len() {
                break;
            }
            out[oi] += window[i] * samples[chosen as usize + i];
            weights[oi] += window[i];
        }
        in_pos += ha;
        out_pos += hs;
        if (chosen as usize) + win >= samples.len() && out_pos >= out_len {
            break;
        }
        if in_pos > max_in as f32 && (chosen as usize) + win >= samples.len() {
            break;
        }
    }
    let mut result: Vec<f32> = (0..out_len)
        .map(|i| {
            if weights[i] > 1e-6 {
                out[i] / weights[i]
            } else {
                0.0
            }
        })
        .collect();
    if result.len() < out_len {
        result.resize(out_len, 0.0);
    }
    Ok(result)
}

/// Applies the audio DSP modifiers of a strip in order; video
/// modifiers pass through unchanged (documented symmetric rule with
/// the image path in `strips::apply_strip_modifier`).
pub fn apply_sound_modifiers(
    samples: &[f32],
    sample_rate: u32,
    modifiers: &[StripModifier],
) -> Result<Vec<f32>, String> {
    if sample_rate == 0 {
        return Err("[CHECK] sound modifiers sample rate must be > 0".into());
    }
    let mut cur = samples.to_vec();
    for modifier in modifiers {
        cur = match modifier {
            StripModifier::SoundEqualizer { bands } => apply_eq(&cur, sample_rate, bands)?,
            StripModifier::SoundEqualizerCurve { points } => {
                apply_eq_curve(&cur, sample_rate, points)?
            }
            StripModifier::SoundCompressor {
                threshold_db,
                ratio,
                attack_ms,
                release_ms,
                makeup_db,
            } => apply_compressor(
                &cur,
                sample_rate,
                *threshold_db,
                *ratio,
                *attack_ms,
                *release_ms,
                *makeup_db,
            )?,
            StripModifier::SoundEcho {
                delay_ms,
                feedback,
                mix,
            } => apply_echo(&cur, sample_rate, *delay_ms, *feedback, *mix)?,
            StripModifier::SoundPitch { semitones, cents } => {
                apply_pitch_preserve_duration(&cur, sample_rate, *semitones, *cents)?
            }
            _ => cur,
        };
    }
    Ok(cur)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sequencer::strips::EqBand;

    fn sine(freq: f32, sr: u32, n: usize, amp: f32) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (2.0 * std::f32::consts::PI * freq * i as f32 / sr as f32).sin())
            .collect()
    }

    fn rms(samples: &[f32]) -> f32 {
        (samples.iter().map(|v| v * v).sum::<f32>() / samples.len().max(1) as f32).sqrt()
    }

    #[test]
    fn eq_unity_is_identity_and_boost_raises_band() {
        let input = sine(100.0, 8000, 800, 0.5);
        let unity = apply_eq(
            &input,
            8000,
            &[EqBand {
                frequency_hz: 100.0,
                gain_db: 0.0,
                q: 1.0,
            }],
        )
        .unwrap();
        let max_diff = input
            .iter()
            .zip(unity.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(max_diff < 1e-5, "unity EQ identity diff {max_diff}");
        let boosted = apply_eq(
            &input,
            8000,
            &[EqBand {
                frequency_hz: 100.0,
                gain_db: 12.0,
                q: 1.0,
            }],
        )
        .unwrap();
        assert!(
            rms(&boosted) > rms(&input) * 1.8,
            "boost rms {} vs {}",
            rms(&boosted),
            rms(&input)
        );
        assert!(apply_eq(
            &input,
            8000,
            &[EqBand {
                frequency_hz: 9000.0,
                gain_db: 6.0,
                q: 1.0,
            }]
        )
        .is_err());
    }

    #[test]
    fn compressor_reduces_loud_constant_toward_threshold() {
        let input = vec![0.5f32; 8000];
        let out = apply_compressor(&input, 8000, -20.0, 4.0, 1.0, 100.0, 0.0).unwrap();
        let tail_mean = out[out.len() - 100..].iter().sum::<f32>() / 100.0;
        // -6 dB in, threshold -20, ratio 4 -> out ~ -16.5 dB ~ 0.1495.
        assert!((tail_mean - 0.1495).abs() < 0.02, "compressed tail {tail_mean}");
    }

    #[test]
    fn echo_impulse_repeats_with_feedback_decay() {
        let mut input = vec![0.0f32; 2000];
        input[0] = 1.0;
        let out = apply_echo(&input, 1000, 100.0, 0.5, 1.0).unwrap();
        assert!((out[0] - 1.0).abs() < 1e-6);
        assert!((out[100] - 0.5).abs() < 1e-6, "first echo: {}", out[100]);
        assert!((out[200] - 0.25).abs() < 1e-6, "second echo: {}", out[200]);
        assert!(apply_echo(&input, 1000, 100.0, 1.0, 1.0).is_err(), "unstable feedback rejected");
    }

    #[test]
    fn pitch_octave_halves_length_and_chain_ignores_video() {
        let input = sine(100.0, 8000, 1000, 0.5);
        let out = apply_pitch(&input, 12.0, 0.0).unwrap();
        assert_eq!(out.len(), 500);
        let chained = apply_sound_modifiers(
            &input,
            8000,
            &[
                StripModifier::BrightnessContrast {
                    brightness: 0.5,
                    contrast: 1.0,
                },
                StripModifier::SoundPitch {
                    semitones: 12.0,
                    cents: 0.0,
                },
            ],
        )
        .unwrap();
        assert_eq!(chained.len(), 1000, "SoundPitch modifier preserves duration like Blender");
        let f = est_freq(&chained, 8000);
        assert!((f - 200.0).abs() < 30.0, "SoundPitch +12st freq {f} Hz");
    }

    #[test]
    fn pitch_modifier_preserves_duration_plus_7_semitones() {
        let sr = 48000u32;
        let input = sine(440.0, sr, sr as usize, 0.5);
        let out = apply_sound_modifiers(
            &input,
            sr,
            &[StripModifier::SoundPitch {
                semitones: 7.0,
                cents: 0.0,
            }],
        )
        .unwrap();
        assert_eq!(out.len(), sr as usize);
        let f = est_freq(&out, sr);
        let expected = 440.0 * 2f32.powf(7.0 / 12.0);
        assert!(
            (f - expected).abs() < 25.0,
            "SoundPitch +7st freq {f} Hz (expected {expected:.2} Hz)"
        );
        let tail = &out[out.len() - (sr as usize / 5)..];
        let tail_rms = rms(tail);
        assert!(tail_rms > 0.15, "SoundPitch tail rms {tail_rms}");
    }

    fn est_freq(samples: &[f32], sr: u32) -> f32 {
        // Positive-going zero crossings over the middle half.
        let start = samples.len() / 4;
        let end = samples.len() * 3 / 4;
        let mut crossings = 0u32;
        for i in (start + 1)..end {
            if samples[i - 1] <= 0.0 && samples[i] > 0.0 {
                crossings += 1;
            }
        }
        crossings as f32 * sr as f32 / (end - start) as f32
    }

    /// K-CMP13.2: WSOLA stretch changes duration, keeps pitch.
    #[test]
    fn pitch_correction_preserves_pitch_at_half_and_double_speed() {
        let input = sine(440.0, 8000, 8000, 0.5);
        // Speed 1.0 is bit-exact identity.
        let same = pitch_correct_time_stretch(&input, 1.0, 8000).unwrap();
        assert_eq!(same, input);
        // Half speed: twice as long, still ~440 Hz (not 220).
        let slow = pitch_correct_time_stretch(&input, 0.5, 8000).unwrap();
        assert!((slow.len() as f32 - 16000.0).abs() <= 32.0, "slow len {}", slow.len());
        let f = est_freq(&slow, 8000);
        assert!((f - 440.0).abs() < 25.0, "slow pitch {f} Hz");
        let ratio = rms(&slow) / rms(&input);
        assert!((0.6..1.4).contains(&ratio), "slow rms ratio {ratio}");
        // Double speed: half as long, still ~440 Hz (not 880).
        let fast = pitch_correct_time_stretch(&input, 2.0, 8000).unwrap();
        assert!((fast.len() as f32 - 4000.0).abs() <= 32.0, "fast len {}", fast.len());
        let f = est_freq(&fast, 8000);
        assert!((f - 440.0).abs() < 25.0, "fast pitch {f} Hz");
        // Invalid speeds rejected.
        assert!(pitch_correct_time_stretch(&input, 0.0, 8000).is_err());
        assert!(pitch_correct_time_stretch(&input, -1.0, 8000).is_err());
        assert!(pitch_correct_time_stretch(&input, 0.5, 0).is_err());
    }

    #[test]
    fn eq_curve_fft_multi_band_matches_arbitrary_response() {
        let sr = 48_000u32;
        let multi: Vec<f32> = (0..sr as usize)
            .map(|i| {
                let t = i as f32 / sr as f32;
                0.25 * ((std::f32::consts::TAU * 100.0 * t).sin()
                    + (std::f32::consts::TAU * 1000.0 * t).sin()
                    + (std::f32::consts::TAU * 4000.0 * t).sin())
            })
            .collect();
        let out = apply_sound_modifiers(
            &multi,
            sr,
            &[StripModifier::SoundEqualizerCurve {
                points: vec![
                    [30.0, -12.0],
                    [100.0, -12.0],
                    [400.0, 0.0],
                    [1000.0, 6.0],
                    [2200.0, 0.0],
                    [4000.0, -12.0],
                    [20000.0, -12.0],
                ],
            }],
        )
        .unwrap();
        assert_eq!(out.len(), multi.len());
        let tone_mag = |sig: &[f32], freq: f32| -> f32 {
            let tail = &sig[sig.len() / 2..];
            let mut re = 0.0f64;
            let mut im = 0.0f64;
            for (i, &x) in tail.iter().enumerate() {
                let ph = std::f64::consts::TAU * freq as f64 * i as f64 / sr as f64;
                re += x as f64 * ph.cos();
                im += x as f64 * ph.sin();
            }
            (2.0 * re.hypot(im) / tail.len() as f64) as f32
        };
        let m100 = tone_mag(&out, 100.0);
        let m1000 = tone_mag(&out, 1000.0);
        let m4000 = tone_mag(&out, 4000.0);
        assert!(m100 < 0.085, "100 Hz should be cut (~-12 dB -> ~0.063), got {m100}");
        assert!((m1000 - 0.50).abs() < 0.05, "1000 Hz should boost (+6 dB -> ~0.50), got {m1000}");
        assert!(m4000 < 0.085, "4000 Hz should be cut (~-12 dB -> ~0.063), got {m4000}");
    }
}
