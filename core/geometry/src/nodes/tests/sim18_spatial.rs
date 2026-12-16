use super::super::*;
use crate::core::attributes::AttributeStorage;
use crate::core::math::Vec3;
use crate::core::PolyMesh;
use std::collections::{BTreeMap, BTreeSet};

fn eval(g: &GeometryNodeGraph, id: &str) -> GeoValue {
    g.eval_node(id, &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
        .unwrap()
}

fn mesh_of(v: GeoValue) -> PolyMesh {
    match v {
        GeoValue::Mesh(m) => m,
        GeoValue::Attributed { mesh, .. } => mesh,
        other => panic!("expected Mesh, got {:?}", std::mem::discriminant(&other)),
    }
}

fn graph(nodes: Vec<(&str, GeoNodeKind)>, output: &str) -> GeometryNodeGraph {
    GeometryNodeGraph {
        nodes: nodes.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
        output_node: output.to_string(),
    }
}

fn cube_node() -> GeoNodeKind {
    GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 }
}

#[test]
fn kmot_sim18_raycast_proximity_nearest() {
    let g = graph(
        vec![
            ("box", cube_node()),
            (
                "hit",
                GeoNodeKind::Raycast {
                    mesh: "box".into(),
                    origin: [-5.0, 0.0, 0.0],
                    direction: [1.0, 0.0, 0.0],
                    max_distance: 100.0,
                },
            ),
            (
                "miss",
                GeoNodeKind::Raycast {
                    mesh: "box".into(),
                    origin: [-5.0, 5.0, 0.0],
                    direction: [1.0, 0.0, 0.0],
                    max_distance: 100.0,
                },
            ),
            (
                "prox",
                GeoNodeKind::GeometryProximity { mesh: "box".into(), target: "box".into() },
            ),
        ],
        "hit",
    );
    match eval(&g, "hit") {
        GeoValue::Bundle(b) => {
            assert!(matches!(b["hit"], GeoValue::Float(x) if x == 1.0));
            // Box spans x in [-1,1]; from x=-5 distance to entry face = 4.
            match &b["distance"] {
                GeoValue::Float(d) => assert!((*d - 4.0).abs() < 1e-9, "ray distance {d}"),
                other => panic!("distance {other:?}"),
            }
        }
        other => panic!("expected Bundle, got {:?}", std::mem::discriminant(&other)),
    }
    match eval(&g, "miss") {
        GeoValue::Bundle(b) => assert!(matches!(b["hit"], GeoValue::Float(x) if x == 0.0)),
        other => panic!("expected Bundle, got {:?}", std::mem::discriminant(&other)),
    }
    // Proximity of a surface point to the same surface: distance 0.
    match eval(&g, "prox") {
        GeoValue::Attributed { attributes, .. } => {
            let d = attributes.get("distance").expect("distance attr");
            match &d.storage {
                AttributeStorage::Float(v) => {
                    assert!(v.iter().all(|x| *x < 1e-9), "self-distance zero: {v:?}")
                }
                other => panic!("distance storage {other:?}"),
            }
        }
        other => panic!("expected Attributed, got {:?}", std::mem::discriminant(&other)),
    }
    // Direct helpers.
    let m = mesh_of(eval(&g, "box"));
    let hit = spatial::raycast_mesh(&m, Vec3::new(5.0, 0.0, 0.0), Vec3::new(-1.0, 0.0, 0.0), 100.0).unwrap();
    assert!((hit.0 - 4.0).abs() < 1e-9 && (hit.1.x - 1.0).abs() < 1e-9);
    assert_eq!(spatial::nearest_vertex_index(&m, Vec3::new(10.0, 10.0, 10.0)), spatial::nearest_vertex_index(&m, Vec3::new(1.0, 1.0, 1.0)));
}

#[test]
fn kmot_sim18_stats_domain_sort_capture() {
    let idx_field = Some(Box::new(FieldExpr::Index));
    let g = graph(
        vec![
            ("box", cube_node()),
            ("acc", GeoNodeKind::AccumulateField { mesh: "box".into(), field: Box::new(FieldExpr::Const { value: 1.0 }) }),
            ("var", GeoNodeKind::FieldVariance { mesh: "box".into(), field: Box::new(FieldExpr::Index) }),
            ("dom_pt", GeoNodeKind::DomainSize { mesh: "box".into(), domain: "point".into() }),
            ("dom_face", GeoNodeKind::DomainSize { mesh: "box".into(), domain: "face".into() }),
            ("names", GeoNodeKind::GetAttributeNames { mesh: "acc".into() }),
            ("stat", GeoNodeKind::AttributeStatistic { mesh: "acc".into(), attribute: "accumulate".into(), statistic: "max".into() }),
            ("sorted", GeoNodeKind::SortElements { mesh: "box".into(), field: Box::new(FieldExpr::PosX), descending: true }),
            (
                "cap",
                GeoNodeKind::CaptureAttribute {
                    mesh: "box".into(),
                    field: Box::new(FieldExpr::Const { value: 2.5 }),
                    domain: "point".into(),
                    name: "cap".into(),
                },
            ),
        ],
        "acc",
    );
    // Accumulate of constant 1 over 8 verts: last = 8.
    match eval(&g, "acc") {
        GeoValue::Attributed { attributes, .. } => match &attributes.get("accumulate").unwrap().storage {
            AttributeStorage::Float(v) => {
                assert_eq!(v.len(), 8);
                assert_eq!(*v.last().unwrap(), 8.0);
            }
            other => panic!("accumulate storage {other:?}"),
        },
        other => panic!("expected Attributed {:?} ", std::mem::discriminant(&other)),
    }
    // Variance of index 0..8 population = var(0..7) = 5.25.
    match eval(&g, "var") {
        GeoValue::Float(f) => assert!((f - 5.25).abs() < 1e-9, "variance {f}"),
        other => panic!("expected Float {other:?}"),
    }
    assert!(matches!(eval(&g, "dom_pt"), GeoValue::Float(x) if x == 8.0));
    assert!(matches!(eval(&g, "dom_face"), GeoValue::Float(x) if x == 6.0));
    match eval(&g, "names") {
        GeoValue::Bundle(b) => assert!(b.contains_key("accumulate"), "names {b:?}"),
        other => panic!("expected Bundle {other:?}"),
    }
    assert!(matches!(eval(&g, "stat"), GeoValue::Float(x) if x == 8.0));
    // Sort descending by x: first vertex has max x (=1 for cube before sort? verts order preserved set).
    let sorted = mesh_of(eval(&g, "sorted"));
    assert_eq!(sorted.verts.len(), 8);
    assert!((sorted.verts[0].x - 1.0).abs() < 1e-12, "descending first x {:?}", sorted.verts[0]);
    assert!((sorted.verts[7].x + 1.0).abs() < 1e-12);
    // Capture stores constant attribute.
    match eval(&g, "cap") {
        GeoValue::Attributed { attributes, .. } => match &attributes.get("cap").unwrap().storage {
            AttributeStorage::Float(v) => assert!(v.iter().all(|x| *x == 2.5)),
            other => panic!("cap storage {other:?}"),
        },
        other => panic!("expected Attributed {other:?}"),
    }
    let _ = idx_field;
}

