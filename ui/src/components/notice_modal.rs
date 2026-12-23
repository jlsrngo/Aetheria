use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoticeModalSpec {
    pub title: String,
    pub message: String,
    pub confirm_label: String,
    pub open: bool,
}
