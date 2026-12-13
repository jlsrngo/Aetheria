//! Audio-driven lip-sync generation + simulation bake lock
//! (`scene_core::lipsync_bake`, K-WF10).
//!
//! Words timing (`.words.json` from `core/audio`) converts to the
//! existing viseme track format `(time_s, viseme, intensity)` with
//! `A|E|I|O|U|M|F|rest` visemes, coarticulation anticipations and
//! silence rests (heuristic v1, documented). Deterministic blink /
//! saccade micro-motion is generated from a seeded PRNG hash.
//!
//! Bake lock: a `BakeLock` stores per-frame payload hashes (and
//! optionally the payloads) in a portable `AETHBAKE1` bundle so
//! out-of-order, parallel or resumed rendering produces frames
//! identical to a sequential bake — verified by hash.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One timed word from `.words.json` (K-WF10).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WordTiming {
    pub word: String,
    pub start: f32,
    pub end: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phoneme: Option<String>,
}

/// Parses a words document: a bare array or `{"words": [...]}`.
pub fn parse_words_json(words_json: &str) -> Result<Vec<WordTiming>, String> {
    let value: serde_json::Value =
        serde_json::from_str(words_json).map_err(|e| format!("[CHECK] words JSON parse failed: {e}"))?;
    let arr = match &value {
        serde_json::Value::Array(a) => a.clone(),
        serde_json::Value::Object(o) => match o.get("words") {
            Some(serde_json::Value::Array(a)) => a.clone(),
            _ => return Err("[CHECK] words JSON must be an array or {\"words\": [...]}".into()),
        },
        _ => return Err("[CHECK] words JSON must be an array".into()),
    };
    let mut out = Vec::new();
    for (i, w) in arr.iter().enumerate() {
        let word = w
            .get("word")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("[CHECK] word #{i} missing string \"word\""))?
            .to_string();
        let start = w
            .get("start")
            .and_then(|v| v.as_f64())
            .ok_or_else(|| format!("[CHECK] word #{i} missing numeric \"start\""))? as f32;
        let end = w
            .get("end")
            .and_then(|v| v.as_f64())
            .ok_or_else(|| format!("[CHECK] word #{i} missing numeric \"end\""))? as f32;
        if !start.is_finite() || !end.is_finite() || end < start || start < 0.0 {
            return Err(format!("[CHECK] word #{i} has invalid timing {start}..{end}"));
        }
        let phoneme = w.get("phoneme").and_then(|v| v.as_str()).map(str::to_string);
        out.push(WordTiming {
            word,
            start,
            end,
            phoneme,
        });
    }
    out.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal));
    Ok(out)
}

/// Maps one word to its dominant viseme (K-WF10 heuristic v1):
/// explicit phoneme prefix wins (`AA/OW/O→O`, `EH/AE→E`,
/// `IY/IH/AY→I`, `AH→A`, `UW/UH→U`, `M/B/P→M`, `F/V→F`), otherwise
/// bilabial onset → `M`, labiodental onset → `F`, first vowel →
/// its viseme, no vowel → `rest`.
pub fn viseme_for_word(word: &str, phoneme: Option<&str>) -> String {
    if let Some(p) = phoneme {
        let p = p.trim().to_ascii_uppercase();
        let head = p.split('/').next().unwrap_or("");
        let mapped = match head {
            "AA" | "AO" | "AL" | "OW" | "OY" | "O" => "O",
            "EH" | "AE" | "EY" | "E" => "E",
            "IY" | "IH" | "AY" | "AI" | "I" => "I",
            "AH" | "A" => "A",
            "UW" | "UH" | "U" => "U",
            "M" | "B" | "P" | "MB" | "MP" => "M",
            "F" | "V" => "F",
            _ => "",
        };
        if !mapped.is_empty() {
            return mapped.to_string();
        }
    }
    let lower = word.to_ascii_lowercase();
    let first = lower.chars().next();
    match first {
        Some('m' | 'b' | 'p') => return "M".into(),
        Some('f' | 'v') => return "F".into(),
        _ => {}
    }
    for c in lower.chars() {
        match c {
            'a' => return "A".into(),
            'e' => return "E".into(),
            'i' | 'y' => return "I".into(),
            'o' => return "O".into(),
            'u' => return "U".into(),
            _ => {}
        }
    }
    "rest".into()
}

