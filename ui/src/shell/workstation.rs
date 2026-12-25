use crate::components::{
    aetheria_emblem, kv_row, modal_backdrop, popup_card, popup_header, primary_pill_button,
};
use crate::engine_bridge::EngineClient;
use crate::engine_stub::EngineStub;
use crate::panels::chat::{ChatPanel, ChatPanelEvent};
use crate::panels::history::{HistoryPanel, HistoryPanelEvent};
use crate::panels::settings::{SettingsPanel, SettingsPanelEvent};
use crate::panels::studio::{StudioPanel, StudioPanelEvent, StudioPanelKind};
use crate::panels::workspace::WorkspaceExplorerPanel;
use crate::shell::menu::{ShortcutEntry, default_shortcuts};
use crate::shell::{
    ActivityView, AppRoute, AppShell, ShellStatusState, render_activity_bar, render_status_bar,
};
use crate::theme::{ThemeMode, apply_aetheria_theme, tabular_nums};
use crate::ui_state::UiState;
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::button::{Button, ButtonRounded, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, WindowControlArea, actions, div, px,
};
use std::sync::Arc;
use std::time::Duration;

actions!(
    aetheria_ui,
    [
        ToggleExplorer,
        ToggleChat,
        ToggleTimeline,
        ToggleSettings,
        ToggleTheme,
        DismissOverlays,
        OpenAbout,
        OpenShortcuts
    ]
);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuickSearchTab {
    Files,
    #[default]
    Sessions,
}

