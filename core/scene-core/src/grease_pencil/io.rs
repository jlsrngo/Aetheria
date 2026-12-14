//! Grease Pencil IO (kernel K-GP26 / D10): SVG export/import, PDF
//! storyboard export, and GLB line export of a datablock frame.
//! Coordinates: SVG/PDF use the datablock XY plane with Y flipped
//! (screen space); GLB uses glTF Y-up `(x, z, -y)`.

use super::{GpLayer, GpPoint, GpStroke, GreasePencilDatablock};
use std::collections::BTreeMap;

fn frame_strokes<'a>(
    datablock: &'a GreasePencilDatablock,
    frame: i32,
    preserve_bezier: bool,
) -> Vec<(usize, f32, GpStroke)> {
    // (layer_index, layer_opacity, evaluated stroke) for visible layers at `frame`.
    let params = geometry::grease_pencil::GpInterpolateParams::default();
    let mut out = Vec::new();
    for (li, layer) in datablock.layers.iter().enumerate() {
        let (eff_vis, group_opacity) = datablock.effective_layer_visibility_and_opacity(li);
        if !eff_vis {
            continue;
        }
        let needs_drawing_resolve = !datablock.drawings.is_empty()
            && layer.frames.values().any(|f| f.drawing_id.is_some());
        let cloned_owner;
        let layer_ref = if needs_drawing_resolve {
            cloned_owner = {
                let mut l = layer.clone();
                for fr in l.frames.values_mut() {
                    if fr.drawing_id.is_some() {
                        fr.strokes = fr.resolved_strokes(&datablock.drawings).to_vec();
                    }
                }
                l
            };
            &cloned_owner
        } else {
            layer
        };
        let props = layer_ref.layer_props_at(frame);
        let raw_strokes = layer_ref.strokes_at_interpolated(frame, &params);
        let mut bone_names = Vec::new();
        let mod_strokes: Vec<GpStroke> = raw_strokes
            .iter()
            .flat_map(|s| {
                datablock
                    .modifier_stack
                    .apply(s, frame, &layer.name, &mut bone_names)
            })
            .collect();
        let fx_strokes = super::fx::gp_apply_shader_fx(mod_strokes, &datablock.shader_fx);
        for mut stroke in fx_strokes {
            if !(preserve_bezier && stroke.curve_type == super::GpCurveType::Bezier) {
                stroke.points = stroke.evaluated_points(4);
            }
            if props.translation != [0.0, 0.0, 0.0]
                || props.rotation_deg.abs() > 1e-6
                || props.scale != [1.0, 1.0, 1.0]
            {
                let (sin_r, cos_r) = props.rotation_deg.to_radians().sin_cos();
                let xform = |co: [f32; 3]| -> [f32; 3] {
                    let sx = co[0] * props.scale[0];
                    let sy = co[1] * props.scale[1];
                    let sz = co[2] * props.scale[2];
                    [
                        sx * cos_r - sy * sin_r + props.translation[0],
                        sx * sin_r + sy * cos_r + props.translation[1],
                        sz + props.translation[2],
                    ]
                };
                for p in &mut stroke.points {
                    p.co = xform(p.co);
                    if let Some(hl) = p.handle_left.as_mut() {
                        *hl = xform(*hl);
                    }
                    if let Some(hr) = p.handle_right.as_mut() {
                        *hr = xform(*hr);
                    }
                }
            }
            out.push((li, props.opacity * group_opacity, stroke));
        }
    }
    out
}

fn avg_radius(stroke: &GpStroke) -> f32 {
    if stroke.points.is_empty() {
        return 0.0;
    }
    stroke.points.iter().map(|p| p.effective_radius()).sum::<f32>() / stroke.points.len() as f32
}

