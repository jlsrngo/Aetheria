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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::TopMenuKind;

    #[test]
    fn ui_state_defaults_transitions_and_json_roundtrip() {
        let mut state = UiState::default();
        assert_eq!(state.theme_mode, ThemeMode::Dark);
        assert_eq!(state.active_folder, None);
        assert!(state.online);
        assert_eq!(state.status, AsyncStatus::Idle);

        state.theme_mode = ThemeMode::Light;
        state.active_folder = Some("projects/demo".to_string());
        state.online = false;
        state.status = AsyncStatus::Loading;
        let encoded = serde_json::to_string(&state).expect("serialize ui state");
        let decoded: UiState = serde_json::from_str(&encoded).expect("deserialize ui state");
        assert_eq!(decoded.theme_mode, ThemeMode::Light);
        assert_eq!(decoded.active_folder.as_deref(), Some("projects/demo"));
        assert!(!decoded.online);
        assert_eq!(decoded.status, AsyncStatus::Loading);

        state.status = AsyncStatus::Loaded;
        assert_eq!(state.status, AsyncStatus::Loaded);
        state.status = AsyncStatus::Failed;
        assert_eq!(state.status, AsyncStatus::Failed);
    }

    #[test]
    fn app_context_shell_toggles_and_overlay_dismiss() {
        let mut ctx = AppContext::default();
        let init_left = ctx.shell.layout.left_open;
        let init_right = ctx.shell.layout.right_open;
        let init_bottom = ctx.shell.layout.bottom_open;

        ctx.shell.toggle_explorer();
        ctx.shell.toggle_chat();
        ctx.shell.toggle_timeline();
        assert_eq!(ctx.shell.layout.left_open, !init_left);
        assert_eq!(ctx.shell.layout.right_open, !init_right);
        assert_eq!(ctx.shell.layout.bottom_open, !init_bottom);

        ctx.shell.menu_bar.toggle(TopMenuKind::File);
        ctx.shell.about_open = true;
        ctx.shell.shortcuts_open = true;
        assert_eq!(ctx.shell.menu_bar.active_menu(), Some(TopMenuKind::File));

        ctx.shell.dismiss_overlays();
        assert_eq!(ctx.shell.menu_bar.active_menu(), None);
        assert!(!ctx.shell.about_open);
        assert!(!ctx.shell.shortcuts_open);
    }
}

