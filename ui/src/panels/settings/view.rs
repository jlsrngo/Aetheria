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

    fn render_models_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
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

    fn render_cli_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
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

    fn render_mcp_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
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

    fn render_account_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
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
