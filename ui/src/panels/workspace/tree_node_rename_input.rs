use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};

pub fn render_tree_node_rename_input(draft: &str) -> impl IntoElement {
    div().px_2().py_1().text_xs().child(draft.to_string())
}
