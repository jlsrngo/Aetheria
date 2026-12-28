use super::prelude::*;
use super::*;

fn parse_bevel_miter(s: &str, ctx: &str) -> Result<crate::core::ops::BevelMiter, String> {
    match s.to_lowercase().as_str() {
        "sharp" => Ok(crate::core::ops::BevelMiter::Sharp),
        "patch" => Ok(crate::core::ops::BevelMiter::Patch),
        "average" | "arc" => Ok(crate::core::ops::BevelMiter::Average),
        _ => Err(format!(
            "{ctx}: unknown miter mode '{s}' (use sharp, patch, average, arc)"
        )),
    }
}

fn parse_sculpt_falloff(s: &str, ctx: &str) -> Result<crate::core::deform::SculptFalloff, String> {
    match s.to_lowercase().as_str() {
        "wendland" | "wendland_c2" | "wendlandc2" => {
            Ok(crate::core::deform::SculptFalloff::WendlandC2)
        }
        "smoothstep" | "smooth" => Ok(crate::core::deform::SculptFalloff::Smoothstep),
        "quadratic" | "sharp" => Ok(crate::core::deform::SculptFalloff::Quadratic),
        "linear" => Ok(crate::core::deform::SculptFalloff::Linear),
        "sphere" => Ok(crate::core::deform::SculptFalloff::Sphere),
        "cosine" => Ok(crate::core::deform::SculptFalloff::Cosine),
        "constant" => Ok(crate::core::deform::SculptFalloff::Constant),
        _ => Err(format!(
            "{ctx}: unknown sculpt falloff '{s}' (use wendland_c2, smoothstep, quadratic, linear, sphere, cosine, constant)"
        )),
    }
}

fn parse_sculpt_mode(s: &str, ctx: &str) -> Result<crate::core::deform::SculptMode, String> {
    use crate::core::deform::SculptMode;
    match s.to_lowercase().as_str() {
        "inflate" => Ok(SculptMode::Inflate),
        "grab" => Ok(SculptMode::Grab),
        "pinch" => Ok(SculptMode::Pinch),
        "flatten" => Ok(SculptMode::Flatten),
        "crease" => Ok(SculptMode::Crease),
        "smooth" => Ok(SculptMode::Smooth),
        "clay_strips" | "claystrips" => Ok(SculptMode::ClayStrips),
        "layer" => Ok(SculptMode::Layer),
        "cloth_fold" | "clothfold" => Ok(SculptMode::ClothFold),
        "multiplane_scrape" | "multiplanescrape" => Ok(SculptMode::MultiplaneScrape),
        "scrape" => Ok(SculptMode::Scrape),
        "snake_hook" | "snakehook" => Ok(SculptMode::SnakeHook),
        "thumb" => Ok(SculptMode::Thumb),
        "pose" => Ok(SculptMode::Pose),
        "slide_relax" | "sliderelax" => Ok(SculptMode::SlideRelax),
        "draw_sharp" | "drawsharp" => Ok(SculptMode::DrawSharp),
        "rotate" => Ok(SculptMode::Rotate),
        "boundary" => Ok(SculptMode::Boundary),
        "fill" => Ok(SculptMode::Fill),
        "draw" => Ok(SculptMode::Draw),
        "elastic_deform" | "elasticdeform" => Ok(SculptMode::ElasticDeform),
        "nudge" => Ok(SculptMode::Nudge),
        "mask" => Ok(SculptMode::Mask),
        "face_sets" | "facesets" => Ok(SculptMode::FaceSets),
        "clay" => Ok(SculptMode::Clay),
        "clay_thumb" | "claythumb" => Ok(SculptMode::ClayThumb),
        "topology_rake" | "topologyrake" => Ok(SculptMode::TopologyRake),
        "draw_vector_displacement" | "vector_displacement" => Ok(SculptMode::DrawVectorDisplacement),
        "enhance_details" | "enhancedetails" => Ok(SculptMode::EnhanceDetails),
        "multires_displacement_eraser" => Ok(SculptMode::MultiresDisplacementEraser),
        "multires_displacement_smear" => Ok(SculptMode::MultiresDisplacementSmear),
        "scene_project" | "sceneproject" => Ok(SculptMode::SceneProject),
        "smooth_mask" | "smoothmask" => Ok(SculptMode::SmoothMask),
        "surface_smooth" | "surfacesmooth" => Ok(SculptMode::SurfaceSmooth),
        "topology_slide" | "topologyslide" => Ok(SculptMode::TopologySlide),
        "blur" => Ok(SculptMode::Blur),
        "blob" => Ok(SculptMode::Blob),
        "plane" => Ok(SculptMode::Plane),
        "smear" => Ok(SculptMode::Smear),
        "trim" => Ok(SculptMode::Trim),
        "simplify" => Ok(SculptMode::Simplify),
        "paint" => Ok(SculptMode::Paint),
        "cloth" => Ok(SculptMode::Cloth),
        _ => Err(format!("{ctx}: unknown sculpt mode '{s}'")),
    }
}

fn parse_boundary_deform(
    s: &str,
    ctx: &str,
) -> Result<crate::core::deform::SculptBoundaryDeform, String> {
    use crate::core::deform::SculptBoundaryDeform;
    match s.to_ascii_lowercase().as_str() {
        "bend" => Ok(SculptBoundaryDeform::Bend),
        "expand" => Ok(SculptBoundaryDeform::Expand),
        "twist" => Ok(SculptBoundaryDeform::Twist),
        "inflate" => Ok(SculptBoundaryDeform::Inflate),
        "grab" => Ok(SculptBoundaryDeform::Grab),
        "smooth" => Ok(SculptBoundaryDeform::Smooth),
        _ => Err(format!("{ctx}: unknown boundary_deform '{s}'")),
    }
}

fn parse_elastic_deform(
    s: &str,
    ctx: &str,
) -> Result<crate::core::deform::SculptElasticDeform, String> {
    use crate::core::deform::SculptElasticDeform;
    match s.to_ascii_lowercase().as_str() {
        "grab" => Ok(SculptElasticDeform::Grab),
        "grab_biscale" | "biscale" => Ok(SculptElasticDeform::GrabBiscale),
        "grab_triscale" | "triscale" => Ok(SculptElasticDeform::GrabTriscale),
        "scale" => Ok(SculptElasticDeform::Scale),
        "twist" => Ok(SculptElasticDeform::Twist),
        _ => Err(format!("{ctx}: unknown elastic_deform '{s}'")),
    }
}

