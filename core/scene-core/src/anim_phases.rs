//! Three-stage animation workflow (`scene_core::anim_phases`, K-WF9):
//! Blocking (constant/stepped golden poses) → Splining (bezier/fast
//! in-betweens with pose-slide tools) → Polishing (library blend,
//! backups). Pure functions over scalar keyframe tracks and over
//! `BoneKeyframe` pose lists; bone/motion kernels stay owners of
//! evaluation, this module owns the phase protocol and slide math.

use crate::unified_scene::BoneKeyframe;
use serde::{Deserialize, Serialize};

/// Animation production phase (K-WF9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnimationPhase {
    Blocking,
    Splining,
    Polishing,
}

/// Phase transitions only move forward (or stay); going backward is
/// `[CHECK]` (reopen the previous phase explicitly in production).
pub fn validate_phase_transition(from: AnimationPhase, to: AnimationPhase) -> Result<(), String> {
    if to < from {
        return Err(format!(
            "[CHECK] animation phase cannot move backward ({from:?} -> {to:?})"
        ));
    }
    Ok(())
}

/// Scalar keyframe interpolation mode (K-WF9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterpMode {
    Constant,
    Linear,
    /// Cubic smoothstep hermite (auto-clamped handles, v1).
    Bezier,
}

/// One scalar animation key (K-WF9 track element).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScalarKey {
    pub time_s: f32,
    pub value: f32,
    #[serde(default)]
    pub interp: InterpMode,
}

impl Default for InterpMode {
    fn default() -> Self {
        InterpMode::Linear
    }
}

fn check_sorted(keys: &[ScalarKey]) -> Result<(), String> {
    for w in keys.windows(2) {
        if w[1].time_s < w[0].time_s {
            return Err("[CHECK] scalar keys must be sorted by time".into());
        }
    }
    Ok(())
}

/// Samples a scalar track (K-WF9): Constant holds the previous key,
/// Linear interpolates, Bezier uses smoothstep hermite between
/// keys. Outside the range the end values hold.
pub fn sample_track(keys: &[ScalarKey], t: f32) -> Result<f32, String> {
    check_sorted(keys)?;
    if keys.is_empty() {
        return Err("[CHECK] cannot sample an empty scalar track".into());
    }
    if t <= keys[0].time_s {
        return Ok(keys[0].value);
    }
    for w in keys.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        if t < b.time_s {
            return Ok(match a.interp {
                InterpMode::Constant => a.value,
                InterpMode::Linear => {
                    let f = (t - a.time_s) / (b.time_s - a.time_s).max(1e-9);
                    a.value + (b.value - a.value) * f
                }
                InterpMode::Bezier => {
                    let f = (t - a.time_s) / (b.time_s - a.time_s).max(1e-9);
                    let s = f * f * (3.0 - 2.0 * f);
                    a.value + (b.value - a.value) * s
                }
            });
        }
    }
    Ok(keys[keys.len() - 1].value)
}

/// Batch-convert Constant keys to Bezier (Splining entry, K-WF9).
pub fn convert_constant_to_bezier(keys: &mut [ScalarKey]) -> usize {
    let mut n = 0;
    for k in keys.iter_mut() {
        if k.interp == InterpMode::Constant {
            k.interp = InterpMode::Bezier;
            n += 1;
        }
    }
    n
}

/// Batch-convert any interpolation to Constant (Blocking audit).
pub fn convert_to_constant(keys: &mut [ScalarKey]) -> usize {
    let mut n = 0;
    for k in keys.iter_mut() {
        if k.interp != InterpMode::Constant {
            k.interp = InterpMode::Constant;
            n += 1;
        }
    }
    n
}

/// Heuristic phase of a track (K-WF9 v1): all-Constant = Blocking,
/// any Linear = Splining, Bezier-only = Polishing.
pub fn phase_of_track(keys: &[ScalarKey]) -> AnimationPhase {
    if keys.iter().all(|k| k.interp == InterpMode::Constant) {
        AnimationPhase::Blocking
    } else if keys.iter().any(|k| k.interp == InterpMode::Linear) {
        AnimationPhase::Splining
    } else {
        AnimationPhase::Polishing
    }
}