fn hex_color(c: [f32; 4]) -> String {
    let to_u8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    format!("#{:02X}{:02X}{:02X}", to_u8(c[0]), to_u8(c[1]), to_u8(c[2]))
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

const CLIP_W_MIN: f32 = 1e-4;

#[derive(Debug, Clone)]
enum ProjectedSeg {
    Line([f32; 2], [f32; 2]),
    Cubic([f32; 2], [f32; 2], [f32; 2], [f32; 2]),
}

fn clip_space_pt(p: [f32; 3], vp: glam::Mat4) -> glam::Vec4 {
    vp * glam::Vec4::new(p[0], p[2], -p[1], 1.0)
}

fn clip_in_front(c: glam::Vec4) -> bool {
    c.is_finite() && c.w >= CLIP_W_MIN && c.z >= 0.0
}

fn divide_clip_2d(c: glam::Vec4, w: f32, h: f32) -> Option<[f32; 2]> {
    if !clip_in_front(c) {
        return None;
    }
    let inv_w = 1.0 / c.w;
    Some([(c.x * inv_w * 0.5 + 0.5) * w, (c.y * inv_w * 0.5 + 0.5) * h])
}

fn clip_seg_halfspace(
    mut a: glam::Vec4,
    mut b: glam::Vec4,
    eval: impl Fn(glam::Vec4) -> f32,
) -> Option<(glam::Vec4, glam::Vec4)> {
    let da = eval(a);
    let db = eval(b);
    if !da.is_finite() || !db.is_finite() || (da < 0.0 && db < 0.0) {
        return None;
    }
    if da < 0.0 {
        let t = (da / (da - db)).clamp(0.0, 1.0);
        a = a.lerp(b, t);
    } else if db < 0.0 {
        let t = (da / (da - db)).clamp(0.0, 1.0);
        b = a.lerp(b, t);
    }
    Some((a, b))
}

fn clip_segment_near(a: glam::Vec4, b: glam::Vec4) -> Option<(glam::Vec4, glam::Vec4)> {
    let (a, b) = clip_seg_halfspace(a, b, |c| c.z)?;
    clip_seg_halfspace(a, b, |c| c.w - CLIP_W_MIN)
}

fn clip_poly_halfspace(pts: &[glam::Vec4], eval: impl Fn(glam::Vec4) -> f32) -> Vec<glam::Vec4> {
    if pts.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let n = pts.len();
    for i in 0..n {
        let cur = pts[i];
        let prev = pts[(i + n - 1) % n];
        let dc = eval(cur);
        let dp = eval(prev);
        if !dc.is_finite() || !dp.is_finite() {
            continue;
        }
        if dc >= 0.0 {
            if dp < 0.0 {
                let t = (dp / (dp - dc)).clamp(0.0, 1.0);
                out.push(prev.lerp(cur, t));
            }
            out.push(cur);
        } else if dp >= 0.0 {
            let t = (dp / (dp - dc)).clamp(0.0, 1.0);
            out.push(prev.lerp(cur, t));
        }
    }
    out
}

fn project_stroke_to_2d(
    stroke: &GpStroke,
    camera: Option<(&render_gpu::Camera3D, f32, f32)>,
) -> Vec<(Vec<ProjectedSeg>, bool)> {
    let pts = &stroke.points;
    if pts.len() < 2 {
        return Vec::new();
    }
    let Some((cam, w, h)) = camera else {
        let mut segs = Vec::new();
        if stroke.curve_type == super::GpCurveType::Bezier {
            let n = if stroke.cyclic { pts.len() } else { pts.len() - 1 };
            for i in 0..n {
                let a = &pts[i];
                let b = &pts[(i + 1) % pts.len()];
                let p0 = [a.co[0], a.co[1]];
                let c1 = a.handle_right.map_or(p0, |v| [v[0], v[1]]);
                let p1 = [b.co[0], b.co[1]];
                let c2 = b.handle_left.map_or(p1, |v| [v[0], v[1]]);
                segs.push(ProjectedSeg::Cubic(p0, c1, c2, p1));
            }
        } else {
            for i in 0..pts.len() - 1 {
                segs.push(ProjectedSeg::Line(
                    [pts[i].co[0], pts[i].co[1]],
                    [pts[i + 1].co[0], pts[i + 1].co[1]],
                ));
            }
            if stroke.cyclic && pts.len() > 2 {
                segs.push(ProjectedSeg::Line(
                    [pts[pts.len() - 1].co[0], pts[pts.len() - 1].co[1]],
                    [pts[0].co[0], pts[0].co[1]],
                ));
            }
        }
        return if segs.is_empty() {
            Vec::new()
        } else {
            vec![(segs, stroke.cyclic && pts.len() > 2)]
        };
    };

    let aspect = (w / h.max(1.0)).max(0.1);
    let vp = cam.view_proj(aspect);

    if stroke.curve_type == super::GpCurveType::Bezier {
        let all_in_front = pts.iter().all(|pt| {
            clip_in_front(clip_space_pt(pt.co, vp))
                && pt.handle_left.is_none_or(|hl| clip_in_front(clip_space_pt(hl, vp)))
                && pt.handle_right.is_none_or(|hr| clip_in_front(clip_space_pt(hr, vp)))
        });
        if all_in_front {
            let mut segs = Vec::new();
            let n = if stroke.cyclic { pts.len() } else { pts.len() - 1 };
            for i in 0..n {
                let a = &pts[i];
                let b = &pts[(i + 1) % pts.len()];
                if let (Some(p0), Some(c1), Some(c2), Some(p1)) = (
                    divide_clip_2d(clip_space_pt(a.co, vp), w, h),
                    divide_clip_2d(clip_space_pt(a.handle_right.unwrap_or(a.co), vp), w, h),
                    divide_clip_2d(clip_space_pt(b.handle_left.unwrap_or(b.co), vp), w, h),
                    divide_clip_2d(clip_space_pt(b.co, vp), w, h),
                ) {
                    segs.push(ProjectedSeg::Cubic(p0, c1, c2, p1));
                }
            }
            if !segs.is_empty() {
                return vec![(segs, stroke.cyclic && pts.len() > 2)];
            }
            return Vec::new();
        }
    }

    // Evaluate Bezier spans crossing the near plane cleanly before clip-space clipping.
    let poly_3d: Vec<[f32; 3]> = if stroke.curve_type == super::GpCurveType::Bezier {
        stroke.evaluated_points(8).into_iter().map(|p| p.co).collect()
    } else {
        pts.iter().map(|p| p.co).collect()
    };
    if poly_3d.len() < 2 {
        return Vec::new();
    }
    let clip_pts: Vec<glam::Vec4> = poly_3d.iter().map(|&p| clip_space_pt(p, vp)).collect();

    if stroke.cyclic && clip_pts.len() > 2 {
        let c1 = clip_poly_halfspace(&clip_pts, |c| c.z);
        let c2 = clip_poly_halfspace(&c1, |c| c.w - CLIP_W_MIN);
        let projected: Vec<[f32; 2]> = c2
            .into_iter()
            .filter_map(|c| divide_clip_2d(c, w, h))
            .collect();
        if projected.len() < 2 {
            return Vec::new();
        }
        let mut segs = Vec::with_capacity(projected.len());
        for i in 0..projected.len() {
            segs.push(ProjectedSeg::Line(
                projected[i],
                projected[(i + 1) % projected.len()],
            ));
        }
        return vec![(segs, projected.len() > 2)];
    }

    let mut subpaths: Vec<(Vec<ProjectedSeg>, bool)> = Vec::new();
    let mut cur: Vec<ProjectedSeg> = Vec::new();
    let mut prev_end: Option<[f32; 2]> = None;
    for i in 0..clip_pts.len() - 1 {
        let Some((ca, cb)) = clip_segment_near(clip_pts[i], clip_pts[i + 1]) else {
            if !cur.is_empty() {
                subpaths.push((std::mem::take(&mut cur), false));
            }
            prev_end = None;
            continue;
        };
        let (Some(pa), Some(pb)) = (divide_clip_2d(ca, w, h), divide_clip_2d(cb, w, h)) else {
            continue;
        };
        if let Some(pe) = prev_end {
            if (pe[0] - pa[0]).abs() > 1e-3 || (pe[1] - pa[1]).abs() > 1e-3 {
                if !cur.is_empty() {
                    subpaths.push((std::mem::take(&mut cur), false));
                }
            }
        }
        cur.push(ProjectedSeg::Line(pa, pb));
        prev_end = Some(pb);
    }
    if !cur.is_empty() {
        subpaths.push((cur, false));
    }
    subpaths
}

fn projected_subpaths_bounds(
    subpaths: &[(Vec<ProjectedSeg>, bool)],
    flip_y: bool,
    min: &mut (f32, f32),
    max: &mut (f32, f32),
) {
    let mut push_pt = |p: [f32; 2]| {
        let y = if flip_y { -p[1] } else { p[1] };
        min.0 = min.0.min(p[0]);
        min.1 = min.1.min(y);
        max.0 = max.0.max(p[0]);
        max.1 = max.1.max(y);
    };
    for (segs, _) in subpaths {
        for seg in segs {
            match *seg {
                ProjectedSeg::Line(a, b) => {
                    push_pt(a);
                    push_pt(b);
                }
                ProjectedSeg::Cubic(p0, c1, c2, p1) => {
                    push_pt(p0);
                    push_pt(c1);
                    push_pt(c2);
                    push_pt(p1);
                }
            }
        }
    }
}

fn format_svg_subpaths(subpaths: &[(Vec<ProjectedSeg>, bool)]) -> String {
    let mut d = String::new();
    for (si, (segs, closed)) in subpaths.iter().enumerate() {
        if segs.is_empty() {
            continue;
        }
        if si > 0 {
            d.push(' ');
        }
        let start = match segs[0] {
            ProjectedSeg::Line(a, _) | ProjectedSeg::Cubic(a, _, _, _) => a,
        };
        d.push_str(&format!("M{:.3} {:.3}", start[0], -start[1]));
        for seg in segs {
            match *seg {
                ProjectedSeg::Line(_, b) => {
                    d.push_str(&format!(" L{:.3} {:.3}", b[0], -b[1]));
                }
                ProjectedSeg::Cubic(_, c1, c2, b) => {
                    d.push_str(&format!(
                        " C{:.3} {:.3}, {:.3} {:.3}, {:.3} {:.3}",
                        c1[0], -c1[1], c2[0], -c2[1], b[0], -b[1]
                    ));
                }
            }
        }
        if *closed {
            d.push_str(" Z");
        }
    }
    d
}

/// Exports one frame to SVG (per-stroke paths + fill paths), optionally
/// projecting 3D coordinates through `camera` into `(width, height)` space.
pub fn gp_export_svg_with_camera(
    datablock: &GreasePencilDatablock,
    frame: i32,
    camera: Option<(&render_gpu::Camera3D, f32, f32)>,
) -> String {
    let strokes = frame_strokes(datablock, frame, true);
    let projected: Vec<_> = strokes
        .iter()
        .map(|(li, layer_op, s)| (*li, *layer_op, s, project_stroke_to_2d(s, camera)))
        .collect();
    let mut min = (f32::INFINITY, f32::INFINITY);
    let mut max = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for (_, _, _, subpaths) in &projected {
        projected_subpaths_bounds(subpaths, true, &mut min, &mut max);
    }
    if !min.0.is_finite() {
        min = (0.0, 0.0);
        max = (1.0, 1.0);
    }
    let pad = 0.1;
    let (vx, vy) = (min.0 - pad, min.1 - pad);
    let (vw, vh) = ((max.0 - min.0) + 2.0 * pad, (max.1 - min.1) + 2.0 * pad);
    let mut svg = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{vx:.3} {vy:.3} {vw:.3} {vh:.3}\">\n"
    );
    for (li, layer_op, stroke, subpaths) in &projected {
        if subpaths.is_empty() {
            continue;
        }
        let layer = &datablock.layers[*li];
        let d = format_svg_subpaths(subpaths);
        if d.is_empty() {
            continue;
        }
        if stroke.cyclic && stroke.fill_opacity > 0.0 {
            svg.push_str(&format!(
                "  <path id=\"{}\" d=\"{d}\" fill=\"{}\" fill-opacity=\"{:.3}\" stroke=\"none\"/>\n",
                xml_escape(&format!("{}-{}-fill", datablock.name, layer.name)),
                hex_color(stroke.fill_color),
                (stroke.fill_color[3] * stroke.fill_opacity * layer_op).clamp(0.0, 1.0),
            ));
        }
        let first = &stroke.points[0];
        let cap = if stroke.end_cap == super::GpCapType::Round {
            "round"
        } else {
            "square"
        };
        svg.push_str(&format!(
            "  <path id=\"{}\" d=\"{d}\" fill=\"none\" stroke=\"{}\" stroke-opacity=\"{:.3}\" stroke-width=\"{:.4}\" stroke-linecap=\"{cap}\"/>\n",
            xml_escape(&format!("{}-{}", datablock.name, layer.name)),
            hex_color(first.color),
            (first.color[3] * layer_op).clamp(0.0, 1.0),
            (avg_radius(stroke) * 2.0).max(0.0),
        ));
    }
    svg.push_str("</svg>\n");
    svg
}

/// Exports one frame to SVG (per-stroke paths + fill paths).
pub fn gp_export_svg(datablock: &GreasePencilDatablock, frame: i32) -> String {
    gp_export_svg_with_camera(datablock, frame, None)
}

fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    // Require a whitespace boundary so `d` does not match inside `id` or `stroke-width`.
    let bytes = tag.as_bytes();
    let nbytes = name.as_bytes();
    let mut i = 0;
    while i + nbytes.len() + 2 <= bytes.len() {
        if i > 0
            && bytes[i - 1].is_ascii_whitespace()
            && &bytes[i..i + nbytes.len()] == nbytes
            && bytes[i + nbytes.len()] == b'='
        {
            let q = bytes[i + nbytes.len() + 1];
            if q == b'"' || q == b'\'' {
                let start = i + nbytes.len() + 2;
                if let Some(rel_end) = tag[start..].find(q as char) {
                    return Some(&tag[start..start + rel_end]);
                }
            }
        }
        i += 1;
    }
    None
}

