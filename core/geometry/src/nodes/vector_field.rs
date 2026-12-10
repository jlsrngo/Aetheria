//! Vector field expressions (`geometry::nodes::vector_field`, parity G38
//! split): `VectorFieldExpr` over scalar fields and rotation/color fields.

use super::color_field::ColorFieldExpr;
use super::field::{FieldContext, FieldExpr};
use super::rotation_field::{quat_rotate_vec, quat_to_euler_xyz, RotationFieldExpr};
use crate::core::math::Vec3;
use serde::{Deserialize, Serialize};

/// Composable vector field expression (Blender Vector socket fields:
/// Combine XYZ, Separate Vector inputs, Vector Math subset), parity G32.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum VectorFieldExpr {
    ConstVec { value: [f64; 3] },
    /// Current element position.
    Position,
    /// Current element normal.
    Normal,
    /// Vector from three scalar fields (Blender Combine XYZ / Combine Vector).
    CombineXYZ {
        x: Box<FieldExpr>,
        y: Box<FieldExpr>,
        z: Box<FieldExpr>,
    },
    AddVec {
        a: Box<VectorFieldExpr>,
        b: Box<VectorFieldExpr>,
    },
    SubVec {
        a: Box<VectorFieldExpr>,
        b: Box<VectorFieldExpr>,
    },
    ScaleVec {
        inner: Box<VectorFieldExpr>,
        factor: Box<FieldExpr>,
    },
    NegVec { inner: Box<VectorFieldExpr> },
    CrossVec {
        a: Box<VectorFieldExpr>,
        b: Box<VectorFieldExpr>,
    },
    /// Unit-length copy; the zero vector stays zero (Blender Normalize).
    NormalizeVec { inner: Box<VectorFieldExpr> },
    MixVec {
        a: Box<VectorFieldExpr>,
        b: Box<VectorFieldExpr>,
        factor: Box<FieldExpr>,
    },
    /// Color as vector: RGB channels, alpha dropped (Blender socket conversion).
    FromColor { inner: Box<ColorFieldExpr> },
    /// Euler XYZ triple of a rotation field.
    RotationToEuler { inner: Box<RotationFieldExpr> },
    /// Vector rotated by a rotation field (Blender Rotate Vector).
    RotateByRotation {
        vector: Box<VectorFieldExpr>,
        rotation: Box<RotationFieldExpr>,
    },
}

impl VectorFieldExpr {
    pub fn eval_vec(&self, ctx: &FieldContext) -> Vec3 {
        match self {
            Self::ConstVec { value } => Vec3::new(value[0], value[1], value[2]),
            Self::Position => ctx.pos,
            Self::Normal => ctx.normal,
            Self::CombineXYZ { x, y, z } => Vec3::new(x.eval(ctx), y.eval(ctx), z.eval(ctx)),
            Self::AddVec { a, b } => a.eval_vec(ctx) + b.eval_vec(ctx),
            Self::SubVec { a, b } => a.eval_vec(ctx) - b.eval_vec(ctx),
            Self::ScaleVec { inner, factor } => inner.eval_vec(ctx) * factor.eval(ctx),
            Self::NegVec { inner } => -inner.eval_vec(ctx),
            Self::CrossVec { a, b } => a.eval_vec(ctx).cross(b.eval_vec(ctx)),
            Self::NormalizeVec { inner } => inner.eval_vec(ctx).normalized(),
            Self::MixVec { a, b, factor } => {
                let t = factor.eval(ctx).clamp(0.0, 1.0);
                a.eval_vec(ctx) * (1.0 - t) + b.eval_vec(ctx) * t
            }
            Self::FromColor { inner } => {
                let c = inner.eval_color(ctx);
                Vec3::new(c[0], c[1], c[2])
            }
            Self::RotationToEuler { inner } => quat_to_euler_xyz(inner.eval_rotation(ctx)),
            Self::RotateByRotation { vector, rotation } => {
                quat_rotate_vec(rotation.eval_rotation(ctx), vector.eval_vec(ctx))
            }
        }
    }
}
