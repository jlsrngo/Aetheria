//! Geometry node evaluation: eval_curve nodes (`geometry::nodes::eval_curve`, parity G38 split).
//! Extracted arm bodies from `GeometryNodeGraph::eval_node`; dispatch stays in `graph.rs`.

use super::graph::GeometryNodeGraph;
use super::*;
use crate::core::attributes::{AttributeDomain, AttributeStorage, GeometryAttributes, NamedAttribute};
use super::spatial::{field_ctx, named_float_attribute_map, nurbs_ctx};
use crate::core::math::Vec3;
use crate::core::PolyMesh;
use std::collections::{BTreeMap, BTreeSet};


pub(super) fn eval_resample_curve(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::ResampleCurve { curve, count } = kind else { unreachable!() };
    Ok(    {
                if *count < 2 {
                    return Err("[CHECK] ResampleCurve count must be >= 2".into());
                }
                let multi = graph.eval_node(curve, external, visiting, cache)?;
                match multi {
                    GeoValue::AttributedCurve { points, handles_left, handles_right, spline_type, mut attributes } => {
                        let splines = super::curve::sample_attributed_curve_splines(
                            &points,
                            &handles_left,
                            &handles_right,
                            spline_type,
                            &attributes,
                        );
                        if splines.len() > 1 {
                            let total_len: f64 = splines
                                .iter()
                                .map(|sp| sp.windows(2).map(|w| (w[1] - w[0]).len()).sum::<f64>())
                                .sum();
                            let spacing = (total_len / (*count - 1) as f64).max(1e-6);
                            let mut new_pts = Vec::new();
                            let mut new_offs = Vec::with_capacity(splines.len());
                            for sp in splines {
                                new_offs.push(new_pts.len() as i64);
                                if sp.len() < 2 {
                                    new_pts.extend(sp);
                                } else {
                                    new_pts.extend(crate::grease_pencil::resample_stroke(&sp, spacing));
                                }
                            }
                            attributes.attributes.insert(
                                "spline_offsets".into(),
                                NamedAttribute::new("spline_offsets", AttributeDomain::Curve, AttributeStorage::Int(new_offs)),
                            );
                            return Ok(GeoValue::AttributedCurve {
                                handles_left: new_pts.clone(),
                                handles_right: new_pts.clone(),
                                points: new_pts,
                                spline_type: CurveSplineType::Poly,
                                attributes,
                            });
                        }
                        let pts = splines.into_iter().next().unwrap_or_default();
                        if pts.is_empty() {
                            return Err("[CHECK] ResampleCurve input has no points".into());
                        }
                        let total: f64 = pts.windows(2).map(|w| (w[1] - w[0]).len()).sum();
                        let spacing = total / (*count - 1) as f64;
                        let out = if spacing <= 1e-12 {
                            vec![pts[0].clone(); *count]
                        } else {
                            crate::grease_pencil::resample_stroke(&pts, spacing)
                        };
                        GeoValue::Curve(out)
                    }
                    other => {
                        let pts = GeometryNodeGraph::curve_points_of(other)
                            .map_err(|_| format!("[CHECK] ResampleCurve '{node_id}' expected Curve input"))?;
                        if pts.is_empty() {
                            return Err("[CHECK] ResampleCurve input has no points".into());
                        }
                        let total: f64 = pts.windows(2).map(|w| (w[1] - w[0]).len()).sum();
                        let spacing = total / (*count - 1) as f64;
                        let out = if spacing <= 1e-12 {
                            vec![pts[0].clone(); *count]
                        } else {
                            crate::grease_pencil::resample_stroke(&pts, spacing)
                        };
                        GeoValue::Curve(out)
                    }
                }
            })
}

