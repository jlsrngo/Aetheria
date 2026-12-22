pub mod dock_layout;
pub mod menu_bar;
pub mod workstation;

pub use dock_layout::DockLayoutState;
pub use menu_bar::{TopMenuBarState, TopMenuKind};
pub use workstation::WorkstationShell;

pub struct AppShell {
    pub menu_bar: TopMenuBarState,
    pub layout: DockLayoutState,
}

impl Default for AppShell {
    fn default() -> Self {
        Self {
            menu_bar: TopMenuBarState::default(),
            layout: DockLayoutState::default(),
        }
    }
}
