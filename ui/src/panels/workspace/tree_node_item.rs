use gpui_kit::base::StyledExt as _;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};

pub fn render_tree_node_item(name: &str, is_dir: bool, selected: bool) -> impl IntoElement {
    let prefix = if is_dir { "[dir] " } else { "" };
    let row = div()
        .flex()
        .flex_row()
        .px_2()
        .py_1()
        .text_sm()
        .child(format!("{prefix}{name}"));
    if selected { row.font_semibold() } else { row }
}