/// Built-in keying set names (K-WF9; mirrors motion keying sets).
pub const KEYING_SET_NAMES: [&str; 6] = [
    "Loc",
    "Rot",
    "Scale",
    "LocRotScale",
    "Available",
    "WholeCharacter",
];

/// Channel list for a built-in keying set (K-WF9 v1 mapping).
pub fn keying_set_channels(name: &str) -> Result<Vec<&'static str>, String> {
    Ok(match name {
        "Loc" => vec!["loc"],
        "Rot" => vec!["rot"],
        "Scale" => vec!["scale"],
        "LocRotScale" => vec!["loc", "rot", "scale"],
        "WholeCharacter" => vec!["loc", "rot", "scale", "custom"],
        "Available" => vec!["loc", "rot", "scale", "custom", "pose_lib"],
        other => {
            return Err(format!(
                "[CHECK] unknown keying set '{other}' (use {:?})",
                KEYING_SET_NAMES
            ))
        }
    })
}

/// Auto-keying behavior (K-WF9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoKeyMode {
    /// Always insert (duplicates at same time are caller's choice).
    Normal,
    /// Replace an existing key at the exact same time.
    Replace,
}

/// Whether auto-keying inserts a key (K-WF9): disabled never;
/// Normal always; Replace only when no same-time key exists
/// (replacement itself is the caller's slide op).
pub fn autokey_should_insert(enabled: bool, mode: AutoKeyMode, same_time_exists: bool) -> bool {
    if !enabled {
        return false;
    }
    match mode {
        AutoKeyMode::Normal => true,
        AutoKeyMode::Replace => !same_time_exists,
    }
}

fn bone_keys<'a>(keys: &'a [BoneKeyframe], bone: &str) -> Vec<&'a BoneKeyframe> {
    let mut v: Vec<&BoneKeyframe> = keys.iter().filter(|k| k.bone == bone).collect();
    v.sort_by(|a, b| a.time_s.partial_cmp(&b.time_s).unwrap_or(std::cmp::Ordering::Equal));
    v
}

fn lerp3(a: [f32; 3], b: [f32; 3], f: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * f,
        a[1] + (b[1] - a[1]) * f,
        a[2] + (b[2] - a[2]) * f,
    ]
}

/// Breakdowner (pose slide): inserts a key at `at_time_s` blended
/// between the neighboring keys of `bone` by `strength` (0 = prev,
/// 1 = next, 0.5 = midpoint breakdown). Returns the new key list.
pub fn pose_breakdown(
    keys: &[BoneKeyframe],
    bone: &str,
    at_time_s: f32,
    strength: f32,
) -> Result<Vec<BoneKeyframe>, String> {
    if !(0.0..=1.0).contains(&strength) {
        return Err(format!("[CHECK] breakdown strength must be in 0..=1 (got {strength})"));
    }
    let track = bone_keys(keys, bone);
    let prev = track.iter().rev().find(|k| k.time_s <= at_time_s);
    let next = track.iter().find(|k| k.time_s >= at_time_s);
    let (Some(p), Some(n)) = (prev, next) else {
        return Err(format!("[CHECK] breakdown time {at_time_s} outside '{bone}' key range"));
    };
    if (p.time_s - at_time_s).abs() < 1e-6 {
        return Err(format!("[CHECK] breakdown time {at_time_s} coincides with an existing key"));
    }
    let mut out = keys.to_vec();
    out.push(BoneKeyframe {
        bone: bone.to_string(),
        time_s: at_time_s,
        rotation_deg: lerp3(p.rotation_deg, n.rotation_deg, strength),
        position_offset: match (p.position_offset, n.position_offset) {
            (Some(a), Some(b)) => Some(lerp3(a, b, strength)),
            _ => None,
        },
        ease: p.ease.clone(),
    });
    out.sort_by(|a, b| {
        a.bone
            .cmp(&b.bone)
            .then(a.time_s.partial_cmp(&b.time_s).unwrap_or(std::cmp::Ordering::Equal))
    });
    Ok(out)
}

