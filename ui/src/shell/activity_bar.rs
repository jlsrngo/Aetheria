use crate::components::icon_pill_button;
use crate::shell::dock_layout::ActivityView;
use crate::theme::tabular_nums;
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _};
use gpui_kit::{
    App, InteractiveElement as _, IntoElement, ParentElement as _, SharedString, Styled as _,
    Window, div, prelude::FluentBuilder as _, px,
};

fn activity_icon(view: ActivityView) -> Icon {
    match view {
        ActivityView::Explorer => Icon::new(AssetIcon::Folder),
        ActivityView::Outliner => Icon::new(AssetIcon::Layers),
        ActivityView::Assets => Icon::new(AssetIcon::Search),
        ActivityView::Properties => Icon::new(AssetIcon::SlidersHorizontal),
    }
}

pub fn render_activity_bar<F, G>(
    active_view: ActivityView,
    left_open: bool,
    scene_count: usize,
    on_select: F,
    on_open_settings: G,
    cx: &App,
) -> impl IntoElement
where
    F: Fn(ActivityView, &mut Window, &mut App) + Clone + 'static,
    G: Fn(&mut Window, &mut App) + 'static,
{
    let badge_text: SharedString = if scene_count > 99 {
        "99+".into()
    } else {
        scene_count.to_string().into()
    };

    div()
        .id("workstation-activity-bar")
        .v_flex()
        .w(px(48.))
        .h_full()
        .flex_shrink_0()
        .bg(cx.theme().sidebar)
        .border_r_1()
        .border_color(cx.theme().sidebar_border)
        .py_2()
        .child(
            div()
                .v_flex()
                .items_center()
                .gap_2()
                .children(ActivityView::ALL.into_iter().map(|view| {
                    let is_active = left_open && active_view == view;
                    let on_select = on_select.clone();
                    let id_str: SharedString = format!("activity-{}", view.id_key()).into();
                    let btn = Button::new(id_str)
                        .icon(activity_icon(view))
                        .small()
                        .tooltip(view.label())
                        .on_click(move |_, window, cx| on_select(view, window, cx));
                    let styled_btn = if is_active { btn.secondary() } else { btn.ghost() };

                    div()
                        .relative()
                        .w_full()
                        .h_flex()
                        .justify_center()
                        .when(is_active, |this| {
                            this.child(
                                div()
                                    .absolute()
                                    .left_2()
                                    .right_2()
                                    .bottom_0()
                                    .h(px(2.))
                                    .bg(cx.theme().foreground),
                            )
                        })
                        .child(styled_btn)
                        .when(view == ActivityView::Outliner && scene_count > 0, |this| {
                            let wide = badge_text.chars().count() > 1;
                            this.child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .right_1()
                                    .h_flex()
                                    .items_center()
                                    .justify_center()
                                    .h(px(18.))
                                    .min_w(px(18.))
                                    .when(wide, |d| d.px_1())
                                    .rounded_full()
                                    .bg(cx.theme().secondary)
                                    .border_1()
                                    .border_color(cx.theme().border)
                                    .text_color(cx.theme().foreground)
                                    .text_size(px(11.))
                                    .font_medium()
                                    .font_features(tabular_nums())
                                    .child(badge_text.clone()),
                            )
                        })
                })),
        )
        .child(div().flex_1())
        .child(
            div()
                .w_full()
                .h_flex()
                .justify_center()
                .child(
                    icon_pill_button("activity-settings", IconName::Settings, "Settings")
                        .on_click(move |_, window, cx| on_open_settings(window, cx)),
                ),
        )
}
