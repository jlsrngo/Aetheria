//! Dope Sheet timing engine (kernel K-MOT6): batch retime/shift/snap,
//! hierarchical stagger (overlap & follow-through), cycle-aware endpoint
//! locking, keying sets, and timeline markers (events, beats, word-sync from
//! `.words.json`, camera cuts, pose tags).

use crate::core::interpolation::ScalarKeyframe;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Shifts every key by `delta_s` (may be negative; times stay finite-checked).
pub fn shift_keys(keys: &[ScalarKeyframe], delta_s: f32) -> Result<Vec<ScalarKeyframe>, String> {
    if !delta_s.is_finite() {
        return Err("[CHECK] shift_keys delta must be finite".into());
    }
    Ok(keys
        .iter()
        .map(|k| {
            let mut nk = k.clone();
            nk.t += delta_s;
            if let Some(hl) = nk.handle_left {
                nk.handle_left = Some([hl[0] + delta_s, hl[1]]);
            }
            if let Some(hr) = nk.handle_right {
                nk.handle_right = Some([hr[0] + delta_s, hr[1]]);
            }
            nk
        })
        .collect())
}

/// Scales key times inside `[window.0, window.1]` around `pivot_t` by `scale`
/// (keys outside the window are untouched). Handles move with their keys.
pub fn retime_range_keys(
    keys: &[ScalarKeyframe],
    window: (f32, f32),
    pivot_t: f32,
    scale: f32,
) -> Result<Vec<ScalarKeyframe>, String> {
    if !scale.is_finite() || scale <= 0.0 {
        return Err(format!("[CHECK] retime scale must be finite and > 0 (got {scale})"));
    }
    if !window.0.is_finite() || !window.1.is_finite() || window.1 < window.0 || !pivot_t.is_finite() {
        return Err("[CHECK] retime_range requires finite window (lo <= hi) and pivot".into());
    }
    let map_t = |t: f32| -> f32 {
        if t >= window.0 && t <= window.1 {
            pivot_t + (t - pivot_t) * scale
        } else {
            t
        }
    };
    Ok(keys
        .iter()
        .map(|k| {
            let mut nk = k.clone();
            nk.t = map_t(k.t);
            if let Some(hl) = nk.handle_left {
                nk.handle_left = Some([map_t(hl[0]), hl[1]]);
            }
            if let Some(hr) = nk.handle_right {
                nk.handle_right = Some([map_t(hr[0]), hr[1]]);
            }
            nk
        })
        .collect())
}

/// Snaps key (and handle) times to the frame grid at `fps`.
pub fn snap_keys_to_frame(keys: &[ScalarKeyframe], fps: f32) -> Result<Vec<ScalarKeyframe>, String> {
    if !fps.is_finite() || fps <= 0.0 {
        return Err("[CHECK] snap_keys_to_frame fps must be finite and > 0".into());
    }
    let snap = |t: f32| (t * fps).round() / fps;
    Ok(keys
        .iter()
        .map(|k| {
            let mut nk = k.clone();
            nk.t = snap(k.t);
            if let Some(hl) = nk.handle_left {
                nk.handle_left = Some([snap(hl[0]), hl[1]]);
            }
            if let Some(hr) = nk.handle_right {
                nk.handle_right = Some([snap(hr[0]), hr[1]]);
            }
            nk
        })
        .collect())
}

/// Staggers channel tracks along an ordered bone chain: channels whose target
/// path contains the `i`-th chain name shift by `i * delay_per_level_s`, so a
/// wave of motion travels base → tip (follow-through/overlap in one call).
pub fn stagger_channels(
    channels: &BTreeMap<String, Vec<ScalarKeyframe>>,
    chain_ordered: &[String],
    delay_per_level_s: f32,
) -> Result<BTreeMap<String, Vec<ScalarKeyframe>>, String> {
    if !delay_per_level_s.is_finite() {
        return Err("[CHECK] stagger delay must be finite".into());
    }
    let mut out = BTreeMap::new();
    for (path, keys) in channels {
        let level = chain_ordered
            .iter()
            .position(|bone| path.contains(bone.as_str()))
            .unwrap_or(usize::MAX);
        let shifted = if level == usize::MAX {
            keys.clone()
        } else {
            shift_keys(keys, level as f32 * delay_per_level_s)?
        };
        out.insert(path.clone(), shifted);
    }
    Ok(out)
}

/// Cycle-aware endpoint locking: forces the last key's value onto the first
/// key's value and mirrors the first key's right-handle offset onto the last
/// key's left handle, so a looping segment closes without a value jump.
/// (Blender `INSERTKEY_CYCLE_AWARE` endpoint intent, applied as a post-op.)
pub fn cycle_aware_lock(keys: &[ScalarKeyframe]) -> Vec<ScalarKeyframe> {
    let mut out = keys.to_vec();
    if out.len() < 2 {
        return out;
    }
    let first = out[0].clone();
    let n = out.len();
    out[n - 1].value = first.value;
    if let Some(hr) = first.handle_right {
        let dt = hr[0] - first.t;
        let dv = hr[1] - first.value;
        out[n - 1].handle_left = Some([out[n - 1].t - dt, out[n - 1].value - dv]);
    }
    out
}

