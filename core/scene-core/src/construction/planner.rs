
use crate::bridges::forma_bridge::FormaSceneSession;
use crate::bridges::hullyeah_bridge::{
    hullyeah_condition_forma_mesh, ConditioningProvenance,
};
use crate::construction::evaluate::evaluate_all_constraints;
pub use crate::construction::evaluate::ConstraintEvalResult;
use crate::universal_construction::grammar::{
    emit_geometry_expr, emit_material_stage, emit_modifier_stage_opt,
    materialize_direct_geometry_intent, validate_and_order_ir,
};
use crate::universal_construction::ir::{
    ConditioningStage, ConstructionIr, ModifierOp, SpatialRelation,
};
use geometry::core::quality::{evaluate_geometry_quality, GeometryQualityReport};
use geometry::core::PolyMesh;
use geometry::lang::session::FormaSession;
use geometry::lang::Dialect;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConstructionBuildResult {
    pub object_id: String,
    pub forma_script: String,
    pub build_order: Vec<String>,
    pub part_qualities: BTreeMap<String, GeometryQualityReport>,
    pub constraint_results: Vec<ConstraintEvalResult>,
    #[serde(default)]
    pub warnings: Vec<String>,
    pub all_parts_passed: bool,
    pub all_constraints_passed: bool,
    pub overall_passed: bool,
    pub total_vertices: usize,
    pub total_faces: usize,
    #[serde(default)]
    pub assembly_bounds: [f64; 3],
    #[serde(default)]
    pub rig_groups: BTreeMap<String, String>,
    #[serde(default)]
    pub conditioning_provenance: BTreeMap<String, ConditioningProvenance>,
}

fn fmt_num(v: f64) -> String {
    let clean = if v.abs() < 1e-9 { 0.0 } else { v };
    format!("{clean:.5}")
}

fn part_bbox(mesh: &PolyMesh) -> ([f64; 3], [f64; 3]) {
    let bb = mesh.aabb();
    ([bb.min.x, bb.min.y, bb.min.z], [bb.max.x, bb.max.y, bb.max.z])
}

enum PostShapeOp {
    ContourFit {
        slices: Vec<geometry::core::contour_fit::ContourSlice2View>,
        params: geometry::core::contour_fit::ContourFitParams,
    },
    SharpFair {
        iterations: usize,
        crease_deg: f64,
    },
}

fn collect_post_shape_op(m: &ModifierOp, out: &mut Vec<PostShapeOp>) -> bool {
    match m {
        ModifierOp::ContourFit {
            slices,
            strength,
            smooth_iters,
            preserve_sharp_deg,
        } => {
            let defaults = geometry::core::contour_fit::ContourFitParams::default();
            out.push(PostShapeOp::ContourFit {
                slices: slices.clone(),
                params: geometry::core::contour_fit::ContourFitParams {
                    strength: strength.unwrap_or(defaults.strength),
                    smooth_iters: smooth_iters.unwrap_or(defaults.smooth_iters),
                    preserve_sharp_deg: preserve_sharp_deg.unwrap_or(defaults.preserve_sharp_deg),
                },
            });
            true
        }
        ModifierOp::SharpFair {
            iterations,
            crease_deg,
        } => {
            out.push(PostShapeOp::SharpFair {
                iterations: *iterations,
                crease_deg: crease_deg.unwrap_or(36.0),
            });
            true
        }
        _ => false,
    }
}

