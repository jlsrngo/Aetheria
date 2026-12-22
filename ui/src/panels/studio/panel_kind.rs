use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StudioPanelKind {
    Outliner,
    AssetBrowser,
    ShaderEditor,
    GeoNodes,
    Compositor,
    Physics,
    RenderQueue,
    ClipEditor,
    GreasePencil,
    HairSculpt,
    PrevisSwap,
    TexturePaint,
    Script,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudioPanelState {
    pub active_panel: StudioPanelKind,
    pub detached: Vec<StudioPanelKind>,
}

impl Default for StudioPanelState {
    fn default() -> Self {
        Self {
            active_panel: StudioPanelKind::Outliner,
            detached: Vec::new(),
        }
    }
}