/// Builds a viseme track `(time_s, viseme, intensity)` from timed
/// words (K-WF10): one full-intensity entry per word, a `rest`
/// entry for gaps ≥ 0.25 s, a brief `M` closure 0.04 s before
/// bilabial-initial words, and coarticulation anticipations
/// (mid-gap entry with the next word's viseme at `coarticulation`
/// intensity, 0..=1) when both neighbors exist.
pub fn visemes_from_words(
    words: &[WordTiming],
    coarticulation: f32,
) -> Result<Vec<(f32, String, f32)>, String> {
    if !coarticulation.is_finite() || !(0.0..=1.0).contains(&coarticulation) {
        return Err(format!("[CHECK] coarticulation must be in 0..=1 (got {coarticulation})"));
    }
    let mut out: Vec<(f32, String, f32)> = Vec::new();
    for (i, w) in words.iter().enumerate() {
        let vis = viseme_for_word(&w.word, w.phoneme.as_deref());
        if vis == "M" && w.start >= 0.04 {
            out.push((w.start - 0.04, "M".into(), 0.8));
        }
        out.push((w.start, vis.clone(), 1.0));
        if let Some(next) = words.get(i + 1) {
            let gap = next.start - w.end;
            if gap >= 0.25 {
                out.push((w.end, "rest".into(), 1.0));
                if coarticulation > 0.0 {
                    let next_vis = viseme_for_word(&next.word, next.phoneme.as_deref());
                    out.push(((w.end + next.start) * 0.5, next_vis, coarticulation));
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    Ok(out)
}

/// Full pipeline: `.words.json` text → viseme track (K-WF10).
pub fn viseme_track_from_words_json(
    words_json: &str,
    coarticulation: f32,
) -> Result<Vec<(f32, String, f32)>, String> {
    let words = parse_words_json(words_json)?;
    visemes_from_words(&words, coarticulation)
}

fn splitmix64(state: &mut u64) -> u64 {
    let mut z = state.wrapping_add(0x9e3779b97f4a7c15);
    *state = z;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}

/// Deterministic blink start times (K-WF10): intervals drawn from
/// a seeded splitmix64 PRNG in [2.2, 4.8] s. Same seed ⇒ same
/// blinks, forever — replay-safe micro-expression.
pub fn blink_times(duration_s: f32, seed: u64) -> Vec<f32> {
    if !duration_s.is_finite() || duration_s <= 0.0 {
        return Vec::new();
    }
    let mut state = seed.wrapping_add(0x2545F4914F6CDD1D);
    let mut out = Vec::new();
    let mut t = 0.0f32;
    loop {
        let r = splitmix64(&mut state) as f32 / u64::MAX as f32;
        t += 2.2 + r * 2.6;
        if t >= duration_s {
            break;
        }
        out.push(t);
    }
    out
}

/// Blink intervals `[start, end]` (0.12 s each, K-WF10).
pub fn blink_intervals(duration_s: f32, seed: u64) -> Vec<(f32, f32)> {
    blink_times(duration_s, seed)
        .into_iter()
        .map(|t| (t, t + 0.12))
        .collect()
}

/// Deterministic micro-saccade offsets `(time_s, [dx_deg, dy_deg])`
/// (K-WF10): seeded PRNG, components in ±`amplitude_deg`.
pub fn saccade_offsets(seed: u64, count: usize, amplitude_deg: f32) -> Vec<(f32, [f32; 2])> {
    let mut state = seed ^ 0xA0761D6478BD642F;
    (0..count)
        .map(|i| {
            let r1 = splitmix64(&mut state) as f32 / u64::MAX as f32;
            let r2 = splitmix64(&mut state) as f32 / u64::MAX as f32;
            (
                i as f32 * 0.8,
                [(r1 * 2.0 - 1.0) * amplitude_deg, (r2 * 2.0 - 1.0) * amplitude_deg],
            )
        })
        .collect()
}

/// One baked frame (K-WF10): payload bytes + FNV-1a hash.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BakeFrame {
    pub frame: i32,
    pub hash: u64,
    pub payload: Vec<u8>,
}

/// Deterministic sim bake over a frame range (K-WF10): calls
/// `provider(frame)` per stepped frame, stores payload + hash.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BakeLock {
    pub frames: BTreeMap<i32, BakeFrame>,
}

impl BakeLock {
    pub fn bake<F>(
        frame_start: i32,
        frame_end: i32,
        frame_step: i32,
        mut provider: F,
    ) -> Result<Self, String>
    where
        F: FnMut(i32) -> Result<Vec<u8>, String>,
    {
        if frame_step <= 0 {
            return Err(format!("[CHECK] bake frame step must be > 0 (got {frame_step})"));
        }
        if frame_end < frame_start {
            return Err(format!("[CHECK] bake range {frame_start}..={frame_end} is inverted"));
        }
        let mut frames = BTreeMap::new();
        let mut f = frame_start;
        while f <= frame_end {
            let payload = provider(f)?;
            frames.insert(
                f,
                BakeFrame {
                    frame: f,
                    hash: crate::linked_datablocks::fnv1a64(&payload),
                    payload,
                },
            );
            f += frame_step;
        }
        Ok(Self { frames })
    }

    pub fn get(&self, frame: i32) -> Option<&BakeFrame> {
        self.frames.get(&frame)
    }

    /// Verifies a (re)computed payload against the bake hash —
    /// the jump-to-frame-500 determinism proof (K-WF10).
    pub fn verify_frame(&self, frame: i32, payload: &[u8]) -> Result<bool, String> {
        let baked = self
            .frames
            .get(&frame)
            .ok_or_else(|| format!("[CHECK] frame {frame} not in bake lock"))?;
        Ok(crate::linked_datablocks::fnv1a64(payload) == baked.hash)
    }

    /// Stepped frames in `[start, end]` missing from the lock
    /// (resume list after a crash, K-WF10/K-WF12).
    pub fn missing_frames(&self, frame_start: i32, frame_end: i32, frame_step: i32) -> Vec<i32> {
        if frame_step <= 0 || frame_end < frame_start {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut f = frame_start;
        while f <= frame_end {
            if !self.frames.contains_key(&f) {
                out.push(f);
            }
            f += frame_step;
        }
        out
    }

    /// Serializes to the `AETHBAKE1` bundle (LE: magic, u32 count,
    /// per frame i32 + u64 hash + u32 len + payload).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::new();
        out.extend_from_slice(b"AETHBAKE1");
        out.extend_from_slice(&(self.frames.len() as u32).to_le_bytes());
        for fr in self.frames.values() {
            out.extend_from_slice(&fr.frame.to_le_bytes());
            out.extend_from_slice(&fr.hash.to_le_bytes());
            out.extend_from_slice(&(fr.payload.len() as u32).to_le_bytes());
            out.extend_from_slice(&fr.payload);
        }
        out
    }

    /// Parses an `AETHBAKE1` bundle, verifying every hash.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        fn take<'a>(bytes: &'a [u8], pos: &mut usize, n: usize, what: &str) -> Result<&'a [u8], String> {
            if *pos + n > bytes.len() {
                return Err(format!("[CHECK] bake bundle truncated at {what}"));
            }
            let s = &bytes[*pos..*pos + n];
            *pos += n;
            Ok(s)
        }
        if bytes.len() < 13 || &bytes[0..9] != b"AETHBAKE1" {
            return Err("[CHECK] not an AETHBAKE1 bake bundle".into());
        }
        let mut pos = 9usize;
        let count = u32::from_le_bytes(take(bytes, &mut pos, 4, "count")?.try_into().unwrap());
        let mut frames = BTreeMap::new();
        for i in 0..count {
            let frame = i32::from_le_bytes(take(bytes, &mut pos, 4, "frame")?.try_into().unwrap());
            let hash = u64::from_le_bytes(take(bytes, &mut pos, 8, "hash")?.try_into().unwrap());
            let len = u32::from_le_bytes(take(bytes, &mut pos, 4, "len")?.try_into().unwrap()) as usize;
            let payload = take(bytes, &mut pos, len, "payload")?.to_vec();
            if crate::linked_datablocks::fnv1a64(&payload) != hash {
                return Err(format!("[CHECK] bake frame {frame} (entry {i}) hash mismatch"));
            }
            if frames.insert(frame, BakeFrame { frame, hash, payload }).is_some() {
                return Err(format!("[CHECK] bake bundle duplicate frame {frame}"));
            }
        }
        Ok(Self { frames })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viseme_generation_rules() {
        // Direct mapping checks.
        assert_eq!(viseme_for_word("hello", None), "E");
        assert_eq!(viseme_for_word("moon", None), "M");
        assert_eq!(viseme_for_word("fish", None), "F");
        assert_eq!(viseme_for_word("about", None), "A");
        assert_eq!(viseme_for_word("xyz", None), "I", "y counts as I vowel in v1");
        assert_eq!(viseme_for_word("cdfg", None), "rest");
        assert_eq!(viseme_for_word("whatever", Some("OW")), "O");
        assert_eq!(viseme_for_word("whatever", Some("B")), "M");

        let json = r#"{"words":[
            {"word":"hello","start":0.0,"end":0.4},
            {"word":"moon","start":1.0,"end":1.4},
            {"word":"fish","start":1.5,"end":1.9}
        ]}"#;
        let track = viseme_track_from_words_json(json, 0.5).unwrap();
        let at = |t: f32| track.iter().find(|(tt, _, _)| (*tt - t).abs() < 1e-6).cloned();
        assert_eq!(at(0.0).unwrap().1, "E");
        assert_eq!(at(0.4).unwrap().1, "rest", "silence gap rest");
        // Coarticulation midpoint of the 0.4..1.0 gap anticipates M.
        let mid = at(0.7).unwrap();
        assert_eq!(mid.1, "M");
        assert!((mid.2 - 0.5).abs() < 1e-6);
        // Pre-plosive M closure 0.04 before moon + full M at start.
        assert_eq!(at(0.96).unwrap().1, "M");
        assert_eq!(at(1.0).unwrap().1, "M");
        assert_eq!(at(1.5).unwrap().1, "F");
        // Track is time-sorted.
        assert!(track.windows(2).all(|w| w[0].0 <= w[1].0));
        // Invalid inputs.
        assert!(visemes_from_words(&[], 1.5).is_err());
        assert!(parse_words_json(r#"[{"word":"x","start":2.0,"end":1.0}]"#).is_err());
        assert!(parse_words_json("nope").is_err());
    }

    #[test]
    fn blink_saccade_determinism() {
        let a = blink_times(30.0, 42);
        let b = blink_times(30.0, 42);
        assert_eq!(a, b, "same seed -> same blinks");
        assert_ne!(a, blink_times(30.0, 7));
        assert!(a.windows(2).all(|w| w[1] > w[0]));
        assert!(a.iter().all(|t| *t > 0.0 && *t < 30.0));
        assert_eq!(blink_intervals(30.0, 42).len(), a.len());
        let s1 = saccade_offsets(9, 4, 2.0);
        let s2 = saccade_offsets(9, 4, 2.0);
        assert_eq!(s1, s2);
        assert!(s1.iter().all(|(_, d)| d[0].abs() <= 2.0 && d[1].abs() <= 2.0));
        assert!(blink_times(0.0, 1).is_empty());
    }

    #[test]
    fn bake_lock_roundtrip_verify_resume() {
        let provider = |f: i32| Ok(format!("frame-{f}").into_bytes());
        let lock = BakeLock::bake(0, 4, 2, provider).unwrap();
        assert_eq!(lock.frames.len(), 3);
        assert!(lock.verify_frame(2, b"frame-2").unwrap());
        assert!(!lock.verify_frame(2, b"frame-3").unwrap());
        assert!(lock.verify_frame(2, b"tampered").is_ok());
        assert!(lock.verify_frame(99, b"x").is_err());
        // Bytes round-trip.
        let bytes = lock.to_bytes();
        let back = BakeLock::from_bytes(&bytes).unwrap();
        assert_eq!(back, lock);
        let mut corrupt = bytes.clone();
        let last = corrupt.len() - 1;
        corrupt[last] ^= 0xFF;
        assert!(BakeLock::from_bytes(&corrupt).unwrap_err().contains("hash mismatch"));
        // Resume list: step-1 range missing odd frames.
        assert_eq!(lock.missing_frames(0, 4, 1), vec![1, 3]);
        assert_eq!(lock.missing_frames(0, 4, 2), Vec::<i32>::new());
        // Step validation.
        assert!(BakeLock::bake(0, 4, 0, |_f| Ok(Vec::new())).is_err());
        assert!(BakeLock::bake(4, 0, 1, |_f| Ok(Vec::new())).is_err());
    }
}
