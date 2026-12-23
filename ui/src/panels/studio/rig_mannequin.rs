use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RigMannequinState {
    pub visible: bool,
    pub preset: String,
}
