use super::super::*;
use crate::core::PolyMesh;
use std::collections::{BTreeMap, BTreeSet};

fn eval(g: &GeometryNodeGraph, id: &str) -> GeoValue {
    g.eval_node(id, &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
        .unwrap()
}

fn mesh_of(v: GeoValue) -> PolyMesh {
    match v {
        GeoValue::Mesh(m) => m,
        other => panic!("expected Mesh, got {:?}", std::mem::discriminant(&other)),
    }
}

fn shift_body() -> BTreeMap<String, GeoNodeKind> {
    // body: Transform(state, +1 x) — "state" resolves via the zone step
    // cache (state_param), like the existing §1C SimulationZone tests.
    let mut body = BTreeMap::new();
    body.insert(
        "move_step".into(),
        GeoNodeKind::Transform {
            input: "state".into(),
            translate: [1.0, 0.0, 0.0],
            rotate_deg: [0.0; 3],
            scale: [1.0; 3],
        },
    );
    body
}

#[test]
fn kmot_sim16_repeat_zone_loops_state() {
    let mut nodes = BTreeMap::new();
    nodes.insert("init".into(), GeoNodeKind::Cube { sx: 1.0, sy: 1.0, sz: 1.0 });
    nodes.insert(
        "rep".into(),
        GeoNodeKind::RepeatZone {
            initial: "init".into(),
            body_nodes: shift_body(),
            state_param: "state".into(),
            body_output: "move_step".into(),
            iterations: 3,
        },
    );
    let g = GeometryNodeGraph { nodes, output_node: "rep".into() };
    let m = mesh_of(eval(&g, "rep"));
    let cx: f64 = m.verts.iter().map(|v| v.x).sum::<f64>() / m.verts.len() as f64;
    assert!((cx - 3.0).abs() < 1e-9, "3 repeat iterations shift +3: cx={cx}");
}

#[test]
fn kmot_sim16_simulation_zone_skip_scales_dt_and_frames() {
    // skip_frames=1 over 4 steps: body runs twice with sim_dt=2*dt each.
    // Body shifts by sim_frame-independent +1 per run -> total +2 (vs +4 unskipped).
    let mut nodes = BTreeMap::new();
    nodes.insert("init".into(), GeoNodeKind::Cube { sx: 1.0, sy: 1.0, sz: 1.0 });
    nodes.insert(
        "sim".into(),
        GeoNodeKind::SimulationZone {
            initial: "init".into(),
            step_nodes: shift_body(),
            state_param: "state".into(),
            step_output: "move_step".into(),
            steps: 4,
            dt: 1.0 / 24.0,
            skip_frames: 1,
        },
    );
    let g = GeometryNodeGraph { nodes, output_node: "sim".into() };
    let m = mesh_of(eval(&g, "sim"));
    let cx: f64 = m.verts.iter().map(|v| v.x).sum::<f64>() / m.verts.len() as f64;
    assert!((cx - 2.0).abs() < 1e-9, "skip=1 halves body runs: cx={cx}");
}

#[test]
fn kmot_sim16_for_each_element_point_and_face() {
    // Body: translate the single-element mesh by +2x; joined output keeps all elements.
    let mut body = BTreeMap::new();
    body.insert("ext".into(), GeoNodeKind::ExternalMesh { input_key: "input".into() });
    body.insert(
        "t".into(),
        GeoNodeKind::Transform {
            input: "ext".into(),
            translate: [2.0, 0.0, 0.0],
            rotate_deg: [0.0; 3],
            scale: [1.0; 3],
        },
    );
    let mut nodes = BTreeMap::new();
    nodes.insert("base".into(), GeoNodeKind::Cube { sx: 2.0, sy: 2.0, sz: 2.0 });
    nodes.insert(
        "each_pt".into(),
        GeoNodeKind::ForEachElement {
            input: "base".into(),
            domain: "point".into(),
            body_nodes: body.clone(),
            body_output: "t".into(),
        },
    );
    nodes.insert(
        "each_face".into(),
        GeoNodeKind::ForEachElement {
            input: "base".into(),
            domain: "face".into(),
            body_nodes: body,
            body_output: "t".into(),
        },
    );
    let g = GeometryNodeGraph { nodes: nodes.clone(), output_node: "each_pt".into() };
    let base = mesh_of(eval(&g, "base"));
    let pts = mesh_of(eval(&g, "each_pt"));
    assert_eq!(pts.verts.len(), base.verts.len(), "point domain keeps one vert per element");
    for (a, b) in pts.verts.iter().zip(base.verts.iter()) {
        assert!(((a.x - b.x) - 2.0).abs() < 1e-9 && (a.y - b.y).abs() < 1e-9);
    }
    let faces = mesh_of(eval(&g, "each_face"));
    assert_eq!(faces.faces.len(), base.faces.len(), "face domain keeps one face per element");
    assert_eq!(faces.verts.len(), base.faces.iter().map(|f| f.verts.len()).sum::<usize>());
    // Bad domain rejected.
    let mut bad_nodes = nodes.clone();
    bad_nodes.insert(
        "bad".into(),
        GeoNodeKind::ForEachElement {
            input: "base".into(),
            domain: "edge".into(),
            body_nodes: BTreeMap::new(),
            body_output: "x".into(),
        },
    );
    let gb = GeometryNodeGraph { nodes: bad_nodes, output_node: "bad".into() };
    assert!(gb.evaluate_mesh(&BTreeMap::new()).unwrap_err().contains("[CHECK]"));
}

#[test]
fn kmot_sim16_xpbd_coloring_pins_and_bend() {
    // Grid sheet via Grid primitive -> XpbdSolver with pin + coloring + bend.
    let mut nodes = BTreeMap::new();
    nodes.insert(
        "sheet".into(),
        GeoNodeKind::Grid { size_x: 1.0, size_y: 1.0, verts_x: 4, verts_y: 4, thickness: 0.0 },
    );
    let xpbd = |coloring: bool, bend: f64, pinned: Vec<usize>| GeoNodeKind::XpbdSolver {
        mesh: "sheet".into(),
        steps: 40,
        dt: 1.0 / 60.0,
        gravity: [0.0, 0.0, -9.81],
        stiffness: 0.95,
        damping: 0.05,
        pin_top: false,
        floor_z: Some(-0.6),
        iterations: 4,
        pinned_indices: pinned,
        bend_stiffness: bend,
        friction: 0.4,
        constraint_coloring: coloring,
        collider: None,
    };
    nodes.insert("plain".into(), xpbd(false, 0.0, vec![]));
    nodes.insert("colored".into(), xpbd(true, 0.0, vec![]));
    nodes.insert("bent".into(), xpbd(true, 0.8, vec![0]));
    let g = GeometryNodeGraph { nodes, output_node: "plain".into() };
    let sheet = mesh_of(eval(&g, "sheet"));
    let plain = mesh_of(eval(&g, "plain"));
    let colored = mesh_of(eval(&g, "colored"));
    // Gravity settles the sheet (z drops, floor respected).
    let zmin = |m: &PolyMesh| m.verts.iter().map(|v| v.z).fold(f64::INFINITY, f64::min);
    assert!(zmin(&plain) <= -0.59 && zmin(&plain) >= -0.61, "floor clamp: {}", zmin(&plain));
    assert!(plain.verts.iter().all(|v| v.is_finite()));
    // Coloring changes only constraint order, still settles on the floor.
    assert!(zmin(&colored) <= -0.59);
    // Bend + pin: vertex 0 stays at its sheet position exactly.
    let bent = mesh_of(eval(&g, "bent"));
    assert!(
        (bent.verts[0] - sheet.verts[0]).len() < 1e-9,
        "pinned vertex must not move: {:?} vs {:?}",
        bent.verts[0],
        sheet.verts[0]
    );
    assert!(bent.verts.iter().all(|v| v.is_finite()));
    // Coloring validity: edges sharing a vertex never share a color.
    let colors = graph::color_distance_constraints(&sheet);
    let mut edges = std::collections::BTreeSet::new();
    for f in &sheet.faces {
        let k = f.verts.len();
        for i in 0..k {
            let a = f.verts[i];
            let b = f.verts[(i + 1) % k];
            if a != b {
                edges.insert((a.min(b), a.max(b)));
            }
        }
    }
    let edges: Vec<(usize, usize)> = edges.into_iter().collect();
    assert_eq!(colors.len(), edges.len());
    for i in 0..edges.len() {
        for j in i + 1..edges.len() {
            let share = edges[i].0 == edges[j].0
                || edges[i].0 == edges[j].1
                || edges[i].1 == edges[j].0
                || edges[i].1 == edges[j].1;
            if share {
                assert_ne!(colors[i], colors[j], "adjacent edges {i}/{j} share color");
            }
        }
    }
    assert!(*colors.iter().max().unwrap() >= 2, "grid needs multiple colors");

    // True XPBD dihedral-angle bend + mesh obstacle collider drape test.
    let mut nodes_col = BTreeMap::new();
    nodes_col.insert(
        "sheet".into(),
        GeoNodeKind::Grid { size_x: 1.5, size_y: 1.5, verts_x: 6, verts_y: 6, thickness: 0.0 },
    );
    nodes_col.insert(
        "cloth".into(),
        GeoNodeKind::Transform {
            input: "sheet".into(),
            translate: [0.0, 0.0, 0.7],
            rotate_deg: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    );
    nodes_col.insert(
        "ball".into(),
        GeoNodeKind::UvSphere { radius: 0.4, u_segs: 12, v_segs: 8 },
    );
    nodes_col.insert(
        "drape".into(),
        GeoNodeKind::XpbdSolver {
            mesh: "cloth".into(),
            steps: 70,
            dt: 1.0 / 60.0,
            gravity: [0.0, 0.0, -9.81],
            stiffness: 0.9,
            damping: 0.04,
            pin_top: false,
            floor_z: Some(-1.0),
            iterations: 6,
            pinned_indices: vec![],
            bend_stiffness: 0.2,
            friction: 0.65,
            constraint_coloring: false,
            collider: Some("ball".into()),
        },
    );
    let gc = GeometryNodeGraph { nodes: nodes_col, output_node: "drape".into() };
    let draped = mesh_of(eval(&gc, "drape"));
    let center_v = draped.verts[2 * 6 + 2];
    let max_z = draped.verts.iter().map(|v| v.z).fold(f64::NEG_INFINITY, f64::max);
    let corner_z = draped.verts[0].z;
    // Cloth stays outside the r=0.4 sphere (cap max_z > 0.32) while free corners drape below it.
    assert!(
        max_z > 0.32 && corner_z < max_z - 0.15 && center_v.len() >= 0.37,
        "cloth must drape over r=0.4 collider sphere: max_z={max_z}, center_v={center_v:?}, corner_z={corner_z}"
    );
}
