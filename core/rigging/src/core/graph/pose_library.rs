//! Pose library & breakdown tools (kernel parity K-RIG21): named pose
//! assets captured from `RigSkeleton` local channels, blending between
//! poses, mirroring across sides, and time-based library sampling
//! (auto-breakdown interpolation between timed library poses).

use crate::core::graph::skeleton::{flip_side_name, RigSkeleton};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One bone's local pose channels in a pose asset.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PoseBoneTransform {
    pub pos: Vec3,
    pub rot: Quat,
    pub scale: Vec3,
}

/// A named pose snapshot (optionally timed for library sampling).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PoseAsset {
    pub name: String,
    pub bones: BTreeMap<String, PoseBoneTransform>,
    /// Optional library time for breakdown sampling.
    #[serde(default)]
    pub time: Option<f32>,
}

/// Captures the current local pose of `bones` (all bones when `None`)
/// from `skel` into a named asset.
pub fn capture_pose(skel: &RigSkeleton, name: impl Into<String>, bones: Option<&[String]>) -> PoseAsset {
    let names: Vec<String> = match bones {
        Some(list) => list.to_vec(),
        None => skel.bones.keys().cloned().collect(),
    };
    let mut map = BTreeMap::new();
    for id in names {
        if let Some(b) = skel.bones.get(&id) {
            map.insert(
                id,
                PoseBoneTransform {
                    pos: b.local_pos,
                    rot: b.local_rotation(),
                    scale: b.scale,
                },
            );
        }
    }
    PoseAsset {
        name: name.into(),
        bones: map,
        time: None,
    }
}

/// Applies `asset` onto `skel` blended by `blend` (`-1.0..=1.0`:
/// `0` = keep current pose, `1` = full pose, `-1` = subtract/opposite delta
/// matching Blender `pose_lib_2.cc`). Bones missing from the skeleton are skipped.
/// Returns the number of bones applied.
pub fn apply_pose_asset(skel: &mut RigSkeleton, asset: &PoseAsset, blend: f32) -> usize {
    let t = blend.clamp(-1.0, 1.0);
    let mut applied = 0usize;
    for (id, pose) in &asset.bones {
        if let Some(b) = skel.bones.get_mut(id) {
            b.local_pos = b.local_pos + (pose.pos - b.local_pos) * t;
            b.scale = b.scale + (pose.scale - b.scale) * t;
            let cur_rot = b.local_rotation();
            let delta = (cur_rot.inverse() * pose.rot).normalize();
            let (axis, angle) = delta.to_axis_angle();
            let signed = if angle > std::f32::consts::PI {
                angle - std::f32::consts::TAU
            } else {
                angle
            };
            let next_rot = (cur_rot * Quat::from_axis_angle(axis, signed * t)).normalize();
            b.set_local_rotation(next_rot);
            applied += 1;
        }
    }
    applied
}

/// Blends two pose assets (union of bones; missing side falls back to the
/// other side's transform) producing a breakdown pose at `t`.
pub fn blend_pose_assets(a: &PoseAsset, b: &PoseAsset, t: f32) -> PoseAsset {
    let t = t.clamp(0.0, 1.0);
    let mut bones: BTreeMap<String, PoseBoneTransform> = BTreeMap::new();
    let mut keys: std::collections::BTreeSet<&String> = Default::default();
    keys.extend(a.bones.keys());
    keys.extend(b.bones.keys());
    for key in keys {
        let pa = a.bones.get(key).copied();
        let pb = b.bones.get(key).copied();
        let blended = match (pa, pb) {
            (Some(x), Some(y)) => PoseBoneTransform {
                pos: x.pos.lerp(y.pos, t),
                rot: x.rot.slerp(y.rot, t),
                scale: x.scale.lerp(y.scale, t),
            },
            (Some(x), None) => x,
            (None, Some(y)) => y,
            (None, None) => continue,
        };
        bones.insert(key.clone(), blended);
    }
    PoseAsset {
        name: format!("{}→{}", a.name, b.name),
        bones,
        time: match (a.time, b.time) {
            (Some(ta), Some(tb)) => Some(ta + (tb - ta) * t),
            (Some(ta), None) => Some(ta),
            (None, Some(tb)) => Some(tb),
            (None, None) => None,
        },
    }
}

