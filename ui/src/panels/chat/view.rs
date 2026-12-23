use crate::components::{BadgeVariant, empty_state, panel_header, status_badge};
use crate::engine_bridge::{EngineClient, EngineEvent};
use crate::engine_stub::EngineStub;
use crate::panels::chat::{
    ChatAttachment, ChatMessage, ChatPanelState, ChatRole, ImageLightboxState, PromptQueue,
    QuestionPromptCardState, SubagentBarState,
};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub struct ChatPanel {
    pub state: ChatPanelState,
    pub queue: PromptQueue,
    pub attachments: Vec<ChatAttachment>,
    pub subagents: SubagentBarState,
    pub question_card: Option<QuestionPromptCardState>,
    pub lightbox: ImageLightboxState,
    pub last_error: Option<String>,
    pub engine: Arc<dyn EngineClient>,
    composer_input: Option<Entity<InputState>>,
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
        let composer =
            cx.new(|cx| InputState::new(window, cx).placeholder("Message Aetheria..."));
        let sub =
            cx.subscribe_in(&composer, window, |this, state, event: &InputEvent, window, cx| {
                match event {
                    InputEvent::Change => {
                        this.state.draft = state.read(cx).value().to_string();
                    }
                    InputEvent::PressEnter { secondary: false, shift: false } => {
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
        self.state.streaming = false;
        self.last_error = None;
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

impl Render for ChatPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let model_label = self
            .state
            .active_model
            .as_deref()
            .unwrap_or("Default")
            .to_string();
        let queued_count = self.queue.items.len();
        let attachment_count = self.attachments.len();
        let subagent_count = self.subagents.items.len();
        let streaming = self.state.streaming;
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

        let actions = vec![
            Button::new("chat-clear")
                .xsmall()
                .ghost()
                .label("Clear")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.clear_messages();
                    cx.notify();
                }))
                .into_any_element(),
        ];

        div()
            .flex()
            .flex_col()
            .size_full()
            .min_w_0()
            .bg(theme.background)
            .child(panel_header("Chat", Some(model_label), actions, cx))
            .when(subagent_count > 0, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_row()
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
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap_2()
                    .p_3()
                    .overflow_y_scroll()
                    .when(!has_messages && !streaming, |el| {
                        el.child(empty_state(
                            "Aetheria Agent",
                            "Ask to model, rig, shade, animate, or inspect your scene.",
                            cx,
                        ))
                    })
                    .children(self.state.messages.iter().map(|msg| {
                        let is_user = msg.role == ChatRole::User;
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .p_2()
                            .rounded(px(6.))
                            .bg(if is_user {
                                theme.secondary
                            } else {
                                theme.sidebar
                            })
                            .border_1()
                            .border_color(theme.border)
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(status_badge(
                                        Self::role_label(msg.role),
                                        Self::role_badge_variant(msg.role),
                                        cx,
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(theme.foreground)
                                    .child(msg.content.clone()),
                            )
                    }))
                    .when(streaming, |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .p_2()
                                .child(status_badge("Streaming", BadgeVariant::Default, cx)),
                        )
                    }),
            )
            .when_some(last_error, |el, err| {
                el.child(
                    div()
                        .mx_3()
                        .mb_2()
                        .px_2()
                        .py_1()
                        .rounded(px(4.))
                        .bg(theme.sidebar)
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
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .mx_3()
                        .mb_2()
                        .p_2()
                        .rounded(px(6.))
                        .bg(theme.sidebar)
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
                                .label("Dismiss")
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
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .mx_3()
                        .mb_2()
                        .p_2()
                        .rounded(px(6.))
                        .bg(theme.sidebar)
                        .border_1()
                        .border_color(theme.border)
                        .child(div().text_xs().child(format!("Preview: {title}")))
                        .child(
                            Button::new("chat-close-lightbox")
                                .xsmall()
                                .ghost()
                                .label("Close")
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
                        .flex()
                        .flex_row()
                        .gap_2()
                        .px_3()
                        .py_1()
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
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .p_2()
                    .border_t_1()
                    .border_color(theme.border)
                    .bg(theme.sidebar)
                    .child(div().flex_1().min_w_0().child(
                        if let Some(composer) = &self.composer_input {
                            Input::new(composer).small().into_any_element()
                        } else {
                            div()
                                .px_2()
                                .py_1()
                                .rounded(px(4.))
                                .bg(theme.background)
                                .border_1()
                                .border_color(theme.border)
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(if self.state.draft.is_empty() {
                                    "Message Aetheria...".to_string()
                                } else {
                                    self.state.draft.clone()
                                })
                                .into_any_element()
                        },
                    ))
                    .child(
                        Button::new("chat-send")
                            .primary()
                            .small()
                            .label("Send")
                            .on_click(cx.listener(|this, _, window, cx| {
                                if let Some(input) = &this.composer_input {
                                    this.state.draft = input.read(cx).value().to_string();
                                }
                                if this.send_draft().is_ok() {
                                    if let Some(input) = this.composer_input.clone() {
                                        input.update(cx, |s, cx| s.set_value("", window, cx));
                                    }
                                }
                                cx.notify();
                            })),
                    ),
            )
    }
}
