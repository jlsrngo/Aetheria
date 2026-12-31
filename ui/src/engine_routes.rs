pub const HEALTH: &str = "/api/health";
pub const SESSION: &str = "/api/session";
pub const EVENT: &str = "/api/event";
pub const PROVIDER: &str = "/api/provider";
pub const AGENT: &str = "/api/agent";
pub const MODEL: &str = "/api/model";
pub const MCP: &str = "/api/mcp";
pub const QUESTION: &str = "/api/question";

pub const DESKTOP_ENGINE_INFO: &str = "/api/desktop/engine-info";
pub const DESKTOP_INIT_WORKSPACE: &str = "/api/desktop/init-workspace";
pub const DESKTOP_PICK_FOLDER: &str = "/api/desktop/pick-folder";
pub const DESKTOP_FOLDER_TREE: &str = "/api/desktop/folder-tree";
pub const DESKTOP_READ_FILE: &str = "/api/desktop/read-file";
pub const DESKTOP_WRITE_FILE: &str = "/api/desktop/write-file";
pub const DESKTOP_CREATE_FOLDER: &str = "/api/desktop/create-folder";
pub const DESKTOP_BACKUP_FOLDER: &str = "/api/desktop/backup-folder";
pub const DESKTOP_DELETE_PATH: &str = "/api/desktop/delete-path";
pub const DESKTOP_RENAME_PATH: &str = "/api/desktop/rename-path";
pub const DESKTOP_OPEN_PATH: &str = "/api/desktop/open-path";
pub const DESKTOP_READ_BINARY: &str = "/api/desktop/read-binary";
pub const DESKTOP_READ_CLIPBOARD_IMAGE: &str = "/api/desktop/read-clipboard-image";
pub const DESKTOP_NOTIFY: &str = "/api/desktop/notify";
pub const DESKTOP_QUIT: &str = "/api/desktop/quit";

pub const STUDIO_GPU_TELEMETRY: &str = "/api/studio/gpu-telemetry";
pub const STUDIO_STATIC_FILES: &str = "/api/get-static-files";
pub const STUDIO_UNIFIED_BUILD: &str = "/api/studio/unified/build";
pub const STUDIO_UNIFIED_EVALUATE: &str = "/api/studio/unified/evaluate";
pub const STUDIO_UNIFIED_RENDER: &str = "/api/studio/unified/render";
pub const STUDIO_UNIFIED_EXPORT: &str = "/api/studio/unified/export";
pub const STUDIO_UNIFIED_EDIT: &str = "/api/studio/unified/edit";
pub const STUDIO_CONSTRUCTION_BUILD: &str = "/api/studio/construction/build";
pub const STUDIO_KERNELS_GRAMMARS: &str = "/api/studio/kernels/grammars";
pub const STUDIO_KERNELS_EVALUATE: &str = "/api/studio/kernels/evaluate";
pub const STUDIO_MOTION_SAMPLE: &str = "/api/studio/motion/sample";
pub const STUDIO_GEO_NODES_EVAL: &str = "/api/studio/geo-nodes/eval";

pub fn session_by_id(id: &str) -> String {
    format!("{SESSION}/{id}")
}

pub fn session_model(id: &str) -> String {
    format!("{SESSION}/{id}/model")
}

pub fn session_messages(id: &str) -> String {
    format!("{SESSION}/{id}/message")
}

pub fn session_prompt(id: &str) -> String {
    format!("{SESSION}/{id}/prompt")
}

pub fn session_jobs(id: &str) -> String {
    format!("{SESSION}/{id}/jobs")
}

pub fn session_abort(id: &str) -> String {
    format!("{SESSION}/{id}/abort")
}
