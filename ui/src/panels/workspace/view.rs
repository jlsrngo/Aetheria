use crate::engine_bridge::EngineClient;
use crate::engine_stub::EngineStub;
use crate::panels::workspace::{FileTreeNode, WorkspaceExplorerState};
use gpui_kit::{Context, IntoElement, ParentElement as _, Render, Styled as _, Window, div};
use std::sync::Arc;

pub struct WorkspaceExplorerPanel {
    pub state: WorkspaceExplorerState,
    pub engine: Arc<dyn EngineClient>,
    pub filter_query: String,
    pub selected_path: Option<String>,
    pub rename_draft: Option<String>,
    pub status_message: Option<String>,
}

impl WorkspaceExplorerPanel {
    pub fn new() -> Self {
        Self::with_engine(Arc::new(EngineStub::new()))
    }

    pub fn with_engine(engine: Arc<dyn EngineClient>) -> Self {
        Self {
            state: WorkspaceExplorerState::default(),
            engine,
            filter_query: String::new(),
            selected_path: None,
            rename_draft: None,
            status_message: None,
        }
    }

    pub fn open_folder(&mut self, folder_path: &str) -> Result<(), String> {
        let _ = self.engine.init_workspace(folder_path)?;
        self.state.root_path = Some(folder_path.to_string());
        self.selected_path = None;
        self.status_message = Some(format!("Opened {folder_path}"));
        Ok(())
    }

    pub fn set_filter(&mut self, query: impl Into<String>) {
        self.filter_query = query.into();
    }

    pub fn select_path(&mut self, path: impl Into<String>) {
        self.selected_path = Some(path.into());
    }

    pub fn create_entry(&mut self, name: &str, is_dir: bool) {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return;
        }
        let path = match &self.state.root_path {
            Some(root) => format!("{root}/{trimmed}"),
            None => trimmed.to_string(),
        };
        self.state.tree.push(FileTreeNode {
            name: trimmed.to_string(),
            path: path.clone(),
            is_dir,
            children: Vec::new(),
        });
        self.selected_path = Some(path);
    }

    pub fn rename_selected(&mut self, new_name: &str) {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Some(target) = self.selected_path.clone() {
            Self::rename_in_tree(&mut self.state.tree, &target, trimmed);
        }
        self.rename_draft = None;
    }

    pub fn delete_selected(&mut self) {
        if let Some(target) = self.selected_path.take() {
            Self::remove_from_tree(&mut self.state.tree, &target);
            self.state.expanded.remove(&target);
        }
    }

    fn rename_in_tree(nodes: &mut [FileTreeNode], target: &str, new_name: &str) {
        for node in nodes {
            if node.path == target {
                node.name = new_name.to_string();
                return;
            }
            Self::rename_in_tree(&mut node.children, target, new_name);
        }
    }

    fn remove_from_tree(nodes: &mut Vec<FileTreeNode>, target: &str) {
        nodes.retain(|n| n.path != target);
        for node in nodes {
            Self::remove_from_tree(&mut node.children, target);
        }
    }

    fn flatten_visible(
        &self,
        nodes: &[FileTreeNode],
        depth: usize,
        out: &mut Vec<(String, String, bool, usize)>,
    ) {
        let query = self.filter_query.trim().to_ascii_lowercase();
        for node in nodes {
            let matches = query.is_empty() || node.name.to_ascii_lowercase().contains(&query);
            if matches {
                out.push((node.path.clone(), node.name.clone(), node.is_dir, depth));
            }
            if node.is_dir && (self.state.expanded.contains(&node.path) || !query.is_empty()) {
                self.flatten_visible(&node.children, depth + 1, out);
            }
        }
    }
}

impl Default for WorkspaceExplorerPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for WorkspaceExplorerPanel {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let mut rows = Vec::new();
        self.flatten_visible(&self.state.tree, 0, &mut rows);
        let root_label = self
            .state
            .root_path
            .as_deref()
            .unwrap_or("No Folder Open")
            .to_string();
        let filter_label = if self.filter_query.is_empty() {
            "Filter files...".to_string()
        } else {
            self.filter_query.clone()
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .p_2()
                    .child(div().text_sm().font_semibold().child("Explorer"))
                    .child(div().text_xs().child(root_label)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .py_1()
                    .gap_2()
                    .child(div().text_xs().child(filter_label))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_1()
                            .child(div().text_xs().child("+ File"))
                            .child(div().text_xs().child("+ Folder")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap_1()
                    .p_2()
                    .overflow_hidden()
                    .children(rows.into_iter().map(|(path, name, is_dir, _depth)| {
                        let prefix = if is_dir { "[dir] " } else { "" };
                        let row = div().text_sm().px_2().py_1().child(format!("{prefix}{name}"));
                        if self.selected_path.as_deref() == Some(path.as_str()) {
                            row.font_semibold()
                        } else {
                            row
                        }
                    })),
            )
    }
}
