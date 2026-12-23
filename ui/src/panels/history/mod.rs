use crate::components::{empty_state, pill_badge, pill_group};
use crate::engine_bridge::EngineClient;
use crate::engine_stub::EngineStub;
use crate::theme::tabular_nums;
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::button::{Button, ButtonRounded, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Subscription,
    Window, div, px, relative,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HistoryFilter {
    #[default]
    All,
    Active,
    Empty,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistorySessionItem {
    pub id: String,
    pub title: String,
    pub workspace: String,
    pub message_count: usize,
}

#[derive(Debug, Clone)]
pub enum HistoryPanelEvent {
    OpenSession(String),
}

pub struct HistoryPanel {
    pub sessions: Vec<HistorySessionItem>,
    pub filter: HistoryFilter,
    pub query: String,
    pub collapsed_groups: Vec<String>,
    pub engine: Arc<dyn EngineClient>,
    search_input: Option<Entity<InputState>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<HistoryPanelEvent> for HistoryPanel {}

impl HistoryPanel {
    pub fn new() -> Self {
        Self::with_engine(Arc::new(EngineStub::new()))
    }

    pub fn with_engine(engine: Arc<dyn EngineClient>) -> Self {
        let mut panel = Self {
            sessions: Vec::new(),
            filter: HistoryFilter::All,
            query: String::new(),
            collapsed_groups: Vec::new(),
            engine,
            search_input: None,
            _subscriptions: Vec::new(),
        };
        panel.refresh();
        panel
    }

    pub fn with_search(
        engine: Arc<dyn EngineClient>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut panel = Self::with_engine(engine);
        let search = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Search by title or project folder...")
        });
        let sub = cx.subscribe_in(&search, window, |this, state, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.query = state.read(cx).value().to_string();
                cx.notify();
            }
        });
        panel.search_input = Some(search);
        panel._subscriptions.push(sub);
        panel
    }

    pub fn refresh(&mut self) {
        if let Ok(val) = self.engine.list_sessions() {
            let list = val
                .as_array()
                .cloned()
                .or_else(|| val.get("sessions").and_then(|v| v.as_array()).cloned())
                .unwrap_or_default();
            self.sessions = list
                .iter()
                .filter_map(|item| {
                    let id = item.get("id")?.as_str()?.to_string();
                    let title = item
                        .get("title")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or("New Chat")
                        .to_string();
                    let workspace = item
                        .get("directory")
                        .or_else(|| item.get("workspace"))
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or("Global Workspace")
                        .to_string();
                    let message_count = item
                        .get("messageCount")
                        .or_else(|| item.get("message_count"))
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as usize;
                    Some(HistorySessionItem {
                        id,
                        title,
                        workspace,
                        message_count,
                    })
                })
                .collect();
        }
    }

    pub fn delete_session(&mut self, id: &str) {
        self.sessions.retain(|s| s.id != id);
    }

    pub fn delete_all(&mut self) {
        self.sessions.clear();
    }

    pub fn toggle_group(&mut self, name: &str) {
        if let Some(pos) = self.collapsed_groups.iter().position(|g| g == name) {
            self.collapsed_groups.remove(pos);
        } else {
            self.collapsed_groups.push(name.to_string());
        }
    }

    fn filtered_sessions(&self) -> Vec<HistorySessionItem> {
        let q = self.query.trim().to_ascii_lowercase();
        self.sessions
            .iter()
            .filter(|s| match self.filter {
                HistoryFilter::All => true,
                HistoryFilter::Active => s.message_count > 0,
                HistoryFilter::Empty => s.message_count == 0,
            })
            .filter(|s| {
                q.is_empty()
                    || s.title.to_ascii_lowercase().contains(&q)
                    || s.workspace.to_ascii_lowercase().contains(&q)
            })
            .cloned()
            .collect()
    }
}

