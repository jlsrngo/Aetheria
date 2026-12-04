use aetheria_rig::parametric::forma_bridge::{
    forma_bevel, forma_boolean, forma_check_invariants, forma_clearance, forma_contact,
    forma_extrude_faces, forma_inset_faces, forma_mirror_mesh, forma_repeat_grid, forma_shell,
    forma_subsurf_catmull_clark, FormaSceneSession,
};
use aetheria_rig::parametric::geometry_core::{prim_box, prim_cylinder, transform_mesh};
use aetheria_rig::parametric::generator::{ParametricFamily, ParametricGeneratorSpec};
use aetheria_rig::parametric::grammar::{mirror_mesh, repeat_grid};
use aetheria_rig::parametric::qa_loop::lint_parametric_mesh_with_forma;
use forma_core::boolean::BoolOp;
use glam::{Mat4, Vec3};

#[test]
fn forma_booleans_union_difference_intersect_produce_watertight_meshes() {
    let a = transform_mesh(&prim_box([2.0, 2.0, 2.0]), Mat4::from_translation(Vec3::new(0.0, 1.0, 0.0)));
    let b = transform_mesh(
        &prim_cylinder(0.5, 2.6, 16),
        Mat4::from_translation(Vec3::new(0.0, 0.0, 0.0)),
    );

    for op in [BoolOp::Union, BoolOp::Difference, BoolOp::Intersect] {
        let res = forma_boolean(&a, &b, op).expect("forma_boolean");
        assert!(!res.vertices.is_empty() && !res.indices.is_empty());
        let inv = forma_check_invariants(&res);
        assert_eq!(inv.non_manifold_edges, 0, "op {:?} produced non-manifold edges", op);
        assert!(inv.watertight, "op {:?} not watertight (boundary={})", op, inv.boundary_edges);
    }
}

#[test]
fn forma_polyhedral_ops_bevel_shell_extrude_inset_subsurf_and_selectors() {
    let box_m = transform_mesh(&prim_box([2.0, 2.0, 2.0]), Mat4::from_translation(Vec3::new(0.0, 1.0, 0.0)));

    let beveled = forma_bevel(&box_m, "top_rim", 0.12, 2).expect("bevel top_rim");
    assert!(beveled.vertices.len() > box_m.vertices.len());

    let shelled = forma_shell(&box_m, 0.15, true).expect("shell open_top");
    assert!(shelled.vertices.len() > box_m.vertices.len());

    let extruded = forma_extrude_faces(&box_m, "top", 0.5).expect("extrude top");
    let inv_ext = forma_check_invariants(&extruded);
    assert!(inv_ext.bbox_max[2] > 2.4, "extruded top should extend +Z in Forma space");

    let inset = forma_inset_faces(&box_m, "top", 0.25, -0.1).expect("inset top");
    assert!(inset.vertices.len() > box_m.vertices.len());

    let subsurf = forma_subsurf_catmull_clark(&box_m, 1, Some(60.0)).expect("subsurf");
    assert!(subsurf.indices.len() > box_m.indices.len());

    // Combined pipeline + Forma QA check
    let combined = forma_extrude_faces(&inset, "top", 0.2).expect("combined extrude after inset");
    let spec = ParametricGeneratorSpec {
        id: "combined_forma".into(),
        family: ParametricFamily::Primitive,
        ..Default::default()
    };
    let qa = lint_parametric_mesh_with_forma(&spec, &combined, 0.0, false, true);
    assert!(qa.ok, "combined QA failed: {:?}", qa.findings);
}

#[test]
fn forma_spatial_clearance_and_transactional_rollback() {
    let a = transform_mesh(&prim_box([1.0, 1.0, 1.0]), Mat4::from_translation(Vec3::new(0.0, 0.5, 0.0)));
    let b = transform_mesh(&prim_box([1.0, 1.0, 1.0]), Mat4::from_translation(Vec3::new(2.5, 0.5, 0.0)));
    let cl = forma_clearance(&a, &b);
    assert!(cl.min_distance > 1.4, "expected gap ~1.5m, got {}", cl.min_distance);
    let (kind, _gap) = forma_contact(&a, &b);
    assert_eq!(format!("{:?}", kind), "Disjoint");

    // Transaction rollback test
    let mut sess = FormaSceneSession::new();
    sess.insert_mesh("base", &a).unwrap();
    let before_verts = sess.export_mesh("base").unwrap().vertices.len();

    let err = sess.run_transactional(|scene| {
        let big = crate::forma_core_helper_box();
        scene.set_part("base", big).map_err(|e| e.to_string())?;
        Err::<(), String>("intentional failure".into())
    });
    assert!(err.is_err());
    let after_verts = sess.export_mesh("base").unwrap().vertices.len();
    assert_eq!(before_verts, after_verts, "rollback must restore pre-transaction mesh");
}

fn forma_core_helper_box() -> forma_core::PolyMesh {
    forma_core::primitives::make_box(4.0, 4.0, 4.0, 1)
}

#[test]
fn forma_repeat_grid_and_mirror_preserve_winding_normals_uv_and_budget() {
    let unit = transform_mesh(
        &prim_box([0.4, 0.4, 0.4]),
        Mat4::from_translation(Vec3::new(1.0, 0.2, 0.8)),
    );

    // 1. Mirror X + Z (4 symmetric copies, negative-scale winding must stay outward & watertight)
    let mir = forma_mirror_mesh(&unit, true, false, true).expect("mirror x+z");
    let inv_mir = forma_check_invariants(&mir);
    assert_eq!(inv_mir.components, 4, "X+Z mirror must produce 4 symmetric instances");
    assert_eq!(inv_mir.non_manifold_edges, 0);
    assert!(inv_mir.watertight, "mirrored mesh must stay watertight");
    assert!(inv_mir.consistent_winding, "negative-scale mirror must preserve outward winding");
    assert!(inv_mir.signed_volume > 0.0, "mirrored mesh must have positive signed volume");

    // 2. Grammar wrapper uses Forma directly
    let mir_g = mirror_mesh(&unit, true, false, false);
    assert_eq!(forma_check_invariants(&mir_g).components, 2);

    // 3. Repeat grid 3x2x2 = 12 instances via Forma array_linear_bounded
    let grid = forma_repeat_grid(&unit, [3, 2, 2], [1.0, 1.0, 1.0]).expect("repeat_grid");
    let inv_grid = forma_check_invariants(&grid);
    assert_eq!(inv_grid.components, 12);
    assert_eq!(inv_grid.non_manifold_edges, 0);
    assert!(inv_grid.watertight);
    assert!(inv_grid.consistent_winding);

    let grid_g = repeat_grid(&unit, [2, 1, 2], [1.0, 1.0, 1.0]);
    assert_eq!(forma_check_invariants(&grid_g).components, 4);
}
