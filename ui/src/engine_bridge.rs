use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineHealth {
    pub connected: bool,
    pub version: String,
}

pub trait EngineClient: Send + Sync {
    fn health(&self) -> EngineHealth;
    fn send_prompt(&self, session_id: &str, prompt: &str) -> Result<String, String>;
    fn list_directory(&self, path: &str) -> Result<Vec<String>, String>;
}

#[derive(Debug, Clone, Default)]
pub struct EngineBridge {
    pub endpoint: Option<String>,
}

impl EngineBridge {
    pub fn new(endpoint: Option<String>) -> Self {
        Self { endpoint }
    }
}

impl EngineClient for EngineBridge {
    fn health(&self) -> EngineHealth {
        EngineHealth {
            connected: self.endpoint.is_some(),
            version: env!("CARGO_PKG_VERSION").to_string(),
        }
    }

    fn send_prompt(&self, _session_id: &str, _prompt: &str) -> Result<String, String> {
        Err("engine bridge not connected".to_string())
    }

    fn list_directory(&self, path: &str) -> Result<Vec<String>, String> {
        let mut entries = Vec::new();
        let dir = std::fs::read_dir(path).map_err(|e| e.to_string())?;
        for entry in dir.flatten() {
            if let Some(name) = entry.file_name().to_str() {
                entries.push(name.to_string());
            }
        }
        entries.sort();
        Ok(entries)
    }
}