impl Default for HistoryPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for HistoryPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let total = self.sessions.len();
        let active_count = self.sessions.iter().filter(|s| s.message_count > 0).count();
        let empty_count = total.saturating_sub(active_count);
        let filtered = self.filtered_sessions();

        let mut grouped: BTreeMap<String, Vec<HistorySessionItem>> = BTreeMap::new();
        for s in filtered {
            grouped.entry(s.workspace.clone()).or_default().push(s);
        }

        let current_filter = self.filter;
        let filter_pills = [
            (HistoryFilter::All, format!("All ({total})"), false),
            (
                HistoryFilter::Active,
                format!("Active Conversations ({active_count})"),
                true,
            ),
            (HistoryFilter::Empty, format!("Empty Stubs ({empty_count})"), false),
        ];

        div()
            .id("history-page-scroll")
            .size_full()
            .bg(theme.background)
            .overflow_y_scrollbar()
            .child(
                div()
                    .v_flex()
                    .w_full()
                    .items_center()
                    .px_6()
                    .py_6()
                    .child(
                        div()
                            .v_flex()
                            .w(relative(0.75))
                            .max_w(px(1100.))
                            .min_w(px(560.))
                            .gap_4()
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        div()
                                            .v_flex()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_xl()
                                                    .font_semibold()
                                                    .text_color(theme.foreground)
                                                    .child("Chat History"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme.muted_foreground)
                                                    .child("View, resume, or clean up previous conversations and sessions"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                Button::new("history-refresh")
                                                    .icon(Icon::new(AssetIcon::RefreshCw).size(px(14.)))
                                                    .secondary()
                                                    .w(px(34.))
                                                    .h(px(34.))
                                                    .rounded(ButtonRounded::Size(px(999.)))
                                                    .tooltip("Refresh sessions")
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.refresh();
                                                        cx.notify();
                                                    })),
                                            )
                                            .child(
                                                div()
                                                    .id("history-delete-all")
                                                    .h_flex()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .h(px(34.))
                                                    .px_3p5()
                                                    .rounded_full()
                                                    .cursor_pointer()
                                                    .bg(theme.background)
                                                    .border_1()
                                                    .border_color(theme.danger)
                                                    .text_xs()
                                                    .font_medium()
                                                    .font_features(tabular_nums())
                                                    .text_color(theme.danger)
                                                    .hover(|s| s.bg(theme.secondary))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.delete_all();
                                                        cx.notify();
                                                    }))
                                                    .child(
                                                        Icon::new(AssetIcon::Trash)
                                                            .size(px(13.))
                                                            .text_color(theme.danger),
                                                    )
                                                    .child(format!("Delete All ({total})")),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap_2()
                                    .h(px(40.))
                                    .px_4()
                                    .rounded_full()
                                    .bg(theme.sidebar)
                                    .border_1()
                                    .border_color(theme.border)
                                    .child(
                                        Icon::new(AssetIcon::Search)
                                            .size(px(14.))
                                            .text_color(theme.muted_foreground),
                                    )
                                    .child(div().flex_1().min_w_0().child(
                                        if let Some(input) = &self.search_input {
                                            Input::new(input)
                                                .appearance(false)
                                                .bordered(false)
                                                .small()
                                                .cleanable(true)
                                                .into_any_element()
                                        } else {
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .child("Search by title or project folder...")
                                                .into_any_element()
                                        },
                                    )),
                            )
                            .child(
                                div().h_flex().child(
                                    pill_group(cx).font_features(tabular_nums()).children(
                                        filter_pills.into_iter().enumerate().map(
                                            |(idx, (kind, label, show_icon))| {
                                                let active = current_filter == kind;
                                                div()
                                                    .id(("history-filter", idx))
                                                    .h_flex()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .h(px(30.))
                                                    .px_3()
                                                    .rounded_full()
                                                    .cursor_pointer()
                                                    .text_xs()
                                                    .bg(if active {
                                                        theme.secondary
                                                    } else {
                                                        theme.tab_bar
                                                    })
                                                    .border_1()
                                                    .border_color(if active {
                                                        theme.input
                                                    } else {
                                                        theme.tab_bar
                                                    })
                                                    .text_color(if active {
                                                        theme.foreground
                                                    } else {
                                                        theme.secondary_foreground
                                                    })
                                                    .when(active, |el| el.font_semibold())
                                                    .hover(|s| s.bg(theme.list_hover))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.filter = kind;
                                                        cx.notify();
                                                    }))
                                                    .when(show_icon, |el| {
                                                        el.child(
                                                            Icon::new(AssetIcon::MessageSquare)
                                                                .size(px(13.)),
                                                        )
                                                    })
                                                    .child(label)
                                            },
                                        ),
                                    ),
                                ),
                            )
                            .when(grouped.is_empty(), |el| {
                                el.child(
                                    div()
                                        .p_6()
                                        .rounded(px(12.))
                                        .bg(theme.sidebar)
                                        .border_1()
                                        .border_color(theme.border)
                                        .child(empty_state(
                                            "No conversations yet",
                                            "Start a chat in Studio and your sessions will appear here.",
                                            cx,
                                        )),
                                )
                            })
                            .children(grouped.into_iter().enumerate().map(
                                |(g_idx, (workspace, items))| {
                                    let collapsed = self.collapsed_groups.contains(&workspace);
                                    let ws_toggle = workspace.clone();
                                    let count = items.len();
                                    let folder_label = workspace
                                        .rsplit(['/', '\\'])
                                        .next()
                                        .filter(|s| !s.is_empty())
                                        .unwrap_or("No Folder")
                                        .to_string();

                                    div()
                                        .v_flex()
                                        .gap_2()
                                        .child(
                                            div()
                                                .id(("history-group", g_idx))
                                                .h_flex()
                                                .items_center()
                                                .gap_1p5()
                                                .px_1()
                                                .py_1()
                                                .cursor_pointer()
                                                .font_features(tabular_nums())
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.toggle_group(&ws_toggle);
                                                    cx.notify();
                                                }))
                                                .child(
                                                    Icon::new(if collapsed {
                                                        IconName::ChevronRight
                                                    } else {
                                                        IconName::ChevronDown
                                                    })
                                                    .size(px(13.))
                                                    .text_color(theme.muted_foreground),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_semibold()
                                                        .text_color(theme.foreground)
                                                        .child(workspace.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(theme.muted_foreground)
                                                        .child(format!("({count})")),
                                                ),
                                        )
                                        .when(!collapsed, |el| {
                                            el.children(items.into_iter().enumerate().map(
                                                |(r_idx, item)| {
                                                    let open_id = item.id.clone();
                                                    let del_id = item.id.clone();
                                                    let row_folder =
                                                        if item.workspace == "Global Workspace" {
                                                            "No Folder".to_string()
                                                        } else {
                                                            folder_label.clone()
                                                        };
                                                    div()
                                                        .id(("history-row", g_idx * 1000 + r_idx))
                                                        .h_flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .gap_3()
                                                        .p_3()
                                                        .rounded(px(10.))
                                                        .bg(theme.sidebar)
                                                        .border_1()
                                                        .border_color(theme.border)
                                                        .cursor_pointer()
                                                        .hover(|s| s.bg(theme.list_hover))
                                                        .on_click(cx.listener(
                                                            move |_, _, _, cx| {
                                                                cx.emit(
                                                                    HistoryPanelEvent::OpenSession(
                                                                        open_id.clone(),
                                                                    ),
                                                                );
                                                            },
                                                        ))
                                                        .child(
                                                            div()
                                                                .h_flex()
                                                                .items_center()
                                                                .gap_3()
                                                                .min_w_0()
                                                                .child(
                                                                    div()
                                                                        .flex()
                                                                        .items_center()
                                                                        .justify_center()
                                                                        .w(px(36.))
                                                                        .h(px(36.))
                                                                        .flex_shrink_0()
                                                                        .rounded(px(8.))
                                                                        .bg(theme.background)
                                                                        .border_1()
                                                                        .border_color(theme.border)
                                                                        .child(
                                                                            Icon::new(
                                                                                AssetIcon::MessageSquare,
                                                                            )
                                                                            .size(px(15.))
                                                                            .text_color(
                                                                                theme.secondary_foreground,
                                                                            ),
                                                                        ),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .v_flex()
                                                                        .gap_0p5()
                                                                        .min_w_0()
                                                                        .child(
                                                                            div()
                                                                                .text_sm()
                                                                                .font_semibold()
                                                                                .text_color(
                                                                                    theme.foreground,
                                                                                )
                                                                                .truncate()
                                                                                .child(item.title),
                                                                        )
                                                                        .child(
                                                                            div()
                                                                                .h_flex()
                                                                                .items_center()
                                                                                .gap_1p5()
                                                                                .text_xs()
                                                                                .text_color(
                                                                                    theme.muted_foreground,
                                                                                )
                                                                                .child(
                                                                                    Icon::new(
                                                                                        AssetIcon::Folder,
                                                                                    )
                                                                                    .size(px(12.)),
                                                                                )
                                                                                .child(row_folder),
                                                                        ),
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .h_flex()
                                                                .items_center()
                                                                .gap_1p5()
                                                                .flex_shrink_0()
                                                                .font_features(tabular_nums())
                                                                .child(pill_badge(
                                                                    format!(
                                                                        "{} msgs",
                                                                        item.message_count
                                                                    ),
                                                                    cx,
                                                                ))
                                                                .child(
                                                                    Button::new((
                                                                        "hist-edit",
                                                                        g_idx * 1000 + r_idx,
                                                                    ))
                                                                    .xsmall()
                                                                    .ghost()
                                                                    .icon(
                                                                        Icon::new(AssetIcon::Pencil)
                                                                            .size(px(13.)),
                                                                    )
                                                                    .tooltip("Rename"),
                                                                )
                                                                .child(
                                                                    Button::new((
                                                                        "hist-fork",
                                                                        g_idx * 1000 + r_idx,
                                                                    ))
                                                                    .xsmall()
                                                                    .ghost()
                                                                    .icon(
                                                                        Icon::new(
                                                                            AssetIcon::GitFork,
                                                                        )
                                                                        .size(px(13.)),
                                                                    )
                                                                    .tooltip("Fork"),
                                                                )
                                                                .child(
                                                                    Button::new((
                                                                        "hist-del",
                                                                        g_idx * 1000 + r_idx,
                                                                    ))
                                                                    .xsmall()
                                                                    .ghost()
                                                                    .icon(
                                                                        Icon::new(AssetIcon::Trash)
                                                                            .size(px(13.)),
                                                                    )
                                                                    .tooltip("Delete")
                                                                    .on_click(cx.listener(
                                                                        move |this, _, _, cx| {
                                                                            this.delete_session(
                                                                                &del_id,
                                                                            );
                                                                            cx.notify();
                                                                        },
                                                                    )),
                                                                ),
                                                        )
                                                },
                                            ))
                                        })
                                },
                            )),
                    ),
            )
    }
}
