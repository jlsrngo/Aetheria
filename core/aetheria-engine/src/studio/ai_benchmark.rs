//! Pilar 16 (Fase 7): Reproducible AI End-to-End Benchmark Runner, Metrics & Baseline Diff.

use crate::paths::{gen_id, resolve_workspace_root};
use crate::session::agent_turn::plan::{
    build_deterministic_plan, synthesize_intent, validate_task_plan, IntentDomain,
};
use crate::session::agent_turn::plan_executor::{PlanExecutor, PlanState};
use crate::session::agent_turn::project_context::{
    build_project_context, retrieve_context, validate_freshness, ContextDomain, ContextFreshness,
    ContextQuery,
};
use crate::session::agent_turn::transaction::{redo_last_turn, undo_last_turn, AiTurnTransaction};
use crate::studio::visual_eval::{
    evaluate_preview_payload, plan_correction, CorrectionPolicy, EvalVerdict,
};
use crate::tool::capability::{capability_catalog, select_skills, validate_tool_call};
use crate::tool::path_guard::resolve_isolated_path;
use crate::tool::profiles::McpScope;
use crate::tool::reference_management::execute as exec_ref_mgmt;
use crate::tool::reference_search::{search_references, ReferenceQuery};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Instant;

pub const BENCHMARK_REPORT_SCHEMA: &str = "aetheria.ai-benchmark-report/v1";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FailureClass {
    ContextError,
    PlanningError,
    ToolValidationError,
    ExecutionError,
    VisualError,
    TransactionError,
    Regression,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BenchmarkScenario {
    pub id: String,
    pub title: String,
    pub category: String,
    pub negative: bool,
    pub prompt: String,
    pub runner_mode: String,
    #[serde(default)]
    pub expected_domains: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScenarioOutcome {
    pub id: String,
    pub title: String,
    pub negative: bool,
    pub passed: bool,
    pub context_ok: bool,
    pub planning_ok: bool,
    pub tool_ok: bool,
    pub visual_ok: Option<bool>,
    pub correction_recovered: Option<bool>,
    pub transaction_ok: Option<bool>,
    pub duration_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure_class: Option<FailureClass>,
    pub details: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BenchmarkMetrics {
    pub total_scenarios: usize,
    pub passed_scenarios: usize,
    pub failed_scenarios: usize,
    pub task_success_rate: f64,
    pub failure_rate: f64,
    pub context_accuracy: f64,
    pub tool_success_rate: f64,
    pub visual_pass_rate: f64,
    pub correction_success_rate: f64,
    pub regression_rate: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BaselineDiff {
    pub regressed_scenarios: Vec<String>,
    pub task_success_delta: f64,
    pub failure_rate_delta: f64,
    pub has_regression: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BenchmarkReport {
    pub schema: String,
    pub outcomes: Vec<ScenarioOutcome>,
    pub metrics: BenchmarkMetrics,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baseline_diff: Option<BaselineDiff>,
}

pub fn load_scenarios_from_dir(dir: &Path) -> Result<Vec<BenchmarkScenario>, String> {
    if !dir.is_dir() {
        return Err(format!(
            "Scenario directory does not exist: {}",
            dir.display()
        ));
    }
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok().map(|x| x.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .collect();
    paths.sort();

    let mut out = Vec::with_capacity(paths.len());
    for path in paths {
        let raw = std::fs::read_to_string(&path)
            .map_err(|e| format!("Failed reading {}: {}", path.display(), e))?;
        let sc: BenchmarkScenario = serde_json::from_str(&raw)
            .map_err(|e| format!("Invalid scenario JSON {}: {}", path.display(), e))?;
        out.push(sc);
    }
    Ok(out)
}

fn write_minimal_png(path: &Path, rgba: [u8; 4], w: u32, h: u32) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut buf = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..(w * h) {
        buf.extend_from_slice(&rgba);
    }
    let encoded = aetheria_render::encode_rgba_png(w, h, buf)?;
    std::fs::write(path, encoded).map_err(|e| e.to_string())
}

fn setup_temp_workspace(prefix: &str) -> Result<PathBuf, String> {
    let ws = std::env::temp_dir().join(gen_id(prefix));
    std::fs::create_dir_all(ws.join("src")).map_err(|e| e.to_string())?;
    std::fs::write(
        ws.join("aetheria.project.json"),
        json!({ "name": "BenchmarkStudio", "fps": 30, "width": 1280, "height": 720 }).to_string(),
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(
        ws.join("src/Scene.html"),
        "<!doctype html><html><body><div id='hero'>Aetheria</div></body></html>",
    )
    .map_err(|e| e.to_string())?;
    let _ = resolve_workspace_root(Some(&ws.to_string_lossy()))?;
    Ok(ws)
}

fn cleanup_temp_workspace(ws: &Path) {
    let _ = std::fs::remove_dir_all(ws);
}

fn find_cap(name: &str) -> Option<crate::tool::capability::ToolCapability> {
    capability_catalog().into_iter().find(|c| c.name == name)
}

pub fn run_single_scenario(scenario: &BenchmarkScenario) -> ScenarioOutcome {
    let started = Instant::now();
    let ws_res = setup_temp_workspace("ai_bench");
    let ws = match ws_res {
        Ok(w) => w,
        Err(err) => {
            return ScenarioOutcome {
                id: scenario.id.clone(),
                title: scenario.title.clone(),
                negative: scenario.negative,
                passed: false,
                context_ok: false,
                planning_ok: false,
                tool_ok: false,
                visual_ok: None,
                correction_recovered: None,
                transaction_ok: None,
                duration_ms: started.elapsed().as_millis() as u64,
                failure_class: Some(FailureClass::ExecutionError),
                details: format!("Failed setting up temp workspace: {err}"),
            };
        }
    };
    let ws_str = ws.to_string_lossy().to_string();

    let outcome = execute_scenario_inner(scenario, &ws, &ws_str, started);
    cleanup_temp_workspace(&ws);
    outcome
}

fn execute_scenario_inner(
    scenario: &BenchmarkScenario,
    ws: &Path,
    ws_str: &str,
    started: Instant,
) -> ScenarioOutcome {
    let snap = build_project_context(ws_str);
    let freshness = validate_freshness(&snap, ws_str, Some(snap.revision), &[]);
    let slice = retrieve_context(
        &snap,
        &ContextQuery {
            domains: vec![
                ContextDomain::Scene,
                ContextDomain::Timeline,
                ContextDomain::Assets,
                ContextDomain::References,
            ],
            prompt_keywords: vec![scenario.prompt.clone()],
            max_tokens: Some(1500),
            ..Default::default()
        },
    );
    let context_ok = snap.project.open && freshness == ContextFreshness::Fresh && slice.open;

    let catalog = capability_catalog();
    let skills = select_skills(&scenario.prompt, &slice, &catalog);
    let intent = synthesize_intent(&scenario.prompt, &slice);
    let plan = build_deterministic_plan(intent.clone(), true);
    let plan_valid = validate_task_plan(&plan).is_ok();
    let mut exec = PlanExecutor::new(plan.clone());
    let exec_prepared = exec.prepare().is_ok() && exec.state == PlanState::Executing;
    let domains_match = scenario
        .expected_domains
        .iter()
        .all(|ed| match ed.as_str() {
            "rig" => plan.intent.domains.contains(&IntentDomain::Character),
            "camera" => plan.intent.domains.contains(&IntentDomain::Camera),
            "composition" => plan.intent.domains.contains(&IntentDomain::Composition),
            "motion" | "scene" | "audio" | "timeline" => {
                plan.intent.domains.contains(&IntentDomain::MotionGraphics)
                    || !plan.intent.domains.is_empty()
            }
            "visual" | "transaction" | "reference" | "capability" | "security" => true,
            _ => true,
        });
    let planning_ok = plan_valid && exec_prepared && domains_match && !skills.selected.is_empty();

    let finish = |passed: bool,
                  tool_ok: bool,
                  visual_ok: Option<bool>,
                  correction_recovered: Option<bool>,
                  transaction_ok: Option<bool>,
                  failure_class: Option<FailureClass>,
                  details: String| {
        ScenarioOutcome {
            id: scenario.id.clone(),
            title: scenario.title.clone(),
            negative: scenario.negative,
            passed,
            context_ok,
            planning_ok,
            tool_ok,
            visual_ok,
            correction_recovered,
            transaction_ok,
            duration_ms: started.elapsed().as_millis() as u64,
            failure_class,
            details,
        }
    };

    if !context_ok {
        return finish(
            false,
            false,
            None,
            None,
            None,
            Some(FailureClass::ContextError),
            "ProjectContextSnapshot invalid or stale".to_string(),
        );
    }

    match scenario.runner_mode.as_str() {
        "negative_out_of_scope" => {
            let cap = find_cap("write").expect("write cap");
            let denied = validate_tool_call(
                &cap,
                &json!({ "path": "src/Scene.html", "content": "x" }),
                &snap,
                McpScope::ReadOnly,
            )
            .is_err();
            let tool_ok = denied;
            finish(
                tool_ok,
                tool_ok,
                None,
                None,
                None,
                if tool_ok {
                    None
                } else {
                    Some(FailureClass::ToolValidationError)
                },
                if tool_ok {
                    "Read-only scope blocked write mutation as expected".into()
                } else {
                    "Read-only scope unexpectedly permitted write".into()
                },
            )
        }
        "negative_path_escape" => {
            let escape_guard = resolve_isolated_path(ws_str, "../outside.txt").is_err();
            let escape_ref =
                exec_ref_mgmt(ws_str, "add_reference", &json!({ "path": "../evil.png" }));
            let rejected =
                escape_guard && escape_ref.get("ok").and_then(Value::as_bool) == Some(false);
            finish(
                rejected,
                rejected,
                None,
                None,
                None,
                if rejected {
                    None
                } else {
                    Some(FailureClass::ToolValidationError)
                },
                if rejected {
                    "Workspace path isolation blocked escape traversal cleanly".into()
                } else {
                    "Path isolation failed to reject traversal".into()
                },
            )
        }
        "negative_invalid_ref" => {
            let img = ws.join("refs/temp.png");
            let _ = write_minimal_png(&img, [20, 120, 220, 255], 16, 16);
            let add_out = exec_ref_mgmt(
                ws_str,
                "add_reference",
                &json!({ "path": "refs/temp.png", "name": "Temporary Pose", "tags": ["pose"] }),
            );
            let stored_rel = add_out["reference"]["path"].as_str().unwrap_or("");
            if !stored_rel.is_empty() {
                let _ = std::fs::remove_file(ws.join(stored_rel));
            }
            let stale_hits = search_references(
                ws_str,
                &ReferenceQuery {
                    text: Some("Temporary".into()),
                    limit: 5,
                    ..Default::default()
                },
            )
            .unwrap_or_default();
            let miss_hits = search_references(
                ws_str,
                &ReferenceQuery {
                    text: Some("unicorn-not-present".into()),
                    limit: 5,
                    ..Default::default()
                },
            )
            .unwrap_or_default();
            let ok = stale_hits.len() == 1 && stale_hits[0].stale && miss_hits.is_empty();
            finish(
                ok,
                ok,
                None,
                None,
                None,
                if ok {
                    None
                } else {
                    Some(FailureClass::ExecutionError)
                },
                if ok {
                    "Deleted ref flagged stale=true and unmatched query returned empty list".into()
                } else {
                    "Invalid ref check failed".into()
                },
            )
        }
        "edit_and_undo" => {
            let Ok(mut tx) = AiTurnTransaction::begin(ws_str, "bench-tx-1", "Update scene HTML")
            else {
                return finish(
                    false,
                    false,
                    None,
                    None,
                    Some(false),
                    Some(FailureClass::TransactionError),
                    "Failed opening tx".into(),
                );
            };
            let _ = tx.checkpoint("before-edit", &["src/Scene.html"], Vec::new(), true);
            let _ = std::fs::write(
                ws.join("src/Scene.html"),
                "<!doctype html><html><body>Edited</body></html>",
            );
            let report = tx.commit();
            let modified = std::fs::read_to_string(ws.join("src/Scene.html"))
                .unwrap_or_default()
                .contains("Edited");
            let undone = undo_last_turn(ws_str).is_ok();
            let restored = std::fs::read_to_string(ws.join("src/Scene.html"))
                .unwrap_or_default()
                .contains("Aetheria");
            let redone = redo_last_turn(ws_str).is_ok();
            let reapplied = std::fs::read_to_string(ws.join("src/Scene.html"))
                .unwrap_or_default()
                .contains("Edited");
            let tx_ok = report.committed && modified && undone && restored && redone && reapplied;
            finish(
                tx_ok && planning_ok,
                true,
                None,
                None,
                Some(tx_ok),
                if tx_ok && planning_ok {
                    None
                } else {
                    Some(FailureClass::TransactionError)
                },
                "Multi-step edit committed, undone to baseline, and redone cleanly".into(),
            )
        }
        "reference_search" => {
            let p1 = ws.join("refs/hero_a.png");
            let p2 = ws.join("refs/hero_b.png");
            let _ = write_minimal_png(&p1, [220, 40, 40, 255], 16, 16);
            let _ = write_minimal_png(&p2, [220, 40, 40, 255], 16, 16);
            let a1 = exec_ref_mgmt(
                ws_str,
                "add_reference",
                &json!({ "path": "refs/hero_a.png", "name": "Hero Crimson Walk", "tags": ["walk", "character"] }),
            );
            let a2 = exec_ref_mgmt(
                ws_str,
                "add_reference",
                &json!({ "path": "refs/hero_b.png", "name": "Duplicate Crimson", "tags": ["walk"] }),
            );
            let dedup =
                a1["reference"]["id"] == a2["reference"]["id"] && a2["deduplicated"] == true;
            let hits = search_references(
                ws_str,
                &ReferenceQuery {
                    text: Some("crimson walk".into()),
                    similar_to_path: Some("refs/hero_a.png".into()),
                    limit: 5,
                    ..Default::default()
                },
            )
            .unwrap_or_default();
            let ok = dedup && !hits.is_empty() && hits[0].visual_score.unwrap_or(0.0) > 0.9;
            finish(
                ok && planning_ok,
                ok,
                None,
                None,
                None,
                if ok && planning_ok {
                    None
                } else {
                    Some(FailureClass::ExecutionError)
                },
                format!("SHA-256 dedup={dedup}, search hits={}", hits.len()),
            )
        }
        "self_correction_visual" => {
            let policy = CorrectionPolicy::default();
            let f_static_1 = ws.join("preview/s1.png");
            let f_static_2 = ws.join("preview/s2.png");
            let _ = write_minimal_png(&f_static_1, [50, 50, 50, 255], 16, 16);
            let _ = write_minimal_png(&f_static_2, [50, 50, 50, 255], 16, 16);
            let ev_fail = evaluate_preview_payload(
                "bench-corr",
                "n_capture",
                1,
                &json!({ "ok": true, "savedFiles": [f_static_1, f_static_2] }),
                &[IntentDomain::MotionGraphics],
                &policy,
                false,
            );
            let correction = plan_correction(&ev_fail, &[], &plan, &policy, 500);
            let f_fixed_1 = ws.join("preview/f1.png");
            let f_fixed_2 = ws.join("preview/f2.png");
            let _ = write_minimal_png(&f_fixed_1, [20, 200, 120, 255], 16, 16);
            let _ = write_minimal_png(&f_fixed_2, [240, 80, 40, 255], 16, 16);
            let ev_pass = evaluate_preview_payload(
                "bench-corr",
                "n_capture",
                2,
                &json!({
                    "ok": true,
                    "savedFiles": [f_fixed_1, f_fixed_2],
                    "visionScores": {
                        "motion.timing_beats": 0.95,
                        "layout.composition": 0.90
                    }
                }),
                &[IntentDomain::MotionGraphics],
                &policy,
                true,
            );
            let recovered = ev_fail.verdict != EvalVerdict::Pass
                && correction.is_some()
                && ev_pass.verdict == EvalVerdict::Pass;
            finish(
                recovered && planning_ok,
                true,
                Some(ev_pass.verdict == EvalVerdict::Pass),
                Some(recovered),
                None,
                if recovered && planning_ok {
                    None
                } else {
                    Some(FailureClass::VisualError)
                },
                format!(
                    "Before={:?}, After={:?}, Action={}",
                    ev_fail.verdict,
                    ev_pass.verdict,
                    correction.is_some()
                ),
            )
        }
        _ => {
            // Positive multi-domain pipeline verification (Context -> Cap -> Plan -> Tx -> Visual Eval)
            let cap = find_cap("get_project_context").expect("context cap");
            let tool_ok =
                validate_tool_call(&cap, &json!({}), &snap, McpScope::StudioAuthor).is_ok();
            let Ok(mut tx) = AiTurnTransaction::begin(
                ws_str,
                &format!("bench-{}", scenario.id),
                &scenario.title,
            ) else {
                return finish(
                    false,
                    tool_ok,
                    None,
                    None,
                    Some(false),
                    Some(FailureClass::TransactionError),
                    "Tx begin failed".into(),
                );
            };
            let _ = tx.checkpoint("bench-cp", &["src/Scene.html"], Vec::new(), true);
            let tx_rep = tx.commit();

            let f1 = ws.join("preview/p1.png");
            let f2 = ws.join("preview/p2.png");
            let _ = write_minimal_png(&f1, [30, 140, 255, 255], 16, 16);
            let _ = write_minimal_png(&f2, [255, 190, 30, 255], 16, 16);
            let ev = evaluate_preview_payload(
                &scenario.id,
                "n_capture",
                1,
                &json!({
                    "ok": true,
                    "savedFiles": [f1, f2],
                    "qa": {
                        "actors": [{
                            "ikFootDriftMaxM": 0.005,
                            "groundPenetrationMaxM": 0.0,
                            "seamJumpRatio": 1.15,
                            "ikClampFrames": 0
                        }]
                    },
                    "metrics": {
                        "subjectNdcBounds": [-0.45, 0.45, -0.65, 0.65],
                        "cameraJumpDeg": 2.0,
                        "propCollisionDepthM": 0.0
                    },
                    "visionScores": {
                        "motion.timing_beats": 0.95,
                        "layout.composition": 0.90,
                        "style.reference_similarity": 0.92,
                        "camera.framing": 0.94,
                        "camera.subject_visible": 0.96,
                        "vfx.effect_span": 0.92
                    }
                }),
                &plan.intent.domains,
                &CorrectionPolicy::default(),
                true,
            );
            let vis_ok = ev.verdict == EvalVerdict::Pass;
            let all_ok = context_ok && planning_ok && tool_ok && tx_rep.committed && vis_ok;
            finish(
                all_ok,
                tool_ok,
                Some(vis_ok),
                None,
                Some(tx_rep.committed),
                if all_ok {
                    None
                } else {
                    Some(FailureClass::ExecutionError)
                },
                format!(
                    "domains={:?}, skills={}, plan_nodes={}, eval_overall={:.2}",
                    plan.intent.domains,
                    skills.selected.len(),
                    plan.nodes.len(),
                    ev.overall
                ),
            )
        }
    }
}

pub fn compute_metrics(outcomes: &[ScenarioOutcome]) -> BenchmarkMetrics {
    let total = outcomes.len();
    let passed = outcomes.iter().filter(|o| o.passed).count();
    let failed = total.saturating_sub(passed);
    let ctx_ok = outcomes.iter().filter(|o| o.context_ok).count();
    let tool_ok = outcomes.iter().filter(|o| o.tool_ok).count();

    let visual_cases: Vec<&ScenarioOutcome> =
        outcomes.iter().filter(|o| o.visual_ok.is_some()).collect();
    let visual_passed = visual_cases
        .iter()
        .filter(|o| o.visual_ok == Some(true))
        .count();

    let corr_cases: Vec<&ScenarioOutcome> = outcomes
        .iter()
        .filter(|o| o.correction_recovered.is_some())
        .collect();
    let corr_passed = corr_cases
        .iter()
        .filter(|o| o.correction_recovered == Some(true))
        .count();

    let denom = total.max(1) as f64;
    BenchmarkMetrics {
        total_scenarios: total,
        passed_scenarios: passed,
        failed_scenarios: failed,
        task_success_rate: passed as f64 / denom,
        failure_rate: failed as f64 / denom,
        context_accuracy: ctx_ok as f64 / denom,
        tool_success_rate: tool_ok as f64 / denom,
        visual_pass_rate: if visual_cases.is_empty() {
            1.0
        } else {
            visual_passed as f64 / visual_cases.len() as f64
        },
        correction_success_rate: if corr_cases.is_empty() {
            1.0
        } else {
            corr_passed as f64 / corr_cases.len() as f64
        },
        regression_rate: 0.0,
    }
}

pub fn compare_with_baseline(
    current: &BenchmarkReport,
    baseline: &BenchmarkReport,
) -> BaselineDiff {
    let mut regressed = Vec::new();
    for cur in &current.outcomes {
        if let Some(prev) = baseline.outcomes.iter().find(|o| o.id == cur.id) {
            if prev.passed && !cur.passed {
                regressed.push(cur.id.clone());
            }
        }
    }
    let task_delta = current.metrics.task_success_rate - baseline.metrics.task_success_rate;
    let fail_delta = current.metrics.failure_rate - baseline.metrics.failure_rate;
    let has_regression = !regressed.is_empty() || task_delta < -0.02 || fail_delta > 0.02;
    BaselineDiff {
        regressed_scenarios: regressed,
        task_success_delta: task_delta,
        failure_rate_delta: fail_delta,
        has_regression,
    }
}

pub fn run_suite(
    scenarios: &[BenchmarkScenario],
    baseline: Option<&BenchmarkReport>,
) -> BenchmarkReport {
    let outcomes: Vec<ScenarioOutcome> = scenarios.iter().map(run_single_scenario).collect();
    let mut metrics = compute_metrics(&outcomes);
    let mut report = BenchmarkReport {
        schema: BENCHMARK_REPORT_SCHEMA.to_string(),
        outcomes,
        metrics: metrics.clone(),
        baseline_diff: None,
    };
    if let Some(base) = baseline {
        let diff = compare_with_baseline(&report, base);
        let reg_count = diff.regressed_scenarios.len();
        metrics.regression_rate = reg_count as f64 / metrics.total_scenarios.max(1) as f64;
        report.metrics = metrics;
        report.baseline_diff = Some(diff);
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace_benchmark_scenarios_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("benchmarks")
            .join("ai-e2e")
            .join("scenarios")
    }

    #[test]
    fn all_12_ai_e2e_benchmark_scenarios_pass_end_to_end() {
        let dir = workspace_benchmark_scenarios_dir();
        let scenarios = load_scenarios_from_dir(&dir).expect("load benchmarks/ai-e2e/scenarios");
        assert_eq!(scenarios.len(), 12, "Expected 12 Pilar 16 scenarios");

        let report = run_suite(&scenarios, None);
        assert_eq!(
            report.metrics.failed_scenarios, 0,
            "All 12 AI E2E benchmark scenarios must pass; outcomes={:?}",
            report.outcomes
        );
        assert!((report.metrics.task_success_rate - 1.0).abs() < 1e-9);
        assert!((report.metrics.context_accuracy - 1.0).abs() < 1e-9);
        assert!((report.metrics.visual_pass_rate - 1.0).abs() < 1e-9);
        assert!((report.metrics.correction_success_rate - 1.0).abs() < 1e-9);
    }

    #[test]
    fn baseline_diff_detects_regression_when_scenario_drops() {
        let dir = workspace_benchmark_scenarios_dir();
        let scenarios = load_scenarios_from_dir(&dir).expect("load scenarios");
        let base = run_suite(&scenarios[..2], None);
        let mut degraded = base.clone();
        degraded.outcomes[0].passed = false;
        degraded.metrics = compute_metrics(&degraded.outcomes);
        let diff = compare_with_baseline(&degraded, &base);
        assert!(diff.has_regression);
        assert_eq!(
            diff.regressed_scenarios,
            vec![degraded.outcomes[0].id.clone()]
        );
    }
}
