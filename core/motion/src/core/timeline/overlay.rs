//! Fase 2D — Deterministic Character Overlay & Layer Blending Pipeline (`aetheria-motion`).
//!
//! Enforces explicit stage ordering (`Base -> Locomotion -> Action -> Overlay -> Ik -> Manual -> SecondarySpring`),
//! weight-based `Override` & `Additive` blending, per-bone/channel conflict priority,
//! and strict separation of `RootMotionState` from `BodyPoseState`.

use crate::core::action::ActionClip;
use crate::core::interpolation::{
    interpolate_keyframes_scalar_ex, slerp_shortest_path, FcurveModifierEntry, FcurveSpec,
    ScalarKeyframe,
};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

#[repr(u8)]
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum LayerStage {
    #[default]
    Base = 0,
    Locomotion = 1,
    Action = 2,
    Overlay = 3,
    Ik = 4,
    Manual = 5,
    SecondarySpring = 6,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    Override,
    Additive,
}

impl Default for BlendMode {
    fn default() -> Self {
        Self::Override
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RootMotionState {
    pub pos: Vec3,
    pub yaw_rad: f32,
    pub velocity: Vec3,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionLayer {
    pub id: String,
    pub stage: LayerStage,
    #[serde(default)]
    pub priority: i32,
    #[serde(default = "default_one")]
    pub weight: f32,
    #[serde(default)]
    pub blend_mode: BlendMode,
    #[serde(default)]
    pub root_motion: Option<RootMotionState>,
    #[serde(default)]
    pub channels: HashMap<String, f32>,
    #[serde(default)]
    pub bone_rot_offsets: HashMap<String, Quat>,
    #[serde(default)]
    pub channel_mask: Option<HashSet<String>>,
    #[serde(default)]
    pub bone_mask: Option<HashSet<String>>,
}

fn default_one() -> f32 {
    1.0
}

#[derive(Debug, Clone, Default)]
pub struct EvaluatedCharacterPose {
    pub root: RootMotionState,
    pub channels: HashMap<String, f32>,
    pub bone_rot_offsets: HashMap<String, Quat>,
    pub active_layers: Vec<String>,
}

fn lerp_angle_shortest(a: f32, b: f32, w: f32) -> f32 {
    let mut diff = (b - a) % std::f32::consts::TAU;
    if diff > std::f32::consts::PI {
        diff -= std::f32::consts::TAU;
    } else if diff < -std::f32::consts::PI {
        diff += std::f32::consts::TAU;
    }
    a + diff * w
}

/// Evaluates an arbitrary stack of character motion layers in deterministic
/// `(stage, priority, input_order)` order with weight-based `Override` / `Additive` blending.
pub fn evaluate_character_layer_stack(layers: &[MotionLayer]) -> EvaluatedCharacterPose {
    let mut ordered: Vec<(usize, &MotionLayer)> = layers.iter().enumerate().collect();
    ordered.sort_by(|(ia, a), (ib, b)| {
        a.stage
            .cmp(&b.stage)
            .then_with(|| a.priority.cmp(&b.priority))
            .then_with(|| ia.cmp(ib))
    });

    let mut out = EvaluatedCharacterPose::default();
    let mut has_root = false;

    for (_, layer) in ordered {
        let w = if layer.weight.is_finite() {
            layer.weight.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if w <= 1e-5 {
            continue;
        }
        out.active_layers.push(layer.id.clone());

        // Root motion stays strictly separated from body pose channels/bones
        if let Some(rm) = layer.root_motion {
            if !has_root {
                out.root = rm;
                has_root = true;
            } else {
                match layer.blend_mode {
                    BlendMode::Override => {
                        out.root.pos = out.root.pos.lerp(rm.pos, w);
                        out.root.yaw_rad = lerp_angle_shortest(out.root.yaw_rad, rm.yaw_rad, w);
                        out.root.velocity = out.root.velocity.lerp(rm.velocity, w);
                    }
                    BlendMode::Additive => {
                        out.root.pos += rm.pos * w;
                        out.root.yaw_rad += rm.yaw_rad * w;
                        out.root.velocity += rm.velocity * w;
                    }
                }
            }
        }

        for (ch, &val) in &layer.channels {
            if !val.is_finite() {
                continue;
            }
            if let Some(mask) = &layer.channel_mask {
                if !mask.contains(ch) {
                    continue;
                }
            }
            let cur = *out.channels.get(ch).unwrap_or(&0.0);
            let next = match layer.blend_mode {
                BlendMode::Override => cur + (val - cur) * w,
                BlendMode::Additive => cur + val * w,
            };
            out.channels.insert(ch.clone(), next);
        }

        for (bone, &q_raw) in &layer.bone_rot_offsets {
            let q = if q_raw.length_squared() > 1e-6 {
                q_raw.normalize()
            } else {
                Quat::IDENTITY
            };
            if let Some(mask) = &layer.bone_mask {
                if !mask.contains(bone) {
                    continue;
                }
            }
            let cur = *out.bone_rot_offsets.get(bone).unwrap_or(&Quat::IDENTITY);
            let next = match layer.blend_mode {
                BlendMode::Override => slerp_shortest_path(cur, q, w),
                BlendMode::Additive => {
                    (cur * slerp_shortest_path(Quat::IDENTITY, q, w)).normalize()
                }
            };
            out.bone_rot_offsets.insert(bone.clone(), next);
        }
    }

    out
}

/// Parameterized motion personality profile decoupled from visual appearance presets (`gerak/FASE-9`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionPersonalitySpec {
    pub id: String,
    #[serde(default = "default_one")]
    pub cadence_scale: f32,
    #[serde(default = "default_one")]
    pub stride_scale: f32,
    #[serde(default)]
    pub posture_pitch_deg: f32,
    #[serde(default = "default_one")]
    pub gesture_amplitude: f32,
    #[serde(default = "default_one")]
    pub secondary_intensity: f32,
}

impl Default for MotionPersonalitySpec {
    fn default() -> Self {
        Self {
            id: "neutral".to_string(),
            cadence_scale: 1.0,
            stride_scale: 1.0,
            posture_pitch_deg: 0.0,
            gesture_amplitude: 1.0,
            secondary_intensity: 1.0,
        }
    }
}

impl MotionPersonalitySpec {
    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("[CHECK] MotionPersonalitySpec.id is required".into());
        }
        let checks = [
            ("cadenceScale", self.cadence_scale, 0.4, 2.2),
            ("strideScale", self.stride_scale, 0.4, 1.8),
            ("posturePitchDeg", self.posture_pitch_deg, -30.0, 30.0),
            ("gestureAmplitude", self.gesture_amplitude, 0.1, 2.0),
            ("secondaryIntensity", self.secondary_intensity, 0.0, 2.5),
        ];
        for (name, v, lo, hi) in checks {
            if !v.is_finite() || v < lo || v > hi {
                return Err(format!(
                    "[CHECK] MotionPersonalitySpec.{}={} must be in [{lo}..={hi}]",
                    name, v
                ));
            }
        }
        Ok(())
    }

    pub fn blend(&self, other: &Self, w: f32) -> Result<Self, String> {
        self.validate()?;
        other.validate()?;
        let t = w.clamp(0.0, 1.0);
        let lerp = |a: f32, b: f32| a + (b - a) * t;
        Ok(Self {
            id: if t < 0.5 {
                self.id.clone()
            } else {
                other.id.clone()
            },
            cadence_scale: lerp(self.cadence_scale, other.cadence_scale),
            stride_scale: lerp(self.stride_scale, other.stride_scale),
            posture_pitch_deg: lerp(self.posture_pitch_deg, other.posture_pitch_deg),
            gesture_amplitude: lerp(self.gesture_amplitude, other.gesture_amplitude),
            secondary_intensity: lerp(self.secondary_intensity, other.secondary_intensity),
        })
    }

    pub fn to_motion_layer(&self, weight: f32) -> MotionLayer {
        let mut channels = HashMap::new();
        channels.insert("personality.cadenceScale".into(), self.cadence_scale);
        channels.insert("personality.strideScale".into(), self.stride_scale);
        channels.insert("personality.posturePitchDeg".into(), self.posture_pitch_deg);
        channels.insert(
            "personality.gestureAmplitude".into(),
            self.gesture_amplitude,
        );
        channels.insert(
            "personality.secondaryIntensity".into(),
            self.secondary_intensity,
        );
        MotionLayer {
            id: format!("personality:{}", self.id),
            stage: LayerStage::Overlay,
            priority: -5,
            weight: weight.clamp(0.0, 1.0),
            blend_mode: BlendMode::Override,
            channels,
            ..Default::default()
        }
    }
}

/// Non-linear Animation (NLA) sequence strip scheduling a sampled keyframe sequence with fade-in/out.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NlaMotionClip {
    pub id: String,
    pub start_s: f32,
    pub duration_s: f32,
    #[serde(default)]
    pub blend_in_s: f32,
    #[serde(default)]
    pub blend_out_s: f32,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub stage: LayerStage,
    #[serde(default)]
    pub blend_mode: BlendMode,
    /// Sorted `(local_time_s, MotionLayer)` keyframes.
    pub keyframes: Vec<(f32, MotionLayer)>,
}

