use super::*;

impl GpModifierStack {
    pub fn mapped_frame(&self, frame: i32) -> i32 {
        let mut f = frame;
        for e in &self.modifiers {
            if !e.influence.enabled || e.influence.influence <= 0.0 {
                continue;
            }
            if let GpModifier::TimeOffset {
                frames,
                mode,
                scale,
                map,
                chain_segments,
            } = &e.modifier
            {
                f = match mode {
                    GpTimeModeDb::Regular => f + *frames,
                    GpTimeModeDb::Chain => {
                        if chain_segments.is_empty() {
                            f + *frames
                        } else {
                            let mut cum_offset = 0i32;
                            for &[seg_start, seg_end, seg_offset] in chain_segments {
                                let (lo, hi) = if seg_start <= seg_end {
                                    (seg_start, seg_end)
                                } else {
                                    (seg_end, seg_start)
                                };
                                if f >= lo {
                                    cum_offset += seg_offset;
                                    if f <= hi {
                                        break;
                                    }
                                }
                            }
                            f + cum_offset + *frames
                        }
                    }
                    GpTimeModeDb::Fixed => *frames,
                    GpTimeModeDb::Scale => (f as f32 * *scale) as i32 + *frames,
                    GpTimeModeDb::CustomMap => {
                        if map.is_empty() {
                            f + *frames
                        } else {
                            let idx = f.clamp(0, map.len() as i32 - 1) as usize;
                            map[idx]
                        }
                    }
                };
            }
        }
        f
    }

    pub fn time_offset_total(&self) -> i32 {
        self.mapped_frame(0)
    }

    fn apply_build_with_frac(
        stroke: &GpStroke,
        mode: GpBuildMode,
        frac: f32,
        fade: bool,
    ) -> Vec<GpStroke> {
        let frac = frac.clamp(0.0, 1.0);
        let mut out_vec = match mode {
            GpBuildMode::Sequential => vec![gp_build_stroke(stroke, frac)],
            GpBuildMode::Concurrent => {
                let n = stroke.points.len();
                if n == 0 {
                    return Vec::new();
                }
                let mut out = stroke.clone();
                if frac <= 0.0 {
                    out.points.clear();
                    return vec![out];
                }
                let keep = ((frac * (n - 1) as f32).ceil() as usize).min(n - 1);
                out.points.truncate(keep + 1);
                vec![out]
            }
            GpBuildMode::Additive => {
                let total = stroke_length_f32(stroke);
                if frac <= 0.0 {
                    let mut out = stroke.clone();
                    out.points.clear();
                    vec![out]
                } else if total <= 0.0 || frac >= 1.0 {
                    vec![stroke.clone()]
                } else {
                    let cut = total * (1.0 - frac) * 0.5;
                    vec![gp_arc_range_stroke(stroke, cut, total - cut)]
                }
            }
            GpBuildMode::Fade => {
                let mut out = stroke.clone();
                for p in &mut out.points {
                    p.color[3] *= frac;
                    p.pressure *= frac;
                    if p.radius > 0.0 {
                        p.radius *= frac;
                    }
                }
                vec![out]
            }
        };
        if fade && mode != GpBuildMode::Fade {
            for s in &mut out_vec {
                s.fill_opacity *= frac;
                for p in &mut s.points {
                    p.color[3] *= frac;
                    p.opacity *= frac;
                }
            }
        }
        out_vec
    }

