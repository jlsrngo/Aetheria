//! Geometry node evaluation: eval_gp nodes (`geometry::nodes::eval_gp`, parity G38 split).
//! Extracted arm bodies from `GeometryNodeGraph::eval_node`; dispatch stays in `graph.rs`.

use super::graph::GeometryNodeGraph;
use super::*;
use crate::core::math::Vec3;
use crate::core::PolyMesh;
use std::collections::{BTreeMap, BTreeSet};

/// Populates the Grease Pencil input-field slots from a stroke's
/// current values. Stroke-domain contexts (`point: None`) broadcast
/// the first point for point-domain slots — this kernel has no
/// domain-interpolation layer between GP field domains.
fn gp_fill_ctx(ctx: &mut FieldContext, stroke: &GeoGpStroke, point: Option<usize>) {
    let c4 = |c: [f32; 4]| [c[0] as f64, c[1] as f64, c[2] as f64, c[3] as f64];
    let idx = point.unwrap_or(0);
    ctx.gp_color = stroke
        .colors
        .get(idx)
        .or_else(|| stroke.colors.first())
        .map(|&c| c4(c))
        .unwrap_or([1.0; 4]);
    ctx.gp_softness = stroke
        .softness
        .get(idx)
        .or_else(|| stroke.softness.first())
        .map(|&v| v as f64)
        .unwrap_or(0.0);
    ctx.gp_fill_color = c4(stroke.fill_color);
    ctx.gp_opacity = stroke.opacity as f64;
    ctx.gp_fill_opacity = stroke.fill_opacity as f64;
    ctx.gp_draw_time = stroke
        .draw_times
        .get(idx)
        .or_else(|| stroke.draw_times.first())
        .map(|&v| v as f64)
        .unwrap_or(stroke.draw_time as f64);
    ctx.gp_fill_id = stroke.fill_id as f64;
    ctx.gp_visible = if stroke.visible { 1.0 } else { 0.0 };
    ctx.gp_material_index = stroke.material_index as f64;
}


use crate::core::attributes::{AttributeDomain, AttributeStorage, GeometryAttributes, NamedAttribute};

pub(super) fn eval_external_grease_pencil(
    _graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::ExternalGreasePencil { input_key } = kind else { unreachable!() };
    let gp = super::graph::current_external_gp(input_key).ok_or_else(|| {
        format!("[CHECK] missing external grease pencil '{input_key}' for GeometryNodeGraph")
    })?;
    Ok(GeoValue::GreasePencil(gp))
}

