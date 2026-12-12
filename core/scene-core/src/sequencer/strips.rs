//! VSE-style strip stack (`scene_core::sequencer::strips`, roadmap M19).
//!
//! Full strip taxonomy mirroring Blender's `DNA_sequence_types.h`
//! (`STRIP_TYPE_IMAGE/META/SCENE/MOVIE/SOUND/MOVIECLIP/MASK/CROSS/ADD/SUB/…`):
//! nested meta strips, sound/movieclip/mask strips, channel ordering, blend modes,
//! opacity/mute inheritance through meta nesting, and per-strip speed retiming.
//!
//! The shot-camera timeline in `super` remains the 3D scene sequencing authority;
//! this module is the editorial strip layer used to assemble shots, audio, and
//! overlays on a frame timeline.

use serde::{Deserialize, Serialize};

/// Strip kind (Blender `StripType` taxonomy, verified in `DNA_sequence_types.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StripKind {
    Image,
    /// Nesting meta strip: contains child strips evaluated in meta-local time.
    Meta,
    Scene,
    Movie,
    Sound,
    MovieClip,
    Mask,
    /// Transition/generator strip (cross/add/subtract family lives in `StripBlend`).
    Transition,
    /// Compositor effect strip (K-CMP9): processes the accumulated
    /// stack below it through its `compositor_dag`.
    Compositor,
    /// HD sound strip (K-CMP10.1; evaluation shares Sound sources).
    SoundHd,
    /// Image-sequence strip (K-CMP10.1; per-frame sources by strip id).
    ImageSequence,
    /// Text strip (K-CMP10.1 kinds, 10.3 SRT; rasterization deferred).
    Text,
    /// Solid-color generator strip (K-CMP10.3).
    Color,
    /// Adjustment layer over the stack below (K-CMP10.3).
    AdjustmentLayer,
    /// Multi-camera selector (K-CMP10.3; source key `"{id}#{index}"`).
    MultiCamSelector,
    /// Crossfade transition strip (K-CMP10.3).
    Cross,
    /// Gamma-space crossfade transition strip (K-CMP10.3).
    GammaCross,
    /// Wipe transition strip (K-CMP10.3).
    Wipe,
    /// Alpha-over transition strip (K-CMP10.1 kinds, 10.3 evaluation).
    AlphaOver,
    /// Alpha-under transition strip (K-CMP10.1 kinds, 10.3 evaluation).
    AlphaUnder,
    /// Additive blend strip kind (K-CMP10.1 kinds, 10.3 evaluation).
    Add,
    /// Subtractive blend strip kind (K-CMP10.1 kinds, 10.3 evaluation).
    Subtract,
    /// Multiply blend strip kind (K-CMP10.1 kinds, 10.3 evaluation).
    Multiply,
    /// Gaussian-blur effect over the stack below (K-CMP10.3).
    GaussianBlur,
    /// Glow effect over the stack below (K-CMP10.3).
    Glow,
    /// Speed-control retiming strip (K-CMP10.1; speed mapping exists).
    SpeedControl,
    /// Solid-color blend over the stack below (K-CMP10.3).
    ColorMix,
}

/// How a strip blends into the channels below it (Blender strip blend
/// modes, K-CMP10.1: all 26 `STRIP_BLEND_*`; the first five keep their
/// historical serde names/order).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StripBlend {
    #[default]
    AlphaOver,
    Cross,
    Add,
    Subtract,
    Multiply,
    Replace,
    AlphaUnder,
    GammaCross,
    Screen,
    Overlay,
    SoftLight,
    HardLight,
    Darken,
    Lighten,
    ColorDodge,
    ColorBurn,
    LinearBurn,
    LinearLight,
    VividLight,
    PinLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Value,
}

/// Curves modifier channel selector (K-CMP11.1).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CurveChannel {
    #[default]
    Master,
    Red,
    Green,
    Blue,
}

/// One peaking-EQ band for `SoundEqualizer` (K-CMP11.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EqBand {
    pub frequency_hz: f32,
    pub gain_db: f32,
    #[serde(default = "default_seq_one")]
    pub q: f32,
}

fn default_seq_one() -> f32 {
    1.0
}

fn default_seq_ones3() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}

fn default_seq_kelvin() -> f32 {
    6500.0
}

fn default_comp_threshold() -> f32 {
    -18.0
}

fn default_comp_ratio() -> f32 {
    4.0
}

fn default_comp_attack() -> f32 {
    10.0
}

fn default_comp_release() -> f32 {
    100.0
}

/// Non-destructive strip modifier (K-CMP11: 8 video + 4 audio DSP).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StripModifier {
    /// Runs the embedded compositor DAG over the strip's image with
    /// the strip's `StripInfo` evaluation context.
    Compositor { dag: crate::compositor::CompositorDag },
    /// Brightness/contrast (K-CMP11.1; legacy kernel formula).
    BrightnessContrast {
        #[serde(default)]
        brightness: f32,
        #[serde(default = "default_seq_one")]
        contrast: f32,
    },
    /// Blender Lift/Gamma/Gain color balance (K-CMP11.1).
    ColorBalance {
        #[serde(default)]
        lift: [f32; 3],
        #[serde(default = "default_seq_ones3")]
        gamma: [f32; 3],
        #[serde(default = "default_seq_ones3")]
        gain: [f32; 3],
    },
    /// Single-curve RGB curves on one channel or the master (K-CMP11.1).
    Curves {
        #[serde(default)]
        points: Vec<[f32; 2]>,
        #[serde(default)]
        channel: CurveChannel,
    },
    /// HueCorrect curves (K-CMP11.1; empty curves = identity).
    HueCorrect {
        #[serde(default)]
        hue_curve: Vec<[f32; 2]>,
        #[serde(default)]
        saturation_curve: Vec<[f32; 2]>,
        #[serde(default)]
        value_curve: Vec<[f32; 2]>,
        #[serde(default = "default_seq_one")]
        factor: f32,
    },
    /// Mask multiply from a roto datablock raster (K-CMP11.1).
    Mask {
        datablock: crate::compositor::MaskDatablock,
        #[serde(default)]
        invert: bool,
    },
    /// Tone mapping (K-CMP11.1; same types/defaults as the DAG node).
    ToneMap {
        #[serde(default)]
        tone_type: crate::compositor::ToneMapType,
        #[serde(default = "default_seq_tone_key")]
        key: f32,
        #[serde(default = "default_seq_one")]
        balance: f32,
        #[serde(default = "default_seq_one")]
        gamma: f32,
        #[serde(default)]
        intensity: f32,
        #[serde(default)]
        contrast: f32,
        #[serde(default)]
        light_adaptation: f32,
        #[serde(default)]
        chromatic_adaptation: f32,
    },
    /// White-balance gains from kelvin/tint (K-CMP11.1; render-cpu OCIO).
    WhiteBalance {
        #[serde(default = "default_seq_kelvin")]
        temperature: f32,
        #[serde(default)]
        tint: f32,
    },
    /// Multi-band peaking EQ on audio samples (K-CMP11.2, `sound.rs`).
    SoundEqualizer { bands: Vec<EqBand> },
    /// Dynamics compressor on audio samples (K-CMP11.2).
    SoundCompressor {
        #[serde(default = "default_comp_threshold")]
        threshold_db: f32,
        #[serde(default = "default_comp_ratio")]
        ratio: f32,
        #[serde(default = "default_comp_attack")]
        attack_ms: f32,
        #[serde(default = "default_comp_release")]
        release_ms: f32,
        #[serde(default)]
        makeup_db: f32,
    },
    /// Feedback echo on audio samples (K-CMP11.2).
    SoundEcho {
        #[serde(default)]
        delay_ms: f32,
        #[serde(default)]
        feedback: f32,
        #[serde(default = "default_seq_one")]
        mix: f32,
    },
    /// Playback-rate pitch shift on audio samples (K-CMP11.2;
    /// resampling semantics, duration changes — documented).
    SoundPitch {
        #[serde(default)]
        semitones: f32,
        #[serde(default)]
        cents: f32,
    },
}

