#![cfg_attr(not(test), windows_subsystem = "windows")]

#[cfg(feature = "engine")]
use aetheria_ui::engine_bridge::EngineBridge;
use aetheria_ui::engine_bridge::EngineClient;
use aetheria_ui::engine_stub::EngineStub;
use aetheria_ui::shell::workstation::{
    DismissOverlays, ToggleChat, ToggleExplorer, ToggleSettings, ToggleTheme, ToggleTimeline,
    WorkstationShell,
};
use aetheria_ui::theme::{ThemeMode, apply_aetheria_theme};
use gpui_kit::component::TitleBar;
use gpui_kit::{AppContext as _, Bounds, KeyBinding, TaskExt as _, WindowBounds, WindowOptions, px, size};
use std::sync::Arc;

fn build_engine() -> Arc<dyn EngineClient> {
    #[cfg(feature = "engine")]
    {
        if std::env::args().any(|a| a == "--stub") {
            return Arc::new(EngineStub::new());
        }
        match EngineBridge::in_process() {
            Ok(bridge) => return Arc::new(bridge),
            Err(err) => {
                eprintln!("[aetheria-ui] falling back to disconnected bridge: {err}");
                return Arc::new(EngineBridge::new(None));
            }
        }
    }
    #[cfg(not(feature = "engine"))]
    {
        Arc::new(EngineStub::new())
    }
}

fn main() {
    let engine = build_engine();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            gpui_kit::base::set_popups_beyond_window(false, cx);
            apply_aetheria_theme(ThemeMode::Dark, cx);
            cx.bind_keys([
                KeyBinding::new("ctrl-b", ToggleExplorer, Some("WorkstationShell")),
                KeyBinding::new("ctrl-j", ToggleChat, Some("WorkstationShell")),
                KeyBinding::new("ctrl-t", ToggleTimeline, Some("WorkstationShell")),
                KeyBinding::new("ctrl-,", ToggleSettings, Some("WorkstationShell")),
                KeyBinding::new("ctrl-shift-l", ToggleTheme, Some("WorkstationShell")),
                KeyBinding::new("escape", DismissOverlays, Some("WorkstationShell")),
            ]);
            let bounds = Bounds::centered(None, size(px(1400.), px(880.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..TitleBar::window_options()
            };
            let eng = engine.clone();
            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| WorkstationShell::with_engine(eng.clone(), window, cx))
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
