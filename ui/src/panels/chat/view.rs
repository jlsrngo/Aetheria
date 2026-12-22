use crate::engine_bridge::EngineClient;
use crate::engine_stub::EngineStub;
use crate::panels::chat::{ChatPanelState, ChatRole, PromptQueue};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Context, IntoElement, ParentElement as _, Render, Styled as _, Window, div};
use std::sync::Arc;

pub struct ChatPanel {
    pub state: ChatPanelState,
    pub queue: PromptQueue,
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
            engine,
        }
    }

    pub fn send_draft(&mut self) -> Result<(), String> {
        let prompt = self.state.draft.trim().to_string();
        if prompt.is_empty() {
            return Ok(());
        }
        let sid = self
            .state
            .session_id
            .clone()
            .unwrap_or_else(|| "default".to_string());
        let _ = self.engine.send_prompt(&sid, &prompt)?;
        self.state.draft.clear();
        Ok(())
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
        let streaming = self.state.streaming;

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
            .when(queued_count > 0, |el| {
                el.child(
                    div()
                        .px_2()
                        .py_1()
                        .text_xs()
                        .child(format!("Queued: {queued_count}")),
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