pub fn plan_and_build_session(
    ir: &ConstructionIr,
) -> Result<(ConstructionBuildResult, FormaSession), String> {
    let order = validate_and_order_ir(ir)?;
    let mut session = FormaSession::new();

    let mut script_lines: Vec<String> = Vec::new();
    script_lines.push(format!("# Universal Construction Plan: {}", ir.object_id));
    if ir.unit != "m" {
        let u_line = format!("units(\"{}\")", ir.unit);
        session.eval_script(Dialect::Pipe, &u_line, true)?;
        script_lines.push(u_line);
    }

    let mut build_order = Vec::with_capacity(order.len());
    let mut part_bboxes: BTreeMap<String, ([f64; 3], [f64; 3])> = BTreeMap::new();
    let mut rig_groups: BTreeMap<String, String> = BTreeMap::new();
    let mut conditioning_provenance: BTreeMap<String, ConditioningProvenance> = BTreeMap::new();

    for (order_pos, idx) in order.into_iter().enumerate() {
        let comp = &ir.components[idx];
        if let Some(ref rg) = comp.rig_group {
            rig_groups.insert(comp.id.clone(), rg.clone());
        }
        let mut stages: Vec<String> = Vec::new();
        let mut flush_evaluated = false;
        let mut flush_post_stages: Vec<String> = Vec::new();
        let mut pending_conditions: Vec<ConditioningStage> = Vec::new();
        let mut pending_post_shapes: Vec<PostShapeOp> = Vec::new();
        let mut direct_materialized = false;

        match &comp.placement {
            SpatialRelation::SymmetricPair { mirror_of, axis } => {
                stages.push(mirror_of.clone());
                stages.push(format!("mirror(\"{axis}\", union=0)"));
                for m in &comp.modifiers {
                    if let ModifierOp::Condition { stage } = m {
                        pending_conditions.push(*stage);
                    } else {
                        let _ = collect_post_shape_op(m, &mut pending_post_shapes);
                    }
                }
            }
            _ => {
                let op_id = 500 + (order_pos as u32) * 8;
                if let Some(direct_mesh) = materialize_direct_geometry_intent(&comp.geometry, op_id)? {
                    session.set_poly_part(&comp.id, direct_mesh)?;
                    stages.push(comp.id.clone());
                    direct_materialized = true;
                } else {
                    stages.push(emit_geometry_expr(&comp.geometry));
                }
                for m in &comp.modifiers {
                    if let ModifierOp::Condition { stage } = m {
                        pending_conditions.push(*stage);
                    } else if collect_post_shape_op(m, &mut pending_post_shapes) {
                    } else if let Some(s) = emit_modifier_stage_opt(m) {
                        stages.push(s);
                    }
                }

                match &comp.placement {
                    SpatialRelation::Absolute { position } => {
                        let [x, y, z] = *position;
                        if x.abs() > 1e-6 || y.abs() > 1e-6 || z.abs() > 1e-6 {
                            stages.push(format!(
                                "move({}, {}, {})",
                                fmt_num(x),
                                fmt_num(y),
                                fmt_num(z)
                            ));
                        }
                    }
                    SpatialRelation::RelativeTo { target, offset } => {
                        let (t_min, t_max) = part_bboxes.get(target).copied().ok_or_else(|| {
                            format!("[CHECK] target '{target}' not yet materialized")
                        })?;
                        let tc = [
                            0.5 * (t_min[0] + t_max[0]),
                            0.5 * (t_min[1] + t_max[1]),
                            0.5 * (t_min[2] + t_max[2]),
                        ];
                        let pos = [tc[0] + offset[0], tc[1] + offset[1], tc[2] + offset[2]];
                        if pos[0].abs() > 1e-6 || pos[1].abs() > 1e-6 || pos[2].abs() > 1e-6 {
                            stages.push(format!(
                                "move({}, {}, {})",
                                fmt_num(pos[0]),
                                fmt_num(pos[1]),
                                fmt_num(pos[2])
                            ));
                        }
                    }
                    SpatialRelation::OnTopOf {
                        target,
                        gap,
                        xy_offset,
                    } => {
                        if gap.abs() > 1e-6 {
                            stages.push(format!("on({target}, gap={})", fmt_num(*gap)));
                        } else {
                            stages.push(format!("on({target})"));
                        }
                        if xy_offset[0].abs() > 1e-6 || xy_offset[1].abs() > 1e-6 {
                            stages.push(format!(
                                "move({}, {}, 0.0)",
                                fmt_num(xy_offset[0]),
                                fmt_num(xy_offset[1])
                            ));
                        }
                    }
                    SpatialRelation::FlushWith {
                        target,
                        axis,
                        side,
                        gap,
                        offset,
                    } => {
                        let (t_min, t_max) = part_bboxes.get(target).copied().ok_or_else(|| {
                            format!("[CHECK] target '{target}' not yet materialized")
                        })?;
                        let unplaced_stmt = format!("{} = {}", comp.id, stages.join(" | "));
                        session
                            .eval_script(Dialect::Pipe, &unplaced_stmt, true)
                            .map_err(|e| {
                                format!(
                                    "[CHECK] component '{}' FlushWith pre-placement failed:\n  stmt: {}\n  err: {}",
                                    comp.id, unplaced_stmt, e
                                )
                            })?;
                        let probe_mesh = session
                            .scene
                            .get_part(&comp.id)
                            .map_err(|e| format!("[CHECK] FlushWith built part '{}' missing: {e}", comp.id))?;
                        let (p_min, p_max) = part_bbox(&probe_mesh);
                        let ax_idx = match axis.to_ascii_lowercase().as_str() {
                            "x" => 0,
                            "y" => 1,
                            "z" => 2,
                            other => {
                                return Err(format!(
                                    "[CHECK] FlushWith invalid axis '{other}' (expected x|y|z)"
                                ))
                            }
                        };
                        let mut shift = [
                            0.5 * (t_min[0] + t_max[0]) - 0.5 * (p_min[0] + p_max[0]) + offset[0],
                            0.5 * (t_min[1] + t_max[1]) - 0.5 * (p_min[1] + p_max[1]) + offset[1],
                            0.5 * (t_min[2] + t_max[2]) - 0.5 * (p_min[2] + p_max[2]) + offset[2],
                        ];
                        match side.to_ascii_lowercase().as_str() {
                            "max" | "+" | "pos" | "top" | "right" | "front" => {
                                shift[ax_idx] =
                                    t_max[ax_idx] - p_min[ax_idx] + *gap + offset[ax_idx];
                            }
                            "min" | "-" | "neg" | "bottom" | "left" | "back" => {
                                shift[ax_idx] =
                                    t_min[ax_idx] - p_max[ax_idx] - *gap + offset[ax_idx];
                            }
                            other => {
                                return Err(format!(
                                    "[CHECK] FlushWith invalid side '{other}' (expected min|max)"
                                ))
                            }
                        }
                        if shift[0].abs() > 1e-6 || shift[1].abs() > 1e-6 || shift[2].abs() > 1e-6 {
                            let move_stage = format!(
                                "move({}, {}, {})",
                                fmt_num(shift[0]),
                                fmt_num(shift[1]),
                                fmt_num(shift[2])
                            );
                            stages.push(move_stage.clone());
                            flush_post_stages.push(move_stage);
                        }
                        flush_evaluated = true;
                    }
                    SpatialRelation::SymmetricPair { .. } => unreachable!(),
                }
            }
        }

        if let Some(ref mat_key) = comp.material {
            if let Some(mat_spec) = ir.materials.get(mat_key) {
                let mat_stage = emit_material_stage(mat_key, mat_spec);
                stages.push(mat_stage.clone());
                if flush_evaluated {
                    flush_post_stages.push(mat_stage);
                }
            }
        }

        let strict_eval = !matches!(
            comp.geometry,
            crate::universal_construction::ir::GeometryIntent::OpenSheet { .. }
                | crate::universal_construction::ir::GeometryIntent::StrokeFx { .. }
                | crate::universal_construction::ir::GeometryIntent::SlashArc { .. }
                | crate::universal_construction::ir::GeometryIntent::ParametricSpec { .. }
        );
        let stmt = format!("{} = {}", comp.id, stages.join(" | "));
        if flush_evaluated {
            if !flush_post_stages.is_empty() {
                let post_stmt = format!("{} = {} | {}", comp.id, comp.id, flush_post_stages.join(" | "));
                session
                    .eval_script(Dialect::Pipe, &post_stmt, strict_eval)
                    .map_err(|e| {
                        format!(
                            "[CHECK] component '{}' FlushWith post-stages failed:\n  stmt: {}\n  err: {}",
                            comp.id, post_stmt, e
                        )
                    })?;
            }
        } else if !(direct_materialized && stages.len() == 1) {
            session
                .eval_script(Dialect::Pipe, &stmt, strict_eval)
                .map_err(|e| {
                    format!(
                        "[CHECK] component '{}' failed Forma evaluation:\n  stmt: {}\n  err: {}",
                        comp.id, stmt, e
                    )
                })?;
        }
        if !pending_post_shapes.is_empty() {
            let mut poly: PolyMesh = (**session
                .scene
                .get_part(&comp.id)
                .map_err(|e| format!("[CHECK] post-shape part '{}' missing: {e}", comp.id))?)
            .clone();
            for op in pending_post_shapes {
                match op {
                    PostShapeOp::ContourFit { slices, params } => {
                        geometry::core::contour_fit::fit_mesh_to_two_view_contours(
                            &mut poly, &slices, &params,
                        )
                        .map_err(|e| {
                            format!("[CHECK] component '{}' contourFit failed: {e}", comp.id)
                        })?;
                    }
                    PostShapeOp::SharpFair {
                        iterations,
                        crease_deg,
                    } => {
                        geometry::core::contour_fit::sharp_preserving_taubin_fair(
                            &mut poly,
                            iterations.min(32),
                            crease_deg,
                        );
                    }
                }
            }
            session.set_poly_part(&comp.id, poly)?;
        }
        if !pending_conditions.is_empty() {
            let mut rev = 1u64;
            for (ci, stage) in pending_conditions.into_iter().enumerate() {
                let current_poly = session
                    .scene
                    .get_part(&comp.id)
                    .map_err(|e| format!("[CHECK] conditioning part '{}' missing: {e}", comp.id))?;
                let (conditioned, prov) = hullyeah_condition_forma_mesh(
                    &current_poly,
                    &comp.id,
                    rev,
                    stage.to_hullyeah_op(),
                    800 + (order_pos as u32) * 8 + (ci as u32),
                );
                rev = prov.output_revision;
                session.set_poly_part(&comp.id, conditioned)?;
                conditioning_provenance.insert(comp.id.clone(), prov);
            }
        }
        let built = session
            .scene
            .get_part(&comp.id)
            .map_err(|e| format!("[CHECK] built part '{}' missing: {e}", comp.id))?;
        part_bboxes.insert(comp.id.clone(), part_bbox(&built));
        script_lines.push(if direct_materialized {
            format!("# direct: {} | {}", comp.id, stages[1..].join(" | "))
        } else {
            stmt
        });
        build_order.push(comp.id.clone());
    }

    let mut parts_map: BTreeMap<String, PolyMesh> = BTreeMap::new();
    let mut part_qualities: BTreeMap<String, GeometryQualityReport> = BTreeMap::new();
    let mut total_vertices = 0usize;
    let mut total_faces = 0usize;
    let mut all_parts_passed = true;

    for name in &build_order {
        let mesh_arc = session
            .scene
            .get_part(name)
            .map_err(|e| format!("[CHECK] missing part '{name}': {e}"))?;
        let quality = evaluate_geometry_quality(&mesh_arc);
        if !quality.passed {
            all_parts_passed = false;
        }
        total_vertices += quality.invariants.verts;
        total_faces += quality.invariants.faces;
        part_qualities.insert(name.clone(), quality);
        parts_map.insert(name.clone(), (**mesh_arc).clone());
    }

    let (global_min, global_max) = if part_bboxes.is_empty() {
        ([0.0; 3], [0.0; 3])
    } else {
        let mut gmn = [f64::INFINITY; 3];
        let mut gmx = [f64::NEG_INFINITY; 3];
        for (mn, mx) in part_bboxes.values() {
            for k in 0..3 {
                gmn[k] = gmn[k].min(mn[k]);
                gmx[k] = gmx[k].max(mx[k]);
            }
        }
        (gmn, gmx)
    };
    let assembly_bounds = [
        (global_max[0] - global_min[0]).max(0.0),
        (global_max[1] - global_min[1]).max(0.0),
        (global_max[2] - global_min[2]).max(0.0),
    ];

    let (constraint_results, warnings, all_constraints_passed) = evaluate_all_constraints(
        ir,
        &parts_map,
        &part_bboxes,
        assembly_bounds,
        global_min,
        global_max,
    )?;

    let overall_passed = all_parts_passed && all_constraints_passed;
    let result = ConstructionBuildResult {
        object_id: ir.object_id.clone(),
        forma_script: script_lines.join("\n"),
        build_order,
        part_qualities,
        constraint_results,
        warnings,
        all_parts_passed,
        all_constraints_passed,
        overall_passed,
        total_vertices,
        total_faces,
        assembly_bounds,
        rig_groups,
        conditioning_provenance,
    };
    Ok((result, session))
}

