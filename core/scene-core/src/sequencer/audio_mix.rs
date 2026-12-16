//! Audio timeline mixdown, AV-sync decisions, waveform peaks and
//! spatial gain/pan (`scene_core::sequencer::audio_mix`, K-CMP16.1).
//!
//! Mixdown renders a `StripStack` frame range to interleaved stereo
//! samples. Placement reuses the VSE resolution (`strips_at`, so
//! meta retiming, mute and channel mute apply): for each timeline
//! frame, each active leaf sound strip contributes the source
//! samples its resolved `source_frame` maps to, scaled by the
//! strip volume/pan fcurves and optional 3D spatialization.
//! Pitch-corrected strips instead time-stretch their whole buffer
//! once (WSOLA, mean retiming speed) and are laid out sequentially
//! at their timeline start (top-level placement in v1).
//!
//! Preparation order per strip: source → pitch-correction stretch
//! (if flagged) → pitch-fcurve average shift → sound-modifier chain.

use super::sound::{apply_pitch, apply_sound_modifiers};
use super::strips::{Strip, StripKind, StripStack};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// AV-sync playback mode (K-CMP16.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AvSyncMode {
    /// Keep A/V aligned within tolerance: hold or drop video frames.
    #[default]
    SyncToAudio,
    /// Never hold: drop late video frames, present early ones.
    FrameDropping,
    /// Ignore clocks: present every video frame.
    PlayEveryFrame,
}

/// What the player should do with the next video frame (K-CMP16.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncDecision {
    Present,
    DropVideoFrame,
    HoldVideoFrame,
}

/// Decides video presentation from audio/video clock drift
/// (K-CMP16.1). `drift = video_time - audio_time` (positive = video
/// ahead/late). SyncToAudio holds for sub-frame drift beyond the
/// tolerance (either sign) and drops whole frames once a full frame
/// is late; FrameDropping never holds; PlayEveryFrame ignores drift.
pub fn sync_decision(
    mode: AvSyncMode,
    audio_time_s: f32,
    video_time_s: f32,
    tolerance_s: f32,
    video_frame_duration_s: f32,
) -> Result<SyncDecision, String> {
    for (name, v) in [
        ("audio_time_s", audio_time_s),
        ("video_time_s", video_time_s),
        ("tolerance_s", tolerance_s),
        ("video_frame_duration_s", video_frame_duration_s),
    ] {
        if !v.is_finite() {
            return Err(format!("[CHECK] sync {name} must be finite (got {v})"));
        }
    }
    if tolerance_s < 0.0 {
        return Err(format!(
            "[CHECK] sync tolerance must be >= 0 (got {tolerance_s})"
        ));
    }
    if video_frame_duration_s <= 0.0 {
        return Err(format!(
            "[CHECK] sync frame duration must be > 0 (got {video_frame_duration_s})"
        ));
    }
    let drift = video_time_s - audio_time_s;
    Ok(match mode {
        AvSyncMode::PlayEveryFrame => SyncDecision::Present,
        AvSyncMode::FrameDropping => {
            if drift >= video_frame_duration_s {
                SyncDecision::DropVideoFrame
            } else {
                SyncDecision::Present
            }
        }
        AvSyncMode::SyncToAudio => {
            if drift > tolerance_s {
                if drift >= video_frame_duration_s {
                    SyncDecision::DropVideoFrame
                } else {
                    SyncDecision::HoldVideoFrame
                }
            } else if drift < -tolerance_s {
                SyncDecision::HoldVideoFrame
            } else {
                SyncDecision::Present
            }
        }
    })
}

/// Min/max peak pairs per bucket for waveform display (K-CMP16.1).
/// `buckets` must be > 0; empty input yields zero peaks.
pub fn waveform_peaks(samples: &[f32], buckets: usize) -> Result<Vec<(f32, f32)>, String> {
    if buckets == 0 {
        return Err("[CHECK] waveform buckets must be > 0".into());
    }
    if samples.is_empty() {
        return Ok(vec![(0.0, 0.0); buckets]);
    }
    let mut out = Vec::with_capacity(buckets);
    for b in 0..buckets {
        let start = b * samples.len() / buckets;
        let end = (((b + 1) * samples.len()) / buckets).max(start + 1).min(samples.len());
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        for &s in &samples[start..end] {
            lo = lo.min(s);
            hi = hi.max(s);
        }
        out.push((lo, hi));
    }
    Ok(out)
}

/// Distance attenuation models matching Blender / Audaspace `AUD_DistanceModel`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DistanceModel {
    None,
    Inverse,
    #[default]
    InverseClamped,
    Linear,
    LinearClamped,
    Exponent,
    ExponentClamped,
}

/// 3D spatial audio parameters matching Blender Speaker / Audaspace `SoftwareDevice`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpatialAudioParams {
    pub distance_model: DistanceModel,
    pub reference_distance: f32,
    pub max_distance: f32,
    pub attenuation: f32,
    pub volume_min: f32,
    pub volume_max: f32,
    pub cone_angle_inner_rad: f32,
    pub cone_angle_outer_rad: f32,
    pub cone_volume_outer: f32,
    pub source_forward: Option<[f32; 3]>,
}

impl Default for SpatialAudioParams {
    fn default() -> Self {
        Self {
            distance_model: DistanceModel::InverseClamped,
            reference_distance: 1.0,
            max_distance: f32::MAX,
            attenuation: 1.0,
            volume_min: 0.0,
            volume_max: 1.0,
            cone_angle_inner_rad: std::f32::consts::TAU,
            cone_angle_outer_rad: std::f32::consts::TAU,
            cone_volume_outer: 1.0,
            source_forward: None,
        }
    }
}

/// Distance attenuation, directional cone attenuation, and Audaspace
/// azimuth stereo pan (`ChannelMapperReader` + `SoftwareDevice`) for a 3D source.
pub fn spatial_gain_pan_ex(
    listener: [f32; 3],
    source: [f32; 3],
    listener_forward: [f32; 3],
    listener_up: [f32; 3],
    params: &SpatialAudioParams,
) -> (f32, f32) {
    let to = Vec3::from_array(source) - Vec3::from_array(listener);
    let dist = to.length();
    let ref_d = params.reference_distance.max(0.0);
    let max_d = params.max_distance.max(ref_d);
    let att = params.attenuation.max(0.0);

    let mut gain = match params.distance_model {
        DistanceModel::None => 1.0,
        DistanceModel::Inverse => {
            if ref_d > 0.0 && dist > 1e-6 {
                let d = dist.max(ref_d);
                let denom = ref_d + att * (d - ref_d);
                if denom > 1e-6 { ref_d / denom } else { 1.0 }
            } else {
                1.0
            }
        }
        DistanceModel::InverseClamped => {
            if ref_d > 0.0 && dist > 1e-6 {
                let d = dist.clamp(ref_d, max_d);
                let denom = ref_d + att * (d - ref_d);
                if denom > 1e-6 { (ref_d / denom).min(1.0) } else { 1.0 }
            } else {
                1.0
            }
        }
        DistanceModel::Linear => {
            let span = max_d - ref_d;
            if span > 1e-6 && dist > ref_d {
                (1.0 - att * (dist - ref_d) / span).max(0.0)
            } else {
                1.0
            }
        }
        DistanceModel::LinearClamped => {
            let span = max_d - ref_d;
            if span > 1e-6 {
                let d = dist.clamp(ref_d, max_d);
                (1.0 - att * (d - ref_d) / span).clamp(0.0, 1.0)
            } else {
                1.0
            }
        }
        DistanceModel::Exponent => {
            if ref_d > 0.0 && dist > 1e-6 {
                (dist / ref_d).powf(-att)
            } else {
                1.0
            }
        }
        DistanceModel::ExponentClamped => {
            if ref_d > 0.0 && dist > 1e-6 {
                let d = dist.clamp(ref_d, max_d);
                (d / ref_d).powf(-att).min(1.0)
            } else {
                1.0
            }
        }
    };

    if let Some(sf_arr) = params.source_forward {
        if dist > 1e-6 {
            let sf = Vec3::from_array(sf_arr).normalize_or_zero();
            if sf.length_squared() > 1e-6 {
                let to_listener = (-to) / dist;
                let angle = sf.dot(to_listener).clamp(-1.0, 1.0).acos();
                let inner_half = (params.cone_angle_inner_rad * 0.5).max(0.0);
                let outer_half = (params.cone_angle_outer_rad * 0.5).max(inner_half);
                if angle >= outer_half {
                    gain *= params.cone_volume_outer;
                } else if angle > inner_half && (outer_half - inner_half) > 1e-6 {
                    let t = (angle - inner_half) / (outer_half - inner_half);
                    gain *= 1.0 + (params.cone_volume_outer - 1.0) * t;
                }
            }
        }
    }

    let v_min = params.volume_min.max(0.0);
    let v_max = params.volume_max.max(v_min);
    gain = gain.clamp(v_min, v_max);

    let fwd = Vec3::from_array(listener_forward).normalize_or_zero();
    let up = Vec3::from_array(listener_up).normalize_or_zero();
    let right = fwd.cross(up).normalize_or_zero();
    let pan = if dist > 1e-6 && right.length_squared() > 1e-6 && fwd.length_squared() > 1e-6 {
        let dir = to / dist;
        let r_proj = dir.dot(right);
        let f_proj = dir.dot(fwd);
        if r_proj.hypot(f_proj) > 1e-6 {
            (r_proj.atan2(f_proj.abs()) / std::f32::consts::FRAC_PI_2).clamp(-1.0, 1.0)
        } else {
            0.0
        }
    } else {
        0.0
    };
    (gain, pan)
}