pub(super) fn eval_curves_to_grease_pencil(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::CurvesToGreasePencil { curve } = kind else { unreachable!() };
    let val = graph.eval_node(curve, external, visiting, cache)?;
    match val {
        GeoValue::AttributedCurve {
            points,
            attributes,
            ..
        } => {
            let radii: Option<&Vec<f64>> = attributes
                .attributes
                .get("radius")
                .and_then(|a| match &a.storage {
                    AttributeStorage::Float(v) => Some(v),
                    _ => None,
                });
            let colors: Option<&Vec<[f32; 4]>> = attributes
                .attributes
                .get("color")
                .and_then(|a| match &a.storage {
                    AttributeStorage::Color(v) => Some(v),
                    _ => None,
                });
            let softness_v: Option<&Vec<f64>> = attributes
                .attributes
                .get("softness")
                .and_then(|a| match &a.storage {
                    AttributeStorage::Float(v) => Some(v),
                    _ => None,
                });
            let draw_times_v: Option<&Vec<f64>> = attributes
                .attributes
                .get("draw_time")
                .and_then(|a| match &a.storage {
                    AttributeStorage::Float(v) => Some(v),
                    _ => None,
                });
            let counts: Vec<usize> = attributes
                .attributes
                .get("gp_stroke_counts")
                .and_then(|a| match &a.storage {
                    AttributeStorage::Int(v) => Some(v.iter().map(|&c| c.max(0) as usize).collect()),
                    _ => None,
                })
                .unwrap_or_else(|| vec![points.len()]);
            let cyclic_v = attributes.attributes.get("gp_stroke_cyclic").and_then(|a| match &a.storage {
                AttributeStorage::Bool(v) => Some(v),
                _ => None,
            });
            let opacity_v = attributes.attributes.get("gp_stroke_opacity").and_then(|a| match &a.storage {
                AttributeStorage::Float(v) => Some(v),
                _ => None,
            });
            let fill_opacity_v = attributes.attributes.get("gp_stroke_fill_opacity").and_then(|a| match &a.storage {
                AttributeStorage::Float(v) => Some(v),
                _ => None,
            });
            let fill_color_v = attributes.attributes.get("gp_stroke_fill_color").and_then(|a| match &a.storage {
                AttributeStorage::Color(v) => Some(v),
                _ => None,
            });
            let mat_v = attributes.attributes.get("gp_stroke_material_index").and_then(|a| match &a.storage {
                AttributeStorage::Int(v) => Some(v),
                _ => None,
            });
            let fill_id_v = attributes.attributes.get("gp_stroke_fill_id").and_then(|a| match &a.storage {
                AttributeStorage::Int(v) => Some(v),
                _ => None,
            });
            let vis_v = attributes.attributes.get("gp_stroke_visible").and_then(|a| match &a.storage {
                AttributeStorage::Bool(v) => Some(v),
                _ => None,
            });
            let sdraw_v = attributes.attributes.get("gp_stroke_draw_time").and_then(|a| match &a.storage {
                AttributeStorage::Float(v) => Some(v),
                _ => None,
            });
            let layer_v = attributes.attributes.get("gp_stroke_layers").and_then(|a| match &a.storage {
                AttributeStorage::String(v) => Some(v),
                _ => None,
            });
            let depth_order_3d = attributes
                .attributes
                .get("gp_depth_order_3d")
                .and_then(|a| match &a.storage {
                    AttributeStorage::Bool(v) => v.first().copied(),
                    _ => None,
                })
                .unwrap_or(false);

            let mut strokes = Vec::with_capacity(counts.len());
            let mut offset = 0usize;
            for (si, &cnt) in counts.iter().enumerate() {
                let end = (offset + cnt).min(points.len());
                let slice_pts = if offset < end {
                    points[offset..end].to_vec()
                } else {
                    Vec::new()
                };
                let mut gs = GeoGpStroke::new(slice_pts);
                for pi in 0..(end.saturating_sub(offset)) {
                    let gidx = offset + pi;
                    if let Some(rv) = radii.and_then(|v| v.get(gidx)) {
                        gs.pressures[pi] = *rv as f32;
                    }
                    if let Some(cv) = colors.and_then(|v| v.get(gidx)) {
                        gs.colors[pi] = *cv;
                    }
                    if let Some(sv) = softness_v.and_then(|v| v.get(gidx)) {
                        gs.softness[pi] = *sv as f32;
                    }
                    if let Some(dv) = draw_times_v.and_then(|v| v.get(gidx)) {
                        gs.draw_times[pi] = *dv as f32;
                    }
                }
                if let Some(&c) = cyclic_v.and_then(|v| v.get(si)) {
                    gs.cyclic = c;
                }
                if let Some(&o) = opacity_v.and_then(|v| v.get(si)) {
                    gs.opacity = o as f32;
                }
                if let Some(&fo) = fill_opacity_v.and_then(|v| v.get(si)) {
                    gs.fill_opacity = fo as f32;
                }
                if let Some(&fc) = fill_color_v.and_then(|v| v.get(si)) {
                    gs.fill_color = fc;
                }
                if let Some(&mi) = mat_v.and_then(|v| v.get(si)) {
                    gs.material_index = mi.max(0) as usize;
                }
                if let Some(&fid) = fill_id_v.and_then(|v| v.get(si)) {
                    gs.fill_id = fid as i32;
                }
                if let Some(&vis) = vis_v.and_then(|v| v.get(si)) {
                    gs.visible = vis;
                }
                if let Some(&dt) = sdraw_v.and_then(|v| v.get(si)) {
                    gs.draw_time = dt as f32;
                }
                if let Some(lname) = layer_v.and_then(|v| v.get(si)) {
                    gs.layer = lname.clone();
                }
                strokes.push(gs);
                offset = end;
            }
            Ok(GeoValue::GreasePencil(GeoGreasePencil {
                strokes,
                depth_order_3d,
            }))
        }
        other => {
            let pts = GeometryNodeGraph::curve_points_of(other)
                .map_err(|_| format!("[CHECK] CurvesToGreasePencil '{node_id}' expected Curve input"))?;
            Ok(GeoValue::GreasePencil(GeoGreasePencil {
                strokes: vec![GeoGpStroke::new(pts)],
                depth_order_3d: false,
            }))
        }
    }
}

