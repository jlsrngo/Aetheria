use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuestionPromptCardState {
    pub id: String,
    pub question: String,
    pub options: Vec<String>,
    pub selected: Vec<usize>,
    pub multi_select: bool,
}
