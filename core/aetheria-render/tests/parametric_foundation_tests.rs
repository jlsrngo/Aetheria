use aetheria_render::mesh::{MeshData, Vertex};
use aetheria_render::parametric::cache::{
    clear_parametric_cache, get_or_generate_mesh, parametric_cache_stats, MAX_CACHE_ENTRIES,
};
use aetheria_render::parametric::domains::evaluate_generator;
use aetheria_render::parametric::generator::{
    ChildGeneratorRef, GeneratorRegistry, OperatorSpec, ParametricFamily, ParametricGeneratorSpec,
    MAX_RECURSION_DEPTH,
};
use aetheria_render::parametric::qa_loop::{lint_parametric_mesh, QaSeverity};
use aetheria_render::parametric::scene_desc::emit_parametric_prop_draw_items;
use aetheria_render::renderer::{DrawItem, RigRenderer};
use aetheria_render::schema::{PropSpec, RigFilmSpec, StageSpec};
use glam::{Quat, Vec3};
use serde_json::json;
use std::collections::BTreeMap;

fn spec_with_op(
    id: &str,
    family: ParametricFamily,
    dims: [f32; 3],
    params: &[(&str, f32)],
) -> ParametricGeneratorSpec {
    let mut map = BTreeMap::new();
    for (k, v) in params {
        map.insert((*k).to_string(), *v);
    }
    ParametricGeneratorSpec {
        id: id.to_string(),
        family,
        dimensions: Some(dims),
        params: map,
        ..Default::default()
    }
}

#[test]
fn geometry_all_primitive_and_surface_shape_kinds_produce_distinct_valid_meshes() {
    let reg = GeneratorRegistry::new();
    let mut signatures = Vec::new();
    for kind in 0..=9 {
        let spec = spec_with_op(
            &format!("shape_{kind}"),
            ParametricFamily::Primitive,
            [1.6, 1.4, 1.2],
            &[
                ("shapeKind", kind as f32),
                ("profileKind", if kind == 5 { 2.0 } else { 0.0 }),
                ("majorR", 0.6),
                ("minorR", 0.2),
            ],
        );
        let mesh = evaluate_generator(&spec, &reg).unwrap_or_else(|e| panic!("kind {kind}: {e}"));
        let qa = lint_parametric_mesh(&spec, &mesh, 0.0, false);
        assert!(qa.ok, "kind {kind} QA failed: {:?}", qa.findings);
        signatures.push((mesh.vertices.len(), mesh.indices.len()));
    }
    // Verify torus (4), extrude (5), revolve (6), sweep (7), loft (8) do NOT fall back to box (0)
    assert_ne!(signatures[4], signatures[0], "torus fell back to box");
    assert_ne!(signatures[5], signatures[0], "extrude fell back to box");
    assert_ne!(signatures[6], signatures[0], "revolve fell back to box");
    assert_ne!(signatures[7], signatures[0], "sweep fell back to box");
    assert_ne!(signatures[8], signatures[0], "loft fell back to box");

    // Unknown shapeKind must fail explicitly
    let bad = spec_with_op(
        "bad_kind",
        ParametricFamily::Primitive,
        [1.0, 1.0, 1.0],
        &[("shapeKind", 99.0)],
    );
    let err = evaluate_generator(&bad, &reg).unwrap_err();
    assert!(err.contains("UNSUPPORTED_CAPABILITY"));
}