pub(super) fn eval_grease_pencil_to_attributed_curves(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GreasePencilToAttributedCurves { grease_pencil, all_strokes } = kind else { unreachable!() };
    let gp = graph
        .eval_grease_pencil(grease_pencil, external, visiting, cache)
        .map_err(|e| format!("[CHECK] GreasePencilToAttributedCurves '{node_id}': {e}"))?;
    let selected: &[GeoGpStroke] = if *all_strokes || gp.strokes.is_empty() {
        &gp.strokes
    } else {
        &gp.strokes[..1]
    };
    let mut pts: Vec<Vec3> = Vec::new();
    let mut radii: Vec<f64> = Vec::new();
    let mut colors: Vec<[f32; 4]> = Vec::new();
    let mut softness: Vec<f64> = Vec::new();
    let mut draw_times: Vec<f64> = Vec::new();
    let mut counts: Vec<i64> = Vec::with_capacity(selected.len());
    let mut cyclics: Vec<bool> = Vec::with_capacity(selected.len());
    let mut opacities: Vec<f64> = Vec::with_capacity(selected.len());
    let mut fill_opacities: Vec<f64> = Vec::with_capacity(selected.len());
    let mut fill_colors: Vec<[f32; 4]> = Vec::with_capacity(selected.len());
    let mut mat_indices: Vec<i64> = Vec::with_capacity(selected.len());
    let mut fill_ids: Vec<i64> = Vec::with_capacity(selected.len());
    let mut visibles: Vec<bool> = Vec::with_capacity(selected.len());
    let mut sdraws: Vec<f64> = Vec::with_capacity(selected.len());
    let mut layers: Vec<String> = Vec::with_capacity(selected.len());
    for s in selected {
        let n = s.points.len();
        pts.extend(s.points.iter().copied());
        for pi in 0..n {
            radii.push(s.pressures.get(pi).copied().unwrap_or(1.0) as f64);
            colors.push(s.colors.get(pi).copied().unwrap_or([1.0; 4]));
            softness.push(s.softness.get(pi).copied().unwrap_or(0.0) as f64);
            draw_times.push(s.draw_times.get(pi).copied().unwrap_or(s.draw_time) as f64);
        }
        counts.push(n as i64);
        cyclics.push(s.cyclic);
        opacities.push(s.opacity as f64);
        fill_opacities.push(s.fill_opacity as f64);
        fill_colors.push(s.fill_color);
        mat_indices.push(s.material_index as i64);
        fill_ids.push(s.fill_id as i64);
        visibles.push(s.visible);
        sdraws.push(s.draw_time as f64);
        layers.push(s.layer.clone());
    }
    let mut attributes = GeometryAttributes::new();
    attributes.attributes.insert("radius".into(), NamedAttribute::new("radius", AttributeDomain::Point, AttributeStorage::Float(radii)));
    attributes.attributes.insert("color".into(), NamedAttribute::new("color", AttributeDomain::Point, AttributeStorage::Color(colors)));
    attributes.attributes.insert("softness".into(), NamedAttribute::new("softness", AttributeDomain::Point, AttributeStorage::Float(softness)));
    attributes.attributes.insert("draw_time".into(), NamedAttribute::new("draw_time", AttributeDomain::Point, AttributeStorage::Float(draw_times)));
    attributes.attributes.insert("gp_stroke_counts".into(), NamedAttribute::new("gp_stroke_counts", AttributeDomain::Curve, AttributeStorage::Int(counts)));
    attributes.attributes.insert("gp_stroke_cyclic".into(), NamedAttribute::new("gp_stroke_cyclic", AttributeDomain::Curve, AttributeStorage::Bool(cyclics)));
    attributes.attributes.insert("gp_stroke_opacity".into(), NamedAttribute::new("gp_stroke_opacity", AttributeDomain::Curve, AttributeStorage::Float(opacities)));
    attributes.attributes.insert("gp_stroke_fill_opacity".into(), NamedAttribute::new("gp_stroke_fill_opacity", AttributeDomain::Curve, AttributeStorage::Float(fill_opacities)));
    attributes.attributes.insert("gp_stroke_fill_color".into(), NamedAttribute::new("gp_stroke_fill_color", AttributeDomain::Curve, AttributeStorage::Color(fill_colors)));
    attributes.attributes.insert("gp_stroke_material_index".into(), NamedAttribute::new("gp_stroke_material_index", AttributeDomain::Curve, AttributeStorage::Int(mat_indices)));
    attributes.attributes.insert("gp_stroke_fill_id".into(), NamedAttribute::new("gp_stroke_fill_id", AttributeDomain::Curve, AttributeStorage::Int(fill_ids)));
    attributes.attributes.insert("gp_stroke_visible".into(), NamedAttribute::new("gp_stroke_visible", AttributeDomain::Curve, AttributeStorage::Bool(visibles)));
    attributes.attributes.insert("gp_stroke_draw_time".into(), NamedAttribute::new("gp_stroke_draw_time", AttributeDomain::Curve, AttributeStorage::Float(sdraws)));
    attributes.attributes.insert("gp_stroke_layers".into(), NamedAttribute::new("gp_stroke_layers", AttributeDomain::Curve, AttributeStorage::String(layers)));
    attributes.attributes.insert("gp_depth_order_3d".into(), NamedAttribute::new("gp_depth_order_3d", AttributeDomain::Layer, AttributeStorage::Bool(vec![gp.depth_order_3d])));
    Ok(GeoValue::AttributedCurve {
        handles_left: pts.clone(),
        handles_right: pts.clone(),
        points: pts,
        spline_type: super::curve::CurveSplineType::Poly,
        attributes,
    })
}

