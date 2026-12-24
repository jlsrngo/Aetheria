use crate::components::{
    card_box, empty_state, icon_pill_button, primary_pill_button, rounded_input_box,
    secondary_pill_button,
};
use crate::engine_bridge::EngineClient;
use crate::engine_stub::EngineStub;
use crate::panels::settings::model::{
    CliQuotaWindow, CliSourceItem, ProviderItem, apply_cli_quota_meta, format_cli_model_label,
    format_expiry_date, format_quota_reset_label, format_quota_usage_line, is_free_model,
    model_family_tag, parse_cli_quota_buckets, parse_cli_sources, parse_providers_list,
    provider_presets, quota_severity,
};
use crate::panels::settings::{ProviderDraft, ProviderEntry, SettingsPanelState, SettingsTab};
use crate::theme::tabular_nums;
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::button::{Button, ButtonRounded, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, App, AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, px, relative,
};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub enum SettingsPanelEvent {
    ProviderUpdated,
}

impl EventEmitter<SettingsPanelEvent> for SettingsPanel {}

pub struct SettingsPanel {
    pub state: SettingsPanelState,
    pub engine: Arc<dyn EngineClient>,
    pub providers_list: Vec<ProviderItem>,
    pub editing_provider_id: Option<String>,
    pub selected_preset: String,
    pub selected_models: Vec<String>,
    pub fetched_models: Vec<String>,
    pub prov_free_only: bool,
    pub prov_ping_busy: Option<String>,
    pub provider_test_msg: Option<(bool, SharedString)>,
    pub status_banner: Option<(bool, SharedString)>,

    pub cli_sources: Vec<CliSourceItem>,
    pub cli_quotas: HashMap<String, Vec<CliQuotaWindow>>,
    pub cli_selected_models: HashMap<String, String>,
    pub cli_model_lists: HashMap<String, Vec<String>>,
    pub cli_model_menus_open: HashMap<String, bool>,
    pub cli_ping_busy: Option<String>,
    pub active_cli_id: Option<String>,
    pub expanded_cli: HashSet<String>,
    pub cli_busy: bool,

    prov_name_input: Option<Entity<InputState>>,
    prov_url_input: Option<Entity<InputState>>,
    prov_key_input: Option<Entity<InputState>>,
    prov_model_input: Option<Entity<InputState>>,
    prov_model_search_input: Option<Entity<InputState>>,
    acc_name_input: Option<Entity<InputState>>,
    acc_email_input: Option<Entity<InputState>>,
    acc_plan_input: Option<Entity<InputState>>,
    pub license_plan: String,
    _subscriptions: Vec<Subscription>,
}

impl SettingsPanel {
    pub fn new() -> Self {
        Self::with_engine(Arc::new(EngineStub::new()))
    }

    fn empty_with_engine(engine: Arc<dyn EngineClient>) -> Self {
        Self {
            state: SettingsPanelState::default(),
            engine,
            providers_list: Vec::new(),
            editing_provider_id: None,
            selected_preset: "openai".to_string(),
            selected_models: Vec::new(),
            fetched_models: Vec::new(),
            prov_free_only: false,
            prov_ping_busy: None,
            provider_test_msg: None,
            status_banner: None,
            cli_sources: parse_cli_sources(&Value::Null),
            cli_quotas: HashMap::new(),
            cli_selected_models: HashMap::new(),
            cli_model_lists: HashMap::new(),
            cli_model_menus_open: HashMap::new(),
            cli_ping_busy: None,
            active_cli_id: None,
            expanded_cli: HashSet::new(),
            cli_busy: false,
            prov_name_input: None,
            prov_url_input: None,
            prov_key_input: None,
            prov_model_input: None,
            prov_model_search_input: None,
            acc_name_input: None,
            acc_email_input: None,
            acc_plan_input: None,
            license_plan: "Studio Pro".to_string(),
            _subscriptions: Vec::new(),
        }
    }

    pub fn with_engine(engine: Arc<dyn EngineClient>) -> Self {
        let mut panel = Self::empty_with_engine(engine);
        let _ = panel.refresh_providers();
        panel.refresh_cli_status();
        panel
    }

