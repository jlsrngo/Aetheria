//! Deterministic pure-Rust WAV parser & formant/RMS auto lip-sync viseme analyzer
//! (A/I/U/E/O/M/F — inspired by Peterson & Barney formant bands, 0 AI models).

use crate::face_atlas::Viseme;
use std::f32::consts::TAU;

#[derive(Debug, Clone)]
pub struct LipSyncFrame {
    pub mouth_open: f32,
    pub viseme: Viseme,
}

#[derive(Debug, Clone)]
pub struct LipSyncTrack {
    pub fps: u32,
    pub frames: Vec<LipSyncFrame>,
}

impl LipSyncTrack {
    pub fn sample(&self, t_sec: f32) -> (f32, Viseme) {
        if self.frames.is_empty() {
            return (0.0, Viseme::Rest);
        }
        let idx = ((t_sec.max(0.0) * self.fps as f32).floor() as usize).min(self.frames.len() - 1);
        let f = &self.frames[idx];
        (f.mouth_open, f.viseme)
    }
}

/// Parses standard uncompressed RIFF/WAVE PCM (8/16/24-bit int or 32-bit float) into mono `f32` samples `[-1, 1]`.
pub fn parse_wav_mono_f32(bytes: &[u8]) -> Result<(u32, Vec<f32>), String> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("Not a valid RIFF/WAVE audio file".to_string());
    }
    let mut pos = 12usize;
    let mut audio_format = 1u16;
    let mut channels = 1u16;
    let mut sample_rate = 16_000u32;
    let mut bits_per_sample = 16u16;
    let mut data_slice: Option<&[u8]> = None;

    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        let payload_start = pos + 8;
        let payload_end = (payload_start + size).min(bytes.len());
        if id == b"fmt " && payload_end - payload_start >= 16 {
            let p = &bytes[payload_start..payload_end];
            audio_format = u16::from_le_bytes([p[0], p[1]]);
            channels = u16::from_le_bytes([p[2], p[3]]).max(1);
            sample_rate = u32::from_le_bytes([p[4], p[5], p[6], p[7]]).max(4000);
            bits_per_sample = u16::from_le_bytes([p[14], p[15]]);
        } else if id == b"data" {
            data_slice = Some(&bytes[payload_start..payload_end]);
        }
        pos = payload_start + size + (size % 2);
    }

    let raw = data_slice.ok_or_else(|| "WAV file missing 'data' chunk".to_string())?;
    let bytes_per_sample = (bits_per_sample / 8).max(1) as usize;
    let frame_stride = bytes_per_sample * channels as usize;
    if frame_stride == 0 {
        return Err("Invalid WAV format stride".to_string());
    }

    let num_frames = raw.len() / frame_stride;
    let mut mono = Vec::with_capacity(num_frames);

    for i in 0..num_frames {
        let mut sum = 0.0f32;
        for ch in 0..channels as usize {
            let off = i * frame_stride + ch * bytes_per_sample;
            let sample = match (audio_format, bits_per_sample) {
                (1, 8) => (raw[off] as f32 - 128.0) / 128.0,
                (1, 16) => i16::from_le_bytes([raw[off], raw[off + 1]]) as f32 / 32768.0,
                (1, 24) => {
                    let v = ((raw[off] as i32)
                        | ((raw[off + 1] as i32) << 8)
                        | ((raw[off + 2] as i8 as i32) << 16)) as f32;
                    v / 8_388_608.0
                }
                (3, 32) => f32::from_le_bytes([raw[off], raw[off + 1], raw[off + 2], raw[off + 3]]),
                _ => {
                    return Err(format!(
                        "Unsupported WAV format={} bits={}",
                        audio_format, bits_per_sample
                    ))
                }
            };
            sum += sample;
        }
        mono.push((sum / channels as f32).clamp(-1.0, 1.0));
    }
    Ok((sample_rate, mono))
}

/// Computes Goertzel narrow-band spectral power at `freq_hz` over `window`.
fn goertzel_power(window: &[f32], sample_rate: f32, freq_hz: f32) -> f32 {
    if window.is_empty() || freq_hz >= sample_rate * 0.48 {
        return 0.0;
    }
    let omega = TAU * freq_hz / sample_rate;
    let coeff = 2.0 * omega.cos();
    let (mut q1, mut q2) = (0.0f32, 0.0f32);
    for &x in window {
        let q0 = coeff * q1 - q2 + x;
        q2 = q1;
        q1 = q0;
    }
    let p = (q1 * q1 + q2 * q2 - q1 * q2 * coeff).max(0.0);
    p.sqrt() / window.len() as f32
}