fn parse_hex_color(s: &str) -> Option<[f32; 4]> {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix('#') {
        if hex.len() == 6 {
            let r = u32::from_str_radix(&hex[0..2], 16).ok()? as f32 / 255.0;
            let g = u32::from_str_radix(&hex[2..4], 16).ok()? as f32 / 255.0;
            let b = u32::from_str_radix(&hex[4..6], 16).ok()? as f32 / 255.0;
            return Some([r, g, b, 1.0]);
        }
        if hex.len() == 3 {
            let r = u32::from_str_radix(&hex[0..1], 16).ok()? as f32 / 15.0;
            let g = u32::from_str_radix(&hex[1..2], 16).ok()? as f32 / 15.0;
            let b = u32::from_str_radix(&hex[2..3], 16).ok()? as f32 / 15.0;
            return Some([r, g, b, 1.0]);
        }
        return None;
    }
    match t.to_ascii_lowercase().as_str() {
        "black" => Some([0.0, 0.0, 0.0, 1.0]),
        "white" => Some([1.0, 1.0, 1.0, 1.0]),
        "red" => Some([1.0, 0.0, 0.0, 1.0]),
        "green" => Some([0.0, 0.502, 0.0, 1.0]),
        "lime" => Some([0.0, 1.0, 0.0, 1.0]),
        "blue" => Some([0.0, 0.0, 1.0, 1.0]),
        "yellow" => Some([1.0, 1.0, 0.0, 1.0]),
        "cyan" => Some([0.0, 1.0, 1.0, 1.0]),
        "magenta" => Some([1.0, 0.0, 1.0, 1.0]),
        "gray" | "grey" => Some([0.502, 0.502, 0.502, 1.0]),
        _ => None,
    }
}

struct ParsedSvgPath {
    points: Vec<GpPoint>,
    cyclic: bool,
    curve_type: super::GpCurveType,
}

fn svg_to_gp(p: (f64, f64)) -> [f32; 3] {
    [p.0 as f32, -p.1 as f32, 0.0]
}

fn svg_arc_to_cubics(
    start: (f64, f64),
    rx_in: f64,
    ry_in: f64,
    x_rot_deg: f64,
    large_arc: bool,
    sweep: bool,
    end: (f64, f64),
) -> Vec<((f64, f64), (f64, f64), (f64, f64))> {
    if (start.0 - end.0).abs() < 1e-12 && (start.1 - end.1).abs() < 1e-12 {
        return Vec::new();
    }
    let mut rx = rx_in.abs();
    let mut ry = ry_in.abs();
    if rx < 1e-12 || ry < 1e-12 {
        return vec![(start, end, end)];
    }
    let phi = x_rot_deg.to_radians();
    let (sin_phi, cos_phi) = phi.sin_cos();
    let dx2 = (start.0 - end.0) * 0.5;
    let dy2 = (start.1 - end.1) * 0.5;
    let x1p = cos_phi * dx2 + sin_phi * dy2;
    let y1p = -sin_phi * dx2 + cos_phi * dy2;

    let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
    }

    let rx2 = rx * rx;
    let ry2 = ry * ry;
    let x1p2 = x1p * x1p;
    let y1p2 = y1p * y1p;
    let num = (rx2 * ry2 - rx2 * y1p2 - ry2 * x1p2).max(0.0);
    let den = (rx2 * y1p2 + ry2 * x1p2).max(1e-18);
    let sign = if large_arc == sweep { -1.0 } else { 1.0 };
    let factor = sign * (num / den).sqrt();
    let cxp = factor * (rx * y1p) / ry;
    let cyp = factor * -(ry * x1p) / rx;

    let cx = cos_phi * cxp - sin_phi * cyp + (start.0 + end.0) * 0.5;
    let cy = sin_phi * cxp + cos_phi * cyp + (start.1 + end.1) * 0.5;

    let vec_angle = |ux: f64, uy: f64, vx: f64, vy: f64| -> f64 {
        let dot = ux * vx + uy * vy;
        let len = ((ux * ux + uy * uy) * (vx * vx + vy * vy)).sqrt().max(1e-18);
        let cos_v = (dot / len).clamp(-1.0, 1.0);
        let a = cos_v.acos();
        if ux * vy - uy * vx < 0.0 { -a } else { a }
    };

    let ux = (x1p - cxp) / rx;
    let uy = (y1p - cyp) / ry;
    let vx = (-x1p - cxp) / rx;
    let vy = (-y1p - cyp) / ry;
    let theta1 = vec_angle(1.0, 0.0, ux, uy);
    let mut dtheta = vec_angle(ux, uy, vx, vy);
    if !sweep && dtheta > 0.0 {
        dtheta -= std::f64::consts::TAU;
    } else if sweep && dtheta < 0.0 {
        dtheta += std::f64::consts::TAU;
    }

    let segs = (dtheta.abs() / std::f64::consts::FRAC_PI_2).ceil().max(1.0) as usize;
    let step = dtheta / segs as f64;
    let map_pt = |px: f64, py: f64| -> (f64, f64) {
        let sx = rx * px;
        let sy = ry * py;
        (
            cos_phi * sx - sin_phi * sy + cx,
            sin_phi * sx + cos_phi * sy + cy,
        )
    };

    let mut out = Vec::with_capacity(segs);
    for i in 0..segs {
        let t1 = theta1 + i as f64 * step;
        let t2 = t1 + step;
        let alpha = (4.0 / 3.0) * ((t2 - t1) * 0.25).tan();
        let (s1, c1) = t1.sin_cos();
        let (s2, c2) = t2.sin_cos();
        let cp1 = map_pt(c1 - alpha * s1, s1 + alpha * c1);
        let cp2 = map_pt(c2 + alpha * s2, s2 - alpha * c2);
        let seg_end = if i + 1 == segs { end } else { map_pt(c2, s2) };
        out.push((cp1, cp2, seg_end));
    }
    out
}

