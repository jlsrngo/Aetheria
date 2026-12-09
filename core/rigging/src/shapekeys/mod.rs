//! Facial Shape Keys & Pose-Driven Corrective Blendshapes (`rigging::shapekeys`).
//!
//! Mirrors Blender's Shape Keys (`blenkernel/key.cc`):
//! - Sparse additive vertex displacement targets (`ShapeKeyDelta`) over rest geometry
//! - RMS / phoneme viseme mapping for speech lip-sync synchronized with `core/audio/`
//! - Pose-driven corrective rules that activate smoothly as a bone bends past a rest threshold

use glam::Quat;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Sparse per-vertex offset entry for one blendshape target.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShapeKeyDelta {
    pub vertex_index: usize,
    pub offset: [f32; 3],
}

/// Named morph / blendshape target with normalized weight in `0.0..=1.0`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShapeKeyTarget {
    pub name: String,
    #[serde(default)]
    pub weight: f32,
    pub deltas: Vec<ShapeKeyDelta>,
}

/// Automatic pose-driven corrective rule linking a joint's angular deflection to a shape key weight.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PoseCorrectiveDriver {
    pub shape_key: String,
    pub bone_name: String,
    pub start_angle_deg: f32,
    pub full_angle_deg: f32,
}

/// Collection of blendshape targets + pose-driven corrective drivers for one mesh entity.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShapeKeyBank {
    pub targets: BTreeMap<String, ShapeKeyTarget>,
    #[serde(default)]
    pub pose_drivers: Vec<PoseCorrectiveDriver>,
}

impl ShapeKeyBank {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert_target(&mut self, name: impl Into<String>, deltas: Vec<ShapeKeyDelta>) {
        let key = name.into();
        self.targets.insert(
            key.clone(),
            ShapeKeyTarget {
                name: key,
                weight: 0.0,
                deltas,
            },
        );
    }

    pub fn set_weight(&mut self, name: &str, weight: f32) -> bool {
        if let Some(t) = self.targets.get_mut(name) {
            t.weight = weight.clamp(0.0, 1.0);
            true
        } else {
            false
        }
    }

    /// Updates corrective shape key weights from live joint rotations (`bone -> local_rot`).
    pub fn evaluate_pose_drivers(&mut self, bone_rots: &BTreeMap<String, Quat>) {
        for drv in &self.pose_drivers {
            let Some(&q) = bone_rots.get(&drv.bone_name) else {
                continue;
            };
            let (_, angle_rad) = q.normalize().to_axis_angle();
            let angle_deg = angle_rad.to_degrees().abs();
            let span = (drv.full_angle_deg - drv.start_angle_deg).abs().max(1e-3);
            let w = ((angle_deg - drv.start_angle_deg) / span).clamp(0.0, 1.0);
            if let Some(target) = self.targets.get_mut(&drv.shape_key) {
                target.weight = w;
            }
        }
    }

    /// Drives standard lip-sync facial shape keys (`jaw_open`, `mouth_wide`, `smile`)
    /// directly from a normalized audio RMS envelope `[0..1]`.
    pub fn apply_lipsync_rms(&mut self, rms: f32, smile_bias: f32) {
        let lvl = rms.clamp(0.0, 1.0);
        let smooth = lvl * lvl * (3.0 - 2.0 * lvl);
        let _ = self.set_weight("jaw_open", smooth);
        let _ = self.set_weight("mouth_wide", (smooth * 0.65).clamp(0.0, 1.0));
        let _ = self.set_weight("smile", smile_bias.clamp(0.0, 1.0));
    }

    /// Accumulates weighted shape-key displacements in-place over deformed or rest vertex positions.
    pub fn apply_in_place(&self, positions: &mut [[f32; 3]]) {
        for target in self.targets.values() {
            let w = target.weight.clamp(0.0, 1.0);
            if w <= 1e-6 {
                continue;
            }
            for d in &target.deltas {
                if let Some(v) = positions.get_mut(d.vertex_index) {
                    v[0] += d.offset[0] * w;
                    v[1] += d.offset[1] * w;
                    v[2] += d.offset[2] * w;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapekeys_drive_lipsync_and_pose_correctives_deterministically() {
        let mut bank = ShapeKeyBank::new();
        bank.insert_target(
            "jaw_open",
            vec![ShapeKeyDelta {
                vertex_index: 0,
                offset: [0.0, 0.0, -0.04],
            }],
        );
        bank.insert_target(
            "elbow_bulge",
            vec![ShapeKeyDelta {
                vertex_index: 1,
                offset: [0.0, 0.02, 0.0],
            }],
        );
        bank.pose_drivers.push(PoseCorrectiveDriver {
            shape_key: "elbow_bulge".into(),
            bone_name: "forearm_l".into(),
            start_angle_deg: 20.0,
            full_angle_deg: 110.0,
        });

        bank.apply_lipsync_rms(0.5, 0.0);
        let mut rots = BTreeMap::new();
        rots.insert(
            "forearm_l".to_string(),
            Quat::from_rotation_x(65.0_f32.to_radians()),
        );
        bank.evaluate_pose_drivers(&rots);

        let mut verts = vec![[0.0, 0.0, 1.5], [0.2, 0.0, 1.1]];
        bank.apply_in_place(&mut verts);
        assert!(verts[0][2] < 1.49, "jaw_open must displace mouth/jaw vertex");
        assert!(
            verts[1][1] > 0.008,
            "elbow corrective must preserve joint volume at 65 deg bend"
        );
    }
}
