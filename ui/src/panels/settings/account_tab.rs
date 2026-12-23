use gpui_kit::base::StyledExt as _;
use crate::panels::settings::AccountSettings;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};

pub fn render_account_tab(account: &AccountSettings) -> impl IntoElement {
    let state = if account.signed_in {
        "Signed in"
    } else {
        "Signed out"
    };
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_2()
        .child(div().text_sm().font_semibold().child(state))
        .child(div().text_xs().child(account.display_name.clone()))
        .child(div().text_xs().child(account.email.clone()))
        .child(div().text_xs().child(account.workspace_dir.clone()))
}
