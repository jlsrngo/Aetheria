    use super::super::*;
    use crate::core::math::Vec3;
    use std::collections::{BTreeMap, BTreeSet};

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
                all_strokes: false,
            },
        );
        nodes.insert(
            "bad_stroke".into(),
            GeoNodeKind::GreasePencilToCurves {
                grease_pencil: "gp".into(),
                stroke_index: 7,
                all_strokes: false,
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

    #[test]
    fn grease_pencil_input_fields_read_stored_values() {
        // GP input fields (color/opacity/softness/fill) read back
        // stored stroke values inside Set GP nodes: set distinct
        // values, then re-set each attribute from its getter field.
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        let ins = |nodes: &mut BTreeMap<String, GeoNodeKind>, id: &str, k: GeoNodeKind| {
            nodes.insert(id.into(), k);
        };
        ins(&mut nodes, "line", GeoNodeKind::LineCurve {
            points: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]],
        });
        ins(&mut nodes, "gp", GeoNodeKind::CurvesToGreasePencil { curve: "line".into() });
        ins(&mut nodes, "colored", GeoNodeKind::SetGreasePencilColor {
            grease_pencil: "gp".into(), mode: "stroke".into(),
            color_field: Box::new(ColorFieldExpr::ConstColor { value: [1.0, 0.0, 0.0, 0.3] }),
            opacity_field: Some(Box::new(FieldExpr::Const { value: 0.3 })), selection_field: None,
        });
        ins(&mut nodes, "op", GeoNodeKind::SetGreasePencilOpacity {
            grease_pencil: "colored".into(),
            opacity_field: Box::new(FieldExpr::Const { value: 0.4 }), selection_field: None,
        });
        ins(&mut nodes, "softfromop", GeoNodeKind::SetGreasePencilSoftness {
            grease_pencil: "op".into(),
            softness_field: Box::new(FieldExpr::GreasePencilOpacity), selection_field: None,
        });
        ins(&mut nodes, "colorcopy", GeoNodeKind::SetGreasePencilColor {
            grease_pencil: "softfromop".into(), mode: "stroke".into(),
            color_field: Box::new(ColorFieldExpr::GreasePencilColor),
            opacity_field: None, selection_field: None,
        });
        ins(&mut nodes, "fillset", GeoNodeKind::SetGreasePencilColor {
            grease_pencil: "colorcopy".into(), mode: "fill".into(),
            color_field: Box::new(ColorFieldExpr::ConstColor { value: [0.0, 1.0, 0.0, 1.0] }),
            opacity_field: Some(Box::new(FieldExpr::Const { value: 0.25 })), selection_field: None,
        });
        ins(&mut nodes, "final", GeoNodeKind::SetGreasePencilColor {
            grease_pencil: "fillset".into(), mode: "fill".into(),
            color_field: Box::new(ColorFieldExpr::GreasePencilFillColor),
            opacity_field: Some(Box::new(FieldExpr::GreasePencilFillOpacity)), selection_field: None,
        });
        let graph = GeometryNodeGraph { nodes, output_node: "final".into() };
        let gp: GeoGreasePencil = match graph
            .eval_node("final", &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
            .unwrap()
        {
            GeoValue::GreasePencil(gp) => gp,
            other => panic!("expected GreasePencil {other:?}"),
        };
        let s = &gp.strokes[0];
        assert!(s.colors.iter().all(|c| *c == [1.0, 0.0, 0.0, 0.3]), "stroke color round-trip: {:?}", s.colors);
        assert_eq!(s.opacity, 0.4, "stroke opacity set");
        assert!(s.softness.iter().all(|v| *v == 0.4), "softness read from GP opacity: {:?}", s.softness);
        assert_eq!(s.fill_color, [0.0, 1.0, 0.0, 1.0], "fill color round-trip");
        assert_eq!(s.fill_opacity, 0.25, "fill opacity round-trip");
    }

    #[test]
    fn grease_pencil_geo_nodes_d6_work() {
        fn ins(nodes: &mut BTreeMap<String, GeoNodeKind>, id: &str, kind: GeoNodeKind) {
            nodes.insert(id.into(), kind);
        }
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        ins(&mut nodes, "line", GeoNodeKind::LineCurve {
            points: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]],
        });
        ins(&mut nodes, "gp", GeoNodeKind::CurvesToGreasePencil { curve: "line".into() });
        ins(&mut nodes, "fillid", GeoNodeKind::SetGreasePencilFillId {
            grease_pencil: "gp".into(),
            fill_id_field: Box::new(FieldExpr::Const { value: 5.0 }),
            selection_field: None,
        });
        ins(&mut nodes, "drawt", GeoNodeKind::SetGreasePencilDrawTime {
            grease_pencil: "fillid".into(),
            draw_time_field: Box::new(FieldExpr::Index),
            selection_field: None,
        });
        ins(&mut nodes, "hidden", GeoNodeKind::SetGreasePencilStrokeVisibility {
            grease_pencil: "drawt".into(),
            visibility_field: Box::new(FieldExpr::Const { value: 0.0 }),
            selection_field: None,
        });
        ins(&mut nodes, "merged", GeoNodeKind::MergeLayers {
            first: "hidden".into(),
            second: "gp".into(),
        });
        ins(&mut nodes, "layered", GeoNodeKind::NamedLayerSelection {
            grease_pencil: "merged".into(),
            layer_name: "".into(),
        });
        ins(&mut nodes, "matinfo", GeoNodeKind::GreasePencilMaterialInfo { material_index: 3 });
        ins(&mut nodes, "allcurves", GeoNodeKind::GreasePencilToCurves {
            grease_pencil: "layered".into(),
            stroke_index: 0,
            all_strokes: true,
        });
        let graph = GeometryNodeGraph { nodes, output_node: "layered".into() };
        let eval_gp = |id: &str| -> GeoGreasePencil {
            match graph
                .eval_node(id, &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
                .unwrap()
            {
                GeoValue::GreasePencil(gp) => gp,
                other => panic!("expected GreasePencil for {id}, got {:?}", std::mem::discriminant(&other)),
            }
        };
        let fillid = eval_gp("fillid");
        assert_eq!(fillid.strokes[0].fill_id, 5);
        let drawt = eval_gp("drawt");
        assert_eq!(drawt.strokes[0].draw_times, vec![0.0, 1.0, 2.0]);
        let hidden = eval_gp("hidden");
        assert!(!hidden.strokes[0].visible);
        let layered = eval_gp("layered");
        assert_eq!(layered.strokes.len(), 2, "merged layers keep both strokes");
        match graph
            .eval_node("matinfo", &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
            .unwrap()
        {
            GeoValue::Str(s) => assert_eq!(s, "material:3"),
            other => panic!("expected Str, got {:?}", std::mem::discriminant(&other)),
        }
        match graph
            .eval_node("allcurves", &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
            .unwrap()
        {
            GeoValue::Curve(pts) => assert_eq!(pts.len(), 6, "all strokes concatenated"),
            other => panic!("expected Curve, got {:?}", std::mem::discriminant(&other)),
        }
    }

    #[test]
    fn grease_pencil_external_graph_roundtrips_radius_and_attributes() {
        let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
        nodes.insert("in_gp".into(), GeoNodeKind::ExternalGreasePencil { input_key: "input".into() });
        nodes.insert("to_curve".into(), GeoNodeKind::GreasePencilToAttributedCurves { grease_pencil: "in_gp".into(), all_strokes: true });
        nodes.insert("set_rad".into(), GeoNodeKind::SetCurveRadius {
            curve: "to_curve".into(),
            field: Box::new(FieldExpr::Const { value: 0.12 }),
        });
        nodes.insert("out_gp".into(), GeoNodeKind::CurvesToGreasePencil { curve: "set_rad".into() });
        let graph = GeometryNodeGraph { nodes, output_node: "out_gp".into() };

        let mut s = GeoGpStroke::new(vec![Vec3::ZERO, Vec3::X]);
        s.colors = vec![[0.3, 0.8, 1.0, 1.0]; 2];
        s.layer = "gn_layer".into();
        s.cyclic = true;
        let mut ext = BTreeMap::new();
        ext.insert("input".into(), GeoGreasePencil { strokes: vec![s], depth_order_3d: true });

        let out = graph.evaluate_gp_with_inputs(&BTreeMap::new(), &ext, 0.0).unwrap();
        assert!(out.depth_order_3d);
        assert_eq!(out.strokes.len(), 1);
        assert_eq!(out.strokes[0].layer, "gn_layer");
        assert!(out.strokes[0].cyclic);
        assert_eq!(out.strokes[0].pressures, vec![0.12, 0.12]);
        assert_eq!(out.strokes[0].colors[0], [0.3, 0.8, 1.0, 1.0]);
    }
