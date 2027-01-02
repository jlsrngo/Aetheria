use crate::construction::ir::{ConstructionIr, RoleBinding, SemanticConstraint};
use crate::construction::packs::expand_packs;
use geometry::core::quality::evaluate_assembly_contacts;
use geometry::core::PolyMesh;
use geometry::math::Vec3;
use geometry::measure::{
    anchor_axis_distance, anchor_distance, evaluate_anchor, measure_mirror_distance,
    measure_pair_mirror_distance, measure_spacing_regularity, point_to_mesh_distance, MeasureAxis,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConstraintEvalResult {
    #[serde(default)]
    pub id: String,
    pub kind: String,
    #[serde(default)]
    pub measured: f64,
    #[serde(default)]
    pub target_min: f64,
    #[serde(default)]
    pub target_max: f64,
    #[serde(default)]
    pub error: f64,
    pub passed: bool,
    #[serde(default)]
    pub hint: String,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

fn signed_range_error(measured: f64, target_min: f64, target_max: f64) -> f64 {
    if measured < target_min {
        measured - target_min
    } else if measured > target_max {
        measured - target_max
    } else {
        0.0
    }
}

fn resolve_part_name<'a>(
    name: &'a str,
    roles: &'a BTreeMap<String, RoleBinding>,
) -> &'a str {
    if let Some(rb) = roles.get(name) {
        if let Some(first) = rb.first_part() {
            return first;
        }
    }
    name
}

fn resolve_group_parts(
    group: &str,
    roles: &BTreeMap<String, RoleBinding>,
    parts_map: &BTreeMap<String, PolyMesh>,
) -> Vec<String> {
    if let Some(rb) = roles.get(group) {
        return rb.as_parts();
    }
    if parts_map.contains_key(group) {
        return vec![group.to_string()];
    }
    Vec::new()
}

