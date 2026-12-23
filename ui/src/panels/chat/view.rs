use crate::components::{BadgeVariant, aetheria_emblem, status_badge};
use crate::engine_bridge::{EngineClient, EngineEvent};
use crate::engine_stub::EngineStub;
use crate::panels::chat::{
    ChatAttachment, ChatMessage, ChatPanelState, ChatRole, ImageLightboxState, PromptQueue,
    QuestionPromptCardState, SubagentBarState,
};
use crate::theme::tabular_nums;
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::button::{Button, ButtonRounded, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::plot::shape::{Arc as RingArc, ArcData};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::text::TextView;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Selectable, Sizable as _, StyledExt as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, Animation, AnimationExt as _, App, AppContext as _, Bounds, ClipboardItem, Context,
    ElementId, Entity, EventEmitter, Focusable as _, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Pixels, Render, RenderOnce, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, canvas, div, point, px,
    relative, size,
};
use std::collections::{HashMap, HashSet};
use std::f32::consts::TAU;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub enum ChatPanelEvent {
    RequestClosePanel,
    OpenSearchSessions,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

const DEFAULT_MODELS: &[&str] = &["auto"];

const REASONING_EFFORTS: [&str; 4] = ["low", "medium", "high", "tiered"];
const DEFAULT_CONTEXT_LIMIT: u64 = 128_000;
const SLASH_COMMANDS: &[(&str, &str)] = &[
    ("/new", "Start a new chat session"),
    ("/compact", "Summarize and compact context window"),
    ("/thinking", "Toggle reasoning & tool traces"),
    ("/history", "Open Chat History"),
    ("/clear", "Clear current conversation"),
];

fn format_token_compact(n: u64) -> String {
    if n >= 1_000_000 {
        let m = n as f64 / 1_000_000.0;
        if (m - m.round()).abs() < 0.05 {
            format!("{:.0}M", m)
        } else {
            format!("{:.1}M", m)
        }
    } else if n >= 1_000 {
        let k = n as f64 / 1_000.0;
        if (k - k.round()).abs() < 0.05 {
            format!("{:.0}K", k)
        } else {
            format!("{:.1}K", k)
        }
    } else {
        n.to_string()
    }
}

fn format_hhmm(ms: u64) -> String {
    if ms == 0 {
        return String::new();
    }
    let total_mins = (ms / 60_000) % 1440;
    let h = total_mins / 60;
    let m = total_mins % 60;
    format!("{h:02}.{m:02}")
}

fn format_duration_label(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms}ms")
    } else {
        format!("{:.1}s", ms as f64 / 1000.0)
    }
}

const DOT_RING_ARMS: usize = 2;
const DOT_RING_DOTS_PER_ARM: usize = 12;
const DOT_RING_SWEEP: f32 = 2.65;

fn dot_ring_dots(delta: f32) -> Vec<(f32, f32, f32, f32)> {
    let spin = delta.clamp(0.0, 1.0) * TAU;
    let mut dots = Vec::with_capacity(DOT_RING_ARMS * DOT_RING_DOTS_PER_ARM);
    for arm in 0..DOT_RING_ARMS {
        let base = spin + arm as f32 * std::f32::consts::PI;
        for i in 0..DOT_RING_DOTS_PER_ARM {
            let t = i as f32 / (DOT_RING_DOTS_PER_ARM - 1) as f32;
            let angle = base + t * DOT_RING_SWEEP;
            let orbit = 0.72;
            let radius = 0.038 + t.powf(1.85) * 0.175;
            let alpha = 0.12 + t.powf(1.4) * 0.88;
            dots.push((angle.cos() * orbit, angle.sin() * orbit, radius, alpha));
        }
    }
    dots
}

#[derive(IntoElement)]
struct DotRingLoader {
    id: ElementId,
    color: Hsla,
    box_size: f32,
}

