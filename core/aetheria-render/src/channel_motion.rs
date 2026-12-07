//! Stateless numerical channel motion documents (`*.channel.json`, Prompt 22 M2).
//!
//! Drives named channels from `control_channels.json` using up to one base source per track
//! (`keys`, closed-form piecewise-linear `rate`, or lagged `follow`) plus additive `osc`
//! sinusoids with linear `env` envelopes, and discrete step `events`.

use crate::channel_motion_parse::validate_tv_series;
use crate::control_channels::ControlChannels;
use crate::control_rig::{solve_control_rig_pose, ControlRigPose, CHANNEL_ACCESSOR_IDS};
use crate::custom_bone_channels::{
    apply_bone_channel_euler_deltas, compile_custom_bone_channels, sanitize_bounds_value,
    ChannelBounds, CompiledBoneChannel, CustomBoneChannelDef,
};
use crate::fcurve::{eval_fcurve_ease, is_valid_fcurve_ease_name, FCURVE_EASE_HINTS};
use crate::hand_rig::HandPose;
use crate::skeleton::{RigProportions, SkeletonPose};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

pub const MAX_CHANNEL_MOTION_BYTES: usize = 16 * 1024;
pub const MIN_CHANNEL_MOTION_DURATION: f32 = 0.05;
pub const MAX_CHANNEL_MOTION_DURATION: f32 = 60.0;
pub const MAX_CHANNEL_TRACKS: usize = 40;
pub const MAX_CHANNEL_KEYS: usize = 64;
pub const MAX_CHANNEL_OSCILLATORS: usize = 3;
pub const MAX_CHANNEL_EVENTS: usize = 64;
pub const MAX_OSC_HZ: f32 = 8.0;
pub const MAX_FOLLOW_LAG_SEC: f32 = 2.0;
pub const MAX_FOLLOW_DEPTH: usize = 3;
pub const MAX_RATE_EXCURSION_MULT: f32 = 8.0;

