use crate::engine_bridge::EngineClient;
use crate::engine_stub::EngineStub;
use crate::panels::workspace::{FileTreeNode, WorkspaceExplorerState};
use gpui_kit::{Context, IntoElement, ParentElement as _, Render, Styled as _, Window, div};
use std::sync::Arc;

pub struct WorkspaceExplorerPanel {
    pub state: WorkspaceExplorerState,
    pub engine: Arc<dyn EngineClient>,
}

impl WorkspaceExplorerPanel {
    pub fn new() -> Self {
        Self::with_engine(Arc::new(EngineStub::new()))
    }

    pub fn with_engine(engine: Arc<dyn EngineClient>) -> Self {
        Self {
            state: WorkspaceExplorerState::default(),
            engine,
        }
    }

    pub fn open_folder(&mut self, folder_path: &str) -> Result<(), String> {
        let _ = self.engine.init_workspace(folder_path)?;
        self.state.root_path = Some(folder_path.to_string());
        Ok(())
    }

    fn flatten_visible(&self, nodes: &[FileTreeNode], depth: usize, out: &mut Vec<(String, String, bool, usize)>) {
        for node in nodes {
            out.push((node.path.clone(), node.name.clone(), node.is_dir, depth));
            if node.is_dir && self.state.expanded.contains(&node.path) {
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
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap_1()
                    .p_2()
                    .overflow_hidden()
                    .children(rows.into_iter().map(|(_path, name, is_dir, _depth)| {
                        let prefix = if is_dir { "[dir] " } else { "" };
                        div().text_sm().px_2().py_1().child(format!("{prefix}{name}"))
                    })),
            )
    }
}
