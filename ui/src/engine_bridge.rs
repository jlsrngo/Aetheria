use crate::engine_routes;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::mpsc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineHealth {
    pub connected: bool,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineEvent {
    pub kind: String,
    pub payload: Value,
}

pub trait EngineClient: Send + Sync {
    fn health(&self) -> EngineHealth;
    fn dispatch_json(&self, method: &str, path: &str, payload: Value) -> Result<Value, String>;
    fn subscribe_events(&self) -> mpsc::Receiver<EngineEvent>;

    fn list_sessions(&self) -> Result<Value, String> {
        self.dispatch_json("GET", engine_routes::SESSION, Value::Null)
    }

    fn create_session(&self, title: &str) -> Result<Value, String> {
        self.dispatch_json("POST", engine_routes::SESSION, json!({ "title": title }))
    }

    fn send_prompt(&self, session_id: &str, prompt: &str) -> Result<Value, String> {
        self.dispatch_json(
            "POST",
            &engine_routes::session_prompt(session_id),
            json!({ "prompt": prompt }),
        )
    }

    fn get_messages(&self, session_id: &str) -> Result<Value, String> {
        self.dispatch_json(
            "GET",
            &engine_routes::session_messages(session_id),
            Value::Null,
        )
    }

    fn list_providers(&self) -> Result<Value, String> {
        self.dispatch_json("GET", engine_routes::PROVIDER, Value::Null)
    }

    fn list_models(&self) -> Result<Value, String> {
        self.dispatch_json("GET", engine_routes::MODEL, Value::Null)
    }

    fn list_agents(&self) -> Result<Value, String> {
        self.dispatch_json("GET", engine_routes::AGENT, Value::Null)
    }

    fn engine_info(&self) -> Result<Value, String> {
        self.dispatch_json("GET", engine_routes::DESKTOP_ENGINE_INFO, Value::Null)
    }

    fn init_workspace(&self, folder_path: &str) -> Result<Value, String> {
        self.dispatch_json(
            "POST",
            engine_routes::DESKTOP_INIT_WORKSPACE,
            json!({ "folderPath": folder_path }),
        )
    }

    fn folder_tree(&self, folder_path: &str) -> Result<Value, String> {
        self.dispatch_json(
            "POST",
            engine_routes::DESKTOP_FOLDER_TREE,
            json!({ "folderPath": folder_path }),
        )
    }

    fn read_file(&self, file_path: &str) -> Result<Value, String> {
        self.dispatch_json(
            "POST",
            engine_routes::DESKTOP_READ_FILE,
            json!({ "filePath": file_path }),
        )
    }

    fn write_file(&self, file_path: &str, content: &str) -> Result<Value, String> {
        self.dispatch_json(
            "POST",
            engine_routes::DESKTOP_WRITE_FILE,
            json!({ "filePath": file_path, "content": content }),
        )
    }

    fn create_folder(&self, folder_path: &str) -> Result<Value, String> {
        self.dispatch_json(
            "POST",
            engine_routes::DESKTOP_CREATE_FOLDER,
            json!({ "folderPath": folder_path }),
        )
    }

    fn delete_path(&self, target_path: &str) -> Result<Value, String> {
        self.dispatch_json(
            "POST",
            engine_routes::DESKTOP_DELETE_PATH,
            json!({ "targetPath": target_path }),
        )
    }

    fn rename_path(&self, old_path: &str, new_path: &str) -> Result<Value, String> {
        self.dispatch_json(
            "POST",
            engine_routes::DESKTOP_RENAME_PATH,
            json!({ "oldPath": old_path, "newPath": new_path }),
        )
    }

    fn open_path(&self, file_path: &str) -> Result<Value, String> {
        self.dispatch_json(
            "POST",
            engine_routes::DESKTOP_OPEN_PATH,
            json!({ "filePath": file_path }),
        )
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

#[derive(Debug, Clone, Default)]
pub struct EngineBridge {
    pub endpoint: Option<String>,
}

impl EngineBridge {
    pub fn new(endpoint: Option<String>) -> Self {
        Self { endpoint }
    }

    pub fn emit_event(&self, tx: &mpsc::Sender<EngineEvent>, kind: &str, payload: Value) {
        let _ = tx.send(EngineEvent {
            kind: kind.to_string(),
            payload,
        });
    }
}

impl EngineClient for EngineBridge {
    fn health(&self) -> EngineHealth {
        EngineHealth {
            connected: self.endpoint.is_some(),
            version: env!("CARGO_PKG_VERSION").to_string(),
        }
    }

    fn dispatch_json(&self, method: &str, path: &str, _payload: Value) -> Result<Value, String> {
        let Some(_ep) = &self.endpoint else {
            return Err(format!("engine bridge not connected for {method} {path}"));
        };
        Err(format!("dispatch transport pending for {method} {path}"))
    }

    fn subscribe_events(&self) -> mpsc::Receiver<EngineEvent> {
        let (_tx, rx) = mpsc::channel();
        rx
    }
}
