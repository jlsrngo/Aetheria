//! Color field expressions (`geometry::nodes::color_field`, parity G38
//! split): `ColorFieldExpr` over scalar and vector fields.

use super::field::{splitmix64_geo, FieldContext, FieldExpr};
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
    /// Color Ramp (K-SIM19): linear interpolation across RGBA stops
    /// `[position, r, g, b, a]` sorted by position; clamped at the ends.
    ColorRamp {
        value: Box<FieldExpr>,
        stops: Vec<[f64; 5]>,
    },
    /// Checker texture (K-SIM19): parity of floor(vector*scale) cells.
    Checker {
        vector: Box<VectorFieldExpr>,
        #[serde(default = "default_checker_scale")]
        scale: f64,
        color1: [f64; 4],
        color2: [f64; 4],
    },
    /// Stored Grease Pencil stroke point color (Blender Grease
    /// Pencil Color input field, stroke domain).
    GreasePencilColor,
    /// Stored Grease Pencil fill color (fill domain).
    GreasePencilFillColor,
    /// Named color attribute by name with fallback across mesh & curve
    /// domains (Blender Named Attribute, Color data type).
    NamedColorAttribute {
        name: String,
        fallback: Box<ColorFieldExpr>,
    },
    /// White noise color (K-SIM19): per-index deterministic hash RGB, alpha 1.
    WhiteNoise {
        #[serde(default)]
        seed_offset: u64,
    },
}

fn default_checker_scale() -> f64 {
    5.0
}

impl ColorFieldExpr {
    pub fn eval_color(&self, ctx: &FieldContext) -> [f64; 4] {
        match self {
            Self::ConstColor { value } => *value,
            Self::GreasePencilColor => ctx.gp_color,
            Self::GreasePencilFillColor => ctx.gp_fill_color,
            Self::NamedColorAttribute { name, fallback } => match &ctx.named_color_attributes {
                Some(map) => match map.get(name) {
                    Some(values) => values
                        .get(ctx.index)
                        .or_else(|| values.first())
                        .copied()
                        .unwrap_or_else(|| fallback.eval_color(ctx)),
                    None => fallback.eval_color(ctx),
                },
                None => fallback.eval_color(ctx),
            },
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
            Self::ColorRamp { value, stops } => {
                if stops.is_empty() {
                    return [0.0, 0.0, 0.0, 1.0];
                }
                let t = value.eval(ctx);
                if t <= stops[0][0] {
                    return [stops[0][1], stops[0][2], stops[0][3], stops[0][4]];
                }
                for w in stops.windows(2) {
                    let (a, b) = (w[0], w[1]);
                    if t <= b[0] {
                        let span = (b[0] - a[0]).max(1e-30);
                        let f = ((t - a[0]) / span).clamp(0.0, 1.0);
                        return [
                            a[1] + (b[1] - a[1]) * f,
                            a[2] + (b[2] - a[2]) * f,
                            a[3] + (b[3] - a[3]) * f,
                            a[4] + (b[4] - a[4]) * f,
                        ];
                    }
                }
                let last = stops[stops.len() - 1];
                [last[1], last[2], last[3], last[4]]
            }
            Self::Checker { vector, scale, color1, color2 } => {
                let p = vector.eval_vec(ctx) * scale.max(1e-9);
                let cell = p.x.floor() as i64 + p.y.floor() as i64 + p.z.floor() as i64;
                if cell.rem_euclid(2) == 0 { *color1 } else { *color2 }
            }
            Self::WhiteNoise { seed_offset } => {
                let base = splitmix64_geo((ctx.index as u64) ^ seed_offset ^ ctx.seed);
                let h1 = splitmix64_geo(base);
                let h2 = splitmix64_geo(h1);
                let h3 = splitmix64_geo(h2);
                let ch = |h: u64| ((h >> 11) as f64) / ((1u64 << 53) as f64);
                [ch(h1), ch(h2), ch(h3), 1.0]
            }
        }
    }
}
