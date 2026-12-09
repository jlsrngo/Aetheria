//! Hybrid Visual Evaluation Contract, Criteria Selector & Bounded Targeted Correction Loop (`Pilar 13` — Fase 4).

use crate::session::agent_turn::plan::{is_node_write_tool, IntentDomain, TaskPlan};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub const VISUAL_EVAL_SCHEMA: &str = "aetheria.visual-eval/v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EvalMethod {
    Geometry,
    Runtime,
    ImageCompare,
    Vision,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EvalVerdict {
    Pass,
    Fail,
    Uncertain,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CapturedFrameMeta {
    pub timestamp: f64,
    pub path: String,
    pub digest: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CriterionResult {
    pub id: String,
    pub method: EvalMethod,
    pub score: Option<f64>,
    pub passed: Option<bool>,
    pub evidence: Vec<String>,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VisualEvaluation {
    pub schema: String,
    pub turn_id: String,
    pub plan_node_id: String,
    pub attempt: u32,
    pub frames: Vec<CapturedFrameMeta>,
    pub criteria: Vec<CriterionResult>,
    pub overall: f64,
    pub verdict: EvalVerdict,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub correction_hint: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub patches: Vec<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionPolicy {
    pub max_attempts: u32,
    pub min_improvement: f64,
    pub overall_threshold: f64,
    pub max_wall_time_ms: u64,
    pub allow_risky_ops: bool,
}

impl Default for CorrectionPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 3,
            min_improvement: 0.02,
            overall_threshold: 0.65,
            max_wall_time_ms: 120_000,
            allow_risky_ops: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionAction {
    pub target_node_id: String,
    pub failed_criteria: Vec<String>,
    pub suggested_tool: String,
    pub patch_hint: String,
    pub requires_confirmation: bool,
    pub reason: String,
}

/// Selects relevant objective/hybrid criteria for the requested domains (never evaluates unrelated criteria).
pub fn select_criteria_for_domains(domains: &[IntentDomain]) -> Vec<(&'static str, EvalMethod)> {
    let mut out = vec![
        ("runtime.no_errors", EvalMethod::Runtime),
        ("render.non_identical_frames", EvalMethod::ImageCompare),
    ];
    for d in domains {
        match d {
            IntentDomain::Character => {
                out.push(("motion.continuity", EvalMethod::Geometry));
                out.push(("pose.foot_contact", EvalMethod::Geometry));
            }
            IntentDomain::Object => {
                out.push(("object.transform_consistency", EvalMethod::Geometry));
                out.push(("object.attachment", EvalMethod::Runtime));
            }
            IntentDomain::Camera => {
                out.push(("camera.subject_visible", EvalMethod::Geometry));
                out.push(("camera.framing", EvalMethod::Vision));
            }
            IntentDomain::MotionGraphics => {
                out.push(("motion.timing_beats", EvalMethod::Runtime));
                out.push(("layout.composition", EvalMethod::Vision));
            }
            IntentDomain::Vfx => {
                out.push(("vfx.effect_span", EvalMethod::Runtime));
            }
            IntentDomain::Composition => {
                out.push(("style.reference_similarity", EvalMethod::ImageCompare));
            }
        }
    }
    out
}

fn sha256_short(input: &str) -> String {
    let mut h = Sha256::new();
    h.update(input.as_bytes());
    let d = h.finalize();
    d[..8].iter().map(|b| format!("{:02x}", b)).collect()
}

fn extract_captured_frames(
    raw: &Value,
) -> (Vec<CapturedFrameMeta>, std::collections::HashSet<String>) {
    let raw_frames = raw
        .get("savedFiles")
        .and_then(Value::as_array)
        .filter(|arr| !arr.is_empty())
        .or_else(|| raw.get("captured").and_then(Value::as_array))
        .cloned()
        .unwrap_or_default();
    let workspace_dir = raw
        .get("workspaceDir")
        .and_then(Value::as_str)
        .unwrap_or("");

    let mut frames = Vec::new();
    let mut unique_digests = std::collections::HashSet::new();
    for (idx, item) in raw_frames.iter().enumerate() {
        let path = item
            .as_str()
            .or_else(|| item.get("path").and_then(Value::as_str))
            .unwrap_or("")
            .to_string();
        let timestamp = item
            .get("timestamp")
            .and_then(Value::as_f64)
            .unwrap_or(idx as f64 * 0.5);
        let explicit_digest = item
            .get("digest")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let digest = if let Some(d) = explicit_digest {
            d
        } else {
            let direct = std::path::Path::new(&path);
            let resolved = if !path.is_empty() && direct.is_file() {
                Some(direct.to_path_buf())
            } else if !path.is_empty() && !workspace_dir.is_empty() {
                let candidate = std::path::Path::new(workspace_dir).join(&path);
                candidate.is_file().then_some(candidate)
            } else {
                None
            };
            if let Some(file_path) = resolved {
                std::fs::read(&file_path)
                    .map(|b| {
                        let mut h = Sha256::new();
                        h.update(&b);
                        h.finalize()[..8]
                            .iter()
                            .map(|x| format!("{:02x}", x))
                            .collect()
                    })
                    .unwrap_or_else(|_| sha256_short(&path))
            } else {
                sha256_short(&path)
            }
        };
        unique_digests.insert(digest.clone());
        frames.push(CapturedFrameMeta {
            timestamp,
            path,
            digest,
        });
    }
    (frames, unique_digests)
}

/// Evaluates an existing `capture_film_preview` output JSON honestly with method + evidence per criterion.
/// Never returns `Pass` when capture failed, frames are empty, or frames are all identical.
pub fn evaluate_preview_payload(
    turn_id: &str,
    plan_node_id: &str,
    attempt: u32,
    raw: &Value,
    domains: &[IntentDomain],
    policy: &CorrectionPolicy,
    vision_available: bool,
) -> VisualEvaluation {
    let raw_ok = raw.get("ok").and_then(Value::as_bool).unwrap_or(false);
    let (frames, unique_digests) = extract_captured_frames(raw);

    if !raw_ok || frames.is_empty() {
        return VisualEvaluation {
            schema: VISUAL_EVAL_SCHEMA.to_string(),
            turn_id: turn_id.to_string(),
            plan_node_id: plan_node_id.to_string(),
            attempt,
            frames,
            criteria: vec![CriterionResult {
                id: "render.capture_present".to_string(),
                method: EvalMethod::Runtime,
                score: Some(0.0),
                passed: Some(false),
                evidence: vec![raw
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("No captured frames")
                    .to_string()],
                note: "Capture failed or returned zero frames; never pass empty capture."
                    .to_string(),
            }],
            overall: 0.0,
            verdict: EvalVerdict::Fail,
            correction_hint: Some(
                "Fix render/runtime failure so preview captures at least 2 distinct frames."
                    .to_string(),
            ),
            patches: Vec::new(),
        };
    }

    let mut criteria = Vec::new();
    let mut patches: Vec<Value> = Vec::new();
    let selected = select_criteria_for_domains(domains);
    let runtime_err_count = raw
        .get("runtimeErrorsCount")
        .and_then(Value::as_u64)
        .unwrap_or_else(|| {
            raw.get("runtimeErrors")
                .and_then(Value::as_array)
                .map(|a| a.len() as u64)
                .unwrap_or(0)
        });
    let ref_score = raw
        .pointer("/referenceComparison/overallScore")
        .or_else(|| raw.pointer("/referenceComparison/overall"))
        .or_else(|| raw.pointer("/referenceComparison/overallFidelity"))
        .or_else(|| raw.pointer("/visionScores/style.reference_similarity"))
        .and_then(Value::as_f64);
    let frozen_flag = raw
        .get("allFramesIdentical")
        .and_then(Value::as_bool)
        .or_else(|| {
            raw.get("identicalFramesWarning")
                .and_then(Value::as_str)
                .map(|s| !s.is_empty())
        })
        .unwrap_or(frames.len() >= 2 && unique_digests.len() <= 1);

    for (cid, method) in selected {
        match cid {
            "runtime.no_errors" => {
                let pass = runtime_err_count == 0;
                criteria.push(CriterionResult {
                    id: cid.to_string(),
                    method,
                    score: Some(if pass { 1.0 } else { 0.0 }),
                    passed: Some(pass),
                    evidence: vec![format!("runtimeErrorsCount={}", runtime_err_count)],
                    note: if pass {
                        "Zero browser console/runtime errors".into()
                    } else {
                        format!("{} runtime error(s) detected", runtime_err_count)
                    },
                });
            }
            "render.non_identical_frames" => {
                let pass = !frozen_flag;
                criteria.push(CriterionResult {
                    id: cid.to_string(),
                    method,
                    score: Some(if pass { 1.0 } else { 0.0 }),
                    passed: Some(pass),
                    evidence: vec![format!(
                        "uniqueDigests={}/{}",
                        unique_digests.len(),
                        frames.len()
                    )],
                    note: if pass {
                        "Captured frames show visual change across timestamps".into()
                    } else {
                        "All captured frames appear identical / frozen".into()
                    },
                });
            }
            "style.reference_similarity" => {
                if let Some(sc) = ref_score {
                    let pass = sc >= policy.overall_threshold;
                    criteria.push(CriterionResult {
                        id: cid.to_string(),
                        method,
                        score: Some(sc),
                        passed: Some(pass),
                        evidence: vec![format!("referenceComparison={:.3}", sc)],
                        note: format!("Threshold={:.2}", policy.overall_threshold),
                    });
                } else {
                    criteria.push(CriterionResult {
                        id: cid.to_string(),
                        method,
                        score: None,
                        passed: None,
                        evidence: vec![],
                        note: "No reference comparison available; marked Uncertain.".to_string(),
                    });
                }
            }
            "pose.foot_contact" => {
                let drift = raw
                    .pointer("/qa/actors/0/ikFootDriftMaxM")
                    .or_else(|| raw.pointer("/metrics/footDriftM"))
                    .and_then(Value::as_f64);
                let pen = raw
                    .pointer("/qa/actors/0/groundPenetrationMaxM")
                    .or_else(|| raw.pointer("/metrics/groundPenetrationM"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                if let Some(d) = drift {
                    let pass = d <= 0.015 && pen <= 0.010;
                    let score = (1.0 - (d / 0.030)).clamp(0.0, 1.0);
                    if !pass {
                        patches.push(serde_json::json!({ "op": "replace", "path": "/scenePlan/beats/0/base", "value": "idle" }));
                    }
                    criteria.push(CriterionResult {
                        id: cid.to_string(),
                        method,
                        score: Some(score),
                        passed: Some(pass),
                        evidence: vec![format!("footDriftM={d:.4}, groundPenM={pen:.4}")],
                        note: if pass {
                            "Foot contact within <=15mm drift".into()
                        } else {
                            format!("Foot slip {d:.4}m / penetration {pen:.4}m on beat[0]")
                        },
                    });
                } else {
                    criteria.push(CriterionResult {
                        id: cid.to_string(),
                        method,
                        score: None,
                        passed: None,
                        evidence: vec![],
                        note:
                            "unmeasured: supply qa.actors[0].ikFootDriftMaxM or metrics.footDriftM"
                                .into(),
                    });
                }
            }
            "motion.continuity" => {
                let jump = raw
                    .pointer("/qa/actors/0/seamJumpRatio")
                    .or_else(|| raw.pointer("/metrics/seamJumpRatio"))
                    .and_then(Value::as_f64);
                let clamps = raw
                    .pointer("/qa/actors/0/ikClampFrames")
                    .or_else(|| raw.pointer("/metrics/ikClampFrames"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                if let Some(j) = jump {
                    let pass = j <= 4.0 && clamps == 0;
                    let score = (1.0 - ((j - 1.0).max(0.0) / 6.0)).clamp(0.0, 1.0);
                    if !pass {
                        patches.push(serde_json::json!({ "op": "replace", "path": "/scenePlan/beats/0/t", "value": [0.0, 2.5] }));
                    }
                    criteria.push(CriterionResult {
                        id: cid.to_string(),
                        method,
                        score: Some(score),
                        passed: Some(pass),
                        evidence: vec![format!("seamJumpRatio={j:.2}, ikClampFrames={clamps}")],
                        note: if pass {
                            "Motion continuity smooth".into()
                        } else {
                            format!("Seam jump {j:.2}x / clamps={clamps} on beat[0]")
                        },
                    });
                } else {
                    criteria.push(CriterionResult {
                        id: cid.to_string(),
                        method,
                        score: None,
                        passed: None,
                        evidence: vec![],
                        note:
                            "unmeasured: supply qa.actors[0].seamJumpRatio or metrics.seamJumpRatio"
                                .into(),
                    });
                }
            }
            "camera.framing" | "camera.subject_visible" => {
                if let Some(arr) = raw
                    .pointer("/metrics/subjectNdcBounds")
                    .and_then(Value::as_array)
                    .filter(|a| a.len() == 4)
                {
                    let b: Vec<f64> = arr.iter().filter_map(Value::as_f64).collect();
                    let in_bounds = b.len() == 4
                        && b[0] >= -0.95
                        && b[1] <= 0.95
                        && b[2] >= -0.95
                        && b[3] <= 0.95;
                    let jump_ok = raw
                        .pointer("/metrics/cameraJumpDeg")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0)
                        <= 15.0;
                    let pass = in_bounds && jump_ok;
                    if !pass {
                        patches.push(serde_json::json!({ "op": "replace", "path": "/scenePlan/camera/fov", "value": 44.0 }));
                    }
                    criteria.push(CriterionResult {
                        id: cid.to_string(),
                        method,
                        score: Some(if pass { 1.0 } else { 0.2 }),
                        passed: Some(pass),
                        evidence: vec![format!("ndcBounds={b:?}")],
                        note: if pass {
                            "Subject framed cleanly in camera".into()
                        } else {
                            "Subject clipped or camera jump > 15deg".into()
                        },
                    });
                } else if let Some(sc) = raw
                    .pointer(&format!("/visionScores/{cid}"))
                    .and_then(Value::as_f64)
                {
                    let pass = sc >= policy.overall_threshold;
                    criteria.push(CriterionResult {
                        id: cid.to_string(),
                        method,
                        score: Some(sc),
                        passed: Some(pass),
                        evidence: vec!["visionScores".into()],
                        note: format!("Vision score={sc:.2}"),
                    });
                } else {
                    criteria.push(CriterionResult {
                        id: cid.to_string(),
                        method,
                        score: None,
                        passed: None,
                        evidence: frames.iter().take(2).map(|f| f.path.clone()).collect(),
                        note: "unmeasured: supply metrics.subjectNdcBounds or visionScores".into(),
                    });
                }
            }
            "object.transform_consistency" => {
                if let Some(col_d) = raw
                    .pointer("/metrics/propCollisionDepthM")
                    .and_then(Value::as_f64)
                {
                    let pass = col_d <= 0.02;
                    if !pass {
                        patches.push(serde_json::json!({ "op": "replace", "path": "/scenePlan/props/0/pos", "value": [0.8, 0.0, 0.0] }));
                    }
                    criteria.push(CriterionResult {
                        id: cid.to_string(),
                        method,
                        score: Some(if pass { 1.0 } else { 0.25 }),
                        passed: Some(pass),
                        evidence: vec![format!("propCollisionDepthM={col_d:.4}")],
                        note: if pass {
                            "No prop collision overlap".into()
                        } else {
                            format!("Prop collision depth {col_d:.3}m")
                        },
                    });
                } else {
                    criteria.push(CriterionResult {
                        id: cid.to_string(),
                        method,
                        score: None,
                        passed: None,
                        evidence: vec![],
                        note: "unmeasured: supply metrics.propCollisionDepthM".into(),
                    });
                }
            }
            _ => {
                if let Some(sc) = raw
                    .pointer(&format!("/visionScores/{cid}"))
                    .and_then(Value::as_f64)
                {
                    let pass = sc >= policy.overall_threshold;
                    criteria.push(CriterionResult {
                        id: cid.to_string(),
                        method,
                        score: Some(sc),
                        passed: Some(pass),
                        evidence: vec!["visionScores".into()],
                        note: format!("Vision score={sc:.2}"),
                    });
                } else {
                    let _ = vision_available;
                    criteria.push(CriterionResult {
                        id: cid.to_string(),
                        method,
                        score: None,
                        passed: None,
                        evidence: frames.iter().take(2).map(|f| f.path.clone()).collect(),
                        note: "unmeasured: Requires targeted metric or explicit visionScores."
                            .to_string(),
                    });
                }
            }
        }
    }

    let measured: Vec<f64> = criteria.iter().filter_map(|c| c.score).collect();
    let any_hard_fail = criteria.iter().any(|c| c.passed == Some(false));
    let any_uncertain = criteria.iter().any(|c| c.passed.is_none());
    let overall = if measured.is_empty() {
        0.0
    } else {
        measured.iter().sum::<f64>() / measured.len() as f64
    };

    let verdict = if any_hard_fail || overall < policy.overall_threshold {
        EvalVerdict::Fail
    } else if any_uncertain {
        EvalVerdict::Uncertain
    } else {
        EvalVerdict::Pass
    };

    let correction_hint = if verdict == EvalVerdict::Fail {
        Some(
            criteria
                .iter()
                .filter(|c| c.passed == Some(false))
                .map(|c| format!("{}: {}", c.id, c.note))
                .collect::<Vec<_>>()
                .join("; "),
        )
    } else {
        None
    };

    VisualEvaluation {
        schema: VISUAL_EVAL_SCHEMA.to_string(),
        turn_id: turn_id.to_string(),
        plan_node_id: plan_node_id.to_string(),
        attempt,
        frames,
        criteria,
        overall,
        verdict,
        correction_hint,
        patches,
    }
}

/// Decides targeted minimal correction or stops cleanly if pass / budget exhausted / stalled improvement.
pub fn plan_correction(
    eval: &VisualEvaluation,
    previous_scores: &[f64],
    plan: &TaskPlan,
    policy: &CorrectionPolicy,
    elapsed_ms: u64,
) -> Option<CorrectionAction> {
    if eval.verdict == EvalVerdict::Pass {
        return None;
    }
    if eval.attempt >= policy.max_attempts || elapsed_ms > policy.max_wall_time_ms {
        return None;
    }
    if let Some(&prev) = previous_scores.last() {
        if (eval.overall - prev) < policy.min_improvement {
            return None;
        }
    }

    let failed_ids: Vec<String> = eval
        .criteria
        .iter()
        .filter(|c| c.passed != Some(true))
        .map(|c| c.id.clone())
        .collect();
    if failed_ids.is_empty() {
        return None;
    }

    // Target the latest write/authoring node instead of regenerating everything.
    let target_node = plan
        .nodes
        .iter()
        .rev()
        .find(|n| is_node_write_tool(n.tool.as_deref()))
        .or_else(|| plan.nodes.last());
    let target_id = target_node
        .map(|n| n.id.clone())
        .unwrap_or_else(|| eval.plan_node_id.clone());
    let suggested_tool = target_node
        .and_then(|n| n.tool.clone())
        .unwrap_or_else(|| "edit".to_string());
    let requires_confirmation = !policy.allow_risky_ops && suggested_tool == "write";

    Some(CorrectionAction {
        target_node_id: target_id,
        failed_criteria: failed_ids.clone(),
        suggested_tool,
        patch_hint: eval
            .correction_hint
            .clone()
            .unwrap_or_else(|| format!("Address criteria: {}", failed_ids.join(", "))),
        requires_confirmation,
        reason: format!(
            "Attempt {}/{} overall={:.2} < threshold={:.2}",
            eval.attempt, policy.max_attempts, eval.overall, policy.overall_threshold
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::agent_turn::plan::{build_deterministic_plan, synthesize_intent};
    use crate::session::agent_turn::project_context::{
        build_project_context, retrieve_context, ContextQuery,
    };
    use serde_json::json;

    #[test]
    fn empty_or_identical_capture_never_passes() {
        let pol = CorrectionPolicy::default();
        let empty = evaluate_preview_payload(
            "t1",
            "cap",
            1,
            &json!({ "ok": false, "error": "no browser" }),
            &[IntentDomain::MotionGraphics],
            &pol,
            true,
        );
        assert_eq!(empty.verdict, EvalVerdict::Fail);

        let frozen = evaluate_preview_payload(
            "t1",
            "cap",
            1,
            &json!({
                "ok": true,
                "savedFiles": ["nonexistent_same.jpg", "nonexistent_same.jpg"],
                "allFramesIdentical": true,
                "runtimeErrorsCount": 0
            }),
            &[IntentDomain::MotionGraphics],
            &pol,
            true,
        );
        assert_eq!(frozen.verdict, EvalVerdict::Fail);
        assert!(frozen
            .criteria
            .iter()
            .any(|c| c.id == "render.non_identical_frames" && c.passed == Some(false)));
    }

    #[test]
    fn unmeasurable_criteria_mark_uncertain_when_vision_missing() {
        let pol = CorrectionPolicy {
            overall_threshold: 0.5,
            ..Default::default()
        };
        let ev = evaluate_preview_payload(
            "t1",
            "cap",
            1,
            &json!({
                "ok": true,
                "savedFiles": ["a.jpg", "b.jpg"],
                "allFramesIdentical": false,
                "runtimeErrorsCount": 0
            }),
            &[IntentDomain::Camera],
            &pol,
            false,
        );
        assert_eq!(ev.verdict, EvalVerdict::Uncertain);
        assert!(ev
            .criteria
            .iter()
            .any(|c| c.id == "camera.framing" && c.passed.is_none()));
    }

    #[test]
    fn correction_loop_stops_on_max_attempts_and_stalled_improvement() {
        let pol = CorrectionPolicy::default();
        let ctx = retrieve_context(
            &build_project_context("Z:/no_such_ws"),
            &ContextQuery::default(),
        );
        let plan = build_deterministic_plan(synthesize_intent("Fix camera", &ctx), true);
        let fail_eval = evaluate_preview_payload(
            "t1",
            "capture_preview",
            1,
            &json!({
                "ok": true,
                "savedFiles": ["a.jpg", "b.jpg"],
                "allFramesIdentical": true,
                "runtimeErrorsCount": 0
            }),
            &[IntentDomain::Camera],
            &pol,
            true,
        );

        // First attempt schedules targeted correction
        let act1 = plan_correction(&fail_eval, &[], &plan, &pol, 100);
        assert!(act1.is_some());

        // Stalled improvement (< min_improvement 0.02) stops loop
        let stalled = plan_correction(&fail_eval, &[fail_eval.overall], &plan, &pol, 100);
        assert!(stalled.is_none());

        // Reaching max_attempts (3) stops loop
        let mut at_limit = fail_eval;
        at_limit.attempt = 3;
        assert!(plan_correction(&at_limit, &[], &plan, &pol, 100).is_none());
    }

    #[test]
    fn evaluates_live_capture_film_preview_schema_with_captured_objects() {
        let pol = CorrectionPolicy::default();
        let live_pass = evaluate_preview_payload(
            "msg_1",
            "capture_film_preview",
            1,
            &json!({
                "ok": true,
                "captured": [
                    { "timestamp": 0.0, "relativeRatio": 0.0, "path": ".aetheria/preview/preview_0.jpg", "digest": "aaa111" },
                    { "timestamp": 1.5, "relativeRatio": 0.5, "path": ".aetheria/preview/preview_1.jpg", "digest": "bbb222" }
                ],
                "runtimeErrors": [],
                "visionScores": { "motion.timing_beats": 0.95, "layout.composition": 0.90 }
            }),
            &[IntentDomain::MotionGraphics],
            &pol,
            true,
        );
        assert_eq!(live_pass.frames.len(), 2);
        assert_eq!(live_pass.verdict, EvalVerdict::Pass);

        let live_frozen = evaluate_preview_payload(
            "msg_1",
            "capture_film_preview",
            1,
            &json!({
                "ok": true,
                "captured": [
                    { "timestamp": 0.0, "path": ".aetheria/preview/preview_0.jpg", "digest": "same000" },
                    { "timestamp": 1.5, "path": ".aetheria/preview/preview_1.jpg", "digest": "same000" }
                ],
                "runtimeErrors": []
            }),
            &[IntentDomain::MotionGraphics],
            &pol,
            true,
        );
        assert_eq!(live_frozen.verdict, EvalVerdict::Fail);
    }
}