/// A Blender-style Keying Set: which channels `includes` for auto-keying
/// presets. Match by prefix (e.g. `"bone:"`) and/or path suffix fragments.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct KeyingSet {
    pub name: String,
    pub include_prefixes: Vec<String>,
    pub include_fragments: Vec<String>,
}

impl KeyingSet {
    pub fn includes(&self, target_path: &str) -> bool {
        if !self.include_prefixes.is_empty()
            && self.include_prefixes.iter().any(|p| target_path.starts_with(p.as_str()))
        {
            return true;
        }
        if !self.include_fragments.is_empty()
            && self
                .include_fragments
                .iter()
                .any(|f| target_path.contains(f.as_str()))
        {
            return true;
        }
        self.include_prefixes.is_empty() && self.include_fragments.is_empty()
    }

    fn frags(name: &str, frags: &[&str]) -> Self {
        Self {
            name: name.into(),
            include_prefixes: Vec::new(),
            include_fragments: frags.iter().map(|s| s.to_string()).collect(),
        }
    }

    /// Blender built-in keying sets.
    pub fn builtin(name: &str) -> Option<Self> {
        match name {
            "Loc" => Some(Self::frags("Loc", &["/loc.", "pos.", "/pos."])),
            "Rot" => Some(Self::frags("Rot", &["/rot.", "rot.", "yaw", "pitch", "roll"])),
            "Scale" => Some(Self::frags("Scale", &["/scale", ".scale", "scale."])),
            "LocRotScale" => Some(Self::frags(
                "LocRotScale",
                &["/loc.", "/rot.", "/scale", "pos.", ".scale"],
            )),
            "Available" => Some(Self {
                name: "Available".into(),
                include_prefixes: Vec::new(),
                include_fragments: Vec::new(),
            }),
            "WholeCharacter" => Some(Self {
                name: "WholeCharacter".into(),
                include_prefixes: vec!["bone:".into(), "rig:".into()],
                include_fragments: Vec::new(),
            }),
            _ => None,
        }
    }

    pub fn builtin_names() -> [&'static str; 6] {
        ["Loc", "Rot", "Scale", "LocRotScale", "Available", "WholeCharacter"]
    }
}

/// Timeline marker flavour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MarkerKind {
    #[default]
    Event,
    Beat,
    WordSync,
    CameraCut,
    PoseTag,
}

/// A timeline marker (events, beats, word-sync points, camera cuts, poses).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineMarker {
    pub time_s: f32,
    pub name: String,
    #[serde(default)]
    pub kind: MarkerKind,
    /// Camera id for `CameraCut` markers.
    #[serde(default)]
    pub camera_id: Option<String>,
}

impl TimelineMarker {
    pub fn new(time_s: f32, name: impl Into<String>) -> Self {
        Self {
            time_s,
            name: name.into(),
            kind: MarkerKind::Event,
            camera_id: None,
        }
    }

    pub fn camera_cut(time_s: f32, camera_id: impl Into<String>) -> Self {
        let camera_id = camera_id.into();
        Self {
            time_s,
            name: format!("cut:{}", camera_id),
            kind: MarkerKind::CameraCut,
            camera_id: Some(camera_id),
        }
    }
}

/// Builds `WordSync` markers from a `.words.json` document
/// (`[{ "word": "...", "start": f32, "end": f32 }]` as produced by `core/audio`).
pub fn markers_from_words_json(words_json: &str) -> Result<Vec<TimelineMarker>, String> {
    let value: serde_json::Value =
        serde_json::from_str(words_json).map_err(|e| format!("[CHECK] words.json parse error: {e}"))?;
    let arr = value
        .as_array()
        .ok_or_else(|| "[CHECK] words.json must be a JSON array of {word,start,end} objects".to_string())?;
    let mut out = Vec::with_capacity(arr.len());
    for (i, item) in arr.iter().enumerate() {
        let start = item
            .get("start")
            .and_then(|v| v.as_f64())
            .ok_or_else(|| format!("[CHECK] words.json[{i}] missing numeric 'start'"))?;
        let word = item.get("word").and_then(|v| v.as_str()).unwrap_or("");
        out.push(TimelineMarker {
            time_s: start as f32,
            name: word.to_string(),
            kind: MarkerKind::WordSync,
            camera_id: None,
        });
    }
    out.sort_by(|a, b| a.time_s.total_cmp(&b.time_s));
    Ok(out)
}

