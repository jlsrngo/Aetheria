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
    /// Position of the first edge vertex (Blender Edge Vertices
    /// `Position 1`; lower endpoint in this kernel's sorted edge list).
    EdgeVertexPosition1,
    /// Position of the second edge vertex (Blender `Position 2`).
    EdgeVertexPosition2,
    /// Current element normal.
    Normal,
    /// Unit tangent vector of the current element (curve spline tangent
    /// or mesh UV/surface tangent; Blender Curve Tangent / Input Tangent).
    Tangent,
    /// Mesh UV/surface tangent vector (Blender UV Tangent).
    UvTangent,
    /// Named vector attribute by name with fallback across mesh & curve
    /// domains (Blender Named Attribute, Vector data type).
    NamedVectorAttribute {
        name: String,
        fallback: Box<VectorFieldExpr>,
    },
    /// Left bezier handle position of the current curve point
    /// (Blender Input Curve Handles, left).
    CurveHandleLeft,
    /// Right bezier handle position of the current curve point
    /// (Blender Input Curve Handles, right).
    CurveHandleRight,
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

fn edge_vertex_position(ctx: &FieldContext, second: bool) -> Vec3 {
    let Some(topo) = &ctx.topology else {
        return ctx.pos;
    };
    let Some(&(a, b)) = topo.edges.get(ctx.index) else {
        return ctx.pos;
    };
    topo.vert_pos(if second { b } else { a })
}

impl VectorFieldExpr {
    pub fn eval_vec(&self, ctx: &FieldContext) -> Vec3 {
        match self {
            Self::ConstVec { value } => Vec3::new(value[0], value[1], value[2]),
            Self::Position => ctx.pos,
            Self::EdgeVertexPosition1 => edge_vertex_position(ctx, false),
            Self::EdgeVertexPosition2 => edge_vertex_position(ctx, true),
            Self::Normal => ctx.normal,
            Self::Tangent | Self::UvTangent => ctx.tangent,
            Self::NamedVectorAttribute { name, fallback } => match &ctx.named_vec_attributes {
                Some(map) => match map.get(name) {
                    Some(values) => values
                        .get(ctx.index)
                        .or_else(|| values.first())
                        .copied()
                        .unwrap_or_else(|| fallback.eval_vec(ctx)),
                    None => fallback.eval_vec(ctx),
                },
                None => fallback.eval_vec(ctx),
            },
            Self::CurveHandleLeft => ctx.curve_handle_left,
            Self::CurveHandleRight => ctx.curve_handle_right,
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