pub fn plan_and_build(
    ir: &ConstructionIr,
) -> Result<(ConstructionBuildResult, FormaSceneSession), String> {
    let (res, sess) = plan_and_build_session(ir)?;
    Ok((res, FormaSceneSession::from_forma_session(sess)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::universal_construction::ir::{
        ComponentNode, GeometryIntent, PrimitiveKind, SpatialRelation,
    };
    use geometry::core::contour_fit::ContourSlice2View;

    #[test]
    fn two_view_contour_loft_and_modifiers_build_asymmetric_shapes() {
        let slices = vec![
            ContourSlice2View {
                t: 0.0,
                x_min: -0.10,
                x_max: 0.14,
                y_min: -0.12,
                y_max: 0.10,
            },
            ContourSlice2View {
                t: 0.5,
                x_min: -0.18,
                x_max: 0.22,
                y_min: -0.20,
                y_max: 0.14,
            },
            ContourSlice2View {
                t: 1.0,
                x_min: -0.06,
                x_max: 0.10,
                y_min: -0.08,
                y_max: 0.06,
            },
        ];
        let ir = ConstructionIr {
            object_id: "contour_fit_test_obj".into(),
            components: vec![
                ComponentNode {
                    id: "lofted_shell".into(),
                    role: "primary".into(),
                    parent: None,
                    geometry: GeometryIntent::TwoViewContourLoft {
                        slices: slices.clone(),
                        z_min: 0.0,
                        z_max: 0.6,
                        segments: Some(24),
                    },
                    modifiers: vec![ModifierOp::SharpFair {
                        iterations: 2,
                        crease_deg: Some(36.0),
                    }],
                    placement: SpatialRelation::Absolute {
                        position: [0.0, 0.0, 0.0],
                    },
                    material: None,
                    rig_group: None,
                },
                ComponentNode {
                    id: "fitted_vessel".into(),
                    role: "secondary".into(),
                    parent: None,
                    geometry: GeometryIntent::Primitive {
                        primitive: PrimitiveKind::Sphere,
                        dims: [0.2, 0.2, 0.4],
                        segments: Some(24),
                    },
                    modifiers: vec![ModifierOp::ContourFit {
                        slices,
                        strength: Some(1.0),
                        smooth_iters: Some(2),
                        preserve_sharp_deg: Some(36.0),
                    }],
                    placement: SpatialRelation::Absolute {
                        position: [0.0, 0.0, 0.0],
                    },
                    material: None,
                    rig_group: None,
                },
            ],
            ..Default::default()
        };
        let (res, sess) = plan_and_build_session(&ir).expect("plan_and_build_session");
        assert!(res.all_parts_passed, "all parts must pass quality checks");
        let loft = sess.scene.get_part("lofted_shell").expect("lofted_shell");
        let lbb = loft.aabb();
        assert!(lbb.max.x > 0.17 && lbb.min.x < -0.14);
        assert!(lbb.min.y < -0.16 && lbb.max.y > 0.10);
        let fitted = sess.scene.get_part("fitted_vessel").expect("fitted_vessel");
        let fbb = fitted.aabb();
        assert!(fbb.max.x > 0.17 && fbb.min.x < -0.14);
        assert!(fbb.min.y < -0.16 && fbb.max.y > 0.10);
    }
}
