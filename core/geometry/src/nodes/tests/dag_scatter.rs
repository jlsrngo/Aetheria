    use super::super::*;
    use crate::invariants::MeshInvariants;
    use std::collections::BTreeMap;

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
                profile_curve: None,
                taper_curve: None,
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

