use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcHttpResponse {
    pub status: u16,
    pub status_text: String,
    pub headers: HashMap<String, String>,
    pub body: String,
    pub ok: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DesktopCredentials {
    pub engine_url: Option<String>,
    pub user: Option<String>,
    pub password: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesktopFolderEntry {
    pub name: String,
    pub path: String,
    pub entry_type: String,
    pub is_dir: bool,
    pub ext: Option<String>,
    pub children: Vec<DesktopFolderEntry>,
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DesktopFolderTreeResult {
    pub success: bool,
    pub tree: Vec<DesktopFolderEntry>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DesktopFileReadResult {
    pub success: bool,
    pub content: Option<String>,
    pub encoding: Option<String>,
    pub data_url: Option<String>,
    pub error: Option<String>,
}
