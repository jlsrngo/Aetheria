use gpui_kit::component::StyledExt as _;
use gpui_kit::{App, Image, ImageFormat, IntoElement, ObjectFit, ParentElement as _, Styled as _, StyledImage as _, div, img, px};
use std::sync::{Arc, OnceLock};

const AETHERIA_LOGO_PNG: &[u8] = include_bytes!("../../assets/aetheria.png");

fn cached_logo_image() -> Arc<Image> {
    static LOGO: OnceLock<Arc<Image>> = OnceLock::new();
    LOGO.get_or_init(|| Arc::new(Image::from_bytes(ImageFormat::Png, AETHERIA_LOGO_PNG.to_vec())))
        .clone()
}

pub fn render_aetheria_logo(size_label: &str) -> impl IntoElement {
    div()
        .text_sm()
        .font_semibold()
        .child(format!("Aetheria {size_label}"))
}

pub fn aetheria_emblem(size_px: f32, _cx: &App) -> impl IntoElement {
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .w(px(size_px))
        .h(px(size_px))
        .child(
            img(cached_logo_image())
                .size_full()
                .object_fit(ObjectFit::Contain),
        )
}
