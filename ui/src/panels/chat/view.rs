use crate::components::{BadgeVariant, aetheria_emblem, status_badge};
use crate::engine_bridge::{EngineClient, EngineEvent};
use crate::engine_stub::EngineStub;
use crate::panels::chat::{
    ChatAttachment, ChatMessage, ChatPanelState, ChatRole, ImageLightboxState, PromptQueue,
    QuestionPromptCardState, SubagentBarState,
};
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::button::{Button, ButtonRounded, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::text::TextView;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Selectable, Sizable as _, StyledExt as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, App, AppContext as _, Context, ElementId, Entity, EventEmitter, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, RenderOnce, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub enum ChatPanelEvent {
    RequestClosePanel,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

const DEFAULT_MODELS: &[&str] = &[
    "Default Model",
    "Claude Sonnet 4.5",
    "Gemini 2.5 Pro",
    "GPT-5",
];

#[derive(IntoElement)]
struct ModelPickerTrigger {
    id: ElementId,
    label: SharedString,
    selected: bool,
    open: bool,
}

impl ModelPickerTrigger {
    fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            selected: false,
            open: false,
        }
    }
}

impl Selectable for ModelPickerTrigger {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }

    fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    fn is_open(&self) -> bool {
        self.open
    }
}

impl RenderOnce for ModelPickerTrigger {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let active = self.open || self.selected;
        div()
            .id(self.id)
            .h(px(26.))
            .px_2p5()
            .h_flex()
            .items_center()
            .gap_1p5()
            .min_w_0()
            .max_w_full()
            .overflow_hidden()
            .rounded_full()
            .bg(if active {
                cx.theme().list_active
            } else {
                cx.theme().secondary
            })
            .border_1()
            .border_color(cx.theme().border)
            .hover(|s| s.bg(cx.theme().list_hover))
            .cursor_pointer()
            .tooltip(|window, cx| Tooltip::new("Select Model").build(window, cx))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .font_medium()
                    .text_color(cx.theme().foreground)
                    .child(self.label),
            )
            .child(
                Icon::new(IconName::ChevronDown)
                    .size(px(12.))
                    .flex_shrink_0()
                    .text_color(cx.theme().muted_foreground),
            )
    }
}

pub struct ChatPanel {
    pub state: ChatPanelState,
    pub queue: PromptQueue,
    pub attachments: Vec<ChatAttachment>,
    pub subagents: SubagentBarState,
    pub question_card: Option<QuestionPromptCardState>,
    pub lightbox: ImageLightboxState,
    pub last_error: Option<String>,
    pub show_thinking: bool,
    pub model_menu_open: bool,
    pub available_models: Vec<String>,
    pub engine: Arc<dyn EngineClient>,
    composer_input: Option<Entity<TextareaState>>,
    _subscriptions: Vec<Subscription>,
}

impl ChatPanel {
    pub fn new() -> Self {
        Self::with_engine(Arc::new(EngineStub::new()))
    }

    pub fn with_engine(engine: Arc<dyn EngineClient>) -> Self {
        Self {
            state: ChatPanelState::default(),
            queue: PromptQueue::default(),
            attachments: Vec::new(),
            subagents: SubagentBarState::default(),
            question_card: None,
            lightbox: ImageLightboxState::default(),
            last_error: None,
            show_thinking: true,
            model_menu_open: false,
            available_models: DEFAULT_MODELS.iter().map(|s| s.to_string()).collect(),
            engine,
            composer_input: None,
            _subscriptions: Vec::new(),
        }
    }