pub(super) fn eval_grease_pencil_to_curves(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GreasePencilToCurves { grease_pencil,
                stroke_index, all_strokes, } = kind else { unreachable!() };
    let gp = graph
        .eval_grease_pencil(grease_pencil, external, visiting, cache)
        .map_err(|e| format!("[CHECK] GreasePencilToCurves '{node_id}': {e}"))?;
    if *all_strokes {
        let mut pts: Vec<Vec3> = Vec::new();
        for s in &gp.strokes {
            pts.extend(s.points.iter().copied());
        }
        return Ok(GeoValue::Curve(pts));
    }
    let stroke = gp.strokes.get(*stroke_index).ok_or_else(|| {
        format!(
            "[CHECK] GreasePencilToCurves '{node_id}': stroke_index {stroke_index} out of range ({} strokes)",
            gp.strokes.len()
        )
    })?;
    Ok(GeoValue::Curve(stroke.points.clone()))
}

pub(super) fn eval_set_grease_pencil_color(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetGreasePencilColor { grease_pencil,
                mode,
                color_field,
                opacity_field,
                selection_field, } = kind else { unreachable!() };
    Ok(    {
                let mode_lc = mode.trim().to_ascii_lowercase();
                if !matches!(mode_lc.as_str(), "stroke" | "fill") {
                    return Err(format!(
                        "[CHECK] SetGreasePencilColor '{node_id}': mode must be stroke or fill, got '{mode}'"
                    ));
                }
                let mut gp = graph
                    .eval_grease_pencil(grease_pencil, external, visiting, cache)
                    .map_err(|e| format!("[CHECK] SetGreasePencilColor '{node_id}': {e}"))?;
                let splines: Vec<Vec<Vec3>> =
                    gp.strokes.iter().map(|s| s.points.clone()).collect();
                let topo = std::sync::Arc::new(CurveTopology::with_types(
                    &splines,
                    vec![CurveSplineType::Poly.code(); splines.len()],
                    Vec::new(),
                    Vec::new(),
                ));
                let parent = FieldContext {
                    curve_topology: Some(topo.clone()),
                    ..Default::default()
                };
                if mode_lc == "stroke" {
                    let mut global = 0usize;
                    for stroke in &mut gp.strokes {
                        for pi in 0..stroke.points.len() {
                            let mut ctx = topo.point_context(global, &parent);
                            gp_fill_ctx(&mut ctx, stroke, Some(pi));
                            global += 1;
                            let selected = match selection_field {
                                Some(sel) => sel.eval(&ctx) > 0.5,
                                None => true,
                            };
                            if selected {
                                let c = color_field.eval_color(&ctx);
                                let alpha = opacity_field
                                    .as_ref()
                                    .map(|f| f.eval(&ctx).clamp(0.0, 1.0))
                                    .unwrap_or(c[3].clamp(0.0, 1.0));
                                stroke.colors[pi] = [c[0] as f32, c[1] as f32, c[2] as f32, alpha as f32];
                            }
                        }
                    }
                } else {
                    for (si, stroke) in gp.strokes.iter_mut().enumerate() {
                        let mut ctx = topo.curve_context(si, &parent);
                        gp_fill_ctx(&mut ctx, stroke, None);
                        let selected = match selection_field {
                            Some(sel) => sel.eval(&ctx) > 0.5,
                            None => true,
                        };
                        if selected {
                            let c = color_field.eval_color(&ctx);
                            // Fill color and fill opacity are separate attributes
                            // (Blender Set Grease Pencil Color): the opacity field
                            // never overwrites the color's alpha channel.
                            let opacity = opacity_field
                                .as_ref()
                                .map(|f| f.eval(&ctx).clamp(0.0, 1.0))
                                .unwrap_or(c[3].clamp(0.0, 1.0));
                            stroke.fill_color = [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32];
                            stroke.fill_opacity = opacity as f32;
                        }
                    }
                }
                GeoValue::GreasePencil(gp)
            })
}

