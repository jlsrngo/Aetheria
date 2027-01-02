pub mod critic;
pub mod measure_image;
pub mod spec_from_measure;

pub use critic::{
    critic_composite_score, critique_render_images, evaluate_critic_turn, run_bounded_critic_loop,
    validate_critic_thresholds, CriticConvergenceReport, CriticConvergenceStatus,
    CriticConvergenceStep, CriticReport, CriticThresholds, CriticTurnDecision, LandmarkError,
    SliceDelta,
};
pub use measure_image::{
    extract_silhouette_landmarks, mask_foreground_bbox, measure_dynamic_image_to_doc,
    measure_multiview_to_doc, measure_side_depth_ratio, measure_slice_widths, DEFAULT_SLICE_FRACS,
};
pub use spec_from_measure::{
    build_parametric_ir_from_measure_doc, derive_spec_from_measure_doc,
};

use crate::engine::universal_construction::compile_measure_doc;
use crate::tool::path_guard::resolve_isolated_path;
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn parse_landmarks_map(val: Option<&Value>) -> BTreeMap<String, [f64; 2]> {
    let mut out = BTreeMap::new();
    let Some(obj) = val.and_then(Value::as_object) else {
        return out;
    };
    for (k, v) in obj {
        if let Some(arr) = v.as_array() {
            if arr.len() >= 2 {
                if let (Some(u), Some(vv)) = (arr[0].as_f64(), arr[1].as_f64()) {
                    if u.is_finite() && vv.is_finite() {
                        out.insert(k.clone(), [u, vv]);
                    }
                }
            }
        }
    }
    out
}

fn parse_pair_specs(val: Option<&Value>) -> Vec<(String, [String; 2], [String; 2], Option<f64>)> {
    let mut out = Vec::new();
    let Some(arr) = val.and_then(Value::as_array) else {
        return out;
    };
    for item in arr {
        let Some(id) = item.get("id").and_then(Value::as_str) else {
            continue;
        };
        let Some(num) = item.get("num").and_then(Value::as_array) else {
            continue;
        };
        let Some(den) = item.get("den").and_then(Value::as_array) else {
            continue;
        };
        if num.len() != 2 || den.len() != 2 {
            continue;
        }
        let (Some(na), Some(nb), Some(da), Some(db)) = (
            num[0].as_str(),
            num[1].as_str(),
            den[0].as_str(),
            den[1].as_str(),
        ) else {
            continue;
        };
        let tol = item.get("tolerance").and_then(Value::as_f64);
        out.push((
            id.to_string(),
            [na.to_string(), nb.to_string()],
            [da.to_string(), db.to_string()],
            tol,
        ));
    }
    out
}

