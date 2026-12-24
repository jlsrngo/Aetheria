use super::*;

pub fn evaluated_gp_segments(
    strokes: &[crate::unified_scene::EvaluatedGpStroke],
    styles: &BTreeMap<String, GpMaterialStyle>,
    onion_settings: &BTreeMap<String, GpOnionSettings>,
) -> Vec<render_gpu::gp_strokes::GpStrokeSegmentData> {
    let mut out = Vec::new();
    for evaluated in strokes {
        if evaluated.stroke.hide_stroke || evaluated.stroke.is_fill_guide {
            continue;
        }
        let style = gp_style_of(styles, evaluated);
        if style.is_some_and(|s| !s.show_stroke) {
            continue;
        }
        let stroke = &evaluated.stroke;
        let alignment_bits = match stroke.alignment {
            GpStrokeAlignment::Line => 0,
            GpStrokeAlignment::Stroke => render_gpu::gp_strokes::GP_STROKE_ALIGNMENT_STROKE,
            GpStrokeAlignment::Object => render_gpu::gp_strokes::GP_STROKE_ALIGNMENT_OBJECT,
            GpStrokeAlignment::Fixed => render_gpu::gp_strokes::GP_STROKE_ALIGNMENT_FIXED,
        };
        let is_textured_stroke = style.is_some_and(|s| s.stroke_style == GpMaterialPaintStyle::Texture);
        let tex_mix_bits = style.map_or(0, |s| s.mix_stroke_factor.clamp(0.0, 1.0).to_bits());
        let apply_common_flags = |part: &mut [render_gpu::gp_strokes::GpStrokeSegmentData]| {
            for seg in part.iter_mut() {
                if stroke.holdout {
                    seg.flags |= render_gpu::gp_strokes::GP_STROKE_HOLDOUT;
                }
                if stroke.depth_order_3d {
                    seg.flags |= render_gpu::gp_strokes::GP_STROKE_ORDER3D;
                }
                if stroke.use_lights {
                    seg.flags |= render_gpu::gp_strokes::GP_STROKE_USE_LIGHTS;
                }
                if is_textured_stroke {
                    seg.flags |= render_gpu::gp_strokes::GP_STROKE_TEXTURE;
                    seg._pad[0] = tex_mix_bits;
                }
            }
        };
        if alignment_bits != 0 || stroke.points.len() == 1 {
            let placed_stroke;
            let dot_source = if alignment_bits != 0 {
                if let Some(st_style) = style.filter(|s| s.placement_mode != GpMaterialPlacementMode::PerPoint) {
                    placed_stroke = gp_sample_dot_placement(stroke, st_style);
                    &placed_stroke
                } else {
                    stroke
                }
            } else {
                stroke
            };
            let points = gp_stroke_to_render_points(dot_source, &evaluated.props, style);
            let (align, square) = if alignment_bits != 0 {
                (alignment_bits, !stroke.dots)
            } else {
                (render_gpu::gp_strokes::GP_STROKE_ALIGNMENT_FIXED, false)
            };
            let mut part = render_gpu::gp_strokes::gp_dot_segments(
                &points,
                dot_source.cyclic,
                align,
                square,
            );
            apply_common_flags(&mut part);
            gp_apply_onion_tint(&mut part, evaluated, onion_settings);
            out.extend(part);
        } else {
            let points = gp_stroke_to_render_points(stroke, &evaluated.props, style);
            let mut part = render_gpu::gp_strokes::gp_stroke_segments(
                &points,
                stroke.cyclic,
                0,
            );
            if is_textured_stroke && stroke.cyclic && stroke.points.len() >= 2 {
                if let (Some(last_seg), Some(s)) = (part.last_mut(), style) {
                    let closing_len = glam::Vec3::from_array(stroke.points.last().unwrap().co)
                        .distance(glam::Vec3::from_array(stroke.points[0].co));
                    let unit_m = (s.pixel_size.max(1.0) * 0.0022).max(1e-4);
                    last_seg.uv_u[1] = last_seg.uv_u[0] + (closing_len / unit_m);
                }
            }
            apply_common_flags(&mut part);
            gp_apply_onion_tint(&mut part, evaluated, onion_settings);
            out.extend(part);
        }
    }
    out
}

fn gp_sample_dot_placement(stroke: &GpStroke, style: &GpMaterialStyle) -> GpStroke {
    let n = stroke.points.len();
    if n < 2 {
        return stroke.clone();
    }
    let seg_count = if stroke.cyclic { n } else { n - 1 };
    if style.placement_mode == GpMaterialPlacementMode::Radius {
        let spacing_scale = style.placement_radius_spacing.max(1.0) / 100.0;
        let mut out_pts: Vec<GpPoint> = Vec::with_capacity(n * 2);
        let mut next_d = 0.0f32;
        let mut acc_d = 0.0f32;
        for i in 0..seg_count {
            let a = &stroke.points[i];
            let b = &stroke.points[(i + 1) % n];
            let seg_len = glam::Vec3::from_array(a.co).distance(glam::Vec3::from_array(b.co));
            if seg_len <= 1e-6 {
                continue;
            }
            let r_avg = (0.5 * (a.effective_radius() + b.effective_radius())).max(1e-4);
            let spacing = (2.0 * r_avg * spacing_scale).max(1e-4);
            while next_d <= acc_d + seg_len + 1e-5 {
                let t = ((next_d - acc_d) / seg_len).clamp(0.0, 1.0);
                out_pts.push(gp_lerp_gp_point(a, b, t));
                next_d += spacing;
            }
            acc_d += seg_len;
        }
        if out_pts.is_empty() {
            out_pts.push(stroke.points[0]);
        }
        let mut out = stroke.clone();
        out.points = out_pts;
        return out;
    }

    let mut out_pts: Vec<GpPoint> = Vec::with_capacity(n * 2);
    for i in 0..seg_count {
        let a = &stroke.points[i];
        let b = &stroke.points[(i + 1) % n];
        let seg_len = glam::Vec3::from_array(a.co).distance(glam::Vec3::from_array(b.co));
        out_pts.push(*a);
        if seg_len <= 1e-6 {
            continue;
        }
        let steps: usize = match style.placement_mode {
            GpMaterialPlacementMode::PerPoint | GpMaterialPlacementMode::Radius => 1,
            GpMaterialPlacementMode::Count => style.placement_count.max(1) as usize,
            GpMaterialPlacementMode::Density => {
                (seg_len * style.placement_density.max(0.01)).floor().max(1.0) as usize
            }
        };
        for k in 1..steps {
            let t = (k as f32) / (steps as f32);
            out_pts.push(gp_lerp_gp_point(a, b, t));
        }
    }
    if !stroke.cyclic {
        out_pts.push(*stroke.points.last().unwrap());
    }
    let mut out = stroke.clone();
    out.points = out_pts;
    out
}

pub fn gp_pointer_ray(
    camera: &render_gpu::Camera3D,
    aspect: f32,
    ndc: [f32; 2],
) -> (geometry::core::math::Vec3, geometry::core::math::Vec3) {
    let inv = camera.view_proj(aspect).inverse();
    let unproject = |z: f32| {
        let v = inv * glam::Vec4::new(ndc[0], ndc[1], z, 1.0);
        glam::Vec3::new(v.x / v.w, v.y / v.w, v.z / v.w)
    };
    let p0 = unproject(0.0);
    let p1 = unproject(1.0);
    let to_g = |v: glam::Vec3| geometry::core::math::Vec3::new(v.x as f64, v.y as f64, v.z as f64);
    (to_g(camera.eye), to_g(p1 - p0))
}