pub(super) fn eval_set_grease_pencil_opacity(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetGreasePencilOpacity { grease_pencil,
                opacity_field,
                selection_field, } = kind else { unreachable!() };
    Ok(    {
                let mut gp = graph
                    .eval_grease_pencil(grease_pencil, external, visiting, cache)
                    .map_err(|e| format!("[CHECK] SetGreasePencilOpacity '{node_id}': {e}"))?;
                let splines: Vec<Vec<Vec3>> =
                    gp.strokes.iter().map(|s| s.points.clone()).collect();
                let topo = std::sync::Arc::new(CurveTopology::with_types(
                    &splines,
                    vec![CurveSplineType::Poly.code(); splines.len()],
                    Vec::new(),
                    Vec::new(),
                ));
                let parent = FieldContext {
                    curve_topology: Some(topo.clone()),
                    ..Default::default()
                };
                for (si, stroke) in gp.strokes.iter_mut().enumerate() {
                    let mut ctx = topo.curve_context(si, &parent);
                    gp_fill_ctx(&mut ctx, stroke, None);
                    let selected = match selection_field {
                        Some(sel) => sel.eval(&ctx) > 0.5,
                        None => true,
                    };
                    if selected {
                        stroke.opacity = opacity_field.eval(&ctx).clamp(0.0, 1.0) as f32;
                    }
                }
                GeoValue::GreasePencil(gp)
            })
}

