    use super::super::*;
    use crate::core::attributes::AttributeStorage;
    use crate::core::math::Vec3;
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn curve_primitives_and_curve_ops_work() {
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert(
            "arc".into(),
            GeoNodeKind::CurvePrimitiveArc {
                center: [0.0, 0.0, 0.0],
                start: [1.0, 0.0, 0.0],
                end: [0.0, 1.0, 0.0],
                resolution: 4,
            },
        );
        nodes.insert(
            "circle".into(),
            GeoNodeKind::CurvePrimitiveCircle { radius: 2.0, resolution: 8 },
        );
        nodes.insert(
            "star".into(),
            GeoNodeKind::CurvePrimitiveStar {
                inner_radius: 0.5,
                outer_radius: 1.0,
                points: 5,
                resolution: 2,
            },
        );
        nodes.insert(
            "spiral".into(),
            GeoNodeKind::CurvePrimitiveSpiral {
                start_radius: 0.5,
                end_radius: 1.5,
                rotations: 2.0,
                steps: 16,
            },
        );
        nodes.insert(
            "bez".into(),
            GeoNodeKind::CurvePrimitiveBezierSegment {
                start: [0.0, 0.0, 0.0],
                start_handle: [0.0, 1.0, 0.0],
                end_handle: [1.0, 1.0, 0.0],
                end: [1.0, 0.0, 0.0],
                resolution: 8,
            },
        );

        let eval_curve = |id: &str| -> Vec<Vec3> {
            // Curve outputs cannot coerce to Mesh; verify via a FillCurve wrapper instead.
            let mut with_fill = nodes.clone();
            with_fill.insert(
                "fill".into(),
                GeoNodeKind::FillCurve { curve: id.into() },
            );
            let fill_graph = GeometryNodeGraph {
                nodes: with_fill,
                output_node: "fill".into(),
            };
            let mesh = fill_graph.evaluate_mesh(&BTreeMap::new()).unwrap();
            assert!(!mesh.faces.is_empty(), "fill of {id} must produce faces");
            mesh.verts
        };

        let arc_pts = eval_curve("arc");
        assert!(arc_pts.len() >= 5);
        for p in arc_pts.iter().take(5) {
            assert!((p.len() - 1.0).abs() < 1e-6, "arc points stay on unit circle: {p:?}");
        }

        let circle_pts = eval_curve("circle");
        assert!(circle_pts.len() >= 8);

        let star_pts = eval_curve("star");
        let max_r = star_pts.iter().map(|p| p.len()).fold(0.0f64, f64::max);
        let min_r = star_pts.iter().map(|p| p.len()).fold(f64::INFINITY, f64::min);
        assert!(max_r > 0.99 && min_r < 0.51, "star radii span {min_r}..{max_r}");

        let spiral_pts = eval_curve("spiral");
        assert!(spiral_pts.len() >= 17);

        // Fillet/trim/reverse/subdivide on a polyline graph.
        let mut cnodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        cnodes.insert(
            "corner".into(),
            GeoNodeKind::LineCurve {
                points: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
            },
        );
        cnodes.insert(
            "filleted".into(),
            GeoNodeKind::FilletCurve { curve: "corner".into(), radius: 0.3 },
        );
        cnodes.insert(
            "trimmed".into(),
            GeoNodeKind::TrimCurve {
                curve: "corner".into(),
                start_u: 0.25,
                end_u: 0.75,
            },
        );
        cnodes.insert(
            "reversed".into(),
            GeoNodeKind::ReverseCurve { curve: "corner".into() },
        );
        cnodes.insert(
            "subdiv".into(),
            GeoNodeKind::SubdivideCurve { curve: "corner".into(), cuts: 4 },
        );
        cnodes.insert(
            "filled".into(),
            GeoNodeKind::FillCurve { curve: "filleted".into() },
        );
        let cgraph = GeometryNodeGraph {
            nodes: cnodes.clone(),
            output_node: "filled".into(),
        };
        assert!(!cgraph.evaluate_mesh(&BTreeMap::new()).unwrap().faces.is_empty());

        // Direct helper checks for trim/reverse/subdivide counts via Fillet output verts.
        let filleted = fillet_polyline(
            &[Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.0, 1.0, 0.0)],
            0.3,
        );
        assert!(filleted.len() > 3);
        assert!(!filleted.iter().any(|p| (p.x - 1.0).abs() < 1e-9 && p.y.abs() < 1e-9), "sharp corner cut away");
        let trimmed = trim_polyline(
            &[Vec3::new(0.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0)],
            0.25,
            0.75,
        );
        assert_eq!(trimmed.len(), 2);
        assert!((trimmed[0].x - 0.5).abs() < 1e-9 && (trimmed[1].x - 1.5).abs() < 1e-9);
        let subdiv = subdivide_polyline(&[Vec3::ZERO, Vec3::X], 4);
        assert_eq!(subdiv.len(), 5);
    }

    #[test]
    fn curve_topology_and_handle_graph_nodes_work() {
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert(
            "line".into(),
            GeoNodeKind::LineCurve {
                points: vec![[0.0, 0.0, 0.0], [3.0, 0.0, 0.0], [3.0, 4.0, 0.0]],
            },
        );
        nodes.insert(
            "store_sp".into(),
            GeoNodeKind::StoreCurveAttribute {
                curve: "line".into(),
                name: "sp".into(),
                domain: "point".into(),
                value_field: Box::new(FieldExpr::SplineParameter),
            },
        );
        nodes.insert(
            "store_idx".into(),
            GeoNodeKind::StoreCurveAttribute {
                curve: "line".into(),
                name: "idx".into(),
                domain: "point".into(),
                value_field: Box::new(FieldExpr::IndexInCurve { point_index: None }),
            },
        );
        nodes.insert(
            "store_radius".into(),
            GeoNodeKind::StoreCurveAttribute {
                curve: "line".into(),
                name: "radius".into(),
                domain: "point".into(),
                value_field: Box::new(FieldExpr::Const { value: 0.25 }),
            },
        );
        nodes.insert(
            "typed".into(),
            GeoNodeKind::SetCurveSplineType {
                curve: "line".into(),
                spline_type: "bezier".into(),
                selection_field: None,
            },
        );
        nodes.insert(
            "store_st".into(),
            GeoNodeKind::StoreCurveAttribute {
                curve: "typed".into(),
                name: "st".into(),
                domain: "point".into(),
                value_field: Box::new(FieldExpr::SplineType),
            },
        );
        nodes.insert(
            "bez".into(),
            GeoNodeKind::CurvePrimitiveBezierSegment {
                start: [0.0, 0.0, 0.0],
                start_handle: [0.0, 1.0, 0.0],
                end_handle: [1.0, 1.0, 0.0],
                end: [1.0, 0.0, 0.0],
                resolution: 4,
            },
        );
        nodes.insert(
            "handle_types".into(),
            GeoNodeKind::SetCurveHandleType {
                curve: "bez".into(),
                handle_type: "vector".into(),
                mode: "both".into(),
                selection_field: None,
            },
        );
        nodes.insert(
            "handles_moved".into(),
            GeoNodeKind::SetCurveHandles {
                curve: "bez".into(),
                mode: "left".into(),
                position_field: Box::new(VectorFieldExpr::ConstVec { value: [9.0, 9.0, 9.0] }),
                offset_field: None,
                selection_field: None,
            },
        );
        nodes.insert(
            "tube".into(),
            GeoNodeKind::CurveToMesh {
                curve: "store_radius".into(),
                radius: 0.1,
                tip_scale: 1.0,
                radial_segs: 6,
            },
        );
        let graph = GeometryNodeGraph {
            nodes,
            output_node: "store_sp".into(),
        };
        let eval_value = |id: &str| -> GeoValue {
            graph
                .eval_node(id, &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
                .unwrap()
        };
        let curve_attr = |id: &str, name: &str| -> Vec<f64> {
            match eval_value(id) {
                GeoValue::AttributedCurve { attributes, .. } => {
                    match &attributes.get(name).unwrap().storage {
                        AttributeStorage::Float(v) => v.clone(),
                        other => panic!("expected Float {name}, got {other:?}"),
                    }
                }
                other => panic!("expected AttributedCurve for {id}, got {:?}", std::mem::discriminant(&other)),
            }
        };

        // SplineParameter by arc length over the 3-4-5 polyline.
        let sp = curve_attr("store_sp", "sp");
        assert!((sp[0]).abs() < 1e-12 && (sp[1] - 3.0 / 7.0).abs() < 1e-12 && (sp[2] - 1.0).abs() < 1e-12, "sp: {sp:?}");
        assert_eq!(curve_attr("store_idx", "idx"), vec![0.0, 1.0, 2.0]);
        assert_eq!(curve_attr("store_radius", "radius"), vec![0.25, 0.25, 0.25]);
        // Spline type graph value: Bezier code 1 after SetCurveSplineType.
        match eval_value("typed") {
            GeoValue::AttributedCurve { spline_type, .. } => assert_eq!(spline_type, CurveSplineType::Bezier),
            other => panic!("expected AttributedCurve typed, got {:?}", std::mem::discriminant(&other)),
        }
        assert_eq!(curve_attr("store_st", "st"), vec![1.0, 1.0, 1.0]);
        // Bezier primitive carries Bezier type; handle types set for all points.
        match eval_value("handle_types") {
            GeoValue::AttributedCurve { spline_type, attributes, points, .. } => {
                assert_eq!(spline_type, CurveSplineType::Bezier);
                for side in ["handle_type_left", "handle_type_right"] {
                    match &attributes.get(side).unwrap().storage {
                        AttributeStorage::Int(v) => {
                            assert_eq!(v.len(), points.len());
                            assert!(v.iter().all(|&c| c == 2), "{side} all Vector(2): {v:?}");
                        }
                        other => panic!("expected Int {side}, got {other:?}"),
                    }
                }
            }
            other => panic!("expected AttributedCurve handle_types, got {:?}", std::mem::discriminant(&other)),
        }
        // SetCurveHandles left moves every left handle to (9,9,9).
        match eval_value("handles_moved") {
            GeoValue::AttributedCurve { handles_left, handles_right, points, .. } => {
                assert!(handles_left.iter().all(|h| *h == Vec3::new(9.0, 9.0, 9.0)), "left handles moved: {handles_left:?}");
                assert_eq!(handles_right, points, "right handles untouched");
            }
            other => panic!("expected AttributedCurve handles_moved, got {:?}", std::mem::discriminant(&other)),
        }
        // AttributedCurve still sweeps to mesh via coerce (attributes drop at boundary).
        let tube = GeometryNodeGraph {
            nodes: graph.nodes.clone(),
            output_node: "tube".into(),
        }
        .evaluate_mesh(&BTreeMap::new())
        .unwrap();
        assert!(!tube.faces.is_empty());
    }

    #[test]
    fn bezier_curve_to_points_respects_auto_handles() {
        // Kernel parity §7: CurveToPoints must sample through resolved
        // handles, not return the raw control points.
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert(
            "line".into(),
            GeoNodeKind::LineCurve {
                points: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
            },
        );
        nodes.insert(
            "typed".into(),
            GeoNodeKind::SetCurveSplineType {
                curve: "line".into(),
                spline_type: "bezier".into(),
                selection_field: None,
            },
        );
        nodes.insert(
            "auto".into(),
            GeoNodeKind::SetCurveHandleType {
                curve: "typed".into(),
                handle_type: "auto".into(),
                mode: "both".into(),
                selection_field: None,
            },
        );
        nodes.insert(
            "pts".into(),
            GeoNodeKind::CurveToPoints { curve: "auto".into() },
        );
        nodes.insert(
            "verts".into(),
            GeoNodeKind::PointsToVertices { points: "pts".into() },
        );
        let graph = GeometryNodeGraph {
            nodes,
            output_node: "verts".into(),
        };
        let mesh = graph.evaluate_mesh(&BTreeMap::new()).unwrap();
        assert_eq!(mesh.verts.len(), 25, "2 spans x 12 + 1: {:?}", mesh.verts);
        assert_eq!(mesh.verts[0], Vec3::new(0.0, 0.0, 0.0));
        assert_eq!(mesh.verts[12], Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(mesh.verts[24], Vec3::new(1.0, 1.0, 0.0));
        // Span-0 midpoint from Blender's Auto formulas (see curve.rs tests):
        // straight-line midpoint would be (0.5, 0, 0); the handled curve
        // bulges below the axis toward the auto right handle of P1.
        let len_mid = std::f64::consts::SQRT_2 * 2.5614;
        let hr0 = Vec3::new(2.0 / (2.0 * 2.5614), 0.0, 0.0);
        let hl1 = Vec3::new(1.0, 0.0, 0.0) - Vec3::new(1.0 / len_mid, 1.0 / len_mid, 0.0);
        let expect_mid = (Vec3::ZERO + hr0 * 3.0 + hl1 * 3.0 + Vec3::new(1.0, 0.0, 0.0)) * 0.125;
        assert!(
            (mesh.verts[6] - expect_mid).len() < 1e-9,
            "midpoint {:?} != {expect_mid:?}",
            mesh.verts[6]
        );
        assert!(mesh.verts[6].y < -0.05, "handled midpoint must bulge off the polyline");
    }

