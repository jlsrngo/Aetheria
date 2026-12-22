use crate::shell::AppShell;
use crate::theme::ThemeMode;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AsyncStatus {
    Idle,
    Loading,
    Loaded,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiState {
    pub theme_mode: ThemeMode,
    pub active_folder: Option<String>,
    pub online: bool,
    pub status: AsyncStatus,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            theme_mode: ThemeMode::Dark,
            active_folder: None,
            online: true,
            status: AsyncStatus::Idle,
        }
    }
}

pub struct AppContext {
    pub ui: UiState,
    pub shell: AppShell,
}

impl Default for AppContext {
    fn default() -> Self {
        Self {
            ui: UiState::default(),
            shell: AppShell::default(),
        }
    }
}
