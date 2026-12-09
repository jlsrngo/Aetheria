//! Painterly & anime facial canvas primitives (`brush_stroke`, `wash`, `hatch`, `stitch`, `face_preset`)
//! called by `decal_paint.rs` (Blender-Lite Pilar 4). Pure CPU `tiny-skia`, deterministic G1.

use crate::decal_paint::{parse_hex_color, PaintOp};
use glam::Vec2;
use tiny_skia::{
    FillRule, GradientStop, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Point, RadialGradient,
    Rect, SpreadMode, Stroke, Transform,
};

/// Evaluates cubic Hermite tangent-smoothed 2D polyline points for raster brush strokes.
fn smooth_polyline_2d(pts: &[Vec2], subdiv_per_seg: usize) -> Vec<Vec2> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    let sub = subdiv_per_seg.clamp(2, 10);
    let mut out = Vec::with_capacity(pts.len() * sub);
    for i in 0..(pts.len() - 1) {
        let p0 = pts[i.saturating_sub(1)];
        let p1 = pts[i];
        let p2 = pts[i + 1];
        let p3 = pts[(i + 2).min(pts.len() - 1)];
        let t1 = (p2 - p0) * 0.5;
        let t2 = (p3 - p1) * 0.5;
        for s in 0..sub {
            let u = s as f32 / sub as f32;
            let u2 = u * u;
            let u3 = u2 * u;
            let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
            let h10 = u3 - 2.0 * u2 + u;
            let h01 = -2.0 * u3 + 3.0 * u2;
            let h11 = u3 - u2;
            out.push(p1 * h00 + t1 * h10 + p2 * h01 + t2 * h11);
        }
    }
    if let Some(&last) = pts.last() {
        out.push(last);
    }
    out
}

fn fill_oval(pm: &mut Pixmap, cx: f32, cy: f32, rx: f32, ry: f32, paint: &Paint, xf: Transform) {
    if let Some(r) = Rect::from_xywh(cx - rx, cy - ry, rx * 2.0, ry * 2.0) {
        if let Some(p) = PathBuilder::from_oval(r) {
            pm.fill_path(&p, paint, FillRule::Winding, xf, None);
        }
    }
}