fn sample_nla_clip_at(clip: &NlaMotionClip, global_t: f32) -> Option<MotionLayer> {
    let dur = clip.duration_s.max(1e-4);
    let local_t = global_t - clip.start_s;
    if local_t < 0.0 || local_t > dur || clip.keyframes.is_empty() {
        return None;
    }
    let fade_in = if clip.blend_in_s > 1e-4 && local_t < clip.blend_in_s {
        let u = (local_t / clip.blend_in_s).clamp(0.0, 1.0);
        u * u * (3.0 - 2.0 * u)
    } else {
        1.0
    };
    let rem = dur - local_t;
    let fade_out = if clip.blend_out_s > 1e-4 && rem < clip.blend_out_s {
        let u = (rem / clip.blend_out_s).clamp(0.0, 1.0);
        u * u * (3.0 - 2.0 * u)
    } else {
        1.0
    };
    let env_w = (fade_in * fade_out).clamp(0.0, 1.0);
    if env_w <= 1e-5 {
        return None;
    }

    let kfs = &clip.keyframes;
    let (a, b, alpha) = if kfs.len() == 1 || local_t <= kfs[0].0 {
        (&kfs[0].1, &kfs[0].1, 0.0)
    } else if local_t >= kfs[kfs.len() - 1].0 {
        let last = &kfs[kfs.len() - 1].1;
        (last, last, 0.0)
    } else {
        let mut idx = 0usize;
        while idx + 1 < kfs.len() && kfs[idx + 1].0 < local_t {
            idx += 1;
        }
        let (t0, l0) = &kfs[idx];
        let (t1, l1) = &kfs[(idx + 1).min(kfs.len() - 1)];
        let span = (t1 - t0).max(1e-5);
        (l0, l1, ((local_t - t0) / span).clamp(0.0, 1.0))
    };

    let mut out = a.clone();
    out.id = clip.id.clone();
    out.stage = clip.stage;
    out.priority = clip.priority;
    out.blend_mode = clip.blend_mode;
    out.weight = (a.weight + (b.weight - a.weight) * alpha).clamp(0.0, 1.0) * env_w;

    for (ch, &vb) in &b.channels {
        let va = *a.channels.get(ch).unwrap_or(&0.0);
        out.channels.insert(ch.clone(), va + (vb - va) * alpha);
    }
    for (bone, &qb) in &b.bone_rot_offsets {
        let qa = *a.bone_rot_offsets.get(bone).unwrap_or(&Quat::IDENTITY);
        out.bone_rot_offsets
            .insert(bone.clone(), slerp_shortest_path(qa, qb, alpha));
    }
    out.root_motion = match (a.root_motion, b.root_motion) {
        (Some(ra), Some(rb)) => Some(RootMotionState {
            pos: ra.pos.lerp(rb.pos, alpha),
            yaw_rad: lerp_angle_shortest(ra.yaw_rad, rb.yaw_rad, alpha),
            velocity: ra.velocity.lerp(rb.velocity, alpha),
        }),
        (Some(ra), None) => Some(ra),
        (None, Some(rb)) => Some(rb),
        (None, None) => None,
    };
    Some(out)
}

/// Evaluates an NLA clip track with automatic blend-in/blend-out crossfades at `time_s`.
pub fn evaluate_nla_timeline(clips: &[NlaMotionClip], time_s: f32) -> EvaluatedCharacterPose {
    let active_layers: Vec<MotionLayer> = clips
        .iter()
        .filter_map(|c| sample_nla_clip_at(c, time_s))
        .collect();
    evaluate_character_layer_stack(&active_layers)
}

/// Separates accumulated root motion travel from body layers so animations can drive in-place
/// skeletons while world navigation moves the character root transform independently.
pub fn extract_root_motion(layers: &[MotionLayer]) -> (RootMotionState, Vec<MotionLayer>) {
    let evaluated = evaluate_character_layer_stack(layers);
    let mut in_place = layers.to_vec();
    for layer in &mut in_place {
        layer.root_motion = None;
    }
    (evaluated.root, in_place)
}

// ============================================================================
// Full NLA engine (kernels K-MOT7/K-MOT8): tracks, typed strips, 5 blend
// modes, 3 extend modes, repeat/scale/reverse/trim, animated strip
// time/influence, transitions, meta-strips, and bake-down to one ActionClip.
// Times are seconds (Aetheria convention); strip `scale` is a duration scale:
// action time advances at `local / scale`.
// ============================================================================

/// Blender `eNlaStrip_Blend_Mode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NlaBlendMode {
    #[default]
    Replace,
    Add,
    Subtract,
    Multiply,
    Combine,
}

/// Blender `eNlaStrip_Extrapolate_Mode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NlaExtendMode {
    #[default]
    Hold,
    HoldForward,
    Nothing,
}

/// Strip flavour (Blender strip types Clip / Transition / Meta).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NlaStripKind {
    #[default]
    Clip,
    Transition,
    Meta,
}