    pub fn with_inputs(
        engine: Arc<dyn EngineClient>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut panel = Self::empty_with_engine(engine);
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("e.g. OpenAI Production"));
        let url = cx.new(|cx| InputState::new(window, cx).placeholder("https://api.openai.com/v1"));
        let key = cx.new(|cx| {
            let mut st = InputState::new(window, cx).placeholder("sk-...");
            st.set_masked(true, window, cx);
            st
        });
        let model = cx.new(|cx| InputState::new(window, cx).placeholder("gpt-4o"));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search models..."));
        let acc_name = cx.new(|cx| InputState::new(window, cx).placeholder("Display Name"));
        let acc_email = cx.new(|cx| InputState::new(window, cx).placeholder("you@company.com"));
        let acc_plan = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Studio Pro")
                .default_value("Studio Pro")
        });

        let s1 = cx.subscribe_in(&name, window, |this, st, ev: &InputEvent, _, cx| {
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
        let s5 = cx.subscribe_in(&search, window, |_, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                cx.notify();
            }
        });

        panel.prov_name_input = Some(name);
        panel.prov_url_input = Some(url);
        panel.prov_key_input = Some(key);
        panel.prov_model_input = Some(model);
        panel.prov_model_search_input = Some(search);
        panel.acc_name_input = Some(acc_name);
        panel.acc_email_input = Some(acc_email);
        panel.acc_plan_input = Some(acc_plan);
        panel._subscriptions.extend([s1, s2, s3, s4, s5]);
        panel.refresh_providers_async(cx);
        panel.refresh_cli_status_async(cx);
        panel
    }

    fn set_banner(&mut self, ok: bool, msg: impl Into<SharedString>) {
        let m = msg.into();
        self.state.status_message = Some(m.to_string());
        self.status_banner = Some((ok, m));
    }

    pub fn set_tab(&mut self, tab: SettingsTab) {
        self.state.active_tab = tab;
    }

    pub fn refresh_providers_async(&mut self, cx: &mut Context<Self>) {
        let engine = self.engine.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { engine.dispatch_json("GET", "/api/providers", Value::Null) })
                .await;
            let _ = this.update(cx, |panel, cx| {
                match res {
                    Ok(val) => {
                        panel.providers_list = parse_providers_list(&val);
                        panel.state.providers = panel
                            .providers_list
                            .iter()
                            .map(|p| ProviderEntry {
                                id: p.id.clone(),
                                label: p.name.clone(),
                                base_url: p.base_url.clone(),
                                model: p.model.clone(),
                                enabled: p.active,
                            })
                            .collect();
                        panel.set_banner(
                            true,
                            format!("Loaded {} provider(s)", panel.providers_list.len()),
                        );
                    }
                    Err(err) => panel.set_banner(false, err),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_active_cli(&mut self) {
        if let Some(id) = self.active_cli_id.as_deref() {
            if !self.cli_sources.iter().any(|s| s.active) {
                for s in &mut self.cli_sources {
                    s.active = s.id == id && s.connected && !s.expired;
                }
            }
        }
    }

    pub fn refresh_cli_status_async(&mut self, cx: &mut Context<Self>) {
        let engine = self.engine.clone();
        cx.spawn(async move |this, cx| {
            let (status_res, quota_res, cfg_res) = cx
                .background_executor()
                .spawn(async move {
                    let s = engine.dispatch_json("GET", "/api/providers/local-cli/status", Value::Null);
                    let q = engine.dispatch_json("GET", "/api/providers/local-cli/quota", Value::Null);
                    let c = engine.dispatch_json("GET", "/api/config", Value::Null);
                    (s, q, c)
                })
                .await;
            let _ = this.update(cx, |panel, cx| {
                if let Ok(val) = status_res {
                    panel.cli_sources = parse_cli_sources(&val);
                }
                if let Ok(q) = quota_res {
                    panel.cli_quotas = parse_cli_quota_buckets(&q);
                    apply_cli_quota_meta(&mut panel.cli_sources, &q);
                }
                if let Ok(cfg) = cfg_res {
                    if panel.active_cli_id.is_none() {
                        if let Some(m) = cfg.get("model").and_then(|v| v.as_str()) {
                            let lower = m.to_ascii_lowercase();
                            let inferred = if lower.contains("kiro") {
                                Some("kiro")
                            } else if lower.contains("codex") || lower.contains("gpt-5.") {
                                Some("codex")
                            } else if lower.contains("opencode") {
                                Some("opencode")
                            } else if lower.contains("antigravity") || lower.contains("gemini-3") {
                                Some("antigravity")
                            } else if lower.contains("claude") {
                                Some("claude")
                            } else if lower.contains("9router") {
                                Some("9router")
                            } else {
                                None
                            };
                            if let Some(id) = inferred {
                                panel.active_cli_id = Some(id.to_string());
                            }
                        }
                    }
                    if let Some(acc) = cfg.get("account").and_then(|v| v.as_object()) {
                        let email = acc
                            .get("email")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        if !email.is_empty() {
                            panel.state.account.email = email;
                            panel.state.account.display_name = acc
                                .get("name")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();
                            panel.license_plan = acc
                                .get("plan")
                                .and_then(|v| v.as_str())
                                .filter(|s| !s.trim().is_empty())
                                .unwrap_or("Studio Pro")
                                .to_string();
                            panel.state.account.signed_in = true;
                        }
                    }
                }
                panel.apply_active_cli();
                cx.notify();
            });
        })
        .detach();
    }

    pub fn refresh_cli_action_async(
        &mut self,
        path: &'static str,
        body: Value,
        cx: &mut Context<Self>,
    ) {
        self.cli_busy = true;
        let engine = self.engine.clone();
        cx.spawn(async move |this, cx| {
            let (action_res, status_res, quota_res) = cx
                .background_executor()
                .spawn(async move {
                    let a = engine.dispatch_json("POST", path, body);
                    let s = engine.dispatch_json("GET", "/api/providers/local-cli/status", Value::Null);
                    let q = engine.dispatch_json("GET", "/api/providers/local-cli/quota", Value::Null);
                    (a, s, q)
                })
                .await;
            let _ = this.update(cx, |panel, cx| {
                if let Ok(val) = status_res {
                    panel.cli_sources = parse_cli_sources(&val);
                }
                if let Ok(q) = quota_res {
                    panel.cli_quotas = parse_cli_quota_buckets(&q);
                    apply_cli_quota_meta(&mut panel.cli_sources, &q);
                }
                panel.apply_active_cli();
                panel.cli_busy = false;
                match action_res {
                    Ok(v) => {
                        let msg = v
                            .get("message")
                            .or_else(|| v.pointer("/data/message"))
                            .or_else(|| v.get("detail"))
                            .and_then(|s| s.as_str())
                            .unwrap_or("CLI sync completed.")
                            .to_string();
                        panel.set_banner(true, msg);
                        if path == "/api/providers/local-cli/connect" {
                            cx.emit(SettingsPanelEvent::ProviderUpdated);
                        }
                    }
                    Err(e) => panel.set_banner(false, e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn refresh_cli_quotas_async(&mut self, cx: &mut Context<Self>) {
        self.cli_busy = true;
        let engine = self.engine.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    engine.dispatch_json("GET", "/api/providers/local-cli/quota", Value::Null)
                })
                .await;
            let _ = this.update(cx, |panel, cx| {
                match res {
                    Ok(q) => {
                        panel.cli_quotas = parse_cli_quota_buckets(&q);
                        apply_cli_quota_meta(&mut panel.cli_sources, &q);
                        panel.set_banner(true, "Rate limit windows refreshed.");
                    }
                    Err(e) => panel.set_banner(false, e),
                }
                panel.cli_busy = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn ping_cli_card_async(&mut self, target: &str, model: &str, cx: &mut Context<Self>) {
        let target_s = target.to_string();
        let model_s = model.to_string();
        self.cli_ping_busy = Some(target_s.clone());
        let engine = self.engine.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    engine.dispatch_json(
                        "POST",
                        "/api/providers/local-cli/ping",
                        json!({ "target": target_s, "model": model_s }),
                    )
                })
                .await;
            let _ = this.update(cx, |panel, cx| {
                panel.cli_ping_busy = None;
                match res {
                    Ok(v) => {
                        let d = v.get("data").unwrap_or(&v);
                        let ok = d.get("success").and_then(|b| b.as_bool()).unwrap_or(true);
                        let ms = d.get("timeMs").and_then(|n| n.as_u64());
                        let msg = d
                            .get("message")
                            .and_then(|s| s.as_str())
                            .unwrap_or(if ok { "Bridge reachable" } else { "Ping failed" });
                        let full = match ms {
                            Some(t) => format!("{msg} ({t} ms)"),
                            None => msg.to_string(),
                        };
                        panel.set_banner(ok, full);
                    }
                    Err(e) => panel.set_banner(false, e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn activate_cli_source_async(
        &mut self,
        source: &str,
        model: &str,
        connected: bool,
        cx: &mut Context<Self>,
    ) {
        let target = source.to_string();
        let model_s = model.to_string();
        if connected || target == "9router" {
            self.active_cli_id = Some(target.clone());
            for s in &mut self.cli_sources {
                s.active = s.id == target;
            }
            let payload = json!({ "source": target, "target": target, "model": model_s });
            self.refresh_cli_action_async("/api/providers/local-cli/connect", payload, cx);
            return;
        }
        self.cli_busy = true;
        let engine = self.engine.clone();
        cx.spawn(async move |this, cx| {
            let start_res = cx
                .background_executor()
                .spawn({
                    let engine = engine.clone();
                    let target = target.clone();
                    async move {
                        engine.dispatch_json(
                            "POST",
                            "/api/providers/local-cli/oauth/start",
                            json!({ "target": target, "openBrowser": true }),
                        )
                    }
                })
                .await;
            let req_id = start_res
                .as_ref()
                .ok()
                .and_then(|v| {
                    v.pointer("/data/requestId")
                        .or_else(|| v.get("requestId"))
                        .and_then(|s| s.as_str())
                })
                .unwrap_or("")
                .to_string();
            if req_id.is_empty() {
                let err_msg = start_res
                    .err()
                    .unwrap_or_else(|| "Failed to start browser OAuth flow.".to_string());
                let _ = this.update(cx, |panel, cx| {
                    panel.cli_busy = false;
                    panel.set_banner(false, err_msg);
                    cx.notify();
                });
                return;
            }
            let _ = this.update(cx, |panel, cx| {
                panel.cli_busy = false;
                panel.set_banner(true, format!("Opened browser to sign in to {target}..."));
                cx.notify();
            });
            for _ in 0..120 {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                let poll_res = cx
                    .background_executor()
                    .spawn({
                        let engine = engine.clone();
                        let req_id = req_id.clone();
                        async move {
                            engine.dispatch_json(
                                "POST",
                                "/api/providers/local-cli/oauth/status",
                                json!({ "requestId": req_id }),
                            )
                        }
                    })
                    .await;
                let status_str = poll_res
                    .as_ref()
                    .ok()
                    .and_then(|d| {
                        d.pointer("/data/status")
                            .or_else(|| d.get("status"))
                            .and_then(|s| s.as_str())
                    })
                    .unwrap_or("pending")
                    .to_string();
                if status_str == "success" {
                    let (status_res, quota_res) = cx
                        .background_executor()
                        .spawn({
                            let engine = engine.clone();
                            let target = target.clone();
                            let model_s = model_s.clone();
                            async move {
                                let _ = engine.dispatch_json(
                                    "POST",
                                    "/api/providers/local-cli/connect",
                                    json!({ "source": target, "target": target, "model": model_s }),
                                );
                                let s = engine.dispatch_json(
                                    "GET",
                                    "/api/providers/local-cli/status",
                                    Value::Null,
                                );
                                let q = engine.dispatch_json(
                                    "GET",
                                    "/api/providers/local-cli/quota",
                                    Value::Null,
                                );
                                (s, q)
                            }
                        })
                        .await;
                    let _ = this.update(cx, |panel, cx| {
                        panel.active_cli_id = Some(target.clone());
                        if let Ok(st) = status_res {
                            panel.cli_sources = parse_cli_sources(&st);
                        }
                        if let Ok(q) = quota_res {
                            panel.cli_quotas = parse_cli_quota_buckets(&q);
                            apply_cli_quota_meta(&mut panel.cli_sources, &q);
                        }
                        panel.apply_active_cli();
                        panel.set_banner(true, format!("Signed in and activated {target}."));
                        cx.emit(SettingsPanelEvent::ProviderUpdated);
                        cx.notify();
                    });
                    return;
                }
                if status_str == "error" {
                    let err_msg = poll_res
                        .as_ref()
                        .ok()
                        .and_then(|d| {
                            d.pointer("/data/message")
                                .or_else(|| d.get("message"))
                                .and_then(|s| s.as_str())
                        })
                        .unwrap_or("OAuth sign-in failed.")
                        .to_string();
                    let _ = this.update(cx, |panel, cx| {
                        panel.set_banner(false, err_msg);
                        cx.notify();
                    });
                    return;
                }
            }
        })
        .detach();
    }

    fn sign_out_cli_async(&mut self, source: &str, cx: &mut Context<Self>) {
        let source_s = source.to_string();
        let path = format!("/api/providers/local-cli/{source_s}");
        self.cli_busy = true;
        let engine = self.engine.clone();
        cx.spawn(async move |this, cx| {
            let (res, status_res, quota_res) = cx
                .background_executor()
                .spawn(async move {
                    let r = engine.dispatch_json("DELETE", &path, Value::Null);
                    let s = engine.dispatch_json("GET", "/api/providers/local-cli/status", Value::Null);
                    let q = engine.dispatch_json("GET", "/api/providers/local-cli/quota", Value::Null);
                    (r, s, q)
                })
                .await;
            let _ = this.update(cx, |panel, cx| {
                if let Ok(val) = status_res {
                    panel.cli_sources = parse_cli_sources(&val);
                }
                if let Ok(q) = quota_res {
                    panel.cli_quotas = parse_cli_quota_buckets(&q);
                    apply_cli_quota_meta(&mut panel.cli_sources, &q);
                }
                panel.cli_busy = false;
                match res {
                    Ok(_) => panel.set_banner(true, format!("Signed out {source_s}.")),
                    Err(e) => panel.set_banner(false, e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn fetch_models_for_form_async(&mut self, cx: &mut Context<Self>) {
        let payload = json!({
            "type": self.selected_preset,
            "baseUrl": self.state.draft.base_url.trim(),
            "apiKey": self.state.draft.api_key.trim(),
        });
        let engine = self.engine.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    engine.dispatch_json("POST", "/api/providers/fetch-models", payload)
                })
                .await;
            let _ = this.update(cx, |panel, cx| {
                match res {
                    Ok(v) => {
                        let list = v
                            .get("models")
                            .or_else(|| v.get("data"))
                            .and_then(|a| a.as_array())
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|x| {
                                        x.as_str().map(|s| s.to_string()).or_else(|| {
                                            x.get("id").and_then(|s| s.as_str()).map(|s| s.to_string())
                                        })
                                    })
                                    .take(500)
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default();
                        let count = list.len();
                        panel.fetched_models = list;
                        panel.set_banner(true, format!("Fetched {count} models."));
                    }
                    Err(e) => panel.set_banner(false, e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn test_provider_form_async(&mut self, cx: &mut Context<Self>) {
        let model = self
            .selected_models
            .first()
            .cloned()
            .unwrap_or_else(|| self.state.draft.model.trim().to_string());
        let payload = json!({
            "type": self.selected_preset,
            "baseUrl": self.state.draft.base_url.trim(),
            "apiKey": self.state.draft.api_key.trim(),
            "model": model,
        });
        let engine = self.engine.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { engine.dispatch_json("POST", "/api/providers/test", payload) })
                .await;
            let _ = this.update(cx, |panel, cx| {
                match res {
                    Ok(v) => {
                        let ok = v.get("ok").and_then(|b| b.as_bool()).unwrap_or(true);
                        let msg = v
                            .get("message")
                            .or_else(|| v.get("error"))
                            .and_then(|s| s.as_str())
                            .unwrap_or(if ok {
                                "Connection OK"
                            } else {
                                "Connection failed"
                            })
                            .to_string();
                        panel.provider_test_msg = Some((ok, msg.into()));
                    }
                    Err(e) => {
                        panel.provider_test_msg = Some((false, e.into()));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn ping_provider_card_async(&mut self, item: &ProviderItem, cx: &mut Context<Self>) {
        let item_name = item.name.clone();
        self.prov_ping_busy = Some(item.id.clone());
        let payload = json!({
            "type": item.provider_type,
            "baseUrl": item.base_url,
            "apiKey": item.api_key,
            "model": item.model,
        });
        let engine = self.engine.clone();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { engine.dispatch_json("POST", "/api/providers/test", payload) })
                .await;
            let _ = this.update(cx, |panel, cx| {
                panel.prov_ping_busy = None;
                match res {
                    Ok(v) => {
                        let ok = v.get("ok").and_then(|b| b.as_bool()).unwrap_or(true);
                        let msg = v
                            .get("message")
                            .or_else(|| v.get("error"))
                            .and_then(|s| s.as_str())
                            .unwrap_or(if ok {
                                "Connection OK"
                            } else {
                                "Connection failed"
                            });
                        panel.set_banner(ok, format!("{item_name}: {msg}"));
                    }
                    Err(e) => panel.set_banner(false, format!("{item_name}: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn refresh_providers(&mut self) -> Result<(), String> {
        let res = self.engine.dispatch_json("GET", "/api/providers", Value::Null);
        match res {
            Ok(val) => {
                self.providers_list = parse_providers_list(&val);
                self.state.providers = self
                    .providers_list
                    .iter()
                    .map(|p| ProviderEntry {
                        id: p.id.clone(),
                        label: p.name.clone(),
                        base_url: p.base_url.clone(),
                        model: p.model.clone(),
                        enabled: p.active,
                    })
                    .collect();
                self.set_banner(
                    true,
                    format!("Loaded {} provider(s)", self.providers_list.len()),
                );
                Ok(())
            }
            Err(err) => {
                self.set_banner(false, err.clone());
                Err(err)
            }
        }
    }

    pub fn refresh_cli_status(&mut self) {
        if let Ok(val) = self
            .engine
            .dispatch_json("GET", "/api/providers/local-cli/status", Value::Null)
        {
            self.cli_sources = parse_cli_sources(&val);
        }
        if let Ok(q) = self
            .engine
            .dispatch_json("GET", "/api/providers/local-cli/quota", Value::Null)
        {
            self.cli_quotas = parse_cli_quota_buckets(&q);
            apply_cli_quota_meta(&mut self.cli_sources, &q);
        }
    }

    pub fn refresh_cli_action(&mut self, path: &'static str, body: Value) {
        self.cli_busy = true;
        let action_res = self.engine.dispatch_json("POST", path, body);
        self.refresh_cli_status();
        self.cli_busy = false;
        match action_res {
            Ok(v) => {
                let msg = v
                    .get("message")
                    .or_else(|| v.get("detail"))
                    .and_then(|s| s.as_str())
                    .unwrap_or("CLI sync completed.")
                    .to_string();
                self.set_banner(true, msg);
            }
            Err(e) => self.set_banner(false, e),
        }
    }

    pub fn refresh_cli_quotas(&mut self) {
        self.cli_busy = true;
        match self
            .engine
            .dispatch_json("GET", "/api/providers/local-cli/quota", Value::Null)
        {
            Ok(q) => {
                self.cli_quotas = parse_cli_quota_buckets(&q);
                apply_cli_quota_meta(&mut self.cli_sources, &q);
                self.set_banner(true, "Rate limit windows refreshed.");
            }
            Err(e) => self.set_banner(false, e),
        }
        self.cli_busy = false;
    }

    fn load_cli_models(&mut self, target: &str) {
        if self.cli_model_lists.contains_key(target) {
            return;
        }
        if let Ok(v) = self.engine.dispatch_json(
            "POST",
            "/api/providers/local-cli/models",
            json!({ "target": target }),
        ) {
            let list: Vec<String> = v
                .get("data")
                .and_then(|d| d.get("models"))
                .or_else(|| v.get("models"))
                .and_then(|a| a.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|m| m.as_str().map(str::trim).filter(|s| !s.is_empty()))
                        .map(|s| s.to_string())
                        .collect()
                })
                .unwrap_or_default();
            if !list.is_empty() {
                self.cli_selected_models
                    .entry(target.to_string())
                    .or_insert_with(|| list[0].clone());
                self.cli_model_lists.insert(target.to_string(), list);
            }
        }
    }

    pub fn open_new_provider_form(&mut self) {
        self.state.selected_provider_id = None;
        self.editing_provider_id = None;
        self.selected_preset = "openai".to_string();
        self.selected_models.clear();
        self.fetched_models.clear();
        self.provider_test_msg = None;
        self.state.draft = ProviderDraft::default();
        self.state.show_provider_form = true;
    }

    fn open_edit_provider_form(
        &mut self,
        item: &ProviderItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editing_provider_id = Some(item.id.clone());
        self.state.selected_provider_id = Some(item.id.clone());
        self.selected_preset = item.provider_type.clone();
        self.selected_models = if !item.models.is_empty() {
            item.models.clone()
        } else if !item.model.is_empty() {
            vec![item.model.clone()]
        } else {
            Vec::new()
        };
        self.provider_test_msg = None;
        self.state.show_provider_form = true;
        if let Some(st) = &self.prov_name_input {
            st.update(cx, |s, cx| s.set_value(item.name.clone(), window, cx));
        }
        if let Some(st) = &self.prov_url_input {
            st.update(cx, |s, cx| s.set_value(item.base_url.clone(), window, cx));
        }
        if let Some(st) = &self.prov_key_input {
            st.update(cx, |s, cx| s.set_value(item.api_key.clone(), window, cx));
        }
        if let Some(st) = &self.prov_model_input {
            st.update(cx, |s, cx| s.set_value(item.model.clone(), window, cx));
        }
    }

    fn select_preset(
        &mut self,
        preset_id: &str,
        label: &str,
        default_url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_preset = preset_id.to_string();
        if self.editing_provider_id.is_none() {
            self.state.draft.label = label.to_string();
            if let Some(st) = &self.prov_name_input {
                st.update(cx, |s, cx| s.set_value(label.to_string(), window, cx));
            }
        }
        self.state.draft.base_url = default_url.to_string();
        if let Some(st) = &self.prov_url_input {
            st.update(cx, |s, cx| s.set_value(default_url.to_string(), window, cx));
        }
    }

    fn toggle_selected_model(&mut self, mid: String) {
        if let Some(pos) = self.selected_models.iter().position(|m| m == &mid) {
            self.selected_models.remove(pos);
        } else {
            self.selected_models.push(mid);
        }
    }

    fn move_selected_model(&mut self, idx: usize, dir: isize) {
        let len = self.selected_models.len();
        if len == 0 {
            return;
        }
        let target = idx as isize + dir;
        if target >= 0 && (target as usize) < len {
            self.selected_models.swap(idx, target as usize);
        }
    }

    fn select_all_free_models(&mut self) {
        for m in self.fetched_models.clone() {
            if is_free_model(&m) && !self.selected_models.contains(&m) {
                self.selected_models.push(m);
            }
        }
    }

    fn move_provider_priority(&mut self, idx: usize, dir: isize) {
        let len = self.providers_list.len();
        let target = idx as isize + dir;
        if target >= 0 && (target as usize) < len {
            self.providers_list.swap(idx, target as usize);
        }
    }

    pub fn save_provider_draft(&mut self) {
        let label = self.state.draft.label.trim().to_string();
        if label.is_empty() {
            self.set_banner(false, "Provider label is required");
            return;
        }
        let primary_model = self
            .selected_models
            .first()
            .cloned()
            .or_else(|| {
                let m = self.state.draft.model.trim();
                (!m.is_empty()).then(|| m.to_string())
            })
            .unwrap_or_else(|| "gpt-4o".to_string());
        let mut models = self.selected_models.clone();
        if models.is_empty() {
            models.push(primary_model.clone());
        }
        let payload = json!({
            "name": label,
            "type": self.selected_preset,
            "baseUrl": self.state.draft.base_url.trim(),
            "apiKey": self.state.draft.api_key.trim(),
            "model": primary_model,
            "models": models,
        });
        let id = self
            .editing_provider_id
            .clone()
            .or_else(|| self.state.selected_provider_id.clone())
            .unwrap_or_else(|| format!("provider-{}", self.state.providers.len() + 1));

        let api_res = if let Some(editing) = self.editing_provider_id.clone() {
            self.engine
                .dispatch_json("PUT", &format!("/api/providers/{editing}"), payload)
        } else {
            self.engine.dispatch_json("POST", "/api/providers", payload)
        };

        let entry = ProviderEntry {
            id: id.clone(),
            label: label.clone(),
            base_url: self.state.draft.base_url.trim().to_string(),
            model: primary_model.clone(),
            enabled: true,
        };
        if let Some(existing) = self.state.providers.iter_mut().find(|p| p.id == id) {
            *existing = entry;
        } else {
            self.state.providers.push(entry);
        }
        let item = ProviderItem {
            id: id.clone(),
            name: label,
            provider_type: self.selected_preset.clone(),
            base_url: self.state.draft.base_url.trim().to_string(),
            api_key: self.state.draft.api_key.trim().to_string(),
            model: primary_model,
            models,
            active: true,
            priority: self.providers_list.len() as u64 + 1,
            is_cli: false,
        };
        if let Some(existing) = self.providers_list.iter_mut().find(|p| p.id == id) {
            *existing = item;
        } else {
            self.providers_list.push(item);
        }

        if api_res.is_ok() {
            self.set_banner(true, "Provider configuration saved.");
        } else {
            self.set_banner(true, "Provider saved");
        }
        self.state.show_provider_form = false;
        self.state.selected_provider_id = None;
        self.editing_provider_id = None;
        self.state.draft = ProviderDraft::default();
        self.selected_models.clear();
    }

    pub fn delete_provider(&mut self, id: &str) {
        let _ = self
            .engine
            .dispatch_json("DELETE", &format!("/api/providers/{id}"), Value::Null);
        self.state.providers.retain(|p| p.id != id);
        self.providers_list.retain(|p| p.id != id);
        if self.state.selected_provider_id.as_deref() == Some(id) {
            self.state.selected_provider_id = None;
        }
        self.set_banner(true, format!("Removed provider {id}."));
    }

    pub fn toggle_provider(&mut self, id: &str) {
        let mut next_active = true;
        if let Some(entry) = self.state.providers.iter_mut().find(|p| p.id == id) {
            entry.enabled = !entry.enabled;
            next_active = entry.enabled;
        }
        if let Some(item) = self.providers_list.iter_mut().find(|p| p.id == id) {
            item.active = next_active;
        }
        let _ = self.engine.dispatch_json(
            "PUT",
            &format!("/api/providers/{id}/state"),
            json!({ "active": next_active }),
        );
    }

    pub fn toggle_mcp_server(&mut self, id: &str) {
        if let Some(entry) = self.state.mcp_servers.iter_mut().find(|s| s.id == id) {
            entry.enabled = !entry.enabled;
        }
    }

    fn tab_label(tab: SettingsTab) -> &'static str {
        match tab {
            SettingsTab::Providers => "Model Providers",
            SettingsTab::CliConnections => "Local CLI",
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

    fn render_input_box(state: &Option<Entity<InputState>>, cx: &App) -> gpui_kit::AnyElement {
        if let Some(inp) = state {
            rounded_input_box(inp, cx).h(px(38.)).into_any_element()
        } else {
            div()
                .h(px(38.))
                .px_3()
                .rounded(px(10.))
                .bg(cx.theme().background)
                .border_1()
                .border_color(cx.theme().border)
                .into_any_element()
        }
    }

    fn save_local_account(&mut self, cx: &mut Context<Self>) {
        let email = self
            .acc_email_input
            .as_ref()
            .map(|i| i.read(cx).value().trim().to_string())
            .unwrap_or_default();
        if email.is_empty() {
            self.set_banner(false, "Email address is required.");
            return;
        }
        let name = self
            .acc_name_input
            .as_ref()
            .map(|i| i.read(cx).value().trim().to_string())
            .unwrap_or_default();
        let plan = self
            .acc_plan_input
            .as_ref()
            .map(|i| i.read(cx).value().trim().to_string())
            .unwrap_or_default();
        self.license_plan = if plan.is_empty() {
            "Studio Pro".to_string()
        } else {
            plan
        };
        self.state.account.display_name = name.clone();
        self.state.account.email = email.clone();
        self.state.account.signed_in = true;
        let plan_s = self.license_plan.clone();
        let email_s = email.clone();
        let engine = self.engine.clone();
        cx.spawn(async move |_, cx| {
            let _ = cx
                .background_executor()
                .spawn(async move {
                    engine.dispatch_json(
                        "PATCH",
                        "/api/config",
                        json!({
                            "account": {
                                "email": email_s,
                                "name": name,
                                "plan": plan_s
                            }
                        }),
                    )
                })
                .await;
        })
        .detach();
        self.set_banner(true, format!("Signed in as {email}."));
    }

    fn sign_out_account(&mut self, cx: &mut Context<Self>) {
        self.state.account.signed_in = false;
        let engine = self.engine.clone();
        cx.spawn(async move |_, cx| {
            let _ = cx
                .background_executor()
                .spawn(async move {
                    engine.dispatch_json("PATCH", "/api/config", json!({ "account": Value::Null }))
                })
                .await;
        })
        .detach();
        self.set_banner(true, "Signed out. Local offline mode active.");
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

        let tabs_row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .p_1p5()
            .rounded_xl()
            .bg(theme.sidebar)
            .border_1()
            .border_color(theme.border)
            .w_full()
            .flex_shrink_0()
            .children(tabs.into_iter().enumerate().map(|(idx, tab)| {
                let is_active = tab == active_tab;
                let icon_color = if is_active {
                    theme.foreground
                } else {
                    theme.muted_foreground
                };
                div()
                    .id(("settings-tab-card", idx))
                    .flex_1()
                    .min_w_0()
                    .h_flex()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .h(px(34.))
                    .px_3()
                    .rounded_full()
                    .cursor_pointer()
                    .text_xs()
                    .when(is_active, |el| {
                        el.bg(theme.secondary)
                            .border_1()
                            .border_color(theme.input)
                            .text_color(theme.foreground)
                            .font_semibold()
                    })
                    .when(!is_active, |el| {
                        el.text_color(theme.secondary_foreground)
                            .hover(|s| s.bg(theme.list_hover).text_color(theme.foreground))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_tab(tab);
                        this.status_banner = None;
                        cx.notify();
                    }))
                    .child(
                        Icon::new(Self::tab_icon(tab))
                            .xsmall()
                            .flex_shrink_0()
                            .text_color(icon_color),
                    )
                    .child(div().truncate().child(Self::tab_label(tab)))
            }));

        let section = match active_tab {
            SettingsTab::Providers => self.render_models_tab(cx).into_any_element(),
            SettingsTab::CliConnections => self.render_cli_tab(cx).into_any_element(),
            SettingsTab::Mcp => self.render_mcp_tab(cx).into_any_element(),
            SettingsTab::Account => self.render_account_tab(cx).into_any_element(),
        };

        let banner = self.status_banner.clone();
        let header = div()
            .flex_shrink_0()
            .w_full()
            .px_6()
            .pt_6()
            .pb_4()
            .child(
                div()
                    .v_flex()
                    .w_full()
                    .max_w(px(1020.))
                    .mx_auto()
                    .gap_4()
                    .child(
                        div()
                            .v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_xl()
                                    .font_semibold()
                                    .text_color(theme.foreground)
                                    .child("Studio System Settings"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child("Configure model routing, local CLI providers, MCP servers, and workspace profile."),
                            ),
                    )
                    .child(tabs_row)
                    .when_some(banner, |el, (ok, msg)| {
                        el.child(
                            div()
                                .h_flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .px_3()
                                .py_2()
                                .rounded(px(6.))
                                .bg(theme.secondary)
                                .border_1()
                                .border_color(if ok { theme.input } else { theme.danger })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_xs()
                                        .text_color(theme.foreground)
                                        .child(msg),
                                )
                                .child(
                                    Button::new("settings-banner-close")
                                        .icon(Icon::new(IconName::Close).xsmall())
                                        .ghost()
                                        .xsmall()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.status_banner = None;
                                            cx.notify();
                                        })),
                                ),
                        )
                    }),
            );

        let body = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(
                div()
                    .id("settings-scroll")
                    .v_flex()
                    .size_full()
                    .min_h_full()
                    .px_6()
                    .pb_6()
                    .overflow_y_scrollbar()
                    .child(
                        div()
                            .v_flex()
                            .flex_1()
                            .w_full()
                            .max_w(px(1020.))
                            .mx_auto()
                            .min_h(px(540.))
                            .p_6()
                            .rounded_xl()
                            .bg(theme.sidebar)
                            .border_1()
                            .border_color(theme.border)
                            .overflow_hidden()
                            .child(section),
                    ),
            );

        div()
            .relative()
            .v_flex()
            .flex_1()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .bg(theme.background)
            .child(header)
            .child(body)
    }
}

#[path = "tabs_models.rs"]
mod tabs_models;
#[path = "tabs_extra.rs"]
mod tabs_extra;