#[test]
fn kmot_sim18_instances_and_mesh_ops() {
    let g = graph(
        vec![
            ("box", cube_node()),
            ("inst", GeoNodeKind::SplitToInstances { mesh: "box".into(), selection_field: None }),
            ("moved", GeoNodeKind::SetInstanceTransform {
                instances: "inst".into(),
                translate: [1.0, 0.0, 0.0],
                rotate_yaw_deg: 0.0,
                scale: [2.0, 1.0, 1.0],
            }),
            ("pts", GeoNodeKind::InstancesToPoints { instances: "moved".into() }),
            ("bb", GeoNodeKind::BoundingBox { mesh: "box".into() }),
            ("tri", GeoNodeKind::Triangulate { mesh: "box".into() }),
            ("flip", GeoNodeKind::FlipFaces { mesh: "box".into() }),
            ("scaled", GeoNodeKind::ScaleElements { mesh: "box".into(), scale: 2.0 }),
            ("dup", GeoNodeKind::DuplicateElements { mesh: "box".into(), copies: 1, offset: [5.0, 0.0, 0.0] }),
            ("sep", GeoNodeKind::SeparateGeometry { mesh: "box".into(), selection_field: Box::new(FieldExpr::Const { value: 1.0 }) }),
            ("mat", GeoNodeKind::MaterialReplace { mesh: "box".into(), from_index: 0, to_index: 3 }),
        ],
        "inst",
    );
    let base = mesh_of(eval(&g, "box"));
    match eval(&g, "inst") {
        GeoValue::Instances(list) => {
            assert_eq!(list.len(), base.faces.len(), "one instance per face");
            for inst in &list {
                assert!(inst.mesh.verts.len() >= 3 && inst.scale.x == 1.0);
            }
        }
        other => panic!("expected Instances {:?}", std::mem::discriminant(&other)),
    }
    match eval(&g, "pts") {
        GeoValue::Points(p) => assert_eq!(p.len(), base.faces.len()),
        other => panic!("expected Points {:?}", std::mem::discriminant(&other)),
    }
    let bb = mesh_of(eval(&g, "bb"));
    let (mut mn, mut mx) = (Vec3::splat(f64::INFINITY), Vec3::splat(f64::NEG_INFINITY));
    for v in &bb.verts {
        mn = mn.min(*v);
        mx = mx.max(*v);
    }
    assert!((mn.x + 1.0).abs() < 1e-9 && (mx.x - 1.0).abs() < 1e-9, "bbox spans box: {mn:?}..{mx:?}");
    let tri = mesh_of(eval(&g, "tri"));
    assert!(tri.faces.iter().all(|f| f.verts.len() == 3));
    assert_eq!(tri.faces.len(), 12);
    let flip = mesh_of(eval(&g, "flip"));
    assert_eq!(flip.faces.len(), base.faces.len());
    assert_ne!(flip.faces[0].verts, base.faces[0].verts);
    let scaled = mesh_of(eval(&g, "scaled"));
    assert!((scaled.verts[0].x.abs() - 2.0).abs() < 1e-9 || scaled.verts.iter().all(|v| v.x.abs() <= 2.0 + 1e-9));
    assert!(scaled.verts.iter().all(|v| v.x.abs() <= 2.0 + 1e-9));
    let dup = mesh_of(eval(&g, "dup"));
    assert_eq!(dup.verts.len(), base.verts.len() * 2);
    match eval(&g, "sep") {
        GeoValue::Bundle(b) => {
            let sel = mesh_of(b["selection"].clone());
            let rest = mesh_of(b["rest"].clone());
            assert_eq!(sel.faces.len(), base.faces.len());
            assert_eq!(rest.faces.len(), 0);
        }
        other => panic!("expected Bundle {:?}", std::mem::discriminant(&other)),
    }
    let mat = mesh_of(eval(&g, "mat"));
    assert!(mat.faces.iter().all(|f| f.mat_id == 3));
}

#[test]
fn kmot_sim18_clusters_shortest_paths_and_hull() {
    // Two disjoint boxes (second translated via Transform in graph chain).
    let g = graph(
        vec![
            ("b1", cube_node()),
            (
                "b2raw",
                GeoNodeKind::Transform {
                    input: "b1".into(),
                    translate: [10.0, 0.0, 0.0],
                    rotate_deg: [0.0; 3],
                    scale: [1.0; 3],
                },
            ),
            ("both", GeoNodeKind::JoinGeometry { inputs: vec!["b1".into(), "b2raw".into()] }),
            ("cl", GeoNodeKind::ClusterByConnected { mesh: "both".into() }),
            ("paths", GeoNodeKind::ShortestEdgePaths { mesh: "both".into(), sources: vec![0] }),
            ("hull", GeoNodeKind::ConvexHull { mesh: "both".into() }),
        ],
        "cl",
    );
    match eval(&g, "cl") {
        GeoValue::Attributed { attributes, .. } => match &attributes.get("cluster_id").unwrap().storage {
            AttributeStorage::Int(v) => {
                let distinct: std::collections::HashSet<i64> = v.iter().copied().collect();
                assert_eq!(distinct.len(), 2, "two disjoint boxes = 2 clusters: {v:?}");
            }
            other => panic!("cluster storage {other:?}"),
        },
        other => panic!("expected Attributed {:?}", std::mem::discriminant(&other)),
    }
    match eval(&g, "paths") {
        GeoValue::Attributed { attributes, .. } => match &attributes.get("path_length").unwrap().storage {
            AttributeStorage::Float(v) => {
                assert_eq!(v[0], 0.0);
                // Second box unreachable: infinite distances there.
                assert!(v[8..].iter().any(|x| x.is_infinite()), "unreachable box inf: {v:?}");
                assert!(v[1..8].iter().all(|x| x.is_finite() && *x >= 0.0));
            }
            other => panic!("path storage {other:?}"),
        },
        other => panic!("expected Attributed {:?}", std::mem::discriminant(&other)),
    }
    // Hull of two unit-offset cubes spans x from -1 to 11, volume > 8.
    let hull = mesh_of(eval(&g, "hull"));
    let (mut mn, mut mx) = (Vec3::splat(f64::INFINITY), Vec3::splat(f64::NEG_INFINITY));
    for v in &hull.verts {
        mn = mn.min(*v);
        mx = mx.max(*v);
    }
    assert!((mn.x + 1.0).abs() < 1e-9 && (mx.x - 11.0).abs() < 1e-9, "hull span {mn:?}..{mx:?}");
    assert!(!hull.faces.is_empty());
    // Watertight-ish: every directed edge has a reverse counterpart.
    let mut edges = std::collections::HashSet::new();
    for f in &hull.faces {
        let k = f.verts.len();
        for i in 0..k {
            edges.insert((f.verts[i], f.verts[(i + 1) % k]));
        }
    }
    assert!(edges.iter().all(|&(a, b)| edges.contains(&(b, a))), "hull must be closed");
    // Octahedron hull volume = 4/3.
    let octa = vec![
        Vec3::new(1.0, 0.0, 0.0), Vec3::new(-1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, -1.0, 0.0),
        Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 0.0, -1.0),
    ];
    let hull2 = spatial::convex_hull_mesh(&octa).unwrap();
    let mut vol = 0.0f64;
    for f in &hull2.faces {
        let (a, b, c) = (hull2.verts[f.verts[0]], hull2.verts[f.verts[1]], hull2.verts[f.verts[2]]);
        vol += a.dot(b.cross(c)) / 6.0;
    }
    assert!((vol.abs() - 4.0 / 3.0).abs() < 1e-9, "octahedron hull volume {vol}");
}