/// Mirrors a pose asset to the opposite side across `axis` ('x' default):
/// bone names flip via [`flip_side_name`], positions mirror on the axis,
/// rotations conjugate by the reflection (`(x,-y,-z,w)` for X-mirror).
pub fn mirror_pose_asset(asset: &PoseAsset, new_name: impl Into<String>, axis: char) -> PoseAsset {
    let axis = axis.to_ascii_lowercase();
    let mirror_pos = |p: Vec3| -> Vec3 {
        match axis {
            'x' => Vec3::new(-p.x, p.y, p.z),
            'y' => Vec3::new(p.x, -p.y, p.z),
            _ => Vec3::new(p.x, p.y, -p.z),
        }
    };
    let mirror_rot = |q: Quat| -> Quat {
        // Reflection conjugation: axis mirrored, angle negated.
        let (x, y, z, w) = (q.x, q.y, q.z, q.w);
        let (x, y, z) = match axis {
            'x' => (x, -y, -z),
            'y' => (-x, y, -z),
            _ => (-x, -y, z),
        };
        Quat::from_xyzw(x, y, z, w).normalize()
    };
    let mut bones = BTreeMap::new();
    for (id, pose) in &asset.bones {
        let new_id = flip_side_name(id, true).unwrap_or_else(|| id.clone());
        bones.insert(
            new_id,
            PoseBoneTransform {
                pos: mirror_pos(pose.pos),
                rot: mirror_rot(pose.rot),
                scale: pose.scale,
            },
        );
    }
    PoseAsset {
        name: new_name.into(),
        bones,
        time: asset.time,
    }
}

/// Named collection of pose assets with timed breakdown sampling.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PoseLibrary {
    pub poses: BTreeMap<String, PoseAsset>,
}

impl PoseLibrary {
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts (or replaces) a pose by name. Returns true when replaced.
    pub fn insert(&mut self, asset: PoseAsset) -> bool {
        self.poses.insert(asset.name.clone(), asset).is_some()
    }

    pub fn remove(&mut self, name: &str) -> bool {
        self.poses.remove(name).is_some()
    }

    pub fn names(&self) -> Vec<String> {
        self.poses.keys().cloned().collect()
    }