#[derive(Debug, Clone, PartialEq)]
pub struct ChannelKey {
    pub t: f32,
    pub v: f32,
    pub ease: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TimeValueTuple {
    pub t: f32,
    pub v: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelRateSpec {
    #[serde(default)]
    pub from: f32,
    pub keys: Vec<TimeValueTuple>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelFollowSpec {
    pub of: String,
    #[serde(default, alias = "lag_sec")]
    pub lag_sec: f32,
    #[serde(default = "default_one")]
    pub gain: f32,
}

fn default_one() -> f32 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelOscSpec {
    pub amp: f32,
    pub hz: f32,
    #[serde(default)]
    pub phase: f32,
    #[serde(default)]
    pub env: Option<Vec<TimeValueTuple>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelTrack {
    pub ch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keys: Option<Vec<ChannelKey>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate: Option<ChannelRateSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow: Option<ChannelFollowSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub osc: Vec<ChannelOscSpec>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum EventValue {
    Bool(bool),
    Str(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChannelEvent {
    pub t: f32,
    pub ch: String,
    pub value: EventValue,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelMotionDoc {
    pub version: u32,
    pub id: String,
    pub duration: f32,
    #[serde(rename = "loop", default)]
    pub looping: bool,
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "layerMode")]
    pub layer_mode: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        alias = "custom_channels"
    )]
    pub custom_channels: Vec<CustomBoneChannelDef>,
    pub tracks: Vec<ChannelTrack>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<ChannelEvent>,
}

#[derive(Debug, Clone)]
struct CompiledRate {
    from: f64,
    knots_t: Vec<f64>,
    knots_r: Vec<f64>,
    prefix: Vec<f64>,
}

impl CompiledRate {
    fn build(
        spec: &ChannelRateSpec,
        duration: f32,
        wrap: bool,
        width: f32,
        ti: usize,
    ) -> Result<Self, String> {
        if !spec.from.is_finite() {
            return Err(format!(
                "[PERIKSA] tracks[{ti}].rate.from harus angka finite"
            ));
        }
        validate_tv_series(
            &format!("tracks[{ti}].rate.keys"),
            duration,
            spec.keys.iter().enumerate().map(|(i, k)| (i, k.t, k.v)),
            spec.keys.len(),
            None,
        )?;
        let knots_t: Vec<f64> = spec.keys.iter().map(|k| k.t as f64).collect();
        let knots_r: Vec<f64> = spec.keys.iter().map(|k| k.v as f64).collect();
        let mut prefix = Vec::with_capacity(knots_t.len());
        prefix.push(knots_r[0] * knots_t[0]);
        let mut peak_abs = prefix[0].abs();
        for k in 0..(knots_t.len() - 1) {
            let dt = knots_t[k + 1] - knots_t[k];
            let next_p = prefix[k] + 0.5 * (knots_r[k] + knots_r[k + 1]) * dt;
            if knots_r[k] * knots_r[k + 1] < 0.0 {
                let s_zero = dt * (-knots_r[k] / (knots_r[k + 1] - knots_r[k]));
                peak_abs = peak_abs.max((prefix[k] + 0.5 * knots_r[k] * s_zero).abs());
            }
            peak_abs = peak_abs.max(next_p.abs());
            prefix.push(next_p);
        }
        let tail_dt = (duration as f64 - *knots_t.last().unwrap()).max(0.0);
        peak_abs = peak_abs.max((prefix.last().unwrap() + knots_r.last().unwrap() * tail_dt).abs());
        if !wrap && peak_abs > (width as f64) * (MAX_RATE_EXCURSION_MULT as f64) {
            return Err(format!("[PERIKSA] tracks[{ti}].rate |∫r dt| puncak ({peak_abs:.3}) melebihi batas {MAX_RATE_EXCURSION_MULT}x rentang kanal"));
        }
        Ok(Self {
            from: spec.from as f64,
            knots_t,
            knots_r,
            prefix,
        })
    }

    fn eval(&self, t: f32) -> f32 {
        let tf = (t as f64).max(0.0);
        let m = self.knots_t.len();
        if tf <= self.knots_t[0] {
            return (self.from + self.knots_r[0] * tf) as f32;
        }
        if tf >= self.knots_t[m - 1] {
            return (self.from
                + self.prefix[m - 1]
                + self.knots_r[m - 1] * (tf - self.knots_t[m - 1])) as f32;
        }
        let idx = (0..(m - 1))
            .find(|&i| tf >= self.knots_t[i] && tf <= self.knots_t[i + 1])
            .unwrap_or(0);
        let dt = tf - self.knots_t[idx];
        let span = (self.knots_t[idx + 1] - self.knots_t[idx]).max(1e-9);
        let r_t = self.knots_r[idx] + (self.knots_r[idx + 1] - self.knots_r[idx]) * (dt / span);
        (self.from + self.prefix[idx] + 0.5 * (self.knots_r[idx] + r_t) * dt) as f32
    }
}

#[derive(Debug, Clone)]
enum CompiledBase {
    DefaultVal(f32),
    Keys(Vec<ChannelKey>),
    Rate(CompiledRate),
    Follow {
        of_track: Option<usize>,
        src_default: f32,
        lag_sec: f32,
        gain: f32,
    },
}

#[derive(Debug, Clone, Copy)]
enum TrackBinding {
    Tier1 { slot: usize },
    Tier2 { bone_ch: CompiledBoneChannel },
}

#[derive(Debug, Clone)]
struct CompiledTrack {
    id: String,
    binding: TrackBinding,
    bounds: ChannelBounds,
    base: CompiledBase,
    osc: Vec<ChannelOscSpec>,
}

#[derive(Debug, Clone)]
pub struct CompiledChannelMotion {
    pub doc: ChannelMotionDoc,
    tracks: Vec<CompiledTrack>,
}

fn eval_env(env: &[TimeValueTuple], t: f32) -> f32 {
    if env.is_empty() {
        return 1.0;
    }
    if t <= env[0].t {
        return env[0].v;
    }
    let last = env.len() - 1;
    if t >= env[last].t {
        return env[last].v;
    }
    for i in 0..last {
        if t >= env[i].t && t <= env[i + 1].t {
            let span = (env[i + 1].t - env[i].t).max(1e-6);
            return env[i].v + (env[i + 1].v - env[i].v) * ((t - env[i].t) / span).clamp(0.0, 1.0);
        }
    }
    env[last].v
}

impl ChannelMotionDoc {
    pub fn load_from_file(path: &Path, reg: &ControlChannels) -> Result<Self, String> {
        let meta = std::fs::metadata(path).map_err(|e| {
            format!(
                "[PERIKSA] Gagal membaca metadata channel motion {}: {e}",
                path.display()
            )
        })?;
        if meta.len() as usize > MAX_CHANNEL_MOTION_BYTES {
            return Err(format!("[PERIKSA] Ukuran channel motion {} ({} byte) melebihi batas {MAX_CHANNEL_MOTION_BYTES} byte", path.display(), meta.len()));
        }
        let raw = std::fs::read_to_string(path).map_err(|e| {
            format!(
                "[PERIKSA] Gagal membaca channel motion {}: {e}",
                path.display()
            )
        })?;
        Self::from_json_str(&raw, reg)
    }

    pub fn from_json_str(raw: &str, reg: &ControlChannels) -> Result<Self, String> {
        if raw.len() > MAX_CHANNEL_MOTION_BYTES {
            return Err(format!("[PERIKSA] Ukuran channel motion ({} byte) melebihi batas {MAX_CHANNEL_MOTION_BYTES} byte", raw.len()));
        }
        let doc: Self = serde_json::from_str(raw).map_err(|e| {
            let msg = e.to_string();
            if msg.contains("[PERIKSA]") {
                msg
            } else {
                format!("[PERIKSA] JSON channel motion tidak valid: {msg}")
            }
        })?;
        doc.compile(reg)?;
        Ok(doc)
    }

    pub fn compile(&self, reg: &ControlChannels) -> Result<CompiledChannelMotion, String> {
        if self.version != 1 {
            return Err(format!(
                "[PERIKSA] channelMotion.version={} tidak didukung (nilai valid: [1])",
                self.version
            ));
        }
        let id = self.id.trim();
        if id.is_empty() || id.contains("..") || id.contains('/') || id.contains('\\') {
            return Err(format!(
                "[PERIKSA] channelMotion.id='{}' tidak valid",
                self.id
            ));
        }
        if !self.duration.is_finite()
            || self.duration < MIN_CHANNEL_MOTION_DURATION
            || self.duration > MAX_CHANNEL_MOTION_DURATION
        {
            return Err(format!("[PERIKSA] channelMotion.duration={} harus dalam {MIN_CHANNEL_MOTION_DURATION}..={MAX_CHANNEL_MOTION_DURATION}", self.duration));
        }
        if self.tracks.len() > MAX_CHANNEL_TRACKS {
            return Err(format!(
                "[PERIKSA] channelMotion.tracks.len()={} melebihi batas {MAX_CHANNEL_TRACKS}",
                self.tracks.len()
            ));
        }
        if self.events.len() > MAX_CHANNEL_EVENTS {
            return Err(format!(
                "[PERIKSA] channelMotion.events.len()={} melebihi batas {MAX_CHANNEL_EVENTS}",
                self.events.len()
            ));
        }
        if let Some(ref lm) = self.layer_mode {
            let low = lm.trim().to_ascii_lowercase();
            if !low.is_empty() && !matches!(low.as_str(), "replace" | "overlay") {
                return Err(format!("[PERIKSA] channelMotion.layerMode='{}' tidak valid (nilai valid: [replace, overlay])", lm));
            }
        }

        let (custom_defs, custom_by_id) = compile_custom_bone_channels(&self.custom_channels, reg)?;
        let resolve_bounds = |name: &str| -> Result<(String, TrackBinding, ChannelBounds), String> {
            let trimmed = name.trim();
            if let Some(&ci) = custom_by_id.get(trimmed) {
                let bone_ch = custom_defs[ci];
                return Ok((
                    trimmed.to_string(),
                    TrackBinding::Tier2 { bone_ch },
                    bone_ch.bounds,
                ));
            }
            let ri = reg.index_of(trimmed)?;
            let ch_def = reg.get(ri).expect("valid");
            let slot = CHANNEL_ACCESSOR_IDS
                .iter()
                .position(|&k| k == ch_def.id)
                .ok_or_else(|| format!("[PERIKSA] kanal '{}' belum terhubung ke accessor", name))?;
            Ok((
                ch_def.id.clone(),
                TrackBinding::Tier1 { slot },
                ChannelBounds {
                    min: ch_def.min,
                    max: ch_def.max,
                    default: ch_def.default,
                    wrap: ch_def.wrap,
                },
            ))
        };

        let mut ch_to_track: HashMap<&str, usize> = HashMap::with_capacity(self.tracks.len());
        let mut resolved = Vec::with_capacity(self.tracks.len());
        for (ti, tr) in self.tracks.iter().enumerate() {
            if reg.is_discrete(&tr.ch) {
                return Err(format!("[PERIKSA] tracks[{ti}].ch='{}' adalah kanal diskret (gunakan 'events', bukan 'tracks')", tr.ch));
            }
            let (id, binding, bounds) = resolve_bounds(&tr.ch)?;
            if ch_to_track.insert(tr.ch.trim(), ti).is_some() {
                return Err(format!(
                    "[PERIKSA] tracks[{ti}].ch='{}' terdefinisi ganda",
                    tr.ch
                ));
            }
            resolved.push((id, binding, bounds));
        }

        let mut compiled_tracks = Vec::with_capacity(self.tracks.len());
        for (ti, tr) in self.tracks.iter().enumerate() {
            let (ref id, binding, bounds) = resolved[ti];
            let width = bounds.max - bounds.min;
            let src_count = usize::from(tr.keys.is_some())
                + usize::from(tr.rate.is_some())
                + usize::from(tr.follow.is_some());
            if src_count > 1 {
                return Err(format!("[PERIKSA] tracks[{ti}] ('{}') hanya boleh memiliki satu sumber dasar (keys, rate, atau follow)", tr.ch));
            }
            let base = if let Some(ref keys) = tr.keys {
                validate_tv_series(
                    &format!("tracks[{ti}].keys"),
                    self.duration,
                    keys.iter().enumerate().map(|(i, k)| (i, k.t, k.v)),
                    keys.len(),
                    None,
                )?;
                for (ki, k) in keys.iter().enumerate() {
                    if let Some(ref ez) = k.ease {
                        if !ez.trim().is_empty() && !is_valid_fcurve_ease_name(ez) {
                            return Err(format!("[PERIKSA] tracks[{ti}].keys[{ki}].ease='{}' tidak dikenal (nilai valid: [{}])", ez, FCURVE_EASE_HINTS.join(", ")));
                        }
                    }
                }
                CompiledBase::Keys(keys.clone())
            } else if let Some(ref rspec) = tr.rate {
                CompiledBase::Rate(CompiledRate::build(
                    rspec,
                    self.duration,
                    bounds.wrap,
                    width,
                    ti,
                )?)
            } else if let Some(ref fspec) = tr.follow {
                if reg.is_discrete(&fspec.of) {
                    return Err(format!(
                        "[PERIKSA] tracks[{ti}].follow.of='{}' adalah kanal diskret",
                        fspec.of
                    ));
                }
                let (_, _, src_bounds) = resolve_bounds(&fspec.of)?;
                let src_default = src_bounds.default;
                if !fspec.lag_sec.is_finite()
                    || fspec.lag_sec < 0.0
                    || fspec.lag_sec > MAX_FOLLOW_LAG_SEC
                {
                    return Err(format!("[PERIKSA] tracks[{ti}].follow.lagSec={} harus dalam 0.0..={MAX_FOLLOW_LAG_SEC}", fspec.lag_sec));
                }
                if !fspec.gain.is_finite() || fspec.gain.abs() > width {
                    return Err(format!(
                        "[PERIKSA] tracks[{ti}].follow.gain={} di luar [-{width}, {width}]",
                        fspec.gain
                    ));
                }
                CompiledBase::Follow {
                    of_track: ch_to_track.get(fspec.of.trim()).copied(),
                    src_default,
                    lag_sec: fspec.lag_sec,
                    gain: fspec.gain,
                }
            } else {
                CompiledBase::DefaultVal(bounds.default)
            };

            if tr.osc.len() > MAX_CHANNEL_OSCILLATORS {
                return Err(format!(
                    "[PERIKSA] tracks[{ti}].osc.len()={} melebihi batas {MAX_CHANNEL_OSCILLATORS}",
                    tr.osc.len()
                ));
            }
            for (oi, osc) in tr.osc.iter().enumerate() {
                if !osc.amp.is_finite() || osc.amp < 0.0 || osc.amp > width {
                    return Err(format!(
                        "[PERIKSA] tracks[{ti}].osc[{oi}].amp={} harus dalam 0.0..={width}",
                        osc.amp
                    ));
                }
                if !osc.hz.is_finite() || osc.hz <= 0.0 || osc.hz > MAX_OSC_HZ {
                    return Err(format!(
                        "[PERIKSA] tracks[{ti}].osc[{oi}].hz={} harus dalam (0.0..={MAX_OSC_HZ}]",
                        osc.hz
                    ));
                }
                if !osc.phase.is_finite() {
                    return Err(format!(
                        "[PERIKSA] tracks[{ti}].osc[{oi}].phase harus angka finite"
                    ));
                }
                if let Some(ref env) = osc.env {
                    validate_tv_series(
                        &format!("tracks[{ti}].osc[{oi}].env"),
                        self.duration,
                        env.iter().enumerate().map(|(i, p)| (i, p.t, p.v)),
                        env.len(),
                        Some((0.0, 1.0)),
                    )?;
                }
            }
            compiled_tracks.push(CompiledTrack {
                id: id.clone(),
                binding,
                bounds,
                base,
                osc: tr.osc.clone(),
            });
        }

        for start in 0..compiled_tracks.len() {
            let (mut cur, mut depth) = (start, 0usize);
            while let CompiledBase::Follow {
                of_track: Some(next),
                ..
            } = compiled_tracks[cur].base
            {
                depth += 1;
                if next == start || depth > compiled_tracks.len() {
                    return Err(format!(
                        "[PERIKSA] Siklus follow terdeteksi mulai dari tracks[{start}] ('{}')",
                        self.tracks[start].ch
                    ));
                }
                if depth > MAX_FOLLOW_DEPTH {
                    return Err(format!("[PERIKSA] Kedalaman follow tracks[{start}] ({depth}) melebihi batas {MAX_FOLLOW_DEPTH}"));
                }
                cur = next;
            }
        }

        let mut prev_ev_t = 0.0f32;
        for (ei, ev) in self.events.iter().enumerate() {
            if !ev.t.is_finite() || ev.t < 0.0 || ev.t > self.duration + 1e-4 {
                return Err(format!(
                    "[PERIKSA] events[{ei}].t={} di luar [0, {}]",
                    ev.t, self.duration
                ));
            }
            if ei > 0 && ev.t < prev_ev_t {
                return Err(format!(
                    "[PERIKSA] events[{ei}].t={} tidak boleh mundur sebelum {prev_ev_t}",
                    ev.t
                ));
            }
            prev_ev_t = ev.t;
            if !reg.is_discrete(&ev.ch) {
                if reg.index_of(&ev.ch).is_ok() {
                    return Err(format!("[PERIKSA] events[{ei}].ch='{}' adalah kanal kontinu (gunakan 'tracks', bukan 'events')", ev.ch));
                }
                return Err(format!(
                    "[PERIKSA] events[{ei}].ch='{}' tidak dikenal (nilai valid: [{}])",
                    ev.ch,
                    reg.discrete_channels.join(", ")
                ));
            }
            match (ev.ch.as_str(), &ev.value) {
                ("lookAtCamera", EventValue::Bool(_)) => {}
                ("lookAtCamera", _) => return Err(format!("[PERIKSA] events[{ei}] ('lookAtCamera') membutuhkan boolean")),
                ("handPose" | "handLPose" | "handRPose", EventValue::Str(s)) if HandPose::parse(s).is_some() => {}
                _ => return Err(format!("[PERIKSA] events[{ei}] ('{}') tidak valid (nilai valid: [relaxed, open, wave, fist, grip, point, peace, clasp])", ev.ch)),
            }
        }
        Ok(CompiledChannelMotion {
            doc: self.clone(),
            tracks: compiled_tracks,
        })
    }
}

impl CompiledChannelMotion {
    pub fn is_overlay(&self) -> bool {
        self.doc
            .layer_mode
            .as_deref()
            .is_some_and(|s| s.trim().eq_ignore_ascii_case("overlay"))
    }

    pub(crate) fn track_count(&self) -> usize {
        self.tracks.len()
    }

    pub(crate) fn track_meta(&self, ti: usize) -> (&str, ChannelBounds, bool, bool) {
        let tr = &self.tracks[ti];
        let is_rate = matches!(tr.base, CompiledBase::Rate(_));
        let is_animated = match &tr.base {
            CompiledBase::Keys(k) => k.len() >= 2 || !tr.osc.is_empty(),
            CompiledBase::Rate(_) | CompiledBase::Follow { .. } => true,
            CompiledBase::DefaultVal(_) => !tr.osc.is_empty(),
        };
        (&tr.id, tr.bounds, is_rate, is_animated)
    }

    pub(crate) fn eval_track_raw_and_clean(&self, ti: usize, wt: f32) -> (f32, f32) {
        let raw = self.eval_track_raw(ti, wt);
        let clean = sanitize_bounds_value(self.tracks[ti].bounds, raw);
        (raw, clean)
    }

    pub(crate) fn aliasing_risks(&self, fps: u32) -> Vec<String> {
        let nyquist = (fps as f32) * 0.5;
        let mut risks = Vec::new();
        for (tr_raw, _) in self.doc.tracks.iter().zip(self.tracks.iter()) {
            for (oi, osc) in tr_raw.osc.iter().enumerate() {
                if osc.hz > nyquist {
                    risks.push(format!(
                        "{} osc[{}]: {:.2} Hz exceeds Nyquist {:.1} Hz (fps={})",
                        tr_raw.ch, oi, osc.hz, nyquist, fps
                    ));
                }
            }
        }
        risks
    }

    pub fn wrap_time(&self, t: f32) -> f32 {
        if self.doc.looping && self.doc.duration > 1e-4 {
            t.rem_euclid(self.doc.duration)
        } else {
            t.clamp(0.0, self.doc.duration)
        }
    }

    fn eval_track_raw(&self, ti: usize, t: f32) -> f32 {
        let tr = &self.tracks[ti];
        let is_wrap = tr.bounds.wrap;
        let base_val = match &tr.base {
            CompiledBase::DefaultVal(d) => *d,
            CompiledBase::Keys(keys) => eval_keys_scalar(keys, t, is_wrap),
            CompiledBase::Rate(r) => r.eval(t),
            CompiledBase::Follow {
                of_track,
                src_default,
                lag_sec,
                gain,
            } => {
                let lag_t = (t - *lag_sec).max(0.0);
                let src = of_track.map_or(*src_default, |s| self.eval_track_raw(s, lag_t));
                *gain * src
            }
        };
        let mut osc_sum = 0.0f64;
        for osc in &tr.osc {
            let env_w = osc.env.as_deref().map_or(1.0, |e| eval_env(e, t)) as f64;
            let frac = ((osc.hz as f64) * (t as f64) + (osc.phase as f64)).rem_euclid(1.0);
            osc_sum += (osc.amp as f64) * env_w * (std::f64::consts::TAU * frac).sin();
        }
        (base_val as f64 + osc_sum) as f32
    }

    pub fn sample_pose_values(&self, _reg: &ControlChannels, t: f32) -> ControlRigPose {
        let wt = self.wrap_time(t);
        let mut out = ControlRigPose::default();
        for (ti, tr) in self.tracks.iter().enumerate() {
            if let TrackBinding::Tier1 { slot } = tr.binding {
                let clean = sanitize_bounds_value(tr.bounds, self.eval_track_raw(ti, wt));
                let _ = out.set(slot, clean);
            }
        }
        out.look_at_camera = self.sample_events_at(wt).0;
        out
    }

    pub fn sample_custom_bone_values(&self, t: f32) -> Vec<(CompiledBoneChannel, f32)> {
        let wt = self.wrap_time(t);
        let mut out = Vec::new();
        for (ti, tr) in self.tracks.iter().enumerate() {
            if let TrackBinding::Tier2 { bone_ch } = tr.binding {
                let clean = sanitize_bounds_value(tr.bounds, self.eval_track_raw(ti, wt));
                out.push((bone_ch, clean));
            }
        }
        out
    }

    pub fn sample_events_at(
        &self,
        t: f32,
    ) -> (bool, Option<String>, Option<String>, Option<String>) {
        let wt = self.wrap_time(t);
        let (mut look, mut hp, mut hl, mut hr) = (false, None, None, None);
        for ev in &self.doc.events {
            if ev.t <= wt + 1e-6 {
                match (ev.ch.as_str(), &ev.value) {
                    ("lookAtCamera", EventValue::Bool(b)) => look = *b,
                    ("handPose", EventValue::Str(s)) => hp = Some(s.clone()),
                    ("handLPose", EventValue::Str(s)) => hl = Some(s.clone()),
                    ("handRPose", EventValue::Str(s)) => hr = Some(s.clone()),
                    _ => {}
                }
            } else {
                break;
            }
        }
        (look, hp, hl, hr)
    }

    pub fn sample_with_meta(
        &self,
        reg: &ControlChannels,
        t: f32,
    ) -> (
        ControlRigPose,
        (bool, Option<String>, Option<String>, Option<String>),
    ) {
        let wt = self.wrap_time(t);
        let meta = self.sample_events_at(wt);
        let mut pose = self.sample_pose_values(reg, wt);
        pose.look_at_camera = meta.0;
        (pose, meta)
    }

    pub fn sample_skeleton_pose(
        &self,
        reg: &ControlChannels,
        t: f32,
        anchor_pos: Vec3,
        base_yaw_rad: f32,
        props: RigProportions,
        scale: f32,
    ) -> SkeletonPose {
        let mut pose = solve_control_rig_pose(
            self.sample_pose_values(reg, t),
            anchor_pos,
            base_yaw_rad,
            props,
            scale,
        );
        apply_bone_channel_euler_deltas(&mut pose, &self.sample_custom_bone_values(t));
        pose
    }
}

fn eval_keys_scalar(keys: &[ChannelKey], t: f32, wrap: bool) -> f32 {
    if keys.is_empty() {
        return 0.0;
    }
    if t <= keys[0].t {
        return keys[0].v;
    }
    let last = keys.len() - 1;
    if t >= keys[last].t {
        return keys[last].v;
    }
    let idx = (0..last)
        .find(|&i| t >= keys[i].t && t <= keys[i + 1].t)
        .unwrap_or(0);
    let (k0, k1) = (&keys[idx], &keys[idx + 1]);
    let u = ((t - k0.t) / (k1.t - k0.t).max(1e-4)).clamp(0.0, 1.0);
    let w = eval_fcurve_ease(k1.ease.as_deref().or(k0.ease.as_deref()), None, u);
    if wrap {
        let mut d = (k1.v - k0.v) % 360.0;
        if d > 180.0 {
            d -= 360.0;
        } else if d < -180.0 {
            d += 360.0;
        }
        k0.v + d * w
    } else {
        k0.v + (k1.v - k0.v) * w
    }
}

pub fn sample_channel_motion(
    doc: &ChannelMotionDoc,
    registry: &ControlChannels,
    t: f32,
) -> Result<ControlRigPose, String> {
    doc.compile(registry)
        .map(|c| c.sample_pose_values(registry, t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squash_stretch_remains_none_when_omitted_and_some_when_present() {
        let reg = ControlChannels::load_embedded();
        let no_ss = r#"{ "version": 1, "id": "crouch_only", "duration": 2.0, "loop": false, "tracks": [{ "ch": "crouch", "keys": [[0, 0.5], [2, 0.5]] }] }"#;
        let p1 = ChannelMotionDoc::from_json_str(no_ss, reg)
            .unwrap()
            .compile(reg)
            .unwrap()
            .sample_pose_values(reg, 1.0);
        assert!(p1.squash_stretch.is_none());

        let with_ss = r#"{ "version": 1, "id": "ss", "duration": 2.0, "loop": false, "tracks": [{ "ch": "squash.y", "keys": [[0, 0.85], [2, 1.15]] }] }"#;
        let p2 = ChannelMotionDoc::from_json_str(with_ss, reg)
            .unwrap()
            .compile(reg)
            .unwrap()
            .sample_pose_values(reg, 1.0);
        assert_eq!(p2.squash_stretch, Some([1.0, 1.0, 1.0]));
    }
}
