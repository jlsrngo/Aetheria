use super::*;
use crate::core::boolean::BoolOp;
use crate::core::math::Vec3;
use crate::core::shaping::deform::sculpt::{
    deform_sculpt_stroke, SculptFalloff, SculptMode, SculptParams,
};
use crate::core::PolyMesh;
use std::collections::{BTreeMap, BTreeSet};

fn extract_mesh(val: GeoValue, node_id: &str) -> Result<PolyMesh, String> {
    match val {
        GeoValue::Mesh(m) => Ok(m),
        GeoValue::Attributed { mesh, .. } => Ok(mesh),
        _ => Err(format!("[CHECK] node '{node_id}' expected Mesh input")),
    }
}

fn parse_bool_op(op: &str, node_id: &str) -> Result<BoolOp, String> {
    match op.trim().to_ascii_lowercase().as_str() {
        "union" | "add" => Ok(BoolOp::Union),
        "diff" | "difference" | "sub" | "subtract" | "cut" => Ok(BoolOp::Difference),
        "intersect" | "intersection" => Ok(BoolOp::Intersect),
        other => Err(format!(
            "[CHECK] SmoothBoolean '{node_id}': unknown op '{other}' (expected union|diff|intersect)"
        )),
    }
}

fn parse_sculpt_mode(mode: &str, node_id: &str) -> Result<SculptMode, String> {
    match mode.trim().to_ascii_lowercase().as_str() {
        "inflate" => Ok(SculptMode::Inflate),
        "grab" => Ok(SculptMode::Grab),
        "pinch" => Ok(SculptMode::Pinch),
        "flatten" => Ok(SculptMode::Flatten),
        "crease" => Ok(SculptMode::Crease),
        "smooth" => Ok(SculptMode::Smooth),
        "clay" => Ok(SculptMode::Clay),
        "clay_strips" => Ok(SculptMode::ClayStrips),
        "clay_thumb" => Ok(SculptMode::ClayThumb),
        "layer" => Ok(SculptMode::Layer),
        "draw" => Ok(SculptMode::Draw),
        "draw_sharp" => Ok(SculptMode::DrawSharp),
        "fill" => Ok(SculptMode::Fill),
        "scrape" => Ok(SculptMode::Scrape),
        "multiplane_scrape" => Ok(SculptMode::MultiplaneScrape),
        "plane" => Ok(SculptMode::Plane),
        "trim" => Ok(SculptMode::Trim),
        "surface_smooth" => Ok(SculptMode::SurfaceSmooth),
        "enhance_details" => Ok(SculptMode::EnhanceDetails),
        "slide_relax" => Ok(SculptMode::SlideRelax),
        "blob" => Ok(SculptMode::Blob),
        "snake_hook" => Ok(SculptMode::SnakeHook),
        "thumb" => Ok(SculptMode::Thumb),
        "nudge" => Ok(SculptMode::Nudge),
        "rake" => Ok(SculptMode::Rake),
        other => Err(format!(
            "[CHECK] SculptOp '{node_id}': unknown sculpt mode '{other}'"
        )),
    }
}

fn parse_sculpt_falloff(falloff: Option<&str>, node_id: &str) -> Result<SculptFalloff, String> {
    let Some(raw) = falloff.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(SculptFalloff::default());
    };
    match raw.to_ascii_lowercase().as_str() {
        "wendland" | "wendland_c2" => Ok(SculptFalloff::WendlandC2),
        "smooth" | "smoothstep" => Ok(SculptFalloff::Smooth),
        "smoother" => Ok(SculptFalloff::Smoother),
        "root" => Ok(SculptFalloff::Root),
        "quadratic" => Ok(SculptFalloff::Quadratic),
        "sharp" => Ok(SculptFalloff::Sharp),
        "pow4" => Ok(SculptFalloff::Pow4),
        "inv_square" => Ok(SculptFalloff::InvSquare),
        "linear" => Ok(SculptFalloff::Linear),
        "sphere" => Ok(SculptFalloff::Sphere),
        "cosine" => Ok(SculptFalloff::Cosine),
        "constant" => Ok(SculptFalloff::Constant),
        other => Err(format!(
            "[CHECK] SurfaceSculpt '{node_id}': unknown falloff '{other}'"
        )),
    }
}