#[test]
fn kmot_sim18_deform_curves_on_surface_projects_to_cube() {
    // Blender Deform Curves on Surface (scoped analogue: closest-point
    // projection): points above the cube snap onto its faces exactly.
    let line = GeoNodeKind::LineCurve {
        points: vec![[0.3, 0.2, 3.0], [-0.4, 0.1, 2.5], [2.0, 0.0, 0.5]],
    };
    let g = graph(
        vec![
            ("box", cube_node()),
            ("line", line.clone()),
            (
                "def",
                GeoNodeKind::DeformCurvesOnSurface { curve: "line".into(), surface: "box".into() },
            ),
        ],
        "def",
    );
    match eval(&g, "def") {
        GeoValue::Curve(p) => {
            assert_eq!(p.len(), 3);
            assert!((p[0] - Vec3::new(0.3, 0.2, 1.0)).len() < 1e-9, "top snap: {:?}", p[0]);
            assert!((p[1] - Vec3::new(-0.4, 0.1, 1.0)).len() < 1e-9, "top snap: {:?}", p[1]);
            assert!((p[2] - Vec3::new(1.0, 0.0, 0.5)).len() < 1e-9, "side snap: {:?}", p[2]);
        }
        other => panic!("expected Curve {other:?}"),
    }
    // Non-mesh surface input is an explicit error, not a silent pass.
    let g2 = graph(
        vec![
            ("line", line),
            (
                "bad",
                GeoNodeKind::DeformCurvesOnSurface { curve: "line".into(), surface: "line".into() },
            ),
        ],
        "bad",
    );
    assert!(g2
        .eval_node("bad", &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
        .is_err());
}

#[test]
fn kmot_sim18_curve_spline_attrs_and_scene_time() {
    // Set NURBS Order/Weight, Set Spline Cyclic/Resolution, Set Point
    // Radius alias, NURBS field round-trips, Input Scene Time.
    let g = graph(
        vec![
            ("line", GeoNodeKind::LineCurve { points: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 1.0, 0.0]] }),
            ("nurbs", GeoNodeKind::SetCurveSplineType { curve: "line".into(), spline_type: "nurbs".into(), selection_field: None }),
            ("ord", GeoNodeKind::SetNurbsOrder { curve: "nurbs".into(), order_field: Box::new(FieldExpr::Const { value: 3.0 }) }),
            ("wgt", GeoNodeKind::SetNurbsWeight { curve: "ord".into(), weight_field: Box::new(FieldExpr::Const { value: 2.5 }) }),
            ("cyc", GeoNodeKind::SetSplineCyclic { curve: "wgt".into(), cyclic: Box::new(FieldExpr::Const { value: 1.0 }) }),
            ("res", GeoNodeKind::SetSplineResolution { curve: "cyc".into(), resolution: Box::new(FieldExpr::Const { value: 24.0 }) }),
            ("rad", GeoNodeKind::SetCurveRadius { curve: "res".into(), field: Box::new(FieldExpr::NurbsWeight) }),
            ("ordrad", GeoNodeKind::SetPointRadius { curve: "ord".into(), radius_field: Box::new(FieldExpr::NurbsOrder) }),
            ("time", GeoNodeKind::InputSceneTime {}),
        ],
        "res",
    );
    let attrs_of = |id: &str| match eval(&g, id) {
        GeoValue::AttributedCurve { attributes, .. } => attributes,
        other => panic!("expected AttributedCurve {other:?}"),
    };
    match &attrs_of("wgt").get("nurbs_weight").unwrap().storage {
        AttributeStorage::Float(v) => assert_eq!(v, &vec![2.5, 2.5, 2.5]),
        other => panic!("nurbs_weight storage {other:?}"),
    }
    match &attrs_of("ord").get("nurbs_order").unwrap().storage {
        AttributeStorage::Int(v) => assert_eq!(v, &vec![3]),
        other => panic!("nurbs_order storage {other:?}"),
    }
    match &attrs_of("cyc").get("cyclic").unwrap().storage {
        AttributeStorage::Bool(v) => assert_eq!(v, &vec![true]),
        other => panic!("cyclic storage {other:?}"),
    }
    match &attrs_of("res").get("resolution").unwrap().storage {
        AttributeStorage::Int(v) => assert_eq!(v, &vec![24]),
        other => panic!("resolution storage {other:?}"),
    }
    // NurbsWeight field reads the stored weights through the radius ctx.
    match &attrs_of("rad").get("radius").unwrap().storage {
        AttributeStorage::Float(v) => assert!(v.iter().all(|x| (*x - 2.5).abs() < 1e-12)),
        other => panic!("radius storage {other:?}"),
    }
    // NurbsOrder field (nurbs spline + stored order 3) via the alias node.
    match &attrs_of("ordrad").get("radius").unwrap().storage {
        AttributeStorage::Float(v) => assert!(v.iter().all(|x| (*x - 3.0).abs() < 1e-12)),
        other => panic!("radius storage {other:?}"),
    }
    // Scene-time scope feeds InputSceneTime (restored afterwards).
    let prev = crate::nodes::field::set_scene_time_scope(1.25);
    match eval(&g, "time") {
        GeoValue::Float(t) => assert!((t - 1.25).abs() < 1e-12),
        other => panic!("expected Float {other:?}"),
    }
    crate::nodes::field::set_scene_time_scope(prev);
}

