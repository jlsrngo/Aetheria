//! Idempotent Generation Job Ledger (`job_ledger.rs`, P2).
//!
//! Tracks asset/rig generation jobs with deterministic SHA-256 payload hashes,
//! unambiguous state transitions, deduplication, and explicit rejection of blind
//! retries while an intent/queued/running job is in an ambiguous in-flight state.

use crate::asset_manifest::compute_sha256_hex;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JobStatus {
    Intent,
    Queued,
    Running,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerationJobRecord {
    pub job_id: String,
    pub payload_hash: String,
    pub asset_id: String,
    pub step: String,
    pub generator: String,
    #[serde(default)]
    pub model: Option<String>,
    pub prompt_summary: String,
    #[serde(default)]
    pub seed: Option<u64>,
    pub license: String,
    #[serde(default)]
    pub cost_usd: f32,
    pub status: JobStatus,
    #[serde(default)]
    pub output_path: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    pub attempts: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JobIntentOutcome {
    CreatedNew,
    DeduplicatedCompleted,
    RetriedFailed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobIntentResult {
    pub outcome: JobIntentOutcome,
    pub job: GenerationJobRecord,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerationJobLedger {
    pub schema: String,
    pub jobs: Vec<GenerationJobRecord>,
}

impl Default for GenerationJobLedger {
    fn default() -> Self {
        Self {
            schema: "aetheria.job_ledger.v1".to_string(),
            jobs: Vec::new(),
        }
    }
}

impl GenerationJobLedger {
    pub fn compute_payload_hash(
        asset_id: &str,
        step: &str,
        generator: &str,
        model: Option<&str>,
        prompt_summary: &str,
        seed: Option<u64>,
    ) -> String {
        let seed_str = seed.map(|s| s.to_string()).unwrap_or_else(|| "none".to_string());
        let payload = format!(
            "asset={}|step={}|gen={}|model={}|seed={}|prompt={}",
            asset_id.trim(),
            step.trim(),
            generator.trim(),
            model.unwrap_or("").trim(),
            seed_str,
            prompt_summary.trim(),
        );
        compute_sha256_hex(payload.as_bytes())
    }

    pub fn record_intent(
        &mut self,
        asset_id: &str,
        step: &str,
        generator: &str,
        model: Option<&str>,
        prompt_summary: &str,
        seed: Option<u64>,
        license: &str,
        allow_retry_failed: bool,
    ) -> Result<JobIntentResult, String> {
        if asset_id.trim().is_empty() || step.trim().is_empty() || generator.trim().is_empty() {
            return Err("[PERIKSA] record_intent membutuhkan assetId, step, dan generator yang tidak kosong.".into());
        }
        if license.trim().is_empty() {
            return Err("[PERIKSA] record_intent wajib menyertakan license provenance.".into());
        }

        let payload_hash = Self::compute_payload_hash(
            asset_id,
            step,
            generator,
            model,
            prompt_summary,
            seed,
        );

        if let Some(pos) = self.jobs.iter().position(|j| j.payload_hash == payload_hash) {
            let status = self.jobs[pos].status;
            return match status {
                JobStatus::Completed => Ok(JobIntentResult {
                    outcome: JobIntentOutcome::DeduplicatedCompleted,
                    job: self.jobs[pos].clone(),
                }),
                JobStatus::Intent | JobStatus::Queued | JobStatus::Running => Err(format!(
                    "[PERIKSA] Job '{}' ({}) masih berstatus ambigu/in-flight ({:?}); jangan retry otomatis sebelum status diselesaikan.",
                    self.jobs[pos].job_id,
                    &payload_hash[..12],
                    status
                )),
                JobStatus::Failed => {
                    if !allow_retry_failed {
                        return Err(format!(
                            "[PERIKSA] Job '{}' sebelumnya gagal ({}); kirim allowRetryFailed=true untuk mengulang secara eksplisit.",
                            self.jobs[pos].job_id,
                            self.jobs[pos].error.as_deref().unwrap_or("unknown error")
                        ));
                    }
                    self.jobs[pos].status = JobStatus::Intent;
                    self.jobs[pos].error = None;
                    self.jobs[pos].attempts += 1;
                    Ok(JobIntentResult {
                        outcome: JobIntentOutcome::RetriedFailed,
                        job: self.jobs[pos].clone(),
                    })
                }
            };
        }

        let job_id = format!("job_{:04}_{}", self.jobs.len() + 1, &payload_hash[..10]);
        let rec = GenerationJobRecord {
            job_id,
            payload_hash,
            asset_id: asset_id.trim().to_string(),
            step: step.trim().to_string(),
            generator: generator.trim().to_string(),
            model: model.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
            prompt_summary: prompt_summary.trim().to_string(),
            seed,
            license: license.trim().to_string(),
            cost_usd: 0.0,
            status: JobStatus::Intent,
            output_path: None,
            error: None,
            attempts: 1,
        };
        self.jobs.push(rec.clone());
        Ok(JobIntentResult {
            outcome: JobIntentOutcome::CreatedNew,
            job: rec,
        })
    }

    pub fn transition(
        &mut self,
        job_id: &str,
        next: JobStatus,
        output_path: Option<String>,
        cost_usd: Option<f32>,
        error: Option<String>,
    ) -> Result<GenerationJobRecord, String> {
        let Some(job) = self.jobs.iter_mut().find(|j| j.job_id == job_id) else {
            return Err(format!("[PERIKSA] Job '{}' tidak ditemukan di ledger.", job_id));
        };
        let valid = matches!(
            (job.status, next),
            (JobStatus::Intent, JobStatus::Queued | JobStatus::Running | JobStatus::Completed | JobStatus::Failed)
                | (JobStatus::Queued, JobStatus::Running | JobStatus::Completed | JobStatus::Failed)
                | (JobStatus::Running, JobStatus::Completed | JobStatus::Failed)
        );
        if !valid {
            return Err(format!(
                "[PERIKSA] Transisi status tidak valid untuk '{}': {:?} -> {:?}",
                job_id, job.status, next
            ));
        }
        if let Some(path) = output_path.as_deref() {
            if path.trim().is_empty() {
                return Err("[PERIKSA] outputPath tidak boleh kosong.".into());
            }
        }
        if cost_usd.is_some_and(|cost| !cost.is_finite() || cost < 0.0) {
            return Err("[PERIKSA] costUsd harus finite dan tidak negatif.".into());
        }
        job.status = next;
        if let Some(p) = output_path {
            job.output_path = Some(p);
        }
        if let Some(c) = cost_usd {
            job.cost_usd = c;
        }
        if let Some(e) = error {
            job.error = Some(e);
        }
        Ok(job.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transition_rejects_invalid_cost_and_output_without_mutating_job() {
        let mut ledger = GenerationJobLedger::default();
        let created = ledger.record_intent("hero", "sheet", "local", None, "prompt", None, "Project-Owned", false).unwrap();
        assert!(ledger.transition(&created.job.job_id, JobStatus::Completed, Some(" ".into()), Some(1.0), None).is_err());
        assert!(ledger.transition(&created.job.job_id, JobStatus::Completed, None, Some(f32::INFINITY), None).is_err());
        assert_eq!(ledger.jobs[0].status, JobStatus::Intent);
        assert_eq!(ledger.jobs[0].cost_usd, 0.0);
    }

    #[test]
    fn deduplicates_completed_and_blocks_ambiguous_retry() {
        let mut ledger = GenerationJobLedger::default();
        let first = ledger
            .record_intent("hero", "sheet_gen", "local-sd", Some("v1"), "anime turnaround", Some(42), "Apache-2.0", false)
            .expect("first intent");
        assert_eq!(first.outcome, JobIntentOutcome::CreatedNew);

        // Same payload while still in Intent (ambiguous in-flight) must be rejected!
        let inflight_retry = ledger.record_intent(
            "hero",
            "sheet_gen",
            "local-sd",
            Some("v1"),
            "anime turnaround",
            Some(42),
            "Apache-2.0",
            true,
        );
        assert!(inflight_retry.is_err());

        ledger
            .transition(&first.job.job_id, JobStatus::Running, None, None, None)
            .unwrap();
        ledger
            .transition(
                &first.job.job_id,
                JobStatus::Completed,
                Some("assets/hero/sheet.png".into()),
                Some(0.02),
                None,
            )
            .unwrap();

        // After completion, identical payload deduplicates without re-queueing.
        let dup = ledger
            .record_intent("hero", "sheet_gen", "local-sd", Some("v1"), "anime turnaround", Some(42), "Apache-2.0", false)
            .expect("dedup");
        assert_eq!(dup.outcome, JobIntentOutcome::DeduplicatedCompleted);
        assert_eq!(ledger.jobs.len(), 1);
    }

    #[test]
    fn explicit_retry_allowed_only_after_failure() {
        let mut ledger = GenerationJobLedger::default();
        let first = ledger
            .record_intent("hero", "hull", "visual-hull", None, "carve", None, "Project-Owned", false)
            .unwrap();
        ledger
            .transition(&first.job.job_id, JobStatus::Failed, None, None, Some("timeout".into()))
            .unwrap();

        assert!(ledger
            .record_intent("hero", "hull", "visual-hull", None, "carve", None, "Project-Owned", false)
            .is_err());
        let retried = ledger
            .record_intent("hero", "hull", "visual-hull", None, "carve", None, "Project-Owned", true)
            .unwrap();
        assert_eq!(retried.outcome, JobIntentOutcome::RetriedFailed);
        assert_eq!(retried.job.attempts, 2);
        assert_eq!(retried.job.status, JobStatus::Intent);
    }
}
