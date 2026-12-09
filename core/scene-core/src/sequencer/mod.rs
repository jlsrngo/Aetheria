//! Multi-Shot Video & Camera Timeline Sequencer (`scene_core::sequencer`).
//!
//! Mirrors Blender's Video Sequence Editor (VSE) for multi-shot camera cutting, smooth camera
//! interpolation across shot durations, transition crossfades, and aligned audio/clip ranges.

use glam::Vec3;
use render_gpu::camera::Camera3D;
use serde::{Deserialize, Serialize};

/// Transition mode applied when exiting a shot into the next shot.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ShotTransition {
    Cut,
    CrossDissolve { duration_s: f32 },
}

/// Serializable camera keyframe specification for one shot boundary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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

impl ShotSequencer {
    pub fn total_duration_s(&self) -> f32 {
        self.shots
            .iter()
            .map(|s| s.duration_s.max(0.05))
            .sum()
    }

    /// Evaluates active shot(s) at global timeline time `t_s`.
    pub fn sample_at(&self, t_s: f32) -> Option<EvaluatedShotSample<'_>> {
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
                let cam = match &shot.camera_end {
                    Some(end_k) => lerp_shot_camera(&shot.camera_start, end_k, u),
                    None => shot.camera_start.to_camera3d(),
                };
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
