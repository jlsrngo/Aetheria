use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoticeLevel {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoticeItem {
    pub id: String,
    pub level: NoticeLevel,
    pub title: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NoticeQueue {
    pub items: Vec<NoticeItem>,
}

impl NoticeQueue {
    pub fn push(&mut self, level: NoticeLevel, title: impl Into<String>, message: impl Into<String>) {
        let id = format!("notice-{}", self.items.len() + 1);
        self.items.push(NoticeItem {
            id,
            level,
            title: title.into(),
            message: message.into(),
        });
    }

    pub fn dismiss(&mut self, id: &str) {
        self.items.retain(|n| n.id != id);
    }
}
