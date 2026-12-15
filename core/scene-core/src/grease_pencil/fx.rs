//! GP Shader FX stack (kernel K-GP16 / D7): the 9 Blender per-object
//! shader effects (Blur, Colorize, Flip, Glow, Pixelize, Rim, Shadow,
//! Swirl, Wave) implemented as stroke-space transforms at the
//! datablock bridge. Deviasi v1: upstream applies these in image
//! space over the GP accumulation buffer; here they operate on stroke
//! geometry/colors (Glow/Shadow emit underlay strokes), which is
//! visually equivalent for line work but not a true image blur.

use super::{default_gp_true, gp_smooth_stroke, GpPoint, GpStroke};
use serde::{Deserialize, Serialize};

/// Flip axis for the Flip FX.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpFlipAxis {
    #[default]
    X,
    Y,
}

/// One shader FX effect (kernel K-GP16).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum GpShaderFx {
    Blur { radius: f32 },
    Colorize { hue_shift_deg: f32, saturation: f32 },
    Flip { axis: GpFlipAxis },
    Glow {
        radius: f32,
        strength: f32,
        #[serde(default = "default_gp_one_color_rgba")]
        color: [f32; 4],
    },
    Pixelize { cell_size: f32 },
    Rim {
        strength: f32,
        #[serde(default = "default_gp_one_color_rgba")]
        color: [f32; 4],
        #[serde(default)]
        offset: Option<[f32; 2]>,
        #[serde(default)]
        blur: Option<f32>,
        #[serde(default)]
        mask_color: Option<[f32; 4]>,
    },
    Shadow {
        offset: [f32; 3],
        strength: f32,
        blur_radius: f32,
    },
    Swirl { angle_deg: f32, radius: f32 },
    Wave {
        amplitude: f32,
        frequency: f32,
        phase: f32,
    },
}

fn default_gp_one_color_rgba() -> [f32; 4] {
    [1.0, 1.0, 1.0, 1.0]
}

/// One FX entry with an enable flag.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpShaderFxEntry {
    pub effect: GpShaderFx,
    #[serde(default = "default_gp_true")]
    pub enabled: bool,
}

/// Per-datablock Shader FX stack (kernel K-GP16).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpShaderFxStack {
    #[serde(default)]
    pub effects: Vec<GpShaderFxEntry>,
}

fn stroke_plane_normal(stroke: &GpStroke) -> glam::Vec3 {
    let mut n = glam::Vec3::ZERO;
    for i in 0..stroke.points.len() {
        let a = glam::Vec3::from_array(stroke.points[i].co);
        let b = glam::Vec3::from_array(stroke.points[(i + 1) % stroke.points.len()].co);
        n += a.cross(b);
    }
    if n.length_squared() < 1e-12 {
        glam::Vec3::Z
    } else {
        n.normalize()
    }
}

fn hue_rotate(rgb: [f32; 3], deg: f32, saturation: f32) -> [f32; 3] {
    // YIQ hue rotation (standard chroma rotation approximation).
    let a = (deg as f64).to_radians();
    let (cos_a, sin_a) = (a.cos(), a.sin());
    let (r, g, b) = (rgb[0] as f64, rgb[1] as f64, rgb[2] as f64);
    let (y, i, q) = (
        0.299 * r + 0.587 * g + 0.114 * b,
        0.596 * r - 0.274 * g - 0.322 * b,
        0.211 * r - 0.523 * g + 0.312 * b,
    );
    let (i2, q2) = (i * cos_a - q * sin_a, i * sin_a + q * cos_a);
    let (i2, q2) = (i2 * saturation as f64, q2 * saturation as f64);
    let (r2, g2, b2) = (
        y + 0.956 * i2 + 0.619 * q2,
        y - 0.272 * i2 - 0.647 * q2,
        y - 1.106 * i2 + 1.703 * q2,
    );
    [r2 as f32, g2 as f32, b2 as f32]
}

