//! Color field expressions (`geometry::nodes::color_field`, parity G38
//! split): `ColorFieldExpr` over scalar and vector fields.

use super::field::{FieldContext, FieldExpr};
use super::vector_field::VectorFieldExpr;
use serde::{Deserialize, Serialize};

/// Composable color field expression (Blender Color socket fields), parity G32.
/// Colors are `[r, g, b, a]` and are stored unclamped (HDR allowed), matching
/// Blender float colors; only mix factors clamp to `[0, 1]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ColorFieldExpr {
    ConstColor { value: [f64; 4] },
    /// Color from four scalar fields (Blender Combine Color, RGB mode).
    CombineColor {
        r: Box<FieldExpr>,
        g: Box<FieldExpr>,
        b: Box<FieldExpr>,
        a: Box<FieldExpr>,
    },
    /// Vector as color: RGB = XYZ, alpha = 1 (Blender socket conversion).
    FromVector { inner: Box<VectorFieldExpr> },
    MixColor {
        a: Box<ColorFieldExpr>,
        b: Box<ColorFieldExpr>,
        factor: Box<FieldExpr>,
    },
}

impl ColorFieldExpr {
    pub fn eval_color(&self, ctx: &FieldContext) -> [f64; 4] {
        match self {
            Self::ConstColor { value } => *value,
            Self::CombineColor { r, g, b, a } => {
                [r.eval(ctx), g.eval(ctx), b.eval(ctx), a.eval(ctx)]
            }
            Self::FromVector { inner } => {
                let v = inner.eval_vec(ctx);
                [v.x, v.y, v.z, 1.0]
            }
            Self::MixColor { a, b, factor } => {
                let t = factor.eval(ctx).clamp(0.0, 1.0);
                let ca = a.eval_color(ctx);
                let cb = b.eval_color(ctx);
                [
                    ca[0] * (1.0 - t) + cb[0] * t,
                    ca[1] * (1.0 - t) + cb[1] * t,
                    ca[2] * (1.0 - t) + cb[2] * t,
                    ca[3] * (1.0 - t) + cb[3] * t,
                ]
            }
        }
    }
}
