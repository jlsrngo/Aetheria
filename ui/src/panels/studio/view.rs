use crate::panels::studio::{
    AssetBrowserState, ClipEditorState, CompositorState, GeoNodesState, GreasePencilState,
    HairSculptState, OutlinerState, PhysicsPanelState, PrevisSwapState, RenderQueueState,
    ScriptPanelState, ShaderEditorState, StudioPanelKind, StudioPanelState, TexturePaintState,
};
use gpui_kit::{Context, IntoElement, ParentElement as _, Render, Styled as _, Window, div};

pub struct StudioPanel {
    pub state: StudioPanelState,
    pub outliner: OutlinerState,
    pub asset_browser: AssetBrowserState,
    pub shader_editor: ShaderEditorState,
    pub geo_nodes: GeoNodesState,
    pub compositor: CompositorState,
    pub physics: PhysicsPanelState,
    pub render_queue: RenderQueueState,
    pub clip_editor: ClipEditorState,
    pub grease_pencil: GreasePencilState,
    pub hair_sculpt: HairSculptState,
    pub previs_swap: PrevisSwapState,
    pub texture_paint: TexturePaintState,
    pub script: ScriptPanelState,
}

impl StudioPanel {
    pub fn new() -> Self {
        Self {
            state: StudioPanelState::default(),
            outliner: OutlinerState::default(),
            asset_browser: AssetBrowserState::default(),
            shader_editor: ShaderEditorState::default(),
            geo_nodes: GeoNodesState::default(),
            compositor: CompositorState::default(),
            physics: PhysicsPanelState::default(),
            render_queue: RenderQueueState::default(),
            clip_editor: ClipEditorState::default(),
            grease_pencil: GreasePencilState::default(),
            hair_sculpt: HairSculptState::default(),
            previs_swap: PrevisSwapState::default(),
            texture_paint: TexturePaintState::default(),
            script: ScriptPanelState::default(),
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

        let content = match self.state.active_panel {
            StudioPanelKind::Outliner => self.outliner.render_view().into_any_element(),
            StudioPanelKind::AssetBrowser => self.asset_browser.render_view().into_any_element(),
            StudioPanelKind::ShaderEditor => self.shader_editor.render_view().into_any_element(),
            StudioPanelKind::GeoNodes => self.geo_nodes.render_view().into_any_element(),
            StudioPanelKind::Compositor => self.compositor.render_view().into_any_element(),
            StudioPanelKind::Physics => self.physics.render_view().into_any_element(),
            StudioPanelKind::RenderQueue => self.render_queue.render_view().into_any_element(),
            StudioPanelKind::ClipEditor => self.clip_editor.render_view().into_any_element(),
            StudioPanelKind::GreasePencil => self.grease_pencil.render_view().into_any_element(),
            StudioPanelKind::HairSculpt => self.hair_sculpt.render_view().into_any_element(),
            StudioPanelKind::PrevisSwap => self.previs_swap.render_view().into_any_element(),
            StudioPanelKind::TexturePaint => self.texture_paint.render_view().into_any_element(),
            StudioPanelKind::Script => self.script.render_view().into_any_element(),
        };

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
            .child(div().flex_1().min_h_0().child(content))
    }
}
