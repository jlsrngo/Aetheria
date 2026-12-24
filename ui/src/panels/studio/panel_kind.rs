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
    UvEditor,
    Vse,
    Script,
}

impl StudioPanelKind {
    pub const ALL: [StudioPanelKind; 15] = [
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
        StudioPanelKind::UvEditor,
        StudioPanelKind::Vse,
        StudioPanelKind::Script,
    ];

    pub fn label(self) -> &'static str {
        match self {
            StudioPanelKind::Outliner => "Outliner",
            StudioPanelKind::AssetBrowser => "Assets",
            StudioPanelKind::ShaderEditor => "Shader",
            StudioPanelKind::GeoNodes => "Geo Nodes",
            StudioPanelKind::Compositor => "Compositor",
            StudioPanelKind::Physics => "Physics",
            StudioPanelKind::RenderQueue => "Render",
            StudioPanelKind::ClipEditor => "Clips",
            StudioPanelKind::GreasePencil => "Grease Pencil",
            StudioPanelKind::HairSculpt => "Hair",
            StudioPanelKind::PrevisSwap => "Previs",
            StudioPanelKind::TexturePaint => "Paint",
            StudioPanelKind::UvEditor => "UV Editor",
            StudioPanelKind::Vse => "Sequencer",
            StudioPanelKind::Script => "Script",
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|k| *k == self).unwrap_or(0)
    }

    pub fn from_index(idx: usize) -> Option<Self> {
        Self::ALL.get(idx).copied()
    }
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
