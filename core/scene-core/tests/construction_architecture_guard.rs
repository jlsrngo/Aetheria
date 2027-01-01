use scene_core::construction::{
    plan_and_build, ComponentNode, ConstraintPackCatalog, ConstructionIr, GeometryIntent, PackRef,
    PrimitiveKind, RoleBinding, SemanticConstraint, SpatialRelation, ToleranceLevel,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

fn collect_rs_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_rs_files(&p, out);
        } else if p.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(p);
        }
    }
}

#[test]
fn construction_and_measure_rust_sources_contain_zero_category_literals_or_mesh_loops() {
    let forbidden_literals = [
        "\"skeleton\"",
        "\"human\"",
        "\"humanoid\"",
        "\"femur\"",
        "\"humerus\"",
        "\"clavicle\"",
        "\"sternum\"",
        "\"quadruped\"",
        "\"table\"",
        "\"chair\"",
        "\"biped\"",
        "\"skull\"",
        "\"rib\"",
    ];

    let construction_dir = Path::new("src/construction");
    let measure_dir = Path::new("../geometry/src/core/model/measure");
    let mut files = Vec::new();
    collect_rs_files(construction_dir, &mut files);
    collect_rs_files(measure_dir, &mut files);
    assert!(
        files.len() >= 10,
        "expected >=10 Rust files in construction/ and measure/, found {}",
        files.len()
    );

    for path in &files {
        let src = fs::read_to_string(path).expect("read source file");
        let low = src.to_ascii_lowercase();
        for lit in forbidden_literals {
            assert!(
                !low.contains(lit),
                "architecture guard violation in {}: forbidden category/anatomy literal {lit}",
                path.display()
            );
        }
        if path.starts_with(construction_dir) {
            let has_mesh_loop = src
                .lines()
                .any(|l| l.contains(".verts") && !l.contains("invariants.verts"));
            assert!(
                !has_mesh_loop,
                "architecture guard violation in {}: construction/ must delegate mesh measurements to core/geometry (no raw .verts loop)",
                path.display()
            );
        }
    }
}

#[test]
fn pack_tolerance_lock_rejects_loosening_and_warns_on_wide_overall_bounds() {
    let catalog = ConstraintPackCatalog::load_embedded();
    assert!(catalog.packs.len() >= 4, "expected embedded JSON packs");

    let mut role_map = BTreeMap::new();
    role_map.insert("top".into(), RoleBinding::Single("board".into()));
    role_map.insert("leg_fl".into(), RoleBinding::Single("l1".into()));
    role_map.insert("leg_fr".into(), RoleBinding::Single("l2".into()));
    role_map.insert("leg_bl".into(), RoleBinding::Single("l3".into()));
    role_map.insert("leg_br".into(), RoleBinding::Single("l4".into()));
    role_map.insert(
        "legs".into(),
        RoleBinding::Group(vec!["l1".into(), "l2".into(), "l3".into(), "l4".into()]),
    );

    let leg = |id: &str, x: f64, y: f64, h: f64| ComponentNode {
        id: id.into(),
        role: "support".into(),
        parent: None,
        geometry: GeometryIntent::Primitive {
            primitive: PrimitiveKind::Box,
            dims: [0.06, 0.06, h],
            segments: None,
        },
        modifiers: vec![],
        placement: SpatialRelation::Absolute {
            position: [x, y, h * 0.5],
        },
        material: None,
        rig_group: None,
    };

    let ir = ConstructionIr {
        object_id: "lock_test".into(),
        overall_bounds: Some([1.2, 0.8, 0.8]),
        packs: vec![PackRef {
            name: catalog.packs[0].id.clone(),
            role_map,
            scale_role: None,
            tolerance_level: Some(ToleranceLevel::Normal),
        }],
        components: vec![
            leg("l1", -0.5, -0.3, 0.72),
            leg("l2", 0.5, -0.3, 0.72),
            leg("l3", -0.5, 0.3, 0.72),
            leg("l4", 0.5, 0.3, 0.72),
            ComponentNode {
                id: "board".into(),
                role: "surface".into(),
                parent: None,
                geometry: GeometryIntent::Primitive {
                    primitive: PrimitiveKind::Box,
                    dims: [1.2, 0.8, 0.05],
                    segments: None,
                },
                modifiers: vec![],
                placement: SpatialRelation::Absolute {
                    position: [0.0, 0.0, 0.745],
                },
                material: None,
                rig_group: None,
            },
        ],
        constraints: vec![SemanticConstraint::Grounded {
            part: "l1".into(),
            max_z_offset: 0.50,
        }],
        ..ConstructionIr::default()
    };

    let (res, _) = plan_and_build(&ir).expect("build with pack tolerance lock");
    assert!(
        res.warnings
            .iter()
            .any(|w| w.contains("[CHECK]") && w.contains("tolerance lock")),
        "expected [CHECK] tolerance lock warning, got: {:?}",
        res.warnings
    );
    assert!(
        res.warnings
            .iter()
            .any(|w| w.contains("[CHECK]") && w.contains("overallBounds")),
        "expected [CHECK] wide default overallBounds warning, got: {:?}",
        res.warnings
    );
    let grounded_l1 = res
        .constraint_results
        .iter()
        .find(|r| r.id.contains("grounded:l1"))
        .expect("grounded:l1 result");
    assert!(
        (grounded_l1.target_max - 0.015).abs() <= 1e-6,
        "pack strict bound must be enforced, got {}",
        grounded_l1.target_max
    );
}
