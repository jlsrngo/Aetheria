use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShortcutEntry {
    pub id: String,
    pub label: String,
    pub keys: String,
}

pub fn default_shortcuts() -> Vec<ShortcutEntry> {
    vec![
        ShortcutEntry {
            id: "open_folder".to_string(),
            label: "Open Folder".to_string(),
            keys: "Ctrl+O".to_string(),
        },
        ShortcutEntry {
            id: "save".to_string(),
            label: "Save".to_string(),
            keys: "Ctrl+S".to_string(),
        },
    ]
}
