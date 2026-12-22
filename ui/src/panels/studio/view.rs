use crate::panels::studio::{StudioPanelKind, StudioPanelState};
use gpui_kit::{Context, IntoElement, ParentElement as _, Render, Styled as _, Window, div};

pub struct StudioPanel {
    pub state: StudioPanelState,
}

impl StudioPanel {
    pub fn new() -> Self {
        Self {
            state: StudioPanelState::default(),
        }
    }

    fn panel_label(kind: StudioPanelKind) -> &'static str {
        match kind {
            StudioPanelKind::Outliner => "Outliner",
            StudioPanelKind::AssetBrowser => "Asset Browser",
            StudioPanelKind::ShaderEditor => "Shader Editor",
            StudioPanelKind::GeoNodes => "Geo Nodes",
            StudioPanelKind::Compositor => "Compositor",
            StudioPanelKind::Physics => "Physics",
            StudioPanelKind::RenderQueue => "Render Queue",
            StudioPanelKind::ClipEditor => "Clip Editor",
            StudioPanelKind::GreasePencil => "Grease Pencil",
            StudioPanelKind::HairSculpt => "Hair Sculpt",
            StudioPanelKind::PrevisSwap => "Previs Swap",
            StudioPanelKind::TexturePaint => "Texture Paint",
            StudioPanelKind::Script => "Script",
        }
    }
}

impl Default for StudioPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for StudioPanel {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let kinds = [
            StudioPanelKind::Outliner,
            StudioPanelKind::AssetBrowser,
            StudioPanelKind::ShaderEditor,
            StudioPanelKind::GeoNodes,
            StudioPanelKind::Compositor,
            StudioPanelKind::Physics,
            StudioPanelKind::RenderQueue,
            StudioPanelKind::ClipEditor,
            StudioPanelKind::GreasePencil,
            StudioPanelKind::HairSculpt,
            StudioPanelKind::PrevisSwap,
            StudioPanelKind::TexturePaint,
            StudioPanelKind::Script,
        ];

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap_1()
                    .p_2()
                    .children(kinds.into_iter().map(|k| {
                        let el = div().px_2().py_1().text_xs().child(Self::panel_label(k));
                        if self.state.active_panel == k {
                            el.font_semibold()
                        } else {
                            el
                        }
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .p_4()
                    .text_sm()
                    .child(Self::panel_label(self.state.active_panel)),
            )
    }
}