/// Push (pose slide): adds `delta_deg` to the rotation of the key
/// at exactly `at_time_s` for `bone`.
pub fn pose_push(
    keys: &[BoneKeyframe],
    bone: &str,
    at_time_s: f32,
    delta_deg: [f32; 3],
) -> Result<Vec<BoneKeyframe>, String> {
    let mut out = keys.to_vec();
    let found = out
        .iter_mut()
        .find(|k| k.bone == bone && (k.time_s - at_time_s).abs() < 1e-6);
    let key = found.ok_or_else(|| format!("[CHECK] no '{bone}' key at {at_time_s} to push"))?;
    for i in 0..3 {
        key.rotation_deg[i] += delta_deg[i];
    }
    Ok(out)
}

/// Relax (pose slide): moves each interior key toward the average
/// of its neighbors by `strength` (endpoints untouched).
pub fn pose_relax(
    keys: &[BoneKeyframe],
    bone: &str,
    strength: f32,
) -> Result<Vec<BoneKeyframe>, String> {
    if !(0.0..=1.0).contains(&strength) {
        return Err(format!("[CHECK] relax strength must be in 0..=1 (got {strength})"));
    }
    let track = bone_keys(keys, bone);
    if track.len() < 3 {
        return Ok(keys.to_vec());
    }
    let mut out = keys.to_vec();
    for w in track.windows(3) {
        let mid_time = w[1].time_s;
        let avg = lerp3(w[0].rotation_deg, w[2].rotation_deg, 0.5);
        if let Some(k) = out
            .iter_mut()
            .find(|k| k.bone == bone && (k.time_s - mid_time).abs() < 1e-6)
        {
            k.rotation_deg = lerp3(k.rotation_deg, avg, strength);
        }
    }
    Ok(out)
}

/// Blend to neighbor average at a time (pose slide): the key at
/// `at_time_s` moves toward the average of its immediate neighbors.
pub fn pose_blend_neighbors(
    keys: &[BoneKeyframe],
    bone: &str,
    at_time_s: f32,
    weight: f32,
) -> Result<Vec<BoneKeyframe>, String> {
    if !(0.0..=1.0).contains(&weight) {
        return Err(format!("[CHECK] blend weight must be in 0..=1 (got {weight})"));
    }
    let track = bone_keys(keys, bone);
    let pos = track
        .iter()
        .position(|k| (k.time_s - at_time_s).abs() < 1e-6)
        .ok_or_else(|| format!("[CHECK] no '{bone}' key at {at_time_s}"))?;
    if pos == 0 || pos + 1 >= track.len() {
        return Err(format!("[CHECK] '{bone}' key at {at_time_s} has no neighbor pair"));
    }
    let avg = lerp3(track[pos - 1].rotation_deg, track[pos + 1].rotation_deg, 0.5);
    let mut out = keys.to_vec();
    if let Some(k) = out
        .iter_mut()
        .find(|k| k.bone == bone && (k.time_s - at_time_s).abs() < 1e-6)
    {
        k.rotation_deg = lerp3(k.rotation_deg, avg, weight);
    }
    Ok(out)
}

/// Blend with Rest pose (pose slide): key rotation moves toward
/// `rest_deg` by `weight`.
pub fn pose_blend_to_rest(
    keys: &[BoneKeyframe],
    bone: &str,
    at_time_s: f32,
    weight: f32,
    rest_deg: [f32; 3],
) -> Result<Vec<BoneKeyframe>, String> {
    if !(0.0..=1.0).contains(&weight) {
        return Err(format!("[CHECK] blend weight must be in 0..=1 (got {weight})"));
    }
    let mut out = keys.to_vec();
    let key = out
        .iter_mut()
        .find(|k| k.bone == bone && (k.time_s - at_time_s).abs() < 1e-6)
        .ok_or_else(|| format!("[CHECK] no '{bone}' key at {at_time_s}"))?;
    key.rotation_deg = lerp3(key.rotation_deg, rest_deg, weight);
    Ok(out)
}

