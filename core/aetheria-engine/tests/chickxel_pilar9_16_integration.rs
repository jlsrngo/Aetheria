//! End-to-End Integration Test for Chickxel Extension Blueprint (Pilar 9–16, Fase 8).
//! Exercises canonical runtime flow across real engine modules without mocks:
//! Context -> Skill/Capability -> Intent/Plan/DAG -> Tx Checkpoint -> Tool/Snapshot -> Visual Eval/Correction -> Ref Search -> Benchmark.

use aetheria_engine::paths::gen_id;
use aetheria_engine::session::agent_turn::plan::{
    build_deterministic_plan, synthesize_intent, validate_task_plan, IntentDomain,
};
use aetheria_engine::session::agent_turn::plan_executor::{PlanExecutor, PlanState};
use aetheria_engine::session::agent_turn::project_context::{
    build_project_context, retrieve_context, validate_freshness, ContextDomain, ContextFreshness,
    ContextQuery,
};
use aetheria_engine::session::agent_turn::transaction::AiTurnTransaction;
use aetheria_engine::studio::ai_benchmark::{load_scenarios_from_dir, run_suite};
use aetheria_engine::studio::visual_eval::{
    evaluate_preview_payload, plan_correction, CorrectionPolicy, EvalVerdict,
};
use aetheria_engine::tool::capability::{capability_catalog, select_skills, validate_tool_call};
use aetheria_engine::tool::profiles::McpScope;
use aetheria_engine::tool::reference_management::execute as exec_ref_mgmt;
use aetheria_engine::tool::reference_search::{search_references, ReferenceQuery};
use aetheria_engine::tool::snapshot::execute_snapshot;
use serde_json::{json, Value};
use std::path::PathBuf;

