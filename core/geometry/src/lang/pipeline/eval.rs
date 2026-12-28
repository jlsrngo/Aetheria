use super::prelude::*;
use super::*;

impl<'a> Parser<'a> {
    pub(crate) fn eval_call(
        &mut self,
        name: &str,
        pos: Vec<Val>,
        kw: HashMap<String, Val>,
        arg_names: &ArgNames,
        line: usize,
    ) -> Result<Val, String> {
        self.eval_call_inner(name, pos, kw, arg_names, line)
            .map_err(|err| attach_topic_usage_hint(name, err))
    }

    pub(crate) fn eval_call_inner(
        &mut self,
        name: &str,
        pos: Vec<Val>,
        kw: HashMap<String, Val>,
        arg_names: &ArgNames,
        line: usize,
    ) -> Result<Val, String> {
        if let Some(mdef) = self.macros.get(name).cloned() {
            return self.eval_macro_call(name, mdef, pos, kw, line);
        }
        let ctx = format!("line {line}: {name}()");
        if let Some(allowed) = allowed_call_kwargs(name) {
            check_allowed_kwargs(&kw, allowed, &ctx)?;
        }
        check_positional_count(
            pos.len(),
            max_call_positional(name),
            allowed_call_kwargs(name),
            &ctx,
        )?;
        let get_num_any = |idx: usize, keys: &[&str], def: Option<f64>| -> Result<f64, String> {
            for &k in keys {
                if let Some(v) = kw.get(k) {
                    return v.as_num(&ctx);
                }
            }
            if idx < pos.len() {
                pos[idx].as_num(&ctx)
            } else if let Some(d) = def {
                Ok(d)
            } else {
                Err(format!("{ctx}: missing argument '{}' (pos {idx})", keys[0]))
            }
        };
        let get_num = |idx: usize, key: &str, def: Option<f64>| -> Result<f64, String> {
            get_num_any(idx, &[key], def)
        };

        match name {
            "sqrt" => {
                return Ok(Val::Num(check_finite(
                    get_num(0, "x", None)?.sqrt(),
                    "sqrt",
                )?))
            }
            "sin" => return Ok(Val::Num(check_finite(get_num(0, "x", None)?.sin(), "sin")?)),
            "cos" => return Ok(Val::Num(check_finite(get_num(0, "x", None)?.cos(), "cos")?)),
            "tan" => return Ok(Val::Num(check_finite(get_num(0, "x", None)?.tan(), "tan")?)),
            "asin" => {
                return Ok(Val::Num(check_finite(
                    get_num(0, "x", None)?.asin(),
                    "asin",
                )?))
            }
            "acos" => {
                return Ok(Val::Num(check_finite(
                    get_num(0, "x", None)?.acos(),
                    "acos",
                )?))
            }
            "atan" => {
                return Ok(Val::Num(check_finite(
                    get_num(0, "x", None)?.atan(),
                    "atan",
                )?))
            }
            "atan2" => {
                let y = get_num(0, "y", None)?;
                let x = get_num(1, "x", None)?;
                return Ok(Val::Num(check_finite(y.atan2(x), "atan2")?));
            }
            "abs" => return Ok(Val::Num(get_num(0, "x", None)?.abs())),
            "deg" => {
                return Ok(Val::Num(check_finite(
                    get_num(0, "x", None)?.to_degrees(),
                    "deg",
                )?))
            }
            "rad" => return Ok(Val::Num(get_num(0, "x", None)?.to_radians())),
            "floor" | "ceil" | "round" => {
                let x = get_num(0, "x", None)?;
                let r = match name {
                    "floor" => x.floor(),
                    "ceil" => x.ceil(),
                    _ => x.round(),
                };
                return finite_result(r, &ctx);
            }
            "min" | "max" => {
                if pos.len() < 2 {
                    return Err(format!(
                        "{ctx}: takes at least 2 positional arguments, got {}",
                        pos.len()
                    ));
                }
                let mut acc = if name == "min" {
                    f64::INFINITY
                } else {
                    f64::NEG_INFINITY
                };
                for v in &pos {
                    let x = v.as_num(&ctx)?;
                    acc = if name == "min" {
                        acc.min(x)
                    } else {
                        acc.max(x)
                    };
                }
                return finite_result(acc, &ctx);
            }
            "clamp" => {
                let x = get_num(0, "x", None)?;
                let lo = get_num(1, "lo", None)?;
                let hi = get_num(2, "hi", None)?;
                if lo > hi {
                    return Err(format!(
                        "{ctx}: lo ({lo}) must not be greater than hi ({hi})"
                    ));
                }
                return finite_result(x.max(lo).min(hi), &ctx);
            }
            "pow" => {
                let base = get_num(0, "base", None)?;
                let exp = get_num(1, "exp", None)?;
                return finite_result(base.powf(exp), &ctx);
            }
            "rand" => {
                let i = rand_arg(get_num(0, "i", None)?, "i", &ctx)?;
                let seed = rand_arg(get_num(1, "seed", Some(0.0))?, "seed", &ctx)?;
                return Ok(Val::Num(seeded_rand(i, seed)));
            }
            "bezier" => {
                let ctrl = kw
                    .get("points")
                    .or_else(|| kw.get("pts"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing control points"))?
                    .as_vec3_list(&ctx)?;
                let segs = whole_count(get_num_any(1, &["segs", "segments"], Some(24.0))?, &ctx)?;
                warn_if_clamped(self.scene, "bezier", "segs", segs, 4, 128);
                let pts = crate::core::curves::eval_bezier_3d(&ctrl, segs)
                    .map_err(|e| format!("{ctx}: {e}"))?;
                return Ok(Val::List(
                    pts.into_iter()
                        .map(|p| Val::List(vec![Val::Num(p.x), Val::Num(p.y), Val::Num(p.z)]))
                        .collect(),
                ));
            }
            "nurbs" | "bspline" => {
                let ctrl = kw
                    .get("points")
                    .or_else(|| kw.get("pts"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing control points"))?
                    .as_vec3_list(&ctx)?;
                let degree = whole_count(get_num_any(1, &["degree", "deg"], Some(3.0))?, &ctx)?;
                let weights: Option<Vec<f64>> = kw
                    .get("weights")
                    .map(|v| match v {
                        Val::List(items) => items
                            .iter()
                            .map(|it| it.as_num(&ctx))
                            .collect::<Result<Vec<_>, _>>(),
                        _ => Err(format!("{ctx}: weights must be list of numbers")),
                    })
                    .transpose()?;
                let cyclic = kw
                    .get("cyclic")
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                let knot_mode_opt = kw
                    .get("knot_mode")
                    .or_else(|| kw.get("knots"))
                    .map(|v| v.as_str(&ctx))
                    .transpose()?
                    .map(|s| match s.trim().to_ascii_lowercase().as_str() {
                        "clamped" | "clamped_uniform" => Ok(crate::core::curves::NurbsKnotMode::ClampedUniform),
                        "uniform" => Ok(crate::core::curves::NurbsKnotMode::Uniform),
                        "bezier" => Ok(crate::core::curves::NurbsKnotMode::Bezier),
                        other => Err(format!("{ctx}: unknown knot_mode '{other}'")),
                    })
                    .transpose()?;
                let pts = if let Some(res_v) = kw.get("resolution") {
                    let resolution = whole_count(res_v.as_num(&ctx)?, &ctx)?;
                    crate::core::curves::eval_nurbs_3d_opts(
                        &ctrl,
                        weights.as_deref(),
                        &crate::core::curves::NurbsCurveOptions {
                            degree,
                            resolution_per_span: resolution,
                            cyclic,
                            knot_mode: knot_mode_opt.unwrap_or_default(),
                            custom_knots: Vec::new(),
                        },
                    )
                } else if cyclic || knot_mode_opt.is_some() {
                    let resolution = kw
                        .get("segs")
                        .or_else(|| kw.get("segments"))
                        .map(|v| whole_count(v.as_num(&ctx)?, &ctx))
                        .transpose()?
                        .unwrap_or(12);
                    crate::core::curves::eval_nurbs_3d_opts(
                        &ctrl,
                        weights.as_deref(),
                        &crate::core::curves::NurbsCurveOptions {
                            degree,
                            resolution_per_span: resolution,
                            cyclic,
                            knot_mode: knot_mode_opt.unwrap_or_default(),
                            custom_knots: Vec::new(),
                        },
                    )
                } else {
                    let segs = whole_count(get_num_any(2, &["segs", "segments"], Some(32.0))?, &ctx)?;
                    warn_if_clamped(self.scene, "nurbs", "segs", segs, 4, 128);
                    crate::core::curves::eval_nurbs_3d(&ctrl, weights.as_deref(), degree, segs)
                }
                .map_err(|e| format!("{ctx}: {e}"))?;
                return Ok(Val::List(
                    pts.into_iter()
                        .map(|p| Val::List(vec![Val::Num(p.x), Val::Num(p.y), Val::Num(p.z)]))
                        .collect(),
                ));
            }
            "clearance" => {
                let (ma, a_name) = if let Some(v) = pos.first() {
                    (
                        v.as_mesh(&ctx)?,
                        arg_names
                            .pos
                            .first()
                            .and_then(|o| o.as_deref())
                            .unwrap_or("a"),
                    )
                } else if let Some(v) = kw.get("a") {
                    (
                        v.as_mesh(&ctx)?,
                        arg_names.kw.get("a").map(String::as_str).unwrap_or("a"),
                    )
                } else {
                    return Err(format!("{ctx}: missing part a"));
                };
                let (mb, b_name) = if let Some(v) = pos.get(1) {
                    (
                        v.as_mesh(&ctx)?,
                        arg_names
                            .pos
                            .get(1)
                            .and_then(|o| o.as_deref())
                            .unwrap_or("b"),
                    )
                } else if let Some(v) = kw.get("b") {
                    (
                        v.as_mesh(&ctx)?,
                        arg_names.kw.get("b").map(String::as_str).unwrap_or("b"),
                    )
                } else {
                    return Err(format!("{ctx}: missing part b"));
                };
                let rep = crate::core::spatial::clearance(&ma, &mb);
                self.scene.push_note(rep.summary(a_name, b_name));
                return Ok(Val::Num(rep.min_distance));
            }
            "section" => {
                let (m, part_name) = if let Some(v) = pos.first() {
                    (
                        v.as_mesh(&ctx)?,
                        arg_names
                            .pos
                            .first()
                            .and_then(|o| o.as_deref())
                            .unwrap_or("part"),
                    )
                } else if let Some(v) = kw.get("part") {
                    (
                        v.as_mesh(&ctx)?,
                        arg_names
                            .kw
                            .get("part")
                            .map(String::as_str)
                            .unwrap_or("part"),
                    )
                } else if let Some(v) = kw.get("p") {
                    (
                        v.as_mesh(&ctx)?,
                        arg_names.kw.get("p").map(String::as_str).unwrap_or("part"),
                    )
                } else {
                    return Err(format!("{ctx}: missing part"));
                };
                let z = get_num(1, "z", Some(0.0))?;
                let rep = crate::core::spatial::section_z(&m, z);
                self.scene.push_note(rep.summary(part_name));
                return Ok(Val::Num(rep.area));
            }
            "features" | "facts" => {
                let (val, part_name) = if let Some(v) = pos.first() {
                    (v, arg_names.pos.first().and_then(|o| o.as_deref()))
                } else if let Some(v) = kw.get("part") {
                    (v, arg_names.kw.get("part").map(String::as_str))
                } else if let Some(v) = kw.get("p") {
                    (v, arg_names.kw.get("p").map(String::as_str))
                } else {
                    return Err(format!("{ctx}: missing part"));
                };
                if let Some(name) = part_name {
                    if let Ok((_, rep)) = self.scene.features(Some(name)) {
                        let count = (rep.planes.len() + rep.cylinders.len()) as f64;
                        let summary = rep.summary(name, self.scene.unit);
                        self.scene.push_note(summary);
                        return Ok(Val::Num(count));
                    }
                }
                let m = val.as_mesh(&ctx)?;
                let rep = crate::core::features::extract_features(&m);
                let count = (rep.planes.len() + rep.cylinders.len()) as f64;
                self.scene
                    .push_note(rep.summary(part_name.unwrap_or("part"), self.scene.unit));
                return Ok(Val::Num(count));
            }
            "checkpoint" => {
                let tag = pos
                    .first()
                    .or_else(|| kw.get("name"))
                    .or_else(|| kw.get("tag"))
                    .ok_or(format!("{ctx}: missing tag"))?
                    .as_str(&ctx)?;
                self.scene.checkpoint(tag);
                return Ok(Val::Bool(true));
            }
            "rollback" => {
                let tag = pos
                    .first()
                    .or_else(|| kw.get("name"))
                    .or_else(|| kw.get("tag"))
                    .ok_or(format!("{ctx}: missing tag"))?
                    .as_str(&ctx)?;
                self.scene
                    .rollback(tag)
                    .map_err(|e| format!("{ctx}: {e}"))?;
                self.vars.clear();
                for (k, &v) in self.scene.scalars() {
                    self.vars.insert(k.clone(), Val::Num(v));
                }
                return Ok(Val::Bool(true));
            }
            "units" | "unit" => {
                let name = pos
                    .first()
                    .or_else(|| kw.get("unit"))
                    .or_else(|| kw.get("name"))
                    .ok_or(format!("{ctx}: missing unit name (m, cm, mm, um, in, ft)"))?
                    .as_str(&ctx)?;
                self.scene.unit =
                    crate::core::Unit::parse(name).map_err(|e| format!("{ctx}: {e}"))?;
                return Ok(Val::Bool(true));
            }
            "undo" => {
                self.scene.undo().map_err(|e| format!("{ctx}: {e}"))?;
                self.vars.clear();
                for (k, &v) in self.scene.scalars() {
                    self.vars.insert(k.clone(), Val::Num(v));
                }
                return Ok(Val::Bool(true));
            }
            "del" | "remove" => {
                let target = pos
                    .first()
                    .or_else(|| kw.get("name"))
                    .or_else(|| kw.get("tag"))
                    .ok_or(format!("{ctx}: missing part name"))?
                    .as_str(&ctx)?;
                self.scene
                    .remove_part(target)
                    .map_err(|e| format!("{ctx}: {e}"))?;
                self.vars.remove(target);
                return Ok(Val::Bool(true));
            }
            "pivot" | "smooth" | "flat" if !matches!(pos.first(), Some(Val::Mesh(_))) => {
                match name {
                    "pivot" => {
                        let v = pos.first().or_else(|| kw.get("mode")).ok_or(format!(
                            "{ctx}: missing pivot mode (\"origin\", \"center\", \"base\")"
                        ))?;
                        if kw.contains_key("at") || matches!(v, Val::List(_)) {
                            return Err(format!("{ctx}: a point pivot applies to one part: `part | pivot((x, y, z))`"));
                        }
                        self.scene.export_settings.pivot =
                            crate::core::Pivot::parse(v.as_str(&ctx)?)
                                .map_err(|e| format!("{ctx}: {e}"))?;
                    }
                    "smooth" => {
                        if kw.contains_key("weighted") || pos.len() > 1 {
                            return Err(format!("{ctx}: the scene default takes only an angle; use `part | smooth(angle, weighted)` per part"));
                        }
                        let angle = kw
                            .get("angle")
                            .or_else(|| pos.first())
                            .map(|v| v.as_num(&ctx))
                            .transpose()?
                            .unwrap_or(crate::core::mesh::DEFAULT_SMOOTH_ANGLE_DEG);
                        self.scene.export_settings.smooth_deg = Some(angle.clamp(0.0, 180.0));
                    }
                    _ => self.scene.export_settings.smooth_deg = Some(0.0),
                }
                return Ok(Val::Bool(true));
            }
            "group" => {
                let path = pos
                    .first()
                    .or_else(|| kw.get("path"))
                    .or_else(|| kw.get("name"))
                    .ok_or(format!(
                        "{ctx}: missing group path (e.g. group(\"pavilion/drum\", [\"a\", \"b\"]))"
                    ))?
                    .as_str(&ctx)?
                    .to_string();
                let parts_val = kw
                    .get("parts")
                    .or_else(|| kw.get("children"))
                    .or_else(|| pos.get(1))
                    .ok_or(format!("{ctx}: missing parts list (e.g. [\"a\", \"b\"])"))?;
                let mut count = 0usize;
                match parts_val {
                    Val::Str(s) => {
                        self.scene
                            .set_part_group(s, &path)
                            .map_err(|e| format!("{ctx}: {e}"))?;
                        count += 1;
                    }
                    Val::List(items) => {
                        for it in items {
                            let pname = it.as_str(&ctx)?;
                            self.scene
                                .set_part_group(pname, &path)
                                .map_err(|e| format!("{ctx}: {e}"))?;
                            count += 1;
                        }
                    }
                    _ => {
                        return Err(format!(
                            "{ctx}: parts must be a part name string or list of part name strings"
                        ))
                    }
                }
                return Ok(Val::Num(count as f64));
            }
            "inst" | "instance" => {
                let proto = kw
                    .get("part")
                    .or_else(|| kw.get("mesh"))
                    .or_else(|| kw.get("proto"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing prototype mesh"))?
                    .as_mesh(&ctx)?;
                let at_val = kw
                    .get("at")
                    .or_else(|| kw.get("pos"))
                    .or_else(|| pos.get(1))
                    .ok_or(format!("{ctx}: missing at=(x,y,z) or at=[(x,y,z), ...]"))?;
                let positions: Vec<Vec3> = if let Ok(v) = at_val.as_vec3(&ctx) {
                    vec![v]
                } else {
                    at_val.as_vec3_list(&ctx)?
                };
                let n = positions.len();
                if n == 0 {
                    return Err(format!("{ctx}: at list must not be empty"));
                }
                let rots: Vec<Vec3> = if let Some(rv) = kw
                    .get("rot")
                    .or_else(|| kw.get("rotate"))
                    .or_else(|| pos.get(2))
                {
                    if let Ok(v) = rv.as_vec3(&ctx) {
                        vec![v; n]
                    } else {
                        let list = rv.as_vec3_list(&ctx)?;
                        if list.len() == 1 {
                            vec![list[0]; n]
                        } else if list.len() == n {
                            list
                        } else {
                            return Err(format!(
                                "{ctx}: rot list length ({}) must match at length ({n})",
                                list.len()
                            ));
                        }
                    }
                } else {
                    vec![Vec3::ZERO; n]
                };
                let parse_scale_item = |v: &Val| -> Result<Vec3, String> {
                    if let Ok(s) = v.as_num(&ctx) {
                        if !s.is_finite() || s <= 1e-9 {
                            return Err(format!("{ctx}: scale must be positive (got {s})"));
                        }
                        Ok(Vec3::splat(s))
                    } else {
                        let sv = v.as_vec3(&ctx)?;
                        if sv.x <= 1e-9 || sv.y <= 1e-9 || sv.z <= 1e-9 {
                            return Err(format!("{ctx}: scale components must be positive"));
                        }
                        Ok(sv)
                    }
                };
                let scales: Vec<Vec3> = if let Some(sv) = kw.get("scale").or_else(|| pos.get(3)) {
                    if let Ok(one) = parse_scale_item(sv) {
                        vec![one; n]
                    } else if let Val::List(items) = sv {
                        let mut out = Vec::with_capacity(items.len());
                        for it in items {
                            out.push(parse_scale_item(it)?);
                        }
                        if out.len() == 1 {
                            vec![out[0]; n]
                        } else if out.len() == n {
                            out
                        } else {
                            return Err(format!(
                                "{ctx}: scale list length ({}) must match at length ({n})",
                                out.len()
                            ));
                        }
                    } else {
                        return Err(format!("{ctx}: invalid scale value"));
                    }
                } else {
                    vec![Vec3::new(1.0, 1.0, 1.0); n]
                };
                let grp = kw
                    .get("group")
                    .or_else(|| kw.get("parent"))
                    .map(|v| v.as_str(&ctx).map(str::to_string))
                    .transpose()?;
                let default_name = arg_names
                    .pos
                    .first()
                    .and_then(|o| o.as_deref())
                    .or_else(|| arg_names.kw.get("part").map(String::as_str))
                    .or_else(|| arg_names.kw.get("proto").map(String::as_str))
                    .map(|s| s.trim_start_matches('_'))
                    .filter(|s| !s.is_empty())
                    .unwrap_or("inst");
                let inst_name = kw
                    .get("name")
                    .map(|v| v.as_str(&ctx))
                    .transpose()?
                    .unwrap_or(default_name)
                    .to_string();
                let transforms: Vec<crate::core::instancing::Trs> = (0..n)
                    .map(|i| {
                        crate::core::instancing::Trs::from_translation_rot_deg_scale(
                            positions[i],
                            rots[i],
                            scales[i],
                        )
                    })
                    .collect();
                let added = self
                    .scene
                    .add_instances(inst_name, proto, transforms, grp)
                    .map_err(|e| self.map_scene_err(&ctx, e))?;
                return Ok(Val::Num(added as f64));
            }
            "add" | "union" | "cut" | "sub" | "diff" | "intersect" | "bevel" | "shell"
            | "extrude" | "inset" | "subsurf" | "subdiv" | "move" | "translate" | "rot"
            | "rotate" | "scale" | "align_z0" | "align" | "on" | "place_on" | "mirror"
            | "pattern_linear" | "pattern_radial" | "array" | "radial" | "mat" | "material"
            | "color" | "decimate" | "lod" | "smooth" | "flat" | "solidify" | "deform"
            | "unwrap" | "uv" | "vcolor" | "bake_color" | "remesh" | "bisect" | "pivot"
            | "repair" | "bridge" => {
                if pos.is_empty() {
                    return Err(format!("{ctx}: requires target mesh as first argument (or use `mesh | {name}(...)`)"));
                }
                let mut rest = pos;
                let first = rest.remove(0);
                let was_list = matches!(first, Val::List(_));
                let base = self.mesh_or_union(first, &ctx)?;
                if was_list && rest.is_empty() && kw.is_empty() && matches!(name, "add" | "union") {
                    return Ok(Val::Mesh(base));
                }
                let out = self.apply_pipe_op(base, name, rest, kw, line)?;
                return Ok(Val::Mesh(out));
            }
            _ => {}
        }

        let op_id = self.scene.next_op();
        let mut mesh = match name {
            "box" => {
                let sx = get_num_any(0, &["sx", "x", "w", "width"], None)?;
                let sy = get_num_any(1, &["sy", "y", "d", "depth"], Some(sx))?;
                let sz = get_num_any(2, &["sz", "z", "h", "height"], Some(sy))?;
                if !sx.is_finite()
                    || !sy.is_finite()
                    || !sz.is_finite()
                    || sx <= 1e-9
                    || sy <= 1e-9
                    || sz <= 1e-9
                {
                    return Err(format!(
                        "{ctx}: box requires positive dimensions (sx={sx}, sy={sy}, sz={sz})"
                    ));
                }
                crate::core::primitives::make_box(sx, sy, sz, op_id)
            }
            "cyl" | "cylinder" | "prism" => {
                let r = get_num_any(0, &["r", "radius"], None)?;
                let h = get_num_any(1, &["h", "height", "len", "length"], None)?;
                if !r.is_finite() || !h.is_finite() || r <= 1e-9 || h <= 1e-9 {
                    return Err(format!(
                        "{ctx}: cyl requires positive radius and height (r={r}, h={h})"
                    ));
                }
                let segs = whole_count(
                    get_num_any(2, &["segs", "segments", "sides"], Some(32.0))?,
                    &ctx,
                )?;
                warn_if_clamped(self.scene, "cyl", "segs", segs, 3, 128);
                let mut m = crate::core::primitives::make_cylinder(r, h, segs, op_id);
                orient_along_axis(&mut m, kw.get("axis").or_else(|| pos.get(3)), &ctx)?;
                m
            }
            "cone" | "frustum" => {
                let r0 = get_num_any(0, &["r0", "r_bot", "r_bottom"], None)?;
                let r1 = get_num_any(1, &["r1", "r_top"], None)?;
                let h = get_num_any(2, &["h", "height"], None)?;
                if !h.is_finite()
                    || h <= 1e-9
                    || !r0.is_finite()
                    || !r1.is_finite()
                    || r0 < 0.0
                    || r1 < 0.0
                    || r0.max(r1) <= 1e-9
                {
                    return Err(format!("{ctx}: cone requires positive height and at least one positive radius (r0={r0}, r1={r1}, h={h})"));
                }
                let segs = whole_count(get_num_any(3, &["segs", "segments"], Some(32.0))?, &ctx)?;
                warn_if_clamped(self.scene, "cone", "segs", segs, 3, 128);
                let mut m = crate::core::primitives::make_cone(r0, r1, h, segs, op_id);
                orient_along_axis(&mut m, kw.get("axis"), &ctx)?;
                m
            }
            "sphere" => {
                let r = get_num_any(0, &["r", "radius"], None)?;
                if !r.is_finite() || r <= 1e-9 {
                    return Err(format!("{ctx}: sphere requires positive radius (r={r})"));
                }
                let segs = whole_count(get_num_any(1, &["segs", "segments"], Some(32.0))?, &ctx)?;
                warn_if_clamped(self.scene, "sphere", "segs", segs, 4, 96);
                let rings = match kw.get("rings") {
                    Some(v) => {
                        let n = whole_count(v.as_num(&ctx)?, &ctx)?;
                        warn_if_clamped(self.scene, "sphere", "rings", n, 3, 48);
                        n.clamp(3, 48)
                    }
                    None => (segs / 2).max(12),
                };
                crate::core::primitives::make_sphere(r, segs, rings, op_id)
            }
            "head_base_mesh" | "head" => {
                let mut p = crate::core::primitives::HeadBaseMeshParams::default();
                p.scale = get_num_any(0, &["scale", "s"], Some(1.0))?;
                if let Some(v) = kw.get("male") {
                    p.male = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("jaw_width") {
                    p.jaw_width = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("chin_proj") {
                    p.chin_proj = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("cheek_width") {
                    p.cheek_width = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("brow_prominence") {
                    p.brow_prominence = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("nose_length") {
                    p.nose_length = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("nose_width") {
                    p.nose_width = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("nose_proj") {
                    p.nose_proj = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("eye_spacing") {
                    p.eye_spacing = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("eye_depth") {
                    p.eye_depth = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("lip_fullness") {
                    p.lip_fullness = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("mouth_width") {
                    p.mouth_width = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("neck_width") {
                    p.neck_width = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("ear_size") {
                    p.ear_size = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("smile") {
                    p.smile = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("eyes_closed") {
                    p.eyes_closed = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("chin_square") {
                    p.chin_square = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("cheek_hollow") {
                    p.cheek_hollow = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("subsurf") {
                    p.subsurf_levels = whole_count(v.as_num(&ctx)?, &ctx)?.min(2);
                }
                crate::core::primitives::make_head_base_mesh(&p, op_id)?
            }
            "head_hair" => {
                let target = pos
                    .first()
                    .or_else(|| kw.get("head"))
                    .ok_or_else(|| format!("{ctx}: head_hair requires head mesh argument"))?
                    .as_mesh(&ctx)?;
                let style = kw
                    .get("style")
                    .map(|v| v.as_str(&ctx))
                    .transpose()?
                    .map(|s| s.trim().to_ascii_lowercase());
                if matches!(style.as_deref(), Some("short" | "cc0")) {
                    let subsurf = kw
                        .get("subsurf")
                        .map(|v| v.as_num(&ctx))
                        .transpose()?
                        .map(|n| whole_count(n, &ctx).map(|c| c.min(2)))
                        .transpose()?
                        .unwrap_or(1);
                    crate::core::primitives::make_head_hair_cc0_short(&target, subsurf, op_id)?
                } else {
                    let part = kw
                        .get("part")
                        .or_else(|| pos.get(1))
                        .map(|v| v.as_num(&ctx))
                        .transpose()?
                        .unwrap_or(0.35);
                    crate::core::primitives::make_head_hair_strands(&target, part, op_id)?
                }
            }
            "head_brows" => {
                let target = pos
                    .first()
                    .or_else(|| kw.get("head"))
                    .ok_or_else(|| format!("{ctx}: head_brows requires head mesh argument"))?
                    .as_mesh(&ctx)?;
                crate::core::primitives::make_head_brows(&target, op_id)?
            }
            "head_eyes" => {
                let target = pos
                    .first()
                    .or_else(|| kw.get("head"))
                    .ok_or_else(|| format!("{ctx}: head_eyes requires head mesh argument"))?
                    .as_mesh(&ctx)?;
                crate::core::primitives::make_head_eyes(&target, op_id)?
            }
            "head_hair_groom" => {
                let target = pos
                    .first()
                    .or_else(|| kw.get("head"))
                    .ok_or_else(|| format!("{ctx}: head_hair_groom requires head mesh argument"))?
                    .as_mesh(&ctx)?;
                let mut gp = crate::core::primitives::HeadHairGroomParams::default();
                if let Some(v) = kw.get("style") {
                    gp.style = crate::core::primitives::HairGroomStyle::parse(&v.as_str(&ctx)?)?;
                }
                if let Some(v) = kw.get("part") {
                    gp.part_x = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("volume") {
                    gp.volume = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("wave_amp") {
                    gp.wave_amp = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("wave_freq") {
                    gp.wave_freq = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("clumps") {
                    gp.clump_count = whole_count(v.as_num(&ctx)?, &ctx)?;
                }
                if let Some(v) = kw.get("strands") {
                    gp.strands_per_clump = whole_count(v.as_num(&ctx)?, &ctx)?;
                }
                if let Some(v) = kw.get("groove") {
                    gp.groove_depth = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("hero_lock") {
                    gp.hero_lock = crate::core::primitives::HeroLockStyle::parse(&v.as_str(&ctx)?)?;
                }
                crate::core::primitives::make_head_hair_groom(&target, &gp, op_id)?
            }
            "head_sculpt" => {
                let target = pos
                    .first()
                    .or_else(|| kw.get("head"))
                    .ok_or_else(|| format!("{ctx}: head_sculpt requires head mesh argument"))?
                    .as_mesh(&ctx)?;
                let op_s = kw
                    .get("op")
                    .or_else(|| pos.get(1))
                    .map(|v| v.as_str(&ctx))
                    .transpose()?
                    .unwrap_or_else(|| "inflate".into());
                let zone_s = kw
                    .get("zone")
                    .or_else(|| pos.get(2))
                    .map(|v| v.as_str(&ctx))
                    .transpose()?
                    .unwrap_or_else(|| "brow_ridge".into());
                let amount = kw
                    .get("amount")
                    .or_else(|| pos.get(3))
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.004);
                let sharpness = kw
                    .get("sharpness")
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(1.0);
                let layer = crate::core::primitives::HeadSculptLayer {
                    op: crate::core::primitives::HeadSculptOp::parse(&op_s)?,
                    zone: crate::core::primitives::HeadZone::parse(&zone_s)?,
                    amount,
                    sharpness,
                };
                crate::core::primitives::apply_head_sculpt_layer(&target, &layer, op_id)?
            }
            "head_bust_trim" => {
                let target = pos
                    .first()
                    .or_else(|| kw.get("head"))
                    .ok_or_else(|| format!("{ctx}: head_bust_trim requires head mesh argument"))?
                    .as_mesh(&ctx)?;
                let cut_frac = kw
                    .get("cut")
                    .or_else(|| pos.get(1))
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.145);
                crate::core::primitives::trim_head_bust_base(&target, cut_frac, op_id)?
            }
            "human_base_mesh" | "human" => {
                let mut p = crate::core::primitives::HumanBaseMeshParams::default();
                p.height = get_num_any(0, &["height", "h"], Some(1.70))?;
                if let Some(v) = kw.get("shoulder_width") {
                    p.shoulder_width = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("waist_width") {
                    p.waist_width = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("hip_width") {
                    p.hip_width = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("chest_depth") {
                    p.chest_depth = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("limb_thickness") {
                    p.limb_thickness = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("head_scale") {
                    p.head_scale = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("subsurf") {
                    p.subsurf_levels = whole_count(v.as_num(&ctx)?, &ctx)?.min(2);
                }
                crate::core::primitives::make_human_base_mesh(&p, op_id)?
            }
            "hair_lock" => {
                let pts = kw
                    .get("points")
                    .or_else(|| kw.get("pts"))
                    .or_else(|| kw.get("curve"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: hair_lock requires points list"))?
                    .as_vec3_list(&ctx)?;
                let mut p = crate::core::primitives::HairLockParams {
                    points: pts,
                    ..crate::core::primitives::HairLockParams::default()
                };
                if let Some(v) = kw.get("width").or_else(|| kw.get("w")).or_else(|| pos.get(1)) {
                    p.width = v.as_num(&ctx)?;
                }
                if let Some(v) = kw
                    .get("thickness")
                    .or_else(|| kw.get("t"))
                    .or_else(|| pos.get(2))
                {
                    p.thickness = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("taper") {
                    p.taper = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("segs").or_else(|| kw.get("segments")) {
                    p.segs = whole_count(v.as_num(&ctx)?, &ctx)?.clamp(4, 64);
                }
                if let Some(v) = kw.get("flutes") {
                    p.flutes = whole_count(v.as_num(&ctx)?, &ctx)?.min(6);
                }
                if let Some(v) = kw.get("groove") {
                    p.groove = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("twist").or_else(|| kw.get("twist_deg")) {
                    p.twist_deg = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("out_dir").or_else(|| kw.get("normal")) {
                    p.out_dir = Some(v.as_vec3(&ctx)?);
                }
                crate::core::primitives::make_hair_lock(&p, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?
            }
            "garment_fit" => {
                let body_val = kw
                    .get("body")
                    .or_else(|| kw.get("target"))
                    .or_else(|| kw.get("mesh"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: garment_fit requires body mesh"))?;
                let body = body_val.as_mesh(&ctx)?;
                let region_str = kw
                    .get("region")
                    .or_else(|| kw.get("kind"))
                    .or_else(|| pos.get(1))
                    .map(|v| v.as_str(&ctx))
                    .transpose()?
                    .unwrap_or("shirt");
                let mut p = crate::core::primitives::GarmentFitParams {
                    region: crate::core::primitives::GarmentRegion::parse(region_str)
                        .map_err(|e| format!("{ctx}: {e}"))?,
                    ..crate::core::primitives::GarmentFitParams::default()
                };
                if let Some(v) = kw.get("ease").or_else(|| pos.get(2)) {
                    p.ease = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("thickness").or_else(|| kw.get("t")) {
                    p.thickness = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("flare") {
                    p.flare = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("hem") {
                    p.hem = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("z_min").or_else(|| kw.get("z_min_frac")) {
                    p.z_min_frac = Some(v.as_num(&ctx)?);
                }
                if let Some(v) = kw.get("z_max").or_else(|| kw.get("z_max_frac")) {
                    p.z_max_frac = Some(v.as_num(&ctx)?);
                }
                if let Some(v) = kw.get("arm_reach").or_else(|| kw.get("sleeve")) {
                    p.arm_reach = Some(v.as_num(&ctx)?);
                }
                if let Some(v) = kw.get("smooth").or_else(|| kw.get("smooth_iters")) {
                    p.smooth_iters = whole_count(v.as_num(&ctx)?, &ctx)?.min(8);
                }
                crate::core::primitives::make_garment_fit(&body, &p, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?
            }
            "torus" => {
                let maj = get_num_any(0, &["R", "major"], None)?;
                let min = get_num_any(1, &["r", "minor"], None)?;
                if !maj.is_finite() || !min.is_finite() || maj <= 1e-9 || min <= 1e-9 {
                    return Err(format!(
                        "{ctx}: torus requires positive major and minor radii (R={maj}, r={min})"
                    ));
                }
                let segs = whole_count(get_num_any(2, &["segs", "segments"], Some(32.0))?, &ctx)?;
                warn_if_clamped(self.scene, "torus", "segs", segs, 3, 96);
                let rings = match kw.get("rings") {
                    Some(v) => {
                        let n = whole_count(v.as_num(&ctx)?, &ctx)?;
                        warn_if_clamped(self.scene, "torus", "rings", n, 3, 48);
                        n
                    }
                    None => (segs / 2).max(12),
                };
                crate::core::primitives::make_torus(maj, min, segs, rings, op_id)
            }
            "revolve" => {
                let prof_val = kw
                    .get("profile")
                    .or_else(|| kw.get("points"))
                    .or_else(|| kw.get("pts"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing profile list"))?;
                let prof = prof_val.as_vec2_list(&ctx)?;
                let segs = whole_count(get_num_any(1, &["segs", "segments"], Some(32.0))?, &ctx)?;
                warn_if_clamped(self.scene, "revolve", "segs", segs, 3, 128);
                crate::core::primitives::make_revolve(&prof, segs, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?
            }
            "arc_tube" => {
                let center = if let Some(v) = kw
                    .get("center")
                    .or_else(|| kw.get("at"))
                    .or_else(|| pos.first())
                {
                    v.as_vec3(&ctx)?
                } else {
                    Vec3::ZERO
                };
                let rx = get_num_any(1, &["rx", "r_x"], None)?;
                let rz = get_num_any(2, &["rz", "r_z"], Some(rx))?;
                let start = get_num_any(3, &["start", "start_deg", "a0"], Some(-90.0))?;
                let end = get_num_any(4, &["end", "end_deg", "a1"], Some(90.0))?;
                let r = get_num_any(5, &["r", "tube_r", "radius"], Some(0.08))?;
                let segs = whole_count(
                    get_num_any(6, &["segs", "segments", "arc_segs"], Some(16.0))?,
                    &ctx,
                )?;
                warn_if_clamped(self.scene, "arc_tube", "segs", segs, 4, 128);
                crate::core::primitives::make_arc_tube(
                    center, rx, rz, start, end, r, segs, 12, op_id,
                )
                .map_err(|e| format!("{ctx}: {e}"))?
            }
            "tube" => {
                let pts = kw
                    .get("points")
                    .or_else(|| kw.get("pts"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing points"))?
                    .as_vec3_list(&ctx)?;
                let r = get_num_any(1, &["r", "radius"], Some(0.08))?;
                let segs = whole_count(get_num_any(2, &["segs", "segments"], Some(12.0))?, &ctx)?;
                warn_if_clamped(self.scene, "tube", "segs", segs, 6, 64);
                let closed = kw
                    .get("closed")
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                crate::core::primitives::make_tube(&pts, r, segs, closed, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?
            }
            "extrude2d" => {
                let pts = kw
                    .get("points")
                    .or_else(|| kw.get("pts"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing points"))?
                    .as_vec2_list(&ctx)?;
                let z0 = get_num(1, "z0", Some(0.0))?;
                let z1 = get_num(2, "z1", Some(1.0))?;
                if let Some(holes_v) = kw.get("holes") {
                    let mut holes: Vec<Vec<(f64, f64)>> = Vec::new();
                    if let Val::List(items) = holes_v {
                        for h in items {
                            holes.push(h.as_vec2_list(&ctx)?);
                        }
                    } else {
                        return Err(format!("{ctx}: holes must be list of 2D polygons"));
                    }
                    crate::core::curves::make_extrude_2d_with_holes(&pts, &holes, z0, z1, op_id)
                        .map_err(|e| format!("{ctx}: {e}"))?
                } else {
                    crate::core::primitives::make_extrude_2d(&pts, z0, z1, op_id)
                        .map_err(|e| format!("{ctx}: {e}"))?
                }
            }
            "pipe" | "hollow_cyl" => {
                let r_out = get_num_any(0, &["r_out", "ro", "outer", "r"], None)?;
                let r_in = get_num_any(1, &["r_in", "ri", "inner"], None)?;
                let h = get_num_any(2, &["h", "height", "len", "length"], None)?;
                let segs = whole_count(get_num_any(3, &["segs", "segments"], Some(32.0))?, &ctx)?;
                warn_if_clamped(self.scene, "pipe", "segs", segs, 3, 128);
                let mut m = crate::core::primitives::make_pipe(r_out, r_in, h, segs, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?;
                orient_along_axis(&mut m, kw.get("axis").or_else(|| pos.get(4)), &ctx)?;
                m
            }
            "loft" => {
                let secs_val = kw
                    .get("sections")
                    .or_else(|| kw.get("profiles"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing sections [(z, [(x,y),...]), ...]"))?;
                let mut sections: Vec<(f64, Vec<(f64, f64)>)> = Vec::new();
                if let Val::List(items) = secs_val {
                    for it in items {
                        if let Val::List(pair) = it {
                            if pair.len() == 2 {
                                let z = pair[0].as_num(&ctx)?;
                                let poly = pair[1].as_vec2_list(&ctx)?;
                                sections.push((z, poly));
                                continue;
                            }
                        }
                        return Err(format!(
                            "{ctx}: each loft section must be (z, [(x,y), ...])"
                        ));
                    }
                } else {
                    return Err(format!("{ctx}: sections must be a list"));
                }
                let segs = whole_count(get_num_any(1, &["segs", "segments"], Some(24.0))?, &ctx)?;
                let thickness = get_num_any(2, &["thickness", "t", "wall"], Some(0.0))?;
                let align = kw
                    .get("align")
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(true);
                let smooth = kw
                    .get("smooth")
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                let explicit_v_segs = kw
                    .get("v_segs")
                    .map(|v| v.as_num(&ctx))
                    .transpose()?;
                let v_segs = whole_count(
                    explicit_v_segs.unwrap_or(if smooth { 4.0 } else { 1.0 }),
                    &ctx,
                )?;
                warn_if_clamped(self.scene, "loft", "segs", segs, 8, 128);
                if smooth || v_segs > 1 {
                    crate::core::primitives::make_loft_smooth(
                        &sections,
                        segs,
                        v_segs.max(2),
                        thickness,
                        align,
                        op_id,
                    )
                    .map_err(|e| format!("{ctx}: {e}"))?
                } else if explicit_v_segs.is_some() && v_segs == 1 {
                    crate::core::primitives::make_loft_exact(
                        &sections,
                        segs,
                        thickness,
                        align,
                        op_id,
                    )
                    .map_err(|e| format!("{ctx}: {e}"))?
                } else {
                    let (m, warn) = crate::core::primitives::make_loft_ext_with_budget(
                        &sections,
                        segs,
                        thickness,
                        align,
                        op_id,
                        self.scene.max_faces_per_part,
                    )
                    .map_err(|e| format!("{ctx}: {e}"))?;
                    if let Some(w) = warn {
                        self.scene.eval_warnings.push(w);
                    }
                    m
                }
            }
            "sheet" => {
                let rows_val = kw
                    .get("rows")
                    .or_else(|| kw.get("grid"))
                    .or_else(|| kw.get("points"))
                    .or_else(|| kw.get("pts"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing 3D point grid [[(x,y,z),...], ...]"))?;
                let mut grid: Vec<Vec<Vec3>> = Vec::new();
                if let Val::List(row_vals) = rows_val {
                    for rv in row_vals {
                        grid.push(rv.as_vec3_list(&ctx)?);
                    }
                } else {
                    return Err(format!("{ctx}: rows must be a list of 3D point lists"));
                }
                let thickness = get_num_any(1, &["thickness", "t", "wall"], Some(0.02))?;
                let wrap_u = kw
                    .get("wrap_u")
                    .or_else(|| kw.get("closed"))
                    .or_else(|| pos.get(2))
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                let smooth = kw
                    .get("smooth")
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                let subdiv = whole_count(
                    kw.get("subdiv")
                        .map(|v| v.as_num(&ctx))
                        .transpose()?
                        .unwrap_or(if smooth { 3.0 } else { 1.0 }),
                    &ctx,
                )?;
                if smooth || subdiv > 1 {
                    crate::core::primitives::make_sheet_smooth(
                        &grid,
                        subdiv.max(2),
                        thickness,
                        wrap_u,
                        op_id,
                    )
                    .map_err(|e| format!("{ctx}: {e}"))?
                } else {
                    let (m, warn) = crate::core::primitives::make_sheet_with_budget(
                        &grid,
                        thickness,
                        wrap_u,
                        op_id,
                        self.scene.max_faces_per_part,
                    )
                    .map_err(|e| format!("{ctx}: {e}"))?;
                    if let Some(w) = warn {
                        self.scene.eval_warnings.push(w);
                    }
                    m
                }
            }
            "thread" | "helix" => {
                let r_min = get_num_any(0, &["r_minor", "r_min", "r_in", "r0", "r"], None)?;
                let r_maj =
                    get_num_any(1, &["r_major", "r_maj", "r_out", "r1"], Some(r_min * 1.15))?;
                let pitch = get_num_any(2, &["pitch", "p"], Some(r_min * 0.3))?;
                let turns = get_num_any(3, &["turns", "n"], Some(4.0))?;
                let segs = whole_count(get_num_any(4, &["segs", "segments"], Some(28.0))?, &ctx)?;
                warn_if_clamped(self.scene, "thread", "segs", segs, 12, 96);
                if turns.is_finite()
                    && turns * crate::core::primitives::THREAD_RINGS_PER_PITCH as f64
                        > crate::core::primitives::THREAD_MAX_RINGS as f64
                {
                    let per = crate::core::primitives::THREAD_MAX_RINGS as f64 / turns;
                    self.scene.push_warning(format!(
                        "thread: turns={turns} exceeds full resolution ({} turns); only {per:.1} rings per pitch, the profile is under-sampled: stack shorter thread() segments",
                        crate::core::primitives::THREAD_MAX_RINGS / crate::core::primitives::THREAD_RINGS_PER_PITCH
                    ));
                }
                crate::core::primitives::make_thread(r_min, r_maj, pitch, turns, segs, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?
            }
            "sweep" => {
                let path = kw
                    .get("path")
                    .or_else(|| pos.get(1))
                    .ok_or(format!("{ctx}: missing 3D path"))?
                    .as_vec3_list(&ctx)?;
                let closed = kw
                    .get("closed")
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                let twist_deg = kw
                    .get("twist")
                    .or_else(|| kw.get("twist_deg"))
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.0);

                if let Some(profs_val) = kw.get("profiles") {
                    let items = match profs_val {
                        Val::List(v) => v,
                        _ => {
                            return Err(format!(
                                "{ctx}: 'profiles' must be a list of 2D point lists"
                            ))
                        }
                    };
                    if items.len() < 2 {
                        return Err(format!(
                            "{ctx}: 'profiles' requires >= 2 2D profile stations"
                        ));
                    }
                    let denom = (items.len() - 1) as f64;
                    let mut key_profiles = Vec::with_capacity(items.len());
                    for (idx, item) in items.iter().enumerate() {
                        let pts = item.as_vec2_list(&ctx)?;
                        key_profiles.push((idx as f64 / denom, pts));
                    }
                    crate::core::sweep::make_variable_profile_sweep(
                        &key_profiles,
                        &path,
                        twist_deg,
                        closed,
                        op_id,
                    )
                    .map_err(|e| format!("{ctx}: {e}"))?
                } else {
                    let prof = kw
                        .get("profile")
                        .or_else(|| pos.first())
                        .ok_or(format!("{ctx}: missing 2D profile"))?
                        .as_vec2_list(&ctx)?;
                    if let Some(scales_val) = kw.get("scales").or_else(|| kw.get("taper_curve")) {
                        let items = match scales_val {
                            Val::List(v) => v,
                            _ => {
                                return Err(format!(
                                    "{ctx}: 'scales' must be a list of numbers or (u, scale) pairs"
                                ))
                            }
                        };
                        if items.len() < 2 {
                            return Err(format!("{ctx}: 'scales' requires >= 2 entries"));
                        }
                        let mut scale_keys = Vec::with_capacity(items.len());
                        let denom = (items.len() - 1) as f64;
                        for (idx, item) in items.iter().enumerate() {
                            match item {
                                Val::Num(sc) => scale_keys.push((idx as f64 / denom, *sc)),
                                Val::List(v) if v.len() == 2 => {
                                    scale_keys.push((v[0].as_num(&ctx)?, v[1].as_num(&ctx)?));
                                }
                                _ => {
                                    return Err(format!(
                                        "{ctx}: each 'scales' entry must be a number or (u, scale) pair"
                                    ));
                                }
                            }
                        }
                        crate::core::sweep::make_tapered_curve_sweep(
                            &prof,
                            &path,
                            &scale_keys,
                            twist_deg,
                            closed,
                            op_id,
                        )
                        .map_err(|e| format!("{ctx}: {e}"))?
                    } else {
                        let scale_end = kw
                            .get("scale_end")
                            .or_else(|| kw.get("taper"))
                            .map(|v| v.as_num(&ctx))
                            .transpose()?
                            .unwrap_or(1.0);
                        if (scale_end - 1.0).abs() > 1e-6 || twist_deg.abs() > 1e-6 {
                            crate::core::curves::make_sweep_advanced(
                                &prof, &path, scale_end, twist_deg, closed, op_id,
                            )
                            .map_err(|e| format!("{ctx}: {e}"))?
                        } else {
                            crate::core::primitives::make_sweep(&prof, &path, closed, op_id)
                                .map_err(|e| format!("{ctx}: {e}"))?
                        }
                    }
                }
            }
            "text3d" | "text" => {
                let txt = kw
                    .get("text")
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing text string"))?
                    .as_str(&ctx)?;
                let h = get_num_any(1, &["size", "h", "height"], Some(0.5))?;
                let d = get_num_any(2, &["depth", "d", "t"], Some(0.1))?;
                crate::core::primitives::make_text_3d(txt, h, d, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?
            }
            "gear" => {
                let teeth = whole_count(get_num_any(0, &["teeth", "z", "n"], None)?, &ctx)?;
                let module = get_num_any(1, &["module", "m"], Some(1.0))?;
                let h = get_num_any(2, &["h", "height"], Some(1.0))?;
                let pa = get_num_any(3, &["pressure_angle", "pa"], Some(20.0))?;
                let bore = get_num_any(4, &["bore", "bore_r"], Some(0.0))?;
                crate::core::primitives::make_gear(teeth, module, h, pa, bore, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))?
            }
            "load_scene" | "load_solid" => {
                let path = kw
                    .get("path")
                    .or_else(|| pos.first())
                    .ok_or_else(|| format!("{ctx}: missing GLB path or asset"))?
                    .as_str(&ctx)?;
                let yup = kw
                    .get("yup")
                    .or_else(|| pos.get(1))
                    .map(|value| value.as_bool(&ctx))
                    .transpose()?;
                let parts = self
                    .scene
                    .load_glb_parts(path, yup)
                    .map_err(|e| format!("{ctx}: {e}"))?;
                if name == "load_solid" {
                    crate::core::import::union_glb_parts(parts)
                        .map_err(|e| format!("{ctx}: {e}"))?
                } else {
                    let tx = self.scene.begin_transaction();
                    for (part, mesh) in parts {
                        if let Err(err) = self.scene.set_part(part.clone(), mesh) {
                            self.scene.abort_transaction(tx);
                            return Err(self.map_scene_err(&ctx, err));
                        }
                        self.vars.remove(&part);
                    }
                    return Ok(Val::Bool(true));
                }
            }
            "load" | "import" => {
                let path_or_key = kw
                    .get("path")
                    .or_else(|| kw.get("file"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing path/asset string"))?
                    .as_str(&ctx)?;
                let yup = kw
                    .get("yup")
                    .or_else(|| pos.get(1))
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?;
                self.scene
                    .load_asset_mesh_with_opts(path_or_key, yup)
                    .map_err(|e| format!("{ctx}: {e}"))?
            }
            _ => {
                let mut known: Vec<&str> = CALL_NAMES.to_vec();
                known.extend_from_slice(PIPE_OP_NAMES);
                return Err(format!(
                    "{ctx}: unknown function '{name}'{}",
                    unknown_name_hint(name, &known)
                ));
            }
        };

        if let Some(rot) = kw.get("rot").or_else(|| kw.get("rotate")) {
            let rv = rot.as_vec3(&ctx)?;
            mesh.rotate_deg(rv.x, rv.y, rv.z);
        }
        if name != "arc_tube" {
            if let Some(at) = kw.get("at").or_else(|| kw.get("center")) {
                let pts = at.as_vec3_list(&ctx)?;
                if pts.len() > MAX_BATCH_POINTS {
                    return Err(format!(
                        "{ctx}: at=[...] count {} exceeds limit ({MAX_BATCH_POINTS})",
                        pts.len()
                    ));
                }
                if pts.len() == 1 {
                    mesh.translate(pts[0]);
                } else if pts.len() > 1 {
                    let base = mesh;
                    let base_bb = base.aabb();
                    let mut combined = PolyMesh::new();
                    let mut inst_bbs: Vec<Aabb> = Vec::with_capacity(pts.len());
                    for p in pts {
                        let mut inst = base.clone();
                        inst.translate(p);
                        let ibb = if base_bb.is_valid() {
                            Aabb {
                                min: base_bb.min + p,
                                max: base_bb.max + p,
                            }
                        } else {
                            inst.aabb()
                        };
                        if combined.faces.is_empty() {
                            combined = inst;
                        } else if inst_bbs.iter().any(|b| b.overlaps(&ibb, 1e-5)) {
                            combined = crate::core::boolean::boolean_op(
                                &combined,
                                &inst,
                                BoolOp::Union,
                                None,
                                op_id,
                            )
                            .map_err(|e| format!("{ctx}: {e}"))?;
                        } else {
                            combined.append_mesh(&inst);
                        }
                        if self.scene.max_faces_per_part > 0
                            && combined.faces.len() > self.scene.max_faces_per_part
                        {
                            return Err(format!(
                                "{ctx}: at=[...] exceeded face limit ({} > {})",
                                combined.faces.len(),
                                self.scene.max_faces_per_part
                            ));
                        }
                        inst_bbs.push(ibb);
                    }
                    mesh = combined;
                }
            }
        }
        if name != "extrude2d" {
            if let Some(z0v) = kw.get("z0") {
                let z0 = z0v.as_num(&ctx)?;
                let bb = mesh.aabb();
                if bb.is_valid() {
                    mesh.translate(Vec3::new(0.0, 0.0, z0 - bb.min.z));
                }
            }
        }
        Ok(Val::Mesh(mesh))
    }
}
