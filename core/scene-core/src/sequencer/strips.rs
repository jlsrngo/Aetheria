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

use super::proxy::ProxyScale;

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

/// How a strip's (cropped) image fits the canvas (K-CMP12.2):
/// `Fill` covers (uniform scale = max axis ratio), `Fit` letterboxes
/// (uniform scale = min axis ratio), `Stretch` scales axes independently.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StripTransformFit {
    #[default]
    Fill,
    Fit,
    Stretch,
}

/// Strip resampling filter (K-CMP12.2). `Subsampled` maps to Bilinear in
/// v1 (documented deviation; a mip chain is deferred).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StripFilterType {
    #[default]
    Bilinear,
    Nearest,
    Cubic,
    Subsampled,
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

fn default_strip_origin() -> f32 {
    0.5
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
    /// Arbitrary frequency-vs-dB curve equalizer matching Blender `SOUND_EQUALIZER`
    /// (`SEQ_MOD_SOUND_EQUALIZER`: `EQCurveMappingData` + FFT minimum-phase FIR).
    SoundEqualizerCurve { points: Vec<[f32; 2]> },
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

/// One retiming key on a strip (K-CMP13.1): at timeline `frame` the
/// effective speed becomes `speed_factor` (absolute; 0 = freeze frame)
/// until the next key. `transition_frames` ramps the speed linearly
/// from the previous segment's speed over the frames *ending* at
/// `frame` (speed-transition ramp). When keys exist they replace
/// `Strip.speed` (kept only for the pre-first-key segment).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetimingKey {
    pub frame: i32,
    pub speed_factor: f32,
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub transition_frames: u32,
}

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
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
    /// Source-frame offset added by slip/split retiming (K-CMP12.1).
    #[serde(default)]
    pub source_offset: i32,
    /// Linked A/V partner strip id (K-CMP12.1 Connect).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linked_id: Option<String>,
    /// Edit lock (K-CMP12.1): mutating ops reject locked strips.
    #[serde(default)]
    pub locked: bool,
    /// Color tag label (K-CMP12.1; "" = none, Blender color tags).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub color_tag: String,
    /// Meta collapse display state (K-CMP12.1 Meta Toggle; evaluation
    /// unaffected).
    #[serde(default)]
    pub meta_collapsed: bool,
    /// 2D transform translation in canvas pixels (K-CMP12.2).
    #[serde(default)]
    pub transform_x: f32,
    #[serde(default)]
    pub transform_y: f32,
    /// 2D transform scale factors (K-CMP12.2; must be finite non-zero).
    #[serde(default = "default_seq_one")]
    pub transform_scale_x: f32,
    #[serde(default = "default_seq_one")]
    pub transform_scale_y: f32,
    /// 2D transform rotation in degrees (K-CMP12.2).
    #[serde(default)]
    pub transform_rotation_deg: f32,
    /// Transform pivot as a canvas fraction 0..=1 (K-CMP12.2; 0.5 = center).
    #[serde(default = "default_strip_origin")]
    pub transform_origin_x: f32,
    #[serde(default = "default_strip_origin")]
    pub transform_origin_y: f32,
    /// Crop amounts in source pixels (K-CMP12.2).
    #[serde(default)]
    pub crop_left: u32,
    #[serde(default)]
    pub crop_right: u32,
    #[serde(default)]
    pub crop_top: u32,
    #[serde(default)]
    pub crop_bottom: u32,
    /// Mirror flips applied after crop (K-CMP12.2).
    #[serde(default)]
    pub mirror_x: bool,
    #[serde(default)]
    pub mirror_y: bool,
    /// Fit mode into the canvas (K-CMP12.2).
    #[serde(default)]
    pub transform_fit: StripTransformFit,
    /// Resampling filter (K-CMP12.2).
    #[serde(default)]
    pub strip_filter: StripFilterType,
    /// Fade-in / fade-out lengths in frames (K-CMP12.2; 0 = no fade).
    #[serde(default)]
    pub fade_in_frames: u32,
    #[serde(default)]
    pub fade_out_frames: u32,
    /// Retiming keys sorted by frame (K-CMP13.1; empty = legacy uniform
    /// `speed` mapping).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retiming_keys: Vec<RetimingKey>,
    /// Pitch correction for retimed audio (`SEQ_AUDIO_PITCH_CORRECTION`,
    /// K-CMP13.2): WSOLA time-stretch keeps pitch; off = playback-rate
    /// resampling (chipmunk/robot artifacts at extreme speeds).
    #[serde(default)]
    pub pitch_correction: bool,
    /// Use the stack proxy scale for this strip's source during preview
    /// evaluation (K-CMP14.1; project-level `StripStack.proxy_scale`).
    #[serde(default)]
    pub use_proxy: bool,
    /// Base playback volume (K-CMP16.1; `volume_keys` override per frame).
    #[serde(default = "default_seq_one")]
    pub volume: f32,
    /// Volume keyframes `[frame, gain]` (K-CMP16.1, linear interp).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub volume_keys: Vec<[f32; 2]>,
    /// Pan keyframes `[frame, pan]` with pan in -1..=1 (K-CMP16.1).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pan_keys: Vec<[f32; 2]>,
    /// Pitch keyframes `[frame, semitones]` (K-CMP16.1; average applied
    /// as whole-buffer shift in mixdown v1).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pitch_keys: Vec<[f32; 2]>,
    /// 3D spatialization switch (K-CMP16.1): distance gain + stereo pan
    /// from `sound_position` relative to the listener in mixdown.
    #[serde(default)]
    pub sound_3d: bool,
    #[serde(default)]
    pub sound_position: [f32; 3],
}