    /// Auto-breakdown sampling: interpolates between the nearest timed
    /// poses bracketing `time` (clamped to the ends). `None` when no
    /// timed poses exist.
    pub fn sample_at(&self, time: f32) -> Option<PoseAsset> {
        let mut timed: Vec<&PoseAsset> = self
            .poses
            .values()
            .filter(|p| p.time.is_some())
            .collect();
        if timed.is_empty() {
            return None;
        }
        timed.sort_by(|a, b| a.time.unwrap().total_cmp(&b.time.unwrap()));
        if time <= timed.first().unwrap().time.unwrap() {
            return Some((*timed.first().unwrap()).clone());
        }
        let last = timed.last().unwrap();
        if time >= last.time.unwrap() {
            return Some((*last).clone());
        }
        for w in timed.windows(2) {
            let (a, b) = (w[0], w[1]);
            let (ta, tb) = (a.time.unwrap(), b.time.unwrap());
            if time >= ta && time <= tb {
                let t = if (tb - ta).abs() > 1e-9 {
                    ((time - ta) / (tb - ta)).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                return Some(blend_pose_assets(a, b, t));
            }
        }
        Some((*timed.last().unwrap()).clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::graph::skeleton::RigBone;

    fn two_bone() -> RigSkeleton {
        let mut skel = RigSkeleton::new();
        skel.add_bone(RigBone::new("a", None, Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0)))
            .unwrap();
        skel.add_bone(RigBone::new(
            "b",
            Some("a".into()),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
        ))
        .unwrap();
        skel
    }

    fn quat_angle(q: Quat) -> f32 {
        2.0 * q.w.clamp(-1.0, 1.0).acos()
    }

    #[test]
    fn capture_apply_and_blend_roundtrip() {
        let mut skel = two_bone();
        skel.bones.get_mut("b").unwrap().local_rot =
            Quat::from_axis_angle(Vec3::Z, 0.8);
        skel.bones.get_mut("b").unwrap().local_pos = Vec3::new(0.1, 0.0, 0.0);
        let asset = capture_pose(&skel, "bent", None);
        assert_eq!(asset.bones.len(), 2);
        // Reset and re-apply fully.
        skel.bones.get_mut("b").unwrap().set_local_rotation(Quat::IDENTITY);
        skel.bones.get_mut("b").unwrap().local_pos = Vec3::ZERO;
        assert_eq!(apply_pose_asset(&mut skel, &asset, 1.0), 2);
        assert!((quat_angle(skel.bones["b"].local_rotation()) - 0.8).abs() < 1e-5);
        assert_eq!(skel.bones["b"].local_pos, Vec3::new(0.1, 0.0, 0.0));
        // Half blend: slerp halfway back toward identity.
        skel.bones.get_mut("b").unwrap().set_local_rotation(Quat::IDENTITY);
        apply_pose_asset(&mut skel, &asset, 0.5);
        assert!((quat_angle(skel.bones["b"].local_rotation()) - 0.4).abs() < 1e-4);
        // Filtered capture.
        let partial = capture_pose(&skel, "only_b", Some(&["b".to_string()]));
        assert_eq!(partial.bones.len(), 1);
        assert!(partial.bones.contains_key("b"));
    }

    #[test]
    fn mirror_pose_flips_names_and_transforms() {
        let mut asset = PoseAsset {
            name: "wave_l".into(),
            bones: BTreeMap::new(),
            time: Some(2.0),
        };
        asset.bones.insert(
            "arm.L".into(),
            PoseBoneTransform {
                pos: Vec3::new(1.0, 2.0, 3.0),
                rot: Quat::from_axis_angle(Vec3::Z, 30f32.to_radians()),
                scale: Vec3::ONE,
            },
        );
        let mirrored = mirror_pose_asset(&asset, "wave_r", 'x');
        assert!(mirrored.bones.contains_key("arm.R"));
        let p = mirrored.bones["arm.R"];
        assert_eq!(p.pos, Vec3::new(-1.0, 2.0, 3.0));
        // RotZ(+30) mirrored across X -> RotZ(-30).
        let kicked = p.rot * Vec3::X;
        let expect = Vec3::new(30f32.to_radians().cos(), -30f32.to_radians().sin(), 0.0);
        assert!((kicked - expect).length() < 1e-5, "mirrored rot {kicked:?} vs {expect:?}");
        assert_eq!(mirrored.time, Some(2.0));
    }

    #[test]
    fn library_sampling_breakdown() {
        let mut lib = PoseLibrary::new();
        let mut a = PoseAsset {
            name: "start".into(),
            bones: BTreeMap::new(),
            time: Some(0.0),
        };
        a.bones.insert(
            "b".into(),
            PoseBoneTransform {
                pos: Vec3::ZERO,
                rot: Quat::IDENTITY,
                scale: Vec3::ONE,
            },
        );
        let mut b = a.clone();
        b.name = "end".into();
        b.time = Some(10.0);
        b.bones.get_mut("b").unwrap().rot =
            Quat::from_axis_angle(Vec3::Z, std::f32::consts::FRAC_PI_2);
        assert!(!lib.insert(a.clone()));
        assert!(!lib.insert(b));
        assert!(lib.insert(a), "re-insert replaces");
        assert_eq!(lib.names(), vec!["end".to_string(), "start".to_string()]);
        let mid = lib.sample_at(5.0).unwrap();
        let q = mid.bones["b"].rot;
        assert!((quat_angle(q) - std::f32::consts::FRAC_PI_4).abs() < 1e-4, "mid angle {}", quat_angle(q));
        assert_eq!(mid.time, Some(5.0));
        // Clamps at both ends.
        assert_eq!(lib.sample_at(-3.0).unwrap().time, Some(0.0));
        assert_eq!(lib.sample_at(99.0).unwrap().time, Some(10.0));
        // Empty library -> None.
        assert!(PoseLibrary::new().sample_at(0.0).is_none());
        assert!(lib.remove("start"));
        assert!(!lib.remove("start"));
    }

    #[test]
    fn rig08_apply_pose_asset_negative_blend() {
        let mut skel = RigSkeleton::new();
        skel.add_bone(crate::core::graph::skeleton::RigBone::new(
            "b",
            None,
            Vec3::ZERO,
            Vec3::Y,
        ))
        .unwrap();
        let mut target = capture_pose(&skel, "pos", None);
        target.bones.get_mut("b").unwrap().pos = Vec3::new(1.0, 0.0, 0.0);
        target.bones.get_mut("b").unwrap().rot =
            Quat::from_axis_angle(Vec3::Z, 30f32.to_radians());
        assert_eq!(apply_pose_asset(&mut skel, &target, -0.5), 1);
        assert!((skel.bones["b"].local_pos.x + 0.5).abs() < 1e-5);
        let kicked = skel.bones["b"].local_rotation() * Vec3::X;
        let expect = Vec3::new((-15f32).to_radians().cos(), (-15f32).to_radians().sin(), 0.0);
        assert!((kicked - expect).length() < 1e-5, "neg blend rot {kicked:?} vs {expect:?}");
    }
}
