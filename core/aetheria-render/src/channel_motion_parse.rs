//! JSON tuple parsing, serialization, and shared validation helpers for `channel_motion.rs`.

use crate::channel_motion::{
    ChannelEvent, ChannelFollowSpec, ChannelKey, ChannelMotionDoc, ChannelOscSpec, ChannelRateSpec,
    ChannelTrack, EventValue, TimeValueTuple, MAX_CHANNEL_KEYS,
};
use crate::custom_bone_channels::CustomBoneChannelDef;
use serde::de::{self, Deserializer};
use serde::ser::SerializeSeq;
use serde::{Deserialize, Serializer};

impl serde::Serialize for ChannelKey {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(Some(if self.ease.is_some() { 3 } else { 2 }))?;
        seq.serialize_element(&self.t)?;
        seq.serialize_element(&self.v)?;
        if let Some(ref ez) = self.ease {
            seq.serialize_element(ez)?;
        }
        seq.end()
    }
}

impl serde::Serialize for TimeValueTuple {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(Some(2))?;
        seq.serialize_element(&self.t)?;
        seq.serialize_element(&self.v)?;
        seq.end()
    }
}

impl<'de> de::Deserialize<'de> for TimeValueTuple {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        parse_tv_value(&v, "tuple").map_err(de::Error::custom)
    }
}

impl serde::Serialize for ChannelEvent {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(Some(3))?;
        seq.serialize_element(&self.t)?;
        seq.serialize_element(&self.ch)?;
        seq.serialize_element(&self.value)?;
        seq.end()
    }
}

pub(crate) fn parse_tv_value(v: &serde_json::Value, ctx: &str) -> Result<TimeValueTuple, String> {
    let arr = v
        .as_array()
        .ok_or_else(|| format!("[PERIKSA] {ctx}: diharapkan tuple [t, nilai]"))?;
    if arr.len() != 2 {
        return Err(format!(
            "[PERIKSA] {ctx}: tuple harus 2 elemen [t, v], ada {}",
            arr.len()
        ));
    }
    let t = arr[0]
        .as_f64()
        .ok_or_else(|| format!("[PERIKSA] {ctx}[0] (t): harus angka"))? as f32;
    let val = arr[1]
        .as_f64()
        .ok_or_else(|| format!("[PERIKSA] {ctx}[1] (v): harus angka"))? as f32;
    Ok(TimeValueTuple { t, v: val })
}

fn parse_key_value(v: &serde_json::Value, ti: usize, ki: usize) -> Result<ChannelKey, String> {
    let arr = v.as_array().ok_or_else(|| {
        format!("[PERIKSA] tracks[{ti}].keys[{ki}]: diharapkan [t, v] atau [t, v, \"ease\"]")
    })?;
    if !(2..=3).contains(&arr.len()) {
        return Err(format!(
            "[PERIKSA] tracks[{ti}].keys[{ki}]: panjang tuple {} harus 2..=3",
            arr.len()
        ));
    }
    let t = arr[0]
        .as_f64()
        .ok_or_else(|| format!("[PERIKSA] tracks[{ti}].keys[{ki}][0] (t): harus angka"))?
        as f32;
    let val = arr[1]
        .as_f64()
        .ok_or_else(|| format!("[PERIKSA] tracks[{ti}].keys[{ki}][1] (v): harus angka"))?
        as f32;
    let ease = if arr.len() == 3 && !arr[2].is_null() {
        Some(
            arr[2]
                .as_str()
                .ok_or_else(|| {
                    format!("[PERIKSA] tracks[{ti}].keys[{ki}][2] (ease): harus string")
                })?
                .to_string(),
        )
    } else {
        None
    };
    Ok(ChannelKey { t, v: val, ease })
}

fn parse_event_value(v: &serde_json::Value, ei: usize) -> Result<ChannelEvent, String> {
    let arr = v
        .as_array()
        .ok_or_else(|| format!("[PERIKSA] events[{ei}]: diharapkan [t, ch, value]"))?;
    if arr.len() != 3 {
        return Err(format!(
            "[PERIKSA] events[{ei}]: tuple harus 3 elemen [t, ch, value], ada {}",
            arr.len()
        ));
    }
    let t = arr[0]
        .as_f64()
        .ok_or_else(|| format!("[PERIKSA] events[{ei}][0] (t): harus angka"))? as f32;
    let ch = arr[1]
        .as_str()
        .ok_or_else(|| format!("[PERIKSA] events[{ei}][1] (ch): harus string"))?
        .to_string();
    let value = if let Some(b) = arr[2].as_bool() {
        EventValue::Bool(b)
    } else if let Some(s) = arr[2].as_str() {
        EventValue::Str(s.to_string())
    } else {
        return Err(format!(
            "[PERIKSA] events[{ei}][2] (value): harus bool atau string"
        ));
    };
    Ok(ChannelEvent { t, ch, value })
}

fn default_version() -> u32 {
    1
}

