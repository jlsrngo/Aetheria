use gpui_kit::base::StyledExt as _;
use gpui_kit::{IntoElement, ParentElement as _, Styled as _, div};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetEntry {
    pub id: String,
    pub name: String,
    pub category: String,
    pub path: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AssetBrowserState {
    pub assets: Vec<AssetEntry>,
    pub query: String,
    pub active_category: Option<String>,
}

impl AssetBrowserState {
    pub fn render_view(&self) -> impl IntoElement {
        let q = self.query.trim().to_ascii_lowercase();
        div()
            .flex()
            .flex_col()
            .size_full()
            .gap_2()
            .p_2()
            .child(div().text_sm().font_semibold().child("Asset Browser"))
            .children(
                self.assets
                    .iter()
                    .filter(|a| q.is_empty() || a.name.to_ascii_lowercase().contains(&q))
                    .map(|asset| {
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .px_2()
                            .py_1()
                            .child(div().text_sm().child(asset.name.clone()))
                            .child(div().text_xs().child(asset.category.clone()))
                    }),
            )
    }
}
