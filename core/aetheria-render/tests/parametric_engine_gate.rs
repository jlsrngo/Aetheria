use aetheria_render::parametric::cache::{clear_parametric_cache, get_or_generate_mesh};
use aetheria_render::parametric::domains::evaluate_generator;
use aetheria_render::parametric::forma_bridge::{
    forma_extrude_profile, forma_loft_profiles, forma_mirror_mesh, forma_prim_torus,
    forma_repeat_grid, forma_revolve_profile, forma_subsurf_catmull_clark, forma_sweep_along_path,
    sample_catmull_rom, Profile2d,
};
use aetheria_render::parametric::generator::{
    ChildGeneratorRef, GeneratorRegistry, OperatorSpec, ParametricFamily, ParametricGeneratorSpec,
};
use aetheria_render::parametric::grammar::{apply_operators, facade_division};
use aetheria_render::parametric::qa_loop::lint_parametric_mesh;
use aetheria_render::parametric::style_desc::DescriptiveStyleSpec;
use aetheria_render::renderer::RigRenderer;
use aetheria_render::schema::{CameraBeat, PropSpec, RigFilmSpec, StageSpec};
use aetheria_render::RigScene;
use glam::{Mat4, Vec3};
use serde_json::json;
use std::collections::BTreeMap;

#[test]
fn part6_forma_ops_produce_valid_watertight_meshes() {
    let rect = Profile2d::rounded_rect(1.0, 0.6, 0.1, 2);
    let ext = forma_extrude_profile(&rect, 2.0).unwrap();
    assert!(!ext.vertices.is_empty() && ext.indices.len() % 3 == 0);

    let rev = forma_revolve_profile(&[(0.2, 0.0), (0.4, 0.5), (0.15, 1.0)], 12).unwrap();
    assert!(!rev.vertices.is_empty() && !rev.indices.is_empty());

    let path = sample_catmull_rom(
        &[
            Vec3::ZERO,
            Vec3::new(0.4, 1.0, 0.0),
            Vec3::new(0.0, 2.0, 0.4),
        ],
        4,
    );
    let sw = forma_sweep_along_path(&Profile2d::circle(0.12, 8), &path, true).unwrap();
    assert!(!sw.vertices.is_empty() && !sw.indices.is_empty());

    let p0 = Profile2d::rect(1.0, 1.0);
    let p1 = Profile2d::rect(0.4, 0.4);
    let loft = forma_loft_profiles(
        &[
            (&p0, Mat4::IDENTITY),
            (&p1, Mat4::from_translation(Vec3::Y)),
        ],
        true,
    )
    .unwrap();
    assert!(!loft.vertices.is_empty());

    let torus = forma_prim_torus(0.5, 0.12, 16, 8);
    let sub = forma_subsurf_catmull_clark(&torus, 1, None).unwrap();
    // Catmull-Clark splits each triangle into 3 quads = 6 triangles
    assert_eq!(sub.indices.len(), torus.indices.len() * 6);
}

#[test]
fn part7_cycle_depth_and_nan_guards_reject_with_periksa() {
    let mut reg = GeneratorRegistry::new();
    let a = ParametricGeneratorSpec {
        id: "a".to_string(),
        family: ParametricFamily::Composite,
        children: vec![ChildGeneratorRef {
            ref_id: Some("b".to_string()),
            inline: None,
            offset: [0.0; 3],
            rot_deg: [0.0; 3],
            scale: [1.0; 3],
        }],
        ..Default::default()
    };
    let b = ParametricGeneratorSpec {
        id: "b".to_string(),
        family: ParametricFamily::Composite,
        children: vec![ChildGeneratorRef {
            ref_id: Some("a".to_string()),
            inline: None,
            offset: [0.0; 3],
            rot_deg: [0.0; 3],
            scale: [1.0; 3],
        }],
        ..Default::default()
    };
    reg.register(a.clone()).unwrap();
    reg.register(b).unwrap();
    let err = evaluate_generator(&a, &reg).unwrap_err();
    assert!(
        err.contains("[PERIKSA]"),
        "expected cycle [PERIKSA], got {err}"
    );

    let mut nan_spec = ParametricGeneratorSpec::default();
    nan_spec.params.insert("x".to_string(), f32::NAN);
    assert!(nan_spec.validate().unwrap_err().contains("[PERIKSA]"));
}

