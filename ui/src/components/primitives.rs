use crate::components::BadgeVariant;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement as _, Styled as _, div,
    prelude::FluentBuilder as _, px,
};

pub fn panel_header(
    title: impl Into<String>,
    meta: Option<String>,
    actions: Vec<AnyElement>,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(36.))
        .px_3()
        .gap_2()
        .bg(theme.sidebar)
        .border_b_1()
        .border_color(theme.border)
        .flex_shrink_0()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .min_w_0()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(theme.foreground)
                        .truncate()
                        .child(title.into()),
                )
                .when_some(meta, |el, m| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .truncate()
                            .child(m),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .flex_shrink_0()
                .children(actions),
        )
}

pub fn status_badge(label: impl Into<String>, variant: BadgeVariant, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    let (bg, fg) = match variant {
        BadgeVariant::Success => (theme.success, theme.success_foreground),
        BadgeVariant::Warning => (theme.warning, theme.warning_foreground),
        BadgeVariant::Danger => (theme.danger, theme.danger_foreground),
        BadgeVariant::Default => (theme.primary, theme.primary_foreground),
        BadgeVariant::Secondary | BadgeVariant::Outline => (theme.muted, theme.muted_foreground),
    };
    div()
        .px_2()
        .py_0p5()
        .rounded(px(4.))
        .bg(bg)
        .text_color(fg)
        .text_size(px(11.))
        .font_semibold()
        .flex_shrink_0()
        .when(variant == BadgeVariant::Outline, |el| {
            el.bg(theme.background)
                .border_1()
                .border_color(theme.border)
                .text_color(theme.foreground)
        })
        .child(label.into())
}

pub fn section_card(title: impl Into<String>, body: AnyElement, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(px(6.))
        .bg(theme.sidebar)
        .border_1()
        .border_color(theme.border)
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(theme.muted_foreground)
                .child(title.into()),
        )
        .child(body)
}

pub fn empty_state(
    title: impl Into<String>,
    description: impl Into<String>,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .p_4()
        .gap_1()
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(theme.foreground)
                .child(title.into()),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(description.into()),
        )
}

pub fn kv_row(label: impl Into<String>, value: impl Into<String>, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .py_1()
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(label.into()),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.foreground)
                .child(value.into()),
        )
}