impl<'a> Parser<'a> {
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
                let solver_opt = kw
                    .get("solver")
                    .map(|v| v.as_str(&ctx))
                    .transpose()?
                    .map(|s| match s.trim().to_ascii_lowercase().as_str() {
                        "auto" => Ok(crate::core::boolean::BoolSolver::Auto),
                        "exact" => Ok(crate::core::boolean::BoolSolver::Exact),
                        "float" => Ok(crate::core::boolean::BoolSolver::Float),
                        "manifold" => Ok(crate::core::boolean::BoolSolver::Manifold),
                        other => Err(format!(
                            "{ctx}: unknown boolean solver '{other}' (expected auto/exact/float/manifold)"
                        )),
                    })
                    .transpose()?;
                let double_threshold = kw
                    .get("double_threshold")
                    .map(|v| v.as_num(&ctx))
                    .transpose()?;
                let hole_tolerant = kw
                    .get("hole_tolerant")
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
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
                    } else if solver_opt.is_some() || double_threshold.is_some() || hole_tolerant {
                        let mut opts = crate::core::boolean::BoolOptions::default();
                        if let Some(s) = solver_opt {
                            opts.solver = s;
                        }
                        if let Some(dt) = double_threshold {
                            opts.double_threshold = dt;
                        }
                        opts.hole_tolerant = hole_tolerant;
                        mesh = crate::core::boolean::boolean_op_opts(
                            &mesh, &inst, kind, None, op_id, opts,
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
                let super_r = kw
                    .get("profile")
                    .or_else(|| kw.get("super_r"))
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(crate::core::ops::BevelOptions::default().super_r);
                let vertex_only = kw
                    .get("vertex_only")
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false)
                    || kw.contains_key("verts");
                if vertex_only {
                    let verts = if let Some(vv) = kw.get("verts") {
                        vv.as_usize_list(&ctx)?
                    } else if let Some(sel_v) = kw.get("edges").or_else(|| pos.first()) {
                        if matches!(sel_v, Val::Str(_)) {
                            let s = sel_v.as_str(&ctx)?;
                            let esel = EdgeSelector::parse_simple(s)
                                .map_err(|e| format!("{ctx}: {e}"))?;
                            let mut vs: Vec<usize> = esel
                                .select(&mesh)
                                .into_iter()
                                .flat_map(|(a, b)| [a, b])
                                .collect();
                            vs.sort_unstable();
                            vs.dedup();
                            vs
                        } else {
                            sel_v.as_usize_list(&ctx)?
                        }
                    } else {
                        (0..mesh.verts.len()).collect()
                    };
                    let harden_normals = kw
                        .get("harden_normals")
                        .or_else(|| kw.get("harden"))
                        .map(|v| v.as_bool(&ctx))
                        .transpose()?
                        .unwrap_or(false);
                    let (out, warn) = crate::core::ops::bevel_vertices_with_warning(
                        &mesh, &verts, w, segs, super_r, harden_normals, op_id,
                    )
                    .map_err(|e| format!("{ctx}: {e}"))?;
                    if let Some(msg) = warn {
                        self.scene.push_warning(msg);
                    }
                    return Ok(out);
                }
                let sel_s = kw
                    .get("edges")
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing edges selector"))?
                    .as_str(&ctx)?;
                let sel = EdgeSelector::parse_simple(sel_s).map_err(|e| format!("{ctx}: {e}"))?;
                let miter_outer = kw
                    .get("miter_outer")
                    .map(|v| v.as_str(&ctx).and_then(|s| parse_bevel_miter(s, &ctx)))
                    .transpose()?
                    .unwrap_or_default();
                let miter_inner = kw
                    .get("miter_inner")
                    .map(|v| v.as_str(&ctx).and_then(|s| parse_bevel_miter(s, &ctx)))
                    .transpose()?
                    .unwrap_or_default();
                let clamp_overlap = kw
                    .get("clamp_overlap")
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(true);
                let harden_normals = kw
                    .get("harden_normals")
                    .or_else(|| kw.get("harden"))
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                let loop_slide = kw
                    .get("loop_slide")
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                let amount_type = match kw
                    .get("amount_type")
                    .or_else(|| kw.get("amt_type"))
                    .map(|v| v.as_str(&ctx))
                    .transpose()?
                {
                    Some("percent") => crate::core::ops::BevelAmountType::Percent,
                    Some("absolute") => crate::core::ops::BevelAmountType::Absolute,
                    Some("depth") => crate::core::ops::BevelAmountType::Depth,
                    Some("width") => crate::core::ops::BevelAmountType::Width,
                    Some("offset") | None => crate::core::ops::BevelAmountType::Offset,
                    Some(other) => {
                        return Err(format!(
                            "{ctx}: unknown bevel amount_type {other:?} (expected offset|percent|absolute)"
                        ))
                    }
                };
                let material = kw
                    .get("material")
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .map(|n| n.round() as i32)
                    .unwrap_or(-1);
                let mark_sharp = kw
                    .get("mark_sharp")
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                let mark_seam = kw
                    .get("mark_seam")
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                let spread = kw
                    .get("spread")
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.0);
                let opts = crate::core::ops::BevelOptions {
                    width: w,
                    segments: segs,
                    super_r,
                    miter_outer,
                    miter_inner,
                    clamp_overlap,
                    amount_type,
                    harden_normals,
                    loop_slide,
                    material,
                    mark_sharp,
                    mark_seam,
                    spread,
                };
                let (out, warn) = crate::core::ops::bevel_edges_ex(&mesh, &sel, opts, op_id)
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
                let individual = kw
                    .get("individual")
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                if individual {
                    crate::core::ops::extrude_faces_individual(&mesh, &sel, dist, op_id)
                } else {
                    crate::core::ops::extrude_faces(&mesh, &sel, dist, None, op_id)
                }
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
                let individual = kw
                    .get("individual")
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                let even_offset = kw
                    .get("even")
                    .or_else(|| kw.get("even_offset"))
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                let relative_offset = kw
                    .get("relative")
                    .or_else(|| kw.get("relative_offset"))
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                if individual || even_offset || relative_offset {
                    let opts = crate::core::ops::InsetOptions {
                        amount: amt,
                        depth,
                        individual,
                        even_offset,
                        relative_offset,
                                            outset: false,
                        boundary: true,
                        edge_rail: false,
                        interpolate: true,
};
                    crate::core::ops::inset_faces_with_options(&mesh, &sel, opts, op_id)
                } else {
                    crate::core::ops::inset_faces(&mesh, &sel, amt, depth, op_id)
                }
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
                let simple = kw
                    .get("simple")
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                let use_limit = kw
                    .get("limit")
                    .or_else(|| kw.get("use_limit_surface"))
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                let use_creases = kw
                    .get("use_creases")
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(true);
                let quality = kw
                    .get("quality")
                    .map(|v| whole_count(v.as_num(&ctx)?, &ctx))
                    .transpose()?
                    .unwrap_or(3);
                let eff_lv = lv.min(4);
                if self.scene.max_faces_per_part > 0 && eff_lv > 0 {
                    let corners: usize = mesh.faces.iter().map(|f| f.verts.len()).sum();
                    let est_faces =
                        corners.saturating_mul(4usize.saturating_pow((eff_lv - 1) as u32));
                    if est_faces > self.scene.max_faces_per_part {
                        return Err(format!(
                            "{ctx}: subsurf({eff_lv}) would produce ~{est_faces} faces, exceeding max_faces_per_part ({})",
                            self.scene.max_faces_per_part
                        ));
                    }
                }
                let opts = crate::core::ops::SubsurfOptions {
                    subdivision_type: if simple {
                        crate::core::ops::SubsurfType::Simple
                    } else {
                        crate::core::ops::SubsurfType::CatmullClark
                    },
                    levels: eff_lv,
                    quality,
                    use_creases,
                    use_limit_surface: use_limit,
                    auto_crease_deg: crease_deg,
                    ..crate::core::ops::SubsurfOptions::default()
                };
                crate::core::ops::try_subsurf_with_options(&mesh, &opts, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))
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
                let tex_path_opt = kw
                    .get("texture")
                    .or_else(|| kw.get("map"))
                    .or_else(|| kw.get("albedo"))
                    .map(|v| v.as_str(&ctx))
                    .transpose()?;
                let base_color_png = if let Some(raw_path) = tex_path_opt {
                    let bytes = if let Some(staged) = self.scene.assets.get(raw_path) {
                        staged.clone()
                    } else {
                        let candidate = {
                            let p = std::path::Path::new(raw_path);
                            if p.is_absolute() {
                                raw_path.to_string()
                            } else if let Some(root) = &self.scene.fs_import_root {
                                root.join(p).to_string_lossy().into_owned()
                            } else {
                                raw_path.to_string()
                            }
                        };
                        let resolved = self
                            .scene
                            .resolve_import_path(&candidate)
                            .map_err(|e| format!("{ctx}: {e}"))?;
                        std::fs::read(&resolved).map_err(|e| {
                            format!("{ctx}: failed to read texture '{raw_path}': {e}")
                        })?
                    };
                    if bytes.len() > 16 * 1024 * 1024 {
                        return Err(format!("{ctx}: texture '{raw_path}' exceeds 16 MiB limit"));
                    }
                    if bytes.len() < 8 || &bytes[0..8] != b"\x89PNG\r\n\x1a\n" {
                        return Err(format!("{ctx}: texture '{raw_path}' must be a valid PNG file"));
                    }
                    Some(bytes)
                } else {
                    None
                };
                if base_color_png.is_some() && kw.get("color").is_none() && pos.get(1).is_none() {
                    rgba[0] = 1.0;
                    rgba[1] = 1.0;
                    rgba[2] = 1.0;
                }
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
                    base_color_png,
                    ..Default::default()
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
                let even_thickness = kw
                    .get("even")
                    .or_else(|| kw.get("even_thickness"))
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                let rim_crease = kw
                    .get("rim_crease")
                    .or_else(|| kw.get("crease"))
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                crate::core::deform::solidify_mesh_ex(
                    &mesh,
                    t,
                    offset,
                    open_top,
                    even_thickness,
                    rim_crease,
                    op_id,
                )
                .map_err(|e| format!("{ctx}: {e}"))
            }
            "wrap_shell" => {
                use crate::core::ops::{wrap_shell, WrapShellParams};
                let mut p = WrapShellParams::default();
                if let Some(v) = kw.get("z_min") {
                    p.z_min = Some(v.as_num(&ctx)?);
                }
                if let Some(v) = kw.get("z_max") {
                    p.z_max = Some(v.as_num(&ctx)?);
                }
                if let Some(v) = kw.get("x_min") {
                    p.x_min = Some(v.as_num(&ctx)?);
                }
                if let Some(v) = kw.get("x_max") {
                    p.x_max = Some(v.as_num(&ctx)?);
                }
                if let Some(v) = kw.get("y_min") {
                    p.y_min = Some(v.as_num(&ctx)?);
                }
                if let Some(v) = kw.get("y_max") {
                    p.y_max = Some(v.as_num(&ctx)?);
                }
                if let Some(v) = kw.get("offset").or_else(|| pos.first()) {
                    p.offset = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("thickness").or_else(|| kw.get("t")).or_else(|| pos.get(1)) {
                    p.thickness = v.as_num(&ctx)?;
                }
                if let Some(v) = kw.get("smooth_iters").or_else(|| kw.get("smooth")) {
                    p.smooth_iters = v.as_num(&ctx)?.max(0.0).round() as usize;
                }
                if let Some(v) = kw.get("crease_rim").or_else(|| kw.get("crease")) {
                    p.crease_rim = v.as_num(&ctx)? as f32;
                }
                wrap_shell(&mesh, &p, op_id).map_err(|e| format!("{ctx}: {e}"))
            }
            "ffd" => {
                use crate::core::shaping::lattice::{LatticeInterpolation, LatticeObject};
                let res = match kw.get("res").or_else(|| kw.get("resolution")).or_else(|| pos.first()) {
                    Some(Val::List(items)) if items.len() == 3 => [
                        whole_count(items[0].as_num(&ctx)?, &ctx)?.clamp(1, 16),
                        whole_count(items[1].as_num(&ctx)?, &ctx)?.clamp(1, 16),
                        whole_count(items[2].as_num(&ctx)?, &ctx)?.clamp(1, 16),
                    ],
                    Some(Val::Num(n)) => {
                        let k = whole_count(*n, &ctx)?.clamp(1, 16);
                        [k, k, k]
                    }
                    Some(_) => {
                        return Err(format!("{ctx}: res must be [nx, ny, nz] or a scalar integer"))
                    }
                    None => [3, 3, 3],
                };
                let interp = match kw.get("interp").or_else(|| kw.get("interpolation")) {
                    Some(v) => match v.as_str(&ctx)?.to_ascii_lowercase().as_str() {
                        "bspline" | "b_spline" | "cubic" | "smooth" => LatticeInterpolation::BSpline,
                        "linear" | "trilinear" => LatticeInterpolation::Linear,
                        other => {
                            return Err(format!(
                                "{ctx}: unknown interp '{other}' (expected bspline|linear)"
                            ))
                        }
                    },
                    None => LatticeInterpolation::BSpline,
                };
                let mirror_x = match kw.get("mirror_x").or_else(|| kw.get("mirror")) {
                    Some(v) => v.as_bool(&ctx)?,
                    None => false,
                };
                let bb = mesh.aabb();
                let pad = 1e-5;
                let min_c = match kw.get("min") {
                    Some(v) => v.as_vec3(&ctx)?,
                    None => Vec3::new(bb.min.x - pad, bb.min.y - pad, bb.min.z - pad),
                };
                let max_c = match kw.get("max") {
                    Some(v) => v.as_vec3(&ctx)?,
                    None => Vec3::new(bb.max.x + pad, bb.max.y + pad, bb.max.z + pad),
                };
                let mut lat = LatticeObject::new("ffd", res, min_c, max_c)
                    .map_err(|e| format!("{ctx}: {e}"))?
                    .with_interpolation(interp);
                let gu = res[0] + 1;
                let gv = res[1] + 1;
                let shift = |lat: &mut LatticeObject, ix: usize, iy: usize, iz: usize, d: Vec3| -> Result<(), String> {
                    if ix > res[0] || iy > res[1] || iz > res[2] {
                        return Err(format!(
                            "control index ({ix}, {iy}, {iz}) exceeds lattice resolution ({}, {}, {})",
                            res[0], res[1], res[2]
                        ));
                    }
                    let idx = ix + gu * (iy + gv * iz);
                    let cur = lat.points[idx];
                    lat.set_control_point(ix, iy, iz, cur + d)
                };
                if let Some(ov) = kw.get("offsets").or_else(|| kw.get("deltas")).or_else(|| pos.get(1)) {
                    match ov {
                        Val::List(items) => {
                            for it in items {
                                match it {
                                    Val::List(entry) if entry.len() == 6 => {
                                        let ix = whole_count(entry[0].as_num(&ctx)?, &ctx)?;
                                        let iy = whole_count(entry[1].as_num(&ctx)?, &ctx)?;
                                        let iz = whole_count(entry[2].as_num(&ctx)?, &ctx)?;
                                        let d = Vec3::new(
                                            entry[3].as_num(&ctx)?,
                                            entry[4].as_num(&ctx)?,
                                            entry[5].as_num(&ctx)?,
                                        );
                                        shift(&mut lat, ix, iy, iz, d)
                                            .map_err(|e| format!("{ctx}: {e}"))?;
                                        if mirror_x && ix * 2 != res[0] {
                                            shift(
                                                &mut lat,
                                                res[0] - ix,
                                                iy,
                                                iz,
                                                Vec3::new(-d.x, d.y, d.z),
                                            )
                                            .map_err(|e| format!("{ctx}: {e}"))?;
                                        }
                                    }
                                    _ => {
                                        return Err(format!(
                                            "{ctx}: each ffd offset must be (ix, iy, iz, dx, dy, dz)"
                                        ))
                                    }
                                }
                            }
                        }
                        _ => return Err(format!("{ctx}: offsets must be a list of 6-tuples")),
                    }
                }
                let mut out = mesh.clone();
                lat.deform_mesh(&mut out);
                Ok(out)
            }
            "ellipsoid_recess" => {
                use crate::core::shaping::surfaces::deform_ellipsoid_recess;
                let center = kw
                    .get("center")
                    .or_else(|| kw.get("at"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: ellipsoid_recess requires center=(x,y,z)"))?
                    .as_vec3(&ctx)?;
                let radii = match kw.get("radii").or_else(|| kw.get("r")).or_else(|| pos.get(1)) {
                    Some(Val::Num(r)) => Vec3::new(*r, *r, *r),
                    Some(v) => v.as_vec3(&ctx)?,
                    None => {
                        return Err(format!(
                            "{ctx}: ellipsoid_recess requires radii=(rx,ry,rz) or scalar r"
                        ))
                    }
                };
                let dir = match kw.get("dir") {
                    Some(v) => v.as_vec3(&ctx)?,
                    None => Vec3::new(0.0, 1.0, 0.0),
                };
                let depth = kw
                    .get("depth")
                    .or_else(|| pos.get(2))
                    .ok_or(format!("{ctx}: ellipsoid_recess requires depth"))?
                    .as_num(&ctx)?;
                let mirror_x = match kw.get("mirror_x").or_else(|| kw.get("mirror")) {
                    Some(v) => v.as_bool(&ctx)?,
                    None => false,
                };
                let mut out = deform_ellipsoid_recess(&mesh, center, radii, dir, depth);
                if mirror_x && center.x.abs() > 1e-6 {
                    out = deform_ellipsoid_recess(
                        &out,
                        Vec3::new(-center.x, center.y, center.z),
                        radii,
                        Vec3::new(-dir.x, dir.y, dir.z),
                        depth,
                    );
                }
                Ok(out)
            }
            "halfspace_profile" => {
                use crate::core::shaping::surfaces::deform_halfspace_profile;
                let origin = match kw.get("origin").or_else(|| pos.first()) {
                    Some(v) => v.as_vec3(&ctx)?,
                    None => mesh.aabb().center(),
                };
                let normal = match kw.get("normal").or_else(|| pos.get(1)) {
                    Some(v) => v.as_vec3(&ctx)?,
                    None => Vec3::new(0.0, -1.0, 0.0),
                };
                let offset = match kw.get("offset").or_else(|| pos.get(2)) {
                    Some(v) => v.as_num(&ctx)?,
                    None => 0.0,
                };
                let clamp_ratio = match kw.get("clamp_ratio").or_else(|| kw.get("ratio")) {
                    Some(v) => v.as_num(&ctx)?,
                    None => 0.2,
                };
                let opposite_scale = match kw.get("opposite_scale").or_else(|| kw.get("scale")) {
                    Some(v) => v.as_vec3(&ctx)?,
                    None => Vec3::new(1.0, 1.0, 1.0),
                };
                Ok(deform_halfspace_profile(
                    &mesh,
                    origin,
                    normal,
                    offset,
                    clamp_ratio,
                    opposite_scale,
                ))
            }
            "dyntopo" => {
                use crate::core::shaping::dyntopo::{
                    dyntopo_retessellate, dyntopo_retessellate_local, DyntopoSettings,
                };
                let max_edge = kw
                    .get("max_edge")
                    .or_else(|| kw.get("max_edge_length"))
                    .or_else(|| kw.get("edge"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: dyntopo requires max_edge"))?
                    .as_num(&ctx)?;
                let voxel_size = match kw.get("voxel_size").or_else(|| kw.get("voxel")) {
                    Some(v) => v.as_num(&ctx)?,
                    None => (max_edge * 0.7).max(1e-4),
                };
                let settings = DyntopoSettings {
                    max_edge_length: max_edge,
                    voxel_size,
                };
                let center_opt = kw
                    .get("at")
                    .or_else(|| kw.get("center"))
                    .or_else(|| pos.get(1))
                    .map(|v| v.as_vec3(&ctx))
                    .transpose()?;
                let radius_opt = kw
                    .get("radius")
                    .or_else(|| kw.get("r"))
                    .or_else(|| pos.get(2))
                    .map(|v| v.as_num(&ctx))
                    .transpose()?;
                let mirror_x = kw
                    .get("mirror_x")
                    .or_else(|| kw.get("mirror"))
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                if let Some(center) = center_opt {
                    let radius =
                        radius_opt.unwrap_or_else(|| mesh.aabb().size().len() * 0.25);
                    let (mut out, _) =
                        dyntopo_retessellate_local(&mesh, center, radius, &settings, op_id)
                            .map_err(|e| format!("{ctx}: {e}"))?;
                    if mirror_x && center.x.abs() > 1e-6 {
                        let mc = Vec3::new(-center.x, center.y, center.z);
                        let (mir, _) =
                            dyntopo_retessellate_local(&out, mc, radius, &settings, op_id)
                                .map_err(|e| format!("{ctx}: {e}"))?;
                        out = mir;
                    }
                    Ok(out)
                } else {
                    dyntopo_retessellate(&mesh, &settings, op_id)
                        .map_err(|e| format!("{ctx}: {e}"))
                }
            }
            "shrinkwrap" => {
                use crate::core::shaping::surfaces::{
                    deform_cylindrical_shrinkwrap, deform_mesh_shrinkwrap,
                    deform_radial_shrinkwrap,
                };
                let mode = kw
                    .get("mode")
                    .map(|v| v.as_str(&ctx).map(|s| s.to_ascii_lowercase()))
                    .transpose()?
                    .unwrap_or_else(|| {
                        if kw.contains_key("target") || !pos.is_empty() {
                            "mesh".to_string()
                        } else {
                            "radial".to_string()
                        }
                    });
                match mode.as_str() {
                    "radial" | "sphere" => {
                        let r = kw
                            .get("r")
                            .or_else(|| kw.get("radius"))
                            .or_else(|| pos.first())
                            .ok_or(format!("{ctx}: shrinkwrap radial requires r/radius"))?
                            .as_num(&ctx)?;
                        let center = match kw.get("center").or_else(|| kw.get("at")) {
                            Some(v) => v.as_vec3(&ctx)?,
                            None => Vec3::ZERO,
                        };
                        let strength = match kw.get("strength").or_else(|| kw.get("factor")) {
                            Some(v) => v.as_num(&ctx)?,
                            None => 1.0,
                        };
                        Ok(deform_radial_shrinkwrap(&mesh, r, center, strength))
                    }
                    "cylindrical" | "cylinder" => {
                        let min_r = kw
                            .get("r")
                            .or_else(|| kw.get("radius"))
                            .or_else(|| kw.get("min_radius"))
                            .or_else(|| pos.first())
                            .ok_or(format!("{ctx}: shrinkwrap cylindrical requires r/min_radius"))?
                            .as_num(&ctx)?;
                        Ok(deform_cylindrical_shrinkwrap(&mesh, min_r))
                    }
                    "mesh" | "surface" | "nearest" | "project" => {
                        let target_v = kw
                            .get("target")
                            .or_else(|| kw.get("other"))
                            .or_else(|| pos.first())
                            .cloned()
                            .ok_or(format!("{ctx}: shrinkwrap requires target=<mesh>"))?;
                        let target = self.mesh_or_union(target_v, &ctx)?;
                        let offset = match kw.get("offset").or_else(|| pos.get(1)) {
                            Some(v) => v.as_num(&ctx)?,
                            None => 0.0,
                        };
                        let strength = match kw.get("strength").or_else(|| kw.get("factor")) {
                            Some(v) => v.as_num(&ctx)?,
                            None => 1.0,
                        };
                        let max_dist = match kw.get("max_dist").or_else(|| kw.get("dist")) {
                            Some(v) => v.as_num(&ctx)?,
                            None => 0.0,
                        };
                        let ray_dir = kw.get("dir").map(|v| v.as_vec3(&ctx)).transpose()?;
                        let preserve_thickness = kw
                            .get("preserve_thickness")
                            .or_else(|| kw.get("keep_thickness"))
                            .map(|v| v.as_bool(&ctx))
                            .transpose()?
                            .unwrap_or(false);
                        Ok(deform_mesh_shrinkwrap(
                            &mesh,
                            &target,
                            offset,
                            strength,
                            max_dist,
                            ray_dir,
                            preserve_thickness,
                        ))
                    }
                    other => Err(format!(
                        "{ctx}: unknown shrinkwrap mode '{other}' (expected mesh|radial|cylindrical)"
                    )),
                }
            }
            "deform" => {
                let mode = kw
                    .get("mode")
                    .or_else(|| pos.first())
                    .ok_or(format!(
                        "{ctx}: missing deform mode (bend|twist|taper|stretch|curve|lattice)"
                    ))?
                    .as_str(&ctx)?;
                let slots: Option<&[&str]> = match mode.to_lowercase().as_str() {
                    "curve" => Some(&["mode", "path", "axis"]),
                    "lattice" => Some(&["mode", "corners"]),
                    "bend" | "twist" => Some(&["mode", "axis", "angle"]),
                    "taper" | "stretch" => Some(&["mode", "axis", "factor"]),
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
                        let axis_val = kw.get("axis").or_else(|| pos.get(2));
                        let (axis, neg_from_str) = match axis_val {
                            Some(Val::Str(s)) => {
                                let t = s.trim().to_ascii_lowercase();
                                if let Some(ch) = t.strip_prefix('-') {
                                    let c = ch.chars().next().ok_or_else(|| format!("{ctx}: empty deform axis"))?;
                                    (c, true)
                                } else {
                                    (axis_letter(axis_val, &ctx)?, false)
                                }
                            }
                            _ => (axis_letter(axis_val, &ctx)?, false),
                        };
                        let negative = neg_from_str
                            || kw
                                .get("negative")
                                .or_else(|| kw.get("axis_negative"))
                                .map(|v| v.as_bool(&ctx))
                                .transpose()?
                                .unwrap_or(false);
                        let stretch = kw
                            .get("stretch")
                            .map(|v| v.as_bool(&ctx))
                            .transpose()?
                            .unwrap_or(true);
                        let radii: Option<Vec<f64>> = kw
                            .get("radii")
                            .map(|v| match v {
                                Val::List(items) => {
                                    items.iter().map(|it| it.as_num(&ctx)).collect::<Result<Vec<_>, _>>()
                                }
                                _ => Err(format!("{ctx}: radii must be list of numbers")),
                            })
                            .transpose()?;
                        let tilts: Option<Vec<f64>> = kw
                            .get("tilts")
                            .or_else(|| kw.get("tilts_deg"))
                            .map(|v| match v {
                                Val::List(items) => {
                                    items.iter().map(|it| it.as_num(&ctx)).collect::<Result<Vec<_>, _>>()
                                }
                                _ => Err(format!("{ctx}: tilts must be list of numbers")),
                            })
                            .transpose()?;
                        crate::core::deform::deform_curve_ex(
                            &mesh,
                            &path,
                            axis,
                            negative,
                            radii.as_deref(),
                            tilts.as_deref(),
                            stretch,
                            op_id,
                        )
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
                        let sm = parse_sculpt_mode(mode, &ctx)?;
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
                        let origin = kw
                            .get("origin")
                            .map(|v| v.as_vec3(&ctx))
                            .transpose()?;
                        let amount_is_radians = kw
                            .get("radians")
                            .or_else(|| kw.get("amount_is_radians"))
                            .map(|v| v.as_bool(&ctx))
                            .transpose()?
                            .unwrap_or(false);
                        if origin.is_some() || amount_is_radians {
                            let opts = crate::core::deform::SimpleDeformOptions {
                                origin,
                                amount_is_radians,
                                allow_negative_scale: true,
                                ..crate::core::deform::SimpleDeformOptions::default()
                            };
                            crate::core::deform::deform_simple_opts(
                                &mesh, mode, axis, angle, factor, subdivs, &opts, op_id,
                            )
                            .map_err(|e| format!("{ctx}: {e}"))
                        } else {
                            crate::core::deform::deform_simple(
                                &mesh, mode, axis, angle, factor, subdivs, op_id,
                            )
                            .map_err(|e| format!("{ctx}: {e}"))
                        }
                    }
                }
            }
            "unwrap" | "uv" => {
                let mode = kw
                    .get("mode")
                    .map(|v| v.as_str(&ctx))
                    .transpose()?
                    .unwrap_or("lscm")
                    .to_ascii_lowercase();
                if mode == "planar" {
                    let axis = kw
                        .get("axis")
                        .map(|v| v.as_str(&ctx))
                        .transpose()?
                        .unwrap_or("-y")
                        .to_ascii_lowercase();
                    let only_front = kw
                        .get("only_front")
                        .or_else(|| kw.get("front_only"))
                        .map(|v| v.as_bool(&ctx))
                        .transpose()?
                        .unwrap_or(false);
                    let bb = mesh.aabb();
                    let sz = bb.size();
                    let sx = sz.x.max(1e-6);
                    let sy = sz.y.max(1e-6);
                    let sz_l = sz.z.max(1e-6);
                    let view_dir = match axis.as_str() {
                        "x" | "+x" => crate::math::Vec3::new(1.0, 0.0, 0.0),
                        "-x" => crate::math::Vec3::new(-1.0, 0.0, 0.0),
                        "y" | "+y" => crate::math::Vec3::new(0.0, 1.0, 0.0),
                        "-y" => crate::math::Vec3::new(0.0, -1.0, 0.0),
                        "z" | "+z" => crate::math::Vec3::new(0.0, 0.0, 1.0),
                        "-z" => crate::math::Vec3::new(0.0, 0.0, -1.0),
                        _ => {
                            return Err(format!(
                                "{ctx}: uv planar axis must be x, -x, y, -y, z, or -z"
                            ))
                        }
                    };
                    for fi in 0..mesh.faces.len() {
                        let fnrm = mesh.face_normal(fi);
                        let is_back = only_front && fnrm.dot(view_dir) <= 0.0;
                        let verts = mesh.faces[fi].verts.clone();
                        let mut uvs = Vec::with_capacity(verts.len());
                        for vi in verts {
                            if is_back {
                                uvs.push([0.005, 0.005]);
                                continue;
                            }
                            let p = mesh.verts[vi];
                            let (u, v) = match axis.as_str() {
                                "-y" => ((p.x - bb.min.x) / sx, (p.z - bb.min.z) / sz_l),
                                "y" | "+y" => ((bb.max.x - p.x) / sx, (p.z - bb.min.z) / sz_l),
                                "x" | "+x" => ((p.y - bb.min.y) / sy, (p.z - bb.min.z) / sz_l),
                                "-x" => ((bb.max.y - p.y) / sy, (p.z - bb.min.z) / sz_l),
                                "z" | "+z" => ((p.x - bb.min.x) / sx, (p.y - bb.min.y) / sy),
                                _ => ((p.x - bb.min.x) / sx, (bb.max.y - p.y) / sy),
                            };
                            uvs.push([u.clamp(0.001, 0.999) as f32, v.clamp(0.001, 0.999) as f32]);
                        }
                        mesh.faces[fi].uvs = uvs;
                    }
                    return Ok(mesh);
                }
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
                if let Some(av) = kw.get("at").or_else(|| kw.get("center")) {
                    params.at = Some(av.as_vec3(&ctx)?);
                }
                if let Some(rv) = kw.get("radius").or_else(|| kw.get("r")) {
                    params.radius = Some(match rv {
                        Val::Num(n) => Vec3::new(*n, *n, *n),
                        _ => rv.as_vec3(&ctx)?,
                    });
                }
                if let Some(sv) = kw.get("strength").or_else(|| kw.get("factor")) {
                    params.strength = sv.as_num(&ctx)? as f32;
                }
                if let Some(mx) = kw.get("mirror_x") {
                    params.mirror_x = mx.as_bool(&ctx)?;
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
                let use_merge = kw
                    .get("use_merge")
                    .or_else(|| kw.get("merge"))
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                let merge_factor = kw
                    .get("merge_factor")
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.5);
                let twist_offset = kw
                    .get("twist")
                    .or_else(|| kw.get("twist_offset"))
                    .map(|v| v.as_num(&ctx).and_then(|n| whole_int(n, &ctx)))
                    .transpose()?
                    .unwrap_or(0) as isize;
                let opts = crate::core::ops::BridgeOptions {
                    segs,
                    profile,
                    use_merge,
                    merge_factor,
                    twist_offset,
                };
                if kw.contains_key("verts_a") || kw.contains_key("edges_a") {
                    let resolve_loop = |v_key: &str, e_key: &str| -> Result<Vec<usize>, String> {
                        if let Some(v) = kw.get(v_key) {
                            return v.as_usize_list(&ctx);
                        }
                        let es = kw
                            .get(e_key)
                            .ok_or_else(|| format!("{ctx}: missing '{e_key}' (or '{v_key}')"))?
                            .as_str(&ctx)?;
                        let esel = EdgeSelector::parse_simple(es).map_err(|e| format!("{ctx}: {e}"))?;
                        let edges = esel.select(&mesh);
                        if edges.is_empty() {
                            return Err(format!("{ctx}: selector '{e_key}={es}' matched no edges"));
                        }
                        let mut adj: std::collections::BTreeMap<usize, Vec<usize>> =
                            std::collections::BTreeMap::new();
                        for (u, v) in edges {
                            adj.entry(u).or_default().push(v);
                            adj.entry(v).or_default().push(u);
                        }
                        let start = match adj
                            .iter()
                            .find(|(_, nbrs)| nbrs.len() == 1)
                            .map(|(&k, _)| k)
                            .or_else(|| adj.keys().next().copied())
                        {
                            Some(s) => s,
                            None => return Err(format!("{ctx}: selector '{e_key}={es}' matched no edges")),
                        };
                        let mut ordered = vec![start];
                        let mut visited = std::collections::BTreeSet::from([start]);
                        let mut curr = start;
                        while let Some(&next) = adj
                            .get(&curr)
                            .and_then(|ns| ns.iter().find(|n| !visited.contains(n)))
                        {
                            visited.insert(next);
                            ordered.push(next);
                            curr = next;
                        }
                        Ok(ordered)
                    };
                    let loop_a = resolve_loop("verts_a", "edges_a")?;
                    let loop_b = resolve_loop("verts_b", "edges_b")?;
                    crate::core::ops::bridge_edge_loops(&mesh, &loop_a, &loop_b, opts, op_id)
                        .map_err(|e| format!("{ctx}: {e}"))
                } else {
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
                    crate::core::ops::bridge_face_loops_ex(&mesh, &sel_a, &sel_b, opts, op_id)
                        .map_err(|e| format!("{ctx}: {e}"))
                }
            }
            "knife" => {
                let pts = kw
                    .get("points")
                    .or_else(|| kw.get("pts"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing points=[(x,y,z),...]"))?
                    .as_vec3_list(&ctx)?;
                crate::core::ops::knife_cut(&mesh, &pts, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))
            }
            "join_triangles" => {
                let sel_s = kw
                    .get("edges")
                    .or_else(|| kw.get("faces"))
                    .or_else(|| pos.first())
                    .map(|v| v.as_str(&ctx))
                    .transpose()?
                    .unwrap_or("all");
                let sel = EdgeSelector::parse_simple(sel_s).map_err(|e| format!("{ctx}: {e}"))?;
                let face_deg = kw
                    .get("max_face_angle")
                    .or_else(|| pos.get(1))
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(40.0);
                let shape_deg = kw
                    .get("max_shape_angle")
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(40.0);
                let delimit = crate::core::ops::JoinDelimit {
                    material: kw.get("material").map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(false),
                    uv: kw.get("uv").map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(false),
                    sharp: kw.get("sharp").map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(false),
                    seam: kw.get("seam").map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(false),
                };
                crate::core::ops::join_triangles_delimited(
                    &mesh,
                    &sel,
                    face_deg.to_radians(),
                    shape_deg.to_radians(),
                    delimit,
                    op_id,
                )
                .map_err(|e| format!("{ctx}: {e}"))
            }
            "dissolve_limited" => {
                let sel_s = kw
                    .get("edges")
                    .or_else(|| kw.get("faces"))
                    .or_else(|| pos.first())
                    .map(|v| v.as_str(&ctx))
                    .transpose()?
                    .unwrap_or("all");
                let sel = EdgeSelector::parse_simple(sel_s).map_err(|e| format!("{ctx}: {e}"))?;
                let angle_limit_deg = kw
                    .get("angle")
                    .or_else(|| kw.get("angle_limit_deg"))
                    .or_else(|| pos.get(1))
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(5.0);
                let opts = crate::core::ops::DissolveLimitedOptions {
                    angle_limit_deg,
                    delimit_material: kw.get("material").map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(false),
                    delimit_uv: kw.get("uv").map(|v| v.as_bool(&ctx)).transpose()?.unwrap_or(false),
                };
                crate::core::ops::dissolve_limited(&mesh, &sel, opts, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))
            }
            "subdivide_edgering" => {
                let sel_s = kw
                    .get("edges")
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing edges selector"))?
                    .as_str(&ctx)?;
                let sel = EdgeSelector::parse_simple(sel_s).map_err(|e| format!("{ctx}: {e}"))?;
                let cuts = whole_count(
                    kw.get("cuts")
                        .or_else(|| pos.get(1))
                        .map(|v| v.as_num(&ctx))
                        .transpose()?
                        .unwrap_or(1.0),
                    &ctx,
                )?;
                crate::core::ops::subdivide_edgering(&mesh, &sel, cuts, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))
            }
            "subdivide_fractal" => {
                let sel_s = kw
                    .get("faces")
                    .or_else(|| pos.first())
                    .map(|v| v.as_str(&ctx))
                    .transpose()?
                    .unwrap_or("all");
                let sel = FaceSelector::parse_simple(sel_s).map_err(|e| format!("{ctx}: {e}"))?;
                let iterations = whole_count(
                    kw.get("iterations")
                        .or_else(|| kw.get("iters"))
                        .or_else(|| pos.get(1))
                        .map(|v| v.as_num(&ctx))
                        .transpose()?
                        .unwrap_or(1.0),
                    &ctx,
                )?;
                let noise = kw
                    .get("noise")
                    .or_else(|| pos.get(2))
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.1);
                let seed = kw
                    .get("seed")
                    .or_else(|| pos.get(3))
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(42.0)
                    .max(0.0) as u64;
                crate::core::ops::subdivide_fractal(&mesh, &sel, iterations, noise, seed, op_id)
                    .map_err(|e| format!("{ctx}: {e}"))
            }
            "sculpt" => {
                let mode_s = kw
                    .get("mode")
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing sculpt mode"))?
                    .as_str(&ctx)?;
                let sm = parse_sculpt_mode(mode_s, &ctx)?;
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
                let falloff = kw
                    .get("falloff")
                    .map(|v| v.as_str(&ctx).and_then(|s| parse_sculpt_falloff(s, &ctx)))
                    .transpose()?
                    .unwrap_or_default();
                let cavity_automask = kw
                    .get("cavity")
                    .or_else(|| kw.get("cavity_automask"))
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.0);
                let cavity_invert = kw
                    .get("cavity_invert")
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                let boundary_deform = kw
                    .get("boundary_deform")
                    .map(|v| v.as_str(&ctx).and_then(|s| parse_boundary_deform(s, &ctx)))
                    .transpose()?
                    .unwrap_or_default();
                let elastic_deform = kw
                    .get("elastic_deform")
                    .or_else(|| kw.get("elastic_type"))
                    .map(|v| v.as_str(&ctx).and_then(|s| parse_elastic_deform(s, &ctx)))
                    .transpose()?
                    .unwrap_or_default();
                let crease_pinch_factor = kw
                    .get("pinch")
                    .or_else(|| kw.get("crease_pinch_factor"))
                    .map(|v| v.as_num(&ctx))
                    .transpose()?
                    .unwrap_or(0.0);
                let mirror_x = kw
                    .get("mirror_x")
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(false);
                let max_edge_opt = kw
                    .get("max_edge")
                    .or_else(|| kw.get("max_edge_length"))
                    .map(|v| v.as_num(&ctx))
                    .transpose()?;
                let dyntopo_flag = kw
                    .get("dyntopo")
                    .map(|v| v.as_bool(&ctx))
                    .transpose()?
                    .unwrap_or(max_edge_opt.is_some());
                let voxel_size_opt = kw
                    .get("voxel_size")
                    .or_else(|| kw.get("voxel"))
                    .map(|v| v.as_num(&ctx))
                    .transpose()?;
                let dyntopo_settings = if dyntopo_flag {
                    let me = max_edge_opt.unwrap_or_else(|| (radius * 0.25).max(1e-4));
                    Some(crate::core::shaping::dyntopo::DyntopoSettings {
                        max_edge_length: me,
                        voxel_size: voxel_size_opt.unwrap_or_else(|| (me * 0.7).max(1e-4)),
                    })
                } else {
                    None
                };
                let path_opt = kw.get("path").map(|v| v.as_vec3_list(&ctx)).transpose()?;
                let params = crate::core::deform::SculptParams {
                    falloff,
                    mask: None,
                    restrict_seed: None,
                    cavity_automask,
                    cavity_invert,
                    boundary_deform,
                    elastic_deform,
                    crease_pinch_factor,
                    ..Default::default()
                };
                if let Some(path) = path_opt {
                    let first = crate::core::deform::deform_sculpt_stroke(
                        &mesh,
                        sm,
                        &path,
                        radius,
                        strength,
                        dir,
                        subdivs,
                        params.clone(),
                        op_id,
                    )
                    .map_err(|e| format!("{ctx}: {e}"))?;
                    let mut out = if mirror_x && path.iter().any(|p| p.x.abs() > 1e-6) {
                        let m_path: Vec<Vec3> =
                            path.iter().map(|p| Vec3::new(-p.x, p.y, p.z)).collect();
                        let m_dir = Vec3::new(-dir.x, dir.y, dir.z);
                        crate::core::deform::deform_sculpt_stroke(
                            &first, sm, &m_path, radius, strength, m_dir, 0, params, op_id,
                        )
                        .map_err(|e| format!("{ctx}: {e}"))?
                    } else {
                        first
                    };
                    if let Some(ds) = dyntopo_settings {
                        if crate::core::shaping::dyntopo::brush_supports_dyntopo(sm) {
                            for p in &path {
                                let (r1, _) =
                                    crate::core::shaping::dyntopo::dyntopo_retessellate_local(
                                        &out, *p, radius, &ds, op_id,
                                    )
                                    .map_err(|e| format!("{ctx}: {e}"))?;
                                out = r1;
                                if mirror_x && p.x.abs() > 1e-6 {
                                    let mp = Vec3::new(-p.x, p.y, p.z);
                                    let (r2, _) =
                                        crate::core::shaping::dyntopo::dyntopo_retessellate_local(
                                            &out, mp, radius, &ds, op_id,
                                        )
                                        .map_err(|e| format!("{ctx}: {e}"))?;
                                    out = r2;
                                }
                            }
                        }
                    }
                    Ok(out)
                } else {
                    let first = crate::core::deform::deform_sculpt_ex(
                        &mesh,
                        sm,
                        center,
                        radius,
                        strength,
                        dir,
                        subdivs,
                        params.clone(),
                        op_id,
                    )
                    .map_err(|e| format!("{ctx}: {e}"))?;
                    let mut out = if mirror_x && center.x.abs() > 1e-6 {
                        let m_center = Vec3::new(-center.x, center.y, center.z);
                        let m_dir = Vec3::new(-dir.x, dir.y, dir.z);
                        crate::core::deform::deform_sculpt_ex(
                            &first, sm, m_center, radius, strength, m_dir, 0, params, op_id,
                        )
                        .map_err(|e| format!("{ctx}: {e}"))?
                    } else {
                        first
                    };
                    if let Some(ds) = dyntopo_settings {
                        if crate::core::shaping::dyntopo::brush_supports_dyntopo(sm) {
                            let (r1, _) =
                                crate::core::shaping::dyntopo::dyntopo_retessellate_local(
                                    &out, center, radius, &ds, op_id,
                                )
                                .map_err(|e| format!("{ctx}: {e}"))?;
                            out = r1;
                            if mirror_x && center.x.abs() > 1e-6 {
                                let mc = Vec3::new(-center.x, center.y, center.z);
                                let (r2, _) =
                                    crate::core::shaping::dyntopo::dyntopo_retessellate_local(
                                        &out, mc, radius, &ds, op_id,
                                    )
                                    .map_err(|e| format!("{ctx}: {e}"))?;
                                out = r2;
                            }
                        }
                    }
                    Ok(out)
                }
            }
            "extract_face_set" => {
                let ids = kw
                    .get("ids")
                    .or_else(|| kw.get("id"))
                    .or_else(|| kw.get("set_id"))
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing face set id(s)"))?
                    .as_u32_list(&ctx)?;
                crate::core::deform::extract_face_sets(&mesh, &ids)
                    .map_err(|e| format!("{ctx}: {e}"))
            }
            "laplacian_deform" => {
                let anchors = kw
                    .get("anchors")
                    .or_else(|| pos.first())
                    .ok_or(format!("{ctx}: missing anchors=[i,...]"))?
                    .as_usize_list(&ctx)?;
                let offsets = kw.get("offsets").map(|v| v.as_vec3_list(&ctx)).transpose()?;
                let targets = kw
                    .get("targets")
                    .or_else(|| if offsets.is_none() { pos.get(1) } else { None })
                    .map(|v| v.as_vec3_list(&ctx))
                    .transpose()?;
                let iterations = whole_count(
                    kw.get("iterations")
                        .or_else(|| kw.get("repeat"))
                        .or_else(|| pos.get(2))
                        .map(|v| v.as_num(&ctx))
                        .transpose()?
                        .unwrap_or(1.0),
                    &ctx,
                )?;
                let mut deformed = mesh.clone();
                if let Some(offs) = offsets {
                    if offs.len() != anchors.len() {
                        return Err(format!(
                            "{ctx}: offsets count ({}) must match anchors ({})",
                            offs.len(),
                            anchors.len()
                        ));
                    }
                    for (&a, off) in anchors.iter().zip(offs.iter()) {
                        if a >= deformed.verts.len() {
                            return Err(format!("{ctx}: anchor index {a} out of range"));
                        }
                        deformed.verts[a] = deformed.verts[a] + *off;
                    }
                } else if let Some(targs) = targets {
                    if targs.len() != anchors.len() {
                        return Err(format!(
                            "{ctx}: targets count ({}) must match anchors ({})",
                            targs.len(),
                            anchors.len()
                        ));
                    }
                    for (&a, targ) in anchors.iter().zip(targs.iter()) {
                        if a >= deformed.verts.len() {
                            return Err(format!("{ctx}: anchor index {a} out of range"));
                        }
                        deformed.verts[a] = *targ;
                    }
                } else {
                    return Err(format!(
                        "{ctx}: missing offsets=[(dx,dy,dz),...] or targets=[(x,y,z),...]"
                    ));
                }
                crate::modifiers::apply_laplacian_deform(
                    &deformed,
                    &mesh.verts,
                    &anchors,
                    iterations,
                )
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
