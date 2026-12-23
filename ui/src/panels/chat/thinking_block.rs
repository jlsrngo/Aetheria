use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ThinkingBlockState {
    pub expanded: bool,
    pub content: String,
}