impl<'de> de::Deserialize<'de> for ChannelMotionDoc {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct RawRate {
            #[serde(default)]
            from: f32,
            keys: Vec<serde_json::Value>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct RawOsc {
            amp: f32,
            hz: f32,
            #[serde(default)]
            phase: f32,
            #[serde(default)]
            env: Option<Vec<serde_json::Value>>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct RawTrack {
            ch: String,
            #[serde(default)]
            keys: Option<Vec<serde_json::Value>>,
            #[serde(default)]
            rate: Option<RawRate>,
            #[serde(default)]
            follow: Option<ChannelFollowSpec>,
            #[serde(default)]
            osc: Vec<RawOsc>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct RawDoc {
            #[serde(default = "default_version")]
            version: u32,
            id: String,
            #[serde(alias = "durationSec")]
            duration: f32,
            #[serde(rename = "loop", alias = "looping", default)]
            looping: bool,
            #[serde(default, alias = "layerMode")]
            layer_mode: Option<String>,
            #[serde(default, alias = "custom_channels")]
            custom_channels: Vec<CustomBoneChannelDef>,
            tracks: Vec<RawTrack>,
            #[serde(default)]
            events: Vec<serde_json::Value>,
        }

        let raw = RawDoc::deserialize(d)?;
        let mut tracks = Vec::with_capacity(raw.tracks.len());
        for (ti, rt) in raw.tracks.into_iter().enumerate() {
            let keys = rt
                .keys
                .map(|arr| {
                    arr.iter()
                        .enumerate()
                        .map(|(ki, kv)| parse_key_value(kv, ti, ki))
                        .collect::<Result<Vec<_>, _>>()
                })
                .transpose()
                .map_err(de::Error::custom)?;
            let rate = rt
                .rate
                .map(|rr| {
                    let rkeys = rr
                        .keys
                        .iter()
                        .enumerate()
                        .map(|(ki, kv)| {
                            parse_tv_value(kv, &format!("tracks[{ti}].rate.keys[{ki}]"))
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    Ok::<_, String>(ChannelRateSpec {
                        from: rr.from,
                        keys: rkeys,
                    })
                })
                .transpose()
                .map_err(de::Error::custom)?;
            let mut osc = Vec::with_capacity(rt.osc.len());
            for (oi, ro) in rt.osc.into_iter().enumerate() {
                let env = ro
                    .env
                    .map(|earr| {
                        earr.iter()
                            .enumerate()
                            .map(|(ei, ev)| {
                                parse_tv_value(ev, &format!("tracks[{ti}].osc[{oi}].env[{ei}]"))
                            })
                            .collect::<Result<Vec<_>, _>>()
                    })
                    .transpose()
                    .map_err(de::Error::custom)?;
                osc.push(ChannelOscSpec {
                    amp: ro.amp,
                    hz: ro.hz,
                    phase: ro.phase,
                    env,
                });
            }
            tracks.push(ChannelTrack {
                ch: rt.ch,
                keys,
                rate,
                follow: rt.follow,
                osc,
            });
        }
        let events = raw
            .events
            .iter()
            .enumerate()
            .map(|(ei, ev)| parse_event_value(ev, ei))
            .collect::<Result<Vec<_>, _>>()
            .map_err(de::Error::custom)?;
        Ok(Self {
            version: raw.version,
            id: raw.id,
            duration: raw.duration,
            looping: raw.looping,
            layer_mode: raw.layer_mode,
            custom_channels: raw.custom_channels,
            tracks,
            events,
        })
    }
}

pub(crate) fn validate_tv_series(
    ctx: &str,
    duration: f32,
    pts: impl Iterator<Item = (usize, f32, f32)>,
    len: usize,
    val_range: Option<(f32, f32)>,
) -> Result<(), String> {
    if len == 0 || len > MAX_CHANNEL_KEYS {
        return Err(format!(
            "[PERIKSA] {ctx}.len()={len} harus dalam 1..={MAX_CHANNEL_KEYS}"
        ));
    }
    let mut prev_t = -1.0f32;
    for (i, t, v) in pts {
        if !t.is_finite() || !v.is_finite() {
            return Err(format!("[PERIKSA] {ctx}[{i}] mengandung angka NaN/Inf"));
        }
        if t < 0.0 || t > duration + 1e-4 {
            return Err(format!(
                "[PERIKSA] {ctx}[{i}].t={t} di luar [0, {duration}]"
            ));
        }
        if t <= prev_t {
            return Err(format!(
                "[PERIKSA] {ctx}[{i}].t={t} harus naik monoton setelah {prev_t}"
            ));
        }
        if let Some((lo, hi)) = val_range {
            if v < lo || v > hi {
                return Err(format!(
                    "[PERIKSA] {ctx}[{i}].v={v} harus dalam {lo}..={hi}"
                ));
            }
        }
        prev_t = t;
    }
    Ok(())
}
