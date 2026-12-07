//! Global Multi-Frame Union-AABB Camera Fit (Pilar 3.1).
//!
//! Samples actor poses across a camera beat `[t_start, t_end]`, accumulates a unified
//! world-space axis-aligned bounding box (`WorldAabb`), and solves a fixed, jitter-free
//! `Camera3D` distance via exact 8-corner frustum projection with configurable margin.

use crate::camera::Camera3D;
use crate::skeleton::{BoneId, WorldSkeleton};
use glam::Vec3;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldAabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl WorldAabb {
    pub fn empty() -> Self {
        Self {
            min: Vec3::splat(f32::INFINITY),
            max: Vec3::splat(f32::NEG_INFINITY),
        }
    }

    pub fn from_min_max(min: Vec3, max: Vec3) -> Self {
        Self { min, max }
    }

    pub fn is_valid(&self) -> bool {
        self.min.is_finite()
            && self.max.is_finite()
            && self.min.x <= self.max.x
            && self.min.y <= self.max.y
            && self.min.z <= self.max.z
    }

    pub fn include_point(&mut self, p: Vec3) {
        if !p.is_finite() {
            return;
        }
        self.min = self.min.min(p);
        self.max = self.max.max(p);
    }

    pub fn include_sphere(&mut self, center: Vec3, radius: f32) {
        if !center.is_finite() || !radius.is_finite() {
            return;
        }
        let r = Vec3::splat(radius.max(0.0));
        self.include_point(center - r);
        self.include_point(center + r);
    }

    pub fn merge(&mut self, other: WorldAabb) {
        if !other.is_valid() {
            return;
        }
        self.include_point(other.min);
        self.include_point(other.max);
    }

    pub fn center(&self) -> Vec3 {
        if !self.is_valid() {
            return Vec3::new(0.0, 0.85, 0.0);
        }
        (self.min + self.max) * 0.5
    }

    pub fn size(&self) -> Vec3 {
        if !self.is_valid() {
            return Vec3::ZERO;
        }
        (self.max - self.min).max(Vec3::ZERO)
    }

    pub fn corners(&self) -> [Vec3; 8] {
        let a = if self.is_valid() {
            self.min
        } else {
            Vec3::ZERO
        };
        let b = if self.is_valid() {
            self.max
        } else {
            Vec3::new(0.5, 1.7, 0.5)
        };
        [
            Vec3::new(a.x, a.y, a.z),
            Vec3::new(b.x, a.y, a.z),
            Vec3::new(a.x, b.y, a.z),
            Vec3::new(b.x, b.y, a.z),
            Vec3::new(a.x, a.y, b.z),
            Vec3::new(b.x, a.y, b.z),
            Vec3::new(a.x, b.y, b.z),
            Vec3::new(b.x, b.y, b.z),
        ]
    }
}

/// Accumulates joint capsule bounding spheres from a solved `WorldSkeleton` into `aabb`.
/// When `actor_height_m` is known (e.g., from `LoadedGltfModel::rest_height_m`), the top of head
/// and padding scale cleanly with the true visual silhouette height.
pub fn accumulate_skeleton_aabb(
    skel: &WorldSkeleton,
    scale: f32,
    actor_height_m: Option<f32>,
    aabb: &mut WorldAabb,
) {
    let s = scale.max(0.1);
    let height_mul = actor_height_m
        .map(|h| (h / 1.65).clamp(0.4, 2.5))
        .unwrap_or(1.0);
    for &bid in &BoneId::ALL {
        let pos = skel.bone_pos(bid);
        let radius = match bid {
            BoneId::Head => 0.22 * s * height_mul,
            BoneId::Pelvis | BoneId::SpineLower | BoneId::SpineUpper => 0.17 * s * height_mul,
            BoneId::HandL
            | BoneId::HandR
            | BoneId::FootL
            | BoneId::FootR
            | BoneId::ToeL
            | BoneId::ToeR => 0.09 * s * height_mul,
            _ => 0.12 * s * height_mul,
        };
        aabb.include_sphere(pos, radius);
    }
}

/// Computes camera right/up/forward basis from yaw & pitch angles in degrees.
/// Convention matches `camera.rs`: at `(yaw=0, pitch=0)`, the camera sits on `+Z`
/// looking toward `-Z` (`target`), with `right = +X` and `up = +Y`.
pub fn camera_basis_from_yaw_pitch(yaw_deg: f32, pitch_deg: f32) -> (Vec3, Vec3, Vec3) {
    let yaw = yaw_deg.to_radians();
    let pitch = pitch_deg.clamp(-75.0, 75.0).to_radians();
    let offset_dir = Vec3::new(
        pitch.cos() * yaw.sin(),
        pitch.sin(),
        pitch.cos() * yaw.cos(),
    )
    .normalize_or_zero();
    let fwd = if offset_dir.length_squared() > 1e-6 {
        -offset_dir
    } else {
        Vec3::NEG_Z
    };
    let mut right = fwd.cross(Vec3::Y);
    if right.length_squared() < 1e-6 {
        right = Vec3::X;
    } else {
        right = right.normalize();
    }
    let up = right.cross(fwd).normalize();
    (right, up, fwd)
}