    pub fn with_composer(
        engine: Arc<dyn EngineClient>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut panel = Self::with_engine(engine);
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("Ask anything, type @ to mention files, / for commands...")
                .auto_grow(2, 6)
        });
        let sub =
            cx.subscribe_in(&composer, window, |this, state, event: &InputEvent, window, cx| {
                match event {
                    InputEvent::Change => {
                        this.state.draft = state.read(cx).value().to_string();
                    }
                    InputEvent::PressEnter {
                        secondary: false,
                        shift: false,
                    } => {
                        this.state.draft = state.read(cx).value().to_string();
                        if this.send_draft().is_ok() {
                            state.update(cx, |s, cx| s.set_value("", window, cx));
                        }
                        cx.notify();
                    }
                    _ => {}
                }
            });
        panel.composer_input = Some(composer);
        panel._subscriptions.push(sub);
        panel
    }

    pub fn ensure_session(&mut self) -> Result<String, String> {
        if let Some(sid) = &self.state.session_id {
            return Ok(sid.clone());
        }
        let res = self.engine.create_session("New Studio Session");
        let sid = match res {
            Ok(val) => val
                .get("id")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| "default".to_string()),
            Err(_) => "default".to_string(),
        };
        self.state.session_id = Some(sid.clone());
        Ok(sid)
    }

    pub fn send_draft(&mut self) -> Result<(), String> {
        let prompt = self.state.draft.trim().to_string();
        if prompt.is_empty() && self.attachments.is_empty() {
            return Ok(());
        }
        let sid = self.ensure_session()?;
        self.state.messages.push(ChatMessage {
            id: format!("msg-{}", self.state.messages.len() + 1),
            role: ChatRole::User,
            content: prompt.clone(),
            timestamp_ms: now_ms(),
        });
        match self.engine.send_prompt(&sid, &prompt) {
            Ok(_) => {
                self.last_error = None;
                self.state.draft.clear();
                self.attachments.clear();
                self.state.streaming = true;
                Ok(())
            }
            Err(err) => {
                self.last_error = Some(err.clone());
                self.state.streaming = false;
                Err(err)
            }
        }
    }

    pub fn clear_messages(&mut self) {
        self.state.messages.clear();
        self.state.session_id = None;
        self.state.streaming = false;
        self.last_error = None;
    }

    pub fn select_model(&mut self, model: String) {
        self.state.active_model = Some(model);
        self.model_menu_open = false;
    }

    pub fn apply_engine_event(&mut self, event: &EngineEvent) {
        let kind = event.kind.as_str();
        if kind == "session.delta" || kind == "message.part.updated" {
            let text = event
                .payload
                .get("text")
                .or_else(|| event.payload.get("delta"))
                .or_else(|| event.payload.get("part").and_then(|p| p.get("text")))
                .and_then(|v| v.as_str());
            if let Some(text) = text {
                if let Some(last) = self.state.messages.last_mut() {
                    if last.role == ChatRole::Assistant {
                        last.content.push_str(text);
                        return;
                    }
                }
                self.state.messages.push(ChatMessage {
                    id: format!("msg-{}", self.state.messages.len() + 1),
                    role: ChatRole::Assistant,
                    content: text.to_string(),
                    timestamp_ms: now_ms(),
                });
            }
        } else if kind == "session.idle" || kind == "session.error" || kind == "session.completed" {
            self.state.streaming = false;
            if kind == "session.error" {
                self.last_error = event
                    .payload
                    .get("error")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
            }
        }
    }

    pub fn dismiss_question(&mut self) {
        self.question_card = None;
    }

    pub fn close_lightbox(&mut self) {
        self.lightbox.close();
    }

    fn role_label(role: ChatRole) -> &'static str {
        match role {
            ChatRole::User => "You",
            ChatRole::Assistant => "Aetheria",
            ChatRole::System => "System",
        }
    }

    fn role_badge_variant(role: ChatRole) -> BadgeVariant {
        match role {
            ChatRole::User => BadgeVariant::Default,
            ChatRole::Assistant => BadgeVariant::Secondary,
            ChatRole::System => BadgeVariant::Outline,
        }
    }
}

impl Default for ChatPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl EventEmitter<ChatPanelEvent> for ChatPanel {}

