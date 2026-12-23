pub mod activity_bar;
pub mod dock_layout;
pub mod menu;
pub mod menu_bar;
pub mod settings_page;
pub mod status_bar;
pub mod workstation;

pub use activity_bar::render_activity_bar;
pub use dock_layout::{ActivityView, AppRoute, DockLayoutState, DockTab};
pub use menu_bar::{TopMenuBar, TopMenuBarState, TopMenuKind};
pub use settings_page::SettingsPage;
pub use status_bar::{ShellStatusState, render_status_bar};
pub use workstation::WorkstationShell;

#[derive(Debug, Clone, Default)]
pub struct AppShell {
    pub layout: DockLayoutState,
    pub menu_bar: TopMenuBar,
    pub about_open: bool,
    pub shortcuts_open: bool,
    pub active_route: AppRoute,
    pub activity_view: ActivityView,
}

impl AppShell {
    pub fn toggle_explorer(&mut self) {
        self.layout.left_open = !self.layout.left_open;
    }

    pub fn toggle_chat(&mut self) {
        self.layout.right_open = !self.layout.right_open;
    }

    pub fn toggle_timeline(&mut self) {
        self.layout.bottom_open = !self.layout.bottom_open;
    }

    pub fn dismiss_overlays(&mut self) {
        self.menu_bar.dismiss();
        self.about_open = false;
        self.shortcuts_open = false;
    }
}