fn parse_path_d_ex(d: &str) -> Vec<ParsedSvgPath> {
    // Tokenize commands and numbers; supports M/L/H/V/C/S/Q/T/A/Z abs+rel.
    let mut toks: Vec<(char, f64)> = Vec::new();
    let mut cur_num = String::new();
    let flush = |num: &mut String, toks: &mut Vec<(char, f64)>| {
        if !num.is_empty() {
            if let Ok(v) = num.parse::<f64>() {
                toks.push(('n', v));
            }
            num.clear();
        }
    };
    for c in d.chars() {
        if (c == 'e' || c == 'E') && !cur_num.is_empty() && !cur_num.ends_with(['e', 'E']) {
            cur_num.push(c);
        } else if c.is_ascii_alphabetic() {
            flush(&mut cur_num, &mut toks);
            toks.push((c, 0.0));
        } else if c == '-' || c == '+' || c == '.' || c.is_ascii_digit() {
            if (c == '-' || c == '+')
                && !cur_num.is_empty()
                && cur_num != "-"
                && cur_num != "+"
                && !cur_num.ends_with(['e', 'E'])
            {
                flush(&mut cur_num, &mut toks);
            } else if c == '.' && cur_num.contains('.') {
                flush(&mut cur_num, &mut toks);
            }
            cur_num.push(c);
        } else {
            flush(&mut cur_num, &mut toks);
        }
    }
    flush(&mut cur_num, &mut toks);

    let mut strokes: Vec<ParsedSvgPath> = Vec::new();
    let mut cur: Vec<GpPoint> = Vec::new();
    let mut pos = (0.0f64, 0.0f64);
    let mut subpath_start = (0.0f64, 0.0f64);
    let mut has_curves = false;
    let mut last_cubic_cp2: Option<(f64, f64)> = None;
    let mut last_quad_cp: Option<(f64, f64)> = None;
    let mut cmd = 'M';
    let mut nums: Vec<f64> = Vec::new();

    let push_pt = |cur: &mut Vec<GpPoint>, p: (f64, f64)| {
        let c = svg_to_gp(p);
        cur.push(GpPoint::new(c[0], c[1], c[2]));
    };
    let push_cubic = |cur: &mut Vec<GpPoint>,
                      cp1: (f64, f64),
                      cp2: (f64, f64),
                      end: (f64, f64),
                      pos: &mut (f64, f64),
                      has_curves: &mut bool| {
        if cur.is_empty() {
            let s = svg_to_gp(*pos);
            cur.push(GpPoint::new(s[0], s[1], s[2]));
        }
        if let Some(prev) = cur.last_mut() {
            prev.handle_right = Some(svg_to_gp(cp1));
        }
        let ec = svg_to_gp(end);
        let mut gp = GpPoint::new(ec[0], ec[1], ec[2]);
        gp.handle_left = Some(svg_to_gp(cp2));
        cur.push(gp);
        *pos = end;
        *has_curves = true;
    };

    let mut process = |cmd: char,
                         nums: &mut Vec<f64>,
                         cur: &mut Vec<GpPoint>,
                         pos: &mut (f64, f64),
                         subpath_start: &mut (f64, f64),
                         has_curves: &mut bool,
                         last_cubic_cp2: &mut Option<(f64, f64)>,
                         last_quad_cp: &mut Option<(f64, f64)>,
                         strokes: &mut Vec<ParsedSvgPath>| {
        let rel = cmd.is_lowercase();
        let up = cmd.to_ascii_uppercase();
        let take = |v: &mut Vec<f64>, k: usize, fallback: f64| -> Vec<f64> {
            let mut out = Vec::with_capacity(k);
            for _ in 0..k {
                out.push(if v.is_empty() { fallback } else { v.remove(0) });
            }
            out
        };
        match up {
            'M' => {
                let mut first = true;
                while nums.len() >= 2 {
                    let p = take(nums, 2, 0.0);
                    *pos = if rel { (pos.0 + p[0], pos.1 + p[1]) } else { (p[0], p[1]) };
                    if first {
                        if !cur.is_empty() {
                            let ct = if *has_curves {
                                super::GpCurveType::Bezier
                            } else {
                                super::GpCurveType::Poly
                            };
                            strokes.push(ParsedSvgPath {
                                points: std::mem::take(cur),
                                cyclic: false,
                                curve_type: ct,
                            });
                            *has_curves = false;
                        }
                        *subpath_start = *pos;
                        first = false;
                    }
                    push_pt(cur, *pos);
                }
                *last_cubic_cp2 = None;
                *last_quad_cp = None;
            }
            'L' => {
                while nums.len() >= 2 {
                    let p = take(nums, 2, 0.0);
                    *pos = if rel { (pos.0 + p[0], pos.1 + p[1]) } else { (p[0], p[1]) };
                    push_pt(cur, *pos);
                }
                *last_cubic_cp2 = None;
                *last_quad_cp = None;
            }
            'H' => {
                while !nums.is_empty() {
                    let p = take(nums, 1, 0.0);
                    pos.0 = if rel { pos.0 + p[0] } else { p[0] };
                    push_pt(cur, *pos);
                }
                *last_cubic_cp2 = None;
                *last_quad_cp = None;
            }
            'V' => {
                while !nums.is_empty() {
                    let p = take(nums, 1, 0.0);
                    pos.1 = if rel { pos.1 + p[0] } else { p[0] };
                    push_pt(cur, *pos);
                }
                *last_cubic_cp2 = None;
                *last_quad_cp = None;
            }
            'C' => {
                while nums.len() >= 6 {
                    let p = take(nums, 6, 0.0);
                    let cp1 = if rel { (pos.0 + p[0], pos.1 + p[1]) } else { (p[0], p[1]) };
                    let cp2 = if rel { (pos.0 + p[2], pos.1 + p[3]) } else { (p[2], p[3]) };
                    let end = if rel { (pos.0 + p[4], pos.1 + p[5]) } else { (p[4], p[5]) };
                    push_cubic(cur, cp1, cp2, end, pos, has_curves);
                    *last_cubic_cp2 = Some(cp2);
                    *last_quad_cp = None;
                }
            }
            'S' => {
                while nums.len() >= 4 {
                    let p = take(nums, 4, 0.0);
                    let cp1 = match *last_cubic_cp2 {
                        Some(prev) => (2.0 * pos.0 - prev.0, 2.0 * pos.1 - prev.1),
                        None => *pos,
                    };
                    let cp2 = if rel { (pos.0 + p[0], pos.1 + p[1]) } else { (p[0], p[1]) };
                    let end = if rel { (pos.0 + p[2], pos.1 + p[3]) } else { (p[2], p[3]) };
                    push_cubic(cur, cp1, cp2, end, pos, has_curves);
                    *last_cubic_cp2 = Some(cp2);
                    *last_quad_cp = None;
                }
            }
            'Q' => {
                while nums.len() >= 4 {
                    let p = take(nums, 4, 0.0);
                    let qcp = if rel { (pos.0 + p[0], pos.1 + p[1]) } else { (p[0], p[1]) };
                    let end = if rel { (pos.0 + p[2], pos.1 + p[3]) } else { (p[2], p[3]) };
                    let cp1 = (
                        (pos.0 + 2.0 * qcp.0) / 3.0,
                        (pos.1 + 2.0 * qcp.1) / 3.0,
                    );
                    let cp2 = (
                        (end.0 + 2.0 * qcp.0) / 3.0,
                        (end.1 + 2.0 * qcp.1) / 3.0,
                    );
                    push_cubic(cur, cp1, cp2, end, pos, has_curves);
                    *last_quad_cp = Some(qcp);
                    *last_cubic_cp2 = None;
                }
            }
            'T' => {
                while nums.len() >= 2 {
                    let p = take(nums, 2, 0.0);
                    let qcp = match *last_quad_cp {
                        Some(prev) => (2.0 * pos.0 - prev.0, 2.0 * pos.1 - prev.1),
                        None => *pos,
                    };
                    let end = if rel { (pos.0 + p[0], pos.1 + p[1]) } else { (p[0], p[1]) };
                    let cp1 = (
                        (pos.0 + 2.0 * qcp.0) / 3.0,
                        (pos.1 + 2.0 * qcp.1) / 3.0,
                    );
                    let cp2 = (
                        (end.0 + 2.0 * qcp.0) / 3.0,
                        (end.1 + 2.0 * qcp.1) / 3.0,
                    );
                    push_cubic(cur, cp1, cp2, end, pos, has_curves);
                    *last_quad_cp = Some(qcp);
                    *last_cubic_cp2 = None;
                }
            }
            'A' => {
                while nums.len() >= 7 {
                    let p = take(nums, 7, 0.0);
                    let end = if rel { (pos.0 + p[5], pos.1 + p[6]) } else { (p[5], p[6]) };
                    let cubics = svg_arc_to_cubics(
                        *pos,
                        p[0],
                        p[1],
                        p[2],
                        p[3] != 0.0,
                        p[4] != 0.0,
                        end,
                    );
                    for (cp1, cp2, seg_end) in cubics {
                        push_cubic(cur, cp1, cp2, seg_end, pos, has_curves);
                    }
                    *pos = end;
                    *last_cubic_cp2 = None;
                    *last_quad_cp = None;
                }
            }
            'Z' => {
                *last_cubic_cp2 = None;
                *last_quad_cp = None;
                if !cur.is_empty() {
                    if *has_curves && cur.len() >= 2 {
                        let first_co = cur[0].co;
                        let last_co = cur.last().unwrap().co;
                        let d2 = (first_co[0] - last_co[0]).powi(2)
                            + (first_co[1] - last_co[1]).powi(2)
                            + (first_co[2] - last_co[2]).powi(2);
                        if d2 < 1e-8 {
                            let last_hl = cur.pop().and_then(|lp| lp.handle_left);
                            if cur[0].handle_left.is_none() {
                                cur[0].handle_left = last_hl;
                            }
                        }
                    }
                    let ct = if *has_curves {
                        super::GpCurveType::Bezier
                    } else {
                        super::GpCurveType::Poly
                    };
                    strokes.push(ParsedSvgPath {
                        points: std::mem::take(cur),
                        cyclic: true,
                        curve_type: ct,
                    });
                    *has_curves = false;
                    *pos = *subpath_start;
                }
            }
            _ => {}
        }
        nums.clear();
    };
    for &(kind, val) in &toks {
        if kind != 'n' {
            process(
                cmd,
                &mut nums,
                &mut cur,
                &mut pos,
                &mut subpath_start,
                &mut has_curves,
                &mut last_cubic_cp2,
                &mut last_quad_cp,
                &mut strokes,
            );
            cmd = kind;
            if cmd.to_ascii_uppercase() == 'Z' {
                process(
                    cmd,
                    &mut nums,
                    &mut cur,
                    &mut pos,
                    &mut subpath_start,
                    &mut has_curves,
                    &mut last_cubic_cp2,
                    &mut last_quad_cp,
                    &mut strokes,
                );
            }
        } else {
            nums.push(val);
        }
    }
    process(
        cmd,
        &mut nums,
        &mut cur,
        &mut pos,
        &mut subpath_start,
        &mut has_curves,
        &mut last_cubic_cp2,
        &mut last_quad_cp,
        &mut strokes,
    );
    if !cur.is_empty() {
        let ct = if has_curves {
            super::GpCurveType::Bezier
        } else {
            super::GpCurveType::Poly
        };
        strokes.push(ParsedSvgPath {
            points: cur,
            cyclic: false,
            curve_type: ct,
        });
    }
    strokes
}

fn ellipse_bezier_points(cx: f64, cy: f64, rx: f64, ry: f64) -> Vec<GpPoint> {
    const KAPPA: f64 = 0.552_284_749_8;
    let kx = rx * KAPPA;
    let ky = ry * KAPPA;
    let pt = |x: f64, y: f64, hl: (f64, f64), hr: (f64, f64)| -> GpPoint {
        let co = svg_to_gp((x, y));
        let mut gp = GpPoint::new(co[0], co[1], co[2]);
        gp.handle_left = Some(svg_to_gp(hl));
        gp.handle_right = Some(svg_to_gp(hr));
        gp
    };
    vec![
        pt(cx + rx, cy, (cx + rx, cy - ky), (cx + rx, cy + ky)),
        pt(cx, cy + ry, (cx + kx, cy + ry), (cx - kx, cy + ry)),
        pt(cx - rx, cy, (cx - rx, cy + ky), (cx - rx, cy - ky)),
        pt(cx, cy - ry, (cx - kx, cy - ry), (cx + kx, cy - ry)),
    ]
}

