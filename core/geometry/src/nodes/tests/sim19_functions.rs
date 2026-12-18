use super::super::*;
use std::collections::{BTreeMap, BTreeSet};

fn eval(g: &GeometryNodeGraph, id: &str) -> GeoValue {
    g.eval_node(id, &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
        .unwrap()
}

fn graph(nodes: Vec<(&str, GeoNodeKind)>, output: &str) -> GeometryNodeGraph {
    GeometryNodeGraph {
        nodes: nodes.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
        output_node: output.to_string(),
    }
}

fn float_of(v: GeoValue) -> f64 {
    match v {
        GeoValue::Float(f) => f,
        other => panic!("expected Float, got {:?}", std::mem::discriminant(&other)),
    }
}

fn str_of(v: GeoValue) -> String {
    match v {
        GeoValue::Str(s) => s,
        other => panic!("expected Str, got {:?}", std::mem::discriminant(&other)),
    }
}

#[test]
fn kmot_sim19_field_function_nodes() {
    let ctx = FieldContext { index: 3, count: 10, ..Default::default() };
    let c = |v: f64| Box::new(FieldExpr::Const { value: v });
    // BooleanMath
    let f = FieldExpr::BooleanMath { a: c(1.0), b: Some(c(0.0)), operation: "xor".into() };
    assert_eq!(f.eval(&ctx), 1.0);
    let f = FieldExpr::BooleanMath { a: c(1.0), b: Some(c(0.0)), operation: "and".into() };
    assert_eq!(f.eval(&ctx), 0.0);
    let f = FieldExpr::BooleanMath { a: c(0.0), b: None, operation: "not".into() };
    assert_eq!(f.eval(&ctx), 1.0);
    // Compare
    let f = FieldExpr::Compare { a: c(2.0), b: c(2.0), operation: "equal".into(), epsilon: 0.0 };
    assert_eq!(f.eval(&ctx), 1.0);
    let f = FieldExpr::Compare { a: c(2.0), b: c(3.0), operation: "less_than".into(), epsilon: 0.0 };
    assert_eq!(f.eval(&ctx), 1.0);
    // IntegerMath
    let f = FieldExpr::IntegerMath { a: c(7.9), b: Some(c(2.0)), operation: "divide".into() };
    assert_eq!(f.eval(&ctx), 4.0);
    let f = FieldExpr::IntegerMath { a: c(-5.0), b: None, operation: "absolute".into() };
    assert_eq!(f.eval(&ctx), 5.0);
    // BitMath
    let f = FieldExpr::BitMath { a: c(12.0), b: Some(c(10.0)), operation: "and".into() };
    assert_eq!(f.eval(&ctx), 8.0);
    let f = FieldExpr::BitMath { a: c(1.0), b: Some(c(4.0)), operation: "shift_left".into() };
    assert_eq!(f.eval(&ctx), 16.0);
    // FloatToInteger
    let f = FieldExpr::FloatToInteger { inner: c(2.7), mode: "floor".into() };
    assert_eq!(f.eval(&ctx), 2.0);
    // MapRange clamped: value 15 in [0,10] -> clamped to max 100.
    let f = FieldExpr::MapRange { value: c(15.0), from_min: 0.0, from_max: 10.0, to_min: 0.0, to_max: 100.0, clamp_result: true };
    assert_eq!(f.eval(&ctx), 100.0);
    let f = FieldExpr::MapRange { value: c(15.0), from_min: 0.0, from_max: 10.0, to_min: 0.0, to_max: 100.0, clamp_result: false };
    assert_eq!(f.eval(&ctx), 150.0);
    // HashValue deterministic in [0,1).
    let f = FieldExpr::HashValue { value: c(42.0), seed_offset: 7 };
    let h1 = f.eval(&ctx);
    assert_eq!(h1, f.eval(&ctx));
    assert!((0.0..1.0).contains(&h1));
    // Voronoi F1: finite, >= 0, origin-ish near a feature varies with position.
    let f = FieldExpr::VoronoiF1 { scale: 1.0, seed_offset: 0 };
    let v0 = f.eval(&ctx);
    assert!(v0.is_finite() && v0 >= 0.0);
    let ctx2 = FieldContext { pos: crate::core::math::Vec3::new(0.5, 0.5, 0.5), ..ctx.clone() };
    assert_ne!(v0, f.eval(&ctx2));
    // ColorRamp / Checker / WhiteNoise.
    let ramp = ColorFieldExpr::ColorRamp {
        value: c(0.5),
        stops: vec![[0.0, 0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0, 1.0, 1.0]],
    };
    assert_eq!(ramp.eval_color(&ctx), [0.5, 0.5, 0.5, 1.0]);
    let checker = ColorFieldExpr::Checker {
        vector: Box::new(VectorFieldExpr::ConstVec { value: [0.1, 0.1, 0.1] }),
        scale: 5.0,
        color1: [1.0, 0.0, 0.0, 1.0],
        color2: [0.0, 0.0, 1.0, 1.0],
    };
    // floor(0.5)=0 each -> parity even -> color1.
    assert_eq!(checker.eval_color(&ctx), [1.0, 0.0, 0.0, 1.0]);
    let noise = ColorFieldExpr::WhiteNoise { seed_offset: 3 };
    let n1 = noise.eval_color(&ctx);
    assert_eq!(n1, noise.eval_color(&ctx));
    assert!(n1[..3].iter().all(|v| (0.0..1.0).contains(v)));
    // AlignRotationToVector: Z axis aligned to +X target.
    let rot = RotationFieldExpr::AlignRotationToVector {
        inner: Box::new(RotationFieldExpr::ConstRotation { value: [1.0, 0.0, 0.0, 0.0] }),
        vector: Box::new(VectorFieldExpr::ConstVec { value: [1.0, 0.0, 0.0] }),
        axis: 2,
    };
    let q = rot.eval_rotation(&ctx);
    let rotated = crate::nodes::rotation_field::quat_rotate_vec(q, crate::core::math::Vec3::Z);
    assert!((rotated.x - 1.0).abs() < 1e-9 && rotated.y.abs() < 1e-9 && rotated.z.abs() < 1e-9, "Z->X align: {rotated:?}");
}

#[test]
fn kmot_sim19_matrix_nodes() {
    let g = graph(
        vec![
            (
                "m",
                GeoNodeKind::CombineMatrix {
                    translate: [1.0, 2.0, 3.0],
                    rotate_deg: [0.0; 3],
                    scale: [2.0, 2.0, 2.0],
                },
            ),
            ("tp", GeoNodeKind::MatrixTransformPoint { matrix: "m".into(), point: [1.0, 1.0, 1.0] }),
            ("det", GeoNodeKind::MatrixDeterminant { input: "m".into() }),
            ("inv", GeoNodeKind::MatrixInvert { input: "m".into() }),
            ("prod", GeoNodeKind::MatrixMultiply { a: "m".into(), b: "inv".into() }),
            ("tr", GeoNodeKind::MatrixTranspose { input: "m".into() }),
            ("proj", GeoNodeKind::MatrixProjectPoint { matrix: "m".into(), point: [1.0, 5.0, 3.0] }),
        ],
        "tp",
    );
    // T * S applied to (1,1,1): scale -> (2,2,2), translate -> (3,4,5).
    match eval(&g, "tp") {
        GeoValue::Curve(p) => {
            assert_eq!(p.len(), 1);
            assert!((p[0].x - 3.0).abs() < 1e-9 && (p[0].y - 4.0).abs() < 1e-9 && (p[0].z - 5.0).abs() < 1e-9);
        }
        other => panic!("expected Curve {:?}", std::mem::discriminant(&other)),
    }
    // Determinant of diag(2,2,2,1) = 8.
    assert!((float_of(eval(&g, "det")) - 8.0).abs() < 1e-9);
    // m * m^-1 = identity: transform of (1,2,3) unchanged.
    let g2 = graph(
        vec![
            (
                "m",
                GeoNodeKind::CombineMatrix {
                    translate: [1.0, 2.0, 3.0],
                    rotate_deg: [0.0, 0.0, 90.0],
                    scale: [2.0, 1.0, 1.0],
                },
            ),
            ("inv", GeoNodeKind::MatrixInvert { input: "m".into() }),
            ("prod", GeoNodeKind::MatrixMultiply { a: "m".into(), b: "inv".into() }),
            ("tp", GeoNodeKind::MatrixTransformPoint { matrix: "prod".into(), point: [1.0, 2.0, 3.0] }),
        ],
        "tp",
    );
    match eval(&g2, "tp") {
        GeoValue::Curve(p) => assert!((p[0] - crate::core::math::Vec3::new(1.0, 2.0, 3.0)).len() < 1e-9, "identity product: {:?}", p[0]),
        other => panic!("expected Curve {:?}", std::mem::discriminant(&other)),
    }
    // ProjectPoint onto plane z=3 (matrix origin (1,2,3), normal +Z after scale/translate only):
    // point (1,5,3) already on plane (z=3) -> unchanged.
    match eval(&g, "proj") {
        GeoValue::Curve(p) => assert!((p[0].z - 3.0).abs() < 1e-9 && (p[0].y - 5.0).abs() < 1e-9),
        other => panic!("expected Curve {:?}", std::mem::discriminant(&other)),
    }
    // Singular matrix invert errors.
    let g3 = graph(
        vec![
            (
                "m",
                GeoNodeKind::CombineMatrix {
                    translate: [0.0; 3],
                    rotate_deg: [0.0; 3],
                    scale: [0.0, 1.0, 1.0],
                },
            ),
            ("inv", GeoNodeKind::MatrixInvert { input: "m".into() }),
        ],
        "inv",
    );
    assert!(g3.evaluate_mesh(&BTreeMap::new()).is_err());
}

#[test]
fn kmot_sim19_string_list_bundle_nodes() {
    let g = graph(
        vec![
            ("s", GeoNodeKind::InputString { value: "Hello, World".into() }),
            ("len", GeoNodeKind::StringLength { input: "s".into() }),
            ("find", GeoNodeKind::StringFind { input: "s".into(), pattern: "World".into() }),
            ("rev", GeoNodeKind::StringReverse { input: "s".into() }),
            ("lower", GeoNodeKind::StringSetCase { input: "s".into(), mode: "lower".into() }),
            ("slice", GeoNodeKind::StringSlice { input: "s".into(), start: 0, end: 5 }),
            ("split", GeoNodeKind::StringSplit { input: "s".into(), delimiter: ", ".into() }),
            ("joined", GeoNodeKind::StringJoin { input: "split".into(), delimiter: "-".into() }),
            ("joined_scalar", GeoNodeKind::StringJoin { input: "s".into(), delimiter: "-".into() }),
            ("match", GeoNodeKind::StringMatch { input: "s".into(), pattern: "Hello*".into() }),
            ("repl", GeoNodeKind::StringReplace { input: "s".into(), from: "World".into(), to: "GeoNodes".into() }),
            ("fmt", GeoNodeKind::StringFormat { template: "len={}".into(), value_input: "len".into() }),
            ("num", GeoNodeKind::StringToValue { input: "len".into() }),
            ("vts", GeoNodeKind::ValueToString { input: "len".into() }),
            ("nl", GeoNodeKind::SpecialCharacters { char_kind: "newline".into() }),
            ("curves", GeoNodeKind::StringToCurves {
                input: "slice".into(),
                size: 0.5,
                align_x: String::new(),
                character_spacing: 1.0,
                word_spacing: 1.0,
                line_spacing: 1.0,
            }),
        ],
        "len",
    );
    assert_eq!(float_of(eval(&g, "len")), 12.0);
    assert_eq!(float_of(eval(&g, "find")), 7.0);
    assert_eq!(str_of(eval(&g, "rev")), "dlroW ,olleH");
    assert_eq!(str_of(eval(&g, "lower")), "hello, world");
    assert_eq!(str_of(eval(&g, "slice")), "Hello");
    assert_eq!(float_of(eval(&g, "match")), 1.0);
    assert_eq!(str_of(eval(&g, "repl")), "Hello, GeoNodes");
    assert_eq!(str_of(eval(&g, "fmt")), "len=12");
    assert_eq!(float_of(eval(&g, "num")), 12.0);
    assert_eq!(str_of(eval(&g, "vts")), "12");
    assert_eq!(str_of(eval(&g, "nl")), "\n");
    match eval(&g, "split") {
        GeoValue::List(l) => {
            assert_eq!(l.len(), 2);
            assert!(matches!(&l[1], GeoValue::Str(s) if s == "World"));
        }
        other => panic!("expected List {:?}", std::mem::discriminant(&other)),
    }
    // StringJoin: inverse of StringSplit over the list; scalar passes through.
    assert_eq!(str_of(eval(&g, "joined")), "Hello-World");
    assert_eq!(str_of(eval(&g, "joined_scalar")), "Hello, World");
    match eval(&g, "curves") {
        GeoValue::AttributedCurve { points, attributes, .. } => {
            assert!(points.len() > 15, "F39: real multi-point glyph outlines expected, got {}", points.len());
            let offs = match &attributes.get("spline_offsets").unwrap().storage {
                crate::core::attributes::AttributeStorage::Int(v) => v.clone(),
                other => panic!("expected Int spline_offsets, got {other:?}"),
            };
            assert!(offs.len() >= 5, "Hello has >= 5 closed glyph contours: {offs:?}");
            let max_x = points.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max);
            assert!(max_x > 1.0, "em=0.5 Hello spans width > 1.0 (got {max_x})");
        }
        other => panic!("expected AttributedCurve {:?}", std::mem::discriminant(&other)),
    }

    // F38 + F39: StringToCurves ("AO") -> FillCurve (produces real holes in A & O),
    // and JoinGeometry preserves loose_edges + named attributes + uv_layers.
    let g_text_fill = graph(
        vec![
            ("txt", GeoNodeKind::InputString { value: "AO".into() }),
            ("tc", GeoNodeKind::StringToCurves {
                input: "txt".into(),
                size: 2.0,
                align_x: "center".into(),
                character_spacing: 1.0,
                word_spacing: 1.0,
                line_spacing: 1.0,
            }),
            ("filled", GeoNodeKind::FillCurve { curve: "tc".into() }),
            ("line", GeoNodeKind::MeshPrimitiveLine {
                start: [0.0, 0.0, 0.0],
                end: [1.0, 0.0, 0.0],
                count: 3,
            }),
            ("joined", GeoNodeKind::JoinGeometry { inputs: vec!["filled".into(), "line".into()] }),
        ],
        "joined",
    );
    match eval(&g_text_fill, "joined") {
        GeoValue::Mesh(m) | GeoValue::Attributed { mesh: m, .. } => {
            assert!(!m.faces.is_empty(), "F39->F37 filled glyph triangles");
            assert_eq!(m.loose_edges.len(), 2, "F38 JoinGeometry preserves loose_edges");
        }
        other => panic!("expected Mesh, got {:?}", std::mem::discriminant(&other)),
    }
    // List ops.
    let g2 = graph(
        vec![
            ("box", GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 }),
            ("lst", GeoNodeKind::FieldToList { mesh: "box".into(), field: Box::new(FieldExpr::PosX) }),
            ("llen", GeoNodeKind::ListLength { input: "lst".into() }),
            ("sorted", GeoNodeKind::SortList { input: "lst".into(), descending: true }),
            ("filt", GeoNodeKind::FilterList { input: "lst".into() }),
            ("stl", GeoNodeKind::StoreBundleItem {
                bundle: "empty_src".into(),
                item: "count".into(),
                value_input: "llen".into(),
            }),
            ("empty_src", GeoNodeKind::ClosureToList { input: "lst".into() }),
            ("got", GeoNodeKind::GetBundleItem { bundle: "stl".into(), item: "count".into() }),
        ],
        "llen",
    );
    assert_eq!(float_of(eval(&g2, "llen")), 8.0);
    match eval(&g2, "sorted") {
        GeoValue::List(l) => {
            let xs: Vec<f64> = l.iter().filter_map(|v| match v { GeoValue::Float(f) => Some(*f), _ => None }).collect();
            assert!(xs.windows(2).all(|w| w[0] >= w[1]), "descending sorted: {xs:?}");
            assert_eq!(xs.len(), 8);
        }
        other => panic!("expected List {:?}", std::mem::discriminant(&other)),
    }
    // FilterList keeps PosX>0.5 entries: cube verts x=+1 (4 of 8).
    match eval(&g2, "filt") {
        GeoValue::List(l) => assert_eq!(l.len(), 4),
        other => panic!("expected List {:?}", std::mem::discriminant(&other)),
    }
    assert_eq!(float_of(eval(&g2, "got")), 8.0);

    // Batch 5 parity checks: MapRangeMode (stepped/smoothstep/smootherstep),
    // NoiseTexture FBM/4D, multi-spline CurveToMesh with SetCurveRadius + SetCurveTilt,
    // RotateInstances XYZ, and DeleteGeometry attribute + loose_edge preservation.
    let ctx = FieldContext {
        pos: crate::core::math::Vec3::new(0.25, 0.5, 0.75),
        seed: 7,
        ..Default::default()
    };
    let f_step = FieldExpr::MapRangeMode {
        value: Box::new(FieldExpr::Const { value: 0.6 }),
        from_min: 0.0,
        from_max: 1.0,
        to_min: 0.0,
        to_max: 10.0,
        interpolation_type: "stepped".into(),
        steps: 4.0,
        clamp_result: true,
    };
    assert!((f_step.eval(&ctx) - 5.0).abs() < 1e-12);
    let f_sm = FieldExpr::MapRangeMode {
        value: Box::new(FieldExpr::Const { value: 0.25 }),
        from_min: 0.0,
        from_max: 1.0,
        to_min: 0.0,
        to_max: 1.0,
        interpolation_type: "smootherstep".into(),
        steps: 1.0,
        clamp_result: true,
    };
    assert!(f_sm.eval(&ctx) < 0.25);
    let f_nt0 = FieldExpr::NoiseTexture {
        scale: 2.0,
        detail: 3.5,
        roughness: 0.6,
        lacunarity: 2.0,
        w: 0.0,
        seed_offset: 1,
    };
    let f_nt1 = FieldExpr::NoiseTexture {
        scale: 2.0,
        detail: 3.5,
        roughness: 0.6,
        lacunarity: 2.0,
        w: 1.25,
        seed_offset: 1,
    };
    assert_ne!(f_nt0.eval(&ctx), f_nt1.eval(&ctx));

    let g5 = graph(
        vec![
            ("l1", GeoNodeKind::LineCurve { points: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]] }),
            ("l2", GeoNodeKind::LineCurve { points: vec![[0.0, 2.0, 0.0], [2.0, 2.0, 0.0]] }),
            ("jg", GeoNodeKind::JoinGeometry { inputs: vec!["l1".into(), "l2".into()] }),
            ("rad", GeoNodeKind::SetCurveRadius { curve: "jg".into(), field: Box::new(FieldExpr::Const { value: 0.25 }) }),
            ("tilt", GeoNodeKind::SetCurveTilt { curve: "rad".into(), tilt_field: Box::new(FieldExpr::Const { value: 0.5 }) }),
            ("c2m", GeoNodeKind::CurveToMesh { curve: "tilt".into(), radius: 1.0, tip_scale: 1.0, radial_segs: 6, profile_curve: None, taper_curve: None }),
            ("box", GeoNodeKind::Cube { sx: 2.0, sy: 1.0, sz: 0.5 }),
            ("inst", GeoNodeKind::GeometryToInstance { geometry: "box".into() }),
            ("rotx", GeoNodeKind::RotateInstances { instances: "inst".into(), rotation_deg: [90.0, 0.0, 0.0], local_space: true }),
            ("st", GeoNodeKind::StoreNamedAttribute {
                input: "box".into(),
                name: "tagw".into(),
                domain: "point".into(),
                value_field: Box::new(FieldExpr::Const { value: 3.0 }),
            }),
            ("del", GeoNodeKind::DeleteGeometry {
                input: "st".into(),
                selection_field: Box::new(FieldExpr::Const { value: 0.0 }),
                invert: false,
            }),
        ],
        "c2m",
    );
    let m_c2m = match eval(&g5, "c2m") {
        GeoValue::Mesh(m) => m,
        other => panic!("expected Mesh {other:?}"),
    };
    assert!(m_c2m.faces.len() >= 12 && m_c2m.aabb().size().z < 0.7, "SetCurveRadius 0.25 scaled sweep");
    let m_rotx = match GeometryNodeGraph::coerce_to_mesh(eval(&g5, "rotx")) {
        Ok(m) => m,
        Err(e) => panic!("{e}"),
    };
    assert!(m_rotx.aabb().size().z > 0.9, "RotateInstances X=90 rotated Y extent into Z");
    let m_del = match eval(&g5, "del") {
        GeoValue::Mesh(m) => m,
        other => panic!("expected Mesh {other:?}"),
    };
    assert!(m_del.named_attributes.attributes.contains_key("tagw"), "DeleteGeometry must preserve named_attributes");
}