    fn apply_one(
        &self,
        stroke: &GpStroke,
        modifier: &GpModifier,
        frame: i32,
        bone_names: &mut Vec<String>,
        vg_filter: Option<&str>,
    ) -> Vec<GpStroke> {
        match modifier {
            GpModifier::Simplify { tolerance, mode } => {
                vec![gp_simplify_stroke_mode(stroke, *mode, *tolerance)]
            }
            GpModifier::Thickness {
                factor,
                use_weight_factor,
            } => {
                if *use_weight_factor {
                    let mut out = stroke.clone();
                    let group_idx = vg_filter
                        .and_then(|g| bone_names.iter().position(|n| n == g));
                    for p in &mut out.points {
                        let w = if let Some(gi) = group_idx {
                            (0..4)
                                .find(|&slot| p.bone_indices[slot] as usize == gi)
                                .map_or(p.vertex_group_weight, |slot| p.bone_weights[slot])
                        } else if p.vertex_group_weight > 0.0 {
                            p.vertex_group_weight
                        } else {
                            p.bone_weights.iter().sum::<f32>()
                        }
                        .clamp(0.0, 1.0);
                        p.radius = (p.radius * w).max(0.0);
                        if p.radius <= 0.0 {
                            p.pressure = 0.0;
                        }
                    }
                    vec![out]
                } else {
                    vec![gp_thickness(stroke, *factor)]
                }
            }
            GpModifier::Dash {
                on,
                off,
                cyclic,
                segments,
                point_mode,
            } => {
                if *point_mode {
                    let segs: Vec<(f32, f32)> = if segments.is_empty() {
                        vec![(*on, *off)]
                    } else {
                        segments.clone()
                    };
                    gp_dash_point_segments(stroke, &segs)
                } else if !segments.is_empty() {
                    gp_dash_stroke_segments(stroke, segments, *cyclic)
                } else if *cyclic {
                    gp_dash_stroke_cyclic(stroke, *on, *off)
                } else {
                    gp_dash_stroke(stroke, *on, *off)
                }
            }
            GpModifier::Subdivide {
                spacing,
                levels,
                catmull,
            } => vec![gp_subdivide_stroke_v2(stroke, *spacing, *levels, *catmull)],
            GpModifier::Smooth {
                iterations,
                position,
                radius_channel,
                color_channel,
                keep_shape,
                smooth_ends,
                factor,
                smooth_opacity,
            } => {
                if *smooth_opacity || (*factor - 1.0).abs() > 1e-4 {
                    let mut out = stroke.clone();
                    let n = out.points.len();
                    let inf = factor.clamp(0.0, 1.0) as f64;
                    let iters = (*iterations as i64).max(0);
                    if n >= 2 && iters > 0 && inf > 0.0 {
                        let n_half = if *keep_shape {
                            (iters * iters) / 8 + iters
                        } else {
                            (iters * iters) / 4 + 2 * iters + 12
                        };
                        let mut w = if *keep_shape { 2.0_f64 } else { 1.0_f64 };
                        let mut w2 = if *keep_shape {
                            (1.0 / 3.0_f64.sqrt())
                                * ((2 * iters * iters) as f64 / ((n_half * 3) as f64)).exp()
                        } else {
                            0.0
                        };
                        let last_pt = n as i64 - 1;
                        let is_cyclic = stroke.cyclic;
                        let is_fixed = |idx: usize| -> bool {
                            !*smooth_ends && !is_cyclic && (idx == 0 || idx == n - 1)
                        };
                        let mut total_w = vec![0.0_f64; n];
                        let mut acc_co = vec![glam::DVec3::ZERO; n];
                        let mut acc_rad = vec![0.0_f64; n];
                        let mut acc_op = vec![0.0_f64; n];
                        let mut acc_col = vec![[0.0_f64; 4]; n];
                        let src = &stroke.points;

                        for step in 0..iters {
                            let offset = iters - step;
                            for i in 0..n {
                                if is_fixed(i) {
                                    continue;
                                }
                                let mut w_before = w - w2;
                                let mut w_after = w - w2;
                                let mut before = i as i64 - offset;
                                let mut after = i as i64 + offset;
                                if is_cyclic {
                                    let nn = n as i64;
                                    before = ((before % nn) + nn) % nn;
                                    after = after % nn;
                                } else {
                                    if !*smooth_ends && before < 0 {
                                        w_before *= (-before) as f64 / (i as f64);
                                    }
                                    before = before.max(0);
                                    if !*smooth_ends && after > last_pt {
                                        w_after *=
                                            (after - last_pt) as f64 / ((last_pt - i as i64) as f64);
                                    }
                                    after = after.min(last_pt);
                                }
                                let bi = before as usize;
                                let ai = after as usize;
                                total_w[i] += w_before + w_after;
                                if *position {
                                    let b = glam::DVec3::new(
                                        src[bi].co[0] as f64,
                                        src[bi].co[1] as f64,
                                        src[bi].co[2] as f64,
                                    );
                                    let a = glam::DVec3::new(
                                        src[ai].co[0] as f64,
                                        src[ai].co[1] as f64,
                                        src[ai].co[2] as f64,
                                    );
                                    let c = glam::DVec3::new(
                                        src[i].co[0] as f64,
                                        src[i].co[1] as f64,
                                        src[i].co[2] as f64,
                                    );
                                    acc_co[i] += (b - c) * w_before + (a - c) * w_after;
                                }
                                if *radius_channel {
                                    let c = src[i].radius as f64;
                                    acc_rad[i] += (src[bi].radius as f64 - c) * w_before
                                        + (src[ai].radius as f64 - c) * w_after;
                                }
                                if *smooth_opacity {
                                    let c = src[i].opacity as f64;
                                    acc_op[i] += (src[bi].opacity as f64 - c) * w_before
                                        + (src[ai].opacity as f64 - c) * w_after;
                                } else if *color_channel {
                                    for c in 0..4 {
                                        let cv = src[i].color[c] as f64;
                                        acc_col[i][c] += (src[bi].color[c] as f64 - cv) * w_before
                                            + (src[ai].color[c] as f64 - cv) * w_after;
                                    }
                                }
                            }
                            w *= (n_half + offset) as f64 / (n_half + 1 - offset) as f64;
                            w2 *= (n_half * 3 + offset) as f64 / (n_half * 3 + 1 - offset) as f64;
                        }
                        for i in 0..n {
                            if is_fixed(i) {
                                continue;
                            }
                            let tw = (total_w[i] + (w - w2)).max(1e-12);
                            if *position {
                                let p = glam::DVec3::new(
                                    src[i].co[0] as f64,
                                    src[i].co[1] as f64,
                                    src[i].co[2] as f64,
                                ) + acc_co[i] * (inf / tw);
                                out.points[i].co = [p.x as f32, p.y as f32, p.z as f32];
                            }
                            if *radius_channel {
                                out.points[i].radius =
                                    ((src[i].radius as f64 + acc_rad[i] * (inf / tw)) as f32)
                                        .max(0.0);
                            }
                            if *smooth_opacity {
                                out.points[i].opacity =
                                    ((src[i].opacity as f64 + acc_op[i] * (inf / tw)) as f32)
                                        .clamp(0.0, 1.0);
                            } else if *color_channel {
                                for c in 0..4 {
                                    out.points[i].color[c] = ((src[i].color[c] as f64
                                        + acc_col[i][c] * (inf / tw))
                                        as f32)
                                        .clamp(0.0, 1.0);
                                }
                            }
                        }
                    }
                    vec![out]
                } else {
                    vec![gp_smooth_stroke_v2(
                        stroke,
                        *iterations as usize,
                        *position,
                        *radius_channel,
                        *color_channel,
                        *keep_shape,
                        *smooth_ends,
                    )]
                }
            }
            GpModifier::Envelope {
                amplitude,
                deform,
                fills,
                segments,
                spread,
            } => {
                let mut out = if *deform && *spread > 0 {
                    gp_envelope_deform_blender(stroke, *spread)
                } else {
                    gp_envelope_stroke_v2(stroke, *amplitude, *deform, *segments)
                };
                if *fills && out.points.len() >= 3 {
                    out.cyclic = true;
                }
                vec![out]
            }
            GpModifier::Noise {
                scale,
                strength,
                seed,
                radius_strength,
                opacity_strength,
                step,
                uv_rotation_strength,
                blender_mode,
                seed_salt,
            } => {
                if *blender_mode {
                    vec![gp_noise_stroke_blender(
                        stroke,
                        *scale,
                        *strength,
                        *radius_strength,
                        *opacity_strength,
                        *uv_rotation_strength,
                        *seed,
                        *seed_salt,
                        frame,
                        *step,
                    )]
                } else {
                    vec![gp_noise_stroke_v3(
                        stroke,
                        *scale,
                        *strength,
                        *radius_strength,
                        *opacity_strength,
                        *uv_rotation_strength,
                        *seed,
                        frame,
                        *step,
                    )]
                }
            }
            GpModifier::LengthTrim {
                max_length,
                start_factor,
                end_factor,
            } => {
                if *start_factor != 0.0 || *end_factor != 0.0 {
                    let n = stroke.points.len();
                    if n < 2 {
                        vec![stroke.clone()]
                    } else {
                        let total = stroke_length_f32(stroke);
                        let mut out = stroke.clone();
                        if *start_factor > 0.0 {
                            let d0 = (glam::Vec3::from_array(out.points[0].co)
                                - glam::Vec3::from_array(out.points[1].co))
                            .normalize_or_zero();
                            let p0 = glam::Vec3::from_array(out.points[0].co)
                                + d0 * (*start_factor * total);
                            out.points[0].co = p0.to_array();
                        }
                        if *end_factor > 0.0 {
                            let d1 = (glam::Vec3::from_array(out.points[n - 1].co)
                                - glam::Vec3::from_array(out.points[n - 2].co))
                            .normalize_or_zero();
                            let p1 = glam::Vec3::from_array(out.points[n - 1].co)
                                + d1 * (*end_factor * total);
                            out.points[n - 1].co = p1.to_array();
                        }
                        vec![out]
                    }
                } else {
                    vec![gp_length_trim(stroke, *max_length)]
                }
            }
            GpModifier::Build {
                mode,
                start_frame,
                end_frame,
                fade,
                discrete_points,
            } => {
                let global_frac = if *end_frame > *start_frame {
                    ((frame - *start_frame) as f32 / (end_frame - start_frame) as f32)
                        .clamp(0.0, 1.0)
                } else if frame >= *start_frame {
                    1.0
                } else {
                    0.0
                };
                if *discrete_points && *mode == GpBuildMode::Sequential {
                    let n = stroke.points.len();
                    let keep = ((n as f32) * global_frac).floor() as usize;
                    let mut out = stroke.clone();
                    out.cyclic = false;
                    out.points.truncate(keep.min(n));
                    vec![out]
                } else {
                    let frac = if *mode == GpBuildMode::Sequential
                        && (stroke.delta_time > 0 || stroke.init_time != 0)
                    {
                        let s_start = (*start_frame + stroke.init_time) as f32;
                        let s_end = if stroke.delta_time > 0 {
                            (s_start + stroke.delta_time as f32).min(*end_frame as f32)
                        } else {
                            *end_frame as f32
                        };
                        if s_end > s_start {
                            ((frame as f32 - s_start) / (s_end - s_start)).clamp(0.0, 1.0)
                        } else if (frame as f32) >= s_start {
                            1.0
                        } else {
                            0.0
                        }
                    } else {
                        global_frac
                    };
                    Self::apply_build_with_frac(stroke, *mode, frac, *fade)
                }
            }
            GpModifier::Outline {
                thickness,
                keep_shape,
                view_dir,
                subdiv,
                unified_outline,
            } => {
                if *unified_outline {
                    gp_outline_blender_exact(stroke, *view_dir, *thickness, *keep_shape, *subdiv)
                } else {
                    gp_outline_stroke_v2(stroke, *view_dir, *thickness, *keep_shape, *subdiv)
                }
            }
            GpModifier::TimeOffset { .. }
            | GpModifier::Shrinkwrap { .. }
            | GpModifier::Armature { .. }
            | GpModifier::LineArt { .. }
            | GpModifier::GeometryNodes { .. } => {
                vec![stroke.clone()]
            }
            GpModifier::WeightAngle {
                power,
                group,
                invert,
                multiply,
                min_angle_deg,
            } => {
                if let Some(deg) = min_angle_deg {
                    let mut out = stroke.clone();
                    let n = out.points.len();
                    if n >= 2 {
                        let rad = deg.to_radians();
                        let vec_ref = glam::Vec2::new(-rad.cos(), rad.sin()).normalize_or_zero();
                        let mut values = vec![1.0f32; n];
                        for i in 1..n {
                            let p1 = out.points[i].co;
                            let p2 = out.points[i - 1].co;
                            let v = glam::Vec2::new(p2[0] - p1[0], p2[2] - p1[2]).normalize_or_zero();
                            let angle = if v.length_squared() < 1e-12 {
                                rad
                            } else {
                                vec_ref.dot(v).clamp(-1.0, 1.0).acos()
                            };
                            let mut w = (1.0 - angle.sin()).clamp(0.0, 1.0);
                            if *invert {
                                w = 1.0 - w;
                            }
                            values[i] = w;
                        }
                        values[0] = values[1];
                        let gi = match bone_names.iter().position(|n| n == group) {
                            Some(idx) => idx,
                            None => {
                                bone_names.push(group.clone());
                                bone_names.len() - 1
                            }
                        };
                        for (p, &val) in out.points.iter_mut().zip(values.iter()) {
                            let mut slot = (0..4).find(|&s| p.bone_indices[s] as usize == gi && p.bone_weights[s] > 0.0);
                            if slot.is_none() {
                                slot = (0..4).find(|&s| p.bone_weights[s] <= 0.0);
                            }
                            if let Some(s) = slot {
                                p.bone_indices[s] = gi as u16;
                                p.bone_weights[s] = if *multiply { p.bone_weights[s] * val } else { val };
                            }
                        }
                    }
                    vec![out]
                } else {
                    vec![gp_weight_angle_channel(
                        stroke,
                        bone_names,
                        group,
                        *power,
                        *invert,
                        *multiply,
                    )]
                }
            }
            GpModifier::WeightProximity {
                center,
                radius,
                group,
                invert,
                multiply,
                distance_start,
            } => {
                if let Some(d_start) = distance_start {
                    let mut out = stroke.clone();
                    let span = (*radius - *d_start).abs().max(1e-4);
                    let values: Vec<f32> = out
                        .points
                        .iter()
                        .map(|p| {
                            let d = glam::Vec3::from_array(p.co)
                                .distance(glam::Vec3::from_array(*center));
                            let w = if *radius >= *d_start {
                                if d >= *radius {
                                    1.0
                                } else if d <= *d_start {
                                    0.0
                                } else {
                                    (d - *d_start) / span
                                }
                            } else if d <= *radius {
                                1.0
                            } else if d >= *d_start {
                                0.0
                            } else {
                                (*d_start - d) / span
                            };
                            if *invert { 1.0 - w } else { w }
                        })
                        .collect();
                    let gi = match bone_names.iter().position(|n| n == group) {
                        Some(idx) => idx,
                        None => {
                            bone_names.push(group.clone());
                            bone_names.len() - 1
                        }
                    };
                    for (p, &val) in out.points.iter_mut().zip(values.iter()) {
                        let mut slot = (0..4).find(|&s| p.bone_indices[s] as usize == gi && p.bone_weights[s] > 0.0);
                        if slot.is_none() {
                            slot = (0..4).find(|&s| p.bone_weights[s] <= 0.0);
                        }
                        if let Some(s) = slot {
                            p.bone_indices[s] = gi as u16;
                            p.bone_weights[s] = if *multiply { p.bone_weights[s] * val } else { val };
                        }
                    }
                    vec![out]
                } else {
                    vec![gp_weight_proximity_channel(
                        stroke,
                        bone_names,
                        group,
                        *center,
                        *radius,
                        *invert,
                        *multiply,
                    )]
                }
            }
            GpModifier::Array {
                count,
                step,
                relative_offset,
                rotation_deg,
                scale,
                offset_material,
            } => gp_array_stroke_v2(
                stroke,
                *count,
                *step,
                *relative_offset,
                *rotation_deg,
                *scale,
                *offset_material,
            ),
            GpModifier::Mirror {
                axis,
                keep_original,
                axes,
            } => gp_mirror_stroke_v2(stroke, *axis, *keep_original, *axes),
            GpModifier::Multiply {
                factor,
                duplicates,
                distance,
                offset,
                fading,
                plane_normal,
                fade_opacity_radius_only,
            } => {
                if plane_normal.is_some() || *fade_opacity_radius_only {
                    let dups = (*duplicates).max(1);
                    let n = stroke.points.len();
                    let pnorm = plane_normal
                        .map(glam::Vec3::from_array)
                        .unwrap_or_else(|| stroke_plane_normal(stroke))
                        .normalize_or_zero();
                    let miters: Vec<glam::Vec3> = (0..n)
                        .map(|i| {
                            let prev = glam::Vec3::from_array(stroke.points[i.saturating_sub(1)].co);
                            let next = glam::Vec3::from_array(stroke.points[(i + 1).min(n - 1)].co);
                            let tan = (next - prev).normalize_or_zero();
                            pnorm.cross(tan) * *distance
                        })
                        .collect();
                    let mut out = Vec::with_capacity(dups);
                    for idx in 0..dups {
                        let fac = if dups == 1 {
                            0.5 + *offset
                        } else {
                            let u = idx as f32 / (dups - 1) as f32;
                            1.0 - u + *offset
                        };
                        let offset_fac = if dups == 1 {
                            0.5
                        } else {
                            1.0 - (idx as f32 / (dups - 1) as f32)
                        };
                        let fade_fac = (offset_fac - 0.5).abs();
                        let op_mul = 1.0 - fade_fac * fading.clamp(0.0, 1.0);
                        let rad_mul = if *fading > 0.0 { 1.0 - fade_fac * 0.5 } else { 1.0 };
                        let mut copy = stroke.clone();
                        for (p, &m) in copy.points.iter_mut().zip(miters.iter()) {
                            let c = glam::Vec3::from_array(p.co);
                            let l = c + m;
                            let r = c - m;
                            p.co = l.lerp(r, fac).to_array();
                            if *fade_opacity_radius_only {
                                p.opacity = (p.opacity * op_mul).clamp(0.0, 1.0);
                                if p.radius > 0.0 {
                                    p.radius = (p.radius * rad_mul).max(0.0);
                                }
                            } else {
                                p.color[3] = (p.color[3] * op_mul).clamp(0.0, 1.0);
                            }
                        }
                        out.push(copy);
                    }
                    out
                } else {
                    gp_multiply_stroke_v2(
                        stroke,
                        *factor,
                        *duplicates,
                        *distance,
                        *offset,
                        *fading,
                    )
                }
            }
            GpModifier::Offset { distance, location } => {
                if let Some(loc) = location {
                    let mut out = stroke.clone();
                    for p in &mut out.points {
                        p.co[0] += loc[0];
                        p.co[1] += loc[1];
                        p.co[2] += loc[2];
                        if let Some(h) = &mut p.handle_left {
                            h[0] += loc[0];
                            h[1] += loc[1];
                            h[2] += loc[2];
                        }
                        if let Some(h) = &mut p.handle_right {
                            h[0] += loc[0];
                            h[1] += loc[1];
                            h[2] += loc[2];
                        }
                    }
                    vec![out]
                } else {
                    vec![gp_offset_stroke(stroke, *distance)]
                }
            }
            GpModifier::Opacity {
                factor,
                additive_factor,
            } => {
                if *additive_factor {
                    let mut out = stroke.clone();
                    for p in &mut out.points {
                        p.opacity = (p.opacity + (*factor - 1.0)).clamp(0.0, 1.0);
                    }
                    vec![out]
                } else {
                    vec![gp_opacity(stroke, *factor)]
                }
            }
            GpModifier::Hook {
                center,
                falloff_radius,
                translation,
                force,
                smooth_falloff,
            } => {
                let t = [
                    translation[0] * *force,
                    translation[1] * *force,
                    translation[2] * *force,
                ];
                if *smooth_falloff {
                    vec![gp_hook_stroke_blender(stroke, *center, *falloff_radius, t)]
                } else {
                    vec![gp_hook_stroke(stroke, *center, *falloff_radius, t)]
                }
            }
            GpModifier::Lattice {
                bounds_min,
                bounds_max,
                dims,
                control_points,
                bspline,
            } => {
                let bmin =
                    geometry::core::math::Vec3::new(bounds_min[0], bounds_min[1], bounds_min[2]);
                let bmax =
                    geometry::core::math::Vec3::new(bounds_max[0], bounds_max[1], bounds_max[2]);
                match geometry::core::lattice::LatticeObject::new("gp_lattice", *dims, bmin, bmax)
                {
                    Ok(mut lat) => {
                        if *bspline {
                            lat = lat.with_interpolation(
                                geometry::core::lattice::LatticeInterpolation::BSpline,
                            );
                        }
                        if control_points.len() == lat.points.len() {
                            lat.points = control_points
                                .iter()
                                .map(|p| geometry::core::math::Vec3::new(p[0], p[1], p[2]))
                                .collect();
                        }
                        vec![gp_lattice_stroke(stroke, &lat)]
                    }
                    Err(_) => vec![stroke.clone()],
                }
            }
            GpModifier::Tint {
                tint,
                stops,
                apply_to_fill,
                preserve_alpha,
            } => {
                if *preserve_alpha && stops.is_empty() {
                    let mut out = stroke.clone();
                    let f = tint[3].clamp(0.0, 1.0);
                    for p in &mut out.points {
                        p.color[0] += (tint[0] - p.color[0]) * f;
                        p.color[1] += (tint[1] - p.color[1]) * f;
                        p.color[2] += (tint[2] - p.color[2]) * f;
                    }
                    if *apply_to_fill {
                        out.fill_color[0] += (tint[0] - out.fill_color[0]) * f;
                        out.fill_color[1] += (tint[1] - out.fill_color[1]) * f;
                        out.fill_color[2] += (tint[2] - out.fill_color[2]) * f;
                    }
                    vec![out]
                } else {
                    vec![gp_tint_v2(stroke, *tint, stops, *apply_to_fill)]
                }
            }
            GpModifier::Color {
                color,
                factor,
                hue_shift,
            } => vec![gp_color_v2(stroke, *color, *factor, *hue_shift)],
            GpModifier::Texture {
                scale,
                invert,
                uv_offset,
            } => {
                if let Some(off) = uv_offset {
                    let mut out = stroke.clone();
                    let _ = off;
                    for p in &mut out.points {
                        p.u_scale *= *scale;
                    }
                    vec![out]
                } else {
                    vec![gp_texture_checker(stroke, *scale, *invert)]
                }
            }
        }
    }
}

