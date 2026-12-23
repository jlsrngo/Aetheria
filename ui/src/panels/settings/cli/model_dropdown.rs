use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};

pub fn render_cli_model_dropdown(selected: &str) -> impl IntoElement {
    div().px_2().py_1().text_xs().child(selected.to_string())
}
