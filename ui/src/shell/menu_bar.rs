use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TopMenuKind {
    File,
    Edit,
    View,
    Composition,
    Help,
}

impl TopMenuKind {
    pub const ALL: [TopMenuKind; 5] = [
        TopMenuKind::File,
        TopMenuKind::Edit,
        TopMenuKind::View,
        TopMenuKind::Composition,
        TopMenuKind::Help,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TopMenuKind::File => "File",
            TopMenuKind::Edit => "Edit",
            TopMenuKind::View => "View",
            TopMenuKind::Composition => "Composition",
            TopMenuKind::Help => "Help",
        }
    }

    pub fn index(self) -> usize {
        match self {
            TopMenuKind::File => 0,
            TopMenuKind::Edit => 1,
            TopMenuKind::View => 2,
            TopMenuKind::Composition => 3,
            TopMenuKind::Help => 4,
        }
    }

    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }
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

#[derive(Debug, Clone, Default)]
pub struct TopMenuBar {
    pub selected_index: Option<usize>,
    pub state: TopMenuBarState,
}

impl TopMenuBar {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn active_menu(&self) -> Option<TopMenuKind> {
        self.selected_index.and_then(TopMenuKind::from_index)
    }

    pub fn toggle(&mut self, menu: TopMenuKind) {
        let idx = menu.index();
        if self.selected_index == Some(idx) {
            self.selected_index = None;
            self.state.dismiss();
        } else {
            self.selected_index = Some(idx);
            self.state.active_menu = Some(menu);
        }
    }

    pub fn hover_switch(&mut self, menu: TopMenuKind) {
        if self.selected_index.is_some() {
            let idx = menu.index();
            self.selected_index = Some(idx);
            self.state.active_menu = Some(menu);
        }
    }

    pub fn dismiss(&mut self) {
        self.selected_index = None;
        self.state.dismiss();
    }
}
