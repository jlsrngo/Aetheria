use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StudioStoreStorage {
    pub key: String,
    pub payload_json: String,
}

impl StudioStoreStorage {
    pub fn save(&mut self, json: impl Into<String>) {
        self.payload_json = json.into();
    }

    pub fn load(&self) -> Option<&str> {
        if self.payload_json.is_empty() {
            None
        } else {
            Some(&self.payload_json)
        }
    }
}