/// Evaluates a `[frame, value]` keyframe curve at `frame` (K-CMP16.1):
/// linear interpolation between keys, clamped at the ends; empty
/// curve yields `default_value`. Assumes keys sorted by frame.
fn eval_key_fcurve(keys: &[[f32; 2]], frame: f32, default_value: f32) -> f32 {
    if keys.is_empty() {
        return default_value;
    }
    if frame <= keys[0][0] {
        return keys[0][1];
    }
    for w in keys.windows(2) {
        let (f0, v0) = (w[0][0], w[0][1]);
        let (f1, v1) = (w[1][0], w[1][1]);
        if frame <= f1 {
            if f1 <= f0 {
                return v1;
            }
            let t = (frame - f0) / (f1 - f0);
            return v0 + (v1 - v0) * t;
        }
    }
    keys[keys.len() - 1][1]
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
            source_offset: 0,
            linked_id: None,
            locked: false,
            color_tag: String::new(),
            meta_collapsed: false,
            transform_x: 0.0,
            transform_y: 0.0,
            transform_scale_x: 1.0,
            transform_scale_y: 1.0,
            transform_rotation_deg: 0.0,
            transform_origin_x: 0.5,
            transform_origin_y: 0.5,
            crop_left: 0,
            crop_right: 0,
            crop_top: 0,
            crop_bottom: 0,
            mirror_x: false,
            mirror_y: false,
            transform_fit: StripTransformFit::Fill,
            strip_filter: StripFilterType::Bilinear,
            fade_in_frames: 0,
            fade_out_frames: 0,
            retiming_keys: Vec::new(),
            pitch_correction: false,
            use_proxy: false,
            volume: 1.0,
            volume_keys: Vec::new(),
            pan_keys: Vec::new(),
            pitch_keys: Vec::new(),
            sound_3d: false,
            sound_position: [0.0; 3],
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
        if !self.transform_scale_x.is_finite()
            || !self.transform_scale_y.is_finite()
            || self.transform_scale_x == 0.0
            || self.transform_scale_y == 0.0
            || !self.transform_x.is_finite()
            || !self.transform_y.is_finite()
            || !self.transform_rotation_deg.is_finite()
        {
            return Err(format!(
                "[CHECK] Strip '{}' has invalid transform scale/translation/rotation",
                self.id
            ));
        }
        if !self.volume.is_finite() || self.volume < 0.0 {
            return Err(format!(
                "[CHECK] Strip '{}' has invalid volume {}",
                self.id, self.volume
            ));
        }
        for (name, keys) in [
            ("volume", &self.volume_keys),
            ("pan", &self.pan_keys),
            ("pitch", &self.pitch_keys),
        ] {
            let mut prev: Option<f32> = None;
            for k in keys {
                if !k[0].is_finite() || !k[1].is_finite() {
                    return Err(format!(
                        "[CHECK] Strip '{}' has a non-finite {name} keyframe",
                        self.id
                    ));
                }
                if prev.is_some_and(|p| k[0] < p) {
                    return Err(format!(
                        "[CHECK] Strip '{}' {name} keyframes must be sorted by frame",
                        self.id
                    ));
                }
                prev = Some(k[0]);
            }
        }
        // Retiming keys (K-CMP13.1): strictly increasing frames inside
        // the strip range, finite non-negative speed factors (0 = freeze).
        let mut prev_key_frame: Option<i32> = None;
        for key in &self.retiming_keys {
            if key.frame < self.start_frame || key.frame > self.end_frame {
                return Err(format!(
                    "[CHECK] Strip '{}' retiming key frame {} outside {}..={}",
                    self.id, key.frame, self.start_frame, self.end_frame
                ));
            }
            if prev_key_frame.is_some_and(|p| key.frame <= p) {
                return Err(format!(
                    "[CHECK] Strip '{}' retiming key frames must be strictly increasing",
                    self.id
                ));
            }
            if !key.speed_factor.is_finite() || key.speed_factor < 0.0 {
                return Err(format!(
                    "[CHECK] Strip '{}' retiming key at {} has invalid speed factor {}",
                    self.id, key.frame, key.speed_factor
                ));
            }
            prev_key_frame = Some(key.frame);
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

    /// Source frame mapped from a timeline-axis frame through this strip's
    /// retiming (speed) plus slip/split offset (K-CMP12.1). With
    /// retiming keys (K-CMP13.1) the mapping integrates the piecewise
    /// segment speeds (freeze = 0, ramps linear in speed).
    fn source_frame_at(&self, axis_frame: f32) -> i32 {
        if self.retiming_keys.is_empty() {
            self.start_frame
                + self.source_offset
                + ((axis_frame - self.start_frame as f32) * self.speed).round() as i32
        } else {
            self.retiming_source_at(axis_frame).round() as i32
        }
    }

    /// Float source frame under retiming keys (K-CMP13.1): analytic
    /// integral of segment speeds from `start_frame` (speed = strip
    /// `speed` before the first key, then each key's factor; a key's
    /// `transition_frames` ramp linearly interpolates the speed over
    /// the span ending at that key).
    pub fn retiming_source_at(&self, axis_frame: f32) -> f32 {
        let start = self.start_frame as f32;
        let base = start + self.source_offset as f32;
        if axis_frame <= start {
            return base;
        }
        let mut cursor = start;
        let mut integral = 0.0f32;
        let mut cur_speed = self.speed;
        let mut prev_frame = start;
        for key in &self.retiming_keys {
            let kf = key.frame as f32;
            if kf <= cursor {
                cur_speed = key.speed_factor;
                prev_frame = kf;
                continue;
            }
            let ramp_start = if key.transition_frames > 0 {
                (kf - key.transition_frames as f32).max(prev_frame)
            } else {
                kf
            };
            let const_end = ramp_start.min(axis_frame);
            if const_end > cursor {
                integral += cur_speed * (const_end - cursor);
                cursor = const_end;
            }
            if cursor >= axis_frame {
                break;
            }
            if ramp_start < kf {
                let ramp_end = kf.min(axis_frame);
                let seg_len = kf - ramp_start;
                let done = ramp_end - ramp_start;
                integral += cur_speed * done
                    + (key.speed_factor - cur_speed) * done * done / (2.0 * seg_len);
                cursor = ramp_end;
            }
            if cursor >= axis_frame {
                break;
            }
            cur_speed = key.speed_factor;
            prev_frame = kf;
        }
        if cursor < axis_frame {
            integral += cur_speed * (axis_frame - cursor);
        }
        base + integral
    }

    /// Effective playback speed at a timeline frame (K-CMP13.1):
    /// strip `speed` without keys; segment speed (ramp-lerped inside a
    /// transition) with keys. Freeze segments report 0.
    pub fn effective_speed_at(&self, axis_frame: f32) -> f32 {
        if self.retiming_keys.is_empty() {
            return self.speed;
        }
        let start = self.start_frame as f32;
        let t = axis_frame.max(start);
        let mut cur_speed = self.speed;
        let mut prev_frame = start;
        for key in &self.retiming_keys {
            let kf = key.frame as f32;
            if t < kf {
                if key.transition_frames > 0 {
                    let ramp_start = (kf - key.transition_frames as f32).max(prev_frame);
                    if t >= ramp_start && kf > ramp_start {
                        let f = (t - ramp_start) / (kf - ramp_start);
                        return cur_speed + (key.speed_factor - cur_speed) * f;
                    }
                }
                return cur_speed;
            }
            cur_speed = key.speed_factor;
            prev_frame = kf;
        }
        cur_speed
    }

    /// Retimes this strip's audio samples by its average effective
    /// speed (K-CMP13.2): source span / timeline span over the strip
    /// range (variable-speed keys collapse to their mean for the
    /// sample-domain stretch — documented v1). With
    /// `pitch_correction` the stretch is WSOLA pitch-preserving;
    /// without it, playback-rate resampling (pitch follows speed).
    /// A fully frozen strip (zero span) is `[CHECK]`.
    pub fn retime_audio_samples(
        &self,
        samples: &[f32],
        sample_rate: u32,
    ) -> Result<Vec<f32>, String> {
        let span_frames = (self.end_frame - self.start_frame).max(1) as f32;
        let avg_speed = if self.retiming_keys.is_empty() {
            self.speed
        } else {
            (self.retiming_source_at(self.end_frame as f32)
                - self.retiming_source_at(self.start_frame as f32))
                / span_frames
        };
        if !avg_speed.is_finite() || avg_speed <= 0.0 {
            return Err(format!(
                "[CHECK] strip '{}' retimed average speed must be > 0 (got {avg_speed})",
                self.id
            ));
        }
        if self.pitch_correction {
            crate::sequencer::sound::pitch_correct_time_stretch(samples, avg_speed, sample_rate)
        } else {
            let semitones = 12.0 * avg_speed.log2();
            crate::sequencer::sound::apply_pitch(samples, semitones, 0.0)
        }
    }

    /// Public source-frame mapping (K-CMP16.1 audio placement):
    /// timeline-axis frame -> source frame through retiming + offset.
    pub fn mapped_source_frame(&self, axis_frame: f32) -> i32 {
        self.source_frame_at(axis_frame)
    }

    /// Volume at a timeline frame (K-CMP16.1): volume keys override
    /// the base `volume`; result clamped to >= 0.
    pub fn volume_at(&self, frame: f32) -> f32 {
        eval_key_fcurve(&self.volume_keys, frame, self.volume).max(0.0)
    }

    /// Stereo pan at a timeline frame (K-CMP16.1), -1 (left) ..= 1 (right).
    pub fn pan_at(&self, frame: f32) -> f32 {
        eval_key_fcurve(&self.pan_keys, frame, 0.0).clamp(-1.0, 1.0)
    }

    /// Pitch offset in semitones at a timeline frame (K-CMP16.1).
    pub fn pitch_semitones_at(&self, frame: f32) -> f32 {
        eval_key_fcurve(&self.pitch_keys, frame, 0.0)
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
    /// 2D transform + crop + mirror + fit/filter + fades carried from the
    /// leaf strip (K-CMP12.2).
    #[serde(default)]
    pub transform_x: f32,
    #[serde(default)]
    pub transform_y: f32,
    #[serde(default = "default_seq_one")]
    pub transform_scale_x: f32,
    #[serde(default = "default_seq_one")]
    pub transform_scale_y: f32,
    #[serde(default)]
    pub transform_rotation_deg: f32,
    #[serde(default = "default_strip_origin")]
    pub transform_origin_x: f32,
    #[serde(default = "default_strip_origin")]
    pub transform_origin_y: f32,
    #[serde(default)]
    pub crop_left: u32,
    #[serde(default)]
    pub crop_right: u32,
    #[serde(default)]
    pub crop_top: u32,
    #[serde(default)]
    pub crop_bottom: u32,
    #[serde(default)]
    pub mirror_x: bool,
    #[serde(default)]
    pub mirror_y: bool,
    #[serde(default)]
    pub transform_fit: StripTransformFit,
    #[serde(default)]
    pub strip_filter: StripFilterType,
    #[serde(default)]
    pub fade_in_frames: u32,
    #[serde(default)]
    pub fade_out_frames: u32,
    /// Proxy usage flag carried from the leaf strip (K-CMP14.1).
    #[serde(default)]
    pub use_proxy: bool,
}

/// VSE channel header (K-CMP12.1): name/mute/lock per channel index.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VseChannel {
    pub index: i32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default)]
    pub mute: bool,
    #[serde(default)]
    pub locked: bool,
}

impl VseChannel {
    pub fn new(index: i32) -> Self {
        Self {
            index,
            name: String::new(),
            mute: false,
            locked: false,
        }
    }
}

/// Ordered strip stack (the editorial timeline document).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StripStack {
    pub strips: Vec<Strip>,
    /// Channel headers (K-CMP12.1); missing entries default to unmuted.
    pub channels: Vec<VseChannel>,
    /// Preview proxy scale for strips with `use_proxy` (K-CMP14.1).
    pub proxy_scale: ProxyScale,
}

impl StripStack {
    pub fn new() -> Self {
        Self::default()
    }

