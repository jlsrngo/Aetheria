use aetheria_ui::engine_bridge::{EngineClient, EngineEvent};
use aetheria_ui::engine_stub::EngineStub;
use aetheria_ui::panels::chat::{ChatPanel, ChatRole};
use aetheria_ui::panels::settings::{McpServerEntry, SettingsPanel, SettingsTab};
use aetheria_ui::panels::studio::{StudioPanel, StudioPanelKind};
use aetheria_ui::panels::workspace::WorkspaceExplorerPanel;
use aetheria_ui::shell::{AppRoute, TopMenuBar, TopMenuKind, WorkstationShell};
use aetheria_ui::theme::{AETHERIA_THEME_JSON, ThemeMode, ThemeSet, apply_aetheria_theme};
use gpui_kit::TestAppContext;
use gpui_kit::component::ThemeSet as KitThemeSet;
use gpui_kit::test::TestWindowExt as _;
use serde_json::json;
use std::sync::Arc;

#[test]
fn embedded_theme_validates_as_strict_flat_gpui_kit_theme() {
    let local = ThemeSet::load_embedded().expect("aetheria theme parses");
    assert_eq!(local.themes.len(), 2);
    assert!(!local.by_mode(ThemeMode::Light).expect("light").shadow);
    assert!(!local.by_mode(ThemeMode::Dark).expect("dark").shadow);

    let kit: KitThemeSet =
        serde_json::from_str(AETHERIA_THEME_JSON).expect("gpui-kit ThemeSet parses");
    assert_eq!(kit.themes.len(), 2);
    for t in &kit.themes {
        assert_eq!(t.shadow, Some(false), "theme {} must stay strictly flat", t.name);
    }
}

#[test]
fn engine_event_parses_studio_host_envelope() {
    let raw = json!({
        "id": "evt-1",
        "type": "session.delta",
        "properties": { "text": "hello world" }
    });
    let ev = EngineEvent::from_bus_value(raw);
    assert_eq!(ev.kind, "session.delta");
    assert_eq!(ev.payload["text"].as_str(), Some("hello world"));
}

#[test]
fn top_menu_bar_single_owner_transitions() {
    let mut bar = TopMenuBar::new();
    assert_eq!(bar.active_menu(), None);
    bar.toggle(TopMenuKind::File);
    assert_eq!(bar.active_menu(), Some(TopMenuKind::File));
    bar.hover_switch(TopMenuKind::View);
    assert_eq!(bar.active_menu(), Some(TopMenuKind::View));
    bar.toggle(TopMenuKind::View);
    assert_eq!(bar.active_menu(), None);
    bar.hover_switch(TopMenuKind::Help);
    assert_eq!(bar.active_menu(), None);
}