/// Distance gain + stereo pan for a 3D-positioned source (K-CMP16.1),
/// delegating to [`spatial_gain_pan_ex`] with Blender Audaspace azimuth
/// (`atan2` angle in `[-1, 1]`) and `InverseClamped` attenuation.
pub fn spatial_gain_pan(
    listener: [f32; 3],
    source: [f32; 3],
    listener_forward: [f32; 3],
    reference_distance: f32,
) -> (f32, f32) {
    let params = SpatialAudioParams {
        distance_model: if reference_distance > 0.0 {
            DistanceModel::InverseClamped
        } else {
            DistanceModel::None
        },
        reference_distance: reference_distance.max(0.0),
        ..Default::default()
    };
    spatial_gain_pan_ex(listener, source, listener_forward, [0.0, 1.0, 0.0], &params)
}

/// Default speed of sound in air (m/s), matching Blender `Scene::audio.speed_of_sound`.
pub const DEFAULT_SPEED_OF_SOUND: f32 = 343.3;
/// Maximum pitch clamp in Blender `extern/audaspace/src/devices/SoftwareDevice.cpp` (`PITCH_MAX`).
pub const DOPPLER_PITCH_MAX: f32 = 10.0;

/// Computes Blender/Audaspace Doppler pitch multiplier (`SoftwareDevice.cpp` lines 129–150):
/// `(c - factor * v_listener_toward_source) / (c - factor * v_source_toward_listener) * user_pitch`,
/// clamped to `[0, DOPPLER_PITCH_MAX]`.
pub fn doppler_pitch_factor(
    listener_pos: [f32; 3],
    listener_vel: [f32; 3],
    source_pos: [f32; 3],
    source_vel: [f32; 3],
    doppler_factor: f32,
    speed_of_sound: f32,
    user_pitch: f32,
) -> f32 {
    let base = user_pitch.max(0.0);
    if !doppler_factor.is_finite()
        || doppler_factor <= 0.0
        || !speed_of_sound.is_finite()
        || speed_of_sound <= 0.0
    {
        return base;
    }
    // SL vector points from source toward listener (`m_device->m_location - m_location` in Audaspace).
    let sl = Vec3::from_array(listener_pos) - Vec3::from_array(source_pos);
    let dist = sl.length();
    if dist <= 1e-6 || !dist.is_finite() {
        return base;
    }
    let inv_d = 1.0 / dist;
    let vls = sl.dot(Vec3::from_array(listener_vel)) * inv_d;
    let vss = sl.dot(Vec3::from_array(source_vel)) * inv_d;
    let max_v = speed_of_sound / doppler_factor;
    if vss >= max_v {
        DOPPLER_PITCH_MAX
    } else {
        let vls_clamped = vls.min(max_v);
        let pitch = (speed_of_sound - doppler_factor * vls_clamped)
            / (speed_of_sound - doppler_factor * vss)
            * base;
        if pitch.is_finite() {
            pitch.clamp(0.0, DOPPLER_PITCH_MAX)
        } else {
            base
        }
    }
}

fn lerp_vec3_keys(keys: &[(f32, [f32; 3])], t: f32, fallback: [f32; 3]) -> [f32; 3] {
    if keys.is_empty() {
        return fallback;
    }
    if keys.len() == 1 || t <= keys[0].0 {
        return keys[0].1;
    }
    let last = keys.len() - 1;
    if t >= keys[last].0 {
        return keys[last].1;
    }
    let idx = keys.partition_point(|(kt, _)| *kt <= t);
    let i0 = idx.saturating_sub(1);
    let i1 = (i0 + 1).min(last);
    let (t0, p0) = keys[i0];
    let (t1, p1) = keys[i1];
    let span = t1 - t0;
    if span <= 1e-6 {
        return p1;
    }
    let alpha = ((t - t0) / span).clamp(0.0, 1.0);
    [
        p0[0] + (p1[0] - p0[0]) * alpha,
        p0[1] + (p1[1] - p0[1]) * alpha,
        p0[2] + (p1[2] - p0[2]) * alpha,
    ]
}

/// Scene-level 3D NLA sound emitter matching Blender's `Speaker` datablock + NLA sound strip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneSpeaker {
    pub id: String,
    pub source_id: String,
    #[serde(default)]
    pub attach_entity: Option<String>,
    #[serde(default)]
    pub start_time_s: f32,
    #[serde(default = "default_speaker_end_s")]
    pub end_time_s: f32,
    #[serde(default)]
    pub position_keys: Vec<(f32, [f32; 3])>,
    #[serde(default)]
    pub forward_keys: Vec<(f32, [f32; 3])>,
    #[serde(default = "default_speaker_one")]
    pub volume: f32,
    #[serde(default = "default_speaker_one")]
    pub pitch: f32,
    #[serde(default)]
    pub spatial: SpatialAudioParams,
    #[serde(default = "default_speaker_one")]
    pub doppler_factor: f32,
    #[serde(default = "default_speed_of_sound")]
    pub speed_of_sound: f32,
    #[serde(default)]
    pub muted: bool,
}

fn default_speaker_end_s() -> f32 {
    3600.0
}

fn default_speaker_one() -> f32 {
    1.0
}

fn default_speed_of_sound() -> f32 {
    DEFAULT_SPEED_OF_SOUND
}

impl SceneSpeaker {
    pub fn new(id: impl Into<String>, source_id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            source_id: source_id.into(),
            attach_entity: None,
            start_time_s: 0.0,
            end_time_s: 3600.0,
            position_keys: Vec::new(),
            forward_keys: Vec::new(),
            volume: 1.0,
            pitch: 1.0,
            spatial: SpatialAudioParams::default(),
            doppler_factor: 1.0,
            speed_of_sound: DEFAULT_SPEED_OF_SOUND,
            muted: false,
        }
    }

    pub fn is_active_at(&self, t: f32) -> bool {
        !self.muted && t >= self.start_time_s && t <= self.end_time_s
    }

    pub fn position_at(&self, t: f32) -> [f32; 3] {
        lerp_vec3_keys(&self.position_keys, t, [0.0, 0.0, 0.0])
    }

    pub fn velocity_at(&self, t: f32, dt: f32) -> [f32; 3] {
        let h = dt.max(1e-4);
        let p0 = self.position_at(t);
        let p1 = self.position_at(t + h);
        [(p1[0] - p0[0]) / h, (p1[1] - p0[1]) / h, (p1[2] - p0[2]) / h]
    }

    pub fn forward_at(&self, t: f32) -> Option<[f32; 3]> {
        if self.forward_keys.is_empty() {
            self.spatial.source_forward
        } else {
            Some(lerp_vec3_keys(&self.forward_keys, t, [0.0, 1.0, 0.0]))
        }
    }
}

/// Camera/listener kinematic sample at one timeline frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ListenerFrame {
    pub position: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
    pub velocity: [f32; 3],
}

impl Default for ListenerFrame {
    fn default() -> Self {
        Self {
            position: [0.0, 0.0, 0.0],
            forward: [0.0, 0.0, -1.0],
            up: [0.0, 1.0, 0.0],
            velocity: [0.0, 0.0, 0.0],
        }
    }
}

/// Per-frame evaluated snapshot of a [`SceneSpeaker`] inside `EvaluatedSceneFrame`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvaluatedSceneSpeaker {
    pub id: String,
    pub active: bool,
    pub world_position: [f32; 3],
    pub velocity: [f32; 3],
    pub forward: Option<[f32; 3]>,
    pub volume: f32,
    pub pitch: f32,
}

