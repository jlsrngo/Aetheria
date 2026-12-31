use super::prelude::*;
use super::*;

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

pub(super) fn parse_sculpt_mode(s: &str, ctx: &str) -> Result<crate::core::deform::SculptMode, String> {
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
    pub(crate) fn apply_pipe_op_organic(
        &mut self,
        mesh: PolyMesh,
        op_name: &str,
        pos: Vec<Val>,
        kw: HashMap<String, Val>,
        ctx: &str,
        op_id: u32,
    ) -> Result<PolyMesh, String> {
        match op_name {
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
            other => Err(format!("{ctx}: unknown organic pipe op '{other}'")),
        }
    }
}
