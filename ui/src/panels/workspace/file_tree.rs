use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileTreeNode {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub children: Vec<FileTreeNode>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorkspaceExplorerState {
    pub root_path: Option<String>,
    pub tree: Vec<FileTreeNode>,
    pub expanded: BTreeSet<String>,
    pub selected: Option<String>,
    pub filter: String,
}

impl WorkspaceExplorerState {
    pub fn toggle_expand(&mut self, path: &str) {
        if !self.expanded.remove(path) {
            self.expanded.insert(path.to_string());
        }
    }

    pub fn select(&mut self, path: Option<String>) {
        self.selected = path;
    }
}
