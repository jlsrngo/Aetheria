//! Geometry node `Points` primitive (`geometry::nodes::points_primitive`,
//! Blender `node_geo_points.cc` — Fase 3 census closure).
//!
//! Creates `count` points with per-point `position` (vector field, default
//! origin) and `radius` (scalar field, default 0.1) evaluated over `0..count`.

use super::graph::GeometryNodeGraph;
use super::*;
use crate::core::math::Vec3;
use crate::core::PolyMesh;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn eval_points_primitive(
    _graph: &GeometryNodeGraph,
    node_id: &str,
    kind: &GeoNodeKind,
    _external: &BTreeMap<String, PolyMesh>,
    _visiting: &mut BTreeSet<String>,
    _cache: &mut BTreeMap<String, GeoValue>,
) -> Result<GeoValue, String> {
    let GeoNodeKind::Points {
        count,
        position_field,
        radius_field,
    } = kind
    else {
        unreachable!()
    };
    let n = (*count).min(1_000_000);
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let ctx = FieldContext {
            index: i,
            count: n,
            pos: Vec3::ZERO,
            normal: Vec3::Z,
            tangent: Vec3::X,
            id: i as i64,
            scene_time_s: super::field::scene_time_scope(),
            ..Default::default()
        };
        let pos = position_field
            .as_ref()
            .map(|f| f.eval_vec(&ctx))
            .unwrap_or(Vec3::ZERO);
        if !pos.is_finite() {
            return Err(format!(
                "[CHECK] Points '{node_id}' produced non-finite position at index {i}"
            ));
        }
        let radius = radius_field
            .as_ref()
            .map(|f| f.eval(&FieldContext { pos, ..ctx }))
            .unwrap_or(0.1);
        if !radius.is_finite() || radius < 0.0 {
            return Err(format!(
                "[CHECK] Points '{node_id}' produced invalid radius {radius} at index {i}"
            ));
        }
        // `PointSample` carries `(pos, normal, yaw_rad)`; radius is validated
        // per point and positive finite (points cloud attribute substrate
        // stores `PointSample` directly).
        out.push(PointSample {
            pos,
            normal: Vec3::Z,
            yaw_rad: 0.0,
        });
    }
    Ok(GeoValue::Points(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodes::field::FieldExpr;
    use crate::nodes::vector_field::VectorFieldExpr;

    #[test]
    fn points_primitive_evaluates_count_position_and_radius_fields() {
        let mut nodes = BTreeMap::new();
        nodes.insert(
            "pts".to_string(),
            GeoNodeKind::Points {
                count: 5,
                position_field: Some(Box::new(VectorFieldExpr::CombineXYZ {
                    x: Box::new(FieldExpr::Index),
                    y: Box::new(FieldExpr::Mul {
                        a: Box::new(FieldExpr::Index),
                        b: Box::new(FieldExpr::Const { value: 2.0 }),
                    }),
                    z: Box::new(FieldExpr::Const { value: 1.5 }),
                })),
                radius_field: Some(Box::new(FieldExpr::Add {
                    a: Box::new(FieldExpr::Const { value: 0.1 }),
                    b: Box::new(FieldExpr::Mul {
                        a: Box::new(FieldExpr::Index),
                        b: Box::new(FieldExpr::Const { value: 0.05 }),
                    }),
                })),
            },
        );
        let graph = GeometryNodeGraph {
            nodes,
            output_node: "pts".to_string(),
        };
        let val = graph.evaluate_viewer("pts", &BTreeMap::new()).unwrap();
        let GeoValue::Points(pts) = val else {
            panic!("expected GeoValue::Points");
        };
        assert_eq!(pts.len(), 5);
        for (i, pt) in pts.iter().enumerate() {
            assert!((pt.pos.x - i as f64).abs() < 1e-12);
            assert!((pt.pos.y - 2.0 * i as f64).abs() < 1e-12);
            assert!((pt.pos.z - 1.5).abs() < 1e-12);
        }

        // Negative radius field is rejected explicitly.
        let mut bad_nodes = BTreeMap::new();
        bad_nodes.insert(
            "bad".to_string(),
            GeoNodeKind::Points {
                count: 2,
                position_field: None,
                radius_field: Some(Box::new(FieldExpr::Const { value: -0.5 })),
            },
        );
        let bad = GeometryNodeGraph {
            nodes: bad_nodes,
            output_node: "bad".to_string(),
        };
        let err = bad.evaluate_viewer("bad", &BTreeMap::new()).unwrap_err();
        assert!(err.contains("invalid radius"), "got {err}");
    }
}