fn default_seq_tone_key() -> f32 {
    0.18
}

/// One editorial strip. Meta strips nest children evaluated in meta-local time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Strip {
    pub id: String,
    pub name: String,
    pub kind: StripKind,
    pub channel: i32,
    pub start_frame: i32,
    pub end_frame: i32,
    #[serde(default)]
    pub blend: StripBlend,
    #[serde(default = "default_opacity")]
    pub opacity: f32,
    #[serde(default)]
    pub mute: bool,
    /// Retime factor applied to source-frame mapping (`1.0` = real time).
    #[serde(default = "default_speed")]
    pub speed: f32,
    /// Nested strips (meta strips only; ignored for leaf kinds).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Strip>,
    /// Compositor DAG for Compositor effect strips (K-CMP9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compositor_dag: Option<crate::compositor::CompositorDag>,
    /// Ordered strip modifiers applied to this strip's image (K-CMP9).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strip_modifiers: Vec<StripModifier>,
    /// Solid color for Color / ColorMix strips (K-CMP10.1).
    #[serde(default)]
    pub color: [f32; 3],
    /// Alpha for Color strips (K-CMP10.1).
    #[serde(default = "default_strip_alpha")]
    pub alpha: f32,
    /// Text content for Text strips / SRT export (K-CMP10.1).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Font size for Text strips (rendering deferred; carried for UI).
    #[serde(default)]
    pub font_size: f32,
    /// Multi-camera selector index (K-CMP10.1).
    #[serde(default)]
    pub camera_index: u32,
    /// Wipe angle in degrees (K-CMP10.1 Wipe strips).
    #[serde(default)]
    pub wipe_angle_deg: f32,
    /// Wipe edge softness 0..=1 (K-CMP10.1).
    #[serde(default)]
    pub wipe_blur: f32,
    /// Effect radius in px for GaussianBlur/Glow strips (K-CMP10.1).
    #[serde(default)]
    pub effect_radius: u32,
}

fn default_strip_alpha() -> f32 {
    1.0
}

fn default_opacity() -> f32 {
    1.0
}

fn default_speed() -> f32 {
    1.0
}

impl Strip {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        kind: StripKind,
        channel: i32,
        start_frame: i32,
        end_frame: i32,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind,
            channel,
            start_frame,
            end_frame,
            blend: StripBlend::AlphaOver,
            opacity: 1.0,
            mute: false,
            speed: 1.0,
            children: Vec::new(),
            compositor_dag: None,
            strip_modifiers: Vec::new(),
            color: [0.0; 3],
            alpha: 1.0,
            text: String::new(),
            font_size: 0.0,
            camera_index: 0,
            wipe_angle_deg: 0.0,
            wipe_blur: 0.0,
            effect_radius: 0,
        }
    }

    pub fn meta(
        id: impl Into<String>,
        name: impl Into<String>,
        channel: i32,
        start_frame: i32,
        end_frame: i32,
        children: Vec<Strip>,
    ) -> Self {
        Self {
            kind: StripKind::Meta,
            children,
            ..Strip::new(id, name, StripKind::Meta, channel, start_frame, end_frame)
        }
    }

    fn validate(&self, seen: &mut Vec<String>) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("[CHECK] Strip id must not be empty".into());
        }
        if self.end_frame < self.start_frame {
            return Err(format!(
                "[CHECK] Strip '{}' end frame {} is before start frame {}",
                self.id, self.end_frame, self.start_frame
            ));
        }
        if !self.opacity.is_finite() || !(self.speed > 0.0 && self.speed.is_finite()) {
            return Err(format!("[CHECK] Strip '{}' has invalid opacity/speed", self.id));
        }
        if seen.contains(&self.id) {
            return Err(format!("[CHECK] Duplicate strip id '{}'", self.id));
        }
        seen.push(self.id.clone());
        for child in &self.children {
            child.validate(seen)?;
        }
        Ok(())
    }

    fn is_active_at(&self, axis_frame: f32) -> bool {
        !self.mute && axis_frame >= self.start_frame as f32 && axis_frame <= self.end_frame as f32
    }

    /// Source frame mapped from a timeline-axis frame through this strip's retiming.
    fn source_frame_at(&self, axis_frame: f32) -> i32 {
        self.start_frame + ((axis_frame - self.start_frame as f32) * self.speed).round() as i32
    }
}

/// A leaf strip resolved at one timeline frame (meta groups flattened away).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedStrip {
    pub id: String,
    pub kind: StripKind,
    pub channel: i32,
    /// Source frame after retiming through every ancestor meta strip.
    pub source_frame: i32,
    /// Opacity accumulated through meta ancestors (product), clamped `0..=1`.
    pub opacity: f32,
    pub blend: StripBlend,
    /// Timeline-axis frame range of the leaf strip (StripInfo context).
    pub start_frame: i32,
    pub end_frame: i32,
    /// Compositor DAG carried from the leaf strip (K-CMP9).
    pub compositor_dag: Option<crate::compositor::CompositorDag>,
    /// Strip modifiers carried from the leaf strip (K-CMP9).
    pub strip_modifiers: Vec<StripModifier>,
    /// Per-kind parameters carried from the leaf strip (K-CMP10.3).
    #[serde(default)]
    pub color: [f32; 3],
    #[serde(default)]
    pub alpha: f32,
    #[serde(default)]
    pub camera_index: u32,
    #[serde(default)]
    pub wipe_angle_deg: f32,
    #[serde(default)]
    pub wipe_blur: f32,
    #[serde(default)]
    pub effect_radius: u32,
}

/// Ordered strip stack (the editorial timeline document).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StripStack {
    pub strips: Vec<Strip>,
}

impl StripStack {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a strip after validating the whole tree (ids unique, ranges sane).
    pub fn add_strip(&mut self, strip: Strip) -> Result<(), String> {
        let mut seen = Vec::new();
        for existing in &self.strips {
            existing.validate(&mut seen)?;
        }
        strip.validate(&mut seen)?;
        self.strips.push(strip);
        Ok(())
    }

    /// Overall frame span across top-level strips, if any.
    pub fn frame_range(&self) -> Option<(i32, i32)> {
        let mut first: Option<i32> = None;
        let mut last: Option<i32> = None;
        for s in &self.strips {
            first = Some(first.map_or(s.start_frame, |f| f.min(s.start_frame)));
            last = Some(last.map_or(s.end_frame, |l| l.max(s.end_frame)));
        }
        match (first, last) {
            (Some(a), Some(b)) => Some((a, b)),
            _ => None,
        }
    }

