use crate::engine_bridge::{EngineClient, EngineEvent};
use crate::engine_stub::EngineStub;
use crate::panels::chat::{
    ChatAttachment, ChatMessage, ChatPanelState, ChatRole, ImageLightboxState, PromptQueue,
    QuestionPromptCardState, SubagentBarState,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Context, IntoElement, ParentElement as _, Render, Styled as _, Window, div};
use std::sync::Arc;

pub struct ChatPanel {
    pub state: ChatPanelState,
    pub queue: PromptQueue,
    pub attachments: Vec<ChatAttachment>,
    pub subagents: SubagentBarState,
    pub question_card: Option<QuestionPromptCardState>,
    pub lightbox: ImageLightboxState,
    pub engine: Arc<dyn EngineClient>,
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
            engine,
        }
    }

    pub fn send_draft(&mut self) -> Result<(), String> {
        let prompt = self.state.draft.trim().to_string();
        if prompt.is_empty() && self.attachments.is_empty() {
            return Ok(());
        }
        let sid = self
            .state
            .session_id
            .clone()
            .unwrap_or_else(|| "default".to_string());
        let _ = self.engine.send_prompt(&sid, &prompt)?;
        self.state.draft.clear();
        self.attachments.clear();
        self.state.streaming = true;
        Ok(())
    }

    pub fn apply_engine_event(&mut self, event: &EngineEvent) {
        if event.event_type == "session.delta" || event.event_type == "message.part.updated" {
            if let Some(text) = event.payload.get("text").and_then(|v| v.as_str()) {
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
                });
            }
        } else if event.event_type == "session.idle" || event.event_type == "session.error" {
            self.state.streaming = false;
        }
    }

    pub fn dismiss_question(&mut self) {
        self.question_card = None;
    }

    pub fn close_lightbox(&mut self) {
        self.lightbox.open = false;
    }

    fn role_label(role: ChatRole) -> &'static str {
        match role {
            ChatRole::User => "You",
            ChatRole::Assistant => "Aetheria",
            ChatRole::System => "System",
        }
    }
}

impl Default for ChatPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for ChatPanel {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let model_label = self
            .state
            .active_model
            .as_deref()
            .unwrap_or("Default Model")
            .to_string();
        let queued_count = self.queue.items.len();
        let attachment_count = self.attachments.len();
        let subagent_count = self.subagents.entries.len();
        let streaming = self.state.streaming;
        let has_question = self.question_card.is_some();
        let lightbox_open = self.lightbox.open;

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .p_2()
                    .child(div().text_sm().font_semibold().child("Chat"))
                    .child(div().text_xs().child(model_label)),
            )
            .when(subagent_count > 0, |el| {
                el.child(
                    div()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .child(format!("Subagents: {subagent_count}")),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap_2()
                    .p_2()
                    .overflow_hidden()
                    .children(self.state.messages.iter().map(|msg| {
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .p_2()
                            .child(div().text_xs().font_semibold().child(Self::role_label(msg.role)))
                            .child(div().text_sm().child(msg.content.clone()))
                    }))
                    .when(streaming, |el| {
                        el.child(div().text_xs().p_2().child("Streaming..."))
                    }),
            )
            .when(has_question, |el| {
                let prompt = self
                    .question_card
                    .as_ref()
                    .map(|q| q.prompt.clone())
                    .unwrap_or_default();
                el.child(
                    div()
                        .mx_2()
                        .p_2()
                        .text_xs()
                        .child(format!("Question: {prompt}")),
                )
            })
            .when(lightbox_open, |el| {
                let title = self.lightbox.title.clone().unwrap_or_else(|| "Preview".to_string());
                el.child(div().mx_2().p_2().text_xs().child(format!("Lightbox: {title}")))
            })
            .when(queued_count > 0, |el| {
                el.child(
                    div()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .child(format!("Queued: {queued_count}")),
                )
            })
            .when(attachment_count > 0, |el| {
                el.child(
                    div()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .child(format!("Attachments: {attachment_count}")),
                )
            })
            .child(
                div()
                    .p_2()
                    .child(
                        div()
                            .p_2()
                            .text_sm()
                            .child(if self.state.draft.is_empty() {
                                "Message Aetheria...".to_string()
                            } else {
                                self.state.draft.clone()
                            }),
                    ),
            )
    }
}
