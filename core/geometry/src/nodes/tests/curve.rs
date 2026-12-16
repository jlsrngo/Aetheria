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
            GeoNodeKind::FilletCurve { curve: "corner".into(), radius: Box::new(FieldExpr::Const { value: 0.3 }) },
        );
        cnodes.insert(
            "trimmed".into(),
            GeoNodeKind::TrimCurve {
                curve: "corner".into(),
                start_u: Box::new(FieldExpr::Const { value: 0.25 }),
                end_u: Box::new(FieldExpr::Add { a: Box::new(FieldExpr::Const { value: 0.5 }), b: Box::new(FieldExpr::Const { value: 0.25 }) }),
            },
        );
        cnodes.insert(
            "reversed".into(),
            GeoNodeKind::ReverseCurve { curve: "corner".into() },
        );
        cnodes.insert(
            "subdiv".into(),
            GeoNodeKind::SubdivideCurve { curve: "corner".into(), cuts: Box::new(FieldExpr::Add { a: Box::new(FieldExpr::Const { value: 2.0 }), b: Box::new(FieldExpr::Const { value: 2.0 }) }) },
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
    fn curve_primitive_star_has_no_duplicate_closing_point() {
        // Audit F36 residual: the star loop included i=total_steps,
        // duplicating the angle-0 point. Blender cyclic splines have
        // exactly spikes*2*resolution points (no duplicate closure).
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert(
            "star".into(),
            GeoNodeKind::CurvePrimitiveStar {
                inner_radius: 0.5,
                outer_radius: 1.0,
                points: 5,
                resolution: 2,
            },
        );
        let graph = GeometryNodeGraph {
            nodes,
            output_node: "star".into(),
        };
        let v = graph
            .eval_node("star", &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
            .unwrap();
        match v {
            GeoValue::AttributedCurve { points, attributes, .. } => {
                assert_eq!(points.len(), 20, "5 spikes * 2 * res 2, no duplicate closure");
                assert!(crate::nodes::curve::curve_is_cyclic(&attributes));
            }
            other => panic!("expected AttributedCurve with cyclic marker, got {:?}", std::mem::discriminant(&other)),
        }
    }

    #[test]
    fn curve_primitive_quadratic_bezier_is_single_bezier_segment() {
        // Audit F36 residual: quadratic bezier was sampled into
        // polyline points still labeled Bezier (handles = samples).
        // It now mirrors the cubic segment node: 2 bezier points,
        // converted cubic handles, resolution attribute.
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert(
            "quad".into(),
            GeoNodeKind::CurvePrimitiveQuadraticBezier {
                start: [0.0, 0.0, 0.0],
                handle: [1.0, 2.0, 0.0],
                end: [2.0, 0.0, 0.0],
                resolution: 9,
            },
        );
        let graph = GeometryNodeGraph {
            nodes,
            output_node: "quad".into(),
        };
        let v = graph
            .eval_node("quad", &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
            .unwrap();
        match v {
            GeoValue::AttributedCurve {
                points,
                handles_left,
                handles_right,
                spline_type,
                attributes,
            } => {
                assert_eq!(spline_type, CurveSplineType::Bezier);
                assert_eq!(points.len(), 2, "single bezier segment endpoints");
                let close = |a: Vec3, b: Vec3| (a - b).len() < 1e-12;
                assert!(close(points[0], Vec3::ZERO) && close(points[1], Vec3::new(2.0, 0.0, 0.0)));
                // c1 = s + 2/3 (h-s) = (2/3, 4/3, 0); c2 = e + 2/3 (h-e) = (4/3, 4/3, 0)
                assert!(close(handles_right[0], Vec3::new(2.0 / 3.0, 4.0 / 3.0, 0.0)), "c1: {:?}", handles_right[0]);
                assert!(close(handles_left[1], Vec3::new(4.0 / 3.0, 4.0 / 3.0, 0.0)), "c2: {:?}", handles_left[1]);
                assert!(close(handles_left[0], points[0]) && close(handles_right[1], points[1]));
                match &attributes.get("resolution").unwrap().storage {
                    AttributeStorage::Int(v) => assert_eq!(v, &vec![9]),
                    other => panic!("expected Int resolution, got {other:?}"),
                }
            }
            other => panic!("expected AttributedCurve, got {:?}", std::mem::discriminant(&other)),
        }
    }

    #[test]
    fn fill_curve_triangulates_concave_polygon_without_centroid() {
        // Audit F37 residual: FillCurve fanned from the vertex
        // centroid, spilling outside concave curves and adding a
        // center vertex. It now ear-clip triangulates the n-gon.
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert(
            "line".into(),
            GeoNodeKind::LineCurve {
                points: vec![
                    [0.0, 0.0, 0.0],
                    [2.0, 0.0, 0.0],
                    [2.0, 1.0, 0.0],
                    [1.0, 1.0, 0.0],
                    [1.0, 2.0, 0.0],
                    [0.0, 2.0, 0.0],
                ],
            },
        );
        nodes.insert(
            "fill".into(),
            GeoNodeKind::FillCurve {
                curve: "line".into(),
            },
        );
        let mesh = GeometryNodeGraph {
            nodes,
            output_node: "fill".into(),
        }
        .evaluate_mesh(&BTreeMap::new())
        .unwrap();
        assert_eq!(mesh.verts.len(), 6, "no centroid vertex");
        assert_eq!(mesh.faces.len(), 4, "ear-clipped n-2 triangles");
        let area: f64 = mesh
            .faces
            .iter()
            .map(|f| {
                let (a, b, c) = (mesh.verts[f.verts[0]], mesh.verts[f.verts[1]], mesh.verts[f.verts[2]]);
                (b - a).cross(c - a).len() * 0.5
            })
            .sum();
        assert!((area - 3.0).abs() < 1e-9, "L polygon area 3: {area}");
    }

    #[test]
    fn f37_fill_curve_cdt_handles_holes_and_self_intersections() {
        // Annulus: outer 4x4 square [0..4]^2, inner 2x2 hole [1..3]^2 -> area = 16 - 4 = 12.
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert(
            "outer".into(),
            GeoNodeKind::LineCurve {
                points: vec![[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 4.0, 0.0], [0.0, 4.0, 0.0]],
            },
        );
        nodes.insert(
            "inner".into(),
            GeoNodeKind::LineCurve {
                points: vec![[1.0, 1.0, 0.0], [3.0, 1.0, 0.0], [3.0, 3.0, 0.0], [1.0, 3.0, 0.0]],
            },
        );
        nodes.insert(
            "joined".into(),
            GeoNodeKind::JoinGeometry { inputs: vec!["outer".into(), "inner".into()] },
        );
        nodes.insert(
            "fill".into(),
            GeoNodeKind::FillCurve { curve: "joined".into() },
        );
        let annulus = GeometryNodeGraph {
            nodes,
            output_node: "fill".into(),
        }
        .evaluate_mesh(&BTreeMap::new())
        .unwrap();
        let area: f64 = annulus
            .faces
            .iter()
            .map(|f| {
                let (a, b, c) = (annulus.verts[f.verts[0]], annulus.verts[f.verts[1]], annulus.verts[f.verts[2]]);
                (b - a).cross(c - a).len() * 0.5
            })
            .sum();
        assert!((area - 12.0).abs() < 1e-6, "annulus area expected 12.0, got {area}");

        // Self-intersecting figure-8 bowtie: (0,0)-(2,2)-(2,0)-(0,2) -> 2 unit triangles (total area = 2.0).
        let mut bn: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        bn.insert(
            "bowtie".into(),
            GeoNodeKind::LineCurve {
                points: vec![[0.0, 0.0, 0.0], [2.0, 2.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0]],
            },
        );
        bn.insert("fill".into(), GeoNodeKind::FillCurve { curve: "bowtie".into() });
        let bm = GeometryNodeGraph { nodes: bn, output_node: "fill".into() }.evaluate_mesh(&BTreeMap::new()).unwrap();
        let barea: f64 = bm
            .faces
            .iter()
            .map(|f| {
                let (a, b, c) = (bm.verts[f.verts[0]], bm.verts[f.verts[1]], bm.verts[f.verts[2]]);
                (b - a).cross(c - a).len() * 0.5
            })
            .sum();
        assert!((barea - 2.0).abs() < 1e-6, "bowtie area expected 2.0, got {barea}");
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
                profile_curve: None,
                taper_curve: None,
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
                assert_eq!(
                    handles_right,
                    vec![Vec3::new(0.0, 1.0, 0.0), points[1]],
                    "right handles keep explicit start_handle untouched"
                );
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

    #[test]
    fn nurbs_spline_evaluates_smooth_bspline_not_raw_polyline() {
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert(
            "line".into(),
            GeoNodeKind::LineCurve {
                points: vec![
                    [0.0, 0.0, 0.0],
                    [1.0, 2.0, 0.0],
                    [2.0, 2.0, 0.0],
                    [3.0, 0.0, 0.0],
                ],
            },
        );
        nodes.insert(
            "nurbs".into(),
            GeoNodeKind::SetCurveSplineType {
                curve: "line".into(),
                spline_type: "nurbs".into(),
                selection_field: None,
            },
        );
        nodes.insert("pts".into(), GeoNodeKind::CurveToPoints { curve: "nurbs".into() });
        nodes.insert("verts".into(), GeoNodeKind::PointsToVertices { points: "pts".into() });
        let mesh = GeometryNodeGraph {
            nodes,
            output_node: "verts".into(),
        }
        .evaluate_mesh(&BTreeMap::new())
        .unwrap();
        // Degree 3 on 4 control points has 1 clamped span * 12 + 1 = 13 samples, smooth cubic arc.
        assert_eq!(mesh.verts.len(), 13);
        assert!((mesh.verts[0] - Vec3::ZERO).len() < 1e-9);
        assert!((*mesh.verts.last().unwrap() - Vec3::new(3.0, 0.0, 0.0)).len() < 1e-9);
        // At t=0.5 (mid index 6), cubic Bernstein gives (1.5, 1.5, 0.0), smoothly inside control hull (< 2.0).
        assert!((mesh.verts[6].x - 1.5).abs() < 1e-6);
        assert!((mesh.verts[6].y - 1.5).abs() < 1e-6);
    }

    #[test]
    fn cyclic_bezier_closes_last_to_first_span() {
        use crate::core::attributes::{AttributeDomain, AttributeStorage, GeometryAttributes, NamedAttribute};
        let pts = vec![
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(-1.0, 0.0, 0.0),
            Vec3::new(0.0, -1.0, 0.0),
        ];
        let mut attrs = GeometryAttributes::new();
        attrs.attributes.insert(
            "cyclic".to_string(),
            NamedAttribute::new("cyclic", AttributeDomain::Curve, AttributeStorage::Bool(vec![true])),
        );
        attrs.attributes.insert(
            "handle_type_left".to_string(),
            NamedAttribute::new("handle_type_left", AttributeDomain::Point, AttributeStorage::Int(vec![1; 4])),
        );
        attrs.attributes.insert(
            "handle_type_right".to_string(),
            NamedAttribute::new("handle_type_right", AttributeDomain::Point, AttributeStorage::Int(vec![1; 4])),
        );
        let sampled = super::super::curve::sample_attributed_curve(
            &pts,
            &pts,
            &pts,
            CurveSplineType::Bezier,
            &attrs,
        );
        // 4 spans * 12 + 1 = 49 samples, and last point wraps exactly to pts[0].
        assert_eq!(sampled.len(), 49);
        assert!((*sampled.last().unwrap() - pts[0]).len() < 1e-12);
    }

    #[test]
    fn endpoint_selection_and_taper_profile_curve_to_mesh() {
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert(
            "backbone".into(),
            GeoNodeKind::LineCurve {
                points: vec![[0.0, 0.0, 0.0], [0.0, 0.0, 2.0], [0.0, 0.0, 4.0]],
            },
        );
        nodes.insert(
            "ep".into(),
            GeoNodeKind::EndpointSelection {
                curve: "backbone".into(),
                start_size: Box::new(FieldExpr::Const { value: 1.0 }),
                end_size: Box::new(FieldExpr::Add { a: Box::new(FieldExpr::Const { value: 0.0 }), b: Box::new(FieldExpr::Const { value: 1.0 }) }),
            },
        );
        nodes.insert(
            "profile".into(),
            GeoNodeKind::CurvePrimitiveCircle {
                radius: 0.5,
                resolution: 6,
            },
        );
        nodes.insert(
            "taper".into(),
            GeoNodeKind::LineCurve {
                points: vec![[0.0, 2.0, 0.0], [1.0, 0.2, 0.0]],
            },
        );
        nodes.insert(
            "swept".into(),
            GeoNodeKind::CurveToMesh {
                curve: "backbone".into(),
                radius: 0.1,
                tip_scale: 1.0,
                radial_segs: 6,
                profile_curve: Some("profile".into()),
                taper_curve: Some("taper".into()),
            },
        );
        let graph = GeometryNodeGraph {
            nodes,
            output_node: "swept".into(),
        };
        let ep_val = graph
            .eval_node("ep", &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
            .unwrap();
        match ep_val {
            GeoValue::AttributedCurve { attributes, .. } => {
                match &attributes.get("endpoint_selection").unwrap().storage {
                    AttributeStorage::Bool(v) => assert_eq!(v, &vec![true, false, true]),
                    other => panic!("expected Bool endpoint_selection, got {other:?}"),
                }
            }
            _ => panic!("expected AttributedCurve"),
        }
        let mesh = graph.evaluate_mesh(&BTreeMap::new()).unwrap();
        assert!(!mesh.faces.is_empty());
        // Base ring (z ~ 0) scaled by 2.0 * 0.5 = ~1.0 radius; tip ring (z ~ 4) scaled by 0.2 * 0.5 = ~0.1.
        let r_base = mesh
            .verts
            .iter()
            .filter(|v| v.z < 0.2)
            .map(|v| (v.x * v.x + v.y * v.y).sqrt())
            .fold(0.0f64, f64::max);
        let r_tip = mesh
            .verts
            .iter()
            .filter(|v| v.z > 3.8)
            .map(|v| (v.x * v.x + v.y * v.y).sqrt())
            .fold(0.0f64, f64::max);
        assert!(r_base > 0.8 && r_tip < 0.25, "taper radii: base={r_base} tip={r_tip}");
    }

    #[test]
    fn hair_groom_curves_node_generates_and_styles_hair_mesh() {
        let build = |comb_dir: Option<[f64; 3]>, curl_radius: f64| {
            let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
            nodes.insert(
                "scalp".into(),
                GeoNodeKind::UvSphere {
                    radius: 0.12,
                    u_segs: 10,
                    v_segs: 6,
                },
            );
            nodes.insert(
                "hair".into(),
                GeoNodeKind::HairGroomCurves {
                    scalp: "scalp".into(),
                    guide_count: 6,
                    points_per_strand: 5,
                    length: 0.2,
                    root_radius: 0.005,
                    tip_radius: 0.001,
                    children_per_guide: 2,
                    curl_radius,
                    curl_turns_per_unit: 2.0,
                    comb_dir,
                    comb_strength: 0.12,
                    smooth_iterations: 1,
                    smooth_strength: 0.25,
                    straighten_strength: 0.0,
                    length_scale: 1.0,
                    radial_segments: 4,
                    seed: 7,
                },
            );
            GeometryNodeGraph {
                nodes,
                output_node: "hair".into(),
            }
            .evaluate_mesh(&BTreeMap::new())
            .unwrap()
        };
        let styled_combed = build(Some([1.0, 0.0, -0.3]), 0.0);
        let styled_curly = build(None, 0.03);
        assert!(!styled_combed.faces.is_empty() && !styled_curly.faces.is_empty());
        assert_eq!(styled_combed.verts.len(), styled_curly.verts.len());
        let com_x_combed: f64 =
            styled_combed.verts.iter().map(|v| v.x).sum::<f64>() / styled_combed.verts.len() as f64;
        let com_x_curly: f64 =
            styled_curly.verts.iter().map(|v| v.x).sum::<f64>() / styled_curly.verts.len() as f64;
        assert!(
            com_x_combed > com_x_curly + 0.02,
            "comb_dir +X should shift hair centroid: combed={com_x_combed} curly={com_x_curly}"
        );
    }

    #[test]
    fn nurbs_order_weight_and_catmull_rom_sampling() {
        use crate::core::attributes::{AttributeDomain, AttributeStorage, GeometryAttributes, NamedAttribute};
        let pts = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 2.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(3.0, 0.0, 0.0),
        ];

        // Order 2 -> linear piecewise (midpoint between pts[1] and pts[2] lies on segment)
        let mut attrs_ord2 = GeometryAttributes::new();
        attrs_ord2.attributes.insert(
            "nurbs_order".to_string(),
            NamedAttribute::new("nurbs_order", AttributeDomain::Curve, AttributeStorage::Int(vec![2])),
        );
        attrs_ord2.attributes.insert(
            "resolution".to_string(),
            NamedAttribute::new("resolution", AttributeDomain::Curve, AttributeStorage::Int(vec![4])),
        );
        let lin = super::super::curve::sample_attributed_curve(&pts, &pts, &pts, CurveSplineType::Nurbs, &attrs_ord2);
        // 3 spans * 4 + 1 = 13 samples, sample[4] is exact control point pts[1].
        assert_eq!(lin.len(), 13);
        assert!((lin[4] - pts[1]).len() < 1e-12);

        // Order 4 with high weight on pts[1] pulls curve peak higher than unit weights.
        let mut attrs_unit = GeometryAttributes::new();
        attrs_unit.attributes.insert(
            "resolution".to_string(),
            NamedAttribute::new("resolution", AttributeDomain::Curve, AttributeStorage::Int(vec![8])),
        );
        let unit = super::super::curve::sample_attributed_curve(&pts, &pts, &pts, CurveSplineType::Nurbs, &attrs_unit);
        let max_y_unit = unit.iter().map(|p| p.y).fold(0.0f64, f64::max);

        let mut attrs_weighted = attrs_unit.clone();
        attrs_weighted.attributes.insert(
            "nurbs_weight".to_string(),
            NamedAttribute::new(
                "nurbs_weight",
                AttributeDomain::Point,
                AttributeStorage::Float(vec![1.0, 10.0, 1.0, 1.0]),
            ),
        );
        let weighted = super::super::curve::sample_attributed_curve(&pts, &pts, &pts, CurveSplineType::Nurbs, &attrs_weighted);
        let max_y_weighted = weighted.iter().map(|p| p.y).fold(0.0f64, f64::max);
        assert!(max_y_weighted > max_y_unit + 0.3, "weighted={max_y_weighted} unit={max_y_unit}");

        // Catmull-Rom passes through every control point.
        let cr = super::super::curve::sample_attributed_curve(&pts, &pts, &pts, CurveSplineType::CatmullRom, &attrs_ord2);
        assert_eq!(cr.len(), 13);
        for (k, &ctrl) in pts.iter().enumerate() {
            assert!((cr[k * 4] - ctrl).len() < 1e-12, "CatmullRom sample {} != ctrl", k * 4);
        }

        // NurbsKnotsMode::Normal produces non-clamped start/end (does not touch pts[0] at t_min).
        let mut attrs_normal = attrs_unit.clone();
        attrs_normal.attributes.insert(
            "nurbs_knots_mode".to_string(),
            NamedAttribute::new(
                "nurbs_knots_mode",
                AttributeDomain::Curve,
                AttributeStorage::String(vec!["normal".into()]),
            ),
        );
        let normal_pts = super::super::curve::sample_attributed_curve(
            &pts,
            &pts,
            &pts,
            CurveSplineType::Nurbs,
            &attrs_normal,
        );
        assert!(
            (*normal_pts.first().unwrap() - pts[0]).len() > 0.05,
            "Normal knots should not clamp to endpoint pts[0]"
        );

        // NurbsKnotsMode::EndpointBezier repeats inner knots (order - 1) and clamps endpoints.
        let k_bez = super::super::curve::calculate_nurbs_knots(
            7,
            super::super::curve::NurbsKnotsMode::EndpointBezier,
            4,
            false,
        );
        assert_eq!(k_bez, vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 2.0]);

        // Custom + cyclic with Blender-sized (n + order = 8) custom knots synthesizes the cyclic tail.
        let mut attrs_custom_cyc = GeometryAttributes::new();
        attrs_custom_cyc.attributes.insert(
            "cyclic".to_string(),
            NamedAttribute::new("cyclic", AttributeDomain::Curve, AttributeStorage::Bool(vec![true])),
        );
        attrs_custom_cyc.attributes.insert(
            "resolution".to_string(),
            NamedAttribute::new("resolution", AttributeDomain::Curve, AttributeStorage::Int(vec![4])),
        );
        attrs_custom_cyc.attributes.insert(
            "nurbs_knots_mode".to_string(),
            NamedAttribute::new(
                "nurbs_knots_mode",
                AttributeDomain::Curve,
                AttributeStorage::String(vec!["custom".into()]),
            ),
        );
        attrs_custom_cyc.attributes.insert(
            "nurbs_knots".to_string(),
            NamedAttribute::new(
                "nurbs_knots",
                AttributeDomain::Curve,
                AttributeStorage::Float(vec![0.0, 1.0, 2.0, 3.0, 4.5, 6.0, 7.0, 8.0]),
            ),
        );
        let cyc_custom = super::super::curve::sample_attributed_curve(
            &pts,
            &pts,
            &pts,
            CurveSplineType::Nurbs,
            &attrs_custom_cyc,
        );
        assert_eq!(cyc_custom.len(), 17);
        assert!((*cyc_custom.last().unwrap() - *cyc_custom.first().unwrap()).len() < 1e-12);
    }


