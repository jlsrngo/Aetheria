use crate::components::{
    BadgeVariant, centered_page_shell, empty_state, kv_row, primary_pill_button,
    rounded_input_box, secondary_pill_button, status_badge,
};
use crate::engine_bridge::EngineClient;
use crate::engine_stub::EngineStub;
use crate::panels::settings::{ProviderDraft, ProviderEntry, SettingsPanelState, SettingsTab};
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
};
use std::sync::Arc;

pub struct SettingsPanel {
    pub state: SettingsPanelState,
    pub engine: Arc<dyn EngineClient>,
    label_input: Option<Entity<InputState>>,
    url_input: Option<Entity<InputState>>,
    model_input: Option<Entity<InputState>>,
    key_input: Option<Entity<InputState>>,
    _subscriptions: Vec<Subscription>,
}

impl SettingsPanel {
    pub fn new() -> Self {
        Self::with_engine(Arc::new(EngineStub::new()))
    }

    pub fn with_engine(engine: Arc<dyn EngineClient>) -> Self {
        Self {
            state: SettingsPanelState::default(),
            engine,
            label_input: None,
            url_input: None,
            model_input: None,
            key_input: None,
            _subscriptions: Vec::new(),
        }
    }

    pub fn with_inputs(
        engine: Arc<dyn EngineClient>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut panel = Self::with_engine(engine);
        let label = cx.new(|cx| InputState::new(window, cx).placeholder("Provider label"));
        let url = cx.new(|cx| InputState::new(window, cx).placeholder("https://api.example.com/v1"));
        let model = cx.new(|cx| InputState::new(window, cx).placeholder("Model id"));
        let key = cx.new(|cx| {
            let mut st = InputState::new(window, cx).placeholder("API key (sk-...)");
            st.set_masked(true, window, cx);
            st
        });

        let s1 = cx.subscribe_in(&label, window, |this, st, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.state.draft.label = st.read(cx).value().to_string();
            }
        });
        let s2 = cx.subscribe_in(&url, window, |this, st, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.state.draft.base_url = st.read(cx).value().to_string();
            }
        });
        let s3 = cx.subscribe_in(&model, window, |this, st, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.state.draft.model = st.read(cx).value().to_string();
            }
        });
        let s4 = cx.subscribe_in(&key, window, |this, st, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                this.state.draft.api_key = st.read(cx).value().to_string();
            }
        });

        panel.label_input = Some(label);
        panel.url_input = Some(url);
        panel.model_input = Some(model);
        panel.key_input = Some(key);
        panel._subscriptions.extend([s1, s2, s3, s4]);
        panel
    }

    pub fn set_tab(&mut self, tab: SettingsTab) {
        self.state.active_tab = tab;
    }

    pub fn refresh_providers(&mut self) -> Result<(), String> {
        let val = self.engine.list_providers()?;
        if let Some(arr) = val.as_array() {
            self.state.providers = arr
                .iter()
                .filter_map(|item| {
                    let id = item.get("id")?.as_str()?.to_string();
                    let label = item
                        .get("name")
                        .or_else(|| item.get("label"))
                        .and_then(|v| v.as_str())
                        .unwrap_or(&id)
                        .to_string();
                    let base_url = item
                        .get("baseUrl")
                        .or_else(|| item.get("base_url"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let model = item
                        .get("model")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let enabled = item.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
                    Some(ProviderEntry {
                        id,
                        label,
                        base_url,
                        model,
                        enabled,
                    })
                })
                .collect();
        }
        self.state.status_message = Some(format!(
            "Loaded {} provider(s)",
            self.state.providers.len()
        ));
        Ok(())
    }

    pub fn open_new_provider_form(&mut self) {
        self.state.selected_provider_id = None;
        self.state.draft = ProviderDraft::default();
        self.state.show_provider_form = true;
    }

    pub fn save_provider_draft(&mut self) {
        let label = self.state.draft.label.trim().to_string();
        if label.is_empty() {
            self.state.status_message = Some("Provider label is required".to_string());
            return;
        }
        let id = self
            .state
            .selected_provider_id
            .clone()
            .unwrap_or_else(|| format!("provider-{}", self.state.providers.len() + 1));
        let entry = ProviderEntry {
            id: id.clone(),
            label,
            base_url: self.state.draft.base_url.trim().to_string(),
            model: self.state.draft.model.trim().to_string(),
            enabled: true,
        };
        if let Some(existing) = self.state.providers.iter_mut().find(|p| p.id == id) {
            *existing = entry;
        } else {
            self.state.providers.push(entry);
        }
        self.state.show_provider_form = false;
        self.state.selected_provider_id = None;
        self.state.draft = ProviderDraft::default();
        self.state.status_message = Some("Provider saved".to_string());
    }

    pub fn delete_provider(&mut self, id: &str) {
        self.state.providers.retain(|p| p.id != id);
        if self.state.selected_provider_id.as_deref() == Some(id) {
            self.state.selected_provider_id = None;
        }
    }

    pub fn toggle_provider(&mut self, id: &str) {
        if let Some(entry) = self.state.providers.iter_mut().find(|p| p.id == id) {
            entry.enabled = !entry.enabled;
        }
    }

    pub fn toggle_mcp_server(&mut self, id: &str) {
        if let Some(entry) = self.state.mcp_servers.iter_mut().find(|s| s.id == id) {
            entry.enabled = !entry.enabled;
        }
    }

    fn tab_label(tab: SettingsTab) -> &'static str {
        match tab {
            SettingsTab::Providers => "Model Providers",
            SettingsTab::CliConnections => "Connection CLI",
            SettingsTab::Mcp => "MCP Servers",
            SettingsTab::Account => "Account & License",
        }
    }

    fn tab_icon(tab: SettingsTab) -> AssetIcon {
        match tab {
            SettingsTab::Providers => AssetIcon::Cpu,
            SettingsTab::CliConnections => AssetIcon::Terminal,
            SettingsTab::Mcp => AssetIcon::Server,
            SettingsTab::Account => AssetIcon::User,
        }
    }

    fn section_card_shell(
        icon: AssetIcon,
        title: &'static str,
        subtitle: &'static str,
        action: Option<gpui_kit::AnyElement>,
        content: gpui_kit::AnyElement,
        cx: &App,
    ) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .v_flex()
            .gap_4()
            .p_5()
            .rounded(px(12.))
            .bg(theme.sidebar)
            .border_1()
            .border_color(theme.border)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .v_flex()
                            .gap_0p5()
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(Icon::new(icon).size(px(15.)))
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .text_color(theme.foreground)
                                            .child(title),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(subtitle),
                            ),
                    )
                    .when_some(action, |el, a| el.child(a)),
            )
            .child(content)
    }

    fn inner_row_card(cx: &App) -> gpui_kit::Div {
        let theme = cx.theme();
        div()
            .p_4()
            .rounded(px(10.))
            .bg(theme.background)
            .border_1()
            .border_color(theme.border)
    }
}