pub struct WorkstationShell {
    pub ui: UiState,
    pub shell: AppShell,
    pub engine: Arc<dyn EngineClient>,
    pub explorer: Entity<WorkspaceExplorerPanel>,
    pub studio: Entity<StudioPanel>,
    pub chat: Entity<ChatPanel>,
    pub history: Entity<HistoryPanel>,
    pub settings: Entity<SettingsPanel>,
    pub settings_open: bool,
    pub quick_search_open: bool,
    pub quick_search_tab: QuickSearchTab,
    pub quick_search_query: String,
    quick_search_input: Entity<InputState>,
    pub notice_message: Option<String>,
    pub shortcuts: Vec<ShortcutEntry>,
    pub focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl WorkstationShell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::with_engine(Arc::new(EngineStub::new()), window, cx)
    }

    pub fn with_engine(
        engine: Arc<dyn EngineClient>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let exp_engine = engine.clone();
        let chat_engine = engine.clone();
        let hist_engine = engine.clone();
        let set_engine = engine.clone();
        let rx = engine.subscribe_events();
        let studio = cx.new(|cx| {
            let mut s = StudioPanel::new();
            s.refresh_viewport_models_async(cx);
            s
        });
        let chat = cx.new(|cx| ChatPanel::with_composer(chat_engine.clone(), window, cx));
        let history = cx.new(|cx| HistoryPanel::with_search(hist_engine.clone(), window, cx));
        let settings = cx.new(|cx| SettingsPanel::with_inputs(set_engine.clone(), window, cx));
        let chat_weak = chat.downgrade();
        let studio_weak = studio.downgrade();

        let quick_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Search chat sessions (Ctrl+K)...")
        });
        let sub_qs = cx.subscribe_in(
            &quick_search_input,
            window,
            |this, state, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.quick_search_query = state.read(cx).value().to_string();
                    cx.notify();
                }
            },
        );
        let sub_chat = cx.subscribe(&chat, |this, _, event: &ChatPanelEvent, cx| match event {
            ChatPanelEvent::RequestClosePanel => {
                this.set_chat_open(false, cx);
            }
            ChatPanelEvent::OpenSearchSessions => {
                this.quick_search_tab = QuickSearchTab::Sessions;
                this.quick_search_open = true;
                this.history.update(cx, |h, cx| {
                    h.refresh_async(cx);
                });
                cx.notify();
            }
        });
        let sub_studio =
            cx.subscribe(&studio, |this, _, event: &StudioPanelEvent, cx| match event {
                StudioPanelEvent::RequestOpenChat => {
                    this.set_chat_open(true, cx);
                }
            });
        let sub_history = cx.subscribe(&history, |this, _, event: &HistoryPanelEvent, cx| {
            let HistoryPanelEvent::OpenSession(sid) = event;
            this.chat.update(cx, |c, cx| {
                c.load_session_messages_async(sid.clone(), true, cx);
                cx.notify();
            });
            this.select_route(AppRoute::Studio, cx);
            this.set_chat_open(true, cx);
        });
        let sub_settings = cx.subscribe(&settings, |this, _, event: &SettingsPanelEvent, cx| {
            let SettingsPanelEvent::ProviderUpdated = event;
            this.chat.update(cx, |c, cx| {
                c.refresh_models_async(cx);
            });
        });

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                let mut batch = Vec::new();
                while let Ok(ev) = rx.try_recv() {
                    batch.push(ev);
                }
                if batch.is_empty() {
                    if this.upgrade().is_none() {
                        break;
                    }
                    continue;
                }
                let mut turn_finished = false;
                let updated = chat_weak.update(cx, |panel, cx| {
                    let was_streaming = panel.state.streaming;
                    for ev in &batch {
                        panel.apply_engine_event(ev);
                    }
                    if was_streaming && !panel.state.streaming {
                        turn_finished = true;
                        if let Some(sid) = panel.state.session_id.clone() {
                            if sid != "default" {
                                panel.load_session_messages_async(sid, false, cx);
                            }
                        }
                    }
                    cx.notify();
                });
                if turn_finished {
                    let _ = studio_weak.update(cx, |panel, cx| {
                        panel.refresh_viewport_models_async(cx);
                    });
                }
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();

        Self {
            ui: UiState::default(),
            shell: AppShell::default(),
            engine,
            explorer: cx
                .new(|cx| WorkspaceExplorerPanel::with_inputs(exp_engine.clone(), window, cx)),
            studio,
            chat,
            history,
            settings,
            settings_open: false,
            quick_search_open: false,
            quick_search_tab: QuickSearchTab::Sessions,
            quick_search_query: String::new(),
            quick_search_input,
            notice_message: None,
            shortcuts: default_shortcuts(),
            focus_handle: cx.focus_handle(),
            _subscriptions: vec![sub_chat, sub_studio, sub_history, sub_settings, sub_qs],
        }
    }

    pub fn set_chat_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.shell.layout.right_open = open;
        self.studio.update(cx, |s, cx| {
            s.set_chat_open(open);
            cx.notify();
        });
        cx.notify();
    }

    pub fn toggle_chat(&mut self, cx: &mut Context<Self>) {
        let next = !self.shell.layout.right_open;
        self.set_chat_open(next, cx);
    }

    pub fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.ui.theme_mode = self.ui.theme_mode.toggled();
        apply_aetheria_theme(self.ui.theme_mode, cx);
        self.notice_message = Some(format!("Theme: {}", self.ui.theme_mode.label()));
        cx.notify();
    }

    pub fn toggle_settings(&mut self, cx: &mut Context<Self>) {
        self.settings_open = !self.settings_open;
        self.shell.active_route = if self.settings_open {
            AppRoute::Settings
        } else {
            AppRoute::Studio
        };
        self.shell.menu_bar.dismiss();
        cx.notify();
    }

    pub fn select_route(&mut self, route: AppRoute, cx: &mut Context<Self>) {
        self.shell.active_route = route;
        self.settings_open = route == AppRoute::Settings;
        if route == AppRoute::History {
            self.history.update(cx, |h, cx| {
                h.refresh();
                cx.notify();
            });
        }
        self.shell.menu_bar.dismiss();
        cx.notify();
    }

    pub fn open_studio_panel(&mut self, kind: StudioPanelKind, cx: &mut Context<Self>) {
        self.settings_open = false;
        self.shell.active_route = AppRoute::Studio;
        self.studio.update(cx, |panel, cx| {
            panel.set_active_panel(kind);
            cx.notify();
        });
        self.shell.menu_bar.dismiss();
        cx.notify();
    }

    fn render_title_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let is_dark = self.ui.theme_mode == ThemeMode::Dark;
        let theme_icon = if is_dark {
            AssetIcon::Sun
        } else {
            AssetIcon::Moon
        };
        let is_fullscreen = window.is_fullscreen();
        let max_icon = if is_fullscreen || window.is_maximized() {
            IconName::WindowRestore
        } else {
            IconName::WindowMaximize
        };
        let left_open = self.shell.layout.left_open;
        let right_open = self.shell.layout.right_open;
        let bottom_open = self.shell.layout.bottom_open;
        let entity_file = cx.entity();
        let entity_edit = cx.entity();
        let entity_view = cx.entity();
        let entity_comp = cx.entity();
        let entity_help = cx.entity();

        div()
            .id("aetheria-title-bar")
            .h_flex()
            .w_full()
            .h(px(40.))
            .pl_3()
            .flex_shrink_0()
            .items_center()
            .bg(theme.title_bar)
            .border_b_1()
            .border_color(theme.title_bar_border)
            .child(
                div()
                    .h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_2()
                            .child(aetheria_emblem(22., cx))
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(theme.foreground)
                                    .child("Aetheria"),
                            ),
                    )
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_1()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                Button::new("menu-file")
                                    .label(rust_i18n::t!("menu.file").to_string())
                                    .ghost()
                                    .small()
                                    .dropdown_menu(move |menu, _, _| {
                                        let e_new = entity_file.clone();
                                        let e_open = entity_file.clone();
                                        let e_quick = entity_file.clone();
                                        let e_close = entity_file.clone();
                                        let e_pref = entity_file.clone();
                                        menu.item(
                                            PopupMenuItem::new("New Session")
                                                .icon(Icon::new(AssetIcon::MessageSquarePlus))
                                                .on_click(move |_, _, cx| {
                                                    e_new.update(cx, |s, cx| {
                                                        s.chat.update(cx, |c, cx| {
                                                            c.clear_messages();
                                                            cx.notify();
                                                        });
                                                        s.select_route(AppRoute::Studio, cx);
                                                        s.set_chat_open(true, cx);
                                                    });
                                                }),
                                        )
                                        .item(
                                            PopupMenuItem::new("Open Folder...")
                                                .icon(Icon::new(IconName::FolderOpen))
                                                .on_click(move |_, _, cx| {
                                                    let rx = cx.prompt_for_paths(
                                                        gpui_kit::PathPromptOptions {
                                                            files: false,
                                                            directories: true,
                                                            multiple: false,
                                                            prompt: Some(
                                                                "Open Workspace Folder".into(),
                                                            ),
                                                        },
                                                    );
                                                    let target = e_open.clone();
                                                    cx.spawn(async move |cx| {
                                                        if let Ok(Ok(Some(paths))) = rx.await {
                                                            if let Some(p) =
                                                                paths.into_iter().next()
                                                            {
                                                                let folder = p
                                                                    .to_string_lossy()
                                                                    .to_string();
                                                                let _ = target.update(cx, |s, cx| {
                                                                    let _ = s.explorer.update(
                                                                        cx,
                                                                        |exp, cx| {
                                                                            let res = exp
                                                                                .open_folder(
                                                                                    &folder,
                                                                                );
                                                                            cx.notify();
                                                                            res
                                                                        },
                                                                    );
                                                                    s.studio.update(cx, |st, cx| {
                                                                        st.set_workspace_root(
                                                                            Some(folder.clone()),
                                                                            cx,
                                                                        );
                                                                    });
                                                                    s.select_route(
                                                                        AppRoute::Studio,
                                                                        cx,
                                                                    );
                                                                    s.shell.layout.left_open = true;
                                                                    cx.notify();
                                                                });
                                                            }
                                                        }
                                                    })
                                                    .detach();
                                                }),
                                        )
                                        .item(
                                            PopupMenuItem::new("Quick Open File...")
                                                .icon(Icon::new(AssetIcon::FileSearch))
                                                .on_click(move |_, _, cx| {
                                                    e_quick.update(cx, |s, cx| {
                                                        s.quick_search_tab = QuickSearchTab::Files;
                                                        s.quick_search_open = true;
                                                        cx.notify();
                                                    });
                                                }),
                                        )
                                        .separator()
                                        .item(
                                            PopupMenuItem::new("Close Folder")
                                                .icon(Icon::new(AssetIcon::FolderX))
                                                .on_click(move |_, _, cx| {
                                                    e_close.update(cx, |s, cx| {
                                                        s.explorer.update(cx, |exp, cx| {
                                                            exp.state.root_path = None;
                                                            exp.state.tree.clear();
                                                            exp.selected_path = None;
                                                            exp.status_message = None;
                                                            cx.notify();
                                                        });
                                                        s.studio.update(cx, |st, cx| {
                                                            st.viewport.workspace_root = None;
                                                            st.viewport.models.clear();
                                                            st.viewport.selected_model_path = None;
                                                            st.viewport.parts.clear();
                                                            st.viewport.last_model_name = None;
                                                            st.viewport.triangle_count = 0;
                                                            st.viewport.vertex_count = 0;
                                                            if let Some(prev) =
                                                                st.viewport.frame_image.take()
                                                            {
                                                                prev.remove_asset(cx);
                                                            }
                                                            st.outliner.nodes.clear();
                                                            cx.notify();
                                                        });
                                                        cx.notify();
                                                    });
                                                }),
                                        )
                                        .separator()
                                        .item(
                                            PopupMenuItem::new("Preferences / Settings")
                                                .icon(Icon::new(IconName::Settings))
                                                .on_click(move |_, _, cx| {
                                                    e_pref.update(cx, |s, cx| {
                                                        s.select_route(AppRoute::Settings, cx)
                                                    });
                                                }),
                                        )
                                        .item(
                                            PopupMenuItem::new("Exit Window")
                                                .icon(Icon::new(AssetIcon::LogOut))
                                                .on_click(move |_, _, cx| {
                                                    cx.quit();
                                                }),
                                        )
                                    }),
                            )
                            .child(
                                Button::new("menu-edit")
                                    .label(rust_i18n::t!("menu.edit").to_string())
                                    .ghost()
                                    .small()
                                    .dropdown_menu(move |menu, _, _| {
                                        let e1 = entity_edit.clone();
                                        menu.item(
                                            PopupMenuItem::new("Dismiss Overlays").on_click(
                                                move |_, _, cx| {
                                                    e1.update(cx, |s, cx| {
                                                        s.shell.dismiss_overlays();
                                                        s.notice_message = None;
                                                        cx.notify();
                                                    });
                                                },
                                            ),
                                        )
                                    }),
                            )
                            .child(
                                Button::new("menu-view")
                                    .label(rust_i18n::t!("menu.view").to_string())
                                    .ghost()
                                    .small()
                                    .dropdown_menu(move |menu, _, _| {
                                        let e1 = entity_view.clone();
                                        let e2 = entity_view.clone();
                                        let e3 = entity_view.clone();
                                        let e4 = entity_view.clone();
                                        menu.item(
                                            PopupMenuItem::new("Explorer Panel")
                                                .checked(left_open)
                                                .on_click(move |_, _, cx| {
                                                    e1.update(cx, |s, cx| {
                                                        s.shell.toggle_explorer();
                                                        cx.notify();
                                                    });
                                                }),
                                        )
                                        .item(
                                            PopupMenuItem::new("Chat Panel")
                                                .checked(right_open)
                                                .on_click(move |_, _, cx| {
                                                    e2.update(cx, |s, cx| {
                                                        s.toggle_chat(cx);
                                                    });
                                                }),
                                        )
                                        .item(
                                            PopupMenuItem::new("Timeline Drawer")
                                                .checked(bottom_open)
                                                .on_click(move |_, _, cx| {
                                                    e3.update(cx, |s, cx| {
                                                        s.shell.toggle_timeline();
                                                        cx.notify();
                                                    });
                                                }),
                                        )
                                        .separator()
                                        .item(
                                            PopupMenuItem::new(if is_dark {
                                                "Switch to Light Theme"
                                            } else {
                                                "Switch to Dark Theme"
                                            })
                                            .icon(Icon::new(theme_icon))
                                            .on_click(move |_, _, cx| {
                                                e4.update(cx, |s, cx| s.toggle_theme(cx));
                                            }),
                                        )
                                    }),
                            )
                            .child(
                                Button::new("menu-composition")
                                    .label(rust_i18n::t!("menu.composition").to_string())
                                    .ghost()
                                    .small()
                                    .dropdown_menu(move |menu, _, _| {
                                        let e1 = entity_comp.clone();
                                        let e2 = entity_comp.clone();
                                        let e3 = entity_comp.clone();
                                        let e4 = entity_comp.clone();
                                        let e5 = entity_comp.clone();
                                        menu.item(PopupMenuItem::new("Outliner").on_click(
                                            move |_, _, cx| {
                                                e1.update(cx, |s, cx| {
                                                    s.open_studio_panel(
                                                        StudioPanelKind::Outliner,
                                                        cx,
                                                    )
                                                });
                                            },
                                        ))
                                        .item(PopupMenuItem::new("Shader Editor").on_click(
                                            move |_, _, cx| {
                                                e2.update(cx, |s, cx| {
                                                    s.open_studio_panel(
                                                        StudioPanelKind::ShaderEditor,
                                                        cx,
                                                    )
                                                });
                                            },
                                        ))
                                        .item(PopupMenuItem::new("Geometry Nodes").on_click(
                                            move |_, _, cx| {
                                                e3.update(cx, |s, cx| {
                                                    s.open_studio_panel(
                                                        StudioPanelKind::GeoNodes,
                                                        cx,
                                                    )
                                                });
                                            },
                                        ))
                                        .item(PopupMenuItem::new("Physics").on_click(
                                            move |_, _, cx| {
                                                e4.update(cx, |s, cx| {
                                                    s.open_studio_panel(
                                                        StudioPanelKind::Physics,
                                                        cx,
                                                    )
                                                });
                                            },
                                        ))
                                        .item(PopupMenuItem::new("Render Queue").on_click(
                                            move |_, _, cx| {
                                                e5.update(cx, |s, cx| {
                                                    s.select_route(AppRoute::Render, cx)
                                                });
                                            },
                                        ))
                                    }),
                            )
                            .child(
                                Button::new("menu-help")
                                    .label(rust_i18n::t!("menu.help").to_string())
                                    .ghost()
                                    .small()
                                    .dropdown_menu(move |menu, _, _| {
                                        let e1 = entity_help.clone();
                                        let e2 = entity_help.clone();
                                        menu.item(
                                            PopupMenuItem::new("Keyboard Shortcuts")
                                                .icon(Icon::new(AssetIcon::Keyboard))
                                                .on_click(move |_, _, cx| {
                                                    e1.update(cx, |s, cx| {
                                                        s.shell.dismiss_overlays();
                                                        s.shell.shortcuts_open = true;
                                                        cx.notify();
                                                    });
                                                }),
                                        )
                                        .item(
                                            PopupMenuItem::new("About Aetheria")
                                                .icon(Icon::new(AssetIcon::Info))
                                                .on_click(move |_, _, cx| {
                                                    e2.update(cx, |s, cx| {
                                                        s.shell.dismiss_overlays();
                                                        s.shell.about_open = true;
                                                        cx.notify();
                                                    });
                                                }),
                                        )
                                    }),
                            ),
                    ),
            )
            .child(
                div()
                    .id("title-drag-region")
                    .flex_1()
                    .h_full()
                    .min_w(px(24.))
                    .when(!is_fullscreen, |d| {
                        d.window_control_area(WindowControlArea::Drag)
                    }),
            )
            .child(
                div()
                    .h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .pr_2()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        Button::new("tb-theme")
                            .icon(Icon::new(theme_icon).size(px(14.)))
                            .secondary()
                            .w(px(28.))
                            .h(px(28.))
                            .rounded(ButtonRounded::Size(px(999.)))
                            .tooltip("Toggle Light / Dark Theme")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_theme(cx);
                            })),
                    )
                    .child(
                        Button::new("tb-settings")
                            .icon(Icon::new(IconName::Settings).size(px(14.)))
                            .when(self.settings_open, |b| b.primary())
                            .when(!self.settings_open, |b| b.secondary())
                            .w(px(28.))
                            .h(px(28.))
                            .rounded(ButtonRounded::Size(px(999.)))
                            .tooltip("Settings (Ctrl+,)")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_settings(cx);
                            })),
                    )
                    .child(div().w(px(1.)).h(px(16.)).ml_1().bg(theme.border)),
            )
            .child(
                div()
                    .h_flex()
                    .flex_shrink_0()
                    .h_full()
                    .items_center()
                    .child(
                        div()
                            .id("win-ctrl-min")
                            .w(px(40.))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(theme.secondary_foreground)
                            .hover(|s| {
                                s.bg(theme.secondary_hover).text_color(theme.foreground)
                            })
                            .active(|s| s.bg(theme.secondary_active))
                            .when(!is_fullscreen, |d| {
                                d.window_control_area(WindowControlArea::Min)
                            })
                            .on_click(|_, window, _| {
                                if window.is_fullscreen() {
                                    window.toggle_fullscreen();
                                }
                                window.minimize_window();
                            })
                            .child(Icon::new(IconName::WindowMinimize).small()),
                    )
                    .child(
                        div()
                            .id("win-ctrl-max")
                            .w(px(40.))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(theme.secondary_foreground)
                            .hover(|s| {
                                s.bg(theme.secondary_hover).text_color(theme.foreground)
                            })
                            .active(|s| s.bg(theme.secondary_active))
                            .when(!is_fullscreen, |d| {
                                d.window_control_area(WindowControlArea::Max)
                            })
                            .on_click(|_, window, _| {
                                if window.is_fullscreen() {
                                    window.toggle_fullscreen();
                                } else {
                                    window.zoom_window();
                                }
                            })
                            .child(Icon::new(max_icon).small()),
                    )
                    .child(
                        div()
                            .id("win-ctrl-close")
                            .w(px(40.))
                            .h_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(theme.secondary_foreground)
                            .hover(|s| {
                                s.bg(theme.danger).text_color(theme.danger_foreground)
                            })
                            .active(|s| {
                                s.bg(theme.danger_active)
                                    .text_color(theme.danger_foreground)
                            })
                            .when(!is_fullscreen, |d| {
                                d.window_control_area(WindowControlArea::Close)
                            })
                            .on_click(|_, window, _| {
                                window.remove_window();
                            })
                            .child(Icon::new(IconName::WindowClose).small()),
                    ),
            )
    }

}

