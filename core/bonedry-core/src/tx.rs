use crate::clip::Clip;
use crate::mesh::TriMesh;
use crate::rig::RigGraph;
use std::collections::BTreeMap;
use std::sync::Arc;

/// O(1) Copy-on-Write scene state backed by Arc snapshots.
#[derive(Debug, Clone)]
pub struct SceneState {
    pub units_scale: f64,
    pub parts: Arc<BTreeMap<String, Arc<TriMesh>>>,
    pub rig: Option<Arc<RigGraph>>,
    pub clips: Arc<BTreeMap<String, Arc<Clip>>>,
    pub active_clip: Option<String>,
}

impl Default for SceneState {
    fn default() -> Self {
        Self {
            units_scale: 1.0,
            parts: Arc::new(BTreeMap::new()),
            rig: None,
            clips: Arc::new(BTreeMap::new()),
            active_clip: None,
        }
    }
}

/// Transactional state manager mirroring Forma's `tx(checkpoint/rollback/undo/reset)`.
#[derive(Debug, Default)]
pub struct TxStore {
    pub current: SceneState,
    undo_stack: Vec<SceneState>,
    checkpoints: BTreeMap<String, SceneState>,
}

impl TxStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_undo(&mut self) {
        self.undo_stack.push(self.current.clone());
    }

    pub fn checkpoint(&mut self, tag: impl Into<String>) {
        self.checkpoints.insert(tag.into(), self.current.clone());
    }

    pub fn rollback(&mut self, tag: &str) -> Result<(), String> {
        let snap = self
            .checkpoints
            .get(tag)
            .cloned()
            .ok_or_else(|| format!("unknown checkpoint '{tag}'"))?;
        self.undo_stack.push(self.current.clone());
        self.current = snap;
        Ok(())
    }

    pub fn undo(&mut self) -> Result<(), String> {
        let prev = self
            .undo_stack
            .pop()
            .ok_or_else(|| "undo stack is empty".to_string())?;
        self.current = prev;
        Ok(())
    }

    pub fn reset(&mut self) {
        self.undo_stack.push(self.current.clone());
        self.current = SceneState::default();
    }

    pub fn checkpoint_names(&self) -> Vec<String> {
        self.checkpoints.keys().cloned().collect()
    }
}