/// Analyzes mono PCM into deterministic per-frame `(mouth_open, viseme)` at `fps`.
pub fn analyze_pcm_lipsync(sample_rate: u32, samples: &[f32], fps: u32) -> LipSyncTrack {
    let fps = fps.max(12);
    let sr = sample_rate as f32;
    let hop = ((sample_rate as f32) / (fps as f32)).round().max(1.0) as usize;
    let win_len = (hop * 2).min(2048).max(128);
    let total_frames = (samples.len() + hop - 1) / hop;

    let mut frames = Vec::with_capacity(total_frames);
    let mut prev_open = 0.0f32;

    for fi in 0..total_frames {
        let start = fi * hop;
        let end = (start + win_len).min(samples.len());
        let win = &samples[start..end];
        if win.is_empty() {
            frames.push(LipSyncFrame {
                mouth_open: 0.0,
                viseme: Viseme::Rest,
            });
            continue;
        }

        let rms = (win.iter().map(|&x| x * x).sum::<f32>() / win.len() as f32).sqrt();
        let zcr = win
            .windows(2)
            .filter(|w| (w[0] >= 0.0) != (w[1] >= 0.0))
            .count() as f32
            / win.len().max(1) as f32;

        // Smooth envelope with fast attack & natural decay
        let raw_open = ((rms - 0.018) / 0.22).clamp(0.0, 1.0);
        let smooth_open = if raw_open > prev_open {
            prev_open * 0.35 + raw_open * 0.65
        } else {
            prev_open * 0.55 + raw_open * 0.45
        };
        prev_open = smooth_open;

        if smooth_open < 0.08 {
            frames.push(LipSyncFrame {
                mouth_open: 0.0,
                viseme: Viseme::M,
            });
            continue;
        }

        // Formant band probes: low F1 (~380Hz: U/O), open F1 (~750Hz: A), high F2 (~2200Hz: I/E)
        let e_low = goertzel_power(win, sr, 340.0) + goertzel_power(win, sr, 460.0);
        let e_mid = goertzel_power(win, sr, 700.0) + goertzel_power(win, sr, 880.0);
        let e_high = goertzel_power(win, sr, 1950.0) + goertzel_power(win, sr, 2450.0);

        let viseme = if zcr > 0.28 {
            Viseme::F
        } else if e_mid >= e_low * 1.1 && e_mid >= e_high * 1.05 {
            Viseme::A
        } else if e_high > e_low * 1.15 && e_high > e_mid * 0.9 {
            if smooth_open > 0.48 {
                Viseme::E
            } else {
                Viseme::I
            }
        } else if e_low > e_mid && e_low > e_high {
            if smooth_open > 0.45 {
                Viseme::O
            } else {
                Viseme::U
            }
        } else {
            Viseme::A
        };

        frames.push(LipSyncFrame {
            mouth_open: smooth_open,
            viseme,
        });
    }

    LipSyncTrack { fps, frames }
}

/// Convenience helper: reads a WAV file from disk and builds its `LipSyncTrack`.
pub fn load_wav_lipsync_track(path: &std::path::Path, fps: u32) -> Result<LipSyncTrack, String> {
    let bytes = std::fs::read(path)
        .map_err(|e| format!("Failed to read VO WAV '{}': {}", path.display(), e))?;
    let (sr, mono) = parse_wav_mono_f32(&bytes)?;
    Ok(analyze_pcm_lipsync(sr, &mono, fps))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_pcm16_wav(sr: u32, samples: &[f32]) -> Vec<u8> {
        let data_bytes = (samples.len() * 2) as u32;
        let mut out = Vec::with_capacity(44 + data_bytes as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&1u16.to_le_bytes()); // Mono
        out.extend_from_slice(&sr.to_le_bytes());
        out.extend_from_slice(&(sr * 2).to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_bytes.to_le_bytes());
        for &s in samples {
            let v = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }

    #[test]
    fn wav_lipsync_distinguishes_silence_vowel_a_vowel_o_and_vowel_i() {
        let sr = 16_000u32;
        let seg = sr as usize / 4; // 0.25s per phoneme
        let mut pcm = Vec::with_capacity(seg * 4);
        // 0.00-0.25s: silence
        pcm.extend(std::iter::repeat(0.0f32).take(seg));
        // 0.25-0.50s: 740Hz open 'A' vowel
        for i in 0..seg {
            pcm.push((TAU * 740.0 * i as f32 / sr as f32).sin() * 0.55);
        }
        // 0.50-0.75s: 360Hz rounded 'O'/'U' vowel
        for i in 0..seg {
            pcm.push((TAU * 360.0 * i as f32 / sr as f32).sin() * 0.55);
        }
        // 0.75-1.00s: 2200Hz bright 'I'/'E' vowel
        for i in 0..seg {
            pcm.push((TAU * 2200.0 * i as f32 / sr as f32).sin() * 0.45);
        }

        let wav = encode_pcm16_wav(sr, &pcm);
        let (parsed_sr, parsed_pcm) = parse_wav_mono_f32(&wav).expect("parse wav");
        assert_eq!(parsed_sr, sr);
        assert_eq!(parsed_pcm.len(), pcm.len());

        let track = analyze_pcm_lipsync(parsed_sr, &parsed_pcm, 24);
        let (o_sil, v_sil) = track.sample(0.10);
        let (o_a, v_a) = track.sample(0.38);
        let (o_o, v_o) = track.sample(0.62);
        let (o_i, v_i) = track.sample(0.88);

        assert!(o_sil < 0.05 && matches!(v_sil, Viseme::M | Viseme::Rest));
        assert!(
            o_a > 0.5 && v_a == Viseme::A,
            "expected A, got {:?} ({})",
            v_a,
            o_a
        );
        assert!(
            o_o > 0.5 && matches!(v_o, Viseme::O | Viseme::U),
            "expected O/U, got {:?} ({})",
            v_o,
            o_o
        );
        assert!(
            o_i > 0.4 && matches!(v_i, Viseme::I | Viseme::E),
            "expected I/E, got {:?} ({})",
            v_i,
            o_i
        );
    }
}