pub fn execute_measure_reference_action(workspace_dir: &str, args: &Value) -> Value {
    let raw_in = args
        .get("inputPath")
        .or_else(|| args.get("referencePath"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let Some(rel_in) = raw_in else {
        return json!({
            "ok": false,
            "error": "[CHECK] measure_reference requires 'inputPath' or 'referencePath' (workspace-relative PNG/JPEG/WebP)."
        });
    };
    let in_path = match resolve_isolated_path(workspace_dir, rel_in) {
        Ok(p) => p,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let img = match image::open(&in_path) {
        Ok(i) => i,
        Err(e) => {
            return json!({
                "ok": false,
                "error": format!("[CHECK] Failed decoding image '{}': {e}", rel_in)
            })
        }
    };

    let side_img = if let Some(rel_side) = args
        .get("sideImagePath")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let side_path = match resolve_isolated_path(workspace_dir, rel_side) {
            Ok(p) => p,
            Err(e) => return json!({ "ok": false, "error": e }),
        };
        match image::open(&side_path) {
            Ok(i) => Some(i),
            Err(e) => {
                return json!({
                    "ok": false,
                    "error": format!("[CHECK] Failed decoding side image '{}': {e}", rel_side)
                })
            }
        }
    } else {
        None
    };

    let ref_h = args
        .get("referenceHeightM")
        .and_then(Value::as_f64)
        .unwrap_or(1.0);
    let tol = args
        .get("tolerance")
        .and_then(Value::as_f64)
        .unwrap_or(0.08);
    let slice_fracs_vec: Option<Vec<f64>> = args
        .get("sliceFracs")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_f64).collect());
    let landmarks = parse_landmarks_map(args.get("landmarks"));
    let pair_specs = parse_pair_specs(args.get("pairSpecs"));

    let doc = measure_multiview_to_doc(
        &img,
        side_img.as_ref(),
        rel_in,
        ref_h,
        slice_fracs_vec.as_deref(),
        landmarks,
        &pair_specs,
        tol,
    );

    let target_part = args
        .get("targetPart")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("body");

    let mut lm_anchors = BTreeMap::new();
    if let Some(map_obj) = args.get("landmarkAnchors").and_then(Value::as_object) {
        for (k, v) in map_obj {
            if let Some(s) = v.as_str() {
                lm_anchors.insert(k.clone(), s.to_string());
            }
        }
    }

    let compiled = match compile_measure_doc(&doc, target_part, &lm_anchors) {
        Ok(c) => c,
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    let derived_spec = if let Some(builder_id) = args
        .get("deriveBuilder")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        match derive_spec_from_measure_doc(&doc, builder_id, args.get("specOverrides")) {
            Ok(v) => Some(v),
            Err(e) => return json!({ "ok": false, "error": e }),
        }
    } else {
        None
    };

    json!({
        "ok": true,
        "measureDoc": doc,
        "compiledConstraints": compiled,
        "derivedSpec": derived_spec
    })
}

pub fn execute_critique_render_action(workspace_dir: &str, args: &Value) -> Value {
    let raw_ref = args
        .get("referencePath")
        .or_else(|| args.get("inputPath"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let raw_cand = args
        .get("renderPath")
        .or_else(|| args.get("comparePath"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let (Some(rel_ref), Some(rel_cand)) = (raw_ref, raw_cand) else {
        return json!({
            "ok": false,
            "error": "[CHECK] critique_render requires 'referencePath' and 'renderPath' (workspace-relative PNG/JPEG/WebP)."
        });
    };

    let ref_path = match resolve_isolated_path(workspace_dir, rel_ref) {
        Ok(p) => p,
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let cand_path = match resolve_isolated_path(workspace_dir, rel_cand) {
        Ok(p) => p,
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    let ref_img = match image::open(&ref_path) {
        Ok(i) => i,
        Err(e) => {
            return json!({
                "ok": false,
                "error": format!("[CHECK] Failed decoding reference image '{}': {e}", rel_ref)
            })
        }
    };
    let cand_img = match image::open(&cand_path) {
        Ok(i) => i,
        Err(e) => {
            return json!({
                "ok": false,
                "error": format!("[CHECK] Failed decoding render image '{}': {e}", rel_cand)
            })
        }
    };

    let ref_lm = parse_landmarks_map(args.get("referenceLandmarks"));
    let cand_lm = parse_landmarks_map(args.get("renderLandmarks"));
    let thresholds = if let Some(raw_th) = args.get("thresholds") {
        let parsed = match serde_json::from_value::<CriticThresholds>(raw_th.clone()) {
            Ok(t) => t,
            Err(e) => {
                return json!({
                    "ok": false,
                    "error": format!("[CHECK] Invalid critic thresholds: {e}")
                })
            }
        };
        match validate_critic_thresholds(parsed) {
            Ok(t) => Some(t),
            Err(e) => return json!({ "ok": false, "error": e }),
        }
    } else {
        None
    };

    let report = critique_render_images(&ref_img, &cand_img, &ref_lm, &cand_lm, thresholds);
    let prev_score = args.get("previousScore").and_then(Value::as_f64);
    let min_imp = args
        .get("minImprovement")
        .and_then(Value::as_f64)
        .unwrap_or(0.005);
    let convergence = evaluate_critic_turn(&report, prev_score, min_imp);
    json!({
        "ok": true,
        "referencePath": rel_ref,
        "renderPath": rel_cand,
        "critic": report,
        "convergence": convergence
    })
}
