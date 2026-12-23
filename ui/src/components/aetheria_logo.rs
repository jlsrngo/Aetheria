use gpui_kit::component::{ActiveTheme as _, StyledExt as _};
use gpui_kit::{App, IntoElement, ParentElement as _, Styled as _, div, px};

pub fn render_aetheria_logo(size_label: &str) -> impl IntoElement {
    div()
        .text_sm()
        .font_semibold()
        .child(format!("Aetheria {size_label}"))
}

pub fn aetheria_emblem(size_px: f32, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    div()
        .flex()
        .items_center()
        .justify_center()
        .w(px(size_px))
        .h(px(size_px))
        .rounded_full()
        .bg(theme.secondary)
        .border_1()
        .border_color(theme.border)
        .text_color(theme.foreground)
        .text_size(px((size_px * 0.42).max(11.0)))
        .font_semibold()
        .child("A")
}
