use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueuedPrompt {
    pub id: String,
    pub text: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PromptQueue {
    pub items: Vec<QueuedPrompt>,
}

impl PromptQueue {
    pub fn push(&mut self, id: String, text: String) {
        self.items.push(QueuedPrompt { id, text });
    }

    pub fn pop_next(&mut self) -> Option<QueuedPrompt> {
        if self.items.is_empty() {
            None
        } else {
            Some(self.items.remove(0))
        }
    }

    pub fn remove(&mut self, id: &str) {
        self.items.retain(|item| item.id != id);
    }
}