impl Render for ChatPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let model_label: SharedString = self
            .state
            .active_model
            .clone()
            .unwrap_or_else(|| "Default Model".to_string())
            .into();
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
        let has_draft = !self.state.draft.trim().is_empty();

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
                    .h(px(36.))
                    .px_3()
                    .gap_2()
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(theme.sidebar_border)
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(AssetIcon::Bot)
                                    .size(px(15.))
                                    .text_color(theme.secondary_foreground),
                            )
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded(px(6.))
                                    .bg(theme.secondary)
                                    .border_1()
                                    .border_color(theme.border)
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(theme.foreground)
                                    .child("Chat"),
                            ),
                    )
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                gpui_kit::base::Button::new("chat-toggle-thinking")
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .w(px(24.))
                                    .h(px(24.))
                                    .rounded(px(6.))
                                    .cursor_pointer()
                                    .bg(if show_thinking {
                                        theme.warning
                                    } else {
                                        theme.secondary
                                    })
                                    .border_1()
                                    .border_color(if show_thinking {
                                        theme.warning
                                    } else {
                                        theme.border
                                    })
                                    .text_color(if show_thinking {
                                        theme.warning_foreground
                                    } else {
                                        theme.secondary_foreground
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_thinking = !this.show_thinking;
                                        cx.notify();
                                    }))
                                    .tooltip(|w, cx| {
                                        Tooltip::new("Toggle Thinking & Tool Traces").build(w, cx)
                                    })
                                    .child(Icon::new(AssetIcon::Sparkles).size(px(13.))),
                            )
                            .child(
                                Button::new("chat-new")
                                    .icon(Icon::new(AssetIcon::Plus).size(px(14.)))
                                    .ghost()
                                    .xsmall()
                                    .tooltip("New Chat")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.clear_messages();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("chat-close-panel")
                                    .icon(Icon::new(AssetIcon::PanelRightClose).size(px(14.)))
                                    .ghost()
                                    .xsmall()
                                    .tooltip("Hide Chat Panel")
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(ChatPanelEvent::RequestClosePanel);
                                    })),
                            ),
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
                        el.gap_2().p_3().children(
                            self.state.messages.iter().enumerate().map(|(idx, msg)| {
                                let is_user = msg.role == ChatRole::User;
                                div()
                                    .v_flex()
                                    .gap_1p5()
                                    .p_2p5()
                                    .rounded(px(10.))
                                    .bg(if is_user {
                                        theme.secondary
                                    } else {
                                        theme.background
                                    })
                                    .border_1()
                                    .border_color(theme.border)
                                    .child(
                                        div().h_flex().items_center().gap_2().child(status_badge(
                                            Self::role_label(msg.role),
                                            Self::role_badge_variant(msg.role),
                                            cx,
                                        )),
                                    )
                                    .child(
                                        TextView::markdown(("chat-md", idx), msg.content.clone())
                                            .selectable(true),
                                    )
                            }),
                        )
                        .when(streaming, |el| {
                            el.child(
                                div()
                                    .h_flex()
                                    .items_center()
                                    .gap_2()
                                    .p_2()
                                    .child(status_badge("Streaming...", BadgeVariant::Default, cx)),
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
            .child(
                div()
                    .p_3()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(theme.sidebar_border)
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
                                        .child(
                                            "Ask anything, type @ to mention files, / for commands...",
                                        )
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
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                Button::new("chat-attach")
                                                    .icon(
                                                        Icon::new(AssetIcon::Paperclip)
                                                            .size(px(14.)),
                                                    )
                                                    .secondary()
                                                    .xsmall()
                                                    .rounded(ButtonRounded::Size(px(8.)))
                                                    .tooltip("Attach file"),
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
                                                            .unwrap_or_else(|| {
                                                                "Default Model".to_string()
                                                            });
                                                        div().v_flex().w(px(220.)).gap_0p5().children(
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
                                                                                        p.select_model(
                                                                                            chosen
                                                                                                .clone(),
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
                                            ),
                                    )
                                    .child(
                                        Button::new("chat-send")
                                            .when(has_draft, |b| b.primary())
                                            .when(!has_draft, |b| b.secondary())
                                            .w(px(32.))
                                            .h(px(32.))
                                            .rounded(ButtonRounded::Size(px(999.)))
                                            .icon(Icon::new(AssetIcon::Send).size(px(14.)))
                                            .tooltip("Send message (Enter)")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                if let Some(input) = &this.composer_input {
                                                    this.state.draft =
                                                        input.read(cx).value().to_string();
                                                }
                                                if this.send_draft().is_ok() {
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
            )
    }
}
