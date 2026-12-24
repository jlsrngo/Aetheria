use super::*;

pub(super) fn eval_op(
    op: &CompiledOp,
    sample: &SurfaceSample,
    regs: &[ParamValue],
    tap: Option<&dyn Fn(usize, &SurfaceSample) -> f32>,
) -> ParamValue {
    match op {
        CompiledOp::Const(v) => *v,
        CompiledOp::Attr { attr, tag } => match attr {
            AttrKind::Position => ParamValue::Vec3(sample.position_obj),
            AttrKind::Normal => ParamValue::Vec3(sample.normal),
            AttrKind::Uv => ParamValue::Vec3([sample.uv[0], sample.uv[1], 0.0]),
            AttrKind::AxisHeight => ParamValue::Scalar(sample.axis_height),
            AttrKind::BoundaryDist => ParamValue::Scalar(sample.boundary_dist),
            AttrKind::Curvature => ParamValue::Scalar(sample.curvature),
            AttrKind::Ao => ParamValue::Scalar(sample.ao),
            AttrKind::EdgeWear => ParamValue::Scalar(sample.edge_wear),
            AttrKind::TagMask => {
                let hit = tag
                    .as_ref()
                    .map(|t| sample.tags.contains(t))
                    .unwrap_or(false);
                ParamValue::Scalar(if hit { 1.0 } else { 0.0 })
            }
            AttrKind::BentNormal => ParamValue::Vec3(sample.bent_normal),
            AttrKind::Thickness => ParamValue::Scalar(sample.thickness),
            AttrKind::WorldNormal => ParamValue::Vec3(sample.normal),
            AttrKind::MatId => ParamValue::Scalar(sample.mat_id as f32),
        },
        CompiledOp::Noise {
            kind,
            scale,
            octaves,
            seed,
            space,
            coord,
        } => {
            let eval_kind = |px: f32, py: f32, pz: f32| match kind {
                NoiseKind::Value => fbm_3d(0, px, py, pz, *octaves, *seed),
                NoiseKind::Perlin => fbm_3d(1, px, py, pz, *octaves, *seed),
                NoiseKind::Ridged => fbm_3d(2, px, py, pz, *octaves, *seed),
                NoiseKind::Multifractal => fbm_3d(3, px, py, pz, *octaves, *seed),
                NoiseKind::HeteroTerrain => fbm_3d(4, px, py, pz, *octaves, *seed),
                NoiseKind::Worley => worley_3d(px, py, pz, 1.0, *seed).0.clamp(0.0, 1.0),
                NoiseKind::Wave => wave_3d(px, py, pz, 2.5, *octaves, *seed),
                NoiseKind::Gabor => gabor_2d(px, py, 0.45, 1.2, *seed),
                NoiseKind::Brick => brick_2d(px, py, 0.08, *seed),
            };
            let val = if *space == CoordSpace::Triplanar && coord.is_none() {
                let p = sample.position_obj;
                triplanar_sample_scalar(
                    [p[0] * *scale, p[1] * *scale, p[2] * *scale],
                    sample.normal,
                    4.0,
                    eval_kind,
                )
            } else {
                let c = resolve_coord(coord, *space, sample, regs);
                eval_kind(c[0] * *scale, c[1] * *scale, c[2] * *scale)
            };
            ParamValue::Scalar(val)
        }
        CompiledOp::Warp {
            coord,
            offset,
            strength,
            space,
        } => {
            let c = resolve_coord(coord, *space, sample, regs);
            let o = offset.eval(regs).as_vec3();
            ParamValue::Vec3([
                c[0] + (o[0] - 0.5) * *strength,
                c[1] + (o[1] - 0.5) * *strength,
                c[2] + (o[2] - 0.5) * *strength,
            ])
        }
        CompiledOp::Gradient { input, stops, interp } => {
            let t = input.eval(regs).as_scalar().clamp(0.0, 1.0);
            if t <= stops[0].0 {
                return ParamValue::Vec3(stops[0].1);
            }
            for (wi, w) in stops.windows(2).enumerate() {
                let (p0, c0) = w[0];
                let (p1, c1) = w[1];
                if t <= p1 {
                    let f = ((t - p0) / (p1 - p0).max(1e-6)).clamp(0.0, 1.0);
                    let col = match interp {
                        crate::core::graph::ir::RampInterp::Linear => [
                            c0[0] + (c1[0] - c0[0]) * f,
                            c0[1] + (c1[1] - c0[1]) * f,
                            c0[2] + (c1[2] - c0[2]) * f,
                        ],
                        crate::core::graph::ir::RampInterp::Constant => c0,
                        crate::core::graph::ir::RampInterp::Ease => {
                            let e = f * f * (3.0 - 2.0 * f);
                            [
                                c0[0] + (c1[0] - c0[0]) * e,
                                c0[1] + (c1[1] - c0[1]) * e,
                                c0[2] + (c1[2] - c0[2]) * e,
                            ]
                        }
                        crate::core::graph::ir::RampInterp::Cardinal => {
                            let n = stops.len();
                            let pm = stops[wi.saturating_sub(1)];
                            let p2 = stops[(wi + 2).min(n - 1)];
                            let cardinal = |cm: [f32; 3], c0v: [f32; 3], c1v: [f32; 3], cp: [f32; 3]| {
                                let f2 = f * f;
                                let f3 = f2 * f;
                                [
                                    0.0,
                                    1.0,
                                    2.0,
                                ]
                                .iter()
                                .zip([0, 1, 2])
                                .map(|(_, k)| {
                                    0.5 * ((2.0 * c0v[k])
                                        + (-cm[k] + c1v[k]) * f
                                        + (2.0 * cm[k] - 5.0 * c0v[k] + 4.0 * c1v[k] - cp[k]) * f2
                                        + (-cm[k] + 3.0 * c0v[k] - 3.0 * c1v[k] + cp[k]) * f3)
                                })
                                .collect::<Vec<_>>()
                                .try_into()
                                .unwrap()
                            };
                            cardinal(pm.1, c0, c1, p2.1)
                        }
                        crate::core::graph::ir::RampInterp::BSpline => {
                            let n = stops.len();
                            let pm = stops[wi.saturating_sub(1)].1;
                            let p2 = stops[(wi + 2).min(n - 1)].1;
                            let f2 = f * f;
                            let f3 = f2 * f;
                            let w0 = (1.0 - f).powi(3) / 6.0;
                            let w1 = (3.0 * f3 - 6.0 * f2 + 4.0) / 6.0;
                            let w2 = (-3.0 * f3 + 3.0 * f2 + 3.0 * f + 1.0) / 6.0;
                            let w3 = f3 / 6.0;
                            [
                                pm[0] * w0 + c0[0] * w1 + c1[0] * w2 + p2[0] * w3,
                                pm[1] * w0 + c0[1] * w1 + c1[1] * w2 + p2[1] * w3,
                                pm[2] * w0 + c0[2] * w1 + c1[2] * w2 + p2[2] * w3,
                            ]
                        }
                    };
                    return ParamValue::Vec3(col);
                }
            }
            ParamValue::Vec3(stops[stops.len() - 1].1)
        }
        CompiledOp::Stretch {
            coord,
            axis,
            factor,
            space,
        } => {
            let c = resolve_coord(coord, *space, sample, regs);
            let a = normalize3(*axis);
            let proj = dot3(c, a);
            let delta = proj * (*factor - 1.0);
            ParamValue::Vec3([
                c[0] + a[0] * delta,
                c[1] + a[1] * delta,
                c[2] + a[2] * delta,
            ])
        }
        CompiledOp::Stripes {
            coord,
            axis,
            freq,
            duty,
            softness,
            space,
        } => {
            let c = resolve_coord(coord, *space, sample, regs);
            let a = normalize3(*axis);
            let phase = (dot3(c, a) * *freq).rem_euclid(1.0);
            let s = (*softness).clamp(0.002, 0.45);
            let d = (*duty).clamp(0.02, 0.98);
            let on = smoothstep(0.0, s, phase) * (1.0 - smoothstep((d - s).max(0.0), d, phase));
            ParamValue::Scalar(on.clamp(0.0, 1.0))
        }
        CompiledOp::Weave {
            coord,
            freq_u,
            freq_v,
            ratio,
            depth,
            space,
        } => {
            let c = resolve_coord(coord, *space, sample, regs);
            let p_u = c[0] + c[1] * std::f32::consts::FRAC_1_SQRT_2;
            let p_v = c[2] + c[1] * std::f32::consts::FRAC_1_SQRT_2 - c[0] * 0.25;
            let s_u = (p_u * *freq_u * TAU).sin();
            let s_v = (p_v * *freq_v * TAU).sin();
            let r = (*ratio).clamp(0.0, 1.0);
            let w = (s_u * r + s_v * (1.0 - r)) * 0.5 * (*depth) + 0.5;
            ParamValue::Scalar(w.clamp(0.0, 1.0))
        }
        CompiledOp::Cells {
            coord,
            scale,
            jitter,
            seed,
            mode,
            smoothness,
            space,
        } => {
            let c = resolve_coord(coord, *space, sample, regs);
            let (x, y, z) = (c[0] * *scale, c[1] * *scale, c[2] * *scale);
            let v = match mode {
                CellMode::F1 | CellMode::F2MinusF1 | CellMode::CellId => {
                    let (f1, f2_f1, cid) = worley_3d(x, y, z, *jitter, *seed);
                    match mode {
                        CellMode::F1 => (1.0 - f1).clamp(0.0, 1.0),
                        CellMode::F2MinusF1 => 1.0 - (f2_f1 * 4.0).clamp(0.0, 1.0),
                        _ => cid,
                    }
                }
                CellMode::SmoothF1 => crate::core::synthesis::noise3d::voronoi_smooth_f1_3d(
                    x,
                    y,
                    z,
                    *jitter,
                    (*smoothness * 0.5).clamp(0.0, 0.5),
                    *seed,
                ),
                CellMode::DistanceToEdge => crate::core::synthesis::noise3d::voronoi_distance_to_edge_3d(
                    x, y, z, *jitter, *seed,
                ),
                CellMode::NSphereRadius => crate::core::synthesis::noise3d::voronoi_n_sphere_radius_3d(
                    x, y, z, *jitter, *seed,
                ),
            };
            ParamValue::Scalar(v)
        }
        CompiledOp::Sdf {
            shape,
            frame,
            feather,
            fill,
            background,
        } => {
            let (x, y, side_mask) = match frame {
                SdfFrame::Uv { origin, scale } => (
                    (sample.uv[0] - origin[0]) / scale[0].max(1e-4),
                    (sample.uv[1] - origin[1]) / scale[1].max(1e-4),
                    1.0f32,
                ),
                SdfFrame::Anchored {
                    point,
                    up,
                    normal,
                    scale,
                    ..
                } => {
                    let up_n = normalize3(*up);
                    let fwd = normalize3(normal.unwrap_or([0.0, -1.0, 0.0]));
                    let right = normalize3(cross3(fwd, up_n));
                    let ortho_up = normalize3(cross3(right, fwd));
                    let rel = [
                        sample.position_obj[0] - point[0],
                        sample.position_obj[1] - point[1],
                        sample.position_obj[2] - point[2],
                    ];
                    let max_s = scale[0].max(scale[1]).max(1e-4);
                    let depth = dot3(rel, fwd) / max_s;
                    let sm = smoothstep(-1.15, -0.55, depth);
                    (
                        dot3(rel, right) / scale[0].max(1e-4),
                        -dot3(rel, ortho_up) / scale[1].max(1e-4),
                        sm,
                    )
                }
            };
            let dist = eval_sdf_distance(shape, x, y);
            let f = (*feather).max(1e-4);
            let mask = (1.0 - smoothstep(-f * 0.5, f * 0.5, dist)) * side_mask;
            let fg = fill.eval(regs).as_vec3();
            let bg = background
                .as_ref()
                .map(|b| b.eval(regs).as_vec3())
                .unwrap_or([0.0, 0.0, 0.0]);
            if background.is_some() {
                ParamValue::Vec3([
                    bg[0] + (fg[0] - bg[0]) * mask,
                    bg[1] + (fg[1] - bg[1]) * mask,
                    bg[2] + (fg[2] - bg[2]) * mask,
                ])
            } else {
                ParamValue::Scalar(mask * fill.eval(regs).as_scalar())
            }
        }
        CompiledOp::Repeat {
            coord,
            mode,
            period,
            count,
            space,
        } => {
            let p = (*period).max(1e-5);
            match mode {
                RepeatMode::AlongBoundary => {
                    let r = sample.position_obj[0]
                        .hypot(sample.position_obj[1])
                        .max(0.01);
                    let arc = (sample.position_obj[1].atan2(sample.position_obj[0]) + PI) * r;
                    let u = (arc / p).rem_euclid(1.0);
                    let v = (sample.boundary_dist / p).clamp(0.0, 1.0);
                    ParamValue::Vec3([u, v, 0.0])
                }
                RepeatMode::Radial => {
                    let c = resolve_coord(coord, *space, sample, regs);
                    let n = count.unwrap_or(6).max(1) as f32;
                    let ang = (c[1].atan2(c[0]) + PI) / TAU;
                    let u = (ang * n).rem_euclid(1.0);
                    let rad = (c[0].hypot(c[1]) / p).rem_euclid(1.0);
                    ParamValue::Vec3([u, rad, c[2]])
                }
                RepeatMode::Mirror => {
                    let c = resolve_coord(coord, *space, sample, regs);
                    let fold = |x: f32| {
                        let m = (x / p).rem_euclid(2.0);
                        if m > 1.0 {
                            2.0 - m
                        } else {
                            m
                        }
                    };
                    ParamValue::Vec3([fold(c[0]), fold(c[1]), fold(c[2])])
                }
                RepeatMode::Linear => {
                    let c = resolve_coord(coord, *space, sample, regs);
                    ParamValue::Vec3([
                        (c[0] / p).rem_euclid(1.0),
                        (c[1] / p).rem_euclid(1.0),
                        (c[2] / p).rem_euclid(1.0),
                    ])
                }
            }
        }
        CompiledOp::Add { a, b } => {
            let va = a.eval(regs);
            let vb = b.eval(regs);
            match (va, vb) {
                (ParamValue::Scalar(x), ParamValue::Scalar(y)) => ParamValue::Scalar(x + y),
                _ => {
                    let ca = va.as_vec3();
                    let cb = vb.as_vec3();
                    ParamValue::Vec3([ca[0] + cb[0], ca[1] + cb[1], ca[2] + cb[2]])
                }
            }
        }
        CompiledOp::Mul { a, b } => {
            let va = a.eval(regs);
            let vb = b.eval(regs);
            match (va, vb) {
                (ParamValue::Scalar(x), ParamValue::Scalar(y)) => ParamValue::Scalar(x * y),
                _ => {
                    let ca = va.as_vec3();
                    let cb = vb.as_vec3();
                    ParamValue::Vec3([ca[0] * cb[0], ca[1] * cb[1], ca[2] * cb[2]])
                }
            }
        }
        CompiledOp::Mix { a, b, t } => {
            let va = a.eval(regs);
            let vb = b.eval(regs);
            let ft = t.eval(regs).as_scalar().clamp(0.0, 1.0);
            match (va, vb) {
                (ParamValue::Scalar(x), ParamValue::Scalar(y)) => {
                    ParamValue::Scalar(x + (y - x) * ft)
                }
                _ => {
                    let ca = va.as_vec3();
                    let cb = vb.as_vec3();
                    ParamValue::Vec3([
                        ca[0] + (cb[0] - ca[0]) * ft,
                        ca[1] + (cb[1] - ca[1]) * ft,
                        ca[2] + (cb[2] - ca[2]) * ft,
                    ])
                }
            }
        }
        CompiledOp::Remap {
            input,
            in_min,
            in_max,
            out_min,
            out_max,
        } => {
            let v = input.eval(regs).as_scalar();
            let t = ((v - *in_min) / (*in_max - *in_min)).clamp(0.0, 1.0);
            ParamValue::Scalar(*out_min + (*out_max - *out_min) * t)
        }
        CompiledOp::Clamp { input, min, max } => match input.eval(regs) {
            ParamValue::Scalar(v) => ParamValue::Scalar(v.clamp(*min, *max)),
            ParamValue::Vec3(c) => ParamValue::Vec3([
                c[0].clamp(*min, *max),
                c[1].clamp(*min, *max),
                c[2].clamp(*min, *max),
            ]),
        },
        CompiledOp::Smoothstep {
            input,
            edge0,
            edge1,
        } => ParamValue::Scalar(smoothstep(*edge0, *edge1, input.eval(regs).as_scalar())),
        CompiledOp::Pow { input, exp } => {
            let v = input.eval(regs).as_scalar().max(0.0);
            ParamValue::Scalar(v.powf(*exp))
        }
        CompiledOp::Invert { input } => match input.eval(regs) {
            ParamValue::Scalar(v) => ParamValue::Scalar(1.0 - v),
            ParamValue::Vec3(c) => ParamValue::Vec3([1.0 - c[0], 1.0 - c[1], 1.0 - c[2]]),
        },
        CompiledOp::Threshold {
            input,
            cutoff,
            softness,
        } => {
            let v = input.eval(regs).as_scalar();
            if *softness <= 1e-6 {
                ParamValue::Scalar(if v >= *cutoff { 1.0 } else { 0.0 })
            } else {
                ParamValue::Scalar(smoothstep(
                    *cutoff - *softness * 0.5,
                    *cutoff + *softness * 0.5,
                    v,
                ))
            }
        }
        CompiledOp::Over { bottom, top, alpha } => {
            let b = bottom.eval(regs).as_vec3();
            let tp = top.eval(regs).as_vec3();
            let al = alpha.eval(regs).as_scalar().clamp(0.0, 1.0);
            ParamValue::Vec3([
                b[0] + (tp[0] - b[0]) * al,
                b[1] + (tp[1] - b[1]) * al,
                b[2] + (tp[2] - b[2]) * al,
            ])
        }
        CompiledOp::Multiply { a, b, factor } => {
            let ca = a.eval(regs).as_vec3();
            let cb = b.eval(regs).as_vec3();
            let f = (*factor).clamp(0.0, 1.0);
            ParamValue::Vec3([
                ca[0] * (1.0 - f) + (ca[0] * cb[0]) * f,
                ca[1] * (1.0 - f) + (ca[1] * cb[1]) * f,
                ca[2] * (1.0 - f) + (ca[2] * cb[2]) * f,
            ])
        }
        CompiledOp::Screen { a, b, factor } => {
            let ca = a.eval(regs).as_vec3();
            let cb = b.eval(regs).as_vec3();
            let f = (*factor).clamp(0.0, 1.0);
            let s0 = 1.0 - (1.0 - ca[0]) * (1.0 - cb[0]);
            let s1 = 1.0 - (1.0 - ca[1]) * (1.0 - cb[1]);
            let s2 = 1.0 - (1.0 - ca[2]) * (1.0 - cb[2]);
            ParamValue::Vec3([
                ca[0] + (s0 - ca[0]) * f,
                ca[1] + (s1 - ca[1]) * f,
                ca[2] + (s2 - ca[2]) * f,
            ])
        }
        CompiledOp::Overlay { a, b, factor } => {
            let ca = a.eval(regs).as_vec3();
            let cb = b.eval(regs).as_vec3();
            let f = (*factor).clamp(0.0, 1.0);
            let ov = |x: f32, y: f32| {
                if x < 0.5 {
                    2.0 * x * y
                } else {
                    1.0 - 2.0 * (1.0 - x) * (1.0 - y)
                }
            };
            ParamValue::Vec3([
                ca[0] + (ov(ca[0], cb[0]) - ca[0]) * f,
                ca[1] + (ov(ca[1], cb[1]) - ca[1]) * f,
                ca[2] + (ov(ca[2], cb[2]) - ca[2]) * f,
            ])
        }
        CompiledOp::HeightBlend {
            a,
            b,
            height_a,
            height_b,
            contrast,
        } => {
            let ca = a.eval(regs).as_vec3();
            let cb = b.eval(regs).as_vec3();
            let ha = height_a.eval(regs).as_scalar();
            let hb = height_b.eval(regs).as_scalar();
            let t = smoothstep(-contrast.max(1e-4), contrast.max(1e-4), hb - ha);
            ParamValue::Vec3([
                ca[0] + (cb[0] - ca[0]) * t,
                ca[1] + (cb[1] - ca[1]) * t,
                ca[2] + (cb[2] - ca[2]) * t,
            ])
        }
        CompiledOp::Blend { mode, a, b, factor } => {
            let ca = a.eval(regs).as_vec3();
            let cb = b.eval(regs).as_vec3();
            let blended = crate::blend::blend3(*mode, ca, cb);
            ParamValue::Vec3(crate::blend::mix3(ca, blended, factor.clamp(0.0, 1.0)))
        }
        CompiledOp::Levels {
            input,
            in_low,
            in_high,
            gamma,
            out_low,
            out_high,
        } => {
            let v = input.eval(regs).as_scalar();
            let denom = (*in_high - *in_low).max(1e-5);
            let t = ((v - *in_low) / denom).clamp(0.0, 1.0).powf(gamma.max(0.05));
            ParamValue::Scalar((*out_low + (*out_high - *out_low) * t).clamp(0.0, 1.0))
        }
        CompiledOp::WearMask {
            kind,
            level,
            softness,
            noise_amount,
            noise_scale,
            seed,
            invert,
        } => {
            let params = crate::generators::WearParams {
                level: *level,
                softness: *softness,
                noise_amount: *noise_amount,
                noise_scale: *noise_scale,
                seed: *seed,
                invert: *invert,
                ..Default::default()
            };
            let curv_01 = (sample.curvature * 0.5 + 0.5).clamp(0.0, 1.0);
            let inputs = crate::generators::WearInputs {
                curvature: curv_01,
                blurred_curvature: curv_01,
                ao: sample.ao,
                thickness: sample.thickness,
                position: sample.position_obj,
                world_normal: sample.normal,
                uv: sample.uv,
                uv_border_dist: sample.boundary_dist,
                drip_field: 0.0,
            };
            ParamValue::Scalar(crate::generators::evaluate_generator(*kind, &params, &inputs))
        }
        CompiledOp::Math { op, a, b, c, clamp } => {
            let av = a.eval(regs).as_scalar();
            let bv = b.as_ref().map(|i| i.eval(regs).as_scalar()).unwrap_or(0.0);
            let cv = c.as_ref().map(|i| i.eval(regs).as_scalar()).unwrap_or(0.0);
            let mut out = crate::core::graph::shader_math::eval_math(*op, av, bv, cv);
            if *clamp {
                out = out.clamp(0.0, 1.0);
            }
            ParamValue::Scalar(out)
        }
        CompiledOp::VectorMath { op, a, b, c, scale } => {
            let av = a.eval(regs).as_vec3();
            let bv = b.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or([0.0; 3]);
            let cv = c.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or([0.0; 3]);
            crate::core::graph::shader_math::eval_vector_math(*op, av, bv, cv, *scale)
        }
        CompiledOp::VectorRotate { vector, rotation, angle, mode } => {
            let v = vector.eval(regs).as_vec3();
            let r = rotation.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or([0.0; 3]);
            let ang = angle.as_ref().map(|i| i.eval(regs).as_scalar()).unwrap_or(0.0);
            ParamValue::Vec3(crate::core::graph::shader_math::eval_vector_rotate(v, r, ang, *mode))
        }
        CompiledOp::SeparateXyz { input, component } => {
            ParamValue::Scalar(input.eval(regs).as_vec3()[(*component).min(2) as usize])
        }
        CompiledOp::CombineXyz { x, y, z } => ParamValue::Vec3([
            x.eval(regs).as_scalar(),
            y.eval(regs).as_scalar(),
            z.eval(regs).as_scalar(),
        ]),
        CompiledOp::SeparateColor { input, component, mode } => ParamValue::Scalar(
            crate::core::graph::shader_math::separate_color_component(input.eval(regs).as_vec3(), *component, *mode),
        ),
        CompiledOp::CombineColor { a, b, c, mode } => ParamValue::Vec3(
            crate::core::graph::shader_math::combine_color(
                a.eval(regs).as_scalar(),
                b.eval(regs).as_scalar(),
                c.eval(regs).as_scalar(),
                *mode,
            ),
        ),
        CompiledOp::HsvAdjust { input, hue, saturation, value, fac } => {
            let f = fac.as_ref().map(|i| i.eval(regs).as_scalar()).unwrap_or(1.0);
            ParamValue::Vec3(crate::core::graph::shader_math::eval_hsv_adjust(
                input.eval(regs).as_vec3(),
                hue.eval(regs).as_scalar(),
                saturation.eval(regs).as_scalar(),
                value.eval(regs).as_scalar(),
                f,
            ))
        }
        CompiledOp::BrightContrast { input, bright, contrast } => ParamValue::Vec3(
            crate::core::graph::shader_math::eval_bright_contrast(
                input.eval(regs).as_vec3(),
                bright.eval(regs).as_scalar(),
                contrast.eval(regs).as_scalar(),
            ),
        ),
        CompiledOp::Gamma { input, gamma } => ParamValue::Vec3(crate::core::graph::shader_math::eval_gamma(
            input.eval(regs).as_vec3(),
            gamma.eval(regs).as_scalar(),
        )),
        CompiledOp::RgbToBw { input } => {
            ParamValue::Scalar(crate::core::graph::shader_math::eval_rgb_to_bw(input.eval(regs).as_vec3()))
        }
        CompiledOp::MapRange { input, from_min, from_max, to_min, to_max, interp, clamp } => {
            ParamValue::Scalar(crate::core::graph::shader_math::eval_map_range(
                input.eval(regs).as_scalar(),
                *from_min,
                *from_max,
                *to_min,
                *to_max,
                *interp,
                *clamp,
            ))
        }
        CompiledOp::Blackbody { temperature } => ParamValue::Vec3(crate::core::graph::shader_math::eval_blackbody(
            temperature.eval(regs).as_scalar(),
        )),
        CompiledOp::Wavelength { wavelength } => ParamValue::Vec3(crate::core::graph::shader_math::eval_wavelength(
            wavelength.eval(regs).as_scalar(),
        )),
        CompiledOp::MixRotation { a, b, t } => ParamValue::Vec3(crate::core::graph::shader_math::eval_mix_rotation(
            a.eval(regs).as_vec3(),
            b.eval(regs).as_vec3(),
            t.eval(regs).as_scalar(),
        )),
        CompiledOp::Fresnel { normal, ior } => {
            let n = normal.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or(sample.normal);
            let cosi = dot3(normalize3(sample.incoming), normalize3(n));
            ParamValue::Scalar(crate::core::graph::shader_math::eval_fresnel_node(
                cosi,
                ior.eval(regs).as_scalar(),
                sample.backfacing,
            ))
        }
        CompiledOp::LayerWeight { blend, normal, output } => {
            let n = normal.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or(sample.normal);
            let cosi = dot3(normalize3(sample.incoming), normalize3(n));
            let b = blend.eval(regs).as_scalar();
            ParamValue::Scalar(match output {
                crate::core::graph::ir::LayerWeightOutput::Facing => {
                    crate::core::graph::shader_math::eval_layer_weight_facing(cosi, b)
                }
                crate::core::graph::ir::LayerWeightOutput::Fresnel => {
                    crate::core::graph::shader_math::eval_layer_weight_fresnel(cosi, b, sample.backfacing)
                }
            })
        }
        CompiledOp::GeometryInfo { output } => {
            use crate::core::graph::ir::GeometryOutput as G;
            match output {
                G::Position => ParamValue::Vec3(sample.position_world),
                G::Normal | G::TrueNormal => ParamValue::Vec3(sample.normal),
                G::Incoming => ParamValue::Vec3(sample.incoming),
                G::Parametric => ParamValue::Vec3([sample.uv[0], sample.uv[1], 0.0]),
                G::Backfacing => ParamValue::Scalar(if sample.backfacing { 1.0 } else { 0.0 }),
                G::Pointiness => ParamValue::Scalar((sample.curvature * 0.5 + 0.5).clamp(0.0, 1.0)),
            }
        }
        CompiledOp::LightPathInfo { output } => {
            use crate::core::graph::ir::LightPathOutput as L;
            ParamValue::Scalar(match output {
                L::IsCameraRay => 1.0,
                L::RayLength | L::RayDepth => 0.0,
                _ => 0.0,
            })
        }
        CompiledOp::ObjectInfo { output } => {
            use crate::core::graph::ir::ObjectInfoOutput as O;
            match output {
                O::Location => ParamValue::Vec3(sample.position_world),
                O::Color => ParamValue::Vec3([1.0, 1.0, 1.0]),
                O::Alpha => ParamValue::Scalar(1.0),
                O::Index => ParamValue::Scalar(sample.mat_id as f32),
                O::Random => ParamValue::Scalar(crate::core::synthesis::noise3d::hash3_f32(
                    sample.mat_id as i32,
                    0,
                    0,
                    101,
                )),
            }
        }
        CompiledOp::CameraData { output } => {
            use crate::core::graph::ir::CameraOutput as C;
            match output {
                C::ViewVector => ParamValue::Vec3(normalize3(sample.incoming)),
                C::ViewZDepth => ParamValue::Scalar(dot3(
                    [
                        sample.camera_pos[0] - sample.position_world[0],
                        sample.camera_pos[1] - sample.position_world[1],
                        sample.camera_pos[2] - sample.position_world[2],
                    ],
                    normalize3(sample.incoming),
                )),
                C::ViewDistance => ParamValue::Scalar(
                    ((sample.camera_pos[0] - sample.position_world[0]).powi(2)
                        + (sample.camera_pos[1] - sample.position_world[1]).powi(2)
                        + (sample.camera_pos[2] - sample.position_world[2]).powi(2))
                    .sqrt(),
                ),
            }
        }
        CompiledOp::TextureCoordinate { output } => {
            use crate::core::graph::ir::TexCoordOutput as T;
            match output {
                T::Generated => {
                    let norm_axis = |k: usize| -> f32 {
                        let span = sample.bbox_max[k] - sample.bbox_min[k];
                        if span.abs() > 1e-6 {
                            (sample.position_obj[k] - sample.bbox_min[k]) / span
                        } else {
                            0.5
                        }
                    };
                    ParamValue::Vec3([norm_axis(0), norm_axis(1), norm_axis(2)])
                }
                T::Object => ParamValue::Vec3(sample.position_obj),
                T::Normal => ParamValue::Vec3(sample.normal),
                T::Uv | T::Window => ParamValue::Vec3([sample.uv[0], sample.uv[1], 0.0]),
                T::Camera => ParamValue::Vec3(sample.position_world),
                T::Reflection => {
                    let v = normalize3(sample.incoming);
                    let n = normalize3(sample.normal);
                    let d = dot3(n, v);
                    ParamValue::Vec3([
                        v[0] - 2.0 * d * n[0],
                        v[1] - 2.0 * d * n[1],
                        v[2] - 2.0 * d * n[2],
                    ])
                }
            }
        }
        CompiledOp::TangentRadial { axis, uv_map_tangent } => {
            if *uv_map_tangent {
                ParamValue::Vec3(normalize3(sample.tangent))
            } else {
                ParamValue::Vec3(crate::core::graph::shader_math::eval_radial_tangent(
                    *axis,
                    sample.position_obj,
                    sample.tangent,
                ))
            }
        }
        CompiledOp::Attribute { attr } => {
            match attr {
                AttrKind::Position => ParamValue::Vec3(sample.position_obj),
                AttrKind::Normal => ParamValue::Vec3(sample.normal),
                AttrKind::Uv => ParamValue::Vec3([sample.uv[0], sample.uv[1], 0.0]),
                AttrKind::AxisHeight => ParamValue::Scalar(sample.axis_height),
                AttrKind::BoundaryDist => ParamValue::Scalar(sample.boundary_dist),
                AttrKind::Curvature => ParamValue::Scalar(sample.curvature),
                AttrKind::Ao => ParamValue::Scalar(sample.ao),
                AttrKind::EdgeWear => ParamValue::Scalar(sample.edge_wear),
                AttrKind::TagMask => ParamValue::Scalar(0.0),
                AttrKind::BentNormal => ParamValue::Vec3(sample.bent_normal),
                AttrKind::Thickness => ParamValue::Scalar(sample.thickness),
                AttrKind::WorldNormal => ParamValue::Vec3(sample.normal),
                AttrKind::MatId => ParamValue::Scalar(sample.mat_id as f32),
            }
        }
        CompiledOp::AmbientOcclusion => ParamValue::Scalar(sample.ao.clamp(0.0, 1.0)),
        CompiledOp::Wireframe { size_in_pixels } => {
            let bmin = sample.barycentric[0]
                .min(sample.barycentric[1])
                .min(sample.barycentric[2]);
            let thresh = (size_in_pixels.max(0.0) * 0.02).clamp(0.0, 0.45);
            ParamValue::Scalar(if bmin < thresh { 1.0 } else { 0.0 })
        }
        CompiledOp::HairInfo { output } => {
            use crate::core::graph::ir::HairInfoOutput as H;
            match output {
                H::IsStrand | H::Intercept | H::Length | H::Thickness => ParamValue::Scalar(0.0),
                H::TangentNormal => ParamValue::Vec3(sample.normal),
                H::Random => ParamValue::Scalar(crate::core::synthesis::noise3d::hash3_f32(
                    sample.position_obj[0].floor() as i32,
                    sample.position_obj[1].floor() as i32,
                    sample.position_obj[2].floor() as i32,
                    77,
                )),
            }
        }
        CompiledOp::ParticleInfo { output } => {
            use crate::core::graph::ir::ParticleInfoOutput as P;
            match output {
                P::Index => ParamValue::Scalar(sample.mat_id as f32),
                P::Random => ParamValue::Scalar(crate::core::synthesis::noise3d::hash3_f32(
                    sample.mat_id as i32,
                    sample.position_obj[0].floor() as i32,
                    sample.position_obj[1].floor() as i32,
                    131,
                )),
                P::Age | P::Lifetime => ParamValue::Scalar(0.0),
                P::Size => ParamValue::Scalar(1.0),
                P::Location => ParamValue::Vec3(sample.position_world),
                P::Velocity | P::AngularVelocity => ParamValue::Vec3([0.0, 0.0, 0.0]),
            }
        }
        CompiledOp::PointInfo { output } => {
            use crate::core::graph::ir::PointInfoOutput as P;
            match output {
                P::Position => ParamValue::Vec3(sample.position_world),
                P::Radius => ParamValue::Scalar(0.05),
                P::Random => ParamValue::Scalar(crate::core::synthesis::noise3d::hash3_f32(
                    sample.position_obj[0].floor() as i32,
                    sample.position_obj[1].floor() as i32,
                    sample.position_obj[2].floor() as i32,
                    157,
                )),
            }
        }
        CompiledOp::UvAlongStroke { use_tips } => {
            let v = if *use_tips {
                sample.boundary_dist.clamp(0.0, 1.0)
            } else {
                sample.uv[1]
            };
            ParamValue::Vec3([sample.uv[0], v, 0.0])
        }
        CompiledOp::Squeeze { value, width, center } => {
            let v = value.eval(regs).as_scalar();
            let w = width.as_ref().map(|i| i.eval(regs).as_scalar()).unwrap_or(1.0);
            let c = center.as_ref().map(|i| i.eval(regs).as_scalar()).unwrap_or(0.0);
            let e = (-(v - c) * w).clamp(-40.0, 40.0).exp();
            ParamValue::Scalar(1.0 / (1.0 + e))
        }
        CompiledOp::RadialTiling { coord, sides, roundness, normalize, space } => {
            let c = resolve_coord(coord, *space, sample, regs);
            let n = sides.max(1.0).round();
            let r = (c[0] * c[0] + c[1] * c[1]).sqrt();
            let theta = c[1].atan2(c[0]);
            let sector = std::f32::consts::TAU / n;
            let local_a = ((theta + sector * 0.5).rem_euclid(sector)) - sector * 0.5;
            let poly_r = (sector * 0.5).cos() / local_a.cos().max(1e-5);
            let eff_r = r / (1.0 + (poly_r - 1.0) * (1.0 - roundness.clamp(0.0, 1.0)));
            let seg_id = ((theta + std::f32::consts::PI) / sector).floor();
            let u = if *normalize {
                (local_a / (sector * 0.5)) * 0.5 + 0.5
            } else {
                local_a
            };
            ParamValue::Vec3([u.clamp(0.0, 1.0), eff_r, seg_id / n])
        }
        CompiledOp::GradientTexture { coord, kind, space } => {
            let c = resolve_coord(coord, *space, sample, regs);
            ParamValue::Scalar(crate::core::graph::shader_math::eval_gradient_texture(*kind, c))
        }
        CompiledOp::WhiteNoise { coord, seed, space } => {
            let c = resolve_coord(coord, *space, sample, regs);
            ParamValue::Scalar(crate::core::graph::shader_math::eval_white_noise(c, *seed))
        }
        CompiledOp::MagicTexture { coord, scale, distortion, depth, space } => {
            let c = resolve_coord(coord, *space, sample, regs);
            ParamValue::Vec3(crate::core::graph::shader_math::eval_magic_texture(c, *scale, *distortion, *depth))
        }
        CompiledOp::Noise4d { perlin, scale, octaves, seed, w, coord, space } => {
            let c = resolve_coord(coord, *space, sample, regs);
            let wv = w.eval(regs).as_scalar();
            let oct = (*octaves).clamp(1, 8);
            let (mut amp, mut freq, mut sum, mut norm) = (0.5f32, *scale, 0.0f32, 0.0f32);
            for _ in 0..oct {
                let v = if *perlin {
                    crate::core::synthesis::noise3d::perlin_noise_4d(
                        c[0] * freq, c[1] * freq, c[2] * freq, wv * freq, *seed,
                    )
                } else {
                    crate::core::synthesis::noise3d::value_noise_4d(
                        c[0] * freq, c[1] * freq, c[2] * freq, wv * freq, *seed,
                    )
                };
                sum += (v - 0.5) * 2.0 * amp;
                norm += amp;
                amp *= 0.5;
                freq *= 2.0;
            }
            ParamValue::Scalar((0.5 + 0.5 * (sum / norm.max(1e-6))).clamp(0.0, 1.0))
        }
        CompiledOp::ImageTexture { image, coord, space } => {
            use crate::core::graph::ir::ImageProjection as P;
            let c = resolve_coord(coord, *space, sample, regs);
            if image.projection == P::Box && image.blend > 1e-4 {
                let n = sample.normal.map(|v| v.abs());
                let exp = 1.0 + 7.0 * (1.0 - image.blend.clamp(0.0, 1.0));
                let wx = n[0].powf(exp);
                let wy = n[1].powf(exp);
                let wz = n[2].powf(exp);
                let wsum = (wx + wy + wz).max(1e-6);
                let cx = crate::core::graph::shader_math::sample_image_texture(image, [c[1], c[2]]).unwrap_or([0.0; 3]);
                let cy = crate::core::graph::shader_math::sample_image_texture(image, [c[0], c[2]]).unwrap_or([0.0; 3]);
                let cz = crate::core::graph::shader_math::sample_image_texture(image, [c[0], c[1]]).unwrap_or([0.0; 3]);
                ParamValue::Vec3([
                    (cx[0] * wx + cy[0] * wy + cz[0] * wz) / wsum,
                    (cx[1] * wx + cy[1] * wy + cz[1] * wz) / wsum,
                    (cx[2] * wx + cy[2] * wy + cz[2] * wz) / wsum,
                ])
            } else {
                let mut uv = match image.projection {
                    P::Flat => [c[0], c[1]],
                    P::Box => {
                        let n = sample.normal.map(|v| v.abs());
                        if n[0] >= n[1] && n[0] >= n[2] {
                            [c[1], c[2]]
                        } else if n[1] >= n[2] {
                            [c[0], c[2]]
                        } else {
                            [c[0], c[1]]
                        }
                    }
                    P::Sphere | P::Tube => crate::core::graph::shader_math::image_projection_uv(image.projection, c),
                };
                if image.projection == P::Flat && *space == CoordSpace::Object3d {
                    uv = [c[0], c[1]];
                }
                match crate::core::graph::shader_math::sample_image_texture(image, uv) {
                    Some(col) => ParamValue::Vec3(col),
                    None => ParamValue::Vec3([0.0; 3]),
                }
            }
        }
        CompiledOp::EnvironmentTexture { image, coord, projection, space } => {
            use crate::core::graph::ir::EnvProjection as EP;
            let raw = match coord {
                Some(c) => c.eval(regs).as_vec3(),
                None => match space {
                    CoordSpace::Uv => [sample.uv[0], sample.uv[1], 0.0],
                    _ => sample.incoming,
                },
            };
            let dir = normalize3(raw);
            let uv = match projection {
                EP::Equirectangular => {
                    let u = -dir[1].atan2(dir[0]) / std::f32::consts::TAU + 0.5;
                    let v = dir[2].atan2((dir[0] * dir[0] + dir[1] * dir[1]).sqrt()) / std::f32::consts::PI + 0.5;
                    [u, v]
                }
                EP::MirrorBall => {
                    let mut d = dir;
                    d[1] -= 1.0;
                    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                    if len <= 1e-12 {
                        [0.5, 0.5]
                    } else {
                        let inv_r = 0.5 * (2.0 * (-d[1] / len).clamp(-1.0, 1.0).acos()) / std::f32::consts::PI;
                        let r2 = (d[0] * d[0] + d[2] * d[2]).sqrt();
                        let scale = if r2 > 1e-12 { inv_r / r2 } else { 0.0 };
                        [0.5 + d[0] * scale, 0.5 + d[2] * scale]
                    }
                }
            };
            match crate::core::graph::shader_math::sample_image_texture(image, uv) {
                Some(col) => ParamValue::Vec3(col),
                None => ParamValue::Vec3([0.0; 3]),
            }
        }
        CompiledOp::FloatCurve { input, points } => ParamValue::Scalar(
            crate::core::graph::shader_math::eval_curve_1d(points, input.eval(regs).as_scalar()),
        ),
        CompiledOp::RgbCurves { input, curves } => {
            let c = input.eval(regs).as_vec3();
            ParamValue::Vec3([
                crate::core::graph::shader_math::eval_curve_1d(&curves[0], c[0]),
                crate::core::graph::shader_math::eval_curve_1d(&curves[1], c[1]),
                crate::core::graph::shader_math::eval_curve_1d(&curves[2], c[2]),
            ])
        }
        CompiledOp::VectorCurves { input, curves } => {
            let c = input.eval(regs).as_vec3();
            ParamValue::Vec3([
                crate::core::graph::shader_math::eval_curve_1d(&curves[0], c[0]),
                crate::core::graph::shader_math::eval_curve_1d(&curves[1], c[1]),
                crate::core::graph::shader_math::eval_curve_1d(&curves[2], c[2]),
            ])
        }
        CompiledOp::Bump { height, strength, distance, normal } => {
            let n_in = normalize3(
                normal.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or(sample.normal),
            );
            let strength_v = strength.eval(regs).as_scalar();
            let distance_v = distance.eval(regs).as_scalar();
            let slot = match height {
                CompiledInput::Slot(i) => Some(*i),
                _ => None,
            };
            let (gt, gb) = match (tap, slot) {
                (Some(tap_fn), Some(idx)) => {
                    let eps = (distance_v.abs() * 0.01).max(1e-4);
                    let shifted = |dt: [f32; 3], duv: [f32; 2]| {
                        let mut s2 = sample.clone();
                        s2.position_obj = [
                            s2.position_obj[0] + dt[0] * eps,
                            s2.position_obj[1] + dt[1] * eps,
                            s2.position_obj[2] + dt[2] * eps,
                        ];
                        s2.position_world = [
                            s2.position_world[0] + dt[0] * eps,
                            s2.position_world[1] + dt[1] * eps,
                            s2.position_world[2] + dt[2] * eps,
                        ];
                        s2.uv = [s2.uv[0] + duv[0] * eps, s2.uv[1] + duv[1] * eps];
                        s2
                    };
                    let h0 = tap_fn(idx, sample);
                    let ht = tap_fn(idx, &shifted(sample.tangent, [1.0, 0.0]));
                    let hb = tap_fn(idx, &shifted(sample.bitangent, [0.0, 1.0]));
                    ((ht - h0) / eps, (hb - h0) / eps)
                }
                _ => (height.eval(regs).as_scalar() * 0.0, 0.0),
            };
            ParamValue::Vec3(crate::core::graph::shader_math::bump_perturb(
                n_in,
                normalize3(sample.tangent),
                normalize3(sample.bitangent),
                gt,
                gb,
                strength_v,
                distance_v,
            ))
        }
        CompiledOp::NormalMap { color, strength, normal, space } => {
            let n_in = normal.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or(sample.normal);
            ParamValue::Vec3(crate::core::graph::shader_math::normal_map_transform(
                color.eval(regs).as_vec3(),
                strength.eval(regs).as_scalar(),
                normalize3(sample.tangent),
                normalize3(sample.bitangent),
                normalize3(n_in),
                *space,
            ))
        }
        CompiledOp::Bevel { radius, normal } => {
            let n_in = normalize3(
                normal.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or(sample.normal),
            );
            let bent = normalize3(sample.bent_normal);
            let r = radius.eval(regs).as_scalar().max(0.0);
            let w = (r * sample.edge_wear.max(sample.curvature.abs())).clamp(0.0, 1.0);
            let blended = [
                n_in[0] + (bent[0] - n_in[0]) * w,
                n_in[1] + (bent[1] - n_in[1]) * w,
                n_in[2] + (bent[2] - n_in[2]) * w,
            ];
            let len_sq = blended[0] * blended[0] + blended[1] * blended[1] + blended[2] * blended[2];
            ParamValue::Vec3(if len_sq > 1e-12 { normalize3(blended) } else { n_in })
        }
        CompiledOp::VectorTransform { vector, kind, convert_from, convert_to } => {
            use crate::core::graph::ir::{TransformSpace as S, VectorTransformKind as K};
            let mut v = vector.eval(regs).as_vec3();
            if *convert_from != *convert_to {
                let offset = [
                    sample.position_world[0] - sample.position_obj[0],
                    sample.position_world[1] - sample.position_obj[1],
                    sample.position_world[2] - sample.position_obj[2],
                ];
                let cam_fwd = normalize3(sample.incoming);
                let up_hint = if cam_fwd[2].abs() > 0.99 { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] };
                let cam_right = normalize3([
                    up_hint[1] * cam_fwd[2] - up_hint[2] * cam_fwd[1],
                    up_hint[2] * cam_fwd[0] - up_hint[0] * cam_fwd[2],
                    up_hint[0] * cam_fwd[1] - up_hint[1] * cam_fwd[0],
                ]);
                let cam_up = normalize3([
                    cam_fwd[1] * cam_right[2] - cam_fwd[2] * cam_right[1],
                    cam_fwd[2] * cam_right[0] - cam_fwd[0] * cam_right[2],
                    cam_fwd[0] * cam_right[1] - cam_fwd[1] * cam_right[0],
                ]);
                let mut w = match convert_from {
                    S::World => v,
                    S::Object => {
                        if *kind == K::Point {
                            [v[0] + offset[0], v[1] + offset[1], v[2] + offset[2]]
                        } else {
                            v
                        }
                    }
                    S::Camera => {
                        let dir = [
                            cam_right[0] * v[0] + cam_up[0] * v[1] - cam_fwd[0] * v[2],
                            cam_right[1] * v[0] + cam_up[1] * v[1] - cam_fwd[1] * v[2],
                            cam_right[2] * v[0] + cam_up[2] * v[1] - cam_fwd[2] * v[2],
                        ];
                        if *kind == K::Point {
                            [
                                dir[0] + sample.camera_pos[0],
                                dir[1] + sample.camera_pos[1],
                                dir[2] + sample.camera_pos[2],
                            ]
                        } else {
                            dir
                        }
                    }
                };
                v = match convert_to {
                    S::World => w,
                    S::Object => {
                        if *kind == K::Point {
                            [w[0] - offset[0], w[1] - offset[1], w[2] - offset[2]]
                        } else {
                            w
                        }
                    }
                    S::Camera => {
                        if *kind == K::Point {
                            w = [
                                w[0] - sample.camera_pos[0],
                                w[1] - sample.camera_pos[1],
                                w[2] - sample.camera_pos[2],
                            ];
                        }
                        [
                            w[0] * cam_right[0] + w[1] * cam_right[1] + w[2] * cam_right[2],
                            w[0] * cam_up[0] + w[1] * cam_up[1] + w[2] * cam_up[2],
                            -(w[0] * cam_fwd[0] + w[1] * cam_fwd[1] + w[2] * cam_fwd[2]),
                        ]
                    }
                };
            }
            if *kind == K::Normal {
                v = normalize3(v);
            }
            ParamValue::Vec3(v)
        }
        CompiledOp::Displacement { height, mid_level, scale } => ParamValue::Scalar(
            (height.eval(regs).as_scalar() - mid_level.eval(regs).as_scalar())
                * scale.eval(regs).as_scalar(),
        ),
        CompiledOp::VectorDisplacement { height, dir, mid_level, scale } => {
            let d = dir.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or(sample.normal);
            let dn = normalize3(d);
            let amt = (height.eval(regs).as_scalar() - mid_level.eval(regs).as_scalar())
                * scale.eval(regs).as_scalar();
            ParamValue::Vec3([dn[0] * amt, dn[1] * amt, dn[2] * amt])
        }
        CompiledOp::BsdfColor { color, emission, emission_strength, toon } => {
            let mut c = color.eval(regs).as_vec3();
            if let Some((size_in, smooth_in)) = toon {
                let size = size_in.eval(regs).as_scalar();
                let smooth = smooth_in.eval(regs).as_scalar();
                let cosi = dot3(normalize3(sample.normal), normalize3(sample.incoming));
                let f = if smooth.abs() < 1e-6 {
                    if cosi > size { 1.0 } else { 0.0 }
                } else {
                    let t = ((cosi - (size - smooth)) / (2.0 * smooth)).clamp(0.0, 1.0);
                    t * t * (3.0 - 2.0 * t)
                };
                c = c.map(|v| v * f);
            }
            if let Some(em) = emission {
                let s = emission_strength
                    .as_ref()
                    .map(|i| i.eval(regs).as_scalar())
                    .unwrap_or(1.0);
                let e = em.eval(regs).as_vec3();
                c = [c[0] + e[0] * s, c[1] + e[1] * s, c[2] + e[2] * s];
            }
            ParamValue::Vec3(c)
        }
        CompiledOp::Passthrough(inp) => inp.eval(regs),
        CompiledOp::MixShader { fac, a, b } => {
            let f = fac.eval(regs).as_scalar().clamp(0.0, 1.0);
            let (va, vb) = (a.eval(regs).as_vec3(), b.eval(regs).as_vec3());
            ParamValue::Vec3([
                va[0] + (vb[0] - va[0]) * f,
                va[1] + (vb[1] - va[1]) * f,
                va[2] + (vb[2] - va[2]) * f,
            ])
        }
        CompiledOp::AddShader { a, b } => {
            let (va, vb) = (a.eval(regs).as_vec3(), b.eval(regs).as_vec3());
            ParamValue::Vec3([va[0] + vb[0], va[1] + vb[1], va[2] + vb[2]])
        }
        CompiledOp::VolumeInfo { output, color, density } => {
            use crate::core::graph::ir::VolumeInfoOutput as V;
            match output {
                V::Color => ParamValue::Vec3(
                    color.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or([0.0; 3]),
                ),
                V::Density => ParamValue::Scalar(
                    density.as_ref().map(|i| i.eval(regs).as_scalar()).unwrap_or(0.0),
                ),
                V::Flame | V::Temperature => ParamValue::Scalar(0.0),
            }
        }
        CompiledOp::Raycast { output } => {
            use crate::core::graph::ir::RaycastOutput as R;
            match output {
                R::HitPosition => ParamValue::Vec3([0.0; 3]),
                R::HitNormal => ParamValue::Vec3(sample.normal),
                _ => ParamValue::Scalar(0.0),
            }
        }
        CompiledOp::LightInfo { output } => {
            use crate::core::graph::ir::LightInfoOutput as L;
            match output {
                L::Position => ParamValue::Vec3(sample.position_world),
                L::Normal => ParamValue::Vec3(sample.normal),
                L::Roughness => ParamValue::Scalar(0.5),
                L::LightIndex => ParamValue::Scalar(0.0),
                L::Factor => ParamValue::Scalar(1.0),
                L::Mask => ParamValue::Scalar(1.0),
                L::Direction => ParamValue::Vec3(normalize3(sample.incoming)),
                L::Distance => ParamValue::Scalar(
                    ((sample.camera_pos[0] - sample.position_world[0]).powi(2)
                        + (sample.camera_pos[1] - sample.position_world[1]).powi(2)
                        + (sample.camera_pos[2] - sample.position_world[2]).powi(2))
                    .sqrt(),
                ),
            }
        }
        CompiledOp::NormalDot { a, b } => ParamValue::Scalar(dot3(
            normalize3(a.eval(regs).as_vec3()),
            normalize3(b.eval(regs).as_vec3()),
        )),
        CompiledOp::SkyTexture { model, sun_elevation, sun_rotation, turbidity, coord } => {
            debug_assert_eq!(*model, crate::core::graph::ir::SkyModel::Preetham);
            let dir = coord
                .as_ref()
                .map(|i| normalize3(i.eval(regs).as_vec3()))
                .unwrap_or_else(|| normalize3(sample.incoming));
            let sun = crate::core::graph::shader_math::sky_sun_direction(*sun_elevation, *sun_rotation);
            ParamValue::Vec3(crate::core::graph::shader_math::eval_preetham_sky(dir, sun, *turbidity))
        }
        CompiledOp::LightFalloff { kind, strength, distance } => ParamValue::Scalar(
            crate::core::graph::shader_math::eval_light_falloff(
                *kind,
                strength.eval(regs).as_scalar(),
                distance.eval(regs).as_scalar(),
            ),
        ),
        CompiledOp::IesLight { profile, direction } => {
            let dir = direction
                .as_ref()
                .map(|i| normalize3(i.eval(regs).as_vec3()))
                .unwrap_or_else(|| normalize3(sample.incoming));
            let cos_t = dot3(dir, normalize3(sample.normal)).clamp(-1.0, 1.0);
            ParamValue::Scalar(crate::core::graph::shader_math::eval_ies(profile, cos_t.acos()))
        }
        CompiledOp::Background { color, strength } => {
            let c = color.eval(regs).as_vec3();
            let s = strength.eval(regs).as_scalar();
            ParamValue::Vec3([c[0] * s, c[1] * s, c[2] * s])
        }
        CompiledOp::Mapping {
            vector,
            location,
            rotation,
            scale,
            vector_type,
            space,
        } => {
            use crate::core::graph::ir::MappingType;
            let v = resolve_coord(vector, *space, sample, regs);
            let sc = scale.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or([1.0, 1.0, 1.0]);
            let rot = rotation.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or([0.0, 0.0, 0.0]);
            let loc = location.as_ref().map(|i| i.eval(regs).as_vec3()).unwrap_or([0.0, 0.0, 0.0]);
            let euler_rotate = |p: [f32; 3], r: [f32; 3]| -> [f32; 3] {
                let (sx, cx) = r[0].sin_cos();
                let (sy, cy) = r[1].sin_cos();
                let (sz, cz) = r[2].sin_cos();
                let x1 = p[0];
                let y1 = cx * p[1] - sx * p[2];
                let z1 = sx * p[1] + cx * p[2];
                let x2 = cy * x1 + sy * z1;
                let y2 = y1;
                let z2 = -sy * x1 + cy * z1;
                [cz * x2 - sz * y2, sz * x2 + cz * y2, z2]
            };
            let inv_euler_rotate = |p: [f32; 3], r: [f32; 3]| -> [f32; 3] {
                let (sx, cx) = (-r[0]).sin_cos();
                let (sy, cy) = (-r[1]).sin_cos();
                let (sz, cz) = (-r[2]).sin_cos();
                let x1 = cz * p[0] - sz * p[1];
                let y1 = sz * p[0] + cz * p[1];
                let z1 = p[2];
                let x2 = cy * x1 + sy * z1;
                let y2 = y1;
                let z2 = -sy * x1 + cy * z1;
                [x2, cx * y2 - sx * z2, sx * y2 + cx * z2]
            };
            let out = match vector_type {
                MappingType::Point => {
                    let s = [v[0] * sc[0], v[1] * sc[1], v[2] * sc[2]];
                    let r = euler_rotate(s, rot);
                    [r[0] + loc[0], r[1] + loc[1], r[2] + loc[2]]
                }
                MappingType::Vector => {
                    let s = [v[0] * sc[0], v[1] * sc[1], v[2] * sc[2]];
                    euler_rotate(s, rot)
                }
                MappingType::Normal => {
                    let inv_s = [
                        if sc[0].abs() > 1e-8 { v[0] / sc[0] } else { 0.0 },
                        if sc[1].abs() > 1e-8 { v[1] / sc[1] } else { 0.0 },
                        if sc[2].abs() > 1e-8 { v[2] / sc[2] } else { 0.0 },
                    ];
                    normalize3(euler_rotate(inv_s, rot))
                }
                MappingType::Texture => {
                    let shifted = [v[0] - loc[0], v[1] - loc[1], v[2] - loc[2]];
                    let r = inv_euler_rotate(shifted, rot);
                    [
                        if sc[0].abs() > 1e-8 { r[0] / sc[0] } else { 0.0 },
                        if sc[1].abs() > 1e-8 { r[1] / sc[1] } else { 0.0 },
                        if sc[2].abs() > 1e-8 { r[2] / sc[2] } else { 0.0 },
                    ]
                }
            };
            ParamValue::Vec3(out)
        }
        CompiledOp::UvMap => ParamValue::Vec3([sample.uv[0], sample.uv[1], 0.0]),
        CompiledOp::ColorAttribute => ParamValue::Vec3([
            sample.vertex_color[0],
            sample.vertex_color[1],
            sample.vertex_color[2],
        ]),
        CompiledOp::BrickTexture {
            coord,
            color1,
            color2,
            mortar,
            scale,
            mortar_size,
            mortar_smooth,
            bias,
            brick_width,
            row_height,
            offset,
            offset_frequency,
            squash,
            squash_frequency,
            output,
            space,
            seed,
        } => {
            use crate::core::graph::ir::TextureColorOrFac;
            let c = resolve_coord(coord, *space, sample, regs);
            let sc = scale.max(1e-5);
            let bw = brick_width.max(1e-4);
            let rh = row_height.max(1e-4);
            let su = c[0] * sc;
            let sv = c[1] * sc;
            let row = (sv / rh).floor() as i32;
            let off_freq = (*offset_frequency).max(1) as i32;
            let sq_freq = (*squash_frequency).max(1) as i32;
            let row_offset = if row.rem_euclid(off_freq) == 0 {
                bw * *offset
            } else {
                0.0
            };
            let eff_bw = if row.rem_euclid(sq_freq) == 0 {
                bw * squash.max(0.05)
            } else {
                bw
            };
            let bu = su + row_offset;
            let col = (bu / eff_bw).floor() as i32;
            let fx = bu - (col as f32) * eff_bw;
            let fy = sv - (row as f32) * rh;
            let min_d = fx.min(eff_bw - fx).min(fy).min(rh - fy);
            let m_half = (*mortar_size).clamp(0.0, 0.5) * 0.5;
            let sm = (*mortar_smooth).max(0.0);
            let mortar_fac = if m_half <= 0.0 {
                0.0
            } else if sm <= 1e-6 {
                if min_d < m_half { 1.0 } else { 0.0 }
            } else {
                let t = ((m_half + sm - min_d) / sm).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            };
            if *output == TextureColorOrFac::Fac {
                ParamValue::Scalar(mortar_fac)
            } else {
                let rnd = (crate::core::synthesis::noise3d::hash3_f32(col, row, 0, *seed) + *bias)
                    .clamp(0.0, 1.0);
                let c1 = color1.eval(regs).as_vec3();
                let c2 = color2.eval(regs).as_vec3();
                let mc = mortar.eval(regs).as_vec3();
                let brick_col = [
                    c1[0] + (c2[0] - c1[0]) * rnd,
                    c1[1] + (c2[1] - c1[1]) * rnd,
                    c1[2] + (c2[2] - c1[2]) * rnd,
                ];
                ParamValue::Vec3([
                    brick_col[0] + (mc[0] - brick_col[0]) * mortar_fac,
                    brick_col[1] + (mc[1] - brick_col[1]) * mortar_fac,
                    brick_col[2] + (mc[2] - brick_col[2]) * mortar_fac,
                ])
            }
        }
        CompiledOp::CheckerTexture {
            coord,
            color1,
            color2,
            scale,
            output,
            space,
        } => {
            use crate::core::graph::ir::TextureColorOrFac;
            let c = resolve_coord(coord, *space, sample, regs);
            let eps = 1e-6f32;
            let ix = ((c[0] + eps) * *scale).floor() as i32;
            let iy = ((c[1] + eps) * *scale).floor() as i32;
            let iz = if *space == CoordSpace::Uv && coord.is_none() {
                0
            } else {
                ((c[2] + eps) * *scale).floor() as i32
            };
            let odd = ((ix + iy + iz) & 1) != 0;
            let fac = if odd { 1.0 } else { 0.0 };
            if *output == TextureColorOrFac::Fac {
                ParamValue::Scalar(fac)
            } else {
                ParamValue::Vec3(if odd {
                    color2.eval(regs).as_vec3()
                } else {
                    color1.eval(regs).as_vec3()
                })
            }
        }
        CompiledOp::WaveTexture {
            coord,
            wave_type,
            direction,
            wave_profile,
            scale,
            distortion,
            detail,
            detail_scale,
            detail_roughness,
            phase_offset,
            space,
            seed,
        } => {
            use crate::core::graph::ir::{WaveDirection, WaveProfile, WaveType};
            let c = resolve_coord(coord, *space, sample, regs);
            let p = [c[0] * *scale, c[1] * *scale, c[2] * *scale];
            let mut n = match wave_type {
                WaveType::Bands => match direction {
                    WaveDirection::X => p[0] * 20.0,
                    WaveDirection::Y => p[1] * 20.0,
                    WaveDirection::Z => p[2] * 20.0,
                    WaveDirection::Diagonal | WaveDirection::Spherical => {
                        (p[0] + p[1] + p[2]) * 10.0
                    }
                },
                WaveType::Rings => match direction {
                    WaveDirection::X => (p[1] * p[1] + p[2] * p[2]).sqrt() * 20.0,
                    WaveDirection::Y => (p[0] * p[0] + p[2] * p[2]).sqrt() * 20.0,
                    WaveDirection::Z => (p[0] * p[0] + p[1] * p[1]).sqrt() * 20.0,
                    WaveDirection::Spherical | WaveDirection::Diagonal => {
                        (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt() * 20.0
                    }
                },
            };
            n += *phase_offset;
            if distortion.abs() > 1e-6 {
                let oct = (detail.max(0.0).floor() as u32 + 1).clamp(1, 8);
                let ds = detail_scale.max(1e-4);
                let dr = detail_roughness.clamp(0.0, 1.0);
                let (mut amp, mut freq, mut sum, mut norm) = (1.0f32, ds, 0.0f32, 0.0f32);
                for i in 0..oct {
                    let nv = fbm_3d(1, p[0] * freq, p[1] * freq, p[2] * freq, 1, seed.wrapping_add(i));
                    sum += (nv * 2.0 - 1.0) * amp;
                    norm += amp;
                    amp *= dr.max(0.05);
                    freq *= 2.0;
                }
                n += *distortion * (sum / norm.max(1e-6));
            }
            let val = match wave_profile {
                WaveProfile::Sin => 0.5 + 0.5 * (n - std::f32::consts::FRAC_PI_2).sin(),
                WaveProfile::Saw => {
                    let t = n / std::f32::consts::TAU;
                    t - t.floor()
                }
                WaveProfile::Tri => {
                    let t = (n / std::f32::consts::TAU) - (n / std::f32::consts::TAU).floor();
                    1.0 - (2.0 * t - 1.0).abs()
                }
            };
            ParamValue::Scalar(val.clamp(0.0, 1.0))
        }
        CompiledOp::GaborTexture {
            coord,
            gabor_type,
            scale,
            frequency,
            anisotropy,
            orientation,
            space,
            seed,
        } => {
            use crate::core::graph::ir::GaborType;
            let c = resolve_coord(coord, *space, sample, regs);
            let p = [c[0] * *scale, c[1] * *scale, c[2] * *scale];
            let dir = normalize3(*orientation);
            let bw = (1.0 + anisotropy.clamp(0.0, 1.0) * 2.0) * 0.65;
            let angle = orientation[1].atan2(orientation[0]);
            let v = match gabor_type {
                GaborType::Dim2 => gabor_2d(
                    p[0] * frequency.max(0.1),
                    p[1] * frequency.max(0.1),
                    angle,
                    bw,
                    *seed,
                ),
                GaborType::Dim3 => {
                    let proj_u = dot3(p, dir) * frequency.max(0.1);
                    let perp = normalize3([dir[1] - dir[2], dir[2] - dir[0], dir[0] - dir[1]]);
                    let proj_v = dot3(p, perp) * frequency.max(0.1);
                    gabor_2d(proj_u, proj_v, 0.0, bw, *seed)
                }
            };
            ParamValue::Scalar(v)
        }
    }
}

