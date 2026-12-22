use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetEntry {
    pub id: String,
    pub name: String,
    pub category: String,
    pub path: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AssetBrowserState {
    pub assets: Vec<AssetEntry>,
    pub query: String,
    pub active_category: Option<String>,
}