#[test]
fn generator_cycle_missing_ref_depth_and_operator_validation() {
    let mut reg = GeneratorRegistry::new();
    let mut a = spec_with_op("gen_a", ParametricFamily::Composite, [1.0, 1.0, 1.0], &[]);
    a.children.push(ChildGeneratorRef {
        ref_id: Some("gen_b".into()),
        inline: None,
        offset: [0.0; 3],
        rot_deg: [0.0; 3],
        scale: [1.0; 3],
    });
    let mut b = spec_with_op("gen_b", ParametricFamily::Composite, [1.0, 1.0, 1.0], &[]);
    b.children.push(ChildGeneratorRef {
        ref_id: Some("gen_a".into()),
        inline: None,
        offset: [0.0; 3],
        rot_deg: [0.0; 3],
        scale: [1.0; 3],
    });
    reg.register(a.clone()).unwrap();
    reg.register(b).unwrap();
    assert!(evaluate_generator(&a, &reg).unwrap_err().contains("cyclic"));

    // Missing reference
    let mut missing = spec_with_op(
        "missing_ref",
        ParametricFamily::Composite,
        [1.0, 1.0, 1.0],
        &[],
    );
    missing.children.push(ChildGeneratorRef {
        ref_id: Some("does_not_exist".into()),
        inline: None,
        offset: [0.0; 3],
        rot_deg: [0.0; 3],
        scale: [1.0; 3],
    });
    assert!(evaluate_generator(&missing, &reg)
        .unwrap_err()
        .contains("unknown child"));

    // Recursion depth limit
    let mut deep = spec_with_op("leaf", ParametricFamily::Primitive, [0.5, 0.5, 0.5], &[]);
    for i in 0..=(MAX_RECURSION_DEPTH + 1) {
        let mut parent = spec_with_op(
            &format!("node_{i}"),
            ParametricFamily::Composite,
            [1.0, 1.0, 1.0],
            &[],
        );
        parent.children.push(ChildGeneratorRef {
            ref_id: None,
            inline: Some(Box::new(deep)),
            offset: [0.0; 3],
            rot_deg: [0.0; 3],
            scale: [1.0; 3],
        });
        deep = parent;
    }
    assert!(evaluate_generator(&deep, &reg)
        .unwrap_err()
        .contains("MAX_RECURSION_DEPTH"));

    // Unsupported operator rejected at validation
    let mut bad_op = spec_with_op("bad_op", ParametricFamily::Primitive, [1.0, 1.0, 1.0], &[]);
    bad_op.operators.push(OperatorSpec {
        kind: "boolean_csg".into(),
        args: BTreeMap::new(),
    });
    assert!(bad_op
        .validate()
        .unwrap_err()
        .contains("UNSUPPORTED_CAPABILITY"));
}

#[test]
fn grammar_operators_and_domain_builders_produce_valid_qa_meshes() {
    let reg = GeneratorRegistry::new();
    for (name, family) in [
        ("bldg", ParametricFamily::Building),
        ("tree", ParametricFamily::Tree),
        ("road", ParametricFamily::Road),
        ("veh", ParametricFamily::Vehicle),
        ("furn", ParametricFamily::Furniture),
        ("mach", ParametricFamily::Machine),
    ] {
        let spec = spec_with_op(name, family, [2.4, 2.6, 2.4], &[]);
        let mesh = evaluate_generator(&spec, &reg).unwrap();
        let qa = lint_parametric_mesh(&spec, &mesh, 0.0, false);
        assert!(qa.ok, "domain {name} failed QA: {:?}", qa.findings);
    }

    // Grammar operators: facade_division & distribute_along_path
    let mut gram = spec_with_op("gram", ParametricFamily::Primitive, [0.4, 0.4, 0.4], &[]);
    gram.operators.push(OperatorSpec {
        kind: "distribute_along_path".into(),
        args: BTreeMap::from([("count".into(), json!(3)), ("stepZ".into(), json!(1.2))]),
    });
    gram.operators.push(OperatorSpec {
        kind: "snap_to_floor".into(),
        args: BTreeMap::from([("floorY".into(), json!(0.0))]),
    });
    let g_mesh = evaluate_generator(&gram, &reg).unwrap();
    assert!(lint_parametric_mesh(&gram, &g_mesh, 0.0, false).ok);
}

