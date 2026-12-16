    use super::super::*;
    use crate::core::math::Vec3;
    use crate::nodes::graph::MeshCircleFillType;
    use std::collections::BTreeMap;

    #[test]
    fn set_ops_extrude_delete_points_and_primitives_work() {
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert("cube".into(), GeoNodeKind::Cube { sx: 1.0, sy: 1.0, sz: 1.0 });
        nodes.insert(
            "mat".into(),
            GeoNodeKind::SetMaterial { input: "cube".into(), material_index: Box::new(FieldExpr::Add { a: Box::new(FieldExpr::MaterialIndex), b: Box::new(FieldExpr::Const { value: 3.0 }) }) },
        );
        nodes.insert(
            "shade".into(),
            GeoNodeKind::SetShadeSmooth { input: "mat".into(), smooth: Box::new(FieldExpr::MaterialIndex) },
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

        // Cylinder primitive: verts on radius 2, centered z in [-1.5, 1.5] (audit F33).
        let mut cyl_nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        cyl_nodes.insert(
            "cyl".into(),
            GeoNodeKind::MeshPrimitiveCylinder { radius: 2.0, depth: 3.0, vertices: 8, fill_type: MeshCircleFillType::Ngon },
        );
        let cyl_graph = GeometryNodeGraph {
            nodes: cyl_nodes,
            output_node: "cyl".into(),
        };
        let cyl = cyl_graph.evaluate_mesh(&BTreeMap::new()).unwrap();
        for v in &cyl.verts {
            let r = (v.x * v.x + v.y * v.y).sqrt();
            assert!(r < 2.01 && v.z >= -1.5 - 1e-9 && v.z <= 1.5 + 1e-9, "v={v:?}");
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
    fn mesh_circle_fill_types_and_line_count() {
        // Audit F34 residual: Mesh Circle always triangle-fanned
        // (Blender defaults to no fill); Mesh Line ignored count.
        let eval_mesh = |kind: GeoNodeKind| -> crate::mesh::PolyMesh {
            let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
            nodes.insert("n".into(), kind);
            GeometryNodeGraph {
                nodes,
                output_node: "n".into(),
            }
            .evaluate_mesh(&BTreeMap::new())
            .unwrap()
        };
        let none_disc = eval_mesh(GeoNodeKind::MeshPrimitiveCircle {
            radius: 1.5,
            vertices: 8,
            fill_type: MeshCircleFillType::None,
        });
        assert_eq!(none_disc.verts.len(), 8);
        assert!(none_disc.faces.is_empty(), "fill None: ring only");
        assert_eq!(none_disc.loose_edges.len(), 8, "F34: ring of 8 loose edges");
        let ngon = eval_mesh(GeoNodeKind::MeshPrimitiveCircle {
            radius: 1.5,
            vertices: 8,
            fill_type: MeshCircleFillType::Ngon,
        });
        assert_eq!(ngon.verts.len(), 8);
        assert_eq!(ngon.faces.len(), 1);
        assert_eq!(ngon.faces[0].verts.len(), 8);
        let fan = eval_mesh(GeoNodeKind::MeshPrimitiveCircle {
            radius: 1.5,
            vertices: 8,
            fill_type: MeshCircleFillType::TriangleFan,
        });
        assert_eq!(fan.verts.len(), 9);
        assert_eq!(fan.faces.len(), 8);
        let line5 = eval_mesh(GeoNodeKind::MeshPrimitiveLine {
            start: [0.0, 0.0, 0.0],
            end: [1.0, 2.0, 3.0],
            count: 5,
        });
        assert_eq!(line5.verts.len(), 5);
        assert_eq!(line5.loose_edges.len(), 4, "F34: 5-point line has 4 loose edges");

        // F35: Subdivided MeshPrimitiveCube + high-res Grid beyond 128 cap
        let scube = eval_mesh(GeoNodeKind::MeshPrimitiveCube {
            sx: 2.0,
            sy: 2.0,
            sz: 2.0,
            verts_x: 3,
            verts_y: 3,
            verts_z: 3,
        });
        assert_eq!(scube.faces.len(), 24, "3x3x3 cube has 6*4 = 24 quad faces");
        let inv = crate::invariants::MeshInvariants::compute(&scube);
        assert!(inv.watertight && (scube.signed_volume() - 8.0).abs() < 1e-6);
        let hgrid = eval_mesh(GeoNodeKind::Grid {
            size_x: 2.0,
            size_y: 2.0,
            verts_x: 150,
            verts_y: 150,
        });
        assert_eq!(hgrid.faces.len(), 149 * 149);
        assert!(
            (line5.verts[2] - Vec3::new(0.5, 1.0, 1.5)).len() < 1e-12,
            "line midpoint interpolated: {:?}",
            line5.verts[2]
        );
        assert!(
            (line5.verts[4] - Vec3::new(1.0, 2.0, 3.0)).len() < 1e-12,
            "line last point is end: {:?}",
            line5.verts[4]
        );
        // Legacy JSON without the new fields keeps Blender defaults.
        let legacy_circle: GeoNodeKind = serde_json::from_str(
            r#"{"kind":"mesh_primitive_circle","radius":1.5,"vertices":8}"#,
        )
        .unwrap();
        assert!(
            matches!(
                legacy_circle,
                GeoNodeKind::MeshPrimitiveCircle {
                    fill_type: MeshCircleFillType::None,
                    ..
                }
            ),
            "legacy circle JSON defaults to no fill: {legacy_circle:?}"
        );
        let legacy_line: GeoNodeKind = serde_json::from_str(
            r#"{"kind":"mesh_primitive_line","start":[0,0,0],"end":[1,2,3]}"#,
        )
        .unwrap();
        assert!(
            matches!(legacy_line, GeoNodeKind::MeshPrimitiveLine { count: 2, .. }),
            "legacy line JSON defaults to count 2: {legacy_line:?}"
        );
    }

    #[test]
    fn mesh_cone_cylinder_centered_with_fill_types() {
        // Audit F33 residual: cone/cylinder were tube sweeps anchored
        // at z=0 with always-on caps. Blender centers them at the
        // origin with a fill-type choice (default Ngon).
        let eval_mesh = |kind: GeoNodeKind| -> crate::mesh::PolyMesh {
            let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
            nodes.insert("n".into(), kind);
            GeometryNodeGraph {
                nodes,
                output_node: "n".into(),
            }
            .evaluate_mesh(&BTreeMap::new())
            .unwrap()
        };
        let cone = |fill_type: MeshCircleFillType| {
            eval_mesh(GeoNodeKind::MeshPrimitiveCone {
                radius_bottom: 1.0,
                radius_top: 0.5,
                depth: 2.0,
                vertices: 8,
                fill_type,
            })
        };
        let zrange = |m: &crate::mesh::PolyMesh| {
            (
                m.verts.iter().map(|v| v.z).fold(f64::INFINITY, f64::min),
                m.verts.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max),
            )
        };
        let caps_at = |m: &crate::mesh::PolyMesh, z: f64| {
            m.faces
                .iter()
                .filter(|f| f.verts.iter().all(|&vi| (m.verts[vi].z - z).abs() < 1e-9))
                .count()
        };

        let ngon = cone(MeshCircleFillType::Ngon);
        assert_eq!(zrange(&ngon), (-1.0, 1.0), "cone centered at origin");
        assert_eq!(ngon.faces.len(), 10, "8 sides + 2 ngon caps");
        assert_eq!(caps_at(&ngon, 1.0), 1);
        assert_eq!(caps_at(&ngon, -1.0), 1);

        let open = cone(MeshCircleFillType::None);
        assert_eq!(open.faces.len(), 8, "fill None: side quads only");
        assert_eq!(caps_at(&open, 1.0), 0);

        let cyl = eval_mesh(GeoNodeKind::MeshPrimitiveCylinder {
            radius: 1.0,
            depth: 2.0,
            vertices: 8,
            fill_type: MeshCircleFillType::TriangleFan,
        });
        assert_eq!(zrange(&cyl), (-1.0, 1.0), "cylinder centered at origin");
        assert_eq!(cyl.verts.len(), 18, "16 ring verts + 2 cap centers");
        assert_eq!(caps_at(&cyl, 1.0), 8, "triangle fan top cap");
        assert_eq!(cyl.faces.len(), 24, "8 sides + 16 cap tris");

        let legacy: GeoNodeKind = serde_json::from_str(
            r#"{"kind":"mesh_primitive_cone","radius_bottom":1.0,"radius_top":0.5,"depth":2.0,"vertices":8}"#,
        )
        .unwrap();
        assert!(
            matches!(
                legacy,
                GeoNodeKind::MeshPrimitiveCone {
                    fill_type: MeshCircleFillType::Ngon,
                    ..
                }
            ),
            "legacy cone JSON defaults to Ngon fill: {legacy:?}"
        );
    }

    #[test]
    fn mesh_grid_flat_with_uvs_and_primitive_uvs() {
        // Audit F32/F35 residual: Grid was a thick sheet without UVs;
        // Cube/UV Sphere/Ico Sphere primitives emitted no UV map.
        let eval_mesh = |kind: GeoNodeKind| -> crate::mesh::PolyMesh {
            let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
            nodes.insert("n".into(), kind);
            GeometryNodeGraph {
                nodes,
                output_node: "n".into(),
            }
            .evaluate_mesh(&BTreeMap::new())
            .unwrap()
        };

        let grid = eval_mesh(GeoNodeKind::Grid {
            size_x: 2.0,
            size_y: 2.0,
            verts_x: 3,
            verts_y: 3,
        });
        assert_eq!(grid.verts.len(), 9);
        assert_eq!(grid.faces.len(), 4, "flat quad grid, no thickness walls");
        assert!(grid.verts.iter().all(|v| v.z == 0.0), "grid is planar");
        assert!(
            grid.faces.iter().all(|f| f.uvs.len() == f.verts.len()),
            "grid faces carry UVs"
        );
        let corner_uv = grid
            .faces
            .iter()
            .filter_map(|f| {
                f.verts
                    .iter()
                    .position(|&vi| grid.verts[vi].x == -1.0 && grid.verts[vi].y == -1.0)
                    .map(|ci| f.uvs[ci])
            })
            .next()
            .expect("corner vert UV");
        assert_eq!(corner_uv, [0.0, 0.0]);

        let cube = eval_mesh(GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 });
        assert!(
            cube.faces.iter().all(|f| f.uvs.len() == f.verts.len()),
            "cube primitive emits UVs"
        );
        let sphere = eval_mesh(GeoNodeKind::UvSphere {
            radius: 1.0,
            u_segs: 8,
            v_segs: 6,
        });
        assert!(
            sphere.faces.iter().all(|f| f.uvs.len() == f.verts.len()),
            "uv sphere emits UVs"
        );
        let ico = eval_mesh(GeoNodeKind::MeshPrimitiveIcoSphere {
            radius: 2.0,
            subdivisions: 1,
        });
        assert!(
            ico.faces.iter().all(|f| f.uvs.len() == f.verts.len()),
            "ico sphere emits UVs"
        );
        assert!(ico.verts.iter().all(|v| (v.len() - 2.0).abs() < 1e-9));

        // Legacy grid JSON (with old thickness field) still parses.
        let legacy: GeoNodeKind = serde_json::from_str(
            r#"{"kind":"grid","size_x":2.0,"size_y":2.0,"verts_x":3,"verts_y":3,"thickness":0.5}"#,
        )
        .unwrap();
        assert!(matches!(legacy, GeoNodeKind::Grid { verts_x: 3, verts_y: 3, .. }));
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
            GeoNodeKind::MeshPrimitiveCircle { radius: 1.5, vertices: 8, fill_type: MeshCircleFillType::TriangleFan },
        );
        nodes.insert(
            "line".into(),
            GeoNodeKind::MeshPrimitiveLine { start: [0.0, 0.0, 0.0], end: [1.0, 2.0, 3.0], count: 2 },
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
            GeoNodeKind::MeshPrimitiveCircle { radius: 1.0, vertices: 8, fill_type: MeshCircleFillType::TriangleFan },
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