/// A strip-local F-Curve (animated influence / strip time) plus its spec.
/// Strip-level `FcurveModifierEntry`s are appended to this spec at evaluation
/// (Blender applies strip FModifiers to exactly these curves).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AnimatedCurve {
    pub keys: Vec<ScalarKeyframe>,
    pub spec: FcurveSpec,
}

fn default_one_f32_nla() -> f32 {
    1.0
}

/// One NLA strip. For `Clip` strips `action_id`/`slot_id` reference an
/// [`ActionClip`]; for `Meta` strips `strips` holds the nested strips in
/// meta-local seconds; `Transition` strips blend their neighbouring clips.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NlaStrip {
    pub id: String,
    #[serde(default)]
    pub kind: NlaStripKind,
    #[serde(default)]
    pub action_id: String,
    #[serde(default)]
    pub slot_id: String,
    pub start_s: f32,
    pub end_s: f32,
    #[serde(default)]
    pub action_start_s: f32,
    pub action_end_s: f32,
    #[serde(default = "default_one_f32_nla")]
    pub repeat: f32,
    #[serde(default = "default_one_f32_nla")]
    pub scale: f32,
    #[serde(default)]
    pub reverse: bool,
    #[serde(default)]
    pub blend_in_s: f32,
    #[serde(default)]
    pub blend_out_s: f32,
    #[serde(default)]
    pub blend_mode: NlaBlendMode,
    #[serde(default)]
    pub extend_mode: NlaExtendMode,
    #[serde(default = "default_one_f32_nla")]
    pub influence: f32,
    #[serde(default)]
    pub animated_influence: Option<AnimatedCurve>,
    #[serde(default)]
    pub animated_strip_time: Option<AnimatedCurve>,
    #[serde(default)]
    pub modifiers: Vec<FcurveModifierEntry>,
    #[serde(default)]
    pub channel_mask: Option<HashSet<String>>,
    #[serde(default)]
    pub bone_mask: Option<HashSet<String>>,
    #[serde(default)]
    pub strips: Vec<NlaStrip>,
}

impl Default for NlaStrip {
    fn default() -> Self {
        Self {
            id: String::new(),
            kind: NlaStripKind::Clip,
            action_id: String::new(),
            slot_id: String::new(),
            start_s: 0.0,
            end_s: 1.0,
            action_start_s: 0.0,
            action_end_s: 1.0,
            repeat: 1.0,
            scale: 1.0,
            reverse: false,
            blend_in_s: 0.0,
            blend_out_s: 0.0,
            blend_mode: NlaBlendMode::Replace,
            extend_mode: NlaExtendMode::Hold,
            influence: 1.0,
            animated_influence: None,
            animated_strip_time: None,
            modifiers: Vec::new(),
            channel_mask: None,
            bone_mask: None,
            strips: Vec::new(),
        }
    }
}

impl NlaStrip {
    pub fn clip(
        id: impl Into<String>,
        action_id: impl Into<String>,
        start_s: f32,
        end_s: f32,
        action_start_s: f32,
        action_end_s: f32,
    ) -> Self {
        Self {
            id: id.into(),
            action_id: action_id.into(),
            start_s,
            end_s,
            action_start_s,
            action_end_s,
            ..Default::default()
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        let ctx = format!("NlaStrip '{}'", self.id);
        if self.id.trim().is_empty() {
            return Err("[CHECK] NlaStrip id is required".into());
        }
        if !self.start_s.is_finite() || !self.end_s.is_finite() || self.end_s <= self.start_s {
            return Err(format!("[CHECK] {ctx} requires finite start_s < end_s (got {}..{})", self.start_s, self.end_s));
        }
        if !self.repeat.is_finite() || self.repeat <= 0.0 {
            return Err(format!("[CHECK] {ctx} repeat must be finite and > 0 (got {})", self.repeat));
        }
        if !self.scale.is_finite() || self.scale <= 0.0 {
            return Err(format!("[CHECK] {ctx} scale must be finite and > 0 (got {})", self.scale));
        }
        match self.kind {
            NlaStripKind::Clip if self.action_id.trim().is_empty() => {
                return Err(format!("[CHECK] {ctx} Clip strip requires action_id"));
            }
            NlaStripKind::Meta if self.strips.is_empty() => {
                return Err(format!("[CHECK] {ctx} Meta strip requires nested strips"));
            }
            _ => {}
        }
        for child in &self.strips {
            child.validate()?;
        }
        Ok(())
    }
}

/// One NLA track (stack order bottom → top as stored in [`NlaStack`]).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NlaTrack {
    pub name: String,
    pub muted: bool,
    pub solo: bool,
    pub protected: bool,
    pub strips: Vec<NlaStrip>,
}

/// Ordered NLA stack evaluated by [`evaluate_nla_stack`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NlaStack {
    pub tracks: Vec<NlaTrack>,
}

impl NlaStack {
    pub fn validate(&self) -> Result<(), String> {
        for track in &self.tracks {
            for strip in &track.strips {
                strip.validate()?;
            }
        }
        Ok(())
    }
}