    /// Validates the whole strip tree (K-CMP18 contract surface):
    /// ids unique, ranges sane, retiming keys well-formed.
    pub fn validate(&self) -> Result<(), String> {
        self.validate_tree()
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
        let muted_channels: std::collections::HashSet<i32> = self
            .channels
            .iter()
            .filter(|c| c.mute)
            .map(|c| c.index)
            .collect();
        let mut out = Vec::new();
        for strip in &self.strips {
            collect_active(strip, frame as f32, 1.0, &muted_channels, &mut out);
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
                            // K-CMP14.1: proxy preview — downscale the
                            // source, then restore to the accumulator
                            // canvas when a stack exists below.
                            let mut cur =
                                if r.use_proxy && self.proxy_scale != ProxyScale::Full {
                                    let small = super::proxy::downscale_box(src, self.proxy_scale);
                                    match &acc {
                                        Some(a) => {
                                            super::proxy::upscale_bilinear(&small, a.width, a.height)
                                        }
                                        None => small,
                                    }
                                } else {
                                    src.clone()
                                };
                            for modifier in &r.strip_modifiers {
                                let ctx = dag_ctx(cur.clone());
                                cur = apply_strip_modifier(cur, modifier, &ctx, backend)?;
                            }
                            cur
                        }
                        None => continue,
                    }
                };
            // K-CMP12.2: strip 2D transform (crop/mirror/fit/filter/fade)
            // applies to the strip's own image before modifiers-blend;
            // canvas = accumulator size, else the cropped source size.
            let canvas = acc.as_ref().map(|a| (a.width, a.height));
            let strip_img = apply_strip_transform(&strip_img, r, canvas, frame)?;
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

    // ---- K-CMP12.1: NLE editing & channel operations ----

    fn validate_tree(&self) -> Result<(), String> {
        let mut seen = Vec::new();
        for s in &self.strips {
            s.validate(&mut seen)?;
        }
        Ok(())
    }

    fn check_unlocked(&self, strip: &Strip) -> Result<(), String> {
        if strip.locked {
            return Err(format!("[CHECK] strip '{}' is locked", strip.id));
        }
        if let Some(ch) = self.channels.iter().find(|c| c.index == strip.channel) {
            if ch.locked {
                return Err(format!("[CHECK] channel {} is locked", strip.channel));
            }
        }
        Ok(())
    }

    fn find_read(&self, id: &str) -> Result<Strip, String> {
        find_strip(&self.strips, id)
            .cloned()
            .ok_or_else(|| format!("[CHECK] strip '{id}' not found"))
    }

    fn top_index(&self, id: &str) -> Result<usize, String> {
        self.strips
            .iter()
            .position(|s| s.id == id)
            .ok_or_else(|| {
                format!("[CHECK] strip '{id}' not found at top level (ripple/meta ops are top-level in v1)")
            })
    }

    /// Read-only lookup by id at any nesting depth (K-CMP12.1).
    pub fn get_strip(&self, id: &str) -> Option<&Strip> {
        find_strip(&self.strips, id)
    }

    fn find_mut_any(&mut self, id: &str) -> Result<&mut Strip, String> {
        find_strip_mut(&mut self.strips, id)
            .ok_or_else(|| format!("[CHECK] strip '{id}' not found"))
    }

    /// Split (Hard/Soft) at `frame` (K-CMP12.1). Hard preserves source
    /// continuity through the strip speed; Soft keeps the right piece's
    /// source offset unchanged (documented discontinuity at speed != 1).
    /// Returns `[left_id, right_id]`.
    pub fn split_strip(&mut self, id: &str, frame: i32, soft: bool) -> Result<Vec<String>, String> {
        let target = self.find_read(id)?;
        self.check_unlocked(&target)?;
        if frame <= target.start_frame || frame > target.end_frame {
            return Err(format!(
                "[CHECK] split frame {frame} outside strip '{id}' range {}..={}",
                target.start_frame, target.end_frame
            ));
        }
        let mut right_id = format!("{id}_r{frame}");
        let mut suffix = 2;
        while contains_strip_id(&self.strips, &right_id) {
            right_id = format!("{id}_r{frame}_{suffix}");
            suffix += 1;
        }
        let out = split_in(&mut self.strips, id, frame, soft, &right_id)?;
        self.validate_tree()?;
        Ok(out)
    }

    /// Box Blade (K-CMP12.1): hard-split every strip crossing either
    /// boundary frame (optionally restricted to a channel range).
    /// Returns the number of splits performed.
    pub fn box_blade(
        &mut self,
        frame_a: i32,
        frame_b: i32,
        channels: Option<(i32, i32)>,
    ) -> Result<usize, String> {
        if frame_a >= frame_b {
            return Err(format!(
                "[CHECK] box blade requires frame_a < frame_b (got {frame_a} >= {frame_b})"
            ));
        }
        let mut ids = Vec::new();
        fn collect(strips: &[Strip], ids: &mut Vec<String>) {
            for s in strips {
                ids.push(s.id.clone());
                collect(&s.children, ids);
            }
        }
        collect(&self.strips, &mut ids);
        let mut count = 0usize;
        for id in ids {
            let Some(cur0) = self.get_strip(&id).cloned() else {
                continue;
            };
            if let Some((c0, c1)) = channels {
                if cur0.channel < c0 || cur0.channel > c1 {
                    continue;
                }
            }
            let mut cur = id.clone();
            if cur0.start_frame < frame_a && frame_a <= cur0.end_frame {
                let r = self.split_strip(&cur, frame_a, false)?;
                count += 1;
                cur = r[1].clone();
            }
            if let Some(now) = self.get_strip(&cur).cloned() {
                if now.start_frame < frame_b && frame_b <= now.end_frame {
                    self.split_strip(&cur, frame_b, false)?;
                    count += 1;
                }
            }
        }
        Ok(count)
    }

    /// Ripple delete (K-CMP12.1, top-level): remove the strip and shift
    /// later same-channel strips left by its duration.
    pub fn ripple_delete(&mut self, id: &str) -> Result<(), String> {
        let idx = self.top_index(id)?;
        let target = self.strips[idx].clone();
        self.check_unlocked(&target)?;
        let dur = target.end_frame - target.start_frame + 1;
        let channel = target.channel;
        let start0 = target.start_frame;
        self.strips.remove(idx);
        for s in &mut self.strips {
            if s.channel == channel && s.start_frame > start0 {
                s.start_frame -= dur;
                s.end_frame -= dur;
            }
        }
        self.validate_tree()
    }

    /// Ripple trim of the start edge (K-CMP12.1, top-level): following
    /// same-channel strips shift by the same delta.
    pub fn ripple_trim_start(&mut self, id: &str, new_start: i32) -> Result<(), String> {
        let idx = self.top_index(id)?;
        let target = self.strips[idx].clone();
        self.check_unlocked(&target)?;
        let old_start = target.start_frame;
        if new_start <= old_start || new_start > target.end_frame {
            return Err(format!(
                "[CHECK] ripple trim start {new_start} must be within strip '{id}' after {old_start}"
            ));
        }
        let delta = new_start - old_start;
        self.strips[idx].start_frame = new_start;
        for (i, s) in self.strips.iter_mut().enumerate() {
            if i != idx && s.channel == target.channel && s.start_frame > old_start {
                s.start_frame -= delta;
                s.end_frame -= delta;
            }
        }
        self.validate_tree()
    }

    /// Ripple trim of the end edge (K-CMP12.1, top-level).
    pub fn ripple_trim_end(&mut self, id: &str, new_end: i32) -> Result<(), String> {
        let idx = self.top_index(id)?;
        let target = self.strips[idx].clone();
        self.check_unlocked(&target)?;
        let old_end = target.end_frame;
        if new_end < target.start_frame || new_end == old_end {
            return Err(format!(
                "[CHECK] ripple trim end {new_end} invalid for strip '{id}' (start {}, current end {})",
                target.start_frame, old_end
            ));
        }
        let delta = new_end - old_end;
        self.strips[idx].end_frame = new_end;
        for (i, s) in self.strips.iter_mut().enumerate() {
            if i != idx && s.channel == target.channel && s.start_frame > old_end {
                s.start_frame += delta;
                s.end_frame += delta;
            }
        }
        self.validate_tree()
    }

    /// Slip (K-CMP12.1): shift the source window without moving the strip.
    pub fn slip_strip(&mut self, id: &str, delta_frames: i32) -> Result<(), String> {
        let target = self.find_read(id)?;
        self.check_unlocked(&target)?;
        self.find_mut_any(id)?.source_offset += delta_frames;
        self.validate_tree()
    }

    /// Gap insert (K-CMP12.1, top-level): shift strips on `channel`
    /// starting at/after `frame` right by `amount`.
    pub fn gap_insert(&mut self, frame: i32, channel: i32, amount: i32) -> Result<(), String> {
        if amount <= 0 {
            return Err(format!("[CHECK] gap insert amount must be positive (got {amount})"));
        }
        if let Some(ch) = self.channels.iter().find(|c| c.index == channel) {
            if ch.locked {
                return Err(format!("[CHECK] channel {channel} is locked"));
            }
        }
        for s in &mut self.strips {
            if s.channel == channel && s.start_frame >= frame {
                s.start_frame += amount;
                s.end_frame += amount;
            }
        }
        self.validate_tree()
    }

    /// Gap remove (K-CMP12.1, top-level): close an empty region of
    /// `amount` frames starting at `frame`. Fails if any (matching)
    /// strip overlaps the removed region.
    pub fn gap_remove(
        &mut self,
        frame: i32,
        amount: i32,
        channel: Option<i32>,
    ) -> Result<(), String> {
        if amount <= 0 {
            return Err(format!("[CHECK] gap remove amount must be positive (got {amount})"));
        }
        let matches = |s: &Strip| channel.is_none_or(|c| s.channel == c);
        for s in &self.strips {
            if matches(s) && s.start_frame < frame + amount && s.end_frame >= frame {
                return Err(format!(
                    "[CHECK] gap_remove overlaps strip '{}' ({}..={})",
                    s.id, s.start_frame, s.end_frame
                ));
            }
        }
        for s in &mut self.strips {
            if matches(s) && s.start_frame >= frame + amount {
                s.start_frame -= amount;
                s.end_frame -= amount;
            }
        }
        self.validate_tree()
    }

    /// Swap positions (channel + range) of two top-level strips.
    pub fn swap_strips(&mut self, a: &str, b: &str) -> Result<(), String> {
        if a == b {
            return Err("[CHECK] swap_strips requires two distinct strips".into());
        }
        let ia = self.top_index(a)?;
        let ib = self.top_index(b)?;
        self.check_unlocked(&self.strips[ia].clone())?;
        self.check_unlocked(&self.strips[ib].clone())?;
        let (ca, sa, ea) = (
            self.strips[ia].channel,
            self.strips[ia].start_frame,
            self.strips[ia].end_frame,
        );
        (self.strips[ia].channel, self.strips[ia].start_frame, self.strips[ia].end_frame) =
            (self.strips[ib].channel, self.strips[ib].start_frame, self.strips[ib].end_frame);
        (self.strips[ib].channel, self.strips[ib].start_frame, self.strips[ib].end_frame) =
            (ca, sa, ea);
        self.validate_tree()
    }

    /// Swap strip data (all fields except id) of two top-level strips.
    pub fn swap_strip_data(&mut self, a: &str, b: &str) -> Result<(), String> {
        if a == b {
            return Err("[CHECK] swap_strip_data requires two distinct strips".into());
        }
        let ia = self.top_index(a)?;
        let ib = self.top_index(b)?;
        self.check_unlocked(&self.strips[ia].clone())?;
        self.check_unlocked(&self.strips[ib].clone())?;
        let sa = self.strips[ia].clone();
        let sb = self.strips[ib].clone();
        let mut na = sb;
        na.id = sa.id.clone();
        let mut nb = sa;
        nb.id = self.strips[ib].id.clone();
        self.strips[ia] = na;
        self.strips[ib] = nb;
        self.validate_tree()
    }

    /// Swap inputs (K-CMP12.1): exchange source offset + speed only.
    pub fn swap_inputs(&mut self, a: &str, b: &str) -> Result<(), String> {
        if a == b {
            return Err("[CHECK] swap_inputs requires two distinct strips".into());
        }
        let ia = self.top_index(a)?;
        let ib = self.top_index(b)?;
        self.check_unlocked(&self.strips[ia].clone())?;
        self.check_unlocked(&self.strips[ib].clone())?;
        let (oa, va) = (self.strips[ia].source_offset, self.strips[ia].speed);
        self.strips[ia].source_offset = self.strips[ib].source_offset;
        self.strips[ia].speed = self.strips[ib].speed;
        self.strips[ib].source_offset = oa;
        self.strips[ib].speed = va;
        self.validate_tree()
    }

    /// Snap one strip edge to `frame` (K-CMP12.1).
    pub fn snap_strip(&mut self, id: &str, frame: i32, use_start_edge: bool) -> Result<(), String> {
        let target = self.find_read(id)?;
        self.check_unlocked(&target)?;
        let s = self.find_mut_any(id)?;
        if use_start_edge {
            s.start_frame = frame;
        } else {
            s.end_frame = frame;
        }
        self.validate_tree()
    }

    /// Connect two strips as linked partners (K-CMP12.1, mutual).
    pub fn connect_strips(&mut self, a: &str, b: &str) -> Result<(), String> {
        if a == b {
            return Err("[CHECK] connect_strips requires two distinct strips".into());
        }
        self.find_read(a)?;
        self.find_read(b)?;
        self.find_mut_any(a)?.linked_id = Some(b.to_string());
        self.find_mut_any(b)?.linked_id = Some(a.to_string());
        self.validate_tree()
    }

    /// Disconnect a strip (K-CMP12.1): clears its link and any back-link.
    pub fn disconnect_strip(&mut self, id: &str) -> Result<(), String> {
        self.find_read(id)?;
        self.find_mut_any(id)?.linked_id = None;
        clear_links_to(&mut self.strips, id);
        self.validate_tree()
    }

    /// Make Meta (K-CMP12.1): wrap top-level strips (given ids, taken in
    /// timeline order) into a new meta strip spanning their union.
    /// Children keep their frames (meta speed 1.0; documented v1).
    pub fn meta_make(
        &mut self,
        ids: &[String],
        meta_id: &str,
        name: &str,
        channel: i32,
    ) -> Result<(), String> {
        if ids.is_empty() {
            return Err("[CHECK] meta_make requires at least one strip id".into());
        }
        if contains_strip_id(&self.strips, meta_id) {
            return Err(format!("[CHECK] meta strip id '{meta_id}' already exists"));
        }
        for id in ids {
            let idx = self.top_index(id)?;
            self.check_unlocked(&self.strips[idx].clone())?;
        }
        let mut children = Vec::new();
        for id in ids {
            let pos = self.top_index(id)?;
            children.push(self.strips.remove(pos));
        }
        children.sort_by(|a, b| a.start_frame.cmp(&b.start_frame).then_with(|| a.id.cmp(&b.id)));
        let start = children.iter().map(|c| c.start_frame).min().unwrap_or(0);
        let end = children.iter().map(|c| c.end_frame).max().unwrap_or(start);
        self.strips.push(Strip::meta(meta_id, name, channel, start, end, children));
        self.validate_tree()
    }

    /// Separate Meta (K-CMP12.1): replace a top-level meta strip with its
    /// children remapped to timeline frames (inverse retiming), opacity
    /// folded in to preserve the product.
    pub fn meta_separate(&mut self, id: &str) -> Result<(), String> {
        let idx = self.top_index(id)?;
        let meta = self.strips[idx].clone();
        if meta.kind != StripKind::Meta {
            return Err(format!("[CHECK] strip '{id}' is not a meta strip"));
        }
        self.check_unlocked(&meta)?;
        let mut children = meta.children.clone();
        for child in &mut children {
            child.start_frame = meta.start_frame
                + ((child.start_frame - meta.start_frame - meta.source_offset) as f32
                    / meta.speed)
                    .round() as i32;
            child.end_frame = meta.start_frame
                + ((child.end_frame - meta.start_frame - meta.source_offset) as f32
                    / meta.speed)
                    .round() as i32;
            child.opacity = (child.opacity * meta.opacity).clamp(0.0, 1.0);
        }
        self.strips.remove(idx);
        for (i, child) in children.into_iter().enumerate() {
            self.strips.insert(idx + i, child);
        }
        self.validate_tree()
    }

    /// Meta Toggle (K-CMP12.1): flip collapse display state.
    pub fn meta_toggle(&mut self, id: &str) -> Result<bool, String> {
        let s = self.find_mut_any(id)?;
        s.meta_collapsed = !s.meta_collapsed;
        Ok(s.meta_collapsed)
    }

    /// Set strip lock flag (K-CMP12.1).
    pub fn set_strip_locked(&mut self, id: &str, locked: bool) -> Result<(), String> {
        self.find_mut_any(id)?.locked = locked;
        Ok(())
    }

    /// Set strip mute flag (K-CMP12.1).
    pub fn set_strip_muted(&mut self, id: &str, mute: bool) -> Result<(), String> {
        self.find_mut_any(id)?.mute = mute;
        Ok(())
    }

    /// Set strip color tag (K-CMP12.1; empty clears).
    pub fn set_strip_color_tag(&mut self, id: &str, tag: &str) -> Result<(), String> {
        self.find_mut_any(id)?.color_tag = tag.to_string();
        Ok(())
    }

    /// Channel header lookup (K-CMP12.1).
    pub fn channel(&self, index: i32) -> Option<&VseChannel> {
        self.channels.iter().find(|c| c.index == index)
    }

    fn ensure_channel(&mut self, index: i32) -> &mut VseChannel {
        if !self.channels.iter().any(|c| c.index == index) {
            self.channels.push(VseChannel::new(index));
            self.channels.sort_by_key(|c| c.index);
        }
        self.channels.iter_mut().find(|c| c.index == index).expect("channel ensured")
    }

    /// Rename a channel header (K-CMP12.1; created on demand).
    pub fn rename_channel(&mut self, index: i32, name: &str) {
        self.ensure_channel(index).name = name.to_string();
    }

    /// Mute/unmute a channel header (K-CMP12.1; muted channels resolve
    /// no strips in `strips_at`).
    pub fn set_channel_muted(&mut self, index: i32, mute: bool) {
        self.ensure_channel(index).mute = mute;
    }

    /// Lock/unlock a channel header (K-CMP12.1; locked channels reject
    /// edits to their strips).
    pub fn set_channel_locked(&mut self, index: i32, locked: bool) {
        self.ensure_channel(index).locked = locked;
    }

    // ---- K-CMP13.1: retiming keys / freeze frame / segment speed ----

    /// Add or update a retiming key (K-CMP13.1): at `frame` the segment
    /// speed becomes `speed_factor` (0 = freeze) until the next key;
    /// `transition_frames` ramps the speed into this key.
    pub fn add_retiming_key(
        &mut self,
        id: &str,
        frame: i32,
        speed_factor: f32,
        transition_frames: u32,
    ) -> Result<(), String> {
        let target = self.find_read(id)?;
        self.check_unlocked(&target)?;
        if frame < target.start_frame || frame > target.end_frame {
            return Err(format!(
                "[CHECK] retiming key frame {frame} outside strip '{id}' range {}..={}",
                target.start_frame, target.end_frame
            ));
        }
        if !speed_factor.is_finite() || speed_factor < 0.0 {
            return Err(format!(
                "[CHECK] retiming speed factor must be finite and >= 0 (got {speed_factor})"
            ));
        }
        upsert_retiming_key(self.find_mut_any(id)?, frame, speed_factor, transition_frames);
        self.validate_tree()
    }

    /// Delete the retiming key at `frame` (K-CMP13.1).
    pub fn delete_retiming_key(&mut self, id: &str, frame: i32) -> Result<(), String> {
        let target = self.find_read(id)?;
        self.check_unlocked(&target)?;
        let s = self.find_mut_any(id)?;
        let pos = s
            .retiming_keys
            .iter()
            .position(|k| k.frame == frame)
            .ok_or_else(|| format!("[CHECK] strip '{id}' has no retiming key at frame {frame}"))?;
        s.retiming_keys.remove(pos);
        self.validate_tree()
    }

    /// Reset retiming (K-CMP13.1): remove all keys (uniform `speed`
    /// mapping applies again; the `speed` field itself is untouched).
    pub fn reset_retiming(&mut self, id: &str) -> Result<(), String> {
        let target = self.find_read(id)?;
        self.check_unlocked(&target)?;
        self.find_mut_any(id)?.retiming_keys.clear();
        self.validate_tree()
    }

    /// Set the speed of one segment (K-CMP13.1): key at `from_frame`
    /// with `speed_factor`, plus a resume key at `to_frame` restoring
    /// the speed effective there before this call.
    pub fn set_segment_speed(
        &mut self,
        id: &str,
        from_frame: i32,
        to_frame: i32,
        speed_factor: f32,
    ) -> Result<(), String> {
        let target = self.find_read(id)?;
        self.check_unlocked(&target)?;
        if from_frame < target.start_frame
            || to_frame > target.end_frame
            || from_frame >= to_frame
        {
            return Err(format!(
                "[CHECK] segment speed range {from_frame}..{to_frame} invalid for strip '{id}' ({}..={})",
                target.start_frame, target.end_frame
            ));
        }
        if !speed_factor.is_finite() || speed_factor < 0.0 {
            return Err(format!(
                "[CHECK] segment speed factor must be finite and >= 0 (got {speed_factor})"
            ));
        }
        let resume = target.effective_speed_at(to_frame as f32);
        let s = self.find_mut_any(id)?;
        upsert_retiming_key(s, from_frame, speed_factor, 0);
        upsert_retiming_key(s, to_frame, resume, 0);
        self.validate_tree()
    }

    /// Freeze frame (K-CMP13.1): hold the source frame at `frame`
    /// (speed 0) until the next frame, then resume the prior speed.
    pub fn freeze_frame(&mut self, id: &str, frame: i32) -> Result<(), String> {
        let target = self.find_read(id)?;
        self.check_unlocked(&target)?;
        if frame < target.start_frame || frame > target.end_frame {
            return Err(format!(
                "[CHECK] freeze frame {frame} outside strip '{id}' range {}..={}",
                target.start_frame, target.end_frame
            ));
        }
        let prev = target.effective_speed_at(frame as f32);
        let s = self.find_mut_any(id)?;
        upsert_retiming_key(s, frame, 0.0, 0);
        if frame < target.end_frame {
            upsert_retiming_key(s, frame + 1, prev, 0);
        }
        self.validate_tree()
    }

    /// Toggle pitch correction on a strip (K-CMP13.2).
    pub fn set_pitch_correction(&mut self, id: &str, enabled: bool) -> Result<(), String> {
        self.find_mut_any(id)?.pitch_correction = enabled;
        Ok(())
    }
}

