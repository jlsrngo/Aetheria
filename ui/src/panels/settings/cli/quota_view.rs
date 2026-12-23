use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};

pub fn render_cli_quota_view(used: u64, limit: u64) -> impl IntoElement {
    div().text_xs().child(format!("Quota: {used} / {limit}"))
}