#[test]
fn material_selection_field_matches_slot() {
    // Audit F40 residual: Blender Material Selection field node was
    // missing (MaterialIndex alone cannot express slot equality).
    let store = |input: &str, name: &str, domain: &str, field: FieldExpr| GeoNodeKind::StoreNamedAttribute {
        input: input.into(),
        name: name.into(),
        domain: domain.into(),
        value_field: Box::new(field),
    };
    let g = graph(
        vec![
            ("box", cube_node()),
            (
                "setmat",
                GeoNodeKind::SetMaterial {
                    input: "box".into(),
                    material_index: Box::new(FieldExpr::Index),
                },
            ),
            (
                "sel1",
                store(
                    "setmat",
                    "sel1",
                    "face",
                    FieldExpr::MaterialSelection {
                        index: Box::new(FieldExpr::Const { value: 1.0 }),
                    },
                ),
            ),
            (
                "sel0",
                store(
                    "sel1",
                    "sel0",
                    "face",
                    FieldExpr::MaterialSelection {
                        index: Box::new(FieldExpr::Const { value: 0.0 }),
                    },
                ),
            ),
        ],
        "sel0",
    );
    let attrs = match eval(&g, "sel0") {
        GeoValue::Attributed { attributes, .. } => attributes,
        other => panic!("expected Attributed {other:?}"),
    };
    let floats = |name: &str| match &attrs.get(name).unwrap().storage {
        AttributeStorage::Float(v) => v.clone(),
        other => panic!("{name} storage {other:?}"),
    };
    assert_eq!(floats("sel1"), vec![0.0, 1.0, 0.0, 0.0, 0.0, 0.0]);
    assert_eq!(floats("sel0"), vec![1.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
}

#[test]
fn kmot_sim18_input_mesh_topology_fields() {
    // Blender Input Mesh Face/Edge Neighbors + Edge Vertices fields:
    // cube faces each neighbor 4 faces; cube edges touch 2 faces and
    // connect sorted vertex pairs with endpoints on the cube corners.
    let store = |input: &str, name: &str, domain: &str, field: FieldExpr| GeoNodeKind::StoreNamedAttribute {
        input: input.into(),
        name: name.into(),
        domain: domain.into(),
        value_field: Box::new(field),
    };
    let g = graph(
        vec![
            ("box", cube_node()),
            ("fc", store("box", "nbrs", "face", FieldExpr::FaceNeighborCount { face_index: None })),
            ("ec", store("fc", "fcnt", "edge", FieldExpr::EdgeNeighborFaceCount { edge_index: None })),
            ("v1", store("ec", "v1", "edge", FieldExpr::EdgeVertexIndex1 { edge_index: None })),
            ("v2", store("v1", "v2", "edge", FieldExpr::EdgeVertexIndex2 { edge_index: None })),
            ("px", store("v2", "p1x", "edge", FieldExpr::VecX { inner: Box::new(VectorFieldExpr::EdgeVertexPosition1) })),
        ],
        "px",
    );
    let attrs = match eval(&g, "px") {
        GeoValue::Attributed { attributes, .. } => attributes,
        other => panic!("expected Attributed {other:?}"),
    };
    let floats = |name: &str| match &attrs.get(name).unwrap().storage {
        AttributeStorage::Float(v) => v.clone(),
        other => panic!("{name} storage {other:?}"),
    };
    let nbrs = floats("nbrs");
    assert_eq!(nbrs.len(), 6);
    assert!(nbrs.iter().all(|x| *x == 4.0), "cube face neighbor counts: {nbrs:?}");
    let fcnt = floats("fcnt");
    assert_eq!(fcnt.len(), 12);
    assert!(fcnt.iter().all(|x| *x == 2.0), "cube edge face counts: {fcnt:?}");
    let v1 = floats("v1");
    let v2 = floats("v2");
    assert_eq!(v1.len(), 12);
    assert!(v1.iter().zip(&v2).all(|(a, b)| a < b), "sorted endpoints: {v1:?} vs {v2:?}");
    let p1x = floats("p1x");
    assert!(p1x.iter().all(|x| x.abs() == 1.0), "endpoint x on cube corners: {p1x:?}");
}

#[test]
fn kmot_sim18_face_groups_and_edge_paths() {
    // Blender Edges to Face Groups (field) + Edge Paths to Curves:
    // cube faces neighbor-group by boundary selection; next=index+1
    // traces overlapping paths from every start vertex.
    let store = |input: &str, name: &str, domain: &str, field: FieldExpr| GeoNodeKind::StoreNamedAttribute {
        input: input.into(),
        name: name.into(),
        domain: domain.into(),
        value_field: Box::new(field),
    };
    let g = graph(
        vec![
            ("box", cube_node()),
            ("grp_all", store("box", "grp", "face", FieldExpr::FaceGroupId { boundary_edges: None })),
            ("grp_one", store("box", "grp", "face", FieldExpr::FaceGroupId { boundary_edges: Some(Box::new(FieldExpr::Const { value: 0.0 })) })),
            ("paths", GeoNodeKind::EdgePathsToCurves {
                mesh: "box".into(),
                start_field: Some(Box::new(FieldExpr::Const { value: 1.0 })),
                next_field: Some(Box::new(FieldExpr::Add {
                    a: Box::new(FieldExpr::Index),
                    b: Box::new(FieldExpr::Const { value: 1.0 }),
                })),
            }),
        ],
        "grp_all",
    );
    let grp_floats = |id: &str| match eval(&g, id) {
        GeoValue::Attributed { attributes, .. } => match &attributes.get("grp").unwrap().storage {
            AttributeStorage::Float(v) => v.clone(),
            other => panic!("grp storage {other:?}"),
        },
        other => panic!("expected Attributed {other:?}"),
    };
    // Default: every edge is a boundary -> each face its own group,
    // reduced ids in first-occurrence order.
    assert_eq!(grp_floats("grp_all"), vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0]);
    // No boundaries: the closed cube is a single group.
    assert_eq!(grp_floats("grp_one"), vec![0.0; 6]);
    // Paths: starts 0..=6 walk index+1 to the last vertex; start 7 has
    // an invalid next vertex and is skipped (Blender precheck).
    let box_verts = mesh_of(eval(&g, "box")).verts.clone();
    match eval(&g, "paths") {
        GeoValue::List(items) => {
            assert_eq!(items.len(), 7, "one path per valid start");
            match &items[0] {
                GeoValue::Curve(p) => assert_eq!(p, &box_verts, "first path visits every vertex in order"),
                other => panic!("expected Curve {other:?}"),
            }
            match &items[6] {
                GeoValue::Curve(p) => assert_eq!(p, &box_verts[6..], "last path is the final hop"),
                other => panic!("expected Curve {other:?}"),
            }
        }
        other => panic!("expected List {other:?}"),
    }
}

#[test]
fn kmot_sim18_image_info_outputs() {
    // Image Info (Blender): size/alpha/is_float/is_hdr/is_tiled/udim_tile
    // from the scoped Image metadata value produced by ImageSource.
    let g = graph(
        vec![
            ("img", GeoNodeKind::ImageSource {
                name: "tex".into(),
                width: 64,
                height: 32,
                depth: 4,
                has_alpha: true,
                is_float: true,
                is_hdr: false,
                is_tiled: true,
            }),
            ("info", GeoNodeKind::ImageInfo { image: "img".into() }),
        ],
        "info",
    );
    match eval(&g, "info") {
        GeoValue::Bundle(b) => {
            match &b["size"] {
                GeoValue::Curve(p) => assert_eq!(p, &vec![Vec3::new(64.0, 32.0, 4.0)]),
                other => panic!("size {other:?}"),
            }
            for (key, want) in [("alpha", 1.0), ("is_float", 1.0), ("is_hdr", 0.0), ("is_tiled", 1.0), ("udim_tile", 0.0)] {
                match &b[key] {
                    GeoValue::Float(f) => assert_eq!(*f, want, "{key}"),
                    other => panic!("{key} {other:?}"),
                }
            }
        }
        other => panic!("expected Bundle {other:?}"),
    }
    // Zero dimension source is an explicit error.
    let g2 = graph(
        vec![("bad", GeoNodeKind::ImageSource {
            name: "x".into(), width: 0, height: 8, depth: 4,
            has_alpha: false, is_float: false, is_hdr: false, is_tiled: false,
        })],
        "bad",
    );
    assert!(g2.eval_node("bad", &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new()).is_err());
}

#[test]
fn kmot_sim18_curve_tilt_and_spline_cyclic_field() {
    // Set Curve Tilt writes the point `tilt` attribute; the SplineCyclic
    // field reads back the stored cyclic flag (Input Spline Cyclic).
    let g = graph(
        vec![
            ("line", GeoNodeKind::LineCurve { points: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 1.0, 0.0]] }),
            ("tilt", GeoNodeKind::SetCurveTilt { curve: "line".into(), tilt_field: Box::new(FieldExpr::Const { value: 0.5 }) }),
            ("cyc", GeoNodeKind::SetSplineCyclic { curve: "tilt".into(), cyclic: Box::new(FieldExpr::Mul { a: Box::new(FieldExpr::CurveTilt), b: Box::new(FieldExpr::Const { value: 3.0 }) }) }),
            ("rad", GeoNodeKind::SetCurveRadius { curve: "cyc".into(), field: Box::new(FieldExpr::SplineCyclic) }),
        ],
        "rad",
    );
    let attrs = match eval(&g, "rad") {
        GeoValue::AttributedCurve { attributes, .. } => attributes,
        other => panic!("expected AttributedCurve {other:?}"),
    };
    match &attrs.get("tilt").unwrap().storage {
        AttributeStorage::Float(v) => assert_eq!(v, &vec![0.5, 0.5, 0.5]),
        other => panic!("tilt storage {other:?}"),
    }
    match &attrs.get("radius").unwrap().storage {
        AttributeStorage::Float(v) => assert!(v.iter().all(|x| *x == 1.0), "cyclic radius: {v:?}"),
        other => panic!("radius storage {other:?}"),
    }
}

#[test]
fn kmot_sim18_curve_radius_tilt_resolution_input_fields() {
    // Input Radius / Input Tilt / Input Spline Resolution fields read
    // back the stored curve attributes (defaults 1.0 / 0.0 when unset).
    let g = graph(
        vec![
            ("line", GeoNodeKind::LineCurve { points: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 1.0, 0.0]] }),
            ("radset", GeoNodeKind::SetCurveRadius { curve: "line".into(), field: Box::new(FieldExpr::Const { value: 2.5 }) }),
            ("tiltset", GeoNodeKind::SetCurveTilt { curve: "radset".into(), tilt_field: Box::new(FieldExpr::CurveRadius) }),
            ("resset", GeoNodeKind::SetSplineResolution { curve: "tiltset".into(), resolution: Box::new(FieldExpr::Const { value: 7.0 }) }),
            ("rad2", GeoNodeKind::SetPointRadius { curve: "resset".into(), radius_field: Box::new(FieldExpr::CurveTilt) }),
            ("rad3", GeoNodeKind::SetCurveRadius { curve: "rad2".into(), field: Box::new(FieldExpr::SplineResolution) }),
            ("defrad", GeoNodeKind::SetCurveRadius { curve: "line".into(), field: Box::new(FieldExpr::CurveRadius) }),
            ("deftilt", GeoNodeKind::SetCurveTilt { curve: "line".into(), tilt_field: Box::new(FieldExpr::CurveTilt) }),
        ],
        "rad3",
    );
    let float_attr = |id: &str, name: &str| -> Vec<f64> {
        match eval(&g, id) {
            GeoValue::AttributedCurve { attributes, .. } => match &attributes.get(name).unwrap().storage {
                AttributeStorage::Float(v) => v.clone(),
                other => panic!("{name} storage {other:?}"),
            },
            other => panic!("expected AttributedCurve {other:?}"),
        }
    };
    assert_eq!(float_attr("tiltset", "tilt"), vec![2.5, 2.5, 2.5], "Input Radius reads stored radius");
    assert_eq!(float_attr("rad2", "radius"), vec![2.5, 2.5, 2.5], "Input Tilt reads stored tilt");
    assert_eq!(float_attr("rad3", "radius"), vec![7.0, 7.0, 7.0], "Input Spline Resolution reads stored resolution");
    assert_eq!(float_attr("defrad", "radius"), vec![1.0, 1.0, 1.0], "radius default 1.0");
    assert_eq!(float_attr("deftilt", "tilt"), vec![0.0, 0.0, 0.0], "tilt default 0.0");
}

