//! Universal Construction Planner & Transactional Execution Engine (`ConstructionPlanner`).
//!
//! Takes any domain-agnostic `ConstructionIr`, resolves topological component dependencies and
//! exact face-contact/relational placements incrementally against live Forma `PolyMesh` bounding
//! boxes, compiles the deterministic Forma-Pipe script, executes transactionally under
//! `KernelProfile::Enhanced`, verifies geometry quality (`GeometryQualityReport`) and semantic
//! constraints (contact, grounding, symmetry, proportion ratios), and optionally exports GLB.

use crate::studio::universal_construction::grammar::{
    emit_geometry_expr, emit_material_stage, emit_modifier_stage_opt,
    materialize_direct_geometry_intent, validate_and_order_ir,
};
use crate::studio::universal_construction::ir::{
    ConditioningStage, ConstructionIr, ModifierOp, SemanticConstraint, SpatialRelation,
};
use aetheria_render::parametric::forma_bridge::FormaSceneSession;
use aetheria_render::parametric::hullyeah_bridge::{
    hullyeah_condition_forma_mesh, ConditioningProvenance,
};
use forma_core::enhanced::quality::{
    evaluate_assembly_contacts, evaluate_geometry_quality, GeometryQualityReport,
};
use forma_core::PolyMesh;
use forma_lang::session::FormaSession;
use forma_lang::Dialect;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Result of verifying one semantic constraint against the built Forma assembly.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConstraintEvalResult {
    pub kind: String,
    pub summary: String,
    pub passed: bool,
}

/// Complete deterministic output of `ConstructionPlanner::plan_and_build`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConstructionBuildResult {
    pub object_id: String,
    pub forma_script: String,
    pub build_order: Vec<String>,
    pub part_qualities: BTreeMap<String, GeometryQualityReport>,
    pub constraint_results: Vec<ConstraintEvalResult>,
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
    let mut mn = [f64::INFINITY; 3];
    let mut mx = [f64::NEG_INFINITY; 3];
    for v in &mesh.verts {
        mn[0] = mn[0].min(v.x);
        mn[1] = mn[1].min(v.y);
        mn[2] = mn[2].min(v.z);
        mx[0] = mx[0].max(v.x);
        mx[1] = mx[1].max(v.y);
        mx[2] = mx[2].max(v.z);
    }
    (mn, mx)
}

