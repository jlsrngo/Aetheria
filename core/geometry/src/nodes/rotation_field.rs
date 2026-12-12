//! Rotation field expressions (`geometry::nodes::rotation_field`,
//! parity G38 split): quaternion helpers and `RotationFieldExpr`.

use super::field::{FieldContext, FieldExpr};
use super::vector_field::VectorFieldExpr;
use crate::core::math::Vec3;
use serde::{Deserialize, Serialize};

/// Quaternion `[w, x, y, z]` helpers (Blender rotation fields, parity G32).
/// Multiplication `a ⊗ b` applies `b` first, then `a` (Hamilton convention).
pub(super) fn quat_normalize(q: [f64; 4]) -> [f64; 4] {
    let len = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if len > 1e-15 {
        [q[0] / len, q[1] / len, q[2] / len, q[3] / len]
    } else {
        [1.0, 0.0, 0.0, 0.0]
    }
}

pub(super) fn quat_mul(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let (aw, ax, ay, az) = (a[0], a[1], a[2], a[3]);
    let (bw, bx, by, bz) = (b[0], b[1], b[2], b[3]);
    [
        aw * bw - ax * bx - ay * by - az * bz,
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
    ]
}

pub(super) fn quat_from_axis_angle(axis: Vec3, angle: f64) -> [f64; 4] {
    let n = axis.normalized();
    if n.len() <= 1e-15 {
        return [1.0, 0.0, 0.0, 0.0];
    }
    let half = angle * 0.5;
    let (s, c) = half.sin_cos();
    quat_normalize([c, n.x * s, n.y * s, n.z * s])
}

/// Euler XYZ (radians) to quaternion, matching Blender `EulerXYZ`:
/// `R = Rz·Ry·Rx`, i.e. `q = qz ⊗ qy ⊗ qx`.
pub(super) fn quat_from_euler_xyz(e: Vec3) -> [f64; 4] {
    let qx = quat_from_axis_angle(Vec3::X, e.x);
    let qy = quat_from_axis_angle(Vec3::Y, e.y);
    let qz = quat_from_axis_angle(Vec3::Z, e.z);
    quat_normalize(quat_mul(qz, quat_mul(qy, qx)))
}

/// Quaternion to Euler XYZ (radians), inverse of [`quat_from_euler_xyz`].
/// Gimbal-lock cases pin `z = 0` (documented simplification).
pub(super) fn quat_to_euler_xyz(q_in: [f64; 4]) -> Vec3 {
    let [w, x, y, z] = quat_normalize(q_in);
    // Rotation matrix entries for R = Rz·Ry·Rx: m[2][0] = -sin(y).
    let m20 = 2.0 * (x * z - w * y);
    let ey = (-m20).clamp(-1.0, 1.0).asin();
    let cy = ey.cos();
    let (ex, ez) = if cy.abs() > 1e-8 {
        let ex = (2.0 * (y * z + w * x)).atan2(1.0 - 2.0 * (x * x + y * y));
        let ez = (2.0 * (x * y + w * z)).atan2(1.0 - 2.0 * (y * y + z * z));
        (ex, ez)
    } else {
        // sin(y) = ±1: only (x ∓ z) is observable; pin z = 0.
        let ex = (2.0 * (y * z + w * x)).atan2(1.0 - 2.0 * (x * x + y * y));
        (ex, 0.0)
    };
    Vec3::new(ex, ey, ez)
}

pub(super) fn quat_rotate_vec(q_in: [f64; 4], v: Vec3) -> Vec3 {
    let q = quat_normalize(q_in);
    let qv = Vec3::new(q[1], q[2], q[3]);
    let t = qv.cross(v) * 2.0;
    v + t * q[0] + qv.cross(t)
}

/// Composable rotation field expression (Blender Rotation socket = unit
/// quaternion `[w, x, y, z]`), parity G32. Every evaluation normalizes;
/// the zero quaternion evaluates to identity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum RotationFieldExpr {
    ConstRotation { value: [f64; 4] },
    /// Euler XYZ in radians to rotation (Blender Combine Rotation / Euler to Rotation).
    EulerToRotation { euler: Box<VectorFieldExpr> },
    /// Axis-angle to rotation (Blender Axis Angle to Rotation); angle in radians.
    AxisAngleToRotation {
        axis: Box<VectorFieldExpr>,
        angle: Box<FieldExpr>,
    },
    /// Quaternion product `a ⊗ b` (applies `b` first, then `a`).
    MulRotation {
        a: Box<RotationFieldExpr>,
        b: Box<RotationFieldExpr>,
    },
    /// Inverse rotation (Blender Invert Rotation).
    InvertRotation { inner: Box<RotationFieldExpr> },
    /// Align a rotation axis to a vector (K-SIM19): rotates `inner` so
    /// that its `axis` (0=x, 1=y, 2=z) points along `vector`.
    AlignRotationToVector {
        inner: Box<RotationFieldExpr>,
        vector: Box<VectorFieldExpr>,
        #[serde(default)]
        axis: i64,
    },
}

impl RotationFieldExpr {
    pub fn eval_rotation(&self, ctx: &FieldContext) -> [f64; 4] {
        match self {
            Self::ConstRotation { value } => quat_normalize(*value),
            Self::EulerToRotation { euler } => quat_from_euler_xyz(euler.eval_vec(ctx)),
            Self::AxisAngleToRotation { axis, angle } => {
                quat_from_axis_angle(axis.eval_vec(ctx), angle.eval(ctx))
            }
            Self::MulRotation { a, b } => {
                quat_normalize(quat_mul(a.eval_rotation(ctx), b.eval_rotation(ctx)))
            }
            Self::InvertRotation { inner } => {
                let q = inner.eval_rotation(ctx);
                [q[0], -q[1], -q[2], -q[3]]
            }
            Self::AlignRotationToVector { inner, vector, axis } => {
                let q = inner.eval_rotation(ctx);
                let axis_v = match axis {
                    1 => Vec3::Y,
                    2 => Vec3::Z,
                    _ => Vec3::X,
                };
                let current = quat_rotate_vec(q, axis_v).normalized();
                let target = vector.eval_vec(ctx).normalized();
                if current.len() < 1e-12 || target.len() < 1e-12 {
                    return q;
                }
                let dot = current.dot(target).clamp(-1.0, 1.0);
                let align = if dot > 0.99999 {
                    [1.0, 0.0, 0.0, 0.0]
                } else if dot < -0.99999 {
                    // 180° about any axis perpendicular to current.
                    let perp = if current.y.abs() < 0.9 {
                        Vec3::Y.cross(current).normalized()
                    } else {
                        Vec3::X.cross(current).normalized()
                    };
                    quat_from_axis_angle(perp, std::f64::consts::PI)
                } else {
                    quat_from_axis_angle(current.cross(target), dot.acos())
                };
                quat_normalize(quat_mul(align, q))
            }
        }
    }
}