    /// Leaf strips active at `frame`, flattened through metas and sorted by
    /// `(channel, start_frame, id)` — the order a compositor consumes them.
    pub fn strips_at(&self, frame: i32) -> Vec<ResolvedStrip> {
        let mut out = Vec::new();
        for strip in &self.strips {
            collect_active(strip, frame as f32, 1.0, &mut out);
        }
        out.sort_by(|a, b| {
            a.channel
                .cmp(&b.channel)
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    /// Evaluates one timeline frame to a straight-alpha FloatImage
    /// (K-CMP9 unification): resolved strips composite bottom-up in
    /// channel order over a premultiplied accumulator. Compositor
    /// effect strips run their DAG over the accumulated image below
    /// (or their named source when the stack below is empty); strip
    /// modifiers run after the strip's own image. Sources are
    /// caller-provided per strip id (media decoders are K-CMP10);
    /// a missing source contributes transparently. The five current
    /// blend modes apply (Cross compositing semantics arrive with
    /// K-CMP10; here Cross behaves as AlphaOver, documented).
    pub fn evaluate_frame(
        &self,
        frame: i32,
        sources: &std::collections::BTreeMap<String, crate::compositor::FloatImage>,
        backend: crate::compositor::DagEvalBackend,
    ) -> Result<crate::compositor::FloatImage, String> {
        let resolved = self.strips_at(frame);
        if resolved.is_empty() {
            return Err(format!(
                "[CHECK] VSE evaluate_frame: no active strips at frame {frame}"
            ));
        }
        let mut acc: Option<crate::compositor::FloatImage> = None;
        for r in &resolved {
            let strip_ctx = crate::compositor::StripInfoData {
                channel: r.channel,
                start_frame: r.start_frame as i64,
                end_frame: r.end_frame as i64,
            };
            let dag_ctx = |input: crate::compositor::FloatImage| {
                crate::compositor::DagEvalContext {
                    frame: r.source_frame as i64,
                    time_s: r.source_frame as f32 / 24.0,
                    passes: std::collections::BTreeMap::from([("Combined".to_string(), input)]),
                    strip: Some(strip_ctx.clone()),
                }
            };
            // K-CMP10.3: transition-kind strips force their blend mode.
            let eff_blend = match r.kind {
                StripKind::Cross => StripBlend::Cross,
                StripKind::GammaCross => StripBlend::GammaCross,
                StripKind::AlphaOver => StripBlend::AlphaOver,
                StripKind::AlphaUnder => StripBlend::AlphaUnder,
                StripKind::Add => StripBlend::Add,
                StripKind::Subtract => StripBlend::Subtract,
                StripKind::Multiply => StripBlend::Multiply,
                _ => r.blend,
            };
            // Accumulator-transforming kinds act directly on the stack below.
            match r.kind {
                StripKind::AdjustmentLayer => {
                    if r.strip_modifiers.is_empty() {
                        continue;
                    }
                    let Some(bg) = &acc else {
                        return Err(format!(
                            "[CHECK] Adjustment layer '{}' has no image below it",
                            r.id
                        ));
                    };
                    let mut cur = straight_from_premul(bg);
                    for modifier in &r.strip_modifiers {
                        let ctx = dag_ctx(cur.clone());
                        cur = apply_strip_modifier(cur, modifier, &ctx, backend)?;
                    }
                    acc = Some(to_premul(&cur, r.opacity));
                    continue;
                }
                StripKind::GaussianBlur => {
                    let Some(bg) = &acc else {
                        return Err(format!(
                            "[CHECK] Gaussian blur strip '{}' has no image below it",
                            r.id
                        ));
                    };
                    let blurred = crate::compositor::algos::box_blur_sat(
                        &straight_from_premul(bg),
                        r.effect_radius,
                    );
                    acc = Some(to_premul(&blurred, r.opacity));
                    continue;
                }
                StripKind::Glow => {
                    let Some(bg) = &acc else {
                        return Err(format!(
                            "[CHECK] Glow strip '{}' has no image below it",
                            r.id
                        ));
                    };
                    let glowed = crate::compositor::algos::glare(
                        &straight_from_premul(bg),
                        crate::compositor::algos::GlareType::FogGlow,
                        0.5,
                        0.0,
                        r.effect_radius.max(1),
                        1,
                        0.0,
                        2,
                        0.5,
                        0.5,
                    )?;
                    acc = Some(to_premul(&glowed, r.opacity));
                    continue;
                }
                StripKind::Mask => {
                    let Some(mask) = sources.get(&r.id) else {
                        continue;
                    };
                    let Some(bg) = &mut acc else {
                        continue;
                    };
                    if mask.width != bg.width || mask.height != bg.height {
                        return Err(format!(
                            "[CHECK] Mask strip '{}' dimensions {}x{} differ from stack {}x{}",
                            r.id, mask.width, mask.height, bg.width, bg.height
                        ));
                    }
                    for i in (0..bg.data.len()).step_by(4) {
                        let m = mask.data[i];
                        for ch in 0..4 {
                            bg.data[i + ch] *= m;
                        }
                    }
                    continue;
                }
                StripKind::Text => continue,
                _ => {}
            }
            let strip_img: crate::compositor::FloatImage =
                if r.kind == StripKind::Compositor {
                    let dag = r.compositor_dag.as_ref().ok_or_else(|| {
                        format!("[CHECK] Compositor effect strip '{}' has no DAG", r.id)
                    })?;
                    let input = match (&acc, sources.get(&r.id)) {
                        (Some(a), _) => straight_from_premul(a),
                        (None, Some(s)) => s.clone(),
                        (None, None) => {
                            return Err(format!(
                                "[CHECK] Compositor effect strip '{}' has no image below it and no source",
                                r.id
                            ))
                        }
                    };
                    dag.evaluate_final_image(&dag_ctx(input), backend)?
                } else if r.kind == StripKind::Color || r.kind == StripKind::ColorMix {
                    let (w, h) = match (&acc, sources.get(&r.id)) {
                        (Some(a), _) => (a.width, a.height),
                        (None, Some(s)) => (s.width, s.height),
                        (None, None) => {
                            return Err(format!(
                                "[CHECK] Color strip '{}' needs a stack size below it or a source",
                                r.id
                            ))
                        }
                    };
                    let mut data = vec![0.0f32; (w as usize) * (h as usize) * 4];
                    for px in data.chunks_exact_mut(4) {
                        px[0] = r.color[0];
                        px[1] = r.color[1];
                        px[2] = r.color[2];
                        px[3] = r.alpha;
                    }
                    crate::compositor::FloatImage {
                        width: w,
                        height: h,
                        data,
                    }
                } else {
                    let key = if r.kind == StripKind::MultiCamSelector {
                        format!("{}#{}", r.id, r.camera_index)
                    } else {
                        r.id.clone()
                    };
                    match sources.get(&key).or_else(|| sources.get(&r.id)) {
                        Some(src) => {
                            let mut cur = src.clone();
                            for modifier in &r.strip_modifiers {
                                let ctx = dag_ctx(cur.clone());
                                cur = apply_strip_modifier(cur, modifier, &ctx, backend)?;
                            }
                            cur
                        }
                        None => continue,
                    }
                };
            let mut fg = to_premul(&strip_img, r.opacity);
            if r.kind == StripKind::Wipe {
                let ang = r.wipe_angle_deg.to_radians();
                let (cos_a, sin_a) = (ang.cos(), ang.sin());
                let denom = (cos_a.abs() + sin_a.abs()).max(1e-6);
                let blur = r.wipe_blur.clamp(0.0, 1.0);
                for y in 0..fg.height {
                    for x in 0..fg.width {
                        let u = x as f32 / ((fg.width - 1).max(1)) as f32;
                        let v = y as f32 / ((fg.height - 1).max(1)) as f32;
                        let proj = ((u - 0.5) * cos_a + (v - 0.5) * sin_a) / denom + 0.5;
                        let factor = if blur <= 0.0 {
                            if proj >= 0.5 {
                                1.0
                            } else {
                                0.0
                            }
                        } else {
                            let t = ((proj - (0.5 - blur * 0.5)) / blur).clamp(0.0, 1.0);
                            t * t * (3.0 - 2.0 * t)
                        };
                        let i = ((y * fg.width + x) * 4) as usize;
                        for ch in 0..4 {
                            fg.data[i + ch] *= factor;
                        }
                    }
                }
            }
            acc = Some(match acc {
                None => fg,
                Some(bg) => blend_over_premul(&bg, &fg, eff_blend, &r.id)?,
            });
        }
        acc.map(|prem| straight_from_premul(&prem)).ok_or_else(|| {
            "[CHECK] VSE evaluate_frame: no strip images available (sources missing)".to_string()
        })
    }

    /// Exports Text strips as an SRT subtitle string (K-CMP10.3):
    /// cues sorted by (start_frame, id) with timestamps at `fps`
    /// (non-positive/non-finite fps falls back to 24). Cue end is the
    /// strip's inclusive end frame mapped through fps (documented v1).
    /// Muted text strips are skipped.
    pub fn export_srt(&self, fps: f32) -> String {
        let fps = if fps.is_finite() && fps > 0.0 { fps } else { 24.0 };
        fn collect<'a>(strip: &'a Strip, out: &mut Vec<&'a Strip>) {
            if strip.kind == StripKind::Text && !strip.mute {
                out.push(strip);
            }
            for child in &strip.children {
                collect(child, out);
            }
        }
        let mut texts: Vec<&Strip> = Vec::new();
        for s in &self.strips {
            collect(s, &mut texts);
        }
        texts.sort_by(|a, b| {
            a.start_frame
                .cmp(&b.start_frame)
                .then_with(|| a.id.cmp(&b.id))
        });
        let ts = |frame: i32| -> String {
            let total_ms = ((frame as f32 / fps) * 1000.0).round().max(0.0) as i64;
            let (h, rem) = (total_ms / 3_600_000, total_ms % 3_600_000);
            let (m, rem) = (rem / 60_000, rem % 60_000);
            let (s, ms) = (rem / 1000, rem % 1000);
            format!("{h:02}:{m:02}:{s:02},{ms:03}")
        };
        let mut out = String::new();
        for (i, t) in texts.iter().enumerate() {
            out.push_str(&format!(
                "{}\n{} --> {}\n{}\n\n",
                i + 1,
                ts(t.start_frame),
                ts(t.end_frame),
                t.text.replace('\r', "")
            ));
        }
        out
    }
}

/// Applies one strip modifier to a straight-alpha strip image
/// (K-CMP11.1). `ctx` must carry the strip image as its `Combined`
/// pass (callers build it via their dag_ctx closure); audio DSP
/// variants pass the image through unchanged (see `sound.rs`).
fn apply_strip_modifier(
    cur: crate::compositor::FloatImage,
    modifier: &StripModifier,
    ctx: &crate::compositor::DagEvalContext,
    backend: crate::compositor::DagEvalBackend,
) -> Result<crate::compositor::FloatImage, String> {
    use crate::compositor::algos::{
        blender_lift_gamma_gain, eval_curve, hue_correct_image, tone_map_photoreceptor,
        tone_map_simple, ToneMapType,
    };
    match modifier {
        StripModifier::Compositor { dag } => dag.evaluate_final_image(ctx, backend),
        StripModifier::BrightnessContrast {
            brightness,
            contrast,
        } => {
            let empty = std::collections::BTreeMap::new();
            crate::compositor::nodes::apply_node(
                &cur,
                &crate::compositor::nodes::CompNode::BrightContrast {
                    brightness: *brightness,
                    contrast: *contrast,
                },
                &empty,
            )
        }
        StripModifier::ColorBalance { lift, gamma, gain } => {
            Ok(blender_lift_gamma_gain(&cur, *lift, *gamma, *gain, 1.0))
        }
        StripModifier::Curves { points, channel } => {
            let mut out = cur.data.clone();
            if !points.is_empty() {
                let channels: &[usize] = match channel {
                    CurveChannel::Master => &[0, 1, 2],
                    CurveChannel::Red => &[0],
                    CurveChannel::Green => &[1],
                    CurveChannel::Blue => &[2],
                };
                for px in out.chunks_exact_mut(4) {
                    for &ch in channels {
                        px[ch] = eval_curve(points, px[ch])?;
                    }
                }
            }
            Ok(crate::compositor::FloatImage {
                width: cur.width,
                height: cur.height,
                data: out,
            })
        }
        StripModifier::HueCorrect {
            hue_curve,
            saturation_curve,
            value_curve,
            factor,
        } => hue_correct_image(&cur, hue_curve, saturation_curve, value_curve, *factor),
        StripModifier::Mask { datablock, invert } => {
            let mask = crate::compositor::mask::rasterize_mask(
                datablock,
                ctx.frame as f64,
                cur.width,
                cur.height,
            )?;
            let mut out = cur.data.clone();
            for i in (0..out.len()).step_by(4) {
                let m = mask.data[i];
                let m = if *invert { 1.0 - m } else { m };
                out[i + 3] *= m;
            }
            Ok(crate::compositor::FloatImage {
                width: cur.width,
                height: cur.height,
                data: out,
            })
        }
        StripModifier::ToneMap {
            tone_type,
            key,
            balance,
            gamma,
            intensity,
            contrast,
            light_adaptation,
            chromatic_adaptation,
        } => match tone_type {
            ToneMapType::RhSimple => tone_map_simple(&cur, *key, *balance, *gamma),
            ToneMapType::Photoreceptor => tone_map_photoreceptor(
                &cur,
                *intensity,
                *contrast,
                *light_adaptation,
                *chromatic_adaptation,
            ),
        },
        StripModifier::WhiteBalance { temperature, tint } => {
            if !temperature.is_finite() || !tint.is_finite() {
                return Err("[CHECK] white balance temperature/tint must be finite".into());
            }
            let gains = render_cpu::cpu::post::ocio::white_balance_gains(
                *temperature as f64,
                *tint as f64,
            );
            let mut out = cur.data.clone();
            for px in out.chunks_exact_mut(4) {
                for ch in 0..3 {
                    px[ch] = (px[ch] as f64 * gains[ch]) as f32;
                }
            }
            Ok(crate::compositor::FloatImage {
                width: cur.width,
                height: cur.height,
                data: out,
            })
        }
        StripModifier::SoundEqualizer { .. }
        | StripModifier::SoundCompressor { .. }
        | StripModifier::SoundEcho { .. }
        | StripModifier::SoundPitch { .. } => Ok(cur),
    }
}

fn to_premul(img: &crate::compositor::FloatImage, opacity: f32) -> crate::compositor::FloatImage {
    let mut out = img.data.clone();
    for px in out.chunks_exact_mut(4) {
        let a = px[3] * opacity;
        px[0] *= a;
        px[1] *= a;
        px[2] *= a;
        px[3] = a;
    }
    crate::compositor::FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    }
}

fn straight_from_premul(img: &crate::compositor::FloatImage) -> crate::compositor::FloatImage {
    let mut out = img.data.clone();
    for px in out.chunks_exact_mut(4) {
        if px[3] > 0.0 {
            px[0] /= px[3];
            px[1] /= px[3];
            px[2] /= px[3];
        } else {
            px[0] = 0.0;
            px[1] = 0.0;
            px[2] = 0.0;
        }
    }
    crate::compositor::FloatImage {
        width: img.width,
        height: img.height,
        data: out,
    }
}

fn straight_blend(mode: StripBlend, bg: [f32; 3], fg: [f32; 3]) -> [f32; 3] {
    use crate::compositor::algos::{blend_pixel, BlendMode16};
    let mapped = match mode {
        StripBlend::Screen => Some(BlendMode16::Screen),
        StripBlend::Overlay => Some(BlendMode16::Overlay),
        StripBlend::SoftLight => Some(BlendMode16::SoftLight),
        StripBlend::HardLight => Some(BlendMode16::HardLight),
        StripBlend::Darken => Some(BlendMode16::Darken),
        StripBlend::Lighten => Some(BlendMode16::Lighten),
        StripBlend::ColorDodge => Some(BlendMode16::ColorDodge),
        StripBlend::ColorBurn => Some(BlendMode16::ColorBurn),
        StripBlend::Difference => Some(BlendMode16::Difference),
        StripBlend::Hue => Some(BlendMode16::Hue),
        StripBlend::Saturation => Some(BlendMode16::Saturation),
        StripBlend::Color => Some(BlendMode16::Color),
        StripBlend::Value => Some(BlendMode16::Luminosity),
        _ => None,
    };
    if let Some(m) = mapped {
        let out = blend_pixel(m, [bg[0], bg[1], bg[2], 1.0], [fg[0], fg[1], fg[2], 1.0]);
        return [out[0], out[1], out[2]];
    }
    let mut out = [0.0f32; 3];
    for ch in 0..3 {
        let (a, b) = (bg[ch], fg[ch]);
        out[ch] = match mode {
            StripBlend::LinearBurn => a + b - 1.0,
            StripBlend::LinearLight => {
                if b < 0.5 {
                    a + 2.0 * b - 1.0
                } else {
                    a + 2.0 * (b - 0.5)
                }
            }
            StripBlend::VividLight => {
                if b < 0.5 {
                    let bb = (2.0 * b).clamp(0.0, 1.0);
                    if bb <= 0.0 {
                        0.0
                    } else {
                        (1.0 - (1.0 - a) / bb).max(0.0)
                    }
                } else {
                    let bb = (2.0 * (b - 0.5)).clamp(0.0, 1.0);
                    if bb >= 1.0 {
                        1.0
                    } else if bb <= 0.0 {
                        a
                    } else {
                        (a / (1.0 - bb)).min(1.0)
                    }
                }
            }
            StripBlend::PinLight => {
                if b < 0.5 {
                    a.min(2.0 * b)
                } else {
                    a.max(2.0 * (b - 0.5))
                }
            }
            StripBlend::Exclusion => 0.5 - 2.0 * (a - 0.5) * (b - 0.5),
            _ => a,
        };
    }
    out
}

fn blend_over_premul(
    bg: &crate::compositor::FloatImage,
    fg: &crate::compositor::FloatImage,
    mode: StripBlend,
    strip_id: &str,
) -> Result<crate::compositor::FloatImage, String> {
    if bg.width != fg.width || bg.height != fg.height {
        return Err(format!(
            "[CHECK] VSE strip '{strip_id}' dimensions {}x{} differ from stack {}x{}",
            fg.width, fg.height, bg.width, bg.height
        ));
    }
    let mut out = vec![0.0f32; bg.data.len()];
    for i in (0..bg.data.len()).step_by(4) {
        let (fa, ba) = (fg.data[i + 3], bg.data[i + 3]);
        match mode {
            StripBlend::AlphaOver | StripBlend::Cross => {
                for ch in 0..3 {
                    out[i + ch] = fg.data[i + ch] + bg.data[i + ch] * (1.0 - fa);
                }
                out[i + 3] = fa + ba * (1.0 - fa);
            }
            StripBlend::Add => {
                for ch in 0..4 {
                    out[i + ch] = fg.data[i + ch] + bg.data[i + ch];
                }
                out[i + 3] = out[i + 3].min(1.0);
            }
            StripBlend::Subtract => {
                for ch in 0..4 {
                    out[i + ch] = (bg.data[i + ch] - fg.data[i + ch]).max(0.0);
                }
            }
            StripBlend::Multiply => {
                let out_a = fa + ba * (1.0 - fa);
                for ch in 0..3 {
                    let bg_s = if ba > 0.0 { bg.data[i + ch] / ba } else { 0.0 };
                    let fg_s = if fa > 0.0 { fg.data[i + ch] / fa } else { 0.0 };
                    out[i + ch] = bg_s * fg_s * out_a;
                }
                out[i + 3] = out_a;
            }
            StripBlend::Replace => {
                out[i..i + 4].copy_from_slice(&fg.data[i..i + 4]);
            }
            StripBlend::AlphaUnder => {
                for ch in 0..3 {
                    out[i + ch] = bg.data[i + ch] + fg.data[i + ch] * (1.0 - ba);
                }
                out[i + 3] = ba + fa * (1.0 - ba);
            }
            StripBlend::GammaCross => {
                let out_a = fa + ba * (1.0 - fa);
                for ch in 0..3 {
                    let bg_s = if ba > 0.0 { bg.data[i + ch] / ba } else { 0.0 };
                    let fg_s = if fa > 0.0 { fg.data[i + ch] / fa } else { 0.0 };
                    let mixed = bg_s.max(0.0).powf(1.0 / 2.2) * (1.0 - fa)
                        + fg_s.max(0.0).powf(1.0 / 2.2) * fa;
                    out[i + ch] = mixed.powf(2.2) * out_a;
                }
                out[i + 3] = out_a;
            }
            _ => {
                // Separable/HSL modes via straight-space blending with
                // source-over alpha (documented unified alpha rule).
                let bg_s = [
                    if ba > 0.0 { bg.data[i] / ba } else { 0.0 },
                    if ba > 0.0 { bg.data[i + 1] / ba } else { 0.0 },
                    if ba > 0.0 { bg.data[i + 2] / ba } else { 0.0 },
                ];
                let fg_s = [
                    if fa > 0.0 { fg.data[i] / fa } else { 0.0 },
                    if fa > 0.0 { fg.data[i + 1] / fa } else { 0.0 },
                    if fa > 0.0 { fg.data[i + 2] / fa } else { 0.0 },
                ];
                let blended = straight_blend(mode, bg_s, fg_s);
                let out_a = fa + ba * (1.0 - fa);
                for ch in 0..3 {
                    out[i + ch] = blended[ch] * out_a;
                }
                out[i + 3] = out_a;
            }
        }
    }
    Ok(crate::compositor::FloatImage {
        width: bg.width,
        height: bg.height,
        data: out,
    })
}

fn collect_active(strip: &Strip, axis_frame: f32, opacity_product: f32, out: &mut Vec<ResolvedStrip>) {
    if !strip.is_active_at(axis_frame) {
        return;
    }
    let opacity = (opacity_product * strip.opacity).clamp(0.0, 1.0);
    if strip.kind == StripKind::Meta {
        // Children live in meta-local time: remap the axis frame through meta retiming.
        let meta_local = strip.source_frame_at(axis_frame) as f32;
        for child in &strip.children {
            collect_active(child, meta_local, opacity, out);
        }
        return;
    }
    out.push(ResolvedStrip {
        id: strip.id.clone(),
        kind: strip.kind,
        channel: strip.channel,
        source_frame: strip.source_frame_at(axis_frame),
        opacity,
        blend: strip.blend,
        start_frame: strip.start_frame,
        end_frame: strip.end_frame,
        compositor_dag: strip.compositor_dag.clone(),
        strip_modifiers: strip.strip_modifiers.clone(),
        color: strip.color,
        alpha: strip.alpha,
        camera_index: strip.camera_index,
        wipe_angle_deg: strip.wipe_angle_deg,
        wipe_blur: strip.wipe_blur,
        effect_radius: strip.effect_radius,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meta_nesting_opacity_and_retiming_flatten_correctly() {
        let mut stack = StripStack::new();
        let mut inner = Strip::new("shot1", "Shot 1", StripKind::Scene, 1, 0, 47);
        inner.speed = 2.0;
        let mut meta = Strip::meta("seq", "Main Sequence", 2, 10, 57, vec![inner]);
        meta.opacity = 0.5;
        stack.add_strip(meta).unwrap();
        stack
            .add_strip(Strip::new("vo", "Voiceover", StripKind::Sound, 3, 10, 57))
            .unwrap();
        stack
            .add_strip(Strip::new("title", "Title", StripKind::Image, 4, 20, 29))
            .unwrap();

        // Frame 20 (global): meta active (10..=57); meta-local frame = 20 at speed 1;
        // child (0..=47, speed 2) source frame = 0 + (20-0)*2 = 40.
        let at20 = stack.strips_at(20);
        assert_eq!(at20.len(), 3);
        assert_eq!(at20[0].id, "shot1");
        assert_eq!(at20[0].source_frame, 40);
        assert!((at20[0].opacity - 0.5).abs() < 1e-6, "meta opacity multiplies through");
        assert_eq!(at20[1].id, "vo");
        assert_eq!(at20[1].kind, StripKind::Sound);
        assert_eq!(at20[2].id, "title");

        // Before the meta starts, nothing resolves.
        assert!(stack.strips_at(9).is_empty());
        assert_eq!(stack.frame_range(), Some((10, 57)));
    }

    #[test]
    fn validation_rejects_bad_ranges_and_duplicate_ids() {
        let mut stack = StripStack::new();
        assert!(stack
            .add_strip(Strip::new("bad", "Bad", StripKind::Image, 1, 10, 5))
            .is_err());
        stack
            .add_strip(Strip::new("a", "A", StripKind::Image, 1, 0, 10))
            .unwrap();
        assert!(stack
            .add_strip(Strip::new("a", "Dup", StripKind::Image, 1, 0, 10))
            .is_err());

        // Duplicate nested inside a meta is also rejected.
        let meta = Strip::meta(
            "m",
            "M",
            1,
            0,
            10,
            vec![Strip::new("a", "Nested dup", StripKind::Scene, 1, 0, 5)],
        );
        assert!(stack.add_strip(meta).is_err());
    }

    #[test]
    fn muted_strips_and_muted_meta_hide_children() {
        let mut stack = StripStack::new();
        let mut muted = Strip::new("m", "Muted", StripKind::Movie, 1, 0, 100);
        muted.mute = true;
        stack.add_strip(muted).unwrap();
        let mut meta = Strip::meta(
            "g",
            "Group",
            2,
            0,
            100,
            vec![Strip::new("kid", "Kid", StripKind::Scene, 2, 0, 100)],
        );
        meta.mute = true;
        stack.add_strip(meta).unwrap();
        assert!(stack.strips_at(50).is_empty());
    }

    /// K-CMP9: Compositor effect strip brightens the stack below,
    /// a Compositor strip modifier transforms its strip's image, and
    /// StripInfo receives the strip context (errors without it).
    #[test]
    fn compositor_effect_strip_modifier_and_stripinfo_evaluate() {
        use crate::compositor::dag::{CompositorDag, DagNode, DagNodeKind};
        use crate::compositor::{AovChannel, DagEvalBackend, DagEvalContext, FloatImage};
        use std::collections::BTreeMap;

        fn bright_dag() -> CompositorDag {
            CompositorDag {
                nodes: vec![
                    DagNode {
                        id: "src".into(),
                        kind: DagNodeKind::AovImageInput {
                            channel: AovChannel::Combined,
                        },
                    },
                    DagNode {
                        id: "grade".into(),
                        kind: DagNodeKind::BrightContrast {
                            brightness: 0.25,
                            contrast: 1.0,
                        },
                    },
                    DagNode {
                        id: "view".into(),
                        kind: DagNodeKind::Viewer,
                    },
                ],
                links: vec![
                    crate::compositor::DagLink {
                        from_node: "src".into(),
                        from_socket: "image".into(),
                        to_node: "grade".into(),
                        to_socket: "image".into(),
                    },
                    crate::compositor::DagLink {
                        from_node: "grade".into(),
                        from_socket: "image".into(),
                        to_node: "view".into(),
                        to_socket: "image".into(),
                    },
                ],
            }
        }
        fn solid(v: f32) -> FloatImage {
            FloatImage {
                width: 2,
                height: 1,
                data: vec![v, v, v, 1.0, v, v, v, 1.0],
            }
        }
        let mut sources = BTreeMap::new();
        sources.insert("base".to_string(), solid(0.5));

        // Effect strip over the base image: 0.5 + 0.25 = 0.75.
        let mut stack = StripStack::new();
        stack
            .add_strip(Strip::new("base", "Base", StripKind::Image, 1, 0, 10))
            .unwrap();
        let mut effect = Strip::new("fx", "Grade FX", StripKind::Compositor, 2, 0, 10);
        effect.compositor_dag = Some(bright_dag());
        stack.add_strip(effect).unwrap();
        let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
        assert!((out.data[0] - 0.75).abs() < 1e-6, "effect grade px: {}", out.data[0]);

        // Strip modifier on the base strip alone: also 0.75.
        let mut stack = StripStack::new();
        let mut modulated = Strip::new("base", "Base", StripKind::Image, 1, 0, 10);
        modulated.strip_modifiers = vec![StripModifier::Compositor { dag: bright_dag() }];
        stack.add_strip(modulated).unwrap();
        let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
        assert!((out.data[0] - 0.75).abs() < 1e-6, "modifier grade px: {}", out.data[0]);

        // StripInfo context: passthrough DAG with a standalone
        // StripInfo node succeeds inside evaluate_frame (ctx present)
        // and fails standalone without strip context.
        let mut passthrough = bright_dag();
        passthrough.nodes.push(DagNode {
            id: "info".into(),
            kind: DagNodeKind::StripInfo,
        });
        let mut stack = StripStack::new();
        let mut modulated = Strip::new("base", "Base", StripKind::Image, 1, 0, 10);
        modulated.strip_modifiers = vec![StripModifier::Compositor { dag: passthrough.clone() }];
        stack.add_strip(modulated).unwrap();
        let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
        assert!((out.data[0] - 0.75).abs() < 1e-6, "stripinfo ctx passthrough: {}", out.data[0]);
        let standalone = passthrough.evaluate_ctx(
            &DagEvalContext {
                frame: 0,
                time_s: 0.0,
                passes: BTreeMap::from([("Combined".to_string(), solid(0.5))]),
                strip: None,
            },
            DagEvalBackend::Cpu,
        );
        assert!(
            standalone.unwrap_err().contains("strip context"),
            "standalone StripInfo must require context"
        );
    }

    /// K-CMP10.1: all 26 Blender strip types (plus legacy Transition)
    /// and all 26 blend modes exist, validate, and serde-round-trip.
    #[test]
    fn all_strip_kinds_and_blends_roundtrip() {
        let kinds = [
            StripKind::Image,
            StripKind::Meta,
            StripKind::Scene,
            StripKind::Movie,
            StripKind::Sound,
            StripKind::SoundHd,
            StripKind::ImageSequence,
            StripKind::MovieClip,
            StripKind::Mask,
            StripKind::Text,
            StripKind::Color,
            StripKind::AdjustmentLayer,
            StripKind::MultiCamSelector,
            StripKind::Cross,
            StripKind::GammaCross,
            StripKind::Wipe,
            StripKind::AlphaOver,
            StripKind::AlphaUnder,
            StripKind::Add,
            StripKind::Subtract,
            StripKind::Multiply,
            StripKind::GaussianBlur,
            StripKind::Glow,
            StripKind::SpeedControl,
            StripKind::ColorMix,
            StripKind::Compositor,
        ];
        assert_eq!(kinds.len(), 26, "26 Blender strip types (Transition legacy excluded)");
        let mut stack = StripStack::new();
        for (i, kind) in kinds.iter().enumerate() {
            stack
                .add_strip(Strip::new(
                    format!("s{i}"),
                    format!("Strip {i}"),
                    *kind,
                    i as i32 + 1,
                    0,
                    10,
                ))
                .unwrap();
        }
        let json = serde_json::to_string(&stack).unwrap();
        let back: StripStack = serde_json::from_str(&json).unwrap();
        assert_eq!(stack, back);

        let blends = [
            StripBlend::Replace,
            StripBlend::Cross,
            StripBlend::AlphaOver,
            StripBlend::AlphaUnder,
            StripBlend::GammaCross,
            StripBlend::Add,
            StripBlend::Subtract,
            StripBlend::Multiply,
            StripBlend::Screen,
            StripBlend::Overlay,
            StripBlend::SoftLight,
            StripBlend::HardLight,
            StripBlend::Darken,
            StripBlend::Lighten,
            StripBlend::ColorDodge,
            StripBlend::ColorBurn,
            StripBlend::LinearBurn,
            StripBlend::LinearLight,
            StripBlend::VividLight,
            StripBlend::PinLight,
            StripBlend::Difference,
            StripBlend::Exclusion,
            StripBlend::Hue,
            StripBlend::Saturation,
            StripBlend::Color,
            StripBlend::Value,
        ];
        assert_eq!(blends.len(), 26);
        let names: std::collections::HashSet<String> = blends
            .iter()
            .map(|b| serde_json::to_string(b).unwrap())
            .collect();
        assert_eq!(names.len(), 26, "blend serde names unique: {names:?}");
    }

    /// K-CMP10.2: all 26 blend modes evaluate; spot analytic values.
    #[test]
    fn all_blend_modes_evaluate_analytic() {
        use crate::compositor::{DagEvalBackend, FloatImage};
        use std::collections::BTreeMap;
        let solid = |px: [f32; 4]| FloatImage {
            width: 1,
            height: 1,
            data: px.to_vec(),
        };
        let run = |mode: StripBlend, bg: [f32; 4], fg: [f32; 4]| -> [f32; 4] {
            let mut stack = StripStack::new();
            stack.add_strip(Strip::new("bg", "BG", StripKind::Image, 1, 0, 10)).unwrap();
            let mut top = Strip::new("fg", "FG", StripKind::Image, 2, 0, 10);
            top.blend = mode;
            stack.add_strip(top).unwrap();
            let mut sources = BTreeMap::new();
            sources.insert("bg".to_string(), solid(bg));
            sources.insert("fg".to_string(), solid(fg));
            let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
            [out.data[0], out.data[1], out.data[2], out.data[3]]
        };
        let g = |v: f32| [v, v, v, 1.0];
        assert!((run(StripBlend::Multiply, g(0.5), g(0.5))[0] - 0.25).abs() < 1e-6);
        assert!((run(StripBlend::Screen, g(0.5), g(0.5))[0] - 0.75).abs() < 1e-6);
        assert!((run(StripBlend::LinearBurn, g(0.75), g(0.75))[0] - 0.5).abs() < 1e-6);
        assert!((run(StripBlend::Difference, g(0.75), g(0.25))[0] - 0.5).abs() < 1e-6);
        let replaced = run(StripBlend::Replace, g(0.9), [0.2, 0.4, 0.6, 0.8]);
        for ch in 0..4 {
            assert!(
                (replaced[ch] - [0.2, 0.4, 0.6, 0.8][ch]).abs() < 1e-6,
                "replace ch{ch}: {}",
                replaced[ch]
            );
        }
        // AlphaUnder with opaque bg keeps bg.
        assert_eq!(run(StripBlend::AlphaUnder, [0.0, 0.0, 1.0, 1.0], [0.5, 0.0, 0.0, 0.5])[2], 1.0);
        // Hue on gray base stays gray.
        let out = run(StripBlend::Hue, g(0.5), [1.0, 0.0, 0.0, 1.0]);
        assert!((out[0] - 0.5).abs() < 1e-6 && (out[1] - 0.5).abs() < 1e-6);
        // Smoke: every mode evaluates finite.
        for mode in [
            StripBlend::Replace,
            StripBlend::AlphaUnder,
            StripBlend::GammaCross,
            StripBlend::Overlay,
            StripBlend::SoftLight,
            StripBlend::HardLight,
            StripBlend::Darken,
            StripBlend::Lighten,
            StripBlend::ColorDodge,
            StripBlend::ColorBurn,
            StripBlend::LinearBurn,
            StripBlend::LinearLight,
            StripBlend::VividLight,
            StripBlend::PinLight,
            StripBlend::Exclusion,
            StripBlend::Saturation,
            StripBlend::Color,
            StripBlend::Value,
        ] {
            let out = run(mode, g(0.4), g(0.6));
            assert!(out.iter().all(|v| v.is_finite()), "mode {mode:?} finite: {out:?}");
        }
    }

    /// K-CMP10.3: per-kind evaluation paths + SRT export.
    #[test]
    fn per_kind_evaluation_and_srt_export() {
        use crate::compositor::dag::{CompositorDag, DagNode, DagNodeKind};
        use crate::compositor::{AovChannel, DagEvalBackend, FloatImage};
        use std::collections::BTreeMap;
        let solid = |w: u32, h: u32, px: [f32; 4]| FloatImage {
            width: w,
            height: h,
            data: px.repeat((w * h) as usize),
        };
        let gray = |w: u32, vals: &[f32]| -> FloatImage {
            let mut data = Vec::new();
            for &v in vals {
                data.extend_from_slice(&[v, v, v, 1.0]);
            }
            FloatImage {
                width: w,
                height: 1,
                data,
            }
        };
        // Color strip fills with its solid color over the base.
        let mut stack = StripStack::new();
        stack.add_strip(Strip::new("base", "Base", StripKind::Image, 1, 0, 10)).unwrap();
        let mut color = Strip::new("col", "Color", StripKind::Color, 2, 0, 10);
        color.color = [1.0, 0.0, 0.0];
        stack.add_strip(color).unwrap();
        let mut sources = BTreeMap::new();
        sources.insert("base".to_string(), solid(2, 1, [0.2, 0.2, 0.2, 1.0]));
        let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
        assert_eq!(&out.data[0..3], &[1.0, 0.0, 0.0], "color strip red");

        // GaussianBlur strip blurs the accumulated impulse (center 1/3).
        let mut stack = StripStack::new();
        stack.add_strip(Strip::new("base", "Base", StripKind::Image, 1, 0, 10)).unwrap();
        let mut blur = Strip::new("blur", "Blur", StripKind::GaussianBlur, 2, 0, 10);
        blur.effect_radius = 1;
        stack.add_strip(blur).unwrap();
        let mut sources = BTreeMap::new();
        sources.insert("base".to_string(), gray(3, &[0.0, 1.0, 0.0]));
        let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
        assert!((out.data[4] - 1.0 / 3.0).abs() < 1e-6, "blurred center: {}", out.data[4]);

        // Wipe strip: source appears only right of the wipe edge.
        let mut stack = StripStack::new();
        stack.add_strip(Strip::new("base", "Base", StripKind::Image, 1, 0, 10)).unwrap();
        let mut wipe = Strip::new("wipe", "Wipe", StripKind::Wipe, 2, 0, 10);
        wipe.wipe_angle_deg = 0.0;
        wipe.wipe_blur = 0.0;
        stack.add_strip(wipe).unwrap();
        let mut sources = BTreeMap::new();
        sources.insert("base".to_string(), solid(4, 1, [0.0, 0.0, 0.0, 1.0]));
        sources.insert("wipe".to_string(), solid(4, 1, [1.0, 1.0, 1.0, 1.0]));
        let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
        assert_eq!(out.data[0], 0.0, "wipe left keeps base");
        assert_eq!(out.data[3 * 4], 1.0, "wipe right shows source");

        // Mask strip multiplies the stack below by its R channel.
        let mut stack = StripStack::new();
        stack.add_strip(Strip::new("base", "Base", StripKind::Image, 1, 0, 10)).unwrap();
        stack.add_strip(Strip::new("mask", "Mask", StripKind::Mask, 2, 0, 10)).unwrap();
        let mut sources = BTreeMap::new();
        sources.insert("base".to_string(), gray(2, &[0.5, 0.5]));
        sources.insert(
            "mask".to_string(),
            FloatImage {
                width: 2,
                height: 1,
                data: vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
            },
        );
        let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
        assert_eq!(out.data[0], 0.5, "mask keeps left");
        assert_eq!(out.data[4], 0.0, "mask cuts right");

        // MultiCamSelector picks the indexed source.
        let mut stack = StripStack::new();
        let mut cam = Strip::new("cam", "Cam", StripKind::MultiCamSelector, 1, 0, 10);
        cam.camera_index = 1;
        stack.add_strip(cam).unwrap();
        let mut sources = BTreeMap::new();
        sources.insert("cam#1".to_string(), solid(1, 1, [1.0, 1.0, 1.0, 1.0]));
        let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
        assert_eq!(out.data[0], 1.0, "multicam index 1 white");

        // Adjustment layer with a brightening Compositor modifier.
        let bright = CompositorDag {
            nodes: vec![
                DagNode {
                    id: "src".into(),
                    kind: DagNodeKind::AovImageInput {
                        channel: AovChannel::Combined,
                    },
                },
                DagNode {
                    id: "grade".into(),
                    kind: DagNodeKind::BrightContrast {
                        brightness: 0.25,
                        contrast: 1.0,
                    },
                },
                DagNode {
                    id: "view".into(),
                    kind: DagNodeKind::Viewer,
                },
            ],
            links: vec![
                crate::compositor::DagLink {
                    from_node: "src".into(),
                    from_socket: "image".into(),
                    to_node: "grade".into(),
                    to_socket: "image".into(),
                },
                crate::compositor::DagLink {
                    from_node: "grade".into(),
                    from_socket: "image".into(),
                    to_node: "view".into(),
                    to_socket: "image".into(),
                },
            ],
        };
        let mut stack = StripStack::new();
        stack.add_strip(Strip::new("base", "Base", StripKind::Image, 1, 0, 10)).unwrap();
        let mut adj = Strip::new("adj", "Adjust", StripKind::AdjustmentLayer, 2, 0, 10);
        adj.strip_modifiers = vec![StripModifier::Compositor { dag: bright }];
        stack.add_strip(adj).unwrap();
        let mut sources = BTreeMap::new();
        sources.insert("base".to_string(), solid(2, 1, [0.5, 0.5, 0.5, 1.0]));
        let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
        assert!((out.data[0] - 0.75).abs() < 1e-6, "adjustment grade: {}", out.data[0]);

        // SRT export: exact cue formatting at 24 fps.
        let mut stack = StripStack::new();
        let mut t1 = Strip::new("t1", "Hello", StripKind::Text, 1, 0, 48);
        t1.text = "Hello".to_string();
        let mut t2 = Strip::new("t2", "World", StripKind::Text, 1, 48, 72);
        t2.text = "World\nline2".to_string();
        stack.add_strip(t1).unwrap();
        stack.add_strip(t2).unwrap();
        let srt = stack.export_srt(24.0);
        assert_eq!(
            srt,
            "1\n00:00:00,000 --> 00:00:02,000\nHello\n\n2\n00:00:02,000 --> 00:00:03,000\nWorld\nline2\n\n"
        );
    }

    /// K-CMP11.1: video strip modifiers apply through evaluate_frame.
    #[test]
    fn video_strip_modifiers_evaluate() {
        use crate::compositor::{DagEvalBackend, FloatImage};
        use std::collections::BTreeMap;
        let solid = |px: [f32; 4]| FloatImage {
            width: 1,
            height: 1,
            data: px.to_vec(),
        };
        let run = |modifier: StripModifier, src: [f32; 4]| -> [f32; 4] {
            let mut stack = StripStack::new();
            let mut strip = Strip::new("s", "S", StripKind::Image, 1, 0, 10);
            strip.strip_modifiers = vec![modifier];
            stack.add_strip(strip).unwrap();
            let mut sources = BTreeMap::new();
            sources.insert("s".to_string(), solid(src));
            let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
            [out.data[0], out.data[1], out.data[2], out.data[3]]
        };
        // BrightnessContrast legacy formula: (0.5-0.5)*1+0.5+0.25 = 0.75.
        let out = run(
            StripModifier::BrightnessContrast {
                brightness: 0.25,
                contrast: 1.0,
            },
            [0.5, 0.5, 0.5, 1.0],
        );
        assert!((out[0] - 0.75).abs() < 1e-6, "bc modifier: {out:?}");
        // ColorBalance Blender LGG lift 0.2: 0.5 -> 0.1.
        let out = run(
            StripModifier::ColorBalance {
                lift: [0.2; 3],
                gamma: [1.0; 3],
                gain: [1.0; 3],
            },
            [0.5, 0.5, 0.5, 1.0],
        );
        assert!((out[0] - 0.1).abs() < 1e-6, "cb modifier: {out:?}");
        // Curves on Red only: 0.5 -> 0.75 (knot), G/B untouched.
        let out = run(
            StripModifier::Curves {
                points: vec![[0.0, 0.0], [0.5, 0.75], [1.0, 1.0]],
                channel: CurveChannel::Red,
            },
            [0.5, 0.5, 0.5, 1.0],
        );
        assert!((out[0] - 0.75).abs() < 1e-6 && (out[1] - 0.5).abs() < 1e-6, "curves: {out:?}");
        // WhiteBalance at neutral 6500 K / tint 0 is identity.
        let out = run(
            StripModifier::WhiteBalance {
                temperature: 6500.0,
                tint: 0.0,
            },
            [0.25, 0.5, 0.75, 1.0],
        );
        assert!((out[0] - 0.25).abs() < 1e-5 && (out[2] - 0.75).abs() < 1e-5, "wb identity: {out:?}");
        // ToneMap RhSimple modifier on 0.18 uniform.
        let out = run(
            StripModifier::ToneMap {
                tone_type: crate::compositor::ToneMapType::RhSimple,
                key: 0.18,
                balance: 1.0,
                gamma: 1.0,
                intensity: 0.0,
                contrast: 0.0,
                light_adaptation: 0.0,
                chromatic_adaptation: 0.0,
            },
            [0.18, 0.18, 0.18, 1.0],
        );
        assert!((out[0] - 0.18 / 1.18).abs() < 1e-5, "tonemap modifier: {out:?}");
        // Mask modifier with alpha 0.5 layer halves the strip alpha.
        use crate::compositor::mask::{MaskDatablock, MaskLayer, MaskPoint, MaskSpline};
        let pt = |x: f32, y: f32| MaskPoint {
            x,
            y,
            handle_left: [x, y],
            handle_right: [x, y],
            feather: 0.0,
        };
        let block = MaskDatablock {
            layers: vec![MaskLayer {
                name: "m".into(),
                splines: vec![MaskSpline {
                    points: vec![pt(0.0, 0.0), pt(1.0, 0.0), pt(1.0, 1.0), pt(0.0, 1.0)],
                    cyclic: true,
                    use_fill: true,
                }],
                blend: crate::compositor::mask::MaskBlendMode::Replace,
                invert: false,
                alpha: 0.5,
                shape_keys: vec![],
            }],
        };
        let out = run(
            StripModifier::Mask {
                datablock: block,
                invert: false,
            },
            [0.8, 0.8, 0.8, 1.0],
        );
        // Straight-out alpha is the masked 0.5 (premul round-trip).
        assert!((out[3] - 0.5).abs() < 1e-5, "mask modifier alpha: {out:?}");
    }
}
