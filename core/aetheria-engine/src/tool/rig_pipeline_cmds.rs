//! Isolated workspace handlers for `rig_studio` pipeline governance commands:
//! - `asset_validate` (`assets.json` + `review.json` + SHA-256 staleness gate)
//! - `cutout_propose` (non-destructive 2.5D part offset & topological z-order proposal)
//! - `cutout_adjust` (reversible adjustment ledger: `apply` / `revert_last` / `approve`)
//! - `job_ledger` (idempotent generation job ledger: `status` / `record_intent` / `transition`)

use aetheria_rig::asset_manifest::{
    validate_asset_manifest_and_review, AssetManifestDoc, AssetReviewDoc, ReviewVerdict,
};
use aetheria_rig::cutout_assist::{
    propose_cutout_placements, AdjustmentDelta, AdjustmentLedger, CutoutProposalPartInput,
};
use aetheria_rig::cutout_slice::CutoutSliceManifest;
use aetheria_rig::decode_rgba_image;
use aetheria_rig::job_ledger::{GenerationJobLedger, JobStatus};
use base64::prelude::*;
use serde_json::{json, Value};
use std::path::Path;

use crate::paths::contains_path;
use crate::tool::path_guard::resolve_isolated_path;

pub async fn execute_asset_validate(workspace_dir: &str, args: &Value) -> Value {
    let manifest_rel = args
        .get("manifestPath")
        .or_else(|| args.get("manifest_path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("assets.json");
    let review_rel = args
        .get("reviewPath")
        .or_else(|| args.get("review_path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("review.json");

    let ws_root = Path::new(workspace_dir);
    let man_full = match resolve_isolated_path(workspace_dir, manifest_rel) {
        Ok(p) if contains_path(ws_root, &p) => p,
        Ok(_) => return json!({ "ok": false, "error": "manifestPath escapes isolated workspace" }),
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let rev_full = match resolve_isolated_path(workspace_dir, review_rel) {
        Ok(p) if contains_path(ws_root, &p) => p,
        Ok(_) => return json!({ "ok": false, "error": "reviewPath escapes isolated workspace" }),
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    let man_raw = match tokio::fs::read_to_string(&man_full).await {
        Ok(s) => s,
        Err(e) => {
            return json!({ "ok": false, "error": format!("Failed reading '{}': {e}", manifest_rel) });
        }
    };
    let rev_raw = match tokio::fs::read_to_string(&rev_full).await {
        Ok(s) => s,
        Err(e) => {
            return json!({ "ok": false, "error": format!("Failed reading '{}': {e}", review_rel) });
        }
    };
    let manifest: AssetManifestDoc = match serde_json::from_str(&man_raw) {
        Ok(m) => m,
        Err(e) => return json!({ "ok": false, "error": format!("[PERIKSA] Invalid assets.json: {e}") }),
    };
    let review: AssetReviewDoc = match serde_json::from_str(&rev_raw) {
        Ok(r) => r,
        Err(e) => return json!({ "ok": false, "error": format!("[PERIKSA] Invalid review.json: {e}") }),
    };

    let report = validate_asset_manifest_and_review(ws_root, &manifest, &review);
    let mut out = json!({
        "ok": report.ok,
        "report": report,
        "output": if report.ok {
            format!("Validated {} asset(s) ({} accepted); 0 issues.", report.checked_assets, report.accepted_assets)
        } else {
            format!("Validation failed with {} issue(s) ({} stale hash).", report.issues.len(), report.stale_hashes)
        }
    });
    if !report.ok {
        if let Some(first) = report.issues.first() {
            out["error"] = Value::String(first.message.clone());
        }
    }
    out
}

pub async fn execute_cutout_propose(workspace_dir: &str, args: &Value) -> Value {
    let asm_rel = match args
        .get("assembledImagePath")
        .or_else(|| args.get("assembled_image_path"))
        .or_else(|| args.get("inputImagePath"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(s) => s,
        None => {
            return json!({
                "ok": false,
                "error": "[PERIKSA] cutout_propose membutuhkan `assembledImagePath` dan `partsManifestPath` (`cutout-slices.json`)."
            });
        }
    };
    let parts_rel = match args
        .get("partsManifestPath")
        .or_else(|| args.get("parts_manifest_path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(s) => s,
        None => {
            return json!({
                "ok": false,
                "error": "[PERIKSA] cutout_propose membutuhkan `partsManifestPath` menuju `cutout-slices.json`."
            });
        }
    };

    let ws_root = Path::new(workspace_dir);
    let asm_full = match resolve_isolated_path(workspace_dir, asm_rel) {
        Ok(p) if contains_path(ws_root, &p) => p,
        Ok(_) => return json!({ "ok": false, "error": "assembledImagePath escapes isolated workspace" }),
        Err(e) => return json!({ "ok": false, "error": e }),
    };
    let parts_full = match resolve_isolated_path(workspace_dir, parts_rel) {
        Ok(p) if contains_path(ws_root, &p) => p,
        Ok(_) => return json!({ "ok": false, "error": "partsManifestPath escapes isolated workspace" }),
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    let default_out_dir = Path::new(parts_rel)
        .parent()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "output/cutout-assist".to_string());
    let out_rel = args
        .get("outputDir")
        .or_else(|| args.get("output_dir"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&default_out_dir)
        .trim_end_matches('/')
        .to_string();
    let out_dir = match crate::tool::resolve_writable_isolated_path(workspace_dir, &out_rel) {
        Ok(p) if contains_path(ws_root, &p) => p,
        Ok(_) => return json!({ "ok": false, "error": "outputDir escapes isolated workspace" }),
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    let scales: Vec<f32> = args
        .get("scales")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_f64)
                .map(|v| (v as f32).clamp(0.4, 2.5))
                .collect()
        })
        .filter(|v: &Vec<f32>| !v.is_empty())
        .unwrap_or_else(|| vec![0.9, 1.0, 1.1]);
    let init_ledger = args
        .get("initLedger")
        .and_then(Value::as_bool)
        .unwrap_or(true);

    let ws_root_owned = ws_root.to_path_buf();
    let out_rel_clone = out_rel.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<(Value, String, String, String), String> {
        let asm_bytes = std::fs::read(&asm_full)
            .map_err(|e| format!("Gagal membaca assembledImagePath: {e}"))?;
        let (aw, ah, asm_rgba) = decode_rgba_image(&asm_bytes)?;

        let slice_raw = std::fs::read_to_string(&parts_full)
            .map_err(|e| format!("Gagal membaca partsManifestPath: {e}"))?;
        let slice_man: CutoutSliceManifest = serde_json::from_str(&slice_raw)
            .map_err(|e| format!("[PERIKSA] Invalid cutout-slices.json: {e}"))?;
        let parts_base = parts_full.parent().unwrap_or(&ws_root_owned);

        let mut inputs = Vec::with_capacity(slice_man.parts.len());
        for p in &slice_man.parts {
            let p_path = parts_base.join(&p.file);
            if !contains_path(&ws_root_owned, &p_path) {
                return Err(format!("Part '{}' escapes isolated workspace", p.file));
            }
            let p_bytes = std::fs::read(&p_path)
                .map_err(|e| format!("Gagal membaca part '{}': {e}", p.file))?;
            let (pw, ph, prgba) = decode_rgba_image(&p_bytes)?;
            inputs.push(CutoutProposalPartInput {
                part_id: p.id.clone(),
                width: pw,
                height: ph,
                rgba: prgba,
            });
        }

        let (mut proposal, overlay_png) =
            propose_cutout_placements(aw, ah, &asm_rgba, &inputs, &scales)?;
        std::fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;

        let overlay_rel = format!("{out_rel_clone}/cutout_proposal_overlay.png");
        proposal.overlay_path = Some(overlay_rel.clone());
        std::fs::write(out_dir.join("cutout_proposal_overlay.png"), &overlay_png)
            .map_err(|e| e.to_string())?;

        let prop_rel = format!("{out_rel_clone}/cutout-proposal.json");
        std::fs::write(
            out_dir.join("cutout-proposal.json"),
            serde_json::to_string_pretty(&proposal).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

        let ledger_rel = format!("{out_rel_clone}/cutout-adjustments.json");
        if init_ledger && !out_dir.join("cutout-adjustments.json").exists() {
            let ledger = AdjustmentLedger::from_proposal(&proposal);
            std::fs::write(
                out_dir.join("cutout-adjustments.json"),
                serde_json::to_string_pretty(&ledger).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
        }

        let prop_val = serde_json::to_value(&proposal).map_err(|e| e.to_string())?;
        let data_url = format!("data:image/png;base64,{}", BASE64_STANDARD.encode(&overlay_png));
        Ok((prop_val, prop_rel, ledger_rel, data_url))
    })
    .await;

    match res {
        Ok(Ok((proposal, prop_rel, ledger_rel, overlay_url))) => json!({
            "ok": true,
            "proposalPath": prop_rel,
            "overlayPath": format!("{out_rel}/cutout_proposal_overlay.png"),
            "ledgerPath": ledger_rel,
            "proposal": proposal,
            "output": "Generated non-destructive 2.5D placement & occlusion proposal + overlay for inspection.",
            "_vision_images": [overlay_url],
            "_vision_image_labels": [format!("{out_rel}/cutout_proposal_overlay.png (non-binding proposal overlay)")],
        }),
        Ok(Err(e)) => json!({ "ok": false, "error": e }),
        Err(e) => json!({ "ok": false, "error": format!("cutout_propose failed: {e}") }),
    }
}

pub async fn execute_cutout_adjust(workspace_dir: &str, args: &Value) -> Value {
    let ledger_rel = args
        .get("ledgerPath")
        .or_else(|| args.get("ledger_path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("cutout-adjustments.json");
    let ws_root = Path::new(workspace_dir);
    let ledger_full = match crate::tool::resolve_writable_isolated_path(workspace_dir, ledger_rel) {
        Ok(p) if contains_path(ws_root, &p) => p,
        Ok(_) => return json!({ "ok": false, "error": "ledgerPath escapes isolated workspace" }),
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    let raw = match tokio::fs::read_to_string(&ledger_full).await {
        Ok(s) => s,
        Err(e) => return json!({ "ok": false, "error": format!("Failed reading '{}': {e}", ledger_rel) }),
    };
    let mut ledger: AdjustmentLedger = match serde_json::from_str(&raw) {
        Ok(l) => l,
        Err(e) => return json!({ "ok": false, "error": format!("[PERIKSA] Invalid cutout-adjustments.json: {e}") }),
    };

    let mode = args
        .get("subAction")
        .or_else(|| args.get("mode"))
        .and_then(Value::as_str)
        .unwrap_or("apply");

    match mode {
        "apply" => {
            let Some(part_id) = args.get("partId").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
                return json!({ "ok": false, "error": "[PERIKSA] cutout_adjust mode=apply wajib menyertakan `partId`." });
            };
            let source = args.get("source").and_then(Value::as_str).unwrap_or("agent");
            let evidence = args.get("evidence").and_then(Value::as_str).unwrap_or("manual adjustment");
            let z_order_delta = match args.get("zOrderDelta").and_then(Value::as_i64) {
                Some(value) => match i32::try_from(value) {
                    Ok(value) => value,
                    Err(_) => return json!({ "ok": false, "error": "[PERIKSA] zOrderDelta di luar rentang i32." }),
                },
                None => 0,
            };
            let delta = AdjustmentDelta {
                dx_px: args.get("dxPx").and_then(Value::as_f64).unwrap_or(0.0) as f32,
                dy_px: args.get("dyPx").and_then(Value::as_f64).unwrap_or(0.0) as f32,
                pivot_dx: args.get("pivotDx").and_then(Value::as_f64).unwrap_or(0.0) as f32,
                pivot_dy: args.get("pivotDy").and_then(Value::as_f64).unwrap_or(0.0) as f32,
                z_order_delta,
                scale_mul: args.get("scaleMul").and_then(Value::as_f64).unwrap_or(1.0) as f32,
            };
            match ledger.apply_adjustment(part_id, source, delta, evidence) {
                Ok(rec) => {
                    let rec_val = serde_json::to_value(rec).unwrap_or(Value::Null);
                    if let Err(e) = save_json(&ledger_full, &ledger).await {
                        return json!({ "ok": false, "error": e });
                    }
                    json!({ "ok": true, "record": rec_val, "states": ledger.states })
                }
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "revert_last" => match ledger.revert_last() {
            Ok(id) => {
                if let Err(e) = save_json(&ledger_full, &ledger).await {
                    return json!({ "ok": false, "error": e });
                }
                json!({ "ok": true, "revertedRecordId": id, "states": ledger.states })
            }
            Err(e) => json!({ "ok": false, "error": e }),
        },
        "approve" => {
            let Some(rec_id) = args.get("recordId").and_then(Value::as_u64).map(|v| v as usize) else {
                return json!({ "ok": false, "error": "[PERIKSA] cutout_adjust mode=approve membutuhkan `recordId`." });
            };
            let verdict = match args.get("verdict").and_then(Value::as_str).unwrap_or("approved") {
                "approved" => ReviewVerdict::Approved,
                "rejected" => ReviewVerdict::Rejected,
                "needsFix" => ReviewVerdict::NeedsFix,
                _ => ReviewVerdict::Pending,
            };
            let evidence = args.get("evidence").and_then(Value::as_str).unwrap_or("");
            match ledger.approve_record(rec_id, verdict, evidence) {
                Ok(()) => {
                    if let Err(e) = save_json(&ledger_full, &ledger).await {
                        return json!({ "ok": false, "error": e });
                    }
                    json!({ "ok": true, "recordId": rec_id })
                }
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        other => json!({ "ok": false, "error": format!("Unknown cutout_adjust mode '{}'. Use apply | revert_last | approve.", other) }),
    }
}

pub async fn execute_job_ledger(workspace_dir: &str, args: &Value) -> Value {
    let ledger_rel = args
        .get("ledgerPath")
        .or_else(|| args.get("ledger_path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("generation-jobs.json");
    let ws_root = Path::new(workspace_dir);
    let ledger_full = match crate::tool::resolve_writable_isolated_path(workspace_dir, ledger_rel) {
        Ok(p) if contains_path(ws_root, &p) => p,
        Ok(_) => return json!({ "ok": false, "error": "ledgerPath escapes isolated workspace" }),
        Err(e) => return json!({ "ok": false, "error": e }),
    };

    let mut ledger: GenerationJobLedger = if ledger_full.is_file() {
        let raw = match tokio::fs::read_to_string(&ledger_full).await {
            Ok(s) => s,
            Err(e) => return json!({ "ok": false, "error": format!("Failed reading '{}': {e}", ledger_rel) }),
        };
        match serde_json::from_str(&raw) {
            Ok(l) => l,
            Err(e) => return json!({ "ok": false, "error": format!("[PERIKSA] Invalid generation-jobs.json: {e}") }),
        }
    } else {
        GenerationJobLedger::default()
    };

    let sub = args
        .get("subAction")
        .or_else(|| args.get("mode"))
        .and_then(Value::as_str)
        .unwrap_or("status");

    match sub {
        "status" => json!({ "ok": true, "ledger": ledger }),
        "record_intent" => {
            let asset_id = args.get("assetId").and_then(Value::as_str).unwrap_or("");
            let step = args.get("step").and_then(Value::as_str).unwrap_or("");
            let generator = args.get("generator").and_then(Value::as_str).unwrap_or("");
            let model = args.get("model").and_then(Value::as_str);
            let prompt = args.get("promptSummary").and_then(Value::as_str).unwrap_or("");
            let seed = args.get("seed").and_then(Value::as_u64);
            let license = args.get("license").and_then(Value::as_str).unwrap_or("");
            let retry = args.get("allowRetryFailed").and_then(Value::as_bool).unwrap_or(false);
            match ledger.record_intent(asset_id, step, generator, model, prompt, seed, license, retry) {
                Ok(res) => {
                    if let Err(e) = save_json(&ledger_full, &ledger).await {
                        return json!({ "ok": false, "error": e });
                    }
                    json!({ "ok": true, "intentResult": res })
                }
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "transition" => {
            let Some(job_id) = args.get("jobId").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) else {
                return json!({ "ok": false, "error": "[PERIKSA] job_ledger transition membutuhkan `jobId`." });
            };
            let next = match args.get("nextStatus").and_then(Value::as_str).unwrap_or("") {
                "queued" => JobStatus::Queued,
                "running" => JobStatus::Running,
                "completed" => JobStatus::Completed,
                "failed" => JobStatus::Failed,
                other => return json!({ "ok": false, "error": format!("[PERIKSA] Invalid nextStatus '{}'. Use queued|running|completed|failed.", other) }),
            };
            let out_path = match args.get("outputPath").and_then(Value::as_str) {
                Some(value) if !value.trim().is_empty() => {
                    match resolve_isolated_path(workspace_dir, value.trim()) {
                        Ok(path) if contains_path(ws_root, &path) => Some(value.trim().to_string()),
                        Ok(_) => return json!({ "ok": false, "error": "outputPath escapes isolated workspace" }),
                        Err(e) => return json!({ "ok": false, "error": e }),
                    }
                }
                Some(_) => return json!({ "ok": false, "error": "[PERIKSA] outputPath tidak boleh kosong." }),
                None => None,
            };
            let cost = match args.get("costUsd").and_then(Value::as_f64) {
                Some(value) if value.is_finite() && value >= 0.0 && value <= f32::MAX as f64 => Some(value as f32),
                Some(_) => return json!({ "ok": false, "error": "[PERIKSA] costUsd harus finite dan berada di rentang [0, f32::MAX]." }),
                None => None,
            };
            let err_msg = args.get("jobError").and_then(Value::as_str).map(str::to_string);
            match ledger.transition(job_id, next, out_path, cost, err_msg) {
                Ok(job) => {
                    if let Err(e) = save_json(&ledger_full, &ledger).await {
                        return json!({ "ok": false, "error": e });
                    }
                    json!({ "ok": true, "job": job })
                }
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        other => json!({ "ok": false, "error": format!("Unknown job_ledger subAction '{}'. Use status | record_intent | transition.", other) }),
    }
}

async fn save_json<T: serde::Serialize>(path: &Path, val: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("Failed creating parent dir: {e}"))?;
    }
    let body = serde_json::to_string_pretty(val).map_err(|e| e.to_string())?;
    tokio::fs::write(path, body)
        .await
        .map_err(|e| format!("Failed writing JSON '{}': {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tool::rig_studio::execute_rig_studio;
    use aetheria_rig::{cutout_slice::{slice_cutout_sheet, CutoutSliceOptions}, encode_rgba_png};

    #[tokio::test]
    async fn asset_validate_cutout_propose_adjust_and_job_ledger_work_isolated() {
        let tmp = std::env::temp_dir().join(format!("aetheria_pipeline_cmds_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("chars/girl")).unwrap();
        let ws = tmp.to_string_lossy().to_string();

        // 1. Cutout slice + cutout_propose + cutout_adjust (apply & revert)
        let mut sheet = vec![245u8; 160 * 160 * 4];
        for y in 20..60 {
            for x in 20..60 {
                let p = (y * 160 + x) * 4;
                sheet[p..p + 4].copy_from_slice(&[220, 80, 70, 255]);
            }
        }
        for y in 90..130 {
            for x in 90..130 {
                let p = (y * 160 + x) * 4;
                sheet[p..p + 4].copy_from_slice(&[60, 120, 210, 255]);
            }
        }
        let sheet_path = tmp.join("chars/girl/sheet.png");
        std::fs::write(&sheet_path, encode_rgba_png(160, 160, sheet.clone()).unwrap()).unwrap();
        slice_cutout_sheet(&sheet_path, &tmp.join("chars/girl"), &CutoutSliceOptions::default()).unwrap();

        // Assembled target places both colored blocks at known coords
        let mut asm = vec![0u8; 140 * 140 * 4];
        for y in 15..55 {
            for x in 18..58 {
                let p = (y * 140 + x) * 4;
                asm[p..p + 4].copy_from_slice(&[220, 80, 70, 255]);
            }
        }
        for y in 40..80 {
            for x in 32..72 {
                let p = (y * 140 + x) * 4;
                asm[p..p + 4].copy_from_slice(&[60, 120, 210, 255]);
            }
        }
        std::fs::write(tmp.join("chars/girl/assembled.png"), encode_rgba_png(140, 140, asm).unwrap()).unwrap();

        let prop_res = execute_rig_studio(
            &ws,
            &json!({
                "action": "cutout_propose",
                "assembledImagePath": "chars/girl/assembled.png",
                "partsManifestPath": "chars/girl/cutout-slices.json",
                "scales": [1.0]
            }),
        )
        .await;
        assert_eq!(prop_res["ok"], true, "cutout_propose failed: {:?}", prop_res);
        assert!(tmp.join("chars/girl/cutout-proposal.json").is_file());
        assert!(tmp.join("chars/girl/cutout_proposal_overlay.png").is_file());
        assert!(tmp.join("chars/girl/cutout-adjustments.json").is_file());

        let adj_res = execute_rig_studio(
            &ws,
            &json!({
                "action": "cutout_adjust",
                "ledgerPath": "chars/girl/cutout-adjustments.json",
                "subAction": "apply",
                "partId": "part_01",
                "dxPx": 4.0,
                "dyPx": -2.0,
                "zOrderDelta": 1,
                "evidence": "inspect seam"
            }),
        )
        .await;
        assert_eq!(adj_res["ok"], true);
        let rev_res = execute_rig_studio(
            &ws,
            &json!({
                "action": "cutout_adjust",
                "ledgerPath": "chars/girl/cutout-adjustments.json",
                "subAction": "revert_last"
            }),
        )
        .await;
        assert_eq!(rev_res["ok"], true);

        // 2. job_ledger
        let j1 = execute_rig_studio(
            &ws,
            &json!({
                "action": "job_ledger",
                "subAction": "record_intent",
                "assetId": "girl",
                "step": "split",
                "generator": "aetheria-sheet-split",
                "promptSummary": "5-view turnaround",
                "seed": 7,
                "license": "Project-Owned"
            }),
        )
        .await;
        assert_eq!(j1["ok"], true);
        let job_id = j1["intentResult"]["job"]["jobId"].as_str().unwrap().to_string();
        let j2 = execute_rig_studio(
            &ws,
            &json!({
                "action": "job_ledger",
                "subAction": "transition",
                "jobId": job_id,
                "nextStatus": "completed",
                "outputPath": "chars/girl/views.json",
                "costUsd": 0.0
            }),
        )
        .await;
        assert_eq!(j2["ok"], true);

        // 3. asset_validate + path escape check
        let hash = aetheria_rig::asset_manifest::compute_sha256_hex(
            &std::fs::read(tmp.join("chars/girl/sheet.png")).unwrap(),
        );
        std::fs::write(
            tmp.join("assets.json"),
            serde_json::to_string_pretty(&json!({
                "schema": "aetheria.assets.v1",
                "assets": [{
                    "id": "girl",
                    "representation": "cutout",
                    "status": "accepted",
                    "runtimePath": "chars/girl/assembled.png",
                    "sourcePath": "chars/girl/sheet.png",
                    "sourceHash": hash,
                    "provenance": { "generator": "aetheria", "license": "Project-Owned" }
                }]
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(
            tmp.join("review.json"),
            serde_json::to_string_pretty(&json!({
                "schema": "aetheria.review.v1",
                "reviews": [{
                    "assetId": "girl",
                    "verdict": "approved",
                    "reviewedSourceHash": hash,
                    "notes": "looks good"
                }]
            }))
            .unwrap(),
        )
        .unwrap();
        let val_ok = execute_rig_studio(&ws, &json!({ "action": "asset_validate" })).await;
        assert_eq!(val_ok["ok"], true, "asset_validate ok failed: {:?}", val_ok);

        let escape = execute_rig_studio(
            &ws,
            &json!({ "action": "asset_validate", "manifestPath": "../outside.json" }),
        )
        .await;
        assert_eq!(escape["ok"], false);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