#[path = "noise_modifier.rs"]
mod noise_modifier;
use noise_modifier::gp_noise_stroke_blender;

fn gp_outline_blender_exact(
    stroke: &GpStroke,
    view_dir: [f32; 3],
    thickness: f32,
    keep_shape: bool,
    subdiv: u8,
) -> Vec<GpStroke> {
    let n = stroke.points.len();
    if n < 2 {
        return vec![stroke.clone()];
    }
    let view = glam::Vec3::from_array(view_dir).normalize_or(glam::Vec3::new(0.0, -1.0, 0.0));
    let pt = |i: usize| glam::Vec3::from_array(stroke.points[i].co);
    let cap_steps = 2usize << (subdiv.min(4) as usize);
    let r_off = |i: usize| {
        if keep_shape {
            (stroke.points[i].effective_radius() - thickness).max(0.0)
        } else {
            stroke.points[i].effective_radius()
        }
    };
    let seg_count = if stroke.cyclic { n } else { n - 1 };
    let mut tangents = Vec::with_capacity(seg_count);
    let mut left_ns = Vec::with_capacity(seg_count);
    for s in 0..seg_count {
        let a = pt(s);
        let b = pt((s + 1) % n);
        let t = (b - a).normalize_or(glam::Vec3::X);
        let mut ln = view.cross(t);
        if ln.length_squared() < 1e-10 {
            ln = glam::Vec3::Z.cross(t);
        }
        let ln = ln.normalize_or(glam::Vec3::Z);
        tangents.push(t);
        left_ns.push(ln);
    }
    let push_pt = |pts: &mut Vec<GpPoint>, template: &GpPoint, pos: glam::Vec3| {
        let mut p = *template;
        p.co = pos.to_array();
        p.radius = thickness;
        p.pressure = 1.0;
        pts.push(p);
    };
    let push_corner = |pts: &mut Vec<GpPoint>,
                       template: &GpPoint,
                       center: glam::Vec3,
                       n_from: glam::Vec3,
                       n_to: glam::Vec3,
                       r: f32,
                       is_outer: bool| {
        if r <= 1e-7 {
            push_pt(pts, template, center);
            return;
        }
        if is_outer {
            let angle = n_from.dot(n_to).clamp(-1.0, 1.0).acos();
            let steps = ((angle * cap_steps as f32 / std::f32::consts::PI).floor() as usize)
                .saturating_sub(1)
                .max(1);
            let mut axis = n_from.cross(n_to);
            if axis.length_squared() < 1e-10 {
                axis = view;
            } else {
                axis = axis.normalize();
            }
            for k in 0..=steps {
                let a = angle * (k as f32) / (steps as f32);
                let dir = glam::Quat::from_axis_angle(axis, a) * n_from;
                push_pt(pts, template, center + dir * r);
            }
        } else {
            let mid = (n_from + n_to).normalize_or_zero();
            if mid.length_squared() < 1e-8 {
                push_pt(pts, template, center + n_from * r);
            } else {
                let d = mid.dot(n_from).abs().max(0.25);
                push_pt(pts, template, center + mid * (r / d));
            }
        }
    };

    if stroke.cyclic && n >= 3 {
        let mut left_ring = Vec::new();
        let mut right_ring = Vec::new();
        for i in 0..n {
            let s_prev = (i + n - 1) % n;
            let s_next = i;
            let cross_v = tangents[s_prev].cross(tangents[s_next]).dot(view);
            let ri = r_off(i);
            push_corner(&mut left_ring, &stroke.points[i], pt(i), left_ns[s_prev], left_ns[s_next], ri, cross_v < 0.0);
            push_corner(&mut right_ring, &stroke.points[i], pt(i), -left_ns[s_prev], -left_ns[s_next], ri, cross_v > 0.0);
        }
        let mut out_l = stroke.clone();
        out_l.points = left_ring;
        out_l.cyclic = true;
        let mut out_r = stroke.clone();
        out_r.points = right_ring;
        out_r.cyclic = true;
        return vec![out_l, out_r];
    }

    let mut pts_out = Vec::new();
    let r0 = r_off(0);
    for k in 0..=cap_steps {
        let a = std::f32::consts::PI * (k as f32) / (cap_steps as f32);
        let dir = left_ns[0] * a.cos() - tangents[0] * a.sin();
        push_pt(&mut pts_out, &stroke.points[0], pt(0) + dir * r0);
    }
    for i in 1..(n - 1) {
        let cross_v = tangents[i - 1].cross(tangents[i]).dot(view);
        push_corner(
            &mut pts_out,
            &stroke.points[i],
            pt(i),
            -left_ns[i - 1],
            -left_ns[i],
            r_off(i),
            cross_v > 0.0,
        );
    }
    let rn = r_off(n - 1);
    for k in 0..=cap_steps {
        let a = std::f32::consts::PI * (k as f32) / (cap_steps as f32);
        let dir = -left_ns[n - 2] * a.cos() + tangents[n - 2] * a.sin();
        push_pt(&mut pts_out, &stroke.points[n - 1], pt(n - 1) + dir * rn);
    }
    for i in (1..(n - 1)).rev() {
        let cross_v = tangents[i - 1].cross(tangents[i]).dot(view);
        push_corner(
            &mut pts_out,
            &stroke.points[i],
            pt(i),
            left_ns[i],
            left_ns[i - 1],
            r_off(i),
            cross_v < 0.0,
        );
    }
    let mut out = stroke.clone();
    out.points = pts_out;
    out.cyclic = true;
    vec![out]
}