pub(crate) fn validate_painterly_op(op: &PaintOp, prefix: &str) -> Result<Option<usize>, String> {
    match op {
        PaintOp::BrushStroke {
            points,
            color,
            width,
            taper,
            opacity,
        } => {
            if points.len() < 2 || points.len() > 128 {
                return Err(format!("[CHECK] {prefix}.points must have 2..=128 points"));
            }
            if points
                .iter()
                .any(|p| !p[0].is_finite() || !p[1].is_finite())
            {
                return Err(format!("[CHECK] {prefix}.points contains NaN/Inf"));
            }
            parse_hex_color(color, &format!("{prefix}.color"))?;
            if !width.is_finite() || *width <= 0.0 || *width > 128.0 {
                return Err(format!("[CHECK] {prefix}.width must be in (0; 128]"));
            }
            if !taper.is_finite() || *taper < 0.0 || *taper > 1.0 {
                return Err(format!("[CHECK] {prefix}.taper must be in [0; 1]"));
            }
            if !opacity.is_finite() || *opacity < 0.0 || *opacity > 1.0 {
                return Err(format!("[CHECK] {prefix}.opacity must be in [0; 1]"));
            }
            Ok(Some(1))
        }
        PaintOp::Wash {
            cx,
            cy,
            r,
            color,
            opacity,
        } => {
            if !cx.is_finite() || !cy.is_finite() || !r.is_finite() || *r <= 0.0 || *r > 1024.0 {
                return Err(format!("[CHECK] {prefix} wash invalid cx/cy/r"));
            }
            if !opacity.is_finite() || *opacity < 0.0 || *opacity > 1.0 {
                return Err(format!("[CHECK] {prefix}.opacity must be in [0; 1]"));
            }
            parse_hex_color(color, &format!("{prefix}.color"))?;
            Ok(Some(1))
        }
        PaintOp::Hatch {
            x: _,
            y: _,
            w,
            h,
            spacing,
            angle_deg,
            color,
            stroke_w,
            cross: _,
        } => {
            if !w.is_finite() || !h.is_finite() || *w <= 0.0 || *h <= 0.0 {
                return Err(format!("[CHECK] {prefix}.w/h hatch must be > 0"));
            }
            if !spacing.is_finite() || *spacing < 2.0 || *spacing > 256.0 {
                return Err(format!("[CHECK] {prefix}.spacing must be in [2; 256]"));
            }
            if !angle_deg.is_finite()
                || !stroke_w.is_finite()
                || *stroke_w <= 0.0
                || *stroke_w > 32.0
            {
                return Err(format!(
                    "[CHECK] {prefix} hatch invalid angle/strokeW"
                ));
            }
            parse_hex_color(color, &format!("{prefix}.color"))?;
            Ok(Some(1))
        }
        PaintOp::Stitch {
            points,
            color,
            dash_len,
            gap_len,
            stroke_w,
        } => {
            if points.len() < 2 || points.len() > 128 {
                return Err(format!("[CHECK] {prefix}.points stitch must be 2..=128"));
            }
            if points
                .iter()
                .any(|p| !p[0].is_finite() || !p[1].is_finite())
            {
                return Err(format!(
                    "[CHECK] {prefix}.points stitch contains NaN/Inf"
                ));
            }
            if !dash_len.is_finite()
                || *dash_len <= 0.5
                || !gap_len.is_finite()
                || *gap_len <= 0.5
                || !stroke_w.is_finite()
                || *stroke_w <= 0.0
            {
                return Err(format!(
                    "[CHECK] {prefix} stitch dashLen/gapLen/strokeW must be > 0.5"
                ));
            }
            parse_hex_color(color, &format!("{prefix}.color"))?;
            Ok(Some(1))
        }
        PaintOp::FacePreset {
            eye_style: _,
            iris_color,
            lash_weight,
            blush_strength,
            brow_angle,
            mouth_shape: _,
            face_look,
        } => {
            parse_hex_color(iris_color, &format!("{prefix}.irisColor"))?;
            if !lash_weight.is_finite() || *lash_weight < 0.2 || *lash_weight > 4.0 {
                return Err(format!("[CHECK] {prefix}.lashWeight must be in [0.2; 4.0]"));
            }
            if !blush_strength.is_finite() || *blush_strength < 0.0 || *blush_strength > 1.0 {
                return Err(format!("[CHECK] {prefix}.blushStrength must be in [0; 1]"));
            }
            if !brow_angle.is_finite() || *brow_angle < -35.0 || *brow_angle > 35.0 {
                return Err(format!("[CHECK] {prefix}.browAngle must be in [-35; 35] deg"));
            }
            if let Some(ref fl) = face_look {
                fl.validate()?;
            }
            Ok(Some(1))
        }
        _ => Ok(None),
    }
}