#[test]
fn kmot_sim18_curve_handles_input_fields() {
    // Input Curve Handles fields read the current bezier handle
    // positions inside SetCurveHandles: copy left->right, then change
    // left and copy again, proving reads see current values.
    let set_handles = |curve: &str, mode: &str, field: VectorFieldExpr| GeoNodeKind::SetCurveHandles {
        curve: curve.into(),
        mode: mode.into(),
        position_field: Box::new(field),
        offset_field: None,
        selection_field: None,
    };
    let g = graph(
        vec![
            ("bez", GeoNodeKind::CurvePrimitiveBezierSegment {
                start: [0.0, 0.0, 0.0], start_handle: [0.0, 1.0, 0.0],
                end_handle: [1.0, 1.0, 0.0], end: [1.0, 0.0, 0.0], resolution: 8,
            }),
            ("l1", set_handles("bez", "left", VectorFieldExpr::ConstVec { value: [9.0, 0.0, 0.0] })),
            ("r1", set_handles("l1", "right", VectorFieldExpr::CurveHandleLeft)),
            ("l2", set_handles("r1", "left", VectorFieldExpr::ConstVec { value: [0.0, 9.0, 0.0] })),
            ("r2", set_handles("l2", "right", VectorFieldExpr::CurveHandleLeft)),
        ],
        "r2",
    );
    let handles_of = |id: &str| match eval(&g, id) {
        GeoValue::AttributedCurve { handles_left, handles_right, points, .. } => (handles_left, handles_right, points),
        other => panic!("expected AttributedCurve {other:?}"),
    };
    let (hl1, hr1, pts) = handles_of("r1");
    assert!(!pts.is_empty());
    assert!(hl1.iter().all(|h| *h == Vec3::new(9.0, 0.0, 0.0)), "left set to const: {hl1:?}");
    assert!(hr1.iter().all(|h| *h == Vec3::new(9.0, 0.0, 0.0)), "right copied from CurveHandleLeft: {hr1:?}");
    let (hl2, hr2, _) = handles_of("r2");
    assert!(hl2.iter().all(|h| *h == Vec3::new(0.0, 9.0, 0.0)), "left changed: {hl2:?}");
    assert!(hr2.iter().all(|h| *h == Vec3::new(0.0, 9.0, 0.0)), "right re-copied current left: {hr2:?}");
}

#[test]
fn kmot_sim18_named_float_attribute_field() {
    // NamedFloatAttribute reads stored curve attributes by name at
    // Set* evaluation sites (float subset), fallback when absent.
    let named = |name: &str, fb: f64| FieldExpr::NamedFloatAttribute {
        name: name.into(),
        fallback: Box::new(FieldExpr::Const { value: fb }),
    };
    let g = graph(
        vec![
            ("line", GeoNodeKind::LineCurve { points: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 1.0, 0.0]] }),
            ("radset", GeoNodeKind::SetCurveRadius { curve: "line".into(), field: Box::new(FieldExpr::Const { value: 2.5 }) }),
            ("tiltgot", GeoNodeKind::SetCurveTilt { curve: "radset".into(), tilt_field: Box::new(named("radius", 9.0)) }),
            ("tiltmiss", GeoNodeKind::SetCurveTilt { curve: "radset".into(), tilt_field: Box::new(named("nope", 9.0)) }),
            ("resset", GeoNodeKind::SetSplineResolution { curve: "tiltgot".into(), resolution: Box::new(FieldExpr::Add { a: Box::new(FieldExpr::CurveRadius), b: Box::new(FieldExpr::Const { value: 4.5 }) }) }),
            ("radres", GeoNodeKind::SetPointRadius { curve: "resset".into(), radius_field: Box::new(named("resolution", 9.0)) }),
        ],
        "radres",
    );
    let float_attr = |id: &str, name: &str| -> Vec<f64> {
        match eval(&g, id) {
            GeoValue::AttributedCurve { attributes, .. } => match &attributes.get(name).unwrap().storage {
                AttributeStorage::Float(v) => v.clone(),
                other => panic!("{name} storage {other:?}"),
            },
            other => panic!("expected AttributedCurve {other:?}"),
        }
    };
    assert_eq!(float_attr("tiltgot", "tilt"), vec![2.5, 2.5, 2.5], "stored radius by name");
    assert_eq!(float_attr("tiltmiss", "tilt"), vec![9.0, 9.0, 9.0], "missing name -> fallback");
    assert_eq!(float_attr("radres", "radius"), vec![7.0, 7.0, 7.0], "stored resolution (Int) coerced");
}

#[test]
fn kmot_sim18_delaunay_2d_mesh_and_node() {
    // Square + center: the center point connects to all corners
    // (4 triangles covering the square).
    let pts = vec![
        Vec3::new(0.0, 0.0, 5.0), Vec3::new(2.0, 0.0, 5.0),
        Vec3::new(2.0, 2.0, 5.0), Vec3::new(0.0, 2.0, 5.0),
        Vec3::new(1.0, 1.0, 5.0),
    ];
    let m = spatial::delaunay_2d_mesh(&pts).unwrap();
    assert_eq!(m.verts.len(), 5);
    assert_eq!(m.faces.len(), 4, "center fan: {:?}", m.faces);
    assert!(m.faces.iter().all(|f| f.verts.contains(&4)), "every triangle touches center");
    let area: f64 = m.faces.iter().map(|f| {
        let (a, b, c) = (m.verts[f.verts[0]], m.verts[f.verts[1]], m.verts[f.verts[2]]);
        ((b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)).abs() * 0.5
    }).sum();
    assert!((area - 4.0).abs() < 1e-9, "covered area {area}");
    // 3x3 grid: full triangulation, 8 triangles, same covered area.
    let mut grid_pts = Vec::new();
    for y in 0..=2 { for x in 0..=2 { grid_pts.push(Vec3::new(x as f64, y as f64, 0.0)); } }
    let g3 = spatial::delaunay_2d_mesh(&grid_pts).unwrap();
    assert_eq!(g3.faces.len(), 8, "3x3 grid triangles");
    // Collinear points are an explicit error, never empty output.
    let line = vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0)];
    assert!(spatial::delaunay_2d_mesh(&line).is_err());
    // Graph node: cube XY projection dedupes to 4 corners -> 2 tris.
    let g = graph(
        vec![
            ("cube", cube_node()),
            ("del", GeoNodeKind::Delaunay2D { mesh: "cube".into() }),
        ],
        "del",
    );
    let dm = mesh_of(eval(&g, "del"));
    assert_eq!(dm.verts.len(), 4, "deduped XY corners");
    assert_eq!(dm.faces.len(), 2, "two triangles");
}