#[test]
fn qa_detects_malformed_meshes() {
    let spec = spec_with_op(
        "qa_probe",
        ParametricFamily::Primitive,
        [1.0, 1.0, 1.0],
        &[],
    );

    // Empty mesh
    let empty = MeshData {
        vertices: vec![],
        indices: vec![],
    };
    let r_empty = lint_parametric_mesh(&spec, &empty, 0.0, true);
    assert!(!r_empty.ok);
    assert!(r_empty
        .diagnostics
        .iter()
        .any(|d| d.code == "EMPTY_GEOMETRY" && d.severity == QaSeverity::Error));

    // Duplicate index + NaN + OOB
    let bad = MeshData {
        vertices: vec![
            Vertex {
                pos: [0.0, 0.0, 0.0],
                normal: [0.0, 1.0, 0.0],
                smooth_normal: [0.0, 1.0, 0.0],
                uv: [0.0, 0.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
            },
            Vertex {
                pos: [f32::NAN, 0.0, 0.0],
                normal: [0.0, 1.0, 0.0],
                smooth_normal: [0.0, 1.0, 0.0],
                uv: [0.0, 0.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
            },
            Vertex {
                pos: [1.0, 0.0, 0.0],
                normal: [0.0, 0.0, 0.0],
                smooth_normal: [0.0, 1.0, 0.0],
                uv: [0.0, 0.0],
                tangent: [1.0, 0.0, 0.0, 1.0],
            },
        ],
        indices: vec![0, 0, 2, 0, 1, 99],
    };
    let r_bad = lint_parametric_mesh(&spec, &bad, 0.0, true);
    assert!(!r_bad.ok);
    assert!(r_bad
        .diagnostics
        .iter()
        .any(|d| d.code == "NON_FINITE_VERTEX"));
    assert!(r_bad
        .diagnostics
        .iter()
        .any(|d| d.code == "DEGENERATE_TRIANGLE_INDICES"));
    assert!(r_bad
        .diagnostics
        .iter()
        .any(|d| d.code == "INDEX_OUT_OF_BOUNDS"));
}

#[test]
fn cache_invalidation_seed_version_dependency_and_eviction() {
    clear_parametric_cache();
    let mut reg = GeneratorRegistry::new();
    let child_v1 = spec_with_op(
        "shared_child",
        ParametricFamily::Primitive,
        [1.0, 1.0, 1.0],
        &[],
    );
    reg.register(child_v1).unwrap();

    let mut parent = spec_with_op(
        "parent_comp",
        ParametricFamily::Composite,
        [1.0, 1.0, 1.0],
        &[],
    );
    parent.children.push(ChildGeneratorRef {
        ref_id: Some("shared_child".into()),
        inline: None,
        offset: [0.0; 3],
        rot_deg: [0.0; 3],
        scale: [1.0; 3],
    });

    let (k1, _, hit1) = get_or_generate_mesh(&parent, &reg).unwrap();
    assert!(!hit1);
    let (k2, _, hit2) = get_or_generate_mesh(&parent, &reg).unwrap();
    assert!(hit2 && k1 == k2);

    // Changing referenced child in registry must invalidate cache key!
    let child_v2 = spec_with_op(
        "shared_child",
        ParametricFamily::Primitive,
        [2.0, 2.0, 2.0],
        &[],
    );
    reg.register(child_v2).unwrap();
    let (k3, _, hit3) = get_or_generate_mesh(&parent, &reg).unwrap();
    assert!(
        !hit3 && k3 != k1,
        "changing registry ref_id must miss cache"
    );

    // Changing seed or version must miss cache
    let mut seed_changed = parent.clone();
    seed_changed.seed = 42;
    let (k4, _, hit4) = get_or_generate_mesh(&seed_changed, &reg).unwrap();
    assert!(!hit4 && k4 != k3);

    let mut ver_changed = parent.clone();
    ver_changed.version = 2;
    let (k5, _, hit5) = get_or_generate_mesh(&ver_changed, &reg).unwrap();
    assert!(!hit5 && k5 != k3);

    // Bounded eviction
    for i in 0..(MAX_CACHE_ENTRIES + 8) {
        let s = spec_with_op(
            &format!("evict_{i}"),
            ParametricFamily::Primitive,
            [1.0 + i as f32 * 0.01, 1.0, 1.0],
            &[],
        );
        let _ = get_or_generate_mesh(&s, &reg).unwrap();
    }
    let stats = parametric_cache_stats();
    assert!(stats.entries <= MAX_CACHE_ENTRIES);
    assert!(stats.evictions >= 8);
}

#[test]
fn scene_serialization_roundtrip_and_draw_items() {
    let gen = spec_with_op(
        "prop_table",
        ParametricFamily::Furniture,
        [1.4, 0.76, 0.8],
        &[],
    );
    let mut film = RigFilmSpec::default();
    film.stage = StageSpec {
        props: vec![PropSpec {
            id: "table_1".into(),
            kind: "parametric".into(),
            pos: [1.0, 0.0, 2.0],
            color: Some("#8B5A2B".into()),
            generator: Some(gen.clone()),
            ..Default::default()
        }],
        ..Default::default()
    };
    let json_str = serde_json::to_string(&film).unwrap();
    let reloaded: RigFilmSpec = serde_json::from_str(&json_str).unwrap();
    let prop = &reloaded.stage.props[0];
    let reloaded_gen = prop.generator.as_ref().unwrap();
    assert_eq!(reloaded_gen.id, "prop_table");

    let mut renderer = RigRenderer::new().expect("headless RigRenderer");
    let mut items: Vec<DrawItem> = Vec::new();
    emit_parametric_prop_draw_items(
        prop,
        reloaded_gen,
        Vec3::from_array(prop.pos),
        Quat::IDENTITY,
        1.0,
        [0.0, 0.0, 0.0, 1.0],
        &mut renderer,
        &mut items,
    )
    .unwrap();
    assert_eq!(items.len(), 1);
}
