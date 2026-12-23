use crate::components::BadgeVariant;
use gpui_kit::component::button::{Button, ButtonRounded, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _};
use gpui_kit::{
    AnyElement, App, Div, ElementId, Entity, IntoElement, ParentElement as _, SharedString,
    Styled as _, div, prelude::FluentBuilder as _, px, relative,
};

pub fn pill_group(cx: &App) -> Div {
    div()
        .h_flex()
        .items_center()
        .gap_1p5()
        .p_1()
        .rounded_full()
        .bg(cx.theme().tab_bar)
        .border_1()
        .border_color(cx.theme().border)
}

pub fn pill_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
) -> Button {
    let btn = Button::new(id)
        .label(label)
        .small()
        .rounded(ButtonRounded::Size(px(999.)));
    if active { btn.secondary() } else { btn.ghost() }
}

pub fn primary_pill_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button::new(id)
        .label(label)
        .primary()
        .flex_shrink_0()
        .h(px(36.))
        .px_4()
        .rounded(ButtonRounded::Size(px(999.)))
}

pub fn secondary_pill_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button::new(id)
        .label(label)
        .secondary()
        .flex_shrink_0()
        .h(px(36.))
        .px_4()
        .rounded(ButtonRounded::Size(px(999.)))
}

pub fn icon_pill_button(
    id: impl Into<ElementId>,
    icon: IconName,
    tooltip: impl Into<SharedString>,
) -> Button {
    Button::new(id)
        .icon(Icon::new(icon).small())
        .secondary()
        .flex_shrink_0()
        .small()
        .rounded(ButtonRounded::Size(px(999.)))
        .tooltip(tooltip)
}

pub fn rounded_input_box(state: &Entity<InputState>, cx: &App) -> Div {
    input_box_shell(
        Input::new(state).appearance(false).bordered(false).small(),
        cx,
    )
}

pub fn search_input_box(state: &Entity<InputState>, cx: &App) -> Div {
    input_box_shell(
        Input::new(state)
            .appearance(false)
            .bordered(false)
            .small()
            .cleanable(true),
        cx,
    )
}

fn input_box_shell(input: Input, cx: &App) -> Div {
    div()
        .h_flex()
        .w_full()
        .items_center()
        .px_3()
        .py_1p5()
        .rounded(px(10.))
        .bg(cx.theme().background)
        .border_1()
        .border_color(cx.theme().border)
        .child(div().flex_1().min_w_0().child(input))
}

pub fn dropdown_pill_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
) -> Button {
    Button::new(id)
        .label(label)
        .icon(Icon::new(IconName::ChevronDown).xsmall())
        .secondary()
        .small()
        .rounded(ButtonRounded::Size(px(999.)))
}

pub fn card_box(cx: &App) -> Div {
    div()
        .v_flex()
        .gap_3()
        .p_4()
        .rounded(px(12.))
        .bg(cx.theme().popover)
        .border_1()
        .border_color(cx.theme().border)
}

pub fn pill_badge(label: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .px_2p5()
        .py_0p5()
        .rounded_full()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .text_xs()
        .font_medium()
        .text_color(cx.theme().muted_foreground)
        .child(label.into())
}

pub fn modal_backdrop(cx: &App) -> Div {
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(cx.theme().overlay)
}

pub fn popup_card(width_px: f32, cx: &App) -> Div {
    div()
        .v_flex()
        .w(relative(0.8))
        .max_w(px(width_px))
        .max_h(relative(0.8))
        .gap_4()
        .p_5()
        .rounded(px(14.))
        .bg(cx.theme().popover)
        .border_1()
        .border_color(cx.theme().border)
}

pub fn popup_header(
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    cx: &App,
) -> Div {
    div()
        .v_flex()
        .gap_0p5()
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(title.into()),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(subtitle.into()),
        )
}

pub fn panel_header(
    title: impl Into<String>,
    meta: Option<String>,
    actions: Vec<AnyElement>,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    div()
        .h_flex()
        .items_center()
        .justify_between()
        .h(px(36.))
        .px_3()
        .gap_2()
        .bg(theme.sidebar)
        .border_b_1()
        .border_color(theme.sidebar_border)
        .flex_shrink_0()
        .child(
            div()
                .h_flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .child(
                    div()
                        .text_xs()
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
                .h_flex()
                .items_center()
                .gap_1()
                .flex_shrink_0()
                .children(actions),
        )
}

pub fn status_badge(label: impl Into<String>, variant: BadgeVariant, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    let (bg, fg, border) = match variant {
        BadgeVariant::Success => (theme.success, theme.success_foreground, theme.success),
        BadgeVariant::Warning => (theme.warning, theme.warning_foreground, theme.warning),
        BadgeVariant::Danger => (theme.danger, theme.danger_foreground, theme.danger),
        BadgeVariant::Default => (theme.primary, theme.primary_foreground, theme.primary),
        BadgeVariant::Secondary => (theme.secondary, theme.secondary_foreground, theme.border),
        BadgeVariant::Outline => (theme.background, theme.foreground, theme.border),
    };
    div()
        .px_2p5()
        .py_0p5()
        .rounded_full()
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_color(fg)
        .text_size(px(11.))
        .font_medium()
        .flex_shrink_0()
        .child(label.into())
}

pub fn section_card(title: impl Into<String>, body: AnyElement, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    card_box(cx)
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(theme.secondary_foreground)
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
        .v_flex()
        .items_center()
        .justify_center()
        .p_6()
        .gap_1p5()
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
                .text_center()
                .max_w(px(260.))
                .child(description.into()),
        )
}

pub fn kv_row(label: impl Into<String>, value: impl Into<String>, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    div()
        .h_flex()
        .items_center()
        .justify_between()
        .gap_2()
        .py_1p5()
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

pub fn centered_page_shell(
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    body: AnyElement,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    div()
        .v_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .px_6()
        .py_6()
        .child(
            div()
                .v_flex()
                .w(relative(0.75))
                .max_w(px(1100.))
                .min_w(px(560.))
                .gap_5()
                .child(
                    div()
                        .v_flex()
                        .gap_1()
                        .child(
                            div()
                                .text_xl()
                                .font_semibold()
                                .text_color(theme.foreground)
                                .child(title.into()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(subtitle.into()),
                        ),
                )
                .child(body),
        )
}