pub(super) fn eval_curve_to_points(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::CurveToPoints { curve } = kind else { unreachable!() };
    Ok(    {
                let pts = GeometryNodeGraph::curve_points_of(graph.eval_node(curve, external, visiting, cache)?)
                    .map_err(|_| format!("[CHECK] CurveToPoints '{node_id}' expected Curve input"))?;
                let samples: Vec<PointSample> = pts
                    .iter()
                    .enumerate()
                    .map(|(i, p)| {
                        let prev = pts[i.saturating_sub(1)];
                        let next = pts[(i + 1).min(pts.len() - 1)];
                        let tangent = next - prev;
                        let normal = tangent.cross(Vec3::Z);
                        let normal = if normal.len() > 1e-9 {
                            normal.normalized()
                        } else {
                            Vec3::Z
                        };
                        PointSample {
                            pos: *p,
                            normal,
                            yaw_rad: 0.0,
                        }
                    })
                    .collect();
                GeoValue::Points(samples)
            })
}

pub(super) fn eval_mesh_to_points(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::MeshToPoints { mesh } = kind else { unreachable!() };
    Ok(    {
                let mesh = GeometryNodeGraph::coerce_to_mesh(graph.eval_node(mesh, external, visiting, cache)?)?;
                let normals = vertex_normals(&mesh);
                let samples: Vec<PointSample> = mesh
                    .verts
                    .iter()
                    .enumerate()
                    .map(|(i, p)| PointSample {
                        pos: *p,
                        normal: normals[i],
                        yaw_rad: 0.0,
                    })
                    .collect();
                GeoValue::Points(samples)
            })
}

pub(super) fn eval_switch(
    graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::Switch { switch,
                false_input,
                true_input, } = kind else { unreachable!() };
    Ok(    {
                let chosen = if *switch { true_input } else { false_input };
                graph.eval_node(chosen, external, visiting, cache)?
            })
}

