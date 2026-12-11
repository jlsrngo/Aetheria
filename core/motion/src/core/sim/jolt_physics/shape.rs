//! `JoltShape` hierarchy: AABB and local inverse-inertia derivation.
use glam::{Mat3, Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Collision shape primitives mirroring `JPH::Shape` hierarchy (including Forma `TriangleMesh`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum JoltShape {
    Sphere {
        radius: f32,
    },
    Box {
        half_extents: Vec3,
    },
    Capsule {
        half_height: f32,
        radius: f32,
    },
    Plane {
        normal: Vec3,
        offset: f32,
    },
    TriangleMesh {
        tris: Vec<[Vec3; 3]>,
        aabb_min: Vec3,
        aabb_max: Vec3,
    },
}

impl JoltShape {
    pub fn world_aabb(&self, pos: Vec3, rot: Quat) -> (Vec3, Vec3) {
        match self {
            JoltShape::Sphere { radius } => {
                let r = Vec3::splat(radius.max(1e-4));
                (pos - r, pos + r)
            }
            JoltShape::Box { half_extents } => {
                let m = Mat3::from_quat(rot);
                let abs_x = m.x_axis.abs();
                let abs_y = m.y_axis.abs();
                let abs_z = m.z_axis.abs();
                let he = half_extents.max(Vec3::splat(1e-4));
                let ext = Vec3::new(
                    abs_x.x * he.x + abs_y.x * he.y + abs_z.x * he.z,
                    abs_x.y * he.x + abs_y.y * he.y + abs_z.y * he.z,
                    abs_x.z * he.x + abs_y.z * he.y + abs_z.z * he.z,
                );
                (pos - ext, pos + ext)
            }
            JoltShape::Capsule {
                half_height,
                radius,
            } => {
                let axis = (rot * Vec3::Y) * half_height.max(0.0);
                let a = pos + axis;
                let b = pos - axis;
                let r = Vec3::splat(radius.max(1e-4));
                (a.min(b) - r, a.max(b) + r)
            }
            JoltShape::Plane { .. } => (Vec3::splat(-1e5), Vec3::splat(1e5)),
            JoltShape::TriangleMesh {
                aabb_min, aabb_max, ..
            } => {
                let center = (*aabb_min + *aabb_max) * 0.5;
                let half = ((*aabb_max - *aabb_min) * 0.5).max(Vec3::splat(1e-3));
                let m = Mat3::from_quat(rot);
                let abs_x = m.x_axis.abs();
                let abs_y = m.y_axis.abs();
                let abs_z = m.z_axis.abs();
                let ext = Vec3::new(
                    abs_x.x * half.x + abs_y.x * half.y + abs_z.x * half.z,
                    abs_x.y * half.x + abs_y.y * half.y + abs_z.y * half.z,
                    abs_x.z * half.x + abs_y.z * half.y + abs_z.z * half.z,
                );
                let wc = pos + rot * center;
                (wc - ext, wc + ext)
            }
        }
    }

    pub fn local_inv_inertia(&self, mass: f32) -> Vec3 {
        let m = mass.max(1e-4);
        match self {
            JoltShape::Sphere { radius } => {
                let r = radius.max(1e-3);
                let i = (0.4 * m * r * r).max(1e-5);
                Vec3::splat(1.0 / i)
            }
            JoltShape::Box { half_extents } => {
                let he = half_extents.max(Vec3::splat(1e-3));
                let sx = he.x * 2.0;
                let sy = he.y * 2.0;
                let sz = he.z * 2.0;
                let ix = ((m / 12.0) * (sy * sy + sz * sz)).max(1e-5);
                let iy = ((m / 12.0) * (sx * sx + sz * sz)).max(1e-5);
                let iz = ((m / 12.0) * (sx * sx + sy * sy)).max(1e-5);
                Vec3::new(1.0 / ix, 1.0 / iy, 1.0 / iz)
            }
            JoltShape::Capsule {
                half_height,
                radius,
            } => {
                let r = radius.max(1e-3);
                let h = (half_height * 2.0).max(1e-3);
                let iy = (0.5 * m * r * r).max(1e-5);
                let ixz = ((m / 12.0) * (3.0 * r * r + h * h)).max(1e-5);
                Vec3::new(1.0 / ixz, 1.0 / iy, 1.0 / ixz)
            }
            JoltShape::Plane { .. } => Vec3::ZERO,
            JoltShape::TriangleMesh {
                aabb_min, aabb_max, ..
            } => {
                let sz = (*aabb_max - *aabb_min).max(Vec3::splat(0.02));
                let ix = ((m / 12.0) * (sz.y * sz.y + sz.z * sz.z)).max(1e-5);
                let iy = ((m / 12.0) * (sz.x * sz.x + sz.z * sz.z)).max(1e-5);
                let iz = ((m / 12.0) * (sz.x * sz.x + sz.y * sz.y)).max(1e-5);
                Vec3::new(1.0 / ix, 1.0 / iy, 1.0 / iz)
            }
        }
    }
}