pub(crate) fn eval_organic_node(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    match kind {
        GeoNodeKind::QuadSphere {
            radius,
            subdivisions,
        } => {
            let sub = (*subdivisions).clamp(0, 5);
            let m = crate::core::primitives::make_quadsphere(*radius, sub, 1)?;
            Ok(GeoValue::Mesh(m))
        }
        GeoNodeKind::HeadForm(params) => {
            let m = crate::core::primitives::make_head_form(params, 1)?;
            Ok(GeoValue::Mesh(m))
        }
        GeoNodeKind::TaperedTube {
            points,
            radius,
            r_start,
            r_end,
            mid_scale,
            aspect,
            segs,
            closed,
        } => {
            let pts: Vec<Vec3> = points.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect();
            let rs = r_start.unwrap_or(*radius);
            let re = r_end.unwrap_or(*radius);
            let m = crate::core::primitives::make_tube_ex(
                &pts,
                *radius,
                rs,
                re,
                *mid_scale,
                *aspect,
                *segs,
                *closed,
                1,
            )?;
            Ok(GeoValue::Mesh(m))
        }
        GeoNodeKind::SmoothBoolean {
            a,
            b,
            op,
            blend,
            voxel_size,
        } => {
            let ma = extract_mesh(graph.eval_node(a, external, visiting, cache)?, node_id)?;
            let mb = extract_mesh(graph.eval_node(b, external, visiting, cache)?, node_id)?;
            let bop = parse_bool_op(op, node_id)?;
            let mut out = if *blend > 1e-6 {
                crate::core::remesh::sdf_boolean_blend(&ma, &mb, bop, *blend, *voxel_size, 1)?
            } else {
                crate::core::boolean::boolean_op(&ma, &mb, bop, None, 1)?
            };
            out.smooth_angle_deg = Some(80.0);
            Ok(GeoValue::Mesh(out))
        }
        GeoNodeKind::MirrorMesh {
            input,
            axis,
            use_clip,
            merge_threshold,
            union,
        } => {
            let mesh = extract_mesh(graph.eval_node(input, external, visiting, cache)?, node_id)?;
            let ax = axis.trim().chars().next().unwrap_or('x');
            let out = crate::core::ops::mirror_mesh_ex(
                &mesh,
                ax,
                *use_clip,
                *merge_threshold,
                *union,
                1,
            )?;
            Ok(GeoValue::Mesh(out))
        }
        GeoNodeKind::EllipsoidRecess {
            input,
            center,
            radii,
            dir,
            depth,
            mirror_x,
        } => {
            let mesh = extract_mesh(graph.eval_node(input, external, visiting, cache)?, node_id)?;
            let c = Vec3::new(center[0], center[1], center[2]);
            let r = Vec3::new(radii[0], radii[1], radii[2]);
            let d = Vec3::new(dir[0], dir[1], dir[2]);
            let mut out = crate::core::shaping::surfaces::deform_ellipsoid_recess(&mesh, c, r, d, *depth);
            if *mirror_x && c.x.abs() > 1e-7 {
                let cm = Vec3::new(-c.x, c.y, c.z);
                let dm = Vec3::new(-d.x, d.y, d.z);
                out = crate::core::shaping::surfaces::deform_ellipsoid_recess(&out, cm, r, dm, *depth);
            }
            Ok(GeoValue::Mesh(out))
        }
        GeoNodeKind::SculptOp {
            input,
            mode,
            at,
            path,
            radius,
            strength,
            dir,
            mirror_x,
            subdivs,
        } => {
            let mesh = extract_mesh(graph.eval_node(input, external, visiting, cache)?, node_id)?;
            let sm = parse_sculpt_mode(mode, node_id)?;
            let d = Vec3::new(dir[0], dir[1], dir[2]);
            let pts: Vec<Vec3> = if !path.is_empty() {
                path.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect()
            } else if let Some(p) = at {
                vec![Vec3::new(p[0], p[1], p[2])]
            } else {
                return Err(format!(
                    "[CHECK] SculptOp '{node_id}' requires 'at' or non-empty 'path'"
                ));
            };
            let mut out = deform_sculpt_stroke(
                &mesh,
                sm,
                &pts,
                *radius,
                *strength,
                d,
                *subdivs,
                SculptParams::default(),
                1,
            )?;
            if *mirror_x && pts.iter().any(|p| p.x.abs() > 1e-7) {
                let mpts: Vec<Vec3> = pts.iter().map(|p| Vec3::new(-p.x, p.y, p.z)).collect();
                let dm = Vec3::new(-d.x, d.y, d.z);
                out = deform_sculpt_stroke(
                    &out,
                    sm,
                    &mpts,
                    *radius,
                    *strength,
                    dm,
                    *subdivs,
                    SculptParams::default(),
                    1,
                )?;
            }
            Ok(GeoValue::Mesh(out))
        }
        GeoNodeKind::Shrinkwrap {
            input,
            target,
            offset,
            strength,
            max_dist,
            dir,
            preserve_thickness,
        } => {
            let mesh = extract_mesh(graph.eval_node(input, external, visiting, cache)?, node_id)?;
            let tgt = extract_mesh(graph.eval_node(target, external, visiting, cache)?, node_id)?;
            let rdir = dir.map(|v| Vec3::new(v[0], v[1], v[2]));
            let out = crate::core::shaping::surfaces::deform_mesh_shrinkwrap(
                &mesh,
                &tgt,
                *offset,
                *strength,
                *max_dist,
                rdir,
                *preserve_thickness,
            );
            Ok(GeoValue::Mesh(out))
        }
        GeoNodeKind::ModifierStack { input, stack } => {
            let mesh = extract_mesh(graph.eval_node(input, external, visiting, cache)?, node_id)?;
            let out = stack.evaluate(&mesh, 1)?;
            Ok(GeoValue::Mesh(out))
        }
        GeoNodeKind::SmoothUnion {
            inputs,
            blend,
            voxel_size,
        } => {
            if inputs.is_empty() {
                return Err(format!("[CHECK] SmoothUnion '{node_id}' requires non-empty inputs"));
            }
            let mut meshes = Vec::with_capacity(inputs.len());
            for inp in inputs {
                meshes.push(extract_mesh(
                    graph.eval_node(inp, external, visiting, cache)?,
                    node_id,
                )?);
            }
            let refs: Vec<&PolyMesh> = meshes.iter().collect();
            let mut out = crate::core::remesh::sdf_smooth_union_many(&refs, *blend, *voxel_size, 1)?;
            out.smooth_angle_deg = Some(80.0);
            Ok(GeoValue::Mesh(out))
        }
        GeoNodeKind::SurfaceTube {
            target,
            points,
            bbox_relative,
            dir,
            offset,
            offset_start,
            offset_end,
            subdivide_path,
            radius,
            r_start,
            r_end,
            mid_scale,
            aspect,
            segs,
            closed,
            mirror_x,
            max_dist,
        } => {
            let tgt = extract_mesh(graph.eval_node(target, external, visiting, cache)?, node_id)?;
            let pts: Vec<Vec3> = points.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect();
            let rdir = dir.map(|v| Vec3::new(v[0], v[1], v[2]));
            let rs = r_start.unwrap_or(*radius);
            let re = r_end.unwrap_or(*radius);
            let os = offset_start.unwrap_or(*offset);
            let oe = offset_end.unwrap_or(*offset);
            let out = crate::core::shaping::surfaces::make_surface_tube(
                &tgt,
                &pts,
                *bbox_relative,
                rdir,
                os,
                oe,
                *subdivide_path,
                *radius,
                rs,
                re,
                *mid_scale,
                *aspect,
                *segs,
                *closed,
                *mirror_x,
                *max_dist,
                1,
            )?;
            Ok(GeoValue::Mesh(out))
        }
        GeoNodeKind::PlaceOnSurface {
            input,
            target,
            at,
            bbox_relative,
            dir,
            offset,
            align_normal,
            align_axis,
            mirror_x,
            max_dist,
        } => {
            let mesh = extract_mesh(graph.eval_node(input, external, visiting, cache)?, node_id)?;
            let tgt = extract_mesh(graph.eval_node(target, external, visiting, cache)?, node_id)?;
            let rdir = dir.map(|v| Vec3::new(v[0], v[1], v[2]));
            let out = crate::core::shaping::surfaces::place_mesh_on_surface(
                &mesh,
                &tgt,
                Vec3::new(at[0], at[1], at[2]),
                *bbox_relative,
                rdir,
                *offset,
                *align_normal,
                Vec3::new(align_axis[0], align_axis[1], align_axis[2]),
                *mirror_x,
                *max_dist,
            );
            Ok(GeoValue::Mesh(out))
        }
        GeoNodeKind::SurfaceRecess {
            input,
            at,
            bbox_relative,
            ray_dir,
            radii,
            dir,
            depth,
            mirror_x,
            max_dist,
        } => {
            let mesh = extract_mesh(graph.eval_node(input, external, visiting, cache)?, node_id)?;
            let rdir = ray_dir.map(|v| Vec3::new(v[0], v[1], v[2]));
            let pdir = dir.map(|v| Vec3::new(v[0], v[1], v[2]));
            let out = crate::core::shaping::surfaces::deform_surface_recess(
                &mesh,
                Vec3::new(at[0], at[1], at[2]),
                *bbox_relative,
                rdir,
                Vec3::new(radii[0], radii[1], radii[2]),
                pdir,
                *depth,
                *mirror_x,
                *max_dist,
            );
            Ok(GeoValue::Mesh(out))
        }
        GeoNodeKind::SurfaceRibbon {
            target,
            points,
            bbox_relative,
            dir,
            offset,
            offset_start,
            offset_mid,
            offset_end,
            project_strength,
            subdivide_path,
            width,
            w_start,
            w_end,
            thickness,
            th_start,
            th_end,
            ridges,
            ridge_depth,
            ridge_skew,
            ridge_sharpness,
            roll_start_deg,
            roll_end_deg,
            mirror_x,
            max_dist,
        } => {
            let tgt = extract_mesh(graph.eval_node(target, external, visiting, cache)?, node_id)?;
            let pts: Vec<Vec3> = points.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect();
            let rdir = dir.map(|v| Vec3::new(v[0], v[1], v[2]));
            let os = offset_start.unwrap_or(*offset);
            let oe = offset_end.unwrap_or(*offset);
            let om = offset_mid.unwrap_or(0.5 * (os + oe));
            let ws = w_start.unwrap_or(*width);
            let we = w_end.unwrap_or(*width);
            let ts = th_start.unwrap_or(*thickness);
            let te = th_end.unwrap_or(*thickness);
            let out = crate::core::shaping::surfaces::make_surface_ribbon(
                &tgt,
                &pts,
                *bbox_relative,
                rdir,
                os,
                om,
                oe,
                *project_strength,
                *subdivide_path,
                *width,
                ws,
                we,
                *thickness,
                ts,
                te,
                *ridges,
                *ridge_depth,
                *ridge_skew,
                *ridge_sharpness,
                *roll_start_deg,
                *roll_end_deg,
                *mirror_x,
                *max_dist,
                1,
            )?;
            Ok(GeoValue::Mesh(out))
        }
        GeoNodeKind::StrandCluster {
            target,
            points,
            bbox_relative,
            dir,
            offset,
            offset_start,
            offset_mid,
            offset_end,
            project_strength,
            subdivide_path,
            width,
            w_start,
            w_end,
            thickness,
            th_start,
            th_end,
            strands,
            radial_segs,
            aspect,
            clump_taper,
            tip_flare,
            twist_turns,
            jitter,
            seed,
            roll_start_deg,
            roll_end_deg,
            mirror_x,
            max_dist,
        } => {
            let tgt = extract_mesh(graph.eval_node(target, external, visiting, cache)?, node_id)?;
            let pts: Vec<Vec3> = points.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect();
            let rdir = dir.map(|v| Vec3::new(v[0], v[1], v[2]));
            let os = offset_start.unwrap_or(*offset);
            let oe = offset_end.unwrap_or(*offset);
            let om = offset_mid.unwrap_or(0.5 * (os + oe));
            let ws = w_start.unwrap_or(*width);
            let we = w_end.unwrap_or(*width);
            let ts = th_start.unwrap_or(*thickness);
            let te = th_end.unwrap_or(*thickness);
            let out = crate::core::shaping::surfaces::make_strand_cluster(
                &tgt,
                &pts,
                *bbox_relative,
                rdir,
                os,
                om,
                oe,
                *project_strength,
                *subdivide_path,
                *width,
                ws,
                we,
                *thickness,
                ts,
                te,
                *strands,
                *radial_segs,
                *aspect,
                *clump_taper,
                *tip_flare,
                *twist_turns,
                *jitter,
                *seed,
                *roll_start_deg,
                *roll_end_deg,
                *mirror_x,
                *max_dist,
                1,
            )?;
            Ok(GeoValue::Mesh(out))
        }
        GeoNodeKind::PlaneTrim {
            input,
            point,
            bbox_relative,
            normal,
            softness,
            strength,
            region_radius,
            mirror_x,
        } => {
            let mesh = extract_mesh(graph.eval_node(input, external, visiting, cache)?, node_id)?;
            let out = crate::core::shaping::surfaces::deform_plane_trim(
                &mesh,
                Vec3::new(point[0], point[1], point[2]),
                *bbox_relative,
                Vec3::new(normal[0], normal[1], normal[2]),
                *softness,
                *strength,
                *region_radius,
                *mirror_x,
            );
            Ok(GeoValue::Mesh(out))
        }
        GeoNodeKind::SurfaceSculpt {
            input,
            mode,
            at,
            path,
            bbox_relative,
            ray_dir,
            subdivide_path,
            radius,
            strength,
            dir,
            invert,
            falloff,
            hardness,
            autosmooth,
            crease_pinch,
            taper_start,
            taper_end,
            rake_teeth,
            subdivs,
            mirror_x,
            max_dist,
        } => {
            let mesh = extract_mesh(graph.eval_node(input, external, visiting, cache)?, node_id)?;
            let sm = parse_sculpt_mode(mode, node_id)?;
            let fo = parse_sculpt_falloff(falloff.as_deref(), node_id)?;
            let pts: Vec<Vec3> = if !path.is_empty() {
                path.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect()
            } else if let Some(p) = at {
                vec![Vec3::new(p[0], p[1], p[2])]
            } else {
                return Err(format!(
                    "[CHECK] SurfaceSculpt '{node_id}' requires 'at' or non-empty 'path'"
                ));
            };
            let rdir = ray_dir.map(|v| Vec3::new(v[0], v[1], v[2]));
            let pdir = dir.map(|v| Vec3::new(v[0], v[1], v[2]));
            let params = SculptParams {
                falloff: fo,
                hardness: *hardness,
                autosmooth: *autosmooth,
                crease_pinch_factor: *crease_pinch,
                taper_start: *taper_start,
                taper_end: *taper_end,
                rake_teeth: *rake_teeth,
                ..SculptParams::default()
            };
            let out = crate::core::shaping::surfaces::deform_surface_sculpt(
                &mesh,
                sm,
                &pts,
                *bbox_relative,
                rdir,
                *subdivide_path,
                *radius,
                *strength,
                pdir,
                *invert,
                *subdivs,
                params,
                *mirror_x,
                *max_dist,
                1,
            )?;
            Ok(GeoValue::Mesh(out))
        }
        _ => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::MeshInvariants;
    use crate::modifiers::{ModifierEntry, ModifierKind, ModifierStack};

    #[test]
    fn procedural_organic_nodes_compose_watertight_multi_mass_graph() {
        let mut nodes = BTreeMap::new();
        nodes.insert(
            "cranium".to_string(),
            GeoNodeKind::QuadSphere {
                radius: 0.095,
                subdivisions: 3,
            },
        );
        nodes.insert(
            "cranium_x".to_string(),
            GeoNodeKind::Transform {
                input: "cranium".to_string(),
                translate: [0.0, 0.005, 0.025],
                rotate_deg: [0.0, 0.0, 0.0],
                scale: [0.92, 0.96, 1.0],
            },
        );
        nodes.insert(
            "jaw_raw".to_string(),
            GeoNodeKind::QuadSphere {
                radius: 0.068,
                subdivisions: 3,
            },
        );
        nodes.insert(
            "jaw".to_string(),
            GeoNodeKind::Transform {
                input: "jaw_raw".to_string(),
                translate: [0.0, -0.024, -0.042],
                rotate_deg: [0.0, 0.0, 0.0],
                scale: [0.88, 0.88, 1.08],
            },
        );
        nodes.insert(
            "head_blend".to_string(),
            GeoNodeKind::SmoothBoolean {
                a: "cranium_x".to_string(),
                b: "jaw".to_string(),
                op: "union".to_string(),
                blend: 0.032,
                voxel_size: 0.008,
            },
        );
        nodes.insert(
            "sockets".to_string(),
            GeoNodeKind::EllipsoidRecess {
                input: "head_blend".to_string(),
                center: [0.034, -0.085, 0.002],
                radii: [0.028, 0.025, 0.022],
                dir: [0.0, 1.0, 0.0],
                depth: 0.012,
                mirror_x: true,
            },
        );
        nodes.insert(
            "nose".to_string(),
            GeoNodeKind::SculptOp {
                input: "sockets".to_string(),
                mode: "clay".to_string(),
                at: None,
                path: vec![[0.0, -0.09, 0.0], [0.0, -0.092, -0.028]],
                radius: 0.018,
                strength: 0.008,
                dir: [0.0, -1.0, 0.0],
                mirror_x: false,
                subdivs: 0,
            },
        );
        let graph = GeometryNodeGraph {
            nodes,
            output_node: "nose".to_string(),
        };
        let mesh = graph.evaluate_mesh(&BTreeMap::new()).expect("eval organic graph");
        let inv = MeshInvariants::compute(&mesh);
        assert!(inv.watertight && inv.non_manifold_edges == 0, "inv={inv:?}");
        assert!(mesh.faces.len() > 200);
    }

    #[test]
    fn procedural_modifier_stack_and_tapered_tube_and_head_form_nodes_work() {
        let mut nodes = BTreeMap::new();
        nodes.insert(
            "head".to_string(),
            GeoNodeKind::HeadForm(crate::core::primitives::HeadFormParams {
                sub: 3,
                ..Default::default()
            }),
        );
        let subsurf_kind: ModifierKind = serde_json::from_value(serde_json::json!({
            "type": "subsurf",
            "levels": 1
        }))
        .expect("parse subsurf modifier");
        nodes.insert(
            "subsurf_mod".to_string(),
            GeoNodeKind::ModifierStack {
                input: "head".to_string(),
                stack: ModifierStack {
                    modifiers: vec![ModifierEntry {
                        id: "sub1".to_string(),
                        enabled: true,
                        kind: subsurf_kind,
                    }],
                },
            },
        );
        nodes.insert(
            "brow".to_string(),
            GeoNodeKind::TaperedTube {
                points: vec![[0.015, -0.10, 0.03], [0.038, -0.095, 0.036], [0.058, -0.082, 0.028]],
                radius: 0.003,
                r_start: Some(0.0025),
                r_end: Some(0.001),
                mid_scale: 1.3,
                aspect: 0.6,
                segs: 8,
                closed: false,
            },
        );
        nodes.insert(
            "brows".to_string(),
            GeoNodeKind::MirrorMesh {
                input: "brow".to_string(),
                axis: "x".to_string(),
                use_clip: false,
                merge_threshold: 1e-4,
                union: false,
            },
        );
        nodes.insert(
            "out".to_string(),
            GeoNodeKind::JoinGeometry {
                inputs: vec!["subsurf_mod".to_string(), "brows".to_string()],
            },
        );
        let graph = GeometryNodeGraph {
            nodes,
            output_node: "out".to_string(),
        };
        let mesh = graph.evaluate_mesh(&BTreeMap::new()).expect("eval combined graph");
        assert!(MeshInvariants::compute(&mesh).watertight);
        let json = serde_json::to_string(&graph).expect("serialize");
        let rt: GeometryNodeGraph = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(rt.output_node, "out");
    }

    #[test]
    fn surface_relative_nodes_and_smooth_union_and_tapered_mid_radius_work() {
        let mut nodes = BTreeMap::new();
        nodes.insert(
            "a".to_string(),
            GeoNodeKind::QuadSphere {
                radius: 0.09,
                subdivisions: 3,
            },
        );
        nodes.insert(
            "b_raw".to_string(),
            GeoNodeKind::QuadSphere {
                radius: 0.06,
                subdivisions: 3,
            },
        );
        nodes.insert(
            "b".to_string(),
            GeoNodeKind::Transform {
                input: "b_raw".to_string(),
                translate: [0.0, -0.02, -0.05],
                rotate_deg: [0.0, 0.0, 0.0],
                scale: [0.85, 0.85, 0.9],
            },
        );
        nodes.insert(
            "c_raw".to_string(),
            GeoNodeKind::QuadSphere {
                radius: 0.04,
                subdivisions: 2,
            },
        );
        nodes.insert(
            "c".to_string(),
            GeoNodeKind::Transform {
                input: "c_raw".to_string(),
                translate: [0.0, 0.01, -0.10],
                rotate_deg: [0.0, 0.0, 0.0],
                scale: [0.9, 0.9, 1.3],
            },
        );
        nodes.insert(
            "base".to_string(),
            GeoNodeKind::SmoothUnion {
                inputs: vec!["a".to_string(), "b".to_string(), "c".to_string()],
                blend: 0.02,
                voxel_size: 0.008,
            },
        );
        nodes.insert(
            "recessed".to_string(),
            GeoNodeKind::SurfaceRecess {
                input: "base".to_string(),
                at: [0.35, -1.5, 0.2],
                bbox_relative: true,
                ray_dir: Some([0.0, 1.0, 0.0]),
                radii: [0.02, 0.02, 0.015],
                dir: None,
                depth: 0.012,
                mirror_x: true,
                max_dist: 0.0,
            },
        );
        nodes.insert(
            "strip".to_string(),
            GeoNodeKind::SurfaceTube {
                target: "recessed".to_string(),
                points: vec![[-0.25, -1.5, -0.1], [0.0, -1.5, -0.08], [0.25, -1.5, -0.1]],
                bbox_relative: true,
                dir: Some([0.0, 1.0, 0.0]),
                offset: 0.002,
                offset_start: Some(0.0),
                offset_end: Some(0.004),
                subdivide_path: 2,
                radius: 0.006,
                r_start: Some(0.0015),
                r_end: Some(0.0015),
                mid_scale: 1.0,
                aspect: 0.8,
                segs: 10,
                closed: false,
                mirror_x: false,
                max_dist: 0.0,
            },
        );
        nodes.insert(
            "knob_raw".to_string(),
            GeoNodeKind::QuadSphere {
                radius: 0.012,
                subdivisions: 2,
            },
        );
        nodes.insert(
            "knobs".to_string(),
            GeoNodeKind::PlaceOnSurface {
                input: "knob_raw".to_string(),
                target: "recessed".to_string(),
                at: [0.35, -1.5, 0.2],
                bbox_relative: true,
                dir: Some([0.0, 1.0, 0.0]),
                offset: -0.002,
                align_normal: false,
                align_axis: [0.0, -1.0, 0.0],
                mirror_x: true,
                max_dist: 0.0,
            },
        );
        nodes.insert(
            "out".to_string(),
            GeoNodeKind::JoinGeometry {
                inputs: vec!["recessed".to_string(), "strip".to_string(), "knobs".to_string()],
            },
        );
        let graph = GeometryNodeGraph {
            nodes: nodes.clone(),
            output_node: "out".to_string(),
        };
        let mesh = graph.evaluate_mesh(&BTreeMap::new()).expect("eval surface-relative graph");
        let inv = MeshInvariants::compute(&mesh);
        assert!(inv.watertight && inv.non_manifold_edges == 0, "inv={inv:?}");

        let strip_graph = GeometryNodeGraph {
            nodes,
            output_node: "strip".to_string(),
        };
        let strip_mesh = strip_graph.evaluate_mesh(&BTreeMap::new()).expect("eval strip");
        let strip_bb = strip_mesh.aabb();
        let mid_thickness = strip_bb.max.z - strip_bb.min.z;
        assert!(
            mid_thickness > 0.007,
            "tapered middle radius should honor radius=0.006 (got z-span {mid_thickness})"
        );
    }

    #[test]
    fn plane_trim_surface_sculpt_and_surface_ribbon_work() {
        let mut nodes = BTreeMap::new();
        nodes.insert(
            "sphere".to_string(),
            GeoNodeKind::QuadSphere {
                radius: 0.1,
                subdivisions: 4,
            },
        );
        nodes.insert(
            "trimmed".to_string(),
            GeoNodeKind::PlaneTrim {
                input: "sphere".to_string(),
                point: [0.075, 0.0, 0.0],
                bbox_relative: false,
                normal: [1.0, 0.0, 0.0],
                softness: 0.004,
                strength: 1.0,
                region_radius: 0.0,
                mirror_x: true,
            },
        );
        nodes.insert(
            "creased".to_string(),
            GeoNodeKind::SurfaceSculpt {
                input: "trimmed".to_string(),
                mode: "crease".to_string(),
                at: None,
                path: vec![[-0.3, -1.5, 0.1], [0.0, -1.5, 0.1], [0.3, -1.5, 0.1]],
                bbox_relative: true,
                ray_dir: Some([0.0, 1.0, 0.0]),
                subdivide_path: 2,
                radius: 0.02,
                strength: 0.006,
                dir: None,
                invert: false,
                falloff: Some("sharp".to_string()),
                hardness: 0.25,
                autosmooth: 0.1,
                crease_pinch: 0.65,
                taper_start: 0.25,
                taper_end: 0.25,
                rake_teeth: 0,
                subdivs: 0,
                mirror_x: false,
                max_dist: 0.0,
            },
        );
        nodes.insert(
            "raked".to_string(),
            GeoNodeKind::SurfaceSculpt {
                input: "creased".to_string(),
                mode: "rake".to_string(),
                at: None,
                path: vec![[-0.4, -1.5, 0.3], [0.0, -1.5, 0.35], [0.4, -1.5, 0.3]],
                bbox_relative: true,
                ray_dir: Some([0.0, 1.0, 0.0]),
                subdivide_path: 2,
                radius: 0.024,
                strength: 0.004,
                dir: None,
                invert: false,
                falloff: Some("smooth".to_string()),
                hardness: 0.1,
                autosmooth: 0.1,
                crease_pinch: 0.0,
                taper_start: 0.2,
                taper_end: 0.2,
                rake_teeth: 6,
                subdivs: 0,
                mirror_x: false,
                max_dist: 0.0,
            },
        );
        nodes.insert(
            "ribbon".to_string(),
            GeoNodeKind::SurfaceRibbon {
                target: "raked".to_string(),
                points: vec![[0.1, -1.5, 0.3], [0.4, -1.5, 0.4], [0.7, -1.5, 0.25]],
                bbox_relative: true,
                dir: Some([0.0, 1.0, 0.0]),
                offset: 0.001,
                offset_start: Some(0.0),
                offset_mid: Some(0.004),
                offset_end: Some(0.002),
                project_strength: 0.85,
                subdivide_path: 2,
                width: 0.022,
                w_start: Some(0.008),
                w_end: Some(0.005),
                thickness: 0.005,
                th_start: Some(0.002),
                th_end: Some(0.001),
                ridges: 8,
                ridge_depth: 0.4,
                ridge_skew: 1.2,
                ridge_sharpness: 0.50,
                roll_start_deg: 0.0,
                roll_end_deg: 18.0,
                mirror_x: true,
                max_dist: 0.0,
            },
        );
        let trim_graph = GeometryNodeGraph {
            nodes: nodes.clone(),
            output_node: "trimmed".to_string(),
        };
        let trimmed = trim_graph.evaluate_mesh(&BTreeMap::new()).expect("eval trimmed");
        let bb = trimmed.aabb();
        assert!(bb.max.x <= 0.077 && bb.min.x >= -0.077, "plane trim must flatten +/-X sides: {bb:?}");
        assert!(MeshInvariants::compute(&trimmed).watertight);

        let creased_graph = GeometryNodeGraph {
            nodes: nodes.clone(),
            output_node: "creased".to_string(),
        };
        let creased = creased_graph.evaluate_mesh(&BTreeMap::new()).expect("eval creased");
        assert!(MeshInvariants::compute(&creased).watertight);

        let ribbon_graph = GeometryNodeGraph {
            nodes: nodes.clone(),
            output_node: "ribbon".to_string(),
        };
        let json = serde_json::to_string(&ribbon_graph).expect("serialize");
        let parsed: GeometryNodeGraph = serde_json::from_str(&json).expect("deserialize");
        let ribbon = parsed.evaluate_mesh(&BTreeMap::new()).expect("eval ribbon");
        let inv = MeshInvariants::compute(&ribbon);
        assert!(inv.watertight && inv.non_manifold_edges == 0, "ribbon inv={inv:?}");
        assert!(ribbon.faces.len() > 200);

        nodes.insert(
            "cluster".to_string(),
            GeoNodeKind::StrandCluster {
                target: "creased".to_string(),
                points: vec![[0.1, -1.5, 0.3], [0.4, -1.5, 0.4], [0.7, -1.5, 0.25]],
                bbox_relative: true,
                dir: Some([0.0, 1.0, 0.0]),
                offset: 0.001,
                offset_start: Some(0.0),
                offset_mid: Some(0.003),
                offset_end: Some(0.002),
                project_strength: 0.9,
                subdivide_path: 2,
                width: 0.024,
                w_start: Some(0.010),
                w_end: Some(0.006),
                thickness: 0.006,
                th_start: Some(0.003),
                th_end: Some(0.0015),
                strands: 6,
                radial_segs: 7,
                aspect: 0.65,
                clump_taper: 0.72,
                tip_flare: 0.003,
                twist_turns: 0.25,
                jitter: 0.3,
                seed: 42,
                roll_start_deg: 0.0,
                roll_end_deg: 15.0,
                mirror_x: true,
                max_dist: 0.0,
            },
        );
        let cluster_graph = GeometryNodeGraph {
            nodes,
            output_node: "cluster".to_string(),
        };
        let cjson = serde_json::to_string(&cluster_graph).expect("serialize cluster");
        let cparsed: GeometryNodeGraph = serde_json::from_str(&cjson).expect("deserialize cluster");
        let cluster = cparsed.evaluate_mesh(&BTreeMap::new()).expect("eval cluster");
        let cinv = MeshInvariants::compute(&cluster);
        assert!(cinv.watertight && cinv.non_manifold_edges == 0, "cluster inv={cinv:?}");
        assert!(cluster.faces.len() > 600);
    }
}