impl DotRingLoader {
    fn new(id: impl Into<ElementId>, color: Hsla, box_size: f32) -> Self {
        Self {
            id: id.into(),
            color,
            box_size,
        }
    }
}

impl RenderOnce for DotRingLoader {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let color = self.color;
        let box_size = self.box_size;
        div()
            .w(px(box_size))
            .h(px(box_size))
            .flex_shrink_0()
            .with_animation(
                self.id,
                Animation::new(std::time::Duration::from_millis(1500)).repeat(),
                move |this, delta| {
                    let dots = dot_ring_dots(delta);
                    this.child(
                        canvas(
                            move |bounds: Bounds<Pixels>, _, _| bounds,
                            move |_, bounds, window, _| {
                                let half = bounds.size.width.min(bounds.size.height).as_f32() * 0.5;
                                let center_x =
                                    bounds.origin.x.as_f32() + bounds.size.width.as_f32() * 0.5;
                                let center_y =
                                    bounds.origin.y.as_f32() + bounds.size.height.as_f32() * 0.5;
                                for (dx, dy, dr, alpha) in dots.iter().copied() {
                                    let radius = (dr * half).max(0.35);
                                    let cx = center_x + dx * half;
                                    let cy = center_y + dy * half;
                                    let dot_bounds = Bounds::new(
                                        point(px(cx - radius), px(cy - radius)),
                                        size(px(radius * 2.0), px(radius * 2.0)),
                                    );
                                    RingArc::new()
                                        .inner_radius(0.0)
                                        .outer_radius(radius)
                                        .paint(
                                            &ArcData::new(&(), 0, 100., 0., TAU),
                                            color.opacity(alpha),
                                            &dot_bounds,
                                            window,
                                        );
                                }
                            },
                        )
                        .size_full(),
                    )
                },
            )
    }
}

#[derive(IntoElement)]
struct ContextRingTrigger {
    id: ElementId,
    used: u64,
    limit: u64,
    pct: u64,
    tooltip_text: SharedString,
    selected: bool,
    open: bool,
}

impl ContextRingTrigger {
    fn new(
        id: impl Into<ElementId>,
        used: u64,
        limit: u64,
        pct: u64,
        tooltip_text: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            used,
            limit,
            pct,
            tooltip_text: tooltip_text.into(),
            selected: false,
            open: false,
        }
    }
}

impl Selectable for ContextRingTrigger {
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

impl RenderOnce for ContextRingTrigger {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let tooltip_text = self.tooltip_text.clone();
        let active = self.open || self.selected;
        let used = self.used;
        let limit = self.limit.max(1);
        let pct = self.pct;
        let track_color = cx.theme().muted_foreground.opacity(0.45);
        let fill_color = if pct >= 90 {
            cx.theme().danger
        } else if pct >= 75 {
            cx.theme().primary
        } else {
            cx.theme().foreground
        };