/// Propagate (pose slide): copies the pose at `source_time_s` onto
/// every `bone` key in `target_times` (inserting missing keys).
pub fn pose_propagate(
    keys: &[BoneKeyframe],
    bone: &str,
    source_time_s: f32,
    target_times: &[f32],
) -> Result<Vec<BoneKeyframe>, String> {
    let src = keys
        .iter()
        .find(|k| k.bone == bone && (k.time_s - source_time_s).abs() < 1e-6)
        .cloned()
        .ok_or_else(|| format!("[CHECK] no '{bone}' source key at {source_time_s}"))?;
    let mut out = keys.to_vec();
    for &t in target_times {
        if let Some(k) = out
            .iter_mut()
            .find(|k| k.bone == bone && (k.time_s - t).abs() < 1e-6)
        {
            k.rotation_deg = src.rotation_deg;
            k.position_offset = src.position_offset;
        } else {
            out.push(BoneKeyframe {
                bone: bone.to_string(),
                time_s: t,
                rotation_deg: src.rotation_deg,
                position_offset: src.position_offset,
                ease: src.ease.clone(),
            });
        }
    }
    Ok(out)
}

/// A copied pose for world-space copy/paste (K-WF9).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PoseClipboard {
    pub bone: String,
    pub rotation_deg: [f32; 3],
    #[serde(default)]
    pub position_offset: Option<[f32; 3]>,
}

/// Copies the pose at `at_time_s` (world-space copy).
pub fn copy_pose(keys: &[BoneKeyframe], bone: &str, at_time_s: f32) -> Result<PoseClipboard, String> {
    let k = keys
        .iter()
        .find(|k| k.bone == bone && (k.time_s - at_time_s).abs() < 1e-6)
        .ok_or_else(|| format!("[CHECK] no '{bone}' key at {at_time_s} to copy"))?;
    Ok(PoseClipboard {
        bone: bone.to_string(),
        rotation_deg: k.rotation_deg,
        position_offset: k.position_offset,
    })
}

/// Paste mode (K-WF9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasteMode {
    Replace,
    Add,
}

/// Pastes a clipboard pose at `at_time_s` (world-space paste):
/// Replace overwrites/inserts, Add adds rotation deltas onto an
/// existing key (inserting when absent).
pub fn paste_pose(
    keys: &[BoneKeyframe],
    clip: &PoseClipboard,
    at_time_s: f32,
    mode: PasteMode,
) -> Vec<BoneKeyframe> {
    let mut out = keys.to_vec();
    if let Some(k) = out
        .iter_mut()
        .find(|k| k.bone == clip.bone && (k.time_s - at_time_s).abs() < 1e-6)
    {
        match mode {
            PasteMode::Replace => {
                k.rotation_deg = clip.rotation_deg;
                k.position_offset = clip.position_offset;
            }
            PasteMode::Add => {
                for i in 0..3 {
                    k.rotation_deg[i] += clip.rotation_deg[i];
                }
            }
        }
    } else {
        out.push(BoneKeyframe {
            bone: clip.bone.clone(),
            time_s: at_time_s,
            rotation_deg: clip.rotation_deg,
            position_offset: clip.position_offset,
            ease: None,
        });
    }
    out
}

/// Motion-path report over sampled points (K-WF9 arc/spacing audit).
#[derive(Debug, Clone, PartialEq)]
pub struct MotionPathReport {
    pub points: Vec<[f32; 3]>,
    /// Distance between consecutive samples.
    pub spacing: Vec<f32>,
    pub total_length: f32,
}

pub fn motion_path(samples: &[[f32; 3]]) -> MotionPathReport {
    let mut spacing = Vec::new();
    let mut total = 0.0f32;
    for w in samples.windows(2) {
        let d = ((w[1][0] - w[0][0]).powi(2)
            + (w[1][1] - w[0][1]).powi(2)
            + (w[1][2] - w[0][2]).powi(2))
            .sqrt();
        spacing.push(d);
        total += d;
    }
    MotionPathReport {
        points: samples.to_vec(),
        spacing,
        total_length: total,
    }
}

