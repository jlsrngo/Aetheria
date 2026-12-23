use crate::shell::dock_layout::AppRoute;
use crate::theme::tabular_nums;
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::{ActiveTheme as _, Icon, StyledExt as _};
use gpui_kit::{
    App, InteractiveElement as _, IntoElement, ParentElement as _, SharedString, Styled as _,
    Window, div, prelude::FluentBuilder as _, px,
};

fn route_icon(route: AppRoute) -> AssetIcon {
    match route {
        AppRoute::Studio => AssetIcon::Layers,
        AppRoute::Assets => AssetIcon::LayoutGrid,
        AppRoute::Render => AssetIcon::Film,
        AppRoute::History => AssetIcon::Clock,
        AppRoute::Settings => AssetIcon::Settings,
    }
}

#[derive(Debug, Clone)]
pub struct ShellStatusState {
    pub workspace_label: SharedString,
    pub engine_connected: bool,
    pub engine_status_label: SharedString,
    pub timeline_frame: u32,
    pub timeline_end: u32,
    pub timeline_fps: u32,
    pub timeline_open: bool,
    pub active_panel_label: SharedString,
}

impl Default for ShellStatusState {
    fn default() -> Self {
        Self {
            workspace_label: "No Folder".into(),
            engine_connected: false,
            engine_status_label: "Offline".into(),
            timeline_frame: 0,
            timeline_end: 240,
            timeline_fps: 24,
            timeline_open: false,
            active_panel_label: "Outliner".into(),
        }
    }
}

pub fn render_status_bar<R, T>(
    active_route: AppRoute,
    status: &ShellStatusState,
    on_select_route: R,
    on_toggle_timeline: T,
    cx: &App,
) -> impl IntoElement
where
    R: Fn(AppRoute, &mut Window, &mut App) + Clone + 'static,
    T: Fn(&mut Window, &mut App) + 'static,
{
    let ws_label: SharedString = if status.workspace_label.is_empty() {
        "No Folder".into()
    } else {
        status.workspace_label.clone()
    };
    let status_icon_color = if status.engine_connected {
        cx.theme().foreground
    } else {
        cx.theme().muted_foreground
    };

    div()
        .v_flex()
        .w_full()
        .flex_shrink_0()
        .when(active_route == AppRoute::Studio, |this| {
            this.child(
                div()
                    .h_flex()
                    .w_full()
                    .h(px(24.))
                    .px_4()
                    .items_center()
                    .justify_between()
                    .bg(cx.theme().tab_bar)
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .text_size(px(11.))
                    .text_color(cx.theme().secondary_foreground)
                    .font_features(tabular_nums())
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_2()
                            .child(Icon::new(AssetIcon::Layers).size(px(12.)))
                            .child(status.active_panel_label.clone()),
                    )
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_3p5()
                            .child(format!(
                                "Frame {} / {}",
                                status.timeline_frame, status.timeline_end
                            ))
                            .child(format!("{} fps", status.timeline_fps))
                            .child(
                                gpui_kit::base::Button::new("status-toggle-timeline")
                                    .h_flex()
                                    .items_center()
                                    .gap_1()
                                    .h(px(20.))
                                    .px_2()
                                    .rounded(px(4.))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(cx.theme().list_hover))
                                    .text_color(cx.theme().foreground)
                                    .on_click(move |_, window, cx| on_toggle_timeline(window, cx))
                                    .child(
                                        Icon::new(if status.timeline_open {
                                            AssetIcon::ChevronDown
                                        } else {
                                            AssetIcon::ChevronUp
                                        })
                                        .size(px(12.)),
                                    )
                                    .child("Timeline"),
                            ),
                    ),
            )
        })
        .child(
            div()
                .h_flex()
                .w_full()
                .h(px(56.))
                .px_4()
                .items_center()
                .justify_between()
                .flex_shrink_0()
                .bg(cx.theme().tab_bar)
                .border_t_1()
                .border_color(cx.theme().border)
                .text_xs()
                .child(
                    div()
                        .h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .justify_start()
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap_2()
                                .h(px(36.))
                                .px_3p5()
                                .rounded_full()
                                .bg(cx.theme().secondary)
                                .border_1()
                                .border_color(cx.theme().border)
                                .text_xs()
                                .text_color(cx.theme().secondary_foreground)
                                .max_w(px(210.))
                                .child(Icon::new(AssetIcon::Folder).size(px(14.)))
                                .child(div().truncate().child(ws_label)),
                        ),
                )
                .child(
                    div()
                        .h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap_2()
                        .p_1p5()
                        .rounded_full()
                        .bg(cx.theme().sidebar)
                        .border_1()
                        .border_color(cx.theme().border)
                        .children(AppRoute::ALL.into_iter().map(|route| {
                            let is_active = route == active_route;
                            let on_select = on_select_route.clone();
                            let id_str: SharedString = format!("nav-{}", route.id_key()).into();
                            let icon_color = if is_active {
                                cx.theme().foreground
                            } else {
                                cx.theme().muted_foreground
                            };
                            let text_color = if is_active {
                                cx.theme().foreground
                            } else {
                                cx.theme().secondary_foreground
                            };
                            gpui_kit::base::Button::new(id_str)
                                .h_flex()
                                .items_center()
                                .gap_2()
                                .h(px(34.))
                                .px_3p5()
                                .rounded_full()
                                .cursor_pointer()
                                .when(is_active, |d| {
                                    d.bg(cx.theme().secondary)
                                        .border_1()
                                        .border_color(cx.theme().input)
                                        .font_semibold()
                                })
                                .when(!is_active, |d| {
                                    d.hover(|s| {
                                        s.bg(cx.theme().list_hover)
                                            .text_color(cx.theme().foreground)
                                    })
                                })
                                .text_xs()
                                .text_color(text_color)
                                .on_click(move |_, window, cx| on_select(route, window, cx))
                                .child(
                                    Icon::new(route_icon(route))
                                        .size(px(14.))
                                        .text_color(icon_color),
                                )
                                .child(route.label())
                        })),
                )
                .child(
                    div()
                        .h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .justify_end()
                        .child(
                            div()
                                .h_flex()
                                .items_center()
                                .gap_2()
                                .h(px(36.))
                                .px_3p5()
                                .rounded_full()
                                .bg(cx.theme().secondary)
                                .border_1()
                                .border_color(cx.theme().border)
                                .text_xs()
                                .text_color(cx.theme().secondary_foreground)
                                .font_features(tabular_nums())
                                .child(
                                    Icon::new(AssetIcon::Wifi)
                                        .size(px(14.))
                                        .text_color(status_icon_color),
                                )
                                .child(status.engine_status_label.clone()),
                        ),
                ),
        )
}