#[test]
fn chickxel_pilar9_to_16_end_to_end_canonical_flow() {
    let ws = std::env::temp_dir().join(gen_id("pilar9_16_e2e"));
    std::fs::create_dir_all(ws.join("src")).unwrap();
    std::fs::create_dir_all(ws.join("refs")).unwrap();
    std::fs::create_dir_all(ws.join("preview")).unwrap();
    std::fs::write(
        ws.join("aetheria.project.json"),
        json!({ "name": "IntegrationFilm", "fps": 24, "width": 1920, "height": 1080 }).to_string(),
    )
    .unwrap();
    std::fs::write(
        ws.join("src/Scene.html"),
        "<html><body>Initial</body></html>",
    )
    .unwrap();

    let ws_str = ws.to_string_lossy().to_string();

    // 1. Pilar 9: Build & slice fresh ProjectContextSnapshot
    let snap = build_project_context(&ws_str);
    assert!(snap.project.open);
    assert_eq!(
        validate_freshness(&snap, &ws_str, Some(snap.revision), &[]),
        ContextFreshness::Fresh
    );
    let slice = retrieve_context(
        &snap,
        &ContextQuery {
            domains: vec![
                ContextDomain::Scene,
                ContextDomain::Timeline,
                ContextDomain::References,
            ],
            prompt_keywords: vec!["animate hero scene and verify visual quality".into()],
            max_tokens: Some(1500),
            ..Default::default()
        },
    );
    assert!(slice.open);

    // 2. Pilar 10 & 12: Dynamic skill selection & strict capability validation (allow + deny)
    let catalog = capability_catalog();
    let skills = select_skills("animate hero motion scene", &slice, &catalog);
    assert!(!skills.selected.is_empty());

    let write_cap = catalog
        .iter()
        .find(|c| c.name == "write")
        .expect("write cap");
    assert!(validate_tool_call(
        write_cap,
        &json!({ "path": "src/Scene.html", "content": "x" }),
        &snap,
        McpScope::ReadOnly
    )
    .is_err());
    assert!(validate_tool_call(
        write_cap,
        &json!({ "path": "src/Scene.html", "content": "x" }),
        &snap,
        McpScope::StudioAuthor
    )
    .is_ok());

    // 3. Pilar 11: Synthesize Intent -> Build DAG TaskPlan -> Prepare PlanExecutor
    let intent = synthesize_intent("animate crimson hero motion beat", &slice);
    let plan = build_deterministic_plan(intent, true);
    let waves = validate_task_plan(&plan).expect("valid DAG");
    assert!(!waves.is_empty());
    let mut executor = PlanExecutor::new(plan.clone());
    executor.prepare().expect("prepare plan");
    assert_eq!(executor.state, PlanState::Executing);
    assert!(!executor.next_ready_nodes().is_empty());

    // 4. Pilar 14: Transaction Begin -> Selective Checkpoint -> Mutation -> Commit -> Snapshot Undo/Redo
    let mut tx = AiTurnTransaction::begin(&ws_str, "turn-int-1", "Animate hero scene").unwrap();
    tx.checkpoint("pre-edit", &["src/Scene.html"], Vec::new(), true)
        .unwrap();
    std::fs::write(
        ws.join("src/Scene.html"),
        "<html><body>Animated</body></html>",
    )
    .unwrap();
    let commit_rep = tx.commit();
    assert!(commit_rep.committed);

    let hist = execute_snapshot(&ws_str, &json!({ "action": "tx_history" }));
    assert_eq!(hist["ok"], true);
    assert_eq!(hist["transactions"].as_array().unwrap().len(), 1);

    let undo = execute_snapshot(&ws_str, &json!({ "action": "tx_undo" }));
    assert_eq!(undo["ok"], true);
    assert!(std::fs::read_to_string(ws.join("src/Scene.html"))
        .unwrap()
        .contains("Initial"));

    let redo = execute_snapshot(&ws_str, &json!({ "action": "tx_redo" }));
    assert_eq!(redo["ok"], true);
    assert!(std::fs::read_to_string(ws.join("src/Scene.html"))
        .unwrap()
        .contains("Animated"));

    // 5. Pilar 13: Visual Evaluation detects static freeze -> CorrectionAction -> Passes after variation
    let write_png = |path: &PathBuf, rgba: [u8; 4]| {
        let mut buf = Vec::with_capacity(16 * 16 * 4);
        for _ in 0..(16 * 16) {
            buf.extend_from_slice(&rgba);
        }
        let png = aetheria_render::encode_rgba_png(16, 16, buf).unwrap();
        std::fs::write(path, png).unwrap();
    };
    let s1 = ws.join("preview/s1.png");
    let s2 = ws.join("preview/s2.png");
    write_png(&s1, [40, 40, 40, 255]);
    write_png(&s2, [40, 40, 40, 255]);
    let policy = CorrectionPolicy::default();
    let eval_bad = evaluate_preview_payload(
        "turn-int-1",
        "node_capture",
        1,
        &json!({ "ok": true, "savedFiles": [s1, s2] }),
        &[IntentDomain::MotionGraphics],
        &policy,
        false,
    );
    assert_ne!(eval_bad.verdict, EvalVerdict::Pass);
    assert!(plan_correction(&eval_bad, &[], &plan, &policy, 200).is_some());

    let f1 = ws.join("preview/f1.png");
    let f2 = ws.join("preview/f2.png");
    write_png(&f1, [20, 180, 90, 255]);
    write_png(&f2, [240, 60, 40, 255]);
    let eval_good = evaluate_preview_payload(
        "turn-int-1",
        "node_capture",
        2,
        &json!({
            "ok": true,
            "savedFiles": [f1, f2],
            "visionScores": {
                "motion.timing_beats": 0.95,
                "layout.composition": 0.90
            }
        }),
        &[IntentDomain::MotionGraphics],
        &policy,
        true,
    );
    assert_eq!(eval_good.verdict, EvalVerdict::Pass);

    // 6. Pilar 15: Reference SHA-256 deduplication + combined text/visual search
    let r1 = ws.join("refs/c1.png");
    let r2 = ws.join("refs/c2.png");
    write_png(&r1, [220, 30, 50, 255]);
    write_png(&r2, [220, 30, 50, 255]);
    let add1 = exec_ref_mgmt(
        &ws_str,
        "add_reference",
        &json!({ "path": "refs/c1.png", "name": "Hero Crimson Pose", "tags": ["hero", "pose"] }),
    );
    let add2 = exec_ref_mgmt(
        &ws_str,
        "add_reference",
        &json!({ "path": "refs/c2.png", "name": "Dup Pose", "tags": ["pose"] }),
    );
    assert_eq!(add1["ok"], true);
    assert_eq!(add2["deduplicated"], Value::Bool(true));
    let hits = search_references(
        &ws_str,
        &ReferenceQuery {
            text: Some("crimson pose".into()),
            similar_to_path: Some("refs/c1.png".into()),
            limit: 5,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(hits.len(), 1);
    assert!(!hits[0].stale);

    // 7. Pilar 16: Verify 12 benchmark scenarios load cleanly from repo
    let sc_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("benchmarks")
        .join("ai-e2e")
        .join("scenarios");
    let scenarios = load_scenarios_from_dir(&sc_dir).unwrap();
    assert_eq!(scenarios.len(), 12);
    let bench = run_suite(&scenarios[..2], None);
    assert_eq!(bench.metrics.failed_scenarios, 0);

    let _ = std::fs::remove_dir_all(&ws);
}