#[test]
fn kmot_sim18_mesh_wraps_bevel_dual_separate_edgesplit_uv() {
    // Fase 3A wraps: MeshBevel / DualMesh / SeparateComponents /
    // EdgeSplit / UvUnwrap / UvPackIslands over existing core ops.
    let g = graph(
        vec![
            ("box", cube_node()),
            ("box2", GeoNodeKind::Transform { input: "box".into(), translate: [3.0, 0.0, 0.0], rotate_deg: [0.0, 0.0, 0.0], scale: [1.0, 1.0, 1.0] }),
            ("joined", GeoNodeKind::JoinGeometry { inputs: vec!["box".into(), "box2".into()] }),
            ("bev", GeoNodeKind::MeshBevel { input: "box".into(), width: 0.1, segments: 1, profile: 2.0 }),
            ("dual", GeoNodeKind::DualMesh { input: "box".into() }),
            ("sep", GeoNodeKind::SeparateComponents { input: "joined".into() }),
            ("split", GeoNodeKind::EdgeSplit { input: "box".into(), split_angle_deg: 10.0 }),
            ("uv", GeoNodeKind::UvUnwrap { input: "box".into(), angle_deg: 66.0, margin: 0.001 }),
            ("pack", GeoNodeKind::UvPackIslands { input: "uv".into(), margin: 0.001 }),
        ],
        "bev",
    );
    let beveled = mesh_of(eval(&g, "bev"));
    let inv = crate::invariants::MeshInvariants::compute(&beveled);
    assert!(inv.watertight && beveled.verts.len() > 8, "beveled cube watertight with more verts: {inv:?}");
    let dual = mesh_of(eval(&g, "dual"));
    assert_eq!(dual.verts.len(), 6);
    assert_eq!(dual.faces.len(), 8);
    let dinv = crate::invariants::MeshInvariants::compute(&dual);
    assert!(dinv.watertight && (dinv.volume.abs() - 4.0 / 3.0).abs() < 1e-9, "dual octahedron: {dinv:?}");
    match eval(&g, "sep") {
        GeoValue::Instances(insts) => {
            assert_eq!(insts.len(), 2, "two loose cubes -> two instances");
            assert!(insts.iter().all(|i| i.mesh.faces.len() == 6));
        }
        other => panic!("expected Instances {other:?}"),
    }
    let split = mesh_of(eval(&g, "split"));
    assert!(split.verts.len() > 8, "edge split duplicates corner verts: {}", split.verts.len());
    let uv = mesh_of(eval(&g, "uv"));
    assert!(uv.faces.iter().all(|f| f.uvs.len() == f.verts.len()), "unwrap fills corner UVs");
    let packed = mesh_of(eval(&g, "pack"));
    assert!(packed.faces.iter().flat_map(|f| f.uvs.iter()).all(|uv| (-0.01..=1.01).contains(&uv[0]) && (-0.01..=1.01).contains(&uv[1])), "packed UVs stay in the atlas");
}

#[test]
fn merge_points_merges_within_distance() {
    // Audit F40 residual: Blender Merge Points node had no variant.
    // True-distance clustering: merged position is the cluster
    // average; faces remap and degenerate faces drop.
    let g = graph(
        vec![
            ("box", cube_node()),
            (
                "merge_all",
                GeoNodeKind::MergePoints {
                    input: "box".into(),
                    distance: 5.0,
                },
            ),
            (
                "line",
                GeoNodeKind::LineCurve {
                    points: vec![[0.0, 0.0, 0.0], [0.05, 0.0, 0.0], [1.0, 0.0, 0.0]],
                },
            ),
            (
                "cmerge",
                GeoNodeKind::MergePoints {
                    input: "line".into(),
                    distance: 0.1,
                },
            ),
            (
                "pts",
                GeoNodeKind::DistributePointsOnFaces {
                    mesh: "box".into(),
                    count: 4,
                    seed: 3,
                    density_field: None,
                },
            ),
            (
                "pmerge",
                GeoNodeKind::MergePoints {
                    input: "pts".into(),
                    distance: 100.0,
                },
            ),
        ],
        "merge_all",
    );
    let merged = mesh_of(eval(&g, "merge_all"));
    assert_eq!(merged.verts.len(), 1, "all cube corners within 5.0 merge to one");
    assert!(merged.faces.is_empty());
    assert!(
        (merged.verts[0] - Vec3::ZERO).len() < 1e-12,
        "merged position is the cluster average: {:?}",
        merged.verts[0]
    );
    match eval(&g, "cmerge") {
        GeoValue::Curve(p) => {
            assert_eq!(p.len(), 2);
            assert!((p[0] - Vec3::new(0.025, 0.0, 0.0)).len() < 1e-12, "{:?}", p[0]);
        }
        other => panic!("expected Curve, got {:?}", std::mem::discriminant(&other)),
    }
    match eval(&g, "pmerge") {
        GeoValue::Points(p) => assert_eq!(p.len(), 1, "all points merged at huge distance"),
        other => panic!("expected Points, got {:?}", std::mem::discriminant(&other)),
    }
    let bad = graph(
        vec![
            ("box", cube_node()),
            (
                "m",
                GeoNodeKind::MergePoints {
                    input: "box".into(),
                    distance: -1.0,
                },
            ),
        ],
        "m",
    );
    assert!(
        bad.eval_node("m", &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
            .is_err(),
        "negative distance must error"
    );
}

#[test]
fn set_point_cloud_type_converts_mesh_and_filters_by_selection() {
    // Audit F40 residual: Blender Set Point Cloud Type node.
    let g = graph(
        vec![
            ("box", cube_node()),
            (
                "pc",
                GeoNodeKind::SetPointCloudType {
                    input: "box".into(),
                    selection: None,
                },
            ),
            (
                "pcx",
                GeoNodeKind::SetPointCloudType {
                    input: "box".into(),
                    selection: Some(Box::new(FieldExpr::Compare {
                        a: Box::new(FieldExpr::PosX),
                        b: Box::new(FieldExpr::Const { value: 0.0 }),
                        operation: "greater_than".into(),
                        epsilon: 0.0,
                    })),
                },
            ),
            (
                "line",
                GeoNodeKind::LineCurve {
                    points: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]],
                },
            ),
            (
                "cpc",
                GeoNodeKind::SetPointCloudType {
                    input: "line".into(),
                    selection: None,
                },
            ),
        ],
        "pc",
    );
    match eval(&g, "pc") {
        GeoValue::Points(p) => {
            assert_eq!(p.len(), 8, "cube corners become points");
            assert!(
                p.iter().all(|s| (s.normal.len() - 1.0).abs() < 1e-9),
                "point normals are unit"
            );
        }
        other => panic!("expected Points, got {:?}", std::mem::discriminant(&other)),
    }
    match eval(&g, "pcx") {
        GeoValue::Points(p) => assert_eq!(p.len(), 4, "only x>0 corners selected"),
        other => panic!("expected Points, got {:?}", std::mem::discriminant(&other)),
    }
    match eval(&g, "cpc") {
        GeoValue::Points(p) => assert_eq!(p.len(), 3, "curve points become samples"),
        other => panic!("expected Points, got {:?}", std::mem::discriminant(&other)),
    }
}