fn apply_one(stroke: &GpStroke, effect: &GpShaderFx) -> Vec<GpStroke> {
    match effect {
        GpShaderFx::Blur { radius } => {
            let iters = (*radius * 2.0).round().clamp(1.0, 4.0) as usize;
            vec![gp_smooth_stroke(stroke, iters)]
        }
        GpShaderFx::Colorize {
            hue_shift_deg,
            saturation,
        } => {
            let mut out = stroke.clone();
            for p in &mut out.points {
                let rgb = hue_rotate([p.color[0], p.color[1], p.color[2]], *hue_shift_deg, *saturation);
                p.color[0] = rgb[0];
                p.color[1] = rgb[1];
                p.color[2] = rgb[2];
            }
            vec![out]
        }
        GpShaderFx::Flip { axis } => {
            if stroke.points.is_empty() {
                return vec![stroke.clone()];
            }
            let mut lo = f32::INFINITY;
            let mut hi = f32::NEG_INFINITY;
            for p in &stroke.points {
                let v = match axis {
                    GpFlipAxis::X => p.co[0],
                    GpFlipAxis::Y => p.co[1],
                };
                lo = lo.min(v);
                hi = hi.max(v);
            }
            let center = (lo + hi) * 0.5;
            let mut out = stroke.clone();
            for p in &mut out.points {
                match axis {
                    GpFlipAxis::X => p.co[0] = 2.0 * center - p.co[0],
                    GpFlipAxis::Y => p.co[1] = 2.0 * center - p.co[1],
                }
            }
            vec![out]
        }
        GpShaderFx::Glow {
            radius,
            strength,
            color,
        } => {
            let mut under = stroke.clone();
            for p in &mut under.points {
                p.color = [
                    color[0],
                    color[1],
                    color[2],
                    color[3] * p.color[3] * strength.clamp(0.0, 1.0),
                ];
                p.radius *= 1.0 + radius.max(0.0);
                p.pressure = (p.pressure * 0.5).max(p.radius);
            }
            vec![under, stroke.clone()]
        }
        GpShaderFx::Pixelize { cell_size } => {
            if *cell_size <= 0.0 {
                return vec![stroke.clone()];
            }
            let mut out = stroke.clone();
            for p in &mut out.points {
                for c in &mut p.co {
                    *c = (*c / cell_size).round() * cell_size;
                }
            }
            vec![out]
        }
        GpShaderFx::Rim { strength, color, .. } => {
            let mut out = stroke.clone();
            let n = out.points.len();
            if n >= 3 {
                for i in 1..n - 1 {
                    let a = glam::Vec3::from_array(stroke.points[i - 1].co);
                    let b = glam::Vec3::from_array(stroke.points[i].co);
                    let c = glam::Vec3::from_array(stroke.points[i + 1].co);
                    let v1 = (b - a).normalize_or_zero();
                    let v2 = (c - b).normalize_or_zero();
                    let bend = (1.0 - v1.dot(v2).clamp(-1.0, 1.0)) * 0.5;
                    let m = (bend * strength).clamp(0.0, 1.0);
                    for ch in 0..4 {
                        out.points[i].color[ch] += (color[ch] - out.points[i].color[ch]) * m;
                    }
                }
            }
            vec![out]
        }
        GpShaderFx::Shadow {
            offset,
            strength,
            blur_radius,
        } => {
            let mut under = stroke.clone();
            for p in &mut under.points {
                p.co = [
                    p.co[0] + offset[0],
                    p.co[1] + offset[1],
                    p.co[2] + offset[2],
                ];
                p.color = [0.0, 0.0, 0.0, p.color[3] * strength.clamp(0.0, 1.0)];
                let scale = 1.0 + blur_radius.max(0.0) * 0.5;
                p.radius *= scale;
                if p.radius <= 0.0 {
                    p.pressure *= scale;
                }
            }
            vec![under, stroke.clone()]
        }
        GpShaderFx::Swirl { angle_deg, radius } => {
            if stroke.points.is_empty() {
                return vec![stroke.clone()];
            }
            let mut centroid = glam::Vec3::ZERO;
            for p in &stroke.points {
                centroid += glam::Vec3::from_array(p.co);
            }
            centroid /= stroke.points.len() as f32;
            let axis = stroke_plane_normal(stroke);
            let mut out = stroke.clone();
            for p in &mut out.points {
                let v = glam::Vec3::from_array(p.co);
                let d = v.distance(centroid);
                let fall = if *radius > 0.0 {
                    (1.0 - (d / radius).clamp(0.0, 1.0)).max(0.0)
                } else {
                    0.0
                };
                let ang = angle_deg.to_radians() * fall;
                let rel = v - centroid;
                let rot = rel * ang.cos() + axis.cross(rel) * ang.sin()
                    + axis * (axis.dot(rel) * (1.0 - ang.cos()));
                p.co = (centroid + rot).to_array();
            }
            vec![out]
        }
        GpShaderFx::Wave {
            amplitude,
            frequency,
            phase,
        } => {
            let normal = stroke_plane_normal(stroke);
            let mut out = stroke.clone();
            let n = stroke.points.len();
            let tangents: Vec<glam::Vec3> = (0..n)
                .map(|idx| {
                    if n <= 1 {
                        return glam::Vec3::X;
                    }
                    let a = glam::Vec3::from_array(stroke.points[idx.saturating_sub(1)].co);
                    let b = glam::Vec3::from_array(stroke.points[(idx + 1).min(n - 1)].co);
                    (b - a).normalize_or_zero()
                })
                .collect();
            let mut traveled = 0.0f32;
            let mut prev: Option<glam::Vec3> = None;
            for (i, p) in out.points.iter_mut().enumerate() {
                let pos = glam::Vec3::from_array(p.co);
                if let Some(pr) = prev {
                    traveled += pos.distance(pr);
                }
                let tangent = tangents.get(i).copied().unwrap_or(glam::Vec3::X);
                let side = tangent.cross(normal);
                let side = if side.length_squared() < 1e-12 {
                    glam::Vec3::X
                } else {
                    side.normalize()
                };
                let off = (phase + traveled * frequency).sin() * amplitude;
                p.co = (pos + side * off).to_array();
                prev = Some(pos);
            }
            vec![out]
        }
    }
}