fn find_strip<'a>(strips: &'a [Strip], id: &str) -> Option<&'a Strip> {
    for s in strips {
        if s.id == id {
            return Some(s);
        }
        if let Some(found) = find_strip(&s.children, id) {
            return Some(found);
        }
    }
    None
}

fn find_strip_mut<'a>(strips: &'a mut [Strip], id: &str) -> Option<&'a mut Strip> {
    for s in strips.iter_mut() {
        if s.id == id {
            return Some(s);
        }
        if let Some(found) = find_strip_mut(&mut s.children, id) {
            return Some(found);
        }
    }
    None
}

fn contains_strip_id(strips: &[Strip], id: &str) -> bool {
    find_strip(strips, id).is_some()
}

fn clear_links_to(strips: &mut [Strip], id: &str) {
    for s in strips.iter_mut() {
        if s.linked_id.as_deref() == Some(id) {
            s.linked_id = None;
        }
        clear_links_to(&mut s.children, id);
    }
}

fn split_in(
    strips: &mut Vec<Strip>,
    id: &str,
    frame: i32,
    soft: bool,
    right_id: &str,
) -> Result<Vec<String>, String> {
    for i in 0..strips.len() {
        if strips[i].id == id {
            let mut right = strips[i].clone();
            right.id = right_id.to_string();
            right.start_frame = frame;
            if !soft {
                right.source_offset = strips[i].source_offset
                    + ((frame - strips[i].start_frame) as f32 * strips[i].speed).round() as i32
                    - (frame - strips[i].start_frame);
            }
            strips[i].end_frame = frame - 1;
            let left_id = strips[i].id.clone();
            strips.insert(i + 1, right);
            return Ok(vec![left_id, right_id.to_string()]);
        }
        if strips[i].kind == StripKind::Meta {
            if let Ok(r) = split_in(&mut strips[i].children, id, frame, soft, right_id) {
                return Ok(r);
            }
        }
    }
    Err(format!("[CHECK] strip '{id}' not found"))
}

