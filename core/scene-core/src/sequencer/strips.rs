
use serde::{Deserialize, Serialize};

use super::proxy::ProxyScale;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StripKind {
    Image,
    Meta,
    Scene,
    Movie,
    Sound,
    MovieClip,
    Mask,
    Transition,
    Compositor,
    SoundHd,
    ImageSequence,
    Text,
    Color,
    AdjustmentLayer,
    MultiCamSelector,
    Cross,
    GammaCross,
    Wipe,
    AlphaOver,
    AlphaUnder,
    Add,
    Subtract,
    Multiply,
    GaussianBlur,
    Glow,
    SpeedControl,
    ColorMix,
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StripTransformFit {
    #[default]
    Fill,
    Fit,
    Stretch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StripFilterType {
    #[default]
    Bilinear,
    Nearest,
    Cubic,
    Subsampled,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CurveChannel {
    #[default]
    Master,
    Red,
    Green,
    Blue,
}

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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StripModifier {
    Compositor { dag: crate::compositor::CompositorDag },
    BrightnessContrast {
        #[serde(default)]
        brightness: f32,
        #[serde(default = "default_seq_one")]
        contrast: f32,
    },
    ColorBalance {
        #[serde(default)]
        lift: [f32; 3],
        #[serde(default = "default_seq_ones3")]
        gamma: [f32; 3],
        #[serde(default = "default_seq_ones3")]
        gain: [f32; 3],
    },
    Curves {
        #[serde(default)]
        points: Vec<[f32; 2]>,
        #[serde(default)]
        channel: CurveChannel,
    },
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
    Mask {
        datablock: crate::compositor::MaskDatablock,
        #[serde(default)]
        invert: bool,
    },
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
    WhiteBalance {
        #[serde(default = "default_seq_kelvin")]
        temperature: f32,
        #[serde(default)]
        tint: f32,
    },
    SoundEqualizer { bands: Vec<EqBand> },
    SoundEqualizerCurve { points: Vec<[f32; 2]> },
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
    SoundEcho {
        #[serde(default)]
        delay_ms: f32,
        #[serde(default)]
        feedback: f32,
        #[serde(default = "default_seq_one")]
        mix: f32,
    },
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
    #[serde(default = "default_speed")]
    pub speed: f32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Strip>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compositor_dag: Option<crate::compositor::CompositorDag>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strip_modifiers: Vec<StripModifier>,
    #[serde(default)]
    pub color: [f32; 3],
    #[serde(default = "default_strip_alpha")]
    pub alpha: f32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default)]
    pub font_size: f32,
    #[serde(default)]
    pub camera_index: u32,
    #[serde(default)]
    pub wipe_angle_deg: f32,
    #[serde(default)]
    pub wipe_blur: f32,
    #[serde(default)]
    pub effect_radius: u32,
    #[serde(default)]
    pub source_offset: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linked_id: Option<String>,
    #[serde(default)]
    pub locked: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub color_tag: String,
    #[serde(default)]
    pub meta_collapsed: bool,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retiming_keys: Vec<RetimingKey>,
    #[serde(default)]
    pub pitch_correction: bool,
    #[serde(default)]
    pub use_proxy: bool,
    #[serde(default = "default_seq_one")]
    pub volume: f32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub volume_keys: Vec<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pan_keys: Vec<[f32; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pitch_keys: Vec<[f32; 2]>,
    #[serde(default)]
    pub sound_3d: bool,
    #[serde(default)]
    pub sound_position: [f32; 3],
}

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

    fn source_frame_at(&self, axis_frame: f32) -> i32 {
        if self.retiming_keys.is_empty() {
            self.start_frame
                + self.source_offset
                + ((axis_frame - self.start_frame as f32) * self.speed).round() as i32
        } else {
            self.retiming_source_at(axis_frame).round() as i32
        }
    }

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

    pub fn mapped_source_frame(&self, axis_frame: f32) -> i32 {
        self.source_frame_at(axis_frame)
    }

    pub fn volume_at(&self, frame: f32) -> f32 {
        eval_key_fcurve(&self.volume_keys, frame, self.volume).max(0.0)
    }

    pub fn pan_at(&self, frame: f32) -> f32 {
        eval_key_fcurve(&self.pan_keys, frame, 0.0).clamp(-1.0, 1.0)
    }

    pub fn pitch_semitones_at(&self, frame: f32) -> f32 {
        eval_key_fcurve(&self.pitch_keys, frame, 0.0)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedStrip {
    pub id: String,
    pub kind: StripKind,
    pub channel: i32,
    pub source_frame: i32,
    pub opacity: f32,
    pub blend: StripBlend,
    pub start_frame: i32,
    pub end_frame: i32,
    pub compositor_dag: Option<crate::compositor::CompositorDag>,
    pub strip_modifiers: Vec<StripModifier>,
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
    #[serde(default)]
    pub use_proxy: bool,
}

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

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StripStack {
    pub strips: Vec<Strip>,
    pub channels: Vec<VseChannel>,
    pub proxy_scale: ProxyScale,
}

#[path = "strip_stack.rs"]
mod strip_stack;

#[cfg(test)]
#[path = "strips_tests.rs"]
mod tests;
