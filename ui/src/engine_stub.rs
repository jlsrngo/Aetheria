use crate::engine_bridge::{EngineClient, EngineHealth};
use crate::engine_routes;
use serde_json::{Value, json};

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

    fn dispatch_json(&self, _method: &str, path: &str, payload: Value) -> Result<Value, String> {
        match path {
            engine_routes::SESSION => Ok(json!([])),
            engine_routes::PROVIDER => Ok(json!([])),
            engine_routes::MODEL => Ok(json!([])),
            engine_routes::AGENT => Ok(json!([])),
            engine_routes::DESKTOP_ENGINE_INFO => Ok(json!({ "connected": true, "mode": "stub" })),
            engine_routes::DESKTOP_FOLDER_TREE => Ok(json!({ "entries": ["scene.forma", "README.md"] })),
            _ => Ok(json!({ "ok": true, "path": path, "payload": payload })),
        }
    }

    fn list_directory(&self, _path: &str) -> Result<Vec<String>, String> {
        Ok(vec!["scene.forma".to_string(), "README.md".to_string()])
    }
}
