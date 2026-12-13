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
                stroke_index, } = kind else { unreachable!() };
    Ok(    {
                let gp = graph
                    .eval_grease_pencil(grease_pencil, external, visiting, cache)
                    .map_err(|e| format!("[CHECK] GreasePencilToCurves '{node_id}': {e}"))?;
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