/// Solves the minimum deterministic distance that fits all 8 corners of `aabb`
/// inside `(1 - margin)` of the camera frustum over both vertical and horizontal axes.
pub fn solve_union_fit_camera(
    aabb: WorldAabb,
    yaw_deg: f32,
    pitch_deg: f32,
    fov_deg: f32,
    aspect: f32,
    margin: f32,
    roll_deg: f32,
) -> Camera3D {
    let safe_aabb = if aabb.is_valid() {
        aabb
    } else {
        WorldAabb::from_min_max(Vec3::new(-0.4, 0.0, -0.4), Vec3::new(0.4, 1.7, 0.4))
    };
    let center = safe_aabb.center();
    let (right, up, fwd) = camera_basis_from_yaw_pitch(yaw_deg, pitch_deg);
    let m = margin.clamp(0.0, 0.40);
    let fov = fov_deg.clamp(12.0, 110.0);
    let tan_y = (fov.to_radians() * 0.5).tan().max(1e-4);
    let tan_x = (tan_y * aspect.max(0.1)).max(1e-4);
    let avail = (1.0 - m).max(0.2);

    let mut req_dist = 0.6f32;
    for corner in safe_aabb.corners() {
        let p = corner - center;
        let along_f = p.dot(fwd);
        let dv = p.dot(up).abs() / (avail * tan_y) - along_f;
        let dh = p.dot(right).abs() / (avail * tan_x) - along_f;
        req_dist = req_dist.max(dv).max(dh);
    }
    let dist = req_dist.clamp(0.6, 80.0);
    Camera3D {
        eye: center - fwd * dist,
        target: center,
        up: Vec3::Y,
        fov_deg: fov,
        roll_deg,
        near: 0.05,
        far: (dist * 4.0).max(120.0),
        ortho_height: None,
    }
}

/// Solves a locked orthographic turnaround camera around `aabb`'s vertical center axis across
/// `frame_count` yaw angles, returning a uniform `ortho_height` and safe camera distance with
/// zero perspective foot/height drift across the full 360-degree turntable.
pub fn solve_ortho_turnaround_camera(
    aabb: WorldAabb,
    yaw_deg: f32,
    pitch_deg: f32,
    aspect: f32,
    margin: f32,
    frame_count: usize,
) -> Camera3D {
    let safe_aabb = if aabb.is_valid() {
        aabb
    } else {
        WorldAabb::from_min_max(Vec3::new(-0.4, 0.0, -0.4), Vec3::new(0.4, 1.7, 0.4))
    };
    let center = safe_aabb.center();
    let m = margin.clamp(0.0, 0.40);
    let safe_aspect = aspect.max(0.1);
    let avail = (1.0 - m).max(0.2);
    let steps = frame_count.clamp(4, 64);

    let mut max_half_v = 0.2f32;
    let mut max_half_h = 0.2f32;
    for k in 0..steps {
        let ang = (k as f32) * (360.0 / steps as f32);
        let (right_k, up_k, _fwd_k) = camera_basis_from_yaw_pitch(ang, pitch_deg);
        for corner in safe_aabb.corners() {
            let p = corner - center;
            max_half_v = max_half_v.max(p.dot(up_k).abs());
            max_half_h = max_half_h.max(p.dot(right_k).abs());
        }
    }
    let ortho_height = ((max_half_v.max(max_half_h / safe_aspect)) * 2.0 / avail).max(0.25);
    let (_right, _up, fwd) = camera_basis_from_yaw_pitch(yaw_deg, pitch_deg);
    let radius = (safe_aabb.max - safe_aabb.min).length().max(1.0);
    let dist = (radius * 3.0 + 2.0).clamp(2.0, 60.0);
    Camera3D {
        eye: center - fwd * dist,
        target: center,
        up: Vec3::Y,
        fov_deg: 28.0,
        roll_deg: 0.0,
        near: 0.05,
        far: (dist * 4.0).max(120.0),
        ortho_height: Some(ortho_height),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::{RigProportions, SkeletonPose};

    #[test]
    fn union_fit_keeps_all_8_aabb_corners_inside_margin_ndc_bounds() {
        let mut aabb = WorldAabb::empty();
        // Simulate jumping + traveling character spanning wide X/Y/Z
        for step in 0..=12 {
            let u = step as f32 / 12.0;
            let mut pose = SkeletonPose::default();
            pose.root_pos = Vec3::new(
                -1.2 + 2.4 * u,
                (u * std::f32::consts::PI).sin() * 0.65,
                0.4 * (u - 0.5),
            );
            let skel = WorldSkeleton::solve(&pose, RigProportions::anime_hero(), 1.0);
            accumulate_skeleton_aabb(&skel, 1.0, None, &mut aabb);
        }

        for &(aspect, margin, yaw, pitch) in &[
            (16.0 / 9.0, 0.08, 22.0, 10.0),
            (9.0 / 16.0, 0.12, -35.0, 15.0),
            (1.0, 0.20, 90.0, 5.0),
        ] {
            let cam = solve_union_fit_camera(aabb, yaw, pitch, 38.0, aspect, margin, 0.0);
            let vp = cam.view_proj(aspect);
            let limit = 1.0 - margin + 1e-3;
            for corner in aabb.corners() {
                let clip = vp * corner.extend(1.0);
                assert!(clip.w > 0.0, "corner must lie strictly in front of camera");
                let ndc_x = (clip.x / clip.w).abs();
                let ndc_y = (clip.y / clip.w).abs();
                assert!(
                    ndc_x <= limit && ndc_y <= limit,
                    "aspect={aspect} margin={margin}: NDC ({ndc_x:.4}, {ndc_y:.4}) exceeds limit {limit:.4}"
                );
            }
        }
    }
}