pub fn gp_evaluate_geometry_nodes(
    strokes: &[GpStroke],
    layer_name: &str,
    depth_order_3d: bool,
    graph: &geometry::nodes::GeometryNodeGraph,
    external_meshes: &BTreeMap<String, geometry::core::PolyMesh>,
    scene_time_s: f64,
) -> Result<Vec<GpStroke>, String> {
    use geometry::core::math::Vec3 as GVec3;
    use geometry::nodes::{GeoGpStroke, GeoGreasePencil};

    let geo_strokes: Vec<GeoGpStroke> = strokes
        .iter()
        .map(|s| GeoGpStroke {
            points: s
                .points
                .iter()
                .map(|p| GVec3::new(p.co[0] as f64, p.co[1] as f64, p.co[2] as f64))
                .collect(),
            pressures: s.points.iter().map(|p| p.effective_radius()).collect(),
            colors: s.points.iter().map(|p| p.color).collect(),
            softness: vec![s.softness; s.points.len()],
            opacity: s.points.first().map(|p| p.opacity).unwrap_or(1.0),
            fill_color: s.fill_color,
            fill_opacity: s.fill_opacity,
            cyclic: s.cyclic,
            material_index: s.material_index,
            fill_id: s.fill_id,
            draw_time: 0.0,
            draw_times: vec![0.0; s.points.len()],
            visible: !s.hide_stroke,
            layer: layer_name.to_string(),
        })
        .collect();
    let input_gp = GeoGreasePencil {
        strokes: geo_strokes,
        depth_order_3d,
    };
    let mut ext_gp = BTreeMap::new();
    ext_gp.insert("Geometry".to_string(), input_gp.clone());
    ext_gp.insert(layer_name.to_string(), input_gp.clone());
    ext_gp.insert("gp".to_string(), input_gp);

    let result = graph.evaluate_gp_with_inputs(external_meshes, &ext_gp, scene_time_s)?;
    let mut out = Vec::with_capacity(result.strokes.len());
    for (si, gs) in result.strokes.into_iter().enumerate() {
        let tmpl = strokes.get(si).cloned().unwrap_or_default();
        let mut points = Vec::with_capacity(gs.points.len());
        for (pi, p) in gs.points.iter().enumerate() {
            let mut gp = tmpl.points.get(pi).copied().unwrap_or_default();
            gp.co = [p.x as f32, p.y as f32, p.z as f32];
            if let Some(&r) = gs.pressures.get(pi) {
                gp.radius = r.max(0.0);
                gp.pressure = 1.0;
            }
            if let Some(&c) = gs.colors.get(pi) {
                gp.color = c;
            }
            gp.opacity = gs.opacity;
            points.push(gp);
        }
        let mut st = tmpl;
        st.points = points;
        st.cyclic = gs.cyclic;
        st.material_index = gs.material_index;
        st.fill_color = gs.fill_color;
        st.fill_opacity = gs.fill_opacity;
        st.fill_id = gs.fill_id;
        st.hide_stroke = !gs.visible;
        st.softness = gs.softness.first().copied().unwrap_or(st.softness);
        out.push(st);
    }
    Ok(out)
}