/// Imports SVG paths, polylines/polygons, and primitives (`<rect>`,
/// `<circle>`, `<ellipse>`, `<line>`) into datablock strokes (XY plane,
/// z=0; SVG Y is flipped back). Preserves cubic/quadratic/arc curves as
/// `GpCurveType::Bezier` handles and distinguishes fill-only styling.
pub fn gp_import_svg(svg: &str, template: &GpStroke) -> Vec<GpStroke> {
    let mut out: Vec<GpStroke> = Vec::new();
    let mut rest = svg;
    while let Some(start) = rest.find('<') {
        let after = &rest[start + 1..];
        let tag_end = after.find('>').unwrap_or(after.len());
        let tag = &after[..tag_end];
        rest = &after[tag_end..];
        let tag_name = tag
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or("");
        let mut mk_points = |mut pts: Vec<GpPoint>, cyclic: bool, curve_type: super::GpCurveType| {
            if pts.len() < 2 {
                return;
            }
            let mut s = template.clone();
            if let Some(t) = template.points.first() {
                for p in &mut pts {
                    p.color = t.color;
                    p.radius = t.effective_radius();
                }
            }
            s.points = pts;
            s.curve_type = curve_type;

            let stroke_attr = attr(tag, "stroke").map(str::trim);
            let is_stroke_none = stroke_attr.is_some_and(|v| v.eq_ignore_ascii_case("none"));
            if !is_stroke_none {
                if let Some(col) = stroke_attr.and_then(parse_hex_color) {
                    for p in &mut s.points {
                        p.color[0] = col[0];
                        p.color[1] = col[1];
                        p.color[2] = col[2];
                    }
                }
                if let Some(o) = attr(tag, "stroke-opacity").and_then(|v| v.parse::<f32>().ok()) {
                    for p in &mut s.points {
                        p.color[3] = o.clamp(0.0, 1.0);
                    }
                }
            }
            if let Some(w) = attr(tag, "stroke-width").and_then(|v| v.parse::<f32>().ok()) {
                for p in &mut s.points {
                    p.radius = w * 0.5;
                }
            }

            let fill_attr = attr(tag, "fill").map(str::trim);
            let mut has_fill = false;
            if let Some(fv) = fill_attr {
                if fv.eq_ignore_ascii_case("none") {
                    s.fill_opacity = 0.0;
                } else if let Some(fill) = parse_hex_color(fv) {
                    s.fill_color = fill;
                    s.fill_opacity = attr(tag, "fill-opacity")
                        .and_then(|v| v.parse::<f32>().ok())
                        .unwrap_or(1.0)
                        .clamp(0.0, 1.0);
                    has_fill = s.fill_opacity > 0.0;
                }
            }
            s.cyclic = cyclic || (is_stroke_none && has_fill);
            out.push(s);
        };
        let mk_poly = |pts: Vec<[f32; 3]>, cyclic: bool, mk_points: &mut dyn FnMut(Vec<GpPoint>, bool, super::GpCurveType)| {
            let gps: Vec<GpPoint> = pts
                .into_iter()
                .map(|c| GpPoint::new(c[0], c[1], c[2]))
                .collect();
            mk_points(gps, cyclic, super::GpCurveType::Poly);
        };

        let attr_f64 = |name: &str, default: f64| -> f64 {
            attr(tag, name)
                .and_then(|v| v.trim().parse::<f64>().ok())
                .unwrap_or(default)
        };

        match tag_name {
            "path" => {
                if let Some(d) = attr(tag, "d") {
                    for parsed in parse_path_d_ex(d) {
                        mk_points(parsed.points, parsed.cyclic, parsed.curve_type);
                    }
                }
            }
            "polyline" | "polygon" => {
                if let Some(pts_str) = attr(tag, "points") {
                    let nums: Vec<f64> = pts_str
                        .split(|c: char| c == ',' || c.is_whitespace())
                        .filter(|s| !s.is_empty())
                        .filter_map(|s| s.parse().ok())
                        .collect();
                    let pts: Vec<[f32; 3]> = nums
                        .chunks_exact(2)
                        .map(|p| svg_to_gp((p[0], p[1])))
                        .collect();
                    mk_poly(pts, tag_name == "polygon", &mut mk_points);
                }
            }
            "rect" => {
                let x = attr_f64("x", 0.0);
                let y = attr_f64("y", 0.0);
                let w = attr_f64("width", 0.0);
                let h = attr_f64("height", 0.0);
                if w > 0.0 && h > 0.0 {
                    let pts = vec![
                        svg_to_gp((x, y)),
                        svg_to_gp((x + w, y)),
                        svg_to_gp((x + w, y + h)),
                        svg_to_gp((x, y + h)),
                    ];
                    mk_poly(pts, true, &mut mk_points);
                }
            }
            "circle" => {
                let cx = attr_f64("cx", 0.0);
                let cy = attr_f64("cy", 0.0);
                let r = attr_f64("r", 0.0);
                if r > 0.0 {
                    mk_points(
                        ellipse_bezier_points(cx, cy, r, r),
                        true,
                        super::GpCurveType::Bezier,
                    );
                }
            }
            "ellipse" => {
                let cx = attr_f64("cx", 0.0);
                let cy = attr_f64("cy", 0.0);
                let rx = attr_f64("rx", 0.0);
                let ry = attr_f64("ry", 0.0);
                if rx > 0.0 && ry > 0.0 {
                    mk_points(
                        ellipse_bezier_points(cx, cy, rx, ry),
                        true,
                        super::GpCurveType::Bezier,
                    );
                }
            }
            "line" => {
                let x1 = attr_f64("x1", 0.0);
                let y1 = attr_f64("y1", 0.0);
                let x2 = attr_f64("x2", 0.0);
                let y2 = attr_f64("y2", 0.0);
                let pts = vec![svg_to_gp((x1, y1)), svg_to_gp((x2, y2))];
                mk_poly(pts, false, &mut mk_points);
            }
            _ => {}
        }
    }
    out
}

fn render_pdf_page(
    datablock: &GreasePencilDatablock,
    frame: i32,
    camera: Option<(&render_gpu::Camera3D, f32, f32)>,
) -> (f32, f32, String, String) {
    let strokes = frame_strokes(datablock, frame, true);
    let projected: Vec<_> = strokes
        .iter()
        .map(|(li, layer_op, s)| (*li, *layer_op, s, project_stroke_to_2d(s, camera)))
        .collect();
    let mut min = (f32::INFINITY, f32::INFINITY);
    let mut max = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for (_, _, _, subpaths) in &projected {
        projected_subpaths_bounds(subpaths, false, &mut min, &mut max);
    }
    if !min.0.is_finite() {
        min = (0.0, 0.0);
        max = (612.0, 792.0);
    }
    let margin = 36.0f32;
    let page_w = (max.0 - min.0) + 2.0 * margin;
    let page_h = (max.1 - min.1) + 2.0 * margin;
    let mut content = String::new();
    let mut gs_map: BTreeMap<String, usize> = BTreeMap::new();
    let mut gs_order: Vec<String> = Vec::new();
    let mut ensure_gs = |alpha: f32| -> usize {
        let key = format!("{:.3}", alpha.clamp(0.0, 1.0));
        if let Some(&idx) = gs_map.get(&key) {
            idx
        } else {
            let idx = gs_order.len();
            gs_map.insert(key.clone(), idx);
            gs_order.push(key);
            idx
        }
    };
    let mut wrote_gs = false;
    for (li, layer_op, stroke, subpaths) in &projected {
        let _layer = &datablock.layers[*li];
        let pts = &stroke.points;
        if pts.len() < 2 || subpaths.is_empty() {
            continue;
        }
        let xy = |p: [f32; 2]| (p[0] - min.0 + margin, page_h - (p[1] - min.1 + margin));
        let mut path = String::new();
        for (si, (segs, _)) in subpaths.iter().enumerate() {
            if segs.is_empty() {
                continue;
            }
            if si > 0 {
                path.push('\n');
            }
            let start = match segs[0] {
                ProjectedSeg::Line(a, _) | ProjectedSeg::Cubic(a, _, _, _) => a,
            };
            let (x0, y0) = xy(start);
            path.push_str(&format!("{x0:.2} {y0:.2} m"));
            for seg in segs {
                match *seg {
                    ProjectedSeg::Line(_, b) => {
                        let (px, py) = xy(b);
                        path.push_str(&format!("\n{px:.2} {py:.2} l"));
                    }
                    ProjectedSeg::Cubic(_, c1, c2, b) => {
                        let (c1x, c1y) = xy(c1);
                        let (c2x, c2y) = xy(c2);
                        let (px, py) = xy(b);
                        path.push_str(&format!(
                            "\n{c1x:.2} {c1y:.2} {c2x:.2} {c2y:.2} {px:.2} {py:.2} c"
                        ));
                    }
                }
            }
        }
        let is_closed = subpaths.len() == 1 && subpaths[0].1;
        if stroke.cyclic && is_closed && stroke.fill_opacity > 0.0 {
            let c = stroke.fill_color;
            let fill_alpha = (c[3] * stroke.fill_opacity * *layer_op).clamp(0.0, 1.0);
            let gs_idx = ensure_gs(fill_alpha);
            wrote_gs = true;
            content.push_str(&format!(
                "/GS{gs_idx} gs\n{:.3} {:.3} {:.3} rg\n{h}\nf\n",
                c[0],
                c[1],
                c[2],
                h = path.clone() + "\nh"
            ));
        }
        let first = &pts[0];
        let stroke_alpha = (first.color[3] * first.opacity * *layer_op).clamp(0.0, 1.0);
        let gs_idx = ensure_gs(stroke_alpha);
        wrote_gs = true;
        content.push_str(&format!(
            "/GS{gs_idx} gs\n{:.3} {:.3} {:.3} RG\n{:.3} w\n{}\nS\n",
            first.color[0],
            first.color[1],
            first.color[2],
            (avg_radius(stroke) * 2.0).max(0.35),
            path,
        ));
    }
    if !wrote_gs {
        ensure_gs(1.0);
    }
    let mut gs_dict = String::from("<< ");
    for (idx, a) in gs_order.iter().enumerate() {
        gs_dict.push_str(&format!("/GS{idx} << /Type /ExtGState /ca {a} /CA {a} >> "));
    }
    gs_dict.push_str(">>");
    (page_w, page_h, content, gs_dict)
}

