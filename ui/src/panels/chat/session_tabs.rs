use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionTabItem {
    pub id: String,
    pub title: String,
    pub active: bool,
}
