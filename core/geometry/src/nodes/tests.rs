    use super::*;
    use crate::core::attributes::{AttributeStorage, GeometryAttributes};
    use crate::core::math::Vec3;
    use crate::invariants::MeshInvariants;
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn geometry_nodes_dag_scatter_instance_curve_and_cycle_guard_work() {
        let mut nodes = BTreeMap::new();
        nodes.insert(
            "ground".into(),
            GeoNodeKind::Grid {
                size_x: 2.0,
                size_y: 2.0,
                verts_x: 4,
                verts_y: 4,
                thickness: 0.05,
            },
        );
        nodes.insert(
            "pts".into(),
            GeoNodeKind::DistributePointsOnFaces {
                mesh: "ground".into(),
                count: 6,
                seed: 42,
                density_field: Some(FieldExpr::Const { value: 1.0 }),
            },
        );
        nodes.insert(
            "pillar_curve".into(),
            GeoNodeKind::LineCurve {
                points: vec![[0.0, 0.0, 0.0], [0.0, 0.0, 0.12], [0.02, 0.0, 0.25]],
            },
        );
        nodes.insert(
            "pillar".into(),
            GeoNodeKind::CurveToMesh {
                curve: "pillar_curve".into(),
                radius: 0.04,
                tip_scale: 0.5,
                radial_segs: 6,
            },
        );
        nodes.insert(
            "inst".into(),
            GeoNodeKind::InstanceOnPoints {
                points: "pts".into(),
                instance: "pillar".into(),
                base_scale: 1.0,
                scale_field: Some(FieldExpr::Add {
                    a: Box::new(FieldExpr::Const { value: 0.7 }),
                    b: Box::new(FieldExpr::Mul {
                        a: Box::new(FieldExpr::HashNoise {
                            scale: 3.0,
                            seed_offset: 7,
                        }),
                        b: Box::new(FieldExpr::Const { value: 0.6 }),
                    }),
                }),
                align_to_normal: true,
                seed: 9,
            },
        );
        nodes.insert(
            "realized".into(),
            GeoNodeKind::RealizeInstances {
                instances: "inst".into(),
            },
        );
        nodes.insert(
            "joined".into(),
            GeoNodeKind::JoinGeometry {
                inputs: vec!["ground".into(), "realized".into()],
            },
        );

        let graph = GeometryNodeGraph {
            nodes: nodes.clone(),
            output_node: "joined".into(),
        };
        let out = graph.evaluate_mesh(&BTreeMap::new()).expect("node graph eval");
        assert!(out.faces.len() > 80);
        let inv = MeshInvariants::compute(&out);
        assert!(inv.volume > 0.05);

        // Cycle guard
        let mut cyc = nodes;
        cyc.insert(
            "joined".into(),
            GeoNodeKind::Transform {
                input: "joined".into(),
                translate: [0.0, 0.0, 0.0],
                rotate_deg: [0.0, 0.0, 0.0],
                scale: [1.0, 1.0, 1.0],
            },
        );
        let bad = GeometryNodeGraph {
            nodes: cyc,
            output_node: "joined".into(),
        };
        assert!(bad
            .evaluate_mesh(&BTreeMap::new())
            .unwrap_err()
            .contains("[CHECK]"));
    }

    #[test]
    fn extended_fields_set_position_delete_and_store_attribute_work() {
        // Field math: sub/div/pow/min/max/abs/sqrt/mod/normal/random-by-id.
        let ctx = FieldContext {
            index: 3,
            count: 10,
            pos: Vec3::new(1.0, 2.0, 2.0),
            normal: Vec3::new(0.0, 0.0, 1.0),
            seed: 7,
        ..Default::default() };
        assert_eq!(FieldExpr::NormalZ.eval(&ctx), 1.0);
        assert_eq!(FieldExpr::Index.eval(&ctx), 3.0);
        assert!((FieldExpr::DistanceFromOrigin.eval(&ctx) - 3.0).abs() < 1e-12);
        let sub = FieldExpr::Sub {
            a: Box::new(FieldExpr::PosX),
            b: Box::new(FieldExpr::Const { value: 0.5 }),
        };
        assert_eq!(sub.eval(&ctx), 0.5);
        let div0 = FieldExpr::Div {
            a: Box::new(FieldExpr::Const { value: 1.0 }),
            b: Box::new(FieldExpr::Const { value: 0.0 }),
        };
        assert_eq!(div0.eval(&ctx), 0.0);
        let pow = FieldExpr::Pow {
            a: Box::new(FieldExpr::Const { value: 2.0 }),
            b: Box::new(FieldExpr::Const { value: 3.0 }),
        };
        assert_eq!(pow.eval(&ctx), 8.0);
        let rnd = FieldExpr::RandomById { seed_offset: 0 };
        let r1 = rnd.eval(&ctx);
        let r2 = rnd.eval(&ctx);
        assert_eq!(r1, r2);
        assert!((0.0..=1.0).contains(&r1));

        // Graph: Cube -> StoreNamedAttribute(px) -> SetPosition(+0.1 along normal) -> DeleteGeometry(none selected).
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert(
            "cube".into(),
            GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 },
        );
        nodes.insert(
            "store".into(),
            GeoNodeKind::StoreNamedAttribute {
                input: "cube".into(),
                name: "px".into(),
                domain: "point".into(),
                value_field: Box::new(FieldExpr::PosX),
            },
        );
        nodes.insert(
            "grow".into(),
            GeoNodeKind::SetPosition {
                input: "store".into(),
                offset_field: Box::new(FieldExpr::Const { value: 0.1 }),
                selection_field: None,
            },
        );
        nodes.insert(
            "keep".into(),
            GeoNodeKind::DeleteGeometry {
                input: "grow".into(),
                selection_field: Box::new(FieldExpr::Const { value: 0.0 }),
                invert: false,
            },
        );
        let graph = GeometryNodeGraph {
            nodes: nodes.clone(),
            output_node: "keep".into(),
        };
        let out = graph.evaluate_mesh(&BTreeMap::new()).unwrap();
        assert!(!out.faces.is_empty());
        // Box half-extent 1.0 grows by 0.1 along normals at corners -> max coord ~1.1 (diagonal corner < sqrt(3)*0.1 more).
        let max_coord = out
            .verts
            .iter()
            .map(|v| v.x.max(v.y).max(v.z))
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(max_coord > 1.05 && max_coord < 1.25, "max_coord={max_coord}");

        // Deleting everything (selection 1) yields an empty mesh, not an error.
        let mut nodes2 = nodes.clone();
        nodes2.insert(
            "gone".into(),
            GeoNodeKind::DeleteGeometry {
                input: "cube".into(),
                selection_field: Box::new(FieldExpr::Const { value: 1.0 }),
                invert: false,
            },
        );
        let gone = GeometryNodeGraph {
            nodes: nodes2,
            output_node: "gone".into(),
        };
        let empty = gone.evaluate_mesh(&BTreeMap::new()).unwrap();
        assert!(empty.faces.is_empty());

        // Curve chain: LineCurve -> ResampleCurve(5) -> CurveToPoints, then Switch picks counts.
        let mut cnodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        cnodes.insert(
            "line".into(),
            GeoNodeKind::LineCurve {
                points: vec![[0.0, 0.0, 0.0], [2.0, 0.0, 0.0]],
            },
        );
        cnodes.insert(
            "resampled".into(),
            GeoNodeKind::ResampleCurve {
                curve: "line".into(),
                count: 5,
            },
        );
        cnodes.insert(
            "pts".into(),
            GeoNodeKind::CurveToPoints { curve: "resampled".into() },
        );
        cnodes.insert(
            "pick".into(),
            GeoNodeKind::Switch {
                switch: true,
                false_input: "line".into(),
                true_input: "pts".into(),
            },
        );
        let cgraph = GeometryNodeGraph {
            nodes: cnodes,
            output_node: "pick".into(),
        };
        // Points output cannot coerce to Mesh: switching to points must error at the sink.
        assert!(cgraph.evaluate_mesh(&BTreeMap::new()).is_err());
        let mut cnodes2 = cgraph.nodes.clone();
        cnodes2.insert(
            "to_mesh".into(),
            GeoNodeKind::CurveToMesh {
                curve: "resampled".into(),
                radius: 0.1,
                tip_scale: 1.0,
                radial_segs: 6,
            },
        );
        let cgraph2 = GeometryNodeGraph {
            nodes: cnodes2,
            output_node: "to_mesh".into(),
        };
        let tube = cgraph2.evaluate_mesh(&BTreeMap::new()).unwrap();
        assert!(!tube.faces.is_empty());
    }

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
    fn set_ops_extrude_delete_points_and_primitives_work() {
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert("cube".into(), GeoNodeKind::Cube { sx: 1.0, sy: 1.0, sz: 1.0 });
        nodes.insert(
            "mat".into(),
            GeoNodeKind::SetMaterial { input: "cube".into(), material_index: 3 },
        );
        nodes.insert(
            "shade".into(),
            GeoNodeKind::SetShadeSmooth { input: "mat".into(), smooth: true },
        );
        nodes.insert(
            "idattr".into(),
            GeoNodeKind::SetId {
                input: "shade".into(),
                id_field: Box::new(FieldExpr::IslandIndex),
            },
        );
        nodes.insert(
            "extruded".into(),
            GeoNodeKind::ExtrudeMesh { input: "idattr".into(), offset: [0.0, 0.0, 0.5] },
        );
        let graph = GeometryNodeGraph {
            nodes: nodes.clone(),
            output_node: "extruded".into(),
        };
        let out = graph.evaluate_mesh(&BTreeMap::new()).unwrap();
        assert!(out.faces.iter().all(|f| f.mat_id == 3));
        assert_eq!(out.smooth_angle_deg, Some(180.0));
        let z_span = out.verts.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max)
            - out.verts.iter().map(|v| v.z).fold(f64::INFINITY, f64::min);
        assert!(z_span > 1.4, "extrude +Z by 0.5 grows span: {z_span}");

        // Cylinder primitive: verts on radius 2, z in [0, 3].
        let mut cyl_nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        cyl_nodes.insert(
            "cyl".into(),
            GeoNodeKind::MeshPrimitiveCylinder { radius: 2.0, depth: 3.0, vertices: 8 },
        );
        let cyl_graph = GeometryNodeGraph {
            nodes: cyl_nodes,
            output_node: "cyl".into(),
        };
        let cyl = cyl_graph.evaluate_mesh(&BTreeMap::new()).unwrap();
        for v in &cyl.verts {
            let r = (v.x * v.x + v.y * v.y).sqrt();
            assert!(r < 2.01 && v.z >= -1e-9 && v.z <= 3.0 + 1e-9, "v={v:?}");
        }

        // DeletePoints removes half the verts (selection by X>0 keeps x<=0 side... use Const via PosX field inverted).
        let mut del_nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        del_nodes.insert("cube".into(), GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 });
        del_nodes.insert(
            "del".into(),
            GeoNodeKind::DeletePoints {
                input: "cube".into(),
                selection_field: Box::new(FieldExpr::PosX),
                invert: false,
            },
        );
        let del_graph = GeometryNodeGraph {
            nodes: del_nodes,
            output_node: "del".into(),
        };
        let kept = del_graph.evaluate_mesh(&BTreeMap::new()).unwrap();
        assert!(kept.verts.iter().all(|v| v.x <= 0.0 + 1e-9), "only x<=0 verts survive PosX>0.5 selection delete");

        // PointsToVertices via MeshToPoints chain.
        let mut chain: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        chain.insert("cube".into(), GeoNodeKind::Cube { sx: 1.0, sy: 1.0, sz: 1.0 });
        chain.insert("pts".into(), GeoNodeKind::MeshToPoints { mesh: "cube".into() });
        chain.insert("verts".into(), GeoNodeKind::PointsToVertices { points: "pts".into() });
        let chain_graph = GeometryNodeGraph {
            nodes: chain,
            output_node: "verts".into(),
        };
        let verts_only = chain_graph.evaluate_mesh(&BTreeMap::new()).unwrap();
        assert!(!verts_only.verts.is_empty() && verts_only.faces.is_empty());
    }

    #[test]
    fn ico_circle_line_distribute_and_conversions_work() {
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert(
            "ico".into(),
            GeoNodeKind::MeshPrimitiveIcoSphere { radius: 2.0, subdivisions: 1 },
        );
        nodes.insert(
            "disc".into(),
            GeoNodeKind::MeshPrimitiveCircle { radius: 1.5, vertices: 8 },
        );
        nodes.insert(
            "line".into(),
            GeoNodeKind::MeshPrimitiveLine { start: [0.0, 0.0, 0.0], end: [1.0, 2.0, 3.0] },
        );
        nodes.insert("cube".into(), GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 });
        nodes.insert(
            "grid_pts".into(),
            GeoNodeKind::DistributePointsInGrid {
                mesh: "cube".into(),
                grid_resolution: [4, 4, 4],
            },
        );
        nodes.insert(
            "vol_pts".into(),
            GeoNodeKind::DistributePointsInVolume {
                mesh: "cube".into(),
                count: 8,
                seed: 5,
            },
        );
        nodes.insert(
            "curve_pts".into(),
            GeoNodeKind::PointsToCurves { points: "vol_pts".into() },
        );
        nodes.insert(
            "inst".into(),
            GeoNodeKind::GeometryToInstance { geometry: "cube".into() },
        );
        nodes.insert(
            "realized".into(),
            GeoNodeKind::RealizeInstances { instances: "inst".into() },
        );

        let eval = |id: &str| {
            GeometryNodeGraph {
                nodes: nodes.clone(),
                output_node: id.into(),
            }
            .evaluate_mesh(&BTreeMap::new())
            .unwrap()
        };

        let ico = eval("ico");
        assert!(ico.verts.len() >= 42, "icosphere subdiv1 verts {}", ico.verts.len());
        for v in &ico.verts {
            assert!((v.len() - 2.0).abs() < 1e-6, "ico vertex on sphere: {v:?}");
        }

        let disc = eval("disc");
        assert_eq!(disc.verts.len(), 9);
        assert_eq!(disc.faces.len(), 8);

        let line = eval("line");
        assert_eq!(line.verts.len(), 2);
        assert!(line.faces.is_empty());

        // Grid distribution inside the 2x2x2 cube keeps interior points only.
        let grid_graph = GeometryNodeGraph {
            nodes: nodes.clone(),
            output_node: "grid_pts".into(),
        };
        // Points output cannot coerce to mesh; use PointsToCurves wrapper to observe.
        let mut wrap_nodes = nodes.clone();
        wrap_nodes.insert(
            "grid_curve".into(),
            GeoNodeKind::PointsToCurves { points: "grid_pts".into() },
        );
        wrap_nodes.insert(
            "grid_fill".into(),
            GeoNodeKind::FillCurve { curve: "grid_curve".into() },
        );
        let grid_mesh = GeometryNodeGraph {
            nodes: wrap_nodes,
            output_node: "grid_fill".into(),
        }
        .evaluate_mesh(&BTreeMap::new())
        .unwrap();
        assert!(grid_mesh.verts.len() > 10, "grid points inside cube: {}", grid_mesh.verts.len());
        for v in &grid_mesh.verts {
            assert!(v.x.abs() <= 1.0 + 1e-9 && v.y.abs() <= 1.0 + 1e-9 && v.z.abs() <= 1.0 + 1e-9);
        }
        let _ = grid_graph;

        let realized = eval("realized");
        assert!(!realized.verts.is_empty() && !realized.faces.is_empty());

        // MeshToCurve on an open disc (fan mesh has a boundary ring).
        let mut sheet_nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        sheet_nodes.insert(
            "disc".into(),
            GeoNodeKind::MeshPrimitiveCircle { radius: 1.0, vertices: 8 },
        );
        sheet_nodes.insert(
            "bcurve".into(),
            GeoNodeKind::MeshToCurve { mesh: "disc".into() },
        );
        sheet_nodes.insert(
            "bfill".into(),
            GeoNodeKind::FillCurve { curve: "bcurve".into() },
        );
        let sheet_mesh = GeometryNodeGraph {
            nodes: sheet_nodes,
            output_node: "bfill".into(),
        }
        .evaluate_mesh(&BTreeMap::new())
        .unwrap();
        assert!(!sheet_mesh.faces.is_empty());
    }

    #[test]
    fn attribute_nodes_rename_remove_blur_evaluate_transfer_and_quad_bezier() {
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert("cube".into(), GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 });
        nodes.insert(
            "store".into(),
            GeoNodeKind::StoreNamedAttribute {
                input: "cube".into(),
                name: "px".into(),
                domain: "point".into(),
                value_field: Box::new(FieldExpr::PosX),
            },
        );
        nodes.insert(
            "blurred".into(),
            GeoNodeKind::BlurAttribute { input: "store".into(), name: "px".into(), iterations: 2 },
        );
        nodes.insert(
            "renamed".into(),
            GeoNodeKind::RenameAttribute {
                input: "blurred".into(),
                old_name: "px".into(),
                new_name: "wx".into(),
            },
        );
        nodes.insert(
            "onface".into(),
            GeoNodeKind::EvaluateOnDomain {
                input: "renamed".into(),
                attribute: "wx".into(),
                domain: "face".into(),
            },
        );
        nodes.insert(
            "quad".into(),
            GeoNodeKind::CurvePrimitiveQuadraticBezier {
                start: [0.0, 0.0, 0.0],
                handle: [0.5, 1.0, 0.0],
                end: [1.0, 0.0, 0.0],
                resolution: 8,
            },
        );
        nodes.insert(
            "quad_fill".into(),
            GeoNodeKind::FillCurve { curve: "quad".into() },
        );
        let graph = GeometryNodeGraph {
            nodes: nodes.clone(),
            output_node: "onface".into(),
        };
        let mesh = graph.evaluate_mesh(&BTreeMap::new()).unwrap();
        assert!(!mesh.faces.is_empty());

        let quad_graph = GeometryNodeGraph {
            nodes: nodes.clone(),
            output_node: "quad_fill".into(),
        };
        let quad_mesh = quad_graph.evaluate_mesh(&BTreeMap::new()).unwrap();
        assert!(!quad_mesh.faces.is_empty());

        // TransferAttributeNode: copy wx from the "onface" branch into a fresh cube.
        let mut tnodes = nodes.clone();
        tnodes.insert(
            "tx".into(),
            GeoNodeKind::TransferAttributeNode {
                input: "cube".into(),
                source: "onface".into(),
                attribute: "wx".into(),
            },
        );
        let tgraph = GeometryNodeGraph {
            nodes: tnodes,
            output_node: "tx".into(),
        };
        assert!(tgraph.evaluate_mesh(&BTreeMap::new()).is_ok());

        let mut rnodes = nodes.clone();
        rnodes.insert(
            "rm".into(),
            GeoNodeKind::RemoveAttribute { input: "renamed".into(), name: "wx".into() },
        );
        let rgraph = GeometryNodeGraph {
            nodes: rnodes,
            output_node: "rm".into(),
        };
        assert!(rgraph.evaluate_mesh(&BTreeMap::new()).is_ok());
    }

    #[test]
    fn volume_roundtrip_and_uv_fields_work() {
        // UV fields via evaluate_on_domain on a set whose face carries UVs.
        let mut set = crate::core::model::geometry_set::GeometrySet::with_mesh(
            crate::core::model::primitives::make_box(2.0, 2.0, 2.0, 1),
        );
        set.mesh.as_mut().unwrap().faces[0].uvs = vec![[0.25, 0.75]; 4];
        let uxs = super::geometry_set_ops::evaluate_on_domain(
            &set,
            "mesh",
            crate::core::attributes::AttributeDomain::FaceCorner,
            &FieldExpr::UvX,
            0,
        )
        .unwrap();
        assert!(uxs.iter().take(4).all(|v| (*v - 0.25).abs() < 1e-9), "face0 corner uvs: {uxs:?}");

        // Cube -> MeshToVolume -> VolumeToMesh roundtrip produces a closed-ish mesh.
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert("cube".into(), GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 });
        nodes.insert(
            "vol".into(),
            GeoNodeKind::MeshToVolume { mesh: "cube".into(), voxel_size: 0.4 },
        );
        nodes.insert(
            "back".into(),
            GeoNodeKind::VolumeToMesh { volume: "vol".into(), threshold: 0.5 },
        );
        nodes.insert(
            "pts".into(),
            GeoNodeKind::MeshToPoints { mesh: "cube".into() },
        );
        nodes.insert(
            "pvol".into(),
            GeoNodeKind::PointsToVolume { points: "pts".into(), voxel_size: 0.5 },
        );
        let graph = GeometryNodeGraph {
            nodes: nodes.clone(),
            output_node: "back".into(),
        };
        let roundtrip = graph.evaluate_mesh(&BTreeMap::new()).unwrap();
        assert!(!roundtrip.faces.is_empty() && !roundtrip.verts.is_empty());
        let span = roundtrip.verts.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max)
            - roundtrip.verts.iter().map(|v| v.x).fold(f64::INFINITY, f64::min);
        assert!(span > 1.0 && span < 3.6, "roundtrip x span {span}");

        // PointsToVolume alone errors at the mesh sink (volume cannot coerce) but parses.
        let pvol_graph = GeometryNodeGraph {
            nodes: nodes.clone(),
            output_node: "pvol".into(),
        };
        assert!(pvol_graph.evaluate_mesh(&BTreeMap::new()).is_err());
    }

    #[test]
    fn field_reduction_nodes_average_min_max_and_topology_fields() {
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert("cube".into(), GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 });
        nodes.insert(
            "avg".into(),
            GeoNodeKind::FieldAverage {
                input: "cube".into(),
                field: Box::new(FieldExpr::PosX),
            },
        );
        nodes.insert(
            "maxx".into(),
            GeoNodeKind::FieldMax {
                input: "cube".into(),
                field: Box::new(FieldExpr::PosX),
            },
        );
        nodes.insert(
            "minnc".into(),
            GeoNodeKind::FieldMin {
                input: "cube".into(),
                field: Box::new(FieldExpr::NeighborCount),
            },
        );
        let graph = GeometryNodeGraph {
            nodes,
            output_node: "avg".into(),
        };
        let eval_float = |id: &str| -> f64 {
            let val = graph
                .eval_node(id, &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
                .unwrap();
            match val {
                GeoValue::Float(v) => v,
                _ => panic!("expected Float for {id}"),
            }
        };
        assert!(eval_float("avg").abs() < 1e-9, "symmetric box PosX average is 0");
        assert!((eval_float("maxx") - 1.0).abs() < 1e-9);
        assert!((eval_float("minnc") - 3.0).abs() < 1e-9, "shared box corners have degree 3");
    }

    #[test]
    fn topology_fields_and_cross_geometry_sample_evaluate_nodes_work() {
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert("cube".into(), GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 });
        nodes.insert(
            "linesrc".into(),
            GeoNodeKind::MeshPrimitiveLine { start: [10.0, 0.0, 0.0], end: [20.0, 0.0, 0.0] },
        );
        nodes.insert(
            "fof".into(),
            GeoNodeKind::StoreNamedAttribute {
                input: "cube".into(),
                name: "fof".into(),
                domain: "corner".into(),
                value_field: Box::new(FieldExpr::FaceOfCorner { corner_index: None }),
            },
        );
        nodes.insert(
            "voc".into(),
            GeoNodeKind::StoreNamedAttribute {
                input: "cube".into(),
                name: "voc".into(),
                domain: "corner".into(),
                value_field: Box::new(FieldExpr::VertexOfCorner { corner_index: None }),
            },
        );
        nodes.insert(
            "covt".into(),
            GeoNodeKind::StoreNamedAttribute {
                input: "cube".into(),
                name: "covt".into(),
                domain: "point".into(),
                value_field: Box::new(FieldExpr::CornersOfVertexTotal { vertex_index: None }),
            },
        );
        nodes.insert(
            "sampled".into(),
            GeoNodeKind::SampleIndex {
                input: "cube".into(),
                geometry: "linesrc".into(),
                dest_attribute: "sx".into(),
                domain: "point".into(),
                index_field: Box::new(FieldExpr::Mod {
                    a: Box::new(FieldExpr::Index),
                    b: Box::new(FieldExpr::Const { value: 2.0 }),
                }),
                value_field: Box::new(FieldExpr::PosX),
                clamp: false,
            },
        );
        nodes.insert(
            "sampled_oob".into(),
            GeoNodeKind::SampleIndex {
                input: "cube".into(),
                geometry: "linesrc".into(),
                dest_attribute: "sx".into(),
                domain: "point".into(),
                index_field: Box::new(FieldExpr::Const { value: 99.0 }),
                value_field: Box::new(FieldExpr::PosX),
                clamp: false,
            },
        );
        nodes.insert(
            "sampled_clamp".into(),
            GeoNodeKind::SampleIndex {
                input: "cube".into(),
                geometry: "linesrc".into(),
                dest_attribute: "sx".into(),
                domain: "point".into(),
                index_field: Box::new(FieldExpr::Const { value: 99.0 }),
                value_field: Box::new(FieldExpr::PosX),
                clamp: true,
            },
        );
        nodes.insert(
            "reversed".into(),
            GeoNodeKind::EvaluateAtIndex {
                input: "cube".into(),
                dest_attribute: "rev".into(),
                domain: "point".into(),
                index_field: Box::new(FieldExpr::Sub {
                    a: Box::new(FieldExpr::Const { value: 7.0 }),
                    b: Box::new(FieldExpr::Index),
                }),
                value_field: Box::new(FieldExpr::PosX),
                clamp: false,
            },
        );
        nodes.insert(
            "facearea".into(),
            GeoNodeKind::EvaluateAtIndex {
                input: "cube".into(),
                dest_attribute: "fa".into(),
                domain: "face".into(),
                index_field: Box::new(FieldExpr::Const { value: 0.0 }),
                value_field: Box::new(FieldExpr::FaceArea),
                clamp: false,
            },
        );
        let graph = GeometryNodeGraph {
            nodes,
            output_node: "fof".into(),
        };
        let eval_attr = |id: &str, name: &str| -> Vec<f64> {
            match graph
                .eval_node(id, &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
                .unwrap()
            {
                GeoValue::Attributed { attributes, .. } => match &attributes.get(name).unwrap().storage {
                    AttributeStorage::Float(v) => v.clone(),
                    other => panic!("expected Float attribute {name}, got {other:?}"),
                },
                other => panic!("expected Attributed for {id}, got {:?}", std::mem::discriminant(&other)),
            }
        };

        // Corner-domain topology stores (24 corners of the box).
        let fof = eval_attr("fof", "fof");
        assert_eq!(fof.len(), 24);
        assert_eq!(&fof[0..4], &[0.0, 0.0, 0.0, 0.0]);
        assert_eq!(&fof[20..24], &[5.0, 5.0, 5.0, 5.0]);
        let voc = eval_attr("voc", "voc");
        let cube_mesh = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
        let expected_voc: Vec<f64> = cube_mesh
            .faces
            .iter()
            .flat_map(|f| f.verts.iter().map(|&v| v as f64))
            .collect();
        assert_eq!(voc, expected_voc);

        // Point-domain totals.
        let covt = eval_attr("covt", "covt");
        assert_eq!(covt, vec![3.0; cube_mesh.verts.len()]);

        // Cross-geometry SampleIndex by source PosX.
        assert_eq!(eval_attr("sampled", "sx"), vec![10.0, 20.0, 10.0, 20.0, 10.0, 20.0, 10.0, 20.0]);
        assert!(eval_attr("sampled_oob", "sx").iter().all(|&v| v == 0.0));
        assert!(eval_attr("sampled_clamp", "sx").iter().all(|&v| v == 20.0));

        // Same-mesh EvaluateAtIndex (reversed point PosX, face-domain area gather).
        let expected_rev: Vec<f64> = cube_mesh.verts.iter().rev().map(|v| v.x).collect();
        assert_eq!(eval_attr("reversed", "rev"), expected_rev);
        assert_eq!(eval_attr("facearea", "fa"), vec![4.0; 6]);
    }

    #[test]
    fn vector_color_rotation_field_expressions_work() {
        let ctx = FieldContext {
            index: 0,
            count: 1,
            pos: Vec3::new(3.0, 4.0, 0.0),
            normal: Vec3::Z,
            seed: 0,
            ..Default::default()
        };
        let const_vec = |x: f64, y: f64, z: f64| {
            Box::new(VectorFieldExpr::ConstVec { value: [x, y, z] })
        };
        // Combine / separate roundtrip and basic vector math.
        let combined = VectorFieldExpr::CombineXYZ {
            x: Box::new(FieldExpr::PosX),
            y: Box::new(FieldExpr::PosY),
            z: Box::new(FieldExpr::Const { value: 7.0 }),
        };
        assert_eq!(FieldExpr::VecX { inner: Box::new(combined.clone()) }.eval(&ctx), 3.0);
        assert_eq!(FieldExpr::VecY { inner: Box::new(combined.clone()) }.eval(&ctx), 4.0);
        assert_eq!(FieldExpr::VecZ { inner: Box::new(combined) }.eval(&ctx), 7.0);
        assert_eq!(
            FieldExpr::VecComponent {
                inner: Box::new(VectorFieldExpr::Position),
                index: Box::new(FieldExpr::Const { value: 1.0 }),
            }
            .eval(&ctx),
            4.0
        );
        assert_eq!(
            FieldExpr::VecComponent {
                inner: Box::new(VectorFieldExpr::Position),
                index: Box::new(FieldExpr::Const { value: 9.0 }),
            }
            .eval(&ctx),
            0.0,
            "out-of-range component index yields 0"
        );
        assert_eq!(FieldExpr::VecLength { inner: Box::new(VectorFieldExpr::Position) }.eval(&ctx), 5.0);
        assert_eq!(
            FieldExpr::VecDot {
                a: Box::new(VectorFieldExpr::Position),
                b: const_vec(1.0, 0.0, 0.0),
            }
            .eval(&ctx),
            3.0
        );
        let cross_z = VectorFieldExpr::CrossVec { a: const_vec(1.0, 0.0, 0.0), b: const_vec(0.0, 1.0, 0.0) };
        assert_eq!(cross_z.eval_vec(&ctx), Vec3::Z);
        let normalized_len = VectorFieldExpr::NormalizeVec { inner: Box::new(VectorFieldExpr::Position) };
        assert!((normalized_len.eval_vec(&ctx).len() - 1.0).abs() < 1e-12);
        let zero_norm = VectorFieldExpr::NormalizeVec { inner: const_vec(0.0, 0.0, 0.0) };
        assert_eq!(zero_norm.eval_vec(&ctx), Vec3::ZERO);

        // Color combine/separate and vector<->color conversions.
        let color = ColorFieldExpr::CombineColor {
            r: Box::new(FieldExpr::Const { value: 0.25 }),
            g: Box::new(FieldExpr::Const { value: 0.5 }),
            b: Box::new(FieldExpr::Const { value: 0.75 }),
            a: Box::new(FieldExpr::Const { value: 0.125 }),
        };
        assert_eq!(FieldExpr::ColorRed { inner: Box::new(color.clone()) }.eval(&ctx), 0.25);
        assert_eq!(FieldExpr::ColorBlue { inner: Box::new(color.clone()) }.eval(&ctx), 0.75);
        assert_eq!(FieldExpr::ColorAlpha { inner: Box::new(color.clone()) }.eval(&ctx), 0.125);
        let from_color = VectorFieldExpr::FromColor { inner: Box::new(color) };
        assert_eq!(from_color.eval_vec(&ctx), Vec3::new(0.25, 0.5, 0.75));
        let alpha_of_vec = ColorFieldExpr::FromVector { inner: Box::new(VectorFieldExpr::Position) };
        assert_eq!(FieldExpr::ColorAlpha { inner: Box::new(alpha_of_vec) }.eval(&ctx), 1.0);

        // Rotation: Euler XYZ -> quaternion -> rotate vector -> back to Euler.
        let half_pi = std::f64::consts::FRAC_PI_2;
        let z90 = RotationFieldExpr::EulerToRotation {
            euler: Box::new(VectorFieldExpr::CombineXYZ {
                x: Box::new(FieldExpr::Const { value: 0.0 }),
                y: Box::new(FieldExpr::Const { value: 0.0 }),
                z: Box::new(FieldExpr::Const { value: half_pi }),
            }),
        };
        assert!((FieldExpr::RotationEulerZ { inner: Box::new(z90.clone()) }.eval(&ctx) - half_pi).abs() < 1e-9);
        let rotated = VectorFieldExpr::RotateByRotation {
            vector: const_vec(1.0, 0.0, 0.0),
            rotation: Box::new(z90.clone()),
        };
        let rv = rotated.eval_vec(&ctx);
        assert!(rv.x.abs() < 1e-9 && (rv.y - 1.0).abs() < 1e-9 && rv.z.abs() < 1e-9, "rotated X is Y: {rv:?}");
        let axis_angle = RotationFieldExpr::AxisAngleToRotation {
            axis: const_vec(0.0, 0.0, 2.0),
            angle: Box::new(FieldExpr::Const { value: half_pi }),
        };
        let aa_q = axis_angle.eval_rotation(&ctx);
        let z90_q = z90.eval_rotation(&ctx);
        assert!(
            aa_q.iter().zip(z90_q.iter()).all(|(a, b)| (a - b).abs() < 1e-9),
            "axis-angle Z90 matches Euler Z90: {aa_q:?} vs {z90_q:?}"
        );
        // General Euler roundtrip.
        let euler = VectorFieldExpr::CombineXYZ {
            x: Box::new(FieldExpr::Const { value: 0.3 }),
            y: Box::new(FieldExpr::Const { value: -0.5 }),
            z: Box::new(FieldExpr::Const { value: 1.0 }),
        };
        let back = VectorFieldExpr::RotationToEuler {
            inner: Box::new(RotationFieldExpr::EulerToRotation { euler: Box::new(euler) }),
        };
        let bv = back.eval_vec(&ctx);
        assert!((bv.x - 0.3).abs() < 1e-9 && (bv.y + 0.5).abs() < 1e-9 && (bv.z - 1.0).abs() < 1e-9, "euler roundtrip: {bv:?}");
        // Inverse rotation cancels: q ⊗ q^-1 = identity quaternion.
        let ident = RotationFieldExpr::MulRotation {
            a: Box::new(z90.clone()),
            b: Box::new(RotationFieldExpr::InvertRotation { inner: Box::new(z90) }),
        };
        let iq = ident.eval_rotation(&ctx);
        assert!(iq[0].abs() > 0.999999 && iq[1].abs() < 1e-9 && iq[2].abs() < 1e-9 && iq[3].abs() < 1e-9, "q * q^-1 identity: {iq:?}");
    }

    #[test]
    fn vector_color_rotation_graph_nodes_work() {
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert("cube".into(), GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 });
        nodes.insert(
            "store_vec".into(),
            GeoNodeKind::StoreVectorAttribute {
                input: "cube".into(),
                name: "pos_copy".into(),
                domain: "point".into(),
                value_field: Box::new(VectorFieldExpr::Position),
            },
        );
        nodes.insert(
            "store_rot".into(),
            GeoNodeKind::StoreRotationAttribute {
                input: "cube".into(),
                name: "zrot".into(),
                domain: "point".into(),
                value_field: Box::new(RotationFieldExpr::EulerToRotation {
                    euler: Box::new(VectorFieldExpr::CombineXYZ {
                        x: Box::new(FieldExpr::Const { value: 0.0 }),
                        y: Box::new(FieldExpr::Const { value: 0.0 }),
                        z: Box::new(FieldExpr::Const { value: std::f64::consts::FRAC_PI_2 }),
                    }),
                }),
            },
        );
        nodes.insert(
            "sep_vec".into(),
            GeoNodeKind::SeparateVector {
                input: "cube".into(),
                domain: "point".into(),
                vector_field: Box::new(VectorFieldExpr::Position),
                dest_x: "sx".into(),
                dest_y: "sy".into(),
                dest_z: "sz".into(),
            },
        );
        nodes.insert(
            "comb_vec".into(),
            GeoNodeKind::CombineVector {
                input: "cube".into(),
                dest_attribute: "vx".into(),
                domain: "point".into(),
                x_field: Box::new(FieldExpr::PosX),
                y_field: Box::new(FieldExpr::Const { value: 0.0 }),
                z_field: Box::new(FieldExpr::Const { value: 0.0 }),
            },
        );
        nodes.insert(
            "sep_scale".into(),
            GeoNodeKind::SeparateScale {
                input: "cube".into(),
                domain: "point".into(),
                vector_field: Box::new(VectorFieldExpr::ConstVec { value: [2.0, 3.0, 4.0] }),
                dest_x: "scx".into(),
                dest_y: "scy".into(),
                dest_z: "scz".into(),
            },
        );
        nodes.insert(
            "sep_color".into(),
            GeoNodeKind::SeparateColor {
                input: "cube".into(),
                domain: "point".into(),
                color_field: Box::new(ColorFieldExpr::ConstColor { value: [0.25, 0.5, 0.75, 1.0] }),
                dest_r: "cr".into(),
                dest_g: "cg".into(),
                dest_b: "cb".into(),
                dest_a: "ca".into(),
                mode: "rgb".into(),
            },
        );
        nodes.insert(
            "sep_color_hsv".into(),
            GeoNodeKind::SeparateColor {
                input: "cube".into(),
                domain: "point".into(),
                color_field: Box::new(ColorFieldExpr::ConstColor { value: [1.0, 0.0, 0.0, 1.0] }),
                dest_r: "cr".into(),
                dest_g: "cg".into(),
                dest_b: "cb".into(),
                dest_a: "ca".into(),
                mode: "hsv".into(),
            },
        );
        nodes.insert(
            "comb_color".into(),
            GeoNodeKind::CombineColor {
                input: "cube".into(),
                dest_attribute: "col".into(),
                domain: "point".into(),
                red_field: Box::new(FieldExpr::Const { value: 1.0 }),
                green_field: Box::new(FieldExpr::Const { value: 0.5 }),
                blue_field: Box::new(FieldExpr::Const { value: 0.0 }),
                alpha_field: None,
            },
        );
        nodes.insert(
            "sep_rot".into(),
            GeoNodeKind::SeparateRotation {
                input: "cube".into(),
                domain: "point".into(),
                rotation_field: Box::new(RotationFieldExpr::AxisAngleToRotation {
                    axis: Box::new(VectorFieldExpr::ConstVec { value: [0.0, 0.0, 1.0] }),
                    angle: Box::new(FieldExpr::Const { value: std::f64::consts::FRAC_PI_2 }),
                }),
                dest_x: "rx".into(),
                dest_y: "ry".into(),
                dest_z: "rz".into(),
            },
        );
        nodes.insert(
            "comb_rot".into(),
            GeoNodeKind::CombineRotation {
                input: "cube".into(),
                dest_attribute: "rot".into(),
                domain: "point".into(),
                x_field: Box::new(FieldExpr::Const { value: 0.0 }),
                y_field: Box::new(FieldExpr::Const { value: 0.0 }),
                z_field: Box::new(FieldExpr::Const { value: std::f64::consts::FRAC_PI_2 }),
            },
        );
        nodes.insert(
            "lifted".into(),
            GeoNodeKind::SetPositionVector {
                input: "cube".into(),
                offset_field: Box::new(VectorFieldExpr::CombineXYZ {
                    x: Box::new(FieldExpr::Const { value: 0.0 }),
                    y: Box::new(FieldExpr::Const { value: 0.0 }),
                    z: Box::new(FieldExpr::Const { value: 0.5 }),
                }),
                selection_field: None,
            },
        );
        let graph = GeometryNodeGraph {
            nodes,
            output_node: "store_vec".into(),
        };
        let eval_value = |id: &str| -> GeoValue {
            graph
                .eval_node(id, &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
                .unwrap()
        };
        let attrs_of = |id: &str| -> GeometryAttributes {
            match eval_value(id) {
                GeoValue::Attributed { attributes, .. } => attributes,
                other => panic!("expected Attributed for {id}, got {:?}", std::mem::discriminant(&other)),
            }
        };
        let float_attr = |id: &str, name: &str| -> Vec<f64> {
            match &attrs_of(id).get(name).unwrap().storage {
                AttributeStorage::Float(v) => v.clone(),
                other => panic!("expected Float {name}, got {other:?}"),
            }
        };
        let cube_mesh = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);

        // StoreVectorAttribute(Position) equals the vertices.
        match &attrs_of("store_vec").get("pos_copy").unwrap().storage {
            AttributeStorage::Float3(v) => assert_eq!(*v, cube_mesh.verts),
            other => panic!("expected Float3 pos_copy, got {other:?}"),
        }
        // StoreRotationAttribute(Z90) is [cos45, 0, 0, sin45] everywhere.
        let s45 = (std::f64::consts::FRAC_PI_4).sin_cos();
        match &attrs_of("store_rot").get("zrot").unwrap().storage {
            AttributeStorage::Quaternion(v) => assert!(
                v.iter().all(|q| (q[0] - s45.1).abs() < 1e-9 && q[1].abs() < 1e-9 && q[2].abs() < 1e-9 && (q[3] - s45.0).abs() < 1e-9),
                "zrot quats: {v:?}"
            ),
            other => panic!("expected Quaternion zrot, got {other:?}"),
        }
        // SeparateVector(Position) components match vertex coordinates.
        let expected_xs: Vec<f64> = cube_mesh.verts.iter().map(|v| v.x).collect();
        assert_eq!(float_attr("sep_vec", "sx"), expected_xs);
        // CombineVector(PosX,0,0) stores (x,0,0) triples.
        match &attrs_of("comb_vec").get("vx").unwrap().storage {
            AttributeStorage::Float3(v) => assert!(
                v.iter().zip(cube_mesh.verts.iter()).all(|(t, p)| t.x == p.x && t.y == 0.0 && t.z == 0.0),
                "combined vx: {v:?}"
            ),
            other => panic!("expected Float3 vx, got {other:?}"),
        }
        // SeparateScale(2,3,4) components are constant.
        assert!(float_attr("sep_scale", "scy").iter().all(|&v| v == 3.0));
        assert!(float_attr("sep_scale", "scz").iter().all(|&v| v == 4.0));
        // SeparateColor RGB components; HSV mode rejected.
        assert!(float_attr("sep_color", "cr").iter().all(|&v| v == 0.25));
        assert!(float_attr("sep_color", "ca").iter().all(|&v| v == 1.0));
        assert!(graph
            .eval_node("sep_color_hsv", &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
            .unwrap_err()
            .contains("[CHECK]"));
        // CombineColor stores Color with default alpha 1.
        match &attrs_of("comb_color").get("col").unwrap().storage {
            AttributeStorage::Color(v) => assert!(
                v.iter().all(|c| c == &[1.0f32, 0.5, 0.0, 1.0]),
                "combined color: {v:?}"
            ),
            other => panic!("expected Color col, got {other:?}"),
        }
        // SeparateRotation(axis Z, 90deg) gives euler z = pi/2.
        assert!(float_attr("sep_rot", "rz")
            .iter()
            .all(|&v| (v - std::f64::consts::FRAC_PI_2).abs() < 1e-9));
        assert!(float_attr("sep_rot", "rx").iter().all(|&v| v.abs() < 1e-9));
        // CombineRotation(0,0,pi/2) stores quaternion attr.
        match &attrs_of("comb_rot").get("rot").unwrap().storage {
            AttributeStorage::Quaternion(v) => assert!(
                v.iter().all(|q| (q[0] - s45.1).abs() < 1e-9 && (q[3] - s45.0).abs() < 1e-9),
                "combined rotation: {v:?}"
            ),
            other => panic!("expected Quaternion rot, got {other:?}"),
        }
        // SetPositionVector lifts the box by +0.5 in Z.
        match eval_value("lifted") {
            GeoValue::Attributed { mesh, .. } => {
                let max_z = mesh.verts.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
                assert!((max_z - 1.5).abs() < 1e-9, "lifted max z {max_z}");
            }
            other => panic!("expected Attributed lifted, got {:?}", std::mem::discriminant(&other)),
        }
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
    fn grease_pencil_geo_nodes_work() {
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert(
            "line".into(),
            GeoNodeKind::LineCurve {
                points: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]],
            },
        );
        nodes.insert(
            "gp".into(),
            GeoNodeKind::CurvesToGreasePencil { curve: "line".into() },
        );
        nodes.insert(
            "colored".into(),
            GeoNodeKind::SetGreasePencilColor {
                grease_pencil: "gp".into(),
                mode: "stroke".into(),
                color_field: Box::new(ColorFieldExpr::CombineColor {
                    r: Box::new(FieldExpr::PosX),
                    g: Box::new(FieldExpr::Const { value: 0.0 }),
                    b: Box::new(FieldExpr::Const { value: 0.0 }),
                    a: Box::new(FieldExpr::Const { value: 1.0 }),
                }),
                opacity_field: None,
                selection_field: None,
            },
        );
        nodes.insert(
            "filled".into(),
            GeoNodeKind::SetGreasePencilColor {
                grease_pencil: "gp".into(),
                mode: "fill".into(),
                color_field: Box::new(ColorFieldExpr::ConstColor { value: [0.0, 1.0, 0.0, 1.0] }),
                opacity_field: Some(Box::new(FieldExpr::Const { value: 0.25 })),
                selection_field: None,
            },
        );
        nodes.insert(
            "soft".into(),
            GeoNodeKind::SetGreasePencilSoftness {
                grease_pencil: "gp".into(),
                softness_field: Box::new(FieldExpr::Index),
                selection_field: None,
            },
        );
        nodes.insert(
            "opaque".into(),
            GeoNodeKind::SetGreasePencilOpacity {
                grease_pencil: "gp".into(),
                opacity_field: Box::new(FieldExpr::Const { value: 0.5 }),
                selection_field: None,
            },
        );
        nodes.insert(
            "depth".into(),
            GeoNodeKind::SetGreasePencilDepthMode {
                grease_pencil: "gp".into(),
                mode: "location_3d".into(),
            },
        );
        nodes.insert(
            "back".into(),
            GeoNodeKind::GreasePencilToCurves {
                grease_pencil: "colored".into(),
                stroke_index: 0,
            },
        );
        nodes.insert(
            "bad_stroke".into(),
            GeoNodeKind::GreasePencilToCurves {
                grease_pencil: "gp".into(),
                stroke_index: 7,
            },
        );
        let graph = GeometryNodeGraph {
            nodes,
            output_node: "gp".into(),
        };
        let eval_gp = |id: &str| -> GeoGreasePencil {
            match graph
                .eval_node(id, &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
                .unwrap()
            {
                GeoValue::GreasePencil(gp) => gp,
                other => panic!("expected GreasePencil for {id}, got {:?}", std::mem::discriminant(&other)),
            }
        };

        let gp = eval_gp("gp");
        assert_eq!(gp.strokes.len(), 1);
        assert_eq!(gp.strokes[0].points.len(), 3);
        assert!(!gp.depth_order_3d);
        let colored = eval_gp("colored");
        assert_eq!(colored.strokes[0].colors[0], [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(colored.strokes[0].colors[1], [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(colored.strokes[0].colors[2], [2.0, 0.0, 0.0, 1.0]);
        let filled = eval_gp("filled");
        assert_eq!(filled.strokes[0].fill_color, [0.0, 1.0, 0.0, 1.0]);
        assert_eq!(filled.strokes[0].fill_opacity, 0.25);
        let soft = eval_gp("soft");
        assert_eq!(soft.strokes[0].softness, vec![0.0, 1.0, 2.0]);
        let opaque = eval_gp("opaque");
        assert_eq!(opaque.strokes[0].opacity, 0.5);
        let depth = eval_gp("depth");
        assert!(depth.depth_order_3d);
        // Roundtrip back to curve points.
        match graph
            .eval_node("back", &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
            .unwrap()
        {
            GeoValue::Curve(pts) => {
                assert_eq!(pts, vec![Vec3::ZERO, Vec3::X, Vec3::new(2.0, 0.0, 0.0)]);
            }
            other => panic!("expected Curve back, got {:?}", std::mem::discriminant(&other)),
        }
        assert!(graph
            .eval_node("bad_stroke", &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
            .unwrap_err()
            .contains("[CHECK]"));
    }

    #[test]
    fn sdf_volume_primitives_convert_to_mesh() {
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert(
            "sdf".into(),
            GeoNodeKind::SdfSphereVolume {
                center: [0.0, 0.0, 0.0],
                radius: 1.0,
                voxel_size: 0.25,
                padding: 0.5,
            },
        );
        nodes.insert(
            "back".into(),
            GeoNodeKind::VolumeToMesh { volume: "sdf".into(), threshold: 0.5 },
        );
        nodes.insert(
            "boxvol".into(),
            GeoNodeKind::SdfBoxVolume {
                min: [-0.5, -0.5, -0.5],
                max: [0.5, 0.5, 0.5],
                voxel_size: 0.25,
                padding: 0.25,
            },
        );
        nodes.insert(
            "boxback".into(),
            GeoNodeKind::VolumeToMesh { volume: "boxvol".into(), threshold: 0.5 },
        );
        let sphere_graph = GeometryNodeGraph {
            nodes: nodes.clone(),
            output_node: "back".into(),
        };
        let sphere_mesh = sphere_graph.evaluate_mesh(&BTreeMap::new()).unwrap();
        assert!(!sphere_mesh.faces.is_empty());
        let max_r = sphere_mesh.verts.iter().map(|v| v.len()).fold(0.0f64, f64::max);
        assert!(max_r > 0.8 && max_r < 1.4, "sphere volume mesh radius {max_r}");

        let box_graph = GeometryNodeGraph {
            nodes: nodes.clone(),
            output_node: "boxback".into(),
        };
        let box_mesh = box_graph.evaluate_mesh(&BTreeMap::new()).unwrap();
        assert!(!box_mesh.faces.is_empty());
    }
