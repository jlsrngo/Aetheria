use serde::{Deserialize, Serialize};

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