#[test]
fn explorer_chat_settings_and_studio_state_transitions() {
    let stub: Arc<dyn EngineClient> = Arc::new(EngineStub::new());

    let mut explorer = WorkspaceExplorerPanel::with_engine(stub.clone());
    explorer.create_entry("scene.forma", false);
    explorer.create_entry("assets", true);
    assert_eq!(explorer.state.tree.len(), 2);
    assert_eq!(explorer.state.tree[0].name, "assets");
    explorer.select_path("scene.forma");
    explorer.rename_selected("hero.forma");
    assert!(explorer.state.tree.iter().any(|n| n.name == "hero.forma"));
    explorer.delete_selected();
    assert_eq!(explorer.state.tree.len(), 1);

    let mut chat = ChatPanel::with_engine(stub.clone());
    chat.select_model("Claude Sonnet 4.5".to_string());
    assert_eq!(chat.state.active_model.as_deref(), Some("Claude Sonnet 4.5"));
    chat.state.draft = "Build a stylized lamp".to_string();
    chat.send_draft().expect("send draft via stub");
    assert!(chat.state.streaming);
    assert_eq!(chat.state.messages.len(), 1);
    assert_eq!(chat.state.messages[0].role, ChatRole::User);
    chat.apply_engine_event(&EngineEvent {
        kind: "session.delta".to_string(),
        payload: json!({ "text": "Creating " }),
    });
    chat.apply_engine_event(&EngineEvent {
        kind: "session.delta".to_string(),
        payload: json!({ "text": "lamp..." }),
    });
    chat.apply_engine_event(&EngineEvent {
        kind: "session.idle".to_string(),
        payload: json!({}),
    });
    assert!(!chat.state.streaming);
    assert_eq!(chat.state.messages.len(), 2);
    assert_eq!(chat.state.messages[1].content, "Creating lamp...");

    let mut settings = SettingsPanel::with_engine(stub);
    settings.set_tab(SettingsTab::Providers);
    settings.open_new_provider_form();
    settings.state.draft.label = "Local".to_string();
    settings.state.draft.base_url = "http://127.0.0.1:8080/v1".to_string();
    settings.state.draft.model = "local-model".to_string();
    settings.save_provider_draft();
    assert_eq!(settings.state.providers.len(), 1);
    let pid = settings.state.providers[0].id.clone();
    settings.toggle_provider(&pid);
    assert!(!settings.state.providers[0].enabled);
    settings.delete_provider(&pid);
    assert!(settings.state.providers.is_empty());

    settings.state.mcp_servers.push(McpServerEntry {
        id: "mcp-1".to_string(),
        name: "Local MCP".to_string(),
        transport: "stdio".to_string(),
        enabled: true,
    });
    settings.toggle_mcp_server("mcp-1");
    assert!(!settings.state.mcp_servers[0].enabled);

    let mut studio = StudioPanel::new();
    for kind in StudioPanelKind::ALL {
        studio.set_active_panel(kind);
        assert_eq!(studio.state.active_panel, kind);
    }
    studio.step_timeline(12);
    assert_eq!(studio.timeline.current_frame, 12);
    assert_eq!(studio.clip_editor.playhead_frame, 12);
}

#[gpui_kit::test]
fn workstation_shell_renders_and_toggles_panels_and_theme(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        apply_aetheria_theme(ThemeMode::Dark, cx);
    });

    let (shell, cx) = cx.add_window_view(|window, cx| WorkstationShell::new(window, cx));
    cx.update(|window, cx| {
        window.render_frame(cx);
    });

    shell.read_with(cx, |s, _| {
        assert!(s.shell.layout.left_open);
        assert!(s.shell.layout.right_open);
        assert!(!s.shell.layout.bottom_open);
        assert!(!s.settings_open);
        assert_eq!(s.shell.active_route, AppRoute::Studio);
        assert_eq!(s.ui.theme_mode, ThemeMode::Dark);
    });

    cx.update(|window, cx| {
        window.click("nav-Settings", cx);
    });
    shell.read_with(cx, |s, _| {
        assert!(s.settings_open);
        assert_eq!(s.shell.active_route, AppRoute::Settings);
    });

    cx.update(|window, cx| {
        window.click("nav-Studio", cx);
        window.click("tb-theme", cx);
    });
    shell.read_with(cx, |s, _| {
        assert!(!s.settings_open);
        assert_eq!(s.shell.active_route, AppRoute::Studio);
        assert_eq!(s.ui.theme_mode, ThemeMode::Light);
    });

    cx.update(|window, cx| {
        window.click("chat-close-panel", cx);
    });
    shell.read_with(cx, |s, _| {
        assert!(!s.shell.layout.right_open);
    });

    cx.update(|window, cx| {
        window.click("studio-open-chat", cx);
    });
    shell.read_with(cx, |s, _| {
        assert!(s.shell.layout.right_open);
    });

    cx.update(|window, cx| {
        window.click("activity-Explorer", cx);
        window.dispatch_action(Box::new(aetheria_ui::shell::workstation::ToggleChat), cx);
        window.dispatch_action(Box::new(aetheria_ui::shell::workstation::ToggleTimeline), cx);
    });
    shell.read_with(cx, |s, _| {
        assert!(!s.shell.layout.left_open);
        assert!(!s.shell.layout.right_open);
        assert!(s.shell.layout.bottom_open);
    });
}

#[cfg(feature = "engine")]
#[test]
fn in_process_engine_bridge_hits_real_studio_host_router() {
    let bridge = aetheria_ui::engine_bridge::EngineBridge::in_process()
        .expect("in-process studio-host bridge starts");
    let health = bridge.health();
    assert!(health.connected);
    assert_eq!(health.mode, "in-process");
    let info = bridge.engine_info().expect("desktop engine-info route works");
    assert!(info.is_object());
}