/// Plan, compile, execute transactionally on Forma (`KernelProfile::Enhanced`), and verify quality,
/// returning a renderer-independent [`FormaSession`].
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
        let mut direct_materialized = false;

        match &comp.placement {
            SpatialRelation::SymmetricPair { mirror_of, axis } => {
                stages.push(mirror_of.clone());
                stages.push(format!("mirror(\"{axis}\", union=0)"));
                for m in &comp.modifiers {
                    if let ModifierOp::Condition { stage } = m {
                        pending_conditions.push(*stage);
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
                        // Materialize the unplaced component once directly in `session`, measure its bbox,
                        // then apply move/material stages in-place without rebuilding geometry twice.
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

        let stmt = format!("{} = {}", comp.id, stages.join(" | "));
        if flush_evaluated {
            if !flush_post_stages.is_empty() {
                let post_stmt = format!("{} = {} | {}", comp.id, comp.id, flush_post_stages.join(" | "));
                session
                    .eval_script(Dialect::Pipe, &post_stmt, true)
                    .map_err(|e| {
                        format!(
                            "[CHECK] component '{}' FlushWith post-stages failed:\n  stmt: {}\n  err: {}",
                            comp.id, post_stmt, e
                        )
                    })?;
            }
        } else if !(direct_materialized && stages.len() == 1) {
            session
                .eval_script(Dialect::Pipe, &stmt, true)
                .map_err(|e| {
                    format!(
                        "[CHECK] component '{}' failed Forma evaluation:\n  stmt: {}\n  err: {}",
                        comp.id, stmt, e
                    )
                })?;
        }
        // Execute declarative Hullyeah / Forma conditioning stages directly on the materialized part.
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

    // Collect parts and run unified GeometryQualityReport on every component.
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

    // Evaluate all declared SemanticConstraints against actual built meshes.
    let mut constraint_results = Vec::with_capacity(ir.constraints.len());
    let mut all_constraints_passed = true;

    for c in &ir.constraints {
        let res = match c {
            SemanticConstraint::Contact { a, b, max_gap } => {
                let checks =
                    evaluate_assembly_contacts(&parts_map, &[(a.as_str(), b.as_str())], *max_gap);
                let chk = &checks[0];
                ConstraintEvalResult {
                    kind: "contact".into(),
                    summary: format!(
                        "{a} <-> {b}: dist={:.4} (max={:.4}, intersecting={})",
                        chk.min_distance, chk.max_allowed_gap, chk.intersecting
                    ),
                    passed: chk.passed,
                }
            }
            SemanticConstraint::Grounded { part, max_z_offset } => {
                if let Some((mn, _)) = part_bboxes.get(part) {
                    let z0 = mn[2].abs();
                    ConstraintEvalResult {
                        kind: "grounded".into(),
                        summary: format!("{part}: min_z={:.4} (|z|<={:.4})", mn[2], max_z_offset),
                        passed: z0 <= *max_z_offset,
                    }
                } else {
                    ConstraintEvalResult {
                        kind: "grounded".into(),
                        summary: format!("{part}: part not found"),
                        passed: false,
                    }
                }
            }
            SemanticConstraint::Symmetry {
                left,
                right,
                axis,
                tolerance,
            } => {
                let ax = match axis.to_ascii_lowercase().as_str() {
                    "x" => 0,
                    "y" => 1,
                    _ => 2,
                };
                match (part_bboxes.get(left), part_bboxes.get(right)) {
                    (Some((lmn, lmx)), Some((rmn, rmx))) => {
                        let lc = 0.5 * (lmn[ax] + lmx[ax]);
                        let rc = 0.5 * (rmn[ax] + rmx[ax]);
                        let l_span = lmx[ax] - lmn[ax];
                        let r_span = rmx[ax] - rmn[ax];
                        let center_err = (lc + rc).abs();
                        let span_err = (l_span - r_span).abs();
                        let ok = center_err <= *tolerance && span_err <= *tolerance;
                        ConstraintEvalResult {
                            kind: "symmetry".into(),
                            summary: format!(
                                "{left} vs {right} ({axis}): center_err={center_err:.4}, span_err={span_err:.4}"
                            ),
                            passed: ok,
                        }
                    }
                    _ => ConstraintEvalResult {
                        kind: "symmetry".into(),
                        summary: format!("{left} vs {right}: missing part"),
                        passed: false,
                    },
                }
            }
            SemanticConstraint::ProportionRatio {
                a,
                b,
                axis,
                min_ratio,
                max_ratio,
            } => {
                let ax = match axis.to_ascii_lowercase().as_str() {
                    "x" => 0,
                    "y" => 1,
                    _ => 2,
                };
                match (part_bboxes.get(a), part_bboxes.get(b)) {
                    (Some((amn, amx)), Some((bmn, bmx))) => {
                        let sa = (amx[ax] - amn[ax]).max(1e-9);
                        let sb = (bmx[ax] - bmn[ax]).max(1e-9);
                        let ratio = sa / sb;
                        let ok = ratio >= *min_ratio && ratio <= *max_ratio;
                        ConstraintEvalResult {
                            kind: "proportionRatio".into(),
                            summary: format!(
                                "{a}/{b} ({axis}): ratio={ratio:.3} in [{min_ratio:.3}, {max_ratio:.3}]"
                            ),
                            passed: ok,
                        }
                    }
                    _ => ConstraintEvalResult {
                        kind: "proportionRatio".into(),
                        summary: format!("{a}/{b}: missing part"),
                        passed: false,
                    },
                }
            }
        };
        if !res.passed {
            all_constraints_passed = false;
        }
        constraint_results.push(res);
    }

    // Compute global assembly bounds and evaluate optional `overall_bounds` / `reference_hints`.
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

    if let Some(expected) = ir.overall_bounds {
        let valid = expected.iter().all(|v| v.is_finite() && *v > 0.0);
        let ratio_ok = valid
            && (0..3).all(|k| {
                let r = assembly_bounds[k] / expected[k].max(1e-9);
                (0.15..=3.0).contains(&r)
            });
        let res = ConstraintEvalResult {
            kind: "overallBounds".into(),
            summary: format!(
                "actual=[{:.3}, {:.3}, {:.3}] expected=[{:.3}, {:.3}, {:.3}]",
                assembly_bounds[0],
                assembly_bounds[1],
                assembly_bounds[2],
                expected[0],
                expected[1],
                expected[2]
            ),
            passed: ratio_ok,
        };
        if !res.passed {
            all_constraints_passed = false;
        }
        constraint_results.push(res);
    }

    if let Some(ref hints) = ir.reference_hints {
        if hints.bilateral_symmetry && !part_bboxes.is_empty() {
            let x_mid = 0.5 * (global_min[0] + global_max[0]);
            let sym_ok = x_mid.abs() <= 0.25 * assembly_bounds[0].max(0.1);
            let res = ConstraintEvalResult {
                kind: "bilateralSymmetryHint".into(),
                summary: format!("assembly X midpoint={x_mid:.4} (width={:.4})", assembly_bounds[0]),
                passed: sym_ok,
            };
            if !res.passed {
                all_constraints_passed = false;
            }
            constraint_results.push(res);
        }
    }

    let overall_passed = all_parts_passed && all_constraints_passed;
    let result = ConstructionBuildResult {
        object_id: ir.object_id.clone(),
        forma_script: script_lines.join("\n"),
        build_order,
        part_qualities,
        constraint_results,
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

/// Plan, compile, execute transactionally on Forma (`KernelProfile::Enhanced`), and wrap in
/// `FormaSceneSession` for legacy callers.
pub fn plan_and_build(
    ir: &ConstructionIr,
) -> Result<(ConstructionBuildResult, FormaSceneSession), String> {
    let (res, sess) = plan_and_build_session(ir)?;
    Ok((res, FormaSceneSession::from_forma_session(sess)))
}
