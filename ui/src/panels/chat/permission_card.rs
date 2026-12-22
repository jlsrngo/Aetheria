use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PermissionCardState {
    pub request_id: String,
    pub title: String,
    pub description: String,
}
