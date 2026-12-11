    use super::super::*;
    use crate::core::attributes::{AttributeStorage, GeometryAttributes};
    use std::collections::{BTreeMap, BTreeSet};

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