impl Render for WorkstationShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let health = self.engine.health();
        let active_route = self.shell.active_route;
        let active_activity = self.shell.activity_view;
        let left_open = self.shell.layout.left_open;
        let right_open = self.shell.layout.right_open;
        let bottom_open = self.shell.layout.bottom_open;
        let about_open = self.shell.about_open;
        let shortcuts_open = self.shell.shortcuts_open;

        let studio_read = self.studio.read(cx);
        let active_studio_label = studio_read.state.active_panel.label();
        let timeline_frame = studio_read.timeline.current_frame;
        let timeline_end = studio_read.timeline.end_frame;
        let timeline_fps = studio_read.timeline.fps;
        let scene_count = studio_read.outliner.nodes.len();

        let ws_label = self
            .explorer
            .read(cx)
            .state
            .root_path
            .as_deref()
            .and_then(|p| p.rsplit(['/', '\\']).next())
            .filter(|s| !s.is_empty())
            .unwrap_or("No Folder")
            .to_string();

        let status_state = ShellStatusState {
            workspace_label: ws_label.into(),
            engine_connected: health.connected,
            engine_status_label: if health.connected {
                "Online".into()
            } else {
                "Offline".into()
            },
            timeline_frame,
            timeline_end,
            timeline_fps,
            timeline_open: bottom_open,
            active_panel_label: active_studio_label.into(),
        };

        let main_body = match active_route {
            AppRoute::Settings => self.settings.clone().into_any_element(),
            AppRoute::History => self.history.clone().into_any_element(),
            AppRoute::Assets => self.studio.read(cx).render_assets_only(cx).into_any_element(),
            AppRoute::Render => self
                .studio
                .update(cx, |s, cx| s.render_render_queue_only(cx).into_any_element()),
            AppRoute::Studio => {
                let mut split = h_resizable("workstation-split");
                if left_open {
                    let left_content = match active_activity {
                        ActivityView::Outliner => {
                            let studio_ref = self.studio.read(cx);
                            let nodes = studio_ref.outliner.nodes.clone();
                            let selected_id = studio_ref.outliner.selected_id.clone();
                            let count = nodes.len();
                            let studio_entity = self.studio.clone();
                            div()
                                .v_flex()
                                .size_full()
                                .min_w_0()
                                .bg(theme.sidebar)
                                .border_r_1()
                                .border_color(theme.sidebar_border)
                                .child(crate::components::panel_header(
                                    "Outliner",
                                    Some(format!("{count} items")),
                                    Vec::new(),
                                    cx,
                                ))
                                .child(
                                    div()
                                        .id("left-outliner-scroll")
                                        .v_flex()
                                        .flex_1()
                                        .min_h_0()
                                        .overflow_y_scrollbar()
                                        .p_2()
                                        .gap_1()
                                        .when(nodes.is_empty(), |el| {
                                            el.child(crate::components::empty_state(
                                                "No scene objects",
                                                "Load a model or generate one with the Agent.",
                                                cx,
                                            ))
                                        })
                                        .children(nodes.into_iter().enumerate().map(|(idx, node)| {
                                            let is_selected =
                                                selected_id.as_deref() == Some(node.id.as_str());
                                            let select_id = node.id.clone();
                                            let toggle_id = node.id.clone();
                                            let visible = node.visible;
                                            let studio_sel = studio_entity.clone();
                                            let studio_vis = studio_entity.clone();
                                            div()
                                                .h_flex()
                                                .w_full()
                                                .items_center()
                                                .gap_1()
                                                .px_1()
                                                .h(px(28.))
                                                .rounded(px(6.))
                                                .when(is_selected, |el| el.bg(theme.list_active))
                                                .hover(|s| s.bg(theme.list_hover))
                                                .child(
                                                    gpui_kit::base::Button::new((
                                                        "left-outliner-node",
                                                        idx,
                                                    ))
                                                    .h_flex()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .px_1()
                                                    .h_full()
                                                    .cursor_pointer()
                                                    .text_xs()
                                                    .text_color(if visible {
                                                        theme.foreground
                                                    } else {
                                                        theme.muted_foreground
                                                    })
                                                    .when(is_selected, |el| el.font_semibold())
                                                    .on_click(move |_, _, cx| {
                                                        studio_sel.update(cx, |s, cx| {
                                                            s.outliner.selected_id =
                                                                Some(select_id.clone());
                                                            cx.notify();
                                                        });
                                                    })
                                                    .child(
                                                        Icon::new(AssetIcon::Layers)
                                                            .size(px(12.))
                                                            .text_color(theme.muted_foreground),
                                                    )
                                                    .child(div().truncate().child(node.name)),
                                                )
                                                .child(
                                                    gpui_kit::base::Button::new((
                                                        "left-outliner-eye",
                                                        idx,
                                                    ))
                                                    .h_flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .w(px(22.))
                                                    .h(px(22.))
                                                    .rounded(px(4.))
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(theme.secondary))
                                                    .on_click(move |_, _, cx| {
                                                        studio_vis.update(cx, |s, cx| {
                                                            if let Some(n) = s
                                                                .outliner
                                                                .nodes
                                                                .iter_mut()
                                                                .find(|n| n.id == toggle_id)
                                                            {
                                                                n.visible = !n.visible;
                                                            }
                                                            s.request_viewport_render_async(cx);
                                                        });
                                                    })
                                                    .child(
                                                        Icon::new(if visible {
                                                            AssetIcon::Eye
                                                        } else {
                                                            AssetIcon::EyeOff
                                                        })
                                                        .size(px(12.))
                                                        .text_color(if visible {
                                                            theme.foreground
                                                        } else {
                                                            theme.muted_foreground
                                                        }),
                                                    ),
                                                )
                                        })),
                                )
                                .into_any_element()
                        }
                        ActivityView::Assets => {
                            let studio_ref = self.studio.read(cx);
                            let assets = studio_ref.asset_browser.assets.clone();
                            let active_path = studio_ref.viewport.selected_model_path.clone();
                            let count = assets.len();
                            let studio_refresh = self.studio.clone();
                            let studio_entity = self.studio.clone();
                            let refresh_btn = gpui_kit::base::Button::new("left-assets-refresh")
                                .h_flex()
                                .items_center()
                                .justify_center()
                                .w(px(24.))
                                .h(px(24.))
                                .rounded(px(6.))
                                .cursor_pointer()
                                .hover(|s| s.bg(theme.list_hover))
                                .child(
                                    Icon::new(AssetIcon::RefreshCw)
                                        .size(px(13.))
                                        .text_color(theme.muted_foreground),
                                )
                                .on_click(move |_, _, cx| {
                                    studio_refresh.update(cx, |s, cx| {
                                        s.refresh_viewport_models_async(cx);
                                    });
                                })
                                .into_any_element();
                            div()
                                .v_flex()
                                .size_full()
                                .min_w_0()
                                .bg(theme.sidebar)
                                .border_r_1()
                                .border_color(theme.sidebar_border)
                                .child(crate::components::panel_header(
                                    "Assets",
                                    Some(format!("{count} item(s)")),
                                    vec![refresh_btn],
                                    cx,
                                ))
                                .child(
                                    div()
                                        .id("left-assets-scroll")
                                        .v_flex()
                                        .flex_1()
                                        .min_h_0()
                                        .overflow_y_scrollbar()
                                        .p_2()
                                        .gap_1()
                                        .when(assets.is_empty(), |el| {
                                            el.child(crate::components::empty_state(
                                                "No assets",
                                                "3D meshes, textures, shaders, and audio in your workspace appear here.",
                                                cx,
                                            ))
                                        })
                                        .children(assets.into_iter().enumerate().map(|(idx, asset)| {
                                            let is_active =
                                                active_path.as_deref() == Some(asset.path.as_str());
                                            let load_path = asset.path.clone();
                                            let studio_load = studio_entity.clone();
                                            gpui_kit::base::Button::new(("left-asset-item", idx))
                                                .h_flex()
                                                .w_full()
                                                .items_center()
                                                .justify_between()
                                                .px_2()
                                                .h(px(28.))
                                                .rounded(px(6.))
                                                .cursor_pointer()
                                                .text_xs()
                                                .text_color(theme.foreground)
                                                .when(is_active, |el| {
                                                    el.bg(theme.list_active).font_semibold()
                                                })
                                                .hover(|s| s.bg(theme.list_hover))
                                                .on_click(move |_, _, cx| {
                                                    studio_load.update(cx, |s, cx| {
                                                        s.select_viewport_model_async(
                                                            load_path.clone(),
                                                            cx,
                                                        );
                                                    });
                                                })
                                                .child(
                                                    div()
                                                        .h_flex()
                                                        .items_center()
                                                        .gap_1p5()
                                                        .min_w_0()
                                                        .child(
                                                            Icon::new(AssetIcon::LayoutGrid)
                                                                .size(px(12.))
                                                                .text_color(theme.muted_foreground),
                                                        )
                                                        .child(div().truncate().child(asset.name)),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(theme.muted_foreground)
                                                        .flex_shrink_0()
                                                        .child(asset.category),
                                                )
                                        })),
                                )
                                .into_any_element()
                        }
                        ActivityView::Properties => {
                            let studio_ref = self.studio.read(cx);
                            let res = format!(
                                "{}×{}",
                                studio_ref.preview.resolution[0],
                                studio_ref.preview.resolution[1]
                            );
                            let fps = format!("{} fps", studio_ref.timeline.fps);
                            let frame = format!(
                                "f{} / f{}",
                                studio_ref.timeline.current_frame,
                                studio_ref.timeline.end_frame
                            );
                            let model = studio_ref
                                .viewport
                                .last_model_name
                                .clone()
                                .unwrap_or_else(|| "None".to_string());
                            let profile = studio_ref.viewport.profile.clone();
                            let verts = studio_ref.viewport.vertex_count;
                            let tris = studio_ref.viewport.triangle_count;
                            let parts_count = studio_ref.outliner.nodes.len();
                            let selected_node = studio_ref
                                .outliner
                                .selected_id
                                .as_deref()
                                .and_then(|id| {
                                    studio_ref
                                        .outliner
                                        .nodes
                                        .iter()
                                        .find(|n| n.id == id)
                                        .cloned()
                                });
                            let panel_name = if studio_ref.state.active_panel
                                == StudioPanelKind::Outliner
                            {
                                "Viewport".to_string()
                            } else {
                                studio_ref.state.active_panel.label().to_string()
                            };
                            div()
                                .v_flex()
                                .size_full()
                                .min_w_0()
                                .bg(theme.sidebar)
                                .border_r_1()
                                .border_color(theme.sidebar_border)
                                .child(crate::components::panel_header(
                                    "Properties",
                                    Some(panel_name),
                                    Vec::new(),
                                    cx,
                                ))
                                .child(
                                    div()
                                        .id("left-properties-scroll")
                                        .v_flex()
                                        .flex_1()
                                        .min_h_0()
                                        .overflow_y_scrollbar()
                                        .p_3()
                                        .gap_3()
                                        .when_some(selected_node, |el, node| {
                                            el.child(
                                                crate::components::card_box(cx)
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_semibold()
                                                            .text_color(theme.foreground)
                                                            .child("Selected Object"),
                                                    )
                                                    .child(kv_row("Name", node.name, cx))
                                                    .child(kv_row("Type", node.kind, cx))
                                                    .child(kv_row(
                                                        "Visibility",
                                                        if node.visible {
                                                            "Visible".to_string()
                                                        } else {
                                                            "Hidden".to_string()
                                                        },
                                                        cx,
                                                    )),
                                            )
                                        })
                                        .child(
                                            crate::components::card_box(cx)
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_semibold()
                                                        .text_color(theme.foreground)
                                                        .child("Scene"),
                                                )
                                                .child(kv_row("Model", model, cx))
                                                .child(kv_row("Profile", profile, cx))
                                                .child(kv_row("Resolution", res, cx))
                                                .child(kv_row(
                                                    "Objects",
                                                    parts_count.to_string(),
                                                    cx,
                                                ))
                                                .when(verts > 0 || tris > 0, |el| {
                                                    el.child(kv_row(
                                                        "Geometry",
                                                        format!("{verts}v / {tris}t"),
                                                        cx,
                                                    ))
                                                }),
                                        )
                                        .child(
                                            crate::components::card_box(cx)
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_semibold()
                                                        .text_color(theme.foreground)
                                                        .child("Timeline"),
                                                )
                                                .child(kv_row("Frame", frame, cx))
                                                .child(kv_row("Rate", fps, cx)),
                                        ),
                                )
                                .into_any_element()
                        }
                    };
                    split = split.child(
                        resizable_panel()
                            .size(px(self.shell.layout.left_width_px))
                            .size_range(px(190.)..px(480.))
                            .child(left_content),
                    );
                }
                split = split.child(
                    resizable_panel().child(
                        div()
                            .v_flex()
                            .size_full()
                            .min_w_0()
                            .overflow_hidden()
                            .bg(theme.background)
                            .border_l_1()
                            .border_r_1()
                            .border_color(theme.border)
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .child(self.studio.clone()),
                            )
                            .when(bottom_open, |el| {
                                el.child(
                                    div()
                                        .v_flex()
                                        .h(px(140.))
                                        .flex_shrink_0()
                                        .border_t_1()
                                        .border_color(theme.border)
                                        .bg(theme.sidebar)
                                        .font_features(tabular_nums())
                                        .child(
                                            div()
                                                .h_flex()
                                                .h(px(32.))
                                                .px_3()
                                                .items_center()
                                                .justify_between()
                                                .border_b_1()
                                                .border_color(theme.border)
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_semibold()
                                                        .child(format!(
                                                            "Timeline  {timeline_frame} / {timeline_end}  ({timeline_fps} fps)"
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .h_flex()
                                                        .gap_1()
                                                        .child(
                                                            Button::new("tl-prev")
                                                                .xsmall()
                                                                .outline()
                                                                .icon(Icon::new(AssetIcon::SkipBack).size(px(12.)))
                                                                .on_click(cx.listener(|this, _, _, cx| {
                                                                    this.studio.update(cx, |s, cx| {
                                                                        s.step_timeline(-1);
                                                                        cx.notify();
                                                                    });
                                                                })),
                                                        )
                                                        .child(
                                                            Button::new("tl-next")
                                                                .xsmall()
                                                                .outline()
                                                                .icon(Icon::new(AssetIcon::SkipForward).size(px(12.)))
                                                                .on_click(cx.listener(|this, _, _, cx| {
                                                                    this.studio.update(cx, |s, cx| {
                                                                        s.step_timeline(1);
                                                                        cx.notify();
                                                                    });
                                                                })),
                                                        ),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_h_0()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .child("No keyframes on timeline"),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .h_flex()
                                    .w_full()
                                    .h(px(26.))
                                    .flex_shrink_0()
                                    .px_3()
                                    .items_center()
                                    .justify_between()
                                    .bg(theme.tab_bar)
                                    .border_t_1()
                                    .border_color(theme.border)
                                    .text_size(px(11.))
                                    .text_color(theme.secondary_foreground)
                                    .font_features(tabular_nums())
                                    .child(
                                        div()
                                            .h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(Icon::new(AssetIcon::Layers).size(px(12.)))
                                            .child(active_studio_label),
                                    )
                                    .child(
                                        div()
                                            .h_flex()
                                            .items_center()
                                            .gap_3()
                                            .child(format!(
                                                "Frame {timeline_frame} / {timeline_end}"
                                            ))
                                            .child(format!("{timeline_fps} fps"))
                                            .child(
                                                gpui_kit::base::Button::new("status-toggle-timeline")
                                                    .h_flex()
                                                    .items_center()
                                                    .gap_1()
                                                    .h(px(20.))
                                                    .px_2()
                                                    .rounded(px(4.))
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(theme.list_hover))
                                                    .text_color(theme.foreground)
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.shell.toggle_timeline();
                                                        cx.notify();
                                                    }))
                                                    .child(
                                                        Icon::new(if bottom_open {
                                                            AssetIcon::ChevronDown
                                                        } else {
                                                            AssetIcon::ChevronUp
                                                        })
                                                        .size(px(12.)),
                                                    )
                                                    .child("Timeline"),
                                            ),
                                    ),
                            ),
                    ),
                );
                if right_open {
                    split = split.child(
                        resizable_panel()
                            .size(px(self.shell.layout.right_width_px))
                            .size_range(px(280.)..px(640.))
                            .child(self.chat.clone()),
                    );
                }
                let entity_activity = cx.entity();
                let entity_act_set = cx.entity();
                div()
                    .flex()
                    .flex_row()
                    .items_stretch()
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .child(render_activity_bar(
                        active_activity,
                        left_open,
                        scene_count,
                        move |view, _, cx| {
                            entity_activity.update(cx, |s, cx| {
                                if s.shell.layout.left_open && s.shell.activity_view == view {
                                    s.shell.layout.left_open = false;
                                } else {
                                    s.shell.layout.left_open = true;
                                    s.shell.activity_view = view;
                                }
                                cx.notify();
                            });
                        },
                        move |_, cx| {
                            entity_act_set.update(cx, |s, cx| {
                                s.select_route(AppRoute::Settings, cx);
                            });
                        },
                        cx,
                    ))
                    .child(div().flex_1().h_full().min_w_0().min_h_0().child(split))
                    .into_any_element()
            }
        };

        let entity_route = cx.entity();

        div()
            .id("workstation-root")
            .key_context("WorkstationShell")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &ToggleExplorer, _, cx| {
                this.shell.toggle_explorer();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleChat, _, cx| {
                this.toggle_chat(cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleTimeline, _, cx| {
                this.shell.toggle_timeline();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleSettings, _, cx| {
                this.toggle_settings(cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleTheme, _, cx| {
                this.toggle_theme(cx);
            }))
            .on_action(cx.listener(|this, _: &DismissOverlays, _, cx| {
                this.shell.dismiss_overlays();
                this.notice_message = None;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &OpenAbout, _, cx| {
                this.shell.dismiss_overlays();
                this.shell.about_open = true;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &OpenShortcuts, _, cx| {
                this.shell.dismiss_overlays();
                this.shell.shortcuts_open = true;
                cx.notify();
            }))
            .relative()
            .v_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(self.render_title_bar(window, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_hidden()
                    .child(main_body),
            )
            .child(render_status_bar(
                active_route,
                &status_state,
                move |route, _, cx| {
                    entity_route.update(cx, |s, cx| {
                        s.select_route(route, cx);
                    });
                },
                cx,
            ))
            .when(self.quick_search_open, |el| {
                let q = self.quick_search_query.trim().to_ascii_lowercase();
                let tab = self.quick_search_tab;
                let sessions: Vec<(String, String)> = self
                    .history
                    .read(cx)
                    .sessions
                    .iter()
                    .filter(|s| q.is_empty() || s.title.to_ascii_lowercase().contains(&q))
                    .take(60)
                    .map(|s| (s.id.clone(), s.title.clone()))
                    .collect();
                let files: Vec<(String, String)> = self
                    .explorer
                    .read(cx)
                    .state
                    .tree
                    .iter()
                    .filter(|n| q.is_empty() || n.name.to_ascii_lowercase().contains(&q))
                    .take(60)
                    .map(|n| (n.path.clone(), n.name.clone()))
                    .collect();
                el.child(
                    modal_backdrop(cx).child(
                        div()
                            .v_flex()
                            .w(px(640.))
                            .h(px(460.))
                            .rounded(px(12.))
                            .bg(theme.popover)
                            .border_1()
                            .border_color(theme.border)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap_2()
                                    .h(px(44.))
                                    .px_3()
                                    .border_b_1()
                                    .border_color(theme.border)
                                    .child(
                                        Button::new("qs-tab-files")
                                            .label("Files")
                                            .ghost()
                                            .xsmall()
                                            .text_color(if tab == QuickSearchTab::Files {
                                                theme.foreground
                                            } else {
                                                theme.muted_foreground
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.quick_search_tab = QuickSearchTab::Files;
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("qs-tab-sessions")
                                            .label("Sessions")
                                            .ghost()
                                            .xsmall()
                                            .text_color(if tab == QuickSearchTab::Sessions {
                                                theme.foreground
                                            } else {
                                                theme.muted_foreground
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.quick_search_tab = QuickSearchTab::Sessions;
                                                this.history.update(cx, |h, cx| {
                                                    h.refresh_async(cx);
                                                });
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .h(px(30.))
                                            .px_2p5()
                                            .rounded(px(8.))
                                            .bg(theme.background)
                                            .border_1()
                                            .border_color(theme.input)
                                            .h_flex()
                                            .items_center()
                                            .child(
                                                Input::new(&self.quick_search_input)
                                                    .appearance(false)
                                                    .bordered(false)
                                                    .small(),
                                            ),
                                    )
                                    .child(
                                        Button::new("qs-close")
                                            .icon(Icon::new(IconName::Close).size(px(13.)))
                                            .ghost()
                                            .xsmall()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.quick_search_open = false;
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .id("qs-results-scroll")
                                    .v_flex()
                                    .flex_1()
                                    .min_h_0()
                                    .p_2()
                                    .gap_0p5()
                                    .overflow_y_scrollbar()
                                    .when(tab == QuickSearchTab::Sessions, |d| {
                                        d.children(sessions.into_iter().enumerate().map(
                                            |(idx, (sid, title))| {
                                                let title_click = title.clone();
                                                div()
                                                    .id(("qs-ses", idx))
                                                    .h_flex()
                                                    .items_center()
                                                    .gap_2()
                                                    .h(px(34.))
                                                    .px_2p5()
                                                    .rounded(px(6.))
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(theme.list_hover))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.quick_search_open = false;
                                                        this.chat.update(cx, |c, cx| {
                                                            c.load_session_messages_async(
                                                                sid.clone(),
                                                                true,
                                                                cx,
                                                            );
                                                            c.active_title = title_click.clone();
                                                            cx.notify();
                                                        });
                                                        this.set_chat_open(true, cx);
                                                        cx.notify();
                                                    }))
                                                    .child(
                                                        Icon::new(AssetIcon::Bot)
                                                            .size(px(14.))
                                                            .text_color(theme.foreground),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_semibold()
                                                            .text_color(theme.foreground)
                                                            .truncate()
                                                            .child(title),
                                                    )
                                            },
                                        ))
                                    })
                                    .when(tab == QuickSearchTab::Files, |d| {
                                        d.children(files.into_iter().enumerate().map(
                                            |(idx, (path, name))| {
                                                div()
                                                    .id(("qs-file", idx))
                                                    .h_flex()
                                                    .items_center()
                                                    .gap_2()
                                                    .h(px(34.))
                                                    .px_2p5()
                                                    .rounded(px(6.))
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(theme.list_hover))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.quick_search_open = false;
                                                        this.explorer.update(cx, |e, cx| {
                                                            e.select_path(path.clone());
                                                            cx.notify();
                                                        });
                                                        this.shell.layout.left_open = true;
                                                        cx.notify();
                                                    }))
                                                    .child(
                                                        Icon::new(AssetIcon::File)
                                                            .size(px(14.))
                                                            .text_color(theme.muted_foreground),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(theme.foreground)
                                                            .truncate()
                                                            .child(name),
                                                    )
                                            },
                                        ))
                                    }),
                            ),
                    ),
                )
            })
            .when(about_open, |el| {
                el.child(
                    modal_backdrop(cx).child(
                        popup_card(420., cx)
                            .child(popup_header(
                                "About Aetheria",
                                "Native Rust 3D Animation Production Engine & GPUI Studio",
                                cx,
                            ))
                            .child(
                                div()
                                    .v_flex()
                                    .gap_1()
                                    .child(kv_row("App", "Aetheria Studio (GPUI)", cx))
                                    .child(kv_row("Version", health.version.clone(), cx))
                                    .child(kv_row("Engine Mode", health.mode.clone(), cx)),
                            )
                            .child(
                                div().h_flex().justify_end().child(
                                    primary_pill_button("about-close", "Close").on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.shell.about_open = false;
                                            cx.notify();
                                        }),
                                    ),
                                ),
                            ),
                    ),
                )
            })
            .when(shortcuts_open, |el| {
                el.child(
                    modal_backdrop(cx).child(
                        popup_card(420., cx)
                            .child(popup_header(
                                "Keyboard Shortcuts",
                                "Global workstation shortcuts",
                                cx,
                            ))
                            .child(
                                div().v_flex().gap_1().children(
                                    self.shortcuts
                                        .iter()
                                        .map(|s| kv_row(s.label.clone(), s.keys.clone(), cx)),
                                ),
                            )
                            .child(
                                div().h_flex().justify_end().child(
                                    primary_pill_button("shortcuts-close", "Close").on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.shell.shortcuts_open = false;
                                            cx.notify();
                                        }),
                                    ),
                                ),
                            ),
                    ),
                )
            })
    }
}
