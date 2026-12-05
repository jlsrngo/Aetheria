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
        parent_id: None,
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
    assert!(err.contains("[PERIKSA]") && err.contains("boolean_union"));
    bad_plan.components[0].construction = "prim_box".to_string();
    let recovered = execute_artist_plan(&bad_plan, None).expect("recovered");
    assert!(recovered.ok);

    println!(
        "ARTIST_3D_BENCH: valid_plans={}/{} qa_passed={}/{} total_ms={:.2} repair_cache_hits={}",
        valid_plans, total_plans, qa_passed, total_plans, total_ms, rep_res.cache_hits
    );
}

#[tokio::test]
async fn phase1_schema_capabilities_graph_budgets_and_repair_acceptance() {
    use aetheria_engine::studio::artist_3d::supported_geometry_capabilities;
    use aetheria_engine::tool::rig_studio::rig_studio_tool_definition;

    // 1. Tool schema completeness check
    let def = rig_studio_tool_definition();
    let props = &def["function"]["parameters"]["properties"];
    for key in ["plan", "previewOutPath", "componentId", "replacement", "planIteration", "repairIteration", "toolCallCount"] {
        assert!(props.get(key).is_some(), "rig_studio schema missing property `{key}`");
    }

    // 2. Every advertised capability executes real geometry without error
    let caps = supported_geometry_capabilities();
    assert!(caps.len() >= 20);
    for cap in &caps {
        let mut comp = make_comp(&format!("c_{}", cap.op), cap.category, cap.op, [1.2, 1.2, 1.2], [0.0; 3]);
        if cap.op == "prim_torus" {
            comp.params.insert("majorR".into(), 0.5);
            comp.params.insert("minorR".into(), 0.15);
        }
        let plan = Artist3dConstructionPlan {
            intent: format!("cap_test_{}", cap.op),
            design: ArtistDesignDesc {
                description: cap.op.to_string(),
                visual_attributes: vec![],
                domain_hints: vec![],
            },
            complexity: TaskComplexity::Simple,
            seed: 1,
            components: vec![comp],
            relationships: vec![],
            allow_floating: false,
        };
        let rep = execute_artist_plan(&plan, None).unwrap_or_else(|e| panic!("capability {} failed: {e}", cap.op));
        assert!(rep.ok, "capability {} QA failed: {:?}", cap.op, rep.qa_report.findings);
    }

    // 3. Component graph: cycle rejection + spatial relationship execution (`above`, `symmetrical_to`, `parent_id`)
    let mut cyc_a = make_comp("a", "part", "prim_box", [0.5, 0.5, 0.5], [0.0; 3]);
    cyc_a.depends_on = vec!["b".into()];
    let mut cyc_b = make_comp("b", "part", "prim_box", [0.5, 0.5, 0.5], [0.0; 3]);
    cyc_b.depends_on = vec!["a".into()];
    let cyc_plan = Artist3dConstructionPlan {
        intent: "cycle_test".into(),
        design: ArtistDesignDesc { description: "cycle".into(), visual_attributes: vec![], domain_hints: vec![] },
        complexity: TaskComplexity::Simple,
        seed: 1,
        components: vec![cyc_a, cyc_b],
        relationships: vec![],
        allow_floating: false,
    };
    assert!(execute_artist_plan(&cyc_plan, None).unwrap_err().contains("DEPENDENCY_CYCLE"));

    // Spatial relationship `above` stacks sphere cleanly on top of base box even when offset=[0,0,0]
    let base = make_comp("base", "pedestal", "prim_box", [1.0, 0.8, 1.0], [0.0; 3]);
    let top = make_comp("top", "orb", "prim_sphere", [0.4, 0.4, 0.4], [0.0; 3]);
    let stacked = Artist3dConstructionPlan {
        intent: "stacked_test".into(),
        design: ArtistDesignDesc { description: "stacked".into(), visual_attributes: vec![], domain_hints: vec![] },
        complexity: TaskComplexity::Simple,
        seed: 1,
        components: vec![top, base], // intentionally out of order to test topological sort!
        relationships: vec![ArtistRelationship {
            kind: "above".into(),
            source: "top".into(),
            target: "base".into(),
        }],
        allow_floating: false,
    };
    let stacked_rep = execute_artist_plan(&stacked, None).unwrap();
    assert!(stacked_rep.ok);
    assert!(stacked_rep.qa_report.max_bounds[1] >= 1.15, "top must be stacked above 0.8m base");

    // 4. Budget enforcement via rig_studio tool handler
    let tmp = std::env::temp_dir().join("aetheria_phase1_tool_test");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let tmp_str = tmp.to_string_lossy().to_string();

    let budget_err = execute_rig_studio(
        &tmp_str,
        &json!({
            "action": "artist_plan",
            "plan": stacked,
            "planIteration": 5
        }),
    )
    .await;
    assert_eq!(budget_err["ok"], false);
    assert_eq!(budget_err["errorCode"], "BUDGET_EXCEEDED");

    // 5. artist_repair with previewOutPath
    let mut repair_target = Artist3dConstructionPlan {
        intent: "repair_preview".into(),
        design: ArtistDesignDesc { description: "repair".into(), visual_attributes: vec![], domain_hints: vec![] },
        complexity: TaskComplexity::Medium,
        seed: 1,
        components: vec![make_comp("box1", "body", "prim_box", [1.0, 1.0, 1.0], [0.0; 3])],
        relationships: vec![],
        allow_floating: false,
    };
    let repl = make_comp("box1", "body", "prim_torus", [1.2, 0.6, 1.2], [0.0; 3]);
    let rep_tool = execute_rig_studio(
        &tmp_str,
        &json!({
            "action": "artist_repair",
            "plan": repair_target,
            "componentId": "box1",
            "replacement": repl,
            "previewOutPath": "output/repaired_torus.png"
        }),
    )
    .await;
    assert_eq!(rep_tool["ok"], true, "artist_repair failed: {rep_tool}");
    assert!(tmp.join("output/repaired_torus.png").is_file());
    let _ = &mut repair_target;

    // 6. Forma CSG boolean_difference relationship + bevel_edges via Artist3dConstructionPlan
    let housing = make_comp("housing", "enclosure", "bevel_edges", [2.0, 1.6, 2.0], [0.0; 3]);
    let bore = make_comp("bore", "cutout", "prim_cylinder", [0.8, 2.4, 0.8], [0.0; 3]);
    let csg_plan = Artist3dConstructionPlan {
        intent: "forma_csg_housing".into(),
        design: ArtistDesignDesc {
            description: "Beveled enclosure with cylindrical bore".into(),
            visual_attributes: vec!["beveled edges".into(), "center bore".into()],
            domain_hints: vec!["mechanical".into()],
        },
        complexity: TaskComplexity::Medium,
        seed: 7,
        components: vec![housing, bore],
        relationships: vec![ArtistRelationship {
            kind: "boolean_difference".into(),
            source: "housing".into(),
            target: "bore".into(),
        }],
        allow_floating: false,
    };
    let csg_rep = execute_artist_plan(&csg_plan, None).expect("Forma boolean_difference plan");
    assert!(csg_rep.ok, "CSG housing QA failed: {:?}", csg_rep.qa_report.findings);
    assert!(csg_rep.features_summary.is_some(), "Forma MeshFeatures summary must be populated");

    // 7. Forma Engine native rig_studio actions: describe(forma_pipe/forma_gbnf), forma_pipe, forma_inspect, forma_export, forma_dfm
    let gbnf_desc = execute_rig_studio(&tmp_str, &json!({ "action": "describe", "topic": "forma_gbnf" })).await;
    assert_eq!(gbnf_desc["ok"], true);
    assert!(gbnf_desc["gbnf"].as_str().unwrap_or("").contains("root"));

    let pipe_res = execute_rig_studio(
        &tmp_str,
        &json!({
            "action": "forma_pipe",
            "script": "bracket = box(40, 20, 10) | bevel(edges=\"top_rim\", w=1.2) | cut(cyl(r=5, h=12))",
            "outputPath": "output/forma_bracket.glb",
            "strict": true
        }),
    )
    .await;
    assert_eq!(pipe_res["ok"], true, "forma_pipe failed: {pipe_res}");
    assert!(tmp.join("output/forma_bracket.glb").is_file());

    let insp = execute_rig_studio(
        &tmp_str,
        &json!({ "action": "forma_inspect", "inputPath": "output/forma_bracket.glb" }),
    )
    .await;
    assert_eq!(insp["ok"], true, "forma_inspect failed: {insp}");
    assert!(insp["summary"].as_str().unwrap_or("").contains("WT=ok"));
    assert_eq!(insp["sliceability"]["passed"], true);
    assert!(insp["sliceability"]["closedLayers"].as_u64().unwrap_or(0) >= 15);

    // Reference verification parity check via forma_inspect (exact match vs shifted wrong mesh)
    let matched_res = execute_rig_studio(
        &tmp_str,
        &json!({
            "action": "forma_pipe",
            "script": "ref = box(40, 20, 10) | bevel(edges=\"top_rim\", w=1.2) | cut(cyl(r=5, h=12)) | unwrap(45, 0.01)",
            "outputPath": "output/forma_bracket_uv.glb",
            "strict": true,
            "session": false
        }),
    )
    .await;
    assert_eq!(matched_res["ok"], true, "forma_pipe uv failed: {matched_res}");

    let verify_ok = execute_rig_studio(
        &tmp_str,
        &json!({
            "action": "forma_inspect",
            "inputPath": "output/forma_bracket_uv.glb",
            "referencePath": "output/forma_bracket.glb"
        }),
    )
    .await;
    assert_eq!(verify_ok["ok"], true);
    assert_eq!(verify_ok["verification"]["passed"], true, "self verification failed: {}", verify_ok["verification"]);
    assert!(verify_ok["verification"]["volumetricIou"].as_f64().unwrap_or(0.0) >= 0.90);

    let wrong_res = execute_rig_studio(
        &tmp_str,
        &json!({
            "action": "forma_pipe",
            "script": "wrong = box(10, 10, 10) | move(35, 0, 0)",
            "outputPath": "output/forma_wrong.glb",
            "strict": true,
            "session": false
        }),
    )
    .await;
    assert_eq!(wrong_res["ok"], true);
    let verify_bad = execute_rig_studio(
        &tmp_str,
        &json!({
            "action": "forma_inspect",
            "inputPath": "output/forma_wrong.glb",
            "referencePath": "output/forma_bracket.glb"
        }),
    )
    .await;
    assert_eq!(verify_bad["ok"], true);
    assert_eq!(verify_bad["verification"]["passed"], false, "disjoint mesh must fail reference verification");
    assert!(verify_bad["verification"]["volumetricIou"].as_f64().unwrap_or(1.0) < 0.05);

    let exp_3mf = execute_rig_studio(
        &tmp_str,
        &json!({
            "action": "forma_export",
            "inputPath": "output/forma_bracket.glb",
            "outputPath": "output/forma_bracket.3mf",
            "unit": "mm"
        }),
    )
    .await;
    assert_eq!(exp_3mf["ok"], true, "forma_export 3mf failed: {exp_3mf}");
    assert!(tmp.join("output/forma_bracket.3mf").is_file());

    let dfm = execute_rig_studio(
        &tmp_str,
        &json!({
            "action": "forma_dfm",
            "script": "box(40, 20, 10)"
        }),
    )
    .await;
    assert_eq!(dfm["ok"], true, "forma_dfm failed: {dfm}");
}
