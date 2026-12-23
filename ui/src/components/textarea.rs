use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextareaSpec {
    pub value: String,
    pub placeholder: String,
    pub rows: u16,
    pub disabled: bool,
}

impl Default for TextareaSpec {
    fn default() -> Self {
        Self {
            value: String::new(),
            placeholder: String::new(),
            rows: 4,
            disabled: false,
        }
    }
}