/// Indices (`i` = segment i→i+1) whose spacing is below `min_spacing`
/// (density/penetration audit flags).
pub fn motion_path_tight_segments(report: &MotionPathReport, min_spacing: f32) -> Vec<usize> {
    report
        .spacing
        .iter()
        .enumerate()
        .filter(|(_, d)| **d < min_spacing)
        .map(|(i, _)| i)
        .collect()
}

/// Pose backup snapshot stack (K-WF9 polishing safety).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PoseBackup {
    pub label: String,
    pub keys: Vec<BoneKeyframe>,
}

/// LIFO pose backup stack.
#[derive(Debug, Clone, Default)]
pub struct PoseBackupStack {
    stack: Vec<PoseBackup>,
}

impl PoseBackupStack {
    pub fn push(&mut self, label: impl Into<String>, keys: &[BoneKeyframe]) {
        self.stack.push(PoseBackup {
            label: label.into(),
            keys: keys.to_vec(),
        });
    }

    pub fn pop_restore(&mut self) -> Option<Vec<BoneKeyframe>> {
        self.stack.pop().map(|b| b.keys)
    }

    pub fn peek_label(&self) -> Option<&str> {
        self.stack.last().map(|b| b.label.as_str())
    }

    pub fn len(&self) -> usize {
        self.stack.len()
    }

