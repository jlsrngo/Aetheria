use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImageLightboxState {
    pub open: bool,
    pub src: Option<String>,
    pub alt: Option<String>,
}

impl ImageLightboxState {
    pub fn show(&mut self, src: String, alt: Option<String>) {
        self.open = true;
        self.src = Some(src);
        self.alt = alt;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.src = None;
        self.alt = None;
    }
}
