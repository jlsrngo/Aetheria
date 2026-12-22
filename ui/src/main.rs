#![cfg_attr(not(test), windows_subsystem = "windows")]

use aetheria_ui::shell::workstation::WorkstationShell;
use gpui_kit::component::TitleBar;
use gpui_kit::{AppContext as _, TaskExt as _, WindowOptions};

fn main() {
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        gpui_kit::base::set_popups_beyond_window(false, cx);
        let options = WindowOptions {
            ..TitleBar::window_options()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| WorkstationShell::new(window, cx))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