/// Curve points plus a first-point field context populated from the
/// curve's stored attributes (for once-per-spline field inputs of
/// Trim/Fillet/Subdivide-style nodes).
fn curve_pts_and_ctx(
    graph: &GeometryNodeGraph,
    curve_id: &str,
    node_id: &str,
    op: &str,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<(Vec<Vec3>, FieldContext), String> {
    let (pts, spline_type, attributes) = match graph.eval_node(curve_id, external, visiting, cache)? {
        GeoValue::Curve(pts) => (pts, CurveSplineType::default(), GeometryAttributes::new()),
        GeoValue::AttributedCurve { points, spline_type, attributes, .. } => (points, spline_type, attributes),
        _ => return Err(format!("[CHECK] {op} '{node_id}' expected Curve input")),
    };
    let mut ctx = field_ctx(0, pts.len(), pts.first().copied().unwrap_or(Vec3::ZERO), Vec3::Z);
    nurbs_ctx(&mut ctx, &attributes, 0, spline_type);
    ctx.named_float_attributes = Some(named_float_attribute_map(&attributes));
    Ok((pts, ctx))
}

pub(super) fn eval_fillet_curve(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::FilletCurve { curve, radius } = kind else { unreachable!() };
    Ok(    {
                let (pts, ctx) = curve_pts_and_ctx(graph, curve, node_id, "FilletCurve", external, visiting, cache)?;
                let r = radius.eval(&ctx);
                if !r.is_finite() {
                    return Err(format!("[CHECK] FilletCurve '{node_id}': radius must be finite (got {r})"));
                }
                GeoValue::Curve(fillet_polyline(&pts, r))
            })
}

pub(super) fn eval_trim_curve(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::TrimCurve { curve,
                start_u,
                end_u, } = kind else { unreachable!() };
    Ok(    {
                let (pts, ctx) = curve_pts_and_ctx(graph, curve, node_id, "TrimCurve", external, visiting, cache)?;
                let (su, eu) = (start_u.eval(&ctx), end_u.eval(&ctx));
                if !su.is_finite() || !eu.is_finite() {
                    return Err(format!("[CHECK] TrimCurve '{node_id}': start/end must be finite (got {su}, {eu})"));
                }
                let trimmed = trim_polyline(&pts, su, eu);
                if trimmed.len() < 2 {
                    return Err("[CHECK] TrimCurve range produced fewer than 2 points".into());
                }
                GeoValue::Curve(trimmed)
            })
}

pub(super) fn eval_reverse_curve(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::ReverseCurve { curve } = kind else { unreachable!() };
    Ok(    {
                let mut pts = GeometryNodeGraph::curve_points_of(graph.eval_node(curve, external, visiting, cache)?)
                    .map_err(|_| format!("[CHECK] ReverseCurve '{node_id}' expected Curve input"))?;
                pts.reverse();
                GeoValue::Curve(pts)
            })
}

pub(super) fn eval_subdivide_curve(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SubdivideCurve { curve, cuts } = kind else { unreachable!() };
    Ok(    {
                let (pts, spline_type, attributes) = match graph.eval_node(curve, external, visiting, cache)? {
                    GeoValue::Curve(pts) => (pts, CurveSplineType::default(), GeometryAttributes::new()),
                    GeoValue::AttributedCurve { points, spline_type, attributes, .. } => (points, spline_type, attributes),
                    _ => return Err(format!("[CHECK] SubdivideCurve '{node_id}' expected Curve input")),
                };
                let mut ctx = field_ctx(0, pts.len(), pts.first().copied().unwrap_or(Vec3::ZERO), Vec3::Z);
                nurbs_ctx(&mut ctx, &attributes, 0, spline_type);
                ctx.named_float_attributes = Some(named_float_attribute_map(&attributes));
                let cuts_f = cuts.eval(&ctx);
                if !cuts_f.is_finite() {
                    return Err(format!("[CHECK] SubdivideCurve '{node_id}': cuts must be finite (got {cuts_f})"));
                }
                let cuts_n = cuts_f.round().clamp(1.0, 64.0) as usize;
                GeoValue::Curve(subdivide_polyline(&pts, cuts_n))
            })
}

pub(super) fn eval_points_to_vertices(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::PointsToVertices { points } = kind else { unreachable!() };
    Ok(    {
                let GeoValue::Points(samples) = graph.eval_node(points, external, visiting, cache)? else {
                    return Err(format!("[CHECK] PointsToVertices '{node_id}' expected Points input"));
                };
                let mut mesh = PolyMesh::new();
                mesh.verts = samples.iter().map(|s| s.pos).collect();
                GeoValue::Mesh(mesh)
            })
}

pub(super) fn eval_points_to_curves(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::PointsToCurves { points } = kind else { unreachable!() };
    Ok(    {
                let GeoValue::Points(samples) = graph.eval_node(points, external, visiting, cache)? else {
                    return Err(format!("[CHECK] PointsToCurves '{node_id}' expected Points input"));
                };
                GeoValue::Curve(samples.iter().map(|s| s.pos).collect())
            })
}

pub(super) fn eval_store_curve_attribute(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::StoreCurveAttribute { curve,
                name,
                domain,
                value_field, } = kind else { unreachable!() };
    Ok(    {
                if name.trim().is_empty() {
                    return Err(format!(
                        "[CHECK] StoreCurveAttribute '{node_id}': attribute name must not be empty"
                    ));
                }
                let (points, handles_left, handles_right, spline_type, mut attributes) =
                    graph.eval_curve_attributed(curve, external, visiting, cache)
                        .map_err(|e| format!("[CHECK] StoreCurveAttribute '{node_id}': {e}"))?;
                let dom = match domain.trim().to_ascii_lowercase().as_str() {
                    "point" => AttributeDomain::Point,
                    "curve" => AttributeDomain::Curve,
                    other => {
                        return Err(format!(
                            "[CHECK] StoreCurveAttribute '{node_id}' unsupported domain '{other}'"
                        ))
                    }
                };
                let spline_type_codes = vec![spline_type.code()];
                let left_codes =
                    curve_int_attribute(&attributes, "handle_type_left", points.len(), 0);
                let right_codes =
                    curve_int_attribute(&attributes, "handle_type_right", points.len(), 0);
                let topo = std::sync::Arc::new(CurveTopology::with_types(
                    std::slice::from_ref(&points),
                    spline_type_codes,
                    left_codes,
                    right_codes,
                ));
                let parent = FieldContext {
                    curve_topology: Some(topo.clone()),
                    ..Default::default()
                };
                let values: Vec<f64> = match dom {
                    AttributeDomain::Point => (0..points.len())
                        .map(|gi| value_field.eval(&topo.point_context(gi, &parent)))
                        .collect(),
                    _ => vec![value_field.eval(&topo.curve_context(0, &parent))],
                };
                attributes.attributes.insert(
                    name.clone(),
                    NamedAttribute::new(name.clone(), dom, AttributeStorage::Float(values)),
                );
                GeoValue::AttributedCurve {
                    points,
                    handles_left,
                    handles_right,
                    spline_type,
                    attributes,
                }
            })
}

pub(super) fn eval_set_curve_handle_type(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetCurveHandleType { curve,
                handle_type,
                mode,
                selection_field, } = kind else { unreachable!() };
    Ok(    {
                let Some(code) = curve_handle_type_code(handle_type) else {
                    return Err(format!(
                        "[CHECK] SetCurveHandleType '{node_id}': unknown handle_type '{handle_type}'"
                    ));
                };
                let mode_lc = mode.trim().to_ascii_lowercase();
                if !matches!(mode_lc.as_str(), "left" | "right" | "both") {
                    return Err(format!(
                        "[CHECK] SetCurveHandleType '{node_id}': unknown mode '{mode}'"
                    ));
                }
                let (points, handles_left, handles_right, spline_type, mut attributes) =
                    graph.eval_curve_attributed(curve, external, visiting, cache)
                        .map_err(|e| format!("[CHECK] SetCurveHandleType '{node_id}': {e}"))?;
                let mut left_codes =
                    curve_int_attribute(&attributes, "handle_type_left", points.len(), 0);
                let mut right_codes =
                    curve_int_attribute(&attributes, "handle_type_right", points.len(), 0);
                let ranges = super::curve::split_spline_ranges(points.len(), &attributes);
                let spline_vecs: Vec<Vec<Vec3>> = ranges.iter().map(|&(s, e)| points[s..e].to_vec()).collect();
                let parent = FieldContext {
                    curve_topology: Some(std::sync::Arc::new(CurveTopology::with_types(
                        &spline_vecs,
                        vec![spline_type.code(); spline_vecs.len()],
                        left_codes.clone(),
                        right_codes.clone(),
                    ))),
                    ..Default::default()
                };
                let topo = parent.curve_topology.clone().unwrap();
                for gi in 0..points.len() {
                    let selected = match selection_field {
                        Some(sel) => sel.eval(&topo.point_context(gi, &parent)) > 0.5,
                        None => true,
                    };
                    if selected {
                        if mode_lc != "right" {
                            left_codes[gi] = code;
                        }
                        if mode_lc != "left" {
                            right_codes[gi] = code;
                        }
                    }
                }
                attributes.attributes.insert(
                    "handle_type_left".to_string(),
                    NamedAttribute::new(
                        "handle_type_left",
                        AttributeDomain::Point,
                        AttributeStorage::Int(left_codes),
                    ),
                );
                attributes.attributes.insert(
                    "handle_type_right".to_string(),
                    NamedAttribute::new(
                        "handle_type_right",
                        AttributeDomain::Point,
                        AttributeStorage::Int(right_codes),
                    ),
                );
                GeoValue::AttributedCurve {
                    points,
                    handles_left,
                    handles_right,
                    spline_type,
                    attributes,
                }
            })
}

pub(super) fn eval_set_curve_handles(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetCurveHandles { curve,
                mode,
                position_field,
                offset_field,
                selection_field, } = kind else { unreachable!() };
    Ok(    {
                let mode_lc = mode.trim().to_ascii_lowercase();
                if !matches!(mode_lc.as_str(), "left" | "right") {
                    return Err(format!(
                        "[CHECK] SetCurveHandles '{node_id}': mode must be left or right, got '{mode}'"
                    ));
                }
                let (points, mut handles_left, mut handles_right, spline_type, attributes) =
                    graph.eval_curve_attributed(curve, external, visiting, cache)
                        .map_err(|e| format!("[CHECK] SetCurveHandles '{node_id}': {e}"))?;
                let left_codes =
                    curve_int_attribute(&attributes, "handle_type_left", points.len(), 0);
                let right_codes =
                    curve_int_attribute(&attributes, "handle_type_right", points.len(), 0);
                let ranges = super::curve::split_spline_ranges(points.len(), &attributes);
                let spline_vecs: Vec<Vec<Vec3>> = ranges.iter().map(|&(s, e)| points[s..e].to_vec()).collect();
                let topo = std::sync::Arc::new(CurveTopology::with_types(
                    &spline_vecs,
                    vec![spline_type.code(); spline_vecs.len()],
                    left_codes,
                    right_codes,
                ));
                let parent = FieldContext {
                    curve_topology: Some(topo.clone()),
                    ..Default::default()
                };
                for gi in 0..points.len() {
                    let mut ctx = topo.point_context(gi, &parent);
                    ctx.curve_handle_left = handles_left.get(gi).copied().unwrap_or(ctx.pos);
                    ctx.curve_handle_right = handles_right.get(gi).copied().unwrap_or(ctx.pos);
                    let selected = match selection_field {
                        Some(sel) => sel.eval(&ctx) > 0.5,
                        None => true,
                    };
                    if !selected {
                        continue;
                    }
                    let target = position_field.eval_vec(&ctx)
                        + offset_field
                            .as_ref()
                            .map(|f| f.eval_vec(&ctx))
                            .unwrap_or(Vec3::ZERO);
                    if mode_lc == "left" {
                        if gi < handles_left.len() {
                            handles_left[gi] = target;
                        }
                    } else if gi < handles_right.len() {
                        handles_right[gi] = target;
                    }
                }
                GeoValue::AttributedCurve {
                    points,
                    handles_left,
                    handles_right,
                    spline_type,
                    attributes,
                }
            })
}

pub(super) fn eval_set_curve_spline_type(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetCurveSplineType { curve,
                spline_type,
                selection_field, } = kind else { unreachable!() };
    Ok(    {
                let Some(new_type) = CurveSplineType::from_name(spline_type) else {
                    return Err(format!(
                        "[CHECK] SetCurveSplineType '{node_id}': unknown spline_type '{spline_type}'"
                    ));
                };
                let (points, handles_left, handles_right, spline_type, attributes) =
                    graph.eval_curve_attributed(curve, external, visiting, cache)
                        .map_err(|e| format!("[CHECK] SetCurveSplineType '{node_id}': {e}"))?;
                let selected = match selection_field {
                    Some(sel) => {
                        let topo = std::sync::Arc::new(CurveTopology::with_types(
                            std::slice::from_ref(&points),
                            vec![spline_type.code()],
                            Vec::new(),
                            Vec::new(),
                        ));
                        let parent = FieldContext {
                            curve_topology: Some(topo.clone()),
                            ..Default::default()
                        };
                        sel.eval(&topo.curve_context(0, &parent)) > 0.5
                    }
                    None => true,
                };
                GeoValue::AttributedCurve {
                    points,
                    handles_left,
                    handles_right,
                    spline_type: if selected { new_type } else { spline_type },
                    attributes,
                }
            })
}

pub(super) fn eval_endpoint_selection(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::EndpointSelection {
        curve,
        start_size,
        end_size,
    } = kind
    else {
        unreachable!()
    };
    let (points, handles_left, handles_right, spline_type, mut attributes) = graph
        .eval_curve_attributed(curve, external, visiting, cache)
        .map_err(|e| format!("[CHECK] EndpointSelection '{node_id}': {e}"))?;
    let n = points.len();
    let mut ctx = field_ctx(0, n, points.first().copied().unwrap_or(Vec3::ZERO), Vec3::Z);
    nurbs_ctx(&mut ctx, &attributes, 0, spline_type);
    ctx.named_float_attributes = Some(named_float_attribute_map(&attributes));
    let eval_count = |f: &FieldExpr, what: &str| -> Result<usize, String> {
        let v = f.eval(&ctx);
        if !v.is_finite() {
            return Err(format!("[CHECK] EndpointSelection '{node_id}': {what} must be finite (got {v})"));
        }
        Ok(v.round().max(0.0) as usize)
    };
    let start_n = eval_count(start_size, "start_size")?;
    let end_n = eval_count(end_size, "end_size")?;
    let sel: Vec<bool> = (0..n)
        .map(|i| i < start_n || i >= n.saturating_sub(end_n))
        .collect();
    attributes.attributes.insert(
        "endpoint_selection".to_string(),
        NamedAttribute::new(
            "endpoint_selection",
            AttributeDomain::Point,
            AttributeStorage::Bool(sel),
        ),
    );
    Ok(GeoValue::AttributedCurve {
        points,
        handles_left,
        handles_right,
        spline_type,
        attributes,
    })
}

pub(super) fn eval_hair_groom_curves(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::HairGroomCurves {
        scalp,
        guide_count,
        points_per_strand,
        length,
        root_radius,
        tip_radius,
        children_per_guide,
        curl_radius,
        curl_turns_per_unit,
        comb_dir,
        comb_strength,
        smooth_iterations,
        smooth_strength,
        straighten_strength,
        length_scale,
        radial_segments,
        seed,
    } = kind
    else {
        unreachable!()
    };
    let scalp_mesh =
        GeometryNodeGraph::coerce_to_mesh(graph.eval_node(scalp, external, visiting, cache)?)?;
    if !length.is_finite() || *length <= 0.0 {
        return Err(format!(
            "[CHECK] HairGroomCurves '{node_id}': length must be positive and finite"
        ));
    }
    let pts_per_strand = (*points_per_strand).clamp(2, 64);
    let guide_n = (*guide_count).clamp(1, 2048);
    let roots = super::hair::distribute_hair_roots(&scalp_mesh, guide_n, *seed);
    if roots.is_empty() {
        return Err(format!(
            "[CHECK] HairGroomCurves '{node_id}': scalp mesh produced 0 roots"
        ));
    }
    let mut guides = Vec::with_capacity(roots.len());
    for root in &roots {
        let dir = if root.normal.len_sq() > 1e-12 {
            root.normal.normalized()
        } else {
            Vec3::Z
        };
        let mut pts = Vec::with_capacity(pts_per_strand);
        let mut radii = Vec::with_capacity(pts_per_strand);
        for i in 0..pts_per_strand {
            let t = i as f64 / (pts_per_strand - 1) as f64;
            pts.push(root.pos + dir * (*length * t));
            radii.push((*root_radius + (*tip_radius - *root_radius) * t).max(1e-6));
        }
        guides.push(super::hair::HairStrand::new(pts, radii));
    }
    let guide_set = super::hair::HairCurveSet::new(guides);
    let mut active_set = if *children_per_guide > 0 {
        super::hair::interpolate_hair_curves(
            &guide_set,
            &super::hair::HairInterpolateParams {
                children_per_guide: *children_per_guide,
                curl_radius: *curl_radius,
                curl_turns_per_unit: *curl_turns_per_unit,
                seed: *seed ^ 0xA5A5_5A5A_u64,
                ..Default::default()
            },
        )?
    } else {
        guide_set
    };
    if let Some(d) = comb_dir {
        if *comb_strength != 0.0 {
            super::hair::comb_hair_direction(
                &mut active_set,
                Vec3::new(d[0], d[1], d[2]),
                *comb_strength,
            )?;
        }
    }
    if *smooth_iterations > 0 && *smooth_strength > 0.0 {
        super::hair::smooth_hair(&mut active_set, *smooth_iterations, *smooth_strength)?;
    }
    if *straighten_strength > 0.0 {
        super::hair::straighten_hair(&mut active_set, *straighten_strength)?;
    }
    if (*length_scale - 1.0).abs() > 1e-12 {
        super::hair::scale_hair_length(&mut active_set, *length_scale)?;
    }
    let mesh = super::hair::hair_strands_to_tube_mesh(&active_set, *radial_segments, 1)?;
    Ok(GeoValue::Mesh(mesh))
}
