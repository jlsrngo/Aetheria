use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CenterNoticeHookState {
    pub open: bool,
    pub title: String,
    pub message: String,
}

impl CenterNoticeHookState {
    pub fn show(&mut self, title: impl Into<String>, message: impl Into<String>) {
        self.open = true;
        self.title = title.into();
        self.message = message.into();
    }

    pub fn close(&mut self) {
        self.open = false;
    }
}
