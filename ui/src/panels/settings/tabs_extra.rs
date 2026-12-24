use super::*;

impl SettingsPanel {
    pub(super) fn render_cli_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let mut container = div().v_flex().gap_4().w_full();

        container = container.child(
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
                                .h_flex()
                                .items_center()
                                .gap_2()
                                .child(Icon::new(AssetIcon::Terminal).size_4())
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .text_color(theme.foreground)
                                        .child("Local CLI Connections"),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("Connect local CLI subscriptions and inspect rate limit windows."),
                        ),
                )
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new("cli-ping-bridge")
                                .label("Ping Bridge")
                                .ghost()
                                .h(px(34.))
                                .px_4()
                                .rounded_full()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.refresh_cli_action_async(
                                        "/api/providers/local-cli/ping",
                                        json!({}),
                                        cx,
                                    );
                                    cx.notify();
                                })),
                        )
                        .child(
                            secondary_pill_button(
                                "cli-harvest-all",
                                if self.cli_busy {
                                    "Scanning..."
                                } else {
                                    "Scan All"
                                },
                            )
                            .icon(Icon::new(IconName::RefreshCw).size_3p5())
                            .rounded_full()
                            .bg(theme.background)
                            .border_1()
                            .border_color(theme.input)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.refresh_cli_action_async(
                                    "/api/providers/local-cli/refresh",
                                    json!({}),
                                    cx,
                                );
                                cx.notify();
                            })),
                        ),
                ),
        );

        let mut list = div().v_flex().gap_3();
        let page_entity = cx.entity().clone();
        for cli in &self.cli_sources {
            let sid = cli.id.clone();
            let sid_refresh_drawer = cli.id.clone();
            let sid_connect = cli.id.clone();
            let sid_login = cli.id.clone();
            let sid_radio = cli.id.clone();
            let sid_toggle = cli.id.clone();
            let sid_signout = cli.id.clone();
            let sid_ping = cli.id.clone();
            let sid_open_model = cli.id.clone();
            let sid_load_models = cli.id.clone();
            let docs_url = cli.docs_url.clone();
            let is_expanded = self.expanded_cli.contains(&cli.id);
            let is_ok = cli.connected && !cli.expired;
            let ping_busy = self.cli_ping_busy.as_deref() == Some(cli.id.as_str());
            let models = self
                .cli_model_lists
                .get(&cli.id)
                .cloned()
                .filter(|m| !m.is_empty())
                .unwrap_or_else(|| cli.models.clone());
            let selected_model = self
                .cli_selected_models
                .get(&cli.id)
                .cloned()
                .filter(|m| !m.is_empty())
                .or_else(|| models.first().cloned())
                .unwrap_or_else(|| cli.default_model.clone());
            let selected_model_for_connect = selected_model.clone();
            let selected_model_for_login = selected_model.clone();
            let selected_model_for_radio = selected_model.clone();
            let selected_model_for_ping = selected_model.clone();
            let model_menu_open = self
                .cli_model_menus_open
                .get(&cli.id)
                .copied()
                .unwrap_or(false);
            let windows = self
                .cli_quotas
                .get(&cli.id)
                .cloned()
                .filter(|w| !w.is_empty())
                .unwrap_or_else(|| cli.quota_windows.clone());
            let expiry_label = cli
                .expires_at
                .map(format_expiry_date)
                .unwrap_or_else(|| "—".to_string());
            let status_label = if cli.connected {
                if cli.expired {
                    "Expired"
                } else {
                    "Connected"
                }
            } else {
                "Sign in needed"
            };
            let mut subtitle_parts = Vec::new();
            subtitle_parts.push(cli.vendor.clone());
            if !cli.account_email.is_empty() {
                subtitle_parts.push(cli.account_email.clone());
            } else if !cli.login_command.is_empty() {
                subtitle_parts.push(cli.login_command.clone());
            }
            if !cli.version.is_empty() {
                subtitle_parts.push(cli.version.clone());
            }
            if !cli.quota_summary.is_empty() {
                subtitle_parts.push(cli.quota_summary.clone());
            }
            let subtitle_text = subtitle_parts.join(" · ");

            let mut card = div()
                .v_flex()
                .flex_shrink_0()
                .rounded_xl()
                .bg(theme.secondary)
                .border_1()
                .border_color(theme.border)
                .overflow_hidden();

            let mut action_left = div().h_flex().items_center().gap_2().flex_wrap();
            if !models.is_empty() {
                let page_for_open = page_entity.clone();
                let page_for_pick = page_entity.clone();
                let models_for_menu = models.clone();
                let selected_for_menu = selected_model.clone();
                let sid_for_pick = sid.clone();
                let trigger_label = format_cli_model_label(&selected_model);
                action_left = action_left.child(
                    Popover::new(SharedString::from(format!("cli-model-pop-{}", cli.id)))
                        .anchor(Anchor::BottomLeft)
                        .p_0()
                        .open(model_menu_open)
                        .on_open_change(move |open, _, cx| {
                            let sid_cb = sid_open_model.clone();
                            let sid_fetch = sid_load_models.clone();
                            page_for_open.update(cx, |p, cx| {
                                let prev =
                                    p.cli_model_menus_open.get(&sid_cb).copied().unwrap_or(false);
                                if prev != *open {
                                    p.cli_model_menus_open.insert(sid_cb, *open);
                                    if *open {
                                        p.load_cli_models(&sid_fetch);
                                    }
                                    cx.notify();
                                }
                            });
                        })
                        .trigger(
                            Button::new(SharedString::from(format!("cli-model-btn-{}", cli.id)))
                                .icon(Icon::new(AssetIcon::SlidersHorizontal).size_3p5())
                                .label(trigger_label)
                                .dropdown_caret(true)
                                .secondary()
                                .h(px(34.))
                                .px_4()
                                .rounded_full()
                                .border_1()
                                .border_color(theme.input)
                                .bg(theme.background)
                                .text_color(theme.foreground),
                        )
                        .content(move |_, _, cx| {
                            let t = cx.theme().clone();
                            let mut menu = div()
                                .id(SharedString::from(format!("cli-model-list-{sid_for_pick}")))
                                .v_flex()
                                .min_w(px(240.))
                                .max_h(px(260.))
                                .p_1p5()
                                .gap_1()
                                .rounded_xl()
                                .bg(t.popover)
                                .border_1()
                                .border_color(t.border)
                                .overflow_y_scroll();
                            for (m_ix, model_id) in models_for_menu.iter().enumerate() {
                                let is_cur = *model_id == selected_for_menu;
                                let m_val = model_id.clone();
                                let m_label = format_cli_model_label(model_id);
                                let sid_row = sid_for_pick.clone();
                                let page_row = page_for_pick.clone();
                                menu = menu.child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "cli-model-opt-{sid_row}-{m_ix}"
                                        )))
                                        .h_flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .h(px(32.))
                                        .px_2p5()
                                        .rounded_lg()
                                        .cursor_pointer()
                                        .when(is_cur, |d| d.bg(t.secondary))
                                        .hover(|d| d.bg(t.list_hover))
                                        .on_click(move |_, _, cx| {
                                            page_row.update(cx, |p, cx| {
                                                p.cli_selected_models
                                                    .insert(sid_row.clone(), m_val.clone());
                                                p.cli_model_menus_open
                                                    .insert(sid_row.clone(), false);
                                                cx.notify();
                                            });
                                        })
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(t.foreground)
                                                .truncate()
                                                .child(m_label),
                                        )
                                        .when(is_cur, |d| {
                                            d.child(
                                                Icon::new(IconName::Check)
                                                    .size_3p5()
                                                    .text_color(t.foreground),
                                            )
                                        }),
                                );
                            }
                            menu
                        }),
                );
            }

            action_left = action_left
                .child(
                    Button::new(SharedString::from(format!("cli-ping-{}", cli.id)))
                        .icon(Icon::new(AssetIcon::Wifi).size_3p5())
                        .label(if ping_busy { "Pinging..." } else { "Test Ping" })
                        .secondary()
                        .h(px(34.))
                        .px_4()
                        .rounded_full()
                        .border_1()
                        .border_color(theme.input)
                        .bg(theme.background)
                        .text_color(theme.foreground)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.ping_cli_card_async(&sid_ping, &selected_model_for_ping, cx);
                            cx.notify();
                        })),
                )
                .child(
                    Button::new(SharedString::from(format!("cli-docs-{}", cli.id)))
                        .icon(Icon::new(AssetIcon::Globe).size_3p5())
                        .label("Docs")
                        .secondary()
                        .h(px(34.))
                        .px_4()
                        .rounded_full()
                        .border_1()
                        .border_color(theme.input)
                        .bg(theme.background)
                        .text_color(theme.foreground)
                        .on_click(cx.listener(move |_, _, _, cx| {
                            if !docs_url.is_empty() {
                                cx.open_url(&docs_url);
                            }
                        })),
                )
                .child(
                    Button::new(SharedString::from(format!("cli-expand-{}", cli.id)))
                        .icon(if is_expanded {
                            IconName::ChevronUp
                        } else {
                            IconName::ChevronDown
                        })
                        .ghost()
                        .w(px(34.))
                        .h(px(34.))
                        .rounded_full()
                        .tooltip(if is_expanded {
                            "Collapse details"
                        } else {
                            "Expand details"
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.expanded_cli.contains(&sid_toggle) {
                                this.expanded_cli.remove(&sid_toggle);
                            } else {
                                this.expanded_cli.insert(sid_toggle.clone());
                            }
                            cx.notify();
                        })),
                );

            let connect_btn = if cli.active && is_ok {
                primary_pill_button(
                    SharedString::from(format!("cli-connect-{}", cli.id)),
                    "Active",
                )
                .icon(Icon::new(IconName::Check).xsmall())
                .flex_shrink_0()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.activate_cli_source_async(
                        &sid_connect,
                        &selected_model_for_connect,
                        is_ok,
                        cx,
                    );
                    cx.notify();
                }))
                .into_any_element()
            } else {
                let label = if is_ok { "Use CLI" } else { "Connect" };
                let btn = secondary_pill_button(
                    SharedString::from(format!("cli-connect-{}", cli.id)),
                    label,
                )
                .flex_shrink_0()
                .bg(theme.background)
                .border_1()
                .border_color(theme.input)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.activate_cli_source_async(
                        &sid_connect,
                        &selected_model_for_connect,
                        is_ok,
                        cx,
                    );
                    cx.notify();
                }));
                if is_ok {
                    btn.icon(
                        Icon::new(IconName::CircleCheck)
                            .xsmall()
                            .text_color(theme.success),
                    )
                    .into_any_element()
                } else {
                    btn.into_any_element()
                }
            };

            card = card.child(
                div()
                    .v_flex()
                    .gap_3p5()
                    .p_4()
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_3()
                            .min_w_0()
                            .child(
                                div()
                                    .id(SharedString::from(format!("cli-radio-{}", cli.id)))
                                    .w(px(28.))
                                    .h(px(28.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .cursor_pointer()
                                    .bg(if cli.active && is_ok {
                                        theme.foreground
                                    } else {
                                        theme.background
                                    })
                                    .border_1()
                                    .border_color(if cli.active && is_ok {
                                        theme.foreground
                                    } else {
                                        theme.input
                                    })
                                    .hover(|d| d.border_color(theme.foreground))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.activate_cli_source_async(
                                            &sid_radio,
                                            &selected_model_for_radio,
                                            is_ok,
                                            cx,
                                        );
                                        cx.notify();
                                    }))
                                    .child(if cli.active && is_ok {
                                        Icon::new(IconName::Check)
                                            .size_3p5()
                                            .text_color(theme.background)
                                            .into_any_element()
                                    } else {
                                        div()
                                            .w(px(8.))
                                            .h(px(8.))
                                            .rounded_full()
                                            .bg(if is_ok {
                                                theme.success
                                            } else {
                                                theme.muted_foreground
                                            })
                                            .into_any_element()
                                    }),
                            )
                            .child(
                                div()
                                    .v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1()
                                    .child(
                                        div()
                                            .h_flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_semibold()
                                                    .text_color(theme.foreground)
                                                    .child(cli.display_name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .w(px(6.))
                                                    .h(px(6.))
                                                    .rounded_full()
                                                    .bg(if is_ok {
                                                        theme.success
                                                    } else if cli.expired {
                                                        theme.warning
                                                    } else {
                                                        theme.muted_foreground
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme.secondary_foreground)
                                                    .child(status_label),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .truncate()
                                            .font_features(tabular_nums())
                                            .child(subtitle_text),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(action_left)
                            .child(connect_btn),
                    ),
            );

            if is_expanded {
                let mut drawer = div()
                    .v_flex()
                    .gap_3()
                    .p_4()
                    .bg(theme.background)
                    .border_t_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .font_features(tabular_nums())
                            .child(format!("Token expires: {expiry_label}"))
                            .when(!cli.login_command.is_empty(), |d| {
                                d.child(
                                    div()
                                        .font_family(theme.mono_font_family.clone())
                                        .text_size(px(11.))
                                        .child(cli.login_command.clone()),
                                )
                            }),
                    )
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(theme.foreground)
                                            .child("Rate Limit Windows"),
                                    )
                                    .when(!cli.plan.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .px_2()
                                                .py(px(1.))
                                                .rounded_full()
                                                .bg(theme.secondary)
                                                .border_1()
                                                .border_color(theme.border)
                                                .text_size(px(10.))
                                                .text_color(theme.secondary_foreground)
                                                .child(cli.plan.clone()),
                                        )
                                    }),
                            )
                            .child(
                                Button::new(SharedString::from(format!(
                                    "cli-quota-refresh-{}",
                                    cli.id
                                )))
                                .icon(Icon::new(IconName::RefreshCw).size_3p5())
                                .ghost()
                                .w(px(30.))
                                .h(px(30.))
                                .rounded_lg()
                                .tooltip("Refresh quotas")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.refresh_cli_quotas_async(cx);
                                    cx.notify();
                                })),
                            ),
                    );

                if windows.is_empty() {
                    let empty_msg = if !cli.quota_message.is_empty() {
                        cli.quota_message.clone()
                    } else if cli.connected {
                        "No quota data yet.".to_string()
                    } else {
                        "Sign in to view quota windows.".to_string()
                    };
                    drawer = drawer.child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(empty_msg),
                    );
                } else {
                    let now_ms = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis() as u64)
                        .unwrap_or(0);
                    for w in &windows {
                        let pct = w.remaining.clamp(0.0, 100.0);
                        let fill_pct = if w.unlimited { 1.0 } else { pct / 100.0 };
                        let severity = if w.unlimited {
                            "ok"
                        } else {
                            quota_severity(pct)
                        };
                        let bar_color = match severity {
                            "ok" => theme.success,
                            "warn" => theme.warning,
                            _ => theme.danger,
                        };
                        let usage_line = format_quota_usage_line(w);
                        let reset_label = format_quota_reset_label(w.reset_at.as_deref(), now_ms);
                        let right_pct = if w.unlimited {
                            "Unlimited".to_string()
                        } else {
                            format!("{pct:.0}%")
                        };
                        drawer = drawer.child(
                            div()
                                .v_flex()
                                .gap_1()
                                .p_2p5()
                                .rounded_lg()
                                .bg(theme.secondary)
                                .border_1()
                                .border_color(theme.border)
                                .child(
                                    div()
                                        .h_flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .text_xs()
                                        .child(
                                            div()
                                                .font_medium()
                                                .text_color(theme.foreground)
                                                .truncate()
                                                .child(w.label.clone()),
                                        )
                                        .when(!reset_label.is_empty(), |d| {
                                            d.child(
                                                div()
                                                    .text_size(px(10.))
                                                    .text_color(theme.muted_foreground)
                                                    .font_features(tabular_nums())
                                                    .flex_shrink_0()
                                                    .child(reset_label),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .h(px(6.))
                                        .rounded_full()
                                        .bg(theme.background)
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .h_full()
                                                .w(relative(fill_pct as f32))
                                                .rounded_full()
                                                .bg(bar_color),
                                        ),
                                )
                                .child(
                                    div()
                                        .h_flex()
                                        .items_center()
                                        .justify_between()
                                        .text_size(px(11.))
                                        .font_features(tabular_nums())
                                        .child(
                                            div()
                                                .text_color(theme.muted_foreground)
                                                .child(usage_line),
                                        )
                                        .child(
                                            div()
                                                .font_semibold()
                                                .text_color(bar_color)
                                                .child(right_pct),
                                        ),
                                ),
                        );
                    }
                }

                drawer = drawer.child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_2()
                        .pt_2()
                        .border_t_1()
                        .border_color(theme.border)
                        .child(
                            secondary_pill_button(
                                SharedString::from(format!("cli-rtok-{}", cli.id)),
                                "Refresh Token",
                            )
                            .icon(Icon::new(IconName::RefreshCw).size_3p5())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.refresh_cli_action_async(
                                    "/api/providers/local-cli/refresh",
                                    json!({ "source": sid_refresh_drawer.clone() }),
                                    cx,
                                );
                                cx.notify();
                            })),
                        )
                        .child(if is_ok {
                            Button::new(SharedString::from(format!("cli-signout-{}", cli.id)))
                                .icon(Icon::new(AssetIcon::LogOut).size_3p5())
                                .label("Sign Out")
                                .ghost()
                                .h(px(34.))
                                .px_4()
                                .rounded_full()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.sign_out_cli_async(&sid_signout, cx);
                                    cx.notify();
                                }))
                        } else {
                            Button::new(SharedString::from(format!("cli-login-{}", cli.id)))
                                .icon(Icon::new(AssetIcon::ExternalLink).size_3p5())
                                .label("Sign In")
                                .ghost()
                                .h(px(34.))
                                .px_4()
                                .rounded_full()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.activate_cli_source_async(
                                        &sid_login,
                                        &selected_model_for_login,
                                        false,
                                        cx,
                                    );
                                    cx.notify();
                                }))
                        }),
                );

                card = card.child(drawer);
            }

            list = list.child(card);
        }
        container.child(list)
    }

    pub(super) fn render_mcp_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let servers = self.state.mcp_servers.clone();
        let mcp_endpoint = "/mcp";
        div()
            .v_flex()
            .gap_4()
            .w_full()
            .child(
                div()
                    .v_flex()
                    .gap_1()
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_2()
                            .child(Icon::new(AssetIcon::Server).size_4())
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(theme.foreground)
                                    .child("MCP Server Connections"),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("Scoped Streamable HTTP JSON-RPC endpoint and connected tool servers."),
                    ),
            )
            .child(
                div()
                    .v_flex()
                    .gap_3()
                    .p_4()
                    .rounded_lg()
                    .bg(theme.secondary)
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
                                            .text_sm()
                                            .font_semibold()
                                            .text_color(theme.foreground)
                                            .child("Built-in Aetheria MCP Bridge"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_family(theme.mono_font_family.clone())
                                            .text_color(theme.muted_foreground)
                                            .child("POST / GET / DELETE  /mcp  (JSON-RPC 2.0 + SSE)"),
                                    ),
                            )
                            .child(
                                secondary_pill_button("mcp-copy-endpoint", "Copy Path")
                                    .icon(Icon::new(AssetIcon::Copy).xsmall())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                                            mcp_endpoint.to_string(),
                                        ));
                                        this.set_banner(true, "Copied /mcp endpoint path.");
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .h_flex()
                            .flex_wrap()
                            .gap_2()
                            .children(["ReadOnly", "StudioAuthor", "StudioRender"].into_iter().map(
                                |scope| {
                                    div()
                                        .px_2p5()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(theme.background)
                                        .border_1()
                                        .border_color(theme.border)
                                        .text_xs()
                                        .text_color(theme.secondary_foreground)
                                        .child(scope)
                                },
                            )),
                    ),
            )
            .when(!servers.is_empty(), |el| {
                el.children(servers.into_iter().enumerate().map(|(idx, s)| {
                    let toggle_id = s.id.clone();
                    card_box(cx).child(
                        div()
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
                            ),
                    )
                }))
            })
    }

    pub(super) fn render_account_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let mut container = div().v_flex().gap_4().w_full();

        container = container.child(
            div()
                .v_flex()
                .gap_1()
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_2()
                        .child(Icon::new(IconName::CircleUser).size_4())
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .text_color(theme.foreground)
                                .child("User Account & License"),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("Manage your studio profile, local offline identity, and studio license."),
                ),
        );

        let card = div()
            .v_flex()
            .flex_shrink_0()
            .gap_3()
            .p_4()
            .rounded_lg()
            .bg(theme.secondary)
            .border_1()
            .border_color(theme.border);

        if self.state.account.signed_in {
            let title = if self.state.account.display_name.is_empty() {
                self.state.account.email.clone()
            } else {
                format!(
                    "{} ({})",
                    self.state.account.display_name, self.state.account.email
                )
            };
            container = container.child(
                card.child(
                    div()
                        .h_flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap_3()
                                .child(
                                    div()
                                        .w(px(36.))
                                        .h(px(36.))
                                        .flex_shrink_0()
                                        .rounded_md()
                                        .bg(theme.background)
                                        .border_1()
                                        .border_color(theme.border)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            Icon::new(IconName::CircleUser)
                                                .size_4()
                                                .text_color(theme.foreground),
                                        ),
                                )
                                .child(
                                    div()
                                        .v_flex()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_semibold()
                                                .text_color(theme.foreground)
                                                .child(title),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .child(format!(
                                                    "Active license: {}",
                                                    self.license_plan
                                                )),
                                        ),
                                ),
                        )
                        .child(
                            Button::new("acc-signout")
                                .label("Sign Out")
                                .danger()
                                .small()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.sign_out_account(cx);
                                    cx.notify();
                                })),
                        ),
                ),
            );
        } else {
            container = container.child(
                card.child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .w(px(36.))
                                .h(px(36.))
                                .flex_shrink_0()
                                .rounded_md()
                                .bg(theme.background)
                                .border_1()
                                .border_color(theme.border)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    Icon::new(IconName::ArrowRight)
                                        .size_4()
                                        .text_color(theme.secondary_foreground),
                                ),
                        )
                        .child(
                            div()
                                .v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .text_color(theme.foreground)
                                        .child("Sign In to Aetheria"),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child("Configure your local studio profile and license metadata."),
                                ),
                        ),
                )
                .child(
                    div()
                        .v_flex()
                        .gap_3()
                        .child(
                            div()
                                .v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.secondary_foreground)
                                        .child("Display Name"),
                                )
                                .child(Self::render_input_box(&self.acc_name_input, cx)),
                        )
                        .child(
                            div()
                                .v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.secondary_foreground)
                                        .child("Email Address"),
                                )
                                .child(Self::render_input_box(&self.acc_email_input, cx)),
                        )
                        .child(
                            div()
                                .v_flex()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.secondary_foreground)
                                        .child("License Plan"),
                                )
                                .child(Self::render_input_box(&self.acc_plan_input, cx)),
                        ),
                )
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .justify_between()
                        .pt_2()
                        .border_t_1()
                        .border_color(theme.border)
                        .child(
                            primary_pill_button("acc-signin", "Sign In")
                                .icon(Icon::new(IconName::ArrowRight).xsmall())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.save_local_account(cx);
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div()
                        .h_flex()
                        .items_center()
                        .gap_2()
                        .pt_2()
                        .border_t_1()
                        .border_color(theme.border)
                        .text_size(px(11.))
                        .text_color(theme.muted_foreground)
                        .child(Icon::new(IconName::CircleCheck).size_3())
                        .child("Privacy & Offline Guarantee: Aetheria operates fully offline in local mode without requiring an active account or internet login."),
                ),
            );
        }

        container
    }
}
