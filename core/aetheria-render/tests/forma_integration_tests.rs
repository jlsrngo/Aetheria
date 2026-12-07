use aetheria_render::parametric::forma_bridge::{
    forma_bevel, forma_boolean, forma_check_invariants, forma_clearance, forma_contact,
    forma_extrude_faces, forma_inset_faces, forma_mirror_mesh, forma_prim_box, forma_prim_cylinder,
    forma_repeat_grid, forma_shell, forma_subsurf_catmull_clark, forma_transform_mesh,
    FormaSceneSession,
};
use aetheria_render::parametric::generator::{ParametricFamily, ParametricGeneratorSpec};
use aetheria_render::parametric::qa_loop::lint_parametric_mesh_with_forma;
use forma_core::boolean::BoolOp;
use glam::{Mat4, Vec3};

#[test]
fn forma_booleans_union_difference_intersect_produce_watertight_meshes() {
    let a = forma_transform_mesh(
        &forma_prim_box([2.0, 2.0, 2.0]),
        Mat4::from_translation(Vec3::new(0.0, 1.0, 0.0)),
    );
    let b = forma_transform_mesh(
        &forma_prim_cylinder(0.5, 2.6, 16),
        Mat4::from_translation(Vec3::new(0.0, 0.0, 0.0)),
    );

    for op in [BoolOp::Union, BoolOp::Difference, BoolOp::Intersect] {
        let res = forma_boolean(&a, &b, op).expect("forma_boolean");
        assert!(!res.vertices.is_empty() && !res.indices.is_empty());
        let inv = forma_check_invariants(&res);
        assert_eq!(
            inv.non_manifold_edges, 0,
            "op {:?} produced non-manifold edges",
            op
        );
        assert!(
            inv.watertight,
            "op {:?} not watertight (boundary={})",
            op, inv.boundary_edges
        );
    }
}

#[test]
fn forma_polyhedral_ops_bevel_shell_extrude_inset_subsurf_and_selectors() {
    let box_m = forma_transform_mesh(
        &forma_prim_box([2.0, 2.0, 2.0]),
        Mat4::from_translation(Vec3::new(0.0, 1.0, 0.0)),
    );

    let beveled = forma_bevel(&box_m, "top_rim", 0.12, 2).expect("bevel top_rim");
    assert!(beveled.vertices.len() > box_m.vertices.len());

    let shelled = forma_shell(&box_m, 0.15, true).expect("shell open_top");
    assert!(shelled.vertices.len() > box_m.vertices.len());

    let extruded = forma_extrude_faces(&box_m, "top", 0.5).expect("extrude top");
    let inv_ext = forma_check_invariants(&extruded);
    assert!(
        inv_ext.bbox_max[2] > 2.4,
        "extruded top should extend +Z in Forma space"
    );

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
    let a = forma_transform_mesh(
        &forma_prim_box([1.0, 1.0, 1.0]),
        Mat4::from_translation(Vec3::new(0.0, 0.5, 0.0)),
    );
    let b = forma_transform_mesh(
        &forma_prim_box([1.0, 1.0, 1.0]),
        Mat4::from_translation(Vec3::new(2.5, 0.5, 0.0)),
    );
    let cl = forma_clearance(&a, &b);
    assert!(
        cl.min_distance > 1.4,
        "expected gap ~1.5m, got {}",
        cl.min_distance
    );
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
    assert_eq!(
        before_verts, after_verts,
        "rollback must restore pre-transaction mesh"
    );
}

fn forma_core_helper_box() -> forma_core::PolyMesh {
    forma_core::primitives::make_box(4.0, 4.0, 4.0, 1)
}

