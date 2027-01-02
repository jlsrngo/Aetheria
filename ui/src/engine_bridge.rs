use crate::engine_routes;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::mpsc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineHealth {
    pub connected: bool,
    pub version: String,
    pub mode: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineEvent {
    pub kind: String,
    pub payload: Value,
}

impl EngineEvent {
    pub fn from_bus_value(value: Value) -> Self {
        let kind = value
            .get("type")
            .or_else(|| value.get("payload").and_then(|p| p.get("type")))
            .and_then(|v| v.as_str())
            .unwrap_or("engine.event")
            .to_string();
        let payload = value
            .get("properties")
            .cloned()
            .or_else(|| value.get("data").cloned())
            .unwrap_or(value);
        Self { kind, payload }
    }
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

    fn abort_session(&self, session_id: &str) -> Result<Value, String> {
        self.dispatch_json("POST", &engine_routes::session_abort(session_id), json!({}))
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

    fn list_mcp_servers(&self) -> Result<Value, String> {
        self.dispatch_json("GET", engine_routes::MCP, Value::Null)
    }

    fn gpu_telemetry(&self) -> Result<Value, String> {
        self.dispatch_json("GET", engine_routes::STUDIO_GPU_TELEMETRY, Value::Null)
    }

    fn list_static_files(&self) -> Result<Value, String> {
        self.dispatch_json("GET", engine_routes::STUDIO_STATIC_FILES, Value::Null)
    }

    fn kernel_grammars(&self) -> Result<Value, String> {
        self.dispatch_json("GET", engine_routes::STUDIO_KERNELS_GRAMMARS, Value::Null)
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

#[derive(Clone, Default)]
pub struct EngineBridge {
    pub endpoint: Option<String>,
    #[cfg(feature = "engine")]
    runtime: Option<std::sync::Arc<tokio::runtime::Runtime>>,
}

impl std::fmt::Debug for EngineBridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineBridge")
            .field("endpoint", &self.endpoint)
            .field("in_process", &self.is_in_process())
            .finish()
    }
}

impl EngineBridge {
    pub fn new(endpoint: Option<String>) -> Self {
        Self {
            endpoint,
            #[cfg(feature = "engine")]
            runtime: None,
        }
    }

    #[cfg(feature = "engine")]
    pub fn in_process() -> Result<Self, String> {
        let _ = studio_host::server_auth::init_server_credentials();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| format!("failed to start engine runtime: {e}"))?;
        Ok(Self {
            endpoint: Some("in-process://studio-host".to_string()),
            runtime: Some(std::sync::Arc::new(runtime)),
        })
    }

    pub fn is_in_process(&self) -> bool {
        #[cfg(feature = "engine")]
        {
            return self.runtime.is_some();
        }
        #[cfg(not(feature = "engine"))]
        {
            false
        }
    }

    pub fn emit_event(&self, tx: &mpsc::Sender<EngineEvent>, kind: &str, payload: Value) {
        let _ = tx.send(EngineEvent {
            kind: kind.to_string(),
            payload,
        });
    }

    #[cfg(feature = "engine")]
    fn dispatch_in_process(
        rt: &tokio::runtime::Runtime,
        method: &str,
        path: &str,
        payload: Value,
    ) -> Result<Value, String> {
        let mut headers = vec![(
            "authorization".to_string(),
            studio_host::server_auth::server_auth_header(),
        )];
        let body = if payload.is_null() {
            None
        } else {
            headers.push(("content-type".to_string(), "application/json".to_string()));
            Some(serde_json::to_vec(&payload).map_err(|e| e.to_string())?)
        };
        let (status, _resp_headers, bytes) =
            rt.block_on(studio_host::handle_local_request(method, path, headers, body));
        if bytes.is_empty() {
            if (200..300).contains(&status) {
                return Ok(Value::Null);
            }
            return Err(format!("engine HTTP {status} for {method} {path}"));
        }
        let parsed: Value = serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&bytes).to_string() }));
        if (200..300).contains(&status) {
            Ok(parsed)
        } else {
            let msg = parsed
                .get("error")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("engine HTTP {status} for {method} {path}"));
            Err(msg)
        }
    }
}