impl Default for SettingsPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for SettingsPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let tabs = [
            SettingsTab::Providers,
            SettingsTab::CliConnections,
            SettingsTab::Mcp,
            SettingsTab::Account,
        ];
        let active_tab = self.state.active_tab;

        let tab_bar = div().h_flex().flex_wrap().gap_2().children(
            tabs.into_iter().enumerate().map(|(idx, tab)| {
                let is_active = tab == active_tab;
                div()
                    .id(("settings-tab-card", idx))
                    .h_flex()
                    .items_center()
                    .gap_2()
                    .h(px(36.))
                    .px_4()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .text_xs()
                    .bg(if is_active {
                        theme.secondary
                    } else {
                        theme.sidebar
                    })
                    .border_1()
                    .border_color(if is_active {
                        theme.input
                    } else {
                        theme.border
                    })
                    .text_color(if is_active {
                        theme.foreground
                    } else {
                        theme.secondary_foreground
                    })
                    .hover(|s| s.bg(theme.list_hover))
                    .when(is_active, |el| el.font_semibold())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_tab(tab);
                        cx.notify();
                    }))
                    .child(
                        Icon::new(Self::tab_icon(tab))
                            .size(px(14.))
                            .text_color(if is_active {
                                theme.foreground
                            } else {
                                theme.muted_foreground
                            }),
                    )
                    .child(Self::tab_label(tab))
            }),
        );

        let section = match active_tab {
            SettingsTab::Providers => {
                let providers = self.state.providers.clone();
                let show_form = self.state.show_provider_form;
                let action = div()
                    .h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new("settings-refresh")
                            .small()
                            .secondary()
                            .icon(Icon::new(AssetIcon::RefreshCw).size(px(13.)))
                            .label("Refresh")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let _ = this.refresh_providers();
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("settings-add-provider")
                            .small()
                            .primary()
                            .icon(Icon::new(AssetIcon::Plus).size(px(13.)))
                            .label("Add Provider")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_new_provider_form();
                                cx.notify();
                            })),
                    )
                    .into_any_element();

                let content = div()
                    .v_flex()
                    .gap_3()
                    .when(show_form, |el| {
                        let form = Self::inner_row_card(cx)
                            .v_flex()
                            .gap_3()
                            .child(div().text_sm().font_semibold().child("Add Provider"))
                            .child(if let Some(inp) = &self.label_input {
                                rounded_input_box(inp, cx).into_any_element()
                            } else {
                                div().text_xs().child("Label").into_any_element()
                            })
                            .child(if let Some(inp) = &self.url_input {
                                rounded_input_box(inp, cx).into_any_element()
                            } else {
                                div().text_xs().child("Base URL").into_any_element()
                            })
                            .child(if let Some(inp) = &self.model_input {
                                rounded_input_box(inp, cx).into_any_element()
                            } else {
                                div().text_xs().child("Model").into_any_element()
                            })
                            .child(if let Some(inp) = &self.key_input {
                                rounded_input_box(inp, cx).into_any_element()
                            } else {
                                div().text_xs().child("API Key").into_any_element()
                            })
                            .child(
                                div()
                                    .h_flex()
                                    .justify_end()
                                    .gap_2()
                                    .child(
                                        secondary_pill_button("prov-cancel", "Cancel").on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.state.show_provider_form = false;
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                    .child(primary_pill_button("prov-save", "Save").on_click(
                                        cx.listener(|this, _, window, cx| {
                                            if let Some(inp) = &this.label_input {
                                                this.state.draft.label =
                                                    inp.read(cx).value().to_string();
                                            }
                                            if let Some(inp) = &this.url_input {
                                                this.state.draft.base_url =
                                                    inp.read(cx).value().to_string();
                                            }
                                            if let Some(inp) = &this.model_input {
                                                this.state.draft.model =
                                                    inp.read(cx).value().to_string();
                                            }
                                            if let Some(inp) = &this.key_input {
                                                this.state.draft.api_key =
                                                    inp.read(cx).value().to_string();
                                            }
                                            this.save_provider_draft();
                                            for maybe in [
                                                this.label_input.clone(),
                                                this.url_input.clone(),
                                                this.model_input.clone(),
                                                this.key_input.clone(),
                                            ] {
                                                if let Some(inp) = maybe {
                                                    inp.update(cx, |s, cx| {
                                                        s.set_value("", window, cx)
                                                    });
                                                }
                                            }
                                            cx.notify();
                                        }),
                                    )),
                            );
                        el.child(form)
                    })
                    .when(providers.is_empty() && !show_form, |el| {
                        el.child(Self::inner_row_card(cx).child(empty_state(
                            "No providers configured",
                            "Click Refresh to load from the engine or Add Provider to configure one.",
                            cx,
                        )))
                    })
                    .children(providers.into_iter().enumerate().map(|(idx, p)| {
                        let toggle_id = p.id.clone();
                        let delete_id = p.id.clone();
                        Self::inner_row_card(cx)
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap_3()
                                    .min_w_0()
                                    .child(
                                        Switch::new(("prov-switch", idx))
                                            .checked(p.enabled)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.toggle_provider(&toggle_id);
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        div()
                                            .v_flex()
                                            .gap_0p5()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .h_flex()
                                                    .items_center()
                                                    .gap_2()
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .font_semibold()
                                                            .child(p.label),
                                                    )
                                                    .child(status_badge(
                                                        p.model,
                                                        BadgeVariant::Outline,
                                                        cx,
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme.muted_foreground)
                                                    .truncate()
                                                    .child(p.base_url),
                                            ),
                                    ),
                            )
                            .child(
                                Button::new(("prov-del", idx))
                                    .xsmall()
                                    .ghost()
                                    .icon(Icon::new(IconName::Close).size(px(13.)))
                                    .tooltip("Delete provider")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.delete_provider(&delete_id);
                                        cx.notify();
                                    })),
                            )
                    }));

                Self::section_card_shell(
                    AssetIcon::Cpu,
                    "Language Model Routing & Provider Catalogs",
                    "Manage provider credentials, API endpoints, and fallback model priority order.",
                    Some(action),
                    content.into_any_element(),
                    cx,
                )
                .into_any_element()
            }
            SettingsTab::CliConnections => {
                let content = div()
                    .v_flex()
                    .gap_3()
                    .when(self.state.cli_connections.is_empty(), |el| {
                        el.child(Self::inner_row_card(cx).child(empty_state(
                            "No CLI connections",
                            "Local CLI providers registered by the engine appear here.",
                            cx,
                        )))
                    })
                    .children(self.state.cli_connections.iter().map(|c| {
                        let (status, variant) = if c.connected {
                            ("Connected", BadgeVariant::Success)
                        } else {
                            ("Disconnected", BadgeVariant::Secondary)
                        };
                        Self::inner_row_card(cx)
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .v_flex()
                                    .gap_0p5()
                                    .child(div().text_sm().font_semibold().child(c.name.clone()))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(c.command.clone()),
                                    ),
                            )
                            .child(status_badge(status, variant, cx))
                    }));

                Self::section_card_shell(
                    AssetIcon::Terminal,
                    "Local CLI Connections",
                    "Authenticated CLI toolchains detected on this workstation.",
                    None,
                    content.into_any_element(),
                    cx,
                )
                .into_any_element()
            }
            SettingsTab::Mcp => {
                let servers = self.state.mcp_servers.clone();
                let content = div()
                    .v_flex()
                    .gap_3()
                    .when(servers.is_empty(), |el| {
                        el.child(Self::inner_row_card(cx).child(empty_state(
                            "No MCP servers",
                            "Configured MCP servers appear here.",
                            cx,
                        )))
                    })
                    .children(servers.into_iter().enumerate().map(|(idx, s)| {
                        let toggle_id = s.id.clone();
                        Self::inner_row_card(cx)
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .v_flex()
                                    .gap_0p5()
                                    .child(div().text_sm().font_semibold().child(s.name))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(s.transport),
                                    ),
                            )
                            .child(
                                Switch::new(("mcp-switch", idx))
                                    .checked(s.enabled)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_mcp_server(&toggle_id);
                                        cx.notify();
                                    })),
                            )
                    }));

                Self::section_card_shell(
                    AssetIcon::Server,
                    "MCP Server Connections",
                    "Enable or disable Model Context Protocol tool servers.",
                    None,
                    content.into_any_element(),
                    cx,
                )
                .into_any_element()
            }
            SettingsTab::Account => {
                let state_label = if self.state.account.signed_in {
                    "Signed in"
                } else {
                    "Signed out"
                };
                let display = if self.state.account.display_name.is_empty() {
                    "-".to_string()
                } else {
                    self.state.account.display_name.clone()
                };
                let email = if self.state.account.email.is_empty() {
                    "-".to_string()
                } else {
                    self.state.account.email.clone()
                };
                let ws = if self.state.account.workspace_dir.is_empty() {
                    "-".to_string()
                } else {
                    self.state.account.workspace_dir.clone()
                };
                let content = Self::inner_row_card(cx)
                    .v_flex()
                    .gap_1()
                    .child(kv_row("Status", state_label, cx))
                    .child(kv_row("Display Name", display, cx))
                    .child(kv_row("Email", email, cx))
                    .child(kv_row("Workspace", ws, cx));

                Self::section_card_shell(
                    AssetIcon::User,
                    "Account & Workspace Profile",
                    "Manage active account identity and workspace binding.",
                    None,
                    content.into_any_element(),
                    cx,
                )
                .into_any_element()
            }
        };

        let body = div().v_flex().gap_4().child(tab_bar).child(section);

        div()
            .id("settings-scroll")
            .size_full()
            .bg(theme.background)
            .overflow_y_scrollbar()
            .child(centered_page_shell(
                "Studio System Settings",
                "Configure model routing, CLI providers, MCP servers, and workspace profile.",
                body.into_any_element(),
                cx,
            ))
    }
}