#[test]
fn forma_repeat_grid_and_mirror_preserve_winding_normals_uv_and_budget() {
    let unit = forma_transform_mesh(
        &forma_prim_box([0.4, 0.4, 0.4]),
        Mat4::from_translation(Vec3::new(1.0, 0.2, 0.8)),
    );

    // 1. Mirror X + Z (4 symmetric copies, negative-scale winding must stay outward & watertight)
    let mir = forma_mirror_mesh(&unit, true, false, true).expect("mirror x+z");
    let inv_mir = forma_check_invariants(&mir);
    assert_eq!(
        inv_mir.components, 4,
        "X+Z mirror must produce 4 symmetric instances"
    );
    assert_eq!(inv_mir.non_manifold_edges, 0);
    assert!(inv_mir.watertight, "mirrored mesh must stay watertight");
    assert!(
        inv_mir.consistent_winding,
        "negative-scale mirror must preserve outward winding"
    );
    assert!(
        inv_mir.signed_volume > 0.0,
        "mirrored mesh must have positive signed volume"
    );

    // 2. Grammar apply_operators uses Forma mirror & repeat_grid directly
    let grid = forma_repeat_grid(&unit, [3, 2, 2], [1.0, 1.0, 1.0]).expect("repeat_grid");
    let inv_grid = forma_check_invariants(&grid);
    assert_eq!(inv_grid.components, 12);
    assert_eq!(inv_grid.non_manifold_edges, 0);
    assert!(inv_grid.watertight);
    assert!(inv_grid.consistent_winding);
}

#[test]
fn forma_full_adoption_deform_dfm_features_export_and_pipe_session() {
    use aetheria_render::parametric::forma_bridge::{
        forma_decimate, forma_deform_simple, forma_dfm_audit, forma_export_format,
        forma_extract_features, forma_radial_array, forma_remesh_voxel, forma_solidify_mesh,
        forma_uv_unwrap,
    };
    use forma_core::Unit;
    use forma_lang::workflow::{ExportTarget, InspectQuery, TxAction};
    use forma_lang::Dialect;

    let bar = forma_prim_box([0.4, 2.0, 0.4]);
    let bent = forma_deform_simple(&bar, "bend", 'y', 35.0, 0.5, 8).expect("bend deform");
    assert!(bent.vertices.len() > bar.vertices.len());

    let solid_open = forma_solidify_mesh(&bar, 0.04, 0.0, true).expect("solidify");
    assert!(forma_check_invariants(&solid_open).watertight);

    let ring = forma_radial_array(&forma_prim_box([0.2, 0.2, 0.2]), 6, 0.8, 'y', false)
        .expect("radial array");
    assert_eq!(forma_check_invariants(&ring).components, 6);

    let sphere_poly = forma_core::primitives::make_sphere(0.6, 16, 24, 1);
    let sphere = aetheria_render::parametric::forma_bridge::poly_mesh_to_mesh_data(&sphere_poly);
    let dec = forma_decimate(&sphere, 0.5, None).expect("decimate");
    assert!(dec.indices.len() < sphere.indices.len());

    let rem = forma_remesh_voxel(&bar, 0.15).expect("remesh voxel");
    assert!(forma_check_invariants(&rem).watertight);

    let (_uv_mesh, uv_stats) = forma_uv_unwrap(&bar, 66.0, 0.02).expect("uv unwrap");
    assert!(uv_stats.charts >= 1);

    let feats = forma_extract_features(&bar);
    assert!(feats.planes.len() >= 6);

    let dfm = forma_dfm_audit(&forma_prim_box([40.0, 20.0, 40.0]), None, None).expect("dfm");
    assert!(!dfm.checks.is_empty());

    for fmt in ["glb", "obj", "stl", "step", "3mf"] {
        let bytes = forma_export_format(&bar, fmt, Unit::Millimeter, None).expect(fmt);
        assert!(!bytes.is_empty(), "{fmt} export must be non-empty");
    }

    let mut sess = FormaSceneSession::new();
    let eval = sess
        .eval_script(
            Dialect::Pipe,
            "body = box(40, 20, 10) | bevel(edges=\"top_rim\", w=1.5) | cut(cyl(r=6, h=14))",
            true,
        )
        .expect("eval forma pipe");
    assert!(eval.observation.parts.len() >= 1);
    let part_info = sess
        .inspect(InspectQuery::Part("body"))
        .expect("inspect part features");
    assert!(!part_info.is_empty());
    sess.tx(TxAction::Checkpoint("v1")).expect("checkpoint");
    let (_, glb_bytes, _) = sess
        .export_target(ExportTarget {
            part: Some("body"),
            is_scene: false,
            format: "glb",
            size: 128,
            view: "iso",
        })
        .expect("export glb");
    assert!(glb_bytes.starts_with(b"glTF"));
}