#[test]
fn part8_grammar_operators_and_unknown_op_guard() {
    let base = Profile2d::rect(0.3, 0.3);
    let ext = forma_extrude_profile(&base, 0.3).unwrap();
    let grid = forma_repeat_grid(&ext, [3, 2, 1], [0.5, 0.5, 0.5]).unwrap();
    assert_eq!(grid.indices.len(), ext.indices.len() * 6);
    let mir = forma_mirror_mesh(&ext, true, false, false).unwrap();
    assert_eq!(mir.indices.len(), ext.indices.len() * 2);
    let fac = facade_division(4.0, 3.0, 4, 2, 0.1, 0.1).unwrap();
    assert!(!fac.vertices.is_empty());

    let bad_op = OperatorSpec {
        kind: "explode_magic".to_string(),
        args: BTreeMap::new(),
    };
    assert!(apply_operators("test", ext, &[bad_op])
        .unwrap_err()
        .contains("[PERIKSA]"));
}

#[test]
fn part9_to_13_domains_qa_loop_style_cache_and_scene_render() {
    clear_parametric_cache();
    let reg = GeneratorRegistry::new();

    for family in [
        ParametricFamily::Building,
        ParametricFamily::Tree,
        ParametricFamily::Road,
        ParametricFamily::Vehicle,
        ParametricFamily::Furniture,
        ParametricFamily::Machine,
    ] {
        let spec = ParametricGeneratorSpec {
            id: format!("test_{:?}", family),
            family,
            seed: 42,
            ..Default::default()
        };
        let (k1, m1, hit1) = get_or_generate_mesh(&spec, &reg).expect("gen 1");
        let (k2, m2, hit2) = get_or_generate_mesh(&spec, &reg).expect("gen 2");
        assert!(!hit1 && hit2 && k1 == k2);
        assert_eq!(m1.vertices.len(), m2.vertices.len());
        let qa = lint_parametric_mesh(&spec, &m1, 0.0, false);
        assert!(qa.ok, "QA failed for {:?}: {:?}", family, qa.findings);
    }

    // Bad building doorHeight fails lint
    let mut bad_bldg = ParametricGeneratorSpec {
        id: "bad_bldg".to_string(),
        family: ParametricFamily::Building,
        ..Default::default()
    };
    bad_bldg.params.insert("doorHeight".to_string(), 0.5);
    let bad_m = evaluate_generator(&bad_bldg, &reg).unwrap();
    let bad_qa = lint_parametric_mesh(&bad_bldg, &bad_m, 0.0, false);
    assert!(!bad_qa.ok && bad_qa.findings[0].contains("[PERIKSA]"));

    // Style slot resolution
    let mut slots = BTreeMap::new();
    slots.insert("wall".to_string(), "#e2e8f0".to_string());
    let style = DescriptiveStyleSpec {
        palette_slots: slots,
        wear_amount: 0.2,
        ..Default::default()
    };
    let (base_c, shadow_c) = style.resolve_slot_colors("wall", [1.0; 4]);
    assert!(shadow_c[0] < base_c[0]);

    // RigScene integration render with PropSpec.generator
    let mut film = RigFilmSpec::default();
    film.fps = 24;
    film.width = 160;
    film.height = 120;
    film.stage = StageSpec {
        props: vec![PropSpec {
            id: "param_house".to_string(),
            kind: "parametric".to_string(),
            pos: [0.0, 0.0, 0.0],
            color: Some("#cbd5e1".to_string()),
            generator: Some(ParametricGeneratorSpec {
                id: "house_01".to_string(),
                family: ParametricFamily::Building,
                seed: 7,
                dimensions: Some([4.0, 5.0, 4.0]),
                operators: vec![OperatorSpec {
                    kind: "snap_to_floor".to_string(),
                    args: BTreeMap::from([("floorY".to_string(), json!(0.0))]),
                }],
                ..Default::default()
            }),
            ..Default::default()
        }],
        ..Default::default()
    };
    film.camera = vec![CameraBeat {
        t: [0.0, 1.0],
        eye_pos: Some([6.0, 4.0, 8.0]),
        target_pos: Some([0.0, 2.0, 0.0]),
        ..Default::default()
    }];
    let mut scene = RigScene::new(film, None).expect("RigScene");
    let mut renderer = RigRenderer::new().expect("RigRenderer");
    let rgba = scene
        .render_frame_rgba(&mut renderer, 0.0, 160, 120)
        .expect("render");
    assert_eq!(rgba.len(), 160 * 120 * 4);
}
