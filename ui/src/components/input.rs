use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InputSpec {
    pub value: String,
    pub placeholder: String,
    pub disabled: bool,
    pub password: bool,
}
