use super::*;

impl Render for ChatPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let model_label: SharedString = self
            .state
            .active_model
            .clone()
            .unwrap_or_else(|| "auto".to_string())
            .into();
        let effort_label: SharedString = self.reasoning_effort.clone().into();
        let models = self.available_models.clone();
        let queued_count = self.queue.items.len();
        let attachment_count = self.attachments.len();
        let subagent_count = self.subagents.items.len();
        let streaming = self.state.streaming;
        let show_thinking = self.show_thinking;
        let question_prompt = self.question_card.as_ref().map(|q| q.question.clone());
        let lightbox_title = if self.lightbox.open {
            Some(
                self.lightbox
                    .alt
                    .clone()
                    .or_else(|| self.lightbox.src.clone())
                    .unwrap_or_else(|| "Preview".to_string()),
            )
        } else {
            None
        };
        let last_error = self.last_error.clone();
        let has_messages = !self.state.messages.is_empty();
        let composer_focused = self
            .composer_input
            .as_ref()
            .is_some_and(|c| c.read(cx).focus_handle(cx).is_focused(window));
        let self_for_open = cx.entity();
        let self_for_select = cx.entity();
        let self_for_effort_open = cx.entity();
        let self_for_effort_select = cx.entity();
        let self_for_ctx = cx.entity();
        let used_tokens = self
            .context_instructions_tokens
            .saturating_add(self.context_conversation_tokens);
        let limit_tokens = self.context_limit.max(1);
        let free_tokens = limit_tokens.saturating_sub(used_tokens);
        let ctx_pct = ((used_tokens as f64 / limit_tokens as f64) * 100.0)
            .round()
            .clamp(0.0, 100.0) as u64;
        let inst_frac = (self.context_instructions_tokens as f32 / limit_tokens as f32).clamp(0.0, 1.0);
        let conv_frac = (self.context_conversation_tokens as f32 / limit_tokens as f32)
            .clamp(0.0, (1.0 - inst_frac).max(0.0));
        let used_label = format_token_compact(used_tokens);
        let limit_label = format_token_compact(limit_tokens);
        let inst_label = format_token_compact(self.context_instructions_tokens);
        let conv_label = format_token_compact(self.context_conversation_tokens);
        let free_label = format_token_compact(free_tokens);
        let ctx_tooltip = format!("{used_label} / {limit_label} tokens ({ctx_pct}%)");

        div()
            .id("right-chat-panel")
            .v_flex()
            .size_full()
            .min_w_0()
            .min_h_0()
            .bg(theme.sidebar)
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .justify_between()
                    .h(px(38.))
                    .px_2p5()
                    .gap_1p5()
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(theme.sidebar_border)
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_1p5()
                            .flex_1()
                            .min_w_0()
                            .child(
                                Button::new("chat-close-panel")
                                    .icon(IconName::PanelRightClose)
                                    .ghost()
                                    .xsmall()
                                    .tooltip("Hide Chat Panel")
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(ChatPanelEvent::RequestClosePanel);
                                    })),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(theme.foreground)
                                    .truncate()
                                    .child(self.active_title.clone()),
                            ),
                    )
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_0p5()
                            .flex_shrink_0()
                            .child(
                                Button::new("chat-toggle-thinking")
                                    .icon(if show_thinking {
                                        IconName::Eye
                                    } else {
                                        IconName::EyeOff
                                    })
                                    .ghost()
                                    .xsmall()
                                    .tooltip("Toggle Thinking & Tool Traces")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_thinking = !this.show_thinking;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("chat-compact")
                                    .icon(Icon::new(AssetIcon::Minimize2).size(px(13.)))
                                    .ghost()
                                    .xsmall()
                                    .tooltip("Compact Session")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.compact_session_async(cx);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("chat-search-sessions")
                                    .icon(IconName::Search)
                                    .ghost()
                                    .xsmall()
                                    .tooltip("Search Sessions")
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(ChatPanelEvent::OpenSearchSessions);
                                    })),
                            )
                            .child(
                                Button::new("chat-new")
                                    .icon(Icon::new(AssetIcon::MessageSquarePlus).size(px(14.)))
                                    .ghost()
                                    .xsmall()
                                    .tooltip("New Chat")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.clear_messages();
                                        cx.notify();
                                    })),
                            )
                            .child({
                                let entity = cx.entity().clone();
                                Button::new("chat-session-menu")
                                    .icon(IconName::Ellipsis)
                                    .ghost()
                                    .xsmall()
                                    .tooltip("Session Options")
                                    .dropdown_menu(move |menu, _, _| {
                                        let e_new = entity.clone();
                                        let e_cmp = entity.clone();
                                        let e_srch = entity.clone();
                                        let e_thk = entity.clone();
                                        menu.item(
                                            PopupMenuItem::new("New Chat").on_click(move |_, _, cx| {
                                                e_new.update(cx, |p, cx| {
                                                    p.clear_messages();
                                                    cx.notify();
                                                });
                                            }),
                                        )
                                        .item(
                                            PopupMenuItem::new("Compact Session").on_click(
                                                move |_, _, cx| {
                                                    e_cmp.update(cx, |p, cx| {
                                                        p.compact_session_async(cx);
                                                        cx.notify();
                                                    });
                                                },
                                            ),
                                        )
                                        .item(
                                            PopupMenuItem::new("Search Sessions").on_click(
                                                move |_, _, cx| {
                                                    e_srch.update(cx, |_, cx| {
                                                        cx.emit(ChatPanelEvent::OpenSearchSessions);
                                                    });
                                                },
                                            ),
                                        )
                                        .separator()
                                        .item(
                                            PopupMenuItem::new("Toggle Thinking & Tools").on_click(
                                                move |_, _, cx| {
                                                    e_thk.update(cx, |p, cx| {
                                                        p.show_thinking = !p.show_thinking;
                                                        cx.notify();
                                                    });
                                                },
                                            ),
                                        )
                                    })
                            }),
                    ),
            )
            .when(subagent_count > 0, |el| {
                el.child(
                    div()
                        .h_flex()
                        .items_center()
                        .justify_between()
                        .px_3()
                        .py_1()
                        .bg(theme.sidebar)
                        .border_b_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(format!("Subagents active: {subagent_count}")),
                        ),
                )
            })
            .child(
                div()
                    .id("chat-messages-scroll")
                    .v_flex()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .when(!has_messages && !streaming, |el| {
                        el.items_center().justify_center().p_6().child(
                            div()
                                .v_flex()
                                .items_center()
                                .gap_3()
                                .child(aetheria_emblem(48., cx))
                                .child(
                                    div()
                                        .v_flex()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_semibold()
                                                .text_color(theme.foreground)
                                                .child("Workspace Agent"),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .text_center()
                                                .max_w(px(210.))
                                                .child(
                                                    "Ask anything or provide scene & animation instructions.",
                                                ),
                                        ),
                                ),
                        )
                    })
                    .when(has_messages || streaming, |el| {
                        el.gap_0()
                            .px_4()
                            .py_2()
                            .children(self.state.messages.iter().enumerate().map(|(idx, msg)| {
                                let is_user = msg.role == ChatRole::User;
                                let time_str = format_hhmm(msg.timestamp_ms);
                                let copy_text = msg.content.clone();
                                let duration_str =
                                    self.msg_durations.get(&msg.id).copied().map(format_duration_label);
                                let reasoning_opt = self.msg_reasoning.get(&msg.id).cloned();
                                let steps_opt = self.msg_steps.get(&msg.id).cloned().unwrap_or_default();
                                let msg_id_toggle = msg.id.clone();
                                let is_expanded = self.expanded_work_groups.contains(&msg.id);

                                if is_user {
                                    div()
                                        .v_flex()
                                        .w_full()
                                        .py_2p5()
                                        .gap_1()
                                        .border_b_1()
                                        .border_color(theme.border)
                                        .items_end()
                                        .child(
                                            div()
                                                .max_w(relative(0.92))
                                                .text_size(px(13.))
                                                .text_right()
                                                .text_color(theme.foreground)
                                                .child(msg.content.clone()),
                                        )
                                        .child(
                                            div()
                                                .h_flex()
                                                .items_center()
                                                .gap_1p5()
                                                .font_features(tabular_nums())
                                                .when(!time_str.is_empty(), |d| {
                                                    d.child(
                                                        div()
                                                            .text_size(px(11.))
                                                            .text_color(theme.muted_foreground)
                                                            .child(time_str),
                                                    )
                                                })
                                                .child(
                                                    Button::new(("chat-copy-u", idx))
                                                        .icon(
                                                            Icon::new(AssetIcon::Copy)
                                                                .size(px(12.)),
                                                        )
                                                        .ghost()
                                                        .xsmall()
                                                        .tooltip("Copy message")
                                                        .on_click(cx.listener(
                                                            move |_, _, _, cx| {
                                                                cx.write_to_clipboard(
                                                                    ClipboardItem::new_string(
                                                                        copy_text.clone(),
                                                                    ),
                                                                );
                                                            },
                                                        )),
                                                ),
                                        )
                                        .into_any_element()
                                } else {
                                    let trace_header = if let Some(dur) = &duration_str {
                                        Some(format!("Worked for {dur}"))
                                    } else if !steps_opt.is_empty() {
                                        Some(format!("Worked ({} step)", steps_opt.len()))
                                    } else if reasoning_opt.is_some() {
                                        Some("Reasoning".to_string())
                                    } else {
                                        None
                                    };
                                    div()
                                        .v_flex()
                                        .w_full()
                                        .py_2p5()
                                        .gap_1p5()
                                        .border_b_1()
                                        .border_color(theme.border)
                                        .items_start()
                                        .when(show_thinking, |d| {
                                            d.when_some(trace_header, |d2, label| {
                                                let r_text = reasoning_opt.clone();
                                                let tog = msg_id_toggle.clone();
                                                d2.child(
                                                    div()
                                                        .v_flex()
                                                        .w_full()
                                                        .gap_1()
                                                        .child(
                                                            div()
                                                                .id(("work-group", idx))
                                                                .h_flex()
                                                                .items_center()
                                                                .gap_1()
                                                                .cursor_pointer()
                                                                .text_size(px(12.))
                                                                .text_color(theme.muted_foreground)
                                                                .font_features(tabular_nums())
                                                                .on_click(cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        if !this
                                                                            .expanded_work_groups
                                                                            .remove(&tog)
                                                                        {
                                                                            this.expanded_work_groups
                                                                                .insert(tog.clone());
                                                                        }
                                                                        cx.notify();
                                                                    },
                                                                ))
                                                                .child(label)
                                                                .child(
                                                                    Icon::new(if is_expanded {
                                                                        IconName::ChevronDown
                                                                    } else {
                                                                        IconName::ChevronRight
                                                                    })
                                                                    .size(px(12.))
                                                                    .text_color(
                                                                        theme.muted_foreground,
                                                                    ),
                                                                ),
                                                        )
                                                        .when(is_expanded, |g| {
                                                            let r_show = r_text.clone();
                                                            let st_list = steps_opt.clone();
                                                            g.when_some(r_show, |g2, r| {
                                                                g2.child(
                                                                    div()
                                                                        .pl_2p5()
                                                                        .border_l_2()
                                                                        .border_color(theme.border)
                                                                        .font_family(
                                                                            theme
                                                                                .mono_font_family
                                                                                .clone(),
                                                                        )
                                                                        .text_size(px(12.))
                                                                        .text_color(
                                                                            theme.muted_foreground,
                                                                        )
                                                                        .child(r),
                                                                )
                                                            })
                                                            .when(!st_list.is_empty(), |g2| {
                                                                g2.child(
                                                                    div()
                                                                        .v_flex()
                                                                        .gap_1()
                                                                        .pl_2p5()
                                                                        .border_l_2()
                                                                        .border_color(theme.border)
                                                                        .children(st_list.into_iter().map(
                                                                            |st| {
                                                                                div()
                                                                                    .h_flex()
                                                                                    .items_center()
                                                                                    .gap_1p5()
                                                                                    .font_family(
                                                                                        theme
                                                                                            .mono_font_family
                                                                                            .clone(),
                                                                                    )
                                                                                    .text_size(px(11.))
                                                                                    .text_color(
                                                                                        theme
                                                                                            .muted_foreground,
                                                                                    )
                                                                                    .child(
                                                                                        Icon::new(
                                                                                            AssetIcon::Terminal,
                                                                                        )
                                                                                        .size(px(11.)),
                                                                                    )
                                                                                    .child(st)
                                                                            },
                                                                        )),
                                                                )
                                                            })
                                                        }),
                                                )
                                            })
                                        })
                                        .when(!msg.content.is_empty(), |d| {
                                            d.child(
                                                div()
                                                    .w_full()
                                                    .min_w_0()
                                                    .text_size(px(13.))
                                                    .text_color(theme.foreground)
                                                    .child(
                                                        TextView::markdown(
                                                            ("chat-md", idx),
                                                            msg.content.clone(),
                                                        )
                                                        .selectable(true),
                                                    ),
                                            )
                                        })
                                        .child(
                                            div()
                                                .h_flex()
                                                .items_center()
                                                .gap_2()
                                                .font_features(tabular_nums())
                                                .when(!time_str.is_empty(), |d| {
                                                    d.child(
                                                        div()
                                                            .text_size(px(11.))
                                                            .text_color(theme.muted_foreground)
                                                            .child(time_str),
                                                    )
                                                })
                                                .when_some(duration_str, |d, dur| {
                                                    d.child(
                                                        div()
                                                            .text_size(px(11.))
                                                            .text_color(theme.muted_foreground)
                                                            .child(dur),
                                                    )
                                                })
                                                .when(!copy_text.is_empty(), |d| {
                                                    d.child(
                                                        Button::new(("chat-copy-a", idx))
                                                            .icon(
                                                                Icon::new(AssetIcon::Copy)
                                                                    .size(px(12.)),
                                                            )
                                                            .ghost()
                                                            .xsmall()
                                                            .tooltip("Copy response")
                                                            .on_click(cx.listener(
                                                                move |_, _, _, cx| {
                                                                    cx.write_to_clipboard(
                                                                        ClipboardItem::new_string(
                                                                            copy_text.clone(),
                                                                        ),
                                                                    );
                                                                },
                                                            )),
                                                    )
                                                }),
                                        )
                                        .into_any_element()
                                }
                            }))
                            .when(streaming, |el| {
                                let elapsed_secs = self
                                    .stream_started_ms
                                    .map(|start| now_ms().saturating_sub(start) / 1000)
                                    .unwrap_or(0);
                                let shimmer_fg = theme.foreground;
                                el.child(
                                    div()
                                        .h_flex()
                                        .items_center()
                                        .gap_2()
                                        .py_2()
                                        .font_features(tabular_nums())
                                        .child(DotRingLoader::new(
                                            "chat-thinking-spinner",
                                            shimmer_fg,
                                            16.,
                                        ))
                                        .child(
                                            div().h_flex().items_center().with_animation(
                                                "chat-thinking-shimmer",
                                                Animation::new(std::time::Duration::from_millis(
                                                    1600,
                                                ))
                                                .repeat(),
                                                move |this, delta| {
                                                    let label = "Thinking...";
                                                    let len = label.len() as f32;
                                                    let wave = delta * (len + 6.0) - 3.0;
                                                    this.children(label.chars().enumerate().map(
                                                        |(i, ch)| {
                                                            let dist = (i as f32 - wave).abs();
                                                            let alpha = if dist < 2.5 {
                                                                1.0 - (dist / 2.5) * 0.55
                                                            } else {
                                                                0.42
                                                            };
                                                            div()
                                                                .text_xs()
                                                                .text_color(
                                                                    shimmer_fg.opacity(alpha),
                                                                )
                                                                .child(ch.to_string())
                                                        },
                                                    ))
                                                },
                                            ),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(theme.muted_foreground)
                                                .child(format!("({elapsed_secs}s)")),
                                        ),
                                )
                            })
                    }),
            )
            .when_some(last_error, |el, err| {
                el.child(
                    div()
                        .mx_3()
                        .mb_2()
                        .px_2p5()
                        .py_1p5()
                        .rounded(px(8.))
                        .bg(theme.background)
                        .border_1()
                        .border_color(theme.danger)
                        .text_xs()
                        .text_color(theme.danger)
                        .child(err),
                )
            })
            .when_some(question_prompt, |el, prompt| {
                el.child(
                    div()
                        .h_flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .mx_3()
                        .mb_2()
                        .p_2p5()
                        .rounded(px(10.))
                        .bg(theme.background)
                        .border_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.foreground)
                                .child(format!("Question: {prompt}")),
                        )
                        .child(
                            Button::new("chat-dismiss-q")
                                .xsmall()
                                .ghost()
                                .icon(Icon::new(IconName::Close).size(px(12.)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dismiss_question();
                                    cx.notify();
                                })),
                        ),
                )
            })
            .when_some(lightbox_title, |el, title| {
                el.child(
                    div()
                        .h_flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .mx_3()
                        .mb_2()
                        .p_2p5()
                        .rounded(px(10.))
                        .bg(theme.background)
                        .border_1()
                        .border_color(theme.border)
                        .child(div().text_xs().child(format!("Preview: {title}")))
                        .child(
                            Button::new("chat-close-lightbox")
                                .xsmall()
                                .ghost()
                                .icon(Icon::new(IconName::Close).size(px(12.)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_lightbox();
                                    cx.notify();
                                })),
                        ),
                )
            })
            .when(queued_count > 0 || attachment_count > 0, |el| {
                el.child(
                    div()
                        .h_flex()
                        .flex_wrap()
                        .gap_1p5()
                        .px_3()
                        .py_1p5()
                        .border_t_1()
                        .border_color(theme.border)
                        .when(queued_count > 0, |el| {
                            el.child(status_badge(
                                format!("Queued: {queued_count}"),
                                BadgeVariant::Secondary,
                                cx,
                            ))
                        })
                        .when(attachment_count > 0, |el| {
                            el.child(status_badge(
                                format!("Files: {attachment_count}"),
                                BadgeVariant::Outline,
                                cx,
                            ))
                        }),
                )
            })
            .when(
                self.state.draft.starts_with('/') && !self.state.draft.contains(' '),
                |el| {
                    let q = self.state.draft.to_ascii_lowercase();
                    let matches: Vec<(&'static str, &'static str)> = SLASH_COMMANDS
                        .iter()
                        .copied()
                        .filter(|(c, _)| c.starts_with(&q))
                        .collect();
                    el.when(!matches.is_empty(), |el2| {
                        el2.child(
                            div()
                                .v_flex()
                                .mx_2p5()
                                .p_1p5()
                                .gap_0p5()
                                .rounded(px(10.))
                                .bg(theme.popover)
                                .border_1()
                                .border_color(theme.border)
                                .children(matches.into_iter().enumerate().map(
                                    |(idx, (cmd, desc))| {
                                        div()
                                            .id(("slash-opt", idx))
                                            .h_flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .px_2p5()
                                            .py_1p5()
                                            .rounded(px(6.))
                                            .cursor_pointer()
                                            .text_xs()
                                            .hover(|s| s.bg(theme.list_hover))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.run_slash_command(cmd, window, cx);
                                                cx.notify();
                                            }))
                                            .child(
                                                div()
                                                    .font_semibold()
                                                    .font_family(theme.mono_font_family.clone())
                                                    .text_color(theme.foreground)
                                                    .child(cmd),
                                            )
                                            .child(
                                                div()
                                                    .text_color(theme.muted_foreground)
                                                    .truncate()
                                                    .child(desc),
                                            )
                                    },
                                )),
                        )
                    })
                },
            )
            .child(
                div()
                    .p_2p5()
                    .flex_shrink_0()
                    .bg(theme.sidebar)
                    .child(
                        div()
                            .v_flex()
                            .gap_2()
                            .p_2p5()
                            .rounded(px(12.))
                            .bg(theme.background)
                            .border_1()
                            .border_color(if composer_focused {
                                theme.input
                            } else {
                                theme.border
                            })
                            .child(div().w_full().min_w_0().child(
                                if let Some(composer) = &self.composer_input {
                                    Textarea::new(composer)
                                        .appearance(false)
                                        .bordered(false)
                                        .w_full()
                                        .text_size(px(13.))
                                        .into_any_element()
                                } else {
                                    div()
                                        .px_1()
                                        .py_2()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child("Ask anything, @ for files, / for commands...")
                                        .into_any_element()
                                },
                            ))
                            .child(
                                div()
                                    .h_flex()
                                    .w_full()
                                    .min_w_0()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .h_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                Button::new("chat-attach")
                                                    .icon(
                                                        Icon::new(AssetIcon::Paperclip)
                                                            .size(px(14.)),
                                                    )
                                                    .ghost()
                                                    .xsmall()
                                                    .rounded(ButtonRounded::Size(px(8.)))
                                                    .tooltip("Attach file")
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.attach_files_prompt(cx);
                                                    })),
                                            )
                                            .child(
                                                Popover::new("chat-model-popover")
                                                    .anchor(Anchor::BottomLeft)
                                                    .p_1()
                                                    .open(self.model_menu_open)
                                                    .on_open_change(move |open, _, cx| {
                                                        self_for_open.update(cx, |p, cx| {
                                                            p.model_menu_open = *open;
                                                            cx.notify();
                                                        });
                                                    })
                                                    .trigger(ModelPickerTrigger::new(
                                                        "chat-model-picker",
                                                        model_label.clone(),
                                                    ))
                                                    .content(move |_, _, cx| {
                                                        let t = cx.theme().clone();
                                                        let list = models.clone();
                                                        let entity = self_for_select.clone();
                                                        let active = entity
                                                            .read(cx)
                                                            .state
                                                            .active_model
                                                            .clone()
                                                            .unwrap_or_else(|| "auto".to_string());
                                                        div()
                                                            .id("chat-model-list-scroll")
                                                            .v_flex()
                                                            .w(px(240.))
                                                            .max_h(px(260.))
                                                            .gap_0p5()
                                                            .overflow_y_scrollbar()
                                                            .children(
                                                            list.into_iter().enumerate().map(
                                                                |(idx, name)| {
                                                                    let is_active = name == active;
                                                                    let chosen = name.clone();
                                                                    let e = entity.clone();
                                                                    div()
                                                                        .id(("model-opt", idx))
                                                                        .h_flex()
                                                                        .items_center()
                                                                        .justify_between()
                                                                        .px_2p5()
                                                                        .py_1p5()
                                                                        .rounded(px(6.))
                                                                        .cursor_pointer()
                                                                        .text_xs()
                                                                        .bg(if is_active {
                                                                            t.list_active
                                                                        } else {
                                                                            t.popover
                                                                        })
                                                                        .hover(|s| {
                                                                            s.bg(t.list_hover)
                                                                        })
                                                                        .on_click(
                                                                            move |_, _, cx| {
                                                                                e.update(
                                                                                    cx,
                                                                                    |p, cx| {
                                                                                        p.select_model_async(
                                                                                            chosen
                                                                                                .clone(),
                                                                                            cx,
                                                                                        );
                                                                                        cx.notify();
                                                                                    },
                                                                                );
                                                                            },
                                                                        )
                                                                        .child(name)
                                                                        .when(is_active, |el| {
                                                                            el.child(
                                                                                Icon::new(
                                                                                    IconName::Check,
                                                                                )
                                                                                .size(px(12.)),
                                                                            )
                                                                        })
                                                                },
                                                            ),
                                                        )
                                                    }),
                                            )
                                            .child(
                                                Popover::new("chat-effort-popover")
                                                    .anchor(Anchor::BottomLeft)
                                                    .p_1()
                                                    .open(self.effort_menu_open)
                                                    .on_open_change(move |open, _, cx| {
                                                        self_for_effort_open.update(cx, |p, cx| {
                                                            p.effort_menu_open = *open;
                                                            cx.notify();
                                                        });
                                                    })
                                                    .trigger(ModelPickerTrigger::new(
                                                        "chat-effort-picker",
                                                        effort_label.clone(),
                                                    ))
                                                    .content(move |_, _, cx| {
                                                        let t = cx.theme().clone();
                                                        let entity = self_for_effort_select.clone();
                                                        let active = entity
                                                            .read(cx)
                                                            .reasoning_effort
                                                            .clone();
                                                        div().v_flex().w(px(140.)).gap_0p5().children(
                                                            REASONING_EFFORTS
                                                                .into_iter()
                                                                .enumerate()
                                                                .map(|(idx, eff)| {
                                                                    let is_active = eff == active;
                                                                    let chosen = eff.to_string();
                                                                    let e = entity.clone();
                                                                    div()
                                                                        .id(("effort-opt", idx))
                                                                        .h_flex()
                                                                        .items_center()
                                                                        .justify_between()
                                                                        .px_2p5()
                                                                        .py_1p5()
                                                                        .rounded(px(6.))
                                                                        .cursor_pointer()
                                                                        .text_xs()
                                                                        .bg(if is_active {
                                                                            t.list_active
                                                                        } else {
                                                                            t.popover
                                                                        })
                                                                        .hover(|s| {
                                                                            s.bg(t.list_hover)
                                                                        })
                                                                        .on_click(
                                                                            move |_, _, cx| {
                                                                                e.update(
                                                                                    cx,
                                                                                    |p, cx| {
                                                                                        p.select_effort(
                                                                                            chosen
                                                                                                .clone(),
                                                                                        );
                                                                                        cx.notify();
                                                                                    },
                                                                                );
                                                                            },
                                                                        )
                                                                        .child(eff)
                                                                        .when(is_active, |el| {
                                                                            el.child(
                                                                                Icon::new(
                                                                                    IconName::Check,
                                                                                )
                                                                                .size(px(12.)),
                                                                            )
                                                                        })
                                                                }),
                                                        )
                                                    }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .h_flex()
                                            .items_center()
                                            .gap_2()
                                            .flex_shrink_0()
                                            .child(
                                                Popover::new("chat-context-popover")
                                                    .anchor(Anchor::BottomRight)
                                                    .p_0()
                                                    .open(self.context_menu_open)
                                                    .on_open_change(move |open, _, cx| {
                                                        self_for_ctx.update(cx, |p, cx| {
                                                            if p.context_menu_open != *open {
                                                                p.context_menu_open = *open;
                                                                cx.notify();
                                                            }
                                                        });
                                                    })
                                                    .trigger(ContextRingTrigger::new(
                                                        "chat-context-btn",
                                                        used_tokens,
                                                        limit_tokens,
                                                        ctx_pct,
                                                        ctx_tooltip,
                                                    ))
                                                    .content(move |_, _, cx| {
                                                        let t = cx.theme().clone();
                                                        div()
                                                            .v_flex()
                                                            .w(px(280.))
                                                            .p_4()
                                                            .gap_3()
                                                            .rounded_xl()
                                                            .bg(t.popover)
                                                            .border_1()
                                                            .border_color(t.border)
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .font_semibold()
                                                                    .text_color(t.muted_foreground)
                                                                    .child("Context Window"),
                                                            )
                                                            .child(
                                                                div()
                                                                    .h_flex()
                                                                    .items_center()
                                                                    .justify_between()
                                                                    .text_xs()
                                                                    .font_features(tabular_nums())
                                                                    .child(
                                                                        div()
                                                                            .font_semibold()
                                                                            .text_color(t.foreground)
                                                                            .child(format!("{ctx_pct}% used")),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .text_color(t.muted_foreground)
                                                                            .child(format!("{used_label} of {limit_label} tokens")),
                                                                    ),
                                                            )
                                                            .child(
                                                                div()
                                                                    .h_flex()
                                                                    .w_full()
                                                                    .h(px(6.))
                                                                    .rounded_full()
                                                                    .bg(t.background)
                                                                    .border_1()
                                                                    .border_color(t.border)
                                                                    .overflow_hidden()
                                                                    .when(inst_frac > 0.0, |d| {
                                                                        d.child(
                                                                            div()
                                                                                .h_full()
                                                                                .w(relative(inst_frac))
                                                                                .bg(t.foreground),
                                                                        )
                                                                    })
                                                                    .when(conv_frac > 0.0, |d| {
                                                                        d.child(
                                                                            div()
                                                                                .h_full()
                                                                                .w(relative(conv_frac))
                                                                                .bg(t.muted_foreground),
                                                                        )
                                                                    }),
                                                            )
                                                            .child(
                                                                div()
                                                                    .v_flex()
                                                                    .gap_2()
                                                                    .text_xs()
                                                                    .font_features(tabular_nums())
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
                                                                                            .w(px(8.))
                                                                                            .h(px(8.))
                                                                                            .rounded_full()
                                                                                            .bg(t.foreground),
                                                                                    )
                                                                                    .child(
                                                                                        div()
                                                                                            .text_color(t.secondary_foreground)
                                                                                            .child("Instructions and tools"),
                                                                                    ),
                                                                            )
                                                                            .child(
                                                                                div()
                                                                                    .text_color(t.foreground)
                                                                                    .child(inst_label.clone()),
                                                                            ),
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
                                                                                            .w(px(8.))
                                                                                            .h(px(8.))
                                                                                            .rounded_full()
                                                                                            .bg(t.muted_foreground),
                                                                                    )
                                                                                    .child(
                                                                                        div()
                                                                                            .text_color(t.secondary_foreground)
                                                                                            .child("Conversation"),
                                                                                    ),
                                                                            )
                                                                            .child(
                                                                                div()
                                                                                    .text_color(t.foreground)
                                                                                    .child(conv_label.clone()),
                                                                            ),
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
                                                                                            .w(px(8.))
                                                                                            .h(px(8.))
                                                                                            .rounded_full()
                                                                                            .border_1()
                                                                                            .border_color(t.muted_foreground),
                                                                                    )
                                                                                    .child(
                                                                                        div()
                                                                                            .text_color(t.secondary_foreground)
                                                                                            .child("Free"),
                                                                                    ),
                                                                            )
                                                                            .child(
                                                                                div()
                                                                                    .text_color(t.muted_foreground)
                                                                                    .child(free_label.clone()),
                                                                            ),
                                                                    ),
                                                            )
                                                    }),
                                            )
                                            .child(
                                                Button::new("chat-send")
                                                    .primary()
                                                    .w(px(30.))
                                                    .h(px(30.))
                                                    .rounded(ButtonRounded::Size(px(999.)))
                                                    .icon(
                                                        Icon::new(if streaming {
                                                            AssetIcon::Square
                                                        } else {
                                                            AssetIcon::ArrowUp
                                                        })
                                                        .size(px(if streaming { 12. } else { 15. })),
                                                    )
                                                    .tooltip(if streaming {
                                                        "Stop generation"
                                                    } else {
                                                        "Send message (Enter)"
                                                    })
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        if this.state.streaming {
                                                            this.abort_streaming_async(cx);
                                                            cx.notify();
                                                            return;
                                                        }
                                                        let draft = this
                                                            .composer_input
                                                            .as_ref()
                                                            .map(|i| i.read(cx).value().to_string())
                                                            .unwrap_or_else(|| {
                                                                this.state.draft.clone()
                                                            });
                                                        if !draft.trim().is_empty()
                                                            || !this.attachments.is_empty()
                                                        {
                                                            this.state.draft = draft;
                                                            this.send_draft_async(cx);
                                                            if let Some(input) =
                                                                this.composer_input.clone()
                                                            {
                                                                input.update(cx, |s, cx| {
                                                                    s.set_value("", window, cx)
                                                                });
                                                            }
                                                        }
                                                        cx.notify();
                                                    })),
                                            ),
                                    ),
                            ),
                    ),
            )
    }
}
