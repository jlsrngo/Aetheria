use crate::engine_bridge::{EngineClient, EngineEvent, EngineHealth};
use crate::engine_routes;
use serde_json::{Value, json};
use std::sync::mpsc;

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
            mode: "stub".to_string(),
        }
    }

    fn dispatch_json(&self, _method: &str, path: &str, payload: Value) -> Result<Value, String> {
        match path {
            engine_routes::HEALTH => Ok(json!({ "healthy": true, "version": "stub", "runtime": "stub" })),
            engine_routes::SESSION => Ok(json!([])),
            engine_routes::PROVIDER => Ok(json!([])),
            engine_routes::MODEL => Ok(json!([])),
            engine_routes::AGENT => Ok(json!([])),
            engine_routes::MCP => Ok(json!([])),
            engine_routes::DESKTOP_ENGINE_INFO => Ok(json!({ "connected": true, "mode": "stub", "version": "stub" })),
            engine_routes::DESKTOP_FOLDER_TREE => Ok(json!({ "entries": ["scene.forma", "README.md"] })),
            engine_routes::STUDIO_GPU_TELEMETRY => Ok(json!({ "success": true, "encoder": "stub" })),
            engine_routes::STUDIO_STATIC_FILES => Ok(json!({ "files": [] })),
            _ => Ok(json!({ "ok": true, "path": path, "payload": payload })),
        }
    }

    fn subscribe_events(&self) -> mpsc::Receiver<EngineEvent> {
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(EngineEvent {
            kind: "ready".to_string(),
            payload: json!({ "mode": "stub" }),
        });
        rx
    }

    fn list_directory(&self, _path: &str) -> Result<Vec<String>, String> {
        Ok(vec!["scene.forma".to_string(), "README.md".to_string()])
    }
}
