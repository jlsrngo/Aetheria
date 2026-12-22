use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ErrorBoundaryState {
    pub has_error: bool,
    pub message: Option<String>,
}

impl ErrorBoundaryState {
    pub fn capture(&mut self, msg: impl Into<String>) {
        self.has_error = true;
        self.message = Some(msg.into());
    }

    pub fn reset(&mut self) {
        self.has_error = false;
        self.message = None;
    }
}
