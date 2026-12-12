use super::super::*;
use crate::core::attributes::AttributeStorage;
use crate::core::model::geometry_set::VolumeGrid;
use crate::core::PolyMesh;
use std::collections::{BTreeMap, BTreeSet};

fn grid_const(dims: [usize; 3], val: f32) -> VolumeGrid {
    VolumeGrid::new(
        crate::core::math::Vec3::ZERO,
        0.5,
        dims,
        vec![val; dims[0] * dims[1] * dims[2]],
    )
    .unwrap()
}

#[test]
fn bundle_list_and_closure_nodes_evaluate_deterministically() {
    let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
    nodes.insert(
        "box_a".into(),
        GeoNodeKind::Cube {
            sx: 1.0,
            sy: 1.0,
            sz: 1.0,
        },
    );
    nodes.insert(
        "sphere_b".into(),
        GeoNodeKind::UvSphere {
            radius: 0.4,
            u_segs: 8,
            v_segs: 6,
        },
    );
    let mut entries_a = BTreeMap::new();
    entries_a.insert("hero".into(), "box_a".into());
    nodes.insert(
        "bundle_a".into(),
        GeoNodeKind::CombineBundle { entries: entries_a },
    );

    let mut entries_b = BTreeMap::new();
    entries_b.insert("prop".into(), "sphere_b".into());
    nodes.insert(
        "bundle_b".into(),
        GeoNodeKind::CombineBundle { entries: entries_b },
    );

    nodes.insert(
        "joined_bundle".into(),
        GeoNodeKind::JoinBundle {
            bundles: vec!["bundle_a".into(), "bundle_b".into()],
        },
    );
    nodes.insert(
        "sep_hero".into(),
        GeoNodeKind::SeparateBundle {
            bundle: "joined_bundle".into(),
            key: "hero".into(),
        },
    );

    nodes.insert(
        "list".into(),
        GeoNodeKind::CombineList {
            items: vec!["box_a".into(), "sphere_b".into()],
        },
    );
    nodes.insert(
        "item_1".into(),
        GeoNodeKind::GetListItem {
            list: "list".into(),
            index: 1,
        },
    );

    let mut body = BTreeMap::new();
    body.insert(
        "shifted".into(),
        GeoNodeKind::Transform {
            input: "geom".into(),
            translate: [2.0, 0.0, 0.0],
            rotate_deg: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    );
    nodes.insert(
        "shift_closure".into(),
        GeoNodeKind::Closure {
            input_param: "geom".into(),
            body_nodes: body,
            output_node: "shifted".into(),
        },
    );
    nodes.insert(
        "eval_closure".into(),
        GeoNodeKind::EvaluateClosure {
            closure: "shift_closure".into(),
            input: "sep_hero".into(),
        },
    );

    let graph = GeometryNodeGraph {
        nodes,
        output_node: "eval_closure".into(),
    };
    let shifted_mesh = graph.evaluate_mesh(&BTreeMap::new()).unwrap();
    let cx = shifted_mesh.verts.iter().map(|v| v.x).sum::<f64>() / shifted_mesh.verts.len() as f64;
    assert!((cx - 2.0).abs() < 1e-6, "closure should translate x by +2, got {cx}");

    let list_item = graph
        .eval_node("item_1", &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
        .unwrap();
    assert!(matches!(list_item, GeoValue::Mesh(_)));
}

#[test]
fn volume_grid_17_operators_compute_expected_fields() {
    let mut nodes: BTreeMap<String, GeoNodeKind> = BTreeMap::new();
    nodes.insert(
        "sph".into(),
        GeoNodeKind::SdfSphereVolume {
            center: [0.0, 0.0, 0.0],
            radius: 0.8,
            voxel_size: 0.25,
            padding: 0.5,
        },
    );
    nodes.insert(
        "boxv".into(),
        GeoNodeKind::SdfBoxVolume {
            min: [-0.4, -0.4, -0.4],
            max: [0.6, 0.6, 0.6],
            voxel_size: 0.25,
            padding: 0.5,
        },
    );
    nodes.insert(
        "clipped".into(),
        GeoNodeKind::GridClip {
            volume: "sph".into(),
            min: 0.0,
            max: 0.5,
        },
    );
    nodes.insert(
        "advected".into(),
        GeoNodeKind::GridAdvect {
            volume: "sph".into(),
            velocity: [1.0, 0.0, 0.0],
            dt: 0.5,
        },
    );
    nodes.insert(
        "grad_mag".into(),
        GeoNodeKind::GridGradient {
            volume: "sph".into(),
            axis: "magnitude".into(),
        },
    );
    nodes.insert(
        "curl".into(),
        GeoNodeKind::GridCurl {
            vx: "sph".into(),
            vy: "boxv".into(),
            vz: "sph".into(),
        },
    );
    nodes.insert(
        "div".into(),
        GeoNodeKind::GridDivergence {
            vx: "sph".into(),
            vy: "boxv".into(),
            vz: "sph".into(),
        },
    );
    nodes.insert(
        "lap".into(),
        GeoNodeKind::GridLaplacian { volume: "sph".into() },
    );
    nodes.insert(
        "mean".into(),
        GeoNodeKind::GridMean {
            volume: "sph".into(),
            iterations: 1,
        },
    );
    nodes.insert(
        "median".into(),
        GeoNodeKind::GridMedian { volume: "sph".into() },
    );
    nodes.insert(
        "poisson".into(),
        GeoNodeKind::GridPoisson {
            rhs: "sph".into(),
            iterations: 8,
        },
    );
    nodes.insert(
        "pruned".into(),
        GeoNodeKind::GridPrune {
            volume: "sph".into(),
            threshold: 0.2,
        },
    );
    nodes.insert(
        "dilated".into(),
        GeoNodeKind::GridDilate {
            volume: "sph".into(),
            iterations: 1,
        },
    );
    nodes.insert(
        "eroded".into(),
        GeoNodeKind::GridErode {
            volume: "sph".into(),
            iterations: 1,
        },
    );
    nodes.insert(
        "bool_union".into(),
        GeoNodeKind::GridTopologyBoolean {
            a: "sph".into(),
            b: "boxv".into(),
            op: "union".into(),
        },
    );
    nodes.insert(
        "sampled_adv".into(),
        GeoNodeKind::GridSample {
            volume: "advected".into(),
            position: [0.5, 0.0, 0.0],
        },
    );
    nodes.insert(
        "active_dil".into(),
        GeoNodeKind::GridVoxelInfo {
            volume: "dilated".into(),
        },
    );
    nodes.insert(
        "active_ero".into(),
        GeoNodeKind::GridVoxelInfo {
            volume: "eroded".into(),
        },
    );
    nodes.insert(
        "resampled".into(),
        GeoNodeKind::GridResample {
            volume: "sph".into(),
            voxel_size: 0.5,
        },
    );
    nodes.insert(
        "math_mul".into(),
        GeoNodeKind::GridMath {
            a: "sph".into(),
            b: None,
            op: "mul".into(),
            scalar: 2.0,
        },
    );

    let graph = GeometryNodeGraph {
        nodes,
        output_node: "sph".into(),
    };
    let eval = |id: &str| {
        graph
            .eval_node(id, &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
            .unwrap_or_else(|e| panic!("node {id}: {e}"))
    };

    let GeoValue::Volume(clip) = eval("clipped") else { unreachable!() };
    assert!(clip.density.iter().all(|&v| v <= 0.5 + 1e-6));

    let GeoValue::Float(adv_center) = eval("sampled_adv") else { unreachable!() };
    assert!(adv_center > 0.7, "advected sphere center should have high density at x=0.5, got {adv_center}");

    let GeoValue::Float(n_dil) = eval("active_dil") else { unreachable!() };
    let GeoValue::Float(n_ero) = eval("active_ero") else { unreachable!() };
    assert!(n_dil > n_ero, "dilated active voxels ({n_dil}) must exceed eroded ({n_ero})");

    for id in [
        "grad_mag",
        "curl",
        "div",
        "lap",
        "mean",
        "median",
        "poisson",
        "pruned",
        "bool_union",
        "resampled",
        "math_mul",
    ] {
        match eval(id) {
            GeoValue::Volume(v) => assert!(v.density.iter().all(|x| x.is_finite())),
            other => panic!("expected Volume for {id}, got {:?}", std::mem::discriminant(&other)),
        }
    }
    let _ = grid_const([2, 2, 2], 1.0);
}

#[test]
fn simulation_zone_bake_and_import_nodes_work() {
    let mut step_nodes = BTreeMap::new();
    step_nodes.insert(
        "move_step".into(),
        GeoNodeKind::Transform {
            input: "state".into(),
            translate: [1.0, 0.0, 0.0],
            rotate_deg: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
        },
    );

    let mut nodes = BTreeMap::new();
    nodes.insert(
        "init".into(),
        GeoNodeKind::Cube {
            sx: 1.0,
            sy: 1.0,
            sz: 1.0,
        },
    );
    nodes.insert(
        "sim".into(),
        GeoNodeKind::SimulationZone {
            initial: "init".into(),
            step_nodes,
            state_param: "state".into(),
            step_output: "move_step".into(),
            steps: 4,
            dt: 1.0 / 24.0,
        },
    );
    nodes.insert(
        "baked".into(),
        GeoNodeKind::BakeGeometry {
            input: "sim".into(),
            bake_id: "cache_v1".into(),
        },
    );
    let graph = GeometryNodeGraph {
        nodes,
        output_node: "baked".into(),
    };
    let val = graph
        .eval_node("baked", &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
        .unwrap();
    match val {
        GeoValue::Attributed { mesh, attributes } => {
            let cx = mesh.verts.iter().map(|v| v.x).sum::<f64>() / mesh.verts.len() as f64;
            assert!((cx - 4.0).abs() < 1e-6, "4 steps of +1 X shift should yield cx=4.0, got {cx}");
            assert!(matches!(
                attributes.get("bake_hash").unwrap().storage,
                AttributeStorage::Float(_)
            ));
        }
        _ => panic!("expected Attributed mesh from BakeGeometry"),
    }

    // Temp import files
    let tmp = std::env::temp_dir().join(format!("aetheria_geonode_imports_{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();

    let obj_p = tmp.join("tri.obj");
    std::fs::write(&obj_p, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
    let stl_p = tmp.join("tri.stl");
    std::fs::write(
        &stl_p,
        "solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid t\n",
    )
    .unwrap();
    let csv_p = tmp.join("pts.csv");
    std::fs::write(&csv_p, "x,y,z\n0.0,1.0,2.0\n3.0,4.0,5.0\n").unwrap();
    let txt_p = tmp.join("notes.txt");
    std::fs::write(&txt_p, "alpha\nbeta\ngamma\n").unwrap();
    let ply_p = tmp.join("tri.ply");
    std::fs::write(
        &ply_p,
        "ply\nformat ascii 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n0 0 0\n1 0 0\n0 1 0\n3 0 1 2\n",
    )
    .unwrap();

    let mut imp_nodes = BTreeMap::new();
    imp_nodes.insert("obj".into(), GeoNodeKind::ImportObj { path: obj_p.to_string_lossy().into() });
    imp_nodes.insert("stl".into(), GeoNodeKind::ImportStl { path: stl_p.to_string_lossy().into() });
    imp_nodes.insert("csv".into(), GeoNodeKind::ImportCsv { path: csv_p.to_string_lossy().into() });
    imp_nodes.insert("txt".into(), GeoNodeKind::ImportText { path: txt_p.to_string_lossy().into() });
    imp_nodes.insert("ply".into(), GeoNodeKind::ImportPly { path: ply_p.to_string_lossy().into() });
    let imp_graph = GeometryNodeGraph {
        nodes: imp_nodes,
        output_node: "obj".into(),
    };
    let eval_imp = |id: &str| {
        imp_graph
            .eval_node(id, &BTreeMap::new(), &mut BTreeSet::new(), &mut BTreeMap::new())
            .unwrap()
    };
    assert!(matches!(eval_imp("obj"), GeoValue::Mesh(ref m) if m.faces.len() == 1));
    assert!(matches!(eval_imp("stl"), GeoValue::Mesh(ref m) if m.faces.len() == 1));
    assert!(matches!(eval_imp("ply"), GeoValue::Mesh(ref m) if m.faces.len() == 1 && m.verts.len() == 3));
    assert!(matches!(eval_imp("csv"), GeoValue::Points(ref pts) if pts.len() == 2));
    match eval_imp("txt") {
        GeoValue::Bundle(b) => {
            assert!(matches!(b.get("line_count"), Some(GeoValue::Float(n)) if (*n - 3.0).abs() < 1e-9));
        }
        _ => panic!("expected Bundle from ImportText"),
    }

    let _ = std::fs::remove_dir_all(&tmp);
    let _ = PolyMesh::new();
}