/// Applies the FX stack to a stroke list (Glow/Shadow emit underlays
/// before their source stroke).
pub fn gp_apply_shader_fx(strokes: Vec<GpStroke>, stack: &GpShaderFxStack) -> Vec<GpStroke> {
    let mut current = strokes;
    for entry in &stack.effects {
        if !entry.enabled {
            continue;
        }
        let mut next: Vec<GpStroke> = Vec::new();
        for s in &current {
            next.extend(apply_one(s, &entry.effect));
        }
        current = next;
    }
    current
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::GpPoint;

    fn line3() -> GpStroke {
        GpStroke::new(vec![
            GpPoint::new(0.0, 0.0, 0.0),
            GpPoint::new(1.0, 0.0, 0.0),
            GpPoint::new(2.0, 0.0, 0.0),
        ])
    }

    #[test]
    fn fx_wave_flip_pixelize_shadow_glow() {
        let s = line3();
        // Wave: mid point displaced perpendicular (z in datablock XY stroke, normal=cross(tangent,Z)=Y? tangent X cross Z = -Y)
        let wave = gp_apply_shader_fx(
            vec![s.clone()],
            &GpShaderFxStack {
                effects: vec![GpShaderFxEntry {
                    effect: GpShaderFx::Wave {
                        amplitude: 0.5,
                        frequency: 0.0,
                        phase: std::f32::consts::FRAC_PI_2,
                    },
                    enabled: true,
                }],
            },
        );
        assert!((wave[0].points[0].co[1].abs() - 0.5).abs() < 1e-6, "wave sin(pi/2)*0.5: {:?}", wave[0].points[0].co);

        let flipped = gp_apply_shader_fx(
            vec![s.clone()],
            &GpShaderFxStack {
                effects: vec![GpShaderFxEntry {
                    effect: GpShaderFx::Flip { axis: GpFlipAxis::X },
                    enabled: true,
                }],
            },
        );
        assert_eq!(flipped[0].points[0].co[0], 2.0);

        let pix = gp_apply_shader_fx(
            vec![s.clone()],
            &GpShaderFxStack {
                effects: vec![GpShaderFxEntry {
                    effect: GpShaderFx::Pixelize { cell_size: 0.6 },
                    enabled: true,
                }],
            },
        );
        assert!((pix[0].points[1].co[0] - 1.2).abs() < 1e-6, "1.0 snaps to 1.2 grid: {:?}", pix[0].points[1].co);

        let shadowed = gp_apply_shader_fx(
            vec![s.clone()],
            &GpShaderFxStack {
                effects: vec![GpShaderFxEntry {
                    effect: GpShaderFx::Shadow {
                        offset: [0.0, 0.0, -0.1],
                        strength: 0.5,
                        blur_radius: 0.0,
                    },
                    enabled: true,
                }],
            },
        );
        assert_eq!(shadowed.len(), 2, "shadow underlay + source");
        assert!((shadowed[0].points[0].co[2] + 0.1).abs() < 1e-6);
        assert_eq!(shadowed[0].points[0].color[3], 0.5);

        let glow = gp_apply_shader_fx(
            vec![s.clone()],
            &GpShaderFxStack {
                effects: vec![GpShaderFxEntry {
                    effect: GpShaderFx::Glow {
                        radius: 1.0,
                        strength: 0.5,
                        color: [0.0, 1.0, 0.0, 1.0],
                    },
                    enabled: true,
                }],
            },
        );
        assert_eq!(glow.len(), 2);
        assert_eq!(glow[0].points[0].color[1], 1.0);
        assert!((glow[0].points[0].color[3] - 0.5).abs() < 1e-6);
    }
}
