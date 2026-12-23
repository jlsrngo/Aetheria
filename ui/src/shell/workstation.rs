use crate::components::{BadgeVariant, kv_row, section_card, status_badge};
use crate::engine_bridge::EngineClient;
use crate::engine_stub::EngineStub;
use crate::panels::chat::ChatPanel;
use crate::panels::settings::SettingsPanel;
use crate::panels::studio::{StudioPanel, StudioPanelKind};
use crate::panels::workspace::WorkspaceExplorerPanel;
use crate::shell::menu::{ShortcutEntry, default_shortcuts};
use crate::shell::{AppShell, TopMenuKind};
use crate::theme::{ThemeMode, apply_aetheria_theme};
use crate::ui_state::UiState;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, TitleBar};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Window,
    actions, div, px,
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

pub struct WorkstationShell {
    pub ui: UiState,
    pub shell: AppShell,
    pub engine: Arc<dyn EngineClient>,
    pub explorer: Entity<WorkspaceExplorerPanel>,
    pub studio: Entity<StudioPanel>,
    pub chat: Entity<ChatPanel>,
    pub settings: Entity<SettingsPanel>,
    pub settings_open: bool,
    pub notice_message: Option<String>,
    pub shortcuts: Vec<ShortcutEntry>,
    pub focus_handle: FocusHandle,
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
        let set_engine = engine.clone();
        let rx = engine.subscribe_events();
        let chat = cx.new(|cx| ChatPanel::with_composer(chat_engine.clone(), window, cx));
        let chat_weak = chat.downgrade();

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
                let updated = chat_weak.update(cx, |panel, cx| {
                    for ev in &batch {
                        panel.apply_engine_event(ev);
                    }
                    cx.notify();
                });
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
            studio: cx.new(|_| StudioPanel::new()),
            chat,
            settings: cx.new(|cx| SettingsPanel::with_inputs(set_engine.clone(), window, cx)),
            settings_open: false,
            notice_message: None,
            shortcuts: default_shortcuts(),
            focus_handle: cx.focus_handle(),
        }
    }

    pub fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.ui.theme_mode = self.ui.theme_mode.toggled();
        apply_aetheria_theme(self.ui.theme_mode, cx);
        self.notice_message = Some(format!("Theme: {}", self.ui.theme_mode.label()));
        cx.notify();
    }

    pub fn toggle_settings(&mut self, cx: &mut Context<Self>) {
        self.settings_open = !self.settings_open;
        self.shell.menu_bar.dismiss();
        cx.notify();
    }

    pub fn open_studio_panel(&mut self, kind: StudioPanelKind, cx: &mut Context<Self>) {
        self.settings_open = false;
        self.studio.update(cx, |panel, cx| {
            panel.set_active_panel(kind);
            cx.notify();
        });
        self.shell.menu_bar.dismiss();
        cx.notify();
    }

    fn menu_items(kind: TopMenuKind) -> Vec<(&'static str, &'static str, &'static str)> {
        match kind {
            TopMenuKind::File => vec![
                ("settings", "Settings...", "Ctrl+,"),
                ("toggle_explorer", "Toggle Explorer", "Ctrl+B"),
            ],
            TopMenuKind::Edit => vec![("dismiss", "Dismiss Overlays", "Esc")],
            TopMenuKind::View => vec![
                ("toggle_explorer", "Toggle Explorer", "Ctrl+B"),
                ("toggle_chat", "Toggle Chat", "Ctrl+J"),
                ("toggle_timeline", "Toggle Timeline", "Ctrl+T"),
                ("toggle_theme", "Toggle Light / Dark", ""),
            ],
            TopMenuKind::Composition => vec![
                ("studio_outliner", "Outliner", ""),
                ("studio_assets", "Asset Browser", ""),
                ("studio_shader", "Shader Editor", ""),
                ("studio_geo", "Geometry Nodes", ""),
                ("studio_physics", "Physics", ""),
                ("studio_render", "Render Queue", ""),
                ("studio_script", "Script Editor", ""),
            ],
            TopMenuKind::Help => vec![
                ("shortcuts", "Keyboard Shortcuts", ""),
                ("about", "About Aetheria", ""),
            ],
        }
    }

    fn trigger_menu_action(&mut self, action_id: &str, cx: &mut Context<Self>) {
        match action_id {
            "settings" => self.toggle_settings(cx),
            "toggle_explorer" => {
                self.shell.toggle_explorer();
                self.shell.menu_bar.dismiss();
                cx.notify();
            }
            "toggle_chat" => {
                self.shell.toggle_chat();
                self.shell.menu_bar.dismiss();
                cx.notify();
            }
            "toggle_timeline" => {
                self.shell.toggle_timeline();
                self.shell.menu_bar.dismiss();
                cx.notify();
            }
            "toggle_theme" => {
                self.shell.menu_bar.dismiss();
                self.toggle_theme(cx);
            }
            "dismiss" => {
                self.shell.dismiss_overlays();
                self.notice_message = None;
                cx.notify();
            }
            "shortcuts" => {
                self.shell.dismiss_overlays();
                self.shell.shortcuts_open = true;
                cx.notify();
            }
            "about" => {
                self.shell.dismiss_overlays();
                self.shell.about_open = true;
                cx.notify();
            }
            "studio_outliner" => self.open_studio_panel(StudioPanelKind::Outliner, cx),
            "studio_assets" => self.open_studio_panel(StudioPanelKind::AssetBrowser, cx),
            "studio_shader" => self.open_studio_panel(StudioPanelKind::ShaderEditor, cx),
            "studio_geo" => self.open_studio_panel(StudioPanelKind::GeoNodes, cx),
            "studio_physics" => self.open_studio_panel(StudioPanelKind::Physics, cx),
            "studio_render" => self.open_studio_panel(StudioPanelKind::RenderQueue, cx),
            "studio_script" => self.open_studio_panel(StudioPanelKind::Script, cx),
            _ => {}
        }
    }
}

