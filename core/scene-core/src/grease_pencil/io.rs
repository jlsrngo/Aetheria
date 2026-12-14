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
        if layer.hide {
            continue;
        }
        let props = layer.layer_props_at(frame);
        let raw_strokes = layer.strokes_at_interpolated(frame, &params);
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
            out.push((li, props.opacity, stroke));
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

fn project_pt(
    p: [f32; 3],
    camera: Option<(&render_gpu::Camera3D, f32, f32)>,
) -> [f32; 2] {
    if let Some((cam, w, h)) = camera {
        let aspect = (w / h.max(1.0)).max(0.1);
        let vp = cam.view_proj(aspect);
        let clip = vp * glam::Vec4::new(p[0], p[2], -p[1], 1.0);
        let inv_w = 1.0 / clip.w.max(1e-6);
        let nx = clip.x * inv_w;
        let ny = clip.y * inv_w;
        [(nx * 0.5 + 0.5) * w, (ny * 0.5 + 0.5) * h]
    } else {
        [p[0], p[1]]
    }
}

fn stroke_path_d(
    stroke: &GpStroke,
    camera: Option<(&render_gpu::Camera3D, f32, f32)>,
) -> String {
    let pts = &stroke.points;
    let mut d = String::new();
    if stroke.curve_type == super::GpCurveType::Bezier && pts.len() >= 2 {
        let p0 = project_pt(pts[0].co, camera);
        d.push_str(&format!("M{:.3} {:.3}", p0[0], -p0[1]));
        let segs = if stroke.cyclic { pts.len() } else { pts.len() - 1 };
        for i in 0..segs {
            let a = &pts[i];
            let b = &pts[(i + 1) % pts.len()];
            let c1 = project_pt(a.handle_right.unwrap_or(a.co), camera);
            let c2 = project_pt(b.handle_left.unwrap_or(b.co), camera);
            let p = project_pt(b.co, camera);
            d.push_str(&format!(
                " C{:.3} {:.3}, {:.3} {:.3}, {:.3} {:.3}",
                c1[0], -c1[1], c2[0], -c2[1], p[0], -p[1]
            ));
        }
        if stroke.cyclic && pts.len() > 2 {
            d.push_str(" Z");
        }
        return d;
    }
    for (i, pt) in pts.iter().enumerate() {
        let p = project_pt(pt.co, camera);
        let cmd = if i == 0 { 'M' } else { 'L' };
        d.push_str(&format!("{cmd}{:.3} {:.3}", p[0], -p[1]));
        if i + 1 < pts.len() {
            d.push(' ');
        }
    }
    if stroke.cyclic && pts.len() > 2 {
        d.push_str(" Z");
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
    let mut min = (f32::INFINITY, f32::INFINITY);
    let mut max = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for (_, _, s) in &strokes {
        for pt in &s.points {
            let p = project_pt(pt.co, camera);
            min.0 = min.0.min(p[0]);
            min.1 = min.1.min(-p[1]);
            max.0 = max.0.max(p[0]);
            max.1 = max.1.max(-p[1]);
        }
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
    for (li, layer_op, stroke) in &strokes {
        let layer = &datablock.layers[*li];
        if stroke.points.len() < 2 {
            continue;
        }
        let d = stroke_path_d(stroke, camera);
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
    // Require a whitespace boundary so `d` does not match inside `id`.
    let needle = format!(" {name}=\"");
    let start = tag.find(&needle).map(|i| i + needle.len())?;
    let rest = &tag[start..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

fn parse_hex_color(s: &str) -> Option<[f32; 4]> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let r = u32::from_str_radix(&h[0..2], 16).ok()? as f32 / 255.0;
    let g = u32::from_str_radix(&h[2..4], 16).ok()? as f32 / 255.0;
    let b = u32::from_str_radix(&h[4..6], 16).ok()? as f32 / 255.0;
    Some([r, g, b, 1.0])
}

fn parse_path_d(d: &str) -> Vec<(Vec<[f32; 3]>, bool)> {
    // Tokenize commands and numbers; supports M/L/H/V/C/Z abs+rel.
    let mut toks: Vec<(char, f64)> = Vec::new();
    let mut chars = d.chars().peekable();
    let mut cur_num = String::new();
    let flush = |num: &mut String, toks: &mut Vec<(char, f64)>| {
        if !num.is_empty() {
            if let Ok(v) = num.parse::<f64>() {
                toks.push(('n', v));
            }
            num.clear();
        }
    };
    while let Some(c) = chars.next() {
        if c.is_ascii_alphabetic() {
            flush(&mut cur_num, &mut toks);
            toks.push((c, 0.0));
        } else if c == '-' || c == '+' || c == '.' || c.is_ascii_digit() {
            // Sign starts a new number if current has digits.
            if (c == '-' || c == '+') && !cur_num.is_empty() && cur_num != "-" && cur_num != "+" {
                flush(&mut cur_num, &mut toks);
            }
            cur_num.push(c);
        } else {
            flush(&mut cur_num, &mut toks);
        }
    }
    flush(&mut cur_num, &mut toks);

    let mut strokes: Vec<(Vec<[f32; 3]>, bool)> = Vec::new();
    let mut cur: Vec<[f32; 3]> = Vec::new();
    let mut pos = (0.0f64, 0.0f64);
    let mut cmd = 'M';
    let mut nums: Vec<f64> = Vec::new();
    let push_pt = |cur: &mut Vec<[f32; 3]>, p: (f64, f64)| {
        cur.push([p.0 as f32, -p.1 as f32, 0.0]);
    };
    let mut process = |cmd: char,
                         nums: &mut Vec<f64>,
                         cur: &mut Vec<[f32; 3]>,
                         pos: &mut (f64, f64),
                         strokes: &mut Vec<(Vec<[f32; 3]>, bool)>| {
        let rel = cmd.is_lowercase();
        let up = cmd.to_ascii_uppercase();
        let take = |v: &mut Vec<f64>, k: usize, fallback: f64| -> Vec<f64> {
            let mut out = Vec::new();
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
                    if first && !cur.is_empty() {
                        strokes.push((std::mem::take(cur), false));
                    }
                    first = false;
                    push_pt(cur, *pos);
                }
            }
            'L' => {
                while nums.len() >= 2 {
                    let p = take(nums, 2, 0.0);
                    *pos = if rel { (pos.0 + p[0], pos.1 + p[1]) } else { (p[0], p[1]) };
                    push_pt(cur, *pos);
                }
            }
            'H' => {
                while !nums.is_empty() {
                    let p = take(nums, 1, 0.0);
                    pos.0 = if rel { pos.0 + p[0] } else { p[0] };
                    push_pt(cur, *pos);
                }
            }
            'V' => {
                while !nums.is_empty() {
                    let p = take(nums, 1, 0.0);
                    pos.1 = if rel { pos.1 + p[0] } else { p[0] };
                    push_pt(cur, *pos);
                }
            }
            'C' => {
                while nums.len() >= 6 {
                    let p = take(nums, 6, 0.0);
                    let cp1 = if rel { (pos.0 + p[0], pos.1 + p[1]) } else { (p[0], p[1]) };
                    let cp2 = if rel { (pos.0 + p[2], pos.1 + p[3]) } else { (p[2], p[3]) };
                    let end = if rel { (pos.0 + p[4], pos.1 + p[5]) } else { (p[4], p[5]) };
                    let segs = 8;
                    for k in 1..=segs {
                        let t = k as f64 / segs as f64;
                        let u = 1.0 - t;
                        let x = u * u * u * pos.0 + 3.0 * u * u * t * cp1.0
                            + 3.0 * u * t * t * cp2.0
                            + t * t * t * end.0;
                        let y = u * u * u * pos.1 + 3.0 * u * u * t * cp1.1
                            + 3.0 * u * t * t * cp2.1
                            + t * t * t * end.1;
                        push_pt(cur, (x, y));
                    }
                    *pos = end;
                }
            }
            'Z' => {
                if !cur.is_empty() {
                    let first = cur[0];
                    strokes.push((std::mem::take(cur), true));
                    *pos = (first[0] as f64, -first[1] as f64);
                }
            }
            _ => {}
        }
        nums.clear();
    };
    for &(kind, val) in &toks {
        if kind != 'n' {
            process(cmd, &mut nums, &mut cur, &mut pos, &mut strokes);
            cmd = kind;
            if cmd.to_ascii_uppercase() == 'Z' {
                process(cmd, &mut nums, &mut cur, &mut pos, &mut strokes);
            }
        } else {
            nums.push(val);
        }
    }
    process(cmd, &mut nums, &mut cur, &mut pos, &mut strokes);
    if !cur.is_empty() {
        strokes.push((cur, false));
    }
    strokes
}

/// Imports SVG paths/polylines into datablock strokes (XY plane, z=0;
/// SVG Y is flipped back). Styling comes from stroke attributes.
pub fn gp_import_svg(svg: &str, template: &GpStroke) -> Vec<GpStroke> {
    let mut out: Vec<GpStroke> = Vec::new();
    let mut rest = svg;
    while let Some(start) = rest.find('<') {
        let after = &rest[start + 1..];
        let tag_end = after.find('>').unwrap_or(after.len());
        let tag = &after[..tag_end];
        rest = &after[tag_end..];
        let mut mk = |pts: Vec<[f32; 3]>, cyclic: bool| {
            if pts.len() < 2 {
                return;
            }
            let mut s = template.clone();
            s.points = pts
                .iter()
                .map(|c| {
                    let mut gp = GpPoint::new(c[0], c[1], c[2]);
                    if let Some(t) = template.points.first() {
                        gp.color = t.color;
                        gp.radius = t.effective_radius();
                    }
                    gp
                })
                .collect();
            if let Some(col) = attr(tag, "stroke").and_then(parse_hex_color) {
                for p in &mut s.points {
                    p.color[0] = col[0];
                    p.color[1] = col[1];
                    p.color[2] = col[2];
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
            if let Some(fill) = attr(tag, "fill").and_then(parse_hex_color) {
                s.fill_color = fill;
            }
            s.cyclic = cyclic;
            out.push(s);
        };
        if tag.starts_with("path") {
            if let Some(d) = attr(tag, "d") {
                for (pts, cyclic) in parse_path_d(d) {
                    mk(pts, cyclic);
                }
            }
        } else if tag.starts_with("polyline") || tag.starts_with("polygon") {
            if let Some(pts_str) = attr(tag, "points") {
                let nums: Vec<f64> = pts_str
                    .split(|c: char| c == ',' || c.is_whitespace())
                    .filter(|s| !s.is_empty())
                    .filter_map(|s| s.parse().ok())
                    .collect();
                let pts: Vec<[f32; 3]> = nums
                    .chunks_exact(2)
                    .map(|p| [p[0] as f32, -p[1] as f32, 0.0])
                    .collect();
                mk(pts, tag.starts_with("polygon"));
            }
        }
    }
    out
}

/// Exports one frame to a minimal PDF storyboard page (vector paths),
/// optionally projecting 3D coordinates through `camera`.
pub fn gp_export_pdf_with_camera(
    datablock: &GreasePencilDatablock,
    frame: i32,
    camera: Option<(&render_gpu::Camera3D, f32, f32)>,
) -> Vec<u8> {
    let strokes = frame_strokes(datablock, frame, true);
    let mut min = (f32::INFINITY, f32::INFINITY);
    let mut max = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for (_, _, s) in &strokes {
        for pt in &s.points {
            let p = project_pt(pt.co, camera);
            min.0 = min.0.min(p[0]);
            min.1 = min.1.min(p[1]);
            max.0 = max.0.max(p[0]);
            max.1 = max.1.max(p[1]);
        }
    }
    if !min.0.is_finite() {
        min = (0.0, 0.0);
        max = (612.0, 792.0);
    }
    let margin = 36.0f32;
    let page_w = (max.0 - min.0) + 2.0 * margin;
    let page_h = (max.1 - min.1) + 2.0 * margin;
    let mut content = String::new();
    for (li, _, stroke) in &strokes {
        let layer = &datablock.layers[*li];
        let pts = &stroke.points;
        if pts.len() < 2 {
            continue;
        }
        let xy = |co: [f32; 3]| {
            let p = project_pt(co, camera);
            (p[0] - min.0 + margin, page_h - (p[1] - min.1 + margin))
        };
        let mut path = String::new();
        if stroke.curve_type == super::GpCurveType::Bezier {
            let (x0, y0) = xy(pts[0].co);
            path.push_str(&format!("{x0:.2} {y0:.2} m"));
            let segs = if stroke.cyclic { pts.len() } else { pts.len() - 1 };
            for i in 0..segs {
                let a = &pts[i];
                let b = &pts[(i + 1) % pts.len()];
                let (c1x, c1y) = xy(a.handle_right.unwrap_or(a.co));
                let (c2x, c2y) = xy(b.handle_left.unwrap_or(b.co));
                let (px, py) = xy(b.co);
                path.push_str(&format!(
                    "\n{c1x:.2} {c1y:.2} {c2x:.2} {c2y:.2} {px:.2} {py:.2} c"
                ));
            }
        } else {
            for (i, p) in pts.iter().enumerate() {
                let (x, y) = xy(p.co);
                path.push_str(&format!(
                    "{x:.2} {y:.2} {}{}",
                    if i == 0 { "m" } else { "l" },
                    if i + 1 < pts.len() { "\n" } else { "" }
                ));
            }
        }
        if stroke.cyclic && stroke.fill_opacity > 0.0 {
            let c = stroke.fill_color;
            content.push_str(&format!(
                "{:.3} {:.3} {:.3} rg\n{h}\nf\n",
                c[0], c[1], c[2],
                h = path.clone() + if stroke.cyclic { "\nh" } else { "" }
            ));
        }
        let first = &pts[0];
        content.push_str(&format!(
            "{:.3} {:.3} {:.3} RG\n{:.3} w\n{}\nS\n",
            first.color[0],
            first.color[1],
            first.color[2],
            (avg_radius(stroke) * 2.0).max(0.35),
            path,
        ));
        let _ = layer;
    }
    let objects: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!("<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {page_w:.2} {page_h:.2}] /Contents 4 0 R /Resources << >> >>"
        ),
        format!(
            "<< /Length {} >>\nstream\n{}\nendstream",
            content.len(),
            content
        ),
    ];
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

/// Exports one frame to a minimal PDF storyboard page (vector paths).
pub fn gp_export_pdf(datablock: &GreasePencilDatablock, frame: i32) -> Vec<u8> {
    gp_export_pdf_with_camera(datablock, frame, None)
}

/// Exports one frame as a minimal GLB with LINES primitives per stroke.
pub fn gp_export_glb(datablock: &GreasePencilDatablock, frame: i32) -> Vec<u8> {
    let strokes = frame_strokes(datablock, frame, false);
    let mut bin: Vec<u8> = Vec::new();
    let mut accessors: Vec<serde_json::Value> = Vec::new();
    let mut buffer_views: Vec<serde_json::Value> = Vec::new();
    let mut meshes: Vec<serde_json::Value> = Vec::new();
    let mut nodes: Vec<serde_json::Value> = Vec::new();
    let push_bytes = |bin: &mut Vec<u8>, data: &[u8]| -> (usize, usize) {
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let off = bin.len();
        bin.extend_from_slice(data);
        (off, data.len())
    };
    for (_, layer_op, stroke) in &strokes {
        if stroke.points.len() < 2 {
            continue;
        }
        let layer_idx_of = stroke.material_index;
        let mut pos_bytes: Vec<u8> = Vec::new();
        let mut col_bytes: Vec<u8> = Vec::new();
        let mut idx_bytes: Vec<u8> = Vec::new();
        let n_pts = stroke.points.len();
        let seg_count = if stroke.cyclic { n_pts } else { n_pts - 1 };
        for i in 0..seg_count {
            let p0 = stroke.points[i];
            let p1 = stroke.points[(i + 1) % n_pts];
            for p in [p0, p1] {
                // Datablock Z-up -> glTF Y-up (x, z, -y).
                pos_bytes.extend_from_slice(&p.co[0].to_le_bytes());
                pos_bytes.extend_from_slice(&p.co[2].to_le_bytes());
                pos_bytes.extend_from_slice(&(-p.co[1]).to_le_bytes());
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
        accessors.push(serde_json::json!({"bufferView":pview,"componentType":5126,"count":seg_count*2,"type":"VEC3"}));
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
        let _ = layer_idx_of;
        let mesh_idx = meshes.len();
        meshes.push(serde_json::json!({
            "primitives": [{
                "attributes": {"POSITION": pos_acc, "COLOR_0": col_acc},
                "indices": idx_acc,
                "mode": 1
            }]
        }));
        nodes.push(serde_json::json!({"mesh": mesh_idx}));
    }
    let json = serde_json::json!({
        "asset": {"version": "2.0", "generator": "aetheria gp-campaign"},
        "scene": 0,
        "scenes": [{"nodes": (0..nodes.len()).collect::<Vec<_>>() }],
        "nodes": nodes,
        "meshes": meshes,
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
}
