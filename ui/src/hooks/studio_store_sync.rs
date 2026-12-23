use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StudioStoreSyncState {
    pub synced: bool,
    pub last_revision: u64,
    pub pending_changes: usize,
}

impl StudioStoreSyncState {
    pub fn mark_dirty(&mut self) {
        self.synced = false;
        self.pending_changes += 1;
    }

    pub fn mark_synced(&mut self, revision: u64) {
        self.synced = true;
        self.last_revision = revision;
        self.pending_changes = 0;
    }
}