pub fn evaluate_all_constraints(
    ir: &ConstructionIr,
    parts_map: &BTreeMap<String, PolyMesh>,
    part_bboxes: &BTreeMap<String, ([f64; 3], [f64; 3])>,
    assembly_bounds: [f64; 3],
    global_min: [f64; 3],
    global_max: [f64; 3],
) -> Result<(Vec<ConstraintEvalResult>, Vec<String>, bool), String> {
    let plan = expand_packs(ir, None)?;
    let mut warnings = plan.warnings;

    let mut anchor_points: BTreeMap<String, Vec3> = BTreeMap::new();
    let mut anchor_errors: BTreeMap<String, String> = BTreeMap::new();
    for (aname, adef) in &plan.anchors {
        let pname = resolve_part_name(&adef.part, &plan.roles);
        match parts_map.get(pname) {
            Some(mesh) => match evaluate_anchor(mesh, &adef.rule) {
                Ok(pt) => {
                    anchor_points.insert(aname.clone(), pt);
                }
                Err(e) => {
                    anchor_errors.insert(aname.clone(), e);
                }
            },
            None => {
                anchor_errors.insert(
                    aname.clone(),
                    format!("anchor '{aname}' references missing part '{pname}'"),
                );
            }
        }
    }

    let mut results = Vec::with_capacity(plan.constraints.len() + 2);
    let mut all_passed = true;

    for eff in &plan.constraints {
        let id = eff.id.clone();
        let warn = eff.lock_warning.clone();
        let res = match &eff.constraint {
            SemanticConstraint::Contact { a, b, max_gap } => {
                let pa = resolve_part_name(a, &plan.roles);
                let pb = resolve_part_name(b, &plan.roles);
                let checks = evaluate_assembly_contacts(parts_map, &[(pa, pb)], *max_gap);
                let chk = &checks[0];
                let err = signed_range_error(chk.min_distance, 0.0, *max_gap);
                let hint = if chk.passed {
                    "ok".into()
                } else {
                    format!(
                        "move '{pa}' and '{pb}' closer by {:.4}m (gap={:.4}m > max={:.4}m)",
                        chk.min_distance - *max_gap,
                        chk.min_distance,
                        max_gap
                    )
                };
                ConstraintEvalResult {
                    id,
                    kind: "contact".into(),
                    measured: chk.min_distance,
                    target_min: 0.0,
                    target_max: *max_gap,
                    error: err,
                    passed: chk.passed,
                    hint,
                    summary: format!(
                        "{pa} <-> {pb}: dist={:.4} (max={:.4}, intersecting={})",
                        chk.min_distance, chk.max_allowed_gap, chk.intersecting
                    ),
                    warning: warn,
                }
            }
            SemanticConstraint::Grounded { part, max_z_offset } => {
                let pname = resolve_part_name(part, &plan.roles);
                if let Some((mn, _)) = part_bboxes.get(pname) {
                    let z0 = mn[2].abs();
                    let ok = z0 <= *max_z_offset;
                    let err = signed_range_error(z0, 0.0, *max_z_offset);
                    let hint = if ok {
                        "ok".into()
                    } else {
                        format!(
                            "shift '{pname}' along z by {:.4}m so its lowest vertex touches z=0",
                            -mn[2]
                        )
                    };
                    ConstraintEvalResult {
                        id,
                        kind: "grounded".into(),
                        measured: z0,
                        target_min: 0.0,
                        target_max: *max_z_offset,
                        error: err,
                        passed: ok,
                        hint,
                        summary: format!("{pname}: min_z={:.4} (|z|<={:.4})", mn[2], max_z_offset),
                        warning: warn,
                    }
                } else {
                    ConstraintEvalResult {
                        id,
                        kind: "grounded".into(),
                        measured: f64::NAN,
                        target_min: 0.0,
                        target_max: *max_z_offset,
                        error: f64::NAN,
                        passed: false,
                        hint: format!("add missing part '{pname}' placed on floor z=0"),
                        summary: format!("{pname}: part not found"),
                        warning: warn,
                    }
                }
            }
            SemanticConstraint::Symmetry {
                left,
                right,
                axis,
                tolerance,
            } => {
                let pl = resolve_part_name(left, &plan.roles);
                let pr = resolve_part_name(right, &plan.roles);
                let ax = MeasureAxis::parse(axis).unwrap_or(MeasureAxis::X);
                match (parts_map.get(pl), parts_map.get(pr)) {
                    (Some(ml), Some(mr)) => {
                        let rep_res = if pl == pr {
                            measure_mirror_distance(ml, ax, 0.0)
                        } else {
                            measure_pair_mirror_distance(ml, mr, ax, 0.0)
                        };
                        match rep_res {
                            Ok(rep) => {
                                let ok = rep.max_distance <= *tolerance;
                                let err = signed_range_error(rep.max_distance, 0.0, *tolerance);
                                let hint = if ok {
                                    "ok".into()
                                } else {
                                    format!(
                                        "mirror '{pl}' and '{pr}' accurately across {}=0 (max_mirror_err={:.4}m > tol={:.4}m)",
                                        ax.as_str(),
                                        rep.max_distance,
                                        tolerance
                                    )
                                };
                                ConstraintEvalResult {
                                    id,
                                    kind: "symmetry".into(),
                                    measured: rep.max_distance,
                                    target_min: 0.0,
                                    target_max: *tolerance,
                                    error: err,
                                    passed: ok,
                                    hint,
                                    summary: format!(
                                        "{pl} vs {pr} ({}): mean_mirror={:.4}, max_mirror={:.4} (tol={:.4})",
                                        ax.as_str(),
                                        rep.mean_distance,
                                        rep.max_distance,
                                        tolerance
                                    ),
                                    warning: warn,
                                }
                            }
                            Err(e) => ConstraintEvalResult {
                                id,
                                kind: "symmetry".into(),
                                measured: f64::NAN,
                                target_min: 0.0,
                                target_max: *tolerance,
                                error: f64::NAN,
                                passed: false,
                                hint: format!("repair empty mesh for '{pl}'/'{pr}': {e}"),
                                summary: format!("{pl} vs {pr}: {e}"),
                                warning: warn,
                            },
                        }
                    }
                    _ => ConstraintEvalResult {
                        id,
                        kind: "symmetry".into(),
                        measured: f64::NAN,
                        target_min: 0.0,
                        target_max: *tolerance,
                        error: f64::NAN,
                        passed: false,
                        hint: format!("add missing symmetric pair '{pl}' / '{pr}'"),
                        summary: format!("{pl} vs {pr}: missing part"),
                        warning: warn,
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
                let pa = resolve_part_name(a, &plan.roles);
                let pb = resolve_part_name(b, &plan.roles);
                let ax = MeasureAxis::parse(axis).unwrap_or(MeasureAxis::Z).index();
                match (part_bboxes.get(pa), part_bboxes.get(pb)) {
                    (Some((amn, amx)), Some((bmn, bmx))) => {
                        let sa = (amx[ax] - amn[ax]).max(1e-9);
                        let sb = (bmx[ax] - bmn[ax]).max(1e-9);
                        let ratio = sa / sb;
                        let ok = ratio >= *min_ratio && ratio <= *max_ratio;
                        let err = signed_range_error(ratio, *min_ratio, *max_ratio);
                        let hint = if ok {
                            "ok".into()
                        } else if ratio < *min_ratio {
                            format!(
                                "increase '{pa}' span along {axis} (or shrink '{pb}') so ratio {ratio:.3} reaches [{min_ratio:.3}, {max_ratio:.3}]"
                            )
                        } else {
                            format!(
                                "decrease '{pa}' span along {axis} (or enlarge '{pb}') so ratio {ratio:.3} fits [{min_ratio:.3}, {max_ratio:.3}]"
                            )
                        };
                        ConstraintEvalResult {
                            id,
                            kind: "proportionRatio".into(),
                            measured: ratio,
                            target_min: *min_ratio,
                            target_max: *max_ratio,
                            error: err,
                            passed: ok,
                            hint,
                            summary: format!(
                                "{pa}/{pb} ({axis}): ratio={ratio:.3} in [{min_ratio:.3}, {max_ratio:.3}]"
                            ),
                            warning: warn,
                        }
                    }
                    _ => ConstraintEvalResult {
                        id,
                        kind: "proportionRatio".into(),
                        measured: f64::NAN,
                        target_min: *min_ratio,
                        target_max: *max_ratio,
                        error: f64::NAN,
                        passed: false,
                        hint: format!("add missing part '{pa}' or '{pb}'"),
                        summary: format!("{pa}/{pb}: missing part"),
                        warning: warn,
                    },
                }
            }
            SemanticConstraint::Distance {
                a,
                b,
                axis,
                min,
                max,
                ..
            } => match (anchor_points.get(a), anchor_points.get(b)) {
                (Some(&pa), Some(&pb)) => {
                    let measured = if let Some(ax_s) = axis {
                        let ax = MeasureAxis::parse(ax_s).unwrap_or(MeasureAxis::Z);
                        anchor_axis_distance(pa, pb, ax)
                    } else {
                        anchor_distance(pa, pb)
                    };
                    let ok = measured >= *min && measured <= *max;
                    let err = signed_range_error(measured, *min, *max);
                    let ax_label = axis.as_deref().unwrap_or("3d");
                    let hint = if ok {
                        "ok".into()
                    } else if measured < *min {
                        format!(
                            "increase distance between '{a}' and '{b}' ({ax_label}) by {:.4}m",
                            *min - measured
                        )
                    } else {
                        format!(
                            "decrease distance between '{a}' and '{b}' ({ax_label}) by {:.4}m",
                            measured - *max
                        )
                    };
                    ConstraintEvalResult {
                        id,
                        kind: "distance".into(),
                        measured,
                        target_min: *min,
                        target_max: *max,
                        error: err,
                        passed: ok,
                        hint,
                        summary: format!(
                            "dist({a}, {b}, {ax_label})={measured:.4} in [{min:.4}, {max:.4}]"
                        ),
                        warning: warn,
                    }
                }
                _ => {
                    let msg = anchor_errors
                        .get(a)
                        .or_else(|| anchor_errors.get(b))
                        .cloned()
                        .unwrap_or_else(|| format!("undefined anchor '{a}' or '{b}'"));
                    ConstraintEvalResult {
                        id,
                        kind: "distance".into(),
                        measured: f64::NAN,
                        target_min: *min,
                        target_max: *max,
                        error: f64::NAN,
                        passed: false,
                        hint: msg.clone(),
                        summary: msg,
                        warning: warn,
                    }
                }
            },
            SemanticConstraint::RatioOfDistances {
                num,
                den,
                axis,
                min,
                max,
                ..
            } => {
                let pts = (
                    anchor_points.get(&num[0]),
                    anchor_points.get(&num[1]),
                    anchor_points.get(&den[0]),
                    anchor_points.get(&den[1]),
                );
                match pts {
                    (Some(&n0), Some(&n1), Some(&d0), Some(&d1)) => {
                        let (dn, dd) = if let Some(ax_s) = axis {
                            let ax = MeasureAxis::parse(ax_s).unwrap_or(MeasureAxis::Z);
                            (
                                anchor_axis_distance(n0, n1, ax),
                                anchor_axis_distance(d0, d1, ax),
                            )
                        } else {
                            (anchor_distance(n0, n1), anchor_distance(d0, d1))
                        };
                        let measured = dn / dd.max(1e-9);
                        let ok = dd > 1e-9 && measured >= *min && measured <= *max;
                        let err = signed_range_error(measured, *min, *max);
                        let ax_label = axis.as_deref().unwrap_or("3d");
                        let num_part = plan
                            .anchors
                            .get(&num[0])
                            .map(|a| a.part.as_str())
                            .unwrap_or(num[0].as_str());
                        let hint = if ok {
                            "ok".into()
                        } else if measured < *min {
                            let need = (*min * dd) - dn;
                            format!(
                                "lengthen '{num_part}' ({ax_label}) by ~{need:.4}m so ratio {measured:.4} enters [{min:.4}, {max:.4}]"
                            )
                        } else {
                            let excess = dn - (*max * dd);
                            format!(
                                "shorten '{num_part}' ({ax_label}) by ~{excess:.4}m so ratio {measured:.4} enters [{min:.4}, {max:.4}]"
                            )
                        };
                        ConstraintEvalResult {
                            id,
                            kind: "ratioOfDistances".into(),
                            measured,
                            target_min: *min,
                            target_max: *max,
                            error: err,
                            passed: ok,
                            hint,
                            summary: format!(
                                "ratio({}..{} / {}..{}, {ax_label})={measured:.4} in [{min:.4}, {max:.4}]",
                                num[0], num[1], den[0], den[1]
                            ),
                            warning: warn,
                        }
                    }
                    _ => {
                        let missing = [&num[0], &num[1], &den[0], &den[1]]
                            .iter()
                            .find_map(|k| anchor_errors.get(*k).cloned())
                            .unwrap_or_else(|| {
                                format!(
                                    "missing anchor among {:?} / {:?}",
                                    num, den
                                )
                            });
                        ConstraintEvalResult {
                            id,
                            kind: "ratioOfDistances".into(),
                            measured: f64::NAN,
                            target_min: *min,
                            target_max: *max,
                            error: f64::NAN,
                            passed: false,
                            hint: missing.clone(),
                            summary: missing,
                            warning: warn,
                        }
                    }
                }
            }
            SemanticConstraint::Count { role, min, max, .. } => {
                let bound = resolve_group_parts(role, &plan.roles, parts_map);
                let present = bound
                    .iter()
                    .filter(|p| parts_map.contains_key(p.as_str()))
                    .count();
                let ok = present >= *min && present <= *max;
                let measured = present as f64;
                let err = signed_range_error(measured, *min as f64, *max as f64);
                let hint = if ok {
                    "ok".into()
                } else if present < *min {
                    format!(
                        "add {} part(s) to role '{role}' (currently {present}, target [{min}, {max}])",
                        *min - present
                    )
                } else {
                    format!(
                        "remove {} part(s) from role '{role}' (currently {present}, target [{min}, {max}])",
                        present - *max
                    )
                };
                ConstraintEvalResult {
                    id,
                    kind: "count".into(),
                    measured,
                    target_min: *min as f64,
                    target_max: *max as f64,
                    error: err,
                    passed: ok,
                    hint,
                    summary: format!("count({role})={present} in [{min}, {max}]"),
                    warning: warn,
                }
            }
            SemanticConstraint::Regularity {
                group,
                axis,
                max_cv,
                ..
            } => {
                let ax = MeasureAxis::parse(axis).unwrap_or(MeasureAxis::Z);
                let names = resolve_group_parts(group, &plan.roles, parts_map);
                let meshes: Vec<&PolyMesh> = names
                    .iter()
                    .filter_map(|p| parts_map.get(p.as_str()))
                    .collect();
                match measure_spacing_regularity(&meshes, ax) {
                    Ok(rep) => {
                        let ok = rep.cv <= *max_cv;
                        let err = signed_range_error(rep.cv, 0.0, *max_cv);
                        let hint = if ok {
                            "ok".into()
                        } else {
                            format!(
                                "redistribute parts in '{group}' evenly along {} (mean_step={:.4}m, cv={:.4} > max={:.4})",
                                ax.as_str(),
                                rep.mean_spacing,
                                rep.cv,
                                max_cv
                            )
                        };
                        ConstraintEvalResult {
                            id,
                            kind: "regularity".into(),
                            measured: rep.cv,
                            target_min: 0.0,
                            target_max: *max_cv,
                            error: err,
                            passed: ok,
                            hint,
                            summary: format!(
                                "regularity({group}, {}): n={}, mean={:.4}, cv={:.4} (max={:.4})",
                                ax.as_str(),
                                rep.count,
                                rep.mean_spacing,
                                rep.cv,
                                max_cv
                            ),
                            warning: warn,
                        }
                    }
                    Err(e) => ConstraintEvalResult {
                        id,
                        kind: "regularity".into(),
                        measured: f64::NAN,
                        target_min: 0.0,
                        target_max: *max_cv,
                        error: f64::NAN,
                        passed: false,
                        hint: format!("fix group '{group}': {e}"),
                        summary: format!("regularity({group}): {e}"),
                        warning: warn,
                    },
                }
            }
            SemanticConstraint::Attachment {
                child_anchor,
                parent_part,
                max_gap,
                ..
            } => {
                let pname = resolve_part_name(parent_part, &plan.roles);
                match (anchor_points.get(child_anchor), parts_map.get(pname)) {
                    (Some(&pt), Some(pmesh)) => match point_to_mesh_distance(pt, pmesh) {
                        Ok(gap) => {
                            let ok = gap <= *max_gap;
                            let err = signed_range_error(gap, 0.0, *max_gap);
                            let child_part = plan
                                .anchors
                                .get(child_anchor)
                                .map(|a| a.part.as_str())
                                .unwrap_or(child_anchor.as_str());
                            let hint = if ok {
                                "ok".into()
                            } else {
                                format!(
                                    "move '{child_part}' so anchor '{child_anchor}' meets '{pname}' (gap={gap:.4}m > max={max_gap:.4}m)"
                                )
                            };
                            ConstraintEvalResult {
                                id,
                                kind: "attachment".into(),
                                measured: gap,
                                target_min: 0.0,
                                target_max: *max_gap,
                                error: err,
                                passed: ok,
                                hint,
                                summary: format!(
                                    "attach({child_anchor} -> {pname}): gap={gap:.4} (max={max_gap:.4})"
                                ),
                                warning: warn,
                            }
                        }
                        Err(e) => ConstraintEvalResult {
                            id,
                            kind: "attachment".into(),
                            measured: f64::NAN,
                            target_min: 0.0,
                            target_max: *max_gap,
                            error: f64::NAN,
                            passed: false,
                            hint: e.clone(),
                            summary: e,
                            warning: warn,
                        },
                    },
                    _ => {
                        let msg = anchor_errors
                            .get(child_anchor)
                            .cloned()
                            .unwrap_or_else(|| {
                                format!(
                                    "attachment missing anchor '{child_anchor}' or parent part '{pname}'"
                                )
                            });
                        ConstraintEvalResult {
                            id,
                            kind: "attachment".into(),
                            measured: f64::NAN,
                            target_min: 0.0,
                            target_max: *max_gap,
                            error: f64::NAN,
                            passed: false,
                            hint: msg.clone(),
                            summary: msg,
                            warning: warn,
                        }
                    }
                }
            }
        };

        if !res.passed {
            all_passed = false;
        }
        results.push(res);
    }

    if let Some(expected) = ir.overall_bounds {
        let valid = expected.iter().all(|v| v.is_finite() && *v > 0.0);
        let (tol_min, tol_max, warn_msg) = if let Some([lo, hi]) = ir.overall_bounds_tolerance {
            if lo.is_finite() && hi.is_finite() && lo > 0.0 && hi >= lo {
                (lo, hi, None)
            } else {
                let w = format!(
                    "[CHECK] invalid overallBoundsTolerance [{lo}, {hi}]; falling back to [0.85, 1.15]"
                );
                warnings.push(w.clone());
                (0.85, 1.15, Some(w))
            }
        } else {
            let w = "[CHECK] overallBounds using legacy wide default tolerance [0.15, 3.0]; set explicit overallBoundsTolerance (e.g. [0.85, 1.15])".to_string();
            warnings.push(w.clone());
            (0.15, 3.0, Some(w))
        };
        let mut worst_ratio = 1.0_f64;
        let mut worst_err = 0.0_f64;
        let mut worst_axis = "x";
        let axes = ["x", "y", "z"];
        let mut ratio_ok = valid;
        if valid {
            for k in 0..3 {
                let r = assembly_bounds[k] / expected[k].max(1e-9);
                let e = signed_range_error(r, tol_min, tol_max);
                if e.abs() > worst_err.abs() || (worst_err == 0.0 && (r - 1.0).abs() > (worst_ratio - 1.0).abs()) {
                    worst_err = e;
                    worst_ratio = r;
                    worst_axis = axes[k];
                }
                if !(tol_min..=tol_max).contains(&r) {
                    ratio_ok = false;
                }
            }
        }
        let hint = if ratio_ok {
            "ok".into()
        } else {
            format!(
                "adjust assembly {worst_axis} extent (ratio={worst_ratio:.3}) into [{tol_min:.3}, {tol_max:.3}]"
            )
        };
        let res = ConstraintEvalResult {
            id: "overallBounds".into(),
            kind: "overallBounds".into(),
            measured: worst_ratio,
            target_min: tol_min,
            target_max: tol_max,
            error: worst_err,
            passed: ratio_ok,
            hint,
            summary: format!(
                "actual=[{:.3}, {:.3}, {:.3}] expected=[{:.3}, {:.3}, {:.3}] tol=[{tol_min:.2}, {tol_max:.2}]",
                assembly_bounds[0],
                assembly_bounds[1],
                assembly_bounds[2],
                expected[0],
                expected[1],
                expected[2]
            ),
            warning: warn_msg,
        };
        if !res.passed {
            all_passed = false;
        }
        results.push(res);
    }

    if let Some(ref hints) = ir.reference_hints {
        if hints.bilateral_symmetry && !part_bboxes.is_empty() {
            let x_mid = 0.5 * (global_min[0] + global_max[0]);
            let max_mid = 0.25 * assembly_bounds[0].max(0.1);
            let sym_ok = x_mid.abs() <= max_mid;
            let err = signed_range_error(x_mid.abs(), 0.0, max_mid);
            let res = ConstraintEvalResult {
                id: "bilateralSymmetryHint".into(),
                kind: "bilateralSymmetryHint".into(),
                measured: x_mid.abs(),
                target_min: 0.0,
                target_max: max_mid,
                error: err,
                passed: sym_ok,
                hint: if sym_ok {
                    "ok".into()
                } else {
                    format!("re-center assembly along x by {:.4}m", -x_mid)
                },
                summary: format!(
                    "assembly X midpoint={x_mid:.4} (width={:.4})",
                    assembly_bounds[0]
                ),
                warning: None,
            };
            if !res.passed {
                all_passed = false;
            }
            results.push(res);
        }
    }

    Ok((results, warnings, all_passed))
}
