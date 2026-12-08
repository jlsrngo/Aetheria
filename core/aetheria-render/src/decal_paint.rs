//! M1 — Declarative 2D vector decal painter (`PaintSpec` -> RGBA8 via `tiny-skia`).
//! Pure CPU, deterministic across calls/processes (G1), strictly validated against
//! untrusted JSON inputs (G2) and op/canvas budgets (G3).

use serde::{Deserialize, Serialize};
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, PathBuilder, Pixmap,
    Point, Rect, SpreadMode, Stroke, Transform,
};

pub const MAX_DECAL_DIM: u32 = 1024;
pub const MAX_DECAL_OPS: usize = 256;
pub const MAX_REPEAT_COUNT: u32 = 64;
pub const MIN_COORD: f32 = -1024.0;
pub const MAX_COORD: f32 = 2048.0;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaintSpec {
    pub version: u32,
    pub size: [u32; 2],
    pub ops: Vec<PaintOp>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StrokeSpec {
    pub color: String,
    pub w: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum PaintOp {
    Fill {
        color: String,
    },
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        #[serde(default)]
        radius: f32,
        #[serde(default)]
        color: Option<String>,
        #[serde(default)]
        stroke: Option<StrokeSpec>,
    },
    Ellipse {
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        #[serde(default)]
        color: Option<String>,
        #[serde(default)]
        stroke: Option<StrokeSpec>,
    },
    Poly {
        points: Vec<[f32; 2]>,
        #[serde(default)]
        color: Option<String>,
        #[serde(default)]
        stroke: Option<StrokeSpec>,
    },
    Path {
        d: Vec<PathCmd>,
        #[serde(default)]
        fill: Option<String>,
        #[serde(default)]
        stroke: Option<StrokeSpec>,
    },
    GradLinear {
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        stops: Vec<(f32, String)>,
        #[serde(default)]
        rect: Option<[f32; 4]>,
    },
    Repeat {
        count: u32,
        dx: f32,
        dy: f32,
        op_ref: Box<PaintOp>,
    },
    BrushStroke {
        points: Vec<[f32; 2]>,
        color: String,
        width: f32,
        #[serde(default)]
        taper: f32,
        #[serde(default = "default_one")]
        opacity: f32,
    },
    Wash {
        cx: f32,
        cy: f32,
        r: f32,
        color: String,
        #[serde(default = "default_wash_op")]
        opacity: f32,
    },
    Hatch {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        spacing: f32,
        #[serde(default = "default_hatch_ang", alias = "angleDeg")]
        angle_deg: f32,
        color: String,
        #[serde(default = "default_one", alias = "strokeW")]
        stroke_w: f32,
        #[serde(default)]
        cross: bool,
    },
    Stitch {
        points: Vec<[f32; 2]>,
        color: String,
        #[serde(default = "default_dash", alias = "dashLen")]
        dash_len: f32,
        #[serde(default = "default_dash", alias = "gapLen")]
        gap_len: f32,
        #[serde(default = "default_one", alias = "strokeW")]
        stroke_w: f32,
    },
    FacePreset {
        #[serde(default = "default_eye_style", alias = "eyeStyle")]
        eye_style: String,
        #[serde(default = "default_iris", alias = "irisColor")]
        iris_color: String,
        #[serde(default = "default_one", alias = "lashWeight")]
        lash_weight: f32,
        #[serde(default = "default_wash_op", alias = "blushStrength")]
        blush_strength: f32,
        #[serde(default, alias = "browAngle")]
        brow_angle: f32,
        #[serde(default = "default_mouth", alias = "mouthShape")]
        mouth_shape: String,
        #[serde(default, alias = "faceLook", skip_serializing_if = "Option::is_none")]
        face_look: Option<crate::face_atlas::FaceLook>,
    },
}

fn default_one() -> f32 {
    1.0
}
fn default_wash_op() -> f32 {
    0.45
}
fn default_hatch_ang() -> f32 {
    45.0
}
fn default_dash() -> f32 {
    8.0
}
fn default_eye_style() -> String {
    "anime".to_string()
}
fn default_iris() -> String {
    "#355c9a".to_string()
}
fn default_mouth() -> String {
    "smile".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PathCmd {
    Close([String; 1]),
    MoveOrLine((String, f32, f32)),
    Cubic((String, f32, f32, f32, f32, f32, f32)),
}

pub fn parse_hex_color(s: &str, field: &str) -> Result<Color, String> {
    let raw = s.trim();
    if !raw.starts_with('#') || (raw.len() != 7 && raw.len() != 9) {
        return Err(format!(
            "[CHECK] field '{}' must be hex #RRGGBB or #RRGGBBAA (got '{}')",
            field, raw
        ));
    }
    let hex = &raw[1..];
    let r = u8::from_str_radix(&hex[0..2], 16).map_err(|_| {
        format!(
            "[CHECK] field '{}' invalid red hex: '{}'",
            field, raw
        )
    })?;
    let g = u8::from_str_radix(&hex[2..4], 16).map_err(|_| {
        format!(
            "[CHECK] field '{}' invalid green hex: '{}'",
            field, raw
        )
    })?;
    let b = u8::from_str_radix(&hex[4..6], 16).map_err(|_| {
        format!(
            "[CHECK] field '{}' invalid blue hex: '{}'",
            field, raw
        )
    })?;
    let a = if hex.len() == 8 {
        u8::from_str_radix(&hex[6..8], 16).map_err(|_| {
            format!(
                "[CHECK] field '{}' invalid alpha hex: '{}'",
                field, raw
            )
        })?
    } else {
        255
    };
    Ok(Color::from_rgba8(r, g, b, a))
}

fn check_coord(v: f32, field: &str) -> Result<(), String> {
    if !v.is_finite() || v < MIN_COORD || v > MAX_COORD {
        return Err(format!(
            "[CHECK] field '{}' out of bounds [{}; {}] or non-finite (got {:?})",
            field, MIN_COORD, MAX_COORD, v
        ));
    }
    Ok(())
}

fn check_pos_dim(v: f32, max_v: f32, field: &str) -> Result<(), String> {
    if !v.is_finite() || v <= 0.0 || v > max_v {
        return Err(format!(
            "[CHECK] field '{}' must be in (0; {}] (got {:?})",
            field, max_v, v
        ));
    }
    Ok(())
}

fn validate_stroke(s: &StrokeSpec, field: &str) -> Result<(), String> {
    parse_hex_color(&s.color, &format!("{}.color", field))?;
    check_pos_dim(s.w, 128.0, &format!("{}.w", field))?;
    Ok(())
}

fn validate_op(op: &PaintOp, idx: usize, allow_repeat: bool) -> Result<usize, String> {
    let prefix = format!("ops[{}]", idx);
    match op {
        PaintOp::Fill { color } => {
            parse_hex_color(color, &format!("{}.color", prefix))?;
            Ok(1)
        }
        PaintOp::Rect {
            x,
            y,
            w,
            h,
            radius,
            color,
            stroke,
        } => {
            check_coord(*x, &format!("{}.x", prefix))?;
            check_coord(*y, &format!("{}.y", prefix))?;
            check_pos_dim(*w, MAX_COORD, &format!("{}.w", prefix))?;
            check_pos_dim(*h, MAX_COORD, &format!("{}.h", prefix))?;
            if !radius.is_finite() || *radius < 0.0 || *radius > 512.0 {
                return Err(format!("[CHECK] {}.radius must be in [0; 512]", prefix));
            }
            if let Some(c) = color {
                parse_hex_color(c, &format!("{}.color", prefix))?;
            }
            if let Some(st) = stroke {
                validate_stroke(st, &format!("{}.stroke", prefix))?;
            }
            Ok(1)
        }
        PaintOp::Ellipse {
            cx,
            cy,
            rx,
            ry,
            color,
            stroke,
        } => {
            check_coord(*cx, &format!("{}.cx", prefix))?;
            check_coord(*cy, &format!("{}.cy", prefix))?;
            check_pos_dim(*rx, MAX_COORD, &format!("{}.rx", prefix))?;
            check_pos_dim(*ry, MAX_COORD, &format!("{}.ry", prefix))?;
            if let Some(c) = color {
                parse_hex_color(c, &format!("{}.color", prefix))?;
            }
            if let Some(st) = stroke {
                validate_stroke(st, &format!("{}.stroke", prefix))?;
            }
            Ok(1)
        }
        PaintOp::Poly {
            points,
            color,
            stroke,
        } => {
            if points.len() < 3 || points.len() > 128 {
                return Err(format!("[CHECK] {}.points must have 3..=128 points", prefix));
            }
            for (pi, &[px, py]) in points.iter().enumerate() {
                check_coord(px, &format!("{}.points[{}][0]", prefix, pi))?;
                check_coord(py, &format!("{}.points[{}][1]", prefix, pi))?;
            }
            if let Some(c) = color {
                parse_hex_color(c, &format!("{}.color", prefix))?;
            }
            if let Some(st) = stroke {
                validate_stroke(st, &format!("{}.stroke", prefix))?;
            }
            Ok(1)
        }
        PaintOp::Path { d, fill, stroke } => {
            if d.is_empty() || d.len() > 256 {
                return Err(format!("[CHECK] {}.d must have 1..=256 commands", prefix));
            }
            for (ci, cmd) in d.iter().enumerate() {
                match cmd {
                    PathCmd::Close([tag]) => {
                        if tag != "Z" && tag != "z" {
                            return Err(format!(
                                "[CHECK] {}.d[{}] unknown tag '{}'",
                                prefix, ci, tag
                            ));
                        }
                    }
                    PathCmd::MoveOrLine((tag, x, y)) => {
                        if tag != "M" && tag != "L" {
                            return Err(format!(
                                "[CHECK] {}.d[{}] tag '{}' must be M or L",
                                prefix, ci, tag
                            ));
                        }
                        check_coord(*x, &format!("{}.d[{}].x", prefix, ci))?;
                        check_coord(*y, &format!("{}.d[{}].y", prefix, ci))?;
                    }
                    PathCmd::Cubic((tag, x1, y1, x2, y2, x, y)) => {
                        if tag != "C" {
                            return Err(format!(
                                "[CHECK] {}.d[{}] tag '{}' must be C",
                                prefix, ci, tag
                            ));
                        }
                        for &v in &[*x1, *y1, *x2, *y2, *x, *y] {
                            check_coord(v, &format!("{}.d[{}]", prefix, ci))?;
                        }
                    }
                }
            }
            if let Some(c) = fill {
                parse_hex_color(c, &format!("{}.fill", prefix))?;
            }
            if let Some(st) = stroke {
                validate_stroke(st, &format!("{}.stroke", prefix))?;
            }
            Ok(1)
        }
        PaintOp::GradLinear {
            x0,
            y0,
            x1,
            y1,
            stops,
            rect,
        } => {
            check_coord(*x0, &format!("{}.x0", prefix))?;
            check_coord(*y0, &format!("{}.y0", prefix))?;
            check_coord(*x1, &format!("{}.x1", prefix))?;
            check_coord(*y1, &format!("{}.y1", prefix))?;
            if stops.len() < 2 || stops.len() > 16 {
                return Err(format!("[CHECK] {}.stops must have 2..=16 stops", prefix));
            }
            for (si, (pos, col)) in stops.iter().enumerate() {
                if !pos.is_finite() || *pos < 0.0 || *pos > 1.0 {
                    return Err(format!(
                        "[CHECK] {}.stops[{}].pos must be in [0; 1]",
                        prefix, si
                    ));
                }
                parse_hex_color(col, &format!("{}.stops[{}].color", prefix, si))?;
            }
            if let Some([rx, ry, rw, rh]) = rect {
                check_coord(*rx, &format!("{}.rect[0]", prefix))?;
                check_coord(*ry, &format!("{}.rect[1]", prefix))?;
                check_pos_dim(*rw, MAX_COORD, &format!("{}.rect[2]", prefix))?;
                check_pos_dim(*rh, MAX_COORD, &format!("{}.rect[3]", prefix))?;
            }
            Ok(1)
        }
        PaintOp::Repeat {
            count,
            dx,
            dy,
            op_ref,
        } => {
            if !allow_repeat {
                return Err(format!(
                    "[CHECK] nested {}.repeat is not allowed",
                    prefix
                ));
            }
            if *count == 0 || *count > MAX_REPEAT_COUNT {
                return Err(format!(
                    "[CHECK] {}.count must be 1..={} (got {})",
                    prefix, MAX_REPEAT_COUNT, count
                ));
            }
            check_coord(*dx, &format!("{}.dx", prefix))?;
            check_coord(*dy, &format!("{}.dy", prefix))?;
            validate_op(op_ref, idx, false)?;
            Ok(*count as usize)
        }
        other => {
            if let Some(n) = crate::decal_paint_brushes::validate_painterly_op(other, &prefix)? {
                Ok(n)
            } else {
                unreachable!()
            }
        }
    }
}

pub fn validate_paint_spec(spec: &PaintSpec) -> Result<(), String> {
    if spec.version != 1 {
        return Err(format!(
            "[CHECK] PaintSpec.version must be 1 (got {})",
            spec.version
        ));
    }
    let [w, h] = spec.size;
    if w == 0 || h == 0 || w > MAX_DECAL_DIM || h > MAX_DECAL_DIM {
        return Err(format!(
            "[CHECK] PaintSpec.size [{}, {}] must be within 1..={}",
            w, h, MAX_DECAL_DIM
        ));
    }
    if spec.ops.is_empty() || spec.ops.len() > MAX_DECAL_OPS {
        return Err(format!(
            "[CHECK] PaintSpec.ops count {} must be within 1..={}",
            spec.ops.len(),
            MAX_DECAL_OPS
        ));
    }
    let mut expanded_ops = 0usize;
    for (i, op) in spec.ops.iter().enumerate() {
        expanded_ops += validate_op(op, i, true)?;
        if expanded_ops > MAX_DECAL_OPS * 4 {
            return Err(format!(
                "[CHECK] total expanded operations {} exceeds limit {}",
                expanded_ops,
                MAX_DECAL_OPS * 4
            ));
        }
    }
    Ok(())
}

fn build_rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    if r <= 0.01 {
        return Rect::from_xywh(x, y, w, h).map(PathBuilder::from_rect);
    }
    let k = r * 0.55228475;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

fn apply_fill_and_stroke(
    pm: &mut Pixmap,
    path: &tiny_skia::Path,
    fill_hex: Option<&str>,
    stroke_spec: Option<&StrokeSpec>,
    xf: Transform,
) -> Result<(), String> {
    if let Some(hex) = fill_hex {
        let mut paint = Paint::default();
        paint.set_color(parse_hex_color(hex, "fill")?);
        paint.anti_alias = true;
        pm.fill_path(path, &paint, FillRule::Winding, xf, None);
    }
    if let Some(st) = stroke_spec {
        let mut paint = Paint::default();
        paint.set_color(parse_hex_color(&st.color, "stroke.color")?);
        paint.anti_alias = true;
        let stroke = Stroke {
            width: st.w,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        pm.stroke_path(path, &paint, &stroke, xf, None);
    }
    Ok(())
}

fn execute_op(pm: &mut Pixmap, op: &PaintOp, xf: Transform) -> Result<(), String> {
    match op {
        PaintOp::Fill { color } => {
            pm.fill(parse_hex_color(color, "fill.color")?);
        }
        PaintOp::Rect {
            x,
            y,
            w,
            h,
            radius,
            color,
            stroke,
        } => {
            if let Some(path) = build_rounded_rect_path(*x, *y, *w, *h, *radius) {
                apply_fill_and_stroke(pm, &path, color.as_deref(), stroke.as_ref(), xf)?;
            }
        }
        PaintOp::Ellipse {
            cx,
            cy,
            rx,
            ry,
            color,
            stroke,
        } => {
            if let Some(rect) = Rect::from_xywh(cx - rx, cy - ry, rx * 2.0, ry * 2.0) {
                if let Some(path) = PathBuilder::from_oval(rect) {
                    apply_fill_and_stroke(pm, &path, color.as_deref(), stroke.as_ref(), xf)?;
                }
            }
        }
        PaintOp::Poly {
            points,
            color,
            stroke,
        } => {
            let mut pb = PathBuilder::new();
            pb.move_to(points[0][0], points[0][1]);
            for pt in &points[1..] {
                pb.line_to(pt[0], pt[1]);
            }
            pb.close();
            if let Some(path) = pb.finish() {
                apply_fill_and_stroke(pm, &path, color.as_deref(), stroke.as_ref(), xf)?;
            }
        }
        PaintOp::Path { d, fill, stroke } => {
            let mut pb = PathBuilder::new();
            for cmd in d {
                match cmd {
                    PathCmd::Close(_) => pb.close(),
                    PathCmd::MoveOrLine((tag, x, y)) => {
                        if tag == "M" {
                            pb.move_to(*x, *y);
                        } else {
                            pb.line_to(*x, *y);
                        }
                    }
                    PathCmd::Cubic((_, x1, y1, x2, y2, x, y)) => {
                        pb.cubic_to(*x1, *y1, *x2, *y2, *x, *y);
                    }
                }
            }
            if let Some(path) = pb.finish() {
                apply_fill_and_stroke(pm, &path, fill.as_deref(), stroke.as_ref(), xf)?;
            }
        }
        PaintOp::GradLinear {
            x0,
            y0,
            x1,
            y1,
            stops,
            rect,
        } => {
            let mut g_stops = Vec::with_capacity(stops.len());
            for (pos, col) in stops {
                g_stops.push(GradientStop::new(*pos, parse_hex_color(col, "grad.stop")?));
            }
            let Some(shader) = LinearGradient::new(
                Point::from_xy(*x0, *y0),
                Point::from_xy(*x1, *y1),
                g_stops,
                SpreadMode::Pad,
                Transform::identity(),
            ) else {
                return Err("[CHECK] grad_linear failed to create shader".to_string());
            };
            let mut paint = Paint {
                shader,
                anti_alias: true,
                ..Default::default()
            };
            paint.anti_alias = true;
            let [rx, ry, rw, rh] =
                rect.unwrap_or([0.0, 0.0, pm.width() as f32, pm.height() as f32]);
            if let Some(r) = Rect::from_xywh(rx, ry, rw, rh) {
                let path = PathBuilder::from_rect(r);
                pm.fill_path(&path, &paint, FillRule::Winding, xf, None);
            }
        }
        PaintOp::Repeat {
            count,
            dx,
            dy,
            op_ref,
        } => {
            for k in 0..*count {
                let shift = xf.post_translate(*dx * k as f32, *dy * k as f32);
                execute_op(pm, op_ref, shift)?;
            }
        }
        other => {
            let _ = crate::decal_paint_brushes::execute_painterly_op(pm, other, xf)?;
        }
    }
    Ok(())
}

/// Validates `spec` and renders straight (un-premultiplied) RGBA8 bytes.
pub fn paint_to_rgba(spec: &PaintSpec) -> Result<Vec<u8>, String> {
    validate_paint_spec(spec)?;
    let [w, h] = spec.size;
    let mut pm =
        Pixmap::new(w, h).ok_or_else(|| format!("[CHECK] failed to allocate Pixmap {}x{}", w, h))?;
    for op in &spec.ops {
        execute_op(&mut pm, op, Transform::identity())?;
    }
    // Convert tiny-skia premultiplied RGBA -> straight RGBA8 for wgpu texture upload
    let raw = pm.data();
    let mut out = vec![0u8; raw.len()];
    for (src, dst) in raw.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        let a = src[3];
        if a == 0 {
            dst.copy_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            dst.copy_from_slice(src);
        } else {
            let af = a as f32 / 255.0;
            dst[0] = ((src[0] as f32 / af).round().clamp(0.0, 255.0)) as u8;
            dst[1] = ((src[1] as f32 / af).round().clamp(0.0, 255.0)) as u8;
            dst[2] = ((src[2] as f32 / af).round().clamp(0.0, 255.0)) as u8;
            dst[3] = a;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_cloak_decal() -> PaintSpec {
        PaintSpec {
            version: 1,
            size: [512, 512],
            ops: vec![
                PaintOp::Fill {
                    color: "#2b3a55".into(),
                },
                PaintOp::Rect {
                    x: 0.0,
                    y: 428.0,
                    w: 512.0,
                    h: 84.0,
                    radius: 0.0,
                    color: Some("#1d283d".into()),
                    stroke: None,
                },
                PaintOp::Rect {
                    x: 0.0,
                    y: 432.0,
                    w: 512.0,
                    h: 8.0,
                    radius: 0.0,
                    color: Some("#d6b45a".into()),
                    stroke: None,
                },
                PaintOp::Repeat {
                    count: 8,
                    dx: 64.0,
                    dy: 0.0,
                    op_ref: Box::new(PaintOp::Ellipse {
                        cx: 32.0,
                        cy: 472.0,
                        rx: 14.0,
                        ry: 18.0,
                        color: Some("#f1e3b0".into()),
                        stroke: Some(StrokeSpec {
                            color: "#8a2b36".into(),
                            w: 3.0,
                        }),
                    }),
                },
            ],
        }
    }

    #[test]
    fn g1_and_g3_decal_determinism_and_budget() {
        let spec = sample_cloak_decal();
        let t0 = std::time::Instant::now();
        let a = paint_to_rgba(&spec).expect("valid decal");
        let elapsed_ms = t0.elapsed().as_millis();
        let b = paint_to_rgba(&spec).expect("valid decal 2");
        assert_eq!(a.len(), 512 * 512 * 4);
        assert_eq!(
            a, b,
            "G1: identical PaintSpec must yield byte-identical RGBA"
        );
        assert!(
            elapsed_ms <= 500,
            "G3: 512x512 decal took {}ms (>500ms)",
            elapsed_ms
        );
    }

    #[test]
    fn g2_rejects_malicious_paint_specs_without_panic() {
        let bad_cases: Vec<PaintSpec> = vec![
            // 1. Canvas > 1024
            PaintSpec {
                version: 1,
                size: [2048, 512],
                ops: vec![PaintOp::Fill {
                    color: "#112233".into(),
                }],
            },
            // 2. Canvas 0
            PaintSpec {
                version: 1,
                size: [0, 512],
                ops: vec![PaintOp::Fill {
                    color: "#112233".into(),
                }],
            },
            // 3. Invalid hex color
            PaintSpec {
                version: 1,
                size: [64, 64],
                ops: vec![PaintOp::Fill {
                    color: "red".into(),
                }],
            },
            // 4. NaN coordinate
            PaintSpec {
                version: 1,
                size: [64, 64],
                ops: vec![PaintOp::Rect {
                    x: f32::NAN,
                    y: 0.0,
                    w: 10.0,
                    h: 10.0,
                    radius: 0.0,
                    color: Some("#ffffff".into()),
                    stroke: None,
                }],
            },
            // 5. +Infinity width
            PaintSpec {
                version: 1,
                size: [64, 64],
                ops: vec![PaintOp::Rect {
                    x: 0.0,
                    y: 0.0,
                    w: f32::INFINITY,
                    h: 10.0,
                    radius: 0.0,
                    color: Some("#ffffff".into()),
                    stroke: None,
                }],
            },
            // 6. Negative width
            PaintSpec {
                version: 1,
                size: [64, 64],
                ops: vec![PaintOp::Rect {
                    x: 0.0,
                    y: 0.0,
                    w: -5.0,
                    h: 10.0,
                    radius: 0.0,
                    color: Some("#ffffff".into()),
                    stroke: None,
                }],
            },
            // 7. Repeat count > 64
            PaintSpec {
                version: 1,
                size: [64, 64],
                ops: vec![PaintOp::Repeat {
                    count: 65,
                    dx: 1.0,
                    dy: 0.0,
                    op_ref: Box::new(PaintOp::Fill {
                        color: "#ffffff".into(),
                    }),
                }],
            },
            // 8. > 256 ops
            PaintSpec {
                version: 1,
                size: [64, 64],
                ops: (0..257)
                    .map(|_| PaintOp::Fill {
                        color: "#112233".into(),
                    })
                    .collect(),
            },
        ];
        for (idx, bad) in bad_cases.iter().enumerate() {
            let res = paint_to_rgba(bad);
            assert!(res.is_err(), "G2 case {} must be rejected", idx);
            assert!(res.unwrap_err().contains("[CHECK]"));
        }
    }

    #[test]
    fn painterly_brushes_wash_hatch_stitch_and_face_preset_are_deterministic() {
        let spec = PaintSpec {
            version: 1,
            size: [256, 256],
            ops: vec![
                PaintOp::Fill {
                    color: "#fde2d4".into(),
                },
                PaintOp::FacePreset {
                    eye_style: "anime".into(),
                    iris_color: "#2c64a8".into(),
                    lash_weight: 1.2,
                    blush_strength: 0.6,
                    brow_angle: 5.0,
                    mouth_shape: "smile".into(),
                    face_look: None,
                },
                PaintOp::Wash {
                    cx: 128.0,
                    cy: 190.0,
                    r: 42.0,
                    color: "#ff99aa".into(),
                    opacity: 0.35,
                },
                PaintOp::BrushStroke {
                    points: vec![[32.0, 220.0], [128.0, 232.0], [224.0, 220.0]],
                    color: "#223344".into(),
                    width: 6.0,
                    taper: 0.7,
                    opacity: 0.9,
                },
                PaintOp::Hatch {
                    x: 16.0,
                    y: 16.0,
                    w: 64.0,
                    h: 64.0,
                    spacing: 12.0,
                    angle_deg: 45.0,
                    color: "#334455".into(),
                    stroke_w: 1.5,
                    cross: true,
                },
                PaintOp::Stitch {
                    points: vec![[20.0, 240.0], [236.0, 240.0]],
                    color: "#f5d780".into(),
                    dash_len: 8.0,
                    gap_len: 6.0,
                    stroke_w: 2.0,
                },
            ],
        };
        let r1 = paint_to_rgba(&spec).expect("painterly render");
        let r2 = paint_to_rgba(&spec).expect("painterly render 2");
        assert_eq!(r1.len(), 256 * 256 * 4);
        assert_eq!(r1, r2);
    }
}
