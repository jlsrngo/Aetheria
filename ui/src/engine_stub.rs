use crate::engine_bridge::{EngineClient, EngineHealth};

#[derive(Debug, Clone, Default)]
pub struct EngineStub;

impl EngineStub {
    pub fn new() -> Self {
        Self
    }
}

impl EngineClient for EngineStub {
    fn health(&self) -> EngineHealth {
        EngineHealth {
            connected: true,
            version: "stub".to_string(),
        }
    }

    fn send_prompt(&self, session_id: &str, prompt: &str) -> Result<String, String> {
        Ok(format!("[stub:{session_id}] {prompt}"))
    }

    fn list_directory(&self, _path: &str) -> Result<Vec<String>, String> {
        Ok(vec!["scene.forma".to_string(), "README.md".to_string()])
    }
}