/// Mixes scene-level NLA [`SceneSpeaker`] emitters with animated 3D positions,
/// per-frame [`ListenerFrame`] kinematics, spatial attenuation/cone/azimuth, and
/// real-time Doppler pitch shift matching Blender `SoftwareDevice`.
pub fn mixdown_scene_speakers_stereo(
    speakers: &[SceneSpeaker],
    sources: &BTreeMap<String, Vec<f32>>,
    listener_frames: &[ListenerFrame],
    sample_rate: u32,
    fps: f32,
    frame_start: i32,
    frame_end: i32,
) -> Result<Vec<[f32; 2]>, String> {
    if sample_rate == 0 {
        return Err("[CHECK] speaker mixdown sample_rate must be > 0".into());
    }
    if !fps.is_finite() || fps <= 0.0 {
        return Err(format!("[CHECK] speaker mixdown fps must be > 0 (got {fps})"));
    }
    if frame_end < frame_start {
        return Err("[CHECK] speaker mixdown frame range inverted".into());
    }
    let spf_f64 = sample_rate as f64 / fps as f64;
    let n_frames = (i64::from(frame_end) - i64::from(frame_start) + 1) as f64;
    let total = (n_frames * spf_f64).round() as usize;
    let mut out = vec![[0.0f32; 2]; total];
    let dt = 1.0 / fps;
    let get_listener = |frame_rel: usize| -> ListenerFrame {
        if listener_frames.is_empty() {
            ListenerFrame::default()
        } else {
            listener_frames[frame_rel.min(listener_frames.len() - 1)]
        }
    };

    for spk in speakers {
        if spk.muted {
            continue;
        }
        let Some(src) = sources.get(&spk.source_id) else {
            continue;
        };
        if src.is_empty() {
            continue;
        }
        // Accumulate continuous source playhead honoring Doppler rate per frame.
        let mut playhead = if (frame_start as f32 / fps) > spk.start_time_s {
            ((frame_start as f32 / fps) - spk.start_time_s) as f64 * sample_rate as f64
        } else {
            0.0
        };
        let max_idx = src.len() - 1;
        for frame in frame_start..=frame_end {
            let f_rel = (frame - frame_start) as usize;
            let chunk_start = ((f_rel as f64) * spf_f64).round() as usize;
            let chunk_end = ((((f_rel + 1) as f64) * spf_f64).round() as usize).min(total);
            let chunk_len = chunk_end.saturating_sub(chunk_start);
            if chunk_len == 0 {
                continue;
            }
            let t0 = frame as f32 / fps;
            let t1 = (frame + 1) as f32 / fps;
            if !spk.is_active_at(t0) && !spk.is_active_at(t1) {
                continue;
            }
            let l0 = get_listener(f_rel);
            let l1 = get_listener(f_rel + 1);
            let s_pos0 = spk.position_at(t0);
            let s_pos1 = spk.position_at(t1);
            let s_vel0 = spk.velocity_at(t0, dt);
            let s_vel1 = spk.velocity_at(t1, dt);
            let mut sp0 = spk.spatial;
            sp0.source_forward = spk.forward_at(t0);
            let mut sp1 = spk.spatial;
            sp1.source_forward = spk.forward_at(t1);

            let (g0, p0) = spatial_gain_pan_ex(l0.position, s_pos0, l0.forward, l0.up, &sp0);
            let (g1, p1) = spatial_gain_pan_ex(l1.position, s_pos1, l1.forward, l1.up, &sp1);
            let v0 = g0 * spk.volume.max(0.0);
            let v1 = g1 * spk.volume.max(0.0);
            let r0 = doppler_pitch_factor(
                l0.position,
                l0.velocity,
                s_pos0,
                s_vel0,
                spk.doppler_factor,
                spk.speed_of_sound,
                spk.pitch,
            ) as f64;
            let r1 = doppler_pitch_factor(
                l1.position,
                l1.velocity,
                s_pos1,
                s_vel1,
                spk.doppler_factor,
                spk.speed_of_sound,
                spk.pitch,
            ) as f64;
            let inv_chunk = 1.0 / chunk_len as f64;

            for (k, oi) in (chunk_start..chunk_end).enumerate() {
                let frac_f = k as f64 * inv_chunk;
                let rate = r0 + (r1 - r0) * frac_f;
                let t_samp = t0 as f64 + (k as f64 / sample_rate as f64);
                if t_samp >= spk.start_time_s as f64 && t_samp <= spk.end_time_s as f64 {
                    if playhead >= 0.0 && playhead < src.len() as f64 {
                        let x0 = playhead.floor() as usize;
                        let x1 = (x0 + 1).min(max_idx);
                        let frac_s = (playhead - x0 as f64) as f32;
                        let s = src[x0] * (1.0 - frac_s) + src[x1] * frac_s;
                        let f32_t = frac_f as f32;
                        let vol = v0 + (v1 - v0) * f32_t;
                        let pan = p0 + (p1 - p0) * f32_t;
                        let ang = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
                        out[oi][0] += s * vol * ang.cos();
                        out[oi][1] += s * vol * ang.sin();
                    }
                    playhead += rate;
                }
            }
        }
    }
    Ok(out)
}

/// Unique playback handle ID managed by [`SoftwareAudioDevice`].
pub type AudioHandleId = u64;

/// Initial playback configuration for [`SoftwareAudioDevice::play`].
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackConfig {
    pub volume: f32,
    pub pan: f32,
    pub pitch: f32,
    pub looping: bool,
    pub is_3d: bool,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub forward: Option<[f32; 3]>,
    pub spatial: SpatialAudioParams,
}

impl Default for PlaybackConfig {
    fn default() -> Self {
        Self {
            volume: 1.0,
            pan: 0.0,
            pitch: 1.0,
            looping: false,
            is_3d: false,
            position: [0.0, 0.0, 0.0],
            velocity: [0.0, 0.0, 0.0],
            forward: None,
            spatial: SpatialAudioParams::default(),
        }
    }
}

struct StreamingHandle {
    id: AudioHandleId,
    samples: Vec<f32>,
    playhead: f64,
    paused: bool,
    looping: bool,
    user_volume: f32,
    user_pan: f32,
    user_pitch: f32,
    is_3d: bool,
    position: [f32; 3],
    velocity: [f32; 3],
    forward: Option<[f32; 3]>,
    spatial: SpatialAudioParams,
    old_vol: f32,
    old_pan: f32,
    first_block: bool,
}

/// Real-time streaming stereo mixer mirroring `audaspace::SoftwareDevice`:
/// lock-free block callback (`mix_into_slice`), play/pause/resume/stop/seek,
/// per-block linear volume/pan ramping (`m_old_volume -> m_volume`), 3D spatial
/// attenuation/cone/azimuth, and Doppler pitch shifting.
pub struct SoftwareAudioDevice {
    sample_rate: u32,
    master_volume: f32,
    listener_pos: [f32; 3],
    listener_forward: [f32; 3],
    listener_up: [f32; 3],
    listener_vel: [f32; 3],
    doppler_factor: f32,
    speed_of_sound: f32,
    next_id: AudioHandleId,
    handles: Vec<StreamingHandle>,
}

