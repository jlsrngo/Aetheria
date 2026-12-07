//! Data-driven motion recipes (`assets/recipes/*.recipe.json`, Prompt 23 M2).
//!
//! Compiles parametric intent + 4-form Lampiran A bindings into beat-local `ChannelMotionDoc`
//! (`layerMode: "overlay"`) using the existing Channel Motion validator & solver.

use crate::channel_motion::{
    ChannelEvent, ChannelFollowSpec, ChannelKey, ChannelMotionDoc, ChannelOscSpec, ChannelRateSpec,
    ChannelTrack, CompiledChannelMotion, EventValue, TimeValueTuple,
};
use crate::control_channels::ControlChannels;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::OnceLock;

pub const MAX_RECIPE_BYTES: usize = 4096;
pub const MAX_RECIPE_PARAMS: usize = 8;
pub const MAX_RECIPE_TRACKS: usize = 12;
pub const MAX_RECIPE_EVENTS: usize = 16;
pub const MAX_INTENTS_PER_BEAT: usize = 4;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum RecipeParamDef {
    Number {
        name: String,
        min: f32,
        max: f32,
        default: f32,
        #[serde(default)]
        doc: Option<String>,
    },
    Choice {
        name: String,
        options: Vec<String>,
        default: String,
        #[serde(default)]
        doc: Option<String>,
    },
}