impl GpModifierStack {
    pub fn apply(
        &self,
        stroke: &GpStroke,
        frame: i32,
        layer_name: &str,
        bone_names: &mut Vec<String>,
    ) -> Vec<GpStroke> {
        self.apply_with_layer_pass(stroke, frame, layer_name, 0, bone_names)
    }

    pub fn apply_with_layer_pass(
        &self,
        stroke: &GpStroke,
        frame: i32,
        layer_name: &str,
        layer_pass: i32,
        bone_names: &mut Vec<String>,
    ) -> Vec<GpStroke> {
        let mut current = vec![stroke.clone()];
        for entry in &self.modifiers {
            if matches!(
                entry.modifier,
                GpModifier::TimeOffset { .. }
                    | GpModifier::Shrinkwrap { .. }
                    | GpModifier::Armature { .. }
                    | GpModifier::LineArt { .. }
                    | GpModifier::GeometryNodes { .. }
            ) {
                continue;
            }
            let mut next: Vec<GpStroke> = Vec::new();
            for s in &current {
                if !entry
                    .influence
                    .passes_with_pass(s, layer_name, layer_pass, bone_names)
                {
                    next.push(s.clone());
                    continue;
                }
                for piece in self.apply_one(
                    s,
                    &entry.modifier,
                    frame,
                    bone_names,
                    entry.influence.vertex_group.as_deref(),
                ) {
                    next.push(gp_blend_stroke_with_influence(s, &piece, &entry.influence));
                }
            }
            current = next;
            if current.is_empty() {
                break;
            }
        }
        current
    }

