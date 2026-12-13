//! Multi-Shot Video & Camera Timeline Sequencer (`scene_core::sequencer`).
//!
//! Mirrors Blender's Video Sequence Editor (VSE) for multi-shot camera cutting, smooth camera
//! interpolation across shot durations, transition crossfades, and aligned audio/clip ranges.

use glam::Vec3;
use render_gpu::camera::Camera3D;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub mod audio_mix;
pub mod cache;
pub mod proxy;
pub mod scopes;
pub mod sound;
pub mod strips;

pub use proxy::{ProxyScale, Timecode, TimecodeMode};

pub use strips::{
    ResolvedStrip, RetimingKey, Strip, StripBlend, StripFilterType, StripKind, StripModifier,
    StripStack, StripTransformFit, VseChannel,
};

/// Transition mode applied when exiting a shot into the next shot.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ShotTransition {
    Cut,
    CrossDissolve { duration_s: f32 },
}

/// Serializable camera keyframe specification for one shot boundary.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotCameraKey {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    #[serde(default = "default_fov")]
    pub fov_deg: f32,
}

fn default_fov() -> f32 {
    40.0
}

impl ShotCameraKey {
    pub fn to_camera3d(&self) -> Camera3D {
        Camera3D {
            eye: Vec3::from_array(self.eye),
            target: Vec3::from_array(self.target),
            up: Vec3::Y,
            fov_deg: self.fov_deg,
            near: 0.05,
            far: 100.0,
            roll_deg: 0.0,
            ortho_height: None,
        }
    }
}

/// Single shot strip inside a [`ShotSequencer`] timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotClip {
    pub id: String,
    pub duration_s: f32,
    pub camera_start: ShotCameraKey,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_end: Option<ShotCameraKey>,
    #[serde(default = "default_cut")]
    pub transition_out: ShotTransition,
    /// Optional scene evaluation time offset allowing non-linear retiming per shot.
    #[serde(default)]
    pub scene_time_offset_s: f32,
    /// Optional keyframed FOV `(local_time_s, fov_deg)` track evaluated smoothly over the shot.
    #[serde(default)]
    pub fov_track: Vec<(f32, f32)>,
    /// Optional target entity ID for automatic look-at camera tracking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_target_entity: Option<String>,
    /// Procedural sinusoidal camera shake amplitude in meters (`0.0` disables).
    #[serde(default)]
    pub shake_amplitude: f32,
    /// Camera shake oscillation frequency in Hz (`0.0` disables).
    #[serde(default)]
    pub shake_frequency_hz: f32,
}

impl Default for ShotClip {
    fn default() -> Self {
        Self {
            id: String::new(),
            duration_s: 1.0,
            camera_start: ShotCameraKey {
                eye: [0.0, 1.0, 3.0],
                target: [0.0, 0.9, 0.0],
                fov_deg: 40.0,
            },
            camera_end: None,
            transition_out: ShotTransition::Cut,
            scene_time_offset_s: 0.0,
            fov_track: Vec::new(),
            focus_target_entity: None,
            shake_amplitude: 0.0,
            shake_frequency_hz: 0.0,
        }
    }
}

fn default_cut() -> ShotTransition {
    ShotTransition::Cut
}

/// Sampled active shot & optional crossfade partner at timeline timestamp `t_s`.
#[derive(Debug, Clone)]
pub struct EvaluatedShotSample<'a> {
    pub primary_index: usize,
    pub primary_shot: &'a ShotClip,
    pub primary_local_t_s: f32,
    pub primary_camera: Camera3D,
    pub blend_to_next: Option<(usize, &'a ShotClip, Camera3D, f32)>,
}

/// Multi-shot timeline sequencing shots cleanly from `0.0..total_duration_s()`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotSequencer {
    pub shots: Vec<ShotClip>,
}

fn lerp_shot_camera(a: &ShotCameraKey, b: &ShotCameraKey, u: f32) -> Camera3D {
    let t = u.clamp(0.0, 1.0);
    let s = t * t * (3.0 - 2.0 * t);
    let ca = a.to_camera3d();
    let cb = b.to_camera3d();
    Camera3D {
        eye: ca.eye.lerp(cb.eye, s),
        target: ca.target.lerp(cb.target, s),
        up: Vec3::Y,
        fov_deg: ca.fov_deg + (cb.fov_deg - ca.fov_deg) * s,
        near: 0.05,
        far: 100.0,
        roll_deg: 0.0,
        ortho_height: None,
    }
}

fn sample_fov_track(track: &[(f32, f32)], local_t: f32) -> Option<f32> {
    if track.is_empty() {
        return None;
    }
    if track.len() == 1 || local_t <= track[0].0 {
        return Some(track[0].1.clamp(10.0, 120.0));
    }
    if local_t >= track[track.len() - 1].0 {
        return Some(track[track.len() - 1].1.clamp(10.0, 120.0));
    }
    let idx = track
        .partition_point(|&(t, _)| t <= local_t)
        .saturating_sub(1)
        .min(track.len().saturating_sub(2));
    let (t0, f0) = track[idx];
    let (t1, f1) = track[idx + 1];
    let u = ((local_t - t0) / (t1 - t0).max(1e-5)).clamp(0.0, 1.0);
    Some((f0 + (f1 - f0) * u).clamp(10.0, 120.0))
}

impl ShotSequencer {
    pub fn total_duration_s(&self) -> f32 {
        self.shots
            .iter()
            .map(|s| s.duration_s.max(0.05))
            .sum()
    }

