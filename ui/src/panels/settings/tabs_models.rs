use super::*;

impl SettingsPanel {
    pub(super) fn render_models_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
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
                                .child(Icon::new(IconName::Cpu).size_4())
                                .child(
                                    div()
                                        .text_sm()
                                        .font_semibold()
                                        .text_color(theme.foreground)
                                        .child("Language Model Routing & Provider Catalogs"),
                                ),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("Manage provider credentials, API endpoints, and fallback model priority order."),
                        ),
                )
                .child(
                    div()
                        .h_flex()
                        .gap_2()
                        .child(
                            icon_pill_button(
                                "settings-refresh-providers",
                                IconName::RefreshCw,
                                "Refresh providers",
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.refresh_providers_async(cx);
                                cx.notify();
                            })),
                        )
                        .when(!self.state.show_provider_form, |this| {
                            this.child(
                                primary_pill_button("settings-add-provider", "Add Provider")
                                    .icon(Icon::new(IconName::Plus).xsmall())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_new_provider_form();
                                        cx.notify();
                                    })),
                            )
                        }),
                ),
        );

        if self.state.show_provider_form {
            let search_q = self
                .prov_model_search_input
                .as_ref()
                .map(|s| s.read(cx).value().trim().to_ascii_lowercase())
                .unwrap_or_default();
            let mut catalog: Vec<String> = Vec::new();
            for m in &self.selected_models {
                if !catalog.contains(m) {
                    catalog.push(m.clone());
                }
            }
            for m in &self.fetched_models {
                if !catalog.contains(m) {
                    catalog.push(m.clone());
                }
            }
            let total_catalog = catalog.len();
            let filtered_catalog: Vec<String> = catalog
                .into_iter()
                .filter(|m| !self.prov_free_only || is_free_model(m))
                .filter(|m| search_q.is_empty() || m.to_ascii_lowercase().contains(&search_q))
                .collect();
            let header_name = self.state.draft.label.clone();
            let header_url = self.state.draft.base_url.clone();

            let mut form = card_box(cx).gap_4().p_5();
            form = form.child(
                div()
                    .h_flex()
                    .items_start()
                    .justify_between()
                    .gap_3()
                    .pb_3()
                    .border_b_1()
                    .border_color(theme.border)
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
                                        Icon::new(AssetIcon::SlidersHorizontal)
                                            .size_3p5()
                                            .text_color(theme.secondary_foreground),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .text_color(theme.foreground)
                                            .child(if self.editing_provider_id.is_some() {
                                                format!("Configure Provider: {header_name}")
                                            } else {
                                                "Add Model Provider".to_string()
                                            }),
                                    ),
                            )
                            .when(!header_url.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_xs()
                                        .font_family(theme.mono_font_family.clone())
                                        .text_color(theme.muted_foreground)
                                        .truncate()
                                        .child(header_url),
                                )
                            }),
                    )
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child("Select active models below"),
                            )
                            .child(
                                Button::new("prov-form-close")
                                    .icon(Icon::new(IconName::Close).xsmall())
                                    .ghost()
                                    .xsmall()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.state.show_provider_form = false;
                                        this.editing_provider_id = None;
                                        cx.notify();
                                    })),
                            ),
                    ),
            );

            let mut presets_row = div()
                .h_flex()
                .flex_wrap()
                .items_center()
                .gap_1()
                .p_1()
                .rounded_full()
                .bg(theme.background)
                .border_1()
                .border_color(theme.border);
            for (pid, label, default_url) in provider_presets() {
                let selected = self.selected_preset == *pid;
                let pid_s = (*pid).to_string();
                let label_s = (*label).to_string();
                let url_s = (*default_url).to_string();
                presets_row = presets_row.child(
                    Button::new(SharedString::from(format!("preset-{pid_s}")))
                        .label(*label)
                        .when(selected, |b| b.secondary())
                        .when(!selected, |b| b.ghost())
                        .h(px(30.))
                        .px_3()
                        .rounded(ButtonRounded::Size(px(999.)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.select_preset(&pid_s, &label_s, &url_s, window, cx);
                            cx.notify();
                        })),
                );
            }
            form = form.child(presets_row);

            form = form.child(
                div()
                    .v_flex()
                    .gap_3()
                    .child(
                        div()
                            .h_flex()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.secondary_foreground)
                                            .child("Display Name"),
                                    )
                                    .child(Self::render_input_box(&self.prov_name_input, cx)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.secondary_foreground)
                                            .child("Base URL"),
                                    )
                                    .child(Self::render_input_box(&self.prov_url_input, cx)),
                            ),
                    )
                    .child(
                        div()
                            .h_flex()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.secondary_foreground)
                                            .child("API Key"),
                                    )
                                    .child(Self::render_input_box(&self.prov_key_input, cx)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.secondary_foreground)
                                            .child("Primary Model Override"),
                                    )
                                    .child(Self::render_input_box(&self.prov_model_input, cx)),
                            ),
                    ),
            );

            let mut routing_chips = div().h_flex().flex_wrap().gap_2();
            if self.selected_models.is_empty() {
                routing_chips = routing_chips.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("No models selected yet. Fetch or pick models below."),
                );
            } else {
                for (r_ix, mid) in self.selected_models.iter().enumerate() {
                    let mid_rm = mid.clone();
                    let badge = if r_ix == 0 {
                        "Primary".to_string()
                    } else {
                        format!("Fallback #{r_ix}")
                    };
                    routing_chips = routing_chips.child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_1p5()
                            .px_2p5()
                            .py_1()
                            .rounded_full()
                            .bg(theme.secondary)
                            .border_1()
                            .border_color(if r_ix == 0 {
                                theme.input
                            } else {
                                theme.border
                            })
                            .child(
                                Icon::new(AssetIcon::GripVertical)
                                    .size_3()
                                    .text_color(theme.muted_foreground),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .font_features(tabular_nums())
                                    .text_color(theme.muted_foreground)
                                    .child(format!("#{}", r_ix + 1)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_medium()
                                    .font_family(theme.mono_font_family.clone())
                                    .text_color(theme.foreground)
                                    .max_w(px(190.))
                                    .truncate()
                                    .child(mid.clone()),
                            )
                            .child(
                                div()
                                    .px_1p5()
                                    .py(px(1.))
                                    .rounded_sm()
                                    .bg(theme.background)
                                    .border_1()
                                    .border_color(theme.border)
                                    .text_size(px(10.))
                                    .text_color(theme.secondary_foreground)
                                    .child(badge),
                            )
                            .child(
                                Button::new(SharedString::from(format!("rm-up-{r_ix}")))
                                    .icon(Icon::new(IconName::ChevronUp).size_3())
                                    .ghost()
                                    .xsmall()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.move_selected_model(r_ix, -1);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new(SharedString::from(format!("rm-dn-{r_ix}")))
                                    .icon(Icon::new(IconName::ChevronDown).size_3())
                                    .ghost()
                                    .xsmall()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.move_selected_model(r_ix, 1);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new(SharedString::from(format!("rm-x-{r_ix}")))
                                    .icon(Icon::new(IconName::Close).size_3())
                                    .ghost()
                                    .xsmall()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_selected_model(mid_rm.clone());
                                        cx.notify();
                                    })),
                            ),
                    );
                }
            }

            form = form.child(
                div()
                    .v_flex()
                    .gap_3()
                    .p_4()
                    .rounded_xl()
                    .bg(theme.background)
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Icon::new(AssetIcon::Sparkles)
                                            .size_3p5()
                                            .text_color(theme.secondary_foreground),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(theme.foreground)
                                            .font_features(tabular_nums())
                                            .child(format!(
                                                "Routing Priority ({})",
                                                self.selected_models.len()
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(theme.muted_foreground)
                                    .child("Use arrows to reorder"),
                            ),
                    )
                    .child(routing_chips),
            );

            form = form.child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::Bot)
                                    .size_3p5()
                                    .text_color(theme.secondary_foreground),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(theme.foreground)
                                    .font_features(tabular_nums())
                                    .child(format!(
                                        "Available Models ({} / {total_catalog})",
                                        filtered_catalog.len()
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("prov-filter-free")
                                    .label(if self.prov_free_only {
                                        "Free Only"
                                    } else {
                                        "All Models"
                                    })
                                    .secondary()
                                    .small()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.prov_free_only = !this.prov_free_only;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("prov-select-free")
                                    .icon(Icon::new(IconName::Check).xsmall())
                                    .label("Select All Free")
                                    .secondary()
                                    .small()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.select_all_free_models();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .w(px(180.))
                                    .child(Self::render_input_box(&self.prov_model_search_input, cx)),
                            )
                            .child(
                                secondary_pill_button("prov-fetch-models", "Sync from API")
                                    .icon(Icon::new(IconName::RefreshCw).xsmall())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.fetch_models_for_form_async(cx);
                                        cx.notify();
                                    })),
                            ),
                    ),
            );

            let mut grid_rows = div().v_flex().gap_2p5().w_full();
            for (row_ix, chunk) in filtered_catalog.chunks(3).enumerate() {
                let mut row_el = div().h_flex().w_full().gap_2p5();
                for (col_ix, mid) in chunk.iter().enumerate() {
                    let sel_pos = self.selected_models.iter().position(|m| m == mid);
                    let is_sel = sel_pos.is_some();
                    let is_free = is_free_model(mid);
                    let family = model_family_tag(mid);
                    let mid_click = mid.clone();
                    let sub_status = match sel_pos {
                        Some(0) => "Primary active".to_string(),
                        Some(n) => format!("Fallback #{n}"),
                        None => "Click to select".to_string(),
                    };
                    row_el = row_el.child(
                        div()
                            .id(SharedString::from(format!("mcard-{row_ix}-{col_ix}")))
                            .flex_1()
                            .min_w_0()
                            .h_flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .p_3()
                            .rounded_lg()
                            .cursor_pointer()
                            .bg(theme.background)
                            .border_1()
                            .border_color(if is_sel { theme.input } else { theme.border })
                            .hover(|s| s.bg(theme.list_hover))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_selected_model(mid_click.clone());
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_xs()
                                                    .font_semibold()
                                                    .font_family(theme.mono_font_family.clone())
                                                    .text_color(theme.foreground)
                                                    .child(mid.clone()),
                                            )
                                            .when(is_free, |d| {
                                                d.child(
                                                    div()
                                                        .px_1p5()
                                                        .py(px(1.))
                                                        .rounded_sm()
                                                        .bg(theme.secondary)
                                                        .border_1()
                                                        .border_color(theme.border)
                                                        .text_size(px(9.))
                                                        .font_semibold()
                                                        .text_color(theme.foreground)
                                                        .child("FREE"),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .px_1p5()
                                                    .py(px(1.))
                                                    .rounded_sm()
                                                    .bg(theme.secondary)
                                                    .border_1()
                                                    .border_color(theme.border)
                                                    .text_size(px(10.))
                                                    .text_color(theme.secondary_foreground)
                                                    .child(family),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(10.))
                                                    .text_color(if is_sel {
                                                        theme.foreground
                                                    } else {
                                                        theme.muted_foreground
                                                    })
                                                    .child(sub_status),
                                            ),
                                    ),
                            )
                            .when(is_sel, |d| {
                                d.child(
                                    Icon::new(IconName::Check)
                                        .size_3p5()
                                        .flex_shrink_0()
                                        .text_color(theme.foreground),
                                )
                            }),
                    );
                }
                for _ in chunk.len()..3 {
                    row_el = row_el.child(div().flex_1().min_w_0());
                }
                grid_rows = grid_rows.child(row_el);
            }

            form = form.child(
                div()
                    .id("prov-model-grid-scroll")
                    .w_full()
                    .max_h(px(340.))
                    .overflow_y_scrollbar()
                    .child(grid_rows),
            );

            if let Some((ok, msg)) = &self.provider_test_msg {
                form = form.child(
                    div()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(theme.background)
                        .border_1()
                        .border_color(if *ok { theme.input } else { theme.danger })
                        .text_xs()
                        .text_color(theme.foreground)
                        .child(msg.clone()),
                );
            }

            form = form.child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .pt_3()
                    .border_t_1()
                    .border_color(theme.border)
                    .child(
                        Button::new("prov-test-conn")
                            .icon(Icon::new(AssetIcon::Wifi).xsmall())
                            .label("Test Connection")
                            .secondary()
                            .small()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.test_provider_form_async(cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .h_flex()
                            .gap_2()
                            .child(
                                Button::new("prov-cancel")
                                    .label("Cancel")
                                    .secondary()
                                    .small()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.state.show_provider_form = false;
                                        this.editing_provider_id = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("prov-save")
                                    .icon(Icon::new(IconName::Check).xsmall())
                                    .label("Save Provider")
                                    .primary()
                                    .small()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if let Some(inp) = &this.prov_name_input {
                                            this.state.draft.label =
                                                inp.read(cx).value().to_string();
                                        }
                                        if let Some(inp) = &this.prov_url_input {
                                            this.state.draft.base_url =
                                                inp.read(cx).value().to_string();
                                        }
                                        if let Some(inp) = &this.prov_key_input {
                                            this.state.draft.api_key =
                                                inp.read(cx).value().to_string();
                                        }
                                        if let Some(inp) = &this.prov_model_input {
                                            this.state.draft.model =
                                                inp.read(cx).value().to_string();
                                        }
                                        this.save_provider_draft();
                                        cx.emit(SettingsPanelEvent::ProviderUpdated);
                                        for maybe in [
                                            this.prov_name_input.clone(),
                                            this.prov_url_input.clone(),
                                            this.prov_key_input.clone(),
                                            this.prov_model_input.clone(),
                                        ] {
                                            if let Some(inp) = maybe {
                                                inp.update(cx, |s, cx| {
                                                    s.set_value("", window, cx)
                                                });
                                            }
                                        }
                                        cx.notify();
                                    })),
                            ),
                    ),
            );
            container = container.child(form);
        }

        let cloud_providers: Vec<(usize, &ProviderItem)> = self
            .providers_list
            .iter()
            .enumerate()
            .filter(|(_, item)| !item.is_cli)
            .collect();
        if cloud_providers.is_empty() {
            container = container.child(card_box(cx).child(empty_state(
                "No providers configured",
                "Click Add Provider or refresh to load providers from the engine.",
                cx,
            )));
        } else {
            let mut list = div().v_flex().gap_3();
            for (p_idx, item) in cloud_providers {
                let item_for_edit = item.clone();
                let item_for_ping = item.clone();
                let id_toggle = item.id.clone();
                let id_del = item.id.clone();
                let ping_busy = self.prov_ping_busy.as_deref() == Some(item.id.as_str());
                let pool_items = if !item.models.is_empty() {
                    item.models.clone()
                } else if !item.model.is_empty() {
                    vec![item.model.clone()]
                } else {
                    vec!["auto".to_string()]
                };
                let pool_label = format!(
                    "Model Pool ({}): {}",
                    pool_items.len(),
                    pool_items.join(", ")
                );
                let url_text = if item.base_url.is_empty() {
                    "Local CLI Bridge".to_string()
                } else {
                    item.base_url.clone()
                };

                list = list.child(
                    div()
                        .h_flex()
                        .items_start()
                        .justify_between()
                        .gap_4()
                        .p_4()
                        .rounded_xl()
                        .bg(theme.secondary)
                        .border_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .h_flex()
                                .items_start()
                                .gap_3()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .v_flex()
                                        .gap_1()
                                        .flex_shrink_0()
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "prov-up-{}",
                                                item.id
                                            )))
                                            .icon(Icon::new(IconName::ChevronUp).size_3())
                                            .ghost()
                                            .xsmall()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.move_provider_priority(p_idx, -1);
                                                cx.notify();
                                            })),
                                        )
                                        .child(
                                            Button::new(SharedString::from(format!(
                                                "prov-dn-{}",
                                                item.id
                                            )))
                                            .icon(Icon::new(IconName::ChevronDown).size_3())
                                            .ghost()
                                            .xsmall()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.move_provider_priority(p_idx, 1);
                                                cx.notify();
                                            })),
                                        ),
                                )
                                .child(
                                    div().pt_1().flex_shrink_0().child(
                                        Switch::new(SharedString::from(format!(
                                            "prov-toggle-{}",
                                            item.id
                                        )))
                                        .checked(item.active)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.toggle_provider(&id_toggle);
                                            cx.emit(SettingsPanelEvent::ProviderUpdated);
                                            cx.notify();
                                        })),
                                    ),
                                )
                                .child(
                                    div()
                                        .v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_1p5()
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
                                                        .child(item.name.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .px_2()
                                                        .py(px(1.))
                                                        .rounded_md()
                                                        .bg(theme.background)
                                                        .border_1()
                                                        .border_color(theme.border)
                                                        .text_size(px(11.))
                                                        .text_color(theme.secondary_foreground)
                                                        .child(item.provider_type.clone()),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_family(theme.mono_font_family.clone())
                                                .text_color(theme.muted_foreground)
                                                .truncate()
                                                .child(url_text),
                                        )
                                        .child(
                                            div()
                                                .mt_1()
                                                .px_2p5()
                                                .py_2()
                                                .rounded_lg()
                                                .bg(theme.background)
                                                .border_1()
                                                .border_color(theme.border)
                                                .font_family(theme.mono_font_family.clone())
                                                .text_size(px(11.))
                                                .text_color(theme.secondary_foreground)
                                                .child(pool_label),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap_2()
                                .flex_shrink_0()
                                .child(
                                    Button::new(SharedString::from(format!(
                                        "prov-ping-{}",
                                        item.id
                                    )))
                                    .icon(Icon::new(AssetIcon::Wifi).xsmall())
                                    .label(if ping_busy { "Pinging..." } else { "Test Ping" })
                                    .secondary()
                                    .h(px(34.))
                                    .px_4()
                                    .rounded_full()
                                    .bg(theme.background)
                                    .border_1()
                                    .border_color(theme.input)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.ping_provider_card_async(&item_for_ping, cx);
                                        cx.notify();
                                    })),
                                )
                                .when(!item.is_cli, |this| {
                                    this.child(
                                        Button::new(SharedString::from(format!(
                                            "prov-edit-{}",
                                            item.id
                                        )))
                                        .icon(Icon::new(AssetIcon::SlidersHorizontal).xsmall())
                                        .label("Configure")
                                        .secondary()
                                        .h(px(34.))
                                        .px_4()
                                        .rounded_full()
                                        .bg(theme.background)
                                        .border_1()
                                        .border_color(theme.input)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_edit_provider_form(
                                                &item_for_edit,
                                                window,
                                                cx,
                                            );
                                            cx.notify();
                                        })),
                                    )
                                    .child(
                                        Button::new(SharedString::from(format!(
                                            "prov-del-{}",
                                            item.id
                                        )))
                                        .icon(Icon::new(AssetIcon::Trash).xsmall())
                                        .ghost()
                                        .w(px(34.))
                                        .h(px(34.))
                                        .rounded_full()
                                        .tooltip("Delete provider")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.delete_provider(&id_del);
                                            cx.emit(SettingsPanelEvent::ProviderUpdated);
                                            cx.notify();
                                        })),
                                    )
                                }),
                        ),
                );
            }
            container = container.child(list);
        }

        container.child(
            div()
                .h_flex()
                .items_start()
                .gap_3()
                .p_4()
                .rounded_lg()
                .bg(theme.secondary)
                .border_1()
                .border_color(theme.border)
                .child(
                    Icon::new(IconName::Info)
                        .size_4()
                        .flex_shrink_0()
                        .mt_0p5()
                        .text_color(theme.secondary_foreground),
                )
                .child(
                    div()
                        .v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(theme.foreground)
                                .child("Automatic Fallback Routing"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("When executing tasks, Aetheria routes to the primary active model. If an endpoint encounters rate limits or errors, it falls back sequentially to subsequent models in the pool without interrupting your workflow."),
                        ),
                ),
        )
    }

}