#[test]
fn face_group_boundaries_emits_edges_between_different_sets() {
    // Audit F40 residual: Blender Face Group Boundaries node.
    // Two quads sharing an edge, painted with different persistent
    // face sets (D5): only the shared edge is a group boundary.
    let mut mesh = crate::core::PolyMesh::new();
    for &(x, y) in &[(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (0.0, 1.0), (1.0, 1.0), (2.0, 1.0)] {
        mesh.add_vert(Vec3::new(x, y, 0.0));
    }
    mesh.add_face(smallvec::smallvec![0, 1, 4, 3], 1, None);
    mesh.add_face(smallvec::smallvec![1, 2, 5, 4], 1, None);
    mesh.faces[0].face_set = 1;
    mesh.faces[1].face_set = 2;
    let external: BTreeMap<String, PolyMesh> = [("ext".to_string(), mesh.clone())].into_iter().collect();
    let g = graph(
        vec![
            ("src", GeoNodeKind::ExternalMesh { input_key: "ext".into() }),
            (
                "bnd",
                GeoNodeKind::FaceGroupBoundaries {
                    mesh: "src".into(),
                },
            ),
        ],
        "bnd",
    );
    match g.eval_node("bnd", &external, &mut BTreeSet::new(), &mut BTreeMap::new()).unwrap() {
        GeoValue::Curve(pts) => {
            assert_eq!(pts.len(), 2, "one boundary edge as a point pair");
            assert!((pts[0] - Vec3::new(1.0, 0.0, 0.0)).len() < 1e-12, "{:?}", pts[0]);
            assert!((pts[1] - Vec3::new(1.0, 1.0, 0.0)).len() < 1e-12, "{:?}", pts[1]);
        }
        other => panic!("expected Curve, got {:?}", std::mem::discriminant(&other)),
    }

    // Same set on both faces: no boundaries.
    let mut same = mesh.clone();
    same.faces[1].face_set = 1;
    let external2: BTreeMap<String, PolyMesh> = [("ext".to_string(), same)].into_iter().collect();
    match g.eval_node("bnd", &external2, &mut BTreeSet::new(), &mut BTreeMap::new()).unwrap() {
        GeoValue::Curve(pts) => assert!(pts.is_empty(), "uniform face sets have no boundaries"),
        other => panic!("expected Curve, got {:?}", std::mem::discriminant(&other)),
    }
}

#[test]
fn set_geometry_name_assigns_name_attribute() {
    // Audit F40 residual: Blender Set Geometry Name node.
    // Sets the "name" attribute on geometry (mesh/curve/points).
    let mesh = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
    let external: BTreeMap<String, PolyMesh> = [("ext".to_string(), mesh)].into_iter().collect();
    let g = graph(
        vec![
            ("src", GeoNodeKind::ExternalMesh { input_key: "ext".into() }),
            (
                "named",
                GeoNodeKind::SetGeometryName {
                    geometry: "src".into(),
                    name: "MyBox".into(),
                },
            ),
        ],
        "named",
    );
    match g.eval_node("named", &external, &mut BTreeSet::new(), &mut BTreeMap::new()).unwrap() {
        GeoValue::Mesh(m) => {
            // name stored in mesh metadata (PolyMesh.name field)
            assert_eq!(m.name.as_deref(), Some("MyBox"));
        }
        other => panic!("expected Mesh, got {:?}", std::mem::discriminant(&other)),
    }
}

#[test]
fn geometry_materials_returns_material_list() {
    // Audit F40 residual: Blender Geometry Materials node.
    // Returns material list from geometry as List of material names.
    let mut mesh = crate::core::primitives::make_box(2.0, 2.0, 2.0, 1);
    mesh.materials.push(crate::core::Material {
        name: "Red".into(),
        color: [1.0, 0.0, 0.0, 1.0],
        metallic: 0.0,
        roughness: 0.5,
        emissive: [0.0; 3],
        emissive_strength: 1.0,
        transmission: 0.0,
        ior: 1.5,
        double_sided: false,
        clearcoat: 0.0,
        clearcoat_roughness: 0.0,
        sheen: 0.0,
        sheen_roughness: 0.0,
        sheen_color: [0.0; 3],
        iridescence: 0.0,
        anisotropy: 0.0,
        mtoon: None,
    });
    mesh.materials.push(crate::core::Material {
        name: "Blue".into(),
        color: [0.0, 0.0, 1.0, 1.0],
        metallic: 0.5,
        roughness: 0.2,
        emissive: [0.0; 3],
        emissive_strength: 1.0,
        transmission: 0.0,
        ior: 1.5,
        double_sided: false,
        clearcoat: 0.0,
        clearcoat_roughness: 0.0,
        sheen: 0.0,
        sheen_roughness: 0.0,
        sheen_color: [0.0; 3],
        iridescence: 0.0,
        anisotropy: 0.0,
        mtoon: None,
    });
    let external: BTreeMap<String, PolyMesh> = [("ext".to_string(), mesh)].into_iter().collect();
    let g = graph(
        vec![
            ("src", GeoNodeKind::ExternalMesh { input_key: "ext".into() }),
            (
                "mats",
                GeoNodeKind::GeometryMaterials {
                    geometry: "src".into(),
                },
            ),
        ],
        "mats",
    );
    match g.eval_node("mats", &external, &mut BTreeSet::new(), &mut BTreeMap::new()).unwrap() {
        GeoValue::List(items) => {
            assert_eq!(items.len(), 2, "two materials");
            match (&items[0], &items[1]) {
                (GeoValue::Str(n0), GeoValue::Str(n1)) => {
                    assert_eq!(n0, "Red");
                    assert_eq!(n1, "Blue");
                }
                _ => panic!("expected Str material names"),
            }
        }
        other => panic!("expected List, got {:?}", std::mem::discriminant(&other)),
    }
}

#[test]
fn kmot_sim18_curves_and_merge() {
    let g = graph(
        vec![
            (
                "pts",
                GeoNodeKind::DistributePointsOnFaces {
                    mesh: "box".into(),
                    count: 4,
                    seed: 3,
                    density_field: None,
                },
            ),
            ("box", cube_node()),
            ("curve", GeoNodeKind::ConstructCurves { points: "pts".into() }),
            ("len", GeoNodeKind::CurveLength { curve: "curve".into() }),
            ("sample", GeoNodeKind::SampleCurve { curve: "curve".into(), factor: 0.5 }),
            ("rad", GeoNodeKind::SetCurveRadius { curve: "curve".into(), field: Box::new(FieldExpr::Const { value: 0.02 }) }),
            ("off", GeoNodeKind::OffsetPointInCurve { curve: "curve".into(), offset: 1 }),
            ("merge", GeoNodeKind::MergeByDistance { mesh: "box".into(), distance: 0.1 }),
        ],
        "curve",
    );
    match eval(&g, "len") {
        GeoValue::Float(f) => assert!(f > 0.0, "curve length positive: {f}"),
        other => panic!("expected Float {other:?}"),
    }
    match eval(&g, "sample") {
        GeoValue::Points(p) => assert_eq!(p.len(), 1),
        other => panic!("expected Points {other:?}"),
    }
    match eval(&g, "rad") {
        GeoValue::AttributedCurve { attributes, .. } => match &attributes.get("radius").unwrap().storage {
            AttributeStorage::Float(v) => assert!(v.iter().all(|x| *x == 0.02)),
            other => panic!("radius storage {other:?}"),
        },
        other => panic!("expected AttributedCurve {:?}", std::mem::discriminant(&other)),
    }
    // Offset rotates the point order: first point becomes the former second.
    let c0 = match eval(&g, "curve") { GeoValue::Curve(p) => p, _ => panic!("curve") };
    let c1 = match eval(&g, "off") { GeoValue::Curve(p) => p, _ => panic!("curve") };
    if c0.len() > 1 {
        assert_eq!(c1[0], c0[1]);
    }
    let merged = mesh_of(eval(&g, "merge"));
    assert_eq!(merged.verts.len(), 8, "cube corners stay distinct at d=0.1 (spacing 2)");
    assert_eq!(merged.faces.len(), 6);
}

#[test]
fn kmot_batch_m4_geonodes_resolution_extrude_deform_rest_and_cdt() {
    // 1. SetSplineResolution actually changes tessellated point count on Bezier/NURBS curves.
    let g_res = graph(
        vec![
            ("line", GeoNodeKind::LineCurve { points: vec![[0.0, 0.0, 0.0], [1.0, 1.0, 0.0], [2.0, 0.0, 0.0]] }),
            ("bez", GeoNodeKind::SetCurveSplineType { curve: "line".into(), spline_type: "bezier".into(), selection_field: None }),
            ("r4", GeoNodeKind::SetSplineResolution { curve: "bez".into(), resolution: Box::new(FieldExpr::Const { value: 4.0 }) }),
            ("r20", GeoNodeKind::SetSplineResolution { curve: "bez".into(), resolution: Box::new(FieldExpr::Const { value: 20.0 }) }),
            ("m4", GeoNodeKind::CurveToMesh { curve: "r4".into(), radius: 0.002, tip_scale: 1.0, radial_segs: 4, profile_curve: None, taper_curve: None }),
            ("m20", GeoNodeKind::CurveToMesh { curve: "r20".into(), radius: 0.002, tip_scale: 1.0, radial_segs: 4, profile_curve: None, taper_curve: None }),
        ],
        "m20",
    );
    let low = mesh_of(eval(&g_res, "m4"));
    let high = mesh_of(eval(&g_res, "m20"));
    assert!(high.verts.len() > low.verts.len() * 3, "resolution=20 ({}) must exceed resolution=4 ({})", high.verts.len(), low.verts.len());

    // 2. ExtrudeMeshMode supports faces (individual & region), edges, and vertices.
    let mut sheet = PolyMesh::new();
    for y in 0..=2 {
        for x in 0..=2 {
            sheet.add_vert(Vec3::new(x as f64, y as f64, 0.0));
        }
    }
    for y in 0..2 {
        for x in 0..2 {
            let b = y * 3 + x;
            sheet.add_face(smallvec::smallvec![b, b + 1, b + 4, b + 3], 1, None);
        }
    }
    let mut ext_sheet = BTreeMap::new();
    ext_sheet.insert("sheet".to_string(), sheet);
    let g_ext = graph(
        vec![
            ("grid", GeoNodeKind::ObjectInfo { object_key: "sheet".into() }),
            ("faces_ind", GeoNodeKind::ExtrudeMeshMode { input: "grid".into(), offset: Some([0.0, 0.0, 1.0]), offset_scale: 0.5, mode: "faces".into(), individual: true, selection_field: None }),
            ("faces_reg", GeoNodeKind::ExtrudeMeshMode { input: "grid".into(), offset: Some([0.0, 0.0, 1.0]), offset_scale: 0.5, mode: "faces".into(), individual: false, selection_field: None }),
            ("edges", GeoNodeKind::ExtrudeMeshMode { input: "grid".into(), offset: Some([0.0, 0.0, 0.5]), offset_scale: 1.0, mode: "edges".into(), individual: false, selection_field: None }),
            ("verts", GeoNodeKind::ExtrudeMeshMode { input: "grid".into(), offset: Some([0.0, 0.0, 0.5]), offset_scale: 1.0, mode: "vertices".into(), individual: false, selection_field: None }),
        ],
        "faces_ind",
    );
    let eval_ext = |id: &str| {
        g_ext
            .eval_node(id, &ext_sheet, &mut BTreeSet::new(), &mut BTreeMap::new())
            .unwrap()
    };
    let m_ind = mesh_of(eval_ext("faces_ind"));
    // 4 quads extruded individually -> 4 caps + 16 side walls = 20 faces.
    assert_eq!(m_ind.faces.len(), 20, "individual face extrusion emits 4 caps + 16 side walls");
    let m_reg = mesh_of(eval_ext("faces_reg"));
    // Connected region of all 4 quads -> 4 caps + 8 outer perimeter side walls = 12 faces.
    assert_eq!(m_reg.faces.len(), 12, "region extrusion emits 4 caps + 8 perimeter walls");
    let m_edges = mesh_of(eval_ext("edges"));
    assert_eq!(m_edges.faces.len(), 4 + 12, "3x3 grid has 4 base quads + 12 edge walls");
    let m_verts = mesh_of(eval_ext("verts"));
    assert_eq!(m_verts.faces.len(), 4 + 9, "3x3 grid has 4 base quads + 9 vertex struts");

    // 3. DeformCurvesOnSurfaceRest preserves curve shape in tangent-normal frame of deforming triangle.
    let mut rest_surf = PolyMesh::new();
    let a = rest_surf.add_vert(Vec3::new(0.0, 0.0, 0.0));
    let b = rest_surf.add_vert(Vec3::new(2.0, 0.0, 0.0));
    let c = rest_surf.add_vert(Vec3::new(0.0, 2.0, 0.0));
    rest_surf.add_face(smallvec::smallvec![a, b, c], 1, None);
    let mut def_surf = rest_surf.clone();
    // Tilt/translate deformed surface up to z=1 and rotate 90 deg around X so normal flips from +Z to -Y.
    def_surf.verts[a] = Vec3::new(0.0, 0.0, 1.0);
    def_surf.verts[b] = Vec3::new(2.0, 0.0, 1.0);
    def_surf.verts[c] = Vec3::new(0.0, 0.0, 3.0);
    let strand = vec![Vec3::new(0.5, 0.5, 0.0), Vec3::new(0.5, 0.5, 1.0)];
    let deformed_strand = spatial::deform_curve_on_surface_rest_frame(&strand, &rest_surf, &def_surf).unwrap();
    // Strand rooted at rest z=0 pointing +Z by 1.0 now points -Y by 1.0 from deformed plane y=0!
    assert!((deformed_strand[1] - deformed_strand[0] - Vec3::new(0.0, -1.0, 0.0)).len() < 1e-9, "got {deformed_strand:?}");

    // 4. Constrained Delaunay2D enforces an unaligned long constraint diagonal inside a square.
    let cdt_pts = vec![
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(2.0, 0.0, 0.0),
        Vec3::new(2.0, 1.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
    ];
    let (cdt, orig_map, tri_orig) = spatial::delaunay_2d_constrained(&cdt_pts, &[(0, 2)]).unwrap();
    assert_eq!(orig_map.len(), 4);
    assert_eq!(tri_orig.len(), 2);
    let has_02 = cdt.faces.iter().any(|f| {
        [(f.verts[0], f.verts[1]), (f.verts[1], f.verts[2]), (f.verts[2], f.verts[0])]
            .iter()
            .any(|&(u, v)| (u == 0 && v == 2) || (u == 2 && v == 0))
    });
    assert!(has_02, "constrained diagonal (0,2) must appear in CDT output");
}

#[test]
fn kmot_sim18_instance_transform_and_quadrilateral() {
    let g = graph(
        vec![
            ("quad", GeoNodeKind::CurvePrimitiveQuadrilateral { width: 4.0, height: 2.0 }),
            ("box", cube_node()),
            ("inst", GeoNodeKind::SplitToInstances { mesh: "box".into(), selection_field: None }),
            ("tr", GeoNodeKind::TranslateInstances {
                instances: "inst".into(),
                translation: [1.0, 0.0, 0.0],
                local_space: false,
            }),
            ("rot", GeoNodeKind::RotateInstances {
                instances: "tr".into(),
                rotation_deg: [0.0, 0.0, 90.0],
                local_space: true,
            }),
            ("scl", GeoNodeKind::ScaleInstances {
                instances: "rot".into(),
                scale: [2.0, 1.0, 1.0],
                center: [0.0, 0.0, 0.0],
                local_space: true,
            }),
        ],
        "scl",
    );
    match eval(&g, "quad") {
        GeoValue::AttributedCurve { points, spline_type, .. } => {
            assert_eq!(points.len(), 4);
            assert_eq!(spline_type, crate::nodes::CurveSplineType::Poly);
            assert!((points[0] - Vec3::new(-2.0, -1.0, 0.0)).len() < 1e-12);
        }
        other => panic!("expected AttributedCurve, got {other:?}"),
    }
    let orig = match eval(&g, "inst") {
        GeoValue::Instances(list) => list,
        other => panic!("expected Instances, got {other:?}"),
    };
    match eval(&g, "scl") {
        GeoValue::Instances(list) => {
            assert_eq!(list.len(), orig.len());
            assert!((list[0].pos - (orig[0].pos + Vec3::new(1.0, 0.0, 0.0))).len() < 1e-9);
            assert!((list[0].yaw_rad - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
            assert!((list[0].scale - Vec3::new(2.0, 1.0, 1.0)).len() < 1e-9);
        }
        other => panic!("expected Instances, got {other:?}"),
    }
}