        div()
            .id(self.id)
            .w(px(24.))
            .h(px(24.))
            .flex_shrink_0()
            .h_flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .when(active, |d| d.bg(cx.theme().list_active))
            .hover(|s| s.bg(cx.theme().list_hover))
            .cursor_pointer()
            .tooltip(move |window, cx| Tooltip::new(tooltip_text.clone()).build(window, cx))
            .child(
                canvas(
                    move |bounds: Bounds<Pixels>, _, _| bounds,
                    move |_, bounds, window, _| {
                        let size = bounds.size.width.min(bounds.size.height).as_f32();
                        let mid_r = (size * 0.5) - 2.0;
                        let track_half = 0.7f32;
                        let fill_half = 1.65f32;
                        let base_arc = RingArc::new()
                            .inner_radius((mid_r - track_half).max(1.0))
                            .outer_radius(mid_r + track_half);
                        base_arc.paint(
                            &ArcData::new(&(), 0, 100., 0., TAU),
                            track_color,
                            &bounds,
                            window,
                        );
                        if used > 0 {
                            let frac = (used as f32 / limit as f32).clamp(0.08, 1.0);
                            let active_arc = RingArc::new()
                                .inner_radius((mid_r - fill_half).max(0.5))
                                .outer_radius(mid_r + fill_half);
                            active_arc.paint(
                                &ArcData::new(&(), 1, frac * 100., 0., frac * TAU),
                                fill_color,
                                &bounds,
                                window,
                            );
                        }
                    },
                )
                .w(px(16.))
                .h(px(16.)),
            )
    }
}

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
            .max_w(px(140.))
            .h_flex()
            .items_center()
            .gap_1p5()
            .min_w_0()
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
                    .flex_1()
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
    pub effort_menu_open: bool,
    pub reasoning_effort: String,
    pub context_menu_open: bool,
    pub context_limit: u64,
    pub context_instructions_tokens: u64,
    pub context_conversation_tokens: u64,
    pub active_title: String,
    pub available_models: Vec<String>,
    pub model_providers: HashMap<String, String>,
    pub msg_reasoning: HashMap<String, String>,
    pub msg_durations: HashMap<String, u64>,
    pub msg_steps: HashMap<String, Vec<String>>,
    pub expanded_work_groups: HashSet<String>,
    stream_started_ms: Option<u64>,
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
            effort_menu_open: false,
            reasoning_effort: "medium".to_string(),
            context_menu_open: false,
            context_limit: DEFAULT_CONTEXT_LIMIT,
            context_instructions_tokens: 0,
            context_conversation_tokens: 0,
            active_title: "New Chat".to_string(),
            available_models: DEFAULT_MODELS.iter().map(|s| s.to_string()).collect(),
            model_providers: HashMap::new(),
            msg_reasoning: HashMap::new(),
            msg_durations: HashMap::new(),
            msg_steps: HashMap::new(),
            expanded_work_groups: HashSet::new(),
            stream_started_ms: None,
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
                .placeholder("Ask anything, @ for files, / for commands...")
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
                        let draft = state.read(cx).value().to_string();
                        if !draft.trim().is_empty() || !this.attachments.is_empty() {
                            this.state.draft = draft;
                            this.send_draft_async(cx);
                            state.update(cx, |s, cx| s.set_value("", window, cx));
                        }
                        cx.notify();
                    }
                    _ => {}
                }
            });
        panel.composer_input = Some(composer);
        panel._subscriptions.push(sub);
        panel.refresh_models_async(cx);
        panel
    }

    pub fn ensure_session(&mut self) -> Result<String, String> {
        if let Some(sid) = &self.state.session_id {
            if sid != "default" {
                return Ok(sid.clone());
            }
        }
        let val = self.engine.create_session("New Studio Session")?;
        let sid = val
            .pointer("/data/id")
            .or_else(|| val.get("id"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| "default".to_string());
        self.state.session_id = Some(sid.clone());
        Ok(sid)
    }

    fn build_model_ref(&self, model_id: &str) -> serde_json::Value {
        let mid = model_id.trim();
        let pid = self
            .model_providers
            .get(mid)
            .cloned()
            .unwrap_or_else(|| {
                if mid.starts_with("kiro/") {
                    "kiro-cli".to_string()
                } else if let Some((p, _)) = mid.split_once('/') {
                    p.to_string()
                } else {
                    "local-cli".to_string()
                }
            });
        serde_json::json!({
            "providerID": pid,
            "id": mid,
            "variant": self.reasoning_effort,
        })
    }

    pub fn send_draft_async(&mut self, cx: &mut Context<Self>) {
        let prompt = self.state.draft.trim().to_string();
        if prompt.is_empty() && self.attachments.is_empty() {
            return;
        }
        self.state.messages.push(ChatMessage {
            id: format!("msg-{}", self.state.messages.len() + 1),
            role: ChatRole::User,
            content: prompt.clone(),
            timestamp_ms: now_ms(),
        });
        if self.active_title == "New Chat" && !prompt.is_empty() {
            let short: String = prompt.chars().take(34).collect();
            self.active_title = if prompt.chars().count() > 34 {
                format!("{short}...")
            } else {
                short
            };
        }
        self.context_conversation_tokens += (prompt.len() as u64 / 4).max(1);
        self.last_error = None;
        self.state.draft.clear();
        self.attachments.clear();
        self.state.streaming = true;
        self.stream_started_ms = Some(now_ms());
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                let keep_going = this
                    .update(cx, |panel, cx| {
                        if panel.state.streaming {
                            cx.notify();
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();

        let existing_sid = self
            .state
            .session_id
            .clone()
            .filter(|s| s != "default" && !s.is_empty());
        let model_ref = self
            .state
            .active_model
            .clone()
            .filter(|m| !m.trim().is_empty() && m != "auto")
            .map(|m| self.build_model_ref(&m));
        let engine = self.engine.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let sid = if let Some(s) = existing_sid {
                        s
                    } else {
                        let create_body = match &model_ref {
                            Some(m) => serde_json::json!({
                                "title": "New Studio Session",
                                "model": m,
                            }),
                            None => serde_json::json!({ "title": "New Studio Session" }),
                        };
                        let val = engine.dispatch_json("POST", "/api/session", create_body)?;
                        val.pointer("/data/id")
                            .or_else(|| val.get("id"))
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.trim().is_empty())
                            .map(|s| s.to_string())
                            .ok_or_else(|| "Failed to create session".to_string())?
                    };
                    if let Some(m) = &model_ref {
                        let _ = engine.dispatch_json(
                            "POST",
                            &format!("/api/session/{sid}/model"),
                            serde_json::json!({ "model": m }),
                        );
                    }
                    let send_res = engine.send_prompt(&sid, &prompt);
                    Ok::<(String, Result<serde_json::Value, String>), String>((sid, send_res))
                })
                .await;
            let _ = this.update(cx, |panel, cx| {
                match result {
                    Ok((sid, Ok(_))) => {
                        panel.state.session_id = Some(sid);
                    }
                    Ok((sid, Err(err))) => {
                        panel.state.session_id = Some(sid);
                        panel.last_error = Some(err);
                        panel.state.streaming = false;
                    }
                    Err(err) => {
                        panel.last_error = Some(err);
                        panel.state.streaming = false;
                    }
                }
                cx.notify();
            });
        })
        .detach();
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
        if self.active_title == "New Chat" && !prompt.is_empty() {
            let short: String = prompt.chars().take(34).collect();
            self.active_title = if prompt.chars().count() > 34 {
                format!("{short}...")
            } else {
                short
            };
        }
        self.context_conversation_tokens += (prompt.len() as u64 / 4).max(1);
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
        self.active_title = "New Chat".to_string();
        self.context_conversation_tokens = 0;
        self.msg_reasoning.clear();
        self.msg_durations.clear();
        self.msg_steps.clear();
        self.expanded_work_groups.clear();
        self.stream_started_ms = None;
    }

    pub fn select_model(&mut self, model: String) {
        self.state.active_model = Some(model);
        self.model_menu_open = false;
    }

    pub fn select_effort(&mut self, effort: String) {
        self.reasoning_effort = effort;
        self.effort_menu_open = false;
    }

    pub fn refresh_models_async(&mut self, cx: &mut Context<Self>) {
        let engine = self.engine.clone();
        cx.spawn(async move |this, cx| {
            let (cfg_res, prov_res, model_res) = cx
                .background_executor()
                .spawn(async move {
                    let c = engine.dispatch_json("GET", "/api/config", serde_json::Value::Null);
                    let p = engine.dispatch_json("GET", "/api/providers", serde_json::Value::Null);
                    let m = engine.dispatch_json("GET", "/api/model", serde_json::Value::Null);
                    (c, p, m)
                })
                .await;
            let _ = this.update(cx, |panel, cx| {
                let mut list: Vec<String> = Vec::new();
                let mut prov_map: HashMap<String, String> = HashMap::new();
                let mut active_provider_ids: Vec<String> = Vec::new();
                if let Ok(pv) = prov_res {
                    let arr = pv
                        .get("data")
                        .and_then(|v| v.as_array())
                        .or_else(|| pv.as_array());
                    if let Some(items) = arr {
                        for item in items {
                            let active = item.get("active").and_then(|v| v.as_bool()).unwrap_or(true);
                            if !active {
                                continue;
                            }
                            let pid_opt = item.get("id").and_then(|v| v.as_str()).map(|s| s.to_string());
                            if let Some(ref pid) = pid_opt {
                                active_provider_ids.push(pid.clone());
                            }
                            if let Some(models) = item.get("models").and_then(|v| v.as_array()) {
                                for m in models {
                                    if let Some(s) = m.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                                        if let Some(ref pid) = pid_opt {
                                            prov_map.entry(s.to_string()).or_insert_with(|| pid.clone());
                                        }
                                        if !list.contains(&s.to_string()) {
                                            list.push(s.to_string());
                                        }
                                    }
                                }
                            } else if let Some(obj) = item.get("models").and_then(|v| v.as_object()) {
                                for k in obj.keys() {
                                    let s = k.trim();
                                    if !s.is_empty() {
                                        if let Some(ref pid) = pid_opt {
                                            prov_map.entry(s.to_string()).or_insert_with(|| pid.clone());
                                        }
                                        if !list.contains(&s.to_string()) {
                                            list.push(s.to_string());
                                        }
                                    }
                                }
                            } else if let Some(s) = item
                                .get("model")
                                .or_else(|| item.get("defaultModel"))
                                .and_then(|v| v.as_str())
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                            {
                                if let Some(ref pid) = pid_opt {
                                    prov_map.entry(s.to_string()).or_insert_with(|| pid.clone());
                                }
                                if !list.contains(&s.to_string()) {
                                    list.push(s.to_string());
                                }
                            }
                        }
                    }
                }
                if let Ok(mv) = model_res {
                    let arr = mv
                        .get("data")
                        .and_then(|v| v.as_array())
                        .or_else(|| mv.as_array());
                    if let Some(items) = arr {
                        for item in items {
                            let item_pid = item.get("providerID").and_then(|v| v.as_str());
                            let pid_ok = active_provider_ids.is_empty()
                                || item_pid.is_some_and(|pid| active_provider_ids.iter().any(|a| a == pid));
                            if !pid_ok {
                                continue;
                            }
                            if let Some(s) = item
                                .get("id")
                                .and_then(|v| v.as_str())
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                            {
                                if let Some(pid) = item_pid {
                                    prov_map.entry(s.to_string()).or_insert_with(|| pid.to_string());
                                }
                                if !list.contains(&s.to_string()) {
                                    list.push(s.to_string());
                                }
                            }
                        }
                    }
                }
                panel.model_providers = prov_map;
                let default_model = cfg_res
                    .ok()
                    .and_then(|c| c.get("model").and_then(|v| v.as_str()).map(|s| s.to_string()))
                    .map(|raw| raw.split('/').next_back().unwrap_or(&raw).trim().to_string())
                    .filter(|s| !s.is_empty());

                if !list.is_empty() {
                    panel.available_models = list;
                    if let Some(dm) = default_model {
                        if let Some(found) = panel
                            .available_models
                            .iter()
                            .find(|m| m.eq_ignore_ascii_case(&dm) || m.ends_with(&format!("/{dm}")))
                            .cloned()
                        {
                            panel.state.active_model = Some(found);
                        } else {
                            panel.state.active_model = Some(panel.available_models[0].clone());
                        }
                    } else if panel
                        .state
                        .active_model
                        .as_deref()
                        .is_none_or(|cur| cur == "auto" || !panel.available_models.iter().any(|m| m == cur))
                    {
                        panel.state.active_model = Some(panel.available_models[0].clone());
                    }
                } else {
                    panel.available_models = vec!["auto".to_string()];
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn select_model_async(&mut self, model: String, cx: &mut Context<Self>) {
        self.select_model(model.clone());
        let model_ref = self.build_model_ref(&model);
        if let Some(sid) = self.state.session_id.clone() {
            let engine = self.engine.clone();
            cx.spawn(async move |_, cx| {
                let _ = cx
                    .background_executor()
                    .spawn(async move {
                        engine.dispatch_json(
                            "POST",
                            &format!("/api/session/{sid}/model"),
                            serde_json::json!({ "model": model_ref }),
                        )
                    })
                    .await;
            })
            .detach();
        }
    }

    pub fn compact_session_async(&mut self, cx: &mut Context<Self>) {
        let Some(sid) = self.state.session_id.clone() else {
            self.last_error = Some("No active session to compact.".to_string());
            return;
        };
        let engine = self.engine.clone();
        self.context_conversation_tokens = self.context_conversation_tokens / 2;
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    engine.dispatch_json(
                        "POST",
                        &format!("/api/session/{sid}/summarize"),
                        serde_json::json!({}),
                    )
                })
                .await;
            let _ = this.update(cx, |panel, cx| {
                match res {
                    Ok(_) => panel.last_error = None,
                    Err(e) => panel.last_error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn abort_streaming_async(&mut self, cx: &mut Context<Self>) {
        self.state.streaming = false;
        if let Some(sid) = self.state.session_id.clone() {
            let engine = self.engine.clone();
            cx.spawn(async move |_, cx| {
                let _ = cx
                    .background_executor()
                    .spawn(async move { engine.abort_session(&sid) })
                    .await;
            })
            .detach();
        }
    }

    pub fn attach_files_prompt(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Select files to attach".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let _ = this.update(cx, |panel, cx| {
                    for p in paths {
                        let path_str = p.to_string_lossy().to_string();
                        let name = p
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| path_str.clone());
                        let size_bytes = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                        panel.attachments.push(ChatAttachment {
                            id: format!("att-{}", panel.attachments.len() + 1),
                            name,
                            path: path_str,
                            kind: crate::panels::chat::AttachmentKind::File,
                            size_bytes,
                        });
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn run_slash_command(
        &mut self,
        cmd: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let trimmed = cmd.trim();
        match trimmed {
            "/new" | "/clear" => {
                self.clear_messages();
            }
            "/compact" => {
                self.compact_session_async(cx);
            }
            "/thinking" => {
                self.show_thinking = !self.show_thinking;
            }
            "/history" => {
                cx.emit(ChatPanelEvent::OpenSearchSessions);
            }
            _ => return false,
        }
        self.state.draft.clear();
        if let Some(input) = self.composer_input.clone() {
            input.update(cx, |s, cx| s.set_value("", window, cx));
        }
        true
    }

    pub fn apply_engine_event(&mut self, event: &EngineEvent) {
        let kind = event.kind.as_str();
        if kind == "session.next.tool.called"
            || kind == "session.next.tool.success"
            || kind == "session.next.tool.failed"
        {
            let tool = event
                .payload
                .get("tool")
                .or_else(|| event.payload.get("name"))
                .or_else(|| event.payload.get("toolName"))
                .and_then(|v| v.as_str())
                .unwrap_or("tool");
            let status = match kind {
                "session.next.tool.success" => "done",
                "session.next.tool.failed" => "failed",
                _ => "running",
            };
            let msg_id = if let Some(last) =
                self.state.messages.last().filter(|m| m.role == ChatRole::Assistant)
            {
                last.id.clone()
            } else {
                let id = format!("msg-{}", self.state.messages.len() + 1);
                self.state.messages.push(ChatMessage {
                    id: id.clone(),
                    role: ChatRole::Assistant,
                    content: String::new(),
                    timestamp_ms: now_ms(),
                });
                id
            };
            let entry = format!("{tool} · {status}");
            let steps = self.msg_steps.entry(msg_id).or_default();
            if let Some(existing) = steps.iter_mut().find(|s| s.starts_with(&format!("{tool} · "))) {
                *existing = entry;
            } else {
                steps.push(entry);
            }
            return;
        }
        if kind == "session.next.reasoning.delta" || kind == "reasoning_delta" {
            let delta = event
                .payload
                .get("delta")
                .or_else(|| event.payload.get("text"))
                .or_else(|| event.payload.get("data"))
                .and_then(|v| v.as_str());
            if let Some(d) = delta {
                if !d.is_empty() {
                    let msg_id = if let Some(last) =
                        self.state.messages.last().filter(|m| m.role == ChatRole::Assistant)
                    {
                        last.id.clone()
                    } else {
                        let id = format!("msg-{}", self.state.messages.len() + 1);
                        self.state.messages.push(ChatMessage {
                            id: id.clone(),
                            role: ChatRole::Assistant,
                            content: String::new(),
                            timestamp_ms: now_ms(),
                        });
                        id
                    };
                    self.msg_reasoning.entry(msg_id).or_default().push_str(d);
                }
            }
            return;
        }
        if kind == "session.delta"
            || kind == "message.part.updated"
            || kind == "session.next.text.delta"
            || kind == "text_delta"
        {
            let text = event
                .payload
                .get("delta")
                .or_else(|| event.payload.get("text"))
                .or_else(|| event.payload.get("data"))
                .or_else(|| event.payload.get("part").and_then(|p| p.get("text")))
                .and_then(|v| v.as_str());
            if let Some(text) = text {
                if !text.is_empty() {
                    if let Some(last) = self.state.messages.last_mut() {
                        if last.role == ChatRole::Assistant {
                            last.content.push_str(text);
                            self.context_conversation_tokens += (text.len() as u64 / 4).max(1);
                            return;
                        }
                    }
                    self.context_conversation_tokens += (text.len() as u64 / 4).max(1);
                    self.state.messages.push(ChatMessage {
                        id: format!("msg-{}", self.state.messages.len() + 1),
                        role: ChatRole::Assistant,
                        content: text.to_string(),
                        timestamp_ms: now_ms(),
                    });
                }
            }
        } else if kind == "session.next.text.ended" || kind == "text_end" {
            let text = event
                .payload
                .get("text")
                .or_else(|| event.payload.get("data"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if !text.is_empty() {
                if let Some(last) = self.state.messages.last_mut() {
                    if last.role == ChatRole::Assistant && last.content.trim().is_empty() {
                        last.content = text.to_string();
                        return;
                    }
                }
                if self
                    .state
                    .messages
                    .last()
                    .is_none_or(|m| m.role != ChatRole::Assistant)
                {
                    self.state.messages.push(ChatMessage {
                        id: format!("msg-{}", self.state.messages.len() + 1),
                        role: ChatRole::Assistant,
                        content: text.to_string(),
                        timestamp_ms: now_ms(),
                    });
                }
            }
        } else if kind == "session.next.step.ended" {
            let finish = event
                .payload
                .get("finish")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if finish != "tool-calls" {
                if let (Some(start), Some(last)) = (
                    self.stream_started_ms.take(),
                    self.state.messages.last().filter(|m| m.role == ChatRole::Assistant),
                ) {
                    let elapsed = now_ms().saturating_sub(start);
                    if elapsed > 0 {
                        self.msg_durations.insert(last.id.clone(), elapsed);
                    }
                }
                self.state.streaming = false;
            }
        } else if kind == "session.idle"
            || kind == "session.error"
            || kind == "session.completed"
            || kind == "session.next.step.failed"
            || kind == "done"
        {
            self.state.streaming = false;
            if kind == "session.error" || kind == "session.next.step.failed" {
                self.last_error = event
                    .payload
                    .get("error")
                    .or_else(|| event.payload.get("message"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
            }
        }
    }

    pub fn load_session_messages_async(
        &mut self,
        sid: String,
        replace_if_empty: bool,
        cx: &mut Context<Self>,
    ) {
        self.state.session_id = Some(sid.clone());
        self.last_error = None;
        let engine = self.engine.clone();
        cx.spawn(async move |this, cx| {
            let path = format!("/api/session/{sid}/message?order=asc&format=ui");
            let res = cx
                .background_executor()
                .spawn(async move { engine.dispatch_json("GET", &path, serde_json::Value::Null) })
                .await;
            if let Ok(val) = res {
                let _ = this.update(cx, |panel, cx| {
                    let arr = val
                        .get("data")
                        .and_then(|v| v.as_array())
                        .or_else(|| val.as_array())
                        .cloned()
                        .unwrap_or_default();
                    let mut loaded = Vec::new();
                    let mut new_reasoning = HashMap::new();
                    let mut new_durations = HashMap::new();
                    let mut new_steps = HashMap::new();
                    for (idx, item) in arr.iter().enumerate() {
                        let role_str = item
                            .get("role")
                            .or_else(|| item.pointer("/info/role"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("assistant");
                        let role = match role_str {
                            "user" => ChatRole::User,
                            "system" => ChatRole::System,
                            _ => ChatRole::Assistant,
                        };
                        let text = item
                            .get("text")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string())
                            .or_else(|| {
                                item.get("content")
                                    .and_then(|v| v.as_str())
                                    .map(|s| s.to_string())
                            })
                            .or_else(|| {
                                item.get("parts").and_then(|p| p.as_array()).map(|parts| {
                                    parts
                                        .iter()
                                        .filter_map(|p| {
                                            if p.get("type").and_then(|t| t.as_str())
                                                == Some("text")
                                            {
                                                p.get("text").and_then(|t| t.as_str())
                                            } else {
                                                None
                                            }
                                        })
                                        .collect::<Vec<_>>()
                                        .join("\n")
                                })
                            })
                            .unwrap_or_default();
                        let reasoning = item
                            .get("reasoning")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.trim().is_empty())
                            .map(|s| s.to_string());
                        if text.trim().is_empty() && reasoning.is_none() {
                            continue;
                        }
                        let id = item
                            .get("id")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| format!("msg-{}", idx + 1));
                        let ts = item
                            .pointer("/time/created")
                            .or_else(|| item.pointer("/info/time/created"))
                            .or_else(|| item.get("createdAt"))
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0);
                        if let Some(r) = reasoning {
                            new_reasoning.insert(id.clone(), r);
                        }
                        if let Some(ms) = item
                            .get("thoughtMs")
                            .or_else(|| item.get("durationMs"))
                            .and_then(|v| v.as_u64())
                            .filter(|&n| n > 0)
                        {
                            new_durations.insert(id.clone(), ms);
                        }
                        if let Some(steps) = item.get("steps").and_then(|v| v.as_array()) {
                            let step_lines: Vec<String> = steps
                                .iter()
                                .filter_map(|s| {
                                    s.get("label")
                                        .or_else(|| s.get("title"))
                                        .or_else(|| s.get("tool"))
                                        .and_then(|v| v.as_str())
                                        .map(|l| l.to_string())
                                        .or_else(|| s.as_str().map(|l| l.to_string()))
                                })
                                .collect();
                            if !step_lines.is_empty() {
                                new_steps.insert(id.clone(), step_lines);
                            }
                        }
                        loaded.push(ChatMessage {
                            id,
                            role,
                            content: text,
                            timestamp_ms: ts,
                        });
                    }
                    if replace_if_empty || !loaded.is_empty() {
                        panel.state.messages = loaded;
                        panel.msg_reasoning = new_reasoning;
                        panel.msg_durations = new_durations;
                        panel.msg_steps = new_steps;
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn dismiss_question(&mut self) {
        self.question_card = None;
    }

    pub fn close_lightbox(&mut self) {
        self.lightbox.close();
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