pub(super) fn eval_set_grease_pencil_softness(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetGreasePencilSoftness { grease_pencil,
                softness_field,
                selection_field, } = kind else { unreachable!() };
    Ok(    {
                let mut gp = graph
                    .eval_grease_pencil(grease_pencil, external, visiting, cache)
                    .map_err(|e| format!("[CHECK] SetGreasePencilSoftness '{node_id}': {e}"))?;
                let splines: Vec<Vec<Vec3>> =
                    gp.strokes.iter().map(|s| s.points.clone()).collect();
                let topo = std::sync::Arc::new(CurveTopology::with_types(
                    &splines,
                    vec![CurveSplineType::Poly.code(); splines.len()],
                    Vec::new(),
                    Vec::new(),
                ));
                let parent = FieldContext {
                    curve_topology: Some(topo.clone()),
                    ..Default::default()
                };
                let mut global = 0usize;
                for stroke in &mut gp.strokes {
                    for pi in 0..stroke.points.len() {
                        let mut ctx = topo.point_context(global, &parent);
                        gp_fill_ctx(&mut ctx, stroke, Some(pi));
                        global += 1;
                        let selected = match selection_field {
                            Some(sel) => sel.eval(&ctx) > 0.5,
                            None => true,
                        };
                        if selected {
                            stroke.softness[pi] = softness_field.eval(&ctx).max(0.0) as f32;
                        }
                    }
                }
                GeoValue::GreasePencil(gp)
            })
}

pub(super) fn eval_set_grease_pencil_depth_mode(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetGreasePencilDepthMode { grease_pencil, mode } = kind else { unreachable!() };
    Ok(    {
                let depth_3d = match mode.trim().to_ascii_lowercase().as_str() {
                    "layers_2d" => false,
                    "location_3d" => true,
                    other => {
                        return Err(format!(
                            "[CHECK] SetGreasePencilDepthMode '{node_id}': unknown mode '{other}' (expected layers_2d or location_3d)"
                        ))
                    }
                };
                let mut gp = graph
                    .eval_grease_pencil(grease_pencil, external, visiting, cache)
                    .map_err(|e| format!("[CHECK] SetGreasePencilDepthMode '{node_id}': {e}"))?;
                gp.depth_order_3d = depth_3d;
                GeoValue::GreasePencil(gp)
            })
}

fn gp_topo(gp: &GeoGreasePencil) -> std::sync::Arc<CurveTopology> {
    let splines: Vec<Vec<Vec3>> = gp.strokes.iter().map(|s| s.points.clone()).collect();
    std::sync::Arc::new(CurveTopology::with_types(
        &splines,
        vec![CurveSplineType::Poly.code(); splines.len()],
        Vec::new(),
        Vec::new(),
    ))
}

pub(super) fn eval_set_grease_pencil_stroke_visibility(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetGreasePencilStrokeVisibility { grease_pencil, visibility_field, selection_field } = kind else { unreachable!() };
    let mut gp = graph
        .eval_grease_pencil(grease_pencil, external, visiting, cache)
        .map_err(|e| format!("[CHECK] SetGreasePencilStrokeVisibility '{node_id}': {e}"))?;
    let topo = gp_topo(&gp);
    let parent = FieldContext {
        curve_topology: Some(topo.clone()),
        ..Default::default()
    };
    for (si, stroke) in gp.strokes.iter_mut().enumerate() {
        let mut ctx = topo.curve_context(si, &parent);
        gp_fill_ctx(&mut ctx, stroke, None);
        let selected = match selection_field {
            Some(sel) => sel.eval(&ctx) > 0.5,
            None => true,
        };
        if selected {
            stroke.visible = visibility_field.eval(&ctx) > 0.5;
        }
    }
    Ok(GeoValue::GreasePencil(gp))
}

