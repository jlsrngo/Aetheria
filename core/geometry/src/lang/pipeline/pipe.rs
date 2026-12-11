//! Mesh pipeline operator evaluation dispatch.
use super::prelude::*;
use super::*;

impl<'a> Parser<'a> {
    /// A mesh, or a list of meshes taken as their boolean union, so
    /// `[cyl(...) for i in range(n)] | flat()` and `add([a, b])` work.
    pub(crate) fn mesh_or_union(&mut self, v: Val, ctx: &str) -> Result<PolyMesh, String> {
        match v {
            Val::List(items) => {
                let mut meshes = mesh_list(items, ctx)?;
                let first = meshes.remove(0);
                if meshes.is_empty() {
                    return Ok(first);
                }
                let op_id = self.scene.next_op();
                crate::core::boolean::boolean_batch(&first, &meshes, BoolOp::Union, None, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))
            }
            other => other.as_mesh(ctx),
        }
    }

    pub(crate) fn apply_pipe_op(
        &mut self,
        mesh: PolyMesh,
        op_name: &str,
        pos: Vec<Val>,
        kw: HashMap<String, Val>,
        line: usize,
    ) -> Result<PolyMesh, String> {
        self.apply_pipe_op_inner(mesh, op_name, pos, kw, line)
            .map_err(|err| attach_topic_usage_hint(op_name, err))
    }

    pub(crate) fn apply_pipe_op_inner(
        &mut self,
        mut mesh: PolyMesh,
        op_name: &str,
        pos: Vec<Val>,
        kw: HashMap<String, Val>,
        line: usize,
    ) -> Result<PolyMesh, String> {
        let ctx = format!("line {line}: | {op_name}()");
        if let Some(allowed) = allowed_pipe_kwargs(op_name) {
            check_allowed_kwargs(&kw, allowed, &ctx)?;
        }
        check_positional_count(
            pos.len(),
            max_pipe_positional(op_name),
            allowed_pipe_kwargs(op_name),
            &ctx,
        )?;
        let op_id = self.scene.next_op();
        match op_name {
            "add" | "union" | "cut" | "sub" | "diff" | "intersect" => {
                let kind = match op_name {
                    "add" | "union" => BoolOp::Union,
                    "intersect" => BoolOp::Intersect,
                    _ => BoolOp::Difference,
                };
                let operand = pos
                    .first()
                    .or_else(|| kw.get("other"))
                    .ok_or(format!("{ctx}: missing operand"))?;
                // A list operand stands for its union: add/cut take every mesh as a tool;
                // intersect keeps what lies inside any of them.
                let mut others: Vec<PolyMesh> = match operand {
                    Val::List(items) => mesh_list(items.clone(), &ctx)?,
                    v => vec![v.as_mesh(&ctx)?],
                };
                if kind == BoolOp::Intersect && others.len() > 1 {
                    let first = others.remove(0);
                    let u = crate::core::boolean::boolean_batch(
                        &first,
                        &others,
                        BoolOp::Union,
                        None,
                        op_id,
                    )
                    .map_err(|e| format!("{ctx}: {e}"))?;
                    others = vec![u];
                }
                let placements = if let Some(at) = kw.get("at") {
                    let pts = at.as_vec3_list(&ctx)?;
                    if pts.len() > MAX_BATCH_POINTS {
                        return Err(format!(
                            "{ctx}: at=[...] count {} exceeds limit ({MAX_BATCH_POINTS})",
                            pts.len()
                        ));
                    }
                    pts
                } else {
                    vec![Vec3::ZERO]
                };
                let smooth_k = kw
                    .get("smooth")
                    .or_else(|| kw.get("blend"))
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.0);
                let voxel_size = kw
                    .get("voxel_size")
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.0);
                if placements.len() * others.len() > MAX_BATCH_POINTS {
                    return Err(format!(
                        "{ctx}: {} tools x {} placements exceeds limit ({MAX_BATCH_POINTS})",
                        others.len(),
                        placements.len()
                    ));
                }
                if placements.len() * others.len() > 1 {
                    let tools: Vec<PolyMesh> = placements
                        .iter()
                        .flat_map(|&p| {
                            others.iter().map(move |o| {
                                let mut inst = o.clone();
                                if p.len_sq() > 1e-12 {
                                    inst.translate(p);
                                }
                                inst
                            })
                        })
                        .collect();
                    if smooth_k > 0.0 {
                        for inst in &tools {
                            mesh = crate::core::remesh::sdf_boolean_blend(
                                &mesh, inst, kind, smooth_k, voxel_size, op_id,
                            )
                            .map_err(|e| format!("{ctx}: {e}"))?;
                        }
                    } else {
                        mesh =
                            crate::core::boolean::boolean_batch(&mesh, &tools, kind, None, op_id)
                                .map_err(|e| format!("{ctx}: {e}"))?;
                    }
                } else if let (Some(&p), Some(o)) = (placements.first(), others.pop()) {
                    let mut inst = o;
                    if p.len_sq() > 1e-12 {
                        inst.translate(p);
                    }
                    if smooth_k > 0.0 {
                        mesh = crate::core::remesh::sdf_boolean_blend(
                            &mesh, &inst, kind, smooth_k, voxel_size, op_id,
                        )
                        .map_err(|e| format!("{ctx}: {e}"))?;
                    } else {
                        mesh = crate::core::boolean::boolean_op(&mesh, &inst, kind, None, op_id)
                            .map_err(|e| format!("{ctx}: {e}"))?;
                    }
                }
                Ok(mesh)
            }
            "bevel" => {
                let sel_s = kw
                    .get("edges")
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing edges selector"))?
                    .as_str(&ctx)?;
                let sel = EdgeSelector::parse_simple(sel_s).map_err(|e| format!("{ctx}: {e}"))?;
                let w = kw
                    .get("w")
                    .or_else(|| kw.get("width"))
                    .or_else(|| kw.get("r"))
                    .or_else(|| kw.get("radius"))
                    .or_else(|| pos.get(1))
                    .ok_or(format!("{ctx}: missing width"))?
                    .as_num(&ctx)?;
                let segs = whole_count(
                    kw.get("segs")
                        .or_else(|| kw.get("segments"))
                        .or_else(|| pos.get(2))
                        .map(|v| v.as_num(&ctx))
                        .transpose()?
                        .unwrap_or(1.0),
                    &ctx,
                )?;
                let (out, warn) =
                    crate::core::ops::bevel_edges_with_warning(&mesh, &sel, w, segs, op_id)
                        .map_err(|e| format!("{ctx}: {e}"))?;
                if let Some(msg) = warn {
                    self.scene.push_warning(msg);
                }
                Ok(out)
            }
            "shell" => {
                let t = kw
                    .get("t")
                    .or_else(|| kw.get("thickness"))
                    .or_else(|| kw.get("wall"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing thickness"))?
                    .as_num(&ctx)?;
                let open_top = kw
                    .get("open_top")
                    .or_else(|| pos.get(1))
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(true);
                crate::core::ops::shell_solid(&mesh, t, open_top, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))
            }
            "extrude" => {
                let sel_s = kw
                    .get("faces")
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing faces selector"))?
                    .as_str(&ctx)?;
                let sel = FaceSelector::parse_simple(sel_s).map_err(|e| format!("{ctx}: {e}"))?;
                let dist = kw
                    .get("dist")
                    .or_else(|| kw.get("d"))
                    .or_else(|| pos.get(1))
                    .ok_or(format!("{ctx}: missing dist"))?
                    .as_num(&ctx)?;
                crate::core::ops::extrude_faces(&mesh, &sel, dist, None, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))
            }
            "inset" => {
                let sel_s = kw
                    .get("faces")
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing faces selector"))?
                    .as_str(&ctx)?;
                let sel = FaceSelector::parse_simple(sel_s).map_err(|e| format!("{ctx}: {e}"))?;
                let amt = kw
                    .get("amt")
                    .or_else(|| kw.get("amount"))
                    .or_else(|| pos.get(1))
                    .ok_or(format!("{ctx}: missing amount"))?
                    .as_num(&ctx)?;
                let depth = kw
                    .get("depth")
                    .or_else(|| pos.get(2))
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.0);
                crate::core::ops::inset_faces(&mesh, &sel, amt, depth, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))
            }
            "subsurf" | "subdiv" => {
                let lv = kw
                    .get("levels")
                    .or_else(|| kw.get("level"))
                    .or_else(|| kw.get("n"))
                    .or_else(|| pos.first())
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(1.0);
                let lv = whole_count(lv, &ctx)?;
                warn_if_clamped(self.scene, "subsurf", "levels", lv, 0, 4);
                let crease_deg = if let Some(cv) = kw.get("crease").or_else(|| pos.get(1)) {
                    match cv {
                        Val::Bool(true) => Some(55.0),
                        Val::Bool(false) => None,
                        Val::Num(deg) if deg.is_finite() && *deg > 0.0 => Some(*deg),
                        Val::Num(deg) if deg.is_finite() && *deg <= 0.0 => None,
                        _ => {
                            return Err(format!(
                                "{ctx}: invalid crease value (expected bool or finite angle in degrees)"
                            ))
                        }
                    }
                } else {
                    None
                };
                let eff_lv = lv.min(4);
                if self.scene.max_faces_per_part > 0 && eff_lv > 0 {
                    let corners: usize = mesh.faces.iter().map(|f| f.verts.len()).sum();
                    let est_faces =
                        corners.saturating_mul(4usize.saturating_pow((eff_lv - 1) as u32));
                    if est_faces > self.scene.max_faces_per_part {
                        return Err(format!(
                            "{ctx}: subsurf({lv}) would produce ~{est_faces} faces, exceeding max_faces_per_part ({})",
                            self.scene.max_faces_per_part
                        ));
                    }
                }
                Ok(crate::core::ops::subsurf_catmull_clark_creased(
                    &mesh, lv, crease_deg, op_id,
                ))
            }
            "move" | "translate" => {
                let v = if pos.len() == 1 {
                    pos[0].as_vec3(&ctx)?
                } else {
                    Vec3::new(
                        pos.first()
                            .map(|v| v.as_num(&ctx))
                            .transpose()?
                            .unwrap_or(0.0),
                        pos.get(1)
                            .map(|v| v.as_num(&ctx))
                            .transpose()?
                            .unwrap_or(0.0),
                        pos.get(2)
                            .map(|v| v.as_num(&ctx))
                            .transpose()?
                            .unwrap_or(0.0),
                    )
                };
                mesh.translate(v);
                Ok(mesh)
            }
            "rot" | "rotate" => {
                let rx = pos
                    .first()
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.0);
                let ry = pos
                    .get(1)
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.0);
                let rz = pos
                    .get(2)
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.0);
                mesh.rotate_deg(rx, ry, rz);
                Ok(mesh)
            }
            "scale" => {
                let sx = pos
                    .first()
                    .ok_or(format!("{ctx}: missing scale"))?
                    .as_num(&ctx)?;
                let sy = pos
                    .get(1)
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(sx);
                let sz = pos
                    .get(2)
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(sy);
                if !sx.is_finite()
                    || !sy.is_finite()
                    || !sz.is_finite()
                    || sx.abs() <= 1e-9
                    || sy.abs() <= 1e-9
                    || sz.abs() <= 1e-9
                {
                    return Err(format!(
                        "{ctx}: scale requires non-zero finite axes (sx={sx}, sy={sy}, sz={sz})"
                    ));
                }
                mesh.scale(Vec3::new(sx, sy, sz));
                Ok(mesh)
            }
            "align_z0" => {
                let z = pos
                    .first()
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.0);
                let bb = mesh.aabb();
                if bb.is_valid() {
                    mesh.translate(Vec3::new(0.0, 0.0, z - bb.min.z));
                }
                Ok(mesh)
            }
            "align" => {
                let ax = kw
                    .get("axis")
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing axis"))?
                    .as_str(&ctx)?
                    .chars()
                    .next()
                    .ok_or_else(|| format!("{ctx}: invalid axis '' (use x, y, z)"))?;
                let mode = kw
                    .get("mode")
                    .or_else(|| pos.get(1))
                    .map(|v| v.as_str(&ctx))
                    .transpose()?
                    .unwrap_or("min");
                let val = kw
                    .get("val")
                    .or_else(|| kw.get("to"))
                    .or_else(|| pos.get(2))
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.0);
                crate::core::spatial::align_mesh(&mut mesh, ax, mode, val)
                    .map_err(|e| format!("{ctx}: {e}"))?;
                Ok(mesh)
            }
            "on" | "place_on" => {
                let base = pos
                    .first()
                    .or_else(|| kw.get("base"))
                    .ok_or(format!("{ctx}: missing base part"))?
                    .as_mesh(&ctx)?;
                let gap = kw
                    .get("gap")
                    .or_else(|| pos.get(1))
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.0);
                crate::core::spatial::place_on_mesh(&mut mesh, &base, gap);
                Ok(mesh)
            }
            "mat" | "material" => {
                let mname = kw
                    .get("name")
                    .or_else(|| pos.first())
                    .map(|v| v.as_str(&ctx))
                    .transpose()?
                    .unwrap_or("mat")
                    .to_string();
                let mut rgba = if let Some(cv) = kw.get("color").or_else(|| pos.get(1)) {
                    cv.as_rgba(&ctx)?
                } else {
                    [0.78, 0.80, 0.84, 1.0]
                };
                let metallic = kw
                    .get("metallic")
                    .or_else(|| kw.get("m"))
                    .or_else(|| pos.get(2))
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.0) as f32;
                let roughness = kw
                    .get("roughness")
                    .or_else(|| kw.get("r"))
                    .or_else(|| pos.get(3))
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.5) as f32;
                if let Some(av) = kw
                    .get("alpha")
                    .or_else(|| kw.get("opacity"))
                    .or_else(|| kw.get("a"))
                    .or_else(|| pos.get(4))
                {
                    rgba[3] = av.as_num(&ctx)? as f32;
                }
                rgba = [
                    rgba[0].clamp(0.0, 1.0),
                    rgba[1].clamp(0.0, 1.0),
                    rgba[2].clamp(0.0, 1.0),
                    rgba[3].clamp(0.0, 1.0),
                ];
                let emissive = if let Some(ev) = kw.get("emissive") {
                    let v = ev.as_vec3(&ctx)?;
                    [
                        (v.x as f32).clamp(0.0, 1.0),
                        (v.y as f32).clamp(0.0, 1.0),
                        (v.z as f32).clamp(0.0, 1.0),
                    ]
                } else {
                    [0.0, 0.0, 0.0]
                };
                let emissive_strength = kw
                    .get("emissive_strength")
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(1.0) as f32;
                let transmission = kw
                    .get("transmission")
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.0) as f32;
                let ior = kw
                    .get("ior")
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(1.5) as f32;
                let double_sided = kw
                    .get("double_sided")
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                let tag_filter = kw
                    .get("faces")
                    .or_else(|| kw.get("tag"))
                    .map(|v| v.as_str(&ctx))
                    .transpose()?;
                let mat = crate::core::Material {
                    name: mname,
                    color: rgba,
                    metallic: metallic.clamp(0.0, 1.0),
                    roughness: roughness.clamp(0.0, 1.0),
                    emissive,
                    emissive_strength: emissive_strength.max(0.0),
                    transmission: transmission.clamp(0.0, 1.0),
                    ior: ior.clamp(1.0, 3.0),
                    double_sided,
                };
                mesh.assign_material(mat, tag_filter);
                Ok(mesh)
            }
            "color" => {
                let mut rgba = if pos.len() == 1 {
                    pos[0].as_rgba(&ctx)?
                } else {
                    let r = pos
                        .first()
                        .ok_or(format!("{ctx}: missing r"))?
                        .as_num(&ctx)? as f32;
                    let g = pos
                        .get(1)
                        .ok_or(format!("{ctx}: missing g"))?
                        .as_num(&ctx)? as f32;
                    let b = pos
                        .get(2)
                        .ok_or(format!("{ctx}: missing b"))?
                        .as_num(&ctx)? as f32;
                    let a = pos
                        .get(3)
                        .map(|v| v.as_num(&ctx))
                        .transpose()?
                        .unwrap_or(1.0) as f32;
                    [r, g, b, a]
                };
                if let Some(av) = kw
                    .get("alpha")
                    .or_else(|| kw.get("opacity"))
                    .or_else(|| kw.get("a"))
                {
                    rgba[3] = av.as_num(&ctx)? as f32;
                }
                rgba = [
                    rgba[0].clamp(0.0, 1.0),
                    rgba[1].clamp(0.0, 1.0),
                    rgba[2].clamp(0.0, 1.0),
                    rgba[3].clamp(0.0, 1.0),
                ];
                let tag_filter = kw
                    .get("faces")
                    .or_else(|| kw.get("tag"))
                    .map(|v| v.as_str(&ctx))
                    .transpose()?;
                let name = if rgba[3] < 1.0 - 1e-4 {
                    format!(
                        "rgba_{:.2}_{:.2}_{:.2}_{:.2}",
                        rgba[0], rgba[1], rgba[2], rgba[3]
                    )
                } else {
                    format!("rgb_{:.2}_{:.2}_{:.2}", rgba[0], rgba[1], rgba[2])
                };
                let mat = crate::core::Material {
                    name,
                    color: rgba,
                    metallic: 0.0,
                    roughness: 0.5,
                    ..Default::default()
                };
                mesh.assign_material(mat, tag_filter);
                Ok(mesh)
            }
            "mirror" => {
                let ax = pos
                    .first()
                    .or_else(|| kw.get("axis"))
                    .ok_or(format!("{ctx}: missing axis"))?
                    .as_str(&ctx)?
                    .chars()
                    .next()
                    .ok_or_else(|| format!("{ctx}: invalid axis '' (use x, y, z)"))?;
                let u = kw
                    .get("union")
                    .or_else(|| pos.get(1))
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(true);
                crate::core::ops::mirror_mesh(&mesh, ax, u, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))
            }
            "pattern_linear" | "array" => {
                let cnt = whole_count(
                    kw.get("count")
                        .or_else(|| kw.get("n"))
                        .or_else(|| pos.first())
                        .ok_or(format!("{ctx}: missing count"))?
                        .as_num(&ctx)?,
                    &ctx,
                )?;
                let step = kw
                    .get("step")
                    .or_else(|| pos.get(1))
                    .ok_or(format!("{ctx}: missing step (dx,dy,dz)"))?
                    .as_vec3(&ctx)?;
                let u = kw
                    .get("union")
                    .or_else(|| pos.get(2))
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(true);
                crate::core::ops::array_linear_bounded(
                    &mesh,
                    cnt,
                    step,
                    u,
                    self.scene.max_faces_per_part,
                    op_id,
                )
                .map_err(|e| format!("{ctx}: {e}"))
            }
            "pattern_radial" | "radial" => {
                let cnt = whole_count(
                    kw.get("count")
                        .or_else(|| kw.get("n"))
                        .or_else(|| pos.first())
                        .ok_or(format!("{ctx}: missing count"))?
                        .as_num(&ctx)?,
                    &ctx,
                )?;
                let (pos_r, pos_u) = match pos.get(1) {
                    Some(Val::Bool(_)) => (None, pos.get(1)),
                    Some(_) => (pos.get(1), pos.get(2)),
                    None => (None, None),
                };
                let radius = kw
                    .get("r")
                    .or_else(|| kw.get("radius"))
                    .or(pos_r)
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.0);
                let axis = axis_letter(kw.get("axis"), &ctx)?;
                let u = kw
                    .get("union")
                    .or(pos_u)
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(true);
                crate::core::ops::array_radial_ex_bounded(
                    &mesh,
                    cnt,
                    radius,
                    axis,
                    u,
                    self.scene.max_faces_per_part,
                    op_id,
                )
                .map_err(|e| format!("{ctx}: {e}"))
            }
            "decimate" | "lod" => {
                let ratio = kw
                    .get("ratio")
                    .or_else(|| pos.first())
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.5);
                let target_faces = kw
                    .get("faces")
                    .or_else(|| kw.get("target_faces"))
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .map(|x| x.max(4.0) as usize);
                crate::core::ops::decimate_mesh(&mesh, ratio, target_faces, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))
            }
            "smooth" => {
                let angle = kw
                    .get("angle")
                    .or_else(|| pos.first())
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(35.0);
                let weighted = kw
                    .get("weighted")
                    .or_else(|| pos.get(1))
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(true);
                mesh.smooth_angle_deg = Some(angle.clamp(0.0, 180.0));
                mesh.weighted_normals = weighted;
                Ok(mesh)
            }
            "flat" => {
                mesh.smooth_angle_deg = None;
                mesh.weighted_normals = false;
                Ok(mesh)
            }
            "pivot" => {
                let v = kw
                    .get("at")
                    .or_else(|| kw.get("mode"))
                    .or_else(|| pos.first())
                    .ok_or(format!(
                        "{ctx}: missing pivot (\"origin\", \"center\", \"base\" or (x, y, z))"
                    ))?;
                mesh.pivot = Some(match v {
                    Val::List(_) => {
                        let p = v.as_vec3(&ctx)?;
                        crate::core::Pivot::Point([p.x, p.y, p.z])
                    }
                    _ => crate::core::Pivot::parse(v.as_str(&ctx)?)
                        .map_err(|e| format!("{ctx}: {e}"))?,
                });
                Ok(mesh)
            }
            "solidify" => {
                let t = kw
                    .get("t")
                    .or_else(|| kw.get("thickness"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing thickness"))?
                    .as_num(&ctx)?;
                let offset = kw
                    .get("offset")
                    .or_else(|| pos.get(1))
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(-1.0);
                let open_top = kw
                    .get("open_top")
                    .or_else(|| pos.get(2))
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                crate::core::deform::solidify_mesh(&mesh, t, offset, open_top, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))
            }
            "deform" => {
                let mode = kw
                    .get("mode")
                    .or_else(|| pos.first())
                    .ok_or(format!(
                        "{ctx}: missing deform mode (bend|twist|taper|curve|lattice)"
                    ))?
                    .as_str(&ctx)?;
                // The parameter each positional argument fills, as the arms below read them: the 3rd is
                // the angle for bend and twist and the factor for taper. Any other mode is left unchecked
                // so that deform_simple reports it as unknown.
                let slots: Option<&[&str]> = match mode.to_lowercase().as_str() {
                    "curve" => Some(&["mode", "path", "axis"]),
                    "lattice" => Some(&["mode", "corners"]),
                    "bend" | "twist" => Some(&["mode", "axis", "angle"]),
                    "taper" => Some(&["mode", "axis", "factor"]),
                    _ => None,
                };
                if let Some(slots) = slots {
                    check_positional_slots(pos.len(), slots, &kw, &ctx)?;
                }
                match mode.to_lowercase().as_str() {
                    "curve" => {
                        let path = kw
                            .get("path")
                            .or_else(|| pos.get(1))
                            .ok_or(format!("{ctx}: deform('curve') missing path=[(x,y,z),...]"))?
                            .as_vec3_list(&ctx)?;
                        let axis = axis_letter(kw.get("axis").or_else(|| pos.get(2)), &ctx)?;
                        crate::core::deform::deform_curve(&mesh, &path, axis, op_id)
                            .map_err(|e| format!("{ctx}: {e}"))
                    }
                    "lattice" => {
                        let pts = kw
                            .get("corners")
                            .or_else(|| pos.get(1))
                            .ok_or(format!("{ctx}: deform('lattice') missing 8 corner points"))?
                            .as_vec3_list(&ctx)?;
                        let corners: [Vec3; 8] = pts.try_into().map_err(|pts: Vec<Vec3>| {
                            format!(
                                "{ctx}: deform('lattice') requires exactly 8 corner points, got {}",
                                pts.len()
                            )
                        })?;
                        crate::core::deform::deform_lattice(&mesh, &corners, op_id)
                            .map_err(|e| format!("{ctx}: {e}"))
                    }
                    "inflate" | "grab" | "pinch" | "flatten" | "crease" | "smooth" => {
                        let sm = match mode.to_lowercase().as_str() {
                            "inflate" => crate::core::deform::SculptMode::Inflate,
                            "grab" => crate::core::deform::SculptMode::Grab,
                            "pinch" => crate::core::deform::SculptMode::Pinch,
                            "flatten" => crate::core::deform::SculptMode::Flatten,
                            "crease" => crate::core::deform::SculptMode::Crease,
                            _ => crate::core::deform::SculptMode::Smooth,
                        };
                        let center = kw
                            .get("at")
                            .or_else(|| kw.get("center"))
                            .or_else(|| pos.get(1))
                            .map(|v| v.as_vec3(&ctx))
                            .transpose()?
                            .unwrap_or_else(|| mesh.aabb().center());
                        let radius = kw
                            .get("radius")
                            .or_else(|| kw.get("r"))
                            .or_else(|| pos.get(2))
                            .map(|v| v.as_num(&ctx))
                            .transpose()?
                            .unwrap_or_else(|| mesh.aabb().size().len() * 0.25);
                        let strength = kw
                            .get("strength")
                            .or_else(|| kw.get("factor"))
                            .map(|v| v.as_num(&ctx))
                            .transpose()?
                            .unwrap_or(0.05);
                        let dir = kw
                            .get("dir")
                            .map(|v| v.as_vec3(&ctx))
                            .transpose()?
                            .unwrap_or(Vec3::ZERO);
                        let subdivs = whole_count(
                            kw.get("subdivs")
                                .map(|v| v.as_num(&ctx))
                                .transpose()?
                                .unwrap_or(0.0),
                            &ctx,
                        )?;
                        crate::core::deform::deform_sculpt(
                            &mesh, sm, center, radius, strength, dir, subdivs, op_id,
                        )
                        .map_err(|e| format!("{ctx}: {e}"))
                    }
                    "noise" => {
                        let scale = kw
                            .get("scale")
                            .or_else(|| pos.get(1))
                            .map(|v| v.as_num(&ctx))
                            .transpose()?
                            .unwrap_or(4.0);
                        let amp = kw
                            .get("amp")
                            .or_else(|| kw.get("strength"))
                            .or_else(|| pos.get(2))
                            .map(|v| v.as_num(&ctx))
                            .transpose()?
                            .unwrap_or(0.02);
                        let octaves = whole_count(
                            kw.get("octaves")
                                .map(|v| v.as_num(&ctx))
                                .transpose()?
                                .unwrap_or(3.0),
                            &ctx,
                        )?;
                        let seed = kw
                            .get("seed")
                            .map(|v| v.as_num(&ctx))
                            .transpose()?
                            .unwrap_or(42.0)
                            .max(0.0) as u64;
                        let subdivs = whole_count(
                            kw.get("subdivs")
                                .map(|v| v.as_num(&ctx))
                                .transpose()?
                                .unwrap_or(0.0),
                            &ctx,
                        )?;
                        crate::core::deform::deform_noise(
                            &mesh, scale, amp, octaves, seed, subdivs, op_id,
                        )
                        .map_err(|e| format!("{ctx}: {e}"))
                    }
                    "worley" => {
                        let scale = kw
                            .get("scale")
                            .or_else(|| pos.get(1))
                            .map(|v| v.as_num(&ctx))
                            .transpose()?
                            .unwrap_or(4.0);
                        let amp = kw
                            .get("amp")
                            .or_else(|| kw.get("strength"))
                            .or_else(|| pos.get(2))
                            .map(|v| v.as_num(&ctx))
                            .transpose()?
                            .unwrap_or(0.02);
                        let ridge = kw
                            .get("ridge")
                            .map(|v| v.as_num(&ctx))
                            .transpose()?
                            .unwrap_or(0.0)
                            > 0.5;
                        let seed = kw
                            .get("seed")
                            .map(|v| v.as_num(&ctx))
                            .transpose()?
                            .unwrap_or(42.0)
                            .max(0.0) as u64;
                        let subdivs = whole_count(
                            kw.get("subdivs")
                                .map(|v| v.as_num(&ctx))
                                .transpose()?
                                .unwrap_or(0.0),
                            &ctx,
                        )?;
                        crate::core::deform::deform_worley(
                            &mesh, scale, amp, ridge, seed, subdivs, op_id,
                        )
                        .map_err(|e| format!("{ctx}: {e}"))
                    }
                    _ => {
                        let axis = axis_letter(kw.get("axis").or_else(|| pos.get(1)), &ctx)?;
                        let angle = kw
                            .get("angle")
                            .or_else(|| pos.get(2))
                            .map(|v| v.as_num(&ctx))
                            .transpose()?
                            .unwrap_or(45.0);
                        let factor = kw
                            .get("factor")
                            .or_else(|| pos.get(2))
                            .map(|v| v.as_num(&ctx))
                            .transpose()?
                            .unwrap_or(0.5);
                        let subdivs = whole_count(
                            kw.get("subdivs")
                                .map(|v| v.as_num(&ctx))
                                .transpose()?
                                .unwrap_or(0.0),
                            &ctx,
                        )?;
                        crate::core::deform::deform_simple(
                            &mesh, mode, axis, angle, factor, subdivs, op_id,
                        )
                        .map_err(|e| format!("{ctx}: {e}"))
                    }
                }
            }
            "unwrap" | "uv" => {
                let angle = kw
                    .get("angle")
                    .or_else(|| pos.first())
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(45.0);
                let margin = kw
                    .get("margin")
                    .or_else(|| pos.get(1))
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.01) as f32;
                let stats = crate::core::uv::unwrap_lscm(&mut mesh, angle, margin)
                    .map_err(|e| format!("{ctx}: {e}"))?;
                self.scene.push_note(format!(
                    "uv: charts={} util={:.1}% stretch={:.3} inv={}",
                    stats.charts,
                    stats.utilization * 100.0,
                    stats.mean_stretch,
                    stats.inverted_tris
                ));
                Ok(mesh)
            }
            "vcolor" | "bake_color" => {
                let mut params = crate::core::ops::VColorParams::default();
                if let Some(cv) = kw.get("color").or_else(|| pos.first()) {
                    params.color = Some(cv.as_rgba(&ctx)?);
                }
                if let Some(lv) = kw.get("low") {
                    params.low = Some(lv.as_rgba(&ctx)?);
                }
                if let Some(hv) = kw.get("high") {
                    params.high = Some(hv.as_rgba(&ctx)?);
                }
                if params.low.is_some() != params.high.is_some() {
                    return Err(format!(
                        "{ctx}: gradient requires both low= and high= colors"
                    ));
                }
                if let Some(axv) = kw.get("axis") {
                    let s = axv.as_str(&ctx)?;
                    params.axis = match s.to_ascii_lowercase().as_str() {
                        "x" => 0,
                        "y" => 1,
                        "z" => 2,
                        _ => return Err(format!("{ctx}: axis must be x, y, or z (got '{s}')")),
                    };
                }
                if let Some(sv) = kw.get("sun") {
                    params.sun = Some(sv.as_vec3(&ctx)?);
                }
                if let Some(shv) = kw.get("shadow") {
                    params.shadow = Some(shv.as_rgba(&ctx)?);
                }
                if let Some(av) = kw.get("ambient") {
                    params.ambient = av.as_num(&ctx)? as f32;
                }
                if let Some(stv) = kw.get("steps") {
                    params.steps = whole_count(stv.as_num(&ctx)?, &ctx)? as u32;
                }
                if let Some(aov) = kw.get("ao") {
                    params.ao = aov.as_num(&ctx)? as f32;
                }
                if let Some(fv) = kw.get("faces") {
                    let sel_s = fv.as_str(&ctx)?;
                    params.selector =
                        Some(FaceSelector::parse_simple(sel_s).map_err(|e| format!("{ctx}: {e}"))?);
                }
                if let Some(mv) = kw.get("multiply") {
                    params.multiply = mv.as_bool(&ctx)?;
                }
                crate::core::ops::op_vcolor(&mesh, &params).map_err(|e| format!("{ctx}: {e}"))
            }
            "remesh" => {
                let vs = kw
                    .get("voxel_size")
                    .or_else(|| kw.get("size"))
                    .or_else(|| pos.first())
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.0);
                let smooth_iters = whole_count(
                    kw.get("smooth")
                        .map(|v| v.as_num(&ctx))
                        .transpose()?
                        .unwrap_or(0.0),
                    &ctx,
                )?;
                crate::core::remesh::remesh_voxel_ext(&mesh, vs, smooth_iters, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))
            }
            "repair" => {
                let weld = kw
                    .get("weld")
                    .or_else(|| kw.get("tol"))
                    .or_else(|| pos.first())
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.0);
                let smooth_iters = whole_count(
                    kw.get("smooth")
                        .or_else(|| pos.get(1))
                        .map(|v| v.as_num(&ctx))
                        .transpose()?
                        .unwrap_or(0.0),
                    &ctx,
                )?;
                crate::core::ops::repair_mesh(&mesh, weld, smooth_iters, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))
            }
            "bridge" => {
                let a_s = kw
                    .get("a")
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing face selector 'a'"))?
                    .as_str(&ctx)?;
                let b_s = kw
                    .get("b")
                    .or_else(|| pos.get(1))
                    .ok_or(format!("{ctx}: missing face selector 'b'"))?
                    .as_str(&ctx)?;
                let sel_a = FaceSelector::parse_simple(a_s).map_err(|e| format!("{ctx}: {e}"))?;
                let sel_b = FaceSelector::parse_simple(b_s).map_err(|e| format!("{ctx}: {e}"))?;
                let segs = whole_count(
                    kw.get("segs")
                        .or_else(|| kw.get("segments"))
                        .or_else(|| pos.get(2))
                        .map(|v| v.as_num(&ctx))
                        .transpose()?
                        .unwrap_or(4.0),
                    &ctx,
                )?;
                let profile = kw
                    .get("profile")
                    .or_else(|| pos.get(3))
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.0);
                crate::core::ops::bridge_face_loops(&mesh, &sel_a, &sel_b, segs, profile, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))
            }
            "bisect" => {
                let n = kw
                    .get("normal")
                    .or_else(|| pos.first())
                    .map(|v| v.as_vec3(&ctx))
                    .transpose()?
                    .unwrap_or(Vec3::Z);
                let offset = kw
                    .get("offset")
                    .or_else(|| pos.get(1))
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.0);
                let clear_inner = kw
                    .get("clear_inner")
                    .or_else(|| pos.get(2))
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                crate::core::remesh::bisect_mesh(&mesh, n, offset, clear_inner, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))
            }
            "group" => {
                let path = kw
                    .get("path")
                    .or_else(|| kw.get("name"))
                    .or_else(|| pos.first())
                    .ok_or(format!(
                        "{ctx}: missing group path (e.g. | group(\"pavilion/drum\"))"
                    ))?
                    .as_str(&ctx)?;
                self.pending_group = Some(path.to_string());
                Ok(mesh)
            }
            _ => Err(format!(
                "{ctx}: unknown pipeline op '{op_name}'{}",
                unknown_name_hint(op_name, PIPE_OP_NAMES)
            )),
        }
    }
}