impl EngineClient for EngineBridge {
    fn health(&self) -> EngineHealth {
        #[cfg(feature = "engine")]
        if let Some(rt) = &self.runtime {
            return match Self::dispatch_in_process(rt, "GET", engine_routes::HEALTH, Value::Null) {
                Ok(val) => {
                    let version = val
                        .get("version")
                        .and_then(|v| v.as_str())
                        .unwrap_or(studio_host::ENGINE_VERSION)
                        .to_string();
                    EngineHealth {
                        connected: val.get("healthy").and_then(|v| v.as_bool()).unwrap_or(true),
                        version,
                        mode: "in-process".to_string(),
                    }
                }
                Err(_) => EngineHealth {
                    connected: false,
                    version: env!("CARGO_PKG_VERSION").to_string(),
                    mode: "in-process".to_string(),
                },
            };
        }
        EngineHealth {
            connected: self.endpoint.is_some(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            mode: if self.endpoint.is_some() {
                "remote".to_string()
            } else {
                "disconnected".to_string()
            },
        }
    }

    fn dispatch_json(&self, method: &str, path: &str, payload: Value) -> Result<Value, String> {
        #[cfg(feature = "engine")]
        if let Some(rt) = &self.runtime {
            return Self::dispatch_in_process(rt, method, path, payload);
        }
        let _ = &payload;
        let Some(_ep) = &self.endpoint else {
            return Err(format!("engine bridge not connected for {method} {path}"));
        };
        Err(format!("dispatch transport unavailable for {method} {path}"))
    }

    fn subscribe_events(&self) -> mpsc::Receiver<EngineEvent> {
        let (tx, rx) = mpsc::channel();
        #[cfg(not(feature = "engine"))]
        let _ = &tx;
        #[cfg(feature = "engine")]
        if let Some(rt) = &self.runtime {
            let mut bus_rx = studio_host::session::get_event_sender().subscribe();
            let _ = tx.send(EngineEvent {
                kind: "server.connected".to_string(),
                payload: json!({ "mode": "in-process" }),
            });
            rt.spawn(async move {
                loop {
                    match bus_rx.recv().await {
                        Ok(value) => {
                            if tx.send(EngineEvent::from_bus_value(value)).is_err() {
                                break;
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
            });
        }
        rx
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine_stub::EngineStub;

    #[test]
    fn engine_bridge_disconnected_remote_health_and_event_parsing() {
        let disconnected = EngineBridge::new(None);
        assert!(!disconnected.is_in_process());
        let h_off = disconnected.health();
        assert!(!h_off.connected);
        assert_eq!(h_off.mode, "disconnected");
        let err_off = disconnected
            .dispatch_json("GET", engine_routes::HEALTH, Value::Null)
            .expect_err("disconnected bridge must reject dispatch");
        assert!(err_off.contains("not connected"));

        let remote = EngineBridge::new(Some("http://127.0.0.1:4196".to_string()));
        assert!(!remote.is_in_process());
        let h_rem = remote.health();
        assert!(h_rem.connected);
        assert_eq!(h_rem.mode, "remote");
        let err_rem = remote
            .dispatch_json("POST", engine_routes::STUDIO_UNIFIED_RENDER, json!({}))
            .expect_err("remote bridge without transport must fail");
        assert!(err_rem.contains("transport unavailable"));

        let (tx, rx) = mpsc::channel();
        disconnected.emit_event(&tx, "render.done", json!({ "frame": 24 }));
        let ev = rx.recv().expect("receive emitted event");
        assert_eq!(ev.kind, "render.done");
        assert_eq!(ev.payload["frame"], 24);

        let nested = EngineEvent::from_bus_value(json!({
            "payload": { "type": "audio.sfx" },
            "data": { "clip": "whoosh.wav" }
        }));
        assert_eq!(nested.kind, "audio.sfx");
        assert_eq!(nested.payload["clip"], "whoosh.wav");

        let fallback = EngineEvent::from_bus_value(json!({ "status": "ok" }));
        assert_eq!(fallback.kind, "engine.event");
        assert_eq!(fallback.payload["status"], "ok");
    }

    #[test]
    fn engine_stub_dispatches_asset_animation_sfx_and_render_pipeline() {
        let stub = EngineStub::new();
        let h = stub.health();
        assert!(h.connected);
        assert_eq!(h.mode, "stub");

        let rx = stub.subscribe_events();
        let ready = rx.recv().expect("stub ready event");
        assert_eq!(ready.kind, "ready");

        let asset_res = stub
            .dispatch_json(
                "POST",
                engine_routes::STUDIO_UNIFIED_BUILD,
                json!({ "objectId": "beacon" }),
            )
            .expect("asset build route");
        assert_eq!(asset_res["ok"], true);
        assert_eq!(asset_res["path"], engine_routes::STUDIO_UNIFIED_BUILD);

        let anim_res = stub
            .dispatch_json(
                "POST",
                engine_routes::STUDIO_MOTION_SAMPLE,
                json!({ "t": 0.5 }),
            )
            .expect("motion sample route");
        assert_eq!(anim_res["ok"], true);
        assert_eq!(anim_res["path"], engine_routes::STUDIO_MOTION_SAMPLE);

        let sfx_res = stub
            .dispatch_json("GET", engine_routes::STUDIO_VOICE_PRESETS, Value::Null)
            .expect("sfx voice presets route");
        assert_eq!(sfx_res["ok"], true);
        assert_eq!(sfx_res["path"], engine_routes::STUDIO_VOICE_PRESETS);

        let render_res = stub
            .dispatch_json(
                "POST",
                engine_routes::STUDIO_UNIFIED_RENDER,
                json!({ "sceneId": "sc-1", "width": 64, "height": 64 }),
            )
            .expect("render route");
        assert_eq!(render_res["ok"], true);
        assert_eq!(render_res["path"], engine_routes::STUDIO_UNIFIED_RENDER);
    }
}