    #[expect(clippy::too_many_arguments, reason = "explicit kernel/pipeline parameters match existing public/internal call contract without wrapper allocation")]
    pub fn apply_with_poses(
        &self,
        stroke: &GpStroke,
        frame: i32,
        layer_name: &str,
        bone_names: &mut Vec<String>,
        skin_mats: &BTreeMap<String, rigging::core::Transform>,
        bone_order: &[String],
    ) -> Vec<GpStroke> {
        let mut current = vec![stroke.clone()];
        for entry in &self.modifiers {
            if matches!(
                entry.modifier,
                GpModifier::TimeOffset { .. }
                    | GpModifier::Shrinkwrap { .. }
                    | GpModifier::LineArt { .. }
            ) {
                continue;
            }
            let mut next: Vec<GpStroke> = Vec::new();
            for s in &current {
                if !entry.influence.passes(s, layer_name, bone_names) {
                    next.push(s.clone());
                    continue;
                }
                let pieces = match &entry.modifier {
                    GpModifier::Armature {
                        invert_vertex_group,
                        use_bone_envelopes,
                        preserve_volume,
                    } => vec![gp_armature_stroke_multibone_opts(
                        s,
                        bone_names,
                        skin_mats,
                        bone_order,
                        *invert_vertex_group,
                        *use_bone_envelopes,
                        *preserve_volume,
                    )],
                    other => self.apply_one(
                        s,
                        other,
                        frame,
                        bone_names,
                        entry.influence.vertex_group.as_deref(),
                    ),
                };
                for piece in pieces {
                    next.push(gp_blend_stroke_with_influence(s, &piece, &entry.influence));
                }
            }
            current = next;
            if current.is_empty() {
                break;
            }
        }
        current
    }