/// Active camera id at `time_s` from `CameraCut` markers (last cut at or
/// before `time_s`; falls back to `fallback` before the first cut).
pub fn active_camera_at(markers: &[TimelineMarker], time_s: f32, fallback: &str) -> String {
    let mut active = fallback.to_string();
    for m in markers {
        if m.kind == MarkerKind::CameraCut && m.time_s <= time_s {
            if let Some(cam) = &m.camera_id {
                active = cam.clone();
            }
        }
    }
    active
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::interpolation::InterpMode;

    fn lin(t: f32, v: f32) -> ScalarKeyframe {
        let mut k = ScalarKeyframe::new(t, v);
        k.interpolation = Some(InterpMode::Linear);
        k
    }

    #[test]
    fn kmot6_retime_shift_snap_stagger_cycleaware_keying_markers() {
        let keys = vec![lin(0.0, 0.0), lin(1.0, 5.0), lin(3.0, 9.0)];

        // Shift + handles follow.
        let mut kh = lin(0.0, 0.0);
        kh.handle_right = Some([0.5, 2.0]);
        let shifted = shift_keys(&[kh], 2.0).unwrap();
        assert_eq!(shifted[0].t, 2.0);
        assert_eq!(shifted[0].handle_right, Some([2.5, 2.0]));

        // Retime inside window [0,2] around pivot 0 by 2x: t=1 -> 2; t=3 untouched.
        let retimed = retime_range_keys(&keys, (0.0, 2.0), 0.0, 2.0).unwrap();
        assert_eq!(retimed[1].t, 2.0);
        assert_eq!(retimed[2].t, 3.0);
        assert!(retime_range_keys(&keys, (0.0, 1.0), 0.0, 0.0).is_err());

        // Snap to 24fps grid.
        let snapped = snap_keys_to_frame(&[lin(0.051, 1.0)], 24.0).unwrap();
        assert!((snapped[0].t - (1.0f32 / 24.0)).abs() < 1e-6, "t={}", snapped[0].t);

        // Stagger: tail chain level offsets grow base -> tip.
        let mut channels: BTreeMap<String, Vec<ScalarKeyframe>> = BTreeMap::new();
        channels.insert("bone:tail_0/loc.x".into(), vec![lin(0.0, 0.0)]);
        channels.insert("bone:tail_2/loc.x".into(), vec![lin(0.0, 0.0)]);
        channels.insert("bone:tail_4/loc.x".into(), vec![lin(0.0, 0.0)]);
        channels.insert("bone:head/loc.x".into(), vec![lin(0.0, 0.0)]);
        let chain: Vec<String> = (0..5).map(|i| format!("tail_{i}")).collect();
        let staggered = stagger_channels(&channels, &chain, 0.2).unwrap();
        assert_eq!(staggered["bone:tail_0/loc.x"][0].t, 0.0);
        assert!((staggered["bone:tail_2/loc.x"][0].t - 0.4).abs() < 1e-6);
        assert!((staggered["bone:tail_4/loc.x"][0].t - 0.8).abs() < 1e-6);
        assert_eq!(staggered["bone:head/loc.x"][0].t, 0.0);

        // Cycle-aware: endpoints share value, handle offset mirrored.
        let mut first = lin(0.0, 3.0);
        first.handle_right = Some([0.4, 5.0]);
        let looped = cycle_aware_lock(&[first, lin(1.0, 9.0), lin(2.0, -4.0)]);
        assert_eq!(looped[2].value, 3.0);
        assert_eq!(looped[2].handle_left, Some([1.6, 1.0]));

        // Keying sets.
        let loc = KeyingSet::builtin("Loc").unwrap();
        assert!(loc.includes("bone:HandR/loc.x"));
        assert!(!loc.includes("bone:HandR/rot.z"));
        let whole = KeyingSet::builtin("WholeCharacter").unwrap();
        assert!(whole.includes("rig:ctrl/IK_FK"));
        assert!(!whole.includes("mat:cloth/roughness"));
        let avail = KeyingSet::builtin("Available").unwrap();
        assert!(avail.includes("anything/at.all"));
        assert!(KeyingSet::builtin("Nope").is_none());

        // Word-sync markers from .words.json + camera cuts.
        let words = r#"[{"word":"Halo","start":0.4,"end":0.65},{"word":"Dunia","start":1.85,"end":2.15}]"#;
        let markers = markers_from_words_json(words).unwrap();
        assert_eq!(markers.len(), 2);
        assert_eq!(markers[0].kind, MarkerKind::WordSync);
        assert!((markers[1].time_s - 1.85).abs() < 1e-6);
        assert_eq!(markers[1].name, "Dunia");
        assert!(markers_from_words_json("{}").is_err());

        let cuts = vec![
            TimelineMarker::camera_cut(0.0, "wide"),
            TimelineMarker::camera_cut(2.0, "close"),
        ];
        assert_eq!(active_camera_at(&cuts, 1.0, "wide"), "wide");
        assert_eq!(active_camera_at(&cuts, 2.5, "wide"), "close");
        assert_eq!(active_camera_at(&cuts, -1.0, "wide"), "wide");
    }
}