fn upsert_retiming_key(
    strip: &mut Strip,
    frame: i32,
    speed_factor: f32,
    transition_frames: u32,
) {
    if let Some(k) = strip.retiming_keys.iter_mut().find(|k| k.frame == frame) {
        k.speed_factor = speed_factor;
        k.transition_frames = transition_frames;
        return;
    }
    let pos = strip.retiming_keys.partition_point(|k| k.frame < frame);
    strip.retiming_keys.insert(
        pos,
        RetimingKey {
            frame,
            speed_factor,
            transition_frames,
        },
    );
}

/// Fade ramp for a resolved strip at a timeline frame (K-CMP12.2):
/// first fade-in frame contributes `1/fade_in`, last fade-out frame
/// `1/fade_out`; no fades configured = 1.0.
fn strip_fade_factor(r: &ResolvedStrip, frame: i32) -> f32 {
    let mut f = 1.0f32;
    if r.fade_in_frames > 0 {
        let pos = (frame - r.start_frame).max(0);
        f = f.min(((pos + 1) as f32 / r.fade_in_frames as f32).clamp(0.0, 1.0));
    }
    if r.fade_out_frames > 0 {
        let rem = (r.end_frame - frame).max(0);
        f = f.min(((rem + 1) as f32 / r.fade_out_frames as f32).clamp(0.0, 1.0));
    }
    f
}

fn cubic_weight(d: f32) -> f32 {
    let d = d.abs();
    if d < 1.0 {
        1.5 * d * d * d - 2.5 * d * d + 1.0
    } else if d < 2.0 {
        -0.5 * d * d * d + 2.5 * d * d - 4.0 * d + 2.0
    } else {
        0.0
    }
}

fn sample_cubic_zero(img: &crate::compositor::FloatImage, x: f32, y: f32) -> [f32; 4] {
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let mut acc = [0.0f32; 4];
    for j in 0..4 {
        for i in 0..4 {
            let sx = x0 + i - 1;
            let sy = y0 + j - 1;
            if sx < 0 || sy < 0 || sx as u32 >= img.width || sy as u32 >= img.height {
                continue;
            }
            let w = cubic_weight(x - sx as f32) * cubic_weight(y - sy as f32);
            let si = ((sy as u32 * img.width + sx as u32) * 4) as usize;
            for ch in 0..4 {
                acc[ch] += img.data[si + ch] * w;
            }
        }
    }
    acc
}