impl Render for WorkstationShell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let health = self.engine.health();
        let active_menu = self.shell.menu_bar.active_menu();
        let theme_label = match self.ui.theme_mode {
            ThemeMode::Dark => "Light",
            ThemeMode::Light => "Dark",
        };
        let active_studio_label = self.studio.read(cx).state.active_panel.label();
        let timeline_frame = self.studio.read(cx).timeline.current_frame;
        let timeline_end = self.studio.read(cx).timeline.end_frame;
        let timeline_fps = self.studio.read(cx).timeline.fps;
        let engine_badge = if health.connected {
            status_badge(
                format!("{} {}", health.mode, health.version),
                BadgeVariant::Success,
                cx,
            )
            .into_any_element()
        } else {
            status_badge("disconnected", BadgeVariant::Danger, cx).into_any_element()
        };

        let left_open = self.shell.layout.left_open;
        let right_open = self.shell.layout.right_open;
        let bottom_open = self.shell.layout.bottom_open;
        let about_open = self.shell.about_open;
        let shortcuts_open = self.shell.shortcuts_open;
        let notice = self.notice_message.clone();

        let center_content = if self.settings_open {
            self.settings.clone().into_any_element()
        } else {
            self.studio.clone().into_any_element()
        };

        let mut split = h_resizable("workstation-split");
        if left_open {
            split = split.child(
                resizable_panel()
                    .size(px(self.shell.layout.left_width_px))
                    .size_range(px(180.)..px(520.))
                    .child(self.explorer.clone()),
            );
        }
        split = split.child(
            resizable_panel().child(
                div()
                    .flex()
                    .flex_col()
                    .size_full()
                    .min_w_0()
                    .overflow_hidden()
                    .border_l_1()
                    .border_r_1()
                    .border_color(theme.border)
                    .child(center_content),
            ),
        );
        if right_open {
            split = split.child(
                resizable_panel()
                    .size(px(self.shell.layout.right_width_px))
                    .size_range(px(260.)..px(640.))
                    .child(self.chat.clone()),
            );
        }

        div()
            .id("workstation-root")
            .key_context("WorkstationShell")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &ToggleExplorer, _, cx| {
                this.shell.toggle_explorer();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleChat, _, cx| {
                this.shell.toggle_chat();
                cx.notify();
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
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                TitleBar::new().child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .w_full()
                        .pr_2()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .child(
                                    div()
                                        .px_2()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(theme.foreground)
                                        .child("Aetheria"),
                                )
                                .children(TopMenuKind::ALL.into_iter().map(|kind| {
                                    let is_open = active_menu == Some(kind);
                                    div()
                                        .id(("top-menu", kind.index()))
                                        .px_2()
                                        .py_1()
                                        .rounded(px(4.))
                                        .cursor_pointer()
                                        .text_xs()
                                        .bg(if is_open {
                                            theme.accent
                                        } else {
                                            theme.title_bar
                                        })
                                        .hover(|s| s.bg(theme.accent))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, window, cx| {
                                                window.prevent_default();
                                                cx.stop_propagation();
                                                this.shell.menu_bar.toggle(kind);
                                                cx.notify();
                                            }),
                                        )
                                        .on_hover(cx.listener(move |this, hovered, _, cx| {
                                            if *hovered {
                                                this.shell.menu_bar.hover_switch(kind);
                                                cx.notify();
                                            }
                                        }))
                                        .child(kind.label())
                                })),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .child(
                                    Button::new("tb-explorer")
                                        .xsmall()
                                        .ghost()
                                        .label("Explorer")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.shell.toggle_explorer();
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new("tb-chat")
                                        .xsmall()
                                        .ghost()
                                        .label("Chat")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.shell.toggle_chat();
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new("tb-timeline")
                                        .xsmall()
                                        .ghost()
                                        .label("Timeline")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.shell.toggle_timeline();
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new("tb-theme")
                                        .xsmall()
                                        .ghost()
                                        .label(theme_label)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.toggle_theme(cx);
                                        })),
                                )
                                .child(
                                    Button::new("tb-settings")
                                        .xsmall()
                                        .outline()
                                        .label(if self.settings_open { "Studio" } else { "Settings" })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.toggle_settings(cx);
                                        })),
                                ),
                        ),
                ),
            )
            .when_some(active_menu, |el, kind| {
                let offset_left = px(72.0 + kind.index() as f32 * 56.0);
                let items = Self::menu_items(kind);
                el.child(
                    div()
                        .absolute()
                        .top(px(34.))
                        .left(offset_left)
                        .w(px(220.))
                        .p_1()
                        .rounded(px(6.))
                        .bg(theme.popover)
                        .border_1()
                        .border_color(theme.border)
                        .children(items.into_iter().enumerate().map(|(idx, (id, label, keys))| {
                            div()
                                .id(("menu-item", idx))
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .px_2()
                                .py_1()
                                .rounded(px(4.))
                                .cursor_pointer()
                                .text_xs()
                                .hover(|s| s.bg(theme.accent))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.trigger_menu_action(id, cx);
                                }))
                                .child(label)
                                .child(div().text_color(theme.muted_foreground).child(keys))
                        })),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_hidden()
                    .child(split),
            )
            .when(bottom_open, |el| {
                el.child(
                    div()
                        .h(px(self.shell.layout.bottom_height_px.min(180.0)))
                        .flex()
                        .flex_col()
                        .border_t_1()
                        .border_color(theme.border)
                        .bg(theme.sidebar)
                        .p_2()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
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
                                        .flex()
                                        .flex_row()
                                        .gap_1()
                                        .child(
                                            Button::new("tl-prev")
                                                .xsmall()
                                                .outline()
                                                .label("-1")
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
                                                .label("+1")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.studio.update(cx, |s, cx| {
                                                        s.step_timeline(1);
                                                        cx.notify();
                                                    });
                                                })),
                                        ),
                                ),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .h(px(26.))
                    .px_3()
                    .border_t_1()
                    .border_color(theme.border)
                    .bg(theme.sidebar)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(engine_badge)
                            .child(if self.settings_open {
                                "Settings".to_string()
                            } else {
                                active_studio_label.to_string()
                            })
                            .when_some(notice, |el, msg| el.child(format!("|  {msg}"))),
                    )
                    .child(format!("Theme: {}", self.ui.theme_mode.label())),
            )
            .when(about_open, |el| {
                let body = div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(kv_row("App", "Aetheria Studio (GPUI)", cx))
                    .child(kv_row("Version", health.version.clone(), cx))
                    .child(kv_row("Engine Mode", health.mode.clone(), cx))
                    .child(
                        Button::new("about-close")
                            .small()
                            .primary()
                            .label("Close")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.shell.about_open = false;
                                cx.notify();
                            })),
                    );
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(theme.overlay)
                        .child(
                            div()
                                .w(px(360.))
                                .child(section_card("About Aetheria", body.into_any_element(), cx)),
                        ),
                )
            })
            .when(shortcuts_open, |el| {
                let body = div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(
                        self.shortcuts
                            .iter()
                            .map(|s| kv_row(s.label.clone(), s.keys.clone(), cx)),
                    )
                    .child(
                        Button::new("shortcuts-close")
                            .small()
                            .primary()
                            .label("Close")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.shell.shortcuts_open = false;
                                cx.notify();
                            })),
                    );
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(theme.overlay)
                        .child(
                            div().w(px(360.)).child(section_card(
                                "Keyboard Shortcuts",
                                body.into_any_element(),
                                cx,
                            )),
                        ),
                )
            })
    }
}
