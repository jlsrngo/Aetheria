use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};

pub fn render_tree_node_action_menu() -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .p_1()
        .text_xs()
        .child("Rename")
        .child("Delete")
}