/// Applies a strip's 2D transform (K-CMP12.2): crop, mirror, fit into
/// the canvas (`None` canvas = cropped source size), similarity warp
/// about the origin pivot with the strip filter, then the fade ramp on
/// alpha. Identity transforms short-circuit bit-exactly. `Subsampled`
/// filtering maps to Bilinear in v1 (documented deviation).
fn apply_strip_transform(
    img: &crate::compositor::FloatImage,
    r: &ResolvedStrip,
    canvas: Option<(u32, u32)>,
    frame: i32,
) -> Result<crate::compositor::FloatImage, String> {
    use crate::compositor::algos::{crop_image, flip_image, sample_bilinear_zero, FlipAxis};
    let fade = strip_fade_factor(r, frame);
    let cw = img.width as i32 - r.crop_left as i32 - r.crop_right as i32;
    let ch = img.height as i32 - r.crop_top as i32 - r.crop_bottom as i32;
    if cw <= 0 || ch <= 0 {
        return Err(format!(
            "[CHECK] strip '{}' crop empties the image ({}x{} minus crop)",
            r.id, img.width, img.height
        ));
    }
    let cropped = if r.crop_left + r.crop_right + r.crop_top + r.crop_bottom > 0 {
        crop_image(img, r.crop_left as i32, r.crop_top as i32, cw as u32, ch as u32)
    } else {
        img.clone()
    };
    let mirrored = match (r.mirror_x, r.mirror_y) {
        (true, true) => flip_image(&cropped, FlipAxis::Both),
        (true, false) => flip_image(&cropped, FlipAxis::X),
        (false, true) => flip_image(&cropped, FlipAxis::Y),
        (false, false) => cropped,
    };
    let (out_w, out_h) = canvas.unwrap_or((mirrored.width, mirrored.height));
    let needs_warp = out_w != mirrored.width
        || out_h != mirrored.height
        || r.transform_x != 0.0
        || r.transform_y != 0.0
        || r.transform_scale_x != 1.0
        || r.transform_scale_y != 1.0
        || r.transform_rotation_deg != 0.0;
    let mut out = if !needs_warp {
        mirrored
    } else {
        if !r.transform_scale_x.is_finite()
            || !r.transform_scale_y.is_finite()
            || r.transform_scale_x == 0.0
            || r.transform_scale_y == 0.0
            || !r.transform_x.is_finite()
            || !r.transform_y.is_finite()
            || !r.transform_rotation_deg.is_finite()
        {
            return Err(format!(
                "[CHECK] strip '{}' has invalid transform scale/translation/rotation",
                r.id
            ));
        }
        let (sw, sh) = (mirrored.width as f32, mirrored.height as f32);
        let (tw, th) = (out_w as f32, out_h as f32);
        let (fsx, fsy) = match r.transform_fit {
            StripTransformFit::Stretch => (tw / sw, th / sh),
            StripTransformFit::Fill => {
                let s = (tw / sw).max(th / sh);
                (s, s)
            }
            StripTransformFit::Fit => {
                let s = (tw / sw).min(th / sh);
                (s, s)
            }
        };
        let scale_x = fsx * r.transform_scale_x;
        let scale_y = fsy * r.transform_scale_y;
        let (pivot_x, pivot_y) = (
            r.transform_origin_x.clamp(0.0, 1.0) * (tw - 1.0).max(0.0),
            r.transform_origin_y.clamp(0.0, 1.0) * (th - 1.0).max(0.0),
        );
        let (src_cx, src_cy) = ((sw - 1.0) * 0.5, (sh - 1.0) * 0.5);
        let a = r.transform_rotation_deg.to_radians();
        let (cos_a, sin_a) = (a.cos(), a.sin());
        let mut data = vec![0.0f32; (out_w as usize) * (out_h as usize) * 4];
        for y in 0..out_h as i32 {
            for x in 0..out_w as i32 {
                let dx = x as f32 - pivot_x - r.transform_x;
                let dy = y as f32 - pivot_y - r.transform_y;
                let rx = dx * cos_a + dy * sin_a;
                let ry = -dx * sin_a + dy * cos_a;
                let sx = src_cx + rx / scale_x;
                let sy = src_cy + ry / scale_y;
                let v = match r.strip_filter {
                    StripFilterType::Nearest => {
                        let ix = sx.round() as i32;
                        let iy = sy.round() as i32;
                        if ix < 0
                            || iy < 0
                            || ix as u32 >= mirrored.width
                            || iy as u32 >= mirrored.height
                        {
                            [0.0; 4]
                        } else {
                            let si = ((iy as u32 * mirrored.width + ix as u32) * 4) as usize;
                            let mut px = [0.0f32; 4];
                            px.copy_from_slice(&mirrored.data[si..si + 4]);
                            px
                        }
                    }
                    StripFilterType::Cubic => sample_cubic_zero(&mirrored, sx, sy),
                    StripFilterType::Bilinear | StripFilterType::Subsampled => {
                        sample_bilinear_zero(&mirrored, sx, sy)
                    }
                };
                let di = ((y as u32 * out_w + x as u32) * 4) as usize;
                data[di..di + 4].copy_from_slice(&v);
            }
        }
        crate::compositor::FloatImage {
            width: out_w,
            height: out_h,
            data,
        }
    };
    if fade < 1.0 {
        for px in out.data.chunks_exact_mut(4) {
            px[3] *= fade;
        }
    }
    Ok(out)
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
        | StripModifier::SoundEqualizerCurve { .. }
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

fn collect_active(
    strip: &Strip,
    axis_frame: f32,
    opacity_product: f32,
    muted_channels: &std::collections::HashSet<i32>,
    out: &mut Vec<ResolvedStrip>,
) {
    if !strip.is_active_at(axis_frame) || muted_channels.contains(&strip.channel) {
        return;
    }
    let opacity = (opacity_product * strip.opacity).clamp(0.0, 1.0);
    if strip.kind == StripKind::Meta {
        // Children live in meta-local time: remap the axis frame through meta retiming.
        let meta_local = strip.source_frame_at(axis_frame) as f32;
        for child in &strip.children {
            collect_active(child, meta_local, opacity, muted_channels, out);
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
        transform_x: strip.transform_x,
        transform_y: strip.transform_y,
        transform_scale_x: strip.transform_scale_x,
        transform_scale_y: strip.transform_scale_y,
        transform_rotation_deg: strip.transform_rotation_deg,
        transform_origin_x: strip.transform_origin_x,
        transform_origin_y: strip.transform_origin_y,
        crop_left: strip.crop_left,
        crop_right: strip.crop_right,
        crop_top: strip.crop_top,
        crop_bottom: strip.crop_bottom,
        mirror_x: strip.mirror_x,
        mirror_y: strip.mirror_y,
        transform_fit: strip.transform_fit,
        strip_filter: strip.strip_filter,
        fade_in_frames: strip.fade_in_frames,
        fade_out_frames: strip.fade_out_frames,
        use_proxy: strip.use_proxy,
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

    /// K-CMP12.1: split/blade semantics, retiming offset, locks, channels.
    #[test]
    fn split_semantics_and_channel_headers() {
        // Hard split at speed 2 preserves source continuity.
        let mut stack = StripStack::new();
        let mut s = Strip::new("a", "A", StripKind::Image, 1, 0, 20);
        s.speed = 2.0;
        stack.add_strip(s).unwrap();
        let ids = stack.split_strip("a", 10, false).unwrap();
        assert_eq!(ids, vec!["a".to_string(), "a_r10".to_string()]);
        let at10 = stack.strips_at(10);
        assert_eq!(at10.len(), 1);
        assert_eq!(at10[0].id, "a_r10");
        assert_eq!(at10[0].source_frame, 20, "hard split continuity");
        assert_eq!(stack.strips_at(9)[0].source_frame, 18);
        // Split outside range fails.
        assert!(stack.split_strip("a", 0, false).is_err());

        // Soft split keeps offset unchanged (documented discontinuity).
        let mut stack = StripStack::new();
        let mut s = Strip::new("a", "A", StripKind::Image, 1, 0, 20);
        s.speed = 2.0;
        stack.add_strip(s).unwrap();
        stack.split_strip("a", 10, true).unwrap();
        assert_eq!(stack.strips_at(10)[0].source_frame, 10);

        // Box blade splits crossing strips at both boundaries.
        let mut stack = StripStack::new();
        stack.add_strip(Strip::new("b", "B", StripKind::Image, 1, 0, 30)).unwrap();
        stack.add_strip(Strip::new("c", "C", StripKind::Image, 2, 0, 30)).unwrap();
        let n = stack.box_blade(10, 20, Some((1, 1))).unwrap();
        assert_eq!(n, 2);
        assert!(stack.get_strip("b_r10").is_some());
        assert!(stack.get_strip("b_r10_r20").is_some());
        assert!(stack.get_strip("c_r10").is_none(), "channel filter excludes ch2");

        // Channel headers: rename + mute hides strips; lock rejects edits.
        stack.rename_channel(2, "Foreground");
        assert_eq!(stack.channel(2).unwrap().name, "Foreground");
        stack.set_channel_muted(2, true);
        assert!(stack.strips_at(5).iter().all(|r| r.channel != 2));
        stack.set_channel_muted(2, false);
        stack.set_channel_locked(1, true);
        let err = stack.slip_strip("b", 3).unwrap_err();
        assert!(err.contains("locked"), "channel lock: {err}");
        stack.set_channel_locked(1, false);
        stack.set_strip_locked("b", true).unwrap();
        assert!(stack.slip_strip("b", 3).unwrap_err().contains("locked"));
        stack.set_strip_locked("b", false).unwrap();
        stack.slip_strip("b", 5).unwrap();
        assert_eq!(stack.get_strip("b").unwrap().source_offset, 5);
        stack.set_strip_color_tag("b", "red").unwrap();
        assert_eq!(stack.get_strip("b").unwrap().color_tag, "red");
    }

    /// K-CMP12.1: ripple trim/delete, gap insert/remove, swap, snap,
    /// connect/disconnect, meta make/separate/toggle.
    #[test]
    fn nle_editing_operations() {
        // Ripple trim start shifts following same-channel strips.
        let mut stack = StripStack::new();
        stack.add_strip(Strip::new("d", "D", StripKind::Image, 1, 0, 9)).unwrap();
        stack.add_strip(Strip::new("e", "E", StripKind::Image, 1, 20, 29)).unwrap();
        stack.ripple_trim_start("d", 5).unwrap();
        assert_eq!(stack.get_strip("d").unwrap().start_frame, 5);
        assert_eq!(stack.get_strip("e").unwrap().start_frame, 15);
        // Ripple delete (duration 5) closes the hole by its duration.
        stack.ripple_delete("d").unwrap();
        assert_eq!(stack.get_strip("e").unwrap().start_frame, 10);
        assert_eq!(stack.get_strip("e").unwrap().end_frame, 19);
        // Gap insert / remove round-trip.
        stack.gap_insert(0, 1, 4).unwrap();
        assert_eq!(stack.get_strip("e").unwrap().start_frame, 14);
        assert!(stack.gap_remove(10, 5, Some(1)).unwrap_err().contains("overlaps"));
        stack.gap_remove(0, 4, Some(1)).unwrap();
        assert_eq!(stack.get_strip("e").unwrap().start_frame, 10);

        // Swap positions / inputs; snap edge.
        let mut stack = StripStack::new();
        let mut x = Strip::new("x", "X", StripKind::Image, 1, 0, 9);
        x.speed = 1.5;
        let mut y = Strip::new("y", "Y", StripKind::Image, 2, 20, 29);
        y.speed = 0.5;
        stack.add_strip(x).unwrap();
        stack.add_strip(y).unwrap();
        stack.swap_inputs("x", "y").unwrap();
        assert_eq!(stack.get_strip("x").unwrap().speed, 0.5);
        assert_eq!(stack.get_strip("y").unwrap().speed, 1.5);
        stack.swap_strips("x", "y").unwrap();
        assert_eq!(stack.get_strip("x").unwrap().channel, 2);
        assert_eq!(stack.get_strip("x").unwrap().start_frame, 20);
        stack.snap_strip("x", 25, true).unwrap();
        assert_eq!(stack.get_strip("x").unwrap().start_frame, 25);
        // Connect/disconnect mutual links.
        stack.connect_strips("x", "y").unwrap();
        assert_eq!(stack.get_strip("x").unwrap().linked_id.as_deref(), Some("y"));
        assert_eq!(stack.get_strip("y").unwrap().linked_id.as_deref(), Some("x"));
        stack.disconnect_strip("x").unwrap();
        assert!(stack.get_strip("y").unwrap().linked_id.is_none());

        // Meta make / toggle / separate round-trip with opacity folding.
        let mut stack = StripStack::new();
        stack.add_strip(Strip::new("m1", "M1", StripKind::Image, 1, 0, 9)).unwrap();
        stack.add_strip(Strip::new("m2", "M2", StripKind::Image, 1, 10, 19)).unwrap();
        stack
            .meta_make(&["m1".to_string(), "m2".to_string()], "meta", "Sequence", 3)
            .unwrap();
        let meta = stack.get_strip("meta").unwrap().clone();
        assert_eq!(meta.kind, StripKind::Meta);
        assert_eq!((meta.start_frame, meta.end_frame), (0, 19));
        assert_eq!(stack.strips_at(5).len(), 1);
        assert!(stack.meta_toggle("meta").unwrap());
        assert!(!stack.meta_toggle("meta").unwrap());
        stack.strips[0].opacity = 0.5;
        stack.meta_separate("meta").unwrap();
        assert!(stack.get_strip("meta").is_none());
        let m1 = stack.get_strip("m1").unwrap();
        assert_eq!((m1.start_frame, m1.end_frame), (0, 9));
        assert!((m1.opacity - 0.5).abs() < 1e-6, "opacity folded: {}", m1.opacity);
    }

    /// K-CMP12.2: strip transform evaluation (translate/crop/mirror/
    /// rotation/fit/fade) inside evaluate_frame.
    #[test]
    fn strip_transform_evaluation() {
        use crate::compositor::{DagEvalBackend, FloatImage};
        use std::collections::BTreeMap;
        let run = |strip: Strip, sources: &BTreeMap<String, FloatImage>, frame: i32| {
            let mut stack = StripStack::new();
            stack.add_strip(strip.clone()).unwrap();
            stack.evaluate_frame(frame, sources, DagEvalBackend::Cpu)
        };
        let img = |id: &str, pixels: &[[f32; 4]]| {
            let mut m = BTreeMap::new();
            m.insert(
                id.to_string(),
                FloatImage {
                    width: pixels.len() as u32,
                    height: 1,
                    data: pixels.iter().flatten().copied().collect(),
                },
            );
            m
        };
        // Translate +1px moves the impulse right (single-strip canvas).
        let mut s = Strip::new("s", "S", StripKind::Image, 1, 0, 9);
        s.transform_x = 1.0;
        let src = img("s", &[[1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 0.0, 1.0]]);
        let out = run(s, &src, 5).unwrap();
        assert!((out.data[0] - 0.0).abs() < 1e-6 && (out.data[4] - 1.0).abs() < 1e-5, "translate: {:?}", out.data);
        // Crop shrinks single-strip output to the cropped window.
        let mut s = Strip::new("s", "S", StripKind::Image, 1, 0, 9);
        s.crop_left = 1;
        s.crop_right = 1;
        let src = img("s", &[[0.0, 0.0, 0.0, 1.0], [0.25, 0.0, 0.0, 1.0], [0.5, 0.0, 0.0, 1.0], [0.75, 0.0, 0.0, 1.0]]);
        let out = run(s, &src, 5).unwrap();
        assert_eq!((out.width, out.height), (2, 1));
        assert!((out.data[0] - 0.25).abs() < 1e-6 && (out.data[4] - 0.5).abs() < 1e-6, "crop: {:?}", out.data);
        // Crop that empties the image is a [CHECK] error.
        let mut s = Strip::new("s", "S", StripKind::Image, 1, 0, 9);
        s.crop_left = 10;
        assert!(run(s, &src, 5).unwrap_err().contains("crop"));
        // Mirror X swaps the two pixels.
        let mut s = Strip::new("s", "S", StripKind::Image, 1, 0, 9);
        s.mirror_x = true;
        let src = img("s", &[[1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]]);
        let out = run(s, &src, 5).unwrap();
        assert!((out.data[2] - 1.0).abs() < 1e-6 && (out.data[4] - 1.0).abs() < 1e-6, "mirror: {:?}", out.data);
        // Rotation 180 swaps the two pixels (bilinear at centers is exact).
        let mut s = Strip::new("s", "S", StripKind::Image, 1, 0, 9);
        s.transform_rotation_deg = 180.0;
        let out = run(s, &src, 5).unwrap();
        assert!((out.data[2] - 1.0).abs() < 1e-5 && (out.data[4] - 1.0).abs() < 1e-5, "rotate180: {:?}", out.data);

        // Fit/Fill against a 4x1 accumulator canvas (nearest, exact).
        let mut stack = StripStack::new();
        stack.add_strip(Strip::new("bg", "BG", StripKind::Image, 1, 0, 9)).unwrap();
        let mut fg_strip = Strip::new("fg", "FG", StripKind::Image, 2, 0, 9);
        fg_strip.strip_filter = StripFilterType::Nearest;
        fg_strip.transform_fit = StripTransformFit::Fit;
        stack.add_strip(fg_strip.clone()).unwrap();
        let mut sources = img("bg", &[[0.0; 4], [0.0; 4], [0.0; 4], [0.0, 0.0, 0.0, 1.0]]);
        sources.insert(
            "fg".to_string(),
            FloatImage { width: 2, height: 1, data: vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0] },
        );
        let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
        // Fit: 2px image centered on transparent-over-black canvas.
        assert!((out.data[4] - 1.0).abs() < 1e-5 && (out.data[10] - 1.0).abs() < 1e-5, "fit: {:?}", out.data);
        assert!((out.data[0]).abs() < 1e-5 && (out.data[12]).abs() < 1e-5, "fit edges: {:?}", out.data);
        // Fill: uniform 2x nearest upscale [R,R,B,B].
        let mut stack = StripStack::new();
        stack.add_strip(Strip::new("bg", "BG", StripKind::Image, 1, 0, 9)).unwrap();
        fg_strip.transform_fit = StripTransformFit::Fill;
        stack.add_strip(fg_strip).unwrap();
        let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
        assert!((out.data[0] - 1.0).abs() < 1e-5 && (out.data[4] - 1.0).abs() < 1e-5
            && (out.data[10] - 1.0).abs() < 1e-5 && (out.data[14] - 1.0).abs() < 1e-5,
            "fill: {:?}", out.data);

        // Cubic filter stays finite on a rotated strip.
        let mut s = Strip::new("s", "S", StripKind::Image, 1, 0, 9);
        s.transform_rotation_deg = 30.0;
        s.strip_filter = StripFilterType::Cubic;
        let src = img("s", &[[1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0]]);
        let out = run(s, &src, 5).unwrap();
        assert!(out.data.iter().all(|v| v.is_finite()), "cubic finite");

        // Fades ramp alpha: last fade-out frame = 1/5, first fade-in = 1/5.
        let mut s = Strip::new("s", "S", StripKind::Image, 1, 0, 9);
        s.fade_out_frames = 5;
        let src = img("s", &[[0.5, 0.5, 0.5, 1.0]]);
        let out = run(s.clone(), &src, 9).unwrap();
        assert!((out.data[3] - 0.2).abs() < 1e-5, "fade-out last alpha: {}", out.data[3]);
        let out = run(s, &src, 5).unwrap();
        assert!((out.data[3] - 1.0).abs() < 1e-5, "fade-out done alpha: {}", out.data[3]);
        let mut s = Strip::new("s", "S", StripKind::Image, 1, 0, 9);
        s.fade_in_frames = 5;
        let out = run(s, &src, 0).unwrap();
        assert!((out.data[3] - 0.2).abs() < 1e-5, "fade-in first alpha: {}", out.data[3]);
    }

    /// K-CMP13.1: retiming keys integrate segment speeds; freeze holds
    /// the source; ramps lerp speed analytically.
    #[test]
    fn retiming_keys_freeze_and_ramps() {
        let src_at = |stack: &StripStack, frame: i32| {
            stack
                .strips_at(frame)
                .into_iter()
                .find(|r| r.id == "s")
                .map(|r| r.source_frame)
        };
        // Piecewise segments: 0..50 at 2x, then 0.5x.
        let mut stack = StripStack::new();
        stack.add_strip(Strip::new("s", "S", StripKind::Image, 1, 0, 99)).unwrap();
        stack.add_retiming_key("s", 0, 2.0, 0).unwrap();
        stack.add_retiming_key("s", 50, 0.5, 0).unwrap();
        assert_eq!(src_at(&stack, 10), Some(20));
        assert_eq!(src_at(&stack, 50), Some(100));
        assert_eq!(src_at(&stack, 60), Some(105));
        assert_eq!(stack.get_strip("s").unwrap().effective_speed_at(60.0), 0.5);
        // Delete + reset restore segments/legacy mapping.
        stack.delete_retiming_key("s", 50).unwrap();
        assert_eq!(src_at(&stack, 60), Some(120));
        assert!(stack.delete_retiming_key("s", 50).unwrap_err().contains("no retiming key"));
        stack.reset_retiming("s").unwrap();
        assert_eq!(src_at(&stack, 60), Some(60), "legacy speed after reset");

        // Freeze frame holds source for one frame then resumes.
        let mut stack = StripStack::new();
        stack.add_strip(Strip::new("s", "S", StripKind::Image, 1, 0, 99)).unwrap();
        stack.freeze_frame("s", 20).unwrap();
        assert_eq!(src_at(&stack, 20), Some(20));
        assert_eq!(src_at(&stack, 21), Some(20), "frozen hold");
        assert_eq!(src_at(&stack, 22), Some(21));
        assert_eq!(stack.get_strip("s").unwrap().effective_speed_at(20.5), 0.0);

        // Segment speed with automatic resume key.
        let mut stack = StripStack::new();
        stack.add_strip(Strip::new("s", "S", StripKind::Image, 1, 0, 99)).unwrap();
        stack.set_segment_speed("s", 20, 40, 3.0).unwrap();
        assert_eq!(src_at(&stack, 20), Some(20));
        assert_eq!(src_at(&stack, 40), Some(80));
        assert_eq!(src_at(&stack, 50), Some(90));

        // Speed ramp: transition 10 into key(10, 2.0) from base speed 1.
        let mut stack = StripStack::new();
        stack.add_strip(Strip::new("s", "S", StripKind::Image, 1, 0, 99)).unwrap();
        stack.add_retiming_key("s", 10, 2.0, 10).unwrap();
        assert_eq!(src_at(&stack, 5), Some(6), "ramp integral 6.25 rounds to 6");
        assert_eq!(src_at(&stack, 10), Some(15), "ramp integral avg 1.5 x 10");
        assert_eq!(src_at(&stack, 15), Some(25));
        let s = stack.get_strip("s").unwrap();
        assert!((s.effective_speed_at(5.0) - 1.5).abs() < 1e-6, "ramp midpoint speed");

        // Validation: bad speed / out-of-range key rejected.
        assert!(stack.add_retiming_key("s", 30, -1.0, 0).unwrap_err().contains("speed factor"));
        assert!(stack.add_retiming_key("s", 500, 1.0, 0).unwrap_err().contains("outside"));
        let mut bad = Strip::new("bad", "Bad", StripKind::Image, 1, 0, 9);
        bad.retiming_keys.push(RetimingKey { frame: 50, speed_factor: 1.0, transition_frames: 0 });
        assert!(stack.add_strip(bad).unwrap_err().contains("retiming key"));
    }

    /// K-CMP13.2: pitch-corrected retiming keeps pitch where plain
    /// playback-rate retiming shifts it.
    #[test]
    fn pitch_correction_wiring() {
        let sr = 8000u32;
        let samples: Vec<f32> = (0..8000)
            .map(|i| 0.5 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / sr as f32).sin())
            .collect();
        let est = |v: &[f32]| -> f32 {
            let (a, b) = (v.len() / 4, v.len() * 3 / 4);
            let mut c = 0u32;
            for i in (a + 1)..b {
                if v[i - 1] <= 0.0 && v[i] > 0.0 {
                    c += 1;
                }
            }
            c as f32 * sr as f32 / (b - a) as f32
        };
        let mut stack = StripStack::new();
        stack.add_strip(Strip::new("vo", "VO", StripKind::Sound, 1, 0, 99)).unwrap();
        stack.add_retiming_key("vo", 0, 0.5, 0).unwrap();
        // Without correction: 0.5x playback-rate -> ~220 Hz.
        let plain = stack.get_strip("vo").unwrap().retime_audio_samples(&samples, sr).unwrap();
        assert!((plain.len() as f32 - 16000.0).abs() <= 32.0, "plain len {}", plain.len());
        assert!((est(&plain) - 220.0).abs() < 15.0, "plain pitch {}", est(&plain));
        // With correction: still ~440 Hz.
        stack.set_pitch_correction("vo", true).unwrap();
        let corrected = stack.get_strip("vo").unwrap().retime_audio_samples(&samples, sr).unwrap();
        assert!((corrected.len() as f32 - 16000.0).abs() <= 32.0, "corrected len {}", corrected.len());
        assert!((est(&corrected) - 440.0).abs() < 25.0, "corrected pitch {}", est(&corrected));
    }

    /// K-CMP14.1: proxy-enabled strips evaluate at proxy size alone,
    /// and restore to the accumulator canvas over a stack below.
    #[test]
    fn proxy_preview_evaluation() {
        use crate::compositor::{DagEvalBackend, FloatImage};
        use std::collections::BTreeMap;
        let src = FloatImage {
            width: 4,
            height: 1,
            data: vec![
                0.0, 0.0, 0.0, 1.0, 0.25, 0.0, 0.0, 1.0, 0.5, 0.0, 0.0, 1.0, 0.75, 0.0, 0.0, 1.0,
            ],
        };
        let mut sources = BTreeMap::new();
        sources.insert("s".to_string(), src.clone());
        // Proxy strip alone: output is the 50% proxy (2x1 pair means).
        let mut stack = StripStack::new();
        stack.proxy_scale = ProxyScale::P50;
        let mut s = Strip::new("s", "S", StripKind::Image, 1, 0, 9);
        s.use_proxy = true;
        stack.add_strip(s).unwrap();
        let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
        assert_eq!((out.width, out.height), (2, 1));
        assert!((out.data[0] - 0.125).abs() < 1e-6 && (out.data[4] - 0.625).abs() < 1e-6,
            "proxy pair means: {:?}", out.data);
        // Without use_proxy the full source evaluates.
        let mut stack = StripStack::new();
        stack.proxy_scale = ProxyScale::P50;
        stack.add_strip(Strip::new("s", "S", StripKind::Image, 1, 0, 9)).unwrap();
        let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
        assert_eq!(out.width, 4);
        // Over a 4x1 accumulator the proxy restores to canvas size.
        sources.insert(
            "bg".to_string(),
            FloatImage { width: 4, height: 1, data: vec![0.0, 0.0, 0.0, 1.0].repeat(4) },
        );
        let mut stack = StripStack::new();
        stack.proxy_scale = ProxyScale::P50;
        stack.add_strip(Strip::new("bg", "BG", StripKind::Image, 1, 0, 9)).unwrap();
        let mut s = Strip::new("s", "S", StripKind::Image, 2, 0, 9);
        s.use_proxy = true;
        stack.add_strip(s).unwrap();
        let out = stack.evaluate_frame(5, &sources, DagEvalBackend::Cpu).unwrap();
        assert_eq!((out.width, out.height), (4, 1), "restored to canvas");
        // Left edge samples the restored proxy's left region (~0.125).
        assert!(out.data[0] > 0.05 && out.data[0] < 0.3, "restored px0: {}", out.data[0]);
    }
}