impl RecipeParamDef {
    pub fn name(&self) -> &str {
        match self {
            Self::Number { name, .. } | Self::Choice { name, .. } => name,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ScalarBind {
    Literal(f32),
    ParamLin {
        p: String,
        a: f32,
        b: f32,
    },
    ParamAffine {
        p: String,
        mul: f32,
        add: f32,
    },
    ChoiceMap {
        by: String,
        map: BTreeMap<String, f32>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum StringBind {
    Literal(String),
    ChoiceMap {
        by: String,
        map: BTreeMap<String, String>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum EventValBind {
    Literal(EventValue),
    ChoiceMap {
        by: String,
        map: BTreeMap<String, EventValue>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecipeKeyDef {
    pub t: ScalarBind,
    pub v: ScalarBind,
    pub ease: Option<StringBind>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecipeTvDef {
    pub t: ScalarBind,
    pub v: ScalarBind,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RecipeOscDef {
    pub amp: ScalarBind,
    pub hz: ScalarBind,
    #[serde(default)]
    pub phase: Option<ScalarBind>,
    #[serde(default)]
    pub env: Option<Vec<RecipeTvDef>>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RecipeRateDef {
    #[serde(default)]
    pub from: Option<ScalarBind>,
    pub keys: Vec<RecipeTvDef>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RecipeFollowDef {
    pub of: StringBind,
    #[serde(default)]
    pub lag_sec: Option<ScalarBind>,
    #[serde(default)]
    pub gain: Option<ScalarBind>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RecipeTrackDef {
    pub ch: StringBind,
    #[serde(default)]
    pub keys: Option<Vec<RecipeKeyDef>>,
    #[serde(default)]
    pub rate: Option<RecipeRateDef>,
    #[serde(default)]
    pub follow: Option<RecipeFollowDef>,
    #[serde(default)]
    pub osc: Vec<RecipeOscDef>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecipeEventDef {
    pub t: ScalarBind,
    pub ch: StringBind,
    pub value: EventValBind,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RecipeDef {
    pub version: u32,
    pub id: String,
    #[serde(default)]
    pub doc: Option<String>,
    #[serde(default)]
    pub params: Vec<RecipeParamDef>,
    pub duration: ScalarBind,
    #[serde(rename = "loop", default)]
    pub looping: bool,
    pub tracks: Vec<RecipeTrackDef>,
    #[serde(default)]
    pub events: Vec<RecipeEventDef>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct RecipeBundle {
    pub version: u32,
    pub recipes: Vec<RecipeDef>,
}

#[derive(Debug, Clone)]
pub struct RecipeCatalog {
    pub recipes: Vec<RecipeDef>,
    by_id: HashMap<String, usize>,
}

#[derive(Debug, Clone)]
pub struct CompiledRecipeOutcome {
    pub compiled: CompiledChannelMotion,
    pub resolved_params: BTreeMap<String, Value>,
    pub normalized: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub(super) enum ResolvedParam {
    Num(f32, f32, f32),
    Choice(String),
}

// --- Binding deserialization, evaluation & catalog live in `recipe_bind.rs` ---

pub(super) fn reject_nested_binding_keys(
    obj: &Map<String, Value>,
    allowed: &[&str],
    ctx: &str,
) -> Result<(), String> {
    for k in obj.keys() {
        if !allowed.contains(&k.as_str()) {
            return Err(format!("[PERIKSA] Pengikatan {ctx} memiliki kunci tak dikenal '{k}' (hanya 4 bentuk Lampiran A yang diizinkan)"));
        }
    }
    Ok(())
}

#[path = "recipe_bind.rs"]
mod recipe_bind;
pub use recipe_bind::touched_channel_groups;

impl RecipeDef {
    pub fn from_json_str(raw: &str, reg: &ControlChannels) -> Result<Self, String> {
        if raw.len() > MAX_RECIPE_BYTES {
            return Err(format!(
                "[PERIKSA] Ukuran resep ({} byte) melebihi batas {MAX_RECIPE_BYTES} byte",
                raw.len()
            ));
        }
        let def: Self = serde_json::from_str(raw).map_err(|e| {
            let msg = e.to_string();
            if msg.contains("[PERIKSA]") {
                msg
            } else {
                format!("[PERIKSA] JSON resep tidak valid: {msg}")
            }
        })?;
        def.validate(reg)?;
        Ok(def)
    }

    pub fn validate(&self, reg: &ControlChannels) -> Result<(), String> {
        if self.version != 1 {
            return Err(format!(
                "[PERIKSA] Resep '{}': version={} harus 1",
                self.id, self.version
            ));
        }
        let id = self.id.trim();
        if id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(format!("[PERIKSA] id resep '{}' tidak valid", self.id));
        }
        if self.params.len() > MAX_RECIPE_PARAMS {
            return Err(format!(
                "[PERIKSA] Resep '{}': jumlah parameter ({}) melebihi batas {MAX_RECIPE_PARAMS}",
                id,
                self.params.len()
            ));
        }
        if self.tracks.len() > MAX_RECIPE_TRACKS {
            return Err(format!(
                "[PERIKSA] Resep '{}': jumlah track ({}) melebihi batas {MAX_RECIPE_TRACKS}",
                id,
                self.tracks.len()
            ));
        }
        if self.events.len() > MAX_RECIPE_EVENTS {
            return Err(format!(
                "[PERIKSA] Resep '{}': jumlah event ({}) melebihi batas {MAX_RECIPE_EVENTS}",
                id,
                self.events.len()
            ));
        }

        let mut pmap: HashMap<&str, &RecipeParamDef> = HashMap::with_capacity(self.params.len());
        for p in &self.params {
            let pname = p.name().trim();
            if pname.is_empty() || pmap.insert(pname, p).is_some() {
                return Err(format!(
                    "[PERIKSA] Resep '{id}': parameter '{pname}' kosong atau ganda"
                ));
            }
            match p {
                RecipeParamDef::Number {
                    min, max, default, ..
                } => {
                    if !min.is_finite()
                        || !max.is_finite()
                        || !default.is_finite()
                        || min > max
                        || *default < *min
                        || *default > *max
                    {
                        return Err(format!(
                            "[PERIKSA] Resep '{id}'.params['{pname}']: rentang/default tidak valid"
                        ));
                    }
                }
                RecipeParamDef::Choice {
                    options, default, ..
                } => {
                    let uniq: HashSet<&str> = options.iter().map(String::as_str).collect();
                    if options.is_empty()
                        || uniq.len() != options.len()
                        || !uniq.contains(default.as_str())
                    {
                        return Err(format!("[PERIKSA] Resep '{id}'.params['{pname}']: opsi/default choice tidak valid"));
                    }
                }
            }
        }

        self.duration.validate_against(&pmap, "duration")?;
        for (ti, tr) in self.tracks.iter().enumerate() {
            tr.ch.validate_against(&pmap, &format!("tracks[{ti}].ch"))?;
            for ch in tr.ch.all_values() {
                if reg.is_discrete(ch) {
                    return Err(format!(
                        "[PERIKSA] Resep '{id}' tracks[{ti}].ch='{ch}' adalah kanal diskret"
                    ));
                }
                reg.index_of(ch)?;
            }
            if let Some(ref keys) = tr.keys {
                for (ki, k) in keys.iter().enumerate() {
                    k.t.validate_against(&pmap, &format!("tracks[{ti}].keys[{ki}][0]"))?;
                    k.v.validate_against(&pmap, &format!("tracks[{ti}].keys[{ki}][1]"))?;
                    if let Some(ref ez) = k.ease {
                        ez.validate_against(&pmap, &format!("tracks[{ti}].keys[{ki}][2]"))?;
                    }
                }
            }
            if let Some(ref r) = tr.rate {
                if let Some(ref f) = r.from {
                    f.validate_against(&pmap, &format!("tracks[{ti}].rate.from"))?;
                }
                for (ki, kv) in r.keys.iter().enumerate() {
                    kv.t.validate_against(&pmap, &format!("tracks[{ti}].rate.keys[{ki}][0]"))?;
                    kv.v.validate_against(&pmap, &format!("tracks[{ti}].rate.keys[{ki}][1]"))?;
                }
            }
            if let Some(ref f) = tr.follow {
                f.of.validate_against(&pmap, &format!("tracks[{ti}].follow.of"))?;
                for src in f.of.all_values() {
                    if reg.is_discrete(src) {
                        return Err(format!("[PERIKSA] Resep '{id}' tracks[{ti}].follow.of='{src}' adalah kanal diskret"));
                    }
                    reg.index_of(src)?;
                }
                if let Some(ref l) = f.lag_sec {
                    l.validate_against(&pmap, &format!("tracks[{ti}].follow.lagSec"))?;
                }
                if let Some(ref g) = f.gain {
                    g.validate_against(&pmap, &format!("tracks[{ti}].follow.gain"))?;
                }
            }
            for (oi, osc) in tr.osc.iter().enumerate() {
                osc.amp
                    .validate_against(&pmap, &format!("tracks[{ti}].osc[{oi}].amp"))?;
                osc.hz
                    .validate_against(&pmap, &format!("tracks[{ti}].osc[{oi}].hz"))?;
                if let Some(ref ph) = osc.phase {
                    ph.validate_against(&pmap, &format!("tracks[{ti}].osc[{oi}].phase"))?;
                }
                if let Some(ref env) = osc.env {
                    for (ei, pt) in env.iter().enumerate() {
                        pt.t.validate_against(
                            &pmap,
                            &format!("tracks[{ti}].osc[{oi}].env[{ei}][0]"),
                        )?;
                        pt.v.validate_against(
                            &pmap,
                            &format!("tracks[{ti}].osc[{oi}].env[{ei}][1]"),
                        )?;
                    }
                }
            }
        }
        for (ei, ev) in self.events.iter().enumerate() {
            ev.t.validate_against(&pmap, &format!("events[{ei}][0]"))?;
            ev.ch.validate_against(&pmap, &format!("events[{ei}][1]"))?;
            for ch in ev.ch.all_values() {
                if !reg.is_discrete(ch) {
                    return Err(format!(
                        "[PERIKSA] Resep '{id}' events[{ei}].ch='{ch}' bukan kanal diskret"
                    ));
                }
            }
            ev.value
                .validate_against(&pmap, &format!("events[{ei}][2]"))?;
        }
        // Compile with defaults to catch cycles, time monotonicity, and value-range issues up front
        let def_dur = match &self.duration {
            ScalarBind::ParamAffine { p, mul, add } => match pmap.get(p.as_str()) {
                Some(RecipeParamDef::Number { default, .. }) => *default * *mul + *add,
                _ => 2.0,
            },
            _ => 2.0,
        };
        let _ = self.compile(None, def_dur, 0.0, reg)?;
        Ok(())
    }

    pub fn compile(
        &self,
        raw_params: Option<&Map<String, Value>>,
        beat_dur: f32,
        start_sec: f32,
        reg: &ControlChannels,
    ) -> Result<CompiledRecipeOutcome, String> {
        let mut pmap: HashMap<&str, &RecipeParamDef> = HashMap::with_capacity(self.params.len());
        for p in &self.params {
            pmap.insert(p.name(), p);
        }
        if let Some(obj) = raw_params {
            for k in obj.keys() {
                if !pmap.contains_key(k.as_str()) {
                    let valid: Vec<&str> = self.params.iter().map(RecipeParamDef::name).collect();
                    return Err(format!(
                        "[PERIKSA] Parameter '{}' tidak dikenal pada resep '{}' (parameter valid: [{}])",
                        k, self.id, valid.join(", ")
                    ));
                }
            }
        }

        let dur_bound_param = match &self.duration {
            ScalarBind::ParamAffine { p, .. } | ScalarBind::ParamLin { p, .. } => Some(p.as_str()),
            _ => None,
        };
        let avail_dur = (beat_dur - start_sec).max(0.0);
        let mut env: HashMap<&str, ResolvedParam> = HashMap::with_capacity(self.params.len());
        let mut resolved_params = BTreeMap::new();
        let mut normalized = Vec::new();
        let mut warnings = Vec::new();

        for p in &self.params {
            let pname = p.name();
            let provided = raw_params.and_then(|m| m.get(pname));
            match p {
                RecipeParamDef::Number {
                    min, max, default, ..
                } => {
                    let val = if let Some(v) = provided {
                        if let Some(n) = v.as_f64() {
                            n as f32
                        } else if let Some(s) = v.as_str() {
                            let parsed = s.trim().parse::<f32>().map_err(|_| {
                                format!("[PERIKSA] Resep '{}'.params['{pname}']='{}' harus angka dalam [{min}..={max}]", self.id, s)
                            })?;
                            normalized.push(format!(
                                "intent.{}.params.{pname}: \"{}\" -> {}",
                                self.id, s, parsed
                            ));
                            parsed
                        } else {
                            return Err(format!("[PERIKSA] Resep '{}'.params['{pname}'] harus angka dalam [{min}..={max}]", self.id));
                        }
                    } else if dur_bound_param == Some(pname) && beat_dur > 0.0 {
                        if avail_dur + 1e-4 < *min {
                            warnings.push(format!(
                                "[PERIKSA #1] Resep '{}': durasi tersedia beat ({:.2}s) lebih pendek dari minimum '{pname}' ({:.2}s); diklem ke {:.2}s tanpa memperpanjang beat",
                                self.id, avail_dur, min, min
                            ));
                        }
                        avail_dur.clamp(*min, *max)
                    } else {
                        *default
                    };
                    if !val.is_finite() || val < *min || val > *max {
                        return Err(format!(
                            "[PERIKSA] Resep '{}'.params['{pname}']={} di luar rentang [{min}..={max}]",
                            self.id, val
                        ));
                    }
                    env.insert(pname, ResolvedParam::Num(val, *min, *max));
                    resolved_params.insert(pname.to_string(), Value::from(val));
                }
                RecipeParamDef::Choice {
                    options, default, ..
                } => {
                    let chosen = if let Some(v) = provided {
                        let s = v.as_str().ok_or_else(|| {
                            format!(
                                "[PERIKSA] Resep '{}'.params['{pname}'] harus string (opsi: [{}])",
                                self.id,
                                options.join(", ")
                            )
                        })?;
                        let trimmed = s.trim();
                        if let Some(exact) = options.iter().find(|o| o.as_str() == trimmed) {
                            exact.clone()
                        } else if let Some(ci) =
                            options.iter().find(|o| o.eq_ignore_ascii_case(trimmed))
                        {
                            normalized.push(format!(
                                "intent.{}.params.{pname}: \"{}\" -> \"{}\"",
                                self.id, trimmed, ci
                            ));
                            ci.clone()
                        } else {
                            return Err(format!(
                                "[PERIKSA] Resep '{}'.params['{pname}']='{}' tidak valid (opsi: [{}])",
                                self.id, trimmed, options.join(", ")
                            ));
                        }
                    } else {
                        default.clone()
                    };
                    env.insert(pname, ResolvedParam::Choice(chosen.clone()));
                    resolved_params.insert(pname.to_string(), Value::String(chosen));
                }
            }
        }

        let duration = self.duration.eval(&env);
        let tracks = self
            .tracks
            .iter()
            .map(|tr| ChannelTrack {
                ch: tr.ch.eval(&env),
                keys: tr.keys.as_ref().map(|ks| {
                    ks.iter()
                        .map(|k| ChannelKey {
                            t: k.t.eval(&env),
                            v: k.v.eval(&env),
                            ease: k.ease.as_ref().map(|e| e.eval(&env)),
                        })
                        .collect()
                }),
                rate: tr.rate.as_ref().map(|r| ChannelRateSpec {
                    from: r.from.as_ref().map_or(0.0, |f| f.eval(&env)),
                    keys: r
                        .keys
                        .iter()
                        .map(|kv| TimeValueTuple {
                            t: kv.t.eval(&env),
                            v: kv.v.eval(&env),
                        })
                        .collect(),
                }),
                follow: tr.follow.as_ref().map(|f| ChannelFollowSpec {
                    of: f.of.eval(&env),
                    lag_sec: f.lag_sec.as_ref().map_or(0.0, |l| l.eval(&env)),
                    gain: f.gain.as_ref().map_or(1.0, |g| g.eval(&env)),
                }),
                osc: tr
                    .osc
                    .iter()
                    .map(|o| ChannelOscSpec {
                        amp: o.amp.eval(&env),
                        hz: o.hz.eval(&env),
                        phase: o.phase.as_ref().map_or(0.0, |p| p.eval(&env)),
                        env: o.env.as_ref().map(|ev| {
                            ev.iter()
                                .map(|pt| TimeValueTuple {
                                    t: pt.t.eval(&env),
                                    v: pt.v.eval(&env),
                                })
                                .collect()
                        }),
                    })
                    .collect(),
            })
            .collect();

        let events = self
            .events
            .iter()
            .map(|ev| ChannelEvent {
                t: ev.t.eval(&env),
                ch: ev.ch.eval(&env),
                value: ev.value.eval(&env),
            })
            .collect();

        let doc = ChannelMotionDoc {
            version: 1,
            id: self.id.clone(),
            duration,
            looping: self.looping,
            layer_mode: Some("overlay".to_string()),
            custom_channels: Vec::new(),
            tracks,
            events,
        };
        let compiled = doc.compile(reg)?;
        Ok(CompiledRecipeOutcome {
            compiled,
            resolved_params,
            normalized,
            warnings,
        })
    }
}

#[cfg(test)]
#[path = "recipe_tests.rs"]
mod tests;