#[expect(clippy::too_many_arguments, reason = "explicit kernel/pipeline parameters match existing public/internal call contract without wrapper allocation")]
pub fn gp_canvas_point_for_camera(
    camera: &render_gpu::Camera3D,
    aspect: f32,
    ndc: [f32; 2],
    mode: geometry::grease_pencil::GpCanvasMode,
    plane: geometry::grease_pencil::GpCanvasPlane,
    cursor: [f32; 3],
    triangles: &[[f32; 3]],
    stroke_points: &[Vec<[f32; 3]>],
    tolerance: f64,
    surface_offset: f64,
) -> Option<([f32; 3], [f32; 3])> {
    use geometry::core::math::Vec3 as GVec3;
    let (origin, dir) = gp_pointer_ray(camera, aspect, ndc);
    let forward = GVec3::new(
        (camera.target.x - camera.eye.x) as f64,
        (camera.target.y - camera.eye.y) as f64,
        (camera.target.z - camera.eye.z) as f64,
    );
    let to_g = |c: [f32; 3]| GVec3::new(c[0] as f64, c[1] as f64, c[2] as f64);
    let tris: Vec<GVec3> = triangles.iter().map(|c| to_g(*c)).collect();
    let lines: Vec<Vec<GVec3>> = stroke_points
        .iter()
        .map(|l| l.iter().map(|c| to_g(*c)).collect())
        .collect();
    geometry::grease_pencil::gp_canvas_project(
        mode,
        plane,
        origin,
        dir,
        forward,
        to_g(cursor),
        &tris,
        &lines,
        tolerance,
        surface_offset,
    )
    .map(|(p, n)| {
        (
            [p.x as f32, p.y as f32, p.z as f32],
            [n.x as f32, n.y as f32, n.z as f32],
        )
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpSimplifyModeDb {
    #[default]
    Adaptive,
    Fixed { step_exp: u32 },
    Sample { spacing: f32 },
    Merge { distance: f32 },
}

pub fn gp_envelope_deform_blender(stroke: &GpStroke, spread: i32) -> GpStroke {
    let n = stroke.points.len();
    if n < 3 || spread < 1 {
        return stroke.clone();
    }
    let plane_n = {
        let mut pn = glam::Vec3::ZERO;
        for i in 0..n {
            let a = glam::Vec3::from_array(stroke.points[i].co);
            let b = glam::Vec3::from_array(stroke.points[(i + 1) % n].co);
            pn += a.cross(b);
        }
        if pn.length_squared() < 1e-12 {
            glam::Vec3::new(0.0, -1.0, 0.0)
        } else {
            pn.normalize()
        }
    };
    let mut normals = vec![glam::Vec3::Z; n];
    for i in 0..n {
        let prev = if i > 0 {
            glam::Vec3::from_array(stroke.points[i - 1].co)
        } else {
            glam::Vec3::from_array(stroke.points[0].co)
        };
        let curr = glam::Vec3::from_array(stroke.points[i].co);
        let next = if i + 1 < n {
            glam::Vec3::from_array(stroke.points[i + 1].co)
        } else {
            glam::Vec3::from_array(stroke.points[n - 1].co)
        };
        let t0 = (curr - prev).normalize_or_zero();
        let t1 = (next - curr).normalize_or_zero();
        let mut ni = (t0 + t1).normalize_or_zero();
        if ni.length_squared() < 1e-10 {
            ni = t1;
        }
        let mut miter = ni.cross(plane_n);
        if miter.length_squared() < 1e-10 {
            miter = ni.cross(glam::Vec3::Y);
        }
        normals[i] = miter.normalize_or(glam::Vec3::Z);
    }
    let mut best_t = vec![0.0f32; n];
    let mut best_dir = vec![glam::Vec3::ZERO; n];
    let sp = spread as isize;
    for s in -sp..(n as isize) {
        let a = s.max(0) as usize;
        let b = (s + sp + 1).min((n - 1) as isize) as usize;
        if b < a + 2 {
            continue;
        }
        let pa = glam::Vec3::from_array(stroke.points[a].co);
        let pb = glam::Vec3::from_array(stroke.points[b].co);
        let chord = pb - pa;
        if chord.length_squared() < 1e-12 {
            continue;
        }
        let chord_dir = chord.normalize();
        let chord_n = chord_dir.cross(plane_n).normalize_or(glam::Vec3::Z);
        for i in (a + 1)..b {
            let pi = glam::Vec3::from_array(stroke.points[i].co);
            let sdist = (pi - pa).dot(chord_n);
            let dir = if sdist >= 0.0 {
                if normals[i].dot(chord_n) <= 0.0 { normals[i] } else { -normals[i] }
            } else {
                if normals[i].dot(chord_n) >= 0.0 { normals[i] } else { -normals[i] }
            };
            let denom = 1.0 + dir.dot(chord_n).abs();
            let t = sdist.abs() / denom.max(1e-6);
            if t > best_t[i] {
                best_t[i] = t;
                best_dir[i] = dir;
            }
        }
    }
    let mut out = stroke.clone();
    for i in 1..(n - 1) {
        let t = best_t[i];
        if t > 0.0 {
            let p = glam::Vec3::from_array(out.points[i].co) + best_dir[i] * t;
            out.points[i].co = p.to_array();
            let r_base = out.points[i].effective_radius();
            out.points[i].radius = r_base + t;
            out.points[i].pressure = 1.0;
        }
    }
    out
}

pub fn gp_envelope_stroke_v2(
    stroke: &GpStroke,
    amplitude: f32,
    deform: bool,
    segments: bool,
) -> GpStroke {
    let c = stroke_centroid(stroke);
    let n = stroke.points.len().max(1);
    let mut out = stroke.clone();
    for (i, p) in out.points.iter_mut().enumerate() {
        let u = i as f32 / (n - 1).max(1) as f32;
        let scale = 1.0 + amplitude * (std::f32::consts::PI * u).sin();
        if deform {
            p.co = [
                c[0] + (p.co[0] - c[0]) * scale,
                c[1] + (p.co[1] - c[1]) * scale,
                c[2] + (p.co[2] - c[2]) * scale,
            ];
        }
        if segments {
            p.pressure *= scale;
            p.radius *= scale;
        }
    }
    out
}

#[expect(clippy::too_many_arguments, reason = "explicit kernel/pipeline parameters match existing public/internal call contract without wrapper allocation")]
pub fn gp_smooth_stroke_v2(
    stroke: &GpStroke,
    iterations: usize,
    position: bool,
    radius_channel: bool,
    color_channel: bool,
    keep_shape: bool,
    smooth_ends: bool,
) -> GpStroke {
    let mut out = stroke.clone();
    let n = out.points.len();
    if n < 2 || iterations == 0 {
        return out;
    }
    let blend = if keep_shape { 0.5 } else { 1.0 };
    for _ in 0..iterations {
        let src = out.points.clone();
        for i in 0..n {
            let is_end = i == 0 || i + 1 == n;
            let mut co_sum = glam::Vec3::ZERO;
            let mut rad_sum = 0.0f32;
            let mut col_sum = [0.0f32; 4];
            let mut cnt = 0.0f32;
            if i > 0 {
                co_sum += glam::Vec3::from_array(src[i - 1].co);
                rad_sum += src[i - 1].pressure;
                for c in 0..4 {
                    col_sum[c] += src[i - 1].color[c];
                }
                cnt += 1.0;
            }
            if i + 1 < n {
                co_sum += glam::Vec3::from_array(src[i + 1].co);
                rad_sum += src[i + 1].pressure;
                for c in 0..4 {
                    col_sum[c] += src[i + 1].color[c];
                }
                cnt += 1.0;
            }
            if cnt == 0.0 {
                continue;
            }
            if position && (smooth_ends || !is_end) {
                let avg = co_sum / cnt;
                let cur = glam::Vec3::from_array(src[i].co);
                out.points[i].co = (cur + (avg - cur) * blend).to_array();
            }
            if radius_channel && (smooth_ends || !is_end) {
                let avg = rad_sum / cnt;
                out.points[i].pressure += (avg - src[i].pressure) * blend;
                if src[i].radius > 0.0 {
                    let r_prev = if i > 0 { src[i - 1].radius.max(0.0) } else { 0.0 };
                    let r_next = if i + 1 < n { src[i + 1].radius.max(0.0) } else { 0.0 };
                    let r_cnt = (if i > 0 && src[i - 1].radius > 0.0 { 1.0 } else { 0.0 })
                        + (if i + 1 < n && src[i + 1].radius > 0.0 { 1.0 } else { 0.0 });
                    if r_cnt > 0.0 {
                        let r_avg = (r_prev + r_next) / r_cnt;
                        out.points[i].radius = (src[i].radius + (r_avg - src[i].radius) * blend).max(0.0);
                    }
                }
            }
            if color_channel && (smooth_ends || !is_end) {
                for c in 0..4 {
                    let avg = col_sum[c] / cnt;
                    out.points[i].color[c] += (avg - src[i].color[c]) * blend;
                }
            }
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpShrinkwrapModeDb {
    #[default]
    NearestSurface,
    NearestVertex,
}

pub fn gp_shrinkwrap_mode(
    stroke: &GpStroke,
    target: &geometry::core::mesh::PolyMesh,
    mode: GpShrinkwrapModeDb,
) -> GpStroke {
    gp_shrinkwrap_with_offset(stroke, target, mode, 0.0)
}

pub fn gp_shrinkwrap_with_offset(
    stroke: &GpStroke,
    target: &geometry::core::mesh::PolyMesh,
    mode: GpShrinkwrapModeDb,
    offset: f32,
) -> GpStroke {
    let mut out = match mode {
        GpShrinkwrapModeDb::NearestSurface => gp_shrinkwrap(stroke, target),
        GpShrinkwrapModeDb::NearestVertex => {
            let mut out = stroke.clone();
            for p in &mut out.points {
                let mut best: Option<(f32, [f32; 3])> = None;
                for v in &target.verts {
                    let c = [v.x as f32, v.y as f32, v.z as f32];
                    let d = glam::Vec3::from_array(p.co).distance_squared(glam::Vec3::from_array(c));
                    if best.as_ref().is_none_or(|(bd, _)| d < *bd) {
                        best = Some((d, c));
                    }
                }
                if let Some((_, c)) = best {
                    p.co = c;
                }
            }
            out
        }
    };
    if offset.abs() > 1e-6 {
        for (p, orig) in out.points.iter_mut().zip(stroke.points.iter()) {
            let hit = glam::Vec3::from_array(p.co);
            let dir = (glam::Vec3::from_array(orig.co) - hit).normalize_or_zero();
            if dir.length_squared() > 0.5 {
                p.co = (hit + dir * offset).to_array();
            }
        }
    }
    out
}

fn gp_write_weight_channel(
    stroke: &mut GpStroke,
    bone_names: &mut Vec<String>,
    group: &str,
    values: &[f32],
    multiply: bool,
) {
    let idx = match bone_names.iter().position(|n| n == group) {
        Some(i) => i as u16,
        None => {
            bone_names.push(group.to_string());
            (bone_names.len() - 1) as u16
        }
    };
    for (i, p) in stroke.points.iter_mut().enumerate() {
        let Some(&v) = values.get(i) else { continue };
        let mut slot = p.bone_indices.iter().position(|&bi| bi == idx);
        if slot.is_none() {
            slot = p
                .bone_weights
                .iter()
                .position(|w| *w <= 0.0)
                .or_else(|| {
                    p.bone_weights
                        .iter()
                        .enumerate()
                        .min_by(|a, b| a.1.total_cmp(b.1))
                        .map(|(k, _)| k)
                });
        }
        if let Some(k) = slot {
            p.bone_indices[k] = idx;
            p.bone_weights[k] = if multiply {
                p.bone_weights[k] * v
            } else {
                v
            };
        }
    }
}

pub fn gp_weight_angle_channel(
    stroke: &GpStroke,
    bone_names: &mut Vec<String>,
    group: &str,
    power: f32,
    invert: bool,
    multiply: bool,
) -> GpStroke {
    let mut out = stroke.clone();
    let n = out.points.len();
    if n < 3 {
        return out;
    }
    let mut values = vec![0.0f32; n];
    for i in 0..n {
        let a = glam::Vec3::from_array(stroke.points[i.saturating_sub(1)].co);
        let b = glam::Vec3::from_array(stroke.points[i].co);
        let c = glam::Vec3::from_array(stroke.points[(i + 1).min(n - 1)].co);
        let v1 = b - a;
        let v2 = c - b;
        let bend = if v1.length_squared() < 1e-12 || v2.length_squared() < 1e-12 {
            0.0
        } else {
            v1.normalize().dot(v2.normalize()).clamp(-1.0, 1.0).acos() / std::f32::consts::PI
        };
        let base = (1.0 - bend).powf(power.max(0.0));
        values[i] = if invert { 1.0 - base } else { base };
    }
    gp_write_weight_channel(&mut out, bone_names, group, &values, multiply);
    out
}

pub fn gp_weight_proximity_channel(
    stroke: &GpStroke,
    bone_names: &mut Vec<String>,
    group: &str,
    center: [f32; 3],
    radius: f32,
    invert: bool,
    multiply: bool,
) -> GpStroke {
    let mut out = stroke.clone();
    if !(radius > 0.0) {
        return out;
    }
    let values: Vec<f32> = stroke
        .points
        .iter()
        .map(|p| {
            let d = glam::Vec3::from_array(p.co).distance(glam::Vec3::from_array(center));
            let w = if d >= radius {
                0.0
            } else {
                0.5 * (1.0 + (std::f32::consts::PI * d / radius).cos())
            };
            if invert { 1.0 - w } else { w }
        })
        .collect();
    gp_write_weight_channel(&mut out, bone_names, group, &values, multiply);
    out
}

pub fn gp_simplify_stroke(stroke: &GpStroke, tolerance: f32) -> GpStroke {
    let pts = &stroke.points;
    if pts.len() <= 2 || !(tolerance > 0.0) {
        return stroke.clone();
    }
    let coord = |i: usize| -> (f64, f64, f64) {
        let c = pts[i].co;
        (c[0] as f64, c[1] as f64, c[2] as f64)
    };
    let dist = |p: (f64, f64, f64), a: (f64, f64, f64), b: (f64, f64, f64)| -> f64 {
        let ab = (b.0 - a.0, b.1 - a.1, b.2 - a.2);
        let ap = (p.0 - a.0, p.1 - a.1, p.2 - a.2);
        let len2 = ab.0 * ab.0 + ab.1 * ab.1 + ab.2 * ab.2;
        if len2 <= 1e-24 {
            return (ap.0 * ap.0 + ap.1 * ap.1 + ap.2 * ap.2).sqrt();
        }
        let t = ((ap.0 * ab.0 + ap.1 * ab.1 + ap.2 * ab.2) / len2).clamp(0.0, 1.0);
        let dx = ap.0 - ab.0 * t;
        let dy = ap.1 - ab.1 * t;
        let dz = ap.2 - ab.2 * t;
        (dx * dx + dy * dy + dz * dz).sqrt()
    };
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    while let Some((start, end)) = stack.pop() {
        if end <= start + 1 {
            continue;
        }
        let (a, b) = (coord(start), coord(end));
        let mut max_d = -1.0f64;
        let mut max_i = start;
        for i in (start + 1)..end {
            let d = dist(coord(i), a, b);
            if d > max_d {
                max_d = d;
                max_i = i;
            }
        }
        if max_d > tolerance as f64 {
            keep[max_i] = true;
            stack.push((start, max_i));
            stack.push((max_i, end));
        }
    }
    GpStroke {
        points: pts
            .iter()
            .zip(keep.iter())
            .filter(|(_, k)| **k)
            .map(|(p, _)| *p)
            .collect(),
        material_index: stroke.material_index,
        cyclic: stroke.cyclic,
        ..stroke.clone()
    }
}

pub fn gp_thickness(stroke: &GpStroke, factor: f32) -> GpStroke {
    let mut out = stroke.clone();
    let f = factor.max(0.0);
    for p in &mut out.points {
        p.pressure = (p.pressure * f).max(0.0);
        if p.radius > 0.0 {
            p.radius = (p.radius * f).max(0.0);
        }
    }
    out
}

pub fn gp_time_offset(layer: &mut GpLayer, frame_shift: i32) {
    if frame_shift == 0 {
        return;
    }
    let shifted: std::collections::BTreeMap<i32, GpFrame> = layer
        .frames
        .iter()
        .map(|(f, frame)| {
            (
                f + frame_shift,
                GpFrame {
                    frame_number: f + frame_shift,
                    strokes: frame.strokes.clone(),
                    props: frame.props,
                    frame_type: frame.frame_type,
                    duration: frame.duration,
                    drawing_id: frame.drawing_id.clone(),
                },
            )
        })
        .collect();
    layer.frames = shifted;
}

pub fn gp_length_trim(stroke: &GpStroke, max_length: f32) -> GpStroke {
    if !(max_length > 0.0) || stroke.points.len() < 2 {
        return stroke.clone();
    }
    let mut out: Vec<GpPoint> = vec![stroke.points[0]];
    let mut traveled = 0.0f32;
    for w in stroke.points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let dx = b.co[0] - a.co[0];
        let dy = b.co[1] - a.co[1];
        let dz = b.co[2] - a.co[2];
        let seg = (dx * dx + dy * dy + dz * dz).sqrt();
        if traveled + seg >= max_length {
            let t = if seg > 0.0 { (max_length - traveled) / seg } else { 0.0 };
            out.push(GpPoint {
                co: [
                    a.co[0] + dx * t,
                    a.co[1] + dy * t,
                    a.co[2] + dz * t,
                ],
                pressure: a.pressure + (b.pressure - a.pressure) * t,
                vertex_group_weight: a.vertex_group_weight
                    + (b.vertex_group_weight - a.vertex_group_weight) * t,
                color: [
                    a.color[0] + (b.color[0] - a.color[0]) * t,
                    a.color[1] + (b.color[1] - a.color[1]) * t,
                    a.color[2] + (b.color[2] - a.color[2]) * t,
                    a.color[3] + (b.color[3] - a.color[3]) * t,
                ],
                handle_left: lerp_gp_opt3(a.handle_left, b.handle_left, t),
                handle_right: lerp_gp_opt3(a.handle_right, b.handle_right, t),
                radius: a.radius + (b.radius - a.radius) * t,
                aspect_ratio: a.aspect_ratio + (b.aspect_ratio - a.aspect_ratio) * t,
                u_scale: a.u_scale + (b.u_scale - a.u_scale) * t,
                uv_rotation: a.uv_rotation + (b.uv_rotation - a.uv_rotation) * t,
                opacity: a.opacity + (b.opacity - a.opacity) * t,
                delta_time: a.delta_time + (b.delta_time - a.delta_time) * t,
                ..a
            });
            break;
        }
        traveled += seg;
        out.push(b);
    }
    GpStroke {
        points: out,
        material_index: stroke.material_index,
        cyclic: stroke.cyclic,
        ..stroke.clone()
    }
}

pub fn gp_smooth_stroke(stroke: &GpStroke, iterations: usize) -> GpStroke {
    if stroke.points.len() < 3 || iterations == 0 {
        return stroke.clone();
    }
    let lerp_point = |a: &GpPoint, b: &GpPoint, t: f32| GpPoint {
        co: [
            a.co[0] + (b.co[0] - a.co[0]) * t,
            a.co[1] + (b.co[1] - a.co[1]) * t,
            a.co[2] + (b.co[2] - a.co[2]) * t,
        ],
        pressure: a.pressure + (b.pressure - a.pressure) * t,
        vertex_group_weight: a.vertex_group_weight + (b.vertex_group_weight - a.vertex_group_weight) * t,
        color: [a.color[0] + (b.color[0] - a.color[0]) * t, a.color[1] + (b.color[1] - a.color[1]) * t, a.color[2] + (b.color[2] - a.color[2]) * t, a.color[3] + (b.color[3] - a.color[3]) * t],
        handle_left: lerp_gp_opt3(a.handle_left, b.handle_left, t),
        handle_right: lerp_gp_opt3(a.handle_right, b.handle_right, t),
        radius: a.radius + (b.radius - a.radius) * t,
        aspect_ratio: a.aspect_ratio + (b.aspect_ratio - a.aspect_ratio) * t,
        u_scale: a.u_scale + (b.u_scale - a.u_scale) * t,
        uv_rotation: a.uv_rotation + (b.uv_rotation - a.uv_rotation) * t,
        opacity: a.opacity + (b.opacity - a.opacity) * t,
        delta_time: a.delta_time + (b.delta_time - a.delta_time) * t,
        ..*a
    };
    let mut current: Vec<GpPoint> = stroke.points.clone();
    for _ in 0..iterations {
        let mut next = Vec::with_capacity(current.len() * 2);
        next.push(current[0]);
        for w in current.windows(2) {
            next.push(lerp_point(&w[0], &w[1], 0.25));
            next.push(lerp_point(&w[0], &w[1], 0.75));
        }
        next.push(current[current.len() - 1]);
        current = next;
    }
    GpStroke {
        points: current,
        material_index: stroke.material_index,
        cyclic: stroke.cyclic,
        ..stroke.clone()
    }
}

pub(crate) fn stroke_centroid(stroke: &GpStroke) -> [f32; 3] {
    if stroke.points.is_empty() {
        return [0.0, 0.0, 0.0];
    }
    let mut sum = [0.0f32; 3];
    for p in &stroke.points {
        sum[0] += p.co[0];
        sum[1] += p.co[1];
        sum[2] += p.co[2];
    }
    let n = stroke.points.len() as f32;
    [sum[0] / n, sum[1] / n, sum[2] / n]
}

pub fn gp_envelope_stroke(stroke: &GpStroke, amplitude: f32) -> GpStroke {
    let c = stroke_centroid(stroke);
    let n = stroke.points.len().max(1);
    let mut out = stroke.clone();
    for (i, p) in out.points.iter_mut().enumerate() {
        let u = i as f32 / (n - 1).max(1) as f32;
        let scale = 1.0 + amplitude * (std::f32::consts::PI * u).sin();
        p.co = [
            c[0] + (p.co[0] - c[0]) * scale,
            c[1] + (p.co[1] - c[1]) * scale,
            c[2] + (p.co[2] - c[2]) * scale,
        ];
    }
    out
}

pub fn gp_noise_stroke(stroke: &GpStroke, scale: f32, strength: f32, seed: f32) -> GpStroke {
    let mut out = stroke.clone();
    for (i, p) in out.points.iter_mut().enumerate() {
        let t = i as f32 * scale + seed;
        p.co[0] += strength * (t * 1.7).sin();
        p.co[1] += strength * (t * 2.3 + 1.3).sin();
        p.co[2] += strength * (t * 2.9 + 2.1).sin();
    }
    out
}

pub fn gp_offset_stroke(stroke: &GpStroke, distance: f32) -> GpStroke {
    let pts: Vec<geometry::core::math::Vec3> = stroke
        .points
        .iter()
        .map(|p| geometry::core::math::Vec3::new(p.co[0] as f64, p.co[1] as f64, p.co[2] as f64))
        .collect();
    let offset = geometry::grease_pencil::offset_stroke_xy(&pts, distance as f64);
    let mut out = stroke.clone();
    for (dst, src) in out.points.iter_mut().zip(offset.iter()) {
        dst.co = [src.x as f32, src.y as f32, src.z as f32];
    }
    out
}

pub fn gp_opacity(stroke: &GpStroke, factor: f32) -> GpStroke {
    let mut out = stroke.clone();
    let f = factor.max(0.0);
    out.fill_opacity = (out.fill_opacity * f).clamp(0.0, 1.0);
    for p in &mut out.points {
        p.color[3] = (p.color[3] * f).clamp(0.0, 1.0);
    }
    out
}

pub fn gp_hook_stroke(
    stroke: &GpStroke,
    center: [f32; 3],
    falloff_radius: f32,
    translation: [f32; 3],
) -> GpStroke {
    let mut out = stroke.clone();
    if !(falloff_radius > 0.0) {
        return out;
    }
    for p in &mut out.points {
        let dx = p.co[0] - center[0];
        let dy = p.co[1] - center[1];
        let dz = p.co[2] - center[2];
        let d = (dx * dx + dy * dy + dz * dz).sqrt();
        if d >= falloff_radius {
            continue;
        }
        let w = 0.5 * (1.0 + (std::f32::consts::PI * d / falloff_radius).cos());
        p.co = [
            p.co[0] + translation[0] * w,
            p.co[1] + translation[1] * w,
            p.co[2] + translation[2] * w,
        ];
    }
    out
}

pub fn gp_hook_stroke_blender(
    stroke: &GpStroke,
    center: [f32; 3],
    falloff_radius: f32,
    translation: [f32; 3],
) -> GpStroke {
    let mut out = stroke.clone();
    if !(falloff_radius > 0.0) {
        return out;
    }
    for p in &mut out.points {
        let dx = p.co[0] - center[0];
        let dy = p.co[1] - center[1];
        let dz = p.co[2] - center[2];
        let d = (dx * dx + dy * dy + dz * dz).sqrt();
        if d >= falloff_radius {
            continue;
        }
        let t = (1.0 - d.sqrt() / falloff_radius).clamp(0.0, 1.0);
        let w = t * t * (3.0 - 2.0 * t);
        p.co = [
            p.co[0] + translation[0] * w,
            p.co[1] + translation[1] * w,
            p.co[2] + translation[2] * w,
        ];
    }
    out
}

pub fn gp_lattice_stroke(stroke: &GpStroke, lattice: &geometry::core::lattice::LatticeObject) -> GpStroke {
    let mut out = stroke.clone();
    for p in &mut out.points {
        let v = lattice.deform_point(geometry::core::math::Vec3::new(
            p.co[0] as f64,
            p.co[1] as f64,
            p.co[2] as f64,
        ));
        p.co = [v.x as f32, v.y as f32, v.z as f32];
    }
    out
}

pub fn gp_weight_angle(stroke: &GpStroke, power: f32) -> GpStroke {
    let mut out = stroke.clone();
    let n = out.points.len();
    if n < 3 {
        return out;
    }
    for i in 1..n - 1 {
        let a = out.points[i - 1].co;
        let b = out.points[i].co;
        let c = out.points[i + 1].co;
        let v1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v2 = [c[0] - b[0], c[1] - b[1], c[2] - b[2]];
        let l1 = (v1[0] * v1[0] + v1[1] * v1[1] + v1[2] * v1[2]).sqrt();
        let l2 = (v2[0] * v2[0] + v2[1] * v2[1] + v2[2] * v2[2]).sqrt();
        if l1 <= 1e-12 || l2 <= 1e-12 {
            continue;
        }
        let cos = ((v1[0] * v2[0] + v1[1] * v2[1] + v1[2] * v2[2]) / (l1 * l2)).clamp(-1.0, 1.0);
        let bend = cos.acos() / std::f32::consts::PI;
        let w = (1.0 - bend).powf(power.max(0.0));
        out.points[i].pressure = stroke.points[i].pressure * w;
        if out.points[i].radius > 0.0 {
            out.points[i].radius *= w;
        }
    }
    out
}

pub fn gp_weight_proximity(stroke: &GpStroke, center: [f32; 3], radius: f32) -> GpStroke {
    let mut out = stroke.clone();
    if !(radius > 0.0) {
        return out;
    }
    for p in &mut out.points {
        let dx = p.co[0] - center[0];
        let dy = p.co[1] - center[1];
        let dz = p.co[2] - center[2];
        let d = (dx * dx + dy * dy + dz * dz).sqrt();
        let w = if d >= radius {
            0.0
        } else {
            0.5 * (1.0 + (std::f32::consts::PI * d / radius).cos())
        };
        p.pressure *= w;
        if p.radius > 0.0 {
            p.radius *= w;
        }
    }
    out
}

pub fn gp_color_from_pressure(stroke: &GpStroke, low: [f32; 4], high: [f32; 4]) -> GpStroke {
    let mut out = stroke.clone();
    for p in &mut out.points {
        let t = p.pressure.clamp(0.0, 1.0);
        p.color = [
            low[0] + (high[0] - low[0]) * t,
            low[1] + (high[1] - low[1]) * t,
            low[2] + (high[2] - low[2]) * t,
            low[3] + (high[3] - low[3]) * t,
        ];
    }
    out
}

pub(crate) fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub(crate) fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn closest_on_triangle(p: [f32; 3], a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    let ab = sub3(b, a);
    let ac = sub3(c, a);
    let ap = sub3(p, a);
    let d1 = dot3(ab, ap);
    let d2 = dot3(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = sub3(p, b);
    let d3 = dot3(ab, bp);
    let d4 = dot3(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return [a[0] + ab[0] * v, a[1] + ab[1] * v, a[2] + ab[2] * v];
    }
    let cp = sub3(p, c);
    let d5 = dot3(ab, cp);
    let d6 = dot3(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return [a[0] + ac[0] * w, a[1] + ac[1] * w, a[2] + ac[2] * w];
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return [b[0] + (c[0] - b[0]) * w, b[1] + (c[1] - b[1]) * w, b[2] + (c[2] - b[2]) * w];
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    [
        a[0] + ab[0] * v + ac[0] * w,
        a[1] + ab[1] * v + ac[1] * w,
        a[2] + ab[2] * v + ac[2] * w,
    ]
}

pub fn gp_shrinkwrap(stroke: &GpStroke, target: &geometry::core::mesh::PolyMesh) -> GpStroke {
    let mut out = stroke.clone();
    for p in &mut out.points {
        let mut best: Option<(f32, [f32; 3])> = None;
        for face in &target.faces {
            if face.verts.len() < 3 {
                continue;
            }
            let va = target.verts[face.verts[0]];
            let a = [va.x as f32, va.y as f32, va.z as f32];
            for i in 1..face.verts.len() - 1 {
                let vb = target.verts[face.verts[i]];
                let vc = target.verts[face.verts[i + 1]];
                let b = [vb.x as f32, vb.y as f32, vb.z as f32];
                let c = [vc.x as f32, vc.y as f32, vc.z as f32];
                let cp = closest_on_triangle(p.co, a, b, c);
                let dvec = sub3(p.co, cp);
                let d = dot3(dvec, dvec);
                if best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, cp));
                }
            }
        }
        if let Some((_, cp)) = best {
            p.co = cp;
        }
    }
    out
}

pub fn gp_texture<F: Fn(f32, f32) -> [f32; 4]>(stroke: &GpStroke, scale: f32, sampler: F) -> GpStroke {
    let mut out = stroke.clone();
    for p in &mut out.points {
        let tex = sampler(p.co[0] * scale, p.co[1] * scale);
        p.color = [
            p.color[0] * tex[0],
            p.color[1] * tex[1],
            p.color[2] * tex[2],
            p.color[3] * tex[3],
        ];
    }
    out
}

pub fn gp_texture_checker(stroke: &GpStroke, scale: f32, invert: bool) -> GpStroke {
    gp_texture(stroke, scale, move |u, v| {
        let cell = (u.floor() as i64 + v.floor() as i64).rem_euclid(2) == 0;
        let dark = if invert { cell } else { !cell };
        if dark {
            [0.0, 0.0, 0.0, 1.0]
        } else {
            [1.0, 1.0, 1.0, 1.0]
        }
    })
}

pub fn gp_build_stroke(stroke: &GpStroke, fraction: f32) -> GpStroke {
    let frac = if fraction.is_finite() {
        fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut out = stroke.clone();
    if frac >= 1.0 || stroke.points.len() < 2 {
        return out;
    }
    if frac <= 0.0 {
        out.points.clear();
        return out;
    }
    let mut total = 0.0f32;
    for w in stroke.points.windows(2) {
        let d = sub3(w[1].co, w[0].co);
        total += dot3(d, d).sqrt();
    }
    let target = frac * total;
    let mut kept: Vec<GpPoint> = vec![stroke.points[0]];
    let mut acc = 0.0f32;
    for w in stroke.points.windows(2) {
        let d = sub3(w[1].co, w[0].co);
        let seg = dot3(d, d).sqrt();
        if acc + seg >= target && seg > 1e-12 {
            let f = ((target - acc) / seg).clamp(0.0, 1.0);
            let mut cut = w[0];
            cut.co = [
                w[0].co[0] + d[0] * f,
                w[0].co[1] + d[1] * f,
                w[0].co[2] + d[2] * f,
            ];
            if kept.len() > 1 || f > 0.0 {
                kept.push(cut);
            }
            break;
        }
        acc += seg;
        kept.push(w[1]);
    }
    out.points = kept;
    out
}

pub fn gp_outline_stroke(stroke: &GpStroke, thickness: f32) -> GpStroke {
    if stroke.points.len() < 2 {
        return stroke.clone();
    }
    let half = (if thickness.is_finite() {
        thickness
    } else {
        0.0
    })
    .max(0.0)
        * 0.5;
    let n = stroke.points.len();
    let mut left: Vec<GpPoint> = Vec::with_capacity(n);
    let mut right: Vec<GpPoint> = Vec::with_capacity(n);
    for i in 0..n {
        let prev = stroke.points[i.saturating_sub(1)].co;
        let next = stroke.points[(i + 1).min(n - 1)].co;
        let (mut dx, mut dy) = (next[0] - prev[0], next[1] - prev[1]);
        let len = (dx * dx + dy * dy).sqrt();
        if len <= 1e-12 {
            dx = 1.0;
            dy = 0.0;
        } else {
            dx /= len;
            dy /= len;
        }
        let (nx, ny) = (-dy, dx);
        let mut lp = stroke.points[i];
        lp.co = [lp.co[0] + nx * half, lp.co[1] + ny * half, lp.co[2]];
        left.push(lp);
        let mut rp = stroke.points[i];
        rp.co = [rp.co[0] - nx * half, rp.co[1] - ny * half, rp.co[2]];
        right.push(rp);
    }
    right.reverse();
    let mut out = stroke.clone();
    out.points = left;
    out.points.extend(right);
    out.cyclic = true;
    out
}

pub fn gp_armature_stroke(stroke: &GpStroke, bone_matrix: &[f32; 16]) -> GpStroke {
    let mut out = stroke.clone();
    for p in &mut out.points {
        let w = p.vertex_group_weight.clamp(0.0, 1.0);
        if w <= 0.0 {
            continue;
        }
        let (x, y, z) = (p.co[0], p.co[1], p.co[2]);
        let transformed = [
            bone_matrix[0] * x + bone_matrix[1] * y + bone_matrix[2] * z + bone_matrix[3],
            bone_matrix[4] * x + bone_matrix[5] * y + bone_matrix[6] * z + bone_matrix[7],
            bone_matrix[8] * x + bone_matrix[9] * y + bone_matrix[10] * z + bone_matrix[11],
        ];
        let bw = bone_matrix[12] * x + bone_matrix[13] * y + bone_matrix[14] * z + bone_matrix[15];
        let transformed = if bw.abs() > 1e-12 && (bw - 1.0).abs() > 1e-12 {
            [transformed[0] / bw, transformed[1] / bw, transformed[2] / bw]
        } else {
            transformed
        };
        p.co = [
            p.co[0] + (transformed[0] - p.co[0]) * w,
            p.co[1] + (transformed[1] - p.co[1]) * w,
            p.co[2] + (transformed[2] - p.co[2]) * w,
        ];
    }
    out
}

pub fn gp_armature_stroke_multibone(
    stroke: &GpStroke,
    bone_names: &[String],
    skin_mats: &BTreeMap<String, rigging::core::Transform>,
    bone_order: &[String],
) -> GpStroke {
    use rigging::core::{Transform, Vec3 as RVec3};
    let index_of: std::collections::HashMap<&str, usize> = bone_order
        .iter()
        .enumerate()
        .map(|(i, n)| (n.as_str(), i))
        .collect();
    let mats: Vec<Transform> = bone_order
        .iter()
        .map(|n| skin_mats.get(n).copied().unwrap_or_default())
        .collect();
    let row_for = |p: &GpPoint| -> ([u16; 4], [f32; 4]) {
        let mut joints = [0u16; 4];
        let mut weights = [0.0f32; 4];
        let mut k = 0usize;
        for slot in 0..4 {
            let w = p.bone_weights[slot];
            if w <= 0.0 {
                continue;
            }
            let Some(name) = bone_names.get(p.bone_indices[slot] as usize) else {
                continue;
            };
            let Some(&bi) = index_of.get(name.as_str()) else {
                continue;
            };
            joints[k] = bi as u16;
            weights[k] = w;
            k += 1;
        }
        (joints, weights)
    };
    let to_r = |c: [f32; 3]| RVec3::new(c[0] as f64, c[1] as f64, c[2] as f64);
    let mut points: Vec<RVec3> = Vec::new();
    let mut joints: Vec<[u16; 4]> = Vec::new();
    let mut weights: Vec<[f32; 4]> = Vec::new();
    for p in &stroke.points {
        points.push(to_r(p.co));
        let (j, w) = row_for(p);
        joints.push(j);
        weights.push(w);
    }
    let n_points = stroke.points.len();
    let mut handle_rows: Vec<(usize, bool)> = Vec::new();
    for (i, p) in stroke.points.iter().enumerate() {
        if p.handle_left.is_some() {
            points.push(to_r(p.handle_left.unwrap()));
            let (j, w) = row_for(p);
            joints.push(j);
            weights.push(w);
            handle_rows.push((i, false));
        }
        if p.handle_right.is_some() {
            points.push(to_r(p.handle_right.unwrap()));
            let (j, w) = row_for(p);
            joints.push(j);
            weights.push(w);
            handle_rows.push((i, true));
        }
    }
    let deformed = rigging::bind::deform_points_lbs(&points, &joints, &weights, &mats);
    let to_f = |v: RVec3| [v.x as f32, v.y as f32, v.z as f32];
    let mut out = stroke.clone();
    for (i, p) in out.points.iter_mut().enumerate() {
        p.co = to_f(deformed[i]);
    }
    for (ordinal, (point_idx, is_right)) in handle_rows.iter().enumerate() {
        let v = to_f(deformed[n_points + ordinal]);
        if *is_right {
            out.points[*point_idx].handle_right = Some(v);
        } else {
            out.points[*point_idx].handle_left = Some(v);
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GpDatablockEraseMode {
    #[default]
    Hard,
    Soft,
    Stroke,
    KeepCaps,
}

impl GpDatablockEraseMode {
    fn to_geometry(self) -> geometry::grease_pencil::GpEraseMode {
        use geometry::grease_pencil::GpEraseMode as G;
        match self {
            GpDatablockEraseMode::Hard => G::Hard,
            GpDatablockEraseMode::Soft => G::Soft,
            GpDatablockEraseMode::Stroke => G::Stroke,
            GpDatablockEraseMode::KeepCaps => G::KeepCaps,
        }
    }
}

fn gp_stroke_to_geometry_data(stroke: &GpStroke) -> geometry::grease_pencil::GpStrokeData {
    use geometry::core::math::Vec3 as GVec3;
    let points: Vec<GVec3> = stroke
        .points
        .iter()
        .map(|p| GVec3::new(p.co[0] as f64, p.co[1] as f64, p.co[2] as f64))
        .collect();
    let mut data = geometry::grease_pencil::GpStrokeData::with_radii_colors_cyclic(
        points.clone(),
        stroke
            .points
            .iter()
            .map(|p| p.effective_radius() as f64)
            .collect(),
        stroke
            .points
            .iter()
            .map(|p| {
                [
                    p.color[0] as f64,
                    p.color[1] as f64,
                    p.color[2] as f64,
                    p.color[3] as f64,
                ]
            })
            .collect(),
        stroke.cyclic,
    );
    for (i, p) in stroke.points.iter().enumerate() {
        let to_g = |c: [f32; 3]| GVec3::new(c[0] as f64, c[1] as f64, c[2] as f64);
        data.handles_left[i] = p.handle_left.map(to_g).unwrap_or(points[i]);
        data.handles_right[i] = p.handle_right.map(to_g).unwrap_or(points[i]);
    }
    data
}

fn gp_geometry_data_to_stroke(
    template: &GpStroke,
    data: &geometry::grease_pencil::GpStrokeData,
    keep_caps: bool,
) -> GpStroke {
    let has_handles = template.curve_type != GpCurveType::Poly;
    let points: Vec<GpPoint> = data
        .points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let mut gp = GpPoint::new(p.x as f32, p.y as f32, p.z as f32);
            gp.pressure = data.radii.get(i).copied().unwrap_or(1.0) as f32;
            gp.radius = gp.pressure;
            if let Some(c) = data.colors.get(i) {
                gp.color = [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32];
            }
            if has_handles {
                let hl = data.handles_left.get(i).copied().unwrap_or(*p);
                let hr = data.handles_right.get(i).copied().unwrap_or(*p);
                gp.handle_left = Some([hl.x as f32, hl.y as f32, hl.z as f32]);
                gp.handle_right = Some([hr.x as f32, hr.y as f32, hr.z as f32]);
            }
            gp
        })
        .collect();
    let mut out = template.clone();
    out.points = points;
    out.cyclic = data.cyclic;
    if keep_caps {
        out.start_cap = GpCapType::Round;
        out.end_cap = GpCapType::Round;
    }
    out
}

pub fn gp_erase_datablock_stroke(
    stroke: &GpStroke,
    center: [f32; 3],
    radius: f32,
    mode: GpDatablockEraseMode,
) -> Vec<GpStroke> {
    let data = gp_stroke_to_geometry_data(stroke);
    let keep_caps = mode == GpDatablockEraseMode::KeepCaps;
    geometry::grease_pencil::gp_erase_stroke(
        &data,
        geometry::core::math::Vec3::new(
            center[0] as f64,
            center[1] as f64,
            center[2] as f64,
        ),
        radius as f64,
        mode.to_geometry(),
    )
    .iter()
    .map(|d| gp_geometry_data_to_stroke(stroke, d, keep_caps))
    .collect()
}

pub fn gp_sculpt_datablock_stroke(
    stroke: &GpStroke,
    params: &geometry::grease_pencil::GpSculptParams,
) -> GpStroke {
    let data = gp_stroke_to_geometry_data(stroke);
    let out = geometry::grease_pencil::gp_sculpt_stroke(&data, params);
    gp_geometry_data_to_stroke(stroke, &out, false)
}

#[expect(clippy::too_many_arguments, reason = "explicit kernel/pipeline parameters match existing public/internal call contract without wrapper allocation")]
pub fn gp_vertex_paint_datablock_stroke(
    stroke: &GpStroke,
    mode: geometry::grease_pencil::GpVertexPaintMode,
    center: [f32; 3],
    radius: f32,
    color: [f32; 4],
    strength: f32,
) -> GpStroke {
    let data = gp_stroke_to_geometry_data(stroke);
    let out = geometry::grease_pencil::gp_vertex_paint_stroke(
        &data,
        mode,
        geometry::core::math::Vec3::new(
            center[0] as f64,
            center[1] as f64,
            center[2] as f64,
        ),
        radius as f64,
        [
            color[0] as f64,
            color[1] as f64,
            color[2] as f64,
            color[3] as f64,
        ],
        strength as f64,
    );
    gp_geometry_data_to_stroke(stroke, &out, false)
}

impl GpLayer {
    pub fn sculpt_at(
        &mut self,
        frame_number: i32,
        mode: geometry::grease_pencil::GpSculptMode,
        params: &geometry::grease_pencil::GpSculptParams,
    ) -> usize {
        let Some(frame) = self.frames.get_mut(&frame_number) else {
            return 0;
        };
        if mode == geometry::grease_pencil::GpSculptMode::Clone {
            let clones: Vec<GpStroke> = frame
                .strokes
                .iter()
                .map(|s| gp_sculpt_datablock_stroke(s, params))
                .collect();
            frame.strokes.extend(clones);
        } else {
            frame.strokes = frame
                .strokes
                .iter()
                .map(|s| gp_sculpt_datablock_stroke(s, params))
                .collect();
        }
        frame.strokes.len()
    }

    pub fn erase_at(
        &mut self,
        frame_number: i32,
        center: [f32; 3],
        radius: f32,
        mode: GpDatablockEraseMode,
    ) -> usize {
        let Some(frame) = self.frames.get_mut(&frame_number) else {
            return 0;
        };
        let mut out: Vec<GpStroke> = Vec::new();
        for stroke in &frame.strokes {
            out.extend(gp_erase_datablock_stroke(stroke, center, radius, mode));
        }
        let count = out.len();
        frame.strokes = out;
        count
    }
}

pub fn gp_stroke_trim(stroke: &GpStroke) -> GpStroke {
    let n = stroke.points.len();
    if n < 4 {
        return stroke.clone();
    }
    let seg_closest = |a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]| -> Option<(f32, f32, f32)> {
        let u = glam::Vec3::from_array(b) - glam::Vec3::from_array(a);
        let v = glam::Vec3::from_array(d) - glam::Vec3::from_array(c);
        let w0 = glam::Vec3::from_array(a) - glam::Vec3::from_array(c);
        let aa = u.dot(u);
        let bb = u.dot(v);
        let cc = v.dot(v);
        let dd = u.dot(w0);
        let ee = v.dot(w0);
        let denom = aa * cc - bb * bb;
        if denom.abs() < 1e-12 || aa < 1e-12 || cc < 1e-12 {
            return None;
        }
        let s = (bb * ee - cc * dd) / denom;
        let t = (aa * ee - bb * dd) / denom;
        if !(0.0..=1.0).contains(&s) || !(0.0..=1.0).contains(&t) {
            return None;
        }
        let pa = glam::Vec3::from_array(a) + u * s;
        let pc = glam::Vec3::from_array(c) + v * t;
        let dist = pa.distance(pc);
        if dist < 1e-5 {
            Some((s, t, pa.x))
        } else {
            None
        }
    };
    for i in 0..n - 1 {
        for j in (i + 2)..n - 1 {
            if stroke.cyclic && i == 0 && j == n - 2 {
                continue;
            }
            if let Some((s, _t, _)) = seg_closest(
                stroke.points[i].co,
                stroke.points[i + 1].co,
                stroke.points[j].co,
                stroke.points[j + 1].co,
            ) {
                if s <= 1e-9 {
                    continue;
                }
                let hit = gp_lerp_gp_point(&stroke.points[i], &stroke.points[i + 1], s);
                let mut points: Vec<GpPoint> = stroke.points[..=i].to_vec();
                points.push(hit);
                let mut out = stroke.clone();
                out.points = points;
                out.cyclic = false;
                return out;
            }
        }
    }
    stroke.clone()
}

pub(crate) fn gp_lerp_gp_point(a: &GpPoint, b: &GpPoint, t: f32) -> GpPoint {
    let mut p = *a;
    p.co = [
        a.co[0] + (b.co[0] - a.co[0]) * t,
        a.co[1] + (b.co[1] - a.co[1]) * t,
        a.co[2] + (b.co[2] - a.co[2]) * t,
    ];
    p.pressure = a.pressure + (b.pressure - a.pressure) * t;
    p.vertex_group_weight =
        a.vertex_group_weight + (b.vertex_group_weight - a.vertex_group_weight) * t;
    p.radius = a.radius + (b.radius - a.radius) * t;
    p.aspect_ratio = a.aspect_ratio + (b.aspect_ratio - a.aspect_ratio) * t;
    p.u_scale = a.u_scale + (b.u_scale - a.u_scale) * t;
    p.uv_rotation = a.uv_rotation + (b.uv_rotation - a.uv_rotation) * t;
    p.opacity = a.opacity + (b.opacity - a.opacity) * t;
    p.delta_time = a.delta_time + (b.delta_time - a.delta_time) * t;
    p.color = [
        a.color[0] + (b.color[0] - a.color[0]) * t,
        a.color[1] + (b.color[1] - a.color[1]) * t,
        a.color[2] + (b.color[2] - a.color[2]) * t,
        a.color[3] + (b.color[3] - a.color[3]) * t,
    ];
    p.handle_left = lerp_gp_opt3(a.handle_left, b.handle_left, t);
    p.handle_right = lerp_gp_opt3(a.handle_right, b.handle_right, t);
    p
}

pub fn gp_stroke_reorder(strokes: &mut Vec<GpStroke>, from: usize, to: usize) -> bool {
    if from >= strokes.len() || to >= strokes.len() {
        return false;
    }
    let item = strokes.remove(from);
    strokes.insert(to, item);
    true
}

pub fn gp_stroke_reverse(stroke: &GpStroke) -> GpStroke {
    let mut out = stroke.clone();
    out.points.reverse();
    for p in &mut out.points {
        std::mem::swap(&mut p.handle_left, &mut p.handle_right);
    }
    out
}

pub fn gp_stroke_set_start_point(stroke: &GpStroke, index: usize) -> GpStroke {
    let mut out = stroke.clone();
    if !out.points.is_empty() {
        let i = index % out.points.len();
        out.points.rotate_left(i);
    }
    out
}

pub fn gp_stroke_split(stroke: &GpStroke, at: usize) -> (Vec<GpStroke>, Vec<GpStroke>) {
    if at == 0 || at >= stroke.points.len() {
        return (Vec::new(), Vec::new());
    }
    let mut a = stroke.clone();
    let mut b = stroke.clone();
    a.points = stroke.points[..=at].to_vec();
    b.points = stroke.points[at..].to_vec();
    a.cyclic = false;
    b.cyclic = false;
    (vec![a], vec![b])
}

pub fn gp_stroke_clean_loose(stroke: &GpStroke, tolerance: f32) -> GpStroke {
    let mut out = stroke.clone();
    if stroke.points.len() < 3 || !(tolerance > 0.0) {
        return out;
    }
    let mut kept: Vec<GpPoint> = vec![stroke.points[0].clone()];
    for p in &stroke.points[1..stroke.points.len() - 1] {
        let last = kept.last().unwrap();
        let d = glam::Vec3::from_array(p.co).distance(glam::Vec3::from_array(last.co));
        if d >= tolerance {
            kept.push(p.clone());
        }
    }
    kept.push(stroke.points[stroke.points.len() - 1].clone());
    out.points = kept;
    out
}

pub fn gp_merge_strokes_by_distance(strokes: &[GpStroke], tolerance: f32) -> Vec<GpStroke> {
    fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
        glam::Vec3::from_array(a).distance(glam::Vec3::from_array(b))
    }
    let mut pool: Vec<GpStroke> = strokes.to_vec();
    let mut merged: Vec<GpStroke> = Vec::new();
    while let Some(mut cur) = pool.first().cloned() {
        pool.remove(0);
        loop {
            let mut joined = false;
            for idx in 0..pool.len() {
                let cand = &pool[idx];
                if cand.points.is_empty() || cur.points.is_empty() {
                    continue;
                }
                let (cur_end, cand_start, cand_end) = (
                    cur.points[cur.points.len() - 1].co,
                    cand.points[0].co,
                    cand.points[cand.points.len() - 1].co,
                );
                if dist(cur_end, cand_start) <= tolerance {
                    cur.points.extend(cand.points.iter().skip(1).cloned());
                    pool.remove(idx);
                    joined = true;
                    break;
                }
                if dist(cur_end, cand_end) <= tolerance {
                    let mut rev: Vec<GpPoint> = cand.points.iter().rev().cloned().collect();
                    cur.points.extend(rev.drain(1..));
                    pool.remove(idx);
                    joined = true;
                    break;
                }
            }
            if !joined {
                break;
            }
        }
        merged.push(cur);
    }
    merged
}

pub fn gp_stroke_reproject(
    stroke: &GpStroke,
    plane: geometry::grease_pencil::GpCanvasPlane,
    camera_forward: [f32; 3],
    cursor: [f32; 3],
    triangles: &[[f32; 3]],
) -> GpStroke {
    let pts: Vec<geometry::core::math::Vec3> = stroke
        .points
        .iter()
        .map(|p| {
            geometry::core::math::Vec3::new(p.co[0] as f64, p.co[1] as f64, p.co[2] as f64)
        })
        .collect();
    let fwd = geometry::core::math::Vec3::new(
        camera_forward[0] as f64,
        camera_forward[1] as f64,
        camera_forward[2] as f64,
    );
    let cur = geometry::core::math::Vec3::new(
        cursor[0] as f64,
        cursor[1] as f64,
        cursor[2] as f64,
    );
    let tris: Vec<geometry::core::math::Vec3> = triangles
        .iter()
        .map(|c| geometry::core::math::Vec3::new(c[0] as f64, c[1] as f64, c[2] as f64))
        .collect();
    let projected = if tris.is_empty() {
        geometry::grease_pencil::gp_reproject_points(&pts, plane, fwd, cur)
    } else {
        geometry::grease_pencil::gp_reproject_points_surface(&pts, &tris)
    };
    let mut out = stroke.clone();
    for (p, q) in out.points.iter_mut().zip(projected.iter()) {
        p.co = [q.x as f32, q.y as f32, q.z as f32];
    }
    out
}

pub fn gp_boolean_datablock_strokes(
    a: &GpStroke,
    b: &GpStroke,
    op: geometry::grease_pencil::GpBooleanOp,
) -> Vec<GpStroke> {
    let to_g = |s: &GpStroke| -> Vec<geometry::core::math::Vec3> {
        s.points
            .iter()
            .map(|p| {
                geometry::core::math::Vec3::new(p.co[0] as f64, p.co[1] as f64, p.co[2] as f64)
            })
            .collect()
    };
    let loops = geometry::grease_pencil::gp_boolean_loops(&to_g(a), &to_g(b), op);
    let template_point = a.points.first().cloned().unwrap_or_default();
    loops
        .into_iter()
        .filter(|l| l.len() >= 3)
        .map(|l| {
            let mut out = a.clone();
            out.points = l
                .iter()
                .map(|p| {
                    let mut gp = template_point.clone();
                    gp.co = [p.x as f32, p.y as f32, p.z as f32];
                    gp
                })
                .collect();
            out.cyclic = true;
            out
        })
        .collect()
}

pub fn gp_flood_fill_datablock_stroke(
    strokes: &[GpStroke],
    seed: [f32; 3],
    leak_size: f32,
    cell: f32,
    template: &GpStroke,
) -> Option<GpStroke> {
    use geometry::core::math::Vec3 as GVec3;
    let to_g = |c: [f32; 3]| GVec3::new(c[0] as f64, c[1] as f64, c[2] as f64);
    let all: Vec<GVec3> = strokes
        .iter()
        .flat_map(|s| s.points.iter().map(|p| to_g(p.co)))
        .collect();
    if all.len() < 3 {
        return None;
    }
    let mut normal = GVec3::ZERO;
    for i in 0..all.len() {
        normal = normal + all[i].cross(all[(i + 1) % all.len()]);
    }
    if normal.len_sq() < 1e-24 {
        return None;
    }
    let normal = normal.normalized();
    let origin = all[0];
    let seed_g3 = to_g(seed);
    let seed_axis = if normal.z.abs() < 0.9 {
        GVec3::new(0.0, 0.0, 1.0)
    } else {
        GVec3::new(1.0, 0.0, 0.0)
    };
    let u = seed_axis.cross(normal).normalized();
    let v = normal.cross(u);
    let project = |p: GVec3| {
        let rel = p - origin;
        (rel.dot(u), rel.dot(v))
    };
    let lines2d: Vec<Vec<(f64, f64)>> = strokes
        .iter()
        .map(|s| s.points.iter().map(|p| project(to_g(p.co))).collect())
        .collect();
    let refs: Vec<&[(f64, f64)]> = lines2d.iter().map(|l| l.as_slice()).collect();
    let loop2d = geometry::grease_pencil::gp_flood_fill_loop(
        &refs,
        project(seed_g3),
        leak_size as f64,
        cell as f64,
    )?;
    let mut out = template.clone();
    out.points = loop2d
        .iter()
        .map(|&(x, y)| {
            let p = origin + u * x + v * y;
            let mut gp = GpPoint::new(p.x as f32, p.y as f32, p.z as f32);
            gp.radius = template
                .points
                .first()
                .map(|t| t.effective_radius())
                .unwrap_or(0.01);
            gp
        })
        .collect();
    out.cyclic = true;
    Some(out)
}

pub fn gp_trace_image_datablock_strokes(
    pixels: &[Vec<f32>],
    threshold: f32,
    min_area_cells: f64,
    pixel_size: f32,
    template: &GpStroke,
) -> Vec<GpStroke> {
    geometry::grease_pencil::gp_trace_image_loops(pixels, threshold, min_area_cells)
        .into_iter()
        .map(|ring| {
            let mut out = template.clone();
            out.points = ring
                .iter()
                .map(|&(x, y)| {
                    let mut gp = GpPoint::new(
                        (x as f32) * pixel_size,
                        (y as f32) * pixel_size,
                        0.0,
                    );
                    gp.radius = template
                        .points
                        .first()
                        .map(|t| t.effective_radius())
                        .unwrap_or(0.01);
                    gp
                })
                .collect();
            out.cyclic = true;
            out
        })
        .collect()
}

pub fn gp_bake_transform_animation(
    layer: &mut GpLayer,
    base_strokes: &[GpStroke],
    matrices: &[(i32, [f32; 16])],
) -> usize {
    let mut count = 0usize;
    for (frame_number, cols) in matrices {
        let m = glam::Mat4::from_cols_array(cols);
        let strokes: Vec<GpStroke> = base_strokes
            .iter()
            .map(|s| {
                let mut out = s.clone();
                for p in &mut out.points {
                    p.co = m.transform_point3(glam::Vec3::from_array(p.co)).to_array();
                    if let Some(h) = &mut p.handle_left {
                        *h = m.transform_point3(glam::Vec3::from_array(*h)).to_array();
                    }
                    if let Some(h) = &mut p.handle_right {
                        *h = m.transform_point3(glam::Vec3::from_array(*h)).to_array();
                    }
                }
                out
            })
            .collect();
        layer.frames.insert(
            *frame_number,
            GpFrame {
                frame_number: *frame_number,
                strokes,
                props: GpLayerProps::default(),
                frame_type: GpKeyframeType::Keyframe,
                duration: 0,
                drawing_id: None,
            },
        );
        count += 1;
    }
    count
}

pub fn gp_convert_points_to_stroke(
    points: &[[f32; 3]],
    cyclic: bool,
    template: &GpStroke,
) -> GpStroke {
    let mut out = template.clone();
    out.points = points
        .iter()
        .map(|c| {
            let mut gp = GpPoint::new(c[0], c[1], c[2]);
            if let Some(t) = template.points.first() {
                gp.color = t.color;
                gp.radius = t.effective_radius();
                gp.pressure = t.pressure;
            }
            gp
        })
        .collect();
    out.cyclic = cyclic;
    out
}

pub fn gp_convert_mesh_to_strokes(
    mesh: &geometry::core::PolyMesh,
    template: &GpStroke,
) -> Vec<GpStroke> {
    geometry::grease_pencil::gp_mesh_boundary_loops(mesh)
        .iter()
        .map(|loop_pts| {
            let pts: Vec<[f32; 3]> = loop_pts
                .iter()
                .map(|p| [p.x as f32, p.y as f32, p.z as f32])
                .collect();
            gp_convert_points_to_stroke(&pts, true, template)
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpGuidesSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub kind: GpGuideKindDb,
    #[serde(default)]
    pub center: [f32; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpGuideKindDb {
    #[default]
    Grid,
    Circular,
    Iso,
    Parallel,
    Radial,
}

impl GpGuidesSettings {
    pub fn snap_point(&self, point: [f32; 3], spacing_or_step: f64) -> [f32; 3] {
        if !self.enabled {
            return point;
        }
        let center = (self.center[0] as f64, self.center[1] as f64);
        let kind = match self.kind {
            GpGuideKindDb::Grid => geometry::grease_pencil::GpGuideKind::Grid {
                spacing: spacing_or_step,
            },
            GpGuideKindDb::Circular => geometry::grease_pencil::GpGuideKind::Circular {
                center,
                step_rad: spacing_or_step.to_radians(),
            },
            GpGuideKindDb::Iso => geometry::grease_pencil::GpGuideKind::Iso,
            GpGuideKindDb::Parallel => geometry::grease_pencil::GpGuideKind::Parallel {
                angle_rad: spacing_or_step.to_radians(),
            },
            GpGuideKindDb::Radial => geometry::grease_pencil::GpGuideKind::Radial {
                center,
                spokes: spacing_or_step.max(1.0) as usize,
            },
        };
        let (x, y) =
            geometry::grease_pencil::gp_snap_to_guide((point[0] as f64, point[1] as f64), &kind);
        [x as f32, y as f32, point[2]]
    }
}


