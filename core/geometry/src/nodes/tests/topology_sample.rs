    use super::super::*;
    use crate::core::attributes::AttributeStorage;
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn topology_fields_and_cross_geometry_sample_evaluate_nodes_work() {
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert("cube".into(), GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 });
        nodes.insert(
            "linesrc".into(),
            GeoNodeKind::MeshPrimitiveLine { start: [10.0, 0.0, 0.0], end: [20.0, 0.0, 0.0], count: 2 },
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

