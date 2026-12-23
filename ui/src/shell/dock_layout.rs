use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AppRoute {
    #[default]
    Workstation,
    Studio,
    Render,
    History,
    Settings,
}

impl AppRoute {
    pub const ALL: [AppRoute; 5] = [
        AppRoute::Workstation,
        AppRoute::Studio,
        AppRoute::Render,
        AppRoute::History,
        AppRoute::Settings,
    ];

    pub fn id_key(self) -> &'static str {
        match self {
            AppRoute::Workstation => "Workstation",
            AppRoute::Studio => "Studio",
            AppRoute::Render => "Render",
            AppRoute::History => "History",
            AppRoute::Settings => "Settings",
        }
    }

    pub fn label(self) -> &'static str {
        self.id_key()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ActivityView {
    #[default]
    Explorer,
    Outliner,
    Assets,
}

impl ActivityView {
    pub const ALL: [ActivityView; 3] = [
        ActivityView::Explorer,
        ActivityView::Outliner,
        ActivityView::Assets,
    ];

    pub fn id_key(self) -> &'static str {
        match self {
            ActivityView::Explorer => "Explorer",
            ActivityView::Outliner => "Outliner",
            ActivityView::Assets => "Assets",
        }
    }

    pub fn label(self) -> &'static str {
        self.id_key()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DockTab {
    #[default]
    Studio,
    Settings,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DockLayoutState {
    pub left_width_px: f32,
    pub right_width_px: f32,
    pub left_open: bool,
    pub right_open: bool,
    pub bottom_height_px: f32,
    pub bottom_open: bool,
    pub active_tab: DockTab,
}

impl Default for DockLayoutState {
    fn default() -> Self {
        Self {
            left_width_px: 260.0,
            right_width_px: 380.0,
            left_open: true,
            right_open: true,
            bottom_height_px: 220.0,
            bottom_open: false,
            active_tab: DockTab::Studio,
        }
    }
}