fn smoothstep01(u: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

fn eval_animated_curve(
    curve: &AnimatedCurve,
    strip_modifiers: &[FcurveModifierEntry],
    t: f32,
    default: f32,
) -> f32 {
    if curve.keys.is_empty() {
        return default;
    }
    let mut spec = curve.spec.clone();
    spec.modifiers.extend(strip_modifiers.iter().cloned());
    interpolate_keyframes_scalar_ex(&curve.keys, t, default, &spec)
}

/// Maps global time to action time for a Clip strip; `None` when the strip is
/// inactive at `t` under its extend mode. See module docs for scale semantics.
/// `hold_before` gates pre-start Hold extrapolation: within a sequenced track
/// only the first clip may hold its first frame backwards (later clips must
/// not appear before their start and overwrite transitions/predecessors).
fn strip_action_time(strip: &NlaStrip, t: f32, hold_before: bool) -> Option<f32> {
    let span = strip.end_s - strip.start_s;
    if !(span > 0.0) || !t.is_finite() {
        return None;
    }
    let initial = if strip.reverse {
        strip.action_end_s
    } else {
        strip.action_start_s
    };
    if t < strip.start_s {
        return match strip.extend_mode {
            NlaExtendMode::Nothing | NlaExtendMode::HoldForward => None,
            NlaExtendMode::Hold => {
                if hold_before {
                    Some(initial)
                } else {
                    None
                }
            }
        };
    }
    if t > strip.end_s && strip.extend_mode == NlaExtendMode::Nothing {
        return None;
    }
    if let Some(curve) = &strip.animated_strip_time {
        let at = eval_animated_curve(curve, &strip.modifiers, t, initial);
        return Some(at.clamp(strip.action_start_s, strip.action_end_s));
    }
    let local = t - strip.start_s;
    let cycle = (strip.action_end_s - strip.action_start_s).max(0.0);
    if cycle <= 1e-9 {
        return Some(strip.action_start_s);
    }
    let scale = if strip.scale.is_finite() && strip.scale > 0.0 { strip.scale } else { 1.0 };
    let repeat = strip.repeat.max(1e-6);
    let total = cycle * repeat;
    let mut played = local / scale;
    if played < 0.0 {
        played = 0.0;
    }
    let past_end = t > strip.end_s;
    if played > total {
        match strip.extend_mode {
            NlaExtendMode::Hold | NlaExtendMode::HoldForward => played = total,
            NlaExtendMode::Nothing => return None,
        }
    }
    let _ = past_end;
    let pos = if played >= total && (played - total).abs() <= 1e-9 {
        cycle
    } else {
        played % cycle
    };
    Some(if strip.reverse {
        strip.action_end_s - pos
    } else {
        strip.action_start_s + pos
    })
}

fn strip_weight(strip: &NlaStrip, t: f32) -> f32 {
    let base = match &strip.animated_influence {
        Some(curve) => eval_animated_curve(curve, &strip.modifiers, t, strip.influence),
        None => strip.influence,
    };
    let mut w = if base.is_finite() { base.clamp(0.0, 1.0) } else { 1.0 };
    let span = strip.end_s - strip.start_s;
    if t >= strip.start_s && t <= strip.end_s && span > 0.0 {
        let local = t - strip.start_s;
        if strip.blend_in_s > 1e-6 && local < strip.blend_in_s {
            w = w.min(smoothstep01(local / strip.blend_in_s));
        }
        let rem = span - local;
        if strip.blend_out_s > 1e-6 && rem < strip.blend_out_s {
            w = w.min(smoothstep01(rem / strip.blend_out_s));
        }
    }
    w
}

fn is_scale_channel(path: &str) -> bool {
    path.contains(".scale") || path.ends_with("scale") || path.ends_with("/scale")
}

fn blend_scalar(cur: f32, val: f32, w: f32, mode: NlaBlendMode, path: &str) -> f32 {
    match mode {
        NlaBlendMode::Replace => cur + (val - cur) * w,
        NlaBlendMode::Add => cur + val * w,
        NlaBlendMode::Subtract => cur - val * w,
        NlaBlendMode::Multiply => {
            if val > 0.0 {
                cur * val.powf(w)
            } else {
                cur * (1.0 + (val - 1.0) * w)
            }
        }
        NlaBlendMode::Combine => {
            if is_scale_channel(path) {
                if val > 0.0 {
                    cur * val.powf(w)
                } else {
                    cur * (1.0 + (val - 1.0) * w)
                }
            } else {
                cur + val * w
            }
        }
    }
}

pub(crate) fn blend_layer_into(
    acc: &mut EvaluatedCharacterPose,
    has_root: &mut bool,
    layer: &MotionLayer,
    mode: NlaBlendMode,
    weight: f32,
    channel_mask: &Option<HashSet<String>>,
    bone_mask: &Option<HashSet<String>>,
) {
    let w = weight.clamp(0.0, 1.0);
    if w <= 1e-6 {
        return;
    }
    acc.active_layers.push(layer.id.clone());
    if let Some(rm) = layer.root_motion {
        if !*has_root {
            acc.root = RootMotionState {
                pos: acc.root.pos.lerp(rm.pos, w),
                yaw_rad: acc.root.yaw_rad + (rm.yaw_rad - acc.root.yaw_rad) * w,
                velocity: acc.root.velocity.lerp(rm.velocity, w),
            };
            *has_root = true;
        } else {
            match mode {
                NlaBlendMode::Subtract => {
                    acc.root.pos -= rm.pos * w;
                    acc.root.yaw_rad -= rm.yaw_rad * w;
                    acc.root.velocity -= rm.velocity * w;
                }
                NlaBlendMode::Multiply => {
                    acc.root.pos = acc.root.pos.lerp(acc.root.pos * rm.pos, w);
                    acc.root.yaw_rad += (rm.yaw_rad - acc.root.yaw_rad) * w;
                    acc.root.velocity = acc.root.velocity.lerp(acc.root.velocity * rm.velocity, w);
                }
                NlaBlendMode::Add | NlaBlendMode::Combine => {
                    acc.root.pos += rm.pos * w;
                    acc.root.yaw_rad += rm.yaw_rad * w;
                    acc.root.velocity += rm.velocity * w;
                }
                NlaBlendMode::Replace => {
                    acc.root.pos = acc.root.pos.lerp(rm.pos, w);
                    acc.root.yaw_rad = lerp_angle_shortest(acc.root.yaw_rad, rm.yaw_rad, w);
                    acc.root.velocity = acc.root.velocity.lerp(rm.velocity, w);
                }
            }
        }
    }
    for (ch, &val) in &layer.channels {
        if !val.is_finite() {
            continue;
        }
        if let Some(mask) = channel_mask {
            if !mask.contains(ch) {
                continue;
            }
        }
        let default_cur = match mode {
            NlaBlendMode::Multiply => 1.0,
            NlaBlendMode::Combine if is_scale_channel(ch) => 1.0,
            _ => 0.0,
        };
        let cur = *acc.channels.get(ch).unwrap_or(&default_cur);
        acc.channels.insert(ch.clone(), blend_scalar(cur, val, w, mode, ch));
    }
    for (bone, &q) in &layer.bone_rot_offsets {
        if let Some(mask) = bone_mask {
            if !mask.contains(bone) {
                continue;
            }
        }
        let cur = *acc.bone_rot_offsets.get(bone).unwrap_or(&Quat::IDENTITY);
        let next = match mode {
            NlaBlendMode::Replace => slerp_shortest_path(cur, q, w),
            NlaBlendMode::Subtract => {
                let inv = slerp_shortest_path(Quat::IDENTITY, q.inverse(), w);
                (cur * inv).normalize()
            }
            NlaBlendMode::Add | NlaBlendMode::Multiply | NlaBlendMode::Combine => {
                (cur * slerp_shortest_path(Quat::IDENTITY, q, w)).normalize()
            }
        };
        acc.bone_rot_offsets.insert(bone.clone(), next);
    }
}

fn sample_clip_layer(
    strip: &NlaStrip,
    actions: &BTreeMap<String, ActionClip>,
    t: f32,
    hold_before: bool,
) -> Option<MotionLayer> {
    let action = actions.get(&strip.action_id)?;
    let at = strip_action_time(strip, t, hold_before)?;
    let mut layer = action.sample_slot_layer(&strip.slot_id, at)?;
    layer.id = strip.id.clone();
    layer.weight = strip_weight(strip, t);
    Some(layer)
}

fn blend_two_layers(a: &MotionLayer, b: &MotionLayer, u: f32, id: &str) -> MotionLayer {
    let mut out = MotionLayer {
        id: id.to_string(),
        stage: b.stage,
        priority: b.priority,
        weight: 1.0,
        blend_mode: b.blend_mode,
        ..Default::default()
    };
    let mut channels = a.channels.clone();
    for (ch, &vb) in &b.channels {
        let va = *a.channels.get(ch).unwrap_or(&0.0);
        channels.insert(ch.clone(), va + (vb - va) * u);
    }
    out.channels = channels;
    let mut bones = a.bone_rot_offsets.clone();
    for (bone, &qb) in &b.bone_rot_offsets {
        let qa = *a.bone_rot_offsets.get(bone).unwrap_or(&Quat::IDENTITY);
        bones.insert(bone.clone(), slerp_shortest_path(qa, qb, u));
    }
    out.bone_rot_offsets = bones;
    out.root_motion = match (a.root_motion, b.root_motion) {
        (Some(ra), Some(rb)) => Some(RootMotionState {
            pos: ra.pos.lerp(rb.pos, u),
            yaw_rad: lerp_angle_shortest(ra.yaw_rad, rb.yaw_rad, u),
            velocity: ra.velocity.lerp(rb.velocity, u),
        }),
        (Some(ra), None) => Some(ra),
        (None, Some(rb)) => Some(rb),
        (None, None) => None,
    };
    out
}

fn evaluate_nla_stack_inner(
    stack: &NlaStack,
    actions: &BTreeMap<String, ActionClip>,
    t: f32,
) -> (EvaluatedCharacterPose, bool) {
    let mut acc = EvaluatedCharacterPose::default();
    let mut has_root = false;
    let solo_active = stack.tracks.iter().any(|tr| tr.solo);
    for track in &stack.tracks {
        if track.muted || (solo_active && !track.solo) {
            continue;
        }
        // Stable sort by start time (stored order breaks ties).
        let mut order: Vec<(usize, &NlaStrip)> = track.strips.iter().enumerate().collect();
        order.sort_by(|(ia, a), (ib, b)| a.start_s.total_cmp(&b.start_s).then_with(|| ia.cmp(ib)));
        for (pos, strip) in order.iter().map(|(_, s)| *s).enumerate() {
            match strip.kind {
                NlaStripKind::Clip => {
                    let hold_before = !order[..pos]
                        .iter()
                        .any(|(_, s)| s.kind == NlaStripKind::Clip);
                    if let Some(layer) = sample_clip_layer(strip, actions, t, hold_before) {
                        blend_layer_into(&mut acc, &mut has_root, &layer, strip.blend_mode, layer.weight, &strip.channel_mask, &strip.bone_mask);
                    }
                }
                NlaStripKind::Transition => {
                    if t < strip.start_s || t > strip.end_s {
                        continue;
                    }
                    let prev = order[..pos]
                        .iter()
                        .rev()
                        .map(|(_, s)| *s)
                        .find(|s| s.kind == NlaStripKind::Clip);
                    let next = order[pos + 1..]
                        .iter()
                        .map(|(_, s)| *s)
                        .find(|s| s.kind == NlaStripKind::Clip);
                    let (Some(prev), Some(next)) = (prev, next) else {
                        continue;
                    };
                    let (Some(pa), Some(na)) = (actions.get(&prev.action_id), actions.get(&next.action_id)) else {
                        continue;
                    };
                    let Some(la) = pa.sample_slot_layer(&prev.slot_id, prev.action_end_s) else { continue };
                    let Some(lb) = na.sample_slot_layer(&next.slot_id, next.action_start_s) else { continue };
                    let span = (strip.end_s - strip.start_s).max(1e-6);
                    let u = smoothstep01((t - strip.start_s) / span);
                    let layer = blend_two_layers(&la, &lb, u, &strip.id);
                    let w = strip_weight(strip, t);
                    blend_layer_into(&mut acc, &mut has_root, &layer, strip.blend_mode, w, &strip.channel_mask, &strip.bone_mask);
                }
                NlaStripKind::Meta => {
                    let sub = NlaStack {
                        tracks: vec![NlaTrack {
                            name: track.name.clone(),
                            strips: strip.strips.clone(),
                            ..Default::default()
                        }],
                    };
                    let (pose, sub_has_root) = evaluate_nla_stack_inner(&sub, actions, t - strip.start_s);
                    let mut layer = MotionLayer {
                        id: strip.id.clone(),
                        stage: strip_stage_of(strip),
                        weight: 1.0,
                        channels: pose.channels,
                        bone_rot_offsets: pose.bone_rot_offsets,
                        root_motion: if sub_has_root { Some(pose.root) } else { None },
                        ..Default::default()
                    };
                    let w = strip_weight(strip, t);
                    layer.weight = w;
                    blend_layer_into(&mut acc, &mut has_root, &layer, strip.blend_mode, w, &strip.channel_mask, &strip.bone_mask);
                }
            }
        }
    }
    (acc, has_root)
}

fn strip_stage_of(_strip: &NlaStrip) -> LayerStage {
    LayerStage::Action
}

/// Evaluates a full NLA stack at `time_s` (tracks bottom → top; solo silences
/// non-solo tracks; muted tracks are skipped; `protected` is editor metadata
/// and does not affect evaluation).
pub fn evaluate_nla_stack(
    stack: &NlaStack,
    actions: &BTreeMap<String, ActionClip>,
    time_s: f32,
) -> EvaluatedCharacterPose {
    evaluate_nla_stack_inner(stack, actions, time_s).0
}

/// Generates `Transition` strips between adjacent Clip strips of a track
/// (blend window ending at the next clip's start). Returns how many were added.
pub fn auto_blend_transitions(track: &mut NlaTrack, blend_s: f32) -> usize {
    if !(blend_s > 0.0) {
        return 0;
    }
    let mut clips: Vec<(f32, String)> = track
        .strips
        .iter()
        .filter(|s| s.kind == NlaStripKind::Clip)
        .map(|s| (s.end_s, s.id.clone()))
        .collect();
    clips.sort_by(|a, b| a.0.total_cmp(&b.0));
    let starts: Vec<(f32, String)> = {
        let mut v: Vec<(f32, String)> = track
            .strips
            .iter()
            .filter(|s| s.kind == NlaStripKind::Clip)
            .map(|s| (s.start_s, s.id.clone()))
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        v
    };
    let mut added = 0usize;
    for (i, (next_start, next_id)) in starts.iter().enumerate() {
        let _ = i;
        let has_prev = clips.iter().any(|(end, id)| id != next_id && *end <= *next_start + 1e-6);
        if !has_prev {
            continue;
        }
        let start = (*next_start - blend_s).max(0.0);
        if start >= *next_start {
            continue;
        }
        track.strips.push(NlaStrip {
            id: format!("trans_to_{next_id}"),
            kind: NlaStripKind::Transition,
            start_s: start,
            end_s: *next_start,
            blend_mode: NlaBlendMode::Replace,
            extend_mode: NlaExtendMode::Nothing,
            ..Default::default()
        });
        added += 1;
    }
    added
}

/// NLA Bake Down: samples the live stack at `fps` over `[t0, t1]` into one
/// clean [`ActionClip`] (single `default` slot). Evaluated at the bake sample
/// times, the baked clip reproduces the live pose exactly (keys land on the
/// sample grid), which is the gate for export/edit round-trips.
pub fn bake_nla_to_action(
    stack: &NlaStack,
    actions: &BTreeMap<String, ActionClip>,
    id: impl Into<String>,
    name: impl Into<String>,
    fps: f32,
    t0: f32,
    t1: f32,
) -> Result<ActionClip, String> {
    if !fps.is_finite() || fps <= 0.0 {
        return Err("[CHECK] bake_nla_to_action fps must be finite and > 0".into());
    }
    if !t0.is_finite() || !t1.is_finite() || t1 <= t0 {
        return Err("[CHECK] bake_nla_to_action requires finite t0 < t1".into());
    }
    stack.validate()?;
    let steps = ((t1 - t0) * fps).ceil() as u64;
    if steps > 1_000_000 {
        return Err("[CHECK] bake_nla_to_action exceeds 1e6 samples".into());
    }
    let mut times: Vec<f32> = Vec::with_capacity(steps as usize + 1);
    for i in 0..=steps {
        times.push(if i == steps { t1 } else { t0 + i as f32 / fps });
    }
    let mut channel_series: BTreeMap<String, Vec<(f32, f32)>> = BTreeMap::new();
    let mut bone_series: BTreeMap<String, Vec<(f32, Quat)>> = BTreeMap::new();
    let mut root_series: Vec<(f32, RootMotionState)> = Vec::new();
    for &tt in &times {
        let pose = evaluate_nla_stack(stack, actions, tt);
        for (ch, &v) in &pose.channels {
            channel_series.entry(ch.clone()).or_default().push((tt, v));
        }
        for (bone, &q) in &pose.bone_rot_offsets {
            bone_series.entry(bone.clone()).or_default().push((tt, q));
        }
        root_series.push((tt, pose.root));
    }
    let mut clip = ActionClip::new(id, name, fps, (t0 * fps, t1 * fps));
    for (ch, series) in channel_series {
        let keys: Vec<ScalarKeyframe> = series
            .iter()
            .map(|(tt, v)| {
                let mut k = ScalarKeyframe::new(*tt, *v);
                k.interpolation = Some(crate::core::interpolation::InterpMode::Linear);
                k
            })
            .collect();
        clip.set_channel("", &ch, keys)?;
    }
    for (bone, series) in bone_series {
        clip.set_bone_rot_keys("", &bone, series)?;
    }
    if !root_series.is_empty() {
        if let Some(bag) = clip.slots.get_mut("default") {
            bag.root_keys = root_series;
        } else {
            let mut bag = crate::core::action::ActionChannelBag::default();
            bag.root_keys = root_series;
            clip.slots.insert("default".into(), bag);
        }
    }
    clip.validate()?;
    Ok(clip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combines_walk_gesture_head_turn_ik_and_secondary_spring_without_conflict() {
        let mut walk_ch = HashMap::new();
        walk_ch.insert("crouch".into(), 0.08);
        walk_ch.insert("armR.raise".into(), 0.15);

        let mut gesture_ch = HashMap::new();
        gesture_ch.insert("armR.raise".into(), 0.90);

        let mut head_ch = HashMap::new();
        head_ch.insert("headYaw".into(), 24.0);

        let mut ik_bones = HashMap::new();
        ik_bones.insert("HandR".into(), Quat::from_rotation_x(0.45));

        let mut spring_bones = HashMap::new();
        spring_bones.insert("tail_0".into(), Quat::from_rotation_y(0.25));

        // Intentionally supply layers out of stage order to prove deterministic ordering
        let layers = vec![
            MotionLayer {
                id: "tail_spring".into(),
                stage: LayerStage::SecondarySpring,
                weight: 0.8,
                blend_mode: BlendMode::Additive,
                bone_rot_offsets: spring_bones,
                ..Default::default()
            },
            MotionLayer {
                id: "hand_ik".into(),
                stage: LayerStage::Ik,
                weight: 1.0,
                blend_mode: BlendMode::Override,
                bone_rot_offsets: ik_bones,
                ..Default::default()
            },
            MotionLayer {
                id: "head_turn".into(),
                stage: LayerStage::Overlay,
                priority: 10,
                weight: 0.5,
                blend_mode: BlendMode::Additive,
                channels: head_ch,
                ..Default::default()
            },
            MotionLayer {
                id: "wave_gesture".into(),
                stage: LayerStage::Overlay,
                priority: 1,
                weight: 1.0,
                blend_mode: BlendMode::Override,
                channels: gesture_ch,
                ..Default::default()
            },
            MotionLayer {
                id: "walk_loco".into(),
                stage: LayerStage::Locomotion,
                weight: 1.0,
                blend_mode: BlendMode::Override,
                root_motion: Some(RootMotionState {
                    pos: Vec3::new(0.0, 0.0, 1.4),
                    yaw_rad: 0.2,
                    velocity: Vec3::new(0.0, 0.0, 1.1),
                }),
                channels: walk_ch,
                ..Default::default()
            },
        ];

        let pose = evaluate_character_layer_stack(&layers);
        // Root travel preserved intact despite overlays
        assert!((pose.root.pos.z - 1.4).abs() < 1e-5);
        // Crouch from locomotion preserved, armR.raise overridden by wave_gesture
        assert!((pose.channels["crouch"] - 0.08).abs() < 1e-5);
        assert!((pose.channels["armR.raise"] - 0.90).abs() < 1e-5);
        // Additive head turn applied with weight 0.5 -> 12 deg
        assert!((pose.channels["headYaw"] - 12.0).abs() < 1e-4);
        // IK & secondary spring bones both present
        assert!(pose.bone_rot_offsets["HandR"].angle_between(Quat::from_rotation_x(0.45)) < 1e-4);
        assert!(pose.bone_rot_offsets["tail_0"].angle_between(Quat::from_rotation_y(0.20)) < 1e-3);
        assert_eq!(pose.active_layers[0], "walk_loco");
        assert_eq!(pose.active_layers.last().unwrap(), "tail_spring");

        let confident = MotionPersonalitySpec {
            id: "confident".into(),
            cadence_scale: 1.08,
            stride_scale: 1.15,
            posture_pitch_deg: -4.0,
            gesture_amplitude: 1.25,
            secondary_intensity: 0.9,
        };
        let shy = MotionPersonalitySpec {
            id: "shy".into(),
            cadence_scale: 0.85,
            stride_scale: 0.80,
            posture_pitch_deg: 10.0,
            gesture_amplitude: 0.55,
            secondary_intensity: 1.1,
        };
        let blended = confident.blend(&shy, 0.5).unwrap();
        assert!((blended.stride_scale - 0.975).abs() < 1e-4);
        let layered = evaluate_character_layer_stack(&[blended.to_motion_layer(1.0)]);
        assert!((layered.channels["personality.strideScale"] - 0.975).abs() < 1e-4);
        let bad_p = MotionPersonalitySpec {
            cadence_scale: 9.0,
            ..confident
        };
        assert!(bad_p.validate().unwrap_err().contains("[CHECK]"));
    }

    #[test]
    fn nla_timeline_crossfades_and_extract_root_motion_separates_travel() {
        let mut walk_kf0 = MotionLayer {
            id: "w".into(),
            stage: LayerStage::Locomotion,
            weight: 1.0,
            root_motion: Some(RootMotionState {
                pos: Vec3::new(0.0, 0.0, 0.0),
                yaw_rad: 0.0,
                velocity: Vec3::new(0.0, 0.0, 1.0),
            }),
            ..Default::default()
        };
        walk_kf0.bone_rot_offsets.insert("thigh_l".into(), Quat::IDENTITY);
        let mut walk_kf1 = walk_kf0.clone();
        walk_kf1.root_motion.as_mut().unwrap().pos = Vec3::new(0.0, 0.0, 2.0);
        walk_kf1
            .bone_rot_offsets
            .insert("thigh_l".into(), Quat::from_rotation_x(0.6));

        let mut wave_kf = MotionLayer {
            id: "wave".into(),
            stage: LayerStage::Action,
            weight: 1.0,
            ..Default::default()
        };
        wave_kf
            .bone_rot_offsets
            .insert("upper_arm_r".into(), Quat::from_rotation_z(1.2));

        let clips = vec![
            NlaMotionClip {
                id: "walk_strip".into(),
                start_s: 0.0,
                duration_s: 2.0,
                blend_in_s: 0.0,
                blend_out_s: 0.5,
                priority: 0,
                stage: LayerStage::Locomotion,
                blend_mode: BlendMode::Override,
                keyframes: vec![(0.0, walk_kf0.clone()), (2.0, walk_kf1.clone())],
            },
            NlaMotionClip {
                id: "wave_strip".into(),
                start_s: 1.5,
                duration_s: 1.0,
                blend_in_s: 0.5,
                blend_out_s: 0.0,
                priority: 1,
                stage: LayerStage::Action,
                blend_mode: BlendMode::Additive,
                keyframes: vec![(0.0, wave_kf)],
            },
        ];

        let mid = evaluate_nla_timeline(&clips, 1.75);
        assert!(mid.root.pos.z > 1.5 && mid.root.pos.z < 1.9);
        assert!(mid.active_layers.iter().any(|s| s == "walk_strip"));
        assert!(mid.active_layers.iter().any(|s| s == "wave_strip"));

        let (root, in_place) = extract_root_motion(&[walk_kf1]);
        assert!((root.pos.z - 2.0).abs() < 1e-5);
        assert!(in_place[0].root_motion.is_none());
        let body_eval = evaluate_character_layer_stack(&in_place);
        assert!((body_eval.root.pos.z).abs() < 1e-6);
    }

    #[test]
    fn kmot7_nla_blend_modes_repeat_extend_masks_and_solo() {
        use crate::core::interpolation::{InterpMode, ScalarKeyframe};
        fn lin(t: f32, v: f32) -> ScalarKeyframe {
            let mut k = ScalarKeyframe::new(t, v);
            k.interpolation = Some(InterpMode::Linear);
            k
        }
        let mut walk = ActionClip::new("walk", "Walk", 30.0, (0.0, 60.0));
        walk.set_channel("", "legL", vec![lin(0.0, 0.0), lin(2.0, 10.0)]).unwrap();
        walk.set_channel("", "hero.scale", vec![lin(0.0, 1.5), lin(2.0, 1.5)]).unwrap();
        walk.set_bone_rot_keys("", "thigh_l", vec![(0.0, Quat::IDENTITY), (2.0, Quat::from_rotation_x(1.0))]).unwrap();
        let mut wave = ActionClip::new("wave", "Wave", 30.0, (0.0, 30.0));
        wave.set_channel("", "legL", vec![lin(0.0, 100.0)]).unwrap();
        wave.set_channel("", "armR", vec![lin(0.0, 7.0)]).unwrap();
        wave.set_bone_rot_keys("", "HandR", vec![(0.0, Quat::from_rotation_z(0.8))]).unwrap();
        let mut actions = BTreeMap::new();
        actions.insert("walk".into(), walk);
        actions.insert("wave".into(), wave);

        let strip = |id: &str, action: &str, start: f32, end: f32| {
            NlaStrip::clip(id, action, start, end, 0.0, 2.0)
        };

        // Repeat=2 over span 4s: t=3 -> action t=1 -> legL=5.
        let mut rep = strip("w", "walk", 0.0, 4.0);
        rep.repeat = 2.0;
        let stack = NlaStack { tracks: vec![NlaTrack { name: "base".into(), strips: vec![rep], ..Default::default() }] };
        let pose = evaluate_nla_stack(&stack, &actions, 3.0);
        assert!((pose.channels["legL"] - 5.0).abs() < 1e-4, "legL={}", pose.channels["legL"]);
        // Hold after end: t=9 holds the end pose (legL at action end of last cycle = 10 at pos=cycle? played>total clamp -> pos=cycle -> action_end=2 -> 10).
        let pose = evaluate_nla_stack(&stack, &actions, 9.0);
        assert!((pose.channels["legL"] - 10.0).abs() < 1e-4, "hold legL={}", pose.channels["legL"]);

        // Extend Nothing: inactive before start.
        let mut nothing = strip("n", "walk", 2.0, 4.0);
        nothing.extend_mode = NlaExtendMode::Nothing;
        let stack2 = NlaStack { tracks: vec![NlaTrack { name: "t".into(), strips: vec![nothing], ..Default::default() }] };
        assert!(evaluate_nla_stack(&stack2, &actions, 1.0).channels.is_empty());

        // Blend modes over a Replace base of 10 (walk end): Subtract 3 -> 7 (wave legL=100 constant? use dedicated const actions instead).
        let mut base = ActionClip::new("base", "B", 30.0, (0.0, 30.0));
        base.set_channel("", "x", vec![lin(0.0, 10.0)]).unwrap();
        base.set_channel("", "hero.scale", vec![lin(0.0, 1.5)]).unwrap();
        let mut delta = ActionClip::new("delta", "D", 30.0, (0.0, 30.0));
        delta.set_channel("", "x", vec![lin(0.0, 3.0)]).unwrap();
        delta.set_channel("", "hero.scale", vec![lin(0.0, 2.0)]).unwrap();
        actions.insert("base".into(), base);
        actions.insert("delta".into(), delta);
        let mk = |mode: NlaBlendMode| {
            let mut a = NlaStrip::clip("a", "base", 0.0, 2.0, 0.0, 1.0);
            a.blend_mode = NlaBlendMode::Replace;
            let mut b = NlaStrip::clip("b", "delta", 0.0, 2.0, 0.0, 1.0);
            b.blend_mode = mode;
            NlaStack { tracks: vec![
                NlaTrack { name: "t1".into(), strips: vec![a], ..Default::default() },
                NlaTrack { name: "t2".into(), strips: vec![b], ..Default::default() },
            ] }
        };
        assert!((evaluate_nla_stack(&mk(NlaBlendMode::Subtract), &actions, 1.0).channels["x"] - 7.0).abs() < 1e-4);
        assert!((evaluate_nla_stack(&mk(NlaBlendMode::Multiply), &actions, 1.0).channels["x"] - 30.0).abs() < 1e-4);
        let combined = evaluate_nla_stack(&mk(NlaBlendMode::Combine), &actions, 1.0);
        assert!((combined.channels["x"] - 13.0).abs() < 1e-4, "combine x={}", combined.channels["x"]);
        assert!((combined.channels["hero.scale"] - 3.0).abs() < 1e-4, "combine scale={}", combined.channels["hero.scale"]);

        // Bone mask: wave strip masked to HandR only adds the bone, not armR channel from walk tracks below.
        let mut wave_strip = strip("wave", "wave", 0.0, 1.0);
        wave_strip.blend_mode = NlaBlendMode::Add;
        wave_strip.bone_mask = Some(HashSet::from(["HandR".to_string()]));
        wave_strip.channel_mask = Some(HashSet::from(["nonexistent".to_string()]));
        let masked = NlaStack { tracks: vec![NlaTrack { name: "t".into(), strips: vec![wave_strip], ..Default::default() }] };
        let pose = evaluate_nla_stack(&masked, &actions, 0.5);
        assert!(pose.bone_rot_offsets.contains_key("HandR"));
        assert!(!pose.channels.contains_key("armR"), "mask must exclude armR, got {:?}", pose.channels.keys().collect::<Vec<_>>());

        // Muted track skipped; solo track silences others.
        let mut muted = strip("m", "wave", 0.0, 1.0);
        muted.id = "m".into();
        let stack_muted = NlaStack { tracks: vec![NlaTrack { name: "t".into(), muted: true, strips: vec![muted], ..Default::default() }] };
        assert!(evaluate_nla_stack(&stack_muted, &actions, 0.5).channels.is_empty());
    }

    #[test]
    fn kmot8_nla_transition_meta_animated_time_and_bake() {
        use crate::core::interpolation::{InterpMode, ScalarKeyframe};
        fn lin(t: f32, v: f32) -> ScalarKeyframe {
            let mut k = ScalarKeyframe::new(t, v);
            k.interpolation = Some(InterpMode::Linear);
            k
        }
        let mut a_clip = ActionClip::new("a", "A", 30.0, (0.0, 30.0));
        a_clip.set_channel("", "x", vec![lin(0.0, 0.0), lin(1.0, 10.0)]).unwrap();
        let mut b_clip = ActionClip::new("b", "B", 30.0, (0.0, 30.0));
        b_clip.set_channel("", "x", vec![lin(0.0, 20.0), lin(1.0, 20.0)]).unwrap();
        let mut actions = BTreeMap::new();
        actions.insert("a".into(), a_clip);
        actions.insert("b".into(), b_clip);

        // Auto transition between A [0,1] and B [2,3]: blend window [1.5,2].
        let mut track = NlaTrack {
            name: "t".into(),
            strips: vec![
                NlaStrip::clip("sa", "a", 0.0, 1.0, 0.0, 1.0),
                NlaStrip::clip("sb", "b", 2.0, 3.0, 0.0, 1.0),
            ],
            ..Default::default()
        };
        let added = auto_blend_transitions(&mut track, 0.5);
        assert_eq!(added, 1);
        let stack = NlaStack { tracks: vec![track] };
        // Midpoint of transition: smoothstep(0.5)=0.5 -> (10+20)/2=15 blended Replace over held A(=10?) -> transition layer 15 replaces.
        let mid = evaluate_nla_stack(&stack, &actions, 1.75);
        assert!((mid.channels["x"] - 15.0).abs() < 0.5, "transition mid x={}", mid.channels["x"]);

        // Animated strip time: slow-start curve holds action time near 0 until t=1.
        let mut slow = NlaStrip::clip("sa", "a", 0.0, 2.0, 0.0, 1.0);
        slow.animated_strip_time = Some(AnimatedCurve {
            keys: vec![lin(0.0, 0.0), lin(1.0, 0.0), lin(2.0, 1.0)],
            spec: FcurveSpec::default(),
        });
        let stack_slow = NlaStack { tracks: vec![NlaTrack { name: "t".into(), strips: vec![slow], ..Default::default() }] };
        let early = evaluate_nla_stack(&stack_slow, &actions, 0.5);
        assert!((early.channels["x"]).abs() < 1e-4, "animated time early x={}", early.channels["x"]);

        // Animated influence ramps 0 -> 1: at t=0 influence 0 (no contribution).
        let mut inf = NlaStrip::clip("sa", "a", 0.0, 2.0, 0.0, 1.0);
        inf.animated_influence = Some(AnimatedCurve {
            keys: vec![lin(0.0, 0.0), lin(2.0, 1.0)],
            spec: FcurveSpec::default(),
        });
        let stack_inf = NlaStack { tracks: vec![NlaTrack { name: "t".into(), strips: vec![inf], ..Default::default() }] };
        assert!(!evaluate_nla_stack(&stack_inf, &actions, 0.0).channels.contains_key("x"));

        // Meta strip wraps A and evaluates it (offset start).
        let meta = NlaStrip {
            id: "meta".into(),
            kind: NlaStripKind::Meta,
            start_s: 5.0,
            end_s: 6.0,
            strips: vec![NlaStrip::clip("inner", "a", 0.0, 1.0, 0.0, 1.0)],
            blend_mode: NlaBlendMode::Replace,
            extend_mode: NlaExtendMode::Nothing,
            ..Default::default()
        };
        let stack_meta = NlaStack { tracks: vec![NlaTrack { name: "t".into(), strips: vec![meta], ..Default::default() }] };
        let mp = evaluate_nla_stack(&stack_meta, &actions, 5.5);
        assert!((mp.channels["x"] - 5.0).abs() < 1e-4, "meta x={}", mp.channels["x"]);

        // Bake-down reproduces live evaluation at bake sample times (< 1e-4).
        let baked = bake_nla_to_action(&stack, &actions, "baked", "Baked", 10.0, 0.0, 3.0).unwrap();
        baked.validate().unwrap();
        for tt in [0.0, 0.5, 1.75, 2.5, 3.0] {
            let live = evaluate_nla_stack(&stack, &actions, tt);
            let from_bake = baked.sample_slot_channels("", tt);
            if let Some(&lv) = live.channels.get("x") {
                let bv = from_bake["x"];
                assert!((lv - bv).abs() < 1e-3, "t={tt} live={lv} baked={bv}");
            }
        }
    }

    #[test]
    fn nla_hold_forward_stops_before_start_and_clamps_after_end() {
        use crate::core::interpolation::{InterpMode, ScalarKeyframe};
        fn lin(t: f32, v: f32) -> ScalarKeyframe {
            let mut k = ScalarKeyframe::new(t, v);
            k.interpolation = Some(InterpMode::Linear);
            k
        }
        let mut a = ActionClip::new("a", "ActA", 30.0, (0.0, 30.0));
        a.set_channel("", "x", vec![lin(0.0, 0.0), lin(1.0, 10.0)]).unwrap();
        let mut actions = BTreeMap::new();
        actions.insert("a".into(), a);

        let mut hf = NlaStrip::clip("hf", "a", 2.0, 4.0, 0.0, 1.0);
        hf.repeat = 2.0;
        hf.extend_mode = NlaExtendMode::HoldForward;
        let stack = NlaStack {
            tracks: vec![NlaTrack { name: "t".into(), strips: vec![hf], ..Default::default() }],
        };
        // Blender anim_sys.cc: HoldForward produces nothing before strip start, and clamps after strip end.
        assert!(!evaluate_nla_stack(&stack, &actions, 1.0).channels.contains_key("x"));
        let at_end = evaluate_nla_stack(&stack, &actions, 4.0).channels["x"];
        let far_past = evaluate_nla_stack(&stack, &actions, 99.5).channels["x"];
        assert!((at_end - 10.0).abs() < 1e-4 && (far_past - 10.0).abs() < 1e-4, "at_end={at_end} far_past={far_past}");
    }
}