pub(crate) fn execute_painterly_op(
    pm: &mut Pixmap,
    op: &PaintOp,
    xf: Transform,
) -> Result<bool, String> {
    match op {
        PaintOp::BrushStroke {
            points,
            color,
            width,
            taper,
            opacity,
        } => {
            let c = parse_hex_color(color, "brush.color")?;
            let raw: Vec<Vec2> = points.iter().map(|&p| Vec2::from_array(p)).collect();
            let smooth = smooth_polyline_2d(&raw, 4);
            let mut paint = Paint::default();
            paint.set_color_rgba8(
                c.red().mul_add(255.0, 0.0) as u8,
                (c.green() * 255.0) as u8,
                (c.blue() * 255.0) as u8,
                (c.alpha() * *opacity * 255.0).round() as u8,
            );
            paint.anti_alias = true;
            for i in 0..smooth.len().saturating_sub(1) {
                let a = smooth[i];
                let b = smooth[i + 1];
                let steps = (a.distance(b) / 1.5).ceil().clamp(1.0, 48.0) as usize;
                for s in 0..=steps {
                    let frac =
                        (i as f32 + s as f32 / steps as f32) / (smooth.len() - 1).max(1) as f32;
                    let end_taper = (frac.min(1.0 - frac) * 4.0).clamp(1.0 - *taper, 1.0);
                    let r = (*width * 0.5 * end_taper).max(0.5);
                    let pt = a.lerp(b, s as f32 / steps as f32);
                    fill_oval(pm, pt.x, pt.y, r, r, &paint, xf);
                }
            }
            Ok(true)
        }
        PaintOp::Wash {
            cx,
            cy,
            r,
            color,
            opacity,
        } => {
            let c = parse_hex_color(color, "wash.color")?;
            let mut edge = c;
            edge.set_alpha(0.0);
            let mut mid = c;
            mid.set_alpha((c.alpha() * *opacity).clamp(0.0, 1.0));
            let Some(shader) = RadialGradient::new(
                Point::from_xy(*cx, *cy),
                Point::from_xy(*cx, *cy),
                *r,
                vec![GradientStop::new(0.0, mid), GradientStop::new(1.0, edge)],
                SpreadMode::Pad,
                Transform::identity(),
            ) else {
                return Ok(true);
            };
            let paint = Paint {
                shader,
                anti_alias: true,
                ..Default::default()
            };
            fill_oval(pm, *cx, *cy, *r, *r, &paint, xf);
            Ok(true)
        }
        PaintOp::Hatch {
            x,
            y,
            w,
            h,
            spacing,
            angle_deg,
            color,
            stroke_w,
            cross,
        } => {
            let mut paint = Paint::default();
            paint.set_color(parse_hex_color(color, "hatch.color")?);
            paint.anti_alias = true;
            let st = Stroke {
                width: *stroke_w,
                line_cap: LineCap::Round,
                ..Default::default()
            };
            let passes = if *cross {
                [*angle_deg, *angle_deg + 90.0]
            } else {
                [*angle_deg, f32::NAN]
            };
            for ang in passes {
                if !ang.is_finite() {
                    continue;
                }
                let (s, c) = ang.to_radians().sin_cos();
                let dir = Vec2::new(c, s);
                let perp = Vec2::new(-s, c);
                let ctr = Vec2::new(x + w * 0.5, y + h * 0.5);
                let diag = (w * w + h * h).sqrt() * 0.5;
                let mut off = -diag;
                while off <= diag {
                    let mid = ctr + perp * off;
                    let p0 = mid - dir * diag;
                    let p1 = mid + dir * diag;
                    let mut pb = PathBuilder::new();
                    pb.move_to(p0.x, p0.y);
                    pb.line_to(p1.x, p1.y);
                    if let Some(path) = pb.finish() {
                        pm.stroke_path(&path, &paint, &st, xf, None);
                    }
                    off += *spacing;
                }
            }
            Ok(true)
        }
        PaintOp::Stitch {
            points,
            color,
            dash_len,
            gap_len,
            stroke_w,
        } => {
            let mut paint = Paint::default();
            paint.set_color(parse_hex_color(color, "stitch.color")?);
            paint.anti_alias = true;
            let mut pb = PathBuilder::new();
            pb.move_to(points[0][0], points[0][1]);
            for p in &points[1..] {
                pb.line_to(p[0], p[1]);
            }
            if let Some(path) = pb.finish() {
                let mut st = Stroke {
                    width: *stroke_w,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Default::default()
                };
                st.dash = tiny_skia::StrokeDash::new(vec![*dash_len, *gap_len], 0.0);
                pm.stroke_path(&path, &paint, &st, xf, None);
            }
            Ok(true)
        }
        PaintOp::FacePreset {
            eye_style,
            iris_color,
            lash_weight,
            blush_strength,
            brow_angle,
            mouth_shape,
            face_look,
        } => {
            let (wf, hf) = (pm.width() as f32, pm.height() as f32);
            let s = wf.min(hf);
            let mut resolved = face_look.clone().unwrap_or_default();
            let has_explicit_iris_ratio = resolved.iris_ratio.is_some();
            let preset_base = crate::face_atlas::resolve_face_preset_look(eye_style);
            resolved.merge_missing(&preset_base);

            let iris_hex_eff = resolved
                .iris_hex
                .as_deref()
                .unwrap_or(iris_color.as_str());
            let iris_c = parse_hex_color(iris_hex_eff, "face.irisColor")?;
            let ink_rgb = resolved.parsed_lid_ink_u8().unwrap_or([32, 24, 38]);
            let mut ink_p = Paint::default();
            ink_p.set_color_rgba8(ink_rgb[0], ink_rgb[1], ink_rgb[2], 255);
            ink_p.anti_alias = true;
            let mut white_p = Paint::default();
            white_p.set_color_rgba8(252, 250, 254, 255);
            white_p.anti_alias = true;
            let mut iris_p = Paint::default();
            iris_p.set_color(iris_c);
            iris_p.anti_alias = true;

            let eff_blush_str = resolved.blush_strength.unwrap_or(*blush_strength);
            let blush_rx = s * resolved.blush_radius.unwrap_or(0.09);
            let blush_ry = if face_look.as_ref().and_then(|f| f.blush_radius).is_some() {
                blush_rx * 0.72
            } else {
                blush_rx * 0.5
            };
            if eff_blush_str > 0.01 {
                let alpha = (eff_blush_str * 0.45 * 255.0).round() as u8;
                let blush_rgb = resolved.parsed_blush_u8().unwrap_or([245, 138, 148]);
                let mut blush_p = Paint::default();
                blush_p.set_color_rgba8(blush_rgb[0], blush_rgb[1], blush_rgb[2], alpha);
                blush_p.anti_alias = true;
                for sx in [-1.0f32, 1.0] {
                    fill_oval(
                        pm,
                        wf * (0.5 + sx * 0.22),
                        hf * 0.56,
                        blush_rx,
                        blush_ry,
                        &blush_p,
                        xf,
                    );
                }
            }

            let eye_w = resolved.eye_width_frac.unwrap_or(0.075);
            let eye_h = resolved.eye_height_frac.unwrap_or(0.088);
            let iris_ratio = resolved.iris_ratio.unwrap_or(0.69333334);
            let hl_count = resolved.highlight_count.unwrap_or(1);
            let hl_scale = resolved.highlight_size.unwrap_or(1.0);
            let eff_lid_weight = *lash_weight * resolved.lid_weight.unwrap_or(1.0);
            let eff_brow_weight = resolved.brow_weight.unwrap_or(1.0);
            let eff_mouth_width = resolved.mouth_width.unwrap_or(1.0);

            for sx in [-1.0f32, 1.0] {
                let ex = wf * (0.5 + sx * 0.175);
                let ey = hf * 0.44;
                fill_oval(pm, ex, ey, s * eye_w, s * eye_h, &white_p, xf);
                if eye_h > 0.028 {
                    let ir_x = s * (eye_w * iris_ratio);
                    let ir_y = if has_explicit_iris_ratio {
                        s * (eye_h * iris_ratio)
                    } else {
                        s * (eye_h * 0.85)
                    };
                    let ix = ex - sx * s * 0.008;
                    let iy = ey + s * 0.006;
                    fill_oval(pm, ix, iy, ir_x, ir_y, &iris_p, xf);
                    fill_oval(
                        pm,
                        ix,
                        ey + s * 0.01,
                        ir_x * 0.50,
                        if has_explicit_iris_ratio {
                            ir_y * 0.50
                        } else {
                            s * (eye_h * 0.45)
                        },
                        &ink_p,
                        xf,
                    );
                    if hl_count >= 1 {
                        fill_oval(
                            pm,
                            ex - s * 0.02,
                            ey - s * 0.022,
                            s * 0.018 * hl_scale,
                            s * 0.018 * hl_scale,
                            &white_p,
                            xf,
                        );
                    }
                    if hl_count >= 2 {
                        fill_oval(
                            pm,
                            ix + ir_x * 0.34,
                            iy + ir_y * 0.30,
                            (ir_x.min(ir_y) * 0.16 * hl_scale).max(1.2),
                            (ir_x.min(ir_y) * 0.16 * hl_scale).max(1.2),
                            &white_p,
                            xf,
                        );
                    }
                    if hl_count >= 3 {
                        fill_oval(
                            pm,
                            ix + ir_x * 0.24,
                            iy - ir_y * 0.38,
                            (ir_x.min(ir_y) * 0.12 * hl_scale).max(1.0),
                            (ir_x.min(ir_y) * 0.12 * hl_scale).max(1.0),
                            &white_p,
                            xf,
                        );
                    }
                }
                // Upper curved lid lash & eyebrow
                let mut lp = PathBuilder::new();
                lp.move_to(ex - s * (eye_w + 0.01), ey - s * 0.01);
                lp.quad_to(
                    ex,
                    ey - s * (eye_h + 0.025),
                    ex + s * (eye_w + 0.01),
                    ey - s * 0.01,
                );
                if let Some(p) = lp.finish() {
                    pm.stroke_path(
                        &p,
                        &ink_p,
                        &Stroke {
                            width: (s * 0.014 * eff_lid_weight).max(1.5),
                            line_cap: LineCap::Round,
                            ..Default::default()
                        },
                        xf,
                        None,
                    );
                }
                let dy = (*brow_angle).to_radians().tan() * s * 0.06 * sx;
                let mut bp = PathBuilder::new();
                bp.move_to(ex - s * 0.065, hf * 0.30 - dy);
                bp.line_to(ex + s * 0.065, hf * 0.30 + dy);
                if let Some(p) = bp.finish() {
                    pm.stroke_path(
                        &p,
                        &ink_p,
                        &Stroke {
                            width: (s * 0.010 * eff_brow_weight).max(1.2),
                            line_cap: LineCap::Round,
                            ..Default::default()
                        },
                        xf,
                        None,
                    );
                }
            }
            // Minimal mouth line (small gentle curve / smile / open)
            let mut mp = PathBuilder::new();
            let my = hf * 0.72;
            let mw_half = 0.06 * eff_mouth_width;
            if let Some(mc) = resolved.mouth_curve {
                mp.move_to(wf * (0.5 - mw_half), my - s * 0.01);
                mp.quad_to(
                    wf * 0.50,
                    my + s * (0.032 * mc),
                    wf * (0.5 + mw_half),
                    my - s * 0.01,
                );
            } else {
                match mouth_shape.trim().to_ascii_lowercase().as_str() {
                    "smile" => {
                        mp.move_to(wf * (0.5 - mw_half), my - s * 0.01);
                        mp.quad_to(
                            wf * 0.50,
                            my + s * 0.032,
                            wf * (0.5 + mw_half),
                            my - s * 0.01,
                        );
                    }
                    "open" => fill_oval(pm, wf * 0.5, my, s * 0.036 * eff_mouth_width, s * 0.032, &ink_p, xf),
                    _ => {
                        mp.move_to(wf * (0.5 - 0.05 * eff_mouth_width), my);
                        mp.line_to(wf * (0.5 + 0.05 * eff_mouth_width), my);
                    }
                }
            }
            if let Some(p) = mp.finish() {
                pm.stroke_path(
                    &p,
                    &ink_p,
                    &Stroke {
                        width: (s * 0.012).max(1.4),
                        line_cap: LineCap::Round,
                        ..Default::default()
                    },
                    xf,
                    None,
                );
            }
            Ok(true)
        }
        _ => Ok(false),
    }
}
