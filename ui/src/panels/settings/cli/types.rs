use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CliProviderSpec {
    pub id: String,
    pub label: String,
    pub binary: String,
}