    pub fn is_empty(&self) -> bool {
        self.stack.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sk(t: f32, v: f32, i: InterpMode) -> ScalarKey {
        ScalarKey {
            time_s: t,
            value: v,
            interp: i,
        }
    }

    fn bk(bone: &str, t: f32, rx: f32) -> BoneKeyframe {
        BoneKeyframe {
            bone: bone.into(),
            time_s: t,
            rotation_deg: [rx, 0.0, 0.0],
            position_offset: None,
            ease: None,
        }
    }

    #[test]
    fn track_sampling_and_phase_conversion() {
        let constant = vec![sk(0.0, 0.0, InterpMode::Constant), sk(1.0, 10.0, InterpMode::Constant)];
        assert_eq!(sample_track(&constant, 0.9).unwrap(), 0.0);
        assert_eq!(phase_of_track(&constant), AnimationPhase::Blocking);
        let mut bez = constant.clone();
        assert_eq!(convert_constant_to_bezier(&mut bez), 2);
        // Smoothstep midpoint = average.
        assert!((sample_track(&bez, 0.5).unwrap() - 5.0).abs() < 1e-6);
        assert_eq!(phase_of_track(&bez), AnimationPhase::Polishing);
        let linear = vec![sk(0.0, 0.0, InterpMode::Linear), sk(2.0, 10.0, InterpMode::Linear)];
        assert!((sample_track(&linear, 1.0).unwrap() - 5.0).abs() < 1e-6);
        assert_eq!(phase_of_track(&linear), AnimationPhase::Splining);
        assert_eq!(convert_to_constant(&mut bez), 2);
        assert_eq!(phase_of_track(&bez), AnimationPhase::Blocking);
        // Phase gate: forward ok, backward [CHECK].
        assert!(validate_phase_transition(AnimationPhase::Blocking, AnimationPhase::Polishing).is_ok());
        assert!(validate_phase_transition(AnimationPhase::Polishing, AnimationPhase::Blocking).is_err());
        // Keying sets + autokey rules.
        assert_eq!(keying_set_channels("WholeCharacter").unwrap(), vec!["loc", "rot", "scale", "custom"]);
        assert!(keying_set_channels("Nope").is_err());
        assert!(!autokey_should_insert(false, AutoKeyMode::Normal, false));
        assert!(autokey_should_insert(true, AutoKeyMode::Normal, true));
        assert!(!autokey_should_insert(true, AutoKeyMode::Replace, true));
        assert!(autokey_should_insert(true, AutoKeyMode::Replace, false));
    }

    #[test]
    fn pose_slide_ops_exact() {
        let keys = vec![bk("spine", 0.0, 0.0), bk("spine", 2.0, 10.0), bk("spine", 4.0, 0.0)];
        // Breakdown at t=1 strength .5 -> rot 5 inserted.
        let out = pose_breakdown(&keys, "spine", 1.0, 0.5).unwrap();
        let mid = out.iter().find(|k| k.time_s == 1.0).unwrap();
        assert!((mid.rotation_deg[0] - 5.0).abs() < 1e-6);
        assert!(pose_breakdown(&keys, "spine", 0.0, 0.5).is_err(), "coincident rejected");
        assert!(pose_breakdown(&keys, "spine", 9.0, 0.5).is_err(), "outside rejected");
        assert!(pose_breakdown(&keys, "spine", 1.0, 2.0).is_err(), "strength range");
        // Push exact delta.
        let out = pose_push(&keys, "spine", 2.0, [3.0, 0.0, 0.0]).unwrap();
        assert_eq!(out.iter().find(|k| k.time_s == 2.0).unwrap().rotation_deg[0], 13.0);
        assert!(pose_push(&keys, "spine", 1.0, [1.0, 0.0, 0.0]).is_err());
        // Relax strength 1: middle -> avg(neighbors) = 0.
        let out = pose_relax(&keys, "spine", 1.0).unwrap();
        assert_eq!(out.iter().find(|k| k.time_s == 2.0).unwrap().rotation_deg[0], 0.0);
        // Blend neighbors / to rest.
        let out = pose_blend_neighbors(&keys, "spine", 2.0, 1.0).unwrap();
        assert_eq!(out.iter().find(|k| k.time_s == 2.0).unwrap().rotation_deg[0], 0.0);
        let out = pose_blend_to_rest(&keys, "spine", 2.0, 0.5, [0.0, 0.0, 0.0]).unwrap();
        assert_eq!(out.iter().find(|k| k.time_s == 2.0).unwrap().rotation_deg[0], 5.0);
        // Propagate source pose to targets (insert + overwrite).
        let out = pose_propagate(&keys, "spine", 2.0, &[3.0, 4.0]).unwrap();
        assert_eq!(out.iter().find(|k| k.time_s == 3.0).unwrap().rotation_deg[0], 10.0);
        assert_eq!(out.iter().find(|k| k.time_s == 4.0).unwrap().rotation_deg[0], 10.0);
        assert!(pose_propagate(&keys, "spine", 9.0, &[1.0]).is_err());
    }

    #[test]
    fn clipboard_motion_path_and_backup() {
        let keys = vec![bk("spine", 0.0, 4.0), bk("spine", 1.0, 8.0)];
        let clip = copy_pose(&keys, "spine", 0.0).unwrap();
        let replaced = paste_pose(&keys, &clip, 1.0, PasteMode::Replace);
        assert_eq!(replaced.iter().find(|k| k.time_s == 1.0).unwrap().rotation_deg[0], 4.0);
        let added = paste_pose(&keys, &clip, 1.0, PasteMode::Add);
        assert_eq!(added.iter().find(|k| k.time_s == 1.0).unwrap().rotation_deg[0], 12.0);
        let inserted = paste_pose(&keys, &clip, 2.0, PasteMode::Replace);
        assert!(inserted.iter().any(|k| k.time_s == 2.0));
        assert!(copy_pose(&keys, "spine", 9.0).is_err());

        let report = motion_path(&[[0.0, 0.0, 0.0], [3.0, 0.0, 0.0], [3.0, 4.0, 0.0]]);
        assert_eq!(report.total_length, 7.0);
        assert_eq!(report.spacing, vec![3.0, 4.0]);
        assert_eq!(motion_path_tight_segments(&report, 3.5), vec![0]);

        let mut stack = PoseBackupStack::default();
        stack.push("before-polish", &keys);
        stack.push("v2", &paste_pose(&keys, &clip, 1.0, PasteMode::Replace));
        assert_eq!(stack.peek_label(), Some("v2"));
        let restored = stack.pop_restore().unwrap();
        assert_eq!(restored.iter().find(|k| k.time_s == 1.0).unwrap().rotation_deg[0], 4.0);
        assert_eq!(stack.len(), 1);
    }
}
