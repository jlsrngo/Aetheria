//! AI Turn Transactions, Selective Checkpoints, Concurrency Checks, Cancel Recovery
//! & Turn-Level Group Undo/Redo (`Pilar 14` — Fase 5).

use crate::paths::{contains_path, gen_id, now_ms};
use crate::session::agent_turn::project_context::compute_workspace_revision;
use crate::tool::path_guard::resolve_isolated_path;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TxState {
    Open,
    Committing,
    Committed,
    RollingBack,
    RolledBack,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TxPolicy {
    pub rollback_on_failure: bool,
    pub keep_safe_checkpoints_on_cancel: bool,
    pub max_history_entries: usize,
}

impl Default for TxPolicy {
    fn default() -> Self {
        Self {
            rollback_on_failure: true,
            keep_safe_checkpoints_on_cancel: true,
            max_history_entries: 40,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FileCheckpoint {
    pub path: String,
    pub existed_before: bool,
    pub sha256_before: Option<String>,
    pub backup_rel_path: Option<String>,
    pub redo_rel_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EntityCheckpoint {
    pub kind: String,
    pub id: String,
    pub state_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Checkpoint {
    pub id: String,
    pub label: String,
    pub revision: u64,
    pub created_at_ms: u64,
    pub files: Vec<FileCheckpoint>,
    pub project_entities: Vec<EntityCheckpoint>,
    pub safe_to_keep: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TxOperation {
    pub op_id: String,
    pub tool: String,
    pub paths: Vec<String>,
    pub revision_before: u64,
    pub revision_after: u64,
    pub succeeded: bool,
    pub reversible: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TxConflict {
    RevisionChanged { expected: u64, actual: u64 },
    EntityChanged { id: String },
    FileChanged { path: String },
    StaleToolContext { tool: String },
    ConcurrentTurnActive { workspace: String },
}

impl std::fmt::Display for TxConflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RevisionChanged { expected, actual } => write!(
                f,
                "TxConflict: project revision changed externally (expected {}, actual {})",
                expected, actual
            ),
            Self::EntityChanged { id } => write!(f, "TxConflict: entity '{}' changed", id),
            Self::FileChanged { path } => {
                write!(f, "TxConflict: file '{}' modified outside tx", path)
            }
            Self::StaleToolContext { tool } => {
                write!(f, "TxConflict: stale context before running '{}'", tool)
            }
            Self::ConcurrentTurnActive { workspace } => {
                write!(
                    f,
                    "TxConflict: another AI transaction is active in '{}'",
                    workspace
                )
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TxError {
    pub code: String,
    pub message: String,
}

impl std::fmt::Display for TxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CommitReport {
    pub committed: bool,
    pub revision_before: u64,
    pub revision_after: u64,
    pub ops_committed: usize,
    pub ops_rolled_back: usize,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CancelReport {
    pub cancelled_at: TxState,
    pub kept_checkpoints: Vec<String>,
    pub rolled_back: Vec<String>,
    pub final_revision: u64,
    pub project_state: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UndoHistoryEntry {
    pub tx_id: String,
    pub turn_id: String,
    pub label: String,
    pub timestamp_ms: u64,
    pub base_revision: u64,
    pub final_revision: u64,
    pub files: Vec<FileCheckpoint>,
    pub undone: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiTurnTransaction {
    pub id: String,
    pub turn_id: String,
    pub intent_label: String,
    pub workspace_dir: String,
    pub started_at_ms: u64,
    pub base_revision: u64,
    pub last_internal_revision: u64,
    pub state: TxState,
    pub checkpoints: Vec<Checkpoint>,
    pub operations: Vec<TxOperation>,
    pub policy: TxPolicy,
}

static ACTIVE_TX_LOCKS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn active_locks() -> &'static Mutex<HashSet<String>> {
    ACTIVE_TX_LOCKS.get_or_init(|| Mutex::new(HashSet::new()))
}

fn norm_ws_key(workspace_dir: &str) -> String {
    workspace_dir.trim().replace('\\', "/").to_ascii_lowercase()
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    let d = h.finalize();
    d.iter().map(|b| format!("{:02x}", b)).collect()
}

fn tx_store_dir(ws_root: &Path, tx_id: &str) -> PathBuf {
    ws_root.join(".aetheria").join("tx").join(tx_id)
}

fn history_file_path(ws_root: &Path) -> PathBuf {
    ws_root.join(".aetheria").join("tx-history.json")
}

fn load_history_vec(ws_root: &Path) -> Vec<UndoHistoryEntry> {
    let p = history_file_path(ws_root);
    if !p.is_file() {
        return Vec::new();
    }
    std::fs::read_to_string(&p)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_history_vec(ws_root: &Path, entries: &[UndoHistoryEntry]) {
    let p = history_file_path(ws_root);
    if !contains_path(ws_root, &p) {
        return;
    }
    if let Some(parent) = p.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json_str) = serde_json::to_string_pretty(entries) {
        let _ = std::fs::write(&p, json_str);
    }
}

impl AiTurnTransaction {
    /// Starts a logical AI turn transaction after verifying no concurrent mutating turn holds the lock.
    pub fn begin(
        workspace_dir: &str,
        turn_id: &str,
        intent_label: &str,
    ) -> Result<Self, TxConflict> {
        let key = norm_ws_key(workspace_dir);
        if !key.is_empty() {
            let mut locks = active_locks().lock().unwrap_or_else(|e| e.into_inner());
            if locks.contains(&key) {
                return Err(TxConflict::ConcurrentTurnActive {
                    workspace: workspace_dir.to_string(),
                });
            }
            locks.insert(key);
        }
        let rev = compute_workspace_revision(workspace_dir);
        Ok(Self {
            id: gen_id("tx"),
            turn_id: turn_id.to_string(),
            intent_label: if intent_label.trim().is_empty() {
                "AI: Edit Workspace".to_string()
            } else {
                format!("AI: {}", intent_label.trim())
            },
            workspace_dir: workspace_dir.to_string(),
            started_at_ms: now_ms(),
            base_revision: rev,
            last_internal_revision: rev,
            state: TxState::Open,
            checkpoints: Vec::new(),
            operations: Vec::new(),
            policy: TxPolicy::default(),
        })
    }

    pub fn release_lock(&self) {
        let key = norm_ws_key(&self.workspace_dir);
        if !key.is_empty() {
            let mut locks = active_locks().lock().unwrap_or_else(|e| e.into_inner());
            locks.remove(&key);
        }
    }

    /// Checks whether the workspace revision stayed compatible with this transaction's progression.
    pub fn check_revision(&self, current_revision: u64) -> Result<(), TxConflict> {
        if current_revision == self.base_revision || current_revision == self.last_internal_revision
        {
            Ok(())
        } else {
            Err(TxConflict::RevisionChanged {
                expected: self.last_internal_revision,
                actual: current_revision,
            })
        }
    }

    /// Creates a selective checkpoint backing up only `rel_paths` before mutating operations.
    pub fn checkpoint(
        &mut self,
        label: &str,
        rel_paths: &[&str],
        entities: Vec<EntityCheckpoint>,
        safe_to_keep: bool,
    ) -> Result<Checkpoint, TxError> {
        if self.state != TxState::Open {
            return Err(TxError {
                code: "InvalidTxState".to_string(),
                message: format!("Cannot create checkpoint when tx is {:?}", self.state),
            });
        }
        let ws_root = Path::new(&self.workspace_dir);
        let cp_id = gen_id("cp");
        let cp_dir = tx_store_dir(ws_root, &self.id).join(&cp_id);
        let mut files = Vec::new();

        for raw_rel in rel_paths {
            let rel = raw_rel.trim().trim_start_matches("./").replace('\\', "/");
            if rel.is_empty() {
                continue;
            }
            let target = resolve_isolated_path(&self.workspace_dir, &rel).map_err(|e| TxError {
                code: "PathIsolationError".to_string(),
                message: e,
            })?;
            if target.exists() && target.is_file() {
                let bytes = std::fs::read(&target).map_err(|e| TxError {
                    code: "IoReadError".to_string(),
                    message: format!("Failed reading '{}': {}", rel, e),
                })?;
                let hash = sha256_hex(&bytes);
                let backup_rel = format!(".aetheria/tx/{}/{}/{}", self.id, cp_id, rel);
                let backup_abs = ws_root.join(&backup_rel);
                if !contains_path(ws_root, &backup_abs) {
                    return Err(TxError {
                        code: "PathIsolationError".to_string(),
                        message: "Backup path escaped workspace root".to_string(),
                    });
                }
                if let Some(parent) = backup_abs.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                std::fs::write(&backup_abs, &bytes).map_err(|e| TxError {
                    code: "IoWriteError".to_string(),
                    message: format!("Failed writing backup '{}': {}", backup_rel, e),
                })?;
                files.push(FileCheckpoint {
                    path: rel,
                    existed_before: true,
                    sha256_before: Some(hash),
                    backup_rel_path: Some(backup_rel),
                    redo_rel_path: None,
                });
            } else {
                let _ = &cp_dir;
                files.push(FileCheckpoint {
                    path: rel,
                    existed_before: false,
                    sha256_before: None,
                    backup_rel_path: None,
                    redo_rel_path: None,
                });
            }
        }

        let rev = compute_workspace_revision(&self.workspace_dir);
        let cp = Checkpoint {
            id: cp_id,
            label: label.to_string(),
            revision: rev,
            created_at_ms: now_ms(),
            files,
            project_entities: entities,
            safe_to_keep,
        };
        self.checkpoints.push(cp.clone());
        Ok(cp)
    }

    /// Records a tool operation inside the open transaction and updates internal revision.
    pub fn record_operation(
        &mut self,
        tool: &str,
        paths: Vec<String>,
        succeeded: bool,
        reversible: bool,
    ) {
        let rev_before = self.last_internal_revision;
        let rev_after = compute_workspace_revision(&self.workspace_dir);
        self.last_internal_revision = rev_after;
        self.operations.push(TxOperation {
            op_id: gen_id("op"),
            tool: tool.to_string(),
            paths,
            revision_before: rev_before,
            revision_after: rev_after,
            succeeded,
            reversible,
        });
    }

    /// Commits the transaction if operations succeeded and records a grouped turn undo entry.
    pub fn commit(&mut self) -> CommitReport {
        if self.state != TxState::Open {
            self.release_lock();
            return CommitReport {
                committed: false,
                revision_before: self.base_revision,
                revision_after: compute_workspace_revision(&self.workspace_dir),
                ops_committed: 0,
                ops_rolled_back: 0,
                warnings: vec![format!("Cannot commit from state {:?}", self.state)],
            };
        }
        let failed_ops = self.operations.iter().filter(|o| !o.succeeded).count();
        if failed_ops > 0 && self.policy.rollback_on_failure {
            let mut report = self.rollback(None);
            report.warnings.push(format!(
                "Auto-rolled back {} failed operation(s)",
                failed_ops
            ));
            return report;
        }

        self.state = TxState::Committing;
        let final_rev = compute_workspace_revision(&self.workspace_dir);
        let ws_root = Path::new(&self.workspace_dir);

        // Merge earliest pre-image per file and persist current post-image for redo!
        let mut by_path = HashMap::<String, FileCheckpoint>::new();
        for cp in &self.checkpoints {
            for f in &cp.files {
                by_path.entry(f.path.clone()).or_insert_with(|| f.clone());
            }
        }
        let mut merged_files = Vec::new();
        for (path, mut fcp) in by_path {
            if let Ok(target) = resolve_isolated_path(&self.workspace_dir, &path) {
                if target.is_file() {
                    if let Ok(after_bytes) = std::fs::read(&target) {
                        let redo_rel = format!(".aetheria/tx/{}/redo/{}", self.id, path);
                        let redo_abs = ws_root.join(&redo_rel);
                        if contains_path(ws_root, &redo_abs) {
                            if let Some(p) = redo_abs.parent() {
                                let _ = std::fs::create_dir_all(p);
                            }
                            if std::fs::write(&redo_abs, &after_bytes).is_ok() {
                                fcp.redo_rel_path = Some(redo_rel);
                            }
                        }
                    }
                }
            }
            merged_files.push(fcp);
        }

        if !merged_files.is_empty() && ws_root.is_dir() {
            let mut hist = load_history_vec(ws_root);
            // Any new committed edit invalidates previously undone redo branch (Chickxel UndoStack rule)
            hist.retain(|e| !e.undone);
            hist.push(UndoHistoryEntry {
                tx_id: self.id.clone(),
                turn_id: self.turn_id.clone(),
                label: self.intent_label.clone(),
                timestamp_ms: now_ms(),
                base_revision: self.base_revision,
                final_revision: final_rev,
                files: merged_files,
                undone: false,
            });
            if hist.len() > self.policy.max_history_entries {
                let overflow = hist.len() - self.policy.max_history_entries;
                hist.drain(0..overflow);
            }
            save_history_vec(ws_root, &hist);
        }

        self.state = TxState::Committed;
        self.last_internal_revision = final_rev;
        self.release_lock();
        CommitReport {
            committed: true,
            revision_before: self.base_revision,
            revision_after: final_rev,
            ops_committed: self.operations.len(),
            ops_rolled_back: 0,
            warnings: Vec::new(),
        }
    }

    /// Rolls back file changes back to `to_checkpoint_id` (or full transaction start if `None`).
    pub fn rollback(&mut self, to_checkpoint_id: Option<&str>) -> CommitReport {
        self.state = TxState::RollingBack;
        let ws_root = Path::new(&self.workspace_dir);
        let mut warnings = Vec::new();
        let mut rolled_back_ops = 0usize;

        let stop_idx = match to_checkpoint_id {
            Some(target_id) => match self.checkpoints.iter().position(|c| c.id == target_id) {
                Some(idx) => idx,
                None => {
                    self.state = TxState::Failed;
                    self.release_lock();
                    return CommitReport {
                        committed: false,
                        revision_before: self.base_revision,
                        revision_after: compute_workspace_revision(&self.workspace_dir),
                        ops_committed: 0,
                        ops_rolled_back: 0,
                        warnings: vec![format!("Corrupt/unknown checkpoint id '{}'", target_id)],
                    };
                }
            },
            None => 0,
        };

        for cp in self.checkpoints[stop_idx..].iter().rev() {
            for fcp in cp.files.iter().rev() {
                let Ok(target) = resolve_isolated_path(&self.workspace_dir, &fcp.path) else {
                    warnings.push(format!("Skipped unsafe path '{}'", fcp.path));
                    continue;
                };
                if !fcp.existed_before {
                    if target.exists() {
                        if let Err(e) = std::fs::remove_file(&target) {
                            warnings
                                .push(format!("Failed removing new file '{}': {}", fcp.path, e));
                        } else {
                            rolled_back_ops += 1;
                        }
                    }
                } else if let Some(ref b_rel) = fcp.backup_rel_path {
                    let b_abs = ws_root.join(b_rel);
                    if !b_abs.is_file() {
                        warnings.push(format!("Corrupt/missing checkpoint backup '{}'", b_rel));
                        self.state = TxState::Failed;
                        continue;
                    }
                    match std::fs::read(&b_abs) {
                        Ok(bytes) => {
                            if let Some(p) = target.parent() {
                                let _ = std::fs::create_dir_all(p);
                            }
                            if let Err(e) = std::fs::write(&target, &bytes) {
                                warnings.push(format!("Failed restoring '{}': {}", fcp.path, e));
                            } else {
                                rolled_back_ops += 1;
                            }
                        }
                        Err(e) => {
                            warnings.push(format!("Failed reading backup '{}': {}", b_rel, e))
                        }
                    }
                }
            }
        }

        if self.state != TxState::Failed {
            self.state = TxState::RolledBack;
        }
        let rev_after = compute_workspace_revision(&self.workspace_dir);
        self.last_internal_revision = rev_after;
        self.release_lock();
        CommitReport {
            committed: false,
            revision_before: self.base_revision,
            revision_after: rev_after,
            ops_committed: stop_idx,
            ops_rolled_back: rolled_back_ops,
            warnings,
        }
    }

    /// Cancels an active turn safely: keeps safe checkpoints and rolls back partial unsafe work.
    pub fn cancel(&mut self) -> CancelReport {
        let mut kept = Vec::new();
        let mut rollback_from = None;
        for cp in &self.checkpoints {
            if self.policy.keep_safe_checkpoints_on_cancel && cp.safe_to_keep {
                kept.push(cp.id.clone());
            } else if rollback_from.is_none() {
                rollback_from = Some(cp.id.clone());
            }
        }
        let rolled = if self.checkpoints.len() > kept.len() {
            let report = self.rollback(rollback_from.as_deref());
            self.checkpoints
                .iter()
                .filter(|c| !kept.contains(&c.id))
                .map(|c| c.id.clone())
                .collect::<Vec<_>>()
                .into_iter()
                .take(report.ops_rolled_back.max(1))
                .collect()
        } else {
            self.state = TxState::RolledBack;
            self.release_lock();
            Vec::new()
        };
        let final_rev = compute_workspace_revision(&self.workspace_dir);
        CancelReport {
            cancelled_at: self.state,
            kept_checkpoints: kept,
            rolled_back: rolled,
            final_revision: final_rev,
            project_state: format!(
                "Turn '{}' cancelled; kept {} safe checkpoint(s), final revision {}",
                self.turn_id,
                self.checkpoints.iter().filter(|c| c.safe_to_keep).count(),
                final_rev
            ),
        }
    }
}

/// Undoes the latest committed AI turn group (one turn = one undo step).
pub fn undo_last_turn(workspace_dir: &str) -> Result<UndoHistoryEntry, TxError> {
    let ws_root = Path::new(workspace_dir);
    let mut hist = load_history_vec(ws_root);
    let idx = hist
        .iter()
        .rposition(|e| !e.undone)
        .ok_or_else(|| TxError {
            code: "NothingToUndo".to_string(),
            message: "No committed AI turn found to undo".to_string(),
        })?;
    let entry = hist[idx].clone();
    for fcp in entry.files.iter().rev() {
        let target = resolve_isolated_path(workspace_dir, &fcp.path).map_err(|e| TxError {
            code: "PathIsolationError".to_string(),
            message: e,
        })?;
        if !fcp.existed_before {
            if target.exists() {
                let _ = std::fs::remove_file(&target);
            }
        } else if let Some(ref b_rel) = fcp.backup_rel_path {
            let b_abs = ws_root.join(b_rel);
            let bytes = std::fs::read(&b_abs).map_err(|e| TxError {
                code: "CorruptCheckpoint".to_string(),
                message: format!("Cannot read undo backup '{}': {}", b_rel, e),
            })?;
            if let Some(p) = target.parent() {
                let _ = std::fs::create_dir_all(p);
            }
            std::fs::write(&target, bytes).map_err(|e| TxError {
                code: "IoWriteError".to_string(),
                message: e.to_string(),
            })?;
        }
    }
    hist[idx].undone = true;
    save_history_vec(ws_root, &hist);
    Ok(hist[idx].clone())
}

/// Redoes the earliest undone AI turn group.
pub fn redo_last_turn(workspace_dir: &str) -> Result<UndoHistoryEntry, TxError> {
    let ws_root = Path::new(workspace_dir);
    let mut hist = load_history_vec(ws_root);
    let idx = hist.iter().position(|e| e.undone).ok_or_else(|| TxError {
        code: "NothingToRedo".to_string(),
        message: "No undone AI turn available to redo".to_string(),
    })?;
    let entry = hist[idx].clone();
    for fcp in &entry.files {
        let target = resolve_isolated_path(workspace_dir, &fcp.path).map_err(|e| TxError {
            code: "PathIsolationError".to_string(),
            message: e,
        })?;
        if let Some(ref r_rel) = fcp.redo_rel_path {
            let r_abs = ws_root.join(r_rel);
            let bytes = std::fs::read(&r_abs).map_err(|e| TxError {
                code: "CorruptRedo".to_string(),
                message: format!("Cannot read redo image '{}': {}", r_rel, e),
            })?;
            if let Some(p) = target.parent() {
                let _ = std::fs::create_dir_all(p);
            }
            std::fs::write(&target, bytes).map_err(|e| TxError {
                code: "IoWriteError".to_string(),
                message: e.to_string(),
            })?;
        }
    }
    hist[idx].undone = false;
    save_history_vec(ws_root, &hist);
    Ok(hist[idx].clone())
}

pub fn list_tx_history(workspace_dir: &str) -> Vec<UndoHistoryEntry> {
    let ws_root = Path::new(workspace_dir);
    if !ws_root.is_dir() {
        return Vec::new();
    }
    load_history_vec(ws_root)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_ws(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tx_test_{}_{}", name, gen_id("tx")));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn commit_undo_and_redo_restore_exact_turn_state() {
        let ws = temp_ws("undo_redo");
        let ws_str = ws.to_string_lossy().to_string();
        std::fs::write(ws.join("scene.js"), "v1").unwrap();

        let mut tx = AiTurnTransaction::begin(&ws_str, "turn1", "Update scene").unwrap();
        tx.checkpoint("pre-edit", &["scene.js", "new_extra.js"], vec![], true)
            .unwrap();
        std::fs::write(ws.join("scene.js"), "v2").unwrap();
        std::fs::write(ws.join("new_extra.js"), "extra").unwrap();
        tx.record_operation(
            "write",
            vec!["scene.js".into(), "new_extra.js".into()],
            true,
            true,
        );

        let report = tx.commit();
        assert!(report.committed);
        assert_eq!(std::fs::read_to_string(ws.join("scene.js")).unwrap(), "v2");
        assert!(ws.join("new_extra.js").exists());

        // One turn = one group undo step!
        let undone = undo_last_turn(&ws_str).unwrap();
        assert!(undone.undone);
        assert_eq!(std::fs::read_to_string(ws.join("scene.js")).unwrap(), "v1");
        assert!(!ws.join("new_extra.js").exists());

        let redone = redo_last_turn(&ws_str).unwrap();
        assert!(!redone.undone);
        assert_eq!(std::fs::read_to_string(ws.join("scene.js")).unwrap(), "v2");
        assert!(ws.join("new_extra.js").exists());

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn rollback_and_conflict_detect_external_user_changes() {
        let ws = temp_ws("conflict");
        let ws_str = ws.to_string_lossy().to_string();
        std::fs::write(ws.join("film.json"), r#"{"title":"A"}"#).unwrap();

        let mut tx = AiTurnTransaction::begin(&ws_str, "t2", "Edit").unwrap();
        // Concurrent second turn in same workspace rejected cleanly
        assert!(matches!(
            AiTurnTransaction::begin(&ws_str, "t3", "Overlap"),
            Err(TxConflict::ConcurrentTurnActive { .. })
        ));

        tx.checkpoint("before", &["film.json"], vec![], false)
            .unwrap();
        // Simulate external modification outside tx
        std::fs::write(ws.join("film.json"), r#"{"title":"UserEdit"}"#).unwrap();
        let live_rev = compute_workspace_revision(&ws_str);
        assert!(matches!(
            tx.check_revision(live_rev),
            Err(TxConflict::RevisionChanged { .. })
        ));

        // Corrupt checkpoint lookup returns Failed cleanly
        let bad = tx.rollback(Some("cp_missing"));
        assert!(!bad.committed);
        assert!(!bad.warnings.is_empty());

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn cancel_preserves_safe_checkpoint_and_rolls_back_unsafe() {
        let ws = temp_ws("cancel");
        let ws_str = ws.to_string_lossy().to_string();
        std::fs::write(ws.join("a.js"), "safe_init").unwrap();

        let mut tx = AiTurnTransaction::begin(&ws_str, "t4", "Multi").unwrap();
        tx.checkpoint("cp1", &["a.js"], vec![], true).unwrap();
        std::fs::write(ws.join("a.js"), "step1_done").unwrap();
        tx.record_operation("edit", vec!["a.js".into()], true, true);

        tx.checkpoint("cp2_unsafe", &["a.js"], vec![], false)
            .unwrap();
        std::fs::write(ws.join("a.js"), "step2_broken").unwrap();

        let rep = tx.cancel();
        assert_eq!(rep.kept_checkpoints.len(), 1);
        assert_eq!(
            std::fs::read_to_string(ws.join("a.js")).unwrap(),
            "step1_done"
        );
        let _ = std::fs::remove_dir_all(&ws);
    }
}