/// Exports multiple frames into a multipage PDF storyboard document
/// (1 `/Page` object per frame under `/Pages`) with `/ExtGState` alpha
/// opacity dictionaries (`/ca` and `/CA`) for stroke & fill transparency.
pub fn gp_export_pdf_multipage(
    datablock: &GreasePencilDatablock,
    frames: &[i32],
    camera: Option<(&render_gpu::Camera3D, f32, f32)>,
) -> Vec<u8> {
    let mut kids: Vec<String> = Vec::with_capacity(frames.len());
    let mut page_objs: Vec<String> = Vec::with_capacity(frames.len() * 2);
    for (pi, &frame) in frames.iter().enumerate() {
        let page_id = 3 + pi * 2;
        let content_id = page_id + 1;
        kids.push(format!("{page_id} 0 R"));
        let (page_w, page_h, content, gs_dict) = render_pdf_page(datablock, frame, camera);
        page_objs.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {page_w:.2} {page_h:.2}] /Contents {content_id} 0 R /Resources << /ExtGState {gs_dict} >> >>"
        ));
        page_objs.push(format!(
            "<< /Length {} >>\nstream\n{}\nendstream",
            content.len(),
            content
        ));
    }
    let mut objects: Vec<String> = Vec::with_capacity(2 + page_objs.len());
    objects.push("<< /Type /Catalog /Pages 2 0 R >>".to_string());
    objects.push(format!(
        "<< /Type /Pages /Kids [{}] /Count {} >>",
        kids.join(" "),
        frames.len()
    ));
    objects.extend(page_objs);

    let mut pdf: Vec<u8> = Vec::new();
    pdf.extend_from_slice(b"%PDF-1.4\n");
    let mut offsets: Vec<usize> = Vec::new();
    for (i, obj) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{}\nendobj\n", i + 1, obj).as_bytes());
    }
    let xref_pos = pdf.len();
    let mut xref = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for off in &offsets {
        xref.push_str(&format!("{off:010} 00000 n \n"));
    }
    xref.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n",
        objects.len() + 1
    ));
    pdf.extend_from_slice(xref.as_bytes());
    pdf
}

/// Exports one frame to a minimal PDF storyboard page (vector paths),
/// optionally projecting 3D coordinates through `camera`.
pub fn gp_export_pdf_with_camera(
    datablock: &GreasePencilDatablock,
    frame: i32,
    camera: Option<(&render_gpu::Camera3D, f32, f32)>,
) -> Vec<u8> {
    gp_export_pdf_multipage(datablock, &[frame], camera)
}

/// Exports one frame to a minimal PDF storyboard page (vector paths).
pub fn gp_export_pdf(datablock: &GreasePencilDatablock, frame: i32) -> Vec<u8> {
    gp_export_pdf_with_camera(datablock, frame, None)
}

