//! Tolerant reader, closed-vocab normalizer, RFC 6902 patch suggestions,
//! deterministic motion `digest`, and compact `describe {topic}` generators (Prompt 23 M3).

use crate::catalog_meta::CatalogMeta;
use crate::channel_motion::{
    ChannelFollowSpec, ChannelMotionDoc, ChannelOscSpec, ChannelRateSpec, ChannelTrack,
};
use crate::character_def::CharacterCatalog;
use crate::control_channels::ControlChannels;
use crate::control_rig::{ArmControl, ControlRigKeyframe, LegControl};
use crate::motion_library::MotionLibrary;
use crate::recipe::RecipeCatalog;
use crate::scene::RigScene;
use crate::schema::{
    ActorSpec, BeatIntentSpec, CameraBeat, PropSpec, RigFilmSpec, StageSpec, StyleOverride,
    TimelineBeat,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_DIGEST_BYTES: usize = 1536;
pub const MAX_DESCRIBE_TOPIC_BYTES: usize = 2048;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rfc6902Op {
    pub op: String,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedbackSuggestion {
    pub code: String,
    pub path: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch: Option<Vec<Rfc6902Op>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TolerantInspection {
    pub normalized_doc: Value,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unknown_keys: Vec<FeedbackSuggestion>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub normalized: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suggestions: Vec<FeedbackSuggestion>,
}

pub fn snake_to_camel(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut cap_next = false;
    for ch in s.chars() {
        if ch == '_' {
            cap_next = true;
        } else if cap_next {
            out.push(ch.to_ascii_uppercase());
            cap_next = false;
        } else {
            out.push(ch);
        }
    }
    out
}

pub fn levenshtein(a: &str, b: &str) -> usize {
    let av: Vec<char> = a.chars().collect();
    let bv: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=bv.len()).collect();
    let mut cur = vec![0usize; bv.len() + 1];
    for (i, &ac) in av.iter().enumerate() {
        cur[0] = i + 1;
        for (j, &bc) in bv.iter().enumerate() {
            let cost = usize::from(ac != bc);
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[bv.len()]
}

pub fn closest_candidates<'a>(
    query: &str,
    valid: impl IntoIterator<Item = &'a str>,
    limit: usize,
) -> Vec<String> {
    let q_low = query.to_ascii_lowercase();
    let mut scored: Vec<(usize, usize, &str)> = valid
        .into_iter()
        .map(|cand| {
            let d_ci = levenshtein(&q_low, &cand.to_ascii_lowercase());
            let d_exact = levenshtein(query, cand);
            (d_ci, d_exact, cand)
        })
        .collect();
    scored.sort_by(|x, y| x.0.cmp(&y.0).then(x.1.cmp(&y.1)).then(x.2.cmp(y.2)));
    let max_dist = (query.chars().count() / 2).clamp(2, 6);
    scored
        .into_iter()
        .filter(|(d, _, _)| *d <= max_dist)
        .take(limit)
        .map(|(_, _, c)| c.to_string())
        .collect()
}

/// Derives allowed JSON keys directly via `serde_json::to_value` of the actual Rust struct.
pub fn derive_struct_keys<T: Serialize>(
    sample: &T,
    extra_populated_aliases: &[&str],
) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    if let Ok(Value::Object(map)) = serde_json::to_value(sample) {
        for k in map.keys() {
            keys.insert(k.clone());
            keys.insert(snake_to_camel(k));
        }
    }
    for &al in extra_populated_aliases {
        keys.insert(al.to_string());
    }
    keys
}

pub struct SchemaKeyTables {
    pub film: BTreeSet<String>,
    pub film_numeric: BTreeSet<String>,
    pub stage: BTreeSet<String>,
    pub prop: BTreeSet<String>,
    pub actor: BTreeSet<String>,
    pub style_override: BTreeSet<String>,
    pub timeline_beat: BTreeSet<String>,
    pub beat_intent: BTreeSet<String>,
    pub camera_beat: BTreeSet<String>,
    pub control_rig_key: BTreeSet<String>,
    pub arm_ctrl: BTreeSet<String>,
    pub leg_ctrl: BTreeSet<String>,
    pub channel_doc: BTreeSet<String>,
    pub channel_track: BTreeSet<String>,
    pub channel_rate: BTreeSet<String>,
    pub channel_follow: BTreeSet<String>,
    pub channel_osc: BTreeSet<String>,
}

impl SchemaKeyTables {
    pub fn build() -> Self {
        let ch_doc = ChannelMotionDoc {
            version: 1,
            id: String::new(),
            duration: 1.0,
            looping: false,
            layer_mode: Some(String::new()),
            custom_channels: vec![],
            tracks: vec![],
            events: vec![],
        };
        let ch_tr = ChannelTrack {
            ch: String::new(),
            keys: Some(vec![]),
            rate: Some(ChannelRateSpec {
                from: 0.0,
                keys: vec![],
            }),
            follow: Some(ChannelFollowSpec {
                of: String::new(),
                lag_sec: 0.0,
                gain: 1.0,
            }),
            osc: vec![],
        };
        let ch_rate = ChannelRateSpec {
            from: 0.0,
            keys: vec![],
        };
        let ch_follow = ChannelFollowSpec {
            of: String::new(),
            lag_sec: 0.0,
            gain: 1.0,
        };
        let ch_osc = ChannelOscSpec {
            amp: 0.0,
            hz: 1.0,
            phase: 0.0,
            env: Some(vec![]),
        };

        let sample_film = RigFilmSpec {
            anime_stepped_fps: Some(12),
            painterly_strength: Some(0.0),
            ..Default::default()
        };
        let mut film_numeric = BTreeSet::new();
        if let Ok(Value::Object(fm)) = serde_json::to_value(&sample_film) {
            for (k, v) in fm {
                if v.is_number() {
                    film_numeric.insert(k.clone());
                    film_numeric.insert(snake_to_camel(&k));
                }
            }
        }
        Self {
            film: derive_struct_keys(&sample_film, &[]),
            film_numeric,
            stage: derive_struct_keys(&StageSpec::default(), &[]),
            prop: derive_struct_keys(&PropSpec::default(), &[]),
            actor: derive_struct_keys(&ActorSpec::default(), &[]),
            style_override: derive_struct_keys(&StyleOverride::default(), &[]),
            timeline_beat: derive_struct_keys(&TimelineBeat::default(), &[]),
            beat_intent: derive_struct_keys(&BeatIntentSpec::default(), &["start_sec"]),
            camera_beat: derive_struct_keys(&CameraBeat::default(), &[]),
            control_rig_key: derive_struct_keys(&ControlRigKeyframe::default(), &[]),
            arm_ctrl: derive_struct_keys(&ArmControl::default(), &[]),
            leg_ctrl: derive_struct_keys(&LegControl::default(), &[]),
            channel_doc: derive_struct_keys(
                &ch_doc,
                &["loop", "layerMode", "customChannels", "custom_channels"],
            ),
            channel_track: derive_struct_keys(&ch_tr, &[]),
            channel_rate: derive_struct_keys(&ch_rate, &[]),
            channel_follow: derive_struct_keys(&ch_follow, &["lag_sec"]),
            channel_osc: derive_struct_keys(&ch_osc, &[]),
        }
    }
}

fn check_unknown_obj_keys(
    obj: &Map<String, Value>,
    known: &BTreeSet<String>,
    base_path: &str,
    out_unknown: &mut Vec<FeedbackSuggestion>,
) {
    let valid_slice: Vec<&str> = known.iter().map(String::as_str).collect();
    for (k, v) in obj {
        if !known.contains(k) {
            let p = format!("{base_path}/{k}");
            let cands = closest_candidates(k, valid_slice.iter().copied(), 3);
            let patch = cands.first().map(|best| {
                let good_p = format!("{base_path}/{best}");
                vec![
                    Rfc6902Op {
                        op: "add".into(),
                        path: good_p,
                        value: Some(v.clone()),
                    },
                    Rfc6902Op {
                        op: "remove".into(),
                        path: p.clone(),
                        value: None,
                    },
                ]
            });
            let msg = if cands.is_empty() {
                format!("[PERIKSA] Kunci tak dikenal '{p}'")
            } else {
                format!(
                    "[PERIKSA] Kunci tak dikenal '{p}' (maksud: {})",
                    cands.join(", ")
                )
            };
            out_unknown.push(FeedbackSuggestion {
                code: "UNKNOWN_KEY".into(),
                path: p,
                message: msg,
                candidates: cands,
                patch,
            });
        }
    }
}

fn normalize_closed_str(
    slot: &mut Value,
    valid: &[&str],
    path: &str,
    normalized: &mut Vec<String>,
    suggestions: &mut Vec<FeedbackSuggestion>,
    field_label: &str,
) {
    let Some(raw) = slot.as_str() else { return };
    let trimmed = raw.trim();
    if valid.iter().any(|&v| v == trimmed) {
        if trimmed != raw {
            normalized.push(format!("{path}: \"{raw}\" -> \"{trimmed}\""));
            *slot = Value::String(trimmed.to_string());
        }
        return;
    }
    if let Some(&exact_ci) = valid.iter().find(|&&v| v.eq_ignore_ascii_case(trimmed)) {
        normalized.push(format!("{path}: \"{raw}\" -> \"{exact_ci}\""));
        *slot = Value::String(exact_ci.to_string());
    } else {
        let cands = closest_candidates(trimmed, valid.iter().copied(), 3);
        let patch = cands.first().map(|b| {
            vec![Rfc6902Op {
                op: "replace".into(),
                path: path.into(),
                value: Some(Value::String(b.clone())),
            }]
        });
        suggestions.push(FeedbackSuggestion {
            code: "INVALID_VOCAB".into(),
            path: path.into(),
            message: format!(
                "[PERIKSA] Nilai {field_label} '{trimmed}' tidak dikenal (valid: [{}])",
                valid.join(", ")
            ),
            candidates: cands,
            patch,
        });
    }
}

fn normalize_str_number(slot: &mut Value, path: &str, normalized: &mut Vec<String>) {
    if let Some(s) = slot.as_str() {
        let trimmed = s.trim();
        if let Ok(u) = trimmed.parse::<u64>() {
            normalized.push(format!("{path}: \"{s}\" -> {u}"));
            *slot = json!(u);
        } else if let Ok(n) = trimmed.parse::<f64>() {
            if n.is_finite() {
                normalized.push(format!("{path}: \"{s}\" -> {n}"));
                *slot = json!(n);
            }
        }
    }
}

/// Applies RFC 6902 (`add` / `replace` / `remove`) operations to a JSON Value without mutating files on disk.
pub fn apply_rfc6902_patch(doc: &mut Value, ops: &[Rfc6902Op]) -> Result<(), String> {
    for op in ops {
        let ptr = op.path.trim();
        if !ptr.starts_with('/') {
            return Err(format!("JSON Pointer tidak valid: '{}'", op.path));
        }
        let tokens: Vec<String> = ptr[1..]
            .split('/')
            .map(|t| t.replace("~1", "/").replace("~0", "~"))
            .collect();
        if tokens.is_empty() {
            return Err("Path root tidak didukung".into());
        }
        let (parents, leaf) = tokens.split_at(tokens.len() - 1);
        let mut cur = doc as &mut Value;
        for tok in parents {
            cur = match cur {
                Value::Object(m) => m.entry(tok.clone()).or_insert_with(|| json!({})),
                Value::Array(arr) => {
                    let idx: usize = tok
                        .parse()
                        .map_err(|_| format!("Indeks array invalid '{}'", tok))?;
                    arr.get_mut(idx)
                        .ok_or_else(|| format!("Indeks {idx} di luar batas"))?
                }
                _ => return Err(format!("Parent bukan objek/array sebelum '{tok}'")),
            };
        }
        let key = &leaf[0];
        match op.op.as_str() {
            "replace" => match cur {
                Value::Object(m) => {
                    let v = op.value.clone().ok_or("replace butuh value")?;
                    m.insert(key.clone(), v);
                }
                Value::Array(arr) => {
                    let idx: usize = key.parse().map_err(|_| format!("Indeks invalid '{key}'"))?;
                    let slot = arr.get_mut(idx).ok_or("Indeks replace di luar batas")?;
                    *slot = op.value.clone().ok_or("replace butuh value")?;
                }
                _ => return Err("Target replace bukan container".into()),
            },
            "add" => match cur {
                Value::Object(m) => {
                    m.insert(key.clone(), op.value.clone().ok_or("add butuh value")?);
                }
                Value::Array(arr) => {
                    let val = op.value.clone().ok_or("add butuh value")?;
                    if key == "-" {
                        arr.push(val);
                    } else {
                        let idx: usize = key
                            .parse()
                            .map_err(|_| format!("Indeks add invalid '{key}'"))?;
                        if idx > arr.len() {
                            return Err("Indeks add di luar batas".into());
                        }
                        arr.insert(idx, val);
                    }
                }
                _ => return Err("Target add bukan container".into()),
            },
            "remove" => match cur {
                Value::Object(m) => {
                    m.remove(key);
                }
                Value::Array(arr) => {
                    let idx: usize = key
                        .parse()
                        .map_err(|_| format!("Indeks remove invalid '{key}'"))?;
                    if idx < arr.len() {
                        arr.remove(idx);
                    }
                }
                _ => return Err("Target remove bukan container".into()),
            },
            other => return Err(format!("Op RFC 6902 tidak didukung: '{other}'")),
        }
    }
    Ok(())
}

#[path = "intent_inspect.rs"]
mod intent_inspect;
pub use intent_inspect::inspect_rig_film_raw;

/// Deterministic plain-fact digest (`<= 1.5 KiB`) summarizing beat structure, resolved recipe parameters,
/// active windows, nearest registry anchor labels, and non-fatal warnings — free of aesthetic judgments.
pub fn build_scene_digest(scene: &RigScene) -> String {
    let reg = ControlChannels::load_embedded();
    let recipes = RecipeCatalog::load_embedded();
    let mut lines: Vec<String> = Vec::new();
    lines.push(format!(
        "scene dur={:.2}s fps={} actors={}",
        scene.spec.duration_sec(),
        scene.spec.fps,
        scene.spec.actors.len()
    ));
    for (bi, beat) in scene.spec.timeline.iter().enumerate() {
        let dur = (beat.t[1] - beat.t[0]).max(0.0);
        let mut head = format!(
            "beat[{bi}] {:.2}..{:.2}s {}",
            beat.t[0], beat.t[1], beat.actor
        );
        if let Some(ref yto) = beat.yaw_to {
            head.push_str(&format!(" yawTo={yto:.0}deg"));
        }
        if let Some(ref mt) = beat.move_to {
            head.push_str(&format!(" moveTo=[{:.2},{:.2},{:.2}]", mt[0], mt[1], mt[2]));
        }
        if let Some(ref ft) = beat.focus_target {
            head.push_str(&format!(" focus={ft}"));
        }
        if let Some(ref rp) = beat.reach_prop {
            head.push_str(&format!(
                " reach={rp}({})",
                beat.reach_hand.as_deref().unwrap_or("right")
            ));
        }
        if let Some(ref mc) = beat.motion_clip {
            head.push_str(&format!(" clip={mc}"));
        }
        lines.push(head);
        for item in &beat.intent {
            let start = item.start_sec.unwrap_or(0.0);
            if let Some(rdef) = recipes.get(item.recipe.trim()) {
                if let Ok(outcome) = rdef.compile(item.params.as_ref(), dur, start, reg) {
                    let pstr: Vec<String> = outcome
                        .resolved_params
                        .iter()
                        .map(|(k, v)| format!("{k}={v}"))
                        .collect();
                    let mut peaks = Vec::new();
                    for ti in 0..outcome.compiled.track_count() {
                        let (cid, _, _, _) = outcome.compiled.track_meta(ti);
                        let (mut min_v, mut max_v) = (f32::INFINITY, f32::NEG_INFINITY);
                        for k in 0..=16 {
                            let st = outcome.compiled.doc.duration * (k as f32 / 16.0);
                            let (_, v) = outcome.compiled.eval_track_raw_and_clean(ti, st);
                            min_v = min_v.min(v);
                            max_v = max_v.max(v);
                        }
                        if let Ok(ri) = reg.index_of(cid) {
                            if let Some(ch) = reg.get(ri) {
                                let peak =
                                    if (max_v - ch.default).abs() >= (min_v - ch.default).abs() {
                                        max_v
                                    } else {
                                        min_v
                                    };
                                if (peak - ch.default).abs() > 1e-3 {
                                    let anchor_lbl = ch
                                        .anchors
                                        .iter()
                                        .min_by(|a, b| {
                                            (a.v - peak).abs().total_cmp(&(b.v - peak).abs())
                                        })
                                        .map(|a| a.label.as_str())
                                        .unwrap_or("-");
                                    peaks.push(format!("{cid}={peak:.2}({anchor_lbl})"));
                                }
                            }
                        }
                        if peaks.len() >= 3 {
                            break;
                        }
                    }
                    let w0 = beat.t[0] + start;
                    let w1 = (w0 + outcome.compiled.doc.duration).min(beat.t[1]);
                    lines.push(format!(
                        "  {}({}) [{:.2}..{:.2}s] {}",
                        rdef.id,
                        pstr.join(","),
                        w0,
                        w1,
                        peaks.join("; ")
                    ));
                }
            }
        }
    }
    for w in &scene.beat_intent_warnings {
        lines.push(format!("warn: {w}"));
    }
    let mut joined = lines.join("\n");
    if joined.len() > MAX_DIGEST_BYTES {
        joined.truncate(MAX_DIGEST_BYTES - 3);
        joined.push_str("...");
    }
    joined
}

/// Generates compact data-driven `describe {topic}` JSON/text (`<= 2 KiB`) for `"recipes"`, `"channels"`, `"semantics"`, `"errors"`.
pub fn describe_topic_compact(topic: &str) -> Result<Value, String> {
    let t = topic.trim().to_ascii_lowercase();
    let payload = match t.as_str() {
        "recipes" => {
            let cat = RecipeCatalog::load_embedded();
            let list: Vec<Value> = cat
                .recipes
                .iter()
                .map(|r| {
                    let ps: Vec<String> = r
                        .params
                        .iter()
                        .map(|p| match p {
                            crate::recipe::RecipeParamDef::Number {
                                name,
                                min,
                                max,
                                default,
                                ..
                            } => format!("{name}({min}..{max}={default})"),
                            crate::recipe::RecipeParamDef::Choice {
                                name,
                                options,
                                default,
                                ..
                            } => format!("{name}:{}={default}", options.join("|")),
                        })
                        .collect();
                    json!({ "id": r.id, "params": ps })
                })
                .collect();
            json!({ "ok": true, "topic": "recipes", "usage": "timeline[].intent: [{ recipe, params?, startSec? }]", "recipes": list })
        }
        "channels" => {
            let reg = ControlChannels::load_embedded();
            let mut by_grp: BTreeMap<&str, Vec<String>> = BTreeMap::new();
            for ch in &reg.channels {
                by_grp
                    .entry(ch.group.as_str())
                    .or_default()
                    .push(format!("{}[{}..{}{}]", ch.id, ch.min, ch.max, ch.unit));
            }
            json!({ "ok": true, "topic": "channels", "groups": by_grp, "discrete": &reg.discrete_channels })
        }
        "semantics" => json!({
            "ok": true, "topic": "semantics",
            "beatFields": ["t[t0,t1]", "actor", "base", "yaw", "yawTo", "moveTo", "pathPoints", "focusTarget", "reachProp", "reachHand(left|right|both)", "handPose", "ease", "motionClip(*.motion.json|*.channel.json)", "intent[]"],
            "rules": ["focusTarget accepts prop or actor id", "intent runs overlay in beat-local time before focusTarget/reachProp"]
        }),
        "errors" => json!({
            "ok": true, "topic": "errors",
            "policy": ["No silent fallback on unknown IDs ([PERIKSA])", "Closed vocabs normalize into normalized[] without rewriting files", "Apply suggestions[].patch (RFC 6902) directly when present"]
        }),
        other => {
            let _ = other;
            return Err(format!("[PERIKSA] Topik describe '{topic}' tidak dikenal (nilai valid: [recipes, channels, semantics, errors])"));
        }
    };
    let bytes = serde_json::to_string(&payload).map_or(0, |s| s.len());
    if bytes > MAX_DESCRIBE_TOPIC_BYTES {
        return Err(format!(
            "[PERIKSA] Topik '{topic}' melebihi batas {MAX_DESCRIBE_TOPIC_BYTES} B ({bytes} B)"
        ));
    }
    Ok(payload)
}

#[cfg(test)]
#[path = "intent_feedback_tests.rs"]
mod tests;
