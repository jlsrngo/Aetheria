use aetheria_engine::studio::artist_3d::{
    describe_geometry_ops_compact, execute_artist_plan, repair_artist_component,
    Artist3dConstructionPlan, ArtistComponentSpec, ArtistDesignDesc, ArtistRelationship,
    TaskComplexity,
};
use aetheria_engine::studio::artist_3d_knowledge::{
    detect_3d_domains, retrieve_3d_artist_context, KnowledgeDomain3d,
};
use aetheria_engine::tool::rig_studio::execute_rig_studio;
use serde_json::json;
use std::collections::BTreeMap;

fn make_comp(id: &str, role: &str, op: &str, dims: [f32; 3], offset: [f32; 3]) -> ArtistComponentSpec {
    ArtistComponentSpec {
        id: id.to_string(),
        role: role.to_string(),
        construction: op.to_string(),
        dimensions: Some(dims),
        offset,
        rot_deg: [0.0; 3],
        scale: [1.0; 3],
        params: BTreeMap::new(),
        operators: Vec::new(),
        depends_on: Vec::new(),
        color: None,
    }
}

#[tokio::test]
async fn artist_3d_ten_benchmarks_and_rig_studio_integration() {
    let tmp = std::env::temp_dir().join("aetheria_artist_3d_test");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let tmp_str = tmp.to_string_lossy().to_string();

    // Dynamic multi-domain knowledge retrieval test (Case 6 + multi-domain mechanical chair)
    let domains = detect_3d_domains("futuristic mechanical chair with gear backrest");
    assert!(domains.contains(&KnowledgeDomain3d::Furniture));
    assert!(domains.contains(&KnowledgeDomain3d::Mechanical));
    let ctx = retrieve_3d_artist_context("character with flowing cloth skirt and hair", 1200);
    assert!(ctx.contains("3D_ARTIST_INTELLIGENCE") && ctx.contains("[3D:Characters]"));
    assert!(ctx.chars().count() <= 1200);

    // Capability discovery via rig_studio describe geometry_ops
    let desc = execute_rig_studio(&tmp_str, &json!({ "action": "describe", "topic": "geometry_ops" })).await;
    assert_eq!(desc["ok"], true);
    assert_eq!(describe_geometry_ops_compact()["topic"], "geometry_ops");

    let mut total_plans = 0usize;
    let mut valid_plans = 0usize;
    let mut qa_passed = 0usize;
    let mut total_ms = 0.0f64;

    // 1. Simple table
    let table = Artist3dConstructionPlan {
        intent: "simple_table".into(),
        design: ArtistDesignDesc {
            description: "Simple wooden dining table".into(),
            visual_attributes: vec!["flat top".into(), "4 legs".into()],
            domain_hints: vec!["furniture".into()],
        },
        complexity: TaskComplexity::Simple,
        seed: 1,
        components: vec![make_comp("table_body", "table", "domain_furniture", [1.4, 0.75, 0.8], [0.0; 3])],
        relationships: Vec::new(),
        allow_floating: false,
    };

    // 2. Detailed chair
    let mut chair_back = make_comp("backrest", "backrest", "prim_box", [0.48, 0.55, 0.06], [0.0, 0.72, -0.22]);
    chair_back.depends_on = vec!["seat_base".into()];
    let chair = Artist3dConstructionPlan {
        intent: "detailed_chair".into(),
        design: ArtistDesignDesc {
            description: "Ergonomic desk chair with backrest and armrests".into(),
            visual_attributes: vec!["ergonomic".into(), "symmetrical armrests".into()],
            domain_hints: vec!["furniture".into()],
        },
        complexity: TaskComplexity::Medium,
        seed: 2,
        components: vec![
            make_comp("seat_base", "seat", "domain_furniture", [0.5, 0.45, 0.5], [0.0; 3]),
            chair_back,
            make_comp("arm_l", "armrest", "prim_box", [0.06, 0.22, 0.38], [-0.26, 0.56, 0.0]),
            make_comp("arm_r", "armrest", "prim_box", [0.06, 0.22, 0.38], [0.26, 0.56, 0.0]),
        ],
        relationships: vec![ArtistRelationship {
            kind: "attached_to".into(),
            source: "backrest".into(),
            target: "seat_base".into(),
        }],
        allow_floating: false,
    };

    // 3. Multi-storey building
    let mut bldg_comp = make_comp("tower", "building", "domain_building", [6.0, 9.6, 5.0], [0.0; 3]);
    bldg_comp.params.insert("floors".into(), 3.0);
    let building = Artist3dConstructionPlan {
        intent: "multi_storey_building".into(),
        design: ArtistDesignDesc {
            description: "3-storey town building with pitched roof".into(),
            visual_attributes: vec!["3 floors".into(), "mullion grid".into()],
            domain_hints: vec!["architecture".into()],
        },
        complexity: TaskComplexity::Medium,
        seed: 3,
        components: vec![bldg_comp],
        relationships: Vec::new(),
        allow_floating: false,
    };

    // 4. Futuristic motorcycle
    let moto = Artist3dConstructionPlan {
        intent: "futuristic_sport_motorcycle".into(),
        design: ArtistDesignDesc {
            description: "Aggressive futuristic sport motorcycle".into(),
            visual_attributes: vec!["angular fairing".into(), "large sport wheels".into()],
            domain_hints: vec!["vehicles".into()],
        },
        complexity: TaskComplexity::Complex,
        seed: 4,
        components: vec![
            make_comp("chassis", "structural_frame", "domain_vehicle", [0.8, 0.9, 2.2], [0.0; 3]),
            make_comp("front_fairing", "aerodynamic_body", "prim_cone", [0.6, 0.7, 0.4], [0.0, 0.45, 0.8]),
        ],
        relationships: vec![ArtistRelationship {
            kind: "connected_to".into(),
            source: "front_fairing".into(),
            target: "chassis".into(),
        }],
        allow_floating: false,
    };

    // 5. Complex mechanical assembly
    let mech = Artist3dConstructionPlan {
        intent: "mechanical_gear_assembly".into(),
        design: ArtistDesignDesc {
            description: "Industrial geared drive assembly".into(),
            visual_attributes: vec!["central shaft".into(), "toothed gear".into()],
            domain_hints: vec!["mechanical".into()],
        },
        complexity: TaskComplexity::Complex,
        seed: 5,
        components: vec![
            make_comp("gear_core", "drive", "domain_machine", [1.4, 1.2, 1.4], [0.0; 3]),
            make_comp("aux_piston", "piston", "prim_cylinder", [0.25, 0.9, 0.25], [0.55, 0.2, 0.0]),
        ],
        relationships: Vec::new(),
        allow_floating: false,
    };

    // 7. Unfamiliar natural-language object (crystal obelisk lantern)
    let lantern = Artist3dConstructionPlan {
        intent: "crystal_obelisk_lantern".into(),
        design: ArtistDesignDesc {
            description: "Floating crystal obelisk lantern on stone pedestal".into(),
            visual_attributes: vec!["tapered spire".into(), "glowing orb core".into()],
            domain_hints: vec!["general".into()],
        },
        complexity: TaskComplexity::Medium,
        seed: 7,
        components: vec![
            make_comp("pedestal", "base", "prim_box", [0.6, 0.4, 0.6], [0.0; 3]),
            make_comp("spire", "crystal", "prim_cone", [0.35, 1.1, 0.1], [0.0, 0.4, 0.0]),
            make_comp("orb", "core", "prim_sphere", [0.24, 0.24, 0.24], [0.0, 1.65, 0.0]),
        ],
        relationships: Vec::new(),
        allow_floating: false,
    };

    // 8. Reconstructed from reference visual attributes + preview PNG via rig_studio
    let preview_res = execute_rig_studio(
        &tmp_str,
        &json!({
            "action": "artist_plan",
            "plan": lantern,
            "previewOutPath": "output/artist_lantern_preview.png"
        }),
    )
    .await;
    assert_eq!(preview_res["ok"], true);
    assert!(tmp.join("output/artist_lantern_preview.png").is_file());

    for plan in [table, chair, building, moto, mech, lantern.clone()] {
        total_plans += 1;
        let rep = execute_artist_plan(&plan, None).expect(&plan.intent);
        valid_plans += 1;
        if rep.ok {
            qa_passed += 1;
        }
        total_ms += rep.execution_ms;
    }

    // 9. Targeted single-component modification (repair)
    let mut repaired_plan = lantern;
    let new_orb = make_comp("orb", "core", "prim_sphere", [0.36, 0.36, 0.36], [0.0, 1.75, 0.0]);
    let rep_res = repair_artist_component(&mut repaired_plan, "orb", new_orb, None).expect("repair");
    assert!(rep_res.ok && rep_res.cache_hits >= 2, "unchanged components must hit cache");

    // 10. Recovery from invalid construction plan (unsupported boolean_csg -> [PERIKSA] -> recovered)
    let mut bad_plan = repaired_plan.clone();
    bad_plan.components[0].construction = "boolean_csg".to_string();
    let err = execute_artist_plan(&bad_plan, None).unwrap_err();
    assert!(err.contains("[PERIKSA]") && err.contains("Composite"));
    bad_plan.components[0].construction = "prim_box".to_string();
    let recovered = execute_artist_plan(&bad_plan, None).expect("recovered");
    assert!(recovered.ok);

    println!(
        "ARTIST_3D_BENCH: valid_plans={}/{} qa_passed={}/{} total_ms={:.2} repair_cache_hits={}",
        valid_plans, total_plans, qa_passed, total_plans, total_ms, rep_res.cache_hits
    );
}
