//! Bone-derived body collision proxies (`BodySphereCollider`, `BodyCapsuleCollider`).
//!
//! Owned by `rig-core` (not `aetheria-engine`) so cloth/secondary-physics solvers derive
//! collision spheres (Forma Z-up) and capsules (Studio Y-up) straight from evaluated skeleton poses.

use crate::core::skeleton::BoneWorldPose;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Bone-aligned body collision sphere in Forma Z-up meters.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BodySphereCollider {
    pub center: [f32; 3],
    pub radius: f32,
}

/// Bone-aligned body collision capsule in Y-up meters.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BodyCapsuleCollider {
    pub a: [f32; 3],
    pub b: [f32; 3],
    pub radius: f32,
}

const STANDARD_BONE_COLLIDER_RADII: &[(&str, f32)] = &[
    ("pelvis", 0.115),
    ("chest", 0.125),
    ("head", 0.12),
    ("thigh_l", 0.085),
    ("thigh_r", 0.085),
    ("arm_l", 0.065),
    ("arm_r", 0.065),
];

/// Derives Forma Z-up sphere colliders along active character bones so XPBD cloth cannot penetrate the body.
pub fn compute_body_sphere_colliders_zup(
    poses: &BTreeMap<String, BoneWorldPose>,
) -> Vec<BodySphereCollider> {
    let mut out = Vec::with_capacity(STANDARD_BONE_COLLIDER_RADII.len() * 2);
    for &(bone, radius) in STANDARD_BONE_COLLIDER_RADII {
        if let Some(p) = poses.get(bone) {
            let mid = p.world_head.lerp(p.world_tail, 0.5);
            out.push(BodySphereCollider {
                center: mid.to_array(),
                radius,
            });
            if bone == "chest" || bone == "pelvis" {
                let upper = p.world_head.lerp(p.world_tail, 0.8);
                out.push(BodySphereCollider {
                    center: upper.to_array(),
                    radius: radius * 0.92,
                });
            }
        }
    }
    out
}

#[inline]
fn z_up_vec3_to_y_up(v: Vec3) -> [f32; 3] {
    [v.x, v.z, -v.y]
}

/// Derives Y-up collision capsules along evaluated bones for secondary cloth/physics adapters.
pub fn compute_body_capsules_yup(
    poses: &BTreeMap<String, BoneWorldPose>,
) -> Vec<BodyCapsuleCollider> {
    let mut out = Vec::with_capacity(STANDARD_BONE_COLLIDER_RADII.len());
    for &(bone, radius) in STANDARD_BONE_COLLIDER_RADII {
        if let Some(p) = poses.get(bone) {
            out.push(BodyCapsuleCollider {
                a: z_up_vec3_to_y_up(p.world_head),
                b: z_up_vec3_to_y_up(p.world_tail),
                radius,
            });
        }
    }
    out
}