    pub fn apply_frame(
        &self,
        strokes: &[GpStroke],
        frame: i32,
        layer_name: &str,
        bone_names: &mut Vec<String>,
    ) -> Vec<GpStroke> {
        let mut current = strokes.to_vec();
        for entry in &self.modifiers {
            if matches!(
                entry.modifier,
                GpModifier::TimeOffset { .. }
                    | GpModifier::Shrinkwrap { .. }
                    | GpModifier::Armature { .. }
                    | GpModifier::LineArt { .. }
                    | GpModifier::GeometryNodes { .. }
            ) {
                continue;
            }
            if let GpModifier::Build {
                mode: GpBuildMode::Sequential,
                start_frame,
                end_frame,
                fade,
                discrete_points: _,
            } = &entry.modifier
            {
                let global_frac = if *end_frame > *start_frame {
                    ((frame - *start_frame) as f32 / (end_frame - start_frame) as f32)
                        .clamp(0.0, 1.0)
                } else if frame >= *start_frame {
                    1.0
                } else {
                    0.0
                };
                let passing_indices: Vec<usize> = current
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| entry.influence.passes(s, layer_name, bone_names))
                    .map(|(i, _)| i)
                    .collect();
                let weights: Vec<f32> = passing_indices
                    .iter()
                    .map(|&i| stroke_length_f32(&current[i]).max(1e-3))
                    .collect();
                let total_w: f32 = weights.iter().sum::<f32>().max(1e-6);
                let mut windows: std::collections::HashMap<usize, (f32, f32)> =
                    std::collections::HashMap::new();
                let mut acc = 0.0f32;
                for (&idx, &w) in passing_indices.iter().zip(weights.iter()) {
                    let u0 = acc / total_w;
                    acc += w;
                    let u1 = acc / total_w;
                    windows.insert(idx, (u0, u1));
                }
                let mut next = Vec::new();
                for (i, s) in current.iter().enumerate() {
                    let Some(&(u0, u1)) = windows.get(&i) else {
                        next.push(s.clone());
                        continue;
                    };
                    let span = (u1 - u0).max(1e-6);
                    let local_frac = ((global_frac - u0) / span).clamp(0.0, 1.0);
                    for piece in
                        Self::apply_build_with_frac(s, GpBuildMode::Sequential, local_frac, *fade)
                    {
                        next.push(gp_blend_stroke_with_influence(s, &piece, &entry.influence));
                    }
                }
                current = next;
            } else {
                let mut next = Vec::new();
                for s in &current {
                    if !entry.influence.passes(s, layer_name, bone_names) {
                        next.push(s.clone());
                        continue;
                    }
                    for piece in self.apply_one(
                        s,
                        &entry.modifier,
                        frame,
                        bone_names,
                        entry.influence.vertex_group.as_deref(),
                    ) {
                        next.push(gp_blend_stroke_with_influence(s, &piece, &entry.influence));
                    }
                }
                current = next;
            }
            if current.is_empty() {
                break;
            }
        }
        current
    }
}

