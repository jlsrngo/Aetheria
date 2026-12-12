use super::super::*;
use crate::core::PolyMesh;
use std::collections::BTreeMap;

fn graph(nodes: Vec<(&str, GeoNodeKind)>, output: &str) -> GeometryNodeGraph {
    GeometryNodeGraph {
        nodes: nodes.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
        output_node: output.to_string(),
    }
}

fn cube(s: f64) -> GeoNodeKind {
    GeoNodeKind::Cube { sx: s, sy: s, sz: s }
}

#[test]
fn kmot_sim15_control_flow_and_context_nodes() {
    // MenuSwitch selects the second cube.
    let g = graph(
        vec![
            ("a", cube(1.0)),
            ("b", cube(2.0)),
            ("sel", GeoNodeKind::MenuSwitch { inputs: vec!["a".into(), "b".into()], menu_index: 1 }),
        ],
        "sel",
    );
    let m = g.evaluate_mesh(&BTreeMap::new()).unwrap();
    let max_x = m.verts.iter().map(|v| v.x).fold(f64::NEG_INFINITY, f64::max);
    assert!((max_x - 1.0).abs() < 1e-9, "menu switch picked 2-size cube: {max_x}");
    // IndexSwitch out-of-range is a [CHECK] error.
    let g2 = graph(
        vec![
            ("a", cube(1.0)),
            ("sel", GeoNodeKind::IndexSwitch { inputs: vec!["a".into()], index: 5 }),
        ],
        "sel",
    );
    assert!(g2.evaluate_mesh(&BTreeMap::new()).unwrap_err().contains("[CHECK]"));
    // Viewer passthrough + evaluate_viewer preview.
    let g3 = graph(
        vec![
            ("a", cube(1.0)),
            ("view", GeoNodeKind::Viewer { input: "a".into() }),
        ],
        "view",
    );
    let mv = g3.evaluate_viewer("view", &BTreeMap::new()).unwrap();
    assert!(matches!(mv, GeoValue::Mesh(_)), "viewer returns mesh value");
    // Warning passthrough + collect.
    let g4 = graph(
        vec![
            ("a", cube(1.0)),
            ("warn", GeoNodeKind::Warning { input: "a".into(), message: "careful".into() }),
        ],
        "warn",
    );
    assert_eq!(g4.collect_warnings(), vec!["careful".to_string()]);
    assert!(g4.evaluate_mesh(&BTreeMap::new()).is_ok());
    // ObjectInfo passthrough of an external mesh; unknown key errors.
    let mut ext = BTreeMap::new();
    ext.insert("hero".to_string(), PolyMesh::new());
    let mut ext_mesh = crate::core::model::primitives::make_box(2.0, 2.0, 2.0, 1);
    ext.insert("hero".to_string(), ext_mesh.clone());
    let g5 = graph(vec![("oi", GeoNodeKind::ObjectInfo { object_key: "hero".into() })], "oi");
    let mo = g5.evaluate_mesh(&ext).unwrap();
    assert_eq!(mo.verts.len(), ext_mesh.verts.len());
    let g6 = graph(vec![("oi", GeoNodeKind::ObjectInfo { object_key: "nope".into() })], "oi");
    assert!(g6.evaluate_mesh(&ext).unwrap_err().contains("[CHECK]"));
    let _ = &mut ext_mesh;
}

#[test]
fn kmot_sim15_nested_node_group_and_scene_time() {
    // Subgraph: Transform("input", translate +x by 1).
    let sub = graph(
        vec![
            ("ext", GeoNodeKind::ExternalMesh { input_key: "input".into() }),
            (
                "t",
                GeoNodeKind::Transform {
                    input: "ext".into(),
                    translate: [1.0, 0.0, 0.0],
                    rotate_deg: [0.0; 3],
                    scale: [1.0; 3],
                },
            ),
        ],
        "t",
    );
    let g = graph(
        vec![
            ("base", cube(1.0)),
            (
                "grp",
                GeoNodeKind::NodeGroup {
                    subgraph: Box::new(sub),
                    input: "base".into(),
                },
            ),
        ],
        "grp",
    );
    let m = g.evaluate_mesh(&BTreeMap::new()).unwrap();
    let min_x = m.verts.iter().map(|v| v.x).fold(f64::INFINITY, f64::min);
    assert!((min_x - 0.5).abs() < 1e-9, "group translated cube by +1: min_x={min_x}");

    // SceneTime field drives SetPosition displacement along normals.
    let g2 = graph(
        vec![
            (
                "grid",
                GeoNodeKind::Grid {
                    size_x: 2.0,
                    size_y: 2.0,
                    verts_x: 3,
                    verts_y: 3,
                    thickness: 0.0,
                },
            ),
            (
                "disp",
                GeoNodeKind::SetPosition {
                    input: "grid".into(),
                    offset_field: Box::new(FieldExpr::Mul {
                        a: Box::new(FieldExpr::Const { value: 0.5 }),
                        b: Box::new(FieldExpr::SceneTime),
                    }),
                    selection_field: None,
                },
            ),
        ],
        "disp",
    );
    let m0 = g2.evaluate_mesh_with_time(&BTreeMap::new(), 0.0).unwrap();
    let m2 = g2.evaluate_mesh_with_time(&BTreeMap::new(), 2.0).unwrap();
    let z0 = m0.verts.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
    let z2 = m2.verts.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
    assert!(
        (z2 - z0 - 1.0).abs() < 0.05,
        "SceneTime*0.5 at t=2 must displace +1.0 along normal: z0={z0} z2={z2}"
    );
    // Direct FieldContext scene_time_s path also works outside graph scope.
    let ctx = FieldContext { scene_time_s: 3.5, ..Default::default() };
    assert_eq!(FieldExpr::SceneTime.eval(&ctx), 3.5);
}
