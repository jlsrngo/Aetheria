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


pub(super) fn eval_curves_to_grease_pencil(
    graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    external: &BTreeMap<String, PolyMesh>,
    visiting: &mut BTreeSet<String>,
    cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::CurvesToGreasePencil { curve } = kind else { unreachable!() };
    Ok(    {
                let pts = GeometryNodeGraph::curve_points_of(graph.eval_node(curve, external, visiting, cache)?)
                    .map_err(|_| format!("[CHECK] CurvesToGreasePencil '{node_id}' expected Curve input"))?;
                GeoValue::GreasePencil(GeoGreasePencil {
                    strokes: vec![GeoGpStroke::new(pts)],
                    depth_order_3d: false,
                })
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
    Ok(    {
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
                GeoValue::Curve(stroke.points.clone())
            })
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
