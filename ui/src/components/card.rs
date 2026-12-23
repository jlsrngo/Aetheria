use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CardSpec {
    pub title: String,
    pub subtitle: Option<String>,
}
