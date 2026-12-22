use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TopMenuKind {
    File,
    Edit,
    View,
    Composition,
    Help,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TopMenuBarState {
    pub active_menu: Option<TopMenuKind>,
}

impl TopMenuBarState {
    pub fn toggle(&mut self, menu: TopMenuKind) {
        if self.active_menu == Some(menu) {
            self.active_menu = None;
        } else {
            self.active_menu = Some(menu);
        }
    }

    pub fn dismiss(&mut self) {
        self.active_menu = None;
    }
}