    /// Evaluates active shot(s) at global timeline time `t_s`, with optional entity focus tracking.
    pub fn sample_at_with_entities(
        &self,
        t_s: f32,
        entity_centroids: Option<&BTreeMap<String, [f32; 3]>>,
    ) -> Option<EvaluatedShotSample<'_>> {
        if self.shots.is_empty() {
            return None;
        }
        let mut cursor = 0.0f32;
        let t = t_s.max(0.0);
        for (idx, shot) in self.shots.iter().enumerate() {
            let dur = shot.duration_s.max(0.05);
            let end = cursor + dur;
            if t < end || idx + 1 == self.shots.len() {
                let local_t = (t - cursor).clamp(0.0, dur);
                let u = (local_t / dur).clamp(0.0, 1.0);
                let mut cam = match &shot.camera_end {
                    Some(end_k) => lerp_shot_camera(&shot.camera_start, end_k, u),
                    None => shot.camera_start.to_camera3d(),
                };
                if let Some(fov) = sample_fov_track(&shot.fov_track, local_t) {
                    cam.fov_deg = fov;
                }
                if let (Some(target_ent), Some(centroids)) =
                    (shot.focus_target_entity.as_deref(), entity_centroids)
                {
                    if let Some(&c) = centroids.get(target_ent) {
                        cam.target = Vec3::from_array(c);
                    }
                }
                if shot.shake_amplitude.abs() > 1e-5 && shot.shake_frequency_hz > 1e-4 {
                    let ph = local_t * shot.shake_frequency_hz * std::f32::consts::TAU;
                    let amp = shot.shake_amplitude;
                    let sx = (ph * 1.13).sin() * amp;
                    let sy = (ph * 1.79 + 1.1).cos() * amp * 0.7;
                    let sz = (ph * 0.67 + 2.3).sin() * amp * 0.4;
                    let off = Vec3::new(sx, sy, sz);
                    cam.eye += off;
                    cam.target += off * 0.35;
                }
                let blend_to_next = match (shot.transition_out, self.shots.get(idx + 1)) {
                    (ShotTransition::CrossDissolve { duration_s }, Some(next_shot)) => {
                        let tdur = duration_s.clamp(0.01, dur * 0.5);
                        let rem = (end - t).max(0.0);
                        if rem < tdur {
                            let alpha = ((tdur - rem) / tdur).clamp(0.0, 1.0);
                            Some((idx + 1, next_shot, next_shot.camera_start.to_camera3d(), alpha))
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                return Some(EvaluatedShotSample {
                    primary_index: idx,
                    primary_shot: shot,
                    primary_local_t_s: local_t,
                    primary_camera: cam,
                    blend_to_next,
                });
            }
            cursor = end;
        }
        None
    }

    /// Evaluates active shot(s) at global timeline time `t_s`.
    pub fn sample_at(&self, t_s: f32) -> Option<EvaluatedShotSample<'_>> {
        self.sample_at_with_entities(t_s, None)
    }
}

/// Linearly blends two same-sized `RGBA8` framebuffers for cross-dissolve transitions.
pub fn blend_rgba8_frames(a: &[u8], b: &[u8], alpha: f32, out: &mut [u8]) -> Result<(), String> {
    if a.len() != b.len() || a.len() != out.len() {
        return Err("sequencer: frame buffer size mismatch during cross-dissolve".to_string());
    }
    let t = alpha.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    for i in 0..out.len() {
        out[i] = ((a[i] as f32) * inv + (b[i] as f32) * t).round() as u8;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequencer_handles_cuts_and_cross_dissolve_across_shots() {
        let seq = ShotSequencer {
            shots: vec![
                ShotClip {
                    id: "wide".into(),
                    duration_s: 2.0,
                    camera_start: ShotCameraKey {
                        eye: [0.0, 1.2, 4.0],
                        target: [0.0, 0.9, 0.0],
                        fov_deg: 40.0,
                    },
                    camera_end: Some(ShotCameraKey {
                        eye: [0.5, 1.2, 3.6],
                        target: [0.0, 0.9, 0.0],
                        fov_deg: 38.0,
                    }),
                    transition_out: ShotTransition::CrossDissolve { duration_s: 0.5 },
                    scene_time_offset_s: 0.0,
                    ..Default::default()
                },
                ShotClip {
                    id: "closeup".into(),
                    duration_s: 1.5,
                    camera_start: ShotCameraKey {
                        eye: [0.2, 1.45, 1.4],
                        target: [0.0, 1.4, 0.0],
                        fov_deg: 32.0,
                    },
                    camera_end: None,
                    transition_out: ShotTransition::Cut,
                    scene_time_offset_s: 2.0,
                    fov_track: vec![(0.0, 32.0), (1.5, 24.0)],
                    focus_target_entity: Some("hero".into()),
                    shake_amplitude: 0.04,
                    shake_frequency_hz: 6.0,
                },
            ],
        };

        assert!((seq.total_duration_s() - 3.5).abs() < 1e-5);
        let s_mid = seq.sample_at(0.8).expect("shot 1 middle");
        assert_eq!(s_mid.primary_shot.id, "wide");
        assert!(s_mid.blend_to_next.is_none());

        let s_dissolve = seq.sample_at(1.75).expect("cross dissolve");
        assert_eq!(s_dissolve.primary_shot.id, "wide");
        let (next_idx, next_shot, _ncam, alpha) = s_dissolve.blend_to_next.expect("dissolve active");
        assert_eq!(next_idx, 1);
        assert_eq!(next_shot.id, "closeup");
        assert!((alpha - 0.5).abs() < 1e-4);

        let s_next = seq.sample_at(2.4).expect("shot 2");
        assert_eq!(s_next.primary_shot.id, "closeup");
        assert!(s_next.blend_to_next.is_none());
    }
}
