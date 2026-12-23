use crate::components::{empty_state, panel_header, search_input_box};
use crate::engine_bridge::EngineClient;
use crate::engine_stub::EngineStub;
use crate::panels::workspace::{FileTreeNode, WorkspaceExplorerState, sort_tree_nodes};
use crate::theme::tabular_nums;
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
    uniform_list,
};
use std::sync::Arc;

pub struct WorkspaceExplorerPanel {
    pub state: WorkspaceExplorerState,
    pub engine: Arc<dyn EngineClient>,
    pub filter_query: String,
    pub selected_path: Option<String>,
    pub rename_draft: Option<String>,
    pub status_message: Option<String>,
    filter_input: Option<Entity<InputState>>,
    create_input: Option<Entity<InputState>>,
    create_mode_dir: Option<bool>,
    _subscriptions: Vec<Subscription>,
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
            filter_input: None,
            create_input: None,
            create_mode_dir: None,
            _subscriptions: Vec::new(),
        }
    }

    pub fn with_inputs(
        engine: Arc<dyn EngineClient>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut panel = Self::with_engine(engine);
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter files..."));
        let sub = cx.subscribe_in(&filter, window, |this, state, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.filter_query = state.read(cx).value().to_string();
                cx.notify();
            }
        });
        panel.filter_input = Some(filter);
        panel._subscriptions.push(sub);

        let create = cx.new(|cx| InputState::new(window, cx).placeholder("New name..."));
        let sub_create =
            cx.subscribe_in(&create, window, |this, state, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let name = state.read(cx).value().to_string();
                    let is_dir = this.create_mode_dir.unwrap_or(false);
                    this.create_entry(&name, is_dir);
                    this.create_mode_dir = None;
                    state.update(cx, |s, cx| s.set_value("", window, cx));
                    cx.notify();
                }
            });
        panel.create_input = Some(create);
        panel._subscriptions.push(sub_create);
        panel
    }

    pub fn open_folder(&mut self, folder_path: &str) -> Result<(), String> {
        let _ = self.engine.init_workspace(folder_path)?;
        self.state.root_path = Some(folder_path.to_string());
        self.selected_path = None;
        self.refresh_tree();
        self.status_message = Some(format!("Opened {folder_path}"));
        Ok(())
    }

    pub fn refresh_tree(&mut self) {
        let Some(root) = self.state.root_path.clone() else {
            return;
        };
        if let Ok(entries) = self.engine.list_directory(&root) {
            let mut nodes: Vec<FileTreeNode> = entries
                .into_iter()
                .map(|name| {
                    let path = format!("{root}/{name}");
                    let is_dir = std::path::Path::new(&path).is_dir();
                    FileTreeNode {
                        path,
                        name,
                        is_dir,
                        children: Vec::new(),
                    }
                })
                .collect();
            sort_tree_nodes(&mut nodes);
            self.state.tree = nodes;
            self.status_message = Some(format!("{} items", self.state.tree.len()));
        } else if let Ok(val) = self.engine.folder_tree(&root) {
            if let Some(arr) = val.get("entries").and_then(|v| v.as_array()) {
                let mut nodes: Vec<FileTreeNode> = arr
                    .iter()
                    .filter_map(|v| v.as_str())
                    .map(|name| FileTreeNode {
                        path: format!("{root}/{name}"),
                        name: name.to_string(),
                        is_dir: false,
                        children: Vec::new(),
                    })
                    .collect();
                sort_tree_nodes(&mut nodes);
                self.state.tree = nodes;
            }
        }
    }

    pub fn set_filter(&mut self, query: impl Into<String>) {
        self.filter_query = query.into();
    }

    pub fn select_path(&mut self, path: impl Into<String>) {
        self.selected_path = Some(path.into());
    }

    pub fn toggle_expand(&mut self, path: &str) {
        self.state.toggle_expand(path);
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
        if self.state.root_path.is_some() {
            let res = if is_dir {
                self.engine.create_folder(&path)
            } else {
                self.engine.write_file(&path, "")
            };
            if let Err(err) = res {
                self.status_message = Some(err);
                return;
            }
        }
        self.state.tree.push(FileTreeNode {
            name: trimmed.to_string(),
            path: path.clone(),
            is_dir,
            children: Vec::new(),
        });
        sort_tree_nodes(&mut self.state.tree);
        self.selected_path = Some(path);
        self.status_message = Some(format!("Created {trimmed}"));
    }

    pub fn rename_selected(&mut self, new_name: &str) {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Some(target) = self.selected_path.clone() {
            Self::rename_in_tree(&mut self.state.tree, &target, trimmed);
            sort_tree_nodes(&mut self.state.tree);
            self.status_message = Some(format!("Renamed to {trimmed}"));
        }
        self.rename_draft = None;
    }

    pub fn delete_selected(&mut self) {
        if let Some(target) = self.selected_path.take() {
            if self.state.root_path.is_some() {
                let _ = self.engine.delete_path(&target);
            }
            Self::remove_from_tree(&mut self.state.tree, &target);
            self.state.expanded.remove(&target);
            self.status_message = Some("Deleted entry".to_string());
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
        out: &mut Vec<(String, String, bool, usize, bool)>,
    ) {
        let query = self.filter_query.trim().to_ascii_lowercase();
        for node in nodes {
            let expanded = self.state.expanded.contains(&node.path);
            let matches = query.is_empty() || node.name.to_ascii_lowercase().contains(&query);
            if matches {
                out.push((
                    node.path.clone(),
                    node.name.clone(),
                    node.is_dir,
                    depth,
                    expanded,
                ));
            }
            if node.is_dir && (expanded || !query.is_empty()) {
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let mut rows = Vec::new();
        self.flatten_visible(&self.state.tree, 0, &mut rows);
        let root_label = self
            .state
            .root_path
            .as_deref()
            .and_then(|p| p.rsplit(['/', '\\']).next())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        let has_selected = self.selected_path.is_some();
        let create_mode = self.create_mode_dir;
        let status = self.status_message.clone();
        let row_count = rows.len();
        let selected_path = self.selected_path.clone();

        let actions = vec![
            Button::new("exp-new-file")
                .xsmall()
                .ghost()
                .icon(Icon::new(AssetIcon::FilePlus).size(px(14.)))
                .tooltip("New File")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.create_mode_dir = Some(false);
                    cx.notify();
                }))
                .into_any_element(),
            Button::new("exp-new-dir")
                .xsmall()
                .ghost()
                .icon(Icon::new(AssetIcon::FolderPlus).size(px(14.)))
                .tooltip("New Folder")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.create_mode_dir = Some(true);
                    cx.notify();
                }))
                .into_any_element(),
            Button::new("exp-refresh")
                .xsmall()
                .ghost()
                .icon(Icon::new(AssetIcon::RefreshCw).size(px(13.)))
                .tooltip("Refresh")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.refresh_tree();
                    cx.notify();
                }))
                .into_any_element(),
        ];

        let view_entity = cx.entity();

        div()
            .v_flex()
            .size_full()
            .min_w_0()
            .bg(theme.sidebar)
            .child(panel_header("Explorer", root_label, actions, cx))
            .child(
                div()
                    .px_2()
                    .py_2()
                    .border_b_1()
                    .border_color(theme.sidebar_border)
                    .child(if let Some(input) = &self.filter_input {
                        search_input_box(input, cx).into_any_element()
                    } else {
                        div()
                            .px_3()
                            .py_1p5()
                            .rounded(px(10.))
                            .bg(theme.background)
                            .border_1()
                            .border_color(theme.border)
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(if self.filter_query.is_empty() {
                                "Filter files...".to_string()
                            } else {
                                self.filter_query.clone()
                            })
                            .into_any_element()
                    }),
            )
            .when_some(create_mode, |el, is_dir| {
                let kind_label = if is_dir { "New folder" } else { "New file" };
                el.child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_1p5()
                        .px_2()
                        .py_1p5()
                        .border_b_1()
                        .border_color(theme.sidebar_border)
                        .child(
                            Icon::new(if is_dir {
                                AssetIcon::FolderPlus
                            } else {
                                AssetIcon::FilePlus
                            })
                            .size(px(13.))
                            .text_color(theme.muted_foreground),
                        )
                        .child(div().flex_1().min_w_0().child(
                            if let Some(input) = &self.create_input {
                                div()
                                    .h_flex()
                                    .w_full()
                                    .h(px(28.))
                                    .px_2()
                                    .rounded(px(8.))
                                    .bg(theme.background)
                                    .border_1()
                                    .border_color(theme.border)
                                    .child(
                                        Input::new(input)
                                            .appearance(false)
                                            .bordered(false)
                                            .xsmall(),
                                    )
                                    .into_any_element()
                            } else {
                                div().text_xs().child(kind_label).into_any_element()
                            },
                        ))
                        .child(
                            Button::new("exp-create-cancel")
                                .xsmall()
                                .ghost()
                                .icon(Icon::new(IconName::Close).size(px(12.)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.create_mode_dir = None;
                                    cx.notify();
                                })),
                        ),
                )
            })
            .child(
                div()
                    .v_flex()
                    .flex_1()
                    .min_h_0()
                    .p_1p5()
                    .when(row_count == 0, |el| {
                        el.items_center().justify_center().child(empty_state(
                            "No files",
                            if self.state.root_path.is_none() {
                                "Open a workspace folder or add a file."
                            } else {
                                "No files match the current filter."
                            },
                            cx,
                        ))
                    })
                    .when(row_count > 0, |el| {
                        let list_rows = rows.clone();
                        let sel = selected_path.clone();
                        let t = theme.clone();
                        el.child(
                            uniform_list("explorer-tree-list", row_count, move |range, _, _| {
                                range
                                    .map(|idx| {
                                        let (path, name, is_dir, depth, expanded) =
                                            list_rows[idx].clone();
                                        let selected = sel.as_deref() == Some(path.as_str());
                                        let indent = px((depth as f32) * 14.0 + 8.0);
                                        let entity = view_entity.clone();
                                        let icon = if is_dir {
                                            if expanded {
                                                AssetIcon::FolderOpen
                                            } else {
                                                AssetIcon::Folder
                                            }
                                        } else {
                                            AssetIcon::File
                                        };
                                        let entity_ctx = entity.clone();
                                        let path_ctx = path.clone();
                                        div()
                                            .id(("exp-row", idx))
                                            .h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .h(px(26.))
                                            .pl(indent)
                                            .pr_2()
                                            .rounded(px(6.))
                                            .cursor_pointer()
                                            .text_size(px(13.))
                                            .bg(if selected {
                                                t.list_active
                                            } else {
                                                t.sidebar
                                            })
                                            .hover(|s| s.bg(t.list_hover))
                                            .text_color(if selected || is_dir {
                                                t.foreground
                                            } else {
                                                t.secondary_foreground
                                            })
                                            .when(selected, |el| el.font_semibold())
                                            .on_click(move |_, _, cx| {
                                                entity.update(cx, |this, cx| {
                                                    if is_dir {
                                                        this.toggle_expand(&path);
                                                    }
                                                    this.select_path(path.clone());
                                                    cx.notify();
                                                });
                                            })
                                            .when(is_dir, |el| {
                                                el.child(
                                                    Icon::new(if expanded {
                                                        IconName::ChevronDown
                                                    } else {
                                                        IconName::ChevronRight
                                                    })
                                                    .size(px(12.))
                                                    .text_color(t.muted_foreground),
                                                )
                                            })
                                            .child(
                                                Icon::new(icon)
                                                    .size(px(14.))
                                                    .text_color(if is_dir {
                                                        t.secondary_foreground
                                                    } else {
                                                        t.muted_foreground
                                                    }),
                                            )
                                            .child(div().truncate().child(name))
                                            .context_menu(move |menu, _, _| {
                                                let e_nf = entity_ctx.clone();
                                                let e_nd = entity_ctx.clone();
                                                let e_rf = entity_ctx.clone();
                                                let e_dl = entity_ctx.clone();
                                                let p_dl = path_ctx.clone();
                                                menu.item(PopupMenuItem::new("New File").on_click(
                                                    move |_, _, cx| {
                                                        e_nf.update(cx, |this, cx| {
                                                            this.create_mode_dir = Some(false);
                                                            cx.notify();
                                                        });
                                                    },
                                                ))
                                                .item(PopupMenuItem::new("New Folder").on_click(
                                                    move |_, _, cx| {
                                                        e_nd.update(cx, |this, cx| {
                                                            this.create_mode_dir = Some(true);
                                                            cx.notify();
                                                        });
                                                    },
                                                ))
                                                .separator()
                                                .item(PopupMenuItem::new("Refresh").on_click(
                                                    move |_, _, cx| {
                                                        e_rf.update(cx, |this, cx| {
                                                            this.refresh_tree();
                                                            cx.notify();
                                                        });
                                                    },
                                                ))
                                                .item(PopupMenuItem::new("Delete").on_click(
                                                    move |_, _, cx| {
                                                        e_dl.update(cx, |this, cx| {
                                                            this.selected_path = Some(p_dl.clone());
                                                            this.delete_selected();
                                                            cx.notify();
                                                        });
                                                    },
                                                ))
                                            })
                                    })
                                    .collect()
                            })
                            .size_full(),
                        )
                    }),
            )
            .when(has_selected || status.is_some(), |el| {
                el.child(
                    div()
                        .h_flex()
                        .items_center()
                        .justify_between()
                        .px_3()
                        .h(px(30.))
                        .border_t_1()
                        .border_color(theme.sidebar_border)
                        .font_features(tabular_nums())
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .truncate()
                                .child(status.unwrap_or_default()),
                        )
                        .when(has_selected, |el| {
                            el.child(
                                Button::new("exp-delete-selected")
                                    .xsmall()
                                    .ghost()
                                    .icon(Icon::new(IconName::Close).size(px(12.)))
                                    .tooltip("Delete selected")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.delete_selected();
                                        cx.notify();
                                    })),
                            )
                        }),
                )
            })
    }
}