impl SoftwareAudioDevice {
    pub fn new(sample_rate: u32) -> Result<Self, String> {
        if sample_rate == 0 {
            return Err("[CHECK] SoftwareAudioDevice sample_rate must be > 0".into());
        }
        Ok(Self {
            sample_rate,
            master_volume: 1.0,
            listener_pos: [0.0, 0.0, 0.0],
            listener_forward: [0.0, 0.0, -1.0],
            listener_up: [0.0, 1.0, 0.0],
            listener_vel: [0.0, 0.0, 0.0],
            doppler_factor: 1.0,
            speed_of_sound: DEFAULT_SPEED_OF_SOUND,
            next_id: 1,
            handles: Vec::new(),
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn set_listener(
        &mut self,
        pos: [f32; 3],
        forward: [f32; 3],
        up: [f32; 3],
        velocity: [f32; 3],
    ) {
        self.listener_pos = pos;
        self.listener_forward = forward;
        self.listener_up = up;
        self.listener_vel = velocity;
    }

    pub fn set_doppler(&mut self, factor: f32, speed_of_sound: f32) {
        self.doppler_factor = factor.max(0.0);
        if speed_of_sound.is_finite() && speed_of_sound > 0.0 {
            self.speed_of_sound = speed_of_sound;
        }
    }

    pub fn set_master_volume(&mut self, volume: f32) {
        if volume.is_finite() {
            self.master_volume = volume.max(0.0);
        }
    }

    pub fn play(&mut self, samples: Vec<f32>, cfg: PlaybackConfig) -> AudioHandleId {
        let id = self.next_id;
        self.next_id += 1;
        let mut spatial = cfg.spatial;
        if cfg.forward.is_some() {
            spatial.source_forward = cfg.forward;
        }
        self.handles.push(StreamingHandle {
            id,
            samples,
            playhead: 0.0,
            paused: false,
            looping: cfg.looping,
            user_volume: cfg.volume.max(0.0),
            user_pan: cfg.pan.clamp(-1.0, 1.0),
            user_pitch: cfg.pitch.max(0.0),
            is_3d: cfg.is_3d,
            position: cfg.position,
            velocity: cfg.velocity,
            forward: cfg.forward,
            spatial,
            old_vol: 0.0,
            old_pan: 0.0,
            first_block: true,
        });
        id
    }

    pub fn pause(&mut self, id: AudioHandleId) -> bool {
        if let Some(h) = self.handles.iter_mut().find(|h| h.id == id) {
            h.paused = true;
            true
        } else {
            false
        }
    }

    pub fn resume(&mut self, id: AudioHandleId) -> bool {
        if let Some(h) = self.handles.iter_mut().find(|h| h.id == id) {
            h.paused = false;
            true
        } else {
            false
        }
    }

    pub fn stop(&mut self, id: AudioHandleId) -> bool {
        let before = self.handles.len();
        self.handles.retain(|h| h.id != id);
        self.handles.len() != before
    }

    pub fn seek(&mut self, id: AudioHandleId, sample_pos: f64) -> bool {
        if let Some(h) = self.handles.iter_mut().find(|h| h.id == id) {
            let max_pos = h.samples.len().saturating_sub(1) as f64;
            h.playhead = if sample_pos.is_finite() {
                sample_pos.clamp(0.0, max_pos)
            } else {
                0.0
            };
            true
        } else {
            false
        }
    }

    pub fn set_handle_volume(&mut self, id: AudioHandleId, volume: f32) -> bool {
        if let Some(h) = self.handles.iter_mut().find(|h| h.id == id) {
            if volume.is_finite() {
                h.user_volume = volume.max(0.0);
            }
            true
        } else {
            false
        }
    }

    pub fn set_handle_pan(&mut self, id: AudioHandleId, pan: f32) -> bool {
        if let Some(h) = self.handles.iter_mut().find(|h| h.id == id) {
            if pan.is_finite() {
                h.user_pan = pan.clamp(-1.0, 1.0);
            }
            true
        } else {
            false
        }
    }

    pub fn set_handle_pitch(&mut self, id: AudioHandleId, pitch: f32) -> bool {
        if let Some(h) = self.handles.iter_mut().find(|h| h.id == id) {
            if pitch.is_finite() {
                h.user_pitch = pitch.max(0.0);
            }
            true
        } else {
            false
        }
    }

    pub fn set_handle_3d(
        &mut self,
        id: AudioHandleId,
        pos: [f32; 3],
        vel: [f32; 3],
        forward: Option<[f32; 3]>,
        mut spatial: SpatialAudioParams,
    ) -> bool {
        if let Some(h) = self.handles.iter_mut().find(|h| h.id == id) {
            h.is_3d = true;
            h.position = pos;
            h.velocity = vel;
            h.forward = forward;
            if forward.is_some() {
                spatial.source_forward = forward;
            }
            h.spatial = spatial;
            true
        } else {
            false
        }
    }

    pub fn active_handle_count(&self) -> usize {
        self.handles.len()
    }

    /// Mixes one block of interleaved stereo samples (`[L0, R0, L1, R1, ...]`)
    /// directly into the caller-provided audio buffer (zero heap allocations).
    pub fn mix_into_slice(&mut self, out_interleaved_stereo: &mut [f32]) {
        out_interleaved_stereo.fill(0.0);
        let frames = out_interleaved_stereo.len() / 2;
        if frames == 0 {
            return;
        }
        let inv_frames = 1.0 / frames as f32;
        let master = self.master_volume.max(0.0);

        for h in &mut self.handles {
            if h.paused || h.samples.is_empty() {
                continue;
            }
            let (gain_3d, pan_3d, rate) = if h.is_3d {
                let mut sp = h.spatial;
                if h.forward.is_some() {
                    sp.source_forward = h.forward;
                }
                let (g, p) = spatial_gain_pan_ex(
                    self.listener_pos,
                    h.position,
                    self.listener_forward,
                    self.listener_up,
                    &sp,
                );
                let r = doppler_pitch_factor(
                    self.listener_pos,
                    self.listener_vel,
                    h.position,
                    h.velocity,
                    self.doppler_factor,
                    self.speed_of_sound,
                    h.user_pitch,
                ) as f64;
                (g, p, r)
            } else {
                (1.0, h.user_pan, h.user_pitch as f64)
            };

            let target_vol = h.user_volume.max(0.0) * gain_3d * master;
            let target_pan = pan_3d.clamp(-1.0, 1.0);
            if h.first_block {
                h.old_vol = target_vol;
                h.old_pan = target_pan;
                h.first_block = false;
            }
            let v0 = h.old_vol;
            let p0 = h.old_pan;
            let len_f = h.samples.len() as f64;
            let max_idx = h.samples.len() - 1;

            for i in 0..frames {
                if h.playhead >= len_f {
                    if h.looping {
                        h.playhead %= len_f;
                    } else {
                        break;
                    }
                }
                if h.playhead < 0.0 {
                    h.playhead = 0.0;
                }
                let x0 = h.playhead.floor() as usize;
                let x1 = (x0 + 1).min(max_idx);
                let frac_s = (h.playhead - x0 as f64) as f32;
                let s = h.samples[x0] * (1.0 - frac_s) + h.samples[x1] * frac_s;
                let t = i as f32 * inv_frames;
                let vol = v0 + (target_vol - v0) * t;
                let pan = p0 + (target_pan - p0) * t;
                let ang = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
                out_interleaved_stereo[i * 2] += s * vol * ang.cos();
                out_interleaved_stereo[i * 2 + 1] += s * vol * ang.sin();
                h.playhead += rate;
            }
            h.old_vol = target_vol;
            h.old_pan = target_pan;
        }

        self.handles
            .retain(|h| !h.samples.is_empty() && (h.looping || h.playhead < h.samples.len() as f64));
    }

    pub fn mix_block_interleaved(&mut self, frames: usize) -> Vec<f32> {
        let mut buf = vec![0.0f32; frames * 2];
        self.mix_into_slice(&mut buf);
        buf
    }
}

/// Prepares one strip's sample buffer (K-CMP16.1 order documented
/// at module level). Missing sources yield an empty buffer.
fn prepare_buffer(leaf: &Strip, src: &[f32], sample_rate: u32) -> Result<Vec<f32>, String> {
    let mut buf = if leaf.pitch_correction {
        leaf.retime_audio_samples(src, sample_rate)?
    } else {
        src.to_vec()
    };
    if !leaf.pitch_keys.is_empty() {
        let mid = (leaf.start_frame + leaf.end_frame) as f32 * 0.5;
        let semis = leaf.pitch_semitones_at(mid);
        if semis != 0.0 {
            buf = apply_pitch(&buf, semis, 0.0)?;
        }
    }
    if !leaf.strip_modifiers.is_empty() {
        buf = apply_sound_modifiers(&buf, sample_rate, &leaf.strip_modifiers)?;
    }
    Ok(buf)
}

fn ensure_prepared(
    prepared: &mut BTreeMap<String, (Vec<f32>, bool)>,
    leaf: &Strip,
    sources: &BTreeMap<String, Vec<f32>>,
    sample_rate: u32,
) -> Result<(), String> {
    if prepared.contains_key(&leaf.id) {
        return Ok(());
    }
    let buf = match sources.get(&leaf.id) {
        Some(src) => prepare_buffer(leaf, src, sample_rate)?,
        None => Vec::new(),
    };
    prepared.insert(leaf.id.clone(), (buf, leaf.pitch_correction));
    Ok(())
}

/// Renders the stack's audio for a frame range to stereo samples
/// (K-CMP16.1). `sources` maps strip id → mono samples (decoded
/// media buffers; decoders are the audio engine's job).
pub fn mixdown_stereo(
    stack: &StripStack,
    sources: &BTreeMap<String, Vec<f32>>,
    sample_rate: u32,
    fps: f32,
    frame_start: i32,
    frame_end: i32,
    listener: [f32; 3],
    listener_forward: [f32; 3],
) -> Result<Vec<[f32; 2]>, String> {
    if sample_rate == 0 {
        return Err("[CHECK] mixdown sample rate must be > 0".into());
    }
    if !fps.is_finite() || fps <= 0.0 {
        return Err(format!("[CHECK] mixdown fps must be finite and > 0 (got {fps})"));
    }
    if frame_end < frame_start {
        return Err(format!(
            "[CHECK] mixdown frame range {frame_start}..={frame_end} is inverted"
        ));
    }
    let spf_f64 = sample_rate as f64 / fps as f64;
    let n_frames = (i64::from(frame_end) - i64::from(frame_start) + 1) as f64;
    let total_f = (n_frames * spf_f64).round();
    if !total_f.is_finite() || total_f < 0.0 || total_f > (u32::MAX as f64 / 4.0) {
        return Err(format!(
            "[CHECK] mixdown sample count {total_f} overflows WAV/buffer limits"
        ));
    }
    let spf = sample_rate as f32 / fps;
    let total = total_f as usize;
    let mut out = vec![[0.0f32; 2]; total];

    // Prepared buffers per strip id (with pitch-correction flag noted).
    let mut prepared: BTreeMap<String, (Vec<f32>, bool)> = BTreeMap::new();

    for frame in frame_start..=frame_end {
        let chunk_start = (((frame - frame_start) as f32) * spf).round() as usize;
        let chunk_end = ((((frame - frame_start + 1) as f32) * spf).round() as usize).min(total);
        if chunk_start >= total {
            break;
        }
        for r in stack.strips_at(frame) {
            if r.kind != StripKind::Sound {
                continue;
            }
            let Some(leaf) = stack.get_strip(&r.id) else {
                continue;
            };
            ensure_prepared(&mut prepared, leaf, sources, sample_rate)?;
            let Some((buf, pitch_corr)) = prepared.get(&r.id) else {
                continue;
            };
            if buf.is_empty() {
                continue;
            }
            let (gain3d, pan3d) = if leaf.sound_3d {
                spatial_gain_pan(listener, leaf.sound_position, listener_forward, 1.0)
            } else {
                (1.0, 0.0)
            };
            let chunk_len = chunk_end.saturating_sub(chunk_start);
            if chunk_len == 0 {
                continue;
            }
            let v0 = leaf.volume_at(frame as f32) * gain3d;
            let v1 = leaf.volume_at((frame + 1) as f32) * gain3d;
            let p0 = if leaf.sound_3d {
                pan3d
            } else {
                leaf.pan_at(frame as f32)
            };
            let p1 = if leaf.sound_3d {
                pan3d
            } else {
                leaf.pan_at((frame + 1) as f32)
            };
            let inv_chunk = 1.0 / chunk_len as f32;
            let is_direct = stack.strips.iter().any(|s| s.id == r.id);

            if *pitch_corr && is_direct {
                // Prepared time-stretched buffer indexed relative to strip start_frame.
                let strip_sample0 = ((frame - r.start_frame) as f64 * spf_f64).round() as i64;
                for (k, oi) in (chunk_start..chunk_end).enumerate() {
                    let bi = strip_sample0 + k as i64;
                    if bi >= 0 && (bi as usize) < buf.len() {
                        let t = k as f32 * inv_chunk;
                        let vol = v0 + (v1 - v0) * t;
                        let pan = p0 + (p1 - p0) * t;
                        let ang = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
                        let (lg, rg) = (ang.cos(), ang.sin());
                        let s = buf[bi as usize];
                        out[oi][0] += s * vol * lg;
                        out[oi][1] += s * vol * rg;
                    }
                }
                continue;
            }
            // Continuous retiming + playback-rate resampling matching Blender SequenceHandle.
            let speed = leaf.effective_speed_at(frame as f32);
            if speed <= 0.0 {
                continue;
            }
            let src_frame0 = if is_direct {
                leaf.retiming_source_at(frame as f32) - (leaf.start_frame + leaf.source_offset) as f32
            } else {
                (r.source_frame - leaf.start_frame - leaf.source_offset) as f32
            };
            let buf_pos0 = src_frame0 as f64 * spf_f64;
            let max_idx = buf.len() - 1;
            for (k, oi) in (chunk_start..chunk_end).enumerate() {
                let pos = buf_pos0 + (k as f64) * (speed as f64);
                if pos >= 0.0 && pos < buf.len() as f64 {
                    let x0 = pos.floor() as usize;
                    let frac = (pos - x0 as f64) as f32;
                    let x1 = (x0 + 1).min(max_idx);
                    let s = buf[x0] * (1.0 - frac) + buf[x1] * frac;
                    let t = k as f32 * inv_chunk;
                    let vol = v0 + (v1 - v0) * t;
                    let pan = p0 + (p1 - p0) * t;
                    let ang = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
                    let (lg, rg) = (ang.cos(), ang.sin());
                    out[oi][0] += s * vol * lg;
                    out[oi][1] += s * vol * rg;
                }
            }
        }
    }
    Ok(out)
}

/// Builds Text strips from a `.words.json`-style word-timing array
/// (K-CMP16.1 core/audio bridge): `[{word, start, end}, …]` seconds,
/// optionally wrapped as `{"words": […]}`. Words separated by a
/// pause ≥ 0.8 s start a new cue. Strip end frame =
/// `round(end*fps) - 1` clamped to the start frame.
pub fn text_strips_from_words(
    words_json: &str,
    fps: f32,
    channel: i32,
    id_prefix: &str,
) -> Result<Vec<Strip>, String> {
    if !fps.is_finite() || fps <= 0.0 {
        return Err(format!("[CHECK] words fps must be finite and > 0 (got {fps})"));
    }
    let value: serde_json::Value = serde_json::from_str(words_json)
        .map_err(|e| format!("[CHECK] words JSON parse failed: {e}"))?;
    let arr = match &value {
        serde_json::Value::Array(a) => a.clone(),
        serde_json::Value::Object(o) => match o.get("words") {
            Some(serde_json::Value::Array(a)) => a.clone(),
            _ => {
                return Err(
                    "[CHECK] words JSON must be an array or an object with a \"words\" array"
                        .to_string(),
                )
            }
        },
        _ => return Err("[CHECK] words JSON must be an array".to_string()),
    };
    struct Word {
        text: String,
        start: f32,
        end: f32,
    }
    let mut words: Vec<Word> = Vec::new();
    for (i, w) in arr.iter().enumerate() {
        let text = w
            .get("word")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("[CHECK] word #{i} missing string \"word\""))?;
        let start = w
            .get("start")
            .and_then(|v| v.as_f64())
            .ok_or_else(|| format!("[CHECK] word #{i} missing numeric \"start\""))? as f32;
        let end = w
            .get("end")
            .and_then(|v| v.as_f64())
            .ok_or_else(|| format!("[CHECK] word #{i} missing numeric \"end\""))? as f32;
        if !start.is_finite() || !end.is_finite() || end < start {
            return Err(format!(
                "[CHECK] word #{i} has invalid timing {start}..{end}"
            ));
        }
        words.push(Word {
            text: text.to_string(),
            start,
            end,
        });
    }
    let mut cues: Vec<Vec<usize>> = Vec::new();
    for (i, w) in words.iter().enumerate() {
        match cues.last_mut() {
            Some(group) if i > 0 && w.start - words[group[group.len() - 1]].end < 0.8 => {
                group.push(i)
            }
            _ => cues.push(vec![i]),
        }
    }
    let mut strips = Vec::new();
    for (ci, group) in cues.iter().enumerate() {
        let start_f = (words[group[0]].start * fps).round() as i32;
        let end_f = ((words[*group.last().unwrap()].end * fps).round() as i32 - 1).max(start_f);
        let mut strip = Strip::new(
            format!("{id_prefix}_{ci}"),
            format!("{id_prefix} cue {}", ci + 1),
            StripKind::Text,
            channel,
            start_f,
            end_f,
        );
        strip.text = group
            .iter()
            .map(|&i| words[i].text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        strips.push(strip);
    }
    Ok(strips)
}

/// Standard broadcast/web integrated loudness target (−16 LUFS, −1.0 dBTP).
pub const TARGET_LOUDNESS_LUFS: f32 = -16.0;
pub const TRUE_PEAK_CEILING_LINEAR: f32 = 0.891_250_9; // 10^(-1.0 / 20.0)

/// Applies ITU-R BS.1770-4 Stage-1 pre-filter shelf (+4 dB @ 1681.97 Hz)
/// and Stage-2 RLB high-pass (~38.14 Hz) K-weighting at arbitrary sample rate.
pub fn bs1770_k_weight(samples: &[f32], sample_rate: u32) -> Result<Vec<f64>, String> {
    if sample_rate == 0 {
        return Err("[CHECK] BS.1770 sample rate must be > 0".into());
    }
    let fs = (sample_rate.max(8000)) as f64;
    let pi = std::f64::consts::PI;
    // Stage 1: head-model high shelf
    let vh = 10.0f64.powf(3.999_843_853_973_347 / 20.0);
    let vb = vh.powf(0.499_666_774_154_541_6);
    let k1 = (pi * 1681.974_450_955_533 / fs).tan();
    let q1 = 0.707_175_236_955_419_6;
    let a0_1 = 1.0 + k1 / q1 + k1 * k1;
    let b0_1 = (vh + vb * k1 / q1 + k1 * k1) / a0_1;
    let b1_1 = 2.0 * (k1 * k1 - vh) / a0_1;
    let b2_1 = (vh - vb * k1 / q1 + k1 * k1) / a0_1;
    let a1_1 = 2.0 * (k1 * k1 - 1.0) / a0_1;
    let a2_1 = (1.0 - k1 / q1 + k1 * k1) / a0_1;

    // Stage 2: RLB weighting high-pass
    let k2 = (pi * 38.135_470_876_024_44 / fs).tan();
    let q2 = 0.500_327_037_323_877_3;
    let a0_2 = 1.0 + k2 / q2 + k2 * k2;
    let b0_2 = 1.0 / a0_2;
    let b1_2 = -2.0 / a0_2;
    let b2_2 = 1.0 / a0_2;
    let a1_2 = 2.0 * (k2 * k2 - 1.0) / a0_2;
    let a2_2 = (1.0 - k2 / q2 + k2 * k2) / a0_2;

    let mut out = Vec::with_capacity(samples.len());
    let (mut x1_1, mut x2_1, mut y1_1, mut y2_1) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let (mut x1_2, mut x2_2, mut y1_2, mut y2_2) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for &s in samples {
        let x0 = s as f64;
        let y0_1 = b0_1 * x0 + b1_1 * x1_1 + b2_1 * x2_1 - a1_1 * y1_1 - a2_1 * y2_1;
        x2_1 = x1_1;
        x1_1 = x0;
        y2_1 = y1_1;
        y1_1 = y0_1;

        let y0_2 = b0_2 * y0_1 + b1_2 * x1_2 + b2_2 * x2_2 - a1_2 * y1_2 - a2_2 * y2_2;
        x2_2 = x1_2;
        x1_2 = y0_1;
        y2_2 = y1_2;
        y1_2 = y0_2;
        out.push(y0_2);
    }
    Ok(out)
}

/// 4× Catmull-Rom oversampled true peak amplitude (linear) per ITU-R BS.1770-4.
pub fn measure_true_peak_4x(samples: &[f32]) -> f32 {
    let mut tp = samples.iter().fold(0.0f32, |m, &s| m.max(s.abs()));
    if samples.len() < 4 {
        return tp;
    }
    for w in samples.windows(4) {
        let (p0, p1, p2, p3) = (w[0], w[1], w[2], w[3]);
        for &t in &[0.25f32, 0.5, 0.75] {
            let t2 = t * t;
            let t3 = t2 * t;
            let v = 0.5
                * ((2.0 * p1)
                    + (-p0 + p2) * t
                    + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
                    + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3);
            tp = tp.max(v.abs());
        }
    }
    tp
}

/// Measures ITU-R BS.1770-4 integrated loudness in LUFS using K-weighting
/// and 400 ms gated blocks (−70 LKFS absolute, −10 LU relative).
pub fn measure_bs1770_lufs(samples: &[f32], sample_rate: u32) -> Result<f32, String> {
    if samples.is_empty() {
        return Err("[CHECK] cannot measure loudness of zero samples".into());
    }
    let kw = bs1770_k_weight(samples, sample_rate)?;
    let block = ((0.4 * sample_rate as f64).round() as usize).max(1);
    let hop = (block / 4).max(1);
    let to_lufs = |ms: f64| -0.691 + 10.0 * ms.log10();

    let final_ms = if kw.len() < block {
        let ms = kw.iter().map(|v| v * v).sum::<f64>() / kw.len() as f64;
        if ms <= 0.0 || !ms.is_finite() {
            return Err("[CHECK] cannot loudness-normalize silence".into());
        }
        ms
    } else {
        let mut energies = Vec::new();
        let mut idx = 0usize;
        while idx + block <= kw.len() {
            let seg = &kw[idx..idx + block];
            let ms = seg.iter().map(|v| v * v).sum::<f64>() / block as f64;
            if ms > 0.0 && to_lufs(ms) > -70.0 {
                energies.push(ms);
            }
            idx += hop;
        }
        if energies.is_empty() {
            return Err("[CHECK] cannot loudness-normalize silence".into());
        }
        let gamma_a = energies.iter().sum::<f64>() / energies.len() as f64;
        let l_a = to_lufs(gamma_a);
        let rel_thresh = 10.0f64.powf((l_a - 10.0 + 0.691) / 10.0);
        let gated: Vec<f64> = energies.into_iter().filter(|&e| e >= rel_thresh).collect();
        if gated.is_empty() {
            gamma_a
        } else {
            gated.iter().sum::<f64>() / gated.len() as f64
        }
    };
    if final_ms <= 0.0 || !final_ms.is_finite() {
        return Err("[CHECK] cannot loudness-normalize silence".into());
    }
    Ok(to_lufs(final_ms) as f32)
}

/// Computes linear loudness gain to reach `target_lufs` using full ITU-R BS.1770-4
/// K-weighting and 400 ms gated blocks at `sample_rate` (default target −16 LUFS, K-CMP16.2).
pub fn loudness_gain_to_lufs_bs1770(
    samples: &[f32],
    sample_rate: u32,
    target_lufs: f32,
) -> Result<f32, String> {
    if !target_lufs.is_finite() {
        return Err(format!("[CHECK] target LUFS must be finite (got {target_lufs})"));
    }
    let current_lufs = measure_bs1770_lufs(samples, sample_rate)?;
    let gain = 10f32.powf((target_lufs - current_lufs) / 20.0);
    // Respect −1.0 dBTP true-peak ceiling when boosting.
    let tp = measure_true_peak_4x(samples);
    if tp > 0.0 && tp * gain > TRUE_PEAK_CEILING_LINEAR && target_lufs <= 0.0 {
        Ok(gain.min(TRUE_PEAK_CEILING_LINEAR / tp).max(0.01))
    } else {
        Ok(gain)
    }
}

/// Computes BS.1770 loudness gain at the engine standard 48 kHz sample rate (K-CMP16.2, −16 LUFS).
pub fn loudness_gain_to_lufs(samples: &[f32], target_lufs: f32) -> Result<f32, String> {
    loudness_gain_to_lufs_bs1770(samples, 48_000, target_lufs)
}

fn wav_pcm16_header_sizes(sample_count: usize, sample_rate: u32) -> Result<(u32, u32, u32), String> {
    if sample_rate == 0 {
        return Err("[CHECK] WAV sample rate must be > 0".into());
    }
    let byte_rate = sample_rate
        .checked_mul(4)
        .ok_or_else(|| format!("[CHECK] WAV byte rate overflow for sample_rate={sample_rate}"))?;
    let data_bytes_usize = sample_count
        .checked_mul(4)
        .ok_or("[CHECK] WAV data byte length overflows usize")?;
    let data_bytes = u32::try_from(data_bytes_usize)
        .map_err(|_| "[CHECK] WAV data size exceeds 4 GiB RIFF limit".to_string())?;
    let riff_size = data_bytes
        .checked_add(36)
        .ok_or("[CHECK] WAV RIFF chunk size exceeds 4 GiB RIFF limit")?;
    let _total_len = 44usize
        .checked_add(data_bytes_usize)
        .ok_or("[CHECK] WAV total buffer length overflows usize")?;
    Ok((data_bytes, riff_size, byte_rate))
}

/// Encodes interleaved stereo float samples as a WAV PCM16 byte
/// buffer (K-CMP16.2; samples clamped to [-1, 1] on encode).
pub fn encode_wav_pcm16(samples: &[[f32; 2]], sample_rate: u32) -> Result<Vec<u8>, String> {
    let (data_bytes, riff_size, byte_rate) = wav_pcm16_header_sizes(samples.len(), sample_rate)?;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&2u16.to_le_bytes()); // stereo
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for pair in samples {
        for &s in pair {
            let clamped = s.clamp(-1.0, 1.0);
            let v16 = (clamped * 32767.0).round() as i16;
            out.extend_from_slice(&v16.to_le_bytes());
        }
    }
    Ok(out)
}

/// Writes a WAV PCM16 mixdown file (K-CMP16.2).
pub fn write_wav_pcm16(
    path: &std::path::Path,
    samples: &[[f32; 2]],
    sample_rate: u32,
) -> Result<(), String> {
    let bytes = encode_wav_pcm16(samples, sample_rate)?;
    std::fs::write(path, bytes)
        .map_err(|e| format!("[CHECK] WAV write to {} failed: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn est_freq(samples: &[f32], sr: u32) -> f32 {
        let (a, b) = (samples.len() / 4, samples.len() * 3 / 4);
        let mut c = 0u32;
        for i in (a + 1)..b {
            if samples[i - 1] <= 0.0 && samples[i] > 0.0 {
                c += 1;
            }
        }
        c as f32 * sr as f32 / (b - a).max(1) as f32
    }

    #[test]
    fn sync_decision_table() {
        let tol = 0.005;
        let fd = 0.04;
        assert_eq!(
            sync_decision(AvSyncMode::SyncToAudio, 1.0, 1.003, tol, fd).unwrap(),
            SyncDecision::Present
        );
        assert_eq!(
            sync_decision(AvSyncMode::SyncToAudio, 1.0, 1.02, tol, fd).unwrap(),
            SyncDecision::HoldVideoFrame
        );
        assert_eq!(
            sync_decision(AvSyncMode::SyncToAudio, 1.0, 1.05, tol, fd).unwrap(),
            SyncDecision::DropVideoFrame
        );
        assert_eq!(
            sync_decision(AvSyncMode::SyncToAudio, 1.0, 0.98, tol, fd).unwrap(),
            SyncDecision::HoldVideoFrame
        );
        // FrameDropping never holds.
        assert_eq!(
            sync_decision(AvSyncMode::FrameDropping, 1.0, 0.5, tol, fd).unwrap(),
            SyncDecision::Present
        );
        assert_eq!(
            sync_decision(AvSyncMode::FrameDropping, 1.0, 1.05, tol, fd).unwrap(),
            SyncDecision::DropVideoFrame
        );
        assert_eq!(
            sync_decision(AvSyncMode::PlayEveryFrame, 1.0, 5.0, tol, fd).unwrap(),
            SyncDecision::Present
        );
        assert!(sync_decision(AvSyncMode::SyncToAudio, 0.0, 0.0, -1.0, fd).is_err());
        assert!(sync_decision(AvSyncMode::SyncToAudio, 0.0, 0.0, tol, 0.0).is_err());
    }

    #[test]
    fn peaks_and_spatial_exact() {
        let samples = [0.0f32, 0.5, -0.25, 1.0, -1.0, 0.25];
        let peaks = waveform_peaks(&samples, 3).unwrap();
        assert_eq!(peaks, vec![(0.0, 0.5), (-0.25, 1.0), (-1.0, 0.25)]);
        assert!(waveform_peaks(&samples, 0).is_err());
        assert_eq!(waveform_peaks(&[], 2).unwrap(), vec![(0.0, 0.0), (0.0, 0.0)]);
        // Ahead center: pan 0, gain ref/dist = 1/2.
        let (g, p) = spatial_gain_pan([0.0, 0.0, 0.0], [0.0, 0.0, -2.0], [0.0, 0.0, -1.0], 1.0);
        assert!((g - 0.5).abs() < 1e-6 && p.abs() < 1e-6, "center gain {g} pan {p}");
        // Right: pan 1, gain 1 (inside reference).
        let (g, p) = spatial_gain_pan([0.0, 0.0, 0.0], [0.5, 0.0, 0.0], [0.0, 0.0, -1.0], 1.0);
        assert!((g - 1.0).abs() < 1e-6 && (p - 1.0).abs() < 1e-6, "right gain {g} pan {p}");
        // Left: pan -1.
        let (_, p) = spatial_gain_pan([0.0, 0.0, 0.0], [-0.5, 0.0, 0.0], [0.0, 0.0, -1.0], 1.0);
        assert!((p + 1.0).abs() < 1e-6, "left pan {p}");
    }

    #[test]
    fn mixdown_constant_volume_ramp_and_mutes() {
        let mut sources = BTreeMap::new();
        sources.insert("vo".to_string(), vec![0.5f32; 3200]);
        let mut stack = StripStack::new();
        stack
            .add_strip(Strip::new("vo", "VO", StripKind::Sound, 1, 0, 9))
            .unwrap();
        let out = mixdown_stereo(&stack, &sources, 8000, 25.0, 0, 9, [0.0; 3], [0.0, 0.0, -1.0]).unwrap();
        assert_eq!(out.len(), 3200);
        let mid = out[1600];
        assert!((mid[0] - 0.35355).abs() < 1e-4 && (mid[1] - 0.35355).abs() < 1e-4, "center mix {mid:?}");
        // Volume keyframe ramp 0 -> 1 across the strip.
        let strip = stack.strips.iter_mut().find(|s| s.id == "vo").unwrap();
        strip.volume_keys = vec![[0.0, 0.0], [9.0, 1.0]];
        let out = mixdown_stereo(&stack, &sources, 8000, 25.0, 0, 9, [0.0; 3], [0.0, 0.0, -1.0]).unwrap();
        assert!(out[0][0].abs() < 1e-6, "ramp start silent");
        assert!((out[2880][0] - 0.35355).abs() < 1e-4, "ramp end full: {}", out[2880][0]);
        // Channel mute silences everything.
        stack.set_channel_muted(1, true);
        let out = mixdown_stereo(&stack, &sources, 8000, 25.0, 0, 9, [0.0; 3], [0.0, 0.0, -1.0]).unwrap();
        assert!(out.iter().all(|p| p == &[0.0, 0.0]), "channel mute silent");
    }

    #[test]
    fn mixdown_pitch_correction_keeps_pitch() {
        let sr = 8000u32;
        let samples: Vec<f32> = (0..8000)
            .map(|i| 0.5 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / sr as f32).sin())
            .collect();
        let mut sources = BTreeMap::new();
        sources.insert("vo".to_string(), samples);
        let mut stack = StripStack::new();
        stack
            .add_strip(Strip::new("vo", "VO", StripKind::Sound, 1, 0, 99))
            .unwrap();
        stack.add_retiming_key("vo", 0, 0.5, 0).unwrap();
        stack.set_pitch_correction("vo", true).unwrap();
        let out = mixdown_stereo(&stack, &sources, sr, 25.0, 0, 49, [0.0; 3], [0.0, 0.0, -1.0]).unwrap();
        assert_eq!(out.len(), 16000);
        let mono: Vec<f32> = out.iter().map(|p| p[0]).collect();
        let f = est_freq(&mono, sr);
        assert!((f - 440.0).abs() < 25.0, "pitch-corrected mix freq {f}");
        let rms = (mono.iter().map(|v| v * v).sum::<f32>() / mono.len() as f32).sqrt();
        assert!(rms > 0.15, "mix rms {rms}");
    }

    #[test]
    fn words_json_to_text_cues() {
        let json = r#"{"words":[
            {"word":"hello","start":0.0,"end":0.4},
            {"word":"world","start":0.4,"end":0.8},
            {"word":"again","start":2.0,"end":2.4}
        ]}"#;
        let strips = text_strips_from_words(json, 25.0, 5, "sub").unwrap();
        assert_eq!(strips.len(), 2);
        assert_eq!(strips[0].id, "sub_0");
        assert_eq!(strips[0].text, "hello world");
        assert_eq!((strips[0].start_frame, strips[0].end_frame), (0, 19));
        assert_eq!(strips[1].text, "again");
        assert_eq!((strips[1].start_frame, strips[1].end_frame), (50, 59));
        assert_eq!(strips[0].kind, StripKind::Text);
        assert_eq!(strips[0].channel, 5);
        // Validation errors.
        assert!(text_strips_from_words("not json", 25.0, 1, "x").is_err());
        assert!(text_strips_from_words(r#"[{"word":"a"}]"#, 25.0, 1, "x").is_err());
        assert!(text_strips_from_words("[]", 0.0, 1, "x").is_err());
    }

    /// K-CMP16.2: WAV encoding layout + loudness normalization gain.
    #[test]
    fn wav_encoding_and_loudness() {
        let samples = [[0.5f32, -0.5], [2.0, -2.0], [0.0, 1.0]];
        let bytes = encode_wav_pcm16(&samples, 8000).unwrap();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), 8000);
        assert_eq!(u16::from_le_bytes(bytes[22..24].try_into().unwrap()), 2);
        assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()), 12);
        let v = |i: usize| i16::from_le_bytes(bytes[44 + i * 2..46 + i * 2].try_into().unwrap());
        assert_eq!(v(0), 16384, "0.5 -> 16384");
        assert_eq!(v(1), -16384);
        assert_eq!(v(2), 32767, "clamped above 1");
        assert_eq!(v(3), -32767, "clamped below -1");
        assert_eq!(v(5), 32767);
        assert!(encode_wav_pcm16(&samples, 0).is_err());
        assert!(
            encode_wav_pcm16(&samples, u32::MAX / 2).is_err(),
            "byte_rate overflow must return explicit error"
        );
        assert!(wav_pcm16_header_sizes((u32::MAX as usize / 4) - 8, 48_000).is_err());
        assert!(wav_pcm16_header_sizes(usize::MAX / 2, 48_000).is_err());
        // File write round-trip size.
        let path = std::env::temp_dir().join("aetheria_mixdown_test.wav");
        write_wav_pcm16(&path, &samples, 8000).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 44 + 12);
        let _ = std::fs::remove_file(&path);

        // BS.1770 K-weighted loudness: normalize 48 kHz 1 kHz sine (0.5 peak) to -16 LUFS.
        let sr = 48_000u32;
        let mono: Vec<f32> = (0..sr)
            .map(|i| 0.5 * (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / sr as f32).sin())
            .collect();
        let gain = loudness_gain_to_lufs_bs1770(&mono, sr, TARGET_LOUDNESS_LUFS).unwrap();
        assert!(gain > 0.25 && gain < 0.65, "gain to -16 LUFS: {gain}");
        let scaled: Vec<f32> = mono.iter().map(|s| s * gain).collect();
        let lufs = measure_bs1770_lufs(&scaled, sr).unwrap();
        assert!((lufs - TARGET_LOUDNESS_LUFS).abs() < 0.15, "normalized BS.1770 loudness {lufs}");
        // Verify K-weighting emphasizes 4 kHz relative to 50 Hz.
        let lo: Vec<f32> = (0..sr).map(|i| 0.2 * (2.0 * std::f32::consts::PI * 50.0 * i as f32 / sr as f32).sin()).collect();
        let hi: Vec<f32> = (0..sr).map(|i| 0.2 * (2.0 * std::f32::consts::PI * 4000.0 * i as f32 / sr as f32).sin()).collect();
        assert!(measure_bs1770_lufs(&hi, sr).unwrap() > measure_bs1770_lufs(&lo, sr).unwrap() + 3.0);
        assert!(loudness_gain_to_lufs(&[0.0, 0.0], -16.0).is_err(), "silence rejected");
        assert!(loudness_gain_to_lufs(&mono, f32::NAN).is_err());
    }

    #[test]
    fn mixdown_volume_ramp_has_no_frame_boundary_clicks() {
        let sr = 48_000u32;
        let fps = 25.0f32;
        let n = 48_000usize;
        let sine: Vec<f32> = (0..n)
            .map(|i| 0.5 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / sr as f32).sin())
            .collect();
        let mut sources = BTreeMap::new();
        sources.insert("s".to_string(), sine);
        let mut stack = StripStack::new();
        let mut strip = Strip::new("s", "S", StripKind::Sound, 1, 0, 9);
        strip.volume_keys = vec![[0.0, 0.0], [9.0, 1.0]];
        stack.add_strip(strip).unwrap();

        let out = mixdown_stereo(&stack, &sources, sr, fps, 0, 9, [0.0; 3], [0.0, 0.0, -1.0]).unwrap();
        let spf = (sr as f32 / fps) as usize;
        // Step between last sample of frame k and first sample of frame k+1 stays continuous.
        for f in 1..9 {
            let b = f * spf;
            let jump = (out[b][0] - out[b - 1][0]).abs();
            // Max delta of 0.5 * sin(440 Hz @ 48kHz) * cos(pi/4) is ~0.0203; a click jump would exceed 0.05.
            assert!(jump < 0.03, "frame {f} boundary click jump {jump}");
        }
    }

    #[test]
    fn spatial_gain_pan_matches_blender_audaspace_45deg_and_models() {
        // Camera at origin looking +Y with +Z up, speaker at (1, 1, 0) (Blender S6).
        let (gain, pan) = spatial_gain_pan_ex(
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            &SpatialAudioParams::default(),
        );
        assert!((gain - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-4, "45deg gain {gain}");
        assert!((pan - 0.5).abs() < 1e-4, "45deg pan {pan}");
        let amp_rms = 0.5 * std::f32::consts::FRAC_1_SQRT_2;
        let ang = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
        let l_rms = amp_rms * gain * ang.cos();
        let r_rms = amp_rms * gain * ang.sin();
        assert!((l_rms - 0.09565).abs() < 5e-4, "S6 left rms {l_rms}");
        assert!((r_rms - 0.23094).abs() < 5e-4, "S6 right rms {r_rms}");

        // LinearClamped, ExponentClamped, and cone attenuation checks.
        let lin = SpatialAudioParams {
            distance_model: DistanceModel::LinearClamped,
            reference_distance: 1.0,
            max_distance: 5.0,
            attenuation: 1.0,
            ..Default::default()
        };
        let (gl, _) = spatial_gain_pan_ex([0.0; 3], [0.0, 3.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], &lin);
        assert!((gl - 0.5).abs() < 1e-5, "LinearClamped gain {gl}");

        let exp = SpatialAudioParams {
            distance_model: DistanceModel::ExponentClamped,
            reference_distance: 1.0,
            max_distance: 10.0,
            attenuation: 2.0,
            ..Default::default()
        };
        let (ge, _) = spatial_gain_pan_ex([0.0; 3], [0.0, 2.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], &exp);
        assert!((ge - 0.25).abs() < 1e-5, "ExponentClamped gain {ge}");

        let cone = SpatialAudioParams {
            cone_angle_inner_rad: 0.5,
            cone_angle_outer_rad: 1.0,
            cone_volume_outer: 0.2,
            source_forward: Some([0.0, 1.0, 0.0]),
            ..Default::default()
        };
        // Source points away from listener (+Y vs vector to listener -Y): outer cone applied.
        let (gc, _) = spatial_gain_pan_ex([0.0; 3], [0.0, 1.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], &cone);
        assert!((gc - 0.2).abs() < 1e-5, "Cone outer gain {gc}");
    }

    #[test]
    fn mixdown_retimed_2x_doubles_frequency_and_half_speed_mid_slice_non_silent() {
        let sr = 48_000u32;
        let fps = 25.0f32;
        let samples: Vec<f32> = (0..(sr as usize * 2))
            .map(|i| 0.5 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / sr as f32).sin())
            .collect();
        let mut sources = BTreeMap::new();
        sources.insert("s".to_string(), samples);

        // 2x without pitch_correction doubles pitch (~880 Hz).
        let mut stack2 = StripStack::new();
        stack2.add_strip(Strip::new("s", "S", StripKind::Sound, 1, 0, 24)).unwrap();
        stack2.add_retiming_key("s", 0, 2.0, 0).unwrap();
        let out2 = mixdown_stereo(&stack2, &sources, sr, fps, 0, 11, [0.0; 3], [0.0, 0.0, -1.0]).unwrap();
        let mono2: Vec<f32> = out2.iter().map(|p| p[0]).collect();
        let f2 = est_freq(&mono2, sr);
        assert!((f2 - 880.0).abs() < 25.0, "2x retimed freq {f2}");

        // 0.5x with pitch_correction rendered mid-timeline (frame_start > strip.start_frame).
        let mut stack05 = StripStack::new();
        stack05.add_strip(Strip::new("s", "S", StripKind::Sound, 1, 0, 49)).unwrap();
        stack05.add_retiming_key("s", 0, 0.5, 0).unwrap();
        stack05.set_pitch_correction("s", true).unwrap();
        let out05 = mixdown_stereo(&stack05, &sources, sr, fps, 10, 20, [0.0; 3], [0.0, 0.0, -1.0]).unwrap();
        let mono05: Vec<f32> = out05.iter().map(|p| p[0]).collect();
        let rms05 = (mono05.iter().map(|v| v * v).sum::<f32>() / mono05.len() as f32).sqrt();
        assert!(rms05 > 0.15, "mid-timeline 0.5x slice must not be silent (rms={rms05})");
        let f05 = est_freq(&mono05, sr);
        assert!((f05 - 440.0).abs() < 30.0, "mid-timeline 0.5x pitch-corrected freq {f05}");
    }

    #[test]
    fn doppler_and_animated_scene_speaker_mixdown_match_blender_math() {
        // Approaching source at 34.33 m/s vs stationary listener (c = 343.3): 343.3 / 308.97 = 1.111111x.
        let factor = doppler_pitch_factor(
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [0.0, 20.0, 0.0],
            [0.0, -34.33, 0.0],
            1.0,
            DEFAULT_SPEED_OF_SOUND,
            1.0,
        );
        assert!((factor - 1.11111).abs() < 1e-4, "doppler factor {factor}");

        let sr = 48_000u32;
        let fps = 25.0f32;
        let sine: Vec<f32> = (0..(sr as usize * 2))
            .map(|i| 0.5 * (std::f32::consts::TAU * 440.0 * i as f32 / sr as f32).sin())
            .collect();
        let mut sources = BTreeMap::new();
        sources.insert("beep".into(), sine);

        let mut spk = SceneSpeaker::new("spk1", "beep");
        spk.position_keys = vec![(0.0, [0.0, 40.0, 0.0]), (1.0, [0.0, 5.67, 0.0])];
        spk.spatial.reference_distance = 100.0;
        let listeners = vec![ListenerFrame {
            position: [0.0, 0.0, 0.0],
            forward: [0.0, 1.0, 0.0],
            up: [0.0, 0.0, 1.0],
            velocity: [0.0, 0.0, 0.0],
        }];
        let out = mixdown_scene_speakers_stereo(&[spk], &sources, &listeners, sr, fps, 0, 24).unwrap();
        let mono: Vec<f32> = out.iter().map(|p| p[0]).collect();
        let f = est_freq(&mono, sr);
        assert!((f - 488.89).abs() < 10.0, "doppler shifted freq {f} Hz");
    }

    #[test]
    fn software_audio_device_streaming_lifecycle_ramp_spatial_doppler() {
        let sr = 48_000u32;
        let sine: Vec<f32> = (0..sr as usize)
            .map(|i| 0.5 * (std::f32::consts::TAU * 440.0 * i as f32 / sr as f32).sin())
            .collect();
        let mut dev = SoftwareAudioDevice::new(sr).unwrap();
        dev.set_listener([0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, 0.0]);
        assert_eq!(dev.sample_rate(), sr);

        let h1 = dev.play(
            sine.clone(),
            PlaybackConfig {
                volume: 0.25,
                pan: 0.5,
                ..Default::default()
            },
        );
        assert_eq!(dev.active_handle_count(), 1);
        let b0 = dev.mix_block_interleaved(256);
        assert!(dev.set_handle_volume(h1, 1.0));
        assert!(dev.set_handle_pan(h1, 0.0));
        assert!(dev.set_handle_pitch(h1, 1.0));
        dev.set_master_volume(1.0);
        dev.set_doppler(1.0, DEFAULT_SPEED_OF_SOUND);
        let b1 = dev.mix_block_interleaved(256);
        let boundary_jump = (b1[0] - b0[255 * 2]).abs();
        assert!(boundary_jump < 0.04, "block boundary jump {boundary_jump}");

        assert!(dev.pause(h1));
        let b_paused = dev.mix_block_interleaved(128);
        assert!(b_paused.iter().all(|&x| x == 0.0));
        assert!(dev.resume(h1));
        assert!(dev.seek(h1, 0.0));
        assert!(dev.set_handle_3d(
            h1,
            [1.0, 1.0, 0.0],
            [0.0; 3],
            None,
            SpatialAudioParams::default()
        ));
        assert!(dev.stop(h1));
        assert_eq!(dev.active_handle_count(), 0);

        let _h2 = dev.play(
            sine,
            PlaybackConfig {
                is_3d: true,
                position: [0.0, 20.0, 0.0],
                velocity: [0.0, -34.33, 0.0],
                spatial: SpatialAudioParams {
                    reference_distance: 100.0,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        let mut streamed_l = Vec::with_capacity(24_000);
        for _ in 0..94 {
            let blk = dev.mix_block_interleaved(256);
            streamed_l.extend(blk.chunks_exact(2).map(|c| c[0]));
        }
        let f = est_freq(&streamed_l, sr);
        assert!((f - 488.89).abs() < 12.0, "SoftwareAudioDevice doppler freq {f}");
    }
}
