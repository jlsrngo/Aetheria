    use super::super::*;
    use crate::core::math::Vec3;
    use std::collections::{BTreeMap, BTreeSet};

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
                profile_curve: None,
                taper_curve: None,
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
        let uxs = super::super::geometry_set_ops::evaluate_on_domain(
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