/// Exports one frame as a glTF 2.0 binary (GLB) with `LINES` (`mode: 1`)
/// primitives per stroke, `TRIANGLES` (`mode: 4`) primitives for cyclic
/// fills, required `min`/`max` `POSITION` accessor bounds, and `materials`.
pub fn gp_export_glb(datablock: &GreasePencilDatablock, frame: i32) -> Vec<u8> {
    let strokes = frame_strokes(datablock, frame, false);
    let mut bin: Vec<u8> = Vec::new();
    let mut accessors: Vec<serde_json::Value> = Vec::new();
    let mut buffer_views: Vec<serde_json::Value> = Vec::new();
    let mut meshes: Vec<serde_json::Value> = Vec::new();
    let mut nodes: Vec<serde_json::Value> = Vec::new();
    let mut materials: Vec<serde_json::Value> = Vec::new();
    if datablock.materials.is_empty() {
        materials.push(serde_json::json!({
            "name": "pencil",
            "pbrMetallicRoughness": {
                "baseColorFactor": [1.0, 1.0, 1.0, 1.0],
                "metallicFactor": 0.0,
                "roughnessFactor": 1.0
            },
            "alphaMode": "BLEND",
            "doubleSided": true
        }));
    } else {
        for mat_name in &datablock.materials {
            materials.push(serde_json::json!({
                "name": mat_name,
                "pbrMetallicRoughness": {
                    "baseColorFactor": [1.0, 1.0, 1.0, 1.0],
                    "metallicFactor": 0.0,
                    "roughnessFactor": 1.0
                },
                "alphaMode": "BLEND",
                "doubleSided": true
            }));
        }
    }
    let push_bytes = |bin: &mut Vec<u8>, data: &[u8]| -> (usize, usize) {
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let off = bin.len();
        bin.extend_from_slice(data);
        (off, data.len())
    };
    let update_bounds = |bmin: &mut [f32; 3], bmax: &mut [f32; 3], v: [f32; 3]| {
        for k in 0..3 {
            bmin[k] = bmin[k].min(v[k]);
            bmax[k] = bmax[k].max(v[k]);
        }
    };

    // 1. Stroke LINES (mode: 1) primitives
    for (_, layer_op, stroke) in &strokes {
        if stroke.hide_stroke || stroke.is_fill_guide || stroke.points.len() < 2 {
            continue;
        }
        let mat_idx = stroke.material_index.min(materials.len() - 1);
        let mut pos_bytes: Vec<u8> = Vec::new();
        let mut col_bytes: Vec<u8> = Vec::new();
        let mut idx_bytes: Vec<u8> = Vec::new();
        let mut bmin = [f32::INFINITY; 3];
        let mut bmax = [f32::NEG_INFINITY; 3];
        let n_pts = stroke.points.len();
        let seg_count = if stroke.cyclic { n_pts } else { n_pts - 1 };
        for i in 0..seg_count {
            let p0 = stroke.points[i];
            let p1 = stroke.points[(i + 1) % n_pts];
            for p in [p0, p1] {
                // Datablock Z-up -> glTF Y-up (x, z, -y).
                let gp = [p.co[0], p.co[2], -p.co[1]];
                update_bounds(&mut bmin, &mut bmax, gp);
                pos_bytes.extend_from_slice(&gp[0].to_le_bytes());
                pos_bytes.extend_from_slice(&gp[1].to_le_bytes());
                pos_bytes.extend_from_slice(&gp[2].to_le_bytes());
                for (ci, c) in p.color.iter().enumerate() {
                    let v = if ci == 3 { (*c * layer_op).clamp(0.0, 1.0) } else { *c };
                    col_bytes.extend_from_slice(&v.to_le_bytes());
                }
            }
        }
        for i in 0..seg_count as u32 {
            idx_bytes.extend_from_slice(&(i * 2).to_le_bytes());
            idx_bytes.extend_from_slice(&(i * 2 + 1).to_le_bytes());
        }
        let (poff, plen) = push_bytes(&mut bin, &pos_bytes);
        let pview = buffer_views.len();
        buffer_views.push(serde_json::json!({"buffer":0,"byteOffset":poff,"byteLength":plen}));
        let pos_acc = accessors.len();
        accessors.push(serde_json::json!({
            "bufferView": pview,
            "componentType": 5126,
            "count": seg_count * 2,
            "type": "VEC3",
            "min": [bmin[0], bmin[1], bmin[2]],
            "max": [bmax[0], bmax[1], bmax[2]]
        }));
        let (coff, clen) = push_bytes(&mut bin, &col_bytes);
        let cview = buffer_views.len();
        buffer_views.push(serde_json::json!({"buffer":0,"byteOffset":coff,"byteLength":clen}));
        let col_acc = accessors.len();
        accessors.push(serde_json::json!({"bufferView":cview,"componentType":5126,"count":seg_count*2,"type":"VEC4"}));
        let (ioff, ilen) = push_bytes(&mut bin, &idx_bytes);
        let iview = buffer_views.len();
        buffer_views.push(serde_json::json!({"buffer":0,"byteOffset":ioff,"byteLength":ilen}));
        let idx_acc = accessors.len();
        accessors.push(serde_json::json!({"bufferView":iview,"componentType":5125,"count":seg_count*2,"type":"SCALAR"}));
        let mesh_idx = meshes.len();
        meshes.push(serde_json::json!({
            "primitives": [{
                "attributes": {"POSITION": pos_acc, "COLOR_0": col_acc},
                "indices": idx_acc,
                "material": mat_idx,
                "mode": 1
            }]
        }));
        nodes.push(serde_json::json!({"mesh": mesh_idx}));
    }

    // 2. Cyclic fill TRIANGLES (mode: 4) primitives via triangulate_fill_groups
    let mut fill_inputs: Vec<geometry::grease_pencil::GpFillCurveInput> = Vec::new();
    let mut first_by_fill_id: BTreeMap<i32, usize> = BTreeMap::new();
    let mut singleton_indices: Vec<usize> = Vec::new();
    for (si, (_, _, stroke)) in strokes.iter().enumerate() {
        if stroke.hide_stroke || !stroke.cyclic || stroke.fill_opacity <= 0.0 || stroke.points.len() < 3 {
            continue;
        }
        let points: Vec<geometry::core::math::Vec3> = stroke
            .points
            .iter()
            .map(|p| geometry::core::math::Vec3::new(p.co[0] as f64, p.co[1] as f64, p.co[2] as f64))
            .collect();
        if stroke.fill_id < 0 {
            singleton_indices.push(si);
        } else {
            first_by_fill_id.entry(stroke.fill_id).or_insert(si);
        }
        fill_inputs.push(geometry::grease_pencil::GpFillCurveInput {
            points,
            fill_id: stroke.fill_id,
        });
    }
    if !fill_inputs.is_empty() {
        let fill_meshes = geometry::grease_pencil::triangulate_fill_groups(&fill_inputs);
        let mut singleton_cursor = 0usize;
        for fmesh in &fill_meshes {
            let si = if fmesh.fill_id < 0 {
                let idx = singleton_indices.get(singleton_cursor).copied();
                singleton_cursor += 1;
                let Some(i) = idx else { continue };
                i
            } else {
                let Some(&i) = first_by_fill_id.get(&fmesh.fill_id) else {
                    continue;
                };
                i
            };
            if fmesh.vertices.is_empty() || fmesh.triangles.is_empty() {
                continue;
            }
            let (_, layer_op, stroke) = &strokes[si];
            let mat_idx = stroke.material_index.min(materials.len() - 1);
            let fill_alpha = (stroke.fill_color[3] * stroke.fill_opacity * *layer_op).clamp(0.0, 1.0);
            let fc = [stroke.fill_color[0], stroke.fill_color[1], stroke.fill_color[2], fill_alpha];
            let mut pos_bytes: Vec<u8> = Vec::new();
            let mut col_bytes: Vec<u8> = Vec::new();
            let mut idx_bytes: Vec<u8> = Vec::new();
            let mut bmin = [f32::INFINITY; 3];
            let mut bmax = [f32::NEG_INFINITY; 3];
            for v in &fmesh.vertices {
                // Datablock Z-up -> glTF Y-up (x, z, -y).
                let gp = [v.x as f32, v.z as f32, -(v.y as f32)];
                update_bounds(&mut bmin, &mut bmax, gp);
                pos_bytes.extend_from_slice(&gp[0].to_le_bytes());
                pos_bytes.extend_from_slice(&gp[1].to_le_bytes());
                pos_bytes.extend_from_slice(&gp[2].to_le_bytes());
                for c in &fc {
                    col_bytes.extend_from_slice(&c.to_le_bytes());
                }
            }
            for tri in &fmesh.triangles {
                idx_bytes.extend_from_slice(&tri[0].to_le_bytes());
                idx_bytes.extend_from_slice(&tri[1].to_le_bytes());
                idx_bytes.extend_from_slice(&tri[2].to_le_bytes());
            }
            let vcount = fmesh.vertices.len();
            let icount = fmesh.triangles.len() * 3;
            let (poff, plen) = push_bytes(&mut bin, &pos_bytes);
            let pview = buffer_views.len();
            buffer_views.push(serde_json::json!({"buffer":0,"byteOffset":poff,"byteLength":plen}));
            let pos_acc = accessors.len();
            accessors.push(serde_json::json!({
                "bufferView": pview,
                "componentType": 5126,
                "count": vcount,
                "type": "VEC3",
                "min": [bmin[0], bmin[1], bmin[2]],
                "max": [bmax[0], bmax[1], bmax[2]]
            }));
            let (coff, clen) = push_bytes(&mut bin, &col_bytes);
            let cview = buffer_views.len();
            buffer_views.push(serde_json::json!({"buffer":0,"byteOffset":coff,"byteLength":clen}));
            let col_acc = accessors.len();
            accessors.push(serde_json::json!({"bufferView":cview,"componentType":5126,"count":vcount,"type":"VEC4"}));
            let (ioff, ilen) = push_bytes(&mut bin, &idx_bytes);
            let iview = buffer_views.len();
            buffer_views.push(serde_json::json!({"buffer":0,"byteOffset":ioff,"byteLength":ilen}));
            let idx_acc = accessors.len();
            accessors.push(serde_json::json!({"bufferView":iview,"componentType":5125,"count":icount,"type":"SCALAR"}));
            let mesh_idx = meshes.len();
            meshes.push(serde_json::json!({
                "primitives": [{
                    "attributes": {"POSITION": pos_acc, "COLOR_0": col_acc},
                    "indices": idx_acc,
                    "material": mat_idx,
                    "mode": 4
                }]
            }));
            nodes.push(serde_json::json!({"mesh": mesh_idx}));
        }
    }

    let json = serde_json::json!({
        "asset": {"version": "2.0", "generator": "aetheria gp-campaign"},
        "scene": 0,
        "scenes": [{"nodes": (0..nodes.len()).collect::<Vec<_>>() }],
        "nodes": nodes,
        "meshes": meshes,
        "materials": materials,
        "accessors": accessors,
        "bufferViews": buffer_views,
        "buffers": [{"byteLength": bin.len()}]
    });
    let mut json_bytes = serde_json::to_vec(&json).unwrap();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{GpPoint, GpStroke};

    fn sample_datablock() -> GreasePencilDatablock {
        let mut db = GreasePencilDatablock::new("hero");
        let mut layer = GpLayer::new("ink");
        let mut s = GpStroke::new(vec![
            GpPoint::new(0.0, 0.0, 0.0),
            GpPoint::new(1.0, 0.5, 0.0),
            GpPoint::new(2.0, 0.0, 0.0),
        ]);
        s.points[0].color = [1.0, 0.0, 0.0, 1.0];
        s.points[0].radius = 0.05;
        layer.add_stroke(0, s);
        db.add_layer(layer);
        db
    }

    #[test]
    fn svg_export_import_roundtrip() {
        let db = sample_datablock();
        let svg = gp_export_svg(&db, 0);
        assert!(svg.contains("<svg"), "{svg}");
        assert!(svg.contains("viewBox="), "{svg}");
        assert!(svg.contains("stroke=\"#FF0000\""), "red stroke: {svg}");
        let template = GpStroke::new(vec![GpPoint::new(0.0, 0.0, 0.0)]);
        let imported = gp_import_svg(&svg, &template);
        assert_eq!(imported.len(), 1);
        assert_eq!(imported[0].points.len(), 3);
        assert!((imported[0].points[1].co[1] - 0.5).abs() < 0.01, "y flipped back: {:?}", imported[0].points[1].co);
    }

    #[test]
    fn svg_and_pdf_bezier_and_camera_projection() {
        let mut db = GreasePencilDatablock::new("bez");
        let mut layer = GpLayer::new("ink");
        let mut p0 = GpPoint::new(0.0, 0.0, 0.0);
        p0.handle_right = Some([0.3, 0.8, 0.0]);
        let mut p1 = GpPoint::new(1.0, 0.0, 0.0);
        p1.handle_left = Some([0.7, 0.8, 0.0]);
        let mut s = GpStroke::new(vec![p0, p1]);
        s.curve_type = super::super::GpCurveType::Bezier;
        layer.add_stroke(0, s);
        db.add_layer(layer);

        let cam = render_gpu::Camera3D::default();
        let svg = gp_export_svg_with_camera(&db, 0, Some((&cam, 800.0, 600.0)));
        assert!(svg.contains(" C"), "expected Bezier C command in SVG: {svg}");
        let pdf = gp_export_pdf_with_camera(&db, 0, Some((&cam, 800.0, 600.0)));
        let pdf_str = String::from_utf8_lossy(&pdf);
        assert!(pdf_str.contains(" c\n"), "expected Bezier c command in PDF");
    }

    #[test]
    fn svg_camera_clips_near_plane_and_rejects_behind_camera() {
        let mut cam = render_gpu::Camera3D::default();
        cam.eye = glam::Vec3::new(0.0, 0.0, 3.0);
        cam.target = glam::Vec3::ZERO;
        cam.near = 0.5;
        cam.far = 50.0;

        // 1. Stroke completely behind camera (Y-up z > 3.0 => Z-up y < -3.0) is rejected cleanly.
        let mut db_behind = GreasePencilDatablock::new("behind");
        let mut l1 = GpLayer::new("ink");
        l1.add_stroke(
            0,
            GpStroke::new(vec![
                GpPoint::new(-0.5, -5.0, 0.0),
                GpPoint::new(0.5, -5.0, 0.0),
            ]),
        );
        db_behind.add_layer(l1);
        let svg_behind = gp_export_svg_with_camera(&db_behind, 0, Some((&cam, 800.0, 600.0)));
        assert!(
            !svg_behind.contains("<path "),
            "behind-camera stroke must produce no <path>: {svg_behind}"
        );

        // 2. Stroke straddling near plane (in front at z=0.0 to behind at z=5.0) clips cleanly without extreme coords.
        let mut db_straddle = GreasePencilDatablock::new("straddle");
        let mut l2 = GpLayer::new("ink");
        l2.add_stroke(
            0,
            GpStroke::new(vec![
                GpPoint::new(0.0, 0.0, 0.0),
                GpPoint::new(0.4, -5.0, 0.2),
            ]),
        );
        db_straddle.add_layer(l2);
        let svg_clip = gp_export_svg_with_camera(&db_straddle, 0, Some((&cam, 800.0, 600.0)));
        assert!(svg_clip.contains("<path "), "clipped visible segment must still emit <path>: {svg_clip}");
        let d_start = svg_clip.find("d=\"").unwrap() + 3;
        let d_end = svg_clip[d_start..].find('"').unwrap() + d_start;
        for tok in svg_clip[d_start..d_end].split([' ', 'M', 'L', ',']) {
            if let Ok(v) = tok.parse::<f32>() {
                assert!(v.abs() < 10_000.0, "clipped SVG coordinate must not explode: {v}");
            }
        }
    }

    #[test]
    fn pdf_and_glb_headers() {
        let db = sample_datablock();
        let pdf = gp_export_pdf(&db, 0);
        assert!(pdf.starts_with(b"%PDF-"), "pdf header");
        assert!(pdf.windows(9).any(|w| w == b"startxref"), "pdf xref");
        let glb = gp_export_glb(&db, 0);
        assert_eq!(&glb[0..4], b"glTF");
        assert_eq!(u32::from_le_bytes(glb[4..8].try_into().unwrap()), 2);
        let total = u32::from_le_bytes(glb[8..12].try_into().unwrap()) as usize;
        assert_eq!(total, glb.len());
        assert_eq!(&glb[16..20], b"JSON");
    }

    #[test]
    fn svg_import_bezier_curves_and_primitives() {
        let template = GpStroke::new(vec![GpPoint::new(0.0, 0.0, 0.0)]);
        let svg = r##"
            <svg xmlns="http://www.w3.org/2000/svg">
              <path d="M 0 0 C 1 2 3 2 4 0 S 7 -2 8 0" stroke="#00FF00" fill="none"/>
              <path d="M 0 0 Q 2 4 4 0 T 8 0" stroke="#0000FF" fill="none"/>
              <path d="M 0 0 A 2 2 0 0 1 4 0" stroke="#FF0000" fill="none"/>
              <rect x="1" y="2" width="3" height="4" stroke="none" fill="#FF00FF" fill-opacity="0.6"/>
              <circle cx="5" cy="5" r="2" stroke="none" fill="#00FFFF"/>
              <ellipse cx="0" cy="0" rx="4" ry="2" stroke="#112233" fill="none"/>
              <line x1="0" y1="0" x2="3" y2="4" stroke="#000000"/>
              <linearGradient id="g1"></linearGradient>
            </svg>
        "##;
        let strokes = gp_import_svg(svg, &template);
        assert_eq!(strokes.len(), 7, "expected 7 imported strokes (linearGradient ignored)");

        // 1. Cubic + smooth cubic (C + S) -> Bezier with preserved handles
        let cs = &strokes[0];
        assert_eq!(cs.curve_type, super::super::GpCurveType::Bezier);
        assert_eq!(cs.points.len(), 3);
        assert_eq!(cs.points[0].handle_right, Some([1.0, -2.0, 0.0]));
        assert_eq!(cs.points[1].handle_left, Some([3.0, -2.0, 0.0]));
        // Reflected cp1 for S: 2*(4,0) - (3,2) = (5,-2) -> GP (5, 2, 0)
        assert_eq!(cs.points[1].handle_right, Some([5.0, 2.0, 0.0]));
        assert_eq!(cs.fill_opacity, 0.0);

        // 2. Quadratic + smooth quadratic (Q + T) -> Bezier
        let qt = &strokes[1];
        assert_eq!(qt.curve_type, super::super::GpCurveType::Bezier);
        assert_eq!(qt.points.len(), 3);
        assert!(qt.points[0].handle_right.is_some());
        assert!(qt.points[1].handle_left.is_some());

        // 3. Elliptical arc (A) -> Bezier
        let arc = &strokes[2];
        assert_eq!(arc.curve_type, super::super::GpCurveType::Bezier);
        assert!(arc.points.len() >= 2);

        // 4. Fill-only <rect> -> cyclic=true, fill_opacity=0.6, stroke alpha preserved at 1.0
        let rect = &strokes[3];
        assert_eq!(rect.curve_type, super::super::GpCurveType::Poly);
        assert_eq!(rect.points.len(), 4);
        assert!(rect.cyclic);
        assert!((rect.fill_opacity - 0.6).abs() < 1e-5);
        assert!((rect.fill_color[0] - 1.0).abs() < 1e-5 && (rect.fill_color[2] - 1.0).abs() < 1e-5);
        assert_eq!(rect.points[0].color[3], 1.0);

        // 5. Fill-only <circle> -> 4-point cyclic Bezier
        let circle = &strokes[4];
        assert_eq!(circle.curve_type, super::super::GpCurveType::Bezier);
        assert_eq!(circle.points.len(), 4);
        assert!(circle.cyclic);
        assert!(circle.fill_opacity > 0.0);

        // 6. <ellipse> -> 4-point cyclic Bezier
        assert_eq!(strokes[5].curve_type, super::super::GpCurveType::Bezier);
        assert_eq!(strokes[5].points.len(), 4);
        assert!(strokes[5].cyclic);

        // 7. <line> -> 2-point open Poly
        assert_eq!(strokes[6].curve_type, super::super::GpCurveType::Poly);
        assert_eq!(strokes[6].points.len(), 2);
        assert!(!strokes[6].cyclic);
    }

    #[test]
    fn pdf_multipage_and_alpha_extgstate() {
        let mut db = GreasePencilDatablock::new("storyboard");
        let mut layer = GpLayer::new("ink");
        let mut s0 = GpStroke::new(vec![
            GpPoint::new(0.0, 0.0, 0.0),
            GpPoint::new(1.0, 0.0, 0.0),
            GpPoint::new(1.0, 1.0, 0.0),
            GpPoint::new(0.0, 1.0, 0.0),
        ]);
        s0.cyclic = true;
        s0.fill_opacity = 0.4;
        s0.points[0].color = [0.8, 0.2, 0.1, 0.5];
        layer.add_stroke(0, s0);

        let s1 = GpStroke::new(vec![
            GpPoint::new(0.0, 0.0, 0.0),
            GpPoint::new(2.0, 1.0, 0.0),
        ]);
        layer.add_stroke(10, s1);
        db.add_layer(layer);

        let pdf = gp_export_pdf_multipage(&db, &[0, 10], None);
        let pdf_str = String::from_utf8_lossy(&pdf);
        assert!(pdf_str.starts_with("%PDF-1.4"), "pdf header");
        assert!(pdf_str.contains("/Count 2"), "expected 2 pages: {pdf_str}");
        assert_eq!(pdf_str.matches("/Type /Page ").count(), 2, "2 page objects");
        assert!(pdf_str.contains("/ExtGState"), "expected ExtGState");
        assert!(pdf_str.contains("/GS0 << /Type /ExtGState /ca "), "expected /GS0 ExtGState");
        assert!(pdf_str.contains("/GS0 gs"), "expected /GS0 gs operator");
        assert!(pdf_str.contains("startxref"), "expected startxref");
    }

    #[test]
    fn glb_bounds_materials_and_fill_triangles() {
        let mut db = GreasePencilDatablock::new("filled");
        let mut layer = GpLayer::new("ink");
        let mut s = GpStroke::new(vec![
            GpPoint::new(0.0, 0.0, 0.0),
            GpPoint::new(2.0, 0.0, 0.0),
            GpPoint::new(2.0, 2.0, 0.0),
            GpPoint::new(0.0, 2.0, 0.0),
        ]);
        s.cyclic = true;
        s.fill_opacity = 0.75;
        s.fill_color = [0.2, 0.6, 0.9, 1.0];
        layer.add_stroke(0, s);
        db.add_layer(layer);

        let glb = gp_export_glb(&db, 0);
        let json_len = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        let doc: serde_json::Value =
            serde_json::from_slice(&glb[20..20 + json_len]).expect("valid glTF JSON");

        let mats = doc["materials"].as_array().expect("materials array");
        assert!(!mats.is_empty(), "expected glTF materials");

        let meshes = doc["meshes"].as_array().expect("meshes array");
        let mut has_lines = false;
        let mut has_tris = false;
        for m in meshes {
            for prim in m["primitives"].as_array().unwrap() {
                let mode = prim["mode"].as_u64().unwrap();
                if mode == 1 {
                    has_lines = true;
                } else if mode == 4 {
                    has_tris = true;
                }
                assert!(prim["material"].as_u64().is_some(), "primitive material index");
                let pos_idx = prim["attributes"]["POSITION"].as_u64().unwrap() as usize;
                let acc = &doc["accessors"][pos_idx];
                assert_eq!(acc["min"].as_array().unwrap().len(), 3, "POSITION min");
                assert_eq!(acc["max"].as_array().unwrap().len(), 3, "POSITION max");
            }
        }
        assert!(has_lines, "expected LINES mode 1 primitive");
        assert!(has_tris, "expected TRIANGLES mode 4 fill primitive");
    }
}