pub(super) fn eval_set_grease_pencil_fill_id(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetGreasePencilFillId { grease_pencil, fill_id_field, selection_field } = kind else { unreachable!() };
    let mut gp = graph
        .eval_grease_pencil(grease_pencil, external, visiting, cache)
        .map_err(|e| format!("[CHECK] SetGreasePencilFillId '{node_id}': {e}"))?;
    let topo = gp_topo(&gp);
    let parent = FieldContext {
        curve_topology: Some(topo.clone()),
        ..Default::default()
    };
    for (si, stroke) in gp.strokes.iter_mut().enumerate() {
        let mut ctx = topo.curve_context(si, &parent);
        gp_fill_ctx(&mut ctx, stroke, None);
        let selected = match selection_field {
            Some(sel) => sel.eval(&ctx) > 0.5,
            None => true,
        };
        if selected {
            stroke.fill_id = fill_id_field.eval(&ctx).round() as i32;
        }
    }
    Ok(GeoValue::GreasePencil(gp))
}

pub(super) fn eval_set_grease_pencil_draw_time(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::SetGreasePencilDrawTime { grease_pencil, draw_time_field, selection_field } = kind else { unreachable!() };
    let mut gp = graph
        .eval_grease_pencil(grease_pencil, external, visiting, cache)
        .map_err(|e| format!("[CHECK] SetGreasePencilDrawTime '{node_id}': {e}"))?;
    let topo = gp_topo(&gp);
    let parent = FieldContext {
        curve_topology: Some(topo.clone()),
        ..Default::default()
    };
    let mut global = 0usize;
    for stroke in &mut gp.strokes {
        for pi in 0..stroke.points.len() {
            let mut ctx = topo.point_context(global, &parent);
            gp_fill_ctx(&mut ctx, stroke, Some(pi));
            global += 1;
            let selected = match selection_field {
                Some(sel) => sel.eval(&ctx) > 0.5,
                None => true,
            };
            if selected {
                stroke.draw_times[pi] = draw_time_field.eval(&ctx) as f32;
            }
        }
    }
    Ok(GeoValue::GreasePencil(gp))
}

pub(super) fn eval_grease_pencil_material_info(
    _graph: &GeometryNodeGraph,
    _node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::GreasePencilMaterialInfo { material_index } = kind else { unreachable!() };
    Ok(GeoValue::Str(format!("material:{material_index}")))
}

pub(super) fn eval_named_layer_selection(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::NamedLayerSelection { grease_pencil, layer_name } = kind else { unreachable!() };
    let mut gp = graph
        .eval_grease_pencil(grease_pencil, external, visiting, cache)
        .map_err(|e| format!("[CHECK] NamedLayerSelection '{node_id}': {e}"))?;
    if !gp.strokes.iter().any(|s| &s.layer == layer_name) {
        return Err(format!(
            "[CHECK] NamedLayerSelection '{node_id}': unknown layer '{layer_name}'"
        ));
    }
    gp.strokes.retain(|s| &s.layer == layer_name);
    Ok(GeoValue::GreasePencil(gp))
}

pub(super) fn eval_merge_layers(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::MergeLayers { first, second } = kind else { unreachable!() };
    let mut gp = graph
        .eval_grease_pencil(first, external, visiting, cache)
        .map_err(|e| format!("[CHECK] MergeLayers '{node_id}': {e}"))?;
    let other = graph
        .eval_grease_pencil(second, external, visiting, cache)
        .map_err(|e| format!("[CHECK] MergeLayers '{node_id}': {e}"))?;
    gp.strokes.extend(other.strokes);
    Ok(GeoValue::GreasePencil(gp))
}
