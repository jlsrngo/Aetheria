use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DialogSpec {
    pub id: String,
    pub title: String,
    pub open: bool,
    pub width_px: f32,
}
